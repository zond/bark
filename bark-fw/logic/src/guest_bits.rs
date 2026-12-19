//! The guests' bits a public node advertises (spec "Phone link", Public
//! nodes, The guests' bits): one for each recipient tag modulo 64, up for
//! 60 s after the last thing that raised it. Nothing else lowers a bit,
//! and as they live in RAM a reboot clears them all.

use bark_link::GuestBits;

/// How long a bit stays up after it is raised: 60 s, chosen to be longer
/// than a sleeping phone's longest gap between two scans, as measured
/// (`docs/guest-signal-2026-12-19.md`).
pub const UP_US: u64 = 60_000_000;

const BITS: usize = GuestBits::COUNT as usize;

/// When each bit comes down, in µs of a clock that starts at boot; a bit
/// whose end is not after now is down.
#[derive(Clone, Copy, Debug)]
pub struct Bits {
    ends: [u64; BITS],
}

impl Default for Bits {
    fn default() -> Self {
        Self::new()
    }
}

impl Bits {
    /// Every bit down.
    pub const fn new() -> Self {
        Bits { ends: [0; BITS] }
    }

    /// Raise bit `bit`, 0 to 63, at `now`: it stays up for [`UP_US`] from
    /// now.
    pub fn raise(&mut self, bit: u8, now: u64) {
        self.ends[usize::from(bit) % BITS] = now + UP_US;
    }

    /// The bits up at `now`.
    pub fn up(&self, now: u64) -> GuestBits {
        GuestBits(
            self.ends
                .iter()
                .enumerate()
                .filter(|(_, &end)| end > now)
                .fold(0, |m, (b, _)| m | 1 << b),
        )
    }

    /// When the bits up at `now` next change by themselves: the earliest
    /// end of a bit up; none with none up.
    pub fn next_end(&self, now: u64) -> Option<u64> {
        self.ends.iter().copied().filter(|&end| end > now).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000;

    #[test]
    fn none_up_at_first() {
        let b = Bits::new();
        assert_eq!(b.up(0), GuestBits(0));
        assert_eq!(b.next_end(0), None);
    }

    /// A bit is up for 60 s after the last raise, and only then comes
    /// down.
    #[test]
    fn a_bit_comes_down_60_s_after_the_last_raise() {
        let mut b = Bits::new();
        b.raise(37, 10 * S);
        assert_eq!(b.up(10 * S).encode(), [0, 0, 0, 0, 0x20, 0, 0, 0]);
        assert_eq!(b.next_end(10 * S), Some(70 * S));
        assert!(b.up(70 * S - 1).has(37));
        assert_eq!(b.up(70 * S), GuestBits(0));
        // Raised again before its end: up 60 s from the second.
        b.raise(37, 40 * S);
        assert!(b.up(99 * S).has(37));
        assert!(!b.up(100 * S).has(37));
        assert_eq!(b.next_end(50 * S), Some(100 * S));
        assert_eq!(b.next_end(100 * S), None);
    }

    /// Each bit keeps its own end, and the next change is the earliest.
    #[test]
    fn each_bit_keeps_its_own_end() {
        let mut b = Bits::new();
        b.raise(0, 0);
        b.raise(63, 30 * S);
        assert_eq!(b.up(S).0, 1 | 1 << 63);
        assert_eq!(b.next_end(S), Some(60 * S));
        assert_eq!(b.up(60 * S).0, 1 << 63);
        assert_eq!(b.next_end(60 * S), Some(90 * S));
        assert_eq!(b.up(90 * S).0, 0);
    }
}
