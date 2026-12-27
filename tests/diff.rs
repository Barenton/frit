//! `frit diff`: what it prints for two versions of a schema.

use std::path::Path;
use std::process::Command as Program;

use frit::cli::{self, Command, Parsed, Streams};
use frit::diff::{self, Build};
use frit::fs::{FileSystem, MemoryFileSystem};

const CONFIG: &str = "entry = \"net/main.frit\"

[output]
shared = \"out/shared\"
server = \"out/server\"
client = \"out/client\"
shared_instance = \"ReplicatedStorage.Shared.network\"
";
const MANIFEST: &str = "net/frit.manifest.json";

struct Outcome {
    code: u8,
    out: String,
    err: String,
}

fn run(fs: &MemoryFileSystem, line: &str) -> Outcome {
    let arguments: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    let Parsed::Run(invocation) = cli::parse_arguments(&arguments) else {
        panic!("`{line}` does not parse");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut streams = Streams {
        out: &mut out,
        err: &mut err,
        color: false,
    };
    let code = match &invocation.command {
        Command::Diff { against } => {
            let manifest = fs.read(against);
            cli::diff(&invocation, fs, "frit.toml", manifest, &mut streams)
        }
        _ => cli::run(&invocation, fs, "frit.toml", &mut streams),
    };
    Outcome {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

/// Builds a project and moves its manifest to `old.json`.
fn built(config: &str, main: &str) -> MemoryFileSystem {
    let fs = MemoryFileSystem::new()
        .with("frit.toml", config)
        .with("net/main.frit", main);
    let outcome = run(&fs, "build");
    assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));
    let manifest = fs.text(MANIFEST).unwrap();
    fs.with("old.json", &manifest)
}

/// What is printed for a project whose files changed from the first ones to the second.
fn between(before: (&str, &str), after: (&str, &str)) -> String {
    let fs = built(before.0, before.1)
        .with("frit.toml", after.0)
        .with("net/main.frit", after.1);
    let files = fs.paths();
    fs.take_writes();
    let outcome = run(&fs, "diff --against old.json");
    assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));
    assert_eq!((fs.paths(), fs.take_writes()), (files, Vec::new()));
    outcome.out
}

fn schemas(before: &str, after: &str) -> String {
    let schema = |body: &str| format!("namespace Shop\n\n{body}\n");
    between((CONFIG, &schema(before)), (CONFIG, &schema(after)))
}

const BEFORE: &str = "namespace Shop

struct Rarity { tier: u8 }
struct Item { id: u32, amount: u16, rarity: Rarity }
enum Kind { Sword, Shield, Potion }
union Hit { Melee { by: Item }, Fall }
type Stock = map<u16, u32>(..64)

event Equip { from: client, data: (item: Item, slot: u8), rate: 5/s }
event Stocked { from: server, data: (stock: Stock, kind: Kind) }
event Moved { from: client, delivery: unreliable, data: (x: f32), rate: 30/min }
event Dropped { from: client, data: (id: u32) }
event Struck { from: server, data: (hit: Hit) }
request Buy { from: client, data: (id: u32), returns: u16, timeout: 2s }
request Sell { from: client, data: (id: u32), returns: (coins: u32, left: u16) }
request List { from: client, returns: Item[0..8] }
";

const AFTER: &str = "namespace Shop

struct Rarity { tier: u16 }
struct Item { id: u32, amount: u32, rarity: Rarity, tag: string(..8)? }
enum Kind { Shield, Sword, Potion, Bow }
union Hit { Melee { by: Item, far: bool }, Fall, Burn { amount: u8 } }
type Stock = map<u16, u32>(..128)

event Equip { from: client, data: (slot: u8, item: Item) }
event Stocked { from: server, data: (stock: Stock, kind: Kind) }
event Moved { from: client, delivery: unreliable, data: (x: f32), rate: 6/5s, batch: true }
event Sorted { from: client, data: (id: u32) }
event Struck { from: server, delivery: unreliable, data: (hit: Hit) }
request Buy { from: client, data: (id: u16), returns: (left: u16), timeout: 1500ms }
request Sell { from: client, data: (id: u32), returns: (left: u16, coins: u32) }
request List { from: client, returns: Item[0..16] }
";

const SETTINGS: &str = "
[limits]
frames_to_client = 512

[budgets]
packets_per_second = 240

[requests]
timeout_ms = 8000

[runtime]
flush = \"manual\"
";

#[test]
fn every_kind_of_change() {
    let config = format!("{CONFIG}{SETTINGS}");
    assert_eq!(
        between((CONFIG, BEFORE), (&config, AFTER)),
        "\
These change the fingerprint:
  added event Shop.Sorted
  removed event Shop.Dropped
  changed request Shop.Buy
    - argument id: u32
    + argument id: u16
    - returns u16
    + returns left: u16
  changed event Shop.Equip, through Shop.Item, Shop.Rarity
    - argument order: item, slot
    + argument order: slot, item
  changed request Shop.List, through Shop.Item, Shop.Rarity
    - returns Shop.Item[0..8]
    + returns Shop.Item[0..16]
  changed request Shop.Sell
    - returned order: coins, left
    + returned order: left, coins
  changed event Shop.Stocked, through Shop.Kind, Shop.Stock
  changed event Shop.Struck, through Shop.Hit, Shop.Item, Shop.Rarity
    - delivery: reliable
    + delivery: unreliable
  changed union Shop.Hit
    - Melee { by: Shop.Item }
    + Melee { by: Shop.Item, far: bool }
    + Burn { amount: u8 }
  changed struct Shop.Item
    - amount: u16
    + amount: u32
    + tag: string(0..8)?
  changed enum Shop.Kind
    + Bow
    - order: Sword, Shield, Potion
    + order: Shield, Sword, Potion
  changed struct Shop.Rarity
    - tier: u8
    + tier: u16
  changed map Shop.Stock
    - size: 0..64
    + size: 0..128
  changed limits
    - frames_to_client: 1024
    + frames_to_client: 512

These do not change the fingerprint:
  changed request Shop.Buy
    - timeout: 2s
    + timeout: 1500ms
  changed event Shop.Equip
    - rate: 5/s
  changed event Shop.Moved
    - rate: 30/min
    + rate: 6/5s
    + batch: true
  changed runtime
    - flush: automatic
    + flush: manual
  changed budgets
    - packets_per_second: 120
    + packets_per_second: 240
  changed requests
    - timeout_ms: 5000
    + timeout_ms: 8000
"
    );
}

#[test]
fn nothing_is_printed_when_nothing_that_counts_changed() {
    assert_eq!(between((CONFIG, BEFORE), (CONFIG, BEFORE)), "");

    // Names of types, aliases, comments, order of declaration and types nothing uses.
    let renamed = BEFORE
        .replace("Rarity", "Grade")
        .replace("Hit", "Blow")
        .replace("Stock =", "Shelf =")
        .replace("stock: Stock", "stock: Shelf")
        .replace("id: u32", "id: Id")
        .replace(
            "namespace Shop\n",
            "// The shop.\nnamespace Shop\n\ntype Id = u32\nstruct Unused { a: u8 }\n",
        );
    assert_eq!(between((CONFIG, BEFORE), (CONFIG, &renamed)), "");
    assert_eq!(
        between(
            (CONFIG, &renamed),
            (CONFIG, &renamed.replace("a: u8", "a: u16"))
        ),
        ""
    );

    // Two types that trade names and places, beside a change that is one.
    let traded = |a: &str, b: &str, more: &str| {
        format!(
            "struct A {{ x: {a} }}\nstruct B {{ x: {b} }}
event E {{ from: server, data: (p: {}, q: {}) }}
event Other {{ from: server{more} }}",
            if a == "u8" { "A" } else { "B" },
            if a == "u8" { "B" } else { "A" },
        )
    };
    assert_eq!(
        schemas(
            &traded("u8", "u16", ""),
            &traded("u16", "u8", ", data: (n: u8)")
        ),
        "\
These change the fingerprint:
  changed event Shop.Other
    + argument n: u8
"
    );

    // One type in place of another with the same fields.
    let twins = "struct A { x: u8 }\nstruct B { x: u8 }\nevent E { from: server, data: (at: A) }";
    assert_eq!(schemas(twins, &twins.replace("at: A", "at: B")), "");
}

#[test]
fn a_declaration_can_move_to_another_file() {
    let split =
        "import \"./types.frit\"\n\nnamespace Shop\n\nevent E { from: server, data: (at: A) }";
    let whole = "namespace Shop\n\nstruct A { x: u8 }\nevent E { from: server, data: (at: A) }";
    let fs = built(CONFIG, whole)
        .with("net/main.frit", split)
        .with("net/types.frit", "namespace Shop\n\nstruct A { x: u8 }");
    let outcome = run(&fs, "diff --against old.json");
    assert_eq!((outcome.code, outcome.out.as_str()), (0, ""));
}

#[test]
fn a_new_name_is_not_listed_beside_a_change() {
    let schema = |name: &str, ty: &str| {
        format!(
            "struct {name} {{ x: u8 }}
struct Outer {{ inner: {name} }}
event E {{ from: server, data: (at: {name}, outer: Outer, n: {ty}) }}"
        )
    };
    assert_eq!(
        schemas(&schema("A", "u8"), &schema("B", "u16")),
        "\
These change the fingerprint:
  changed event Shop.E
    - argument n: u8
    + argument n: u16
"
    );
}

#[test]
fn a_change_inside_a_renamed_type_is_listed() {
    assert_eq!(
        schemas(
            "struct C { a: u8 }\nstruct A { inner: C }\nevent E { from: server, data: (x: A) }",
            "struct C { a: u8, b: u8 }\nstruct B { inner: C }\nevent E { from: server, data: (x: B) }",
        ),
        "\
These change the fingerprint:
  changed event Shop.E, through Shop.C
    - argument x: Shop.A
    + argument x: Shop.B
  changed struct Shop.C
    + b: u8
"
    );
}

#[test]
fn what_a_name_stands_for_can_change_its_kind() {
    let event = "struct A { x: u8 }\nevent E { from: client, data: (at: A) }";
    let request = "enum A { X }\nrequest E { from: client, data: (at: A), returns: () }";
    assert_eq!(
        schemas(event, request),
        "\
These change the fingerprint:
  changed request Shop.E, through Shop.A
    - event
    + request
    + returns ()
  changed enum Shop.A
    - struct
    + enum
    - x: u8
    + X
"
    );
    assert_eq!(
        schemas(request, event),
        "\
These change the fingerprint:
  changed event Shop.E, through Shop.A
    - request
    + event
    - returns ()
  changed struct Shop.A
    - enum
    + struct
    - X
    + x: u8
"
    );
}

#[test]
fn an_argument_is_not_a_property_of_the_same_name() {
    assert_eq!(
        schemas(
            "event E { from: client, data: (from: u8, id: u8) }",
            "event E { from: server, data: (id: u8) }",
        ),
        "\
These change the fingerprint:
  changed event Shop.E
    - from: client
    + from: server
    - argument from: u8
"
    );
}

#[test]
fn a_message_that_comes_back_has_another_id() {
    let fs = built(CONFIG, "namespace Shop\n\nevent E { from: server }\n");
    for main in [
        "namespace Shop\n",
        "namespace Shop\n\nevent E { from: server }\n",
    ] {
        let fs = &fs;
        assert_eq!(fs.write("net/main.frit", main.as_bytes()).ok(), Some(()));
        assert_eq!(run(fs, "build").code, 0);
    }
    assert_eq!(
        run(&fs, "diff --against old.json").out,
        "\
These change the fingerprint:
  changed event Shop.E
    - id: 16
    + id: 17
"
    );
}

#[test]
fn a_timeout_that_changes_with_the_projects_is_not_listed() {
    let config = |timeout: u32| format!("{CONFIG}\n[requests]\ntimeout_ms = {timeout}\n");
    let main = "namespace Shop

request Follows { from: client }
request Declares { from: client, timeout: 5s }
";
    assert_eq!(
        between((&config(5000), main), (&config(8000), main)),
        "\
These do not change the fingerprint:
  changed requests
    - timeout_ms: 5000
    + timeout_ms: 8000
"
    );
    // Declaring one that is the project's changes nothing, and declaring another does.
    let declares = |timeout: &str| format!("request Buy {{ from: client{timeout} }}");
    assert_eq!(schemas(&declares(""), &declares(", timeout: 5s")), "");
    let expected = "\
These do not change the fingerprint:
  changed request Shop.Buy
    - timeout: 5s
    + timeout: 1500ms
";
    for before in ["", ", timeout: 5s"] {
        let after = declares(", timeout: 1500ms");
        assert_eq!(schemas(&declares(before), &after), expected);
    }
}

#[test]
fn a_fingerprint_that_nothing_explains_is_the_compilers() {
    let fs = built(CONFIG, BEFORE);
    let manifest = fs.text("old.json").unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let fingerprint = manifest
        .split("\"fingerprint\": \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap();
    let old = manifest
        .replace(fingerprint, "0123456789abcdef0123456789abcdef")
        .replace(
            &format!("\"compiler\": \"{version}\""),
            "\"compiler\": \"0.1.0\"",
        );
    assert_eq!(
        run(&fs.with("old.json", &old), "diff --against old.json").out,
        format!(
            "\
These change the fingerprint:
  changed fingerprint
    - 0123456789abcdef0123456789abcdef, by frit 0.1.0
    + {fingerprint}, by frit {version}
"
        )
    );
}

#[test]
fn a_float_is_read_as_the_first_release_wrote_it() {
    let schema = |more: &str| {
        format!("namespace Shop\n\nevent E {{ from: server, data: (a: f32(0..), b: f64(..0){more}) }}\n")
    };
    let fs = built(CONFIG, &schema(""));
    let old = fs.text("old.json").unwrap().replace("0.0", "0");
    assert!(old.contains("f32(0..340282350000000000000000000000000000000)"));
    let fs = fs
        .with("old.json", &old)
        .with("net/main.frit", &schema(", c: u8"));
    assert_eq!(
        run(&fs, "diff --against old.json").out,
        "\
These change the fingerprint:
  changed event Shop.E
    + argument c: u8
"
    );
}

#[test]
fn a_manifest_can_come_from_a_shell() {
    let fs = built(CONFIG, BEFORE).with("net/main.frit", &BEFORE.replace("5/s", "9/s"));
    let expected = run(&fs, "diff --against old.json").out;
    assert!(expected.contains("+ rate: 9/s"));

    let manifest = fs.text("old.json").unwrap().replace('\n', "\r\n");
    let utf_16 = "\u{feff}"
        .encode_utf16()
        .chain(manifest.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<u8>>();
    for bytes in [format!("\u{feff}{manifest}").into_bytes(), utf_16] {
        fs.write("shell.json", &bytes).unwrap();
        let outcome = run(&fs, "diff --against shell.json");
        assert_eq!((outcome.code, outcome.out), (0, expected.clone()));
    }
}

#[test]
fn a_file_that_cannot_be_compared_with_is_an_error() {
    let fs = built(CONFIG, BEFORE);
    let manifest = fs.text("old.json").unwrap();
    let fs = fs
        .with("text.json", "not a manifest")
        .with("empty.json", "{}")
        .with(
            "newer.json",
            &manifest.replacen("\"version\": 1", "\"version\": 2", 1),
        )
        .with_bytes("bytes.json", b"\xff\xfe\x00\xd8");
    for path in ["text.json", "empty.json", "newer.json", "bytes.json"] {
        let outcome = run(&fs, &format!("diff --against {path}"));
        assert_eq!((outcome.code, outcome.out.as_str()), (1, ""), "{path}");
        assert!(
            outcome.err.starts_with(&format!(
                "error[E0709]: `{path}` is not a manifest this compiler can read"
            )),
            "{}",
            outcome.err
        );
    }
    let missing = run(&fs, "diff --against gone.json");
    assert_eq!((missing.code, missing.out.as_str()), (1, ""));
    assert!(missing
        .err
        .starts_with("error[E0708]: cannot read `gone.json`: "));
}

#[test]
fn every_problem_is_reported_at_once() {
    let fs = built(CONFIG, BEFORE).with("net/main.frit", "namespace Shop\n\nevent {}\n");
    let outcome = run(&fs, "diff --against gone.json");
    assert_eq!((outcome.code, outcome.out.as_str()), (1, ""));
    assert!(
        outcome.err.contains("--> net/main.frit:3:7"),
        "{}",
        outcome.err
    );
    assert!(outcome.err.contains("cannot read `gone.json`"));
}

/// The text of a manifest with another type at the end of `types` for each definition.
fn with_types(manifest: &str, definitions: impl Iterator<Item = String>) -> String {
    let more: String = definitions.map(|text| format!(",{text}")).collect();
    let end = manifest.find("\n  ],\n  \"messages\"").unwrap();
    format!("{}{more}{}", &manifest[..end], &manifest[end..])
}

#[test]
fn a_manifest_whose_types_do_not_add_up_is_refused() {
    let fs = built(
        CONFIG,
        "namespace Shop

struct Inner { x: u8 }
struct Outer { inner: Inner }
event E { from: server, data: (at: Outer) }
",
    );
    let manifest = fs.text("old.json").unwrap();
    let edits = [
        // A type used inside another, and one that a message uses, are not listed.
        ("\"name\": \"Shop.Inner\"", "\"name\": \"Shop.Gone\""),
        ("\"name\": \"Shop.Outer\"", "\"name\": \"Shop.Gone\""),
        // A type contains itself.
        ("\"type\": \"u8\"", "\"type\": \"Shop.Outer\""),
    ];
    for (from, to) in edits {
        assert!(manifest.contains(from), "{from}");
        fs.write("edited.json", manifest.replace(from, to).as_bytes())
            .unwrap();
        let outcome = run(&fs, "diff --against edited.json");
        assert_eq!((outcome.code, outcome.out.as_str()), (1, ""), "{to}");
        assert!(outcome.err.starts_with("error[E0709]"), "{}", outcome.err);
    }
}

#[test]
fn types_can_be_nested_to_any_depth_in_a_manifest() {
    let fs = built(
        CONFIG,
        "namespace Shop\n\nstruct A { x: u8 }\nevent E { from: server, data: (at: A) }\n",
    );
    let deep = with_types(
        &fs.text("old.json").unwrap(),
        (0..50_000).map(|depth| {
            let ty = match depth {
                0 => "Shop.A".to_owned(),
                _ => format!("Shop.Deep{}", depth - 1),
            };
            format!(
                "{{\"name\":\"Shop.Deep{depth}\",\"kind\":\"struct\",\"source\":\"a.frit\",\
                 \"fields\":[{{\"name\":\"inner\",\"type\":\"{ty}\"}}]}}"
            )
        }),
    );
    let outcome = run(&fs.with("old.json", &deep), "diff --against old.json");
    assert_eq!((outcome.code, outcome.out.as_str()), (0, ""));
}

/// The rule that the path is relative to the working directory is the program's own.
#[test]
fn the_program_finds_the_manifest_from_where_it_runs() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("diff");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("net")).unwrap();
    std::fs::write(root.join("frit.toml"), CONFIG).unwrap();
    std::fs::write(root.join("net/main.frit"), BEFORE).unwrap();
    let frit = |directory: &Path, arguments: &[&str]| {
        let output = Program::new(env!("CARGO_BIN_EXE_frit"))
            .current_dir(directory)
            .args(arguments)
            .output()
            .unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    let (code, manifest, err) = frit(&root, &["inspect"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    std::fs::write(root.join("old.json"), manifest).unwrap();
    std::fs::write(root.join("net/main.frit"), BEFORE.replace("5/s", "9/s")).unwrap();

    let expected = "\
These do not change the fingerprint:
  changed event Shop.Equip
    - rate: 5/s
    + rate: 9/s
";
    let absolute = root.join("old.json");
    let absolute = absolute.to_str().unwrap();
    let below = Path::new("..").join("old.json");
    for (directory, path) in [
        (root.clone(), "old.json"),
        (root.clone(), absolute),
        (root.join("net"), below.to_str().unwrap()),
        (root.join("net"), absolute),
    ] {
        let outcome = frit(&directory, &["diff", "--against", path]);
        assert_eq!(
            outcome,
            (Some(0), expected.to_owned(), String::new()),
            "{path}"
        );
    }
    let config = Path::new("diff").join("frit.toml");
    let against = Path::new("diff").join("old.json");
    let arguments = ["--config", config.to_str().unwrap(), "diff", "--against"];
    let arguments = [&arguments[..], &[against.to_str().unwrap()]].concat();
    let outcome = frit(root.parent().unwrap(), &arguments);
    assert_eq!(outcome, (Some(0), expected.to_owned(), String::new()));
    assert_eq!(
        frit(&root.join("net"), &["diff", "--against", "old.json"]).0,
        Some(1)
    );
}

/// xorshift64*, which is the same everywhere.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) % bound as u64) as usize
    }
}

/// Choices made in advance, so that schemas made from nearly the same ones are nearly the same.
struct Choices(Vec<usize>);

impl Choices {
    fn below(&mut self, bound: usize) -> usize {
        self.0.pop().map_or(0, |choice| choice % bound)
    }

    /// A built-in type, or one of the declared types in a form that a field can have.
    fn ty(&mut self, declared: &[&str]) -> String {
        if declared.is_empty() || self.below(3) == 0 {
            return ["u8", "u16"][self.below(2)].to_owned();
        }
        let name = declared[self.below(declared.len())];
        name.to_owned() + ["", "", "?", "[2]", "[0..3]?"][self.below(5)]
    }

    fn fields(&mut self, declared: &[&str]) -> String {
        let names = [&["x"][..], &["x", "y"], &["y", "x"]][self.below(3)];
        let fields = names
            .iter()
            .map(|name| format!("{name}: {}", self.ty(declared)));
        fields.collect::<Vec<String>>().join(", ")
    }

    /// A schema whose types have the first of these names.
    fn schema(mut self, names: &[&str]) -> String {
        let mut lines = vec!["namespace Shop".to_owned()];
        let count = 2 + self.below(names.len() - 1);
        for (index, name) in names.iter().enumerate().take(count) {
            let declared = &names[..index];
            lines.push(match self.below(6) {
                0 => format!("enum {name} {{ {} }}", ["P, Q", "Q, P", "P"][self.below(3)]),
                1 => format!("union {name} {{ P {{ {} }}, Q }}", self.fields(declared)),
                2 => format!("type {name} = map<u8, u8>(..{})", 4 + self.below(2)),
                _ => format!("struct {name} {{ {} }}", self.fields(declared)),
            });
        }
        let declared = &names[..count];
        for name in ["First", "Second", "Third"] {
            let data = self.fields(declared);
            lines.push(match self.below(6) {
                0 => continue,
                1 => format!(
                    "request {name} {{ from: client, data: ({data}), returns: {} }}",
                    self.ty(declared)
                ),
                2 => format!(
                    "request {name} {{ from: client, data: ({data}), returns: ({}) }}",
                    self.fields(declared)
                ),
                _ => format!("event {name} {{ from: server, data: ({data}) }}"),
            });
        }
        lines.join("\n")
    }
}

/// Two schemas that differ in up to two choices and in which type has which name. Much of
/// what changed is deep inside types, and often it comes to no change at all.
#[test]
fn a_change_is_found_exactly_when_the_fingerprint_changed() {
    let build = |main: &str| {
        let fs = MemoryFileSystem::new()
            .with("frit.toml", CONFIG)
            .with("net/main.frit", main);
        let outcome = run(&fs, "inspect");
        assert_eq!(outcome.code, 0, "{main}\n{}", outcome.err);
        Build::read(outcome.out.as_bytes()).unwrap()
    };
    let mut random = Random(1);
    let mut unchanged = 0;
    const PAIRS: usize = 1_000;
    for _ in 0..PAIRS {
        let choices: Vec<usize> = (0..64).map(|_| random.below(60)).collect();
        let mut others = choices.clone();
        for _ in 0..random.below(3) {
            // The last ones are taken first, and a small schema does not get to the others.
            others[63 - random.below(32)] = random.below(60);
        }
        let names = ["A", "B", "C", "D", "E"];
        let mut shuffled = names;
        for index in 0..random.below(5) {
            shuffled.swap(index, random.below(5));
        }

        let (before, after) = (
            Choices(choices).schema(&names),
            Choices(others).schema(&shuffled),
        );
        let (old, new) = (build(&before), build(&after));
        let is_same = old.fingerprint == new.fingerprint;
        assert_eq!(
            diff::compare(&old, &new).contract.is_empty(),
            is_same,
            "{before}\n\n{after}\n\n{}",
            diff::describe(&old, &new)
        );
        unchanged += usize::from(is_same);
    }
    assert!(
        (PAIRS / 4..PAIRS * 3 / 4).contains(&unchanged),
        "{unchanged} of {PAIRS} pairs have one fingerprint"
    );
}
