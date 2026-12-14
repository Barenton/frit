//! Compares what a build produced with what is on disk, and writes the difference.
//!
//! Frit only ever overwrites or deletes a file it wrote itself. A file counts as its own
//! when the manifest on disk lists it.

use std::collections::BTreeSet;

use crate::build::{read_text, Compiled};
use crate::codegen::{self, HEADER};
use crate::config::{self, Config};
use crate::conflict;
use crate::diagnostics::{Code, Diagnostic};
use crate::fs::{self, EntryKind, FileSystem};
use crate::manifest;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Write { path: String, contents: String },
    Remove { path: String },
}

impl Change {
    pub fn path(&self) -> &str {
        match self {
            Change::Write { path, .. } | Change::Remove { path } => path,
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
    let has_manifest = matches!(fs.kind(&config.manifest), Ok(Some(_)));
    let existing = earlier_output(fs, config, compiled, has_manifest)?;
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
        } else if let Some(problem) = unsafe_component(fs, path) {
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
    let managed: BTreeSet<String> = manifests
        .iter()
        .flat_map(|text| managed_files(config, Some(text)))
        .collect();

    // The lockfile goes first: a build interrupted after it can be run again, where one
    // that left modules and no lockfile could not tell which IDs they were built with.
    let mut changes = Vec::new();
    if compiled.lockfile_on_disk.as_deref() != Some(compiled.lockfile.as_str()) {
        changes.push(Change::Write {
            path: config.lockfile.clone(),
            contents: compiled.lockfile.clone(),
        });
    }
    for file in &compiled.files {
        if let Some(problem) = unsafe_component(fs, &file.path) {
            diagnostics.push(Diagnostic::in_path(Code::OutputPath, &file.path, problem));
            continue;
        }
        match read_text(fs, &file.path, diagnostics) {
            Some(Some(existing)) if existing == file.contents => {}
            // A module that starts as Frit's do is Frit's, with or without a manifest that
            // says so. The manifest is build output and is lost with a cleaned checkout.
            Some(Some(existing))
                if !managed.contains(&file.path) && !existing.starts_with(HEADER) =>
            {
                diagnostics.push(
                    Diagnostic::in_path(
                        Code::OutputCollision,
                        &file.path,
                        format!("`{}` exists and was not generated by Frit", file.path),
                    )
                    .with_help("move the file, or point the output somewhere else"),
                );
            }
            Some(_) => changes.push(Change::Write {
                path: file.path.clone(),
                contents: file.contents.clone(),
            }),
            None => {}
        }
    }

    for path in &managed {
        if compiled.files.iter().any(|file| file.path == *path) {
            continue;
        }
        // A directory that became a link since the manifest was written leads to files
        // that are not Frit's.
        if let Some(problem) = unsafe_component(fs, path) {
            diagnostics.push(Diagnostic::in_path(Code::OutputPath, path, problem));
        } else if matches!(fs.kind(path), Ok(Some(EntryKind::File))) {
            changes.push(Change::Remove { path: path.clone() });
        }
    }

    if manifest_on_disk.as_deref() != Some(compiled.manifest.as_str()) {
        changes.push(Change::Write {
            path: config.manifest.clone(),
            contents: compiled.manifest.clone(),
        });
    }

    (diagnostics.len() == before).then_some(changes)
}

/// A file left by an earlier build: the manifest, or a module at a path this build writes
/// that carries the generated header. A file without the header is somebody else's, and is
/// reported as a collision instead.
fn earlier_output<'c>(
    fs: &dyn FileSystem,
    config: &'c Config,
    compiled: &'c Compiled,
    has_manifest: bool,
) -> Option<&'c str> {
    if has_manifest {
        return Some(&config.manifest);
    }
    compiled
        .files
        .iter()
        .map(|file| file.path.as_str())
        .find(|path| {
            fs.read(path)
                .is_ok_and(|bytes| bytes.starts_with(codegen::HEADER.as_bytes()))
        })
}

/// The files the manifest on disk lists, limited to those inside the current output
/// directories. A manifest is only trusted that far: it is a file anyone can edit.
fn managed_files(config: &Config, manifest_on_disk: Option<&str>) -> Vec<String> {
    let listed = manifest_on_disk
        .and_then(manifest::outputs)
        .unwrap_or_default();
    listed
        .into_iter()
        .filter(|path| {
            let plain = path
                .split('/')
                .all(|segment| !matches!(segment, "" | "." | ".."))
                && !path.contains('\\');
            let inside = config.output_roots().iter().any(|root| {
                path.strip_prefix(root)
                    .is_some_and(|rest| rest.starts_with('/'))
            });
            plain && inside
        })
        .collect()
}

/// Why a path cannot be written, if one of the directories on the way is a symbolic link or
/// a file.
fn unsafe_component(fs: &dyn FileSystem, path: &str) -> Option<String> {
    let mut current = String::new();
    let segments: Vec<&str> = path.split('/').collect();
    for (index, segment) in segments.iter().enumerate() {
        current = fs::join(&current, segment);
        let last = index + 1 == segments.len();
        match fs.kind(&current) {
            Ok(Some(EntryKind::Symlink)) => {
                return Some(format!(
                    "`{current}` is a symbolic link, and Frit does not write through them"
                ))
            }
            Ok(Some(EntryKind::File)) if !last => {
                return Some(format!("`{current}` is a file, not a directory"))
            }
            Ok(Some(EntryKind::Directory)) if last => {
                return Some(format!("`{current}` is a directory"))
            }
            Ok(_) => {}
            Err(error) => return Some(format!("cannot inspect `{current}`: {error}")),
        }
    }
    None
}

pub fn apply(fs: &dyn FileSystem, changes: &[Change]) -> Result<(), Diagnostic> {
    for change in changes {
        let result = match change {
            Change::Write { path, contents } => fs.write(path, contents.as_bytes()),
            Change::Remove { path } => fs.remove(path),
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
