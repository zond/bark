//! A 32-bit microsecond counter widened to 64 bits, its wraps counted by
//! a coarser clock that never wraps (the console's stopwatch,
//! `console/src/clock.rs`).
//!
//! The counter wraps every 2^32 µs, 71.6 min. Counting a wrap at each
//! reading that is below the one before misses a wrap whenever two
//! readings are further apart than that. The coarser clock's time since
//! the last reading says how many whole wraps passed: the counter moved
//! by its own difference, modulo 2^32, plus the multiple of 2^32 nearest
//! the rest. The two clocks' rates differ by their crystals' tolerances,
//! a few hundred ppm, so the rest is a whole number of wraps to within
//! half of one as long as two readings are closer than 49 days at 500 ppm
//! apart.

/// One wrap of the counter, µs.
const WRAP: u64 = 1 << 32;

/// The last reading, of both clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Widened {
    /// The counter widened, µs.
    pub us: u64,
    /// The counter as read.
    raw: u32,
    /// The coarser clock, µs.
    coarse_us: u64,
}

impl Widened {
    /// The counter as it starts from 0, the coarser clock then at
    /// `coarse_us`.
    pub const fn start(coarse_us: u64) -> Widened {
        Widened {
            us: 0,
            raw: 0,
            coarse_us,
        }
    }

    /// The counter read as `raw` and the coarser clock as `coarse_us`, a
    /// reading after this one.
    pub fn next(self, raw: u32, coarse_us: u64) -> Widened {
        let step = u64::from(raw.wrapping_sub(self.raw));
        let elapsed = coarse_us.saturating_sub(self.coarse_us);
        // Whole wraps besides the step, rounded to the nearest; none if
        // the coarser clock saw less than the step, by its rate.
        let wraps = (elapsed.saturating_sub(step) + WRAP / 2) / WRAP;
        Widened {
            us: self.us + step + wraps * WRAP,
            raw,
            coarse_us,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read both clocks at `t` µs, the counter `ppm` fast of the coarser.
    fn at(w: Widened, t: u64, ppm: i64) -> Widened {
        let counted = (t as i128 * (1_000_000 + ppm as i128) / 1_000_000) as u64;
        w.next(counted as u32, t)
    }

    #[test]
    fn readings_closer_than_a_wrap_count_each_wrap() {
        let mut w = Widened::start(0);
        for k in 1..=300u64 {
            w = at(w, k * 1_000_000_000, 0);
            assert_eq!(w.us, k * 1_000_000_000);
        }
    }

    #[test]
    fn an_idle_stretch_of_wraps_loses_none() {
        for ppm in [-500, 0, 500] {
            let w = at(Widened::start(0), 1_000, ppm);
            // Two hours, then ten days, with no reading between.
            for t in [2 * 3_600_000_000, 10 * 86_400_000_000u64] {
                let want = (t as i128 * (1_000_000 + ppm as i128) / 1_000_000) as u64;
                assert_eq!(at(w, t, ppm).us, want, "{ppm} ppm, {t} us");
            }
        }
    }

    #[test]
    fn a_wrap_by_exactly_its_length_is_counted() {
        let w = at(Widened::start(0), 5, 0);
        assert_eq!(at(w, 5 + WRAP, 0).us, 5 + WRAP);
        assert_eq!(at(w, 5 + 3 * WRAP, 0).us, 5 + 3 * WRAP);
    }

    #[test]
    fn a_coarser_clock_a_little_behind_takes_no_wrap_away() {
        let w = Widened::start(0).next(1_000_000, 1_000_000);
        // The counter moved 100 µs; the coarser clock, in its ticks, none.
        let w = w.next(1_000_100, 1_000_000);
        assert_eq!(w.us, 1_000_100);
    }
}
