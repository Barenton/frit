//! Turns schema text into tokens.

use crate::diagnostics::{Code, Diagnostic};
use crate::source::{FileId, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Identifier,
    Integer,
    Decimal,
    Duration,
    String,
    LeftBrace,
    RightBrace,
    LeftParen,
    RightParen,
    LeftBracket,
    RightBracket,
    LeftAngle,
    RightAngle,
    Comma,
    Colon,
    Dot,
    DotDot,
    Question,
    Equals,
    Slash,
    End,
}

impl TokenKind {
    /// How the token is named in a diagnostic.
    pub fn describe(self) -> &'static str {
        match self {
            TokenKind::Identifier => "a name",
            TokenKind::Integer => "an integer",
            TokenKind::Decimal => "a decimal",
            TokenKind::Duration => "a duration",
            TokenKind::String => "a string",
            TokenKind::LeftBrace => "`{`",
            TokenKind::RightBrace => "`}`",
            TokenKind::LeftParen => "`(`",
            TokenKind::RightParen => "`)`",
            TokenKind::LeftBracket => "`[`",
            TokenKind::RightBracket => "`]`",
            TokenKind::LeftAngle => "`<`",
            TokenKind::RightAngle => "`>`",
            TokenKind::Comma => "`,`",
            TokenKind::Colon => "`:`",
            TokenKind::Dot => "`.`",
            TokenKind::DotDot => "`..`",
            TokenKind::Question => "`?`",
            TokenKind::Equals => "`=`",
            TokenKind::Slash => "`/`",
            TokenKind::End => "the end of the file",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Returns the tokens, ending with one `End` token. A file with lexical errors still yields
/// the tokens around them, but its token list should not be parsed.
pub fn lex(file: FileId, text: &str, diagnostics: &mut Vec<Diagnostic>) -> Vec<Token> {
    let mut lexer = Lexer {
        file,
        text,
        bytes: text.as_bytes(),
        offset: 0,
        tokens: Vec::new(),
        diagnostics,
    };
    lexer.run();
    lexer.tokens
}

/// The value of a string token, given its text with the quotes. The lexer has already
/// rejected every escape but `\"` and `\\`.
pub fn unescape(quoted: &str) -> String {
    let inner = &quoted[1..quoted.len() - 1];
    let mut value = String::with_capacity(inner.len());
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        if character == '\\' {
            value.extend(characters.next());
        } else {
            value.push(character);
        }
    }
    value
}

struct Lexer<'a> {
    file: FileId,
    text: &'a str,
    bytes: &'a [u8],
    offset: usize,
    tokens: Vec<Token>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

fn is_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_name_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.offset + ahead).copied()
    }

    fn push(&mut self, kind: TokenKind, start: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::new(start, self.offset),
        });
    }

    fn error(&mut self, code: Code, start: usize, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic::at(
            code,
            self.file,
            Span::new(start, self.offset),
            message,
        ));
    }

    fn run(&mut self) {
        while let Some(byte) = self.peek(0) {
            let start = self.offset;
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' => self.offset += 1,
                b'/' if self.peek(1) == Some(b'/') => self.skip_line(),
                b'"' => self.string(),
                b'0'..=b'9' => self.number(),
                b'-' if self.peek(1).is_some_and(|next| next.is_ascii_digit()) => self.number(),
                _ if is_name_start(byte) => {
                    self.skip_while(is_name_part);
                    self.push(TokenKind::Identifier, start);
                }
                b'.' if self.peek(1) == Some(b'.') => {
                    self.offset += 2;
                    self.push(TokenKind::DotDot, start);
                }
                _ => match punctuation(byte) {
                    Some(kind) => {
                        self.offset += 1;
                        self.push(kind, start);
                    }
                    None => {
                        let character = self.text[start..].chars().next().unwrap_or('\u{fffd}');
                        self.offset += character.len_utf8();
                        self.error(
                            Code::InvalidCharacter,
                            start,
                            format!("`{}` cannot start a token", character.escape_debug()),
                        );
                    }
                },
            }
        }
        self.push(TokenKind::End, self.offset);
    }

    fn skip_line(&mut self) {
        self.skip_while(|byte| byte != b'\n');
    }

    fn skip_while(&mut self, keep: impl Fn(u8) -> bool) {
        while self.peek(0).is_some_and(&keep) {
            self.offset += 1;
        }
    }

    fn string(&mut self) {
        let start = self.offset;
        self.offset += 1;
        let mut valid = true;
        loop {
            match self.peek(0) {
                None | Some(b'\n') => {
                    self.error(
                        Code::UnterminatedString,
                        start,
                        "this string has no closing quote",
                    );
                    return;
                }
                Some(b'"') => {
                    self.offset += 1;
                    break;
                }
                Some(b'\\') => {
                    let escape = self.offset;
                    match self.peek(1) {
                        Some(b'"') | Some(b'\\') => self.offset += 2,
                        None | Some(b'\n') => self.offset += 1,
                        Some(_) => {
                            let escaped = self.text[escape + 1..].chars().next().unwrap_or(' ');
                            self.offset += 1 + escaped.len_utf8();
                            self.error(
                                Code::InvalidEscape,
                                escape,
                                "a string can only escape `\"` and `\\`",
                            );
                            valid = false;
                        }
                    }
                }
                Some(_) => self.offset += 1,
            }
        }
        if valid {
            self.push(TokenKind::String, start);
        }
    }

    fn number(&mut self) {
        let start = self.offset;
        let negative = self.peek(0) == Some(b'-');
        if negative {
            self.offset += 1;
        }

        let digits = self.offset;
        self.skip_while(|byte| byte.is_ascii_digit());
        let leading_zero = self.bytes[digits] == b'0' && self.offset - digits > 1;

        let mut kind = TokenKind::Integer;
        // `1..10` is an integer and `..`, so a `.` belongs to the number only before a digit.
        if self.peek(0) == Some(b'.') && self.peek(1).is_some_and(|next| next.is_ascii_digit()) {
            self.offset += 1;
            self.skip_while(|byte| byte.is_ascii_digit());
            kind = TokenKind::Decimal;
        }

        let suffix = self.offset;
        self.skip_while(is_name_part);
        let unit = &self.text[suffix..self.offset];

        if leading_zero {
            self.error(
                Code::MalformedNumber,
                start,
                "a number cannot have leading zeros",
            );
            return;
        }
        if !unit.is_empty() {
            if kind == TokenKind::Integer && !negative && (unit == "ms" || unit == "s") {
                kind = TokenKind::Duration;
            } else {
                self.error(
                    Code::MalformedNumber,
                    start,
                    format!("`{unit}` cannot follow a number"),
                );
                return;
            }
        }

        // Later stages read integers as `i64` without checking again.
        if kind != TokenKind::Decimal && self.text[start..suffix].parse::<i64>().is_err() {
            self.error(Code::MalformedNumber, start, "this number is too large");
            return;
        }
        self.push(kind, start);
    }
}

fn punctuation(byte: u8) -> Option<TokenKind> {
    Some(match byte {
        b'{' => TokenKind::LeftBrace,
        b'}' => TokenKind::RightBrace,
        b'(' => TokenKind::LeftParen,
        b')' => TokenKind::RightParen,
        b'[' => TokenKind::LeftBracket,
        b']' => TokenKind::RightBracket,
        b'<' => TokenKind::LeftAngle,
        b'>' => TokenKind::RightAngle,
        b',' => TokenKind::Comma,
        b':' => TokenKind::Colon,
        b'.' => TokenKind::Dot,
        b'?' => TokenKind::Question,
        b'=' => TokenKind::Equals,
        b'/' => TokenKind::Slash,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenKind::*;

    fn lex_ok(text: &str) -> Vec<(TokenKind, &str)> {
        let mut diagnostics = Vec::new();
        let tokens = lex(FileId(0), text, &mut diagnostics);
        assert_eq!(diagnostics, Vec::new(), "{text}");
        tokens
            .iter()
            .map(|token| (token.kind, &text[token.span.start..token.span.end]))
            .collect()
    }

    fn lex_codes(text: &str) -> Vec<Code> {
        let mut diagnostics = Vec::new();
        lex(FileId(0), text, &mut diagnostics);
        diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect()
    }

    #[test]
    fn ranges_are_not_decimals() {
        assert_eq!(
            lex_ok("1..10"),
            [(Integer, "1"), (DotDot, ".."), (Integer, "10"), (End, "")]
        );
        assert_eq!(
            lex_ok("-0.25..1.5"),
            [
                (Decimal, "-0.25"),
                (DotDot, ".."),
                (Decimal, "1.5"),
                (End, "")
            ]
        );
        assert_eq!(
            lex_ok("A.B"),
            [(Identifier, "A"), (Dot, "."), (Identifier, "B"), (End, "")]
        );
    }

    #[test]
    fn durations_and_rates() {
        assert_eq!(
            lex_ok("250ms 5s 5/s 30/min"),
            [
                (Duration, "250ms"),
                (Duration, "5s"),
                (Integer, "5"),
                (Slash, "/"),
                (Identifier, "s"),
                (Integer, "30"),
                (Slash, "/"),
                (Identifier, "min"),
                (End, "")
            ]
        );
    }

    #[test]
    fn comments_and_line_endings() {
        assert_eq!(
            lex_ok("a // b \"c\r\n// d\n\te"),
            [(Identifier, "a"), (Identifier, "e"), (End, "")]
        );
        assert_eq!(
            lex_ok("\"./a//b.frit\""),
            [(String, "\"./a//b.frit\""), (End, "")]
        );
    }

    #[test]
    fn strings_unescape() {
        let text = r#""a\"b\\c""#;
        assert_eq!(lex_ok(text), [(String, text), (End, "")]);
        assert_eq!(unescape(text), r#"a"b\c"#);
    }

    #[test]
    fn malformed_numbers() {
        for text in [
            "007",
            "5msx",
            "5x",
            "-5ms",
            "1.5s",
            "00.5",
            "99999999999999999999",
        ] {
            assert_eq!(lex_codes(text), [Code::MalformedNumber], "{text}");
        }
        assert_eq!(
            lex_ok("0 -0 0.0"),
            [(Integer, "0"), (Integer, "-0"), (Decimal, "0.0"), (End, "")]
        );
    }

    #[test]
    fn invalid_input() {
        assert_eq!(lex_codes("a ; b"), [Code::InvalidCharacter]);
        assert_eq!(lex_codes("- 1"), [Code::InvalidCharacter]);
        assert_eq!(lex_codes("é"), [Code::InvalidCharacter]);
        assert_eq!(lex_codes("\"abc\nx"), [Code::UnterminatedString]);
        assert_eq!(lex_codes("\"abc"), [Code::UnterminatedString]);
        assert_eq!(lex_codes(r#""a\nb""#), [Code::InvalidEscape]);
    }
}
