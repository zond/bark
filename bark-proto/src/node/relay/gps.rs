//! When a node runs its GPS (spec "Position", "Beats"): a sleepy node's
//! searches ([`Action::Locate`]), and a relay's GPS that runs or rests and,
//! resting, watches its neighbours' heartbeats for a sign that it moved;
//! a relay that has stood still for a day rests it and searches now and
//! then.

use super::{Node, Stage};
use crate::event::{Action, Trace};
use crate::geo::LocalPlane;
use crate::gps::{
    BACKOFF, HEARING_RADIUS_M, SEARCH_LIMIT, STILL_REST, STILL_SEARCH_EVERY, STILL_SLOWER,
};
use crate::node::Config;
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

/// A node's GPS: the search under way, and what its role keeps. Times are
/// whole seconds, so that the node stays within the size
/// `docs/core-interface.md`, "Memory", gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Gps {
    until: Option<Mark>,
    /// A node is sleepy or a relay at a time, so the two share the room;
    /// each starts afresh when the node takes its role.
    role: Role,
}

/// [`Searches`] or [`Watch`], their fields held in the variants so that
/// the tag fits beside them and the node stays within its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Sleepy {
        failed_at: Option<Mark>,
        tried_at: Option<Mark>,
        due: bool,
    },
    Relay {
        since: Option<Mark>,
        sum_milli: u32,
        surprises: u8,
        flags: u8,
    },
}

impl From<Searches> for Role {
    fn from(s: Searches) -> Role {
        Role::Sleepy {
            failed_at: s.failed_at,
            tried_at: s.tried_at,
            due: s.due,
        }
    }
}

impl From<Watch> for Role {
    fn from(w: Watch) -> Role {
        Role::Relay {
            since: w.since,
            sum_milli: w.sum_milli,
            surprises: w.surprises,
            flags: w.flags,
        }
    }
}

/// A sleepy node's searches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Searches {
    /// When its last search found nothing, until a fix comes.
    failed_at: Option<Mark>,
    tried_at: Option<Mark>,
    due: bool,
}

/// A relay's watch on its radio, and what keeps its GPS running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Watch {
    since: Option<Mark>,
    /// The sum of the rotation's squared surprises over
    /// [`SURPRISE_VAR_DB2`], in thousandths.
    sum_milli: u32,
    surprises: u8,
    flags: u8,
}

const DUE: u8 = 1;

/// Its last fix was far: its GPS runs until it is carried or a fix is
/// near.
const FOLLOW: u8 = 2;

/// It has been on battery longer than [`Config::gps_after_power`]: its
/// GPS rests.
const AFTER_POWER_OVER: u8 = 4;

/// It has stood still to a mark of its searches: it searches, unless it
/// is on battery past its GPS's hour.
const STILL_DUE: u8 = 8;

impl Watch {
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

impl Gps {
    /// A GPS with nothing kept, for a node of the role `sleepy` says.
    pub(super) const fn new(sleepy: bool) -> Gps {
        Gps {
            until: None,
            role: Self::fresh(sleepy),
        }
    }

    const fn fresh(sleepy: bool) -> Role {
        match sleepy {
            true => Role::Sleepy {
                failed_at: None,
                tried_at: None,
                due: false,
            },
            false => Role::Relay {
                since: None,
                sum_milli: 0,
                surprises: 0,
                flags: 0,
            },
        }
    }

    fn is_sleepy(&self) -> bool {
        matches!(self.role, Role::Sleepy { .. })
    }

    /// The node took the role `sleepy` says while it boots: what the other
    /// role kept goes, and a search under way runs on.
    pub(super) fn follow(&mut self, sleepy: bool) {
        if self.is_sleepy() != sleepy {
            self.role = Self::fresh(sleepy);
        }
    }

    /// A sleepy node's searches, changed by `f`. Every change of role sets
    /// the form ([`Self::follow`], [`Self::sleepy`], [`Self::relay`]).
    fn searches<R>(&mut self, f: impl FnOnce(&mut Searches) -> R) -> R {
        debug_assert!(self.is_sleepy(), "a relay's GPS has no searches");
        let mut s = self.searches_now();
        let r = f(&mut s);
        self.role = s.into();
        r
    }

    /// A relay's watch, changed by `f` ([`Self::searches`]).
    fn watch<R>(&mut self, f: impl FnOnce(&mut Watch) -> R) -> R {
        debug_assert!(!self.is_sleepy(), "a sleepy node's GPS has no watch");
        let mut w = self.watch_now();
        let r = f(&mut w);
        self.role = w.into();
        r
    }

    fn searches_now(&self) -> Searches {
        match self.role {
            Role::Sleepy {
                failed_at,
                tried_at,
                due,
            } => Searches {
                failed_at,
                tried_at,
                due,
            },
            Role::Relay { .. } => Searches::default(),
        }
    }

    fn watch_now(&self) -> Watch {
        match self.role {
            Role::Relay {
                since,
                sum_milli,
                surprises,
                flags,
            } => Watch {
                since,
                sum_milli,
                surprises,
                flags,
            },
            Role::Sleepy { .. } => Watch::default(),
        }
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
    pub(super) sleepy: bool,
    pub(super) running: bool,
    pub(super) map_point: bool,
    pub(super) carried: bool,
    pub(super) placed: bool,
    pub(super) anchored: bool,
    /// A sleepy node without an anchor, past its boot listen.
    pub(super) anchorless: bool,
    /// Since when a relay has been on battery, or leaving.
    pub(super) unplugged: Option<Instant>,
    /// The minutes a relay has stood still, folded ([`fold`]).
    pub(super) still_min: u16,
}

impl Gps {
    /// Whether the driver is to run the GPS all the time now
    /// (node.md "A relay's GPS"): until the relay has stood still
    /// a day, or is on battery past its GPS's hour; a sleepy node's runs only
    /// in the searches it asks for.
    pub(super) fn tracks(&self, s: &Situation) -> bool {
        if s.sleepy || s.map_point {
            return false;
        }
        let w = self.watch_now();
        let rests =
            s.unplugged.is_some() && w.has(AFTER_POWER_OVER) || u32::from(s.still_min) >= REST_MIN;
        s.carried || w.has(FOLLOW) || !rests
    }

    /// Whether a relay rests its GPS and watches the radio for a sign that
    /// it moves: then the heartbeats of its fixed relay neighbours go to
    /// [`Gps::surprise`].
    pub(super) fn watches(&self, s: &Situation) -> bool {
        !s.sleepy && s.running && !s.map_point && !self.tracks(s)
    }

    /// A heartbeat of a fixed relay neighbour came `surprise_db` from that
    /// neighbour's averaged RSSI before it (node.md "A relay's GPS").
    pub(super) fn surprise(
        &mut self,
        s: &Situation,
        surprise_db: f32,
        rotation: Duration,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let watches = self.watches(s);
        self.watch(|w| {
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
        });
    }

    /// The node turned anchorless, or boots as a relay whose GPS rests:
    /// it searches.
    pub(super) fn due(&mut self, sleepy: bool) {
        if sleepy {
            self.searches(|s| s.due = true);
        } else {
            self.watch(|w| w.set(DUE, true));
        }
    }

    /// The node took an anchor and works by its position: a search under
    /// way ends, unless the node has no place. A `Locate` at or before now
    /// ends a search (`docs/core-interface.md`, "Application").
    pub(super) fn anchored(&mut self, placed: bool, now: Instant, emit: &mut dyn FnMut(Action)) {
        if Self::searches_anchored(placed) {
            return;
        }
        self.searches(|s| s.due = false);
        if self.until.take().is_some() {
            emit(Action::Locate(now));
        }
    }

    pub(super) fn fixed(&mut self, sleepy: bool) {
        self.until = None;
        if sleepy {
            self.searches(|s| s.failed_at = None);
        }
    }

    /// A fix came to a relay and was handled: a `far` one keeps its GPS on.
    pub(super) fn after_fix(&mut self, sleepy: bool, far: bool) {
        if !sleepy {
            self.watch(|w| w.set(FOLLOW, far));
        }
    }

    /// A relay is on external power: its GPS's hour on battery counts
    /// afresh from the next time it is not.
    pub(super) fn plugged(&mut self) {
        if !self.is_sleepy() {
            self.watch(|w| w.set(AFTER_POWER_OVER, false));
        }
    }

    pub(super) fn relay(&mut self) {
        *self = Gps::new(false);
    }

    /// A relay's still time reached a mark of its searches.
    fn still_due(&mut self) {
        self.watch(|w| w.set(STILL_DUE, true));
    }

    /// The node turned sleepy: a search under way runs on as a sleepy
    /// node's.
    pub(super) fn sleepy(&mut self) {
        self.role = Searches::default().into();
    }

    fn after_power_ends(s: &Situation, after_power: Duration) -> Option<Instant> {
        Some(s.unplugged? + after_power)
    }

    fn allowed_at(&self) -> Instant {
        self.searches_now()
            .failed_at
            .map_or(Instant::ZERO, |t| t.at() + BACKOFF)
    }

    /// Whether a sleepy node searches while it has an anchor: only one
    /// with no place, which cannot rebuild its anchor's position without
    /// a fix of its own.
    fn searches_anchored(placed: bool) -> bool {
        !placed
    }

    /// When a sleepy node's next search is due of its own accord: anchorless,
    /// once a delivery TTL (spec "Sleepy nodes alone"); without a place,
    /// when the back-off ends; never at a map point, where none starts
    /// (spec "Position", the map point), as a time due that starts nothing
    /// stays due. None for a relay, whose GPS has other rules.
    fn sleepy_at(&self, s: &Situation, delivery_ttl: Duration) -> Option<Instant> {
        if !s.sleepy || self.until.is_some() || s.map_point {
            return None;
        }
        if Self::searches_anchored(s.placed) {
            return Some(self.allowed_at());
        }
        if !s.anchorless {
            return None;
        }
        let tried = self.searches_now().tried_at;
        let next = tried.map_or(Instant::ZERO, |t| t.at() + delivery_ttl);
        Some(next.max(self.allowed_at()))
    }

    /// Start a search that is due, and end one at its limit; note a
    /// relay's GPS's hour on battery passing.
    pub(super) fn fire(
        &mut self,
        s: &Situation,
        config: &Config,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        // Once past, past until external power ([`Self::plugged`]): the
        // flush of a relay leaving restarts `unplugged` for its own bound,
        // and its GPS is not to wake for it at a low battery.
        if !s.sleepy && Self::after_power_ends(s, config.gps_after_power).is_some_and(|t| now >= t)
        {
            self.watch(|w| w.set(AFTER_POWER_OVER, true));
        }
        if self.until.is_some_and(|t| now >= t.at()) {
            self.until = None;
            if s.sleepy {
                self.searches(|s| s.failed_at = Some(Mark::of(now)));
            }
        }
        if self
            .sleepy_at(s, config.delivery_ttl)
            .is_some_and(|t| now >= t)
        {
            self.searches(|s| s.due = true);
        }
        // A search due while it cannot start is dropped.
        let due = if s.sleepy {
            // No fix is taken while a map point is set, nor with an anchor.
            let anchored = s.anchored && !Self::searches_anchored(s.placed);
            let held = now < self.allowed_at() || s.map_point || anchored;
            self.searches(|s| core::mem::take(&mut s.due)) && !held
        } else {
            let rests = !self.tracks(s) && !s.map_point;
            // On battery past its GPS's hour a relay searches only at boot and
            // at a sign that it moved.
            let past = s.unplugged.is_some() && self.watch_now().has(AFTER_POWER_OVER);
            let due = self.watch(|w| w.take(DUE) | (w.take(STILL_DUE) && !past));
            due && rests
        };
        if !due || self.until.is_some() {
            return;
        }
        let until = Mark::of(now + SEARCH_LIMIT);
        self.until = Some(until);
        if s.sleepy {
            self.searches(|s| s.tried_at = Some(Mark::of(now)));
        }
        emit(Action::Locate(until.at()));
    }

    /// When [`Self::fire`] has something to do: a search due by its time
    /// or asked for, which starts or is dropped; a search's limit; a
    /// relay's GPS's hour on battery passing.
    pub(super) fn due_at(&self, s: &Situation, config: &Config) -> Option<Instant> {
        let (asked, other) = if s.sleepy {
            (
                self.searches_now().due,
                self.sleepy_at(s, config.delivery_ttl),
            )
        } else {
            let w = self.watch_now();
            (
                w.has(DUE) || w.has(STILL_DUE),
                Self::after_power_ends(s, config.gps_after_power)
                    .filter(|_| !w.has(AFTER_POWER_OVER)),
            )
        };
        let asked = asked.then_some(Instant::ZERO);
        earlier(earlier(asked, self.until.map(Mark::at)), other)
    }
}

impl<const H: usize, const Q: usize> Node<H, Q> {
    pub(super) fn gps_situation(&self) -> Situation {
        Situation {
            sleepy: self.sleepy(),
            running: self.stage == Stage::Running,
            map_point: self.motion.map_point(),
            carried: self.motion.carried(),
            placed: self.motion.placed(),
            anchored: self.anchored_sleepy(),
            anchorless: self.anchorless(),
            unplugged: self.unplugged(),
            still_min: self.still_min,
        }
    }

    /// Count the time this relay has stood still up to `now`, by what the
    /// node has been since it last counted (node.md "A relay's GPS"): a relay that stands at its place counts, a sleepy node pauses
    /// the count, and anything else ends it. Counted at the start of each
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
                self.gps.still_due();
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

    /// When the GPS is due ([`Gps::due_at`]), or a relay that stands still
    /// next rests its GPS or searches: its still time, counted at the
    /// start of the event, reaches a mark.
    pub(super) fn gps_at(&self) -> Option<Instant> {
        let gps = self.gps.due_at(&self.gps_situation(), &self.config);
        earlier(gps, self.still_at())
    }

    pub(super) fn gps_fire(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let s = self.gps_situation();
        self.gps.fire(&s, &self.config, now, emit);
    }

    fn still_at(&self) -> Option<Instant> {
        let counted = self.still_counted?;
        if !self.motion.stands() || self.sleepy() {
            return None;
        }
        let m = u32::from(self.still_min);
        Some(counted.after((still_mark(m) - m) * 60).at())
    }

    /// Whether a relay's GPS rests as it has been on battery past its hour.
    #[cfg(test)]
    pub(super) fn after_power_over(&self) -> bool {
        self.gps.watch_now().has(AFTER_POWER_OVER)
    }

    /// Whether the driver is to run the GPS all the time now
    /// (node.md "A relay's GPS").
    pub fn gps_tracks(&self) -> bool {
        self.gps.tracks(&self.gps_situation())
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

    /// Whether a fix at `position` passes the check against the relays this
    /// node knows (spec "Position"); with no place it cannot rebuild where
    /// they are, so it passes.
    pub fn fix_in_reach(&self, position: Position) -> bool {
        if !self.placed() {
            return true;
        }
        let plane = LocalPlane::new(position);
        let mut known = self.neighbours().map(|n| n.position).peekable();
        known.peek().is_none()
            || known.any(|p| plane.point(p).distance_m(Default::default()) <= HEARING_RADIUS_M)
    }
}
