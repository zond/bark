//! The battery's discharge log on the external flash
//! (`bark_image::discharge`, roadmap D178), which a bench build's node
//! writes: printed (`discharge`) and erased (`discharge erase`).

use bark_image::discharge::{Oldest, BENCH_EVERY_S, EVERY_S};
use bark_image::layout::external::DISCHARGE;
use embedded_storage::nor_flash::NorFlash;

use bark_parts::discharge::{reader, SLOTS};
use bark_parts::ext_flash;

/// Every sample, oldest first, a line each between a header and an
/// end line, each line once the log has room for it, so that none is
/// dropped (`bark_image::discharge::Line` has the sample's line, its
/// check last); `scale` is the calibration the node image keeps, in
/// 2^-15, by which a reading is multiplied before the levels read it
/// (`bark_node::battery::Kept`). The header gives both
/// intervals, a node image's and a bench build's, as each sample says
/// which took it.
pub async fn print(scale: Option<u16>) {
    let (every, bench) = (EVERY_S, BENCH_EVERY_S);
    crate::log_room().await;
    match scale {
        Some(k) => log::info!(
            "discharge slots={} every_s={} bench_every_s={} scale={}",
            SLOTS,
            every,
            bench,
            k
        ),
        None => log::info!(
            "discharge slots={} every_s={} bench_every_s={} scale=none",
            SLOTS,
            every,
            bench
        ),
    }
    let mut read = reader();
    let mut it = Oldest::start(SLOTS, &mut read);
    let mut count = 0;
    while let Some(s) = it.next(&mut read) {
        count += 1;
        crate::log_room().await;
        log::info!("{}", s.line());
    }
    crate::log_room().await;
    log::info!("discharge end samples={}", count);
}

/// Erase the log.
pub fn erase() {
    match ext_flash::with(|c| c.erase(DISCHARGE.start, DISCHARGE.end())) {
        Some(Ok(())) => log::info!("discharge erased"),
        Some(Err(e)) => log::warn!("discharge: erase failed: {:?}", e),
        None => log::warn!("discharge: no external flash"),
    }
}
