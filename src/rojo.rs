//! The instances Rojo makes of files, by the rules it has when a project adds none.

/// What Rojo takes off a file's name to name its instance. A longer ending comes before the
/// one it ends with. A file called `init` with one of these is its directory's instance.
const DIRECTORY_ENDINGS: [&str; 9] = [
    ".server.luau",
    ".server.lua",
    ".client.luau",
    ".client.lua",
    ".plugin.luau",
    ".plugin.lua",
    ".luau",
    ".lua",
    ".csv",
];

/// The same for files that are never their directory's instance. A project file can name its
/// instance itself, which Frit does not read. Metadata is not an instance, and comes out
/// under a name that no module has, such as `Shop.meta`.
const FILE_ENDINGS: [&str; 12] = [
    ".project.json",
    ".project.jsonc",
    ".model.json",
    ".model.jsonc",
    ".json",
    ".jsonc",
    ".toml",
    ".yaml",
    ".yml",
    ".txt",
    ".rbxm",
    ".rbxmx",
];

/// The path of a file's instance, which is the path of a directory that would have the same
/// one: `out/Shop` for `out/Shop.server.luau`. `None` for a file without an instance of its
/// own: one that Rojo leaves out, or an `init` script, which is its directory's. When a
/// directory has several of those, `init.luau` is the one Rojo takes.
pub fn instance(path: &str) -> Option<&str> {
    let without = |endings: &[&str]| endings.iter().find_map(|ending| path.strip_suffix(ending));
    match without(&DIRECTORY_ENDINGS) {
        Some(instance) => (!instance.ends_with("/init")).then_some(instance),
        None => without(&FILE_ENDINGS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_the_name_rojo_gives_it() {
        for ending in DIRECTORY_ENDINGS.iter().chain(&FILE_ENDINGS) {
            assert_eq!(instance(&format!("out/Shop{ending}")), Some("out/Shop"));
        }
        for path in [
            "out/Shop",
            "out/Shop.md",
            "out/Shop.luau.orig",
            "out/.gitkeep",
        ] {
            assert_eq!(instance(path), None, "{path}");
        }
        assert_eq!(instance("out/Shop.spec.luau"), Some("out/Shop.spec"));
        assert_eq!(instance("out/Shop.meta.json"), Some("out/Shop.meta"));
    }

    #[test]
    fn an_init_script_has_no_instance_of_its_own() {
        for ending in DIRECTORY_ENDINGS {
            assert_eq!(instance(&format!("out/Shop/init{ending}")), None);
        }
        assert_eq!(instance("out/Shop/init.json"), Some("out/Shop/init"));
        assert_eq!(instance("out/Shop/reinit.luau"), Some("out/Shop/reinit"));
    }
}
