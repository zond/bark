//! A swap and a swap back through the driver whose chip stops answering
//! part way: its supply cut at the start of each operation on the staged
//! slot, or half way through its bytes on the bus, DO then read low, as
//! the board's pull-down leaves it, or high; and the chip back some bytes
//! later in the same operation, at the next boot, or gone until a later
//! one. No boot takes the silent
//! chip's zeros or ones for an image: whatever it boots is whole and the
//! one it names, and once the chip answers again the swap ends with each
//! image whole where it belongs, but where a read garbled by a chip back
//! before its end gave up the new image or left the slot to a person
//! ([`garbled`]).

use super::*;
use crate::boot::cut::{prepare_railed, recorded, Op, Plan, Railed, Stop, Supply, RAIL_OFF_MS};
use crate::ext_flash::fake::Fake;
use crate::ext_flash::{Bus as _, Chip};

/// Where in its operation the supply is cut.
#[derive(Clone, Copy, Debug)]
enum When {
    /// At its first byte on the bus.
    Start,
    /// Half way through its bytes on the bus.
    Half,
}

/// How long the chip stays silent.
#[derive(Clone, Copy, Debug)]
enum Gone {
    /// For this many bytes on the bus, then back in the same boot: a dip
    /// within a command, whose end the chip answers again.
    Briefly(u64),
    /// Until the reset that follows: the loader's rail falls with it and
    /// comes up again at the next boot.
    ThisBoot,
    /// For two more boots, which do not find it, then back.
    TwoBoots,
}

/// The chip as the swap sees it, its operations counted, and the supply
/// cut in one of them.
struct Watched {
    chip: Chip<Fake>,
    ops: u32,
    /// The operation to cut in, after how many of its bytes, and for how
    /// many bytes if not until the reset.
    cut: Option<(u32, u64, Option<u64>)>,
    /// Each operation's bytes on the bus, from and to.
    spans: Vec<(u64, u64)>,
}

impl Watched {
    fn op<R>(&mut self, f: impl FnOnce(&mut Chip<Fake>) -> R) -> R {
        if let Some((k, after, back)) = self.cut {
            if k == self.ops {
                self.chip.fake().fuse = Some(after);
                self.chip.fake().back = back;
            }
        }
        self.ops += 1;
        let from = self.chip.fake().bytes;
        let r = f(&mut self.chip);
        self.spans.push((from, self.chip.fake().bytes));
        r
    }
}

impl ErrorType for Watched {
    type Error = ext_flash::Error;
}

impl ReadNorFlash for Watched {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.op(|c| c.read(offset, bytes))
    }

    fn capacity(&self) -> usize {
        ext_flash::CAPACITY as usize
    }
}

impl NorFlash for Watched {
    const WRITE_SIZE: usize = 1;
    const ERASE_SIZE: usize = ext_flash::SECTOR as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.op(|c| c.erase(from, to))
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        self.op(|c| c.write(offset, bytes))
    }
}

/// A board as a phase starts: its internal flash, and the chip, powered
/// down between boots, with what it holds.
#[derive(Clone)]
pub(super) struct Start {
    pub(super) internal: Vec<u8>,
    pub(super) chip: Fake,
}

/// The board's internal flash from `bytes`.
pub(super) fn internal(bytes: &[u8]) -> Internal {
    let mut f = RamFlash::new(0, Side::Internal, &Rc::new(Cell::new(Power::default())));
    f.bytes = bytes.to_vec();
    Mutex::new(RefCell::new(f))
}

/// One boot as the loader makes it: the rail up, which powers the chip
/// up afresh unless it is gone, the chip asked for its identity, and the
/// boot prepared with it if it answered, the supply cut in operation
/// `cut`'s bytes if given. Returns the chip, what the boot did and each
/// operation's bytes.
fn boot_on(
    internal: &Internal,
    mut fake: Fake,
    cut: Option<(u32, u64, Option<u64>)>,
) -> (Fake, Result<Boot, FlashError>, Vec<(u64, u64)>) {
    let gone = fake.absent;
    if !gone {
        fake.restore();
    }
    let mut chip = Chip::new(fake);
    let found = chip.find().is_ok();
    let watched = Mutex::new(RefCell::new(Watched {
        chip,
        ops: 0,
        cut,
        spans: Vec::new(),
    }));
    let mut page = [0u8; PAGE as usize];
    let boot = prepare(internal, found.then_some(&watched), &mut page);
    let mut w = watched.into_inner().into_inner();
    let mut fake = w.chip.fake().clone();
    fake.fuse = None;
    (fake, boot, w.spans)
}

pub(super) fn active_on(internal: &Internal, len: usize) -> Vec<u8> {
    internal.lock(|f| {
        let at = ACTIVE.start as usize;
        f.borrow().bytes[at..at + len].to_vec()
    })
}

/// The images of a phase: `from` running as it starts, `to` the one it
/// puts in place, and where the staged slot keeps `from` once it ends.
struct Images<'a> {
    from: &'a [u8],
    to: &'a [u8],
    from_kept_at: u32,
}

/// What a boot that ended may boot is whole, and the image its result
/// names: the one put in place on trial or kept on trial, the running one
/// when it refused or swapped back.
fn boots_whole(internal: &Internal, boot: Boot, a: &[u8], b: &[u8], what: &str) {
    let expected = match boot {
        Boot::Trial | Boot::NotBack | Boot::KeptNew => b,
        Boot::Reverted | Boot::BadCopy | Boot::Refused(_) | Boot::Normal => a,
        // Nothing boots.
        Boot::BackNotWhole => return,
    };
    assert!(
        active_on(internal, expected.len()) == expected,
        "{what}: {boot:?} with the wrong image in place"
    );
}

/// What a read leaves whose bytes a chip back before its end garbled,
/// which its identity after does not catch: in the swap, the image refused
/// at its check, or given up as the swap's hash finds its copy wrong; in
/// the swap back, a slot that hashes to no image, left to a person.
fn garbled(back: bool, boot: Boot) -> bool {
    match back {
        false => matches!(boot, Boot::Refused(Refusal::Hash) | Boot::BadCopy),
        true => boot == Boot::BackNotWhole,
    }
}

/// Cut the chip's supply in every operation of the phase that starts
/// from `start`, at `when`, gone for `gone` with DO reading `floating`;
/// after each, boot until the phase ends, and check every boot and the
/// end. `a` is the image the swap replaces, `b` the staged one; the phase
/// is the swap if `back` is false, else the swap back.
fn everywhere(start: &Start, back: bool, a: &[u8], b: &[u8], when: When, gone: Gone, floating: u8) {
    let images = match back {
        false => Images {
            from: a,
            to: b,
            from_kept_at: DFU.start + PAGE,
        },
        true => Images {
            from: b,
            to: a,
            from_kept_at: DFU.start,
        },
    };
    let done = match back {
        false => Boot::Trial,
        true => Boot::Reverted,
    };
    let dry = internal(&start.internal);
    let (_, whole, spans) = boot_on(&dry, start.chip.clone(), None);
    assert_eq!(whole, Ok(done));
    // An erase, a write and a read of each page, and the hash's reads.
    assert!(spans.len() >= 3 * (ACTIVE.len / PAGE) as usize);
    for (k, &(from, to)) in spans.iter().enumerate() {
        let what = std::format!("{when:?} in operation {k}, {gone:?}, DO {floating:#04x}");
        let after = match when {
            When::Start => 0,
            When::Half => (to - from) / 2,
        };
        let flash = internal(&start.internal);
        let mut chip = start.chip.clone();
        chip.floating = floating;
        // Each boot that ends boots a whole image, the one it names.
        let checked = |boot: Result<Boot, FlashError>| {
            if let Ok(boot) = boot {
                boots_whole(&flash, boot, a, b, &what);
            }
            boot
        };
        let briefly = match gone {
            Gone::Briefly(n) => Some(n),
            _ => None,
        };
        let (mut chip, boot, _) = boot_on(&flash, chip, Some((k as u32, after, briefly)));
        assert_eq!(
            chip.cuts,
            start.chip.cuts + 1,
            "{what}: the chip was not cut"
        );
        let mut boots = std::vec![checked(boot)];
        if let Gone::TwoBoots = gone {
            for _ in 0..2 {
                let (c, boot, _) = boot_on(&flash, chip, None);
                chip = c;
                boots.push(checked(boot));
            }
        }
        // Boots with the chip back, until one ends the phase; a chip back
        // within the boot may have let it end already.
        chip.absent = false;
        // A boot that started the new image again on trial, the chip
        // failing as the swap back began, did not.
        let ended = briefly.is_some() && matches!(boots[0], Ok(b) if b != Boot::NotBack);
        for _ in 0..3 * usize::from(!ended) {
            let (c, boot, _) = boot_on(&flash, chip, None);
            chip = c;
            boots.push(checked(boot));
            if boot.is_ok() {
                break;
            }
        }
        if let Some(&Ok(last)) = boots
            .last()
            .filter(|b| matches!(b, Ok(g) if garbled(back, *g)))
        {
            assert!(briefly.is_some(), "{what}: {boots:?}");
            if last == Boot::BackNotWhole {
                // The next boot hashes the slot again, and finds it so.
                let (_, again, _) = boot_on(&flash, chip, None);
                assert_eq!(again, Ok(Boot::BackNotWhole), "{what}");
            }
            continue;
        }
        // A swap the chip failed in before its first copy was marked done
        // is cancelled: the running image stays as it was.
        if !back && boots.contains(&Ok(Boot::Refused(Refusal::Chip))) {
            assert!(
                matches!(boots.last(), Some(Ok(Boot::Refused(_) | Boot::Normal))),
                "{what}: {boots:?}"
            );
            assert_eq!(active_on(&flash, a.len()), a, "{what}");
            continue;
        }
        assert_eq!(boots.last(), Some(&Ok(done)), "{what}: {boots:?}");
        assert_eq!(active_on(&flash, images.to.len()), images.to, "{what}");
        let at = images.from_kept_at as usize;
        assert_eq!(
            &chip.mem[at..at + images.from.len()],
            images.from,
            "{what}: the image swapped out"
        );
    }
}

/// The board as the swap starts, `b` staged over `a`, whose header the
/// record keeps, so that the swap back is checked against it.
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
    let (chip, boot, _) = boot_on(&flash, start.chip, None);
    assert_eq!(boot, Ok(Boot::Trial));
    Start {
        internal: flash.lock(|f| f.borrow().bytes.clone()),
        chip,
    }
}

/// [`everywhere`] in the swap, or in the swap back if `back`, DO read low
/// and high.
fn both_levels(back: bool, when: When, gone: Gone) {
    let (a, b) = (a(), b());
    let start = match back {
        false => before_the_swap(&a, &b),
        true => before_the_swap_back(&a, &b),
    };
    for floating in [0x00, 0xff] {
        everywhere(&start, back, &a, &b, when, gone, floating);
    }
}

// Twelve tests, not one, so that they run side by side: each copies the
// slot over a thousand times through the fake bus.

/// A dip of 64 bytes on the bus: within a page's read, long before its
/// end, and the chip ready again well before the read ends.
const DIP: Gone = Gone::Briefly(64);

#[test]
fn a_swap_dipped_at_an_operations_start() {
    both_levels(false, When::Start, DIP);
}

#[test]
fn a_swap_dipped_half_way_through_an_operation() {
    both_levels(false, When::Half, DIP);
}

#[test]
fn a_swap_back_dipped_at_an_operations_start() {
    both_levels(true, When::Start, DIP);
}

#[test]
fn a_swap_back_dipped_half_way_through_an_operation() {
    both_levels(true, When::Half, DIP);
}

#[test]
fn a_swap_cut_at_an_operations_start_for_a_boot() {
    both_levels(false, When::Start, Gone::ThisBoot);
}

#[test]
fn a_swap_cut_half_way_through_an_operation_for_a_boot() {
    both_levels(false, When::Half, Gone::ThisBoot);
}

#[test]
fn a_swap_cut_at_an_operations_start_for_boots() {
    both_levels(false, When::Start, Gone::TwoBoots);
}

#[test]
fn a_swap_cut_half_way_through_an_operation_for_boots() {
    both_levels(false, When::Half, Gone::TwoBoots);
}

#[test]
fn a_swap_back_cut_at_an_operations_start_for_a_boot() {
    both_levels(true, When::Start, Gone::ThisBoot);
}

#[test]
fn a_swap_back_cut_half_way_through_an_operation_for_a_boot() {
    both_levels(true, When::Half, Gone::ThisBoot);
}

#[test]
fn a_swap_back_cut_at_an_operations_start_for_boots() {
    both_levels(true, When::Start, Gone::TwoBoots);
}

#[test]
fn a_swap_back_cut_half_way_through_an_operation_for_boots() {
    both_levels(true, When::Half, Gone::TwoBoots);
}

/// The fake chip's supply under a bench loader that drops its rail: cut
/// with it, or, where the rail holds up longer than the drop, as the
/// chip's few microamperes leave it, powered throughout.
struct FakeSupply {
    holds: bool,
}

impl Supply<Fake> for FakeSupply {
    fn off(&mut self, chip: &mut Fake) {
        if !self.holds {
            chip.cut();
        }
    }

    fn on(&mut self, chip: &mut Fake) {
        if !self.holds {
            chip.restore();
        }
        chip.delay_us(ext_flash::RAIL_SETTLE_US);
    }
}

/// One boot of a loader that drops the rail, its plan from `draw`, the
/// rail holding up if `holds`: what it did, and the chip after it. The
/// reset lets CS# go high, and powers the chip down unless the rail holds.
fn boot_railed(
    internal: &Internal,
    mut fake: Fake,
    draw: u32,
    holds: bool,
) -> (Fake, Result<Boot, FlashError>) {
    if !holds || fake.absent {
        fake.restore();
    }
    let plan = Plan::rail(draw);
    let mut chip = Chip::new(Railed::new(fake, FakeSupply { holds }, &plan));
    let found = chip.find().is_ok();
    let chip = Mutex::new(RefCell::new(chip));
    let mut page = [0u8; PAGE as usize];
    let boot = prepare_railed(internal, found.then_some(&chip), &mut page, &plan);
    let (mut fake, _) = chip.into_inner().into_inner().into_bus().into_inner();
    fake.deselect();
    (fake, boot)
}

/// The bench loader's dropped rail, on the fake chip, at moments drawn
/// as it draws them, until the reset and for each while: each phase ends
/// as it should, the rail dropped where the record says, and no boot
/// boots a wrong image.
#[test]
fn a_dropped_rail_never_lets_a_wrong_image_boot() {
    let (a, b) = (a(), b());
    let mut x = 0x2545_f491_u32;
    let mut draw = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    // Falls until the reset, and for each while; and falls inside a read.
    let mut fell = [0usize; 1 + RAIL_OFF_MS.len()];
    let mut in_reads = 0;
    for back in [false, true] {
        let start = match back {
            false => before_the_swap(&a, &b),
            true => before_the_swap_back(&a, &b),
        };
        let done = match back {
            false => Boot::Trial,
            true => Boot::Reverted,
        };
        for round in 0..60 {
            let flash = internal(&start.internal);
            let mut chip = start.chip.clone();
            let mut last = None;
            for _ in 0..4 {
                let d = draw();
                let (c, boot) = boot_railed(&flash, chip, d, false);
                chip = c;
                let what = std::format!("back {back}, round {round}, draw {d:#x}");
                if let Ok(boot) = boot {
                    boots_whole(&flash, boot, &a, &b, &what);
                    last = Some(boot);
                    break;
                }
            }
            // A rail fallen before the swap's first copy was marked done
            // cancels the swap.
            let cancelled = !back && last == Some(Boot::Refused(Refusal::Chip));
            let noted = recorded(&flash).unwrap()[usize::from(back)].unwrap();
            // Or a read the rail fell in for a while came back garbled.
            let in_read =
                noted.stop == Stop::RailWhile && noted.fell.is_some_and(|f| f.op == Op::Read);
            let garbled = last.is_some_and(|l| garbled(back, l)) && in_read;
            assert!(
                last == Some(done) || cancelled || garbled,
                "back {back}, round {round}: {last:?} {noted}"
            );
            assert!(matches!(noted.stop, Stop::Rail | Stop::RailWhile));
            if let Some(f) = noted.fell {
                assert_eq!(f.side, Side::External);
                let k = match noted.stop {
                    Stop::RailWhile => {
                        1 + RAIL_OFF_MS.iter().position(|&ms| ms == f.permille).unwrap()
                    }
                    _ => 0,
                };
                fell[k] += 1;
                in_reads += usize::from(f.op == Op::Read);
            }
        }
    }
    // Every kind fell, most draws within the phase, many inside a read.
    assert!(fell.iter().all(|&n| n >= 5), "{fell:?}");
    assert!(in_reads >= 30, "{in_reads}");
}

/// A bench round as the board runs it: `b` staged over `a`, swapped in,
/// not confirmed, swapped back, each boot drawing its plan afresh; the
/// rail falling with the drop, or holding up through it.
fn a_round_under_the_rail_loader(holds: bool) {
    let (a, b) = (a(), b());
    let mut x = 0x9e37_79b9_u32;
    for round in 0..200 {
        let start = before_the_swap(&a, &b);
        let flash = internal(&start.internal);
        let mut chip = start.chip.clone();
        let mut seen = std::vec::Vec::new();
        for _ in 0..30 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let (c, boot) = boot_railed(&flash, chip, x, holds);
            chip = c;
            seen.push((x, boot));
            if let Ok(boot) = boot {
                boots_whole(
                    &flash,
                    boot,
                    &a,
                    &b,
                    &std::format!("round {round}: {seen:x?}"),
                );
            }
            // The round ends swapped back, or with the swap cancelled by a
            // rail fallen before its first copy was marked done.
            // Or with a read the rail fell in for a while garbled.
            if matches!(
                boot,
                Ok(Boot::Reverted | Boot::Refused(_) | Boot::BadCopy | Boot::BackNotWhole)
            ) {
                break;
            }
        }
        assert!(
            matches!(
                seen.last().map(|s| s.1),
                Some(Ok(Boot::Reverted
                    | Boot::Refused(_)
                    | Boot::BadCopy
                    | Boot::BackNotWhole))
            ),
            "round {round}: {seen:x?}"
        );
    }
}

#[test]
fn a_round_under_a_rail_that_falls_ends() {
    a_round_under_the_rail_loader(false);
}

#[test]
fn a_round_under_a_rail_that_holds_up_ends() {
    a_round_under_the_rail_loader(true);
}

/// A moment drawn at the very end of a phase's time as a dropped rail
/// counts it still falls in the phase, on a chip at its typical times and
/// on a faster one: the count does not hang on the chip's speed.
#[test]
fn a_rail_drop_drawn_last_falls_in_the_phase() {
    let (a, b) = (a(), b());
    for fast in [false, true] {
        for back in [false, true] {
            let start = match back {
                false => before_the_swap(&a, &b),
                true => before_the_swap_back(&a, &b),
            };
            let flash = internal(&start.internal);
            let mut chip = start.chip.clone();
            chip.fast = fast;
            let (_, boot) = boot_railed(&flash, chip, u32::MAX, false);
            let noted = recorded(&flash).unwrap()[usize::from(back)].unwrap();
            assert!(
                noted.fell.is_some(),
                "fast {fast}, back {back}: {noted} {boot:?}"
            );
        }
    }
}
