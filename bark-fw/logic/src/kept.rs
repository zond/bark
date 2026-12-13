//! The words the node keeps in RAM across a reset that keeps the RAM
//! (`docs/node.md`, "Across a reset"; `bark_image::layout::KEPT`): the
//! duty bucket's level, and the mark a reset the node asks for leaves.
//!
//! Each is a value and its check, so that RAM a reset did not keep, or
//! that something else wrote, is taken as no word at all.

use crate::reset::Cause;
use bark_image::boot::time::{reset_to_clock_max_us, to_reset_max_us};
use bark_proto::{Action, Core, Event, Instant, Node};

/// Words in the region: each of [`Word`]'s value and check.
pub const WORDS: usize = 4;

/// A value kept in the region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// The duty bucket's level, µs, written after each event the core is
    /// told ([`handle`]).
    Bucket,
    /// The µs from taking what a reboot into a new image keeps to the
    /// reset, written last before a reset the node asks for and cleared
    /// as the next boot reads it.
    Mark,
}

impl Word {
    /// Its first word from the region's start; its check follows.
    pub const fn at(self) -> usize {
        match self {
            Word::Bucket => 0,
            Word::Mark => 2,
        }
    }

    /// What its check is taken against, so that one's value and check do
    /// not pass for the other's: its name in ASCII.
    const fn kind(self) -> u32 {
        u32::from_be_bytes(match self {
            Word::Bucket => *b"buck",
            Word::Mark => *b"mark",
        })
    }

    /// `value` and its check. The check is the complement with the kind's
    /// bits flipped, so RAM all zeros or all ones fails it.
    pub const fn seal(self, value: u32) -> [u32; 2] {
        [value, !value ^ self.kind()]
    }

    /// The value of `words`, if they pass the check.
    pub const fn open(self, words: [u32; 2]) -> Option<u32> {
        if words[1] == !words[0] ^ self.kind() {
            Some(words[0])
        } else {
            None
        }
    }
}

const _: () = assert!(Word::Mark.at() + 2 == WORDS && Word::Bucket.at() + 2 == Word::Mark.at());

/// The bucket's level kept, µs, negative for a debt, at a boot of `cause`
/// with `words`: none
/// after a power-on or a brown-out, which leaves no cause and need not
/// keep the RAM, so that the bucket starts full (spec "Duty cycle cap"),
/// nor for words that fail their check. The core takes no more than its
/// depth.
pub const fn bucket(cause: Cause, words: [u32; 2]) -> Option<i32> {
    if cause.0 == 0 {
        return None;
    }
    match Word::Bucket.open(words) {
        Some(w) => Some(w as i32),
        None => None,
    }
}

/// Tell `core` `event` at `now`, then `keep` the bucket's level, µs, as
/// the word holds it: a debt's two's complement. The
/// core debits a frame as it asks for it, and the driver sends it only
/// once this returns, so that a reset during the frame or after it finds
/// the level spent (spec "Duty cycle cap").
pub fn handle(
    core: &mut Node,
    event: Event<'_>,
    now: Instant,
    emit: &mut dyn FnMut(Action),
    keep: impl FnOnce(u32),
) {
    core.handle(event, now, emit);
    keep(core.bucket(now) as i32 as u32);
}

/// The longest time away, µs, from taking what a reboot keeps to the
/// image's clock's start, at a boot of `cause`, the first of an image of
/// `swapped` bytes if a swap came before it, with `mark` and the tables'
/// `written_us` (spec "Updates over the mesh", the install): `None` where
/// it is not known.
///
/// - A power-on or a brown-out may have cut a swap, which the loader then
///   finishes, or a reboot, and nothing counts the time without power.
/// - Without a swap, only the reboot the node asked for, which left its
///   mark: its bootloader and the clock's start follow.
/// - With a swap, the mark or else the watchdog's period, and the swap at
///   its longest.
pub const fn away_us(
    cause: Cause,
    swapped: Option<u32>,
    mark: Option<u32>,
    written_us: u32,
) -> Option<u64> {
    if cause.0 == 0 || (swapped.is_none() && mark.is_none()) {
        return None;
    }
    Some(to_reset_max_us(mark, written_us) + reset_to_clock_max_us(swapped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bark_image::boot::time::{BOOTLOADER_MAX_US, CLOCK_START_US};

    const SOFTWARE: Cause = Cause(1 << 2);
    const WATCHDOG: Cause = Cause(1 << 1);

    /// A swap after the reboot asked for: the mark and the swap at its
    /// longest; after the watchdog's reset, no mark, its period added.
    #[test]
    fn the_time_away_after_a_swap() {
        let swap = reset_to_clock_max_us(Some(100_000));
        assert_eq!(
            away_us(SOFTWARE, Some(100_000), Some(700_000), 500_000),
            Some(700_000 + swap)
        );
        assert_eq!(
            away_us(WATCHDOG, Some(100_000), None, 500_000),
            Some(500_000 + 600_000_000 + swap)
        );
    }

    /// A reboot the node asked for with no swap: the mark, the bootloader
    /// and the clock's start; any other reset without a swap: not known.
    #[test]
    fn the_time_away_without_a_swap() {
        assert_eq!(
            away_us(SOFTWARE, None, Some(700_000), 500_000),
            Some(700_000 + BOOTLOADER_MAX_US + CLOCK_START_US)
        );
        assert_eq!(away_us(WATCHDOG, None, None, 500_000), None);
    }

    /// The level of a frame the core asks for is kept before the driver
    /// can send it: when the event that asked returns, spent.
    #[test]
    fn a_frames_debit_is_kept_before_it_is_sent() {
        use bark_proto::{Config, Platform};
        let mut core = Node::new(Config::default(), 7);
        let mut kept = None;
        let mut now = Instant::ZERO;
        // A node on its battery bursts at boot, after reading the channels
        // and a listen before talk, which they pass.
        let mut events = std::vec![
            Event::Platform(Platform::Power { external: false }),
            Event::Wakeup
        ];
        for _ in 0..1_000 {
            let event = events.pop().unwrap_or(Event::Wakeup);
            let (mut asked, mut sent) = (None, false);
            let before = kept;
            handle(
                &mut core,
                event,
                now,
                &mut |a| match a {
                    Action::Lbt(c) => asked = Some((c, true)),
                    Action::Rssi(c) => asked = Some((c, false)),
                    Action::Transmit(_) | Action::Serve(_) => sent = true,
                    _ => {}
                },
                |level| kept = Some(level),
            );
            if sent {
                assert_ne!(kept, before);
                let level = core.bucket(now) as i32 as u32;
                assert_eq!(kept, Some(level));
                assert!(
                    i64::from(level as i32) < bark_proto::tables::budget::DEPTH.as_micros() as i64
                );
                return;
            }
            // A quiet channel, as the radio reads it.
            let answer = asked.map(|(channel, lbt)| match lbt {
                true => Event::LbtDone {
                    channel,
                    busy: false,
                    dbm: -120,
                },
                false => Event::RssiSample { channel, dbm: -120 },
            });
            events.extend(answer);
            if events.is_empty() {
                now = core.next_wakeup().expect("a wakeup");
            }
        }
        panic!("no frame sent");
    }

    /// A power-on or brown-out, as a power cut in the middle of a swap
    /// that the loader then finishes, counts nothing, mark or not.
    #[test]
    fn a_power_on_knows_no_time_away() {
        assert_eq!(
            away_us(Cause(0), Some(100_000), Some(700_000), 500_000),
            None
        );
        assert_eq!(away_us(Cause(0), None, Some(700_000), 500_000), None);
    }

    #[test]
    fn a_word_is_read_back_as_written() {
        for v in [0, 1, 6_000_000, u32::MAX] {
            assert_eq!(Word::Bucket.open(Word::Bucket.seal(v)), Some(v));
            assert_eq!(Word::Mark.open(Word::Mark.seal(v)), Some(v));
        }
    }

    #[test]
    fn a_corrupt_word_erased_ram_or_the_others_is_no_word() {
        let mut w = Word::Bucket.seal(250_000);
        w[0] ^= 1 << 7;
        assert_eq!(Word::Bucket.open(w), None);
        assert_eq!(Word::Bucket.open([0, 0]), None);
        assert_eq!(Word::Mark.open([u32::MAX, u32::MAX]), None);
        assert_eq!(Word::Bucket.open(Word::Mark.seal(5)), None);
        assert_eq!(Word::Mark.open(Word::Bucket.seal(5)), None);
    }

    /// A power-on or a brown-out starts full whatever the RAM holds; a
    /// reset with a cause takes the level kept, if whole.
    #[test]
    fn the_bucket_is_full_after_a_power_on_alone() {
        let w = Word::Bucket.seal(250_000);
        assert_eq!(bucket(Cause(0), w), None);
        for bit in 0..4 {
            assert_eq!(bucket(Cause(1 << bit), w), Some(250_000));
        }
        assert_eq!(bucket(Cause(1 << 2), [0, 0]), None);
    }
}
