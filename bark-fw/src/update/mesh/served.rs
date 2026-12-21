//! The running image's table and the pieces the node serves: the image
//! the node runs, checked once at boot, and each piece the core serves,
//! filled from it or from the image gathered, a part at a time, as the
//! update's task answers the radio's (`pass.rs`). Apart from the pass, as
//! the work of serving, which needs nothing of the store's steps.

use core::cell::{Cell, RefCell};

use bark_fw_logic::ahead::{self, Named};
use bark_fw_logic::ask::Mark;
use bark_image::code::{Encoder, PIECE};
use bark_image::layout::{ACTIVE, RECORD};
use bark_image::pieces::{self, Table, Tabling};
use bark_image::{Header, HEADER_LEN};
use bark_proto::update::Image;
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embedded_storage::nor_flash::ReadNorFlash;

use super::{standing, AHEAD, FILLED, SERVE, STANDING, STORE};
use crate::ext_flash::CHUNK;
use crate::update::BARK_IMAGE_VERSION;
use bark_parts::update::BARK_SIGNING_KEYS;

/// The image the node runs, as it serves it, once checked at boot. It is
/// built into a cell of zeroed memory ([`running`]): as a static's value,
/// its empty form would be copied from the flash at boot.
static RUNNING: Mutex<ThreadModeRawMutex, RefCell<Option<&'static mut Running>>> =
    Mutex::new(RefCell::new(None));

struct Running {
    /// The header as block 1 carries it: the one signature of the key the
    /// image is named with (`Table::header`).
    header: [u8; HEADER_LEN],
    length: u32,
    table: Table,
    /// The slot hashed to the header, and the table is whole.
    checked: bool,
}

/// Fill the piece the radio's task asks for, from the piece built ahead if
/// it is that one, else now; then, while it is on the air, build the one
/// most likely asked for next. Between the store's steps, in the same
/// future as they, so that its state shares room with the staging's: a
/// piece asked for while a whole image is checked and staged, about 6 s,
/// is not filled in time.
pub(super) async fn answer(flash: &crate::update::Flash, (mark, named): (Mark, Named)) {
    let ahead = AHEAD.lock(|a| {
        let mut a = a.borrow_mut();
        let built = a.take(named);
        if let Some(piece) = built {
            FILLED.lock(|p| *p.borrow_mut() = *piece);
        }
        built.is_some()
    });
    let ok = ahead || fill(flash, named, false).await;
    SERVE.answer(mark, ok);
    // The radio's task takes the piece before its line is formatted, and
    // the line is a stretch of its own.
    embassy_futures::yield_now().await;
    if !ok {
        return;
    }
    let (_, block, index) = named;
    let (last, count) = STANDING.lock(Cell::get).serving;
    let count = if last == block { count + 1 } else { 1 };
    standing(|s| s.serving = (block, count));
    log::info!(
        "update: serving block={} piece={} ({} of this block) built={}",
        block,
        index,
        count,
        if ahead { "ahead" } else { "now" }
    );
    embassy_futures::yield_now().await;
    fill(flash, ahead::next(named), true).await;
}

/// Piece `named` into [`FILLED`], or into [`AHEAD`] if `ahead`, which a
/// piece asked for meanwhile cuts short: coded from the block's data pieces,
/// read one at a time, those of the external flash [`CHUNK`] bytes at a
/// time and those of the running image summed [`SUMMED_AT_ONCE`] bytes at
/// a time; the executor runs between each and the next, and between the
/// steps that weigh the code's points. Whether it was built.
async fn fill(flash: &crate::update::Flash, named: Named, ahead: bool) -> bool {
    let (version, block, index) = named;
    let wanted = || !ahead || !SERVE.waits();
    let running = RUNNING.lock(|r| {
        r.borrow()
            .as_ref()
            .filter(|r| r.checked)
            .map(|r| r.table.image())
    });
    let gathered = STORE.lock(|s| s.borrow().image());
    let (image, from_store) = match (running, gathered) {
        (Some(i), _) if i.version == version => (i, false),
        (_, Some(i)) if i.version == version => (i, true),
        _ => return false,
    };
    let n = usize::from(image.pieces(block));
    let Ok(mut encoder) = Encoder::start(n, index) else {
        return false;
    };
    loop {
        crate::at("fill");
        let weighed = encoder.weigh();
        embassy_futures::yield_now().await;
        if !wanted() {
            return false;
        }
        if weighed {
            break;
        }
    }
    for i in 0..n {
        if !encoder.wants(i) {
            continue;
        }
        crate::at("fill");
        if from_store {
            for from in (0..PIECE).step_by(CHUNK) {
                let mut part = [0u8; CHUNK];
                let part = &mut part[..CHUNK.min(PIECE - from)];
                crate::ext_flash::free().await;
                crate::at("fill");
                let read = crate::ext_flash::with(|chip| {
                    STORE.lock(|s| s.borrow().data_piece_part(chip, block, i, from, part))
                })
                .and_then(Result::ok)
                .unwrap_or(false);
                if !read {
                    return false;
                }
                encoder.add_part(i, from, part);
                embassy_futures::yield_now().await;
                if !wanted() {
                    return false;
                }
            }
        } else {
            let mut piece = [0u8; PIECE];
            if !running_piece(flash, block, i, &mut piece) {
                return false;
            }
            for from in (0..PIECE).step_by(SUMMED_AT_ONCE) {
                crate::at("fill");
                let to = PIECE.min(from + SUMMED_AT_ONCE);
                encoder.add_part(i, from, &piece[from..to]);
                embassy_futures::yield_now().await;
                if !wanted() {
                    return false;
                }
            }
        }
    }
    crate::at("fill");
    let out = encoder.finish();
    match ahead {
        true => AHEAD.lock(|a| a.borrow_mut().keep(named, &out)),
        false => FILLED.lock(|p| *p.borrow_mut() = out),
    }
    true
}

/// Bytes of a piece of the running image added into a coded one between
/// two awaits. A whole piece's sums are 3 500 cycles by
/// `bark_image::code`'s count, which the weights there took four and a
/// half times on the chip: some 0.25 ms, so a quarter at a time.
const SUMMED_AT_ONCE: usize = 64;

/// Data piece `i` of block `block` of the running image: the table's, or
/// the packed image's, its header then the active slot, padded with zeros.
fn running_piece(flash: &crate::update::Flash, block: u8, i: usize, out: &mut [u8; PIECE]) -> bool {
    RUNNING.lock(|r| {
        let r = r.borrow();
        let Some(r) = r.as_ref() else {
            return false;
        };
        if block == 0 {
            return r.table.piece(i).map(|p| *out = *p).is_some();
        }
        pieces::held_piece(&r.header, r.length, block, i, out, |at, bytes| {
            flash.lock(|f| f.borrow_mut().read(ACTIVE.start + at, bytes))
        })
        .is_ok()
    })
}

/// The running image, if the record holds its header, a signature in it
/// verifies under a key this firmware holds, and the active slot hashes to
/// it: what the node holds whole and serves, named with the first such key
/// and carrying that signature alone (spec "Updates over the mesh"). The
/// record keeps two headers, found by their version
/// (`bark_image::record::own`): the image swapped in names itself first,
/// and after a swap back the image swapped out again finds its own in the
/// second place; a UF2 made without one leaves neither.
pub(super) async fn running(flash: &crate::update::Flash) -> Option<(Image, [u8; 4])> {
    // In a scope of its own, so that the header is not kept in the task's
    // future across the hashing's waits: it is kept once, in `RUNNING`.
    let h = {
        let mut header = [0u8; HEADER_LEN];
        let mut found = false;
        for at in bark_image::record::PLACES {
            let at = RECORD.start + at;
            flash.lock(|f| f.borrow_mut().read(at, &mut header)).ok()?;
            if bark_image::record::own(&header, BARK_IMAGE_VERSION) {
                found = true;
                break;
            }
        }
        let h = match Header::decode(&header) {
            Ok(h) if found && h.length <= ACTIVE.len => h,
            _ => {
                log::info!(
                    "update: the record holds no header of the running version {}; it serves none",
                    BARK_IMAGE_VERSION
                );
                return None;
            }
        };
        crate::at("verify");
        let table = match Table::new(&header, &BARK_SIGNING_KEYS) {
            Ok(t) => t,
            Err(e) => match crate::build::forged_table(&header) {
                Some(t) => t,
                None => {
                    log::warn!(
                        "update: the running image's header unproven ({:?}); none served",
                        e
                    );
                    return None;
                }
            },
        };
        // Once a boot, as `run` calls this once.
        static CELL: static_cell::StaticCell<Running> = static_cell::StaticCell::new();
        let running = CELL.init(Running {
            header: table.header(),
            length: h.length,
            table,
            checked: false,
        });
        RUNNING.lock(|r| *r.borrow_mut() = Some(running));
        h
    };
    let mut tabling = Tabling::new();
    let mut done = 0;
    // The header, then the slot, a block of SHA-256 at a time from flash,
    // each of the two hashes in a poll of its own.
    let total = HEADER_LEN as u32 + h.length;
    let mut buf = [0u8; HASHED_AT_ONCE];
    while done < total {
        crate::at("hash");
        let n = (total - done).min(HASHED_AT_ONCE as u32) as usize;
        let read = RUNNING.lock(|r| {
            let r = r.borrow();
            let r = r.as_ref()?;
            if done < HEADER_LEN as u32 {
                let n = n.min(HEADER_LEN - done as usize);
                buf[..n].copy_from_slice(&r.header[done as usize..done as usize + n]);
                return Some(n);
            }
            let at = ACTIVE.start + done - HEADER_LEN as u32;
            flash
                .lock(|f| f.borrow_mut().read(at, &mut buf[..n]))
                .ok()?;
            Some(n)
        });
        let Some(n) = read else {
            RUNNING.lock(|r| *r.borrow_mut() = None);
            return None;
        };
        tabling.firmware(&buf[..n]);
        embassy_futures::yield_now().await;
        crate::at("hash");
        RUNNING.lock(|r| {
            if let Some(r) = r.borrow_mut().as_mut() {
                tabling.blocks(&mut r.table, &buf[..n]);
            }
        });
        done += n as u32;
        embassy_futures::yield_now().await;
    }
    // The last block, the entries' hash and the firmware's: some ten
    // blocks of SHA-256 in one poll, once a boot.
    crate::at("finish");
    let image = RUNNING.lock(|r| {
        let mut r = r.borrow_mut();
        let r = r.as_mut()?;
        let hashes = tabling.finish(&mut r.table);
        // A table the header does not name would fail every gatherer's
        // proof.
        r.checked = hashes.firmware == h.hash && hashes.table == h.table;
        r.checked.then(|| r.table.image())
    });
    let Some(image) = image else {
        log::warn!("update: the running image does not hash to its header; none served");
        RUNNING.lock(|r| *r.borrow_mut() = None);
        return None;
    };
    Some((image, [h.hash[0], h.hash[1], h.hash[2], h.hash[3]]))
}

/// Bytes of the running image hashed by one of its two hashes between two
/// awaits: one block of SHA-256 (FIPS 180-4, §6.2), some 0.15 ms
/// (`bark_image::pieces`, the store's hash). With 256 bytes by both, eight
/// blocks, the longest poll at boot was 2.7 ms (2026-11-14, the bench
/// build's `hash`).
const HASHED_AT_ONCE: usize = 64;
