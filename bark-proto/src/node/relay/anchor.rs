//! A sleepy node's anchor, beat and duty-cycled receive (spec
//! "Sleepy nodes", "Relay choice", "Beats", "Sleepy nodes alone",
//! "Delivery").
//!
//! The radio may receive duty-cycled (`docs/core-interface.md`, "Radio",
//! rule 10) whenever the node has nothing under way and is neither in a
//! window, nor in its burst, nor listening to watch, choose or check its
//! anchor, until it next needs the radio. With [`Switches::sleepy_listens`],
//! a research switch, it never does.

use super::{Anchor, Mode, Node, Stage};
use crate::event::{Action, Trace};
use crate::ids::NodeId;
use crate::node::{heartbeat_interval, heartbeat_lag};
use crate::radio::{time_on_air, Channel, CHANNELS, MIN_PREAMBLE_SYMBOLS};
use crate::sniff::anchorless_beat_period;
use crate::tables::neighbours::{Neighbour, Neighbours, BEATS};
use crate::time::{earlier, Duration, Instant};
use crate::wire::HEARTBEAT_MAX;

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
    pub(super) follow: Follow,
}

impl Anchored {
    pub(super) const fn new(anchor: Anchor) -> Anchored {
        Anchored {
            anchor,
            follow: Follow::Watch(None),
        }
    }
}

/// How a sleepy node follows its anchor (spec "Relay choice").
#[derive(Clone, Copy, Debug)]
pub(super) enum Follow {
    /// Asleep, it watches for the anchor's next heartbeat, once it knows
    /// its slots.
    Watch(Option<Watch>),
    /// Awake, it listens a rotation to check the anchor, until `ends`.
    Check { ends: Instant },
}

/// The watch for the anchor's next heartbeat.
#[derive(Clone, Copy, Debug)]
pub(super) struct Watch {
    /// When the heartbeat is expected on this channel.
    at: Instant,
    /// From when the clocks' drift is reckoned: when it expected the last.
    base: Instant,
    /// The rotations since it last heard the heartbeat where it expected
    /// it.
    misses: u8,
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
            && s.choosing.is_none()
            && !self.checking()
            && self.radio_free()
            && self.watching(now).is_none()
    }

    fn follow(&self) -> Option<Follow> {
        Some(self.sleep()?.anchor?.follow)
    }

    fn follow_mut(&mut self) -> Option<&mut Follow> {
        Some(&mut self.sleep_mut()?.anchor.as_mut()?.follow)
    }

    /// Whether it listens to check its anchor.
    fn checking(&self) -> bool {
        matches!(self.follow(), Some(Follow::Check { .. }))
    }

    /// When a check of the anchor ends.
    pub(super) fn check_ends(&self) -> Option<Instant> {
        match self.follow()? {
            Follow::Check { ends } => Some(ends),
            Follow::Watch(_) => None,
        }
    }

    /// When the listen after the first anchor ends, to choose again.
    pub(super) fn choice_ends(&self) -> Option<Instant> {
        self.sleep()?.choosing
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

    fn next_watch(&self) -> Option<Watch> {
        match self.follow()? {
            Follow::Watch(w) => w,
            Follow::Check { .. } => None,
        }
    }

    fn next_watch_mut(&mut self) -> Option<&mut Watch> {
        match self.follow_mut()? {
            Follow::Watch(w) => w.as_mut(),
            Follow::Check { .. } => None,
        }
    }

    /// When the anchor's next heartbeat is expected on this channel.
    pub(super) fn watch_at(&self) -> Option<Instant> {
        self.next_watch().map(|w| w.at)
    }

    /// The watch is now `w`; only while it watches, not while it checks.
    fn set_watch(&mut self, w: Option<Watch>) {
        if let Some(f @ Follow::Watch(_)) = self.follow_mut() {
            *f = Follow::Watch(w);
        }
    }

    /// When a sleepy node next needs its radio of its own accord: its
    /// next beat, or the next offer of a message it waits to send.
    pub(super) fn radio_due(&self) -> Instant {
        let beat = self.radio.beacon.due_at();
        let due = self.forwarding.wake.map_or(beat, |t| t.min(beat));
        self.watch().map_or(due, |(from, _)| due.min(from))
    }

    /// When a sleepy node listens for its anchor's next heartbeat: from as
    /// early as it can come to as late (spec "Relay choice", asleep).
    pub(super) fn watch(&self) -> Option<(Instant, Instant)> {
        let Watch { at, base, .. } = self.next_watch()?;
        let drift = drift(at.since(base));
        // It may carry the update's section.
        let airtime = time_on_air(HEARTBEAT_MAX as u8, MIN_PREAMBLE_SYMBOLS);
        Some((
            at - drift.mul(3),
            at + drift + heartbeat_lag(&self.config) + airtime,
        ))
    }

    /// The watch for the anchor's heartbeat, if it is open at `now`.
    pub(super) fn watching(&self, now: Instant) -> Option<(Instant, Instant)> {
        self.watch().filter(|&(from, to)| now >= from && now < to)
    }

    /// The anchor a sleepy node watches for, if it watches: not while it
    /// checks its anchor, which it does awake.
    fn watched(&self) -> Option<Anchor> {
        let keeps = !self.config.switches.sleepy_listens && !self.checking();
        self.anchor().filter(|_| keeps)
    }

    /// When the watch for the anchor's heartbeat is due: at once to begin
    /// one once it knows its anchor's slots, or a check if it has heard
    /// none while it does not choose; else when the watch open now or next
    /// closes, where a miss is counted. `None` while it waits to hear its
    /// anchor.
    pub(super) fn anchor_watch_at(&self) -> Option<Instant> {
        let a = self.watched()?;
        if self.next_watch().is_some() {
            return self.watch().map(|(_, to)| to);
        }
        match self.neighbours.by_id(a.id) {
            Some((_, n)) if !n.slotted => self.choice_ends().is_none().then_some(Instant::ZERO),
            Some(_) => Some(Instant::ZERO),
            None => None,
        }
    }

    /// Follow the anchor's heartbeat, expected a rotation after the last;
    /// two missed start a check of the anchor (spec "Relay choice").
    pub(super) fn watch_anchor(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(a) = self.watched() else {
            return;
        };
        let interval = heartbeat_interval(a.id, &self.config);
        let rotation = interval.mul(CHANNELS as u64);
        if self.next_watch().is_none() {
            match self.neighbours.by_id(a.id) {
                // No regular heartbeat of it heard (spec "Relay choice"):
                // it watches from the first it hears, awake while it
                // chooses, and else listening a rotation.
                Some((_, n)) if !n.slotted => {
                    if self.choice_ends().is_none() {
                        self.check_anchor(now, emit);
                    }
                }
                Some((_, n)) => {
                    let w = Watch {
                        at: Neighbours::next_beat(n, interval, self.home),
                        base: n.beat_at,
                        misses: 0,
                    };
                    self.set_watch(Some(w));
                    // A slot that came to this channel before the node
                    // listened here, as after it followed its anchor to a
                    // new one, is no miss.
                    self.watch_on(rotation, now);
                }
                None => {}
            }
        }
        while let Some((from, to)) = self.watch().filter(|&(_, to)| now >= to) {
            emit(Action::Trace(Trace::AnchorWatch {
                heard: false,
                offset_us: 0,
                listened: to.since(from),
            }));
            let dark = self.sleep().is_some_and(|s| s.dark);
            let Some(w) = self.next_watch_mut() else {
                return;
            };
            w.misses = w.misses.saturating_add(1);
            if w.misses >= 2 && !dark {
                self.set_watch(None);
                self.check_anchor(now, emit);
                return;
            }
            w.at += rotation;
        }
    }

    /// Move the watch on by rotations until it closes after `now`.
    fn watch_on(&mut self, rotation: Duration, now: Instant) {
        while self.watch().is_some_and(|(_, to)| now >= to) {
            if let Some(w) = self.next_watch_mut() {
                w.at += rotation;
            }
        }
    }

    /// The node followed its anchor from channel `from` to its new home:
    /// the anchor's slots come to this channel at another time, given by
    /// the same time expected; a heartbeat that named the move times
    /// nothing (spec "Relay choice", asleep).
    fn rewatch(&mut self, from: Channel, now: Instant) {
        let (Some(w), Some(a)) = (self.next_watch(), self.anchor()) else {
            return;
        };
        let interval = heartbeat_interval(a.id, &self.config);
        let rotation = interval.mul(CHANNELS as u64);
        let steps = (self.home.index() + CHANNELS - from.index()) % CHANNELS;
        // `at` is a whole number of rotations after the time expected. The
        // watch comes earlier, but the time expected may be as far off as
        // for the one it replaces: it keeps that one's margins, which a
        // watch a full rotation on would exceed.
        let back = rotation - interval.mul(steps as u64);
        self.set_watch(Some(Watch {
            at: w.at - back,
            base: w.base - back,
            ..w
        }));
        self.watch_on(rotation, now);
    }

    /// Back in reach after a check that heard nothing: its anchor's
    /// rotations count from here.
    pub(super) fn in_reach(&mut self) {
        let Some(s) = self.sleep_mut().filter(|s| s.dark) else {
            return;
        };
        s.dark = false;
        if let Some(w) = self.next_watch_mut() {
            w.misses = 0;
        }
    }

    /// Whether the anchor's last heartbeat had neither the carried nor the
    /// sleepy flag; a check keeps it only then (spec "Relay choice").
    pub(super) fn anchor_holds_mail(&self) -> bool {
        self.anchor()
            .and_then(|a| self.neighbours.get(a.id))
            .is_none_or(|n| n.holds_mail())
    }

    /// The anchor's regular heartbeat that started at `now` was heard. A
    /// heartbeat may come late behind its slot, never early, so the time
    /// expected is kept from the earliest heard in the watch, moved later
    /// only by the clocks' drift; one heard outside it sets it afresh. A
    /// check that goes on keeps no watch.
    pub(super) fn anchor_heard(&mut self, now: Instant) {
        let Some(a) = self.anchor() else { return };
        if self.checking() && self.anchor_holds_mail() {
            // Heard while checking: it is there (spec "Relay choice").
            self.anchored();
        }
        if let Some(w) = self.next_watch_mut() {
            w.misses = 0;
        }
        let base = match (self.next_watch(), self.watch()) {
            (Some(w), Some((from, to))) if now >= from && now < to => {
                now.min(w.at + drift(w.at.since(w.base)))
            }
            _ => now,
        };
        let interval = heartbeat_interval(a.id, &self.config);
        if let Some((_, n)) = self
            .neighbours
            .by_id(a.id)
            .filter(|_| self.watched().is_some())
        {
            let n = Neighbour {
                beat_at: base,
                ..*n
            };
            let at = Neighbours::next_beat(&n, interval, self.home);
            self.set_watch(Some(Watch {
                at,
                base,
                misses: 0,
            }));
        }
    }

    /// Tell the driver the radio may receive duty-cycled, if it may and
    /// has not been told.
    pub(super) fn sniff(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let watch = self.watch();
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
                earlier(ahead(Some(s.awake_until)), ahead(s.choosing)),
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
    /// (spec "Relay choice"). Returns whether the anchor changed.
    pub(super) fn reconsider_anchor(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        if !self.sleepy() || self.stage != Stage::Running {
            return false;
        }
        let current = self
            .anchor()
            .and_then(|a| self.neighbours.live(now).find(|(_, n)| n.id == a.id))
            .map(|(_, n)| *n);
        // Any node that is neither sleepy nor carried can hold a sleepy
        // node's messages.
        let strongest = |except: Option<NodeId>, beats: u8| {
            self.neighbours
                .live(now)
                .map(|(_, n)| n)
                .filter(|n| n.holds_mail() && Some(n.id) != except && n.beats >= beats)
                .max_by(|a, b| a.rssi.total_cmp(&b.rssi))
                .copied()
        };
        let first = self.anchor().is_none();
        // The choice after the first anchor is made when its time comes,
        // whether or not the anchor is still in the table: left for later,
        // its time would wake the node at once, again and again.
        let chosen = self.choice_ends().is_some_and(|t| now >= t);
        if let (true, Mode::Sleepy(s)) = (chosen, &mut self.mode) {
            s.choosing = None;
        }
        if current.is_some_and(|a| !a.holds_mail()) {
            // It holds mail no more: another at once if one is live, else
            // the one a rotation's listen finds.
            let to = strongest(None, 0);
            if to.is_none() && self.checking() {
                return false;
            }
            if !self.checking() && current.is_some_and(|a| a.carried) {
                emit(Action::Trace(Trace::AnchorCarried));
            }
            match to {
                Some(to) => self.take_anchor(&to, now, emit),
                None if self.config.switches.sleepy_listens => self.leave_anchor(now),
                None => self.check_anchor(now, emit),
            }
            return to.is_some();
        }
        let to = match current {
            None => strongest(None, 0),
            // The first choice: without the margin, as few can have its
            // address yet.
            Some(a) if chosen => strongest(Some(a.id), 0).filter(|b| b.rssi > a.rssi),
            Some(a) => strongest(Some(a.id), BEATS).filter(|b| b.rssi >= a.rssi + SWITCH_MARGIN_DB),
        };
        if let (Some(a), None) = (current, to) {
            // Kept: follow it to a new home, and to a new position.
            self.set_anchor(
                Some(Anchor {
                    id: a.id,
                    position: a.position,
                }),
                now,
            );
            if a.home != self.home && self.config.switches.home_override.is_none() {
                let from = self.home;
                self.retune(a.home, now, emit);
                self.rewatch(from, now);
                // Its holder learns the new channel only from a beat there,
                // and every node of the anchor follows on the same
                // heartbeat: spread the beats (spec "Beats").
                let soon = now
                    + self
                        .rng
                        .duration(Duration::ZERO, self.config.numbers.heartbeat_max);
                self.radio.beacon.beat_by(soon);
            }
        }
        let Some(to) = to else {
            return false;
        };
        let choosing = now + self.config.numbers.boot_listen;
        let chooses = first && !self.config.switches.sleepy_listens;
        if let Some(s) = self.sleep_mut().filter(|_| chooses) {
            s.choosing = Some(choosing);
        }
        self.take_anchor(&to, now, emit);
        true
    }

    /// Make `to` the anchor: listen on its home, and beat there at once.
    pub(super) fn take_anchor(
        &mut self,
        to: &Neighbour,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        self.set_anchor(
            Some(Anchor {
                id: to.id,
                position: to.position,
            }),
            now,
        );
        if self.config.switches.home_override.is_none() {
            self.retune(to.home, now, emit);
        }
        if self.sleep().is_some_and(|s| s.sniff_until.is_some()) {
            // It receives duty-cycled no longer, and listens now to choose.
            emit(Action::Listen(self.home));
        }
        // Heard at once and again soon by the new holder.
        self.radio.beacon.beat(now, 1);
        self.anchored();
        self.gps_anchored(now, emit);
    }

    /// The anchor was chosen or confirmed: a sleepy node keeps its entry
    /// whatever its age (spec "Relay choice").
    pub(super) fn anchored(&mut self) {
        if let Some(f) = self.follow_mut() {
            *f = Follow::Watch(None);
        }
        let keep = self.anchored_sleepy() && !self.config.switches.sleepy_listens;
        self.neighbours
            .pin(self.anchor().filter(|_| keep).map(|a| a.id));
    }

    /// A sleepy node's anchor is `anchor`; a relay has none. The node
    /// works by its address, so the plane follows it. The same anchor
    /// moved keeps the wait its silence began.
    pub(super) fn set_anchor(&mut self, anchor: Option<Anchor>, now: Instant) {
        let was = self.address();
        if self.anchor().map(|a| a.id) != anchor.map(|a| a.id) {
            self.anchor_wait_ends(now);
        }
        if let Some(s) = self.sleep_mut() {
            s.anchor = match (s.anchor, anchor) {
                // The same follow, of an anchor that moved or is another.
                (Some(a), Some(anchor)) => Some(Anchored { anchor, ..a }),
                (None, Some(anchor)) => Some(Anchored::new(anchor)),
                (_, None) => None,
            };
        }
        if self.address() != was {
            self.replane();
        }
    }

    /// Give up an anchor that turned carried, with no other to take: the
    /// node is anchorless (spec "Sleepy nodes alone") and beats at once.
    pub(super) fn leave_anchor(&mut self, now: Instant) {
        self.set_anchor(None, now);
        self.anchored();
        self.gps_due();
        self.radio.beacon.beat(now, 0);
    }

    /// Listen a worst-case rotation to check the anchor
    /// (spec "Relay choice").
    pub(super) fn check_anchor(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        if self.config.switches.sleepy_listens || self.checking() {
            return;
        }
        let ends = now + self.config.numbers.boot_listen;
        let Some(f) = self.follow_mut() else {
            return;
        };
        *f = Follow::Check { ends };
        emit(Action::Trace(Trace::AnchorCheck));
    }

    /// The check that began at `since` is over (spec "Relay choice").
    pub(super) fn anchor_checked(
        &mut self,
        since: Instant,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let heard = |n: &&Neighbour| n.holds_mail() && n.last_heard >= since;
        let anchor = self.anchor().map(|a| a.id);
        if self
            .neighbours
            .iter()
            .filter(heard)
            .any(|n| Some(n.id) == anchor)
        {
            self.anchored();
            return;
        }
        let best = self
            .neighbours
            .iter()
            .filter(heard)
            .max_by(|a, b| a.rssi.total_cmp(&b.rssi))
            .copied();
        let gone = |id: NodeId| self.neighbours.get(id).is_some_and(|n| !n.holds_mail());
        match best {
            Some(b) => self.take_anchor(&b, now, emit),
            // Its anchor moves or sleeps, and no other holds mail here.
            None if anchor.is_some_and(gone) => self.leave_anchor(now),
            // Nothing at all heard: the node is in a pocket or a basement,
            // not its anchor gone; it checks again once it hears anything.
            None => {
                self.anchored();
                if let Some(s) = self.sleep_mut() {
                    s.dark = true;
                }
            }
        }
    }
}
