//! Encoders: each validates a value and then writes it.

use super::{beyond_minimum, Body};
use crate::codegen::luau;
use crate::layout::prefix_size;
use crate::model::{ArrayLength, FloatKind, Type};

impl Body<'_, '_> {
    /// Validates the value in the local `value` and writes it. `what` names the value in
    /// the error a bad one throws.
    pub fn write(&mut self, ty: &Type, value: &str, what: &str) {
        let b = self.buffer();
        match ty {
            Type::Bool => {
                let conditions = [format!("type({value}) ~= \"boolean\"")];
                self.invalid_if(&conditions, what, "a boolean", value);
                let at = self.at();
                self.code.call(
                    "",
                    "buffer.writeu8",
                    &[&b, &at, &format!("if {value} then 1 else 0")],
                );
                self.advance(1);
            }
            Type::Int { kind, min, max } => {
                let conditions = [
                    format!("type({value}) ~= \"number\""),
                    format!("{value} % 1 ~= 0"),
                    format!("{value} < {min}"),
                    format!("{value} > {max}"),
                ];
                let expected = format!("a whole number from {min} to {max}");
                self.invalid_if(&conditions, what, &expected, value);
                let at = self.at();
                self.code.call(
                    "",
                    &format!("buffer.write{}", kind.name()),
                    &[&b, &at, value],
                );
                self.advance(kind.size());
            }
            Type::Float { kind, min, max } => self.write_float(*kind, *min, *max, value, what),
            Type::String { min, max } => {
                let mut conditions = vec![format!("type({value}) ~= \"string\"")];
                if *min > 0 {
                    conditions.push(format!("#{value} < {min}"));
                }
                conditions.push(format!("#{value} > {max}"));
                conditions.push(format!("utf8.len({value}) == nil"));
                let expected = format!("UTF-8 text of {}", bytes_range(*min, *max));
                self.invalid_if(&conditions, what, &expected, value);
                let length = self.names.fresh("length");
                self.code.line(&format!("local {length} = #{value}"));
                self.write_prefix(*max, &length);
                self.settle();
                let offset = self.offset.clone();
                self.code
                    .call("", "buffer.writestring", &[&b, &offset, value]);
                self.code.line(&format!("{offset} += {length}"));
            }
            Type::Bytes { min, max } => {
                let mut conditions = vec![format!("type({value}) ~= \"buffer\"")];
                if *min > 0 {
                    conditions.push(format!("buffer.len({value}) < {min}"));
                }
                conditions.push(format!("buffer.len({value}) > {max}"));
                let expected = format!("a buffer of {}", bytes_range(*min, *max));
                self.invalid_if(&conditions, what, &expected, value);
                let length = self.names.fresh("length");
                self.code
                    .line(&format!("local {length} = buffer.len({value})"));
                self.write_prefix(*max, &length);
                self.settle();
                let offset = self.offset.clone();
                self.code.call("", "buffer.copy", &[&b, &offset, value]);
                self.code.line(&format!("{offset} += {length}"));
            }
            Type::Vector2 => self.write_vector("Vector2", &["X", "Y"], value, what),
            Type::Vector3 => self.write_vector("Vector3", &["X", "Y", "Z"], value, what),
            Type::Color3 => {
                let mut conditions = vec![format!("typeof({value}) ~= \"Color3\"")];
                for channel in ["R", "G", "B"] {
                    // Written this way round so that NaN fails it.
                    conditions.push(format!(
                        "not ({value}.{channel} >= 0 and {value}.{channel} <= 1)"
                    ));
                }
                self.invalid_if(
                    &conditions,
                    what,
                    "a Color3 with every channel from 0 to 1",
                    value,
                );
                for channel in ["R", "G", "B"] {
                    let at = self.at();
                    let byte = format!("math.floor({value}.{channel} * 255 + 0.5)");
                    self.code.call("", "buffer.writeu8", &[&b, &at, &byte]);
                    self.advance(1);
                }
            }
            Type::CFrame => {
                let at = self.at();
                let write = self.wire_member("WriteCFrame");
                self.code
                    .call("", &write, &[&b, &at, &luau::string(what), value]);
                self.advance(24);
            }
            Type::BrickColor => {
                self.invalid_if(
                    &[format!("typeof({value}) ~= \"BrickColor\"")],
                    what,
                    "a BrickColor",
                    value,
                );
                let at = self.at();
                self.code.call(
                    "",
                    "buffer.writeu16",
                    &[&b, &at, &format!("{value}.Number")],
                );
                self.advance(2);
            }
            Type::DateTime => {
                self.invalid_if(
                    &[format!("typeof({value}) ~= \"DateTime\"")],
                    what,
                    "a DateTime",
                    value,
                );
                let at = self.at();
                let millis = format!("{value}.UnixTimestampMillis");
                self.code.call("", "buffer.writef64", &[&b, &at, &millis]);
                self.advance(8);
            }
            Type::Instance { class } => {
                let write = self.wire_member("WriteReference");
                let what = luau::string(what);
                let class = class.as_deref().map(luau::string);
                let mut arguments = vec![what.as_str(), value];
                arguments.extend(class.as_deref());
                self.code.call("", &write, &arguments);
            }
            Type::Array { element, length } => self.write_array(element, *length, value, what),
            Type::Optional(inner) => {
                let before = self.pending;
                let at = self.at();
                self.code.open(&format!("if {value} == nil then"));
                self.code.call("", "buffer.writeu8", &[&b, &at, "0"]);
                self.pending = before + 1;
                self.settle();
                self.code.middle("else");
                self.code.call("", "buffer.writeu8", &[&b, &at, "1"]);
                self.pending = before + 1;
                self.charge(&luau::count(self.layout.of(inner).min_cost));
                self.write(inner, value, what);
                self.settle();
                self.code.close("end");
            }
            Type::Named(id) => {
                let writer = self.refs.codec_function(*id, "Write");
                let at = self.at();
                self.code
                    .call(&format!("{} = ", self.offset), &writer, &[&b, &at, value]);
                self.pending = 0;
            }
        }
    }

    fn write_prefix(&mut self, max: u32, length: &str) {
        let width = prefix_size(max);
        let function = if width == 1 {
            "buffer.writeu8"
        } else {
            "buffer.writeu16"
        };
        let at = self.at();
        let b = self.buffer();
        self.code.call("", function, &[&b, &at, length]);
        self.advance(width);
    }

    fn write_float(&mut self, kind: FloatKind, min: f64, max: f64, value: &str, what: &str) {
        let b = self.buffer();
        let at = self.at();
        let full = min == -kind.max() && max == kind.max();
        let expected = if full {
            "a finite number".to_owned()
        } else {
            format!("a number from {min:?} to {max:?}")
        };
        let range = |checked: &str| {
            let mut conditions = vec![format!("{checked} - {checked} ~= 0")];
            if min != -kind.max() {
                conditions.push(format!("{checked} < {min:?}"));
            }
            if max != kind.max() {
                conditions.push(format!("{checked} > {max:?}"));
            }
            conditions
        };
        match kind {
            FloatKind::F64 => {
                let mut conditions = vec![format!("type({value}) ~= \"number\"")];
                conditions.extend(range(value));
                self.invalid_if(&conditions, what, &expected, value);
                self.code.call("", "buffer.writef64", &[&b, &at, value]);
            }
            FloatKind::F32 => {
                // The value is checked after it has been rounded to single precision, which
                // writing it and reading it back does.
                let conditions = [format!("type({value}) ~= \"number\"")];
                self.invalid_if(&conditions, what, &expected, value);
                self.code.call("", "buffer.writef32", &[&b, &at, value]);
                let rounded = self.names.fresh("rounded");
                self.code
                    .call(&format!("local {rounded} = "), "buffer.readf32", &[&b, &at]);
                self.invalid_if(&range(&rounded), what, &expected, value);
            }
        }
        self.advance(kind.size());
    }

    fn write_vector(&mut self, name: &str, components: &[&str], value: &str, what: &str) {
        let b = self.buffer();
        let mut conditions = vec![format!("typeof({value}) ~= \"{name}\"")];
        for component in components {
            conditions.push(format!("{value}.{component} - {value}.{component} ~= 0"));
        }
        let expected = format!("a {name} with finite components");
        self.invalid_if(&conditions, what, &expected, value);
        for component in components {
            let at = self.at();
            self.code.call(
                "",
                "buffer.writef32",
                &[&b, &at, &format!("{value}.{component}")],
            );
            self.advance(4);
        }
    }

    fn write_array(&mut self, element: &Type, length: ArrayLength, value: &str, what: &str) {
        let (min, max) = (length.min(), length.max());
        let expected = match length {
            ArrayLength::Fixed(count) => format!("an array of {count} elements"),
            ArrayLength::Range(..) => format!("an array of {min} to {max} elements"),
        };
        let count = self.names.fresh("count");
        let array_length = self.wire_member("ArrayLength");
        self.code.call(
            &format!("local {count} = "),
            &array_length,
            &[
                &luau::string(what),
                value,
                &min.to_string(),
                &max.to_string(),
                &luau::string(&expected),
            ],
        );
        if let ArrayLength::Range(..) = length {
            self.write_prefix(max, &count);
            let amount = beyond_minimum(&count, min, self.layout.of(element).min_cost);
            self.charge(&amount);
        }
        self.settle();

        let index = self.names.fresh("index");
        let item = self.names.fresh("item");
        self.code.open(&format!("for {index} = 1, {count} do"));
        let annotation = self.annotation(element);
        self.code.assign(
            &format!("local {item}{annotation}"),
            &format!("{value}[{index}]"),
        );
        self.write(element, &item, &format!("{what}[]"));
        self.settle();
        self.code.close("end");
    }
}

fn bytes_range(min: u32, max: u32) -> String {
    match min {
        0 => format!("at most {max} bytes"),
        min => format!("{min} to {max} bytes"),
    }
}
