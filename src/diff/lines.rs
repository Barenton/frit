//! A manifest as lines that can be compared with another's.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::manifest;

/// A build, as its manifest describes it.
pub struct Build {
    pub fingerprint: String,
    pub(super) compiler: String,
    pub(super) messages: Items,
    /// Every type that a message or another type names.
    pub(super) types: Items,
    /// The names of the types, each after the ones inside it.
    pub(super) order: Vec<String>,
    /// The tables of settings: the same ones, in the same order, for every build.
    pub(super) settings: Vec<(&'static str, Item)>,
}

pub(super) type Items = BTreeMap<String, Item>;

/// A message, a type or a table of settings.
#[derive(Default)]
pub(super) struct Item {
    pub kind: String,
    /// What the fingerprint covers.
    pub contract: Vec<Line>,
    /// What it does not.
    pub policy: Vec<Line>,
}

pub(super) struct Line {
    pub group: Group,
    pub name: String,
    pub text: Vec<Piece>,
    /// Whether the value is the project's, which has a line of its own.
    pub is_inherited: bool,
}

/// Lines with the same name are the same line of two builds only within a group: an argument
/// can be called `from`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Kind,
    /// A property, a setting, a field of a struct or a variant.
    Member,
    Argument,
    Returned,
}

/// The names of declared types are kept apart from the text around them: a type can change
/// under its name, and can get another name without changing.
pub(super) enum Piece {
    Text(String),
    Type(String),
}

impl Build {
    /// Reads a manifest, or returns `None` if the file is not one this compiler can read.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let manifest: Value = serde_json::from_str(&decode(bytes)?).ok()?;
        if manifest.get("version")?.as_u64()? != manifest::VERSION {
            return None;
        }
        let requests = manifest.get("requests")?;
        let project_timeout = requests.get("timeout_ms")?;
        let wire_version = plain(manifest.get("wire_version")?);
        let messages = named(manifest.get("messages")?, |entry| {
            message(entry, project_timeout)
        })?;
        let types = named(manifest.get("types")?, declared_type)?;
        let is_missing = |name| !types.contains_key(name);
        if messages.values().flat_map(Item::types).any(is_missing) {
            return None;
        }
        Some(Self {
            fingerprint: string(&manifest, "fingerprint")?,
            compiler: string(&manifest, "compiler")?,
            messages,
            order: inside_out(&types)?,
            types,
            settings: vec![
                (
                    "wire version",
                    Item {
                        contract: vec![Line::new(Group::Member, "", wire_version)],
                        ..Item::default()
                    },
                ),
                (
                    "limits",
                    Item {
                        contract: table(manifest.get("limits")?)?,
                        ..Item::default()
                    },
                ),
                ("runtime", policy(manifest.get("runtime")?)?),
                ("budgets", policy(manifest.get("budgets")?)?),
                ("requests", policy(requests)?),
            ],
        })
    }
}

/// Puts each type after the ones inside it, or returns `None` if one of those is not listed or
/// contains the type itself. A file can say that, although no schema does.
fn inside_out(types: &Items) -> Option<Vec<String>> {
    let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut waiting: BTreeMap<&str, usize> = BTreeMap::new();
    let mut order = Vec::new();
    for (name, item) in types {
        let inside = item.types();
        if inside.is_empty() {
            order.push(name.as_str());
        }
        waiting.insert(name, inside.len());
        for inner in inside {
            users.entry(inner).or_default().push(name);
        }
    }
    let mut index = 0;
    while let Some(name) = order.get(index) {
        for user in users.remove(name).into_iter().flatten() {
            let left = waiting.get_mut(user)?;
            *left -= 1;
            if *left == 0 {
                order.push(user);
            }
        }
        index += 1;
    }
    (order.len() == types.len()).then(|| order.into_iter().map(str::to_owned).collect())
}

/// The text of a file that a shell may have written. Windows PowerShell writes redirected
/// output as UTF-16, and puts a byte order mark before UTF-8.
fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16(&units).ok();
    }
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    String::from_utf8(text.to_vec()).ok()
}

fn string(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_owned)
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn named(entries: &Value, read: impl Fn(&Value) -> Option<Item>) -> Option<Items> {
    let entries = entries.as_array()?.iter();
    entries
        .map(|entry| Some((string(entry, "name")?, read(entry)?)))
        .collect()
}

fn table(value: &Value) -> Option<Vec<Line>> {
    let entries = value.as_object()?.iter();
    Some(
        entries
            .map(|(key, value)| Line::property(key, &plain(value)))
            .collect(),
    )
}

fn policy(value: &Value) -> Option<Item> {
    Some(Item {
        policy: table(value)?,
        ..Item::default()
    })
}

fn message(entry: &Value, project_timeout: &Value) -> Option<Item> {
    let kind = string(entry, "kind")?;
    let mut contract = vec![Line::new(Group::Kind, "", kind.clone())];
    for key in ["id", "from", "delivery"] {
        contract.push(Line::property(key, &plain(entry.get(key)?)));
    }
    contract.extend(fields(
        Group::Argument,
        "argument ",
        entry.get("arguments")?,
    )?);
    match entry.get("returns") {
        None | Some(Value::Null) => {}
        Some(Value::Array(record)) if record.is_empty() => {
            contract.push(Line::new(Group::Returned, "", "returns ()".to_owned()));
        }
        Some(Value::String(ty)) => {
            let mut line = Line::new(Group::Returned, "", "returns ".to_owned());
            line.push_type(ty);
            contract.push(line);
        }
        Some(record) => contract.extend(fields(Group::Returned, "returns ", record)?),
    }

    // As the schema writes them.
    let mut policy = Vec::new();
    if let Some(rate) = entry.get("rate").filter(|rate| !rate.is_null()) {
        let period = string(rate, "per")?;
        let period = match period.as_str() {
            "second" => "s",
            "minute" => "min",
            other => other,
        };
        let count = plain(rate.get("count")?);
        policy.push(Line::property("rate", &format!("{count}/{period}")));
    }
    if entry.get("batch")?.as_bool()? {
        policy.push(Line::property("batch", "true"));
    }
    if let Some(timeout) = entry.get("timeout_ms") {
        let text = match timeout.as_u64()? {
            whole if whole % 1_000 == 0 => format!("{}s", whole / 1_000),
            milliseconds => format!("{milliseconds}ms"),
        };
        policy.push(Line {
            is_inherited: timeout == project_timeout,
            ..Line::property("timeout", &text)
        });
    }
    Some(Item {
        kind,
        contract,
        policy,
    })
}

fn declared_type(entry: &Value) -> Option<Item> {
    let kind = string(entry, "kind")?;
    let mut contract = vec![Line::new(Group::Kind, "", kind.clone())];
    match kind.as_str() {
        "struct" => contract.extend(fields(Group::Member, "", entry.get("fields")?)?),
        "enum" => {
            for variant in entry.get("variants")?.as_array()? {
                let name = variant.as_str()?;
                contract.push(Line::new(Group::Member, name, name.to_owned()));
            }
        }
        "union" => {
            for variant in entry.get("variants")?.as_array()? {
                contract.push(union_variant(variant)?);
            }
        }
        "map" | "set" => {
            for key in ["key", "value", "element"] {
                if let Some(ty) = entry.get(key) {
                    let mut line = Line::new(Group::Member, key, format!("{key}: "));
                    line.push_type(ty.as_str()?);
                    contract.push(line);
                }
            }
            let (min, max) = (plain(entry.get("min")?), plain(entry.get("max")?));
            contract.push(Line::property("size", &format!("{min}..{max}")));
        }
        _ => return None,
    }
    Some(Item {
        kind,
        contract,
        policy: Vec::new(),
    })
}

fn union_variant(variant: &Value) -> Option<Line> {
    let name = string(variant, "name")?;
    let mut line = Line::new(Group::Member, &name, name.clone());
    let fields = variant.get("fields")?.as_array()?;
    for (index, field) in fields.iter().enumerate() {
        let opening = if index == 0 { " { " } else { ", " };
        line.push(format!("{opening}{}: ", string(field, "name")?));
        line.push_type(&string(field, "type")?);
    }
    if !fields.is_empty() {
        line.push(" }".to_owned());
    }
    Some(line)
}

fn fields(group: Group, prefix: &str, value: &Value) -> Option<Vec<Line>> {
    let fields = value.as_array()?.iter();
    fields
        .map(|field| {
            let name = string(field, "name")?;
            let mut line = Line::new(group, &name, format!("{prefix}{name}: "));
            line.push_type(&string(field, "type")?);
            Some(line)
        })
        .collect()
}

/// A float with the ends that this compiler would write. The first release left the point out
/// of the largest ones, which `f32(0..)` has.
fn repaired(ty: &str) -> Option<String> {
    let (kind @ ("f32" | "f64"), rest) = ty.split_once('(')? else {
        return None;
    };
    let (range, rest) = rest.split_once(')')?;
    let (min, max) = range.split_once("..")?;
    let (min, max) = (manifest::pointed(min), manifest::pointed(max));
    Some(format!("{kind}({min}..{max}){rest}"))
}

impl Line {
    fn new(group: Group, name: &str, text: String) -> Self {
        Self {
            group,
            name: name.to_owned(),
            text: vec![Piece::Text(text)],
            is_inherited: false,
        }
    }

    fn property(name: &str, value: &str) -> Self {
        Self::new(Group::Member, name, format!("{name}: {value}"))
    }

    fn push(&mut self, text: String) {
        self.text.push(Piece::Text(text));
    }

    /// Adds a type as the manifest writes it. What comes before the first bound has a dot in
    /// it only if it is the name of a declared type.
    fn push_type(&mut self, ty: &str) {
        let end = ty.find(['(', '<', '[', '?']).unwrap_or(ty.len());
        let (name, rest) = ty.split_at(end);
        if name.contains('.') {
            self.text.push(Piece::Type(name.to_owned()));
            self.push(rest.to_owned());
        } else {
            self.push(repaired(ty).unwrap_or_else(|| ty.to_owned()));
        }
    }

    /// The same line of the other build, if it has it.
    pub fn find_in<'a>(&self, lines: &'a [Line]) -> Option<&'a Line> {
        lines
            .iter()
            .find(|line| line.group == self.group && line.name == self.name)
    }

    pub fn render(&self) -> String {
        self.text
            .iter()
            .map(|piece| match piece {
                Piece::Text(text) | Piece::Type(text) => text.as_str(),
            })
            .collect()
    }
}

impl Item {
    /// The declared types that the item names.
    pub fn types(&self) -> BTreeSet<&str> {
        self.contract
            .iter()
            .flat_map(|line| &line.text)
            .filter_map(|piece| match piece {
                Piece::Type(name) => Some(name.as_str()),
                Piece::Text(_) => None,
            })
            .collect()
    }
}
