//! The rules about names: case, reserved words, duplicates and collisions.

use std::collections::{BTreeMap, BTreeSet};

use super::types::builtin;
use super::Resolver;
use crate::diagnostics::Code;
use crate::source::Span;
use crate::syntax::ast::{self, PropertyValue};

pub(crate) const LUAU_RESERVED: [&str; 21] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

/// Members of the generated root module, which a namespace would shadow.
const ROOT_MEMBERS: [&str; 13] = [
    "Start",
    "StartAsync",
    "WaitUntilReadyAsync",
    "Destroy",
    "Flush",
    "State",
    "OnPlayerReady",
    "OnPlayerRefused",
    "IsReady",
    "Except",
    "Error",
    "Counters",
    "PlayerCounters",
];

/// Members of the instances that hold the generated modules. `script.Parent` is the
/// instance's parent whatever its children are called, so a module of that name could not
/// be required. Lowercase members cannot collide: a namespace starts with an uppercase
/// letter.
const INSTANCE_MEMBERS: [&str; 52] = [
    "AddTag",
    "AncestryChanged",
    "Archivable",
    "AttributeChanged",
    "Capabilities",
    "Changed",
    "ChildAdded",
    "ChildRemoved",
    "ClassName",
    "ClearAllChildren",
    "Clone",
    "DescendantAdded",
    "DescendantRemoving",
    "Destroying",
    "FindFirstAncestor",
    "FindFirstAncestorOfClass",
    "FindFirstAncestorWhichIsA",
    "FindFirstChild",
    "FindFirstChildOfClass",
    "FindFirstChildWhichIsA",
    "FindFirstDescendant",
    "GetActor",
    "GetAttribute",
    "GetAttributeChangedSignal",
    "GetAttributes",
    "GetChildren",
    "GetDebugId",
    "GetDescendants",
    "GetFullName",
    "GetPropertyChangedSignal",
    "GetStyled",
    "GetStyledPropertyChangedSignal",
    "GetTags",
    "HasTag",
    "IsA",
    "IsAncestorOf",
    "IsDescendantOf",
    "IsPropertyModified",
    "LinkedSource",
    "Name",
    "Parent",
    "QueryDescendants",
    "Remove",
    "RemoveTag",
    "ResetPropertyToDefault",
    "RobloxLocked",
    "Sandboxed",
    "SetAttribute",
    "Source",
    "StyledPropertiesChanged",
    "UniqueId",
    "WaitForChild",
];

/// Modules the generator writes beside the namespace modules. A namespace with one of these
/// names, in any letter case, would take its file.
const SIDE_MODULES: [&str; 4] = ["init", "link", "routes", "transport"];

/// Members of a generated event, which a message name would be confused with.
const EVENT_MEMBERS: [&str; 5] = ["Fire", "FireAll", "FireList", "On", "CallAsync"];

impl<'a> Resolver<'a> {
    pub(super) fn check_names(&mut self) {
        let loaded = self.loaded;

        // Namespaces, each reported where it is first named.
        let mut namespaces: BTreeMap<&str, (usize, Span)> = BTreeMap::new();
        for (file, loaded_file) in loaded.files.iter().enumerate() {
            if let Some(namespace) = &loaded_file.ast.namespace {
                namespaces
                    .entry(&namespace.text)
                    .or_insert((file, namespace.span));
            }
        }
        let mut lowered: BTreeMap<String, &str> = BTreeMap::new();
        for (name, (file, span)) in &namespaces {
            if !name.starts_with(|first: char| first.is_ascii_uppercase()) {
                self.error(
                    Code::NameCase,
                    *file,
                    *span,
                    format!("namespace `{name}` must start with an uppercase letter"),
                );
            }
            if SIDE_MODULES.contains(&name.to_ascii_lowercase().as_str()) {
                self.error(
                    Code::ReservedName,
                    *file,
                    *span,
                    format!(
                        "a namespace cannot be named `{name}`, which is the name of a generated module"
                    ),
                );
            }
            if INSTANCE_MEMBERS.contains(name) {
                self.error(
                    Code::ReservedName,
                    *file,
                    *span,
                    format!(
                        "a namespace cannot be named `{name}`, which every Roblox instance defines"
                    ),
                );
            }
            if ROOT_MEMBERS.contains(name) {
                self.error(
                    Code::ReservedName,
                    *file,
                    *span,
                    format!(
                        "a namespace cannot be named `{name}`, which the generated module defines"
                    ),
                );
            }
            if let Some(other) = lowered.insert(name.to_ascii_lowercase(), name) {
                self.error(
                    Code::CaseCollision,
                    *file,
                    *span,
                    format!("namespaces `{other}` and `{name}` differ only by letter case"),
                );
            }
        }

        let mut lowered: BTreeMap<(&str, String), &str> = BTreeMap::new();
        for index in 0..self.declarations.len() {
            let declared = &self.declarations[index];
            let (file, namespace, declaration) = (declared.file, declared.namespace, declared.ast);
            let name = declaration.name();

            if builtin(&name.text).is_some() {
                self.error(
                    Code::ReservedName,
                    file,
                    name.span,
                    format!("`{}` is a built-in type", name.text),
                );
            } else if !name
                .text
                .starts_with(|first: char| first.is_ascii_uppercase())
            {
                self.error(
                    Code::NameCase,
                    file,
                    name.span,
                    format!(
                        "{} `{}` must start with an uppercase letter",
                        declaration.describe(),
                        name.text
                    ),
                );
            }
            if matches!(declaration, ast::Declaration::Message(_))
                && EVENT_MEMBERS.contains(&name.text.as_str())
            {
                self.error(
                    Code::ReservedName,
                    file,
                    name.span,
                    format!(
                        "a message cannot be named `{}`, which every generated event defines",
                        name.text
                    ),
                );
            }
            if self.is_canonical(index) {
                let key = (namespace, name.text.to_ascii_lowercase());
                if let Some(other) = lowered.insert(key, &name.text) {
                    self.error(
                        Code::CaseCollision,
                        file,
                        name.span,
                        format!("`{other}` and `{}` differ only by letter case", name.text),
                    );
                }
            }

            match declaration {
                ast::Declaration::Struct(declaration) => {
                    self.check_members(
                        file,
                        declaration.fields.iter().map(|field| &field.name),
                        "field",
                    );
                }
                ast::Declaration::Enum(declaration) => {
                    self.check_members(file, declaration.variants.iter(), "variant");
                }
                ast::Declaration::Union(declaration) => {
                    self.check_members(
                        file,
                        declaration.variants.iter().map(|variant| &variant.name),
                        "variant",
                    );
                    for variant in &declaration.variants {
                        let fields = variant.fields.iter().flatten();
                        for field in fields.clone() {
                            if field.name.text == "kind" {
                                self.error(
                                    Code::ReservedName,
                                    file,
                                    field.name.span,
                                    "a variant field cannot be named `kind`, which holds the variant's name",
                                );
                            }
                        }
                        self.check_members(file, fields.map(|field| &field.name), "field");
                    }
                }
                ast::Declaration::Alias(_) => {}
                ast::Declaration::Message(message) => {
                    for property in &message.properties {
                        let fields = match &property.value {
                            PropertyValue::Data(fields) => fields,
                            PropertyValue::Returns(ast::Returns::Tuple(fields)) => fields,
                            _ => continue,
                        };
                        self.check_members(
                            file,
                            fields.iter().map(|field| &field.name),
                            "argument",
                        );
                    }
                }
            }
        }
    }

    pub(super) fn check_members<'n>(
        &mut self,
        file: usize,
        names: impl Iterator<Item = &'n ast::Name>,
        what: &str,
    ) {
        let mut seen = BTreeSet::new();
        for name in names {
            if !seen.insert(name.text.as_str()) {
                self.error(
                    Code::DuplicateMember,
                    file,
                    name.span,
                    format!("{what} `{}` appears twice", name.text),
                );
            }
            if LUAU_RESERVED.contains(&name.text.as_str()) {
                self.error(
                    Code::ReservedName,
                    file,
                    name.span,
                    format!(
                        "`{}` is a reserved word in Luau and cannot name a {what}",
                        name.text
                    ),
                );
            }
        }
    }
}
