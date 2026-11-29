//! A neighbour's status asked and told (spec "Neighbour status"). Pending
//! questions and answers are marks in the neighbour table; the status job
//! sends one frame at a time and never resends: the application asks again.

use super::{Job, Node};
use crate::event::{Action, AppEvent, Frame, Trace};
use crate::ids::NodeId;
use crate::node::mac;
use crate::radio::MIN_PREAMBLE_SYMBOLS;
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::status::Status;
use crate::tables::budget::REPLY_RESERVE;
use crate::time::{Duration, Instant};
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

impl<const H: usize, const Q: usize> Node<H, Q> {
    /// What this node's screen shows of it now, and its status tells.
    pub fn status(&self, now: Instant) -> Status {
        let (gps_cn0, gps_age) = self.gps_reading(now);
        Status {
            placed: self.placed(),
            sleepy: self.sleepy(),
            anchored: self.anchor().is_some(),
            carried: self.carried(),
            battery: self.battery.status(),
            neighbours: self.neighbour_counts(now),
            gps_cn0,
            gps_age,
            version: self.config.version,
            gathering: self.spread.gathering_status(),
        }
    }

    /// The application asks neighbour `id` for its status.
    pub(super) fn ask(&mut self, id: NodeId, now: Instant) {
        if self.neighbours.status_due(id, false, now) {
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
                // either, and its home channel is not known.
                if self.neighbours.status_due(from, true, now) {
                    self.radio.asking.marked(now);
                }
            }
            StatusFrame::Tell { to, from, status } if to == self.id => {
                emit(Action::App(AppEvent::Status { from, status }));
            }
            _ => {}
        }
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
        if self.radio.asking.current.is_none() && !self.neighbours.tells() {
            return self.after_burst(at);
        }
        Some(at)
    }

    /// The frame to `to`, telling or asking, as it goes now; `None` if
    /// `to` is no longer in the table.
    fn status_frame(&self, to: NodeId, tell: bool, now: Instant) -> Option<Frame> {
        let n = self.neighbours.get(to)?;
        let from = self.id;
        let f = match tell {
            true => StatusFrame::Tell {
                to,
                from,
                status: self.status(now),
            },
            false => StatusFrame::Ask { to, from },
        };
        let preamble = match n.sleepy {
            true => LONG_PREAMBLE_SYMBOLS,
            false => MIN_PREAMBLE_SYMBOLS,
        };
        Some(mac::frame(&Packet::Status(f), n.home, preamble))
    }

    /// Start the check of the channel for the next status frame due, once
    /// the bucket holds it with the reply reserve left.
    pub(super) fn start_status(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        if now < self.radio.asking.ready_at {
            return false;
        }
        let (to, tell) = match self.radio.asking.current {
            Some((to, tell, _)) => (to, tell),
            None => {
                let asks = !self.burst_runs(now);
                let Some((to, tell)) = self.neighbours.next_status(now, asks) else {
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
            self.radio.asking.ready_at = self
                .radio
                .budget()
                .allowed_at(airtime, REPLY_RESERVE, now)
                .unwrap_or(Instant::MAX);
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
            if checks >= self.config.lbt_attempts {
                self.status_done(to, tell);
                emit(Action::Trace(Trace::StatusGivenUp { to, answer: tell }));
            } else {
                self.radio.asking.ready_at = now
                    + self
                        .rng
                        .duration(Duration::ZERO, self.config.lbt_backoff_max);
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
    }

    fn status_done(&mut self, to: NodeId, tell: bool) {
        self.neighbours.status_gone(to, tell);
        self.radio.asking.current = None;
    }
}
