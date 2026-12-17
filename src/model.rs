//! The resolved schema: every name looked up, every alias expanded, every bound checked.
//!
//! Later stages read only this. Everything in it is in a fixed order that does not depend on
//! which file a declaration was written in.

use crate::source::{FileId, Span};
pub use crate::syntax::ast::{Delivery, Side};

/// The most levels a type can nest, counting each struct, union, array and optional.
pub const MAX_NESTING: u32 = 32;
pub const MAX_ARGUMENTS: usize = 16;
pub const MAX_VARIANTS: usize = 256;
/// The most fields a struct or a union variant can have.
pub const MAX_FIELDS: usize = 128;
/// The most other namespaces one namespace can name types from. Each is a local or two in
/// that namespace's modules, and a Luau scope holds 200.
pub const MAX_NAMESPACES_USED: usize = 96;
/// The largest length or count a bound can name.
pub const MAX_LENGTH: u32 = 65_535;
pub const MAX_RATE: i64 = 10_000;
pub const MIN_RATE_PERIOD_MS: u64 = 1_000;
pub const MAX_RATE_PERIOD_MS: u64 = 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TypeId(pub usize);

/// Where something was declared, for diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    pub file: FileId,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntKind {
    U8,
    U16,
    U32,
    I8,
    I16,
    I32,
}

impl IntKind {
    pub fn name(self) -> &'static str {
        match self {
            IntKind::U8 => "u8",
            IntKind::U16 => "u16",
            IntKind::U32 => "u32",
            IntKind::I8 => "i8",
            IntKind::I16 => "i16",
            IntKind::I32 => "i32",
        }
    }

    pub fn size(self) -> u64 {
        match self {
            IntKind::U8 | IntKind::I8 => 1,
            IntKind::U16 | IntKind::I16 => 2,
            IntKind::U32 | IntKind::I32 => 4,
        }
    }

    pub fn min(self) -> i64 {
        match self {
            IntKind::U8 | IntKind::U16 | IntKind::U32 => 0,
            IntKind::I8 => i64::from(i8::MIN),
            IntKind::I16 => i64::from(i16::MIN),
            IntKind::I32 => i64::from(i32::MIN),
        }
    }

    pub fn max(self) -> i64 {
        match self {
            IntKind::U8 => i64::from(u8::MAX),
            IntKind::U16 => i64::from(u16::MAX),
            IntKind::U32 => i64::from(u32::MAX),
            IntKind::I8 => i64::from(i8::MAX),
            IntKind::I16 => i64::from(i16::MAX),
            IntKind::I32 => i64::from(i32::MAX),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatKind {
    F32,
    F64,
}

impl FloatKind {
    pub fn name(self) -> &'static str {
        match self {
            FloatKind::F32 => "f32",
            FloatKind::F64 => "f64",
        }
    }

    pub fn size(self) -> u64 {
        match self {
            FloatKind::F32 => 4,
            FloatKind::F64 => 8,
        }
    }

    /// The largest finite value, as a double.
    pub fn max(self) -> f64 {
        match self {
            FloatKind::F32 => f64::from(f32::MAX),
            FloatKind::F64 => f64::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayLength {
    /// `T[n]`: no count on the wire.
    Fixed(u32),
    /// `T[a..b]`: a count on the wire, even when `a` equals `b`.
    Range(u32, u32),
}

impl ArrayLength {
    pub fn min(self) -> u32 {
        match self {
            ArrayLength::Fixed(count) | ArrayLength::Range(count, _) => count,
        }
    }

    pub fn max(self) -> u32 {
        match self {
            ArrayLength::Fixed(count) | ArrayLength::Range(_, count) => count,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    Bool,
    /// The ends are inclusive and lie within the kind's own range.
    Int {
        kind: IntKind,
        min: i64,
        max: i64,
    },
    /// The ends are inclusive, finite and never negative zero. For `f32` they are single
    /// precision values.
    Float {
        kind: FloatKind,
        min: f64,
        max: f64,
    },
    /// Lengths in bytes.
    String {
        min: u32,
        max: u32,
    },
    Bytes {
        min: u32,
        max: u32,
    },
    Vector2,
    Vector3,
    Color3,
    CFrame,
    BrickColor,
    DateTime,
    /// A reference to an instance, of the class if there is one. It takes no bytes: the
    /// instance travels beside the packet. Only ever found inside an `Optional`.
    Instance {
        class: Option<String>,
    },
    Array {
        element: Box<Type>,
        length: ArrayLength,
    },
    Optional(Box<Type>),
    /// A struct, enum, union, map or set. Aliases never appear: they are replaced by their targets.
    Named(TypeId),
}

impl Type {
    /// The declared types this names, under any arrays and optionals.
    pub fn named_types(&self) -> Vec<TypeId> {
        match self {
            Type::Array { element, .. } => element.named_types(),
            Type::Optional(inner) => inner.named_types(),
            Type::Named(id) => vec![*id],
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeKind {
    Struct(Vec<Field>),
    Enum(Vec<String>),
    Union(Vec<Variant>),
    /// A table keyed by the first field of `entry`. With a second field it is a map of
    /// that type. Without one it is a set, whose values are all `true`.
    Map {
        entry: Vec<Field>,
        min: u32,
        max: u32,
    },
}

impl TypeKind {
    /// Every field the type holds, in whichever variant.
    pub fn fields(&self) -> Vec<&Field> {
        match self {
            TypeKind::Struct(fields) | TypeKind::Map { entry: fields, .. } => {
                fields.iter().collect()
            }
            TypeKind::Enum(_) => Vec::new(),
            TypeKind::Union(variants) => variants
                .iter()
                .flat_map(|variant| &variant.fields)
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TypeDef {
    pub namespace: String,
    pub name: String,
    pub kind: TypeKind,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alias {
    pub namespace: String,
    pub name: String,
    pub target: Type,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub count: u32,
    /// The period the count is for, and how long an empty bucket takes to fill.
    pub period_ms: u32,
}

/// What a request's handler answers with.
#[derive(Clone, Debug, PartialEq)]
pub enum Returns {
    Nothing,
    Value(Type),
    /// A record with these fields.
    Record(Vec<Field>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub returns: Returns,
    /// How long a caller waits for the reply, when the request says. Otherwise the
    /// project's timeout applies.
    pub timeout_ms: Option<u64>,
}

/// The shortest and longest a caller can be told to wait, in milliseconds.
pub const MIN_TIMEOUT_MS: u64 = 1;
pub const MAX_TIMEOUT_MS: u64 = 600_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub namespace: String,
    pub name: String,
    pub from: Side,
    pub delivery: Delivery,
    /// Whether an unreliable event waits for the flush to share a packet. Never set on a
    /// reliable one.
    pub batch: bool,
    /// What travels in the payload. For a request the first is the call number, which the
    /// runtime supplies, and the rest are what the caller passes.
    pub arguments: Vec<Field>,
    pub rate: Option<Rate>,
    /// Set for a request. The reply travels the other way under the same message ID.
    pub request: Option<Request>,
    pub origin: Origin,
}

impl Message {
    /// The arguments a caller passes: all of them for an event, and all but the call number
    /// for a request.
    pub fn data(&self) -> &[Field] {
        match self.request {
            Some(_) => &self.arguments[1..],
            None => &self.arguments,
        }
    }

    /// The types a request's reply is made of, each with the name of its field in a tuple.
    pub fn returned(&self) -> Vec<(Option<&Field>, &Type)> {
        match self.request.as_ref().map(|request| &request.returns) {
            Some(Returns::Value(ty)) => vec![(None, ty)],
            Some(Returns::Record(fields)) => fields
                .iter()
                .map(|field| (Some(field), &field.ty))
                .collect(),
            Some(Returns::Nothing) | None => Vec::new(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self.request {
            Some(_) => "request",
            None => "event",
        }
    }

    pub fn qualified_name(&self) -> String {
        format!("{}.{}", self.namespace, self.name)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schema {
    /// Indexed by `TypeId`, in byte order of namespace and then name.
    pub types: Vec<TypeDef>,
    /// In byte order of namespace and then name.
    pub aliases: Vec<Alias>,
    /// In byte order of fully qualified name.
    pub messages: Vec<Message>,
}

impl Schema {
    pub fn type_def(&self, id: TypeId) -> &TypeDef {
        &self.types[id.0]
    }

    /// Whether a value of the type can hold an Instance reference.
    pub fn holds_reference(&self, ty: &Type) -> bool {
        self.reference_in(ty, &mut vec![false; self.types.len()])
    }

    fn reference_in(&self, ty: &Type, seen: &mut [bool]) -> bool {
        match ty {
            Type::Instance { .. } => true,
            Type::Array { element: inner, .. } | Type::Optional(inner) => {
                self.reference_in(inner, seen)
            }
            Type::Named(id) => {
                if std::mem::replace(&mut seen[id.0], true) {
                    return false;
                }
                let fields = self.type_def(*id).kind.fields();
                fields
                    .into_iter()
                    .any(|field| self.reference_in(&field.ty, seen))
            }
            _ => false,
        }
    }

    /// Whether the message's arguments can hold an Instance reference.
    pub fn sends_references(&self, message: &Message) -> bool {
        message
            .arguments
            .iter()
            .any(|argument| self.holds_reference(&argument.ty))
    }

    /// Whether a request's reply can hold an Instance reference.
    pub fn replies_with_references(&self, message: &Message) -> bool {
        match message.request.as_ref().map(|request| &request.returns) {
            Some(Returns::Value(ty)) => self.holds_reference(ty),
            Some(Returns::Record(fields)) => {
                fields.iter().any(|field| self.holds_reference(&field.ty))
            }
            Some(Returns::Nothing) | None => false,
        }
    }

    /// Every namespace that declares something, in byte order.
    pub fn namespaces(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .types
            .iter()
            .map(|def| def.namespace.as_str())
            .chain(self.aliases.iter().map(|alias| alias.namespace.as_str()))
            .chain(
                self.messages
                    .iter()
                    .map(|message| message.namespace.as_str()),
            )
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }
}
