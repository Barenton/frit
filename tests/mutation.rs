//! Damaged input. Each case takes the files of a fixture, damages one of them and builds.
//! The compiler has to answer every one of them with a build or with diagnostics, and a
//! build it accepts has to hold up: `verify` passes, a second build writes nothing, and a
//! comparison with the undamaged build finds a change in the protocol exactly when the
//! fingerprint has changed.
//!
//! The damage comes from a fixed seed, so a failure names a case that can be run again.

use frit::cli::{self, Parsed, Streams};
use frit::diff::{self, Build};
use frit::fs::MemoryFileSystem;

const CONFIG: &str = "entry = \"network/main.frit\"

[output]
shared = \"out/shared\"
server = \"out/server\"
client = \"out/client\"
shared_instance = \"ReplicatedStorage.Shared.network\"

[budgets]
event_rate = 30
";

const GAME: [(&str, &str); 6] = [
    ("frit.toml", CONFIG),
    (
        "network/main.frit",
        include_str!("fixtures/game/network/main.frit"),
    ),
    (
        "network/combat.frit",
        include_str!("fixtures/game/network/combat.frit"),
    ),
    (
        "network/inventory.frit",
        include_str!("fixtures/game/network/inventory.frit"),
    ),
    (
        "network/shared.frit",
        include_str!("fixtures/game/network/shared.frit"),
    ),
    (
        "network/frit.lock",
        include_str!("fixtures/game/network/frit.lock"),
    ),
];

const EDGE: [(&str, &str); 10] = [
    ("frit.toml", CONFIG),
    (
        "network/main.frit",
        include_str!("fixtures/edge/network/main.frit"),
    ),
    (
        "network/batched.frit",
        include_str!("fixtures/edge/network/batched.frit"),
    ),
    (
        "network/long.frit",
        include_str!("fixtures/edge/network/long.frit"),
    ),
    (
        "network/oneway.frit",
        include_str!("fixtures/edge/network/oneway.frit"),
    ),
    (
        "network/relay.frit",
        include_str!("fixtures/edge/network/relay.frit"),
    ),
    (
        "network/requests.frit",
        include_str!("fixtures/edge/network/requests.frit"),
    ),
    (
        "network/shadows.frit",
        include_str!("fixtures/edge/network/shadows.frit"),
    ),
    (
        "network/signals.frit",
        include_str!("fixtures/edge/network/signals.frit"),
    ),
    (
        "network/frit.lock",
        include_str!("fixtures/edge/network/frit.lock"),
    ),
];

/// Text that means something to one of the parsers, to put where it does not belong.
const FRAGMENTS: [&str; 28] = [
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    ",",
    ":",
    "?",
    "..",
    "\"",
    "//",
    "\n",
    "=",
    "event ",
    "struct ",
    "enum ",
    "union ",
    "namespace ",
    "import \"./main.frit\"\n",
    "from: client",
    "delivery: unreliable",
    "rate: 0/s",
    "u8[0..4294967296]",
    "f64(-1e400..1e400)",
    "18446744073709551616",
    "-0",
    "\u{feff}",
];

/// xorshift64*, which is enough to spread the damage and is the same everywhere.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    /// A range inside `length` bytes, short more often than long.
    fn range(&mut self, length: usize) -> (usize, usize) {
        let start = self.below(length + 1);
        let most = [1, 4, 16, 200][self.below(4)];
        let end = (start + self.below(most + 1)).min(length);
        (start, end)
    }
}

fn damage(bytes: &mut Vec<u8>, random: &mut Random) {
    let (start, end) = random.range(bytes.len());
    match random.below(7) {
        0 => {
            bytes.drain(start..end);
        }
        1 => {
            let copy = bytes[start..end].to_vec();
            let at = random.below(bytes.len() + 1);
            bytes.splice(at..at, copy);
        }
        2 => {
            let fragment = FRAGMENTS[random.below(FRAGMENTS.len())];
            bytes.splice(start..start, fragment.bytes());
        }
        3 => {
            let fragment = FRAGMENTS[random.below(FRAGMENTS.len())];
            bytes.splice(start..end, fragment.bytes());
        }
        4 => bytes.truncate(start),
        5 => {
            if let Some(byte) = bytes.get_mut(start) {
                *byte = random.next() as u8;
            }
        }
        _ => {
            // A digit changed for another, which keeps the text well formed more often
            // than the rest and so reaches the stages after the parser.
            let digits: Vec<usize> = (0..bytes.len())
                .filter(|&index| bytes[index].is_ascii_digit())
                .collect();
            if !digits.is_empty() {
                let at = digits[random.below(digits.len())];
                bytes[at] = b"0123456789"[random.below(10)];
            }
        }
    }
}

struct Outcome {
    code: u8,
    err: String,
}

fn run(fs: &MemoryFileSystem, command: &str) -> Outcome {
    let Parsed::Run(invocation) = cli::parse_arguments(&[command.to_owned()]) else {
        panic!("`{command}` does not parse");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut streams = Streams {
        out: &mut out,
        err: &mut err,
        color: false,
    };
    let code = cli::run(&invocation, fs, "frit.toml", &mut streams);
    Outcome {
        code,
        err: String::from_utf8(err).unwrap(),
    }
}

/// The build whose manifest is in a project. It is beside the entry file, wherever a damaged
/// configuration says that is.
fn written(fs: &MemoryFileSystem) -> Build {
    let paths = fs.paths();
    let path = paths
        .iter()
        .find(|path| path.ends_with("frit.manifest.json"));
    let manifest = fs.text(path.expect("a build writes a manifest")).unwrap();
    Build::read(manifest.as_bytes()).expect("a manifest can be read")
}

/// Builds the project with one file damaged. Returns whether the build was accepted.
fn build_damaged(files: &[(&str, &str)], undamaged: &Build, seed: u64) -> bool {
    let mut random = Random(seed);
    let target = random.below(files.len());
    let mut fs = MemoryFileSystem::new();
    for (index, (path, contents)) in files.iter().enumerate() {
        let mut bytes = contents.as_bytes().to_vec();
        if index == target {
            for _ in 0..=random.below(3) {
                damage(&mut bytes, &mut random);
            }
        }
        fs = fs.with_bytes(path, &bytes);
    }

    let built = run(&fs, "build");
    if built.code != 0 {
        assert_eq!(built.code, 1, "seed {seed}: {}", built.err);
        assert!(
            built.err.contains("error["),
            "seed {seed} failed without a diagnostic: {}",
            built.err
        );
        return false;
    }
    fs.take_writes();
    let verified = run(&fs, "verify");
    assert_eq!(verified.code, 0, "seed {seed}: {}", verified.err);
    let again = run(&fs, "build");
    assert_eq!(again.code, 0, "seed {seed}: {}", again.err);
    assert_eq!(fs.take_writes(), Vec::<String>::new(), "seed {seed}");

    let damaged = written(&fs);
    for (before, after) in [(undamaged, &damaged), (&damaged, undamaged)] {
        assert_eq!(
            diff::compare(before, after).contract.is_empty(),
            before.fingerprint == after.fingerprint,
            "seed {seed}: {}",
            diff::describe(before, after)
        );
    }
    true
}

/// How many seeds each fixture is damaged with. `FRIT_MUTATION_CASES` lowers it, which CI
/// does where the cases take longest. They are the first of the same seeds, so a failure
/// there names a case that fails everywhere, and the whole set still runs elsewhere.
fn cases() -> u64 {
    const ALL: u64 = 4000;
    match std::env::var("FRIT_MUTATION_CASES") {
        Ok(count) if !count.is_empty() => {
            let count: u64 = count
                .parse()
                .expect("FRIT_MUTATION_CASES is a whole number");
            assert!(
                (100..=ALL).contains(&count),
                "FRIT_MUTATION_CASES is from 100 to {ALL}"
            );
            count
        }
        _ => ALL,
    }
}

fn every_case_is_answered(files: &[(&str, &str)], first_seed: u64) {
    let cases = cases();
    let undamaged = files
        .iter()
        .fold(MemoryFileSystem::new(), |fs, (path, contents)| {
            fs.with(path, contents)
        });
    assert_eq!(run(&undamaged, "build").code, 0);
    let undamaged = written(&undamaged);
    let accepted = (first_seed..first_seed + cases)
        .filter(|&seed| build_damaged(files, &undamaged, seed))
        .count() as u64;
    // Both outcomes have to be common, or the damage is testing only one of them.
    assert!(
        accepted * 20 > cases,
        "{accepted} of {cases} builds were accepted"
    );
    assert!(
        accepted * 4 < cases * 3,
        "{accepted} of {cases} builds were accepted"
    );
}

#[test]
fn a_damaged_game_fixture_builds_or_is_diagnosed() {
    every_case_is_answered(&GAME, 1);
}

#[test]
fn a_damaged_edge_fixture_builds_or_is_diagnosed() {
    every_case_is_answered(&EDGE, 1_000_001);
}
