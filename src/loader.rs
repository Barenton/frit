//! Reads the entry file and everything it imports.

use std::collections::BTreeMap;

use crate::diagnostics::{Code, Diagnostic};
use crate::fs::{self, EntryKind, FileSystem};
use crate::source::{FileId, SourceFile, Sources, Span};
use crate::syntax::{ast, lexer, parser};

pub struct LoadedFile {
    pub id: FileId,
    pub ast: ast::File,
    /// For each import in `ast.imports`, the index of the file it names, if it loaded.
    pub imports: Vec<Option<usize>>,
}

/// The files of a schema, the entry first and the rest in the order they were first imported.
pub struct Loaded {
    pub files: Vec<LoadedFile>,
    /// Every path the loader looked for, in order, whether or not it was there.
    pub attempted: Vec<String>,
}

pub fn load(
    fs: &dyn FileSystem,
    entry: &str,
    sources: &mut Sources,
    diagnostics: &mut Vec<Diagnostic>,
) -> Loaded {
    let mut loader = Loader {
        fs,
        sources,
        diagnostics,
        files: Vec::new(),
        by_path: BTreeMap::new(),
        open: Vec::new(),
        attempted: Vec::new(),
    };
    loader.run(entry);
    Loaded {
        files: loader.files,
        attempted: loader.attempted,
    }
}

/// Where an import was written.
#[derive(Clone, Copy)]
struct Origin {
    file: FileId,
    span: Span,
}

struct Loader<'a> {
    fs: &'a dyn FileSystem,
    sources: &'a mut Sources,
    diagnostics: &'a mut Vec<Diagnostic>,
    files: Vec<LoadedFile>,
    by_path: BTreeMap<String, usize>,
    /// Whether each file is still on the import path being walked.
    open: Vec<bool>,
    attempted: Vec<String>,
}

impl Loader<'_> {
    fn run(&mut self, entry: &str) {
        let Some(root) = self.read(entry, None) else {
            return;
        };

        // An explicit stack, so that a long chain of imports cannot overflow the call stack.
        let mut stack = vec![(root, 0)];
        while let Some(&(index, position)) = stack.last() {
            if position == self.files[index].ast.imports.len() {
                self.open[index] = false;
                stack.pop();
                continue;
            }
            if let Some(top) = stack.last_mut() {
                top.1 += 1;
            }

            let file = self.files[index].id;
            let import = self.files[index].ast.imports[position].clone();
            let origin = Origin {
                file,
                span: import.span,
            };
            let importer = self.sources.get(file).path.clone();

            let target = match resolve_import(&importer, &import.path) {
                Ok(target) => target,
                Err(problem) => {
                    self.diagnostics.push(Diagnostic::at(
                        Code::InvalidImportPath,
                        file,
                        import.span,
                        problem,
                    ));
                    continue;
                }
            };

            match self.by_path.get(&target).copied() {
                Some(existing) if self.open[existing] => {
                    let mut chain: Vec<&str> = stack
                        .iter()
                        .map(|(member, _)| self.sources.get(self.files[*member].id).path.as_str())
                        .skip_while(|path| *path != target)
                        .collect();
                    chain.push(&target);
                    let message = format!("imports form a cycle: {}", chain.join(" -> "));
                    self.diagnostics.push(Diagnostic::at(
                        Code::ImportCycle,
                        file,
                        import.span,
                        message,
                    ));
                }
                Some(existing) => self.files[index].imports[position] = Some(existing),
                None => {
                    if let Some(loaded) = self.read(&target, Some(origin)) {
                        self.files[index].imports[position] = Some(loaded);
                        stack.push((loaded, 0));
                    }
                }
            }
        }
    }

    fn report(&mut self, code: Code, path: &str, origin: Option<Origin>, message: String) {
        self.diagnostics.push(match origin {
            Some(origin) => Diagnostic::at(code, origin.file, origin.span, message),
            None => Diagnostic::in_path(code, path, message),
        });
    }

    /// Reads and parses one file. `origin` is the import that named it, or `None` for the
    /// entry file.
    fn read(&mut self, path: &str, origin: Option<Origin>) -> Option<usize> {
        self.attempted.push(path.to_owned());
        if let Err((code, message)) = locate(self.fs, path) {
            self.report(code, path, origin, message);
            return None;
        }
        let bytes = match self.fs.read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.report(
                    Code::ImportNotFound,
                    path,
                    origin,
                    format!("cannot read `{path}`: {error}"),
                );
                return None;
            }
        };

        let (text, decoded) = match String::from_utf8(bytes) {
            Ok(text) => (text, true),
            Err(_) => (String::new(), false),
        };
        let id = self.sources.add(SourceFile::new(path.to_owned(), text));
        let source = self.sources.get(id);

        let mut ast = ast::File {
            imports: Vec::new(),
            namespace: None,
            declarations: Vec::new(),
        };
        if !decoded {
            self.diagnostics.push(Diagnostic::in_path(
                Code::InvalidUtf8,
                path,
                format!("`{path}` is not valid UTF-8"),
            ));
        } else if source.text.starts_with('\u{feff}') {
            self.diagnostics.push(
                Diagnostic::at(
                    Code::ByteOrderMark,
                    id,
                    Span::new(0, '\u{feff}'.len_utf8()),
                    "a schema file cannot start with a byte order mark",
                )
                .with_help("save the file as UTF-8 without a BOM"),
            );
        } else {
            let errors_before = self.diagnostics.len();
            let tokens = lexer::lex(id, &source.text, self.diagnostics);
            // Parsing around a lexical error mostly reports the same problem again.
            if self.diagnostics.len() == errors_before {
                ast = parser::parse(id, &source.text, &tokens, self.diagnostics);
            }
        }

        let index = self.files.len();
        self.files.push(LoadedFile {
            id,
            imports: vec![None; ast.imports.len()],
            ast,
        });
        self.open.push(true);
        self.by_path.insert(path.to_owned(), index);
        Some(index)
    }
}

/// Checks that `path` names a file, spelled exactly as on disk, without passing through a
/// symbolic link.
fn locate(fs: &dyn FileSystem, path: &str) -> Result<(), (Code, String)> {
    let mut current = String::new();
    for segment in path.split('/') {
        let names = fs.list(&current).unwrap_or_default();
        if !names.iter().any(|name| name == segment) {
            let other_case = names
                .iter()
                .find(|name| name.to_lowercase() == segment.to_lowercase());
            return Err(match other_case {
                Some(actual) => (
                    Code::ImportCaseMismatch,
                    format!(
                        "`{path}` does not match the name on disk, `{}`",
                        fs::join(&current, actual)
                    ),
                ),
                None => (Code::ImportNotFound, format!("`{path}` does not exist")),
            });
        }

        current = fs::join(&current, segment);
        if fs.kind(&current).ok().flatten() == Some(EntryKind::Symlink) {
            return Err((
                Code::ImportIsSymlink,
                format!("`{current}` is a symbolic link, and schema paths do not follow them"),
            ));
        }
    }

    match fs.kind(&current) {
        Ok(Some(EntryKind::File)) => Ok(()),
        _ => Err((Code::ImportNotFound, format!("`{path}` is not a file"))),
    }
}

/// Turns an import path as written into a path relative to the project root.
pub fn resolve_import(importer: &str, written: &str) -> Result<String, String> {
    if !(written.starts_with("./") || written.starts_with("../")) {
        return Err(format!(
            "an import path starts with `./` or `../`, and `{written}` does not"
        ));
    }
    if written.contains('\\') {
        return Err("an import path uses `/` as its separator".to_owned());
    }
    if !written.ends_with(".frit") {
        return Err(format!("`{written}` does not end in `.frit`"));
    }

    let mut segments: Vec<&str> = fs::parent(importer)
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    for segment in written.split('/') {
        match segment {
            "" => return Err(format!("`{written}` has an empty segment")),
            "." => {}
            ".." => {
                if segments.pop().is_none() {
                    return Err(format!("`{written}` leaves the project root"));
                }
            }
            name => segments.push(name),
        }
    }
    Ok(segments.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::MemoryFileSystem;

    fn load_from(fs: &MemoryFileSystem, entry: &str) -> (Loaded, Sources, Vec<Diagnostic>) {
        let mut sources = Sources::default();
        let mut diagnostics = Vec::new();
        let loaded = load(fs, entry, &mut sources, &mut diagnostics);
        (loaded, sources, diagnostics)
    }

    fn codes(diagnostics: &[Diagnostic]) -> Vec<Code> {
        diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect()
    }

    #[test]
    fn resolves_relative_paths() {
        assert_eq!(resolve_import("main.frit", "./a.frit").unwrap(), "a.frit");
        assert_eq!(
            resolve_import("net/main.frit", "./sub/../a.frit").unwrap(),
            "net/a.frit"
        );
        assert_eq!(
            resolve_import("net/deep/main.frit", "../../a.frit").unwrap(),
            "a.frit"
        );
        assert!(resolve_import("net/main.frit", "../../a.frit").is_err());
        assert!(resolve_import("main.frit", "a.frit").is_err());
        assert!(resolve_import("main.frit", "/a.frit").is_err());
        assert!(resolve_import("main.frit", ".\\a.frit").is_err());
        assert!(resolve_import("main.frit", "./a//b.frit").is_err());
        assert!(resolve_import("main.frit", "./a.txt").is_err());
        assert!(resolve_import("main.frit", "./a/").is_err());
    }

    #[test]
    fn loads_each_file_once_in_import_order() {
        let fs = MemoryFileSystem::new()
            .with(
                "net/main.frit",
                "import \"./b.frit\"\nimport \"./a.frit\"\n",
            )
            .with("net/a.frit", "import \"./shared/c.frit\"\nnamespace A\n")
            .with("net/b.frit", "import \"./shared/c.frit\"\nnamespace B\n")
            .with("net/shared/c.frit", "namespace C\n");
        let (loaded, sources, diagnostics) = load_from(&fs, "net/main.frit");
        assert_eq!(diagnostics, Vec::new());
        let paths: Vec<&str> = loaded
            .files
            .iter()
            .map(|file| sources.get(file.id).path.as_str())
            .collect();
        assert_eq!(
            paths,
            [
                "net/main.frit",
                "net/b.frit",
                "net/shared/c.frit",
                "net/a.frit"
            ]
        );
        assert_eq!(loaded.files[0].imports, [Some(1), Some(3)]);
        assert_eq!(loaded.files[3].imports, [Some(2)]);
    }

    #[test]
    fn reports_cycles_with_the_chain() {
        let fs = MemoryFileSystem::new()
            .with("main.frit", "import \"./a.frit\"\n")
            .with("a.frit", "import \"./b.frit\"\n")
            .with("b.frit", "import \"./a.frit\"\n");
        let (_, _, diagnostics) = load_from(&fs, "main.frit");
        assert_eq!(codes(&diagnostics), [Code::ImportCycle]);
        assert_eq!(
            diagnostics[0].message,
            "imports form a cycle: a.frit -> b.frit -> a.frit"
        );

        let fs = MemoryFileSystem::new().with("main.frit", "import \"./main.frit\"\n");
        let (_, _, diagnostics) = load_from(&fs, "main.frit");
        assert_eq!(codes(&diagnostics), [Code::ImportCycle]);
    }

    #[test]
    fn reports_missing_and_misspelled_files() {
        let fs = MemoryFileSystem::new()
            .with(
                "main.frit",
                "import \"./missing.frit\"\nimport \"./inventory.frit\"\nimport \"./Sub/x.frit\"\nimport \"./link.frit\"\n",
            )
            .with("Inventory.frit", "namespace Inventory\n")
            .with("sub/x.frit", "namespace X\n")
            .with_symlink("link.frit");
        let (_, _, diagnostics) = load_from(&fs, "main.frit");
        assert_eq!(
            codes(&diagnostics),
            [
                Code::ImportNotFound,
                Code::ImportCaseMismatch,
                Code::ImportCaseMismatch,
                Code::ImportIsSymlink
            ]
        );

        let (loaded, _, diagnostics) = load_from(&fs, "absent.frit");
        assert_eq!(codes(&diagnostics), [Code::ImportNotFound]);
        assert!(loaded.files.is_empty());
    }

    #[test]
    fn rejects_bad_encodings() {
        let fs = MemoryFileSystem::new()
            .with(
                "main.frit",
                "import \"./bom.frit\"\nimport \"./bytes.frit\"\n",
            )
            .with("bom.frit", "\u{feff}namespace A\n")
            .with_bytes("bytes.frit", &[0x6e, 0xff, 0xfe]);
        let (_, _, diagnostics) = load_from(&fs, "main.frit");
        assert_eq!(
            codes(&diagnostics),
            [Code::ByteOrderMark, Code::InvalidUtf8]
        );
    }

    #[test]
    fn a_file_with_lexical_errors_is_not_parsed() {
        let fs = MemoryFileSystem::new().with("main.frit", "namespace A\nstruct S { a: u8; }\n");
        let (loaded, _, diagnostics) = load_from(&fs, "main.frit");
        assert_eq!(codes(&diagnostics), [Code::InvalidCharacter]);
        assert!(loaded.files[0].ast.declarations.is_empty());
    }
}
