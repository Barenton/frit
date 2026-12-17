//! The canonical description, checked against the example in `docs/spec/identity.md`.

use frit::build;
use frit::config;
use frit::fingerprint;
use frit::fs::MemoryFileSystem;
use frit::source::Sources;

const CONFIG: &str = "entry = \"main.frit\"

[output]
shared = \"out/shared\"
server = \"out/server\"
client = \"out/client\"
shared_instance = \"ReplicatedStorage.Shared.network\"
";

fn describe(fs: &MemoryFileSystem) -> String {
    let config = config::parse(CONFIG, "frit.toml").unwrap();
    let mut sources = Sources::default();
    let mut diagnostics = Vec::new();
    let compiled = build::compile(
        fs,
        &config,
        "frit.toml",
        None,
        &mut sources,
        &mut diagnostics,
    )
    .unwrap_or_else(|| panic!("{diagnostics:?}"));
    let description = fingerprint::describe(&compiled.schema, &compiled.ids, &compiled.limits);
    assert_eq!(
        compiled.fingerprint,
        fingerprint::hex(&fingerprint::digest(&description))
    );
    description
}

#[test]
fn the_specification_example() {
    let main = "import \"./combat.frit\"
namespace Inventory
struct Item { id: u32, amount: u16 }
event Equip { from: client, data: (itemId: u32) }
event Updated { from: server, data: (items: Item[0..128]) }
";
    let combat = "namespace Combat
type EntityId = u16
event Hit { from: client, delivery: unreliable, data: (target: EntityId, at: Vector3) }
";
    let lockfile = "version = 1
next = 20

[messages]
16 = \"Inventory.Equip\"
17 = \"Inventory.Updated\"
19 = \"Combat.Hit\"

[retired]
18 = \"Inventory.Dropped\"
";
    let fs = MemoryFileSystem::new()
        .with("main.frit", main)
        .with("combat.frit", combat)
        .with("frit.lock", lockfile);
    assert_eq!(
        describe(&fs),
        "frit-wire 2
limits 960 16384 65539 256 1024 32768 262144
type 0 {id:u32,amount:u16}
message 16 Inventory.Equip client reliable (itemId:u32)
message 17 Inventory.Updated server reliable (items:#0[0..128])
message 19 Combat.Hit client unreliable (target:u16,at:Vector3)
"
    );
}

#[test]
fn types_are_numbered_as_the_walk_finishes_them() {
    let main = "namespace A
struct Outer { inner: Inner, twin: Twin, again: Inner? }
struct Inner { kind: Kind, slot: u8(0..35), charge: f32(0..1), tag: string(8), raw: bytes(4..16) }
struct Twin { kind: Kind, slot: u8(0..35), charge: f32(0..1), tag: string(8), raw: bytes(4..16) }
enum Kind { One, Two }
union Change { Set { to: Outer }, Clear }
event Second { from: server, data: (change: Change, grid: u8[4][4..4]) }
event First { from: client, data: (outer: Outer[1..2]) }
request Get { from: client, data: (slot: u8), returns: Inner?, timeout: 2s }
request Pair { from: client, returns: (kind: Kind, count: u8) }
request Poke { from: client }
request Prod { from: client, returns: () }
";
    let fs = MemoryFileSystem::new().with("main.frit", main);
    assert_eq!(
        describe(&fs),
        "frit-wire 2
limits 960 16384 65539 256 1024 32768 262144
type 0 enum(One,Two)
type 1 {kind:#0,slot:u8(0..35),charge:f32(0000000000000000..3ff0000000000000),tag:string(0..8),raw:bytes(4..16)}
type 2 {inner:#1,twin:#1,again:#1?}
type 3 union(Set{to:#2},Clear)
message 16 A.First client reliable (outer:#2[1..2])
message 17 A.Get client reliable (slot:u8) returns #1?
message 18 A.Pair client reliable () returns (kind:#0,count:u8)
message 19 A.Poke client reliable () returns ()
message 20 A.Prod client reliable () returns {}
message 21 A.Second server reliable (change:#3,grid:u8[4][4..4])
"
    );
}
