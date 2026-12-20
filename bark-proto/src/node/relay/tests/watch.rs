//! A sleepy node's misses of its anchor, the watch that widens with them,
//! its listens for the anchor and the bursts a person's message begins
//! (spec "Relay choice", "Heartbeat").

use super::*;
use crate::event::{ListenWhy, Listened};
use crate::node::heartbeat_interval;
use crate::store::{Role, Stored};
use crate::tables::neighbours::NEIGHBOURS;
use crate::wire::{Formats, HeartbeatRole};
use std::vec;

pub(super) fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// What `r` did, driven from `pending` until `until`: each trace and each
/// frame it sent, with when.
pub(super) fn run(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    pending: Vec<Action>,
) -> Vec<(Instant, Action)> {
    let mut seen = Vec::new();
    drive_all(r, now, until, pending, &mut |t, a| {
        if matches!(a, Action::Trace(_) | Action::Transmit(_)) {
            seen.push((t, a));
        }
    });
    *now = (*now).max(until);
    seen
}

/// Why the listens in `seen` began, and how they ended.
pub(super) fn listens(seen: &[(Instant, Action)]) -> (Vec<ListenWhy>, Vec<Listened>) {
    let why = seen
        .iter()
        .filter_map(|&(_, a)| match a {
            Action::Trace(Trace::AnchorListen { why }) => Some(why),
            _ => None,
        })
        .collect();
    let ended = seen
        .iter()
        .filter_map(|&(_, a)| match a {
            Action::Trace(Trace::AnchorListened { outcome }) => Some(outcome),
            _ => None,
        })
        .collect();
    (why, ended)
}

/// When the heartbeats with the ping flag in `seen` went.
fn pings(seen: &[(Instant, Action)]) -> Vec<Instant> {
    seen.iter()
        .filter_map(|&(t, a)| match a {
            Action::Transmit(f) => match Packet::decode(f.payload()) {
                Ok(Packet::Heartbeat(hb)) if hb.ping => Some(t),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Where the relays a node with no place hears stand: away from the
/// point it reads nothing near, so that a fault in reading shows: Kyiv.
const AWAY: Position = Position {
    lat: 9_404_562,
    lon: 5_691_183,
};

/// `r` hears at `now` a heartbeat of the fixed relay `id`: its burst's if
/// `ping`, which tells its timing, its latest slot on that channel just
/// begun, else its slot heartbeat on time; `carried` and on `home`, else
/// on `r`'s home channel, as given. The relay stands at `r`'s place, or
/// with none at [`AWAY`].
fn hear_from(
    r: &mut Node,
    now: &mut Instant,
    id: NodeId,
    ping: bool,
    carried: bool,
    home: Option<Channel>,
) {
    hear_speaking(r, now, id, ping, carried, home, Formats::OURS);
}

/// [`hear_from`], the relay speaking `formats`.
pub(super) fn hear_speaking(
    r: &mut Node,
    now: &mut Instant,
    id: NodeId,
    ping: bool,
    carried: bool,
    home: Option<Channel>,
    formats: Formats,
) {
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried,
        home: home.unwrap_or(r.home),
        formats,
        map_point: false,
        ping,
        timing: ping.then_some(0),
        id,
        short: match r.placed() {
            true => r.config.node.position.short(),
            false => AWAY.short(),
        },
        section: None,
    };
    hear(r, now, &Packet::Heartbeat(hb));
}

/// `r` hears the relay `id`'s burst's heartbeat at `now`.
fn hear_ping(r: &mut Node, now: &mut Instant, id: u32) {
    hear_from(r, now, name(id), true, false, None);
}

/// `r` hears at `now` the relay `id` answer another node's hand-over: a
/// frame of it that times nothing.
pub(super) fn hear_untimed(r: &mut Node, now: &mut Instant, id: u32) {
    let ack = crate::wire::Ack {
        msg_id: crate::ids::WireId(7),
        from: name(id),
        to: name(78),
        outcome: Outcome::Taken,
    };
    hear(r, now, &Packet::Ack(ack));
}

/// A sleepy node, `placed` or not, alone past its boot until 1000 s,
/// which then takes the relay 80 as its first anchor on hearing its
/// burst's heartbeat, which times its slots (spec "Heartbeat").
pub(super) fn anchored_by_its_burst(placed: bool, seed: u64) -> (Node, Instant) {
    let config = Config {
        node: NodeFacts {
            placed,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, seed);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    let t = Instant::ZERO + secs(1000);
    run(&mut r, &mut now, t, pending);
    assert!(r.in_anchorless_mode());
    hear_ping(&mut r, &mut now, 80);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert!(r.neighbours.get(name(80)).is_some_and(|n| n.slotted()));
    (r, t)
}

/// `r`, a node with no place, driven a rotation at a time until it keeps
/// its anchor unheard, its watch missed and its listen unheard (spec
/// "Relay choice", A node with no place). What it did meanwhile.
fn until_unheard(r: &mut Node, now: &mut Instant) -> Vec<(Instant, Action)> {
    let rotation = r.config.numbers.boot_listen;
    let mut seen = Vec::new();
    for _ in 0..20 {
        if r.followed().is_some_and(|a| a.unheard) {
            return seen;
        }
        let t = *now + rotation;
        seen.extend(run(r, now, t, Vec::new()));
    }
    panic!("the anchor is not kept unheard");
}

/// `r` driven 5 s at a time until it listens for its anchor, at most
/// three of its worst-case rotations.
fn until_listens(r: &mut Node, now: &mut Instant) -> Vec<(Instant, Action)> {
    let end = *now + r.config.numbers.boot_listen.mul(3);
    let mut seen = Vec::new();
    while r.listen_since().is_none() {
        assert!(*now < end, "no listen");
        let t = *now + secs(5);
        seen.extend(run(r, now, t, Vec::new()));
    }
    seen
}

/// [`anchored_by_its_burst`] with no place, which hears nothing more of
/// its anchor and so keeps it unheard. The node, when it began to, and
/// what it did until then.
fn unheard(seed: u64) -> (Node, Instant, Vec<(Instant, Action)>) {
    let (mut r, taken) = anchored_by_its_burst(false, seed);
    let mut now = taken;
    let seen = until_unheard(&mut r, &mut now);
    (r, now, seen)
}

/// A sleepy node with the relay 80 stored as its anchor, which reboots by
/// its power, or as its own reboot if `own`.
pub(super) fn stored(own: bool, seed: u64) -> Node {
    stored_on(own, seed, Channel::new(3).unwrap())
}

/// [`stored`], its home stored as `home`.
fn stored_on(own: bool, seed: u64, home: Channel) -> Node {
    let place = Config::default().node.position;
    let stored = Stored {
        home,
        place,
        carried: false,
        map_point: false,
        anchor: Some(Anchor {
            id: name(80),
            position: place,
        }),
        role: Role::Sleepy { by_battery: false },
        still_hours: 0,
    };
    let config = Config {
        node: NodeFacts {
            stored: Some(stored),
            own_reboot: own,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    Node::new(config, seed)
}

/// How long each watch for the anchor in `seen` that missed was open.
pub(super) fn missed(seen: &[(Instant, Action)]) -> Vec<Duration> {
    seen.iter()
        .filter_map(|&(_, a)| match a {
            Action::Trace(Trace::AnchorWatch {
                heard: false,
                listened,
                ..
            }) => Some(listened),
            _ => None,
        })
        .collect()
}

/// [`anchored_by_its_burst`], placed, past its first choice, which then
/// hears the anchor's slot heartbeat on time, and so watches for the
/// next. The node and when it heard that heartbeat.
pub(super) fn watching(seed: u64) -> (Node, Instant) {
    let (mut r, taken) = anchored_by_its_burst(true, seed);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    let t = taken + rotation + secs(1);
    run(&mut r, &mut now, t, Vec::new());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    assert!(r.watch_at().is_some(), "it watches");
    (r, now)
}

/// The anchor's rotation as `r` reckons it.
fn rotation_of(r: &Node) -> Duration {
    heartbeat_interval(name(80), &r.config).mul(crate::radio::CHANNELS as u64)
}

/// After a miss the watch is 1 s wider, and twice as much wider after each
/// further miss, while that is less than the anchor's rotation; at the
/// miss after the widest the node listens for the anchor (spec "Relay
/// choice").
#[test]
fn the_watch_widens_with_each_miss_until_the_node_listens() {
    let (mut r, heard) = watching(101);
    let rotation = rotation_of(&r);
    let mut now = heard;
    let seen = run(&mut r, &mut now, heard + rotation.mul(10), Vec::new());
    let open = missed(&seen);
    // The ordinary watch, and each wider one narrower than the rotation.
    let wider = (0..).take_while(|&k| secs(1 << k) < rotation).count();
    assert_eq!(open.len(), 1 + wider, "{open:?}");
    let ordinary = open[0];
    assert!(ordinary < secs(2), "{ordinary:?}");
    for (k, &w) in open.iter().enumerate().skip(1) {
        let wider = Duration::from_micros(w.as_micros() - ordinary.as_micros());
        // The drift's share of the watch grows a little with each rotation.
        let expected = secs(1 << (k - 1));
        assert!(
            wider >= expected && wider < expected + secs(1),
            "miss {k}: {wider:?}"
        );
    }
    assert_eq!(listens(&seen).0, [ListenWhy::Silent]);
    assert!(r.listen_since().is_some());
    assert_eq!(pings(&seen), [], "it sends no burst");
}

/// An anchor missed at its last heartbeat is kept but not counted as
/// heard, until a frame of it is heard again (spec "Neighbour status").
#[test]
fn an_anchor_missed_at_its_last_heartbeat_is_not_counted_as_heard() {
    let (mut r, heard) = watching(107);
    assert_eq!(r.neighbour_counts(heard).heard, 1);
    let rotation = rotation_of(&r);
    let mut now = heard;
    let seen = run(
        &mut r,
        &mut now,
        heard + rotation + rotation.div(2),
        Vec::new(),
    );
    assert_eq!(missed(&seen).len(), 1);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert!(
        r.neighbours.live(now).any(|(_, n)| n.id == name(80)),
        "kept"
    );
    assert_eq!(r.neighbour_counts(now).heard, 0);
    hear_untimed(&mut r, &mut now, 80);
    assert_eq!(r.neighbour_counts(now).heard, 1);
}

/// A frame of the anchor that times nothing, as an anchor's whose slots
/// moved at its restart, does not narrow the watch, which widens until it
/// hears the slot heartbeat; and while such frames are heard another
/// relay heard in a widened watch is not taken (spec "Relay choice").
#[test]
fn the_watch_widens_on_while_only_untimed_frames_of_the_anchor_are_heard() {
    let (mut r, heard) = watching(103);
    let rotation = rotation_of(&r);
    let mut now = heard;
    let mut open = Vec::new();
    for k in 1..=4u64 {
        let t = heard + rotation.mul(k) + rotation.div(4);
        open.extend(missed(&run(&mut r, &mut now, t, Vec::new())));
        hear_untimed(&mut r, &mut now, 80);
        let (from, to) = r.watch().expect("a watch");
        let mid = from + Duration::from_micros(to.since(from).as_micros() / 2);
        open.extend(missed(&run(&mut r, &mut now, mid, Vec::new())));
        hear_ping(&mut r, &mut now, 81);
    }
    assert_eq!(open.len(), 4);
    assert!(open.windows(2).all(|w| w[1] > w[0]), "{open:?}");
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
}

/// A relay that holds mail heard in a widened watch that misses is taken;
/// one heard in the ordinary watch of the first miss is not
/// (spec "Relay choice").
#[test]
fn a_relay_heard_in_a_widened_watch_is_taken() {
    for (misses, takes) in [(0, false), (1, true)] {
        let (mut r, heard) = watching(105);
        let rotation = rotation_of(&r);
        let mut now = heard;
        let t = heard + rotation.mul(misses) + secs(60);
        run(&mut r, &mut now, t, Vec::new());
        let (from, to) = r.watch().expect("a watch");
        let mid = from + Duration::from_micros(to.since(from).as_micros() / 2);
        run(&mut r, &mut now, mid, Vec::new());
        hear_ping(&mut r, &mut now, 81);
        assert_eq!(r.anchor().map(|a| a.id), Some(name(80)), "until it closes");
        run(&mut r, &mut now, to + secs(1), Vec::new());
        let then = if takes { 81 } else { 80 };
        assert_eq!(
            r.anchor().map(|a| a.id),
            Some(name(then)),
            "misses {misses}"
        );
    }
}

/// A frame of the anchor heard before the first watch missed opened does
/// not keep it: the relay heard in the widened watch is taken (spec "Relay
/// choice").
#[test]
fn a_frame_of_the_anchor_before_the_misses_does_not_keep_it() {
    let (mut r, heard) = watching(105);
    let rotation = rotation_of(&r);
    let mut now = heard;
    run(&mut r, &mut now, heard + rotation - secs(50), Vec::new());
    hear_untimed(&mut r, &mut now, 80);
    run(&mut r, &mut now, heard + rotation + secs(60), Vec::new());
    let (from, to) = r.watch().expect("a watch");
    let mid = from + Duration::from_micros(to.since(from).as_micros() / 2);
    run(&mut r, &mut now, mid, Vec::new());
    hear_ping(&mut r, &mut now, 81);
    run(&mut r, &mut now, to + secs(1), Vec::new());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(81)));
}

/// A person's burst does not wait out a widened watch (spec "Beats").
#[test]
fn a_burst_goes_at_once_in_a_widened_watch() {
    let (mut r, heard) = watching(117);
    let rotation = rotation_of(&r);
    let mut now = heard;
    // Past the sixth miss, the watch is 32 s wider.
    run(
        &mut r,
        &mut now,
        heard + rotation.mul(6) + secs(60),
        Vec::new(),
    );
    let (from, to) = r.watch().expect("a watch");
    assert!(to.since(from) > secs(32));
    run(&mut r, &mut now, from + secs(2), Vec::new());
    let pending = send(&mut r, now);
    let until = now + secs(5);
    let all = usize::from(crate::radio::CHANNELS);
    assert_eq!(pings(&run(&mut r, &mut now, until, pending)).len(), all);
}

/// [`watching`], in the listen that the miss after its widest watch
/// began. The node and when the listen began.
pub(super) fn listening(seed: u64) -> (Node, Instant) {
    let (mut r, heard) = watching(seed);
    let mut now = heard;
    let mut seen = Vec::new();
    while r.listen_since().is_none() {
        assert!(now < heard + rotation_of(&r).mul(12), "no listen");
        let t = now + secs(5);
        seen.extend(run(&mut r, &mut now, t, Vec::new()));
    }
    assert_eq!(listens(&seen).0, [ListenWhy::Silent]);
    assert_eq!(pings(&seen), []);
    let since = r.listen_since().expect("listens");
    (r, since)
}

/// The ends of a listen for the anchor (spec "Relay choice"): a frame of
/// the anchor heard in it, one that times nothing here, keeps it; else the
/// strongest relay that holds mail heard in it is taken; else a placed
/// node is in anchorless mode.
#[test]
fn a_listen_keeps_the_anchor_takes_another_or_turns_anchorless() {
    for (heard, then, outcome) in [
        (Some(80), Some(80), Listened::Heard),
        (Some(81), Some(81), Listened::Took),
        (None, None, Listened::Anchorless),
    ] {
        let (mut r, since) = listening(75);
        let rotation = r.config.numbers.boot_listen;
        let mut now = since + secs(60);
        let t = now;
        run(&mut r, &mut now, t, Vec::new());
        match heard {
            Some(80) => hear_untimed(&mut r, &mut now, 80),
            Some(id) => hear_ping(&mut r, &mut now, id),
            None => {}
        }
        let seen = run(&mut r, &mut now, since + rotation + secs(1), Vec::new());
        assert_eq!(listens(&seen).1, [outcome]);
        assert_eq!(r.anchor().map(|a| a.id), then.map(name), "{heard:?}");
        assert_eq!(r.in_anchorless_mode(), then.is_none(), "{heard:?}");
    }
}

/// The anchor heard in the listen only with the carried flag holds no
/// mail, and does not keep it: with no other relay heard, a placed node is
/// in anchorless mode (spec "Relay choice").
#[test]
fn a_listen_keeps_no_anchor_that_holds_no_mail() {
    let (mut r, since) = listening(77);
    let rotation = r.config.numbers.boot_listen;
    let mut now = since + secs(60);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    hear_from(&mut r, &mut now, name(80), false, true, None);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)), "listens on");
    let seen = run(&mut r, &mut now, since + rotation + secs(1), Vec::new());
    assert_eq!(listens(&seen).1, [Listened::Anchorless]);
    assert!(r.in_anchorless_mode());
}

/// A heartbeat of the anchor that times its slots ends a listen at once
/// (spec "Relay choice").
#[test]
fn the_anchor_s_heartbeat_ends_a_listen_at_once() {
    let (mut r, since) = listening(109);
    let mut now = since + secs(30);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    assert!(r.listen_since().is_none());
    assert!(r.watch_at().is_some());
}

/// A node with no place, which would send nothing in anchorless mode,
/// keeps an anchor its listen did not hear, not heard and with no watch:
/// it misses it each worst-case rotation and listens again at the second,
/// a frame of another node changing nothing (spec "Relay choice", A node
/// with no place).
#[test]
fn a_silent_anchor_of_a_node_with_no_place_is_kept_not_heard_with_no_watch() {
    let (mut r, mut now, seen) = unheard(79);
    let rotation = r.config.numbers.boot_listen;
    assert_eq!(
        listens(&seen),
        (vec![ListenWhy::Silent], vec![Listened::Unheard])
    );
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert_eq!(r.anchor_unheard(), Some(name(80)));
    assert_eq!(r.neighbour_counts(now).heard, 0, "kept, not heard");
    assert!(!r.in_anchorless_mode());
    assert!(r.watch().is_none(), "no watch");
    // A frame of a node that holds no mail ends nothing.
    hear_neighbour(&mut r, &mut now, name(70), true);
    let from = now;
    let seen = run(&mut r, &mut now, from + rotation.mul(9), Vec::new());
    let (why, ended) = listens(&seen);
    assert_eq!(
        why,
        [ListenWhy::Silent; 3],
        "a listen in each three rotations"
    );
    assert_eq!(ended, [Listened::Unheard; 3]);
    assert!(r.watch().is_none());
    assert_eq!(r.anchor_unheard(), Some(name(80)));
}

/// The silent anchor kept unheard ends when a listen hears a heartbeat of
/// it that times its slots, its slot heartbeat or its burst's, or takes
/// another relay that holds mail, or when the node has a place (spec
/// "Relay choice", A node with no place).
#[test]
fn a_silent_anchor_kept_ends_by_its_heartbeat_another_relay_or_a_place() {
    for end in ["timed", "burst", "other", "place"] {
        let (mut r, mut now, _) = unheard(79);
        let rotation = r.config.numbers.boot_listen;
        assert_eq!(r.anchor_unheard(), Some(name(80)), "{end}");
        // Into the next listen, two rotations on.
        until_listens(&mut r, &mut now);
        let t = now + secs(10);
        run(&mut r, &mut now, t, Vec::new());
        match end {
            "timed" => hear_from(&mut r, &mut now, name(80), false, false, None),
            "burst" => hear_ping(&mut r, &mut now, 80),
            "other" => hear_ping(&mut r, &mut now, 81),
            _ => {
                let fix = Event::Platform(Platform::Fix {
                    position: r.config.node.position,
                });
                let mut pending = Vec::new();
                r.handle(fix, now, &mut |a| pending.push(a));
                let t = now;
                run(&mut r, &mut now, t, pending);
            }
        }
        if end != "other" {
            // Followed afresh by its slots, the place's by those its burst
            // told.
            assert_eq!(r.anchor().map(|a| a.id), Some(name(80)), "{end}");
            assert_eq!(r.anchor_unheard(), None, "{end}");
            assert_eq!(r.placed(), end == "place");
            assert!(r.watch().is_some(), "{end}");
            continue;
        }
        let t = now + rotation + secs(1);
        run(&mut r, &mut now, t, Vec::new());
        assert_eq!(r.anchor().map(|a| a.id), Some(name(81)));
    }
}

/// A silent anchor kept for days costs the same current as for an hour:
/// with no watch, a listen of a rotation in each three, about 2.1 mA for
/// the radio with its beats' windows (spec "Relay choice", A node with no
/// place), where a watch widened by the clocks' drift would in days keep
/// the radio on all the time.
#[test]
fn a_silent_anchor_kept_for_days_costs_a_bounded_current() {
    let (mut r, mut now, _) = unheard(79);
    let taken = now;
    let rotation = r.config.numbers.boot_listen;
    // Receiving 5.8 mA, duty-cycled 0.129 mA (spec "Delivery", "Duty-cycled
    // receive and the long preamble").
    let current = |share: f64| (1.0 - share) * 5.8 + share * 0.129;
    let round = rotation.mul(3);
    let to = now + round.mul(6);
    let first = current(sniffed_share(&mut r, &mut now, to));
    run(&mut r, &mut now, taken + secs(7 * 86_400), Vec::new());
    let to = now + round.mul(6);
    let week = current(sniffed_share(&mut r, &mut now, to));
    assert!((1.8..2.4).contains(&first), "{first} mA");
    assert!((week - first).abs() < 0.2, "{first} mA, then {week} mA");
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert!(r.watch().is_none());
}

/// The share of the time from `now` to `to` in which `r`, driven, was let
/// receive duty-cycled: the sniff under way at `now`, and each
/// `Action::Sniff`, until its end, the next `Sniff` or the next `Listen`,
/// whichever comes first.
fn sniffed_share(r: &mut Node, now: &mut Instant, to: Instant) -> f64 {
    let from = *now;
    let under_way = r.sleep().and_then(|s| s.sniff_until);
    let mut marks = vec![(from, under_way)];
    drive_all(r, now, to, Vec::new(), &mut |t, a| match a {
        Action::Sniff(until) => marks.push((t, Some(until))),
        Action::Listen(_) => marks.push((t, None)),
        _ => {}
    });
    marks.push((to, None));
    let sniffed: u64 = marks
        .windows(2)
        .filter_map(|w| {
            let (t, until) = w[0];
            Some(until?.min(w[1].0).since(t).as_micros())
        })
        .sum();
    sniffed as f64 / to.since(from).as_micros() as f64
}

/// A sleepy node with an anchor whose slots it knows receives duty-cycled
/// between its windows and watches, with a place or without one, and one
/// with no place beats to its anchor all the same, its heartbeats carrying
/// the anchor's short position (spec "Sleepy nodes", "Position", "Beats").
#[test]
fn a_node_with_no_place_and_an_anchor_receives_duty_cycled() {
    for placed in [true, false] {
        let (mut r, taken) = anchored_by_its_burst(placed, 79);
        let mut now = taken;
        let t = taken + r.config.numbers.boot_listen + secs(1);
        let seen = run(&mut r, &mut now, t, Vec::new());
        let beats = seen
            .iter()
            .filter_map(|&(_, a)| match a {
                Action::Transmit(f) => match Packet::decode(f.payload()) {
                    Ok(Packet::Heartbeat(hb)) => Some(hb.short),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(!beats.is_empty(), "placed {placed}: no beat");
        assert!(beats
            .iter()
            .all(|&s| s == r.anchor_held().unwrap().position.short()));
        hear_from(&mut r, &mut now, name(80), false, false, None);
        assert!(r.watch_at().is_some(), "placed {placed}: it watches");
        let to = now + rotation_of(&r).mul(2);
        let share = sniffed_share(&mut r, &mut now, to);
        assert!(share > 0.9, "placed {placed}: {share}");
    }
}

/// A sleepy node that boots with a stored anchor listens for it at once,
/// and sends a burst only where its boot does (spec "Relay choice",
/// "Heartbeat").
#[test]
fn a_reboot_listens_for_the_stored_anchor_at_once() {
    for own in [false, true] {
        let mut r = stored(own, 65);
        let pending = on_battery(&mut r);
        assert!(r.listen_since().is_some(), "own {own}");
        let mut now = Instant::ZERO;
        let seen = run(&mut r, &mut now, Instant::ZERO + secs(10), pending);
        let bursts = if own {
            0
        } else {
            usize::from(crate::radio::CHANNELS)
        };
        assert_eq!(pings(&seen).len(), bursts, "own {own}");
    }
}

/// A relay that turns sleepy takes the strongest relay it knows as its
/// anchor, with no first choice's listen and no burst
/// (spec "Sleepy nodes").
#[test]
fn a_node_that_turns_sleepy_takes_an_anchor_and_asks_nothing() {
    let mut r = Node::new(Config::default(), 87);
    let mut now = Instant::ZERO;
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let power = Event::Platform(Platform::Power { external: true });
    r.handle(power, now, &mut |a| pending.push(a));
    run(&mut r, &mut now, Instant::ZERO + secs(300), pending);
    hear_from(&mut r, &mut now, name(80), false, false, None);
    let mut pending = Vec::new();
    r.handle(Event::Platform(Platform::ForceRole), now, &mut |a| {
        pending.push(a)
    });
    assert!(r.sleepy());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    let until = now + secs(10);
    let seen = run(&mut r, &mut now, until, pending);
    assert_eq!(pings(&seen), []);
    assert!(r.choice_ends().is_none());
    assert!(r.listen_since().is_none());
}

/// A relay plugged in and forced sleepy within a search's limit of the
/// plug-in takes an anchor, and then no fix: a far one does not move its
/// place (spec "Position", Fixed and carried).
#[test]
fn a_node_forced_sleepy_after_a_plug_in_takes_no_fix_with_an_anchor() {
    let mut r = Node::new(Config::default(), 88);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    // Past its boot: a node plugged in while it boots takes no plug-in's fix.
    run(&mut r, &mut now, Instant::ZERO + secs(2000), pending);
    let power = Event::Platform(Platform::Power { external: true });
    let mut pending = Vec::new();
    r.handle(power, now, &mut |a| pending.push(a));
    let t = now + secs(1);
    run(&mut r, &mut now, t, pending);
    assert!(!r.sleepy());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    let mut pending = Vec::new();
    r.handle(Event::Platform(Platform::ForceRole), now, &mut |a| {
        pending.push(a)
    });
    let t = now + secs(5);
    run(&mut r, &mut now, t, pending);
    assert!(r.sleepy());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    let place = r.motion.place().expect("a place");
    let far = Position {
        lat: place.lat + 100_000,
        lon: place.lon,
    };
    let mut pending = Vec::new();
    r.handle(
        Event::Platform(Platform::Fix { position: far }),
        now,
        &mut |a| pending.push(a),
    );
    let t = now + secs(1);
    run(&mut r, &mut now, t, pending);
    assert_eq!(r.motion.place(), Some(place));
}

/// An anchor heard carried, with no other relay live, is listened for at
/// once, and that listen does not keep it (spec "Relay choice").
#[test]
fn an_anchor_turned_carried_with_no_other_is_listened_for() {
    for placed in [true, false] {
        let (mut r, taken) = anchored_by_its_burst(placed, 89);
        let rotation = r.config.numbers.boot_listen;
        let mut now = taken;
        let t = taken + rotation + secs(10);
        run(&mut r, &mut now, t, Vec::new());
        hear_from(&mut r, &mut now, name(80), false, true, None);
        let since = r.listen_since().expect("listens");
        let seen = run(&mut r, &mut now, since + rotation + secs(1), Vec::new());
        let (_, ended) = listens(&seen);
        let end = if placed {
            Listened::Anchorless
        } else {
            Listened::Left
        };
        assert_eq!(ended, [end]);
        assert!(r.anchor().is_none());
    }
}

/// A text of the node's application.
fn send(r: &mut Node, now: Instant) -> Vec<Action> {
    let send = AppCommand::Send {
        notify: false,
        dst_pos: r.config.node.position,
        dst_id: name(78),
        payload: b"for another",
        tag: 0,
    };
    let mut pending = Vec::new();
    r.handle(Event::App(send), now, &mut |a| pending.push(a));
    pending
}

/// A person's message begins a burst where the node has missed its
/// anchor's last heartbeat or has no anchor, and none while it hears its
/// anchor (spec "Heartbeat").
#[test]
fn a_person_s_message_begins_a_burst_only_where_the_anchor_is_in_doubt() {
    let all = usize::from(crate::radio::CHANNELS);
    // Heard at its last watch.
    let (mut r, heard) = watching(111);
    let mut now = heard + secs(20);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    let pending = send(&mut r, now);
    let until = now + secs(10);
    assert_eq!(pings(&run(&mut r, &mut now, until, pending)), []);
    // Missed once.
    let (mut r, heard) = watching(111);
    let rotation = rotation_of(&r);
    let mut now = heard;
    let t = heard + rotation + secs(60);
    run(&mut r, &mut now, t, Vec::new());
    let pending = send(&mut r, now);
    let until = now + secs(10);
    assert_eq!(pings(&run(&mut r, &mut now, until, pending)).len(), all);
    // No anchor.
    let mut r = Node::new(Config::default(), 113);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    run(&mut r, &mut now, Instant::ZERO + secs(2000), pending);
    assert!(r.in_anchorless_mode());
    let pending = send(&mut r, now);
    let until = now + secs(10);
    assert_eq!(pings(&run(&mut r, &mut now, until, pending)).len(), all);
}

/// Whom the DATA frames in `seen` were handed to.
fn handed(seen: &[(Instant, Action)]) -> Vec<NodeId> {
    seen.iter()
        .filter_map(|&(_, a)| match a {
            Action::Transmit(f) => match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) => Some(d.dst_hop),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// A burst changes no anchor: a node in doubt of its anchor that hears
/// another relay in its burst and no frame of the anchor hands its
/// message to that relay and keeps its anchor; one that hears its anchor
/// hands it there (spec "A sleepy node's own message").
#[test]
fn a_burst_moves_the_message_and_not_the_anchor() {
    for (anchor_answers, to) in [(false, 81), (true, 80)] {
        let (mut r, heard) = watching(115);
        let rotation = rotation_of(&r);
        let mut now = heard;
        let t = heard + rotation + secs(60);
        run(&mut r, &mut now, t, Vec::new());
        let pending = send(&mut r, now);
        let t = now + secs(2);
        let mut seen = run(&mut r, &mut now, t, pending);
        hear_ping(&mut r, &mut now, 81);
        if anchor_answers {
            hear_ping(&mut r, &mut now, 80);
        }
        let t = now + secs(8);
        seen.extend(run(&mut r, &mut now, t, Vec::new()));
        assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
        assert_eq!(handed(&seen).first(), Some(&name(to)), "{anchor_answers}");
        // The relay that answered is taken when the next watch misses.
        let (_, closes) = r.watch().expect("a watch");
        run(&mut r, &mut now, closes + secs(1), Vec::new());
        assert_eq!(r.anchor().map(|a| a.id), Some(name(to)));
    }
}

/// A person's message begins a burst in a listen for the anchor too, and
/// the listen goes on (spec "Heartbeat").
#[test]
fn a_message_in_a_listen_begins_a_burst() {
    let (mut r, since) = listening(107);
    let mut now = since;
    run(&mut r, &mut now, since + secs(10), Vec::new());
    let pending = send(&mut r, now);
    let until = now + secs(10);
    let all = usize::from(crate::radio::CHANNELS);
    assert_eq!(pings(&run(&mut r, &mut now, until, pending)).len(), all);
    assert!(r.listen_since().is_some());
}

/// A person's message in doubt of the anchor, with the bucket short of a
/// burst: the burst is asked of the bucket only as its first heartbeat
/// would go, in the same step here, and given up, with no word; the
/// listen goes on. The app's scan in the same
/// state is refused at once, and says so (spec "Heartbeat").
#[test]
fn a_message_with_the_bucket_short_sends_no_burst_and_is_not_refused() {
    use crate::tables::budget::REPLY_RESERVE;
    for scan in [false, true] {
        let (mut r, since) = listening(107);
        let mut now = since;
        run(&mut r, &mut now, since + secs(10), Vec::new());
        let spend = r.radio.budget().available(now) - REPLY_RESERVE;
        r.radio.budget_mut().record(spend, now);
        let pending = match scan {
            true => {
                let mut pending = Vec::new();
                r.handle(Event::App(AppCommand::Scan), now, &mut |a| pending.push(a));
                pending
            }
            false => send(&mut r, now),
        };
        let refused = pending.contains(&Action::App(AppEvent::ScanRefused(crate::NoScan::Airtime)));
        assert_eq!(refused, scan);
        assert!(!r.bursting(), "none owed: {scan}");
        let until = now + secs(10);
        assert!(pings(&run(&mut r, &mut now, until, pending)).is_empty());
        assert!(r.listen_since().is_some());
    }
}

/// Whether `seen` holds the trace `t`.
fn traced(seen: &[(Instant, Action)], t: Trace) -> usize {
    seen.iter().filter(|&&(_, a)| a == Action::Trace(t)).count()
}

/// `r` driven a second at a time, until it asks its anchor or `limit`
/// passes. What it did, and whether it asked.
fn until_asked(r: &mut Node, now: &mut Instant, limit: Duration) -> (Vec<(Instant, Action)>, bool) {
    let end = *now + limit;
    let mut seen = Vec::new();
    while *now < end {
        let t = *now + secs(1);
        seen.extend(run(r, now, t, Vec::new()));
        if traced(&seen, Trace::AnchorAsked) > 0 {
            return (seen, true);
        }
    }
    (seen, false)
}

/// `r` hears `from` answer it, its address `address`.
fn told(
    r: &mut Node,
    now: &mut Instant,
    from: u32,
    address: Option<Position>,
) -> Vec<(Instant, Action)> {
    let mut status = r.status(*now);
    status.address = address;
    let f = crate::wire::StatusFrame::Tell {
        to: r.id(),
        from: name(from),
        status,
    };
    let p = Packet::Status(f);
    let frame = mac::frame(&p, r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
    let mut seen = Vec::new();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &frame.bytes[..frame.len as usize],
    };
    r.handle(event, *now, &mut |a| {
        if let Action::Trace(_) = a {
            seen.push((*now, a));
        }
    });
    let t = *now;
    seen.extend(run(r, now, t, Vec::new()));
    seen
}

/// A sleepy node with no place that takes an anchor beats to it, and asks
/// it after a beat; an answer lost, it asks again after a later beat, and
/// it asks no more once it takes one (spec "Beats").
#[test]
fn a_node_that_knows_no_position_asks_its_anchor_again_until_answered() {
    let (mut r, mut now) = anchored_by_its_burst(false, 79);
    assert!(!r.knows_position() && r.address().is_none());
    let rotation = r.config.numbers.boot_listen;
    let (seen, asked) = until_asked(&mut r, &mut now, rotation.mul(2));
    assert!(asked, "asked");
    let asks = seen
        .iter()
        .filter(|&&(_, a)| match a {
            Action::Transmit(f) => matches!(
                Packet::decode(f.payload()),
                Ok(Packet::Status(crate::wire::StatusFrame::Ask { to, .. })) if to == name(80)
            ),
            _ => false,
        })
        .count();
    assert_eq!(asks, 1);
    // No answer comes: it asks again.
    let (_, again) = until_asked(&mut r, &mut now, rotation.mul(2));
    assert!(again, "asked again");
    let seen = told(&mut r, &mut now, 80, Some(AWAY));
    assert_eq!(traced(&seen, Trace::AnchorTold { taken: true }), 1);
    assert_eq!(r.address(), Some(AWAY));
    let (_, more) = until_asked(&mut r, &mut now, rotation.mul(2));
    assert!(!more, "no ask once answered");
}

/// Only the first answer from its anchor after an ask, with an address
/// whose short position agrees with the one held for the anchor, gives the
/// node its address: an answer from another node, an answer with no
/// address, one that disagrees, and one not asked for are not taken
/// (spec "Beats").
#[test]
fn only_the_anchor_s_first_agreeing_answer_after_an_ask_is_taken() {
    let anchor = AWAY;
    let off = Position {
        lat: AWAY.lat + 5,
        ..AWAY
    };
    let kinds = ["other node", "no address", "disagrees", "unasked"];
    for kind in kinds {
        let (mut r, mut now) = anchored_by_its_burst(false, 79);
        let rotation = r.config.numbers.boot_listen;
        assert!(until_asked(&mut r, &mut now, rotation.mul(2)).1, "{kind}");
        let seen = match kind {
            "other node" => told(&mut r, &mut now, 81, Some(anchor)),
            "no address" => told(&mut r, &mut now, 80, None),
            "disagrees" => told(&mut r, &mut now, 80, Some(off)),
            _ => {
                // The first answer is used up; the next is not asked for.
                told(&mut r, &mut now, 80, None);
                told(&mut r, &mut now, 80, Some(anchor))
            }
        };
        assert_eq!(
            traced(&seen, Trace::AnchorTold { taken: true }),
            0,
            "{kind}"
        );
        assert_eq!(r.address(), None, "{kind}");
        assert!(!r.knows_position(), "{kind}");
    }
}

/// An answer in the anchor's name with an address whole periods off, a
/// forger's, agrees with the short position held and is taken: the limit
/// "What the protocol omits" states, the address off by those periods
/// (spec "Beats").
#[test]
fn a_forged_answer_that_agrees_is_taken() {
    let (mut r, mut now) = anchored_by_its_burst(false, 79);
    let rotation = r.config.numbers.boot_listen;
    assert!(until_asked(&mut r, &mut now, rotation.mul(2)).1);
    let forged = Position {
        lat: AWAY.lat + 65_536,
        ..AWAY
    };
    let seen = told(&mut r, &mut now, 80, Some(forged));
    assert_eq!(traced(&seen, Trace::AnchorTold { taken: true }), 1);
    assert_eq!(r.address(), Some(forged));
}

/// The short positions a node that knows no position heard before its
/// anchor's answer are rebuilt near the anchor's position right after it
/// (spec "Positions on the wire").
#[test]
fn positions_heard_before_the_answer_are_rebuilt_right_after_it() {
    let anchor = AWAY;
    let other = Position {
        lat: anchor.lat + 3000,
        lon: anchor.lon - 2000,
    };
    let (mut r, mut now) = anchored_by_its_burst(false, 79);
    // The anchor and a relay beside it, as heard by their shorts.
    let hb = |id: u32, short| Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: true,
        timing: Some(0),
        id: name(id),
        short,
        section: None,
    };
    let (a, o) = (hb(80, anchor.short()), hb(81, other.short()));
    hear(&mut r, &mut now, &Packet::Heartbeat(a));
    hear(&mut r, &mut now, &Packet::Heartbeat(o));
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert_ne!(r.neighbours.get(name(81)).map(|n| n.position), Some(other));
    let rotation = r.config.numbers.boot_listen;
    assert!(until_asked(&mut r, &mut now, rotation.mul(2)).1);
    let seen = told(&mut r, &mut now, 80, Some(anchor));
    assert_eq!(traced(&seen, Trace::AnchorTold { taken: true }), 1);
    assert_eq!(r.address(), Some(anchor));
    assert_eq!(r.neighbours.get(name(81)).map(|n| n.position), Some(other));
    assert_eq!(r.neighbours.get(name(80)).map(|n| n.position), Some(anchor));
}

/// A fixed sleepy node that reboots with its anchor stored knows its
/// position, and asks its anchor nothing (spec "Beats").
#[test]
fn a_fixed_sleepy_node_that_reboots_asks_nothing() {
    let mut r = stored(false, 65);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    let mut seen = run(&mut r, &mut now, Instant::ZERO + secs(30), pending);
    hear_from(&mut r, &mut now, name(80), false, false, None);
    assert!(r.knows_position());
    let t = now + secs(3600);
    seen.extend(run(&mut r, &mut now, t, Vec::new()));
    assert_eq!(traced(&seen, Trace::AnchorAsked), 0);
    assert!(r.address().is_some());
}

/// A sleepy node with no place searches while its anchor is not heard,
/// once the pause after a search that found nothing allows (spec "Beats").
#[test]
fn a_node_with_no_place_searches_while_its_anchor_is_not_heard() {
    let (mut r, mut now, _) = unheard(79);
    assert_eq!(r.anchor_unheard(), Some(name(80)));
    let from = now;
    let mut searches = 0;
    drive_all(
        &mut r,
        &mut now,
        from + secs(24 * 3600),
        Vec::new(),
        &mut |t, a| {
            if matches!(a, Action::Locate(until) if until > t) {
                searches += 1;
            }
        },
    );
    assert!(searches >= 1, "{searches} searches");
}

/// The anchor kept unheard heard in a listen only by a frame that times
/// nothing is not taken again as another relay: the wait goes on (spec
/// "Relay choice", A node with no place).
#[test]
fn a_kept_anchor_s_untimed_frame_does_not_end_its_wait() {
    let (mut r, mut now, _) = unheard(79);
    let rotation = r.config.numbers.boot_listen;
    assert_eq!(r.anchor_unheard(), Some(name(80)));
    until_listens(&mut r, &mut now);
    let t = now + secs(10);
    run(&mut r, &mut now, t, Vec::new());
    hear_untimed(&mut r, &mut now, 80);
    let t = now + rotation + secs(1);
    let seen = run(&mut r, &mut now, t, Vec::new());
    assert_eq!(listens(&seen).1, [Listened::Unheard]);
    assert_eq!(r.anchor_unheard(), Some(name(80)));
}

/// A node that asked and then has a place, its anchor not heard, knows
/// its anchor's position: an answer that comes after is not asked for,
/// and counts as neither taken nor refused (spec "Beats").
#[test]
fn a_place_ends_the_ask_and_its_answer_counts_for_nothing() {
    let (mut r, mut now) = anchored_by_its_burst(false, 79);
    let rotation = r.config.numbers.boot_listen;
    assert!(until_asked(&mut r, &mut now, rotation.mul(2)).1);
    until_unheard(&mut r, &mut now);
    assert_eq!(r.anchor_unheard(), Some(name(80)));
    let fix = Event::Platform(Platform::Fix {
        position: r.config.node.position,
    });
    let mut pending = Vec::new();
    r.handle(fix, now, &mut |a| pending.push(a));
    let t = now;
    run(&mut r, &mut now, t, pending);
    assert!(r.placed() && r.knows_position());
    let seen = told(&mut r, &mut now, 80, Some(AWAY));
    assert_eq!(traced(&seen, Trace::AnchorTold { taken: true }), 0);
    assert_eq!(traced(&seen, Trace::AnchorTold { taken: false }), 0);
}

/// A node with no place answered by its anchor, `seed`: what it knows,
/// and when.
fn answered(seed: u64) -> (Node, Instant) {
    let (mut r, mut now) = anchored_by_its_burst(false, seed);
    let rotation = r.config.numbers.boot_listen;
    assert!(until_asked(&mut r, &mut now, rotation.mul(2)).1);
    let seen = told(&mut r, &mut now, 80, Some(AWAY));
    assert_eq!(traced(&seen, Trace::AnchorTold { taken: true }), 1);
    assert_eq!(r.address(), Some(AWAY));
    (r, now)
}

/// A node with no place that took its anchor's answer and then takes
/// another anchor knows the new one's position, read near the old one's,
/// and asks it nothing (spec "Beats", "Positions on the wire").
#[test]
fn a_switch_after_the_answer_asks_nothing() {
    let (mut r, mut now) = answered(83);
    let rotation = r.config.numbers.boot_listen;
    until_unheard(&mut r, &mut now);
    assert_eq!(r.anchor_unheard(), Some(name(80)));
    until_listens(&mut r, &mut now);
    let t = now + secs(10);
    run(&mut r, &mut now, t, Vec::new());
    hear_ping(&mut r, &mut now, 81);
    let t = now + rotation + secs(1);
    let seen = run(&mut r, &mut now, t, Vec::new());
    assert_eq!(listens(&seen).1, [Listened::Took]);
    let anchor = r.anchor().expect("an anchor");
    assert_eq!(anchor.id, name(81));
    assert_eq!(anchor.position, Some(AWAY));
    assert_eq!(r.address(), Some(AWAY));
    let (_, asked) = until_asked(&mut r, &mut now, rotation.mul(2));
    assert!(!asked, "asks nothing");
}

/// A node with no place answered by its anchor, then plugged in, is a
/// relay with no anchor and no place: it still reads near the anchor's
/// position, and takes its application's message, which it hands to a
/// relay it hears, with no burst owed (spec "Positions on the wire",
/// "Sleepy nodes", "Receiving DATA").
#[test]
fn an_answered_node_plugged_in_reads_near_its_old_anchor_and_sends() {
    let (mut r, mut now) = answered(84);
    let power = Event::Platform(Platform::Power { external: true });
    let mut pending = Vec::new();
    r.handle(power, now, &mut |a| pending.push(a));
    let t = now + secs(1);
    run(&mut r, &mut now, t, pending);
    assert!(!r.sleepy() && !r.placed() && r.anchor().is_none());
    assert_eq!(r.reads_near(), Some(AWAY));
    let beside = Position {
        lat: AWAY.lat + 3000,
        lon: AWAY.lon - 2000,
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
        id: name(82),
        short: beside.short(),
        section: None,
    };
    hear(&mut r, &mut now, &Packet::Heartbeat(hb));
    assert_eq!(r.neighbours.get(name(82)).map(|n| n.position), Some(beside));
    assert!(r.accepts_send(now));
    let pending = send(&mut r, now);
    let t = now + secs(5);
    let seen = run(&mut r, &mut now, t, pending);
    assert!(!handed(&seen).is_empty(), "handed on");
    assert!(r.burst_due_at().is_none(), "no burst without a place");
}

/// A node with no place that knows no position, its anchor silent, sends
/// its person's message to a relay that answered its burst (spec "Beats",
/// "A sleepy node's own message").
#[test]
fn an_own_message_with_a_silent_anchor_goes_to_a_relay_that_answered() {
    let (mut r, mut now, _) = unheard(85);
    assert_eq!(r.anchor_unheard(), Some(name(80)));
    assert!(!r.knows_position());
    let pending = send(&mut r, now);
    let t = now + secs(2);
    let mut seen = run(&mut r, &mut now, t, pending);
    assert!(!pings(&seen).is_empty(), "a burst");
    hear_ping(&mut r, &mut now, 81);
    let t = now + secs(8);
    seen.extend(run(&mut r, &mut now, t, Vec::new()));
    assert_eq!(handed(&seen).first(), Some(&name(81)));
}

/// A relay about to turn sleepy still holds mail to its neighbours: a
/// sleepy node in its first rotation or in anchorless mode takes it as
/// its anchor (spec "Nodes"; roadmap D284).
#[test]
fn a_sleepy_node_takes_a_relay_about_to_turn_sleepy_as_its_anchor() {
    for (alone, seed) in [(10, 91), (1000, 93)] {
        let mut r = Node::new(Config::default(), seed);
        let pending = on_battery(&mut r);
        let mut now = Instant::ZERO;
        run(&mut r, &mut now, Instant::ZERO + secs(alone), pending);
        assert!(r.booting() || r.in_anchorless_mode(), "alone {alone}");
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Leaving,
            carried: false,
            home: r.home,
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: name(80),
            short: r.config.node.position.short(),
            section: None,
        };
        hear(&mut r, &mut now, &Packet::Heartbeat(hb));
        assert_eq!(r.anchor().map(|a| a.id), Some(name(80)), "alone {alone}");
    }
}

/// A sleepy node that took as its anchor a relay heard only by its
/// burst's heartbeat, and heard nothing more in the rotation it chose in,
/// watches for it by the slots that heartbeat's timing told: the relay's
/// slots on the node's channel, whole rotations after the one the
/// heartbeat named (spec "Heartbeat", "Relay choice").
#[test]
fn an_anchor_taken_by_its_burst_is_watched_by_its_timing() {
    let (mut r, taken) = anchored_by_its_burst(true, 119);
    let mut now = taken;
    let t = taken + r.config.numbers.boot_listen + secs(1);
    run(&mut r, &mut now, t, Vec::new());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    let at = r.watch_at().expect("a watch");
    // The heartbeat named a slot just begun on the node's channel.
    let every = rotation_of(&r).as_micros();
    let d = at.since(taken).as_micros();
    let off = d.abs_diff((d + every / 2) / every * every);
    assert!(off < 20_000, "{at:?}: {off} us off a slot");
}

/// A heartbeat sent on another channel and taken on the node's own is
/// rejected whole: the node says so in its trace and nothing else, its
/// sender's entry is as it was, with no level, slot, time heard, section
/// or mark in a listen, a sender it has none of gets none, and no run of
/// pieces is
/// followed (spec "Heartbeat"; "Updates over the mesh").
#[test]
fn a_heartbeat_from_another_channel_changes_nothing() {
    for d in [-3i8, -2, -1, 1, 2, 3] {
        let (mut r, now) = anchored_by_its_burst(true, 1);
        let home = r.home;
        let Some(sent_on) = Channel::new((home.index() as i8 + d) as u8) else {
            continue;
        };
        // As in a listen for its anchor that has heard it not yet.
        r.neighbours.listen_begins();
        let before = *r.neighbours.get(name(80)).expect("the anchor's entry");
        assert!(!before.beat_in_listen);
        let section = crate::update::Section {
            runs: 0,
            image: None,
            complete: 0,
            have: 0,
        };
        for id in [name(80), name(81)] {
            let hb = Heartbeat {
                sent: crate::wire::sent_bits(sent_on),
                role: HeartbeatRole::Relay,
                carried: false,
                home,
                formats: crate::wire::Formats::OURS,
                map_point: false,
                ping: false,
                timing: None,
                id,
                short: r.config.node.position.short(),
                section: Some(section),
            };
            assert!(hb.on_time_slot());
            let mut buf = [0; crate::event::MAX_FRAME];
            let len = Packet::Heartbeat(hb).encode(&mut buf).unwrap();
            let event = Event::Received {
                channel: home,
                rssi_dbm: -60,
                snr_db: 10,
                bytes: &buf[..len],
            };
            let mut seen = Vec::new();
            r.handle(event, now + Duration::from_millis(5), &mut |a| seen.push(a));
            assert_eq!(
                seen,
                [Action::Trace(Trace::OffChannel { id, channel: home })],
                "{d} channels off"
            );
        }
        assert_eq!(
            r.neighbours.get(name(80)),
            Some(&before),
            "{d} channels off"
        );
        assert!(r.neighbours.get(name(81)).is_none(), "{d} channels off");
        assert!(!r.spread.take_slot_heard(), "{d} channels off");
    }
}

/// A sleepy node back from a reboot it closed for, the time away measured
/// within the allowance and its anchor's slots in the kept table, keeps
/// its watches, the first widened as after a miss and the next as after
/// two, and listens for the anchor at the second miss since the boot; with the ends wider apart,
/// the time away bounded only or not known, it listens at once (spec
/// "Relay choice", After a reboot).
#[test]
fn a_reboot_with_the_time_away_measured_keeps_the_watches() {
    let away = secs(60);
    let ends = |shorter: Duration, longer: Option<Duration>| crate::Away { shorter, longer };
    for (given, keeps) in [
        (ends(away, Some(away + Duration::from_millis(250))), true),
        (ends(away, Some(away + secs(2))), false),
        (ends(Duration::ZERO, Some(away)), false),
        (ends(Duration::ZERO, None), false),
    ] {
        let (r, heard) = watching(109);
        let kept: Vec<_> = r.remembered(heard).collect();
        let t0 = heard + away;
        let mut b = stored(true, 109);
        b.rebooted(given, None, t0);
        for k in &kept {
            b.remember(k, t0);
        }
        let mut pending = Vec::new();
        b.handle(Event::Wakeup, t0, &mut |a| pending.push(a));
        let power = Platform::Power { external: false };
        b.handle(Event::Platform(power), t0, &mut |a| pending.push(a));
        assert!(b.sleepy());
        assert_eq!(b.listen_since().is_none(), keeps, "{given:?}");
        if !keeps {
            continue;
        }
        assert!(b.watch_at().is_some(), "it watches");
        let rotation = rotation_of(&b);
        let mut now = t0;
        let seen = run(&mut b, &mut now, t0 + rotation.mul(3), pending);
        let open = missed(&seen);
        assert_eq!(open.len(), 2, "{open:?}");
        assert!(open[0] >= secs(1), "the first watch is widened: {open:?}");
        assert!(open[1] >= open[0] + secs(1), "and the next wider: {open:?}");
        assert_eq!(listens(&seen).0[0], ListenWhy::Reboot);
    }
    // Measured within the allowance, but no table kept: it listens.
    let mut b = stored(true, 109);
    b.rebooted(
        ends(away, Some(away + Duration::from_millis(250))),
        None,
        Instant::ZERO,
    );
    boot_at(&mut b, Instant::ZERO);
    assert!(b.listen_since().is_some(), "no timing kept");
}

/// A node that watched its anchor 80, back from a reboot it closed for
/// with the time away measured within the allowance, at the boot: the
/// actions to drive.
fn kept_watch_reboot(seed: u64) -> (Node, Instant, Vec<Action>) {
    let away = secs(60);
    let (r, heard) = watching(seed);
    let kept: Vec<_> = r.remembered(heard).collect();
    let t0 = heard + away;
    // Its home is its anchor's, as it was before the reboot.
    let mut b = stored_on(true, seed, r.home);
    let given = crate::Away {
        shorter: away,
        longer: Some(away + Duration::from_millis(250)),
    };
    b.rebooted(given, None, t0);
    for k in &kept {
        b.remember(k, t0);
    }
    let pending = boot_at(&mut b, t0);
    assert!(b.listen_since().is_none() && b.watch_at().is_some());
    (b, t0, pending)
}

/// Back from a reboot that kept its watches, a node has missed no
/// heartbeat of its anchor: until a watch misses, its own message begins
/// no burst and goes to the anchor, which its status counts heard (spec
/// "Relay choice", After a reboot).
#[test]
fn a_kept_watch_trusts_its_anchor_until_a_miss() {
    let (mut b, t0, pending) = kept_watch_reboot(109);
    let (from, _) = b.watch().expect("a watch");
    let mut now = t0;
    let t = from - Duration::from_millis(1);
    assert!(t > t0 + secs(1), "room before the watch");
    run(&mut b, &mut now, t, pending);
    assert!(!b.anchor_in_doubt() && !b.anchor_silent());
    assert_eq!(b.anchor_unheard(), None);
    let live = b.neighbours.live(now).count();
    assert!(b.neighbours.live(now).any(|(_, n)| n.id == name(80)));
    assert_eq!(usize::from(b.neighbour_counts(now).heard), live);
    let pending = send(&mut b, now);
    let seen = run(&mut b, &mut now, t + Duration::from_millis(500), pending);
    assert_eq!(pings(&seen), []);
    assert_eq!(handed(&seen).first(), Some(&name(80)), "to the anchor");
}

/// The first watch after a reboot that kept the watches counts as the
/// second miss in a row, reckoned from the boot: a relay heard between
/// the boot and that watch's opening is taken when it misses, unless a
/// frame of the anchor came there too, which keeps the anchor, counted
/// heard (spec "Relay choice", After a reboot).
#[test]
fn a_kept_watch_reckons_its_first_miss_from_the_boot() {
    for anchor_heard in [false, true] {
        let (mut b, t0, pending) = kept_watch_reboot(109);
        let (from, to) = b.watch().expect("a watch");
        let mut now = t0;
        let t = from - secs(1);
        assert!(t > t0 + secs(1), "room before the watch");
        run(&mut b, &mut now, t, pending);
        hear_from(&mut b, &mut now, name(81), false, false, None);
        if anchor_heard {
            hear_data_from_anchor(&mut b, &mut now);
        }
        assert!(now < from, "both before the watch");
        let seen = run(&mut b, &mut now, to + secs(1), Vec::new());
        assert_eq!(missed(&seen).len(), 1, "{anchor_heard}");
        let taken = if anchor_heard { name(80) } else { name(81) };
        assert_eq!(b.anchor().map(|a| a.id), Some(taken), "{anchor_heard}");
        assert_eq!(b.anchor_unheard(), None, "{anchor_heard}");
        let live = b.neighbours.live(now).count();
        assert_eq!(usize::from(b.neighbour_counts(now).heard), live);
    }
}

/// [`stored`], its own reboot, booted at `at` on its battery: the
/// actions to drive.
pub(super) fn boot_at(r: &mut Node, at: Instant) -> Vec<Action> {
    let mut pending = Vec::new();
    let mut keep = |a: Action| {
        if matches!(a, Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_)) {
            pending.push(a);
        }
    };
    r.handle(Event::Wakeup, at, &mut keep);
    let power = Platform::Power { external: false };
    r.handle(Event::Platform(power), at, &mut keep);
    assert!(r.sleepy());
    pending
}

/// When the listens in `seen` ended.
pub(super) fn listens_ended_at(seen: &[(Instant, Action)]) -> Vec<Instant> {
    seen.iter()
        .filter_map(|&(t, a)| match a {
            Action::Trace(Trace::AnchorListened { .. }) => Some(t),
            _ => None,
        })
        .collect()
}

/// `r` hears its anchor 80 hand it a DATA for it at `now`.
fn hear_data_from_anchor(r: &mut Node, now: &mut Instant) {
    let data = crate::wire::Data {
        notify: false,
        wrong: 0,
        sender_home: r.home,
        dst_hop: r.id(),
        src_hop: name(80),
        dst_pos: r.config.node.position,
        dst_id: r.id(),
        hops: 1,
        payload: b"for you",
    };
    hear(r, now, &Packet::Data(data));
}

/// A reboot with the anchor stored listens for it two worst-case
/// rotations, 390 s, with no watch; a heartbeat of the anchor that times
/// its slots ends the listen at once and keeps the anchor, which is then
/// watched, whether it comes at once or late in the listen (spec "Relay
/// choice", after a reboot).
#[test]
fn a_reboot_keeps_its_anchor_at_the_anchor_s_heartbeat() {
    for at in [secs(5), secs(300), secs(389)] {
        let mut r = stored(true, 121);
        let pending = on_battery(&mut r);
        assert_eq!(
            r.listen_ends(),
            Some(Instant::ZERO + r.config.numbers.boot_listen.mul(2))
        );
        assert!(r.watch().is_none(), "no watch");
        let mut now = Instant::ZERO;
        run(&mut r, &mut now, Instant::ZERO + at, pending);
        assert!(r.listen_since().is_some(), "{at:?}");
        hear_from(&mut r, &mut now, name(80), false, false, None);
        assert!(r.listen_since().is_none(), "{at:?}");
        assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
        assert!(r.watch_at().is_some(), "{at:?}: it watches");
    }
}

/// A reboot whose listen hears only the anchor's frames to others keeps
/// nothing by them: at 390 s it takes the strongest other relay heard by a
/// heartbeat, or, with none, a placed node is in anchorless mode (spec
/// "Relay choice", after a reboot).
#[test]
fn a_reboot_s_listen_keeps_no_anchor_by_its_frames_to_others() {
    for other in [true, false] {
        let mut r = stored(true, 123);
        let pending = on_battery(&mut r);
        let mut now = Instant::ZERO;
        let mut seen = run(&mut r, &mut now, Instant::ZERO + secs(60), pending);
        hear_untimed(&mut r, &mut now, 80);
        if other {
            hear_ping(&mut r, &mut now, 81);
        }
        let t = now + secs(100);
        seen.extend(run(&mut r, &mut now, t, Vec::new()));
        hear_untimed(&mut r, &mut now, 80);
        seen.extend(run(&mut r, &mut now, Instant::ZERO + secs(400), Vec::new()));
        let outcome = match other {
            true => Listened::Took,
            false => Listened::Anchorless,
        };
        assert_eq!(listens(&seen).1, [outcome], "other {other}");
        assert_eq!(
            listens_ended_at(&seen),
            [Instant::ZERO + r.config.numbers.boot_listen.mul(2)],
            "other {other}"
        );
        let anchor = r.anchor().map(|a| a.id);
        assert_eq!(anchor, other.then(|| name(81)), "other {other}");
        assert_eq!(r.in_anchorless_mode(), !other);
    }
}

/// An anchor that delivers to the node in the listen, its heartbeats lost,
/// is there and takes the node's mail: each DATA it sends to the node keeps
/// the listen going a worst-case rotation after it, and its first heartbeat
/// heard keeps it (spec "Relay choice", after a reboot).
#[test]
fn a_working_anchor_whose_heartbeats_are_lost_is_kept() {
    let mut r = stored(true, 125);
    let rotation = r.config.numbers.boot_listen;
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    let mut seen = run(&mut r, &mut now, Instant::ZERO + secs(300), pending);
    for k in 0..4 {
        let heard = now;
        hear_data_from_anchor(&mut r, &mut now);
        assert_eq!(r.listen_ends(), Some(heard + rotation), "frame {k}");
        let t = heard + secs(180);
        seen.extend(run(&mut r, &mut now, t, Vec::new()));
        assert!(r.listen_since().is_some(), "frame {k}");
    }
    assert_eq!(listens(&seen).1, []);
    hear_from(&mut r, &mut now, name(80), false, false, None);
    assert!(r.listen_since().is_none());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert!(r.watch_at().is_some());
}

/// [`watching`], rebooted into a new image 10 s later, its time away
/// bounded only, which keeps its neighbour table with the anchor's entry:
/// the node, when it booted, and the actions to drive. It listens for the
/// anchor.
fn rebooted_with_its_table(seed: u64) -> (Node, Instant, Vec<Action>) {
    let (old, heard) = watching(seed);
    let kept: Vec<crate::Kept> = old.remembered(heard).collect();
    let mut r = stored(true, seed);
    let away = secs(10);
    let at = heard + away;
    let bounded = crate::Away {
        shorter: Duration::ZERO,
        longer: Some(away),
    };
    r.rebooted(bounded, None, at);
    for k in &kept {
        r.remember(k, at);
    }
    assert!(r.neighbours.get(name(80)).is_some_and(|n| n.slotted()));
    let pending = boot_at(&mut r, at);
    assert_eq!(r.listen_since(), Some(at));
    (r, at, pending)
}

/// The ACK of the node's own hand-over, from its anchor or another relay,
/// in the listen after a reboot, does not keep the listen going: it
/// answers the node's own sending, and a node that sent often would keep
/// its receiver on (spec "Relay choice", after a reboot).
#[test]
fn an_ack_of_the_node_s_hand_over_does_not_keep_the_listen_going() {
    for from in [80, 81] {
        let (mut r, at, pending) = rebooted_with_its_table(127);
        let rotation = r.config.numbers.boot_listen;
        let mut now = at;
        run(&mut r, &mut now, at + secs(200), pending);
        let mut pending = send(&mut r, now);
        let mut data = None;
        let end = now + secs(30);
        while data.is_none() {
            assert!(now < end, "nothing handed over");
            let t = now + Duration::from_millis(20);
            let seen = run(&mut r, &mut now, t, core::mem::take(&mut pending));
            data = seen.iter().find_map(|&(_, a)| match a {
                Action::Transmit(f) => match Packet::decode(f.payload()) {
                    Ok(Packet::Data(d)) => Some((d.dst_hop, d.msg_id())),
                    _ => None,
                },
                _ => None,
            });
        }
        let (to, id) = data.expect("handed over");
        assert_eq!(to, name(80), "to the anchor");
        let ack = crate::wire::Ack {
            msg_id: id.wire(),
            from: name(from),
            to: r.id(),
            outcome: Outcome::Taken,
        };
        let acked = now;
        hear(&mut r, &mut now, &Packet::Ack(ack));
        let ends = r.listen_ends().expect("listens");
        assert!(ends < acked + rotation, "from {from}");
        assert_eq!(
            ends,
            at + r.config.numbers.boot_listen.mul(2),
            "from {from}"
        );
    }
}

/// A reboot into a new image keeps the neighbour table, with the anchor's
/// entry: a DATA of the anchor to the node in the listen, which marks the
/// entry heard, does not keep or re-take it at the end, and with no other
/// relay heard by a heartbeat a placed node is in anchorless mode (spec
/// "Relay choice", after a reboot).
#[test]
fn a_reboot_with_its_table_kept_does_not_retake_the_anchor_by_its_frames() {
    let (mut r, at, pending) = rebooted_with_its_table(129);
    let mut now = at;
    let mut seen = run(&mut r, &mut now, at + secs(60), pending);
    hear_data_from_anchor(&mut r, &mut now);
    seen.extend(run(&mut r, &mut now, at + secs(400), Vec::new()));
    assert_eq!(listens(&seen).1, [Listened::Anchorless]);
    assert_eq!(
        listens_ended_at(&seen),
        [at + r.config.numbers.boot_listen.mul(2)]
    );
    assert!(r.in_anchorless_mode());
}

/// An anchor that turns carried in the listen after a reboot is left at
/// its end: its heartbeats, which still time its slots, do not end the
/// listen, and with no other relay a placed node is in anchorless mode
/// (spec "Relay choice", An anchor that turns carried or sleepy).
#[test]
fn an_anchor_turned_carried_in_a_reboot_s_listen_is_left_at_its_end() {
    let mut r = stored(true, 131);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    let mut seen = run(&mut r, &mut now, Instant::ZERO + secs(60), pending);
    hear_from(&mut r, &mut now, name(80), false, true, None);
    assert!(r.listen_since().is_some(), "listens on");
    seen.extend(run(&mut r, &mut now, Instant::ZERO + secs(400), Vec::new()));
    assert_eq!(listens(&seen).1, [Listened::Anchorless]);
    assert!(r.in_anchorless_mode());
}

/// A sleepy node's own anchor, heard with its neighbour table full of live
/// relays that hold mail, takes the place of the entry heard longest ago,
/// so that it is followed by its timing (spec "Neighbour table",
/// eviction); any other relay would be turned away.
#[test]
fn the_anchor_heard_with_a_full_table_is_admitted() {
    let mut r = stored(true, 133);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    run(&mut r, &mut now, Instant::ZERO + secs(10), pending);
    for k in 0..NEIGHBOURS as u32 {
        hear_from(&mut r, &mut now, name(200 + k), false, false, None);
        let t = now + Duration::from_millis(100);
        run(&mut r, &mut now, t, Vec::new());
    }
    assert!(r.neighbours.iter().count() == NEIGHBOURS, "full");
    hear_from(&mut r, &mut now, name(81), false, false, None);
    assert!(r.neighbours.get(name(81)).is_none(), "another turned away");
    assert!(r.listen_since().is_some());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    assert!(r.neighbours.get(name(80)).is_some_and(|n| n.slotted()));
    assert!(r.neighbours.get(name(200)).is_none(), "the oldest gave way");
    assert!(r.listen_since().is_none());
    assert!(r.watch_at().is_some());
}

/// `r` hears at `now` a heartbeat of the relay `id`, which times its slots,
/// sent on the channel after the node's home and decoded on its home.
fn hear_from_next_channel(r: &mut Node, now: &mut Instant, id: NodeId) -> Vec<(Instant, Action)> {
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id,
        short: r.config.node.position.short(),
        section: None,
    };
    let f = mac::frame(&Packet::Heartbeat(hb), r.home.next(), MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -60,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    let mut pending = Vec::new();
    r.handle(event, *now, &mut |a| pending.push(a));
    let until = *now;
    run(r, now, until, pending)
}

/// The anchor's heartbeat decoded from another channel, in the listen
/// after a reboot, is rejected: the listen goes on, with no watch, until
/// a heartbeat sent on the node's channel keeps the anchor (spec "Relay
/// choice", after a reboot; "Heartbeat").
#[test]
fn a_reboot_s_listen_is_not_ended_by_the_anchor_s_heartbeat_from_another_channel() {
    let mut r = stored(true, 131);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    run(&mut r, &mut now, Instant::ZERO + secs(60), pending);
    let seen = hear_from_next_channel(&mut r, &mut now, name(80));
    assert_eq!(listens(&seen).1, []);
    assert!(r.listen_since().is_some(), "it listens on");
    assert!(r.watch().is_none(), "no watch");
    hear_from(&mut r, &mut now, name(80), false, false, None);
    assert!(r.listen_since().is_none());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
}

/// A relay heard in the listen after a reboot only by a heartbeat decoded
/// from another channel was not heard: at 390 s the node does not take
/// it, and a placed node is in anchorless mode (spec "Relay choice",
/// after a reboot; "Heartbeat").
#[test]
fn a_reboot_s_listen_takes_no_relay_heard_only_from_another_channel() {
    let mut r = stored(true, 133);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    let mut seen = run(&mut r, &mut now, Instant::ZERO + secs(60), pending);
    seen.extend(hear_from_next_channel(&mut r, &mut now, name(81)));
    assert!(r.neighbours.get(name(81)).is_none(), "no entry");
    seen.extend(run(&mut r, &mut now, Instant::ZERO + secs(400), Vec::new()));
    assert_eq!(listens(&seen).1, [Listened::Anchorless]);
    assert_eq!(r.anchor().map(|a| a.id), None);
    assert!(r.in_anchorless_mode());
}

/// A sleepy node whose anchor was last heard longer ago than a relay's
/// entry lasts, counting the time away, keeps the anchor's entry across a
/// reboot it closed for: an anchor's entry never expires (spec "Relay
/// choice"), and with the time away measured it keeps its watches.
#[test]
fn the_anchor_s_entry_outlasts_a_reboot_however_old() {
    let (r, heard) = watching(131);
    let kept: Vec<_> = r.remembered(heard).collect();
    let away = secs(600);
    let t0 = heard + away;
    let mut b = stored(true, 131);
    let given = crate::Away {
        shorter: away,
        longer: Some(away + Duration::from_millis(100)),
    };
    b.rebooted(given, None, t0);
    for k in &kept {
        b.remember(k, t0);
    }
    assert!(b.neighbours.get(name(80)).is_some(), "the anchor's entry");
    boot_at(&mut b, t0);
    assert!(b.listen_since().is_none(), "it keeps its watches");
    assert!(b.watch_at().is_some());
}
