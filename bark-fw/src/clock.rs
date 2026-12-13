//! The clock the radio's sequencer and the driver loop read.
//!
//! The embassy clock runs on RTC1 at 32 768 Hz: one tick is 30.5 µs, a
//! tenth of a lean retune, and its source is the crystal if it starts,
//! else the internal RC oscillator (`bark_image::lfclk`). A running TIMER
//! would resolve more, but keeps the high-frequency clock requested while
//! the CPU sleeps (nRF52840 Product Specification, TIMER and CLOCK).
//!
//! The core's instants count from [`EPOCH`] before the boot, not from the
//! boot: the neighbour table and records a node keeps across a swap
//! (`tables.rs`) hold instants from before it.

use bark_proto::{Duration, Instant};
use embassy_time::{Timer, TICK_HZ};

/// How long before the boot the core's clock starts: the longest a kept
/// entry counts for (`bark_proto::remembered_within`), 1 200.9 s. An entry
/// alive after the time away was renewed less than that before the boot,
/// so it has an instant on the new clock, and one older has expired.
pub const EPOCH: Duration = bark_proto::remembered_within(&bark_proto::Config::DEFAULT);

/// The core's instant at `t` on the embassy clock.
pub fn core(t: embassy_time::Instant) -> Instant {
    Instant::from_micros(t.as_micros() + EPOCH.as_micros())
}

/// The core's instant now, on the embassy clock.
pub fn core_now() -> Instant {
    core(embassy_time::Instant::now())
}

/// The core's instant `t` on the embassy clock; the boot for one before
/// it.
pub fn embassy(t: Instant) -> embassy_time::Instant {
    embassy_time::Instant::from_micros(t.as_micros().saturating_sub(EPOCH.as_micros()))
}

/// The clock, in the core's microseconds: the embassy clock, to 30.5 µs.
pub struct Clock;

impl Clock {
    /// Now in µs, truncated to 32 bits.
    pub fn now(&self) -> u32 {
        embassy_time::Instant::now().as_micros() as u32
    }

    /// µs since `start`, a value of [`Clock::now`].
    pub fn since(&self, start: u32) -> u32 {
        self.now().wrapping_sub(start)
    }

    /// Now, in µs, without a wrap.
    fn now_us(&self) -> u64 {
        embassy_time::Instant::now().as_micros()
    }
}

impl bark_driver::Clock for &Clock {
    fn now(&self) -> Instant {
        Instant::from_micros(self.now_us() + EPOCH.as_micros())
    }

    async fn at(&self, t: Instant) {
        // Round up to the next tick: a tick rounded down would fire before
        // `t`, and the core must never be woken early
        // (`docs/core-interface.md`, "Time").
        let t = t.as_micros().saturating_sub(EPOCH.as_micros());
        loop {
            let now = self.now_us();
            if now >= t {
                return;
            }
            let wait = t - now;
            let ticks = (u128::from(wait) * u128::from(TICK_HZ)).div_ceil(1_000_000);
            Timer::after_ticks(ticks as u64).await;
        }
    }

    fn hold(&self, t: Instant) {
        let t = t.as_micros().saturating_sub(EPOCH.as_micros());
        while self.now_us() < t {}
    }
}
