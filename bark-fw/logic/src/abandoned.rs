//! An image a phone began to stage and left (spec "Phone link", "Updates
//! from the phone"): kept while a paired phone, which may go on with it,
//! is linked, and for [`KEPT_US`] after the last one's link ended; then
//! dropped, as the staged slot it holds is the mesh's too.

/// How long an image begun and not committed is kept with no paired phone
/// linked: the delivery TTL, 600 s, the least time the network keeps what
/// it holds for a node (spec "Nodes"; `Numbers::delivery_ttl`).
pub const KEPT_US: u64 = bark_proto::Config::DEFAULT.numbers.delivery_ttl.as_micros();

/// What to do now about an image begun.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Nothing to time: none begun, or a phone that may go on is linked.
    Keep,
    /// Kept; look again at this time, µs.
    Until(u64),
    /// Drop it.
    Drop,
}

/// When the last link of a paired phone ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abandoned {
    linked: bool,
    /// When `linked` last turned false, µs.
    since: u64,
}

impl Abandoned {
    /// At boot: no phone linked, nothing begun.
    pub const fn new() -> Abandoned {
        Abandoned {
            linked: false,
            since: 0,
        }
    }

    /// At `now`, µs, a paired phone is `linked` or not. Whether that
    /// changed, so that [`Abandoned::look`] may say otherwise.
    pub fn seen(&mut self, now: u64, linked: bool) -> bool {
        if self.linked && !linked {
            self.since = now;
        }
        let changed = self.linked != linked;
        self.linked = linked;
        changed
    }

    /// At `now`, µs, with an image `begun` and not committed or not: what
    /// to do about it. A committed image is never dropped.
    pub fn look(&self, now: u64, begun: bool) -> Look {
        if !begun || self.linked {
            return Look::Keep;
        }
        let until = self.since.saturating_add(KEPT_US);
        match now >= until {
            true => Look::Drop,
            false => Look::Until(until),
        }
    }
}

impl Default for Abandoned {
    fn default() -> Self {
        Abandoned::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000;

    #[test]
    fn the_wait_is_the_delivery_ttl() {
        assert_eq!(KEPT_US, 600 * S);
    }

    #[test]
    fn kept_while_a_paired_phone_is_linked() {
        let mut a = Abandoned::new();
        assert!(a.seen(10 * S, true));
        assert!(!a.seen(11 * S, true));
        assert_eq!(a.look(10_000 * S, true), Look::Keep);
    }

    #[test]
    fn nothing_begun_is_nothing_to_time() {
        let mut a = Abandoned::new();
        a.seen(10 * S, true);
        a.seen(20 * S, false);
        assert_eq!(a.look(10_000 * S, false), Look::Keep);
    }

    #[test]
    fn dropped_the_delivery_ttl_after_the_last_link_ended() {
        let mut a = Abandoned::new();
        a.seen(10 * S, true);
        a.seen(20 * S, false);
        assert_eq!(a.look(20 * S, true), Look::Until(620 * S));
        assert_eq!(a.look(619 * S, true), Look::Until(620 * S));
        assert_eq!(a.look(620 * S, true), Look::Drop);
    }

    #[test]
    fn a_link_that_comes_again_starts_the_wait_again() {
        let mut a = Abandoned::new();
        a.seen(10 * S, true);
        a.seen(20 * S, false);
        a.seen(500 * S, true);
        assert_eq!(a.look(700 * S, true), Look::Keep);
        a.seen(700 * S, false);
        assert_eq!(a.look(1_000 * S, true), Look::Until(1_300 * S));
        // Seen unlinked again, the wait is not moved.
        assert!(!a.seen(1_100 * S, false));
        assert_eq!(a.look(1_300 * S, true), Look::Drop);
    }

    #[test]
    fn a_committed_image_is_never_dropped() {
        let mut a = Abandoned::new();
        a.seen(10 * S, true);
        a.seen(20 * S, false);
        // Committed, the caller has nothing begun.
        assert_eq!(a.look(u64::MAX, false), Look::Keep);
    }
}
