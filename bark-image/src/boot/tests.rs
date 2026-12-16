//! The swap and its check on two flashes in RAM, the board's internal
//! one and its external one, and power cuts at every flash operation of
//! a staging, a swap, a swap back and a confirmation; and a swap through
//! the external flash's driver on a fake chip.

use std::cell::RefCell as Cell;
use std::rc::Rc;
use std::vec;
use std::vec::Vec;

use embedded_storage::nor_flash::{ErrorType, NorFlashError, NorFlashErrorKind};

use super::*;
use crate::boot::cut::{operations, Op, Phase, Side};
use crate::ext_flash;
use crate::ext_flash::fake;
use crate::given_up;
use crate::layout::external::END;
use crate::layout::FLASH_END;

/// The power went: every later operation fails until the next boot.
#[derive(Debug)]
struct Cut;

impl NorFlashError for Cut {
    fn kind(&self) -> NorFlashErrorKind {
        NorFlashErrorKind::Other
    }
}

/// The board's supply, which both flashes share: with a budget, the
/// operation that exhausts it, on either flash, is the one cut.
#[derive(Default)]
struct Power {
    budget: Option<usize>,
    dead: bool,
    /// Every operation counted against the budget, in order: the one at
    /// index k is the one a budget of k cuts.
    log: Vec<Done>,
}

/// An operation as the power counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Done {
    side: Side,
    op: Op,
    /// The page, or sector, by its number on that flash.
    page: u32,
}

/// NOR flash in RAM that writes `W` bytes at once: an erase sets a page
/// to `0xFF`, a write can only clear bits, as on the nRF52840 (Product
/// Specification, NVMC) and the external chip. The operation the power is
/// cut in is cut half way: the first half of the page erased, or the
/// first half of the writes done. That is one of the states a real cut
/// can leave, not all: a cut erase leaves every cell of the page
/// undetermined, which these tests do not try
/// (`docs/chip-silent-2026-12-15.md`, What is not covered).
struct RamFlash<const W: usize> {
    bytes: Vec<u8>,
    side: Side,
    power: Rc<Cell<Power>>,
}

impl<const W: usize> RamFlash<W> {
    fn new(len: u32, side: Side, power: &Rc<Cell<Power>>) -> Self {
        RamFlash {
            bytes: vec![0xff; len as usize],
            side,
            power: power.clone(),
        }
    }

    /// Whether this operation, `op` at `at`, is the one the power is cut
    /// in.
    fn cut_now(&mut self, op: Op, at: u32) -> Result<bool, Cut> {
        let mut p = self.power.borrow_mut();
        if p.dead {
            return Err(Cut);
        }
        p.log.push(Done {
            side: self.side,
            op,
            page: at / PAGE,
        });
        match &mut p.budget {
            Some(0) => {
                p.dead = true;
                Ok(true)
            }
            Some(n) => {
                *n -= 1;
                Ok(false)
            }
            None => Ok(false),
        }
    }
}

impl<const W: usize> ErrorType for RamFlash<W> {
    type Error = Cut;
}

impl<const W: usize> ReadNorFlash for RamFlash<W> {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Cut> {
        if self.power.borrow().dead {
            return Err(Cut);
        }
        let at = offset as usize;
        bytes.copy_from_slice(&self.bytes[at..at + bytes.len()]);
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.bytes.len()
    }
}

impl<const W: usize> NorFlash for RamFlash<W> {
    const WRITE_SIZE: usize = W;
    const ERASE_SIZE: usize = PAGE as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Cut> {
        assert!(from.is_multiple_of(PAGE) && to.is_multiple_of(PAGE));
        for page in (from..to).step_by(PAGE as usize) {
            let at = page as usize;
            if self.cut_now(Op::Erase, page)? {
                self.bytes[at..at + PAGE as usize / 2].fill(0xff);
                return Err(Cut);
            }
            self.bytes[at..at + PAGE as usize].fill(0xff);
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Cut> {
        assert!((offset as usize).is_multiple_of(W) && data.len().is_multiple_of(W));
        let at = offset as usize;
        let n = match self.cut_now(Op::Write, offset)? {
            true => data.len() / (2 * W) * W,
            false => data.len(),
        };
        for (cell, byte) in self.bytes[at..at + n].iter_mut().zip(data) {
            *cell &= byte;
        }
        match n == data.len() {
            true => Ok(()),
            false => Err(Cut),
        }
    }
}

type Internal = Shared<RamFlash<4>>;
type External = Shared<RamFlash<1>>;

/// The board: its internal flash, its external one, and their supply.
struct Board {
    internal: Internal,
    external: External,
    power: Rc<Cell<Power>>,
}

/// Bytes that differ from image to image and from place to place.
fn image(seed: u32, len: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

const RUNNING: u32 = 1;

/// A board running `a`, which fills its slot.
fn board(a: &[u8]) -> Board {
    let power = Rc::new(Cell::new(Power::default()));
    let mut internal = RamFlash::new(FLASH_END, Side::Internal, &power);
    let at = ACTIVE.start as usize;
    internal.bytes[at..at + a.len()].copy_from_slice(a);
    Board {
        internal: Mutex::new(RefCell::new(internal)),
        external: Mutex::new(RefCell::new(RamFlash::new(END, Side::External, &power))),
        power,
    }
}

/// The key the test images are signed with, and the one the running
/// image holds.
fn signer() -> ed25519_compact::KeyPair {
    ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7; 32]))
}

fn keys() -> [Key; KEYS] {
    let mut k = [Key::NONE; KEYS];
    k[0] = Key {
        id: 1,
        public: *signer().pk,
    };
    k
}

/// The header of `b`, signed in its first slot.
fn header_for(b: &[u8], version: u32) -> [u8; HEADER_LEN] {
    let mut h = unsigned_for(b, version);
    let at = sign::SIGNED_LEN;
    h[at] = 1;
    let signature = *signer().sk.sign(&h[..at], None);
    h[at + 1..at + sign::SLOT_LEN].copy_from_slice(&signature);
    h
}

/// The header of `b`, unsigned.
fn unsigned_for(b: &[u8], version: u32) -> [u8; HEADER_LEN] {
    let mut entries = crate::pieces::Entries::new();
    entries.feed(&[0; HEADER_LEN], |_, _| ());
    entries.feed(b, |_, _| ());
    Header {
        version,
        length: b.len() as u32,
        hash: Sha256::digest(b).into(),
        table: entries.finish(b.len() as u32, |_, _| ()),
    }
    .encode()
}

/// The value of a future that does not wait: staging on blocking flashes
/// ([`blocking`]) is done at its first poll.
fn now<T>(f: impl core::future::Future<Output = T>) -> T {
    let mut f = core::pin::pin!(f);
    let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        core::task::Poll::Ready(v) => v,
        core::task::Poll::Pending => panic!("a blocking flash waited"),
    }
}

type BlockingStager<'a, I, E> = Stager<Blocking<'a, I>, Blocking<'a, I>, Blocking<'a, E>>;

fn begin<'a, I: NorFlash, E: NorFlash>(
    internal: &'a Shared<I>,
    external: &'a Shared<E>,
    header: &[u8; HEADER_LEN],
    running: u32,
) -> Result<BlockingStager<'a, I, E>, StageError> {
    let (record, state, dfu) = blocking(internal, external);
    now(Stager::begin(record, state, dfu, header, running, &keys()))
}

fn stage_on<I: NorFlash, E: NorFlash>(
    internal: &Shared<I>,
    external: &Shared<E>,
    b: &[u8],
) -> Result<Header, StageError> {
    let mut s = begin(internal, external, &header_for(b, RUNNING + 1), RUNNING)?;
    for (i, chunk) in b.chunks(CHUNK).enumerate() {
        now(s.write((i * CHUNK) as u32, chunk))?;
    }
    now(s.finish())
}

fn stage(board: &Board, b: &[u8]) -> Result<Header, StageError> {
    stage_on(&board.internal, &board.external, b)
}

fn power(board: &Board, budget: Option<usize>) {
    *board.power.borrow_mut() = Power {
        budget,
        ..Power::default()
    };
}

fn spent(board: &Board) -> bool {
    board.power.borrow().dead
}

fn boot(board: &Board) -> Result<Boot, FlashError> {
    let mut page = [0u8; PAGE as usize];
    prepare(&board.internal, Some(&board.external), &mut page)
}

/// A boot whose external flash fails its presence check.
fn boot_without_chip(board: &Board) -> Result<Boot, FlashError> {
    let mut page = [0u8; PAGE as usize];
    prepare(&board.internal, None::<&External>, &mut page)
}

fn active(board: &Board, len: usize) -> Vec<u8> {
    board.internal.lock(|f| {
        let at = ACTIVE.start as usize;
        f.borrow().bytes[at..at + len].to_vec()
    })
}

fn a() -> Vec<u8> {
    image(1, ACTIVE.len as usize)
}

/// An odd length, so that the last chunk is not whole words.
fn b() -> Vec<u8> {
    image(2, 20_001)
}

#[test]
fn a_staged_image_is_swapped_in_and_kept_once_confirmed() {
    let (a, b) = (a(), b());
    let board = board(&a);
    assert_eq!(boot(&board), Ok(Boot::Normal));
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(active(&board, b.len()), b);
    assert_eq!(start(&board.internal, true), Ok(Started::Confirmed));
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(start(&board.internal, true), Ok(Started::Normal));
    assert_eq!(active(&board, b.len()), b);
}

#[test]
fn an_image_that_does_not_confirm_is_swapped_back() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    // The previous image waits on the external flash, a sector up.
    board.external.lock(|f| {
        let at = (DFU.start + PAGE) as usize;
        assert_eq!(&f.borrow().bytes[at..at + a.len()], a.as_slice());
    });
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(active(&board, a.len()), a);
    assert_eq!(
        start(&board.internal, true),
        Ok(Started::Reverted {
            gave_up: Some(RUNNING + 1)
        })
    );
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(active(&board, a.len()), a);
}

#[test]
fn a_staged_image_that_went_bad_is_refused() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    // One bit of the staged image lost, as flash that went bad loses it.
    board.external.lock(|f| {
        let bytes = &mut f.borrow_mut().bytes;
        let at = (DFU.start as usize + 4096..)
            .find(|&i| bytes[i] != 0)
            .unwrap();
        bytes[at] &= bytes[at] - 1;
    });
    assert_eq!(boot(&board), Ok(Boot::Refused(Refusal::Hash)));
    assert_eq!(active(&board, a.len()), a);
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(
        start(&board.internal, true),
        Ok(Started::Refused { checked: false })
    );
    assert_eq!(start(&board.internal, false), Ok(Started::Normal));
}

#[test]
fn a_swap_without_a_record_is_refused() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    board.internal.lock(|f| {
        let at = RECORD.start as usize;
        f.borrow_mut().bytes[at..at + PAGE as usize].fill(0xff)
    });
    assert_eq!(
        boot(&board),
        Ok(Boot::Refused(Refusal::Header(HeaderError::Magic)))
    );
    assert_eq!(active(&board, a.len()), a);
}

#[test]
fn a_swap_with_no_external_flash_is_cancelled() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    assert_eq!(boot_without_chip(&board), Ok(Boot::Refused(Refusal::Chip)));
    assert_eq!(active(&board, a.len()), a);
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(
        start(&board.internal, true),
        Ok(Started::Refused { checked: false })
    );
    assert_eq!(boot_without_chip(&board), Ok(Boot::Normal));
}

#[test]
fn a_swap_under_way_waits_for_the_external_flash() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    // Cut half way through the swap.
    power(&board, Some(3 * (ACTIVE.len / PAGE) as usize));
    let _ = boot(&board);
    assert!(spent(&board));
    power(&board, None);
    // The chip gone: nothing is touched, and the next boot tries again.
    let before = active(&board, ACTIVE.len as usize);
    assert!(boot_without_chip(&board).is_err());
    assert_eq!(active(&board, ACTIVE.len as usize), before);
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(active(&board, b.len()), b);
}

#[test]
fn a_cut_swap_with_no_external_flash_boots_only_a_whole_image() {
    let (a, b) = (a(), b());
    let setup = || {
        let board = board(&a);
        stage(&board, &b).unwrap();
        board
    };
    let (cancelled, waited) = (core::cell::Cell::new(0), core::cell::Cell::new(0));
    cut_everywhere(
        setup,
        |f| {
            let _ = boot(f);
        },
        |f, k| {
            let before = active(f, ACTIVE.len as usize);
            match boot_without_chip(f) {
                // Nothing of the copy had reached ACTIVE: the swap is
                // cancelled, and its record struck.
                Ok(Boot::Refused(Refusal::Chip)) => {
                    cancelled.set(cancelled.get() + 1);
                    assert_eq!(active(f, a.len()), a, "cut at {k}");
                    // Struck by the loader, or, unchecked, at the start.
                    let s = start(&f.internal, true);
                    assert!(
                        matches!(s, Ok(Started::Refused { .. })),
                        "cut at {k}: {s:?}"
                    );
                    // A later boot, with no pass of the loader's.
                    assert_eq!(start(&f.internal, false), Ok(Started::Normal), "cut at {k}");
                    assert_eq!(boot(f), Ok(Boot::Normal), "cut at {k}");
                }
                // ACTIVE holds part of each: nothing is touched, and a boot
                // that finds the chip goes on.
                Err(_) => {
                    waited.set(waited.get() + 1);
                    assert_eq!(active(f, ACTIVE.len as usize), before, "cut at {k}");
                    assert_eq!(boot(f), Ok(Boot::Trial), "cut at {k}");
                    assert_eq!(active(f, b.len()), b, "cut at {k}");
                }
                other => panic!("cut at {k}: {other:?}"),
            }
        },
    );
    assert!(cancelled.get() > 0 && waited.get() > 0);
}

#[test]
fn a_cut_swap_back_with_no_external_flash_boots_only_a_whole_image() {
    let (a, b) = (a(), b());
    let setup = || {
        let board = board(&a);
        stage(&board, &b).unwrap();
        assert_eq!(boot(&board), Ok(Boot::Trial));
        board
    };
    let (again, waited) = (core::cell::Cell::new(0), core::cell::Cell::new(0));
    cut_everywhere(
        setup,
        |f| {
            let _ = boot(f);
        },
        |f, k| {
            let before = active(f, ACTIVE.len as usize);
            match boot_without_chip(f) {
                // The swap back had not reached ACTIVE: the new image boots
                // again, and goes back at a boot that finds the chip.
                Ok(Boot::NotBack) => {
                    again.set(again.get() + 1);
                    assert_eq!(active(f, b.len()), b, "cut at {k}");
                }
                Err(_) => {
                    waited.set(waited.get() + 1);
                    assert_eq!(active(f, ACTIVE.len as usize), before, "cut at {k}");
                }
                // Whole: the state page was rewritten.
                Ok(Boot::Normal) => assert_eq!(active(f, a.len()), a, "cut at {k}"),
                other => panic!("cut at {k}: {other:?}"),
            }
            let found = boot(f).unwrap();
            assert!(
                matches!(found, Boot::Reverted | Boot::Normal),
                "cut at {k}: {found:?}"
            );
            assert_eq!(active(f, a.len()), a, "cut at {k}");
        },
    );
    assert!(again.get() > 0 && waited.get() > 0);
}

#[test]
fn an_image_on_trial_boots_again_while_the_external_flash_is_gone() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    // It did not confirm itself, and the chip is gone.
    assert_eq!(boot_without_chip(&board), Ok(Boot::NotBack));
    assert_eq!(active(&board, b.len()), b);
    assert_eq!(boot_without_chip(&board), Ok(Boot::NotBack));
    // The chip back: the swap back.
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(active(&board, a.len()), a);
}

#[test]
fn a_swap_and_its_swap_back_through_the_driver() {
    let (a, b) = (a(), b());
    let board = board(&a);
    let chip = Mutex::new(RefCell::new(fake::chip()));
    stage_on(&board.internal, &chip, &b).unwrap();
    let mut page = [0u8; PAGE as usize];
    let started = chip.lock(|c| c.borrow_mut().fake().now);
    assert_eq!(
        prepare(&board.internal, Some(&chip), &mut page),
        Ok(Boot::Trial)
    );
    assert_eq!(active(&board, b.len()), b);
    let swap_us = chip.lock(|c| c.borrow_mut().fake().now) - started;
    assert_eq!(
        prepare(&board.internal, Some(&chip), &mut page),
        Ok(Boot::Reverted)
    );
    assert_eq!(active(&board, a.len()), a);
    chip.lock(|c| {
        let mut c = c.borrow_mut();
        assert_eq!(c.fake().ignored, 0);
        assert!(c.fake().asleep());
    });
    // The external side of a swap: per sector an erase and 16 programs,
    // typical, and the bytes over the bus.
    let typical = u64::from(ACTIVE.len / PAGE)
        * u64::from(ext_flash::ERASE_TYP_US + 16 * ext_flash::PROGRAM_TYP_US);
    assert!(swap_us >= typical, "{swap_us} us");
}

#[test]
fn staging_refuses_what_it_cannot_stage() {
    let (a, b) = (a(), b());
    let board = board(&a);
    let (i, e) = (&board.internal, &board.external);
    let old = header_for(&b, RUNNING);
    assert_eq!(
        begin(i, e, &old, RUNNING).err(),
        Some(StageError::Version {
            running: RUNNING,
            staged: RUNNING
        })
    );
    assert_eq!(
        begin(i, e, &unsigned_for(&b, RUNNING + 1), RUNNING).err(),
        Some(StageError::Signature(SignatureError::Unsigned))
    );
    let mut s = begin(i, e, &header_for(&b, RUNNING + 1), RUNNING).unwrap();
    assert_eq!(
        now(s.write(4, &b[4..8])),
        Err(StageError::Offset { expected: 0 })
    );
    assert_eq!(now(s.write(0, &b[..CHUNK + 1])), Err(StageError::Chunk));
    now(s.write(0, &b[..CHUNK])).unwrap();
    assert_eq!(
        now(s.finish()).err(),
        Some(StageError::Incomplete { got: CHUNK as u32 })
    );
    // A different image under the header.
    let mut s = begin(i, e, &header_for(&b, RUNNING + 1), RUNNING).unwrap();
    let other = image(3, b.len());
    for (n, chunk) in other.chunks(CHUNK).enumerate() {
        now(s.write((n * CHUNK) as u32, chunk)).unwrap();
    }
    assert_eq!(now(s.finish()).err(), Some(StageError::Hash));
    // The right bytes under a header whose table hash is another's.
    let mut wrong = unsigned_for(&b, RUNNING + 1);
    wrong[48] ^= 1;
    let at = sign::SIGNED_LEN;
    wrong[at] = 1;
    let signature = *signer().sk.sign(&wrong[..at], None);
    wrong[at + 1..at + sign::SLOT_LEN].copy_from_slice(&signature);
    let mut s = begin(i, e, &wrong, RUNNING).unwrap();
    for (n, chunk) in b.chunks(CHUNK).enumerate() {
        now(s.write((n * CHUNK) as u32, chunk)).unwrap();
    }
    assert_eq!(now(s.finish()).err(), Some(StageError::Table));
    assert_eq!(boot(&board), Ok(Boot::Normal));
    // On trial, nothing is staged until the image confirms itself.
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(
        begin(i, e, &header_for(&a[..100], RUNNING + 2), RUNNING + 1).err(),
        Some(StageError::Busy)
    );
}

#[test]
fn an_image_written_by_other_means_is_checked_and_swapped_in() {
    let (a, b) = (a(), b());
    let board = board(&a);
    let (i, e) = (&board.internal, &board.external);
    let dfu = || part(e, DFU);
    let write = |bytes: &[u8]| {
        let mut d = dfu();
        d.erase(0, (bytes.len() as u32).div_ceil(PAGE) * PAGE)
            .unwrap();
        d.write(0, bytes).unwrap();
    };
    let written = |header: &[u8; HEADER_LEN]| {
        let (record, state, dfu) = blocking(i, e);
        now(Stager::written(
            record,
            state,
            dfu,
            header,
            RUNNING,
            &keys(),
        ))
    };
    // Its signature and version as from the phone, its bytes when it is
    // finished.
    write(&b);
    assert_eq!(
        written(&unsigned_for(&b, RUNNING + 1)).err(),
        Some(StageError::Signature(SignatureError::Unsigned))
    );
    assert!(matches!(
        written(&header_for(&b, RUNNING)).err(),
        Some(StageError::Version { .. })
    ));
    let other = image(3, b.len());
    write(&other);
    let s = written(&header_for(&b, RUNNING + 1)).unwrap();
    assert_eq!(now(s.finish()).err(), Some(StageError::Hash));
    write(&b);
    let s = written(&header_for(&b, RUNNING + 1)).unwrap();
    now(s.finish()).unwrap();
    // The record keeps the header as signed, as from the phone.
    let signed = recorded(&board);
    assert_eq!(signed, header_for(&b, RUNNING + 1));
    assert_eq!(sign::verify(&signed, &keys()).map(|s| s.id), Ok(1));
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(active(&board, b.len()), b);
}

/// The header in the record.
fn recorded(board: &Board) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    part(&board.internal, RECORD)
        .read(crate::record::HEADER_AT, &mut h)
        .unwrap();
    h
}

#[test]
fn the_record_keeps_the_header_as_signed() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    let signed = recorded(&board);
    assert_eq!(signed, header_for(&b, RUNNING + 1));
    // The key that signed it, which the node names once it runs it.
    assert_eq!(sign::verify(&signed, &keys()).map(|s| s.id), Ok(1));
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(start(&board.internal, true), Ok(Started::Confirmed));
    assert_eq!(recorded(&board), header_for(&b, RUNNING + 1));
}

/// Run `step` with the power cut at its first, second, ... flash
/// operation, on either flash, each time on a board `setup` made, until
/// it runs whole; `after` sees the board once the power is back. Returns
/// the cuts made.
fn cut_everywhere(
    setup: impl Fn() -> Board,
    step: impl Fn(&Board),
    after: impl Fn(&Board, usize),
) -> usize {
    for k in 0.. {
        let board = setup();
        power(&board, Some(k));
        step(&board);
        if !spent(&board) {
            return k;
        }
        power(&board, None);
        after(&board, k);
    }
    unreachable!()
}

#[test]
fn a_power_cut_anywhere_in_a_swap_leaves_the_new_image_whole() {
    let (a, b) = (a(), b());
    let setup = || {
        let board = board(&a);
        stage(&board, &b).unwrap();
        board
    };
    let cuts = cut_everywhere(
        setup,
        |f| {
            let _ = boot(f);
        },
        |f, k| {
            assert_eq!(boot(f), Ok(Boot::Trial), "cut at {k}");
            assert_eq!(active(f, b.len()), b, "cut at {k}");
            assert_eq!(
                start(&f.internal, true),
                Ok(Started::Confirmed),
                "cut at {k}"
            );
            assert_eq!(boot(f), Ok(Boot::Normal), "cut at {k}");
        },
    );
    // Two copies a page, each an erase, a write and its progress word,
    // and the word that notes the check.
    assert_eq!(cuts, 6 * (ACTIVE.len / PAGE) as usize + 1);
    assert_eq!(cuts, operations(Phase::Swap) as usize);
}

#[test]
fn a_power_cut_anywhere_in_a_swap_back_leaves_the_old_image_whole() {
    let (a, b) = (a(), b());
    let setup = || {
        let board = board(&a);
        stage(&board, &b).unwrap();
        assert_eq!(boot(&board), Ok(Boot::Trial));
        board
    };
    let cuts = cut_everywhere(
        setup,
        |f| {
            let _ = boot(f);
        },
        |f, k| {
            let again = boot(f).unwrap();
            assert!(
                matches!(again, Boot::Reverted | Boot::Normal),
                "cut at {k}: {again:?}"
            );
            assert_eq!(active(f, a.len()), a, "cut at {k}");
            start(&f.internal, true).unwrap();
            assert_eq!(boot(f), Ok(Boot::Normal), "cut at {k}");
            assert_eq!(active(f, a.len()), a, "cut at {k}");
        },
    );
    // The copies, then the word that marks the progress invalid, the
    // state page's erase and its word.
    assert_eq!(cuts, 6 * (ACTIVE.len / PAGE) as usize + 3);
    assert_eq!(cuts, operations(Phase::Back) as usize);
}

#[test]
fn a_power_cut_anywhere_in_staging_leaves_the_running_image() {
    let (a, b) = (a(), b());
    cut_everywhere(
        || board(&a),
        |f| {
            let _ = stage(f, &b);
        },
        |f, k| {
            let at = boot(f).unwrap();
            assert!(
                !matches!(at, Boot::Trial | Boot::Reverted),
                "cut at {k}: {at:?}"
            );
            assert_eq!(active(f, a.len()), a, "cut at {k}");
            // And the board can stage again.
            stage(f, &b).unwrap();
            assert_eq!(boot(f), Ok(Boot::Trial), "cut at {k}");
            assert_eq!(active(f, b.len()), b, "cut at {k}");
        },
    );
}

#[test]
fn a_power_cut_in_a_confirmation_leaves_one_image_whole() {
    let (a, b) = (a(), b());
    let setup = || {
        let board = board(&a);
        stage(&board, &b).unwrap();
        assert_eq!(boot(&board), Ok(Boot::Trial));
        board
    };
    cut_everywhere(
        setup,
        |f| {
            let _ = start(&f.internal, true);
        },
        |f, k| {
            boot(f).unwrap();
            start(&f.internal, true).unwrap();
            assert_eq!(boot(f), Ok(Boot::Normal), "cut at {k}");
            let is_a = active(f, a.len()) == a;
            let is_b = active(f, b.len()) == b;
            assert!(is_a || is_b, "cut at {k}: neither image whole");
        },
    );
}

/// Stage `b` as the mesh does: its bytes written into the staged slot by
/// the store, then checked and recorded ([`Stager::written`]).
fn stage_gathered(board: &Board, b: &[u8]) -> Result<Header, StageError> {
    board.external.lock(|f| {
        let at = DFU.start as usize;
        f.borrow_mut().bytes[at..at + b.len()].copy_from_slice(b)
    });
    let (record, state, dfu) = blocking(&board.internal, &board.external);
    let header = header_for(b, RUNNING + 1);
    now(now(Stager::written(
        record,
        state,
        dfu,
        &header,
        RUNNING,
        &keys(),
    ))?
    .finish())
}

/// The record's word that says how the image came.
fn origin(board: &Board) -> u32 {
    let mut w = [0u8; 4];
    part(&board.internal, RECORD)
        .read(crate::record::ORIGIN_AT, &mut w)
        .unwrap();
    u32::from_le_bytes(w)
}

/// Keep the image on trial, as the firmware does once it hears a node.
fn confirm_on(board: &Board) -> Result<bool, FlashError> {
    now(confirm(BlockingAsync::new(part(&board.internal, STATE))))
}

#[test]
fn the_record_says_how_the_image_came() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    assert_eq!(origin(&board), u32::MAX);
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(start(&board.internal, true), Ok(Started::Confirmed));
    stage_gathered(&board, &a).unwrap();
    assert_eq!(origin(&board), crate::record::FROM_MESH);
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(start(&board.internal, true), Ok(Started::OnTrial));
    assert_eq!(confirm_on(&board), Ok(true));
    // A person's staging after it forgets it with the record.
    stage(&board, &b).unwrap();
    assert_eq!(origin(&board), u32::MAX);
}

#[test]
fn an_image_gathered_over_the_mesh_keeps_itself_once_it_hears_a_node() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage_gathered(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(start(&board.internal, true), Ok(Started::OnTrial));
    // A reset while it waits, before it has heard anyone, is no swap
    // back yet: the loader swaps back only at the boot after the trial's.
    assert_eq!(start(&board.internal, true), Ok(Started::OnTrial));
    assert_eq!(confirm_on(&board), Ok(true));
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(start(&board.internal, true), Ok(Started::Normal));
    assert_eq!(active(&board, b.len()), b);
    // Nothing on trial to end.
    assert_eq!(confirm_on(&board), Ok(false));
}

#[test]
fn an_image_gathered_over_the_mesh_that_hears_no_one_is_swapped_back_and_given_up() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage_gathered(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(start(&board.internal, true), Ok(Started::OnTrial));
    // The deadline: it resets itself without confirming.
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(active(&board, a.len()), a);
    assert_eq!(given_up::contains(&board.internal, RUNNING + 1), Ok(false));
    assert_eq!(
        start(&board.internal, true),
        Ok(Started::Reverted {
            gave_up: Some(RUNNING + 1)
        })
    );
    assert_eq!(given_up::contains(&board.internal, RUNNING + 1), Ok(true));
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(start(&board.internal, true), Ok(Started::Normal));
    // A release after it is another version.
    assert_eq!(given_up::contains(&board.internal, RUNNING + 2), Ok(false));
}

#[test]
fn a_power_cut_after_a_swap_back_still_gives_the_image_up() {
    let (a, b) = (a(), b());
    let setup = || {
        let board = board(&a);
        stage_gathered(&board, &b).unwrap();
        assert_eq!(boot(&board), Ok(Boot::Trial));
        assert_eq!(start(&board.internal, true), Ok(Started::OnTrial));
        assert_eq!(boot(&board), Ok(Boot::Reverted));
        board
    };
    let cuts = cut_everywhere(
        setup,
        |f| {
            let _ = start(&f.internal, true);
        },
        |f, k| {
            assert_eq!(boot(f), Ok(Boot::Normal), "cut at {k}");
            start(&f.internal, true).unwrap();
            assert_eq!(start(&f.internal, true), Ok(Started::Normal), "cut at {k}");
            assert_eq!(
                given_up::contains(&f.internal, RUNNING + 1),
                Ok(true),
                "cut at {k}"
            );
            assert_eq!(active(f, a.len()), a, "cut at {k}");
        },
    );
    // The version's write, then the state page's progress word, erase and
    // magic.
    assert_eq!(cuts, 4);
}

#[test]
fn the_versions_given_up_round_trip_and_start_again_on_a_full_page() {
    let board = board(&a());
    let version = |i: u32| 0x5a00_0000 + i;
    for i in 0..given_up::SLOTS {
        given_up::add(&board.internal, version(i)).unwrap();
        // Twice is once.
        given_up::add(&board.internal, version(i)).unwrap();
    }
    for i in 0..given_up::SLOTS {
        assert_eq!(given_up::contains(&board.internal, version(i)), Ok(true));
    }
    let next = version(given_up::SLOTS);
    assert_eq!(given_up::contains(&board.internal, next), Ok(false));
    given_up::add(&board.internal, next).unwrap();
    assert_eq!(given_up::contains(&board.internal, next), Ok(true));
    assert_eq!(given_up::contains(&board.internal, version(0)), Ok(false));
    given_up::add(&board.internal, version(0)).unwrap();
    assert_eq!(given_up::contains(&board.internal, version(0)), Ok(true));
}

/// A version a firmware gives up as it runs, through a flash that may
/// wait, is kept as one given up at boot is, once.
#[test]
fn a_version_given_up_after_boot_is_kept() {
    let board = board(&a());
    let page = || BlockingAsync::new(part(&board.internal, crate::layout::GIVEN_UP));
    given_up::add(&board.internal, 7).unwrap();
    now(given_up::add_after(&board.internal, page(), 9)).unwrap();
    now(given_up::add_after(&board.internal, page(), 9)).unwrap();
    assert_eq!(given_up::contains(&board.internal, 7), Ok(true));
    assert_eq!(given_up::contains(&board.internal, 9), Ok(true));
    let mut words = [0u8; 12];
    part(&board.internal, crate::layout::GIVEN_UP)
        .read(0, &mut words)
        .unwrap();
    assert_eq!(words[..8], [7, 0, 0, 0, 9, 0, 0, 0]);
    assert_eq!(words[8..], [0xff; 4]);
}

/// A version given up as the firmware runs onto a full page erases it and
/// starts again with the newest, as one given up at boot does.
#[test]
fn a_version_given_up_after_boot_onto_a_full_page_starts_it_again() {
    let board = board(&a());
    let page = || BlockingAsync::new(part(&board.internal, crate::layout::GIVEN_UP));
    let version = |i: u32| 0x5a00_0000 + i;
    for i in 0..given_up::SLOTS {
        given_up::add(&board.internal, version(i)).unwrap();
    }
    let last = version(given_up::SLOTS - 1);
    assert_eq!(given_up::contains(&board.internal, last), Ok(true));
    let next = version(given_up::SLOTS);
    now(given_up::add_after(&board.internal, page(), next)).unwrap();
    assert_eq!(given_up::contains(&board.internal, next), Ok(true));
    assert_eq!(given_up::contains(&board.internal, last), Ok(false));
    let mut words = [0u8; 8];
    part(&board.internal, crate::layout::GIVEN_UP)
        .read(0, &mut words)
        .unwrap();
    assert_eq!(words[..4], next.to_le_bytes());
    assert_eq!(words[4..], [0xff; 4]);
}

#[test]
fn the_versions_given_up_are_all_forgotten_by_a_clear() {
    let board = board(&a());
    for v in [7, 8] {
        given_up::add(&board.internal, v).unwrap();
    }
    let page = part(&board.internal, crate::layout::GIVEN_UP);
    now(given_up::clear(BlockingAsync::new(page))).unwrap();
    for v in [7, 8] {
        assert_eq!(given_up::contains(&board.internal, v), Ok(false));
    }
    given_up::add(&board.internal, 8).unwrap();
    assert_eq!(given_up::contains(&board.internal, 8), Ok(true));
}

mod cut;
mod fails;
mod kept;
mod record;
mod sag;
mod silent;

/// A verdict on the image is told from a staging the flash or the node's
/// state cut short, which may be tried again.
#[test]
fn a_wrong_image_is_a_verdict_and_a_flash_error_is_not() {
    use crate::HeaderError;
    use embedded_storage::nor_flash::NorFlashErrorKind;
    let verdicts = [
        StageError::Header(HeaderError::Magic),
        StageError::Version {
            running: 2,
            staged: 1,
        },
        StageError::Signature(crate::sign::SignatureError::Bad),
        StageError::Hash,
        StageError::Table,
    ];
    for e in verdicts {
        assert!(e.verdict(), "{e:?}");
    }
    let not = [
        StageError::Flash(FlashError(NorFlashErrorKind::Other)),
        StageError::Busy,
        StageError::Offset { expected: 0 },
        StageError::Chunk,
        StageError::Incomplete { got: 0 },
    ];
    for e in not {
        assert!(!e.verdict(), "{e:?}");
    }
}

/// An image staged over USB forgets the mesh store's gather: the store's
/// head is erased, and the sector after it left alone.
#[test]
fn a_staging_over_usb_forgets_the_gather() {
    use crate::layout::external::{PIECES, SECTOR};
    let board = board(&a());
    let mut head = part(&board.external, PIECES);
    head.write(0, &[0x5a; 16]).unwrap();
    super::forget_gathered(&board.external).unwrap();
    let mut back = [0u8; 16];
    part(&board.external, PIECES).read(0, &mut back).unwrap();
    assert_eq!(back, [0xff; 16]);
    // The sector after the head is left alone.
    let mut lane = part(&board.external, PIECES);
    lane.write(SECTOR, &[0x5a; 16]).unwrap();
    super::forget_gathered(&board.external).unwrap();
    part(&board.external, PIECES)
        .read(SECTOR, &mut back)
        .unwrap();
    assert_eq!(back, [0x5a; 16]);
}
