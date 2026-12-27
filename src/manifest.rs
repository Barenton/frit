//! The manifest: what was generated, from what, as versioned JSON.

use serde_json::{json, Value};

use crate::codegen::OutputFile;
use crate::config::Config;
use crate::diagnostics::pretty_json;
use crate::fingerprint::WIRE_VERSION;
use crate::layout::{Layout, Limits};
use crate::model::{ArrayLength, Field, FloatKind, Origin, Returns, Schema, Type, TypeKind};
use crate::source::Sources;

pub const VERSION: u64 = 1;

pub struct Contract<'a> {
    pub schema: &'a Schema,
    pub layout: &'a Layout,
    /// Parallel to the schema's messages.
    pub ids: &'a [u32],
    pub limits: &'a Limits,
    pub fingerprint: &'a str,
    pub config: &'a Config,
    /// The schema files, relative to the project root.
    pub sources: &'a [String],
    /// Where each declaration came from.
    pub origins: &'a Sources,
    pub outputs: &'a [OutputFile],
}

/// The manifest text. It holds nothing that depends on the machine or the time of the build.
pub fn render(contract: &Contract) -> String {
    let schema = contract.schema;
    // The file and nothing finer: a line would change with every edit above it, and the
    // manifest would be out of date after a change to a comment.
    let source = |origin: Origin| contract.origins.get(origin.file).path.clone();
    let types: Vec<Value> = schema
        .types
        .iter()
        .map(|def| {
            let name = format!("{}.{}", def.namespace, def.name);
            match &def.kind {
                TypeKind::Struct(members) => json!({
                    "name": name,
                    "kind": "struct",
                    "source": source(def.origin),
                    "fields": fields(schema, members),
                }),
                TypeKind::Enum(variants) => json!({
                    "name": name,
                    "kind": "enum",
                    "source": source(def.origin),
                    "variants": variants,
                }),
                TypeKind::Union(variants) => json!({
                    "name": name,
                    "kind": "union",
                    "source": source(def.origin),
                    "variants": variants
                        .iter()
                        .map(|variant| json!({
                            "name": variant.name,
                            "fields": fields(schema, &variant.fields),
                        }))
                        .collect::<Vec<Value>>(),
                }),
                TypeKind::Map { entry, min, max } => {
                    let key = type_text(schema, &entry[0].ty);
                    match entry.get(1) {
                        Some(value) => json!({
                            "name": name,
                            "kind": "map",
                            "source": source(def.origin),
                            "key": key,
                            "value": type_text(schema, &value.ty),
                            "min": min,
                            "max": max,
                        }),
                        None => json!({
                            "name": name,
                            "kind": "set",
                            "source": source(def.origin),
                            "element": key,
                            "min": min,
                            "max": max,
                        }),
                    }
                }
            }
        })
        .collect();
    let mut order: Vec<usize> = (0..schema.messages.len()).collect();
    order.sort_by_key(|index| contract.ids[*index]);

    let messages: Vec<Value> = order
        .into_iter()
        .map(|index| {
            let message = &schema.messages[index];
            let extent = contract.layout.messages[index];
            let rate = message.rate.map(|rate| {
                json!({
                    "count": rate.count,
                    "per": match rate.period_ms {
                        1_000 => "second".to_owned(),
                        60_000 => "minute".to_owned(),
                        period if period % 1_000 == 0 => format!("{}s", period / 1_000),
                        period => format!("{period}ms"),
                    },
                })
            });
            let mut entry = json!({
                "id": contract.ids[index],
                "kind": message.kind(),
                "name": message.qualified_name(),
                "source": source(message.origin),
                "from": message.from.as_str(),
                "delivery": message.delivery.as_str(),
                "batch": message.batch,
                "arguments": fields(schema, message.data()),
                "payload_bytes": { "min": extent.min_size, "max": extent.max_size },
                "decode_cost": { "min": extent.min_cost, "max": extent.max_cost },
                "rate": rate,
            });
            if let (Some(request), Some(reply)) = (&message.request, contract.layout.reply(index)) {
                let returns = match &request.returns {
                    Returns::Nothing => Value::Null,
                    Returns::Value(ty) => json!(type_text(schema, ty)),
                    Returns::Record(record) => json!(fields(schema, record)),
                };
                entry["returns"] = returns;
                entry["timeout_ms"] = json!(request
                    .timeout_ms
                    .unwrap_or(contract.config.request_timeout_ms));
                entry["reply_bytes"] = json!({ "min": reply.min_size, "max": reply.max_size });
                entry["reply_decode_cost"] =
                    json!({ "min": reply.min_cost, "max": reply.max_cost });
            }
            entry
        })
        .collect();

    let mut sources = contract.sources.to_vec();
    sources.sort();
    let limits = contract.limits;
    let config = contract.config;

    pretty_json(&json!({
        "version": VERSION,
        "compiler": env!("CARGO_PKG_VERSION"),
        "wire_version": WIRE_VERSION,
        "fingerprint": contract.fingerprint,
        "entry": config.entry,
        "lockfile": config.lockfile,
        "sources": sources,
        "runtime": {
            "scope": config.scope,
            "flush": config.flush.as_str(),
        },
        "limits": {
            "unreliable_packet": limits.unreliable_packet,
            "reliable_packet_to_server": limits.reliable_packet_to_server,
            "reliable_packet_to_client": limits.reliable_packet_to_client,
            "frames_to_server": limits.frames_to_server,
            "frames_to_client": limits.frames_to_client,
            "decode_cost_to_server": limits.decode_cost_to_server,
            "decode_cost_to_client": limits.decode_cost_to_client,
        },
        "budgets": {
            "packets_per_second": config.budgets.packets_per_second,
            "bytes_per_second": config.budgets.bytes_per_second,
            "messages_per_second": config.budgets.messages_per_second,
            "decode_cost_per_second": config.budgets.decode_cost_per_second,
            "instance_decode_cost_per_second": config.budgets.instance_decode_cost_per_second,
            "event_rate": config.budgets.event_rate,
        },
        "requests": {
            "timeout_ms": config.request_timeout_ms,
            "pending": config.pending_requests,
        },
        "types": types,
        "messages": messages,
        "outputs": contract.outputs.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
    }))
}

/// The generated files a manifest lists, or `None` if the text is not a manifest this
/// compiler can read.
pub fn outputs(text: &str) -> Option<Vec<String>> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value.get("version")?.as_u64()? != VERSION {
        return None;
    }
    value
        .get("outputs")?
        .as_array()?
        .iter()
        .map(|path| path.as_str().map(str::to_owned))
        .collect()
}

/// Whether a file is a manifest of any version, as opposed to a file that only has its path.
pub fn is_manifest(text: &str) -> bool {
    serde_json::from_str::<Value>(text).is_ok_and(|value| {
        value.get("version").is_some_and(Value::is_u64)
            && value.get("outputs").is_some_and(Value::is_array)
    })
}

/// The compiler version a manifest was written by.
pub fn compiler(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    value.get("compiler")?.as_str().map(str::to_owned)
}

/// Gives a decimal the point that the language needs where it is too large for an integer: a
/// number without one has to fit 64 bits.
pub fn pointed(decimal: &str) -> String {
    if decimal.contains('.') || decimal.parse::<i64>().is_ok() {
        decimal.to_owned()
    } else {
        format!("{decimal}.0")
    }
}

fn fields(schema: &Schema, fields: &[Field]) -> Vec<Value> {
    fields
        .iter()
        .map(|field| json!({ "name": field.name, "type": type_text(schema, &field.ty) }))
        .collect()
}

/// A type as the schema language writes it, with aliases expanded and every bound spelled out.
pub fn type_text(schema: &Schema, ty: &Type) -> String {
    match ty {
        Type::Bool => "bool".to_owned(),
        Type::Int { kind, min, max } => {
            if (*min, *max) == (kind.min(), kind.max()) {
                kind.name().to_owned()
            } else {
                format!("{}({min}..{max})", kind.name())
            }
        }
        Type::Float { kind, min, max } => {
            if (*min, *max) == (-kind.max(), kind.max()) {
                return kind.name().to_owned();
            }
            // The shortest decimal that reads back as the same value, at the type's precision.
            let end = |value: f64| {
                pointed(&match kind {
                    FloatKind::F32 => (value as f32).to_string(),
                    FloatKind::F64 => value.to_string(),
                })
            };
            format!("{}({}..{})", kind.name(), end(*min), end(*max))
        }
        Type::String { min, max } => format!("string({min}..{max})"),
        Type::Bytes { min, max } => format!("bytes({min}..{max})"),
        Type::Vector2 => "Vector2".to_owned(),
        Type::Vector3 => "Vector3".to_owned(),
        Type::Color3 => "Color3".to_owned(),
        Type::CFrame => "CFrame".to_owned(),
        Type::BrickColor => "BrickColor".to_owned(),
        Type::DateTime => "DateTime".to_owned(),
        Type::Instance { class: Some(class) } => format!("Instance<{class}>"),
        Type::Instance { class: None } => "Instance".to_owned(),
        Type::Array { element, length } => match length {
            ArrayLength::Fixed(count) => format!("{}[{count}]", type_text(schema, element)),
            ArrayLength::Range(min, max) => format!("{}[{min}..{max}]", type_text(schema, element)),
        },
        Type::Optional(inner) => format!("{}?", type_text(schema, inner)),
        Type::Named(id) => {
            let def = schema.type_def(*id);
            format!("{}.{}", def.namespace, def.name)
        }
    }
}
