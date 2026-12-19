//! Notices at one node (spec "Notices"): one held in the delivery queue
//! for a sleepy parent, as a return held there is (spec "Return to
//! parent"), and the not-there notice a flush begins.

use super::*;
use crate::event::{DropReason, Refused};
use crate::ids::MsgId;
use crate::tables::delivery::{Queued, DELIVERY_QUEUE};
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
        r.delivery.push(q.unwrap());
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
    assert!(r.delivery.is_full());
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
/// of a notice held for a sleepy parent, which is dropped, nobody told
/// (spec "Delivery queue").
#[test]
fn a_message_for_a_node_takes_a_held_notice_s_place() {
    let (mut r, of, s, mut now) = holding_for_parent();
    begin(&mut r, of, NoticeKind::NotThere, now);
    fill(&mut r, now);
    let data = Data {
        ask: false,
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
        reason: DropReason::ReturnEvicted,
    };
    assert!(traces.contains(&evicted), "{traces:?}");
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
            home: Channel::new(5).unwrap(),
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
    let mut asks = held;
    asks.ask = true;
    asks.payload = b"asks";
    hear(&mut r, &mut now, &Packet::Data(asks));
    let id = asks.msg_id();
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
