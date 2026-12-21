//! Notices at one node (spec "Notices"): one held in the delivery queue
//! for a sleepy parent, as a return held there is (spec "Return to
//! parent"), and the not-there notice a flush begins.

use super::*;
use crate::event::{DropReason, Refused};
use crate::ids::MsgId;
use crate::node::relay::forward::Taking;
use crate::tables::delivery::{Queued, DELIVERY_QUEUE};
use crate::tables::records::Record;
use crate::wire::{Data, Notice, NoticeKind};

/// A relay whose record of message `of` has the sleepy node `s` as its
/// parent, which it hears beat and holds for, and nothing queued.
fn holding_for_parent() -> (Node, MsgId, NodeId, Instant) {
    let (mut r, of, s, _) = returning_to_sleepy(true, false);
    r.delivery.remove(of);
    r.queue.retain(|_, o| !o.kind.delivers());
    assert!(r.holds_for(s));
    (r, of, s, Instant::ZERO + Duration::from_secs(10))
}

/// Begin the notice of `kind` of `of` at `now`: its traces.
fn begin(r: &mut Node, of: MsgId, kind: NoticeKind, now: Instant) -> Vec<Trace> {
    let mut traces = Vec::new();
    r.begin_notice(of, kind, true, now, &mut |a| {
        if let Action::Trace(t) = a {
            traces.push(t)
        }
    });
    traces
}

/// The notices the delivery queue holds for `s`, by kind.
fn held(r: &Node, s: NodeId) -> Vec<NoticeKind> {
    let held = r.delivery.iter().filter(|q| q.node == s && q.for_parent());
    held.filter_map(Queued::notice).collect()
}

/// `r` hears `p` at `now` and runs a second on: the frames it sent and
/// its traces.
fn heard(r: &mut Node, now: &mut Instant, p: &Packet<'_>) -> (Vec<Frame>, Vec<Trace>) {
    let f = mac::frame(p, r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let (mut pending, mut traces, mut frames) = (Vec::new(), Vec::new(), Vec::new());
    r.handle(event, *now, &mut |a| match a {
        Action::Trace(t) => traces.push(t),
        a => pending.push(a),
    });
    let until = *now + Duration::from_secs(1);
    drive_all(r, now, until, pending, &mut |_, a| match a {
        Action::Transmit(f) => frames.push(f),
        Action::Trace(t) => traces.push(t),
        _ => {}
    });
    (frames, traces)
}

/// Fill the delivery queue with messages for another node.
fn fill(r: &mut Node, now: Instant) {
    let me = r.config.node.position;
    let mut k = 1000;
    while r.delivery.len() < DELIVERY_QUEUE {
        let q = Queued::new(
            MsgId::test(k),
            me,
            NodeId([3; 6]),
            &k.to_be_bytes(),
            false,
            now,
        );
        r.delivery.push(q.unwrap(), Default::default());
        k += 1;
    }
}

/// An arrived notice that comes where the not-there notice of its message
/// is held for a sleepy parent ends that one and takes its place, though
/// the queue is full (spec "Notices", The record).
#[test]
fn an_arrived_notice_ends_a_held_not_there_one_in_a_full_queue() {
    let (mut r, of, s, now) = holding_for_parent();
    begin(&mut r, of, NoticeKind::NotThere, now);
    assert_eq!(held(&r, s), [NoticeKind::NotThere]);
    fill(&mut r, now);
    assert!(r.delivery.is_full(Default::default()));
    let traces = begin(&mut r, of, NoticeKind::Arrived, now);
    assert!(traces.contains(&Trace::NoticeBegun {
        of,
        kind: NoticeKind::Arrived
    }));
    assert_eq!(held(&r, s), [NoticeKind::Arrived]);
    assert!(
        !traces.iter().any(|t| matches!(t, Trace::Dropped { .. })),
        "{traces:?}"
    );
}

/// A message for a node arriving at a full delivery queue takes the place
/// of a notice held for a sleepy parent, which is lost, nobody told
/// (spec "Delivery queue", "Notices").
#[test]
fn a_message_for_a_node_takes_a_held_notice_s_place() {
    let (mut r, of, s, mut now) = holding_for_parent();
    begin(&mut r, of, NoticeKind::NotThere, now);
    fill(&mut r, now);
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(1),
        dst_pos: r.config.node.position,
        dst_id: NodeId([3; 6]),
        hops: 2,
        payload: b"for a node",
    };
    let (_, traces) = heard(&mut r, &mut now, &Packet::Data(data));
    let id = data.msg_id();
    let notice = of.notice(NoticeKind::NotThere);
    assert!(r.delivery.iter().any(|q| q.msg_id == id), "queued");
    assert!(held(&r, s).is_empty(), "its place given");
    let evicted = Trace::Dropped {
        msg_id: notice,
        reason: DropReason::NoticeGavePlace,
    };
    assert!(traces.contains(&evicted), "{traces:?}");
}

/// A notice for a sleepy parent that finds the delivery queue full takes
/// the place of the oldest notice held there, which is lost, nobody told;
/// with none held there it is not begun (spec "Notices", Giving its
/// place; "Delivery queue").
#[test]
fn a_notice_takes_a_held_notice_s_place() {
    let (mut r, of, s, now) = holding_for_parent();
    begin(&mut r, of, NoticeKind::NotThere, now);
    fill(&mut r, now);
    let other = MsgId::test(77);
    let at = r.record_place().unwrap();
    let home = r.home;
    r.records
        .put(at, Record::new(other, Some((s, home)), (0, 0), now));
    let traces = begin(&mut r, other, NoticeKind::NotThere, now);
    let gave = Trace::Dropped {
        msg_id: of.notice(NoticeKind::NotThere),
        reason: DropReason::NoticeGavePlace,
    };
    assert!(traces.contains(&gave), "{traces:?}");
    assert_eq!(held(&r, s), [NoticeKind::NotThere]);
    assert!(r
        .delivery
        .iter()
        .any(|q| q.msg_id == other.notice(NoticeKind::NotThere)));
    // None held now but that one: a third is not begun.
    r.delivery.remove(other.notice(NoticeKind::NotThere));
    fill(&mut r, now);
    let third = MsgId::test(78);
    let at = r.record_place().unwrap();
    r.records
        .put(at, Record::new(third, Some((s, home)), (0, 0), now));
    let traces = begin(&mut r, third, NoticeKind::NotThere, now);
    assert!(traces.is_empty(), "{traces:?}");
}

/// A notice held for a sleepy parent is dropped by no age, but once its
/// parent leaves the heard table, nobody told (spec "Delivery queue").
#[test]
fn a_held_notice_is_dropped_when_its_parent_leaves_the_heard_table() {
    let (mut r, of, s, now) = holding_for_parent();
    begin(&mut r, of, NoticeKind::Arrived, now);
    let notice = of.notice(NoticeKind::Arrived);
    let last = r.heard.get(s).expect("heard").last_heard;
    let keep = crate::tables::heard::HeardParams::from_config(&r.config).keep;
    let mut now = now;
    let before = last + keep - Duration::from_secs(1);
    let traces = drive_traces(&mut r, &mut now, before, Vec::new());
    assert!(r.delivery.iter().any(|q| q.msg_id == notice), "kept");
    assert!(
        !traces.iter().any(|t| matches!(t, Trace::Dropped { .. })),
        "{traces:?}"
    );
    let gone = last + keep + Duration::from_secs(1);
    let traces = drive_traces(&mut r, &mut now, gone, Vec::new());
    assert!(r.heard.get(s).is_none());
    assert!(!r.holding().any(|m| m == notice));
    let dropped: Vec<_> = traces
        .iter()
        .filter(|t| matches!(t, Trace::Dropped { msg_id, .. } if *msg_id == notice))
        .collect();
    let unheard = Trace::Dropped {
        msg_id: notice,
        reason: DropReason::ReturnUnheard,
    };
    assert_eq!(dropped, [&unheard]);
}

/// A relay about to turn sleepy takes no more mail and has no place for
/// a notice to a sleepy parent: it refuses one (spec "Notices", Where one
/// begins and Taking one).
#[test]
fn a_leaving_relay_refuses_a_notice_for_a_sleepy_parent() {
    for leaving in [false, true] {
        let (mut r, of, s, mut now) = holding_for_parent();
        if leaving {
            r.mode = Mode::Relay(Power::Leaving(now), gps::Watch::NONE);
        }
        let n = Notice {
            kind: NoticeKind::Arrived,
            channel: Channel::new(5).unwrap(),
            dst_hop: r.id(),
            src_hop: name(1),
            of,
        };
        let (frames, traces) = heard(&mut r, &mut now, &Packet::Notice(n));
        let acks: Vec<_> = frames
            .iter()
            .filter_map(|f| match Packet::decode(f.payload()) {
                Ok(Packet::Ack(a)) => Some(a.outcome),
                _ => None,
            })
            .collect();
        assert_eq!(acks.len(), 1, "answered once: {acks:?}");
        let refused = matches!(acks[0], crate::wire::Outcome::Refused(_));
        assert_eq!(refused, leaving, "{acks:?}");
        let notice = of.notice(NoticeKind::Arrived);
        let why = Trace::Refused {
            msg_id: notice,
            reason: Refused::DeliveryFull,
        };
        assert_eq!(traces.contains(&why), leaving, "{traces:?}");
        assert_eq!(held(&r, s).is_empty(), leaving);
    }
}

/// A relay leaving drops a message for a node that has waited the
/// delivery TTL in its flush, as at any other time: here its flush's
/// hand-over, begun just before the age, ends unanswered after it. It
/// begins the not-there notice toward the message's parent, a relay,
/// before it turns sleepy (spec "Notices", Where one begins; "Delivery
/// queue"; "Sleepy nodes", Turning sleepy).
#[test]
fn a_message_aged_in_a_flush_brings_its_not_there_notice() {
    let (mut r, mut now, held) = holding_for(name(50));
    let mut notifying = held;
    notifying.notify = true;
    notifying.payload = b"notifies";
    hear(&mut r, &mut now, &Packet::Data(notifying));
    let id = notifying.msg_id();
    let queued = r
        .delivery
        .iter()
        .find(|q| q.msg_id == id)
        .map(|q| q.enqueued);
    let ages = queued.expect("queued") + r.config.numbers.delivery_ttl;
    r.delivery.remove(held.msg_id());
    now = ages - Duration::from_millis(100);
    r.mode = Mode::Relay(Power::Leaving(now), gps::Watch::NONE);
    r.forwarding.feed_due = true;
    let until = ages + Duration::from_secs(10);
    let mut traces = Vec::new();
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    drive_all(&mut r, &mut now, until, pending, &mut |t, a| {
        if let Action::Trace(x) = a {
            traces.push((t, x))
        }
    });
    let at = |want: &Trace| traces.iter().find(|(_, t)| t == want).map(|(at, _)| *at);
    let expired = at(&Trace::Dropped {
        msg_id: id,
        reason: DropReason::QueueExpired,
    });
    let begun = at(&Trace::NoticeBegun {
        of: id,
        kind: NoticeKind::NotThere,
    });
    let sleepy = at(&Trace::Role { sleepy: true });
    assert!(expired.is_some_and(|t| t >= ages), "{ages:?} {traces:?}");
    assert_eq!(begun, expired, "{traces:?}");
    assert!(sleepy.is_none_or(|t| t >= ages), "turned after: {traces:?}");
}

/// What two relays in reach of each other do next, in [`Pair::run`].
enum Next {
    Lbt(Channel),
    Rssi(Channel),
    TxDone,
    Rx(std::boxed::Box<Frame>),
}

/// Two relays that hear each other, run together: every frame one sends
/// reaches the other as it ends, every channel is quiet.
struct Pair {
    nodes: [Node; 2],
    now: Instant,
    queue: std::collections::BTreeMap<(Instant, u64), (usize, Next)>,
    seq: u64,
    traces: [Vec<(Instant, Trace)>; 2],
}

impl Pair {
    fn new() -> Pair {
        let config = |east: i32| {
            let mut c = Config {
                numbers: Numbers {
                    boot_listen: Duration::from_secs(1),
                    ..Numbers::DEFAULT
                },
                switches: Switches {
                    home_override: Channel::new(3),
                    ..Switches::DEFAULT
                },
                ..Config::default()
            };
            c.node.position.lon += east;
            c
        };
        Pair {
            nodes: [Node::new(config(0), 61), Node::new(config(3_000), 62)],
            now: Instant::ZERO,
            queue: Default::default(),
            seq: 0,
            traces: [Vec::new(), Vec::new()],
        }
    }

    fn at(&mut self, t: Instant, i: usize, next: Next) {
        self.seq += 1;
        self.queue.insert((t, self.seq), (i, next));
    }

    fn handle(&mut self, i: usize, event: Event<'_>) {
        let now = self.now;
        let mut out = Vec::new();
        self.nodes[i].handle(event, now, &mut |a| out.push(a));
        for a in out {
            match a {
                Action::Lbt(c) => self.at(now, i, Next::Lbt(c)),
                Action::Rssi(c) => self.at(now, i, Next::Rssi(c)),
                Action::Transmit(f) => {
                    let end = now + mac::airtime(&f);
                    self.at(end, i, Next::TxDone);
                    self.at(end, 1 - i, Next::Rx(std::boxed::Box::new(f)));
                }
                Action::Trace(t) => self.traces[i].push((now, t)),
                _ => {}
            }
        }
    }

    fn run(&mut self, until: Instant) {
        loop {
            let wake = (0..2)
                .filter_map(|i| self.nodes[i].next_wakeup().map(|t| (t.max(self.now), i)))
                .min();
            let next = self.queue.keys().next().copied();
            match (next, wake) {
                (Some((t, seq)), w) if w.is_none_or(|(tw, _)| t <= tw) && t <= until => {
                    let (i, n) = self.queue.remove(&(t, seq)).unwrap();
                    self.now = t;
                    let home = self.nodes[i].home;
                    let event = match n {
                        Next::Lbt(channel) => Event::LbtDone {
                            channel,
                            busy: false,
                            dbm: -130,
                        },
                        Next::Rssi(channel) => Event::RssiSample { channel, dbm: -130 },
                        Next::TxDone => Event::TxDone,
                        Next::Rx(f) => {
                            let bytes = f.bytes;
                            let len = f.len as usize;
                            let event = Event::Received {
                                channel: home,
                                rssi_dbm: -80,
                                snr_db: 10,
                                bytes: &bytes[..len],
                            };
                            self.handle(i, event);
                            continue;
                        }
                    };
                    self.handle(i, event);
                }
                (_, Some((t, i))) if t <= until => {
                    self.now = t;
                    self.handle(i, Event::Wakeup);
                }
                _ => return,
            }
        }
    }

    fn count(&self, i: usize, f: impl Fn(&Trace) -> bool) -> usize {
        self.traces[i].iter().filter(|(_, t)| f(t)).count()
    }
}

/// Two relays, each the other's parent for different messages, each with
/// its regular room full of notices for the other: each takes the other's
/// notices, each in the place of its own oldest, which is lost, and the
/// rooms drain. Before a notice gave its place, each refused the other's
/// for want of room for as long as both stood, and a message that had
/// travelled no hop found no place at either (the reviewer's case,
/// 2026-12-19; spec "Notices", Giving its place).
#[test]
fn two_relays_full_of_notices_for_each_other_drain() {
    use crate::tables::budget::ACK_AIRTIME;
    use crate::tables::send_queue::{Kind, Message, Outgoing, SEND_QUEUE};
    let mut p = Pair::new();
    p.run(Instant::ZERO + Duration::from_secs(900));
    let ids = [p.nodes[0].id(), p.nodes[1].id()];
    for i in 0..2 {
        assert!(p.nodes[i].neighbours.get(ids[1 - i]).is_some(), "{i} hears");
    }
    let third = name(77);
    let now = p.now;
    for i in 0..2 {
        let (me, other) = (i, 1 - i);
        let mut k = 0;
        while p.nodes[me].queue.regular() < SEND_QUEUE {
            let of = MsgId::test(1000 * (me as u32 + 1) + k);
            k += 1;
            let home = p.nodes[me].home;
            let mut mine = Record::new(of, Some((ids[other], home)), (3, 0), now);
            mine.set_notice(NoticeKind::NotThere);
            let at = p.nodes[me].record_place().unwrap();
            p.nodes[me].records.put(at, mine);
            let theirs = Record::new(of, Some((third, home)), (2, 0), now);
            let at = p.nodes[other].record_place().unwrap();
            p.nodes[other].records.put(at, theirs);
            let r = &mut p.nodes[me];
            let out = Outgoing::new(
                Message::notice_of(of, NoticeKind::NotThere),
                0,
                NodeId::NONE,
                r.home,
                r.forward_preamble(),
                Kind::Forward,
            );
            assert!(r.push_forward(out, 0, now, &mut |_| {}));
        }
        p.nodes[me].forwarding.feed_due = true;
    }
    let hour = Duration::from_secs(3600);
    p.run(now + hour);
    let full = |t: &Trace| {
        matches!(
            t,
            Trace::Refused {
                reason: Refused::SendQueueFull,
                ..
            }
        )
    };
    let passed = |t: &Trace| matches!(t, Trace::NoticePassed { .. });
    let gave = |t: &Trace| {
        matches!(
            t,
            Trace::Dropped {
                reason: DropReason::NoticeGavePlace,
                ..
            }
        )
    };
    for i in 0..2 {
        let r = &p.nodes[i];
        let air = crate::radio::time_on_air(40, MIN_PREAMBLE_SYMBOLS);
        let fresh = r.admit(air, Taking::Offered(ACK_AIRTIME), 0, false, p.now);
        assert_eq!(fresh, Ok(0), "{i}: no hop travelled");
        assert_eq!(p.count(i, full), 0, "{i} refused for room");
        assert!(p.count(i, passed) > 0, "{i} passed");
        assert!(
            !r.queue.iter().any(|o| o.message.notice().is_some()),
            "{i} drained"
        );
    }
    // A notice taken found the room full.
    assert!(p.count(0, gave) + p.count(1, gave) > 0, "places given");
}

/// A relay with a live relay neighbour, the parent of its record of
/// message `of`, whose regular room is full with exactly one notice of
/// `of` in it, the oldest, nothing in flight; and a DATA with no hop
/// travelled, which no hop place takes, for it to send on.
fn one_notice_in_a_full_room() -> (Node, Instant, MsgId, Data<'static>) {
    use crate::tables::send_queue::{Kind, Message, Outgoing, SEND_QUEUE};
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
    let parent = name(4);
    hear_neighbour(&mut r, &mut now, parent, false);
    // The packets that fill the room go south, to another neighbour, so
    // that the gate toward the parent stays open.
    let me = r.config.node.position;
    let south = |d: i32| Position {
        lat: me.lat - d,
        ..me
    };
    let hb = crate::wire::Heartbeat {
        sent: 0,
        role: crate::wire::HeartbeatRole::Relay,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: Some(0),
        id: name(5),
        short: south(10_000).short(),
        section: None,
    };
    hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    let of = MsgId::test(1);
    let at = r.record_place().unwrap();
    let home = r.home;
    r.records
        .put(at, Record::new(of, Some((parent, home)), (1, 0), now));
    begin(&mut r, of, NoticeKind::Arrived, now);
    let mut k = 10u8;
    while r.queue.regular() < SEND_QUEUE {
        let m = Message::new(south(100_000), NodeId([3; 6]), &[k], false);
        let out = Outgoing::new(m, 1, NodeId::NONE, r.home, 8, Kind::Forward);
        let at = r.record_place().unwrap();
        r.records.put(
            at,
            Record::new(out.msg_id(), Some((parent, home)), (1, 0), now),
        );
        assert!(r.push_forward(out, 0, now, &mut |_| {}));
        k += 1;
    }
    assert!(r.handover_idle(), "nothing in flight");
    let far = Position {
        lat: me.lat + 100_000,
        ..me
    };
    let d = Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(9),
        dst_pos: far,
        dst_id: NodeId([7; 6]),
        hops: 0,
        payload: b"no hop place",
    };
    (r, now, of, d)
}

/// Whether `id` was dropped, by the traces.
fn dropped(traces: &[Trace], id: MsgId) -> Option<DropReason> {
    traces.iter().find_map(|t| match t {
        Trace::Dropped { msg_id, reason } if *msg_id == id => Some(*reason),
        _ => None,
    })
}

/// A packet taken into the place of the room's one notice is kept once its
/// ACK has gone, though the pass that owed the ACK went on to choose what to
/// send before sending it: the notice gave its place as the packet was
/// taken, so no hand-over of it began meanwhile (spec "Notices", Giving its
/// place; "The ACK").
#[test]
fn a_packet_taken_for_a_notice_s_place_is_kept_once_its_ack_has_gone() {
    let (mut r, mut now, of, d) = one_notice_in_a_full_room();
    let (frames, traces) = heard(&mut r, &mut now, &Packet::Data(d));
    let acks: Vec<_> = frames
        .iter()
        .filter_map(|f| match Packet::decode(f.payload()) {
            Ok(Packet::Ack(a)) if a.msg_id == d.msg_id().wire() => Some(a.outcome),
            _ => None,
        })
        .collect();
    assert_eq!(acks, [crate::wire::Outcome::Taken]);
    assert_eq!(dropped(&traces, d.msg_id()), None, "{traces:?}");
    assert!(r.holding().any(|m| m == d.msg_id()), "kept");
    let notice = of.notice(NoticeKind::Arrived);
    assert_eq!(
        dropped(&traces, notice),
        Some(DropReason::NoticeGavePlace),
        "{traces:?}"
    );
}

/// The place a notice gave for a packet taken is that packet's until its
/// ACK has gone: the application's message offered meanwhile finds the
/// room full, with no notice to give it a place, and is not taken; the
/// packet is kept (spec "Notices", Giving its place; "The ACK").
#[test]
fn a_place_given_for_a_packet_taken_is_not_taken_twice() {
    let (mut r, now, of, d) = one_notice_in_a_full_room();
    let mut traces = Vec::new();
    let mut pending = Vec::new();
    r.data(d, now, &mut |a| match a {
        Action::Trace(t) => traces.push(t),
        a => pending.push(a),
    });
    assert!(r.radio.replies.pending(), "owed");
    let send = AppCommand::Send {
        notify: false,
        dst_pos: d.dst_pos,
        dst_id: NodeId([8; 6]),
        payload: b"mine",
        tag: 1,
    };
    r.handle(Event::App(send), now, &mut |a| match a {
        Action::Trace(t) => traces.push(t),
        a => pending.push(a),
    });
    let mut now = now;
    let until = now + Duration::from_secs(1);
    drive_all(&mut r, &mut now, until, pending, &mut |_, a| {
        if let Action::Trace(t) = a {
            traces.push(t)
        }
    });
    assert_eq!(dropped(&traces, d.msg_id()), None, "{traces:?}");
    assert!(r.holding().any(|m| m == d.msg_id()), "kept");
    let mine = MsgId::of(d.dst_pos, NodeId([8; 6]), b"mine");
    assert!(!r.holding().any(|m| m == mine), "not taken: {traces:?}");
    let notice = of.notice(NoticeKind::Arrived);
    assert_eq!(dropped(&traces, notice), Some(DropReason::NoticeGavePlace));
}

/// A notice held for a sleepy parent, its delivery's copy in the regular
/// room of the send queue, gives no place there: it waits in the delivery
/// queue, and only a notice waiting in the regular room as one to send on
/// gives its place in that room (spec "Notices", Giving its place).
#[test]
fn a_held_notice_s_delivery_gives_no_place_in_the_regular_room() {
    use crate::tables::budget::ACK_AIRTIME;
    use crate::tables::send_queue::{Kind, Message, Outgoing, SEND_QUEUE};
    let (mut r, of, s, now) = holding_for_parent();
    begin(&mut r, of, NoticeKind::Arrived, now);
    assert_eq!(held(&r, s), [NoticeKind::Arrived]);
    let notice = of.notice(NoticeKind::Arrived);
    if !r.queue.iter().any(|o| o.msg_id() == notice) {
        let q = r.delivery.iter().find(|q| q.msg_id == notice).unwrap();
        let out = Outgoing::new(q.message(), 0, s, r.home, 8, Kind::Deliver);
        r.queue.push(out).unwrap();
    }
    let copy = r.queue.iter().find(|o| o.msg_id() == notice).unwrap();
    assert!(copy.kind.delivers() && copy.place == 0);
    let mut k = 10u8;
    while r.queue.regular() < SEND_QUEUE {
        let m = Message::new(Default::default(), NodeId([3; 6]), &[k], false);
        let out = Outgoing::new(m, 1, NodeId::NONE, r.home, 8, Kind::Forward);
        r.queue.push(Outgoing { place: 0, ..out }).unwrap();
        k += 1;
    }
    let air = crate::radio::time_on_air(40, MIN_PREAMBLE_SYMBOLS);
    let fresh = r.admit(air, Taking::Offered(ACK_AIRTIME), 0, false, now);
    assert_eq!(fresh, Err(Refused::SendQueueFull));
    let mut traces = Vec::new();
    r.give_notice_place(&mut |a| {
        if let Action::Trace(t) = a {
            traces.push(t)
        }
    });
    assert!(traces.is_empty(), "{traces:?}");
    assert!(
        r.queue.iter().any(|o| o.msg_id() == notice),
        "its copy stays"
    );
}

/// A message for a node taken for the place of the delivery queue's one
/// held notice is kept once its ACK has gone, though the pass that owed
/// the ACK began the notice's delivery to its parent, in its window,
/// before the ACK went (spec "Notices", Giving its place; "The ACK").
#[test]
fn a_message_taken_for_a_held_notice_s_place_is_kept_once_its_ack_has_gone() {
    let (mut r, of, s, mut now) = holding_for_parent();
    let beat = crate::wire::Heartbeat {
        sent: 0,
        role: crate::wire::HeartbeatRole::Sleepy,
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
    begin(&mut r, of, NoticeKind::NotThere, now);
    fill(&mut r, now);
    assert!(r.handover_idle(), "nothing in flight");
    let data = Data {
        notify: false,
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(1),
        dst_pos: r.config.node.position,
        dst_id: NodeId([3; 6]),
        hops: 2,
        payload: b"for a node",
    };
    let (frames, traces) = heard(&mut r, &mut now, &Packet::Data(data));
    let acks: Vec<_> = frames
        .iter()
        .filter_map(|f| match Packet::decode(f.payload()) {
            Ok(Packet::Ack(a)) if a.msg_id == data.msg_id().wire() => Some(a.outcome),
            _ => None,
        })
        .collect();
    assert_eq!(acks, [crate::wire::Outcome::Taken], "{traces:?}");
    assert_eq!(dropped(&traces, data.msg_id()), None, "{traces:?}");
    assert!(r.delivery.iter().any(|q| q.msg_id == data.msg_id()), "kept");
}

/// A notice for a sleepy parent taken for the place of the delivery
/// queue's one other held notice is kept once its ACK has gone, though the
/// pass that owed the ACK began that notice's delivery (spec "Notices",
/// Giving its place; "The ACK").
#[test]
fn a_notice_taken_for_a_held_notice_s_place_is_kept_once_its_ack_has_gone() {
    let (mut r, of, s, mut now) = holding_for_parent();
    let beat = crate::wire::Heartbeat {
        sent: 0,
        role: crate::wire::HeartbeatRole::Sleepy,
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
    begin(&mut r, of, NoticeKind::NotThere, now);
    fill(&mut r, now);
    let other = MsgId::test(77);
    let at = r.record_place().unwrap();
    let home = r.home;
    r.records
        .put(at, Record::new(other, Some((s, home)), (0, 0), now));
    assert!(r.handover_idle(), "nothing in flight");
    let n = Notice {
        kind: NoticeKind::NotThere,
        channel: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(1),
        of: other,
    };
    let (_, traces) = heard(&mut r, &mut now, &Packet::Notice(n));
    let id = other.notice(NoticeKind::NotThere);
    assert_eq!(dropped(&traces, id), None, "{traces:?}");
    assert!(r.delivery.iter().any(|q| q.msg_id == id), "held");
}

/// The notice frames `frames` holds: receiver and preamble.
fn notice_frames(frames: &[Frame]) -> Vec<(NodeId, u16)> {
    frames
        .iter()
        .filter_map(|f| match Packet::decode(f.payload()) {
            Ok(Packet::Notice(n)) => Some((n.dst_hop, f.preamble_symbols)),
            _ => None,
        })
        .collect()
}

/// Begin the arrived notice of `of` outside its parent's window, R's
/// bucket left holding a short frame but not a long one if `spent`, and
/// run `run` on: the frames sent.
fn notice_outside_the_window(
    r: &mut Node,
    of: MsgId,
    now: &mut Instant,
    spent: bool,
    run: Duration,
) -> Vec<Frame> {
    // A beat clears the miss of the return before, and its window ends.
    let s = r.heard.iter().next().map(|n| n.id).expect("its parent");
    beat_brings_notice(r, now, s);
    *now += Duration::from_secs(10);
    assert!(!r.listening(s, *now) && r.heard.get(s).is_some_and(|n| !n.missed()));
    if spent {
        let spend = r.radio.budget().available(*now) - Duration::from_millis(1_000);
        r.radio.budget_mut().record(spend, *now);
    }
    let mut pending = Vec::new();
    r.begin_notice(of, NoticeKind::Arrived, true, *now, &mut |a| {
        pending.push(a)
    });
    r.handle(Event::Wakeup, *now, &mut |a| pending.push(a));
    let until = *now + run;
    let mut frames = Vec::new();
    drive_all(r, now, until, pending, &mut |_, a| {
        if let Action::Transmit(f) = a {
            frames.push(f)
        }
    });
    frames
}

/// S's beat heard: the notice frames sent until the first.
fn beat_brings_notice(r: &mut Node, now: &mut Instant, s: NodeId) -> Vec<(NodeId, u16)> {
    let beat = crate::wire::Heartbeat {
        sent: 0,
        role: crate::wire::HeartbeatRole::Sleepy,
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
    let (frames, _) = heard(r, now, &Packet::Heartbeat(beat));
    notice_frames(&frames)
}

/// Whether `actions` say the arrived notice of `of` reached `s`.
fn passed(actions: &[Action], of: MsgId, s: NodeId) -> bool {
    actions.iter().any(|a| {
        matches!(
            a,
            Action::Trace(Trace::NoticePassed { of: o, to, sleepy: true, .. }) if *o == of && *to == s
        )
    })
}

/// A notice held for a sleepy parent goes outside its window at once
/// with the long preamble while the bucket spares the long frame, as a
/// message for that node does (spec "Notices", "Delivery").
#[test]
fn a_held_notice_goes_at_once_with_the_long_preamble() {
    let (mut r, of, s, mut now) = holding_for_parent();
    assert!(!r.listening(s, now));
    let frames = notice_outside_the_window(&mut r, of, &mut now, false, Duration::from_millis(100));
    assert_eq!(notice_frames(&frames), [(s, LONG_PREAMBLE_SYMBOLS)]);
    let id = of.notice(NoticeKind::Arrived);
    let actions = answered(&mut r, &mut now, id, s, false);
    assert!(passed(&actions, of, s), "{actions:?}");
    assert!(held(&r, s).is_empty());
}

/// With a bucket that does not spare the long frame, a held notice waits
/// for its parent's beat and goes in the window after it (spec "Notices",
/// "Delivery").
#[test]
fn a_held_notice_waits_for_the_beat_when_the_bucket_lacks() {
    let (mut r, of, s, mut now) = holding_for_parent();
    let frames = notice_outside_the_window(&mut r, of, &mut now, true, Duration::from_secs(10));
    assert!(
        notice_frames(&frames).is_empty(),
        "{:?}",
        notice_frames(&frames)
    );
    assert_eq!(held(&r, s), [NoticeKind::Arrived]);
    now += Duration::from_secs(60);
    let sent = beat_brings_notice(&mut r, &mut now, s);
    assert_eq!(sent.first(), Some(&(s, MIN_PREAMBLE_SYMBOLS)), "{sent:?}");
}

/// A held notice sent with the long preamble and unanswered marks its
/// parent out of reach: it waits for the next beat and goes in the window
/// after it (spec "Delivery").
#[test]
fn a_held_notice_unanswered_with_the_long_preamble_waits_for_the_beat() {
    let (mut r, of, s, mut now) = holding_for_parent();
    let frames = notice_outside_the_window(&mut r, of, &mut now, false, Duration::from_secs(10));
    let attempts = usize::from(r.config.numbers.hop_attempts);
    assert_eq!(
        notice_frames(&frames),
        std::vec![(s, LONG_PREAMBLE_SYMBOLS); attempts]
    );
    assert!(r.heard.get(s).is_some_and(|n| n.missed()));
    let later = now + Duration::from_secs(60);
    let quiet = drive(&mut r, &mut now, later);
    let quiet: Vec<Frame> = quiet.into_iter().map(|(_, f)| f).collect();
    assert!(notice_frames(&quiet).is_empty());
    let sent = beat_brings_notice(&mut r, &mut now, s);
    assert_eq!(sent.first(), Some(&(s, MIN_PREAMBLE_SYMBOLS)), "{sent:?}");
}
