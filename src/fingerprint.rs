//! The protocol fingerprint and the canonical description it is the digest of.

use std::collections::BTreeMap;
use std::fmt::Write;

use sha2::{Digest, Sha256};

use crate::layout::Limits;
use crate::model::{ArrayLength, Field, Returns, Schema, Type, TypeKind};

pub const WIRE_VERSION: u8 = 2;
/// How many bytes of the digest make up the fingerprint.
pub const FINGERPRINT_BYTES: usize = 16;

/// The canonical description: the wire version, the limits, the types the messages use and
/// the messages, in ascending ID order. `ids` is parallel to the schema's messages.
pub fn describe(schema: &Schema, ids: &[u32], limits: &Limits) -> String {
    let mut order: Vec<usize> = (0..schema.messages.len()).collect();
    order.sort_by_key(|index| ids[*index]);

    let mut writer = Writer {
        schema,
        numbers: BTreeMap::new(),
        by_form: BTreeMap::new(),
        lines: Vec::new(),
    };
    let mut messages = String::new();
    for index in order {
        let message = &schema.messages[index];
        let _ = write!(
            messages,
            "message {} {} {} {} ({})",
            ids[index],
            message.qualified_name(),
            message.from.as_str(),
            message.delivery.as_str(),
            writer.fields(message.data())
        );
        if let Some(request) = &message.request {
            let returns = match &request.returns {
                Returns::Nothing => "()".to_owned(),
                // An empty table is a value, which costs something to decode.
                Returns::Record(fields) if fields.is_empty() => "{}".to_owned(),
                Returns::Value(ty) => writer.ty(ty),
                Returns::Record(fields) => format!("({})", writer.fields(fields)),
            };
            let _ = write!(messages, " returns {returns}");
        }
        messages.push('\n');
    }

    let mut out = format!("frit-wire {WIRE_VERSION}\n");
    let _ = writeln!(
        out,
        "limits {} {} {} {} {} {} {}",
        limits.unreliable_packet,
        limits.reliable_packet_to_server,
        limits.reliable_packet_to_client,
        limits.frames_to_server,
        limits.frames_to_client,
        limits.decode_cost_to_server,
        limits.decode_cost_to_client
    );
    for (number, line) in writer.lines.iter().enumerate() {
        let _ = writeln!(out, "type {number} {line}");
    }
    out.push_str(&messages);
    out
}

pub fn digest(description: &str) -> [u8; FINGERPRINT_BYTES] {
    let hash = Sha256::digest(description.as_bytes());
    let mut fingerprint = [0; FINGERPRINT_BYTES];
    fingerprint.copy_from_slice(&hash[..FINGERPRINT_BYTES]);
    fingerprint
}

pub fn hex(fingerprint: &[u8]) -> String {
    fingerprint.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

struct Writer<'a> {
    schema: &'a Schema,
    /// The number of each declared type the walk has finished.
    numbers: BTreeMap<usize, usize>,
    /// Types are identified by their written form, so two declarations with the same form
    /// share one number.
    by_form: BTreeMap<String, usize>,
    lines: Vec<String>,
}

impl Writer<'_> {
    fn fields(&mut self, fields: &[Field]) -> String {
        let mut out = String::new();
        for (index, field) in fields.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let _ = write!(out, "{}:{}", field.name, self.ty(&field.ty));
        }
        out
    }

    fn ty(&mut self, ty: &Type) -> String {
        match ty {
            Type::Bool => "bool".to_owned(),
            Type::Int { kind, min, max } => {
                if (*min, *max) == (kind.min(), kind.max()) {
                    kind.name().to_owned()
                } else {
                    format!("{}({min}..{max})", kind.name())
                }
            }
            Type::Float { kind, min, max } => {
                if (*min, *max) == (-kind.max(), kind.max()) {
                    kind.name().to_owned()
                } else {
                    format!(
                        "{}({:016x}..{:016x})",
                        kind.name(),
                        min.to_bits(),
                        max.to_bits()
                    )
                }
            }
            Type::String { min, max } => format!("string({min}..{max})"),
            Type::Bytes { min, max } => format!("bytes({min}..{max})"),
            Type::Vector2 => "Vector2".to_owned(),
            Type::Vector3 => "Vector3".to_owned(),
            Type::Color3 => "Color3".to_owned(),
            Type::CFrame => "CFrame".to_owned(),
            Type::BrickColor => "BrickColor".to_owned(),
            Type::DateTime => "DateTime".to_owned(),
            Type::Instance { class: Some(class) } => format!("Instance<{class}>"),
            Type::Instance { class: None } => "Instance".to_owned(),
            Type::Array { element, length } => match length {
                ArrayLength::Fixed(count) => format!("{}[{count}]", self.ty(element)),
                ArrayLength::Range(min, max) => format!("{}[{min}..{max}]", self.ty(element)),
            },
            Type::Optional(inner) => format!("{}?", self.ty(inner)),
            Type::Named(id) => format!("#{}", self.named(id.0)),
        }
    }

    /// The number of a declared type. It is assigned when the walk finishes the type for the
    /// first time, so a type line only refers to lower numbers.
    fn named(&mut self, id: usize) -> usize {
        if let Some(number) = self.numbers.get(&id) {
            return *number;
        }
        let schema = self.schema;
        let form = match &schema.types[id].kind {
            TypeKind::Struct(fields) => format!("{{{}}}", self.fields(fields)),
            TypeKind::Enum(variants) => format!("enum({})", variants.join(",")),
            TypeKind::Union(variants) => {
                let mut out = String::from("union(");
                for (index, variant) in variants.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str(&variant.name);
                    if !variant.fields.is_empty() {
                        let _ = write!(out, "{{{}}}", self.fields(&variant.fields));
                    }
                }
                out.push(')');
                out
            }
            TypeKind::Map { entry, min, max } => {
                let kind = if entry.len() == 2 { "map" } else { "set" };
                let types: Vec<String> = entry.iter().map(|field| self.ty(&field.ty)).collect();
                format!("{kind}<{}>({min}..{max})", types.join(","))
            }
        };

        let number = match self.by_form.get(&form) {
            Some(number) => *number,
            None => {
                let number = self.lines.len();
                self.by_form.insert(form.clone(), number);
                self.lines.push(form);
                number
            }
        };
        self.numbers.insert(id, number);
        number
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_is_the_start_of_sha_256() {
        // The SHA-256 of the empty string starts e3b0c442 98fc1c14 9afbf4c8 996fb924.
        assert_eq!(hex(&digest("")), "e3b0c44298fc1c149afbf4c8996fb924");
        assert_eq!(hex(&digest("abc")), "ba7816bf8f01cfea414140de5dae2223");
    }
}
