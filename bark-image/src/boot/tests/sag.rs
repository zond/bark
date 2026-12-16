//! A swap and a swap back through the driver whose chip sags without
//! losing its supply: in one read of the copy, one bit of the page comes
//! wrong while the chip answers throughout, so that no check of the
//! driver's sees it. The loader starts no image that does not hash to its
//! header: a swap that copied a page wrongly is swapped back at once, and
//! an image a swap back copied wrongly is never started.

use super::silent::{active_on, internal, Start};
use super::*;
use crate::ext_flash::fake::Fake;
use crate::ext_flash::Chip;

/// Each operation of a boot: its kind and its bytes on the bus, from and
/// to.
type Ops = Vec<(Op, u64, u64)>;

/// The chip as the swap sees it, each operation noted, and a sag in the
/// operation numbered `sag.0`, after `sag.1` of its bytes.
struct Sagging {
    chip: Chip<Fake>,
    ops: Ops,
    sag: Option<(usize, u64)>,
}

impl Sagging {
    fn op<R>(&mut self, kind: Op, f: impl FnOnce(&mut Chip<Fake>) -> R) -> R {
        if let Some((k, after)) = self.sag {
            if k == self.ops.len() {
                self.chip.fake().sag = Some(after);
            }
        }
        let from = self.chip.fake().bytes;
        let r = f(&mut self.chip);
        self.ops.push((kind, from, self.chip.fake().bytes));
        r
    }
}

impl ErrorType for Sagging {
    type Error = ext_flash::Error;
}

impl ReadNorFlash for Sagging {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.op(Op::Read, |c| c.read(offset, bytes))
    }

    fn capacity(&self) -> usize {
        ext_flash::CAPACITY as usize
    }
}

impl NorFlash for Sagging {
    const WRITE_SIZE: usize = 1;
    const ERASE_SIZE: usize = ext_flash::SECTOR as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.op(Op::Erase, |c| c.erase(from, to))
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        self.op(Op::Write, |c| c.write(offset, bytes))
    }
}

/// One boot with the chip powered up afresh, a sag in it if given: what
/// it did, the chip after, and each operation's kind and bytes on the bus.
fn boot_sagging(
    internal: &Internal,
    mut fake: Fake,
    sag: Option<(usize, u64)>,
) -> (Fake, Result<Boot, FlashError>, Ops) {
    fake.restore();
    let mut chip = Chip::new(fake);
    chip.find().unwrap();
    let sagging = Mutex::new(RefCell::new(Sagging {
        chip,
        ops: Vec::new(),
        sag,
    }));
    let mut page = [0u8; PAGE as usize];
    let boot = prepare(internal, Some(&sagging), &mut page);
    let mut s = sagging.into_inner().into_inner();
    (s.chip.fake().clone(), boot, s.ops)
}

/// The board as the swap starts: `a` running, its header in the record as
/// `bark-fw/scripts/uf2.py --header` writes it, and `b` staged over it,
/// which keeps that header for the swap back.
fn before_the_swap(a: &[u8], b: &[u8]) -> Start {
    let board = board(a);
    let mut record = part(&board.internal, RECORD);
    record.write(HEADER_AT, &header_for(a, RUNNING)).unwrap();
    record.write(CHECKED_AT, &CHECKED.to_le_bytes()).unwrap();
    let chip = Mutex::new(RefCell::new(fake::chip()));
    stage_on(&board.internal, &chip, b).unwrap();
    let mut chip = chip.into_inner().into_inner();
    Start {
        internal: board.internal.lock(|f| f.borrow().bytes.clone()),
        chip: chip.fake().clone(),
    }
}

/// The board as the swap back starts: `b` swapped in and not confirmed.
fn before_the_swap_back(a: &[u8], b: &[u8]) -> Start {
    let start = before_the_swap(a, b);
    let flash = internal(&start.internal);
    let (chip, boot, _) = boot_sagging(&flash, start.chip, None);
    assert_eq!(boot, Ok(Boot::Trial));
    Start {
        internal: flash.lock(|f| f.borrow().bytes.clone()),
        chip,
    }
}

/// Images that fill the slot, so that every page the copy moves is one
/// the hash covers.
fn full() -> (Vec<u8>, Vec<u8>) {
    (image(1, ACTIVE.len as usize), image(2, ACTIVE.len as usize))
}

/// The reads of a boot from `start` that copy a page from the external
/// flash into the slot, each as (operation, bytes into it half way): the
/// reads after the first erase, as the check's reads all come before it.
fn copies(start: &Start) -> Vec<(usize, u64)> {
    let (_, _, ops) = boot_sagging(&internal(&start.internal), start.chip.clone(), None);
    let first_erase = ops.iter().position(|&(op, _, _)| op == Op::Erase).unwrap();
    let reads: Vec<_> = ops
        .iter()
        .enumerate()
        .skip(first_erase)
        .filter(|(_, &(op, _, _))| op == Op::Read)
        .map(|(k, &(_, from, to))| (k, (to - from) / 2))
        .collect();
    assert_eq!(reads.len(), (ACTIVE.len / PAGE) as usize);
    reads
}

#[test]
fn a_swap_that_copies_any_page_wrongly_never_starts_it() {
    let (a, b) = full();
    let start = before_the_swap(&a, &b);
    for sag in copies(&start) {
        let what = std::format!("a sag in operation {}", sag.0);
        let flash = internal(&start.internal);
        let (chip, boot, _) = boot_sagging(&flash, start.chip.clone(), Some(sag));
        assert_eq!(chip.cuts, start.chip.cuts, "{what}: the supply was cut");
        assert_eq!(boot, Ok(Boot::BadCopy), "{what}");
        assert!(
            active_on(&flash, a.len()) == a,
            "{what}: not the previous image"
        );
        assert_eq!(
            super::start(&flash, true),
            Ok(Started::Reverted {
                gave_up: Some(RUNNING + 1)
            }),
            "{what}"
        );
        assert_eq!(
            boot_sagging(&flash, chip, None).1,
            Ok(Boot::Normal),
            "{what}"
        );
    }
}

/// The swap back copies a page wrongly, for every page: the image back
/// is never started, at that boot or any after, with the chip or without
/// it. The node is left to a person.
#[test]
fn a_swap_back_copied_wrongly_starts_nothing() {
    let (a, b) = full();
    let start = before_the_swap_back(&a, &b);
    let mut page = [0u8; PAGE as usize];
    for sag in copies(&start) {
        let what = std::format!("a sag in operation {}", sag.0);
        let flash = internal(&start.internal);
        let (chip, boot, _) = boot_sagging(&flash, start.chip.clone(), Some(sag));
        assert_eq!(boot, Ok(Boot::BackNotWhole), "{what}");
        assert_eq!(
            boot_sagging(&flash, chip, None).1,
            Ok(Boot::BackNotWhole),
            "{what}"
        );
        assert_eq!(
            prepare(&flash, None::<&External>, &mut page),
            Ok(Boot::BackNotWhole),
            "{what}"
        );
    }
}

/// A boot after the swap back, before the image back has started, as
/// after a power cut: it is checked again, and starts if whole.
#[test]
fn an_image_swapped_back_is_checked_until_it_starts() {
    let (a, b) = full();
    let start = before_the_swap_back(&a, &b);
    let flash = internal(&start.internal);
    let (chip, boot, _) = boot_sagging(&flash, start.chip, None);
    assert_eq!(boot, Ok(Boot::Reverted));
    let (chip, boot, _) = boot_sagging(&flash, chip, None);
    assert_eq!(boot, Ok(Boot::Normal));
    flip(&flash);
    let mut page = [0u8; PAGE as usize];
    assert_eq!(
        prepare(&flash, None::<&External>, &mut page),
        Ok(Boot::BackNotWhole)
    );
    let (chip, boot, _) = boot_sagging(&flash, chip, None);
    assert_eq!(boot, Ok(Boot::BackNotWhole));
    // A misread, not the slot's bytes: the next boot starts it.
    flip(&flash);
    let (_, boot, _) = boot_sagging(&flash, chip, None);
    assert_eq!(boot, Ok(Boot::Normal));
    assert!(active_on(&flash, a.len()) == a);
}

/// A swap made whole by a boot cut before its check, the copy wrong: a
/// boot without the chip, which cannot swap back, starts nothing; one
/// with it swaps back.
#[test]
fn a_swap_never_checked_is_not_started_without_the_chip() {
    let (a, b) = full();
    let start = before_the_swap_back(&a, &b);
    let flash = internal(&start.internal);
    let mut page = [0u8; PAGE as usize];
    assert_eq!(
        prepare(&flash, None::<&External>, &mut page),
        Ok(Boot::NotBack)
    );
    flip(&flash);
    assert!(prepare(&flash, None::<&External>, &mut page).is_err());
    let (_, boot, _) = boot_sagging(&flash, start.chip, None);
    assert_eq!(boot, Ok(Boot::Reverted));
    assert!(active_on(&flash, a.len()) == a);
}

/// One bit of the slot's first byte flipped: a copy gone wrong.
fn flip(flash: &Internal) {
    flash.lock(|f| f.borrow_mut().bytes[ACTIVE.start as usize] ^= 1);
}
