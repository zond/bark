//! The node driven on the host: the sizes, the first rotation, the
//! sleepy side, admission and the hand-over.

extern crate std;
use super::*;
use crate::event::{Frame, Reboot, Refused, Trace};
use crate::node::mac;
use crate::node::{NodeFacts, Numbers, Switches};
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::tables::budget::BAN;
use crate::tables::send_queue::HOP_WAIT;
use crate::wire::Heartbeat;
use crate::wire::HeartbeatRole;
use crate::wire::Outcome;
use std::vec::Vec;

/// The ID a test gives the relay heard at `p`.
fn id_of(p: Position) -> NodeId {
    NodeId::from_u64(p.short().0 as u64)
}

/// The ID numbered `n`.
fn name(n: u32) -> NodeId {
    NodeId::from_u64(n as u64)
}

/// The ID of a node no test builds.
const NOBODY: NodeId = NodeId([9; 6]);

#[test]
fn sizes() {
    // `docs/core-interface.md`, "Memory": the node outside its tables in
    // under 1 KiB, beside what it keeps across a reboot.
    let relay = core::mem::size_of::<Node>();
    let tables = crate::tables::sizes::tables();
    // What a reboot gave back and the time away it was given.
    let kept =
        2 * core::mem::size_of::<Option<Stored>>() + core::mem::size_of::<super::back::Back>();
    // Most of the spread is a bit for each piece of each of the 48 blocks
    // an image can have.
    let spread = core::mem::size_of::<update::Spread>();
    let reading = core::mem::size_of::<gps::Reading>();
    // Its burst and the answer it owes another's.
    let ping = core::mem::size_of::<heartbeat::Ping>();
    std::println!(
        "Relay {relay} B, tables {tables} B, kept {kept} B, spread {spread} B, \
         GPS reading {reading} B, ping {ping} B"
    );
    assert!(spread <= 2048, "{spread}");
    assert!(reading <= 8, "{reading}");
    assert!(ping <= 72, "{ping}");
    // Signed: a node smaller than its parts would show as a large margin
    // rather than wrap.
    let outside = relay as i64 - (tables + kept + spread + reading + ping) as i64;
    std::println!(
        "outside its tables {outside} B of 1024, margin {} B",
        1024 - outside
    );
    assert!(outside <= 1024, "{outside}");
    // It fits the board's RAM: 255 KiB for the application
    // (bark-image/src/layout.rs), less the firmware's other static memory,
    // 29 896 B as measured (docs/phone-link-2026-11-05.md, "Does it fit"),
    // and the call stack, estimated at 16 KiB (node.md "Implementation notes").
    let ram = 255 * 1024 - 29_896 - 16 * 1024;
    assert!(relay <= ram, "{relay} of {ram}");
}

/// A sleepy node fills its neighbour table from the beats it hears,
/// marked sleepy, and keeps no heard table.
#[test]
fn a_sleepy_node_keeps_no_heard_table() {
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 6);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    drive_from(
        &mut r,
        &mut now,
        Instant::ZERO + Duration::from_secs(5),
        pending,
    );
    let other = name(77);
    let beat = Heartbeat {
        sent: crate::wire::sent_bits(r.home()),
        role: HeartbeatRole::Sleepy,
        carried: false,
        home: r.home(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: other,
        short: config.node.position.short(),
        section: None,
    };
    let mut buf = [0; crate::event::MAX_FRAME];
    let len = Packet::Heartbeat(beat).encode(&mut buf).unwrap();
    let event = Event::Received {
        channel: r.home(),
        rssi_dbm: -80,
        snr_db: 5,
        bytes: &buf[..len],
    };
    r.handle(event, now, &mut |_| {});
    assert!(r.heard_nodes().is_empty());
    let n = r.neighbours().find(|n| n.id == other).copied();
    assert!(n.is_some_and(|n| n.sleepy() && n.last_resort()), "{n:?}");
}

/// The application is told once, at the first frame from another node
/// that decodes, and not for bytes that do not decode
/// (spec "Updates over the mesh", the install).
#[test]
fn the_first_frame_heard_is_told_once() {
    // Three worst-case rotations and a heartbeat's lateness
    // (spec "Heartbeat").
    assert_eq!(
        crate::update::heard_within(&Config::default()),
        Duration::from_micros(3 * 13 * 15_000_000 + 872_800)
    );
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(5));
    let heard = |r: &mut Node, now: Instant, bytes: &[u8]| {
        let event = Event::Received {
            channel: r.home(),
            rssi_dbm: -80,
            snr_db: 5,
            bytes,
        };
        let mut told = 0;
        r.handle(event, now, &mut |a| {
            told += usize::from(matches!(a, Action::App(crate::AppEvent::Heard)))
        });
        told
    };
    // A frame the codec refuses, as a bench frame is (`wire::BENCH_FIRST`).
    assert_eq!(heard(&mut r, now, &[0x8f, 1, 0, 0]), 0);
    let (home, own) = (r.home(), r.id);
    let beat = |id| Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id,
        short: config.node.position.short(),
        section: None,
    };
    let mut buf = [0; crate::event::MAX_FRAME];
    // Its own ID, as no radio hears its own frame.
    let len = Packet::Heartbeat(beat(own)).encode(&mut buf).unwrap();
    assert_eq!(heard(&mut r, now, &buf[..len]), 0);
    let len = Packet::Heartbeat(beat(name(78))).encode(&mut buf).unwrap();
    assert_eq!(heard(&mut r, now, &buf[..len]), 1);
    let len = Packet::Heartbeat(beat(name(79))).encode(&mut buf).unwrap();
    assert_eq!(heard(&mut r, now, &buf[..len]), 0);
    // A reset is a boot: told again.
    r.reset(config, 7);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(5));
    assert_eq!(heard(&mut r, now, &buf[..len]), 1);
}

/// A sleepy node holds mail for nobody: a message for another node at
/// its own position waits to go on (spec "Sleepy nodes", "Owner").
#[test]
fn a_sleepy_node_owns_no_other_node_s_message() {
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    drive_from(
        &mut r,
        &mut now,
        Instant::ZERO + Duration::from_secs(5),
        pending,
    );
    assert!(r.in_anchorless_mode());
    // Past the hold of a node newly anchorless (spec "Sleepy nodes alone").
    let held = now + config.numbers.delivery_ttl + Duration::from_secs(1);
    drive(&mut r, &mut now, held);
    now = now.max(held);
    hear_neighbour(&mut r, &mut now, name(77), true);
    assert!(r.accepts_send(now));
    let send = AppCommand::Send {
        notify: false,
        dst_pos: config.node.position,
        dst_id: name(78),
        payload: b"for another",
        tag: 0,
    };
    r.handle(Event::App(send), now, &mut |_| {});
    assert_eq!(r.holding().count(), 1);
    assert_eq!(r.load(now).delivery_queue, 0);
}

/// The record of the application's own message the node holds is kept
/// across a reboot with the others, with its sender's tag: the message
/// goes back as the application's own (spec "Updates over the mesh", the
/// install).
#[test]
fn the_record_of_the_applications_own_message_is_remembered() {
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    drive_from(
        &mut r,
        &mut now,
        Instant::ZERO + Duration::from_secs(5),
        pending,
    );
    // Past the hold of a node newly anchorless (spec "Sleepy nodes alone").
    let held = now + config.numbers.delivery_ttl + Duration::from_secs(1);
    drive(&mut r, &mut now, held);
    now = now.max(held);
    hear_neighbour(&mut r, &mut now, name(77), true);
    assert!(r.accepts_send(now));
    let send = AppCommand::Send {
        notify: false,
        dst_pos: config.node.position,
        dst_id: name(78),
        payload: b"held over the reboot",
        tag: 7,
    };
    r.handle(Event::App(send), now, &mut |_| {});
    let id = r.holding().next().expect("held");
    assert!(r.knows(id));
    let kept: Vec<_> = r.remembered(now).collect();
    let mut b = Node::new(config, 7);
    let away = Duration::from_secs(60);
    let exactly = crate::Away {
        shorter: away,
        longer: away,
    };
    b.rebooted(Some(exactly), None, now + away);
    for k in kept.iter().filter(|k| matches!(k, Kept::Record(_))) {
        assert!(b.remember(k, now + away));
    }
    let tag = b
        .records
        .get(id)
        .and_then(crate::tables::records::Record::tag);
    assert_eq!(tag, Some(7));
}

/// Boot `r` on battery, as its driver reports at boot: sleepy. Returns
/// the excursions it asked for, for [`drive_from`].
fn on_battery(r: &mut Node) -> Vec<Action> {
    let mut pending = Vec::new();
    let mut keep = |a: Action| {
        if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
            pending.push(a);
        }
    };
    r.handle(Event::Wakeup, Instant::ZERO, &mut keep);
    let power = Platform::Power { external: false };
    r.handle(Event::Platform(power), Instant::ZERO, &mut keep);
    assert!(r.sleepy());
    pending
}

/// Drive `r` from its own wakeups until `until`, completing every radio
/// action at once on a quiet channel. Returns the frames it sent.
fn drive(r: &mut Node, now: &mut Instant, until: Instant) -> Vec<(Instant, Frame)> {
    drive_from(r, now, until, Vec::new())
}

/// [`drive`], with `pending` the actions `r` has asked for already.
fn drive_from(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    pending: Vec<Action>,
) -> Vec<(Instant, Frame)> {
    let mut sent = Vec::new();
    drive_all(r, now, until, pending, &mut |t, a| {
        if let Action::Transmit(f) = a {
            sent.push((t, f));
        }
    });
    sent
}

/// [`drive_from`], returning the traces instead of the frames.
fn drive_traces(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    pending: Vec<Action>,
) -> Vec<Trace> {
    let mut traces = Vec::new();
    drive_all(r, now, until, pending, &mut |_, a| {
        if let Action::Trace(t) = a {
            traces.push(t);
        }
    });
    traces
}

/// Drive `r` as [`drive_from`] does, handing every action with its time
/// to `seen`.
fn drive_all(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    pending: Vec<Action>,
    seen: &mut dyn FnMut(Instant, Action),
) {
    drive_band(r, now, until, pending, &|_| false, seen);
}

/// [`drive_all`], with a preamble on the air whenever `r` checks a
/// channel that `taken` names.
fn drive_band(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    mut pending: Vec<Action>,
    taken: &dyn Fn(Channel) -> bool,
    seen: &mut dyn FnMut(Instant, Action),
) {
    loop {
        let event = match pending.pop() {
            Some(Action::Lbt(channel)) => Event::LbtDone {
                channel,
                busy: taken(channel),
                dbm: -130,
            },
            Some(Action::Rssi(channel)) => Event::RssiSample { channel, dbm: -130 },
            Some(Action::Transmit(f)) => {
                seen(*now, Action::Transmit(f));
                *now += mac::airtime(&f);
                Event::TxDone
            }
            Some(_) => continue,
            None => match r.next_wakeup() {
                Some(t) if t <= until => {
                    *now = (*now).max(t);
                    Event::Wakeup
                }
                _ => return,
            },
        };
        let t = *now;
        let id = r.id();
        r.handle(event, *now, &mut |a| match a {
            Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
            a => {
                if let Action::Trace(Trace::SlotHeartbeat { promoted, .. }) = a {
                    SLOT_HEARTBEATS.with(|s| s.borrow_mut().push((id, t, promoted)));
                }
                seen(t, a)
            }
        });
    }
}

std::thread_local! {
    /// Which node [`drive_band`] drove handed a slot heartbeat to the
    /// radio when, and whether it was another heartbeat that became the
    /// slot's (`Trace::SlotHeartbeat`): the transmission follows at once.
    static SLOT_HEARTBEATS: core::cell::RefCell<Vec<(NodeId, Instant, bool)>> =
        const { core::cell::RefCell::new(Vec::new()) };
}

/// Whether the heartbeat node `id` sent at `t` was a slot heartbeat, and
/// if so whether another heartbeat became it.
fn slot_heartbeat_at(id: NodeId, t: Instant) -> Option<bool> {
    SLOT_HEARTBEATS.with(|s| {
        s.borrow()
            .iter()
            .find(|&&(of, at, _)| of == id && at == t)
            .map(|&(_, _, p)| p)
    })
}

/// A new run of a test: the slot heartbeats of the runs before are
/// forgotten, as a node of another run may have the same ID and clock.
fn new_run() {
    SLOT_HEARTBEATS.with(|s| s.borrow_mut().clear());
}

/// A relay reset in place, after it has run and holds messages, does
/// what a new one does.
#[test]
fn a_reset_relay_is_a_new_one() {
    use crate::ids::NodeId;
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut used = Node::new(config, 1);
    let mut now = Instant::ZERO;
    drive(&mut used, &mut now, Instant::ZERO + Duration::from_secs(30));
    hear_neighbour(&mut used, &mut now, name(77), false);
    let send = AppCommand::Send {
        notify: false,
        dst_pos: config.node.position,
        dst_id: NodeId([1; 6]),
        payload: b"queued",
        tag: 0,
    };
    used.handle(Event::App(send), now, &mut |_| {});
    assert_eq!(used.holding().count(), 1);

    let other = Config {
        node: NodeFacts {
            position: Position::from_degrees(50.45, 30.52),
            ..config.node
        },
        ..config
    };
    used.reset(other, 2);
    let mut fresh = Node::new(other, 2);
    assert_eq!(used.holding().count(), 0);
    let until = Instant::ZERO + Duration::from_secs(60);
    let (mut t_used, mut t_fresh) = (Instant::ZERO, Instant::ZERO);
    let sent_used = drive(&mut used, &mut t_used, until);
    let sent_fresh = drive(&mut fresh, &mut t_fresh, until);
    assert!(!sent_fresh.is_empty());
    assert_eq!(sent_used, sent_fresh);
    assert_eq!(used.home(), fresh.home());
}

/// A relay with a delivery queued for a sleepy node in its window, which
/// the bucket fits at the instant returned, well within the window.
fn a_delivery_short_of_the_bucket() -> (Node, Instant, NodeId, Instant) {
    use crate::ids::MsgId;
    use crate::tables::budget::REPLY_RESERVE;
    use crate::tables::delivery::Queued;
    use crate::wire::Data;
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
    assert!(!r.booting());
    now = Instant::ZERO + Duration::from_secs(10);
    let node = NodeId([7; 6]);
    r.heard.heard(node, r.home, now);
    // Short of the DATA and the reply reserve by what the bucket refills
    // well within the window.
    let dst = r.config.node.position;
    let short = Duration::from_millis(20);
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: node,
        src_hop: r.id(),
        dst_pos: dst,
        dst_id: node,
        hops: 1,
        payload: b"later",
    };
    let frame = mac::frame(&Packet::Data(data), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let need = mac::airtime(&frame) + REPLY_RESERVE - short;
    let spend = r.radio.budget().available(now) - need;
    r.radio.budget_mut().record(spend, now);
    let id = MsgId::of(dst, node, b"later");
    let mut record = crate::tables::records::Record::new(id, None, (0, 0), now);
    record.set_done();
    let at = r.record_place().unwrap();
    r.records.put(at, record);
    let q = Queued::new(id, dst, node, b"later", false, now).unwrap();
    r.delivery.push(q, Default::default());
    r.forwarding.feed_due = true;
    r.handle(Event::Wakeup, now, &mut |_| {});
    assert!(r.queue.is_empty(), "taken with a spent bucket");
    let fits = r
        .radio
        .budget()
        .allowed_at(mac::airtime(&frame), REPLY_RESERVE, now)
        .unwrap();
    (r, now, node, fits)
}

/// A node whose bucket is nearly spent holds one message for a sleepy
/// node that has just beaten: it wakes when its bucket will fit the DATA
/// with the reply reserve, within the window, and sends it then. Unanswered,
/// the message waits for the next beat.
#[test]
fn a_delivery_waits_for_the_bucket_within_the_window() {
    let (mut r, mut now, node, fits) = a_delivery_short_of_the_bucket();
    assert_eq!(r.next_wakeup(), Some(fits));
    let window = r.heard.get(node).unwrap().awake_until;
    assert!(fits < window, "the bucket fits it in the window");
    let until = now + Duration::from_secs(60);
    let sent = drive(&mut r, &mut now, until);
    let datas: Vec<_> = sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(d)) if d.dst_hop == node))
        .collect();
    assert_eq!(
        datas.len(),
        3,
        "three attempts at a node that never answers"
    );
    let first = datas[0].0;
    assert!(
        first >= fits && first.since(fits) < Duration::from_millis(1),
        "sent {:?} after the bucket fit it",
        first.since(fits)
    );
    assert!(!r.heard.awake(node, now), "asleep until its next beat");
    assert_eq!(r.delivery.len(), 1, "it waits for the next beat");
}

/// Closing for a reboot the node chooses nothing, so its feed names no
/// wakeup: one it named before, for the bucket to fit a delivery, would
/// come and be left due, and the driver would wake it at that instant
/// without end (`docs/core-interface.md`, "Time"). The close called off,
/// the delivery goes at once.
#[test]
fn a_closing_node_s_feed_names_no_wakeup() {
    use crate::event::UpdateStore;
    let (mut r, now, node, fits) = a_delivery_short_of_the_bucket();
    let step = |s| Event::UpdateStore(UpdateStore::Reboot(s));
    r.handle(step(Reboot::Closing), now, &mut |_| {});
    r.handle(Event::Wakeup, fits, &mut |_| {});
    assert!(r.queue.is_empty(), "nothing chosen while closing");
    assert!(
        r.next_wakeup().is_none_or(|w| w > fits),
        "{:?}",
        r.left_due(fits)
    );
    r.handle(step(Reboot::Off), fits, &mut |_| {});
    assert!(r.queue.iter().any(|o| o.to == node), "delivered once open");
}

/// A DATA to a sleepy node goes ahead of everything in the send queue,
/// so a holder at its cap whose queued forwards outweigh its bucket still
/// delivers in the window (spec "Delivery queue").
#[test]
fn a_delivery_goes_ahead_of_the_queue_in_the_bucket_too() {
    use crate::ids::MsgId;
    use crate::tables::budget::REPLY_RESERVE;
    use crate::tables::delivery::Queued;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::{Data, MAX_PAYLOAD};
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
    now = Instant::ZERO + Duration::from_secs(10);
    let node = NodeId([7; 6]);
    r.heard.heard(node, r.home, now);
    let dst = r.config.node.position;
    // Forwards waiting for a ban, a quarter of the bucket's depth.
    let mut queued = Duration::ZERO;
    for k in 0..10u8 {
        let mut payload = [0u8; MAX_PAYLOAD];
        payload[0] = k;
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: r.home,
            dst_hop: NodeId::NONE,
            src_hop: r.id(),
            dst_pos: dst,
            dst_id: name(99),
            hops: 2,
            payload: &payload,
        };
        let frame = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        queued = queued + mac::airtime(&frame);
        let out = Outgoing {
            not_before: now + hour,
            ..Outgoing::of(&d, r.home, MIN_PREAMBLE_SYMBOLS, Kind::Forward)
        };
        r.queue.push(out).unwrap();
    }
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: node,
        src_hop: r.id(),
        dst_pos: dst,
        dst_id: node,
        hops: 0,
        payload: b"ahead",
    };
    let frame = mac::frame(&Packet::Data(data), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    // The bucket holds the delivery and the reply reserve, but not the
    // forwards as well.
    let need = mac::airtime(&frame) + REPLY_RESERVE + Duration::from_millis(1);
    assert!(need < queued);
    let spend = r.radio.budget().available(now) - need;
    r.radio.budget_mut().record(spend, now);
    let id = MsgId::of(dst, node, b"ahead");
    let mut record = crate::tables::records::Record::new(id, None, (0, 0), now);
    record.set_done();
    let at = r.record_place().unwrap();
    r.records.put(at, record);
    let q = Queued::new(id, dst, node, b"ahead", false, now).unwrap();
    r.delivery.push(q, Default::default());
    r.forwarding.feed_due = true;
    let mut checked = None;
    r.handle(Event::Wakeup, now, &mut |a| {
        if let Action::Lbt(c) = a {
            checked = Some(c);
        }
    });
    assert!(
        r.queue.iter().any(|o| o.kind == Kind::Deliver),
        "held back by the forwards behind it"
    );
    assert_eq!(checked, Some(r.home), "its hand-over starts at once");
}

/// Two packets arrive within one reply time, while a reading of the sweep
/// holds the radio (`docs/core-interface.md`, "Radio", rule 8). The second
/// finds the one owed-reply place taken: it gets no answer, and its sender's
/// retry, after the first ACK is gone, is taken.
#[test]
fn a_packet_that_cannot_be_answered_is_not_taken() {
    use crate::event::AppEvent;
    use crate::wire::Data;
    let hour = Duration::from_secs(3600);
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            sweep_interval: Duration::from_secs(1),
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
    assert!(!r.booting());
    let (a_home, b_home) = (Channel::new(5).unwrap(), Channel::new(6).unwrap());
    let packet = |home: Channel, from: u32, text: &'static [u8]| Data {
        notify: false,
        wrong: 0,
        sender_home: home,
        dst_hop: r.id(),
        src_hop: name(from),
        dst_pos: r.config.node.position,
        dst_id: r.id(),
        hops: 1,
        payload: text,
    };
    let (a, b) = (packet(a_home, 1, b"first"), packet(b_home, 2, b"second"));
    let bytes = |d: &Data<'_>| {
        let f = mac::frame(&Packet::Data(*d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        f.bytes[..f.len as usize].to_vec()
    };
    let (a_bytes, b_bytes) = (bytes(&a), bytes(&b));
    let received = |bytes| Event::Received {
        channel: Channel::new(3).unwrap(),
        rssi_dbm: -80,
        snr_db: 10,
        bytes,
    };
    let taken = |actions: &[Action], d: &Data<'_>| {
        actions.iter().any(
            |x| matches!(x, Action::App(AppEvent::Message { msg_id, .. }) if *msg_id == d.msg_id()),
        )
    };
    let acks = |sent: &[(Instant, Frame)], d: &Data<'_>, home| {
        sent.iter()
            .filter(|(_, f)| {
                f.channel == home
                    && matches!(Packet::decode(f.payload()), Ok(Packet::Ack(k)) if k.msg_id == d.msg_id().wire())
            })
            .count()
    };

    let frames = |got: &[(Instant, Action)]| -> Vec<(Instant, Frame)> {
        got.iter()
            .filter_map(|(t, x)| match x {
                Action::Transmit(f) => Some((*t, *f)),
                _ => None,
            })
            .collect()
    };
    let delivered = |got: &[(Instant, Action)], d: &Data<'_>| {
        got.iter().any(|(_, x)| {
            matches!(x, Action::App(AppEvent::Message { msg_id, .. }) if *msg_id == d.msg_id())
        })
    };

    // Run on until a reading of the sweep is outstanding, and hold it.
    let mut held = None;
    while held.is_none() {
        let t = r.next_wakeup().expect("the sweep is due");
        now = now.max(t);
        let mut pending = Vec::new();
        r.handle(Event::Wakeup, now, &mut |x| pending.push(x));
        for x in pending {
            match x {
                Action::Rssi(c) => held = Some(c),
                Action::Transmit(f) => {
                    now += mac::airtime(&f);
                    r.handle(Event::TxDone, now, &mut |_| {});
                }
                Action::Lbt(channel) => r.handle(
                    Event::LbtDone {
                        channel,
                        busy: false,
                        dbm: -130,
                    },
                    now,
                    &mut |_| {},
                ),
                _ => {}
            }
        }
    }
    now += Duration::from_millis(1);
    let mut actions = Vec::new();
    r.handle(received(&a_bytes), now, &mut |x| actions.push(x));
    assert!(!taken(&actions, &a), "not before its ACK");
    assert!(
        !actions.iter().any(|x| matches!(x, Action::Transmit(_))),
        "the radio is held: {actions:?}"
    );
    assert!(r.radio.replies.pending());

    now += Duration::from_millis(1);
    actions.clear();
    r.handle(received(&b_bytes), now, &mut |x| actions.push(x));
    assert!(
        actions
            .iter()
            .all(|x| matches!(x, Action::Trace(Trace::Silent { owed: true, .. }))),
        "{actions:?}"
    );
    assert!(r.records.get(b.msg_id()).is_none(), "B's packet was taken");

    // The reading completes: A's ACK goes, and A is taken with it.
    now += Duration::from_millis(1);
    actions.clear();
    r.handle(
        Event::RssiSample {
            channel: held.unwrap(),
            dbm: -130,
        },
        now,
        &mut |x| actions.push(x),
    );
    let until = now + Duration::from_millis(100);
    let mut got = Vec::new();
    drive_all(&mut r, &mut now, until, actions, &mut |t, x| {
        got.push((t, x))
    });
    let sent = frames(&got);
    assert_eq!(acks(&sent, &a, a_home), 1);
    assert_eq!(sent.len(), 1, "B's packet was answered");
    assert!(delivered(&got, &a));

    // B's retry, after the retry wait (spec "Retry wait").
    now += Duration::from_millis(200);
    let mut actions = Vec::new();
    r.handle(received(&b_bytes), now, &mut |x| actions.push(x));
    let until = now + Duration::from_millis(100);
    let mut got = Vec::new();
    drive_all(&mut r, &mut now, until, actions, &mut |t, x| {
        got.push((t, x))
    });
    assert_eq!(acks(&frames(&got), &b, b_home), 1);
    assert!(delivered(&got, &b));
}

/// The application may send only while the relay can take a message:
/// not while it has no live neighbour, not while it holds one of the
/// application's, and not while its bucket cannot hold a full frame on top
/// of what is queued; then the relay wakes when it can. A send offered
/// anyway is ignored. A message for a held-for sleepy node that finds the
/// delivery queue full is held until it has a place.
#[test]
fn the_application_waits_for_room() {
    use crate::ids::NodeId;
    use crate::tables::budget::DEPTH;
    use crate::tables::delivery::DELIVERY_QUEUE;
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
    r.handle(Event::Wakeup, now, &mut |_| {});
    assert!(!r.accepts_send(now), "alone");
    // From its boot, once it hears a neighbour.
    hear_neighbour(&mut r, &mut now, name(77), false);
    assert!(r.accepts_send(now), "booting");
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    assert!(r.accepts_send(now));

    // Messages for a sleepy node at this relay's position that is not
    // heard fill the delivery queue.
    let me = r.config.node.position;
    let send = |r: &mut Node, k: u8, now| {
        let cmd = AppCommand::Send {
            notify: false,
            dst_pos: me,
            dst_id: NodeId([1; 6]),
            payload: &[k],
            tag: 0,
        };
        r.handle(Event::App(cmd), now, &mut |_| {});
    };
    for k in 0..=DELIVERY_QUEUE as u8 {
        assert!(r.accepts_send(now), "message {k}");
        send(&mut r, k, now);
    }
    assert_eq!(r.holding().count(), DELIVERY_QUEUE + 1, "one held");
    assert!(!r.accepts_send(now));
    send(&mut r, 254, now);
    assert_eq!(
        r.holding().count(),
        DELIVERY_QUEUE + 1,
        "taken while holding"
    );
    // A delivery TTL on, the messages queued are dropped for their age
    // and make way for the held one; the application may send again.
    let ttl = r.config.numbers.delivery_ttl;
    let until = now + ttl + Duration::from_secs(1);
    drive(&mut r, &mut now, until);
    assert!(!r.queue.iter().any(|o| o.held()));
    assert_eq!(r.holding().count(), 1, "the held one, now queued");
    hear_neighbour(&mut r, &mut now, name(77), false);
    assert!(r.accepts_send(now));

    // A bucket spent down to a full frame keeps the application
    // waiting until it has refilled that much, and wakes the relay then.
    let mut r = Node::new(config, 1);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    hear_neighbour(&mut r, &mut now, name(77), false);
    r.radio.budget_mut().record(DEPTH, now);
    r.handle(Event::Wakeup, now, &mut |_| {});
    assert!(!r.accepts_send(now));
    let ready = r.next_wakeup().expect("a wakeup for the application");
    assert!(ready > now);
    assert!(!r.accepts_send(Instant::from_micros(ready.as_micros() - 1)));
    assert!(r.accepts_send(ready));
}

/// A relay neighbour that reboots sleepy and bursts without an anchor is
/// no way on until its anchorless beat is heard: the application waits as
/// with no neighbour, and no next hop is counted (spec "Neighbour table").
#[test]
fn a_neighbour_s_burst_is_no_way_on() {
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
    hear_neighbour(&mut r, &mut now, name(77), false);
    assert!(r.accepts_send(now));
    let me = r.config.node.position;
    let ping = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Anchorless,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: true,
        timing: None,
        id: name(77),
        short: Position {
            lat: me.lat + 10_000,
            ..me
        }
        .short(),
        section: None,
    };
    now += Duration::from_secs(1);
    hear(&mut r, &mut now, &Packet::Heartbeat(ping));
    assert!(!r.accepts_send(now), "its burst");
    assert_eq!(r.load(now).candidates, 0);
    now += Duration::from_secs(1);
    hear_neighbour(&mut r, &mut now, name(77), true);
    assert!(r.accepts_send(now), "its anchorless beat");
    assert_eq!(r.load(now).candidates, 1);
    now += Duration::from_secs(1);
    hear(&mut r, &mut now, &Packet::Heartbeat(ping));
    assert!(r.accepts_send(now), "in anchorless mode, it scans");
}

/// With the regular room closed by the bucket, a packet that has come two
/// hops takes hop place 2, then 1; a sleepy node's own, or a third from two
/// hops out, is refused. A place frees when its frame leaves. With no
/// neighbours, each packet would go back its own way.
#[test]
fn a_packet_that_has_travelled_takes_a_hop_place() {
    use crate::wire::{Data, MAX_PAYLOAD};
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
    now = Instant::ZERO + Duration::from_secs(10);
    // Room for replies, not for a full frame on top of the reserve.
    let spend = r.radio.budget().available(now) - Duration::from_millis(300);
    r.radio.budget_mut().record(spend, now);
    let far = Position {
        lat: r.config.node.position.lat + 100_000,
        ..r.config.node.position
    };
    let home = Channel::new(5).unwrap();
    let offer = |r: &mut Node, now: &mut Instant, tag: u8, hops: u32| {
        let payload = [tag; MAX_PAYLOAD];
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: home,
            dst_hop: r.id(),
            src_hop: name(tag.into()),
            dst_pos: far,
            dst_id: NOBODY,
            hops,
            payload: &payload,
        };
        let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut refused = None;
        let mut pending = Vec::new();
        r.handle(event, *now, &mut |a| match a {
            Action::Trace(Trace::Refused { reason, .. }) => refused = Some(reason),
            Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
            _ => {}
        });
        // Send the reply, so the next packet can be answered.
        let until = *now + Duration::from_millis(100);
        drive_from(r, now, until, pending);
        let place = r
            .queue
            .iter()
            .find(|o| o.msg_id() == d.msg_id())
            .map(|o| o.place);
        (place, refused)
    };
    assert_eq!(offer(&mut r, &mut now, 1, 0), (None, Some(Refused::Budget)));
    assert_eq!(offer(&mut r, &mut now, 2, 2), (Some(2), None));
    assert_eq!(offer(&mut r, &mut now, 3, 2), (Some(1), None));
    assert_eq!(offer(&mut r, &mut now, 4, 2), (None, Some(Refused::Budget)));
    r.queue.retain(|_, o| o.place != 1);
    assert_eq!(offer(&mut r, &mut now, 5, 2), (Some(1), None));
    assert_eq!(r.queue.regular(), 0);
}

/// A full record table gives up the least recently active record of a
/// message this relay does not hold (spec "Message records").
#[test]
fn a_waiting_message_keeps_its_record() {
    use crate::ids::MsgId;
    use crate::tables::records::{Record, HELD, RECORDS};
    use crate::wire::{Data, MAX_PAYLOAD};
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
    now = Instant::ZERO + Duration::from_secs(10);
    // Room for replies only: what is taken waits in a hop place.
    let spend = r.radio.budget().available(now) - Duration::from_millis(300);
    r.radio.budget_mut().record(spend, now);
    let far = Position {
        lat: r.config.node.position.lat + 100_000,
        ..r.config.node.position
    };
    let offer = |r: &mut Node, now: &mut Instant, tag: u8, hops: u32| {
        let payload = [tag; MAX_PAYLOAD];
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: Channel::new(5).unwrap(),
            dst_hop: r.id(),
            src_hop: name(1),
            dst_pos: far,
            dst_id: NOBODY,
            hops,
            payload: &payload,
        };
        let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut pending = Vec::new();
        r.handle(event, *now, &mut |a| {
            if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
                pending.push(a)
            }
        });
        let until = *now + Duration::from_millis(100);
        drive_from(r, now, until, pending);
        d.msg_id()
    };
    let waiting = offer(&mut r, &mut now, 1, 2);
    assert!(r.queue.iter().any(|o| o.msg_id() == waiting));
    // Every other record newer.
    let later = now + Duration::from_secs(1);
    for i in 1..RECORDS as u32 {
        let at = r.records.place(|_| false).unwrap();
        r.records
            .put(at, Record::new(MsgId::test(i), None, (0, 0), later));
    }
    assert!(r.records.is_full());
    now = later + Duration::from_secs(1);
    let next = offer(&mut r, &mut now, 2, 3);
    assert!(
        r.records.get(waiting).is_some(),
        "the waiting message's record went"
    );
    assert!(r.records.get(next).is_some());
    assert!(
        r.records.get(MsgId::test(1)).is_none(),
        "the oldest not held went"
    );
    // What a relay holds stays within its places, so a record place
    // is always found.
    assert!(r.queue.len() <= HELD);
    assert!(r.record_place().is_some());
}

/// Entries waiting for one busy neighbour keep their arrival order
/// through bans that end and recur, and of equals the oldest is offered
/// first each time.
#[test]
fn waiting_entries_keep_arrival_order_through_bans() {
    use crate::ids::MsgId;
    use crate::tables::budget::BAN;
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::{Ack, Data, Heartbeat};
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
    let me = r.config.node.position;
    let b = Position {
        lat: me.lat + 5_000,
        ..me
    };
    let far = Position {
        lat: me.lat + 100_000,
        ..me
    };
    let (home, b_home) = (r.home, Channel::new(5).unwrap());
    let hear = |r: &mut Node, now: Instant, p: &Packet<'_>| {
        let f = mac::frame(p, home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut pending = Vec::new();
        r.handle(event, now, &mut |a| pending.push(a));
        pending
    };
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: b_home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: id_of(b),
        short: b.short(),
        section: None,
    };
    hear(&mut r, now, &Packet::Heartbeat(hb));
    // Four forwards for B, queued in this order.
    let mut ids = Vec::new();
    for tag in 0..4u8 {
        let payload = [tag];
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: home,
            dst_hop: name(0),
            src_hop: r.id(),
            dst_pos: far,
            dst_id: NOBODY,
            hops: 2,
            payload: &payload,
        };
        let parent = Some((name(7), Channel::new(6).unwrap()));
        let at = r.record_place().unwrap();
        r.records
            .put(at, Record::new(d.msg_id(), parent, (1, 0), now));
        r.queue
            .push(Outgoing::of(&d, home, MIN_PREAMBLE_SYMBOLS, Kind::Forward))
            .unwrap();
        ids.push(d.msg_id());
    }
    // B refuses the first `refusals` offers, then takes everything.
    let refusals = 3;
    let mut offers: Vec<(Instant, MsgId)> = Vec::new();
    let until = now + Duration::from_secs(20);
    let mut pending: Vec<Action> = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    loop {
        let event = match pending.pop() {
            Some(Action::Lbt(channel)) => Event::LbtDone {
                channel,
                busy: false,
                dbm: -130,
            },
            Some(Action::Rssi(channel)) => Event::RssiSample { channel, dbm: -130 },
            Some(Action::Transmit(f)) => {
                now += mac::airtime(&f);
                r.handle(Event::TxDone, now, &mut |a| pending.push(a));
                if let Ok(Packet::Data(d)) = Packet::decode(f.payload()) {
                    let id = d.msg_id();
                    offers.push((now, id));
                    now += Duration::from_millis(5);
                    let reply = Packet::Ack(Ack {
                        msg_id: id.wire(),
                        from: id_of(b),
                        to: r.id(),
                        outcome: match offers.len() <= refusals {
                            true => Outcome::Refused(1),
                            false => Outcome::Taken,
                        },
                    });
                    pending.extend(hear(&mut r, now, &reply));
                }
                continue;
            }
            Some(_) => continue,
            None => match r.next_wakeup() {
                Some(t) if t <= until => {
                    now = now.max(t);
                    Event::Wakeup
                }
                _ => break,
            },
        };
        r.handle(event, now, &mut |a| pending.push(a));
        if offers.len() == refusals {
            // Every ban has ended and recurred: the queue is as it came.
            let queued: Vec<_> = r.queue.iter().map(|o| o.msg_id()).collect();
            assert_eq!(queued, ids, "arrival order");
        }
    }
    let offered: Vec<_> = offers.iter().map(|(_, id)| *id).collect();
    // The oldest is offered at every ban's end, then each in turn.
    let mut expect = std::vec![ids[0]; refusals];
    expect.extend(&ids);
    assert_eq!(offered, expect);
    for w in offers[..=refusals].windows(2) {
        assert!(w[1].0.since(w[0].0) >= BAN, "offered within the ban");
    }
    assert!(r.queue.is_empty());
}

/// A message that has waited for a ban goes ahead of those that have not,
/// the most travelled first, for as long as it is queued
/// (spec "Overload waits"). A waits for D's ban behind K and M, which go to
/// E; when the ban ends A goes ahead of M, D refuses it, and A goes round D
/// to E, still ahead of M.
#[test]
fn a_message_that_waited_keeps_its_turn() {
    use crate::ids::MsgId;
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::{Ack, Data};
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
    let me = r.config.node.position;
    // D is A's best way north; E, north-east, its second, and the only
    // way east.
    let d_pos = Position {
        lat: me.lat + 10_000,
        ..me
    };
    let e_pos = Position {
        lat: me.lat + 4_000,
        lon: me.lon + 4_000,
    };
    for (p, home) in [(d_pos, 5), (e_pos, 7)] {
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(home).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: id_of(p),
            short: p.short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    }
    let (d, e) = (id_of(d_pos), id_of(e_pos));
    let north = Position {
        lat: me.lat + 100_000,
        ..me
    };
    let east = Position {
        lon: me.lon + 100_000,
        ..me
    };
    // K, M and A, queued in this order.
    let home = r.home;
    let mut ids = Vec::new();
    for (tag, dst_pos, hops) in [(0u8, east, 1u32), (1, east, 2), (2, north, 9)] {
        let payload = [tag];
        let data = Data {
            notify: false,
            wrong: 0,
            sender_home: home,
            dst_hop: name(0),
            src_hop: r.id(),
            dst_pos,
            dst_id: NOBODY,
            hops,
            payload: &payload,
        };
        let parent = Some((name(7), Channel::new(6).unwrap()));
        let at = r.record_place().unwrap();
        r.records
            .put(at, Record::new(data.msg_id(), parent, (1, 0), now));
        // Queued as an arrival queues it, routed: A's way, kept, is D.
        let out = Outgoing::of(&data, home, MIN_PREAMBLE_SYMBOLS, Kind::Forward);
        assert!(r.push_forward(out, 0, now, &mut |_| {}));
        ids.push(data.msg_id());
    }
    // D's ban ends while K is handed over.
    r.neighbours.refused(d, now + Duration::from_millis(1));
    let answer = |r: &mut Node, now: Instant, p: &Packet<'_>| {
        let f = mac::frame(p, home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut pending = Vec::new();
        r.handle(event, now, &mut |a| pending.push(a));
        pending
    };
    // D refuses everything, E takes everything.
    let mut offers: Vec<(NodeId, MsgId)> = Vec::new();
    let until = now + Duration::from_secs(20);
    let mut pending: Vec<Action> = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    loop {
        let event = match pending.pop() {
            Some(Action::Lbt(channel)) => Event::LbtDone {
                channel,
                busy: false,
                dbm: -130,
            },
            Some(Action::Rssi(channel)) => Event::RssiSample { channel, dbm: -130 },
            Some(Action::Transmit(f)) => {
                now += mac::airtime(&f);
                r.handle(Event::TxDone, now, &mut |a| pending.push(a));
                if let Ok(Packet::Data(data)) = Packet::decode(f.payload()) {
                    let id = data.msg_id();
                    offers.push((data.dst_hop, id));
                    now += Duration::from_millis(5);
                    let from = data.dst_hop;
                    let reply = Packet::Ack(Ack {
                        msg_id: id.wire(),
                        from,
                        to: r.id(),
                        outcome: match from == d {
                            true => Outcome::Refused(8),
                            false => Outcome::Taken,
                        },
                    });
                    pending.extend(answer(&mut r, now, &reply));
                }
                continue;
            }
            Some(_) => continue,
            None => match r.next_wakeup() {
                Some(t) if t <= until => {
                    now = now.max(t);
                    Event::Wakeup
                }
                _ => break,
            },
        };
        r.handle(event, now, &mut |a| pending.push(a));
    }
    let [k, m, a] = [ids[0], ids[1], ids[2]];
    assert_eq!(offers, [(e, k), (d, a), (e, a), (e, m)]);
    assert!(r.queue.is_empty());
}

/// The mark that a message waited for a ban outlasts its offer (spec
/// "Overload waits").
#[test]
fn the_offer_keeps_the_mark() {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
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
    let me = r.config.node.position;
    let d_pos = Position {
        lat: me.lat + 10_000,
        ..me
    };
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: Channel::new(5).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: id_of(d_pos),
        short: d_pos.short(),
        section: None,
    };
    hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    let home = r.home;
    let payload = [0];
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: Position {
            lat: me.lat + 100_000,
            ..me
        },
        dst_id: NOBODY,
        hops: 9,
        payload: &payload,
    };
    let at = r.record_place().unwrap();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    r.records
        .put(at, Record::new(data.msg_id(), parent, (1, 0), now));
    r.queue
        .push(Outgoing::of(
            &data,
            home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();
    r.neighbours
        .refused(id_of(d_pos), now + Duration::from_millis(1));
    r.handle(Event::Wakeup, now, &mut |_| {});
    assert!(r.queue.get(0).unwrap().waited, "it waits for D's ban");
    now = r.next_wakeup().unwrap();
    r.handle(Event::Wakeup, now, &mut |_| {});
    assert!(r.queue.current().is_some(), "its hand-over has started");
    assert!(r.queue.get(0).unwrap().waited);
}

/// Two relays offer one message to the same neighbour D at once, as a
/// retry after a lost ACK and a return can. D's answers to the other
/// sender, C, neither end this relay's hand-over nor ban D here; only D's
/// answer to this relay does.
#[test]
fn an_answer_to_another_sender_is_not_ours() {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::{Ack, Data, Heartbeat};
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
    let me = r.config.node.position;
    let d_pos = Position {
        lat: me.lat + 5_000,
        ..me
    };
    let far = Position {
        lat: me.lat + 100_000,
        ..me
    };
    let home = r.home;
    let hear = |r: &mut Node, now: Instant, p: &Packet<'_>| {
        let f = mac::frame(p, home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut actions = Vec::new();
        r.handle(event, now, &mut |a| actions.push(a));
        actions
    };
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: Channel::new(5).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: id_of(d_pos),
        short: d_pos.short(),
        section: None,
    };
    hear(&mut r, now, &Packet::Heartbeat(hb));
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: far,
        dst_id: NOBODY,
        hops: 2,
        payload: b"one message, two senders",
    };
    let id = data.msg_id();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    let at = r.record_place().unwrap();
    r.records.put(at, Record::new(id, parent, (1, 0), now));
    r.queue
        .push(Outgoing::of(
            &data,
            home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();

    // Run until the offer to D has gone out.
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    loop {
        let event = match pending.pop().expect("the offer is sent") {
            Action::Lbt(channel) => Event::LbtDone {
                channel,
                busy: false,
                dbm: -130,
            },
            Action::Rssi(channel) => Event::RssiSample { channel, dbm: -130 },
            Action::Transmit(f) => {
                assert!(matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))));
                now += mac::airtime(&f);
                r.handle(Event::TxDone, now, &mut |_| {});
                break;
            }
            _ => continue,
        };
        r.handle(event, now, &mut |a| pending.push(a));
    }
    let to_me = Ack {
        msg_id: id.wire(),
        from: id_of(d_pos),
        to: r.id(),
        outcome: Outcome::Taken,
    };
    let to_c = Ack {
        to: name(0x0c0c_0c0c),
        ..to_me
    };
    let banned = |r: &Node, now| {
        r.neighbours()
            .any(|n| n.position == d_pos && r.neighbours.is_banned(n, now))
    };
    now += Duration::from_millis(5);
    for answer in [
        to_c,
        Ack {
            outcome: Outcome::Refused(1),
            ..to_c
        },
    ] {
        let actions = hear(&mut r, now, &Packet::Ack(answer));
        assert!(r.awaiting_ack(), "{answer:?} ended the hand-over");
        assert!(!banned(&r, now), "{answer:?} banned D");
        assert!(!actions.iter().any(|a| matches!(a, Action::Trace(_))));
    }
    let actions = hear(&mut r, now, &Packet::Ack(to_me));
    assert!(r.handover_idle() && r.queue.is_empty());
    assert!(actions.iter().any(|a| matches!(
        a,
        Action::Trace(Trace::Forwarded { msg_id, .. }) if *msg_id == id
    )));
}

/// A neighbour whose heartbeats stop being heard but which answers
/// hand-overs stays in the table past the 390 s a heartbeat alone keeps it
/// (spec "Neighbour table", "The ACK").
#[test]
fn a_neighbour_that_answers_stays_live() {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::{Ack, Data};
    let hour = Duration::from_secs(3600);
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            sweep_interval: hour,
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
    // Past the burst of its boot.
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(20));
    let me = r.config.node.position;
    let d_pos = Position {
        lat: me.lat + 5_000,
        ..me
    };
    let far = Position {
        lat: me.lat + 100_000,
        ..me
    };
    let home = r.home;
    let hear = |r: &mut Node, now: Instant, p: &Packet<'_>| {
        let f = mac::frame(p, home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut actions = Vec::new();
        r.handle(event, now, &mut |a| actions.push(a));
        actions
    };
    let heard_at = now;
    hear(
        &mut r,
        now,
        &Packet::Heartbeat(Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(5).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: id_of(d_pos),
            short: d_pos.short(),
            section: None,
        }),
    );
    let expiry = r.neighbours.params().expire_after;
    assert_eq!(expiry, Duration::from_secs(390));
    let live = |r: &Node, now| r.neighbours.live(now).any(|(_, n)| n.position == d_pos);

    // Hand D a message and let D answer, taking it, then refusing one.
    let answer = |r: &mut Node, now: &mut Instant, tag: u8, refused: bool| {
        let payload = [tag];
        let data = Data {
            notify: false,
            wrong: 0,
            sender_home: home,
            dst_hop: name(0),
            src_hop: r.id(),
            dst_pos: far,
            dst_id: NOBODY,
            hops: 2,
            payload: &payload,
        };
        let id = data.msg_id();
        let parent = Some((name(7), Channel::new(6).unwrap()));
        let at = r.record_place().unwrap();
        r.records.put(at, Record::new(id, parent, (1, 0), *now));
        r.queue
            .push(Outgoing::of(
                &data,
                home,
                MIN_PREAMBLE_SYMBOLS,
                Kind::Forward,
            ))
            .unwrap();
        let until = *now + Duration::from_millis(100);
        let mut pending = Vec::new();
        r.handle(Event::Wakeup, *now, &mut |a| pending.push(a));
        let sent = drive_from(r, now, until, pending);
        assert!(sent
            .iter()
            .any(|(_, f)| f.channel == Channel::new(5).unwrap()));
        let ack = Ack {
            msg_id: id.wire(),
            from: id_of(d_pos),
            to: r.id(),
            outcome: match refused {
                true => Outcome::Refused(1),
                false => Outcome::Taken,
            },
        };
        let pending = hear(r, *now, &Packet::Ack(ack));
        r.queue.retain(|_, _| false);
        let until = *now + Duration::from_millis(100);
        drive_from(r, now, until, pending);
    };
    now = heard_at + (expiry - Duration::from_secs(10));
    answer(&mut r, &mut now, 1, false);
    let taken_at = now;
    assert!(live(&r, heard_at + expiry), "taken: alive");
    now = taken_at + (expiry - Duration::from_secs(10));
    answer(&mut r, &mut now, 2, true);
    let refused_at = now;
    assert!(live(&r, taken_at + expiry), "refused: alive");
    assert!(!live(&r, refused_at + expiry), "silent: expired");
}

/// A running relay with two neighbours, both banned for one [`BAN`]
/// from the returned instant, and a destination far beyond them.
fn with_every_neighbour_banned() -> (Node, Instant, Position) {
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
    let me = r.config.node.position;
    for k in 1..=2 {
        let at = Position {
            lat: me.lat + 5_000 * k,
            ..me
        };
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(5).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: id_of(at),
            short: at.short(),
            section: None,
        };
        r.neighbours.heard(&hb, at, -80, &r.plane, now, r.hearer());
        r.neighbours.refused(hb.id, now + BAN);
    }
    let far = Position {
        lat: me.lat + 100_000,
        ..me
    };
    (r, now, far)
}

/// Offer `r` a full DATA to `dst` received with `hops`, a sleepy node's
/// own at 0, and send its reply. Returns the place it took and why it was
/// refused, if it was.
fn offer_data(
    r: &mut Node,
    now: &mut Instant,
    dst: Position,
    tag: u8,
    hops: u32,
) -> (Option<u8>, Option<Refused>) {
    let (place, refused, _) = offer_dropped(r, now, dst, tag, hops);
    (place, refused)
}

/// [`offer_data`], also returning why the message was dropped, if it
/// was.
fn offer_dropped(
    r: &mut Node,
    now: &mut Instant,
    dst: Position,
    tag: u8,
    hops: u32,
) -> (
    Option<u8>,
    Option<Refused>,
    Option<crate::event::DropReason>,
) {
    use crate::wire::{Data, MAX_PAYLOAD};
    let payload = [tag; MAX_PAYLOAD];
    let d = Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(1),
        dst_pos: dst,
        dst_id: NOBODY,
        hops,
        payload: &payload,
    };
    let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let (mut refused, mut dropped) = (None, None);
    let mut pending = Vec::new();
    r.handle(event, *now, &mut |a| match a {
        Action::Trace(Trace::Refused { reason, .. }) => refused = Some(reason),
        Action::Trace(Trace::Dropped { reason, .. }) => dropped = Some(reason),
        Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
        _ => {}
    });
    // The take, and a drop at the take, come with the ACK.
    let until = *now + Duration::from_millis(100);
    for t in drive_traces(r, now, until, pending) {
        if let Trace::Dropped { reason, .. } = t {
            dropped = Some(reason);
        }
    }
    let place = r
        .queue
        .iter()
        .find(|o| o.msg_id() == d.msg_id())
        .map(|o| o.place);
    (place, refused, dropped)
}

/// No message ends by age on its way (spec "Overload waits"): packets
/// wait for their neighbours' bans, in the regular room or a hop place,
/// as long as the bans last.
#[test]
fn a_message_waits_whatever_its_age() {
    let (mut r, start, far) = with_every_neighbour_banned();
    let mut now = start;
    assert_eq!(
        offer_dropped(&mut r, &mut now, far, 1, 2),
        (Some(0), None, None)
    );
    let spend = r.radio.budget().available(now) - Duration::from_millis(300);
    r.radio.budget_mut().record(spend, now);
    // A count higher than the first's passes the gate (spec "Receiving DATA").
    assert_eq!(
        offer_dropped(&mut r, &mut now, far, 2, 3),
        (Some(3), None, None)
    );
    // The neighbours do not answer: the messages wait for their bans
    // until three silences in a row make each neighbour tried for them
    // (spec "Next hop").
    let until = start + Duration::from_secs(11);
    let sent = drive(&mut r, &mut now, until);
    let offers = sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .count();
    assert!(offers >= 3, "{offers}");
    assert_eq!(r.holding().count(), 2, "both kept");
}

/// A packet already in the network is taken under the same bans, into
/// the regular room and, with the bucket spent, a hop place: the hop
/// places' argument against gridlock needs every such packet to move on
/// (spec "Overload waits").
#[test]
fn a_packet_in_the_network_is_taken_whatever_the_bans() {
    let (mut r, mut now, far) = with_every_neighbour_banned();
    assert_eq!(offer_data(&mut r, &mut now, far, 1, 2), (Some(0), None));
    let spend = r.radio.budget().available(now) - Duration::from_millis(300);
    r.radio.budget_mut().record(spend, now);
    // A count higher than the first's passes the gate (spec "Receiving DATA").
    assert_eq!(offer_data(&mut r, &mut now, far, 2, 3), (Some(3), None));
}

/// A hand-over carries the record's highest count plus one, stamped at
/// its first transmission and repeated by its retries; readdressed after a
/// failure it carries its new first transmission's count; one that
/// succeeds raises the highest to its count (spec "Hop count").
#[test]
fn a_hand_over_stamps_its_count_at_its_first_transmission() {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::{Ack, Data};
    let (mut r, start, far) = with_every_neighbour_banned();
    let mut now = start + BAN;
    let me = r.config.node.position;
    let [near, nearest] = [1, 2].map(|k| Position {
        lat: me.lat + 5_000 * k,
        ..me
    });
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: far,
        dst_id: NOBODY,
        hops: 2,
        payload: b"count",
    };
    let id = data.msg_id();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    let at = r.record_place().unwrap();
    r.records.put(at, Record::new(id, parent, (1, 0), now));
    r.queue
        .push(Outgoing::of(
            &data,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();
    // A copy with a higher count arrived since it was queued.
    r.records
        .get_mut(id)
        .unwrap()
        .received(name(8), (6, 0), now);

    let counts = |sent: &[(Instant, Frame)], to: Position| -> Vec<u32> {
        sent.iter()
            .filter_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) if d.dst_hop == id_of(to) => Some(d.hops),
                _ => None,
            })
            .collect()
    };
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let until = now;
    let mut sent = drive_from(&mut r, &mut now, until, pending);
    while counts(&sent, nearest).len() < 3 {
        let until = now + Duration::from_millis(10);
        sent.extend(drive(&mut r, &mut now, until));
        now = now.max(until);
        assert!(now < start + Duration::from_secs(10), "no third attempt");
    }
    assert_eq!(counts(&sent, nearest), [7, 7, 7], "stamped, then repeated");
    // Another copy arrives during the last attempt.
    r.records
        .get_mut(id)
        .unwrap()
        .received(name(8), (9, 0), now);
    while counts(&sent, near).is_empty() {
        let until = now + Duration::from_millis(10);
        sent.extend(drive(&mut r, &mut now, until));
        now = now.max(until);
        assert!(now < start + Duration::from_secs(10), "not readdressed");
    }
    assert_eq!(counts(&sent, near), [10], "readdressed: stamped again");
    let ack = Ack {
        msg_id: id.wire(),
        from: id_of(near),
        to: r.id(),
        outcome: Outcome::Taken,
    };
    let f = mac::frame(&Packet::Ack(ack), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    r.handle(event, now, &mut |_| {});
    assert_eq!(r.records.get(id).unwrap().highest_hops(), 10);
}

/// A retransmission, the same sender and count again, is ACKed and not
/// taken; so is another copy while this relay holds one
/// (spec "Receiving DATA"). Here the relay holds the message, waiting for
/// its banned neighbours.
#[test]
fn a_retransmission_or_a_copy_while_holding_is_only_acked() {
    use crate::wire::Data;
    let (mut r, mut now, far) = with_every_neighbour_banned();
    let offer = |r: &mut Node, now: &mut Instant, from: u32, hops: u32| {
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: Channel::new(5).unwrap(),
            dst_hop: r.id(),
            src_hop: name(from),
            dst_pos: far,
            dst_id: NOBODY,
            hops,
            payload: b"again",
        };
        let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut pending = Vec::new();
        r.handle(event, *now, &mut |a| pending.push(a));
        let until = *now + Duration::from_millis(100);
        let acks: Vec<_> = drive_from(r, now, until, pending)
            .into_iter()
            .filter_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Ack(a)) => Some(a),
                _ => None,
            })
            .collect();
        let held = r.queue.iter().filter(|o| o.msg_id() == d.msg_id());
        (acks, held.count())
    };
    let taken = |acks: &[crate::wire::Ack]| acks.len() == 1 && acks[0].outcome == Outcome::Taken;
    let (acks, held) = offer(&mut r, &mut now, 1, 2);
    assert!(taken(&acks) && held == 1, "the first is taken");
    let (acks, held) = offer(&mut r, &mut now, 1, 2);
    assert!(
        taken(&acks) && held == 1,
        "its retransmission is only ACKed"
    );
    let (acks, held) = offer(&mut r, &mut now, 9, 2);
    assert!(taken(&acks) && held == 1, "another copy too, while held");
}

/// Once the relay a message is addressed to has taken it from this one,
/// a later copy is only ACKed, wherever it comes from
/// (spec "Receiving DATA").
#[test]
fn a_copy_after_the_addressed_relay_took_it_is_only_acked() {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::{Ack, Data};
    let (mut r, start, _) = with_every_neighbour_banned();
    let mut now = start + BAN;
    let me = r.config.node.position;
    let addressed = Position {
        lat: me.lat + 10_000,
        ..me
    };
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: addressed,
        dst_id: id_of(addressed),
        hops: 2,
        payload: b"arrived",
    };
    let id = data.msg_id();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    let at = r.record_place().unwrap();
    r.records.put(at, Record::new(id, parent, (1, 0), now));
    r.queue
        .push(Outgoing::of(
            &data,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let until = now + Duration::from_millis(50);
    let sent = drive_from(&mut r, &mut now, until, pending);
    assert!(sent.iter().any(|(_, f)| matches!(
        Packet::decode(f.payload()),
        Ok(Packet::Data(d)) if d.dst_hop == id_of(addressed)
    )));
    let hear = |r: &mut Node, now: &mut Instant, p: &Packet<'_>| {
        let f = mac::frame(p, r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut pending = Vec::new();
        r.handle(event, *now, &mut |a| pending.push(a));
        let until = *now + Duration::from_millis(100);
        drive_from(r, now, until, pending)
    };
    let ack = Ack {
        msg_id: id.wire(),
        from: id_of(addressed),
        to: r.id(),
        outcome: Outcome::Taken,
    };
    hear(&mut r, &mut now, &Packet::Ack(ack));
    assert!(r.records.get(id).unwrap().done());
    assert!(r.queue.is_empty());
    let copy = Data {
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(9),
        hops: 5,
        ..data
    };
    let sent = hear(&mut r, &mut now, &Packet::Data(copy));
    let acks: Vec<_> = sent
        .iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Ack(a)) => Some(a),
            _ => None,
        })
        .collect();
    assert!(
        acks.len() == 1 && acks[0].outcome == Outcome::Taken,
        "{acks:?}"
    );
    assert!(r.queue.is_empty(), "taken");
}

/// The relay's own application waits while every neighbour is banned,
/// and the relay wakes when the first ban ends.
#[test]
fn the_application_waits_while_every_neighbour_is_banned() {
    let (mut r, now, _) = with_every_neighbour_banned();
    r.handle(Event::Wakeup, now, &mut |_| {});
    assert!(!r.accepts_send(now));
    assert_eq!(r.next_wakeup(), Some(now + BAN));
    assert!(r.accepts_send(now + BAN));
}

/// A relay with two neighbours toward a far destination, D nearer to it
/// than E, holding a forward of a message whose record has highest
/// count 1, with its hand-over to D on the air (spec "Next hop"). The
/// relay, the time, the message and the two neighbours' positions.
fn handing_to_the_nearer(text: &[u8]) -> (Node, Instant, MsgId, Position, Position) {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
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
    let me = r.config.node.position;
    let [d_pos, e_pos] = [10_000, 5_000].map(|k| Position {
        lat: me.lat + k,
        ..me
    });
    let far = Position {
        lat: me.lat + 100_000,
        ..me
    };
    for (p, home) in [(d_pos, 5), (e_pos, 7)] {
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(home).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: id_of(p),
            short: p.short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    }
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: far,
        dst_id: NOBODY,
        hops: 2,
        payload: text,
    };
    let id = data.msg_id();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    let at = r.record_place().unwrap();
    r.records.put(at, Record::new(id, parent, (1, 0), now));
    r.queue
        .push(Outgoing::of(
            &data,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();
    let sent = until_sent(&mut r, &mut now, Vec::new());
    assert_eq!(data_to(&sent), [(id_of(d_pos), 2)], "D first");
    (r, now, id, d_pos, e_pos)
}

/// `r` hears the heartbeat of neighbour `id`, a relay or, `alone`, a
/// sleepy node without an anchor, a little north of it: it has a live
/// neighbour, as its application's message needs (spec "Receiving DATA").
fn hear_neighbour(r: &mut Node, now: &mut Instant, id: NodeId, alone: bool) {
    let me = r.config.node.position;
    let p = Position {
        lat: me.lat + 10_000,
        ..me
    };
    let hb = Heartbeat {
        sent: 0,
        role: if alone {
            HeartbeatRole::Anchorless
        } else {
            HeartbeatRole::Relay
        },
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: (!alone).then_some(0),
        id,
        short: p.short(),
        section: None,
    };
    hear(r, now, &Packet::Heartbeat(hb));
}

/// `r` hears `p` on its home channel at `now`, and runs until the
/// actions that follow are done; the frames it sent.
fn hear(r: &mut Node, now: &mut Instant, p: &Packet<'_>) -> Vec<(Instant, Frame)> {
    let f = mac::frame(p, r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut pending = Vec::new();
    r.handle(event, *now, &mut |a| pending.push(a));
    let until = *now;
    drive_from(r, now, until, pending)
}

/// Run `r` from the actions `pending` it has asked for, then from its
/// wakeups, until the next DATA frame has gone out, on a quiet channel;
/// the frames it sent. It is woken first: a test that queued a frame
/// itself did so outside any event, which the core looks at the queue
/// after.
fn until_sent(r: &mut Node, now: &mut Instant, mut pending: Vec<Action>) -> Vec<(Instant, Frame)> {
    let mut woken = Vec::new();
    r.handle(Event::Wakeup, *now, &mut |a| woken.push(a));
    pending.splice(0..0, woken);
    let start = *now;
    let mut sent = drive_from(r, now, start, pending);
    while data_to(&sent).is_empty() {
        let until = *now + Duration::from_millis(10);
        sent.extend(drive(r, now, until));
        *now = (*now).max(until);
        assert!(*now < start + Duration::from_secs(10), "nothing sent");
    }
    sent
}

/// The receiver and count of each DATA frame in `sent`.
fn data_to(sent: &[(Instant, Frame)]) -> Vec<(NodeId, u32)> {
    sent.iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) => Some((d.dst_hop, d.hops)),
            _ => None,
        })
        .collect()
}

/// A seen ACK tries its sender and sends the forward on at once
/// (spec "The ACK", "Hand-over"): D is marked tried, its recorded count
/// spent, nothing banned and no failure counted, and the next frame goes
/// to E with the next count.
#[test]
fn a_seen_ack_tries_the_neighbour_and_sends_on() {
    use crate::wire::Ack;
    let (mut r, mut now, id, d_pos, e_pos) = handing_to_the_nearer(b"seen");
    let seen = Ack {
        msg_id: id.wire(),
        from: id_of(d_pos),
        to: r.id(),
        outcome: Outcome::Seen,
    };
    now += Duration::from_millis(5);
    let f = mac::frame(&Packet::Ack(seen), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut actions = Vec::new();
    r.handle(event, now, &mut |a| actions.push(a));
    assert!(actions.contains(&Action::Trace(Trace::Seen {
        msg_id: id,
        by: id_of(d_pos)
    })));
    assert!(!actions
        .iter()
        .any(|a| matches!(a, Action::Trace(Trace::Dropped { .. }))));
    let record = r.records.get(id).unwrap();
    let slot = r.neighbours.slot_of(id_of(d_pos)).unwrap();
    assert!(record.handed(slot), "D is tried");
    assert_eq!(record.highest_hops(), 2, "the count D recorded is spent");
    let d = r.neighbours.by_id(id_of(d_pos)).unwrap().1;
    assert!(!r.neighbours.is_banned(d, now) && d.fail_count == 0);
    assert!(r.holding().any(|m| m == id), "the message stays here");
    let sent = until_sent(&mut r, &mut now, actions);
    assert_eq!(data_to(&sent), [(id_of(e_pos), 3)], "E next, one count up");
    assert!(r.awaiting_ack());
}

/// A return answered seen ends the message: the parent has gone on
/// without this copy, and a return has nowhere else to go
/// (spec "Return to parent").
#[test]
fn a_return_answered_seen_is_dropped() {
    use crate::event::DropReason;
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::{Ack, Data};
    let (mut r, mut now, far) = with_every_neighbour_banned();
    now += BAN;
    let parent = name(7);
    let home = Channel::new(6).unwrap();
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: parent,
        src_hop: r.id(),
        dst_pos: far,
        dst_id: NOBODY,
        hops: 2,
        payload: b"back",
    };
    let id = data.msg_id();
    let at = r.record_place().unwrap();
    r.records
        .put(at, Record::new(id, Some((parent, home)), (1, 0), now));
    r.queue
        .push(Outgoing::of(
            &data,
            home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Return,
        ))
        .unwrap();
    let sent = until_sent(&mut r, &mut now, Vec::new());
    assert_eq!(data_to(&sent), [(parent, 2)]);
    let seen = Ack {
        msg_id: id.wire(),
        from: parent,
        to: r.id(),
        outcome: Outcome::Seen,
    };
    now += Duration::from_millis(5);
    let f = mac::frame(&Packet::Ack(seen), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut actions = Vec::new();
    r.handle(event, now, &mut |a| actions.push(a));
    assert!(actions.contains(&Action::Trace(Trace::Seen {
        msg_id: id,
        by: parent
    })));
    assert!(actions.contains(&Action::Trace(Trace::Dropped {
        msg_id: id,
        reason: DropReason::ReturnSeen
    })));
    assert!(r.queue.is_empty() && r.handover_idle());
    assert!(r.holding().next().is_none());
}

/// A packet from the node this relay is handing the message to is a return
/// when it arrives, and stays one at the take, though that node has no
/// neighbour-table slot to mark it handed (spec "Receiving DATA", case 5):
/// answered taken, the copy must not be left to its sender as seen.
#[test]
fn a_return_from_the_node_handed_to_is_taken_without_a_slot() {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
    let (mut r, mut now, far) = with_every_neighbour_banned();
    now += BAN;
    // The parent is known only from the record: no slot.
    let parent = name(7);
    let home = Channel::new(6).unwrap();
    let back = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: parent,
        src_hop: r.id(),
        dst_pos: far,
        dst_id: NOBODY,
        hops: 2,
        payload: b"both ways",
    };
    let id = back.msg_id();
    let at = r.record_place().unwrap();
    r.records
        .put(at, Record::new(id, Some((parent, home)), (1, 0), now));
    r.queue
        .push(Outgoing::of(
            &back,
            home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Return,
        ))
        .unwrap();
    let sent = until_sent(&mut r, &mut now, Vec::new());
    assert_eq!(data_to(&sent), [(parent, 2)]);
    assert!(r.neighbours.slot_of(parent).is_none());
    // The parent took the return, its ACK lost, and offers the message
    // back while this relay still waits for that ACK.
    now += Duration::from_millis(5);
    let offered = Data {
        sender_home: home,
        dst_hop: r.id(),
        src_hop: parent,
        hops: 4,
        ..back
    };
    let f = mac::frame(&Packet::Data(offered), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut pending = Vec::new();
    r.handle(event, now, &mut |a| pending.push(a));
    let takes = pending.iter().any(|a| match a {
        Action::Transmit(f) => matches!(
            Packet::decode(f.payload()),
            Ok(Packet::Ack(a)) if a.msg_id == id.wire() && a.outcome == Outcome::Taken
        ),
        _ => false,
    });
    assert!(takes, "answered taken: {pending:?}");
    let until = now + Duration::from_millis(100);
    let traces = drive_traces(&mut r, &mut now, until, pending);
    let answer = traces.iter().find_map(|t| match t {
        Trace::Copy { seen, .. } => Some(*seen),
        _ => None,
    });
    assert_eq!(answer, Some(false), "a return, not seen: {traces:?}");
    assert!(
        r.holding().any(|m| m == id),
        "the copy taken is kept: {traces:?}"
    );
}

/// A node, sleepy or not, that receives a DATA for itself answers it at
/// once and hands it to its application when the ACK has gone out; the
/// ACK takes it meanwhile.
#[test]
fn a_message_for_this_node_is_taken_when_its_ack_has_gone_out() {
    use crate::event::AppEvent;
    use crate::wire::Data;
    for external in [true, false] {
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
        r.handle(
            Event::Platform(Platform::Power { external }),
            now,
            &mut |_| {},
        );
        let until = now + Duration::from_secs(2);
        drive(&mut r, &mut now, until);
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: Channel::new(5).unwrap(),
            dst_hop: r.id(),
            src_hop: name(1),
            dst_pos: r.config.node.position,
            dst_id: r.id(),
            hops: 1,
            payload: b"for me",
        };
        let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let mut pending = Vec::new();
        let mut early = false;
        r.handle(
            Event::Received {
                channel: Channel::new(3).unwrap(),
                rssi_dbm: -80,
                snr_db: 10,
                bytes: &f.bytes[..f.len as usize],
            },
            now,
            &mut |a| match a {
                Action::App(AppEvent::Message { .. }) => early = true,
                Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
                _ => {}
            },
        );
        assert!(!early, "external {external}: not before the ACK");
        assert!(
            matches!(pending.as_slice(), [Action::Transmit(f)] if f.channel == d.sender_home),
            "external {external}: the ACK at once: {pending:?}"
        );
        assert!(
            r.taking().any(|m| m == d.msg_id()),
            "external {external}: taken by the ACK under way"
        );
        let mut got = Vec::new();
        let until = now + Duration::from_millis(200);
        drive_all(&mut r, &mut now, until, pending, &mut |_, a| got.push(a));
        assert!(
            got.iter().any(|a| matches!(a, Action::App(AppEvent::Message { msg_id, .. }) if *msg_id == d.msg_id())),
            "external {external}: {got:?}"
        );
    }
}

/// A neighbour's heartbeat due on this channel and not heard is a reading
/// at the floor, weighted by the share of its window the radio listened
/// through; one heard in its window is a reading of itself and no miss
/// (spec "Heartbeat", "Neighbour table").
#[test]
fn a_heartbeat_due_and_not_heard_is_a_reading_at_the_floor() {
    use crate::node::heartbeat_interval;
    use crate::radio::CHANNELS;
    use crate::wire::Data;
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            sweep_interval: Duration::from_secs(3600),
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
    let me = r.config.node.position;
    let f_pos = Position {
        lat: me.lat + 5_000,
        ..me
    };
    let f = id_of(f_pos);
    let home = r.home;
    let hear = |r: &mut Node, now: &mut Instant, p: &Packet<'_>, rssi: i16| {
        let frame = mac::frame(p, home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: home,
            rssi_dbm: rssi,
            snr_db: 10,
            bytes: &frame.bytes[..frame.len as usize],
        };
        let mut pending = Vec::new();
        r.handle(event, *now, &mut |a| pending.push(a));
        let until = *now;
        drive_from(r, now, until, pending);
    };
    let heartbeat = Packet::Heartbeat(Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: Channel::new(5).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: f,
        short: f_pos.short(),
        section: None,
    });
    hear(&mut r, &mut now, &heartbeat, -100);
    let entry = |r: &Node| *r.neighbours.get(f).unwrap();
    let n = entry(&r);
    assert!(n.slotted() && n.rssi == -100.0);
    let interval = heartbeat_interval(f, &r.config);
    let rotation = interval.mul(CHANNELS as u64);
    let first = n.beat_at;
    let (from, to) = r.slot_window(&n).unwrap();
    assert!(from < n.beat_at + rotation && n.beat_at + rotation < to);
    assert!(
        r.next_wakeup().unwrap() <= from,
        "awake when the window opens"
    );
    let floor = r.radio.busy().noise_floor_dbm(r.home) as f32;
    // The weight the last reading at the floor had, from what it moved.
    let weight = |before: f32, after: f32| 2.0 * (after - before) / (floor - before);

    // A quiet channel: the radio was away only for its own heartbeats.
    drive(&mut r, &mut now, to + Duration::from_millis(1));
    let n = entry(&r);
    let w = weight(-100.0, n.rssi);
    assert!(w > 0.95 && w <= 1.0, "{w}: {} -> {}", -100.0, n.rssi);
    assert_eq!(n.beat_at, first + rotation, "the slot passed");

    // A full frame for someone else received in the window: the radio
    // could not have heard a heartbeat under it.
    let before = n.rssi;
    let (from, to) = r.slot_window(&n).unwrap();
    drive(&mut r, &mut now, from + Duration::from_millis(1));
    let payload = [0u8; crate::wire::MAX_PAYLOAD];
    let other = Packet::Data(Data {
        notify: false,
        wrong: 0,
        sender_home: home,
        dst_hop: NOBODY,
        src_hop: name(4),
        dst_pos: me,
        dst_id: NOBODY,
        hops: 3,
        payload: &payload,
    });
    let airtime = mac::airtime(&mac::frame(&other, home, MIN_PREAMBLE_SYMBOLS).unwrap());
    now = from + airtime + Duration::from_millis(1);
    hear(&mut r, &mut now, &other, -90);
    drive(&mut r, &mut now, to + Duration::from_millis(1));
    let n = entry(&r);
    let w = weight(before, n.rssi);
    let share = airtime.as_micros() as f32 / to.since(from).as_micros() as f32;
    assert!(
        (1.0 - share - w).abs() < 0.03,
        "{w} against {} listened",
        1.0 - share
    );

    // Heard in its window: a reading of itself, and no miss.
    let before = n.rssi;
    let (_, to) = r.slot_window(&n).unwrap();
    let slot = n.beat_at + rotation;
    drive(&mut r, &mut now, slot);
    now = slot + Duration::from_millis(5);
    hear(&mut r, &mut now, &heartbeat, -100);
    let heard = entry(&r).rssi;
    assert_eq!(heard, (before - 100.0) / 2.0);
    drive(&mut r, &mut now, to + Duration::from_secs(1));
    assert_eq!(entry(&r).rssi, heard, "no reading for a heartbeat heard");
}

/// A heartbeat that carries the update's section is longer on the air, and
/// started as early as one without: a relay's slot of it and a sleepy
/// node's watch of its anchor are the same either way.
#[test]
fn a_heartbeat_s_section_does_not_move_its_start() {
    use crate::radio::time_on_air;
    use crate::update::Section;
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let other = name(77);
    // Each node hears the heartbeat that started at `started`, with the
    // section or without, and gives the neighbour's slot and its watch.
    let hear = |sleepy: bool, section: bool| {
        let mut r = Node::new(config, 6);
        let mut now = Instant::ZERO;
        let pending = if sleepy {
            on_battery(&mut r)
        } else {
            Vec::new()
        };
        let started = Instant::ZERO + Duration::from_secs(5);
        drive_from(&mut r, &mut now, started, pending);
        let hb = Heartbeat {
            sent: crate::wire::sent_bits(r.home()),
            role: HeartbeatRole::Relay,
            carried: false,
            home: r.home(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: other,
            short: config.node.position.short(),
            section: section.then_some(Section {
                runs: 1,
                image: None,
                complete: 0,
                have: 0,
            }),
        };
        let mut buf = [0; crate::event::MAX_FRAME];
        let len = Packet::Heartbeat(hb).encode(&mut buf).unwrap();
        let heard = started + time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS);
        drive(&mut r, &mut now, heard);
        let event = Event::Received {
            channel: r.home(),
            rssi_dbm: -80,
            snr_db: 5,
            bytes: &buf[..len],
        };
        r.handle(event, heard, &mut |_| {});
        // A sleepy node watches once its first choice is made.
        drive(&mut r, &mut now, heard + Duration::from_secs(2));
        let n = *r.neighbours.get(other).unwrap();
        (n.beat_at, r.watch_at())
    };
    let relay = hear(false, false);
    assert_eq!(relay, hear(false, true));
    let sleepy = hear(true, false);
    assert!(sleepy.1.is_some(), "the sleepy node watches its anchor");
    assert_eq!(sleepy, hear(true, true));
}

/// A sleeping node sends nothing while it watches for its anchor's
/// heartbeat: a burst the application begins in the watch, and a change
/// heartbeat, go once it has closed, and no wakeup is left in the past
/// meanwhile (spec "Beats").
#[test]
fn a_burst_or_a_change_waits_for_the_watch() {
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    for change in [false, true] {
        let mut r = Node::new(config, 6);
        let mut now = Instant::ZERO;
        let pending = on_battery(&mut r);
        drive_from(
            &mut r,
            &mut now,
            Instant::ZERO + Duration::from_secs(5),
            pending,
        );
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: r.home(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: name(77),
            short: config.node.position.short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(hb));
        assert!(r.anchored_sleepy());
        // It watches once its first choice is made.
        let chosen = now + Duration::from_secs(2);
        drive(&mut r, &mut now, chosen);
        let (from, to) = r.watch().expect("it watches its anchor");
        drive(&mut r, &mut now, from);
        assert!(now <= from);
        now = from + Duration::from_millis(1);
        let mut pending = Vec::new();
        let mut keep = |a: Action| {
            if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
                pending.push(a);
            }
        };
        if change {
            r.changed();
            r.handle(Event::Wakeup, now, &mut keep);
        } else {
            r.handle(Event::App(AppCommand::Scan), now, &mut keep);
        }
        assert!(pending.is_empty(), "change {change}: {pending:?}");
        let wake = r.next_wakeup().expect("a wakeup");
        assert!(
            wake >= to,
            "change {change}: woken at {wake:?} before {to:?}"
        );
        let sent = drive(&mut r, &mut now, to + Duration::from_secs(1));
        let first = sent.first().expect("it goes once the watch has closed");
        assert!(first.0 >= to);
        let ping = match Packet::decode(first.1.payload()) {
            Ok(Packet::Heartbeat(h)) => h.ping,
            p => panic!("{p:?}"),
        };
        assert_eq!(ping, !change, "the burst, or the change on its home");
    }
}

/// Any answer to this relay lifts a demotion (spec "Neighbour table"): a
/// refusal, or a DATA addressed to this relay. A DATA to another node, or
/// a heartbeat, does not: neither says it hears us.
#[test]
fn an_answer_to_this_relay_lifts_a_demotion() {
    use crate::wire::{Ack, Data};
    let (mut r, mut now, id, d_pos, _) = handing_to_the_nearer(b"answer");
    let d = id_of(d_pos);
    let demote = |r: &mut Node, now: Instant| {
        for _ in 0..crate::tables::DEMOTE_AFTER_FAILURES {
            r.neighbours.failed(d, now);
        }
        let (_, n) = r.neighbours.by_id(d).unwrap();
        assert!(r.neighbours.is_demoted(n, now));
    };
    let demoted = |r: &Node, now: Instant| {
        let (_, n) = r.neighbours.by_id(d).unwrap();
        r.neighbours.is_demoted(n, now)
    };

    demote(&mut r, now);
    let refusal = Ack {
        msg_id: id.wire(),
        from: d,
        to: r.id(),
        outcome: Outcome::Refused(1),
    };
    hear(&mut r, &mut now, &Packet::Ack(refusal));
    assert!(!demoted(&r, now), "a refusal is an answer");

    let offer = |to: NodeId, payload: &'static [u8]| Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: to,
        src_hop: d,
        dst_pos: d_pos,
        dst_id: NOBODY,
        hops: 3,
        payload,
    };
    demote(&mut r, now);
    hear(
        &mut r,
        &mut now,
        &Packet::Data(offer(name(9), b"to another")),
    );
    assert!(
        demoted(&r, now),
        "a DATA to another node says nothing of us"
    );
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: Channel::new(5).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: d,
        short: d_pos.short(),
        section: None,
    };
    hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    assert!(demoted(&r, now), "nor does a heartbeat");
    let me = r.id();
    hear(&mut r, &mut now, &Packet::Data(offer(me, b"to us")));
    assert!(!demoted(&r, now), "a DATA to this relay is an answer");
}

/// A refused forward goes round the refuser for the wait it told, to the
/// next candidate at once (spec "Bans", "Next hop").
#[test]
fn a_refused_forward_goes_round_the_refuser() {
    use crate::tables::budget::BAN;
    use crate::wire::Ack;
    let (mut r, mut now, id, d_pos, e_pos) = handing_to_the_nearer(b"refused");
    let refusal = Ack {
        msg_id: id.wire(),
        from: id_of(d_pos),
        to: r.id(),
        outcome: Outcome::Refused(8),
    };
    now += Duration::from_millis(5);
    let refused_at = now;
    let mut sent = hear(&mut r, &mut now, &Packet::Ack(refusal));
    if data_to(&sent).is_empty() {
        sent = until_sent(&mut r, &mut now, Vec::new());
    }
    let first = sent
        .iter()
        .find(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .unwrap()
        .0;
    assert_eq!(data_to(&sent), [(id_of(e_pos), 2)], "E");
    assert!(first < refused_at + BAN, "at once: {first:?}");
}

/// Routing is a view (spec "Next hop", "Send queue"): a neighbour heard
/// while a message waits for its banned next hop, and ranking before it,
/// takes the message at once.
#[test]
fn a_message_waiting_for_a_ban_goes_to_a_better_newcomer_at_once() {
    let (mut r, mut now, far) = with_every_neighbour_banned();
    let ends = now + Duration::from_secs(30);
    let ids: Vec<NodeId> = r.neighbours.iter().map(|n| n.id).collect();
    for &id in &ids {
        r.neighbours.refused(id, ends);
    }
    assert_eq!(offer_data(&mut r, &mut now, far, 1, 2), (Some(0), None));
    let until = now + Duration::from_secs(5);
    let sent = drive(&mut r, &mut now, until);
    assert!(data_to(&sent).is_empty(), "it waits for the ban");
    let at = Position {
        lat: far.lat - 20_000,
        ..far
    };
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: Channel::new(6).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: id_of(at),
        short: at.short(),
        section: None,
    };
    let sent = hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    let sent = if data_to(&sent).is_empty() {
        until_sent(&mut r, &mut now, Vec::new())
    } else {
        sent
    };
    assert_eq!(data_to(&sent)[0].0, id_of(at));
    assert!(now < ends, "before the ban ended");
}

/// The application's message passes the same gate as a sleepy node's own
/// (spec "Receiving DATA"): behind messages that take longer than a hop's
/// budget to go, the relay gives it back with a wait of at least a ban.
#[test]
fn the_application_s_message_is_given_back_while_its_way_on_is_taken() {
    use crate::event::AppEvent;
    let (mut r, mut now, far) = with_every_neighbour_banned();
    let ids: Vec<NodeId> = r.neighbours.iter().map(|n| n.id).collect();
    for &id in &ids {
        r.neighbours.refused(id, now);
        r.neighbours.set_service(id, HOP_WAIT);
    }
    for tag in 1..=2 {
        assert_eq!(offer_data(&mut r, &mut now, far, tag, 2), (Some(0), None));
    }
    // Hold the queued ones at their neighbour: no hand-over is driven.
    let payload = [7u8; 20];
    let send = AppCommand::Send {
        notify: false,
        dst_pos: far,
        dst_id: NOBODY,
        payload: &payload,
        tag: 0,
    };
    assert!(r.accepts_send(now));
    let mut back = None;
    r.handle(Event::App(send), now, &mut |a| {
        if let Action::App(AppEvent::GivenBack { retry_at, .. }) = a {
            back = Some(retry_at);
        }
    });
    let retry_at = back.expect("given back");
    assert!(retry_at >= now + BAN, "{retry_at:?}");
    assert!(!r.accepts_send(now));
    assert_eq!(r.queue.len(), 2, "not taken");
}

/// The gate of the send queue (spec "Send queue"): a message that would
/// wait longer than a hop's budget behind the messages for the same next
/// hop, with no higher count, is refused, told no less than the rest of
/// that neighbour's ban; one with a higher count, or for another next
/// hop, is taken.
#[test]
fn a_second_message_for_a_banned_neighbour_waits_at_its_sender() {
    use crate::tables::budget::told;
    use crate::wire::{Ack, Data, MAX_PAYLOAD};
    let (mut r, mut now, far) = with_every_neighbour_banned();
    let ends = now + Duration::from_secs(60);
    let ids: Vec<NodeId> = r.neighbours.iter().map(|n| n.id).collect();
    // Four service times fill a hop's budget.
    let service = HOP_WAIT.div(4);
    for &id in &ids {
        r.neighbours.refused(id, ends);
        r.neighbours.set_service(id, service);
    }
    // The nearer neighbour's own place: the other next hop.
    let near = r
        .neighbours
        .iter()
        .map(|n| n.position)
        .min_by_key(|p| p.lat);
    let near = near.unwrap();
    let offer = |r: &mut Node, now: &mut Instant, tag: u8, hops: u32, dst: Position| {
        let payload = [tag; MAX_PAYLOAD];
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: Channel::new(5).unwrap(),
            dst_hop: r.id(),
            src_hop: name(1),
            dst_pos: dst,
            dst_id: NOBODY,
            hops,
            payload: &payload,
        };
        let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut refused = None;
        let mut pending = Vec::new();
        r.handle(event, *now, &mut |a| match a {
            Action::Trace(Trace::Refused { reason, .. }) => refused = Some(reason),
            Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
            _ => {}
        });
        let until = *now + Duration::from_millis(100);
        let sent = drive_from(r, now, until, pending);
        let wait = sent
            .iter()
            .find_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Ack(Ack {
                    outcome: Outcome::Refused(wait),
                    ..
                })) => Some(told(wait)),
                _ => None,
            });
        (refused, wait)
    };
    // Up to four ahead, the wait is within the budget.
    let places = 5;
    for tag in 1..=places {
        assert_eq!(offer(&mut r, &mut now, tag, 2, far), (None, None));
    }
    let (why, wait) = offer(&mut r, &mut now, places + 1, 2, far);
    assert_eq!(why, Some(Refused::SameHop));
    // The excess, a service time, rounded up, or the rest of the ban,
    // rounded down, whichever is longer.
    let wait = wait.expect("refused, with a wait");
    let ban = ends.since(now);
    assert!(wait >= service || wait + BAN > ban, "{wait:?}");
    assert!(
        wait <= service + service.div(8) + BAN || wait <= ban,
        "{wait:?}"
    );
    assert_eq!(
        offer(&mut r, &mut now, places + 2, 3, far),
        (None, None),
        "higher"
    );
    assert_eq!(
        offer(&mut r, &mut now, places + 3, 2, near),
        (None, None),
        "elsewhere"
    );
    assert_eq!(r.queue.len(), places as usize + 2);
}

/// Senders refused at the gate stand in the way's line (spec "Bans"):
/// each next one refused is told a service time more than the one before,
/// never less than the rest of the neighbour's ban.
#[test]
fn refusals_at_the_gate_are_told_a_line() {
    use crate::tables::budget::told;
    use crate::wire::{Ack, Data, MAX_PAYLOAD};
    let (mut r, mut now, far) = with_every_neighbour_banned();
    let ids: Vec<NodeId> = r.neighbours.iter().map(|n| n.id).collect();
    let service = HOP_WAIT.div(4);
    for &id in &ids {
        r.neighbours.refused(id, now);
        r.neighbours.set_service(id, service);
    }
    let offer = |r: &mut Node, now: &mut Instant, tag: u8| {
        let payload = [tag; MAX_PAYLOAD];
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: Channel::new(5).unwrap(),
            dst_hop: r.id(),
            src_hop: name(u32::from(tag)),
            dst_pos: far,
            dst_id: NOBODY,
            hops: 2,
            payload: &payload,
        };
        let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut refused = None;
        let mut pending = Vec::new();
        r.handle(event, *now, &mut |a| match a {
            Action::Trace(Trace::Refused { reason, .. }) => refused = Some(reason),
            Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
            _ => {}
        });
        let until = *now + Duration::from_millis(100);
        let sent = drive_from(r, now, until, pending);
        let wait = sent
            .iter()
            .find_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Ack(Ack {
                    outcome: Outcome::Refused(wait),
                    ..
                })) => Some(told(wait)),
                _ => None,
            });
        (refused, wait)
    };
    let places = 5;
    for tag in 1..=places {
        assert_eq!(offer(&mut r, &mut now, tag), (None, None));
    }
    let start = now;
    for (k, tag) in (places + 1..places + 5).enumerate() {
        let (why, wait) = offer(&mut r, &mut now, tag);
        assert_eq!(why, Some(Refused::SameHop));
        // A hundred milliseconds pass between offers; each is told when
        // its place is within the budget, rounded up to a code.
        let wait = wait.expect("told a wait");
        let excess = service.mul(k as u64 + 1) - now.since(start);
        assert!(
            wait >= excess && wait <= excess + excess.div(8) + BAN,
            "{k}: {wait:?}"
        );
    }
    // A ban on the way on longer than the line is told instead.
    let to = r.in_flight().map(|o| o.to);
    let to = to.expect("the first is being handed over");
    let ban = service.mul(20);
    r.neighbours.refused(to, now + ban);
    let (_, wait) = offer(&mut r, &mut now, places + 6);
    let wait = wait.expect("told a wait");
    assert!(wait <= ban && wait + ban.div(8) + BAN > ban, "{wait:?}");
}

/// What E is in [`handing_between`].
#[derive(Clone, Copy, Debug)]
enum Peer {
    Relay,
    /// Carried; `stale` if not heard for its heartbeat interval, which
    /// makes it a last resort (spec "Next hop").
    Carried {
        stale: bool,
    },
    /// Sleepy with an anchor: a last resort.
    Sleepy,
}

/// A running relay with neighbours D and E north-east and north-west of
/// it, E a `peer`, and a forward with a parent to a destination 500
/// counts north of it, D's position being the nearer, addressed to E if
/// `to_e`. The relay, the time, the message, D and E, and the
/// neighbour the forward was first handed to (spec "Next hop").
fn handing_between(peer: Peer, to_e: bool) -> (Node, Instant, MsgId, NodeId, NodeId, NodeId) {
    let (r, now, id, d, e, sent) = handing_between_with(peer, to_e, |_, _| {});
    let [(first, 2)] = data_to(&sent)[..] else {
        panic!("{:?}", data_to(&sent));
    };
    (r, now, id, d, e, first)
}

/// [`handing_between`] with `prep` done to the relay before the forward is
/// queued; the frames it sent up to the first DATA in place of its
/// receiver.
fn handing_between_with(
    peer: Peer,
    to_e: bool,
    prep: impl FnOnce(&mut Node, Instant),
) -> (Node, Instant, MsgId, NodeId, NodeId, Vec<(Instant, Frame)>) {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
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
    assert!(!r.booting() && r.placed());
    let me = r.config.node.position;
    let at = |n: i32, e: i32| Position {
        lat: me.lat + n,
        lon: me.lon + e,
    };
    // About 600 m north and 400 m east and west: D a little nearer.
    let (d_pos, e_pos) = (at(1_000, 900), at(1_000, -1_000));
    let beat = |p: Position, home: u8, peer: Peer| {
        Packet::Heartbeat(Heartbeat {
            sent: 0,
            role: if matches!(peer, Peer::Sleepy) {
                HeartbeatRole::Sleepy
            } else {
                HeartbeatRole::Relay
            },
            carried: matches!(peer, Peer::Carried { .. }),
            home: Channel::new(home).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: (!matches!(peer, Peer::Sleepy)).then_some(0),
            id: id_of(p),
            short: p.short(),
            section: None,
        })
    };
    hear(&mut r, &mut now, &beat(e_pos, 7, peer));
    if let Peer::Carried { stale: true } = peer {
        let until = now + crate::node::heartbeat_interval(id_of(e_pos), &r.config);
        drive(&mut r, &mut now, until);
        now = until;
    }
    hear(&mut r, &mut now, &beat(d_pos, 5, Peer::Relay));
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: at(500, 0),
        dst_id: if to_e { id_of(e_pos) } else { NOBODY },
        hops: 2,
        payload: b"gone",
    };
    let id = data.msg_id();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    let place = r.record_place().unwrap();
    r.records.put(place, Record::new(id, parent, (1, 0), now));
    prep(&mut r, now);
    r.queue
        .push(Outgoing::of(
            &data,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();
    let sent = until_sent(&mut r, &mut now, Vec::new());
    (r, now, id, id_of(d_pos), id_of(e_pos), sent)
}

/// The receiver and preamble of each DATA frame in `sent`.
fn data_preambles(sent: &[(Instant, Frame)]) -> Vec<(NodeId, u16)> {
    sent.iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) => Some((d.dst_hop, f.preamble_symbols)),
            _ => None,
        })
        .collect()
}

/// `from` answers the hand-over of `id` under way, taking it or, if
/// `seen`, having seen it; the actions that follow at once.
fn answered(r: &mut Node, now: &mut Instant, id: MsgId, from: NodeId, seen: bool) -> Vec<Action> {
    use crate::wire::Ack;
    let ack = Ack {
        msg_id: id.wire(),
        from,
        to: r.id(),
        outcome: match seen {
            true => Outcome::Seen,
            false => Outcome::Taken,
        },
    };
    *now += Duration::from_millis(5);
    let f = mac::frame(&Packet::Ack(ack), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut actions = Vec::new();
    r.handle(event, *now, &mut |a| actions.push(a));
    actions
}

/// Run `r` from `pending` until it sends a DATA frame or drops a
/// message, for at most ten seconds; the receiver of the frame, if any,
/// and the drops it traced.
fn settle(
    r: &mut Node,
    now: &mut Instant,
    pending: Vec<Action>,
) -> (Option<NodeId>, Vec<crate::event::DropReason>) {
    let mut woken = Vec::new();
    r.handle(Event::Wakeup, *now, &mut |a| woken.push(a));
    let (mut seen, mut all): (Vec<_>, Vec<_>) = pending
        .into_iter()
        .chain(woken)
        .partition(|a| matches!(a, Action::Trace(_)));
    let outcome = |seen: &[Action]| {
        let to = seen.iter().find_map(|a| match a {
            Action::Transmit(f) => match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) => Some(d.dst_hop),
                _ => None,
            },
            _ => None,
        });
        let drops: Vec<_> = seen
            .iter()
            .filter_map(|a| match a {
                Action::Trace(Trace::Dropped { reason, .. }) => Some(*reason),
                _ => None,
            })
            .collect();
        (to, drops)
    };
    let end = *now + Duration::from_secs(10);
    let mut until = *now;
    loop {
        drive_all(r, now, until, core::mem::take(&mut all), &mut |_, a| {
            seen.push(a)
        });
        let (to, drops) = outcome(&seen);
        if to.is_some() || !drops.is_empty() || until >= end {
            return (to, drops);
        }
        until += Duration::from_millis(10);
    }
}

/// The addressed node goes first where it is a neighbour, though another
/// is nearer its position, and though it is carried and stale; answered
/// seen, the search goes on as before (spec "Next hop").
#[test]
fn the_addressed_node_goes_first() {
    for peer in [
        Peer::Relay,
        Peer::Carried { stale: false },
        Peer::Carried { stale: true },
    ] {
        let (mut r, mut now, id, d, e, first) = handing_between(peer, true);
        assert_eq!(first, e, "{peer:?}");
        let a = answered(&mut r, &mut now, id, e, true);
        let (to, drops) = settle(&mut r, &mut now, a);
        assert_eq!((to, drops), (Some(d), std::vec![]), "{peer:?}");
    }
}

/// A sleepy addressed node with an anchor is sent the message at once with
/// the long preamble while the relay's bucket spares it, though D is
/// nearer its position (spec "Next hop").
#[test]
fn an_addressed_sleepy_node_is_sent_long_at_once() {
    let (_, _, _, _, e, sent) = handing_between_with(Peer::Sleepy, true, |_, _| {});
    assert_eq!(data_preambles(&sent), [(e, LONG_PREAMBLE_SYMBOLS)]);
}

/// The node's channel being busier than the others does not hold the
/// message back: the long frame needs only the relay's bucket (spec
/// "Next hop").
#[test]
fn a_busy_channel_does_not_hold_a_sleepy_node_back() {
    let busy_7 = |r: &mut Node, now: Instant| {
        // Channel 7, E's, busy one sweep in ten; the others quiet.
        for i in 0..20 {
            for c in Channel::all() {
                let loud = c.index() == 7 && i % 10 == 0;
                r.radio
                    .busy_mut()
                    .sample(c, if loud { -60 } else { -125 }, now);
            }
        }
    };
    let (_, _, _, _, e, sent) = handing_between_with(Peer::Sleepy, true, busy_7);
    assert_eq!(data_preambles(&sent), [(e, LONG_PREAMBLE_SYMBOLS)]);
}

/// With a bucket that holds a short DATA beyond the reply reserve but not
/// a full long one, the message goes on toward its anchor's position
/// instead (spec "Next hop", "Duty cycle cap").
#[test]
fn a_spent_bucket_leaves_a_sleepy_node_to_its_anchor() {
    let spend = |r: &mut Node, now: Instant| {
        let spend = r.radio.budget().available(now) - Duration::from_millis(1_000);
        r.radio.budget_mut().record(spend, now);
    };
    let (_, _, _, d, _, sent) = handing_between_with(Peer::Sleepy, true, spend);
    assert_eq!(data_preambles(&sent), [(d, MIN_PREAMBLE_SYMBOLS)]);
}

/// A hand-over to the sleepy node with the long preamble, unanswered in all
/// its attempts, leaves the message to its anchor: the next DATA goes to
/// the nearer D, and none to the node before it is heard again (spec
/// "Next hop").
#[test]
fn an_unanswered_sleepy_node_is_left_to_its_anchor() {
    let (mut r, mut now, _, d, e, mut sent) = handing_between_with(Peer::Sleepy, true, |_, _| {});
    let end = now + Duration::from_secs(30);
    while !data_to(&sent).iter().any(|&(to, _)| to == d) {
        let until = now + Duration::from_millis(10);
        sent.extend(drive(&mut r, &mut now, until));
        now = now.max(until);
        assert!(now < end, "{:?}", data_preambles(&sent));
    }
    let attempts = usize::from(r.config.numbers.hop_attempts);
    let mut want = std::vec![(e, LONG_PREAMBLE_SYMBOLS); attempts];
    want.push((d, MIN_PREAMBLE_SYMBOLS));
    assert_eq!(data_preambles(&sent), want);
    assert!(r.neighbours.get(e).is_some_and(|n| n.unanswered));
}

/// A relay that owns the position of a forward addressed to relay C,
/// C's own heartbeat placing it farther from that position than the
/// relay (spec "Owner"), and so would queue it for C's beat on its
/// channel: what it does in its first two seconds, if it has C in its
/// neighbour table or not. The receiver of a DATA it sent, if any, and
/// whether it queued the message for delivery.
fn owner_with(c_live: bool) -> (Option<NodeId>, bool) {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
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
    let me = r.config.node.position;
    let at = |n: i32| Position {
        lat: me.lat + n,
        lon: me.lon,
    };
    // About 6 m north of the relay, and C 30 m: the relay is nearer.
    let (dst, c_pos) = (at(10), at(50));
    let c = id_of(c_pos);
    if c_live {
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(7).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: c,
            short: c_pos.short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    }
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: dst,
        dst_id: c,
        hops: 2,
        payload: b"here",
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
    let mut seen = Vec::new();
    let mut woken = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| woken.push(a));
    let until = now + Duration::from_secs(2);
    let (traces, pending): (Vec<_>, Vec<_>) = woken
        .into_iter()
        .partition(|a| matches!(a, Action::Trace(_)));
    seen.extend(traces);
    drive_all(&mut r, &mut now, until, pending, &mut |_, a| seen.push(a));
    let to = seen.iter().find_map(|a| match a {
        Action::Transmit(f) => match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) => Some(d.dst_hop),
            _ => None,
        },
        _ => None,
    });
    let queued = seen
        .iter()
        .any(|a| matches!(a, Action::Trace(Trace::Queued { msg_id, .. }) if *msg_id == id));
    (to, queued)
}

/// The owner of a position hands a message to the node it is addressed
/// to at once where that is a live neighbour, and queues it for the
/// node's beat only where it is not (spec "Owner", "Next hop").
#[test]
fn an_owner_hands_to_the_addressed_neighbour_at_once() {
    let me = Node::new(Config::default(), 1).config.node.position;
    let c = id_of(Position {
        lat: me.lat + 50,
        lon: me.lon,
    });
    assert_eq!(owner_with(true), (Some(c), false));
    assert_eq!(owner_with(false), (None, true));
}

/// A relay with neighbours at `lats` north of it, each that far nearer
/// a far destination, whose application's message has gone out to the
/// nearest and been refused by it, told a wait of `bans` bans. The
/// relay, the time of the refusal and the frames sent after it.
fn own_refused(lats: &[i32], bans: u8) -> (Node, Instant, Vec<(Instant, Frame)>) {
    use crate::wire::Ack;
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
    let me = r.config.node.position;
    let at = |k: i32| Position {
        lat: me.lat + k,
        ..me
    };
    for (i, &k) in lats.iter().enumerate() {
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(5 + i as u8).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: id_of(at(k)),
            short: at(k).short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    }
    let payload = [7u8; 20];
    let send = AppCommand::Send {
        notify: false,
        dst_pos: at(100_000),
        dst_id: NOBODY,
        payload: &payload,
        tag: 0,
    };
    assert!(r.accepts_send(now));
    let mut pending = Vec::new();
    r.handle(Event::App(send), now, &mut |a| pending.push(a));
    let sent = until_sent(&mut r, &mut now, pending);
    let nearest = id_of(at(*lats.iter().max().unwrap()));
    assert_eq!(data_to(&sent), [(nearest, 1)], "the nearest first");
    let id = sent
        .iter()
        .find_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) => Some(d.msg_id()),
            _ => None,
        })
        .unwrap();
    now += Duration::from_millis(5);
    let refusal = Ack {
        msg_id: id.wire(),
        from: nearest,
        to: r.id(),
        outcome: Outcome::Refused(bans),
    };
    let refused_at = now;
    let mut sent = hear(&mut r, &mut now, &Packet::Ack(refusal));
    if data_to(&sent).is_empty() {
        sent = until_sent(&mut r, &mut now, Vec::new());
    }
    (r, refused_at, sent)
}

/// The time of the first DATA in `sent`.
fn first_data(sent: &[(Instant, Frame)]) -> Instant {
    sent.iter()
        .find(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .unwrap()
        .0
}

/// The application's message, refused, goes round the refuser to the
/// next neighbour at once, as a forward does (spec "Bans").
#[test]
fn the_application_s_refused_message_goes_round_the_refuser() {
    let (lats, bans) = ([10_000, 5_000], 8);
    let (r, refused_at, sent) = own_refused(&lats, bans);
    let e = Position {
        lat: r.config.node.position.lat + 5_000,
        ..r.config.node.position
    };
    assert_eq!(data_to(&sent), [(id_of(e), 1)], "E");
    assert!(first_data(&sent) < refused_at + BAN, "at once");
}

/// Refused by both its neighbours in a row, each telling one ban, the
/// application's message is offered to each again once that neighbour's
/// own ban ends, as a forward is: two refusals in a row do not hold it
/// longer (spec "Bans", "Next hop"; roadmap D285).
#[test]
fn the_application_s_message_refused_by_two_waits_for_each_ban_alone() {
    use crate::tables::budget::told;
    use crate::wire::Ack;
    let (mut r, d_refused, sent) = own_refused(&[10_000, 5_000], 1);
    let me = r.config.node.position;
    let (d, e) = (
        id_of(Position {
            lat: me.lat + 10_000,
            ..me
        }),
        id_of(Position {
            lat: me.lat + 5_000,
            ..me
        }),
    );
    assert_eq!(data_to(&sent), [(e, 1)], "E at once");
    let id = sent
        .iter()
        .find_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(q)) => Some(q.msg_id()),
            _ => None,
        })
        .unwrap();
    let mut now = sent.last().unwrap().0 + Duration::from_millis(5);
    let refusal = Ack {
        msg_id: id.wire(),
        from: e,
        to: r.id(),
        outcome: Outcome::Refused(1),
    };
    let mut sent = hear(&mut r, &mut now, &Packet::Ack(refusal));
    if data_to(&sent).is_empty() {
        sent = until_sent(&mut r, &mut now, Vec::new());
    }
    assert_eq!(data_to(&sent), [(d, 1)], "D again");
    let due = d_refused + told(1);
    assert!(first_data(&sent) >= due, "within D's ban");
    assert!(
        first_data(&sent) < due + Duration::from_secs(1),
        "held past D's ban"
    );
}

/// With no other neighbour the application's refused message waits for
/// the refuser's ban, the wait it told, and no longer, however many times
/// in a row it is refused: the third offer after three refusals of one
/// ban each comes one ban after the third (spec "Bans", "Next hop";
/// roadmap D285).
#[test]
fn the_application_s_refused_message_alone_waits_for_the_refuser() {
    use crate::tables::budget::told;
    use crate::wire::Ack;
    let (mut r, mut refused_at, mut sent) = own_refused(&[10_000], 1);
    let me = r.config.node.position;
    let d = id_of(Position {
        lat: me.lat + 10_000,
        ..me
    });
    for k in 1..=3 {
        assert_eq!(data_to(&sent), [(d, 1)], "D again, refusal {k}");
        let due = refused_at + told(1);
        let offered = first_data(&sent);
        assert!(offered >= due, "within the wait, refusal {k}");
        assert!(
            offered < due + Duration::from_secs(1),
            "held past the wait, refusal {k}"
        );
        let id = sent
            .iter()
            .find_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Data(q)) => Some(q.msg_id()),
                _ => None,
            })
            .unwrap();
        let mut now = sent.last().unwrap().0 + Duration::from_millis(5);
        let refusal = Ack {
            msg_id: id.wire(),
            from: d,
            to: r.id(),
            outcome: Outcome::Refused(1),
        };
        refused_at = now;
        sent = hear(&mut r, &mut now, &Packet::Ack(refusal));
        if data_to(&sent).is_empty() {
            sent = until_sent(&mut r, &mut now, Vec::new());
        }
    }
}

/// What became of a DATA offered to a node: its ID, the outcome its ACK
/// told, the reason a refusal gave, and whether it reached the inbox.
struct Offered {
    id: MsgId,
    outcome: Option<Outcome>,
    refused: Option<Refused>,
    arrived: bool,
}

/// Offer `r` a DATA from `name(1)` for `dst_id` at `dst_pos`, received
/// with count 1 and payload `[tag; 8]`, and drive it 100 ms, the ACK's
/// take acted on; `now` then moves on 2 s, past the told wait of a
/// refusal of one ban.
fn offer_mine(
    r: &mut Node,
    now: &mut Instant,
    (dst_id, dst_pos): (NodeId, Position),
    tag: u8,
) -> Offered {
    use crate::event::AppEvent;
    use crate::wire::Data;
    let payload = [tag; 8];
    let d = Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(1),
        dst_pos,
        dst_id,
        hops: 1,
        payload: &payload,
    };
    let id = d.msg_id();
    let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut o = Offered {
        id,
        outcome: None,
        refused: None,
        arrived: false,
    };
    let seen = |o: &mut Offered, a: &Action| match a {
        Action::Trace(Trace::Refused { msg_id, reason }) if *msg_id == id => {
            o.refused = Some(*reason)
        }
        Action::App(AppEvent::Message { msg_id }) if *msg_id == id => o.arrived = true,
        Action::Transmit(f) => {
            if let Ok(Packet::Ack(ack)) = Packet::decode(f.payload()) {
                if ack.msg_id == id.wire() {
                    o.outcome = Some(ack.outcome);
                }
            }
        }
        _ => {}
    };
    let mut pending = Vec::new();
    r.handle(event, *now, &mut |a| {
        seen(&mut o, &a);
        if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
            pending.push(a);
        }
    });
    let start = *now;
    let until = *now + Duration::from_millis(100);
    drive_all(r, now, until, pending, &mut |_, a| seen(&mut o, &a));
    *now = (*now).max(start + Duration::from_secs(2));
    o
}

/// Hand `r` an application's command at `now`, and collect what it gave
/// back: each message's ID and why.
fn command(r: &mut Node, now: Instant, cmd: AppCommand<'_>) -> Vec<(MsgId, crate::event::Why)> {
    let mut back = Vec::new();
    r.handle(Event::App(cmd), now, &mut |a| {
        if let Action::App(crate::AppEvent::GivenBack { msg_id, why, .. }) = a {
            back.push((msg_id, why));
        }
    });
    back
}

/// The application's message to its own node.
fn to_myself((id, at): (NodeId, Position), payload: &[u8]) -> AppCommand<'_> {
    AppCommand::Send {
        notify: false,
        dst_pos: at,
        dst_id: id,
        payload,
        tag: 3,
    }
}

/// A relay whose inbox `with_every_neighbour_banned` has filled with
/// messages offered from the air, their IDs oldest first; every ban has
/// ended, so that its application may send.
fn with_a_full_inbox() -> (Node, Instant, Vec<MsgId>) {
    use crate::tables::delivery::INBOX;
    let (mut r, mut now, _) = with_every_neighbour_banned();
    let me = (r.id(), r.config.node.position);
    let mut ids = Vec::new();
    for tag in 0..INBOX as u8 {
        let o = offer_mine(&mut r, &mut now, me, tag);
        assert!(o.arrived && o.refused.is_none(), "message {tag}");
        ids.push(o.id);
    }
    assert_eq!(r.inbox_len(), INBOX);
    now += r.config.numbers.delivery_ttl;
    let t = now;
    drive(&mut r, &mut now, t);
    assert!(r.accepts_send(now));
    (r, now, ids)
}

/// The inbox keeps each message for this node's application until the
/// application confirms it, the oldest first, and gives none away
/// (spec "Delivery queue", "Receiving DATA"): a full inbox refuses the
/// next, a delivery TTL on as at once, with every message still held, and
/// the application's own message to the node waits for a confirmation,
/// after which the node asks to be woken at once (`docs/core-interface.md`,
/// the inbox).
#[test]
fn a_full_inbox_refuses_and_keeps_every_message() {
    use crate::event::AppEvent;
    let (mut r, mut now, _) = with_every_neighbour_banned();
    let me = (r.id(), r.config.node.position);
    let mut ids = Vec::new();
    for tag in 0..crate::tables::delivery::INBOX as u8 {
        let o = offer_mine(&mut r, &mut now, me, tag);
        assert!(o.arrived && o.refused.is_none(), "message {tag}");
        ids.push(o.id);
    }
    let o = offer_mine(&mut r, &mut now, me, 100);
    assert!(!o.arrived);
    assert_eq!(o.refused, Some(Refused::DeliveryFull));
    // Only the oldest is confirmed.
    assert!(!r.confirm(ids[1]));
    assert_eq!(r.inbox().map(|(id, p)| (id, p[0])), Some((ids[0], 0)));
    assert!(r.confirm(ids[0]));
    let o = offer_mine(&mut r, &mut now, me, 101);
    assert!(o.arrived, "a confirmed message makes room");
    ids.remove(0);
    ids.push(o.id);
    // Stale by the delivery queue's measure, none makes way.
    now += r.config.numbers.delivery_ttl;
    let o = offer_mine(&mut r, &mut now, me, 102);
    assert!(!o.arrived);
    assert_eq!(o.refused, Some(Refused::DeliveryFull));
    let held: Vec<MsgId> = r.inbox.iter().map(|q| q.msg_id).collect();
    assert_eq!(held, ids, "every message still held, in order");
    // The application's own message to this node is set aside, and no
    // time frees it a place: only a confirmation does, after which the
    // node asks to be woken and takes it.
    assert!(r.accepts_send(now));
    assert!(command(&mut r, now, to_myself(me, b"to myself")).is_empty());
    let own = MsgId::of(me.1, me.0, b"to myself");
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == own));
    assert_eq!(r.feed_wakeup(), None);
    assert!(r.confirm(ids[0]));
    assert!(r.next_wakeup().is_some_and(|w| w <= now));
    let mut arrived = false;
    r.handle(Event::Wakeup, now, &mut |a| {
        arrived |= a == Action::App(AppEvent::Message { msg_id: own });
    });
    assert!(arrived, "taken once a place is free");
    assert_eq!(r.inbox_len(), crate::tables::delivery::INBOX);
}

/// The application's own message set aside for a full inbox takes the
/// first place that comes: a DATA from the air that arrives first, before
/// the node's wakeup, is refused for that place, and taken only for a
/// place beyond it, two being free (spec "Delivery queue", "Receiving
/// DATA").
#[test]
fn a_set_aside_message_takes_the_first_place_before_a_data_from_the_air() {
    use crate::tables::delivery::INBOX;
    let (mut r, mut now, ids) = with_a_full_inbox();
    let me = (r.id(), r.config.node.position);
    command(&mut r, now, to_myself(me, b"first"));
    let first = MsgId::of(me.1, me.0, b"first");
    assert!(r.confirm(ids[0]));
    let o = offer_mine(&mut r, &mut now, me, 200);
    assert_eq!(
        o.refused,
        Some(Refused::DeliveryFull),
        "the one place is the set-aside's"
    );
    assert!(!o.arrived);
    assert_eq!(r.inbox.iter().last().map(|q| q.msg_id), Some(first));
    // Set aside again, with two places free: the DATA takes the second.
    let t = now;
    drive(&mut r, &mut now, t);
    command(&mut r, now, to_myself(me, b"second"));
    let second = MsgId::of(me.1, me.0, b"second");
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == second));
    assert!(r.confirm(ids[1]) && r.confirm(ids[2]));
    let o = offer_mine(&mut r, &mut now, me, 201);
    assert_eq!(o.outcome, Some(Outcome::Taken));
    assert!(o.arrived);
    let last: Vec<MsgId> = r.inbox.iter().skip(INBOX - 2).map(|q| q.msg_id).collect();
    assert_eq!(last, [second, o.id]);
}

/// A node whose application takes no messages refuses every DATA for
/// itself from the first, telling a wait of one ban, and relays meanwhile;
/// its application's message for itself comes back at once, no way; its
/// inbox is kept and confirmed as before; taking again, it takes (spec
/// "Receiving DATA", An application that takes no messages).
#[test]
fn a_node_that_takes_no_messages_refuses_them_from_the_first_and_relays() {
    use crate::event::Why;
    use crate::tables::budget::told;
    let (mut r, mut now, _) = with_every_neighbour_banned();
    let me = (r.id(), r.config.node.position);
    let kept = offer_mine(&mut r, &mut now, me, 1);
    assert!(kept.arrived);
    assert!(command(&mut r, now, AppCommand::TakesMessages(false)).is_empty());
    let o = offer_mine(&mut r, &mut now, me, 2);
    assert_eq!(o.refused, Some(Refused::TakesNoMessages));
    assert!(!o.arrived);
    let Some(Outcome::Refused(wait)) = o.outcome else {
        panic!("{:?}", o.outcome);
    };
    assert!(
        told(wait) >= BAN && told(wait) < BAN.mul(2),
        "one ban: {:?}",
        told(wait)
    );
    // Another node's message, already in the network, is taken to send on.
    let away = Position {
        lat: me.1.lat + 20_000,
        ..me.1
    };
    let on = offer_mine(&mut r, &mut now, (NOBODY, away), 3);
    assert_eq!(on.outcome, Some(Outcome::Taken));
    assert!(r.queue.iter().any(|q| q.msg_id() == on.id));
    // Its own for itself, given back at once, no way.
    now += r.config.numbers.delivery_ttl;
    let t = now;
    drive(&mut r, &mut now, t);
    assert!(r.accepts_send(now), "sending does not hang on it");
    let back = command(&mut r, now, to_myself(me, b"mine"));
    let mine = MsgId::of(me.1, me.0, b"mine");
    assert_eq!(back, [(mine, Why::NoWay)]);
    assert_eq!(r.inbox_len(), 1);
    assert_eq!(r.inbox().map(|(id, _)| id), Some(kept.id));
    assert!(r.confirm(kept.id));
    // Taking again, it takes, and its own message is new to it.
    command(&mut r, now, AppCommand::TakesMessages(true));
    let o = offer_mine(&mut r, &mut now, me, 2);
    assert!(o.arrived && o.refused.is_none());
    assert!(command(&mut r, now, to_myself(me, b"mine")).is_empty());
    assert_eq!(r.inbox_len(), 2);
}

/// The application's message set aside for a full inbox goes back, no
/// way, as the application stops taking messages, and is new to the node
/// once it takes them again; the inbox is kept (spec "Receiving DATA").
#[test]
fn a_set_aside_message_goes_back_when_the_application_stops_taking() {
    use crate::event::Why;
    use crate::tables::delivery::INBOX;
    let (mut r, now, _) = with_a_full_inbox();
    let me = (r.id(), r.config.node.position);
    command(&mut r, now, to_myself(me, b"aside"));
    let aside = MsgId::of(me.1, me.0, b"aside");
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == aside));
    assert!(!r.accepts_send(now));
    let back = command(&mut r, now, AppCommand::TakesMessages(false));
    assert_eq!(back, [(aside, Why::NoWay)]);
    assert!(r.queue.iter().all(|o| !o.held()));
    assert_eq!(r.inbox_len(), INBOX);
    assert!(
        r.accepts_send(now),
        "it holds none of its application's now"
    );
    // Taking again, the same message is new to it: set aside again, not
    // given back as one it has had.
    command(&mut r, now, AppCommand::TakesMessages(true));
    assert!(command(&mut r, now, to_myself(me, b"aside")).is_empty());
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == aside));
}

/// A DATA for this node whose take was decided before its application
/// stopped taking messages is placed in the inbox once its ACK has gone:
/// the flag decides only on reception (spec "The ACK", "Receiving DATA").
#[test]
fn a_take_decided_before_the_application_stops_taking_is_placed() {
    use crate::event::AppEvent;
    use crate::wire::Data;
    let (mut r, mut now, _) = with_every_neighbour_banned();
    let me = (r.id(), r.config.node.position);
    let payload = [9u8; 8];
    let d = Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(1),
        dst_pos: me.1,
        dst_id: me.0,
        hops: 1,
        payload: &payload,
    };
    let id = d.msg_id();
    let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut pending = Vec::new();
    r.handle(event, now, &mut |a| {
        if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
            pending.push(a);
        }
    });
    // Between the decision and the ACK.
    command(&mut r, now, AppCommand::TakesMessages(false));
    let (mut arrived, mut dropped, mut acked) = (false, false, None);
    let until = now + Duration::from_millis(100);
    drive_all(&mut r, &mut now, until, pending, &mut |_, a| match a {
        Action::App(AppEvent::Message { msg_id }) if msg_id == id => arrived = true,
        Action::Trace(Trace::Dropped { msg_id, .. }) if msg_id == id => dropped = true,
        Action::Transmit(f) => {
            if let Ok(Packet::Ack(ack)) = Packet::decode(f.payload()) {
                if ack.msg_id == id.wire() {
                    acked = Some(ack.outcome);
                }
            }
        }
        _ => {}
    });
    assert_eq!(acked, Some(Outcome::Taken));
    assert!(arrived && !dropped, "arrived {arrived}, dropped {dropped}");
    assert_eq!(r.inbox().map(|(m, _)| m), Some(id));
}

/// A relay with its delivery queue full holds its application's message
/// for a node it owns set aside. A DATA from the air for that node, which
/// arrives as one place comes free, is refused for it; with two free, it
/// takes the second, and the set-aside message the first (spec "Delivery
/// queue", "Receiving DATA").
#[test]
fn a_data_for_the_delivery_queue_is_taken_only_beyond_the_set_aside_place() {
    use crate::tables::delivery::{Queued, DELIVERY_QUEUE};
    let (mut r, mut now, _) = with_every_neighbour_banned();
    now += r.config.numbers.delivery_ttl;
    let t = now;
    drive(&mut r, &mut now, t);
    let at = r.config.node.position;
    let leaf = NodeId([7; 6]);
    for k in 0..DELIVERY_QUEUE as u32 {
        let q = Queued::new(MsgId::test(k), at, NodeId([8; 6]), &[1], false, now).unwrap();
        r.delivery.push(q, Default::default());
    }
    assert!(r.accepts_send(now));
    let send = AppCommand::Send {
        notify: false,
        dst_pos: at,
        dst_id: leaf,
        payload: b"aside",
        tag: 3,
    };
    assert!(command(&mut r, now, send).is_empty());
    let aside = MsgId::of(at, leaf, b"aside");
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == aside));
    // One place free: it is the set-aside message's.
    r.delivery.remove(MsgId::test(0));
    let o = offer_mine(&mut r, &mut now, (leaf, at), 1);
    assert_eq!(o.refused, Some(Refused::DeliveryFull));
    assert!(r.delivery.iter().any(|q| q.msg_id == aside));
    assert!(r.delivery.iter().all(|q| q.msg_id != o.id));
    // Set aside again, and two places free: the DATA takes the second.
    let again = AppCommand::Send {
        notify: false,
        dst_pos: at,
        dst_id: leaf,
        payload: b"again",
        tag: 3,
    };
    let t = now + Duration::from_secs(2);
    drive(&mut r, &mut now, t);
    assert!(command(&mut r, now, again).is_empty());
    let again = MsgId::of(at, leaf, b"again");
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == again));
    r.delivery.remove(MsgId::test(1));
    r.delivery.remove(MsgId::test(2));
    let o = offer_mine(&mut r, &mut now, (leaf, at), 2);
    assert_eq!(o.outcome, Some(Outcome::Taken));
    assert!(r.delivery.iter().any(|q| q.msg_id == again));
    assert!(r.delivery.iter().any(|q| q.msg_id == o.id));
}

/// A node turning sleepy keeps its application's message set aside for
/// the inbox set aside: it still ends here (spec "Sleepy nodes", Turning
/// sleepy).
#[test]
fn a_message_set_aside_for_the_inbox_stays_so_as_the_node_turns_sleepy() {
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    hear_neighbour(&mut r, &mut now, name(61), false);
    let me = (r.id(), r.config.node.position);
    let mut ids = Vec::new();
    for tag in 0..crate::tables::delivery::INBOX as u8 {
        ids.push(offer_mine(&mut r, &mut now, me, tag).id);
    }
    assert!(r.accepts_send(now));
    command(&mut r, now, to_myself(me, b"aside"));
    let aside = MsgId::of(me.1, me.0, b"aside");
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == aside));
    r.turn_sleepy(now, &mut |_| {});
    assert!(r.sleepy());
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == aside));
    assert!(r.confirm(ids[0]));
    let mut arrived = false;
    r.handle(Event::Wakeup, now, &mut |a| {
        arrived |= a == Action::App(crate::AppEvent::Message { msg_id: aside });
    });
    assert!(arrived);
}

/// A message already queued here that comes to end here, in the delivery
/// queue, has been taken and cannot be refused: it takes a free place
/// ahead of the application's message set aside, which waits on
/// (spec "Owner", "Delivery queue").
#[test]
fn a_queued_message_that_comes_to_end_here_may_take_the_set_aside_place() {
    use crate::tables::delivery::{Queued, DELIVERY_QUEUE};
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Message, Outgoing, State};
    let (mut r, now, _) = with_every_neighbour_banned();
    let me = r.config.node.position;
    let leaf = NodeId([7; 6]);
    for k in 0..DELIVERY_QUEUE as u32 {
        let q = Queued::new(MsgId::test(k), me, leaf, &[1], false, now).unwrap();
        r.delivery.push(q, Default::default());
    }
    // The application's message for the leaf, set aside.
    let aside = MsgId::of(me, leaf, b"aside");
    r.own.id = Some(aside);
    let mut record = Record::own(aside, 3, now);
    record.set_done();
    let at = r.record_place().unwrap();
    r.records.put(at, record);
    let held = Outgoing {
        since: now,
        state: State::Held,
        ..Outgoing::new(
            Message::new(me, leaf, b"aside", false),
            0,
            NodeId::NONE,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        )
    };
    r.queue.push(held).unwrap();
    // Another's, queued here to send on, for the leaf at this address.
    let theirs = MsgId::of(me, leaf, b"theirs");
    let at = r.record_place().unwrap();
    r.records.put(
        at,
        Record::new(theirs, Some((name(1), r.home)), (1, 0), now),
    );
    let out = Outgoing::new(
        Message::new(me, leaf, b"theirs", false),
        2,
        NodeId::NONE,
        r.home,
        MIN_PREAMBLE_SYMBOLS,
        Kind::Forward,
    );
    r.delivery.remove(MsgId::test(0));
    assert!(matches!(
        r.route(out, now, &mut |_| {}),
        super::forward::Routed::Done
    ));
    assert!(r.delivery.iter().any(|q| q.msg_id == theirs));
    assert!(r.delivery.is_full(Default::default()));
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == aside));
}

/// The counts a person sees: every live neighbour heard, those with
/// margin as strong, and as both ways only one that has taken a message.
#[test]
fn neighbour_counts_tell_heard_strong_and_proven() {
    let hour = Duration::from_secs(3600);
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            sweep_interval: hour,
            heartbeat_min: hour,
            heartbeat_max: hour,
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 1);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    let me = r.config.node.position;
    let margin = Neighbours::margin_dbm(r.radio.busy().noise_floor_dbm(r.home));
    let mut ids = Vec::new();
    for (k, rssi) in [
        (1, margin as i16 + 10),
        (2, margin as i16 + 10),
        (3, margin as i16 - 10),
    ] {
        let at = Position {
            lat: me.lat + 5_000 * k,
            ..me
        };
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(5).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: id_of(at),
            short: at.short(),
            section: None,
        };
        r.neighbours.heard(&hb, at, rssi, &r.plane, now, r.hearer());
        ids.push(hb.id);
    }
    let counts = r.neighbour_counts(now);
    assert_eq!((counts.heard, counts.strong, counts.both_ways), (3, 2, 0));
    r.neighbours.took(ids[2], now, now + Duration::from_secs(1));
    let counts = r.neighbour_counts(now);
    assert_eq!((counts.heard, counts.strong, counts.both_ways), (3, 2, 1));
}

/// A node that turns sleepy hands what it held on into its send queue as
/// forwards, admitted as any forward with its count; one that finds no
/// room waits in the delivery queue until room comes, never dropped
/// (spec "Sleepy nodes"). It goes on with no parent and not arrived, so
/// a copy that comes back is searched on.
#[test]
fn what_a_node_held_waits_for_room_when_it_turns_sleepy() {
    use crate::ids::MsgId;
    use crate::tables::delivery::Queued;
    use crate::tables::send_queue::{Kind, Outgoing, SEND_QUEUE};
    use crate::wire::Data;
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
    now = Instant::ZERO + Duration::from_secs(10);
    let node = NodeId([7; 6]);
    let dst = r.config.node.position;
    // Held with count 0, its node's own: no hop place takes it.
    let id = MsgId::of(dst, node, b"held");
    let mut record = crate::tables::records::Record::new(id, None, (0, 0), now);
    record.set_done();
    let at = r.record_place().unwrap();
    r.records.put(at, record);
    r.delivery.push(
        Queued::new(id, dst, node, b"held", false, now).unwrap(),
        Default::default(),
    );
    // The regular room full of others' forwards.
    for k in 0..SEND_QUEUE {
        let payload = [k as u8];
        let d = Data {
            notify: false,
            wrong: 0,
            sender_home: r.home,
            dst_hop: NodeId::NONE,
            src_hop: r.id(),
            dst_pos: dst,
            dst_id: NodeId([9; 6]),
            hops: 1,
            payload: &payload,
        };
        r.queue
            .push(Outgoing::of(
                &d,
                r.home,
                MIN_PREAMBLE_SYMBOLS,
                Kind::Forward,
            ))
            .unwrap();
    }
    r.mode = Mode::Sleepy(Sleep::new(false));
    let mut traces = Vec::new();
    let mut emit = |a: Action| {
        if let Action::Trace(t) = a {
            traces.push(t);
        }
    };
    r.hand_on(now, &mut emit);
    assert_eq!(r.delivery.len(), 1, "it waits for room");
    assert_eq!(r.queue.len(), SEND_QUEUE);
    r.queue.remove(0);
    r.hand_on(now, &mut emit);
    assert!(r.delivery.is_empty());
    let out = r.queue.iter().last().unwrap();
    assert_eq!(
        (out.kind, out.place, out.msg_id(), out.hops),
        (Kind::Forward, 0, id, 1)
    );
    let record = r.records.get(id).unwrap();
    assert!(!record.done() && record.parent().is_none());
    assert!(record.tag().is_none(), "no application to go back to");
    assert!(traces.contains(&Trace::HandedOn { msg_id: id }));
    assert!(!traces.iter().any(|t| matches!(t, Trace::Dropped { .. })));

    // With no neighbour at all it waits, routed again every 60 s, and
    // nothing is given back (spec "Sleepy nodes").
    while r.queue.len() > 1 {
        r.queue.remove(0);
    }
    let mut actions = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| actions.push(a));
    let waits = r.queue.iter().last().unwrap();
    assert_eq!(waits.msg_id(), id);
    assert_eq!(waits.not_before, now + crate::node::FADE_RETRY);
    let later = now + crate::node::FADE_RETRY.mul(3) + Duration::from_secs(1);
    drive_all(&mut r, &mut now, later, Vec::new(), &mut |_, a| {
        actions.push(a)
    });
    assert!(r.holding().any(|m| m == id), "still held");
    assert!(!actions.iter().any(|a| matches!(
        a,
        Action::App(crate::AppEvent::GivenBack { .. }) | Action::Trace(Trace::Dropped { .. })
    )));

    // A neighbour heard that has it already: no candidate is left, and it
    // is dropped, not given back.
    hear_neighbour(&mut r, &mut now, name(60), true);
    let slot = r.neighbours.slot_of(name(60)).unwrap();
    r.records.get_mut(id).unwrap().handed_to(slot);
    let mut actions = Vec::new();
    let until = now + crate::node::FADE_RETRY + Duration::from_secs(1);
    drive_all(&mut r, &mut now, until, Vec::new(), &mut |_, a| {
        actions.push(a)
    });
    assert!(actions.contains(&Action::Trace(Trace::Dropped {
        msg_id: id,
        reason: crate::event::DropReason::NoRoute,
    })));
    assert!(!actions
        .iter()
        .any(|a| matches!(a, Action::App(crate::AppEvent::GivenBack { .. }))));
}

/// A running relay that has taken a message for `node`, addressed to its
/// own position, from name(1) with count 2: it owns the destination, does
/// not hear `node`, and holds the message in its delivery queue. The
/// relay, the time and the DATA it took.
fn holding_for(node: NodeId) -> (Node, Instant, crate::wire::Data<'static>) {
    use crate::wire::Data;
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
    let first = Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(1),
        dst_pos: r.config.node.position,
        dst_id: node,
        hops: 2,
        payload: b"held",
    };
    hear(&mut r, &mut now, &Packet::Data(first));
    assert!(r.delivery.iter().any(|q| q.msg_id == first.msg_id()));
    (r, now, first)
}

/// A later copy of a held message, only ACKed, raises the count it goes
/// on from: a node that turns sleepy hands it on with the highest count
/// plus one, not the count it first came with, which a relay of its first
/// trip may still hold as the last it received and answer as a
/// retransmission, keeping nothing (spec "Delivery queue", "Hop count").
#[test]
fn a_held_message_is_handed_on_from_its_highest_count() {
    use crate::wire::Data;
    let (mut r, mut now, first) = holding_for(NodeId([7; 6]));
    let relay = name(60);
    hear_neighbour(&mut r, &mut now, relay, false);
    let copy = Data {
        src_hop: name(2),
        hops: 9,
        ..first
    };
    hear(&mut r, &mut now, &Packet::Data(copy));
    r.mode = Mode::Sleepy(Sleep::new(false));
    r.hand_on(now, &mut |_| {});
    assert!(r.delivery.is_empty(), "handed on");
    let sent = until_sent(&mut r, &mut now, Vec::new());
    assert_eq!(data_to(&sent), [(relay, 10)]);
}

/// A held message whose record has made way is delivered from the highest
/// count it has arrived with, which only the delivery queue keeps now
/// (spec "Delivery queue", "Message records").
#[test]
fn a_held_message_without_its_record_is_delivered_from_its_highest_count() {
    use crate::wire::Data;
    let s = name(50);
    let (mut r, mut now, first) = holding_for(s);
    let id = first.msg_id();
    r.records.forget(id);
    let copy = Data {
        src_hop: name(2),
        hops: 9,
        ..first
    };
    hear(&mut r, &mut now, &Packet::Data(copy));
    assert!(r.records.get(id).is_none(), "only ACKed");
    let beat = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Sleepy,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: s,
        short: r.config.node.position.short(),
        section: None,
    };
    let sent = hear(&mut r, &mut now, &Packet::Heartbeat(beat));
    let sent = match data_to(&sent).is_empty() {
        true => until_sent(&mut r, &mut now, Vec::new()),
        false => sent,
    };
    assert_eq!(data_to(&sent)[0], (s, 10));
}

/// A relay R that hears S, a sleepy node with an anchor, beat (`heard`),
/// and holds S's own message with S as its parent and no other neighbour:
/// the search has no candidate, and the message goes back to S
/// (spec "Return to parent"). `full`: R's delivery queue is full of fresh
/// messages for another node. Returns what R sent and did.
fn returning_to_sleepy(heard: bool, full: bool) -> (Node, MsgId, NodeId, Vec<(Instant, Action)>) {
    returning_to(heard, full, true, false, false)
}

/// [`returning_to_sleepy`], the message S's own or, `!own`, one S
/// forwarded; `anchorless`, R is a sleepy node without an anchor;
/// `carried`, R is a carried relay.
fn returning_to(
    heard: bool,
    full: bool,
    own: bool,
    anchorless: bool,
    carried: bool,
) -> (Node, MsgId, NodeId, Vec<(Instant, Action)>) {
    use crate::ids::MsgId;
    use crate::tables::delivery::{Queued, DELIVERY_QUEUE};
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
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
    let me = r.config.node.position;
    let s = name(50);
    if anchorless {
        r.mode = Mode::Sleepy(Sleep::new(false));
        assert!(r.in_anchorless_mode());
    }
    r.motion.set_carried(carried);
    if heard {
        let beat = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Sleepy,
            carried: false,
            home: r.home,
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: s,
            short: me.short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(beat));
    }
    if full {
        for k in 0..DELIVERY_QUEUE as u32 {
            let q = Queued::new(
                MsgId::test(k),
                me,
                NodeId([3; 6]),
                &k.to_be_bytes(),
                false,
                now,
            )
            .unwrap();
            r.delivery.push(q, Default::default());
        }
    }
    let far = Position {
        lat: me.lat + 100_000,
        ..me
    };
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: NodeId::NONE,
        src_hop: r.id(),
        dst_pos: far,
        dst_id: NOBODY,
        hops: 1,
        payload: b"no way from here",
    };
    let id = data.msg_id();
    let at = r.record_place().unwrap();
    r.records.put(
        at,
        Record::new(id, Some((s, r.home)), (u32::from(!own), 0), now),
    );
    r.queue
        .push(Outgoing::of(
            &data,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();
    let mut seen = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| seen.push((now, a)));
    let pending = seen
        .iter()
        .filter(|(_, a)| matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)))
        .map(|(_, a)| *a)
        .collect();
    let until = now + Duration::from_secs(2);
    drive_all(&mut r, &mut now, until, pending, &mut |t, a| {
        seen.push((t, a))
    });
    (r, id, s, seen)
}

/// The return to a sleepy parent R hears beat waits in R's delivery queue
/// as a message for that node does, and goes in its window, with the
/// ordinary preamble: DATA to S, the message's own destination kept; gone
/// unanswered, it stays there for the next beat
/// (spec "Return to parent", "Delivery").
#[test]
fn a_return_to_a_sleepy_parent_goes_in_its_window() {
    let (r, id, s, seen) = returning_to_sleepy(true, false);
    let data: Vec<_> = seen
        .iter()
        .filter_map(|(_, a)| match a {
            Action::Transmit(f) => match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) => Some((d.dst_hop, d.dst_id, d.hops, f.preamble_symbols)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    // Unanswered here, it is offered all its attempts.
    let attempts = r.config.numbers.hop_attempts as usize;
    assert_eq!(
        data,
        [(s, NOBODY, 1, MIN_PREAMBLE_SYMBOLS)].repeat(attempts)
    );
    let q = r.delivery.iter().find(|q| q.msg_id == id).expect("held");
    assert!(q.for_parent() && q.node == s && q.dst_id == NOBODY);
    assert!(!seen
        .iter()
        .any(|(_, a)| matches!(a, Action::Trace(Trace::Dropped { .. }))));
}

/// A return held for a sleepy parent is dropped by no age, but once its
/// parent leaves the heard table, nobody told (spec "Delivery queue").
#[test]
fn a_held_return_stays_until_its_parent_leaves_the_heard_table() {
    use crate::event::DropReason;
    let (mut r, id, s, _) = returning_to_sleepy(true, false);
    // S beats no more.
    let last = r.heard.get(s).expect("heard").last_heard;
    let keep = crate::tables::heard::HeardParams::from_config(&r.config).keep;
    let mut now = last + Duration::from_secs(5);
    let before = last + keep - Duration::from_secs(1);
    let traces = drive_traces(&mut r, &mut now, before, Vec::new());
    assert!(r.delivery.iter().any(|q| q.msg_id == id), "kept");
    assert!(
        !traces.iter().any(|t| matches!(t, Trace::Dropped { .. })),
        "{traces:?}"
    );
    let gone = last + keep + Duration::from_secs(1);
    let traces = drive_traces(&mut r, &mut now, gone, Vec::new());
    assert!(r.heard.get(s).is_none());
    assert!(!r.delivery.iter().any(|q| q.msg_id == id));
    let dropped = |t: &Trace| matches!(*t, Trace::Dropped { msg_id, .. } if msg_id == id);
    let reasons: Vec<_> = traces.iter().filter(|t| dropped(t)).collect();
    let unheard = Trace::Dropped {
        msg_id: id,
        reason: DropReason::ReturnUnheard,
    };
    assert_eq!(reasons, [&unheard]);
}

/// A return held for a sleepy parent that the parent answers seen ends:
/// it leaves the delivery queue and does not go again at the parent's
/// next beat (spec "Return to parent").
#[test]
fn a_held_return_answered_seen_leaves_the_delivery_queue() {
    use crate::event::DropReason;
    let (mut r, id, s, seen) = returning_to_sleepy(true, false);
    let mut now = seen.last().map_or(Instant::ZERO, |(t, _)| *t) + Duration::from_secs(10);
    let beat = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Sleepy,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: s,
        short: r.config.node.position.short(),
        section: None,
    };
    let sent = hear(&mut r, &mut now, &Packet::Heartbeat(beat));
    let sent = match data_to(&sent).is_empty() {
        true => until_sent(&mut r, &mut now, Vec::new()),
        false => sent,
    };
    assert_eq!(data_to(&sent)[0].0, s, "in its window");
    let actions = answered(&mut r, &mut now, id, s, true);
    assert!(actions.contains(&Action::Trace(Trace::Dropped {
        msg_id: id,
        reason: DropReason::ReturnSeen
    })));
    assert!(!r.delivery.iter().any(|q| q.msg_id == id), "gone");
    now += Duration::from_secs(10);
    let mut sent = hear(&mut r, &mut now, &Packet::Heartbeat(beat));
    let until = now + Duration::from_secs(5);
    sent.extend(drive(&mut r, &mut now, until));
    assert!(data_to(&sent).is_empty(), "not sent again");
    assert!(r.holding().next().is_none() && r.queue.is_empty());
}

/// A return held for a sleepy parent whose record has been replaced is
/// counted as any return, from the delivery queue's counts: a wrong hop
/// to a parent no nearer the destination, and dropped at the wrong-hop cap
/// (spec "Return to parent", "Hop count"; roadmap D283).
#[test]
fn a_held_return_without_its_record_is_counted_as_any_return() {
    use crate::event::DropReason;
    for at_cap in [false, true] {
        let (mut r, id, s, seen) = returning_to_sleepy(true, false);
        let mut now = seen.last().map_or(Instant::ZERO, |(t, _)| *t) + Duration::from_secs(10);
        r.records.forget(id);
        let cap = r.config.numbers.wrong_hop_cap;
        let q = r
            .delivery
            .iter_mut()
            .find(|q| q.msg_id == id)
            .expect("held");
        q.wrong = if at_cap { cap } else { 3 };
        let beat = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Sleepy,
            carried: false,
            home: r.home,
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: s,
            short: r.config.node.position.short(),
            section: None,
        };
        let f = mac::frame(&Packet::Heartbeat(beat), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut actions = Vec::new();
        r.handle(event, now, &mut |a| actions.push(a));
        let pending = actions.clone();
        let until = now + Duration::from_secs(5);
        let mut sent = Vec::new();
        drive_all(&mut r, &mut now, until, pending, &mut |t, a| {
            if let Action::Transmit(f) = a {
                sent.push((t, f));
            }
            actions.push(a);
        });
        let wrongs: Vec<_> = sent
            .iter()
            .filter_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) if d.dst_hop == s => Some(d.wrong),
                _ => None,
            })
            .collect();
        if at_cap {
            assert!(wrongs.is_empty(), "{wrongs:?}");
            assert!(actions.contains(&Action::Trace(Trace::Dropped {
                msg_id: id,
                reason: DropReason::WrongHopCap
            })));
            assert!(!r.delivery.iter().any(|q| q.msg_id == id), "gone");
        } else {
            // S beats the relay's own position: no nearer, a wrong hop.
            assert_eq!(wrongs.first(), Some(&4), "{wrongs:?}");
        }
    }
}

/// A message held for a sleepy node whose record has been replaced is
/// dropped at the largest hop count, from the delivery queue's count, as
/// with its record: an owner's delivery and a held return alike
/// (spec "Hop count"; roadmap D283).
#[test]
fn a_held_message_without_its_record_is_dropped_at_the_hop_cap() {
    use crate::event::DropReason;
    use crate::wire::MAX_HOPS;
    for owner in [true, false] {
        let s = name(50);
        let (mut r, mut now, id) = match owner {
            true => {
                let (r, now, first) = holding_for(s);
                (r, now, first.msg_id())
            }
            false => {
                let (r, id, _, seen) = returning_to_sleepy(true, false);
                let now = seen.last().map_or(Instant::ZERO, |(t, _)| *t) + Duration::from_secs(10);
                (r, now, id)
            }
        };
        r.records.forget(id);
        r.delivery
            .iter_mut()
            .find(|q| q.msg_id == id)
            .expect("held")
            .hops = MAX_HOPS;
        let beat = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Sleepy,
            carried: false,
            home: r.home,
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: s,
            short: r.config.node.position.short(),
            section: None,
        };
        let f = mac::frame(&Packet::Heartbeat(beat), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut actions = Vec::new();
        r.handle(event, now, &mut |a| actions.push(a));
        let pending = actions.clone();
        let until = now + Duration::from_secs(5);
        let mut sent = Vec::new();
        drive_all(&mut r, &mut now, until, pending, &mut |t, a| {
            if let Action::Transmit(f) = a {
                sent.push((t, f));
            }
            actions.push(a);
        });
        assert!(
            data_to(&sent).is_empty(),
            "owner {owner}: {:?}",
            data_to(&sent)
        );
        assert!(
            actions.contains(&Action::Trace(Trace::Dropped {
                msg_id: id,
                reason: DropReason::HopCap
            })),
            "owner {owner}"
        );
        assert!(!r.delivery.iter().any(|q| q.msg_id == id), "gone");
    }
}

/// A return to a sleepy parent that finds no place in the delivery queue
/// is dropped, as is one whose node is no longer heard; nobody is told
/// (spec "Return to parent").
#[test]
fn a_return_to_a_sleepy_parent_is_dropped_with_no_place_or_unheard() {
    use crate::event::DropReason;
    for (heard, full, why) in [
        (true, true, DropReason::ReturnNoPlace),
        (false, false, DropReason::ReturnUnheard),
    ] {
        let (r, id, _, seen) = returning_to_sleepy(heard, full);
        let dropped = Action::Trace(Trace::Dropped {
            msg_id: id,
            reason: why,
        });
        assert!(seen.iter().any(|(_, a)| *a == dropped), "{why:?}");
        assert!(!r.holding().any(|m| m == id));
        assert!(!seen.iter().any(|(_, a)| matches!(
            a,
            Action::Transmit(_) | Action::App(crate::AppEvent::GivenBack { .. })
        ) && !matches!(a, Action::Transmit(f) if !matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))));
    }
}

/// A carried relay holds mail for nobody: a return to a sleepy parent it
/// hears beat, which needs a holder's window, is dropped with the unheard
/// ones (spec "Return to parent").
#[test]
fn a_carried_relay_holds_no_return() {
    use crate::event::DropReason;
    let (r, id, _, seen) = returning_to(true, false, true, false, true);
    assert!(seen.iter().any(|(_, a)| *a
        == Action::Trace(Trace::Dropped {
            msg_id: id,
            reason: DropReason::ReturnUnheard,
        })));
    assert!(!r.holding().any(|m| m == id));
    assert!(data_frames(&seen).is_empty());
}

/// A held return takes only a free place in the delivery queue, and gives
/// it up to a message for a node arriving at the full queue; it is dropped
/// then for that reason (spec "Delivery queue").
#[test]
fn a_held_return_gives_its_place_to_a_message_for_a_node() {
    use crate::event::DropReason;
    use crate::ids::MsgId;
    use crate::tables::delivery::{Queued, DELIVERY_QUEUE};
    let (mut r, id, _, _) = returning_to_sleepy(true, false);
    let now = Instant::ZERO + Duration::from_secs(10);
    let me = r.config.node.position;
    for k in 1..DELIVERY_QUEUE as u32 {
        let q = Queued::new(
            MsgId::test(1000 + k),
            me,
            NodeId([3; 6]),
            &k.to_be_bytes(),
            false,
            now,
        )
        .unwrap();
        r.delivery.push(q, Default::default());
    }
    assert!(r.delivery.is_full(Default::default()));
    assert!(r.has_room_for(NodeId([3; 6])), "the return makes room");
    let mut traces = Vec::new();
    r.give_place(false, &mut |a| {
        if let Action::Trace(t) = a {
            traces.push(t)
        }
    });
    assert_eq!(
        traces,
        [Trace::Dropped {
            msg_id: id,
            reason: DropReason::ReturnEvicted
        }]
    );
    assert_eq!(r.delivery.len(), DELIVERY_QUEUE - 1);
    assert!(!r.delivery.iter().any(Queued::for_parent));
}

/// A held return at the head of its node's queue keeps no newer message
/// for that node from going at once with the long preamble: the return
/// waits for the window, the message goes (spec "Return to parent",
/// "Delivery").
#[test]
fn a_held_return_keeps_no_newer_message_from_going_early() {
    use crate::ids::MsgId;
    use crate::tables::delivery::Queued;
    use crate::tables::send_queue::Kind;
    let (mut r, id, s, _) = returning_to_sleepy(true, false);
    // Unanswered in its window, S is out of reach until it beats: heard
    // again, and its window gone, it listens no longer.
    let mut now = Instant::ZERO + Duration::from_secs(20);
    let beat = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Sleepy,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: s,
        short: r.config.node.position.short(),
        section: None,
    };
    hear(&mut r, &mut now, &Packet::Heartbeat(beat));
    now += Duration::from_secs(10);
    r.queue.retain(|_, o| !o.kind.delivers());
    assert!(!r.listening(s, now));
    let mail_id = MsgId::of(r.config.node.position, s, b"for S");
    let mail = Queued::new(mail_id, r.config.node.position, s, b"for S", false, now).unwrap();
    r.delivery.push(mail, Default::default());
    assert!(r.delivery.iter().next().is_some_and(|q| q.msg_id == id));
    let _ = r.try_deliver(s, false, now, &mut |_| {});
    let early: Vec<_> = r
        .queue
        .iter()
        .filter(|o| o.kind == Kind::Deliver)
        .map(|o| (o.msg_id(), o.preamble))
        .collect();
    assert_eq!(early, [(mail_id, LONG_PREAMBLE_SYMBOLS)]);
}

/// A sleepy node with an anchor gives its own message back, no way, when
/// it is returned to it, though it hears another relay it could try: here
/// its old anchor returned it after it had chosen another
/// (spec "Return to parent").
#[test]
fn a_sleepy_node_s_own_message_returned_goes_back_whoever_returned_it() {
    let (id, seen) = own_message_returned(false);
    let back: Vec<_> = seen
        .iter()
        .filter_map(|(_, a)| match *a {
            Action::App(crate::AppEvent::GivenBack {
                msg_id, why, tag, ..
            }) if msg_id == id => Some((why, tag)),
            _ => None,
        })
        .collect();
    assert_eq!(back, [(crate::event::Why::NoWay, 9)]);
    assert!(
        data_frames(&seen).is_empty(),
        "not handed to its new anchor"
    );
}

/// A relay's own message set aside for a full delivery queue is, once the
/// relay has turned sleepy, searched for as its application's: returned by
/// the anchor, it goes back to the application, no way, and is not taken
/// for arrived (spec "Sleepy nodes", Turning sleepy).
#[test]
fn a_message_set_aside_and_returned_after_turning_sleepy_goes_back() {
    use crate::ids::MsgId;
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Message, Outgoing, State};
    use crate::wire::Data;
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    hear_neighbour(&mut r, &mut now, name(61), false);
    let me = r.config.node.position;
    let id = MsgId::of(me, NOBODY, b"mine");
    // Set aside as the application's send leaves it for a full delivery
    // queue: arrived, and held in the send queue.
    r.own.id = Some(id);
    let mut record = Record::own(id, 9, now);
    record.set_done();
    let at = r.record_place().unwrap();
    r.records.put(at, record);
    let out = Outgoing {
        since: now,
        state: State::Held,
        ..Outgoing::new(
            Message::new(me, NOBODY, b"mine", false),
            0,
            NodeId::NONE,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        )
    };
    r.queue.push(out).unwrap();
    r.turn_sleepy(now, &mut |_| {});
    assert_eq!(r.anchor().map(|a| a.id), Some(name(61)));
    let sent = until_sent(&mut r, &mut now, Vec::new());
    assert_eq!(data_to(&sent), [(name(61), 0)], "to its anchor");
    let taken = answered(&mut r, &mut now, id, name(61), false);
    let until = now + Duration::from_millis(100);
    drive_from(&mut r, &mut now, until, taken);
    // The anchor's search found no way: it returns the message.
    let back = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: r.id(),
        src_hop: name(61),
        dst_pos: me,
        dst_id: NOBODY,
        hops: 1,
        payload: b"mine",
    };
    let f = mac::frame(&Packet::Data(back), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut pending = Vec::new();
    r.handle(event, now, &mut |a| pending.push(a));
    let mut given = Vec::new();
    let until = now + Duration::from_secs(1);
    drive_all(&mut r, &mut now, until, pending, &mut |_, a| {
        if let Action::App(crate::AppEvent::GivenBack {
            msg_id, why, tag, ..
        }) = a
        {
            given.push((msg_id, why, tag));
        }
    });
    assert_eq!(given, [(id, crate::event::Why::NoWay, 9)]);
}

/// A node closing for a reboot chooses nothing: the same message is not
/// routed, and so not given back, but kept (spec "Updates over the mesh",
/// the install).
#[test]
fn a_node_closing_routes_nothing() {
    let (_, seen) = own_message_returned(true);
    assert!(
        !seen.iter().any(|(_, a)| matches!(
            a,
            Action::App(crate::AppEvent::GivenBack { .. }) | Action::Trace(Trace::Dropped { .. })
        )),
        "routed while closing"
    );
    assert!(data_frames(&seen).is_empty());
}

/// The sleepy node of the two tests above with its own message returned
/// to it; its actions at the next step, closing for a reboot or not.
fn own_message_returned(closing: bool) -> (crate::ids::MsgId, Vec<(Instant, Action)>) {
    use crate::ids::MsgId;
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Message, Outgoing};
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    for k in [60, 61] {
        hear_neighbour(&mut r, &mut now, name(k), false);
    }
    r.mode = Mode::Sleepy(Sleep {
        anchor: Some(Anchored::new(
            Anchor {
                id: name(61),
                position: r.config.node.position,
            },
            true,
            now,
            r.config.numbers.boot_listen,
        )),
        ..Sleep::new(false)
    });
    assert!(r.anchored_sleepy());
    let far = Position {
        lat: r.config.node.position.lat + 100_000,
        ..r.config.node.position
    };
    let id = MsgId::of(far, NOBODY, b"mine");
    let at = r.record_place().unwrap();
    let mut record = Record::own(id, 9, now);
    // The old anchor, 60, took it and returned it.
    record.handed_to(r.neighbours.slot_of(name(60)).unwrap());
    r.records.put(at, record);
    let out = Outgoing {
        since: now,
        ..Outgoing::new(
            Message::new(far, NOBODY, b"mine", false),
            2,
            NodeId::NONE,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        )
    };
    r.queue.push(out).unwrap();
    if closing {
        r.set_reboot(Reboot::Closing);
    }
    let mut seen = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| seen.push((now, a)));
    (id, seen)
}

/// A return held for a sleepy parent is kept across a reboot into a new
/// image with its parent, and put back as a return to that parent, aged
/// by the time away (spec "Return to parent"); the reboot does not wait
/// for it.
#[test]
fn a_held_return_is_kept_across_a_reboot() {
    use super::reboot::HeldAt;
    let (mut r, id, _, _) = returning_to_sleepy(true, false);
    let now = Instant::ZERO + Duration::from_secs(10);
    let q = *r
        .delivery
        .iter()
        .find(|q| q.msg_id == id && q.for_parent())
        .expect("held for its parent");
    r.queue.retain(|_, o| !o.kind.delivers());
    r.set_reboot(Reboot::Closing);
    assert!(r.closed(), "the return does not hold the reboot back");
    let held: Vec<_> = r.held(now).filter(|h| h.msg_id() == id).collect();
    assert_eq!(held.len(), 1);
    let HeldAt::Return { parent, age, .. } = held[0].at else {
        panic!("not kept as a return: {:?}", held[0].at);
    };
    assert_eq!((parent, age), (q.node, now.since(q.enqueued)));
    let mut back = Node::new(Config::default(), 2);
    let later = Instant::ZERO + Duration::from_secs(100);
    let away = Duration::from_secs(60);
    let exactly = crate::Away {
        shorter: away,
        longer: away,
    };
    back.rebooted(Some(exactly), None, later);
    assert!(back.put_back(&held[0], later));
    let p = back
        .delivery
        .iter()
        .find(|p| p.msg_id == id)
        .expect("put back");
    assert!(p.for_parent());
    assert_eq!(
        (p.node, p.dst_id, p.hops, p.wrong),
        (q.node, q.dst_id, q.hops, q.wrong)
    );
    assert_eq!(p.enqueued, later - away - age);
}

/// A node closing for a reboot may reset while its hand-over waits, for
/// any cause, and not while an attempt is on the radio or awaits its ACK,
/// nor while it owes an ACK (spec "Updates over the mesh", the install).
#[test]
fn a_closing_node_may_reset_while_its_hand_over_waits_alone() {
    use crate::tables::send_queue::{Kind, Outgoing, State, Wait};
    use crate::wire::{Data, MAX_PAYLOAD};
    let mut r = Node::new(Config::default(), 1);
    let mut now = Instant::ZERO + Duration::from_secs(10);
    let payload = [7; MAX_PAYLOAD];
    let d = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(2),
        src_hop: r.id(),
        dst_pos: Config::default().node.position,
        dst_id: NOBODY,
        hops: 1,
        payload: &payload,
    };
    let out = Outgoing::of(&d, r.home, MIN_PREAMBLE_SYMBOLS, Kind::Forward);
    r.queue.push(out).unwrap();
    r.queue.select(0);
    let states = [
        (State::Queued, true),
        (State::Held, true),
        (State::Waiting(Wait::Turn), true),
        (State::Waiting(Wait::Backoff), true),
        (State::Waiting(Wait::Channel), true),
        (State::Waiting(Wait::Reply), true),
        (State::Waiting(Wait::Budget), true),
        (State::Waiting(Wait::Retry), true),
        (State::Radio, false),
        (State::AwaitAck, false),
    ];
    for (state, closed) in states {
        r.queue.current_mut().unwrap().state = state;
        // Not before the close is asked: the step that first tells the
        // phones cannot reboot.
        for step in [Reboot::Off, Reboot::Soon] {
            r.set_reboot(step);
            assert!(!r.closed(), "{state:?}, {step:?}");
        }
        r.set_reboot(Reboot::Closing);
        assert_eq!(r.closed(), closed, "{state:?}");
    }
    r.queue.current_mut().unwrap().state = State::Waiting(Wait::Retry);
    // A DATA offered to it: the ACK it owes holds the reset until it has
    // gone out.
    let other = [8; MAX_PAYLOAD];
    let offered = Data {
        dst_hop: r.id(),
        src_hop: name(3),
        payload: &other,
        ..d
    };
    let f = mac::frame(&Packet::Data(offered), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut pending = Vec::new();
    r.handle(event, now, &mut |a| pending.push(a));
    assert!(r.radio.replies.pending());
    assert!(!r.closed(), "an ACK owed");
    let until = now + Duration::from_millis(100);
    drive_traces(&mut r, &mut now, until, pending);
    assert!(!r.radio.replies.pending());
    assert!(r.closed(), "the ACK gone out");
}

/// A node about to reboot takes nothing from its application and so
/// sets no time for it to send again: the application is not woken to a
/// refusal (spec "Updates over the mesh", the install).
#[test]
fn a_node_about_to_reboot_wakes_no_application() {
    let mut r = Node::new(Config::default(), 1);
    let mut now = Instant::ZERO + Duration::from_secs(10);
    hear_neighbour(&mut r, &mut now, name(2), false);
    // The bucket spent: the application may send once it refills.
    let spend = r.radio.budget().available(now) - Duration::from_millis(300);
    r.radio.budget_mut().record(spend, now);
    assert!(
        r.send_ready_at(now).is_some_and(|t| t > now),
        "waits for the bucket"
    );
    for step in [Reboot::Soon, Reboot::Closing] {
        r.set_reboot(step);
        assert_eq!(r.send_ready_at(now), None, "{step:?}");
        assert!(!r.accepts_send(now), "{step:?}");
    }
    r.set_reboot(Reboot::Off);
    assert!(r.send_ready_at(now).is_some());
}

/// The application's message whose hand-over's frame has gone out is not
/// given back when the last live neighbour's entry expires meanwhile: the
/// hand-over's end decides, and the neighbour's ACK takes it
/// (spec "Receiving DATA").
#[test]
fn the_application_s_message_in_flight_waits_for_its_hand_over() {
    use crate::wire::Ack;
    let hour = Duration::from_secs(3600);
    let config = Config {
        node: NodeFacts {
            // No burst, which would hold the hand-over (spec "Heartbeat").
            own_reboot: true,
            ..NodeFacts::DEFAULT
        },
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
    };
    let mut r = Node::new(config, 1);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    hear_neighbour(&mut r, &mut now, name(77), false);
    let expiry = r.neighbours.expiry_of(name(77)).unwrap();
    now = expiry - Duration::from_millis(50);
    let far = Position {
        lat: r.config.node.position.lat + 100_000,
        ..r.config.node.position
    };
    let send = AppCommand::Send {
        notify: false,
        dst_pos: far,
        dst_id: NOBODY,
        payload: b"just in time",
        tag: 4,
    };
    let mut pending = Vec::new();
    let mut seen = Vec::new();
    r.handle(Event::App(send), now, &mut |a| match a {
        Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
        a => seen.push((now, a)),
    });
    // The frame goes out; the ACK wait passes the expiry.
    let at = now;
    drive_all(&mut r, &mut now, at, pending, &mut |t, a| seen.push((t, a)));
    assert_eq!(data_frames(&seen).len(), 1);
    let id = crate::ids::MsgId::of(far, NOBODY, b"just in time");
    now = expiry + Duration::from_millis(1);
    r.handle(Event::Wakeup, now, &mut |a| seen.push((now, a)));
    let ack = Ack {
        msg_id: id.wire(),
        from: name(77),
        to: r.id(),
        outcome: Outcome::Taken,
    };
    let f = mac::frame(&Packet::Ack(ack), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    r.handle(event, now, &mut |a| seen.push((now, a)));
    assert!(!seen
        .iter()
        .any(|(_, a)| matches!(a, Action::App(crate::AppEvent::GivenBack { .. }))));
    assert!(seen.iter().any(
        |(_, a)| matches!(a, Action::Trace(Trace::Forwarded { msg_id, .. }) if *msg_id == id)
    ));
}

/// A node ready for its application wakes when its last live
/// neighbour's entry expires, so that its driver sees it is ready no more
/// (`docs/core-interface.md`, "Application"); a neighbour heard again is
/// an event that makes it ready.
#[test]
fn readiness_ends_on_time_when_the_last_neighbour_goes() {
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
    hear_neighbour(&mut r, &mut now, name(77), false);
    assert!(r.accepts_send(now));
    let expiry = r.neighbours.expiry_of(name(77)).unwrap();
    assert!(
        r.next_wakeup().is_some_and(|t| t <= expiry),
        "a wakeup by then"
    );
    drive(&mut r, &mut now, expiry);
    assert!(!r.accepts_send(expiry));
    hear_neighbour(&mut r, &mut now, name(77), false);
    assert!(r.accepts_send(now));
}

/// The DATA frames `seen` holds: receiver, destination and preamble.
fn data_frames(seen: &[(Instant, Action)]) -> Vec<(NodeId, NodeId, u16)> {
    seen.iter()
        .filter_map(|(_, a)| match a {
            Action::Transmit(f) => match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) => Some((d.dst_hop, d.dst_id, f.preamble_symbols)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// A return to a parent R does not hold for goes as any return: to a
/// sleepy node with an anchor that forwarded the message as a last resort
/// and that R does not hear beat, and, from an anchorless R, with the long
/// preamble to a parent its table lacks (spec "Return to parent").
#[test]
fn a_return_to_a_parent_not_held_for_goes_as_any_return() {
    for (anchorless, preamble) in [(false, MIN_PREAMBLE_SYMBOLS), (true, LONG_PREAMBLE_SYMBOLS)] {
        let (r, id, s, seen) = returning_to(false, false, false, anchorless, false);
        let data = data_frames(&seen);
        assert!(!data.is_empty(), "returned");
        assert!(data.iter().all(|&d| d == (s, NOBODY, preamble)), "{data:?}");
        assert!(!r.delivery.iter().any(|q| q.msg_id == id));
    }
    // Heard beat, a last resort that forwarded it is held for.
    let (r, id, _, _) = returning_to(true, false, false, false, false);
    assert!(r.delivery.iter().any(|q| q.msg_id == id && q.for_parent()));
}

/// A relay that turns sleepy sends the returns it holds in its flush, as
/// any message it holds: one attempt with the long preamble. One taken has
/// returned; one the flush did not deliver is dropped when the node turns
/// sleepy, not handed on (spec "Return to parent", "Sleepy nodes").
#[test]
fn a_relay_that_turns_sleepy_flushes_the_returns_it_holds() {
    use crate::event::DropReason;
    for taken in [true, false] {
        // Its window's attempts went unanswered: it waits for a beat.
        let (mut r, id, s, _) = returning_to_sleepy(true, false);
        assert!(r.delivery.iter().any(|q| q.msg_id == id && q.for_parent()));
        let mut now = Instant::ZERO + Duration::from_secs(30);
        r.mode = Mode::Relay(Power::Leaving(now), gps::Watch::NONE);
        r.forwarding.feed_due = true;
        let mut seen = Vec::new();
        let mut pending = Vec::new();
        r.handle(Event::Wakeup, now, &mut |a| match a {
            Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
            a => seen.push((now, a)),
        });
        let at = now;
        drive_all(&mut r, &mut now, at, pending, &mut |t, a| seen.push((t, a)));
        let data = data_frames(&seen);
        assert_eq!(
            data,
            [(s, NOBODY, LONG_PREAMBLE_SYMBOLS)],
            "one attempt, long"
        );
        if taken {
            for a in answered(&mut r, &mut now, id, s, false) {
                seen.push((now, a));
            }
        } else {
            let later = now + Duration::from_secs(5);
            drive_all(&mut r, &mut now, later, Vec::new(), &mut |t, a| {
                seen.push((t, a))
            });
            assert_eq!(data_frames(&seen).len(), 1, "no second attempt");
        }
        r.mode = Mode::Sleepy(Sleep::new(false));
        r.hand_on(now, &mut |a| seen.push((now, a)));
        let traces: Vec<Trace> = seen
            .iter()
            .filter_map(|(_, a)| match a {
                Action::Trace(t) => Some(*t),
                _ => None,
            })
            .collect();
        let returned = traces.iter().any(
            |t| matches!(t, Trace::ReturnedToParent { msg_id, sleepy: true, .. } if *msg_id == id),
        );
        let dropped = traces.contains(&Trace::Dropped {
            msg_id: id,
            reason: DropReason::ReturnNotFlushed,
        });
        assert_eq!((returned, dropped), (taken, !taken));
        assert!(r.delivery.is_empty());
        assert!(!r.queue.iter().any(|o| o.msg_id() == id));
        assert!(!traces.contains(&Trace::HandedOn { msg_id: id }));
    }
}

/// The application's message, held while its last live neighbour's entry
/// expires, goes back to it, no neighbour, with its tag, at the expiry and
/// not later; the node takes none until it hears a neighbour again
/// (spec "Receiving DATA").
#[test]
fn the_application_s_message_goes_back_when_the_last_neighbour_goes() {
    use crate::event::Why;
    use crate::ids::MsgId;
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Message, Outgoing};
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
    hear_neighbour(&mut r, &mut now, name(77), false);
    assert!(r.accepts_send(now));
    let expiry = r.neighbours.expiry_of(name(77)).unwrap();
    // Held, as by a wait of its own, past the expiry.
    let far = Position {
        lat: r.config.node.position.lat + 100_000,
        ..r.config.node.position
    };
    let id = MsgId::of(far, NOBODY, b"kept");
    r.own.id = Some(id);
    let at = r.record_place().unwrap();
    r.records.put(at, Record::own(id, 5, now));
    let out = Outgoing {
        not_before: expiry + hour,
        since: now,
        ..Outgoing::new(
            Message::new(far, NOBODY, b"kept", false),
            1,
            NodeId::NONE,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        )
    };
    r.queue.push(out).unwrap();
    assert!(!r.accepts_send(now), "it holds one");
    let mut seen = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| seen.push((now, a)));
    drive_all(
        &mut r,
        &mut now,
        expiry + Duration::from_secs(5),
        Vec::new(),
        &mut |t, a| seen.push((t, a)),
    );
    let back: Vec<_> = seen
        .iter()
        .filter_map(|(t, a)| match *a {
            Action::App(crate::AppEvent::GivenBack {
                msg_id, why, tag, ..
            }) if msg_id == id => Some((*t, why, tag)),
            _ => None,
        })
        .collect();
    assert_eq!(back, [(expiry, Why::NoNeighbour, 5)]);
    assert!(r.holding().next().is_none() && !r.knows(id));
    assert!(!r.accepts_send(now));
    hear_neighbour(&mut r, &mut now, name(78), false);
    assert!(r.accepts_send(now), "a neighbour heard again");
}

/// A relay on channel 3 that runs image version 9 and hears two
/// neighbours, A, a relay at home on channel 5, and S, a sleepy node at
/// home on channel 7 (spec "Neighbour status").
fn with_two_neighbours() -> (Node, Instant, NodeId, NodeId) {
    let hour = Duration::from_secs(3600);
    let config = Config {
        node: NodeFacts {
            version: 9,
            ..NodeFacts::DEFAULT
        },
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
    };
    let mut r = Node::new(config, 1);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    let me = r.config.node.position;
    let mut ids = [NOBODY; 2];
    for (i, (k, home, sleepy)) in [(1, 5, false), (2, 7, true)].into_iter().enumerate() {
        let at = Position {
            lat: me.lat + 5_000 * k,
            ..me
        };
        let hb = Heartbeat {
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
            id: id_of(at),
            short: at.short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(hb));
        ids[i] = hb.id;
    }
    (r, now, ids[0], ids[1])
}

/// The status frames in `sent`, with their channels and preambles.
fn status_frames(sent: &[(Instant, Frame)]) -> Vec<(u8, u16, crate::wire::StatusFrame)> {
    sent.iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Status(s)) => Some((f.channel.index(), f.preamble_symbols, s)),
            _ => None,
        })
        .collect()
}

/// A node's status tells the image it gathers: its version and blocks,
/// the blocks it holds from the first and the pieces of the next
/// (spec "Neighbour status").
#[test]
fn a_status_tells_the_image_gathered() {
    use crate::status::Gathering;
    use crate::update::Image;
    let (mut r, now, _, _) = with_two_neighbours();
    assert_eq!(r.status(now).gathering, Gathering::default());
    let image = Image {
        version: 14,
        blocks: 31,
        last: 20,
        key: 0,
    };
    let gather = UpdateStore::Gather {
        image,
        held: (1 << 14) - 1,
    };
    r.handle(Event::UpdateStore(gather), now, &mut |_| {});
    assert_eq!(
        r.status(now).gathering,
        Gathering {
            version: 14,
            blocks: 31,
            complete: 14,
            have: 0,
        }
    );
}

/// A node asked for its status tells it once, on the asker's home
/// channel, with what its screen shows (spec "Neighbour status").
#[test]
fn a_status_asked_is_told_on_the_asker_s_channel() {
    use crate::status::{Battery, Status};
    use crate::wire::StatusFrame::{Ask, Tell};
    let (mut r, mut now, a, _) = with_two_neighbours();
    let me = r.id();
    let sent = hear(&mut r, &mut now, &Packet::Status(Ask { to: me, from: a }));
    let status = Status {
        address: r.address(),
        sleepy: false,
        anchored: false,
        carried: false,
        battery: Battery::NotRead,
        neighbours: NeighbourCounts {
            heard: 2,
            strong: 2,
            both_ways: 0,
        },
        gps_cn0: 0,
        gps_age: crate::status::ReadingAge::NONE,
        version: 9,
        gathering: Default::default(),
    };
    let told = Tell {
        to: a,
        from: r.id(),
        status,
    };
    assert_eq!(
        status_frames(&sent),
        [(5, MIN_PREAMBLE_SYMBOLS, told)],
        "told once, on A's channel"
    );
    assert_eq!(r.status(now), status);
    let later = now + Duration::from_secs(10);
    assert!(status_frames(&drive(&mut r, &mut now, later)).is_empty());
}

/// A status asked of another node, or by a node this one does not hear,
/// goes unanswered.
#[test]
fn a_status_asked_of_another_node_is_not_told() {
    use crate::wire::StatusFrame::Ask;
    let (mut r, mut now, a, _) = with_two_neighbours();
    let asks = [
        Ask { to: a, from: a },
        Ask {
            to: r.id(),
            from: NOBODY,
        },
    ];
    for ask in asks {
        let mut sent = hear(&mut r, &mut now, &Packet::Status(ask));
        let later = now + Duration::from_secs(10);
        sent.extend(drive(&mut r, &mut now, later));
        assert!(status_frames(&sent).is_empty(), "{ask:?}");
    }
}

/// The application asks a neighbour, the sleepy one with the long
/// preamble on its channel, and is handed the answer addressed to this
/// node, not one to another.
#[test]
fn the_application_asks_and_hears_the_answer() {
    use crate::status::{Battery, Status};
    use crate::wire::StatusFrame::{Ask, Tell};
    let (mut r, mut now, a, s) = with_two_neighbours();
    let mut pending = Vec::new();
    for neighbour in [s, NOBODY] {
        let ask = AppCommand::Ask { neighbour };
        r.handle(Event::App(ask), now, &mut |x| pending.push(x));
    }
    let until = now;
    let sent = drive_from(&mut r, &mut now, until, pending);
    let asked = Ask {
        to: s,
        from: r.id(),
    };
    assert_eq!(status_frames(&sent), [(7, LONG_PREAMBLE_SYMBOLS, asked)]);
    let status = Status {
        sleepy: true,
        anchored: true,
        battery: Battery::Percent(57),
        version: 8,
        ..Status::default()
    };
    let mut told = Vec::new();
    for to in [r.id(), a] {
        let f = mac::frame(
            &Packet::Status(Tell {
                to,
                from: s,
                status,
            }),
            r.home,
            LONG_PREAMBLE_SYMBOLS,
        )
        .unwrap();
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -80,
            snr_db: 10,
            bytes: f.payload(),
        };
        r.handle(event, now, &mut |x| {
            if let Action::App(e) = x {
                told.push(e)
            }
        });
    }
    assert_eq!(told, [crate::event::AppEvent::Status { from: s, status }]);
}

/// A question waiting for its channel when a burst begins waits for the
/// burst to have run, and an answer owed meanwhile goes while the burst's
/// heartbeats do (spec "Heartbeat", "Neighbour status").
#[test]
fn an_answer_goes_in_a_burst_begun_after_an_ask() {
    use crate::wire::StatusFrame::{Ask, Tell};
    let (mut r, mut now, a, s) = with_two_neighbours();
    let mut pending = Vec::new();
    let ask = AppCommand::Ask { neighbour: s };
    r.handle(Event::App(ask), now, &mut |x| pending.push(x));
    let Some(Action::Lbt(channel)) = pending.pop() else {
        panic!("the ask checks its channel: {pending:?}");
    };
    let busy = Event::LbtDone {
        channel,
        busy: true,
        dbm: -60,
    };
    r.handle(busy, now, &mut |x| pending.push(x));
    let mut pending = Vec::new();
    r.handle(Event::App(AppCommand::Scan), now, &mut |x| pending.push(x));
    // The burst's first heartbeat, then the question from A.
    let Some(Action::Lbt(channel)) = pending.pop() else {
        panic!("the burst checks its channel: {pending:?}");
    };
    let clear = Event::LbtDone {
        channel,
        busy: false,
        dbm: -130,
    };
    let mut sent = Vec::new();
    r.handle(clear, now, &mut |x| {
        if let Action::Transmit(f) = x {
            sent.push((now, f));
        }
    });
    let [(_, f)] = sent[..] else {
        panic!("{sent:?}");
    };
    now += mac::airtime(&f);
    let mut pending = Vec::new();
    r.handle(Event::TxDone, now, &mut |x| pending.push(x));
    // The second finds its channel busy and backs off.
    let Some(Action::Lbt(channel)) = pending.pop() else {
        panic!("the burst goes on: {pending:?}");
    };
    let busy = Event::LbtDone {
        channel,
        busy: true,
        dbm: -60,
    };
    r.handle(busy, now, &mut |_| {});
    let me = r.id();
    sent.extend(hear(
        &mut r,
        &mut now,
        &Packet::Status(Ask { to: me, from: a }),
    ));
    let later = now + Duration::from_secs(10);
    sent.extend(drive(&mut r, &mut now, later));
    let kinds: Vec<_> = sent
        .iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Heartbeat(h)) if h.ping => Some('p'),
            Ok(Packet::Status(Tell { to, .. })) if to == a => Some('t'),
            Ok(Packet::Status(Ask { to, .. })) if to == s => Some('a'),
            _ => None,
        })
        .collect();
    let at = |k: char| kinds.iter().position(|&c| c == k);
    let pings = kinds.iter().filter(|&&c| c == 'p').count();
    assert_eq!(pings, usize::from(crate::radio::CHANNELS), "{kinds:?}");
    let last = kinds.iter().rposition(|&c| c == 'p').unwrap();
    let told = at('t').expect("the answer goes");
    assert!(told < last, "the answer before the last ping: {kinds:?}");
    assert!(at('a').expect("the question goes") > last, "{kinds:?}");
}

/// An ask whose channel is busy at every check is given up, and says so,
/// so a bench can tell a give-up from a frame lost on the air
/// (spec "Neighbour status").
#[test]
fn a_status_frame_on_a_busy_channel_is_given_up() {
    let (mut r, mut now, _, s) = with_two_neighbours();
    let busy = r.neighbours.get(s).unwrap().home;
    let mut pending = Vec::new();
    let ask = AppCommand::Ask { neighbour: s };
    r.handle(Event::App(ask), now, &mut |x| pending.push(x));
    let until = now + Duration::from_secs(5);
    let (mut sent, mut traces) = (Vec::new(), Vec::new());
    loop {
        let event = match pending.pop() {
            Some(Action::Lbt(channel)) => Event::LbtDone {
                channel,
                busy: channel == busy,
                dbm: -130,
            },
            Some(Action::Transmit(f)) => {
                sent.push(f);
                now += mac::airtime(&f);
                Event::TxDone
            }
            Some(Action::Trace(t)) => {
                traces.push(t);
                continue;
            }
            Some(_) => continue,
            None => match r.next_wakeup() {
                Some(t) if t <= until => {
                    now = now.max(t);
                    Event::Wakeup
                }
                _ => break,
            },
        };
        r.handle(event, now, &mut |a| pending.push(a));
    }
    let sent: Vec<_> = sent.into_iter().map(|f| (now, f)).collect();
    assert!(status_frames(&sent).is_empty());
    let given_up = Trace::StatusGivenUp {
        to: s,
        answer: false,
    };
    assert_eq!(traces.iter().filter(|&&t| t == given_up).count(), 1);
}

/// The battery as the status tells it: USB on external power, else the
/// charge its last reading was told to be, not read before the first and
/// after external power.
#[test]
fn the_status_tells_the_battery() {
    use crate::status::Battery;
    let (mut r, now, _, _) = with_two_neighbours();
    let cmd = |r: &mut Node, c: Platform| r.handle(Event::Platform(c), now, &mut |_| {});
    assert_eq!(r.status(now).battery, Battery::NotRead);
    let told = |level, low| Platform::Battery { level, low };
    cmd(&mut r, told(Battery::Percent(62), false));
    assert_eq!(r.status(now).battery, Battery::Percent(62));
    cmd(&mut r, told(Battery::Low, true));
    assert_eq!(r.status(now).battery, Battery::Low);
    cmd(&mut r, Platform::Power { external: true });
    assert_eq!(r.status(now).battery, Battery::Usb);
    // What it read before the charger is void after it.
    cmd(&mut r, Platform::Power { external: false });
    assert_eq!(r.status(now).battery, Battery::NotRead);
}

/// A relay that hears neighbours at `lats` north of it, nearer a far
/// destination the farther north, each heartbeat leaving or not, and
/// queues a forward there, to the neighbour `dst_id` if any, and to the
/// position of the neighbour `dst_pos` if any; the relay, and the
/// neighbour its first DATA goes to.
fn first_hop_among(
    lats: &[(i32, bool)],
    dst_id: Option<usize>,
    dst_pos: Option<usize>,
) -> (Node, Instant, NodeId) {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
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
    let me = r.config.node.position;
    let at = |k: i32| Position {
        lat: me.lat + k,
        ..me
    };
    for (i, &(k, leaving)) in lats.iter().enumerate() {
        let hb = Heartbeat {
            sent: 0,
            role: if leaving {
                crate::wire::HeartbeatRole::Leaving
            } else {
                crate::wire::HeartbeatRole::Relay
            },
            carried: false,
            home: Channel::new(5 + i as u8).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: id_of(at(k)),
            short: at(k).short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    }
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: at(dst_pos.map_or(100_000, |i| lats[i].0)),
        dst_id: dst_id.map_or(NOBODY, |i| id_of(at(lats[i].0))),
        hops: 2,
        payload: b"leaving",
    };
    let id = data.msg_id();
    let parent = Some((name(7), Channel::new(2).unwrap()));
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
    let sent = until_sent(&mut r, &mut now, Vec::new());
    let to = data_to(&sent)[0].0;
    (r, now, to)
}

/// A neighbour about to leave the air is gone round where another is
/// left, and still taken where it is the only one, the message's
/// destination or the owner of its position; it is neither banned nor
/// demoted for it (spec "Next hop").
#[test]
fn a_leaving_neighbour_is_gone_round_while_another_is_left() {
    let me = Config::default().node.position;
    let id = |k: i32| {
        id_of(Position {
            lat: me.lat + k,
            ..me
        })
    };
    let (d, e) = (10_000, 5_000);
    assert_eq!(
        first_hop_among(&[(d, false), (e, false)], None, None).2,
        id(d)
    );
    assert_eq!(
        first_hop_among(&[(d, true), (e, false)], None, None).2,
        id(e)
    );
    assert_eq!(first_hop_among(&[(d, true)], None, None).2, id(d), "alone");
    assert_eq!(
        first_hop_among(&[(d, true), (e, true)], None, None).2,
        id(d),
        "all leaving"
    );
    assert_eq!(
        first_hop_among(&[(d, true), (e, false)], Some(0), None).2,
        id(d),
        "addressed"
    );
    assert_eq!(
        first_hop_among(&[(d, true), (e, false)], None, Some(0)).2,
        id(d),
        "the owner of the position"
    );
    let (r, now, _) = first_hop_among(&[(d, true), (e, false)], None, None);
    let n = r.neighbours.get(id(d)).unwrap();
    assert!(n.leaving());
    assert!(!r.neighbours.is_banned(n, now) && !r.neighbours.is_demoted(n, now));
    assert_eq!(n.fail_count, 0);
}

/// Its heartbeats say it is leaving while it flushes to turn sleepy, and
/// not for a reboot into a new image, at any step of it
/// (spec "Packet formats").
#[test]
fn a_node_s_heartbeat_says_it_is_leaving_to_turn_sleepy_alone() {
    let mut r = Node::new(Config::default(), 1);
    let now = Instant::ZERO + Duration::from_secs(10);
    let leaving = |r: &Node| {
        r.heartbeat((r.home, super::heartbeat::Beat::Slot))
            .0
            .leaving()
    };
    assert!(!leaving(&r));
    for step in [Reboot::Soon, Reboot::Closing, Reboot::Off] {
        r.set_reboot(step);
        assert!(!leaving(&r), "{step:?}");
    }
    r.mode = Mode::Relay(Power::Leaving(now), gps::Watch::NONE);
    assert!(leaving(&r), "turning sleepy");
}

/// What a relay whose record of a message holds `wrong` wrong hops does
/// with it, with a wrong-hop cap of `cap`, the message addressed to
/// `dst_id` far to the north, and neighbours at `lats` counts north of it:
/// the first hand-over's receiver and counts, and the traces.
fn first_hand_over(
    lats: &[i32],
    dst_id: Option<i32>,
    cap: u8,
    wrong: u8,
) -> (Option<(NodeId, u32, u8)>, Vec<Trace>) {
    first_hand_over_from(lats, dst_id, cap, (3, wrong))
}

/// [`first_hand_over`] with the record's highest counts `(hops, wrong)`.
fn first_hand_over_from(
    lats: &[i32],
    dst_id: Option<i32>,
    cap: u8,
    (held, wrong): (u32, u8),
) -> (Option<(NodeId, u32, u8)>, Vec<Trace>) {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
    let hour = Duration::from_secs(3600);
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            sweep_interval: hour,
            heartbeat_min: hour,
            heartbeat_max: hour,
            wrong_hop_cap: cap,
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
    let me = r.config.node.position;
    let at = |k: i32| Position {
        lat: me.lat + k,
        ..me
    };
    for &k in lats {
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(5).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: id_of(at(k)),
            short: at(k).short(),
            section: None,
        };
        r.neighbours
            .heard(&hb, at(k), -80, &r.plane, now, r.hearer());
    }
    let data = Data {
        notify: false,
        wrong,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: at(100_000),
        dst_id: dst_id.map_or(NOBODY, |k| id_of(at(k))),
        hops: 4,
        payload: b"wrong",
    };
    let id = data.msg_id();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    let place = r.record_place().unwrap();
    r.records
        .put(place, Record::new(id, parent, (held, wrong), now));
    r.queue
        .push(Outgoing::of(
            &data,
            r.home,
            MIN_PREAMBLE_SYMBOLS,
            Kind::Forward,
        ))
        .unwrap();
    let mut sent = Vec::new();
    let mut traces = Vec::new();
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let until = now + Duration::from_secs(1);
    drive_all(&mut r, &mut now, until, pending, &mut |_, a| match a {
        Action::Transmit(f) => sent.push(f),
        Action::Trace(t) => traces.push(t),
        _ => {}
    });
    let first = sent.iter().find_map(|f| match Packet::decode(f.payload()) {
        Ok(Packet::Data(d)) => Some((d.dst_hop, d.hops, d.wrong)),
        _ => None,
    });
    (first, traces)
}

/// A hand-over to a node closer to the destination keeps the wrong-hop
/// count; one to a node no closer, a tie included, adds one
/// (spec "Hop count").
#[test]
fn a_hand_over_away_from_the_destination_is_a_wrong_hop() {
    let me = Node::new(Config::default(), 1).config.node.position;
    let id = |k: i32| {
        id_of(Position {
            lat: me.lat + k,
            ..me
        })
    };
    assert_eq!(
        first_hand_over(&[5_000], None, 255, 3).0,
        Some((id(5_000), 4, 3)),
        "closer"
    );
    assert_eq!(
        first_hand_over(&[-5_000], None, 255, 3).0,
        Some((id(-5_000), 4, 4)),
        "farther"
    );
    assert_eq!(
        first_hand_over(&[0], None, 255, 3).0,
        Some((id(0), 4, 4)),
        "as far: a tie is wrong"
    );
}

/// At the wrong-hop cap a hop that is not wrong still goes, and so does
/// one to the node the message is addressed to, which ends the search;
/// a wrong one ends the message (spec "Hop count").
#[test]
fn a_wrong_hop_past_the_cap_ends_the_message() {
    let me = Node::new(Config::default(), 1).config.node.position;
    let id = |k: i32| {
        id_of(Position {
            lat: me.lat + k,
            ..me
        })
    };
    let (sent, traces) = first_hand_over(&[-5_000], None, 3, 3);
    assert_eq!(sent, None);
    assert!(traces.iter().any(|t| matches!(
        t,
        Trace::Dropped {
            reason: crate::event::DropReason::WrongHopCap,
            ..
        }
    )));
    assert_eq!(
        first_hand_over(&[5_000], None, 3, 3).0,
        Some((id(5_000), 4, 3)),
        "closer, at the cap"
    );
    assert_eq!(
        first_hand_over(&[-5_000], Some(-5_000), 3, 3).0,
        Some((id(-5_000), 4, 3)),
        "the addressed node, though farther"
    );
    let (sent, _) = first_hand_over(&[-5_000], None, 4, 3);
    assert_eq!(sent, Some((id(-5_000), 4, 4)), "within the cap");
}

/// A return to a parent this relay no longer has in its table is a wrong
/// hop: its position is not known (spec "Hop count").
#[test]
fn a_return_to_a_parent_out_of_the_table_is_a_wrong_hop() {
    assert_eq!(
        first_hand_over(&[], None, 255, 3).0,
        Some((name(7), 4, 4)),
        "returned to its parent, name 7"
    );
    let (sent, traces) = first_hand_over(&[], None, 3, 3);
    assert_eq!(sent, None);
    assert!(traces.iter().any(|t| matches!(
        t,
        Trace::Dropped {
            reason: crate::event::DropReason::WrongHopCap,
            ..
        }
    )));
}

/// A message received at the largest hop count goes no further, however
/// few its wrong hops (spec "Hop count").
#[test]
fn the_largest_hop_count_ends_a_search() {
    use crate::wire::MAX_HOPS;
    let (sent, traces) = first_hand_over_from(&[5_000], None, 255, (MAX_HOPS, 0));
    assert_eq!(sent, None);
    assert!(traces.iter().any(|t| matches!(
        t,
        Trace::Dropped {
            reason: crate::event::DropReason::HopCap,
            ..
        }
    )));
    let (sent, _) = first_hand_over_from(&[5_000], None, 255, (MAX_HOPS - 1, 0));
    assert_eq!(
        sent.map(|(_, h, _)| h),
        Some(MAX_HOPS),
        "the largest is sent"
    );
}

/// The default cap is the setting roadmap D290 chose, below what the byte
/// holds.
#[test]
fn the_default_wrong_hop_cap() {
    assert_eq!(
        Config::default().numbers.wrong_hop_cap,
        crate::node::WRONG_HOP_CAP
    );
    assert_eq!(crate::node::WRONG_HOP_CAP, 32);
}

mod anchor_wait;
mod formats;
mod gave_way;
mod notices;
mod put_back;
mod queue;
mod reach;
mod sleepy_return;
mod timing;
mod watch;

/// The heartbeats in `sent`.
fn heartbeats_in(sent: &[(Instant, Frame)]) -> Vec<(Instant, Frame, Heartbeat)> {
    sent.iter()
        .filter_map(|(t, f)| match Packet::decode(&f.bytes[..f.len as usize]) {
            Ok(Packet::Heartbeat(hb)) => Some((*t, *f, hb)),
            _ => None,
        })
        .collect()
}

/// A node booted on battery and alone, anchorless by now, which the
/// button turns relay; the actions it asked for.
fn forced_alone(seed: u64, now: &mut Instant) -> (Node, Vec<Action>) {
    let mut r = Node::new(Config::default(), seed);
    let pending = on_battery(&mut r);
    drive_from(
        &mut r,
        now,
        Instant::ZERO + Duration::from_secs(1000),
        pending,
    );
    *now = Instant::ZERO + Duration::from_secs(1000);
    assert!(r.in_anchorless_mode());
    let mut pending = Vec::new();
    let force = Event::Platform(Platform::ForceRole);
    r.handle(force, *now, &mut |a| pending.push(a));
    assert!(!r.sleepy() && r.bursting());
    (r, pending)
}

/// The button turns a sleepy node relay: its burst goes at once, one
/// heartbeat a channel from the one after home round to home, each telling
/// its timing, and its last says the change, so no heartbeat at the change
/// goes besides; its first slot comes within an interval (spec "Heartbeat",
/// first slot). With the bucket short of the burst and the reply reserve
/// none begins, and the heartbeat at the change goes at once, telling its
/// timing.
#[test]
fn the_burst_says_the_turn_to_relay() {
    use crate::tables::budget::REPLY_RESERVE;
    for short in [false, true] {
        let mut now = Instant::ZERO;
        let mut r = Node::new(Config::default(), 7);
        let pending = on_battery(&mut r);
        drive_from(
            &mut r,
            &mut now,
            Instant::ZERO + Duration::from_secs(1000),
            pending,
        );
        now = Instant::ZERO + Duration::from_secs(1000);
        if short {
            let spend = r.radio.budget().available(now) - REPLY_RESERVE;
            r.radio.budget_mut().record(spend, now);
        }
        let turned = now;
        let mut pending = Vec::new();
        r.handle(Event::Platform(Platform::ForceRole), now, &mut |a| {
            pending.push(a)
        });
        let interval = crate::node::heartbeat_interval(r.id, &r.config);
        let until = turned + interval + Duration::from_secs(5);
        let sent = drive_from(&mut r, &mut now, until, pending);
        let hbs = heartbeats_in(&sent);
        assert!(hbs.iter().all(|(_, _, hb)| !hb.sleepy()), "{hbs:?}");
        let pings: Vec<_> = hbs.iter().filter(|(_, _, hb)| hb.ping).collect();
        let changes = hbs
            .iter()
            .filter(|(t, _, hb)| !hb.ping && !hb.on_time_slot() && *t < turned + interval)
            .count();
        let first_slot = hbs.iter().find(|(_, _, hb)| hb.on_time_slot()).unwrap();
        assert!(first_slot.0 - turned < interval, "{hbs:?}");
        assert!(hbs[0].0 - turned < Duration::from_millis(20), "{hbs:?}");
        assert!(hbs[0].2.timing.is_some(), "{hbs:?}");
        if short {
            assert!(pings.is_empty(), "short {short}: {hbs:?}");
            assert_eq!(changes, 1);
            continue;
        }
        assert!(hbs[0].2.ping, "{hbs:?}");
        assert_eq!(pings.len(), usize::from(crate::radio::CHANNELS));
        assert_eq!(changes, 0, "{hbs:?}");
        for (k, (_, f, hb)) in pings.iter().enumerate() {
            let want = (r.home.index() + 1 + k as u8) % crate::radio::CHANNELS;
            assert_eq!(f.channel.index(), want, "{k}");
            assert_eq!(f.preamble_symbols, MIN_PREAMBLE_SYMBOLS);
            assert!(hb.timing.is_some(), "its timing");
            assert_eq!(
                usize::from(f.len),
                crate::wire::HEARTBEAT_LEN + crate::wire::TIMING_LEN
            );
        }
        let last = pings.last().unwrap().0;
        assert!(last - turned < Duration::from_millis(300), "{hbs:?}");
    }
}

/// A node that begins its flush to turn sleepy ends its burst then: of a
/// burst the button began, a hold at once after it sends only the
/// heartbeat under way (spec "Heartbeat", "Sleepy nodes").
#[test]
fn a_flush_ends_the_burst_at_its_start() {
    let mut now = Instant::ZERO;
    let (mut r, mut pending) = forced_alone(9, &mut now);
    r.handle(Event::Platform(Platform::ForceRole), now, &mut |a| {
        pending.push(a)
    });
    assert!(r.forced() == Some(Forced::Sleepy) && !r.bursting());
    let until = now + Duration::from_secs(5);
    let sent = drive_from(&mut r, &mut now, until, pending);
    let pings = heartbeats_in(&sent)
        .iter()
        .filter(|(_, _, hb)| hb.ping)
        .count();
    assert!(pings <= 1, "{pings}");
}

/// A relay turned relay on battery by the button, past its first
/// rotation, holding a message for a sleepy node it has heard, whose flush
/// the bucket holds back: a hold makes it leave, and it stays leaving.
fn leaving_with_mail(seed: u64, now: &mut Instant) -> (Node, crate::ids::MsgId) {
    use crate::ids::MsgId;
    use crate::tables::delivery::Queued;
    let (mut r, pending) = forced_alone(seed, now);
    let until = *now + Duration::from_secs(20);
    drive_from(&mut r, now, until, pending);
    let node = NodeId([7; 6]);
    let me = r.config.node.position;
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Sleepy,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: node,
        short: me.short(),
        section: None,
    };
    hear(&mut r, now, &Packet::Heartbeat(hb));
    let id = MsgId::of(me, node, b"held");
    let mut record = crate::tables::records::Record::new(id, None, (0, 0), *now);
    record.set_done();
    let at = r.record_place().unwrap();
    r.records.put(at, record);
    r.delivery.push(
        Queued::new(id, me, node, b"held", false, *now).unwrap(),
        Default::default(),
    );
    let spend = r.radio.budget().available(*now) - Duration::from_millis(300);
    r.radio.budget_mut().record(spend, *now);
    let mut pending = Vec::new();
    r.handle(Event::Platform(Platform::ForceRole), *now, &mut |a| {
        pending.push(a)
    });
    assert!(r.leaving());
    assert_eq!(r.forced(), Some(Forced::Sleepy));
    let until = *now + Duration::from_secs(5);
    drive_from(&mut r, now, until, pending);
    assert!(r.leaving(), "the flush is held");
    (r, id)
}

/// The app's scan, handed at `now`: what the core emitted, and why it
/// refused the scan, if it did.
fn scan_at(r: &mut Node, now: Instant) -> (Vec<Action>, Option<crate::NoScan>) {
    let mut pending = Vec::new();
    r.handle(Event::App(AppCommand::Scan), now, &mut |a| pending.push(a));
    let refused = pending.iter().find_map(|a| match a {
        Action::App(crate::AppEvent::ScanRefused(why)) => Some(*why),
        _ => None,
    });
    (pending, refused)
}

/// The app begins no burst while a relay flushes to turn sleepy, though
/// the bucket would pay for one: the turn's choice of anchor could retune
/// while its answers came. The scan is refused, so the app is told (spec
/// "Heartbeat").
#[test]
fn the_app_begins_no_burst_during_a_flush() {
    let mut now = Instant::ZERO;
    let (mut r, _) = leaving_with_mail(23, &mut now);
    *r.radio.budget_mut() = crate::tables::budget::Budget::new();
    let (pending, refused) = scan_at(&mut r, now);
    assert_eq!(refused, Some(crate::NoScan::Leaving));
    assert!(r.leaving() && !r.bursting());
    let until = now + Duration::from_secs(5);
    let sent = drive_from(&mut r, &mut now, until, pending);
    let hbs = heartbeats_in(&sent);
    assert!(hbs.iter().all(|(_, _, hb)| !hb.ping), "{hbs:?}");
}

/// The app's scan when the bucket holds a burst and the reply reserve
/// after it is taken, and its burst goes; short of that by a millisecond
/// it is refused and changes nothing, and no ping goes (spec "Heartbeat").
#[test]
fn the_app_s_scan_is_refused_when_the_bucket_cannot_pay() {
    use crate::tables::budget::REPLY_RESERVE;
    for short in [false, true] {
        let mut now = Instant::ZERO;
        let mut r = Node::new(Config::default(), 5);
        let start = Instant::ZERO + Duration::from_secs(400);
        drive(&mut r, &mut now, start);
        now = now.max(start);
        let need = super::heartbeat::burst_airtime(r.sleepy()) + REPLY_RESERVE;
        let less = Duration::from_millis(u64::from(short));
        let spend = r.radio.budget().available(now) - need + less;
        r.radio.budget_mut().record(spend, now);
        let (pending, refused) = scan_at(&mut r, now);
        assert_eq!(refused, short.then_some(crate::NoScan::Airtime));
        assert_eq!(r.bursting(), !short);
        let until = now + Duration::from_secs(1);
        let sent = drive_from(&mut r, &mut now, until, pending);
        let pings = heartbeats_in(&sent)
            .iter()
            .filter(|(_, _, hb)| hb.ping)
            .count();
        assert_eq!(pings > 0, !short, "short {short}: {pings}");
    }
}

/// A node with no place, which a heartbeat carries, refuses the app's
/// scan (spec "Heartbeat", "Position").
#[test]
fn the_app_s_scan_is_refused_with_no_place() {
    let config = Config {
        node: NodeFacts {
            placed: false,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 3);
    let mut now = Instant::ZERO;
    let start = Instant::ZERO + Duration::from_secs(60);
    drive(&mut r, &mut now, start);
    now = now.max(start);
    let (pending, refused) = scan_at(&mut r, now);
    assert_eq!(refused, Some(crate::NoScan::NoPosition));
    let until = now + Duration::from_secs(5);
    let sent = drive_from(&mut r, &mut now, until, pending);
    assert!(heartbeats_in(&sent).is_empty(), "{sent:?}");
}

/// A hold on a relay that leaves to turn sleepy ends the leave at once
/// (spec "Nodes"; roadmap D252): a relay forced so, it keeps the message
/// it had not handed on, and its burst, which no longer says it leaves,
/// goes at once, with no heartbeat at the change; its slots go on as they
/// went. Another hold leaves again.
#[test]
fn a_hold_ends_a_leave() {
    let mut now = Instant::ZERO;
    let (mut r, id) = leaving_with_mail(13, &mut now);
    // Room for the burst.
    *r.radio.budget_mut() = crate::tables::budget::Budget::new();
    let slot = r.beat_due_at();
    let mut pending = Vec::new();
    let mut traces = Vec::new();
    r.handle(
        Event::Platform(Platform::ForceRole),
        now,
        &mut |a| match a {
            Action::Trace(t) => traces.push(t),
            a => pending.push(a),
        },
    );
    assert!(!r.leaving() && !r.sleepy());
    assert_eq!(r.forced(), Some(Forced::Relay));
    assert!(r.bursting());
    assert_eq!(
        traces,
        [Trace::Forced { sleepy: false }, Trace::BurstBegins]
    );
    assert!(r.delivery.iter().any(|q| q.msg_id == id), "kept");
    assert_eq!(r.beat_due_at(), slot, "its slots go on");
    let turned = now;
    let sent = drive_from(&mut r, &mut now, turned + Duration::from_secs(8), pending);
    let hbs = heartbeats_in(&sent);
    assert!(hbs.iter().all(|(_, _, hb)| !hb.leaving()), "{hbs:?}");
    assert!(hbs[0].2.ping && hbs[0].0 < turned + Duration::from_secs(1));
    assert_eq!(
        hbs.iter().filter(|(_, _, hb)| hb.ping).count(),
        crate::radio::CHANNELS as usize
    );
    assert!(
        hbs.iter()
            .all(|(t, _, hb)| hb.ping || slot_heartbeat_at(hb.id, *t) == Some(false)),
        "no heartbeat at the change: {hbs:?}"
    );
    // The relay it is now does not turn sleepy when the flush's end comes;
    // the message it kept ends at its age, as any held for a node.
    let flush = r.config.numbers.delivery_ttl;
    let until = turned + flush + Duration::from_secs(60);
    let traces = drive_traces(&mut r, &mut now, until, Vec::new());
    assert!(!r.leaving() && !r.sleepy());
    let aged = Trace::Dropped {
        msg_id: id,
        reason: crate::event::DropReason::QueueExpired,
    };
    assert!(traces.contains(&aged), "{traces:?}");
    let mut pending = Vec::new();
    r.handle(Event::Platform(Platform::ForceRole), now, &mut |a| {
        pending.push(a)
    });
    assert!(r.leaving() || r.sleepy());
    assert_eq!(r.forced(), Some(Forced::Sleepy));
}

/// A hold ends a leave the battery did not begin, as one the button
/// began: a relay carried on battery; but one whose battery is low stays
/// leaving, as a flip to relay is not taken then, and the screen offers
/// none (spec "Nodes"; node.md "Screen and buttons").
#[test]
fn a_hold_ends_a_leave_but_a_low_battery_s() {
    for low in [false, true] {
        let mut now = Instant::ZERO;
        let (mut r, _) = leaving_with_mail(17, &mut now);
        // As if the leave had other causes: the force over, and for the
        // second the battery low.
        r.battery.force(None);
        if low {
            let level = crate::status::Battery::Low;
            r.handle(
                Event::Platform(Platform::Battery { level, low: true }),
                now,
                &mut |_| {},
            );
            assert!(r.battery.low());
        }
        assert!(r.leaving());
        assert_eq!(r.hold(), (!low).then_some(Forced::Relay), "low {low}");
        r.handle(Event::Platform(Platform::ForceRole), now, &mut |_| {});
        assert_eq!(r.leaving(), low, "low {low}");
        assert_eq!(r.forced(), (!low).then_some(Forced::Relay), "low {low}");
    }
}

/// A ping heard by a relay past its first rotation, from the end of its
/// heartbeat.
fn ping_heard(seed: u64, asker: NodeId, at_s: u64) -> (Node, Instant, Vec<Action>) {
    new_run();
    let mut r = Node::new(Config::default(), seed);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(at_s));
    now = Instant::ZERO + Duration::from_secs(at_s);
    assert!(!r.booting());
    let pending = ping(&mut r, asker, now);
    (r, now, pending)
}

/// `r` hears a ping of `asker` at `now`, which names channel 0 as its
/// home.
fn ping(r: &mut Node, asker: NodeId, now: Instant) -> Vec<Action> {
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: Channel::new(0).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: true,
        timing: Some(0),
        id: asker,
        short: r.config.node.position.short(),
        section: None,
    };
    let f = mac::frame(&Packet::Heartbeat(hb), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut pending = Vec::new();
    r.handle(event, now, &mut |a| pending.push(a));
    pending
}

/// A relay answers a ping on the channel it names, with the ordinary
/// preamble and no section, at a random time from 273 ms to 2 873 ms after
/// it, and within 3 767.9 ms (spec "Heartbeat", answers); not when the
/// bucket would not keep the reply reserve after it.
#[test]
fn an_answer_to_a_ping_keeps_the_reply_reserve() {
    use crate::tables::budget::REPLY_RESERVE;
    let tail = crate::node::burst_tail(&Config::default());
    let (from, to) = crate::node::ANSWER_WINDOW;
    let mut seen = Vec::new();
    for seed in 0..40 {
        let low = seed % 4 == 3;
        let (mut r, heard, pending) = if low {
            new_run();
            let mut r = Node::new(Config::default(), seed);
            let mut now = Instant::ZERO;
            drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(400));
            now = Instant::ZERO + Duration::from_secs(400);
            // Short of the reserve through the answer's window, as the
            // bucket refills a tenth of the time.
            let short = Duration::from_millis(400);
            let spend = r.radio.budget().available(now) - REPLY_RESERVE + short;
            r.radio.budget_mut().record(spend, now);
            let pending = ping(&mut r, name(5), now);
            (r, now, pending)
        } else {
            ping_heard(seed, name(5), 400)
        };
        let mut now = heard;
        let sent = drive_from(&mut r, &mut now, heard + Duration::from_secs(4), pending);
        let answers: Vec<_> = heartbeats_in(&sent)
            .into_iter()
            .filter(|(t, f, hb)| {
                slot_heartbeat_at(hb.id, *t) != Some(false) && f.channel.index() == 0
            })
            .collect();
        if low {
            assert!(answers.is_empty(), "seed {seed}");
            continue;
        }
        assert_eq!(answers.len(), 1, "seed {seed}");
        let (t, f, hb) = answers[0];
        // Its timing, unless it became the slot heartbeat.
        let slot = slot_heartbeat_at(hb.id, t) == Some(true);
        assert!(!hb.ping && !hb.anchorless() && (slot || hb.timing.is_some()));
        assert!(slot || hb.section.is_none());
        assert_eq!(f.preamble_symbols, MIN_PREAMBLE_SYMBOLS);
        let after = t.since(heard);
        assert!(after >= from && after < tail, "seed {seed}: {after:?}");
        seen.push(after);
    }
    // Spread over the window, not bunched at its start.
    assert!(seen.iter().any(|&a| a > to.div(2)), "{seen:?}");
    assert!(seen.iter().any(|&a| a < to.div(2)), "{seen:?}");
}

/// A relay's burst heartbeat with no timing, as an earlier release sent
/// it, is rejected: no relay answers it or takes its sender into its table
/// (spec "Packet formats").
#[test]
fn an_earlier_release_s_burst_is_rejected() {
    let mut r = Node::new(Config::default(), 23);
    let mut now = Instant::ZERO;
    let t = Instant::ZERO + Duration::from_secs(400);
    drive(&mut r, &mut now, t);
    now = now.max(t);
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: true,
        timing: Some(0),
        id: name(5),
        short: r.config.node.position.short(),
        section: None,
    };
    let mut f = mac::frame(&Packet::Heartbeat(hb), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    // Its timing taken off, the 13 bytes an earlier release sent.
    f.bytes[2] &= !0x40;
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..crate::wire::HEARTBEAT_LEN],
    };
    let mut pending = Vec::new();
    r.handle(event, now, &mut |a| pending.push(a));
    let until = now + Duration::from_secs(4);
    let traces = drive_traces(&mut r, &mut now, until, pending);
    assert!(!traces.contains(&Trace::Answer), "{traces:?}");
    assert!(r.neighbours.get(name(5)).is_none());
}

/// A relay answers a ping, and the next heard once that answer has gone,
/// though a heartbeat interval has not passed; of pings heard while an
/// answer is owed, the one whose answer is due first is answered (spec
/// "Heartbeat", answers). One in its first rotation answers too.
#[test]
fn a_relay_answers_each_ping_heard_after_its_last_answer() {
    let (mut r, mut now, pending) = ping_heard(21, name(5), 400);
    let interval = crate::node::heartbeat_interval(r.id, &r.config);
    let until = now + Duration::from_secs(4);
    let traces = drive_traces(&mut r, &mut now, until, pending);
    assert_eq!(traces.iter().filter(|t| **t == Trace::Answer).count(), 1);
    assert!(Duration::from_secs(4) < interval);
    let pending = ping(&mut r, name(6), now);
    let until = now + Duration::from_secs(4);
    let traces = drive_traces(&mut r, &mut now, until, pending);
    assert_eq!(traces.iter().filter(|t| **t == Trace::Answer).count(), 1);
    // Two heard together: one answer.
    let mut pending = ping(&mut r, name(7), now);
    pending.extend(ping(&mut r, name(8), now));
    let until = now + Duration::from_secs(4);
    let traces = drive_traces(&mut r, &mut now, until, pending);
    assert_eq!(traces.iter().filter(|t| **t == Trace::Answer).count(), 1);

    let mut booting = Node::new(Config::default(), 22);
    let mut now = Instant::ZERO;
    drive(
        &mut booting,
        &mut now,
        Instant::ZERO + Duration::from_secs(60),
    );
    assert!(booting.booting());
    let pending = ping(&mut booting, name(5), now);
    let until = now + Duration::from_secs(4);
    let traces = drive_traces(&mut booting, &mut now, until, pending);
    assert_eq!(
        traces.iter().filter(|t| **t == Trace::Answer).count(),
        1,
        "first rotation"
    );
}

/// A relay that flushes to turn sleepy answers no ping; one about to
/// reboot into a new image answers as any relay until it closes (spec
/// "Heartbeat", answers: neither carried nor leaving).
#[test]
fn a_leaving_relay_answers_no_ping() {
    use crate::tables::budget::REPLY_RESERVE;
    let (mut r, mut now, _) = ping_heard(23, name(5), 400);
    r.handle(
        Event::UpdateStore(UpdateStore::Reboot(Reboot::Soon)),
        now,
        &mut |_| {},
    );
    assert!(!r.leaving());
    let pending = ping(&mut r, name(6), now);
    let until = now + Duration::from_secs(4);
    let traces = drive_traces(&mut r, &mut now, until, pending);
    assert!(traces.contains(&Trace::Answer), "about to reboot");

    let mut now = Instant::ZERO;
    let (mut r, _) = leaving_with_mail(19, &mut now);
    // Room for an answer, none for the flush's long frame.
    let room = REPLY_RESERVE + Duration::from_millis(100);
    let spend = r.radio.budget().available(now) - room;
    r.radio.budget_mut().record(spend, now);
    let pending = ping(&mut r, name(6), now);
    let until = now + Duration::from_secs(4);
    let traces = drive_traces(&mut r, &mut now, until, pending);
    assert!(r.leaving(), "still flushing");
    assert!(!traces.contains(&Trace::Answer), "flushing");
}

/// No role is kept before the first power report decides it: a node
/// whose record says sleepy, booting on battery with or without levels,
/// never keeps a record that says relay, and one whose record says relay,
/// booting on external power, keeps it.
#[test]
fn no_role_is_kept_before_the_power_is_reported() {
    use crate::store::{Role, Stored};
    let place = Position::from_degrees(50.45, 30.52);
    for (relay, external, levels) in [
        (false, false, false),
        (false, false, true),
        (true, true, false),
        (true, true, true),
    ] {
        let stored = Stored {
            home: Channel::new(3).unwrap(),
            place,
            carried: false,
            map_point: false,
            anchor: None,
            role: match relay {
                true => Role::Relay,
                false => Role::Sleepy { by_battery: false },
            },
            still_hours: 0,
        };
        let config = Config {
            node: NodeFacts {
                position: place,
                stored: Some(stored),
                reads_battery: levels,
                ..NodeFacts::DEFAULT
            },
            ..Config::default()
        };
        let mut r = Node::new(config, 7);
        let mut now = Instant::ZERO;
        let mut kept = Vec::new();
        let mut keep = |a: Action| {
            if let Action::Store(s) = a {
                kept.push(s.role == Role::Relay);
            }
        };
        r.handle(Event::Wakeup, now, &mut keep);
        r.handle(
            Event::Platform(Platform::Power { external }),
            now,
            &mut keep,
        );
        drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(60));
        let case = (relay, external, levels);
        assert!(kept.iter().all(|&k| k == relay), "{case:?}: {kept:?}");
        assert_eq!(
            r.stored.map(|s| s.role == Role::Relay),
            Some(relay),
            "{case:?}"
        );
        assert_eq!(r.sleepy(), !relay, "{case:?}");
    }
}

/// [`crate::ids::sharing_an_id`]: its destination is the default relay.
fn sharing_an_id() -> (Position, NodeId, [[u8; 4]; 2]) {
    let (pos, dst, pair) = crate::ids::sharing_an_id();
    let r = Node::new(Config::default(), 1);
    assert_eq!((r.config.node.position, r.id()), (pos, dst));
    (pos, dst, pair)
}

/// The DATA of `payload` to `(dst_pos, dst_id)` from `from` to `r`.
fn data_for<'a>(
    r: &Node,
    from: NodeId,
    (dst_pos, dst_id): (Position, NodeId),
    payload: &'a [u8],
) -> crate::wire::Data<'a> {
    crate::wire::Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: from,
        dst_pos,
        dst_id,
        hops: 1,
        payload,
    }
}

/// The ACKs in `sent` that take what they answer, neither refused nor seen.
fn takes(sent: &[(Instant, Frame)]) -> Vec<crate::wire::Ack> {
    sent.iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Ack(a)) if a.outcome == Outcome::Taken => Some(a),
            _ => None,
        })
        .collect()
}

/// Two messages to this relay that share the ID: it delivers the first,
/// and takes the second for another message, not a copy, and delivers it
/// too. Found as a message with no outcome in `district-x64` seed 4.
#[test]
fn a_message_whose_id_collides_with_one_delivered_is_not_lost() {
    use crate::event::AppEvent;
    let (pos, dst, pair) = sharing_an_id();
    let (mut r, mut now) = alone_at_the_pair(1);
    assert_eq!((r.config.node.position, r.id()), (pos, dst));
    for (from, payload) in [(1, &pair[0]), (2, &pair[1])] {
        let d = data_for(&r, name(from), (pos, dst), payload);
        let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let mut pending = Vec::new();
        r.handle(
            Event::Received {
                channel: r.home,
                rssi_dbm: -80,
                snr_db: 10,
                bytes: &f.bytes[..f.len as usize],
            },
            now,
            &mut |a| {
                if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
                    pending.push(a)
                }
            },
        );
        let mut sent = Vec::new();
        let mut delivered = Vec::new();
        let until = now + Duration::from_millis(200);
        drive_all(&mut r, &mut now, until, pending, &mut |t, a| match a {
            Action::Transmit(f) => sent.push((t, f)),
            Action::App(AppEvent::Message { msg_id }) => delivered.push(msg_id),
            _ => {}
        });
        assert_eq!(takes(&sent).len(), 1, "{payload:?} taken");
        assert_eq!(delivered, [d.msg_id()], "{payload:?} delivered");
    }
    assert_eq!(r.inbox_len(), 2);
}

/// A relay away from the destination of [`sharing_an_id`] with the
/// neighbour `next` at `next_pos`, handing it the first of the pair, a
/// forward from `name(7)`: its DATA has gone out and the hand-over waits
/// for the ACK. The relay, the time and the pair.
fn handing_the_first(next: NodeId, next_pos: Position) -> (Node, Instant, [[u8; 4]; 2]) {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    let hour = Duration::from_secs(3600);
    let (pos, dst, pair) = sharing_an_id();
    let config = Config {
        node: NodeFacts {
            position: Position {
                lat: pos.lat + 20_000,
                ..pos
            },
            ..NodeFacts::DEFAULT
        },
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
    };
    let mut r = Node::new(config, 2);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: Channel::new(5).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: next,
        short: next_pos.short(),
        section: None,
    };
    hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    let first = crate::wire::Data {
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        ..data_for(&r, r.id(), (pos, dst), &pair[0])
    };
    let parent = Some((name(7), Channel::new(6).unwrap()));
    let at = r.record_place().unwrap();
    r.records
        .put(at, Record::new(first.msg_id(), parent, (1, 0), now));
    let out = Outgoing::of(&first, r.home, MIN_PREAMBLE_SYMBOLS, Kind::Forward);
    r.queue.push(out).unwrap();
    let sent = until_sent(&mut r, &mut now, Vec::new());
    assert_eq!(data_to(&sent), [(next, 2)]);
    (r, now, pair)
}

/// A relay that handed the first of two messages sharing an ID to the
/// node it is addressed to keeps the first's record, marked arrived. The
/// second, from another neighbour, is another message: it is taken and
/// sent on, not answered as a copy and let go (spec "Receiving DATA").
/// The relay of the message traced in `district-x64` seed 4.
#[test]
fn a_message_sharing_the_id_of_one_arrived_is_sent_on() {
    let (pos, dst, _) = sharing_an_id();
    let (mut r, mut now, pair) = handing_the_first(dst, pos);
    let first = MsgId::of(pos, dst, &pair[0]);
    let ack = crate::wire::Ack {
        msg_id: first.wire(),
        from: dst,
        to: r.id(),
        outcome: Outcome::Taken,
    };
    hear(&mut r, &mut now, &Packet::Ack(ack));
    assert!(r.records.get(first).unwrap().done());
    assert!(r.queue.is_empty());
    let second = data_for(&r, name(9), (pos, dst), &pair[1]);
    let sent = hear(&mut r, &mut now, &Packet::Data(second));
    assert_eq!(takes(&sent).len(), 1);
    assert!(!r.records.get(second.msg_id()).unwrap().done());
    let sent = until_sent(&mut r, &mut now, Vec::new());
    assert!(sent.iter().any(|(_, f)| matches!(
        Packet::decode(f.payload()),
        Ok(Packet::Data(d)) if d.dst_hop == dst && d.payload == pair[1]
    )));
}

/// A DATA from the neighbour a relay is handing a message to ends that
/// hand-over as taken (spec "Receiving DATA", case 5) only if it is of
/// the same message: one of another message with the same ID does not.
#[test]
fn a_data_sharing_the_id_does_not_end_the_hand_over() {
    let (pos, dst, _) = sharing_an_id();
    let next = name(5);
    let next_pos = Position {
        lat: pos.lat + 10_000,
        ..pos
    };
    let ended = |traces: &[Trace], id: MsgId| {
        traces.iter().any(
            |t| matches!(t, Trace::Forwarded { msg_id, to, .. } if *msg_id == id && *to == next),
        )
    };
    for (which, ends) in [(0, true), (1, false)] {
        let (mut r, mut now, pair) = handing_the_first(next, next_pos);
        let first = MsgId::of(pos, dst, &pair[0]);
        let d = data_for(&r, next, (pos, dst), &pair[which]);
        let traces = hear_traces(&mut r, &mut now, &Packet::Data(d));
        assert_eq!(
            ended(&traces, first),
            ends,
            "the DATA of message {which}: {traces:?}"
        );
        if !ends {
            let o = r.in_flight().expect("the first's hand-over");
            assert_eq!(
                (o.msg_id(), o.to),
                (first, next),
                "it still waits for its ACK"
            );
        }
    }
}

/// `r` hears `p` on its home channel at `now`, and runs until the
/// actions that follow are done; its traces.
fn hear_traces(r: &mut Node, now: &mut Instant, p: &Packet<'_>) -> Vec<Trace> {
    let f = mac::frame(p, r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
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

/// A relay of `seed` at the default position, on external power, booted.
fn alone_at_the_pair(seed: u64) -> (Node, Instant) {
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
    let mut r = Node::new(config, seed);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    r.handle(
        Event::Platform(Platform::Power { external: true }),
        now,
        &mut |_| {},
    );
    let until = now + Duration::from_secs(2);
    drive(&mut r, &mut now, until);
    (r, now)
}

/// Two messages that share the ID, for a sleepy node a relay holds them
/// for: both wait in the delivery queue, and both are delivered at its
/// beat (spec "Delivery queue").
#[test]
fn a_sleepy_node_s_messages_sharing_the_id_are_both_delivered() {
    let (pos, dst, pair) = sharing_an_id();
    let (mut r, mut now) = alone_at_the_pair(2);
    assert_ne!(r.id(), dst);
    r.heard.heard(dst, r.home, now);
    now = r.heard.get(dst).unwrap().awake_until + Duration::from_secs(1);
    let ids = pair.map(|p| MsgId::of(pos, dst, &p));
    for (from, payload) in [(1, &pair[0]), (2, &pair[1])] {
        let d = data_for(&r, name(from), (pos, dst), payload);
        let sent = hear(&mut r, &mut now, &Packet::Data(d));
        assert_eq!(takes(&sent).len(), 1, "{payload:?} taken");
    }
    let held: Vec<_> = r.delivery_queue().map(|(id, _)| id).collect();
    assert_eq!(held, ids, "both wait for its beat");
    r.heard.heard(dst, r.home, now);
    r.forwarding.feed_due = true;
    let mut delivered = Vec::new();
    for _ in 0..2 {
        let sent = until_sent(&mut r, &mut now, Vec::new());
        let Some(d) = sent
            .iter()
            .find_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) if d.dst_hop == dst => Some(d.msg_id()),
                _ => None,
            })
        else {
            panic!("no DATA to the node");
        };
        let ack = crate::wire::Ack {
            msg_id: d.wire(),
            from: dst,
            to: r.id(),
            outcome: Outcome::Taken,
        };
        let traces = hear_traces(&mut r, &mut now, &Packet::Ack(ack));
        delivered.extend(traces.iter().filter_map(|t| match t {
            Trace::Delivered { msg_id, node, .. } if *node == dst => Some(*msg_id),
            _ => None,
        }));
    }
    delivered.sort();
    let mut want = ids;
    want.sort();
    assert_eq!(delivered, want);
    assert_eq!(r.delivery.len(), 0);
}

/// The application's message that shares the ID of one the relay has a
/// record of, marked arrived, is its own: taken and sent, not given back
/// for no way (spec "Sending").
#[test]
fn an_own_message_sharing_the_id_of_a_record_is_sent() {
    use crate::event::AppEvent;
    let (pos, dst, pair) = sharing_an_id();
    let (mut r, mut now, _) = handing_the_first(dst, pos);
    let first = MsgId::of(pos, dst, &pair[0]);
    let ack = crate::wire::Ack {
        msg_id: first.wire(),
        from: dst,
        to: r.id(),
        outcome: Outcome::Taken,
    };
    hear(&mut r, &mut now, &Packet::Ack(ack));
    assert!(r.records.get(first).unwrap().done());
    let mut given_back = false;
    let mut on = |a: Action| {
        if matches!(a, Action::App(AppEvent::GivenBack { .. })) {
            given_back = true;
        }
    };
    let mut pending = Vec::new();
    while !r.accepts_send(now) {
        now += Duration::from_millis(100);
        r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
        assert!(
            now < Instant::ZERO + Duration::from_secs(600),
            "never ready"
        );
    }
    let send = AppCommand::Send {
        notify: false,
        dst_pos: pos,
        dst_id: dst,
        payload: &pair[1],
        tag: 1,
    };
    r.handle(Event::App(send), now, &mut |a| match a {
        Action::App(_) => on(a),
        a => pending.push(a),
    });
    assert!(!given_back, "given back");
    let sent = until_sent(&mut r, &mut now, pending);
    assert!(sent.iter().any(|(_, f)| matches!(
        Packet::decode(f.payload()),
        Ok(Packet::Data(d)) if d.dst_hop == dst && d.payload == pair[1]
    )));
}

/// A DATA of the second of two messages sharing the ID, at a relay whose
/// record of the first, handed on and not arrived, would answer it seen
/// (spec "Receiving DATA", case 6): it is a new message, taken.
#[test]
fn a_data_sharing_the_id_of_one_handed_on_is_taken() {
    let (pos, dst, pair) = sharing_an_id();
    let next = name(5);
    let next_pos = Position {
        lat: pos.lat + 10_000,
        ..pos
    };
    let (mut r, mut now, _) = handing_the_first(next, next_pos);
    let first = MsgId::of(pos, dst, &pair[0]);
    let ack = crate::wire::Ack {
        msg_id: first.wire(),
        from: next,
        to: r.id(),
        outcome: Outcome::Taken,
    };
    hear(&mut r, &mut now, &Packet::Ack(ack));
    assert!(!r.records.get(first).unwrap().done() && r.queue.is_empty());
    // The first again from another neighbour is answered seen.
    let copy = data_for(&r, name(9), (pos, dst), &pair[0]);
    let seen = |sent: &[(Instant, Frame)]| {
        sent.iter()
            .any(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Ack(a)) if a.outcome == Outcome::Seen))
    };
    let sent = hear(&mut r, &mut now, &Packet::Data(copy));
    assert!(seen(&sent), "the first's copy is seen");
    let second = data_for(&r, name(9), (pos, dst), &pair[1]);
    let sent = hear(&mut r, &mut now, &Packet::Data(second));
    assert!(
        !seen(&sent) && takes(&sent).len() == 1,
        "the second is taken"
    );
    assert!(r.records.get(second.msg_id()).is_some());
}

/// A sleepy node that does not sweep keeps its floors by its heartbeats'
/// checks, but a check whose detection saw a preamble gives no reading:
/// one under a preamble leaves a channel unread, and the next, clear,
/// gives its first reading (spec "Busy estimate").
#[test]
fn a_check_under_a_preamble_gives_no_reading() {
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    drive_from(
        &mut r,
        &mut now,
        Instant::ZERO + Duration::from_secs(60),
        pending,
    );
    assert!(!r.sweeping());
    *r.radio.busy_mut() = BusyEstimator::from_config(&config);
    // Until its next heartbeat's check, answered `(preamble, dbm)`; what
    // the node asks for after it waits in `pending`.
    let mut pending: Vec<Action> = Vec::new();
    let mut check = |r: &mut Node, now: &mut Instant, preamble: bool, dbm: i16| -> Channel {
        loop {
            let event = match pending.pop() {
                Some(Action::Lbt(channel)) => {
                    let done = Event::LbtDone {
                        channel,
                        busy: preamble,
                        dbm,
                    };
                    r.handle(done, *now, &mut |a| pending.push(a));
                    return channel;
                }
                Some(Action::Rssi(channel)) => Event::RssiSample { channel, dbm: -130 },
                Some(Action::Transmit(f)) => {
                    *now += mac::airtime(&f);
                    Event::TxDone
                }
                Some(_) => continue,
                None => {
                    *now = (*now).max(r.next_wakeup().expect("a wakeup"));
                    Event::Wakeup
                }
            };
            r.handle(event, *now, &mut |a| pending.push(a));
        }
    };
    let c = check(&mut r, &mut now, true, -60);
    assert_eq!(r.radio.busy().threshold_dbm(c), None);
    let c = check(&mut r, &mut now, false, -92);
    let over = i16::from(crate::tables::busy::BUSY_THRESHOLD_DB);
    assert_eq!(r.radio.busy().threshold_dbm(c), Some(-92 + over));
    // Checks under a preamble on the channels in turn: none gains a reading.
    let mut checked = std::collections::HashSet::new();
    for _ in 0..20 {
        checked.insert(check(&mut r, &mut now, true, -60));
    }
    assert!(checked.len() > 1, "{checked:?}");
    let read: Vec<_> = Channel::all()
        .filter(|&c| r.radio.busy().threshold_dbm(c).is_some())
        .collect();
    assert_eq!(read, [c]);
}

/// A relay with no place, unplugged, turns sleepy at once (spec
/// "Plugged in and unplugged"); held to relay by a person, it is a relay
/// on battery with no place, which past its GPS's hour rests its GPS as
/// any relay does, and asks for no wakeup already due: it runs no sleepy
/// node's search, which would take what its GPS keeps (node.md "A relay's
/// GPS").
#[test]
fn a_relay_without_a_place_rests_its_gps_after_its_hour() {
    let config = Config {
        node: NodeFacts {
            placed: false,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let after_power = config.numbers.gps_after_power;
    let mut r = Node::new(config, 1);
    let mut now = Instant::ZERO;
    let mut pending = Vec::new();
    let mut keep = |a: Action| {
        if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
            pending.push(a);
        }
    };
    r.handle(Event::Wakeup, now, &mut keep);
    let power = Event::Platform(Platform::Power { external: true });
    r.handle(power, now, &mut keep);
    drive_from(
        &mut r,
        &mut now,
        Instant::ZERO + Duration::from_secs(600),
        pending,
    );
    let unplugged = now;
    let mut pending = Vec::new();
    let power = Event::Platform(Platform::Power { external: false });
    let mut traces = Vec::new();
    r.handle(power, now, &mut |a| match a {
        Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
        Action::Trace(t) => traces.push(t),
        _ => {}
    });
    assert!(r.sleepy() && traces.contains(&Trace::UnplacedOnBattery));
    r.handle(Event::Platform(Platform::ForceRole), now, &mut |a| {
        if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
            pending.push(a);
        }
    });
    assert!(!r.sleepy() && !r.leaving() && !r.motion.placed());
    assert!(r.unplugged().is_some());
    // Its own wakeups, each checked as its driver checks them, until a
    // while past the hour; one radio action at a time, completed at once.
    let end = unplugged + after_power + Duration::from_secs(600);
    while now < end {
        let event = match pending.pop() {
            Some(Action::Lbt(channel)) => Event::LbtDone {
                channel,
                busy: false,
                dbm: -130,
            },
            Some(Action::Rssi(channel)) => Event::RssiSample { channel, dbm: -130 },
            Some(Action::Transmit(f)) => {
                now += mac::airtime(&f);
                Event::TxDone
            }
            _ => {
                now = now.max(r.next_wakeup().expect("a relay wakes"));
                Event::Wakeup
            }
        };
        // `handle` asserts that it leaves no wakeup due.
        r.handle(event, now, &mut |a| {
            if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
                pending.push(a);
            }
        });
    }
    assert!(r.after_power_over());
    assert!(!r.gps_tracks());
}

/// A message taken is kept (spec "The ACK"): a bucket spent while the ACK
/// was on its way does not end it.
#[test]
fn a_bucket_spent_under_the_ack_does_not_end_the_message() {
    use crate::event::AppEvent;
    use crate::wire::Data;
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
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(4));
    let d = Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(1),
        dst_pos: r.config.node.position,
        dst_id: r.id(),
        hops: 1,
        payload: b"for me",
    };
    let f = mac::frame(&Packet::Data(d), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let mut pending = Vec::new();
    r.handle(
        Event::Received {
            channel: Channel::new(3).unwrap(),
            rssi_dbm: -80,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        },
        now,
        &mut |a| match a {
            Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
            _ => {}
        },
    );
    assert!(r.taking().any(|m| m == d.msg_id()), "taken by the ACK");
    let spend = r.radio.budget().available(now) - Duration::from_millis(300);
    r.radio.budget_mut().record(spend, now);
    assert!(
        !r.affordable(Duration::ZERO, now),
        "under the reply reserve"
    );
    let mut got = Vec::new();
    let until = now + Duration::from_millis(200);
    drive_all(&mut r, &mut now, until, pending, &mut |_, a| got.push(a));
    assert!(
        got.iter().any(
            |a| matches!(a, Action::App(AppEvent::Message { msg_id, .. }) if *msg_id == d.msg_id())
        ),
        "{got:?}"
    );
}

/// A relay whose home moves listens on the new channel from the move
/// only: a neighbour's slot there that came before passes with no reading,
/// and no wakeup is left due (spec "Heartbeat"). Its two neighbours beat
/// on its home in the first rotation, and the channel after home is the
/// only quiet one, where both their slots came since.
#[test]
fn a_move_counts_no_slot_it_did_not_listen_to() {
    let mut r = Node::new(Config::default(), 1);
    let mut now = Instant::ZERO;
    let mut pending = Vec::new();
    let keep = |pending: &mut Vec<Action>, a: Action| {
        if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
            pending.push(a);
        }
    };
    r.handle(Event::Wakeup, now, &mut |a| keep(&mut pending, a));
    let power = Event::Platform(Platform::Power { external: true });
    r.handle(power, now, &mut |a| keep(&mut pending, a));
    let old = r.home;
    let quiet = Channel::new((old.index() + 1) % crate::radio::CHANNELS).expect("a channel");
    let mut beats = [Duration::from_secs(42), Duration::from_secs(58)].into_iter();
    let mut beat = beats.next();
    let mut busy = false;
    let mut before = Vec::new();
    loop {
        if pending.is_empty() && beat.is_some_and(|b| now >= Instant::ZERO + b) {
            let me = r.config.node.position;
            let hb = Heartbeat {
                sent: 0,
                role: HeartbeatRole::Relay,
                carried: false,
                home: r.home,
                formats: crate::wire::Formats::OURS,
                map_point: false,
                ping: false,
                timing: None,
                id: name(100 + before.len() as u32),
                short: Position {
                    lat: me.lat + 10_000,
                    ..me
                }
                .short(),
                section: None,
            };
            hear(&mut r, &mut now, &Packet::Heartbeat(hb));
            before.push((hb.id, now));
            beat = beats.next();
            continue;
        }
        let event = match pending.pop() {
            Some(Action::Lbt(channel)) => Event::LbtDone {
                channel,
                busy: false,
                dbm: -130,
            },
            // Every other channel busy half the time.
            Some(Action::Rssi(channel)) => {
                busy = !busy;
                let dbm = if busy && channel != quiet { -60 } else { -130 };
                Event::RssiSample { channel, dbm }
            }
            Some(Action::Transmit(f)) => {
                now += mac::airtime(&f);
                Event::TxDone
            }
            _ => {
                now = now.max(r.next_wakeup().expect("a relay wakes"));
                Event::Wakeup
            }
        };
        let rssi: Vec<f32> = r.neighbours.iter().map(|n| n.rssi).collect();
        // `handle` asserts that it leaves no wakeup due.
        r.handle(event, now, &mut |a| keep(&mut pending, a));
        if r.home != old {
            assert_eq!(r.home, quiet);
            assert!(r.neighbours.iter().all(|n| n.slotted()));
            // Each neighbour's latest slot on the new home came after it
            // was heard and before the move.
            for (id, heard) in &before {
                let n = r.neighbours.iter().find(|n| n.id == *id).unwrap();
                let interval = crate::node::heartbeat_interval(n.id, &r.config);
                let rotation = interval.mul(u64::from(crate::radio::CHANNELS));
                let mut slot = crate::tables::neighbours::Neighbours::next_beat(n, interval, quiet);
                while slot >= now {
                    slot = slot - rotation;
                }
                assert!(
                    slot > *heard,
                    "{id:?}: no slot on {quiet:?} since {heard:?}"
                );
            }
            // The next event, which counts the slots missed.
            let event = match pending.pop() {
                Some(Action::Rssi(channel)) => Event::RssiSample { channel, dbm: -130 },
                Some(Action::Lbt(channel)) => Event::LbtDone {
                    channel,
                    busy: false,
                    dbm: -130,
                },
                a => panic!("a radio action under way, not {a:?}"),
            };
            r.handle(event, now, &mut |a| keep(&mut pending, a));
            let after: Vec<f32> = r.neighbours.iter().map(|n| n.rssi).collect();
            assert_eq!(after, rssi, "no slot on {quiet:?} was listened to");
            break;
        }
        assert!(now < Instant::ZERO + Duration::from_secs(400), "no move");
    }
    assert_eq!(before.len(), 2);
}

/// A sleepy node that turns relay listens from then only: a neighbour's
/// slot it slept through, receiving duty-cycled, passes with no reading
/// (spec "Heartbeat").
#[test]
fn a_node_turned_relay_counts_no_slot_it_slept_through() {
    let mut r = Node::new(Config::default(), 1);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    // Past its first rotations: anchorless, receiving duty-cycled.
    let booted = Instant::ZERO + Duration::from_secs(600);
    drive_from(&mut r, &mut now, booted, pending);
    now = now.max(booted);
    assert!(r.sleepy() && r.stage == Stage::Running);
    let me = r.config.node.position;
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: name(100),
        short: Position {
            lat: me.lat + 10_000,
            ..me
        }
        .short(),
        section: None,
    };
    hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    let n = *r.neighbours.get(hb.id).expect("a neighbour");
    let (_, to) = r.slot_window(&n).expect("its slots are known");
    let past = to + Duration::from_millis(1);
    drive(&mut r, &mut now, past);
    now = now.max(past);
    let power = Event::Platform(Platform::Power { external: true });
    r.handle(power, now, &mut |_| {});
    assert!(!r.sleepy());
    r.handle(Event::Wakeup, now, &mut |_| {});
    let rssi = r.neighbours.get(hb.id).map(|n| n.rssi);
    assert_eq!(rssi, Some(n.rssi), "its slot came while the node slept");
}

/// A relay past its first rotation and its boot's burst, `before_slot`
/// ahead of its next slot at `now`.
fn before_a_slot(seed: u64, before_slot: Duration) -> (Node, Instant) {
    new_run();
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(30),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, seed);
    let mut now = Instant::ZERO;
    let booted = Instant::ZERO + Duration::from_secs(60);
    drive(&mut r, &mut now, booted);
    now = now.max(booted);
    assert_eq!(r.stage, Stage::Running);
    let mut slot = r.heartbeat_ready_at().expect("its slots");
    while slot < now + before_slot {
        let past = slot + Duration::from_millis(100);
        drive(&mut r, &mut now, past);
        now = now.max(past);
        slot = r.heartbeat_ready_at().expect("its slots");
    }
    let at = slot - before_slot;
    drive(&mut r, &mut now, at);
    (r, now.max(at))
}

/// Make `r`'s home louder than every other channel and a move of it due
/// at `now`; its home, which it leaves (spec "Channel moves").
fn make_move_due(r: &mut Node, now: Instant) -> Channel {
    let old = r.home();
    for _ in 0..8 {
        r.radio.busy_mut().sample(old, -60, now);
    }
    assert!(r.excess());
    r.radio
        .sweep
        .move_rule(true, Duration::ZERO, || Duration::ZERO, now);
    old
}

/// [`before_a_slot`], with a move due at `now`.
fn due_to_move(seed: u64, before_slot: Duration) -> (Node, Instant, Channel) {
    let (mut r, now) = before_a_slot(seed, before_slot);
    let old = make_move_due(&mut r, now);
    (r, now, old)
}

/// Queue a message for a relay far north, which `r` hands to the relay it
/// hears now, at home on `home`; that relay's ID.
fn queue_forward(r: &mut Node, now: &mut Instant, home: Channel) -> NodeId {
    use crate::tables::records::Record;
    use crate::tables::send_queue::Outgoing;
    use crate::wire::Data;
    let me = r.config.node.position;
    let p = Position {
        lat: me.lat + 10_000,
        ..me
    };
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: Some(0),
        id: id_of(p),
        short: p.short(),
        section: None,
    };
    hear(r, now, &Packet::Heartbeat(hb));
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: name(0),
        src_hop: r.id(),
        dst_pos: Position {
            lat: me.lat + 100_000,
            ..me
        },
        dst_id: NOBODY,
        hops: 2,
        payload: b"move",
    };
    let at = r.record_place().unwrap();
    let parent = Some((name(7), Channel::new(6).unwrap()));
    r.records
        .put(at, Record::new(data.msg_id(), parent, (1, 0), *now));
    let out = Outgoing::of(&data, r.home, MIN_PREAMBLE_SYMBOLS, Kind::Forward);
    r.queue.push(out).unwrap();
    id_of(p)
}

/// The heartbeats a move from `old` sent in `sent`: those that name
/// another home and are neither a burst's nor the slot heartbeat itself,
/// one that became the slot's among them.
fn told(sent: &[(Instant, Frame)], old: Channel) -> Vec<(Instant, Frame, Heartbeat)> {
    heartbeats_in(sent)
        .into_iter()
        .filter(|(t, _, hb)| {
            hb.home != old && !hb.ping && slot_heartbeat_at(hb.id, *t) != Some(false)
        })
        .collect()
}

/// The timing of a slot heartbeat handed to the radio `lag` after its
/// slot: none if it starts less than a unit after it (spec "Heartbeat",
/// slots).
fn timing_of(lag: Duration) -> Option<u16> {
    use crate::wire::TIMING_UNIT;
    let late = lag + crate::radio::TX_START;
    (late >= TIMING_UNIT).then(|| (late.as_micros() / TIMING_UNIT.as_micros()) as u16)
}

/// The slot heartbeats in `sent`, one that another heartbeat became among
/// them.
fn slot_heartbeats_in(sent: &[(Instant, Frame)]) -> Vec<(Instant, Frame, Heartbeat)> {
    heartbeats_in(sent)
        .into_iter()
        .filter(|(t, _, hb)| slot_heartbeat_at(hb.id, *t).is_some())
        .collect()
}

/// A move's heartbeats are one on each channel in turn from the old one
/// but `skipped`, the new home's too, each naming the new home, with the
/// shortest preamble and its timing, and no update's section unless it
/// became the slot heartbeat (spec "Channel moves", "Heartbeat").
fn assert_told(
    tells: &[(Instant, Frame, Heartbeat)],
    old: Channel,
    new: Channel,
    skipped: Option<Channel>,
) {
    let channels: Vec<u8> = (0..crate::radio::CHANNELS)
        .map(|k| (old.index() + k) % crate::radio::CHANNELS)
        .filter(|&c| skipped.is_none_or(|s| s.index() != c))
        .collect();
    let got: Vec<u8> = tells.iter().map(|(_, f, _)| f.channel.index()).collect();
    assert_eq!(got, channels);
    for (t, f, hb) in tells {
        assert_eq!(hb.home, new);
        let slot = slot_heartbeat_at(hb.id, *t) == Some(true);
        assert!(
            !hb.sleepy() && !hb.ping && (slot || hb.timing.is_some()),
            "{hb:?}"
        );
        assert!(slot || hb.section.is_none(), "{hb:?}");
        assert_eq!(f.preamble_symbols, MIN_PREAMBLE_SYMBOLS);
    }
}

/// Drive `r` as [`drive_band`] does; the frames it sent.
fn sent_on_band(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    pending: Vec<Action>,
    taken: &dyn Fn(Channel) -> bool,
) -> Vec<(Instant, Frame)> {
    let mut sent = Vec::new();
    drive_band(r, now, until, pending, taken, &mut |t, a| {
        if let Action::Transmit(f) = a {
            sent.push((t, f));
        }
    });
    sent
}

/// Having moved, a relay sends a heartbeat on every channel, from the old
/// one round to the new home, one as soon as the one before has gone; its
/// slot, due meanwhile, goes before the rest, behind the one on the air,
/// and says how late it is (spec "Channel moves", "Heartbeat").
#[test]
fn a_move_is_told_on_every_channel_and_a_slot_goes_between() {
    let before_slot = Duration::from_millis(50);
    let (mut r, mut now, old) = due_to_move(3, before_slot);
    let slot = now + before_slot;
    let moved = now;
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let new = r.home();
    assert_ne!(new, old);
    let sent = drive_from(&mut r, &mut now, moved + Duration::from_secs(1), pending);
    let tells = told(&sent, old);
    assert_told(&tells, old, new, None);
    let hbs = heartbeats_in(&sent);
    let at = hbs
        .iter()
        .position(|(t, _, hb)| slot_heartbeat_at(hb.id, *t) == Some(false))
        .expect("the slot");
    assert!(at > 0 && at < hbs.len() - 1, "between: {hbs:?}");
    let lag = hbs[at].0.since(slot);
    assert!(
        hbs[at].0 >= slot && lag < Duration::from_millis(20),
        "{lag:?}"
    );
    assert_eq!(hbs[at].2.timing, timing_of(lag));
    let last = tells.last().unwrap().0;
    assert!(last.since(moved) < Duration::from_millis(300), "{hbs:?}");
}

/// A move's heartbeat on a channel busy at every check is skipped and not
/// sent again; the others go (spec "Channel moves", "Heartbeat").
#[test]
fn a_move_s_heartbeat_on_a_busy_channel_is_skipped_once() {
    let (mut r, mut now, old) = due_to_move(4, Duration::from_secs(4));
    let busy = old.next().next();
    let moved = now;
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let new = r.home();
    assert_ne!(new, busy, "the test needs another home");
    let mut sent = Vec::new();
    let mut skips = 0;
    drive_band(
        &mut r,
        &mut now,
        moved + Duration::from_secs(3),
        pending,
        &|c| c == busy,
        &mut |t, a| match a {
            Action::Transmit(f) => sent.push((t, f)),
            Action::Trace(Trace::HeartbeatSkipped { channel, slot, .. }) => {
                assert_eq!((channel, slot), (busy, false));
                skips += 1;
            }
            _ => {}
        },
    );
    assert_eq!(skips, 1);
    assert_told(&told(&sent, old), old, new, Some(busy));
}

/// A move is made whatever the bucket holds; each of its heartbeats waits
/// until the bucket keeps the reply reserve after it, with a wakeup for
/// then, and goes then (spec "Channel moves").
#[test]
fn a_move_s_heartbeat_waits_for_the_bucket() {
    use crate::tables::budget::REPLY_RESERVE;
    let (mut r, mut now, old) = due_to_move(5, Duration::from_secs(4));
    // A move's heartbeat carries its timing.
    let airtime = crate::tables::budget::HEARTBEAT_RESERVE;
    let need = REPLY_RESERVE + airtime;
    let spend = r.radio.budget().available(now) - need + Duration::from_millis(50);
    r.radio.budget_mut().record(spend, now);
    let allowed = r
        .radio
        .budget()
        .allowed_at(airtime, REPLY_RESERVE, now)
        .unwrap();
    assert!(allowed > now + Duration::from_millis(400), "{allowed:?}");
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let new = r.home();
    assert_ne!(new, old, "the move does not wait");
    let wake = r.next_wakeup().expect("a wakeup for its heartbeat");
    assert!(wake > now && wake <= allowed, "{wake:?}");
    let before = allowed - Duration::from_millis(1);
    let sent = drive_from(&mut r, &mut now, before, pending);
    assert!(sent.is_empty(), "{sent:?}");
    let sent = drive(&mut r, &mut now, allowed + Duration::from_secs(3));
    let tells = told(&sent, old);
    assert_told(&tells, old, new, None);
    assert_eq!(tells[0].0, allowed);
    // Each of the others waits for the refill of the one before.
    let spent = mac::airtime(&tells[0].1);
    let refill = crate::tables::budget::refill_time(spent);
    assert!(tells[1].0.since(tells[0].0) >= refill, "{tells:?}");
}

/// While a move's heartbeats go the relay begins no hand-over, though one
/// of them waits out a busy channel's backoff; one queued goes right after
/// the last (spec "Channel moves").
#[test]
fn no_hand_over_begins_until_a_move_is_told() {
    let (mut r, mut now) = before_a_slot(8, Duration::from_secs(4));
    let old = r.home();
    let to = queue_forward(
        &mut r,
        &mut now,
        Channel::new((old.index() + 6) % crate::radio::CHANNELS).unwrap(),
    );
    let old = make_move_due(&mut r, now);
    let busy = old.next();
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let until = now + Duration::from_secs(2);
    let sent = sent_on_band(&mut r, &mut now, until, pending, &|c| c == busy);
    let tells = told(&sent, old);
    assert_told(&tells, old, r.home(), Some(busy));
    let first = sent
        .iter()
        .find(
            |(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(d)) if d.dst_hop == to),
        )
        .expect("the hand-over")
        .0;
    let last = tells.last().unwrap();
    assert!(first >= last.0, "{first:?} before {:?}", last.0);
    let gap = first.since(last.0 + mac::airtime(&last.1));
    assert!(gap < Duration::from_millis(10), "{gap:?}");
}

/// A slot due while a move's heartbeats wait out a busy channel goes
/// within its lateness though a hand-over is queued: none begins between
/// them to hold it back (spec "Channel moves", "Heartbeat").
#[test]
fn a_slot_during_a_move_is_on_time_with_a_hand_over_queued() {
    let before_slot = Duration::from_millis(60);
    let (mut r, mut now) = before_a_slot(9, before_slot);
    let slot = now + before_slot;
    let old = r.home();
    queue_forward(
        &mut r,
        &mut now,
        Channel::new((old.index() + 6) % crate::radio::CHANNELS).unwrap(),
    );
    let old = make_move_due(&mut r, now);
    let busy = old.next();
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let until = now + Duration::from_secs(3);
    let sent = sent_on_band(&mut r, &mut now, until, pending, &|c| c == busy);
    let (at, _, hb) = slot_heartbeats_in(&sent)
        .into_iter()
        .next()
        .expect("the slot");
    let lag = at.since(slot);
    assert!(
        at >= slot && lag < crate::node::heartbeat_lag(&r.config),
        "{lag:?}"
    );
    assert_eq!(hb.timing, timing_of(lag));
    let data = |f: &Frame| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_)));
    assert!(sent.iter().all(|(t, f)| !data(f) || *t > at), "{sent:?}");
}

/// A burst asked for while a move's heartbeats go goes before the rest,
/// and the rest follow it (spec "Channel moves", "Heartbeat").
#[test]
fn a_burst_during_a_move_goes_before_the_rest() {
    let (mut r, mut now, old) = due_to_move(10, Duration::from_secs(4));
    // A busy channel holds the move's heartbeats in its backoff.
    let busy = old.next().next().next();
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let new = r.home();
    let until = now + Duration::from_millis(1);
    let mut sent = sent_on_band(&mut r, &mut now, until, pending, &|c| c == busy);
    assert_eq!(told(&sent, old).len(), 3);
    let mut pending = Vec::new();
    r.handle(Event::App(AppCommand::Scan), now, &mut |a| pending.push(a));
    assert!(r.bursting());
    let asked = now;
    let until = now + Duration::from_secs(3);
    sent.extend(sent_on_band(&mut r, &mut now, until, pending, &|c| {
        c == busy
    }));
    let tells = told(&sent, old);
    assert_told(&tells, old, new, Some(busy));
    let hbs = heartbeats_in(&sent);
    let pings: Vec<_> = hbs.iter().filter(|(_, _, hb)| hb.ping).collect();
    assert_eq!(pings.len(), 12, "but on the busy channel: {hbs:?}");
    let rest: Vec<_> = tells.iter().filter(|(t, _, _)| *t >= asked).collect();
    assert_eq!(rest.len(), 9);
    assert!(rest[0].0 > pings.last().unwrap().0, "{hbs:?}");
}

/// The move at the end of the first rotation is told on every channel
/// too (spec "Channel moves", "Channel at boot").
#[test]
fn the_first_rotation_s_move_is_told() {
    let config = Config {
        numbers: Numbers {
            boot_listen: Duration::from_secs(30),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 6);
    let mut now = Instant::ZERO;
    let early = Instant::ZERO + Duration::from_secs(10);
    drive(&mut r, &mut now, early);
    now = now.max(early);
    let old = r.home();
    for _ in 0..8 {
        r.radio.busy_mut().sample(old, -60, now);
    }
    let sent = drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(60));
    assert_eq!(r.stage, Stage::Running);
    let new = r.home();
    assert_ne!(new, old);
    assert_told(&told(&sent, old), old, new, None);
}

/// A relay with no place has sent no heartbeat, so it tells no move, nor
/// once it has a place (spec "Channel moves", "Position").
#[test]
fn a_relay_with_no_place_tells_no_move() {
    let config = Config {
        node: NodeFacts {
            placed: false,
            ..NodeFacts::DEFAULT
        },
        numbers: Numbers {
            boot_listen: Duration::from_secs(30),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 11);
    let mut now = Instant::ZERO;
    let early = Instant::ZERO + Duration::from_secs(10);
    drive(&mut r, &mut now, early);
    now = now.max(early);
    let old = r.home();
    for _ in 0..8 {
        r.radio.busy_mut().sample(old, -60, now);
    }
    let booted = Instant::ZERO + Duration::from_secs(60);
    let sent = drive(&mut r, &mut now, booted);
    now = now.max(booted);
    assert!(sent.is_empty());
    assert_ne!(r.home(), old, "it moved");
    let me = Position::from_degrees(50.45, 30.52);
    let mut pending = Vec::new();
    r.handle(
        Event::Platform(Platform::Fix { position: me }),
        now,
        &mut |a| pending.push(a),
    );
    let until = now + Duration::from_secs(60);
    let sent = drive_from(&mut r, &mut now, until, pending);
    let hbs = heartbeats_in(&sent);
    assert!(hbs.len() > 13, "it heartbeats: {hbs:?}");
    let home = r.home();
    let others = hbs
        .iter()
        .filter(|(_, f, hb)| !hb.ping && !hb.on_time_slot() && f.channel != home)
        .count();
    assert_eq!(others, 0, "{hbs:?}");
}

/// A relay that turns sleepy sends none of a move's heartbeats left to
/// go (spec "Channel moves"); as a sleepy node it beats.
#[test]
fn turning_sleepy_ends_a_move_s_heartbeats() {
    let (mut r, mut now, old) = due_to_move(7, Duration::from_secs(4));
    // A busy channel holds the move's heartbeats in its backoff.
    let busy = old.next().next().next();
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    assert_ne!(r.home(), old);
    let until = now + Duration::from_millis(1);
    let sent = sent_on_band(&mut r, &mut now, until, pending, &|c| c == busy);
    assert_eq!(told(&sent, old).len(), 3);
    let mut pending = Vec::new();
    r.handle(Event::Platform(Platform::ForceRole), now, &mut |a| {
        pending.push(a)
    });
    assert!(r.sleepy());
    let until = now + Duration::from_secs(2);
    let sent = sent_on_band(&mut r, &mut now, until, pending, &|c| c == busy);
    let hbs = heartbeats_in(&sent);
    assert!(hbs.iter().all(|(_, _, hb)| hb.sleepy()), "{hbs:?}");
    assert!(hbs.len() <= 2, "{hbs:?}");
}

/// A reply that takes the bucket below the reply reserve and a heartbeat
/// while a move's heartbeat waits out its backoff sends that heartbeat
/// back to wait for the bucket: it goes once the bucket allows, once, with
/// no skip counted (spec "Channel moves").
#[test]
fn a_move_s_heartbeat_waits_again_after_a_reply_spends_the_bucket() {
    use crate::tables::budget::REPLY_RESERVE;
    use crate::wire::Data;
    use core::cell::Cell;
    let (mut r, mut now, old) = due_to_move(12, Duration::from_secs(4));
    // A move's heartbeat carries its timing.
    let airtime = crate::tables::budget::HEARTBEAT_RESERVE;
    let need = REPLY_RESERVE + airtime;
    let spend = r.radio.budget().available(now) - need - Duration::from_millis(5);
    r.radio.budget_mut().record(spend, now);
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    assert_ne!(r.home(), old);
    // The first check of the old channel is busy: the heartbeat backs off.
    let first = Cell::new(true);
    let taken = |c: Channel| c == old && first.replace(false);
    let until = now;
    let sent = sent_on_band(&mut r, &mut now, until, pending, &taken);
    assert!(sent.is_empty() && !first.get(), "{sent:?}");
    // A DATA for it comes meanwhile; its ACK goes at once.
    let me = r.config.node.position;
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: r.id(),
        src_hop: name(40),
        dst_pos: Position {
            lat: me.lat + 100_000,
            ..me
        },
        dst_id: NOBODY,
        hops: 1,
        payload: b"spend",
    };
    let acks = hear(&mut r, &mut now, &Packet::Data(data));
    assert!(matches!(
        acks.as_slice(),
        [(_, f)] if matches!(Packet::decode(f.payload()), Ok(Packet::Ack(_)))
    ));
    let paid = r
        .radio
        .budget()
        .allowed_at(airtime, REPLY_RESERVE, now)
        .unwrap();
    assert!(paid > now + Duration::from_millis(50), "{paid:?}");
    let mut sent = Vec::new();
    let mut skips = 0;
    drive_band(
        &mut r,
        &mut now,
        paid + Duration::from_secs(3),
        Vec::new(),
        &|_| false,
        &mut |t, a| match a {
            Action::Transmit(f) => sent.push((t, f)),
            Action::Trace(Trace::HeartbeatSkipped { .. }) => skips += 1,
            _ => {}
        },
    );
    assert_eq!(skips, 0);
    let tells = told(&sent, old);
    assert_told(&tells, old, r.home(), None);
    assert_eq!(tells[0].0, paid);
}

/// A relay with no place that knows no position takes no message of its
/// application's (spec "Position", "Receiving DATA"); one that does is
/// in `watch.rs`, as it comes to know one only as a sleepy node.
#[test]
fn a_relay_that_knows_no_position_takes_no_message_of_its_application_s() {
    let config = Config {
        node: NodeFacts {
            placed: false,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 7);
    let mut now = Instant::ZERO;
    let booted = Instant::ZERO + Duration::from_secs(300);
    drive(&mut r, &mut now, booted);
    now = now.max(booted);
    assert!(!r.sleepy() && !r.placed() && !r.booting());
    hear_neighbour(&mut r, &mut now, name(70), false);
    assert!(!r.knows_position());
    assert!(!r.accepts_send(now));
}

/// A relay with no place asked by a neighbour answers with no address:
/// bit 0 of its flags clear and the address's bytes zero (spec "Neighbour
/// status").
#[test]
fn a_relay_with_no_place_answers_with_no_address() {
    use crate::wire::StatusFrame::{Ask, Tell};
    let config = Config {
        node: NodeFacts {
            placed: false,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 8);
    let mut now = Instant::ZERO;
    let booted = Instant::ZERO + Duration::from_secs(300);
    drive(&mut r, &mut now, booted);
    now = now.max(booted);
    hear_neighbour(&mut r, &mut now, name(70), false);
    let me = r.id();
    let mut sent = hear(
        &mut r,
        &mut now,
        &Packet::Status(Ask {
            to: me,
            from: name(70),
        }),
    );
    let later = now + Duration::from_secs(10);
    sent.extend(drive(&mut r, &mut now, later));
    let tells: Vec<_> = status_frames(&sent)
        .into_iter()
        .filter_map(|(_, _, f)| match f {
            Tell { to, status, .. } if to == name(70) => Some(status),
            _ => None,
        })
        .collect();
    assert_eq!(tells.len(), 1, "told once");
    assert_eq!(tells[0].address, None);
    let mut b = [0xAA; crate::wire::STATUS_LEN];
    crate::wire::encode_status(&tells[0], &mut b);
    assert_eq!(b[0] & 1, 0, "bit 0 of the flags");
    assert!(b[b.len() - 7..].iter().all(|&x| x == 0), "{b:?}");
}

/// An anchor whose bucket is empty when its sleepy node asks answers
/// once the bucket holds the answer, once (spec "Neighbour status",
/// "Beats").
#[test]
fn an_anchor_with_an_empty_bucket_answers_when_it_refills() {
    use crate::wire::StatusFrame::{Ask, Tell};
    let (mut r, mut now, _, s) = with_two_neighbours();
    let me = r.id();
    let spend = r.radio.budget().available(now);
    r.radio.budget_mut().record(spend, now);
    let asked = now;
    let mut sent = hear(&mut r, &mut now, &Packet::Status(Ask { to: me, from: s }));
    let soon = now + Duration::from_secs(1);
    sent.extend(drive(&mut r, &mut now, soon));
    let tells = |sent: &[(Instant, Frame)]| {
        sent.iter()
            .filter(|(_, f)| {
                matches!(
                    Packet::decode(f.payload()),
                    Ok(Packet::Status(Tell { to, .. })) if to == s
                )
            })
            .map(|&(t, _)| t)
            .collect::<Vec<_>>()
    };
    assert!(tells(&sent).is_empty(), "the bucket is empty");
    let later = now + Duration::from_secs(3600);
    sent.extend(drive(&mut r, &mut now, later));
    let told = tells(&sent);
    assert_eq!(told.len(), 1, "told once");
    assert!(told[0] > asked + Duration::from_secs(1));
}

/// A sleepy node with no place in anchorless mode knows no position and
/// takes no message of its application's, where one with a place takes
/// it (spec "Receiving DATA", "Sleepy nodes alone").
#[test]
fn an_anchorless_node_that_knows_no_position_takes_no_message() {
    for placed in [true, false] {
        let config = Config {
            node: NodeFacts {
                placed,
                ..NodeFacts::DEFAULT
            },
            ..Config::default()
        };
        let mut r = Node::new(config, 5);
        let pending = on_battery(&mut r);
        let mut now = Instant::ZERO;
        let t = Instant::ZERO + Duration::from_secs(1000);
        drive_from(&mut r, &mut now, t, pending);
        now = now.max(t);
        assert!(r.in_anchorless_mode());
        hear_neighbour(&mut r, &mut now, name(70), true);
        assert!(r.anchor().is_none());
        assert_eq!(r.knows_position(), placed);
        assert_eq!(r.accepts_send(now), placed, "placed {placed}");
    }
}

/// An anchor whose neighbour table is full answers a sleepy node it holds
/// only in its heard table, as it hears it beat: on the home channel it
/// has there, with the long preamble (spec "Neighbour status", "Beats").
#[test]
fn an_anchor_with_a_full_neighbour_table_answers_from_its_heard_table() {
    use crate::tables::neighbours::NEIGHBOURS;
    use crate::wire::StatusFrame::{Ask, Tell};
    let (mut r, mut now, _, _) = with_two_neighbours();
    for k in 0..NEIGHBOURS as u32 {
        hear_neighbour(&mut r, &mut now, name(1000 + k), false);
    }
    let me = r.id();
    let s = name(90);
    let home = Channel::new(7).unwrap();
    // S beats to it: a sleepy node's heartbeat on S's home channel.
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Sleepy,
        carried: false,
        home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: s,
        short: r.config.node.position.short(),
        section: None,
    };
    // Heard on that channel, as a beat is.
    let f = mac::frame(&Packet::Heartbeat(hb), home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    r.handle(event, now, &mut |_| {});
    assert!(r.neighbours.get(s).is_none(), "not a neighbour");
    assert!(r.heard.get(s).is_some(), "in the heard table");
    let sent = hear(&mut r, &mut now, &Packet::Status(Ask { to: me, from: s }));
    let told = Tell {
        to: s,
        from: me,
        status: r.status(now),
    };
    assert_eq!(
        status_frames(&sent),
        [(7, LONG_PREAMBLE_SYMBOLS, told)],
        "told once, on S's channel"
    );
    let later = now + Duration::from_secs(10);
    assert!(status_frames(&drive(&mut r, &mut now, later)).is_empty());
}
