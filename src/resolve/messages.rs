//! Message declarations: their properties and arguments.

use super::Resolver;
use crate::diagnostics::{Code, Diagnostic};
use crate::model::{
    Field, IntKind, Message, Rate, Request, Returns, Type, MAX_ARGUMENTS, MAX_RATE,
    MAX_RATE_PERIOD_MS, MAX_TIMEOUT_MS, MIN_RATE_PERIOD_MS, MIN_TIMEOUT_MS,
};
use crate::syntax::ast::{self, Delivery, MessageKind, PropertyValue, Side};

impl<'a> Resolver<'a> {
    pub(super) fn message(
        &mut self,
        file: usize,
        namespace: &'a str,
        message: &'a ast::Message,
    ) -> Option<Message> {
        let name = &message.name;
        let is_request = message.kind == MessageKind::Request;
        let kind = message.kind.keyword();

        let mut from = None;
        let mut delivery = Delivery::Reliable;
        let mut batch = None;
        let mut arguments = Vec::new();
        let mut rate = None;
        let mut returns = Returns::Nothing;
        let mut timeout_ms = None;
        let mut complete = true;

        for property in &message.properties {
            match &property.value {
                PropertyValue::From(side) => {
                    from = Some(*side);
                    if is_request && *side == Side::Server {
                        self.push(
                            Diagnostic::at(
                                Code::InvalidRequest,
                                self.loaded.files[file].id,
                                property.key.span,
                                format!(
                                    "request `{}` is sent by the server, and only a client can send a request",
                                    name.text
                                ),
                            )
                            .with_help("a client cannot be trusted to answer, so use an event each way"),
                        );
                        complete = false;
                    }
                }
                PropertyValue::Delivery(value) => {
                    delivery = *value;
                    if is_request && *value == Delivery::Unreliable {
                        self.error(
                            Code::InvalidRequest,
                            file,
                            property.key.span,
                            format!(
                                "request `{}` is unreliable, and a request and its reply are always reliable",
                                name.text
                            ),
                        );
                        complete = false;
                    }
                }
                PropertyValue::Batch(value) => batch = Some((*value, property.key.span)),
                PropertyValue::Data(fields) => {
                    if fields.len() > MAX_ARGUMENTS {
                        self.push(
                            Diagnostic::at(
                                Code::TooManyArguments,
                                self.loaded.files[file].id,
                                property.key.span,
                                format!(
                                    "{kind} `{}` has {} arguments, and the most it can have is {MAX_ARGUMENTS}",
                                    name.text,
                                    fields.len()
                                ),
                            )
                            .with_help("group related arguments into a struct"),
                        );
                    }
                    arguments = self.fields(file, namespace, fields);
                    complete &= arguments.len() == fields.len();
                }
                PropertyValue::Rate(value) => rate = Some(value),
                PropertyValue::Returns(_) | PropertyValue::Timeout(_) if !is_request => {
                    self.error(
                        Code::PropertyNotAllowed,
                        file,
                        property.key.span,
                        format!(
                            "`{}` belongs to a request, and `{}` is an event",
                            property.key.text, name.text
                        ),
                    );
                }
                PropertyValue::Returns(ast::Returns::Type(ty)) => {
                    match self.resolve_type(file, namespace, ty) {
                        Some((ty, _)) => returns = Returns::Value(ty),
                        None => complete = false,
                    }
                }
                PropertyValue::Returns(ast::Returns::Tuple(fields)) => {
                    self.check_field_count(file, name, fields.len(), "the tuple returned by");
                    let resolved = self.fields(file, namespace, fields);
                    complete &= resolved.len() == fields.len();
                    returns = Returns::Record(resolved);
                }
                PropertyValue::Timeout(milliseconds) => {
                    if (MIN_TIMEOUT_MS..=MAX_TIMEOUT_MS).contains(milliseconds) {
                        timeout_ms = Some(*milliseconds);
                    } else {
                        self.error(
                            Code::InvalidRequest,
                            file,
                            property.key.span,
                            "a timeout is from 1 millisecond to 10 minutes",
                        );
                    }
                }
            }
        }

        let rate = match rate {
            None => None,
            Some(rate) if !(1..=MAX_RATE).contains(&rate.count) => {
                self.error(
                    Code::InvalidRate,
                    file,
                    rate.span,
                    format!("a rate is a whole number from 1 to {MAX_RATE}"),
                );
                None
            }
            Some(rate) if !(MIN_RATE_PERIOD_MS..=MAX_RATE_PERIOD_MS).contains(&rate.period_ms) => {
                self.error(
                    Code::InvalidRate,
                    file,
                    rate.span,
                    "a rate's period is from 1 second to 1 hour".to_owned(),
                );
                None
            }
            Some(rate) if from == Some(Side::Server) => {
                self.push(
                    Diagnostic::at(
                        Code::InvalidRate,
                        self.loaded.files[file].id,
                        rate.span,
                        "a rate limits what one player may send, so it only applies with `from: client`",
                    )
                    .with_help("remove the rate"),
                );
                None
            }
            Some(rate) => Some(Rate {
                count: rate.count as u32,
                period_ms: rate.period_ms as u32,
            }),
        };

        // Reliable messages always travel in batches, so there is nothing to choose.
        if let (Delivery::Reliable, Some((_, span))) = (delivery, batch) {
            self.push(
                Diagnostic::at(
                    Code::PropertyNotAllowed,
                    self.loaded.files[file].id,
                    span,
                    format!(
                        "`batch` belongs to an unreliable event, and `{}` is reliable",
                        name.text
                    ),
                )
                .with_help(if is_request {
                    "remove `batch`"
                } else {
                    "remove `batch`, or add `delivery: unreliable`"
                }),
            );
        }
        let batch = delivery == Delivery::Unreliable && batch.is_some_and(|(value, _)| value);

        // A message without `from` was reported by the parser.
        let from = from?;
        let origin = self.origin(file, name.span);
        let request = is_request.then(|| {
            // The call number goes in front of what the caller passes, under a name none of
            // those has.
            let mut call = "call".to_owned();
            let mut suffix = 2;
            while arguments.iter().any(|argument| argument.name == call) {
                call = format!("call{suffix}");
                suffix += 1;
            }
            arguments.insert(
                0,
                Field {
                    name: call,
                    ty: Type::Int {
                        kind: IntKind::U32,
                        min: IntKind::U32.min(),
                        max: IntKind::U32.max(),
                    },
                    origin,
                },
            );
            Request {
                returns,
                timeout_ms,
            }
        });
        complete.then(|| Message {
            namespace: namespace.to_owned(),
            name: name.text.clone(),
            from,
            delivery,
            batch,
            arguments,
            rate,
            request,
            origin,
        })
    }
}
