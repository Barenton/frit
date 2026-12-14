//! How a namespace's messages are divided between generated modules.
//!
//! A module that held every event of a large namespace would grow without bound, so a
//! namespace past a certain size is generated in parts. A message's part follows from its
//! ID alone, which never changes, so adding a message rewrites one part.

use crate::fs;
use crate::lockfile::FIRST_ID;
use crate::model::Schema;

/// The number of message IDs one part covers. A namespace with more messages than this
/// is generated in parts.
pub const PART_SIZE: u32 = 64;

/// The number of message IDs one part of the protocol index or of the routes covers. Those
/// modules hold a few lines for each message of the whole schema, so their parts are
/// larger than a namespace's.
pub const INDEX_PART_SIZE: u32 = 512;

/// The messages one generated module covers: a whole namespace, or one part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slice<'a> {
    pub namespace: &'a str,
    pub part: Option<u32>,
    /// Indexes into the schema's messages, in their order there.
    pub messages: Vec<usize>,
}

impl Slice<'_> {
    /// The slice's module as an instance path below the one that holds a module for each
    /// namespace: `Inventory`, or `Inventory.Part3`.
    pub fn instance_path(&self) -> String {
        match self.part {
            Some(part) => format!("{}.{}", self.namespace, part_name(part)),
            None => self.namespace.to_owned(),
        }
    }

    /// The directory and the name of the slice's file, given the directory that holds a
    /// module for each namespace.
    pub fn file(&self, directory: &str) -> (String, String) {
        match self.part {
            Some(part) => (fs::join(directory, self.namespace), part_name(part)),
            None => (directory.to_owned(), self.namespace.to_owned()),
        }
    }

    /// The expression for the instance that holds a module for each namespace, written
    /// from the slice's own module, which is one level further down when it is a part.
    pub fn up(&self) -> &'static str {
        match self.part {
            Some(_) => "script.Parent.Parent",
            None => "script.Parent",
        }
    }
}

pub fn part_name(part: u32) -> String {
    format!("Part{part}")
}

pub fn part_of(id: u32) -> u32 {
    (id - FIRST_ID) / PART_SIZE
}

pub fn index_part_of(id: u32) -> u32 {
    (id - FIRST_ID) / INDEX_PART_SIZE
}

/// The parts the protocol index and the routes are generated in, in order, or none when
/// the schema is small enough for them to stay whole.
pub fn index_parts(ids: &[u32]) -> Vec<u32> {
    if ids.len() <= INDEX_PART_SIZE as usize {
        return Vec::new();
    }
    let mut parts: Vec<u32> = ids.iter().map(|&id| index_part_of(id)).collect();
    parts.sort_unstable();
    parts.dedup();
    parts
}

/// The slices of a namespace, in order of part. A namespace without messages has none.
pub fn slices<'a>(schema: &'a Schema, ids: &[u32], namespace: &'a str) -> Vec<Slice<'a>> {
    let messages: Vec<usize> = schema
        .messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.namespace == namespace)
        .map(|(index, _)| index)
        .collect();
    if messages.is_empty() {
        return Vec::new();
    }
    if messages.len() <= PART_SIZE as usize {
        return vec![Slice {
            namespace,
            part: None,
            messages,
        }];
    }

    let mut parts: Vec<u32> = messages.iter().map(|&index| part_of(ids[index])).collect();
    parts.sort_unstable();
    parts.dedup();
    parts
        .into_iter()
        .map(|part| Slice {
            namespace,
            part: Some(part),
            messages: messages
                .iter()
                .copied()
                .filter(|&index| part_of(ids[index]) == part)
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Delivery, Message, Origin, Side};
    use crate::source::{FileId, Span};

    fn schema(namespace: &str, count: usize) -> Schema {
        let messages = (0..count)
            .map(|index| Message {
                namespace: namespace.to_owned(),
                name: format!("E{index:04}"),
                from: Side::Client,
                delivery: Delivery::Reliable,
                arguments: Vec::new(),
                batch: false,
                rate: None,
                request: None,
                origin: Origin {
                    file: FileId(0),
                    span: Span { start: 0, end: 0 },
                },
            })
            .collect();
        Schema {
            messages,
            ..Schema::default()
        }
    }

    #[test]
    fn a_namespace_at_the_part_size_is_one_module() {
        let schema = schema("Game", PART_SIZE as usize);
        let ids: Vec<u32> = (0..PART_SIZE).map(|index| FIRST_ID + index).collect();
        let slices = slices(&schema, &ids, "Game");
        assert_eq!(slices.len(), 1);
        assert_eq!(slices[0].part, None);
        assert_eq!(slices[0].instance_path(), "Game");
        assert_eq!(slices[0].file("out"), ("out".to_owned(), "Game".to_owned()));
    }

    #[test]
    fn a_larger_namespace_is_split_by_id() {
        let schema = schema("Game", PART_SIZE as usize + 1);
        // The last message was added late and has an ID far from the others.
        let mut ids: Vec<u32> = (0..PART_SIZE).map(|index| FIRST_ID + index).collect();
        ids.push(FIRST_ID + 5 * PART_SIZE + 3);
        // Declared second, but given the last ID of the first block.
        ids.swap(1, PART_SIZE as usize - 1);

        let slices = slices(&schema, &ids, "Game");
        let parts: Vec<Option<u32>> = slices.iter().map(|slice| slice.part).collect();
        assert_eq!(parts, [Some(0), Some(5)]);
        assert_eq!(slices[0].messages.len(), PART_SIZE as usize);
        assert_eq!(slices[0].messages[1], 1);
        assert_eq!(slices[1].messages, [PART_SIZE as usize]);
        assert_eq!(slices[1].instance_path(), "Game.Part5");
        assert_eq!(
            slices[1].file("out"),
            ("out/Game".to_owned(), "Part5".to_owned())
        );
    }

    #[test]
    fn the_index_is_split_by_id_past_its_part_size() {
        let whole: Vec<u32> = (0..INDEX_PART_SIZE).map(|index| FIRST_ID + index).collect();
        assert!(index_parts(&whole).is_empty());

        let mut split = whole;
        split.push(FIRST_ID + 3 * INDEX_PART_SIZE);
        assert_eq!(index_parts(&split), [0, 3]);
        assert_eq!(index_part_of(FIRST_ID + INDEX_PART_SIZE - 1), 0);
        assert_eq!(index_part_of(FIRST_ID + INDEX_PART_SIZE), 1);
    }

    #[test]
    fn a_namespace_without_messages_has_no_slices() {
        let schema = schema("Game", 3);
        assert!(slices(&schema, &[16, 17, 18], "Other").is_empty());
    }
}
