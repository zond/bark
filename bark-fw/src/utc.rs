//! The time of day, for the display and the phone: UTC from a fix the
//! driver accepted (`gps.rs`, `bark_driver::Board::fix_time`), or from
//! the phone while the node has none, carried on by
//! the embassy clock on RTC1 (`bark_driver::utc`); and the phone's UTC
//! offset, kept across a reboot (`store.rs`). The protocol reads none of
//! it (spec "Position").

use core::cell::Cell;

use bark_driver::utc::{FixTime, Source, Utc};
use bark_proto::Instant;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;

/// The 32.768 kHz clock's tolerance, ppm, as the MPSL is told it
/// (`bark_fw_logic::lfclk`; `ble.rs`, `mpsl`).
pub fn ppm(source: bark_image::lfclk::Source) -> u32 {
    use bark_fw_logic::lfclk::{CRYSTAL_BOUND_PPM, RC_CALIBRATED_PPM};
    match source {
        bark_image::lfclk::Source::Crystal => CRYSTAL_BOUND_PPM,
        bark_image::lfclk::Source::Rc => RC_CALIBRATED_PPM,
    }
}

/// The time kept and the UTC offset in minutes, once a phone gave one.
static KEPT: Mutex<CriticalSectionRawMutex, Cell<(Utc, Option<i16>)>> =
    Mutex::new(Cell::new((Utc::new(500), None)));

/// The clock the time is kept on, counted from the boot: the time of
/// day's own instants, never the core's, which count from
/// [`crate::clock::EPOCH`] before it.
pub fn now() -> Instant {
    Instant::from_micros(embassy_time::Instant::now().as_micros())
}

fn with<R>(f: impl FnOnce(&mut Utc, &mut Option<i16>) -> R) -> R {
    KEPT.lock(|c| {
        let (mut utc, mut offset) = c.get();
        let r = f(&mut utc, &mut offset);
        c.set((utc, offset));
        r
    })
}

/// At boot: the clock's tolerance and the offset kept.
pub fn init(ppm: u32, offset_min: Option<i16>) {
    with(|u, o| {
        *u = Utc::new(ppm);
        *o = offset_min;
    });
}

/// An accepted fix gave `time`; the first time since none is logged.
pub fn gps(time: FixTime) {
    let had = with(|u, _| {
        let had = matches!(u.now(now()), Some((_, Source::Gps)));
        u.gps(time);
        had
    });
    if !had {
        log::info!("utc: {} s from the gps", time.utc_s);
    }
}

/// The phone said `utc_s` and its offset: the offset is taken, the time
/// only without a GPS time. Returns whether the offset changed.
pub fn phone(utc_s: u64, offset_min: i16) -> bool {
    let t = now();
    let (taken, changed) = with(|u, o| {
        let changed = *o != Some(offset_min);
        *o = Some(offset_min);
        (u.phone(utc_s, t), changed)
    });
    log::info!(
        "utc: phone {} s offset {} min, time {}",
        utc_s,
        offset_min,
        if taken { "taken" } else { "kept from the gps" }
    );
    changed
}

/// The time now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    /// UTC seconds since 1970, if known.
    pub utc_s: Option<u64>,
    /// Where it came from.
    pub source: Option<Source>,
    /// The phone's UTC offset, minutes, once a phone gave one.
    pub offset_min: Option<i16>,
}

/// The time now, for the display and the log.
pub fn time() -> Time {
    let t = now();
    with(|u, o| {
        let n = u.now(t);
        Time {
            utc_s: n.map(|(s, _)| s),
            source: n.map(|(_, s)| s),
            offset_min: *o,
        }
    })
}
