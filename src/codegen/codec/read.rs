//! Decoders: each checks that the bytes are there, reads them and checks the value.

use super::{beyond_minimum, Body};
use crate::codegen::luau;
use crate::layout::prefix_size;
use crate::model::{ArrayLength, Type};

/// The first and last milliseconds a `DateTime` holds: the years 1400 to 9999.
const DATE_TIME_MIN: i64 = -17_987_443_200_000;
const DATE_TIME_MAX: i64 = 253_402_300_799_999;

impl Body<'_, '_> {
    /// Reads a value into a new local named after `hint` and returns the local's name.
    /// `ahead` is the least number of bytes this value and what follows it in the same run
    /// can take.
    pub fn read(&mut self, ty: &Type, hint: &str, ahead: u64) -> String {
        let b = self.buffer();
        match ty {
            Type::Bool => {
                self.ensure(1, ahead);
                let byte = self.names.fresh("byte");
                let at = self.at();
                self.code
                    .call(&format!("local {byte} = "), "buffer.readu8", &[&b, &at]);
                self.fail_if(&[format!("{byte} > 1")]);
                self.advance(1);
                let name = self.names.fresh(hint);
                self.code.line(&format!("local {name} = {byte} == 1"));
                name
            }
            Type::Int { kind, min, max } => {
                self.ensure(kind.size(), ahead);
                let name = self.names.fresh(hint);
                let at = self.at();
                self.code.call(
                    &format!("local {name} = "),
                    &format!("buffer.read{}", kind.name()),
                    &[&b, &at],
                );
                let mut conditions = Vec::new();
                if *min != kind.min() {
                    conditions.push(format!("{name} < {min}"));
                }
                if *max != kind.max() {
                    conditions.push(format!("{name} > {max}"));
                }
                if !conditions.is_empty() {
                    self.fail_if(&conditions);
                }
                self.advance(kind.size());
                name
            }
            Type::Float { kind, min, max } => {
                self.ensure(kind.size(), ahead);
                let name = self.names.fresh(hint);
                let at = self.at();
                self.code.call(
                    &format!("local {name} = "),
                    &format!("buffer.read{}", kind.name()),
                    &[&b, &at],
                );
                let mut conditions = vec![format!("{name} - {name} ~= 0")];
                if *min != -kind.max() {
                    conditions.push(format!("{name} < {min:?}"));
                }
                if *max != kind.max() {
                    conditions.push(format!("{name} > {max:?}"));
                }
                self.fail_if(&conditions);
                self.advance(kind.size());
                name
            }
            Type::String { min, max } => {
                let length = self.read_length("length", *min, *max, 1, ahead);
                let name = self.names.fresh(hint);
                let at = self.at();
                self.code.call(
                    &format!("local {name} = "),
                    "buffer.readstring",
                    &[&b, &at, &length],
                );
                self.fail_if(&[format!("utf8.len({name}) == nil")]);
                self.pass(&length);
                name
            }
            Type::Bytes { min, max } => {
                let length = self.read_length("length", *min, *max, 1, ahead);
                let name = self.names.fresh(hint);
                let at = self.at();
                self.code
                    .line(&format!("local {name} = buffer.create({length})"));
                self.code
                    .call("", "buffer.copy", &[&name, "0", &b, &at, &length]);
                self.pass(&length);
                name
            }
            Type::Vector2 => self.read_vector("Vector2", 2, hint, ahead),
            Type::Vector3 => self.read_vector("Vector3", 3, hint, ahead),
            Type::Color3 => {
                self.ensure(3, ahead);
                let name = self.names.fresh(hint);
                let channels: Vec<String> = (0..3)
                    .map(|channel| format!("buffer.readu8({b}, {})", self.plus(channel)))
                    .collect();
                let channels: Vec<&str> = channels.iter().map(String::as_str).collect();
                self.code
                    .call(&format!("local {name} = "), "Color3.fromRGB", &channels);
                self.advance(3);
                name
            }
            Type::BrickColor => {
                self.ensure(2, ahead);
                let number = self.names.fresh("number");
                let at = self.at();
                self.code
                    .call(&format!("local {number} = "), "buffer.readu16", &[&b, &at]);
                let name = self.names.fresh(hint);
                self.code
                    .line(&format!("local {name} = BrickColor.new({number})"));
                // A number that names no color gives the default color, which has another.
                self.fail_if(&[format!("{name}.Number ~= {number}")]);
                self.advance(2);
                name
            }
            Type::DateTime => {
                self.ensure(8, ahead);
                let millis = self.names.fresh("millis");
                let at = self.at();
                self.code
                    .call(&format!("local {millis} = "), "buffer.readf64", &[&b, &at]);
                // Written this way round so that NaN fails it.
                self.fail_if(&[
                    format!("not ({millis} >= {DATE_TIME_MIN} and {millis} <= {DATE_TIME_MAX})"),
                    format!("{millis} % 1 ~= 0"),
                ]);
                self.advance(8);
                let name = self.names.fresh(hint);
                self.code.line(&format!(
                    "local {name} = DateTime.fromUnixTimestampMillis({millis})"
                ));
                name
            }
            Type::CFrame => {
                self.ensure(24, ahead);
                let name = self.names.fresh(hint);
                let at = self.at();
                let read = self.wire_member("ReadCFrame");
                self.code
                    .call(&format!("local {name} = "), &read, &[&b, &at]);
                self.advance(24);
                name
            }
            Type::Instance { class } => {
                let read = self.wire_member("ReadReference");
                let name = self.names.fresh(hint);
                // The helper checks the class, which the type checker cannot see it do.
                let (argument, cast) = match class {
                    Some(class) => (luau::string(class), format!(" :: {class}?")),
                    None => (String::new(), String::new()),
                };
                self.code
                    .line(&format!("local {name} = {read}({argument}){cast}"));
                name
            }
            Type::Array { element, length } => self.read_array(element, *length, hint, ahead),
            Type::Optional(inner) => {
                self.ensure(1, ahead);
                let tag = self.names.fresh("tag");
                let at = self.at();
                self.code
                    .call(&format!("local {tag} = "), "buffer.readu8", &[&b, &at]);
                self.advance(1);
                self.settle();
                let name = self.names.fresh(hint);
                let annotation = self.refs.type_text(ty);
                self.code.line(&format!("local {name}: {annotation}"));
                self.code.open(&format!("if {tag} == 1 then"));
                let extent = self.layout.of(inner);
                self.charge(&luau::count(extent.min_cost));
                self.known = 0;
                let present = self.read(inner, "present", extent.min_size);
                self.settle();
                self.code.line(&format!("{name} = {present}"));
                self.code.middle(&format!("elseif {tag} ~= 0 then"));
                self.fail();
                self.code.close("end");
                self.known = 0;
                name
            }
            Type::Named(id) => {
                let reader = self.refs.codec_function(*id, "Read");
                let name = self.names.fresh(hint);
                let at = self.at();
                let limit = self.end();
                let annotation = self.refs.named(*id);
                self.code.line(&format!("local {name}: {annotation}"));
                self.code.call(
                    &format!("{name}, {} = ", self.offset),
                    &reader,
                    &[&b, &at, &limit],
                );
                // The reader checks its own bytes, and how many it took is not known here.
                self.pending = 0;
                self.known = 0;
                name
            }
        }
    }

    /// Reads a length or count prefix and checks it against its bounds and against the
    /// bytes that are left, at `unit` bytes for each. Returns the local that holds it.
    pub(super) fn read_length(
        &mut self,
        hint: &str,
        min: u32,
        max: u32,
        unit: u64,
        ahead: u64,
    ) -> String {
        let width = prefix_size(max);
        self.ensure(width, ahead);
        let length = self.names.fresh(hint);
        let function = if width == 1 {
            "buffer.readu8"
        } else {
            "buffer.readu16"
        };
        let at = self.at();
        let b = self.buffer();
        self.code
            .call(&format!("local {length} = "), function, &[&b, &at]);
        self.advance(width);
        let mut conditions = Vec::new();
        if min > 0 {
            conditions.push(format!("{length} < {min}"));
        }
        if u64::from(max) < (1u64 << (8 * width)) - 1 {
            conditions.push(format!("{length} > {max}"));
        }
        let needed = match unit {
            1 => length.clone(),
            unit => format!("{length} * {}", luau::count(unit)),
        };
        conditions.push(format!("{} + {needed} > {}", self.at(), self.end()));
        self.fail_if(&conditions);
        length
    }

    /// Moves past bytes whose number is only known when the code runs.
    fn pass(&mut self, length: &str) {
        let offset = self.offset.clone();
        match self.pending {
            0 => self.code.line(&format!("{offset} += {length}")),
            pending => self.code.line(&format!("{offset} += {pending} + {length}")),
        }
        self.pending = 0;
        self.known = 0;
    }

    fn read_vector(&mut self, name: &str, components: u64, hint: &str, ahead: u64) -> String {
        self.ensure(4 * components, ahead);
        let b = self.buffer();
        let mut locals = Vec::new();
        for component in ["x", "y", "z"].iter().take(components as usize) {
            let local = self.names.fresh(component);
            let at = self.at();
            self.code
                .call(&format!("local {local} = "), "buffer.readf32", &[&b, &at]);
            self.advance(4);
            locals.push(local);
        }
        let conditions: Vec<String> = locals
            .iter()
            .map(|local| format!("{local} - {local} ~= 0"))
            .collect();
        self.fail_if(&conditions);
        let value = self.names.fresh(hint);
        let arguments: Vec<&str> = locals.iter().map(String::as_str).collect();
        self.code.call(
            &format!("local {value} = "),
            &format!("{name}.new"),
            &arguments,
        );
        value
    }

    fn read_array(
        &mut self,
        element: &Type,
        length: ArrayLength,
        hint: &str,
        ahead: u64,
    ) -> String {
        let extent = self.layout.of(element);
        let count = match length {
            ArrayLength::Fixed(count) => {
                self.ensure(u64::from(count).saturating_mul(extent.min_size), ahead);
                count.to_string()
            }
            ArrayLength::Range(min, max) => {
                // The count is checked against the bytes left before anything is allocated.
                let count = self.read_length("count", min, max, extent.min_size, ahead);
                let amount = beyond_minimum(&count, min, extent.min_cost);
                self.charge(&amount);
                count
            }
        };
        self.settle();

        let name = self.names.fresh(hint);
        let element_type = self.refs.type_text(element);
        // The cast gives the element type to both of Luau's type solvers.
        self.code.assign(
            &format!("local {name}"),
            &format!("table.create({count}) :: {{ {element_type} }}"),
        );
        let index = self.names.fresh("index");
        self.code.open(&format!("for {index} = 1, {count} do"));
        // Inside the loop only a fixed-size element is covered by the check above.
        self.known = if extent.min_size == extent.max_size {
            extent.min_size
        } else {
            0
        };
        let item = self.read(element, "item", extent.min_size);
        self.settle();
        self.code.line(&format!("{name}[{index}] = {item}"));
        self.code.close("end");
        self.known = 0;
        name
    }
}
