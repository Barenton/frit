//! The commands, run against a project held in memory.

use std::io;

use frit::cli::{self, Parsed, Streams};
use frit::fs::{EntryKind, FileSystem, MemoryFileSystem};

const CONFIG: &str = "entry = \"net/main.frit\"

[output]
shared = \"out/shared\"
server = \"out/server\"
client = \"out/client\"
shared_instance = \"ReplicatedStorage.Shared.network\"
";

const MAIN: &str = "namespace Game

struct Item { id: u32, amount: u16 }

event Equip { from: client, data: (item: Item) }
event Updated { from: server, data: (items: Item[0..8]) }
";

const TYPES: &str = "out/shared/Types/Game.luau";
const LOCKFILE: &str = "net/frit.lock";
const MANIFEST: &str = "net/frit.manifest.json";

struct Outcome {
    code: u8,
    out: String,
    err: String,
}

fn run(fs: &dyn FileSystem, line: &str) -> Outcome {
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
    let code = if invocation.command == cli::Command::Init {
        cli::init(fs, &mut streams)
    } else {
        cli::run(&invocation, fs, "frit.toml", &mut streams)
    };
    Outcome {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn project(main: &str) -> MemoryFileSystem {
    MemoryFileSystem::new()
        .with("frit.toml", CONFIG)
        .with("net/main.frit", main)
}

fn built(main: &str) -> MemoryFileSystem {
    let fs = project(main);
    let outcome = run(&fs, "build");
    assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));
    fs.take_writes();
    fs
}

#[test]
fn a_test_build_is_written_beside_the_game_modules() {
    let config = CONFIG.replace("[output]\n", "[output]\ntest = \"out/test\"\n");
    let fs = MemoryFileSystem::new()
        .with("frit.toml", &config)
        .with("net/main.frit", MAIN);
    let outcome = run(&fs, "build");
    assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));

    let test: Vec<String> = fs
        .paths()
        .into_iter()
        .filter(|path| path.starts_with("out/test/"))
        .collect();
    assert_eq!(
        test,
        [
            "out/test/Memory.luau",
            "out/test/client-modules/Game.luau",
            "out/test/client-modules/Link.luau",
            "out/test/client-modules/Routes.luau",
            "out/test/client-modules/Transport.luau",
            "out/test/client.luau",
            "out/test/server-modules/Game.luau",
            "out/test/server-modules/Link.luau",
            "out/test/server-modules/Routes.luau",
            "out/test/server-modules/Transport.luau",
            "out/test/server.luau",
            "out/test/shared/Codecs/Game.luau",
            "out/test/shared/Messages/Game.luau",
            "out/test/shared/Protocol.luau",
            "out/test/shared/Runtime/Batch.luau",
            "out/test/shared/Runtime/Bucket.luau",
            "out/test/shared/Runtime/Counters.luau",
            "out/test/shared/Runtime/Dispatch.luau",
            "out/test/shared/Runtime/Outbox.luau",
            "out/test/shared/Runtime/Pace.luau",
            "out/test/shared/Runtime/Report.luau",
            "out/test/shared/Runtime/Wire.luau",
            "out/test/shared/Types/Game.luau",
        ]
    );
    // Nothing in it reaches for the engine, and all but the links is the game's module.
    for path in &test {
        let text = fs.text(path).unwrap();
        assert!(!text.contains("game:GetService"), "{path}");
        assert!(!text.contains("require(script"), "{path}");
    }
    let game = fs.text("out/shared/Runtime/Wire.luau").unwrap();
    assert_eq!(fs.text("out/test/shared/Runtime/Wire.luau").unwrap(), game);
    assert!(fs
        .text("out/test/server-modules/Transport.luau")
        .unwrap()
        .contains("local Link = require(\"./Link\")"));
}

fn snapshot(fs: &MemoryFileSystem) -> Vec<(String, String)> {
    fs.paths()
        .into_iter()
        .map(|path| {
            let text = fs.text(&path).unwrap();
            (path, text)
        })
        .collect()
}

#[test]
fn build_writes_the_lockfile_then_the_modules_then_the_manifest() {
    let fs = project(MAIN);
    let outcome = run(&fs, "build");
    assert_eq!(
        (outcome.code, outcome.out.as_str(), outcome.err.as_str()),
        (0, "", "")
    );
    let writes = fs.take_writes();
    assert_eq!(
        writes,
        [
            LOCKFILE,
            "out/client/Game.luau",
            "out/client/Link.luau",
            "out/client/Routes.luau",
            "out/client/Transport.luau",
            "out/client/init.luau",
            "out/server/Game.luau",
            "out/server/Link.luau",
            "out/server/Routes.luau",
            "out/server/Transport.luau",
            "out/server/init.luau",
            "out/shared/Codecs/Game.luau",
            "out/shared/Messages/Game.luau",
            "out/shared/Protocol.luau",
            "out/shared/Runtime/Batch.luau",
            "out/shared/Runtime/Bucket.luau",
            "out/shared/Runtime/Counters.luau",
            "out/shared/Runtime/Dispatch.luau",
            "out/shared/Runtime/Outbox.luau",
            "out/shared/Runtime/Pace.luau",
            "out/shared/Runtime/Report.luau",
            "out/shared/Runtime/Wire.luau",
            TYPES,
            MANIFEST,
        ]
    );
    for path in &writes[1..writes.len() - 1] {
        let text = fs.text(path).unwrap();
        assert!(
            text.starts_with("--!strict\n-- Generated by frit. Do not edit.\n"),
            "{path}"
        );
        assert!(text.ends_with('\n') && !text.contains('\r'), "{path}");
    }

    assert_eq!(
        fs.text(TYPES).unwrap(),
        "--!strict\n-- Generated by frit. Do not edit.\n\nexport type Item = {\n\tid: number,\n\tamount: number,\n}\n\nreturn table.freeze({})\n"
    );
    assert_eq!(
        fs.text(LOCKFILE).unwrap(),
        "# Written by frit. Commit this file.\nversion = 1\nnext = 18\n\n[messages]\n16 = \"Game.Equip\"\n17 = \"Game.Updated\"\n\n[retired]\n"
    );
    let manifest = fs.text(MANIFEST).unwrap();
    assert!(manifest.contains("\"outputs\": [\n    \"out/client/Game.luau\",\n"));
    assert!(manifest.contains("    \"out/shared/Types/Game.luau\"\n  ]"));
    assert!(manifest.ends_with("}\n"));
}

#[test]
fn a_namespace_cannot_shadow_what_the_root_modules_define() {
    let fs = built(MAIN);
    let roots = [
        fs.text("out/server/init.luau").unwrap(),
        fs.text("out/client/init.luau").unwrap(),
    ]
    .concat();
    let members: Vec<&str> = roots
        .lines()
        .filter_map(|line| Some(line.strip_prefix('\t')?.split_once(" = transport.")?.0))
        .collect();
    assert!(members.contains(&"StartAsync") && members.contains(&"PlayerCounters"));

    for name in members {
        let schema = format!("namespace {name}\nevent E {{ from: client }}\n");
        let checked = run(&project(&schema), "check");
        assert_eq!(checked.code, 1, "{name}");
        assert!(checked.err.contains("[E0309]"), "{name}: {}", checked.err);
    }
}

#[test]
fn an_unchanged_build_writes_nothing() {
    let fs = built(MAIN);
    let before = snapshot(&fs);
    assert_eq!(run(&fs, "build").code, 0);
    assert_eq!(fs.take_writes(), Vec::<String>::new());
    assert_eq!(snapshot(&fs), before);
    assert_eq!(run(&fs, "build --locked").code, 0);
    assert_eq!(run(&fs, "verify").code, 0);
}

#[test]
fn ids_stay_put_when_messages_come_and_go() {
    let fs = built(MAIN);

    // A message that sorts first still gets the next ID.
    let added = format!("{MAIN}event Alpha {{ from: client }}\n");
    fs.write("net/main.frit", added.as_bytes()).unwrap();
    assert_eq!(run(&fs, "build").code, 0);
    let lockfile = fs.text(LOCKFILE).unwrap();
    assert!(lockfile.contains("next = 19\n"));
    assert!(lockfile.contains("16 = \"Game.Equip\"\n17 = \"Game.Updated\"\n18 = \"Game.Alpha\"\n"));

    // Removing one retires its ID, and bringing it back does not revive it.
    let removed = added.replace("event Equip { from: client, data: (item: Item) }\n", "");
    fs.write("net/main.frit", removed.as_bytes()).unwrap();
    assert_eq!(run(&fs, "build").code, 0);
    let lockfile = fs.text(LOCKFILE).unwrap();
    assert!(lockfile.contains("[messages]\n17 = \"Game.Updated\"\n18 = \"Game.Alpha\"\n\n[retired]\n16 = \"Game.Equip\"\n"));

    fs.write("net/main.frit", added.as_bytes()).unwrap();
    assert_eq!(run(&fs, "build").code, 0);
    let lockfile = fs.text(LOCKFILE).unwrap();
    assert!(lockfile.contains("next = 20\n"));
    assert!(lockfile.contains("19 = \"Game.Equip\"\n\n[retired]\n16 = \"Game.Equip\"\n"));
    assert_eq!(run(&fs, "verify").code, 0);
}

#[test]
fn the_fingerprint_follows_the_contract_and_nothing_else() {
    let fingerprint = |main: &str| {
        let manifest = built(main).text(MANIFEST).unwrap();
        let start = manifest.find("\"fingerprint\": \"").unwrap() + "\"fingerprint\": \"".len();
        manifest[start..start + 32].to_owned()
    };
    let base = fingerprint(MAIN);
    assert!(base.bytes().all(|byte| byte.is_ascii_hexdigit()));

    // Comments, layout, a struct's name and a rate change nothing.
    let cosmetic = "// A comment.\nnamespace Game\nstruct Thing {\n  id: u32,\n  amount: u16,\n}\nevent Equip { data: (item: Thing), from: client, rate: 5/s }\nevent Updated { from: server, data: (items: Thing[0..8]) }\n";
    assert_eq!(fingerprint(cosmetic), base);

    // A field name, a bound, a delivery mode and an argument name each change it.
    for (from, to) in [
        ("amount: u16", "count: u16"),
        ("Item[0..8]", "Item[0..9]"),
        ("from: server,", "from: server, delivery: unreliable,"),
        ("(item: Item)", "(what: Item)"),
    ] {
        assert_ne!(fingerprint(&MAIN.replace(from, to)), base, "{from}");
    }
}

#[test]
fn output_does_not_depend_on_file_or_declaration_order() {
    let types = "namespace Types\nstruct B { x: u8 }\nstruct A { b: B }\nenum Kind { One, Two }\n";
    let events = "import \"./types.frit\"\nnamespace Events\nevent Second { from: client, data: (a: Types.A) }\nevent First { from: server, data: (kind: Types.Kind) }\n";
    let one = MemoryFileSystem::new()
        .with("frit.toml", CONFIG)
        .with(
            "net/main.frit",
            "import \"./types.frit\"\nimport \"./events.frit\"\n",
        )
        .with("net/types.frit", types)
        .with("net/events.frit", events);

    let types_reordered =
        "namespace Types\nenum Kind { One, Two }\nstruct A { b: B }\nstruct B { x: u8 }\n";
    let events_reordered = "import \"./types.frit\"\nnamespace Events\nevent First { from: server, data: (kind: Types.Kind) }\nevent Second { from: client, data: (a: Types.A) }\n";
    let two = MemoryFileSystem::new()
        .with("frit.toml", CONFIG)
        .with(
            "net/main.frit",
            "import \"./events.frit\"\nimport \"./types.frit\"\n",
        )
        .with("net/types.frit", types_reordered)
        .with("net/events.frit", events_reordered);

    assert_eq!(run(&one, "build").code, 0);
    assert_eq!(run(&two, "build").code, 0);
    for path in ["out/shared/Types/Types.luau", LOCKFILE, MANIFEST] {
        assert_eq!(one.text(path), two.text(path), "{path}");
        assert!(one.text(path).is_some(), "{path}");
    }
}

#[test]
fn an_invalid_schema_leaves_the_output_alone() {
    let fs = built(MAIN);
    let before = snapshot(&fs);
    fs.write("net/main.frit", MAIN.replace("u16", "u17").as_bytes())
        .unwrap();
    fs.take_writes();

    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0307]"));
    assert!(outcome.err.contains("--> net/main.frit:3:32"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());

    fs.write("net/main.frit", MAIN.as_bytes()).unwrap();
    assert_eq!(snapshot(&fs), before);
}

#[test]
fn stale_modules_are_deleted_and_other_files_are_kept() {
    let two_namespaces = MemoryFileSystem::new()
        .with("frit.toml", CONFIG)
        .with("net/main.frit", "import \"./more.frit\"\nnamespace Game\nstruct Item { id: u32 }\nevent E { from: client, data: (item: Item, more: More.Thing) }\n")
        .with("net/more.frit", "namespace More\nstruct Thing { id: u8 }\n")
        .with("out/shared/Types/Notes.luau", "-- Written by hand.\n");
    assert_eq!(run(&two_namespaces, "build").code, 0);
    assert!(two_namespaces.text("out/shared/Types/More.luau").is_some());
    two_namespaces.take_writes();

    two_namespaces
        .write("net/main.frit", b"namespace Game\nstruct Item { id: u32 }\nevent E { from: client, data: (item: Item) }\n")
        .unwrap();
    two_namespaces.take_writes();
    assert_eq!(run(&two_namespaces, "build").code, 0);
    assert_eq!(
        two_namespaces.take_writes(),
        [
            "out/shared/Codecs/More.luau",
            "out/shared/Types/More.luau",
            "out/client/Game.luau",
            "out/server/Game.luau",
            "out/shared/Messages/Game.luau",
            "out/shared/Protocol.luau",
            MANIFEST,
        ]
    );
    assert_eq!(two_namespaces.text("out/shared/Types/More.luau"), None);
    assert_eq!(
        two_namespaces.text("out/shared/Types/Notes.luau").unwrap(),
        "-- Written by hand.\n"
    );
}

/// `count` events from the client in one namespace.
fn events(count: usize) -> String {
    let mut text = String::from("namespace Game\n");
    for index in 0..count {
        text.push_str(&format!("event E{index:03} {{ from: client }}\n"));
    }
    text
}

/// Every directory below the output, whether or not it holds anything.
fn directories(fs: &MemoryFileSystem) -> Vec<String> {
    let mut found = Vec::new();
    let mut left = vec!["out".to_owned()];
    while let Some(directory) = left.pop() {
        for name in fs.list(&directory).unwrap() {
            let path = format!("{directory}/{name}");
            if fs.kind(&path).unwrap() == Some(EntryKind::Directory) {
                left.push(path.clone());
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_schema_that_shrinks_leaves_no_directory_behind() {
    for (small, large, split) in [(64, 65, "out/server/Game"), (512, 513, "out/server/Routes")] {
        let fs = built(&events(small));
        let before = directories(&fs);
        for _ in 0..2 {
            fs.write("net/main.frit", events(large).as_bytes()).unwrap();
            assert_eq!(run(&fs, "build").code, 0);
            assert!(directories(&fs).contains(&split.to_owned()), "{large}");
            assert_eq!(fs.text(&format!("{split}.luau")), None);

            fs.write("net/main.frit", events(small).as_bytes()).unwrap();
            assert_eq!(run(&fs, "build").code, 0);
            assert_eq!(directories(&fs), before, "{small}");
            assert_eq!(run(&fs, "verify").code, 0);
        }
    }
}

/// A disk that finds a file whatever the letter case of its path, and keeps the spelling the
/// file was made with, as those of Windows and macOS do.
struct AnyCase(MemoryFileSystem);

impl AnyCase {
    fn spelled(&self, path: &str) -> String {
        let mut found = String::new();
        for segment in path.split('/') {
            let names = self.0.list(&found).unwrap_or_default();
            let name = names
                .iter()
                .find(|name| name.eq_ignore_ascii_case(segment))
                .map_or(segment, String::as_str);
            found = frit::fs::join(&found, name);
        }
        found
    }
}

impl FileSystem for AnyCase {
    fn kind(&self, path: &str) -> io::Result<Option<EntryKind>> {
        self.0.kind(&self.spelled(path))
    }

    fn list(&self, directory: &str) -> io::Result<Vec<String>> {
        self.0.list(&self.spelled(directory))
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.0.read(&self.spelled(path))
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.0.write(&self.spelled(path), contents)
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        self.0.remove(&self.spelled(path))
    }

    fn remove_directory(&self, path: &str) -> io::Result<()> {
        self.0.remove_directory(&self.spelled(path))
    }
}

#[test]
fn a_namespace_is_renamed_by_letter_case() {
    // The second schema has a namespace in parts, whose directories change their case.
    let events: String = (0..65)
        .map(|index| format!("event E{index} {{ from: client }}\n"))
        .collect();
    for body in [
        "struct Item { id: u32 }\nevent Open { from: client, data: (item: Item) }\n",
        &events,
    ] {
        let before = format!("namespace Ui\n{body}");
        let after = format!("namespace UI\n{body}");
        // The renamed messages have new IDs, so a build from nothing has other parts.
        let exact = built(&before);
        exact.write("net/main.frit", after.as_bytes()).unwrap();
        assert_eq!(run(&exact, "build").code, 0);
        let expected = exact.paths();

        let fs = AnyCase(project(&before));
        assert_eq!(run(&fs, "build").code, 0);
        fs.write("net/main.frit", after.as_bytes()).unwrap();
        for _ in 0..2 {
            let outcome = run(&fs, "build");
            assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));
            assert_eq!(fs.0.paths(), expected);
        }
        assert_eq!(run(&fs, "verify").code, 0);

        // A manifest from before the rename lists the same files under their old names.
        let manifest = built(&before).text(MANIFEST).unwrap();
        fs.write(MANIFEST, manifest.as_bytes()).unwrap();
        assert_eq!(run(&fs, "build").code, 0);
        assert_eq!(fs.0.paths(), expected);
    }
}

#[test]
fn a_directory_of_modules_spelled_otherwise_is_a_collision() {
    // The disk would put the modules in it, where they are not under the name the code has.
    for (events_in_game, path, renamed, wanted) in [
        (
            65,
            "out/server/game/Notes.luau",
            "out/server/Game/Notes.luau",
            "out/server/Game",
        ),
        (
            64,
            "out/shared/runtime/a/Notes.txt",
            "out/shared/Runtime/a/Notes.txt",
            "out/shared/Runtime",
        ),
        // Both directories are spelled otherwise, and the outer one says enough.
        (
            65,
            "out/shared/messages/game/a",
            "out/shared/Messages/Game/a",
            "out/shared/Messages",
        ),
    ] {
        let schema = events(events_in_game);
        let found = &path[..wanted.len()];
        let expected =
            format!("error[E0705]: `{found}` differs from `{wanted}` only by letter case");
        let fs = AnyCase(project(&schema).with(path, "Mine."));
        for command in ["build", "build", "build --locked", "verify"] {
            let outcome = run(&fs, command);
            assert_eq!(outcome.code, 1, "{path}: {command}");
            assert!(outcome.err.contains(&expected), "{path}: {}", outcome.err);
            assert_eq!(outcome.err.matches("[E0705]").count(), 1, "{path}");
        }
        assert_eq!(fs.0.take_writes(), Vec::<String>::new(), "{path}");

        // Under the right name it is not in the way, and on another disk it is another one.
        let fs = AnyCase(project(&schema).with(renamed, "Mine."));
        assert_eq!(run(&fs, "build").code, 0, "{renamed}");
        assert_eq!(run(&fs, "verify").code, 0, "{renamed}");
        let fs = project(&schema).with(path, "Mine.");
        assert_eq!(run(&fs, "build").code, 0, "{path}");
        assert_eq!(run(&fs, "verify").code, 0, "{path}");
    }

    // A namespace renamed by letter case, whose old directory has something else in it.
    let fs = AnyCase(project(&events(65)));
    assert_eq!(run(&fs, "build").code, 0);
    fs.write("out/server/Game/Notes.luau", b"-- Mine.\n")
        .unwrap();
    let renamed = events(65).replace("namespace Game", "namespace GAME");
    fs.write("net/main.frit", renamed.as_bytes()).unwrap();
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome
        .err
        .contains("error[E0705]: `out/server/Game` differs from `out/server/GAME`"));
}

#[test]
fn an_empty_directory_with_a_modules_name_is_left_over() {
    // As a compiler that only deleted files left it.
    let fs = built(MAIN);
    for path in ["out/server/Game/Old/a", "out/server/Mine/a"] {
        fs.write(path, b"").unwrap();
        fs.remove(path).unwrap();
    }
    fs.take_writes();
    let outcome = run(&fs, "verify");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains(
        "error[E0706]: `out/server/Game` is a directory left over from an earlier build"
    ));
    assert_eq!(run(&fs, "build").code, 0);
    assert_eq!(
        fs.take_writes(),
        ["out/server/Game/Old", "out/server/Game"],
        "and nothing else"
    );
    assert_eq!(run(&fs, "verify").code, 0);
}

#[test]
fn a_file_that_takes_a_modules_name_is_a_collision() {
    // A namespace of 64 events is one module, and one of 65 is a directory of them.
    for (events_in_game, path, taken) in [
        (64, "out/server/Game/Notes.luau", "out/server/Game.luau"),
        (64, "out/server/Game.lua", "out/server/Game.luau"),
        (64, "out/server/Game.server.luau", "out/server/Game.luau"),
        (64, "out/client/Game.client.lua", "out/client/Game.luau"),
        (64, "out/server/Game.json", "out/server/Game.luau"),
        (64, "out/server/Game.model.json", "out/server/Game.luau"),
        (64, "out/server/Game.txt", "out/server/Game.luau"),
        (64, "out/server/Game.rbxm", "out/server/Game.luau"),
        (64, "out/shared/Runtime.server.luau", "out/shared/Runtime"),
        (64, "out/server/Game/init.luau", "out/server/Game.luau"),
        (65, "out/server/Game.luau", "out/server/Game"),
        (65, "out/server/Game.server.luau", "out/server/Game"),
        (
            65,
            "out/server/Game/Part0.toml",
            "out/server/Game/Part0.luau",
        ),
        (
            65,
            "out/shared/Messages/Game.csv",
            "out/shared/Messages/Game",
        ),
    ] {
        let fs = project(&events(events_in_game)).with(path, "-- Mine.\n");
        let outcome = run(&fs, "build");
        assert_eq!(outcome.code, 1, "{path}");
        // What is in the way is the directory these two are in.
        let node = ["/Notes.luau", "/init.luau"]
            .iter()
            .find_map(|file| path.strip_suffix(file))
            .unwrap_or(path);
        let expected =
            format!("error[E0705]: `{node}` would have the same name in the place as `{taken}`");
        assert!(outcome.err.contains(&expected), "{path}: {}", outcome.err);
        assert_eq!(outcome.err.matches("error[").count(), 1, "{path}");
        assert_eq!(fs.take_writes(), Vec::<String>::new(), "{path}");

        // It is found as well when it appears beside a build that is up to date.
        let fs = built(&events(events_in_game));
        fs.write(path, b"-- Mine.\n").unwrap();
        for command in ["verify", "build --locked"] {
            let outcome = run(&fs, command);
            assert_eq!(outcome.code, 1, "{path}");
            assert!(outcome.err.contains(&expected), "{path}: {}", outcome.err);
        }
    }

    let fs = project(MAIN).with_symlink("out/server/Game");
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome
        .err
        .contains("error[E0705]: `out/server/Game` would"));
}

#[test]
fn only_a_module_or_a_directory_is_in_the_way_of_a_test_build() {
    let config = CONFIG.replace("client = ", "test = \"out/test\"\nclient = ");
    for (path, code) in [
        ("out/test/Memory.lua", 1),
        ("out/test/Memory/init.luau", 1),
        ("out/test/Memory.server.luau", 0),
        ("out/test/server.json", 0),
    ] {
        let fs = MemoryFileSystem::new()
            .with("frit.toml", &config)
            .with("net/main.frit", MAIN)
            .with(path, "-- Mine.\n");
        let outcome = run(&fs, "build");
        assert_eq!(outcome.code, code, "{path}: {}", outcome.err);
        let errors = outcome.err.matches("error[E0705]").count();
        assert_eq!(errors, code as usize, "{path}");
    }
}

#[test]
fn a_file_with_a_name_of_its_own_can_stand_beside_the_modules() {
    let mut fs = built(&events(65));
    for path in [
        "out/server/Game.meta.json",
        "out/server/Game.spec.luau",
        "out/server/Game.md",
        "out/server/game.server.luau",
        "out/server/Shop.server.luau",
        "out/server/Shop/init.luau",
        "out/server/init.server.luau",
        "out/server/init.meta.json",
        "out/server/init.json",
        "out/server/init/Notes.luau",
        "out/server/Game/Notes.luau",
        "out/server/Game/init.client.lua",
        "out/server/Game/init.meta.json",
        "out/shared/Game.luau",
        "out/shared/Runtime/init.luau",
        "out/shared/Types/init.luau",
        "out/server.server.luau",
    ] {
        fs = fs.with(path, "-- Mine.\n");
    }
    for command in ["verify", "build --locked"] {
        let outcome = run(&fs, command);
        assert_eq!((outcome.code, outcome.err.as_str()), (0, ""), "{command}");
    }
    assert_eq!(fs.take_writes(), Vec::<String>::new());
}

#[test]
fn a_module_is_known_without_a_manifest() {
    let fs = built(MAIN).with("out/server/Mine.luau", "-- Mine.\n");
    fs.remove(MANIFEST).unwrap();
    // A checkout on Windows can give the modules its line endings.
    let module = fs.text("out/server/Game.luau").unwrap();
    fs.write(
        "out/server/Game.luau",
        module.replace('\n', "\r\n").as_bytes(),
    )
    .unwrap();
    fs.write("net/main.frit", MAIN.replace("Game", "Renamed").as_bytes())
        .unwrap();

    assert!(run(&fs, "verify")
        .err
        .contains("`out/server/Game.luau` is left over from an earlier build"));
    assert_eq!(run(&fs, "build").code, 0);
    assert_eq!(run(&fs, "verify").code, 0);
    let left: Vec<String> = fs
        .paths()
        .into_iter()
        .filter(|path| path.ends_with("/Game.luau"))
        .collect();
    assert_eq!(left, Vec::<String>::new());
    assert!(fs.text("out/server/Mine.luau").is_some());

    // The same modules say that a lockfile is missing, though this schema writes others.
    fs.remove(MANIFEST).unwrap();
    fs.remove(LOCKFILE).unwrap();
    fs.write("net/main.frit", MAIN.as_bytes()).unwrap();
    fs.take_writes();
    for command in ["check", "inspect", "verify", "build"] {
        let outcome = run(&fs, command);
        assert_eq!(outcome.code, 1, "{command}");
        assert!(outcome.err.contains("error[E0605]"), "{command}");
    }
    assert_eq!(fs.take_writes(), Vec::<String>::new());
}

const FIVE: &str = "namespace Game
event A { from: client }
event B { from: client }
event C { from: client }
event D { from: client }
event E { from: client }
";

/// Two branches from a lockfile with `A` and `B`: ours added `C`, theirs `D` and `E`.
const CONFLICT: &str = "# Written by frit. Commit this file.
version = 1
<<<<<<< HEAD
next = 19
=======
next = 20
>>>>>>> feature

[messages]
16 = \"Game.A\"
17 = \"Game.B\"
<<<<<<< HEAD
18 = \"Game.C\"
=======
18 = \"Game.D\"
19 = \"Game.E\"
>>>>>>> feature

[retired]
";

#[test]
fn a_lockfile_in_conflict_waits_for_a_side_to_be_named() {
    let fs = project(FIVE).with(LOCKFILE, CONFLICT);
    for command in ["build", "check", "verify", "inspect"] {
        let outcome = run(&fs, command);
        assert_eq!(outcome.code, 1, "{command}");
        assert!(
            outcome
                .err
                .starts_with("error[E0608]: the lockfile has a merge conflict"),
            "{command}: {}",
            outcome.err
        );
        assert_eq!(fs.take_writes(), Vec::<String>::new(), "{command}");
    }

    // A side is only named for a conflict.
    let settled = built(FIVE);
    let outcome = run(&settled, "build --resolve ours");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.starts_with("error[E0608]"), "{}", outcome.err);
    let outcome = run(&project(FIVE), "build --resolve ours");
    assert!(outcome.err.starts_with("error[E0608]"), "{}", outcome.err);
}

#[test]
fn resolving_a_lockfile_keeps_every_id_of_the_named_side() {
    let lockfile = |side: &str| {
        let fs = project(FIVE).with(LOCKFILE, CONFLICT);
        let outcome = run(&fs, &format!("build --resolve {side}"));
        assert_eq!((outcome.code, outcome.err.as_str()), (0, ""), "{side}");
        // What it wrote is an ordinary lockfile, and the next build changes nothing.
        fs.take_writes();
        assert_eq!(run(&fs, "build --locked").code, 0);
        assert_eq!(fs.take_writes(), Vec::<String>::new());
        fs.text(LOCKFILE).unwrap()
    };
    // `E` was at an ID ours never reached, so it stays. `D` was at ours' 18 and moves.
    assert_eq!(
        lockfile("ours"),
        "# Written by frit. Commit this file.\nversion = 1\nnext = 21\n\n[messages]\n16 = \"Game.A\"\n17 = \"Game.B\"\n18 = \"Game.C\"\n19 = \"Game.E\"\n20 = \"Game.D\"\n\n[retired]\n"
    );
    assert_eq!(
        lockfile("theirs"),
        "# Written by frit. Commit this file.\nversion = 1\nnext = 21\n\n[messages]\n16 = \"Game.A\"\n17 = \"Game.B\"\n18 = \"Game.D\"\n19 = \"Game.E\"\n20 = \"Game.C\"\n\n[retired]\n"
    );
}

/// From a base of `A` and `B` with two retired IDs. Ours removed `B` and added `C`. Theirs
/// added `D`, and added and removed `E`. Written as Git's `diff3` style writes it.
const CONFLICT_WITH_HISTORY: &str = "# Written by frit. Commit this file.
version = 1
<<<<<<< HEAD
next = 21
||||||| 1f2e3d4
next = 20
=======
next = 22
>>>>>>> feature

[messages]
16 = \"Game.A\"
<<<<<<< HEAD
20 = \"Game.C\"
||||||| 1f2e3d4
17 = \"Game.B\"
=======
17 = \"Game.B\"
20 = \"Game.D\"
>>>>>>> feature

[retired]
<<<<<<< HEAD
17 = \"Game.B\"
18 = \"Game.Old\"
19 = \"Game.Older\"
||||||| 1f2e3d4
18 = \"Game.Old\"
19 = \"Game.Older\"
=======
18 = \"Game.Old\"
19 = \"Game.Older\"
21 = \"Game.E\"
>>>>>>> feature
";

#[test]
fn resolving_a_lockfile_keeps_what_both_branches_started_from() {
    let schema = "namespace Game
event A { from: client }
event C { from: client }
event D { from: client }
";
    let lockfile = |side: &str| {
        let fs = project(schema).with(LOCKFILE, CONFLICT_WITH_HISTORY);
        let outcome = run(&fs, &format!("build --resolve {side}"));
        assert_eq!((outcome.code, outcome.err.as_str()), (0, ""), "{side}");
        fs.text(LOCKFILE).unwrap()
    };
    // Either way `A` keeps 16, the two old tombstones stay, `B` is retired at its own ID,
    // `E`'s ID is not handed out again, and the message that lost 20 gets a new ID.
    for (side, kept, moved) in [("ours", "C", "D"), ("theirs", "D", "C")] {
        assert_eq!(
            lockfile(side),
            format!(
                "# Written by frit. Commit this file.\nversion = 1\nnext = 23\n\n[messages]\n16 = \"Game.A\"\n20 = \"Game.{kept}\"\n22 = \"Game.{moved}\"\n\n[retired]\n17 = \"Game.B\"\n18 = \"Game.Old\"\n19 = \"Game.Older\"\n21 = \"Game.E\"\n"
            ),
            "{side}"
        );
    }
}

#[test]
fn a_manifest_in_conflict_is_still_the_builds_own() {
    let one = built(MAIN);
    let two = built(&format!("{MAIN}event Extra {{ from: client }}\n"));
    let conflict = format!(
        "<<<<<<< HEAD\n{}=======\n{}>>>>>>> feature\n",
        one.text(MANIFEST).unwrap(),
        two.text(MANIFEST).unwrap()
    );
    let fs = two.with(MANIFEST, &conflict);
    fs.take_writes();
    let outcome = run(&fs, "build");
    assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));
    assert_eq!(fs.take_writes(), [MANIFEST]);
    assert!(!fs.text(MANIFEST).unwrap().contains("<<<<<<<"));

    let fs = fs.with(
        MANIFEST,
        "<<<<<<< HEAD\nnotes\n=======\nmore\n>>>>>>> feature\n",
    );
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("is not a manifest"), "{}", outcome.err);
}

#[test]
fn the_manifest_names_a_rate_by_its_period() {
    for (rate, per) in [
        ("5/s", "second"),
        ("5/1s", "second"),
        ("30/min", "minute"),
        ("6/5s", "5s"),
        ("1/1500ms", "1500ms"),
    ] {
        let fs = built(&format!(
            "namespace Game\nevent Use {{ from: client, rate: {rate} }}\n"
        ));
        let manifest = fs.text("net/frit.manifest.json").unwrap();
        assert!(manifest.contains(&format!("\"per\": \"{per}\"")), "{rate}");
    }
}

#[test]
fn a_build_without_its_manifest_still_replaces_its_modules() {
    let fs = built(MAIN);
    fs.remove(MANIFEST).unwrap();
    fs.write(
        "net/main.frit",
        MAIN.replace("amount: u16", "amount: u32").as_bytes(),
    )
    .unwrap();
    fs.take_writes();
    let outcome = run(&fs, "build");
    assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));
    assert!(fs.take_writes().contains(&MANIFEST.to_owned()));
    assert_eq!(run(&fs, "verify").code, 0);
}

#[test]
fn a_lockfile_with_crlf_line_endings_is_current() {
    let fs = built(MAIN);
    let canonical = fs.text(LOCKFILE).unwrap();
    fs.write(LOCKFILE, canonical.replace('\n', "\r\n").as_bytes())
        .unwrap();
    fs.take_writes();
    for command in ["check", "verify", "build --locked", "build"] {
        let outcome = run(&fs, command);
        assert_eq!((outcome.code, outcome.err.as_str()), (0, ""), "{command}");
    }
    assert_eq!(fs.take_writes(), Vec::<String>::new());
}

#[test]
fn a_file_frit_did_not_write_is_never_overwritten() {
    let fs = project(MAIN).with(TYPES, "-- Mine.\n");
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0705]"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());
    assert_eq!(fs.text(TYPES).unwrap(), "-- Mine.\n");

    // A manifest is only trusted inside the output directories.
    let fs = built(MAIN);
    let forged = fs
        .text(MANIFEST)
        .unwrap()
        .replace("\"out/shared/Types/Game.luau\"", "\"out/shared/Types/Game.luau\",\n    \"net/main.frit\",\n    \"out/shared/../../frit.toml\"");
    fs.write(MANIFEST, forged.as_bytes()).unwrap();
    assert_eq!(run(&fs, "build").code, 0);
    assert!(fs.text("net/main.frit").is_some());
    assert!(fs.text("frit.toml").is_some());
}

#[test]
fn output_paths_do_not_go_through_links() {
    let fs = project(MAIN).with_symlink("out/shared/Types");
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0707]"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());
}

#[test]
fn a_stale_module_behind_a_link_is_not_deleted() {
    let fs = MemoryFileSystem::new()
        .with("frit.toml", CONFIG)
        .with("net/main.frit", "import \"./more.frit\"\nnamespace Game\nevent E { from: client, data: (more: More.Thing) }\n")
        .with("net/more.frit", "namespace More\nstruct Thing { id: u8 }\n");
    assert_eq!(run(&fs, "build").code, 0);

    // The directory is replaced by a link to one that holds a file of the same name.
    let fs = fs.with_symlink("out/shared/Types");
    fs.write(
        "net/main.frit",
        b"namespace Game\nevent E { from: client }\n",
    )
    .unwrap();
    fs.take_writes();
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0707]"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());
    assert!(fs.text("out/shared/Types/More.luau").is_some());
}

#[test]
fn the_lockfile_and_manifest_never_replace_another_file() {
    let with = |extra: &str| {
        let fs = built(MAIN);
        fs.write("frit.toml", format!("{extra}{CONFIG}").as_bytes())
            .unwrap();
        fs.take_writes();
        let outcome = run(&fs, "build");
        assert_eq!(outcome.code, 1, "{extra}");
        assert_eq!(fs.take_writes(), Vec::<String>::new(), "{extra}");
        outcome.err
    };
    assert!(with("manifest = \"net/main.frit\"\n").contains("error[E0703]"));
    assert!(with("lockfile = \"net/frit.manifest.json\"\n").contains("error[E0703]"));
    assert!(with("manifest = \"frit.toml\"\n").contains("error[E0705]"));
    assert!(with("manifest = \"out\"\n").contains("error[E0703]"));
    assert!(with("lockfile = \"out\"\n").contains("error[E0703]"));

    // A file that has the manifest's path and is something else.
    let fs = built(MAIN);
    fs.write(MANIFEST, b"{ \"name\": \"mine\" }\n").unwrap();
    fs.take_writes();
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0705]"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());

    let fs = project(MAIN).with_symlink("linked");
    fs.write(
        "frit.toml",
        format!("lockfile = \"linked/frit.lock\"\n{CONFIG}").as_bytes(),
    )
    .unwrap();
    fs.take_writes();
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0707]"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());
}

#[test]
fn a_missing_lockfile_is_not_guessed() {
    let fs = built(MAIN);
    fs.remove(LOCKFILE).unwrap();
    fs.take_writes();
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0605]"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());

    // No command prints IDs it would have to make up.
    for command in ["check", "inspect", "verify"] {
        let outcome = run(&fs, command);
        assert_eq!((outcome.code, outcome.out.as_str()), (1, ""), "{command}");
        assert!(outcome.err.contains("error[E0605]"), "{command}");
    }

    // Without the manifest, a generated module is still evidence of an earlier build.
    fs.remove(MANIFEST).unwrap();
    fs.take_writes();
    let outcome = run(&fs, "build");
    assert!(outcome
        .err
        .contains("error[E0605]: there is no lockfile, but `out/client/Game.luau` exists"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());
}

#[test]
fn a_first_build_that_was_interrupted_can_be_run_again() {
    let fs = built(MAIN);
    let finished = snapshot(&fs);
    // What an interrupted build leaves: the lockfile and the modules it got to.
    fs.remove(MANIFEST).unwrap();
    fs.remove(TYPES).unwrap();
    fs.remove("out/shared/Protocol.luau").unwrap();
    assert_eq!(run(&fs, "build").code, 0);
    assert_eq!(snapshot(&fs), finished);
}

#[test]
fn a_damaged_lockfile_stops_the_build() {
    let fs = built(MAIN);
    let damaged = fs
        .text(LOCKFILE)
        .unwrap()
        .replace("16 = \"Game.Equip\"\n", "");
    fs.write(LOCKFILE, damaged.as_bytes()).unwrap();
    fs.take_writes();
    let outcome = run(&fs, "build");
    assert_eq!(outcome.code, 1);
    assert!(outcome
        .err
        .contains("error[E0603]: these IDs are in neither table: 16"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());
}

#[test]
fn a_lockfile_in_another_layout_is_a_pending_change() {
    let fs = built(MAIN);
    let canonical = fs.text(LOCKFILE).unwrap();
    let reordered = "next = 18\nversion = 1\n[retired]\n[messages]\n17 = \"Game.Updated\"\n16 = \"Game.Equip\"\n";
    fs.write(LOCKFILE, reordered.as_bytes()).unwrap();
    fs.take_writes();

    let check = run(&fs, "check");
    assert_eq!(check.code, 0);
    assert!(check.err.contains("warning[W0601]"));
    assert_eq!(run(&fs, "verify").code, 1);
    assert_eq!(run(&fs, "build --locked").code, 1);
    assert_eq!(fs.take_writes(), Vec::<String>::new());

    assert_eq!(run(&fs, "build").code, 0);
    assert_eq!(fs.take_writes(), [LOCKFILE]);
    assert_eq!(fs.text(LOCKFILE).unwrap(), canonical);
}

#[test]
fn verify_names_what_is_out_of_date() {
    let fs = built(MAIN);
    fs.write(TYPES, b"-- Edited.\n").unwrap();
    let outcome = run(&fs, "verify");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains(
        "error[E0706]: `out/shared/Types/Game.luau` differs from what the schema generates"
    ));

    fs.remove(TYPES).unwrap();
    assert!(run(&fs, "verify")
        .err
        .contains("`out/shared/Types/Game.luau` is missing"));

    let fs = built(MAIN);
    let other_version = fs.text(MANIFEST).unwrap().replace(
        &format!("\"compiler\": \"{}\"", env!("CARGO_PKG_VERSION")),
        "\"compiler\": \"0.0.1\"",
    );
    fs.write(MANIFEST, other_version.as_bytes()).unwrap();
    fs.take_writes();
    let outcome = run(&fs, "verify");
    assert_eq!(outcome.code, 1);
    assert!(outcome
        .err
        .contains("the manifest was written by frit 0.0.1"));
    assert_eq!(fs.take_writes(), Vec::<String>::new());
}

#[test]
fn check_and_inspect_never_write() {
    let fs = project(MAIN);
    let check = run(&fs, "check");
    assert_eq!((check.code, check.err.as_str()), (0, ""));
    let inspect = run(&fs, "inspect");
    assert_eq!(inspect.code, 0);
    assert!(inspect.out.starts_with("{\n  \"version\": 1,"));
    assert!(inspect.out.contains("\"name\": \"Game.Equip\""));
    assert_eq!(fs.take_writes(), Vec::<String>::new());

    // The manifest a build writes is the one inspect prints.
    assert_eq!(run(&fs, "build").code, 0);
    assert_eq!(fs.text(MANIFEST).unwrap(), inspect.out);
}

#[test]
fn diagnostics_as_json() {
    let fs = project(&MAIN.replace("u16", "u17"));
    let outcome = run(&fs, "check --json");
    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.err, "");
    assert!(outcome.out.contains("\"code\": \"E0307\""));
    assert!(outcome.out.contains("\"file\": \"net/main.frit\""));
    assert!(outcome.out.contains("\"line\": 3"));
}

#[test]
fn configuration_problems() {
    let fs = MemoryFileSystem::new().with("net/main.frit", MAIN);
    let outcome = run(&fs, "check");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0701]"));

    let fs = project(MAIN);
    fs.write("frit.toml", CONFIG.replace("entry", "entri").as_bytes())
        .unwrap();
    let outcome = run(&fs, "check");
    assert_eq!(outcome.code, 1);
    assert!(outcome
        .err
        .contains("error[E0703]: `entri` is not a configuration key"));

    let fs = project(MAIN);
    fs.write(
        "frit.toml",
        format!("{CONFIG}\n[limits]\nreliable_packet_to_server = 8\n").as_bytes(),
    )
    .unwrap();
    let outcome = run(&fs, "check");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0704]"));
}

#[test]
fn size_limits() {
    let unreliable = "namespace Game\nevent Big { from: server, delivery: unreliable, data: (text: string(1024)) }\n";
    let outcome = run(&project(unreliable), "check");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0505]"));
    assert!(outcome.err.contains("1,030 bytes"));

    let payload =
        "namespace Game\nevent Big { from: server, data: (a: bytes(40000), b: bytes(40000)) }\n";
    let outcome = run(&project(payload), "check");
    assert!(outcome.err.contains("error[E0504]"));

    let nested = "namespace Game\nevent Big { from: server, data: (a: u8[65535][65535][65535][65535][65535]) }\n";
    let outcome = run(&project(nested), "check");
    assert!(outcome.err.contains("error[E0504]"));

    // No message carries these, and their sizes do not fit 64 bits.
    let huge = "u8[65535][65535][65535][65535][65535][65535]";
    let unused = format!("namespace Game\nstruct S {{ a: {huge}, b: {huge} }}\ntype M = map<u8, S>(1..4)\nevent E {{ from: client }}\n");
    let outcome = run(&project(&unused), "build");
    assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));

    let cost =
        "namespace Game\nstruct P { a: u8 }\nevent Big { from: client, data: (a: P[0..20000]) }\n";
    let outcome = run(&project(cost), "check");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0506]"));

    // A reply is five bytes and the value, here two bytes of length and the bytes.
    let reply = "namespace Game\nrequest Get { from: client, returns: bytes(65529) }\n";
    let outcome = run(&project(reply), "check");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0504]"));
    assert!(outcome.err.contains("the reply to `Game.Get`"));
    let reply = "namespace Game\nrequest Get { from: client, returns: bytes(65528) }\n";
    assert_eq!(run(&project(reply), "check").code, 0);
    let reply = "namespace Game\nstruct P { a: u8 }\nrequest Get { from: client, returns: (all: P[0..65535][0..4]) }\n";
    let outcome = run(&project(reply), "check");
    assert_eq!(outcome.code, 1);
    assert!(outcome.err.contains("error[E0506]"));

    // The default packet limit toward the server grows to fit the largest client message.
    let large = "namespace Game\nevent Big { from: client, data: (a: bytes(30000)) }\n";
    let manifest = built(large).text(MANIFEST).unwrap();
    assert!(manifest.contains("\"reliable_packet_to_server\": 30006"));
}

#[test]
fn a_namespace_uses_a_bounded_number_of_others() {
    let with = |others: usize| {
        let mut fs = MemoryFileSystem::new().with("frit.toml", CONFIG);
        let mut main = String::new();
        for index in 0..others {
            main.push_str(&format!("import \"./n{index}.frit\"\n"));
            fs = fs.with(
                &format!("net/n{index}.frit"),
                &format!("namespace N{index}\nstruct T {{ id: u8 }}\n"),
            );
        }
        main.push_str("namespace Game\n");
        for index in 0..others {
            main.push_str(&format!(
                "event E{index} {{ from: client, data: (value: N{index}.T[2]?) }}\n"
            ));
        }
        run(&fs.with("net/main.frit", &main), "check")
    };
    assert_eq!(with(96).code, 0);
    let outcome = with(97);
    assert_eq!(outcome.code, 1);
    assert!(outcome
        .err
        .contains("error[E0410]: namespace `Game` names types from more than 96 other namespaces"));
    assert!(outcome.err.contains("--> net/main.frit:"));
}

#[test]
fn init_creates_a_project_that_builds() {
    let fs = MemoryFileSystem::new();
    assert_eq!(run(&fs, "init").code, 0);
    assert_eq!(fs.take_writes(), ["frit.toml", "network/main.frit"]);
    let outcome = run(&fs, "build");
    assert_eq!((outcome.code, outcome.err.as_str()), (0, ""));

    // It does not overwrite a configuration, and it keeps a schema that is already there.
    let again = run(&fs, "init");
    assert_eq!(again.code, 1);
    let fs = MemoryFileSystem::new().with("network/main.frit", "namespace Mine\n");
    assert_eq!(run(&fs, "init").code, 0);
    assert_eq!(fs.text("network/main.frit").unwrap(), "namespace Mine\n");

    // Nothing is written when the schema has no place to go.
    for path in ["network", "network/main.frit/notes"] {
        let fs = MemoryFileSystem::new().with(path, "");
        assert_eq!(run(&fs, "init").code, 1, "{path}");
        assert_eq!(fs.take_writes(), Vec::<String>::new(), "{path}");
    }
}

/// What has been written or removed under the output directories since the last call.
fn output_writes(fs: &MemoryFileSystem) -> Vec<String> {
    fs.take_writes()
        .into_iter()
        .filter(|path| path.starts_with("out/"))
        .collect()
}

/// Runs `build --watch`, calling `between` before each look at the files with the number
/// of looks so far. Watching stops when it returns false.
fn watch(fs: &MemoryFileSystem, between: &mut dyn FnMut(usize) -> bool) -> Outcome {
    let Parsed::Run(invocation) = cli::parse_arguments(&["build".to_owned(), "--watch".to_owned()])
    else {
        panic!("`build --watch` does not parse");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut streams = Streams {
        out: &mut out,
        err: &mut err,
        color: false,
    };
    let mut looks = 0;
    let mut wait = || {
        looks += 1;
        between(looks)
    };
    let code = cli::watch(&invocation, fs, "frit.toml", &mut streams, &mut wait);
    Outcome {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

#[test]
fn watch_rebuilds_when_a_schema_file_settles() {
    let fs = project(MAIN);
    let mut writes = Vec::new();
    let outcome = watch(&fs, &mut |look| {
        match look {
            // Nothing has changed yet.
            1 => writes.push(output_writes(&fs).len()),
            // A save in two parts is one change.
            2 => fs.write("net/main.frit", b"namespace Game\n").unwrap(),
            3 => fs
                .write("net/main.frit", MAIN.replace("Equip", "Wear").as_bytes())
                .unwrap(),
            4 => writes.push(output_writes(&fs).len()),
            6 => writes.push(output_writes(&fs).len()),
            7 => return false,
            _ => {}
        }
        true
    });
    assert_eq!(outcome.code, 0);
    // The first build writes everything, nothing is built while the file is changing, and
    // the second build rewrites what the renamed event touches.
    assert!(writes[0] > 10, "{writes:?}");
    assert_eq!(writes[1], 0, "{writes:?}");
    assert!(writes[2] > 0, "{writes:?}");
    assert!(fs.text(LOCKFILE).unwrap().contains("Game.Wear"));
    assert_eq!(
        outcome.err,
        "built, watching 3 files\nbuilt, watching 3 files\n"
    );
}

#[test]
fn watch_keeps_the_last_good_output_and_follows_new_imports() {
    let fs = project(MAIN);
    let mut after_error = Vec::new();
    let outcome = watch(&fs, &mut |look| {
        match look {
            1 => {
                fs.take_writes();
                fs.write(
                    "net/main.frit",
                    format!("import \"./more.frit\"\n{MAIN}").as_bytes(),
                )
                .unwrap();
            }
            // The import is missing, so the build fails and writes nothing.
            3 => after_error = output_writes(&fs),
            // Creating the file it names is a change, although the file was never read.
            4 => fs
                .write(
                    "net/more.frit",
                    b"namespace More\nevent Ping { from: client }\n",
                )
                .unwrap(),
            7 => return false,
            _ => {}
        }
        true
    });
    assert_eq!(after_error, Vec::<String>::new());
    assert!(outcome.err.contains("error[E0301]"), "{}", outcome.err);
    assert!(
        outcome.err.contains("not built, watching 4 files\n"),
        "{}",
        outcome.err
    );
    assert!(
        outcome.err.ends_with("built, watching 4 files\n"),
        "{}",
        outcome.err
    );
    assert_eq!(outcome.code, 0);
    assert!(fs.text(LOCKFILE).unwrap().contains("More.Ping"));
    assert!(fs.text("out/server/More.luau").is_some());
}

#[test]
fn a_missing_configuration_is_reported_in_the_form_asked_for() {
    let report = |line: &str| {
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
        let code = cli::no_config(&invocation, "/game", &mut streams);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    };

    let (code, out, err) = report("check");
    assert_eq!(code, 1);
    assert_eq!(out, "");
    assert!(
        err.starts_with("error[E0701]: no `frit.toml` in `/game`"),
        "{err}"
    );

    let (code, out, err) = report("check --json");
    assert_eq!(code, 1);
    assert_eq!(err, "");
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["diagnostics"][0]["code"], "E0701");
}

#[test]
fn a_bound_in_the_manifest_can_be_read_back() {
    for bound in [
        "f32(0..)",
        "f64(..1)",
        "f32(-0.1..0.5)",
        "f64(-9007199254740993.0..)",
    ] {
        let schema =
            |ty: &str| format!("namespace Game\nevent E {{ from: client, data: (a: {ty}) }}\n");
        let written = built(&schema(bound)).text(MANIFEST).unwrap();
        let start = written.find("\"type\": \"").unwrap() + "\"type\": \"".len();
        let ty = written[start..].split('"').next().unwrap();
        let again = built(&schema(ty)).text(MANIFEST).unwrap();
        assert_eq!(written, again, "{bound} as {ty}");
    }
}

#[test]
fn a_reply_keeps_its_codecs_beside_an_event_of_that_name() {
    let fs = built("namespace Game\nrequest Find { from: client, returns: u16 }\nevent FindReply { from: server, data: (id: u16) }\n");
    let messages = fs.text("out/shared/Messages/Game.luau").unwrap();
    let mut functions: Vec<&str> = messages
        .lines()
        .filter_map(|line| line.strip_prefix("function ")?.split('(').next())
        .collect();
    assert_eq!(functions.len(), 6);
    functions.sort_unstable();
    functions.dedup();
    assert_eq!(functions.len(), 6);
}
