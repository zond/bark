//! The node's application above its core (`docs/core-interface.md`,
//! "Application"): the one place its send slot is shared, where a message
//! given back goes, and the inbox's oldest message into the mailbox,
//! confirmed once written. A board and the simulator give it their own
//! [`Parts`]: a ring on a flash and phones, or a ring in RAM and counters.

use crate::sender::{goes_again, Sender};
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{Instant, MsgId, NodeId, Position, Why};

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
    /// A person's message, if one waits, into `payload`.
    fn person(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing>;

    /// The mailbox's next reply, if one is due, into `payload`
    /// (spec "Mailbox").
    fn reply(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing>;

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
#[derive(Clone, Copy, Debug, Default)]
pub struct App {
    placing: Option<Placing>,
    /// The core has been told that the application takes no messages.
    none_told: bool,
}

impl App {
    /// Nothing placed.
    pub const fn new() -> Self {
        App {
            placing: None,
            none_told: false,
        }
    }

    /// The one place the core's application send slot is shared, asked
    /// while the core takes a message: a person's first, then the
    /// mailbox's reply (spec "Mailbox").
    pub fn take<P: Parts>(
        &mut self,
        parts: &mut P,
        payload: &mut [u8; MAX_PAYLOAD],
    ) -> Option<Outgoing> {
        parts.person(payload).or_else(|| {
            parts.reply(payload).map(|o| Outgoing {
                notify: false,
                tag: Sender::Mailbox.tag(),
                ..o
            })
        })
    }

    /// The core gave back `msg_id`, sent with `tag`, for `why`: to its
    /// sender, as the tag names it, whether it was sent since the boot or
    /// before a reboot the core kept it across. The mailbox's reply goes
    /// again unless no way was found ([`goes_again`]).
    pub fn given_back<P: Parts>(
        &mut self,
        parts: &mut P,
        msg_id: MsgId,
        retry_at: Instant,
        why: Why,
        tag: u8,
    ) {
        match Sender::of(tag) {
            Sender::Mailbox => parts.reply_given_back(msg_id, why, goes_again(why)),
            // A bench build's command, which its own application reads;
            // a message whose sender is not known is told to no one.
            Sender::Bench | Sender::Unknown => {}
            Sender::Phone(_) | Sender::Guest(_) => {
                parts.person_given_back(tag, msg_id, retry_at, why)
            }
        }
    }

    /// Place the core's inbox's oldest message in the mailbox as it
    /// arrives, once.
    pub fn place<P: Parts>(&mut self, parts: &mut P, oldest: Option<(MsgId, &[u8])>) {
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
    pub fn placed<P: Parts>(&mut self, parts: &mut P) -> Option<MsgId> {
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
    pub fn takes_none<P: Parts>(&self, parts: &mut P) -> bool {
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
    use std::vec::Vec;

    const DST: NodeId = NodeId([1, 2, 3, 4, 5, 6]);

    fn id_of(payload: &[u8]) -> MsgId {
        MsgId::of(Position::from_degrees(50.45, 30.52), DST, payload)
    }

    /// A node with a person's message and a reply waiting, a ring that
    /// writes when told to, and a log of what it was told.
    #[derive(Default)]
    struct Node {
        person: Option<u8>,
        reply: Option<u8>,
        said: Vec<(&'static str, u8)>,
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

        fn reply_given_back(&mut self, _: MsgId, _: Why, again: bool) {
            self.said.push(match again {
                true => ("reply again", 0),
                false => ("reply dropped", 0),
            });
        }

        fn person_given_back(&mut self, tag: u8, _: MsgId, _: Instant, _: Why) {
            self.said.push(("person told", tag));
        }

        fn arrive(&mut self, _: MsgId, _: &[u8]) -> Placed {
            if self.ring.busy {
                return Placed::Busy;
            }
            self.said.push(("arrived", 0));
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
            self.said.push(("not written", 0));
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
    fn a_persons_message_goes_first_then_the_reply() {
        let mut node = Node {
            person: Some(b'p'),
            reply: Some(b'r'),
            ..Node::default()
        };
        let mut app = App::new();
        let mut payload = [0; MAX_PAYLOAD];
        let o = app.take(&mut node, &mut payload).expect("person");
        assert_eq!((o.tag, payload[0]), (Sender::Phone(7).tag(), b'p'));
        let o = app.take(&mut node, &mut payload).expect("reply");
        assert_eq!((o.tag, payload[0]), (Sender::Mailbox.tag(), b'r'));
        assert_eq!(app.take(&mut node, &mut payload), None);
        assert!(node.said.is_empty());
    }

    #[test]
    fn a_give_back_reaches_its_sender() {
        let mut node = Node::default();
        let mut app = App::new();
        let id = id_of(b"x");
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
                ("reply again", 0),
                ("reply dropped", 0),
                ("person told", 3),
                ("person told", 190),
                ("person told", Sender::Guest(8).tag()),
            ]
        );
    }

    /// The application keeps nothing of a message across a reboot: a
    /// message the core kept and gives back after it goes to the sender
    /// its tag names, a phone's to that phone and the mailbox's reply to
    /// the mailbox, as one sent since the boot does (spec "Sending",
    /// Given back, Across a reboot).
    #[test]
    fn a_give_back_after_a_reboot_reaches_the_sender_its_tag_names() {
        let mut node = Node::default();
        // Sent before the reboot, as a person's and as the mailbox's.
        let mut before = App::new();
        let mut payload = [0; MAX_PAYLOAD];
        node.person = Some(b'p');
        let phone = before.take(&mut node, &mut payload).expect("person").tag;
        node.reply = Some(b'r');
        let mailbox = before.take(&mut node, &mut payload).expect("reply").tag;
        // The boot after the reboot.
        let mut app = App::new();
        let at = Instant::ZERO;
        app.given_back(&mut node, id_of(b"p"), at, Why::NoNeighbour, phone);
        app.given_back(&mut node, id_of(b"r"), at, Why::Busy, mailbox);
        assert_eq!(
            node.said,
            [("person told", Sender::Phone(7).tag()), ("reply again", 0)]
        );
    }

    #[test]
    fn a_message_is_confirmed_once_the_mailbox_has_it_written() {
        let id = id_of(b"in");
        let mut node = Node::default();
        let mut app = App::new();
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
        assert_eq!(node.said, [("arrived", 0)]);
    }

    /// At the first write that failed the mailbox stops: that message is
    /// not confirmed, nothing more is placed, and the core is told once
    /// that the application takes no messages (spec "Receiving DATA").
    #[test]
    fn at_the_first_failed_write_nothing_more_is_placed_and_the_core_is_told() {
        let id = id_of(b"in");
        let mut node = Node::default();
        let mut app = App::new();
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
        assert_eq!(node.said, [("arrived", 0), ("not written", 0)]);
    }

    /// Without its mailbox at boot, the core is told before anything
    /// arrives, and nothing is placed.
    #[test]
    fn without_the_mailbox_the_core_is_told_at_boot_and_nothing_is_placed() {
        let id = id_of(b"in");
        let mut node = Node::default();
        node.ring.absent = true;
        let mut app = App::new();
        assert!(app.takes_none(&mut node));
        app.place(&mut node, Some((id, b"in")));
        assert!(!app.placing());
        assert!(node.said.is_empty());
    }
}
