//! A sleepy node's misses of its anchor, its checks of it by a burst and
//! its listens for it (spec "Relay choice").

use super::super::anchor::Follow;
use super::*;
use crate::event::{CheckWhy, Checked, ListenWhy, Listened};
use crate::store::{Role, Stored};
use crate::tables::budget::REPLY_RESERVE;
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

/// When the checks in `seen` began, and why.
fn checks(seen: &[(Instant, Action)]) -> Vec<(Instant, CheckWhy)> {
    seen.iter()
        .filter_map(|&(t, a)| match a {
            Action::Trace(Trace::AnchorCheck { why, .. }) => Some((t, why)),
            _ => None,
        })
        .collect()
}

/// What the checks in `seen` decided.
fn decided(seen: &[(Instant, Action)]) -> Vec<Checked> {
    seen.iter()
        .filter_map(|&(_, a)| match a {
            Action::Trace(Trace::AnchorChecked { outcome, .. }) => Some(outcome),
            _ => None,
        })
        .collect()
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

/// [`anchored_by_a_ping`], placed, driven to the first check of the
/// anchor: its first choice's rotation and two more, each a miss. The
/// node and when the check began.
fn checking(seed: u64) -> (Relay, Instant) {
    let (mut r, taken) = anchored_by_a_ping(true, seed);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    let began = taken + rotation.mul(3);
    let seen = run(&mut r, &mut now, began, Vec::new());
    assert_eq!(checks(&seen), [(began, CheckWhy::Missed)]);
    assert!(r.checking());
    (r, began)
}

/// The burst of a check, from its start, has run by then.
fn burst_run(began: Instant) -> Instant {
    began + secs(5)
}

/// Each row of the check's table, in order: a frame of the anchor heard
/// in the check keeps it (spec "Relay choice").
#[test]
fn a_check_that_hears_the_anchor_keeps_it() {
    let (mut r, began) = checking(51);
    let mut now = began + secs(1);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    hear_ping(&mut r, &mut now, 80);
    let seen = run(&mut r, &mut now, burst_run(began), Vec::new());
    assert_eq!(decided(&seen), [Checked::Heard]);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert!(matches!(
        r.follow(),
        Some(Follow::Asleep { others: false, .. })
    ));
}

/// Another relay that holds mail heard in a check, and not the anchor,
/// moves nothing; heard so in the next check too, it is taken. A frame of
/// the anchor between the two clears the first.
#[test]
fn another_relay_heard_in_two_checks_is_taken() {
    for cleared in [false, true] {
        let (mut r, began) = checking(53);
        let rotation = r.config.numbers.boot_listen;
        let mut now = began + secs(1);
        let t = now;
        run(&mut r, &mut now, t, Vec::new());
        hear_ping(&mut r, &mut now, 81);
        let seen = run(&mut r, &mut now, burst_run(began), Vec::new());
        assert_eq!(decided(&seen), [Checked::Kept]);
        assert!(matches!(
            r.follow(),
            Some(Follow::Asleep { others: true, .. })
        ));
        if cleared {
            now += secs(60);
            hear_ping(&mut r, &mut now, 80);
        }
        let next = burst_run(began) + rotation.mul(2);
        let seen = run(&mut r, &mut now, next, Vec::new());
        let (t, _) = checks(&seen)[0];
        now = t + secs(1);
        let t = now;
        run(&mut r, &mut now, t, Vec::new());
        hear_ping(&mut r, &mut now, 81);
        let seen = run(&mut r, &mut now, burst_run(t), Vec::new());
        let want = if cleared {
            Checked::Kept
        } else {
            Checked::Took
        };
        assert_eq!(decided(&seen), [want], "cleared {cleared}");
        let anchor = if cleared { 80 } else { 81 };
        assert_eq!(r.anchor().map(|a| a.id), Some(name(anchor)));
    }
}

/// With nothing heard, a check before 600 s without a frame of the anchor
/// keeps it, and counts its misses from its end; the first check past
/// 600 s listens for it (spec "Relay choice").
#[test]
fn the_first_check_past_600_s_without_the_anchor_listens() {
    let (mut r, began) = checking(55);
    let rotation = r.config.numbers.boot_listen;
    let mut now = began;
    let seen = run(
        &mut r,
        &mut now,
        burst_run(began) + rotation.mul(2) + secs(10),
        Vec::new(),
    );
    assert_eq!(decided(&seen), [Checked::Kept, Checked::Listens]);
    let c = checks(&seen);
    assert_eq!(c.len(), 1, "{c:?}");
    // Its misses counted from the first check's end, a rotation each.
    let first = seen
        .iter()
        .find(|(_, a)| matches!(a, Action::Trace(Trace::AnchorChecked { .. })))
        .unwrap()
        .0;
    assert_eq!(c[0].0, first + rotation.mul(2));
    assert_eq!(listens(&seen).0, [ListenWhy::Silent]);
}

/// A check begins at the second miss, and its burst within a burst's
/// time on a clear band and the check's listen-before-talk; its 13
/// heartbeats go, and it is decided when they have run
/// (spec "Relay choice", "Heartbeat").
#[test]
fn a_check_s_burst_begins_within_a_burst_s_time() {
    for seed in [57, 58, 59, 60] {
        let (mut r, began) = checking(seed);
        let mut now = began;
        let seen = run(&mut r, &mut now, burst_run(began), Vec::new());
        let p = pings(&seen);
        assert_eq!(p.len(), usize::from(crate::radio::CHANNELS), "seed {seed}");
        assert!(
            p[0] - began < crate::node::BURST_CLEAR + crate::radio::LBT_TIME,
            "{:?}",
            p[0] - began
        );
        assert_eq!(decided(&seen).len(), 1);
    }
}

/// A burst that runs already serves a check begun meanwhile: no burst of
/// its own, and it decides by what it heard since that burst began
/// (spec "Relay choice").
#[test]
fn a_running_burst_serves_the_check() {
    let (mut r, taken) = anchored_by_a_ping(true, 61);
    let rotation = r.config.numbers.boot_listen;
    let began = taken + rotation.mul(3);
    let mut now = taken;
    run(&mut r, &mut now, began - secs(1), Vec::new());
    let mut pending = Vec::new();
    r.handle(Event::App(AppCommand::Scan), now, &mut |a| pending.push(a));
    let mut seen = run(
        &mut r,
        &mut now,
        began - Duration::from_millis(500),
        pending,
    );
    // A frame of the anchor after the burst began, before the check did.
    hear_ping(&mut r, &mut now, 80);
    seen.extend(run(&mut r, &mut now, burst_run(began), Vec::new()));
    assert_eq!(checks(&seen), [(began, CheckWhy::Missed)]);
    assert_eq!(pings(&seen).len(), usize::from(crate::radio::CHANNELS));
    assert_eq!(decided(&seen), [Checked::Heard]);
}

/// A check whose bucket would not keep the reply reserve after its burst
/// waits until it would, rather than dropping the burst
/// (spec "Heartbeat").
#[test]
fn a_check_s_burst_waits_for_the_bucket() {
    use super::super::heartbeat::BURST_AIRTIME;
    let (mut r, taken) = anchored_by_a_ping(true, 63);
    let rotation = r.config.numbers.boot_listen;
    let began = taken + rotation.mul(3);
    let mut now = taken;
    run(&mut r, &mut now, began - secs(1), Vec::new());
    let spend = r.radio.budget().available(now) - REPLY_RESERVE;
    r.radio.budget_mut().record(spend, now);
    let paid = r
        .radio
        .budget()
        .allowed_at(BURST_AIRTIME, REPLY_RESERVE, now)
        .unwrap();
    let seen = run(&mut r, &mut now, paid + secs(10), Vec::new());
    let p = pings(&seen);
    assert_eq!(p.len(), usize::from(crate::radio::CHANNELS));
    assert!(p[0] >= paid && p[0] > began, "{:?} {paid:?}", p[0]);
    assert_eq!(decided(&seen), [Checked::Kept]);
}

/// A sleepy node that boots with a stored anchor checks it at once. By its
/// power or button the boot's burst, owed from boot, serves the check; by
/// a reboot of its own, which begins no burst, the check's own does
/// (spec "Relay choice", "Heartbeat").
#[test]
fn a_reboot_checks_the_stored_anchor_at_once() {
    for own in [false, true] {
        let mut r = stored(own, 65);
        let pending = on_battery(&mut r);
        assert!(r.checking(), "own {own}");
        let mut now = Instant::ZERO;
        let seen = run(&mut r, &mut now, Instant::ZERO + secs(10), pending);
        let p = pings(&seen);
        assert_eq!(p.len(), usize::from(crate::radio::CHANNELS), "own {own}");
        assert!(
            p[0] < Instant::ZERO + Duration::from_millis(300),
            "{:?}",
            p[0]
        );
        assert_eq!(decided(&seen), [Checked::Kept], "own {own}");
    }
}

/// A node that reboots with its anchor stored, of which it never hears a
/// frame, checks it at boot and at every second miss, a worst-case
/// rotation each, and listens for it at the first check past 600 s from
/// its boot (spec "Relay choice").
#[test]
fn a_stored_anchor_never_heard_is_listened_for_past_600_s() {
    let mut r = stored(true, 67);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    let seen = run(&mut r, &mut now, Instant::ZERO + secs(1200), pending);
    let d = decided(&seen);
    assert_eq!(d.last(), Some(&Checked::Listens), "{d:?}");
    assert!(
        d[..d.len() - 1].iter().all(|&x| x == Checked::Kept),
        "{d:?}"
    );
    let decisions: Vec<Instant> = seen
        .iter()
        .filter(|(_, a)| matches!(a, Action::Trace(Trace::AnchorChecked { .. })))
        .map(|&(t, _)| t)
        .collect();
    let last = *decisions.last().unwrap();
    let ttl = r.config.numbers.delivery_ttl;
    assert!(last >= Instant::ZERO + ttl);
    assert!(decisions[decisions.len() - 2] < Instant::ZERO + ttl);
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

/// An anchor heard carried in a check is not kept: at the check's end,
/// which the burst's answers wait for, the node takes the strongest other
/// relay heard that holds mail, and hearing none listens for the anchor
/// (spec "Relay choice").
#[test]
fn an_anchor_heard_carried_in_a_check() {
    for other in [false, true] {
        let (mut r, began) = checking(69);
        let mut now = began + secs(1);
        let t = now;
        run(&mut r, &mut now, t, Vec::new());
        if other {
            hear_ping(&mut r, &mut now, 81);
        }
        hear_from(&mut r, &mut now, name(80), false, true, None);
        assert!(r.checking(), "goes on");
        let seen = run(&mut r, &mut now, burst_run(began), Vec::new());
        if other {
            assert_eq!(decided(&seen), [Checked::Took]);
            assert_eq!(r.anchor().map(|a| a.id), Some(name(81)));
            continue;
        }
        assert_eq!(decided(&seen), [Checked::Listens]);
        assert_eq!(listens(&seen).0, [ListenWhy::AnchorLeft]);
    }
}

/// An anchor that moves its home channel during a check is kept, its
/// heartbeat a frame of it, and followed there once the burst has run,
/// whose answers come to the old (spec "Relay choice", "Heartbeat").
#[test]
fn an_anchor_that_moves_home_in_a_check_is_followed() {
    let (mut r, began) = checking(71);
    let to = Channel::new((r.home.index() + 5) % crate::radio::CHANNELS).unwrap();
    let mut now = began + secs(1);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    let old = r.home;
    hear_from(&mut r, &mut now, name(80), true, false, Some(to));
    assert_eq!(r.home, old);
    let seen = run(&mut r, &mut now, burst_run(began), Vec::new());
    assert_eq!(decided(&seen), [Checked::Heard]);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    assert_eq!(r.home, to);
}

/// A node plugged in during a check is a relay: the check is gone, and
/// nothing is decided at its burst's end.
#[test]
fn a_node_turned_relay_in_a_check_decides_nothing() {
    let (mut r, began) = checking(73);
    let mut now = began + Duration::from_millis(100);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    let mut pending = Vec::new();
    let power = Event::Platform(Platform::Power { external: true });
    r.handle(power, now, &mut |a| pending.push(a));
    assert!(!r.sleepy());
    let seen = run(&mut r, &mut now, burst_run(began) + secs(30), pending);
    assert!(decided(&seen).is_empty());
    assert!(r.anchor().is_none());
}

/// A placed node, in the listen that the check past 600 s began.
fn listening(seed: u64) -> (Relay, Instant) {
    let (mut r, began) = checking(seed);
    let rotation = r.config.numbers.boot_listen;
    let mut now = began;
    let seen = run(
        &mut r,
        &mut now,
        burst_run(began) + rotation.mul(2) + secs(10),
        Vec::new(),
    );
    assert_eq!(listens(&seen).0, [ListenWhy::Silent]);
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

/// A node with no place, which may not send, listens at its second miss
/// instead of checking; hearing no relay it keeps its anchor, as it could
/// not be found in anchorless mode, and counts no miss while it hears
/// nothing; a frame heard, or a place gained, and it misses the anchor
/// twice more and listens again (spec "Relay choice").
#[test]
fn a_node_with_no_place_listens_and_keeps_its_anchor_until_it_hears_a_frame() {
    for by_place in [false, true] {
        let (mut r, taken) = anchored_by_a_ping(false, 79);
        let rotation = r.config.numbers.boot_listen;
        let since = taken + rotation.mul(3);
        let mut now = taken;
        let ended = since + rotation;
        let quiet = ended + rotation.mul(5);
        let seen = run(&mut r, &mut now, quiet, Vec::new());
        assert!(checks(&seen).is_empty());
        assert_eq!(
            listens(&seen),
            (vec![ListenWhy::NoPlace], vec![Listened::Unheard])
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
        let again = if by_place {
            checks(&seen).iter().map(|c| c.0).collect::<Vec<_>>()
        } else {
            seen.iter()
                .filter(|(_, a)| matches!(a, Action::Trace(Trace::AnchorListen { .. })))
                .map(|&(t, _)| t)
                .collect()
        };
        assert_eq!(again.len(), 1, "{seen:?}");
        assert!(again[0] > quiet + rotation && again[0] <= quiet + rotation.mul(2));
    }
}

/// A sleepy node that took as its anchor a relay heard only by its burst,
/// a frame that times nothing, keeps hearing only such frames: from its
/// first choice it misses the anchor once a worst-case rotation and checks
/// it at the second (spec "Relay choice", asleep).
#[test]
fn an_anchor_heard_only_by_frames_that_time_nothing_is_missed_each_rotation() {
    let (mut r, taken) = anchored_by_a_ping(true, 81);
    let rotation = r.config.numbers.boot_listen;
    assert_eq!(r.choice_ends(), Some(taken + rotation));
    let mut seen = Vec::new();
    let mut now = taken;
    let mut t = taken;
    while t < taken + rotation.mul(3) - secs(60) {
        t += secs(60);
        seen.extend(run(&mut r, &mut now, t, Vec::new()));
        hear_ping(&mut r, &mut now, 80);
    }
    seen.extend(run(
        &mut r,
        &mut now,
        taken + rotation.mul(3) + secs(1),
        Vec::new(),
    ));
    assert_eq!(checks(&seen), [(taken + rotation.mul(3), CheckWhy::Missed)]);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
}

/// A heartbeat of an anchor that times its slots turns the count of
/// rotations into a watch: the node misses its next two heartbeats, and
/// checks it at the second, before a rotation's count would have
/// (spec "Relay choice", asleep).
#[test]
fn a_timing_heartbeat_turns_the_count_into_a_watch() {
    let (mut r, taken) = anchored_by_a_ping(true, 83);
    let rotation = r.config.numbers.boot_listen;
    let chosen = taken + rotation;
    let mut now = taken;
    run(&mut r, &mut now, chosen + secs(10), Vec::new());
    assert!(r.watch_at().is_none());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    let heard = now;
    let at = r.watch_at().expect("a watch");
    assert!(at > heard && r.anchor_watch_at() < Some(chosen + rotation));
    // Counting rotations, it would check at the second, a rotation after
    // the first.
    let counted = chosen + rotation.mul(2);
    let seen = run(&mut r, &mut now, counted, Vec::new());
    let misses: Vec<Instant> = seen
        .iter()
        .filter(|(_, a)| matches!(a, Action::Trace(Trace::AnchorWatch { heard: false, .. })))
        .map(|&(t, _)| t)
        .collect();
    assert!(misses.len() >= 2, "{misses:?}");
    assert_eq!(checks(&seen), [(misses[1], CheckWhy::Missed)]);
    assert!(misses[1] < counted);
}

/// A sleepy node that reboots with its anchor stored, and in its check
/// hears only the anchor's burst, a frame that times nothing: it keeps
/// the anchor, misses it once a worst-case rotation counted from the
/// check's end, and checks it at the second (spec "Relay choice").
#[test]
fn a_stored_anchor_heard_untimed_after_a_reboot_is_missed_each_rotation() {
    let mut r = stored(true, 85);
    let pending = on_battery(&mut r);
    let rotation = r.config.numbers.boot_listen;
    let mut now = Instant::ZERO;
    run(&mut r, &mut now, Instant::ZERO + secs(1), pending);
    hear_ping(&mut r, &mut now, 80);
    let seen = run(&mut r, &mut now, Instant::ZERO + secs(10), Vec::new());
    assert_eq!(decided(&seen), [Checked::Heard]);
    let ended = seen
        .iter()
        .find(|(_, a)| matches!(a, Action::Trace(Trace::AnchorChecked { .. })))
        .unwrap()
        .0;
    let seen = run(
        &mut r,
        &mut now,
        ended + rotation.mul(2) + secs(1),
        Vec::new(),
    );
    assert_eq!(checks(&seen), [(ended + rotation.mul(2), CheckWhy::Missed)]);
}

/// A relay that turns sleepy takes the strongest relay it knows as its
/// anchor and checks it at once, with no first choice's listen
/// (spec "Sleepy nodes").
#[test]
fn a_node_that_turns_sleepy_checks_its_anchor_at_once() {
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
    let turned: Vec<(Instant, Action)> = pending.iter().map(|&a| (now, a)).collect();
    assert!(r.sleepy());
    assert_eq!(checks(&turned), [(now, CheckWhy::TurnedSleepy)]);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    let until = now + secs(10);
    let seen = run(&mut r, &mut now, until, pending);
    assert_eq!(pings(&seen).len(), usize::from(crate::radio::CHANNELS));
    assert!(r.choice_ends().is_none());
}

/// An anchor heard carried, with no other relay live, is checked at once;
/// the check hears no relay and the node listens (spec "Relay choice").
#[test]
fn an_anchor_turned_carried_with_no_other_is_checked_at_once() {
    let (mut r, taken) = anchored_by_a_ping(true, 89);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    let t = taken + rotation + secs(10);
    run(&mut r, &mut now, t, Vec::new());
    let mut seen = Vec::new();
    hear_from(&mut r, &mut now, name(80), false, true, None);
    let at = now;
    assert!(r.checking());
    seen.extend(run(&mut r, &mut now, burst_run(at), Vec::new()));
    assert_eq!(decided(&seen), [Checked::Listens]);
    assert_eq!(listens(&seen).0, [ListenWhy::AnchorLeft]);
}

/// A node with no place whose anchor turns carried, with no other relay
/// live, listens for it, as it may not send; hearing no relay it is
/// without an anchor, which it keeps only while it is merely silent
/// (spec "Relay choice").
#[test]
fn a_node_with_no_place_leaves_an_anchor_turned_carried() {
    let (mut r, taken) = anchored_by_a_ping(false, 91);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    let t = taken + rotation + secs(10);
    run(&mut r, &mut now, t, Vec::new());
    hear_from(&mut r, &mut now, name(80), false, true, None);
    let since = r.listen_since().expect("listens");
    let seen = run(&mut r, &mut now, since + rotation + secs(1), Vec::new());
    assert_eq!(listens(&seen).1, [Listened::Left]);
    assert!(r.anchor().is_none());
}

/// An anchor with no entry, as after a reboot, has no level to compare:
/// a strong relay heard over two heartbeats does not take the node from
/// it; its check does (spec "Relay choice", switching).
#[test]
fn an_anchor_with_no_entry_is_not_left_for_a_stronger_relay() {
    let mut r = stored(true, 93);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    run(&mut r, &mut now, Instant::ZERO + secs(10), pending);
    for t in [20, 30] {
        let at = Instant::ZERO + secs(t);
        run(&mut r, &mut now, at, Vec::new());
        hear_from(&mut r, &mut now, name(81), false, false, None);
    }
    assert!(r.neighbours.get(name(80)).is_none());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
}

/// With the research switches, a check's burst begins at once, or within
/// the anchor's heartbeat interval; and a check that hears another relay,
/// and not the anchor, takes it at the first (spec "Relay choice").
#[test]
fn the_research_switches_of_a_check() {
    use crate::node::CheckStart;
    for (start, most) in [
        (CheckStart::AtOnce, Duration::from_millis(10)),
        (
            CheckStart::Interval,
            crate::node::heartbeat_interval(name(80), &Config::default())
                + Duration::from_millis(10),
        ),
    ] {
        let (mut r, began) = checking(95);
        // Set before the check's burst is owed: the check began it already.
        r.config.switches.check_start = start;
        let mut now = began;
        let rotation = r.config.numbers.boot_listen;
        // The next check, two misses after this one's end.
        let seen = run(
            &mut r,
            &mut now,
            burst_run(began) + rotation.mul(2) + secs(30),
            Vec::new(),
        );
        let c = checks(&seen);
        let p: Vec<Instant> = pings(&seen).into_iter().filter(|&t| t >= c[0].0).collect();
        assert!(p[0] - c[0].0 < most, "{start:?}: {:?}", p[0] - c[0].0);
    }
    let (mut r, began) = checking(97);
    r.config.switches.check_takes_other = true;
    let mut now = began + secs(1);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    hear_ping(&mut r, &mut now, 81);
    let seen = run(&mut r, &mut now, burst_run(began), Vec::new());
    assert_eq!(decided(&seen), [Checked::Took]);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(81)));
}

/// [`listening`], but with the relay 81 heard, a ping, 20 s before the
/// check that begins the listen: live in the table, not heard in the
/// check, so the check listens.
fn listening_with_81_live(seed: u64) -> (Relay, Instant) {
    let (mut r, began) = checking(seed);
    let rotation = r.config.numbers.boot_listen;
    let mut now = began;
    let seen = run(&mut r, &mut now, burst_run(began), Vec::new());
    assert_eq!(decided(&seen), [Checked::Kept]);
    let first = seen
        .iter()
        .find(|(_, a)| matches!(a, Action::Trace(Trace::AnchorChecked { .. })))
        .unwrap()
        .0;
    let second = first + rotation.mul(2);
    run(&mut r, &mut now, second - secs(20), Vec::new());
    hear_ping(&mut r, &mut now, 81);
    let seen = run(&mut r, &mut now, burst_run(second) + secs(1), Vec::new());
    assert_eq!(decided(&seen), [Checked::Listens], "{seen:?}");
    let since = r.listen_since().expect("listens");
    (r, since)
}

/// A node already in a listen whose anchor turns carried goes on, and its
/// end decides (spec "Relay choice"), though another relay is live in the
/// table: the end, which heard no relay that holds mail in the listen,
/// turns the node anchorless.
#[test]
fn an_anchor_turned_carried_in_a_listen_waits_for_its_end() {
    let (mut r, since) = listening_with_81_live(101);
    let rotation = r.config.numbers.boot_listen;
    let mut now = since + secs(30);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    hear_from(&mut r, &mut now, name(80), false, true, None);
    assert_eq!(
        r.listen_since(),
        Some(since),
        "the listen goes on; anchor now {:?}, follow {:?}",
        r.anchor().map(|a| a.id),
        r.follow()
    );
    let seen = run(&mut r, &mut now, since + rotation + secs(1), Vec::new());
    assert_eq!(listens(&seen).1, [Listened::Anchorless]);
}

/// The same in a check whose burst is still owed, waiting for the bucket:
/// the check goes on, and its end decides.
#[test]
fn an_anchor_turned_carried_in_a_waiting_check_waits_for_its_end() {
    use super::super::heartbeat::BURST_AIRTIME;
    let (mut r, taken) = anchored_by_a_ping(true, 103);
    let rotation = r.config.numbers.boot_listen;
    let began = taken + rotation.mul(3);
    let mut now = taken;
    run(&mut r, &mut now, began - secs(20), Vec::new());
    hear_ping(&mut r, &mut now, 81);
    run(
        &mut r,
        &mut now,
        began - Duration::from_millis(100),
        Vec::new(),
    );
    let spend = r.radio.budget().available(now);
    r.radio.budget_mut().record(spend, now);
    let paid = r
        .radio
        .budget()
        .allowed_at(BURST_AIRTIME, REPLY_RESERVE, now)
        .unwrap();
    assert!(paid > began + secs(1), "{paid:?} {began:?}");
    run(
        &mut r,
        &mut now,
        began + Duration::from_millis(500),
        Vec::new(),
    );
    assert!(r.checking());
    hear_from(&mut r, &mut now, name(80), false, true, None);
    assert!(
        r.checking(),
        "the check goes on; anchor now {:?}, follow {:?}",
        r.anchor().map(|a| a.id),
        r.follow()
    );
}

/// A heartbeat of the anchor that times its slots ends a listen at once
/// (spec "Relay choice"); the end is traced as any end of a listen.
#[test]
fn a_listen_ended_by_the_anchor_s_heartbeat_is_traced() {
    let (mut r, since) = listening(105);
    let mut now = since + secs(30);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    let mut seen = Vec::new();
    let hb = Heartbeat {
        sleepy: false,
        anchorless: false,
        carried: false,
        home: r.home,
        format: crate::wire::FORMAT,
        map_point: false,
        leaving: false,
        ping: false,
        timing: None,
        id: name(80),
        short: r.config.node.position.short(),
        section: None,
    };
    let f = mac::frame(&Packet::Heartbeat(hb), r.home, MIN_PREAMBLE_SYMBOLS);
    let event = Event::Received {
        channel: r.home,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    r.handle(event, now, &mut |a| seen.push((now, a)));
    assert!(r.listen_since().is_none(), "ended at once");
    assert_eq!(listens(&seen).1, [Listened::Heard], "{seen:?}");
}

/// A node plugged in while its check's burst waits for the bucket is a
/// relay, which no rule has burst then (spec "Heartbeat", the table of
/// what begins a burst; "Sleepy nodes", plugged in: "it heartbeats as a
/// relay, the first at once"). The check's burst goes with the check.
#[test]
fn a_check_s_burst_does_not_outlive_the_turn_to_relay() {
    use super::super::heartbeat::BURST_AIRTIME;
    let (mut r, taken) = anchored_by_a_ping(true, 107);
    let rotation = r.config.numbers.boot_listen;
    let began = taken + rotation.mul(3);
    let mut now = taken;
    run(
        &mut r,
        &mut now,
        began - Duration::from_millis(100),
        Vec::new(),
    );
    let spend = r.radio.budget().available(now);
    r.radio.budget_mut().record(spend, now);
    let paid = r
        .radio
        .budget()
        .allowed_at(BURST_AIRTIME, REPLY_RESERVE, now)
        .unwrap();
    run(
        &mut r,
        &mut now,
        began + Duration::from_millis(500),
        Vec::new(),
    );
    assert!(r.checking() && r.bursting());
    let mut pending = Vec::new();
    let power = Event::Platform(Platform::Power { external: true });
    r.handle(power, now, &mut |a| pending.push(a));
    assert!(!r.sleepy());
    let seen = run(&mut r, &mut now, paid + secs(10), pending);
    assert!(
        pings(&seen).is_empty(),
        "the relay sent the check's burst: {:?}",
        pings(&seen)
    );
}

/// A node with no place whose listen heard no relay keeps its anchor and
/// counts no miss until it hears a frame (spec "Relay choice"). Out of
/// reach of everything it keeps waking for the anchor's watch each
/// rotation, and the watch widens by three times the drift since the
/// anchor's last heartbeat with no bound: a day on, the node listens a
/// large share of each rotation, against "about a second a rotation"
/// (spec "Delivery", power).
#[test]
#[ignore = "a question for the user: docs/beat-timing-2026-12-08.md, open inside the change"]
fn an_unheard_node_s_watch_does_not_grow_without_bound() {
    let (mut r, taken) = anchored_by_a_ping(false, 109);
    let rotation = r.config.numbers.boot_listen;
    let mut now = taken;
    run(&mut r, &mut now, taken + rotation + secs(10), Vec::new());
    hear_from(&mut r, &mut now, name(80), false, false, None);
    assert!(r.watch().is_some());
    let t = now + rotation.mul(4);
    let seen = run(&mut r, &mut now, t, Vec::new());
    assert_eq!(
        listens(&seen),
        (vec![ListenWhy::NoPlace], vec![Listened::Unheard]),
        "{seen:?}"
    );
    let day = now + secs(24 * 3600);
    run(&mut r, &mut now, day, Vec::new());
    assert!(matches!(r.follow(), Some(Follow::Unheard { .. })));
    let (from, to) = r.watch().expect("it watches");
    let width = to.since(from);
    std::println!("watch {width:?} a rotation of {rotation:?}");
    assert!(
        width < secs(2),
        "watch {width:?} a rotation of {rotation:?}"
    );
}

/// In its first choice's listen, a node hears its anchor carried, with
/// another relay heard in the listen: the choice goes on, and its end
/// does not take the carried relay but the other (spec "Relay choice").
#[test]
fn an_anchor_turned_carried_in_the_first_choice_is_left_at_its_end() {
    let (mut r, taken) = anchored_by_a_ping(true, 111);
    let ends = r.choice_ends().expect("chooses");
    let mut now = taken + secs(10);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    hear_ping(&mut r, &mut now, 81);
    hear_from(&mut r, &mut now, name(80), false, true, None);
    assert_eq!(r.choice_ends(), Some(ends), "the choice goes on");
    assert_eq!(r.anchor().map(|a| a.id), Some(name(80)));
    run(&mut r, &mut now, ends + secs(1), Vec::new());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(81)));
}

/// A relay that turns sleepy with no relay in its table is in anchorless
/// mode, and says why.
#[test]
fn a_node_turned_sleepy_alone_is_traced_anchorless() {
    let mut r = Relay::new(Config::default(), 115);
    let mut now = Instant::ZERO;
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let power = Event::Platform(Platform::Power { external: true });
    r.handle(power, now, &mut |a| pending.push(a));
    run(&mut r, &mut now, Instant::ZERO + secs(300), pending);
    assert!(!r.sleepy() && !r.booting());
    let mut seen = Vec::new();
    r.handle(Event::Platform(Platform::ForceRole), now, &mut |a| {
        seen.push(a)
    });
    assert!(r.in_anchorless_mode());
    let why: Vec<_> = seen
        .iter()
        .filter_map(|&a| match a {
            Action::Trace(Trace::Anchorless { why }) => Some(why),
            _ => None,
        })
        .collect();
    assert_eq!(why, [crate::event::AnchorlessWhy::TurnedSleepy]);
}

/// A move to a much stronger relay in a listen ends the listen, and is
/// traced as its end (spec "Relay choice", switching).
#[test]
fn a_switch_in_a_listen_is_traced_as_its_end() {
    let (mut r, since) = listening(117);
    let mut now = since + secs(30);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    let mut seen = Vec::new();
    for _ in 0..2 {
        let hb = Heartbeat {
            sleepy: false,
            anchorless: false,
            carried: false,
            home: r.home,
            format: crate::wire::FORMAT,
            map_point: false,
            leaving: false,
            ping: false,
            timing: None,
            id: name(81),
            short: r.config.node.position.short(),
            section: None,
        };
        let f = mac::frame(&Packet::Heartbeat(hb), r.home, MIN_PREAMBLE_SYMBOLS);
        let event = Event::Received {
            channel: r.home,
            rssi_dbm: -60,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        r.handle(event, now, &mut |a| seen.push((now, a)));
        now += secs(10);
    }
    assert_eq!(r.anchor().map(|a| a.id), Some(name(81)));
    assert!(r.listen_since().is_none());
    assert_eq!(listens(&seen).1, [Listened::Took], "{seen:?}");
}

/// A check whose burst ends without having run, as when the bucket could
/// not pay for it, keeps the anchor and counts its misses from then: no
/// node stays in a check.
#[test]
fn a_check_whose_burst_is_dropped_keeps_the_anchor() {
    let (mut r, began) = checking(113);
    let mut now = began + Duration::from_millis(1);
    r.drop_burst(now);
    let mut seen = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| seen.push((now, a)));
    assert_eq!(decided(&seen), [Checked::Kept]);
    assert!(!r.checking());
    let rotation = r.config.numbers.boot_listen;
    let seen = run(
        &mut r,
        &mut now,
        began + rotation.mul(2) + secs(1),
        Vec::new(),
    );
    assert_eq!(checks(&seen).len(), 1, "checked again at the second miss");
}
