//! What a reboot the node closed for gives back (spec "Updates over the
//! mesh", the install): the time away, once, as its two ends; a relay's
//! slots; a sleepy node's watches (spec "Heartbeat", first slot; "Relay
//! choice", After a reboot). The driver gives them before the first event.

use super::Node;
use crate::event::Action;
use crate::node::heartbeat_interval;
use crate::radio::Channel;
use crate::time::{Duration, Instant};

/// The time away from the taking to the instant it is given at, at its
/// two ends: measured, the measurement less and plus its error; bounded,
/// nothing before the clock's start and the bound; not known, no longer
/// end (spec "Updates over the mesh", the install, the time away).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Away {
    /// At least this long, rounded down.
    pub shorter: Duration,
    /// At most this long, rounded up; `None` where it is not known.
    pub longer: Option<Duration>,
}

impl Away {
    /// Whether its two ends are close enough to keep the slots and the
    /// watches: no more than twice [`SLOTS_ALLOWANCE`] apart.
    pub fn keeps_slots(&self) -> bool {
        self.longer.is_some_and(|l| {
            l.as_micros() <= self.shorter.as_micros() + 2 * SLOTS_ALLOWANCE.as_micros()
        })
    }
}

/// The most the time away may err either way for a relay to keep its
/// slots and a sleepy node its watches: a sleepy node's first watch after
/// it reaches half a second further each side, which holds the relay's
/// slot late by twice this and its own reckoning early by as much (spec
/// "Updates over the mesh", the slots' allowance).
pub const SLOTS_ALLOWANCE: Duration = Duration::from_millis(125);

/// A relay's first slot after the taking, kept across a reboot: `after`
/// the taking, rounded up, and its channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptSlot {
    /// From the taking to the slot.
    pub after: Duration,
    /// That slot's channel.
    pub channel: Channel,
}

/// What the driver gave back across a reboot.
#[derive(Clone, Copy, Debug)]
pub(super) struct Back {
    /// The time away, which `remember` and `put_back` age by.
    away: Option<Away>,
    /// The relay's kept slot, placed on this clock, and its channel, where
    /// the time away keeps the slots; taken at the boot.
    first: Option<(Instant, Channel)>,
    /// The first slot the boot drew, which the kept one replaced: a node
    /// that turns sleepy as it boots takes it back. Left after the boot,
    /// when nothing reads it.
    drawn: Option<(Instant, Channel)>,
}

impl Back {
    pub(super) const NONE: Back = Back {
        away: None,
        first: None,
        drawn: None,
    };
}

impl Node {
    /// A relay's first slot strictly after `now`, the taking, and its
    /// channel: a slot pending at `now`, held by a close or late on a busy
    /// channel, is stepped on as its passing steps it. None for a sleepy
    /// node, nor for one with no slots yet.
    pub fn kept_slot(&self, now: Instant) -> Option<KeptSlot> {
        let s = self.slots()?;
        let ahead = s.next.as_micros() as i64 - now.as_micros() as i64;
        let (after, channel) = step(ahead, s.channel, s.interval);
        Some(KeptSlot { after, channel })
    }

    /// The time away, given once after the reboot and before the first
    /// event, measured to `at`, with the relay's slot kept; then each entry
    /// with [`Node::remember`] and each message with [`Node::put_back`].
    /// With the ends within the allowance the slot is placed from `at`
    /// less the shorter end, never early, and its first slot is the first
    /// of that schedule after the boot. A stored anchor's entry, which
    /// never expires, is kept before the entries are put back (spec "Relay
    /// choice").
    pub fn rebooted(&mut self, away: Away, slot: Option<KeptSlot>, at: Instant) {
        let interval = heartbeat_interval(self.id, &self.config);
        let anchor = self.config.node.stored.and_then(|s| s.anchor);
        if !self.config.switches.sleepy_listens {
            self.neighbours.pin(anchor.map(|a| a.id));
        }
        self.back = Back {
            away: Some(away),
            first: slot.filter(|_| away.keeps_slots()).map(|s| {
                let ahead = s.after.as_micros() as i64 - away.shorter.as_micros() as i64;
                let (d, c) = step(ahead, s.channel, interval);
                (at + d, c)
            }),
            drawn: None,
        };
    }

    /// The time away's longer end, which every age takes: `None` before
    /// it is given or where it is not known.
    pub(super) fn away_longer(&self) -> Option<Duration> {
        self.back.away.and_then(|a| a.longer)
    }

    /// At the boot, `now`: a relay's first slot is the kept one, stepped on
    /// past `now` by whole intervals, its channel one place each; a node
    /// that boots sleepy beats as at any boot ([`Node::booted_sleepy`]).
    pub(super) fn first_slot_kept(&mut self, now: Instant) {
        let Some((at, channel)) = self.back.first.take() else {
            return;
        };
        let interval = heartbeat_interval(self.id, &self.config);
        let ahead = at.as_micros() as i64 - now.as_micros() as i64;
        let (d, c) = step(ahead, channel, interval);
        self.back.drawn = Some(self.first_slot());
        self.set_first_slot(now + d, c);
    }

    /// The node turned sleepy as it booted: its first beat is the one the
    /// boot drew, not a relay's kept slot.
    pub(super) fn booted_sleepy(&mut self) {
        if let Some((at, channel)) = self.back.drawn.take() {
            self.set_first_slot(at, channel);
        }
    }

    /// A sleepy node back from a reboot it closed for: with the time away
    /// within the allowance and its anchor's slots timed in the kept
    /// table, it keeps its watches, having missed none, the first widened
    /// as after a miss; else it listens for its anchor (spec "Relay
    /// choice", After a reboot).
    pub(super) fn watches_back(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let keeps = self.back.away.is_some_and(|a| a.keeps_slots());
        let timed = self
            .anchor()
            .and_then(|a| self.neighbours.get(a.id))
            .is_some_and(|n| n.slotted());
        if keeps && timed && !self.config.switches.sleepy_listens {
            // Followed afresh from now, `since` the boot.
            self.anchored(now);
            if let Some(a) = self.sleep_mut().and_then(|s| s.anchor.as_mut()) {
                a.rebooted = true;
            }
        } else {
            self.listen_after_reboot(now, emit);
        }
    }
}

/// The first slot strictly after now, as the time to it and its channel,
/// of a schedule whose slot `ahead` µs from now (negative where it has
/// passed) is on `channel`: stepped on by whole `interval`s, the channel
/// one place each, as a slot's passing steps it.
fn step(ahead: i64, channel: Channel, interval: Duration) -> (Duration, Channel) {
    let every = interval.as_micros().max(1) as i64;
    let k = match ahead > 0 {
        true => 0,
        false => -ahead / every + 1,
    };
    let mut c = channel;
    for _ in 0..k % i64::from(crate::radio::CHANNELS) {
        c = c.next();
    }
    (Duration::from_micros((ahead + k * every) as u64), c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Core;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn ch(i: u8) -> Channel {
        Channel::new(i).unwrap()
    }

    #[test]
    fn a_slot_ahead_stays_on_its_channel() {
        let (d, c) = step(7_000_000, ch(4), ms(10_000));
        assert_eq!((d, c), (ms(7_000), ch(4)));
    }

    #[test]
    fn a_slot_passed_steps_on_by_whole_intervals_and_channels() {
        // 3 − 63 = −60 s, 10 s interval: seven steps to +10 s.
        let (d, c) = step(-60_000_000, ch(12), ms(10_000));
        assert_eq!((d, c), (ms(10_000), ch((12 + 7) % 13)));
        // Exactly on a slot now: the next, never now.
        let (d, c) = step(0, ch(3), ms(10_000));
        assert_eq!((d, c), (ms(10_000), ch(4)));
    }

    #[test]
    fn the_allowance_is_twice_either_way() {
        let a = |s: u64, l: Option<u64>| Away {
            shorter: ms(s),
            longer: l.map(ms),
        };
        assert!(a(1_000, Some(1_250)).keeps_slots());
        assert!(!a(1_000, Some(1_251)).keeps_slots());
        assert!(!a(1_000, None).keeps_slots());
    }

    fn relay(seed: u64) -> Node {
        let config = crate::node::Config {
            node: crate::node::NodeFacts {
                own_reboot: true,
                ..crate::node::NodeFacts::DEFAULT
            },
            ..crate::node::Config::default()
        };
        Node::new(config, seed)
    }

    fn at(t: u64) -> Instant {
        Instant::ZERO + ms(t)
    }

    /// A relay whose slots were kept: the slot pending at the taking, given
    /// strictly after it on its stepped channel.
    #[test]
    fn the_slot_kept_is_strictly_after_the_taking() {
        let mut r = relay(3);
        r.handle(crate::event::Event::Wakeup, at(0), &mut |_| {});
        let s = r.slots().expect("slots");
        // A slot held past its time by a close: kept as the next one.
        let k = r.kept_slot(s.next + ms(1)).unwrap();
        assert_eq!(k.after, s.interval - ms(1));
        assert_eq!(k.channel, s.channel.next());
        let k = r.kept_slot(s.next).unwrap();
        assert_eq!((k.after, k.channel), (s.interval, s.channel.next()));
        let k = r.kept_slot(s.next - ms(1)).unwrap();
        assert_eq!((k.after, k.channel), (ms(1), s.channel));
    }

    /// The kept slot is placed from the instant the time away was measured
    /// to, less its shorter end, and stepped on past the boot, never early;
    /// with the ends wider than the allowance the relay draws its first
    /// slot as at any boot (spec "Heartbeat", first slot).
    #[test]
    fn a_relay_keeps_its_slot_within_the_allowance_and_draws_one_beyond() {
        let kept = KeptSlot {
            after: ms(4_000),
            channel: ch(5),
        };
        let mut kept_beyond = 0;
        for seed in 1..=10 {
            let mut r = relay(seed);
            let interval = heartbeat_interval(r.id, &r.config);
            // 70 s away at the shorter end, measured to 900 ms; the boot,
            // the first event, 200 ms later.
            let away = Away {
                shorter: ms(70_000),
                longer: Some(ms(70_200)),
            };
            r.rebooted(away, Some(kept), at(900));
            r.handle(crate::event::Event::Wakeup, at(1_100), &mut |_| {});
            let got = r.kept_slot(at(1_100)).expect("kept");
            // The taking at 900 − 70 000 ms, the slot 4 s after it.
            let slot0 = 900 * 1_000 - 66_000_000i64;
            let every = interval.as_micros() as i64;
            let k = (1_100_000 - slot0) / every + 1;
            let first = (slot0 + k * every - 1_100_000) as u64;
            assert_eq!(got.after, Duration::from_micros(first), "seed {seed}");
            assert_eq!(got.channel, ch(((5 + k) % 13) as u8), "seed {seed}");

            let wide = Away {
                shorter: ms(70_000),
                longer: Some(ms(70_251)),
            };
            let mut r = relay(seed);
            r.rebooted(wide, Some(kept), at(900));
            r.handle(crate::event::Event::Wakeup, at(1_100), &mut |_| {});
            let drawn = r.kept_slot(at(1_100)).expect("drawn");
            assert!(drawn.after <= interval, "seed {seed}");
            kept_beyond += usize::from(drawn == got);
        }
        assert_eq!(kept_beyond, 0, "beyond the allowance no slot is kept");
    }

    /// A node that kept a relay's slot but boots sleepy does not take it.
    #[test]
    fn a_node_that_boots_sleepy_takes_no_kept_slot() {
        use crate::store::{Role, Stored};
        let kept = KeptSlot {
            after: ms(4_000),
            channel: ch(5),
        };
        let away = Away {
            shorter: ms(1_000),
            longer: Some(ms(1_100)),
        };
        let place = crate::node::Config::default().node.position;
        let stored = Stored {
            home: ch(3),
            place,
            carried: false,
            map_point: false,
            anchor: None,
            role: Role::Sleepy { by_battery: false },
            still_hours: 0,
        };
        for seed in 1..=10 {
            let config = crate::node::Config {
                node: crate::node::NodeFacts {
                    own_reboot: true,
                    stored: Some(stored),
                    ..crate::node::NodeFacts::DEFAULT
                },
                ..crate::node::Config::default()
            };
            let mut r = Node::new(config, seed);
            r.rebooted(away, Some(kept), at(0));
            r.handle(crate::event::Event::Wakeup, at(0), &mut |_| {});
            let power = crate::event::Platform::Power { external: false };
            r.handle(crate::event::Event::Platform(power), at(0), &mut |_| {});
            assert!(r.sleepy(), "seed {seed}");
            // The kept slot would be 3 s after the boot.
            assert_ne!(r.beat_due_at(), at(3_000), "seed {seed}");
        }
    }

    /// A relay that kept its slot and is forced sleepy while it boots
    /// does not take it either.
    #[test]
    fn a_relay_forced_sleepy_as_it_boots_takes_no_kept_slot() {
        use crate::event::{Event, Platform};
        let kept = KeptSlot {
            after: ms(4_000),
            channel: ch(5),
        };
        let away = Away {
            shorter: ms(1_000),
            longer: Some(ms(1_100)),
        };
        for seed in 1..=10 {
            let mut r = relay(seed);
            r.rebooted(away, Some(kept), at(0));
            r.handle(Event::Wakeup, at(0), &mut |_| {});
            let power = Platform::Power { external: true };
            r.handle(Event::Platform(power), at(0), &mut |_| {});
            r.handle(Event::Platform(Platform::ForceRole), at(0), &mut |_| {});
            assert!(r.sleepy() && r.booting(), "seed {seed}");
            // The kept slot would be 3 s after the boot.
            assert_ne!(r.beat_due_at(), at(3_000), "seed {seed}");
        }
    }
}
