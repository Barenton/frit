//! Maps and sets: how one is declared, its arguments, its bound and what can be a key.

use super::Resolver;
use crate::diagnostics::{Code, Diagnostic};
use crate::model::{Field, Type, TypeKind};
use crate::syntax::ast;

/// Whether a `type` declaration declares a map or a set. Its target is then `map` or `set`
/// with nothing after the bound, and the declaration is a type of its own, not an alias.
pub(super) fn declares_collection(declaration: &ast::Declaration) -> bool {
    let ast::Declaration::Alias(alias) = declaration else {
        return false;
    };
    let target = &alias.target;
    target.namespace.is_none()
        && matches!(target.name.text.as_str(), "map" | "set")
        && target.suffixes.is_empty()
}

impl<'a> Resolver<'a> {
    /// Reports type arguments on a type that is not a collection. Returns whether there
    /// were none.
    pub(super) fn takes_no_arguments(&mut self, file: usize, ty: &ast::Type) -> bool {
        let Some(first) = ty.arguments.first() else {
            return true;
        };
        self.error(
            Code::InvalidTypeArguments,
            file,
            first.span,
            format!("`{}` takes no type arguments", ty.name.text),
        );
        false
    }

    /// Reports a map or set written where a type is used. One has to be declared, so that
    /// it has a name in the generated code.
    pub(super) fn unnamed_collection(&mut self, file: usize, ty: &ast::Type) {
        let name = &ty.name.text;
        let example = if name == "map" {
            "type Scores = map<u16, Item>(..32)"
        } else {
            "type Seen = set<u16>(..32)"
        };
        self.push(
            Diagnostic::at(
                Code::UnnamedCollection,
                self.loaded.files[file].id,
                ty.span,
                format!("a {name} has to be declared with a name before it is used"),
            )
            .with_help(format!("write `{example}` and use that name here")),
        );
    }

    /// The kind of a declared map or set. `None` when it was reported.
    pub(super) fn collection(
        &mut self,
        file: usize,
        namespace: &'a str,
        ty: &'a ast::Type,
    ) -> Option<TypeKind> {
        let is_map = ty.name.text == "map";
        let (name, takes, example) = if is_map {
            ("map", "a key type and a value type", "map<u16, Item>(..32)")
        } else {
            ("set", "one element type", "set<u16>(..32)")
        };
        let id = self.loaded.files[file].id;
        if ty.arguments.len() != if is_map { 2 } else { 1 } {
            self.push(
                Diagnostic::at(
                    Code::InvalidTypeArguments,
                    id,
                    ty.name.span,
                    format!("`{name}` takes {takes}"),
                )
                .with_help(format!("write `{example}`")),
            );
            return None;
        }
        let Some(constraint) = ty.constraint.as_ref() else {
            self.push(
                Diagnostic::at(
                    Code::InvalidLength,
                    id,
                    ty.name.span,
                    format!("`{name}` needs a bound on how many entries it holds"),
                )
                .with_help(format!("write `{example}`")),
            );
            return None;
        };
        let (min, max) = self.length(file, constraint, true)?;

        let key_type = &ty.arguments[0];
        let (key, _) = self.resolve_type(file, namespace, key_type)?;
        if !self.can_be_key(&key) {
            let what = if is_map { "a map key" } else { "a set element" };
            self.push(
                Diagnostic::at(
                    Code::InvalidKey,
                    id,
                    key_type.span,
                    format!("{what} must be a whole number, a string or an enum"),
                )
                .with_help("Luau compares these by what they hold, and each has one encoding"),
            );
            return None;
        }
        let mut entry = vec![Field {
            name: "key".to_owned(),
            ty: key,
            origin: self.origin(file, key_type.span),
        }];

        if let Some(value_type) = ty.arguments.get(1) {
            let (value, _) = self.resolve_type(file, namespace, value_type)?;
            if matches!(value, Type::Optional(_)) {
                self.error(
                    Code::InvalidOptional,
                    file,
                    value_type.span,
                    "a map value cannot be optional, because a table cannot hold `nil`",
                );
                return None;
            }
            entry.push(Field {
                name: "value".to_owned(),
                ty: value,
                origin: self.origin(file, value_type.span),
            });
        }
        Some(TypeKind::Map { entry, min, max })
    }

    fn can_be_key(&self, ty: &Type) -> bool {
        match ty {
            Type::Int { .. } | Type::String { .. } => true,
            Type::Named(id) => self.type_ids.iter().any(|(index, candidate)| {
                candidate == id
                    && matches!(self.declarations[*index].ast, ast::Declaration::Enum(_))
            }),
            _ => false,
        }
    }
}
