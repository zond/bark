//! The console's microsecond stopwatch, which the radio's sequencer reads
//! too.
//!
//! TIMER1 at 1 MHz, counting the 32 MHz crystal USB already needs, so
//! readings resolve 1 µs and keep running while the CPU sleeps in `wfe`
//! (a CPU cycle counter would stop); the console reads the sequencer's
//! phases on it. A node needs no such resolution, and a running TIMER
//! keeps the high-frequency clock requested while the CPU sleeps (nRF52840
//! Product Specification, TIMER and CLOCK).

use bark_proto::Instant;
use embassy_time::{Timer, TICK_HZ};

/// The stopwatch.
pub struct Clock {
    timer: embassy_nrf::timer::Timer<'static>,
    /// The 32-bit counter extended to 64 bits: the last reading and the
    /// wraps seen. It wraps after 71 minutes, so it is read at least that
    /// often, which the console's loop does.
    extended: core::cell::Cell<(u32, u64)>,
}

impl Clock {
    /// Start counting from zero.
    pub fn new(timer: embassy_nrf::Peri<'static, embassy_nrf::peripherals::TIMER1>) -> Clock {
        use embassy_nrf::timer::{Frequency, Timer};
        let timer = Timer::new(timer);
        timer.set_frequency(Frequency::F1MHz);
        timer.start();
        Clock {
            timer,
            extended: core::cell::Cell::new((0, 0)),
        }
    }

    /// The counter now, in µs.
    pub fn now(&self) -> u32 {
        self.timer.cc(0).capture()
    }

    /// µs since `start`, a value of [`Clock::now`].
    pub fn since(&self, start: u32) -> u32 {
        self.now().wrapping_sub(start)
    }

    /// Now, in µs, without a wrap.
    fn now_us(&self) -> u64 {
        let (last, high) = self.extended.get();
        let now = self.now();
        let high = if now < last { high + (1 << 32) } else { high };
        self.extended.set((now, high));
        high | u64::from(now)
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
