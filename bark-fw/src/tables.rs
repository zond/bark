//! The node's neighbour table and message records, kept across the
//! reboot into an image gathered over the mesh
//! (spec "Updates over the mesh", the install; roadmap D180;
//! `bark_node::tables`): written to their region of the external
//! flash just before the reset, and given back to the core at the first
//! boot of the new image, aged by the time the swap took, then erased.
//!
//! The board has no driver for its real-time clock, so the time away is
//! taken from the loader's figures for the image swapped in
//! (`bark_image::boot::time`), with the time from the tables' taking to
//! the reset and from the boot to their return, which the clock measures.

use bark_image::ext_flash::PROGRAM_PAGE;
use bark_image::layout::external::TABLES;
use bark_node::tables::{give_back, whole, Header, Writing, HEADER_LEN, MAX_LEN};
use bark_proto::Duration;
use embedded_storage::nor_flash::ReadNorFlash;

use crate::ext_flash;
use crate::node::Role;

// A full neighbour table and every record fit, so none is left out.
const _: () = assert!(MAX_LEN as u32 <= TABLES.len);

const PAGE: usize = PROGRAM_PAGE as usize;

async fn erase() {
    ext_flash::erase_region(TABLES, "tables").await;
}

/// Keep `core`'s tables as they were at `taken`, when what it holds was
/// kept too (`carry::keep`), just before the reset: the entries a page at
/// a time, then the header, with the time since `taken`.
pub async fn keep(core: &Role, taken: embassy_time::Instant) {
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
    let header = writing.header(written_us);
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

/// At boot, after `update::started`: give `core` the tables kept, if the
/// boot is the first of an image of `swapped` bytes just swapped in, and
/// erase them; the time since they were taken, if it is known. Tables
/// found at any other boot are from a reboot whose time away is not known,
/// and are only erased.
pub async fn restore(core: &mut Role, swapped: Option<u32>) -> Option<Duration> {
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
    let now = crate::clock::core_now();
    let ago = Duration::from_micros(
        bark_image::boot::time::swap_us(length)
            + u64::from(h.written_us)
            + embassy_time::Instant::now().as_micros(),
    );
    let back = give_back(core, &h, read, ago, now);
    log::info!(
        "tables: {} of {} neighbours and {} of {} records back, {} ms away assumed",
        back[0],
        h.neighbours,
        back[1],
        h.records,
        ago.as_millis()
    );
    erase().await;
    Some(ago)
}
