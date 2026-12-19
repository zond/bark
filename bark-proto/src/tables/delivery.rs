//! The delivery queue and the inbox (spec "Delivery queue"): messages
//! that have reached their owner, kept oldest first. The delivery queue
//! holds those for a sleepy node it hears, or that wait for a neighbour
//! leaving the air; a stale one stays until a full queue needs its place
//! ([`DeliveryQueue::make_room`]). The inbox holds those for the node's
//! own application, each until the application confirms it: none makes
//! way.
//!
//! A message already queued is not queued twice (same `msg_id`): a
//! duplicate that slipped past the message records costs nothing here.
//! The 6 bytes each of [`Queued::holds`] and [`Queued::dst_id`] fit in
//! what the entry's alignment left free.

use crate::ids::{MsgId, NodeId};
use crate::node::Config;
use crate::position::Position;
use crate::radio::Channel;
use crate::tables::fixed::FixedVec;
use crate::tables::heard::HEARD;
use crate::tables::send_queue::Message;
use crate::time::{Duration, Instant};
use crate::wire::MAX_PAYLOAD;

/// Texts a user receives a day at the design rate, ≈23 at 300 000 users
/// (spec "Capacity and sizing").
pub const TEXTS_PER_DAY: u64 = 23;

/// Queue capacity for `nodes` sleepy nodes and messages that live `ttl`:
/// what arrives for them in a TTL at [`TEXTS_PER_DAY`].
pub const fn queue_for(nodes: usize, ttl: Duration) -> usize {
    const DAY: u64 = 86_400_000_000;
    (nodes as u64 * TEXTS_PER_DAY * ttl.as_micros()).div_ceil(DAY) as usize
}

/// Queue capacity for the heard table and the 10-minute TTL (spec "Delivery queue").
pub const DELIVERY_QUEUE: usize = queue_for(HEARD, Duration::from_secs(600));

const _: () = assert!(DELIVERY_QUEUE == 41);

/// The inbox's capacity, the messages a node keeps for its own
/// application until it confirms each: what one node receives in a day,
/// for a phone that connects once a day (spec "Receiving").
pub const INBOX: usize = queue_for(1, Duration::from_secs(86_400));

const _: () = assert!(INBOX == 23);

/// Whether a queued message is delivered from here or waits for a
/// neighbour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// Delivered from here to its node.
    Here {
        /// It went once with the long preamble in a flush to turn sleepy
        /// (spec "Delivery"): it does not again while it is held, through
        /// a later leave or a reboot.
        flushed: bool,
        /// The home channel its node named in a heartbeat as a node that
        /// is not sleepy, since a delivery to it went unanswered: it goes
        /// there directly (spec "Delivery").
        relay_home: Option<Channel>,
    },
    /// Waiting for this neighbour, leaving the air (spec "Delivery queue").
    For(NodeId),
}

impl Holds {
    /// Delivered from here, as it is first queued.
    pub const HERE: Holds = Holds::Here {
        flushed: false,
        relay_home: None,
    };
}

/// A queued message.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Queued {
    /// The message.
    pub msg_id: MsgId,
    /// Its destination position, which with `dst_id` and the payload makes
    /// its ID.
    pub dst_pos: Position,
    /// The node it is for: its destination, or the sleepy node it returns
    /// to (spec "Return to parent").
    pub node: NodeId,
    /// Its destination node.
    pub dst_id: NodeId,
    /// Whether it is delivered from here or waits for a neighbour.
    pub holds: Holds,
    /// When it was queued.
    pub enqueued: Instant,
    /// Its record's highest count when it was queued, raised by every
    /// later copy, which it goes on from (spec "Delivery queue", "Hop
    /// count").
    pub hops: crate::wire::Hops,
    /// The wrong-hop count, likewise.
    pub wrong: u8,
    /// Whether it asks for notices (spec "Notices"), as it came.
    pub ask: bool,
    len: u8,
    payload: [u8; MAX_PAYLOAD],
}

impl Queued {
    /// What fills a table's free places.
    const UNUSED: Queued = Queued {
        msg_id: MsgId::UNUSED,
        dst_pos: Position { lat: 0, lon: 0 },
        node: NodeId::NONE,
        dst_id: NodeId::NONE,
        holds: Holds::HERE,
        enqueued: Instant::ZERO,
        hops: 0,
        wrong: 0,
        ask: false,
        len: 0,
        payload: [0; MAX_PAYLOAD],
    };

    /// A message for `node`, its destination, asking for notices if
    /// `ask`, or `None` if `payload` exceeds [`MAX_PAYLOAD`].
    pub fn new(
        msg_id: MsgId,
        dst_pos: Position,
        node: NodeId,
        payload: &[u8],
        ask: bool,
        now: Instant,
    ) -> Option<Queued> {
        if payload.len() > MAX_PAYLOAD {
            return None;
        }
        let mut q = Queued {
            msg_id,
            dst_pos,
            node,
            dst_id: node,
            holds: Holds::HERE,
            enqueued: now,
            hops: 0,
            wrong: 0,
            ask,
            len: payload.len() as u8,
            payload: [0; MAX_PAYLOAD],
        };
        q.payload[..payload.len()].copy_from_slice(payload);
        Some(q)
    }

    /// The payload.
    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.len as usize]
    }

    /// The message.
    pub fn message(&self) -> Message {
        Message::new(self.dst_pos, self.dst_id, self.payload(), self.ask)
    }

    /// Whether it returns to a sleepy node, its parent, rather than goes to
    /// its destination (spec "Return to parent").
    pub fn returns(&self) -> bool {
        self.node != self.dst_id
    }

    /// Whether it waits for a neighbour leaving the air, not for
    /// delivery from here.
    pub fn waits(&self) -> bool {
        self.waits_for().is_some()
    }

    /// The neighbour leaving the air it waits for, if any.
    pub fn waits_for(&self) -> Option<NodeId> {
        match self.holds {
            Holds::For(id) => Some(id),
            Holds::Here { .. } => None,
        }
    }

    /// The home channel its node named as a relay, while it is delivered
    /// from here.
    pub fn relay_home(&self) -> Option<Channel> {
        match self.holds {
            Holds::Here { relay_home, .. } => relay_home,
            Holds::For(_) => None,
        }
    }
}

impl core::fmt::Debug for Queued {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Queued")
            .field("msg_id", &self.msg_id)
            .field("node", &self.node)
            .field("dst_id", &self.dst_id)
            .field("holds", &self.holds)
            .field("ask", &self.ask)
            .field("enqueued", &self.enqueued)
            .field("payload", &self.payload())
            .finish()
    }
}

/// What [`DeliveryQueue::push`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pushed {
    /// Queued.
    Queued,
    /// Already queued; nothing changed.
    Duplicate,
    /// The queue is full; nothing changed.
    Full,
}

/// Queue `q` in `entries`, unless it is queued already or they are full.
fn push<const N: usize>(entries: &mut FixedVec<Queued, N>, q: Queued) -> Pushed {
    if entries.as_slice().iter().any(|e| e.msg_id == q.msg_id) {
        return Pushed::Duplicate;
    }
    match entries.push(q) {
        Ok(()) => Pushed::Queued,
        Err(_) => Pushed::Full,
    }
}

/// The delivery queue, in arrival order, of up to `N` messages: a
/// sleepy node keeps only what it held when it turned sleepy, until the
/// send queue takes it (spec "Sleepy nodes").
///
/// Its few fields first, then the items: an event reads the first and
/// seldom the items ([`crate::Node`]'s layout).
#[derive(Clone)]
#[repr(C)]
pub struct DeliveryQueue<const N: usize = DELIVERY_QUEUE> {
    ttl: Duration,
    entries: FixedVec<Queued, N>,
}

impl<const N: usize> DeliveryQueue<N> {
    /// An empty queue whose messages turn stale after `ttl`.
    pub const fn new(ttl: Duration) -> DeliveryQueue<N> {
        DeliveryQueue {
            entries: FixedVec::new(Queued::UNUSED),
            ttl,
        }
    }

    /// An empty queue with `config.delivery_ttl`.
    pub const fn from_config(config: &Config) -> DeliveryQueue<N> {
        DeliveryQueue::new(config.numbers.delivery_ttl)
    }

    /// Number of queued messages.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether a new message would be refused.
    pub fn is_full(&self) -> bool {
        self.entries.is_full()
    }

    /// Queued messages, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Queued> {
        self.entries.as_slice().iter()
    }

    /// Queue a message, unless it is queued already or the queue is full.
    pub fn push(&mut self, q: Queued) -> Pushed {
        push(&mut self.entries, q)
    }

    /// Queued messages, oldest first, to change their marks.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Queued> {
        self.entries.as_mut_slice().iter_mut()
    }

    /// Empty the queue.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// What [`DeliveryQueue::from_config`] builds, made where the queue
    /// lies, with no copy of it on the stack.
    pub fn reset(&mut self, config: &Config) {
        self.ttl = config.numbers.delivery_ttl;
        self.entries.clear();
    }

    /// Take the message `msg_id`, e.g. once its delivery is acknowledged.
    pub fn remove(&mut self, msg_id: MsgId) -> Option<Queued> {
        let i = self.iter().position(|q| q.msg_id == msg_id)?;
        Some(self.entries.remove(i))
    }

    /// Whether a message arriving at `now` finds a place: a free one, or
    /// one a stale message, queued a TTL ago or longer, or a return held
    /// for a sleepy parent would make.
    pub fn has_room(&self, now: Instant) -> bool {
        self.places(now) > 0
    }

    /// How many messages arriving at `now`, one after another, find a
    /// place: the free ones, and those [`Self::make_room`] would make in
    /// turn, the stale messages from the oldest and then every return.
    pub fn places(&self, now: Instant) -> usize {
        let stale = self.iter().take_while(|q| self.stale(q, now)).count();
        let returns = self.iter().skip(stale).filter(|q| q.returns()).count();
        N - self.len() + stale + returns
    }

    /// When a message arriving finds a place ([`Self::has_room`]): at
    /// once if one is free or a return would make one, else once the
    /// oldest turns stale.
    pub fn room_at(&self) -> Instant {
        match self.stale_from() {
            Some(stale) if self.is_full() && !self.iter().any(Queued::returns) => stale,
            _ => Instant::ZERO,
        }
    }

    /// Make a place for a message arriving at `now` in a full queue: take
    /// the oldest message if it is stale, else the oldest return.
    pub fn make_room(&mut self, now: Instant) -> Option<Queued> {
        let i = self.yields(now).filter(|_| self.is_full())?;
        Some(self.entries.remove(i))
    }

    /// The message that gives its place up to a newer one: the oldest if
    /// stale, else the oldest return (spec "Delivery queue").
    fn yields(&self, now: Instant) -> Option<usize> {
        if self.iter().next().is_some_and(|q| self.stale(q, now)) {
            return Some(0);
        }
        self.iter().position(Queued::returns)
    }

    /// When the oldest message turns stale, if any.
    pub fn stale_from(&self) -> Option<Instant> {
        self.iter().next().map(|q| q.enqueued + self.ttl)
    }

    fn stale(&self, q: &Queued, now: Instant) -> bool {
        now.since(q.enqueued) >= self.ttl
    }
}

/// The inbox, in arrival order: the messages for the node's own
/// application, each until the application confirms it (spec "Delivery
/// queue", "Phone link"). None makes way for another, whatever its age: a
/// full inbox refuses.
#[derive(Clone)]
pub struct Inbox {
    entries: FixedVec<Queued, INBOX>,
}

impl Inbox {
    /// An empty inbox.
    pub const fn new() -> Inbox {
        Inbox {
            entries: FixedVec::new(Queued::UNUSED),
        }
    }

    /// Number of messages held.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the inbox is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether a new message would be refused.
    pub fn is_full(&self) -> bool {
        self.entries.is_full()
    }

    /// How many places are free.
    pub fn free(&self) -> usize {
        INBOX - self.len()
    }

    /// Messages held, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Queued> {
        self.entries.as_slice().iter()
    }

    /// Keep a message, unless it is kept already or the inbox is full.
    pub fn push(&mut self, q: Queued) -> Pushed {
        push(&mut self.entries, q)
    }

    /// The application has the oldest message, `msg_id`: forget it.
    /// Whether it was the oldest.
    pub fn confirm(&mut self, msg_id: MsgId) -> bool {
        let oldest = self.iter().next().is_some_and(|q| q.msg_id == msg_id);
        if oldest {
            self.entries.remove(0);
        }
        oldest
    }

    /// Empty the inbox.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

impl Default for Inbox {
    fn default() -> Inbox {
        Inbox::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: u64) -> Instant {
        Instant::from_micros(s * 1_000_000)
    }

    fn leaf(i: u8) -> NodeId {
        NodeId([i; 6])
    }

    fn msg(id: u32, to: u8, t: u64) -> Queued {
        Queued::new(
            MsgId::test(id),
            Position::default(),
            leaf(to),
            &id.to_be_bytes(),
            false,
            at(t),
        )
        .unwrap()
    }

    #[test]
    fn payload_bound() {
        let p = Position::default();
        assert!(Queued::new(MsgId::test(1), p, leaf(1), &[0; MAX_PAYLOAD], false, at(0)).is_some());
        assert!(Queued::new(
            MsgId::test(1),
            p,
            leaf(1),
            &[0; MAX_PAYLOAD + 1],
            false,
            at(0)
        )
        .is_none());
        assert_eq!(msg(7, 1, 0).payload(), &[0, 0, 0, 7]);
    }

    #[test]
    fn dedup_and_remove() {
        let mut q = DeliveryQueue::<DELIVERY_QUEUE>::from_config(&Config::default());
        assert_eq!(q.push(msg(1, 1, 0)), Pushed::Queued);
        assert_eq!(q.push(msg(2, 2, 1)), Pushed::Queued);
        assert_eq!(q.push(msg(3, 1, 2)), Pushed::Queued);
        assert_eq!(q.push(msg(3, 1, 3)), Pushed::Duplicate);
        assert_eq!(q.remove(MsgId::test(2)).unwrap().node, leaf(2));
        assert_eq!(q.remove(MsgId::test(2)), None);
        assert_eq!(q.remove(MsgId::test(1)).unwrap().node, leaf(1));
        assert_eq!(q.remove(MsgId::test(3)).unwrap().node, leaf(1));
        assert!(q.is_empty());
    }

    #[test]
    fn a_stale_message_stays_until_its_place_is_needed() {
        let mut q = DeliveryQueue::<4>::from_config(&Config::default());
        for i in 0..4 {
            q.push(msg(i, i as u8, 100 * i as u64));
        }
        // Not full: nothing goes, stale or not.
        q.remove(MsgId::test(3));
        assert!(q.has_room(at(10_000)));
        assert_eq!(q.make_room(at(10_000)), None);
        q.push(msg(3, 3, 300));
        // Full, the oldest not yet stale: no room.
        assert!(!q.has_room(at(599)));
        assert_eq!(q.make_room(at(599)), None);
        assert_eq!(q.places(at(599)), 0);
        // The oldest stale: it makes way, and only it.
        assert!(q.has_room(at(600)));
        assert_eq!(q.places(at(600)), 1);
        assert_eq!(q.places(at(700)), 2);
        assert_eq!(q.make_room(at(800)).unwrap().msg_id, MsgId::test(0));
        assert_eq!(q.make_room(at(800)), None);
        assert_eq!(q.len(), 3);
    }

    /// A full queue makes as many places, one after another, as
    /// `make_room` would: the stale messages from the oldest, then every
    /// return.
    #[test]
    fn the_places_a_full_queue_makes_are_its_stale_oldest_and_its_returns() {
        let mut q = DeliveryQueue::<4>::from_config(&Config::default());
        for i in 0..4 {
            let mut m = msg(i, i as u8, 100 * i as u64);
            if i == 2 {
                m.node = leaf(9);
            }
            q.push(m);
        }
        assert_eq!(q.places(at(100)), 1, "the return");
        assert_eq!(q.places(at(700)), 3, "two stale and the return");
        assert_eq!(q.places(at(800)), 3, "the stale return counted once");
        let mut made = 0;
        while q.make_room(at(800)).is_some() {
            made += 1;
            q.push(msg(10 + made, 1, 800));
        }
        assert_eq!(made, 3);
    }

    #[test]
    fn full_queue_refuses() {
        let mut q = DeliveryQueue::<DELIVERY_QUEUE>::from_config(&Config::default());
        for i in 0..DELIVERY_QUEUE as u32 {
            assert_eq!(q.push(msg(i, i as u8, i as u64)), Pushed::Queued);
        }
        assert!(q.is_full());
        assert_eq!(q.push(msg(100, 200, 100)), Pushed::Full);
        assert_eq!(q.push(msg(0, 0, 100)), Pushed::Duplicate);
        assert_eq!(q.len(), DELIVERY_QUEUE);
        assert_eq!(q.iter().next().unwrap().msg_id, MsgId::test(0));
    }

    #[test]
    fn a_full_inbox_refuses_whatever_the_age_of_its_messages() {
        let mut inbox = Inbox::new();
        for i in 0..INBOX as u32 {
            assert_eq!(inbox.push(msg(i, 0, 0)), Pushed::Queued);
        }
        assert_eq!(inbox.push(msg(0, 0, 0)), Pushed::Duplicate);
        // A day on, none has made way.
        assert_eq!(inbox.push(msg(100, 0, 86_400)), Pushed::Full);
        assert!(inbox
            .iter()
            .map(|q| q.msg_id)
            .eq((0..INBOX as u32).map(MsgId::test)));
        // Only the oldest is confirmed, which frees a place.
        assert!(!inbox.confirm(MsgId::test(1)));
        assert!(inbox.confirm(MsgId::test(0)));
        assert_eq!(inbox.push(msg(100, 0, 86_400)), Pushed::Queued);
    }

    #[test]
    fn size_follows_the_heard_table_and_ttl() {
        let c = Config::default();
        assert_eq!(queue_for(HEARD, c.numbers.delivery_ttl), DELIVERY_QUEUE);
    }
}
