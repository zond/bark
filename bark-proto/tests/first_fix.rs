//! A node with no place (spec "Position"): a board built
//! without one and with nothing stored takes its first accepted fix as
//! its place, fixed, at once, and sends no heartbeat until then.

mod common;

use bark_proto::node::NodeFacts;
use bark_proto::store::Role;
use bark_proto::wire::Packet;
use bark_proto::{AppCommand, Channel, Config, Instant, Node, Platform, Position, Stored};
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

/// A relay at 0 m, placed, and node 1 with no place, on USB or not.
fn pair(external: bool) -> Harness<Node> {
    let placed = Config {
        node: NodeFacts {
            position: pos(0.0),
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let unplaced = Config {
        node: NodeFacts {
            placed: false,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::powered(vec![
        (Node::new(placed, 1), true),
        (Node::new(unplaced, 2), external),
    ]);
    h.link(0, 1);
    h
}

/// The heartbeats node `i` sent from `from` on, with their short positions
/// rebuilt near `near`.
fn heartbeats(h: &Harness<Node>, i: usize, from: Instant, near: Position) -> Vec<Position> {
    h.nodes[i]
        .sent
        .iter()
        .filter(|(t, _)| *t >= from)
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Heartbeat(hb)) => Some(hb.position(near)),
            _ => None,
        })
        .collect()
}

/// A relay with no place sends no heartbeat and stores nothing; its first
/// fix is its place, fixed, and it heartbeats there at once: its first
/// heartbeat is its first slot, then its boot's burst, which waited for
/// the place, and its slots go on (spec "Heartbeat", "Position"); later
/// fixes within the allowance move nothing.
#[test]
fn a_relay_with_no_place_waits_for_its_first_fix() {
    let mut h = pair(true);
    h.run_until(at(600), |_| false);
    assert!(heartbeats(&h, 1, Instant::ZERO, pos(0.0)).is_empty());
    assert!(h.nodes[1].stored.is_none());
    h.command(
        1,
        Platform::Fix {
            position: pos(300.0),
        },
    );
    assert!(!h.nodes[1].core.carried());
    assert_eq!(h.nodes[1].core.config().node.position, pos(300.0));
    h.run_until(at(620), |_| false);
    let sent = heartbeats(&h, 1, at(600), pos(0.0));
    assert!(sent.len() > bark_proto::CHANNELS as usize, "{}", sent.len());
    assert!(sent.iter().all(|&p| p == pos(300.0)));
    let first = h.nodes[1].sent.iter().find(|(t, _)| *t >= at(600)).unwrap();
    assert!(first.0 < at(601), "at once");
    let flags: Vec<(bool, bool)> = h.nodes[1]
        .sent
        .iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Heartbeat(hb)) => Some((hb.ping, hb.on_time_slot())),
            _ => None,
        })
        .collect();
    let burst = bark_proto::CHANNELS as usize;
    assert_eq!(flags[0], (false, true), "its first slot");
    assert!(flags[1..=burst].iter().all(|&(p, _)| p), "{flags:?}");
    assert!(
        flags[burst + 1..].iter().all(|&(p, r)| !p && r),
        "{flags:?}"
    );
    assert_eq!(h.nodes[1].stored.map(|s| s.place), Some(pos(300.0)));
    for k in 0..100 {
        h.run_for(secs(1));
        h.command(
            1,
            Platform::Fix {
                position: pos(300.0 + (k % 3) as f64 * 10.0),
            },
        );
    }
    assert!(!h.nodes[1].core.carried());
    assert_eq!(h.nodes[1].core.config().node.position, pos(300.0));
}

/// A map point places a node with no place as a fix would.
#[test]
fn a_map_point_places_it() {
    let mut h = pair(true);
    h.run_until(at(600), |_| false);
    h.command(
        1,
        AppCommand::SetPosition {
            position: pos(200.0),
        },
    );
    h.run_until(at(620), |_| false);
    // It stands within 8 counts of the point on each axis (spec "Position").
    let place = h.nodes[1].core.config().node.position;
    let off = (place.lat - pos(200.0).lat, place.lon - pos(200.0).lon);
    assert!(off.0.abs() <= 8 && off.1.abs() <= 8, "{off:?}");
    let sent = heartbeats(&h, 1, at(600), pos(0.0));
    assert!(!sent.is_empty() && sent.iter().all(|&p| p == place));
}

/// A sleepy node with no place takes an anchor and beats to it, its
/// heartbeats carrying the anchor's short position; it asks the anchor,
/// whose answer is its address, and with an anchor it hears it searches
/// no more and takes no fix, its first too (spec "Position", "Beats").
#[test]
fn a_sleepy_node_with_no_place_beats_to_its_anchor_and_asks_it() {
    let mut h = pair(false);
    h.run_until(at(1000), |_| false);
    assert!(h.nodes[1].core.anchor().is_some());
    let sent = heartbeats(&h, 1, Instant::ZERO, pos(0.0));
    assert!(!sent.is_empty() && sent.iter().all(|&p| p == pos(0.0)));
    assert_eq!(h.nodes[1].core.address(), Some(pos(0.0)));
    assert!(!h.nodes[1].core.placed());
    let searches = h.nodes[1].located.len();
    h.run_until(at(20_000), |_| false);
    assert_eq!(h.nodes[1].located.len(), searches, "no search");
    h.command(
        1,
        Platform::Fix {
            position: pos(30.0),
        },
    );
    assert!(!h.nodes[1].core.placed(), "no fix taken");
    let anchor = h.nodes[1].core.anchor().expect("an anchor");
    assert_eq!(anchor.position, Some(pos(0.0)));
    assert_eq!(h.nodes[1].core.address(), Some(pos(0.0)));
}

/// A sleepy node with no place whose anchor falls silent searches, and
/// takes its first fix as its place: fixed there, its address still its
/// anchor's (spec "Position", "Beats").
#[test]
fn a_sleepy_node_with_no_place_takes_a_fix_while_its_anchor_is_not_heard() {
    let mut h = pair(false);
    h.run_until(at(1000), |_| false);
    assert_eq!(h.nodes[1].core.address(), Some(pos(0.0)));
    let searches = h.nodes[1].located.len();
    h.kill(0);
    let quiet = |h: &Harness<Node>| h.nodes[1].located.len() > searches;
    assert!(h.run_until(at(40_000), quiet), "a search");
    h.command(
        1,
        Platform::Fix {
            position: pos(30.0),
        },
    );
    assert!(h.nodes[1].core.placed() && !h.nodes[1].core.carried());
    assert_eq!(h.nodes[1].core.config().node.position, pos(30.0));
    assert_eq!(h.nodes[1].core.address(), Some(pos(0.0)));
}

/// The check a driver makes before it hands a fix (spec "Position"):
/// within the hearing radius of a fixed relay the node knows, or
/// any fix while it knows none or has no place.
#[test]
fn a_fix_is_in_reach_near_a_known_relay() {
    let mut h = pair(true);
    let now = h.now;
    assert!(
        h.nodes[0].core.fix_in_reach(pos(10_000.0), now),
        "knows none"
    );
    assert!(h.nodes[1].core.fix_in_reach(pos(10_000.0), now), "no place");
    h.run_until(at(600), |_| false);
    assert!(h.nodes[0].core.neighbours().next().is_none());
    h.command(
        1,
        Platform::Fix {
            position: pos(300.0),
        },
    );
    h.run_until(at(700), |_| false);
    let (relay, now) = (&h.nodes[0].core, h.now);
    assert!(relay.neighbours().next().is_some());
    assert!(relay.fix_in_reach(pos(3_200.0), now));
    assert!(!relay.fix_in_reach(pos(3_400.0), now));
    assert!(!relay.fix_in_reach(pos(-2_800.0), now));
}

/// A board whose stored state says it was carried has no place, since a
/// carried node's stored place is where it stood when last fixed. It hears
/// its neighbour before it has a place, sends no heartbeat, checks its
/// first fix against no neighbour, and takes it as its place, carried
/// there, storing no new place; the neighbour it heard is rebuilt near
/// it, so the next fix is in reach (spec "Position").
#[test]
fn a_node_stored_as_carried_has_no_place() {
    let stored = Stored {
        home: Channel::all().next().expect("a channel"),
        place: Position::from_degrees(59.2, 18.2),
        carried: true,
        map_point: false,
        anchor: None,
        role: Role::Relay,
        still_hours: 0,
    };
    let unplaced = Config {
        node: NodeFacts {
            placed: false,
            stored: Some(stored),
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let placed = Config {
        node: NodeFacts {
            position: pos(0.0),
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::powered(vec![
        (Node::new(placed, 1), true),
        (Node::new(unplaced, 2), true),
    ]);
    h.link(0, 1);
    h.run_until(at(600), |_| false);
    assert!(!h.nodes[1].core.placed());
    assert!(h.nodes[1].core.neighbours().next().is_some());
    assert!(heartbeats(&h, 1, Instant::ZERO, pos(0.0)).is_empty());
    assert!(h.nodes[1].core.fix_in_reach(pos(300.0), h.now));
    h.command(
        1,
        Platform::Fix {
            position: pos(300.0),
        },
    );
    let (node, now) = (&h.nodes[1].core, h.now);
    assert!(node.placed() && node.carried());
    assert_eq!(node.config().node.position, pos(300.0));
    assert_eq!(node.neighbours().next().map(|n| n.position), Some(pos(0.0)));
    assert!(node.fix_in_reach(pos(350.0), now));
    h.run_until(at(620), |_| false);
    let sent = heartbeats(&h, 1, at(600), pos(0.0));
    assert!(!sent.is_empty() && sent.iter().all(|&p| p == pos(300.0)));
    let kept = h.nodes[1].stored;
    assert!(
        kept.is_none_or(|k| k.carried && k.place != pos(300.0)),
        "{kept:?}"
    );
}

/// A sleepy node with no place plugged in still takes its first accepted
/// fix as its place, however late it comes.
#[test]
fn a_node_with_no_place_plugged_in_takes_its_first_fix() {
    let mut h = pair(false);
    h.run_until(at(1000), |_| false);
    h.command(1, Platform::Power { external: true });
    assert!(!h.nodes[1].core.placed());
    h.run_for(secs(120));
    h.command(
        1,
        Platform::Fix {
            position: pos(30.0),
        },
    );
    let node = &h.nodes[1].core;
    assert!(node.placed() && !node.carried());
    assert_eq!(node.config().node.position, pos(30.0));
}
