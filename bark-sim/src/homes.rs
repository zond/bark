//! People's homes (`[homes_of_people]`; spec "Mailbox";
//! `docs/simulator-realism-2026-12-09.md`, piece 3): a share of the people
//! have a fixed relay near them as their home, a node placed as a relay or
//! a person's node that relays all the time, which keeps the texts to
//! them in its ring and sends them on to where their last fetch said they
//! are.
//!
//! The home is the node's real mailbox (`bark_app_layer::mailbox`, `Home`
//! in `app.rs`), each person a record of it with their own mailbox key
//! and their recipient tag there. A fetch is sealed as the app seals one,
//! carries the address of the person's node then, goes through the
//! node's application slot as a person's message does, and the home
//! answers it by its own code; the person's node opens the summary and
//! the items as the app does. The app fetches by itself, by the rules of
//! spec "Mailbox", When the app fetches, and the person may fetch now and
//! then too. A text to a homed person counts in two legs: delivered when
//! the home's ring keeps it, and read when a reply carries it to its
//! person, who then learns its sender's address and may answer.
//!
//! What the simulator leaves out of the app's rules: its phone is always
//! linked to the person's own node, never to the home, and the app never
//! stops or starts again; so the rules on a link to the home and on a
//! start do not act.

use crate::links::Site;
use crate::rng::{Purpose, Stream};
use crate::sim::{secs, Ev, Sim};
use crate::texts::Fate;
use bark_app_layer::seal::{self, recipient, Came, Fetch, Form, MAX_REPLIES};
use bark_app_layer::Address;
use bark_link::phones::RECORDS;
use bark_node::app::Outgoing;
use bark_proto::geo::LocalPlane;
use bark_proto::node::{CARRY_RADIUS_M, OWNER_RADIUS_M};
use bark_proto::radio::CHANNELS;
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{Duration, Instant, MsgId, Why, WireId};
use std::collections::HashMap;

/// The app's wait before most of its reasons to fetch act: at a new
/// address, after time out of reach, for a missing place, before a fetch
/// with no reply is followed by another (spec "Mailbox", When the app
/// fetches, where each is a choice or the delivery TTL).
const APP_WAIT: Duration = Duration::from_secs(600);

/// The longest wait between fetches that get no reply: each wait doubles
/// from [`APP_WAIT`] up to it (spec "Mailbox", When the app fetches).
const LONGEST_RETRY: Duration = Duration::from_secs(3600);

/// The app fetches when nothing has come from the home for this long
/// (spec "Mailbox", When the app fetches).
const QUIET: Duration = Duration::from_secs(6 * 3600);

/// Places of a round that, once come, call for the next fetch, when any
/// of its items was new (spec "Mailbox", When the app fetches).
const PLACES_CALL: u32 = 24;

/// How far a relay's position moves before its address counts as another:
/// the carried radius less the allowance, so that the owner of the old
/// position still hands a message to the node (spec "Mailbox", When the
/// app fetches).
const RELAY_MOVED_M: f32 = CARRY_RADIUS_M - OWNER_RADIUS_M;

/// How often the simulated app looks at its node's status for its rules:
/// a bound on their delay, beside minutes of waits.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// A share of a roof listener's channel that a frame takes, as the heard
/// area at a roof of its sender's site, km² (`docs/capacity-2026-12-13.md`,
/// Heard area): a roof's, the street's, indoors.
fn roof_heard_km2(site: Site) -> f64 {
    match site {
        Site::Rooftop => 11.66,
        Site::Outdoor => 2.71,
        Site::Indoor => 0.120,
    }
}

/// Why a fetch was made (spec "Mailbox", When the app fetches).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    /// The person asked: Check now, or the button of the runs before.
    Person,
    /// Where the mail should go has not changed for [`APP_WAIT`] and
    /// differs from the last fetch's address.
    Address,
    /// In reach again after [`APP_WAIT`] or more out of it.
    Back,
    /// A place of the live round has not come [`APP_WAIT`] after it
    /// should have.
    Missing,
    /// [`PLACES_CALL`] of the live round's places have come.
    Places,
    /// Nothing came from the home for [`QUIET`].
    Quiet,
    /// The last fetch had no reply.
    NoReply,
}

impl Reason {
    const ALL: [Reason; 7] = [
        Reason::Person,
        Reason::Address,
        Reason::Back,
        Reason::Missing,
        Reason::Places,
        Reason::Quiet,
        Reason::NoReply,
    ];
}

/// A fetch sent, and what came back of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Round {
    sent: u32,
    /// Why it was made.
    why: Reason,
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

impl Round {
    fn answered(&self) -> bool {
        self.items.is_some() || self.got > 0
    }
}

/// What the app watches of its live round, the newest under which a reply
/// has come: when each place it has not had was first due, and which
/// have called for a fetch already, so that each calls once.
#[derive(Clone, Copy, Debug)]
struct Live {
    /// The round's place in [`Homed::rounds`].
    round: usize,
    /// When each place, from place 1, was first known to be due: a higher
    /// place came, or a summary that counts it.
    due: [Option<Instant>; MAX_REPLIES as usize],
    /// The places that called for a fetch, a bit each.
    called: u32,
    /// Any of its items was new to the app.
    new: bool,
    /// It has called for a fetch by its places' count.
    full: bool,
}

impl Live {
    fn of(round: usize) -> Live {
        Live {
            round,
            due: [None; MAX_REPLIES as usize],
            called: 0,
            new: false,
            full: false,
        }
    }
}

/// What the app keeps to fetch by itself (spec "Mailbox", When the app
/// fetches).
#[derive(Clone, Copy, Debug)]
struct Watch {
    /// Where the mail should go, and since when it has not changed.
    held: Option<(Address, Instant)>,
    /// Since when the node has been out of reach.
    out: Option<Instant>,
    /// Fetches made since the last that had a reply, for no reply.
    silent: u32,
    /// When something last came from the home, or the quiet last called.
    quiet_from: Instant,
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
    /// A fetch waits for their node to take it, and why: at most one; a
    /// reason meanwhile is dropped.
    pub waiting: Option<Reason>,
    /// The `sent` of their last fetch, and the address it named.
    last_sent: u32,
    asked: Option<Address>,
    /// Their fetches, oldest first.
    rounds: Vec<Round>,
    live: Option<Live>,
    watch: Watch,
}

impl Homed {
    /// The rounds a reply is tried under: the latest fetch's, and the live
    /// round (spec "Mailbox", When the app fetches).
    fn kept(&self) -> impl Iterator<Item = usize> + '_ {
        let latest = self.rounds.len().checked_sub(1);
        let live = self.live.map(|l| l.round).filter(|&l| Some(l) != latest);
        latest.into_iter().chain(live)
    }

    fn want(&mut self, why: Reason) {
        self.waiting.get_or_insert(why);
    }
}

/// The people's homes.
pub(crate) struct Homes {
    /// Per person, their home, if they have one.
    pub of: Vec<Option<Homed>>,
    /// Mean time between a person's own fetches, s; 0 for none.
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
    /// The replies the homes handed their cores: summaries, items.
    sent: [u64; 2],
    /// Fetches the nodes took over the run and after the settle time, by
    /// [`Reason`].
    fetches: [u64; Reason::ALL.len()],
    settled_fetches: [u64; Reason::ALL.len()],
    /// After the settle time, the airtime of the DATA and ACK frames of
    /// texts and of all else but mail, of fetches and of replies, each
    /// weighted by its sender's heard area at a roof, µs·km².
    roof: [f64; 4],
    /// The area the nodes stand in, km².
    area_km2: f64,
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
    /// Fetches the people's nodes took, those answered, those given back
    /// for no way, and those not made for want of an address.
    pub fetches: u64,
    pub answered: u64,
    pub fetch_no_way: u64,
    pub fetch_no_address: u64,
    /// Items the answered summaries said, and the items that came, those
    /// sent on among them; and of those that came, those whose text had
    /// come before, sent again as no fetch had confirmed them (spec
    /// "Mailbox", What came).
    pub items_said: u64,
    pub items_came: u64,
    pub items_again: u64,
    /// From the fetch's taking to its last item, of the rounds with
    /// items: median and 90th percentile, s.
    pub last_item_s: (Option<f64>, Option<f64>),
    /// Airtime of the fetches and of the replies, s, ACKs included.
    pub airtime_s: [f64; 2],
    /// The replies the homes sent, each counted once however far it
    /// went: summaries, items.
    pub replies_sent: [u64; 2],
    /// The mail read: of the texts begun to a home after the settle time,
    /// and an app wait or more before the end, to a person whose home is
    /// not their own node.
    pub mail: MailRead,
    /// The fetches taken after the settle time, by why they were made, in
    /// the order of [`Reason`]: the person, an address, back in reach, a
    /// missing place, the places' count, quiet, no reply; and for each
    /// homed person a day.
    pub settled_fetches: [u64; 7],
    pub fetches_a_day: f64,
    /// The heard load at a roof after the settle time, as a share of a
    /// channel's time, of texts and all other DATA and ACK frames, of
    /// fetches, of replies, and of notices and their ACKs
    /// (`docs/capacity-2026-12-13.md`, Heard load).
    pub roof_load: [f64; 4],
}

/// The mail read of the texts [`HomesSummary::mail`] counts.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct MailRead {
    /// The texts, those their home kept, and those their person read.
    pub texts: u64,
    pub kept: u64,
    pub read: u64,
    /// Of those read, read within a minute and within ten.
    pub within_1_min: u64,
    pub within_10_min: u64,
    /// From the text's sending to its reading: median and 90th percentile,
    /// s.
    pub wait_s: (Option<f64>, Option<f64>),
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
        if h.fetch_every_s < 0.0 || (!h.app && h.fetch_every_s == 0.0) {
            return Err("homes_of_people: fetch_every_s must be positive, or 0 with app".into());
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
            if home != self.people[p] {
                if h.fetch_every_s > 0.0 {
                    let first = secs(r.exponential(h.fetch_every_s));
                    self.push(Instant::ZERO + first, Ev::Fetch(p as u32));
                }
                if h.app {
                    // The apps look at different moments of the minute.
                    let first = LOOK_EVERY.as_micros() as f64 * (1.0 + r.uniform());
                    let at = Instant::ZERO + Duration::from_micros(first as u64);
                    self.push(at, Ev::AppLook(p as u32));
                }
            }
            of[p] = Some(Homed {
                home,
                key,
                tag,
                rng: r,
                waiting: None,
                last_sent: 0,
                asked: None,
                rounds: Vec::new(),
                live: None,
                watch: Watch {
                    held: None,
                    out: None,
                    silent: 0,
                    quiet_from: Instant::ZERO,
                },
            });
        }
        let (lo, hi) = (0..self.relays.len() as u32).fold(
            ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)),
            |(lo, hi), n| {
                let a = self.xy(n);
                (
                    (lo.0.min(a.x), lo.1.min(a.y)),
                    (hi.0.max(a.x), hi.1.max(a.y)),
                )
            },
        );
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
            sent: [0; 2],
            fetches: [0; Reason::ALL.len()],
            settled_fetches: [0; Reason::ALL.len()],
            roof: [0.0; 4],
            area_km2: ((hi.0 - lo.0) * (hi.1 - lo.1) / 1e6).max(f64::MIN_POSITIVE),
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

    /// Person `p` fetches, as when they ask: the fetch waits for their
    /// node to take it.
    pub(crate) fn fetch_due(&mut self, p: u32) {
        let node = self.people[p as usize];
        let homes = self.homes.as_mut().expect("homes");
        let every = homes.fetch_every_s;
        let h = homes.of[p as usize].as_mut().expect("homed");
        let next = secs(h.rng.exponential(every));
        h.want(Reason::Person);
        self.push(self.now + next, Ev::Fetch(p));
        self.offer(node);
    }

    /// Whether `node` is in reach, as its phone's Status shows it: it has
    /// an address and a live neighbour (spec "Mailbox", When the app
    /// fetches).
    fn in_reach(&self, node: u32) -> bool {
        let local = self.nodes[node as usize].clock.local(self.now);
        self.nodes[node as usize].alive
            && self.own_address(node).is_some()
            && self.relays[node as usize].neighbour_counts(local).heard > 0
    }

    /// Whether `node`'s address `a` differs from `b`, the address a fetch
    /// named, as where the mail should go: another node; for a sleepy
    /// node, another position; for a relay, a position moved more than
    /// [`RELAY_MOVED_M`] (spec "Mailbox", When the app fetches).
    fn differs(&self, node: u32, a: Address, b: Address) -> bool {
        match (a.node != b.node, self.relays[node as usize].sleepy()) {
            (true, _) => true,
            (false, true) => a.position != b.position,
            (false, false) => {
                LocalPlane::new(a.position).distance_m(a.position, b.position) > RELAY_MOVED_M
            }
        }
    }

    /// Person `p`'s app looks at its node's status, as it does at each
    /// change, and at its rounds, and fetches when a rule says to (spec
    /// "Mailbox", When the app fetches).
    pub(crate) fn app_look(&mut self, p: u32) {
        let node = self.people[p as usize];
        let now = self.now;
        let reach = self.in_reach(node);
        let at = self.own_address(node);
        let homes = self.homes.as_ref().expect("homes");
        let asked = homes.home(p).expect("homed").asked;
        let held = homes.home(p).expect("homed").watch.held;
        // Where the mail should go: each change starts the wait again.
        let held = match (at, held) {
            (Some(a), Some((b, t))) if !self.differs(node, a, b) => Some((b, t)),
            (Some(a), _) => Some((a, now)),
            (None, _) => None,
        };
        let rested = held.filter(|&(_, t)| now.since(t) >= APP_WAIT);
        let moved = match (rested, asked) {
            (Some((a, _)), Some(b)) => self.differs(node, a, b),
            (Some(_), None) => true,
            (None, _) => false,
        };
        let h = self.homes.as_mut().expect("homes").of[p as usize]
            .as_mut()
            .expect("homed");
        h.watch.held = held;
        if reach && moved {
            h.want(Reason::Address);
        }
        // Back in reach after long enough out of it.
        let w = &mut h.watch;
        match (reach, w.out) {
            (false, None) => w.out = Some(now),
            (true, Some(t)) => {
                w.out = None;
                if now.since(t) >= APP_WAIT {
                    h.want(Reason::Back);
                }
            }
            _ => {}
        }
        // The latest fetch had no reply: again, each wait twice the last.
        // A reason while a fetch waits is dropped, and counts no wait.
        let unanswered = h.rounds.last().filter(|r| !r.answered());
        if let Some(r) = unanswered.filter(|_| reach && h.waiting.is_none()) {
            let wait = APP_WAIT
                .as_micros()
                .saturating_mul(1 << h.watch.silent.min(8));
            if now.since(r.at).as_micros() >= wait.min(LONGEST_RETRY.as_micros()) {
                h.watch.silent += 1;
                h.want(Reason::NoReply);
            }
        }
        // Places of the live round missing for long enough call once, for
        // one fetch together.
        if let Some(l) = h.live.as_mut() {
            let places = h.rounds[l.round].places;
            let late = (0..MAX_REPLIES as usize)
                .filter(|&k| places & 1 << k == 0)
                .filter(|&k| l.due[k].is_some_and(|t| now.since(t) >= APP_WAIT))
                .fold(0u32, |b, k| b | 1 << k);
            if late & !l.called != 0 {
                l.called |= late;
                h.want(Reason::Missing);
            }
        }
        // Nothing from the home for long.
        if now.since(h.watch.quiet_from) >= QUIET {
            h.watch.quiet_from = now;
            h.want(Reason::Quiet);
        }
        self.push(now + LOOK_EVERY, Ev::AppLook(p));
        self.offer(node);
    }

    /// Whether `node`'s person has a fetch waiting.
    pub(crate) fn fetch_waits(&self, node: u32) -> bool {
        let Some(homes) = self.homes.as_ref() else {
            return false;
        };
        let p = self.person(node);
        p.and_then(|p| homes.home(p))
            .is_some_and(|h| h.waiting.is_some())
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
        let settled = now >= self.settle;
        let home = self
            .homes
            .as_ref()?
            .home(p)
            .filter(|h| h.waiting.is_some())?
            .home;
        let to = Address {
            position: self.relay(home).config().node.position,
            node: self.node_id(home),
        };
        let homes = self.homes.as_mut().expect("homes");
        let h = homes.of[p as usize].as_mut().expect("homed");
        let why = h.waiting.take().expect("waiting");
        // A node with no place gives no address to answer at.
        let Some(address) = address else {
            homes.fetch_no_address += 1;
            return None;
        };
        let reason = Reason::ALL.iter().position(|&r| r == why);
        let reason = reason.expect("a reason");
        homes.fetches[reason] += 1;
        if settled {
            homes.settled_fetches[reason] += 1;
        }
        // Later than any fetch before, as the app's clock is.
        let sent = (h.last_sent + 1).max((now.as_micros() / 1_000_000) as u32);
        h.last_sent = sent;
        h.asked = Some(address);
        // The live round, with the places of it that came.
        let came = h.live.map_or(Came::NONE, |l| Came {
            round: h.rounds[l.round].sent,
            places: h.rounds[l.round].places,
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
            why,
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
            notify: false,
            dst_pos: to.position,
            dst_id: to.node,
            len: f.len(),
            tag: crate::traffic::TRAFFIC.tag(),
        })
    }

    /// A message of `node`'s person given back: whether it was a fetch.
    /// Busy or with no neighbour, the fetch never left, and a new one
    /// waits to go, as the app offers a message again; for no way it
    /// stays the latest, and the rule on a fetch with no reply follows it.
    pub(crate) fn fetch_given_back(&mut self, node: u32, msg_id: MsgId, why: Why) -> bool {
        let Some(homes) = self.homes.as_mut() else {
            return false;
        };
        let Some(&(true, p)) = homes.ids.get(&msg_id) else {
            return false;
        };
        let h = homes.of[p as usize].as_mut().expect("homed");
        match why {
            Why::Busy | Why::NoNeighbour => {
                if let Some(r) = h.rounds.pop_if(|r| !r.answered()) {
                    h.want(r.why);
                }
            }
            Why::NoWay => homes.fetch_no_way += 1,
        }
        self.offer(node);
        true
    }

    /// A mailbox's reply the home handed its core: followed for airtime.
    pub(crate) fn reply_sent(&mut self, msg_id: MsgId, summary: bool) {
        if let Some(homes) = self.homes.as_mut() {
            homes.sent[usize::from(!summary)] += 1;
            homes.ids.insert(msg_id, (false, u32::MAX));
            homes.wires.insert(msg_id.wire(), false);
        }
    }

    /// A frame of `src`'s, DATA by its ID, or an ACK or a notice by the ID
    /// alone, went on the air for `air_us`: counted as a fetch's or a
    /// reply's, and after the settle time at a roof, as all others are, a
    /// notice and the ACK of one apart.
    pub(crate) fn mail_frame(&mut self, src: u32, msg: Option<MsgId>, wire: WireId, air_us: u64) {
        let roof = air_us as f64 * roof_heard_km2(self.site(src));
        let settled = self.now >= self.settle;
        let notice = msg.is_none() && self.is_notice(wire);
        let Some(homes) = self.homes.as_mut() else {
            return;
        };
        if notice {
            if settled {
                homes.roof[3] += roof;
            }
            return;
        }
        let fetch = match msg {
            Some(id) => homes.ids.get(&id).map(|&(f, _)| f),
            None => homes.wires.get(&wire).copied(),
        };
        if let Some(f) = fetch {
            homes.air_us[usize::from(!f)] += air_us;
        }
        if settled {
            homes.roof[fetch.map_or(0, |f| if f { 1 } else { 2 })] += roof;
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
    /// the rounds it keeps, the summary for its count, an item under the
    /// round its check holds in as the text it carries, which they read
    /// once; its place then counts as come, read before or not, and the
    /// round is live if it is the newest a reply came under. A reply
    /// under no round kept is dropped, and its item comes again.
    pub(crate) fn mail_reply(&mut self, node: u32, payload: &[u8]) {
        let Some(p) = self.person(node) else { return };
        let Some(h) = self.homes.as_ref().and_then(|m| m.home(p)) else {
            return;
        };
        let key = h.key;
        let rounds: Vec<(usize, u32)> = h.kept().map(|i| (i, h.rounds[i].sent)).collect();
        let now = self.now;
        if Form::of(payload) == Ok(Form::Summary) {
            for (i, sent) in rounds {
                if let Ok(s) = seal::open_summary(&key, sent, payload) {
                    let h = self.homed_mut(p);
                    h.rounds[i].items.get_or_insert(s.items);
                    Self::came_under(h, i, now, s.items);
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
            let r = &mut h.rounds[i];
            r.got += 1;
            r.last = Some(now);
            r.places |= 1 << (place - 1);
            let places = r.places;
            Self::came_under(h, i, now, place - 1);
            let text = crate::contacts::read(&out[..n]);
            let o = text.and_then(|t| {
                self.texts
                    .records
                    .get_mut(t.tag as usize)
                    .filter(|o| o.to_home && o.dst == node)
                    .map(|o| (t, o))
            });
            let new = match o {
                Some((_, o)) if o.fetched_at.is_some() => {
                    self.homed_mut(p).rounds[i].again += 1;
                    false
                }
                Some((t, o)) => {
                    o.fetched_at = Some(now);
                    self.contact_text(t.tag, t.from);
                    true
                }
                None => false,
            };
            // Enough of the live round came: the next fetch is called for,
            // once.
            let h = self.homed_mut(p);
            if let Some(l) = h.live.as_mut().filter(|l| l.round == i) {
                l.new |= new;
                if l.new && !l.full && places.count_ones() >= PLACES_CALL {
                    l.full = true;
                    h.want(Reason::Places);
                    self.offer(node);
                }
            }
            return;
        }
    }

    /// A reply came under round `i` of `h`, which shows its places up to
    /// `due` due: something came from the home; a reply to the latest
    /// fetch ends a run with no reply; and the round is the live round if
    /// it is the newest a reply came under.
    fn came_under(h: &mut Homed, i: usize, now: Instant, due: u8) {
        h.watch.quiet_from = now;
        if i + 1 == h.rounds.len() {
            h.watch.silent = 0;
        }
        if h.live.is_none_or(|l| l.round < i) {
            h.live = Some(Live::of(i));
        }
        let l = h.live.as_mut().expect("live");
        debug_assert_eq!(l.round, i, "a reply under the latest round or the live");
        for t in &mut l.due[..usize::from(due)] {
            t.get_or_insert(now);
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

    /// The mail read of the texts begun to a home after the settle time
    /// and an app wait or more before the end, to people whose home is not
    /// their own node.
    fn mail_read(&self, homes: &Homes) -> MailRead {
        let mut m = MailRead::default();
        let mut waits: Vec<u64> = Vec::new();
        for o in self.texts.records.iter().filter(|o| o.to_home) {
            let own = self
                .person(o.dst)
                .and_then(|p| homes.home(p))
                .is_some_and(|h| h.home == o.dst);
            if own || o.t < self.settle || self.now.since(o.t) < APP_WAIT {
                continue;
            }
            m.texts += 1;
            m.kept += u64::from(o.fate == Fate::Delivered);
            if let Some(f) = o.fetched_at {
                let wait = f.since(o.t);
                m.read += 1;
                m.within_1_min += u64::from(wait <= Duration::from_secs(60));
                m.within_10_min += u64::from(wait <= APP_WAIT);
                waits.push(wait.as_micros());
            }
        }
        waits.sort_unstable();
        let at = |q| crate::metrics::percentile(&waits, q).map(|us| us as f64 / 1e6);
        m.wait_s = (at(50.0), at(90.0));
        m
    }

    /// What the summary gives of the homes, if there are any.
    pub(crate) fn homes_summary(&self) -> Option<HomesSummary> {
        let homes = self.homes.as_ref()?;
        let homed = homes.of.iter().flatten();
        let settled_s = self.now.since(self.settle).as_micros() as f64 / 1e6;
        let share = |us_km2: f64| {
            us_km2 / 1e6 / (homes.area_km2 * f64::from(CHANNELS) * settled_s.max(f64::MIN_POSITIVE))
        };
        let homed_n = homed.clone().count() as u64;
        let mut s = HomesSummary {
            homed: homed_n,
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
            items_again: 0,
            last_item_s: (None, None),
            airtime_s: homes.air_us.map(|us| us as f64 / 1e6),
            replies_sent: homes.sent,
            mail: self.mail_read(homes),
            settled_fetches: homes.settled_fetches,
            fetches_a_day: homes.settled_fetches.iter().sum::<u64>() as f64
                / homed_n.max(1) as f64
                / settled_s.max(f64::MIN_POSITIVE)
                * 86_400.0,
            roof_load: homes.roof.map(share),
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
            s.answered += u64::from(r.answered());
            s.items_said += r.items.map_or(0, u64::from);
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
    use crate::testing::{block, file};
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
            app: false,
            people_per_node: 0.0,
            ..Default::default()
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

    /// The app fetches by itself, first once its node has held an address
    /// for the app's wait, and the home sends on what arrives after: items
    /// come that no summary counted, most texts to a home are read, and
    /// within minutes, without the person asking.
    #[test]
    fn the_app_fetches_by_itself_and_the_home_sends_on() {
        let mut sc = block(5, 3600.0);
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
            fresh_s: 60.0,
            card_after_s: 400.0,
            hold_rate: crate::scenario::HoldRate::Able,
        });
        sc.homes_of_people = crate::scenario::HomesOfPeople {
            share: 0.5,
            within_m: 300.0,
            fetch_every_s: 0.0,
            app: true,
            people_per_node: 0.0,
            ..Default::default()
        };
        sc.settle_s = 1200.0;
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let h = sim.homes_summary().unwrap();
        // No person asks; the app fetches by itself, after the settle
        // time too. Most fetches for a new address come as people take
        // their first anchors, before it: the address has held for the
        // app's wait.
        let [person, by_itself @ ..] = h.settled_fetches;
        assert_eq!(person, 0, "{h:?}");
        assert!(h.fetches > 20 && by_itself.iter().sum::<u64>() > 0, "{h:?}");
        let [person, address, ..] = sim.homes.as_ref().unwrap().fetches;
        assert_eq!(person, 0, "{h:?}");
        assert!(address > 0, "no fetch for a new address: {h:?}");
        assert!(h.items_came > h.items_said, "sent on: {h:?}");
        let m = &h.mail;
        assert!(m.texts > 50, "{m:?}");
        assert!(m.read * 10 > m.texts * 8, "{m:?}");
        assert!(m.within_10_min * 10 > m.texts * 6, "{m:?}");
        assert!(h.roof_load[2] > 0.0 && h.roof_load[3] > 0.0, "{h:?}");
        assert!(sim.summary().table().contains("mail read"));
    }

    /// A person whose home is their own node, a relay left at home, reads
    /// what it keeps for them at once, as their phone reads its node's inbox.
    #[test]
    fn a_person_homed_at_their_own_node_reads_its_texts() {
        let sc = file("district.toml");
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let homes = sim.homes.as_ref().unwrap();
        let own: Vec<u32> = (0..sim.people.len() as u32)
            .filter(|&p| {
                homes
                    .home(p)
                    .is_some_and(|h| h.home == sim.people[p as usize])
            })
            .collect();
        let kept: Vec<_> = sim
            .texts
            .records
            .iter()
            .filter(|o| o.to_home && o.fate == Fate::Delivered)
            .filter(|o| sim.person(o.dst).is_some_and(|p| own.contains(&p)))
            .collect();
        let read = kept.iter().filter(|o| o.fetched_at.is_some()).count();
        assert!(!own.is_empty());
        assert_eq!(
            read,
            kept.len(),
            "{} people homed at their own node; {} texts kept there, {read} read",
            own.len(),
            kept.len()
        );
    }
}
