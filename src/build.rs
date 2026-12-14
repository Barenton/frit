//! The pipeline from a configuration to everything a build would write.

use std::collections::BTreeSet;

use crate::codegen::{self, OutputFile};
use crate::config::Config;
use crate::conflict::{self, Side};
use crate::diagnostics::{has_errors, Code, Diagnostic};
use crate::fingerprint;
use crate::fs::FileSystem;
use crate::layout::{self, Layout, Limits};
use crate::loader;
use crate::lockfile::{self, Lockfile};
use crate::manifest::{self, Contract};
use crate::model::Schema;
use crate::resolve;
use crate::source::Sources;

/// What a schema compiles to. Nothing has been written.
pub struct Compiled {
    pub schema: Schema,
    pub limits: Limits,
    /// Parallel to the schema's messages.
    pub ids: Vec<u32>,
    pub fingerprint: String,
    /// The generated modules, in byte order of path.
    pub files: Vec<OutputFile>,
    pub lockfile: String,
    pub manifest: String,
    /// The lockfile as it is on disk, if there is one.
    pub lockfile_on_disk: Option<String>,
    /// The schema files that were read.
    pub sources: Vec<String>,
}

/// Studio refuses to assign this many characters or more to a script's `Source`, which is
/// how a sync plugin delivers a module.
pub const STUDIO_SOURCE_LIMIT: usize = 200_000;

/// A warning for each generated module Studio would not take. The parts that modules are
/// split into keep them far below the limit, so this is reached only by one namespace with
/// very many or very large types, or by events with very long argument lists.
fn oversized(files: &[OutputFile]) -> Vec<Diagnostic> {
    files
        .iter()
        .filter_map(|file| {
            let length = file.contents.chars().count();
            (length >= STUDIO_SOURCE_LIMIT).then(|| {
                Diagnostic::in_path(
                    Code::ModuleTooLarge,
                    &file.path,
                    format!(
                        "`{}` is {length} characters, and Studio does not take a script of \
                         {STUDIO_SOURCE_LIMIT} or more",
                        file.path
                    ),
                )
                .with_help("move some of this namespace's types or events to another namespace")
            })
        })
        .collect()
}

/// Runs every stage. Returns `None` when a stage reported an error, in which case the
/// diagnostics say why.
pub fn compile(
    fs: &dyn FileSystem,
    config: &Config,
    config_path: &str,
    keep: Option<Side>,
    sources: &mut Sources,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Compiled> {
    let loaded = loader::load(fs, &config.entry, sources, diagnostics);
    if has_errors(diagnostics) {
        return None;
    }
    let schema = resolve::resolve(&loaded, sources, diagnostics)?;

    let layout = Layout::new(&schema);
    let limits = layout::check(&schema, &layout, &config.limits, config_path, diagnostics)?;

    // Git on Windows checks text out with CRLF unless told not to. A lockfile that differs
    // from the canonical one only in that is the canonical one.
    let lockfile_on_disk =
        read_text(fs, &config.lockfile, diagnostics)?.map(|text| text.replace("\r\n", "\n"));
    let previous = previous_lockfile(
        lockfile_on_disk.as_deref(),
        &config.lockfile,
        keep,
        diagnostics,
    )?;

    let names: BTreeSet<String> = schema
        .messages
        .iter()
        .map(|message| message.qualified_name())
        .collect();
    let lockfile = match previous.allocate(&names) {
        Ok(lockfile) => lockfile,
        Err(problem) => {
            diagnostics.push(problem);
            return None;
        }
    };
    let by_name = lockfile.ids();
    let ids: Vec<u32> = schema
        .messages
        .iter()
        .map(|message| by_name[message.qualified_name().as_str()])
        .collect();

    let description = fingerprint::describe(&schema, &ids, &limits);
    let digest = fingerprint::digest(&description);
    let fingerprint = fingerprint::hex(&digest);
    let files = codegen::generate(&codegen::Input {
        schema: &schema,
        layout: &layout,
        ids: &ids,
        limits: &limits,
        fingerprint: &digest,
        config,
    });
    diagnostics.extend(oversized(&files));

    let source_paths: Vec<String> = loaded
        .files
        .iter()
        .map(|file| sources.get(file.id).path.clone())
        .collect();
    let manifest = manifest::render(&Contract {
        schema: &schema,
        layout: &layout,
        ids: &ids,
        limits: &limits,
        fingerprint: &fingerprint,
        config,
        sources: &source_paths,
        origins: sources,
        outputs: &files,
    });

    Some(Compiled {
        lockfile: lockfile.render(),
        schema,
        limits,
        ids,
        fingerprint,
        files,
        manifest,
        lockfile_on_disk,
        sources: source_paths,
    })
}

/// The lockfile the build starts from. One that a merge left in conflict is settled only
/// when `keep` names the side whose IDs are in use: which side that is cannot be read from
/// the file.
fn previous_lockfile(
    text: Option<&str>,
    path: &str,
    keep: Option<Side>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Lockfile> {
    let mut parse = |text: &str| match lockfile::parse(text, path) {
        Ok(lockfile) => Some(lockfile),
        Err(problems) => {
            diagnostics.extend(problems);
            None
        }
    };
    match (text.and_then(conflict::sides), keep) {
        (Some((ours, theirs)), Some(side)) => {
            let ours = parse(&ours);
            let theirs = parse(&theirs);
            let (ours, theirs) = (ours?, theirs?);
            Some(match side {
                Side::Ours => ours.reconcile(&theirs),
                Side::Theirs => theirs.reconcile(&ours),
            })
        }
        (Some(_), None) => {
            diagnostics.push(
                Diagnostic::in_path(
                    Code::LockfileConflict,
                    path,
                    "the lockfile has a merge conflict",
                )
                .with_help(
                    "run `frit build --resolve ours` or `frit build --resolve theirs`, naming \
                     the side whose IDs are already in use",
                ),
            );
            None
        }
        (None, Some(_)) => {
            diagnostics.push(Diagnostic::in_path(
                Code::LockfileConflict,
                path,
                "`--resolve` names a side of a merge conflict, and the lockfile has none",
            ));
            None
        }
        (None, None) => {
            let Some(text) = text else {
                return Some(Lockfile::default());
            };
            let lockfile = parse(text)?;
            if lockfile.render() != text {
                diagnostics.push(
                    Diagnostic::in_path(
                        Code::NoncanonicalLockfile,
                        path,
                        "the lockfile is valid but not in the form `frit build` writes",
                    )
                    .with_help("run `frit build` to rewrite it"),
                );
            }
            Some(lockfile)
        }
    }
}

/// The text of a file, `Some(None)` if it does not exist, or `None` after reporting why it
/// could not be read.
pub fn read_text(
    fs: &dyn FileSystem,
    path: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Option<String>> {
    match fs.kind(path) {
        Ok(None) => return Some(None),
        Ok(Some(_)) => {}
        Err(error) => {
            diagnostics.push(Diagnostic::in_path(
                Code::Io,
                path,
                format!("cannot read `{path}`: {error}"),
            ));
            return None;
        }
    }
    let text = fs
        .read(path)
        .map_err(|error| error.to_string())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it is not valid UTF-8".to_owned()));
    match text {
        Ok(text) => Some(Some(text)),
        Err(problem) => {
            diagnostics.push(Diagnostic::in_path(
                Code::Io,
                path,
                format!("cannot read `{path}`: {problem}"),
            ));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_at_the_studio_limit_is_warned_about() {
        let file = |name: &str, length: usize| OutputFile {
            path: name.to_owned(),
            contents: "-".repeat(length),
        };
        let files = [
            file("out/Under.luau", STUDIO_SOURCE_LIMIT - 1),
            file("out/At.luau", STUDIO_SOURCE_LIMIT),
        ];
        let warnings = oversized(&files);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, Code::ModuleTooLarge);
        assert_eq!(warnings[0].path.as_deref(), Some("out/At.luau"));
    }
}
