//! Maps and sets. A count, then each entry: its key, and for a map its value.

use super::{beyond_minimum, Body};
use crate::layout::prefix_size;
use crate::model::Type;

fn expected(is_map: bool, min: u32, max: u32) -> String {
    let (kind, entries) = if is_map {
        ("a map", "entries")
    } else {
        ("a set", "elements")
    };
    match min {
        0 => format!("{kind} of at most {max} {entries}"),
        min => format!("{kind} of {min} to {max} {entries}"),
    }
}

impl Body<'_, '_> {
    /// Validates the table in the local `value` and writes it.
    pub fn write_map(
        &mut self,
        key: &Type,
        item: Option<&Type>,
        min: u32,
        max: u32,
        value: &str,
        what: &str,
    ) {
        let expected = expected(item.is_some(), min, max);
        let conditions = [
            format!("type({value}) ~= \"table\""),
            format!("getmetatable({value} :: any) ~= nil"),
        ];
        self.invalid_if(&conditions, what, &expected, value);

        // The count is known once the table has been walked, so it is written last, into
        // the place kept for it here.
        self.settle();
        let start = self.names.fresh("start");
        self.code.line(&format!("local {start} = {}", self.offset));
        self.pending = prefix_size(max);
        self.settle();

        let count = self.names.fresh("count");
        self.code.line(&format!("local {count} = 0"));
        let entry_key = self.names.fresh("key");
        let entry_item = self.names.fresh("item");
        // An enum key needs its type said: the old type solver reads it as a string.
        let key_annotation = self.annotation(key);
        let item_annotation = item.map_or(String::new(), |item| self.annotation(item));
        self.code.open(&format!(
            "for {entry_key}{key_annotation}, {entry_item}{item_annotation} in {value} do"
        ));
        self.code.line(&format!("{count} += 1"));
        // Checked before the entry is written, so that a table of any size writes at most
        // what the schema allows.
        self.invalid_if(&[format!("{count} > {max}")], what, &expected, value);
        self.write(key, &entry_key, &format!("{what} key"));
        match item {
            Some(item) => self.write(item, &entry_item, &format!("{what}[]")),
            None => {
                let conditions = [format!("{entry_item} ~= true")];
                self.invalid_if(&conditions, &format!("{what}[]"), "true", &entry_item);
            }
        }
        self.settle();
        self.code.close("end");

        if min > 0 {
            self.invalid_if(&[format!("{count} < {min}")], what, &expected, value);
        }
        let function = if prefix_size(max) == 1 {
            "buffer.writeu8"
        } else {
            "buffer.writeu16"
        };
        let b = self.buffer();
        self.code.call("", function, &[&b, &start, &count]);
        let entry_cost = self.entry_cost(key, item);
        self.charge(&beyond_minimum(&count, min, entry_cost));
    }

    /// Reads a map or set into a new local named after `hint`, whose type is `annotation`.
    #[allow(clippy::too_many_arguments)]
    pub fn read_map(
        &mut self,
        annotation: &str,
        key: &Type,
        item: Option<&Type>,
        min: u32,
        max: u32,
        ahead: u64,
        hint: &str,
    ) -> String {
        let key_extent = self.layout.of(key);
        let item_extent = item.map(|item| self.layout.of(item));
        let entry_min = key_extent
            .min_size
            .saturating_add(item_extent.map_or(0, |extent| extent.min_size));
        let entry_max = key_extent
            .max_size
            .saturating_add(item_extent.map_or(0, |extent| extent.max_size));

        // The count is checked against the bytes left before anything is read.
        let count = self.read_length("count", min, max, entry_min, ahead);
        let entry_cost = self.entry_cost(key, item);
        self.charge(&beyond_minimum(&count, min, entry_cost));
        self.settle();

        let name = self.names.fresh(hint);
        self.code
            .assign(&format!("local {name}: {annotation}"), "{}");
        self.code.open(&format!("for _ = 1, {count} do"));
        // Inside the loop only a fixed-size entry is covered by the check above.
        self.known = if entry_min == entry_max { entry_min } else { 0 };
        let entry_key = self.read(key, "key", entry_min);
        // A key written twice would make the count a lie about the table's size.
        self.fail_if(&[format!("{name}[{entry_key}] ~= nil")]);
        let entry_item = match (item, item_extent) {
            (Some(item), Some(extent)) => self.read(item, "item", extent.min_size),
            _ => "true".to_owned(),
        };
        self.settle();
        self.code
            .line(&format!("{name}[{entry_key}] = {entry_item}"));
        self.code.close("end");
        self.known = 0;
        name
    }

    fn entry_cost(&self, key: &Type, item: Option<&Type>) -> u64 {
        let item_cost = item.map_or(0, |item| self.layout.of(item).min_cost);
        self.layout.of(key).min_cost.saturating_add(item_cost)
    }
}
