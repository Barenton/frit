//! The lockfile: which ID every message has, and which IDs are retired.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use crate::diagnostics::{Code, Diagnostic};

/// IDs below this belong to control messages.
pub const FIRST_ID: u32 = 16;
/// One past the last ID a frame can carry.
pub const ID_LIMIT: u32 = 65_536;
const VERSION: i64 = 1;
/// The most IDs one diagnostic lists by number.
const LISTED_IDS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lockfile {
    /// The ID the next new message gets.
    pub next: u32,
    pub messages: BTreeMap<u32, String>,
    pub retired: BTreeMap<u32, String>,
}

impl Default for Lockfile {
    fn default() -> Self {
        Self {
            next: FIRST_ID,
            messages: BTreeMap::new(),
            retired: BTreeMap::new(),
        }
    }
}

impl Lockfile {
    /// The canonical text. The compiler writes exactly this.
    pub fn render(&self) -> String {
        let mut out = String::from("# Written by frit. Commit this file.\n");
        let _ = writeln!(out, "version = {VERSION}");
        let _ = writeln!(out, "next = {}", self.next);
        for (header, table) in [("messages", &self.messages), ("retired", &self.retired)] {
            let _ = writeln!(out, "\n[{header}]");
            for (id, name) in table {
                let _ = writeln!(out, "{id} = \"{name}\"");
            }
        }
        out
    }

    /// The active messages by name.
    pub fn ids(&self) -> BTreeMap<&str, u32> {
        self.messages
            .iter()
            .map(|(id, name)| (name.as_str(), *id))
            .collect()
    }

    /// This lockfile with what another branch allocated beside it. Every entry here stays.
    /// An entry of `other` at an ID this file never reached stays as well, retired if this
    /// file already has its message. One at an ID this file uses is left out: its message,
    /// if the schema has it, is then numbered as a new one.
    pub fn reconcile(&self, other: &Lockfile) -> Lockfile {
        let mut merged = self.clone();
        merged.next = self.next.max(other.next);
        let active: BTreeSet<&str> = self.messages.values().map(String::as_str).collect();
        for (id, name) in other.messages.range(self.next..) {
            if active.contains(name.as_str()) {
                merged.retired.insert(*id, name.clone());
            } else {
                merged.messages.insert(*id, name.clone());
            }
        }
        for (id, name) in other.retired.range(self.next..) {
            merged.retired.insert(*id, name.clone());
        }
        merged
    }

    /// The lockfile after a build of a schema with exactly these messages: listed messages
    /// keep their IDs, new ones are numbered in byte order of their names, and listed
    /// messages that are gone are retired.
    pub fn allocate(&self, names: &BTreeSet<String>) -> Result<Lockfile, Diagnostic> {
        let mut updated = Lockfile {
            next: self.next,
            messages: BTreeMap::new(),
            retired: self.retired.clone(),
        };
        let mut listed = BTreeSet::new();
        for (id, name) in &self.messages {
            if names.contains(name) {
                updated.messages.insert(*id, name.clone());
                listed.insert(name.as_str());
            } else {
                updated.retired.insert(*id, name.clone());
            }
        }

        for name in names {
            if listed.contains(name.as_str()) {
                continue;
            }
            if updated.next >= ID_LIMIT {
                return Err(Diagnostic::new(
                    Code::IdsExhausted,
                    format!("no message ID is left for `{name}`"),
                )
                .with_help(
                    "IDs are never reused, and this lockfile has allocated all 65,520 of them",
                ));
            }
            updated.messages.insert(updated.next, name.clone());
            updated.next += 1;
        }
        Ok(updated)
    }
}

fn is_identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn is_message_name(text: &str) -> bool {
    text.split_once('.')
        .is_some_and(|(namespace, name)| is_identifier(namespace) && is_identifier(name))
}

fn list_ids(ids: &[u32]) -> String {
    let mut listed: Vec<String> = ids.iter().take(LISTED_IDS).map(u32::to_string).collect();
    if ids.len() > LISTED_IDS {
        listed.push(format!("and {} more", ids.len() - LISTED_IDS));
    }
    listed.join(", ")
}

/// Reads a lockfile. `path` is only used to place diagnostics.
pub fn parse(text: &str, path: &str) -> Result<Lockfile, Vec<Diagnostic>> {
    let fail = |code: Code, message: String| vec![Diagnostic::in_path(code, path, message)];

    let table: toml::Table = text
        .parse()
        .map_err(|error: toml::de::Error| fail(Code::LockfileSyntax, error.message().to_owned()))?;

    for key in table.keys() {
        if !matches!(key.as_str(), "version" | "next" | "messages" | "retired") {
            return Err(fail(
                Code::LockfileSyntax,
                format!("`{key}` does not belong in a lockfile"),
            ));
        }
    }
    match table.get("version") {
        Some(toml::Value::Integer(VERSION)) => {}
        Some(other) => {
            return Err(fail(
                Code::LockfileSyntax,
                format!("lockfile version {other} is not one this compiler reads"),
            ))
        }
        None => {
            return Err(fail(
                Code::LockfileSyntax,
                "`version` is missing".to_owned(),
            ))
        }
    }

    // `next` comes first: every other check is made against it.
    let next = match table.get("next") {
        Some(toml::Value::Integer(next))
            if (i64::from(FIRST_ID)..=i64::from(ID_LIMIT)).contains(next) =>
        {
            *next as u32
        }
        Some(other) => {
            return Err(fail(
                Code::LockfileNext,
                format!(
                "`next` is {other}, and it must be a whole number from {FIRST_ID} to {ID_LIMIT}"
            ),
            ))
        }
        None => return Err(fail(Code::LockfileNext, "`next` is missing".to_owned())),
    };

    let mut diagnostics = Vec::new();
    let mut lockfile = Lockfile {
        next,
        ..Lockfile::default()
    };
    let mut twice = Vec::new();

    for header in ["messages", "retired"] {
        let entries = match table.get(header) {
            None => continue,
            Some(toml::Value::Table(entries)) => entries,
            Some(_) => {
                return Err(fail(
                    Code::LockfileSyntax,
                    format!("`{header}` must be a table"),
                ))
            }
        };

        for (key, value) in entries {
            let canonical = key.parse::<u32>().ok().filter(|id| id.to_string() == *key);
            let Some(id) = canonical else {
                diagnostics.push(Diagnostic::in_path(
                    Code::LockfileId,
                    path,
                    format!("`{key}` in `[{header}]` is not an ID written in decimal without leading zeros"),
                ));
                continue;
            };
            if id < FIRST_ID || id >= next {
                diagnostics.push(Diagnostic::in_path(
                    Code::LockfileId,
                    path,
                    format!("ID {id} in `[{header}]` is outside {FIRST_ID} to {}, the IDs allocated so far", i64::from(next) - 1),
                ));
                continue;
            }
            let name = match value {
                toml::Value::String(name) if is_message_name(name) => name,
                other => {
                    diagnostics.push(Diagnostic::in_path(
                        Code::LockfileName,
                        path,
                        format!("ID {id} in `[{header}]` maps to {other}, which is not a message name such as `Inventory.Equip`"),
                    ));
                    // The ID is still accounted for, so that it is not also reported missing.
                    lockfile.retired.entry(id).or_default();
                    continue;
                }
            };

            if lockfile.messages.contains_key(&id) || lockfile.retired.contains_key(&id) {
                twice.push(id);
            } else if header == "messages" {
                lockfile.messages.insert(id, name.clone());
            } else {
                lockfile.retired.insert(id, name.clone());
            }
        }
    }

    if !twice.is_empty() {
        diagnostics.push(
            Diagnostic::in_path(
                Code::LockfileId,
                path,
                format!("these IDs are listed twice: {}", list_ids(&twice)),
            )
            .with_help("keep one entry at the ID, move the other to the ID in `next`, and add one to `next`"),
        );
    }

    let missing: Vec<u32> = (FIRST_ID..next)
        .filter(|id| !lockfile.messages.contains_key(id) && !lockfile.retired.contains_key(id))
        .collect();
    if !missing.is_empty() {
        diagnostics.push(
            Diagnostic::in_path(
                Code::LockfileId,
                path,
                format!("these IDs are in neither table: {}", list_ids(&missing)),
            )
            .with_help("an entry was deleted. Restore it from source control, since allocating around the gap would renumber a message"),
        );
    }

    let mut names: BTreeMap<&str, u32> = BTreeMap::new();
    for (id, name) in &lockfile.messages {
        if let Some(first) = names.insert(name, *id) {
            diagnostics.push(Diagnostic::in_path(
                Code::LockfileName,
                path,
                format!("`{name}` is listed in `[messages]` at both {first} and {id}"),
            ));
        }
    }

    if diagnostics.is_empty() {
        Ok(lockfile)
    } else {
        Err(diagnostics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = "# Written by frit. Commit this file.
version = 1
next = 20

[messages]
16 = \"Inventory.Equip\"
17 = \"Inventory.Updated\"
19 = \"Combat.Hit\"

[retired]
18 = \"Inventory.Dropped\"
";

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn codes(text: &str) -> Vec<Code> {
        match parse(text, "frit.lock") {
            Ok(_) => Vec::new(),
            Err(diagnostics) => diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code)
                .collect(),
        }
    }

    #[test]
    fn reconciling_keeps_one_side_whole() {
        let file = |next: u32, messages: &[(u32, &str)], retired: &[(u32, &str)]| Lockfile {
            next,
            messages: messages
                .iter()
                .map(|(id, name)| (*id, (*name).to_owned()))
                .collect(),
            retired: retired
                .iter()
                .map(|(id, name)| (*id, (*name).to_owned()))
                .collect(),
        };
        // Both added `A.New`, the other side also allocated and retired past this one.
        let kept = file(18, &[(16, "A.Old"), (17, "A.New")], &[]);
        let other = file(
            21,
            &[(16, "A.Old"), (18, "A.New"), (20, "A.Late")],
            &[(17, "A.Gone"), (19, "A.Brief")],
        );
        let merged = kept.reconcile(&other);
        assert_eq!(
            merged,
            file(
                21,
                &[(16, "A.Old"), (17, "A.New"), (20, "A.Late")],
                &[(18, "A.New"), (19, "A.Brief")],
            )
        );
        // Every ID below `next` is still listed once, so the result parses.
        assert_eq!(parse(&merged.render(), "frit.lock"), Ok(merged));

        // The side that is behind adds nothing.
        assert_eq!(other.reconcile(&kept), other);
    }

    #[test]
    fn the_canonical_form_round_trips() {
        let lockfile = parse(EXAMPLE, "frit.lock").unwrap();
        assert_eq!(lockfile.next, 20);
        assert_eq!(lockfile.messages[&19], "Combat.Hit");
        assert_eq!(lockfile.retired[&18], "Inventory.Dropped");
        assert_eq!(lockfile.render(), EXAMPLE);
    }

    #[test]
    fn an_empty_lockfile_renders_both_tables() {
        assert_eq!(
            Lockfile::default().render(),
            "# Written by frit. Commit this file.\nversion = 1\nnext = 16\n\n[messages]\n\n[retired]\n"
        );
        assert_eq!(
            parse(&Lockfile::default().render(), "frit.lock").unwrap(),
            Lockfile::default()
        );
    }

    #[test]
    fn other_layouts_are_read() {
        let text = "next = 18\r\nversion = 1\r\n[retired]\r\n17 = 'A.Old' # gone\r\n[messages]\r\n16 = \"A.B\"\r\n";
        let lockfile = parse(text, "frit.lock").unwrap();
        assert_eq!(lockfile.messages[&16], "A.B");
        assert_eq!(lockfile.retired[&17], "A.Old");
        assert_ne!(lockfile.render(), text);

        let lockfile = parse("version = 1\nnext = 16\n", "frit.lock").unwrap();
        assert_eq!(lockfile, Lockfile::default());
    }

    #[test]
    fn allocation_keeps_retires_and_numbers_in_name_order() {
        let lockfile = parse(EXAMPLE, "frit.lock").unwrap();
        let updated = lockfile
            .allocate(&names(&[
                "Inventory.Equip",
                "Combat.Hit",
                "Zone.Enter",
                "Combat.Block",
                "Inventory.Dropped",
            ]))
            .unwrap();
        assert_eq!(
            updated.render(),
            "# Written by frit. Commit this file.
version = 1
next = 23

[messages]
16 = \"Inventory.Equip\"
19 = \"Combat.Hit\"
20 = \"Combat.Block\"
21 = \"Inventory.Dropped\"
22 = \"Zone.Enter\"

[retired]
17 = \"Inventory.Updated\"
18 = \"Inventory.Dropped\"
"
        );

        // Nothing changes when the schema has not.
        assert_eq!(
            updated
                .allocate(&names(&[
                    "Inventory.Equip",
                    "Combat.Hit",
                    "Zone.Enter",
                    "Combat.Block",
                    "Inventory.Dropped",
                ]))
                .unwrap(),
            updated
        );
    }

    #[test]
    fn ids_run_out_without_wrapping() {
        let mut lockfile = Lockfile {
            next: ID_LIMIT - 1,
            ..Lockfile::default()
        };
        lockfile = lockfile.allocate(&names(&["A.Last"])).unwrap();
        assert_eq!(lockfile.next, ID_LIMIT);
        assert_eq!(lockfile.messages[&(ID_LIMIT - 1)], "A.Last");

        let error = lockfile
            .allocate(&names(&["A.Last", "A.More"]))
            .unwrap_err();
        assert_eq!(error.code, Code::IdsExhausted);
        // A full lockfile is still valid for the schema it already covers.
        assert_eq!(lockfile.allocate(&names(&["A.Last"])).unwrap(), lockfile);
    }

    #[test]
    fn structural_errors() {
        assert_eq!(
            codes("version = 1\nnext = 16\n[messages\n"),
            [Code::LockfileSyntax]
        );
        assert_eq!(codes("version = 2\nnext = 16\n"), [Code::LockfileSyntax]);
        assert_eq!(codes("next = 16\n"), [Code::LockfileSyntax]);
        assert_eq!(
            codes("version = 1\nnext = 16\nextra = 1\n"),
            [Code::LockfileSyntax]
        );
        assert_eq!(codes("version = 1\n"), [Code::LockfileNext]);
        assert_eq!(codes("version = 1\nnext = 15\n"), [Code::LockfileNext]);
        assert_eq!(codes("version = 1\nnext = 65537\n"), [Code::LockfileNext]);
        assert_eq!(codes("version = 1\nnext = \"16\"\n"), [Code::LockfileNext]);
        assert_eq!(codes("version = 1\nnext = 16.0\n"), [Code::LockfileNext]);
    }

    #[test]
    fn entry_errors() {
        let with = |entries: &str| format!("version = 1\nnext = 18\n{entries}");
        assert_eq!(
            codes(&with("[messages]\n16 = \"A.B\"\n")),
            [Code::LockfileId],
            "17 is missing"
        );
        assert_eq!(
            codes(&with(
                "[messages]\n16 = \"A.B\"\n17 = \"A.C\"\n18 = \"A.D\"\n"
            )),
            [Code::LockfileId],
            "18 is not below next"
        );
        assert_eq!(
            codes(&with(
                "[messages]\n15 = \"A.B\"\n16 = \"A.C\"\n17 = \"A.D\"\n"
            )),
            [Code::LockfileId],
            "15 is a control ID"
        );
        assert_eq!(
            codes(&with("[messages]\n016 = \"A.B\"\n17 = \"A.C\"\n")),
            [Code::LockfileId, Code::LockfileId],
            "a leading zero, which leaves 16 missing"
        );
        assert_eq!(
            codes(&with(
                "[messages]\n16 = \"A.B\"\n17 = \"A.C\"\n[retired]\n17 = \"A.D\"\n"
            )),
            [Code::LockfileId],
            "17 is in both tables"
        );
        assert_eq!(
            codes(&with("[messages]\n16 = \"A.B\"\n17 = \"A.B\"\n")),
            [Code::LockfileName],
            "one name, two active IDs"
        );
        assert_eq!(
            codes(&with("[messages]\n16 = \"Equip\"\n17 = 4\n")),
            [Code::LockfileName, Code::LockfileName]
        );
        // A name may be retired more than once, and retired while active.
        assert_eq!(
            codes(&with("[messages]\n16 = \"A.B\"\n[retired]\n17 = \"A.B\"\n")),
            []
        );
    }
}
