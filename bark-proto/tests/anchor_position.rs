//! A sleepy node that knows no position asks its anchor where it is (spec
//! "Position", "Beats"): a carried node rebooted, which stores no place,
//! beats to the relay it takes, asks it, and has its address from the
//! answer.

mod common;

use bark_proto::node::NodeFacts;
use bark_proto::radio::Channel;
use bark_proto::store::Role;
use bark_proto::wire::Packet;
use bark_proto::{AppCommand, AppEvent, Config, Instant, MsgId, Position, Relay, Stored, Trace};
use common::{secs, Harness};

/// A position `east` metres from a point in Kyiv.
fn pos(east: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(lat, lon + east / (m_per_deg * lat.to_radians().cos()))
}

fn at(s: u64) -> Instant {
    Instant::ZERO + secs(s)
}

/// A fixed relay at `east`.
fn relay(east: f64, seed: u64) -> (Relay, bool) {
    let config = Config {
        node: NodeFacts {
            position: pos(east),
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    (Relay::new(config, seed), true)
}

/// A sleepy node on battery rebooted after it was carried: its record
/// holds the place it stood when last fixed, far from here, and no anchor.
fn carried_rebooted(seed: u64) -> (Relay, bool) {
    let stood = Position::from_degrees(59.33, 18.07);
    let stored = Stored {
        home: Channel::all().next().expect("a channel"),
        place: stood,
        carried: true,
        map_point: false,
        anchor: None,
        role: Role::Sleepy { by_battery: false },
        still_hours: 0,
    };
    let config = Config {
        node: NodeFacts {
            position: stood,
            stored: Some(stored),
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    (Relay::new(config, seed), false)
}

fn traced(h: &Harness<Relay>, i: usize, want: Trace) -> usize {
    h.nodes[i].traces.iter().filter(|(_, t)| *t == want).count()
}

/// The heartbeats node `i` sent.
fn heartbeats(h: &Harness<Relay>, i: usize) -> usize {
    h.nodes[i]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
        .count()
}

/// A carried sleepy node rebooted beside a relay, R, has no place: before,
/// it sent nothing at all and could be sent nothing. It takes R, beats to
/// it, asks it, and has R's position as its address; a text from another
/// relay to that address reaches it (spec "Position", "Beats",
/// "Addresses").
#[test]
fn a_carried_node_rebooted_with_no_place_has_its_anchor_s_address() {
    let (r, o, s) = (0, 1, 2);
    let mut h = Harness::powered(vec![relay(0.0, 1), relay(400.0, 2), carried_rebooted(3)]);
    h.link(r, o);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let node = &h.nodes[s].core;
    assert!(!node.placed() && !node.carried());
    assert_eq!(node.anchor().map(|a| a.id), Some(h.nodes[r].core.id()));
    assert!(heartbeats(&h, s) > 0, "beats");
    assert!(traced(&h, s, Trace::AnchorAsked) >= 1);
    assert_eq!(traced(&h, s, Trace::AnchorTold { taken: true }), 1);
    assert_eq!(node.address(), Some(pos(0.0)));
    let (dst_pos, dst_id) = (node.address().unwrap(), node.id());
    let text = b"to the node carried home";
    h.command(
        o,
        AppCommand::Send {
            dst_pos,
            dst_id,
            payload: text,
            tag: 0,
        },
    );
    let id = MsgId::of(dst_pos, dst_id, text);
    let got = |h: &Harness<Relay>| {
        h.nodes[s]
            .app
            .iter()
            .any(|(_, e)| matches!(e, AppEvent::Message { msg_id, .. } if *msg_id == id))
    };
    assert!(h.run_until(at(4000), got), "delivered");
}

/// An answer lost on the way is asked for again after a later beat, and
/// the next answer is taken (spec "Beats").
#[test]
fn an_answer_lost_is_asked_for_again() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![relay(0.0, 11), carried_rebooted(12)]);
    h.link(r, s);
    let mut lost = 0;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let answer = matches!(
            Packet::decode(bytes),
            Ok(Packet::Status(bark_proto::wire::StatusFrame::Tell { .. }))
        );
        if answer && from == r && to == s && lost < 1 {
            lost += 1;
            return true;
        }
        false
    }));
    h.start_at(s, at(10));
    h.run_until(at(2000), |_| false);
    assert!(traced(&h, s, Trace::AnchorAsked) >= 2);
    assert_eq!(traced(&h, s, Trace::AnchorTold { taken: true }), 1);
    assert_eq!(h.nodes[s].core.address(), Some(pos(0.0)));
}

/// A node stored as carried, plugged in, is carried at its first fix; four
/// hours of fixes at one place make it fixed there, and it stores that
/// place: rebooted, it is fixed there at once (spec "Position", "Fixed
/// and carried").
#[test]
fn a_node_stored_as_carried_made_fixed_reboots_fixed() {
    let s = 0;
    let (core, _) = carried_rebooted(21);
    let mut h = Harness::powered(vec![(core, true)]);
    h.start_at(s, at(10));
    h.run_until(at(20), |_| false);
    assert!(!h.nodes[s].core.sleepy() && !h.nodes[s].core.placed());
    let here = pos(30.0);
    let fix = |h: &mut Harness<Relay>| {
        h.command(s, bark_proto::Platform::Fix { position: here });
        h.run_for(secs(60));
    };
    fix(&mut h);
    assert!(h.nodes[s].core.placed() && h.nodes[s].core.carried());
    let four_hours = 4 * 60 + 1;
    for _ in 0..four_hours {
        fix(&mut h);
    }
    assert!(!h.nodes[s].core.carried(), "fixed after four hours");
    let stored = h.nodes[s].stored.expect("stored");
    assert!(!stored.carried);
    assert_eq!(stored.place, here);
    let config = Config {
        node: NodeFacts {
            position: stored.place,
            stored: Some(stored),
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    h.reboot(s, Relay::new(config, 22));
    h.run_for(secs(5));
    let node = &h.nodes[s].core;
    assert!(node.placed() && !node.carried());
    assert_eq!(node.config().node.position, here);
}
