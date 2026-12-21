//! People and their contacts (`TrafficSpec::Contacts`;
//! `docs/simulator-realism-2026-12-09.md`, piece 2): whom each person
//! writes to, the replies, and what each knows of each contact's address.
//!
//! A sender learns an address only as the specification lets it
//! (spec "Addresses"): from the card both hold from the moment the later of
//! the two was first anchored, and from the address each text of the
//! contact carries (phone-link.md, "The payload"). The simulator never
//! hands a sender a destination's address as it is now.
//!
//! A text is laid out as a boxed payload: its format byte, the recipient
//! tag, `siv`, and the plaintext's header with the sender's address, then
//! a text record to its length. The node runs nothing that opens a box,
//! so it is not encrypted: the first four bytes of `siv`, a hash, carry
//! the simulator's tag of the text, by which its phone, which would try
//! each contact's keys, knows it.

use crate::geo::{Grid, Xy};
use crate::ids::key;
use crate::rng::{Purpose, Stream};
use crate::sim::{secs, Ev, Sim};
use crate::traffic::Written;
use bark_app_layer::seal::{recipient, Form, BOX_OVERHEAD, HEAD_LEN};
use bark_app_layer::{Address, Identity};
use bark_proto::{Duration, Instant};

/// Bytes of the plaintext's header with an address: flags, `sent`, the
/// address (phone-link.md, "The payload").
const HEADER_LEN: usize = 1 + 4 + Address::LEN;
/// The flag of the header that an address follows.
const ADDRESS_FOLLOWS: u8 = 1;
/// The flag that the sender's identity is the greater of the two.
const SENDER_GREATER: u8 = 2;
/// A text record of UTF-8, which runs to the end.
const TEXT_RECORD: u8 = 1;
/// The shortest text: its head, a header with an address and an empty
/// text record.
pub(crate) const MIN_TEXT: usize = BOX_OVERHEAD + HEADER_LEN + 1;

/// What a person knows of a contact's address, and from when it was the
/// contact's: when the text carrying it was written or the card shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Known {
    pub address: Address,
    pub at: Instant,
    /// Learnt from the card, not a text.
    pub card: bool,
}

/// The people's contacts and what they know of them, by person index.
pub(crate) struct Contacts {
    /// The scenario's texts per person and hour, replies included.
    pub rate: f64,
    /// Mean gap between a person's turns to begin a text, seconds.
    pub begin_gap_s: f64,
    /// The chance a delivered text is answered, and the delay's bounds,
    /// seconds.
    pub reply_share: f64,
    pub reply_after_s: [f64; 2],
    pub payload: [u8; 2],
    /// Each person's contacts, as person indices.
    pub of: Vec<Vec<u32>>,
    /// What each person knows of each contact's address, as `of`.
    known: Vec<Vec<Option<Known>>>,
    /// Each person's card, once made (`Sim::card_due`).
    pub cards: Vec<Option<OwnCard>>,
    /// Per person, what their node's address hangs on, the anchor or
    /// being a relay, and since when it has without a break.
    pub steady: Vec<(Option<u64>, Instant)>,
    /// How long that must hold before a card is made, seconds.
    pub card_after_s: f64,
    /// Each person's identity, for recipient tags (phone-link.md, "The
    /// payload"): drawn, as no box is opened.
    pub identity: Vec<Identity>,
    /// Each person's replies: whether and when.
    pub reply_rng: Vec<Stream>,
    /// Per person and contact, as `of`: the contact's card, once seen,
    /// with its node's address if the card says the node is a fixed
    /// relay (a relay not carried when the card was made).
    card: Vec<Vec<Option<Card>>>,
    /// Whom a person may begin a text to (`Begin`), and how long a
    /// text's address is used for a reply, seconds.
    pub begin: crate::scenario::Begin,
    pub fresh_s: f64,
    /// Texts drawn to a contact with no stable address and drawn again
    /// to another; texts a person did not begin, having no contact to
    /// begin to; replies not sent for want of an address.
    pub not_begun_unstable: u64,
    pub begun_nothing: u64,
    pub replies_unaddressed: u64,
    /// Whose rate is held (`HoldRate`), and the turns passed to another
    /// person under `"all"`.
    pub hold_rate: crate::scenario::HoldRate,
    pub turns_passed: u64,
    /// Texts to contacts written so far, and of them replies: the share
    /// of replies in the rate.
    pub texts_so_far: u64,
    pub replies_so_far: u64,
}

/// A person's own card as made: their node's address, and that address
/// again if the node is a fixed relay, and when.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OwnCard {
    pub address: Option<Address>,
    pub fixed: Option<Address>,
    pub at: Instant,
}

/// A contact's card as a person holds it: its node's address if the card
/// says the node is a fixed relay, and when it was seen.
#[derive(Clone, Copy, Debug)]
struct Card {
    fixed: Option<Address>,
    at: Instant,
}

/// A text as its receiver reads it: the simulator's tag and the address
/// it carries, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    pub tag: u32,
    pub from: Option<Address>,
}

impl Contacts {
    /// The contacts of the people at `xy`, drawn once from `seed`: up to
    /// `near` among those within `near_m`, then others anywhere to
    /// `count` in all, each with room for another; being a contact is
    /// mutual, so a person drawn by others may have fewer of their own
    /// draws, and none has more than `count`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        xy: &[Xy],
        count: u32,
        near: u32,
        near_m: f64,
        seed: u64,
        begin_gap_s: f64,
        reply_share: f64,
        reply_after_s: [f64; 2],
        payload: [u8; 2],
    ) -> Contacts {
        let n = xy.len();
        let mut of: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut near_of = vec![0u32; n];
        let mut r = Stream::new(seed, Purpose::Contacts, 0);
        let grid = (n > 0).then(|| Grid::new(xy, near_m.max(1.0)));
        let room = |of: &Vec<Vec<u32>>, q: usize| (of[q].len() as u32) < count;
        let link = |of: &mut Vec<Vec<u32>>, near_of: &mut Vec<u32>, p: usize, q: usize| {
            of[p].push(q as u32);
            of[q].push(p as u32);
            if xy[p].dist(xy[q]) <= near_m {
                near_of[p] += 1;
                near_of[q] += 1;
            }
        };
        let mut cands = Vec::new();
        for p in 0..n {
            if near_of[p] < near && room(&of, p) {
                cands.clear();
                grid.as_ref().expect("people").within(xy[p], near_m, |q| {
                    let q = q as usize;
                    if q != p && xy[p].dist(xy[q]) <= near_m {
                        cands.push(q);
                    }
                });
                cands.sort_unstable();
                cands.retain(|&q| room(&of, q) && !of[p].contains(&(q as u32)));
                while near_of[p] < near && room(&of, p) && !cands.is_empty() {
                    let k = r.range(0, cands.len() as u64 - 1) as usize;
                    let q = cands.swap_remove(k);
                    if room(&of, q) {
                        link(&mut of, &mut near_of, p, q);
                    }
                }
            }
            // Anywhere: a bounded number of tries, as the last people
            // drawn find most others full.
            let mut tries = 0;
            while room(&of, p) && tries < 64 * count {
                tries += 1;
                let q = r.range(0, n as u64 - 1) as usize;
                if q != p && room(&of, q) && !of[p].contains(&(q as u32)) {
                    link(&mut of, &mut near_of, p, q);
                }
            }
        }
        let known = of.iter().map(|c| vec![None; c.len()]).collect();
        let card = of.iter().map(|c| vec![None; c.len()]).collect();
        let identity = (0..n)
            .map(|i| {
                let mut s = Stream::new(seed, Purpose::Identity, i as u64);
                let mut k = [0u8; 32];
                for c in k.chunks_mut(8) {
                    c.copy_from_slice(&s.next_u64().to_le_bytes());
                }
                Identity(k)
            })
            .collect();
        Contacts {
            rate: 3600.0 / begin_gap_s,
            begin_gap_s,
            reply_share,
            reply_after_s,
            payload,
            of,
            known,
            card,
            begin: crate::scenario::Begin::Stable,
            fresh_s: 600.0,
            not_begun_unstable: 0,
            begun_nothing: 0,
            replies_unaddressed: 0,
            hold_rate: crate::scenario::HoldRate::Able,
            turns_passed: 0,
            texts_so_far: 0,
            replies_so_far: 0,
            cards: vec![None; n],
            steady: vec![(None, Instant::ZERO); n],
            card_after_s: 400.0,
            identity,
            reply_rng: (0..n)
                .map(|i| Stream::new(seed, Purpose::Replies, i as u64))
                .collect(),
        }
    }

    /// The place of `q` among `p`'s contacts.
    fn slot(&self, p: u32, q: u32) -> Option<usize> {
        self.of[p as usize].iter().position(|&c| c == q)
    }

    /// What `p` knows of contact `q`'s address.
    pub fn known(&self, p: u32, q: u32) -> Option<Known> {
        self.known[p as usize][self.slot(p, q)?]
    }

    /// `p` learns `address`, `q`'s from `at`, unless it knows a later one.
    /// Returns whether `q` is `p`'s contact.
    pub fn learn(&mut self, p: u32, q: u32, address: Address, at: Instant, card: bool) -> bool {
        let Some(k) = self.slot(p, q) else {
            return false;
        };
        let slot = &mut self.known[p as usize][k];
        if slot.is_none_or(|s| s.at <= at) {
            *slot = Some(Known { address, at, card });
        }
        true
    }

    /// `p` sees, at `at`, `q`'s card, which gives `fixed`, the address of
    /// `q`'s node if it is a fixed relay.
    pub fn see_card(&mut self, p: u32, q: u32, fixed: Option<Address>, at: Instant) {
        if let Some(k) = self.slot(p, q) {
            self.card[p as usize][k] = Some(Card { fixed, at });
        }
    }

    /// Whether `p` has seen the card of its `k`th contact.
    pub fn has_card(&self, p: u32, k: usize) -> bool {
        self.card[p as usize][k].is_some()
    }

    /// The stable address `p` knows for its `k`th contact, whose home is
    /// `home` if they have one, and since when it knows it: on the card,
    /// the home, else the node if it is a fixed relay. `Err` if `p` has
    /// the card and it gives no stable address, `Ok(None)` if `p` has not
    /// seen it.
    pub fn stable(&self, p: u32, k: usize, home: Option<Address>) -> Result<Option<Known>, ()> {
        match self.card[p as usize][k] {
            None => Ok(None),
            Some(Card { fixed, at }) => match home.or(fixed) {
                Some(address) => Ok(Some(Known {
                    address,
                    at,
                    card: true,
                })),
                None => Err(()),
            },
        }
    }

    /// The flags of a text from `p` to `q`, and its recipient tag at the
    /// node `to`.
    pub fn head(&self, p: u32, q: u32, to: bark_proto::NodeId) -> (u8, u8) {
        let greater = self.identity[p as usize].0 > self.identity[q as usize].0;
        let tag = recipient(&self.identity[q as usize], to);
        (if greater { SENDER_GREATER } else { 0 }, tag)
    }
}

/// Write a text of `len` bytes into `out`: tag `tag` of the simulator,
/// recipient tag `recipient`, the header's flags `flags`, `sent`, and the
/// sender's address if it has one.
pub(crate) fn write(
    out: &mut [u8],
    len: usize,
    tag: u32,
    recipient: u8,
    flags: u8,
    sent: u32,
    from: Option<Address>,
) {
    debug_assert!(len >= MIN_TEXT);
    out[..len].fill(0);
    out[0] = Form::Boxed.format();
    out[1] = recipient;
    out[HEAD_LEN..HEAD_LEN + 4].copy_from_slice(&tag.to_le_bytes());
    let h = BOX_OVERHEAD;
    out[h] = flags | if from.is_some() { ADDRESS_FOLLOWS } else { 0 };
    out[h + 1..h + 5].copy_from_slice(&sent.to_be_bytes());
    let mut at = h + 5;
    if let Some(a) = from {
        out[at..at + Address::LEN].copy_from_slice(&a.encode());
        at += Address::LEN;
    }
    out[at] = TEXT_RECORD;
}

/// The text `payload`, if it is laid out as [`write`] lays one out.
pub(crate) fn read(payload: &[u8]) -> Option<Read> {
    if payload.len() < MIN_TEXT || Form::of(payload) != Ok(Form::Boxed) {
        return None;
    }
    let t = &payload[HEAD_LEN..HEAD_LEN + 4];
    let tag = u32::from_le_bytes([t[0], t[1], t[2], t[3]]);
    let h = BOX_OVERHEAD;
    let from = match payload[h] & ADDRESS_FOLLOWS {
        0 => None,
        _ => Address::decode(&payload[h + 5..]).ok(),
    };
    Some(Read { tag, from })
}

/// Whether the turns of people who can begin to nobody pass to others.
fn c_hold_all(sim: &Sim) -> bool {
    sim.traffic
        .contacts
        .as_ref()
        .is_some_and(|c| c.hold_rate == crate::scenario::HoldRate::All)
}

/// How long a place a contact was last known at is taken as where they
/// are: `bark-app` `contacts.dart` `Contact.fresh`, a minute, in which a
/// person on foot moves about 90 m (roadmap D162).
const FRESH_PLACE: Duration = Duration::from_secs(60);

/// Where a person writes to a contact ([`Sim::way_to`]).
#[derive(Clone, Copy)]
struct To {
    known: crate::contacts::Known,
    to_home: bool,
}

impl To {
    fn written(self, reply: bool) -> Written {
        Written {
            known: Some(self.known),
            to_home: self.to_home,
            reply,
        }
    }
}

/// Why a person cannot write to a contact now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotTo {
    /// They know no address for them yet.
    Unknown,
    /// Under `begin = "stable"`, the card gives no stable address.
    Unstable,
}
impl Sim {
    /// Person `n` begins a text, to one of their contacts.
    pub(crate) fn contacts_arrival(&mut self, n: u32) {
        let p = self.person_of[n as usize];
        let c = self.traffic.contacts.as_ref().expect("contacts");
        let (gap, [min, max]) = (c.begin_gap_s, c.payload);
        let r = &mut self.traffic.streams[p as usize];
        let len = r.range(min as u64, max as u64) as u8;
        let next = secs(r.exponential(gap));
        // Replies take their share of the rate: a turn, at the whole rate,
        // begins a text unless a draw from the person's stream falls under
        // the share of replies among the texts written in the run so far,
        // counted as they are written, in the order of the events: so the
        // texts begun are the rate times one less that share, and a run is
        // still a function of its seed.
        let share = c.replies_so_far as f64 / c.texts_so_far.max(1) as f64;
        if r.chance(share) {
            self.push(self.now + next, Ev::Poisson(n));
            return;
        }
        if !self.begin(p, len, true) && c_hold_all(self) {
            // The turn passes to another person who can begin, drawn at
            // random: with a share `a` of the people able, eight draws all
            // fail with the chance (1 - a)^8, under 0.1% for a third or
            // more.
            for _ in 0..8 {
                let r = &mut self.traffic.streams[p as usize];
                let other = r.range(0, self.people.len() as u64 - 1) as u32;
                if self.begin(other, len, false) {
                    self.traffic
                        .contacts
                        .as_mut()
                        .expect("contacts")
                        .turns_passed += 1;
                    break;
                }
            }
        }
        self.push(self.now + next, Ev::Poisson(n));
    }

    /// Person `p` begins a text of `len` bytes to a contact drawn
    /// uniformly; one they may not write to by their `begin` is drawn
    /// again among those they may, and counted; with none, nothing is
    /// begun.
    /// Whether a text was begun; `count` counts the draws that fail, for
    /// the person's own turn.
    fn begin(&mut self, p: u32, len: u8, count: bool) -> bool {
        let c = self.traffic.contacts.as_ref().expect("contacts");
        let of = c.of[p as usize].clone();
        if of.is_empty() {
            return false;
        }
        let ways: Vec<Result<To, NotTo>> = of.iter().map(|&q| self.way_to(p, q, None)).collect();
        let r = &mut self.traffic.streams[p as usize];
        let k = r.range(0, of.len() as u64 - 1) as usize;
        let c = self.traffic.contacts.as_mut().expect("contacts");
        let pick = match ways[k] {
            Ok(to) => Some((k, to)),
            Err(why) => {
                if count && why == NotTo::Unstable {
                    c.not_begun_unstable += 1;
                }
                let with: Vec<usize> = (0..of.len()).filter(|&j| ways[j].is_ok()).collect();
                (!with.is_empty()).then(|| {
                    let j = with[r.range(0, with.len() as u64 - 1) as usize];
                    (j, ways[j].expect("a way"))
                })
            }
        };
        let Some((k, to)) = pick else {
            c.begun_nothing += u64::from(count);
            return false;
        };
        let (src, dst) = (self.people[p as usize], self.people[of[k] as usize]);
        self.originate_to(src, dst, len, to.known.address, to.written(false));
        true
    }

    /// Where person `p` writes to contact `q` now, by the run's `begin`,
    /// and for a reply the address the text answered carried and when it
    /// was written. Under every rule a place under a minute old is used
    /// (`FRESH_PLACE`).
    ///
    /// - `"stable"`: a reply to the address its text carried while that
    ///   text is under `fresh_s` old; else the home, or the node the card
    ///   says is a fixed relay.
    /// - `"app"`, as `bark-app` `contacts.dart` `towards` and `unasked`
    ///   (roadmap D162): with no place known, the home; with no home, the
    ///   place whatever its age; the place if it is the home or fresh;
    ///   else the home, which the app offers beside the place and takes
    ///   for anything not asked.
    /// - `"any"`: the home, else the place.
    ///
    /// The home is known from the card, the place from the card or the
    /// latest text, timed from when it was written.
    fn way_to(
        &self,
        p: u32,
        q: u32,
        reply: Option<(Option<Address>, Instant)>,
    ) -> Result<To, NotTo> {
        let c = self.traffic.contacts.as_ref().expect("contacts");
        let k = c.of[p as usize]
            .iter()
            .position(|&x| x == q)
            .ok_or(NotTo::Unknown)?;
        let home = self.home_address(q).filter(|_| c.has_card(p, k));
        let place = c.known(p, q);
        let fresh = place.filter(|k| self.now.since(k.at) < FRESH_PLACE);
        let at_home = |known: crate::contacts::Known| To {
            known: crate::contacts::Known {
                address: home.expect("a home"),
                ..known
            },
            to_home: true,
        };
        let there = |known: crate::contacts::Known| To {
            to_home: home == Some(known.address),
            known,
        };
        if let Some(f) = fresh {
            return Ok(there(f));
        }
        match c.begin {
            crate::scenario::Begin::Any => match (home, place) {
                (Some(_), Some(k)) => Ok(at_home(k)),
                (_, Some(k)) => Ok(there(k)),
                _ => Err(NotTo::Unknown),
            },
            crate::scenario::Begin::App => match (home, place) {
                (_, None) => Err(NotTo::Unknown),
                (None, Some(k)) => Ok(there(k)),
                (Some(_), Some(k)) => Ok(at_home(k)),
            },
            crate::scenario::Begin::Stable => {
                if let Some((Some(a), sent)) = reply {
                    if self.now.since(sent) <= secs(c.fresh_s) {
                        let known = crate::contacts::Known {
                            address: a,
                            at: sent,
                            card: false,
                        };
                        return Ok(there(known));
                    }
                }
                match c.stable(p, k, self.home_address(q)) {
                    Ok(Some(known)) => Ok(there(known)),
                    Ok(None) => Err(NotTo::Unknown),
                    Err(()) => Err(NotTo::Unstable),
                }
            }
        }
    }

    /// The person at `src` answers the text `tag`, where their `begin`
    /// says ([`Sim::way_to`]); with nowhere, not at all, counted.
    pub(crate) fn reply(&mut self, src: u32, tag: u32) {
        let o = &self.texts.records[tag as usize];
        let (dst, carried, sent) = (o.src, o.carried, o.t);
        let (p, q) = (self.person_of[src as usize], self.person_of[dst as usize]);
        let c = self.traffic.contacts.as_mut().expect("contacts");
        let [min, max] = c.payload;
        let len = c.reply_rng[p as usize].range(min as u64, max as u64) as u8;
        match self.way_to(p, q, Some((carried, sent))) {
            Ok(to) => self.originate_to(src, dst, len, to.known.address, to.written(true)),
            Err(_) => {
                self.traffic
                    .contacts
                    .as_mut()
                    .expect("contacts")
                    .replies_unaddressed += 1
            }
        }
    }

    /// The text `tag`, which carried `from`, reached its destination's
    /// person: they learn its sender's address, and may answer it.
    pub(crate) fn contact_text(&mut self, tag: u32, from: Option<Address>) {
        let o = &self.texts.records[tag as usize];
        let (src, dst, at) = (o.src, o.dst, o.t);
        let (p, q) = (self.person_of[dst as usize], self.person_of[src as usize]);
        let now = self.now;
        if self.traffic.contacts.is_none() || p == u32::MAX || q == u32::MAX {
            return;
        }
        self.texts.records[tag as usize].carried = from;
        let c = self.traffic.contacts.as_mut().expect("contacts");
        let contact = match from {
            Some(a) => c.learn(p, q, a, at, false),
            None => c.of[p as usize].contains(&q),
        };
        let r = &mut c.reply_rng[p as usize];
        if contact && r.chance(c.reply_share) {
            let [lo, hi] = c.reply_after_s;
            let after = lo + r.uniform() * (hi - lo);
            self.push(now + secs(after), Ev::Reply(dst, tag));
        }
    }

    /// Person `node` makes their card once their node's address has held
    /// for `card_after_s` without a break, anchored to one anchor or a
    /// relay, and the run has settled: people swap cards at some ordinary
    /// time, not at a node's first, provisional choice. It carries the
    /// address then, and that address as fixed if the node is a fixed
    /// relay. Each contact who has made theirs and the person then hold
    /// each other's cards.
    pub(crate) fn card_due(&mut self, node: u32) {
        let Some(p) = self.person(node) else { return };
        let Some(c) = self.traffic.contacts.as_ref() else {
            return;
        };
        // Its role is known once it has been told its power.
        if c.cards[p as usize].is_some() || !self.nodes[node as usize].power.told {
            return;
        }
        let core = &self.relays[node as usize];
        let on = match core.sleepy() {
            true => core.anchor().map(|a| key(a.id)),
            false => Some(u64::MAX),
        };
        let now = self.now;
        let after = secs(c.card_after_s);
        let settle = self.settle;
        let c = self.traffic.contacts.as_mut().expect("contacts");
        let steady = &mut c.steady[p as usize];
        if steady.0 != on {
            *steady = (on, now);
        }
        if on.is_none() || now < steady.1 + after || now < settle {
            return;
        }
        let mine = crate::contacts::OwnCard {
            address: self.own_address(node),
            fixed: self.fixed_address(node),
            at: now,
        };
        let c = self.traffic.contacts.as_mut().expect("contacts");
        c.cards[p as usize] = Some(mine);
        let theirs: Vec<(u32, crate::contacts::OwnCard)> = c.of[p as usize]
            .iter()
            .filter_map(|&q| Some((q, c.cards[q as usize]?)))
            .collect();
        for (q, card) in theirs {
            if let Some(a) = card.address {
                c.learn(p, q, a, card.at, true);
            }
            c.see_card(p, q, card.fixed, card.at);
            if let Some(m) = mine.address {
                c.learn(q, p, m, now, true);
            }
            c.see_card(q, p, mine.fixed, now);
        }
    }

    /// The address of `node` if a card made now says it is a fixed relay:
    /// its status says it is neither sleepy nor carried.
    pub(crate) fn fixed_address(&self, node: u32) -> Option<Address> {
        let core = &self.relays[node as usize];
        (!core.sleepy() && !core.carried())
            .then(|| self.own_address(node))
            .flatten()
    }

    /// Whom people began texts to and answered, with contacts.
    pub(crate) fn contacts_summary(&self) -> Option<crate::summary::ContactsSummary> {
        let c = self.traffic.contacts.as_ref()?;
        let to = self
            .texts
            .records
            .iter()
            .filter(|o| o.address_age.is_some());
        let replies = to.clone().filter(|o| o.reply).count() as u64;
        let begun = to.count() as u64 - replies;
        let homed = |q: u32| self.home_address(q).is_some();
        let unstable = (0..self.people.len() as u32)
            .filter(|&q| !homed(q) && self.fixed_address(self.people[q as usize]).is_none())
            .count() as u64;
        let able = (0..self.people.len() as u32)
            .filter(|&p| {
                c.of[p as usize]
                    .iter()
                    .any(|&q| self.way_to(p, q, None).is_ok())
            })
            .count() as u64;
        // Over the settled time: before it nobody has a card yet.
        let hours = self.end().since(self.settle).as_micros() as f64 / 3.6e9;
        let settled = self
            .texts
            .records
            .iter()
            .filter(|o| o.address_age.is_some() && o.t >= self.settle)
            .count() as f64;
        Some(crate::summary::ContactsSummary {
            begin: c.begin,
            begun,
            replies,
            not_begun_unstable: c.not_begun_unstable,
            begun_nothing: c.begun_nothing,
            replies_unaddressed: c.replies_unaddressed,
            unstable_people: unstable,
            able,
            per_person_hour: settled / self.people.len().max(1) as f64 / hours.max(1e-9),
            per_able_hour: settled / able.max(1) as f64 / hours.max(1e-9),
            rate: c.rate,
            turns_passed: c.turns_passed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::TrafficSpec;
    use crate::testing::{block, file};
    use crate::texts::{Fate, OriginRecord};
    use crate::Sim;
    use bark_proto::{NodeId, Position};
    use std::collections::HashMap;

    /// Contacts are mutual, at most the count, mostly near, and a person
    /// with room left has nobody with room near it to take.
    #[test]
    fn contacts_are_mutual_and_mostly_near() {
        let mut r = Stream::new(3, Purpose::Placement, 0);
        let xy: Vec<Xy> = (0..2000)
            .map(|_| Xy {
                x: r.uniform() * 4000.0,
                y: r.uniform() * 4000.0,
            })
            .collect();
        let c = Contacts::draw(&xy, 10, 7, 1000.0, 1, 1.0, 0.5, [20.0, 120.0], [37, 37]);
        let mut near = 0;
        let mut all = 0;
        for (p, of) in c.of.iter().enumerate() {
            assert!(of.len() <= 10);
            for &q in of {
                assert!(c.of[q as usize].contains(&(p as u32)), "{p} {q}");
                near += usize::from(xy[p].dist(xy[q as usize]) <= 1000.0);
                all += 1;
            }
        }
        let full = c.of.iter().filter(|o| o.len() == 10).count();
        assert!(full > 1900, "{full} with ten");
        let share = near as f64 / all as f64;
        assert!((0.6..0.8).contains(&share), "{share} near");
    }

    /// A text reads back as written, and a later address replaces an
    /// earlier one, never the other way.
    #[test]
    fn a_text_carries_its_tag_and_address() {
        let a = Address {
            position: Position::from_degrees(50.45, 30.52),
            node: NodeId([1, 2, 3, 4, 5, 6]),
        };
        let mut out = [0u8; 100];
        write(&mut out, 100, 0x0102_0304, 9, 0, 77, Some(a));
        assert_eq!(
            read(&out),
            Some(Read {
                tag: 0x0102_0304,
                from: Some(a)
            })
        );
        assert_eq!(bark_app_layer::seal::recipient_of(&out), Some(9));
        write(&mut out, 60, 5, 9, 0, 77, None);
        assert_eq!(read(&out[..60]), Some(Read { tag: 5, from: None }));
        let xy = vec![Xy { x: 0.0, y: 0.0 }, Xy { x: 10.0, y: 0.0 }];
        let mut c = Contacts::draw(&xy, 1, 1, 100.0, 1, 1.0, 0.5, [20.0, 120.0], [60, 60]);
        let t = |s: u64| Instant::from_micros(s * 1_000_000);
        let b = Address {
            node: NodeId([9; 6]),
            ..a
        };
        assert!(c.learn(0, 1, a, t(10), false));
        assert!(c.learn(0, 1, b, t(5), false));
        assert_eq!(c.known(0, 1).map(|k| k.address), Some(a));
        assert!(c.learn(0, 1, b, t(20), false));
        assert_eq!(c.known(0, 1).map(|k| k.address), Some(b));
    }

    /// People write to the addresses they learnt: each text to a contact
    /// goes to an address its sender held, from a card or a text; the
    /// latest text of a contact delivered is what its receiver holds for
    /// them; and some texts are answered, 20 to 120 s after delivery.
    #[test]
    fn people_write_to_what_they_learnt_and_answer() {
        let mut sc = block(5, 1800.0);
        sc.traffic.push(TrafficSpec::Contacts {
            per_person_per_hour: 6.0,
            contacts: 10,
            near: 7,
            near_m: 1000.0,
            reply_share: 0.5,
            reply_after_s: [20.0, 120.0],
            payload_min: 100,
            payload_max: 100,
            begin: crate::scenario::Begin::Any,
            fresh_s: 600.0,
            card_after_s: 400.0,
            hold_rate: crate::scenario::HoldRate::Able,
        });
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        assert!(
            sim.texts.records.len() > 300,
            "{} texts",
            sim.texts.records.len()
        );
        assert!(sim.texts.records.iter().all(|o| o.address_age.is_some()));
        let c = sim.traffic.contacts.as_ref().unwrap();
        let person = |n: u32| sim.person_of[n as usize];
        // The latest delivered text of each sender is what the receiver
        // holds for them, unless a card came later.
        let mut latest: HashMap<(u32, u32), Instant> = HashMap::new();
        for o in sim
            .texts
            .records
            .iter()
            .filter(|o| o.fate == Fate::Delivered)
        {
            let t = o.t;
            let e = latest.entry((person(o.dst), person(o.src))).or_insert(t);
            *e = (*e).max(t);
        }
        for (&(p, q), &t) in &latest {
            assert!(c.known(p, q).unwrap().at >= t, "{p} of {q}");
        }
        let answers = sim
            .texts
            .records
            .iter()
            .filter(|a| {
                sim.texts.records.iter().any(|o| {
                    (o.src, o.dst) == (a.dst, a.src)
                        && o.delivered_at
                            .is_some_and(|d| a.t >= d + secs(20.0) && a.t <= d + secs(120.0))
                })
            })
            .count();
        let share = answers as f64 / sim.texts.records.len() as f64;
        assert!((0.2..0.6).contains(&share), "{share} answers");
        let st = [sim.stale(false).unwrap(), sim.stale(true).unwrap()];
        assert_eq!(
            st[0].to_contacts + st[1].to_contacts,
            sim.texts.records.len() as u64
        );
    }

    /// With `begin = "stable"` a person begins a text only to a contact's
    /// home or fixed relay, or a place under a minute old: in a block of
    /// sleepy people, only to homes or such places;
    /// one drawn without is counted and drawn again; and every reply goes
    /// to the address its text carried, fresh.
    #[test]
    fn people_begin_only_to_stable_addresses() {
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
            share: 0.67,
            within_m: 300.0,
            fetch_every_s: 300.0,
            app: false,
            people_per_node: 0.0,
            ..Default::default()
        };
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let begun: Vec<&OriginRecord> = sim.texts.records.iter().filter(|o| !o.reply).collect();
        assert!(begun.len() > 200, "{} begun", begun.len());
        // To a home, or to a place learnt under a minute before.
        let fresh = |o: &&&OriginRecord| o.address_age.is_some_and(|a| a < FRESH_PLACE);
        assert!(begun.iter().all(|o| (o.to_home && !o.stale) || fresh(&o)));
        let replies: Vec<&OriginRecord> = sim.texts.records.iter().filter(|o| o.reply).collect();
        assert!(!replies.is_empty());
        // A reply goes to the address its text carried while that text is
        // under `fresh_s` old, else to the home.
        let carried = replies.iter().filter(|o| !o.to_home);
        assert!(carried.clone().count() > 0);
        assert!(carried
            .into_iter()
            .all(|o| o.address_age.unwrap() <= secs(600.0)));
        let c = sim.contacts_summary().unwrap();
        assert!(c.not_begun_unstable > 0 && c.unstable_people > 0, "{c:?}");
        assert_eq!(
            sim.stale(false)
                .unwrap()
                .stale
                .iter()
                .map(|b| b[0])
                .sum::<u64>(),
            0
        );
    }

    /// A sleepy person's address on their card is their anchor's position
    /// (spec "Addresses"), never the node's own, which no relay has. From
    /// the review of 2026-12-08: cards were made at a node's first event,
    /// while its core was still a relay booting.
    #[test]
    fn review_a_card_carries_an_anchor_not_the_nodes_own_position() {
        let mut sc = block(5, 1200.0);
        sc.traffic.push(TrafficSpec::Contacts {
            per_person_per_hour: 6.0,
            contacts: 10,
            near: 7,
            near_m: 1000.0,
            reply_share: 0.5,
            reply_after_s: [20.0, 120.0],
            payload_min: 100,
            payload_max: 100,
            begin: crate::scenario::Begin::Any,
            fresh_s: 600.0,
            card_after_s: 400.0,
            hold_rate: crate::scenario::HoldRate::Able,
        });
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let relays: Vec<Position> = (0..sim.relays())
            .map(|r| sim.relay(r).config().node.position)
            .collect();
        let c = sim.traffic.contacts.as_ref().unwrap();
        let (mut cards, mut own) = (0, 0);
        for p in 0..c.of.len() as u32 {
            for &q in &c.of[p as usize] {
                let Some(k) = c.known(p, q).filter(|k| k.card) else {
                    continue;
                };
                cards += 1;
                own += usize::from(!relays.contains(&k.address.position));
            }
        }
        assert!(cards > 100, "{cards} card addresses");
        assert_eq!(
            own, 0,
            "{own} of {cards} card addresses are no relay's position"
        );
    }

    /// A reply goes to the address its text carried only while that text is
    /// under `fresh_s` old, counted from when it was written: the app knows
    /// it from the text's `sent` (phone-link.md, "The payload"). A text read
    /// late through a fetch is answered at the stable address, or not at all.
    /// Replies to a fixed relay at the address its card gave are not carried
    /// addresses, and are left out.
    #[test]
    fn replies_use_a_carried_address_only_while_it_is_fresh() {
        let sc = file("review-s4-small.toml");
        let fresh = bark_proto::Duration::from_secs(600);
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let old: Vec<_> = sim
            .texts
            .records
            .iter()
            .filter(|o| o.reply && !o.to_home && o.dst_sleepy)
            .filter(|o| o.address_age.is_some_and(|a| a > fresh))
            .collect();
        assert!(
            old.is_empty(),
            "{} replies to a carried address older than fresh_s",
            old.len()
        );
    }

    /// With `hold_rate = "all"` the people write at the scenario's rate even
    /// where only some can begin a text: here S4's cut with its sparse homes
    /// only, a tenth of the people homed.
    #[test]
    fn stable_senders_keep_the_scenarios_load() {
        let mut sc = file("review-s4-small.toml");
        sc.homes_of_people.share = 0.107;
        sc.homes_of_people.people_per_node = 0.0;
        for t in sc.traffic.iter_mut() {
            if let crate::scenario::TrafficSpec::Contacts { hold_rate, .. } = t {
                *hold_rate = crate::scenario::HoldRate::All;
            }
        }
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let c = sim.contacts_summary().unwrap();
        assert!(
            c.per_person_hour > 0.9 * c.rate,
            "{:.3} texts a person an hour against the scenario's {:.3}; {} of {} people can begin",
            c.per_person_hour,
            c.rate,
            c.able,
            sim.people.len()
        );
    }
}
