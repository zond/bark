//! The delivery queue and the inbox (spec "Delivery queue"): messages
//! that have reached their owner, kept oldest first. The delivery queue
//! holds those for a sleepy node it hears, each for the delivery TTL at
//! most ([`DeliveryQueue::expired`]), those that wait for a neighbour
//! leaving the air, and the returns and notices held for a sleepy parent,
//! which give their places up to a message for a node, and a notice to a
//! return or another notice ([`DeliveryQueue::give_place`]). The inbox holds those for the node's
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
use crate::tables::send_queue::{Form, Message};
use crate::time::{Duration, Instant};
use crate::wire::{NoticeKind, MAX_PAYLOAD};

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
    /// The node it is for: its destination, or the sleepy parent a return
    /// or a notice goes to (spec "Return to parent", "Notices").
    pub node: NodeId,
    /// Its destination node; [`NodeId::NONE`] for a notice.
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
    /// Its notify bit (spec "Notices"), as it came; or a notice, of the
    /// message whose ID `msg_id` is the notice's own, in place of a
    /// message ([`Queued::notify`], [`Queued::notice`]).
    form: Form,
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
        form: Form::Plain,
        len: 0,
        payload: [0; MAX_PAYLOAD],
    };

    /// A message for `node`, its destination, its notify bit `notify`, or
    /// `None` if `payload` exceeds [`MAX_PAYLOAD`].
    pub fn new(
        msg_id: MsgId,
        dst_pos: Position,
        node: NodeId,
        payload: &[u8],
        notify: bool,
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
            form: Form::of(notify),
            len: payload.len() as u8,
            payload: [0; MAX_PAYLOAD],
        };
        q.payload[..payload.len()].copy_from_slice(payload);
        Some(q)
    }

    /// The notice of `kind` of message `of`, held for its sleepy `parent`
    /// (spec "Notices").
    pub fn notice_of(of: MsgId, kind: NoticeKind, parent: NodeId, now: Instant) -> Queued {
        Queued {
            msg_id: of.notice(kind),
            node: parent,
            enqueued: now,
            form: Form::notice_of(kind),
            ..Queued::UNUSED
        }
    }

    /// Whether it is a message with its notify bit set (spec "Notices").
    pub fn notify(&self) -> bool {
        self.form.notify()
    }

    /// The kind of notice it is, if it is one (spec "Notices").
    pub fn notice(&self) -> Option<NoticeKind> {
        self.form.notice()
    }

    /// The message a notice tells of; a message's own ID otherwise.
    pub fn record_id(&self) -> MsgId {
        self.notice().map_or(self.msg_id, |k| self.msg_id.notice(k))
    }

    /// The payload.
    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.len as usize]
    }

    /// The message, or the notice.
    pub fn message(&self) -> Message {
        match self.notice() {
            Some(kind) => Message::notice_of(self.record_id(), kind),
            None => Message::new(self.dst_pos, self.dst_id, self.payload(), self.notify()),
        }
    }

    /// Whether it goes back to a sleepy node, its parent, a return or a
    /// notice, rather than to its destination (spec "Return to parent",
    /// "Notices").
    pub fn for_parent(&self) -> bool {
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
            .field("form", &self.form)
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

/// What a full queue's places answer to besides its entries (spec
/// "Delivery queue", "The ACK").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Claims {
    /// The message whose hand-over is under way: it gives no place.
    pub under_way: Option<MsgId>,
    /// A place promised to a packet taken whose ACK has not yet gone:
    /// nothing else takes it.
    pub promised: bool,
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
    /// An empty queue whose messages for nodes are dropped after `ttl`.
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

    /// Whether a new message would be refused, as `c` stands.
    pub fn is_full(&self, c: Claims) -> bool {
        self.len() + usize::from(c.promised) >= N
    }

    /// Queued messages, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Queued> {
        self.entries.as_slice().iter()
    }

    /// Queue a message, unless it is queued already or the queue is full
    /// as `c` stands.
    pub fn push(&mut self, q: Queued, c: Claims) -> Pushed {
        if self.is_full(c) && !self.iter().any(|e| e.msg_id == q.msg_id) {
            return Pushed::Full;
        }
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

    /// Whether a message for a node finds a place, as `c` stands: a free
    /// one, or one a return or a notice held for a sleepy parent would give
    /// up.
    pub fn has_room(&self, c: Claims) -> bool {
        self.places(c) > 0
    }

    /// How many messages for a node, one after another, find a place: the
    /// free ones, and those [`Self::give_place`] would give up in turn.
    pub fn places(&self, c: Claims) -> usize {
        let free = N.saturating_sub(self.len() + usize::from(c.promised));
        free + self.iter().filter(|q| Self::gives(q, false, c)).count()
    }

    /// When a message for a node finds a place ([`Self::has_room`]): at
    /// once if it does now, else once the first message for a node but
    /// the one under way has waited the TTL; `None` if none will.
    pub fn room_at(&self, c: Claims) -> Option<Instant> {
        match self.has_room(c) {
            true => Some(Instant::ZERO),
            false => self.expires_at(c.under_way),
        }
    }

    /// Whether `q` gives its place up in a full queue: one held for a
    /// sleepy parent, a return or a notice, or a notice alone where
    /// `notices`; never the one whose hand-over is under way (spec
    /// "Delivery queue").
    fn gives(q: &Queued, notices: bool, c: Claims) -> bool {
        q.for_parent() && (!notices || q.notice().is_some()) && Some(q.msg_id) != c.under_way
    }

    /// Whether the queue is full and a notice held for a sleepy parent
    /// would give its place up to a return or a notice, as `c` stands
    /// (spec "Notices", Giving its place).
    pub fn notice_gives_place(&self, c: Claims) -> bool {
        self.is_full(c) && self.iter().any(|q| Self::gives(q, true, c))
    }

    /// Make a place in a queue full as `c` stands: for a message for a
    /// node the oldest return or notice held for a sleepy parent gives it
    /// up, for a return or a notice, `notices`, the oldest notice held
    /// there. The one given up is returned (spec "Delivery queue").
    pub fn give_place(&mut self, notices: bool, c: Claims) -> Option<Queued> {
        if !self.is_full(c) {
            return None;
        }
        let i = self.iter().position(|q| Self::gives(q, notices, c))?;
        Some(self.entries.remove(i))
    }

    /// Whether `q` is dropped by its age: a message for a node, delivered
    /// from here. A return or a notice held for a sleepy parent is dropped
    /// by no age, and a message that waits for a neighbour leaving the air
    /// waits for its heartbeat (spec "Delivery queue").
    fn ages(q: &Queued) -> bool {
        !q.for_parent() && !q.waits()
    }

    /// When the first message for a node but `except`, whose hand-over is
    /// under way, has waited the TTL.
    pub fn expires_at(&self, except: Option<MsgId>) -> Option<Instant> {
        self.iter()
            .filter(|q| Self::ages(q) && Some(q.msg_id) != except)
            .map(|q| q.enqueued + self.ttl)
            .min()
    }

    /// A message for a node but `except` that has waited the TTL at `now`,
    /// the first such.
    pub fn expired(&self, now: Instant, except: Option<MsgId>) -> Option<&Queued> {
        self.iter().find(|q| {
            Self::ages(q) && Some(q.msg_id) != except && now.since(q.enqueued) >= self.ttl
        })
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

    /// Nothing under way, no place promised.
    const NONE: Claims = Claims {
        under_way: None,
        promised: false,
    };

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
        assert_eq!(q.push(msg(1, 1, 0), NONE), Pushed::Queued);
        assert_eq!(q.push(msg(2, 2, 1), NONE), Pushed::Queued);
        assert_eq!(q.push(msg(3, 1, 2), NONE), Pushed::Queued);
        assert_eq!(q.push(msg(3, 1, 3), NONE), Pushed::Duplicate);
        assert_eq!(q.remove(MsgId::test(2)).unwrap().node, leaf(2));
        assert_eq!(q.remove(MsgId::test(2)), None);
        assert_eq!(q.remove(MsgId::test(1)).unwrap().node, leaf(1));
        assert_eq!(q.remove(MsgId::test(3)).unwrap().node, leaf(1));
        assert!(q.is_empty());
    }

    fn held_for(i: u32, parent: u8, t: u64) -> Queued {
        Queued::notice_of(MsgId::test(i), NoticeKind::Arrived, leaf(parent), at(t))
    }

    /// spec "Delivery queue": a message for a node is dropped once it has
    /// waited the TTL; a return or a notice held for a sleepy parent, and
    /// a message waiting for a neighbour leaving the air, by no age. The
    /// one under way waits for its hand-over's end.
    #[test]
    fn a_message_for_a_node_is_dropped_at_the_ttl() {
        let mut q = DeliveryQueue::<8>::from_config(&Config::default());
        q.push(held_for(1, 1, 0), NONE);
        let mut waits = msg(2, 2, 0);
        waits.holds = Holds::For(leaf(2));
        q.push(waits, NONE);
        let mut ret = msg(3, 3, 0);
        ret.node = leaf(9);
        q.push(ret, NONE);
        assert_eq!(q.expires_at(None), None, "none ages");
        q.push(msg(4, 4, 100), NONE);
        q.push(msg(5, 5, 200), NONE);
        assert_eq!(q.expires_at(None), Some(at(700)));
        assert_eq!(q.expires_at(Some(MsgId::test(4))), Some(at(800)));
        assert_eq!(q.expired(at(699), None), None);
        assert_eq!(
            q.expired(at(700), None).map(|e| e.msg_id),
            Some(MsgId::test(4))
        );
        assert_eq!(q.expired(at(700), Some(MsgId::test(4))), None);
        assert_eq!(
            q.expired(at(10_000), None).map(|e| e.msg_id),
            Some(MsgId::test(4))
        );
    }

    /// spec "Delivery queue": a message arriving at a full queue takes
    /// the place of the oldest return or notice held for a sleepy parent;
    /// with neither, no place, whatever the age of what is queued.
    #[test]
    fn a_full_queue_gives_up_what_is_held_for_a_parent() {
        let mut q = DeliveryQueue::<4>::from_config(&Config::default());
        q.push(msg(0, 0, 0), NONE);
        q.push(held_for(1, 1, 100), NONE);
        let mut ret = msg(2, 2, 200);
        ret.node = leaf(9);
        q.push(ret, NONE);
        assert_eq!(q.give_place(false, NONE), None, "not full");
        assert_eq!(q.places(NONE), 3);
        q.push(msg(3, 3, 300), NONE);
        assert!(q.is_full(NONE) && q.has_room(NONE));
        assert_eq!(q.places(NONE), 2, "the notice and the return");
        assert_eq!(q.room_at(NONE), Some(Instant::ZERO));
        assert_eq!(
            q.give_place(false, NONE).map(|e| e.msg_id),
            Some(MsgId::test(1).notice(NoticeKind::Arrived))
        );
        q.push(msg(4, 4, 400), NONE);
        assert_eq!(
            q.give_place(false, NONE).map(|e| e.msg_id),
            Some(MsgId::test(2))
        );
        q.push(msg(5, 5, 500), NONE);
        assert!(!q.has_room(NONE) && q.give_place(false, NONE).is_none());
        assert_eq!(q.room_at(NONE), Some(at(600)), "the oldest's age");
        let under_way = Claims {
            under_way: Some(MsgId::test(0)),
            ..NONE
        };
        assert_eq!(q.room_at(under_way), Some(at(900)));
    }

    /// spec "Notices": a notice held for a sleepy parent is its kind and
    /// the message it tells of, and gives back the notice to send.
    #[test]
    fn a_held_notice_is_its_kind_and_its_message() {
        for kind in [NoticeKind::Arrived, NoticeKind::NotThere] {
            let q = Queued::notice_of(MsgId::test(7), kind, leaf(3), at(5));
            assert!(q.for_parent() && !q.notify() && q.payload().is_empty());
            assert_eq!(q.record_id(), MsgId::test(7));
            assert_eq!(q.msg_id, MsgId::test(7).notice(kind));
            let m = q.message();
            assert_eq!(
                (m.notice(), m.id(), m.record_id()),
                (Some(kind), q.msg_id, MsgId::test(7))
            );
        }
    }

    /// spec "Notices": the notify bit goes with the message out of the
    /// queue.
    #[test]
    fn a_queued_message_keeps_its_notify_bit() {
        let mut q = msg(7, 1, 0);
        let without = q.message();
        q.form = Form::of(true);
        assert!(q.message().notify() && !without.notify());
        assert_eq!(
            q.message().id(),
            without.id(),
            "the ID does not hash the notify bit"
        );
    }

    #[test]
    fn full_queue_refuses() {
        let mut q = DeliveryQueue::<DELIVERY_QUEUE>::from_config(&Config::default());
        for i in 0..DELIVERY_QUEUE as u32 {
            assert_eq!(q.push(msg(i, i as u8, i as u64), NONE), Pushed::Queued);
        }
        assert!(q.is_full(NONE));
        assert_eq!(q.push(msg(100, 200, 100), NONE), Pushed::Full);
        assert_eq!(q.push(msg(0, 0, 100), NONE), Pushed::Duplicate);
        assert_eq!(q.len(), DELIVERY_QUEUE);
        // A place promised to a packet whose ACK has not gone is taken.
        let promised = Claims {
            promised: true,
            ..NONE
        };
        q.remove(MsgId::test(0));
        assert!(!q.is_full(NONE) && q.is_full(promised));
        assert_eq!(q.push(msg(100, 200, 100), promised), Pushed::Full);
        assert_eq!(q.push(msg(1, 1, 100), promised), Pushed::Duplicate);
        assert_eq!(q.iter().next().unwrap().msg_id, MsgId::test(1));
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
