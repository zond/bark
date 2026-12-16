//! The header the record keeps for the image that ran before a swap, at
//! `RUNNING_AT`, over the histories a board can have: a swap back is
//! refused its start only for a copy that went wrong, never for a header
//! that was not that image's.

use super::*;

/// The record as `bark-fw/scripts/uf2.py --header` writes it for `a`, of
/// `version`: its header, checked.
fn flashed_with_header(board: &Board, a: &[u8], version: u32) {
    let mut record = part(&board.internal, RECORD);
    record.write(HEADER_AT, &header_for(a, version)).unwrap();
    record.write(CHECKED_AT, &CHECKED.to_le_bytes()).unwrap();
}

/// Stage `b` as version `version` over the running `running`.
fn stage_version(board: &Board, b: &[u8], version: u32, running: u32) {
    let mut s = begin(
        &board.internal,
        &board.external,
        &header_for(b, version),
        running,
    )
    .unwrap();
    for (i, chunk) in b.chunks(CHUNK).enumerate() {
        now(s.write((i * CHUNK) as u32, chunk)).unwrap();
    }
    now(s.finish()).unwrap();
}

/// Whether a header decodes at `at` in the record.
fn kept_at(board: &Board, at: u32) -> Option<Header> {
    let mut bytes = [0u8; HEADER_LEN];
    part(&board.internal, RECORD).read(at, &mut bytes).unwrap();
    Header::decode(&bytes).ok()
}

/// A header in the record for other bytes than the slot's, as a firmware
/// at fault, or an earlier loader that started a copy gone wrong, could
/// leave: the staging keeps it, the loader strikes it out before the
/// swap, and the swap back, with nothing to check against, starts the
/// image back.
#[test]
fn a_header_kept_for_other_bytes_never_stops_a_swap_back() {
    let (a, b) = (a(), b());
    let board = board(&a);
    flashed_with_header(&board, &image(9, 30_000), RUNNING);
    stage(&board, &b).unwrap();
    assert!(kept_at(&board, RUNNING_AT).is_some(), "the staging kept it");
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(kept_at(&board, RUNNING_AT), None, "struck before the swap");
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(active(&board, a.len()), a);
    assert_eq!(
        start(&board.internal, true),
        Ok(Started::Reverted {
            gave_up: Some(RUNNING + 1)
        })
    );
}

/// A struck header and a power cut before the loader's word: the next
/// boot checks the staged image again and finds no header kept.
#[test]
fn a_cut_after_the_strike_is_checked_again() {
    let (a, b) = (a(), b());
    let board = board(&a);
    flashed_with_header(&board, &image(9, 30_000), RUNNING);
    stage(&board, &b).unwrap();
    part(&board.internal, RECORD)
        .write(RUNNING_AT, &[0; MAGIC.len()])
        .unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(active(&board, a.len()), a);
}

/// Flashed with its header, then an image that fails its trial: the
/// header kept is checked before the swap and after the swap back, and
/// the image back starts.
#[test]
fn flashed_with_its_header_then_a_trial_that_fails() {
    let (a, b) = (a(), b());
    let board = board(&a);
    flashed_with_header(&board, &a, RUNNING);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(
        kept_at(&board, RUNNING_AT).map(|h| h.version),
        Some(RUNNING)
    );
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(active(&board, a.len()), a);
}

/// An image confirmed, then a second whose trial fails: the record keeps
/// the first one's header, the swap put it in place, and the swap back
/// finds it whole.
#[test]
fn a_confirmed_image_then_a_trial_that_fails() {
    let (a, b, c) = (a(), b(), image(3, 40_000));
    let board = board(&a);
    flashed_with_header(&board, &a, RUNNING);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(start(&board.internal, true), Ok(Started::Confirmed));
    stage_version(&board, &c, RUNNING + 2, RUNNING + 1);
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(
        kept_at(&board, RUNNING_AT).map(|h| h.version),
        Some(RUNNING + 1)
    );
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(active(&board, b.len()), b);
}

/// A swap back, a new image, and a second swap back: the image back each
/// time is the one the header kept names.
#[test]
fn two_swaps_back_in_turn() {
    let (a, b, c) = (a(), b(), image(3, 40_000));
    let board = board(&a);
    flashed_with_header(&board, &a, RUNNING);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert!(matches!(
        start(&board.internal, true),
        Ok(Started::Reverted { .. })
    ));
    stage_version(&board, &c, RUNNING + 2, RUNNING);
    assert_eq!(
        kept_at(&board, RUNNING_AT).map(|h| h.version),
        Some(RUNNING)
    );
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(active(&board, a.len()), a);
}

/// A board flashed by hand while an image back had not yet started:
/// every UF2 writes the state page and the record erased
/// (`bark-fw/scripts/uf2.py`), so the loader finds no swap back to check.
#[test]
fn a_hand_flash_ends_a_swap_back_unchecked() {
    let (a, b) = (a(), b());
    let board = board(&a);
    flashed_with_header(&board, &a, RUNNING);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    let c = image(4, 50_000);
    board.internal.lock(|f| {
        let mut f = f.borrow_mut();
        let at = ACTIVE.start as usize;
        f.bytes[at..at + c.len()].copy_from_slice(&c);
        f.bytes[STATE.start as usize..STATE.end() as usize].fill(0xff);
        f.bytes[RECORD.start as usize..RECORD.end() as usize].fill(0xff);
    });
    assert_eq!(boot(&board), Ok(Boot::Normal));
}

/// A cut in the keeping of a new image, after embassy-boot cleared the
/// state page's progress and before it erased the page: the next boot
/// takes the swap as done and swaps back without copying, so the slot
/// still holds the new image. It is kept, not started as the image back
/// and given up, whether the record kept a header or not; a boot without
/// the chip, which cannot tell how far the swap back went, starts nothing.
#[test]
fn a_cut_in_the_keeping_keeps_the_new_image() {
    for header in [true, false] {
        let what = std::format!("header kept {header}");
        let (a, b) = (a(), b());
        let board = board(&a);
        if header {
            flashed_with_header(&board, &a, RUNNING);
        }
        stage(&board, &b).unwrap();
        assert_eq!(boot(&board), Ok(Boot::Trial), "{what}");
        // embassy-boot's word that marks the progress not valid.
        part(&board.internal, STATE).write(4, &[0; 4]).unwrap();
        assert!(boot_without_chip(&board).is_err(), "{what}");
        assert_eq!(boot(&board), Ok(Boot::KeptNew), "{what}");
        assert_eq!(active(&board, b.len()), b, "{what}");
        assert_eq!(start(&board.internal, true), Ok(Started::Normal), "{what}");
        assert_eq!(boot_without_chip(&board), Ok(Boot::Normal), "{what}");
    }
}

/// The swap back is known from the state page until the image back
/// starts, whatever its start then does.
#[test]
fn the_swap_back_is_known_until_the_image_starts() {
    let (a, b) = (a(), b());
    let board = board(&a);
    flashed_with_header(&board, &a, RUNNING);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(swapped_back(&board.internal), Ok(false));
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(swapped_back(&board.internal), Ok(true));
    assert!(matches!(
        start(&board.internal, true),
        Ok(Started::Reverted { .. })
    ));
    assert_eq!(swapped_back(&board.internal), Ok(false));
}
