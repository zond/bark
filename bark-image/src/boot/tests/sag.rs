//! A swap and a swap back through the driver whose chip sags without
//! losing its supply: in one read of the copy, one bit of the page comes
//! wrong while the chip answers throughout and keeps its write enable
//! latch, so that no check of the driver's sees it. The loader starts no
//! image that does not hash to its header: a swap that copied a page
//! wrongly is swapped back at once, and an image a swap back copied
//! wrongly is never started: the new image, which the swap back left
//! whole on the chip, is swapped in again and kept.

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
            super::start(&flash),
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

/// The swap back copies a page wrongly: the image back is never started,
/// and the new image, which the swap back left whole on the chip, is
/// swapped in again and kept, at that boot, for every page.
#[test]
fn a_swap_back_copied_wrongly_swaps_the_new_image_in_again() {
    let (a, b) = full();
    let start = before_the_swap_back(&a, &b);
    for sag in copies(&start) {
        let what = std::format!("a sag in operation {}", sag.0);
        let flash = internal(&start.internal);
        let (chip, boot, _) = boot_sagging(&flash, start.chip.clone(), Some(sag));
        assert_eq!(boot, Ok(Boot::KeptNew), "{what}");
        assert!(active_on(&flash, b.len()) == b, "{what}: not the new image");
        // Kept: no trial, and the version is not given up.
        assert_eq!(super::start(&flash), Ok(Started::Normal), "{what}");
        assert_eq!(
            boot_sagging(&flash, chip, None).1,
            Ok(Boot::Normal),
            "{what}"
        );
    }
}

/// A swap that copied the new image wrongly, then a swap back that
/// copies the previous one wrongly: the one dead end, as no whole image is
/// left, in the slot or on the chip. No boot starts anything, with the
/// chip or without it.
#[test]
fn a_bad_copy_then_a_bad_swap_back_starts_nothing() {
    let (a, b) = full();
    let start = before_the_swap_back(&a, &b);
    let sag = copies(&start)[100];
    let flash = internal(&start.internal);
    // The new image as a copy gone wrong leaves it in the slot.
    flip(&flash);
    let (chip, boot, _) = boot_sagging(&flash, start.chip.clone(), Some(sag));
    assert_eq!(boot, Ok(Boot::BackNotWhole));
    let mut page = [0u8; PAGE as usize];
    assert_eq!(
        prepare(&flash, None::<&External>, &mut page),
        Ok(Boot::BackNotWhole)
    );
    assert_eq!(boot_sagging(&flash, chip, None).1, Ok(Boot::BackNotWhole));
}

/// The boot that swaps back wrongly and swaps the new image in again, cut
/// at an operation of the internal flash, then booted with the power on
/// until a boot ends: every boot that ends starts an image that is whole,
/// the image it names, but where the cut falls in an erase of the state
/// page, which then reads as no swap asked for
/// (`docs/chip-silent-2026-12-15.md`, What is not covered).
#[test]
fn power_cuts_through_keeping_the_new_image() {
    let (a, b) = full();
    let start = before_the_swap_back(&a, &b);
    let sag = copies(&start)[100];
    let dry = internal(&start.internal);
    assert_eq!(
        boot_sagging(&dry, start.chip.clone(), Some(sag)).1,
        Ok(Boot::KeptNew)
    );
    let log = dry.lock(|f| f.borrow().power.borrow().log.clone());
    let mut windows = 0;
    for (k, done) in log.iter().enumerate() {
        let in_state = done.side == Side::Internal && done.page == STATE.start / PAGE;
        if !(in_state || k % 17 == 0) {
            continue;
        }
        let what = std::format!("cut at internal operation {k}, {done:?}");
        let flash = internal(&start.internal);
        let power = flash.lock(|f| f.borrow().power.clone());
        *power.borrow_mut() = Power {
            budget: Some(k),
            ..Power::default()
        };
        let (mut chip, boot, _) = boot_sagging(&flash, start.chip.clone(), Some(sag));
        assert!(boot.is_err(), "{what}: not cut");
        *power.borrow_mut() = Power::default();
        let mut last = None;
        for _ in 0..3 {
            let (c, boot, _) = boot_sagging(&flash, chip, None);
            chip = c;
            if let Ok(boot) = boot {
                last = Some(boot);
                break;
            }
        }
        let boot = last.unwrap_or_else(|| panic!("{what}: no boot ended"));
        let (old, new) = (
            active_on(&flash, a.len()) == a,
            active_on(&flash, b.len()) == b,
        );
        let whole = match boot {
            Boot::KeptNew | Boot::Trial => new,
            Boot::Reverted => old,
            Boot::Normal => old || new,
            other => panic!("{what}: {other:?}"),
        };
        if !whole {
            assert!(in_state, "{what}: {boot:?} not whole");
            windows += 1;
        }
    }
    assert!(windows <= 4, "{windows} cuts started an image not whole");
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
    // The new image, whole on the chip since the swap back, goes in again.
    let (_, boot, _) = boot_sagging(&flash, chip, None);
    assert_eq!(boot, Ok(Boot::KeptNew));
    assert!(active_on(&flash, b.len()) == b);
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
