//! When a node runs its GPS (spec "Position", "Beats"): a sleepy node's
//! searches ([`Action::Locate`]), and a relay's GPS that runs or rests and,
//! resting, watches its neighbours' heartbeats for a sign that it moved;
//! a relay that has stood still for a day rests it and searches now and
//! then.

use super::{Mode, Node, Stage};
use crate::event::{Action, Trace};
use crate::geo::LocalPlane;
use crate::gps::{
    BACKOFF, HEARING_RADIUS_M, SEARCH_LIMIT, STILL_REST, STILL_SEARCH_EVERY, STILL_SLOWER,
};
use crate::position::Position;
use crate::radio::FADE_DEPTH_DB;
use crate::status::ReadingAge;
use crate::time::{earlier, Duration, Instant, Mark};

/// How far beyond its mean, in its standard deviations, a rotation's sum of
/// squared surprises must lie before a resting relay searches: the
/// switching margin's convention, 2.3 % of a still node's rotations
/// (spec "Position", "Relay choice").
const SURPRISE_SIGMAS: f32 = 2.0;

/// The variance of a heartbeat's surprise under fading of [`FADE_DEPTH_DB`]:
/// the frame's σ² and the average's σ²/3 (spec "Position"). Frames in a
/// deep fade are not heard, so a still relay's surprises vary less, and the
/// test errs towards silence.
const SURPRISE_VAR_DB2: f32 = FADE_DEPTH_DB * FADE_DEPTH_DB * 4.0 / 3.0;

const fn minutes(d: Duration) -> u32 {
    (d.as_micros() / 60_000_000) as u32
}

const REST_MIN: u32 = minutes(STILL_REST);
const SLOWER_MIN: u32 = minutes(STILL_SLOWER);
const EVERY_MIN: [u32; 2] = [
    minutes(STILL_SEARCH_EVERY[0]),
    minutes(STILL_SEARCH_EVERY[1]),
];
// The searches fall on whole multiples of their interval.
const _: () =
    assert!(REST_MIN.is_multiple_of(EVERY_MIN[0]) && SLOWER_MIN.is_multiple_of(EVERY_MIN[1]));

/// The still time, in minutes, at which a relay that has stood still `m`
/// next rests its GPS or searches.
fn still_mark(m: u32) -> u32 {
    if m < REST_MIN {
        return REST_MIN;
    }
    let every = EVERY_MIN[usize::from(m >= SLOWER_MIN)];
    (m / every + 1) * every
}

/// `m` with whole intervals past [`SLOWER_MIN`] taken off, so that it
/// fits its field and keeps its marks.
fn fold(m: u32) -> u16 {
    let m = match m.checked_sub(SLOWER_MIN) {
        Some(past) => SLOWER_MIN + past % EVERY_MIN[1],
        None => m,
    };
    m as u16
}

/// The point [`SURPRISE_SIGMAS`] above the mean of a chi-square of `k`
/// degrees of freedom, by the Wilson–Hilferty approximation.
fn chi_square_point(k: u8) -> f32 {
    let k = k as f32;
    let a = 2.0 / (9.0 * k);
    k * libm::powf(1.0 - a + SURPRISE_SIGMAS * libm::sqrtf(a), 3.0)
}

/// A node's GPS: the search under way, which outlives a turn to sleepy
/// and ends at a turn to relay. What each role keeps of its GPS is in its
/// mode: a sleepy node's [`Searches`], a relay's [`Watch`]. Times are
/// whole seconds, so that the node stays within the size
/// `docs/core-interface.md`, "Memory", gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Gps {
    until: Option<Mark>,
}

impl Gps {
    pub(super) const NONE: Gps = Gps { until: None };
}

/// A sleepy node's searches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Searches {
    /// When its last search found nothing, until a fix comes.
    failed_at: Option<Mark>,
    tried_at: Option<Mark>,
    due: bool,
}

impl Searches {
    pub(super) const NONE: Searches = Searches {
        failed_at: None,
        tried_at: None,
        due: false,
    };

    fn allowed_at(&self) -> Instant {
        self.failed_at.map_or(Instant::ZERO, |t| t.at() + BACKOFF)
    }
}

/// A relay's watch on its radio, and what keeps its GPS running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Watch {
    since: Option<Mark>,
    /// The sum of the rotation's squared surprises over
    /// [`SURPRISE_VAR_DB2`], in thousandths.
    sum_milli: u32,
    surprises: u8,
    /// Four marks as bits of a byte, below: four bools would take four,
    /// and the watch is kept as small as [`Gps`] says.
    flags: u8,
}

const DUE: u8 = 1;

/// Its last fix was far: its GPS runs until it is carried or a fix is
/// near.
const FOLLOW: u8 = 2;

/// It has been on battery longer than [`crate::node::Numbers::gps_after_power`]: its
/// GPS rests.
const AFTER_POWER_OVER: u8 = 4;

/// It has stood still to a mark of its searches: it searches, unless it
/// is on battery past its GPS's hour.
const STILL_DUE: u8 = 8;

impl Watch {
    pub(super) const NONE: Watch = Watch {
        since: None,
        sum_milli: 0,
        surprises: 0,
        flags: 0,
    };

    fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    fn set(&mut self, flag: u8, on: bool) {
        self.flags = if on {
            self.flags | flag
        } else {
            self.flags & !flag
        };
    }

    /// Whether `flag` was set; it is not now.
    fn take(&mut self, flag: u8) -> bool {
        let was = self.has(flag);
        self.set(flag, false);
        was
    }
}

/// The GPS receiver's latest reading: its mean C/N0, and when it came;
/// none before the first since the node started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Reading {
    cn0: u8,
    at: Option<Mark>,
}

impl Reading {
    pub(super) const NONE: Reading = Reading { cn0: 0, at: None };
}

/// What the GPS's rules read of the rest of the node.
#[derive(Clone, Copy, Debug)]
pub(super) struct Situation {
    pub(super) running: bool,
    pub(super) map_point: bool,
    pub(super) carried: bool,
    pub(super) placed: bool,
    pub(super) anchored: bool,
    /// A sleepy node with an anchor it hears (spec "Neighbour status").
    pub(super) anchor_heard: bool,
    /// A sleepy node without an anchor, past its boot listen.
    pub(super) anchorless: bool,
    /// Since when a relay has been on battery, or leaving.
    pub(super) unplugged: Option<Instant>,
    /// The minutes a relay has stood still, folded ([`fold`]).
    pub(super) still_min: u16,
}

fn after_power_ends(s: &Situation, after_power: Duration) -> Option<Instant> {
    Some(s.unplugged? + after_power)
}

/// Whether a sleepy node with no place searches whenever the pause after
/// a search that found nothing allows: with no anchor, or one it does not
/// hear, whose answer cannot tell it where it is (spec "Beats").
fn searches_unplaced(s: &Situation) -> bool {
    !s.placed && !s.anchor_heard
}

impl Node {
    fn searches(&self) -> Option<&Searches> {
        self.sleep().map(|s| &s.searches)
    }

    fn searches_mut(&mut self) -> Option<&mut Searches> {
        self.sleep_mut().map(|s| &mut s.searches)
    }

    fn gps_watch(&self) -> Option<&Watch> {
        match &self.mode {
            Mode::Relay(_, w) => Some(w),
            Mode::Sleepy(_) => None,
        }
    }

    fn gps_watch_mut(&mut self) -> Option<&mut Watch> {
        match &mut self.mode {
            Mode::Relay(_, w) => Some(w),
            Mode::Sleepy(_) => None,
        }
    }

    /// Whether the driver is to run the GPS all the time now
    /// (node.md "A relay's GPS"): until the relay has stood still
    /// a day, or is on battery past its GPS's hour; a sleepy node's runs only
    /// in the searches it asks for.
    fn tracks(&self, s: &Situation) -> bool {
        let Some(w) = self.gps_watch().filter(|_| !s.map_point) else {
            return false;
        };
        let rests =
            s.unplugged.is_some() && w.has(AFTER_POWER_OVER) || u32::from(s.still_min) >= REST_MIN;
        s.carried || w.has(FOLLOW) || !rests
    }

    /// Whether a relay rests its GPS and watches the radio for a sign that
    /// it moves: then the heartbeats of its fixed relay neighbours go to
    /// [`Self::surprise`].
    pub(super) fn watches(&self) -> bool {
        let s = self.gps_situation();
        self.gps_watch().is_some() && s.running && !s.map_point && !self.tracks(&s)
    }

    /// A heartbeat of a fixed relay neighbour came `surprise_db` from that
    /// neighbour's averaged RSSI before it (node.md "A relay's GPS").
    pub(super) fn surprise(
        &mut self,
        surprise_db: f32,
        rotation: Duration,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let watches = self.watches();
        let Some(w) = self.gps_watch_mut() else {
            return;
        };
        if !watches {
            w.since = None;
            return;
        }
        if w.since.is_some_and(|t| now >= t.at() + rotation) {
            let moved =
                w.surprises > 0 && w.sum_milli as f32 / 1000.0 > chi_square_point(w.surprises);
            if moved {
                w.set(DUE, true);
            }
            emit(Action::Trace(Trace::MoveSign {
                surprises: w.surprises,
                sum_milli: w.sum_milli,
                moved,
            }));
            w.since = None;
        }
        if w.since.is_none() {
            *w = Watch {
                since: Some(Mark::of(now)),
                sum_milli: 0,
                surprises: 0,
                ..*w
            };
        }
        if w.surprises == u8::MAX {
            return;
        }
        w.surprises += 1;
        let z2 = surprise_db * surprise_db / SURPRISE_VAR_DB2;
        w.sum_milli = w.sum_milli.saturating_add((z2 * 1000.0) as u32);
    }

    /// The node turned anchorless, or boots as a relay whose GPS rests:
    /// it searches.
    pub(super) fn gps_due(&mut self) {
        match &mut self.mode {
            Mode::Sleepy(s) => s.searches.due = true,
            Mode::Relay(_, w) => w.set(DUE, true),
        }
    }

    /// The node took an anchor, which it hears: a search under way ends
    /// (spec "Beats"). A `Locate` at or before now ends a search
    /// (`docs/core-interface.md`, "Application").
    pub(super) fn gps_anchored(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        if let Some(s) = self.searches_mut() {
            s.due = false;
        }
        if self.gps.until.take().is_some() {
            emit(Action::Locate(now));
        }
    }

    /// A fix came: the search under way is over.
    pub(super) fn gps_fixed(&mut self) {
        self.gps.until = None;
        if let Some(s) = self.searches_mut() {
            s.failed_at = None;
        }
    }

    /// A fix came to a relay and was handled: a far one keeps its GPS on.
    pub(super) fn gps_after_fix(&mut self) {
        let far = self.far();
        if let Some(w) = self.gps_watch_mut() {
            w.set(FOLLOW, far);
        }
    }

    /// A relay is on external power: its GPS's hour on battery counts
    /// afresh from the next time it is not.
    pub(super) fn gps_plugged(&mut self) {
        if let Some(w) = self.gps_watch_mut() {
            w.set(AFTER_POWER_OVER, false);
        }
    }

    /// The node turned relay: a search under way ends.
    pub(super) fn gps_relay(&mut self) {
        self.gps = Gps::NONE;
    }

    /// When a sleepy node's next search is due of its own accord: anchorless,
    /// once a delivery TTL (spec "Sleepy nodes alone"); without a place and
    /// an anchor it hears, when the back-off ends; never at a map point,
    /// where none starts
    /// (spec "Position", the map point), as a time due that starts nothing
    /// stays due. None for a relay, whose GPS has other rules.
    fn sleepy_at(&self, s: &Situation) -> Option<Instant> {
        let searches = self.searches()?;
        if self.gps.until.is_some() || s.map_point {
            return None;
        }
        if searches_unplaced(s) {
            return Some(searches.allowed_at());
        }
        if !s.anchorless {
            return None;
        }
        let ttl = self.config.numbers.delivery_ttl;
        let next = searches.tried_at.map_or(Instant::ZERO, |t| t.at() + ttl);
        Some(next.max(searches.allowed_at()))
    }

    /// Start a search that is due, and end one at its limit; note a
    /// relay's GPS's hour on battery passing.
    pub(super) fn gps_fire(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let s = self.gps_situation();
        // Once past, past until external power ([`Self::gps_plugged`]): the
        // flush of a relay leaving restarts `unplugged` for its own bound,
        // and its GPS is not to wake for it at a low battery.
        let past_hour =
            after_power_ends(&s, self.config.numbers.gps_after_power).is_some_and(|t| now >= t);
        if let Some(w) = self.gps_watch_mut().filter(|_| past_hour) {
            w.set(AFTER_POWER_OVER, true);
        }
        if self.gps.until.is_some_and(|t| now >= t.at()) {
            self.gps.until = None;
            if let Some(searches) = self.searches_mut() {
                searches.failed_at = Some(Mark::of(now));
            }
        }
        if self.search_heard_ends(&s) {
            self.gps.until = None;
            emit(Action::Locate(now));
        }
        let asked = self.sleepy_at(&s).is_some_and(|t| now >= t);
        if let Some(searches) = self.searches_mut().filter(|_| asked) {
            searches.due = true;
        }
        // A search due while it cannot start is dropped.
        let rests = !self.tracks(&s) && !s.map_point;
        let due = match &mut self.mode {
            Mode::Sleepy(sleep) => {
                let searches = &mut sleep.searches;
                // No fix is taken while a map point is set, nor with an
                // anchor, but by a node with no place that does not hear it.
                let anchored = s.anchored && !searches_unplaced(&s);
                let held = now < searches.allowed_at() || s.map_point || anchored;
                core::mem::take(&mut searches.due) && !held
            }
            Mode::Relay(_, w) => {
                // On battery past its GPS's hour a relay searches only at
                // boot and at a sign that it moved.
                let past = s.unplugged.is_some() && w.has(AFTER_POWER_OVER);
                let due = w.take(DUE) | (w.take(STILL_DUE) && !past);
                due && rests
            }
        };
        if !due || self.gps.until.is_some() {
            return;
        }
        let until = Mark::of(now + SEARCH_LIMIT);
        self.gps.until = Some(until);
        if let Some(searches) = self.searches_mut() {
            searches.tried_at = Some(Mark::of(now));
        }
        emit(Action::Locate(until.at()));
    }

    /// When [`Self::gps_fire`] has something to do: a search due by its
    /// time or asked for, which starts or is dropped; a search's limit; a
    /// relay's GPS's hour on battery passing.
    fn gps_due_at(&self) -> Option<Instant> {
        let s = self.gps_situation();
        let (asked, other) = match &self.mode {
            Mode::Sleepy(sleep) => (sleep.searches.due, self.sleepy_at(&s)),
            Mode::Relay(_, w) => (
                w.has(DUE) || w.has(STILL_DUE),
                after_power_ends(&s, self.config.numbers.gps_after_power)
                    .filter(|_| !w.has(AFTER_POWER_OVER)),
            ),
        };
        let asked = (asked || self.search_heard_ends(&s)).then_some(Instant::ZERO);
        earlier(earlier(asked, self.gps.until.map(Mark::at)), other)
    }

    /// Whether a sleepy node's search under way ends as it has an anchor it
    /// hears (spec "Beats").
    fn search_heard_ends(&self, s: &Situation) -> bool {
        self.gps.until.is_some() && self.sleepy() && s.anchor_heard
    }

    pub(super) fn gps_situation(&self) -> Situation {
        Situation {
            running: self.stage == Stage::Running,
            map_point: self.motion.map_point(),
            carried: self.motion.carried(),
            placed: self.motion.placed(),
            anchored: self.anchored_sleepy(),
            anchor_heard: self.anchored_sleepy() && self.anchor_unheard().is_none(),
            anchorless: self.in_anchorless_mode(),
            unplugged: self.unplugged(),
            still_min: self.still_min,
        }
    }

    /// Count the time this relay has stood still up to `now`, by what the
    /// node has been since it last counted (node.md "A relay's GPS"): a
    /// relay that stands at its place counts, a sleepy node pauses the
    /// count, and anything else ends it. Counted at the start of each
    /// event and at its end, so that each stretch is counted by what the
    /// node was through it.
    pub(super) fn count_still(&mut self, now: Instant) {
        let t = Mark::of(now);
        if !self.motion.stands() {
            self.still_min = 0;
        } else if let Some(counted) = self.still_counted.filter(|_| !self.sleepy()) {
            let mins = (t.secs() - counted.secs()) / 60;
            let was = u32::from(self.still_min);
            let is = was + mins;
            if is > REST_MIN && is >= still_mark(was.max(REST_MIN)) {
                if let Some(w) = self.gps_watch_mut() {
                    w.set(STILL_DUE, true);
                }
            }
            self.still_min = fold(is);
            // The part of a minute left counts on.
            self.still_counted = Some(counted.after(mins * 60));
            return;
        }
        self.still_counted = Some(t);
    }

    /// The node took a new place at `now`: it has stood still there for
    /// no time.
    pub(super) fn still_from(&mut self, now: Instant) {
        self.still_min = 0;
        self.still_counted = Some(Mark::of(now));
    }

    /// When the GPS is due ([`Self::gps_due_at`]), or a relay that stands still
    /// next rests its GPS or searches: its still time, counted at the
    /// start of the event, reaches a mark.
    pub(super) fn gps_at(&self) -> Option<Instant> {
        earlier(self.gps_due_at(), self.still_at())
    }

    fn still_at(&self) -> Option<Instant> {
        let counted = self.still_counted?;
        if !self.motion.stands() || self.sleepy() {
            return None;
        }
        let m = u32::from(self.still_min);
        Some(counted.after((still_mark(m) - m) * 60).at())
    }

    /// The surprises summed in the rotation under way.
    #[cfg(test)]
    pub(super) fn surprises(&self) -> u8 {
        self.gps_watch().map_or(0, |w| w.surprises)
    }

    /// Whether a relay's GPS rests as it has been on battery past its hour.
    #[cfg(test)]
    pub(super) fn after_power_over(&self) -> bool {
        self.gps_watch().is_some_and(|w| w.has(AFTER_POWER_OVER))
    }

    /// Whether the driver is to run the GPS all the time now
    /// (node.md "A relay's GPS").
    pub fn gps_tracks(&self) -> bool {
        self.tracks(&self.gps_situation())
    }

    /// The receiver's reading at `now`: the mean C/N0 of the satellites
    /// it used, kept or dropped, 0 for none (spec "Neighbour status").
    pub(super) fn signal(&mut self, cn0: u8, now: Instant) {
        self.gps_reading = Reading {
            cn0,
            at: Some(Mark::of(now)),
        };
    }

    /// The latest reading's mean C/N0, and how long ago it was at `now`,
    /// the GPS running or at rest since (spec "Neighbour status").
    pub(super) fn gps_reading(&self, now: Instant) -> (u8, ReadingAge) {
        let Reading { cn0, at } = self.gps_reading;
        match at {
            None => (0, ReadingAge::NONE),
            Some(at) => (
                cn0,
                ReadingAge::from_minutes(Mark::of(now).secs().saturating_sub(at.secs()) / 60),
            ),
        }
    }

    /// Whether a fix at `position` passes the check against the fixed
    /// relays this node knows at `now` (spec "Position"); with no place it
    /// cannot rebuild where they are, so it passes. A sleepy node's
    /// position is its anchor's and a carried relay's its own latest fix,
    /// so neither says where it was heard from.
    pub fn fix_in_reach(&self, position: Position, now: Instant) -> bool {
        if !self.placed() {
            return true;
        }
        let plane = LocalPlane::new(position);
        let mut known = (self.neighbours.unexpired(now))
            .filter(|(_, n)| n.holds_mail())
            .map(|(_, n)| n.position)
            .peekable();
        known.peek().is_none()
            || known.any(|p| plane.point(p).distance_m(Default::default()) <= HEARING_RADIUS_M)
    }
}
