//! A neighbour's status asked and told (spec "Neighbour status"), and a
//! sleepy node's ask of its anchor for its position (spec "Beats").
//! Pending questions and answers are marks in the neighbour table, and an
//! answer to a sleepy node in the heard table a mark there; the status job
//! sends one frame at a time and never resends: the application, or the
//! next beat, asks again.

use super::{Job, Node};
use crate::event::{Action, AppEvent, Frame, Trace};
use crate::ids::NodeId;
use crate::node::mac;
use crate::radio::MIN_PREAMBLE_SYMBOLS;
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::status::Status;
use crate::tables::budget::REPLY_RESERVE;
use crate::time::Instant;
use crate::wire::{Packet, StatusFrame};

/// The status job's state, in 16 bytes: the node's state outside its
/// tables is held under 1 KiB (`docs/core-interface.md`, "Memory").
#[derive(Clone, Copy, Debug)]
pub(super) struct Asking {
    /// The frame under way: to whom, whether it tells, and the checks
    /// that found its channel busy.
    current: Option<(NodeId, bool, u8)>,
    /// Not before this: a listen-before-talk backoff or the bucket;
    /// [`Instant::MAX`] while no neighbour is marked.
    ready_at: Instant,
}

impl Asking {
    pub(super) const IDLE: Asking = Asking {
        current: None,
        ready_at: Instant::MAX,
    };

    /// A neighbour was marked at `now`: due now, unless a wait is under
    /// way.
    fn marked(&mut self, now: Instant) {
        if self.ready_at == Instant::MAX {
            self.ready_at = now;
        }
    }
}

impl Node {
    /// What this node's screen shows of it now, and its status tells.
    pub fn status(&self, now: Instant) -> Status {
        let (gps_cn0, gps_age) = self.gps_reading(now);
        Status {
            address: self.address(),
            sleepy: self.sleepy(),
            anchored: self.anchor().is_some(),
            carried: self.carried(),
            battery: self.battery.status(),
            neighbours: self.neighbour_counts(now),
            gps_cn0,
            gps_age,
            version: self.config.node.version,
            gathering: self.spread.gathering_status(),
        }
    }

    /// The application asks neighbour `id` for its status.
    pub(super) fn ask(&mut self, id: NodeId, now: Instant) {
        if self.neighbours.status_due(id, false, now) {
            self.radio.asking.marked(now);
        }
    }

    /// A beat went to the anchor, on its channel: a node that does not
    /// know its anchor's position asks it, until it takes an answer (spec
    /// "Beats"). Its anchor's entry is kept whatever its age, so it is a
    /// live neighbour.
    pub(super) fn ask_anchor(&mut self, now: Instant) {
        let Some(a) = self.sleep().and_then(|s| s.anchor).filter(|a| !a.known) else {
            return;
        };
        if self.neighbours.status_due(a.anchor.id, false, now) {
            self.radio.asking.marked(now);
        }
    }

    pub(super) fn status_heard(
        &mut self,
        f: StatusFrame,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        match f {
            StatusFrame::Ask { to, from } if to == self.id => {
                // An asker this node does not hear could not hear it
                // either, and its home channel is not known; a sleepy node
                // in the heard table it hears beat.
                if self.neighbours.status_due(from, true, now) || self.heard.tell_due(from) {
                    self.radio.asking.marked(now);
                }
            }
            StatusFrame::Tell { to, from, status } if to == self.id => {
                emit(Action::App(AppEvent::Status { from, status }));
                self.anchor_told(from, status, emit);
            }
            _ => {}
        }
    }

    /// An answer from `from` saying `status`: the first from the anchor
    /// after an ask, with an address whose short position agrees with the
    /// one the node holds for the anchor, gives a node that does not know
    /// it the anchor's position, and every short position it holds is
    /// rebuilt near it (spec "Beats", "Positions on the wire").
    fn anchor_told(&mut self, from: NodeId, status: Status, emit: &mut dyn FnMut(Action)) {
        let Some(a) = self
            .sleep_mut()
            .and_then(|s| s.anchor.as_mut())
            .filter(|a| a.anchor.id == from && a.asked)
        else {
            return;
        };
        a.asked = false;
        let held = a.anchor.position.short();
        let Some(at) = status.address.filter(|p| p.short() == held && !a.known) else {
            emit(Action::Trace(Trace::AnchorTold { taken: false }));
            return;
        };
        a.anchor.position = at;
        a.known = true;
        self.last_anchor = Some(at);
        self.rebuild_near(at);
        emit(Action::Trace(Trace::AnchorTold { taken: true }));
    }

    /// A burst begins: a question waiting for its channel goes back to its
    /// mark, to be begun again once the burst has run, so that the answers
    /// to other nodes' questions go meanwhile (spec "Heartbeat").
    pub(super) fn ask_after_burst(&mut self) {
        if let Some((_, false, _)) = self.radio.asking.current {
            self.radio.asking.current = None;
        }
    }

    /// When the status job is next ready, if a frame may be due.
    pub(super) fn status_ready_at(&self) -> Option<Instant> {
        let at = self.radio.asking.ready_at;
        if at == Instant::MAX {
            return None;
        }
        // A question begins only once a burst has run; an answer, or a
        // frame under way, goes (spec "Heartbeat").
        let tells = self.neighbours.tells() || self.heard.next_tell().is_some();
        if self.radio.asking.current.is_none() && !tells {
            return self.after_burst(at);
        }
        Some(at)
    }

    /// The next status frame due, as `(id, tell)`: an answer to a
    /// neighbour, then one to a sleepy node in the heard table, then, if
    /// `asks`, a question (spec "Neighbour status").
    fn next_status(&mut self, now: Instant, asks: bool) -> Option<(NodeId, bool)> {
        if let Some(next) = self.neighbours.next_status(now, false) {
            return Some(next);
        }
        if let Some(id) = self.heard.next_tell() {
            return Some((id, true));
        }
        self.neighbours.next_status(now, asks)
    }

    /// The frame to `to`, telling or asking, as it goes now; `None` if
    /// `to` is in neither table. A sleepy node answered from the heard
    /// table listens on the home channel it has there, and is sent the
    /// long preamble.
    fn status_frame(&self, to: NodeId, tell: bool, now: Instant) -> Option<Frame> {
        let (home, sleepy) = match self.neighbours.get(to) {
            Some(n) => (n.home, n.sleepy()),
            None if tell => (self.heard.get(to)?.home, true),
            None => return None,
        };
        let from = self.id;
        let f = match tell {
            true => StatusFrame::Tell {
                to,
                from,
                status: self.status(now),
            },
            false => StatusFrame::Ask { to, from },
        };
        let preamble = match sleepy {
            true => LONG_PREAMBLE_SYMBOLS,
            false => MIN_PREAMBLE_SYMBOLS,
        };
        mac::frame(&Packet::Status(f), home, preamble)
    }

    /// Start the check of the channel for the next status frame due, once
    /// the bucket holds it with the reply reserve left.
    pub(super) fn start_status(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        let (to, tell) = match self.radio.asking.current {
            Some((to, tell, _)) => (to, tell),
            None => {
                let asks = !self.burst_runs(now);
                let Some((to, tell)) = self.next_status(now, asks) else {
                    // Questions held for a burst wait for its end.
                    if asks {
                        self.radio.asking.ready_at = Instant::MAX;
                    }
                    return false;
                };
                self.radio.asking.current = Some((to, tell, 0));
                (to, tell)
            }
        };
        let Some(f) = self.status_frame(to, tell, now) else {
            self.status_done(to, tell);
            return false;
        };
        let airtime = mac::airtime(&f);
        if !self.affordable(airtime, now) {
            // Never none: any frame fits the bucket with the reserve
            // after it (`tables/budget.rs`).
            let until = self.radio.budget().allowed_at(airtime, REPLY_RESERVE, now);
            debug_assert!(until.is_some(), "a frame the bucket never allows");
            self.radio.asking.ready_at = until.unwrap_or(Instant::MAX);
            return false;
        }
        self.radio.check(Job::Status, f.channel, emit);
        true
    }

    /// The channel check completed. A busy channel gives the frame up after
    /// as many checks as a heartbeat gets (spec "Heartbeat").
    pub(super) fn status_check(&mut self, busy: bool, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some((to, tell, checks)) = self.radio.asking.current else {
            return;
        };
        if busy {
            let checks = checks + 1;
            self.radio.asking.current = Some((to, tell, checks));
            match mac::check_again(checks, None, &mut self.rng, now) {
                Some(at) => self.radio.asking.ready_at = at,
                None => {
                    self.status_done(to, tell);
                    emit(Action::Trace(Trace::StatusGivenUp { to, answer: tell }));
                }
            }
            return;
        }
        let Some(f) = self.status_frame(to, tell, now) else {
            self.status_done(to, tell);
            return;
        };
        let airtime = mac::airtime(&f);
        if !self.affordable(airtime, now) {
            // An owed reply spent the bucket since the check began.
            return;
        }
        self.status_done(to, tell);
        self.radio.send(Job::Status, f, now, emit);
        // The first answer from the anchor after it may tell its position.
        if let Some(a) = self
            .sleep_mut()
            .and_then(|s| s.anchor.as_mut())
            .filter(|a| !tell && a.anchor.id == to && !a.known)
        {
            a.asked = true;
            emit(Action::Trace(Trace::AnchorAsked));
        }
    }

    fn status_done(&mut self, to: NodeId, tell: bool) {
        self.neighbours.status_gone(to, tell);
        if tell {
            self.heard.told(to);
        }
        self.radio.asking.current = None;
    }
}
