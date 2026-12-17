//! The statements that encode and decode a value of each type. The type codecs and the
//! message codecs are both written with these, so the two cannot drift apart.
//!
//! An encoder validates a value and writes it at `offset`. A decoder checks that the bytes
//! it is about to read are there, reads them and checks the value. Both keep a count of
//! bytes they have passed without yet adding them to `offset`, so that a run of fixed-size
//! fields costs one addition.

mod fields;
mod map;
mod read;
mod write;

use std::collections::{BTreeMap, BTreeSet};

use super::luau::{self, Code, Names};
use crate::layout::Layout;
use crate::model::{Returns, Schema, Type, TypeId};

/// How one module refers to the types and codecs of the schema, and which modules it has
/// referred to.
pub struct Refs<'a> {
    schema: &'a Schema,
    /// The namespace whose codec module is being written, and the local that holds its
    /// table.
    own_codec: Option<(&'a str, &'a str)>,
    pub type_imports: BTreeSet<&'a str>,
    pub codec_imports: BTreeSet<&'a str>,
    /// Whether anything written so far calls into the wire module. A function that only
    /// passes values to other codecs, or has none to pass, does not.
    pub uses_wire: bool,
    /// The locals for types modules whose usual name something else in the module has.
    types_locals: BTreeMap<String, String>,
}

impl<'a> Refs<'a> {
    pub fn new(schema: &'a Schema, own_codec: Option<(&'a str, &'a str)>) -> Refs<'a> {
        Refs {
            schema,
            own_codec,
            type_imports: BTreeSet::new(),
            codec_imports: BTreeSet::new(),
            uses_wire: false,
            types_locals: BTreeMap::new(),
        }
    }

    /// Picks the local of every types module around the names already taken.
    pub fn name_types_locals(&mut self, names: &mut Names) {
        for namespace in self.schema.namespaces() {
            let usual = Refs::types_local(namespace);
            let local = names.fresh(&usual);
            if local != usual {
                self.types_locals.insert(namespace.to_owned(), local);
            }
        }
    }

    /// The local this module binds a namespace's types module to.
    pub fn types_name(&self, namespace: &str) -> String {
        match self.types_locals.get(namespace) {
            Some(local) => local.clone(),
            None => Refs::types_local(namespace),
        }
    }

    /// The local a module binds a namespace's types module to, unless it has that name for
    /// something else.
    pub fn types_local(namespace: &str) -> String {
        format!("{namespace}Types")
    }

    /// The local a module binds a namespace's codec module to.
    pub fn codec_local(namespace: &str) -> String {
        format!("{namespace}Codec")
    }

    pub fn named(&mut self, id: TypeId) -> String {
        let schema = self.schema;
        let def = schema.type_def(id);
        self.type_imports.insert(&def.namespace);
        format!("{}.{}", self.types_name(&def.namespace), def.name)
    }

    pub fn type_text(&mut self, ty: &Type) -> String {
        match ty {
            Type::Bool => "boolean".to_owned(),
            Type::Int { .. } | Type::Float { .. } => "number".to_owned(),
            Type::String { .. } => "string".to_owned(),
            Type::Bytes { .. } => "buffer".to_owned(),
            Type::Vector2 => "Vector2".to_owned(),
            Type::Vector3 => "Vector3".to_owned(),
            Type::Color3 => "Color3".to_owned(),
            Type::CFrame => "CFrame".to_owned(),
            Type::BrickColor => "BrickColor".to_owned(),
            Type::DateTime => "DateTime".to_owned(),
            Type::Instance { class } => class.clone().unwrap_or_else(|| "Instance".to_owned()),
            Type::Array { element, .. } => format!("{{ {} }}", self.type_text(element)),
            Type::Optional(inner) => format!("{}?", self.type_text(inner)),
            Type::Named(id) => self.named(*id),
        }
    }

    /// The type of what a request's handler returns, or `None` when it returns nothing. A
    /// record is named by an alias, which `record_alias` writes into the module.
    pub fn returns_text(&mut self, request: &str, returns: &Returns) -> Option<String> {
        match returns {
            Returns::Nothing => None,
            Returns::Value(ty) => Some(self.type_text(ty)),
            Returns::Record(_) => Some(format!("{request}Value")),
        }
    }

    /// Declares the alias for a record a request returns. Nothing for any other request.
    pub fn record_alias(
        &mut self,
        code: &mut Code,
        keyword: &str,
        request: &str,
        returns: &Returns,
    ) {
        if let Returns::Record(fields) = returns {
            let fields: Vec<String> = fields
                .iter()
                .map(|field| format!("{}: {}", field.name, self.type_text(&field.ty)))
                .collect();
            code.table_type(&format!("{keyword} {request}Value"), &fields);
            code.blank();
        }
    }

    fn codec_function(&mut self, id: TypeId, verb: &str) -> String {
        let schema = self.schema;
        let def = schema.type_def(id);
        if let Some((_, table)) = self.own_codec.filter(|(own, _)| *own == def.namespace) {
            format!("{table}.{verb}{}", def.name)
        } else {
            self.codec_imports.insert(&def.namespace);
            format!("{}.{verb}{}", Refs::codec_local(&def.namespace), def.name)
        }
    }
}

/// The body of one encoder or decoder function.
pub struct Body<'a, 'r> {
    pub code: &'r mut Code,
    pub names: Names,
    pub refs: &'r mut Refs<'a>,
    layout: &'a Layout,
    /// The locals that hold the buffer, the position in it and, when decoding, the end of
    /// the frame.
    b: String,
    offset: String,
    limit: String,
    /// The name the module binds the wire module to.
    wire: String,
    uses_buffer: bool,
    uses_limit: bool,
    /// Bytes passed since `offset` was last brought up to date.
    pending: u64,
    /// Bytes a decoder has checked are there, counted from `offset + pending`.
    known: u64,
}

impl<'a, 'r> Body<'a, 'r> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        code: &'r mut Code,
        names: Names,
        refs: &'r mut Refs<'a>,
        layout: &'a Layout,
        wire: &str,
        b: &str,
        offset: &str,
        limit: &str,
    ) -> Body<'a, 'r> {
        Body {
            code,
            names,
            refs,
            layout,
            b: b.to_owned(),
            offset: offset.to_owned(),
            limit: limit.to_owned(),
            wire: wire.to_owned(),
            uses_buffer: false,
            uses_limit: false,
            pending: 0,
            known: 0,
        }
    }

    fn buffer(&mut self) -> String {
        self.uses_buffer = true;
        self.b.clone()
    }

    fn end(&mut self) -> String {
        self.uses_limit = true;
        self.limit.clone()
    }

    /// Whether the body refers to the buffer and to the end of the frame. A parameter that
    /// is not referred to is written with a leading underscore.
    pub fn uses(&self) -> (bool, bool) {
        (self.uses_buffer, self.uses_limit)
    }

    /// The type annotation for a local, or nothing for a scalar. Without one the old type
    /// solver widens an enum's names to `string` when a value is bound to a local.
    pub fn annotation(&mut self, ty: &Type) -> String {
        match ty {
            Type::Array { .. } | Type::Optional(_) | Type::Named(_) => {
                format!(": {}", self.refs.type_text(ty))
            }
            _ => String::new(),
        }
    }

    /// Where the next byte goes or comes from.
    pub fn at(&self) -> String {
        self.plus(0)
    }

    fn plus(&self, extra: u64) -> String {
        match self.pending.saturating_add(extra) {
            0 => self.offset.clone(),
            bytes => format!("{} + {}", self.offset, luau::count(bytes)),
        }
    }

    fn advance(&mut self, bytes: u64) {
        self.pending += bytes;
        self.known = self.known.saturating_sub(bytes);
    }

    /// Brings `offset` up to date.
    pub fn settle(&mut self) {
        if self.pending > 0 {
            self.code
                .line(&format!("{} += {}", self.offset, self.pending));
            self.pending = 0;
        }
    }

    /// Declares that a decoder's caller has checked this many bytes.
    pub fn assume(&mut self, bytes: u64) {
        self.known = bytes;
    }

    /// A member of the wire module, which the module then has to require.
    fn wire_member(&mut self, member: &str) -> String {
        self.refs.uses_wire = true;
        format!("{}.{member}", self.wire)
    }

    fn fail(&mut self) {
        let fail = self.wire_member("Fail");
        self.code.line(&format!("{fail}()"));
    }

    fn fail_if(&mut self, conditions: &[String]) {
        self.code.if_any(conditions);
        self.fail();
        self.code.close("end");
    }

    fn invalid_if(&mut self, conditions: &[String], what: &str, expected: &str, value: &str) {
        self.code.if_any(conditions);
        let invalid = self.wire_member("Invalid");
        self.code.call(
            "",
            &invalid,
            &[&luau::string(what), &luau::string(expected), value],
        );
        self.code.close("end");
    }

    pub fn charge(&mut self, amount: &str) {
        let charge = self.wire_member("Charge");
        self.code.line(&format!("{charge}({amount})"));
    }

    /// Checks that `need` bytes are there, unless an earlier check covers them. The check
    /// asks for `ahead` bytes, the least the rest of the run can take, so that one check
    /// serves the fields that follow.
    fn ensure(&mut self, need: u64, ahead: u64) {
        if self.known >= need {
            return;
        }
        let bytes = need.max(ahead);
        let condition = format!("{} > {}", self.plus(bytes), self.end());
        self.fail_if(&[condition]);
        self.known = bytes;
    }
}

/// The decode cost of the elements an array holds beyond its minimum, as an expression.
/// The minimum is part of the cost the enclosing value has already been charged.
fn beyond_minimum(count: &str, min: u32, element_cost: u64) -> String {
    match (min, element_cost) {
        (0, 1) => count.to_owned(),
        (0, cost) => format!("{count} * {}", luau::count(cost)),
        (min, 1) => format!("{count} - {min}"),
        (min, cost) => format!("({count} - {min}) * {}", luau::count(cost)),
    }
}
