use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use frit::cli::{self, Command, Parsed, Streams};
use frit::config;
use frit::fs::DiskFileSystem;

/// How often `build --watch` looks at the files.
const WATCH_INTERVAL: Duration = Duration::from_millis(200);

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let invocation = match cli::parse_arguments(&arguments) {
        Parsed::Run(invocation) => invocation,
        Parsed::Help => {
            print!("{}", cli::USAGE);
            return ExitCode::from(cli::EXIT_OK);
        }
        Parsed::Version => {
            println!("frit {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::from(cli::EXIT_OK);
        }
        Parsed::Invalid(problem) => {
            eprintln!("error: {problem}\n\nRun `frit --help` for the commands and options.");
            return ExitCode::from(cli::EXIT_USAGE);
        }
    };

    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr().lock();
    let color = !invocation.no_color
        && std::env::var_os("NO_COLOR").is_none()
        && std::io::stderr().is_terminal();
    let mut streams = Streams {
        out: &mut out,
        err: &mut err,
        color,
    };

    let working_directory = match std::env::current_dir() {
        Ok(directory) => directory,
        Err(error) => {
            eprintln!("error: cannot read the working directory: {error}");
            return ExitCode::from(cli::EXIT_FAILED);
        }
    };
    if invocation.command == Command::Init {
        let fs = DiskFileSystem::new(working_directory);
        return ExitCode::from(cli::init(&fs, &mut streams));
    }

    let located = match &invocation.config {
        Some(path) => split_config_path(&working_directory.join(path)),
        None => find_config(&working_directory),
    };
    let Some((root, config_name)) = located else {
        let directory = working_directory.display().to_string();
        return ExitCode::from(cli::no_config(&invocation, &directory, &mut streams));
    };

    let fs = DiskFileSystem::new(root);
    if let Command::Diff { against } = &invocation.command {
        let manifest = std::fs::read(working_directory.join(against));
        let code = cli::diff(&invocation, &fs, &config_name, manifest, &mut streams);
        return ExitCode::from(code);
    }
    if invocation.command == Command::Watch {
        let mut wait = || {
            std::thread::sleep(WATCH_INTERVAL);
            true
        };
        let code = cli::watch(&invocation, &fs, &config_name, &mut streams, &mut wait);
        return ExitCode::from(code);
    }
    ExitCode::from(cli::run(&invocation, &fs, &config_name, &mut streams))
}

/// The project root and the configuration's name within it. Paths in a configuration are
/// relative to the directory that holds it, not to the working directory.
fn split_config_path(path: &Path) -> Option<(PathBuf, String)> {
    let root = path.parent()?.to_path_buf();
    let name = path.file_name()?.to_str()?.to_owned();
    Some((root, name))
}

fn find_config(start: &Path) -> Option<(PathBuf, String)> {
    start
        .ancestors()
        .find(|directory| directory.join(config::FILE_NAME).is_file())
        .map(|directory| (directory.to_path_buf(), config::FILE_NAME.to_owned()))
}
