//! A node's GPS: a sleepy node's searches (`Action::Locate`,
//! `bark_proto::gps`), and a relay's receiver, which runs while its core
//! says it tracks (`Node::gps_tracks`) and in its searches.
//!
//! A node under the sky gets a hot start if its last fix is within the
//! orbit data's validity, else a cold start; one that hears no sky runs to
//! the end the core gave. Under the sky are nodes outdoors or on a roof,
//! walkers while they walk, and the share of the rest that `[gps] no_sky`
//! leaves, drawn once per node.

use crate::links::Site;
use crate::rng::{Purpose, Stream};
use crate::sim::{Ev, Sim};
use bark_proto::gps::{COLD_START, HOT_START, ORBIT_VALID};
use bark_proto::{Duration, Instant};

/// One node's receiver.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Receiver {
    /// Since when it searches, and until when.
    on: Option<(Instant, Instant)>,
    /// Counts its searches, so that a stale event finds a newer one.
    run: u32,
    /// When it last had a fix.
    fixed_at: Option<Instant>,
    /// The search under way hears the sky: its fix is on the way.
    pending: bool,
    /// Whether it hears the sky indoors: drawn at its first search.
    sky_indoors: Option<bool>,
    /// The search under way is a relay's.
    relay: bool,
    /// While the node is a relay: since when, whether on battery, and
    /// whether the receiver runs.
    acct: Option<(Instant, bool, bool)>,
}

impl Sim {
    /// `node`'s core asks for a search until `until`, or ends the one
    /// under way with an `until` that has passed. A search under way that
    /// has heard no sky yet tries again from where the node is now.
    pub(crate) fn locate(&mut self, node: u32, until: Instant) {
        let now = self.now;
        if until <= now {
            let r = self.nodes[node as usize].gps.receiver;
            if r.on.is_some() && now >= self.settle && !r.relay {
                self.metrics.nodes[node as usize].gps.ended += 1;
            }
            self.gps_off(node);
            return;
        }
        let sky = self.hears_sky(node);
        let settled = now >= self.settle;
        let relay = !self.relay(node).sleepy();
        let r = &mut self.nodes[node as usize].gps.receiver;
        match r.on {
            Some((since, _)) => r.on = Some((since, until)),
            None => {
                r.on = Some((now, until));
                r.run += 1;
                r.pending = false;
                r.relay = relay;
                let g = &mut self.metrics.nodes[node as usize].gps;
                match (settled, r.relay) {
                    (false, _) => {}
                    (true, false) => g.searches += 1,
                    (true, true) => g.relay_searches[0] += 1,
                }
            }
        }
        let r = &mut self.nodes[node as usize].gps.receiver;
        let run = r.run;
        if sky && !r.pending {
            r.pending = true;
            let hot = r.fixed_at.is_some_and(|t| now.since(t) < ORBIT_VALID);
            let first = if hot { HOT_START } else { COLD_START };
            self.push(now + first, Ev::GpsFix(node, run));
        }
        self.push(until, Ev::GpsEnd(node, run));
        self.gps_account(node);
    }

    /// A walker went outdoors or in: a search under way that has heard no
    /// sky starts on its fix once under the sky, and one whose fix was on
    /// the way loses the sky indoors.
    pub(crate) fn gps_moved(&mut self, node: u32) {
        let r = self.nodes[node as usize].gps.receiver;
        let Some(_) = r.on else { return };
        let sky = self.hears_sky(node);
        let r = &mut self.nodes[node as usize].gps.receiver;
        match (sky, r.pending) {
            (true, false) => {
                r.pending = true;
                let hot = r.fixed_at.is_some_and(|t| self.now.since(t) < ORBIT_VALID);
                let first = if hot { HOT_START } else { COLD_START };
                let run = r.run;
                self.push(self.now + first, Ev::GpsFix(node, run));
            }
            (false, true) => r.pending = false,
            _ => {}
        }
    }

    /// The fix of search `run` comes, if it still runs, has not ended and
    /// still hears the sky.
    pub(crate) fn gps_fix(&mut self, node: u32, run: u32) {
        let r = self.nodes[node as usize].gps.receiver;
        let Some((_, until)) = r.on.filter(|_| r.run == run && r.pending) else {
            return;
        };
        if self.now >= until {
            return;
        }
        if self.fix_now(node) {
            self.nodes[node as usize].gps.receiver.fixed_at = Some(self.now);
            let relay = self.nodes[node as usize].gps.receiver.relay;
            self.gps_off(node);
            if self.now >= self.settle {
                let g = &mut self.metrics.nodes[node as usize].gps;
                match relay {
                    false => g.fixes += 1,
                    true => g.relay_searches[1] += 1,
                }
            }
        } else {
            // Refused by the checks: the receiver's next, a second later.
            self.push(self.now + Duration::from_secs(1), Ev::GpsFix(node, run));
        }
    }

    /// Search `run` reaches its end, unless it was moved.
    pub(crate) fn gps_end(&mut self, node: u32, run: u32) {
        let r = self.nodes[node as usize].gps.receiver;
        if r.run == run && r.on.is_some_and(|(_, until)| self.now >= until) {
            self.gps_off(node);
        }
    }

    /// The search ends now: its time after the settle time is counted.
    pub(crate) fn gps_off(&mut self, node: u32) {
        let r = &mut self.nodes[node as usize].gps.receiver;
        let Some((since, _)) = r.on.take() else {
            return;
        };
        let us = self.now.since(since.max(self.settle)).as_micros();
        if self.now > self.settle && !r.relay {
            self.metrics.nodes[node as usize].gps.on_us += us;
        }
        self.gps_account(node);
    }

    /// Count the time `node` was a relay, and its receiver ran, up to
    /// now, if it was, and note what it is now: a relay or not, on
    /// battery or not, its receiver on or not.
    pub(crate) fn gps_account(&mut self, node: u32) {
        let i = node as usize;
        let core = self.relay(node);
        let state = (self.nodes[i].alive && !core.sleepy()).then(|| {
            let on = core.gps_tracks() || self.nodes[i].gps.receiver.on.is_some();
            (!self.nodes[i].power.external, on)
        });
        let r = &mut self.nodes[i].gps.receiver;
        if r.acct.map(|(_, b, on)| (b, on)) == state {
            return;
        }
        let rests = r.acct.is_some_and(|a| a.2) && state.is_some_and(|s| !s.1);
        if rests && self.hears_sky(node) {
            // It had its fixes until now: its next start is hot.
            self.nodes[i].gps.receiver.fixed_at = Some(self.now);
        }
        self.gps_flush(node);
        let now = self.now;
        self.nodes[i].gps.receiver.acct = state.map(|(battery, on)| (now, battery, on));
    }

    /// The time `node`'s receiver ran after the settle time, a search
    /// still under way counted to now.
    pub(crate) fn gps_on_us(&self, node: u32) -> u64 {
        let done = self.metrics.nodes[node as usize].gps.on_us;
        let r = &self.nodes[node as usize].gps.receiver;
        let open = r.on.filter(|_| !r.relay).map_or(0, |(since, _)| {
            self.now.since(since.max(self.settle)).as_micros()
        });
        done + open
    }

    /// The time `node`'s receiver ran while it was a relay, after the
    /// settle time, to now.
    pub(crate) fn relay_gps_on_us(&self, node: u32) -> u64 {
        let g = &self.metrics.nodes[node as usize].gps;
        let open = self.nodes[node as usize]
            .gps
            .receiver
            .acct
            .filter(|a| a.2 && self.now > self.settle)
            .map_or(0, |(since, _, _)| {
                self.now.since(since.max(self.settle)).as_micros()
            });
        g.relay_on_us[0] + g.relay_on_us[1] + open
    }

    /// Count `node`'s time as a relay up to now (`gps_account`), as at
    /// a change of its state and at the end of the run.
    pub(crate) fn gps_flush(&mut self, node: u32) {
        if let Some((since, battery, on)) = self.nodes[node as usize].gps.receiver.acct.as_mut() {
            if self.now > self.settle {
                let us = self.now.since((*since).max(self.settle)).as_micros();
                let g = &mut self.metrics.nodes[node as usize].gps;
                g.relay_us[usize::from(*battery)] += us;
                if *on {
                    g.relay_on_us[usize::from(*battery)] += us;
                }
            }
            *since = self.now;
        }
    }

    /// Whether `node`'s receiver hears the sky where it is now.
    fn hears_sky(&mut self, node: u32) -> bool {
        let site = match self.walks.as_ref().and_then(|w| w.walker(node)) {
            Some(k) => k.site(),
            None => self.nodes[node as usize].site,
        };
        if site != Site::Indoor {
            return true;
        }
        let (seed, no_sky) = (self.seed, self.gps.no_sky);
        *self.nodes[node as usize]
            .gps
            .receiver
            .sky_indoors
            .get_or_insert_with(|| !Stream::new(seed, Purpose::GpsSky, node as u64).chance(no_sky))
    }
}
