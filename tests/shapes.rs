//! Schemas of many shapes, made from a fixed seed: names from 1 to 28 characters, every
//! kind of declaration, events of both directions and deliveries with up to six arguments.
//! Each is built into `target/tmp/shapes`, where the linters can be pointed at the output.
//! The fixtures show that particular output is well formed. This shows that the layout
//! rules hold for lengths and combinations nobody thought to write a fixture for.

use std::path::{Path, PathBuf};

use frit::cli::{self, Parsed, Streams};
use frit::fs::DiskFileSystem;

const SCHEMAS: u64 = 200;

const CONFIG: &str = "entry = \"network/main.frit\"

[output]
shared = \"src/shared/network\"
server = \"src/server/network\"
client = \"src/client/network\"
shared_instance = \"ReplicatedStorage.Shared.network\"
";

const WORDS: [&str; 12] = [
    "a",
    "id",
    "at",
    "pos",
    "slot",
    "value",
    "amount",
    "target",
    "position",
    "inventory",
    "theSelected",
    "aLongerFieldName",
];

const PLAIN: [&str; 15] = [
    "bool",
    "u8",
    "i8",
    "u16",
    "i16",
    "u32",
    "i32",
    "f32",
    "f64",
    "Vector2",
    "Vector3",
    "Color3",
    "BrickColor",
    "DateTime",
    "CFrame",
];

const RANGED: [&str; 6] = [
    "u8(1..10)",
    "i32(-5..5)",
    "u16(0..999)",
    "f32(0..1)",
    "f64(-1.5..1.5)",
    "f32(0..)",
];

const KEYS: [&str; 5] = ["u8", "u16(0..999)", "i32", "string(8)", "string(1..40)"];

const SIZED: [&str; 5] = [
    "string",
    "string(8)",
    "string(1..40)",
    "bytes(4..16)",
    "bytes(32)",
];

/// Names of the greatest length the layout is tested for, in the places where a line
/// comes out longest: an alias of a type from another namespace, and a field that holds
/// nested arrays of one. The structs are a column apart, on either side of the width at
/// which the formatter moves a table under its `=`.
const WIDEST: [(&str, &str); 2] = [
    (
        "main.frit",
        "import \"./other.frit\"
namespace Main

type AnAliasWithTheLongestNameYet = OtherNamespaceWithALongName1.TheLongestStructNameThereIs1[2]
type AnAliasThatFitsOnItsLine = OtherNamespaceWithALongName1.TheLongestStructNameThereIs1

struct Moved {
    aFieldWithTheLongestNameYe: OtherNamespaceWithALongName1.TheLongestStructNameThereIs1[2][2][2]?,
    short: u8,
}

struct MovedToo {
    short: u8,
    aFieldWithTheLongestNameYet: OtherNamespaceWithALongName1.TheLongestStructNameThereIs1[2][2][2]?,
}

struct Kept {
    short: u8,
    aFieldWithTheLongestNameYe: OtherNamespaceWithALongName1.TheLongestStructNameThereIs1[2][2][2]?,
}

event Use { from: server, data: (a: AnAliasWithTheLongestNameYet, b: AnAliasThatFitsOnItsLine, c: Moved, d: Kept, e: MovedToo) }

request ARequestWithTheLongestNameYe { from: client, returns: AnAliasWithTheLongestNameYet? }
request ARequestWithTheLongestNameY2 { from: client, data: (anArgumentWithTheLongestName: Moved), returns: OtherNamespaceWithALongName1.TheLongestStructNameThereIs1[2][2][2]? }
request ARequestWithTheLongestNameY3 { from: client, data: (anArgumentWithTheLongestName: u8), returns: (aFieldWithTheLongestNameYet: OtherNamespaceWithALongName1.TheLongestStructNameThereIs1[2][2][2]?, short: u8) }
request ARequestWithTheLongestNameY4 { from: client, data: (anArgumentWithTheLongestName: OtherNamespaceWithALongName1.TheLongestStructNameThereIs1, anArgumentWithTheLongestNam2: u8) }
request Get { from: client, returns: (aFieldThatReachesTheLimitOf: OtherNamespaceWithALongName1.TheLongestStructNameThereIs1[2][2]?) }
",
    ),
    (
        "other.frit",
        "namespace OtherNamespaceWithALongName1

struct TheLongestStructNameThereIs1 { id: u8 }
",
    ),
];

/// What the writer below gets refused for: an optional inside an optional, and a message
/// too large for its delivery. Any other diagnostic is a defect in the compiler.
const EXPECTED_REFUSALS: [&str; 2] = ["E0309", "E0406"];

/// How many of the schemas build. The seeds are fixed, so a different number means the
/// compiler now accepts or refuses something it did not.
const EXPECTED_BUILDS: u64 = 135;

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

    fn between(&mut self, low: usize, high: usize) -> usize {
        low + self.below(high - low + 1)
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a>(&mut self, choices: &[&'a str]) -> &'a str {
        choices[self.below(choices.len())]
    }
}

/// Writes one schema, with names nothing else in it has.
struct Writer {
    random: Random,
    used: Vec<String>,
}

impl Writer {
    /// A name of `low` to one of `highs` characters, the shorter lengths being as likely
    /// as the longer ones so that every width near a line break comes up.
    fn name(&mut self, low: usize, highs: &[usize], capital: bool) -> String {
        loop {
            let high = highs[self.random.below(highs.len())];
            let length = self.random.between(low, high);
            let mut name = String::new();
            while name.len() < length {
                let word = self.random.pick(&WORDS);
                name.push_str(&word[..1].to_uppercase());
                name.push_str(&word[1..]);
            }
            name.truncate(length);
            if !capital {
                name = name[..1].to_lowercase() + &name[1..];
            }
            if !self.used.contains(&name.to_lowercase()) {
                self.used.push(name.to_lowercase());
                return name;
            }
        }
    }

    fn value_type(&mut self, declared: &[String]) -> String {
        let mut text = match self.random.below(20) {
            0..=6 => self.random.pick(&PLAIN).to_owned(),
            7..=8 => self.random.pick(&RANGED).to_owned(),
            9..=10 => self.random.pick(&SIZED).to_owned(),
            _ if declared.is_empty() => "u8".to_owned(),
            _ => declared[self.random.below(declared.len())].clone(),
        };
        if self.random.chance(25) {
            text.push_str(self.random.pick(&["[0..4]", "[3]", "[1..8]"]));
            if self.random.chance(20) {
                text.push_str(self.random.pick(&["[2]", "[0..3]"]));
            }
        }
        if self.random.chance(20) {
            text.push('?');
        }
        if self.random.chance(4) {
            return self
                .random
                .pick(&["Instance?", "Instance<BasePart>?", "Instance<Player>?"])
                .to_owned();
        }
        text
    }

    fn fields(&mut self, count: usize, highs: &[usize], declared: &[String]) -> Vec<String> {
        (0..count)
            .map(|_| {
                let name = self.name(1, highs, false);
                format!("{name}: {}", self.value_type(declared))
            })
            .collect()
    }

    fn declaration(&mut self, declared: &mut Vec<String>, out: &mut String) {
        let name = self.name(3, &[8, 24, 28], true);
        match self.random.below(26) {
            20..=22 => {
                let target = self.value_type(declared);
                out.push_str(&format!("type {name} = {target}\n\n"));
            }
            23..=25 => {
                let key = self.random.pick(&KEYS);
                let target = if self.random.chance(60) {
                    let value = self.value_type(declared);
                    let value = value.strip_suffix('?').unwrap_or(&value);
                    let bound = self.random.pick(&["..4", "1..3", "12"]);
                    format!("map<{key}, {value}>({bound})")
                } else {
                    format!("set<{key}>({})", self.random.pick(&["..4", "2..9"]))
                };
                out.push_str(&format!("type {name} = {target}\n\n"));
            }
            0..=5 => {
                let count = self.random.between(1, 6);
                let variants: Vec<String> =
                    (0..count).map(|_| self.name(2, &[6, 28], true)).collect();
                out.push_str(&format!("enum {name} {{ {} }}\n\n", variants.join(", ")));
            }
            6..=14 => {
                let count = self.random.between(1, 7);
                let fields = self.fields(count, &[6, 20, 28], declared);
                out.push_str(&format!("struct {name} {{\n"));
                for field in fields {
                    out.push_str(&format!("    {field},\n"));
                }
                out.push_str("}\n\n");
            }
            _ => {
                out.push_str(&format!("union {name} {{\n"));
                for _ in 0..self.random.between(1, 4) {
                    let variant = self.name(2, &[6, 28], true);
                    if self.random.chance(30) {
                        out.push_str(&format!("    {variant},\n"));
                    } else {
                        let count = self.random.between(1, 3);
                        let fields = self.fields(count, &[6, 20], declared);
                        out.push_str(&format!("    {variant} {{ {} }},\n", fields.join(", ")));
                    }
                }
                out.push_str("}\n\n");
            }
        }
        declared.push(name);
    }

    fn request(&mut self, declared: &[String], out: &mut String) {
        let name = self.name(2, &[6, 16, 28], true);
        let mut parts = vec!["from: client".to_owned()];
        let count = [0, 1, 2, 3, 5][self.random.below(5)];
        if count > 0 {
            let arguments = self.fields(count, &[4, 10, 24, 28], declared);
            parts.push(format!("data: ({})", arguments.join(", ")));
        }
        match self.random.below(3) {
            0 => {}
            1 => parts.push(format!("returns: {}", self.value_type(declared))),
            _ => {
                let count = self.random.between(1, 4);
                let fields = self.fields(count, &[4, 10, 28], declared);
                parts.push(format!("returns: ({})", fields.join(", ")));
            }
        }
        if self.random.chance(30) {
            parts.push(
                self.random
                    .pick(&["timeout: 250ms", "timeout: 30s"])
                    .to_owned(),
            );
        }
        out.push_str(&format!("request {name} {{ {} }}\n", parts.join(", ")));
    }

    fn event(&mut self, declared: &[String], out: &mut String) {
        let name = self.name(2, &[6, 16, 28], true);
        let from_client = self.random.chance(50);
        let mut parts = vec![format!(
            "from: {}",
            if from_client { "client" } else { "server" }
        )];
        let unreliable = self.random.chance(40);
        if unreliable {
            parts.push("delivery: unreliable".to_owned());
            if self.random.chance(50) {
                parts.push("batch: true".to_owned());
            }
        }
        let count = [0, 1, 1, 2, 2, 3, 4, 6][self.random.below(8)];
        if count > 0 {
            // An unreliable event has to fit one packet, so it gets nothing that can grow.
            let arguments: Vec<String> = (0..count)
                .map(|_| {
                    let argument = self.name(1, &[4, 10, 24, 28], false);
                    let value = if unreliable {
                        self.random.pick(&PLAIN).to_owned()
                    } else {
                        self.value_type(declared)
                    };
                    format!("{argument}: {value}")
                })
                .collect();
            parts.push(format!("data: ({})", arguments.join(", ")));
        }
        if from_client && self.random.chance(50) {
            parts.push(
                self.random
                    .pick(&["rate: 30/min", "rate: 20/s", "rate: 10000/s"])
                    .to_owned(),
            );
        }
        out.push_str(&format!("event {name} {{ {} }}\n", parts.join(", ")));
    }

    /// The files of a schema of one to three namespaces, the entry first. The entry is
    /// written last, so that it can name the types of the others.
    fn schema(&mut self) -> Vec<(String, String)> {
        let count = self.random.between(1, 3);
        let mut files = Vec::new();
        let mut foreign = Vec::new();
        for index in (0..count).rev() {
            let namespace = self.name(3, &[8, 20, 28], true);
            let mut text = format!("namespace {namespace}\n\n");
            let mut declared = if index == 0 {
                std::mem::take(&mut foreign)
            } else {
                Vec::new()
            };
            for _ in 0..self.random.below(5) {
                self.declaration(&mut declared, &mut text);
            }
            for _ in 0..self.random.between(1, 10) {
                self.event(&declared, &mut text);
            }
            for _ in 0..self.random.below(4) {
                self.request(&declared, &mut text);
            }
            if index > 0 {
                foreign.extend(declared.iter().map(|name| format!("{namespace}.{name}")));
            }
            files.push((format!("n{index}.frit"), text));
        }
        files.reverse();
        let imports: String = files[1..]
            .iter()
            .map(|(name, _)| format!("import \"./{name}\"\n"))
            .collect();
        files[0] = ("main.frit".to_owned(), format!("{imports}{}", files[0].1));
        files
    }
}

fn build(directory: &Path) -> (u8, String) {
    let Parsed::Run(invocation) = cli::parse_arguments(&["build".to_owned()]) else {
        panic!("`build` does not parse");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut streams = Streams {
        out: &mut out,
        err: &mut err,
        color: false,
    };
    let code = cli::run(
        &invocation,
        &DiskFileSystem::new(directory.to_owned()),
        "frit.toml",
        &mut streams,
    );
    (code, String::from_utf8(err).unwrap())
}

#[test]
fn schemas_of_many_shapes_build() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("shapes");
    let _ = std::fs::remove_dir_all(&root);

    let widest = root.join("widest");
    std::fs::create_dir_all(widest.join("network")).unwrap();
    std::fs::write(widest.join("frit.toml"), CONFIG).unwrap();
    for (name, text) in WIDEST {
        std::fs::write(widest.join("network").join(name), text).unwrap();
    }
    assert_eq!(build(&widest), (0, String::new()));
    let types = std::fs::read_to_string(widest.join("src/shared/network/Types/Main.luau")).unwrap();
    assert!(types.contains("export type AnAliasWithTheLongestNameYet =\n\t{ Other"));
    assert!(types.contains("export type AnAliasThatFitsOnItsLine = Other"));
    assert!(types.contains("export type Moved =\n\t{\n\t\taField"));
    assert!(types.contains("export type MovedToo =\n\t{\n\t\tshort"));
    assert!(types.contains("export type Kept = {\n\tshort"));

    let mut built = 0;
    for seed in 1..=SCHEMAS {
        let mut writer = Writer {
            random: Random(seed),
            used: Vec::new(),
        };
        let directory = root.join(format!("s{seed}"));
        std::fs::create_dir_all(directory.join("network")).unwrap();
        std::fs::write(directory.join("frit.toml"), CONFIG).unwrap();
        for (name, text) in writer.schema() {
            std::fs::write(directory.join("network").join(name), text).unwrap();
        }

        let (code, err) = build(&directory);
        if code == 0 {
            built += 1;
        } else {
            let codes: Vec<&str> = err
                .lines()
                .filter_map(|line| line.strip_prefix("error[")?.split(']').next())
                .collect();
            assert!(
                !codes.is_empty() && codes.iter().all(|code| EXPECTED_REFUSALS.contains(code)),
                "seed {seed}: {err}"
            );
            std::fs::remove_dir_all(&directory).unwrap();
        }
    }
    assert_eq!(built, EXPECTED_BUILDS, "schemas that build");
}
