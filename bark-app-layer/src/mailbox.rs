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

use core::cell::Cell;

use bark_link::phones::{HomeKey, Record, RECORDS};
use bark_proto::ids::fnv1a;
use bark_proto::{MsgId, NodeId, WireId};

use crate::command::{Code, Command, Outcome, Summary};
use crate::flash_ring::{FlashRing, Op, Region, PAGE_LEN};
use crate::keys::KEY_LEN;
use crate::seal::{self, Came, Fetch, Form, MAX_REPLIES};
use crate::{be, Address, MAX_PAYLOAD};

/// Bytes of an item's number in its slot.
pub const NUMBER_LEN: usize = 3;
/// The largest number an item takes.
pub const MAX_NUMBER: u32 = (1 << (8 * NUMBER_LEN)) - 1;

/// Bytes of a slot: an erase page of 4096 holds 16.
pub const SLOT_LEN: usize = 256;
/// Slots in an erase page of 4096 bytes (`flash_ring::PAGE_LEN`).
pub const SLOTS_PER_PAGE: u32 = 4096 / SLOT_LEN as u32;

/// Where a slot's check sits: the last four bytes, over all before them
/// but the mark, which is read as erased.
const CHECK_AT: usize = SLOT_LEN - 4;
/// Where a slot's payload starts: after its number (3) and length (1).
const PAYLOAD_AT: usize = NUMBER_LEN + 1;
/// Where a slot's message ID sits: the four bytes before the check.
const ID_AT: usize = CHECK_AT - 4;
/// The slot's mark: a bit for each person, set while the item is theirs
/// and not yet known to have reached them, and erased, all set, until the
/// slot is written. A bit is cleared without an erase, so that the item
/// stays.
pub(crate) const MARK_AT: usize = ID_AT - 1;
const _: () = assert!(PAYLOAD_AT + MAX_PAYLOAD <= MARK_AT);

/// People a node keeps: a bit for each in a slot's mark, a byte, a
/// record each.
pub const PEOPLE: usize = 8;
const _: () = assert!(PEOPLE == RECORDS);

/// Bytes of RAM the rounds' places take: a number for each place of each
/// record's round.
pub const PLACES_RAM: usize = PEOPLE * MAX_REPLIES as usize * NUMBER_LEN;

/// Slots of the index a step of a search or a confirmation looks
/// through at most, a quarter of the node's ring: some 50 µs on the node,
/// so that with the one read of the flash it may add a step stays within
/// the bound on a stretch of work (`bark-fw/README.md`, "Work beside the
/// radio").
const LOOK: u32 = 256;

/// Slots a ring has at most: the node's, 64 pages of 16
/// (`bark_image::layout::external::MAILBOX`), each kept in RAM by its
/// [`Index`].
pub const MAX_SLOTS: usize = 1024;

/// The flash a mailbox keeps its items in: pages of [`SLOTS_PER_PAGE`]
/// slots, erased to `0xFF` a page at a time. The firmware backs it with
/// flash, the simulator and the tests with RAM.
pub trait Ring {
    /// Pages in the ring, at least two: one is erased to make room.
    fn pages(&self) -> u32;
    /// The bytes of slot `slot`.
    fn read(&self, slot: u32, out: &mut [u8; SLOT_LEN]);
    /// Writes slot `slot`, erased since it was last written.
    fn write(&mut self, slot: u32, bytes: &[u8; SLOT_LEN]);
    /// Clears the bits `bits` of byte `at` of slot `slot`, without an
    /// erase: flash clears bits in a written byte.
    fn clear(&mut self, slot: u32, at: usize, bits: u8);
    /// The bytes of slot `slot` from `at`, as many as `out` holds;
    /// cheaper than the slot where the flash is slow to read.
    fn read_at(&self, slot: u32, at: usize, out: &mut [u8]) {
        let mut b = [0u8; SLOT_LEN];
        self.read(slot, &mut b);
        out.copy_from_slice(&b[at..at + out.len()]);
    }
    /// Erases page `page`.
    fn erase(&mut self, page: u32);
    /// Whether slot `slot` is on the flash as last written, its write and
    /// any erase before it done: a ring that writes later than asked
    /// (`flash_ring::FlashRing`) holds it only in its queue until then.
    fn written(&self, _slot: u32) -> bool {
        true
    }
    /// Whether a write of byte `at` of slot `slot` is still only queued.
    fn pending(&self, _slot: u32, _at: usize) -> bool {
        false
    }
    /// Writes and erases that may be queued now: a ring that writes later
    /// than asked has a queue of its own to keep room in
    /// (`flash_ring::FlashRing`), and no op is ever dropped for want of it
    /// ([`ARRIVAL_OPS`]).
    fn free(&self) -> usize {
        usize::MAX
    }
}

/// Ops an arrival queues at most, its page's erase and its slot's write.
/// A mark, a fetch's or an Inbox confirmation's, is queued only while
/// more than these are free, and an item arrives only once the one before
/// is on the flash (`bark-fw/src/node/app.rs`, `placed`), so these are always
/// free for it and no op is dropped.
pub const ARRIVAL_OPS: usize = 2;

/// A slot's check, its mark read as erased.
fn slot_check(b: &[u8; SLOT_LEN]) -> u32 {
    fnv1a(&[&b[..MARK_AT], &[0xff], &b[MARK_AT + 1..CHECK_AT]])
}

/// The number and the payload's length in the slot `b`, if it holds a
/// whole item.
fn whole(b: &[u8; SLOT_LEN]) -> Option<(u32, usize)> {
    let check = be(&b[CHECK_AT..]);
    let len = usize::from(b[NUMBER_LEN]);
    let n = be(&b[..NUMBER_LEN]);
    (slot_check(b) == check && len <= MAX_PAYLOAD && n != 0).then_some((n, len))
}

/// What the mailbox keeps in RAM of each slot as the flash holds it:
/// whether it holds a whole item, and of one with a recipient tag the
/// tag and the mark. Read from every slot at boot and kept with each
/// write, so that the looks for a phone's items, a person's count and a
/// fetch's marked items read the external flash only for an ID or an item
/// they then take, as it is slow to read (`bark-fw/README.md`, "Work
/// beside the radio").
struct Index {
    held: [u32; MAX_SLOTS / 32],
    tagged: [u32; MAX_SLOTS / 32],
    tag: [u8; MAX_SLOTS],
    mark: [u8; MAX_SLOTS],
}

impl Index {
    const EMPTY: Index = Index {
        held: [0; MAX_SLOTS / 32],
        tagged: [0; MAX_SLOTS / 32],
        tag: [0; MAX_SLOTS],
        mark: [0; MAX_SLOTS],
    };

    fn bit(bits: &[u32], s: u32) -> bool {
        bits[s as usize / 32] & 1 << (s % 32) != 0
    }

    fn put(bits: &mut [u32], s: u32, on: bool) {
        let b = 1 << (s % 32);
        match on {
            true => bits[s as usize / 32] |= b,
            false => bits[s as usize / 32] &= !b,
        }
    }

    /// Slot `s` holds the whole slot `b`, or with none no item.
    fn keep(&mut self, s: u32, b: Option<&[u8; SLOT_LEN]>) {
        let len = b.map_or(0, |b| usize::from(b[NUMBER_LEN]));
        Self::put(&mut self.held, s, b.is_some());
        Self::put(&mut self.tagged, s, len > seal::RECIPIENT_AT);
        if let Some(b) = b {
            self.tag[s as usize] = b[PAYLOAD_AT + seal::RECIPIENT_AT];
            self.mark[s as usize] = b[MARK_AT];
        }
    }

    fn held(&self, s: u32) -> bool {
        Self::bit(&self.held, s)
    }

    /// The recipient tag of the item in slot `s`, if it holds one with a
    /// tag.
    fn tag(&self, s: u32) -> Option<u8> {
        Self::bit(&self.tagged, s).then_some(self.tag[s as usize])
    }
}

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

/// A record's round: the fetch it answers, the item at each of its
/// places, and how far its replies have gone (spec "Mailbox", The answer).
/// Kept until the record's next fetch, for that fetch to confirm, or until
/// it is forgotten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Round {
    /// The key the fetch opened under: the replies are under its reply
    /// key, even once the person no longer holds it.
    key: [u8; KEY_LEN],
    /// The fetch's `sent`, which names the round.
    sent: u32,
    /// Where the replies go.
    address: Address,
    /// The requester's recipient tag there.
    recipient: u8,
    /// The number of the item at each place, from place 1; 0 for none,
    /// as an item that turned out to be no item leaves its place. A place
    /// is given once a round, so that no nonce seals two items.
    places: [[u8; NUMBER_LEN]; MAX_REPLIES as usize],
    /// Places given: the batch's, then the items sent on.
    used: u8,
    /// Places whose replies have been handed to the core, in order.
    handed: u8,
    /// Whether an item written takes the next place: not under a removed
    /// key, nor once the round is forgotten.
    open: bool,
    /// The batch's items when the fetch was taken, as the summary says.
    items: u8,
    /// The person's marked items after the batch when the fetch was taken.
    remaining: u16,
    /// The summary has been handed to the core.
    answered: bool,
    /// The owner's bit as the summary was first sealed, none before:
    /// given back, the summary goes again as it went, counts and all, as
    /// its nonce is the same.
    owner: Option<bool>,
    /// The fetch's command, as far as the summary needs it.
    command: Commanded,
}

/// A round's command, as its summary needs it. Kept in place, as
/// nothing here allocates.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Commanded {
    /// The fetch held none.
    No,
    /// It held one, which has not run yet: the summary waits.
    Awaited,
    /// What it did, which the summary says.
    Done(Outcome),
}

impl Commanded {
    /// Whether the summary may go: no command waits to run.
    fn ready(self) -> bool {
        self != Commanded::Awaited
    }

    /// What the summary says the command did.
    fn outcome(self) -> Option<Outcome> {
        match self {
            Commanded::Done(o) => Some(o),
            _ => None,
        }
    }
}

impl Round {
    /// The summary first, once its command's outcome is in; then the
    /// places not yet handed over.
    fn due(&self) -> bool {
        match self.answered {
            false => self.command.ready(),
            true => self.handed < self.used,
        }
    }

    /// The number of the item at `place`, 1 to [`MAX_REPLIES`]; 0 for none.
    fn number(&self, place: u8) -> u32 {
        be(&self.places[usize::from(place) - 1])
    }

    /// Item `n` takes the next place, if the round is open and has one.
    fn place(&mut self, n: u32) {
        if self.open && self.used < MAX_REPLIES {
            self.places[usize::from(self.used)].copy_from_slice(&n.to_be_bytes()[1..]);
            self.used += 1;
        }
    }

    /// The round sends no more items, and what it carried keeps its marks
    /// and goes again; a summary not yet sealed counts them as remaining.
    fn forget(&mut self) {
        self.places = [[0; NUMBER_LEN]; MAX_REPLIES as usize];
        self.used = 0;
        self.handed = 0;
        self.open = false;
        if self.owner.is_none() {
            self.remaining = self.remaining.saturating_add(u16::from(self.items));
            self.items = 0;
        }
    }
}

// The places' numbers, the RAM spec "Mailbox" states for a home's rounds
// (docs/node.md).
const _: () = assert!(PLACES_RAM == 768);

/// A reply handed to the core, the last: the mailbox follows one at a
/// time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InFlight {
    msg_id: MsgId,
    /// Whose round it is of.
    person: usize,
    /// Its place in the round, 0 for the summary.
    place: u8,
}

/// A reply to offer: send `payload[..len]` to `address`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outgoing {
    /// The fetch's address.
    pub address: Address,
    /// The item it carries, or 0 for the summary.
    pub number: u32,
    /// Its length in the buffer handed in.
    pub len: usize,
    /// The message's long ID, as the core will compute it.
    pub msg_id: MsgId,
    /// Whose round it is of.
    pub person: usize,
}

/// A person's unread items counted: those with their tag after the last
/// they confirmed, as far as `upto`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unread {
    count: u32,
    upto: u32,
}

/// A look for one of a phone's items, oldest first, a few slots at a time
/// ([`Mailbox::search`]): the one with a message ID, as the phone confirms
/// it, or the first, as a guest reads it (spec "Receiving").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    /// The person whose search it is, their place and record's number,
    /// for their confirmation ([`Mailbox::confirming`]); none for a
    /// guest's.
    person: Option<(usize, u16)>,
    /// The phone's recipient tag: its items are those with it.
    tag: u8,
    /// The message ID looked for; none for the first of the items.
    id: Option<WireId>,
    /// The next item to look at.
    next: u32,
}

impl Search {
    /// Among the items with recipient tag `tag` after item `after`: the one
    /// that arrived with `id`, or with none the first.
    pub fn new(tag: u8, after: u32, id: Option<WireId>) -> Search {
        Search {
            person: None,
            tag,
            id,
            next: after.saturating_add(1),
        }
    }
}

/// An item a [`Search`] found: its number, the message ID it arrived with
/// and its payload's length in the buffer handed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// The item's number.
    pub number: u32,
    /// The message ID it arrived with.
    pub msg_id: WireId,
    /// Its payload's length.
    pub len: usize,
}

/// A person's confirmation of one of their items and every one of theirs
/// before it, a few items at a time: their bits cleared
/// ([`Mailbox::clear`]), then their last confirmed moved
/// ([`Mailbox::confirm_read`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirming {
    /// The person's place, and their record's number: a new number there
    /// is another person, whose bits are not this one's to clear.
    person: usize,
    number: u16,
    /// The next item whose mark to look at.
    next: u32,
    /// The item confirmed.
    upto: u32,
    /// The slot of the last mark it queued: its last confirmed moves only
    /// once that is on the flash, so that a power cut cannot leave the
    /// record moved and a bit set that a fetch would send by.
    queued: Option<u32>,
    /// The mailbox's count of marks the flash did not take, as the walk
    /// began: another since, and it walks again.
    failures: u32,
}

/// Where work done a few slots at a time stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<T> {
    /// More to look at.
    Going,
    /// A mark is to be cleared and the ring has no room for it now, or
    /// marks it cleared are not yet on the flash: the same again once the
    /// ring's writes have gone.
    Waiting,
    /// Done, with what it found.
    Done(T),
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

    /// Slot `s` read again from the flash into the index: whether it holds
    /// the item of its place in the current lap, or erased bytes, or
    /// neither.
    fn relearn_slot(&mut self, s: u32) {
        let mut b = [0u8; SLOT_LEN];
        self.ring.read(s, &mut b);
        let current = |n: u32| n >= self.lowest() && n <= self.newest && self.slot_of(n) == s;
        let kept = whole(&b).filter(|&(n, _)| current(n));
        self.index.keep(s, kept.map(|_| &b));
        Index::put(&mut self.unwritten, s, false);
        Index::put(
            &mut self.dirty,
            s,
            kept.is_none() && b.iter().any(|&x| x != 0xff),
        );
    }

    /// Whether the ring holds item `n`, written or queued to be: an item
    /// whose write failed is not, and goes to the ring again.
    pub fn holds(&self, n: u32) -> bool {
        n >= self.lowest() && n <= self.newest && self.index.held(self.slot_of(n))
    }

    /// The recipient tag of item `n`, if the ring holds it with one.
    pub fn tag_of(&self, n: u32) -> Option<u8> {
        self.holds(n)
            .then(|| self.index.tag(self.slot_of(n)))
            .flatten()
    }

    /// The ring, for the driver that backs it.
    pub fn ring(&self) -> &R {
        &self.ring
    }

    /// The ring, for a driver that writes it later than it is asked to
    /// (`flash_ring::FlashRing`).
    pub fn ring_mut(&mut self) -> &mut R {
        &mut self.ring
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

    /// Person `i`'s round ends and is forgotten: nothing of it is
    /// confirmed or sent on, and what it carried keeps its marks and goes
    /// again (spec "Mailbox", What came). A round whose summary has not
    /// gone, or was handed over and may be given back, still sends it,
    /// under the key it was taken with, and no item, as the node answers
    /// each fetch it takes: so when its command took the key itself, a
    /// leave or the owner's removal of their own home.
    fn forget(&mut self, i: usize) {
        let summary_out = self
            .in_flight
            .is_some_and(|f| f.person == i && f.place == 0);
        match self.rounds[i].as_mut() {
            Some(r) if !r.answered || summary_out => r.forget(),
            _ => self.rounds[i] = None,
        }
        if self.in_flight.is_some_and(|f| f.person == i) && !summary_out {
            self.in_flight = None;
        }
    }

    /// The phone of the person at `i` has linked to the node: the rounds of
    /// every record that holds their key, a home's or removed, are
    /// forgotten, as the person reads their mail here through Inbox (spec
    /// "Mailbox", What came). Their other phones' records among them, as
    /// those fetch under the same key.
    pub fn linked(&mut self, i: usize) {
        let key = |p: Option<Person>| p.and_then(|p| p.key.opens()).map(|(k, _)| k);
        let Some(k) = key(self.people[i]) else {
            return;
        };
        for j in 0..PEOPLE {
            if key(self.people[j]) == Some(k) {
                self.forget(j);
            }
        }
    }

    /// Every person's count of their unread items, once all are counted:
    /// a person whose record changed is counted again from the index, one
    /// a call, so that no call looks through the index more than once;
    /// none while one is still to count, or while a page is read again
    /// from the flash.
    pub fn counts(&self) -> Option<[u32; PEOPLE]> {
        if self.relearning.is_some() {
            return None;
        }
        let stale = (0..PEOPLE).find(|&i| {
            self.people[i].is_some_and(|p| p.tag.is_some()) && self.unread[i].get().is_none()
        });
        if let Some(i) = stale {
            self.unread_count(i);
            return None;
        }
        Some(core::array::from_fn(|i| self.unread_count(i)))
    }

    /// The person at place `i`, with what the mailbox has moved on.
    pub fn person(&self, i: usize) -> Option<Person> {
        self.people[i]
    }

    /// Person `i`'s items their phone has not confirmed, counted again from
    /// the index if their record changed ([`Mailbox::counts`] for the
    /// node's loop).
    pub fn unread_count(&self, i: usize) -> u32 {
        let Some((p, tag)) = self.people[i].and_then(|p| Some((p, p.tag?))) else {
            return 0;
        };
        let shown = self.shown();
        let mut u = self.unread[i].get().unwrap_or(Unread {
            count: 0,
            upto: p.read,
        });
        let from = (u.upto + 1).max(p.read + 1);
        u.count += self.count_tagged(tag, from, shown);
        u.upto = u.upto.max(shown);
        self.unread[i].set(Some(u));
        u.count
    }

    /// The items with `tag` from `from` to `to` the ring holds, counted
    /// from the index.
    fn count_tagged(&self, tag: u8, from: u32, to: u32) -> u32 {
        let mut c = 0;
        self.each_slot(from, to, |_, s| {
            c += u32::from(self.index.tag(s) == Some(tag));
            false
        });
        c
    }

    /// `f` with each item's number and slot from `from` to `to` that the
    /// ring can hold, oldest first, until it says to stop; the number it
    /// stopped at.
    fn each_slot(&self, from: u32, to: u32, mut f: impl FnMut(u32, u32) -> bool) -> Option<u32> {
        let from = from.max(self.lowest());
        if from > to {
            return None;
        }
        let slots = self.slots();
        let mut s = self.slot_of(from);
        for n in from..=to {
            if f(n, s) {
                return Some(n);
            }
            s += 1;
            if s == slots {
                s = 0;
            }
        }
        None
    }

    /// The newest item a phone may read: the newest whose slot is
    /// written, those after it held only in the ring's queue. Read before
    /// then, an item could be confirmed, or a guest's place moved past it,
    /// and a reboot that lost its slot would give its number to the next
    /// item, which would then count as read.
    fn shown(&self) -> u32 {
        let mut n = self.newest;
        while n >= self.lowest() && n > 0 && !self.ring.written(self.slot_of(n)) {
            n -= 1;
        }
        n
    }

    /// The message ID item `n` arrived with, read from its slot alone.
    fn id_of(&self, n: u32) -> WireId {
        let mut b = [0u8; 4];
        self.ring.read_at(self.slot_of(n), ID_AT, &mut b);
        WireId(u32::from_be_bytes(b))
    }

    /// Person `i`'s search for `id`, or with none their first item, among
    /// their items after the last they confirmed; none without a tag.
    pub fn search_of(&self, i: usize, id: Option<WireId>) -> Option<Search> {
        let p = self.people[i]?;
        Some(Search {
            person: Some((i, p.number)),
            ..Search::new(p.tag?, p.read, id)
        })
    }

    /// Look at the next of `s`'s items, oldest first, as far as the newest a
    /// phone may read: done with the item found, its payload in `out`, or
    /// with none once past the newest. The index rules out the items
    /// without the tag; of one with it, a step reads its ID's four bytes,
    /// and then, if it is the one, the slot whole, which it hands back, so
    /// that nothing between the look and the read can take it. A message
    /// stored twice is found at the older.
    pub fn search(&self, s: &mut Search, out: &mut [u8; MAX_PAYLOAD]) -> Step<Option<Found>> {
        let shown = self.shown();
        let from = s.next.max(self.lowest());
        let to = shown.min(from.saturating_add(LOOK - 1));
        let next = self.each_slot(from, to, |_, slot| self.index.tag(slot) == Some(s.tag));
        let Some(n) = next else {
            s.next = to.saturating_add(1);
            return match to >= shown {
                true => Step::Done(None),
                false => Step::Going,
            };
        };
        s.next = n + 1;
        if s.id.is_some_and(|id| self.id_of(n) != id) {
            return Step::Going;
        }
        match self.message(n, out) {
            Some((msg_id, len)) if s.id.is_none_or(|id| id == msg_id) => Step::Done(Some(Found {
                number: n,
                msg_id,
                len,
            })),
            _ => Step::Going,
        }
    }

    /// The confirmation of item `n`, which person search `s` found
    /// ([`Mailbox::search_of`]); none if `s` is a guest's, if the person
    /// is no longer the one who searched, or if `n` is not after the last
    /// they confirmed.
    pub fn confirming(&self, s: &Search, n: u32) -> Option<Confirming> {
        let (i, number) = s.person?;
        let p = self.people[i].filter(|p| p.number == number)?;
        (n > p.read && n <= self.shown()).then_some(Confirming {
            person: i,
            number,
            next: p.read + 1,
            upto: n,
            queued: None,
            failures: self.mark_failures,
        })
    }

    /// Clear the person's bit of the next of `c`'s items whose bit is set,
    /// found by the index, so that no fetch of theirs sends what their
    /// phone has; done once none is left and the marks it queued are on
    /// the flash, or once the person is no longer the one who confirmed.
    /// A round keeps its places by number, so a bit cleared forgets none.
    pub fn clear(&mut self, c: &mut Confirming) -> Step<()> {
        let Some(p) = self.people[c.person].filter(|p| p.number == c.number) else {
            return Step::Done(());
        };
        let bit = 1 << c.person;
        // A bit from before the record was made is another's.
        let from = c.next.max(p.from + 1).max(self.lowest());
        let to = c.upto.min(from.saturating_add(LOOK - 1));
        let next = self.each_slot(from, to, |_, s| {
            self.index.held(s) && self.index.mark[s as usize] & bit != 0
        });
        let Some(n) = next else {
            c.next = to.saturating_add(1);
            if to < c.upto {
                return Step::Going;
            }
            if c.queued.is_some_and(|s| self.ring.pending(s, MARK_AT)) {
                return Step::Waiting;
            }
            // A mark the flash did not take is set again in the index.
            if c.failures != self.mark_failures {
                c.failures = self.mark_failures;
                c.next = p.read + 1;
                return Step::Going;
            }
            return Step::Done(());
        };
        if self.ring.free() <= ARRIVAL_OPS {
            return Step::Waiting;
        }
        let s = self.slot_of(n);
        self.ring.clear(s, MARK_AT, bit);
        self.index.mark[s as usize] &= !bit;
        c.queued = Some(s);
        c.next = n + 1;
        Step::Going
    }

    /// The person of `c` has its item and every one of theirs before it,
    /// their bits of them cleared ([`Mailbox::clear`]): their last
    /// confirmed moves to it, for their record to keep. Whether it moved.
    pub fn confirm_read(&mut self, c: Confirming) -> bool {
        let queued = c.queued.is_some_and(|s| self.ring.pending(s, MARK_AT));
        if c.next <= c.upto || queued || c.failures != self.mark_failures {
            return false;
        }
        let Some(p) = self.people[c.person].filter(|p| p.number == c.number && p.read < c.upto)
        else {
            return false;
        };
        if let (Some(tag), Some(mut u)) = (p.tag, self.unread[c.person].get()) {
            u.count -= self.count_tagged(tag, p.read + 1, u.upto.min(c.upto));
            u.upto = u.upto.max(c.upto);
            self.unread[c.person].set(Some(u));
        }
        if let Some(p) = self.people[c.person].as_mut() {
            p.read = c.upto;
        }
        true
    }

    fn slots(&self) -> u32 {
        self.ring.pages() * SLOTS_PER_PAGE
    }

    fn slot_of(&self, n: u32) -> u32 {
        (n - 1) % self.slots()
    }

    /// The lowest number the ring can still hold.
    fn lowest(&self) -> u32 {
        self.newest.saturating_sub(self.slots() - 1).max(1)
    }

    /// Whether item `n` is in the ring, person `i`'s and not yet known to
    /// have reached them, by the index: their bit set, on an item with
    /// their tag now, as a record whose tag changed claims no item of its
    /// old one.
    fn is_marked(&self, i: usize, n: u32) -> bool {
        let Some(p) = self.people[i] else {
            return false;
        };
        if n <= p.from || n < self.lowest() || n > self.newest {
            return false;
        }
        let s = self.slot_of(n);
        self.index.mark[s as usize] & (1 << i) != 0 && p.tag.is_some() && self.index.tag(s) == p.tag
    }

    /// Clears the bits of person `i`'s items whose numbers their round
    /// keeps at the places `came` names, if it names that round, the
    /// record's last fetch: a forgotten round keeps none. A place whose
    /// item the ring erased confirms nothing (spec "Mailbox", What came).
    /// The index takes the clears at once, the flash as its queue has room
    /// ([`Mailbox::write_marks`]); a reboot before then leaves the bits
    /// set, and their items go again.
    fn confirm(&mut self, i: usize, came: Came) {
        let round = |r: &&Round| came.round != 0 && came.round == r.sent;
        let Some(used) = self.rounds[i].as_ref().filter(round).map(|r| r.used) else {
            return;
        };
        for place in (1..=used).filter(|&p| came.has(p)) {
            let n = self.rounds[i].as_ref().map_or(0, |r| r.number(place));
            if self.is_marked(i, n) {
                let s = self.slot_of(n);
                self.index.mark[s as usize] &= !(1 << i);
                Index::put(&mut self.unwritten, s, true);
            }
        }
        self.write_marks();
    }

    /// Asks the flash to clear the marks the index has cleared alone, as
    /// many as the ring's queue has room for beside an arrival's ops.
    fn write_marks(&mut self) {
        for w in 0..self.unwritten.len() {
            while self.unwritten[w] != 0 {
                if self.ring.free() <= ARRIVAL_OPS {
                    return;
                }
                let s = (w * 32) as u32 + self.unwritten[w].trailing_zeros();
                Index::put(&mut self.unwritten, s, false);
                if self.index.held(s) {
                    self.ring.clear(s, MARK_AT, !self.index.mark[s as usize]);
                }
            }
        }
    }

    /// Whether the node is anyone's home: not once it has stopped, as it
    /// keeps no more of what comes (spec "Phone link", Home).
    pub fn is_home(&self) -> bool {
        self.takes() && self.people.iter().flatten().any(|p| p.key.home().is_some())
    }

    /// Whether the node's application takes the messages the core
    /// delivers into the mailbox: until it stops.
    pub fn takes(&self) -> bool {
        !self.stopped
    }

    /// An item the node placed was not written: the mailbox takes no more
    /// until the node boots again, and the core is told that its
    /// application takes no messages (spec "Receiving DATA", An
    /// application that takes no messages). What the ring holds is still
    /// read and confirmed.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// The highest number kept, 0 before any.
    pub fn newest(&self) -> u32 {
        self.newest
    }

    /// The oldest number the ring still holds, 0 when it holds none.
    pub fn oldest(&self) -> u32 {
        self.each_slot(1, self.newest, |_, s| self.index.held(s))
            .unwrap_or(0)
    }

    /// Item `n` into `out`, its length; `None` once it is overwritten.
    pub fn item(&self, n: u32, out: &mut [u8; MAX_PAYLOAD]) -> Option<usize> {
        self.message(n, out).map(|(_, len)| len)
    }

    /// Item `n` into `out`: the message ID it arrived with, and its
    /// length; `None` once it is overwritten.
    pub fn message(&self, n: u32, out: &mut [u8; MAX_PAYLOAD]) -> Option<(WireId, usize)> {
        if n == 0 || n > self.newest {
            return None;
        }
        let mut b = [0u8; SLOT_LEN];
        self.ring.read(self.slot_of(n), &mut b);
        let (got, len) = whole(&b)?;
        if got != n {
            return None;
        }
        out[..len].copy_from_slice(&b[PAYLOAD_AT..PAYLOAD_AT + len]);
        Some((WireId(be(&b[ID_AT..CHECK_AT])), len))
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

    /// Erase the page whose first slot `s` item `n` is to take: the items
    /// it held, a lap before, leave the index and each person's count.
    fn forget_page(&mut self, n: u32, s: u32) {
        for (p, u) in self.people.iter().zip(&self.unread) {
            let (Some(p), Some(mut c)) = (p, u.get()) else {
                continue;
            };
            for k in 0..SLOTS_PER_PAGE {
                let gone = (n + k).checked_sub(self.slots()).filter(|&m| m >= 1);
                let counted = gone.is_some_and(|m| m > p.read && m <= c.upto);
                if counted && p.tag.is_some() && self.index.tag(s + k) == p.tag {
                    c.count -= 1;
                }
            }
            u.set(Some(c));
        }
        for k in 0..SLOTS_PER_PAGE {
            self.index.keep(s + k, None);
            Index::put(&mut self.dirty, s + k, false);
            Index::put(&mut self.unwritten, s + k, false);
        }
        self.ring.erase(s / SLOTS_PER_PAGE);
    }

    /// A fetch: taken by the first person whose key opens it, a home's
    /// before a removed one's, if it is later than the last they took
    /// (spec "Mailbox").
    fn fetch(&mut self, payload: &[u8]) -> Arrival {
        let opened = [false, true].into_iter().find_map(|removed| {
            (0..PEOPLE).find_map(|i| {
                let (key, _) = self.people[i]?.key.opens().filter(|&(_, r)| r == removed)?;
                Fetch::open(&key, self.node, payload)
                    .ok()
                    .map(|f| (i, key, removed, f))
            })
        });
        match opened {
            Some((i, key, removed, f)) if self.people[i].is_some_and(|p| f.sent > p.last_fetch) => {
                self.take(i, key, removed, f);
                Arrival::Fetch {
                    person: i,
                    command: f.command.filter(|_| !removed),
                    removed,
                }
            }
            _ => Arrival::Refused,
        }
    }

    /// What the command of the round of the person at `i` did, for its
    /// summary, which waits for it.
    pub fn answer(&mut self, i: usize, outcome: Outcome) {
        if let Some(r) = self.rounds[i]
            .as_mut()
            .filter(|r| r.command == Commanded::Awaited)
        {
            r.command = Commanded::Done(outcome);
        }
    }

    /// The round of the fetch `f` of the person at `i`, opened under
    /// `key`, once what came of the round it names is cleared: its batch,
    /// the newest of their marked items, at places 1 on, newest first.
    /// Under a removed home's key, the summary that says so alone, and
    /// nothing sent on.
    fn take(&mut self, i: usize, key: [u8; KEY_LEN], removed: bool, f: Fetch) {
        if !removed {
            self.confirm(i, f.came);
        }
        let mut r = Round {
            key,
            sent: f.sent,
            address: f.address,
            recipient: f.recipient,
            places: [[0; NUMBER_LEN]; MAX_REPLIES as usize],
            used: 0,
            handed: 0,
            open: !removed,
            items: 0,
            remaining: 0,
            answered: false,
            owner: None,
            command: match (removed, f.command) {
                (true, _) => Commanded::Done(Outcome::Done(Code::Removed)),
                (false, Some(_)) => Commanded::Awaited,
                (false, None) => Commanded::No,
            },
        };
        let mut remaining = 0u32;
        if !removed {
            self.marked(i, |n| match r.used < MAX_REPLIES {
                true => r.place(n),
                false => remaining += 1,
            });
        }
        r.items = r.used;
        r.remaining = u16::try_from(remaining).unwrap_or(u16::MAX);
        if let Some(p) = self.people[i].as_mut() {
            p.last_fetch = f.sent;
        }
        self.rounds[i] = Some(r);
        if self.in_flight.is_some_and(|f| f.person == i) {
            self.in_flight = None;
        }
    }

    /// `f` with each of person `i`'s marked items, newest first, in one
    /// walk of the index.
    fn marked(&self, i: usize, mut f: impl FnMut(u32)) {
        let Some((p, tag)) = self.people[i].and_then(|p| Some((p, p.tag?))) else {
            return;
        };
        let from = (p.from + 1).max(self.lowest());
        if from > self.newest {
            return;
        }
        let (bit, slots) = (1u8 << i, self.slots());
        let mut s = self.slot_of(self.newest);
        for n in (from..=self.newest).rev() {
            if self.index.mark[s as usize] & bit != 0 && self.index.tag(s) == Some(tag) {
                f(n);
            }
            s = s.checked_sub(1).unwrap_or(slots - 1);
        }
    }

    /// Whether a reply may be due: [`Mailbox::next`] then gives it, or
    /// finds that the person's phone has read the rest meanwhile, after
    /// which none is due.
    pub fn reply_due(&self) -> bool {
        (0..PEOPLE).any(|i| self.due(i))
    }

    /// Whether person `i`'s round has a reply due.
    fn due(&self, i: usize) -> bool {
        self.rounds[i].as_ref().is_some_and(Round::due)
    }

    /// The next reply to hand the core, sealed into `out`, if one is due;
    /// call it while `accepts_send` holds, and send what it gives. The
    /// rounds of several people take turns.
    pub fn next(&mut self, out: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        for k in 1..=PEOPLE {
            let i = (self.turn + k) % PEOPLE;
            if !self.due(i) {
                continue;
            }
            if let Some(o) = self.next_of(i, out) {
                self.turn = i;
                return Some(o);
            }
        }
        None
    }

    fn next_of(&mut self, i: usize, out: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        let person = self.people[i];
        let r = self.rounds[i].as_mut().filter(|r| r.due())?;
        let mut sealed = None;
        // The summary first, so that the phone counts what is on its way.
        if !r.answered {
            let key = r.key;
            let owner = person.is_some_and(|p| p.owner && p.key.home() == Some(key));
            let summary = Summary {
                items: r.items,
                remaining: r.remaining,
                owner: *r.owner.get_or_insert(owner),
                newest: crate::VERSION,
                outcome: r.command.outcome(),
            };
            let n = seal::seal_summary(&r.key, r.recipient, r.sent, &summary, out);
            sealed = Some((0, 0, n));
            r.answered = true;
        }
        // An item keeps its mark until a later fetch confirms it; one the
        // ring erased, or the phone confirmed at the node, is passed over,
        // its place left empty.
        while sealed.is_none() {
            let r = self.rounds[i].as_mut()?;
            if r.handed == r.used {
                break;
            }
            r.handed += 1;
            let (n, place) = (r.number(r.handed), r.handed);
            if self.is_marked(i, n) {
                let r = self.rounds[i].as_ref()?;
                sealed = self.seal_item(r, n, out).map(|len| (n, place, len));
            }
        }
        let (number, place, len) = sealed?;
        let address = self.rounds[i].as_ref()?.address;
        let msg_id = MsgId::of(address.position, address.node, &out[..len]);
        self.in_flight = Some(InFlight {
            msg_id,
            person: i,
            place,
        });
        Some(Outgoing {
            address,
            number,
            len,
            msg_id,
            person: i,
        })
    }

    /// Item `n` at the place `r` last handed over, sealed into `out`: its
    /// length; `None` once the ring has overwritten it, or if no reply can
    /// carry it, which its mark rules out for every item kept since it was
    /// written.
    fn seal_item(&self, r: &Round, n: u32, out: &mut [u8; MAX_PAYLOAD]) -> Option<usize> {
        let mut item = [0u8; MAX_PAYLOAD];
        let len = self.item(n, &mut item)?;
        seal::seal_item(&r.key, r.recipient, r.sent, r.handed, &item[..len], out).ok()
    }

    /// The core gave the message back as busy or for no neighbour: if it is
    /// the last reply, it goes again when the node next takes one, at its
    /// place. One given back for no way is not given here, and keeps its
    /// mark for a later round.
    pub fn given_back(&mut self, msg_id: MsgId) {
        let Some(f) = self.in_flight.filter(|f| f.msg_id == msg_id) else {
            return;
        };
        if let Some(r) = self.rounds[f.person].as_mut() {
            match f.place {
                0 => r.answered = false,
                // The last handed over of its round, as the mailbox follows
                // only its last reply.
                p if p == r.handed => r.handed -= 1,
                _ => {}
            }
        }
        self.in_flight = None;
    }
}

#[cfg(test)]
impl<R: Ring> Mailbox<R> {
    /// Person `i`'s marked items, by the index.
    pub(crate) fn marked_count(&self, i: usize) -> usize {
        (1..=self.newest).filter(|&n| self.is_marked(i, n)).count()
    }

    /// Whether marks the index has cleared still wait to be queued.
    pub(crate) fn marks_waiting(&self) -> bool {
        self.unwritten.iter().any(|&w| w != 0)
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
        let Some(op) = self.ring.op() else {
            return;
        };
        self.ring.op_done();
        if !ok {
            self.failed(op);
        }
        self.write_marks();
    }

    /// The index made true again to the flash after `op` failed.
    fn failed(&mut self, op: Op) {
        match op {
            Op::Erase { offset } => {
                let first = offset / SLOT_LEN as u32;
                // The item to begin the page is not written over what the
                // erase left, and is no longer held.
                self.ring.cancel(offset, PAGE_LEN);
                if self.slot_of(self.newest.max(1)) == first {
                    // The number goes again to the next item, which must
                    // begin the page: a place that held it is emptied, so
                    // that it does not name the new item.
                    self.unplace(self.newest);
                    self.newest -= 1;
                }
                self.relearning = Some((first, first + SLOTS_PER_PAGE));
                for u in &self.unread {
                    u.set(None);
                }
            }
            // The slot is passed over until its page is erased, so its
            // number is not given again.
            Op::Write { offset, len, .. } if usize::from(len) == SLOT_LEN => {
                let s = offset / SLOT_LEN as u32;
                self.index.keep(s, None);
                Index::put(&mut self.dirty, s, true);
                if self.newest > 0 && self.slot_of(self.newest) == s {
                    self.newest -= 1;
                }
            }
            Op::Write { offset, .. } => {
                let s = offset / SLOT_LEN as u32;
                let mut mark = [0u8];
                self.ring.read_at(s, MARK_AT, &mut mark);
                self.index.mark[s as usize] = mark[0];
                self.mark_failures = self.mark_failures.wrapping_add(1);
            }
        }
    }

    /// Item `n` is no item, and its number goes to the next: the places
    /// that hold it are left empty. In a node this does not come about,
    /// as a failed item stops the mailbox for the boot (`bark_node::app`,
    /// `App::placed`); the mailbox does not rest its seals on that.
    fn unplace(&mut self, n: u32) {
        for r in self.rounds.iter_mut().flatten() {
            for place in 1..=r.used {
                if r.number(place) == n {
                    r.places[usize::from(place) - 1] = [0; NUMBER_LEN];
                }
            }
        }
    }

    /// Read the next slot of a page whose erase failed again from the
    /// flash, a whole slot a call; whether more are to read. Until done the
    /// page's items are in no count or search, and no item arrives.
    pub fn relearn(&mut self) -> bool {
        let Some((s, end)) = self.relearning else {
            return false;
        };
        self.relearn_slot(s);
        self.relearning = (s + 1 < end).then_some((s + 1, end));
        self.relearning.is_some()
    }
}

/// A ring in RAM of `SLOTS` slots, a whole number of pages, for the
/// simulator and the tests.
pub struct RamRing<const SLOTS: usize> {
    slots: [[u8; SLOT_LEN]; SLOTS],
}

impl<const SLOTS: usize> RamRing<SLOTS> {
    /// An erased ring.
    pub fn new() -> Self {
        assert!(
            SLOTS.is_multiple_of(SLOTS_PER_PAGE as usize) && SLOTS >= 2 * SLOTS_PER_PAGE as usize
        );
        RamRing {
            slots: [[0xff; SLOT_LEN]; SLOTS],
        }
    }
}

impl<const SLOTS: usize> Default for RamRing<SLOTS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const SLOTS: usize> Ring for RamRing<SLOTS> {
    fn pages(&self) -> u32 {
        (SLOTS / SLOTS_PER_PAGE as usize) as u32
    }
    fn read(&self, slot: u32, out: &mut [u8; SLOT_LEN]) {
        *out = self.slots[slot as usize];
    }
    fn write(&mut self, slot: u32, bytes: &[u8; SLOT_LEN]) {
        // Flash only clears bits: a slot written twice without an erase
        // would hold the AND of both.
        for (d, s) in self.slots[slot as usize].iter_mut().zip(bytes) {
            *d &= s;
        }
    }
    fn clear(&mut self, slot: u32, at: usize, bits: u8) {
        self.slots[slot as usize][at] &= !bits;
    }
    fn erase(&mut self, page: u32) {
        let first = (page * SLOTS_PER_PAGE) as usize;
        for s in &mut self.slots[first..first + SLOTS_PER_PAGE as usize] {
            *s = [0xff; SLOT_LEN];
        }
    }
}
