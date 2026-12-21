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
use store::Store;
#[cfg(test)]
pub(crate) use store::MARK_AT;
pub use store::{
    RamRing, Ring, ARRIVAL_OPS, MAX_NUMBER, MAX_SLOTS, NUMBER_LEN, SLOTS_PER_PAGE, SLOT_LEN,
};

use crate::command::Command;
use crate::flash_ring::{FlashRing, Op, Region};
use crate::seal::{self, Form};
use crate::MAX_PAYLOAD;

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
    /// The ring, its index, and what the flash did not take.
    store: Store<R>,
    /// The node's own ID: a fetch opens only at the node it was sealed
    /// for.
    node: NodeId,
    people: [Option<Person>; PEOPLE],
    /// Each person's round, of their last fetch. In RAM alone: a reboot
    /// forgets every round (spec "Mailbox", What came).
    rounds: [Option<Round>; PEOPLE],
    /// The person whose round last handed a reply to the core: the next
    /// reply is another's, in turn.
    turn: usize,
    in_flight: Option<InFlight>,
    /// Each person's count of their unread items, kept as items come,
    /// go and are confirmed, and counted again from the index when their
    /// record changes; the node's loop asks for it at every step.
    unread: [Cell<Option<Unread>>; PEOPLE],
}

impl<R: Ring> Mailbox<R> {
    /// The mailbox of the node `node` in `ring`, as it was before a
    /// reboot; its people come from their records ([`Mailbox::set_person`]).
    pub fn new(ring: R, node: NodeId) -> Mailbox<R> {
        Mailbox {
            store: Store::open(ring),
            node,
            people: [None; PEOPLE],
            rounds: [None; PEOPLE],
            turn: PEOPLE - 1,
            in_flight: None,
            unread: Default::default(),
        }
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

    /// Whether the node's application takes the messages the core
    /// delivers into the mailbox: until it stops.
    pub fn takes(&self) -> bool {
        self.store.takes()
    }

    /// An item the node placed was not written: the mailbox takes no more
    /// until the node boots again, and the core is told that its
    /// application takes no messages (spec "Receiving DATA", An
    /// application that takes no messages). What the ring holds is still
    /// read and confirmed.
    pub fn stop(&mut self) {
        self.store.stop();
    }

    /// The ring, for the driver that backs it.
    pub fn ring(&self) -> &R {
        self.store.ring()
    }

    /// The ring, for a driver that writes it later than it is asked to
    /// (`flash_ring::FlashRing`).
    pub fn ring_mut(&mut self) -> &mut R {
        self.store.ring_mut()
    }

    /// Whether the ring holds item `n`, written or queued to be: an item
    /// whose write failed is not, and goes to the ring again.
    pub fn holds(&self, n: u32) -> bool {
        self.store.holds(n)
    }

    /// The recipient tag of item `n`, if the ring holds it with one.
    pub fn tag_of(&self, n: u32) -> Option<u8> {
        self.store.tag_of(n)
    }

    /// The highest number kept, 0 before any.
    pub fn newest(&self) -> u32 {
        self.store.newest()
    }

    /// The oldest number the ring still holds, 0 when it holds none.
    pub fn oldest(&self) -> u32 {
        self.store.oldest()
    }

    /// Item `n` into `out`, its length; `None` once it is overwritten.
    pub fn item(&self, n: u32, out: &mut [u8; MAX_PAYLOAD]) -> Option<usize> {
        self.message(n, out).map(|(_, len)| len)
    }

    /// Item `n` into `out`: the message ID it arrived with, and its
    /// length; `None` once it is overwritten.
    pub fn message(&self, n: u32, out: &mut [u8; MAX_PAYLOAD]) -> Option<(WireId, usize)> {
        self.store.message(n, out)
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
        if !self.store.ready() {
            return Arrival::Busy;
        }
        let n = self.store.next_number();
        if n > MAX_NUMBER {
            return Arrival::Refused;
        }
        let s = self.store.slot_of(n);
        if s.is_multiple_of(SLOTS_PER_PAGE) {
            self.uncount_page(n, s);
            self.store.erase_page(s);
        }
        // An item no reply can carry, as a reply delivered here, is read
        // only at the node, as a guest's is.
        let tag = seal::recipient_of(payload).filter(|_| seal::forwardable(payload));
        let mark = (0..PEOPLE)
            .filter(|&i| tag.is_some() && self.people[i].is_some_and(|p| p.tag == tag))
            .fold(0u8, |m, i| m | 1 << i);
        self.store.write(n, msg_id, payload, mark);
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
        // written (`Store::shown`), counted then.
        Arrival::Kept(n)
    }
}

#[cfg(test)]
impl<R: Ring> Mailbox<R> {
    /// Whether marks the index has cleared still wait to be queued.
    pub(crate) fn marks_waiting(&self) -> bool {
        self.store.marks_waiting()
    }
}

impl<G: Region> Mailbox<FlashRing<G>> {
    /// The op [`FlashRing::op`] gave is done, and whether the flash took it
    /// as asked, read back after it (`flash_ring::took`). One the flash did
    /// not take leaves the index true to the flash again: an item's slot
    /// that failed is no item, its number passed over, and the item not
    /// held ([`Mailbox::holds`]), so that it arrives again; a page whose
    /// erase failed is read again from the flash ([`Mailbox::relearn`]),
    /// the item to begin it not written; a mark is read again. A place
    /// that holds an item that is no item confirms and sends nothing, as
    /// the item is not marked. The room the op leaves takes a mark still to
    /// write.
    pub fn op_done(&mut self, ok: bool) {
        let Some(op) = self.store.ring().op() else {
            return;
        };
        self.store.ring_mut().op_done();
        if !ok {
            let erase = matches!(op, Op::Erase { .. });
            // The number goes again to the next item: a place that held
            // it is emptied, so that it does not name the new item.
            if let Some(n) = self.store.failed(op) {
                self.unplace(n);
            }
            // Until the page is read again, its items are in no count.
            if erase {
                for u in &self.unread {
                    u.set(None);
                }
            }
        }
        self.store.write_marks();
    }

    /// Read the next slot of a page whose erase failed again from the
    /// flash, a whole slot a call; whether more are to read. Until done the
    /// page's items are in no count or search, and no item arrives.
    pub fn relearn(&mut self) -> bool {
        self.store.relearn()
    }
}
