//! The test build: the generated modules again, laid out for a Luau runtime outside Roblox.
//!
//! Such a runtime has no instance tree, so a module is required by the path of its file,
//! and it has no engine, so each side's `Link` is the one that carries packets in memory.
//! Everything else is the text of the module it was made from.

use std::collections::BTreeSet;

use super::runtime::{shared_expression, with_header};
use super::OutputFile;
use crate::config::Config;
use crate::fs;

const MEMORY: &str = include_str!("../../runtime/test/Memory.luau");
const SERVER_LINK: &str = include_str!("../../runtime/test/server/Link.luau");
const CLIENT_LINK: &str = include_str!("../../runtime/test/client/Link.luau");

/// The files of the test build under `root`, made from the modules of the three outputs.
pub fn tree(files: &[OutputFile], config: &Config, root: &str) -> Vec<OutputFile> {
    let sides = [
        ("shared", config.shared.as_str()),
        ("server", config.server.as_str()),
        ("client", config.client.as_str()),
    ];
    let located: Vec<(String, &OutputFile)> = files
        .iter()
        .map(|file| (node(&file.path, &sides), file))
        .collect();
    let nodes: BTreeSet<&str> = located.iter().map(|(node, _)| node.as_str()).collect();
    let shared = shared_expression(&config.shared_instance);

    let mut tree: Vec<OutputFile> = located
        .iter()
        .map(|(node, module)| OutputFile {
            path: fs::join(root, &format!("{}.luau", file(node, &nodes))),
            contents: match node.as_str() {
                "server/Link" => with_header(SERVER_LINK),
                "client/Link" => with_header(CLIENT_LINK),
                _ => with_path_requires(&module.contents, node, &nodes, &shared),
            },
        })
        .collect();
    tree.push(OutputFile {
        path: fs::join(root, "Memory.luau"),
        contents: with_header(MEMORY),
    });
    tree
}

/// Where a module is in the tree: its side, then the names below it. A directory's `init`
/// module is the directory, as it is in the place.
fn node(path: &str, sides: &[(&str, &str)]) -> String {
    let (side, rest) = sides
        .iter()
        .find_map(|(side, directory)| {
            let rest = path.strip_prefix(directory)?.strip_prefix('/')?;
            Some((*side, rest))
        })
        .expect("a generated module is in one of the output directories");
    let rest = rest.strip_suffix(".luau").unwrap_or(rest);
    match rest.strip_suffix("init") {
        Some("") => side.to_owned(),
        Some(directory) if directory.ends_with('/') => {
            format!("{side}/{}", directory.trim_end_matches('/'))
        }
        _ => format!("{side}/{rest}"),
    }
}

/// The module with each `require` of an instance turned into one of a path, and without
/// the local that held the shared directory's instance.
fn with_path_requires(text: &str, node: &str, nodes: &BTreeSet<&str>, shared: &str) -> String {
    let (text, alias) = without_shared_local(text, shared);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) = rest.find("require(") {
        let after = &rest[start + "require(".len()..];
        let end = after
            .find(')')
            .expect("a generated require has its closing parenthesis");
        let target = resolve(after[..end].trim(), node, alias.as_deref());
        assert!(
            nodes.contains(target.as_str()),
            "`{node}` requires `{target}`, which is not a generated module"
        );
        out.push_str(&rest[..start]);
        out.push_str(&format!(
            "require(\"{}\")",
            relative(&file(node, nodes), &file(&target, nodes))
        ));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Removes `local name = <the shared directory>` and returns the name. The statement can
/// be on two lines when the instance path is long.
fn without_shared_local(text: &str, shared: &str) -> (String, Option<String>) {
    let Some(at) = text.find(shared) else {
        return (text.to_owned(), None);
    };
    let statement = text[..at]
        .rfind("local ")
        .expect("the path is a local's value");
    let name = text[statement + "local ".len()..at]
        .split_whitespace()
        .next()
        .expect("the local has a name")
        .to_owned();
    let line_end = at + text[at..].find('\n').map_or(text.len() - at, |end| end + 1);
    let mut out = text[..statement].to_owned();
    let after = &text[line_end..];
    // The statement stood alone between two blank lines, and one of them goes with it.
    if out.ends_with("\n\n") && after.starts_with('\n') {
        out.push_str(&after[1..]);
    } else {
        out.push_str(after);
    }
    (out, Some(name))
}

/// The node an instance expression names: `script.Parent.Routes` in a module of the
/// server is `server/Routes`.
fn resolve(expression: &str, node: &str, shared_alias: Option<&str>) -> String {
    let head_end = expression.find(['.', '[']).unwrap_or(expression.len());
    let head = &expression[..head_end];
    let mut path: Vec<&str> = if head == "script" {
        node.split('/').collect()
    } else if Some(head) == shared_alias {
        vec!["shared"]
    } else {
        panic!("`{node}` requires `{expression}`, which starts at neither `script` nor the shared directory");
    };
    let mut rest = &expression[head_end..];
    while !rest.is_empty() {
        let (name, after) = if let Some(quoted) = rest.strip_prefix("[\"") {
            let end = quoted.find("\"]").expect("a bracketed name is closed");
            (&quoted[..end], &quoted[end + 2..])
        } else {
            let dotted = rest.strip_prefix('.').expect("names are joined by dots");
            let end = dotted.find(['.', '[']).unwrap_or(dotted.len());
            (&dotted[..end], &dotted[end..])
        };
        if name == "Parent" {
            path.pop();
        } else {
            path.push(name);
        }
        rest = after;
    }
    path.join("/")
}

/// The file of a node, without its extension. The modules below a module are in a
/// directory named after it with `-modules` added: tools disagree on what a path names
/// when a file and a directory share it, and no name in a schema holds a hyphen.
fn file(node: &str, nodes: &BTreeSet<&str>) -> String {
    let mut path = String::new();
    let mut parent = String::new();
    for (index, segment) in node.split('/').enumerate() {
        if index > 0 {
            if nodes.contains(parent.as_str()) {
                path.push_str("-modules");
            }
            path.push('/');
            parent.push('/');
        }
        path.push_str(segment);
        parent.push_str(segment);
    }
    path
}

/// The path of one file from the directory of another, both without an extension.
fn relative(from: &str, to: &str) -> String {
    let mut directory: Vec<&str> = from.split('/').collect();
    directory.pop();
    let target: Vec<&str> = to.split('/').collect();
    let common = directory
        .iter()
        .zip(&target)
        .take_while(|(a, b)| a == b)
        .count();
    let up = directory.len() - common;
    let below = target[common..].join("/");
    if up == 0 {
        format!("./{below}")
    } else {
        format!("{}{below}", "../".repeat(up))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_are_placed_by_their_instance() {
        let sides = [("shared", "out/shared"), ("server", "src/server/net")];
        let at = |path: &str| node(path, &sides);
        assert_eq!(at("out/shared/Runtime/Wire.luau"), "shared/Runtime/Wire");
        assert_eq!(at("src/server/net/init.luau"), "server");
        assert_eq!(at("src/server/net/Routes/init.luau"), "server/Routes");
        assert_eq!(at("src/server/net/Reinit.luau"), "server/Reinit");

        let nodes = BTreeSet::from(["server", "server/Routes", "server/Routes/Part1"]);
        assert_eq!(file("server", &nodes), "server");
        assert_eq!(file("shared/Protocol", &nodes), "shared/Protocol");
        assert_eq!(
            file("server/Routes/Part1", &nodes),
            "server-modules/Routes-modules/Part1"
        );
    }

    #[test]
    fn instance_paths_become_file_paths() {
        let between = |from: &str, to: &str| relative(from, to);
        assert_eq!(
            between("server", "server-modules/Link"),
            "./server-modules/Link"
        );
        assert_eq!(
            between("server-modules/Transport", "server-modules/Link"),
            "./Link"
        );
        assert_eq!(
            between("server-modules/Game", "shared/Runtime/Wire"),
            "../shared/Runtime/Wire"
        );
        assert_eq!(
            between("shared/Codecs/Game", "shared/Runtime/Wire"),
            "../Runtime/Wire"
        );

        let named = |expression: &str, node: &str| resolve(expression, node, Some("Shared"));
        assert_eq!(
            named("script.Parent.Routes", "server/Game"),
            "server/Routes"
        );
        assert_eq!(
            named("script.Part1", "shared/Protocol"),
            "shared/Protocol/Part1"
        );
        assert_eq!(
            named("Shared.Runtime.Wire", "server/Transport"),
            "shared/Runtime/Wire"
        );
        assert_eq!(named("Shared[\"2d\"].Wire", "client"), "shared/2d/Wire");
    }

    #[test]
    fn a_module_is_rewritten_whole() {
        let shared = "game:GetService(\"ReplicatedStorage\").Net";
        let text = format!(
            "-- Top.\n\nlocal Shared = {shared}\n\nlocal Wire = require(Shared.Runtime.Wire)\nlocal Routes = require(\n\tscript.Parent.Routes\n)\n"
        );
        let nodes = BTreeSet::from(["shared/Runtime/Wire", "server/Routes", "server"]);
        assert_eq!(
            with_path_requires(&text, "server/Transport", &nodes, shared),
            "-- Top.\n\nlocal Wire = require(\"../shared/Runtime/Wire\")\nlocal Routes = require(\"./Routes\")\n"
        );
        assert_eq!(
            with_path_requires("return require(script.Routes)\n", "server", &nodes, shared),
            "return require(\"./server-modules/Routes\")\n"
        );
    }
}
