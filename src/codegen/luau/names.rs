//! Names and literals for generated Luau: a pool of local names that avoids collisions with
//! the schema's own, and the spellings derived from schema names.

use std::collections::BTreeSet;

/// Words a generated local cannot be called: Luau's keywords, and the globals generated
/// code refers to.
const RESERVED: [&str; 46] = [
    "and",
    "break",
    "do",
    "else",
    "elseif",
    "end",
    "false",
    "for",
    "function",
    "if",
    "in",
    "local",
    "nil",
    "not",
    "or",
    "repeat",
    "return",
    "then",
    "true",
    "until",
    "while",
    "continue",
    "export",
    "type",
    "typeof",
    "buffer",
    "utf8",
    "table",
    "math",
    "string",
    "error",
    "getmetatable",
    "game",
    "script",
    "require",
    "task",
    "self",
    "Vector2",
    "Vector3",
    "Color3",
    "CFrame",
    "BrickColor",
    "DateTime",
    "Player",
    "select",
    "tostring",
];

/// The names in scope where generated code is being written.
#[derive(Clone)]
pub struct Names {
    taken: BTreeSet<String>,
}

impl Names {
    pub fn new() -> Names {
        Names {
            taken: RESERVED.iter().map(|word| (*word).to_owned()).collect(),
        }
    }

    /// Takes the name exactly. Used for names the schema fixes, such as parameters.
    pub fn reserve(&mut self, name: &str) {
        self.taken.insert(name.to_owned());
    }

    /// The name, or the name with the first suffix that makes it unused.
    pub fn fresh(&mut self, base: &str) -> String {
        let mut candidate = base.to_owned();
        let mut suffix = 2;
        while self.taken.contains(&candidate) {
            candidate = format!("{base}{suffix}");
            suffix += 1;
        }
        self.taken.insert(candidate.clone());
        candidate
    }
}

impl Default for Names {
    fn default() -> Names {
        Names::new()
    }
}

/// A Luau string literal. Schema names are identifiers and the texts written here are
/// ASCII, so only the two characters that need escaping are handled.
pub fn string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A size or a decode cost as a literal. A type that no message can carry may describe more
/// than a double counts exactly, and such a number only has to be too large.
pub fn count(number: u64) -> String {
    number.min(1 << f64::MANTISSA_DIGITS).to_string()
}
