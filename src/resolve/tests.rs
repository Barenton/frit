use super::resolve;
use crate::diagnostics::{Code, Diagnostic};
use crate::fs::MemoryFileSystem;
use crate::loader;
use crate::model::{ArrayLength, FloatKind, IntKind, Schema, Type, TypeId, TypeKind};
use crate::source::Sources;
use crate::syntax::ast::{Delivery, Side};

fn resolve_files(files: &[(&str, &str)]) -> (Option<Schema>, Vec<Diagnostic>) {
    let mut fs = MemoryFileSystem::new();
    for (path, text) in files {
        fs = fs.with(path, text);
    }
    let mut sources = Sources::default();
    let mut diagnostics = Vec::new();
    let loaded = loader::load(&fs, files[0].0, &mut sources, &mut diagnostics);
    assert_eq!(diagnostics, Vec::new(), "loading");
    let schema = resolve(&loaded, &sources, &mut diagnostics);
    (schema, diagnostics)
}

fn schema_of(text: &str) -> Schema {
    let (schema, diagnostics) = resolve_files(&[("main.frit", text)]);
    assert_eq!(diagnostics, Vec::new(), "{text}");
    schema.expect("a schema without errors")
}

fn codes_of_files(files: &[(&str, &str)]) -> Vec<Code> {
    let (schema, diagnostics) = resolve_files(files);
    let codes: Vec<Code> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect();
    let failed = codes.iter().any(|code| code.as_str().starts_with('E'));
    assert_eq!(
        schema.is_none(),
        failed,
        "a schema is returned exactly when nothing failed"
    );
    codes
}

fn codes(text: &str) -> Vec<Code> {
    codes_of_files(&[("main.frit", text)])
}

/// A schema with one event, so that tests about types do not also warn about messages.
fn with_event(declarations: &str) -> String {
    format!("namespace A\nevent Ping {{ from: client }}\n{declarations}\n")
}

fn field_type(schema: &Schema, type_name: &str, field_name: &str) -> Type {
    let def = schema
        .types
        .iter()
        .find(|def| def.name == type_name)
        .expect("the type exists");
    let TypeKind::Struct(fields) = &def.kind else {
        panic!("{type_name} is not a struct");
    };
    fields
        .iter()
        .find(|field| field.name == field_name)
        .expect("the field exists")
        .ty
        .clone()
}

#[test]
fn builtin_types_and_bounds() {
    let schema = schema_of(&with_event(
        "struct S {
            a: bool, b: u8, c: i16(-500..), d: f32(0..0.1), e: f64(..-0.0),
            f: string, g: string(64), h: string(1..64), i: string(..300), j: bytes(16..1024),
            k: Vector3, l: u8[4], m: u8[4..4], n: u8[..16], o: CFrame?,
        }",
    ));
    let ty = |name: &str| field_type(&schema, "S", name);
    assert_eq!(ty("a"), Type::Bool);
    assert_eq!(
        ty("b"),
        Type::Int {
            kind: IntKind::U8,
            min: 0,
            max: 255
        }
    );
    assert_eq!(
        ty("c"),
        Type::Int {
            kind: IntKind::I16,
            min: -500,
            max: 32767
        }
    );
    assert_eq!(
        ty("d"),
        Type::Float {
            kind: FloatKind::F32,
            min: 0.0,
            max: f64::from(0.1f32)
        }
    );
    let Type::Float { min, max, .. } = ty("e") else {
        panic!("expected a float");
    };
    assert_eq!(min, -f64::MAX);
    assert!(
        max == 0.0 && max.is_sign_positive(),
        "negative zero becomes zero"
    );
    assert_eq!(ty("f"), Type::String { min: 0, max: 255 });
    assert_eq!(ty("g"), Type::String { min: 0, max: 64 });
    assert_eq!(ty("h"), Type::String { min: 1, max: 64 });
    assert_eq!(ty("i"), Type::String { min: 0, max: 300 });
    assert_eq!(ty("j"), Type::Bytes { min: 16, max: 1024 });
    assert_eq!(ty("k"), Type::Vector3);
    let u8_type = Type::Int {
        kind: IntKind::U8,
        min: 0,
        max: 255,
    };
    assert_eq!(
        ty("l"),
        Type::Array {
            element: Box::new(u8_type.clone()),
            length: ArrayLength::Fixed(4)
        }
    );
    assert_eq!(
        ty("m"),
        Type::Array {
            element: Box::new(u8_type.clone()),
            length: ArrayLength::Range(4, 4)
        }
    );
    assert_eq!(
        ty("n"),
        Type::Array {
            element: Box::new(u8_type),
            length: ArrayLength::Range(0, 16)
        }
    );
    assert_eq!(ty("o"), Type::Optional(Box::new(Type::CFrame)));
}

#[test]
fn suffixes_read_left_to_right() {
    let schema = schema_of(&with_event("struct S { grid: u8[4][0..16]? }"));
    let u8_type = Type::Int {
        kind: IntKind::U8,
        min: 0,
        max: 255,
    };
    let row = Type::Array {
        element: Box::new(u8_type),
        length: ArrayLength::Fixed(4),
    };
    let grid = Type::Array {
        element: Box::new(row),
        length: ArrayLength::Range(0, 16),
    };
    assert_eq!(
        field_type(&schema, "S", "grid"),
        Type::Optional(Box::new(grid))
    );
}

#[test]
fn declarations_are_ordered_by_name_and_aliases_expand() {
    let schema = schema_of(
        "namespace Zone
        type Ids = Id[1..8]
        type Id = u32
        struct Region { ids: Ids, kind: Kind, next: Later? }
        enum Kind { Safe, Wild }
        struct Later { at: Vector2 }
        union Change { Entered { id: Id }, Left }
        event Enter { from: server, data: (region: Region, change: Change) }",
    );
    let names: Vec<&str> = schema.types.iter().map(|def| def.name.as_str()).collect();
    assert_eq!(names, ["Change", "Kind", "Later", "Region"]);
    let aliases: Vec<&str> = schema
        .aliases
        .iter()
        .map(|alias| alias.name.as_str())
        .collect();
    assert_eq!(aliases, ["Id", "Ids"]);

    let u32_type = Type::Int {
        kind: IntKind::U32,
        min: 0,
        max: i64::from(u32::MAX),
    };
    assert_eq!(
        field_type(&schema, "Region", "ids"),
        Type::Array {
            element: Box::new(u32_type),
            length: ArrayLength::Range(1, 8)
        }
    );
    assert_eq!(
        field_type(&schema, "Region", "kind"),
        Type::Named(TypeId(1))
    );
    assert_eq!(
        field_type(&schema, "Region", "next"),
        Type::Optional(Box::new(Type::Named(TypeId(2))))
    );
    assert_eq!(schema.messages[0].arguments[1].ty, Type::Named(TypeId(0)));
}

#[test]
fn messages_take_their_defaults() {
    let schema = schema_of(
        "namespace B
        event Zed { from: server, delivery: unreliable, data: (at: Vector3) }
        event Alpha { from: client, rate: 30/min }",
    );
    let alpha = &schema.messages[0];
    assert_eq!(alpha.qualified_name(), "B.Alpha");
    assert_eq!(alpha.from, Side::Client);
    assert_eq!(alpha.delivery, Delivery::Reliable);
    assert!(alpha.arguments.is_empty());
    let rate = alpha.rate.expect("a rate");
    assert_eq!((rate.count, rate.period_ms), (30, 60_000));

    let zed = &schema.messages[1];
    assert_eq!(zed.delivery, Delivery::Unreliable);
    assert_eq!(zed.rate, None);
}

#[test]
fn names_resolve_through_direct_imports_only() {
    let main = "import \"./a.frit\"\nnamespace Main\nevent E { from: client, data: (x: A.Item, y: B.Thing) }\n";
    let a = "import \"./b.frit\"\nnamespace A\nstruct Item { thing: B.Thing }\n";
    let b = "namespace B\nstruct Thing { id: u8 }\n";
    let (_, diagnostics) = resolve_files(&[("main.frit", main), ("a.frit", a), ("b.frit", b)]);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, Code::UnresolvedName);
    assert_eq!(
        diagnostics[0].message,
        "`Thing` is not visible from this file"
    );
    assert!(diagnostics[0].help.as_deref().unwrap().contains("b.frit"));
}

#[test]
fn a_namespace_can_span_files() {
    let main =
        "import \"./more.frit\"\nnamespace A\nevent E { from: client, data: (item: Item) }\n";
    let more = "namespace A\nstruct Item { id: u8 }\n";
    assert_eq!(
        codes_of_files(&[("main.frit", main), ("more.frit", more)]),
        []
    );

    let clash = "namespace A\nstruct E { id: u8 }\n";
    assert_eq!(
        codes_of_files(&[("main.frit", main), ("more.frit", clash)]),
        [
            Code::DuplicateDeclaration,
            Code::UnresolvedName,
            Code::UnusedImport
        ]
    );
}

#[test]
fn unresolved_names() {
    assert_eq!(
        codes(&with_event("struct S { a: Missing }")),
        [Code::UnresolvedName]
    );
    assert_eq!(
        codes(&with_event("struct S { a: Other.Thing }")),
        [Code::UnresolvedName]
    );
    assert_eq!(codes(&with_event("struct S { a: Ping }")), [Code::NotAType]);
    assert_eq!(
        codes(&with_event("struct S { a: A.u8 }")),
        [Code::UnresolvedName]
    );
}

#[test]
fn unused_imports_warn() {
    let main = "import \"./types.frit\"\nimport \"./events.frit\"\nimport \"./all.frit\"\nnamespace Main\nevent E { from: client }\n";
    let types = "namespace Types\nstruct Unused { id: u8 }\n";
    let events = "namespace Events\nevent Other { from: server }\n";
    let all = "import \"./events.frit\"\n";
    let (schema, diagnostics) = resolve_files(&[
        ("main.frit", main),
        ("types.frit", types),
        ("events.frit", events),
        ("all.frit", all),
    ]);
    assert!(schema.is_some());
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, Code::UnusedImport);
    assert!(diagnostics[0].message.contains("./types.frit"));
}

#[test]
fn a_schema_without_messages_warns() {
    assert_eq!(
        codes("namespace A\nstruct S { a: u8 }\n"),
        [Code::NoMessages]
    );
    assert_eq!(codes(""), [Code::NoMessages]);
}

#[test]
fn name_rules() {
    assert_eq!(
        codes("namespace a\nevent E { from: client }"),
        [Code::NameCase]
    );
    assert_eq!(
        codes("namespace Start\nevent E { from: client }"),
        [Code::ReservedName]
    );
    for name in ["Parent", "Name", "WaitForChild", "Changed"] {
        assert_eq!(
            codes(&format!("namespace {name}\nevent E {{ from: client }}")),
            [Code::ReservedName],
            "{name}"
        );
    }
    assert_eq!(codes(&with_event("struct s { a: u8 }")), [Code::NameCase]);
    assert_eq!(
        codes(&with_event("struct Vector3 { a: u8 }")),
        [Code::ReservedName]
    );
    assert_eq!(codes(&with_event("type u8 = u16")), [Code::ReservedName]);
    assert_eq!(
        codes("namespace A\nevent Fire { from: client }"),
        [Code::ReservedName]
    );
    assert_eq!(
        codes(&with_event("struct S { end: u8 }")),
        [Code::ReservedName]
    );
    assert_eq!(codes(&with_event("enum E { nil }")), [Code::ReservedName]);
    assert_eq!(
        codes(&with_event("union U { V { kind: u8 } }")),
        [Code::ReservedName]
    );
    assert_eq!(
        codes("namespace A\nevent E { from: client, data: (player: u8, while: u8) }"),
        [Code::ReservedName]
    );
    assert_eq!(
        codes(&with_event("struct Item { a: u8 }\nstruct ITEM { a: u8 }")),
        [Code::CaseCollision]
    );
    assert_eq!(
        codes(&with_event("struct S { a: u8, a: u16 }")),
        [Code::DuplicateMember]
    );
    assert_eq!(
        codes(&with_event("enum E { X, X }")),
        [Code::DuplicateMember]
    );
    assert_eq!(
        codes(&with_event("union U { X, X { a: u8 } }")),
        [Code::DuplicateMember]
    );
    assert_eq!(
        codes("namespace A\nevent E { from: client, data: (a: u8, a: u8) }"),
        [Code::DuplicateMember]
    );

    let other = "namespace inventory\nevent F { from: client }\n";
    let main = "import \"./other.frit\"\nnamespace Inventory\nevent E { from: client }\n";
    assert_eq!(
        codes_of_files(&[("main.frit", main), ("other.frit", other)]),
        [Code::NameCase, Code::CaseCollision]
    );
}

#[test]
fn constraint_rules() {
    for declaration in [
        "struct S { a: bool(0..1) }",
        "struct S { a: Vector3(0..1) }",
        "struct T { a: u8 }\nstruct S { a: T(1..2) }",
        "type T = u8\nstruct S { a: T(1..2) }",
    ] {
        assert_eq!(
            codes(&with_event(declaration)),
            [Code::InvalidConstraint],
            "{declaration}"
        );
    }
    for declaration in [
        "struct S { a: u8(35) }",
        "struct S { a: u8(-1..35) }",
        "struct S { a: u8(0..256) }",
        "struct S { a: u8(0.5..2) }",
        "struct S { a: i8(5..4) }",
        "struct S { a: f32(1) }",
        "struct S { a: f32(2..1) }",
        "struct S { a: f32(0..340282356779733661637539395458142568448.0) }",
    ] {
        assert_eq!(
            codes(&with_event(declaration)),
            [Code::InvalidRange],
            "{declaration}"
        );
    }
    for declaration in [
        "struct S { a: string(4.0) }",
        "struct S { a: string(4..) }",
        "struct S { a: string(0) }",
        "struct S { a: string(0..0) }",
        "struct S { a: string(5..4) }",
        "struct S { a: string(65536) }",
        "struct S { a: string(-1..4) }",
        "struct S { a: bytes }",
        "struct S { a: u8[0] }",
        "struct S { a: u8[2..] }",
        "struct S { a: u8[1.5] }",
        "struct S { a: u8[70000] }",
    ] {
        assert_eq!(
            codes(&with_event(declaration)),
            [Code::InvalidLength],
            "{declaration}"
        );
    }
    // The largest single-precision value is a valid end, and it rounds to itself.
    assert_eq!(
        codes(&with_event(
            "struct S { a: f32(0..340282346638528859811704183484516925440.0) }"
        )),
        []
    );
}

#[test]
fn optional_rules() {
    assert_eq!(
        codes(&with_event("struct S { a: u8?? }")),
        [Code::InvalidOptional]
    );
    assert_eq!(
        codes(&with_event("struct S { a: u8?[4] }")),
        [Code::InvalidOptional]
    );
    // An alias does not hide the optional.
    assert_eq!(
        codes(&with_event("type M = u8?\nstruct S { a: M? }")),
        [Code::InvalidOptional]
    );
    assert_eq!(
        codes(&with_event("type M = u8?\nstruct S { a: M[4] }")),
        [Code::InvalidOptional]
    );
    assert_eq!(codes(&with_event("type M = u8?\nstruct S { a: M }")), []);
    assert_eq!(codes(&with_event("struct S { a: u8[4][2]? }")), []);
}

#[test]
fn empty_and_oversized_declarations() {
    assert_eq!(codes(&with_event("struct S {}")), [Code::EmptyDeclaration]);
    assert_eq!(codes(&with_event("enum E {}")), [Code::EmptyDeclaration]);
    assert_eq!(codes(&with_event("union U {}")), [Code::EmptyDeclaration]);
    assert_eq!(
        codes(&with_event("union U { V {} }")),
        [Code::EmptyDeclaration]
    );

    let variants: Vec<String> = (0..257).map(|index| format!("V{index}")).collect();
    assert_eq!(
        codes(&with_event(&format!(
            "enum E {{ {} }}",
            variants.join(", ")
        ))),
        [Code::TooManyVariants]
    );
    assert_eq!(
        codes(&with_event(&format!(
            "enum E {{ {} }}",
            variants[..256].join(", ")
        ))),
        []
    );

    let fields: Vec<String> = (0..129).map(|index| format!("f{index}: u8")).collect();
    let (most, over) = (fields[..128].join(", "), fields.join(", "));
    assert_eq!(codes(&with_event(&format!("struct S {{ {most} }}"))), []);
    assert_eq!(
        codes(&with_event(&format!("struct S {{ {over} }}"))),
        [Code::TooManyFields]
    );
    assert_eq!(
        codes(&with_event(&format!("union U {{ V {{ {most} }} }}"))),
        []
    );
    assert_eq!(
        codes(&with_event(&format!("union U {{ V {{ {over} }} }}"))),
        [Code::TooManyFields]
    );
}

#[test]
fn recursion() {
    assert_eq!(
        codes(&with_event("struct S { next: S? }")),
        [Code::RecursiveType]
    );
    assert_eq!(
        codes(&with_event(
            "struct A { b: B[0..4] }\nunion B { Leaf, Node { a: A } }"
        )),
        [Code::RecursiveType]
    );
    assert_eq!(
        codes(&with_event("type A = B\ntype B = A[2]")),
        [Code::RecursiveType]
    );
    assert_eq!(codes(&with_event("type A = A")), [Code::RecursiveType]);
    // Through an alias, the cycle is between the struct and itself.
    assert_eq!(
        codes(&with_event("type Next = S?\nstruct S { next: Next }")),
        [Code::RecursiveType]
    );

    let (_, diagnostics) = resolve_files(&[(
        "main.frit",
        &with_event("struct A { b: B }\nstruct B { c: C }\nstruct C { a: A }"),
    )]);
    assert_eq!(
        diagnostics[0].message,
        "type `A` contains itself: A -> B -> C -> A"
    );
}

#[test]
fn nesting_depth() {
    // Each struct is one level, so 32 of them in a chain is the limit.
    let chain = |count: usize| {
        let mut declarations = String::from("struct S0 { leaf: u8 }\n");
        for index in 1..count {
            declarations.push_str(&format!("struct S{index} {{ inner: S{} }}\n", index - 1));
        }
        with_event(&declarations)
    };
    assert_eq!(codes(&chain(32)), []);
    assert_eq!(codes(&chain(33)), [Code::NestingTooDeep]);
    // Only the innermost offender is reported, however long the chain.
    assert_eq!(codes(&chain(40)), [Code::NestingTooDeep]);

    let wrapped =
        |count: usize| with_event(&format!("struct S {{ a: u8{} }}", "[1]".repeat(count)));
    assert_eq!(codes(&wrapped(31)), []);
    assert_eq!(codes(&wrapped(32)), [Code::NestingTooDeep]);

    // An argument counts the levels above the type it names.
    let argument = format!(
        "{}event Deep {{ from: client, data: (value: S31?) }}\n",
        chain(32)
    );
    assert_eq!(codes(&argument), [Code::NestingTooDeep]);
}

#[test]
fn long_chains_do_not_overflow_the_stack() {
    let mut declarations = String::from("struct S0 { leaf: u8 }\ntype T0 = u8\n");
    for index in 1..20_000 {
        declarations.push_str(&format!("struct S{index} {{ inner: S{} }}\n", index - 1));
        declarations.push_str(&format!("type T{index} = T{}\n", index - 1));
    }
    assert_eq!(codes(&with_event(&declarations)), [Code::NestingTooDeep]);
}

#[test]
fn namespaces_cannot_depend_on_each_other() {
    let main = "import \"./a.frit\"\nimport \"./b.frit\"\nnamespace Main\nevent E { from: client, data: (a: A.Item, b: B.Thing) }\n";
    let a = "import \"./b.frit\"\nnamespace A\nstruct Item { thing: B.Thing }\n";
    let b =
        "import \"./a.frit\"\nnamespace B\nstruct Thing { id: u8 }\ntype Items = A.Item[1..4]\n";
    // The files import each other, which the loader rejects first, so the cycle between
    // namespaces is built from one file per namespace plus a shared one.
    let b_types = "namespace B\nstruct Thing { id: u8 }\n";
    let b_more = "import \"./a.frit\"\nnamespace B\ntype Items = A.Item[1..4]\n";
    let _ = b;
    let main_split = "import \"./a.frit\"\nimport \"./b.frit\"\nimport \"./b_more.frit\"\nnamespace Main\nevent E { from: client, data: (a: A.Item, b: B.Thing, c: B.Items) }\n";
    let (schema, diagnostics) = resolve_files(&[
        ("main.frit", main_split),
        ("a.frit", a),
        ("b.frit", b_types),
        ("b_more.frit", b_more),
    ]);
    assert!(schema.is_none());
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, Code::NamespaceCycle);
    assert_eq!(
        diagnostics[0].message,
        "the types of these namespaces depend on each other: A -> B -> A"
    );

    // Arguments may use any namespace, and one direction is fine.
    assert_eq!(
        codes_of_files(&[("main.frit", main), ("a.frit", a), ("b.frit", b_types)]),
        []
    );
}

#[test]
fn message_rules() {
    assert_eq!(
        codes("namespace A\nrequest Get { from: client, returns: u8 }"),
        []
    );
    assert_eq!(
        codes("namespace A\nrequest Get { from: server, returns: u8 }"),
        [Code::InvalidRequest]
    );
    assert_eq!(
        codes("namespace A\nrequest Get { from: client, delivery: unreliable }"),
        [Code::InvalidRequest]
    );
    assert_eq!(
        codes("namespace A\nrequest Get { from: client, timeout: 0ms }"),
        [Code::InvalidRequest]
    );
    assert_eq!(
        codes("namespace A\nrequest Get { from: client, timeout: 601s }"),
        [Code::InvalidRequest]
    );
    assert_eq!(
        codes("namespace A\nrequest Get { from: client, timeout: 600s }"),
        []
    );
    assert_eq!(
        codes("namespace A\nevent E { from: client, returns: u8 }"),
        [Code::PropertyNotAllowed]
    );
    assert_eq!(
        codes("namespace A\nevent E { from: client, timeout: 5s }"),
        [Code::PropertyNotAllowed]
    );
    assert_eq!(
        codes("namespace A\nevent E { from: client, rate: 0/s }"),
        [Code::InvalidRate]
    );
    assert_eq!(
        codes("namespace A\nevent E { from: client, rate: 10001/s }"),
        [Code::InvalidRate]
    );
    assert_eq!(
        codes("namespace A\nevent E { from: server, rate: 5/s }"),
        [Code::InvalidRate]
    );
    assert_eq!(
        codes("namespace A\nevent E { from: client, rate: 10000/min }"),
        []
    );
    for (rate, accepted) in [
        ("6/5s", true),
        ("1/1500ms", true),
        ("1/3600s", true),
        ("1/1s", true),
        ("5/999ms", false),
        ("5/0s", false),
        ("1/3601s", false),
    ] {
        let found = codes(&format!(
            "namespace A\nevent E {{ from: client, rate: {rate} }}"
        ));
        let expected: &[Code] = if accepted { &[] } else { &[Code::InvalidRate] };
        assert_eq!(found, expected, "{rate}");
    }
    let schema = schema_of("namespace A\nevent E { from: client, rate: 6/5s }");
    let rate = schema.messages[0].rate.unwrap();
    assert_eq!((rate.count, rate.period_ms), (6, 5_000));

    assert_eq!(
        codes("namespace A\nevent E { from: server, batch: true }"),
        [Code::PropertyNotAllowed]
    );
    assert_eq!(
        codes("namespace A\nevent E { from: server, delivery: reliable, batch: false }"),
        [Code::PropertyNotAllowed]
    );
    let schema = schema_of(
        "namespace A
        event Held { from: server, batch: true, delivery: unreliable }
        event Sent { from: server, delivery: unreliable }
        event Off { from: client, delivery: unreliable, batch: false }",
    );
    let batched: Vec<bool> = schema
        .messages
        .iter()
        .map(|message| message.batch)
        .collect();
    assert_eq!(batched, [true, false, false]);

    let arguments = |count: usize| {
        let list: Vec<String> = (0..count).map(|index| format!("a{index}: u8")).collect();
        format!(
            "namespace A\nevent E {{ from: client, data: ({}) }}",
            list.join(", ")
        )
    };
    assert_eq!(codes(&arguments(16)), []);
    assert_eq!(codes(&arguments(17)), [Code::TooManyArguments]);
}

#[test]
fn maps_and_sets_resolve() {
    let schema = schema_of(&with_event(
        "enum Mode { Off, On }\ntype Key = Mode\ntype Names = map<u16, string(8)>(..32)\ntype Modes = set<Key>(1..2)\ntype Rows = map<string(4), u8[2]>(3)\ntype Same = Rows\nstruct S { a: Names, b: Modes, c: Same[2]?, map: u8, set: u8 }",
    ));
    let kind = |name: &str| {
        let def = schema.types.iter().find(|def| def.name == name);
        def.expect("a declared type").kind.clone()
    };
    let TypeKind::Map { entry, min, max } = kind("Names") else {
        panic!("a map");
    };
    assert_eq!((min, max), (0, 32));
    assert_eq!(entry[0].name, "key");
    assert_eq!(entry[1].ty, Type::String { min: 0, max: 8 });
    let TypeKind::Map { entry, min, max } = kind("Modes") else {
        panic!("a set");
    };
    assert_eq!((min, max, entry.len()), (1, 2, 1));
    assert!(matches!(entry[0].ty, Type::Named(_)));
    assert!(matches!(kind("Rows"), TypeKind::Map { min: 0, max: 3, .. }));

    // A plain alias of a map is the map, and the words are free as field names.
    let Type::Optional(inner) = field_type(&schema, "S", "c") else {
        panic!("an optional");
    };
    let Type::Array { element, .. } = *inner else {
        panic!("an array");
    };
    let Type::Named(id) = *element else {
        panic!("a declared type");
    };
    assert_eq!(schema.type_def(id).name, "Rows");
}

#[test]
fn instance_references() {
    let schema = schema_of(&with_event(
        "struct S { any: Instance?, part: Instance<BasePart>? }",
    ));
    assert_eq!(
        field_type(&schema, "S", "any"),
        Type::Optional(Box::new(Type::Instance { class: None }))
    );
    assert_eq!(
        field_type(&schema, "S", "part"),
        Type::Optional(Box::new(Type::Instance {
            class: Some("BasePart".to_owned())
        }))
    );

    let field = |ty: &str| codes(&with_event(&format!("struct S {{ a: {ty} }}")));
    assert_eq!(field("Instance"), [Code::RequiredReference]);
    assert_eq!(field("Instance<Part>"), [Code::RequiredReference]);
    assert_eq!(field("Instance[2]"), [Code::RequiredReference]);
    assert_eq!(field("Instance?[2]"), [Code::InvalidOptional]);
    assert_eq!(field("Instance(3)?"), [Code::InvalidConstraint]);
    for argument in [
        "u8",
        "part",
        "Part, Model",
        "Other.Part",
        "Part?",
        "Part<u8>",
    ] {
        assert_eq!(
            field(&format!("Instance<{argument}>?")),
            [Code::InvalidTypeArguments],
            "{argument}"
        );
    }
    assert_eq!(
        codes(&with_event("struct Instance { a: u8 }")),
        [Code::ReservedName]
    );
    assert_eq!(
        codes(&with_event(
            "struct Part { a: u8 }\nstruct S { a: Instance<Part>? }"
        )),
        [Code::ClassNameTaken]
    );
    for declarations in [
        "type Part = u16\nstruct S { a: Instance<Part>? }",
        "struct Part { a: u8 }\ntype Seat = Instance<Part>?",
        "type Part = u16\ntype Seat = Instance<Part>?",
    ] {
        assert_eq!(
            codes(&with_event(declarations)),
            [Code::ClassNameTaken],
            "{declarations}"
        );
    }

    let unreliable = |data: &str| {
        codes(&format!(
            "namespace A\nstruct S {{ a: Instance? }}\nunion U {{ One {{ s: S[..2] }}, Two }}\nevent E {{ from: server, delivery: unreliable, data: ({data}) }}"
        ))
    };
    assert_eq!(unreliable("a: Instance?"), [Code::UnreliableReference]);
    assert_eq!(unreliable("a: U?"), [Code::UnreliableReference]);
    assert_eq!(unreliable("a: u8"), []);
}

#[test]
fn map_and_set_rules() {
    let declared = |target: &str| {
        codes(&with_event(&format!(
            "struct T {{ x: u8 }}\ntype M = {target}\nstruct S {{ a: M }}"
        )))
    };
    assert_eq!(declared("map<u8>(..4)"), [Code::InvalidTypeArguments]);
    assert_eq!(declared("set<u8, u8>(..4)"), [Code::InvalidTypeArguments]);
    assert_eq!(declared("map(..4)"), [Code::InvalidTypeArguments]);
    assert_eq!(declared("u8<u8>"), [Code::InvalidTypeArguments]);
    assert_eq!(declared("T<u8>"), [Code::InvalidTypeArguments]);
    assert_eq!(declared("map<u8, u8>"), [Code::InvalidLength]);
    assert_eq!(declared("set<u8>(0)"), [Code::InvalidLength]);
    assert_eq!(declared("set<u8>(4..2)"), [Code::InvalidLength]);
    for key in ["f32", "bool", "T", "u8[2]", "u8?", "Vector3", "bytes(4)"] {
        assert_eq!(
            declared(&format!("set<{key}>(..4)")),
            [Code::InvalidKey],
            "{key}"
        );
        assert_eq!(
            declared(&format!("map<{key}, u8>(..4)")),
            [Code::InvalidKey],
            "{key}"
        );
    }
    assert_eq!(declared("map<u8, u8?>(..4)"), [Code::InvalidOptional]);
    assert_eq!(declared("map<u8, T>(..4)"), []);

    // One has to be declared: it cannot be written where a type is used.
    for used in [
        "map<u8, u8>(..4)",
        "set<u8>(..4)",
        "set<u8>(..4)?",
        "set<u8>(..4)[2]",
    ] {
        assert_eq!(
            codes(&with_event(&format!("struct S {{ a: {used} }}"))),
            [Code::UnnamedCollection],
            "{used}"
        );
    }
    assert_eq!(declared("set<u8>(..4)?"), [Code::UnnamedCollection]);
    assert_eq!(
        declared("map<u8, set<u8>(..2)>(..4)"),
        [Code::UnnamedCollection]
    );
    assert_eq!(
        declared("set<set<u8>(..2)>(..4)"),
        [Code::UnnamedCollection]
    );
    assert_eq!(
        codes(&with_event(
            "type A = set<u8>(..2)\ntype B = set<A>(..2)\nstruct S { a: B }"
        )),
        [Code::InvalidKey]
    );

    assert_eq!(
        codes(&with_event("type M = map<u8, S>(..4)\nstruct S { a: M }")),
        [Code::RecursiveType]
    );
    assert_eq!(
        codes(&with_event("type M = map<u8, M>(..4)\nstruct S { a: M }")),
        [Code::RecursiveType]
    );
    assert_eq!(
        codes("namespace A\nevent Ping { from: client }\nstruct map { a: u8 }"),
        [Code::ReservedName]
    );
}

#[test]
fn maps_count_as_a_level_of_nesting() {
    let nested = |levels: usize| {
        let mut text = "type M0 = map<u8, u8>(..1)\n".to_owned();
        for level in 1..levels {
            text.push_str(&format!("type M{level} = map<u8, M{}>(..1)\n", level - 1));
        }
        text.push_str(&format!("struct S {{ a: M{} }}", levels - 1));
        codes(&with_event(&text))
    };
    assert_eq!(nested(31), []);
    assert_eq!(nested(32), [Code::NestingTooDeep]);
}

#[test]
fn what_a_request_returns_has_the_limits_of_an_argument() {
    let deep = |levels: usize, returns: &str| {
        let mut text = String::from("namespace A\nstruct S1 { a: u8 }\n");
        for level in 2..=levels {
            text.push_str(&format!("struct S{level} {{ a: S{} }}\n", level - 1));
        }
        let returns = returns.replace('T', &format!("S{levels}"));
        text.push_str(&format!(
            "request Get {{ from: client, returns: {returns} }}\n"
        ));
        codes(&text)
    };
    for returns in ["T?", "(a: T?)"] {
        assert_eq!(deep(31, returns), [], "{returns}");
        assert_eq!(deep(32, returns), [Code::NestingTooDeep], "{returns}");
    }

    let wide = |count: usize| {
        let fields: Vec<String> = (0..count).map(|index| format!("f{index}: u8")).collect();
        codes(&format!(
            "namespace A\nrequest Get {{ from: client, returns: ({}) }}\n",
            fields.join(", ")
        ))
    };
    assert_eq!(wide(128), []);
    assert_eq!(wide(129), [Code::TooManyFields]);

    let spread = |others: usize, returns: &str| {
        let mut main = String::new();
        let mut files = Vec::new();
        let mut requests = String::new();
        for index in 0..others {
            main.push_str(&format!("import \"./n{index}.frit\"\n"));
            files.push((
                format!("n{index}.frit"),
                format!("namespace N{index}\nstruct T {{ a: u8 }}\n"),
            ));
            let returns = returns.replace('T', &format!("N{index}.T"));
            requests.push_str(&format!(
                "request R{index} {{ from: client, returns: {returns} }}\n"
            ));
        }
        files.insert(
            0,
            (
                "main.frit".to_owned(),
                format!("{main}namespace A\n{requests}"),
            ),
        );
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        codes_of_files(&files)
    };
    for returns in ["T", "(a: T[2])"] {
        assert_eq!(spread(96, returns), [], "{returns}");
        assert_eq!(spread(97, returns), [Code::TooManyNamespaces], "{returns}");
    }
}
