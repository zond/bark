//! The record's two headers: a staging refused, abandoned or cut short
//! leaves the running image's, a swap back finds it again, and a refused
//! record keeps it (`record::RUNNING_AT`).

use super::*;
use crate::record::{own, PLACES, RUNNING_AT};

/// A board running `a` with its header in the record, checked, as a swap
/// into it or `uf2.py --header` leaves it.
fn board_with_header(a: &[u8]) -> Board {
    let board = board(a);
    let mut r = part(&board.internal, RECORD);
    r.write(HEADER_AT, &header_for(a, RUNNING)).unwrap();
    r.write(CHECKED_AT, &CHECKED.to_le_bytes()).unwrap();
    board
}

/// The record page, whole.
fn page(board: &Board) -> Vec<u8> {
    board.internal.lock(|f| {
        let at = RECORD.start as usize;
        f.borrow().bytes[at..at + RECORD.len as usize].to_vec()
    })
}

/// The header the image of `version` finds for itself, as the node's
/// `running` does.
fn own_header(board: &Board, version: u32) -> Option<[u8; HEADER_LEN]> {
    PLACES.into_iter().find_map(|at| {
        let mut h = [0u8; HEADER_LEN];
        part(&board.internal, RECORD).read(at, &mut h).unwrap();
        own(&h, version).then_some(h)
    })
}

/// The header at `at` in the record.
fn at(board: &Board, at: u32) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    part(&board.internal, RECORD).read(at, &mut h).unwrap();
    h
}

#[test]
fn a_staging_that_fails_its_hash_leaves_the_record() {
    let (a, b) = (a(), b());
    let board = board_with_header(&a);
    let before = page(&board);
    let (i, e) = (&board.internal, &board.external);
    let mut s = begin(i, e, &header_for(&b, RUNNING + 1), RUNNING).unwrap();
    for (n, chunk) in image(3, b.len()).chunks(CHUNK).enumerate() {
        now(s.write((n * CHUNK) as u32, chunk)).unwrap();
    }
    assert_eq!(now(s.finish()).err(), Some(StageError::Hash));
    assert_eq!(page(&board), before);
    assert_eq!(own_header(&board, RUNNING), Some(header_for(&a, RUNNING)));
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(start(&board.internal, true), Ok(Started::Normal));
    assert_eq!(page(&board), before);
}

#[test]
fn an_abandoned_staging_leaves_the_record() {
    let (a, b) = (a(), b());
    let board = board_with_header(&a);
    let before = page(&board);
    let (i, e) = (&board.internal, &board.external);
    {
        let mut s = begin(i, e, &header_for(&b, RUNNING + 1), RUNNING).unwrap();
        now(s.write(0, &b[..CHUNK])).unwrap();
    }
    assert_eq!(page(&board), before);
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(start(&board.internal, true), Ok(Started::Normal));
    assert_eq!(own_header(&board, RUNNING), Some(header_for(&a, RUNNING)));
}

#[test]
fn a_finished_staging_keeps_the_running_header_beside_the_new() {
    let (a, b) = (a(), b());
    let board = board_with_header(&a);
    stage(&board, &b).unwrap();
    assert_eq!(at(&board, HEADER_AT), header_for(&b, RUNNING + 1));
    assert_eq!(at(&board, RUNNING_AT), header_for(&a, RUNNING));
    // The new header is unchecked: the loader hashes the slot.
    assert!(!super::was_checked(&board.internal).unwrap());
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(start(&board.internal, true), Ok(Started::Confirmed));
    assert_eq!(
        own_header(&board, RUNNING + 1),
        Some(header_for(&b, RUNNING + 1))
    );
}

#[test]
fn a_swap_back_finds_the_old_images_header() {
    let (a, b) = (a(), b());
    let board = board_with_header(&a);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    assert_eq!(
        start(&board.internal, true),
        Ok(Started::Reverted {
            gave_up: Some(RUNNING + 1)
        })
    );
    assert_eq!(own_header(&board, RUNNING), Some(header_for(&a, RUNNING)));
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(start(&board.internal, true), Ok(Started::Normal));
    assert_eq!(own_header(&board, RUNNING), Some(header_for(&a, RUNNING)));
}

#[test]
fn a_second_staging_after_a_swap_keeps_the_then_running_header() {
    let (a, b) = (a(), b());
    let c = image(4, 30_000);
    let board = board_with_header(&a);
    stage(&board, &b).unwrap();
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(start(&board.internal, true), Ok(Started::Confirmed));
    let (i, e) = (&board.internal, &board.external);
    let mut s = begin(i, e, &header_for(&c, RUNNING + 2), RUNNING + 1).unwrap();
    for (n, chunk) in c.chunks(CHUNK).enumerate() {
        now(s.write((n * CHUNK) as u32, chunk)).unwrap();
    }
    now(s.finish()).unwrap();
    assert_eq!(at(&board, HEADER_AT), header_for(&c, RUNNING + 2));
    assert_eq!(at(&board, RUNNING_AT), header_for(&b, RUNNING + 1));
    // And a swap back after it finds b's.
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    start(&board.internal, true).unwrap();
    assert_eq!(
        own_header(&board, RUNNING + 1),
        Some(header_for(&b, RUNNING + 1))
    );
}

#[test]
fn a_board_with_no_header_keeps_none() {
    let (a, b) = (a(), b());
    let board = board(&a);
    stage(&board, &b).unwrap();
    assert_eq!(at(&board, RUNNING_AT), [0xff; HEADER_LEN]);
    assert_eq!(own_header(&board, RUNNING), None);
    assert_eq!(boot(&board), Ok(Boot::Trial));
    assert_eq!(boot(&board), Ok(Boot::Reverted));
    start(&board.internal, true).unwrap();
    assert_eq!(own_header(&board, RUNNING), None);
}

#[test]
fn a_refused_record_keeps_the_running_header() {
    let (a, b) = (a(), b());
    let board = board_with_header(&a);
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
    assert_eq!(
        start(&board.internal, true),
        Ok(Started::Refused { checked: false })
    );
    assert_eq!(own_header(&board, RUNNING), Some(header_for(&a, RUNNING)));
    // Struck out, the refused header reads as none, at once and after.
    assert!(Header::decode(&at(&board, HEADER_AT)).is_err());
    assert_eq!(boot(&board), Ok(Boot::Normal));
    assert_eq!(start(&board.internal, true), Ok(Started::Normal));
    assert_eq!(own_header(&board, RUNNING), Some(header_for(&a, RUNNING)));
    // And the board stages again, the running header carried on.
    stage(&board, &b).unwrap();
    assert_eq!(at(&board, RUNNING_AT), header_for(&a, RUNNING));
    assert_eq!(boot(&board), Ok(Boot::Trial));
}

/// A power cut at each flash operation of a staging and its commit: the
/// running image boots, and finds its header whole unless the cut fell in
/// the record's erase or the running header's write.
#[test]
fn a_power_cut_anywhere_in_staging_keeps_the_running_header_but_in_one_window() {
    let (a, b) = (a(), b());
    let lost = std::cell::RefCell::new(Vec::new());
    cut_everywhere(
        || board_with_header(&a),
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
            let started = start(&f.internal, true).unwrap();
            assert!(
                matches!(started, Started::Normal | Started::Refused { .. }),
                "cut at {k}: {started:?}"
            );
            // A cut may leave the running header torn, not the one
            // written: counted here.
            if own_header(f, RUNNING) != Some(header_for(&a, RUNNING)) {
                lost.borrow_mut().push(k);
            }
            // A second start finds nothing more to strike out.
            assert_eq!(start(&f.internal, true), Ok(Started::Normal), "cut at {k}");
        },
    );
    // The erase of the record's page and the running header's write.
    let lost = lost.into_inner();
    assert_eq!(lost.len(), 2, "{lost:?}");
    assert_eq!(lost[1], lost[0] + 1);
}
