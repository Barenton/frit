//! Encoded sizes and decode costs, and the limits they are checked against.
//!
//! Sizes saturate instead of overflowing. Nested arrays can describe more bytes than any
//! integer holds, and such a size only has to compare as over the limit.

use crate::diagnostics::{Code, Diagnostic};
use crate::model::{ArrayLength, Delivery, Field, Message, Returns, Schema, Side, Type, TypeKind};

/// The frame header: a message ID and a payload length, two bytes each.
pub const FRAME_HEADER: u64 = 4;
pub const MAX_PAYLOAD: u64 = 65_535;
/// What a reply's payload starts with: the call number and the status.
pub const REPLY_HEADER: u64 = 5;
/// The decode cost of those two.
pub const REPLY_HEADER_COST: u64 = 2;

/// The limits both sides compile in. They are part of the fingerprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub unreliable_packet: u64,
    pub reliable_packet_to_server: u64,
    pub reliable_packet_to_client: u64,
    pub frames_to_server: u64,
    pub frames_to_client: u64,
    pub decode_cost_to_server: u64,
    pub decode_cost_to_client: u64,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        unreliable_packet: 960,
        reliable_packet_to_server: 16_384,
        reliable_packet_to_client: MAX_PAYLOAD + FRAME_HEADER,
        frames_to_server: 256,
        frames_to_client: 1_024,
        decode_cost_to_server: 32_768,
        decode_cost_to_client: 262_144,
    };
}

/// Limits as the project configured them. A limit left out takes its default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConfiguredLimits {
    pub unreliable_packet: Option<u64>,
    pub reliable_packet_to_server: Option<u64>,
    pub reliable_packet_to_client: Option<u64>,
    pub frames_to_server: Option<u64>,
    pub frames_to_client: Option<u64>,
    pub decode_cost_to_server: Option<u64>,
    pub decode_cost_to_client: Option<u64>,
}

/// The smallest and largest encoding of a value, in bytes and in decode cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    pub min_size: u64,
    pub max_size: u64,
    pub min_cost: u64,
    pub max_cost: u64,
}

impl Extent {
    const EMPTY: Extent = Extent {
        min_size: 0,
        max_size: 0,
        min_cost: 0,
        max_cost: 0,
    };

    const fn fixed(size: u64) -> Extent {
        Extent {
            min_size: size,
            max_size: size,
            min_cost: 1,
            max_cost: 1,
        }
    }

    fn then(self, next: Extent) -> Extent {
        Extent {
            min_size: self.min_size.saturating_add(next.min_size),
            max_size: self.max_size.saturating_add(next.max_size),
            min_cost: self.min_cost.saturating_add(next.min_cost),
            max_cost: self.max_cost.saturating_add(next.max_cost),
        }
    }

    /// The extent of whichever of two alternatives is encoded.
    fn or(self, other: Extent) -> Extent {
        Extent {
            min_size: self.min_size.min(other.min_size),
            max_size: self.max_size.max(other.max_size),
            min_cost: self.min_cost.min(other.min_cost),
            max_cost: self.max_cost.max(other.max_cost),
        }
    }
}

/// The width of a length or count prefix for a bound of `max`.
pub fn prefix_size(max: u32) -> u64 {
    if max <= 255 {
        1
    } else {
        2
    }
}

pub struct Layout {
    /// Indexed by `TypeId`.
    types: Vec<Extent>,
    /// Parallel to the schema's messages.
    pub messages: Vec<Extent>,
    /// Parallel to the schema's messages: for a request, what its handler returns.
    values: Vec<Option<Extent>>,
}

impl Layout {
    /// The schema must have passed resolution, which bounds how deep its types nest.
    pub fn new(schema: &Schema) -> Layout {
        let mut layout = Layout {
            types: Vec::new(),
            messages: Vec::new(),
            values: Vec::new(),
        };
        let mut computed: Vec<Option<Extent>> = vec![None; schema.types.len()];
        for id in 0..schema.types.len() {
            def_extent(schema, id, &mut computed);
        }
        layout.types = computed
            .into_iter()
            .map(|extent| extent.unwrap_or(Extent::EMPTY))
            .collect();
        layout.messages = schema
            .messages
            .iter()
            .map(|message| layout.fields(&message.arguments))
            .collect();
        layout.values = schema
            .messages
            .iter()
            .map(|message| {
                message
                    .request
                    .as_ref()
                    .map(|request| layout.returns(&request.returns))
            })
            .collect();
        layout
    }

    fn returns(&self, returns: &Returns) -> Extent {
        match returns {
            Returns::Nothing => Extent::EMPTY,
            Returns::Value(ty) => self.of(ty),
            // A record is a table, like a struct.
            Returns::Record(fields) => Extent {
                min_size: 0,
                max_size: 0,
                min_cost: 1,
                max_cost: 1,
            }
            .then(self.fields(fields)),
        }
    }

    /// The value a request's handler returns, or `None` for an event.
    pub fn value(&self, message: usize) -> Option<Extent> {
        self.values[message]
    }

    /// A request's reply payload, or `None` for an event. The smallest is a reply that
    /// carries a failure and no value.
    pub fn reply(&self, message: usize) -> Option<Extent> {
        self.values[message].map(|value| Extent {
            min_size: REPLY_HEADER,
            max_size: REPLY_HEADER.saturating_add(value.max_size),
            min_cost: REPLY_HEADER_COST,
            max_cost: REPLY_HEADER_COST.saturating_add(value.max_cost),
        })
    }

    pub fn of(&self, ty: &Type) -> Extent {
        type_extent(ty, &|id| self.types[id])
    }

    pub fn fields(&self, fields: &[Field]) -> Extent {
        fields
            .iter()
            .fold(Extent::EMPTY, |total, field| total.then(self.of(&field.ty)))
    }
}

fn def_extent(schema: &Schema, id: usize, computed: &mut Vec<Option<Extent>>) -> Extent {
    if let Some(extent) = computed[id] {
        return extent;
    }
    let fields_extent = |fields: &[Field], computed: &mut Vec<Option<Extent>>| {
        let mut total = Extent::EMPTY;
        for field in fields {
            // Each named type a field reaches is computed first, so the closure below only
            // reads finished entries.
            for named in field.ty.named_types() {
                def_extent(schema, named.0, computed);
            }
            let known = &*computed;
            total = total.then(type_extent(&field.ty, &|id| {
                known[id].unwrap_or(Extent::EMPTY)
            }));
        }
        total
    };

    let table = Extent {
        min_size: 0,
        max_size: 0,
        min_cost: 1,
        max_cost: 1,
    };
    let extent = match &schema.types[id].kind {
        TypeKind::Struct(fields) => table.then(fields_extent(fields, computed)),
        TypeKind::Enum(_) => Extent::fixed(1),
        TypeKind::Union(variants) => {
            let mut alternatives: Option<Extent> = None;
            for variant in variants {
                let extent = fields_extent(&variant.fields, computed);
                alternatives = Some(alternatives.map_or(extent, |seen| seen.or(extent)));
            }
            let index = Extent::fixed(1);
            index.then(alternatives.unwrap_or(Extent::EMPTY))
        }
        TypeKind::Map { entry, min, max } => {
            let entry = fields_extent(entry, computed);
            let prefix = prefix_size(*max);
            let (min, max) = (u64::from(*min), u64::from(*max));
            Extent {
                min_size: prefix.saturating_add(min.saturating_mul(entry.min_size)),
                max_size: prefix.saturating_add(max.saturating_mul(entry.max_size)),
                min_cost: 1u64.saturating_add(min.saturating_mul(entry.min_cost)),
                max_cost: 1u64.saturating_add(max.saturating_mul(entry.max_cost)),
            }
        }
    };
    computed[id] = Some(extent);
    extent
}

fn type_extent(ty: &Type, named: &dyn Fn(usize) -> Extent) -> Extent {
    match ty {
        Type::Bool => Extent::fixed(1),
        Type::Int { kind, .. } => Extent::fixed(kind.size()),
        Type::Float { kind, .. } => Extent::fixed(kind.size()),
        Type::String { min, max } | Type::Bytes { min, max } => {
            let prefix = prefix_size(*max);
            Extent {
                min_size: prefix + u64::from(*min),
                max_size: prefix + u64::from(*max),
                min_cost: 1,
                max_cost: 1,
            }
        }
        Type::Vector2 => Extent::fixed(8),
        Type::Vector3 => Extent::fixed(12),
        Type::Color3 => Extent::fixed(3),
        Type::CFrame => Extent::fixed(24),
        Type::BrickColor => Extent::fixed(2),
        Type::DateTime => Extent::fixed(8),
        Type::Instance { .. } => Extent::fixed(0),
        Type::Array { element, length } => {
            let element = type_extent(element, named);
            let prefix = match length {
                ArrayLength::Fixed(_) => 0,
                ArrayLength::Range(_, max) => prefix_size(*max),
            };
            let (min, max) = (u64::from(length.min()), u64::from(length.max()));
            Extent {
                min_size: prefix.saturating_add(min.saturating_mul(element.min_size)),
                max_size: prefix.saturating_add(max.saturating_mul(element.max_size)),
                min_cost: 1u64.saturating_add(min.saturating_mul(element.min_cost)),
                max_cost: 1u64.saturating_add(max.saturating_mul(element.max_cost)),
            }
        }
        Type::Optional(inner) => {
            let inner = type_extent(inner, named);
            Extent {
                min_size: 1,
                max_size: inner.max_size.saturating_add(1),
                min_cost: 1,
                max_cost: inner.max_cost.saturating_add(1),
            }
        }
        Type::Named(id) => named(id.0),
    }
}

fn group(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn bytes(size: u64) -> String {
    if size == u64::MAX {
        "more bytes than can be counted".to_owned()
    } else {
        format!("{} bytes", group(size))
    }
}

/// Checks every message against the limits and returns the limits in effect. Returns `None`
/// if anything was reported.
pub fn check(
    schema: &Schema,
    layout: &Layout,
    configured: &ConfiguredLimits,
    config_path: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Limits> {
    let before = diagnostics.len();
    let defaults = Limits::DEFAULT;

    let mut limits = Limits {
        unreliable_packet: configured
            .unreliable_packet
            .unwrap_or(defaults.unreliable_packet),
        reliable_packet_to_server: configured
            .reliable_packet_to_server
            .unwrap_or(defaults.reliable_packet_to_server),
        reliable_packet_to_client: configured
            .reliable_packet_to_client
            .unwrap_or(defaults.reliable_packet_to_client),
        frames_to_server: configured
            .frames_to_server
            .unwrap_or(defaults.frames_to_server),
        frames_to_client: configured
            .frames_to_client
            .unwrap_or(defaults.frames_to_client),
        decode_cost_to_server: configured
            .decode_cost_to_server
            .unwrap_or(defaults.decode_cost_to_server),
        decode_cost_to_client: configured
            .decode_cost_to_client
            .unwrap_or(defaults.decode_cost_to_client),
    };

    for (index, (message, extent)) in schema.messages.iter().zip(&layout.messages).enumerate() {
        let at = |code: Code, text: String| {
            Diagnostic::at(code, message.origin.file, message.origin.span, text)
        };

        if let Some(reply) = layout.reply(index) {
            if reply.max_size > MAX_PAYLOAD {
                diagnostics.push(
                    at(
                        Code::PayloadTooLarge,
                        format!(
                            "the reply to `{}` can need {}, and a payload holds at most {}",
                            message.qualified_name(),
                            bytes(reply.max_size),
                            bytes(MAX_PAYLOAD)
                        ),
                    )
                    .with_help("tighten the bounds of what the request returns"),
                );
            } else if reply.max_size + FRAME_HEADER > limits.reliable_packet_to_client {
                diagnostics.push(Diagnostic::in_path(
                    Code::ConfigLimit,
                    config_path,
                    format!(
                        "`limits.reliable_packet_to_client` is {}, and the reply to `{}` can need {} with its header",
                        group(limits.reliable_packet_to_client),
                        message.qualified_name(),
                        bytes(reply.max_size + FRAME_HEADER)
                    ),
                ));
            }
            if reply.max_cost > limits.decode_cost_to_client {
                diagnostics.push(
                    at(
                        Code::DecodeCostTooHigh,
                        format!(
                            "the reply to `{}` can cost {} to decode, and a packet to the client may cost {}",
                            message.qualified_name(),
                            group(reply.max_cost),
                            group(limits.decode_cost_to_client)
                        ),
                    )
                    .with_help("the cost counts values, so lower the bounds of the arrays involved"),
                );
            }
        }

        if extent.max_size > MAX_PAYLOAD {
            diagnostics.push(
                at(
                    Code::PayloadTooLarge,
                    format!(
                        "`{}` can need {}, and a payload holds at most {}",
                        message.qualified_name(),
                        bytes(extent.max_size),
                        bytes(MAX_PAYLOAD)
                    ),
                )
                .with_help(largest_parts(message, layout)),
            );
            continue;
        }

        let frame = extent.max_size + FRAME_HEADER;
        if message.delivery == Delivery::Unreliable && frame > limits.unreliable_packet {
            diagnostics.push(
                at(
                    Code::UnreliableTooLarge,
                    format!(
                        "unreliable event `{}` can need {} with its header, and an unreliable packet holds {}",
                        message.qualified_name(),
                        bytes(frame),
                        bytes(limits.unreliable_packet)
                    ),
                )
                .with_help(format!(
                    "{}. Tighten the bounds, or make the event reliable",
                    largest_parts(message, layout)
                )),
            );
        }

        let (cost_limit, direction) = match message.from {
            Side::Client => (limits.decode_cost_to_server, "server"),
            Side::Server => (limits.decode_cost_to_client, "client"),
        };
        if extent.max_cost > cost_limit {
            diagnostics.push(
                at(
                    Code::DecodeCostTooHigh,
                    format!(
                        "`{}` can cost {} to decode, and a packet to the {direction} may cost {}",
                        message.qualified_name(),
                        group(extent.max_cost),
                        group(cost_limit)
                    ),
                )
                .with_help("the cost counts values, so lower the bounds of the arrays involved"),
            );
        }

        if message.delivery == Delivery::Reliable {
            match message.from {
                // The default grows to fit the schema. A value the project chose does not.
                Side::Client if configured.reliable_packet_to_server.is_none() => {
                    limits.reliable_packet_to_server = limits.reliable_packet_to_server.max(frame);
                }
                Side::Client if frame > limits.reliable_packet_to_server => {
                    diagnostics.push(Diagnostic::in_path(
                        Code::ConfigLimit,
                        config_path,
                        format!(
                            "`limits.reliable_packet_to_server` is {}, and `{}` can need {} with its header",
                            group(limits.reliable_packet_to_server),
                            message.qualified_name(),
                            bytes(frame)
                        ),
                    ));
                }
                Side::Server if frame > limits.reliable_packet_to_client => {
                    diagnostics.push(Diagnostic::in_path(
                        Code::ConfigLimit,
                        config_path,
                        format!(
                            "`limits.reliable_packet_to_client` is {}, and `{}` can need {} with its header",
                            group(limits.reliable_packet_to_client),
                            message.qualified_name(),
                            bytes(frame)
                        ),
                    ));
                }
                _ => {}
            }
        }
    }

    (diagnostics.len() == before).then_some(limits)
}

/// Names the arguments that take the most room, largest first.
fn largest_parts(message: &Message, layout: &Layout) -> String {
    let mut parts: Vec<(u64, &str)> = message
        .data()
        .iter()
        .map(|argument| (layout.of(&argument.ty).max_size, argument.name.as_str()))
        .collect();
    parts.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let listed: Vec<String> = parts
        .iter()
        .take(3)
        .map(|(size, name)| format!("`{name}` up to {}", bytes(*size)))
        .collect();
    format!("its largest arguments are {}", listed.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_digits() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
        assert_eq!(group(65535), "65,535");
        assert_eq!(group(1234567), "1,234,567");
    }

    #[test]
    fn prefixes_follow_the_upper_bound() {
        assert_eq!(prefix_size(1), 1);
        assert_eq!(prefix_size(255), 1);
        assert_eq!(prefix_size(256), 2);
        assert_eq!(prefix_size(65535), 2);
    }
}
