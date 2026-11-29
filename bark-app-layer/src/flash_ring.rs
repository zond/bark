//! The mailbox's [`Ring`] in a region of NOR flash (spec "Mailbox";
//! `bark-image/src/layout.rs`). Its items are sealed to the phone, so the
//! ring may lie on a chip anyone with a clip can read; the mailbox keys
//! stay inside the chip (`bark-link` `phones`).
//!
//! Writes and erases are queued as [`Op`]s for the driver, which on the
//! node does them between the radio's events (`bark-fw/src/mailbox.rs`);
//! reads see through the queue, so the mailbox never waits on a write. A
//! slot a power cut tore fails the mailbox's own check.

use crate::mailbox::{Ring, ARRIVAL_OPS, SLOTS_PER_PAGE, SLOT_LEN};

/// Bytes of an erase page: the nRF52840's (Product Specification, NVMC)
/// and the external flash's sector (ZD25WQ16B datasheet, "Sector Erase")
/// alike.
pub const PAGE_LEN: u32 = 4096;

/// Ops queued at most. What bounds the queue is the mailbox
/// ([`ARRIVAL_OPS`]): an item arrives only once the one before is on the
/// flash, and only while its erase and write are free; every mark, a
/// reply's or a confirmation's, is queued only while more than those two
/// are free. So at most `OPS - ARRIVAL_OPS` marks and one arrival's ops
/// are queued, and none is ever dropped; one that were would be counted
/// ([`FlashRing::lost`]). Six leaves four marks to go while the chip
/// erases a page.
pub const OPS: usize = 6;
const _: () = assert!(OPS > ARRIVAL_OPS);

/// Whether the flash took `op`, from what reads back after it at its
/// offset, as many bytes as it covers (a page for an erase): an erase
/// leaves every byte erased; a slot's write, written over an erased one,
/// its bytes exactly; a mark the bits it clears clear.
pub fn took(op: &Op, read: &[u8]) -> bool {
    match op {
        Op::Erase { .. } => read.len() == PAGE_LEN as usize && read.iter().all(|&b| b == 0xff),
        Op::Write { len, .. } if usize::from(*len) == SLOT_LEN => read == op.data(),
        Op::Write { .. } => read.len() == 1 && read[0] & !op.data()[0] == 0,
    }
}

/// A region's flash, read when asked; offsets from its start.
pub trait Region {
    /// Pages in the region.
    fn pages(&self) -> u32;
    /// The bytes at `offset`, into `out`.
    fn read(&self, offset: u32, out: &mut [u8]);
}

/// A write or an erase the driver is to do, at an offset in the ring's
/// region.
// Ops lie in a fixed queue whichever they are: an erase's room is a
// write's.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Erase the page at `offset`.
    Erase {
        /// The page's first byte.
        offset: u32,
    },
    /// Write `bytes[..len]` at `offset`: bytes erased since they were last
    /// written, or a mark, which only clears bits.
    Write {
        /// The first byte written.
        offset: u32,
        /// Bytes written.
        len: u16,
        /// What is written, its first `len` bytes.
        bytes: [u8; SLOT_LEN],
    },
}

impl Op {
    /// The bytes of a write.
    pub fn data(&self) -> &[u8] {
        match self {
            Op::Erase { .. } => &[],
            Op::Write { len, bytes, .. } => &bytes[..usize::from(*len)],
        }
    }
}

/// The ring in its region of flash, with the writes and erases not yet
/// done.
pub struct FlashRing<R: Region> {
    ring: R,
    ops: [Option<Op>; OPS],
    /// Ops that found the queue full and were dropped.
    lost: u32,
}

impl<R: Region> FlashRing<R> {
    /// The ring in `ring`.
    pub fn open(ring: R) -> FlashRing<R> {
        assert!(
            ring.pages() >= 2,
            "one page of the ring is erased to make room"
        );
        FlashRing {
            ring,
            ops: [None; OPS],
            lost: 0,
        }
    }

    /// The op to do next, the oldest queued.
    pub fn op(&self) -> Option<Op> {
        self.ops[0]
    }

    /// The op [`FlashRing::op`] gave is done.
    pub fn op_done(&mut self) {
        self.ops.rotate_left(1);
        self.ops[OPS - 1] = None;
    }

    /// The ops queued, oldest first.
    pub fn queued(&self) -> impl Iterator<Item = Op> + '_ {
        self.ops.iter().flatten().copied()
    }

    /// Whether every write and erase asked for is done.
    pub fn idle(&self) -> bool {
        self.ops[0].is_none()
    }

    /// Ops dropped for want of room: none, unless a driver lets them pile
    /// up.
    pub fn lost(&self) -> u32 {
        self.lost
    }

    /// Drop the writes queued within `len` bytes from `offset`, as for a
    /// page whose erase failed, which they are not to be written over.
    pub fn cancel(&mut self, offset: u32, len: u32) {
        let mut kept = [None; OPS];
        let ops = self.ops.iter().flatten().filter(|op| match **op {
            Op::Write { offset: o, .. } => !(offset..offset + len).contains(&o),
            Op::Erase { .. } => true,
        });
        for (k, op) in kept.iter_mut().zip(ops) {
            *k = Some(*op);
        }
        self.ops = kept;
    }

    fn push(&mut self, op: Op) {
        match self.ops.iter_mut().find(|o| o.is_none()) {
            Some(o) => *o = Some(op),
            None => self.lost += 1,
        }
    }

    fn slot_offset(slot: u32) -> u32 {
        PAGE_LEN * (slot / SLOTS_PER_PAGE) + (slot % SLOTS_PER_PAGE) * SLOT_LEN as u32
    }

    /// What is queued for the ring's bytes from `at`, in order, over what
    /// the flash holds in `out`.
    fn queued_over(&self, at: u32, out: &mut [u8]) {
        let end = at + out.len() as u32;
        for op in self.ops.iter().flatten() {
            match *op {
                Op::Erase { offset } if offset == at - at % PAGE_LEN => out.fill(0xff),
                Op::Write { offset, len, bytes } => {
                    for i in offset.max(at)..(offset + u32::from(len)).min(end) {
                        out[(i - at) as usize] &= bytes[(i - offset) as usize];
                    }
                }
                Op::Erase { .. } => {}
            }
        }
    }
}

impl<R: Region> Ring for FlashRing<R> {
    fn pages(&self) -> u32 {
        self.ring.pages()
    }

    fn read(&self, slot: u32, out: &mut [u8; SLOT_LEN]) {
        let at = Self::slot_offset(slot);
        self.ring.read(at, out);
        self.queued_over(at, out);
    }

    fn read_at(&self, slot: u32, at: usize, out: &mut [u8]) {
        let at = Self::slot_offset(slot) + at as u32;
        self.ring.read(at, out);
        self.queued_over(at, out);
    }

    fn write(&mut self, slot: u32, bytes: &[u8; SLOT_LEN]) {
        self.push(Op::Write {
            offset: Self::slot_offset(slot),
            len: SLOT_LEN as u16,
            bytes: *bytes,
        });
    }

    fn clear(&mut self, slot: u32, at: usize, bits: u8) {
        let mut bytes = [0xffu8; SLOT_LEN];
        bytes[0] = !bits;
        self.push(Op::Write {
            offset: Self::slot_offset(slot) + at as u32,
            len: 1,
            bytes,
        });
    }

    fn erase(&mut self, page: u32) {
        self.push(Op::Erase {
            offset: PAGE_LEN * page,
        });
    }

    fn pending(&self, slot: u32, at: usize) -> bool {
        let at = Self::slot_offset(slot) + at as u32;
        self.ops.iter().flatten().any(|op| match *op {
            Op::Write { offset, len, .. } => (offset..offset + u32::from(len)).contains(&at),
            Op::Erase { .. } => false,
        })
    }

    fn free(&self) -> usize {
        self.ops.iter().filter(|o| o.is_none()).count()
    }

    fn written(&self, slot: u32) -> bool {
        let at = Self::slot_offset(slot);
        !self.ops.iter().flatten().any(|op| match *op {
            Op::Erase { offset } => offset == at - at % PAGE_LEN,
            Op::Write { offset, len, .. } => offset == at && usize::from(len) == SLOT_LEN,
        })
    }
}
