//! A sleepy node's checks of its anchor and its listens for it (spec
//! "Relay choice"), counted after the settle time: why each began and how
//! it ended, how late a check's own burst began, whether a check missed
//! an anchor in reach, and how long a node out of reach took to turn
//! anchorless and, back in reach, to anchor again.

use crate::sim::{key, Sim};
use bark_proto::event::{AnchorlessWhy, CheckWhy, Checked, ListenWhy, Listened};
use bark_proto::{Instant, Trace};
use serde::Serialize;
use std::fmt::Write;

/// The counts, and what each node is in the midst of.
#[derive(Clone, Debug, Default)]
pub(crate) struct Checks {
    /// Checks by why they began: a second miss, a reboot, a turn to
    /// sleepy, the anchor turned carried or sleepy.
    checks: [u64; 4],
    /// Checks by what they decided: heard, took another, listens, kept.
    checked: [u64; 4],
    /// Of the checks that did not hear the anchor: with it in reach on a
    /// fixed link, and not.
    unheard: [u64; 2],
    /// Checks that heard the anchor carried or sleepy, and did not keep it.
    left: u64,
    /// Listens by why they began: silent 600 s, the anchor left, no place.
    listens: [u64; 3],
    /// Listens by how they ended: heard, took, anchorless, unheard, left.
    listened: [u64; 5],
    /// Turns to anchorless mode: by a listen, by the anchor's leaving, by
    /// turning sleepy.
    anchorless: [u64; 3],
    /// From the start of a check that begins its own burst to that burst's
    /// first heartbeat, µs.
    burst_after: Vec<u64>,
    /// Checks served by a burst owed, going or running already.
    served: u64,
    /// Heartbeats of bursts that sleepy nodes sent.
    sleepy_burst_heartbeats: u64,
    /// From going out of reach to anchorless mode, and from back in reach
    /// without an anchor to anchored, µs.
    to_anchorless: Vec<u64>,
    to_anchored: Vec<u64>,
    /// Per node, the check whose own burst has not sent yet, when it went out
    /// of reach, and when it came back without an anchor.
    check_began: Vec<Option<Instant>>,
    dark_since: Vec<Option<Instant>>,
    back_alone: Vec<Option<Instant>>,
}

/// What the summary prints of them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CheckSummary {
    pub checks: [u64; 4],
    pub checked: [u64; 4],
    pub unheard: [u64; 2],
    pub left: u64,
    pub listens: [u64; 3],
    pub listened: [u64; 5],
    pub anchorless: [u64; 3],
    /// A check's own burst after its start: p50, p90, max, ms, and how
    /// many over a second, as a bucket that waits makes them.
    pub burst_after_ms: (Option<f64>, Option<f64>, Option<f64>, u64),
    /// Checks served by a burst owed, going or running already.
    pub served: u64,
    /// Bursts per sleepy node and hour after the settle time.
    pub bursts_per_node_hour: f64,
    /// Out of reach to anchorless, back in reach to anchored: how many,
    /// p50, p90, s.
    pub to_anchorless_s: (usize, Option<f64>, Option<f64>),
    pub to_anchored_s: (usize, Option<f64>, Option<f64>),
}

fn why(w: CheckWhy) -> usize {
    match w {
        CheckWhy::Missed => 0,
        CheckWhy::Reboot => 1,
        CheckWhy::TurnedSleepy => 2,
        CheckWhy::AnchorLeft => 3,
    }
}

fn checked(c: Checked) -> usize {
    match c {
        Checked::Heard => 0,
        Checked::Took => 1,
        Checked::Listens => 2,
        Checked::Kept => 3,
    }
}

fn listen(w: ListenWhy) -> usize {
    match w {
        ListenWhy::Silent => 0,
        ListenWhy::AnchorLeft => 1,
        ListenWhy::NoPlace => 2,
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
            check_began: vec![None; n],
            dark_since: vec![None; n],
            back_alone: vec![None; n],
            ..Checks::default()
        }
    }
}

fn spread(v: &[u64], unit: f64) -> (usize, Option<f64>, Option<f64>) {
    let mut v = v.to_vec();
    v.sort_unstable();
    let p = |p| crate::metrics::percentile(&v, p).map(|x| x as f64 / unit);
    (v.len(), p(50.0), p(90.0))
}

impl Sim {
    /// A trace of `node`'s core, as far as its anchor's checks go.
    pub(crate) fn checks_trace(&mut self, node: u32, t: &Trace) {
        let n = node as usize;
        let counted = self.now >= self.settle;
        let now = self.now;
        match *t {
            Trace::AnchorCheck { why: w, served } => {
                self.checks.check_began[n] = (!served).then_some(now);
                if counted {
                    self.checks.checks[why(w)] += 1;
                    self.checks.served += u64::from(served);
                }
            }
            Trace::Burst if self.relays[n].sleepy() => {
                if let Some(at) = self.checks.check_began[n].take() {
                    if counted {
                        self.checks.burst_after.push(now.since(at).as_micros());
                    }
                }
                if counted {
                    self.checks.sleepy_burst_heartbeats += 1;
                }
            }
            Trace::AnchorChecked { anchor, outcome } => {
                // A check that ends before its own burst went measures none.
                self.checks.check_began[n] = None;
                if !counted {
                    return;
                }
                self.checks.checked[checked(outcome)] += 1;
                let left = self.relays[n]
                    .neighbour_table()
                    .get(anchor)
                    .is_some_and(|e| !e.holds_mail());
                if left {
                    self.checks.left += 1;
                } else if outcome != Checked::Heard {
                    let a = self
                        .relay_index
                        .get(&key(anchor))
                        .copied()
                        .or_else(|| self.switcher_by_id(anchor));
                    let sens = self.sens_dbm;
                    let in_reach = a.is_some_and(|a| {
                        self.nodes[a as usize].alive
                            && self.reach(a, node)
                            && self
                                .links
                                .get(a, node)
                                .is_some_and(|l| l.base_dbm as f64 >= sens)
                    });
                    self.checks.unheard[usize::from(!in_reach)] += 1;
                }
            }
            Trace::AnchorListen { why: w } if counted => self.checks.listens[listen(w)] += 1,
            Trace::AnchorListened { outcome } if counted => {
                self.checks.listened[listened(outcome)] += 1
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
        let mut after = c.burst_after.clone();
        after.sort_unstable();
        let ms = |p| crate::metrics::percentile(&after, p).map(|x| x as f64 / 1e3);
        let over = after.iter().filter(|&&x| x > 1_000_000).count() as u64;
        let sleepy = (self.node_count() as u32 - self.relays()) as f64;
        let hours = self.end().since(self.settle).as_micros() as f64 / 3.6e9;
        let per = c.sleepy_burst_heartbeats as f64 / 13.0 / (sleepy * hours).max(1e-9);
        (sleepy > 0.0).then(|| CheckSummary {
            checks: c.checks,
            checked: c.checked,
            unheard: c.unheard,
            left: c.left,
            listens: c.listens,
            listened: c.listened,
            anchorless: c.anchorless,
            burst_after_ms: (
                ms(50.0),
                ms(90.0),
                after.last().map(|&x| x as f64 / 1e3),
                over,
            ),
            served: c.served,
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
        let [h, t, l, k] = self.checked;
        let [in_reach, out] = self.unheard;
        let share = in_reach as f64 / (h + in_reach).max(1) as f64 * 100.0;
        let (p50, p90, max, over) = self.burst_after_ms;
        let _ = writeln!(
            s,
            "checks of the anchor: {} (second miss, reboot, turned sleepy, anchor left: {}); decided heard {h}, took another {t}, listens {l}, kept {k}; not heard with the anchor in reach {in_reach} ({share:.1} % of those in reach), out of reach {out}, heard carried or sleepy {}; own burst after the start p50 {} ms, p90 {} ms, max {} ms, over 1 s {over}; served by a burst under way {}; sleepy nodes' bursts {:.3} a node-hour",
            self.checks.iter().sum::<u64>(),
            self.checks.map(|x| x.to_string()).join(" "),
            self.left,
            f(p50),
            f(p90),
            f(max),
            self.served,
            self.bursts_per_node_hour
        );
        let (na, a50, a90) = self.to_anchorless_s;
        let (nb, b50, b90) = self.to_anchored_s;
        let _ = writeln!(
            s,
            "listens for the anchor: {} (silent 600 s, anchor left, no place: {}); ended heard, took, anchorless, unheard, left: {}; anchorless by a listen {}, by the anchor leaving {}, by turning sleepy {}; out of reach to anchorless {na}, p50 {} s, p90 {} s; back in reach to anchored {nb}, p50 {} s, p90 {} s",
            self.listens.iter().sum::<u64>(),
            self.listens.map(|x| x.to_string()).join(" "),
            self.listened.map(|x| x.to_string()).join(" "),
            self.anchorless[0],
            self.anchorless[1],
            self.anchorless[2],
            f(a50),
            f(a90),
            f(b50),
            f(b90)
        );
    }
}
