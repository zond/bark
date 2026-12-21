//! The rounds of the fetches: a fetch taken, its batch, and the replies
//! handed to the core one at a time.

use bark_proto::MsgId;

use super::store::NUMBER_LEN;
use super::{Arrival, Mailbox, Person, Ring, PEOPLE};
use crate::command::{Code, Outcome, Summary};
use crate::keys::KEY_LEN;
use crate::seal::{self, Came, Fetch, MAX_REPLIES};
use crate::{be, Address, MAX_PAYLOAD};

/// Bytes of RAM the rounds' places take: a number for each place of each
/// record's round.
pub const PLACES_RAM: usize = PEOPLE * MAX_REPLIES as usize * NUMBER_LEN;

/// A record's round: the fetch it answers, the item at each of its
/// places, and how far its replies have gone (spec "Mailbox", The answer).
/// Kept until the record's next fetch, for that fetch to confirm, or until
/// it is forgotten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Round {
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
    pub(super) fn place(&mut self, n: u32) {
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
pub(super) struct InFlight {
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

impl<R: Ring> Mailbox<R> {
    /// Person `i`'s round ends and is forgotten: nothing of it is
    /// confirmed or sent on, and what it carried keeps its marks and goes
    /// again (spec "Mailbox", What came). A round whose summary has not
    /// gone, or was handed over and may be given back, still sends it,
    /// under the key it was taken with, and no item, as the node answers
    /// each fetch it takes: so when its command took the key itself, a
    /// leave or the owner's removal of their own home.
    pub(super) fn forget(&mut self, i: usize) {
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

    /// Whether item `n` is in the ring, person `i`'s and not yet known to
    /// have reached them, by the index: their bit set, on an item with
    /// their tag now, as a record whose tag changed claims no item of its
    /// old one.
    fn is_marked(&self, i: usize, n: u32) -> bool {
        let Some(p) = self.people[i] else {
            return false;
        };
        if n <= p.from || n < self.store.lowest() || n > self.store.newest() {
            return false;
        }
        let s = self.store.slot_of(n);
        self.store.mark(s) & (1 << i) != 0 && p.tag.is_some() && self.store.tag(s) == p.tag
    }

    /// Clears the bits of person `i`'s items whose numbers their round
    /// keeps at the places `came` names, if it names that round, the
    /// record's last fetch: a forgotten round keeps none. A place whose
    /// item the ring erased confirms nothing (spec "Mailbox", What came).
    /// The index takes the clears at once, the flash as its queue has room
    /// (`Store::write_marks`); a reboot before then leaves the bits
    /// set, and their items go again.
    fn confirm(&mut self, i: usize, came: Came) {
        let round = |r: &&Round| came.round != 0 && came.round == r.sent;
        let Some(used) = self.rounds[i].as_ref().filter(round).map(|r| r.used) else {
            return;
        };
        for place in (1..=used).filter(|&p| came.has(p)) {
            let n = self.rounds[i].as_ref().map_or(0, |r| r.number(place));
            if self.is_marked(i, n) {
                let s = self.store.slot_of(n);
                self.store.clear_mark_later(s, 1 << i);
            }
        }
        self.store.write_marks();
    }

    /// A fetch: taken by the first person whose key opens it, a home's
    /// before a removed one's, if it is later than the last they took
    /// (spec "Mailbox").
    pub(super) fn fetch(&mut self, payload: &[u8]) -> Arrival {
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
        let (newest, lowest) = (self.store.newest(), self.store.lowest());
        let from = (p.from + 1).max(lowest);
        if from > newest {
            return;
        }
        let (bit, slots) = (1u8 << i, self.store.slots());
        let mut s = self.store.slot_of(newest);
        for n in (from..=newest).rev() {
            if self.store.mark(s) & bit != 0 && self.store.tag(s) == Some(tag) {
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

    /// Item `n` is no item, and its number goes to the next: the places
    /// that hold it are left empty. In a node this does not come about,
    /// as a failed item stops the mailbox for the boot (`bark_node::app`,
    /// `App::placed`); the mailbox does not rest its seals on that.
    pub(super) fn unplace(&mut self, n: u32) {
        for r in self.rounds.iter_mut().flatten() {
            for place in 1..=r.used {
                if r.number(place) == n {
                    r.places[usize::from(place) - 1] = [0; NUMBER_LEN];
                }
            }
        }
    }
}

#[cfg(test)]
impl<R: Ring> Mailbox<R> {
    /// Person `i`'s marked items, by the index.
    pub(crate) fn marked_count(&self, i: usize) -> usize {
        (1..=self.store.newest())
            .filter(|&n| self.is_marked(i, n))
            .count()
    }
}
