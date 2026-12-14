//! Builds the schema model from the loaded files: looks up names, expands aliases and checks
//! everything the schema language says about names, types and message properties.

mod graph;
mod messages;
mod names;
mod references;

pub(crate) use names::LUAU_RESERVED;
mod collections;
#[cfg(test)]
mod tests;
mod types;

use std::collections::{BTreeMap, BTreeSet};

use crate::diagnostics::{Code, Diagnostic, Severity};
use crate::loader::Loaded;
use crate::model::{Alias, Origin, Schema, Type, TypeId};
use crate::source::{Sources, Span};
use crate::syntax::ast;

/// Returns the schema, or `None` if this stage reported an error.
pub fn resolve(
    loaded: &Loaded,
    sources: &Sources,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Schema> {
    let mut resolver = Resolver {
        loaded,
        sources,
        diagnostics,
        failed: false,
        declarations: Vec::new(),
        by_name: BTreeMap::new(),
        type_ids: BTreeMap::new(),
        aliases: BTreeMap::new(),
        used_imports: BTreeSet::new(),
    };
    let schema = resolver.run();
    (!resolver.failed).then_some(schema)
}

struct Declared<'a> {
    file: usize,
    namespace: &'a str,
    ast: &'a ast::Declaration,
}

/// A type and how many arrays and optionals it is wrapped in, not counting what a named type
/// contains.
type Resolved = Option<(Type, u32)>;

enum AliasState {
    Resolving,
    Done(Resolved),
}

struct Resolver<'a> {
    loaded: &'a Loaded,
    sources: &'a Sources,
    diagnostics: &'a mut Vec<Diagnostic>,
    failed: bool,
    declarations: Vec<Declared<'a>>,
    by_name: BTreeMap<(&'a str, &'a str), usize>,
    type_ids: BTreeMap<usize, TypeId>,
    aliases: BTreeMap<usize, AliasState>,
    /// Pairs of importing file and imported file where a name was resolved through the import.
    used_imports: BTreeSet<(usize, usize)>,
}

impl<'a> Resolver<'a> {
    fn push(&mut self, diagnostic: Diagnostic) {
        self.failed |= diagnostic.severity() == Severity::Error;
        self.diagnostics.push(diagnostic);
    }

    fn error(&mut self, code: Code, file: usize, span: Span, message: impl Into<String>) {
        let id = self.loaded.files[file].id;
        self.push(Diagnostic::at(code, id, span, message));
    }

    fn origin(&self, file: usize, span: Span) -> Origin {
        Origin {
            file: self.loaded.files[file].id,
            span,
        }
    }

    fn location(&self, file: usize, span: Span) -> String {
        let source = self.sources.get(self.loaded.files[file].id);
        format!("{}:{}", source.path, source.position(span.start).line)
    }

    fn run(&mut self) -> Schema {
        self.collect();
        self.check_names();

        let mut type_declarations: Vec<usize> = (0..self.declarations.len())
            .filter(|index| {
                let declaration = self.declarations[*index].ast;
                matches!(
                    declaration,
                    ast::Declaration::Struct(_)
                        | ast::Declaration::Enum(_)
                        | ast::Declaration::Union(_)
                ) || collections::declares_collection(declaration)
            })
            .filter(|index| self.is_canonical(*index))
            .collect();
        type_declarations.sort_by_key(|index| self.key(*index));
        for (id, index) in type_declarations.iter().enumerate() {
            self.type_ids.insert(*index, TypeId(id));
        }

        let mut schema = Schema::default();
        for index in &type_declarations {
            let def = self.type_def(*index);
            schema.types.push(def);
        }

        let mut others: Vec<usize> = (0..self.declarations.len())
            .filter(|index| self.is_canonical(*index) && !self.type_ids.contains_key(index))
            .collect();
        others.sort_by_key(|index| self.key(*index));
        for index in others {
            let declared = &self.declarations[index];
            let (file, namespace) = (declared.file, declared.namespace);
            match declared.ast {
                ast::Declaration::Alias(alias) => {
                    if let Some((target, _)) = self.alias_type(index) {
                        schema.aliases.push(Alias {
                            namespace: namespace.to_owned(),
                            name: alias.name.text.clone(),
                            target,
                            origin: self.origin(file, alias.name.span),
                        });
                    }
                }
                ast::Declaration::Message(message) => {
                    if let Some(message) = self.message(file, namespace, message) {
                        schema.messages.push(message);
                    }
                }
                _ => {}
            }
        }

        self.check_nesting(&schema);
        self.check_namespaces_used(&schema);
        self.check_namespaces(&schema);
        self.check_references(&schema);
        self.check_imports();
        if schema.messages.is_empty() && !self.failed {
            self.push(Diagnostic::new(
                Code::NoMessages,
                "the schema declares no messages, so there is nothing to send",
            ));
        }
        schema
    }

    fn key(&self, index: usize) -> (&'a str, &'a str) {
        let declared = &self.declarations[index];
        (declared.namespace, declared.ast.name().text.as_str())
    }

    /// False for the second of two declarations with one name.
    fn is_canonical(&self, index: usize) -> bool {
        self.by_name.get(&self.key(index)) == Some(&index)
    }

    fn collect(&mut self) {
        let loaded = self.loaded;
        for (file, loaded_file) in loaded.files.iter().enumerate() {
            let Some(namespace) = &loaded_file.ast.namespace else {
                continue;
            };
            for declaration in &loaded_file.ast.declarations {
                let index = self.declarations.len();
                self.declarations.push(Declared {
                    file,
                    namespace: &namespace.text,
                    ast: declaration,
                });
                let name = declaration.name();
                if let Some(first) = self
                    .by_name
                    .get(&(namespace.text.as_str(), name.text.as_str()))
                {
                    let first = &self.declarations[*first];
                    let help = format!(
                        "the first `{}` is declared at {}",
                        name.text,
                        self.location(first.file, first.ast.name().span)
                    );
                    self.push(
                        Diagnostic::at(
                            Code::DuplicateDeclaration,
                            loaded_file.id,
                            name.span,
                            format!(
                                "`{}` is already declared in namespace `{}`",
                                name.text, namespace.text
                            ),
                        )
                        .with_help(help),
                    );
                } else {
                    self.by_name.insert((&namespace.text, &name.text), index);
                }
            }
        }
    }

    /// The declaration a type's name refers to, without checking that the file can see it.
    fn lookup(&self, namespace: &'a str, ty: &'a ast::Type) -> Option<usize> {
        let namespace = ty
            .namespace
            .as_ref()
            .map_or(namespace, |name| name.text.as_str());
        self.by_name
            .get(&(namespace, ty.name.text.as_str()))
            .copied()
    }

    fn check_imports(&mut self) {
        let loaded = self.loaded;
        let has_messages = |file: usize| {
            loaded.files[file]
                .ast
                .declarations
                .iter()
                .any(|declaration| matches!(declaration, ast::Declaration::Message(_)))
        };

        for (file, loaded_file) in loaded.files.iter().enumerate() {
            for (import, target) in loaded_file.ast.imports.iter().zip(&loaded_file.imports) {
                let Some(target) = *target else {
                    continue;
                };
                // A file of imports only exists to pull other files in.
                let only_imports = loaded.files[target].ast.namespace.is_none();
                if self.used_imports.contains(&(file, target))
                    || has_messages(target)
                    || only_imports
                {
                    continue;
                }
                self.push(Diagnostic::at(
                    Code::UnusedImport,
                    loaded_file.id,
                    import.span,
                    format!("nothing from `{}` is used in this file", import.path),
                ));
            }
        }
    }
}
