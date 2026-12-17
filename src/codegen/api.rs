//! The modules a game requires on one side: one for each namespace, the root that gathers
//! them, and the table that routes incoming frames to their decoders.

use std::collections::BTreeSet;

use super::codec::Refs;
use super::luau::{Code, Names, LINE_WIDTH, TAB_WIDTH};
use super::messages::{reply_decoder, reply_encoder};
use super::parts::{self, Slice};
use super::{requires, HEADER};
use crate::config::Budgets;
use crate::layout::{Extent, Layout, Limits};
use crate::model::{Message, Returns, Schema, Side};

const BUFFER: &str = "buffer";

/// Where a frame's payload starts in the scratch buffer.
const PAYLOAD_START: &str = "4";
const FRAME_HEADER: u64 = 4;

/// Whether the protocol marks the message as carrying references.
fn carries_references(schema: &Schema, message: &Message) -> bool {
    schema.sends_references(message) || schema.replies_with_references(message)
}

/// Whether a message's sending functions encode it in the batch it leaves in. It has to be
/// batched, and its largest frame has to fit a packet, so that a batch two packets long
/// always has room behind what it holds.
fn encodes_in_place(message: &Message, extent: Extent, limits: &Limits) -> bool {
    message.batch && extent.max_size + FRAME_HEADER <= limits.unreliable_packet
}

/// The namespaces that have a public module, which are those that declare an event.
pub fn namespaces(schema: &Schema) -> Vec<&str> {
    let unique: BTreeSet<&str> = schema
        .messages
        .iter()
        .map(|message| message.namespace.as_str())
        .collect();
    unique.into_iter().collect()
}

/// The events of one namespace on one side, or of one part of it. For a whole namespace
/// this is its public module.
#[allow(clippy::too_many_arguments)]
pub fn namespace_module(
    schema: &Schema,
    layout: &Layout,
    limits: &Limits,
    ids: &[u32],
    slice: &Slice,
    side: Side,
    shared: &str,
    request_timeout_ms: u64,
) -> String {
    let namespace = slice.namespace;
    let messages: Vec<(u32, &Message, Extent)> = slice
        .messages
        .iter()
        .map(|&index| (ids[index], &schema.messages[index], layout.messages[index]))
        .collect();

    // Arguments keep their names in public signatures, so the module's own locals are
    // named around them.
    let mut module_names = Names::new();
    for (_, message, _) in &messages {
        for argument in message.data() {
            module_names.reserve(&argument.name);
        }
    }
    // An argument of that name hides the library from the function it belongs to.
    let shadows_buffer = messages.iter().any(|(_, message, _)| {
        message
            .data()
            .iter()
            .any(|argument| argument.name == BUFFER)
    });
    let locals = Locals {
        shared: module_names.fresh("shared"),
        transport: module_names.fresh("transport"),
        messages: module_names.fresh("messages"),
        scratch: module_names.fresh("SCRATCH"),
        batch: module_names.fresh("BATCH"),
        wire: module_names.fresh("wire"),
        buffer: if shadows_buffer {
            module_names.fresh(BUFFER)
        } else {
            BUFFER.to_owned()
        },
        table: module_names.fresh(namespace),
    };

    let mut refs = Refs::new(schema, None);
    refs.name_types_locals(&mut module_names);
    let mut code = Code::new();
    let mut types = Code::new();
    let mut uses = Uses::default();
    for (id, message, extent) in &messages {
        if let Some(request) = &message.request {
            request_types(
                &mut types,
                &mut refs,
                &module_names,
                &locals.transport,
                message,
                &request.returns,
                side,
            );
            let mut writer = Event {
                code: &mut code,
                refs: &mut refs,
                module_names: &module_names,
                locals: &locals,
                message,
                extent: *extent,
                limits,
                in_place: false,
                uses: &mut uses,
                id: *id,
                references: carries_references(schema, message),
            };
            match side {
                Side::Client => {
                    let timeout_ms = request.timeout_ms.unwrap_or(request_timeout_ms);
                    writer.call(request.returns != Returns::Nothing, timeout_ms);
                }
                Side::Server => writer.handle(),
            }
            continue;
        }
        let mut writer = Event {
            code: &mut code,
            refs: &mut refs,
            module_names: &module_names,
            locals: &locals,
            message,
            extent: *extent,
            limits,
            in_place: encodes_in_place(message, *extent, limits),
            uses: &mut uses,
            id: *id,
            references: carries_references(schema, message),
        };
        if message.from == side {
            match side {
                Side::Client => writer.fire(Target::Server),
                Side::Server => {
                    writer.fire(Target::Player);
                    writer.fire(Target::All);
                    writer.fire(Target::List);
                }
            }
        } else {
            writer.on(side);
        }
    }
    // A server that answers a request encodes the reply.
    let sends = messages
        .iter()
        .any(|(_, message, _)| message.from == side || message.request.is_some());

    let mut out = format!("{HEADER}\n");
    // A module that only listens, for events without named types, needs nothing shared.
    if sends || !refs.type_imports.is_empty() {
        out.push_str(&format!("local {} = {shared}\n\n", locals.shared));
    }
    let mut lines = vec![format!(
        "local {} = require({}.Transport)",
        locals.transport,
        slice.up()
    )];
    // A module that only listens encodes nothing.
    if sends {
        lines.push(format!(
            "local {} = require({}.Messages.{})",
            locals.messages,
            locals.shared,
            slice.instance_path()
        ));
    }
    for import in &refs.type_imports {
        lines.push(format!(
            "local {} = require({}.Types.{import})",
            refs.types_name(import),
            locals.shared
        ));
    }
    if uses.scratch || uses.cost {
        lines.push(format!(
            "local {} = require({}.Runtime.Wire)",
            locals.wire, locals.shared
        ));
    }
    out.push_str(&requires(lines));
    out.push('\n');
    out.push_str(&types.finish());
    let mut constants = Vec::new();
    if uses.batch {
        let member = match side {
            Side::Server => "SharedBatch",
            Side::Client => "Batch",
        };
        constants.push(format!(
            "local {} = {}.{member}\n",
            locals.batch, locals.transport
        ));
    }
    if uses.library {
        constants.push(format!("local {} = {BUFFER}\n", locals.buffer));
    }
    if uses.scratch {
        constants.push(format!(
            "local {} = {}.Scratch\n",
            locals.scratch, locals.wire
        ));
    }
    if !constants.is_empty() {
        out.push_str(&constants.concat());
        out.push('\n');
    }

    // The functions are members of these tables, not locals, because a Luau scope holds at
    // most 200 locals and a namespace can have more events than that.
    let events: Vec<String> = messages
        .iter()
        .map(|(_, message, _)| format!("{} = {{}}", message.name))
        .collect();
    let mut head = Code::new();
    head.table(&format!("local {} = {{", locals.table), &events, "}");
    head.blank();
    out.push_str(&head.finish());
    out.push_str(&code.finish());

    let mut tail = Code::new();
    for (_, message, _) in &messages {
        tail.line(&format!("table.freeze({}.{})", locals.table, message.name));
    }
    tail.blank();
    tail.line(&format!("return table.freeze({})", locals.table));
    out.push_str(&tail.finish());
    out
}

/// The message's arguments as parameters, and the names in scope beside them.
fn parameters(refs: &mut Refs, module_names: &Names, message: &Message) -> (Vec<String>, Names) {
    let mut names = module_names.clone();
    let parameters = message
        .data()
        .iter()
        .map(|argument| {
            names.reserve(&argument.name);
            format!("{}: {}", argument.name, refs.type_text(&argument.ty))
        })
        .collect();
    (parameters, names)
}

/// Exports the types a game writes a request's code with: the table it returns, if that is
/// a tuple, and on the client the call's result or on the server the handler.
fn request_types(
    types: &mut Code,
    refs: &mut Refs,
    module_names: &Names,
    transport: &str,
    message: &Message,
    returns: &Returns,
    side: Side,
) {
    refs.record_alias(types, "export type", &message.name, returns);
    let value = refs.returns_text(&message.name, returns);
    match (side, value) {
        (Side::Client, Some(value)) => {
            types.generic_type(
                &format!("export type {}Result", message.name),
                &format!("{transport}.Result"),
                &value,
            );
            types.blank();
        }
        (Side::Client, None) => {}
        (Side::Server, value) => {
            let (mut parameters, mut names) = parameters(refs, module_names, message);
            let player = names.fresh("player");
            parameters.insert(0, format!("{player}: Player"));
            types.function_type(
                &format!("export type {}Handler", message.name),
                &parameters,
                value.as_deref().unwrap_or("()"),
            );
            types.blank();
        }
    }
}

struct Locals {
    shared: String,
    transport: String,
    messages: String,
    scratch: String,
    /// The batch that sends to the server, or to every player, are encoded in.
    batch: String,
    wire: String,
    /// The buffer library, under another name when an argument is called `buffer`.
    buffer: String,
    /// The table the module returns.
    table: String,
}

/// What the sending functions written so far refer to.
#[derive(Default)]
struct Uses {
    scratch: bool,
    batch: bool,
    /// The wire helpers: the decode cost an encoder adds up, for a message whose cost
    /// depends on its values, and the list of instances a message refers to.
    cost: bool,
    /// The buffer library under another name.
    library: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Server,
    Player,
    All,
    List,
}

struct Event<'a, 'r> {
    code: &'r mut Code,
    refs: &'r mut Refs<'a>,
    module_names: &'r Names,
    locals: &'r Locals,
    message: &'a Message,
    extent: Extent,
    limits: &'r Limits,
    in_place: bool,
    uses: &'r mut Uses,
    id: u32,
    /// Whether the message or its reply can carry Instance references.
    references: bool,
}

impl Event<'_, '_> {
    /// Starts the list of instances an encoder adds to. The transport queues that list
    /// with every frame of a message that is marked as carrying references, so each of
    /// those starts it, whichever direction its references travel. An encoder that threw
    /// may have left some behind.
    fn clear_references(&mut self) {
        if self.references {
            self.uses.cost = true;
            self.code
                .line(&format!("{}.ClearReferences()", self.locals.wire));
        }
    }

    /// The message's arguments as parameters, and the names in scope beside them.
    fn parameters(&mut self) -> (Vec<String>, Names) {
        parameters(self.refs, self.module_names, self.message)
    }

    fn member(&self, name: &str) -> String {
        format!(
            "function {}.{}.{name}",
            self.locals.table, self.message.name
        )
    }

    /// The buffer library, under its own name wherever it can be, because a call through
    /// another name is not compiled as a built-in.
    fn library(&mut self) -> String {
        let hidden = self
            .message
            .arguments
            .iter()
            .any(|argument| argument.name == BUFFER);
        if hidden {
            self.uses.library = true;
            self.locals.buffer.clone()
        } else {
            BUFFER.to_owned()
        }
    }

    /// Writes a sending function that encodes the frame behind the frames its batch
    /// holds. Nothing in the runtime is called for a frame that fits beside them, and a
    /// value that fails validation leaves the batch as it was.
    fn fire_in_place(&mut self, target: Target) {
        let transport = &self.locals.transport;
        let wire = &self.locals.wire;
        let (mut parameters, mut names) = self.parameters();
        let player = (target == Target::Player).then(|| {
            let player = names.fresh("player");
            parameters.insert(0, format!("{player}: Player"));
            player
        });
        let (member, returns, nothing) = match target {
            Target::All => (
                "FireAll",
                format!("(boolean, {transport}.MultiSendError?, {transport}.SendFailures?)"),
                ", nil",
            ),
            _ => ("Fire", format!("(boolean, {transport}.SendError?)"), ""),
        };
        self.code
            .function(&self.member(member), &parameters, &returns);

        let batch = names.fresh("batch");
        let start = names.fresh("start");
        let frame_end = names.fresh("frameEnd");
        match &player {
            Some(player) => {
                let reason = names.fresh("reason");
                // Without the annotation the old type solver widens the reason to a string.
                self.code.line(&format!(
                    "local {batch}, {reason}: {transport}.SendError? = {transport}.BatchFor({player})"
                ));
                self.code.open(&format!("if not {batch} then"));
                self.code.line(&format!("return false, {reason}"));
                self.code.close("end");
            }
            None => {
                self.uses.batch = true;
                self.code
                    .line(&format!("local {batch} = {}", self.locals.batch));
                self.code.open(&format!("if not {batch}.Open then"));
                self.code
                    .line(&format!("return false, {transport}.StateError(){nothing}"));
                self.code.close("end");
            }
        }
        self.code.line(&format!("local {start} = {batch}.Size"));

        let extent = self.extent;
        let (frames, decode_cost) = match target {
            Target::Server => (
                self.limits.frames_to_server,
                self.limits.decode_cost_to_server,
            ),
            _ => (
                self.limits.frames_to_client,
                self.limits.decode_cost_to_client,
            ),
        };
        // A message of one size and one cost joins the frame before it when that is a frame
        // of the same message: the payload alone, and a longer length in that frame.
        let size = extent.min_size;
        let joins = size > 0
            && size == extent.max_size
            && extent.min_cost == extent.max_cost
            && extent.min_cost <= decode_cost
            && size <= self.limits.unreliable_packet;
        if joins {
            let cost = extent.min_cost;
            self.code.if_all(&[
                format!("{batch}.Run == {}", self.id),
                format!("{start} <= {}", self.limits.unreliable_packet - size),
                format!("{batch}.Messages < {frames}"),
                format!("{batch}.Cost <= {}", decode_cost - cost),
            ]);
            let data = format!("{batch}.Data");
            let mut arguments = vec![data.as_str(), start.as_str()];
            arguments.extend(
                self.message
                    .arguments
                    .iter()
                    .map(|argument| argument.name.as_str()),
            );
            self.code.call(
                "",
                &format!("{}.Encode{}", self.locals.messages, self.message.name),
                &arguments,
            );
            let length = if size >= FRAME_HEADER {
                format!("{start} + {} - {batch}.RunAt", size - FRAME_HEADER)
            } else {
                format!("{start} - {} - {batch}.RunAt", FRAME_HEADER - size)
            };
            let library = self.library();
            self.code.call(
                "",
                &format!("{library}.writeu16"),
                &[&data, &format!("{batch}.RunAt + 2"), &length],
            );
            self.code.line(&format!("{batch}.Size = {start} + {size}"));
            self.code.line(&format!("{batch}.Messages += 1"));
            self.code.line(&format!("{batch}.Cost += {cost}"));
            self.code.line(&format!("return true, nil{nothing}"));
            self.code.close("end");
        }

        let cost = if extent.min_cost == extent.max_cost {
            extent.min_cost.to_string()
        } else {
            self.uses.cost = true;
            self.code.line(&format!("{wire}.ClearCost()"));
            names.fresh("cost")
        };
        let data = format!("{batch}.Data");
        let payload = format!("{start} + {FRAME_HEADER}");
        let mut arguments = vec![data.as_str(), payload.as_str()];
        arguments.extend(
            self.message
                .arguments
                .iter()
                .map(|argument| argument.name.as_str()),
        );
        let encode = format!("{}.Encode{}", self.locals.messages, self.message.name);
        let library = self.library();
        if extent.min_size == extent.max_size {
            // The two fields of the header as one write: the ID, then the length.
            let header = u64::from(self.id) + (extent.min_size << 16);
            self.code.call("", &encode, &arguments);
            self.code.call(
                "",
                &format!("{library}.writeu32"),
                &[&data, &start, &header.to_string()],
            );
            self.code.line(&format!(
                "local {frame_end} = {start} + {}",
                extent.min_size + FRAME_HEADER
            ));
        } else {
            self.code
                .call(&format!("local {frame_end} = "), &encode, &arguments);
            self.code.call(
                "",
                &format!("{library}.writeu16"),
                &[&data, &start, &self.id.to_string()],
            );
            self.code.call(
                "",
                &format!("{library}.writeu16"),
                &[
                    &data,
                    &format!("{start} + 2"),
                    &format!("{frame_end} - {start} - {FRAME_HEADER}"),
                ],
            );
        }
        if extent.min_cost != extent.max_cost {
            self.code.line(&format!(
                "local {cost} = {} + {wire}.Cost()",
                extent.min_cost
            ));
        }

        self.code.if_any(&[
            format!("{frame_end} > {}", self.limits.unreliable_packet),
            format!("{batch}.Messages >= {frames}"),
            format!("{batch}.Cost + {cost} > {decode_cost}"),
        ]);
        match &player {
            Some(player) => self.code.call(
                "",
                &format!("{transport}.Overflow"),
                &[player, &start, &frame_end, &cost],
            ),
            None => {
                let overflow = match target {
                    Target::All => "OverflowAll",
                    _ => "Overflow",
                };
                self.code.call(
                    "",
                    &format!("{transport}.{overflow}"),
                    &[&start, &frame_end, &cost],
                );
            }
        }
        self.code.line(&format!("return true, nil{nothing}"));
        self.code.close("end");
        let run = if joins {
            self.id.to_string()
        } else {
            "-1".to_owned()
        };
        self.code.line(&format!("{batch}.Run = {run}"));
        self.code.line(&format!("{batch}.RunAt = {start}"));
        self.code.line(&format!("{batch}.Size = {frame_end}"));
        self.code.line(&format!("{batch}.Messages += 1"));
        self.code.line(&format!("{batch}.Cost += {cost}"));
        self.code.line(&format!("return true, nil{nothing}"));
        self.code.close("end");
        self.code.blank();
    }

    /// Writes one sending function.
    fn fire(&mut self, target: Target) {
        if self.in_place && target != Target::List {
            return self.fire_in_place(target);
        }
        self.uses.scratch = true;
        let (member, begin, commit) = match target {
            Target::Server => ("Fire", "StateError", "Commit"),
            Target::Player => ("Fire", "Begin", "Commit"),
            Target::All => ("FireAll", "StateError", "CommitAll"),
            Target::List => ("FireList", "BeginList", "CommitList"),
        };
        let transport = &self.locals.transport;
        let (mut parameters, mut names) = self.parameters();

        let recipient = match target {
            Target::Player => {
                let player = names.fresh("player");
                parameters.insert(0, format!("{player}: Player"));
                Some(player)
            }
            Target::List => {
                let players = names.fresh("players");
                parameters.insert(
                    0,
                    format!("{players}: {}.Recipients", self.locals.transport),
                );
                Some(players)
            }
            Target::Server | Target::All => None,
        };
        let single = matches!(target, Target::Server | Target::Player);
        let returns = if single {
            format!("(boolean, {transport}.SendError?)")
        } else {
            format!("(boolean, {transport}.MultiSendError?, {transport}.SendFailures?)")
        };
        self.code
            .function(&self.member(member), &parameters, &returns);

        let reason = names.fresh("reason");
        let frame_end = names.fresh("frameEnd");
        let recipients: Vec<&str> = recipient.as_deref().into_iter().collect();
        // Without the annotation the old type solver widens the reason to a string.
        self.code.call(
            &format!("local {reason}: {transport}.SendError? = "),
            &format!("{transport}.{begin}"),
            &recipients,
        );
        self.code.open(&format!("if {reason} then"));
        self.code.line(&if single {
            format!("return false, {reason}")
        } else {
            format!("return false, {reason}, nil")
        });
        self.code.close("end");

        // An encoder adds up decode cost only for a message whose cost depends on its
        // values. The cost of any other is known here.
        let extent = self.extent;
        let cost = if extent.min_cost == extent.max_cost {
            extent.min_cost.to_string()
        } else {
            self.uses.cost = true;
            let wire = &self.locals.wire;
            self.code.line(&format!("{wire}.ClearCost()"));
            format!("{} + {wire}.Cost()", extent.min_cost)
        };
        self.clear_references();
        let mut arguments = vec![self.locals.scratch.as_str(), PAYLOAD_START];
        arguments.extend(
            self.message
                .arguments
                .iter()
                .map(|argument| argument.name.as_str()),
        );
        self.code.call(
            &format!("local {frame_end} = "),
            &format!("{}.Encode{}", self.locals.messages, self.message.name),
            &arguments,
        );
        self.code.call(
            "return ",
            &format!("{transport}.{commit}"),
            &[&self.id.to_string(), &frame_end, &cost],
        );
        self.code.close("end");
        self.code.blank();
    }

    /// Writes the function a client calls a request with. It yields until the reply, the
    /// timeout or the end of the instance, whichever is first.
    fn call(&mut self, has_value: bool, timeout_ms: u64) {
        self.uses.scratch = true;
        let transport = &self.locals.transport;
        let (parameters, mut names) = self.parameters();
        let returns = if has_value {
            format!("{}Result", self.message.name)
        } else {
            format!("{transport}.Done")
        };
        self.code
            .function(&self.member("CallAsync"), &parameters, &returns);

        let call = names.fresh("call");
        let failure = names.fresh("failure");
        let frame_end = names.fresh("frameEnd");
        self.code.line(&format!(
            "local {call}, {failure} = {transport}.BeginCall()"
        ));
        self.code.open(&format!("if not {call} then"));
        self.code.line(&format!("return {failure} :: any"));
        self.code.close("end");

        let extent = self.extent;
        let cost = if extent.min_cost == extent.max_cost {
            extent.min_cost.to_string()
        } else {
            self.uses.cost = true;
            let wire = &self.locals.wire;
            self.code.line(&format!("{wire}.ClearCost()"));
            format!("{} + {wire}.Cost()", extent.min_cost)
        };
        self.clear_references();
        let mut arguments = vec![self.locals.scratch.as_str(), PAYLOAD_START, call.as_str()];
        arguments.extend(
            self.message
                .data()
                .iter()
                .map(|argument| argument.name.as_str()),
        );
        self.code.call(
            &format!("local {frame_end} = "),
            &format!("{}.Encode{}", self.locals.messages, self.message.name),
            &arguments,
        );
        let seconds = if timeout_ms % 1000 == 0 {
            (timeout_ms / 1000).to_string()
        } else {
            format!("{}", timeout_ms as f64 / 1000.0)
        };
        self.code.call(
            "return ",
            &format!("{transport}.CallAsync"),
            &[&self.id.to_string(), &call, &frame_end, &cost, &seconds],
        );
        self.code.close("end");
        self.code.blank();
    }

    /// Writes the function a server gives a request its handler with.
    fn handle(&mut self) {
        self.code.function(
            &self.member("Handle"),
            &[format!("handler: {}Handler", self.message.name)],
            "() -> ()",
        );
        self.code.call(
            "return ",
            &format!("{}.Handle", self.locals.transport),
            &[
                &self.id.to_string(),
                "handler",
                &format!("{}.{}", self.locals.messages, reply_encoder(self.message)),
            ],
        );
        self.code.close("end");
        self.code.blank();
    }

    /// Writes the listening function.
    fn on(&mut self, side: Side) {
        let (mut parameters, mut names) = self.parameters();
        if side == Side::Server {
            let player = names.fresh("player");
            parameters.insert(0, format!("{player}: Player"));
        }
        self.code
            .function_taking_callback(&self.member("On"), "listener", &parameters, "() -> ()");
        self.code.line(&format!(
            "return {}.On({}, listener)",
            self.locals.transport, self.id
        ));
        self.code.close("end");
        self.code.blank();
    }
}

/// The public module of a namespace that is generated in parts: one line for each event,
/// which refers to the part that holds it, and the types of its requests. Those are written
/// out again and not taken from the parts: naming a part's type takes a local for the part,
/// and a Luau scope holds at most 200.
pub fn index_module(schema: &Schema, slices: &[&Slice], side: Side, shared: &str) -> String {
    let modules: Vec<String> = slices
        .iter()
        .filter_map(|slice| slice.part)
        .map(|part| {
            let name = parts::part_name(part);
            format!("{name} = require(script.{name})")
        })
        .collect();
    let mut events: Vec<(usize, String)> = slices
        .iter()
        .flat_map(|slice| {
            let part = parts::part_name(slice.part.unwrap_or_default());
            slice.messages.iter().map(move |&index| {
                let name = &schema.messages[index].name;
                (index, format!("{name} = parts.{part}.{name}"))
            })
        })
        .collect();
    events.sort();

    let mut names = Names::new();
    let mut fresh = |name: &str| names.fresh(name);
    let (shared_local, transport, parts) = (fresh("shared"), fresh("transport"), fresh("parts"));
    let mut refs = Refs::new(schema, None);
    refs.name_types_locals(&mut names);
    let mut types = Code::new();
    let mut uses_transport = false;
    for (index, _) in &events {
        let message = &schema.messages[*index];
        if let Some(request) = &message.request {
            uses_transport |= side == Side::Client && request.returns != Returns::Nothing;
            request_types(
                &mut types,
                &mut refs,
                &names,
                &transport,
                message,
                &request.returns,
                side,
            );
        }
    }

    let mut out = format!("{HEADER}\n");
    if !refs.type_imports.is_empty() {
        out.push_str(&format!("local {shared_local} = {shared}\n\n"));
    }
    let mut lines = Vec::new();
    if uses_transport {
        lines.push(format!(
            "local {transport} = require(script.Parent.Transport)"
        ));
    }
    for import in &refs.type_imports {
        lines.push(format!(
            "local {} = require({shared_local}.Types.{import})",
            refs.types_name(import)
        ));
    }
    if !lines.is_empty() {
        out.push_str(&requires(lines));
        out.push('\n');
    }
    out.push_str(&types.finish());

    let events: Vec<String> = events.into_iter().map(|(_, entry)| entry).collect();
    let mut code = Code::new();
    code.table(&format!("local {parts} = {{"), &modules, "}");
    code.blank();
    code.table("return table.freeze({", &events, "})");
    out.push_str(&code.finish());
    out
}

/// The root module of one side: the lifecycle functions and every namespace.
pub fn root_module(schema: &Schema, side: Side) -> String {
    let namespaces = namespaces(schema);
    let mut out = format!("{HEADER}\n");
    out.push_str("local transport = require(script.Transport)\n\n");

    let (types, members): (&[&str], &[&str]) = match side {
        Side::Server => (
            &[
                "State",
                "SendError",
                "MultiSendError",
                "SendFailures",
                "RefuseReason",
                "Recipients",
            ],
            &[
                "Start",
                "Destroy",
                "Flush",
                "State",
                "IsReady",
                "Except",
                "Error",
                "OnPlayerReady",
                "OnPlayerRefused",
            ],
        ),
        Side::Client => (
            &[
                "State",
                "StartError",
                "ReadyError",
                "SendError",
                "RequestError",
            ],
            &[
                "StartAsync",
                "WaitUntilReadyAsync",
                "Destroy",
                "Flush",
                "State",
                "Error",
            ],
        ),
    };
    for name in types {
        out.push_str(&format!("export type {name} = transport.{name}\n"));
    }
    out.push('\n');

    let mut entries: Vec<String> = members
        .iter()
        .map(|member| format!("{member} = transport.{member}"))
        .collect();
    for namespace in &namespaces {
        entries.push(namespace_entry(namespace));
    }
    let mut code = Code::new();
    code.table("return table.freeze({", &entries, "})");
    out.push_str(&code.finish());
    out
}

/// A namespace's entry in the root module's table. StyLua breaks the call when the entry
/// and its comma pass the line width.
fn namespace_entry(namespace: &str) -> String {
    let one_line = format!("{namespace} = require(script.{namespace})");
    if TAB_WIDTH + one_line.chars().count() + ",".len() <= LINE_WIDTH {
        one_line
    } else {
        format!("{namespace} = require(\n\t\tscript.{namespace}\n\t)")
    }
}

/// The routes of one side, as paths below its directory and their contents. A schema with
/// more messages than one index part holds gets a module for each part that has a message
/// this side receives, and one that joins them.
pub fn routes_modules(
    schema: &Schema,
    ids: &[u32],
    slices: &[Slice],
    side: Side,
    shared: &str,
    budgets: &Budgets,
) -> Vec<(String, String)> {
    let blocks = parts::index_parts(ids);
    if blocks.is_empty() {
        let module = routes_module(schema, ids, slices, side, shared, budgets, None);
        return vec![("Routes".to_owned(), module)];
    }
    let blocks: Vec<u32> =
        blocks
            .into_iter()
            .filter(|block| {
                schema.messages.iter().zip(ids).any(|(message, id)| {
                    receives(side, message) && parts::index_part_of(*id) == *block
                })
            })
            .collect();
    let mut modules = vec![(
        "Routes/init".to_owned(),
        routes_index(&blocks, side, budgets),
    )];
    for block in blocks {
        modules.push((
            format!("Routes/{}", parts::part_name(block)),
            routes_module(schema, ids, slices, side, shared, budgets, Some(block)),
        ));
    }
    modules
}

/// Whether a side decodes frames with a message's ID: the other side's events, and for the
/// client the replies to its own requests.
fn receives(side: Side, message: &Message) -> bool {
    message.from != side || message.request.is_some()
}

fn decoder_type(code: &mut Code) {
    code.line("type Decoder = (b: buffer, offset: number, limit: number) -> ...any");
    code.blank();
}

fn rate_type(code: &mut Code) {
    code.table(
        "export type Rate = {",
        &["PerSecond: number".to_owned(), "Burst: number".to_owned()],
        "}",
    );
    code.blank();
}

/// What the server takes from a player in a second, for the transport to read.
fn budgets_table(code: &mut Code, budgets: &Budgets) {
    code.table(
        "local budgets = table.freeze({",
        &[
            format!("PacketsPerSecond = {}", budgets.packets_per_second),
            format!("BytesPerSecond = {}", budgets.bytes_per_second),
            format!("MessagesPerSecond = {}", budgets.messages_per_second),
            format!("DecodeCostPerSecond = {}", budgets.decode_cost_per_second),
            format!(
                "InstanceDecodeCostPerSecond = {}",
                budgets.instance_decode_cost_per_second
            ),
        ],
        "})",
    );
    code.blank();
}

/// The module that joins the parts of one side's routes.
fn routes_index(blocks: &[u32], side: Side, budgets: &Budgets) -> String {
    let mut code = Code::new();
    decoder_type(&mut code);
    if side == Side::Server {
        rate_type(&mut code);
    }
    code.line("local decoders: { [number]: Decoder } = {}");
    if side == Side::Server {
        code.line("local rates: { [number]: Rate } = {}");
    }
    let requires: Vec<String> = blocks
        .iter()
        .map(|block| format!("require(script.{})", parts::part_name(*block)))
        .collect();
    // A side that receives nothing has no parts, and an empty table gives the loop no type.
    if !requires.is_empty() {
        code.table("local parts = {", &requires, "}");
        code.open("for _, part in parts do");
        code.open("for id, decoder in part.Decoders do");
        code.line("decoders[id] = decoder");
        code.close("end");
        if side == Side::Server {
            code.open("for id, rate in part.Rates do");
            code.line("rates[id] = rate");
            code.close("end");
        }
        code.close("end");
    }
    code.blank();

    let mut entries = vec!["Decoders = decoders".to_owned()];
    if side == Side::Server {
        entries.push("Rates = rates".to_owned());
        budgets_table(&mut code, budgets);
        entries.push("Budgets = budgets".to_owned());
    }
    code.table("return table.freeze({", &entries, "})");
    format!("{HEADER}\n{}", code.finish())
}

/// The decoders of the messages one side receives, by message ID. The server's also holds
/// its budgets and the rate each event is limited to, which is policy the client has no use
/// for. With `part`, only the messages of that index part, and no budgets.
fn routes_module(
    schema: &Schema,
    ids: &[u32],
    slices: &[Slice],
    side: Side,
    shared: &str,
    budgets: &Budgets,
    part: Option<u32>,
) -> String {
    // Each received message with the module that holds its decoder.
    let mut received: Vec<(u32, &Message, &Slice)> = slices
        .iter()
        .flat_map(|slice| {
            slice
                .messages
                .iter()
                .map(move |&index| (ids[index], &schema.messages[index], slice))
        })
        .filter(|(id, message, _)| {
            receives(side, message) && part.is_none_or(|part| parts::index_part_of(*id) == part)
        })
        .collect();
    received.sort_by_key(|(id, _, _)| *id);
    // The slices are in order of namespace and then part.
    let used: Vec<&Slice> = slices
        .iter()
        .filter(|slice| received.iter().any(|(_, _, home)| *home == *slice))
        .collect();

    let mut out = format!("{HEADER}\n");
    if !used.is_empty() {
        out.push_str(&format!("local shared = {shared}\n\n"));
    }

    let mut code = Code::new();
    if !used.is_empty() {
        let mut modules: Vec<String> = Vec::new();
        let mut index = 0;
        while index < used.len() {
            let namespace = used[index].namespace;
            let count = used[index..]
                .iter()
                .take_while(|slice| slice.namespace == namespace)
                .count();
            let group = &used[index..index + count];
            index += count;
            if group[0].part.is_none() {
                modules.push(require_entry(namespace, group[0], 1));
                continue;
            }
            let mut entry = format!("{namespace} = {{\n");
            for slice in group {
                let name = parts::part_name(slice.part.unwrap_or_default());
                entry.push_str(&format!("\t\t{},\n", require_entry(&name, slice, 2)));
            }
            entry.push_str("\t}");
            modules.push(entry);
        }
        code.table("local messages = {", &modules, "}");
        code.blank();
    }
    decoder_type(&mut code);
    let decoders: Vec<String> = received
        .iter()
        .map(|(id, message, slice)| {
            // Without the cast the new type solver checks every entry against the table's
            // type at once, and gives up on a schema of a few hundred messages.
            let decoder = if message.from == side {
                reply_decoder(message)
            } else {
                format!("Decode{}", message.name)
            };
            format!(
                "[{id}] = messages.{}.{decoder} :: Decoder",
                slice.instance_path()
            )
        })
        .collect();
    code.table("local decoders: { [number]: Decoder } = {", &decoders, "}");
    code.blank();

    let mut entries = vec!["Decoders = decoders".to_owned()];
    if side == Side::Server {
        rate_type(&mut code);
        let rates: Vec<String> = received
            .iter()
            .map(|(id, message, _)| {
                let (per_second, burst) = match message.rate {
                    Some(rate) if rate.period_ms == 1_000 => {
                        (rate.count.to_string(), u64::from(rate.count))
                    }
                    Some(rate) => (
                        format!(
                            "{:?}",
                            f64::from(rate.count) * 1_000.0 / f64::from(rate.period_ms)
                        ),
                        u64::from(rate.count),
                    ),
                    None => (budgets.event_rate.to_string(), budgets.event_rate),
                };
                format!("[{id}] = {{ PerSecond = {per_second}, Burst = {burst} }}")
            })
            .collect();
        code.table("local rates: { [number]: Rate } = {", &rates, "}");
        code.blank();
        entries.push("Rates = rates".to_owned());
        if part.is_none() {
            budgets_table(&mut code, budgets);
            entries.push("Budgets = budgets".to_owned());
        }
    }
    code.table("return table.freeze({", &entries, "})");
    out.push_str(&code.finish());
    out
}

/// A table entry that requires a slice's message module, written at a depth of `tabs`.
fn require_entry(key: &str, slice: &Slice, tabs: usize) -> String {
    let module = format!("shared.Messages.{}", slice.instance_path());
    let entry = format!("{key} = require({module})");
    // The tabs before the entry count four columns each, and a comma follows it.
    if entry.len() + tabs * 4 < LINE_WIDTH {
        entry
    } else {
        let inner = "\t".repeat(tabs + 1);
        let outer = "\t".repeat(tabs);
        format!("{key} = require(\n{inner}{module}\n{outer})")
    }
}
