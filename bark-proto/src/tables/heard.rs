//! The heard table: the sleepy nodes a node has heard beat on its home
//! channel, or whose own message it took, by ID, for delivery (spec
//! "Heard table", "Delivery").

use crate::event::MAX_FRAME;
use crate::ids::NodeId;
use crate::node::Config;
use crate::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS};
use crate::tables::fixed::FixedVec;
use crate::tables::{attempt_span, retry_waits};
use crate::time::{Duration, Instant};

/// Table capacity: the sleepy nodes whose beats a relay on a roof can
/// decode at the design density, about 246; the delivery queue is
/// sized from it (spec "Heard table", "Capacity and sizing").
pub const HEARD: usize = 256;

/// The longest interval between two heartbeats of a sleepy node: half the
/// delivery TTL, 300 s (spec "Beats").
pub const fn beat_period(delivery_ttl: Duration) -> Duration {
    delivery_ttl.div(2)
}

/// The table's parameters, from a configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeardParams {
    /// How long an entry is kept after the last frame heard from its node.
    pub keep: Duration,
    /// How long a sleepy node listens after its beat: an attempt under
    /// way, 238.56 ms, then a hand-over, as [`linger`](Self::linger):
    /// 3387.36 ms (spec "Delivery").
    pub awake: Duration,
    /// How long it listens after it has answered a message: one hand-over
    /// with all its attempts and retry waits, 3148.80 ms.
    pub linger: Duration,
}

impl HeardParams {
    /// From the protocol configuration.
    pub const fn from_config(config: &Config) -> HeardParams {
        let attempt = attempt_span(config.numbers.ack_timeout).as_micros();
        let span = attempt * config.numbers.hop_attempts as u64
            + retry_waits(config.numbers.retry_backoff, config.numbers.hop_attempts).as_micros();
        let under_way = time_on_air(MAX_FRAME as u8, MIN_PREAMBLE_SYMBOLS).as_micros()
            + config.numbers.ack_timeout.as_micros();
        HeardParams {
            keep: beat_period(config.numbers.delivery_ttl).mul(2),
            awake: Duration::from_micros(under_way + span),
            linger: Duration::from_micros(span),
        }
    }
}

/// A sleepy node heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeardNode {
    /// Its ID.
    pub id: NodeId,
    /// Its home channel, where it listens.
    pub home: Channel,
    /// When the last frame from it was heard: a beat, its DATA or its ACK.
    pub last_heard: Instant,
    /// Until when it listens.
    pub awake_until: Instant,
    /// What is marked of it, [`MISSED`] and [`TELL`], in one byte: the
    /// entry stays 24 bytes, as the table is 256 of them.
    marks: u8,
}

/// A delivery to it went unanswered since its last beat: it is not
/// listening, and its messages wait for its next beat.
const MISSED: u8 = 1;
/// It asked for this node's status, and the answer has not gone (spec
/// "Neighbour status").
const TELL: u8 = 2;

impl HeardNode {
    /// Whether a delivery to it went unanswered since its last beat.
    pub fn missed(&self) -> bool {
        self.marks & MISSED != 0
    }

    /// Whether this node owes it the answer to its ask.
    pub fn tell(&self) -> bool {
        self.marks & TELL != 0
    }

    fn mark(&mut self, mark: u8, on: bool) {
        self.marks = if on {
            self.marks | mark
        } else {
            self.marks & !mark
        };
    }
}

/// The heard table, of up to `N` nodes: a sleepy node keeps none (spec
/// "Heard table").
///
/// Its few fields first, then the items: an event reads the first and
/// seldom the items ([`crate::Node`]'s layout).
#[derive(Clone)]
#[repr(C)]
pub struct Heard<const N: usize = HEARD> {
    params: HeardParams,
    nodes: FixedVec<HeardNode, N>,
}

const EMPTY: HeardNode = HeardNode {
    id: NodeId::NONE,
    home: match Channel::new(0) {
        Some(c) => c,
        None => panic!("the plan has channels"),
    },
    last_heard: Instant::ZERO,
    awake_until: Instant::ZERO,
    marks: 0,
};

impl<const N: usize> Heard<N> {
    /// An empty table.
    pub const fn from_config(config: &Config) -> Heard<N> {
        Heard {
            nodes: FixedVec::new(EMPTY),
            params: HeardParams::from_config(config),
        }
    }

    /// The parameters.
    pub fn params(&self) -> &HeardParams {
        &self.params
    }

    /// Number of entries, expired ones not yet removed included.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether there are no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The entries.
    pub fn iter(&self) -> impl Iterator<Item = &HeardNode> {
        self.nodes.as_slice().iter()
    }

    /// The entry of `id`.
    pub fn get(&self, id: NodeId) -> Option<&HeardNode> {
        self.iter().find(|n| n.id == id)
    }

    fn get_mut(&mut self, id: NodeId) -> Option<&mut HeardNode> {
        self.nodes.as_mut_slice().iter_mut().find(|n| n.id == id)
    }

    /// A beat of `id` on `home` was heard at `now`: it listens now.
    /// Returns whether it is in the table.
    pub fn heard(&mut self, id: NodeId, home: Channel, now: Instant) -> bool {
        let awake = now + self.params.awake;
        if let Some(n) = self.get_mut(id) {
            n.home = home;
            n.last_heard = now;
            n.awake_until = awake;
            n.mark(MISSED, false);
            return true;
        }
        self.enter(HeardNode {
            id,
            home,
            last_heard: now,
            awake_until: awake,
            marks: 0,
        })
    }

    /// This node took `id`'s own message, sent from its home channel
    /// `home`, at `now`: it enters the table if it is not there, though
    /// not listening until its next beat (spec "Heard table"). Returns
    /// whether it is in the table.
    pub fn own_taken(&mut self, id: NodeId, home: Channel, now: Instant) -> bool {
        if self.get(id).is_some() {
            self.sent(id, home, now);
            return true;
        }
        self.enter(HeardNode {
            id,
            home,
            last_heard: now,
            awake_until: now,
            marks: 0,
        })
    }

    /// Put `new`, not in the table, in a free place, else in that of an
    /// expired entry, else of the one heard longest ago.
    fn enter(&mut self, new: HeardNode) -> bool {
        let now = new.last_heard;
        if self.nodes.push(new).is_ok() {
            return true;
        }
        let keep = self.params.keep;
        let slots = self.nodes.as_mut_slice();
        let expired = slots.iter().position(|n| now.since(n.last_heard) >= keep);
        let oldest = || {
            let (i, _) = slots.iter().enumerate().min_by_key(|(_, n)| n.last_heard)?;
            Some(i)
        };
        match expired.or_else(oldest) {
            Some(i) => {
                slots[i] = new;
                true
            }
            None => false,
        }
    }

    /// Whether `id` listens at `now`.
    pub fn awake(&self, id: NodeId, now: Instant) -> bool {
        self.get(id)
            .is_some_and(|n| now < n.awake_until && !n.missed())
    }

    /// `id` took a message at `now`: it listens one hand-over for the next.
    pub fn took(&mut self, id: NodeId, now: Instant) {
        let awake = now + self.params.linger;
        if let Some(n) = self.get_mut(id) {
            n.awake_until = awake;
            n.mark(MISSED, false);
            n.last_heard = now;
        }
    }

    /// A DATA of `id`'s own, sent from its home channel `home`, was heard
    /// at `now`: it is in reach, and listens on `home`. Sending says
    /// nothing of whether it listens now.
    pub fn sent(&mut self, id: NodeId, home: Channel, now: Instant) {
        if let Some(n) = self.get_mut(id) {
            n.home = home;
            n.last_heard = now;
        }
    }

    /// `id` now listens on `home`.
    pub fn moved(&mut self, id: NodeId, home: Channel) {
        if let Some(n) = self.get_mut(id) {
            n.home = home;
        }
    }

    /// A delivery to `id` went unanswered: it is not listening.
    pub fn missed(&mut self, id: NodeId) {
        if let Some(n) = self.get_mut(id) {
            n.mark(MISSED, true);
        }
    }

    /// `id` asked for this node's status: the answer is owed if it is in
    /// the table (spec "Neighbour status"). Returns whether it is.
    pub fn tell_due(&mut self, id: NodeId) -> bool {
        let Some(n) = self.get_mut(id) else {
            return false;
        };
        n.mark(TELL, true);
        true
    }

    /// The next node owed an answer, if any.
    pub fn next_tell(&self) -> Option<NodeId> {
        self.iter().find(|n| n.tell()).map(|n| n.id)
    }

    /// The answer to `id` went, or was given up.
    pub fn told(&mut self, id: NodeId) {
        if let Some(n) = self.get_mut(id) {
            n.mark(TELL, false);
        }
    }

    /// Empty the table.
    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// What [`Heard::from_config`] builds, made where the table lies,
    /// with no copy of it on the stack.
    pub fn reset(&mut self, config: &Config) {
        self.params = HeardParams::from_config(config);
        self.nodes.clear();
    }

    /// Remove every entry of a node not heard for two beat periods at `now`.
    pub fn expire(&mut self, now: Instant) {
        let keep = self.params.keep;
        self.nodes.retain(|n| now.since(n.last_heard) < keep);
    }

    /// When the next entry expires, if any.
    pub fn next_expiry(&self) -> Option<Instant> {
        if self.is_empty() {
            return None;
        }
        self.iter().map(|n| n.last_heard + self.params.keep).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: u64) -> Instant {
        Instant::from_micros(s * 1_000_000)
    }

    fn id(i: u32) -> NodeId {
        NodeId::from_u64(i as u64 + 1)
    }

    fn ch(i: u8) -> Channel {
        Channel::new(i).unwrap()
    }

    #[test]
    fn params_follow_the_design() {
        let p = HeardParams::from_config(&Config::default());
        assert_eq!(
            beat_period(Config::default().numbers.delivery_ttl),
            Duration::from_secs(300)
        );
        assert_eq!(p.keep, Duration::from_secs(600));
        // 3 × 738.56 ms + 311.04 + 622.08 ms, after 138.56 + 100 ms.
        assert_eq!(p.linger, Duration::from_micros(3_148_800));
        assert_eq!(p.awake, Duration::from_micros(238_560 + 3_148_800));
    }

    #[test]
    fn a_beat_wakes_the_node_for_a_window() {
        let mut t = Heard::<HEARD>::from_config(&Config::default());
        let awake = t.params().awake;
        assert!(t.heard(id(1), ch(3), at(10)));
        assert!(t.awake(id(1), at(10) + (awake - Duration::from_micros(1))));
        assert!(!t.awake(id(1), at(10) + awake));
        t.took(id(1), at(15));
        let linger = t.params().linger;
        assert!(t.awake(id(1), at(15) + (linger - Duration::from_micros(1))));
        assert!(!t.awake(id(1), at(15) + linger));
        t.took(id(1), at(15));
        t.missed(id(1));
        assert!(!t.awake(id(1), at(16)), "a missed delivery: asleep");
        assert!(t.heard(id(1), ch(4), at(300)));
        let n = *t.get(id(1)).unwrap();
        assert_eq!((n.home, n.missed()), (ch(4), false));
        assert!(t.awake(id(1), at(300)));
    }

    /// A node heard by its own DATA or by taking a message is kept as by
    /// a beat, and its DATA names the channel it listens on.
    #[test]
    fn any_frame_from_a_node_keeps_it() {
        let mut t = Heard::<HEARD>::from_config(&Config::default());
        assert!(t.heard(id(1), ch(3), at(0)));
        t.sent(id(1), ch(5), at(500));
        assert!(!t.awake(id(1), at(500)), "sending is not listening");
        t.expire(at(1000));
        assert_eq!(t.get(id(1)).map(|n| n.home), Some(ch(5)));
        t.took(id(1), at(1050));
        t.expire(at(1600));
        assert!(t.get(id(1)).is_some());
        t.expire(at(1650));
        assert!(t.get(id(1)).is_none());
        t.sent(id(2), ch(5), at(1650));
        assert!(t.is_empty(), "DATA alone does not make a node sleepy");
    }

    /// A node whose own message is taken enters the table on the channel
    /// its DATA names, not listening until its next beat, and is kept as
    /// any entry; taken again, it is only renewed (spec "Heard table").
    #[test]
    fn an_own_message_taken_enters_a_node_not_listening() {
        let mut t = Heard::<HEARD>::from_config(&Config::default());
        assert!(t.own_taken(id(1), ch(5), at(10)));
        let n = *t.get(id(1)).unwrap();
        assert_eq!((n.home, n.last_heard, n.missed()), (ch(5), at(10), false));
        assert!(!t.awake(id(1), at(10)), "sending is not listening");
        assert_eq!(t.next_expiry(), Some(at(610)));
        assert!(t.heard(id(1), ch(5), at(100)));
        assert!(t.awake(id(1), at(100)));
        assert!(t.own_taken(id(1), ch(6), at(101)));
        let n = *t.get(id(1)).unwrap();
        assert_eq!((n.home, n.last_heard), (ch(6), at(101)));
        assert!(t.awake(id(1), at(101)), "its window goes on");
        t.expire(at(700));
        assert!(t.get(id(1)).is_some());
        t.expire(at(701));
        assert!(t.is_empty());
    }

    /// In a full table a node entered by its own message takes the place of
    /// the one heard longest ago, as a newcomer by its beat does.
    #[test]
    fn an_own_message_taken_makes_way_in_a_full_table() {
        let mut t = Heard::<HEARD>::from_config(&Config::default());
        for i in 0..HEARD as u32 {
            assert!(t.heard(id(i), ch(0), at(i as u64)));
        }
        assert!(t.own_taken(id(1000), ch(2), at(300)));
        assert!(t.get(id(0)).is_none(), "the longest unheard went");
        assert_eq!(t.get(id(1000)).map(|n| n.home), Some(ch(2)));
        assert_eq!(t.len(), HEARD);
    }

    /// An ask is answered once, and only for a node in the table; a beat
    /// or a missed delivery leaves the answer owed.
    #[test]
    fn an_ask_from_a_node_in_the_table_is_owed_one_answer() {
        let mut t = Heard::<HEARD>::from_config(&Config::default());
        assert!(!t.tell_due(id(1)), "not in the table");
        assert!(t.heard(id(1), ch(3), at(0)));
        assert!(t.tell_due(id(1)));
        t.missed(id(1));
        assert!(t.heard(id(1), ch(3), at(1)));
        assert_eq!(t.next_tell(), Some(id(1)));
        assert!(!t.get(id(1)).unwrap().missed());
        t.told(id(1));
        assert_eq!(t.next_tell(), None);
    }

    /// A full table makes way for every newcomer, weak or strong, in the
    /// place of the node heard longest ago, which listens no longer.
    #[test]
    fn entries_last_two_periods_and_the_longest_unheard_makes_way() {
        let mut t = Heard::<HEARD>::from_config(&Config::default());
        for i in 0..HEARD as u32 {
            assert!(t.heard(id(i), ch(0), at(i as u64)));
        }
        assert!(t.heard(id(1000), ch(0), at(300)), "a weak newcomer");
        assert!(t.get(id(0)).is_none(), "the longest unheard went");
        assert!(t.awake(id(1000), at(300)));
        assert!(t.heard(id(1), ch(0), at(301)), "a beat renews");
        assert!(t.heard(id(1001), ch(0), at(302)));
        assert!(t.get(id(2)).is_none() && t.get(id(1)).is_some());
        assert_eq!(t.next_expiry(), Some(at(603)));
        t.expire(at(855));
        assert_eq!(t.len(), HEARD - 255 + 2);
    }
}
