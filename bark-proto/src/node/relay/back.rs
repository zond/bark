//! What a reboot the node closed for gives back, and when (spec "Updates
//! over the mesh", the install): the time away, once, as its two ends; a
//! relay's slots; a sleepy node's watches (spec "Heartbeat", first slot;
//! "Relay choice", After a reboot).

use super::anchor::Follow;
use super::Node;
use crate::event::Action;
use crate::node::heartbeat_interval;
use crate::radio::{Channel, CHANNELS};
use crate::tables::neighbours::NEIGHBOURS;
use crate::time::{Duration, Instant};

/// The time away from the taking to the moment it is given, at its two
/// ends: measured, the measurement less and plus its error; bounded,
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
    /// The time away not known: only the time since the clock's start.
    pub const fn unknown(since_start: Duration) -> Away {
        Away {
            shorter: since_start,
            longer: None,
        }
    }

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

/// A relay's next slot kept across a reboot: `after` the moment it was
/// taken, rounded up, and its channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptSlot {
    /// From the taking to the slot.
    pub after: Duration,
    /// That slot's channel.
    pub channel: Channel,
}

/// What the driver gives back across a reboot, and whether it has yet.
#[derive(Clone, Copy, Debug)]
pub(super) struct Back {
    /// The driver gives the kept state later: until it is applied the node
    /// sets no first slot and begins no listen for its anchor.
    awaits: bool,
    /// The time away, which `remember` and `put_back` age by.
    away: Option<Away>,
    /// Given and to apply at the next event, with the slot kept.
    pending: Option<Option<KeptSlot>>,
    /// Where each neighbour entry kept in a slot was put back, which the
    /// records' tried sets kept name it by: a neighbour heard while the
    /// node waited may hold its slot (`remember`).
    pub(super) slots: [Option<u8>; NEIGHBOURS],
}

impl Back {
    pub(super) const NONE: Back = Back {
        awaits: false,
        away: None,
        pending: None,
        slots: [None; NEIGHBOURS],
    };
}

impl Node {
    /// The driver will give the kept state with [`Node::rebooted`] later,
    /// as once the board's clock chip has been read: until then the node
    /// sets no first slot and a sleepy node begins no listen for its
    /// anchor. Call before the first event.
    pub fn awaits_kept(&mut self) {
        self.back.awaits = true;
    }

    /// Whether the node waits for the kept state ([`Node::awaits_kept`]).
    pub(super) fn awaiting_kept(&self) -> bool {
        self.back.awaits
    }

    /// The kept state is given and waits for the next event.
    pub(super) fn back_pending(&self) -> bool {
        self.back.pending.is_some()
    }

    /// A relay's next slot at the taking, `now`, and its channel: none for
    /// a sleepy node, nor for one with no slots yet. A burst moves no
    /// slot.
    pub fn kept_slot(&self, now: Instant) -> Option<KeptSlot> {
        let s = self.slots()?;
        Some(KeptSlot {
            after: s.next.since(now),
            channel: s.channel,
        })
    }

    /// The time away, given once after the reboot, before
    /// [`Node::remember`] and [`Node::put_back`], with the relay's slot
    /// kept. The node applies it at its next event, when what it kept is
    /// back.
    pub fn rebooted(&mut self, away: Away, slot: Option<KeptSlot>, _now: Instant) {
        self.back.away = Some(away);
        self.back.pending = Some(slot);
    }

    /// The time away's longer end, which every age takes: `None` before
    /// it is given or where it is not known.
    pub(super) fn away_longer(&self) -> Option<Duration> {
        self.back.away.and_then(|a| a.longer)
    }

    /// The kept state given at [`Node::rebooted`], applied at `now`, after
    /// the entries and the messages: a relay's first slot, the kept one
    /// stepped on where the time away keeps the slots, else, if it waited,
    /// drawn now; a sleepy node's watches or its listen.
    pub(super) fn apply_back(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(slot) = self.back.pending.take() else {
            return;
        };
        let away = self.back.away.unwrap_or(Away::unknown(Duration::ZERO));
        let waited = core::mem::replace(&mut self.back.awaits, false);
        if self.sleepy() {
            if waited {
                self.watches_back(now, emit);
            }
            return;
        }
        let interval = heartbeat_interval(self.id, &self.config);
        let first = match slot.filter(|_| away.keeps_slots()) {
            Some(s) => {
                let (d, c) = step_on(s, away.shorter, interval);
                Some((d, Some(c)))
            }
            None if waited => Some((self.rng.duration(Duration::ZERO, interval), None)),
            None => None,
        };
        if let Some((d, channel)) = first {
            self.set_first_slot(d, channel, now);
        }
    }

    /// A sleepy node back from a reboot it closed for: with the time away
    /// within the allowance and its anchor's slots timed in the kept
    /// table, it keeps its watches, its misses counted from one; else it
    /// listens for its anchor (spec "Relay choice", After a reboot).
    pub(super) fn watches_back(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let keeps = self.back.away.is_some_and(|a| a.keeps_slots());
        let timed = self
            .anchor()
            .and_then(|a| self.neighbours.get(a.id))
            .is_some_and(|n| n.slotted);
        if keeps && timed && !self.config.switches.sleepy_listens {
            self.anchored(now);
            if let Some(a) = self.sleep_mut().and_then(|s| s.anchor.as_mut()) {
                if let Follow::Asleep { missed, since, .. } = &mut a.follow {
                    *missed = 1;
                    *since = now;
                }
                a.rebooted = true;
            }
        } else {
            self.listen_after_reboot(now, emit);
        }
    }
}

/// The first slot after now, as the time to it and its channel, from `slot` kept
/// `away` before (the shorter end): stepped on by whole `interval`s, its
/// channel one place each.
fn step_on(slot: KeptSlot, away: Duration, interval: Duration) -> (Duration, Channel) {
    let ahead = slot.after.as_micros() as i128 - away.as_micros() as i128;
    let every = interval.as_micros().max(1) as i128;
    let k = match ahead > 0 {
        true => 0,
        false => -ahead / every + 1,
    };
    let at = ahead + k * every;
    let i = (i128::from(slot.channel.index()) + k) % i128::from(CHANNELS);
    let channel = Channel::new(i as u8).unwrap_or(slot.channel);
    (Duration::from_micros(at as u64), channel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_slot_ahead_stays_on_its_channel() {
        let s = KeptSlot {
            after: ms(9_000),
            channel: Channel::new(4).unwrap(),
        };
        let (d, c) = step_on(s, ms(2_000), ms(10_000));
        assert_eq!(d, ms(7_000));
        assert_eq!(Some(c), Channel::new(4));
    }

    #[test]
    fn a_slot_passed_steps_on_by_whole_intervals_and_channels() {
        let s = KeptSlot {
            after: ms(3_000),
            channel: Channel::new(12).unwrap(),
        };
        // 63 s away, 10 s interval: 3 − 63 = −60 s, seven steps to +10 s.
        let (d, c) = step_on(s, ms(63_000), ms(10_000));
        assert_eq!(d, ms(10_000));
        assert_eq!(Some(c), Channel::new((12 + 7) % 13));
        // Exactly on a slot now: the next, never now.
        let (d, _) = step_on(s, ms(13_000), ms(10_000));
        assert_eq!(d, ms(10_000));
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

    fn wake(r: &mut Node, now: Instant) {
        use crate::node::Core;
        r.handle(crate::event::Event::Wakeup, now, &mut |_| {});
    }

    /// A relay that waits for what it kept sets no slot until it is given,
    /// then takes the kept one, stepped on by whole intervals with its
    /// channel, never early; with wider ends it draws one within an
    /// interval (spec "Heartbeat", first slot).
    #[test]
    fn a_relay_waits_then_keeps_its_slot_or_draws_one() {
        use crate::node::Core;
        let at = |t: u64| Instant::ZERO + ms(t);
        for seed in 1..=10 {
            let mut r = relay(seed);
            r.awaits_kept();
            wake(&mut r, at(100));
            assert_eq!(r.kept_slot(at(100)), None, "no slot while it waits");
            let interval = heartbeat_interval(r.id, &r.config);
            let kept = KeptSlot {
                after: ms(4_000),
                channel: Channel::new(5).unwrap(),
            };
            // 70 s away at the shorter end, 70.2 s at the longer.
            let away = Away {
                shorter: ms(70_000),
                longer: Some(ms(70_200)),
            };
            r.rebooted(away, Some(kept), at(900));
            assert_eq!(r.next_wakeup(), Some(Instant::ZERO), "applied at once");
            wake(&mut r, at(900));
            let got = r.kept_slot(at(900)).expect("kept");
            // The taking 70 s before now, the slot 4 s after it, stepped.
            let behind: i64 = 66_000_000;
            let every = interval.as_micros() as i64;
            let k = behind / every + 1;
            let first = (k * every - behind) as u64;
            assert_eq!(got.after, Duration::from_micros(first), "seed {seed}");
            assert_eq!(
                got.channel,
                Channel::new(((5 + k) % 13) as u8).unwrap(),
                "seed {seed}"
            );

            let mut r = relay(seed);
            r.awaits_kept();
            wake(&mut r, at(100));
            let wide = Away {
                shorter: ms(70_000),
                longer: Some(ms(70_300)),
            };
            r.rebooted(wide, Some(kept), at(900));
            wake(&mut r, at(900));
            let got = r.kept_slot(at(900)).expect("drawn");
            assert!(got.after <= interval, "seed {seed}");
        }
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
}
