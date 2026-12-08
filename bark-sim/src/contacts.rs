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
use crate::rng::{Purpose, Stream};
use bark_app_layer::seal::{recipient, Form, BOX_OVERHEAD, HEAD_LEN};
use bark_app_layer::{Address, Identity};
use bark_proto::Instant;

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

    /// A contact of `p` to write to, drawn from `r`: any, and if `p` knows
    /// no address for it another that it does; none if it knows none.
    pub fn pick(&self, p: u32, r: &mut Stream) -> Option<u32> {
        let of = &self.of[p as usize];
        if of.is_empty() {
            return None;
        }
        let k = r.range(0, of.len() as u64 - 1) as usize;
        if self.known[p as usize][k].is_some() {
            return Some(of[k]);
        }
        let with: Vec<usize> = (0..of.len())
            .filter(|&k| self.known[p as usize][k].is_some())
            .collect();
        (!with.is_empty()).then(|| of[with[r.range(0, with.len() as u64 - 1) as usize]])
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

#[cfg(test)]
mod tests {
    use super::*;
    use bark_proto::{NodeId, Position};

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
}
