//! The message module of one namespace, or of one part of it: an encoder and a decoder
//! for each of its events.
//!
//! These are apart from the type codecs because an event can use types from any namespace,
//! while the types of two namespaces cannot depend on each other.

use super::codec::{Body, Refs};
use super::luau::{Code, Names};
use super::parts::Slice;
use super::{requires, HEADER};
use crate::layout::{Layout, REPLY_HEADER};
use crate::model::{Message, Returns, Schema};

/// The statuses a reply can carry besides 0, which is success: no handler, a handler that
/// failed, a request over its rate and a server with no room to run the handler.
pub const REPLY_STATUSES: u64 = 4;

/// What a parameter is called when the body does not refer to it.
fn unused(name: &str) -> String {
    format!("_{name}")
}

fn parameter(name: &str, used: bool) -> String {
    if used {
        name.to_owned()
    } else {
        unused(name)
    }
}

/// The functions of a request's reply. A message's own start with `Encode` and `Decode`, so
/// no message can be named to take one of these.
pub fn reply_encoder(message: &Message) -> String {
    format!("Write{}Reply", message.name)
}

pub fn reply_decoder(message: &Message) -> String {
    format!("Read{}Reply", message.name)
}

/// The codec of a request's reply. The encoder writes the value alone, because the
/// transport writes the call number and the status in front of it. The decoder reads all
/// three, and a reply that carries a failure has no value.
#[allow(clippy::too_many_arguments)]
fn reply_codec<'a>(
    code: &mut Code,
    refs: &mut Refs<'a>,
    layout: &'a Layout,
    module_names: &Names,
    (wire, table): (&str, &str),
    message: &'a Message,
    returns: &'a Returns,
    min_cost: u64,
) {
    let what = format!("the reply to {}", message.qualified_name());
    refs.record_alias(code, "type", &message.name, returns);
    let value_type = refs.returns_text(&message.name, returns);

    let mut names = module_names.clone();
    let b = names.fresh("b");
    names.reserve(&unused(&b));
    let offset = names.fresh("offset");
    let value = names.fresh("value");
    let mut parameters = vec![String::new(), format!("{offset}: number")];
    if let Some(value_type) = &value_type {
        parameters.push(format!("{value}: {value_type}"));
    }
    let mut inner = Code::body();
    let mut body = Body::new(&mut inner, names, refs, layout, wire, &b, &offset, "");
    match returns {
        Returns::Nothing => {}
        Returns::Value(ty) => body.write(ty, &value, &what),
        Returns::Record(fields) => {
            body.check_table(&value, &what);
            body.write_fields(fields, &value, &format!("{what}, "));
        }
    }
    let end = body.at();
    let (uses_buffer, _) = body.uses();
    inner.line(&format!("return {end}"));
    parameters[0] = format!("{}: buffer", parameter(&b, uses_buffer));
    code.function(
        &format!("function {table}.{}", reply_encoder(message)),
        &parameters,
        "number",
    );
    code.append(inner);
    code.close("end");
    code.blank();

    let mut names = module_names.clone();
    let b = names.fresh("b");
    names.reserve(&unused(&b));
    let offset = names.fresh("offset");
    let limit = names.fresh("limit");
    names.reserve(&unused(&limit));
    let call = names.fresh("call");
    let status = names.fresh("status");
    let mut returned = vec![
        "number".to_owned(),
        "number".to_owned(),
        "number".to_owned(),
    ];
    if let Some(value_type) = &value_type {
        returned.push(if value_type.ends_with('?') {
            value_type.clone()
        } else {
            format!("{value_type}?")
        });
    }
    let nothing = if value_type.is_some() { ", nil" } else { "" };

    let mut inner = Code::body();
    // The transport has checked that the frame holds the call number and the status.
    inner.line(&format!("local {call} = buffer.readu32({b}, {offset})"));
    inner.line(&format!(
        "local {status} = buffer.readu8({b}, {offset} + 4)"
    ));
    inner.line(&format!("{offset} += {REPLY_HEADER}"));
    refs.uses_wire = true;
    if value_type.is_some() {
        inner.open(&format!("if {status} ~= 0 then"));
        inner.open(&format!("if {status} > {REPLY_STATUSES} then"));
        inner.line(&format!("{wire}.Fail()"));
        inner.close("end");
        inner.line(&format!("return {offset}, {call}, {status}{nothing}"));
        inner.close("end");
    } else {
        inner.open(&format!("if {status} > {REPLY_STATUSES} then"));
        inner.line(&format!("{wire}.Fail()"));
        inner.close("end");
    }
    let mut body = Body::new(&mut inner, names, refs, layout, wire, &b, &offset, &limit);
    if min_cost > 0 {
        body.charge(&min_cost.to_string());
    }
    let read = match returns {
        Returns::Nothing => None,
        Returns::Value(ty) => Some(body.read(ty, "value", layout.of(ty).min_size)),
        Returns::Record(fields) => {
            let entries = body.read_fields(fields);
            let record = body.names.fresh("value");
            let annotation = value_type.clone().unwrap_or_default();
            body.code
                .table(&format!("local {record}: {annotation} = {{"), &entries, "}");
            Some(record)
        }
    };
    let end = body.at();
    let (_, uses_limit) = body.uses();
    match read {
        Some(read) => inner.returns(&[end, call.clone(), "0".to_owned(), read]),
        None => inner.returns(&[end, call.clone(), status.clone()]),
    }
    code.function(
        &format!("function {table}.{}", reply_decoder(message)),
        &[
            format!("{b}: buffer"),
            format!("{offset}: number"),
            format!("{}: number", parameter(&limit, uses_limit)),
        ],
        &format!("({})", returned.join(", ")),
    );
    code.append(inner);
    code.close("end");
    code.blank();
}

pub fn module(schema: &Schema, layout: &Layout, slice: &Slice) -> String {
    let messages = slice
        .messages
        .iter()
        .map(|&index| (index, &schema.messages[index]));

    // An argument can have any name that is not a Luau keyword. Here, unlike in the public
    // modules, a parameter can be renamed, so the module's own locals keep their names.
    let mut module_names = Names::new();
    let wire = module_names.fresh("wire");
    let table = module_names.fresh("Messages");
    for other in schema.namespaces() {
        module_names.reserve(&Refs::codec_local(other));
        module_names.reserve(&Refs::types_local(other));
    }

    let mut refs = Refs::new(schema, None);
    let mut code = Code::new();
    for (index, message) in messages {
        let extent = layout.messages[index];

        let mut names = module_names.clone();
        let b = names.fresh("b");
        names.reserve(&unused(&b));
        let offset = names.fresh("offset");
        let mut parameters = vec![String::new(), format!("{offset}: number")];
        let mut locals = Vec::new();
        for argument in &message.arguments {
            let local = names.fresh(&argument.name);
            parameters.push(format!("{local}: {}", refs.type_text(&argument.ty)));
            locals.push(local);
        }
        let mut inner = Code::body();
        let mut body = Body::new(&mut inner, names, &mut refs, layout, &wire, &b, &offset, "");
        for (argument, local) in message.arguments.iter().zip(&locals) {
            let what = format!("{} {}", message.qualified_name(), argument.name);
            body.write(&argument.ty, local, &what);
        }
        let end = body.at();
        let (uses_buffer, _) = body.uses();
        inner.line(&format!("return {end}"));
        parameters[0] = format!("{}: buffer", parameter(&b, uses_buffer));
        code.function(
            &format!("function {table}.Encode{}", message.name),
            &parameters,
            "number",
        );
        code.append(inner);
        code.close("end");
        code.blank();

        let mut names = module_names.clone();
        let b = names.fresh("b");
        names.reserve(&unused(&b));
        let offset = names.fresh("offset");
        let limit = names.fresh("limit");
        names.reserve(&unused(&limit));
        // A message of more than three arguments leaves them in a list of the transport's
        // instead of returning them, which would take a table to hold. The values are then
        // passed to the message's encoder in a branch that never runs, so that the type
        // checker still holds them to the message's types, as a return annotation would.
        let into =
            (message.arguments.len() > 3).then(|| (names.fresh("values"), names.fresh("base")));
        let mut returns = vec!["number".to_owned()];
        if into.is_none() {
            for argument in &message.arguments {
                returns.push(refs.type_text(&argument.ty));
            }
        }
        let returns = match returns.as_slice() {
            [only] => only.clone(),
            several => format!("({})", several.join(", ")),
        };
        let mut inner = Code::body();
        let mut body = Body::new(
            &mut inner, names, &mut refs, layout, &wire, &b, &offset, &limit,
        );
        // The transport has checked the frame's length against the message's smallest size.
        body.assume(extent.min_size);
        let mut rest = extent.min_size;
        let mut values = Vec::new();
        for argument in &message.arguments {
            values.push(body.read(&argument.ty, &argument.name, rest));
            rest -= layout.of(&argument.ty).min_size;
        }
        let end = body.at();
        let (uses_buffer, uses_limit) = body.uses();
        let buffer_name = parameter(&b, uses_buffer || into.is_some());
        let mut parameters = vec![
            format!("{buffer_name}: buffer"),
            format!("{offset}: number"),
            format!("{}: number", parameter(&limit, uses_limit)),
        ];
        if let Some((list, base)) = &into {
            for (position, value) in values.iter().enumerate() {
                inner.assign(&format!("{list}[{base} + {}]", position + 1), value);
            }
            inner.open("if false then");
            let mut arguments = vec![buffer_name.as_str(), offset.as_str()];
            arguments.extend(values.iter().map(String::as_str));
            inner.call("", &format!("{table}.Encode{}", message.name), &arguments);
            inner.close("end");
            inner.line(&format!("return {end}"));
            parameters.push(format!("{list}: {{ any }}"));
            parameters.push(format!("{base}: number"));
        } else {
            values.insert(0, end);
            inner.returns(&values);
        }
        code.function(
            &format!("function {table}.Decode{}", message.name),
            &parameters,
            &returns,
        );
        code.append(inner);
        code.close("end");
        code.blank();

        if let Some(request) = &message.request {
            let value = layout.value(index).unwrap_or_else(|| layout.fields(&[]));
            reply_codec(
                &mut code,
                &mut refs,
                layout,
                &module_names,
                (&wire, &table),
                message,
                &request.returns,
                value.min_cost,
            );
        }
    }

    let mut out = String::from(HEADER);
    // The shared directory, which is the parent of the one that holds these modules.
    let shared = format!("{}.Parent", slice.up());
    let mut lines = Vec::new();
    if refs.uses_wire {
        lines.push(format!("local {wire} = require({shared}.Runtime.Wire)"));
    }
    for import in &refs.codec_imports {
        lines.push(format!(
            "local {} = require({shared}.Codecs.{import})",
            Refs::codec_local(import)
        ));
    }
    for import in &refs.type_imports {
        lines.push(format!(
            "local {} = require({shared}.Types.{import})",
            Refs::types_local(import)
        ));
    }
    if !lines.is_empty() {
        out.push('\n');
        out.push_str(&requires(lines));
    }
    // The functions are members of one table because a Luau scope holds at most 200
    // locals, which a namespace of a hundred events would pass.
    out.push_str(&format!("\nlocal {table} = {{}}\n\n"));
    out.push_str(&code.finish());
    out.push_str(&format!("return table.freeze({table})\n"));
    out
}
