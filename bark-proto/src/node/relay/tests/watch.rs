//! A sleepy node's misses of its anchor, the watch that widens with them,
//! its listens for the anchor and the bursts a person's message begins
//! (spec "Relay choice", "Heartbeat").

use super::super::anchor::Follow;
use super::*;
use crate::event::{ListenWhy, Listened};
use crate::node::heartbeat_interval;
use crate::store::{Role, Stored};
use std::vec;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// What `r` did, driven from `pending` until `until`: each trace and each
/// frame it sent, with when.
fn run(
    r: &mut Relay,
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
fn listens(seen: &[(Instant, Action)]) -> (Vec<ListenWhy>, Vec<Listened>) {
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

/// `r` hears at `now` a heartbeat of the fixed relay `id`: its burst's if
/// `ping`, else its slot heartbeat on time; `carried` and on `home`, else
/// on `r`'s home channel, as given.
fn hear_from(
    r: &mut Relay,
    now: &mut Instant,
    id: NodeId,
    ping: bool,
    carried: bool,
    home: Option<Channel>,
) {
    let hb = Heartbeat {
        sleepy: false,
        anchorless: false,
        carried,
        home: home.unwrap_or(r.home),
        format: crate::wire::FORMAT,
        map_point: false,
        leaving: false,
        ping,
        timing: None,
        id,
        short: r.config.node.position.short(),
        section: None,
    };
    hear(r, now, &Packet::Heartbeat(hb));
}

/// `r` hears the relay `id`'s burst's heartbeat at `now`.
fn hear_ping(r: &mut Relay, now: &mut Instant, id: u32) {
    hear_from(r, now, name(id), true, false, None);
}

/// A sleepy node, `placed` or not, alone past its boot until 1000 s,
/// which then takes the relay 80 as its first anchor on hearing its
/// burst's heartbeat, a frame that times nothing.
fn anchored_by_a_ping(placed: bool, seed: u64) -> (Relay, Instant) {
    let config = Config {
        node: NodeFacts {
            placed,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Relay::new(config, seed);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    let t = Instant::ZERO + secs(1000);
    run(&mut r, &mut now, t, pending);
    assert!(r.in_anchorless_mode());
    hear_ping(&mut r, &mut now, 80);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert!(r.neighbours.get(name(80)).is_some_and(|n| !n.slotted));
    (r, t)
}

/// A sleepy node with the relay 80 stored as its anchor, which reboots by
/// its power, or as its own reboot if `own`.
fn stored(own: bool, seed: u64) -> Relay {
    let place = Config::default().node.position;
    let stored = Stored {
        home: Channel::new(3).unwrap(),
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
    Relay::new(config, seed)
}

/// How long each watch for the anchor in `seen` that missed was open.
fn missed(seen: &[(Instant, Action)]) -> Vec<Duration> {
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

/// [`anchored_by_a_ping`], placed, past its first choice, which then
/// hears the anchor's slot heartbeat on time, and so watches for the
/// next. The node and when it heard that heartbeat.
fn watching(seed: u64) -> (Relay, Instant) {
    let (mut r, taken) = anchored_by_a_ping(true, seed);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    let t = taken + rotation + secs(1);
    run(&mut r, &mut now, t, Vec::new());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    assert!(r.watch_at().is_some(), "it watches");
    (r, now)
}

/// The anchor's rotation as `r` reckons it.
fn rotation_of(r: &Relay) -> Duration {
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
    hear_ping(&mut r, &mut now, 80);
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
        hear_ping(&mut r, &mut now, 80);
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
    hear_ping(&mut r, &mut now, 80);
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

/// A sleepy node that took as its anchor a relay heard only by frames that
/// time nothing has no watch to widen: from its first choice it misses the
/// anchor once a worst-case rotation, and listens for it at the second
/// (spec "Relay choice", asleep).
#[test]
fn an_anchor_with_no_timing_is_listened_for_at_the_second_rotation() {
    let (r, since) = listening(107);
    assert!(matches!(r.follow(), Some(Follow::Listen { .. })));
    let taken = Instant::ZERO + secs(1000);
    assert_eq!(since, taken + r.config.numbers.boot_listen.mul(3));
}

/// [`anchored_by_a_ping`], placed, in the listen its second rotation
/// without the anchor began. The node and when the listen began.
fn listening(seed: u64) -> (Relay, Instant) {
    let (mut r, taken) = anchored_by_a_ping(true, seed);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    let seen = run(
        &mut r,
        &mut now,
        taken + rotation.mul(3) + secs(1),
        Vec::new(),
    );
    assert_eq!(listens(&seen).0, [ListenWhy::Silent]);
    assert_eq!(pings(&seen), []);
    let since = r.listen_since().expect("listens");
    (r, since)
}

/// The ends of a listen for the anchor (spec "Relay choice"): a frame of
/// the anchor heard in it keeps it; else the strongest relay that holds
/// mail heard in it is taken; else a placed node is in anchorless mode.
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
        if let Some(id) = heard {
            hear_ping(&mut r, &mut now, id);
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

/// A node with no place, which could not be found in anchorless mode,
/// keeps an anchor its listen did not hear, and listens again only once it
/// has decoded a frame or gained a place (spec "Relay choice").
#[test]
fn a_node_with_no_place_keeps_its_anchor_until_it_hears_a_frame() {
    for by_place in [false, true] {
        let (mut r, taken) = anchored_by_a_ping(false, 79);
        let rotation = r.config.numbers.boot_listen;
        let mut now = taken;
        let quiet = taken + rotation.mul(9);
        let seen = run(&mut r, &mut now, quiet, Vec::new());
        assert_eq!(
            listens(&seen),
            (vec![ListenWhy::Silent], vec![Listened::Unheard])
        );
        assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
        assert!(!r.in_anchorless_mode());
        if by_place {
            let fix = Event::Platform(Platform::Fix {
                position: r.config.node.position,
            });
            let mut pending = Vec::new();
            r.handle(fix, now, &mut |a| pending.push(a));
            run(&mut r, &mut now, quiet, pending);
        } else {
            hear_neighbour(&mut r, &mut now, name(70), true);
        }
        let seen = run(&mut r, &mut now, quiet + rotation.mul(3), Vec::new());
        assert_eq!(listens(&seen).0, [ListenWhy::Silent], "by place {by_place}");
    }
}

/// The share of the time from `now` to `to` in which `r`, driven, was let
/// receive duty-cycled: the sniff under way at `now`, and each
/// `Action::Sniff`, until its end, the next `Sniff` or the next `Listen`,
/// whichever comes first.
fn sniffed_share(r: &mut Relay, now: &mut Instant, to: Instant) -> f64 {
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
/// between its windows and watches, with a place or without one: one with
/// no place sends no beat, so no beat due keeps its radio on (spec "Sleepy
/// nodes", "Position").
#[test]
fn a_node_with_no_place_and_an_anchor_receives_duty_cycled() {
    for placed in [true, false] {
        let (mut r, taken) = anchored_by_a_ping(placed, 79);
        let mut now = taken;
        let t = taken + r.config.numbers.boot_listen + secs(1);
        run(&mut r, &mut now, t, Vec::new());
        hear_from(&mut r, &mut now, name(80), false, false, None);
        assert!(r.watch_at().is_some(), "placed {placed}: it watches");
        let to = now + rotation_of(&r).mul(2);
        let share = sniffed_share(&mut r, &mut now, to);
        assert!(share > 0.9, "placed {placed}: {share}");
        if !placed {
            // Given a place, it beats at once.
            let fix = Event::Platform(Platform::Fix {
                position: r.config.node.position,
            });
            let mut pending = Vec::new();
            r.handle(fix, now, &mut |a| pending.push(a));
            let t = now + secs(1);
            let seen = run(&mut r, &mut now, t, pending);
            assert!(seen.iter().any(|(_, a)| matches!(a, Action::Transmit(_))));
        }
    }
}

/// A node with no place that keeps a silent anchor whose slots it knows
/// watches for it no wider as the days go (spec "Relay choice").
#[test]
fn a_silent_anchor_s_watch_does_not_grow() {
    let (mut r, taken) = anchored_by_a_ping(false, 79);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    run(&mut r, &mut now, taken + rotation + secs(1), Vec::new());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    let width = |r: &Relay| r.watch().map(|(from, to)| to.since(from));
    run(&mut r, &mut now, taken + secs(4000), Vec::new());
    assert!(matches!(r.follow(), Some(Follow::Unheard { .. })));
    let first = width(&r).expect("a watch");
    run(&mut r, &mut now, taken + secs(3 * 86_400), Vec::new());
    assert_eq!(width(&r), Some(first));
    assert!(first < secs(5), "{first:?}");
}

/// The same while it decodes now and then a frame of a node that holds no
/// mail, which ends each wait unheard: its misses and listens come round
/// again, and its watch stays as wide as it was, where the clocks' drift
/// since the anchor's last heartbeat would in days have it watch a whole
/// rotation (spec "Relay choice").
#[test]
fn a_silent_anchor_s_watch_does_not_grow_through_listens() {
    let (mut r, taken) = anchored_by_a_ping(false, 79);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    run(&mut r, &mut now, taken + rotation + secs(1), Vec::new());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    let width = |r: &Relay| r.watch().map(|(from, to)| to.since(from));
    let first = width(&r).expect("a watch");
    let mut listened = 0;
    let mut widest = first;
    for hour in 1..=72u64 {
        let seen = run(&mut r, &mut now, taken + secs(3600 * hour), Vec::new());
        listened += listens(&seen).1.len();
        // A sleepy neighbour alone: a frame, of a node that holds no mail.
        hear_neighbour(&mut r, &mut now, name(70), true);
        if matches!(r.follow(), Some(Follow::Asleep { missed: 0, .. })) {
            widest = widest.max(width(&r).expect("a watch"));
        }
    }
    assert!(listened > 10, "{listened} listens");
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert!(widest < first + secs(1), "{first:?} then {widest:?}");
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
    let mut r = Relay::new(Config::default(), 87);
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

/// An anchor heard carried, with no other relay live, is listened for at
/// once, and that listen does not keep it (spec "Relay choice").
#[test]
fn an_anchor_turned_carried_with_no_other_is_listened_for() {
    for placed in [true, false] {
        let (mut r, taken) = anchored_by_a_ping(placed, 89);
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
fn send(r: &mut Relay, now: Instant) -> Vec<Action> {
    let send = AppCommand::Send {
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
    let mut r = Relay::new(Config::default(), 113);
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
