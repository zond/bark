//! A sleepy node's anchor, beat and duty-cycled receive (spec
//! "Sleepy nodes", "Relay choice", "Beats", "Sleepy nodes alone",
//! "Delivery").
//!
//! The radio may receive duty-cycled (`docs/core-interface.md`, "Radio",
//! rule 10) whenever the node has nothing under way and is neither in a
//! window, nor in its burst, nor listening to watch, choose or check its
//! anchor, until it next needs the radio. With [`Switches::sleepy_listens`],
//! a research switch, it never does.

use super::{Anchor, Node, Stage, Timer};
use crate::event::{Action, AnchorlessWhy, CheckWhy, Checked, ListenWhy, Listened, Trace};
use crate::ids::NodeId;
use crate::node::{heartbeat_interval, heartbeat_lag, CheckStart, BURST_CLEAR};
use crate::radio::{time_on_air, CHANNELS, MIN_PREAMBLE_SYMBOLS};
use crate::sniff::anchorless_beat_period;
use crate::tables::neighbours::{Neighbour, Neighbours, BEATS};
use crate::time::{earlier, Duration, Instant};
use crate::wire::{HEARTBEAT_MAX, TIMING_UNIT};

/// How much stronger, in averaged RSSI, another node must be to take a
/// sleepy node from its anchor: two standard deviations of the difference
/// of two-heartbeat means under 4 dB fading (spec "Relay choice").
pub const SWITCH_MARGIN_DB: f32 = 8.0;

/// The most a node's clock may run fast or slow of a rate all nodes
/// share, ppm, so that two part by up to twice it (spec "Heartbeat",
/// roadmap D230). Boards built alike share an offset from true time, which
/// cancels; the 32.768 kHz crystal's tolerance and its slowing in the cold,
/// up to 0.04 ppm/°C² from a 20–30 °C turnover (NDK NX2012SE datasheet),
/// do not.
pub const CLOCK_DRIFT_PPM: u64 = 100;

/// How far two clocks, each within [`CLOCK_DRIFT_PPM`] of the shared rate,
/// drift apart over `d`.
pub(super) fn drift(d: Duration) -> Duration {
    Duration::from_micros(d.as_micros() * 2 * CLOCK_DRIFT_PPM / 1_000_000)
}

/// A sleepy node's anchor, and how it follows it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Anchored {
    pub(super) anchor: Anchor,
    /// When it last heard a frame of the anchor: its entry's when taken,
    /// the boot after a reboot.
    pub(super) heard_at: Instant,
    pub(super) follow: Follow,
}

impl Anchored {
    /// `anchor`, heard at `now`, whose slots are not known: missed first
    /// a worst-case `rotation` later.
    pub(super) fn new(anchor: Anchor, now: Instant, rotation: Duration) -> Anchored {
        Anchored {
            anchor,
            heard_at: now,
            follow: Follow::Asleep {
                expect: Expect::Rotation {
                    ends: now + rotation,
                },
                missed: false,
                others: false,
            },
        }
    }
}

/// How a sleepy node follows its anchor (spec "Relay choice").
#[derive(Clone, Copy, Debug)]
pub(super) enum Follow {
    /// The first choice's listen, begun at `since`: awake, it counts no
    /// miss.
    Choose { since: Instant },
    /// It watches for the anchor's heartbeat, or counts rotations;
    /// `missed`, it missed the last; `others`, its last check heard a
    /// relay that holds mail but not the anchor, of which it has heard no
    /// frame since.
    Asleep {
        expect: Expect,
        missed: bool,
        others: bool,
    },
    /// It checks its anchor, from `began`, by a burst owed, going or
    /// running, whose end decides; `others` as asleep, of the check
    /// before.
    Check { began: Instant, others: bool },
    /// With no place, its listen heard no relay that holds mail: it keeps
    /// its anchor and counts no miss until it hears a frame or gains a
    /// place.
    Unheard { expect: Expect },
    /// It listens a worst-case rotation for the anchor, from `since`.
    Listen { since: Instant },
}

/// When the anchor's next heartbeat is expected on this node's channel.
#[derive(Clone, Copy, Debug)]
pub(super) enum Expect {
    /// At `at`, the clocks' drift reckoned from `base`, when the last was
    /// expected.
    Watch { at: Instant, base: Instant },
    /// Its slots are not known: it is missed once a worst-case rotation,
    /// the next ending at `ends` (spec "Relay choice", asleep).
    Rotation { ends: Instant },
}

impl<const H: usize, const Q: usize> Node<H, Q> {
    /// How often a sleepy node without an anchor beats, at most (spec
    /// "Sleepy nodes alone").
    pub(super) fn anchorless_period(&self) -> Duration {
        anchorless_beat_period(self.config.numbers.delivery_ttl)
    }

    /// Whether the radio may receive duty-cycled at `now`. Only a node with
    /// an anchor has windows: one without is always sent the long preamble.
    /// Its burst's answers come with the ordinary preamble.
    pub(super) fn may_sniff(&self, now: Instant) -> bool {
        let Some(s) = self.sleep() else {
            return false;
        };
        let window = s.anchor.is_some() && now < s.awake_until;
        !self.config.switches.sleepy_listens
            && self.stage == Stage::Running
            && !window
            && !self.burst_runs(now)
            && self.choice_ends().is_none()
            && !self.checking()
            && self.radio_free()
            && self.watching(now).is_none()
    }

    pub(super) fn follow(&self) -> Option<Follow> {
        Some(self.sleep()?.anchor?.follow)
    }

    fn follow_mut(&mut self) -> Option<&mut Follow> {
        Some(&mut self.sleep_mut()?.anchor.as_mut()?.follow)
    }

    /// When the listen for the anchor began, while it listens.
    pub(super) fn listen_since(&self) -> Option<Instant> {
        match self.follow()? {
            Follow::Listen { since } => Some(since),
            _ => None,
        }
    }

    /// Whether it listens for its anchor.
    fn listens_for_anchor(&self) -> bool {
        self.listen_since().is_some()
    }

    /// Whether it checks its anchor.
    pub(super) fn checking(&self) -> bool {
        matches!(self.follow(), Some(Follow::Check { .. }))
    }

    /// When the listen for the anchor ends.
    pub(super) fn listen_ends(&self) -> Option<Instant> {
        Some(self.listen_since()? + self.config.numbers.boot_listen)
    }

    /// When the first choice's listen ends, to choose again.
    pub(super) fn choice_ends(&self) -> Option<Instant> {
        match self.follow()? {
            Follow::Choose { since, .. } => Some(since + self.config.numbers.boot_listen),
            _ => None,
        }
    }

    /// Whether each part of the anchor's follow that ends of its own accord
    /// has its due time, but while a burst holds it back, whose own times
    /// wake the core: the choice, the listen, and the next miss, which a
    /// node asleep always has. Only a node with no place waits unheard,
    /// as a place gained ends the wait.
    pub(super) fn follow_timed(&self) -> bool {
        let Some(f) = self.follow() else {
            return true;
        };
        let held = self.choice_after(Instant::ZERO).is_none();
        let timed = |t: Timer| held || self.at(t).is_some();
        let choice = !matches!(f, Follow::Choose { .. }) || timed(Timer::AnchorChoice);
        let listen = !self.listens_for_anchor() || timed(Timer::AnchorListen);
        // A check ends with its burst, whose own times wake the core.
        let check = !self.checking() || self.bursting();
        let asleep = matches!(f, Follow::Asleep { .. } | Follow::Unheard { .. });
        let missed =
            !asleep || self.config.switches.sleepy_listens || self.at(Timer::AnchorWatch).is_some();
        let unheard = !matches!(f, Follow::Unheard { .. }) || !self.motion.placed();
        choice && listen && check && missed && unheard
    }

    /// When the window, or the watch for the anchor's heartbeat, opens or
    /// closes next.
    pub(super) fn window_ends(&self) -> Option<Instant> {
        self.sleep()?.window_ends
    }

    /// Until when a sleepy node listens after its beat or a message it
    /// took.
    pub(super) fn awake_until(&mut self, t: Instant) {
        if let Some(s) = self.sleep_mut() {
            s.awake_until = t;
        }
    }

    pub(super) fn awake_until_at_least(&mut self, t: Instant) {
        if let Some(s) = self.sleep_mut() {
            s.awake_until = s.awake_until.max(t);
        }
    }

    /// The core used the radio, which ends a duty-cycled receive
    /// (`docs/core-interface.md`, "Radio", rule 10).
    pub(super) fn radio_used(&mut self) {
        if let Some(s) = self.sleep_mut() {
            s.sniff_until = None;
        }
    }

    /// What it expects of its anchor's heartbeats, while it watches for
    /// them: not while it listens.
    fn expect(&self) -> Option<Expect> {
        match self.follow()? {
            Follow::Unheard { expect } | Follow::Asleep { expect, .. } => Some(expect),
            Follow::Choose { .. } | Follow::Check { .. } | Follow::Listen { .. } => None,
        }
    }

    /// When the anchor's next heartbeat is expected on this channel.
    pub(super) fn watch_at(&self) -> Option<Instant> {
        match self.expect()? {
            Expect::Watch { at, .. } => Some(at),
            Expect::Rotation { .. } => None,
        }
    }

    /// It now expects `e`, and has missed none; only asleep, not while it
    /// listens.
    fn set_expect(&mut self, e: Expect) {
        match self.follow_mut() {
            Some(Follow::Asleep { expect, missed, .. }) => {
                *expect = e;
                *missed = false;
            }
            Some(Follow::Unheard { expect }) => *expect = e,
            Some(Follow::Choose { .. } | Follow::Check { .. } | Follow::Listen { .. }) | None => {}
        }
    }

    /// When a sleepy node next needs its radio of its own accord: its
    /// next beat, or the next offer of a message it waits to send.
    pub(super) fn radio_due(&self) -> Instant {
        let beat = self.beat_due_at();
        let due = self.forwarding.wake.map_or(beat, |t| t.min(beat));
        self.watch().map_or(due, |(from, _)| due.min(from))
    }

    /// When a sleepy node listens for its anchor's next heartbeat: from as
    /// early as it can come to as late (spec "Relay choice", asleep).
    pub(super) fn watch(&self) -> Option<(Instant, Instant)> {
        let Expect::Watch { at, base } = self.expect()? else {
            return None;
        };
        Some(self.watch_of(at, base))
    }

    /// The watch for the heartbeat expected at `at`, the clocks' drift
    /// reckoned from `base`.
    fn watch_of(&self, at: Instant, base: Instant) -> (Instant, Instant) {
        let drift = drift(at.since(base));
        // It may carry the update's section.
        let airtime = time_on_air(HEARTBEAT_MAX as u8, MIN_PREAMBLE_SYMBOLS);
        // The time expected is known to a unit.
        (
            at - TIMING_UNIT - drift.mul(3),
            at + drift + heartbeat_lag(&self.config) + airtime,
        )
    }

    /// The watch for the anchor's heartbeat, if it is open at `now`.
    pub(super) fn watching(&self, now: Instant) -> Option<(Instant, Instant)> {
        self.watch().filter(|&(from, to)| now >= from && now < to)
    }

    /// The anchor a sleepy node watches for, if it watches: not while it
    /// checks or listens for its anchor.
    fn watched(&self) -> Option<Anchor> {
        let keeps =
            !self.config.switches.sleepy_listens && !self.listens_for_anchor() && !self.checking();
        self.anchor().filter(|_| keeps)
    }

    /// When the next miss is counted, asleep: where the watch open now or
    /// next closes, or a rotation ends.
    pub(super) fn anchor_watch_at(&self) -> Option<Instant> {
        self.watched()?;
        match self.expect()? {
            Expect::Watch { .. } => self.watch().map(|(_, to)| to),
            Expect::Rotation { ends } => Some(ends),
        }
    }

    /// Count each watch closed without the anchor's heartbeat, which is
    /// then expected a rotation of its slots later, and each worst-case
    /// rotation without its slots known; the second missed in a row begins
    /// a check of the anchor (spec "Relay choice").
    pub(super) fn watch_anchor(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(a) = self.watched() else {
            return;
        };
        let rotation = heartbeat_interval(a.id, &self.config).mul(CHANNELS as u64);
        while self.anchor_watch_at().is_some_and(|t| now >= t) {
            if let Some((from, to)) = self.watch() {
                emit(Action::Trace(Trace::AnchorWatch {
                    heard: false,
                    offset_us: 0,
                    listened: to.since(from),
                }));
            }
            let again = match self.follow_mut() {
                Some(Follow::Asleep { missed, .. }) => core::mem::replace(missed, true),
                Some(Follow::Unheard { .. }) => false,
                Some(Follow::Choose { .. } | Follow::Check { .. } | Follow::Listen { .. })
                | None => return,
            };
            if again {
                self.begin_check(CheckWhy::Missed, now, emit);
                return;
            }
            self.expect_later(rotation);
        }
    }

    /// The anchor's next heartbeat is expected a `rotation` of its slots
    /// later, or, its slots not known, the next miss is a worst-case
    /// rotation later.
    fn expect_later(&mut self, rotation: Duration) {
        let worst = self.config.numbers.boot_listen;
        if let Some(Follow::Asleep { expect, .. } | Follow::Unheard { expect }) = self.follow_mut()
        {
            match expect {
                Expect::Watch { at, .. } => *at += rotation,
                Expect::Rotation { ends } => *ends += worst,
            }
        }
    }

    /// What it expects of the anchor afresh at `now`, from its entry: a
    /// watch once it knows its slots, the first closing after `now`, else
    /// a miss a worst-case rotation from `now`. A node that never sleeps
    /// keeps no watch.
    fn expect_from_entry(&self, now: Instant) -> Expect {
        let rotation = Expect::Rotation {
            ends: now + self.config.numbers.boot_listen,
        };
        let watches = !self.config.switches.sleepy_listens;
        let Some(a) = self.anchor().filter(|_| watches) else {
            return rotation;
        };
        let interval = heartbeat_interval(a.id, &self.config);
        match self.neighbours.get(a.id) {
            Some(n) if n.slotted => {
                let mut at = Neighbours::next_beat(n, interval, self.home);
                // A slot that came to this channel before the node
                // listened here, as after it followed its anchor to a new
                // one, is no miss.
                while now >= self.watch_of(at, n.beat_at).1 {
                    at += interval.mul(CHANNELS as u64);
                }
                Expect::Watch {
                    at,
                    base: n.beat_at,
                }
            }
            _ => rotation,
        }
    }

    /// A frame decoded from `sender` at `now`: if it is the anchor's, it
    /// was heard then, and another relay heard in the last check without
    /// it counts no more (spec "Relay choice").
    pub(super) fn frame_heard(&mut self, sender: NodeId, now: Instant) {
        if let Some(a) = self.sleep_mut().and_then(|s| s.anchor.as_mut()) {
            if a.anchor.id == sender {
                a.heard_at = now;
                if let Follow::Asleep { others, .. } | Follow::Check { others, .. } = &mut a.follow
                {
                    *others = false;
                }
            }
        }
    }

    /// A node with no place whose listen heard no relay heard a frame or
    /// gained a place: it counts its anchor's misses again (spec "Relay
    /// choice").
    pub(super) fn unheard_ends(&mut self) {
        if let Some(f) = self.follow_mut() {
            if let Follow::Unheard { expect } = *f {
                *f = Follow::Asleep {
                    expect,
                    missed: false,
                    others: false,
                };
            }
        }
    }

    /// Whether the anchor's last heartbeat had neither the carried nor the
    /// sleepy flag; a check or a listen keeps it only then (spec "Relay
    /// choice").
    pub(super) fn anchor_holds_mail(&self) -> bool {
        self.anchor()
            .and_then(|a| self.neighbours.get(a.id))
            .is_none_or(|n| n.holds_mail())
    }

    /// A heartbeat of the anchor that times its slots was heard, and its
    /// neighbour entry holds them: the watch expects the next on this
    /// channel by it, heard in the watch or out of it, and counts its
    /// misses afresh. A listen that goes on keeps no watch (spec "Relay
    /// choice").
    pub(super) fn anchor_timed(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(a) = self.anchor() else { return };
        if self.anchor_holds_mail() {
            // Heard while it listens: it is there (spec "Relay choice").
            self.listen_over(Listened::Heard, None, now, emit);
        }
        let interval = heartbeat_interval(a.id, &self.config);
        let watch = self
            .watched()
            .and_then(|_| self.neighbours.by_id(a.id))
            .map(|(_, n)| Expect::Watch {
                at: Neighbours::next_beat(n, interval, self.home),
                base: n.beat_at,
            });
        if let Some(w) = watch {
            self.set_expect(w);
        }
    }

    /// Tell the driver the radio may receive duty-cycled, if it may and
    /// has not been told.
    pub(super) fn sniff(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let watch = self.watch();
        let choice = self.choice_ends();
        let Some(s) = self.sleep_mut() else {
            return;
        };
        if s.sniff_until.is_some_and(|t| t > now) {
            return;
        }
        // The ends of the windows, and the start of the next watch for the
        // anchor's heartbeat, need the core.
        s.window_ends = None;
        if s.anchor.is_some() {
            let ahead = |t: Option<Instant>| t.filter(|&t| t > now);
            s.window_ends = earlier(
                earlier(ahead(Some(s.awake_until)), ahead(choice)),
                earlier(ahead(watch.map(|w| w.0)), ahead(watch.map(|w| w.1))),
            );
        }
        if !self.may_sniff(now) {
            return;
        }
        let until = self.radio_due();
        if until > now {
            if let Some(s) = self.sleep_mut() {
                s.sniff_until = Some(until);
            }
            emit(Action::Sniff(until));
        }
    }

    /// This node has answered a DATA addressed to it: it listens one
    /// hand-over for the next (spec "Delivery").
    pub(super) fn took(&mut self, now: Instant) {
        self.awake_until(now + self.heard.params().linger);
    }

    /// Choose or keep a sleepy node's anchor, and follow its home channel
    /// (spec "Relay choice"): the first choice, made at once and again at
    /// its listen's end; leaving an anchor that holds mail no more; and
    /// following one that does, or moving from it to a much stronger
    /// relay. Returns whether the anchor changed.
    pub(super) fn reconsider_anchor(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        if !self.sleepy() || self.stage != Stage::Running {
            return false;
        }
        // The choice after the first anchor is made when its time comes,
        // whether or not the anchor is still in the table: left for later,
        // its time would wake the node at once, again and again.
        let chosen = self.choice_ends().is_some_and(|t| now >= t);
        if chosen {
            self.choice_made(now);
        }
        let Some(a) = self.anchor() else {
            return self.first_anchor(now, emit);
        };
        // An anchor with no entry, as after a reboot, has no level to
        // compare: only a check or a listen moves the node from it.
        let Some(current) = self.neighbours.get(a.id).copied() else {
            return false;
        };
        if !current.holds_mail() {
            return self.anchor_left(&current, now, emit);
        }
        let to = match chosen {
            // The first choice: without the margin, as few can have its
            // address yet.
            true => self
                .strongest_relay(Some(current.id), 0, now)
                .filter(|b| b.rssi > current.rssi),
            false => self
                .strongest_relay(Some(current.id), BEATS, now)
                .filter(|b| b.rssi >= current.rssi + SWITCH_MARGIN_DB),
        };
        match to {
            Some(to) => {
                // A move ends a check or a listen under way.
                match self.follow() {
                    Some(Follow::Check { .. }) => {
                        self.check_over(Checked::Took, Some(to), now, emit)
                    }
                    Some(Follow::Listen { .. }) => {
                        self.listen_over(Listened::Took, Some(to), now, emit)
                    }
                    _ => self.take_anchor(&to, now, emit),
                }
                true
            }
            None => {
                self.follow_anchor(&current, now, emit);
                false
            }
        }
    }

    /// The strongest relay live at `now` that holds mail, but `except`,
    /// heard over at least `beats` heartbeats. Any node that is neither
    /// sleepy nor carried can hold a sleepy node's messages.
    fn strongest_relay(
        &self,
        except: Option<NodeId>,
        beats: u8,
        now: Instant,
    ) -> Option<Neighbour> {
        self.neighbours
            .live(now)
            .map(|(_, n)| n)
            .filter(|n| n.holds_mail() && Some(n.id) != except && n.beats >= beats)
            .max_by(|a, b| a.rssi.total_cmp(&b.rssi))
            .copied()
    }

    /// A node without an anchor takes the strongest relay it knows that
    /// holds mail, and listens a worst-case rotation before it chooses
    /// again (spec "Relay choice", first choice).
    fn first_anchor(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        let Some(to) = self.strongest_relay(None, 0, now) else {
            return false;
        };
        let chooses = !self.config.switches.sleepy_listens;
        self.take(&to, chooses, now, emit);
        true
    }

    /// A node that turns sleepy takes the strongest relay it knows that
    /// holds mail as its anchor and checks it at once; with none it is in
    /// anchorless mode, which the caller sees as `false`
    /// (spec "Sleepy nodes").
    pub(super) fn anchor_turned_sleepy(
        &mut self,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let Some(to) = self.strongest_relay(None, 0, now) else {
            return false;
        };
        self.take_anchor(&to, now, emit);
        self.begin_check(CheckWhy::TurnedSleepy, now, emit);
        true
    }

    /// The anchor `current` holds mail no more, carried or sleepy: another
    /// at once if one is live, else a check, which keeps no such anchor. A
    /// node in its first choice, a check or a listen goes on, and its end
    /// decides (spec "Relay choice").
    fn anchor_left(
        &mut self,
        current: &Neighbour,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let deciding = matches!(
            self.follow(),
            Some(Follow::Choose { .. } | Follow::Check { .. } | Follow::Listen { .. })
        );
        if deciding {
            return false;
        }
        let to = self.strongest_relay(None, 0, now);
        if current.carried {
            emit(Action::Trace(Trace::AnchorCarried));
        }
        match to {
            Some(to) => self.take_anchor(&to, now, emit),
            None if self.config.switches.sleepy_listens => {
                self.leave_anchor(AnchorlessWhy::AnchorLeft, now, emit)
            }
            None => self.begin_check(CheckWhy::AnchorLeft, now, emit),
        }
        to.is_some()
    }

    /// The anchor `current` is kept: follow it to a new home and to a new
    /// position.
    fn follow_anchor(&mut self, current: &Neighbour, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.set_anchor(
            Some(Anchor {
                id: current.id,
                position: current.position,
            }),
            now,
        );
        if current.home == self.home || self.config.switches.home_override.is_some() {
            return;
        }
        self.retune(current.home, now, emit);
        // Its slots come to this channel at another time, which the entry
        // gives (spec "Relay choice", asleep).
        if let Some(Expect::Watch { .. }) = self.expect() {
            self.set_expect(self.expect_from_entry(now));
        }
        // Its holder learns the new channel only from a beat there, and
        // every node of the anchor follows on the same heartbeat: spread
        // the beats (spec "Beats").
        let soon = now
            + self
                .rng
                .duration(Duration::ZERO, self.config.numbers.heartbeat_max);
        self.radio.beacon.beat_by(soon);
    }

    /// The first choice is made at `now`: the node sleeps, and counts its
    /// anchor's misses from here.
    fn choice_made(&mut self, now: Instant) {
        let expect = self.expect_from_entry(now);
        if let Some(f) = self.follow_mut() {
            if let Follow::Choose { .. } = f {
                *f = Follow::Asleep {
                    expect,
                    missed: false,
                    others: false,
                };
            }
        }
    }

    /// Make `to` the anchor: listen on its home, and beat there at once.
    pub(super) fn take_anchor(
        &mut self,
        to: &Neighbour,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        self.take(to, false, now, emit);
    }

    /// Make `to` the anchor, its first if `first`, whose choice is made
    /// after a worst-case rotation's listen (spec "Relay choice").
    fn take(&mut self, to: &Neighbour, first: bool, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.set_anchor(
            Some(Anchor {
                id: to.id,
                position: to.position,
            }),
            now,
        );
        if let Some(f) = self.follow_mut().filter(|_| first) {
            *f = Follow::Choose { since: now };
        }
        if self.config.switches.home_override.is_none() {
            self.retune(to.home, now, emit);
        }
        if self.sleep().is_some_and(|s| s.sniff_until.is_some()) {
            // It receives duty-cycled no longer, and listens now to choose.
            emit(Action::Listen(self.home));
        }
        // Heard at once and again soon by the new holder.
        self.radio.beacon.beat(now, 1);
        self.gps_anchored(now, emit);
        self.anchored(now);
    }

    /// The anchor was chosen or confirmed: it follows it afresh.
    pub(super) fn anchored(&mut self, now: Instant) {
        self.follow_afresh(false, now);
    }

    /// Follow the anchor afresh from its entry, missing none; `unheard`,
    /// as a node with no place whose listen heard no relay. A first choice
    /// under way goes on. A sleepy node keeps its anchor's entry whatever
    /// its age (spec "Relay choice").
    fn follow_afresh(&mut self, unheard: bool, now: Instant) {
        let expect = self.expect_from_entry(now);
        if let Some(f) = self.follow_mut() {
            *f = match *f {
                Follow::Choose { since } => Follow::Choose { since },
                _ if unheard => Follow::Unheard { expect },
                Follow::Asleep { .. }
                | Follow::Unheard { .. }
                | Follow::Check { .. }
                | Follow::Listen { .. } => Follow::Asleep {
                    expect,
                    missed: false,
                    others: false,
                },
            };
        }
        self.pin_anchor();
    }

    /// A sleepy node keeps its anchor's entry whatever its age (spec
    /// "Relay choice").
    fn pin_anchor(&mut self) {
        let keep = self.anchored_sleepy() && !self.config.switches.sleepy_listens;
        self.neighbours
            .pin(self.anchor().filter(|_| keep).map(|a| a.id));
    }

    /// A sleepy node's anchor is `anchor`; a relay has none. The node
    /// works by its address, so the plane follows it. The same anchor
    /// moved keeps the wait its silence began.
    pub(super) fn set_anchor(&mut self, anchor: Option<Anchor>, now: Instant) {
        let was = self.address();
        let id = anchor.map(|a| a.id);
        if self.anchor().map(|a| a.id) != id {
            self.anchor_wait_ends(now);
        }
        // Another anchor was last heard when its entry was, or, with none,
        // as after a reboot, it is heard from now.
        let heard_at = id
            .and_then(|id| self.neighbours.get(id))
            .map_or(now, |n| n.last_heard);
        let rotation = self.config.numbers.boot_listen;
        if let Some(s) = self.sleep_mut() {
            s.anchor = match (s.anchor, anchor) {
                // The same follow, of an anchor that moved.
                (Some(a), Some(anchor)) if a.anchor.id == anchor.id => {
                    Some(Anchored { anchor, ..a })
                }
                // The same follow, of another.
                (Some(a), Some(anchor)) => Some(Anchored {
                    anchor,
                    heard_at,
                    ..a
                }),
                (None, Some(anchor)) => Some(Anchored {
                    heard_at,
                    ..Anchored::new(anchor, now, rotation)
                }),
                (_, None) => None,
            };
        }
        if self.address() != was {
            self.replane();
        }
    }

    /// Give up the anchor, if any, with no other to take, for `why`: the
    /// node is anchorless (spec "Sleepy nodes alone") and beats at once.
    pub(super) fn leave_anchor(
        &mut self,
        why: AnchorlessWhy,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        self.set_anchor(None, now);
        self.pin_anchor();
        self.gps_due();
        self.radio.beacon.beat(now, 0);
        emit(Action::Trace(Trace::Anchorless { why }));
    }

    /// Check the anchor (spec "Relay choice"): by a burst, served by one
    /// owed or running already, else its own within a burst's time on a
    /// clear band; a node with no place, which may not send, listens
    /// instead. Not during the first choice, which listens already and
    /// whose end decides, nor during a check or a listen.
    pub(super) fn begin_check(
        &mut self,
        why: CheckWhy,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        if self.config.switches.sleepy_listens {
            return;
        }
        let others = match self.follow() {
            Some(Follow::Asleep { others, .. }) => others,
            Some(Follow::Unheard { .. }) => false,
            Some(Follow::Choose { .. } | Follow::Check { .. } | Follow::Listen { .. }) | None => {
                return
            }
        };
        if !self.motion.placed() {
            self.listen_for_anchor(ListenWhy::NoPlace, now, emit);
            return;
        }
        if let Some(f) = self.follow_mut() {
            *f = Follow::Check { began: now, others };
        }
        let served = self.bursting();
        emit(Action::Trace(Trace::AnchorCheck { why, served }));
        let within = match self.config.switches.check_start {
            CheckStart::AtOnce => Duration::ZERO,
            CheckStart::Burst => BURST_CLEAR,
            CheckStart::Interval => self
                .anchor()
                .map_or(BURST_CLEAR, |a| heartbeat_interval(a.id, &self.config)),
        };
        let at = now + self.rng.duration(Duration::ZERO, within);
        self.burst_for_check(at);
    }

    /// The burst of a check of the anchor, which began at `burst`, has run:
    /// the node decides by what it heard since the check began, or since
    /// the burst did if that was earlier; the first row that holds decides
    /// (spec "Relay choice"). An anchor that holds no mail is not kept: the
    /// strongest relay heard that holds mail is taken, else the node
    /// listens for it.
    pub(super) fn check_decided(
        &mut self,
        burst: Option<Instant>,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let Some(Anchored {
            anchor,
            heard_at,
            follow: Follow::Check { began, others },
        }) = self.sleep().and_then(|s| s.anchor)
        else {
            return;
        };
        let since = burst.map_or(began, |b| b.min(began));
        let holds = self.anchor_holds_mail();
        let best = self
            .neighbours
            .iter()
            .filter(|n| n.id != anchor.id && n.holds_mail() && n.last_heard >= since)
            .max_by(|a, b| a.rssi.total_cmp(&b.rssi))
            .copied();
        let silent = now.since(heard_at) >= self.config.numbers.delivery_ttl;
        let outcome = match best {
            // Strictly after: after a reboot it was last heard at boot.
            _ if holds && heard_at > since => Checked::Heard,
            Some(_) if !holds || others || self.config.switches.check_takes_other => Checked::Took,
            None if !holds => Checked::Listens,
            _ if silent => Checked::Listens,
            _ => Checked::Kept,
        };
        self.check_over(outcome, best, now, emit);
    }

    /// The check ends with `outcome`, `best` the strongest other relay that
    /// holds mail heard in it: the one way out of a check, traced.
    fn check_over(
        &mut self,
        outcome: Checked,
        best: Option<Neighbour>,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let Some(anchor) = self.anchor().filter(|_| self.checking()) else {
            return;
        };
        emit(Action::Trace(Trace::AnchorChecked {
            anchor: anchor.id,
            outcome,
        }));
        match (outcome, best) {
            (Checked::Heard, _) => self.anchored(now),
            (Checked::Took, Some(b)) => self.take_anchor(&b, now, emit),
            (Checked::Listens, _) => {
                let why = if self.anchor_holds_mail() {
                    ListenWhy::Silent
                } else {
                    ListenWhy::AnchorLeft
                };
                self.listen_for_anchor(why, now, emit);
            }
            _ => {
                // Its misses count from here.
                self.anchored(now);
                if let Some(Follow::Asleep { others, .. }) = self.follow_mut() {
                    *others = best.is_some();
                }
            }
        }
    }

    /// A check whose burst ended without having run, as when the bucket
    /// could not pay for it, is kept, its misses counted from `now`: no
    /// check outlives its burst.
    pub(super) fn check_unserved(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        if self.checking() && !self.bursting() {
            self.check_over(Checked::Kept, None, now, emit);
        }
    }

    /// Listen a worst-case rotation for the anchor (spec "Relay choice").
    fn listen_for_anchor(&mut self, why: ListenWhy, now: Instant, emit: &mut dyn FnMut(Action)) {
        if let Some(f) = self.follow_mut() {
            *f = Follow::Listen { since: now };
            emit(Action::Trace(Trace::AnchorListen { why }));
        }
    }

    /// The listen that began at `since` is over (spec "Relay choice"): it
    /// keeps an anchor that holds mail of which it heard a frame; else it
    /// takes the strongest relay that holds mail it heard; with none, it
    /// is in anchorless mode, or, with no place, in which it could not be
    /// found, keeps a silent anchor until it hears a frame, and is without
    /// one that holds no mail.
    pub(super) fn listen_ended(
        &mut self,
        since: Instant,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let heard = self
            .sleep()
            .and_then(|s| s.anchor)
            .is_some_and(|a| a.heard_at > since);
        let best = self
            .neighbours
            .iter()
            .filter(|n| n.holds_mail() && n.last_heard >= since)
            .max_by(|a, b| a.rssi.total_cmp(&b.rssi))
            .copied();
        let holds = self.anchor_holds_mail();
        let outcome = match best {
            _ if heard && holds => Listened::Heard,
            Some(_) => Listened::Took,
            None if self.motion.placed() => Listened::Anchorless,
            // A node with no place keeps an anchor that is silent, but not
            // one that holds no mail.
            None if holds => Listened::Unheard,
            None => Listened::Left,
        };
        self.listen_over(outcome, best, now, emit);
    }

    /// The listen ends with `outcome`, `best` the strongest relay that
    /// holds mail heard in it: the one way out of a listen, traced.
    fn listen_over(
        &mut self,
        outcome: Listened,
        best: Option<Neighbour>,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        if !self.listens_for_anchor() {
            return;
        }
        emit(Action::Trace(Trace::AnchorListened { outcome }));
        match (outcome, best) {
            (Listened::Heard, _) => self.anchored(now),
            (Listened::Took, Some(b)) => self.take_anchor(&b, now, emit),
            (Listened::Anchorless | Listened::Left, _) => {
                self.leave_anchor(AnchorlessWhy::Listen, now, emit)
            }
            _ => self.follow_afresh(true, now),
        }
    }
}
