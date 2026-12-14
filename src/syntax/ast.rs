//! The syntax tree of one schema file, as written. Nothing here is resolved or checked.

use crate::source::Span;

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub imports: Vec<Import>,
    pub namespace: Option<Name>,
    pub declarations: Vec<Declaration>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    /// The path as written, after unescaping.
    pub path: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Declaration {
    Struct(Struct),
    Enum(Enum),
    Union(Union),
    Alias(Alias),
    Message(Message),
}

impl Declaration {
    pub fn name(&self) -> &Name {
        match self {
            Declaration::Struct(declaration) => &declaration.name,
            Declaration::Enum(declaration) => &declaration.name,
            Declaration::Union(declaration) => &declaration.name,
            Declaration::Alias(declaration) => &declaration.name,
            Declaration::Message(declaration) => &declaration.name,
        }
    }

    /// What the declaration is called in a diagnostic.
    pub fn describe(&self) -> &'static str {
        match self {
            Declaration::Struct(_) => "struct",
            Declaration::Enum(_) => "enum",
            Declaration::Union(_) => "union",
            Declaration::Alias(_) => "type",
            Declaration::Message(message) => message.kind.keyword(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Struct {
    pub name: Name,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Enum {
    pub name: Name,
    pub variants: Vec<Name>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Union {
    pub name: Name,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub name: Name,
    /// `None` for a variant written without braces.
    pub fields: Option<Vec<Field>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alias {
    pub name: Name,
    pub target: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: Name,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    /// `Combat` in `Combat.Hit`.
    pub namespace: Option<Name>,
    pub name: Name,
    /// `u16` and `Item` in `map<u16, Item>`.
    pub arguments: Vec<Type>,
    pub constraint: Option<Bound>,
    pub suffixes: Vec<Suffix>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Suffix {
    Optional(Span),
    Array(Bound),
}

/// What is written between the parentheses of a constraint or the brackets of an array.
#[derive(Clone, Debug, PartialEq)]
pub struct Bound {
    pub kind: BoundKind,
    /// Includes the parentheses or brackets.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BoundKind {
    Exact(Number),
    Range(Option<Number>, Option<Number>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub value: NumberValue,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NumberValue {
    Integer(i64),
    /// The double nearest to the written decimal.
    Decimal(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Event,
    Request,
}

impl MessageKind {
    pub fn keyword(self) -> &'static str {
        match self {
            MessageKind::Event => "event",
            MessageKind::Request => "request",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub kind: MessageKind,
    pub name: Name,
    pub properties: Vec<Property>,
    /// From the keyword to the closing brace.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub key: Name,
    pub value: PropertyValue,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    From(Side),
    Delivery(Delivery),
    Batch(bool),
    Data(Vec<Field>),
    Returns(Returns),
    Rate(Rate),
    /// In milliseconds.
    Timeout(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Client,
    Server,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Client => "client",
            Side::Server => "server",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Reliable,
    Unreliable,
}

impl Delivery {
    pub fn as_str(self) -> &'static str {
        match self {
            Delivery::Reliable => "reliable",
            Delivery::Unreliable => "unreliable",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Returns {
    Tuple(Vec<Field>),
    Type(Type),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub count: i64,
    pub per: RatePeriod,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RatePeriod {
    Second,
    Minute,
}
