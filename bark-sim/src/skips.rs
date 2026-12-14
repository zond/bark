//! A relay's slot heartbeats that listen-before-talk gave up (spec
//! "Heartbeat"), counted after the settle time: on its home channel and on
//! the rest of its rotation, the longest run given up in a row on one
//! channel, why each was given up, how many went late and how late, and
//! the watches for an anchor that missed soon after their anchor gave up
//! its slot on the node's channel.

use crate::sim::Sim;
use bark_proto::{Duration, Instant, SkipCause, Trace};
use serde::Serialize;
use std::fmt::Write;

/// How soon after a slot given up a watch's miss is taken as its result,
/// a choice. A watch closes after the slot by the lateness and the clocks'
/// drift, under a second, and by half its widening: 0.5, 1, 2 and 4 s
/// after one to four misses in a row (spec "Relay choice", a watch that
/// widens). 5 s takes the misses of those watches; one widened further
/// follows five misses or more, the anchor's silence rather than one slot
/// given up.
const MISS_AFTER: Duration = Duration::from_secs(5);

const CHANNELS: usize = bark_proto::radio::CHANNELS as usize;

/// Where a slot given up for `c` is counted; a cause the core adds is a
/// case here to place.
const fn cause(c: SkipCause) -> usize {
    match c {
        SkipCause::Busy => 0,
        SkipCause::Reception => 1,
        SkipCause::Bucket => 2,
        SkipCause::Heartbeat => 3,
        SkipCause::Sending => 4,
    }
}

/// The kinds of [`SkipCause`].
const CAUSES: usize = cause(SkipCause::Sending) + 1;

/// The counts, and each relay's run under way and last slot given up.
#[derive(Clone, Debug, Default)]
pub(crate) struct Skips {
    /// Slot heartbeats sent and given up: on the home channel, on others.
    sent: [u64; 2],
    given_up: [u64; 2],
    /// Per relay and channel, the slots given up in a row now, and when
    /// the last was.
    run: Vec<[u32; CHANNELS]>,
    last: Vec<[Option<Instant>; CHANNELS]>,
    /// The longest run on a home channel, and on another.
    longest: [u32; 2],
    /// Nodes that gave up any slot, and nodes that had any, sent or not:
    /// placed relays and nodes that turned relay.
    relays: Vec<bool>,
    slotted: Vec<bool>,
    /// Watches for an anchor that missed: all, and those within
    /// `MISS_AFTER` of their anchor giving up its slot on the node's
    /// channel.
    misses: [u64; 2],
    /// Given up, by [`SkipCause`] as numbered.
    causes: [u64; CAUSES],
}

/// What the summary prints of them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SkipSummary {
    /// Slot heartbeats sent and given up, on the home channel and on the
    /// rest of the rotation.
    pub sent: [u64; 2],
    pub given_up: [u64; 2],
    /// The share given up, %, home and the rest.
    pub given_up_pct: [f64; 2],
    /// The longest run given up in a row on one channel, home and the rest.
    pub longest: [u32; 2],
    /// Nodes that gave up any slot, of the nodes that had any after the
    /// settle time.
    pub relays: [usize; 2],
    /// Watches for an anchor that missed, and of them those soon after
    /// the anchor gave up its slot on the node's channel.
    pub misses: [u64; 2],
    /// Slot heartbeats given up by cause: a busy channel, a check held for
    /// a reception that cleared too late, the bucket, another heartbeat,
    /// the relay's own other sends ([`SkipCause`]).
    pub causes: [u64; CAUSES],
    /// Slot heartbeats sent late, and of them past the lateness.
    pub late: [u64; 2],
    /// The latest a slot heartbeat started after its slot, ms.
    pub latest_ms: f64,
}

impl Skips {
    pub(crate) fn new(n: usize) -> Skips {
        Skips {
            run: vec![[0; CHANNELS]; n],
            last: vec![[None; CHANNELS]; n],
            relays: vec![false; n],
            slotted: vec![false; n],
            ..Skips::default()
        }
    }
}

impl Sim {
    /// A trace of `node`'s core, as far as its slot heartbeats and its
    /// anchor's watch go.
    pub(crate) fn skips_trace(&mut self, node: u32, t: &Trace) {
        let n = node as usize;
        if self.relays[n].sleepy() {
            if let Trace::AnchorWatch { heard: false, .. } = *t {
                if self.now < self.settle {
                    return;
                }
                self.skips.misses[0] += 1;
                let on = self.relays[n].home().index() as usize;
                let soon = self
                    .attached_relay(node)
                    .and_then(|r| self.skips.last[r as usize][on])
                    .is_some_and(|at| self.now.since(at) <= MISS_AFTER);
                if soon {
                    self.skips.misses[1] += 1;
                }
            }
            return;
        }
        let (channel, sent) = match *t {
            Trace::SlotHeartbeat { channel, .. } => (channel, true),
            Trace::HeartbeatSkipped {
                channel,
                slot: true,
                ..
            } => (channel, false),
            _ => return,
        };
        if let (Trace::HeartbeatSkipped { cause, .. }, true) = (t, self.now >= self.settle) {
            self.skips.causes[self::cause(*cause)] += 1;
        }
        let c = channel.index() as usize;
        let s = &mut self.skips;
        if sent {
            s.run[n][c] = 0;
        } else {
            s.run[n][c] += 1;
            s.last[n][c] = Some(self.now);
        }
        if self.now < self.settle {
            return;
        }
        let home = usize::from(channel != self.relays[n].home());
        let s = &mut self.skips;
        s.slotted[n] = true;
        if sent {
            s.sent[home] += 1;
        } else {
            s.given_up[home] += 1;
            s.relays[n] = true;
            s.longest[home] = s.longest[home].max(s.run[n][c]);
        }
    }

    pub(crate) fn skip_summary(&self) -> SkipSummary {
        let s = &self.skips;
        let t = &self.metrics.slot_timing;
        let pct = |k: usize| {
            let all = s.sent[k] + s.given_up[k];
            100.0 * s.given_up[k] as f64 / (all as f64).max(1.0)
        };
        SkipSummary {
            sent: s.sent,
            given_up: s.given_up,
            given_up_pct: [pct(0), pct(1)],
            longest: s.longest,
            relays: [
                s.relays.iter().filter(|&&r| r).count(),
                s.slotted.iter().filter(|&&r| r).count(),
            ],
            misses: s.misses,
            causes: s.causes,
            late: [t.timed(), t.past_lateness],
            latest_ms: t.latest_timed_us as f64 / 1000.0,
        }
    }
}

impl SkipSummary {
    /// The summary's line.
    pub fn write(&self, s: &mut String) {
        let _ = writeln!(
            s,
            "slot heartbeats given up: home {} of {} ({:.3} %), other channels {} of {} ({:.3} %), given up for a busy channel {}, a reception {}, the bucket {}, another heartbeat {}, the relay's own sends {}; longest run on one channel, home {}, other {}; nodes that gave any up {} of {} that had slots; sent late {}, past the lateness {}, the latest {:.1} ms after its slot; anchor watches missed {}, of them within {} s of the anchor giving up its slot there {}",
            self.given_up[0],
            self.sent[0] + self.given_up[0],
            self.given_up_pct[0],
            self.given_up[1],
            self.sent[1] + self.given_up[1],
            self.given_up_pct[1],
            self.causes[cause(SkipCause::Busy)],
            self.causes[cause(SkipCause::Reception)],
            self.causes[cause(SkipCause::Bucket)],
            self.causes[cause(SkipCause::Heartbeat)],
            self.causes[cause(SkipCause::Sending)],
            self.longest[0],
            self.longest[1],
            self.relays[0],
            self.relays[1],
            self.late[0],
            self.late[1],
            self.latest_ms,
            self.misses[0],
            MISS_AFTER.as_millis() / 1000,
            self.misses[1],
        );
    }
}
