//! Notices (spec "Notices"): a message with its notify bit set has its
//! origin told that it arrived, or that its owner dropped it undelivered;
//! the notice goes back as a return does, to the parent only, and every
//! copy of the message carries the bit. Driven through real bytes on the test medium.

mod common;

use bark_proto::node::{NodeFacts, Numbers};
use bark_proto::wire::{NoticeKind, Packet, ACK_LEN};
use bark_proto::{AppCommand, AppEvent, Config, DropReason, MsgId, Node, NodeId, Position, Trace};
use common::{secs, swap, Harness};

/// A position `east` metres from a point in Kyiv.
fn pos(east: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(lat, lon + east / (m_per_deg * lat.to_radians().cos()))
}

/// A node at `east`, sleepy or not. The first rotation is a full rotation
/// in the design (spec "Channel at boot"); a short one keeps the tests
/// quick, except for a sleepy node, which chooses its anchor at its end.
fn node(east: f64, sleepy: bool, seed: u64) -> (Node, bool) {
    let mut numbers = Numbers::DEFAULT;
    if !sleepy {
        numbers.boot_listen = secs(5);
    }
    let config = Config {
        node: NodeFacts {
            position: pos(east),
            ..NodeFacts::DEFAULT
        },
        numbers,
        ..Config::default()
    };
    (Node::new(config, seed), !sleepy)
}

fn relay(east: f64, seed: u64) -> Node {
    node(east, false, seed).0
}

/// O, M and D, relays in a line 300 m apart, each hearing the next.
fn line() -> Harness<Node> {
    let mut h = Harness::new(vec![relay(0.0, 1), relay(300.0, 2), relay(600.0, 3)]);
    h.link(0, 1);
    h.link(1, 2);
    let knows = |h: &Harness<Node>, a: usize, b: usize| {
        let id = h.nodes[b].core.id();
        h.nodes[a].core.neighbours().any(|n| n.id == id)
    };
    let found = h.run_until(h.now + secs(600), |h| {
        [(0, 1), (1, 0), (1, 2), (2, 1)]
            .iter()
            .all(|&(a, b)| knows(h, a, b))
    });
    assert!(found, "neighbours not discovered");
    h
}

/// Node `from`'s application sends `text` to `dst`, its notify bit
/// `notify`, with tag 5.
fn send(
    h: &mut Harness<Node>,
    from: usize,
    dst: (Position, NodeId),
    text: &[u8],
    notify: bool,
) -> MsgId {
    h.command(
        from,
        AppCommand::Send {
            notify,
            dst_pos: dst.0,
            dst_id: dst.1,
            payload: text,
            tag: 5,
        },
    );
    MsgId::of(dst.0, dst.1, text)
}

/// Where node `i` is reached: its position for a relay, its anchor's for
/// a sleepy node (spec "Addresses"), and its ID.
fn address(h: &Harness<Node>, i: usize) -> (Position, NodeId) {
    let core = &h.nodes[i].core;
    (core.address().expect("an address"), core.id())
}

/// The notices of `id` node `i`'s application was told: kind and tag.
fn told(h: &Harness<Node>, i: usize, id: MsgId) -> Vec<(NoticeKind, u8)> {
    h.nodes[i]
        .app
        .iter()
        .filter_map(|(_, e)| match *e {
            AppEvent::Notice { msg_id, kind, tag } if msg_id == id => Some((kind, tag)),
            _ => None,
        })
        .collect()
}

fn traced(h: &Harness<Node>, i: usize, f: impl Fn(&Trace) -> bool) -> usize {
    h.nodes[i].traces.iter().filter(|(_, t)| f(t)).count()
}

/// The notify bits of the DATA frames of `id` node `i` sent.
fn notify_bits(h: &Harness<Node>, i: usize, id: MsgId) -> Vec<bool> {
    h.nodes[i]
        .sent
        .iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) if MsgId::of(d.dst_pos, d.dst_id, d.payload) == id => {
                Some(d.notify)
            }
            _ => None,
        })
        .collect()
}

/// The notice frames node `i` sent: what of, and to whom.
fn notices_sent(h: &Harness<Node>, i: usize) -> Vec<(NoticeKind, MsgId, NodeId)> {
    h.nodes[i]
        .sent
        .iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Notice(n)) => Some((n.kind, n.of, n.dst_hop)),
            _ => None,
        })
        .collect()
}

/// D, the node the message is addressed to, takes it from M: M begins an
/// arrived notice as that ACK comes, and passes it to O, its parent, which
/// is the origin and tells its application, with the sender's tag. Every
/// DATA of the message carries the notify bit.
#[test]
fn an_arrived_notice_comes_back_to_the_origin() {
    let (o, m, d) = (0, 1, 2);
    let mut h = line();
    let dst = address(&h, d);
    let id = send(&mut h, o, dst, b"did it come", true);
    let back = |h: &Harness<Node>| !told(h, o, id).is_empty();
    assert!(h.run_until(h.now + secs(30), back), "no notice");
    h.run_for(secs(30));
    assert_eq!(told(&h, o, id), [(NoticeKind::Arrived, 5)]);
    let oid = h.nodes[o].core.id();
    let begun =
        |t: &Trace| matches!(*t, Trace::NoticeBegun { of, kind: NoticeKind::Arrived } if of == id);
    assert_eq!(traced(&h, m, begun), 1);
    assert_eq!(
        traced(&h, d, begun),
        0,
        "D took it; it did not hand it over"
    );
    let passed = |t: &Trace| matches!(*t, Trace::NoticePassed { of, kind: NoticeKind::Arrived, to, sleepy: false } if of == id && to == oid);
    assert_eq!(traced(&h, m, passed), 1);
    assert_eq!(notices_sent(&h, m), [(NoticeKind::Arrived, id, oid)]);
    for i in [o, m] {
        let bits = notify_bits(&h, i, id);
        assert!(!bits.is_empty() && bits.iter().all(|&a| a), "{i}: {bits:?}");
    }
}

/// A message whose notify bit is not set has no notice, and none of its
/// DATA sets it.
#[test]
fn a_message_without_the_notify_bit_has_no_notice() {
    let (o, m, d) = (0, 1, 2);
    let mut h = line();
    let dst = address(&h, d);
    let id = send(&mut h, o, dst, b"no need to say", false);
    let arrived = |h: &Harness<Node>| {
        h.nodes[d]
            .app
            .iter()
            .any(|(_, e)| matches!(*e, AppEvent::Message { msg_id } if msg_id == id))
    };
    assert!(h.run_until(h.now + secs(30), arrived), "not delivered");
    h.run_for(secs(60));
    assert!(told(&h, o, id).is_empty());
    for i in [o, m, d] {
        assert!(notices_sent(&h, i).is_empty());
        assert!(notify_bits(&h, i, id).iter().all(|&a| !a));
    }
}

/// The ACK that takes the notice at O is lost: M sends it again, O answers
/// it taken, as the record has moved, and tells its application once
/// (spec "Notices", The record).
#[test]
fn a_notice_sent_again_is_told_once() {
    let (o, m, d) = (0, 1, 2);
    let mut h = line();
    let dst = address(&h, d);
    let id = send(&mut h, o, dst, b"told once", true);
    let ack = id.notice(NoticeKind::Arrived).wire();
    let mut lost = false;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let hit = !lost
            && from == o
            && to == m
            && bytes.len() == ACK_LEN
            && matches!(Packet::decode(bytes), Ok(Packet::Ack(a)) if a.msg_id == ack);
        lost |= hit;
        hit
    }));
    let passed = |h: &Harness<Node>| traced(h, m, |t| matches!(t, Trace::NoticePassed { .. })) == 1;
    assert!(h.run_until(h.now + secs(60), passed), "not passed");
    h.run_for(secs(30));
    assert!(notices_sent(&h, m).len() >= 2, "sent again");
    assert_eq!(told(&h, o, id), [(NoticeKind::Arrived, 5)]);
}

/// O, M, N and D in a line: N begins the arrived notice and hands it to M,
/// its parent, whose bucket holds the reply reserve and little more, so it
/// refuses the notice for want of airtime. N waits the told wait and sends
/// it to M again, never to another; M, its bucket refilled, takes it, and
/// O is told once (spec "Notices", The way back and Taking one).
#[test]
fn a_notice_refused_by_its_parent_is_taken_on_the_retry() {
    use bark_proto::tables::budget::REPLY_RESERVE;
    let (o, m, n, d) = (0, 1, 2, 3);
    let mut h = Harness::new((0..4).map(|k| relay(300.0 * k as f64, 41 + k)).collect());
    for k in 0..3 {
        h.link(k, k + 1);
    }
    let knows = |h: &Harness<Node>, a: usize, b: usize| {
        let id = h.nodes[b].core.id();
        h.nodes[a].core.neighbours().any(|x| x.id == id)
    };
    let found = h.run_until(h.now + secs(600), |h| {
        (0..3).all(|k| knows(h, k, k + 1) && knows(h, k + 1, k))
    });
    assert!(found, "neighbours not discovered");
    let dst = address(&h, d);
    let id = send(&mut h, o, dst, b"refused once", true);
    let begun = |t: &Trace| matches!(*t, Trace::NoticeBegun { of, .. } if of == id);
    let begun = |h: &Harness<Node>| traced(h, n, begun) == 1;
    assert!(h.run_until(h.now + secs(60), begun), "N never began it");
    let now = h.now;
    let little = REPLY_RESERVE + bark_proto::Duration::from_millis(5);
    h.nodes[m].core.set_bucket(little.as_micros() as i64, now);
    let back = |h: &Harness<Node>| !told(h, o, id).is_empty();
    assert!(h.run_until(h.now + secs(120), back), "no notice");
    let notice = id.notice(NoticeKind::Arrived);
    let mid = h.nodes[m].core.id();
    let turned =
        |t: &Trace| matches!(*t, Trace::TurnedAway { msg_id, by } if msg_id == notice && by == mid);
    assert!(traced(&h, n, turned) >= 1, "never refused");
    let sent = notices_sent(&h, n);
    assert!(sent.len() >= 2, "sent again: {sent:?}");
    assert!(
        sent.iter().all(|&(_, _, to)| to == mid),
        "only to M: {sent:?}"
    );
    h.run_for(secs(30));
    assert_eq!(told(&h, o, id), [(NoticeKind::Arrived, 5)]);
}

/// D owns the address, and the node it names is nowhere: D queues the
/// message, drops it at the delivery TTL, and begins a not-there notice,
/// which O's application is told; no arrived notice follows (spec
/// "Delivery queue", "Notices").
#[test]
fn a_message_dropped_at_its_owner_brings_a_not_there_notice() {
    let (o, d) = (0, 2);
    let mut h = line();
    let nobody = NodeId([9; 6]);
    let dst = (h.nodes[d].core.config().node.position, nobody);
    let id = send(&mut h, o, dst, b"anyone home", true);
    let queued = |h: &Harness<Node>| h.nodes[d].core.delivery_queue().any(|(m, _)| m == id);
    assert!(h.run_until(h.now + secs(30), queued), "not queued at D");
    let since = h.now;
    let back = |h: &Harness<Node>| !told(h, o, id).is_empty();
    assert!(h.run_until(h.now + secs(700), back), "no notice");
    assert!(h.now.since(since) >= Config::default().numbers.delivery_ttl);
    let expired = |t: &Trace| matches!(*t, Trace::Dropped { msg_id, reason: DropReason::QueueExpired } if msg_id == id);
    assert_eq!(traced(&h, d, expired), 1);
    h.run_for(secs(60));
    assert_eq!(told(&h, o, id), [(NoticeKind::NotThere, 5)]);
}

/// A sleepy origin's notice waits at its anchor, held in the delivery
/// queue for its window, as a return to it would (spec "Return to
/// parent", "Notices"): S sends to D through its anchor A, which begins
/// the arrived notice and hands it to S in its window.
#[test]
fn a_sleepy_origin_is_told_in_its_window() {
    let (a, d, s) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, false, 21),
        node(300.0, false, 22),
        node(30.0, true, 23),
    ]);
    h.link(a, s);
    h.link(a, d);
    h.start_at(s, common::at(10));
    h.run_until(common::at(1000), |_| false);
    let aid = h.nodes[a].core.id();
    assert_eq!(h.nodes[s].core.anchor().map(|x| x.id), Some(aid));
    let dst = address(&h, d);
    let id = send(&mut h, s, dst, b"from a sleepy node", true);
    let back = |h: &Harness<Node>| !told(h, s, id).is_empty();
    assert!(h.run_until(h.now + secs(700), back), "no notice");
    assert_eq!(told(&h, s, id), [(NoticeKind::Arrived, 5)]);
    let sid = h.nodes[s].core.id();
    let passed = |t: &Trace| matches!(*t, Trace::NoticePassed { of, to, sleepy: true, .. } if of == id && to == sid);
    assert_eq!(traced(&h, a, passed), 1);
}

/// A sleepy node's anchor delivers it a message with the notify bit: the anchor
/// begins the arrived notice, and the origin is told (spec "Notices",
/// Where one begins).
#[test]
fn a_delivery_to_a_sleepy_node_brings_an_arrived_notice() {
    let (o, a, s) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, false, 31),
        node(300.0, false, 32),
        node(330.0, true, 33),
    ]);
    h.link(o, a);
    h.link(a, s);
    h.start_at(s, common::at(10));
    h.run_until(common::at(1000), |_| false);
    let dst = address(&h, s);
    let id = send(&mut h, o, dst, b"for a sleepy node", true);
    let back = |h: &Harness<Node>| !told(h, o, id).is_empty();
    assert!(h.run_until(h.now + secs(700), back), "no notice");
    assert_eq!(told(&h, o, id), [(NoticeKind::Arrived, 5)]);
    let begun =
        |t: &Trace| matches!(*t, Trace::NoticeBegun { of, kind: NoticeKind::Arrived } if of == id);
    assert_eq!(traced(&h, a, begun), 1);
    let bits = notify_bits(&h, a, id);
    assert!(
        !bits.is_empty() && bits.iter().all(|&x| x),
        "the delivery sets it: {bits:?}"
    );
}

/// M holds a message with the notify bit when it reboots into a new image:
/// the bit is kept, D gets it set, and the notice comes back; then M holds the
/// notice when it reboots again, and it is put back and passed on (spec
/// "Notices"; "Updates over the mesh", the install).
#[test]
fn the_ask_and_a_notice_are_kept_across_an_install() {
    let (o, m, d) = (0, 1, 2);
    let mut h = line();
    // M's frames to D, then to O, are lost while it holds each.
    let block = std::rc::Rc::new(std::cell::Cell::new(Some(d)));
    let b = block.clone();
    h.lose = Some(Box::new(move |_, from, to, _| {
        from == m && Some(to) == b.get()
    }));
    let dst = address(&h, d);
    let id = send(&mut h, o, dst, b"across two reboots", true);
    let held = |h: &Harness<Node>| h.nodes[m].core.holding().any(|x| x == id);
    assert!(h.run_until(h.now + secs(30), held), "M never held it");
    let left = swap(&mut h, m, relay(300.0, 2), secs(30));
    assert!(left.is_empty(), "all put back");
    block.set(Some(o));
    let notice = id.notice(NoticeKind::Arrived);
    let holds_notice = |h: &Harness<Node>| h.nodes[m].core.holding().any(|x| x == notice);
    assert!(
        h.run_until(h.now + secs(120), holds_notice),
        "M never held the notice"
    );
    assert!(
        notify_bits(&h, m, id).iter().all(|&x| x),
        "the notify bit kept"
    );
    let left = swap(&mut h, m, relay(300.0, 2), secs(30));
    assert!(left.is_empty(), "all put back");
    block.set(None);
    let back = |h: &Harness<Node>| !told(h, o, id).is_empty();
    assert!(h.run_until(h.now + secs(120), back), "no notice");
    assert_eq!(told(&h, o, id), [(NoticeKind::Arrived, 5)]);
}

/// Beyond D nobody is: D returns the message to M, and M to O, each
/// return asking as the message came (spec "Notices", "Return to parent").
/// No delivery queue held it, so no notice comes.
#[test]
fn a_return_carries_the_ask() {
    let (o, m, d) = (0, 1, 2);
    let mut h = line();
    let id = send(
        &mut h,
        o,
        (pos(3_000.0), NodeId([9; 6])),
        b"no way on",
        true,
    );
    h.run_for(secs(60));
    let (mid, oid) = (h.nodes[m].core.id(), h.nodes[o].core.id());
    let returned = |i: usize, to: NodeId| {
        traced(
            &h,
            i,
            |t| matches!(*t, Trace::ReturnedToParent { msg_id, to: p, .. } if msg_id == id && p == to),
        )
    };
    assert_eq!((returned(d, mid), returned(m, oid)), (1, 1));
    for i in [o, m, d] {
        let bits = notify_bits(&h, i, id);
        assert!(!bits.is_empty() && bits.iter().all(|&a| a), "{i}: {bits:?}");
    }
    assert!(told(&h, o, id).is_empty());
}
