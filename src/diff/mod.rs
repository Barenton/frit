//! What changed between two builds, read from their manifests.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

mod lines;

pub use lines::Build;
use lines::{Group, Item, Items, Line, Piece};

pub struct Differences {
    /// Those in what the fingerprint covers.
    pub contract: Vec<Entry>,
    /// Those in what it does not.
    pub policy: Vec<Entry>,
}

pub struct Entry {
    title: String,
    /// What the other build had, after a `-`, and what this one has, after a `+`.
    lines: Vec<String>,
}

/// The differences as text, or nothing if there are none.
pub fn describe(before: &Build, after: &Build) -> String {
    let Differences {
        mut contract,
        policy,
    } = compare(before, after);
    if before.fingerprint == after.fingerprint {
        // Two compilers can write the same type in different ways.
        contract.clear();
    } else if contract.is_empty() {
        // They can also compute different fingerprints for the same schema.
        let line = |build: &Build| format!("{}, by frit {}", build.fingerprint, build.compiler);
        contract.push(Entry {
            title: "changed fingerprint".to_owned(),
            lines: vec![format!("- {}", line(before)), format!("+ {}", line(after))],
        });
    }

    let mut out = String::new();
    for (heading, entries) in [
        ("These change the fingerprint:", contract),
        ("These do not change the fingerprint:", policy),
    ] {
        if entries.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        let _ = writeln!(out, "{heading}");
        for entry in entries {
            let _ = writeln!(out, "  {}", entry.title);
            for line in entry.lines {
                let _ = writeln!(out, "    {line}");
            }
        }
    }
    out
}

pub fn compare(before: &Build, after: &Build) -> Differences {
    let mut contract = only_in("added", &after.messages, &before.messages);
    contract.extend(only_in("removed", &before.messages, &after.messages));
    let mut policy = Vec::new();

    let numbers = Numbers::new(before, after);
    let mut types: BTreeMap<&str, Entry> = both(&before.types, &after.types)
        .filter_map(|(name, old, new)| {
            let title = format!("changed {} {name}", new.kind);
            let entry = changed(title, numbers.changes(&old.contract, &new.contract))?;
            Some((name, entry))
        })
        .collect();
    let mut used = BTreeSet::new();
    for (name, old, new) in both(&before.messages, &after.messages) {
        let title = format!("changed {} {name}", new.kind);
        policy.extend(changed(
            title.clone(),
            numbers.changes(&old.policy, &new.policy),
        ));
        if form(old, &numbers.before) == form(new, &numbers.after) {
            continue;
        }
        let through: Vec<&str> = reached(old, &before.types)
            .intersection(&reached(new, &after.types))
            .copied()
            .filter(|name| types.contains_key(name))
            .collect();
        let lines = numbers.changes(&old.contract, &new.contract);
        debug_assert!(
            !(lines.is_empty() && through.is_empty()),
            "{name} changed, and nothing says how"
        );
        contract.push(Entry {
            title: if through.is_empty() {
                title
            } else {
                format!("{title}, through {}", through.join(", "))
            },
            lines,
        });
        used.extend(through);
    }
    // A type that no message uses is not part of the protocol.
    contract.extend(used.into_iter().filter_map(|name| types.remove(name)));

    for ((name, old), (_, new)) in before.settings.iter().zip(&after.settings) {
        let title = format!("changed {name}");
        contract.extend(changed(
            title.clone(),
            numbers.changes(&old.contract, &new.contract),
        ));
        policy.extend(changed(title, numbers.changes(&old.policy, &new.policy)));
    }
    Differences { contract, policy }
}

fn only_in(verb: &str, items: &Items, others: &Items) -> Vec<Entry> {
    items
        .iter()
        .filter(|(name, _)| !others.contains_key(*name))
        .map(|(name, item)| Entry {
            title: format!("{verb} {} {name}", item.kind),
            lines: Vec::new(),
        })
        .collect()
}

fn changed(title: String, lines: Vec<String>) -> Option<Entry> {
    (!lines.is_empty()).then_some(Entry { title, lines })
}

/// The items that both builds have, in the order of their names.
fn both<'a>(
    before: &'a Items,
    after: &'a Items,
) -> impl Iterator<Item = (&'a str, &'a Item, &'a Item)> {
    before
        .iter()
        .filter_map(|(name, old)| Some((name.as_str(), old, after.get(name)?)))
}

/// The types that an item uses, itself or inside another.
fn reached<'a>(item: &'a Item, types: &'a Items) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    let mut remaining = vec![item];
    while let Some(item) = remaining.pop() {
        for name in item.types() {
            if seen.insert(name) {
                remaining.push(&types[name]);
            }
        }
    }
    seen
}

/// A number for each type of both builds. Types of the same structure have the same one,
/// whatever they are called, because the fingerprint does not tell them apart.
struct Numbers<'a> {
    before: BTreeMap<&'a str, usize>,
    after: BTreeMap<&'a str, usize>,
}

impl<'a> Numbers<'a> {
    fn new(before: &'a Build, after: &'a Build) -> Self {
        let mut forms = BTreeMap::new();
        let mut number = |build: &'a Build| {
            let mut numbers = BTreeMap::new();
            for name in &build.order {
                let next = forms.len();
                let form = form(&build.types[name], &numbers);
                numbers.insert(name.as_str(), *forms.entry(form).or_insert(next));
            }
            numbers
        };
        Self {
            before: number(before),
            after: number(after),
        }
    }

    fn same(&self, old: &Line, new: &Line) -> bool {
        old.text.len() == new.text.len()
            && old.text.iter().zip(&new.text).all(|pair| match pair {
                (Piece::Text(old), Piece::Text(new)) => old == new,
                // A type that changed under its name has an entry of its own.
                (Piece::Type(old), Piece::Type(new)) => {
                    old == new || self.before[old.as_str()] == self.after[new.as_str()]
                }
                _ => false,
            })
    }

    fn changes(&self, old: &[Line], new: &[Line]) -> Vec<String> {
        let mut out = Vec::new();
        for line in old {
            match line.find_in(new) {
                Some(now) if line.is_inherited && now.is_inherited => {}
                Some(now) if self.same(line, now) => {}
                Some(now) => {
                    out.push(format!("- {}", line.render()));
                    out.push(format!("+ {}", now.render()));
                }
                None if line.is_inherited => {}
                None => out.push(format!("- {}", line.render())),
            }
        }
        for line in new {
            if !line.is_inherited && line.find_in(old).is_none() {
                out.push(format!("+ {}", line.render()));
            }
        }
        for (group, what) in [
            (Group::Member, "order"),
            (Group::Argument, "argument order"),
            (Group::Returned, "returned order"),
        ] {
            let (was, is) = (order(group, old, new), order(group, new, old));
            if was != is {
                out.push(format!("- {what}: {}", was.join(", ")));
                out.push(format!("+ {what}: {}", is.join(", ")));
            }
        }
        out
    }
}

/// The names of a group's lines that the other build has too, in the order of this one.
fn order<'a>(group: Group, lines: &'a [Line], others: &[Line]) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|line| line.group == group && line.find_in(others).is_some())
        .map(|line| line.name.as_str())
        .collect()
}

/// All that the fingerprint covers of an item, with numbers in place of the names of types.
fn form(item: &Item, numbers: &BTreeMap<&str, usize>) -> String {
    let mut out = String::new();
    for piece in item.contract.iter().flat_map(|line| &line.text) {
        let _ = match piece {
            Piece::Text(text) => writeln!(out, "{text}"),
            Piece::Type(name) => writeln!(out, "#{}", numbers[name.as_str()]),
        };
    }
    out
}
