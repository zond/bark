//! The ring's store: the slot's layout, the index of the slots kept in
//! RAM, and what the mailbox does when the flash does not take a write.

use bark_proto::ids::fnv1a;
use bark_proto::WireId;

use super::Mailbox;
use crate::flash_ring::{FlashRing, Op, Region, PAGE_LEN};
use crate::seal;
use crate::{be, MAX_PAYLOAD};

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
pub(super) const CHECK_AT: usize = SLOT_LEN - 4;
/// Where a slot's payload starts: after its number (3) and length (1).
pub(super) const PAYLOAD_AT: usize = NUMBER_LEN + 1;
/// Where a slot's message ID sits: the four bytes before the check.
pub(super) const ID_AT: usize = CHECK_AT - 4;
/// The slot's mark: a bit for each person, set while the item is theirs
/// and not yet known to have reached them, and erased, all set, until the
/// slot is written. A bit is cleared without an erase, so that the item
/// stays.
pub(crate) const MARK_AT: usize = ID_AT - 1;
const _: () = assert!(PAYLOAD_AT + MAX_PAYLOAD <= MARK_AT);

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
/// is on the flash (`bark-fw/src/node.rs`, `placed`), so these are always
/// free for it and no op is dropped.
pub const ARRIVAL_OPS: usize = 2;

/// A slot's check, its mark read as erased.
pub(super) fn slot_check(b: &[u8; SLOT_LEN]) -> u32 {
    fnv1a(&[&b[..MARK_AT], &[0xff], &b[MARK_AT + 1..CHECK_AT]])
}

/// The number and the payload's length in the slot `b`, if it holds a
/// whole item.
pub(super) fn whole(b: &[u8; SLOT_LEN]) -> Option<(u32, usize)> {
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
pub(super) struct Index {
    held: [u32; MAX_SLOTS / 32],
    tagged: [u32; MAX_SLOTS / 32],
    tag: [u8; MAX_SLOTS],
    pub(super) mark: [u8; MAX_SLOTS],
}

impl Index {
    pub(super) const EMPTY: Index = Index {
        held: [0; MAX_SLOTS / 32],
        tagged: [0; MAX_SLOTS / 32],
        tag: [0; MAX_SLOTS],
        mark: [0; MAX_SLOTS],
    };

    pub(super) fn bit(bits: &[u32], s: u32) -> bool {
        bits[s as usize / 32] & 1 << (s % 32) != 0
    }

    pub(super) fn put(bits: &mut [u32], s: u32, on: bool) {
        let b = 1 << (s % 32);
        match on {
            true => bits[s as usize / 32] |= b,
            false => bits[s as usize / 32] &= !b,
        }
    }

    /// Slot `s` holds the whole slot `b`, or with none no item.
    pub(super) fn keep(&mut self, s: u32, b: Option<&[u8; SLOT_LEN]>) {
        let len = b.map_or(0, |b| usize::from(b[NUMBER_LEN]));
        Self::put(&mut self.held, s, b.is_some());
        Self::put(&mut self.tagged, s, len > seal::RECIPIENT_AT);
        if let Some(b) = b {
            self.tag[s as usize] = b[PAYLOAD_AT + seal::RECIPIENT_AT];
            self.mark[s as usize] = b[MARK_AT];
        }
    }

    pub(super) fn held(&self, s: u32) -> bool {
        Self::bit(&self.held, s)
    }

    /// The recipient tag of the item in slot `s`, if it holds one with a
    /// tag.
    pub(super) fn tag(&self, s: u32) -> Option<u8> {
        Self::bit(&self.tagged, s).then_some(self.tag[s as usize])
    }
}

impl<R: Ring> Mailbox<R> {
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

    /// `f` with each item's number and slot from `from` to `to` that the
    /// ring can hold, oldest first, until it says to stop; the number it
    /// stopped at.
    pub(super) fn each_slot(
        &self,
        from: u32,
        to: u32,
        mut f: impl FnMut(u32, u32) -> bool,
    ) -> Option<u32> {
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
    pub(super) fn shown(&self) -> u32 {
        let mut n = self.newest;
        while n >= self.lowest() && n > 0 && !self.ring.written(self.slot_of(n)) {
            n -= 1;
        }
        n
    }

    /// The message ID item `n` arrived with, read from its slot alone.
    pub(super) fn id_of(&self, n: u32) -> WireId {
        let mut b = [0u8; 4];
        self.ring.read_at(self.slot_of(n), ID_AT, &mut b);
        WireId(u32::from_be_bytes(b))
    }

    pub(super) fn slots(&self) -> u32 {
        self.ring.pages() * SLOTS_PER_PAGE
    }

    pub(super) fn slot_of(&self, n: u32) -> u32 {
        (n - 1) % self.slots()
    }

    /// The lowest number the ring can still hold.
    pub(super) fn lowest(&self) -> u32 {
        self.newest.saturating_sub(self.slots() - 1).max(1)
    }

    /// Asks the flash to clear the marks the index has cleared alone, as
    /// many as the ring's queue has room for beside an arrival's ops.
    pub(super) fn write_marks(&mut self) {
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

    /// Erase the page whose first slot `s` item `n` is to take: the items
    /// it held, a lap before, leave the index and each person's count.
    pub(super) fn forget_page(&mut self, n: u32, s: u32) {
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
}

#[cfg(test)]
impl<R: Ring> Mailbox<R> {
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
