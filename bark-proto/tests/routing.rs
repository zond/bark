//! Routing between relays (spec "Routing", "Hand-over"), driven through
//! real bytes on the test medium. Every relay's application can send; a
//! message to a relay itself (its own ID) is delivered to its application.

mod common;

use bark_proto::node::{NodeFacts, Numbers, Switches};
use bark_proto::store::Role;
use bark_proto::tables::budget::{hold, BAN};
use bark_proto::tables::neighbours::{Neighbour, Neighbours};
use bark_proto::wire::HeartbeatRole;
use bark_proto::wire::{Ack, Outcome, Packet, ACK_LEN};
use bark_proto::{
    AppCommand, AppEvent, Config, DropReason, Duration, Instant, MsgId, Node, NodeId, Position,
    Refused, Trace, Why,
};
use common::{ch, secs, Harness};

/// A position `east`, `north` metres from a point in Kyiv.
fn pos(east: f64, north: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(
        lat + north / m_per_deg,
        lon + east / (m_per_deg * lat.to_radians().cos()),
    )
}

/// The first rotation is a full rotation in the design
/// (spec "Channel at boot"); a short one keeps the tests quick and changes
/// nothing after it.
fn relay(east: f64, north: f64, seed: u64) -> Node {
    Node::new(
        Config {
            node: NodeFacts {
                position: pos(east, north),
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

fn core(h: &Harness<Node>, i: usize) -> &Node {
    &h.nodes[i].core
}

fn position(h: &Harness<Node>, i: usize) -> Position {
    core(h, i).config().node.position
}

fn knows(h: &Harness<Node>, a: usize, b: usize) -> bool {
    let target = position(h, b);
    core(h, a).neighbours().any(|n| n.position == target)
}

/// Run until every linked pair knows each other (spec "Heartbeat": within
/// a node's first rotation), and the first rotations' quick heartbeats
/// are over, so that the tests see the network as it runs.
fn discover(h: &mut Harness<Node>, pairs: &[(usize, usize)]) {
    let pairs = pairs.to_vec();
    let found = h.run_until(Instant::ZERO + secs(600), |h| {
        pairs.iter().all(|&(a, b)| knows(h, a, b) && knows(h, b, a))
    });
    assert!(found, "neighbours not discovered");
    let c = Config::default();
    let burst = c.numbers.heartbeat_max
        + bark_proto::node::heartbeat_lag(&c).mul(bark_proto::CHANNELS as u64)
        + bark_proto::node::burst_tail(&c);
    let quiet = h.now.max(Instant::ZERO + burst);
    h.run_until(quiet, |_| false);
}

fn build(nodes: Vec<Node>, links: &[(usize, usize)]) -> Harness<Node> {
    let mut h = Harness::new(nodes);
    for &(a, b) in links {
        h.link(a, b);
    }
    discover(&mut h, links);
    h
}

/// Relay `from`'s application sends `text` to relay `to` itself.
fn send(h: &mut Harness<Node>, from: usize, to: usize, text: &[u8]) -> MsgId {
    let (dst_pos, dst_id) = (position(h, to), core(h, to).id());
    h.command(
        from,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id,
            payload: text,
            tag: 0,
        },
    );
    MsgId::of(dst_pos, dst_id, text)
}

/// What relay `i`'s application was given back of message `id`: why,
/// and the tag it was sent with.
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

/// The ID of a node no test builds.
const NOBODY: NodeId = NodeId([9; 6]);

fn messages(h: &Harness<Node>, i: usize, id: MsgId) -> usize {
    h.nodes[i]
        .app
        .iter()
        .filter(|(_, e)| matches!(e, AppEvent::Message { msg_id, .. } if *msg_id == id))
        .count()
}

fn traces(h: &Harness<Node>, i: usize) -> Vec<Trace> {
    h.nodes[i].traces.iter().map(|(_, t)| *t).collect()
}

fn delivered(h: &Harness<Node>, i: usize, id: MsgId) -> bool {
    messages(h, i, id) > 0
}

/// How many returns of `id` node `at` made to its parent `to`.
fn returns_to(h: &Harness<Node>, at: usize, id: MsgId, to: NodeId) -> usize {
    traces(h, at)
        .iter()
        .filter(|t| matches!(t, Trace::ReturnedToParent { msg_id, to: p, .. } if *msg_id == id && *p == to))
        .count()
}

/// Whether node `at` returned `id` to its parent `to`.
fn returned_to(h: &Harness<Node>, at: usize, id: MsgId, to: NodeId) -> bool {
    returns_to(h, at, id, to) > 0
}

/// Relay `x`'s application sends `d` one short message after another,
/// each as soon as `x` takes it, until relay `f`, `x`'s only neighbour,
/// refuses one (spec "Receiving DATA"): `f`'s send queue is then full, as
/// long as `f`'s own frames are lost.
fn fill(h: &mut Harness<Node>, x: usize, f: usize, d: usize) {
    let refused = |h: &Harness<Node>| {
        traces(h, f)
            .iter()
            .any(|t| matches!(t, Trace::Refused { .. }))
    };
    for k in 0u16.. {
        assert!(
            h.accepts(x) || h.run_until(h.now + secs(5), |h| h.accepts(x)),
            "{x} took no message"
        );
        send(h, x, d, &k.to_be_bytes());
        // Until `x` may send again, or `f` refuses this one.
        h.run_until(h.now + Duration::from_millis(200), refused);
        if h.run_until(h.now + secs(5), |h| refused(h) || h.accepts(x)) && refused(h) {
            return;
        }
    }
}

/// Four relays; the greedy choice at O, X, is a dead end. X has no
/// neighbour but its parent, so it returns the message
/// (spec "Return to parent"); O takes its next candidate, Y, which reaches D.
///
/// ```text
///         X            D (1000, 0)
///        /            /
///       O ---------- Y
/// ```
#[test]
fn dead_end_returns_to_parent_and_parent_tries_next() {
    let (o, x, y, d) = (0, 1, 2, 3);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 1),
            relay(400.0, 100.0, 2),
            relay(300.0, -300.0, 3),
            relay(1000.0, 0.0, 4),
        ],
        &[(o, x), (o, y), (y, d)],
    );
    let id = send(&mut h, o, d, b"around the gap");
    assert!(
        h.run_until(h.now + secs(10), |h| delivered(h, d, id)),
        "not delivered"
    );
    let name = |i| core(&h, i).id();
    assert!(returned_to(&h, x, id, name(o)));
    let forwards: Vec<_> = traces(&h, o)
        .into_iter()
        .filter_map(|t| match t {
            Trace::Forwarded { msg_id, to, .. } if msg_id == id => Some(to),
            _ => None,
        })
        .collect();
    assert_eq!(
        forwards,
        vec![name(x), name(y)],
        "nearest first, then the next"
    );
    // The origin's application is told nothing (`docs/core-interface.md`,
    // "Application").
    assert!(h.nodes[o].app.is_empty());
    assert_eq!(messages(&h, d, id), 1);
    for i in [o, x, y, d] {
        assert!(
            !traces(&h, i)
                .iter()
                .any(|t| matches!(t, Trace::Dropped { .. })),
            "relay {i} dropped"
        );
    }
}

/// A relay that has had the message, and holds none of it now, answers
/// seen to a copy offered by a node it did not hand the message to, and
/// that node goes on with its own search (spec "Receiving DATA" case 6,
/// "The ACK"). O, P and Q all hear each other; only R reaches D.
///
/// O → P → Q → O: O handed it to P, not to Q, so O answers Q seen and
/// keeps nothing. Q marks O tried, has nothing left and returns it to P,
/// and P to O. O moves on to R, and R delivers to D.
#[test]
fn a_relay_that_had_the_message_answers_seen_and_the_sender_goes_on() {
    let (o, p, q, r, d) = (0, 1, 2, 3, 4);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 11),
            relay(600.0, 100.0, 12),
            relay(500.0, -150.0, 13),
            relay(100.0, 300.0, 14),
            relay(2000.0, 0.0, 15),
        ],
        &[(o, p), (o, q), (p, q), (o, r), (r, d)],
    );
    let id = send(&mut h, o, d, b"bounce");
    assert!(
        h.run_until(h.now + secs(10), |h| delivered(h, d, id)),
        "not delivered"
    );
    let name = |i| core(&h, i).id();
    let returned = |at: usize, to: usize| returned_to(&h, at, id, name(to));
    assert_eq!(forwards(&h, o, id), vec![name(p), name(r)]);
    assert_eq!(forwards(&h, p, id), vec![name(q)]);
    assert_eq!(forwards(&h, q, id), vec![]);
    assert!(seen(&h, q, id, o) && seen_at(&h, o, id));
    assert!(returned(q, p) && returned(p, o));
    assert_eq!(messages(&h, d, id), 1);
    no_drops(&h);
}

/// Relay `i` was answered seen by relay `by` for message `id`.
fn seen(h: &Harness<Node>, i: usize, id: MsgId, by: usize) -> bool {
    let by = core(h, by).id();
    traces(h, i).contains(&Trace::Seen { msg_id: id, by })
}

/// Relay `i` answered seen to a copy of message `id`.
fn seen_at(h: &Harness<Node>, i: usize, id: MsgId) -> bool {
    traces(h, i).contains(&Trace::Copy {
        msg_id: id,
        returned: false,
        merged: false,
        seen: true,
    })
}

/// The drops of message `id` at relay `i`, by reason.
fn drops(h: &Harness<Node>, i: usize, id: MsgId) -> Vec<DropReason> {
    traces(h, i)
        .into_iter()
        .filter_map(|t| match t {
            Trace::Dropped { msg_id, reason } if msg_id == id => Some(reason),
            _ => None,
        })
        .collect()
}

/// Relay `i` dropped message `id` once, for `reason`, and nothing else
/// was dropped anywhere.
fn only_dropped_at(h: &Harness<Node>, i: usize, id: MsgId, reason: DropReason) {
    for j in 0..h.nodes.len() {
        let expected = if j == i { vec![reason] } else { vec![] };
        assert_eq!(drops(h, j, id), expected, "relay {j}: {:?}", traces(h, j));
    }
}

/// The forwards of message `id` at relay `i`, in order.
fn forwards(h: &Harness<Node>, i: usize, id: MsgId) -> Vec<NodeId> {
    traces(h, i)
        .into_iter()
        .filter_map(|t| match t {
            Trace::Forwarded { msg_id, to, .. } if msg_id == id => Some(to),
            _ => None,
        })
        .collect()
}

fn no_drops(h: &Harness<Node>) {
    for i in 0..h.nodes.len() {
        assert!(
            !traces(h, i)
                .iter()
                .any(|t| matches!(t, Trace::Dropped { .. })),
            "relay {i} dropped: {:?}",
            traces(h, i)
        );
    }
}

/// A relay that had the message earlier in the same search, and holds
/// none of it, answers seen to the copy a later relay offers it, and the
/// search comes back to it by returns (spec "Receiving DATA" case 6).
///
/// W → Y → C → X. X offers Y, which handed the message to C and not to X: Y
/// answers seen and X marks Y tried. X goes on to Z, a dead end, and
/// returns to C, which returns to Y. Y goes on to E, which reaches D.
///
/// ```text
///   W - Y - C          D (far east)
///       |\  |          |
///       E  \|          E
///            X - Z
/// ```
#[test]
fn an_earlier_relay_answers_seen_and_the_search_comes_back_by_returns() {
    let (w, y, c, x, z, e, d) = (0, 1, 2, 3, 4, 5, 6);
    // One at a time: seven relays at once would overflow a test's stack.
    let at = [
        (0.0, 0.0),
        (600.0, 0.0),
        (900.0, 200.0),
        (800.0, -200.0),
        (100.0, -400.0),
        (500.0, 300.0),
        (10_000.0, 0.0),
    ];
    let nodes = (0..).zip(at).map(|(i, (e, n))| relay(e, n, 111 + i));
    let mut h = build(
        nodes.collect(),
        &[(w, y), (y, c), (y, x), (c, x), (x, z), (y, e), (e, d)],
    );
    let id = send(&mut h, w, d, b"its own search");
    assert!(
        h.run_until(h.now + secs(20), |h| delivered(h, d, id)),
        "not delivered: X {:?}",
        traces(&h, x)
    );
    let name = |i| core(&h, i).id();
    assert_eq!(forwards(&h, x, id), vec![name(z)]);
    assert_eq!(forwards(&h, y, id), vec![name(c), name(e)]);
    assert!(seen(&h, x, id, y) && seen_at(&h, y, id));
    assert_eq!(messages(&h, d, id), 1);
    no_drops(&h);
}

/// A neighbour whose hand-over failed, and which never had the message,
/// later offers it here and is answered seen (spec "Receiving DATA" case
/// 6): X's first nine frames to Y are lost, three hand-overs with Y's bans
/// waited out between them, and the third demotes Y
/// (spec "Neighbour table") and moves X on. Y stays untried, so X moves on
/// to Z, and Z hands it to Y, which offers it to X. X holds none of it and
/// never handed it to Y: X answers seen, and Y, marking X tried, goes on to
/// E, which reaches D.
///
/// ```text
///   E - Y - X          D (far east)
///   |    \  |
///   D     Z-+
/// ```
#[test]
fn a_neighbour_whose_hand_over_failed_goes_on_when_it_offers() {
    let (x, y, z, e, d) = (0, 1, 2, 3, 4);
    let mut h = build(
        vec![
            relay(500.0, 0.0, 121),
            relay(600.0, 300.0, 122),
            relay(400.0, -300.0, 123),
            relay(300.0, 400.0, 124),
            relay(10_000.0, 0.0, 125),
        ],
        &[(x, y), (x, z), (z, y), (y, e), (e, d)],
    );
    let mut lost = 0;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let data = (from, to) == (x, y) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)));
        let lose = data && lost < 9;
        lost += usize::from(lose);
        lose
    }));
    let id = send(&mut h, x, d, b"failed, not taken");
    assert!(
        h.run_until(h.now + secs(30), |h| delivered(h, d, id)),
        "lost: X {:?} Y {:?}",
        traces(&h, x),
        traces(&h, y)
    );
    h.run_for(secs(10));
    let name = |i| core(&h, i).id();
    assert_eq!(forwards(&h, x, id), vec![name(z)]);
    assert_eq!(forwards(&h, z, id), vec![name(y)]);
    assert_eq!(forwards(&h, y, id), vec![name(e)]);
    assert!(seen(&h, y, id, x) && seen_at(&h, x, id));
    assert_eq!(messages(&h, d, id), 1);
    no_drops(&h);
    assert!((0..5).all(|i| core(&h, i).holding().next().is_none()));
}

/// A split heals at a sender that waits. X's hand-over to
/// Y succeeds but every ACK is lost, so X counts it failed, bans Y and
/// waits for the ban. Y searches too, finds a dead end through P and
/// returns the message to X while X still holds its copy: the two merge
/// (spec "Receiving DATA" case 4). When the ban ends X offers it to Y
/// again; Y has nothing left and returns it, and that packet, from the
/// neighbour X is handing it to, ends X's hand-over (case 5) and marks Y
/// tried. X goes on to Z, which reaches D. One copy, and nothing dropped.
///
/// The frames are full and X retries at once, so X's three attempts end
/// within 3 × (138.6 + 100) = 716 ms of its first frame's start; Y's
/// first two frames to P are lost, so Y's return comes after that, from
/// 1075 ms, within X's ban. Each relay has its own home channel, none
/// samples other channels (spec "Busy estimate"), and P has just sent a
/// heartbeat, so P hears every frame Y sends it.
///
#[test]
fn a_split_heals_at_a_sender_that_waits() {
    use bark_proto::wire::MAX_PAYLOAD;
    let (x, y, p, z, d) = (0, 1, 2, 3, 4);
    let relay_with = |east, north, seed, config: Config, home| {
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(east, north),
                    ..config.node
                },
                numbers: Numbers {
                    boot_listen: secs(5),
                    ..config.numbers
                },
                switches: Switches {
                    home_override: Some(ch(home)),
                    ..config.switches
                },
            },
            seed,
        )
    };
    let listening = Config {
        numbers: Numbers {
            sweep_interval: secs(3600),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let at_once = Config {
        numbers: Numbers {
            retry_backoff: Duration::ZERO,
            ..listening.numbers
        },
        ..listening
    };
    let mut h = build(
        vec![
            relay_with(500.0, 0.0, 131, at_once, 1),
            relay_with(800.0, 300.0, 132, listening, 2),
            relay_with(900.0, 700.0, 133, listening, 3),
            relay_with(700.0, -300.0, 134, listening, 4),
            relay_with(10_000.0, 0.0, 135, listening, 5),
        ],
        &[(x, y), (y, p), (x, z), (z, d)],
    );
    let [nx, ny, np, nz] = [x, y, p, z].map(|i| core(&h, i).id());
    let (mut moved_on, mut to_p) = (false, 0);
    h.lose = Some(Box::new(move |_, _, to, bytes| {
        match Packet::decode(bytes) {
            Ok(Packet::Data(d)) => {
                moved_on |= (d.src_hop, d.dst_hop) == (nx, nz);
                let lose = to == p && (d.src_hop, d.dst_hop) == (ny, np) && to_p < 2;
                to_p += usize::from(lose);
                lose
            }
            Ok(Packet::Ack(a)) => !moved_on && (a.from, a.to) == (ny, nx),
            _ => false,
        }
    }));
    // Start just as P sends a heartbeat: its next is at least 5 s off
    // (spec "Heartbeat"), so P is home for all of Y's frames.
    let beats = h.nodes[p].sent.len();
    let beat = |h: &Harness<Node>| {
        h.nodes[p].sent[beats..]
            .iter()
            .any(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
    };
    assert!(h.run_until(h.now + secs(20), beat));
    let id = send(&mut h, x, d, &[b's'; MAX_PAYLOAD]);
    let name = |h: &Harness<Node>, i| core(h, i).id();
    let nx = name(&h, x);
    assert!(h.run_until(h.now + secs(20), |h| {
        delivered(h, d, id) && returned_to(h, y, id, nx)
    }));
    h.run_for(secs(10));
    assert_eq!(forwards(&h, x, id), vec![name(&h, y), name(&h, z)]);
    assert_eq!(forwards(&h, y, id), vec![name(&h, p)]);
    assert_eq!(returns_to(&h, y, id, nx), 2);
    assert_eq!(messages(&h, d, id), 1);
    no_drops(&h);
}

/// A split heals at a sender that holds on until the demotion. X's
/// hand-over to Y is taken, but Y's ACKs are lost for
/// two hand-overs: X counts two failures, which do not yet
/// demote Y, and waits for each ban. Y holds the message meanwhile, its
/// own frames to E lost. X's third offer carries the count of the first,
/// nothing having succeeded since, so Y answers it as it answered the
/// first, a retransmission of the packet it took (spec "Receiving DATA"
/// case 3), and X's hand-over ends with Y tried. One copy, which Y hands
/// to E once its link is back, and Z is never tried. Demoted at two, Y
/// would have let the message go to Z while Y carried it too.
///
/// ```text
///   X - Y - E          D (far east)
///    \                 |
///     Z ---------------+
/// ```
#[test]
fn a_split_heals_at_a_sender_that_holds_on_until_the_demotion() {
    let (x, y, z, e, d) = (0, 1, 2, 3, 4);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 171),
            relay(600.0, 100.0, 172),
            relay(400.0, -300.0, 173),
            relay(1_200.0, 0.0, 174),
            relay(10_000.0, 0.0, 175),
        ],
        &[(x, y), (x, z), (y, e), (e, d), (z, d)],
    );
    let [nx, ny, ne] = [x, y, e].map(|i| core(&h, i).id());
    // A hand-over's ACKs are less than a ban apart; Y may miss an offer
    // of X's while it sends to E.
    let (mut failing, mut last) = (0, None::<bark_proto::Instant>);
    h.lose = Some(Box::new(move |now, _, _, bytes| {
        if let Some(names) = ack_names(bytes) {
            if names != (ny, nx) {
                return false;
            }
            if last.is_none_or(|t| now.since(t) >= BAN) {
                failing += 1;
            }
            last = Some(now);
            return failing <= 2;
        }
        data_names(bytes) == Some((ny, ne)) && failing <= 2
    }));
    let id = send(&mut h, x, d, b"held on");
    assert!(
        h.run_until(h.now + secs(30), |h| delivered(h, d, id)),
        "lost: X {:?} Y {:?}",
        traces(&h, x),
        traces(&h, y)
    );
    h.run_for(secs(10));
    let name = |i| core(&h, i).id();
    assert_eq!(forwards(&h, x, id), vec![name(y)]);
    assert_eq!(forwards(&h, y, id), vec![name(e)]);
    assert!(data_times(&h, x, z, id).is_empty(), "moved on to Z");
    let runs = handovers(&data_times(&h, x, y, id));
    assert_eq!(runs.iter().map(Vec::len).collect::<Vec<_>>(), vec![3, 3, 1]);
    let gap = runs[1][0].since(runs[0][2]);
    assert!(gap >= BAN && gap < BAN + secs(1), "{gap:?}");
    let gap = runs[2][0].since(runs[1][2]);
    assert!(gap >= hold(2) && gap < hold(2) + secs(1), "{gap:?}");
    assert!(!traces(&h, x).contains(&Trace::Demoted { neighbour: name(y) }));
    assert!(!traces(&h, y)
        .iter()
        .any(|t| matches!(t, Trace::Copy { msg_id, .. } if *msg_id == id)));
    assert_eq!(messages(&h, d, id), 1);
    no_drops(&h);
}

/// A message holds on to a neighbour that answers this relay. Every DATA
/// of A from O to F1 is lost three hand-overs long;
/// between A's failures F1 takes Q's messages from O, which reset its
/// failure count (spec "Neighbour table"), so it is never demoted. A
/// waits out each ban and is offered to F1 again, never to P, the only
/// other candidate, and F1 takes it once its frames get through: F1
/// hears O, so going round it would only take the message the long way.
///
/// ```text
///   Q - P - O - F1 - D
/// ```
#[test]
fn a_message_holds_on_while_the_neighbour_answers_this_relay() {
    let (o, f1, d, p, q) = (0, 1, 2, 3, 4);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 261),
            relay(400.0, 0.0, 262),
            relay(800.0, 0.0, 263),
            relay(-400.0, 0.0, 264),
            relay(-800.0, 0.0, 265),
        ],
        &[(o, f1), (f1, d), (p, o), (q, p)],
    );
    let a = send(&mut h, o, d, b"ours");
    let mut lost = 0;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let ours = (from, to) == (o, f1)
            && matches!(Packet::decode(bytes), Ok(Packet::Data(x)) if x.msg_id() == a);
        let lose = ours && lost < 9;
        lost += usize::from(lose);
        lose
    }));
    let (start, mut others) = (h.now, Vec::new());
    for (at, text) in [(300, b"one"), (3_000, b"two"), (5_500, b"six")] {
        h.run_until(start + Duration::from_millis(at), |_| false);
        others.push(send(&mut h, q, d, text));
    }
    assert!(
        h.run_until(h.now + secs(40), |h| delivered(h, d, a)),
        "O {:?}",
        traces(&h, o)
    );
    h.run_for(secs(5));
    let name = |i| core(&h, i).id();
    let failed: Vec<bool> = traces(&h, o)
        .iter()
        .filter_map(|t| match t {
            Trace::HandOverFailed {
                msg_id, moves_on, ..
            } if *msg_id == a => Some(*moves_on),
            _ => None,
        })
        .collect();
    assert!(failed.len() >= 3 && !failed.contains(&true), "{failed:?}");
    assert!(!traces(&h, o).contains(&Trace::Demoted {
        neighbour: name(f1)
    }));
    let runs = handovers(&data_times(&h, o, f1, a));
    let lens: Vec<usize> = runs.iter().map(Vec::len).collect();
    assert_eq!(lens.len(), failed.len() + 1, "{lens:?}");
    assert!(lens.ends_with(&[1]) && lens[..failed.len()].iter().all(|&n| n == 3));
    for b in &others[..2] {
        assert_eq!(forwards(&h, o, *b), vec![name(f1)], "{b:?}");
    }
    assert_eq!(forwards(&h, o, a), vec![name(f1)]);
    assert!(data_times(&h, o, p, a).is_empty(), "went round F1");
}

/// A kept neighbour is waited for when its ban has grown.
/// Every DATA from O to F1 is lost. A, O's own, fails at F1 and holds
/// on for the ban; B, from X through F2, reaches O within it and, F1
/// its only candidate, waits for the same ban. When it ends B goes
/// first, the more travelled (spec "Overload waits"), and its failure
/// bans F1 for two bans. A's ban is over but F1's has grown by a failure
/// that was not A's; F1 is not demoted, so A waits the grown ban out
/// rather than going round F1. B goes first again, and its failure, the
/// third in a row, demotes F1: only then does A choose afresh, F2, and
/// arrive.
///
/// ```text
///          F1 - W
///        /    \
///   X - F2 - O  D
///        \    /
///         (F2)
/// ```
#[test]
fn a_kept_neighbour_is_waited_for_when_its_ban_has_grown() {
    let (o, f1, f2, d, w, x) = (0, 1, 2, 3, 4, 5);
    // One at a time: built together, they would overflow a test's stack.
    let nodes = [
        (0.0, 0.0, 271),
        (400.0, 50.0, 272),
        (400.0, -100.0, 273),
        (800.0, 0.0, 274),
        (-400.0, 0.0, 275),
        (800.0, -400.0, 276),
    ]
    .into_iter()
    .map(|(e, n, seed)| relay(e, n, seed));
    let mut h = build(
        nodes.collect(),
        &[(o, f1), (o, f2), (f1, d), (f2, d), (f1, w), (x, f2)],
    );
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        (from, to) == (o, f1) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let a = send(&mut h, o, d, b"ours");
    let b = send(&mut h, x, w, b"theirs");
    assert!(
        h.run_until(h.now + secs(30), |h| delivered(h, d, a)),
        "O {:?}",
        traces(&h, o)
    );
    h.run_for(secs(10));
    let name = |i| core(&h, i).id();
    assert_eq!(forwards(&h, o, a), vec![name(f2)]);
    let a_runs = handovers(&data_times(&h, o, f1, a));
    let b_runs = handovers(&data_times(&h, o, f1, b));
    assert_eq!(a_runs.iter().map(Vec::len).collect::<Vec<_>>(), vec![3]);
    assert!(
        b_runs.len() >= 2 && b_runs[0].len() == 3 && b_runs[1].len() == 3,
        "{b_runs:?}"
    );
    let on = data_times(&h, o, f2, a)[0];
    // B's first frame came when A's ban ended, and its failure grew the
    // ban; B's second came when the grown ban ended, and A went to F2
    // only after that failure demoted F1.
    assert!(b_runs[0][0].since(a_runs[0][2]) >= BAN, "{b_runs:?}");
    assert!(b_runs[1][0].since(b_runs[0][2]) >= hold(2), "{b_runs:?}");
    assert!(
        on > b_runs[1][2] && on.since(b_runs[1][2]) < secs(1),
        "{on:?} {b_runs:?}"
    );
    assert!(traces(&h, o).contains(&Trace::Demoted {
        neighbour: name(f1)
    }));
    assert_eq!(messages(&h, d, a), 1);
}

/// A relay whose full delivery queue frees well within a message's time:
/// its own messages, which fill it, are kept 400 s, and a message waiting
/// for a place there has 600 s on its way (spec "Receiving DATA",
/// "Delivery queue").
fn brief(config: Config) -> Config {
    Config {
        numbers: Numbers {
            delivery_ttl: secs(400),
            ..config.numbers
        },
        ..config
    }
}

/// A relay at `east`, `north` with `config`, its position aside.
fn relay_with(east: f64, north: f64, seed: u64, config: Config) -> Node {
    Node::new(
        Config {
            node: NodeFacts {
                position: pos(east, north),
                ..config.node
            },
            numbers: Numbers {
                boot_listen: secs(5),
                ..config.numbers
            },
            ..config
        },
        seed,
    )
}

/// The DATA in `bytes`, by sender and receiver, if it is one.
fn data_names(bytes: &[u8]) -> Option<(NodeId, NodeId)> {
    match Packet::decode(bytes) {
        Ok(Packet::Data(d)) => Some((d.src_hop, d.dst_hop)),
        _ => None,
    }
}

/// The ACK in `bytes`, by its sender and the one it answers, if it is one.
fn ack_names(bytes: &[u8]) -> Option<(NodeId, NodeId)> {
    match Packet::decode(bytes) {
        Ok(Packet::Ack(a)) => Some((a.from, a.to)),
        _ => None,
    }
}

/// How often relay `i` returned message `id` to its parent.
fn returns(h: &Harness<Node>, i: usize, id: MsgId) -> usize {
    traces(h, i)
        .iter()
        .filter(|t| matches!(t, Trace::ReturnedToParent { msg_id, .. } if *msg_id == id))
        .count()
}

/// A child returns the message to a parent that gave up on it, and the
/// return ends there (spec "Receiving DATA" case 6, "Return to parent").
/// P's hand-over to C is taken, but C's ACKs are lost, so P, once it has
/// waited for C's bans and failed a third time, which demotes C, moves on
/// to S. S hands it to C while C is still offering it to S, so C takes it
/// as S's return; C has nothing left and returns it to P, which holds none
/// of it. C never ACKed P, so it is not among the neighbours P handed the
/// message to: P answers seen, and C, with nowhere else to go, drops the
/// return. T, which reaches D, is never tried: the copy S carried merged
/// into C's, and the one P gave up on was the last. The cost is nine ACKs
/// lost in a row on one link while the other copy comes back over it. C's
/// patience, 80 attempts, keeps its hand-over to S under way, 10 s, while P
/// waits out two bans and three hand-overs, 6 s.
///
/// ```text
///       C              D (far east)
///      / \             |
///     P - S            |
///      \               |
///       T -------------+
/// ```
#[test]
fn a_return_to_a_parent_that_gave_up_on_the_child_ends_there() {
    let (p, c, s, t, d) = (0, 1, 2, 3, 4);
    let hasty = Config {
        numbers: Numbers {
            retry_backoff: Duration::ZERO,
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let patient = Config {
        numbers: Numbers {
            hop_attempts: 80,
            ..hasty.numbers
        },
        ..hasty
    };
    // One at a time: built together, they would overflow a test's stack.
    let nodes = [
        (0.0, 0.0, 141, hasty),
        (600.0, 100.0, 142, patient),
        (500.0, -150.0, 143, Config::default()),
        (300.0, 400.0, 144, Config::default()),
        (10_000.0, 0.0, 145, Config::default()),
    ]
    .into_iter()
    .map(|(e, n, seed, config)| relay_with(e, n, seed, config));
    let mut h = build(nodes.collect(), &[(p, c), (p, s), (p, t), (c, s), (t, d)]);
    let [np, nc, ns] = [p, c, s].map(|i| core(&h, i).id());
    let mut p_moved = false;
    h.lose = Some(Box::new(move |_, _, _, bytes| {
        if let Some(names) = data_names(bytes) {
            p_moved |= names == (np, ns);
            return names == (nc, ns);
        }
        ack_names(bytes) == Some((nc, np)) && !p_moved
    }));
    let id = send(&mut h, p, d, b"gave up");
    let ended = |h: &Harness<Node>| drops(h, c, id) == [DropReason::ReturnSeen];
    assert!(
        h.run_until(h.now + secs(30), ended),
        "the return did not end at C: P {:?} C {:?}",
        traces(&h, p),
        traces(&h, c)
    );
    h.run_for(secs(10));
    let name = |i| core(&h, i).id();
    assert_eq!(forwards(&h, p, id), vec![name(s)]);
    assert_eq!(forwards(&h, s, id), vec![name(c)]);
    assert_eq!(returns(&h, c, id), 0, "the return was not taken");
    assert!(seen(&h, c, id, p) && seen_at(&h, p, id));
    assert!(!delivered(&h, d, id), "no copy was left to reach D");
    only_dropped_at(&h, c, id, DropReason::ReturnSeen);
    assert!((0..5).all(|i| core(&h, i).holding().next().is_none()));
}

/// A parent offers the message again to a child it forgot, and the child
/// answers seen (spec "Receiving DATA" case 6). P's
/// message is for L, a leaf of Q's that is not there, and Q's delivery
/// queue is full of its own messages for L. P's DATA to Q are lost at
/// first, so after three failed hand-overs, which demote Q, P's queued
/// message counts Q tried and moves on to C, a dead end, which returns it
/// (spec "Next hop"). Q's link is then back: P offers the returned copy
/// to Q, its last resort, and Q refuses it (spec "Delivery queue"), which
/// lifts the demotion. P would go round Q, but no other is left, so P
/// waits for Q's bans (spec "Overload waits", "Next hop"). C is meanwhile
/// out of P's hearing long enough for its entry to expire at P, and P's
/// at C, and each comes back into a new slot, which clears the mark that
/// the one handed the other the message (spec "Message records"). P, told
/// by Q to wait, goes round Q and offers the message to C again. For C,
/// P is now a node it did not hand the message to: C answers seen, and P
/// marks C tried. Q's link fails again: three failures demote Q, the
/// message counts it tried, and P, the origin, has nothing left to try
/// and gives it back (spec "Return to parent").
///
/// Heartbeats every 1 to 2 s make the rotation 19.5 s and the expiry
/// three rotations, 58.5 s (spec "Neighbour table"), so the test runs in
/// minutes, not hours.
#[test]
fn a_child_offered_the_message_again_by_a_parent_it_forgot_answers_seen() {
    use bark_proto::tables::delivery::DELIVERY_QUEUE;
    let (p, c, q) = (0, 1, 2);
    let quick = Config {
        numbers: Numbers {
            heartbeat_min: secs(1),
            heartbeat_max: secs(2),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    // One at a time: built together, they would overflow a test's stack.
    let nodes = [
        (0.0, 0.0, 151, quick),
        (-300.0, 100.0, 152, quick),
        (400.0, 0.0, 153, brief(quick)),
    ]
    .into_iter()
    .map(|(e, n, seed, config)| relay_with(e, n, seed, config));
    let mut h = build(nodes.collect(), &[(p, c), (p, q)]);
    let lost = std::rc::Rc::new(std::cell::Cell::new(true));
    let losing = lost.clone();
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        losing.get() && (from, to) == (p, q) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let (pq, l) = (position(&h, q), NodeId([7; 6]));
    let to_l = |h: &mut Harness<Node>, from: usize, text: &[u8]| {
        h.command(
            from,
            AppCommand::Send {
                notify: false,
                dst_pos: pq,
                dst_id: l,
                payload: text,
                tag: 0,
            },
        );
        MsgId::of(pq, l, text)
    };
    for k in 0..DELIVERY_QUEUE as u8 {
        to_l(&mut h, q, &[b'q', k]);
    }
    let id = to_l(&mut h, p, b"forgotten");
    let name = |h: &Harness<Node>, i| core(h, i).id();
    let back = |h: &Harness<Node>| returns(h, c, id) == 1;
    assert!(h.run_until(h.now + secs(10), back), "C did not return it");
    let returned_at = h.now;
    lost.set(false);
    h.unlink(p, c);
    let nq = name(&h, q);
    let refused = |h: &Harness<Node>| {
        traces(h, p)
            .iter()
            .any(|t| matches!(t, Trace::TurnedAway { msg_id, by } if *msg_id == id && *by == nq))
    };
    assert!(
        h.run_until(h.now + secs(10), refused),
        "Q did not refuse it"
    );
    let expiry = secs(59);
    h.run_for(expiry + secs(1));
    let nc = name(&h, c);
    assert!(
        !core(&h, p).neighbours().any(|n| n.id == nc),
        "C did not expire at P"
    );
    assert!(core(&h, p).holding().any(|m| m == id), "P waits for Q");
    h.link(p, c);
    let back_in = |h: &Harness<Node>| core(h, p).neighbours().any(|n| n.id == nc);
    assert!(h.run_until(h.now + secs(60), back_in), "C not heard again");
    lost.set(true);
    let offered_again = |h: &Harness<Node>| seen(h, p, id, c);
    assert!(
        h.run_until(h.now + secs(300), offered_again),
        "P did not offer C again, or C did not answer seen: P {:?}",
        traces(&h, p)
    );
    assert!(h.now > returned_at + expiry);
    let dropped = |h: &Harness<Node>| !drops(h, p, id).is_empty();
    assert!(
        h.run_until(h.now + secs(30), dropped),
        "P did not give it back"
    );
    h.run_for(secs(1));
    assert_eq!(forwards(&h, p, id), vec![nc]);
    assert_eq!(returns(&h, c, id), 1);
    assert!(seen_at(&h, c, id));
    only_dropped_at(&h, p, id, DropReason::GivenBack);
    assert!(!traces(&h, c)
        .iter()
        .any(|t| matches!(t, Trace::Dropped { .. })));
}

/// A copy with a count already seen is not a retransmission, and a return
/// from a child that never ACKed is answered seen (spec "Receiving DATA"
/// cases 3 and 6). X's hand-over to Y is taken, but Y's ACKs are lost, so
/// X, once Y has failed three times and is demoted, moves on to Z. Y and Z
/// are dead ends and return it, Y after X has handed it to Z, and Z after
/// Y, with the count Y's return raised X's highest to. Y never ACKed X, so
/// X, holding none, answers Y seen, and Y drops the copy it carried; Z's is
/// a return from a child, and Z's count is not the last packet's, so X goes
/// on with its search, to W, which reaches D. The message arrives once.
///
/// ```text
///       Y              D (far east)
///      /               |
///     X - Z            |
///      \               |
///       W -------------+
/// ```
#[test]
fn a_copy_with_a_count_already_seen_is_not_a_retransmission() {
    let (x, y, z, w, d) = (0, 1, 2, 3, 4);
    let hasty = Config {
        numbers: Numbers {
            retry_backoff: Duration::ZERO,
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let patient = Config {
        numbers: Numbers {
            hop_attempts: 20,
            ..hasty.numbers
        },
        ..hasty
    };
    // One at a time: built together, they would overflow a test's stack.
    let nodes = [
        (0.0, 0.0, 161, hasty),
        (600.0, 100.0, 162, patient),
        (500.0, -150.0, 163, patient),
        (300.0, 400.0, 164, Config::default()),
        (10_000.0, 0.0, 165, Config::default()),
    ]
    .into_iter()
    .map(|(e, n, seed, config)| relay_with(e, n, seed, config));
    let mut h = build(nodes.collect(), &[(x, y), (x, z), (x, w), (w, d)]);
    let [nx, ny, nz] = [x, y, z].map(|i| core(&h, i).id());
    let (mut x_moved, mut y_back) = (false, false);
    h.lose = Some(Box::new(move |_, _, _, bytes| {
        if let Some(names) = data_names(bytes) {
            x_moved |= names == (nx, nz);
            if names == (ny, nx) {
                y_back |= x_moved;
                return !x_moved;
            }
            return names == (nz, nx) && !y_back;
        }
        ack_names(bytes) == Some((ny, nx)) && !x_moved
    }));
    let id = send(&mut h, x, d, b"seen before");
    assert!(
        h.run_until(h.now + secs(30), |h| delivered(h, d, id)),
        "lost: X {:?}",
        traces(&h, x)
    );
    // Z's return.
    h.run_for(secs(10));
    let name = |i| core(&h, i).id();
    assert_eq!(forwards(&h, x, id), vec![name(z), name(w)]);
    assert_eq!((returns(&h, y, id), returns(&h, z, id)), (0, 1));
    assert!(seen(&h, y, id, x) && seen_at(&h, x, id));
    assert_eq!(messages(&h, d, id), 1);
    // The copy Y carried, which X had not handed it.
    only_dropped_at(&h, y, id, DropReason::ReturnSeen);
    assert!((0..5).all(|i| core(&h, i).holding().next().is_none()));
}

/// A return cannot go back and forth between a parent and a child that
/// both hold none of the message. P's only neighbour C takes P's
/// hand-over, but its ACKs are lost, so P counts it failed and bans C;
/// with no other candidate the message waits in P's queue for the ban.
/// C, a dead end, returns it meanwhile, and the copies merge at P
/// (spec "Receiving DATA" case 4). C never ACKed it, so it is untried, and P
/// hands it to C again when the ban ends. For C, P
/// took its return, so P has the message from it and this is P's return
/// (spec "Message records"): C, with nothing left to try, returns it; P
/// has now tried C and gives it back. Two returns, and nothing more on
/// the air.
#[test]
fn a_return_does_not_go_back_and_forth() {
    let (p, c) = (0, 1);
    let patient = Config {
        numbers: Numbers {
            hop_attempts: 20,
            retry_backoff: Duration::ZERO,
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    // One at a time: built together, they would overflow a test's stack.
    let nodes = [
        (0.0, 0.0, 171, Config::default()),
        (400.0, 0.0, 172, patient),
    ]
    .into_iter()
    .map(|(e, n, seed, config)| relay_with(e, n, seed, config));
    let mut h = build(nodes.collect(), &[(p, c)]);
    let [np, nc] = [p, c].map(|i| core(&h, i).id());
    // C's return waits until P has given up: after P's third frame and
    // its ACK timeout, 100 ms.
    let (mut offers, mut open_at) = (0, None);
    h.lose = Some(Box::new(move |now, _, _, bytes| match data_names(bytes) {
        Some(n) if n == (np, nc) => {
            offers += 1;
            if offers == 3 {
                open_at = Some(now + Duration::from_millis(150));
            }
            false
        }
        Some(n) if n == (nc, np) => open_at.is_none_or(|t| now < t),
        _ => offers <= 3 && ack_names(bytes) == Some((nc, np)),
    }));
    let (dst_pos, text) = (pos(5_000.0, 0.0), b"back and forth");
    h.command(
        p,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id: NOBODY,
            payload: text,
            tag: 0,
        },
    );
    let id = MsgId::of(dst_pos, NOBODY, text);
    h.run_for(secs(60));
    let datas = |from: usize, to: NodeId| {
        h.nodes[from]
            .sent
            .iter()
            .filter(|(_, f)| matches!(data_names(f.payload()), Some((_, d)) if d == to))
            .count()
    };
    assert_eq!(forwards(&h, p, id), vec![nc]);
    assert_eq!(returns(&h, c, id), 2);
    assert_eq!(datas(p, nc), 4, "three unanswered, then one taken");
    let back = Trace::Copy {
        msg_id: id,
        returned: true,
        merged: false,
        seen: false,
    };
    assert!(
        traces(&h, c).contains(&back),
        "P's second offer is a return"
    );
    let dropped = Trace::Dropped {
        msg_id: id,
        reason: DropReason::GivenBack,
    };
    assert_eq!(traces(&h, p).iter().filter(|t| **t == dropped).count(), 1);
    assert!(core(&h, p).holding().next().is_none());
    assert!(core(&h, c).holding().next().is_none());
}

/// A split met by the search coming back. X's message is for L, a leaf of
/// P's that is not there, and P's delivery queue is full of its own
/// messages for L, so P refuses it (spec "Delivery queue") and Y, P's only
/// neighbour but its parent, waits for each ban to end
/// (spec "Overload waits"). X's hand-over to Y was taken, but Y's ACKs were
/// lost, so X counts it failed, three times, each after Y's ban has ended,
/// the third demoting Y, leaves Y untried and moves on to Z, a dead end,
/// which returns it. X then hands it to Y again, with a higher count. Y
/// holds its copy, so it only ACKs (spec "Receiving DATA" case 4): the two
/// copies merge, one round trip more than had Y's first ACK come through,
/// and nothing is lost. Once P's messages expire, P takes Y's.
///
/// ```text
///   X - Y - P
///   |
///   Z
/// ```
#[test]
fn a_split_met_again_merges() {
    use bark_proto::tables::delivery::DELIVERY_QUEUE;
    let (x, y, z, p) = (0, 1, 2, 3);
    let hasty = Config {
        numbers: Numbers {
            retry_backoff: Duration::ZERO,
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    // One at a time: built together, they would overflow a test's stack.
    let nodes = [
        (0.0, 0.0, 181, hasty),
        (400.0, 0.0, 182, Config::default()),
        (300.0, -300.0, 183, Config::default()),
        (800.0, 0.0, 184, brief(Config::default())),
    ]
    .into_iter()
    .map(|(e, n, seed, config)| relay_with(e, n, seed, config));
    let mut h = build(nodes.collect(), &[(x, y), (x, z), (y, p)]);
    let (pp, l) = (position(&h, p), NodeId([7; 6]));
    let to_l = |h: &mut Harness<Node>, from: usize, text: &[u8]| {
        h.command(
            from,
            AppCommand::Send {
                notify: false,
                dst_pos: pp,
                dst_id: l,
                payload: text,
                tag: 0,
            },
        );
        MsgId::of(pp, l, text)
    };
    for k in 0..DELIVERY_QUEUE as u8 {
        to_l(&mut h, p, &[b'p', k]);
    }
    let [nx, ny, nz] = [x, y, z].map(|i| core(&h, i).id());
    let mut x_moved = false;
    h.lose = Some(Box::new(move |_, _, _, bytes| {
        x_moved |= data_names(bytes) == Some((nx, nz));
        ack_names(bytes) == Some((ny, nx)) && !x_moved
    }));
    let id = to_l(&mut h, x, b"merged");
    let name = |h: &Harness<Node>, i| core(h, i).id();
    let again = |h: &Harness<Node>| forwards(h, x, id).len() == 2;
    assert!(
        h.run_until(h.now + secs(20), again),
        "X {:?} Y {:?}",
        traces(&h, x),
        traces(&h, y)
    );
    assert_eq!(forwards(&h, x, id), vec![name(&h, z), name(&h, y)]);
    assert_eq!(returns(&h, z, id), 1);
    let acks = h.nodes[y]
        .sent
        .iter()
        .filter(|(_, f)| ack_names(f.payload()) == Some((ny, nx)))
        .count();
    assert!(acks >= 2, "Y took X's first offer, and answered the second");
    assert!(traces(&h, y)
        .iter()
        .any(|t| matches!(t, Trace::TurnedAway { msg_id, .. } if *msg_id == id)));
    assert!(core(&h, x).holding().next().is_none());
    assert_eq!(core(&h, y).holding().filter(|m| *m == id).count(), 1);
    let queued = |h: &Harness<Node>| {
        h.nodes[p]
            .traces
            .iter()
            .any(|(_, t)| matches!(t, Trace::Queued { msg_id, .. } if *msg_id == id))
    };
    assert!(h.run_until(h.now + secs(700), queued), "P never took it");
    h.run_for(secs(1));
    assert_eq!(forwards(&h, y, id), vec![name(&h, p)]);
    assert_eq!(returns(&h, y, id), 0);
    // P's own messages expire in its queue; nothing else ends.
    for i in [x, y, z] {
        assert!(!traces(&h, i)
            .iter()
            .any(|t| matches!(t, Trace::Dropped { .. })));
    }
}

/// With D unreachable, the same search ends at the origin, which gives
/// the message back to its application: no way (spec "Return to parent").
#[test]
fn search_without_owner_ends_at_the_origin() {
    let (o, p, q) = (0, 1, 2);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 21),
            relay(600.0, 100.0, 22),
            relay(500.0, -150.0, 23),
            relay(2000.0, 0.0, 24),
        ],
        &[(o, p), (o, q), (p, q)],
    );
    let id = send(&mut h, o, 3, b"nowhere");
    assert!(
        h.run_until(h.now + secs(10), |h| !given_back(h, o, id).is_empty()),
        "not given back at the origin"
    );
    assert_eq!(given_back(&h, o, id), [(Why::NoWay, 0)]);
    assert_eq!(drops(&h, o, id), [DropReason::GivenBack]);
    // It keeps the record, so a copy still out ends here
    // (spec "Return to parent").
    assert!(core(&h, o).knows(id));
    for i in [p, q] {
        assert!(
            !traces(&h, i)
                .iter()
                .any(|t| matches!(t, Trace::Dropped { .. })),
            "relay {i} dropped"
        );
    }
}

/// Why a message given back for no way is offered again only as a new
/// one, with another ID (spec "Sending", Given back): O keeps its record,
/// and so does P, O's only neighbour. The same message offered again is
/// given back at once, no way, and nothing goes on the air
/// (`docs/core-interface.md`, "Application"). A new message is searched,
/// and comes back.
#[test]
fn a_message_given_back_for_no_way_is_searched_again_only_as_a_new_one() {
    let (o, p) = (0, 1);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 181),
            relay(400.0, 0.0, 182),
            relay(5000.0, 0.0, 183),
        ],
        &[(o, p)],
    );
    let first = send(&mut h, o, 2, b"nowhere");
    let back = |id| move |h: &Harness<Node>| !given_back(h, o, id).is_empty();
    assert!(h.run_until(h.now + secs(10), back(first)));
    assert!(core(&h, p).knows(first), "P keeps its record");
    assert!(h.run_until(h.now + secs(10), |h| h.accepts(o)));
    let frames = h.nodes[o].sent.len();
    let again = send(&mut h, o, 2, b"nowhere");
    assert_eq!(again, first);
    assert_eq!(given_back(&h, o, first), [(Why::NoWay, 0); 2]);
    h.run_for(secs(10));
    let data = h.nodes[o].sent[frames..]
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .count();
    assert_eq!(data, 0, "not searched again");
    assert_eq!(given_back(&h, o, first).len(), 2);
    assert!(core(&h, p).holding().next().is_none());
    assert!(core(&h, o).holding().next().is_none());
    let new = send(&mut h, o, 2, b"nowhere, sealed anew");
    assert!(h.run_until(h.now + secs(10), back(new)));
    assert_eq!(given_back(&h, o, new), [(Why::NoWay, 0)]);
}

/// A split ends at an origin that gave its message back for no way. O
/// hands its message to N, whose ACKs are all lost: N has it, O does not
/// know. N's way on, M, is gone, so N holds the message until it demotes
/// M. O meanwhile demotes N, goes on through P, a dead end, and gives the
/// message back, no way. When N's copy then comes back, O still has the
/// record and answers it as one that has arrived: one ACK, no frame more
/// (spec "Return to parent", "Receiving DATA" case 1).
#[test]
fn a_copy_returned_after_a_no_way_ends_at_the_origin() {
    let (o, n, p, m) = (0, 1, 2, 3);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 191),
            relay(400.0, 0.0, 192),
            relay(0.0, 400.0, 193),
            relay(800.0, 0.0, 194),
            relay(20_000.0, 0.0, 195),
        ],
        &[(o, n), (o, p), (n, m)],
    );
    h.kill(m);
    let id = send(&mut h, o, 4, b"split");
    let to_o = core(&h, o).id();
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        (from, to) == (n, o)
            && matches!(Packet::decode(bytes), Ok(Packet::Ack(a)) if a.msg_id == id.wire())
    }));
    assert!(h.run_until(h.now + secs(30), |h| !given_back(h, o, id).is_empty()));
    assert_eq!(given_back(&h, o, id), [(Why::NoWay, 0)]);
    assert!(
        core(&h, n).holding().any(|x| x == id),
        "N still holds its copy"
    );
    let given = h.now;
    let back = |h: &Harness<Node>| {
        h.nodes[n].traces.iter().any(|(t, x)| {
            *t > given && matches!(x, Trace::ReturnedToParent { msg_id, to, .. } if *msg_id == id && *to == to_o)
        })
    };
    assert!(h.run_until(h.now + secs(60), back), "N's copy came back");
    let since = h.now;
    h.run_for(secs(30));
    let data_after = |i: usize| {
        h.nodes[i]
            .sent
            .iter()
            .filter(|(t, f)| {
                *t > since
                    && matches!(Packet::decode(f.payload()), Ok(Packet::Data(d)) if d.msg_id() == id)
            })
            .count()
    };
    assert_eq!((data_after(o), data_after(n), data_after(p)), (0, 0, 0));
    for i in 0..4 {
        assert!(
            !drops(&h, i, id)
                .iter()
                .any(|r| matches!(r, DropReason::WrongHopCap | DropReason::HopCap)),
            "relay {i}: {:?}",
            drops(&h, i, id)
        );
    }
    assert_eq!(given_back(&h, o, id).len(), 1);
    assert!(core(&h, o).holding().next().is_none());
    assert!(core(&h, n).holding().next().is_none());
}

/// D's first ACK is lost; A retransmits with the same count
/// (spec "Hop count"). D takes it for a copy (spec "Receiving DATA" case
/// 3), ACKs it and does not deliver it again.
#[test]
fn a_retransmission_is_acked_and_not_delivered_twice() {
    let (a, d) = (0, 1);
    let mut h = build(vec![relay(0.0, 0.0, 31), relay(400.0, 0.0, 32)], &[(a, d)]);
    let mut lost = 0;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let ack = from == d && to == a && bytes.len() == ACK_LEN && lost == 0;
        lost += usize::from(ack);
        ack
    }));
    let id = send(&mut h, a, d, b"once");
    let sent = |h: &Harness<Node>| {
        traces(h, a)
            .iter()
            .any(|t| matches!(t, Trace::Forwarded { msg_id, .. } if *msg_id == id))
    };
    assert!(h.run_until(h.now + secs(5), sent), "never acknowledged");
    h.run_for(secs(5));
    assert_eq!(messages(&h, d, id), 1, "delivered once");
    let datas = h.nodes[a]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .count();
    let acks = h.nodes[d]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Ack(_))))
        .count();
    assert_eq!(
        (datas, acks),
        (2, 2),
        "a retransmission, and an ACK for each"
    );
    // The retransmission repeats the count.
    let counts: Vec<u32> = h.nodes[a]
        .sent
        .iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) => Some(d.hops),
            _ => None,
        })
        .collect();
    assert_eq!(counts, vec![1, 1]);
}

/// O, M, D in a line. O's message to D fails at M three times, each failure
/// banning M, and the third demotes it (spec "Neighbour table"). The
/// message held for M through its demotion, so it counts M tried, and O,
/// its origin with no other neighbour, gives it back (spec "Next hop",
/// "Return to parent"). M stays a last resort for a message that has not
/// tried it: O's next message is handed to M and arrives.
#[test]
fn a_demoted_neighbour_is_the_last_resort() {
    let (o, m, d) = (0, 1, 2);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 61),
            relay(400.0, 0.0, 62),
            relay(800.0, 0.0, 63),
        ],
        &[(o, m), (m, d)],
    );
    let lost = std::rc::Rc::new(std::cell::Cell::new(true));
    let losing = lost.clone();
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        losing.get() && (from, to) == (o, m) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let id = send(&mut h, o, d, b"through anyway");
    let dropped = |h: &Harness<Node>| {
        traces(h, o)
            .iter()
            .any(|t| matches!(t, Trace::Dropped { msg_id, reason: DropReason::GivenBack } if *msg_id == id))
    };
    assert!(h.run_until(h.now + secs(20), dropped));
    assert!(traces(&h, o)
        .iter()
        .any(|t| matches!(t, Trace::Demoted { .. })));
    lost.set(false);
    assert!(h.run_until(h.now + hold(3) + secs(1), |h| h.accepts(o)));
    let next = send(&mut h, o, d, b"the last resort");
    assert!(
        h.run_until(h.now + secs(10), |h| delivered(h, d, next)),
        "{:?}",
        traces(&h, o)
    );
}

/// Packet RSSI of a link heard 2 dB above the test medium's noise
/// (`common::NOISE_DBM`, −121 dBm): a heartbeat gets through, but a
/// full-length frame would not ride out a fade (spec "Next hop").
const FAINT_DBM: i16 = -119;

/// The DATA frames relay `from` sent to relay `to`.
fn data_sent(h: &Harness<Node>, from: usize, to: usize) -> usize {
    let (a, b) = (core(h, from).id(), core(h, to).id());
    h.nodes[from]
        .sent
        .iter()
        .filter(|(_, f)| data_names(f.payload()) == Some((a, b)))
        .count()
}

/// O hears F, the neighbour nearest D, only faintly: F is no candidate
/// while M, heard well, is left (spec "Next hop").
///
/// ```text
///          F
///        .   \
///       O     D
///        \   /
///          M
/// ```
#[test]
fn a_faint_neighbour_is_not_chosen() {
    let (o, f, m, d) = (0, 1, 2, 3);
    let mut h = Harness::new(vec![
        relay(0.0, 0.0, 71),
        relay(700.0, 100.0, 72),
        relay(400.0, -200.0, 73),
        relay(1000.0, 0.0, 74),
    ]);
    let links = [(o, f), (o, m), (f, d), (m, d)];
    for (a, b) in links {
        h.link(a, b);
    }
    h.set_rssi(o, f, FAINT_DBM);
    discover(&mut h, &links);
    let id = send(&mut h, o, d, b"the strong way");
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, id)));
    let name = |i| core(&h, i).id();
    assert_eq!(forwards(&h, o, id), vec![name(m)]);
    assert_eq!(data_sent(&h, o, f), 0);
}

/// O's only way to D is F, heard faintly. F is the last resort: the
/// message goes through it (spec "Next hop"). F's ACK, heard as well as
/// the link now is, gives F margin.
///
/// ```text
///       O . F - D
/// ```
#[test]
fn a_faint_neighbour_is_the_last_resort_and_its_ack_counts() {
    let (o, f, d) = (0, 1, 2);
    let mut h = Harness::new(vec![
        relay(0.0, 0.0, 81),
        relay(400.0, 0.0, 82),
        relay(800.0, 0.0, 83),
    ]);
    let links = [(o, f), (f, d)];
    for (a, b) in links {
        h.link(a, b);
    }
    h.set_rssi(o, f, FAINT_DBM);
    discover(&mut h, &links);
    let target = position(&h, f);
    let margin = |h: &Harness<Node>| {
        let r = core(h, o);
        let n = r.neighbours().find(|n| n.position == target).unwrap();
        Neighbours::has_margin(n, r.busy().noise_floor_dbm(r.home()))
    };
    assert!(!margin(&h));
    let heartbeats = |h: &Harness<Node>| {
        h.nodes[o]
            .received
            .iter()
            .filter(|(_, b)| {
                matches!(Packet::decode(b), Ok(Packet::Heartbeat(hb)) if hb.short == target.short())
            })
            .count()
    };
    let id = send(&mut h, o, d, b"the only way");
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, id)));
    assert!(!margin(&h), "an ACK as faint as the heartbeats");
    let before = heartbeats(&h);
    h.set_rssi(o, f, -100);
    let id = send(&mut h, o, d, b"the link is better now");
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, id)));
    assert_eq!(heartbeats(&h), before, "no heartbeat of F heard meanwhile");
    assert!(margin(&h), "F's ACK was heard well");
    no_drops(&h);
}

/// W, O's nearest neighbour toward D, is carried: a next hop while its
/// entry is younger than its heartbeat interval, and after that a last
/// resort behind M, which stays put (spec "Next hop", "Nodes"). O
/// learns W's flag from a heartbeat put into its ear; W's own, which
/// would clear it, are kept from O meanwhile.
///
/// ```text
///          W
///        /   \
///       O     D
///        \   /
///          M
/// ```
#[test]
fn a_carried_neighbour_is_a_next_hop_only_while_fresh() {
    use bark_proto::node::heartbeat_interval;
    use bark_proto::radio::MIN_PREAMBLE_SYMBOLS;
    use bark_proto::wire::Heartbeat;
    use bark_proto::Frame;
    let (o, w, m, d) = (0, 1, 2, 3);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 101),
            relay(500.0, 100.0, 102),
            relay(400.0, -200.0, 103),
            relay(1000.0, 0.0, 104),
        ],
        &[(o, w), (o, m), (w, d), (m, d)],
    );
    let (w_id, m_id) = (core(&h, w).id(), core(&h, m).id());
    // W's own heartbeats, fixed, are kept from O; the carried one put
    // in W's mouth below gets through.
    let losing = std::rc::Rc::new(std::cell::Cell::new(true));
    let lose = losing.clone();
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        lose.get()
            && (from, to) == (w, o)
            && matches!(Packet::decode(bytes), Ok(Packet::Heartbeat(hb)) if !hb.carried)
    }));
    let carried = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: true,
        home: h.resting(w).unwrap(),
        formats: bark_proto::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: w_id,
        short: position(&h, w).short(),
        section: None,
    };
    let mut frame = Frame {
        channel: h.resting(o).unwrap(),
        preamble_symbols: MIN_PREAMBLE_SYMBOLS,
        len: 0,
        bytes: [0; bark_proto::MAX_FRAME],
    };
    frame.len = Packet::Heartbeat(carried).encode(&mut frame.bytes).unwrap() as u8;
    h.inject(w, frame);
    h.run_for(secs(1));
    assert!(core(&h, o).neighbours().any(|n| n.id == w_id && n.carried));

    let fresh = send(&mut h, o, d, b"while fresh");
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, fresh)));
    assert_eq!(forwards(&h, o, fresh), vec![w_id], "W, nearest D, fresh");

    // W's ACK refreshed its entry; its interval passes without a word.
    let interval = heartbeat_interval(w_id, core(&h, o).config());
    h.run_for(interval + secs(1));
    let stale = send(&mut h, o, d, b"stale");
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, stale)));
    assert_eq!(
        forwards(&h, o, stale),
        vec![m_id],
        "W stale: M, though farther"
    );

    // Heard again, W is a next hop again; and a last resort is still
    // the way when it is the only one.
    losing.set(false);
    h.run_until(h.now + secs(200), |h| {
        core(h, o).neighbours().any(|n| n.id == w_id && !n.carried)
    });
    h.inject(w, frame);
    h.run_for(secs(1));
    let again = send(&mut h, o, d, b"fresh again");
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, again)));
    assert_eq!(forwards(&h, o, again), vec![w_id]);
    no_drops(&h);
}

/// F1, O's nearest neighbour toward D, has its send queue full: X, whose
/// only neighbour it is, has handed it short messages for D until it
/// refused one, and F1's own frames are lost. F1 answers O's DATA with a
/// refusal (spec "Receiving DATA"), counting no failure against F1, and O
/// bans F1 for the wait it asks (spec "Bans"). O's own message goes
/// round F1 at once, to F2, as a forward does (spec "Bans", "Next hop");
/// once F1's queue moves and its ban is over, F1 is O's first choice
/// again.
///
/// ```text
///          F1
///        /    \
///       O      D
///        \    /
///          F2
/// ```
#[test]
fn a_refused_message_goes_round_and_the_ban_expires() {
    use bark_proto::tables::budget::BAN;
    let (o, f1, f2, d, x) = (0, 1, 2, 3, 4);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 71),
            relay(400.0, 50.0, 72),
            relay(400.0, -100.0, 73),
            relay(800.0, 0.0, 74),
            relay(400.0, 400.0, 75),
        ],
        &[(o, f1), (o, f2), (f1, d), (f2, d), (x, f1)],
    );
    let lost = std::rc::Rc::new(std::cell::Cell::new(true));
    let losing = lost.clone();
    h.lose = Some(Box::new(move |_, from, _, bytes| {
        losing.get() && from == f1 && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    fill(&mut h, x, f1, d);
    let name = |h: &Harness<Node>, i| core(h, i).id();
    let (n1, n2) = (name(&h, f1), name(&h, f2));
    let forwarded = |h: &Harness<Node>, id: MsgId| {
        h.nodes[o].traces.iter().find_map(|(t, tr)| match tr {
            Trace::Forwarded { msg_id, to, .. } if *msg_id == id => Some((*t, *to)),
            _ => None,
        })
    };
    let refusal = |h: &Harness<Node>, id: MsgId| {
        h.nodes[o].traces.iter().find_map(|(t, tr)| match tr {
            Trace::TurnedAway { msg_id, by } if *msg_id == id && *by == n1 => Some(*t),
            _ => None,
        })
    };

    let first = send(&mut h, o, d, b"first");
    assert!(h.run_until(h.now + secs(5), |h| refusal(h, first).is_some()));
    let refused_at = refusal(&h, first).unwrap();
    let p1 = position(&h, f1);
    let entry = *core(&h, o).neighbours().find(|n| n.position == p1).unwrap();
    assert_eq!(entry.fail_count, 0, "a refusal is no failure");
    assert!(entry.banned_until >= refused_at + BAN);
    let ban_ends = entry.banned_until;

    // The first goes round F1 to F2 before the ban ends, and arrives.
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, first)));
    let (at, to) = forwarded(&h, first).unwrap();
    assert_eq!(to, n2);
    assert!(at < ban_ends, "{at:?} {ban_ends:?}");

    // After the ban, and with F1's queue gone, F1 is first again.
    lost.set(false);
    h.run_until(ban_ends, |_| false);
    h.run_for(secs(120));
    let third = send(&mut h, o, d, b"third");
    assert!(h.run_until(h.now + secs(5), |h| delivered(h, d, third)));
    assert_eq!(forwarded(&h, third).map(|(_, to)| to), Some(n1));
}

/// P, O, F in a line. F's delivery queue is full of its own application's
/// messages for its leaf L, which is not there, so F refuses P's message
/// for L (spec "Receiving DATA", "Delivery queue"). F is the only
/// neighbour O has not tried, so the message waits in O's queue until F's
/// ban ends, and O offers it to F again then, once a ban; it is not
/// returned to P or dropped (spec "Return to parent"). Meanwhile O's queue
/// moves on: its own message for P goes out. Once F's messages expire, F
/// takes the waiting one.
#[test]
fn a_relay_with_only_banned_neighbours_waits_for_the_ban() {
    use bark_proto::tables::budget::BAN;
    use bark_proto::tables::delivery::DELIVERY_QUEUE;
    let (p, o, f) = (0, 1, 2);
    let mut h = build(
        vec![
            relay(-400.0, 0.0, 120),
            relay(0.0, 0.0, 121),
            relay_with(400.0, 0.0, 122, brief(Config::default())),
        ],
        &[(p, o), (o, f)],
    );
    let (pf, l) = (position(&h, f), NodeId([7; 6]));
    let to_l = |h: &mut Harness<Node>, from: usize, text: &[u8]| {
        h.command(
            from,
            AppCommand::Send {
                notify: false,
                dst_pos: pf,
                dst_id: l,
                payload: text,
                tag: 0,
            },
        );
        MsgId::of(pf, l, text)
    };
    for k in 0..DELIVERY_QUEUE as u8 {
        to_l(&mut h, f, &[b'f', k]);
    }
    let nf = core(&h, f).id();
    let offers_to_f = |h: &Harness<Node>, id: MsgId| {
        h.nodes[o]
            .sent
            .iter()
            .filter(|(_, fr)| {
                matches!(Packet::decode(fr.payload()), Ok(Packet::Data(q)) if q.dst_hop == nf && q.msg_id() == id)
            })
            .map(|(t, _)| *t)
            .collect::<Vec<_>>()
    };
    let ended = |h: &Harness<Node>, id: MsgId| {
        h.nodes.iter().any(|n| {
            n.traces.iter().any(|(_, tr)| {
                matches!(tr, Trace::Dropped { msg_id, .. } | Trace::ReturnedToParent { msg_id, .. } if *msg_id == id)
            })
        })
    };

    let first = to_l(&mut h, p, b"first");
    let refusals = |h: &Harness<Node>| {
        h.nodes[o]
            .traces
            .iter()
            .filter_map(|(t, tr)| match tr {
                Trace::TurnedAway { msg_id, by } if *msg_id == first && *by == nf => Some(*t),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(h.run_until(h.now + secs(5), |h| !refusals(h).is_empty()));
    let refused_at = refusals(&h)[0];
    h.run_for(Duration::from_millis(200));
    assert!(core(&h, o).holding().any(|m| m == first), "O let it go");
    assert!(!ended(&h, first), "returned or dropped for a ban");

    // Within the ban O's queue moves on.
    assert!(h.now < refused_at + BAN);
    let second = send(&mut h, o, p, b"second");
    assert!(h.run_until(h.now + secs(1), |h| delivered(h, p, second)));

    // Offered again once each ban has ended, and never within one.
    h.run_for(secs(30));
    let (offers, refused) = (offers_to_f(&h, first), refusals(&h));
    assert!(refused.len() >= 10, "{refused:?}");
    for r in refused.iter().filter(|r| **r + BAN + secs(1) < h.now) {
        let next = offers.iter().find(|t| *t > r).expect("offered again");
        assert!(*next >= *r + BAN, "offered again within the ban");
        assert!(*next < *r + BAN + secs(1), "not offered when the ban ended");
    }
    assert!(!ended(&h, first), "returned or dropped for a ban");

    // Once F's own messages expire, it takes the message.
    let queued = |h: &Harness<Node>| {
        h.nodes[f]
            .traces
            .iter()
            .any(|(_, t)| matches!(t, Trace::Queued { msg_id, .. } if *msg_id == first))
    };
    assert!(h.run_until(h.now + secs(700), queued), "F never took it");
    assert!(!ended(&h, first));
}

/// F, O's only neighbour, has its delivery queue full of its own
/// application's messages for its leaf L, which is not there, and so
/// refuses O's message for L (spec "Receiving DATA", "Delivery queue"). O
/// holds the message rather than drop it, says it takes no other, and
/// offers it again once each refusal's told wait has passed, as a forward
/// waits for its refuser's ban, and no later: refusals in a row do not
/// lengthen it (spec "Bans", "Next hop"; roadmap D285). Once F's messages
/// expire F takes it, and O's application may send again.
#[test]
fn a_relay_origin_alone_with_its_refuser_offers_once_a_told_wait() {
    use bark_proto::tables::budget::told;
    use bark_proto::tables::delivery::DELIVERY_QUEUE;
    let (o, f) = (0, 1);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 141),
            relay_with(400.0, 0.0, 142, brief(Config::default())),
        ],
        &[(o, f)],
    );
    let (pf, l) = (position(&h, f), NodeId([7; 6]));
    let to_l = |h: &mut Harness<Node>, from: usize, text: &[u8]| {
        h.command(
            from,
            AppCommand::Send {
                notify: false,
                dst_pos: pf,
                dst_id: l,
                payload: text,
                tag: 0,
            },
        );
        MsgId::of(pf, l, text)
    };
    for k in 0..DELIVERY_QUEUE as u8 {
        to_l(&mut h, f, &[b'f', k]);
    }
    let no = core(&h, o).id();
    // F's refusals of the message: when each was sent, and the wait it told.
    let refusals = |h: &Harness<Node>, id: MsgId| {
        h.nodes[f]
            .sent
            .iter()
            .filter_map(|(t, fr)| match Packet::decode(fr.payload()) {
                Ok(Packet::Ack(Ack {
                    outcome: Outcome::Refused(wait),
                    to,
                    msg_id,
                    ..
                })) if to == no && msg_id == id.wire() => Some((*t, told(wait))),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let offers = |h: &Harness<Node>, id: MsgId| {
        h.nodes[o]
            .sent
            .iter()
            .filter(|(_, fr)| matches!(Packet::decode(fr.payload()), Ok(Packet::Data(q)) if q.msg_id() == id))
            .map(|(t, _)| *t)
            .collect::<Vec<_>>()
    };

    let id = to_l(&mut h, o, b"held");
    assert!(h.run_until(h.now + secs(1), |h| !refusals(h, id).is_empty()));
    h.run_for(Duration::from_millis(100));
    assert!(core(&h, o).holding().any(|m| m == id), "O let it go");
    assert!(!h.accepts(o), "O takes a second message while it holds one");
    h.run_for(secs(300));
    let sent = offers(&h, id);
    let refused = refusals(&h, id);
    assert!(refused.len() >= 8, "{refused:?}");
    for (j, (at, wait)) in refused.iter().enumerate() {
        let Some(next) = sent.iter().find(|t| **t > *at) else {
            continue;
        };
        assert!(
            *next >= *at + *wait,
            "refusal {}: offered within its told wait",
            j + 1
        );
        // A listen before talk and the frame's air past the wait.
        let late = next.since(*at + *wait);
        assert!(
            late < secs(1),
            "refusal {}: offered again {late:?} after its told wait {wait:?}",
            j + 1
        );
    }
    let queued = |h: &Harness<Node>, id: MsgId| {
        h.nodes[f]
            .traces
            .iter()
            .any(|(_, t)| matches!(t, Trace::Queued { msg_id, .. } if *msg_id == id))
    };
    assert!(
        h.run_until(h.now + secs(400), |h| queued(h, id)),
        "F never took it"
    );
    h.run_for(secs(1));
    assert!(h.accepts(o));
    assert!(!traces(&h, o)
        .iter()
        .any(|t| matches!(t, Trace::Dropped { msg_id, .. } if *msg_id == id)));
}

/// O's only neighbour C is gone. O's own message fails its three
/// attempts there, which bans C (spec "Hand-over"), and
/// waits for each ban to be offered to C again, O taking no other message
/// meanwhile (spec "Return to parent"). The third failure demotes C, and
/// the message, having held for C through its demotion, counts C tried
/// (spec "Next hop"): O has nothing left to try, and gives it back to its
/// application for no neighbour, since no node ever took it; it is ready
/// again once C's ban has ended, long before C's entry expires (spec
/// "Bounds", "Return to parent"). Offered again at each readiness, as the
/// app does, it comes back each time after a ban that doubles, up to
/// 61 s: the bans pace the app, not a loop.
#[test]
fn a_relay_origin_whose_neighbour_is_gone_gives_back_at_its_demotion() {
    let (o, c) = (0, 1);
    let mut h = build(
        vec![relay(0.0, 0.0, 151), relay(400.0, 0.0, 152)],
        &[(o, c)],
    );
    h.kill(c);
    let gone = h.now;
    let id = send(&mut h, o, c, b"nobody answers");
    let dropped = Trace::Dropped {
        msg_id: id,
        reason: DropReason::GivenBack,
    };
    let offers = |h: &Harness<Node>| {
        h.nodes[o]
            .sent
            .iter()
            .filter(|(_, f)| {
                matches!(Packet::decode(f.payload()), Ok(Packet::Data(q)) if q.msg_id() == id)
            })
            .count()
    };
    h.run_for(BAN);
    assert!(!h.accepts(o));
    // Two bans and three hand-overs (spec "Bounds").
    assert!(h.run_until(gone + secs(15), |h| traces(h, o).contains(&dropped)));
    assert_eq!(offers(&h), 3 * 3);
    let nc = core(&h, c).id();
    assert!(
        core(&h, o).neighbours().any(|n| n.id == nc),
        "C not expired"
    );
    // Once C's ban, the third step of the ladder, has ended.
    assert!(h.run_until(h.now + hold(3) + secs(1), |h| h.accepts(o)));
    assert_eq!(given_back(&h, o, id), [(Why::NoNeighbour, 0)]);
    assert!(!core(&h, o).knows(id), "offered again, it is new");
    // The app offers it again whenever O is ready, until C's entry expires.
    let mut backs = vec![h.now];
    let end = gone + secs(380);
    while h.run_until(end, |h| h.accepts(o)) {
        assert_eq!(send(&mut h, o, c, b"nobody answers"), id);
        let n = given_back(&h, o, id).len();
        if !h.run_until(end, |h| given_back(h, o, id).len() > n) {
            break;
        }
        backs.push(h.now);
        assert_eq!(given_back(&h, o, id).last(), Some(&(Why::NoNeighbour, 0)));
    }
    let gaps: Vec<u64> = backs
        .windows(2)
        .map(|w| w[1].since(w[0]).as_micros() / 1_000_000)
        .collect();
    assert!(gaps.len() >= 3 && gaps.len() <= 12, "{gaps:?}");
    assert!(gaps.windows(2).all(|g| g[1] + 2 >= g[0]), "{gaps:?}");
    assert!(*gaps.last().unwrap() >= 50, "{gaps:?}");
    println!("given back every {gaps:?} s");
}

/// P, R, C, D in a line, and C is gone. R's only candidate fails and is
/// banned, longer after each failure, and R waits for each
/// ban rather than give up on C, until the third failure in a row
/// demotes it. The message held for C through its demotion counts C
/// tried (spec "Next hop"), so R's search ends as before: it returns the
/// message to P, which has no other neighbour and, as the origin, gives
/// it back to its application (spec "Return to parent").
#[test]
fn a_relay_whose_candidates_are_gone_returns_to_the_parent() {
    let (p, r, c, d) = (0, 1, 2, 3);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 131),
            relay(400.0, 0.0, 132),
            relay(800.0, 0.0, 133),
            relay(1200.0, 0.0, 134),
        ],
        &[(p, r), (r, c), (c, d)],
    );
    h.kill(c);
    let id = send(&mut h, p, d, b"no way on");
    let gone = |h: &Harness<Node>| {
        traces(h, p)
            .iter()
            .any(|t| matches!(t, Trace::Dropped { msg_id, .. } if *msg_id == id))
    };
    h.run_for(secs(4));
    assert!(!gone(&h), "P gave it back while C was banned");
    assert!(core(&h, r).holding().any(|m| m == id));
    assert!(
        h.run_until(h.now + secs(20), gone),
        "P did not give it back"
    );
    // P's ACK of the return, which R traces.
    h.run_for(secs(1));
    let name = |i| core(&h, i).id();
    assert!(returned_to(&h, r, id, name(p)));
    assert!(traces(&h, p).contains(&Trace::Dropped {
        msg_id: id,
        reason: DropReason::GivenBack
    }));
    assert_eq!(given_back(&h, p, id), [(Why::NoWay, 0)]);
}

/// P, O, M, D in a line, and the link from O to M works one way: O hears
/// M's heartbeats, M hears nothing from O. M stays live in O's table, its
/// heartbeats renewing it, and is O's only way on. P's message fails at
/// M three times, which demotes M; having held for M through its
/// demotion, the message counts M tried, so O's search ends and it goes
/// back to P, which gives it back, the origin with nothing left to try
/// (spec "Next hop", "Return to parent"). A second message tries M, its last
/// resort, once, and goes back the same way.
#[test]
fn a_one_way_link_left_as_the_only_candidate_ends_the_search_there() {
    let (p, o, m, d) = (0, 1, 2, 3);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 221),
            relay(400.0, 0.0, 222),
            relay(800.0, 0.0, 223),
            relay(1200.0, 0.0, 224),
        ],
        &[(p, o), (o, m), (m, d)],
    );
    h.lose = Some(Box::new(move |_, from, to, _| (from, to) == (o, m)));
    let nm = core(&h, m).id();
    let mut handovers_to_m = Vec::new();
    for text in [&b"one way"[..], &b"one way again"[..]] {
        assert!(h.run_until(h.now + secs(70), |h| h.accepts(p)));
        let id = send(&mut h, p, d, text);
        let dropped = |h: &Harness<Node>| {
            traces(h, p).contains(&Trace::Dropped {
                msg_id: id,
                reason: DropReason::GivenBack,
            })
        };
        assert!(
            h.run_until(h.now + secs(30), dropped),
            "O {:?}",
            traces(&h, o)
        );
        assert!(returned_to(&h, o, id, core(&h, p).id()));
        handovers_to_m.push(handovers(&data_times(&h, o, m, id)).len());
        assert!(core(&h, o).holding().next().is_none());
        assert!(core(&h, o).neighbours().any(|n| n.id == nm), "M expired");
    }
    assert_eq!(handovers_to_m, [3, 1]);
}

/// The same line, C gone, and a delivery TTL at P shorter than three
/// failed hand-overs and their bans. No message ends by age on its way
/// (spec "Overload waits"): R's copy waits for C's bans past
/// that time, until the demotion ends its wait, and is returned then; P,
/// with nothing left to try, gives it back.
#[test]
fn a_message_outlives_the_delivery_ttl_on_its_way() {
    let (p, r, c, d) = (0, 1, 2, 3);
    let short = secs(5);
    let mut h = build(
        vec![
            relay_with(
                0.0,
                0.0,
                131,
                Config {
                    numbers: Numbers {
                        delivery_ttl: short,
                        ..Numbers::DEFAULT
                    },
                    ..Config::default()
                },
            ),
            relay(400.0, 0.0, 132),
            relay(800.0, 0.0, 133),
            relay(1200.0, 0.0, 134),
        ],
        &[(p, r), (r, c), (c, d)],
    );
    h.kill(c);
    let start = h.now;
    let id = send(&mut h, p, d, b"timed");
    let returned = |h: &Harness<Node>| {
        traces(h, r)
            .iter()
            .any(|t| matches!(t, Trace::ReturnedToParent { msg_id, .. } if *msg_id == id))
    };
    h.run_until(start + short + secs(1), returned);
    assert!(!returned(&h), "returned within the TTL");
    assert!(core(&h, r).holding().any(|m| m == id), "R kept it");
    assert!(
        h.run_until(start + secs(30), returned),
        "R did not return it"
    );
    h.run_for(secs(1));
    assert!(traces(&h, p).contains(&Trace::Dropped {
        msg_id: id,
        reason: DropReason::GivenBack
    }));
}

/// P hands a message to C and moves its home channel (spec "Channel moves")
/// while C is still searching; C then returns the message to P's new home,
/// as C's neighbour table has it from P's heartbeats after the move, not
/// to the channel P was on when it handed the message over (spec "Return
/// to parent"). P then tries Y, which reaches D. C searches for a while
/// because its four other neighbours, X, are gone: each costs three
/// unanswered attempts and is banned, and the message waits for the bans
/// until C's entries for them expire. C listens on P's old home, so it
/// hears the first of them.
///
/// ```text
///        X X X X
///         \ \/ /
///           C          D (1000, 0)
///          /          /
///         P -------- Y
/// ```
#[test]
fn a_return_goes_to_the_parent_s_home_as_it_is_now() {
    use bark_proto::store::Stored;
    use bark_proto::tables::busy::percent;
    use bark_proto::{Action, Channel, CHANNELS};
    let (p, c, y, d) = (0, 1, 2, 3);
    let xs = [4, 5, 6, 7];
    // Move once the home has been busy this long, at once
    // (spec "Channel moves": 10 min and up to 5 min more, which only make
    // the test longer).
    let dwell = secs(20);
    // P and C share a home: P's is the one it kept across a reboot, so it
    // makes no choice at the end of its first rotation that could take it
    // off C's (spec "Channel at boot").
    let old = ch(0);
    let fixed = |east: f64, north: f64, home: u8, seed: u64| {
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(east, north),
                    ..NodeFacts::DEFAULT
                },
                numbers: Numbers {
                    boot_listen: secs(5),
                    ..Numbers::DEFAULT
                },
                switches: Switches {
                    home_override: Some(ch(home)),
                    ..Switches::DEFAULT
                },
            },
            seed,
        )
    };
    let mut nodes = vec![
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(0.0, 0.0),
                    stored: Some(Stored {
                        home: old,
                        place: pos(0.0, 0.0),
                        carried: false,
                        map_point: false,
                        anchor: None,
                        role: Role::Relay,
                        still_hours: 0,
                    }),
                    ..NodeFacts::DEFAULT
                },
                numbers: Numbers {
                    boot_listen: secs(5),
                    move_dwell: dwell,
                    move_wait_max: Duration::ZERO, // A round of the channels a second, so that the move comes
                    // within a second of the dwell.
                    sweep_interval: secs(1),
                    ..Numbers::DEFAULT
                },
                ..Config::default()
            },
            141,
        ),
        fixed(400.0, 100.0, old.index(), 142),
        fixed(300.0, -300.0, 5, 143),
        fixed(1000.0, 0.0, 7, 144),
    ];
    for (k, east) in [200.0, 400.0, 600.0, 800.0].into_iter().enumerate() {
        nodes.push(fixed(east, 500.0, 8 + k as u8, 145 + k as u64));
    }
    let mut links = vec![(p, c), (p, y), (y, d)];
    links.extend(xs.iter().map(|&x| (c, x)));
    let mut h = build(nodes, &links);
    assert_eq!(core(&h, p).home(), old);
    for x in xs {
        h.unlink(c, x);
    }

    // A carrier on P's home for 30 % of the time (as in `tests/mac.rs`).
    h.jam_part(
        p,
        old,
        Duration::from_millis(32),
        Duration::from_millis(107),
    );
    // The move rule runs at the end of each round of the sweep, after the
    // reading of the last channel (`relay.rs`); P moves `dwell` after the
    // first round that ends with its home too busy.
    let last = Action::Rssi(Channel::new(CHANNELS - 1).unwrap());
    let round_ends_busy = |h: &Harness<Node>| {
        let b = core(h, p).busy();
        let min = Channel::all().map(|c| b.fraction(c)).min().unwrap();
        let busy = b.fraction(old).saturating_sub(min) > percent(5);
        let round = h.nodes[p]
            .checks
            .last()
            .is_some_and(|&(_, end, a, _)| a == last && end == h.now);
        busy && round
    };
    assert!(h.run_until(h.now + secs(1800), round_ends_busy));
    h.run_for(dwell - Duration::from_millis(300));
    let id = send(&mut h, p, d, b"after the move");
    // C's entries for the X expire three rotations after their last
    // heartbeat (spec "Neighbour table": 390 s); until then C waits for
    // their bans.
    assert!(
        h.run_until(h.now + secs(450), |h| delivered(h, d, id)),
        "not delivered"
    );

    let moved = h.nodes[p].traces.iter().rev().find_map(|(t, tr)| match tr {
        Trace::HomeChannelMoved { to, .. } => Some((*t, *to)),
        _ => None,
    });
    let (moved_at, new) = moved.expect("P did not move");
    assert_ne!(new, old);
    let data_to = |i: usize, to: usize| {
        let to = core(&h, to).id();
        h.nodes[i]
            .sent
            .iter()
            .filter_map(|(t, fr)| match Packet::decode(fr.payload()) {
                Ok(Packet::Data(q)) if q.msg_id() == id && q.dst_hop == to => {
                    Some((*t, fr.channel))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (handed_at, _) = data_to(p, c)[0];
    assert!(handed_at < moved_at, "P moved before handing to C");
    // Every attempt of the return, a retry included if the ACK of the
    // first was lost to the carrier, goes to the new home.
    let returns = data_to(c, p);
    assert!(!returns.is_empty());
    let (returned_at, _) = returns[0];
    assert!(returned_at > moved_at, "C returned before P moved");
    for (_, channel) in &returns {
        assert_eq!(*channel, new, "returned to P's old home");
    }
    assert!(returned_to(&h, c, id, core(&h, p).id()));
    no_drops(&h);
}

/// Twenty-six relays, F their only neighbour, each forwarding for others,
/// offer F a new short message each time their ban of F ends, for an hour
/// and five minutes; F, its frames to D all lost, keeps its send queue full
/// and refuses nearly all of them. A forward is not held
/// (spec "Return to parent"): each sender asks for one reply per ban, 1.53
/// s, together seventeen a second, 18 % of F's time on air against the 9.83
/// % its bucket refills. So the replies run down the reply reserve, and F
/// stays silent rather than spend the heartbeat reserve
/// (spec "Duty cycle cap"). No hour holds more than 360 s, replies included
/// (the harness checks every transmission), and no heartbeat of F is held
/// back. The senders' frames are put on the air past their cores, which
/// hold their own application's message for longer after each refusal
/// (spec "Bans").
#[test]
fn replies_stay_within_the_reserve() {
    use bark_proto::radio::{DUTY_CYCLE_WINDOW, MIN_PREAMBLE_SYMBOLS};
    use bark_proto::tables::budget::{ACK_AIRTIME, BAN, BUDGET};
    use bark_proto::wire::Data;
    use bark_proto::{Frame, MAX_FRAME};
    let (f, d) = (0, 1);
    let senders: Vec<usize> = (2..28).collect();
    let fixed = |east: f64, north: f64, home: u8, seed: u64| {
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(east, north),
                    ..NodeFacts::DEFAULT
                },
                numbers: Numbers {
                    boot_listen: secs(5),
                    ..Numbers::DEFAULT
                },
                switches: Switches {
                    home_override: Some(ch(home)),
                    ..Switches::DEFAULT
                },
            },
            seed,
        )
    };
    let mut nodes = vec![fixed(0.0, 0.0, 0, 81), fixed(400.0, 0.0, 1, 82)];
    // West of F on a half circle, their homes spread over the channels
    // F and D do not use.
    for (i, &s) in senders.iter().enumerate() {
        let angle = core::f64::consts::PI * (0.5 + (i as f64 + 0.5) / senders.len() as f64);
        nodes.push(fixed(
            400.0 * angle.cos(),
            400.0 * angle.sin(),
            2 + (i % 11) as u8,
            90 + s as u64,
        ));
    }
    let mut links = vec![(f, d)];
    links.extend(senders.iter().map(|&s| (f, s)));
    let mut h = build(nodes, &links);
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        (from, to) == (f, d) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let start = h.now;
    let end = start + DUTY_CYCLE_WINDOW + secs(300);
    let (pf, pd, nd) = (core(&h, f).id(), position(&h, d), core(&h, d).id());
    let step = BAN.div(senders.len() as u64);
    let mut k = 0u32;
    while h.now < end {
        for (i, &s) in senders.iter().enumerate() {
            let text = k.to_be_bytes();
            let data = Data {
                notify: false,
                wrong: 0,
                sender_home: ch(2 + (i % 11) as u8),
                dst_hop: pf,
                src_hop: core(&h, s).id(),
                dst_pos: pd,
                dst_id: nd,
                hops: 1,
                payload: &text,
            };
            let mut frame = Frame {
                channel: ch(0),
                preamble_symbols: MIN_PREAMBLE_SYMBOLS,
                len: 0,
                bytes: [0; MAX_FRAME],
            };
            frame.len = Packet::Data(data).encode(&mut frame.bytes).unwrap() as u8;
            h.inject(s, frame);
            k += 1;
            let next = h.now + step;
            h.run_until(next, |_| false);
        }
    }
    let sent = &h.nodes[f].sent;
    let busy = sent
        .iter()
        .filter(|(_, fr)| matches!(Packet::decode(fr.payload()), Ok(Packet::Ack(a)) if matches!(a.outcome, Outcome::Refused(_))))
        .count();
    let refused = traces(&h, f)
        .iter()
        .filter(|t| matches!(t, Trace::Refused { .. }))
        .count();
    let hour = |from: Instant| {
        let to = from + DUTY_CYCLE_WINDOW;
        h.nodes[f]
            .airtime
            .iter()
            .filter(|(t, _)| *t >= from && *t < to)
            .fold(Duration::ZERO, |sum, (_, a)| sum + *a)
    };
    let spent = hour(start + secs(300));
    println!(
        "{refused} refused, {busy} refusals sent ({:.1} s), {:.1} s on air in the last hour",
        (ACK_AIRTIME.as_micros() * busy as u64) as f64 / 1e6,
        spent.as_micros() as f64 / 1e6
    );
    assert!(spent <= BUDGET);
    assert!(
        spent > BUDGET.mul(9).div(10),
        "F was not held at its cap: {spent:?}"
    );
    assert!(
        refused > busy,
        "the reserve never ran out: {refused} refused, {busy} refusals"
    );
    assert!(
        !traces(&h, f)
            .iter()
            .any(|t| matches!(t, Trace::HeartbeatDeferred { .. })),
        "a reply spent the heartbeat reserve"
    );
}

/// O sends D a full frame every 2 s, 7 % of D's home channel and more than
/// the 5 % that moves a relay (spec "Channel moves"). The traffic is D's
/// own and would follow it to any channel, so D does not count it as busy
/// and stays, and neither does O for D's ACKs (spec "Busy estimate").
#[test]
fn a_relay_does_not_flee_its_own_traffic() {
    use bark_proto::tables::busy::{percent, ONE};
    use bark_proto::wire::MAX_PAYLOAD;
    let (o, d) = (0, 1);
    let mut h = build(vec![relay(0.0, 0.0, 51), relay(400.0, 0.0, 52)], &[(o, d)]);
    let c = Config::default();
    let start = h.now;
    let end = start + c.numbers.move_dwell + c.numbers.move_wait_max + secs(600);
    let mut k = 0u32;
    while h.now < end {
        let mut text = [0u8; MAX_PAYLOAD];
        text[..4].copy_from_slice(&k.to_be_bytes());
        let id = send(&mut h, o, d, &text);
        k += 1;
        h.run_until(h.now + secs(2), |_| false);
        assert!(delivered(&h, d, id), "message {k} not delivered");
    }
    for i in [o, d] {
        let moves = h.nodes[i]
            .traces
            .iter()
            .filter(|(t, tr)| *t >= start && matches!(tr, Trace::HomeChannelMoved { .. }))
            .count();
        let r = core(&h, i);
        let busy = r.busy().fraction(r.home());
        println!(
            "relay {i}: home busy {:.2} %, {moves} moves",
            busy as f64 * 100.0 / ONE as f64
        );
        assert_eq!(moves, 0, "relay {i} moved");
        assert!(busy < percent(1), "relay {i} counts its own traffic");
    }
}

/// D hears two pairs of relays, P to Q on its home channel and R to S on
/// another, each sending a full frame every second, all four too faint for
/// a reading to rise above the busy threshold but not for D to receive
/// their frames. The sweep measures the other channel by its readings
/// alone, so the home channel must be measured the same way: otherwise it
/// reads busy with traffic D could not see on any other channel, and the
/// move rule takes D away from a channel no busier than the rest
/// (spec "Busy estimate").
#[test]
fn home_and_away_are_measured_alike() {
    use bark_proto::tables::busy::{percent, ONE};
    use bark_proto::wire::MAX_PAYLOAD;
    let (d, p, q, r, s) = (0, 1, 2, 3, 4);
    let fixed = |east: f64, north: f64, home: u8, seed: u64| {
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(east, north),
                    ..NodeFacts::DEFAULT
                },
                numbers: Numbers {
                    boot_listen: secs(5),
                    ..Numbers::DEFAULT
                },
                switches: Switches {
                    home_override: Some(ch(home)),
                    ..Switches::DEFAULT
                },
            },
            seed,
        )
    };
    let pairs = [(p, q), (r, s)];
    let mut h = Harness::new(vec![
        fixed(0.0, 0.0, 4, 61),
        fixed(600.0, 0.0, 4, 62),
        fixed(600.0, 100.0, 4, 63),
        fixed(-600.0, 0.0, 9, 64),
        fixed(-600.0, 100.0, 9, 65),
    ]);
    for (a, b) in pairs {
        h.link(a, b);
    }
    // Above sensitivity, below the noise floor's −121 dBm plus 6 dB.
    for n in [p, q, r, s] {
        h.link(d, n);
        h.set_rssi(d, n, -117);
    }
    discover(&mut h, &pairs);
    let end = h.now + secs(1200);
    let mut k = 0u32;
    while h.now < end {
        for (a, b) in pairs {
            if !bark_proto::Core::accepts_send(core(&h, a), h.now) {
                continue;
            }
            let mut text = [0u8; MAX_PAYLOAD];
            text[..4].copy_from_slice(&k.to_be_bytes());
            send(&mut h, a, b, &text);
        }
        k += 1;
        h.run_until(h.now + secs(1), |_| false);
    }
    let (to_q, to_s) = (h.nodes[q].app.len(), h.nodes[s].app.len());
    let busy = core(&h, d).busy();
    let (home, away) = (busy.fraction(ch(4)), busy.fraction(ch(9)));
    println!(
        "D: home {:.2} %, away {:.2} %; Q took {to_q}, S {to_s} of {k} rounds",
        home as f64 * 100.0 / ONE as f64,
        away as f64 * 100.0 / ONE as f64
    );
    assert!(to_q > 600 && to_s > 600, "too little traffic");
    assert!(
        home.abs_diff(away) < percent(1),
        "home and away measured differently"
    );
}

/// O sends to D through F every 2.5 s, over a link that loses F's first
/// two transmissions of every message, so each costs F three frames and an
/// ACK: about 0.43 s per message, 630 s an hour against the 354 s its
/// bucket lets through (spec "Duty cycle cap"). F works at the edge of its
/// bucket: it refuses a message while it holds another for D, or when the
/// message's frame and everything it has queued would not fit in the
/// bucket (spec "Receiving DATA"), and a hand-over whose
/// retries the bucket cannot fit yet waits for it, never longer than the
/// refill of a frame and the reply reserve, instead of being dropped. Its
/// heartbeats are never held back. The harness panics if any hour holds
/// more than 10 %, replies included.
///
/// O, refused, bans F without counting a failure (spec "Bans"); F is its
/// only neighbour, so O holds its application's message and offers it again
/// once each told wait has passed, and its application waits (spec "Return to parent",
/// "Bans"). O and D cannot hear each other: now and then D's ACKs to F are
/// lost under O's frames, all four of F's attempts go unanswered, and F
/// returns the message to O as the search requires
/// (spec "Return to parent"). O, its bucket spent on offering its held
/// message once a ban, may refuse the return, and F then drops it: the only
/// drops F makes.
///
/// The home channels are fixed. The frames this test loses on the way to D
/// are on the air at D but never received, so D cannot tell them from other
/// nodes' traffic (spec "Busy estimate"): about two thirds of F's airtime,
/// enough to move D every hour or so (spec "Channel moves"), and messages
/// handed over in the minutes before F hears D's new channel fail for that
/// reason, which is not what this test is about. F makes one attempt more
/// than the design's three: D also misses a frame now and then while it
/// sweeps or sends a heartbeat, which the loss rule does not count, and
/// three attempts would then run out for that reason alone. And the run
/// goes on for ten minutes after the last message, for those still queued.
#[test]
fn duty_budget_defers_forwarding_and_never_drops() {
    use bark_proto::radio::{time_on_air, DUTY_CYCLE_WINDOW, MIN_PREAMBLE_SYMBOLS};
    use bark_proto::tables::budget::{BUDGET, DEPTH, REPLY_RESERVE};
    use bark_proto::wire::MAX_PAYLOAD;
    use bark_proto::MAX_FRAME;
    const LOST: u32 = 2;
    let (o, f, d) = (0, 1, 2);
    let fixed = |east: f64, home: u8, hop_attempts: u8, seed: u64| {
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(east, 0.0),
                    ..NodeFacts::DEFAULT
                },
                numbers: Numbers {
                    boot_listen: secs(5),
                    hop_attempts,
                    ..Numbers::DEFAULT
                },
                switches: Switches {
                    home_override: Some(ch(home)),
                    ..Switches::DEFAULT
                },
            },
            seed,
        )
    };
    let mut h = build(
        vec![
            fixed(0.0, 1, 3, 41),
            fixed(400.0, 2, 4, 42),
            fixed(800.0, 3, 3, 43),
        ],
        &[(o, f), (f, d)],
    );
    let mut tries = std::collections::HashMap::new();
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let Ok(Packet::Data(p)) = Packet::decode(bytes) else {
            return false;
        };
        if (from, to) != (f, d) {
            return false;
        }
        let n = tries.entry(p.msg_id()).or_insert(0);
        *n += 1;
        *n <= LOST
    }));
    // O's application has a message every 2.5 s. It holds one at a time and
    // offers it the moment O takes one (`docs/core-interface.md`,
    // "Application"); one due while it still waits is skipped. Latency counts
    // from when it was due.
    let end = h.now + DUTY_CYCLE_WINDOW.mul(3);
    let period = Duration::from_millis(2500);
    let (mut k, mut skipped, mut waited, mut longest_wait) = (0u32, 0u32, 0u32, Duration::ZERO);
    let mut sent_at = std::collections::HashMap::new();
    let mut taken_at = std::collections::HashMap::new();
    let mut due = h.now;
    let mut waiting: Option<Instant> = None;
    loop {
        if due < end && h.now >= due {
            if waiting.is_some() {
                skipped += 1;
            } else {
                waiting = Some(due);
            }
            due += period;
        }
        if let Some(first) = waiting.filter(|_| h.accepts(o)) {
            let mut text = [0u8; MAX_PAYLOAD];
            text[..4].copy_from_slice(&k.to_be_bytes());
            let id = send(&mut h, o, d, &text);
            sent_at.insert(id, first);
            taken_at.insert(id, h.now);
            k += 1;
            let wait = h.now.since(first);
            if wait > Duration::ZERO {
                waited += 1;
                longest_wait = longest_wait.max(wait);
            }
            waiting = None;
        }
        if due >= end && waiting.is_none() {
            break;
        }
        let holding = waiting.is_some();
        let until = if due < end { due } else { h.now + secs(1) };
        h.run_until(until, |h| holding && h.accepts(o));
    }
    h.run_for(secs(600));
    let tf = traces(&h, f);
    // No hand-over waits longer than the refill of a full frame and the
    // reply reserve it leaves (spec "Duty cycle cap").
    let frame = time_on_air(MAX_FRAME as u8, MIN_PREAMBLE_SYMBOLS) + REPLY_RESERVE;
    let refill = Duration::from_micros(
        (frame.as_micros() * DUTY_CYCLE_WINDOW.as_micros()).div_ceil((BUDGET - DEPTH).as_micros()),
    );
    let longest = h.nodes[f]
        .traces
        .iter()
        .filter_map(|(t, tr)| match tr {
            Trace::HandOverDeferred { until, .. } => Some(until.since(*t)),
            _ => None,
        })
        .max()
        .expect("deferrals");
    assert!(longest <= refill, "deferred {longest:?}, refill {refill:?}");
    let mut deferred: Vec<MsgId> = tf
        .iter()
        .filter_map(|t| match t {
            Trace::HandOverDeferred { msg_id, .. } => Some(*msg_id),
            _ => None,
        })
        .collect();
    deferred.sort();
    deferred.dedup();
    let refused = |why: Refused| {
        tf.iter()
            .filter(|t| matches!(t, Trace::Refused { reason, .. } if *reason == why))
            .count()
    };
    let (full, broke, ahead) = (
        refused(Refused::SendQueueFull),
        refused(Refused::Budget),
        refused(Refused::SameHop),
    );
    let busy_sent = h.nodes[f]
        .sent
        .iter()
        .filter(|(_, fr)| matches!(Packet::decode(fr.payload()), Ok(Packet::Ack(a)) if matches!(a.outcome, Outcome::Refused(_))))
        .count();
    let turned_away = traces(&h, o)
        .iter()
        .filter(|t| matches!(t, Trace::TurnedAway { .. }))
        .count();
    let handed = |id: MsgId| {
        tf.iter().any(|t| {
            matches!(t, Trace::Forwarded { msg_id, .. } | Trace::ReturnedToParent { msg_id, .. } if *msg_id == id)
        })
    };
    println!(
        "F forwarded {}, returned {}, deferred {} for budget, refused {full} with \
         its queue full, {broke} for its bucket and {ahead} for one ahead to D, \
         {busy_sent} refusals sent; \
         O turned away {turned_away} times",
        tf.iter()
            .filter(|t| matches!(t, Trace::Forwarded { .. }))
            .count(),
        tf.iter()
            .filter(|t| matches!(t, Trace::ReturnedToParent { .. }))
            .count(),
        deferred.len(),
    );
    let (pf, pd) = (core(&h, f).id(), core(&h, d).id());
    let gap = h.nodes[f]
        .sent
        .iter()
        .filter(|(_, fr)| matches!(Packet::decode(fr.payload()), Ok(Packet::Data(_))))
        .map(|(t, _)| *t)
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| w[1].since(w[0]))
        .max()
        .unwrap_or_default();
    let acks_from_d = |frames: &[(Instant, Vec<u8>)]| {
        frames
            .iter()
            .filter(|(_, b)| matches!(Packet::decode(b), Ok(Packet::Ack(a)) if a.from == pd))
            .count()
    };
    let d_sent: Vec<_> = h.nodes[d]
        .sent
        .iter()
        .map(|(t, fr)| (*t, fr.payload().to_vec()))
        .collect();
    let acks_lost = acks_from_d(&d_sent) - acks_from_d(&h.nodes[f].received);
    let to_f: Vec<MsgId> = h.nodes[o]
        .sent
        .iter()
        .filter_map(|(_, fr)| match Packet::decode(fr.payload()) {
            Ok(Packet::Data(p)) if p.dst_hop == pf => Some(p.msg_id()),
            _ => None,
        })
        .collect();
    let mut latency: Vec<Duration> = h.nodes[d]
        .app
        .iter()
        .filter_map(|(t, e)| match e {
            AppEvent::Message { msg_id, .. } => Some(t.since(sent_at[msg_id])),
            AppEvent::GivenBack { .. }
            | AppEvent::Notice { .. }
            | AppEvent::Boot { .. }
            | AppEvent::Heard
            | AppEvent::Status { .. }
            | AppEvent::ScanRefused(_) => None,
        })
        .collect();
    latency.sort();
    let mut since_taken: Vec<Duration> = h.nodes[d]
        .app
        .iter()
        .filter_map(|(t, e)| match e {
            AppEvent::Message { msg_id, .. } => Some(t.since(taken_at[msg_id])),
            AppEvent::GivenBack { .. }
            | AppEvent::Notice { .. }
            | AppEvent::Boot { .. }
            | AppEvent::Heard
            | AppEvent::Status { .. }
            | AppEvent::ScanRefused(_) => None,
        })
        .collect();
    since_taken.sort();
    let mut offered = to_f.clone();
    offered.sort();
    offered.dedup();
    let mut o_drops = std::collections::BTreeMap::new();
    for t in traces(&h, o) {
        if let Trace::Dropped { reason, .. } = t {
            *o_drops.entry(format!("{reason:?}")).or_insert(0) += 1;
        }
    }
    println!(
        "O's application offered {k}, {waited} after waiting, longest {longest_wait:?}, \
         skipped {skipped}; longest gap between F's DATA frames {gap:?}; D's ACKs lost at F {acks_lost}; \
         O's frames to F {}, of which retries {}; O dropped {o_drops:?}; \
         F dropped {} returns O refused; \
         D received {} messages, latency from when due median {:?}, max {:?}, \
         from when O took it median {:?}, max {:?}",
        to_f.len(),
        to_f.len() - offered.len(),
        tf.iter()
            .filter(|t| matches!(t, Trace::Dropped { reason: DropReason::ReturnFailed, .. }))
            .count(),
        latency.len(),
        latency.get(latency.len() / 2),
        latency.last(),
        since_taken.get(since_taken.len() / 2),
        since_taken.last(),
    );
    assert!(full + broke + ahead > 0, "F never refused a message");
    assert!(busy_sent > 0 && turned_away > 0, "no refusal reached O");
    assert!(
        !deferred.is_empty(),
        "the budget never held a hand-over back"
    );
    let return_failed = |id: MsgId| {
        tf.contains(&Trace::Dropped {
            msg_id: id,
            reason: DropReason::ReturnFailed,
        })
    };
    assert!(
        deferred.iter().all(|&id| handed(id) || return_failed(id)),
        "a deferred message was neither forwarded nor returned"
    );
    let drops: Vec<_> = tf
        .iter()
        .filter(
            |t| matches!(t, Trace::Dropped { reason, .. } if *reason != DropReason::ReturnFailed),
        )
        .collect();
    assert!(drops.is_empty(), "F dropped: {drops:?}");
    assert!(
        !tf.iter()
            .any(|t| matches!(t, Trace::HeartbeatDeferred { .. })),
        "a heartbeat was held back"
    );
}

// --- Silence is pushback (spec "Bans") ---

/// When relay `from` sent a DATA of `id` to relay `to`.
fn data_times(h: &Harness<Node>, from: usize, to: usize, id: MsgId) -> Vec<Instant> {
    let to = core(h, to).id();
    h.nodes[from]
        .sent
        .iter()
        .filter_map(|(t, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(q)) if q.dst_hop == to && q.msg_id() == id => Some(*t),
            _ => None,
        })
        .collect()
}

/// `times` split where two frames are a ban or more apart: the
/// attempts of one hand-over each, as a retry waits less
/// (spec "Retry wait").
fn handovers(times: &[Instant]) -> Vec<Vec<Instant>> {
    let mut out: Vec<Vec<Instant>> = Vec::new();
    for &t in times {
        match out.last_mut() {
            Some(run) if t.since(*run.last().unwrap()) < BAN => run.push(t),
            _ => out.push(vec![t]),
        }
    }
    out
}

fn entry(h: &Harness<Node>, at: usize, of: usize) -> Neighbour {
    let p = position(h, of);
    *core(h, at).neighbours().find(|n| n.position == p).unwrap()
}

/// O, with F1 and F2 both reaching D, F1 the nearer; P behind O. Every
/// DATA from O to F1 is lost. O's message fails at F1, which bans F1 for
/// one ban (spec "Bans"), and waits for the ban. P's message,
/// which reaches O within it, has F1 for its next hop too: a ban is a
/// wait, not an exclusion (spec "Next hop"), so it is offered to nobody
/// until the ban ends, and never to F2 while F1 ranks first. Each failure
/// doubles the ban; the third in a row demotes F1, as
/// spec "Neighbour table" says, and both messages then go to F2 at once.
///
/// ```text
///               F1
///             /    \
///       P - O        D
///             \    /
///               F2
/// ```
#[test]
fn an_unanswered_hand_over_bans_the_neighbour_for_every_message() {
    let (o, f1, f2, d, p) = (0, 1, 2, 3, 4);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 201),
            relay(400.0, 50.0, 202),
            relay(400.0, -100.0, 203),
            relay(800.0, 0.0, 204),
            relay(-400.0, 0.0, 205),
        ],
        &[(o, f1), (o, f2), (f1, d), (f2, d), (p, o)],
    );
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        (from, to) == (o, f1) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let name = |h: &Harness<Node>, i| core(h, i).id();
    let first = send(&mut h, o, d, b"first");
    let failed = |h: &Harness<Node>| {
        data_times(h, o, f1, first).len() == 3 && entry(h, o, f1).fail_count == 1
    };
    assert!(h.run_until(h.now + secs(5), failed));
    let failed_at = data_times(&h, o, f1, first)[2];
    let e = entry(&h, o, f1);
    // The ban starts at the third attempt's ACK timeout.
    let ban_from = e.banned_until.since(failed_at);
    assert!(
        ban_from > BAN && ban_from < BAN + Duration::from_millis(300),
        "{ban_from:?}"
    );

    let second = send(&mut h, p, d, b"second");
    assert!(h.run_until(h.now + secs(30), |h| {
        delivered(h, d, first) && delivered(h, d, second)
    }));
    let gone = Trace::Demoted {
        neighbour: name(&h, f1),
    };
    let demoted = h.nodes[o]
        .traces
        .iter()
        .find_map(|(t, tr)| (*tr == gone).then_some(*t))
        .expect("F1 demoted");
    for id in [first, second] {
        let to_f1 = data_times(&h, o, f1, id);
        let to_f2 = data_times(&h, o, f2, id);
        assert!(
            to_f1
                .iter()
                .chain(&to_f2)
                .all(|&t| t <= failed_at || t >= e.banned_until),
            "offered within the ban"
        );
        assert!(
            to_f2.iter().all(|&t| t >= demoted),
            "F2 only once F1 is demoted"
        );
        assert_eq!(forwards(&h, o, id), vec![name(&h, f2)]);
    }
    // Three hand-overs failed in a row, whichever message each carried,
    // and the bans between them doubled.
    let mut all: Vec<Instant> = data_times(&h, o, f1, first);
    all.extend(data_times(&h, o, f1, second));
    all.sort();
    let runs = handovers(&all);
    assert_eq!(runs.iter().map(Vec::len).collect::<Vec<_>>(), vec![3, 3, 3]);
    let gap = runs[1][0].since(runs[0][2]);
    assert!(gap >= BAN && gap < BAN + secs(1), "{gap:?}");
    let gap = runs[2][0].since(runs[1][2]);
    assert!(gap >= hold(2) && gap < hold(2) + secs(1), "{gap:?}");
    no_drops(&h);
}

/// P, O, M, D in a line; every DATA from O to M is lost. P's messages
/// wait at O, M being their only candidate, and each is offered to M
/// as its ban ends: one ban after the first failure, two after the
/// second, four after the third, and so on up to the bucket's refill,
/// 61 s (spec "Hand-over", `budget::hold`), whichever message it is. The
/// first holds for M through its demotion and ends; each later one tries
/// M, its last resort, once (spec "Next hop"). Once M's link is back M
/// takes the next, which clears its failure count, and the next failure
/// bans it for one ban again.
#[test]
fn the_ban_after_failures_in_a_row_doubles_up_to_the_bucket_s_refill() {
    let (p, o, m, d) = (0, 1, 2, 3);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 211),
            relay(400.0, 0.0, 212),
            relay(800.0, 0.0, 213),
            relay(1200.0, 0.0, 214),
        ],
        &[(p, o), (o, m), (m, d)],
    );
    let lost = std::rc::Rc::new(std::cell::Cell::new(true));
    let losing = lost.clone();
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        losing.get() && (from, to) == (o, m) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let mut ids = Vec::new();
    let end = h.now + secs(240);
    while h.now < end {
        assert!(h.run_until(end, |h| h.accepts(p)) || h.now >= end);
        if h.now >= end {
            break;
        }
        let id = send(
            &mut h,
            p,
            d,
            format!("backing off {}", ids.len()).as_bytes(),
        );
        ids.push(id);
        let ended = |h: &Harness<Node>| {
            traces(h, p)
                .iter()
                .any(|t| matches!(t, Trace::Dropped { msg_id, .. } if *msg_id == id))
        };
        h.run_until(end, ended);
    }
    let mut all: Vec<Instant> = ids
        .iter()
        .flat_map(|&id| data_times(&h, o, m, id))
        .collect();
    all.sort();
    let runs = handovers(&all);
    assert!(runs.len() >= 9, "{} hand-overs", runs.len());
    for (k, pair) in runs.windows(2).enumerate() {
        assert_eq!(pair[0].len(), 3, "hand-over {}: {:?}", k + 1, pair[0]);
        let gap = pair[1][0].since(*pair[0].last().unwrap());
        let due = hold(k as u8 + 1);
        assert!(
            gap >= due && gap < due + secs(1),
            "after failure {}: {gap:?}, not {due:?}",
            k + 1
        );
    }
    assert_eq!(hold(8), hold(u8::MAX), "capped by the eighth");
    assert!(ids.iter().all(|&id| !delivered(&h, d, id)));

    lost.set(false);
    assert!(h.run_until(h.now + secs(70), |h| h.accepts(p)));
    let id = send(&mut h, p, d, b"through");
    assert!(
        h.run_until(h.now + secs(140), |h| delivered(h, d, id)),
        "O {:?}",
        traces(&h, o)
    );
    assert_eq!(entry(&h, o, m).fail_count, 0);
    lost.set(true);
    let next = send(&mut h, p, d, b"from one ban again");
    h.run_for(secs(10));
    let runs = handovers(&data_times(&h, o, m, next));
    assert!(runs.len() >= 2, "{runs:?}");
    let gap = runs[1][0].since(*runs[0].last().unwrap());
    assert!(gap >= BAN && gap < hold(2), "{gap:?}");
}

/// R, P, O, M, D in a line. P's message reaches O first and R's, which
/// has come one hand-over farther, after it. O's first three frames to M
/// are lost, so M is banned, and both messages wait for it, M being O's
/// only candidate for either (spec "Overload waits"). When the ban ends
/// the most travelled goes first, R's, though it arrived second, and then
/// P's.
#[test]
fn messages_waiting_for_a_failure_ban_go_most_travelled_first() {
    let (r, p, o, m, d) = (0, 1, 2, 3, 4);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 221),
            relay(400.0, 0.0, 222),
            relay(800.0, 0.0, 223),
            relay(1200.0, 0.0, 224),
            relay(1600.0, 0.0, 225),
        ],
        &[(r, p), (p, o), (o, m), (m, d)],
    );
    let mut lost = 0;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let data = (from, to) == (o, m) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)));
        let lose = data && lost < 3;
        lost += usize::from(lose);
        lose
    }));
    let near = send(&mut h, p, d, b"from P");
    let far = send(&mut h, r, d, b"from R");
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, near)
        && delivered(h, d, far)));
    let first = data_times(&h, o, m, near);
    assert!(first.len() >= 4, "three lost, then taken");
    let failed_at = first[2];
    let after = |id| {
        data_times(&h, o, m, id)
            .into_iter()
            .find(|t| *t > failed_at)
    };
    let (f, n) = (after(far).unwrap(), after(near).unwrap());
    assert!(f < n, "the less travelled went first");
    assert!(f.since(failed_at) >= BAN && f.since(failed_at) < BAN + secs(1));
    let hops = |id| {
        h.nodes[o]
            .sent
            .iter()
            .rev()
            .find_map(|(_, fr)| match Packet::decode(fr.payload()) {
                Ok(Packet::Data(q)) if q.msg_id() == id => Some(q.hops),
                _ => None,
            })
    };
    assert!(hops(far) > hops(near));
    no_drops(&h);
}

/// F1 is gone. O's first message tries it three times, which bans it,
/// waits for the ban and tries it three times more, which bans it for
/// longer, waits for that ban and tries it three times more; that third
/// failure demotes it (spec "Neighbour table") and moves the message to
/// F2 at once. The next messages go to F2 without a frame to F1: a dead
/// neighbour is routed around, and only the first message pays for it.
#[test]
fn a_dead_neighbour_is_routed_around() {
    let (o, f1, f2, d) = (0, 1, 2, 3);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 231),
            relay(400.0, 50.0, 232),
            relay(400.0, -100.0, 233),
            relay(800.0, 0.0, 234),
        ],
        &[(o, f1), (o, f2), (f1, d), (f2, d)],
    );
    h.kill(f1);
    let mut tried = Vec::new();
    for text in [b"one", b"two", b"six"] {
        let id = send(&mut h, o, d, text);
        assert!(h.run_until(h.now + secs(20), |h| delivered(h, d, id)));
        let to_f1 = data_times(&h, o, f1, id);
        if let (Some(last), Some(&on)) = (to_f1.last(), data_times(&h, o, f2, id).first()) {
            assert!(on.since(*last) < secs(1), "not at once");
        }
        tried.push(to_f1.len());
        h.run_for(secs(10));
    }
    assert_eq!(tried, vec![9, 0, 0]);
    assert!(traces(&h, o).contains(&Trace::Demoted {
        neighbour: core(&h, f1).id()
    }));
    no_drops(&h);
}

/// P, C: C is a dead end for P's message, so it returns it, but every DATA
/// from C to P is lost. The return's three attempts ban P; the return waits
/// for the ban and goes again with three fresh attempts, whose failure bans
/// P for two bans; it waits those out and goes a third time, and only that
/// failure, which demotes P (spec "Neighbour table"), drops it, as a failed
/// return is dropped (spec "Return to parent").
#[test]
fn waiting_for_a_silent_parent_drops_the_return_at_its_third_failure() {
    let (p, c) = (0, 1);
    let nodes = [
        (0.0, 0.0, 251, Config::default()),
        (400.0, 0.0, 252, Config::default()),
    ]
    .into_iter()
    .map(|(e, n, seed, config)| relay_with(e, n, seed, config));
    let mut h = build(nodes.collect(), &[(p, c)]);
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        (from, to) == (c, p) && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let (dst_pos, text) = (pos(5_000.0, 0.0), b"nowhere to go");
    h.command(
        p,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id: NOBODY,
            payload: text,
            tag: 0,
        },
    );
    let id = MsgId::of(dst_pos, NOBODY, text);
    let failed = Trace::Dropped {
        msg_id: id,
        reason: DropReason::ReturnFailed,
    };
    assert!(h.run_until(h.now + secs(20), |h| traces(h, c).contains(&failed)));
    let runs = handovers(&data_times(&h, c, p, id));
    assert_eq!(runs.iter().map(Vec::len).collect::<Vec<_>>(), vec![3, 3, 3]);
    let gap = runs[1][0].since(runs[0][2]);
    assert!(gap >= BAN && gap < BAN + secs(1), "{gap:?}");
    let gap = runs[2][0].since(runs[1][2]);
    assert!(gap >= hold(2) && gap < hold(2) + secs(1), "{gap:?}");
    assert!(traces(&h, c).contains(&Trace::Demoted {
        neighbour: core(&h, p).id()
    }));
}

/// X, Y and D in a line, each on its own home channel, and a carrier on
/// X's home channel at Y from the moment X sends. Y's ACK goes at once,
/// the carrier notwithstanding (spec "The ACK"): X hears it, and the
/// message goes on to D with one holder. An ACK that listened first would
/// never find the channel clear within X's 100 ms, and X would retry
/// while Y sent the message on: two searchers.
#[test]
fn an_ack_goes_at_once_and_the_take_is_final_with_it() {
    use bark_proto::wire::MAX_PAYLOAD;
    let (x, y, d) = (0, 1, 2);
    let on = |east, seed, home| {
        relay_with(
            east,
            0.0,
            seed,
            Config {
                numbers: Numbers {
                    sweep_interval: secs(3600),
                    ..Numbers::DEFAULT
                },
                switches: Switches {
                    home_override: Some(ch(home)),
                    ..Switches::DEFAULT
                },
                ..Config::default()
            },
        )
    };
    let mut h = build(
        vec![on(0.0, 141, 1), on(400.0, 142, 2), on(800.0, 143, 3)],
        &[(x, y), (y, d)],
    );
    h.jam(y, ch(1));
    let id = send(&mut h, x, d, &[b't'; MAX_PAYLOAD]);
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, id)));
    let acks = h.nodes[y]
        .sent
        .iter()
        .filter(
            |(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Ack(a)) if a.msg_id == id.wire()),
        )
        .count();
    assert_eq!(acks, 1);
    assert!(!traces(&h, x)
        .iter()
        .any(|t| matches!(t, Trace::HandOverFailed { msg_id, .. } if *msg_id == id)));
    assert_eq!(data_times(&h, x, y, id).len(), 1, "one frame, one holder");
}

/// O's neighbours B, nearest D, and C, both of which reach D, each on a
/// home channel of its own, and with `with_x` a relay X linked to B
/// alone; O hears a foreign carrier on B's channel once a test jams it.
///
/// ```text
///        C (300, 300)
///       / \
///      O - B - D
///          |
///          X (400, -400)
/// ```
fn busy_channel(
    seeds: u64,
    o_config: Config,
    with_x: bool,
) -> (Harness<Node>, bark_proto::Channel) {
    let pinned = |c: u8, config: Config| Config {
        switches: Switches {
            home_override: bark_proto::Channel::new(c),
            ..config.switches
        },
        ..config
    };
    let (o, b, c, d, x) = (0, 1, 2, 3, 4);
    let mut nodes = vec![
        relay_with(0.0, 0.0, seeds, pinned(8, o_config)),
        relay_with(400.0, 0.0, seeds + 1, pinned(2, Config::default())),
        relay_with(300.0, 300.0, seeds + 2, pinned(5, Config::default())),
        relay_with(800.0, 0.0, seeds + 3, pinned(11, Config::default())),
    ];
    let mut links = vec![(o, b), (o, c), (b, d), (c, d)];
    if with_x {
        nodes.push(relay_with(400.0, -400.0, seeds + 4, Config::default()));
        links.push((x, b));
    }
    let h = build(nodes, &links);
    let b_home = core(&h, b).home();
    assert_eq!(b_home, ch(2));
    (h, b_home)
}

/// Listen-before-talk give-ups at relay `i` for message `id`: the
/// receiver of each.
fn gave_up(h: &Harness<Node>, i: usize, id: MsgId) -> Vec<NodeId> {
    traces(h, i)
        .into_iter()
        .filter_map(|t| match t {
            Trace::ChannelBusy { msg_id, to, .. } if msg_id == id => Some(to),
            _ => None,
        })
        .collect()
}

/// A busy channel keeps the hand-over on the same neighbour
/// (spec "Hand-over" step 2): O listens for B's channel, gives
/// up every 500 ms, waits and listens again, and never offers the
/// message to C. Nothing is counted against B. Once the carrier is
/// gone, B takes it.
#[test]
fn a_busy_channel_keeps_the_hand_over_on_the_same_neighbour() {
    use bark_proto::tables::RETRY_BACKOFF;
    let (mut h, b_home) = busy_channel(181, Config::default(), false);
    let (o, b, c, d) = (0, 1, 2, 3);
    h.jam(o, b_home);
    let id = send(&mut h, o, d, b"through the noise");
    h.run_for(secs(10));
    let nb = core(&h, b).id();
    let to_b = gave_up(&h, o, id);
    assert!(to_b.len() >= 10, "{} give-ups", to_b.len());
    assert!(to_b.iter().all(|&to| to == nb), "{to_b:?}");
    assert!(h.nodes[o]
        .sent
        .iter()
        .all(|(_, f)| data_names(f.payload()).is_none()));
    assert!(forwards(&h, o, id).is_empty());
    assert!(!delivered(&h, d, id));
    // Each give-up waits at most the window before any transmission,
    // one unit, on top of its 500 ms of checks.
    let waits: Vec<Duration> = h.nodes[o]
        .traces
        .iter()
        .filter_map(|(t, tr)| match tr {
            Trace::ChannelBusy { until, .. } => Some(until.since(*t)),
            _ => None,
        })
        .collect();
    assert!(waits.iter().all(|&w| w <= RETRY_BACKOFF), "{waits:?}");
    let entry = *core(&h, o).neighbours().find(|n| n.id == nb).unwrap();
    assert_eq!(entry.fail_count, 0, "a busy channel is no failure");
    assert!(entry.banned_until <= h.now, "a busy channel is no ban");

    h.unjam(o, b_home);
    assert!(h.run_until(h.now + secs(5), |h| delivered(h, d, id)));
    assert_eq!(forwards(&h, o, id), vec![nb]);
    assert_eq!(data_sent(&h, o, c), 0, "offered to C");
    no_drops(&h);
}

/// A busy channel never ends a return (spec "Hand-over" step 2,
/// "Return to parent"). In the dead end of
/// `dead_end_returns_to_parent_and_parent_tries_next`, X hears a carrier
/// on O's home channel, so its return gives up again and again, far past
/// three give-ups; it is still held, and once the carrier is gone O takes
/// it and Y delivers it. Nothing is counted against O.
#[test]
fn a_busy_channel_holds_a_return_until_it_clears() {
    let (o, x, y, d) = (0, 1, 2, 3);
    let pinned = |east, north, seed, c| {
        relay_with(
            east,
            north,
            seed,
            Config {
                switches: Switches {
                    home_override: bark_proto::Channel::new(c),
                    ..Switches::DEFAULT
                },
                ..Config::default()
            },
        )
    };
    let mut h = build(
        vec![
            pinned(0.0, 0.0, 271, 8),
            pinned(400.0, 100.0, 272, 2),
            pinned(300.0, -300.0, 273, 5),
            pinned(1000.0, 0.0, 274, 11),
        ],
        &[(o, x), (o, y), (y, d)],
    );
    let o_home = core(&h, o).home();
    // X's sweep has read O's home: a carrier is busy only against a floor
    // (spec "Busy estimate").
    h.run_for(secs(40));
    assert!(core(&h, x).busy().threshold_dbm(o_home).is_some());
    h.jam(x, o_home);
    let id = send(&mut h, o, d, b"back through the noise");
    h.run_for(secs(10));
    let no = core(&h, o).id();
    let to_o = gave_up(&h, x, id);
    assert!(to_o.len() >= 6, "{} give-ups", to_o.len());
    assert!(to_o.iter().all(|&to| to == no), "{to_o:?}");
    assert!(!returned_to(&h, x, id, no));
    assert!(!delivered(&h, d, id));
    let entry = *core(&h, x).neighbours().find(|n| n.id == no).unwrap();
    assert_eq!(entry.fail_count, 0, "a busy channel is no failure");

    h.unjam(x, o_home);
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, id)));
    assert!(returned_to(&h, x, id, no));
    no_drops(&h);
}

/// A refusal after a busy channel sends the message round: the
/// neighbour answers, so the message goes round it to the next candidate
/// at once (spec "Bans", "Next hop"). While the channel was busy it
/// stayed on B (`a_busy_channel_keeps_the_hand_over_on_the_same_neighbour`);
/// the refusal that follows ends the wait for the channel and moves it
/// on to C.
#[test]
fn a_refusal_after_a_busy_channel_sends_the_message_round() {
    let (mut h, b_home) = busy_channel(191, Config::default(), true);
    let (o, b, c, d, x) = (0, 1, 2, 3, 4);
    // X fills B's places for D while D's channel is busy at B: a busy
    // channel is no failure, so B keeps D and holds what it took.
    let d_home = core(&h, d).home();
    h.jam(b, d_home);
    fill(&mut h, x, b, d);
    h.jam(o, b_home);
    let id = send(&mut h, o, d, b"refused later");
    h.run_for(secs(3));
    assert!(forwards(&h, o, id).is_empty());
    assert!(!gave_up(&h, o, id).is_empty());
    assert_eq!(data_sent(&h, o, c), 0, "offered to C");
    h.unjam(o, b_home);
    let nb = core(&h, b).id();
    let refused = |h: &Harness<Node>| {
        traces(h, o)
            .iter()
            .any(|t| matches!(t, Trace::TurnedAway { msg_id, by } if *msg_id == id && *by == nb))
    };
    assert!(h.run_until(h.now + secs(5), refused));
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, id)));
    assert_eq!(forwards(&h, o, id), vec![core(&h, c).id()]);
}

/// A message that waits for a channel waits past the delivery TTL: no
/// message ends by age on its way (spec "Overload waits").
/// O holds it, never having offered it to C, and once the channel clears
/// it goes to B and arrives. The jam ends half-way from the TTL to a
/// noise half-life, before it would count as noise (spec "Busy estimate").
#[test]
fn a_message_waits_for_a_channel_past_the_delivery_ttl() {
    let config = Config::default();
    let ttl = config.numbers.delivery_ttl;
    let half_life = bark_proto::node::noise_half_life(&config);
    let (mut h, b_home) = busy_channel(201, config, false);
    let (o, _b, c, d) = (0, 1, 2, 3);
    // Quiet history of several half-lives first, as a node in service has.
    h.run_for(half_life.mul(4));
    h.jam(o, b_home);
    let id = send(&mut h, o, d, b"waits");
    h.run_for(ttl + (half_life - ttl).div(2));
    assert!(core(&h, o).holding().any(|m| m == id), "O kept it");
    assert!(gave_up(&h, o, id).len() >= 20);
    assert!(forwards(&h, o, id).is_empty());
    assert_eq!(data_sent(&h, o, c), 0);
    h.unjam(o, b_home);
    assert!(h.run_until(h.now + secs(10), |h| delivered(h, d, id)));
    assert!(!traces(&h, o)
        .iter()
        .any(|t| matches!(t, Trace::Dropped { .. })));
}

/// The other side: interference that stays for several half-lives is
/// the channel's noise, and the node sends under it again
/// (spec "Busy estimate").
#[test]
fn steady_interference_becomes_the_floor_and_the_node_sends_again() {
    let config = Config::default();
    let ttl = config.numbers.delivery_ttl;
    let half_life = bark_proto::node::noise_half_life(&config);
    let (mut h, b_home) = busy_channel(201, config, false);
    let (o, b, d) = (0, 1, 3);
    h.run_for(half_life.mul(4));
    h.jam(o, b_home);
    let id = send(&mut h, o, d, b"under it");
    let jammed = h.now;
    assert!(h.run_until(jammed + half_life.mul(3), |h| delivered(h, d, id)));
    assert_eq!(forwards(&h, o, id), vec![core(&h, b).id()]);
    let waited = h.now.since(jammed);
    // Not before the jam the test above waits out.
    assert!(waited > ttl + (half_life - ttl).div(2), "{waited:?}");
}
