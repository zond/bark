//! The reboot into a new image (spec "Updates over the mesh", the
//! install): a relay about to reboot answers DATA and hands over as any
//! node; closing, it begins no hand-over and may reset within the radio's
//! wait, its queues full; what it holds is put back after the reboot, the
//! same message, and a hand-over it left off is answered as a
//! retransmission by the neighbour it was offered to.

mod common;

use bark_proto::node::{NodeFacts, Numbers};
use bark_proto::wire::Packet;
use bark_proto::{
    AppCommand, AppEvent, Config, DropReason, Duration, HeldAt, Instant, MsgId, Node, NodeId,
    Position, Reboot, Trace, UpdateStore,
};
use common::{secs, swap, Harness};
use std::collections::HashSet;

/// The radio's wait, from the close to the reset: an attempt whose
/// channel check has begun, the longest frame with its ACK timeout, then
/// an ACK owed (spec "Updates over the mesh", the install).
const RADIO_WAIT: Duration = Duration::from_micros(498_500);

/// A position `east` metres from a point in Kyiv.
fn pos(east: f64, north: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(
        lat + north / m_per_deg,
        lon + east / (m_per_deg * lat.to_radians().cos()),
    )
}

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

fn knows(h: &Harness<Node>, a: usize, b: usize) -> bool {
    let target = h.nodes[b].core.config().node.position;
    h.nodes[a].core.neighbours().any(|n| n.position == target)
}

fn build(nodes: Vec<Node>, links: &[(usize, usize)]) -> Harness<Node> {
    let mut h = Harness::new(nodes);
    for &(a, b) in links {
        h.link(a, b);
    }
    let found = h.run_until(Instant::ZERO + secs(600), |h| {
        links.iter().all(|&(a, b)| knows(h, a, b) && knows(h, b, a))
    });
    assert!(found, "neighbours not discovered");
    h
}

fn delivered(h: &Harness<Node>, i: usize) -> Vec<MsgId> {
    h.nodes[i]
        .app
        .iter()
        .filter_map(|(_, e)| match e {
            AppEvent::Message { msg_id } => Some(*msg_id),
            _ => None,
        })
        .collect()
}

/// The sources send to D through M, each a message whenever its node
/// takes one, numbered from `k` on, until `until` or `stop`. Returns the
/// IDs the sources' nodes took.
fn load(
    h: &mut Harness<Node>,
    (sources, d): (&[usize], usize),
    k: &mut u32,
    until: Instant,
    stop: impl Fn(&Harness<Node>) -> bool,
) -> Vec<MsgId> {
    let (dst_pos, dst_id) = (h.nodes[d].core.config().node.position, h.nodes[d].core.id());
    let mut sent = Vec::new();
    while h.now < until && !stop(h) {
        for &s in sources {
            if h.accepts(s) {
                let payload = k.to_be_bytes();
                *k += 1;
                h.command(
                    s,
                    AppCommand::Send {
                        notify: false,
                        dst_pos,
                        dst_id,
                        payload: &payload,
                        tag: 0,
                    },
                );
                sent.push(MsgId::of(dst_pos, dst_id, &payload));
            }
        }
        let step = h.now + Duration::from_millis(100);
        h.run_until(step, |_| false);
    }
    sent
}

fn forwarded(h: &Harness<Node>, m: usize, since: Instant) -> usize {
    h.nodes[m]
        .traces
        .iter()
        .filter(|(t, x)| *t >= since && matches!(x, Trace::Forwarded { .. }))
        .count()
}

/// Under a load that fills its queue, a relay about to reboot takes no
/// message from its application, answers DATA and hands over as any node;
/// closing, it begins no hand-over and may reset within the radio's wait
/// with its queues full. Nothing the network took is lost: what it held
/// is put back after the reboot and goes on, and a message its sources'
/// applications offered while it was away is theirs again.
#[test]
fn a_relay_about_to_reboot_goes_on_then_closes_within_the_radio_s_wait() {
    let sources = [0, 1, 2, 3];
    let (m, d) = (4, 5);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 1),
            relay(0.0, 300.0, 2),
            relay(150.0, -250.0, 3),
            relay(150.0, 550.0, 4),
            relay(300.0, 150.0, 5),
            relay(600.0, 150.0, 6),
        ],
        &[(0, m), (1, m), (2, m), (3, m), (m, d)],
    );
    let mut k = 0;
    let full = |h: &Harness<Node>| h.nodes[m].core.holding().count() >= 10;
    let until = h.now + secs(300);
    let mut sent = load(&mut h, (&sources, d), &mut k, until, full);
    assert!(full(&h), "the load never filled M's queue");
    h.command(m, UpdateStore::Reboot(Reboot::Soon));
    let soon = h.now;
    assert!(!h.accepts(m), "takes from its application");
    sent.extend(load(&mut h, (&sources, d), &mut k, soon + secs(10), |_| {
        false
    }));
    assert!(
        forwarded(&h, m, soon) > 0,
        "handed nothing over while about to reboot"
    );
    h.command(m, UpdateStore::Reboot(Reboot::Closing));
    let close = h.now;
    assert!(
        h.run_until(close + RADIO_WAIT, |h| h.nodes[m].core.closed()),
        "not closed within the radio's wait"
    );
    let first = h.now;
    std::println!("closed {:?} after the close", first.since(close));
    // Held closing past that, under the load: it chooses nothing. At most
    // the attempt under way at the close goes on the air, no DATA after
    // it, and after the first moment it may reset nothing but ACKs.
    sent.extend(load(
        &mut h,
        (&sources, d),
        &mut k,
        first + secs(30),
        |_| false,
    ));
    let mid = h.nodes[m].core.id();
    let data_after = h.nodes[m]
        .sent
        .iter()
        .filter(|(t, f)| {
            *t >= close
                && matches!(Packet::decode(f.payload()), Ok(Packet::Data(x)) if x.src_hop == mid)
        })
        .count();
    assert!(data_after <= 1, "{data_after} DATA frames after the close");
    let others = h.nodes[m]
        .sent
        .iter()
        .filter(|(t, f)| *t >= first && !matches!(Packet::decode(f.payload()), Ok(Packet::Ack(_))));
    assert_eq!(others.count(), 0, "a frame other than an ACK while closed");
    // Nor does it route: nothing is dropped or given back meanwhile.
    let routed = h.nodes[m].traces.iter().any(|(t, x)| {
        *t >= first && matches!(x, Trace::Dropped { .. } | Trace::DeliveryWaits { .. })
    });
    assert!(!routed, "routed while closed");
    assert!(
        h.run_until(h.now + RADIO_WAIT, |h| h.nodes[m].core.closed()),
        "not closed again"
    );
    let at = h.now;
    let held: Vec<MsgId> = h.nodes[m].core.held(at).map(|x| x.msg_id()).collect();
    assert!(!held.is_empty(), "nothing held: the test shows no carry");
    // The reboot, M the same node with the same ID, its tables and what it
    // held put back; then the load ends and the network settles.
    let left = swap(&mut h, m, relay(300.0, 150.0, 5), secs(59));
    assert!(left.is_empty(), "all put back");
    h.run_until(h.now + secs(300), |_| false);
    let got: HashSet<MsgId> = delivered(&h, d).into_iter().collect();
    for id in &sent {
        let at_source = sources
            .iter()
            .any(|&s| h.nodes[s].core.holding().any(|x| x == *id));
        // The application's again, as while any relay is away.
        let given_back = sources.iter().any(|&s| {
            h.nodes[s]
                .app
                .iter()
                .any(|(_, e)| matches!(e, AppEvent::GivenBack { msg_id, .. } if msg_id == id))
        });
        assert!(got.contains(id) || at_source || given_back, "{id:?} lost");
    }
    for id in &held {
        assert!(got.contains(id), "{id:?} carried and not delivered");
    }
    for (i, n) in h.nodes.iter().enumerate() {
        assert!(
            !n.traces
                .iter()
                .any(|(_, t)| matches!(t, Trace::Dropped { reason, .. } if *reason != DropReason::GivenBack)),
            "relay {i} dropped"
        );
    }
}

/// A message for a node that stays dark waits in its owner's delivery
/// queue. The owner, closing, may reset at once, and what it held is put
/// back after the reboot: the same message, back in its delivery queue
/// with the age it had and the time away.
#[test]
fn a_message_held_for_a_dark_node_is_put_back_after_the_reboot() {
    let (s, m) = (0, 1);
    let mut h = build(vec![relay(0.0, 0.0, 1), relay(300.0, 0.0, 2)], &[(s, m)]);
    let dark = NodeId([9; 6]);
    let dst_pos = h.nodes[m].core.config().node.position;
    let payload = b"for a node that sleeps";
    h.command(
        s,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id: dark,
            payload,
            tag: 0,
        },
    );
    let id = MsgId::of(dst_pos, dark, payload);
    let queued = |h: &Harness<Node>| h.nodes[m].core.delivery_queue().any(|(x, _)| x == id);
    assert!(
        h.run_until(h.now + secs(30), queued),
        "not queued at its owner"
    );
    let since = h.now;
    h.command(m, UpdateStore::Reboot(Reboot::Closing));
    assert!(h.run_until(h.now + RADIO_WAIT, |h| h.nodes[m].core.closed()));
    let held: Vec<(MsgId, Position, NodeId, Vec<u8>)> = h.nodes[m]
        .core
        .held(h.now)
        .map(|x| (x.msg_id(), x.dst_pos, x.dst_id, x.payload.to_vec()))
        .collect();
    assert_eq!(held, vec![(id, dst_pos, dark, payload.to_vec())]);
    // The same node, so the same ID.
    let left = swap(&mut h, m, relay(300.0, 0.0, 2), secs(59));
    assert!(left.is_empty(), "all put back");
    assert!(queued(&h), "not back in the delivery queue");
    let age = h.nodes[m].core.held(h.now).next().map(|x| x.at);
    let HeldAt::Delivery { age, .. } = age.expect("held") else {
        panic!("not in the delivery queue");
    };
    let true_age = h.now.since(since);
    assert!(age >= true_age && age <= true_age + secs(1), "{age:?}");
}

/// A relay about to reboot, at either step, tells no role leaving: its
/// neighbour never hears it leaving (spec "Packet formats").
#[test]
fn a_neighbour_never_hears_a_relay_about_to_reboot_leaving() {
    let (s, m) = (0, 1);
    let mut h = build(vec![relay(0.0, 0.0, 1), relay(300.0, 0.0, 2)], &[(s, m)]);
    let id = h.nodes[m].core.id();
    let leaving = |h: &Harness<Node>| {
        h.nodes[s]
            .core
            .neighbours()
            .any(|n| n.id == id && n.leaving())
    };
    let rotations = Config::default().numbers.boot_listen.mul(2);
    for step in [Reboot::Soon, Reboot::Closing] {
        h.command(m, UpdateStore::Reboot(step));
        assert!(!h.run_until(h.now + rotations, leaving), "{step:?}");
    }
}

/// P, M, N and D in a line, 300 m apart. P sends a message to D; N takes
/// it from M but its ACK is lost, once, and M closes for a reboot while
/// it waits to try again. Returns the harness and the message.
fn ack_lost_at_the_close() -> (Harness<Node>, MsgId) {
    let (p, m, n, d) = (0, 1, 2, 3);
    let mut h = build(
        vec![
            relay(0.0, 0.0, 1),
            relay(300.0, 0.0, 2),
            relay(600.0, 0.0, 3),
            relay(900.0, 0.0, 4),
        ],
        &[(p, m), (m, n), (n, d)],
    );
    let (mid, nid) = (h.nodes[m].core.id(), h.nodes[n].core.id());
    let mut lost = false;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let ack =
            matches!(Packet::decode(bytes), Ok(Packet::Ack(a)) if a.from == nid && a.to == mid);
        let lose = ack && from == n && to == m && !lost;
        lost |= lose;
        lose
    }));
    let (dst_pos, dst_id) = (h.nodes[d].core.config().node.position, h.nodes[d].core.id());
    let payload = b"its ACK lost at the close";
    h.command(
        p,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id,
            payload,
            tag: 0,
        },
    );
    let id = MsgId::of(dst_pos, dst_id, payload);
    assert!(h.run_until(h.now + secs(60), |h| h.nodes[n].core.knows(id)));
    h.command(m, UpdateStore::Reboot(Reboot::Closing));
    // The attempt under way ends at its ACK timeout; no other begins.
    assert!(h.run_until(h.now + RADIO_WAIT, |h| h.nodes[m].core.closed()));
    assert!(h.nodes[m].core.holding().any(|x| x == id), "not kept");
    (h, id)
}

/// The DATA frames `node` sent of message `id` to `to` from `since`.
fn offers(h: &Harness<Node>, node: usize, id: MsgId, to: NodeId, since: Instant) -> usize {
    h.nodes[node]
        .sent
        .iter()
        .filter(|(t, f)| {
            *t >= since
                && matches!(Packet::decode(f.payload()),
                    Ok(Packet::Data(x)) if x.msg_id() == id && x.dst_hop == to)
        })
        .count()
}

fn arrived(h: &Harness<Node>, d: usize, id: MsgId) -> usize {
    delivered(h, d).iter().filter(|x| **x == id).count()
}

/// The hand-over M left off at its reboot, whose last attempt N took and
/// whose ACK was lost, is offered to N again after the reboot: N answers
/// it as a retransmission, and one copy goes on (spec "Receiving DATA").
#[test]
fn a_hand_over_left_off_is_answered_as_a_retransmission_after_the_reboot() {
    let (mut h, id) = ack_lost_at_the_close();
    let (m, n, d) = (1, 2, 3);
    let nid = h.nodes[n].core.id();
    let close = h.now;
    swap(&mut h, m, relay(300.0, 0.0, 2), secs(59));
    let back = h.now;
    assert_eq!(offers(&h, m, id, nid, close), 0, "an attempt while closed");
    h.run_until(h.now + secs(120), |_| false);
    assert!(offers(&h, m, id, nid, back) >= 1, "not offered again");
    let forwarded = h.nodes[n]
        .traces
        .iter()
        .filter(|(_, t)| matches!(t, Trace::Forwarded { msg_id, .. } if *msg_id == id))
        .count();
    assert_eq!(forwarded, 1, "N sent it on twice");
    assert_eq!(arrived(&h, d, id), 1);
    assert!(!h.nodes[m].core.holding().any(|x| x == id), "still at M");
}

/// The power that stops allowing the swap opens the node again: the retry
/// it left off goes as it would have (spec "Updates over the mesh", the
/// install).
#[test]
fn power_that_stops_allowing_the_swap_resumes_the_retry() {
    let (mut h, id) = ack_lost_at_the_close();
    let (m, n, d) = (1, 2, 3);
    let nid = h.nodes[n].core.id();
    let close = h.now;
    h.run_until(h.now + secs(30), |_| false);
    assert_eq!(offers(&h, m, id, nid, close), 0, "an attempt while closed");
    h.command(m, UpdateStore::Reboot(Reboot::Off));
    let open = h.now;
    assert!(
        h.run_until(h.now + secs(60), |h| offers(h, m, id, nid, open) >= 1),
        "the retry not resumed"
    );
    h.run_until(h.now + secs(60), |_| false);
    assert!(!h.nodes[m].core.holding().any(|x| x == id), "still at M");
    assert_eq!(arrived(&h, d, id), 1);
}

/// The hand-over left off at the reboot has its full attempts after it:
/// with N gone, M offers it to N as often as to a neighbour it has not
/// tried (spec "Hand-over").
#[test]
fn a_hand_over_left_off_has_its_full_attempts_after_the_reboot() {
    let (mut h, id) = ack_lost_at_the_close();
    let (m, n) = (1, 2);
    let nid = h.nodes[n].core.id();
    h.unlink(m, n);
    swap(&mut h, m, relay(300.0, 0.0, 2), secs(2));
    let back = h.now;
    h.run_until(h.now + secs(120), |_| false);
    // The attempts until M moves on, before its parent may offer it again.
    let failed: Vec<bool> = h.nodes[m]
        .traces
        .iter()
        .filter(|(t, _)| *t >= back)
        .filter_map(|(_, x)| match x {
            Trace::HandOverFailed {
                msg_id,
                to,
                moves_on,
            } if *msg_id == id && *to == nid => Some(*moves_on),
            _ => None,
        })
        .collect();
    let attempts = usize::from(Config::default().numbers.hop_attempts);
    assert_eq!(
        failed.iter().position(|&on| on),
        Some(attempts - 1),
        "{failed:?}"
    );
}
