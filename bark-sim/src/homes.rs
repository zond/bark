//! People's homes (`[homes_of_people]`; spec "Mailbox";
//! `docs/simulator-realism-2026-12-09.md`, piece 3): a share of the people
//! have a fixed relay near them as their home, a node placed as a relay or
//! a person's node that relays all the time, which keeps the texts to
//! them in its ring, and they fetch them now and then.
//!
//! The home is the node's real mailbox (`bark_app_layer::mailbox`, `Home`
//! in `sim.rs`), each person a record of it with their own mailbox key
//! and their recipient tag there. A fetch is sealed as the app seals one,
//! carries the address of the person's node then, goes through the
//! node's application slot as a person's message does, and the home
//! answers it by its own code; the person's node opens the summary and
//! the items as the app does. A text to a homed person counts in two
//! legs: delivered when the home's ring keeps it, and read when a reply
//! carries it to its person, who then learns its sender's address and may
//! answer.

use crate::rng::{Purpose, Stream};
use crate::sim::{Ev, Sim};
use crate::texts::Fate;
use bark_app_layer::seal::{self, recipient, Came, Fetch, Form};
use bark_app_layer::Address;
use bark_link::phones::RECORDS;
use bark_node::app::Outgoing;
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{Instant, MsgId, Why, WireId};
use std::collections::HashMap;

/// Rounds a person's app keeps and places a reply in: its latest
/// fetches, as the app keeps two (`bark-app/lib/me.dart`, `keptRounds`).
const ROUNDS_TRIED: usize = 2;

/// A fetch sent, and what came back of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Round {
    sent: u32,
    /// When the node took it.
    at: Instant,
    /// The items its summary said the round carries, once it came.
    items: Option<u8>,
    /// Items that came, and when the last did.
    got: u32,
    last: Option<Instant>,
    /// The places whose replies came, which the next fetch confirms
    /// (spec "Mailbox", What came).
    places: u32,
    /// Items that came whose text had come before.
    again: u32,
}

/// A person with a home.
pub(crate) struct Homed {
    /// The home node.
    pub home: u32,
    /// Their mailbox key, and their recipient tag at the home.
    pub key: [u8; 32],
    pub tag: u8,
    /// When they fetch.
    rng: Stream,
    /// A fetch waits for their node to take it.
    pub waiting: bool,
    /// The `sent` of their last fetch.
    last_sent: u32,
    /// Their fetches, oldest first.
    rounds: Vec<Round>,
}

/// The people's homes.
pub(crate) struct Homes {
    /// Per person, their home, if they have one.
    pub of: Vec<Option<Homed>>,
    pub fetch_every_s: f64,
    /// The fetches and the replies on their way, by ID and by the ID
    /// alone an ACK carries: whether a fetch, for their airtime; and for
    /// a fetch, its person.
    ids: HashMap<MsgId, (bool, u32)>,
    wires: HashMap<WireId, bool>,
    /// People who wanted a home and had none in reach.
    pub no_home: u64,
    /// How far each homed person is from their home, metres.
    pub distances: Vec<f64>,
    /// Fetches given back for no way, and not made for want of an
    /// address.
    pub fetch_no_way: u64,
    pub fetch_no_address: u64,
    /// Airtime of the fetches' frames and of the replies', µs, ACKs
    /// included.
    pub air_us: [u64; 2],
}

impl Homes {
    /// The home of person `p`, if they have one.
    pub fn home(&self, p: u32) -> Option<&Homed> {
        self.of.get(p as usize)?.as_ref()
    }
}

/// What the summary gives of the homes.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct HomesSummary {
    /// People with a home, those who wanted one and had none in reach, and
    /// the nodes that are someone's home.
    pub homed: u64,
    pub no_home: u64,
    pub homes: u64,
    /// The home nodes placed for people among them
    /// (`scenario::HomesOfPeople::people_per_node`), and the distance from
    /// a homed person to their home: median, 90th percentile, most, m.
    pub home_nodes: u64,
    pub distance_m: [f64; 3],
    /// Texts to homed people kept at their homes; of them, read by their
    /// person through a fetch, and not read by the end.
    pub kept: u64,
    pub fetched: u64,
    pub unfetched: u64,
    /// Fetches the people's nodes took, those answered by a summary,
    /// those given back for no way, and those not made for want of an
    /// address.
    pub fetches: u64,
    pub answered: u64,
    pub fetch_no_way: u64,
    pub fetch_no_address: u64,
    /// Items the answered summaries said, those that came, and those that
    /// did not; and of those that came, those whose text had come before,
    /// sent again as no fetch had confirmed them (spec "Mailbox", What
    /// came).
    pub items_said: u64,
    pub items_came: u64,
    pub items_lost: u64,
    pub items_again: u64,
    /// From the fetch's taking to its last item, of the rounds with
    /// items: median and 90th percentile, s.
    pub last_item_s: (Option<f64>, Option<f64>),
    /// Airtime of the fetches and of the replies, s, ACKs included.
    pub airtime_s: [f64; 2],
}

impl Sim {
    /// Draw the people's homes: of the share drawn, each takes the
    /// nearest fixed relay within `within_m` that has a record free, as
    /// its home, in the order of the people.
    pub(crate) fn homes_setup(&mut self, h: &crate::scenario::HomesOfPeople) -> Result<(), String> {
        if h.share <= 0.0 {
            return Ok(());
        }
        if self.traffic.contacts.is_none() {
            return Err("homes_of_people needs contacts traffic".into());
        }
        if h.fetch_every_s <= 0.0 {
            return Err("homes_of_people: fetch_every_s must be positive".into());
        }
        // A fixed relay: one placed as a relay, or a person's node that is
        // a relay all the time, never walked, driven or unplugged, as a
        // second node left at home on USB.
        let walks = |i: u32| self.walks.as_ref().is_some_and(|w| w.walks(i));
        let relays: Vec<u32> = (0..self.relays())
            .filter(|&i| !self.is_person(i) || !(walks(i) || self.switches(i)))
            .collect();
        let grid = crate::geo::Grid::new(
            &relays.iter().map(|&r| self.xy(r)).collect::<Vec<_>>(),
            h.within_m.max(1.0),
        );
        let mut of: Vec<Option<Homed>> = (0..self.people.len()).map(|_| None).collect();
        let mut no_home = 0;
        let mut distances = Vec::new();
        for p in 0..self.people.len() {
            let mut r = Stream::new(self.seed, Purpose::Homes, p as u64);
            if !r.chance(h.share) {
                continue;
            }
            let at = self.xy(self.people[p]);
            let mut best: Option<(f64, u32)> = None;
            grid.within(at, h.within_m, |k| {
                let relay = relays[k as usize];
                let d = self.xy(relay).dist(at);
                let full = self.app.mailboxes[relay as usize]
                    .as_ref()
                    .is_some_and(|m| (0..RECORDS).all(|i| m.records.get(i).is_some()));
                if d <= h.within_m && !full && best.is_none_or(|(bd, br)| (d, relay) < (bd, br)) {
                    best = Some((d, relay));
                }
            });
            let Some((distance, home)) = best else {
                no_home += 1;
                continue;
            };
            distances.push(distance);
            let mut key = [0u8; 32];
            for c in key.chunks_mut(8) {
                c.copy_from_slice(&r.next_u64().to_le_bytes());
            }
            let identity = self.traffic.contacts.as_ref().expect("contacts").identity[p];
            let tag = recipient(&identity, self.node_id(home));
            self.add_home_record(home, key, tag);
            // A person whose home is their own node reads it as their
            // phone reads its node's inbox, and fetches from it nothing.
            let first = crate::sim::secs(r.exponential(h.fetch_every_s));
            if home != self.people[p] {
                self.push(Instant::ZERO + first, Ev::Fetch(p as u32));
            }
            of[p] = Some(Homed {
                home,
                key,
                tag,
                rng: r,
                waiting: false,
                last_sent: 0,
                rounds: Vec::new(),
            });
        }
        self.homes = Some(Box::new(Homes {
            of,
            fetch_every_s: h.fetch_every_s,
            ids: HashMap::new(),
            wires: HashMap::new(),
            no_home,
            distances,
            fetch_no_way: 0,
            fetch_no_address: 0,
            air_us: [0; 2],
        }));
        Ok(())
    }

    /// The address a sender uses for person `q`'s home, if they have one.
    pub(crate) fn home_address(&self, q: u32) -> Option<Address> {
        let h = self.homes.as_ref()?.home(q)?;
        Some(Address {
            position: self.relay(h.home).config().node.position,
            node: self.node_id(h.home),
        })
    }

    /// Person `p` fetches, as their app does when it is time: the fetch
    /// waits for their node to take it.
    pub(crate) fn fetch_due(&mut self, p: u32) {
        let node = self.people[p as usize];
        let homes = self.homes.as_mut().expect("homes");
        let every = homes.fetch_every_s;
        let h = homes.of[p as usize].as_mut().expect("homed");
        let next = crate::sim::secs(h.rng.exponential(every));
        let now = self.now;
        h.waiting = true;
        self.push(now + next, Ev::Fetch(p));
        self.offer(node);
    }

    /// Whether `node`'s person has a fetch waiting.
    pub(crate) fn fetch_waits(&self, node: u32) -> bool {
        let Some(homes) = self.homes.as_ref() else {
            return false;
        };
        let p = self.person(node);
        p.and_then(|p| homes.home(p)).is_some_and(|h| h.waiting)
    }

    /// `node`'s person's waiting fetch, sealed into `payload` with the
    /// address of the node now, taken by its core.
    pub(crate) fn fetch_taken(
        &mut self,
        node: u32,
        payload: &mut [u8; MAX_PAYLOAD],
    ) -> Option<Outgoing> {
        let p = self.person(node)?;
        let address = self.own_address(node);
        let identity = self.traffic.contacts.as_ref()?.identity[p as usize];
        let me = self.node_id(node);
        let now = self.now;
        let home = self.homes.as_ref()?.home(p).filter(|h| h.waiting)?.home;
        let to = Address {
            position: self.relay(home).config().node.position,
            node: self.node_id(home),
        };
        let homes = self.homes.as_mut().expect("homes");
        let h = homes.of[p as usize].as_mut().expect("homed");
        h.waiting = false;
        // A node with no place gives no address to answer at.
        let Some(address) = address else {
            homes.fetch_no_address += 1;
            return None;
        };
        // Later than any fetch before, as the app's clock is.
        let sent = (h.last_sent + 1).max((now.as_micros() / 1_000_000) as u32);
        h.last_sent = sent;
        // The newest of its kept rounds under which a reply came.
        let came = h
            .rounds
            .iter()
            .rev()
            .take(ROUNDS_TRIED)
            .find(|r| r.places != 0)
            .map_or(Came::NONE, |r| Came {
                round: r.sent,
                places: r.places,
            });
        let f = Fetch {
            sent,
            address,
            recipient: recipient(&identity, me),
            came,
            command: None,
        }
        .seal(&h.key, to.node, h.tag);
        payload[..f.len()].copy_from_slice(&f);
        h.rounds.push(Round {
            sent,
            at: now,
            items: None,
            got: 0,
            last: None,
            places: 0,
            again: 0,
        });
        let id = MsgId::of(to.position, to.node, &f);
        homes.ids.insert(id, (true, p));
        homes.wires.insert(id.wire(), true);
        Some(Outgoing {
            dst_pos: to.position,
            dst_id: to.node,
            len: f.len(),
            tag: crate::traffic::TRAFFIC.tag(),
        })
    }

    /// A message of `node`'s person given back: whether it was a fetch.
    /// Busy or with no neighbour it waits to go again, as the app offers
    /// a message again; for no way it ends.
    pub(crate) fn fetch_given_back(&mut self, node: u32, msg_id: MsgId, why: Why) -> bool {
        let Some(homes) = self.homes.as_mut() else {
            return false;
        };
        let Some(&(true, p)) = homes.ids.get(&msg_id) else {
            return false;
        };
        let h = homes.of[p as usize].as_mut().expect("homed");
        // The round never reached the home.
        h.rounds.pop();
        match why {
            Why::Busy | Why::NoNeighbour => h.waiting = true,
            Why::NoWay => homes.fetch_no_way += 1,
        }
        self.offer(node);
        true
    }

    /// A mailbox's reply the home handed its core: followed for airtime.
    pub(crate) fn reply_sent(&mut self, msg_id: MsgId) {
        if let Some(homes) = self.homes.as_mut() {
            homes.ids.insert(msg_id, (false, u32::MAX));
            homes.wires.insert(msg_id.wire(), false);
        }
    }

    /// A frame of a fetch or a reply, DATA by its ID or an ACK by the ID
    /// alone, went on the air for `air_us`.
    pub(crate) fn mail_frame(&mut self, msg: Option<MsgId>, wire: WireId, air_us: u64) {
        let Some(homes) = self.homes.as_mut() else {
            return;
        };
        let fetch = match msg {
            Some(id) => homes.ids.get(&id).map(|&(f, _)| f),
            None => homes.wires.get(&wire).copied(),
        };
        if let Some(f) = fetch {
            homes.air_us[usize::from(!f)] += air_us;
        }
    }

    /// The text in `payload`, delivered to `node`, kept in its ring: if it
    /// is to a person whose home `node` is, it is delivered, its first
    /// leg. Whether it was.
    pub(crate) fn kept_at_home(&mut self, node: u32, payload: &[u8]) -> bool {
        let Some(homes) = self.homes.as_ref() else {
            return false;
        };
        let Some(t) = crate::contacts::read(payload) else {
            return false;
        };
        let Some(o) = self.texts.records.get(t.tag as usize) else {
            return false;
        };
        let home = self.person(o.dst).and_then(|p| homes.home(p));
        if !o.to_home || home.is_none_or(|h| h.home != node) || o.fate == Fate::Delivered {
            return false;
        }
        let since = self.now.since(o.t).as_micros();
        let own = o.dst == node;
        let o = &mut self.texts.records[t.tag as usize];
        o.fate = Fate::Delivered;
        o.delivered_at = Some(self.now);
        self.metrics.app.delivered += 1;
        self.metrics.app.latencies_us.push(since);
        // At the person's own node: their phone reads it there at once.
        if own {
            o.fetched_at = Some(self.now);
            self.contact_text(t.tag, t.from);
        }
        true
    }

    /// A mailbox's reply reached `node`: its person's app opens it under
    /// their latest rounds, the summary for its count, an item under the
    /// round its check holds in as the text it carries, which they read
    /// once; its place then counts as come, read before or not. A reply
    /// under no round kept is dropped, and its item comes again.
    pub(crate) fn mail_reply(&mut self, node: u32, payload: &[u8]) {
        let Some(p) = self.person(node) else { return };
        let Some(h) = self.homes.as_ref().and_then(|m| m.home(p)) else {
            return;
        };
        let key = h.key;
        let rounds: Vec<(usize, u32)> = h
            .rounds
            .iter()
            .enumerate()
            .rev()
            .take(ROUNDS_TRIED)
            .map(|(i, r)| (i, r.sent))
            .collect();
        let now = self.now;
        if Form::of(payload) == Ok(Form::Summary) {
            for (i, sent) in rounds {
                if let Ok(s) = seal::open_summary(&key, sent, payload) {
                    let h = self.homed_mut(p);
                    h.rounds[i].items.get_or_insert(s.items);
                    return;
                }
            }
            return;
        }
        for (i, sent) in rounds {
            let mut out = [0u8; MAX_PAYLOAD];
            let Ok(n) = seal::open_item(&key, sent, payload, &mut out) else {
                continue;
            };
            let place = seal::place_of(payload).expect("an item's place");
            let h = self.homed_mut(p);
            h.rounds[i].got += 1;
            h.rounds[i].last = Some(now);
            h.rounds[i].places |= 1 << (place - 1);
            let Some(t) = crate::contacts::read(&out[..n]) else {
                return;
            };
            let Some(o) = self
                .texts
                .records
                .get_mut(t.tag as usize)
                .filter(|o| o.to_home && o.dst == node)
            else {
                return;
            };
            if o.fetched_at.is_some() {
                self.homed_mut(p).rounds[i].again += 1;
                return;
            }
            o.fetched_at = Some(now);
            self.contact_text(t.tag, t.from);
            return;
        }
    }

    fn homed_mut(&mut self, p: u32) -> &mut Homed {
        self.homes.as_mut().expect("homes").of[p as usize]
            .as_mut()
            .expect("homed")
    }

    /// Texts kept at a home that their person had not read by the end.
    pub(crate) fn kept_unread(&self) -> u64 {
        let unread = |o: &&crate::texts::OriginRecord| {
            o.to_home && o.fate == Fate::Delivered && o.fetched_at.is_none()
        };
        self.texts.records.iter().filter(unread).count() as u64
    }

    /// What the summary gives of the homes, if there are any.
    pub(crate) fn homes_summary(&self) -> Option<HomesSummary> {
        let homes = self.homes.as_ref()?;
        let homed = homes.of.iter().flatten();
        let mut s = HomesSummary {
            homed: homed.clone().count() as u64,
            no_home: homes.no_home,
            homes: self.app.mailboxes.iter().flatten().count() as u64,
            home_nodes: self.home_nodes_placed,
            distance_m: {
                let mut d: Vec<u64> = homes.distances.iter().map(|&m| (m * 10.0) as u64).collect();
                d.sort_unstable();
                let at = |q| crate::metrics::percentile(&d, q).unwrap_or(0) as f64 / 10.0;
                [at(50.0), at(90.0), at(100.0)]
            },
            kept: 0,
            fetched: 0,
            unfetched: 0,
            fetches: 0,
            answered: 0,
            fetch_no_way: homes.fetch_no_way,
            fetch_no_address: homes.fetch_no_address,
            items_said: 0,
            items_came: 0,
            items_lost: 0,
            items_again: 0,
            last_item_s: (None, None),
            airtime_s: homes.air_us.map(|us| us as f64 / 1e6),
        };
        for o in self.texts.records.iter().filter(|o| o.to_home) {
            if o.fate == Fate::Delivered {
                s.kept += 1;
                match o.fetched_at {
                    Some(_) => s.fetched += 1,
                    None => s.unfetched += 1,
                }
            }
        }
        let mut last: Vec<u64> = Vec::new();
        for r in homed.flat_map(|h| &h.rounds) {
            s.fetches += 1;
            s.items_came += u64::from(r.got);
            s.items_again += u64::from(r.again);
            if let Some(n) = r.items {
                s.answered += 1;
                s.items_said += u64::from(n);
                s.items_lost += u64::from(n).saturating_sub(u64::from(r.got));
            }
            if let Some(t) = r.last {
                last.push(t.since(r.at).as_micros());
            }
        }
        last.sort_unstable();
        let at = |q| crate::metrics::percentile(&last, q).map(|us| us as f64 / 1e6);
        s.last_item_s = (at(50.0), at(90.0));
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::TrafficSpec;
    use crate::testing::block;
    use crate::texts::{Fate, OriginRecord};
    /// A homed person's texts are kept at their home, which counts them
    /// delivered; their fetches, sealed by the app's code, are answered by
    /// the home's own mailbox, and the items read open to the texts, whose
    /// senders' addresses their person then learns.
    #[test]
    fn homes_keep_texts_and_answer_fetches() {
        let mut sc = block(5, 2400.0);
        sc.traffic.push(TrafficSpec::Contacts {
            per_person_per_hour: 6.0,
            contacts: 10,
            near: 7,
            near_m: 1000.0,
            reply_share: 0.5,
            reply_after_s: [20.0, 120.0],
            payload_min: 100,
            payload_max: 100,
            begin: crate::scenario::Begin::Stable,
            fresh_s: 600.0,
            card_after_s: 400.0,
            hold_rate: crate::scenario::HoldRate::Able,
        });
        sc.homes_of_people = crate::scenario::HomesOfPeople {
            share: 0.5,
            within_m: 300.0,
            fetch_every_s: 300.0,
            people_per_node: 0.0,
        };
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let h = sim.homes_summary().unwrap();
        assert!(h.homed > 20 && h.homes > 3, "{h:?}");
        // No home has more than its eight records.
        assert!(h.homed <= 8 * h.homes);
        assert!(h.kept > 50 && h.fetched > 20, "{h:?}");
        assert!(
            h.fetches > 50 && h.answered > 20 && h.items_came > 20,
            "{h:?}"
        );
        assert!(h.airtime_s[0] > 0.0 && h.airtime_s[1] > 0.0, "{h:?}");
        let to_home: Vec<&OriginRecord> = sim.texts.records.iter().filter(|o| o.to_home).collect();
        // A text read was kept first, and its person knows its sender's
        // address no earlier than the text.
        let c = sim.traffic.contacts.as_ref().unwrap();
        for o in to_home.iter().filter(|o| o.fetched_at.is_some()) {
            assert_eq!(o.fate, Fate::Delivered);
            assert!(o.delivered_at.unwrap() <= o.fetched_at.unwrap());
            let (p, q) = (sim.person_of[o.dst as usize], sim.person_of[o.src as usize]);
            assert!(c.known(p, q).is_some());
        }
        assert!(sim.summary().table().contains("fetches:"));
    }
}
