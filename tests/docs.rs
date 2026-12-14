//! The examples a new user copies from the README, the guide, the recipes and the page on
//! moving from Zap.

use frit::cli::{self, Parsed, Streams};
use frit::fs::MemoryFileSystem;

const README: &str = include_str!("../README.md");
const GUIDE: &str = include_str!("../docs/guide.md");
const RECIPES: &str = include_str!("../docs/recipes.md");
const FROM_ZAP: &str = include_str!("../docs/migrating-from-zap.md");

const CONFIG: &str = "entry = \"main.frit\"

[output]
shared = \"out/shared\"
server = \"out/server\"
client = \"out/client\"
shared_instance = \"ReplicatedStorage.Shared.network\"
";

/// The fenced blocks of a Markdown document that carry `language`, without their fences.
fn blocks(document: &str, language: &str) -> Vec<String> {
    let opening = format!("```{language}");
    let mut found = Vec::new();
    let mut current: Option<String> = None;
    for line in document.lines() {
        match &mut current {
            Some(block) if line == "```" => {
                found.push(std::mem::take(block));
                current = None;
            }
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
            None if line == opening => current = Some(String::new()),
            None => {}
        }
    }
    assert!(current.is_none(), "a {language} block is not closed");
    found
}

/// Runs one command and returns its exit code and what it wrote to the error stream.
fn run(fs: &MemoryFileSystem, command: &str) -> (u8, String) {
    let Parsed::Run(invocation) = cli::parse_arguments(&[command.to_owned()]) else {
        panic!("`{command}` does not parse");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut streams = Streams {
        out: &mut out,
        err: &mut err,
        color: false,
    };
    let code = if invocation.command == cli::Command::Init {
        cli::init(fs, &mut streams)
    } else {
        cli::run(&invocation, fs, "frit.toml", &mut streams)
    };
    (code, String::from_utf8(err).unwrap())
}

#[test]
fn the_guide_shows_the_files_that_init_writes() {
    let fs = MemoryFileSystem::new();
    assert_eq!(run(&fs, "init").0, 0);

    let configs = blocks(GUIDE, "toml");
    assert_eq!(configs[0], fs.text("frit.toml").unwrap());
    let schemas = blocks(GUIDE, "text");
    assert_eq!(schemas[0], fs.text("network/main.frit").unwrap());
}

#[test]
fn the_schema_examples_build() {
    let examples: Vec<String> = [README, GUIDE, RECIPES, FROM_ZAP]
        .into_iter()
        .flat_map(|document| blocks(document, "text"))
        .collect();
    assert_eq!(
        examples.len(),
        10,
        "one in the README, four in the guide, three in the recipes and two for Zap"
    );

    for example in examples {
        // A fragment shows one declaration. A file starts with its namespace.
        let schema = if example.contains("namespace ") {
            example
        } else {
            format!("namespace Example\n\n{example}")
        };
        let fs = MemoryFileSystem::new()
            .with("frit.toml", CONFIG)
            .with("main.frit", &schema);
        assert_eq!(run(&fs, "build"), (0, String::new()), "{schema}");
    }
}
