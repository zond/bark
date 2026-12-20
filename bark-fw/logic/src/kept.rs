//! What the node does with the words kept in RAM across a reset that
//! keeps the RAM (`bark_image::kept`, `docs/node.md`, "Across a reset"):
//! the duty bucket's level and the loader's count of its work.

use crate::clock_chip::{Counted, Taken};
use crate::reset::Cause;
use bark_proto::{Action, Core, Event, Instant, Node};

pub use bark_image::kept::{Word, WORDS};

/// The deepest debt a kept level can show, µs: the core starts no frame
/// the bucket does not hold, so a level below empty is never more than
/// the longest frame's worth, 372.8 ms. A word that passes its check with
/// a level below this was not written so, and would silence the node for
/// hours: it is taken at this.
pub const DEEPEST_US: i32 = -(bark_proto::tables::budget::LONGEST_FRAME.as_micros() as i32);

// The word holds every level from the deepest debt to the depth.
const _: () = assert!(
    bark_proto::tables::budget::DEPTH.as_micros() <= i32::MAX as u64
        && bark_proto::tables::budget::LONGEST_FRAME.as_micros() <= i32::MAX as u64
);

/// The bucket's level kept, µs, negative for a debt, at a boot of `cause`
/// with `words`: none after a power-on or a brown-out, which leaves no
/// cause and need not keep the RAM, so that the bucket starts full (spec
/// "Duty cycle cap"), nor for words that fail their check; never below
/// [`DEEPEST_US`]. The core takes no more than its depth.
pub const fn bucket(cause: Cause, words: [u32; 2]) -> Option<i32> {
    if cause.0 == 0 {
        return None;
    }
    match Word::Bucket.open(words) {
        Some(w) if (w as i32) < DEEPEST_US => Some(DEEPEST_US),
        Some(w) => Some(w as i32),
        None => None,
    }
}

/// What a boot takes from the region: the bucket's level and the
/// loader's count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The duty bucket's level kept, µs, negative for a debt.
    pub bucket: Option<i32>,
    /// The loader's passes beyond the one swap or swap back since an
    /// image last ran, if any ([`Word::Loader`]).
    pub loader: Option<u32>,
}

/// Take what `region` kept across the reset at a boot of `cause`, first
/// thing: the loader's count is cleared at once, so that a hang or a
/// panic in this boot, which the loader may answer with a swap back,
/// leaves it not for the next boot; the bucket's word is left as it is,
/// as it holds the level until the node's loop writes it again, and a
/// reset before then must find that level, not none.
pub fn at_boot(cause: Cause, region: &mut [u32; WORDS]) -> Kept {
    let (b, l) = (Word::Bucket.at(), Word::Loader.at());
    let loader = Word::Loader.open([region[l], region[l + 1]]);
    region[l + 1] = 0;
    Kept {
        bucket: bucket(cause, [region[b], region[b + 1]]),
        loader,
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

/// The time away, µs, from taking what a reboot keeps to the image's
/// clock's start, as its two ends: measured on the clock chip from what
/// the tables' header kept of it and the boot's edge, `reading`, counted
/// with the bytes on the bus since this boot's start, whatever the reset
/// but a power-on or a brown-out, the new clock's own error `clock_us`
/// counted; else none, not known (`docs/node.md`, "The board's clock
/// chip").
pub fn away(cause: Cause, reading: Option<(Taken, Counted)>, clock_us: u64) -> Option<(u64, u64)> {
    reading
        .filter(|_| !cause.power_lost())
        .and_then(|(t, c2)| t.away(c2.edge, clock_us, c2.after_c1()))
}

/// Whether the boot waits for the clock chip's reading before the core's
/// first event: the tables' header holds `clock`, what was taken of the
/// chip, not `used` by an earlier boot, and the reset of `cause` kept the
/// chip's supply (`docs/node.md`, "The board's clock chip").
pub fn awaits_reading(
    clock: &[u8; crate::clock_chip::TAKEN_LEN],
    used: bool,
    cause: Cause,
) -> bool {
    !used && Taken::decode(clock).is_some() && !cause.power_lost()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reading is awaited once, after a reset that kept the chip's
    /// supply, and only where something was taken of the chip.
    #[test]
    fn a_reading_is_awaited_once_and_not_after_a_power_loss() {
        let taken = Taken {
            c1: 100,
            e1_us: -3,
            h1_us: 260,
            rate: crate::clock_chip::Rate {
                k_ns: 996_800_000,
                dk_ns: 300,
            },
        }
        .encode();
        assert!(awaits_reading(&taken, false, SOFTWARE));
        assert!(awaits_reading(&taken, false, PIN), "the reset button");
        assert!(!awaits_reading(&taken, true, SOFTWARE), "used");
        assert!(!awaits_reading(&taken, false, Cause(0)), "power lost");
        let none = [0xFF; crate::clock_chip::TAKEN_LEN];
        assert!(!awaits_reading(&none, false, SOFTWARE), "nothing taken");
    }

    const SOFTWARE: Cause = Cause(1 << 2);
    const WATCHDOG: Cause = Cause(1 << 1);
    const PIN: Cause = Cause(1 << 0);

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

    /// A debt kept goes through the word and back as one; a word that
    /// passes its check below the deepest debt is taken at it.
    #[test]
    fn a_debt_comes_back_through_the_word() {
        let words = Word::Bucket.seal((-5_000i32) as u32);
        assert_eq!(bucket(SOFTWARE, words), Some(-5_000));
        let deep = Word::Bucket.seal((-100_000_000i32) as u32);
        assert_eq!(bucket(SOFTWARE, deep), Some(DEEPEST_US));
        // And the level the loop keeps after an event is the debt, not 0.
        let mut core = Node::new(bark_proto::Config::default(), 7);
        core.set_bucket(-5_000, Instant::ZERO);
        let mut kept = None;
        handle(&mut core, Event::Wakeup, Instant::ZERO, &mut |_| {}, |w| {
            kept = Some(w)
        });
        let back = bucket(SOFTWARE, Word::Bucket.seal(kept.unwrap()));
        assert_eq!(back, Some(-5_000));
    }

    /// The boot takes the loader's count, which the next boot then lacks,
    /// and leaves the bucket's word for a reset before the loop writes it.
    #[test]
    fn the_boot_clears_the_count_and_leaves_the_bucket() {
        let mut region = [0u32; WORDS];
        let at = Word::Bucket.at();
        region[at..at + 2].copy_from_slice(&Word::Bucket.seal(2_000));
        let at = Word::Loader.at();
        let count = bark_image::kept::one_more([region[at], region[at + 1]]);
        region[at..at + 2].copy_from_slice(&count);
        let first = at_boot(SOFTWARE, &mut region);
        assert_eq!(
            first,
            Kept {
                bucket: Some(2_000),
                loader: Some(1),
            }
        );
        let again = at_boot(WATCHDOG, &mut region);
        assert_eq!(
            again,
            Kept {
                bucket: Some(2_000),
                loader: None,
            }
        );
    }

    #[test]
    fn a_word_is_read_back_as_written() {
        for v in [0, 1, 6_000_000, u32::MAX] {
            assert_eq!(Word::Bucket.open(Word::Bucket.seal(v)), Some(v));
            assert_eq!(Word::Loader.open(Word::Loader.seal(v)), Some(v));
        }
    }

    #[test]
    fn a_corrupt_word_erased_ram_or_the_others_is_no_word() {
        let mut w = Word::Bucket.seal(250_000);
        w[0] ^= 1 << 7;
        assert_eq!(Word::Bucket.open(w), None);
        assert_eq!(Word::Bucket.open([0, 0]), None);
        assert_eq!(Word::Loader.open([u32::MAX, u32::MAX]), None);
        assert_eq!(Word::Bucket.open(Word::Loader.seal(5)), None);
        assert_eq!(Word::Loader.open(Word::Bucket.seal(5)), None);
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

    /// The reading counts after every reset but a power-on or a
    /// brown-out, the reset button's too; without one, or with `c2`
    /// before `c1`, the time away is not known.
    #[test]
    fn the_time_away_from_the_reading_or_none() {
        use crate::clock_chip::Rate;
        let taken = Taken {
            c1: 100,
            e1_us: 0,
            h1_us: 0,
            rate: Rate {
                k_ns: 1_000_000_000,
                dk_ns: 0,
            },
        };
        let c2 = Counted {
            edge: crate::clock_chip::Edge {
                c: 160,
                at_us: 0,
                half_us: 0,
            },
            bytes: 244,
        };
        let reading = Some((taken, c2));
        let (shorter, longer) = away(PIN, reading, 0).unwrap();
        assert!(shorter < 60_000_000 && longer > 60_000_000, "the button's");
        assert_eq!(away(Cause(0), reading, 0), None, "power-on");
        assert_eq!(away(SOFTWARE, None, 0), None, "no reading");
        let before = Counted {
            edge: crate::clock_chip::Edge { c: 99, ..c2.edge },
            ..c2
        };
        assert_eq!(
            away(SOFTWARE, Some((taken, before)), 0),
            None,
            "c2 before c1"
        );
    }
}
