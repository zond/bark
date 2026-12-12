//! What is followed of the sleepy nodes' anchors (spec "Sleepy nodes"):
//! when each first took one and changed it, and why; its spells without
//! one; the sleepy nodes that come back into reach until a relay hears
//! them; those whose anchor a script took away, until another hears them;
//! and, once a minute, who hears whom. The checks of an anchor are
//! `checks.rs`.

use crate::ids::key;
use crate::sim::Sim;
use crate::texts::Fate;
use bark_proto::node::AnchorView;
use bark_proto::{Duration, Event, Instant, NodeId};
use std::collections::HashMap;

/// The anchors' history, per node and over the run.
pub(crate) struct Anchors {
    /// When each sleepy node first took an anchor.
    first: Vec<Option<Instant>>,
    /// Each sleepy node's anchor, by ID, as last followed.
    anchor: Vec<Option<NodeId>>,
    /// Per node, when its core last checked its anchor
    /// (`Trace::AnchorListen`), and when it last came back into reach.
    pub(crate) listen_at: Vec<Option<Instant>>,
    back_since: Vec<Option<Instant>>,
    /// Per node, when it last changed anchor, and how often.
    pub(crate) switch: Vec<(Option<Instant>, u32)>,
    /// Since when each sleepy node has been without an anchor, past its
    /// first rotation; and every such spell that ended with an anchor, from
    /// when to when.
    anchorless_since: Vec<Option<Instant>>,
    spells: Vec<(Instant, Instant)>,
    /// Once a minute from the start: the time, s, the mean and the most
    /// anchorless entries in a relay's neighbour table, and the sleepy
    /// nodes without an anchor.
    anchorless: Vec<(u64, f64, u32, u32)>,
    /// Per sleepy node that goes dark by itself, when it came back into
    /// reach, until a relay hears it; and the nodes by ID.
    back_at: Vec<Option<Instant>>,
    leaf_nodes: HashMap<[u8; NodeId::LEN], u32>,
    /// Sleepy nodes whose anchor the scenario removed or restarted, and
    /// when; and, once an anchor hears them again, when that was.
    orphans: HashMap<u32, (Instant, Option<Instant>)>,
}

impl Anchors {
    /// Nothing followed yet, of `n` nodes.
    pub(crate) fn new(n: usize) -> Anchors {
        Anchors {
            first: vec![None; n],
            anchor: vec![None; n],
            listen_at: vec![None; n],
            back_since: vec![None; n],
            switch: vec![(None, 0); n],
            anchorless_since: vec![None; n],
            spells: Vec::new(),
            anchorless: Vec::new(),
            back_at: Vec::new(),
            leaf_nodes: HashMap::new(),
            orphans: HashMap::new(),
        }
    }

    /// Follow the sleepy nodes `leaves`, by ID, which go dark by
    /// themselves: when each comes back, until a relay hears it.
    pub(crate) fn follow_returns(&mut self, leaves: &[(NodeId, u32)]) {
        for &(id, i) in leaves {
            self.leaf_nodes.insert(id.0, i);
        }
        self.back_at = vec![None; leaves.len()];
    }
}
impl Sim {
    /// After an event of `node`, a sleepy node or one placed as one: its
    /// spell without an anchor begins or ends, and its anchor is followed.
    pub(crate) fn anchors_after(&mut self, node: u32) {
        let now = self.now;
        let c = &self.relays[node as usize];
        let anchor = c.anchor();
        let alone = c.in_anchorless_mode();
        let since = &mut self.anchors.anchorless_since[node as usize];
        match (*since, alone) {
            (None, true) => *since = Some(now),
            (Some(t), false) => {
                if anchor.is_some() {
                    self.anchors.spells.push((t, now));
                    let s = |t: Instant| t.as_micros() as f64 / 1e6;
                    self.metrics.nodes[node as usize]
                        .anchored_s
                        .push((s(now), s(t)));
                }
                *since = None;
            }
            _ => {}
        }
        self.attached(node, anchor);
    }

    /// `n` came back into reach, `present`, or went out of it.
    pub(crate) fn anchors_presence(&mut self, n: u32, present: bool) {
        let back = (n >= self.n_relays)
            .then(|| self.anchors.back_at.get_mut((n - self.n_relays) as usize))
            .flatten();
        if present {
            if let Some(b) = back {
                *b = Some(self.now);
            }
            self.anchors.back_since[n as usize] = Some(self.now);
        } else if let Some(b) = back {
            *b = None;
        }
    }

    /// The script removes or restarts relay `relay`: the sleepy nodes
    /// anchored to it are followed until an anchor hears them again.
    pub(crate) fn anchor_taken(&mut self, relay: u32) {
        let id = self.relays[relay as usize].id();
        for n in self.n_relays..self.node_count() as u32 {
            if self.relays[n as usize].anchor().is_some_and(|a| a.id == id) {
                self.anchors.orphans.entry(n).or_insert((self.now, None));
            }
        }
    }

    /// Leaf `node` has the anchor `anchor` after an event: count a change
    /// of anchor, followed by ID, and keep its address once the node knows
    /// the anchor's position, as a sender learns it from the node.
    fn attached(&mut self, node: u32, anchor: Option<AnchorView>) {
        let Some(a) = anchor else { return };
        let i = node as usize;
        let last = self.anchors.anchor[i];
        if last != Some(a.id) {
            if let Some(old) = last {
                self.metrics.nodes[i].relay_changes += 1;
                let w = &mut self.anchors.switch[i];
                *w = (Some(self.now), w.1 + 1);
                if self.now >= self.settle {
                    let cause = self.anchor_cause(node, old);
                    let s = &mut self.metrics.sleep;
                    s.anchor_changes += 1;
                    s.anchor_changes_by[cause] += 1;
                }
            } else {
                self.anchors.first[i] = Some(self.now);
            }
            self.anchors.anchor[i] = Some(a.id);
        }
        if let Some(p) = a.position {
            self.traffic.address[i] = Some(p);
        }
    }

    /// Why sleepy node `node` leaves the anchor at `old` now, as an index
    /// of [`crate::metrics::ANCHOR_CAUSES`]: the first that applies of no
    /// place, walking, a walker at a stop, the old anchor no longer a
    /// relay that is on and not carried, within a boot listen of the first
    /// anchor, within two boot listens and a delivery TTL of coming back
    /// into reach, within a boot listen of a listen for the anchor, else a switch
    /// to a better margin.
    fn anchor_cause(&self, node: u32, old: NodeId) -> usize {
        let i = node as usize;
        let listen = self.relays[i].config().numbers.boot_listen;
        let ttl = self.relays[i].config().numbers.delivery_ttl;
        let within = |t: Option<Instant>, d: Duration| t.is_some_and(|t| self.now.since(t) <= d);
        let walker = self.walks.as_ref().and_then(|w| w.walker(node));
        let gone = self
            .relay_index
            .get(&key(old))
            .copied()
            .or_else(|| self.switcher_by_id(old))
            .is_some_and(|r| {
                let c = &self.relays[r as usize];
                !self.nodes[r as usize].alive || c.sleepy() || c.carried()
            });
        let second = Duration::from_secs(1);
        if !self.relays[i].placed() {
            0
        } else if walker.is_some_and(|k| k.walking) {
            1
        } else if walker.is_some() {
            2
        } else if gone {
            3
        } else if within(self.anchors.first[i], listen + second) {
            4
        } else if within(self.anchors.back_since[i], listen.mul(2) + ttl) {
            5
        } else if within(self.anchors.listen_at[i], listen + second) {
            6
        } else {
            7
        }
    }

    /// When the sleepy nodes first took an anchor, s from each one's
    /// switch-on: those that never did, and the median, 90th percentile
    /// and latest of the others.
    pub fn first_anchors(&self) -> (u64, Option<f64>, Option<f64>, Option<f64>) {
        let n = self.n_relays as usize;
        let mut at: Vec<u64> = self.anchors.first[n..]
            .iter()
            .zip(&self.boot_at[n..])
            .filter_map(|(t, b)| t.map(|t| t.since(*b).as_micros()))
            .collect();
        at.sort_unstable();
        let never = (self.anchors.first.len() - n - at.len()) as u64;
        let p = |p| crate::metrics::percentile(&at, p).map(|us| us as f64 / 1e6);
        (
            never,
            p(50.0),
            p(90.0),
            at.last().map(|&us| us as f64 / 1e6),
        )
    }

    /// The spells sleepy nodes spent without an anchor past their boot
    /// listen and that began from `from` on: how many ended with an
    /// anchor, how many were still open at the end, and the median and
    /// 90th percentile of the length of those that ended, s.
    pub fn anchorless_spells(&self, from: Instant) -> (u64, u64, Option<f64>, Option<f64>) {
        let mut len: Vec<u64> = self
            .anchors
            .spells
            .iter()
            .filter(|(t, _)| *t >= from)
            .map(|(t, u)| u.since(*t).as_micros())
            .collect();
        len.sort_unstable();
        let open = self
            .anchors
            .anchorless_since
            .iter()
            .flatten()
            .filter(|&&t| t >= from)
            .count() as u64;
        let p = |p| crate::metrics::percentile(&len, p).map(|us| us as f64 / 1e6);
        (len.len() as u64, open, p(50.0), p(90.0))
    }

    /// See `anchorless`.
    pub fn anchorless_series(&self) -> &[(u64, f64, u32, u32)] {
        &self.anchors.anchorless
    }

    /// Once a minute: anchorless entries in the relays' neighbour tables,
    /// and the sleepy nodes without an anchor.
    pub(crate) fn sample_anchorless(&mut self) {
        let n = self.n_relays as usize;
        if n == 0 {
            return;
        }
        let counts: Vec<u32> = self.relays[..n]
            .iter()
            .map(|r| r.neighbours().filter(|e| e.in_anchorless_mode()).count() as u32)
            .collect();
        let mean = counts.iter().sum::<u32>() as f64 / n as f64;
        let most = counts.iter().copied().max().unwrap_or(0);
        let alone = self.relays[n..]
            .iter()
            .filter(|r| r.anchor().is_none())
            .count() as u32;
        self.anchors
            .anchorless
            .push((self.now.as_micros() / 1_000_000, mean, most, alone));
    }

    /// Once a minute after the settle time: sleepy nodes whose anchor would
    /// not hear their beat, on another channel or not in its heard table.
    pub(crate) fn sample_anchors(&mut self) {
        if self.now < self.settle || self.n_relays == 0 {
            return;
        }
        let homes = &mut self.metrics.research.homes;
        homes.resize(
            self.n_relays as usize,
            [0; bark_proto::radio::CHANNELS as usize],
        );
        for (i, h) in homes.iter_mut().enumerate() {
            let r = &self.relays[i];
            if self.nodes[i].alive && !r.booting() {
                h[r.home().index() as usize] += 1;
            }
        }
        let s = &mut self.metrics.sleep;
        s.samples += 1;
        for n in self.n_relays as usize..self.relays.len() {
            let (leaf, st) = (&self.relays[n], &self.nodes[n]);
            let Some(a) = leaf.anchor() else { continue };
            if !st.alive {
                continue;
            }
            let Some(&ai) = self.relay_index.get(&key(a.id)) else {
                continue;
            };
            let anchor = &self.relays[ai as usize];
            s.anchored += 1;
            let off = anchor.home() != leaf.home();
            let unheard = anchor.heard_nodes().get(leaf.id()).is_none();
            s.off_channel += u64::from(off);
            s.unheard += u64::from(unheard);
            let hears = self.nodes[ai as usize].alive && !off && !unheard;
            if let Some(k) = self.walks.as_ref().and_then(|w| w.walker(n as u32)) {
                use crate::metrics::MOVER_STOPS_S;
                let bin = if k.walking {
                    0
                } else {
                    let at = self.now.since(k.since).as_micros() / 1_000_000;
                    1 + MOVER_STOPS_S.iter().take_while(|&&s| at >= s).count()
                };
                let m = &mut self.metrics.research.movers[usize::from(k.route.is_some())][bin];
                m.0 += 1;
                m.1 += u64::from(hears);
            }
            if let Some((_, back @ None)) = self.anchors.orphans.get_mut(&(n as u32)) {
                if hears {
                    *back = Some(self.now);
                }
            }
        }
    }

    /// A node hears the beat of a sleepy node that came back into reach,
    /// and is its anchor, or any node if it has none: the network knows the
    /// sleepy node is back.
    pub(crate) fn note_beat(&mut self, receiver: u32, ev: &Event<'_>) {
        if self.anchors.leaf_nodes.is_empty() {
            return;
        }
        let Event::Received { bytes, .. } = ev else {
            return;
        };
        let Ok(bark_proto::wire::Packet::Heartbeat(hb)) = bark_proto::wire::Packet::decode(bytes)
        else {
            return;
        };
        self.holder_heard(receiver, hb.id);
        let Some(&leaf) = self.anchors.leaf_nodes.get(&hb.id.0) else {
            return;
        };
        let anchor = self.relays[leaf as usize].anchor().map(|a| a.id);
        if anchor.is_some_and(|a| a != self.relays[receiver as usize].id()) {
            return;
        }
        let li = (leaf - self.n_relays) as usize;
        if let Some(t) = self.anchors.back_at[li].take() {
            let r = &mut self.metrics.returns;
            r.known += 1;
            r.latencies_us.push(self.now.since(t).as_micros());
        }
    }

    /// Sleepy nodes whose anchor was removed or restarted: how many, how
    /// many an anchor heard again and the median and 90th percentile of
    /// how long that took, s; and the messages for them originated after
    /// that, and of those delivered.
    pub fn orphans(&self) -> (u64, u64, Option<f64>, Option<f64>, u64, u64) {
        let mut back: Vec<u64> = self
            .anchors
            .orphans
            .values()
            .filter_map(|&(t, b)| b.map(|b| b.since(t).as_micros()))
            .collect();
        back.sort_unstable();
        let at = |p| crate::metrics::percentile(&back, p).map(|us| us as f64 / 1e6);
        let (mut sent, mut got) = (0, 0);
        for o in &self.texts.records {
            if let Some(&(t, _)) = self.anchors.orphans.get(&o.dst) {
                if o.t >= t && o.t + Duration::from_secs(600) <= self.end() {
                    sent += 1;
                    got += u64::from(o.fate == Fate::Delivered);
                }
            }
        }
        let n = self.anchors.orphans.len() as u64;
        (n, back.len() as u64, at(50.0), at(90.0), sent, got)
    }
}
