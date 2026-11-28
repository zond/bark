//! The first rotation after boot and the choice of home channel (spec
//! "Channel at boot", "Home channel selection").

use super::motion::Motion;
use super::{Anchor, NeighbourCounts, Node, Stage};
use crate::event::{Action, AppEvent, Trace};
use crate::node::{heartbeat_interval, Rng};
use crate::radio::{Channel, CHANNELS};
use crate::tables::busy::{percent, ONE};
use crate::tables::neighbours::Neighbours;
use crate::time::{Duration, Instant};

pub(super) fn random_channel(rng: &mut Rng) -> Channel {
    let fallback = Channel::all().next().expect("the plan has channels");
    Channel::new(rng.range(0, CHANNELS as u64 - 1) as u8).unwrap_or(fallback)
}

/// The node's first rotation (spec "Channel at boot"): when it began, and
/// when it ends while it runs.
#[derive(Clone, Copy, Debug)]
pub(super) struct Boot {
    from: Instant,
    ends: Option<Instant>,
}

impl Boot {
    pub(super) const UNSET: Boot = Boot {
        from: Instant::ZERO,
        ends: None,
    };

    pub(super) fn from(&self) -> Instant {
        self.from
    }

    pub(super) fn ends(&self) -> Option<Instant> {
        self.ends
    }

    pub(super) fn ends_at(&mut self, ends: Instant) {
        self.ends = Some(ends);
    }

    pub(super) fn over(&mut self) {
        self.ends = None;
    }

    pub(super) fn next_wakeup(&self) -> Option<Instant> {
        self.ends
    }

    pub(super) fn due(&self, now: Instant) -> bool {
        self.ends.is_some_and(|t| now >= t)
    }
}

impl<const H: usize, const Q: usize> Node<H, Q> {
    /// Boot: the first rotation begins (spec "Channel at boot").
    pub(super) fn start(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.boot.from = now;
        let ends = self.boot_end(now);
        self.stage = Stage::Booting;
        self.boot.ends_at(ends);
        self.radio.sweep.restart(now);
        // One with no place is carried at none: its first fix is its
        // place, fixed (`relay/motion.rs`).
        if self.motion.placed() && self.config.stored.is_some_and(|s| s.carried) {
            // Still since now: no clock ran while it was off.
            self.motion = Motion::carried_at(self.config.position, now);
        }
        // At a random phase of its interval: nodes that boot together, after
        // a power cut, would otherwise heartbeat in step whenever their
        // intervals have a small common multiple.
        let interval = heartbeat_interval(self.id, &self.config);
        let at = now + self.rng.duration(Duration::ZERO, interval);
        // A sleepy node beats once it has an anchor or its first rotation
        // has ended.
        self.radio.beacon.next_at(at);
        // A boot by a person, not one of its own, begins a burst: a relay's
        // at its first heartbeat, whose slots follow it, a sleepy node's at
        // once (spec "Heartbeat").
        let first = if self.sleepy() { now } else { at };
        if !self.config.restarted && self.begin_burst(first) && !self.sleepy() {
            self.radio.beacon.next_at(Instant::MAX);
        }
        // A sleepy node searches once it is anchorless (`relay/gps.rs`).
        if !self.sleepy() && !self.gps_tracks() {
            self.gps.due(self.sleepy());
        }
        emit(Action::Listen(self.home));
        emit(Action::App(AppEvent::Boot {
            relays: 0,
            ends: Some(ends),
        }));
    }

    /// The relays this node knows: live neighbours that are not sleepy
    /// (spec "Phone link", Status).
    pub fn relays_known(&self, now: Instant) -> u8 {
        let n = self.neighbours.live(now).filter(|(_, n)| n.relay()).count();
        n.min(u8::MAX as usize) as u8
    }

    /// Its live neighbours counted for the screen: heard, heard with
    /// margin (likely, not proven, to hear this node: a heartbeat is one
    /// way), and proven both ways by a message taken (spec "Neighbour table").
    pub fn neighbour_counts(&self, now: Instant) -> NeighbourCounts {
        let floor = self.radio.busy().noise_floor_dbm(self.home);
        let mut c = NeighbourCounts::default();
        for (_, n) in self.neighbours.live(now) {
            c.heard = c.heard.saturating_add(1);
            if Neighbours::has_margin(n, floor) {
                c.strong = c.strong.saturating_add(1);
            }
            if n.taken_at > Instant::ZERO {
                c.both_ways = c.both_ways.saturating_add(1);
            }
        }
        c
    }

    /// End of the first rotation (spec "Channel at boot", "Channel moves").
    pub(super) fn finish_boot(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.stage = Stage::Running;
        self.boot.over();
        emit(Action::App(AppEvent::Boot {
            relays: self.relays_known(now),
            ends: None,
        }));
        let chooses = self.config.home_override.is_none() && self.config.stored.is_none();
        if self.sleepy() {
            if chooses && !self.home_is_quietest() {
                let home = self.quietest();
                self.retune(home, emit);
            }
            if !self.reconsider_anchor(now, emit) {
                self.gps.due(self.sleepy());
                // At a random time within a beat period, so that nodes that
                // boot together do not beat together.
                let at = now + self.rng.duration(Duration::ZERO, self.anchorless_period());
                self.radio.beacon.next_at(at);
            }
            return;
        }
        if chooses && !self.home_is_quietest() {
            let old = self.home;
            let to = self.quietest();
            self.retune(to, emit);
            if self.home != old {
                self.radio.beacon.moved_from(old);
                self.take_listeners(old, now);
            }
        }
    }

    /// Whether the home channel is among the quietest, tied within 0.01
    /// (spec "Channel at boot"): a move costs the neighbours that know the
    /// old channel a rotation.
    pub(super) fn home_is_quietest(&self) -> bool {
        let min = Channel::all()
            .map(|c| self.radio.busy().fraction(c))
            .min()
            .unwrap_or(ONE);
        self.radio.busy().fraction(self.home) <= min.saturating_add(percent(1))
    }

    /// A sleepy node takes back its stored anchor at boot and checks it as
    /// usual (spec "Relay choice").
    pub(super) fn resume_anchor(&mut self, a: Anchor, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.stage = Stage::Running;
        self.boot.over();
        emit(Action::App(AppEvent::Boot {
            relays: 0,
            ends: None,
        }));
        self.set_anchor(Some(a));
        self.anchored();
        // If its boot bursts, the burst goes first, and its heartbeat on
        // the home channel is this beat (`burst_sent`).
        self.radio.beacon.beat(now, 1);
        self.check_anchor(now, emit);
    }

    pub(super) fn retune(&mut self, to: Channel, emit: &mut dyn FnMut(Action)) {
        if to != self.home {
            // What was heard on the old channel says nothing of the new.
            self.radio.sweep.forget_home();
            emit(Action::Trace(Trace::HomeChannelMoved {
                from: self.home,
                to,
            }));
            self.home = to;
            emit(Action::Listen(to));
        }
    }

    /// `argmin busy[c]`, ties within 0.01 broken at random (spec "Channel at boot"),
    /// so nodes that hear nothing do not all pick channel 0.
    pub(super) fn quietest(&mut self) -> Channel {
        let min = Channel::all()
            .map(|c| self.radio.busy().fraction(c))
            .min()
            .unwrap_or(ONE);
        let busy = self.radio.busy();
        let near = |c: &Channel| busy.fraction(*c) <= min.saturating_add(percent(1));
        let count = Channel::all().filter(near).count() as u64;
        let pick = self.rng.range(0, count.saturating_sub(1)) as usize;
        Channel::all().filter(near).nth(pick).unwrap_or(self.home)
    }
}
