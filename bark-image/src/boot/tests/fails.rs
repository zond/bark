//! An external flash that answers its identity and then fails, and a
//! misread of the internal flash: a chip that fails before the swap's
//! first copy is marked done cancels the swap and the running image
//! boots; one that fails before the swap back's boots the new image again
//! on trial, as without the chip; one that fails between stops the swap at
//! every boot, each boot erasing at most a page of each flash; and a
//! misread of an image swapped back passes at the next boot.

use super::*;

/// The external flash, its operations counted from the boot's start, and
/// failing from operation `from` on, or in that one only if `once`; only
/// its reads if `reads`.
struct Failing {
    inner: RamFlash<1>,
    ops: usize,
    from: usize,
    once: bool,
    reads: bool,
}

impl Failing {
    fn fails(&mut self, read: bool) -> bool {
        let k = self.ops;
        self.ops += 1;
        (read || !self.reads) && (k == self.from || (k > self.from && !self.once))
    }
}

impl ErrorType for Failing {
    type Error = Cut;
}

impl ReadNorFlash for Failing {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Cut> {
        match self.fails(true) {
            true => Err(Cut),
            false => self.inner.read(offset, bytes),
        }
    }

    fn capacity(&self) -> usize {
        self.inner.capacity()
    }
}

impl NorFlash for Failing {
    const WRITE_SIZE: usize = 1;
    const ERASE_SIZE: usize = PAGE as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Cut> {
        match self.fails(false) {
            true => Err(Cut),
            false => self.inner.erase(from, to),
        }
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Cut> {
        match self.fails(false) {
            true => Err(Cut),
            false => self.inner.write(offset, data),
        }
    }
}

/// One boot with the external flash failing as [`Failing`] says.
fn boot_failing(
    internal: &Internal,
    external: RamFlash<1>,
    from: usize,
    once: bool,
    reads: bool,
) -> (RamFlash<1>, Result<Boot, FlashError>) {
    let failing = Mutex::new(RefCell::new(Failing {
        inner: external,
        ops: 0,
        from,
        once,
        reads,
    }));
    let mut page = [0u8; PAGE as usize];
    let boot = prepare(internal, Some(&failing), &mut page);
    (failing.into_inner().into_inner().inner, boot)
}

/// Every operation on the external flash, from the check's first read to
/// the last before the swap's first copy is marked done, failing for good
/// or once: the swap is cancelled, the running image boots as it was, and
/// the next boot, the chip whole again, swaps nothing.
#[test]
fn a_chip_that_fails_before_the_first_copy_cancels_the_swap() {
    let (a, b) = (a(), b());
    let reads = b.len().div_ceil(PAGE as usize);
    for once in [false, true] {
        let mut from = 0;
        loop {
            let what = std::format!("operation {from} failing, once {once}");
            let Board {
                internal,
                external,
                power: _power,
            } = board(&a);
            stage_on(&internal, &external, &b).unwrap();
            let external = external.into_inner().into_inner();
            let (external, boot) = boot_failing(&internal, external, from, once, false);
            if progress_done(&internal, 0).unwrap() {
                assert!(boot.is_err(), "{what}: {boot:?}");
                break;
            }
            assert_eq!(boot, Ok(Boot::Refused(Refusal::Chip)), "{what}");
            let at = ACTIVE.start as usize;
            let slot = internal.lock(|f| f.borrow().bytes[at..at + a.len()].to_vec());
            assert!(slot == a, "{what}: the slot changed");
            assert!(
                matches!(
                    start(&internal, true),
                    Ok(Started::Refused { .. } | Started::Normal)
                ),
                "{what}"
            );
            let (_, boot) = boot_failing(&internal, external, usize::MAX, false, false);
            assert_eq!(boot, Ok(Boot::Normal), "{what}");
            from += 1;
        }
        // The check's reads, then the first copy's erase and write.
        assert_eq!(from, reads + 2, "once {once}");
    }
}

/// A chip whose reads fail for good from a boot that finds the swap under
/// way: every boot fails, and erases at most one page of the slot and one
/// sector of the chip, the copy it begins again.
#[test]
fn a_swap_under_way_with_reads_failing_erases_a_page_a_boot() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    power(&board, Some(3 * 10 + 1));
    assert!(boot(&board).is_err());
    power(&board, None);
    let Board {
        internal,
        external,
        power: supply,
    } = board;
    let mut external = external.into_inner().into_inner();
    for n in 0..4 {
        let before = supply.borrow().log.len();
        let (e, boot) = boot_failing(&internal, external, 0, false, true);
        external = e;
        assert!(boot.is_err(), "boot {n}");
        let log = supply.borrow().log[before..].to_vec();
        for side in [Side::Internal, Side::External] {
            let erases = log
                .iter()
                .filter(|d| d.side == side && d.op == Op::Erase)
                .count();
            assert!(erases <= 1, "boot {n}: {erases} erases on {side:?}");
        }
    }
}

/// A chip that fails for good as the swap back begins, a trial having
/// failed: the new image, whole in the slot, boots again on trial, as a
/// boot without the chip boots it.
#[test]
fn a_chip_that_fails_before_the_swap_back_boots_the_new_image_again() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    let Board {
        internal,
        external,
        power: _power,
    } = board;
    let mut external = external.into_inner().into_inner();
    for _ in 0..2 {
        let (e, boot) = boot_failing(&internal, external, 0, false, false);
        external = e;
        assert_eq!(boot, Ok(Boot::NotBack));
        let at = ACTIVE.start as usize;
        let slot = internal.lock(|f| f.borrow().bytes[at..at + b.len()].to_vec());
        assert!(slot == b, "not the new image");
    }
    // The chip whole again, the swap back runs.
    let (_, boot) = boot_failing(&internal, external, usize::MAX, false, false);
    assert_eq!(boot, Ok(Boot::Reverted));
}

/// Internal flash whose `flip`th read of [`ACTIVE`], counted from 0,
/// comes back with one bit wrong.
struct Flaky {
    inner: RamFlash<4>,
    reads: usize,
    flip: Option<usize>,
}

impl ErrorType for Flaky {
    type Error = Cut;
}

impl ReadNorFlash for Flaky {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Cut> {
        self.inner.read(offset, bytes)?;
        if (ACTIVE.start..ACTIVE.end()).contains(&offset) {
            if self.flip == Some(self.reads) {
                bytes[0] ^= 1;
            }
            self.reads += 1;
        }
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.inner.capacity()
    }
}

impl NorFlash for Flaky {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = PAGE as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Cut> {
        self.inner.erase(from, to)
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Cut> {
        self.inner.write(offset, data)
    }
}

/// A swap back of an image that failed its trial, copied right, then one
/// bit misread as the image back is hashed: that boot starts nothing,
/// the next starts the image back, and the one that failed is given up.
#[test]
fn a_misread_of_the_image_back_passes_at_the_next_boot() {
    let (a, b) = (a(), b());
    let board = board(&a);
    let mut record = part(&board.internal, RECORD);
    record.write(HEADER_AT, &header_for(&a, RUNNING)).unwrap();
    record.write(CHECKED_AT, &CHECKED.to_le_bytes()).unwrap();
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    let Board {
        internal,
        external,
        power: _power,
    } = board;
    // The swap back reads each page of the slot once, out to the chip;
    // the hash after it reads the slot from its first page.
    let flaky = Mutex::new(RefCell::new(Flaky {
        inner: internal.into_inner().into_inner(),
        reads: 0,
        flip: Some((ACTIVE.len / PAGE) as usize),
    }));
    let mut page = [0u8; PAGE as usize];
    assert_eq!(
        prepare(&flaky, Some(&external), &mut page),
        Ok(Boot::BackNotWhole)
    );
    let internal = Mutex::new(RefCell::new(flaky.into_inner().into_inner().inner));
    let at = ACTIVE.start as usize;
    let slot = internal.lock(|f| f.borrow().bytes[at..at + a.len()].to_vec());
    assert!(slot == a, "the swap back copied wrongly");
    assert_eq!(
        prepare(&internal, Some(&external), &mut page),
        Ok(Boot::Normal)
    );
    assert_eq!(
        start(&internal, true),
        Ok(Started::Reverted {
            gave_up: Some(RUNNING + 1)
        })
    );
    assert_eq!(
        prepare(&internal, Some(&external), &mut page),
        Ok(Boot::Normal)
    );
}

/// A refusal after the check, the chip failing in the first copy, reaches
/// the image at its start, once: the loader counted its pass.
#[test]
fn a_refusal_after_the_check_is_told_at_the_start() {
    let (a, b) = (a(), b());
    let reads = b.len().div_ceil(PAGE as usize);
    let Board {
        internal,
        external,
        power: _power,
    } = board(&a);
    stage_on(&internal, &external, &b).unwrap();
    let external = external.into_inner().into_inner();
    let (_, boot) = boot_failing(&internal, external, reads, false, false);
    assert_eq!(boot, Ok(Boot::Refused(Refusal::Chip)));
    assert_eq!(
        start(&internal, true),
        Ok(Started::Refused { checked: true })
    );
    assert_eq!(start(&internal, false), Ok(Started::Normal));
}

/// A staged record a reset kept from the loader is told as never offered.
#[test]
fn a_record_never_offered_is_told_so() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    // The swap's request undone, as a reset before it leaves the page.
    board.internal.lock(|f| {
        let at = STATE.start as usize;
        f.borrow_mut().bytes[at..at + PAGE as usize].fill(0xff)
    });
    assert_eq!(start(&board.internal, false), Ok(Started::Unoffered));
}

/// A refusal after the check cut after its strike, before the state page
/// is marked: the next boot, the chip whole, refuses the struck header
/// rather than swap towards it, and the slot is never touched.
#[test]
fn a_struck_header_under_the_check_is_refused() {
    let (a, b) = (a(), b());
    let reads = b.len().div_ceil(PAGE as usize);
    let mut cut = 0;
    for budget in 0..6 {
        let what = std::format!("cut at internal operation {budget}");
        let Board {
            internal,
            external,
            power,
        } = board(&a);
        stage_on(&internal, &external, &b).unwrap();
        power.borrow_mut().budget = Some(budget);
        let external = external.into_inner().into_inner();
        let (external, _) = boot_failing(&internal, external, reads, false, false);
        // Cut after the strike, before the state page read as no swap.
        let dead = power.borrow().dead;
        *power.borrow_mut() = Power::default();
        let between = dead
            && staged_header(&internal).unwrap().is_err()
            && state(&internal) == Ok(State::Swap);
        let (_, boot) = boot_failing(&internal, external, usize::MAX, false, false);
        if !between {
            continue;
        }
        cut += 1;
        assert!(
            matches!(boot, Ok(Boot::Refused(Refusal::Header(_)))),
            "{what}: {boot:?}"
        );
        let erased = power
            .borrow()
            .log
            .iter()
            .filter(|d| {
                d.side == Side::Internal && d.op == Op::Erase && d.page != STATE.start / PAGE
            })
            .count();
        assert_eq!(erased, 0, "{what}: the slot was touched");
        let at = ACTIVE.start as usize;
        let slot = internal.lock(|f| f.borrow().bytes[at..at + a.len()].to_vec());
        assert!(slot == a, "{what}");
        assert_eq!(
            start(&internal, true),
            Ok(Started::Refused { checked: true })
        );
    }
    assert!(cut > 0, "no cut fell between the strike and the mark");
}

/// The swap whole, the new image on trial, and the chip failing the swap
/// back's first operation at every boot after: each boot starts the new
/// image again on trial and writes nothing to the internal flash.
#[test]
fn a_chip_dead_after_the_swap_starts_the_new_image_on_trial_for_good() {
    let (a, b) = (a(), b());
    let Board {
        internal,
        external,
        power: _power,
    } = board(&a);
    stage_on(&internal, &external, &b).unwrap();
    let mut page = [0u8; PAGE as usize];
    assert_eq!(
        prepare(&internal, Some(&external), &mut page),
        Ok(Boot::Trial)
    );
    let before = internal.lock(|f| f.borrow().bytes.clone());
    let mut external = external.into_inner().into_inner();
    for cycle in 0..4 {
        let (back, boot) = boot_failing(&internal, external, 0, false, false);
        external = back;
        assert_eq!(boot, Ok(Boot::NotBack), "cycle {cycle}");
    }
    assert!(internal.lock(|f| f.borrow().bytes == before));
}
