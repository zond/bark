//! A sleepy node's anchor, beat and duty-cycled receive (spec
//! "Sleepy nodes", "Relay choice", "Beats", "Sleepy nodes alone",
//! "Delivery").
//!
//! The radio may receive duty-cycled (`docs/core-interface.md`, "Radio",
//! rule 10) whenever the node has nothing under way and is neither in a
//! window, nor in its burst, nor listening to watch or choose its
//! anchor or to find it again, until it next needs the radio. With [`Switches::sleepy_listens`],
//! a research switch, it never does.

use super::{Anchor, Node, Stage, Timer};
use crate::event::{Action, AnchorlessWhy, ListenWhy, Listened, Trace};
use crate::ids::NodeId;
use crate::node::{heartbeat_interval, heartbeat_lag};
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
    /// Whether the node knows the anchor's position: read near a position
    /// it knew, stored with it, or told by the anchor (spec "Beats"). Until
    /// then the anchor's short position alone is right.
    pub(super) known: bool,
    /// An ask to the anchor has gone, and no answer from it has come since
    /// (spec "Beats").
    pub(super) asked: bool,
    /// With no place, a listen heard no relay that holds mail: the node
    /// keeps the anchor, not heard, with no watch (spec "Relay choice", A
    /// node with no place).
    pub(super) unheard: bool,
    /// When it last heard a frame of the anchor: its entry's when taken,
    /// the boot after a reboot.
    pub(super) heard_at: Instant,
    pub(super) follow: Follow,
    /// Its watches are those kept across a reboot it closed for: it has
    /// missed none, but its watches are as wide, and a miss counts, as if
    /// one more were missed; the second miss since the boot listens for
    /// the anchor, in place of a widened watch's rule (spec "Relay
    /// choice", After a reboot).
    pub(super) rebooted: bool,
}

impl Anchored {
    /// `missed` misses in a row as the watch's width and a miss's rule
    /// count them: one more after a reboot that kept the watches.
    fn counted(&self, missed: u8) -> u8 {
        missed.saturating_add(u8::from(self.rebooted))
    }

    /// `anchor`, heard at `now`, whose position the node knows or not
    /// (`known`): missed first a worst-case `rotation` later until the
    /// node follows it by its entry or listens for it, as it does at once.
    pub(super) fn new(anchor: Anchor, known: bool, now: Instant, rotation: Duration) -> Anchored {
        Anchored {
            anchor,
            known,
            asked: false,
            unheard: false,
            heard_at: now,
            follow: Follow::Asleep {
                expect: Expect::Rotation {
                    ends: now + rotation,
                },
                missed: 0,
                since: now,
            },
            rebooted: false,
        }
    }
}

/// How much wider the watch after the first miss is (spec "Relay choice").
const WIDER: Duration = Duration::from_secs(1);

/// How a sleepy node follows its anchor (spec "Relay choice").
#[derive(Clone, Copy, Debug)]
pub(super) enum Follow {
    /// The first choice's listen, begun at `since`: awake, it counts no
    /// miss.
    Choose { since: Instant },
    /// It watches for the anchor's heartbeat, or counts rotations; it has
    /// missed the last `missed` in a row, the first of them a watch that
    /// opened, or a rotation that ended, at `since`, which says nothing
    /// with none missed but after a reboot that kept the watches, where it
    /// is the boot.
    Asleep {
        expect: Expect,
        missed: u8,
        since: Instant,
    },
    /// It listens for the anchor, for `why`, from `since` until `ends`.
    Listen {
        since: Instant,
        ends: Instant,
        why: ListenWhy,
    },
}

/// When the anchor's next heartbeat is expected on this node's channel.
#[derive(Clone, Copy, Debug)]
pub(super) enum Expect {
    /// At `at`, the clocks' drift reckoned from `base`, when the last was
    /// expected.
    Watch { at: Instant, base: Instant },
    /// It is missed once a worst-case rotation, the next ending at `ends`:
    /// an anchor kept unheard by a node with no place, whose watch would
    /// widen with the clocks' drift (spec "Relay choice", A node with no
    /// place), or one a node that never sleeps does not watch.
    Rotation { ends: Instant },
}

impl Node {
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
            && !self.listens_for_anchor()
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
            Follow::Listen { since, .. } => Some(since),
            _ => None,
        }
    }

    /// Whether it listens for its anchor.
    fn listens_for_anchor(&self) -> bool {
        self.listen_since().is_some()
    }

    /// When the listen for the anchor ends.
    pub(super) fn listen_ends(&self) -> Option<Instant> {
        match self.follow()? {
            Follow::Listen { ends, .. } => Some(ends),
            _ => None,
        }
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
    /// node asleep always has. Only a node with no place keeps an anchor
    /// unheard, as a place gained ends it.
    pub(super) fn follow_timed(&self) -> bool {
        let Some(a) = self.sleep().and_then(|s| s.anchor) else {
            return true;
        };
        let f = a.follow;
        let held = self.choice_after(Instant::ZERO).is_none();
        let timed = |t: Timer| held || self.at(t).is_some();
        let choice = !matches!(f, Follow::Choose { .. }) || timed(Timer::AnchorChoice);
        let listen = !self.listens_for_anchor() || timed(Timer::AnchorListen);
        let asleep = matches!(f, Follow::Asleep { .. });
        let missed =
            !asleep || self.config.switches.sleepy_listens || self.at(Timer::AnchorWatch).is_some();
        let unheard = !a.unheard || !self.motion.placed();
        choice && listen && missed && unheard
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
            Follow::Asleep { expect, .. } => Some(expect),
            Follow::Choose { .. } | Follow::Listen { .. } => None,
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
                *missed = 0;
            }
            Some(Follow::Choose { .. } | Follow::Listen { .. }) | None => {}
        }
        self.not_rebooted();
    }

    /// Its misses count afresh: the rule after a reboot is over.
    fn not_rebooted(&mut self) {
        if let Some(a) = self.sleep_mut().and_then(|s| s.anchor.as_mut()) {
            a.rebooted = false;
        }
    }

    /// When a sleepy node next needs its radio of its own accord: its
    /// next beat, the next offer of a message it waits to send, or its
    /// next watch; with none of them, not before it is told something.
    pub(super) fn radio_due(&self) -> Instant {
        // A node with no position to send sends no beat (spec "Position"):
        // the one left due waits for one, and must not keep the radio on.
        let beat = self.heartbeats().then(|| self.beat_due_at());
        let watch = self.watch().map(|(from, _)| from);
        earlier(earlier(beat, self.forwarding.wake), watch).unwrap_or(Instant::MAX)
    }

    /// When a sleepy node listens for its anchor's next heartbeat: from as
    /// early as it can come to as late (spec "Relay choice", asleep).
    pub(super) fn watch(&self) -> Option<(Instant, Instant)> {
        let Expect::Watch { at, base } = self.expect()? else {
            return None;
        };
        let (from, to) = self.watch_of(at, base);
        let half = self.widened().map_or(Duration::ZERO, |w| w.div(2));
        Some((from - half, to + half))
    }

    /// How much wider the watch is for the misses in a row before it:
    /// [`WIDER`] after the first and twice as much after each further one
    /// (spec "Relay choice"), a reboot that kept the watches counted as
    /// one. `None` with none, and once it would be a rotation of the
    /// anchor's, which is the listen's.
    fn widened(&self) -> Option<Duration> {
        let a = self.sleep()?.anchor?;
        let Follow::Asleep { missed, .. } = a.follow else {
            return None;
        };
        self.wider_after(a.counted(missed), a.anchor.id)
    }

    /// Whether the watch is wider for a miss.
    pub(super) fn watch_widened(&self) -> bool {
        self.widened().is_some()
    }

    /// The same after `missed` misses in a row of the anchor `id`.
    fn wider_after(&self, missed: u8, id: NodeId) -> Option<Duration> {
        let rotation = heartbeat_interval(id, &self.config).mul(CHANNELS as u64);
        let doubled = u32::from(missed.checked_sub(1)?);
        let wide = WIDER.as_micros().checked_shl(doubled.min(63))?;
        (wide < rotation.as_micros()).then(|| Duration::from_micros(wide))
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
    /// listens for its anchor.
    fn watched(&self) -> Option<Anchor> {
        let keeps = !self.config.switches.sleepy_listens && !self.listens_for_anchor();
        self.anchor_held().filter(|_| keeps)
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
    /// rotation without its slots known; from the second missed in a row
    /// a relay heard since the first is taken, and the node listens for the
    /// anchor once the watch would be a rotation wide (spec "Relay
    /// choice").
    pub(super) fn watch_anchor(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(a) = self.watched() else {
            return;
        };
        let rotation = heartbeat_interval(a.id, &self.config).mul(CHANNELS as u64);
        while self.anchor_watch_at().is_some_and(|t| now >= t) {
            let opened = self.watch().map(|(from, _)| from);
            match self.watch() {
                Some((from, to)) => emit(Action::Trace(Trace::AnchorWatch {
                    heard: false,
                    offset_us: 0,
                    listened: to.since(from),
                })),
                None => {
                    let unheard = self
                        .sleep()
                        .and_then(|s| s.anchor)
                        .is_some_and(|a| a.unheard);
                    emit(Action::Trace(Trace::AnchorRotationMissed { unheard }));
                }
            }
            let Some(a) = self.sleep().and_then(|s| s.anchor) else {
                return;
            };
            let missed = match self.follow_mut() {
                Some(Follow::Asleep { missed, since, .. }) => {
                    // After a reboot that kept the watches the boot stands
                    // for the first missed watch's opening.
                    if *missed == 0 && !a.rebooted {
                        *since = opened.unwrap_or(now);
                    }
                    *missed = missed.saturating_add(1);
                    *missed
                }
                Some(Follow::Choose { .. } | Follow::Listen { .. }) | None => return,
            };
            let again = a.counted(missed);
            // The second miss since a reboot that kept the watches.
            if again > 2 && a.rebooted {
                self.not_rebooted();
                self.listen_for_anchor(ListenWhy::Reboot, now, emit);
                return;
            }
            let again = again > 1;
            if again && self.missed_again(opened, now, emit) {
                return;
            }
            self.expect_later(rotation);
        }
    }

    /// A second miss in a row or a later one (spec "Relay choice"). Of the
    /// watch that opened at `opened`: the strongest relay that holds mail
    /// heard since the first of these missed watches opened is taken,
    /// unless a frame of the anchor was heard since then; else the node
    /// listens for the anchor if the next watch would be a rotation wide.
    /// Of a rotation of an anchor kept unheard or not watched, `opened`
    /// none: the node listens for the anchor. Returns whether the watch is
    /// over.
    fn missed_again(
        &mut self,
        opened: Option<Instant>,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let Some(Anchored {
            anchor,
            heard_at,
            follow: Follow::Asleep { missed, since, .. },
            ..
        }) = self.sleep().and_then(|s| s.anchor)
        else {
            return false;
        };
        let silent = heard_at < since;
        let other = opened
            .filter(|_| silent)
            .and_then(|_| self.heard_since(since, anchor.id));
        if let Some(b) = other {
            self.take_anchor(&b, now, emit);
            return true;
        }
        // After a reboot that kept the watches this is the first miss, the
        // next watch 2 s wide where `missed` gives 1 s: both well within a
        // rotation, so the raw count decides the same.
        let listens = opened.is_none() || self.wider_after(missed, anchor.id).is_none();
        if listens {
            self.listen_for_anchor(ListenWhy::Silent, now, emit);
        }
        listens
    }

    /// The strongest relay that holds mail heard since `since`, but
    /// `except`, of those it shares a format with.
    fn heard_since(&self, since: Instant, except: NodeId) -> Option<Neighbour> {
        self.neighbours
            .iter()
            .filter(|n| n.id != except && n.may_anchor() && n.last_heard >= since)
            .max_by(|a, b| a.rssi.total_cmp(&b.rssi))
            .copied()
    }

    /// The anchor's next heartbeat is expected a `rotation` of its slots
    /// later, or, with no watch, the next miss is a worst-case rotation
    /// later.
    fn expect_later(&mut self, rotation: Duration) {
        let worst = self.config.numbers.boot_listen;
        match self.follow_mut() {
            Some(Follow::Asleep { expect, .. }) => match expect {
                Expect::Watch { at, .. } => *at += rotation,
                Expect::Rotation { ends } => *ends += worst,
            },
            Some(Follow::Choose { .. } | Follow::Listen { .. }) | None => {}
        }
    }

    /// What it expects of the anchor afresh at `now`, from its entry: a
    /// watch, the first closing after `now`. A node that never sleeps
    /// keeps none, and misses its anchor a worst-case rotation from `now`.
    /// Every other node's anchor has a timed entry: its anchor's entries
    /// are made by heartbeats that time a relay's slots, kept whatever
    /// their age, and a reboot's listen keeps the anchor only by such a
    /// heartbeat (spec "Relay choice"); but one that turned sleepy, whose
    /// beats time no slots, which the node leaves at once.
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
            Some(n) if n.slotted() => {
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
            _ => {
                debug_assert!(!self.anchor_holds_mail(), "an anchor with no timing");
                rotation
            }
        }
    }

    /// A DATA addressed to the node from `from`, heard at `now`: from its
    /// anchor, it shows the anchor there and handing it mail, and a
    /// reboot's listen lasts at least a worst-case rotation after it. An
    /// answer to the node's own sending does not: a node that sent often
    /// would keep its receiver on (spec "Relay choice", after a reboot).
    pub(super) fn anchor_sent_here(&mut self, from: NodeId, now: Instant) {
        if self.anchor().map(|a| a.id) != Some(from) {
            return;
        }
        let rotation = self.config.numbers.boot_listen;
        if let Some(Follow::Listen {
            ends,
            why: ListenWhy::Reboot,
            ..
        }) = self.follow_mut()
        {
            *ends = (*ends).max(now + rotation);
        }
    }

    /// A frame decoded from `sender` at `now`: if it is the anchor's, it
    /// was heard then (spec "Relay choice").
    pub(super) fn frame_heard(&mut self, sender: NodeId, now: Instant) {
        if let Some(a) = self.sleep_mut().and_then(|s| s.anchor.as_mut()) {
            if a.anchor.id == sender {
                a.heard_at = now;
            }
        }
    }

    /// A node with no place that kept its anchor unheard has a place: it
    /// follows the anchor afresh as any node (spec "Relay choice", A node
    /// with no place).
    pub(super) fn unheard_ends(&mut self, now: Instant) {
        if self
            .sleep()
            .and_then(|s| s.anchor)
            .is_some_and(|a| a.unheard)
        {
            self.follow_afresh(false, now);
        }
    }

    /// Whether the anchor's last heartbeat told neither a sleepy role, nor
    /// the carried flag, nor formats it shares none of; a listen keeps it
    /// only then (spec "Relay choice").
    pub(super) fn anchor_holds_mail(&self) -> bool {
        self.anchor()
            .and_then(|a| self.neighbours.get(a.id))
            .is_none_or(|n| n.may_anchor())
    }

    /// A heartbeat of the anchor that times its slots was heard, and its
    /// neighbour entry holds them: the watch expects the next on this
    /// channel by it, heard in the watch or out of it, and counts its
    /// misses afresh. A listen that goes on keeps no watch, nor does an
    /// anchor kept unheard, which only a listen ends (spec "Relay choice").
    pub(super) fn anchor_timed(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(a) = self.anchor() else { return };
        if self.anchor_holds_mail() {
            // Heard while it listens: it is there (spec "Relay choice").
            self.listen_over(Listened::Heard, None, now, emit);
        }
        if self
            .sleep()
            .and_then(|s| s.anchor)
            .is_some_and(|a| a.unheard)
        {
            return;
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
        // compare: only a missed watch or a listen moves the node from it.
        let Some(current) = self.neighbours.get(a.id).copied() else {
            return false;
        };
        if !current.may_anchor() {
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
                // A move ends a listen under way.
                match self.follow() {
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
    /// sleepy nor carried, and shares a format, can hold a sleepy node's
    /// messages.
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
    /// holds mail as its anchor; with none it is in anchorless mode, which
    /// the caller sees as `false` (spec "Sleepy nodes").
    pub(super) fn anchor_turned_sleepy(
        &mut self,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let Some(to) = self.strongest_relay(None, 0, now) else {
            return false;
        };
        self.take_anchor(&to, now, emit);
        true
    }

    /// The anchor `current` holds mail no more, carried or sleepy, or
    /// shares no format: another
    /// at once if one is live, else a listen, which keeps no such anchor. A
    /// node in its first choice or a listen goes on, and its end decides
    /// (spec "Relay choice").
    fn anchor_left(
        &mut self,
        current: &Neighbour,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let deciding = matches!(
            self.follow(),
            Some(Follow::Choose { .. } | Follow::Listen { .. })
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
            None => self.listen_for_anchor(ListenWhy::AnchorLeft, now, emit),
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
                    missed: 0,
                    since: now,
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
    /// as a node with no place whose listen heard no relay, with no watch:
    /// a miss each worst-case rotation, as with its slots not known, since
    /// a watch widened by the clocks' drift since a heartbeat days ago
    /// would in the end have the radio on all the time. A first choice
    /// under way goes on. A sleepy node keeps its anchor's entry whatever
    /// its age (spec "Relay choice").
    fn follow_afresh(&mut self, unheard: bool, now: Instant) {
        let expect = match unheard {
            true => Expect::Rotation {
                ends: now + self.config.numbers.boot_listen,
            },
            false => self.expect_from_entry(now),
        };
        if let Some(a) = self.sleep_mut().and_then(|s| s.anchor.as_mut()) {
            a.unheard = unheard;
            a.follow = match a.follow {
                Follow::Choose { since } => Follow::Choose { since },
                Follow::Asleep { .. } | Follow::Listen { .. } => Follow::Asleep {
                    expect,
                    missed: 0,
                    since: now,
                },
            };
        }
        self.not_rebooted();
        self.pin_anchor();
    }

    /// A sleepy node keeps its anchor's entry whatever its age (spec
    /// "Relay choice").
    fn pin_anchor(&mut self) {
        let keep = self.anchored_sleepy() && !self.config.switches.sleepy_listens;
        self.neighbours
            .pin(self.anchor().filter(|_| keep).map(|a| a.id));
    }

    /// A sleepy node's anchor is `anchor`; a relay has none. The plane
    /// follows the position the node reads near. The same anchor
    /// moved keeps the wait its silence began and what the node knows of
    /// its position; another's position it knows if it knows a position,
    /// as the anchor's was read near it (spec "Positions on the wire").
    pub(super) fn set_anchor(&mut self, anchor: Option<Anchor>, now: Instant) {
        let was = self.reads_near();
        let known = self.knows_position();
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
                    known,
                    asked: false,
                    heard_at,
                    ..a
                }),
                (None, Some(anchor)) => Some(Anchored {
                    heard_at,
                    ..Anchored::new(anchor, known, now, rotation)
                }),
                (_, None) => None,
            };
        }
        if let Some(a) = self.sleep().and_then(|s| s.anchor).filter(|a| a.known) {
            self.last_anchor = Some(a.anchor.position);
        }
        if self.reads_near() != was {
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

    /// Whether a sleepy node has no anchor, missed its anchor's last
    /// heartbeat or listens for it: its application's message then begins
    /// a burst (spec "Heartbeat"). An anchor kept unheard is missed each
    /// worst-case rotation, as one whose slots are not known.
    pub(super) fn anchor_in_doubt(&self) -> bool {
        self.stage == Stage::Running
            && self.sleep().is_some_and(|s| match s.anchor {
                None => true,
                Some(a) => {
                    a.unheard
                        || matches!(
                            a.follow,
                            Follow::Asleep { missed: 1.., .. } | Follow::Listen { .. }
                        )
                }
            })
    }

    /// Whether the node has missed its anchor's last heartbeat, or listens
    /// for it, and has heard no frame of it since the first missed watch
    /// opened or the listen began: its own message then goes to its next
    /// hop as any node's (spec "A sleepy node's own message").
    pub(super) fn anchor_silent(&self) -> bool {
        self.sleep().and_then(|s| s.anchor).is_some_and(|a| {
            let since = match a.follow {
                Follow::Asleep {
                    missed: 1.., since, ..
                }
                | Follow::Listen { since, .. } => since,
                // Kept unheard after a listen in vain, which ended then.
                Follow::Asleep { since, .. } if a.unheard => since,
                Follow::Asleep { .. } | Follow::Choose { .. } => return false,
            };
            a.heard_at < since
        })
    }

    /// The anchor the node did not hear when it last expected it: silent
    /// as above, or kept, with no place, after a listen that heard it not.
    /// Its entry is kept, but it is not counted as heard (spec "Neighbour
    /// status").
    pub(super) fn anchor_unheard(&self) -> Option<NodeId> {
        let a = self.sleep()?.anchor?;
        (self.anchor_silent() || a.unheard).then_some(a.anchor.id)
    }

    /// A node that boots with a stored anchor, just taken, keeps its entry
    /// and listens for it at once, with no watch; one that never sleeps
    /// follows it (spec "Relay choice", after a reboot).
    pub(super) fn listen_after_reboot(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        if self.config.switches.sleepy_listens {
            self.anchored(now);
            return;
        }
        self.pin_anchor();
        self.listen_for_anchor(ListenWhy::Reboot, now, emit);
    }

    /// Listen for the anchor (spec "Relay choice"): a worst-case rotation,
    /// or after a reboot two, so that it hears an anchor that restarts up
    /// to a rotation after it.
    fn listen_for_anchor(&mut self, why: ListenWhy, now: Instant, emit: &mut dyn FnMut(Action)) {
        let rotations = match why {
            ListenWhy::Reboot => 2,
            ListenWhy::Silent | ListenWhy::AnchorLeft => 1,
        };
        let ends = now + self.config.numbers.boot_listen.mul(rotations);
        self.neighbours.listen_begins();
        if let Some(f) = self.follow_mut() {
            *f = Follow::Listen {
                since: now,
                ends,
                why,
            };
            emit(Action::Trace(Trace::AnchorListen { why }));
            if self.sleep().is_some_and(|s| s.sniff_until.is_some()) {
                // It receives duty-cycled no longer, and listens now.
                self.radio_used();
                emit(Action::Listen(self.home));
            }
        }
    }

    /// The listen that began at `since`, for `why`, is over (spec "Relay
    /// choice"): it keeps an anchor that holds mail of which it heard a
    /// frame, but one kept unheard, or one after a reboot, which only a
    /// heartbeat that times its slots keeps ([`Self::anchor_timed`]); else
    /// it takes the strongest relay that holds mail it heard, after a
    /// reboot by a heartbeat and not the anchor; with none, it is in
    /// anchorless mode, or, with no place, in which it would send nothing,
    /// keeps a silent anchor unheard, and is without one that holds no
    /// mail.
    pub(super) fn listen_ended(
        &mut self,
        since: Instant,
        why: ListenWhy,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let heard = self
            .sleep()
            .and_then(|s| s.anchor)
            .is_some_and(|a| a.heard_at > since);
        let unheard = self
            .sleep()
            .and_then(|s| s.anchor)
            .is_some_and(|a| a.unheard);
        let reboot = why == ListenWhy::Reboot;
        // The anchor kept unheard, or after a reboot, is not another
        // relay: its frames that time nothing keep nothing.
        let kept = self.anchor().map(|a| a.id).filter(|_| unheard || reboot);
        let best = self
            .neighbours
            .iter()
            .filter(|n| n.may_anchor() && Some(n.id) != kept)
            .filter(|n| match reboot {
                true => n.beat_in_listen,
                false => n.last_heard >= since,
            })
            .max_by(|a, b| a.rssi.total_cmp(&b.rssi))
            .copied();
        let holds = self.anchor_holds_mail();
        let outcome = match best {
            _ if heard && holds && !unheard && !reboot => Listened::Heard,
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
