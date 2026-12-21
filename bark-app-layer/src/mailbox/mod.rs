//! The node's mailbox (spec "Mailbox"), an application beside the phone
//! link: it reads what the core delivers to the node's application, offers
//! replies as `AppCommand::Send` while `accepts_send` holds and takes back
//! a reply on `AppEvent::GivenBack`. It changes nothing in the core, and
//! the simulator runs it on a [`Ring`] in RAM.
//!
//! What a person's record keeps (the key, the last fetch, the last item
//! confirmed) lives with the record (`bark-link` `phones`), not here: the
//! mailbox says when they change. A fetch's command changes the records,
//! and runs on them beside the mailbox (`command::obey`).
//!
//! Here: what arrives, and a person as their record says them. Beneath,
//! the ring's store (`store.rs`); on it, the rounds of the fetches
//! (`rounds.rs`) and what a linked phone reads (`reading.rs`).

mod reading;
mod rounds;
mod store;

use core::cell::Cell;

use bark_link::phones::{HomeKey, Record, RECORDS};
use bark_proto::{NodeId, WireId};

use reading::Unread;
pub use reading::{Confirming, Found, Search, Step};
use rounds::{InFlight, Round};
pub use rounds::{Outgoing, PLACES_RAM};
pub(crate) use store::MARK_AT;
use store::{slot_check, whole, Index, CHECK_AT, ID_AT, PAYLOAD_AT};
pub use store::{
    RamRing, Ring, ARRIVAL_OPS, MAX_NUMBER, MAX_SLOTS, NUMBER_LEN, SLOTS_PER_PAGE, SLOT_LEN,
};

use crate::command::Command;
use crate::seal::{self, Form};
use crate::{be, MAX_PAYLOAD};

/// People a node keeps: a bit for each in a slot's mark, a byte, a
/// record each.
pub const PEOPLE: usize = 8;
const _: () = assert!(PEOPLE == RECORDS);

/// What a payload delivered to the node was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// Kept as this item.
    Kept(u32),
    /// A fetch that opened under the key of the person at `person`,
    /// taken: what came of the round it names is cleared, its answer
    /// follows, and the person's last fetch is its `sent`. A command it
    /// holds is to run on the records, and its
    /// outcome to be handed back ([`Mailbox::answer`]) before the summary
    /// goes. Under a removed home's key the answer is a summary that says
    /// so, and no command runs.
    Fetch {
        /// The person's place.
        person: usize,
        /// The fetch's command, to run; none under a removed home's key.
        command: Option<Command>,
        /// It opened under a removed home's key.
        removed: bool,
    },
    /// A fetch that opens under no key, or is not later than the last
    /// its person took, or an item the ring has no number for: dropped.
    Refused,
    /// Not now: the ring's queue has no room for it, or a page is being
    /// read again from the flash. It is to arrive again.
    Busy,
}

/// A person paired with the node, or whose home it is, as the mailbox
/// needs them: what their record holds of their mail (`bark-link`
/// `phones::Record`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Person {
    /// Their record's number: a new number is a new person.
    pub number: u16,
    /// Their recipient tag at the node, once their phone wrote it: their
    /// items are those with it.
    pub tag: Option<u8>,
    /// Their mailbox key, while the node is their home or once was.
    pub key: HomeKey,
    /// The newest item when their record was made: their bit in the
    /// marks of items up to it was another's, and counts for nothing.
    pub from: u32,
    /// The last of their items their phone confirmed.
    pub read: u32,
    /// The `sent` of the last fetch they took.
    pub last_fetch: u32,
    /// Their key is the node's owner's.
    pub owner: bool,
}

impl Person {
    /// The person a record holds.
    pub fn of(r: &Record) -> Person {
        Person {
            number: r.number,
            tag: r.tag,
            key: r.key,
            from: r.from,
            read: r.read,
            last_fetch: r.last_fetch,
            owner: r.owner,
        }
    }
}

/// The mailbox of a node.
pub struct Mailbox<R: Ring> {
    ring: R,
    /// The node's own ID: a fetch opens only at the node it was sealed
    /// for.
    node: NodeId,
    people: [Option<Person>; PEOPLE],
    /// Each person's round, of their last fetch. In RAM alone: a reboot
    /// forgets every round (spec "Mailbox", What came).
    rounds: [Option<Round>; PEOPLE],
    /// The slots whose marks the index has cleared and the flash not yet
    /// been asked to, for want of room in the ring's queue
    /// ([`Mailbox::write_marks`]).
    unwritten: [u32; MAX_SLOTS / 32],
    /// The person whose round last handed a reply to the core: the next
    /// reply is another's, in turn.
    turn: usize,
    in_flight: Option<InFlight>,
    /// The highest number kept; 0 before any.
    newest: u32,
    index: Index,
    /// The slots that hold neither an item nor erased bytes, as a write
    /// that failed or was cut leaves them: none is written again before
    /// its page is erased, and the number it would take is passed over.
    dirty: [u32; MAX_SLOTS / 32],
    /// The slots of a page whose erase failed, still to be read again
    /// from the flash into the index ([`Mailbox::relearn`]): the next, and
    /// the end.
    relearning: Option<(u32, u32)>,
    /// Marks the flash did not take, counted: a confirmation under way
    /// looks through its items again if one failed meanwhile.
    mark_failures: u32,
    /// Each person's count of their unread items, kept as items come,
    /// go and are confirmed, and counted again from the index when their
    /// record changes; the node's loop asks for it at every step.
    unread: [Cell<Option<Unread>>; PEOPLE],
    /// An item it was given was not written: the node takes no more
    /// messages until it boots again ([`Mailbox::stop`]).
    stopped: bool,
}

impl<R: Ring> Mailbox<R> {
    /// The mailbox of the node `node` in `ring`, as it was before a
    /// reboot; its people come from their records ([`Mailbox::set_person`]).
    pub fn new(ring: R, node: NodeId) -> Mailbox<R> {
        let mut m = Mailbox {
            ring,
            node,
            people: [None; PEOPLE],
            rounds: [None; PEOPLE],
            unwritten: [0; MAX_SLOTS / 32],
            turn: PEOPLE - 1,
            in_flight: None,
            newest: 0,
            index: Index::EMPTY,
            dirty: [0; MAX_SLOTS / 32],
            relearning: None,
            mark_failures: 0,
            unread: Default::default(),
            stopped: false,
        };
        assert!(m.slots() as usize <= MAX_SLOTS);
        // The newest number of a whole slot in its own place first: one
        // whose place is another, left by a ring of another size, would set
        // it past slots that are not erased.
        let mut b = [0u8; SLOT_LEN];
        for s in 0..m.slots() {
            m.ring.read(s, &mut b);
            let kept = whole(&b).filter(|&(n, _)| m.slot_of(n) == s);
            if let Some((n, _)) = kept {
                m.newest = m.newest.max(n);
            }
            m.index.keep(s, kept.map(|_| &b));
            let erased = b.iter().all(|&x| x == 0xff);
            Index::put(&mut m.dirty, s, kept.is_none() && !erased);
        }
        // Then of each item its number again, three bytes: one from another
        // lap, as a ring of another size leaves, is no item of this one, and
        // its slot is not erased.
        for s in 0..m.slots() {
            if !m.index.held(s) {
                continue;
            }
            let mut number = [0u8; NUMBER_LEN];
            m.ring.read_at(s, 0, &mut number);
            let n = be(&number);
            if n < m.lowest() || n > m.newest {
                m.index.keep(s, None);
                Index::put(&mut m.dirty, s, true);
            }
        }
        m
    }

    /// The person at place `i`, from their record, or none. A person of
    /// another number than the one there is another person, and their
    /// round is forgotten ([`Mailbox::forget`]), as is one whose key, tag
    /// or last fetch changed but by a fetch.
    pub fn set_person(&mut self, i: usize, person: Option<Person>) {
        let was = self.people[i];
        if was == person {
            return;
        }
        let kept = was.zip(person).is_some_and(|(w, p)| {
            (w.number, w.key, w.tag, w.last_fetch) == (p.number, p.key, p.tag, p.last_fetch)
        });
        if !kept {
            self.forget(i);
        }
        self.people[i] = person;
        self.unread[i].set(None);
    }

    /// The person at place `i`, with what the mailbox has moved on.
    pub fn person(&self, i: usize) -> Option<Person> {
        self.people[i]
    }

    /// Whether the node is anyone's home: not once it has stopped, as it
    /// keeps no more of what comes (spec "Phone link", Home).
    pub fn is_home(&self) -> bool {
        self.takes() && self.people.iter().flatten().any(|p| p.key.home().is_some())
    }

    /// A payload the core delivered to this node's application, with its
    /// message ID. The ID is kept with the item: the phone confirms an
    /// item by it, and computed again from the node's address it would
    /// change whenever the address does.
    pub fn arrive(&mut self, msg_id: WireId, payload: &[u8]) -> Arrival {
        if Form::of(payload) == Ok(Form::Fetch) {
            return self.fetch(payload);
        }
        if payload.len() > MAX_PAYLOAD {
            return Arrival::Refused;
        }
        if self.ring.free() < ARRIVAL_OPS || self.relearning.is_some() {
            return Arrival::Busy;
        }
        // A slot a write left neither erased nor whole is not written
        // again until its page is: its number is passed over.
        let mut n = self.newest + 1;
        while !self.slot_of(n).is_multiple_of(SLOTS_PER_PAGE)
            && Index::bit(&self.dirty, self.slot_of(n))
        {
            n += 1;
        }
        if n > MAX_NUMBER {
            return Arrival::Refused;
        }
        let s = self.slot_of(n);
        if s.is_multiple_of(SLOTS_PER_PAGE) {
            self.forget_page(n, s);
        }
        // An item no reply can carry, as a reply delivered here, is read
        // only at the node, as a guest's is.
        let tag = seal::recipient_of(payload).filter(|_| seal::forwardable(payload));
        let mark = (0..PEOPLE)
            .filter(|&i| tag.is_some() && self.people[i].is_some_and(|p| p.tag == tag))
            .fold(0u8, |m, i| m | 1 << i);
        let mut b = [0xffu8; SLOT_LEN];
        b[..NUMBER_LEN].copy_from_slice(&n.to_be_bytes()[1..]);
        b[NUMBER_LEN] = payload.len() as u8;
        b[PAYLOAD_AT..PAYLOAD_AT + payload.len()].copy_from_slice(payload);
        b[ID_AT..CHECK_AT].copy_from_slice(&msg_id.0.to_be_bytes());
        let check = slot_check(&b);
        b[CHECK_AT..].copy_from_slice(&check.to_be_bytes());
        // The check reads the mark as erased.
        b[MARK_AT] = mark;
        self.ring.write(s, &b);
        self.index.keep(s, Some(&b));
        self.newest = n;
        // Sent on in each round its bit is set for, at the next place, its
        // write still queued, as reads see through the queue. The
        // specification sends it on as it is written: what goes earlier is
        // the same, unless the write fails. Then it is no item, so its
        // place confirms nothing, and the node takes no more this boot; a
        // write cut by a reset ends the boot and every round with it.
        for (i, r) in self.rounds.iter_mut().enumerate() {
            if let Some(r) = r.as_mut().filter(|_| mark & 1 << i != 0) {
                r.place(n);
            }
        }
        // Each person whose tag it carries has one more unread once it is
        // written ([`Mailbox::shown`]), counted then.
        Arrival::Kept(n)
    }
}
