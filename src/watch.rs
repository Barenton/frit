//! What `frit build --watch` looks at between builds.

use std::collections::BTreeMap;

use crate::config;
use crate::fs::FileSystem;
use crate::loader;
use crate::source::Sources;

/// The contents of each watched file, or `None` for one that cannot be read.
pub type Snapshot = BTreeMap<String, Option<Vec<u8>>>;

/// The files a build reads: the configuration, the lockfile and every schema file the
/// entry file reaches. A file an import names is included even when it does not exist, so
/// that creating it starts a build.
pub fn inputs(fs: &dyn FileSystem, config_path: &str) -> Vec<String> {
    let mut paths = vec![config_path.to_owned()];
    let text = fs
        .read(config_path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok());
    if let Some(Ok(config)) = text.map(|text| config::parse(&text, config_path)) {
        paths.push(config.lockfile.clone());
        let loaded = loader::load(fs, &config.entry, &mut Sources::default(), &mut Vec::new());
        paths.extend(loaded.attempted);
    }
    paths.sort();
    paths.dedup();
    paths
}

/// Whether a file both snapshots hold differs between them, leaving out the lockfile,
/// which the build between them writes.
pub fn saved_during(
    before: &Snapshot,
    after: &Snapshot,
    fs: &dyn FileSystem,
    config_path: &str,
) -> bool {
    let lockfile = fs
        .read(config_path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| config::parse(&text, config_path).ok())
        .map(|config| config.lockfile);
    before.iter().any(|(path, contents)| {
        Some(path) != lockfile.as_ref() && after.get(path).is_some_and(|later| later != contents)
    })
}

pub fn snapshot(fs: &dyn FileSystem, paths: &[String]) -> Snapshot {
    paths
        .iter()
        .map(|path| (path.clone(), fs.read(path).ok()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::MemoryFileSystem;

    #[test]
    fn a_save_during_a_build_is_seen_and_the_lockfile_is_not() {
        let config = "entry = \"net/main.frit\"\n\n[output]\nshared = \"out/shared\"\nserver = \"out/server\"\nclient = \"out/client\"\nshared_instance = \"ReplicatedStorage.Shared.network\"\n";
        let fs = MemoryFileSystem::new()
            .with("frit.toml", config)
            .with("net/main.frit", "namespace Game\n");
        let paths = inputs(&fs, "frit.toml");
        let before = snapshot(&fs, &paths);

        fs.write("net/frit.lock", b"version = 1\n").unwrap();
        let after = snapshot(&fs, &paths);
        assert!(!saved_during(&before, &after, &fs, "frit.toml"));

        fs.write(
            "net/main.frit",
            b"namespace Game\nevent E { from: client }\n",
        )
        .unwrap();
        let after = snapshot(&fs, &paths);
        assert!(saved_during(&before, &after, &fs, "frit.toml"));
    }
}
