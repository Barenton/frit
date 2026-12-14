//! Turns the tokens of one file into its syntax tree.
//!
//! The parser accepts a little more than the grammar, such as empty bodies and a constraint
//! on any type, so that later stages can report those with a specific diagnostic.

use crate::diagnostics::{Code, Diagnostic};
use crate::model::MAX_NESTING;
use crate::source::{FileId, Span};
use crate::syntax::ast::*;
use crate::syntax::lexer::{unescape, Token, TokenKind};

const DECLARATION_KEYWORDS: [&str; 6] = ["struct", "enum", "union", "type", "event", "request"];

/// Words that cannot be used as a name anywhere.
const RESERVED_WORDS: [&str; 8] = [
    "import",
    "namespace",
    "struct",
    "enum",
    "union",
    "type",
    "event",
    "request",
];

pub fn parse(
    file: FileId,
    text: &str,
    tokens: &[Token],
    diagnostics: &mut Vec<Diagnostic>,
) -> File {
    let mut parser = Parser {
        file,
        text,
        tokens,
        index: 0,
        type_depth: 0,
        diagnostics,
    };
    parser.file()
}

/// The error has already been reported when a parse function returns this.
struct Reported;

type Parsed<T> = Result<T, Reported>;

struct Parser<'a> {
    file: FileId,
    text: &'a str,
    tokens: &'a [Token],
    index: usize,
    /// How many type arguments the type being parsed is inside.
    type_depth: u32,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl<'a> Parser<'a> {
    fn token(&self) -> Token {
        self.tokens[self.index]
    }

    fn kind(&self) -> TokenKind {
        self.token().kind
    }

    fn text_of(&self, span: Span) -> &'a str {
        &self.text[span.start..span.end]
    }

    fn word(&self) -> Option<&'a str> {
        let token = self.token();
        (token.kind == TokenKind::Identifier).then(|| self.text_of(token.span))
    }

    fn advance(&mut self) -> Token {
        let token = self.token();
        if token.kind != TokenKind::End {
            self.index += 1;
        }
        token
    }

    fn eat(&mut self, kind: TokenKind) -> Option<Token> {
        (self.kind() == kind).then(|| self.advance())
    }

    fn report(&mut self, code: Code, span: Span, message: impl Into<String>) -> Reported {
        self.diagnostics
            .push(Diagnostic::at(code, self.file, span, message));
        Reported
    }

    fn unexpected(&mut self, expected: &str) -> Reported {
        let token = self.token();
        let found = match token.kind {
            TokenKind::Identifier => format!("`{}`", self.text_of(token.span)),
            kind => kind.describe().to_owned(),
        };
        self.report(
            Code::UnexpectedToken,
            token.span,
            format!("expected {expected}, found {found}"),
        )
    }

    fn expect(&mut self, kind: TokenKind) -> Parsed<Token> {
        match self.eat(kind) {
            Some(token) => Ok(token),
            None => Err(self.unexpected(kind.describe())),
        }
    }

    fn name(&mut self, what: &str) -> Parsed<Name> {
        let Some(word) = self.word() else {
            return Err(self.unexpected(what));
        };
        let text = word.to_owned();
        let span = self.advance().span;
        if RESERVED_WORDS.contains(&text.as_str()) {
            return Err(self.report(
                Code::ReservedWord,
                span,
                format!("`{text}` is reserved and cannot be used as a name"),
            ));
        }
        Ok(Name { text, span })
    }

    /// Skips to the next token that can start a top-level item.
    fn synchronize(&mut self) {
        loop {
            match self.word() {
                Some(word)
                    if DECLARATION_KEYWORDS.contains(&word)
                        || word == "import"
                        || word == "namespace" =>
                {
                    return
                }
                _ if self.kind() == TokenKind::End => return,
                _ => {
                    self.advance();
                }
            }
        }
    }

    fn file(&mut self) -> File {
        let mut file = File {
            imports: Vec::new(),
            namespace: None,
            declarations: Vec::new(),
        };
        let mut missing_namespace_reported = false;

        while self.kind() != TokenKind::End {
            let start = self.token().span;
            let result = match self.word() {
                Some("import") => self.import(&mut file),
                Some("namespace") => self.namespace(&mut file),
                Some(word) if DECLARATION_KEYWORDS.contains(&word) => {
                    if file.namespace.is_none() && !missing_namespace_reported {
                        missing_namespace_reported = true;
                        self.diagnostics.push(
                            Diagnostic::at(
                                Code::MissingNamespace,
                                self.file,
                                start,
                                "a file must name its namespace before its first declaration",
                            )
                            .with_help("add a line such as `namespace Inventory` above this"),
                        );
                    }
                    self.declaration()
                        .map(|declaration| file.declarations.push(declaration))
                }
                _ => Err(self.unexpected("`import`, `namespace` or a declaration")),
            };

            if result.is_err() {
                // An error at the first token would otherwise stop here forever.
                if self.token().span == start {
                    self.advance();
                }
                self.synchronize();
            }
        }
        file
    }

    fn import(&mut self, file: &mut File) -> Parsed<()> {
        let keyword = self.advance().span;
        if file.namespace.is_some() || !file.declarations.is_empty() {
            self.report(
                Code::MisplacedImport,
                keyword,
                "imports come before the namespace and the declarations",
            );
        }
        let token = match self.eat(TokenKind::String) {
            Some(token) => token,
            None => return Err(self.unexpected("an import path in quotes")),
        };
        file.imports.push(Import {
            path: unescape(self.text_of(token.span)),
            span: token.span,
        });
        Ok(())
    }

    fn namespace(&mut self, file: &mut File) -> Parsed<()> {
        let keyword = self.advance().span;
        let name = self.name("a namespace name")?;
        if file.namespace.is_some() {
            self.report(
                Code::DuplicateNamespace,
                keyword.to(name.span),
                "a file belongs to one namespace",
            );
        } else if !file.declarations.is_empty() {
            self.report(
                Code::MissingNamespace,
                keyword.to(name.span),
                "the namespace must come before the first declaration",
            );
        } else {
            file.namespace = Some(name);
        }
        Ok(())
    }

    fn declaration(&mut self) -> Parsed<Declaration> {
        let keyword = self.advance();
        match self.text_of(keyword.span) {
            "struct" => {
                let name = self.name("a struct name")?;
                self.expect(TokenKind::LeftBrace)?;
                let fields = self.fields(TokenKind::RightBrace)?;
                Ok(Declaration::Struct(Struct { name, fields }))
            }
            "enum" => {
                let name = self.name("an enum name")?;
                self.expect(TokenKind::LeftBrace)?;
                let variants = self.list(TokenKind::RightBrace, |parser| {
                    parser.name("a variant name")
                })?;
                Ok(Declaration::Enum(Enum { name, variants }))
            }
            "union" => {
                let name = self.name("a union name")?;
                self.expect(TokenKind::LeftBrace)?;
                let variants = self.list(TokenKind::RightBrace, Self::variant)?;
                Ok(Declaration::Union(Union { name, variants }))
            }
            "type" => {
                let name = self.name("a type name")?;
                self.expect(TokenKind::Equals)?;
                let target = self.ty()?;
                Ok(Declaration::Alias(Alias { name, target }))
            }
            "event" => self.message(MessageKind::Event, keyword.span),
            "request" => self.message(MessageKind::Request, keyword.span),
            other => unreachable!("`{other}` is not a declaration keyword"),
        }
    }

    /// Items separated by commas, with an optional trailing comma, up to and including the
    /// closing token. The opening token has been consumed.
    fn list<T>(
        &mut self,
        close: TokenKind,
        mut item: impl FnMut(&mut Self) -> Parsed<T>,
    ) -> Parsed<Vec<T>> {
        let mut items = Vec::new();
        loop {
            if self.eat(close).is_some() {
                return Ok(items);
            }
            items.push(item(self)?);
            if self.eat(TokenKind::Comma).is_none() {
                if self.eat(close).is_some() {
                    return Ok(items);
                }
                return Err(self.unexpected(&format!("`,` or {}", close.describe())));
            }
        }
    }

    fn fields(&mut self, close: TokenKind) -> Parsed<Vec<Field>> {
        self.list(close, Self::field)
    }

    fn field(&mut self) -> Parsed<Field> {
        let name = self.name("a field name")?;
        self.expect(TokenKind::Colon)?;
        let ty = self.ty()?;
        Ok(Field { name, ty })
    }

    fn variant(&mut self) -> Parsed<Variant> {
        let name = self.name("a variant name")?;
        let fields = match self.eat(TokenKind::LeftBrace) {
            Some(_) => Some(self.fields(TokenKind::RightBrace)?),
            None => None,
        };
        Ok(Variant { name, fields })
    }

    fn ty(&mut self) -> Parsed<Type> {
        let first = self.name("a type")?;
        let (namespace, name) = match self.eat(TokenKind::Dot) {
            Some(_) => (Some(first), self.name("a type name")?),
            None => (None, first),
        };
        let start = namespace.as_ref().map_or(name.span, |name| name.span);
        let mut end = name.span;

        let mut arguments = Vec::new();
        if let Some(open) = self.eat(TokenKind::LeftAngle) {
            // Arguments are the one place a type holds a type, so this bounds the recursion.
            if self.type_depth >= MAX_NESTING {
                return Err(self.report(
                    Code::NestingTooDeep,
                    open.span,
                    format!("this type nests more than {MAX_NESTING} levels deep"),
                ));
            }
            self.type_depth += 1;
            let parsed = self.type_arguments();
            self.type_depth -= 1;
            arguments = parsed?;
            end = self.expect(TokenKind::RightAngle)?.span;
        }

        let constraint = match self.eat(TokenKind::LeftParen) {
            Some(open) => {
                let bound = self.bound(open.span, TokenKind::RightParen)?;
                end = bound.span;
                Some(bound)
            }
            None => None,
        };

        let mut suffixes = Vec::new();
        loop {
            if let Some(token) = self.eat(TokenKind::Question) {
                end = token.span;
                suffixes.push(Suffix::Optional(token.span));
            } else if let Some(open) = self.eat(TokenKind::LeftBracket) {
                let bound = self.bound(open.span, TokenKind::RightBracket)?;
                end = bound.span;
                suffixes.push(Suffix::Array(bound));
            } else {
                break;
            }
        }

        Ok(Type {
            namespace,
            name,
            arguments,
            constraint,
            suffixes,
            span: start.to(end),
        })
    }

    fn type_arguments(&mut self) -> Parsed<Vec<Type>> {
        let mut arguments = vec![self.ty()?];
        while self.eat(TokenKind::Comma).is_some() {
            arguments.push(self.ty()?);
        }
        Ok(arguments)
    }

    fn number(&mut self) -> Option<Number> {
        let token = self.token();
        let text = self.text_of(token.span);
        let value = match token.kind {
            // The lexer has checked that an integer fits.
            TokenKind::Integer => NumberValue::Integer(text.parse().unwrap_or(i64::MAX)),
            TokenKind::Decimal => NumberValue::Decimal(text.parse().unwrap_or(f64::INFINITY)),
            _ => return None,
        };
        self.advance();
        Some(Number {
            value,
            span: token.span,
        })
    }

    /// A number, or a range with either end left out. The opening token has been consumed.
    fn bound(&mut self, open: Span, close: TokenKind) -> Parsed<Bound> {
        let low = self.number();
        let kind = if self.eat(TokenKind::DotDot).is_some() {
            BoundKind::Range(low, self.number())
        } else {
            match low {
                Some(number) => BoundKind::Exact(number),
                None => return Err(self.unexpected("a number or a range")),
            }
        };
        let close = self.expect(close)?;
        Ok(Bound {
            kind,
            span: open.to(close.span),
        })
    }

    fn message(&mut self, kind: MessageKind, keyword: Span) -> Parsed<Declaration> {
        let name = self.name("a message name")?;
        self.expect(TokenKind::LeftBrace)?;

        let mut properties: Vec<Property> = Vec::new();
        let close = loop {
            if let Some(close) = self.eat(TokenKind::RightBrace) {
                break close.span;
            }
            let property = self.property()?;
            if properties
                .iter()
                .any(|existing| existing.key.text == property.key.text)
            {
                self.report(
                    Code::DuplicateProperty,
                    property.key.span,
                    format!("`{}` is already set for this message", property.key.text),
                );
            } else {
                properties.push(property);
            }
            if self.eat(TokenKind::Comma).is_none() {
                match self.eat(TokenKind::RightBrace) {
                    Some(close) => break close.span,
                    None => return Err(self.unexpected("`,` or `}`")),
                }
            }
        };

        if !properties
            .iter()
            .any(|property| matches!(property.value, PropertyValue::From(_)))
        {
            self.diagnostics.push(
                Diagnostic::at(
                    Code::MissingProperty,
                    self.file,
                    name.span,
                    format!("`{}` does not say which side sends it", name.text),
                )
                .with_help("add `from: client` or `from: server`"),
            );
        }
        Ok(Declaration::Message(Message {
            kind,
            name,
            properties,
            span: keyword.to(close),
        }))
    }

    fn property(&mut self) -> Parsed<Property> {
        let Some(word) = self.word() else {
            return Err(self.unexpected("a property"));
        };
        let key = Name {
            text: word.to_owned(),
            span: self.token().span,
        };
        if !matches!(
            key.text.as_str(),
            "from" | "delivery" | "batch" | "data" | "returns" | "rate" | "timeout"
        ) {
            self.diagnostics.push(
                Diagnostic::at(
                    Code::UnknownProperty,
                    self.file,
                    key.span,
                    format!("`{}` is not a message property", key.text),
                )
                .with_help(
                    "the properties are `from`, `delivery`, `batch`, `data`, `returns`, `rate` and `timeout`",
                ),
            );
            return Err(Reported);
        }
        self.advance();
        self.expect(TokenKind::Colon)?;

        let value = match key.text.as_str() {
            "from" => PropertyValue::From(self.choice(
                "`client` or `server`",
                &[("client", Side::Client), ("server", Side::Server)],
            )?),
            "delivery" => PropertyValue::Delivery(self.choice(
                "`reliable` or `unreliable`",
                &[
                    ("reliable", Delivery::Reliable),
                    ("unreliable", Delivery::Unreliable),
                ],
            )?),
            "batch" => PropertyValue::Batch(
                self.choice("`true` or `false`", &[("true", true), ("false", false)])?,
            ),
            "data" => PropertyValue::Data(self.tuple()?),
            "returns" => PropertyValue::Returns(if self.kind() == TokenKind::LeftParen {
                Returns::Tuple(self.tuple()?)
            } else {
                Returns::Type(self.ty()?)
            }),
            "rate" => PropertyValue::Rate(self.rate()?),
            "timeout" => {
                let Some(token) = self.eat(TokenKind::Duration) else {
                    return Err(self.unexpected("a duration such as `5s` or `250ms`"));
                };
                PropertyValue::Timeout(milliseconds(self.text_of(token.span)))
            }
            other => unreachable!("`{other}` was checked above"),
        };
        Ok(Property { key, value })
    }

    fn choice<T: Copy>(&mut self, expected: &str, options: &[(&str, T)]) -> Parsed<T> {
        let found = self
            .word()
            .and_then(|word| options.iter().find(|(text, _)| *text == word))
            .map(|(_, value)| *value);
        match found {
            Some(value) => {
                self.advance();
                Ok(value)
            }
            None => Err(self.unexpected(expected)),
        }
    }

    fn tuple(&mut self) -> Parsed<Vec<Field>> {
        self.expect(TokenKind::LeftParen)?;
        self.fields(TokenKind::RightParen)
    }

    fn rate(&mut self) -> Parsed<Rate> {
        let Some(count) = self.eat(TokenKind::Integer) else {
            return Err(self.unexpected("a rate such as `5/s`, `30/min` or `6/5s`"));
        };
        self.expect(TokenKind::Slash)?;
        let period = self.token().span;
        let period_ms = match self.eat(TokenKind::Duration) {
            Some(token) => milliseconds(self.text_of(token.span)),
            None => self.choice(
                "`s`, `min` or a duration such as `5s`",
                &[("s", 1_000), ("min", 60_000)],
            )?,
        };
        Ok(Rate {
            count: self.text_of(count.span).parse().unwrap_or(i64::MAX),
            period_ms,
            span: count.span.to(period),
        })
    }
}

fn milliseconds(duration: &str) -> u64 {
    let (digits, scale) = match duration.strip_suffix("ms") {
        Some(digits) => (digits, 1),
        None => (duration.trim_end_matches('s'), 1000),
    };
    digits
        .parse::<u64>()
        .unwrap_or(u64::MAX)
        .saturating_mul(scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::lexer::lex;

    fn parse_text(text: &str) -> (File, Vec<Diagnostic>) {
        let mut diagnostics = Vec::new();
        let tokens = lex(FileId(0), text, &mut diagnostics);
        assert_eq!(diagnostics, Vec::new(), "lexing {text}");
        let file = parse(FileId(0), text, &tokens, &mut diagnostics);
        (file, diagnostics)
    }

    fn parse_ok(text: &str) -> File {
        let (file, diagnostics) = parse_text(text);
        assert_eq!(diagnostics, Vec::new(), "{text}");
        file
    }

    fn codes(text: &str) -> Vec<Code> {
        parse_text(text)
            .1
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect()
    }

    #[test]
    fn imports_only() {
        let file = parse_ok("import \"./a.frit\"\nimport \"../b/c.frit\"\n");
        assert_eq!(file.imports.len(), 2);
        assert_eq!(file.imports[1].path, "../b/c.frit");
        assert!(file.namespace.is_none());
    }

    #[test]
    fn declarations() {
        let file = parse_ok(
            "namespace Inventory
            struct Item { id: u32, amount: u16, label: string(32)?, }
            enum Slot { Head, Body, Feet }
            union Effect { Heal { amount: u16 }, Clear, }
            type Grid = Shared.Cell[4][0..16]
            type Charge = f32(-0.5..1)",
        );
        assert_eq!(file.namespace.as_ref().unwrap().text, "Inventory");
        assert_eq!(file.declarations.len(), 5);

        let Declaration::Struct(item) = &file.declarations[0] else {
            panic!("expected a struct");
        };
        assert_eq!(item.fields.len(), 3);
        assert_eq!(item.fields[2].ty.suffixes.len(), 1);
        assert!(matches!(
            item.fields[2].ty.constraint.as_ref().unwrap().kind,
            BoundKind::Exact(Number {
                value: NumberValue::Integer(32),
                ..
            })
        ));

        let Declaration::Union(effect) = &file.declarations[2] else {
            panic!("expected a union");
        };
        assert!(effect.variants[0].fields.is_some());
        assert!(effect.variants[1].fields.is_none());

        let Declaration::Alias(grid) = &file.declarations[3] else {
            panic!("expected an alias");
        };
        assert_eq!(grid.target.namespace.as_ref().unwrap().text, "Shared");
        assert_eq!(grid.target.suffixes.len(), 2);

        let Declaration::Alias(charge) = &file.declarations[4] else {
            panic!("expected an alias");
        };
        assert!(matches!(
            charge.target.constraint.as_ref().unwrap().kind,
            BoundKind::Range(
                Some(Number {
                    value: NumberValue::Decimal(_),
                    ..
                }),
                Some(Number {
                    value: NumberValue::Integer(1),
                    ..
                })
            )
        ));
    }

    #[test]
    fn messages() {
        let file = parse_ok(
            "namespace A
            event Equip { from: client, data: (itemId: u32), rate: 5/s, }
            event Moved { from: server, delivery: unreliable, batch: true, data: () }
            request Get { from: client, returns: Item[0..128], timeout: 5s }
            request Pair { from: client, returns: (a: u8, b: u8), timeout: 250ms }",
        );
        let Declaration::Message(equip) = &file.declarations[0] else {
            panic!("expected a message");
        };
        assert_eq!(equip.kind, MessageKind::Event);
        assert_eq!(equip.properties.len(), 3);
        assert!(matches!(
            equip.properties[2].value,
            PropertyValue::Rate(Rate {
                count: 5,
                period_ms: 1_000,
                ..
            })
        ));

        let Declaration::Message(moved) = &file.declarations[1] else {
            panic!("expected a message");
        };
        assert_eq!(moved.properties[2].value, PropertyValue::Batch(true));

        let Declaration::Message(get) = &file.declarations[2] else {
            panic!("expected a message");
        };
        assert_eq!(get.kind, MessageKind::Request);
        assert!(matches!(
            get.properties[2].value,
            PropertyValue::Timeout(5000)
        ));

        let Declaration::Message(pair) = &file.declarations[3] else {
            panic!("expected a message");
        };
        assert!(matches!(
            pair.properties[1].value,
            PropertyValue::Returns(Returns::Tuple(_))
        ));
        assert!(matches!(
            pair.properties[2].value,
            PropertyValue::Timeout(250)
        ));
    }

    #[test]
    fn property_words_are_ordinary_names_elsewhere() {
        parse_ok("namespace A struct S { from: u8, data: u8, client: u8, batch: u8, true: u8 }");
    }

    #[test]
    fn empty_bodies_parse() {
        let file = parse_ok("namespace A struct S {} enum E {} union U { V {} }");
        assert_eq!(file.declarations.len(), 3);
    }

    #[test]
    fn type_arguments() {
        let (file, diagnostics) =
            parse_text("namespace A struct S { a: map<u8, set<B.C>(..2)[4]>(1..3)? }");
        assert_eq!(diagnostics, Vec::new());
        let Declaration::Struct(declared) = &file.declarations[0] else {
            panic!("a struct");
        };
        let ty = &declared.fields[0].ty;
        assert_eq!(ty.arguments.len(), 2);
        assert_eq!(ty.arguments[1].arguments[0].name.text, "C");
        assert_eq!(ty.arguments[1].suffixes.len(), 1);
        assert!(ty.constraint.is_some());

        assert_eq!(
            codes("namespace A struct S { a: map<> }"),
            [Code::UnexpectedToken]
        );
        assert_eq!(
            codes("namespace A struct S { a: map<u8, }"),
            [Code::UnexpectedToken]
        );
        assert_eq!(
            codes("namespace A struct S { a: map<u8 }"),
            [Code::UnexpectedToken]
        );
        // Deep enough to overflow the stack if nothing stopped it.
        let deep = format!("namespace A struct S {{ a: {}u8 }}", "set<".repeat(100_000));
        assert_eq!(codes(&deep), [Code::NestingTooDeep]);
    }

    #[test]
    fn structure_errors() {
        assert_eq!(codes("struct S { a: u8 }"), [Code::MissingNamespace]);
        assert_eq!(
            codes("namespace A import \"./b.frit\""),
            [Code::MisplacedImport]
        );
        assert_eq!(codes("namespace A namespace B"), [Code::DuplicateNamespace]);
        assert_eq!(
            codes("namespace A struct event { a: u8 }"),
            [Code::ReservedWord]
        );
        assert_eq!(
            codes("namespace A event E { data: () }"),
            [Code::MissingProperty]
        );
        assert_eq!(
            codes("namespace A event E { from: client, from: server }"),
            [Code::DuplicateProperty]
        );
        assert_eq!(
            codes("namespace A event E { from: client, speed: 4 }"),
            [Code::UnknownProperty]
        );
    }

    #[test]
    fn recovers_at_the_next_declaration() {
        let (file, diagnostics) = parse_text(
            "namespace A
            struct S { a u8 }
            struct T { b: u8 }
            event E { from: nobody }
            enum F { X }",
        );
        let found: Vec<Code> = diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect();
        assert_eq!(found, [Code::UnexpectedToken, Code::UnexpectedToken]);
        let names: Vec<&str> = file
            .declarations
            .iter()
            .map(|declaration| declaration.name().text.as_str())
            .collect();
        assert_eq!(names, ["T", "F"]);
    }

    #[test]
    fn stray_tokens_do_not_loop() {
        assert_eq!(codes("} } namespace A"), [Code::UnexpectedToken]);
        assert_eq!(codes("namespace A struct"), [Code::UnexpectedToken]);
    }
}
