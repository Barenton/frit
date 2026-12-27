//! Diagnostics: stable codes, and their text and JSON forms.

use std::fmt::Write;

use serde_json::{json, Value};

use crate::source::{FileId, Sources, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

macro_rules! codes {
    ($($name:ident = $text:literal, $summary:literal;)*) => {
        /// A code never changes meaning, and a retired code is never reused.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Code {
            $($name,)*
        }

        impl Code {
            pub const ALL: &'static [Code] = &[$(Code::$name,)*];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Code::$name => $text,)*
                }
            }

            /// One line for the diagnostic reference.
            pub fn summary(self) -> &'static str {
                match self {
                    $(Code::$name => $summary,)*
                }
            }
        }
    };
}

codes! {
    InvalidCharacter = "E0101", "A character that cannot start a token.";
    UnterminatedString = "E0102", "A string with no closing quote on its line.";
    InvalidEscape = "E0103", "An escape other than `\\\"` and `\\\\` in a string.";
    MalformedNumber = "E0104", "A number with leading zeros, an unknown suffix, or too many digits.";
    ByteOrderMark = "E0105", "A file that starts with a byte order mark.";
    InvalidUtf8 = "E0106", "A file that is not valid UTF-8.";

    UnexpectedToken = "E0201", "A token the grammar does not allow at that point.";
    MissingNamespace = "E0202", "A declaration in a file that has not named its namespace.";
    MisplacedImport = "E0203", "An import after the namespace or a declaration.";
    UnknownProperty = "E0204", "A message property that does not exist.";
    DuplicateProperty = "E0205", "A message property written twice.";
    MissingProperty = "E0206", "A message without its `from` property.";
    ReservedWord = "E0207", "A reserved word used as a name.";
    DuplicateNamespace = "E0208", "A second `namespace` line in one file.";

    ImportNotFound = "E0301", "An imported file that does not exist or cannot be read.";
    ImportCycle = "E0302", "Files that import each other in a cycle.";
    InvalidImportPath = "E0303", "An import path that breaks the path rules or leaves the project root.";
    ImportCaseMismatch = "E0304", "An import path that differs from the name on disk by letter case.";
    DuplicateDeclaration = "E0305", "Two declarations with the same name in one namespace.";
    DuplicateMember = "E0306", "Two fields, variants or arguments with the same name.";
    UnresolvedName = "E0307", "A type name that refers to nothing visible from the file.";
    NotAType = "E0308", "An event or request used as a type.";
    ReservedName = "E0309", "A name that generated code needs for itself.";
    NameCase = "E0310", "A namespace or declaration name that does not start with an uppercase letter.";
    CaseCollision = "E0311", "Two names that differ only by letter case.";
    ImportIsSymlink = "E0312", "An import path that goes through a symbolic link.";
    NamespaceCycle = "E0313", "Namespaces whose types depend on each other in a cycle.";

    InvalidConstraint = "E0401", "A constraint on a type that takes none.";
    InvalidRange = "E0402", "A numeric range that is not valid for its type.";
    InvalidLength = "E0403", "A length or count bound that is not valid.";
    RecursiveType = "E0404", "A type that contains itself.";
    NestingTooDeep = "E0405", "A type nested more than 32 levels deep.";
    InvalidOptional = "E0406", "An optional of an optional, an optional array element or an optional map value.";
    EmptyDeclaration = "E0407", "A struct, enum, union or variant body with nothing in it.";
    TooManyVariants = "E0408", "An enum or union with more than 256 variants.";
    TooManyFields = "E0409", "A struct, a variant or a tuple in `returns` with more than 128 fields.";
    TooManyNamespaces = "E0410", "A namespace that names types from more than 96 others.";
    InvalidTypeArguments = "E0411", "Type arguments on a type that takes none, or the wrong number of them.";
    InvalidKey = "E0412", "A map key or set element that is not a whole number, a string or an enum.";
    UnnamedCollection = "E0413", "A map or set written where a type is used, instead of declared with `type`.";
    RequiredReference = "E0414", "An Instance reference that is not optional.";
    ClassNameTaken = "E0415", "An Instance class with the name of a type or an alias declared in the same namespace.";

    PropertyNotAllowed = "E0501", "A property that this kind of message does not accept.";
    InvalidRate = "E0502", "A rate outside 1 to 10,000, a period outside 1 second to 1 hour, or a rate on an event the server sends.";
    TooManyArguments = "E0503", "An event with more than 16 arguments.";
    PayloadTooLarge = "E0504", "A message whose largest payload exceeds 65,535 bytes.";
    UnreliableTooLarge = "E0505", "An unreliable event that cannot fit in one unreliable packet.";
    DecodeCostTooHigh = "E0506", "A message whose largest decode cost exceeds the per-packet limit.";
    InvalidRequest = "E0507", "A request the server sends, an unreliable one, or a timeout outside 1 ms to 10 minutes.";
    UnreliableReference = "E0508", "An unreliable event that carries an Instance reference.";

    LockfileSyntax = "E0601", "A lockfile that does not parse or has an unknown version.";
    LockfileNext = "E0602", "A lockfile whose `next` is missing or out of range.";
    LockfileId = "E0603", "A lockfile ID that is out of range, malformed, missing or listed twice.";
    LockfileName = "E0604", "A lockfile name that is not a message name, or is listed twice as active.";
    LockfileMissing = "E0605", "No lockfile, although generated output exists.";
    LockfileOutdated = "E0606", "A lockfile that a locked build or verify would have to change.";
    IdsExhausted = "E0607", "No message IDs left to allocate.";
    LockfileConflict = "E0608", "A lockfile with a merge conflict and no side named, or a side named for a lockfile without one.";

    ConfigNotFound = "E0701", "No `frit.toml` in the working directory or above it.";
    ConfigSyntax = "E0702", "A `frit.toml` that does not parse.";
    ConfigValue = "E0703", "A configuration key that is unknown, missing or has an invalid value.";
    ConfigLimit = "E0704", "A configured limit the schema does not fit in, or one raised past its maximum.";
    OutputCollision = "E0705", "Generated output that would overwrite a file Frit does not manage, or share its name in the place with one.";
    OutputStale = "E0706", "Generated output that is missing, changed or left over.";
    OutputPath = "E0707", "An output path that leaves the project root or goes through a symbolic link.";
    Io = "E0708", "A file that could not be read or written.";
    ManifestUnreadable = "E0709", "A file to compare with that is not a manifest this compiler can read.";

    NoncanonicalLockfile = "W0601", "A lockfile that is valid but not in the form Frit writes.";
    UnusedImport = "W0301", "An import nothing is used from.";
    NoMessages = "W0501", "A schema that declares no messages.";
    ModuleTooLarge = "W0701", "A generated module too large for Studio to take as a script's source.";
}

impl Code {
    pub fn severity(self) -> Severity {
        if self.as_str().starts_with('W') {
            Severity::Warning
        } else {
            Severity::Error
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub code: Code,
    pub message: String,
    /// A path relative to the project root, for diagnostics about a file that is not a loaded
    /// schema file.
    pub path: Option<String>,
    pub file: Option<FileId>,
    pub span: Option<Span>,
    pub help: Option<String>,
}

impl Diagnostic {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            path: None,
            file: None,
            span: None,
            help: None,
        }
    }

    pub fn at(code: Code, file: FileId, span: Span, message: impl Into<String>) -> Self {
        Self {
            file: Some(file),
            span: Some(span),
            ..Self::new(code, message)
        }
    }

    pub fn in_path(code: Code, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: Some(path.into()),
            ..Self::new(code, message)
        }
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn severity(&self) -> Severity {
        self.code.severity()
    }

    fn file_path<'a>(&'a self, sources: &'a Sources) -> Option<&'a str> {
        match self.file {
            Some(file) => Some(&sources.get(file).path),
            None => self.path.as_deref(),
        }
    }
}

pub fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity() == Severity::Error)
}

/// Orders diagnostics by file, position and code, so that output does not depend on the order
/// the stages ran in.
pub fn sort(diagnostics: &mut [Diagnostic], sources: &Sources) {
    diagnostics.sort_by(|a, b| {
        let key = |diagnostic: &Diagnostic| {
            (
                diagnostic.file_path(sources).map(str::to_owned),
                diagnostic.span,
                diagnostic.code,
            )
        };
        key(a).cmp(&key(b)).then_with(|| a.message.cmp(&b.message))
    });
}

pub struct Style {
    pub color: bool,
}

impl Style {
    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

pub fn render_text(diagnostics: &[Diagnostic], sources: &Sources, style: &Style) -> String {
    let mut out = String::new();
    for diagnostic in diagnostics {
        let color = match diagnostic.severity() {
            Severity::Error => "1;31",
            Severity::Warning => "1;33",
        };
        let label = format!(
            "{}[{}]",
            diagnostic.severity().label(),
            diagnostic.code.as_str()
        );
        let _ = writeln!(
            out,
            "{}: {}",
            style.paint(color, &label),
            diagnostic.message
        );

        match (diagnostic.file, diagnostic.span) {
            (Some(file), Some(span)) => {
                let source = sources.get(file);
                let start = source.position(span.start);
                let end = source.position(span.end);
                let _ = writeln!(out, "  --> {}:{}:{}", source.path, start.line, start.column);

                let text = source.line_text(start.line);
                let width = if end.line == start.line {
                    (end.column - start.column).max(1)
                } else {
                    (text.chars().count() + 1 - start.column).max(1)
                };
                let number = start.line.to_string();
                let gutter = " ".repeat(number.len());
                let _ = writeln!(out, " {gutter} |");
                let _ = writeln!(out, " {number} | {}", text.replace('\t', " "));
                let _ = writeln!(
                    out,
                    " {gutter} | {}{}",
                    " ".repeat(start.column - 1),
                    style.paint(color, &"^".repeat(width))
                );
            }
            _ => {
                if let Some(path) = diagnostic.file_path(sources) {
                    let _ = writeln!(out, "  --> {path}");
                }
            }
        }

        if let Some(help) = &diagnostic.help {
            let _ = writeln!(out, "  help: {help}");
        }
        out.push('\n');
    }
    out
}

/// Two-space indentation, LF line endings and a final newline.
pub fn pretty_json(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("a JSON value always serializes");
    text.push('\n');
    text
}

/// The JSON form. Its shape is versioned and only grows.
pub fn render_json(diagnostics: &[Diagnostic], sources: &Sources) -> String {
    let position = |file: FileId, offset: usize| {
        let position = sources.get(file).position(offset);
        json!({ "line": position.line, "column": position.column })
    };

    let items: Vec<Value> = diagnostics
        .iter()
        .map(|diagnostic| {
            let (start, end) = match (diagnostic.file, diagnostic.span) {
                (Some(file), Some(span)) => (position(file, span.start), position(file, span.end)),
                _ => (Value::Null, Value::Null),
            };
            json!({
                "code": diagnostic.code.as_str(),
                "severity": diagnostic.severity().label(),
                "file": diagnostic.file_path(sources),
                "start": start,
                "end": end,
                "message": diagnostic.message,
                "help": diagnostic.help,
            })
        })
        .collect();

    pretty_json(&json!({ "version": 1, "diagnostics": items }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::SourceFile;

    #[test]
    fn codes_are_unique_and_well_formed() {
        let mut seen = std::collections::BTreeSet::new();
        for code in Code::ALL {
            let text = code.as_str();
            assert!(seen.insert(text), "{text} is used twice");
            assert_eq!(text.len(), 5);
            assert!(text.starts_with('E') || text.starts_with('W'));
            assert!(text[1..].bytes().all(|byte| byte.is_ascii_digit()));
        }
    }

    #[test]
    fn text_points_at_the_span() {
        let mut sources = Sources::default();
        let file = sources.add(SourceFile::new(
            "net/main.frit".into(),
            "namespace A\nstruct b {}\n".into(),
        ));
        let diagnostic = Diagnostic::at(Code::NameCase, file, Span::new(19, 20), "bad name")
            .with_help("rename it");
        let text = render_text(&[diagnostic], &sources, &Style { color: false });
        assert_eq!(
            text,
            "error[E0310]: bad name\n  --> net/main.frit:2:8\n   |\n 2 | struct b {}\n   |        ^\n  help: rename it\n\n"
        );
    }

    #[test]
    fn json_has_positions_and_nulls() {
        let mut sources = Sources::default();
        let file = sources.add(SourceFile::new("a.frit".into(), "x".into()));
        let located = Diagnostic::at(Code::InvalidCharacter, file, Span::new(0, 1), "bad \"x\"");
        let bare = Diagnostic::new(Code::NoMessages, "nothing");
        let text = render_json(&[located, bare], &sources);
        assert!(text.contains("\"code\": \"E0101\""));
        assert!(text.contains("\"message\": \"bad \\\"x\\\"\""));
        assert!(text.contains("\"severity\": \"warning\""));
        assert!(text.contains("\"file\": null"));
    }
}
