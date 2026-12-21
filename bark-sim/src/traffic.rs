//! The traffic a scenario writes (`[[traffic]]`): the periodic flows
//! between named nodes, the Poisson texts of strangers and the people's
//! texts to their contacts (`contacts.rs`), each written to the address
//! its sender knows; and the one text each node's application holds until
//! its core takes it. What becomes of a text once written is `texts.rs`.

use crate::geo::{Grid, Xy};
use crate::rng::{Purpose, Stream};
use crate::scenario::{resolve, Destination, PlacedNode, Scenario, TrafficSpec};
use crate::sim::{secs, Ev, Sim};
use crate::texts::{Fate, HolderWatch, OriginRecord};
use bark_app_layer::Address;
use bark_node::app::Outgoing;
use bark_node::sender::Sender;
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{Duration, Instant, MsgId, NodeId, Position, Why};
use std::collections::HashMap;

/// The traffic's sources and what the applications hold of it.
pub(crate) struct Traffic {
    flows: Vec<Flow>,
    poisson: Option<PoissonTraffic>,
    /// Per person, the stream their texts' times, lengths and
    /// destinations are drawn from.
    pub(crate) streams: Vec<Stream>,
    /// The people's places, and a grid of them for `Destination::Within`.
    people_xy: Vec<Xy>,
    people_grid: Option<Grid>,
    /// The people's contacts, with `TrafficSpec::Contacts`: every text is
    /// then laid out as a boxed payload (`contacts.rs`).
    pub(crate) contacts: Option<Box<crate::contacts::Contacts>>,
    /// Per node, the text its application waits to hand to its core.
    pub(crate) offers: Vec<Option<Offer>>,
    /// What each application offered, by tag, to offer again when given
    /// back.
    offered: HashMap<u32, Offer>,
    /// When each text the application skipped was due.
    skipped_at: Vec<Instant>,
    /// Each node's address as a sender last learned it: a relay's
    /// position, or the relay a leaf was last attached to
    /// ([`Sim::address_learnt`]).
    address: Vec<Option<Position>>,
    /// The destinations of the texts offered at scripted boots.
    boot_rng: Stream,
}

impl Traffic {
    /// No traffic yet, for `n` nodes in a run of `seed`.
    pub(crate) fn new(n: usize, seed: u64) -> Traffic {
        Traffic {
            flows: Vec::new(),
            poisson: None,
            streams: Vec::new(),
            people_xy: Vec::new(),
            people_grid: None,
            contacts: None,
            offers: (0..n).map(|_| None).collect(),
            offered: HashMap::new(),
            skipped_at: Vec::new(),
            address: vec![None; n],
            boot_rng: Stream::new(seed, Purpose::BootText, 0),
        }
    }
}

/// A periodic flow from one named node to another.
struct Flow {
    src: u32,
    dst: u32,
    interval: Duration,
    len: u8,
}

/// Texts between people chosen at random, at the times of a Poisson
/// process for each.
struct PoissonTraffic {
    mean_gap_s: f64,
    min: u8,
    max: u8,
    dest: Destination,
}

/// Who sends a text of the traffic model ([`AppCommand::Send`]): the
/// node's one person, as its paired phone, whose pairing took the first
/// tag.
pub(crate) const TRAFFIC: Sender = Sender::Phone(Sender::FIRST_PHONE);

/// How a text came to be written to its address
/// ([`Sim::originate_to`]).
#[derive(Clone, Copy)]
pub(crate) struct Written {
    /// The address as its sender knew it, if it learnt it.
    pub(crate) known: Option<crate::contacts::Known>,
    /// To the destination's home.
    pub(crate) to_home: bool,
    /// In answer to another text.
    pub(crate) reply: bool,
}

/// A message an application waits to hand to its core.
#[derive(Clone, Copy)]
pub(crate) struct Offer {
    pub(crate) tag: u32,
    pub(crate) dst_pos: Position,
    pub(crate) dst_id: NodeId,
    pub(crate) len: u8,
}

/// The text a node's application offers at a scripted boot: the length
/// of the texts of spec "Capacity and sizing".
const BOOT_TEXT_BYTES: u8 = 100;

impl Sim {
    /// Read the scenario's traffic and schedule its first texts.
    pub(crate) fn traffic_setup(
        &mut self,
        sc: &Scenario,
        placed: &[PlacedNode],
    ) -> Result<(), String> {
        for t in &sc.traffic {
            match t {
                TrafficSpec::Periodic {
                    from,
                    to,
                    interval_s,
                    start_s,
                    payload_bytes,
                } => {
                    if *payload_bytes < 4 {
                        return Err("payload_bytes must be at least 4 (the delivery tag)".into());
                    }
                    if *interval_s <= 0.0 {
                        return Err("interval_s must be positive".into());
                    }
                    let f = Flow {
                        src: resolve(placed, from)?,
                        dst: resolve(placed, to)?,
                        interval: secs(*interval_s),
                        len: *payload_bytes,
                    };
                    let first = secs(start_s.unwrap_or(*interval_s));
                    // Its own index among the flows, not among all traffic.
                    let i = self.traffic.flows.len() as u32;
                    self.traffic.flows.push(f);
                    self.push(Instant::ZERO + first, Ev::Flow(i));
                }
                TrafficSpec::Poisson {
                    per_leaf_per_hour,
                    payload_min,
                    payload_max,
                    destination,
                } => {
                    if self.traffic.poisson.is_some() || self.traffic.contacts.is_some() {
                        return Err("at most one poisson or contacts traffic source".into());
                    }
                    if *payload_min < 4 || payload_max < payload_min {
                        return Err("poisson payload needs 4 <= payload_min <= payload_max".into());
                    }
                    if *per_leaf_per_hour <= 0.0 {
                        continue;
                    }
                    let mean_gap_s = 3600.0 / per_leaf_per_hour;
                    self.traffic.poisson = Some(PoissonTraffic {
                        mean_gap_s,
                        min: *payload_min,
                        max: *payload_max,
                        dest: destination.clone(),
                    });
                    self.traffic.people_xy = self
                        .people
                        .iter()
                        .map(|&i| self.nodes[i as usize].xy)
                        .collect();
                    if let Destination::Within { radius_m } = destination {
                        self.traffic.people_grid =
                            Some(Grid::new(&self.traffic.people_xy, *radius_m));
                    }
                    for k in 0..self.people.len() {
                        let i = self.people[k];
                        let mut r = Stream::new(sc.seed, Purpose::Traffic, (1u64 << 32) | i as u64);
                        let gap = secs(r.exponential(mean_gap_s));
                        self.traffic.streams.push(r);
                        self.push(Instant::ZERO + gap, Ev::Poisson(i));
                    }
                }
                TrafficSpec::Contacts {
                    per_person_per_hour,
                    contacts,
                    near,
                    near_m,
                    reply_share,
                    reply_after_s,
                    payload_min,
                    payload_max,
                    begin,
                    fresh_s,
                    card_after_s,
                    hold_rate,
                } => {
                    if self.traffic.poisson.is_some() || self.traffic.contacts.is_some() {
                        return Err("at most one poisson or contacts traffic source".into());
                    }
                    if (*payload_min as usize) < crate::contacts::MIN_TEXT
                        || payload_max < payload_min
                    {
                        return Err(format!(
                            "contacts payload needs {} <= payload_min <= payload_max",
                            crate::contacts::MIN_TEXT
                        ));
                    }
                    if !(0.0..1.0).contains(reply_share) || reply_after_s[1] < reply_after_s[0] {
                        return Err("contacts: reply_share in [0, 1), reply_after_s rising".into());
                    }
                    if *per_person_per_hour <= 0.0 {
                        continue;
                    }
                    // A person's turns come at the whole rate; at each one
                    // they begin a text unless replies fill it (`contacts_arrival`).
                    let begin_gap_s = 3600.0 / per_person_per_hour;
                    let xy: Vec<Xy> = self
                        .people
                        .iter()
                        .map(|&i| self.nodes[i as usize].xy)
                        .collect();
                    self.traffic.contacts = Some(Box::new(crate::contacts::Contacts::draw(
                        &xy,
                        *contacts,
                        *near,
                        *near_m,
                        sc.seed,
                        begin_gap_s,
                        *reply_share,
                        *reply_after_s,
                        [*payload_min, *payload_max],
                    )));
                    let c = self.traffic.contacts.as_mut().expect("drawn");
                    c.begin = *begin;
                    c.fresh_s = *fresh_s;
                    c.card_after_s = *card_after_s;
                    c.hold_rate = *hold_rate;
                    for k in 0..self.people.len() {
                        let i = self.people[k];
                        let mut r = Stream::new(sc.seed, Purpose::Traffic, (1u64 << 32) | i as u64);
                        let gap = secs(r.exponential(begin_gap_s));
                        self.traffic.streams.push(r);
                        self.push(Instant::ZERO + gap, Ev::Poisson(i));
                    }
                }
            }
        }
        Ok(())
    }

    /// Periodic flow `k` writes its text, and its next is due.
    pub(crate) fn flow(&mut self, k: u32) {
        let f = &self.traffic.flows[k as usize];
        let (src, dst, len, interval) = (f.src, f.dst, f.len, f.interval);
        self.originate(src, dst, len);
        self.push(self.now + interval, Ev::Flow(k));
    }

    /// The application of `node`, booted by a script, offers a text at
    /// once, to a relay chosen at random, so that what the boot does to
    /// it is not mixed with how a sleepy node is reached; the boot watch
    /// `k` follows it (`boots.rs`).
    pub(crate) fn boot_text(&mut self, node: u32, k: usize) {
        let relays: Vec<u32> = (0..self.relays())
            .filter(|&r| {
                r != node && self.nodes[r as usize].alive && !self.relays[r as usize].sleepy()
            })
            .collect();
        if relays.is_empty() {
            return;
        }
        let dst = relays[self.traffic.boot_rng.range(0, relays.len() as u64 - 1) as usize];
        let tag = self.texts.records.len() as u32;
        self.originate(node, dst, BOOT_TEXT_BYTES);
        if self.texts.records.len() as u32 > tag {
            self.boots.text(k, tag);
        }
    }

    /// The turn of the person at node `n` comes: with contacts they may
    /// write to one (`contacts.rs`); else they write a text of a drawn
    /// length to a stranger drawn by the scenario's `destination`. Their
    /// next turn is due.
    pub(crate) fn poisson_arrival(&mut self, n: u32) {
        if self.traffic.contacts.is_some() {
            return self.contacts_arrival(n);
        }
        let li = self.person_of[n as usize] as usize;
        let p = self.traffic.poisson.as_ref().expect("poisson configured");
        let (mean, min, max) = (p.mean_gap_s, p.min, p.max);
        let dest = p.dest.clone();
        let leaves = self.traffic.people_xy.len() as u64;
        let r = &mut self.traffic.streams[li];
        let len = r.range(min as u64, max as u64) as u8;
        let dst = match dest {
            Destination::Uniform if leaves > 1 => {
                let k = r.range(0, leaves - 2);
                Some(if k >= li as u64 { k + 1 } else { k })
            }
            Destination::Within { radius_m } => {
                let grid = self.traffic.people_grid.as_ref().expect("grid for within");
                let me = self.traffic.people_xy[li];
                let mut cands = Vec::new();
                grid.neighbourhood(me, |j| {
                    if j as usize != li && self.traffic.people_xy[j as usize].dist(me) <= radius_m {
                        cands.push(j);
                    }
                });
                cands.sort_unstable();
                (!cands.is_empty())
                    .then(|| cands[r.range(0, cands.len() as u64 - 1) as usize] as u64)
            }
            _ => None,
        };
        let gap = secs(r.exponential(mean));
        if let Some(d) = dst {
            self.originate(n, self.people[d as usize], len);
        }
        self.push(self.now + gap, Ev::Poisson(n));
    }

    /// The traffic model has a message from `src` to `dst`. Its
    /// application holds one at a time and hands it to the core the moment
    /// the core takes one (docs/core-interface.md, "Application"); a
    /// message due while the last still waits is skipped. Latency counts
    /// from here, so a busy network shows as latency.
    ///
    /// The destination's address is the simulator's, as of now
    /// ([`Sim::address_of`]): for the periodic flows between named nodes,
    /// the texts of scripted boots and the strangers of Poisson traffic,
    /// which have no contacts to learn it from. A person's text to a
    /// contact goes by [`Sim::originate_to`].
    fn originate(&mut self, src: u32, dst: u32, len: u8) {
        if !self.nodes[src as usize].alive {
            return;
        }
        if self.traffic.offers[src as usize].is_some() {
            self.metrics.app.skipped += 1;
            self.traffic.skipped_at.push(self.now);
            return;
        }
        let Some(dst_pos) = self.address_of(dst) else {
            self.metrics.app.unaddressed += 1;
            return;
        };
        let address = Address {
            position: dst_pos,
            node: self.node_id(dst),
        };
        self.originate_to(
            src,
            dst,
            len,
            address,
            Written {
                known: None,
                to_home: false,
                reply: false,
            },
        );
    }

    /// `src` writes a text of `len` bytes to `dst` at `address`, which it
    /// knew as `known`, if it learnt it; to `dst`'s home if `to_home`, and
    /// in answer to another if `reply`. A person out of reach writes as
    /// any other: the text waits for the node to take it, and its search
    /// for a way out.
    pub(crate) fn originate_to(
        &mut self,
        src: u32,
        dst: u32,
        len: u8,
        address: Address,
        how: Written,
    ) {
        let Written {
            known,
            to_home,
            reply,
        } = how;
        if !self.nodes[src as usize].alive {
            return;
        }
        if self.traffic.offers[src as usize].is_some() {
            self.metrics.app.skipped += 1;
            self.traffic.skipped_at.push(self.now);
            return;
        }
        if let (Some(c), Some(_)) = (self.traffic.contacts.as_mut(), known) {
            c.texts_so_far += 1;
            c.replies_so_far += u64::from(reply);
        }
        let dst_pos = address.position;
        let tag = self.texts.records.len() as u32;
        let reachable = self.reachable(src, dst_pos);
        let src_pos = if src < self.relays() && !self.switches(src) {
            Some(self.relay_position(src))
        } else {
            self.relays[src as usize].address()
        };
        let relay_at =
            |p: Position| (0..self.relays()).find(|&r| self.nodes[r as usize].position == p);
        let (src_relay, dst_relay) = (src_pos.and_then(relay_at), relay_at(dst_pos));
        self.texts.records.push(OriginRecord {
            src,
            dst,
            t: self.now,
            fate: Fate::Unaccounted,
            reachable,
            delivered_at: None,
            taken_at: None,
            dropped_at: None,
            entered_at: None,
            holder: None,
            holder_beats: 0,
            holder_tries: 0,
            watch: HolderWatch::default(),
            frames: 0,
            airtime_us: 0,
            hops: 0,
            at_dst: None,
            distance_m: self.place(src).dist(self.place(dst)),
            dst_walking: self
                .walks
                .as_ref()
                .and_then(|w| w.walker(dst))
                .is_some_and(|k| k.walking),
            src_relay,
            dst_relay,
            to_twin: false,
            src_moving: self
                .walks
                .as_ref()
                .and_then(|w| w.walker(src))
                .is_some_and(|k| k.walking),
            dst_anchor: (dst >= self.relays())
                .then(|| self.attached_relay(dst))
                .flatten(),
            dst_sleepy: self.relays[dst as usize].sleepy(),
            dst_carried: self.relays[dst as usize].carried(),
            src_sleepy: self.relays[src as usize].sleepy(),
            address_age: known.map(|k| self.now.since(k.at)),
            stale: !to_home && known.is_some_and(|k| self.own_address(dst) != Some(k.address)),
            to_old_address: !to_home && self.own_address(dst).map(|a| a.position) != Some(dst_pos),
            to_home,
            fetched_at: None,
            reply,
            carried: None,
            written_from: self.own_address(src),
            written_s: (self.nodes[src as usize].clock.local(self.now).as_micros() / 1_000_000)
                as u32,
        });
        self.metrics.app.originated += 1;
        self.metrics.nodes[src as usize].originated += 1;
        self.traffic.offers[src as usize] = Some(Offer {
            tag,
            dst_pos,
            dst_id: address.node,
            len,
        });
        self.offer(src);
    }

    /// How long each message its application still waits to hand over
    /// has waited so far.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = Duration> + '_ {
        self.traffic
            .offers
            .iter()
            .flatten()
            .map(|o| self.now.since(self.texts.records[o.tag as usize].t))
    }

    /// A core gave a text of the traffic model back to its application
    /// (spec "Sending", Given back). Busy, the application offers it again
    /// after the wait, as long as it is younger than the TTL the network
    /// would have kept it for; with no neighbour, once the node is ready
    /// again; each only if its one place is free, else it ends, counted;
    /// for no way, never, as a person would decide.
    pub(crate) fn text_given_back(
        &mut self,
        node: u32,
        msg_id: MsgId,
        retry_at: Instant,
        why: Why,
    ) {
        let again = match why {
            Why::Busy => {
                let patience = self.relays[node as usize].config().numbers.delivery_ttl;
                let local = self.nodes[node as usize].clock.local(self.now);
                let wait = retry_at.since(local);
                // Told to wait past its patience, the application gives up
                // at once.
                let young = self.texts.tags.get(&msg_id).is_some_and(|&t| {
                    self.now.since(self.texts.records[t as usize].t) + wait < patience
                });
                young && self.offer_again(node, msg_id)
            }
            Why::NoNeighbour => self.offer_again(node, msg_id),
            Why::NoWay => false,
        };
        if !again {
            self.mark_ended(msg_id, Fate::GivenBack { node, why });
        }
    }

    /// The text `msg_id` given back to `node`'s application waits there to
    /// be offered again: whether it does.
    fn offer_again(&mut self, node: u32, msg_id: MsgId) -> bool {
        let Some(&tag) = self.texts.tags.get(&msg_id) else {
            return false;
        };
        if self.texts.records[tag as usize].src != node
            || self.traffic.offers[node as usize].is_some()
        {
            return false;
        }
        let Some(offer) = self.traffic.offered.get(&tag).copied() else {
            return false;
        };
        self.traffic.offers[node as usize] = Some(offer);
        true
    }

    /// `src`'s waiting text of the traffic model, taken by its core now.
    pub(crate) fn text_taken(
        &mut self,
        src: u32,
        payload: &mut [u8; MAX_PAYLOAD],
    ) -> Option<Outgoing> {
        let now = self.now;
        let o = self.traffic.offers[src as usize].take()?;
        self.traffic.offered.insert(o.tag, o);
        self.texts.records[o.tag as usize].taken_at = Some(now);
        let wait = now.since(self.texts.records[o.tag as usize].t);
        if wait > Duration::ZERO {
            let app = &mut self.metrics.app;
            app.waited += 1;
            app.longest_wait_us = app.longest_wait_us.max(wait.as_micros());
        }
        let len = o.len as usize;
        self.lay_out(src, o, &mut payload[..len]);
        // The ID the core gives it (docs/core-interface.md, "Wire-format
        // choices made here"), to follow its traces and drops.
        let id = MsgId::of(o.dst_pos, o.dst_id, &payload[..len]);
        self.metrics.app.id_pairs += self.texts.tags.insert(id, o.tag);
        // A person's text sets the notify bit; a fetch and a reply do not
        // (spec "Notices").
        self.notices_of(id, o.tag);
        Some(Outgoing {
            notify: true,
            dst_pos: o.dst_pos,
            dst_id: o.dst_id,
            len,
            tag: TRAFFIC.tag(),
        })
    }

    /// The bytes of the text `o` from `src`: with contacts, a boxed
    /// payload that carries its sender's address as they wrote it
    /// (`contacts.rs`);
    /// without, the text's tag and zeros.
    fn lay_out(&self, src: u32, o: Offer, out: &mut [u8]) {
        let Some(c) = self.traffic.contacts.as_ref() else {
            out.fill(0);
            out[..4].copy_from_slice(&o.tag.to_le_bytes());
            return;
        };
        let w = &self.texts.records[o.tag as usize];
        let (dst, sent, from) = (w.dst, w.written_s, w.written_from);
        let (p, q) = (self.person_of[src as usize], self.person_of[dst as usize]);
        let (flags, recipient) = match p != u32::MAX && q != u32::MAX {
            true => c.head(p, q, o.dst_id),
            false => (0, 0),
        };
        crate::contacts::write(out, out.len(), o.tag, recipient, flags, sent, from);
    }

    /// Texts the application skipped from `t` on, while its node still
    /// held one ([`Sim::originate`]).
    pub fn skipped_since(&self, t: Instant) -> u64 {
        self.traffic
            .skipped_at
            .iter()
            .filter(|&&at| at >= t)
            .count() as u64
    }

    /// The address `node` gives its phone now (phone-link.md, "Status"):
    /// its own position, or a sleepy node's anchor's, and its ID; none
    /// while it has none (spec "Addresses").
    pub(crate) fn own_address(&self, node: u32) -> Option<Address> {
        let position = self.relays[node as usize].address()?;
        Some(Address {
            position,
            node: self.nodes[node as usize].id,
        })
    }

    /// The address of `node` as a sender knows it (spec "Addresses"): a
    /// relay's own position; for a leaf, its anchor's once it knows it, or
    /// the one it last knew, as the sender would have learnt it from an
    /// earlier message or card; for a leaf without an anchor past its
    /// first rotation, its own position. While a node has no address its
    /// phone tells none (phone-link.md, "Status"), and the sender writes to
    /// the last it learnt. `None` for a leaf that has had none: nobody can
    /// have its address.
    fn address_of(&mut self, node: u32) -> Option<Position> {
        let switches = self.switches(node);
        if node < self.relays() && !switches {
            return Some(self.relay_position(node));
        }
        let leaf = &self.relays[node as usize];
        let own = leaf.address();
        let alone = self.relays() == 0 || leaf.in_anchorless_mode();
        if own.is_some() && ((switches && !leaf.sleepy()) || alone) {
            // Its own position: on USB, which its core holds; or with no
            // node that is not sleepy, or none heard.
            return own;
        }
        let learnt = own.filter(|_| leaf.anchor().is_some());
        if let Some(p) = learnt {
            self.address_learnt(node, p);
        }
        self.traffic.address[node as usize]
    }

    /// A sender learns `p` as the address of leaf `node`, from the node
    /// once it knows its anchor's position.
    pub(crate) fn address_learnt(&mut self, node: u32, p: Position) {
        self.traffic.address[node as usize] = Some(p);
    }

    /// Where a relay says it is: where it was placed, or for one that
    /// walks, the position its core holds.
    fn relay_position(&self, relay: u32) -> Position {
        if self.walks.as_ref().is_some_and(|w| w.walks(relay)) {
            self.relays[relay as usize].config().node.position
        } else {
            self.nodes[relay as usize].position
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::block;

    /// Relays placed as people send and receive texts like the sleepy
    /// nodes, and those that walk carry their position with them: their
    /// address is the position their core holds.
    #[test]
    fn people_s_relays_text_and_walk() {
        let mut sc = block(5, 1800.0);
        if let crate::scenario::Placement::Density { relay_share, .. } = &mut sc.nodes[1] {
            *relay_share = 0.1;
        }
        sc.movement.relay_fraction = 1.0;
        sc.movement.trip_m = 300.0;
        sc.movement.stop_s = 300.0;
        sc.traffic.push(TrafficSpec::Poisson {
            per_leaf_per_hour: 2.0,
            payload_min: 20,
            payload_max: 20,
            destination: Destination::Uniform,
        });
        let mut sim = Sim::new(&sc).unwrap();
        let people: Vec<u32> = (0..sim.relays())
            .filter(|&i| sim.person_of[i as usize] != u32::MAX)
            .collect();
        assert!(
            people.len() > 10,
            "{} relays among the people",
            people.len()
        );
        assert!(people.iter().all(|&i| sim.walks.as_ref().unwrap().walks(i)));
        assert!((0..sim.relays())
            .filter(|&i| sim.person_of[i as usize] == u32::MAX)
            .all(|i| !sim.walks.as_ref().unwrap().walks(i)));
        sim.run();
        let sent = people
            .iter()
            .map(|&i| sim.metrics.nodes[i as usize].originated);
        assert!(sent.sum::<u64>() > 0, "the people's relays sent nothing");
        let to_them = sim
            .texts
            .records
            .iter()
            .filter(|o| people.contains(&o.dst))
            .count();
        assert!(to_them > 0, "nothing was sent to the people's relays");
        let moved = people
            .iter()
            .filter(|&&i| sim.relay_position(i) != sim.nodes[i as usize].position)
            .count();
        assert!(moved > 0, "no walking relay took a fix");
    }

    /// A person whose node is out of reach writes as any other: the text
    /// is counted and held.
    #[test]
    fn a_person_out_of_reach_writes() {
        let mut sc = block(4, 400.0);
        sc.dark_groups.push(crate::scenario::DarkGroup {
            near: "relay:0".into(),
            count: 1,
            at_s: 100.0,
            for_s: 200.0,
            together: false,
        });
        let mut sim = Sim::new(&sc).unwrap();
        let me = sim.metrics.research.groups[0].members[0];
        sim.run_until(Instant::ZERO + secs(150.0));
        assert!(!sim.nodes[me as usize].present);
        let other = sim.people[0];
        sim.originate(me, other, 20);
        assert_eq!(sim.texts.records.len(), 1);
        assert_eq!(sim.texts.records[0].src, me);
        assert!(sim.held_tags().contains(&0), "held by its node");
    }

    /// No scenario with movers or power switching gives people's texts the
    /// destination's address as of the instant of sending (`Sim::address_of`).
    #[test]
    fn no_scenario_with_movers_uses_the_address_oracle() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scenarios");
        let mut oracle = Vec::new();
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_none_or(|x| x != "toml") {
                continue;
            }
            let sc = crate::Scenario::load(&p).unwrap();
            let moves = sc.movement.fraction > 0.0
                || sc.movement.relay_fraction > 0.0
                || sc.power.fraction > 0.0
                || sc.power.walkers;
            let poisson = sc
                .traffic
                .iter()
                .any(|t| matches!(t, crate::scenario::TrafficSpec::Poisson { .. }));
            if moves && poisson {
                oracle.push(p.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
        oracle.sort();
        assert!(
            oracle.is_empty(),
            "movers with oracle addresses: {oracle:?}"
        );
    }
}
