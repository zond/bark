//! A sleepy node's own message taken by a relay that has not heard it
//! beat: the node enters the relay's heard table, and a return of the
//! message waits there for it (spec "Heard table", "Return to parent").

use super::*;
use crate::event::DropReason;
use crate::ids::MsgId;
use crate::tables::heard::HEARD;
use crate::wire::Data;

/// The sleepy node with an anchor that sends its own message.
const S: NodeId = NodeId([50; 6]);

/// A relay alone, with no neighbour, booted and quiet: a message it takes
/// has no way on.
fn lone_relay() -> (Node, Instant) {
    let hour = Duration::from_secs(3600);
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            sweep_interval: hour,
            heartbeat_min: hour,
            heartbeat_max: hour,
            ..Numbers::DEFAULT
        },
        switches: Switches {
            home_override: Channel::new(3),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 1);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    (r, now)
}

/// S's own message, count 0, sent from R's home channel to `to`, for a
/// place far north where nobody is.
fn own_message(r: &Node, to: NodeId) -> Data<'static> {
    let me = r.config.node.position;
    Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: to,
        src_hop: S,
        dst_pos: Position {
            lat: me.lat + 100_000,
            ..me
        },
        dst_id: NOBODY,
        hops: 0,
        payload: b"to nobody",
    }
}

/// `r` hears `p` at `now` and runs two seconds on: what it did.
fn hears(r: &mut Node, now: &mut Instant, p: &Packet<'_>) -> Vec<(Instant, Action)> {
    let f = mac::frame(p, r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut seen = Vec::new();
    let mut pending = Vec::new();
    let at = *now;
    r.handle(event, at, &mut |a| match a {
        Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
        a => seen.push((at, a)),
    });
    let until = *now + Duration::from_secs(2);
    drive_all(r, now, until, pending, &mut |t, a| seen.push((t, a)));
    seen
}

/// S's beat on R's home channel.
fn beat(r: &Node) -> Packet<'static> {
    Packet::Heartbeat(Heartbeat {
        sent: 0,
        role: HeartbeatRole::Sleepy,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: S,
        short: r.config.node.position.short(),
        section: None,
    })
}

fn traces(seen: &[(Instant, Action)]) -> Vec<Trace> {
    seen.iter()
        .filter_map(|(_, a)| match a {
            Action::Trace(t) => Some(*t),
            _ => None,
        })
        .collect()
}

/// R, which has never heard S beat, takes S's own message: S enters its
/// heard table, not listening, and the return is held, not dropped. The
/// message id and the actions.
fn taken_unheard() -> (Node, Instant, MsgId, Vec<(Instant, Action)>) {
    let (mut r, mut now) = lone_relay();
    let d = own_message(&r, r.id());
    let id = d.msg_id();
    let seen = hears(&mut r, &mut now, &Packet::Data(d));
    let t = traces(&seen);
    assert!(
        t.contains(&Trace::ReturnHeld {
            msg_id: id,
            node: S
        }),
        "{t:?}"
    );
    assert!(
        !t.iter().any(|t| matches!(t, Trace::Dropped { .. })),
        "{t:?}"
    );
    let n = r.heard.get(S).copied().expect("entered");
    assert_eq!(n.home, r.home);
    assert!(!r.listening(S, now));
    assert!(r.delivery.iter().any(|q| q.msg_id == id && q.for_parent()));
    (r, now, id, seen)
}

/// The return waits for S's first beat, and goes in the window after it
/// with the ordinary preamble; taken, it has returned (spec "Return to
/// parent", "Delivery").
#[test]
fn a_return_to_a_sleepy_parent_not_yet_heard_waits_for_its_beat() {
    let (mut r, mut now, id, seen) = taken_unheard();
    assert!(data_frames(&seen).is_empty(), "{:?}", data_frames(&seen));
    let later = now + Duration::from_secs(85);
    let quiet = drive_traces(&mut r, &mut now, later, Vec::new());
    assert!(!quiet.iter().any(|t| matches!(t, Trace::Dropped { .. })));
    let b = beat(&r);
    let sent = hear(&mut r, &mut now, &b);
    let sent = match data_to(&sent).is_empty() {
        true => until_sent(&mut r, &mut now, Vec::new()),
        false => sent,
    };
    assert_eq!(data_preambles(&sent), [(S, MIN_PREAMBLE_SYMBOLS)]);
    let returned = answered(&mut r, &mut now, id, S, false);
    assert!(returned.iter().any(|a| matches!(
        a,
        Action::Trace(Trace::ReturnedToParent { msg_id, to: S, sleepy: true, .. }) if *msg_id == id
    )));
    assert!(!r.delivery.iter().any(|q| q.msg_id == id));
}

/// A node that never beats leaves the table two beat periods after its
/// message, and the return held for it is dropped then, nobody told (spec
/// "Heard table", "Delivery queue").
#[test]
fn a_return_to_a_sleepy_parent_that_never_beats_is_dropped_with_its_entry() {
    let (mut r, mut now, id, _) = taken_unheard();
    let entered = r.heard.get(S).expect("entered").last_heard;
    let keep = r.heard.params().keep;
    let before = entered + keep - Duration::from_secs(1);
    let t = drive_traces(&mut r, &mut now, before, Vec::new());
    assert!(
        !t.iter().any(|t| matches!(t, Trace::Dropped { .. })),
        "{t:?}"
    );
    assert!(r.delivery.iter().any(|q| q.msg_id == id), "kept");
    let after = entered + keep + Duration::from_secs(1);
    let t = drive_traces(&mut r, &mut now, after, Vec::new());
    assert!(r.heard.get(S).is_none());
    assert!(t.contains(&Trace::Dropped {
        msg_id: id,
        reason: DropReason::ReturnUnheard
    }));
    assert!(!r.holding().any(|m| m == id));
}

/// A sleepy node's own message overheard, addressed to another relay,
/// makes no entry: only one taken does (spec "Heard table").
#[test]
fn an_own_message_overheard_makes_no_entry() {
    let (mut r, mut now) = lone_relay();
    let d = own_message(&r, name(60));
    hears(&mut r, &mut now, &Packet::Data(d));
    assert!(r.heard.get(S).is_none());
    assert!(r.heard.is_empty());
}

/// In a full heard table, S taken by its own message takes the place of
/// the node heard longest ago, and its return is held (spec "Heard
/// table", when full).
#[test]
fn an_own_message_taken_makes_way_in_a_full_heard_table() {
    let (mut r, mut now) = lone_relay();
    for i in 0..HEARD as u32 {
        let at = now - Duration::from_secs(u64::from(HEARD as u32 - i));
        assert!(r.heard.heard(name(1000 + i), r.home, at));
    }
    let d = own_message(&r, r.id());
    let id = d.msg_id();
    let seen = hears(&mut r, &mut now, &Packet::Data(d));
    assert!(r.heard.get(S).is_some());
    assert!(
        r.heard.get(name(1000)).is_none(),
        "the longest unheard went"
    );
    assert_eq!(r.heard.len(), HEARD);
    assert!(traces(&seen).contains(&Trace::ReturnHeld {
        msg_id: id,
        node: S
    }));
}
