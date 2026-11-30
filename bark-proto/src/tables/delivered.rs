//! The long IDs of the messages this relay has delivered as owner, so that a later copy,
//! from any neighbour, is ACKed and not delivered again (spec "Owner",
//! "Delivery queue").
//!
//! Entries have no lifetime: when full, a new one replaces the least
//! recently active, as message records do. The size is the delivery
//! queue's: above it a late copy of a forgotten one is delivered twice,
//! which the app, whose payloads are unique, can recognise.

use crate::ids::MsgId;
use crate::tables::delivery::DELIVERY_QUEUE;
use crate::time::Instant;

/// Capacity, [`DELIVERY_QUEUE`] (spec "Delivery queue").
pub const DELIVERED: usize = DELIVERY_QUEUE;

const _: () = assert!(DELIVERED == 41);

/// The delivered window.
#[derive(Clone)]
pub struct Delivered {
    /// Each ID with when it was last delivered or offered.
    entries: [(MsgId, Instant); DELIVERED],
    len: usize,
}

impl Delivered {
    /// Empty.
    pub const fn new() -> Delivered {
        Delivered {
            entries: [(MsgId::UNUSED, Instant::ZERO); DELIVERED],
            len: 0,
        }
    }

    /// Whether `id` is remembered as delivered.
    pub fn contains(&self, id: MsgId) -> bool {
        self.entries[..self.len].iter().any(|&(i, _)| i == id)
    }

    /// A copy of `id` arrived at `now`: whether it was delivered. A
    /// remembered one is active again.
    pub fn offered(&mut self, id: MsgId, now: Instant) -> bool {
        match self.entries[..self.len].iter_mut().find(|(i, _)| *i == id) {
            Some(e) => {
                e.1 = now;
                true
            }
            None => false,
        }
    }

    /// Record that `id` was delivered at `now`.
    pub fn insert(&mut self, id: MsgId, now: Instant) {
        if self.offered(id, now) {
            return;
        }
        if self.len < DELIVERED {
            self.entries[self.len] = (id, now);
            self.len += 1;
            return;
        }
        if let Some(e) = self.entries.iter_mut().min_by_key(|(_, at)| *at) {
            *e = (id, now);
        }
    }
}

impl Default for Delivered {
    fn default() -> Self {
        Delivered::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: u64) -> Instant {
        Instant::from_micros(s * 1_000_000)
    }

    #[test]
    fn least_recently_active_goes_first() {
        let mut d = Delivered::new();
        assert!(
            !d.contains(MsgId::test(0)),
            "an empty slot is not message 0"
        );
        d.insert(MsgId::test(7), at(0));
        assert!(d.contains(MsgId::test(7)), "no lifetime");
        for i in 0..DELIVERED as u32 - 1 {
            d.insert(MsgId::test(100 + i), at(1 + i as u64));
        }
        assert!(d.contains(MsgId::test(7)), "full, nothing replaced yet");
        // A copy makes 7 the most recently active; 100 goes instead.
        assert!(d.offered(MsgId::test(7), at(100)));
        assert!(!d.offered(MsgId::test(999), at(100)));
        d.insert(MsgId::test(999), at(101));
        assert!(d.contains(MsgId::test(7)) && d.contains(MsgId::test(999)));
        assert!(!d.contains(MsgId::test(100)) && d.contains(MsgId::test(101)));
    }

    #[test]
    fn another_message_with_the_same_id_was_not_delivered() {
        let a = MsgId::test(1);
        let mut bytes = a.to_bytes();
        bytes[5] ^= 1;
        let b = MsgId::from_bytes(bytes);
        assert_eq!(a.wire(), b.wire());
        let mut d = Delivered::new();
        d.insert(a, at(0));
        assert!(!d.contains(b) && !d.offered(b, at(1)));
    }
}
