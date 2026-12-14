//! The console's microsecond stopwatch, which the radio's sequencer reads
//! too.
//!
//! TIMER1 at 1 MHz, counting the 32 MHz crystal USB already needs, so
//! readings resolve 1 µs and keep running while the CPU sleeps in `wfe`
//! (a CPU cycle counter would stop); the console reads the sequencer's
//! phases on it. A node needs no such resolution, and a running TIMER
//! keeps the high-frequency clock requested while the CPU sleeps (nRF52840
//! Product Specification, TIMER and CLOCK). So a survey build, which reads
//! the noise a node would read, keeps the node's clock instead: the
//! embassy clock, to 30.5 µs.

use bark_fw_logic::widen::Widened;
use bark_proto::Instant;
use embassy_time::{Timer, TICK_HZ};

/// The stopwatch.
pub struct Clock {
    /// TIMER1, or none for the embassy clock.
    timer: Option<embassy_nrf::timer::Timer<'static>>,
    /// TIMER1's 32-bit counter widened to 64 bits, its wraps counted by
    /// the embassy clock, which never wraps: it wraps every 71.6 min, and
    /// an idle console reads it less often (`bark_fw_logic::widen`).
    widened: core::cell::Cell<Widened>,
}

impl Clock {
    /// Start counting from zero on `timer`, or with none read the embassy
    /// clock.
    pub fn new(
        timer: Option<embassy_nrf::Peri<'static, embassy_nrf::peripherals::TIMER1>>,
    ) -> Clock {
        use embassy_nrf::timer::{Frequency, Timer};
        let timer = timer.map(|t| {
            let timer = Timer::new(t);
            timer.set_frequency(Frequency::F1MHz);
            timer.start();
            timer
        });
        let started = embassy_time::Instant::now().as_micros();
        Clock {
            timer,
            widened: core::cell::Cell::new(Widened::start(started)),
        }
    }

    /// The counter now, in µs.
    pub fn now(&self) -> u32 {
        match &self.timer {
            Some(timer) => timer.cc(0).capture(),
            None => embassy_time::Instant::now().as_micros() as u32,
        }
    }

    /// µs since `start`, a value of [`Clock::now`].
    pub fn since(&self, start: u32) -> u32 {
        self.now().wrapping_sub(start)
    }

    /// Now, in µs, without a wrap.
    pub(crate) fn now_us(&self) -> u64 {
        if self.timer.is_none() {
            return embassy_time::Instant::now().as_micros();
        }
        let coarse = embassy_time::Instant::now().as_micros();
        let w = self.widened.get().next(self.now(), coarse);
        self.widened.set(w);
        w.us
    }
}

impl bark_driver::Clock for &Clock {
    fn now(&self) -> Instant {
        Instant::from_micros(self.now_us())
    }

    async fn at(&self, t: Instant) {
        // Round up to the next tick: a tick rounded down would fire before
        // `t` (`docs/core-interface.md`, "Time"). The stopwatch runs ahead
        // of or behind the embassy clock by its own drift, so the wait is
        // checked against it and taken again if it ended early.
        let t = t.as_micros();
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
        let t = t.as_micros();
        while self.now_us() < t {}
    }
}
