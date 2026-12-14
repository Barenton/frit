//! The codec module of one namespace: a reader and a writer for each struct, enum and union
//! it declares.

use std::collections::BTreeSet;

use super::codec::{Body, Refs};
use super::luau::{self, Code, Names};
use super::{requires, HEADER};
use crate::layout::Layout;
use crate::model::{Field, Schema, Type, TypeDef, TypeId, TypeKind, Variant};

const WIRE: &str = "wire";
/// The table that holds the module's functions. They are its members, not locals, because
/// a Luau scope holds at most 200 locals.
const TABLE: &str = "Codec";
/// A struct or variant with more fields than this keeps the locals of each field in a
/// block, so that the function stays under the 200 locals a Luau function can hold. A
/// field takes up to four.
const SCOPED_FROM: usize = 32;

/// The module, or `None` if the namespace declares no struct, enum or union.
pub fn module(schema: &Schema, layout: &Layout, namespace: &str) -> Option<String> {
    let order = definition_order(schema, namespace);
    if order.is_empty() {
        return None;
    }

    // A field can have any name that is not a Luau keyword, so the locals made for fields
    // are named around the module's own.
    let mut names = Names::new();
    for name in ["b", "offset", "limit", "value", WIRE, TABLE] {
        names.reserve(name);
    }
    for other in schema.namespaces() {
        names.reserve(&Refs::codec_local(other));
        names.reserve(&Refs::types_local(other));
    }

    let mut refs = Refs::new(schema, Some((namespace, TABLE)));
    let mut code = Code::new();
    for id in order {
        let def = schema.type_def(id);
        let mut writer = Writer {
            layout,
            refs: &mut refs,
            code: &mut code,
            names: &names,
            def,
            id,
        };
        match &def.kind {
            TypeKind::Struct(fields) => writer.structure(fields),
            TypeKind::Enum(variants) => writer.enumeration(variants),
            TypeKind::Union(variants) => writer.union(variants),
            TypeKind::Map { entry, min, max } => writer.map(entry, *min, *max),
        }
    }

    let mut out = String::from(HEADER);
    out.push('\n');
    // Every writer checks the value it is given through the wire module.
    let mut lines = vec![format!(
        "local {WIRE} = require(script.Parent.Parent.Runtime.Wire)"
    )];
    for import in &refs.codec_imports {
        lines.push(format!(
            "local {} = require(script.Parent.{import})",
            Refs::codec_local(import)
        ));
    }
    for import in &refs.type_imports {
        lines.push(format!(
            "local {} = require(script.Parent.Parent.Types.{import})",
            Refs::types_local(import)
        ));
    }
    out.push_str(&requires(lines));
    out.push_str(&format!("\nlocal {TABLE} = {{}}\n\n"));
    out.push_str(&code.finish());
    out.push_str(&format!("return table.freeze({TABLE})\n"));
    Some(out)
}

/// The namespace's declared types, each after the types of the same namespace that it
/// uses. A codec is then a member of the table before the codecs that call it are checked,
/// which is what Luau's type solvers need.
fn definition_order(schema: &Schema, namespace: &str) -> Vec<TypeId> {
    fn visit(
        schema: &Schema,
        namespace: &str,
        id: TypeId,
        done: &mut BTreeSet<TypeId>,
        order: &mut Vec<TypeId>,
    ) {
        if !done.insert(id) {
            return;
        }
        let def = schema.type_def(id);
        for field in def.kind.fields() {
            for used in field.ty.named_types() {
                if schema.type_def(used).namespace == namespace {
                    visit(schema, namespace, used, done, order);
                }
            }
        }
        order.push(id);
    }

    let mut done = BTreeSet::new();
    let mut order = Vec::new();
    for (index, def) in schema.types.iter().enumerate() {
        if def.namespace == namespace {
            visit(schema, namespace, TypeId(index), &mut done, &mut order);
        }
    }
    order
}

struct Writer<'a, 'r> {
    layout: &'a Layout,
    refs: &'r mut Refs<'a>,
    code: &'r mut Code,
    /// The names every function of the module starts with.
    names: &'r Names,
    def: &'a TypeDef,
    id: TypeId,
}

impl<'a> Writer<'a, '_> {
    fn qualified(&self) -> String {
        format!("{}.{}", self.def.namespace, self.def.name)
    }

    fn body<'b>(&'b mut self, names: Names) -> Body<'a, 'b> {
        Body::new(
            self.code,
            names,
            self.refs,
            self.layout,
            WIRE,
            "b",
            "offset",
            "limit",
        )
    }

    fn open_writer(&mut self) {
        let annotation = self.refs.named(self.id);
        self.code.function(
            &format!("function {TABLE}.Write{}", self.def.name),
            &[
                "b: buffer".to_owned(),
                "offset: number".to_owned(),
                format!("value: {annotation}"),
            ],
            "number",
        );
    }

    fn open_reader(&mut self) {
        let annotation = self.refs.named(self.id);
        self.code.function(
            &format!("function {TABLE}.Read{}", self.def.name),
            &[
                "b: buffer".to_owned(),
                "offset: number".to_owned(),
                "limit: number".to_owned(),
            ],
            &format!("({annotation}, number)"),
        );
    }

    fn check_table(&mut self) {
        let what = luau::string(&self.qualified());
        self.code
            .open("if type(value) ~= \"table\" or getmetatable(value :: any) ~= nil then");
        self.code.call(
            "",
            &format!("{WIRE}.Invalid"),
            &[&what, "\"a table without a metatable\"", "value"],
        );
        self.code.close("end");
    }

    /// Writes each field of `value`, leaving the position unsettled.
    fn write_fields(body: &mut Body, fields: &[Field], owner: &str) {
        let scoped = fields.len() > SCOPED_FROM;
        for field in fields {
            let outer = body.names.clone();
            if scoped {
                body.code.open("do");
            }
            let local = body.names.fresh(&field.name);
            let annotation = body.annotation(&field.ty);
            body.code.assign(
                &format!("local {local}{annotation}"),
                &format!("value.{}", field.name),
            );
            body.write(&field.ty, &local, &format!("{owner}.{}", field.name));
            if scoped {
                body.code.close("end");
                body.names = outer;
            }
        }
    }

    /// Reads each field and returns the entries of the table they make.
    fn read_fields(body: &mut Body, layout: &Layout, fields: &[Field]) -> Vec<String> {
        let mut rest = layout.fields(fields).min_size;
        let mut entries = Vec::new();
        let scoped = fields.len() > SCOPED_FROM;
        for field in fields {
            let local = if scoped && Self::reads_with_temporaries(&field.ty) {
                let local = body.names.fresh(&field.name);
                let annotation = body.refs.type_text(&field.ty);
                body.code.line(&format!("local {local}: {annotation}"));
                let outer = body.names.clone();
                body.code.open("do");
                let read = body.read(&field.ty, "read", rest);
                body.code.line(&format!("{local} = {read}"));
                body.code.close("end");
                body.names = outer;
                local
            } else {
                body.read(&field.ty, &field.name, rest)
            };
            rest -= layout.of(&field.ty).min_size;
            entries.push(format!("{} = {local}", field.name));
        }
        entries
    }

    /// Whether reading the type makes locals besides the one that holds the value.
    fn reads_with_temporaries(ty: &Type) -> bool {
        match ty {
            Type::Bool
            | Type::String { .. }
            | Type::Bytes { .. }
            | Type::Vector2
            | Type::Vector3
            | Type::BrickColor
            | Type::DateTime
            | Type::Array { .. }
            | Type::Optional(_) => true,
            Type::Int { .. }
            | Type::Float { .. }
            | Type::Color3
            | Type::CFrame
            | Type::Instance { .. }
            | Type::Named(_) => false,
        }
    }

    fn structure(&mut self, fields: &'a [Field]) {
        let owner = self.qualified();
        self.open_writer();
        self.check_table();
        let mut body = self.body(self.names.clone());
        Self::write_fields(&mut body, fields, &owner);
        let end = body.at();
        self.code.line(&format!("return {end}"));
        self.code.close("end");
        self.code.blank();

        let annotation = self.refs.named(self.id);
        let layout = self.layout;
        self.open_reader();
        let mut body = self.body(self.names.clone());
        let entries = Self::read_fields(&mut body, layout, fields);
        let end = body.at();
        self.code
            .table(&format!("local value: {annotation} = {{"), &entries, "}");
        self.code.line(&format!("return value, {end}"));
        self.code.close("end");
        self.code.blank();
    }

    fn map(&mut self, entry: &[Field], min: u32, max: u32) {
        let owner = self.qualified();
        let (key, item) = (&entry[0].ty, entry.get(1).map(|field| &field.ty));
        self.open_writer();
        let mut body = self.body(self.names.clone());
        body.write_map(key, item, min, max, "value", &owner);
        let end = body.at();
        self.code.line(&format!("return {end}"));
        self.code.close("end");
        self.code.blank();

        let annotation = self.refs.named(self.id);
        let ahead = self.layout.of(&Type::Named(self.id)).min_size;
        self.open_reader();
        let mut body = self.body(self.names.clone());
        let value = body.read_map(&annotation, key, item, min, max, ahead, "value");
        let end = body.at();
        self.code.line(&format!("return {value}, {end}"));
        self.code.close("end");
        self.code.blank();
    }

    fn enumeration(&mut self, variants: &[String]) {
        let annotation = self.refs.named(self.id);
        let (names, indexes) = ("NAMES", "INDEXES");
        let what = luau::string(&self.qualified());

        // The tables are in a block of their own so that they do not count toward the
        // locals of the module.
        self.code.open("do");

        let quoted: Vec<String> = variants
            .iter()
            .map(|variant| luau::string(variant))
            .collect();
        self.code.table(
            &format!("local {names}: {{ {annotation} }} = {{"),
            &quoted,
            "}",
        );
        self.code.blank();
        let entries: Vec<String> = variants
            .iter()
            .enumerate()
            .map(|(index, variant)| format!("{variant} = {index}"))
            .collect();
        self.code.table(
            &format!("local {indexes}: {{ [string]: number }} = {{"),
            &entries,
            "}",
        );
        self.code.blank();

        self.open_writer();
        self.code.line(&format!("local index = {indexes}[value]"));
        self.code.open("if index == nil then");
        self.code.call(
            "",
            &format!("{WIRE}.Invalid"),
            &[&what, "\"one of its variant names\"", "value"],
        );
        self.code.close("end");
        self.code.line("buffer.writeu8(b, offset, index)");
        self.code.line("return offset + 1");
        self.code.close("end");
        self.code.blank();

        self.open_reader();
        self.code.open("if offset + 1 > limit then");
        self.code.line(&format!("{WIRE}.Fail()"));
        self.code.close("end");
        self.code.assign(
            &format!("local name: {annotation}"),
            &format!("{names}[buffer.readu8(b, offset) + 1]"),
        );
        self.code.open("if name == nil then");
        self.code.line(&format!("{WIRE}.Fail()"));
        self.code.close("end");
        self.code.line("return name, offset + 1");
        self.code.close("end");
        self.code.close("end");
        self.code.blank();
    }

    fn union(&mut self, variants: &'a [Variant]) {
        let owner = self.qualified();
        let annotation = self.refs.named(self.id);
        let layout = self.layout;
        // What every variant costs is charged with the union. A variant charges the rest.
        let least = variants
            .iter()
            .map(|variant| layout.fields(&variant.fields).min_cost)
            .min()
            .unwrap_or(0);

        self.open_writer();
        self.check_table();
        for (index, variant) in variants.iter().enumerate() {
            let keyword = if index == 0 { "if" } else { "elseif" };
            let condition = format!(
                "{keyword} value.kind == {} then",
                luau::string(&variant.name)
            );
            if index == 0 {
                self.code.open(&condition);
            } else {
                self.code.middle(&condition);
            }
            self.code
                .line(&format!("buffer.writeu8(b, offset, {index})"));
            let extra = layout.fields(&variant.fields).min_cost - least;
            if extra > 0 {
                self.code.line(&format!("{WIRE}.Charge({extra})"));
            }
            let mut body = self.body(self.names.clone());
            body.code.line("offset += 1");
            Self::write_fields(
                &mut body,
                &variant.fields,
                &format!("{owner}.{}", variant.name),
            );
            let end = body.at();
            self.code.line(&format!("return {end}"));
        }
        self.code.close("end");
        self.code.call(
            "return ",
            &format!("{WIRE}.Invalid"),
            &[
                &luau::string(&format!("{owner}.kind")),
                "\"one of its variant names\"",
                "(value :: any).kind",
            ],
        );
        self.code.close("end");
        self.code.blank();

        self.open_reader();
        self.code.open("if offset + 1 > limit then");
        self.code.line(&format!("{WIRE}.Fail()"));
        self.code.close("end");
        self.code.line("local tag = buffer.readu8(b, offset)");
        // The tag is checked first so that every branch below returns, which is what both
        // of Luau's type solvers accept.
        let last = variants.len() - 1;
        self.code.open(&if last == 0 {
            "if tag ~= 0 then".to_owned()
        } else {
            format!("if tag > {last} then")
        });
        self.code.line(&format!("{WIRE}.Fail()"));
        self.code.close("end");
        self.code.line("offset += 1");
        for (index, variant) in variants.iter().enumerate() {
            match index {
                _ if last == 0 => {}
                0 => self.code.open("if tag == 0 then"),
                _ if index < last => self.code.middle(&format!("elseif tag == {index} then")),
                _ => self.code.middle("else"),
            }
            let extent = layout.fields(&variant.fields);
            if extent.min_cost > least {
                self.code
                    .line(&format!("{WIRE}.Charge({})", extent.min_cost - least));
            }
            let mut names = self.names.clone();
            names.reserve("tag");
            let mut body = self.body(names);
            let mut entries = vec![format!("kind = {}", luau::string(&variant.name))];
            entries.extend(Self::read_fields(&mut body, layout, &variant.fields));
            let end = body.at();
            self.code
                .table(&format!("local value: {annotation} = {{"), &entries, "}");
            self.code.line(&format!("return value, {end}"));
        }
        if last > 0 {
            self.code.close("end");
        }
        self.code.close("end");
        self.code.blank();
    }
}
