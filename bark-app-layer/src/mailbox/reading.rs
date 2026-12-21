//! What a linked phone reads at the node: its searches, its
//! confirmations, and each person's count of unread items.

use bark_proto::WireId;

use super::{Mailbox, Ring, PEOPLE, SLOTS_PER_PAGE};
use crate::MAX_PAYLOAD;

/// Slots of the index a step of a search or a confirmation looks
/// through at most, a quarter of the node's ring: some 50 µs on the node,
/// so that with the one read of the flash it may add a step stays within
/// the bound on a stretch of work (`bark-fw/README.md`, "Work beside the
/// radio").
const LOOK: u32 = 256;

/// A person's unread items counted: those with their tag after the last
/// they confirmed, as far as `upto`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Unread {
    pub(super) count: u32,
    pub(super) upto: u32,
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

impl<R: Ring> Mailbox<R> {
    /// Every person's count of their unread items, once all are counted:
    /// a person whose record changed is counted again from the index, one
    /// a call, so that no call looks through the index more than once;
    /// none while one is still to count, or while a page is read again
    /// from the flash.
    pub fn counts(&self) -> Option<[u32; PEOPLE]> {
        if self.store.relearning() {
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

    /// The items of the page whose first slot `s` item `n` is to take,
    /// a lap before, leave each person's count.
    pub(super) fn uncount_page(&self, n: u32, s: u32) {
        for (p, u) in self.people.iter().zip(&self.unread) {
            let (Some(p), Some(mut c)) = (p, u.get()) else {
                continue;
            };
            for k in 0..SLOTS_PER_PAGE {
                let gone = (n + k).checked_sub(self.store.slots()).filter(|&m| m >= 1);
                let counted = gone.is_some_and(|m| m > p.read && m <= c.upto);
                if counted && p.tag.is_some() && self.store.tag(s + k) == p.tag {
                    c.count -= 1;
                }
            }
            u.set(Some(c));
        }
    }

    /// Person `i`'s items their phone has not confirmed, counted again from
    /// the index if their record changed ([`Mailbox::counts`] for the
    /// node's loop).
    pub fn unread_count(&self, i: usize) -> u32 {
        let Some((p, tag)) = self.people[i].and_then(|p| Some((p, p.tag?))) else {
            return 0;
        };
        let shown = self.store.shown();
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
        self.store.each_slot(from, to, |_, s| {
            c += u32::from(self.store.tag(s) == Some(tag));
            false
        });
        c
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
        let shown = self.store.shown();
        let from = s.next.max(self.store.lowest());
        let to = shown.min(from.saturating_add(LOOK - 1));
        let next = self
            .store
            .each_slot(from, to, |_, slot| self.store.tag(slot) == Some(s.tag));
        let Some(n) = next else {
            s.next = to.saturating_add(1);
            return match to >= shown {
                true => Step::Done(None),
                false => Step::Going,
            };
        };
        s.next = n + 1;
        if s.id.is_some_and(|id| self.store.id_of(n) != id) {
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
        (n > p.read && n <= self.store.shown()).then_some(Confirming {
            person: i,
            number,
            next: p.read + 1,
            upto: n,
            queued: None,
            failures: self.store.mark_failures(),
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
        let from = c.next.max(p.from + 1).max(self.store.lowest());
        let to = c.upto.min(from.saturating_add(LOOK - 1));
        let next = self.store.each_slot(from, to, |_, s| {
            self.store.held(s) && self.store.mark(s) & bit != 0
        });
        let Some(n) = next else {
            c.next = to.saturating_add(1);
            if to < c.upto {
                return Step::Going;
            }
            if c.queued.is_some_and(|s| self.store.mark_pending(s)) {
                return Step::Waiting;
            }
            // A mark the flash did not take is set again in the index.
            if c.failures != self.store.mark_failures() {
                c.failures = self.store.mark_failures();
                c.next = p.read + 1;
                return Step::Going;
            }
            return Step::Done(());
        };
        if !self.store.room_for_mark() {
            return Step::Waiting;
        }
        let s = self.store.slot_of(n);
        self.store.clear_mark(s, bit);
        c.queued = Some(s);
        c.next = n + 1;
        Step::Going
    }

    /// The person of `c` has its item and every one of theirs before it,
    /// their bits of them cleared ([`Mailbox::clear`]): their last
    /// confirmed moves to it, for their record to keep. Whether it moved.
    pub fn confirm_read(&mut self, c: Confirming) -> bool {
        let queued = c.queued.is_some_and(|s| self.store.mark_pending(s));
        if c.next <= c.upto || queued || c.failures != self.store.mark_failures() {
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
}
