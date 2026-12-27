//! The token buckets the server holds a player to, and how each is shared between the two
//! remotes. Both sides are generated with the same numbers: the client keeps what it sends
//! inside what the server is sure to take.

use crate::config::Budgets;
use crate::layout::{Extent, Layout, Limits, FRAME_HEADER};
use crate::model::{Delivery, Schema, Side};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bucket {
    pub per_second: u64,
    /// What the server's bucket holds.
    pub burst: u64,
    /// What an unreliable packet has to leave in it for the reliable ones.
    pub kept: u64,
    /// What the client's own bucket holds, which its automatic flush stays inside.
    pub paced: u64,
}

impl Bucket {
    /// `reliable` and `unreliable` are the most that a full bucket has to be able to give one
    /// message of each kind. `unreliable` is `None` when the client sends nothing unreliable.
    fn new(per_second: u64, burst: u64, reliable: u64, unreliable: Option<u64>) -> Bucket {
        // The client uses less than there is, since the network can bring packets closer
        // together than they were sent.
        let margin = |room: u64| room.div_ceil(4).min(per_second.div_ceil(2));
        let half = burst / 2;
        let kept = half
            .max(reliable + margin(half))
            .min(burst.saturating_sub(unreliable.unwrap_or(1)));
        // What the server is sure to have for reliable packets.
        let room = if unreliable.is_some() { kept } else { burst };
        Bucket {
            per_second,
            burst,
            kept,
            paced: (room - margin(room)).max(reliable),
        }
    }

    /// What unreliable packets can take from a full bucket.
    fn spare(&self) -> u64 {
        self.burst - self.kept
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buckets {
    pub packets: Bucket,
    pub bytes: Bucket,
    pub messages: Bucket,
    pub decode_cost: Bucket,
}

impl Buckets {
    /// A bucket holds two seconds of its rate, and never less than a full packet needs.
    pub fn new(schema: &Schema, layout: &Layout, limits: &Limits, budgets: &Budgets) -> Buckets {
        let largest = |delivery: Delivery, measure: fn(&Extent) -> u64| {
            schema
                .messages
                .iter()
                .zip(&layout.messages)
                .filter(|(message, _)| message.from == Side::Client && message.delivery == delivery)
                .map(|(_, extent)| measure(extent))
                .max()
        };
        let cost = |extent: &Extent| extent.max_cost;
        let frame = |extent: &Extent| extent.max_size + FRAME_HEADER;
        let unreliable_cost = largest(Delivery::Unreliable, cost);
        let unreliable = |amount: u64| unreliable_cost.map(|_| amount);
        Buckets {
            packets: Bucket::new(
                budgets.packets_per_second,
                2 * budgets.packets_per_second,
                1,
                unreliable(1),
            ),
            bytes: Bucket::new(
                budgets.bytes_per_second,
                2 * budgets
                    .bytes_per_second
                    .max(limits.reliable_packet_to_server)
                    .max(limits.unreliable_packet),
                largest(Delivery::Reliable, frame).unwrap_or(0),
                unreliable(limits.unreliable_packet),
            ),
            messages: Bucket::new(
                budgets.messages_per_second,
                (2 * budgets.messages_per_second).max(limits.frames_to_server),
                1,
                unreliable(1),
            ),
            decode_cost: Bucket::new(
                budgets.decode_cost_per_second,
                (2 * budgets.decode_cost_per_second).max(limits.decode_cost_to_server),
                largest(Delivery::Reliable, cost).unwrap_or(0),
                unreliable_cost,
            ),
        }
    }

    /// The most messages in one of the client's batches, which the server has to be able to
    /// take without touching what it keeps.
    pub fn batch_messages(&self, limits: &Limits) -> u64 {
        limits.frames_to_server.min(self.messages.spare())
    }

    pub fn batch_cost(&self, limits: &Limits) -> u64 {
        limits.decode_cost_to_server.min(self.decode_cost.spare())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_bucket_is_kept_and_the_client_uses_less() {
        let shared = Bucket::new(120, 240, 1, Some(1));
        assert_eq!((shared.kept, shared.paced), (120, 90));
        let alone = Bucket::new(120, 240, 1, None);
        assert_eq!((alone.kept, alone.paced), (120, 180));
    }

    #[test]
    fn a_bucket_much_larger_than_its_rate_keeps_a_margin_of_half_a_second() {
        let bucket = Bucket::new(1_000, 2_000_000, 1_000_000, None);
        assert_eq!(bucket.paced, 1_999_500);
        let shared = Bucket::new(4_000, 32_768, 16_384, Some(960));
        assert_eq!((shared.kept, shared.paced), (18_384, 16_384));
    }

    #[test]
    fn every_message_fits_and_the_client_stays_a_quarter_of_a_second_inside() {
        let sizes = [1, 2, 3, 4, 7, 64, 960, 16_384];
        for per_second in sizes {
            for reliable in sizes {
                for unreliable in sizes {
                    let burst = (2 * per_second).max(reliable).max(unreliable);
                    let bucket = Bucket::new(per_second, burst, reliable, Some(unreliable));
                    assert!(bucket.kept + unreliable <= burst, "{bucket:?}");
                    assert!(bucket.paced >= reliable, "{bucket:?}");
                    // Only a bucket too small for one of each cannot keep them apart.
                    if reliable + unreliable <= burst {
                        assert!(bucket.paced <= bucket.kept, "{bucket:?}");
                    }
                    if reliable + per_second.div_ceil(2) + unreliable <= burst {
                        assert!(4 * (bucket.kept - bucket.paced) >= per_second, "{bucket:?}");
                    }
                }
                let burst = (2 * per_second).max(2 * reliable);
                let bucket = Bucket::new(per_second, burst, reliable, None);
                assert!(4 * (burst - bucket.paced) >= per_second, "{bucket:?}");
            }
        }
    }
}
