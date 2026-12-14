//! A sleepy node's listens for its anchor (spec "Relay choice"), counted
//! after the settle time: why each began and how it ended, the bursts
//! sleepy nodes sent, and how long a node out of reach took to turn
//! anchorless and, back in reach, to anchor again.

use crate::sim::Sim;
use bark_proto::event::{AnchorlessWhy, ListenWhy, Listened};
use bark_proto::{Instant, Trace};
use serde::Serialize;
use std::fmt::Write;

/// The counts, and what each node is in the midst of.
#[derive(Clone, Debug, Default)]
pub(crate) struct Checks {
    /// Listens by why they began: the watch at its widest or no timing,
    /// the anchor left, a reboot.
    listens: [u64; 3],
    /// Listens by how they ended: heard, took, anchorless, unheard, left.
    listened: [u64; 5],
    /// Of them, the listens after a reboot, and how long each lasted, µs.
    reboot_listened: [u64; 5],
    reboot_listen_us: Vec<u64>,
    /// Per node, why and since when it listens.
    listening: Vec<Option<(ListenWhy, Instant)>>,
    /// Rotations counted as misses of an anchor with no watch: with no
    /// timing for it, and kept unheard with no place.
    untimed: [u64; 2],
    /// Turns to anchorless mode: by a listen, by the anchor's leaving, by
    /// turning sleepy.
    anchorless: [u64; 3],
    /// Heartbeats of bursts that sleepy nodes sent.
    sleepy_burst_heartbeats: u64,
    /// From going out of reach to anchorless mode, and from back in reach
    /// without an anchor to anchored, µs.
    to_anchorless: Vec<u64>,
    to_anchored: Vec<u64>,
    /// Per node, when it went out of reach, and when it came back without
    /// an anchor.
    dark_since: Vec<Option<Instant>>,
    back_alone: Vec<Option<Instant>>,
}

/// What the summary prints of them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CheckSummary {
    pub listens: [u64; 3],
    pub listened: [u64; 5],
    /// Of them, the listens after a reboot; and how long those lasted:
    /// how many, p50, p90, s, and the longest, s.
    pub reboot_listened: [u64; 5],
    pub reboot_listen_s: (usize, Option<f64>, Option<f64>),
    pub reboot_listen_max_s: f64,
    /// Rotations counted as misses of an anchor with no watch: with no
    /// timing for it, and kept unheard with no place.
    pub untimed: [u64; 2],
    pub anchorless: [u64; 3],
    /// Bursts per sleepy node and hour after the settle time.
    pub bursts_per_node_hour: f64,
    /// Out of reach to anchorless, back in reach to anchored: how many,
    /// p50, p90, s.
    pub to_anchorless_s: (usize, Option<f64>, Option<f64>),
    pub to_anchored_s: (usize, Option<f64>, Option<f64>),
}

fn listen(w: ListenWhy) -> usize {
    match w {
        ListenWhy::Silent => 0,
        ListenWhy::AnchorLeft => 1,
        ListenWhy::Reboot => 2,
    }
}

fn listened(l: Listened) -> usize {
    match l {
        Listened::Heard => 0,
        Listened::Took => 1,
        Listened::Anchorless => 2,
        Listened::Unheard => 3,
        Listened::Left => 4,
    }
}

fn anchorless(w: AnchorlessWhy) -> usize {
    match w {
        AnchorlessWhy::Listen => 0,
        AnchorlessWhy::AnchorLeft => 1,
        AnchorlessWhy::TurnedSleepy => 2,
    }
}

impl Checks {
    pub(crate) fn new(n: usize) -> Checks {
        Checks {
            dark_since: vec![None; n],
            back_alone: vec![None; n],
            listening: vec![None; n],
            ..Checks::default()
        }
    }

    /// Since when `n` has been out of reach, if it is.
    #[cfg(test)]
    pub(crate) fn dark_since(&self, n: u32) -> Option<Instant> {
        self.dark_since[n as usize]
    }
}

fn spread(v: &[u64], unit: f64) -> (usize, Option<f64>, Option<f64>) {
    let mut v = v.to_vec();
    v.sort_unstable();
    let p = |p| crate::metrics::percentile(&v, p).map(|x| x as f64 / unit);
    (v.len(), p(50.0), p(90.0))
}

impl Sim {
    /// A trace of `node`'s core, as far as its anchor's listens go.
    pub(crate) fn checks_trace(&mut self, node: u32, t: &Trace) {
        let n = node as usize;
        let counted = self.now >= self.settle;
        let now = self.now;
        match *t {
            Trace::Burst if self.relays[n].sleepy() && counted => {
                self.checks.sleepy_burst_heartbeats += 1;
            }
            Trace::AnchorListen { why: w } => {
                self.checks.listening[n] = Some((w, now));
                if counted {
                    self.checks.listens[listen(w)] += 1
                }
            }
            Trace::AnchorListened { outcome } => {
                let began = self.checks.listening[n].take();
                if counted {
                    self.checks.listened[listened(outcome)] += 1;
                    if let Some((ListenWhy::Reboot, t)) = began {
                        self.checks.reboot_listened[listened(outcome)] += 1;
                        self.checks.reboot_listen_us.push(now.since(t).as_micros());
                    }
                }
            }
            Trace::AnchorRotationMissed { unheard } if counted => {
                self.checks.untimed[usize::from(unheard)] += 1
            }
            Trace::Anchorless { why: w } => {
                if let Some(t) = self.checks.dark_since[n] {
                    if counted {
                        self.checks.to_anchorless.push(now.since(t).as_micros());
                    }
                }
                if counted {
                    self.checks.anchorless[anchorless(w)] += 1;
                }
            }
            _ => {}
        }
    }

    /// `node` went out of reach, or came back.
    pub(crate) fn checks_presence(&mut self, node: u32, present: bool) {
        let n = node as usize;
        if present {
            self.checks.dark_since[n] = None;
            let alone = self.relays[n].sleepy() && self.relays[n].anchor().is_none();
            self.checks.back_alone[n] = alone.then_some(self.now);
        } else {
            self.checks.dark_since[n] = Some(self.now);
            self.checks.back_alone[n] = None;
        }
    }

    /// After an event at `node`: back in reach without an anchor, it may
    /// have taken one.
    pub(crate) fn checks_after(&mut self, node: u32) {
        let n = node as usize;
        if self.relays[n].anchor().is_some() {
            if let Some(t) = self.checks.back_alone[n].take() {
                if self.now >= self.settle {
                    self.checks.to_anchored.push(self.now.since(t).as_micros());
                }
            }
        }
    }

    pub(crate) fn check_summary(&self) -> Option<CheckSummary> {
        let c = &self.checks;
        let sleepy = (self.node_count() as u32 - self.relays()) as f64;
        let hours = self.end().since(self.settle).as_micros() as f64 / 3.6e9;
        let per = c.sleepy_burst_heartbeats as f64 / 13.0 / (sleepy * hours).max(1e-9);
        (sleepy > 0.0).then(|| CheckSummary {
            listens: c.listens,
            listened: c.listened,
            reboot_listened: c.reboot_listened,
            reboot_listen_s: spread(&c.reboot_listen_us, 1e6),
            reboot_listen_max_s: c
                .reboot_listen_us
                .iter()
                .max()
                .map_or(0.0, |&m| m as f64 / 1e6),
            untimed: c.untimed,
            anchorless: c.anchorless,
            bursts_per_node_hour: per,
            to_anchorless_s: spread(&c.to_anchorless, 1e6),
            to_anchored_s: spread(&c.to_anchored, 1e6),
        })
    }
}

impl CheckSummary {
    /// The summary's lines.
    pub fn write(&self, s: &mut String) {
        let f = |x: Option<f64>| x.map_or_else(|| "-".into(), |x| format!("{x:.0}"));
        let (na, a50, a90) = self.to_anchorless_s;
        let (nb, b50, b90) = self.to_anchored_s;
        let _ = writeln!(
            s,
            "listens for the anchor: {} (the watch at its widest or no timing, anchor left, reboot: {}); ended heard, took, anchorless, unheard, left: {}, of them after a reboot {}, lasting p50 {} s, p90 {} s, at most {:.0} s; rotations missed with no watch, no timing / kept unheard: {}; anchorless by a listen {}, by the anchor leaving {}, by turning sleepy {}; sleepy nodes' bursts {:.3} a node-hour; out of reach to anchorless {na}, p50 {} s, p90 {} s; back in reach to anchored {nb}, p50 {} s, p90 {} s",
            self.listens.iter().sum::<u64>(),
            self.listens.map(|x| x.to_string()).join(" "),
            self.listened.map(|x| x.to_string()).join(" "),
            self.reboot_listened.map(|x| x.to_string()).join(" "),
            f(self.reboot_listen_s.1),
            f(self.reboot_listen_s.2),
            self.reboot_listen_max_s,
            self.untimed.map(|x| x.to_string()).join(" / "),
            self.anchorless[0],
            self.anchorless[1],
            self.anchorless[2],
            self.bursts_per_node_hour,
            f(a50),
            f(a90),
            f(b50),
            f(b90)
        );
    }
}
