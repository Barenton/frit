use super::*;

#[test]
fn calls_break_one_argument_per_line() {
    let mut code = Code::new();
    code.indent();
    code.call("", "wire.Fail", &[]);
    code.call("local x = ", "f", &["a", "b"]);
    let long = "a".repeat(60);
    code.call("", "wire.Invalid", &[&long, &long]);
    assert_eq!(
        code.finish(),
        format!(
            "\twire.Fail()\n\tlocal x = f(a, b)\n\twire.Invalid(\n\t\t{long},\n\t\t{long}\n\t)\n"
        )
    );
}

#[test]
fn a_line_of_exactly_the_width_fits() {
    let mut code = Code::new();
    let fits = "a".repeat(LINE_WIDTH - "f()".len());
    code.call("", "f", &[&fits]);
    let over = "a".repeat(LINE_WIDTH - "f()".len() + 1);
    code.call("", "f", &[&over]);
    assert_eq!(code.finish(), format!("f({fits})\nf(\n\t{over}\n)\n"));
}

#[test]
fn conditions_hang_under_the_keyword() {
    let mut code = Code::new();
    let long = "a".repeat(60);
    code.if_any(&[long.clone(), long.clone()]);
    code.line("x()");
    code.close("end");
    code.if_any(&["b".to_owned()]);
    code.close("end");
    assert_eq!(
        code.finish(),
        format!("if\n\t{long}\n\tor {long}\nthen\n\tx()\nend\nif b then\nend\n")
    );
}

#[test]
fn an_assigned_call_moves_down_before_its_arguments_break() {
    let mut code = Code::new();
    let argument = "a".repeat(70);
    code.call("local someValue, offset = ", "reader", &[&argument, "b"]);
    let head = "h".repeat(90);
    code.call("local someValue = ", &head, &[&argument, "b"]);
    assert_eq!(
        code.finish(),
        format!(
            "local someValue, offset =\n\treader({argument}, b)\n\
             local someValue =\n\t{head}(\n\t\t{argument},\n\t\tb\n\t)\n"
        )
    );
}

fn header(name_length: usize, parameters: &[&str], returns: &str) -> String {
    let mut code = Code::new();
    let parameters: Vec<String> = parameters.iter().map(|&text| text.to_owned()).collect();
    code.function(
        &format!("local function {}", "f".repeat(name_length)),
        &parameters,
        returns,
    );
    code.finish().replace(&"f".repeat(name_length), "f")
}

// The expectations are what StyLua 2.6 does with the same headers.
#[test]
fn long_headers_break_the_way_stylua_breaks_them() {
    let three = ["b: buffer", "offset: number", "limit: number"];
    let broken = "local function f(\n\tb: buffer,\n\toffset: number,\n\tlimit: number\n";
    let tuple = format!("({}, {})", "A".repeat(20), "B".repeat(20));
    let types = format!("\t{},\n\t{}\n)\n", "A".repeat(20), "B".repeat(20));

    assert_eq!(
        header(10, &three, "number"),
        "local function f(b: buffer, offset: number, limit: number): number\n"
    );
    assert_eq!(header(60, &three, "number"), format!("{broken}): number\n"));
    // `local function f: (A, B)` is 98 columns with a name of 39 characters.
    assert_eq!(header(39, &three, &tuple), format!("{broken}): {tuple}\n"));
    assert_eq!(header(40, &three, &tuple), format!("{broken}): (\n{types}"));
    assert_eq!(
        header(40, &["b: buffer"], &tuple),
        format!("local function f(b: buffer): (\n{types}")
    );
    // One parameter stays beside the name while `local function f(b: buffer)` is under
    // 100 columns, which it is with a name of 73 characters.
    assert_eq!(
        header(73, &["b: buffer"], &tuple),
        format!("local function f(b: buffer): (\n{types}")
    );
    assert_eq!(
        header(74, &["b: buffer"], &tuple),
        format!("local function f(\n\tb: buffer\n): (\n{types}")
    );
    assert_eq!(
        header(60, &[], &tuple),
        format!("local function f(): (\n{types}")
    );
    // 101 columns, with nothing StyLua would break.
    assert_eq!(
        header(38, &[], &tuple),
        format!("local function f(): {tuple}\n")
    );
}

fn listener_header(head_width: usize, callback_parameters: &[&str]) -> String {
    let mut code = Code::new();
    let name = "f".repeat(head_width - "local function ".len());
    let parameters: Vec<String> = callback_parameters
        .iter()
        .map(|&text| text.to_owned())
        .collect();
    code.function_taking_callback(
        &format!("local function {name}"),
        "listener",
        &parameters,
        "() -> ()",
    );
    code.finish().replace(&name, "f")
}

// The widths on each side of a change are the ones where StyLua 2.6 changes too.
#[test]
fn listener_headers_break_the_way_stylua_breaks_them() {
    let two = ["player: Player", "amount: number"];
    let one_line = "local function f(listener: (player: Player, amount: number) -> ()): () -> ()\n";
    let own_line =
        "local function f(\n\tlistener: (player: Player, amount: number) -> ()\n): () -> ()\n";
    let nested = "local function f(\n\tlistener: (\n\t\tplayer: Player,\n\t\tamount: number\n\t) -> ()\n): () -> ()\n";
    let hugged =
        "local function f(listener: (\n\tplayer: Player,\n\tamount: number\n) -> ()): () -> ()\n";
    assert_eq!(listener_header(40, &two), one_line);
    assert_eq!(listener_header(41, &two), own_line);
    assert_eq!(listener_header(56, &two), own_line);
    // StyLua rewrites each of the two layouts into the other at this width.
    assert_eq!(
        listener_header(57, &two),
        format!("-- stylua: ignore\n{nested}")
    );
    assert_eq!(listener_header(58, &two), hugged);
    assert_eq!(listener_header(73, &two), hugged);
    assert_eq!(listener_header(74, &two), nested);

    let one = ["amount: SomeLongTypeName"];
    let nested_one =
        "local function f(\n\tlistener: (\n\t\tamount: SomeLongTypeName\n\t) -> ()\n): () -> ()\n";
    assert_eq!(listener_header(63, &one), nested_one);
    assert_eq!(
        listener_header(64, &one),
        format!("-- stylua: ignore\n{nested_one}")
    );
    assert!(listener_header(65, &one).starts_with("local function f(listener: (\n"));

    let wide = [
        "player: Player",
        "amount: number",
        "another: SomeLongTypeName",
        "more: string",
    ];
    assert!(listener_header(16, &wide).starts_with("local function f(listener: (\n"));
    assert_eq!(
        listener_header(70, &[]),
        "local function f(listener: () -> ()): () -> ()\n"
    );
    assert_eq!(
        listener_header(71, &[]),
        "local function f(\n\tlistener: () -> ()\n): () -> ()\n"
    );
}

#[test]
fn long_returns_and_tables() {
    let mut code = Code::new();
    code.returns(&["offset".to_owned(), "a".repeat(60), "b".repeat(60)]);
    let declaration = format!("local {}: {{ {} }} = {{", "N".repeat(40), "T".repeat(60));
    code.table(&declaration, &["\"One\"".to_owned()], "}");
    code.table("local NAMES = {", &["\"One\"".to_owned()], "}");
    assert_eq!(
        code.finish(),
        format!(
            "return offset,\n\t{},\n\t{}\n{} =\n\t{{\n\t\t\"One\",\n\t}}\n\
             local NAMES = {{\n\t\"One\",\n}}\n",
            "a".repeat(60),
            "b".repeat(60),
            declaration.strip_suffix(" = {").unwrap()
        )
    );
}

#[test]
fn names_avoid_keywords_globals_and_each_other() {
    let mut names = Names::new();
    names.reserve("slot");
    assert_eq!(names.fresh("slot"), "slot2");
    assert_eq!(names.fresh("slot"), "slot3");
    assert_eq!(names.fresh("type"), "type2");
    assert_eq!(names.fresh("buffer"), "buffer2");
    assert_eq!(names.fresh("amount"), "amount");
}
