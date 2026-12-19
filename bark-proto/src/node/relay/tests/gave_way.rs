//! At a sleepy node a relay that holds mail, heard when the neighbour
//! table is full, takes the place of a sleepy node with an anchor (spec
//! "Neighbour table", eviction step 3): at boot, and under a hand-over in
//! flight to the entry that gave way.

use super::watch::secs;
use super::*;
use crate::tables::neighbours::{GaveWay, NEIGHBOURS};
use crate::wire::HeartbeatRole;

/// The beat of a sleepy node `id` with an anchor at `at`, or the slot
/// heartbeat of a relay, home on `home`.
fn heartbeat(id: NodeId, at: Position, home: u8, sleepy: bool) -> Heartbeat {
    Heartbeat {
        sent: 0,
        role: if sleepy {
            HeartbeatRole::Sleepy
        } else {
            HeartbeatRole::Relay
        },
        carried: false,
        home: Channel::new(home).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: (!sleepy).then_some(0),
        id,
        short: at.short(),
        section: None,
    }
}

/// `r` hears `hb` at `now`: the traces of what followed.
fn hear_traced(r: &mut Node, now: &mut Instant, hb: Heartbeat) -> Vec<Trace> {
    let f = mac::frame(&Packet::Heartbeat(hb), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -71,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut pending = Vec::new();
    let mut traces = Vec::new();
    r.handle(event, *now, &mut |a| match a {
        Action::Trace(t) => traces.push(t),
        a => pending.push(a),
    });
    let until = *now;
    traces.extend(drive_traces(r, now, until, pending));
    traces
}

/// The place `to` took, by the step that gave it, among `traces`.
fn gave_way(traces: &[Trace], to: NodeId) -> Option<(NodeId, GaveWay)> {
    traces.iter().find_map(|t| match *t {
        Trace::GaveWay {
            neighbour,
            to: newcomer,
            step,
        } if newcomer == to => Some((neighbour, step)),
        _ => None,
    })
}

/// A herd of sleepy nodes reboots under one relay. A node that knows no
/// position, sleepy from its boot, hears 64 of them beat before the
/// relay's heartbeat: its table is full of sleepy nodes with an anchor,
/// none silent. The relay takes the place of the one heard first, and the
/// node anchors to it (roadmap D277).
#[test]
fn a_sleepy_node_at_boot_takes_the_relay_heard_after_a_full_table() {
    let mut config = Config {
        numbers: Numbers {
            boot_listen: secs(10),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    config.node.placed = false;
    let mut r = Node::new(config, 19);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    // Past the burst of its boot, before the end of its first rotation.
    drive_from(&mut r, &mut now, Instant::ZERO + secs(5), pending);
    assert!(r.booting() && !r.knows_position());
    let here = r.config.node.position;
    for k in 0..NEIGHBOURS as u32 {
        now += Duration::from_millis(50);
        hear_traced(&mut r, &mut now, heartbeat(name(100 + k), here, 4, true));
    }
    assert_eq!(r.neighbours().count(), NEIGHBOURS);
    assert!(r.anchor().is_none());
    now += Duration::from_millis(50);
    let relay = name(77);
    let traces = hear_traced(&mut r, &mut now, heartbeat(relay, here, 4, false));
    assert_eq!(gave_way(&traces, relay), Some((name(100), GaveWay::Sleepy)));
    assert_eq!(r.anchor().map(|a| a.id), Some(relay));
}

/// A relay's table full of sleepy nodes with an anchor turns a relay
/// away, as before: they are most often its own (spec "Neighbour table").
#[test]
fn at_a_relay_a_full_table_of_sleepy_nodes_turns_a_relay_away() {
    let config = Config {
        numbers: Numbers {
            boot_listen: secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 3);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + secs(2));
    assert!(!r.sleepy());
    let here = r.config.node.position;
    for k in 0..NEIGHBOURS as u32 {
        now += Duration::from_millis(50);
        hear_traced(&mut r, &mut now, heartbeat(name(100 + k), here, 4, true));
    }
    now += Duration::from_millis(50);
    let relay = name(77);
    let traces = hear_traced(&mut r, &mut now, heartbeat(relay, here, 4, false));
    assert_eq!(gave_way(&traces, relay), None);
    assert!(r.neighbours.get(relay).is_none());
}

/// A sleepy node in anchorless mode forwards a message to X, a sleepy
/// node with an anchor and its only way on, X's channel busy. A relay
/// heard meanwhile takes X's place. The hand-over goes on to X by its ID,
/// now a wrong hop, as to any receiver no longer in the table (spec "Hop
/// count"); unanswered, the message is routed again, to the relay.
#[test]
fn a_hand_over_to_the_entry_that_gave_way_is_a_wrong_hop_and_routed_again() {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
    let config = Config {
        numbers: Numbers {
            boot_listen: secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    drive_from(&mut r, &mut now, Instant::ZERO + secs(120), pending);
    assert!(!r.booting() && r.anchor().is_none(), "in anchorless mode");
    let me = r.config.node.position;
    let north = |k: i32| Position {
        lat: me.lat + k,
        ..me
    };
    let x = name(100);
    hear_traced(&mut r, &mut now, heartbeat(x, north(5_000), 5, true));
    for k in 1..NEIGHBOURS as u32 {
        now += Duration::from_millis(50);
        let p = north(-5_000 - k as i32);
        hear_traced(&mut r, &mut now, heartbeat(name(100 + k), p, 5, true));
    }
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: north(100_000),
        dst_id: NOBODY,
        hops: 2,
        payload: b"onward",
    };
    let id = data.msg_id();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    let place = r.record_place().unwrap();
    r.records.put(place, Record::new(id, parent, (1, 0), now));
    r.queue
        .push(Outgoing::of(
            &data,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();
    let five = Channel::new(5).unwrap();
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let mut traces = Vec::new();
    let mut sent = Vec::new();
    let until = now + secs(2);
    drive_band(
        &mut r,
        &mut now,
        until,
        pending,
        &|c| c == five,
        &mut |t, a| match a {
            Action::Trace(tr) => traces.push(tr),
            Action::Transmit(f) => sent.push((t, f)),
            _ => {}
        },
    );
    assert!(
        traces
            .iter()
            .any(|t| matches!(t, Trace::ChannelBusy { to, .. } if *to == x)),
        "in flight to X: {traces:?}"
    );
    assert!(data_to(&sent).is_empty(), "nothing sent yet");
    let relay = name(77);
    now = now.max(until);
    let traces = hear_traced(&mut r, &mut now, heartbeat(relay, north(10_000), 6, false));
    assert_eq!(gave_way(&traces, relay), Some((x, GaveWay::Sleepy)));
    let mut sent = Vec::new();
    let mut traces = Vec::new();
    let until = now + secs(60);
    drive_all(&mut r, &mut now, until, Vec::new(), &mut |t, a| match a {
        Action::Trace(tr) => traces.push(tr),
        Action::Transmit(f) => sent.push((t, f)),
        _ => {}
    });
    // Each DATA's receiver and wrong-hop count, until the first to the
    // relay.
    let datas: Vec<(NodeId, u8)> = sent
        .iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) => Some((d.dst_hop, d.wrong)),
            _ => None,
        })
        .collect();
    let first = datas
        .iter()
        .position(|d| d.0 == relay)
        .expect("routed again");
    assert!(first > 0, "{datas:?}");
    assert!(
        datas[..first].iter().all(|&d| d == (x, 1)),
        "to X by its ID, one wrong hop: {datas:?}"
    );
    assert_eq!(datas[first], (relay, 0), "nearer the destination");
    assert!(traces.iter().any(|t| matches!(
        t,
        Trace::HandOverFailed { to, moves_on: true, .. } if *to == x
    )));
}
