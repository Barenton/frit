//! Compares what a build produced with what is on disk, and writes the difference.
//!
//! Frit only ever overwrites or deletes a file it wrote itself. A file counts as its own
//! when it is in an output directory and the manifest on disk lists it, or it starts as
//! every generated module does.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use crate::build::{read_text, Compiled};
use crate::codegen::{OutputFile, HEADER};
use crate::config::{self, Config};
use crate::conflict;
use crate::diagnostics::{Code, Diagnostic};
use crate::fs::{self, EntryKind, FileSystem};
use crate::manifest;
use crate::rojo;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Write { path: String, contents: String },
    Remove { path: String },
    RemoveDirectory { path: String },
}

impl Change {
    pub fn path(&self) -> &str {
        match self {
            Change::Write { path, .. }
            | Change::Remove { path }
            | Change::RemoveDirectory { path } => path,
        }
    }
}

/// Refuses to give out IDs when the lockfile is gone and output from an earlier build is
/// still there. Every command that computes IDs asks this, not only the one that writes.
pub fn missing_lockfile(
    fs: &dyn FileSystem,
    config: &Config,
    compiled: &Compiled,
) -> Option<Diagnostic> {
    if compiled.lockfile_on_disk.is_some() {
        return None;
    }
    // The module can be one that this schema no longer generates. A file without the header
    // is somebody else's, and is reported as a collision if a module has to go there.
    let existing = if matches!(fs.kind(&config.manifest), Ok(Some(_))) {
        config.manifest.clone()
    } else {
        match Existing::read(fs, config) {
            Ok(existing) => existing.generated.into_iter().next()?,
            Err(problem) => return Some(problem),
        }
    };
    Some(
        Diagnostic::in_path(
            Code::LockfileMissing,
            &config.lockfile,
            format!("there is no lockfile, but `{existing}` exists from an earlier build"),
        )
        .with_help(
            "restore the lockfile from source control. The IDs that output was built with cannot be recovered by guessing",
        ),
    )
}

/// The steps that bring the disk in line with a build, in the order to take them. The
/// manifest comes last, so that an interrupted build leaves a manifest that does not match
/// and `frit verify` notices.
pub fn plan(
    fs: &dyn FileSystem,
    config: &Config,
    compiled: &Compiled,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Vec<Change>> {
    let before = diagnostics.len();
    for (key, path) in [
        ("lockfile", &config.lockfile),
        ("manifest", &config.manifest),
    ] {
        if path == config::FILE_NAME || compiled.sources.contains(path) {
            diagnostics.push(Diagnostic::in_path(
                Code::OutputCollision,
                path,
                format!("`{key}` is `{path}`, which is a file Frit reads"),
            ));
        } else if let Some(problem) = fs::obstacle(fs, path) {
            diagnostics.push(Diagnostic::in_path(Code::OutputPath, path, problem));
        }
    }
    if diagnostics.len() > before {
        return None;
    }
    let manifest_on_disk = read_text(fs, &config.manifest, diagnostics)?;
    // A merge of two branches that both built leaves the manifest in conflict. It is
    // still Frit's, and what either side listed is still Frit's to replace or delete.
    let manifests: Vec<String> = match &manifest_on_disk {
        Some(text) => match conflict::sides(text) {
            Some((ours, theirs)) => vec![ours, theirs],
            None => vec![text.clone()],
        },
        None => Vec::new(),
    };
    if manifests.iter().any(|text| !manifest::is_manifest(text)) {
        diagnostics.push(
            Diagnostic::in_path(
                Code::OutputCollision,
                &config.manifest,
                format!("`{}` exists and is not a manifest", config.manifest),
            )
            .with_help("move the file, or set `manifest` to another path"),
        );
        return None;
    }
    let existing = match Existing::read(fs, config) {
        Ok(existing) => existing,
        Err(problem) => {
            diagnostics.push(problem);
            return None;
        }
    };
    // The manifest is build output and is lost with a cleaned checkout, so a module that
    // starts as Frit's do is Frit's without one.
    let mut managed = existing.generated.clone();
    managed.extend(
        manifests
            .iter()
            .flat_map(|text| managed_files(config, text)),
    );

    // The lockfile goes first: a build interrupted after it can be run again, where one
    // that left modules and no lockfile could not tell which IDs they were built with.
    let mut changes = Vec::new();
    if compiled.lockfile_on_disk.as_deref() != Some(compiled.lockfile.as_str()) {
        changes.push(Change::Write {
            path: config.lockfile.clone(),
            contents: compiled.lockfile.clone(),
        });
    }
    let mut writes = Vec::new();
    for file in &compiled.files {
        if let Some(problem) = fs::obstacle(fs, &file.path) {
            diagnostics.push(Diagnostic::in_path(Code::OutputPath, &file.path, problem));
            continue;
        }
        let spelling = existing.spelling(&file.path);
        match read_text(fs, &file.path, diagnostics) {
            Some(Some(text)) if text == file.contents && spelling == file.path => {}
            Some(Some(_)) if !managed.contains(spelling) => {
                diagnostics.push(
                    Diagnostic::in_path(
                        Code::OutputCollision,
                        &file.path,
                        format!("`{}` exists and was not generated by Frit", file.path),
                    )
                    .with_help("move the file, or point the output somewhere else"),
                );
            }
            Some(_) => writes.push(Change::Write {
                path: file.path.clone(),
                contents: file.contents.clone(),
            }),
            None => {}
        }
    }

    // What is left over goes before the modules are written. Where the disk ignores letter
    // case, a module whose name changed only in that would otherwise be deleted again.
    let mut removed = BTreeSet::new();
    for path in &managed {
        if compiled.files.iter().any(|file| file.path == *path) {
            continue;
        }
        // A directory that became a link since the manifest was written leads to files
        // that are not Frit's.
        if let Some(problem) = fs::obstacle(fs, path) {
            diagnostics.push(Diagnostic::in_path(Code::OutputPath, path, problem));
        } else if existing.entries.contains(path) {
            changes.push(Change::Remove { path: path.clone() });
            removed.insert(path.as_str());
        }
    }
    let emptied = existing.emptied(&compiled.files, &removed);
    for (path, module) in existing.clashes(config, &compiled.files, &removed, &emptied) {
        diagnostics.push(
            Diagnostic::in_path(
                Code::OutputCollision,
                path,
                format!("`{path}` would have the same name in the place as `{module}`, and was not generated by Frit"),
            )
            .with_help("move it, or point the output somewhere else"),
        );
    }
    for (path, directory) in existing.misspelled(fs, config, &compiled.files, &emptied) {
        diagnostics.push(
            Diagnostic::in_path(
                Code::OutputCollision,
                path,
                format!("`{path}` differs from `{directory}` only by letter case, and this disk would put the generated modules in it"),
            )
            .with_help(format!("rename it to `{directory}`, or move what is in it")),
        );
    }
    changes.extend(
        emptied
            .into_iter()
            .map(|path| Change::RemoveDirectory { path }),
    );
    changes.extend(writes);

    if manifest_on_disk.as_deref() != Some(compiled.manifest.as_str()) {
        changes.push(Change::Write {
            path: config.manifest.clone(),
            contents: compiled.manifest.clone(),
        });
    }

    (diagnostics.len() == before).then_some(changes)
}

/// The files the manifest on disk lists, limited to those inside the current output
/// directories. A manifest is only trusted that far: it is a file anyone can edit.
fn managed_files(config: &Config, manifest_on_disk: &str) -> Vec<String> {
    manifest::outputs(manifest_on_disk)
        .unwrap_or_default()
        .into_iter()
        .filter(|path| {
            let plain = path
                .split('/')
                .all(|segment| !matches!(segment, "" | "." | ".."))
                && !path.contains('\\');
            let inside = config
                .output_roots()
                .iter()
                .any(|root| is_below(path, root));
            plain && inside
        })
        .collect()
}

/// What is below the output directories. Links are not followed.
#[derive(Default)]
struct Existing {
    /// Every directory, without the output directories themselves.
    directories: BTreeSet<String>,
    /// Everything else.
    entries: BTreeSet<String>,
    /// The modules among the entries that start as Frit's do.
    generated: BTreeSet<String>,
    /// The links among the entries, which can lead to a directory.
    links: BTreeSet<String>,
}

impl Existing {
    fn read(fs: &dyn FileSystem, config: &Config) -> Result<Existing, Diagnostic> {
        let mut existing = Existing::default();
        for root in config.output_roots() {
            let failed = |error: io::Error| {
                Diagnostic::in_path(Code::Io, root, format!("cannot read `{root}`: {error}"))
            };
            // A root below a file is a problem with the path, which `fs::obstacle` words.
            if matches!(fs.kind(root), Ok(Some(EntryKind::Directory))) {
                existing.walk(fs, root).map_err(failed)?;
            }
        }
        Ok(existing)
    }

    fn walk(&mut self, fs: &dyn FileSystem, directory: &str) -> io::Result<()> {
        for name in fs.list(directory)? {
            let path = fs::join(directory, &name);
            match fs.kind(&path)? {
                Some(EntryKind::Directory) => {
                    self.walk(fs, &path)?;
                    self.directories.insert(path);
                }
                Some(EntryKind::File) => {
                    if path.ends_with(".luau") && is_generated(&fs.read(&path)?) {
                        self.generated.insert(path.clone());
                    }
                    self.entries.insert(path);
                }
                Some(EntryKind::Symlink) => {
                    self.links.insert(path.clone());
                    self.entries.insert(path);
                }
                None => {
                    self.entries.insert(path);
                }
            }
        }
        Ok(())
    }

    /// How a path is written on disk. It differs only where the disk ignores letter case,
    /// and is the path itself when nothing is there.
    fn spelling<'a>(&'a self, path: &'a str) -> &'a str {
        if self.entries.contains(path) {
            return path;
        }
        self.entries
            .iter()
            .find(|entry| entry.eq_ignore_ascii_case(path))
            .map_or(path, String::as_str)
    }

    /// The directories a build leaves with nothing in them, deepest first: the ones its
    /// removals empty, and ones already empty that share a module's name. Rojo makes a
    /// Folder of an empty directory, and a module beside it could then not be found by its
    /// name.
    fn emptied(&self, files: &[OutputFile], removed: &BTreeSet<&str>) -> Vec<String> {
        let modules: BTreeSet<&str> = files
            .iter()
            .filter_map(|file| file.path.strip_suffix(".luau"))
            .collect();
        let shares_a_name = |directory: &str| {
            let mut current = directory;
            while !current.is_empty() {
                if modules.contains(current) {
                    return true;
                }
                current = fs::parent(current);
            }
            false
        };
        self.directories
            .iter()
            .rev()
            .filter(|directory| {
                let holds = |path: &str| is_below(path, directory);
                let kept = files.iter().any(|file| holds(&file.path))
                    || self
                        .entries
                        .iter()
                        .any(|path| holds(path) && !removed.contains(path.as_str()));
                !kept && (removed.iter().any(|path| holds(path)) || shares_a_name(directory))
            })
            .cloned()
            .collect()
    }

    /// What somebody else put where it would get the same name in the place as one of this
    /// build's modules, or as a directory of them, with what it clashes with.
    fn clashes<'a>(
        &'a self,
        config: &Config,
        files: &'a [OutputFile],
        removed: &BTreeSet<&str>,
        emptied: &[String],
    ) -> BTreeMap<&'a str, &'a str> {
        let instance = |path: &'a str| match &config.test {
            // The modules of a test build are found by path, where only another module or a
            // directory could be taken for one.
            Some(root) if is_below(path, root) => path
                .strip_suffix(".luau")
                .or_else(|| path.strip_suffix(".lua")),
            _ => rojo::instance(path),
        };
        let mut taken: BTreeMap<&str, &str> = directories_of(config, files)
            .into_iter()
            .map(|directory| (directory, directory))
            .collect();
        for file in files {
            if let Some(instance) = instance(&file.path) {
                taken.insert(instance, &file.path);
            }
        }

        let written: BTreeSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
        let others = self
            .entries
            .iter()
            .map(String::as_str)
            .filter(|path| !written.contains(path) && !removed.contains(path))
            .map(|path| (path, instance(path)));
        let holds_modules =
            |directory: &str| files.iter().any(|file| is_below(&file.path, directory));
        let directories = self
            .directories
            .iter()
            .filter(|directory| !emptied.contains(directory))
            .chain(&self.links)
            .map(String::as_str)
            .filter(|directory| !holds_modules(directory))
            .map(|directory| (directory, Some(directory)));
        others
            .chain(directories)
            .filter_map(|(path, instance)| Some((path, *taken.get(instance?)?)))
            .collect()
    }

    /// The directories that the disk would put this build's modules in, under a name that
    /// is not theirs, each with the one it stands for. That is so where the disk ignores
    /// letter case and something keeps the directory there.
    fn misspelled<'a>(
        &'a self,
        fs: &dyn FileSystem,
        config: &Config,
        files: &'a [OutputFile],
        emptied: &[String],
    ) -> BTreeMap<&'a str, &'a str> {
        let mut misspelled: BTreeMap<&str, &str> = BTreeMap::new();
        // A directory comes before the ones in it, which are misspelled with it.
        for directory in directories_of(config, files) {
            if self.directories.contains(directory)
                || misspelled.values().any(|outer| is_below(directory, outer))
            {
                continue;
            }
            let other = self
                .directories
                .iter()
                .find(|other| other.eq_ignore_ascii_case(directory) && !emptied.contains(other));
            // On a disk that heeds letter case the two are different directories.
            if let (Some(other), Ok(Some(_))) = (other, fs.kind(directory)) {
                misspelled.insert(other, directory);
            }
        }
        misspelled
    }
}

/// The directories a build's modules are in, without the output directories themselves.
fn directories_of<'a>(config: &Config, files: &'a [OutputFile]) -> BTreeSet<&'a str> {
    let roots = config.output_roots();
    files
        .iter()
        .flat_map(|file| {
            std::iter::successors(Some(fs::parent(&file.path)), |directory| {
                Some(fs::parent(directory))
            })
            .take_while(|directory| !roots.contains(directory))
        })
        .collect()
}

fn is_below(path: &str, directory: &str) -> bool {
    path.strip_prefix(directory)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether a module starts as every one Frit writes does, with the line endings of any
/// checkout.
fn is_generated(contents: &[u8]) -> bool {
    let mut lines = contents.split(|byte| *byte == b'\n');
    HEADER.lines().all(|expected| {
        lines
            .next()
            .is_some_and(|line| line.strip_suffix(b"\r").unwrap_or(line) == expected.as_bytes())
    })
}

pub fn apply(fs: &dyn FileSystem, changes: &[Change]) -> Result<(), Diagnostic> {
    for change in changes {
        let result = match change {
            Change::Write { path, contents } => fs.write(path, contents.as_bytes()),
            Change::Remove { path } => fs.remove(path),
            Change::RemoveDirectory { path } => fs.remove_directory(path),
        };
        result.map_err(|error| {
            Diagnostic::in_path(
                Code::Io,
                change.path(),
                format!("cannot update `{}`: {error}", change.path()),
            )
            .with_help("the output may be incomplete. Fix the cause and run `frit build` again")
        })?;
    }
    Ok(())
}

/// Reports each change a build would make as a difference between the disk and the schema.
pub fn report_stale(
    fs: &dyn FileSystem,
    config: &Config,
    compiled: &Compiled,
    changes: &[Change],
    diagnostics: &mut Vec<Diagnostic>,
) {
    for change in changes {
        let path = change.path();
        let diagnostic = if path == config.lockfile {
            Diagnostic::in_path(
                Code::LockfileOutdated,
                path,
                match compiled.lockfile_on_disk {
                    Some(_) => "the lockfile does not match the schema",
                    None => "the lockfile is missing",
                },
            )
        } else if path == config.manifest {
            let written_by = read_text(fs, path, &mut Vec::new())
                .flatten()
                .as_deref()
                .and_then(manifest::compiler);
            let message = match written_by {
                Some(version) if version != env!("CARGO_PKG_VERSION") => format!(
                    "the manifest was written by frit {version}, and this is frit {}",
                    env!("CARGO_PKG_VERSION")
                ),
                Some(_) => "the manifest does not match the schema".to_owned(),
                None => "the manifest is missing or unreadable".to_owned(),
            };
            Diagnostic::in_path(Code::OutputStale, path, message)
        } else {
            let message = match change {
                Change::Remove { .. } => format!("`{path}` is left over from an earlier build"),
                Change::RemoveDirectory { .. } => {
                    format!("`{path}` is a directory left over from an earlier build")
                }
                Change::Write { .. } => match fs.kind(path) {
                    Ok(Some(_)) => format!("`{path}` differs from what the schema generates"),
                    _ => format!("`{path}` is missing"),
                },
            };
            Diagnostic::in_path(Code::OutputStale, path, message)
        };
        diagnostics.push(diagnostic.with_help("run `frit build` and commit the result"));
    }
}
