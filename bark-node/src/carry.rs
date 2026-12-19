//! The messages and notices a node holds, kept across a reboot into a new
//! image and put back where they were (spec "Updates over the mesh"): one
//! slot per [`Held`].
//!
//! A slot is a flash page written once. The message's ID, stored with it,
//! checks the destination and payload, a CRC-8 checks the rest, so a slot
//! a power cut tore fails one of them. The long ID the node knows the
//! message by is computed again from the message ([`Held::msg_id`]). A
//! notice keeps the long ID of the message it tells of where a message
//! keeps its destination node.

use bark_proto::tables::delivery::{DELIVERY_QUEUE, INBOX};
use bark_proto::tables::send_queue::{HOP_SLOTS, SEND_QUEUE};
use bark_proto::wire::{NoticeKind, MAX_PAYLOAD};
use bark_proto::{Channel, Duration, Held, HeldAt, Instant, MsgId, Node, NodeId, Position, WireId};

/// Bytes of a slot: a program page of the external flash (ZD25WQ16B
/// datasheet, "Page Program"), so that each is one write.
pub const SLOT_LEN: usize = 256;

/// The most a node holds: its send queue's regular room and the hop
/// places it may hold at once, its delivery queue and its inbox (spec
/// "Send queue", "Delivery queue").
pub const HELD_MAX: usize = SEND_QUEUE + HOP_SLOTS + DELIVERY_QUEUE + INBOX;

/// The most slots a node writes: what its core holds and its
/// application's own message, which the core does not hold once the
/// application has it back.
pub const SLOTS: usize = HELD_MAX + 1;

const LEN: usize = 0;
/// Where it was, in the low two bits, the flushed and return marks, and the
/// page's layout in the high four.
const AT: usize = LEN + 1;
const ID: usize = AT + 1;
const POS: usize = ID + 4;
/// A message's destination node; a notice's message, its long ID.
const DST: usize = POS + Position::WIRE_LEN;
const HOPS: usize = DST + NodeId::LEN;
const _: () = assert!(NodeId::LEN == MsgId::LEN);
/// The count in three bytes, big-endian: the most it can be
/// ([`bark_proto::wire::MAX_HOPS`]) takes 21 bits, and what the slot keeps
/// ([`FORM_SHIFT`]) the high two, as the page has no byte left.
const WRONG: usize = HOPS + 3;
/// A forward's parent, the neighbour a delivery waits for, or the sleepy
/// parent a return is for; never two.
const NODE: usize = WRONG + 1;
/// A forward's place and its parent's home, a queued message's age, or the
/// own message's sender's tag.
const MORE: usize = NODE + NodeId::LEN;
const PAYLOAD: usize = MORE + 2;
const CHECK: usize = PAYLOAD + MAX_PAYLOAD;
const _: () = assert!(CHECK < SLOT_LEN);
const _: () = assert!(bark_proto::wire::MAX_HOPS < 1 << FORM_SHIFT);

const OWN: u8 = 0;
const FORWARD: u8 = 1;
const DELIVERY: u8 = 2;
const INBOX_AT: u8 = 3;
const FLUSHED: u8 = 4;
/// A delivery that returns to the sleepy parent in `NODE`.
const RETURN: u8 = 8;

/// What it is, in the count's high two bits: a message with its notify bit
/// clear or set (spec "Notices"), or an arrived or a not-there notice.
const FORM_SHIFT: u32 = 22;
const PLAIN: u8 = 0;
const NOTIFY: u8 = 1;
const ARRIVED: u8 = 2;
const NOT_THERE: u8 = 3;

/// The page's layout, in `AT`'s high four bits; a page of another layout
/// is not taken. Raised by a change to the page.
const LAYOUT: u8 = 2;
const LAYOUT_SHIFT: u32 = 4;

/// An age in whole seconds, rounded up so that nothing kept is taken as
/// fresher than it is. A queued message's age matters only against the
/// delivery TTL, 600 s, so one past 18 h is kept as 18 h.
fn age_bytes(age: Duration) -> [u8; 2] {
    let s = age.as_micros().div_ceil(1_000_000).min(u64::from(u16::MAX));
    (s as u16).to_be_bytes()
}

fn age_of(b: &[u8]) -> Duration {
    Duration::from_secs(u64::from(u16::from_be_bytes([b[0], b[1]])))
}

/// CRC-8 with the polynomial x⁸ + x² + x + 1 of what the ID does not
/// cover in full: where it was and what it is, the destination or the
/// notice's message, its counts, the node and the rest.
fn check(s: &[u8; SLOT_LEN]) -> u8 {
    let mut c = 0u8;
    for &b in core::iter::once(&s[AT]).chain(&s[DST..PAYLOAD]) {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 };
        }
    }
    c
}

/// The slot for `m`, or `None` for a payload longer than a frame holds.
pub fn encode(m: &Held<'_>) -> Option<[u8; SLOT_LEN]> {
    if m.payload.len() > MAX_PAYLOAD {
        return None;
    }
    let mut s = [0xFF; SLOT_LEN];
    s[LEN] = m.payload.len() as u8;
    s[ID..POS].copy_from_slice(&m.msg_id().wire().0.to_be_bytes());
    s[POS..DST].copy_from_slice(&m.dst_pos.encode());
    let (form, dst) = match m.notice {
        Some((NoticeKind::Arrived, of)) => (ARRIVED, of.to_bytes()),
        Some((NoticeKind::NotThere, of)) => (NOT_THERE, of.to_bytes()),
        None if m.notify => (NOTIFY, m.dst_id.0),
        None => (PLAIN, m.dst_id.0),
    };
    s[DST..HOPS].copy_from_slice(&dst);
    let count = m.hops | u32::from(form) << FORM_SHIFT;
    s[HOPS..WRONG].copy_from_slice(&count.to_be_bytes()[1..]);
    s[WRONG] = m.wrong;
    let (at, node, more) = match m.at {
        HeldAt::Own { tag } => (OWN, NodeId::NONE, [tag, 0]),
        HeldAt::Forward { parent, place } => {
            let (p, home) = parent.map_or((NodeId::NONE, 0), |(p, h)| (p, h.index()));
            (FORWARD, p, [place, home])
        }
        // One tag for both, told apart by the neighbour, none for a
        // message to deliver from here.
        HeldAt::Delivery { age, flushed } => (
            DELIVERY | if flushed { FLUSHED } else { 0 },
            NodeId::NONE,
            age_bytes(age),
        ),
        HeldAt::Waiting { waits_for, age } => (DELIVERY, waits_for, age_bytes(age)),
        HeldAt::Return {
            parent,
            age,
            flushed,
        } => (
            DELIVERY | RETURN | if flushed { FLUSHED } else { 0 },
            parent,
            age_bytes(age),
        ),
        HeldAt::Inbox { age } => (INBOX_AT, NodeId::NONE, age_bytes(age)),
    };
    s[AT] = at | LAYOUT << LAYOUT_SHIFT;
    s[NODE..MORE].copy_from_slice(&node.0);
    s[MORE..PAYLOAD].copy_from_slice(&more);
    s[PAYLOAD..PAYLOAD + m.payload.len()].copy_from_slice(m.payload);
    s[CHECK] = check(&s);
    Some(s)
}

/// Whether a slot was never written. The slots are written in order, so
/// the first such ends them; one that fails its check does not, since a
/// failed write leaves its slot and the next message takes the one after,
/// or takes the slot again if it is still erased ([`after`]).
pub fn erased(s: &[u8; SLOT_LEN]) -> bool {
    s.iter().all(|&b| b == 0xFF)
}

/// The message or notice a slot keeps: `None` for an erased slot and one
/// that fails its check.
pub fn decode(s: &[u8; SLOT_LEN]) -> Option<Held<'_>> {
    let len = usize::from(s[LEN]);
    if len > MAX_PAYLOAD || s[CHECK] != check(s) || s[AT] >> LAYOUT_SHIFT != LAYOUT {
        return None;
    }
    let pos: [u8; Position::WIRE_LEN] = s[POS..DST].try_into().ok()?;
    let dst: [u8; NodeId::LEN] = s[DST..HOPS].try_into().ok()?;
    let node = NodeId(s[NODE..MORE].try_into().ok()?);
    let id_bytes: [u8; 4] = s[ID..POS].try_into().ok()?;
    let more = &s[MORE..PAYLOAD];
    let at = match s[AT] & 3 {
        OWN => HeldAt::Own { tag: more[0] },
        FORWARD => HeldAt::Forward {
            parent: match node {
                NodeId::NONE => None,
                p => Some((p, Channel::new(more[1])?)),
            },
            place: more[0],
        },
        DELIVERY if s[AT] & RETURN != 0 => HeldAt::Return {
            parent: node,
            age: age_of(more),
            flushed: s[AT] & FLUSHED != 0,
        },
        DELIVERY => match node {
            NodeId::NONE => HeldAt::Delivery {
                age: age_of(more),
                flushed: s[AT] & FLUSHED != 0,
            },
            waits_for => HeldAt::Waiting {
                waits_for,
                age: age_of(more),
            },
        },
        _ => HeldAt::Inbox { age: age_of(more) },
    };
    let count = u32::from_be_bytes([0, s[HOPS], s[HOPS + 1], s[HOPS + 2]]);
    let notice = |kind| Some((kind, MsgId::from_bytes(dst)));
    let (notify, notice, dst_id) = match (count >> FORM_SHIFT) as u8 {
        PLAIN => (false, None, NodeId(dst)),
        NOTIFY => (true, None, NodeId(dst)),
        ARRIVED => (false, notice(NoticeKind::Arrived), NodeId::NONE),
        _ => (false, notice(NoticeKind::NotThere), NodeId::NONE),
    };
    let m = Held {
        notify,
        notice,
        dst_pos: Position::decode(&pos),
        dst_id,
        payload: &s[PAYLOAD..PAYLOAD + len],
        hops: (count & ((1 << FORM_SHIFT) - 1)).min(bark_proto::wire::MAX_HOPS),
        wrong: s[WRONG],
        at,
    };
    (m.msg_id().wire() == WireId(u32::from_be_bytes(id_bytes))).then_some(m)
}

/// The slots a node writes at its reboot, in order, [`SLOTS`] at most:
/// the application's own message kept at the reboot before and not taken
/// since, `own`, then what the core holds.
pub fn slots<'a>(
    own: Option<[u8; SLOT_LEN]>,
    held: impl Iterator<Item = Held<'a>> + 'a,
) -> impl Iterator<Item = [u8; SLOT_LEN]> + 'a {
    own.into_iter()
        .chain(held.filter_map(|m| encode(&m)).take(HELD_MAX))
}

/// What a node does to its region of slots, so that it holds what a reset
/// would put back and nothing else: the slots for what the core holds at a
/// reboot into a new image, and after the boot the application's own
/// message alone, until the core takes it. A slot left from an earlier
/// reboot would put back again what was sent, delivered or placed since.
pub enum Tidy<I> {
    /// It holds them already: nothing, or the own message alone, in its
    /// first slot.
    Leave,
    /// It holds slots and none is wanted: erase those.
    Erase,
    /// Erase the whole region, then write these, the own message first.
    Write(I),
}

/// The step that leaves the region holding the slots for `own`, the
/// application's own message, and `held`, what the core holds, and no
/// other, from the `written` slots it holds from its start. An own
/// message wanted is always one the region holds, so a region of one slot
/// and nothing else wanted holds it.
pub fn tidy<'a>(
    written: usize,
    own: Option<[u8; SLOT_LEN]>,
    held: impl Iterator<Item = Held<'a>> + 'a,
) -> Tidy<impl Iterator<Item = [u8; SLOT_LEN]> + 'a> {
    let mut held = slots(None, held).peekable();
    let more = held.peek().is_some();
    match (own.is_some(), more, written) {
        (false, false, 0) | (true, false, 1) => Tidy::Leave,
        (false, false, _) => Tidy::Erase,
        _ => Tidy::Write(own.into_iter().chain(held)),
    }
}

/// The slot the message after one written to `slot` takes: the next,
/// unless the write failed and left the slot erased, which would end the
/// slots at the boot ([`erased`]) and lose every one after it, so the
/// next takes it again. `read` gives the slot as the flash holds it, or
/// `None` if the flash does not.
pub fn after(slot: usize, wrote: bool, read: impl FnOnce() -> Option<[u8; SLOT_LEN]>) -> usize {
    if !wrote && read().is_some_and(|s| erased(&s)) {
        slot
    } else {
        slot + 1
    }
}

/// What became of a kept slot at the boot after the swap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    /// The application's own message, with its sender's tag: its to offer
    /// again, as the core keeps no message it did not take.
    Own(u8),
    /// Back in the core, where it was.
    Core,
    /// The core had no room for it.
    NoRoom(MsgId),
    /// The slot fails its check.
    Torn,
}

/// Put the message kept in slot `s` back into `core`, new after the swap
/// and told the time away ([`Node::rebooted`]), at `now`.
pub fn put_back(core: &mut Node, s: &[u8; SLOT_LEN], now: Instant) -> Back {
    match decode(s) {
        None => Back::Torn,
        Some(Held {
            at: HeldAt::Own { tag },
            ..
        }) => Back::Own(tag),
        Some(m) if core.put_back(&m, now) => Back::Core,
        Some(m) => Back::NoRoom(m.msg_id()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(payload: &[u8], at: HeldAt) -> Held<'_> {
        let dst_pos = Position::from_degrees(50.45, 30.52);
        let dst_id = NodeId([1, 2, 3, 4, 5, 6]);
        Held {
            notify: false,
            notice: None,
            wrong: 9,
            dst_pos,
            dst_id,
            payload,
            hops: 70_000,
            at,
        }
    }

    #[test]
    fn a_slot_keeps_the_same_message_and_where_it_was() {
        let parent = (NodeId([7; 6]), Channel::new(12).unwrap());
        let ats = [
            HeldAt::Own { tag: 200 },
            HeldAt::Return {
                parent: NodeId([6; 6]),
                age: Duration::from_secs(30),
                flushed: true,
            },
            HeldAt::Return {
                parent: NodeId([6; 6]),
                age: Duration::from_secs(30),
                flushed: false,
            },
            HeldAt::Forward {
                parent: Some(parent),
                place: 200,
            },
            HeldAt::Forward {
                parent: None,
                place: 0,
            },
            HeldAt::Waiting {
                waits_for: NodeId([8; 6]),
                age: Duration::from_secs(599),
            },
            HeldAt::Delivery {
                age: Duration::from_secs(1),
                flushed: true,
            },
            HeldAt::Delivery {
                age: Duration::from_secs(1),
                flushed: false,
            },
            HeldAt::Inbox {
                age: Duration::from_secs(86_400),
            },
        ];
        for payload in [&b""[..], b"a text", &[7; MAX_PAYLOAD]] {
            for (at, notify) in ats.into_iter().flat_map(|at| [(at, false), (at, true)]) {
                let m = Held {
                    notify,
                    ..held(payload, at)
                };
                let s = encode(&m).expect("fits");
                let back = match at {
                    // Kept to 18 h, which is past any delivery TTL.
                    HeldAt::Inbox { .. } => Held {
                        at: HeldAt::Inbox {
                            age: Duration::from_secs(65_535),
                        },
                        ..m
                    },
                    _ => m,
                };
                assert_eq!(decode(&s), Some(back));
            }
        }
        assert!(encode(&held(&[0; MAX_PAYLOAD + 1], HeldAt::Own { tag: 3 })).is_none());
        // The highest count beside what the slot keeps, in the same bytes.
        let most = Held {
            notify: true,
            hops: bark_proto::wire::MAX_HOPS,
            ..held(b"far", HeldAt::Own { tag: 3 })
        };
        assert_eq!(decode(&encode(&most).unwrap()), Some(most));
    }

    /// A notice queued to send or held for a sleepy parent keeps its kind
    /// and the message it tells of (spec "Notices").
    #[test]
    fn a_slot_keeps_a_notice() {
        let of = MsgId::of(Position::default(), NodeId([3; 6]), b"told of");
        let ats = [
            HeldAt::Forward {
                parent: None,
                place: 0,
            },
            HeldAt::Return {
                parent: NodeId([6; 6]),
                age: Duration::from_secs(30),
                flushed: true,
            },
        ];
        for kind in [NoticeKind::Arrived, NoticeKind::NotThere] {
            for at in ats {
                let m = Held {
                    dst_pos: Position::default(),
                    dst_id: NodeId::NONE,
                    payload: &[],
                    notify: false,
                    notice: Some((kind, of)),
                    hops: 0,
                    wrong: 0,
                    at,
                };
                let s = encode(&m).expect("fits");
                assert_eq!(decode(&s), Some(m));
                assert_eq!(decode(&s).unwrap().msg_id(), of.notice(kind));
                // The message it tells of is checked.
                let mut torn = s;
                torn[DST + 5] ^= 1;
                assert_eq!(decode(&torn), None);
            }
        }
    }

    #[test]
    fn an_age_is_never_kept_younger() {
        let at = |age| HeldAt::Inbox { age };
        let m = held(b"a text", at(Duration::from_millis(1_001)));
        let s = encode(&m).unwrap();
        assert_eq!(decode(&s).unwrap().at, at(Duration::from_secs(2)));
    }

    #[test]
    fn an_erased_or_torn_slot_keeps_nothing() {
        assert_eq!(decode(&[0xFF; SLOT_LEN]), None);
        let m = held(b"a text", HeldAt::Own { tag: 3 });
        // A power cut in the write leaves the end erased.
        let mut torn = encode(&m).unwrap();
        torn[PAYLOAD + 3..].fill(0xFF);
        assert_eq!(decode(&torn), None);
        let mut torn = encode(&m).unwrap();
        torn[HOPS] = 0xFF;
        assert_eq!(decode(&torn), None, "its count");
        assert!(erased(&[0xFF; SLOT_LEN]));
        assert!(!erased(&torn), "a torn slot does not end the slots");
    }

    /// A page of another layout is not taken: the layout has the high four
    /// bits of `AT`, so that fourteen more layouts can follow before the
    /// erased value, 15.
    #[test]
    fn a_page_of_another_layout_is_not_taken() {
        let m = held(b"a text", HeldAt::Own { tag: 9 });
        let mut s = encode(&m).unwrap();
        assert_eq!(s[AT] >> 4, LAYOUT);
        for layout in (0..16).filter(|&l| l != LAYOUT) {
            s[AT] = OWN | layout << 4;
            s[CHECK] = check(&s);
            assert_eq!(decode(&s), None, "layout {layout}");
        }
    }

    #[test]
    fn the_most_a_node_holds() {
        assert_eq!(HELD_MAX, 39 + 64 + 41 + 23);
        assert_eq!(CHECK, 255);
    }

    #[test]
    fn the_own_message_kept_before_is_written_first_and_the_slots_are_bounded() {
        let own = encode(&held(b"own", HeldAt::Own { tag: 3 })).unwrap();
        let more = (0..HELD_MAX + 3).map(|_| {
            held(
                b"held",
                HeldAt::Inbox {
                    age: Duration::ZERO,
                },
            )
        });
        let written: std::vec::Vec<_> = slots(Some(own), more.clone()).collect();
        assert_eq!(
            written.len(),
            SLOTS,
            "every place the core has, and the own"
        );
        assert_eq!(written[0], own);
        assert_eq!(slots(None, more).count(), HELD_MAX);
        assert_eq!(decode(&written[1]).unwrap().payload, b"held");
        assert_eq!(slots(None, core::iter::empty()).count(), 0);
    }

    fn step(written: usize, own: bool, held: &[Held<'_>]) -> &'static str {
        let own = own.then(|| encode(&held_own()).unwrap());
        match tidy(written, own, held.iter().copied()) {
            Tidy::Leave => "leave",
            Tidy::Erase => "erase",
            Tidy::Write(s) => match s.count() {
                1 => "write one",
                _ => "write more",
            },
        }
    }

    fn held_own() -> Held<'static> {
        held(b"own", HeldAt::Own { tag: 3 })
    }

    /// The region is erased whenever it holds slots and nothing is
    /// wanted, and written again whenever it would hold another slot than
    /// the one own message wanted.
    #[test]
    fn the_region_holds_what_is_wanted_and_nothing_else() {
        let forward = held(
            b"on",
            HeldAt::Forward {
                parent: None,
                place: 0,
            },
        );
        assert_eq!(step(0, false, &[]), "leave");
        assert_eq!(step(3, false, &[]), "erase");
        // The own message alone, which a region of one slot holds.
        assert_eq!(step(1, true, &[]), "leave");
        assert_eq!(step(4, true, &[]), "write one");
        assert_eq!(step(0, false, &[forward]), "write one");
        assert_eq!(step(1, true, &[forward]), "write more");
        assert_eq!(step(5, false, &[forward, forward]), "write more");
    }

    /// A program that fails may write all, part or none of its slot; the
    /// boot, reading the slots in order to the first erased, finds every
    /// message written after it.
    #[test]
    fn a_failed_write_never_hides_the_slots_after_it() {
        let ok = encode(&held(b"kept", HeldAt::Own { tag: 1 })).unwrap();
        let mut part = ok;
        part[PAYLOAD..].fill(0xFF);
        for (left, retaken) in [([0xFF; SLOT_LEN], true), (part, false), (ok, false)] {
            let mut region = [[0xFF; SLOT_LEN]; 3];
            // The first message's program fails and leaves `left`.
            region[0] = left;
            let slot = after(0, false, || Some(region[0]));
            assert_eq!(slot == 0, retaken);
            region[slot] = ok;
            assert_eq!(after(slot, true, || unreachable!()), slot + 1);
            let read: std::vec::Vec<_> = region.iter().take_while(|s| !erased(s)).collect();
            assert_eq!(
                read.last(),
                Some(&&ok),
                "the message after the failure is read"
            );
        }
        // A slot the flash cannot read is left.
        assert_eq!(after(4, false, || None), 5);
    }
}
