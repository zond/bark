//! Each node's clock, which runs off true time by its own rate: the
//! simulator keeps true time and hands each core the time its clock reads.

use bark_proto::Instant;

/// A node's clock: at true time `t` it reads `t + t × ppb / 10⁹`. The
/// simulator keeps true time and hands each core its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Clock {
    /// How fast it runs, parts per billion; negative if slow.
    ppb: i64,
}

impl Clock {
    const BILLION: i128 = 1_000_000_000;

    /// A clock off by `ppm` parts per million.
    pub(crate) fn off_by(ppm: f64) -> Clock {
        Clock {
            ppb: (ppm * 1e3).round() as i64,
        }
    }

    /// What the clock reads at true time `t`.
    pub(crate) fn local(self, t: Instant) -> Instant {
        if self.ppb == 0 {
            return t;
        }
        let us = t.as_micros() as i128;
        let l = us + floor_ratio(us, self.ppb, Self::BILLION as i64);
        Instant::from_micros(l.clamp(0, u64::MAX as i128) as u64)
    }

    /// The earliest true time at which the clock reads `l` or later: a
    /// timer the core sets for `l` fires then, never before. At `t` the
    /// clock reads `⌊t (10⁹ + ppb) / 10⁹⌋`, `l` or more from
    /// `t = l × 10⁹ / (10⁹ + ppb)` on, and the first whole microsecond of
    /// that is `l − ⌊l × ppb / (10⁹ + ppb)⌋`.
    pub(crate) fn true_time(self, l: Instant) -> Instant {
        if self.ppb == 0 || l == Instant::MAX {
            return l;
        }
        let target = l.as_micros() as i128;
        let t = target - floor_ratio(target, self.ppb, Self::BILLION as i64 + self.ppb);
        Instant::from_micros(t.clamp(0, u64::MAX as i128) as u64)
    }
}

/// `⌊a × b / d⌋` for `d > 0`. In 64 bits when they hold the product, as
/// they do for a clock's gain over any run of a month or less: a 128-bit
/// division costs several times more, and a clock is read on every event.
fn floor_ratio(a: i128, b: i64, d: i64) -> i128 {
    let narrow = a >= i64::MIN as i128 && a <= i64::MAX as i128;
    match (a as i64).checked_mul(b).filter(|_| narrow) {
        Some(p) => p.div_euclid(d) as i128,
        None => (a * b as i128).div_euclid(d as i128),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock off by 50 ppm reads 50 µs more or less a second, and a
    /// timer set on it fires at the first true microsecond it reads the
    /// time set, never before.
    #[test]
    fn clocks_run_at_their_rate_and_timers_never_fire_early() {
        for ppm in [50.0, -50.0, 12.345, -0.001] {
            let c = Clock::off_by(ppm);
            let second = Instant::from_micros(1_000_000);
            let off = c.local(second).as_micros() as i64 - 1_000_000;
            assert_eq!(off, ppm.floor() as i64, "{ppm} ppm");
            for l in [0u64, 1, 999, 1_000_000, 3_600_000_000, 123_456_789_012] {
                let l = Instant::from_micros(l);
                let t = c.true_time(l);
                assert!(c.local(t) >= l, "{ppm} ppm: fires early for {l:?}");
                if t > Instant::ZERO {
                    let before = Instant::from_micros(t.as_micros() - 1);
                    assert!(c.local(before) < l, "{ppm} ppm: fires late for {l:?}");
                }
            }
        }
        let c = Clock::default();
        assert_eq!(c.local(Instant::from_micros(7)), Instant::from_micros(7));
        assert_eq!(c.true_time(Instant::MAX), Instant::MAX);
    }

    /// The closed forms meet their definitions: what the clock reads, and
    /// a timer that fires at the first microsecond the clock reads its
    /// time; and the 64-bit ratio is the 128-bit one, up to where the
    /// product no longer fits.
    #[test]
    fn clock_closed_forms_are_the_definitions() {
        let reads =
            |c: Clock, t: i128| (t * (1_000_000_000 + c.ppb as i128)).div_euclid(1_000_000_000);
        for ppm in [50.0, -50.0, 12.345, -0.001, 999.0, -999.0] {
            let c = Clock::off_by(ppm);
            let far = [
                999_999,
                1_000_000_001,
                3_600_000_000,
                123_456_789_012,
                (1 << 62) + 12_345,
            ];
            for l in (0..3000).chain(far) {
                let local = c.local(Instant::from_micros(l)).as_micros() as i128;
                assert_eq!(local, reads(c, l as i128), "{ppm} ppm at {l}");
                let t = c.true_time(Instant::from_micros(l)).as_micros() as i128;
                assert!(reads(c, t) >= l as i128, "{ppm} ppm: early for {l}");
                assert!(
                    t == 0 || reads(c, t - 1) < l as i128,
                    "{ppm} ppm: late for {l}"
                );
            }
        }
        for b in [1, -1, 50_000, -50_000, 12_345, i64::MAX, i64::MIN] {
            for a in [
                0,
                1,
                999_999_999,
                1_000_000_001,
                3_600_000_000,
                u64::MAX as i128,
            ] {
                for a in [a, -a] {
                    let d = 1_000_000_007;
                    let wide = (a * b as i128).div_euclid(d as i128);
                    assert_eq!(floor_ratio(a, b, d), wide, "{a} × {b}");
                }
            }
        }
    }
}
