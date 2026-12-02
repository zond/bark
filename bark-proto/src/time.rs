//! Local monotonic time in integer microseconds.
//!
//! The protocol has no network time (spec "Position"); every node has its own
//! clock and nothing depends on two clocks agreeing. One integer unit
//! everywhere, so that a millisecond can never be added to a tick.

use core::num::NonZeroU32;
use core::ops::{Add, AddAssign, Sub};

/// A point on the local monotonic clock, in microseconds since an arbitrary
/// epoch chosen by the driver. Only differences are meaningful.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Instant(u64);

/// A span of time in microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Duration(u64);

impl Instant {
    /// The epoch.
    pub const ZERO: Instant = Instant(0);

    /// Construct from microseconds since the epoch.
    pub const fn from_micros(us: u64) -> Self {
        Instant(us)
    }

    /// Microseconds since the epoch.
    pub const fn as_micros(self) -> u64 {
        self.0
    }

    /// Later than any instant a clock reaches: for what never ends.
    pub const MAX: Instant = Instant(u64::MAX);

    /// `self - earlier`, saturating at zero if `earlier` is later.
    pub const fn since(self, earlier: Instant) -> Duration {
        Duration(self.0.saturating_sub(earlier.0))
    }
}

/// The earlier of two instants that may each be absent: when the
/// first of two things that may be pending is due.
pub fn earlier(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

/// A time in whole seconds from the clock's zero, never 0, so that an
/// `Option<Mark>` takes 4 bytes: for times the node keeps where a second
/// suffices and room is short (`docs/core-interface.md`, "Memory").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Mark(NonZeroU32);

impl Mark {
    /// `t` rounded up to the second, so that a bound from it is never
    /// shorter, and at least the first.
    pub(crate) fn of(t: Instant) -> Mark {
        let s = t.0.div_ceil(1_000_000) as u32;
        Mark(NonZeroU32::new(s).unwrap_or(NonZeroU32::MIN))
    }

    pub(crate) fn at(self) -> Instant {
        Instant(u64::from(self.0.get()) * 1_000_000)
    }

    /// Whole seconds from the clock's zero.
    pub(crate) fn secs(self) -> u32 {
        self.0.get()
    }

    /// `secs` seconds later.
    pub(crate) fn after(self, secs: u32) -> Mark {
        Mark(self.0.saturating_add(secs))
    }
}

impl Duration {
    /// Zero.
    pub const ZERO: Duration = Duration(0);

    /// Construct from microseconds.
    pub const fn from_micros(us: u64) -> Self {
        Duration(us)
    }

    /// Construct from milliseconds.
    pub const fn from_millis(ms: u64) -> Self {
        Duration(ms * 1_000)
    }

    /// Construct from seconds.
    pub const fn from_secs(s: u64) -> Self {
        Duration(s * 1_000_000)
    }

    /// Microseconds.
    pub const fn as_micros(self) -> u64 {
        self.0
    }

    /// Whole milliseconds, rounded down.
    pub const fn as_millis(self) -> u64 {
        self.0 / 1_000
    }

    /// Multiply by an integer.
    pub const fn mul(self, n: u64) -> Duration {
        Duration(self.0 * n)
    }

    /// Divide by a positive integer, rounding down.
    pub const fn div(self, n: u64) -> Duration {
        Duration(self.0 / n)
    }
}

impl Add<Duration> for Instant {
    type Output = Instant;
    fn add(self, d: Duration) -> Instant {
        Instant(self.0 + d.0)
    }
}

impl AddAssign<Duration> for Instant {
    fn add_assign(&mut self, d: Duration) {
        self.0 += d.0;
    }
}

impl Sub<Duration> for Instant {
    type Output = Instant;
    /// Saturating at the epoch.
    fn sub(self, d: Duration) -> Instant {
        Instant(self.0.saturating_sub(d.0))
    }
}

impl Sub<Instant> for Instant {
    type Output = Duration;
    fn sub(self, earlier: Instant) -> Duration {
        self.since(earlier)
    }
}

impl Add for Duration {
    type Output = Duration;
    fn add(self, d: Duration) -> Duration {
        Duration(self.0 + d.0)
    }
}

impl Sub for Duration {
    type Output = Duration;
    fn sub(self, d: Duration) -> Duration {
        Duration(self.0.saturating_sub(d.0))
    }
}
