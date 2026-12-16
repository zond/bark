//! A node's role by its power. On external power it is a relay. On battery
//! a fixed relay relays on until its battery is low, and without battery
//! levels relays on; a carried one turns sleepy at once
//! (spec "Nodes", "Sleepy nodes"). Here too are the flush of a relay that
//! leaves and a role a person forced. The battery's readings are
//! `relay/battery.rs`'s.

use super::{gps, Config, Mode, Node, Power, Sleep, Stage};
use crate::event::{Action, AnchorlessWhy, AppEvent, Trace};
use crate::store::Role;
use crate::tables::delivery::{Holds, Queued};
use crate::tables::records::Record;
use crate::tables::send_queue::{Outgoing, State};
use crate::time::Instant;
use crate::wire::HeartbeatRole;

/// The role a person forced on a node (spec "Nodes").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forced {
    /// A relay, whatever its power, until the power changes or its
    /// battery is low.
    Relay,
    /// Sleepy, whatever its power, until the power changes.
    Sleepy,
}

/// A turn the node's power calls for ([`Node::follow_power`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// A sleepy node relays again.
    Relay,
    /// A relay leaves, its battery low.
    Low,
    /// A relay leaves, carried on battery.
    Carried,
    /// A relay leaves, on battery with no place.
    Unplaced,
}

impl Node {
    /// Whether this node is sleepy now.
    pub fn sleepy(&self) -> bool {
        matches!(self.mode, Mode::Sleepy(_))
    }

    /// The role a person forced on the node, while it lasts.
    pub fn forced(&self) -> Option<Forced> {
        self.battery.forced()
    }

    /// Whether this relay on battery is to turn sleepy: it takes no more
    /// mail, and flushes what it holds first (spec "Sleepy nodes").
    pub fn leaving(&self) -> bool {
        matches!(self.mode, Mode::Relay(Power::Leaving(_), _))
    }

    /// The role its heartbeats tell (spec "Packet formats"): a sleepy
    /// node's with an anchor or not, booting or not.
    pub fn told_role(&self) -> HeartbeatRole {
        match self.mode {
            Mode::Sleepy(_) if self.anchored_sleepy() => HeartbeatRole::Sleepy,
            Mode::Sleepy(_) => HeartbeatRole::Anchorless,
            Mode::Relay(Power::Leaving(_), _) => HeartbeatRole::Leaving,
            Mode::Relay(..) => HeartbeatRole::Relay,
        }
    }

    /// Since when a relay has been on battery; once it is leaving, since
    /// when it has been leaving.
    pub(super) fn unplugged(&self) -> Option<Instant> {
        match self.mode {
            Mode::Relay(Power::Battery(t) | Power::Leaving(t), _) => Some(t),
            Mode::Relay(Power::External, _) | Mode::Sleepy(_) => None,
        }
    }

    /// Whether the node boots with its battery low: its battery had turned
    /// it sleepy (spec "Sleepy nodes"). Not without battery levels, which
    /// would never read high.
    pub(super) fn low_at_boot(config: &Config) -> bool {
        config.node.reads_battery
            && config
                .node
                .stored
                .is_some_and(|s| s.role == Role::Sleepy { by_battery: true })
    }

    /// Sleepy by its power, not forced: by its battery if that is low, or
    /// while it boots if its battery had turned it sleepy before, whatever
    /// it read since; it relays again once its battery is not low.
    fn sleepy_by_power(&self) -> Mode {
        let by_battery = match self.stage {
            Stage::Booting { .. } => Self::low_at_boot(&self.config),
            Stage::Off | Stage::Running => self.battery.low(),
        };
        let free = self.battery.forced().is_none();
        Mode::Sleepy(Sleep::new(by_battery && free))
    }

    /// When the first rotation that began at `from` ends; two for a sleepy
    /// node, as a listening receiver misses one heartbeat in ten
    /// (spec "Channel at boot").
    pub(super) fn boot_end(&self, from: Instant) -> Instant {
        let rotations = if self.sleepy() { 2 } else { 1 };
        from + self.config.numbers.boot_listen.mul(rotations)
    }

    /// A booting node's first rotation ends again by its mode, which has
    /// changed.
    fn boot_ends_again(&mut self) -> Instant {
        let Stage::Booting { from, .. } = self.stage else {
            unreachable!("called while booting");
        };
        let ends = self.boot_end(from);
        self.stage = Stage::Booting { from, ends };
        ends
    }

    /// A relay on `power`, its GPS's watch kept if it was one.
    fn relay_on(&mut self, power: Power) {
        self.mode = match self.mode {
            Mode::Relay(_, watch) => Mode::Relay(power, watch),
            Mode::Sleepy(_) => Mode::Relay(power, gps::Watch::NONE),
        };
    }

    pub(super) fn power(&mut self, external: bool, now: Instant, emit: &mut dyn FnMut(Action)) {
        let sleepy = !external;
        self.battery.power(external);
        if self.battery.forced().is_some() {
            return;
        }
        if self.booting() {
            self.power_at_boot(sleepy, now, emit);
            return;
        }
        match (sleepy, self.mode) {
            (false, Mode::Sleepy(_)) => self.turn_relay(Power::External, now, emit),
            // Back while it relays on battery, or during the flush: it
            // holds mail again, and what was flushed stays queued.
            (false, Mode::Relay(..)) => {
                self.relay_on(Power::External);
                self.gps_plugged();
            }
            (true, Mode::Relay(Power::External, _)) => self.relay_on(Power::Battery(now)),
            (true, _) => {}
        }
    }

    /// The power reported while the node boots, on battery if `sleepy`.
    /// Nobody depends on a node that boots, so its mode follows each
    /// report.
    fn power_at_boot(&mut self, sleepy: bool, now: Instant, emit: &mut dyn FnMut(Action)) {
        // A fixed relay rebooted on battery relays on, its GPS's hour
        // counted from the boot.
        let kept = self
            .config
            .node
            .stored
            .is_some_and(|s| s.role == Role::Relay && !s.carried);
        let turns = sleepy && !kept;
        let was = self.sleepy();
        match (turns, was) {
            (true, true) => {}
            (true, false) => {
                self.mode = self.sleepy_by_power();
                self.booted_sleepy();
            }
            (false, _) if sleepy => self.relay_on(Power::Battery(now)),
            (false, _) => self.relay_on(Power::External),
        }
        // A relay keeps no anchor's entry, the stored one's neither.
        if !turns {
            self.neighbours.pin(None);
        }
        if !sleepy {
            self.gps_plugged();
        }
        if turns {
            self.boot_burst_sleepy(now);
        } else if was {
            self.begin_slots(now);
        }
        let told = self.stage.boot_ends();
        let ends = self.boot_ends_again();
        if !(sleepy && self.resume_stored_anchor(now, emit)) && told != Some(ends) {
            // Told again only when its end moved: the boot told the
            // rest.
            emit(Action::App(AppEvent::Boot {
                relays: self.relays_known(now),
                ends: Some(ends),
            }));
        }
    }

    /// A sleepy node that boots with no anchor takes the one stored, if
    /// any: whether it did. A stored anchor whose kept entry shares no
    /// format is not taken, nor its entry kept: the node chooses as at its
    /// first choice (spec "Relay choice", after a reboot).
    fn resume_stored_anchor(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        let Some(a) = (self.config.node.stored)
            .and_then(|s| s.anchor)
            .filter(|_| self.anchor().is_none())
        else {
            return false;
        };
        if !self.neighbours.get(a.id).is_none_or(|n| n.shares()) {
            self.neighbours.pin(None);
            return false;
        }
        self.resume_anchor(a, now, emit);
        true
    }

    /// The role a hold of the button gives now, if one would be taken
    /// (spec "Nodes"; node.md "Screen and buttons"): sleepy for a relay that is not
    /// leaving, else relay, but not on battery at its low level (roadmap
    /// D252).
    pub fn hold(&self) -> Option<Forced> {
        if self.stage == Stage::Off {
            return None;
        }
        if !self.sleepy() && !self.leaving() {
            return Some(Forced::Sleepy);
        }
        let low = !self.battery.on_usb() && self.battery.low();
        (!low).then_some(Forced::Relay)
    }

    /// A person holds the button: the node takes the role [`Self::hold`]
    /// gives, forced until the power changes (spec "Nodes").
    pub(super) fn force(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(role) = self.hold() else {
            return;
        };
        let booting = self.booting();
        match role {
            // Nobody depends on a node that boots (`power`).
            Forced::Sleepy if booting => {
                self.mode = Mode::Sleepy(Sleep::new(false));
                self.booted_sleepy();
                self.boot_burst_sleepy(now);
            }
            Forced::Sleepy => self.leave(now),
            Forced::Relay => {
                let power = if self.battery.on_usb() {
                    Power::External
                } else {
                    Power::Battery(now)
                };
                // The person asks who is in reach: a burst at once, which
                // ends one that runs (spec "Heartbeat"). A node that had no
                // slots begins them after it. As a relay it has a position
                // to send only with a place, whatever it sent sleepy.
                match self.motion.placed() {
                    true => self.begin_burst(now),
                    false => self.end_burst(),
                }
                match self.mode {
                    // A relay in its first rotation, which is a relay's.
                    Mode::Sleepy(_) if booting => {
                        self.relay_on(power);
                        self.begin_slots(now);
                        let ends = self.boot_ends_again();
                        emit(Action::App(AppEvent::Boot {
                            relays: self.relays_known(now),
                            ends: Some(ends),
                        }));
                    }
                    Mode::Sleepy(_) => {
                        self.turn_relay(power, now, emit);
                        self.burst_says_change();
                    }
                    // Leaving: its leave ends. It keeps what it had not
                    // handed on and relays it on, and its slots.
                    Mode::Relay(..) => {
                        self.relay_on(power);
                        if power == Power::External {
                            self.gps_plugged();
                        }
                    }
                }
            }
        }
        self.battery.force(Some(role));
        emit(Action::Trace(Trace::Forced {
            sleepy: role == Forced::Sleepy,
        }));
    }

    pub(super) fn battery_read(&mut self, level: crate::status::Battery, low: bool) {
        self.battery.read(level, low);
    }

    /// What the node's power, battery and place call for now, if anything
    /// (spec "Sleepy nodes"): a sleepy node turned so by its battery
    /// relays again once that is not low while it is fixed; a relay on
    /// battery leaves when its battery is low, or when it is carried or has
    /// no place, unless a person forced it to relay.
    fn power_calls(&self) -> Option<Turn> {
        if self.stage != Stage::Running {
            return None;
        }
        match self.mode {
            Mode::Sleepy(s) => {
                let free = self.battery.forced().is_none();
                let fixed = self.motion.placed() && !self.motion.carried();
                let relays = free && s.by_battery && !self.battery.low() && fixed;
                relays.then_some(Turn::Relay)
            }
            Mode::Relay(Power::Leaving(_), _) => None,
            Mode::Relay(power, _) => {
                let on_battery = power != Power::External;
                if on_battery && self.battery.low() {
                    Some(Turn::Low)
                } else if self.forced() == Some(Forced::Relay) {
                    None
                } else if on_battery && self.motion.carried() {
                    Some(Turn::Carried)
                } else if on_battery && !self.motion.placed() {
                    Some(Turn::Unplaced)
                } else {
                    None
                }
            }
        }
    }

    /// Take the turn the node's power calls for. What it reads changes only
    /// at a report of power or of the battery, the button, a fix, a map
    /// point and the boot's end, which call this.
    pub(super) fn follow_power(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        match self.power_calls() {
            None => {}
            Some(Turn::Relay) => self.turn_relay(Power::Battery(now), now, emit),
            Some(Turn::Low) => {
                emit(Action::Trace(Trace::BatteryLow));
                self.battery.force(None);
                self.leave(now);
            }
            Some(Turn::Carried) => {
                emit(Action::Trace(Trace::CarriedOnBattery));
                self.leave(now);
            }
            Some(Turn::Unplaced) => {
                emit(Action::Trace(Trace::UnplacedOnBattery));
                self.leave(now);
            }
        }
    }

    /// Whether the node's power calls for nothing more now.
    pub(super) fn power_followed(&self) -> bool {
        self.power_calls().is_none()
    }

    /// When the flush of a relay that leaves is over, and it turns sleepy:
    /// once each message has had its flush, or a delivery TTL after it
    /// began at the latest.
    pub(super) fn flush_over_at(&self) -> Option<Instant> {
        let Mode::Relay(Power::Leaving(since), _) = self.mode else {
            return None;
        };
        Some(if self.flushed() {
            Instant::ZERO
        } else {
            since + self.config.numbers.delivery_ttl
        })
    }

    /// The flush before the turn to sleepy begins, and the burst ends
    /// (spec "Heartbeat"). It lasts a delivery TTL at most: held up longer
    /// by the duty cap or a busy channel, a node with a low battery would
    /// listen until it is flat.
    fn leave(&mut self, now: Instant) {
        self.forwarding.feed_due = true;
        self.end_burst();
        self.relay_on(Power::Leaving(now));
    }

    /// Whether each message of the delivery queue has had its flush, but
    /// those that wait for a neighbour, which the turn hands on, and no
    /// hand-over to a sleepy node or of the flush is queued.
    fn flushed(&self) -> bool {
        let unflushed = |q: &Queued| matches!(q.holds, Holds::Here { flushed: false, .. });
        !self.delivery.iter().any(unflushed) && !self.queue.iter().any(|o| o.kind.delivers())
    }

    /// Plugged in, or its battery high again: a relay at once.
    fn turn_relay(&mut self, power: Power, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.mode = Mode::Relay(power, gps::Watch::NONE);
        // Its anchor went with the mode: the wait for it ends.
        self.anchor_wait_ends(now);
        self.replane();
        self.gps_relay();
        self.fixed_here(now);
        // Its GPS may rest by the time it stood still before it was sleepy;
        // it searches all the same for the fix that tells where it is now.
        if !self.gps_tracks() {
            self.gps_due();
        }
        self.neighbours.pin(None);
        // A relay sends its own position, and one with no place has none
        // to send: its burst, begun sleepy with its anchor's, ends.
        if !self.sends_position() {
            self.end_burst();
        }
        self.begin_slots(now);
        self.radio.sweep.restart(now);
        emit(Action::Listen(self.home));
        emit(Action::Trace(Trace::Role { sleepy: false }));
        self.changed();
    }

    /// Sleepy, holding nothing, with an anchor chosen as at the end of a
    /// first rotation.
    pub(super) fn turn_sleepy(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.mode = self.sleepy_by_power();
        self.motion.turned_sleepy();
        self.heard.clear();
        // One set aside for the inbox stays so: it still ends here.
        let me = self.id;
        let held = self
            .queue
            .iter()
            .position(|o| o.held() && o.message.dst_id() != me);
        if let Some(h) = held.and_then(|i| self.queue.remove(i)) {
            // Its application's message for a node it owned: routed on, as
            // a sleepy node owns no other node's message, and its own
            // afresh, not arrived, so that a return of it goes back to the
            // application.
            let id = h.msg_id();
            if let Some(r) = self.records.get_mut(id) {
                if let Some(tag) = r.tag() {
                    *r = Record::own(id, tag, now);
                }
            }
            let _ = self.queue.push(Outgoing {
                state: State::Queued,
                ..h
            });
        }
        self.radio.sweep.clear_move();
        self.radio.beacon.sleepy();
        emit(Action::Trace(Trace::Role { sleepy: true }));
        let old = self.home;
        // The turn is said by a change heartbeat on the home its neighbours
        // and sleepy nodes know it by, the one before the anchor taken
        // below may move it: any change owed is dropped and owed afresh
        // there. Where the home stays and an anchor is taken, its first
        // beat, at once on the same channel, says it instead, and the
        // change is dropped again.
        self.radio.beacon.no_change();
        self.changed();
        if !self.anchor_turned_sleepy(now, emit) {
            self.leave_anchor(AnchorlessWhy::TurnedSleepy, now, emit);
        }
        if self.home == old && self.anchor().is_some() {
            self.radio.beacon.no_change();
        }
        // A turn is no end of a message (spec "Overload waits").
        self.hand_on(now, emit);
    }
}
