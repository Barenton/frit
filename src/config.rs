//! The project configuration, `frit.toml`.

use crate::diagnostics::{Code, Diagnostic};
use crate::fs;
use crate::layout::{ConfiguredLimits, Limits, FRAME_HEADER};
use crate::model::{MAX_RATE, MAX_TIMEOUT_MS, MIN_TIMEOUT_MS};

pub const FILE_NAME: &str = "frit.toml";
const DEFAULT_SCOPE: &str = "Frit";
const MAX_SCOPE_LENGTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flush {
    Automatic,
    Manual,
}

impl Flush {
    pub fn as_str(self) -> &'static str {
        match self {
            Flush::Automatic => "automatic",
            Flush::Manual => "manual",
        }
    }
}

/// What the server lets a player send in a second, and what it decodes for all of them.
/// This is the server's policy. The client only knows how many packets it may send, and none
/// of it is part of the fingerprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budgets {
    pub packets_per_second: u64,
    pub bytes_per_second: u64,
    pub messages_per_second: u64,
    pub decode_cost_per_second: u64,
    pub instance_decode_cost_per_second: u64,
    /// How often a client may send an event that declares no rate.
    pub event_rate: u64,
}

impl Budgets {
    pub const DEFAULT: Budgets = Budgets {
        packets_per_second: 120,
        bytes_per_second: 32_768,
        messages_per_second: 240,
        decode_cost_per_second: 32_768,
        instance_decode_cost_per_second: 1_048_576,
        event_rate: 60,
    };
}

/// Every path is relative to the project root and uses `/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub entry: String,
    pub lockfile: String,
    pub manifest: String,
    pub shared: String,
    pub server: String,
    pub client: String,
    /// Where the test build goes, for a project that asks for one.
    pub test: Option<String>,
    /// Where the shared directory is in the place, as a dotted path from a service.
    pub shared_instance: String,
    pub scope: String,
    pub flush: Flush,
    pub limits: ConfiguredLimits,
    pub budgets: Budgets,
    /// How long a caller waits for a reply to a request that names no timeout.
    pub request_timeout_ms: u64,
    /// How many requests one client can have waiting for a reply.
    pub pending_requests: u64,
}

pub const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 5_000;
pub const DEFAULT_PENDING_REQUESTS: u64 = 64;

impl Config {
    pub fn output_roots(&self) -> Vec<&str> {
        let mut roots = vec![
            self.shared.as_str(),
            self.server.as_str(),
            self.client.as_str(),
        ];
        roots.extend(self.test.as_deref());
        roots
    }
}

/// A service name, then the name of each instance on the way down. Names are written
/// into generated code inside quotes, so they cannot hold a quote or a backslash.
fn is_instance_path(path: &str) -> bool {
    let mut segments = path.split('.');
    let service = segments.next().unwrap_or_default();
    let service_is_valid =
        !service.is_empty() && service.bytes().all(|byte| byte.is_ascii_alphanumeric());
    service_is_valid
        && segments.all(|segment| {
            !segment.is_empty()
                && !segment
                    .chars()
                    .any(|character| character.is_control() || matches!(character, '"' | '\\'))
        })
}

struct Reader<'a> {
    path: &'a str,
    diagnostics: Vec<Diagnostic>,
}

impl Reader<'_> {
    fn report(&mut self, code: Code, message: String) {
        self.diagnostics
            .push(Diagnostic::in_path(code, self.path, message));
    }

    fn unknown_keys(&mut self, table: &toml::Table, section: &str, known: &[&str]) {
        for key in table.keys() {
            if !known.contains(&key.as_str()) {
                let name = if section.is_empty() {
                    key.clone()
                } else {
                    format!("{section}.{key}")
                };
                self.report(
                    Code::ConfigValue,
                    format!(
                        "`{name}` is not a configuration key. The keys here are {}",
                        known
                            .iter()
                            .map(|key| format!("`{key}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
            }
        }
    }

    fn section<'t>(&mut self, table: &'t toml::Table, name: &str) -> Option<&'t toml::Table> {
        match table.get(name) {
            None => None,
            Some(toml::Value::Table(section)) => Some(section),
            Some(_) => {
                self.report(Code::ConfigValue, format!("`{name}` must be a table"));
                None
            }
        }
    }

    fn string(&mut self, table: Option<&toml::Table>, section: &str, key: &str) -> Option<String> {
        let name = qualified(section, key);
        match table.and_then(|table| table.get(key)) {
            None => None,
            Some(toml::Value::String(value)) => Some(value.clone()),
            Some(_) => {
                self.report(Code::ConfigValue, format!("`{name}` must be a string"));
                None
            }
        }
    }

    fn path(&mut self, table: Option<&toml::Table>, section: &str, key: &str) -> Option<String> {
        let value = self.string(table, section, key)?;
        match check_path(&value) {
            Ok(()) => Some(value),
            Err(problem) => {
                self.report(
                    Code::ConfigValue,
                    format!("`{}` is `{value}`, and {problem}", qualified(section, key)),
                );
                None
            }
        }
    }

    fn required_path(
        &mut self,
        table: Option<&toml::Table>,
        section: &str,
        key: &str,
    ) -> Option<String> {
        let present = table.is_some_and(|table| table.contains_key(key));
        if !present {
            self.report(
                Code::ConfigValue,
                format!("`{}` is missing", qualified(section, key)),
            );
            return None;
        }
        self.path(table, section, key)
    }

    fn limit(
        &mut self,
        table: Option<&toml::Table>,
        section: &str,
        key: &str,
        min: u64,
        max: u64,
    ) -> Option<u64> {
        match table.and_then(|table| table.get(key)) {
            None => None,
            Some(toml::Value::Integer(value))
                if u64::try_from(*value).is_ok_and(|value| (min..=max).contains(&value)) =>
            {
                Some(*value as u64)
            }
            Some(other) => {
                self.report(
                    Code::ConfigLimit,
                    format!("`{section}.{key}` is {other}, and it must be a whole number from {min} to {max}"),
                );
                None
            }
        }
    }
}

fn qualified(section: &str, key: &str) -> String {
    if section.is_empty() {
        key.to_owned()
    } else {
        format!("{section}.{key}")
    }
}

/// A path in the configuration stays inside the project and is spelled one way.
fn check_path(path: &str) -> Result<(), &'static str> {
    if path.is_empty() {
        return Err("a path cannot be empty");
    }
    if path.contains('\\') {
        return Err("paths use `/` as their separator");
    }
    if path.chars().any(char::is_control) {
        return Err("a path cannot contain control characters");
    }
    if path.starts_with('/') || path.contains(':') {
        return Err("paths are relative to the directory that holds `frit.toml`");
    }
    for segment in path.split('/') {
        match segment {
            "" => return Err("a path cannot have an empty segment"),
            "." | ".." => return Err("a path cannot contain `.` or `..`"),
            _ => {}
        }
    }
    Ok(())
}

fn is_within(path: &str, directory: &str) -> bool {
    path == directory
        || path
            .strip_prefix(directory)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Reads a configuration. `path` is only used to place diagnostics.
pub fn parse(text: &str, path: &str) -> Result<Config, Vec<Diagnostic>> {
    let table: toml::Table = text.parse().map_err(|error: toml::de::Error| {
        vec![Diagnostic::in_path(
            Code::ConfigSyntax,
            path,
            error.message().to_owned(),
        )]
    })?;

    let mut reader = Reader {
        path,
        diagnostics: Vec::new(),
    };
    reader.unknown_keys(
        &table,
        "",
        &[
            "entry", "lockfile", "manifest", "output", "runtime", "limits", "budgets", "requests",
        ],
    );

    let root = Some(&table);
    let entry = reader.required_path(root, "", "entry");
    if let Some(entry) = &entry {
        if !entry.ends_with(".frit") {
            reader.report(
                Code::ConfigValue,
                format!("`entry` is `{entry}`, and a schema file ends in `.frit`"),
            );
        }
    }
    let beside_entry = |name: &str| {
        entry
            .as_deref()
            .map(|entry| fs::join(fs::parent(entry), name))
    };
    let lockfile = reader
        .path(root, "", "lockfile")
        .or_else(|| beside_entry("frit.lock"));
    let manifest = reader
        .path(root, "", "manifest")
        .or_else(|| beside_entry("frit.manifest.json"));

    for (name, path) in [("lockfile", &lockfile), ("manifest", &manifest)] {
        if path.is_some() && *path == entry {
            reader.report(
                Code::ConfigValue,
                format!("`{name}` and `entry` are the same file"),
            );
        }
    }
    if lockfile.is_some() && lockfile == manifest {
        reader.report(
            Code::ConfigValue,
            "`lockfile` and `manifest` are the same file".to_owned(),
        );
    }
    let files = [
        ("entry", &entry),
        ("lockfile", &lockfile),
        ("manifest", &manifest),
    ];
    for (name, path) in files {
        for (other_name, other) in files {
            if let (Some(path), Some(other)) = (path, other) {
                if path != other && is_within(path, other) {
                    reader.report(
                        Code::ConfigValue,
                        format!("`{name}` is inside `{other_name}`, which is a file"),
                    );
                }
            }
        }
    }

    let output = reader.section(&table, "output");
    if let Some(output) = output {
        reader.unknown_keys(
            output,
            "output",
            &["shared", "server", "client", "test", "shared_instance"],
        );
    }
    let shared = reader.required_path(output, "output", "shared");
    let server = reader.required_path(output, "output", "server");
    let client = reader.required_path(output, "output", "client");
    let test = reader.path(output, "output", "test");
    let shared_instance = reader.string(output, "output", "shared_instance");
    match &shared_instance {
        None => reader.report(
            Code::ConfigValue,
            "`output.shared_instance` is missing".to_owned(),
        ),
        Some(path) if !is_instance_path(path) => reader.report(
            Code::ConfigValue,
            format!("`output.shared_instance` is \"{path}\", and it must be a service followed by the names under it, separated by dots, such as \"ReplicatedStorage.Shared.network\""),
        ),
        Some(_) => {}
    }

    let runtime = reader.section(&table, "runtime");
    if let Some(runtime) = runtime {
        reader.unknown_keys(runtime, "runtime", &["scope", "flush"]);
    }
    let scope = reader
        .string(runtime, "runtime", "scope")
        .unwrap_or_else(|| DEFAULT_SCOPE.to_owned());
    let scope_is_valid = !scope.is_empty()
        && scope.len() <= MAX_SCOPE_LENGTH
        && scope
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    if !scope_is_valid {
        reader.report(
            Code::ConfigValue,
            format!(
                "`runtime.scope` is `{scope}`, and it must be 1 to {MAX_SCOPE_LENGTH} letters, digits and underscores"
            ),
        );
    }
    let flush = match reader.string(runtime, "runtime", "flush").as_deref() {
        None | Some("automatic") => Flush::Automatic,
        Some("manual") => Flush::Manual,
        Some(other) => {
            reader.report(
                Code::ConfigValue,
                format!("`runtime.flush` is `{other}`, and it must be `automatic` or `manual`"),
            );
            Flush::Automatic
        }
    };

    let limits_table = reader.section(&table, "limits");
    const LIMIT_KEYS: [&str; 7] = [
        "unreliable_packet",
        "reliable_packet_to_server",
        "reliable_packet_to_client",
        "frames_to_server",
        "frames_to_client",
        "decode_cost_to_server",
        "decode_cost_to_client",
    ];
    if let Some(limits_table) = limits_table {
        reader.unknown_keys(limits_table, "limits", &LIMIT_KEYS);
    }
    const MAX_RELIABLE_PACKET: u64 = 1 << 20;
    const MAX_FRAMES: u64 = 65_535;
    const MAX_DECODE_COST: u64 = 1 << 24;
    let limits = ConfiguredLimits {
        // The engine drops larger unreliable payloads, so this one can only be lowered.
        unreliable_packet: reader.limit(
            limits_table,
            "limits",
            "unreliable_packet",
            FRAME_HEADER,
            Limits::DEFAULT.unreliable_packet,
        ),
        reliable_packet_to_server: reader.limit(
            limits_table,
            "limits",
            "reliable_packet_to_server",
            FRAME_HEADER,
            MAX_RELIABLE_PACKET,
        ),
        reliable_packet_to_client: reader.limit(
            limits_table,
            "limits",
            "reliable_packet_to_client",
            FRAME_HEADER,
            MAX_RELIABLE_PACKET,
        ),
        frames_to_server: reader.limit(limits_table, "limits", "frames_to_server", 1, MAX_FRAMES),
        frames_to_client: reader.limit(limits_table, "limits", "frames_to_client", 1, MAX_FRAMES),
        decode_cost_to_server: reader.limit(
            limits_table,
            "limits",
            "decode_cost_to_server",
            1,
            MAX_DECODE_COST,
        ),
        decode_cost_to_client: reader.limit(
            limits_table,
            "limits",
            "decode_cost_to_client",
            1,
            MAX_DECODE_COST,
        ),
    };

    let budgets_table = reader.section(&table, "budgets");
    const BUDGET_KEYS: [&str; 6] = [
        "packets_per_second",
        "bytes_per_second",
        "messages_per_second",
        "decode_cost_per_second",
        "instance_decode_cost_per_second",
        "event_rate",
    ];
    if let Some(budgets_table) = budgets_table {
        reader.unknown_keys(budgets_table, "budgets", &BUDGET_KEYS);
    }
    let mut budget = |key: &str, max: u64, default: u64| {
        reader
            .limit(budgets_table, "budgets", key, 1, max)
            .unwrap_or(default)
    };
    let defaults = Budgets::DEFAULT;
    let budgets = Budgets {
        packets_per_second: budget("packets_per_second", 10_000, defaults.packets_per_second),
        bytes_per_second: budget("bytes_per_second", 1 << 24, defaults.bytes_per_second),
        messages_per_second: budget("messages_per_second", 100_000, defaults.messages_per_second),
        decode_cost_per_second: budget(
            "decode_cost_per_second",
            MAX_DECODE_COST,
            defaults.decode_cost_per_second,
        ),
        instance_decode_cost_per_second: budget(
            "instance_decode_cost_per_second",
            1 << 30,
            defaults.instance_decode_cost_per_second,
        ),
        event_rate: budget("event_rate", MAX_RATE as u64, defaults.event_rate),
    };

    let requests_table = reader.section(&table, "requests");
    if let Some(requests_table) = requests_table {
        reader.unknown_keys(requests_table, "requests", &["timeout_ms", "pending"]);
    }
    let request_timeout_ms = reader
        .limit(
            requests_table,
            "requests",
            "timeout_ms",
            MIN_TIMEOUT_MS,
            MAX_TIMEOUT_MS,
        )
        .unwrap_or(DEFAULT_REQUEST_TIMEOUT_MS);
    let pending_requests = reader
        .limit(requests_table, "requests", "pending", 1, 65_535)
        .unwrap_or(DEFAULT_PENDING_REQUESTS);

    // Generated files are deleted when they go stale, so each side needs a directory that is
    // its own and that holds none of the files Frit reads.
    if let (Some(shared), Some(server), Some(client)) = (&shared, &server, &client) {
        let mut roots = vec![
            ("output.shared", shared),
            ("output.server", server),
            ("output.client", client),
        ];
        roots.extend(test.as_ref().map(|test| ("output.test", test)));
        for (index, (name, root)) in roots.iter().enumerate() {
            for (other_name, other) in &roots[index + 1..] {
                if is_within(root, other) || is_within(other, root) {
                    reader.report(
                        Code::ConfigValue,
                        format!("`{name}` and `{other_name}` overlap, and each output needs its own directory"),
                    );
                }
            }
            for (file_name, file) in files {
                let Some(file) = file else {
                    continue;
                };
                if is_within(file, root) {
                    reader.report(
                        Code::ConfigValue,
                        format!("`{file_name}` is inside `{name}`, which is reserved for generated files"),
                    );
                } else if is_within(root, file) {
                    reader.report(
                        Code::ConfigValue,
                        format!("`{name}` is inside `{file_name}`, which is a file"),
                    );
                }
            }
        }
    }

    let outputs = (shared, server, client, shared_instance);
    match (entry, lockfile, manifest, outputs) {
        (
            Some(entry),
            Some(lockfile),
            Some(manifest),
            (Some(shared), Some(server), Some(client), Some(shared_instance)),
        ) if reader.diagnostics.is_empty() => Ok(Config {
            entry,
            lockfile,
            manifest,
            shared,
            server,
            client,
            test,
            shared_instance,
            scope,
            flush,
            limits,
            budgets,
            request_timeout_ms,
            pending_requests,
        }),
        _ => Err(reader.diagnostics),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = "entry = \"network/main.frit\"

[output]
shared = \"src/shared/network\"
server = \"src/server/network\"
client = \"src/client/network\"
shared_instance = \"ReplicatedStorage.Shared.network\"
";

    fn messages(text: &str) -> Vec<String> {
        match parse(text, FILE_NAME) {
            Ok(_) => Vec::new(),
            Err(diagnostics) => diagnostics
                .into_iter()
                .map(|diagnostic| diagnostic.message)
                .collect(),
        }
    }

    #[test]
    fn defaults() {
        let config = parse(MINIMAL, FILE_NAME).unwrap();
        assert_eq!(config.entry, "network/main.frit");
        assert_eq!(config.lockfile, "network/frit.lock");
        assert_eq!(config.manifest, "network/frit.manifest.json");
        assert_eq!(config.scope, "Frit");
        assert_eq!(config.flush, Flush::Automatic);
        assert_eq!(config.limits, ConfiguredLimits::default());
        assert_eq!(config.budgets, Budgets::DEFAULT);
        assert_eq!(config.request_timeout_ms, 5_000);
        assert_eq!(config.pending_requests, 64);
    }

    #[test]
    fn every_key() {
        let text = format!(
            "lockfile = \"locks/net.lock\"\nmanifest = \"locks/net.json\"\n{MINIMAL}
[runtime]
scope = \"Game_Net\"
flush = \"manual\"

[limits]
unreliable_packet = 512
reliable_packet_to_server = 8192
frames_to_client = 2048

[budgets]
messages_per_second = 600
event_rate = 120

[requests]
timeout_ms = 250
pending = 8
"
        );
        let config = parse(&text, FILE_NAME).unwrap();
        assert_eq!(config.lockfile, "locks/net.lock");
        assert_eq!(config.scope, "Game_Net");
        assert_eq!(config.flush, Flush::Manual);
        assert_eq!(config.limits.unreliable_packet, Some(512));
        assert_eq!(config.limits.reliable_packet_to_server, Some(8192));
        assert_eq!(config.limits.frames_to_client, Some(2048));
        assert_eq!(config.limits.frames_to_server, None);
        assert_eq!(config.budgets.messages_per_second, 600);
        assert_eq!(config.budgets.event_rate, 120);
        assert_eq!(config.request_timeout_ms, 250);
        assert_eq!(config.pending_requests, 8);
        assert_eq!(
            config.budgets.packets_per_second,
            Budgets::DEFAULT.packets_per_second
        );
    }

    #[test]
    fn rejects_what_it_does_not_know() {
        assert_eq!(messages("entry = ").len(), 1);
        assert!(messages(&format!("typo = 1\n{MINIMAL}"))[0].contains("`typo`"));
        assert!(messages(&format!("{MINIMAL}color = true\n"))[0].contains("`output.color`"));
        assert!(messages("entry = \"a.frit\"\n")
            .iter()
            .any(|message| message == "`output.shared` is missing"));
        assert!(messages(&MINIMAL.replace("main.frit", "main.txt"))[0].contains(".frit"));
    }

    #[test]
    fn rejects_paths_that_leave_the_project() {
        for path in [
            "../out", "/out", "a//b", "a\\\\b", "a\\b", "C:/out", "./out", "",
        ] {
            let text = MINIMAL.replace("src/shared/network", path);
            assert_eq!(messages(&text).len(), 1, "{path}");
        }
    }

    #[test]
    fn rejects_overlapping_outputs() {
        let text = MINIMAL.replace("src/server/network", "src/shared/network/server");
        assert!(messages(&text)[0].contains("overlap"));
        let text = MINIMAL.replace("src/shared/network", "network");
        assert!(messages(&text)
            .iter()
            .all(|message| message.contains("reserved for generated files")));
        assert_eq!(messages(&text).len(), 3);
        // A shared prefix of the name is not a shared directory.
        let text = MINIMAL.replace("src/server/network", "src/shared/network2");
        assert_eq!(messages(&text), Vec::<String>::new());
    }

    #[test]
    fn rejects_a_file_where_a_directory_has_to_be() {
        for (text, message) in [
            (
                "manifest = \"src\"\n",
                "`output.shared` is inside `manifest`, which is a file",
            ),
            (
                "lockfile = \"src\"\n",
                "`output.shared` is inside `lockfile`, which is a file",
            ),
            (
                "lockfile = \"locks\"\nmanifest = \"locks/net.json\"\n",
                "`manifest` is inside `lockfile`, which is a file",
            ),
            (
                "lockfile = \"locks/net.json/lock\"\nmanifest = \"locks/net.json\"\n",
                "`lockfile` is inside `manifest`, which is a file",
            ),
        ] {
            let found = messages(&format!("{text}{MINIMAL}"));
            assert!(found.iter().any(|other| other == message), "{found:?}");
        }
    }

    #[test]
    fn the_test_build_has_a_directory_of_its_own() {
        let with =
            |test: &str| MINIMAL.replace("[output]\n", &format!("[output]\ntest = \"{test}\"\n"));
        assert_eq!(parse(MINIMAL, FILE_NAME).unwrap().test, None);
        assert_eq!(
            parse(&with("tests/net"), FILE_NAME)
                .unwrap()
                .test
                .as_deref(),
            Some("tests/net")
        );
        assert!(messages(&with("src/shared/network/test"))[0]
            .contains("`output.shared` and `output.test` overlap"));
        assert!(messages(&with("network"))[0].contains("inside `output.test`"));
    }

    #[test]
    fn rejects_bad_runtime_values_and_limits() {
        let with = |extra: &str| format!("{MINIMAL}{extra}");
        assert_eq!(messages(&with("[runtime]\nscope = \"a b\"\n")).len(), 1);
        assert_eq!(messages(&with("[runtime]\nflush = \"never\"\n")).len(), 1);
        assert_eq!(
            messages(&with("[limits]\nunreliable_packet = 961\n")).len(),
            1
        );
        assert_eq!(
            messages(&with("[limits]\nunreliable_packet = 3\n")).len(),
            1
        );
        assert_eq!(messages(&with("[limits]\nframes_to_server = 0\n")).len(), 1);
        assert_eq!(
            messages(&with("[limits]\nframes_to_server = \"many\"\n")).len(),
            1
        );
        assert_eq!(messages(&with("[limits]\nframes = 4\n")).len(), 1);
        assert_eq!(
            messages(&with("[budgets]\npackets_per_second = 0\n")).len(),
            1
        );
        assert!(
            messages(&with("[budgets]\nevent_rate = 10001\n"))[0].contains("`budgets.event_rate`")
        );
        assert!(messages(&with("[budgets]\npackets = 4\n"))[0].contains("`budgets.packets`"));
        assert!(
            messages(&with("[requests]\ntimeout_ms = 0\n"))[0].contains("`requests.timeout_ms`")
        );
        assert_eq!(
            messages(&with("[requests]\ntimeout_ms = 600001\n")).len(),
            1
        );
        assert_eq!(messages(&with("[requests]\npending = 0\n")).len(), 1);
        assert_eq!(messages(&with("[requests]\npending = 65536\n")).len(), 1);
        assert_eq!(messages(&with("[requests]\ntimeout = 5\n")).len(), 1);
    }
}
