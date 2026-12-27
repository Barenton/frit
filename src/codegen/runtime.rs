//! The runtime modules. They are the same for every schema apart from one line: where the
//! side modules find the shared ones.

use super::HEADER;
use crate::config::Config;
use crate::fs;
use crate::resolve::LUAU_RESERVED;

const STRICT: &str = "--!strict\n";

/// The line in a transport template that the generator replaces.
const SHARED_LINE: &str = "local Shared = game:GetService(\"ReplicatedStorage\").Frit\n";

const SHARED: [(&str, &str); 8] = [
    ("Batch", include_str!("../../runtime/shared/Batch.luau")),
    ("Bucket", include_str!("../../runtime/shared/Bucket.luau")),
    (
        "Counters",
        include_str!("../../runtime/shared/Counters.luau"),
    ),
    (
        "Dispatch",
        include_str!("../../runtime/shared/Dispatch.luau"),
    ),
    ("Outbox", include_str!("../../runtime/shared/Outbox.luau")),
    ("Pace", include_str!("../../runtime/shared/Pace.luau")),
    ("Report", include_str!("../../runtime/shared/Report.luau")),
    ("Wire", include_str!("../../runtime/shared/Wire.luau")),
];
const SERVER_TRANSPORT: &str = include_str!("../../runtime/server/Transport.luau");
const CLIENT_TRANSPORT: &str = include_str!("../../runtime/client/Transport.luau");
const SERVER_LINK: &str = include_str!("../../runtime/server/Link.luau");
const CLIENT_LINK: &str = include_str!("../../runtime/client/Link.luau");

/// Each runtime module's path and contents.
pub fn modules(config: &Config) -> Vec<(String, String)> {
    let runtime = fs::join(&config.shared, "Runtime");
    let mut modules: Vec<(String, String)> = SHARED
        .iter()
        .map(|(name, template)| {
            (
                fs::join(&runtime, &format!("{name}.luau")),
                with_header(template),
            )
        })
        .collect();
    let shared = shared_expression(&config.shared_instance);
    for (directory, transport, link) in [
        (&config.server, SERVER_TRANSPORT, SERVER_LINK),
        (&config.client, CLIENT_TRANSPORT, CLIENT_LINK),
    ] {
        let line = format!("local Shared = {shared}\n");
        modules.push((
            fs::join(directory, "Transport.luau"),
            with_header(&transport.replacen(SHARED_LINE, &line, 1)),
        ));
        modules.push((fs::join(directory, "Link.luau"), with_header(link)));
    }
    modules
}

pub fn with_header(template: &str) -> String {
    let body = template.strip_prefix(STRICT).unwrap_or(template);
    format!("{HEADER}{body}")
}

/// A dotted instance path, starting at a service, as a Luau expression.
pub fn shared_expression(instance_path: &str) -> String {
    let mut segments = instance_path.split('.');
    let service = segments.next().unwrap_or_default();
    let mut expression = format!("game:GetService(\"{service}\")");
    for segment in segments {
        if is_identifier(segment) {
            expression.push('.');
            expression.push_str(segment);
        } else {
            expression.push_str(&format!("[\"{segment}\"]"));
        }
    }
    expression
}

fn is_identifier(text: &str) -> bool {
    let mut characters = text.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
        && !LUAU_RESERVED.contains(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_has_the_line_it_needs() {
        for template in [SERVER_TRANSPORT, CLIENT_TRANSPORT] {
            assert_eq!(template.matches(SHARED_LINE).count(), 1);
        }
        for (_, template) in SHARED {
            assert!(template.starts_with(STRICT));
            assert!(!template.contains("game:GetService(\"ReplicatedStorage\").Frit"));
        }
    }

    #[test]
    fn instance_paths_become_expressions() {
        assert_eq!(
            shared_expression("ReplicatedStorage.Shared.network"),
            "game:GetService(\"ReplicatedStorage\").Shared.network"
        );
        assert_eq!(
            shared_expression("ReplicatedStorage.end"),
            "game:GetService(\"ReplicatedStorage\")[\"end\"]"
        );
        assert_eq!(
            shared_expression("ReplicatedStorage.my-game.2d"),
            "game:GetService(\"ReplicatedStorage\")[\"my-game\"][\"2d\"]"
        );
    }
}
