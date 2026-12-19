//! The node's application above its core (`docs/core-interface.md`,
//! "Application"): the one place its send slot is shared, where a message
//! given back goes, and the inbox's oldest message into the mailbox,
//! confirmed once written. A board and the simulator give it their own
//! [`Parts`]: a ring on a flash and phones, or a ring in RAM and counters.

use crate::carry::{decode, SLOT_LEN};
use crate::sender::{goes_again, Sender};
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{HeldAt, Instant, MsgId, NodeId, Position, Why};

/// A message the application wants to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outgoing {
    /// The destination's position (spec "Addresses").
    pub dst_pos: Position,
    /// The destination node.
    pub dst_id: NodeId,
    /// Payload bytes copied into the buffer given with the ask.
    pub len: usize,
    /// Its notify bit (spec "Notices"), never set in the mailbox's
    /// replies.
    pub notify: bool,
    /// Which of the application's senders it is from
    /// ([`Sender`]), which the core hands back with a give-back.
    pub tag: u8,
}

/// What the mailbox did with a payload placed in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    /// Its queue of writes is full: placed again later.
    Busy,
    /// Kept as this item, to be written.
    Kept(u32),
    /// Taken, with nothing to write.
    Taken,
}

/// What a node's application is made of.
pub trait Parts {
    /// Where the node keeps a message across a reboot.
    type Slot: Copy;

    /// Read the kept `slot` into `out`: whether it could be read.
    fn kept(&mut self, slot: Self::Slot, out: &mut [u8; SLOT_LEN]) -> bool;

    /// A person's message, if one waits, into `payload`.
    fn person(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing>;

    /// The mailbox's next reply, if one is due, into `payload`
    /// (spec "Mailbox").
    fn reply(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing>;

    /// The kept message is offered again.
    fn kept_offered(&mut self, msg_id: MsgId);

    /// The kept message was given back for `why`, and is offered again if
    /// `again`; if not, [`App::given_back`] tells its sender, as for any
    /// other message, and this need not.
    fn kept_given_back(&mut self, msg_id: MsgId, why: Why, again: bool);

    /// The mailbox's reply was given back for `why`, to go again if
    /// `again`.
    fn reply_given_back(&mut self, msg_id: MsgId, why: Why, again: bool);

    /// The message of the person `tag` names was given back for `why`,
    /// its wait, if busy, over at `retry_at`.
    fn person_given_back(&mut self, tag: u8, msg_id: MsgId, retry_at: Instant, why: Why);

    /// A payload the core delivered, into the mailbox.
    fn arrive(&mut self, msg_id: MsgId, payload: &[u8]) -> Placed;

    /// Whether every write the mailbox was asked for is done.
    fn idle(&mut self) -> bool;

    /// Whether the mailbox holds `item`, written or queued to be.
    fn holds(&mut self, item: u32) -> bool;

    /// Whether the mailbox takes messages this boot: it opened, and has
    /// not stopped.
    fn takes(&mut self) -> bool;

    /// The mailbox did not write `msg_id`: it stops, taking no more this
    /// boot; the core keeps the message.
    fn not_written(&mut self, msg_id: MsgId);
}

/// The core's inbox's oldest message while the node places it: confirmed
/// to the core only once the mailbox holds it written, so that one taken
/// is not lost to a reboot meanwhile, and never if its write failed.
#[derive(Clone, Copy, Debug)]
struct Placing {
    id: MsgId,
    item: Option<u32>,
}

/// The application's state above the core.
#[derive(Clone, Copy, Debug)]
pub struct App<S> {
    /// The slot of the application's own message kept across a reboot,
    /// until the core has taken it.
    own: Option<S>,
    /// It has been offered and not given back: the next ask shows it was
    /// taken.
    offered: bool,
    /// The phones' tags were kept with it, so its page's tag still names
    /// its sender; else it goes as [`Sender::Unknown`]'s.
    sender_kept: bool,
    placing: Option<Placing>,
    /// The core has been told that the application takes no messages.
    none_told: bool,
}

impl<S: Copy> Default for App<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Copy> App<S> {
    /// Nothing kept, nothing placed.
    pub const fn new() -> Self {
        App {
            own: None,
            offered: false,
            sender_kept: false,
            placing: None,
            none_told: false,
        }
    }

    /// At boot: the application's own message is kept in `slot`, to offer
    /// before what is new; `sender_kept` if the phones' tags came back with
    /// the tables, so that its page's tag names the phone that sent it.
    pub fn keep(&mut self, slot: S, sender_kept: bool) {
        self.own = Some(slot);
        self.offered = false;
        self.sender_kept = sender_kept;
    }

    /// The slot of the application's own kept message, while the core
    /// may not have taken it.
    pub fn own(&self) -> Option<S> {
        self.own
    }

    /// At a reboot: the application's own kept message, if the core has
    /// not taken it, to keep again; nothing is left kept or placed.
    pub fn reboot(&mut self) -> Option<S> {
        let own = self.own.filter(|_| !self.offered);
        *self = App::new();
        own
    }

    /// Whether the kept message waits to be offered.
    pub fn kept_waits(&self) -> bool {
        self.own.is_some() && !self.offered
    }

    fn kept_id<P: Parts<Slot = S>>(&self, parts: &mut P) -> Option<MsgId> {
        let mut s = [0; SLOT_LEN];
        let slot = self.own?;
        parts
            .kept(slot, &mut s)
            .then(|| decode(&s).map(|m| m.msg_id()))
            .flatten()
    }

    /// The one place the core's application send slot is shared, asked
    /// while the core takes a message: the application's own message kept
    /// across a reboot first, as the network took it before; then a
    /// person's; then the mailbox's reply (spec "Mailbox").
    pub fn take<P: Parts<Slot = S>>(
        &mut self,
        parts: &mut P,
        payload: &mut [u8; MAX_PAYLOAD],
    ) -> Option<Outgoing> {
        if core::mem::take(&mut self.offered) {
            // Not given back: taken.
            self.own = None;
        }
        if let Some(slot) = self.own {
            let mut s = [0; SLOT_LEN];
            let kept = parts.kept(slot, &mut s).then(|| decode(&s)).flatten();
            match kept {
                Some(m) => {
                    payload[..m.payload.len()].copy_from_slice(m.payload);
                    parts.kept_offered(m.msg_id());
                    self.offered = true;
                    let tag = match (self.sender_kept, m.at) {
                        (true, HeldAt::Own { tag }) => tag,
                        _ => Sender::Unknown.tag(),
                    };
                    return Some(Outgoing {
                        dst_pos: m.dst_pos,
                        dst_id: m.dst_id,
                        len: m.payload.len(),
                        notify: m.notify,
                        tag,
                    });
                }
                None => self.own = None,
            }
        }
        parts.person(payload).or_else(|| {
            parts.reply(payload).map(|o| Outgoing {
                notify: false,
                tag: Sender::Mailbox.tag(),
                ..o
            })
        })
    }

    /// The core gave back `msg_id`, sent with `tag`, for `why`: to its
    /// sender. One of the node's own, the mailbox's reply or the message
    /// kept across a reboot, goes again unless no way was found
    /// ([`goes_again`]); the kept message's sender is told of no way.
    pub fn given_back<P: Parts<Slot = S>>(
        &mut self,
        parts: &mut P,
        msg_id: MsgId,
        retry_at: Instant,
        why: Why,
        tag: u8,
    ) {
        let again = goes_again(why);
        if self.offered && self.kept_id(parts) == Some(msg_id) {
            self.offered = false;
            parts.kept_given_back(msg_id, why, again);
            if again {
                return;
            }
            self.own = None;
        }
        match Sender::of(tag) {
            Sender::Mailbox => parts.reply_given_back(msg_id, why, again),
            // A bench build's command, which its own application reads.
            Sender::Bench | Sender::Unknown => {}
            Sender::Phone(_) | Sender::Guest(_) => {
                parts.person_given_back(tag, msg_id, retry_at, why)
            }
        }
    }

    /// Place the core's inbox's oldest message in the mailbox as it
    /// arrives, once.
    pub fn place<P: Parts<Slot = S>>(&mut self, parts: &mut P, oldest: Option<(MsgId, &[u8])>) {
        if self.placing.is_some() || !parts.takes() {
            return;
        }
        let Some((id, payload)) = oldest else {
            return;
        };
        let item = match parts.arrive(id, payload) {
            // The mailbox takes it once its queue has room again.
            Placed::Busy => return,
            Placed::Kept(n) => Some(n),
            Placed::Taken => None,
        };
        self.placing = Some(Placing { id, item });
    }

    /// The message placed, once the mailbox has it written. At the first
    /// whose write failed the mailbox stops: the core keeps that message
    /// and what else its inbox holds, and is told that the application
    /// takes no messages ([`App::takes_none`]; `docs/core-interface.md`,
    /// the inbox).
    pub fn placed<P: Parts<Slot = S>>(&mut self, parts: &mut P) -> Option<MsgId> {
        let p = self.placing?;
        if !parts.idle() {
            return None;
        }
        if p.item.is_some_and(|n| !parts.holds(n)) {
            parts.not_written(p.id);
            self.placing = None;
            return None;
        }
        Some(p.id)
    }

    /// Whether the core is still to be told that the application takes no
    /// messages: the mailbox takes none this boot, absent or stopped
    /// (`AppCommand::TakesMessages`).
    pub fn takes_none<P: Parts<Slot = S>>(&self, parts: &mut P) -> bool {
        !self.none_told && !parts.takes()
    }

    /// The core is told that the application takes no messages.
    pub fn none_told(&mut self) {
        self.none_told = true;
    }

    /// Whether a message is placed and not yet confirmed to the core: its
    /// write under way, or done and not yet told.
    pub fn placing(&self) -> bool {
        self.placing.is_some()
    }

    /// The mailbox's number of the message [`App::placed`] gives, if it
    /// kept it as an item.
    pub fn placed_item(&self) -> Option<u32> {
        self.placing?.item
    }

    /// The message [`App::placed`] gave is confirmed to the core.
    pub fn confirmed(&mut self) {
        self.placing = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::{encode, tidy, Tidy};
    use bark_proto::{Held, HeldAt};
    use std::vec::Vec;

    const DST: NodeId = NodeId([1, 2, 3, 4, 5, 6]);
    /// The tag of the phone the kept message came from.
    const PHONE: u8 = 40;

    fn slot(payload: &[u8]) -> [u8; SLOT_LEN] {
        encode(&Held {
            notify: false,
            notice: None,
            wrong: 0,
            dst_pos: Position::from_degrees(50.45, 30.52),
            dst_id: DST,
            payload,
            hops: 0,
            at: HeldAt::Own { tag: PHONE },
        })
        .expect("fits")
    }

    /// Another node's message the core holds to pass on.
    fn passing_on(payload: &[u8]) -> Held<'_> {
        Held {
            at: HeldAt::Forward {
                parent: None,
                place: 0,
            },
            payload,
            ..decode(&slot(b"")).expect("whole")
        }
    }

    fn id_of(s: &[u8; SLOT_LEN]) -> MsgId {
        decode(s).expect("whole").msg_id()
    }

    /// A node with a person's message and a reply waiting, a ring that
    /// writes when told to, and a log of what it was told.
    #[derive(Default)]
    struct Node {
        person: Option<u8>,
        reply: Option<u8>,
        said: Vec<&'static str>,
        ring: Ring,
    }

    #[derive(Default)]
    struct Ring {
        busy: bool,
        writing: bool,
        lost: bool,
        /// Not there this boot.
        absent: bool,
        stopped: bool,
    }

    impl Parts for Node {
        type Slot = [u8; SLOT_LEN];

        fn kept(&mut self, slot: Self::Slot, out: &mut [u8; SLOT_LEN]) -> bool {
            *out = slot;
            true
        }

        fn person(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
            let b = self.person.take()?;
            payload[0] = b;
            Some(out(Sender::Phone(7)))
        }

        fn reply(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
            let b = self.reply.take()?;
            payload[0] = b;
            // Whatever tag the mailbox gives, the reply goes as its own.
            Some(out(Sender::Bench))
        }

        fn kept_offered(&mut self, _: MsgId) {
            self.said.push("kept offered");
        }

        fn kept_given_back(&mut self, _: MsgId, _: Why, again: bool) {
            self.said.push(match again {
                true => "kept again",
                false => "kept let go",
            });
        }

        fn reply_given_back(&mut self, _: MsgId, _: Why, again: bool) {
            self.said.push(if again {
                "reply again"
            } else {
                "reply dropped"
            });
        }

        fn person_given_back(&mut self, tag: u8, _: MsgId, _: Instant, _: Why) {
            self.said.push(match tag {
                PHONE => "kept's phone told",
                _ => "person told",
            });
        }

        fn arrive(&mut self, _: MsgId, _: &[u8]) -> Placed {
            if self.ring.busy {
                return Placed::Busy;
            }
            self.said.push("arrived");
            Placed::Kept(7)
        }

        fn idle(&mut self) -> bool {
            !self.ring.writing
        }

        fn holds(&mut self, item: u32) -> bool {
            item == 7 && !self.ring.lost
        }

        fn takes(&mut self) -> bool {
            !self.ring.absent && !self.ring.stopped
        }

        fn not_written(&mut self, _: MsgId) {
            self.ring.stopped = true;
            self.said.push("not written");
        }
    }

    fn out(sender: Sender) -> Outgoing {
        Outgoing {
            notify: false,
            dst_pos: Position::from_degrees(1.0, 2.0),
            dst_id: DST,
            len: 1,
            tag: sender.tag(),
        }
    }

    #[test]
    fn the_kept_message_goes_first_then_a_persons_then_the_reply() {
        let mut node = Node {
            person: Some(b'p'),
            reply: Some(b'r'),
            ..Node::default()
        };
        let mut app = App::new();
        app.keep(slot(b"kept"), true);
        assert!(app.kept_waits());
        let mut payload = [0; MAX_PAYLOAD];
        let o = app.take(&mut node, &mut payload).expect("kept");
        assert_eq!((o.tag, &payload[..o.len]), (PHONE, &b"kept"[..]));
        assert!(!app.kept_waits());
        // Not given back, it was taken: the person's is next.
        let o = app.take(&mut node, &mut payload).expect("person");
        assert_eq!((o.tag, payload[0]), (Sender::Phone(7).tag(), b'p'));
        assert_eq!(app.own(), None);
        let o = app.take(&mut node, &mut payload).expect("reply");
        assert_eq!((o.tag, payload[0]), (Sender::Mailbox.tag(), b'r'));
        assert_eq!(app.take(&mut node, &mut payload), None);
        assert_eq!(node.said, ["kept offered"]);
    }

    /// The kept message is offered again with its notify bit as it was
    /// (spec "Notices": the bit is kept across an install's reboot).
    #[test]
    fn a_kept_message_offered_again_keeps_its_notify_bit() {
        let plain = slot(b"kept");
        for notify in [false, true] {
            let kept = Held {
                notify,
                ..decode(&plain).expect("whole")
            };
            let mut app = App::new();
            app.keep(encode(&kept).expect("fits"), true);
            let mut payload = [0; MAX_PAYLOAD];
            let o = app.take(&mut Node::default(), &mut payload);
            assert_eq!(o.map(|o| (o.notify, o.tag)), Some((notify, PHONE)));
        }
    }

    /// The kept message, given back busy or for no neighbour, goes again
    /// by the node's hand; for no way its phone is told (spec "Sending",
    /// Given back). Another message of the same phone's is the phone's.
    #[test]
    fn a_kept_message_given_back_goes_again_but_for_no_way_which_its_phone_is_told() {
        let s = slot(b"kept");
        let at = Instant::ZERO;
        let mut node = Node::default();
        let mut app = App::new();
        app.keep(s, true);
        let mut payload = [0; MAX_PAYLOAD];
        // Given back before it was offered: not the one offered.
        app.given_back(&mut node, id_of(&s), at, Why::Busy, PHONE);
        assert!(app.take(&mut node, &mut payload).is_some());
        app.given_back(&mut node, id_of(&slot(b"other")), at, Why::Busy, PHONE);
        app.given_back(&mut node, id_of(&s), at, Why::Busy, PHONE);
        assert!(app.kept_waits());
        assert!(app.take(&mut node, &mut payload).is_some());
        app.given_back(&mut node, id_of(&s), at, Why::NoWay, PHONE);
        assert_eq!(app.own(), None);
        assert_eq!(app.take(&mut node, &mut payload), None);
        assert_eq!(
            node.said,
            [
                "kept's phone told",
                "kept offered",
                "kept's phone told",
                "kept again",
                "kept offered",
                "kept let go",
                "kept's phone told"
            ]
        );
    }

    /// Kept while the phones' tags were not, the message goes as an
    /// unknown sender's, and no phone is told of it (spec "Sending", Given
    /// back).
    #[test]
    fn a_kept_message_whose_phones_were_not_kept_is_told_to_no_one() {
        let s = slot(b"kept");
        let mut node = Node::default();
        let mut app = App::new();
        app.keep(s, false);
        let mut payload = [0; MAX_PAYLOAD];
        let o = app.take(&mut node, &mut payload).expect("kept");
        assert_eq!(o.tag, Sender::Unknown.tag());
        app.given_back(&mut node, id_of(&s), Instant::ZERO, Why::NoWay, o.tag);
        assert_eq!(node.said, ["kept offered", "kept let go"]);
    }

    #[test]
    fn a_give_back_reaches_its_sender() {
        let mut node = Node::default();
        let mut app = App::<[u8; SLOT_LEN]>::new();
        let id = id_of(&slot(b"x"));
        let at = Instant::ZERO;
        app.given_back(&mut node, id, at, Why::Busy, Sender::Mailbox.tag());
        app.given_back(&mut node, id, at, Why::NoWay, Sender::Mailbox.tag());
        app.given_back(&mut node, id, at, Why::NoWay, Sender::Phone(3).tag());
        app.given_back(&mut node, id, at, Why::Busy, Sender::Phone(190).tag());
        app.given_back(&mut node, id, at, Why::NoWay, Sender::Guest(8).tag());
        app.given_back(&mut node, id, at, Why::Busy, Sender::Bench.tag());
        app.given_back(&mut node, id, at, Why::NoWay, Sender::Unknown.tag());
        assert_eq!(
            node.said,
            [
                "reply again",
                "reply dropped",
                "person told",
                "person told",
                "person told"
            ]
        );
    }

    #[test]
    fn a_kept_message_not_taken_is_kept_again_at_a_reboot() {
        let s = slot(b"kept");
        let mut node = Node::default();
        let mut app = App::new();
        app.keep(s, true);
        assert_eq!(app.reboot(), Some(s));
        assert_eq!(app.own(), None);
        // Offered and not given back, the core has it.
        app.keep(s, true);
        let mut payload = [0; MAX_PAYLOAD];
        assert!(app.take(&mut node, &mut payload).is_some());
        assert_eq!(app.reboot(), None);
    }

    /// A node's carry region as a board keeps it (`bark-fw/src/carry.rs`):
    /// the slots from its start.
    #[derive(Default)]
    struct Region(Vec<[u8; SLOT_LEN]>);

    impl Region {
        fn hold<'a>(
            &mut self,
            own: Option<[u8; SLOT_LEN]>,
            held: impl Iterator<Item = Held<'a>> + 'a,
        ) {
            match tidy(self.0.len(), own, held) {
                Tidy::Leave => {}
                Tidy::Erase => self.0.clear(),
                Tidy::Write(slots) => self.0 = slots.collect(),
            }
        }

        /// A boot, after a reboot or any reset: the own message to `app`,
        /// what else the region holds to the core, returned; then the
        /// region holds the own message alone.
        fn boot(&mut self, app: &mut App<[u8; SLOT_LEN]>) -> Vec<[u8; SLOT_LEN]> {
            *app = App::new();
            let (own, core): (Vec<_>, Vec<_>) = self
                .0
                .iter()
                .partition(|s| matches!(decode(s).expect("whole").at, HeldAt::Own { .. }));
            let own = own.last().copied();
            if let Some(s) = own {
                app.keep(s, true);
            }
            self.hold(own, core::iter::empty());
            core
        }

        /// The loop's tidying: erased once the core has taken the own
        /// message.
        fn tidy(&mut self, app: &App<[u8; SLOT_LEN]>) {
            if app.own().is_none() {
                self.hold(None, core::iter::empty());
            }
        }
    }

    /// A relay carries its phone's text across an install; the boot after
    /// it offers the text, and a second reboot begins before the core asks
    /// again, by which time the text is acknowledged and the core holds
    /// nothing. The second reboot keeps nothing and leaves nothing kept,
    /// so the boot after it puts nothing back twice.
    #[test]
    fn a_reboot_that_keeps_nothing_leaves_nothing_from_the_one_before() {
        let text = slot(b"the phone's text");
        let on = passing_on(b"another's");
        let mut region = Region::default();
        let mut app = App::new();
        let mut node = Node::default();
        let mut payload = [0; MAX_PAYLOAD];
        // The first install: the core holds the text and a message to pass on.
        let first = decode(&text).expect("whole");
        region.hold(app.reboot(), [first, on].into_iter());
        assert_eq!(region.0.len(), 2);
        assert_eq!(region.boot(&mut app).len(), 1, "the message to pass on");
        assert_eq!(region.0, [text], "the text alone, until the core takes it");
        // A reset now, unannounced, puts back the text alone.
        let mut again = Region(region.0.clone());
        assert!(again.boot(&mut App::new()).is_empty());
        assert_eq!(again.0, [text]);
        // Offered; the core asks no more, closing for the second reboot.
        assert!(app.take(&mut node, &mut payload).is_some());
        region.tidy(&app);
        assert_eq!(region.0, [text]);
        // Acknowledged, the core holds nothing at the second reboot.
        region.hold(app.reboot(), core::iter::empty());
        assert!(region.0.is_empty());
        assert!(region.boot(&mut app).is_empty());
        assert_eq!(app.own(), None);
    }

    /// The text not yet offered at the second reboot is kept again, in the
    /// slot it holds, with what the core holds after it; and once the core
    /// has taken it the region is erased.
    #[test]
    fn an_own_message_not_taken_is_kept_and_erased_once_taken() {
        let text = slot(b"the phone's text");
        let on = passing_on(b"another's");
        let mut region = Region(Vec::from([text]));
        let mut app = App::new();
        let mut node = Node::default();
        let mut payload = [0; MAX_PAYLOAD];
        assert!(region.boot(&mut app).is_empty());
        region.hold(app.reboot(), core::iter::empty());
        assert_eq!(region.0, [text], "left as it is");
        region.boot(&mut app);
        region.hold(app.reboot(), [on].into_iter());
        assert_eq!(region.0.len(), 2);
        assert_eq!(region.0[0], text);
        assert_eq!(region.boot(&mut app).len(), 1);
        assert!(app.take(&mut node, &mut payload).is_some());
        // The next ask shows it taken.
        app.take(&mut node, &mut payload);
        region.tidy(&app);
        assert!(region.0.is_empty());
    }

    #[test]
    fn a_message_is_confirmed_once_the_mailbox_has_it_written() {
        let id = id_of(&slot(b"in"));
        let mut node = Node::default();
        let mut app = App::<[u8; SLOT_LEN]>::new();
        // A full queue takes it later.
        node.ring.busy = true;
        app.place(&mut node, Some((id, b"in")));
        assert_eq!(app.placed(&mut node), None);
        node.ring.busy = false;
        node.ring.writing = true;
        app.place(&mut node, Some((id, b"in")));
        // Placed once, and not confirmed while the ring writes.
        app.place(&mut node, Some((id, b"in")));
        assert_eq!(app.placed(&mut node), None);
        node.ring.writing = false;
        assert_eq!(app.placed(&mut node), Some(id));
        assert_eq!(app.placed_item(), Some(7));
        app.confirmed();
        assert_eq!(app.placed_item(), None);
        assert_eq!(app.placed(&mut node), None);
        assert_eq!(node.said, ["arrived"]);
    }

    /// At the first write that failed the mailbox stops: that message is
    /// not confirmed, nothing more is placed, and the core is told once
    /// that the application takes no messages (spec "Receiving DATA").
    #[test]
    fn at_the_first_failed_write_nothing_more_is_placed_and_the_core_is_told() {
        let id = id_of(&slot(b"in"));
        let mut node = Node::default();
        let mut app = App::<[u8; SLOT_LEN]>::new();
        assert!(!app.takes_none(&mut node));
        node.ring.lost = true;
        app.place(&mut node, Some((id, b"in")));
        assert_eq!(app.placed(&mut node), None);
        assert!(app.takes_none(&mut node));
        app.none_told();
        assert!(!app.takes_none(&mut node), "told once");
        node.ring.lost = false;
        app.place(&mut node, Some((id, b"in")));
        assert!(!app.placing());
        assert_eq!(app.placed(&mut node), None);
        assert_eq!(node.said, ["arrived", "not written"]);
    }

    /// Without its mailbox at boot, the core is told before anything
    /// arrives, and nothing is placed.
    #[test]
    fn without_the_mailbox_the_core_is_told_at_boot_and_nothing_is_placed() {
        let id = id_of(&slot(b"in"));
        let mut node = Node::default();
        node.ring.absent = true;
        let mut app = App::<[u8; SLOT_LEN]>::new();
        assert!(app.takes_none(&mut node));
        app.place(&mut node, Some((id, b"in")));
        assert!(!app.placing());
        assert!(node.said.is_empty());
    }
}
