//! The node's neighbour table and message records, and what its paired
//! phones were given back, kept across the reboot into a new image
//! (spec "Updates over the mesh", the install; roadmap D180, D293;
//! `bark_node::tables`): written to their region of the external
//! flash just before the reset, and given back to the core and the phone
//! link at the first boot of the new image, aged by the time away, then
//! erased.
//!
//! The board has no driver for its real-time clock, so the time away is
//! taken at its longest (`bark_image::boot::time`): the time from the
//! tables' taking to the reset, which the mark in RAM holds, the swap at
//! the flash's maxima and the board's bootloader, and the time from the
//! boot to their return, which the clock measures.

use bark_image::ext_flash::PROGRAM_PAGE;
use bark_image::layout::external::TABLES;
use bark_node::tables::{give_back, whole, Header, Writing, HEADER_LEN, MAX_LEN};
use bark_proto::Duration;
use embedded_storage::nor_flash::ReadNorFlash;

use crate::ext_flash;
use bark_proto::Node;

// A full neighbour table and every record fit, so none is left out.
const _: () = assert!(MAX_LEN as u32 <= TABLES.len);

const PAGE: usize = PROGRAM_PAGE as usize;

async fn erase() {
    ext_flash::erase_region(TABLES, "tables").await;
}

/// Keep `core`'s tables as they were at `taken`, when what it holds was
/// kept too (`carry::keep`), just before the reset: the entries a page at
/// a time, then the header, with the time since `taken`.
pub async fn keep(core: &Node, taken: embassy_time::Instant) {
    erase().await;
    let now = crate::clock::core(taken);
    let mut page = [0xFFu8; PAGE];
    let mut fill = 0;
    let mut at = TABLES.start + HEADER_LEN as u32;
    let mut writing = Writing::new();
    let mut failed = false;
    for k in core.remembered(now) {
        let mut b = writing.entry(&k);
        while !b.is_empty() {
            let n = b.len().min(PAGE - fill);
            page[fill..fill + n].copy_from_slice(&b[..n]);
            (fill, b) = (fill + n, &b[n..]);
            if fill == PAGE {
                failed |= ext_flash::program(at, &page).await.is_err();
                (fill, at) = (0, at + PAGE as u32);
            }
        }
    }
    if fill > 0 {
        failed |= ext_flash::program(at, &page[..fill]).await.is_err();
    }
    if failed {
        log::error!("tables: a write failed; none kept");
        return;
    }
    let written_us = taken.elapsed().as_micros() as u32;
    let counts = writing.counts();
    let header = writing.header(written_us, crate::ble::given_backs_kept(now));
    match ext_flash::program(TABLES.start, &header.encode()).await {
        Ok(()) => log::info!(
            "tables: {} neighbours and {} records kept across the reboot",
            counts[0],
            counts[1]
        ),
        Err(e) => log::error!("tables: header {:?}; none kept", e),
    }
}

/// Read the tables' bytes at `at` from the header's start into `out`.
fn read(at: usize, out: &mut [u8]) -> bool {
    ext_flash::with(|c| c.read(TABLES.start + at as u32, out)) == Some(Ok(()))
}

/// At boot, after `update::started`: give `core` the tables kept, and the
/// phone link what its phones were given back, if the boot is the first of
/// an image of `swapped` bytes just swapped in, and erase them; the time
/// since they were taken, at its longest, if it is known. `mark` is the
/// time from their taking to the reset, if this boot follows the reset the
/// node asked for. Tables found at any other boot are from a reboot whose
/// time away is not known, and are only erased.
pub async fn restore(core: &mut Node, swapped: Option<u32>, mark: Option<u32>) -> Option<Duration> {
    let mut buf = [0u8; PAGE];
    if ext_flash::with(|c| c.read(TABLES.start, &mut buf)) != Some(Ok(())) {
        return None;
    }
    let Some(h) = Header::decode(&buf) else {
        if Header::of_another_layout(&buf) {
            log::warn!("tables: kept in another layout; erased unused");
            erase().await;
        }
        return None;
    };
    let Some(length) = swapped else {
        log::info!("tables: kept, but this boot follows no swap; erased unused");
        erase().await;
        return None;
    };
    // A torn write fails the check and gives nothing back.
    match whole(&h, read) {
        Some(true) => {}
        Some(false) => {
            log::warn!("tables: the write was cut short; erased unused");
            erase().await;
            return None;
        }
        None => {
            erase().await;
            return None;
        }
    }
    use bark_image::boot::time::{reset_to_clock_max_us, to_reset_max_us};
    if mark.is_none() {
        log::warn!("tables: no mark of the reset; the watchdog's period added to the time away");
    }
    let now = crate::clock::core_now();
    let ago = Duration::from_micros(
        to_reset_max_us(mark, h.written_us)
            + reset_to_clock_max_us(length)
            + embassy_time::Instant::now().as_micros(),
    );
    let back = give_back(core, &h, read, ago, now);
    crate::ble::given_backs_restore(&h.phones, ago, now);
    log::info!(
        "tables: {} of {} neighbours and {} of {} records back, {} ms away at most",
        back[0],
        h.neighbours,
        back[1],
        h.records,
        ago.as_millis()
    );
    erase().await;
    Some(ago)
}
