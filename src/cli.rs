//! Command lines: what they mean and what each command does.

use std::io::{self, Write};

use crate::build::{self, read_text, Compiled};
use crate::config::{self, Config};
use crate::conflict::Side;
use crate::diagnostics::{self, has_errors, Code, Diagnostic, Style};
use crate::diff;
use crate::fs::{self, FileSystem};
use crate::output::{self, Change};
use crate::source::Sources;
use crate::watch;

pub const EXIT_OK: u8 = 0;
/// The schema, the configuration or the output has a problem.
pub const EXIT_FAILED: u8 = 1;
/// The command line itself is wrong.
pub const EXIT_USAGE: u8 = 2;

pub const USAGE: &str = "\
Frit compiles .frit schema files into Luau networking modules for Roblox.

Usage: frit <command> [options]

Commands:
  init      Create frit.toml and an example schema in the current directory
  build     Generate the modules and update the lockfile
  check     Check the schema and the configuration without writing anything
  verify    Fail if the generated modules or the lockfile are out of date
  inspect   Print the compiled contract as JSON
  diff      Print what changed since another build

Options:
  --config <path>   Use this configuration instead of the nearest frit.toml
  --against <path>  With diff: the manifest of the other build
  --locked          With build: fail instead of changing the lockfile
  --resolve <side>  With build: settle a merge conflict in the lockfile, keeping
                    every ID of `ours` or `theirs`
  --watch           With build: build again whenever the schema changes
  --json            With check and verify: print diagnostics as JSON
  --no-color        Do not color diagnostics
  -h, --help        Print this help
  -V, --version     Print the version

Exit codes: 0 on success, 1 when the schema, configuration or output has a
problem, 2 when the command line is wrong.
";

const EXAMPLE_CONFIG: &str = "\
entry = \"network/main.frit\"

[output]
shared = \"src/shared/network\"
server = \"src/server/network\"
client = \"src/client/network\"
# Where Rojo puts the shared directory in the place.
shared_instance = \"ReplicatedStorage.Shared.network\"
";

const EXAMPLE_SCHEMA_PATH: &str = "network/main.frit";
const EXAMPLE_SCHEMA: &str = "\
// The entry file. Declare messages here, or in files imported from here.
namespace Game

event Ping {
    from: client,
    data: (sentAt: f64),
    rate: 2/s,
}

event Pong {
    from: server,
    data: (sentAt: f64),
}
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Init,
    Build {
        locked: bool,
        /// The side of a lockfile in conflict whose IDs are kept.
        resolve: Option<Side>,
    },
    /// `build --watch`.
    Watch,
    Check,
    Verify,
    Inspect,
    Diff {
        /// The value of `--against`, as given.
        against: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub command: Command,
    /// The value of `--config`, as given.
    pub config: Option<String>,
    pub json: bool,
    pub no_color: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parsed {
    Run(Invocation),
    Help,
    Version,
    Invalid(String),
}

pub fn parse_arguments(arguments: &[String]) -> Parsed {
    let mut command = None;
    let mut config = None;
    let mut against = None;
    let mut locked = false;
    let mut resolve = None;
    let mut watch = false;
    let mut json = false;
    let mut no_color = false;

    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        match argument.as_str() {
            "-h" | "--help" => return Parsed::Help,
            "-V" | "--version" => return Parsed::Version,
            "--locked" => locked = true,
            "--watch" => watch = true,
            "--json" => json = true,
            "--no-color" => no_color = true,
            "--resolve" => match remaining.next().and_then(|side| Side::from_name(side)) {
                Some(side) => resolve = Some(side),
                None => return Parsed::Invalid("`--resolve` needs `ours` or `theirs`".to_owned()),
            },
            "--config" => match remaining.next() {
                Some(path) => config = Some(path.clone()),
                None => return Parsed::Invalid("`--config` needs a path".to_owned()),
            },
            "--against" => match remaining.next() {
                Some(path) => against = Some(path.clone()),
                None => return Parsed::Invalid("`--against` needs a path".to_owned()),
            },
            option if option.starts_with('-') => {
                return Parsed::Invalid(format!("`{option}` is not an option"))
            }
            name if command.is_none() => command = Some(name),
            extra => return Parsed::Invalid(format!("unexpected argument `{extra}`")),
        }
    }

    if against.is_some() && command != Some("diff") {
        return Parsed::Invalid("`--against` only applies to `diff`".to_owned());
    }
    let command = match command {
        Some("init") => Command::Init,
        Some("build") if watch && locked => {
            return Parsed::Invalid("`--watch` and `--locked` cannot be used together".to_owned())
        }
        Some("build") if resolve.is_some() && (watch || locked) => {
            return Parsed::Invalid(
                "`--resolve` cannot be used with `--watch` or `--locked`".to_owned(),
            )
        }
        Some("build") if watch => Command::Watch,
        Some("build") => Command::Build { locked, resolve },
        Some("check") => Command::Check,
        Some("verify") => Command::Verify,
        Some("inspect") => Command::Inspect,
        Some("diff") => match against {
            Some(against) => Command::Diff { against },
            None => {
                return Parsed::Invalid(
                    "`diff` needs `--against` and the manifest of another build".to_owned(),
                )
            }
        },
        Some(other) => return Parsed::Invalid(format!("`{other}` is not a command")),
        None => return Parsed::Invalid("no command given".to_owned()),
    };
    if locked && !matches!(command, Command::Build { .. }) {
        return Parsed::Invalid("`--locked` only applies to `build`".to_owned());
    }
    if resolve.is_some() && !matches!(command, Command::Build { .. }) {
        return Parsed::Invalid("`--resolve` only applies to `build`".to_owned());
    }
    if watch && command != Command::Watch {
        return Parsed::Invalid("`--watch` only applies to `build`".to_owned());
    }
    if json && !matches!(command, Command::Check | Command::Verify | Command::Inspect) {
        return Parsed::Invalid(
            "`--json` only applies to `check`, `verify` and `inspect`".to_owned(),
        );
    }
    if config.is_some() && command == Command::Init {
        return Parsed::Invalid(
            "`init` always writes `frit.toml` in the current directory".to_owned(),
        );
    }
    Parsed::Run(Invocation {
        command,
        config,
        json,
        no_color,
    })
}

/// Where a command's output goes.
pub struct Streams<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub color: bool,
}

/// Creates a configuration and an example schema. Existing files are left as they are.
pub fn init(fs: &dyn FileSystem, streams: &mut Streams) -> u8 {
    let exists = matches!(fs.kind(config::FILE_NAME), Ok(Some(_)));
    let problem = if exists {
        Some(format!("`{}` already exists here", config::FILE_NAME))
    } else {
        fs::obstacle(fs, config::FILE_NAME).or_else(|| fs::obstacle(fs, EXAMPLE_SCHEMA_PATH))
    };
    if let Some(problem) = problem {
        let _ = writeln!(streams.err, "error: {problem}");
        return EXIT_FAILED;
    }
    let mut files = vec![(config::FILE_NAME, EXAMPLE_CONFIG)];
    if matches!(fs.kind(EXAMPLE_SCHEMA_PATH), Ok(None)) {
        files.push((EXAMPLE_SCHEMA_PATH, EXAMPLE_SCHEMA));
    }
    for (path, contents) in files {
        if let Err(error) = fs.write(path, contents.as_bytes()) {
            let _ = writeln!(streams.err, "error: cannot write `{path}`: {error}");
            return EXIT_FAILED;
        }
        let _ = writeln!(streams.err, "created {path}");
    }
    EXIT_OK
}

/// Prints diagnostics in the form the command line asked for.
fn report(
    invocation: &Invocation,
    diagnostics: &[Diagnostic],
    sources: &Sources,
    streams: &mut Streams,
) {
    if invocation.json && invocation.command != Command::Inspect {
        let _ = streams
            .out
            .write_all(diagnostics::render_json(diagnostics, sources).as_bytes());
    } else {
        let style = Style {
            color: streams.color,
        };
        let _ = streams
            .err
            .write_all(diagnostics::render_text(diagnostics, sources, &style).as_bytes());
    }
}

/// Reports that there is no configuration to run a command with. `directory` is where the
/// search for one started.
pub fn no_config(invocation: &Invocation, directory: &str, streams: &mut Streams) -> u8 {
    let diagnostic = Diagnostic::new(
        Code::ConfigNotFound,
        format!(
            "no `{}` in `{directory}` or any directory above it",
            config::FILE_NAME
        ),
    )
    .with_help("run `frit init` to create a project");
    report(invocation, &[diagnostic], &Sources::default(), streams);
    EXIT_FAILED
}

/// Runs a command other than `init` and `diff` in a project. `config_path` is the
/// configuration file, relative to the project root that `fs` is anchored at.
pub fn run(
    invocation: &Invocation,
    fs: &dyn FileSystem,
    config_path: &str,
    streams: &mut Streams,
) -> u8 {
    let mut sources = Sources::default();
    let mut diagnostics = Vec::new();
    let done = execute(
        invocation,
        fs,
        config_path,
        &mut sources,
        &mut diagnostics,
        streams,
    );
    finish(invocation, done, diagnostics, &sources, streams)
}

/// Prints what changed since another build. `manifest` is what reading the file that
/// `--against` names came to: its path is not relative to the project root.
pub fn diff(
    invocation: &Invocation,
    fs: &dyn FileSystem,
    config_path: &str,
    manifest: io::Result<Vec<u8>>,
    streams: &mut Streams,
) -> u8 {
    let Command::Diff { against } = &invocation.command else {
        unreachable!("another command has nothing to compare with");
    };
    let mut sources = Sources::default();
    let mut diagnostics = Vec::new();
    let before = match manifest {
        Ok(bytes) => diff::Build::read(&bytes).ok_or_else(|| {
            Diagnostic::in_path(
                Code::ManifestUnreadable,
                against,
                format!("`{against}` is not a manifest this compiler can read"),
            )
            .with_help("give the file `frit build` writes, or what `frit inspect` prints")
        }),
        Err(error) => Err(Diagnostic::in_path(
            Code::Io,
            against,
            format!("cannot read `{against}`: {error}"),
        )),
    };
    let compiled = compile(invocation, fs, config_path, &mut sources, &mut diagnostics);
    let done = match (before, compiled) {
        (Ok(before), Some((_, compiled))) => {
            let after = diff::Build::read(compiled.manifest.as_bytes())
                .expect("the compiler reads the manifests it writes");
            let _ = streams
                .out
                .write_all(diff::describe(&before, &after).as_bytes());
            true
        }
        (before, _) => {
            diagnostics.extend(before.err());
            false
        }
    };
    finish(invocation, done, diagnostics, &sources, streams)
}

/// Prints the diagnostics and says how the command ended.
fn finish(
    invocation: &Invocation,
    done: bool,
    mut diagnostics: Vec<Diagnostic>,
    sources: &Sources,
    streams: &mut Streams,
) -> u8 {
    diagnostics::sort(&mut diagnostics, sources);
    report(invocation, &diagnostics, sources, streams);

    if done && !has_errors(&diagnostics) {
        EXIT_OK
    } else {
        EXIT_FAILED
    }
}

/// Builds, then builds again each time a file the build read has changed, until `wait`
/// returns false. `wait` is called between looks at the files. A change is acted on once
/// two looks in a row see the same contents, so a save that takes several writes, or
/// several files saved together, cause one build. A build that fails leaves the output of
/// the last one that succeeded, as any failed build does.
pub fn watch(
    invocation: &Invocation,
    fs: &dyn FileSystem,
    config_path: &str,
    streams: &mut Streams,
    wait: &mut dyn FnMut() -> bool,
) -> u8 {
    let build = Invocation {
        command: Command::Build {
            locked: false,
            resolve: None,
        },
        ..invocation.clone()
    };
    loop {
        let before = watch::snapshot(fs, &watch::inputs(fs, config_path));
        let code = run(&build, fs, config_path, streams);
        let inputs = watch::inputs(fs, config_path);
        let outcome = if code == EXIT_OK {
            "built"
        } else {
            "not built"
        };
        let _ = writeln!(streams.err, "{outcome}, watching {} files", inputs.len());

        let mut seen = watch::snapshot(fs, &inputs);
        // A file saved while the build ran was read before the save or after it, and only
        // another build settles which.
        let mut changed = watch::saved_during(&before, &seen, fs, config_path);
        loop {
            if !wait() {
                return code;
            }
            let now = watch::snapshot(fs, &inputs);
            let settled = now == seen;
            seen = now;
            if changed && settled {
                break;
            }
            changed = changed || !settled;
        }
    }
}

/// The configuration and what the schema compiles to, which every command starts from.
fn compile(
    invocation: &Invocation,
    fs: &dyn FileSystem,
    config_path: &str,
    sources: &mut Sources,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(Config, Compiled)> {
    let Some(text) = read_text(fs, config_path, diagnostics)? else {
        diagnostics.push(
            Diagnostic::in_path(
                Code::ConfigNotFound,
                config_path,
                format!("`{config_path}` does not exist"),
            )
            .with_help("run `frit init` to create a project"),
        );
        return None;
    };
    let config = match config::parse(&text, config_path) {
        Ok(config) => config,
        Err(problems) => {
            diagnostics.extend(problems);
            return None;
        }
    };

    let keep = match invocation.command {
        Command::Build { resolve, .. } => resolve,
        _ => None,
    };
    let compiled = build::compile(fs, &config, config_path, keep, sources, diagnostics)?;
    if let Some(problem) = output::missing_lockfile(fs, &config, &compiled) {
        diagnostics.push(problem);
        return None;
    }
    Some((config, compiled))
}

/// Returns whether the command ran to its end. Problems are left in `diagnostics`.
fn execute(
    invocation: &Invocation,
    fs: &dyn FileSystem,
    config_path: &str,
    sources: &mut Sources,
    diagnostics: &mut Vec<Diagnostic>,
    streams: &mut Streams,
) -> bool {
    let Some((config, compiled)) = compile(invocation, fs, config_path, sources, diagnostics)
    else {
        return false;
    };
    match invocation.command {
        Command::Init => unreachable!("`init` runs without a project"),
        Command::Watch => unreachable!("`build --watch` runs builds"),
        Command::Diff { .. } => unreachable!("`diff` is given a manifest"),
        Command::Check => true,
        Command::Inspect => {
            let _ = streams.out.write_all(compiled.manifest.as_bytes());
            true
        }
        Command::Build { locked, .. } => {
            let Some(changes) = output::plan(fs, &config, &compiled, diagnostics) else {
                return false;
            };
            let lockfile_changes = changes.iter().any(
                |change| matches!(change, Change::Write { path, .. } if *path == config.lockfile),
            );
            if locked && lockfile_changes {
                diagnostics.push(
                    Diagnostic::in_path(
                        Code::LockfileOutdated,
                        &config.lockfile,
                        "the lockfile would change, and `--locked` does not allow that",
                    )
                    .with_help("run `frit build` without `--locked` and commit the lockfile"),
                );
                return false;
            }
            match output::apply(fs, &changes) {
                Ok(()) => true,
                Err(problem) => {
                    diagnostics.push(problem);
                    false
                }
            }
        }
        Command::Verify => {
            let Some(changes) = output::plan(fs, &config, &compiled, diagnostics) else {
                return false;
            };
            output::report_stale(fs, &config, &compiled, &changes, diagnostics);
            changes.is_empty()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Parsed {
        let arguments: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        parse_arguments(&arguments)
    }

    #[test]
    fn commands_and_options() {
        assert_eq!(
            parse("build --locked --no-color"),
            Parsed::Run(Invocation {
                command: Command::Build {
                    locked: true,
                    resolve: None,
                },
                config: None,
                json: false,
                no_color: true,
            })
        );
        assert_eq!(
            parse("--config net/frit.toml check --json"),
            Parsed::Run(Invocation {
                command: Command::Check,
                config: Some("net/frit.toml".to_owned()),
                json: true,
                no_color: false,
            })
        );
        assert!(matches!(
            parse("build --watch"),
            Parsed::Run(Invocation {
                command: Command::Watch,
                ..
            })
        ));
        assert!(matches!(
            parse("diff --against old.json"),
            Parsed::Run(Invocation {
                command: Command::Diff { against },
                ..
            }) if against == "old.json"
        ));
        assert_eq!(parse("--help"), Parsed::Help);
        assert_eq!(parse("build -h"), Parsed::Help);
        assert_eq!(parse("-V"), Parsed::Version);
    }

    #[test]
    fn invalid_lines() {
        for line in [
            "",
            "compile",
            "build extra",
            "check --locked",
            "build --json",
            "build --config",
            "build --fast",
            "check --watch",
            "build --resolve",
            "build --resolve mine",
            "build --resolve ours --locked",
            "build --watch --resolve theirs",
            "check --resolve ours",
            "build --watch --locked",
            "init --config a.toml",
            "diff",
            "diff --against",
            "diff --against old.json --json",
            "check --against old.json",
        ] {
            assert!(matches!(parse(line), Parsed::Invalid(_)), "{line}");
        }
    }
}
