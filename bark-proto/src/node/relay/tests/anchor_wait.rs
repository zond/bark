//! The wait of a sleepy node's own message after its anchor left the
//! hand-over unanswered is for that anchor: taking another, or none, ends
//! it; the same anchor moved does not (spec "A sleepy node's own
//! message", unanswered).

use super::watch::secs;
use super::*;
use crate::ids::MsgId;
use crate::node::FADE_RETRY;
use crate::tables::send_queue::{Kind, Outgoing};
use crate::wire::HeartbeatRole;

const A: u32 = 61;
const B: u32 = 62;

/// A sleepy node anchored at A, past its choice. Its worst-case rotation
/// is then an hour, so that it does not listen for a silent anchor, and
/// leave it, within a test.
pub(super) fn anchored(seed: u64) -> (Node, Instant) {
    let config = Config {
        numbers: Numbers {
            boot_listen: secs(1),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, seed);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    drive_from(&mut r, &mut now, Instant::ZERO + secs(2), pending);
    hear_neighbour(&mut r, &mut now, name(A), false);
    let until = now + secs(5);
    drive(&mut r, &mut now, until);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(A)));
    r.config.numbers.boot_listen = secs(3600);
    (r, now)
}

/// The queued entry of `id`.
pub(super) fn entry(r: &Node, id: MsgId) -> Outgoing {
    *r.queue.iter().find(|o| o.msg_id() == id).expect("queued")
}

/// The node's own message, given by its application at `now`: its ID and
/// the actions the node asked for.
fn send_own(r: &mut Node, now: Instant) -> (MsgId, Vec<Action>) {
    let far = Position {
        lat: r.config.node.position.lat + 100_000,
        ..r.config.node.position
    };
    let payload = b"mine";
    let send = AppCommand::Send {
        notify: false,
        dst_pos: far,
        dst_id: NOBODY,
        payload,
        tag: 3,
    };
    let mut pending = Vec::new();
    r.handle(Event::App(send), now, &mut |a| pending.push(a));
    (MsgId::of(far, NOBODY, payload), pending)
}

/// The node's own message, handed to A, which does not answer, until it
/// waits for A; its ID.
pub(super) fn silenced(r: &mut Node, now: &mut Instant) -> MsgId {
    let (id, pending) = send_own(r, *now);
    let start = *now;
    let mut sent = drive_from(r, now, start, pending);
    while !entry(r, id).for_anchor {
        let until = *now + Duration::from_millis(100);
        sent.extend(drive(r, now, until));
        *now = (*now).max(until);
        assert!(*now < start + secs(30), "no wait for the anchor");
    }
    assert!(data_to(&sent)
        .iter()
        .all(|&(to, hops)| (to, hops) == (name(A), 0)));
    assert!(entry(r, id).not_before >= *now + FADE_RETRY - secs(1));
    id
}

/// The times of the DATA frames to `to` in `sent`.
fn datas(sent: &[(Instant, Frame)], to: NodeId) -> Vec<Instant> {
    sent.iter()
        .filter_map(|(t, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) if d.dst_hop == to => Some(*t),
            _ => None,
        })
        .collect()
}

/// `r` has heard the relay `id` at `now`, into its table only: the node
/// does not weigh it as an anchor of its own accord.
fn know(r: &mut Node, id: NodeId, now: Instant) {
    let me = r.config.node.position;
    let at = Position {
        lat: me.lat + 10_000,
        ..me
    };
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: Some(0),
        id,
        short: at.short(),
        section: None,
    };
    r.neighbours.heard(&hb, at, -80, &r.plane, now, r.hearer());
    // Its slot heartbeat, on time: every relay's heartbeat times its slots.
    let interval = crate::node::heartbeat_interval(id, &r.config);
    r.neighbours
        .slot_heard(id, r.home, now, Duration::ZERO, interval);
}

/// `r` takes the relay `id`, known, as its anchor at `now`; the
/// actions it asked for, woken after, as the core is after any event.
fn take(r: &mut Node, id: NodeId, now: Instant) -> Vec<Action> {
    let to = *r.neighbours.get(id).expect("heard");
    let mut pending = Vec::new();
    r.take_anchor(&to, now, &mut |a| pending.push(a));
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    pending
}

/// Another anchor taken: the message goes to it at once, after the beat
/// the node sends there, and an unanswered hand-over to it waits 60 s,
/// its first silence.
#[test]
fn another_anchor_ends_the_wait() {
    let (mut r, mut now) = anchored(21);
    let id = silenced(&mut r, &mut now);
    let old_end = entry(&r, id).not_before;
    now += secs(5);
    let taken = now;
    know(&mut r, name(B), now);
    let pending = take(&mut r, name(B), now);
    assert!(!entry(&r, id).for_anchor);
    let sent = drive_from(&mut r, &mut now, taken + secs(3), pending);
    let to_b = datas(&sent, name(B));
    assert!(!to_b.is_empty(), "handed to B at once");
    assert!(to_b[0] < taken + secs(3) && to_b[0] < old_end - secs(40));
    let beat = heartbeats_in(&sent).first().map(|&(t, _, _)| t);
    assert!(beat.is_some_and(|b| b < to_b[0]), "the beat first");
    assert!(datas(&sent, name(A)).is_empty());
    // B is silent too: its first silence waits 60 s from its last attempt.
    let mut sent = sent;
    while !entry(&r, id).for_anchor {
        let until = now + Duration::from_millis(100);
        sent.extend(drive(&mut r, &mut now, until));
        now = now.max(until);
    }
    let last = *datas(&sent, name(B)).last().unwrap();
    let until = last + FADE_RETRY + secs(5);
    let sent = drive(&mut r, &mut now, until);
    let again = datas(&sent, name(B));
    let first = again.first().copied();
    assert!(
        first.is_some_and(|t| t >= last + FADE_RETRY),
        "{again:?} after {last:?}"
    );
    assert!(datas(&sent, name(A)).is_empty());
}

/// The same anchor at a new position: the wait stands.
#[test]
fn the_same_anchor_moved_keeps_the_wait() {
    let (mut r, mut now) = anchored(22);
    let id = silenced(&mut r, &mut now);
    let end = entry(&r, id).not_before;
    let mut a = r.anchor_held().unwrap();
    a.position.lat += 1000;
    r.set_anchor(Some(a), now);
    assert_eq!(entry(&r, id).not_before, end);
    assert!(entry(&r, id).for_anchor);
    let sent = drive(&mut r, &mut now, end - secs(1));
    assert!(datas(&sent, name(A)).is_empty(), "not before its wait ends");
}

/// The anchor left for none: the wait ends and the message goes as a
/// relay sends it.
#[test]
fn no_anchor_ends_the_wait() {
    let (mut r, mut now) = anchored(23);
    let id = silenced(&mut r, &mut now);
    let old_end = entry(&r, id).not_before;
    now += secs(5);
    r.leave_anchor(crate::event::AnchorlessWhy::Listen, now, &mut |_| {});
    assert!(r.anchor().is_none());
    assert!(!entry(&r, id).for_anchor && entry(&r, id).not_before <= now);
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let left = now;
    let sent = drive_from(&mut r, &mut now, left + secs(3), pending);
    let data = data_to(&sent);
    assert!(!data.is_empty(), "sent at once");
    assert!(data.iter().all(|&(_, hops)| hops == 1), "as a relay sends");
    let first = sent
        .iter()
        .find(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .map(|(t, _)| *t);
    assert!(first.is_some_and(|t| t < old_end - secs(40)));
}

/// A new anchor that is banned holds the message until its ban ends.
#[test]
fn the_new_anchor_s_ban_holds_the_message() {
    let (mut r, mut now) = anchored(24);
    let id = silenced(&mut r, &mut now);
    now += secs(5);
    let ban = now + secs(20);
    know(&mut r, name(B), now);
    r.neighbours.refused(name(B), ban);
    let pending = take(&mut r, name(B), now);
    let sent = drive_from(&mut r, &mut now, ban + secs(5), pending);
    let to_b = datas(&sent, name(B));
    assert!(
        to_b.first().is_some_and(|&t| t >= ban),
        "{to_b:?} before {ban:?}"
    );
    assert!(to_b.first().is_some_and(|&t| t < ban + secs(5)));
    assert_eq!(entry(&r, id).kind, Kind::Forward);
}

/// A wait of another cause is not ended by an anchor taken: here the
/// told wait of a refusal, set by hand, which a relay's own message keeps
/// when the node turns sleepy and takes its first anchor.
#[test]
fn another_wait_stands() {
    let (mut r, mut now) = anchored(25);
    let id = silenced(&mut r, &mut now);
    let told = now + secs(600);
    for i in 0..r.queue.len() {
        if let Some(o) = r.queue.get_mut(i).filter(|o| o.msg_id() == id) {
            o.wait(told);
        }
    }
    know(&mut r, name(B), now);
    let pending = take(&mut r, name(B), now);
    assert_eq!(entry(&r, id).not_before, told);
    let until = now + secs(60);
    let sent = drive_from(&mut r, &mut now, until, pending);
    assert!(datas(&sent, name(B)).is_empty());
}

/// Another anchor taken while the hand-over to the old one is under way:
/// the old one's silence begins no wait, and the message goes to the new
/// anchor once that hand-over ends.
#[test]
fn an_anchor_left_during_the_hand_over_begins_no_wait() {
    let (mut r, mut now) = anchored(26);
    let (id, pending) = send_own(&mut r, now);
    let start = now;
    let mut sent = drive_from(&mut r, &mut now, start, pending);
    while datas(&sent, name(A)).is_empty() {
        let until = now + Duration::from_millis(10);
        sent.extend(drive(&mut r, &mut now, until));
        now = now.max(until);
        assert!(now < start + secs(10), "nothing sent");
    }
    assert!(entry(&r, id).in_flight());
    know(&mut r, name(B), now);
    let pending = take(&mut r, name(B), now);
    let taken = now;
    let sent = drive_from(&mut r, &mut now, taken + secs(10), pending);
    let to_a = datas(&sent, name(A));
    let to_b = datas(&sent, name(B));
    let (last_a, first_b) = (to_a.last().copied(), to_b.first().copied());
    assert!(
        first_b.is_some_and(|b| last_a.is_none_or(|a| b > a && b < a + secs(2))),
        "{to_a:?} then {to_b:?}"
    );
    // B's own silence then begins its wait.
    assert!(entry(&r, id).for_anchor && entry(&r, id).to == name(B));
}

/// Turned relay, the node has no anchor, and the wait for it ends.
#[test]
fn turned_relay_the_wait_ends() {
    let (mut r, mut now) = anchored(27);
    let id = silenced(&mut r, &mut now);
    now += secs(5);
    let power = Platform::Power { external: true };
    r.handle(Event::Platform(power), now, &mut |_| {});
    assert!(!r.sleepy());
    let o = entry(&r, id);
    assert!(!o.for_anchor && o.not_before <= now, "{o:?}");
}

/// The wait ends while a burst is due and its first heartbeat cannot go
/// yet, here behind a beat that waits for the bucket: the queue waits for
/// the burst, which begins no hand-over, and the core asks for no wakeup
/// it would not act on. The burst is then given up for the bucket, and
/// the message goes to B as the bucket allows.
#[test]
fn a_wait_ended_while_a_burst_is_due_waits_for_it() {
    let (mut r, mut now) = anchored(28);
    let id = silenced(&mut r, &mut now);
    let beat = r.heartbeat_ready_at().expect("its next beat");
    let until = beat - Duration::from_millis(1);
    drive(&mut r, &mut now, until);
    now = now.max(until);
    let spend = r.radio.budget().available(now);
    r.radio.budget_mut().record(spend, now);
    let mut deferred = false;
    drive_all(&mut r, &mut now, beat, Vec::new(), &mut |_, a| {
        deferred |= matches!(a, Action::Trace(Trace::HeartbeatDeferred { .. }))
    });
    assert!(deferred, "the beat waits for the bucket");
    // A burst due that the bucket cannot pay for. A send begins one only
    // in doubt of the anchor, which this node is not, and the app's scan
    // is refused on an empty bucket; in the field the state comes from a
    // scan taken just before something else spent the bucket, or from a
    // send in doubt. Here it is set directly.
    r.begin_burst(now);
    assert!(r.burst_due_at().is_some_and(|t| t <= now));
    know(&mut r, name(B), now);
    let pending = take(&mut r, name(B), now);
    assert!(!entry(&r, id).for_anchor);
    let wake = r.next_wakeup();
    assert!(wake.is_some_and(|t| t > now), "{wake:?} at {now:?}");
    // Driven a millisecond at a time while the burst is due, which begins
    // no hand-over.
    let taken = now;
    let mut sent = drive_from(&mut r, &mut now, taken, pending);
    let mut step = taken;
    while r.bursting() && step < taken + secs(30) {
        assert!(r.handover_idle(), "no hand-over begun at {now:?}");
        step += Duration::from_millis(1);
        sent.extend(drive_from(&mut r, &mut now, step, Vec::new()));
    }
    assert!(!r.bursting(), "given up for the bucket");
    sent.extend(drive_from(&mut r, &mut now, taken + secs(30), Vec::new()));
    assert!(heartbeats_in(&sent).iter().all(|(_, _, hb)| !hb.ping));
    assert!(!datas(&sent, name(B)).is_empty(), "handed to B");
}

/// A burst asked for in the watch for the anchor's heartbeat waits it
/// out, and the message's wait ends in the watch: the message goes once
/// the burst has run, at once. So too when the wait ended before the
/// burst was asked for, but the wakeup for it came late, after the ask:
/// a wakeup is the earliest the driver calls, not the time it does.
#[test]
fn a_wait_ended_while_a_burst_is_due_goes_after_it() {
    for late in [false, true] {
        wait_ended_in_a_watch(late);
    }
}

fn wait_ended_in_a_watch(late: bool) {
    let (mut r, mut now) = anchored(29);
    let id = silenced(&mut r, &mut now);
    let (from, to) = r.watch().expect("it watches its anchor");
    let ms = Duration::from_millis;
    // The wait, set by hand, ends in the watch.
    let (ends, asked) = match late {
        false => (from + (to - from).div(2), from + ms(1)),
        true => (from + ms(1), from + ms(2)),
    };
    for i in 0..r.queue.len() {
        if let Some(o) = r.queue.get_mut(i).filter(|o| o.msg_id() == id) {
            o.wait(ends);
        }
    }
    r.handle(Event::Wakeup, now, &mut |_| {});
    drive(&mut r, &mut now, from);
    assert!(now <= from);
    now = asked;
    let mut pending = Vec::new();
    r.handle(Event::App(AppCommand::Scan), now, &mut |a| pending.push(a));
    assert!(pending.is_empty(), "the burst waits for the watch");
    let sent = drive_from(&mut r, &mut now, to + secs(10), pending);
    let pings: Vec<_> = heartbeats_in(&sent)
        .into_iter()
        .filter(|(_, _, hb)| hb.ping)
        .collect();
    assert_eq!(pings.len(), usize::from(crate::radio::CHANNELS));
    assert!(pings[0].0 >= to, "the burst after the watch");
    let last = pings.last().map(|p| p.0).unwrap();
    let ran = last + crate::node::burst_tail(&r.config);
    let to_a = datas(&sent, name(A));
    assert!(
        to_a.first().is_some_and(|&t| t >= ran && t < ran + secs(1)),
        "{to_a:?}, the burst run at {ran:?}"
    );
}

/// The hand-over fails while a burst is owed and due, which holds the
/// queue, and the burst is then given up for the bucket in the same
/// event: the queue keeps a wakeup of its own, and the message, waiting
/// for the silent anchor, is offered again when that wait ends.
#[test]
fn a_burst_given_up_releases_the_queue() {
    let (mut r, mut now) = anchored(28);
    let (id, pending) = send_own(&mut r, now);
    let start = now;
    let mut sent = drive_from(&mut r, &mut now, start, pending);
    let attempts = usize::from(r.config.numbers.hop_attempts);
    // To the last attempt's ACK wait.
    while datas(&sent, name(A)).len() < attempts || !entry(&r, id).in_flight() {
        let until = now + Duration::from_millis(1);
        sent.extend(drive(&mut r, &mut now, until));
        now = now.max(until);
        assert!(now < start + secs(30), "no last attempt");
    }
    r.handle(Event::App(AppCommand::Scan), now, &mut |_| {});
    let spend = r.radio.budget().available(now);
    r.radio.budget_mut().record(spend, now);
    let asked = now;
    let mut failed = false;
    while !failed {
        let until = now + Duration::from_millis(1);
        drive_all(&mut r, &mut now, until, Vec::new(), &mut |_, a| {
            failed |= matches!(a, Action::Trace(Trace::HandOverFailed { .. }));
        });
        now = now.max(until);
        assert!(now < asked + secs(10), "the hand-over fails");
    }
    assert!(!r.bursting(), "given up for the bucket");
    let again = entry(&r, id).not_before;
    assert!(entry(&r, id).for_anchor && again > now);
    // The queue's own wakeup, not another's that happens to come first.
    let wake = r.forwarding.wake;
    assert!(
        wake.is_some_and(|t| t <= again),
        "{wake:?}, again {again:?}"
    );
    let sent = drive(&mut r, &mut now, again + secs(5));
    let to_a = datas(&sent, name(A));
    assert!(
        to_a.first().is_some_and(|&t| t < again + secs(5)),
        "{to_a:?}, offered again from {again:?}"
    );
}
