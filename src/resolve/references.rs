//! Instance references: how one is written, and where one cannot go.

use super::Resolver;
use crate::diagnostics::{Code, Diagnostic};
use crate::model::{Delivery, Schema, Type};
use crate::syntax::ast;

fn is_class_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The class a type refers to, under any arrays and optionals.
fn class_of(ty: &Type) -> Option<&str> {
    match ty {
        Type::Array { element, .. } => class_of(element),
        Type::Optional(inner) => class_of(inner),
        Type::Instance { class } => class.as_deref(),
        _ => None,
    }
}

impl<'a> Resolver<'a> {
    /// `Instance` or `Instance<Class>`. `None` when it was reported.
    pub(super) fn instance(&mut self, file: usize, ty: &ast::Type) -> Option<Type> {
        let id = self.loaded.files[file].id;
        if let Some(constraint) = &ty.constraint {
            self.error(
                Code::InvalidConstraint,
                file,
                constraint.span,
                "`Instance` takes no constraint",
            );
            return None;
        }
        let class = match ty.arguments.as_slice() {
            [] => None,
            [class]
                if class.namespace.is_none()
                    && class.arguments.is_empty()
                    && class.constraint.is_none()
                    && class.suffixes.is_empty()
                    && is_class_name(&class.name.text) =>
            {
                Some(class.name.text.clone())
            }
            [first, ..] => {
                self.push(
                    Diagnostic::at(
                        Code::InvalidTypeArguments,
                        id,
                        first.span,
                        "`Instance` takes the name of one Roblox class",
                    )
                    .with_help("write `Instance<BasePart>?`, or `Instance?` for any class"),
                );
                return None;
            }
        };
        if !matches!(ty.suffixes.first(), Some(ast::Suffix::Optional(_))) {
            self.push(
                Diagnostic::at(
                    Code::RequiredReference,
                    id,
                    ty.span,
                    "an Instance reference has to be optional",
                )
                .with_help(
                    "add `?`. The receiver gets `nil` for an instance it does not have, which the sender cannot rule out",
                ),
            );
            return None;
        }
        Some(Type::Instance { class })
    }

    /// Reports an unreliable event that carries a reference, and a class whose name a
    /// declaration of the same namespace has taken.
    pub(super) fn check_references(&mut self, schema: &Schema) {
        for message in &schema.messages {
            if message.delivery == Delivery::Unreliable && schema.sends_references(message) {
                self.push(
                    Diagnostic::at(
                        Code::UnreliableReference,
                        message.origin.file,
                        message.origin.span,
                        format!(
                            "`{}` is unreliable and carries an Instance reference",
                            message.name
                        ),
                    )
                    .with_help("references travel on reliable messages. Send an ID instead, or remove `delivery: unreliable`"),
                );
            }
        }
        for def in &schema.types {
            for field in def.kind.fields() {
                let Some(class) = class_of(&field.ty) else {
                    continue;
                };
                let taken = schema
                    .types
                    .iter()
                    .any(|other| other.namespace == def.namespace && other.name == class);
                if taken {
                    self.push(
                        Diagnostic::at(
                            Code::ClassNameTaken,
                            field.origin.file,
                            field.origin.span,
                            format!(
                                "`Instance<{class}>` would mean the type `{class}` declared in namespace `{}`, not the Roblox class",
                                def.namespace
                            ),
                        )
                        .with_help(format!(
                            "rename the declaration, or move this one to another namespace. The generated types for `{}` are one module, where `{class}` is the declared type",
                            def.namespace
                        )),
                    );
                }
            }
        }
    }
}
