//! Type declarations and type expressions: built-in types and their bounds, aliases, and the
//! rules about optionals and arrays.

use super::collections::declares_collection;
use super::{AliasState, Resolved, Resolver};
use crate::diagnostics::{Code, Diagnostic};
use crate::model::{
    ArrayLength, Field, FloatKind, IntKind, Type, TypeDef, TypeKind, Variant, MAX_FIELDS,
    MAX_LENGTH, MAX_NESTING, MAX_VARIANTS,
};
use crate::syntax::ast::{self, BoundKind, MessageKind, NumberValue};

#[derive(Clone, Copy)]
pub(super) enum Builtin {
    Bool,
    Int(IntKind),
    Float(FloatKind),
    String,
    Bytes,
    Vector2,
    Vector3,
    Color3,
    CFrame,
    BrickColor,
    DateTime,
    Map,
    Set,
    Instance,
}

pub(super) fn builtin(name: &str) -> Option<Builtin> {
    Some(match name {
        "bool" => Builtin::Bool,
        "u8" => Builtin::Int(IntKind::U8),
        "u16" => Builtin::Int(IntKind::U16),
        "u32" => Builtin::Int(IntKind::U32),
        "i8" => Builtin::Int(IntKind::I8),
        "i16" => Builtin::Int(IntKind::I16),
        "i32" => Builtin::Int(IntKind::I32),
        "f32" => Builtin::Float(FloatKind::F32),
        "f64" => Builtin::Float(FloatKind::F64),
        "string" => Builtin::String,
        "bytes" => Builtin::Bytes,
        "Vector2" => Builtin::Vector2,
        "Vector3" => Builtin::Vector3,
        "Color3" => Builtin::Color3,
        "CFrame" => Builtin::CFrame,
        "BrickColor" => Builtin::BrickColor,
        "DateTime" => Builtin::DateTime,
        "map" => Builtin::Map,
        "set" => Builtin::Set,
        "Instance" => Builtin::Instance,
        _ => return None,
    })
}

impl<'a> Resolver<'a> {
    pub(super) fn type_def(&mut self, index: usize) -> TypeDef {
        let declared = &self.declarations[index];
        let (file, namespace, declaration) = (declared.file, declared.namespace, declared.ast);
        let name = declaration.name();

        let kind = match declaration {
            ast::Declaration::Struct(declaration) => {
                if declaration.fields.is_empty() {
                    self.error(
                        Code::EmptyDeclaration,
                        file,
                        name.span,
                        format!("struct `{}` needs at least one field", name.text),
                    );
                }
                self.check_field_count(file, name, declaration.fields.len(), "struct");
                TypeKind::Struct(self.fields(file, namespace, &declaration.fields))
            }
            ast::Declaration::Enum(declaration) => {
                self.check_variant_count(file, name, declaration.variants.len(), "enum");
                TypeKind::Enum(
                    declaration
                        .variants
                        .iter()
                        .map(|variant| variant.text.clone())
                        .collect(),
                )
            }
            ast::Declaration::Union(declaration) => {
                self.check_variant_count(file, name, declaration.variants.len(), "union");
                let mut variants = Vec::new();
                for variant in &declaration.variants {
                    let fields = match &variant.fields {
                        Some(fields) => {
                            if fields.is_empty() {
                                self.push(
                                    Diagnostic::at(
                                        Code::EmptyDeclaration,
                                        self.loaded.files[file].id,
                                        variant.name.span,
                                        format!(
                                            "variant `{}` has braces but no fields",
                                            variant.name.text
                                        ),
                                    )
                                    .with_help("remove the braces for a variant without data"),
                                );
                            }
                            self.check_field_count(file, &variant.name, fields.len(), "variant");
                            self.fields(file, namespace, fields)
                        }
                        None => Vec::new(),
                    };
                    variants.push(Variant {
                        name: variant.name.text.clone(),
                        fields,
                    });
                }
                TypeKind::Union(variants)
            }
            // One that was reported is left without an entry. The schema is not used then.
            ast::Declaration::Alias(declaration) => self
                .collection(file, namespace, &declaration.target)
                .unwrap_or(TypeKind::Map {
                    entry: Vec::new(),
                    min: 0,
                    max: 0,
                }),
            ast::Declaration::Message(_) => {
                unreachable!("a message does not get a type ID")
            }
        };

        TypeDef {
            namespace: namespace.to_owned(),
            name: name.text.clone(),
            kind,
            origin: self.origin(file, name.span),
        }
    }

    pub(super) fn check_variant_count(
        &mut self,
        file: usize,
        name: &ast::Name,
        count: usize,
        what: &str,
    ) {
        if count == 0 {
            self.error(
                Code::EmptyDeclaration,
                file,
                name.span,
                format!("{what} `{}` needs at least one variant", name.text),
            );
        } else if count > MAX_VARIANTS {
            self.error(
                Code::TooManyVariants,
                file,
                name.span,
                format!(
                    "{what} `{}` has {count} variants, and the most it can have is {MAX_VARIANTS}",
                    name.text
                ),
            );
        }
    }

    pub(super) fn check_field_count(
        &mut self,
        file: usize,
        name: &ast::Name,
        count: usize,
        what: &str,
    ) {
        if count > MAX_FIELDS {
            self.push(
                Diagnostic::at(
                    Code::TooManyFields,
                    self.loaded.files[file].id,
                    name.span,
                    format!(
                        "{what} `{}` has {count} fields, and the most it can have is {MAX_FIELDS}",
                        name.text
                    ),
                )
                .with_help("move some of the fields into a struct of their own"),
            );
        }
    }

    /// The fields that resolved. One that did not has been reported, and the schema will not
    /// be used.
    pub(super) fn fields(
        &mut self,
        file: usize,
        namespace: &'a str,
        fields: &'a [ast::Field],
    ) -> Vec<Field> {
        let mut resolved = Vec::new();
        for field in fields {
            if let Some((ty, _)) = self.resolve_type(file, namespace, &field.ty) {
                resolved.push(Field {
                    name: field.name.text.clone(),
                    ty,
                    origin: self.origin(file, field.name.span),
                });
            }
        }
        resolved
    }

    pub(super) fn alias_type(&mut self, index: usize) -> Resolved {
        // An alias names at most one other alias, as the base of its target, so the aliases
        // it depends on form a chain. Walking it here keeps the call stack flat however long
        // the chain is.
        let mut chain = Vec::new();
        let mut current = index;
        loop {
            match self.aliases.get(&current) {
                Some(AliasState::Done(_)) => break,
                Some(AliasState::Resolving) => {
                    let declared = &self.declarations[current];
                    let name = declared.ast.name();
                    self.error(
                        Code::RecursiveType,
                        declared.file,
                        name.span,
                        format!("type `{}` is defined in terms of itself", name.text),
                    );
                    for member in chain {
                        self.aliases.insert(member, AliasState::Done(None));
                    }
                    return None;
                }
                None => {}
            }
            self.aliases.insert(current, AliasState::Resolving);
            chain.push(current);

            let declared = &self.declarations[current];
            let ast::Declaration::Alias(alias) = declared.ast else {
                unreachable!("only aliases are resolved as aliases");
            };
            let is_builtin =
                alias.target.namespace.is_none() && builtin(&alias.target.name.text).is_some();
            let next = self
                .lookup(declared.namespace, &alias.target)
                .filter(|_| !is_builtin)
                .filter(|next| {
                    let target = self.declarations[*next].ast;
                    matches!(target, ast::Declaration::Alias(_)) && !declares_collection(target)
                });
            match next {
                Some(next) => current = next,
                None => break,
            }
        }

        for member in chain.into_iter().rev() {
            let declared = &self.declarations[member];
            let ast::Declaration::Alias(alias) = declared.ast else {
                unreachable!("only aliases are resolved as aliases");
            };
            let resolved = self.resolve_type(declared.file, declared.namespace, &alias.target);
            self.aliases.insert(member, AliasState::Done(resolved));
        }
        match self.aliases.get(&index) {
            Some(AliasState::Done(resolved)) => resolved.clone(),
            _ => None,
        }
    }

    pub(super) fn resolve_type(
        &mut self,
        file: usize,
        namespace: &'a str,
        ty: &'a ast::Type,
    ) -> Resolved {
        let (mut resolved, mut levels) = self.resolve_base(file, namespace, ty)?;

        for suffix in &ty.suffixes {
            match suffix {
                ast::Suffix::Optional(span) => {
                    if matches!(resolved, Type::Optional(_)) {
                        self.error(
                            Code::InvalidOptional,
                            file,
                            *span,
                            "an optional cannot be optional again, because Luau has one `nil`",
                        );
                        return None;
                    }
                    resolved = Type::Optional(Box::new(resolved));
                }
                ast::Suffix::Array(bound) => {
                    if matches!(resolved, Type::Optional(_)) {
                        self.push(
                            Diagnostic::at(
                                Code::InvalidOptional,
                                self.loaded.files[file].id,
                                bound.span,
                                "an array element cannot be optional, because a Luau array cannot hold `nil`",
                            )
                            .with_help("make the array optional, or wrap the element in a struct"),
                        );
                        return None;
                    }
                    let length = self.array_length(file, bound)?;
                    resolved = Type::Array {
                        element: Box::new(resolved),
                        length,
                    };
                }
            }
            levels += 1;
            if levels > MAX_NESTING {
                self.error(
                    Code::NestingTooDeep,
                    file,
                    ty.span,
                    format!("this type nests more than {MAX_NESTING} levels deep"),
                );
                return None;
            }
        }
        Some((resolved, levels))
    }

    pub(super) fn resolve_base(
        &mut self,
        file: usize,
        namespace: &'a str,
        ty: &'a ast::Type,
    ) -> Resolved {
        if ty.namespace.is_none() {
            if let Some(kind) = builtin(&ty.name.text) {
                if matches!(kind, Builtin::Map | Builtin::Set) {
                    self.unnamed_collection(file, ty);
                    return None;
                }
                if matches!(kind, Builtin::Instance) {
                    return self.instance(file, ty).map(|resolved| (resolved, 0));
                }
                if !self.takes_no_arguments(file, ty) {
                    return None;
                }
                return self
                    .builtin_type(file, kind, ty)
                    .map(|resolved| (resolved, 0));
            }
        }

        if !self.takes_no_arguments(file, ty) {
            return None;
        }

        let target_namespace = ty
            .namespace
            .as_ref()
            .map_or(namespace, |name| name.text.as_str());
        let name = &ty.name.text;
        let span = ty
            .namespace
            .as_ref()
            .map_or(ty.name.span, |qualifier| qualifier.span.to(ty.name.span));

        let Some(index) = self.lookup(namespace, ty) else {
            let known_namespace = self
                .by_name
                .keys()
                .any(|(candidate, _)| *candidate == target_namespace);
            let message = if known_namespace || ty.namespace.is_none() {
                format!("no type named `{name}` in namespace `{target_namespace}`")
            } else {
                format!("no namespace named `{target_namespace}`")
            };
            self.error(Code::UnresolvedName, file, span, message);
            return None;
        };

        let declared = &self.declarations[index];
        let (declaring_file, declaration) = (declared.file, declared.ast);
        if declaring_file != file {
            if !self.loaded.files[file]
                .imports
                .contains(&Some(declaring_file))
            {
                let path = &self.sources.get(self.loaded.files[declaring_file].id).path;
                let help =
                    format!("`{name}` is declared in `{path}`, which this file does not import");
                self.push(
                    Diagnostic::at(
                        Code::UnresolvedName,
                        self.loaded.files[file].id,
                        span,
                        format!("`{name}` is not visible from this file"),
                    )
                    .with_help(help),
                );
                return None;
            }
            self.used_imports.insert((file, declaring_file));
        }

        if let Some(constraint) = &ty.constraint {
            self.push(
                Diagnostic::at(
                    Code::InvalidConstraint,
                    self.loaded.files[file].id,
                    constraint.span,
                    format!("`{name}` is a declared type and takes no constraint"),
                )
                .with_help("write the constraint where the type is declared"),
            );
            return None;
        }

        match declaration {
            ast::Declaration::Alias(_) if !declares_collection(declaration) => {
                match self.aliases.get(&index) {
                    Some(AliasState::Done(resolved)) => resolved.clone(),
                    _ => self.alias_type(index),
                }
            }
            ast::Declaration::Message(message) => {
                self.error(
                    Code::NotAType,
                    file,
                    span,
                    format!(
                        "`{name}` is {}, not a type",
                        match message.kind {
                            MessageKind::Event => "an event",
                            MessageKind::Request => "a request",
                        }
                    ),
                );
                None
            }
            // A declaration without an ID is the second of two with one name, which has been
            // reported.
            _ => self.type_ids.get(&index).map(|id| (Type::Named(*id), 0)),
        }
    }

    pub(super) fn builtin_type(
        &mut self,
        file: usize,
        kind: Builtin,
        ty: &ast::Type,
    ) -> Option<Type> {
        let name = &ty.name.text;
        let constraint = ty.constraint.as_ref();
        match kind {
            Builtin::Bool
            | Builtin::Vector2
            | Builtin::Vector3
            | Builtin::Color3
            | Builtin::CFrame
            | Builtin::BrickColor
            | Builtin::DateTime => {
                if let Some(constraint) = constraint {
                    self.error(
                        Code::InvalidConstraint,
                        file,
                        constraint.span,
                        format!("`{name}` takes no constraint"),
                    );
                    return None;
                }
                Some(match kind {
                    Builtin::Bool => Type::Bool,
                    Builtin::Vector2 => Type::Vector2,
                    Builtin::Vector3 => Type::Vector3,
                    Builtin::Color3 => Type::Color3,
                    Builtin::BrickColor => Type::BrickColor,
                    Builtin::DateTime => Type::DateTime,
                    _ => Type::CFrame,
                })
            }
            Builtin::Map | Builtin::Set | Builtin::Instance => {
                unreachable!("a map, a set or a reference is resolved before this")
            }
            Builtin::Int(kind) => {
                let (min, max) = match constraint {
                    Some(constraint) => self.int_range(file, kind, constraint)?,
                    None => (kind.min(), kind.max()),
                };
                Some(Type::Int { kind, min, max })
            }
            Builtin::Float(kind) => {
                let (min, max) = match constraint {
                    Some(constraint) => self.float_range(file, kind, constraint)?,
                    None => (-kind.max(), kind.max()),
                };
                Some(Type::Float { kind, min, max })
            }
            Builtin::String => {
                let (min, max) = match constraint {
                    Some(constraint) => self.length(file, constraint, true)?,
                    None => (0, 255),
                };
                Some(Type::String { min, max })
            }
            Builtin::Bytes => {
                let Some(constraint) = constraint else {
                    self.push(
                        Diagnostic::at(
                            Code::InvalidLength,
                            self.loaded.files[file].id,
                            ty.name.span,
                            "`bytes` needs a length bound",
                        )
                        .with_help("write `bytes(1024)` or `bytes(16..1024)`"),
                    );
                    return None;
                };
                let (min, max) = self.length(file, constraint, true)?;
                Some(Type::Bytes { min, max })
            }
        }
    }

    pub(super) fn int_range(
        &mut self,
        file: usize,
        kind: IntKind,
        constraint: &ast::Bound,
    ) -> Option<(i64, i64)> {
        let BoundKind::Range(low, high) = &constraint.kind else {
            self.push(
                Diagnostic::at(
                    Code::InvalidRange,
                    self.loaded.files[file].id,
                    constraint.span,
                    "a numeric constraint is a range",
                )
                .with_help("write both ends, as in `0..35`, or leave one out, as in `..35`"),
            );
            return None;
        };

        let end = |resolver: &mut Self, number: &Option<ast::Number>, default: i64| match number {
            None => Some(default),
            Some(number) => match number.value {
                NumberValue::Integer(value) if (kind.min()..=kind.max()).contains(&value) => {
                    Some(value)
                }
                NumberValue::Integer(value) => {
                    resolver.error(
                        Code::InvalidRange,
                        file,
                        number.span,
                        format!(
                            "{value} is outside the range of `{}`, {} to {}",
                            kind.name(),
                            kind.min(),
                            kind.max()
                        ),
                    );
                    None
                }
                NumberValue::Decimal(_) => {
                    resolver.error(
                        Code::InvalidRange,
                        file,
                        number.span,
                        format!("a range on `{}` takes whole numbers", kind.name()),
                    );
                    None
                }
            },
        };
        let min = end(self, low, kind.min());
        let max = end(self, high, kind.max());
        let (min, max) = (min?, max?);
        if min > max {
            self.error(
                Code::InvalidRange,
                file,
                constraint.span,
                format!("the lower end, {min}, is above the upper end, {max}"),
            );
            return None;
        }
        Some((min, max))
    }

    pub(super) fn float_range(
        &mut self,
        file: usize,
        kind: FloatKind,
        constraint: &ast::Bound,
    ) -> Option<(f64, f64)> {
        let BoundKind::Range(low, high) = &constraint.kind else {
            self.push(
                Diagnostic::at(
                    Code::InvalidRange,
                    self.loaded.files[file].id,
                    constraint.span,
                    "a numeric constraint is a range",
                )
                .with_help("write both ends, as in `0..1`, or leave one out, as in `0..`"),
            );
            return None;
        };

        let end = |resolver: &mut Self, number: &Option<ast::Number>, default: f64| {
            let Some(number) = number else {
                return Some(default);
            };
            let written = match number.value {
                NumberValue::Integer(value) => value as f64,
                NumberValue::Decimal(value) => value,
            };
            // Both sides compare single-precision values, so the end is rounded the same way.
            let value = match kind {
                FloatKind::F32 => f64::from(written as f32),
                FloatKind::F64 => written,
            };
            if !value.is_finite() {
                resolver.error(
                    Code::InvalidRange,
                    file,
                    number.span,
                    format!("this end is too large for `{}`", kind.name()),
                );
                return None;
            }
            // Negative zero would be a second spelling of the same bound.
            Some(if value == 0.0 { 0.0 } else { value })
        };
        let min = end(self, low, -kind.max());
        let max = end(self, high, kind.max());
        let (min, max) = (min?, max?);
        if min > max {
            self.error(
                Code::InvalidRange,
                file,
                constraint.span,
                "the lower end is above the upper end",
            );
            return None;
        }
        Some((min, max))
    }

    /// A length bound for a string or bytes, or a count bound for an array. An exact value is
    /// an upper bound when `exact_is_maximum`, and both bounds otherwise.
    pub(super) fn length(
        &mut self,
        file: usize,
        bound: &ast::Bound,
        exact_is_maximum: bool,
    ) -> Option<(u32, u32)> {
        let whole = |resolver: &mut Self, number: &ast::Number| match number.value {
            NumberValue::Integer(value) if value < 0 => {
                resolver.error(
                    Code::InvalidLength,
                    file,
                    number.span,
                    "a length cannot be negative",
                );
                None
            }
            NumberValue::Integer(value) if value > i64::from(MAX_LENGTH) => {
                resolver.error(
                    Code::InvalidLength,
                    file,
                    number.span,
                    format!("a length cannot exceed {MAX_LENGTH}"),
                );
                None
            }
            NumberValue::Integer(value) => Some(value as u32),
            NumberValue::Decimal(_) => {
                resolver.error(
                    Code::InvalidLength,
                    file,
                    number.span,
                    "a length is a whole number",
                );
                None
            }
        };

        let (min, max) = match &bound.kind {
            BoundKind::Exact(number) => {
                let value = whole(self, number)?;
                (if exact_is_maximum { 0 } else { value }, value)
            }
            BoundKind::Range(low, high) => {
                let Some(high) = high else {
                    self.push(
                        Diagnostic::at(
                            Code::InvalidLength,
                            self.loaded.files[file].id,
                            bound.span,
                            "the upper bound of a length is always written",
                        )
                        .with_help("nothing in a schema is unbounded"),
                    );
                    return None;
                };
                let min = match low {
                    Some(low) => whole(self, low),
                    None => Some(0),
                };
                let max = whole(self, high);
                (min?, max?)
            }
        };

        if max == 0 {
            self.error(
                Code::InvalidLength,
                file,
                bound.span,
                "the upper bound of a length must be at least 1",
            );
            return None;
        }
        if min > max {
            self.error(
                Code::InvalidLength,
                file,
                bound.span,
                format!("the lower bound, {min}, is above the upper bound, {max}"),
            );
            return None;
        }
        Some((min, max))
    }

    pub(super) fn array_length(&mut self, file: usize, bound: &ast::Bound) -> Option<ArrayLength> {
        let (min, max) = self.length(file, bound, false)?;
        Some(match bound.kind {
            BoundKind::Exact(_) => ArrayLength::Fixed(max),
            BoundKind::Range(..) => ArrayLength::Range(min, max),
        })
    }
}
