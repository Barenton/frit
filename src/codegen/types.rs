//! The Luau types of one namespace: its structs, enums, unions and aliases.
//!
//! The output is laid out the way StyLua would lay it out, so that a project which formats
//! its generated code sees no changes.

use std::collections::BTreeSet;
use std::fmt::Write;

use super::luau::LINE_WIDTH;
use super::HEADER;
use crate::model::{Field, Schema, Type, TypeKind};

/// The module for a namespace, or `None` if the namespace declares no types.
pub fn module(schema: &Schema, namespace: &str) -> Option<String> {
    let mut printer = Printer {
        schema,
        namespace,
        imports: BTreeSet::new(),
    };

    // Structs, enums, unions and aliases together, in byte order of name.
    let mut declarations: Vec<(&str, String)> = Vec::new();
    for def in schema.types.iter().filter(|def| def.namespace == namespace) {
        let body = match &def.kind {
            TypeKind::Struct(fields) => printer.table(fields, None, 0),
            TypeKind::Enum(variants) => literals(&def.name, variants),
            TypeKind::Map { entry, .. } => {
                let key = printer.ty(&entry[0].ty);
                let value = match entry.get(1) {
                    Some(value) => printer.ty(&value.ty),
                    None => "true".to_owned(),
                };
                let one_line = format!(" {{ [{key}]: {value} }}");
                if "export type  =".len() + def.name.len() + one_line.len() <= LINE_WIDTH {
                    one_line
                } else {
                    // Where StyLua puts a table type that does not fit beside its name.
                    format!("\n\t{{\n\t\t[{key}]: {value},\n\t}}")
                }
            }
            TypeKind::Union(variants) => match variants.as_slice() {
                [only] => printer.table(&only.fields, Some(&only.name), 0),
                // Every variant is written out in full, whatever its length. StyLua keeps a
                // table type that is already on several lines, while its choice between one
                // line and several depends on more than the width.
                _ => {
                    let mut out = String::new();
                    for (index, variant) in variants.iter().enumerate() {
                        let lead = if index == 0 { "" } else { "| " };
                        let table = printer.table(&variant.fields, Some(&variant.name), 1);
                        let _ = write!(out, "\n\t{lead}{table}");
                    }
                    out
                }
            },
        };
        declarations.push((&def.name, body));
    }
    for alias in schema
        .aliases
        .iter()
        .filter(|alias| alias.namespace == namespace)
    {
        let target = printer.ty(&alias.target);
        let one_line = "export type  = ".len() + alias.name.len() + target.len();
        let lead = if one_line <= LINE_WIDTH { " " } else { "\n\t" };
        declarations.push((&alias.name, format!("{lead}{target}")));
    }
    if declarations.is_empty() {
        return None;
    }
    declarations.sort_by(|a, b| a.0.cmp(b.0));

    let mut out = String::from(HEADER);
    out.push('\n');
    for import in &printer.imports {
        let _ = writeln!(out, "local {import} = require(script.Parent.{import})");
    }
    if !printer.imports.is_empty() {
        out.push('\n');
    }
    for (name, body) in declarations {
        let _ = writeln!(out, "export type {name} ={body}\n");
    }
    out.push_str("return table.freeze({})\n");
    Some(out)
}

/// What follows `export type Name =` for an enum: the names on one line if that fits, and one
/// per line otherwise.
fn literals(name: &str, variants: &[String]) -> String {
    let quoted: Vec<String> = variants
        .iter()
        .map(|variant| format!("\"{variant}\""))
        .collect();
    let one_line = format!(" {}", quoted.join(" | "));
    if "export type  =".len() + name.len() + one_line.len() <= LINE_WIDTH {
        return one_line;
    }
    let mut out = String::new();
    for (index, literal) in quoted.iter().enumerate() {
        let lead = if index == 0 { "" } else { "| " };
        let _ = write!(out, "\n\t{lead}{literal}");
    }
    out
}

struct Printer<'a> {
    schema: &'a Schema,
    namespace: &'a str,
    /// The other namespaces whose types this module names.
    imports: BTreeSet<&'a str>,
}

impl<'a> Printer<'a> {
    fn ty(&mut self, ty: &Type) -> String {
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
            Type::Array { element, .. } => format!("{{ {} }}", self.ty(element)),
            Type::Optional(inner) => format!("{}?", self.ty(inner)),
            Type::Named(id) => {
                let schema = self.schema;
                let def = schema.type_def(*id);
                if def.namespace == self.namespace {
                    def.name.clone()
                } else {
                    self.imports.insert(&def.namespace);
                    format!("{}.{}", def.namespace, def.name)
                }
            }
        }
    }

    fn members(&mut self, fields: &[Field], kind: Option<&str>) -> Vec<String> {
        let mut members: Vec<String> = kind
            .into_iter()
            .map(|kind| format!("kind: \"{kind}\""))
            .collect();
        for field in fields {
            members.push(format!("{}: {}", field.name, self.ty(&field.ty)));
        }
        members
    }

    /// A table type with one member per line, its braces indented by `depth` tabs.
    ///
    /// StyLua moves a declaration's whole table under the `=` when a member's line is over
    /// the width. It counts each tab of that line as one column, and the first member's
    /// line as one column longer than it is. Both were found by running it.
    fn table(&mut self, fields: &[Field], kind: Option<&str>, depth: usize) -> String {
        let members = self.members(fields, kind);
        let hangs = depth == 0
            && members.iter().enumerate().any(|(index, member)| {
                let first = usize::from(index == 0);
                "\t,".len() + member.len() + first > LINE_WIDTH
            });
        let depth = if hangs { 1 } else { depth };
        let indent = "\t".repeat(depth);
        let mut out = String::from(match (hangs, depth) {
            (true, _) => "\n\t{\n",
            (false, 0) => " {\n",
            (false, _) => "{\n",
        });
        for member in members {
            let _ = writeln!(out, "{indent}\t{member},");
        }
        let _ = write!(out, "{indent}}}");
        out
    }
}
