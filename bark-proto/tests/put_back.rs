//! What a node holds at its reboot into a new image is put back where it
//! was, and the node carries on with it as if it had not been away
//! (spec "Updates over the mesh", the install): a forward keeps its count
//! and its parent, the application's own message stays its own, given
//! back to its application with its tag as at any time, and a copy from
//! the parent after the reboot is known by its record.

mod common;

use bark_proto::node::{NodeFacts, Numbers};
use bark_proto::radio::MIN_PREAMBLE_SYMBOLS;
use bark_proto::wire::{Ack, NoticeKind, Outcome, Packet};
use bark_proto::{
    AppCommand, AppEvent, Config, Duration, Frame, HeldAt, MsgId, Node, NodeId, Position, Trace,
    Why, MAX_FRAME,
};
use common::{at, secs, swap, Harness};

/// A position `east` metres from a point in Kyiv.
fn pos(east: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(lat, lon + east / (m_per_deg * lat.to_radians().cos()))
}

fn relay(east: f64, seed: u64) -> Node {
    Node::new(
        Config {
            node: NodeFacts {
                position: pos(east),
                ..NodeFacts::DEFAULT
            },
            numbers: Numbers {
                boot_listen: secs(5),
                ..Numbers::DEFAULT
            },
            ..Config::default()
        },
        seed,
    )
}

/// P, M and D in a line, 300 m apart, each hearing the next.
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

/// P sends a message to `dst`; run until M holds it.
fn sent_to_m(h: &mut Harness<Node>, dst: (Position, NodeId)) -> MsgId {
    let payload = b"across a reboot";
    h.command(
        0,
        AppCommand::Send {
            notify: false,
            dst_pos: dst.0,
            dst_id: dst.1,
            payload,
            tag: 0,
        },
    );
    let id = MsgId::of(dst.0, dst.1, payload);
    let held = |h: &Harness<Node>| h.nodes[1].core.holding().any(|x| x == id);
    assert!(h.run_until(h.now + secs(30), held), "M never held it");
    id
}

fn traced(h: &Harness<Node>, node: usize, f: impl Fn(&Trace) -> bool) -> usize {
    h.nodes[node].traces.iter().filter(|(_, t)| f(t)).count()
}

/// M holds a forward from P when it reboots. Back, it hands it to D with
/// the next count it would have sent, 2, not 1 as for a message of its
/// own; D, where the search runs out, returns it, and M returns it to P,
/// its parent, as it would have without the reboot, rather than end the
/// search itself.
#[test]
fn a_forward_carried_across_a_reboot_keeps_its_count_and_its_parent() {
    let mut h = line();
    let (p, m, d) = (0, 1, 2);
    // Beyond D, where nobody is: every search ends.
    let id = sent_to_m(&mut h, (pos(3_000.0), NodeId([9; 6])));
    let left = swap(&mut h, m, relay(300.0, 2), secs(59));
    assert!(left.is_empty(), "all put back");
    let (pid, did) = (h.nodes[p].core.id(), h.nodes[d].core.id());
    let forwarded = |h: &Harness<Node>| {
        traced(
            h,
            m,
            |t| matches!(t, Trace::Forwarded { msg_id, to, hops: 2, .. } if *msg_id == id && *to == did),
        ) == 1
    };
    assert!(
        h.run_until(h.now + secs(60), forwarded),
        "not handed to D with count 2"
    );
    let returned = |h: &Harness<Node>| {
        traced(
            h,
            m,
            |t| matches!(t, Trace::ReturnedToParent { msg_id, to, .. } if *msg_id == id && *to == pid),
        ) == 1
    };
    assert!(h.run_until(h.now + secs(60), returned), "not returned to P");
    let ended_at_m = traced(
        &h,
        m,
        |t| matches!(t, Trace::Dropped { msg_id, .. } if *msg_id == id),
    );
    assert_eq!(ended_at_m, 0, "its search ended at M");
}

/// M's application sends its own message to D, with a tag and its notify
/// bit, and M reboots before D takes it. M puts it back as its
/// application's own, under the record it kept, offering its application
/// nothing meanwhile; it hands it to D, and the arrived notice reaches
/// M's application with the tag it was sent with (spec "Updates over the
/// mesh", the install; "Notices").
#[test]
fn the_applications_own_message_put_back_is_handed_on_and_told_with_its_tag() {
    let mut h = line();
    let (m, d) = (1, 2);
    let dst = (h.nodes[d].core.config().node.position, h.nodes[d].core.id());
    let id = own(&mut h, m, dst, true);
    let left = swap(&mut h, m, relay(300.0, 2), secs(59));
    assert!(left.is_empty(), "all put back");
    let held: Vec<_> = h.nodes[m].core.held(h.now).map(|x| x.at).collect();
    assert_eq!(held, [HeldAt::Own { tag: 5 }]);
    assert!(h.nodes[m].core.knows(id), "its record kept");
    let arrived = |h: &Harness<Node>| {
        h.nodes[d]
            .app
            .iter()
            .any(|(_, e)| *e == AppEvent::Message { msg_id: id })
    };
    assert!(h.run_until(h.now + secs(60), arrived), "never arrived");
    let told = |h: &Harness<Node>| {
        h.nodes[m].app.iter().any(|(_, e)| {
            *e == AppEvent::Notice {
                msg_id: id,
                kind: NoticeKind::Arrived,
                tag: 5,
            }
        })
    };
    assert!(h.run_until(h.now + secs(120), told), "no arrived notice");
}

/// M's own message to where nobody is, put back after its reboot: D, the
/// only neighbour nearer, takes it and returns it, and M gives it back to
/// its application for no way with the tag it was sent with (spec "Return
/// to parent"; "Updates over the mesh", the install).
#[test]
fn the_applications_own_message_put_back_is_given_back_for_no_way_with_its_tag() {
    let mut h = line();
    let m = 1;
    let id = own(&mut h, m, (pos(3_000.0), NodeId([9; 6])), false);
    let left = swap(&mut h, m, relay(300.0, 2), secs(59));
    assert!(left.is_empty(), "all put back");
    let given = |h: &Harness<Node>| given_back(h, m, id);
    assert!(h.run_until(h.now + secs(120), |h| !given(h).is_empty()));
    assert_eq!(given(&h), [(Why::NoWay, 5)]);
}

/// A sleepy node S sends its own message to its anchor R, which never
/// hears it, and S reboots. Back, S hands it to R again; R refuses it,
/// and S gives it back to its application busy with the tag it was sent
/// with (spec "A sleepy node's own message"; "Updates over the mesh", the
/// install).
#[test]
fn a_sleepy_nodes_own_message_put_back_is_given_back_busy_with_its_tag() {
    // On battery, with the boot's listen a sleepy node has.
    let sleepy = |seed| {
        let node = NodeFacts {
            position: pos(50.0),
            ..NodeFacts::DEFAULT
        };
        Node::new(
            Config {
                node,
                ..Config::default()
            },
            seed,
        )
    };
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![(relay(0.0, 75), true), (sleepy(76), false)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1_000), |_| false);
    assert!(h.accepts(s));
    // The anchor does not hear the DATA; the test answers for it.
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        from == s && to == r && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let dst = (h.nodes[r].core.config().node.position, h.nodes[r].core.id());
    let id = own(&mut h, s, dst, false);
    let before = datas(&h, s);
    let left = swap(&mut h, s, sleepy(76), secs(59));
    assert!(left.is_empty(), "all put back");
    let again = |h: &Harness<Node>| datas(h, s) > before;
    assert!(h.run_until(h.now + secs(600), again), "not sent again");
    h.run_for(Duration::from_millis(500));
    let refusal = Ack {
        msg_id: id.wire(),
        from: h.nodes[r].core.id(),
        to: h.nodes[s].core.id(),
        outcome: Outcome::Refused(4),
    };
    let mut frame = Frame {
        channel: h.resting(s).expect("listening"),
        preamble_symbols: MIN_PREAMBLE_SYMBOLS,
        len: 0,
        bytes: [0; MAX_FRAME],
    };
    frame.len = Packet::Ack(refusal).encode(&mut frame.bytes).unwrap() as u8;
    h.inject(r, frame);
    let given = |h: &Harness<Node>| given_back(h, s, id);
    assert!(h.run_until(h.now + secs(1), |h| !given(h).is_empty()));
    assert_eq!(given(&h), [(Why::Busy, 5)]);
}

/// Node `i`'s application sends its own message to `dst`, with tag 5.
fn own(h: &mut Harness<Node>, i: usize, dst: (Position, NodeId), notify: bool) -> MsgId {
    let payload = b"my own";
    h.command(
        i,
        AppCommand::Send {
            notify,
            dst_pos: dst.0,
            dst_id: dst.1,
            payload,
            tag: 5,
        },
    );
    MsgId::of(dst.0, dst.1, payload)
}

/// What node `i`'s application was given back of `id`: why, and the tag.
fn given_back(h: &Harness<Node>, i: usize, id: MsgId) -> Vec<(Why, u8)> {
    h.nodes[i]
        .app
        .iter()
        .filter_map(|(_, e)| match *e {
            AppEvent::GivenBack {
                msg_id, why, tag, ..
            } if msg_id == id => Some((why, tag)),
            _ => None,
        })
        .collect()
}

/// The DATA frames node `i` has sent.
fn datas(h: &Harness<Node>, i: usize) -> usize {
    h.nodes[i]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .count()
}

/// M takes a message from P, but its ACK is lost, and M reboots. P sends
/// the same packet again; M, back, knows it by the record it kept,
/// answers it, and the message goes on once: D gets one copy, and nothing
/// is dropped.
#[test]
fn the_same_message_again_from_the_parent_is_not_taken_twice() {
    let mut h = line();
    let (p, m, d) = (0, 1, 2);
    let (pid, mid) = (h.nodes[p].core.id(), h.nodes[m].core.id());
    let mut lost = false;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let ack =
            matches!(Packet::decode(bytes), Ok(Packet::Ack(a)) if a.from == mid && a.to == pid);
        let lose = ack && from == 1 && to == 0 && !lost;
        lost |= lose;
        lose
    }));
    let dst = (h.nodes[d].core.config().node.position, h.nodes[d].core.id());
    let id = sent_to_m(&mut h, dst);
    swap(&mut h, m, relay(300.0, 2), secs(2));
    let arrived = |h: &Harness<Node>| {
        h.nodes[d]
            .app
            .iter()
            .filter(|(_, e)| *e == AppEvent::Message { msg_id: id })
            .count()
    };
    assert!(
        h.run_until(h.now + secs(60), |h| arrived(h) == 1),
        "never arrived"
    );
    h.run_until(h.now + secs(120), |_| false);
    assert_eq!(arrived(&h), 1, "arrived twice");
    let copies = traced(
        &h,
        m,
        |t| matches!(t, Trace::Forwarded { msg_id, .. } if *msg_id == id),
    );
    assert_eq!(copies, 1, "M sent it on twice");
    let repeated = h.nodes[p].sent.iter().filter(
        |(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(x)) if x.msg_id() == id),
    );
    assert!(repeated.count() >= 2, "P never sent it again");
    for n in &h.nodes {
        let dropped = n
            .traces
            .iter()
            .any(|(_, t)| matches!(t, Trace::Dropped { msg_id, .. } if *msg_id == id));
        assert!(!dropped, "dropped");
    }
}
