//! Where the send queue's entries are counted and how the next is chosen
//! (spec "Send queue"): the gate counts each entry where it was last
//! routed. Senders refused for want of room stand in a line, told a wait
//! that counts each entry as often as it may still be sent (spec "Bans").

use super::*;
use crate::event::Refused;
use crate::node::{Numbers, Switches};
use crate::tables::records::Record;
use crate::tables::send_queue::{Message, State};
use crate::wire::HeartbeatRole;

/// A running relay that sends no heartbeat of its own for an hour.
fn quiet_relay() -> (Node, Instant) {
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

/// `r` hears the neighbour `id` at `at`.
fn heard_at(r: &mut Node, id: NodeId, at: Position, now: Instant) {
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: Channel::new(5).unwrap(),
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id,
        short: at.short(),
        section: None,
    };
    r.neighbours
        .heard(&hb, at, -80, true, &r.plane, now, r.hearer());
}

/// `r`'s position moved by `lat` and `lon`.
fn off(r: &Node, lat: i32, lon: i32) -> Position {
    let me = r.config.node.position;
    Position {
        lat: me.lat + lat,
        lon: me.lon + lon,
    }
}

/// Queue a forward to `dst` received with `hops`, as an arrival queues
/// it: its record, then its entry, routed now. Its message's ID.
fn queue(r: &mut Node, now: Instant, dst: Position, tag: u8, hops: u32) -> MsgId {
    queue_payload(r, now, dst, &[tag], hops)
}

/// [`queue`], carrying `payload`.
fn queue_payload(r: &mut Node, now: Instant, dst: Position, payload: &[u8], hops: u32) -> MsgId {
    let m = Message::new(dst, NOBODY, payload);
    let parent = Some((NodeId::from_u64(7), Channel::new(6).unwrap()));
    let at = r.record_place().expect("a record's place");
    r.records
        .put(at, Record::new(m.id(), parent, (hops, 0), now));
    let out = r.onward(m, (hops, 0));
    assert!(r.push_forward(out, 0, now));
    m.id()
}

/// Where entry `i` was last routed.
fn toward(r: &Node, i: usize) -> Option<NodeId> {
    let o = r.queue.get(i)?;
    let slot = usize::from(o.toward.checked_sub(1)?);
    r.neighbours.slot(slot).map(|n| n.id)
}

/// Neighbours B, north, and C, north-east and less far north, a
/// destination far north, so that B is every message's way on, and a
/// service time of a ban each.
fn two_ways() -> (Node, Instant, NodeId, NodeId, Position) {
    let (mut r, now) = quiet_relay();
    let (b, c) = (NodeId::from_u64(11), NodeId::from_u64(12));
    let (at_b, at_c) = (off(&r, 10_000, 0), off(&r, 4_000, 4_000));
    heard_at(&mut r, b, at_b, now);
    heard_at(&mut r, c, at_c, now);
    for id in [b, c] {
        r.neighbours.set_service(id, BAN);
    }
    let far = off(&r, 100_000, 0);
    (r, now, b, c, far)
}

/// How many entries the gate counts for `to`, of a service time each.
fn ahead(r: &Node, to: NodeId, now: Instant) -> u64 {
    ahead_of(r.gate_for(MsgId::test(0), to, 1, now).0)
}

/// The service times in the gate's `wait`.
fn ahead_of(wait: Duration) -> u64 {
    // A service time is kept in whole units, a little under a ban.
    (wait.as_micros() + BAN.as_micros() / 2) / BAN.as_micros()
}

/// The gate counts each entry where it was routed when it was queued,
/// not where routing would send it now: until it is routed again, the
/// stored way stands.
#[test]
fn the_gate_counts_by_the_route_kept() {
    let (mut r, now, b, c, far) = two_ways();
    queue(&mut r, now, far, 1, 2);
    queue(&mut r, now, far, 2, 2);
    assert_eq!((toward(&r, 0), toward(&r, 1)), (Some(b), Some(b)));
    assert_eq!((ahead(&r, b, now), ahead(&r, c, now)), (2, 0));
    // B moves south: C is now the way on, but both still count at B.
    let south = off(&r, -10_000, 0);
    heard_at(&mut r, b, south, now);
    assert_eq!((ahead(&r, b, now), ahead(&r, c, now)), (2, 0), "stale");
    // Choosing what to send routes only the first again, which may go.
    assert_eq!(r.pick(now), Some(0));
    assert_eq!((toward(&r, 0), toward(&r, 1)), (Some(c), Some(b)));
    assert_eq!((ahead(&r, b, now), ahead(&r, c, now)), (1, 1));
}

/// One set aside, a delivery, and the message the gate is asked for do
/// not count; one in flight counts where it goes.
#[test]
fn the_gate_counts_only_what_goes_on() {
    use crate::tables::send_queue::{Kind, Wait};
    let (mut r, now, b, _, far) = two_ways();
    let ids: Vec<_> = (1..=4).map(|tag| queue(&mut r, now, far, tag, 2)).collect();
    assert_eq!(ahead(&r, b, now), 4);
    r.queue.get_mut(0).unwrap().state = State::Held;
    r.queue.get_mut(1).unwrap().kind = Kind::Direct;
    assert_eq!(ahead(&r, b, now), 2);
    let (wait, _) = r.gate_for(ids[2], b, 1, now);
    assert_eq!(ahead_of(wait), 1, "not itself");
    // In flight, an entry counts by its receiver.
    let o = r.queue.get_mut(3).unwrap();
    o.state = State::Waiting(Wait::Turn);
    o.to = NodeId::from_u64(12);
    o.toward = 0;
    assert_eq!(ahead(&r, b, now), 1);
    assert_eq!(ahead(&r, NodeId::from_u64(12), now), 1);
}

/// A slot that has a new occupant drops every route kept to it: the
/// newcomer has none of the messages that were waiting for the old one.
#[test]
fn a_reoccupied_slot_ends_the_routes_kept_to_it() {
    let (mut r, now, b, c, far) = two_ways();
    queue(&mut r, now, far, 1, 2);
    let slot = r.neighbours.slot_of(b).unwrap();
    r.queue.slot_reoccupied(slot);
    assert_eq!(toward(&r, 0), None);
    assert_eq!((ahead(&r, b, now), ahead(&r, c, now)), (0, 0));
    // Routed again, it counts where it goes.
    assert_eq!(r.pick(now), Some(0));
    assert_eq!(ahead(&r, b, now), 1);
}

/// A message this relay owns when it is queued goes to no neighbour,
/// and counts nowhere.
#[test]
fn a_message_that_ends_here_counts_nowhere() {
    let (mut r, now, b, c, _) = two_ways();
    let here = r.config.node.position;
    queue(&mut r, now, here, 1, 2);
    assert_eq!(toward(&r, 0), None);
    assert_eq!((ahead(&r, b, now), ahead(&r, c, now)), (0, 0));
}

/// With nothing banned the first entry considered goes, as it did when
/// every entry was routed first: the most travelled that has waited,
/// else the first queued. Only the one chosen is routed again.
#[test]
fn with_nothing_banned_the_order_is_the_queue_s() {
    let (mut r, now, b, c, far) = two_ways();
    for (tag, hops) in [(1, 1), (2, 3), (3, 5), (4, 5), (5, 2)] {
        queue(&mut r, now, far, tag, hops);
    }
    for i in [1, 2, 3] {
        r.queue.get_mut(i).unwrap().waited = true;
    }
    // B moves south: every way kept is stale.
    let south = off(&r, -10_000, 0);
    heard_at(&mut r, b, south, now);
    let mut order = Vec::new();
    while let Some(i) = r.pick(now) {
        assert_eq!(toward(&r, i), Some(c), "routed afresh");
        let gone = r.queue.remove(i).unwrap();
        order.push(gone.message.payload()[0]);
        let rest = (0..r.queue.len()).map(|k| toward(&r, k));
        assert!(rest.into_iter().all(|t| t == Some(b)), "not routed");
    }
    assert_eq!(order, [3, 4, 2, 1, 5]);
}

/// A first candidate whose way is banned is passed over and marked as
/// having waited; the next goes.
#[test]
fn a_banned_candidate_is_passed_and_marked() {
    let (mut r, now, b, c, far) = two_ways();
    queue(&mut r, now, far, 1, 2);
    let east = off(&r, 4_000, 100_000);
    queue(&mut r, now, east, 2, 2);
    assert_eq!((toward(&r, 0), toward(&r, 1)), (Some(b), Some(c)));
    r.neighbours.refused(b, now + BAN);
    assert_eq!(r.pick(now), Some(1));
    assert!(r.queue.get(0).unwrap().waited);
    assert!(!r.queue.get(1).unwrap().waited);
    assert_eq!(r.forwarding.wake, None, "one may go");
}

/// When nothing may go, every due entry has been routed and the wakeup
/// is the earliest end of a ban or a wait of all of them.
#[test]
fn with_everything_banned_the_wakeup_is_the_first_end() {
    let (mut r, now, b, c, far) = two_ways();
    queue(&mut r, now, far, 1, 2);
    let east = off(&r, 4_000, 100_000);
    queue(&mut r, now, east, 2, 2);
    queue(&mut r, now, far, 3, 2);
    let s = Duration::from_secs;
    r.queue.get_mut(2).unwrap().not_before = now + s(9);
    r.neighbours.refused(b, now + s(5));
    r.neighbours.refused(c, now + s(7));
    assert_eq!(r.pick(now), None);
    assert_eq!(r.forwarding.wake, Some(now + s(5)));
    assert!(r.queue.iter().all(|o| o.waited()));
    r.neighbours.refused(b, now + s(10));
    assert_eq!(r.pick(now), None);
    assert_eq!(r.forwarding.wake, Some(now + s(7)));
    r.neighbours.refused(c, now + s(10));
    assert_eq!(r.pick(now), None);
    assert_eq!(r.forwarding.wake, Some(now + s(9)), "its own wait");
}

/// The message chosen at `now`.
fn chosen(r: &mut Node, now: Instant) -> Option<MsgId> {
    let i = r.pick(now)?;
    r.queue.get(i).map(|o| o.msg_id())
}

/// A message that waits for a ban behind others that go keeps the turn
/// the ban gives it, though it is not routed while it waits: once the ban
/// ends it goes ahead of an older message that has not waited
/// (spec "Overload waits").
#[test]
fn a_message_waiting_behind_others_keeps_its_turn() {
    let (mut r, mut now, b, _, far) = two_ways();
    let east = off(&r, 4_000, 100_000);
    queue(&mut r, now, east, 1, 1);
    queue(&mut r, now, east, 2, 1);
    let a = queue(&mut r, now, far, 3, 1);
    assert_eq!(toward(&r, 2), Some(b));
    let ends = now + BAN;
    r.neighbours.refused(b, ends);
    // The first east goes; A, behind it, is not routed, but its way kept
    // is banned.
    assert_eq!(r.pick(now), Some(0));
    assert!(r.queue.get(2).unwrap().waited);
    r.queue.remove(0);
    now = ends;
    assert_eq!(chosen(&mut r, now), Some(a));
}

/// One that waits for a ban is not left behind while others go: each
/// pick sends one of them, and once the ban ends it goes first, however
/// many keep coming for the open way.
#[test]
fn a_message_waiting_for_a_ban_does_not_starve() {
    let (mut r, mut now, b, _, far) = two_ways();
    let east = off(&r, 4_000, 100_000);
    let a = queue(&mut r, now, far, 0, 1);
    let ends = now + BAN.mul(4);
    r.neighbours.refused(b, ends);
    let mut tag = 1;
    while now < ends {
        queue(&mut r, now, east, tag, 1);
        tag += 1;
        let i = r.pick(now).expect("one for the open way");
        assert_ne!(r.queue.get(i).map(|o| o.msg_id()), Some(a));
        r.queue.remove(i);
        now += BAN.div(2);
    }
    queue(&mut r, now, east, tag, 1);
    assert_eq!(chosen(&mut r, now), Some(a));
}

/// A message whose way kept is banned but that routing now sends to an
/// open way has not waited: it is routed again, once, and keeps its
/// place.
#[test]
fn a_stale_way_that_is_banned_marks_nothing() {
    let (mut r, now, b, c, far) = two_ways();
    let east = off(&r, 4_000, 100_000);
    queue(&mut r, now, east, 1, 1);
    queue(&mut r, now, far, 2, 1);
    let south = off(&r, -10_000, 0);
    heard_at(&mut r, b, south, now);
    r.neighbours.refused(b, now + BAN);
    assert_eq!(r.pick(now), Some(0));
    assert!(!r.queue.get(1).unwrap().waited);
    assert_eq!(toward(&r, 1), Some(c), "routed again");
}

/// Spend `r`'s bucket down to room for replies, not for a full frame on
/// top of the reserve.
fn drain(r: &mut Node, now: Instant) {
    let spend = r.radio.budget().available(now) - Duration::from_millis(300);
    r.radio.budget_mut().record(spend, now);
}

/// The sender numbered `from` offers `r` a full DATA to `dst` from no
/// hops out at `now`, and `r` sends its reply: why it refused, if it did,
/// and the wait its ACK told.
fn offer_full(
    r: &mut Node,
    now: &mut Instant,
    from: u32,
    dst: Position,
) -> (Option<Refused>, Option<Duration>) {
    use crate::tables::budget::told;
    use crate::wire::{Ack, Data, MAX_PAYLOAD};
    let payload = [from as u8; MAX_PAYLOAD];
    let d = Data {
        wrong: 0,
        sender_home: Channel::new(5).unwrap(),
        dst_hop: r.id(),
        src_hop: name(from),
        dst_pos: dst,
        dst_id: NOBODY,
        hops: 0,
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
                refused: true,
                wait,
                ..
            })) => Some(told(wait)),
            _ => None,
        });
    (refused, wait)
}

/// A refusal for want of room tells the time until the bucket holds every
/// queued frame as many times as it may still be sent (spec "Bans"): of
/// three attempts, an untried entry three times, one whose hand-over has
/// sent once twice, one that has sent twice once. Counted once each, the
/// wait would be shorter.
#[test]
fn the_wait_for_room_counts_the_attempts_left() {
    use crate::tables::budget::{told_up, ACK_AIRTIME, REPLY_RESERVE};
    use crate::wire::MAX_PAYLOAD;
    let (mut r, mut now, _, _, far) = two_ways();
    assert_eq!(r.config.numbers.hop_attempts, 3);
    for (i, tries) in [0, 1, 2].into_iter().enumerate() {
        queue_payload(&mut r, now, far, &[i as u8; MAX_PAYLOAD], 2);
        r.queue.get_mut(i).unwrap().tries = tries;
    }
    drain(&mut r, now);
    let once = r.queue.airtime();
    let left = r.queue.airtime_left(3);
    assert_eq!(left, once.mul(2), "3 + 2 + 1 of 3 alike");
    let air = r.data_airtime(MAX_PAYLOAD, 1);
    let budget = r.radio.budget();
    let told_for = |queued: Duration| {
        let need = air + queued + ACK_AIRTIME + REPLY_RESERVE;
        told_up(budget.refilled_at(need, now).since(now))
    };
    let (want, short) = (told_for(left), told_for(once));
    assert!(want > short, "{want:?} against {short:?}");
    let (why, wait) = offer_full(&mut r, &mut now, 9, far);
    assert_eq!(why, Some(Refused::Budget));
    assert_eq!(wait, Some(want));
}

/// Senders refused for want of room stand in the room's line (spec
/// "Bans"): each is told its place rounded up to a code, and the next
/// place stays a ban after the place, not after the wait told: the
/// rounding, an eighth above code 16, would compound down the line.
#[test]
fn the_room_s_line_goes_on_from_the_place() {
    use crate::tables::budget::told_up;
    let (mut r, mut now, _, _, far) = two_ways();
    drain(&mut r, now);
    // The line reaches 17.5 bans out, between codes 16 and 17: 16 and 18
    // bans.
    let start = now;
    let first = start + BAN.mul(35).div(2);
    r.forwarding.promised = first;
    let (why, wait) = offer_full(&mut r, &mut now, 1, far);
    assert_eq!(why, Some(Refused::Budget));
    assert_eq!(wait, Some(BAN.mul(18)), "rounded up");
    // The second, a reply later, is a ban behind the first's place, not
    // behind the wait it was told.
    let second = first + BAN;
    assert_eq!(r.forwarding.promised, second);
    let at = now;
    let (why, wait) = offer_full(&mut r, &mut now, 2, far);
    assert_eq!(why, Some(Refused::Budget));
    assert_eq!(wait, Some(told_up(second.since(at))));
    assert_eq!(r.forwarding.promised, second + BAN);
}

/// The gate counts a next hop's silence once (spec "Send queue"): B, the
/// way on, takes nothing for 30 s while 20 messages wait here for it. The
/// queue's time is that wait for the head and a service time for each
/// other, not that wait for each, 600 s.
#[test]
fn the_gate_counts_the_oldest_wait_once() {
    let (mut r, now, b, _, far) = two_ways();
    for tag in 1..=20 {
        queue(&mut r, now, far, tag, 2);
    }
    let silence = Duration::from_secs(30);
    let (wait, _) = r.gate_for(MsgId::test(0), b, 1, now + silence);
    let each = r.neighbours.get(b).unwrap().service();
    assert_eq!(wait, silence + each.mul(19));
    // One alone: its own wait.
    let (mut r, now, b, _, far) = two_ways();
    queue(&mut r, now, far, 1, 2);
    let (wait, _) = r.gate_for(MsgId::test(0), b, 1, now + silence);
    assert_eq!(wait, silence);
}
