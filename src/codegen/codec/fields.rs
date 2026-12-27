//! The fields of a table: a struct's, a union variant's, or those of the tuple a request
//! returns.

use super::Body;
use crate::model::{ArrayLength, Field, Type};

/// A table with more fields than this keeps the locals of each field in a block, so that
/// the function stays under the 200 locals a Luau function can hold. A field takes up to
/// four.
const SCOPED_FROM: usize = 32;

/// A Luau function can have 200 locals and 255 registers, and every nested array takes some of
/// both for as long as its elements are read. A field that would bring its function past this
/// many registers is read in one of its own. Up to five of an array's are three locals, so
/// this keeps the locals under their limit too.
const REGISTERS: usize = 230;

impl Body<'_, '_> {
    /// Refuses a value that is not a plain table, before anything reads a field from it.
    pub fn check_table(&mut self, value: &str, what: &str) {
        let conditions = [
            format!("type({value}) ~= \"table\""),
            format!("getmetatable({value} :: any) ~= nil"),
        ];
        self.invalid_if(&conditions, what, "a table without a metatable", value);
    }

    /// Writes each field of the table in the local `value`, leaving the position unsettled.
    /// `prefix` goes before a field's name in the error a bad one throws.
    pub fn write_fields(&mut self, fields: &[Field], value: &str, prefix: &str) {
        let scoped = fields.len() > SCOPED_FROM;
        for field in fields {
            let outer = self.names.clone();
            if scoped {
                self.code.open("do");
            }
            let local = self.names.fresh(&field.name);
            let annotation = self.annotation(&field.ty);
            self.code.assign(
                &format!("local {local}{annotation}"),
                &format!("{value}.{}", field.name),
            );
            self.write(&field.ty, &local, &format!("{prefix}{}", field.name));
            if scoped {
                self.code.close("end");
                self.names = outer;
            }
        }
    }

    /// Reads each field and returns the entries of the table they make.
    pub fn read_fields(&mut self, fields: &[Field]) -> Vec<String> {
        let mut rest = self.layout.fields(fields).min_size;
        let mut entries = Vec::new();
        let scoped = fields.len() > SCOPED_FROM;
        let mut held = 0;
        for field in fields {
            let apart = held + registers_to_read(&field.ty) > REGISTERS;
            let local = if apart || (scoped && reads_with_temporaries(&field.ty)) {
                let local = self.names.fresh(&field.name);
                let annotation = self.refs.type_text(&field.ty);
                self.code.line(&format!("local {local}: {annotation}"));
                let outer = self.names.clone();
                self.code.open("do");
                if apart {
                    // The buffer and the position in it are still the outer function's.
                    let function = self.names.fresh("readField");
                    self.code.open(&format!("local function {function}()"));
                    let read = self.read(&field.ty, "read", rest);
                    self.code.line(&format!("return {read}"));
                    self.code.close("end");
                    self.code.line(&format!("{local} = {function}()"));
                } else {
                    let read = self.read(&field.ty, "read", rest);
                    self.code.line(&format!("{local} = {read}"));
                }
                self.code.close("end");
                self.names = outer;
                held += 1;
                local
            } else {
                held += locals_left(&field.ty);
                self.read(&field.ty, &field.name, rest)
            };
            // A total that saturated is less than the sum of its parts.
            rest = rest.saturating_sub(self.layout.of(&field.ty).min_size);
            entries.push(format!("{} = {local}", field.name));
        }
        entries
    }
}

/// Whether reading the type makes locals besides the one that holds the value.
fn reads_with_temporaries(ty: &Type) -> bool {
    locals_left(ty) > 1
}

/// The most locals that reading the type leaves in the block it is read in, the value among
/// them.
fn locals_left(ty: &Type) -> usize {
    match ty {
        Type::Int { .. }
        | Type::Float { .. }
        | Type::Color3
        | Type::CFrame
        | Type::Instance { .. }
        | Type::Named(_) => 1,
        Type::Bool
        | Type::String { .. }
        | Type::Bytes { .. }
        | Type::BrickColor
        | Type::DateTime
        | Type::Array { .. }
        | Type::Optional(_) => 2,
        Type::Vector2 => 3,
        Type::Vector3 => 4,
    }
}

/// The most registers that reading the type takes at once, rounded up.
fn registers_to_read(ty: &Type) -> usize {
    match ty {
        // The array and the three of its loop, and the count when that is read.
        Type::Array { element, length } => {
            let count = usize::from(matches!(length, ArrayLength::Range(..)));
            4 + count + registers_to_read(element)
        }
        Type::Optional(inner) => 2 + registers_to_read(inner),
        // Up to four locals and a call with its arguments.
        _ => 10,
    }
}
