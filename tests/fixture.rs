//! The fixture projects under `tests/fixtures`. `game` is an ordinary schema. `edge` uses
//! every type, names that collide with the generator's own, and names long enough to need
//! every line-breaking rule. Both have their generated output committed. `scale` has a
//! namespace of a thousand events, which is generated in parts, and more types than a Luau
//! scope can hold as locals. `domains` has a thousand events of mixed shapes in twenty
//! namespaces. The output of those two is not committed.
//!
//! To update the output after a deliberate change, run `frit build` in each directory.
//! StyLua, Selene and Luau's type checker should accept the result unchanged.

use std::path::{Path, PathBuf};
use std::process::Command;

use frit::cli::{self, Parsed, Streams};
use frit::fs::DiskFileSystem;

const FIXTURES: [&str; 2] = ["game", "edge"];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn the_committed_output_is_current() {
    for name in FIXTURES {
        let Parsed::Run(invocation) = cli::parse_arguments(&["verify".to_owned()]) else {
            panic!("`verify` does not parse");
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut streams = Streams {
            out: &mut out,
            err: &mut err,
            color: false,
        };
        let code = cli::run(
            &invocation,
            &DiskFileSystem::new(fixture(name)),
            "frit.toml",
            &mut streams,
        );
        assert_eq!(String::from_utf8(err).unwrap(), "", "{name}");
        assert_eq!(code, 0, "{name}");
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn read_tree(root: &Path, directory: &Path, files: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            read_tree(root, &path, files);
        } else {
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            files.push((relative, std::fs::read(&path).unwrap()));
        }
    }
    files.sort();
}

/// A copy of a fixture's sources in a fresh directory, without any output.
fn fresh_copy(name: &str, run: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("frit-{}-{name}-{run}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    copy_tree(&fixture(name), &directory);
    // The output may not be there: only `game` and `edge` have theirs committed.
    let _ = std::fs::remove_dir_all(directory.join("src"));
    let _ = std::fs::remove_file(directory.join("network/frit.manifest.json"));
    directory
}

/// Builds the project in a fresh process and returns every file in its directory.
fn build_in(directory: &Path) -> Vec<(String, Vec<u8>)> {
    let output = Command::new(env!("CARGO_BIN_EXE_frit"))
        .arg("build")
        .current_dir(directory.join("network"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    assert!(output.status.success());

    let mut files = Vec::new();
    read_tree(directory, directory, &mut files);
    files
}

/// Builds a fixture in a fresh process and a fresh directory, from the sources alone.
fn build_from_scratch(name: &str, run: &str) -> Vec<(String, Vec<u8>)> {
    let directory = fresh_copy(name, run);
    let files = build_in(&directory);
    std::fs::remove_dir_all(&directory).unwrap();
    files
}

/// Compares two trees file by file, so that a difference names the file.
fn assert_same_files(left: &[(String, Vec<u8>)], right: &[(String, Vec<u8>)]) {
    let paths = |files: &[(String, Vec<u8>)]| -> Vec<String> {
        files.iter().map(|(path, _)| path.clone()).collect()
    };
    assert_eq!(paths(left), paths(right));
    for ((path, one), (_, other)) in left.iter().zip(right) {
        assert!(one == other, "{path} differs");
    }
}

/// On a real disk, because what a rename by letter case does depends on it. The disks of
/// Windows and macOS find a file whatever the case of its name.
#[test]
fn a_namespace_is_renamed_by_letter_case_on_disk() {
    let directory = std::env::temp_dir().join(format!("frit-{}-rename", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(directory.join("network")).unwrap();
    std::fs::copy(
        fixture("game").join("frit.toml"),
        directory.join("frit.toml"),
    )
    .unwrap();
    // CI has to have tried both kinds of disk.
    if std::env::var_os("CI").is_some() {
        assert_eq!(
            directory.join("FRIT.TOML").exists(),
            cfg!(any(windows, target_os = "macos")),
            "whether the disk ignores letter case"
        );
    }

    let one =
        "struct Item { id: u32 }\nevent Open { from: client, data: (item: Item) }\n".to_owned();
    // Enough events for the namespace to be a directory of parts.
    let parts: String = (0..65)
        .map(|index| format!("event E{index} {{ from: client }}\n"))
        .collect();
    for body in [one, parts] {
        // The names the namespace's modules and directories have, which hold its name alone.
        let mut counts = Vec::new();
        for name in ["Ui", "UI", "Ui"] {
            let schema = format!("namespace {name}\n{body}");
            std::fs::write(directory.join("network/main.frit"), schema).unwrap();
            let files = build_in(&directory);
            assert_same_files(&files, &build_in(&directory));
            let named: Vec<&str> = files
                .iter()
                .flat_map(|(path, _)| path.split('/'))
                .map(|segment| segment.strip_suffix(".luau").unwrap_or(segment))
                .filter(|segment| segment.eq_ignore_ascii_case("ui"))
                .collect();
            assert!(named.iter().all(|segment| *segment == name), "{named:?}");
            counts.push(named.len());

            let verified = Command::new(env!("CARGO_BIN_EXE_frit"))
                .arg("verify")
                .current_dir(&directory)
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&verified.stderr), "");
            assert!(verified.status.success());
        }
        assert!(counts[0] > 0);
        assert!(counts.iter().all(|count| *count == counts[0]), "{counts:?}");
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn separate_processes_in_separate_directories_agree() {
    for name in FIXTURES {
        let first = build_from_scratch(name, "a");
        let second = build_from_scratch(name, "b");
        assert_same_files(&first, &second);

        let mut committed = Vec::new();
        read_tree(&fixture(name), &fixture(name), &mut committed);
        assert_same_files(&first, &committed);
    }
}

#[test]
fn the_scale_fixture_builds_the_same_twice_and_in_parts() {
    let first = build_from_scratch("scale", "a");
    let second = build_from_scratch("scale", "b");
    assert_same_files(&first, &second);

    // 1,005 messages with IDs from 16 fill 16 blocks of 64.
    let has = |path: &str| first.iter().any(|(other, _)| other == path);
    for directory in [
        "src/shared/network/Messages/Scale",
        "src/server/network/Scale",
        "src/client/network/Scale",
    ] {
        let parts = first
            .iter()
            .filter(|(path, _)| path.starts_with(&format!("{directory}/Part")))
            .count();
        assert_eq!(parts, 16, "{directory}");
        assert!(has(&format!("{directory}/Part0.luau")));
        assert!(has(&format!("{directory}/Part15.luau")));
        assert!(!has(&format!("{directory}.luau")));
    }
    assert!(has("src/server/network/Scale/init.luau"));
    assert!(has("src/client/network/Scale/init.luau"));
    assert!(!has("src/shared/network/Messages/Scale/init.luau"));

    // 1,007 messages are past the 512 that one part of the index holds.
    for directory in [
        "src/shared/network/Protocol",
        "src/server/network/Routes",
        "src/client/network/Routes",
    ] {
        assert!(has(&format!("{directory}/init.luau")), "{directory}");
        assert!(has(&format!("{directory}/Part0.luau")), "{directory}");
        assert!(!has(&format!("{directory}.luau")), "{directory}");
    }
    assert!(has("src/shared/network/Protocol/Part1.luau"));
    // No block past the first holds a message for the client.
    assert!(has("src/server/network/Routes/Part1.luau"));
    assert!(!has("src/client/network/Routes/Part1.luau"));

    // The parts of a namespace do not show: its module has the types of its requests too.
    let text = |path: &str| {
        let (_, contents) = first.iter().find(|(other, _)| other == path).unwrap();
        String::from_utf8(contents.clone()).unwrap()
    };
    let server = text("src/server/network/Scale/init.luau");
    assert!(server.contains("export type FetchValue = {"));
    assert!(server.contains("export type FetchHandler = ("));
    let client = text("src/client/network/Scale/init.luau");
    assert!(client.contains("export type FetchValue = {"));
    assert!(client.contains("export type FetchResult = "));

    // Studio refuses a script of 200,000 characters or more.
    for (path, contents) in &first {
        assert!(
            !path.ends_with(".luau") || contents.len() < 200_000,
            "{path}"
        );
    }
}

#[test]
fn a_hundred_builds_agree() {
    let first = build_from_scratch("game", "hundred-0");
    for run in 1..100 {
        let next = build_from_scratch("game", &format!("hundred-{run}"));
        assert_same_files(&first, &next);
    }
}

#[test]
fn the_domains_fixture_builds_the_same_twice() {
    let first = build_from_scratch("domains", "a");
    let second = build_from_scratch("domains", "b");
    assert_same_files(&first, &second);

    // Twenty namespaces of 50 events each. None is large enough to be split, and the
    // thousand messages together are past what one part of the index holds.
    let modules = |directory: &str| {
        first
            .iter()
            .filter(|(path, _)| {
                path.strip_prefix(directory)
                    .is_some_and(|rest| !rest.contains('/'))
            })
            .count()
    };
    assert_eq!(modules("src/shared/network/Messages/"), 20);
    // With `Common`, which declares a type and no event.
    assert_eq!(modules("src/shared/network/Types/"), 21);
    // The namespaces, the root module, the transport and its link to the engine.
    assert_eq!(modules("src/server/network/"), 23);
    let has = |path: &str| first.iter().any(|(other, _)| other == path);
    assert!(has("src/shared/network/Protocol/Part1.luau"));
    for (path, contents) in &first {
        assert!(
            !path.ends_with(".luau") || contents.len() < 200_000,
            "{path}"
        );
    }
}

#[test]
fn a_new_message_rewrites_only_its_namespace_and_the_index() {
    let directory = fresh_copy("domains", "locality");
    let before = build_in(&directory);

    let schema = directory.join("network/trade.frit");
    let mut text = std::fs::read_to_string(&schema).unwrap();
    text.push_str("event Extra { from: client, data: (id: u32) }\n");
    std::fs::write(&schema, text).unwrap();
    let after = build_in(&directory);
    std::fs::remove_dir_all(&directory).unwrap();

    let changed: Vec<&str> = after
        .iter()
        .filter(|file| !before.contains(file))
        .map(|(path, _)| path.as_str())
        .collect();
    // The new message takes the next ID, which is in the second part of the index. The
    // root of the protocol module holds the fingerprint. The client receives nothing
    // new, so its routes stay as they were, and so do Trade's types and codecs.
    assert_eq!(
        changed,
        [
            "network/frit.lock",
            "network/frit.manifest.json",
            "network/trade.frit",
            "src/client/network/Trade.luau",
            "src/server/network/Routes/Part1.luau",
            "src/server/network/Trade.luau",
            "src/shared/network/Messages/Trade.luau",
            "src/shared/network/Protocol/Part1.luau",
            "src/shared/network/Protocol/init.luau",
        ]
    );
    assert_eq!(before.len(), after.len());
}

#[test]
fn the_command_line_reports_usage_errors() {
    let run = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_frit"))
            .args(arguments)
            .current_dir(fixture("game"))
            .output()
            .unwrap()
    };
    let version = run(&["--version"]);
    assert_eq!(
        String::from_utf8_lossy(&version.stdout),
        format!("frit {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(run(&["compile"]).status.code(), Some(2));
    assert_eq!(run(&["check"]).status.code(), Some(0));
    assert!(String::from_utf8_lossy(&run(&["--help"]).stdout).contains("Usage: frit <command>"));
}

#[test]
fn the_diagnostic_reference_lists_every_code() {
    let reference =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/diagnostics.md"))
            .unwrap();
    for code in frit::diagnostics::Code::ALL {
        let row = format!("| `{}` | {} |", code.as_str(), code.summary());
        assert!(
            reference.contains(&row),
            "docs/diagnostics.md is missing: {row}"
        );
    }
    let rows = reference
        .lines()
        .filter(|line| line.starts_with("| `"))
        .count();
    assert_eq!(rows, frit::diagnostics::Code::ALL.len());
}
