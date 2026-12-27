//! The protocol module: what both sides must agree on, as data.

use std::fmt::Write;

use super::luau::{self, Code};
use super::{parts, HEADER};
use crate::buckets::{Bucket, Buckets};
use crate::config::{Config, Flush};
use crate::layout::{Layout, Limits};
use crate::model::{Delivery, Schema, Side};

/// The protocol module, as paths below the shared directory and their contents. A schema
/// with more messages than one index part holds gets a module for each part and one that
/// joins them.
pub fn modules(
    schema: &Schema,
    layout: &Layout,
    ids: &[u32],
    limits: &Limits,
    buckets: &Buckets,
    fingerprint: &[u8],
    config: &Config,
) -> Vec<(String, String)> {
    let mut order: Vec<usize> = (0..schema.messages.len()).collect();
    order.sort_by_key(|index| ids[*index]);
    let blocks = parts::index_parts(ids);

    let mut code = Code::new();
    message_type(&mut code, "export type");
    code.blank();
    if blocks.is_empty() {
        entries(&mut code, schema, layout, ids, &order);
    } else {
        code.line("local messages: { [number]: Message } = {}");
        let requires: Vec<String> = blocks
            .iter()
            .map(|block| format!("require(script.{})", parts::part_name(*block)))
            .collect();
        code.table("local parts: { { [number]: Message } } = {", &requires, "}");
        code.open("for _, part in parts do");
        code.open("for id, message in part do");
        code.line("messages[id] = message");
        code.close("end");
        code.close("end");
    }
    code.blank();
    settings(&mut code, schema, limits, buckets, fingerprint, config);

    let mut modules = Vec::new();
    let root = if blocks.is_empty() {
        "Protocol"
    } else {
        "Protocol/init"
    };
    modules.push((root.to_owned(), format!("{HEADER}\n{}", code.finish())));
    for block in blocks {
        let held: Vec<usize> = order
            .iter()
            .copied()
            .filter(|index| parts::index_part_of(ids[*index]) == block)
            .collect();
        let mut code = Code::new();
        message_type(&mut code, "type");
        code.blank();
        entries(&mut code, schema, layout, ids, &held);
        code.blank();
        code.line("return messages");
        modules.push((
            format!("Protocol/{}", parts::part_name(block)),
            format!("{HEADER}\n{}", code.finish()),
        ));
    }
    modules
}

fn message_type(code: &mut Code, keyword: &str) {
    code.table(
        &format!("{keyword} Message = {{"),
        &[
            "Name: string".to_owned(),
            "FromClient: boolean".to_owned(),
            "Reliable: boolean".to_owned(),
            "Batched: boolean".to_owned(),
            "MinSize: number".to_owned(),
            "MaxSize: number".to_owned(),
            "MinCost: number".to_owned(),
            "Arguments: number".to_owned(),
            // Set when the message or its reply can carry Instance references.
            "References: boolean?".to_owned(),
            // Set for a request: the largest payload of its reply, and the decode cost of a
            // reply that carries the smallest value.
            "ReplyMaxSize: number?".to_owned(),
            "ReplyCost: number?".to_owned(),
        ],
        "}",
    );
}

/// The table of the given messages, by ID.
fn entries(code: &mut Code, schema: &Schema, layout: &Layout, ids: &[u32], order: &[usize]) {
    if order.is_empty() {
        code.line("local messages: { [number]: Message } = {}");
        return;
    }
    code.open("local messages: { [number]: Message } = {");
    for index in order {
        let message = &schema.messages[*index];
        let extent = layout.messages[*index];
        let mut fields = vec![
            format!("Name = {}", luau::string(&message.qualified_name())),
            format!("FromClient = {}", message.from == Side::Client),
            format!("Reliable = {}", message.delivery == Delivery::Reliable),
            format!("Batched = {}", message.batch),
            format!("MinSize = {}", extent.min_size),
            format!("MaxSize = {}", extent.max_size),
            format!("MinCost = {}", extent.min_cost),
            format!("Arguments = {}", message.arguments.len()),
        ];
        // The generated senders start the list of instances for exactly these messages.
        if schema.sends_references(message) || schema.replies_with_references(message) {
            fields.push("References = true".to_owned());
        }
        if let (Some(reply), Some(value)) = (layout.reply(*index), layout.value(*index)) {
            fields.push(format!("ReplyMaxSize = {}", reply.max_size));
            fields.push(format!("ReplyCost = {}", reply.min_cost + value.min_cost));
        }
        code.table(&format!("[{}] = {{", ids[*index]), &fields, "},");
    }
    code.close("}");
}

/// What the module returns: the settings both sides share, and the messages.
fn settings(
    code: &mut Code,
    schema: &Schema,
    limits: &Limits,
    buckets: &Buckets,
    fingerprint: &[u8],
    config: &Config,
) {
    let bytes = fingerprint.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "\\x{byte:02x}");
        text
    });
    let has_unreliable = schema
        .messages
        .iter()
        .any(|message| message.delivery == Delivery::Unreliable);

    code.open("return table.freeze({");
    code.line(&format!(
        "WireVersion = {},",
        crate::fingerprint::WIRE_VERSION
    ));
    code.line(&format!("Fingerprint = \"{bytes}\","));
    code.line(&format!("Scope = {},", luau::string(&config.scope)));
    code.line(&format!("ManualFlush = {},", config.flush == Flush::Manual));
    code.line(&format!("HasUnreliable = {has_unreliable},"));
    let references_from = |side: Side| {
        schema.messages.iter().any(|message| {
            if message.from == side {
                schema.sends_references(message)
            } else {
                schema.replies_with_references(message)
            }
        })
    };
    code.line(&format!(
        "ReferencesToServer = {},",
        references_from(Side::Client)
    ));
    code.line(&format!(
        "ReferencesToClient = {},",
        references_from(Side::Server)
    ));
    code.line(&format!("PendingRequests = {},", config.pending_requests));
    code.table(
        "Limits = table.freeze({",
        &[
            format!("UnreliablePacket = {}", limits.unreliable_packet),
            format!(
                "ReliablePacketToServer = {}",
                limits.reliable_packet_to_server
            ),
            format!(
                "ReliablePacketToClient = {}",
                limits.reliable_packet_to_client
            ),
            format!("FramesToServer = {}", limits.frames_to_server),
            format!("FramesToClient = {}", limits.frames_to_client),
            format!("DecodeCostToServer = {}", limits.decode_cost_to_server),
            format!("DecodeCostToClient = {}", limits.decode_cost_to_client),
        ],
        "}),",
    );
    code.open("Budgets = table.freeze({");
    for (name, bucket) in [
        ("Packets", buckets.packets),
        ("Bytes", buckets.bytes),
        ("Messages", buckets.messages),
        ("DecodeCost", buckets.decode_cost),
    ] {
        let Bucket {
            per_second,
            burst,
            kept,
            paced,
        } = bucket;
        code.table(
            &format!("{name} = table.freeze({{"),
            &[
                format!("PerSecond = {per_second}"),
                format!("Burst = {burst}"),
                format!("Kept = {kept}"),
                format!("Paced = {paced}"),
            ],
            "}),",
        );
    }
    code.close("}),");
    code.line("Messages = messages,");
    code.close("})");
}
