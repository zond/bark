//! A relay's heartbeats tell its slots (spec "Heartbeat", slots): what
//! each heartbeat carries, which one is the slot heartbeat, and what the
//! slot heartbeat does once it goes.

use super::super::heartbeat::{Beat, Plan};
use super::*;
use crate::event::SkipCause;
use crate::node::{heartbeat_lag, NodeFacts, Numbers, ANSWER_WINDOW};
use crate::radio::TX_START;
use crate::wire::HeartbeatRole;
use crate::wire::TIMING_UNIT;
use core::cell::Cell;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `d` in whole units of the timing.
fn units(d: Duration) -> Option<u16> {
    Some((d.as_micros() / TIMING_UNIT.as_micros()) as u16)
}

/// The slots table, row by row, on a relay whose pending slot is `at`
/// on `c`: the slot heartbeat on time carries nothing, late its
/// lateness; another heartbeat with the ordinary preamble that starts on
/// the slot's channel from the slot to the lateness after it is the slot
/// heartbeat; every other carries the time since its channel's latest
/// slot, 0 written out; a burst's carries none.
#[test]
fn each_heartbeat_tells_the_slots() {
    let (r, _) = before_a_slot(1, Duration::from_secs(3));
    let s = r.slots().expect("its slots");
    let (at, c, t) = (s.next, s.channel, s.interval);
    let lag = heartbeat_lag(&r.config);
    let min = MIN_PREAMBLE_SYMBOLS;
    let plan = |beat, ch, preamble, start| r.heartbeat_plan(beat, ch, preamble, start);
    let slot = |timing, promoted| Plan {
        timing,
        slot: Some(at),
        promoted,
    };
    let timed = |since: Duration| Plan {
        timing: units(since),
        ..Plan::NONE
    };
    // On time: on a clear channel it starts a check and the turn to
    // transmit after its slot, 4.7 ms.
    let on_time = crate::radio::LBT_TIME + TX_START;
    assert_eq!(plan(Beat::Slot, c, min, at + on_time), slot(None, false));
    let last = TIMING_UNIT - Duration::from_micros(1);
    assert_eq!(plan(Beat::Slot, c, min, at + last), slot(None, false));
    // Late: its lateness, to the lateness; past it no slot's,
    // and it does not go (`a_slot_heartbeat_checks_until_its_lateness`).
    assert_eq!(
        plan(Beat::Slot, c, min, at + ms(12)),
        slot(units(ms(12)), false)
    );
    assert_eq!(plan(Beat::Slot, c, min, at + lag), slot(units(lag), false));
    assert_eq!(plan(Beat::Slot, c, min, at + ms(2000)), timed(ms(2000)));
    for beat in [Beat::PingAnswer(name(5)), Beat::Tell, Beat::Change] {
        // From the slot to the lateness after it: the slot heartbeat.
        assert_eq!(plan(beat, c, min, at + on_time), slot(None, true));
        assert_eq!(plan(beat, c, min, at + ms(100)), slot(units(ms(100)), true));
        assert_eq!(plan(beat, c, min, at + lag), slot(units(lag), true));
        // Before the slot or past the lateness: its timing.
        assert_eq!(plan(beat, c, min, at + lag + ms(1)), timed(lag + ms(1)));
        assert_eq!(
            plan(beat, c, min, at - ms(1)),
            timed(t.mul(crate::radio::CHANNELS.into()) - ms(1))
        );
        assert_eq!(
            plan(beat, c, min, at - on_time),
            timed(t.mul(crate::radio::CHANNELS.into()) - on_time)
        );
        // On another channel, from that channel's latest slot: the next
        // channel's comes an interval after this one's, so its latest was
        // 12 intervals before.
        assert_eq!(
            plan(beat, c.next(), min, at + ms(100)),
            timed(t.mul(12) + ms(100))
        );
    }
    // The long preamble's answers never become the slot's; 0 is written
    // out.
    let long = LONG_PREAMBLE_SYMBOLS;
    assert_eq!(
        plan(Beat::Answer(name(5)), c, long, at + ms(5)).timing,
        Some(0)
    );
    assert_eq!(
        plan(Beat::Answer(name(5)), c, long, at + ms(100)),
        timed(ms(100))
    );
    // A burst's is never the slot heartbeat: it carries its timing, 0
    // written out.
    assert_eq!(plan(Beat::Burst, c, min, at + on_time), timed(on_time));
    assert_eq!(plan(Beat::Burst, c, min, at + ms(100)), timed(ms(100)));
}

/// A sleepy node has no slots, and its heartbeats say nothing of them
/// (spec "Heartbeat", slots).
#[test]
fn a_sleepy_node_tells_no_slots() {
    let mut s = Node::new(Config::default(), 3);
    let pending = on_battery(&mut s);
    let mut now = Instant::ZERO;
    let sent = drive_from(
        &mut s,
        &mut now,
        Instant::ZERO + Duration::from_secs(900),
        pending,
    );
    assert!(s.slots().is_none());
    let hbs = heartbeats_in(&sent);
    assert!(hbs.len() > 13, "{hbs:?}");
    assert!(
        hbs.iter()
            .all(|(_, _, hb)| hb.sleepy() && hb.timing.is_none()),
        "{hbs:?}"
    );
    let plan = s.heartbeat_plan(Beat::Sleepy, s.home, MIN_PREAMBLE_SYMBOLS, now);
    assert_eq!(plan, Plan::NONE);
}

/// The slot heartbeat sent and how late it started: when it was handed
/// to the radio, its trace's start against it, its timing in the frame.
fn slot_sent(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    taken: &dyn Fn(Channel) -> bool,
) -> (Instant, Instant, Instant, Option<u16>, Heartbeat) {
    let mut frames = Vec::new();
    let mut slots = Vec::new();
    drive_band(r, now, until, Vec::new(), taken, &mut |t, a| match a {
        Action::Transmit(f) => frames.push((t, f)),
        Action::Trace(Trace::SlotHeartbeat {
            slot,
            start,
            timing,
            promoted: false,
            ..
        }) => slots.push((t, slot, start, timing)),
        _ => {}
    });
    let (t, slot, start, timing) = slots[0];
    let hb = heartbeats_in(&frames)
        .into_iter()
        .find(|(at, _, _)| *at == t)
        .expect("the frame")
        .2;
    (t, slot, start, timing, hb)
}

/// On a clear channel the slot heartbeat starts a channel check and the
/// driver's lead after its slot, less than a unit, and carries no timing
/// (spec "Heartbeat", slots).
#[test]
fn a_slot_heartbeat_on_a_clear_channel_is_on_time() {
    let (mut r, mut now) = before_a_slot(2, ms(50));
    let at = r.slots().unwrap().next;
    let (t, slot, start, timing, hb) = slot_sent(&mut r, &mut now, at + ms(500), &|_| false);
    assert_eq!(slot, at);
    assert_eq!(start, t + TX_START);
    assert!(start.since(slot) < TIMING_UNIT, "{:?}", start.since(slot));
    assert_eq!((timing, hb.timing), (None, None));
    assert!(hb.on_time_slot());
}

/// A slot heartbeat whose first check finds the channel busy starts
/// after its backoff and carries its lateness in whole units (spec
/// "Heartbeat", slots).
#[test]
fn a_slot_heartbeat_late_after_a_busy_check_says_how_late() {
    let mut late = 0;
    for seed in 1..20 {
        let (mut r, mut now) = before_a_slot(seed, ms(50));
        let s = r.slots().unwrap();
        let first = Cell::new(true);
        let taken = |c: Channel| c == s.channel && first.replace(false);
        let (t, slot, start, timing, hb) = slot_sent(&mut r, &mut now, s.next + ms(500), &taken);
        assert!(!first.get());
        assert_eq!((slot, start), (s.next, t + TX_START));
        let lateness = start.since(slot);
        let want = (lateness >= TIMING_UNIT).then(|| units(lateness).unwrap());
        assert_eq!(timing, want, "seed {seed}");
        assert_eq!(hb.timing, want, "seed {seed}");
        late += usize::from(want.is_some_and(|w| w > 0 && w < 128));
    }
    assert!(late > 10, "{late}");
}

/// A ping heard before a slot whose answer's clear check falls after the
/// slot on the slot's channel: the answer is the slot heartbeat. It
/// carries the slot's section and its timing, none on time; the slot is
/// not sent again, and the answer counts as given (spec "Heartbeat",
/// slots, answers).
#[test]
fn an_answer_on_the_slot_s_channel_after_it_is_the_slot_heartbeat() {
    let mut found = 0;
    for seed in 0..1000 {
        new_run();
        let config = Config {
            node: NodeFacts {
                version: 3,
                ..NodeFacts::DEFAULT
            },
            numbers: Numbers {
                boot_listen: Duration::from_secs(30),
                ..Numbers::DEFAULT
            },
            ..Config::default()
        };
        let mut r = Node::new(config, seed);
        let mut now = Instant::ZERO;
        let booted = Instant::ZERO + Duration::from_secs(40);
        drive(&mut r, &mut now, booted);
        now = now.max(booted);
        let s = r.slots().unwrap();
        if s.next < now + Duration::from_secs(3) {
            continue;
        }
        let ping_at = s.next - Duration::from_secs(3);
        drive(&mut r, &mut now, ping_at);
        now = now.max(ping_at);
        let pending = ping_on(&mut r, name(5), s.channel, now);
        let heard = now;
        let sent = drive_from(&mut r, &mut now, heard, pending);
        assert!(sent.is_empty());
        let due = r.heartbeat_ready_at().unwrap();
        if due + ms(200) < s.next || due >= s.next {
            continue;
        }
        // Its first check finds the channel busy; the next falls after
        // the slot within the lateness, or the seed is not one for this.
        let first = Cell::new(true);
        let taken = |c: Channel| c == s.channel && first.replace(false);
        drive_band(&mut r, &mut now, due, Vec::new(), &taken, &mut |_, _| {});
        let next_check = r.heartbeat_ready_at().unwrap();
        if first.get() || next_check < s.next {
            continue;
        }
        found += 1;
        let mut frames = Vec::new();
        let mut traces = Vec::new();
        let until = s.next + Duration::from_secs(3);
        drive_band(
            &mut r,
            &mut now,
            until,
            Vec::new(),
            &|_| false,
            &mut |t, a| match a {
                Action::Transmit(f) => frames.push((t, f)),
                Action::Trace(x) => traces.push(x),
                _ => {}
            },
        );
        let on_slot: Vec<_> = heartbeats_in(&frames)
            .into_iter()
            .filter(|(_, f, hb)| f.channel == s.channel && !hb.ping)
            .collect();
        assert_eq!(
            on_slot.len(),
            1,
            "seed {seed}: one heartbeat, the slot's: {on_slot:?}"
        );
        let (t, _, hb) = on_slot[0];
        let lateness = (t + TX_START).since(s.next);
        assert_eq!(
            hb.timing,
            (lateness >= TIMING_UNIT).then(|| units(lateness).unwrap())
        );
        assert!(hb.section.is_some(), "seed {seed}: the slot's section");
        assert!(traces.contains(&Trace::Answer), "seed {seed}");
        assert!(traces.iter().any(|x| matches!(
            x,
            Trace::SlotHeartbeat { slot, promoted: true, .. } if *slot == s.next
        )));
        assert_eq!(
            r.slots().unwrap().channel,
            s.channel.next(),
            "the slot passed"
        );
    }
    assert!(found >= 2, "{found}");
}

/// An answer to a ping that starts on the slot's channel within the
/// lateness after the slot, but after the slot heartbeat went, is not the
/// slot heartbeat: a slot has one only, and the answer carries its timing
/// (spec "Heartbeat", slots).
#[test]
fn an_answer_after_the_slot_heartbeat_is_no_slot_heartbeat() {
    let mut found = 0;
    for seed in 1..=100 {
        let (mut r, mut now) = before_a_slot(seed, ms(50));
        let s = r.slots().unwrap();
        let lag = heartbeat_lag(&r.config);
        let after = s.next + ms(10);
        let traces = drive_traces(&mut r, &mut now, after, Vec::new());
        now = now.max(after);
        assert!(
            traces.iter().any(
                |x| matches!(x, Trace::SlotHeartbeat { slot, promoted: false, .. } if *slot == s.next)
            ),
            "seed {seed}: the slot heartbeat went: {traces:?}"
        );
        // Its answer comes 273 ms or more later.
        let pending = ping_on(&mut r, name(5), s.channel, now);
        let mut frames = Vec::new();
        let mut slots = 0;
        let until = now + Duration::from_secs(4);
        drive_band(
            &mut r,
            &mut now,
            until,
            pending,
            &|_| false,
            &mut |t, a| match a {
                Action::Transmit(f) => frames.push((t, f)),
                Action::Trace(Trace::SlotHeartbeat { .. }) => slots += 1,
                _ => {}
            },
        );
        assert_eq!(
            slots, 0,
            "seed {seed}: none in 4 s, the slot's gone and the next is later"
        );
        let answers: Vec<_> = heartbeats_in(&frames)
            .into_iter()
            .filter(|(_, f, hb)| f.channel == s.channel && !hb.ping)
            .collect();
        assert_eq!(answers.len(), 1, "seed {seed}: {answers:?}");
        let (t, _, hb) = answers[0];
        // Only an answer within the lateness could have been the slot's.
        if t + TX_START > s.next + lag {
            continue;
        }
        found += 1;
        assert_eq!(
            hb.timing,
            units((t + TX_START).since(s.next)),
            "seed {seed}"
        );
        assert!(hb.section.is_none(), "seed {seed}");
    }
    assert!(found >= 2, "{found}");
}

/// A relay whose slots were set anew while its slot heartbeat waited out a
/// busy channel, as when it turned relay again before it had told any,
/// gives that heartbeat up: its slot is not among the new ones. Nothing
/// goes until its new first slot (spec "Heartbeat", slots).
#[test]
fn a_heartbeat_before_new_slots_passes_none() {
    let mut tried = 0;
    for seed in 1..10 {
        let (mut r, mut now) = before_a_slot(seed, ms(5));
        let at = r.slots().unwrap().next;
        // The slot heartbeat's first check finds the channel busy.
        let first = Cell::new(true);
        let ch = r.slots().unwrap().channel;
        let busy = |c: Channel| c == ch && first.replace(false);
        drive_band(&mut r, &mut now, at, Vec::new(), &busy, &mut |_, _| {});
        assert!(!first.get(), "seed {seed}");
        // One that had told slots would keep them.
        r.radio.beacon.told = None;
        r.begin_slots(now);
        let fresh = r.slots().unwrap();
        if fresh.next <= now + Duration::from_secs(1) {
            continue;
        }
        tried += 1;
        let mut frames = Vec::new();
        let mut slots = 0;
        let until = now + ms(500);
        drive_band(
            &mut r,
            &mut now,
            until,
            Vec::new(),
            &|_| false,
            &mut |t, a| match a {
                Action::Transmit(f) => frames.push((t, f)),
                Action::Trace(Trace::SlotHeartbeat { .. }) => slots += 1,
                _ => {}
            },
        );
        let hbs = heartbeats_in(&frames);
        assert!(hbs.is_empty(), "seed {seed}: {hbs:?}");
        assert_eq!(slots, 0, "seed {seed}");
        let after = r.slots().unwrap();
        assert_eq!(
            (after.next, after.channel),
            (fresh.next, fresh.channel),
            "seed {seed}"
        );
    }
    assert!(tried >= 3, "{tried}");
}

/// `r` hears a ping of `asker` at `now` that names `home`.
fn ping_on(r: &mut Node, asker: NodeId, home: Channel, now: Instant) -> Vec<Action> {
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home,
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

/// A relay rebooted by itself owes no burst, and answers a ping heard
/// before its first slot when the answer is due, within the answer window,
/// telling its timing reckoned back from that slot (spec "Heartbeat",
/// answers, slots).
#[test]
fn a_relay_answers_a_ping_before_its_first_slot() {
    let config = Config {
        node: NodeFacts {
            own_reboot: true,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut before = 0;
    for seed in 1..=20 {
        let mut r = Node::new(config, seed);
        let mut now = Instant::ZERO + ms(100);
        let t = now;
        drive(&mut r, &mut now, t);
        now = now.max(t);
        let heard = now;
        let home = r.home;
        let pending = ping_on(&mut r, name(5), home, now);
        let first = r.slots().expect("set at its boot").next;
        let mut frames = Vec::new();
        let mut answered = None;
        let until = heard + Duration::from_secs(20);
        drive_all(&mut r, &mut now, until, pending, &mut |t, a| match a {
            Action::Transmit(f) => frames.push((t, f)),
            Action::Trace(Trace::Answer) => {
                answered.get_or_insert(t);
            }
            _ => {}
        });
        let answered = answered.unwrap_or_else(|| panic!("seed {seed}: no answer"));
        let (from, to) = ANSWER_WINDOW;
        assert!(
            answered >= heard + from && answered <= heard + to + ms(10),
            "seed {seed}: {answered:?}"
        );
        if answered < first {
            before += 1;
            let hbs = heartbeats_in(&frames);
            let (_, f, answer) = hbs.iter().find(|(t, _, _)| *t == answered).unwrap();
            let interval = r.slots().unwrap().interval.as_micros() as i64;
            let on = i64::from(first_channel(&r, first).index());
            let start = (answered + TX_START).as_micros() as i64;
            // The slots run back from the first: the latest on the
            // answer's channel before it started.
            let latest = (-26..13)
                .map(|k: i64| (k, first.as_micros() as i64 + k * interval))
                .filter(|&(k, at)| {
                    (on + k).rem_euclid(13) == i64::from(f.channel.index()) && at <= start
                })
                .map(|(_, at)| at)
                .max()
                .unwrap();
            let since = Duration::from_micros((start - latest) as u64);
            assert_eq!(answer.timing, units(since), "seed {seed}");
        }
    }
    assert!(before >= 5, "{before} of 20 answered before the first slot");
}

/// The channel of `r`'s slot at `first`, from its slots now.
fn first_channel(r: &Node, first: Instant) -> Channel {
    let s = r.slots().unwrap();
    let k = (s.next.as_micros() - first.as_micros()) / s.interval.as_micros();
    let back = (u64::from(s.channel.index()) + 13 * 4 - k) % 13;
    Channel::new(back as u8).unwrap()
}

/// A relay's slots are set from its boot, the same before its first as
/// after: a heartbeat at its first slot on another channel, as its burst's
/// there, tells a timing reckoned back from that slot, to one before the
/// clock's zero (spec "Heartbeat", slots).
#[test]
fn a_timing_at_the_first_slot_reckons_back() {
    let config = Config {
        node: NodeFacts {
            own_reboot: true,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 6);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + ms(1));
    now = now.max(Instant::ZERO + ms(1));
    let s = r.slots().expect("known from its boot");
    assert!(s.next > now, "its first slot is to come");
    // The next channel's first slot is an interval after it; its slot a
    // rotation before that, before the clock's zero, was the latest.
    let at = s.next + ms(20);
    let since = at + s.interval.mul(12) - s.next;
    let plan = r.heartbeat_plan(Beat::Burst, s.channel.next(), MIN_PREAMBLE_SYMBOLS, at);
    assert_eq!(plan.timing, units(since));
    assert_eq!(plan.slot, None);
}

/// A relay with no place given one by a map point heartbeats from then as
/// at boot: its first slot at once, then its boot's burst, which tells its
/// timing; the heartbeat at the change, due at once, waits for the burst's
/// last (spec "Heartbeat", first slot, the burst; "Position").
#[test]
fn a_change_at_a_first_place_waits_for_the_burst() {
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
    let mut r = Node::new(config, 7);
    let mut now = Instant::ZERO;
    let booted = Instant::ZERO + Duration::from_secs(60);
    drive(&mut r, &mut now, booted);
    now = now.max(booted);
    assert_eq!(r.stage, Stage::Running);
    let mut pending = Vec::new();
    let position = Position::from_degrees(50.45, 30.52);
    r.handle(
        Event::App(AppCommand::SetPosition { position }),
        now,
        &mut |a| pending.push(a),
    );
    assert_eq!(r.slots().map(|s| s.next), Some(now), "its first slot");
    let mut frames = Vec::new();
    let mut changed = Vec::new();
    let until = now + Duration::from_secs(5);
    drive_all(&mut r, &mut now, until, pending, &mut |t, a| match a {
        Action::Transmit(f) => frames.push((t, f)),
        Action::Trace(Trace::Changed) => changed.push(t),
        _ => {}
    });
    let hbs = heartbeats_in(&frames);
    let pings: Vec<_> = hbs.iter().filter(|(_, _, hb)| hb.ping).collect();
    assert_eq!(pings.len(), 13, "{hbs:?}");
    assert!(
        pings.iter().all(|(_, _, hb)| hb.timing.is_some()),
        "{hbs:?}"
    );
    let (_, _, slot) = hbs[0];
    assert!(
        !slot.ping && slot.timing.is_none(),
        "the slot's first: {slot:?}"
    );
    assert_eq!(changed.len(), 1, "{hbs:?}");
    assert!(changed[0] > pings[12].0, "after the burst's last: {hbs:?}");
    let (_, _, change) = hbs.iter().find(|(t, _, _)| *t == changed[0]).unwrap();
    assert!(change.map_point && change.timing.is_some(), "{change:?}");
}

/// A burst neither sets nor moves a running relay's slots: sent, or given
/// up when its first heartbeat would go and the bucket cannot pay for it,
/// the slots after it are those before, and the slot heartbeats go on
/// time (spec "Heartbeat", first slot).
#[test]
fn a_burst_leaves_the_slots_as_they_were() {
    use crate::tables::budget::REPLY_RESERVE;
    for short in [false, true] {
        let mut r = Node::new(Config::default(), 9);
        let mut now = Instant::ZERO;
        let t = Instant::ZERO + Duration::from_secs(400);
        drive(&mut r, &mut now, t);
        now = now.max(t);
        let before = r.slots().unwrap();
        r.begin_burst(now);
        if short {
            let spend = r.radio.budget().available(now) - REPLY_RESERVE;
            r.radio.budget_mut().record(spend, now);
        }
        let mut frames = Vec::new();
        let mut traces = Vec::new();
        let until = now + before.interval.mul(3);
        drive_all(&mut r, &mut now, until, Vec::new(), &mut |t, a| match a {
            Action::Transmit(f) => frames.push((t, f)),
            Action::Trace(x) => traces.push(x),
            _ => {}
        });
        let pings = heartbeats_in(&frames)
            .iter()
            .filter(|(_, _, hb)| hb.ping)
            .count();
        assert_eq!(pings == 0, short, "short {short}: {pings}");
        let after = r.slots().unwrap();
        let every = before.interval.as_micros();
        let d = after.next.since(before.next).as_micros();
        assert_eq!(d % every, 0, "short {short}: whole intervals on");
        let k = d / every;
        let on = (u64::from(before.channel.index()) + k) % u64::from(crate::radio::CHANNELS);
        assert_eq!(u64::from(after.channel.index()), on, "short {short}");
        let late: Vec<_> = traces
            .iter()
            .filter_map(|x| match x {
                Trace::SlotHeartbeat { timing, .. } => Some(*timing),
                _ => None,
            })
            .collect();
        assert!(
            late.len() >= 2 && late.iter().all(Option::is_none),
            "short {short}: {late:?}"
        );
    }
}

/// The app's scan on a relay before its first slot sends the burst at
/// once, in every case: one booting, which owes its boot's burst; one
/// rebooted by itself, which owes none; and a sleepy node just plugged in.
/// Each heartbeat of it tells its timing, and the first slot stays where
/// it was set (spec "Heartbeat", first slot).
#[test]
fn a_scan_before_the_first_slot_goes_at_once() {
    for case in 0..3 {
        let config = Config {
            node: NodeFacts {
                own_reboot: case == 1,
                ..NodeFacts::DEFAULT
            },
            ..Config::default()
        };
        let mut r = Node::new(config, 11);
        let mut now = Instant::ZERO;
        match case {
            2 => {
                let pending = on_battery(&mut r);
                let t = Instant::ZERO + Duration::from_secs(1000);
                drive_from(&mut r, &mut now, t, pending);
                now = t;
                let mut pending = Vec::new();
                let power = Platform::Power { external: true };
                r.handle(Event::Platform(power), now, &mut |a| pending.push(a));
                assert!(!r.sleepy());
                let t = now + ms(50);
                drive_from(&mut r, &mut now, t, pending);
                now = now.max(t);
            }
            _ => {
                let t = Instant::ZERO + ms(100);
                drive(&mut r, &mut now, t);
                now = now.max(t);
            }
        }
        let first = r.slots().expect("set before it sends").next;
        if first <= now + ms(400) {
            // The case needs a first slot after the burst.
            r.radio.beacon.next_at(now + Duration::from_secs(4));
        }
        let first = r.slots().unwrap().next;
        let mut pending = Vec::new();
        r.handle(Event::App(AppCommand::Scan), now, &mut |a| pending.push(a));
        let scanned = now;
        let until = now + ms(400);
        let sent = drive_from(&mut r, &mut now, until, pending);
        let hbs = heartbeats_in(&sent);
        let pings: Vec<_> = hbs.iter().filter(|(_, _, hb)| hb.ping).collect();
        assert_eq!(
            pings.len(),
            usize::from(crate::radio::CHANNELS),
            "{case}: {hbs:?}"
        );
        assert!(pings[0].0 < scanned + ms(10), "{case}: {hbs:?}");
        assert!(pings.iter().all(|(_, _, hb)| hb.timing.is_some()), "{case}");
        assert_eq!(r.slots().unwrap().next, first, "{case}");
    }
}

/// A relay's heartbeat taken on a channel other than its hearer's home, as
/// one the radio took on the old home just before a move, times the
/// sender's slots on that channel (spec "Heartbeat", slots).
#[test]
fn a_heartbeat_heard_on_another_channel_times_that_channel() {
    let (mut r, now) = before_a_slot(3, Duration::from_secs(3));
    let other = r.home.next();
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: other,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: Some(0),
        id: name(9),
        short: r.config.node.position.short(),
        section: None,
    };
    let f = mac::frame(&Packet::Heartbeat(hb), other, MIN_PREAMBLE_SYMBOLS).unwrap();
    let event = Event::Received {
        channel: other,
        rssi_dbm: -80,
        snr_db: 10,
        bytes: &f.bytes[..f.len as usize],
    };
    r.handle(event, now, &mut |_| {});
    let n = r.neighbours.get(name(9)).expect("an entry");
    assert!(n.slotted());
    assert_eq!(n.beat_on, other);
    assert_eq!(n.beat_at, now - mac::airtime(&f));
}

/// A heartbeat sent one to seven channels either way from its hearer's
/// and taken by the radio as on its own names that it came from there and
/// is rejected whole: its sender's entry is as it was, no slot, no beat,
/// no reading, no time heard. Eight apart it reads alike and is taken
/// (spec "Heartbeat").
#[test]
fn a_heartbeat_one_to_seven_channels_off_is_rejected_eight_off_taken() {
    for sleepy in [false, true] {
        for d in (-8i8..=8).filter(|&d| d != 0) {
            let (mut r, mut now) = before_a_slot(3, Duration::from_secs(3));
            // The hearer at home in the middle of the plan, or as near it as
            // the offset allows.
            let middle = 6i8.clamp(-d.min(0), 12 - d.max(0));
            r.home = Channel::new(middle as u8).unwrap();
            let on = r.home;
            let sent_on = Channel::new((middle + d) as u8).unwrap();
            let short = r.config.node.position.short();
            let hb = |timing: u16| Heartbeat {
                sent: 0,
                role: if sleepy {
                    HeartbeatRole::Sleepy
                } else {
                    HeartbeatRole::Relay
                },
                carried: false,
                home: on,
                formats: crate::wire::Formats::OURS,
                map_point: false,
                ping: false,
                timing: (!sleepy).then_some(timing),
                id: name(9),
                short,
                section: None,
            };
            let hear = |r: &mut Node, now: Instant, sent_on: Channel, timing, rssi_dbm| {
                let f = mac::frame(
                    &Packet::Heartbeat(hb(timing)),
                    sent_on,
                    MIN_PREAMBLE_SYMBOLS,
                )
                .unwrap();
                let event = Event::Received {
                    channel: on,
                    rssi_dbm,
                    snr_db: 10,
                    bytes: &f.bytes[..f.len as usize],
                };
                r.handle(event, now, &mut |_| {});
            };
            hear(&mut r, now, on, 40, -60);
            let own = *r.neighbours.get(name(9)).expect("an entry");
            now += Duration::from_secs(1);
            hear(&mut r, now, sent_on, 40 + 650, -78);
            let n = *r.neighbours.get(name(9)).unwrap();
            if d.unsigned_abs() == 8 {
                assert_eq!(n.last_heard, now, "eight apart is taken as its own");
                assert_ne!(n.beat_at, own.beat_at, "sleepy {sleepy}");
            } else {
                assert_eq!(n, own, "sleepy {sleepy}, {d} channels off");
            }
        }
    }
}

/// A heartbeat of `id` sent on `sent_on`, as `hb` makes it, heard by `r`
/// on its home channel at `now` with `rssi_dbm`.
fn heard_from(r: &mut Node, hb: Heartbeat, sent_on: Channel, rssi_dbm: i16, now: Instant) {
    let hb = Heartbeat {
        sent: crate::wire::sent_bits(sent_on),
        ..hb
    };
    let mut buf = [0; crate::event::MAX_FRAME];
    let len = Packet::Heartbeat(hb).encode(&mut buf).unwrap();
    let event = Event::Received {
        channel: r.home,
        rssi_dbm,
        snr_db: 10,
        bytes: &buf[..len],
    };
    r.handle(event, now, &mut |_| {});
}

/// A relay `id` on `home`'s heartbeat, on time, or of a sleepy node's
/// burst.
fn plain(r: &Node, id: NodeId, home: Channel, sleepy: bool) -> Heartbeat {
    Heartbeat {
        sent: 0,
        role: if sleepy {
            HeartbeatRole::Sleepy
        } else {
            HeartbeatRole::Relay
        },
        carried: false,
        home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: sleepy,
        timing: None,
        id,
        short: r.config.node.position.short(),
        section: None,
    }
}

/// A relay that watches its radio for a sign that it moves sums the
/// surprises of its fixed neighbours' heartbeats; one sent on another
/// channel is rejected and is none (node.md "A relay's GPS"; spec
/// "Heartbeat").
#[test]
fn a_heartbeat_from_another_channel_is_no_surprise() {
    for d in [-3i8, -2, -1, 1, 2, 3] {
        let (mut r, now) = before_a_slot(3, Duration::from_secs(3));
        // Still a day: its GPS rests and it watches its radio.
        r.still_min = u16::MAX;
        assert!(r.watches());
        let home = r.home;
        let Some(sent_on) = Channel::new((home.index() as i8 + d) as u8) else {
            continue;
        };
        let hb = plain(&r, name(9), home, false);
        heard_from(&mut r, hb, home, -60, now);
        heard_from(&mut r, hb, home, -60, now + ms(1000));
        assert_eq!(r.surprises(), 1, "the second heard on its channel");
        for i in 2..6 {
            heard_from(&mut r, hb, sent_on, -85, now + ms(1000 * i));
        }
        assert_eq!(r.surprises(), 1, "{d} channels off");
    }
}

/// A sleepy node's burst heartbeat is a beat, which opens its window to
/// a relay, only if sent on its home channel (spec "Beats"): one sent
/// on the next channels and heard on the home is rejected (spec
/// "Heartbeat").
#[test]
fn a_burst_heartbeat_from_another_channel_is_no_beat() {
    for d in [-3i8, -2, -1, 0, 1, 2, 3] {
        let (mut r, now) = before_a_slot(3, Duration::from_secs(3));
        let home = r.home;
        let Some(sent_on) = Channel::new((home.index() as i8 + d) as u8) else {
            continue;
        };
        let hb = plain(&r, name(9), home, true);
        heard_from(&mut r, hb, sent_on, -60, now);
        assert_eq!(r.heard.get(name(9)).is_some(), d == 0, "{d} channels off");
    }
}

/// A sleepy node's heartbeat sent on another node's channel, as one that
/// reaches an anchorless neighbour with the long preamble, is no beat to
/// the relays that hear it there: a beat is on its sender's home channel
/// (spec "Beats").
#[test]
fn a_sleepy_heartbeat_off_its_home_is_no_beat() {
    for d in [0u8, 1, 5] {
        let (mut r, now) = before_a_slot(3, Duration::from_secs(3));
        let here = r.home;
        let home = Channel::new((here.index() + d) % crate::radio::CHANNELS).unwrap();
        let hb = Heartbeat {
            ping: false,
            ..plain(&r, name(9), home, true)
        };
        heard_from(&mut r, hb, here, -60, now);
        assert_eq!(
            r.heard.get(name(9)).is_some(),
            d == 0,
            "home {d} channels off"
        );
    }
}

/// A relay that told its slots, turned sleepy by its power and back keeps
/// them: its next slot is one of those it told, not a fresh phase, which
/// its hearers would take for the old (spec "Heartbeat", first slot).
#[test]
fn a_relay_turned_sleepy_and_back_keeps_the_slots_it_told() {
    let config = Config {
        node: NodeFacts {
            own_reboot: true,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut early = 0;
    for seed in 1..=16 {
        let mut r = Node::new(config, seed);
        let mut now = Instant::ZERO;
        let sent = if seed % 2 == 0 {
            // Running, its slot heartbeats gone.
            let t = Instant::ZERO + Duration::from_secs(60);
            drive(&mut r, &mut now, t)
        } else {
            // Still booting: an answer to a ping told its slots before
            // the first, and its power flaps then.
            let t = Instant::ZERO + ms(100);
            drive(&mut r, &mut now, t);
            now = now.max(t);
            let home = r.home;
            let pending = ping_on(&mut r, name(5), home, now);
            let t = now + ANSWER_WINDOW.1 + ms(10);
            let sent = drive_from(&mut r, &mut now, t, pending);
            if heartbeats_in(&sent)
                .iter()
                .all(|(at, _, _)| *at >= r.slots().unwrap().next)
            {
                continue;
            }
            early += 1;
            sent
        };
        assert!(
            !heartbeats_in(&sent).is_empty(),
            "seed {seed}: it told its slots"
        );
        let told = r.slots().unwrap();
        for external in [false, true] {
            let mut pending = Vec::new();
            let power = Platform::Power { external };
            r.handle(Event::Platform(power), now, &mut |a| pending.push(a));
            let t = now + Duration::from_secs(7);
            drive_from(&mut r, &mut now, t, pending);
            now = now.max(t);
        }
        assert!(!r.sleepy(), "seed {seed}");
        let s = r.slots().unwrap();
        let every = told.interval.as_micros();
        let k = (s.next.as_micros() - told.next.as_micros()) / every;
        assert_eq!(
            told.next.as_micros() + k * every,
            s.next.as_micros(),
            "seed {seed}"
        );
        let on = (u64::from(told.channel.index()) + k) % 13;
        assert_eq!(u64::from(s.channel.index()), on, "seed {seed}");
    }
    assert!(early >= 2, "{early} of 8 told their slots before the first");
}

/// A burst's airtime, which the bucket must hold for it to begin, is that
/// of its heartbeats by role: a relay's each at most 15.68 ms, with its
/// timing, a sleepy node's 14.4 ms, with none (spec "Heartbeat", the
/// burst).
#[test]
fn a_burst_costs_its_role_s_airtime() {
    use super::super::heartbeat::burst_airtime;
    for sleepy in [false, true] {
        let mut r = Node::new(Config::default(), 21);
        let mut now = Instant::ZERO;
        if sleepy {
            let pending = on_battery(&mut r);
            let t = Instant::ZERO + Duration::from_secs(1000);
            drive_from(&mut r, &mut now, t, pending);
            now = t;
        } else {
            let t = Instant::ZERO + Duration::from_secs(400);
            drive(&mut r, &mut now, t);
            now = now.max(t);
        }
        r.begin_burst(now);
        let until = now + ms(400);
        let sent = drive(&mut r, &mut now, until);
        let air: Vec<Duration> = heartbeats_in(&sent)
            .iter()
            .filter(|(_, _, hb)| hb.ping)
            .map(|(_, f, _)| mac::airtime(f))
            .collect();
        assert_eq!(air.len(), usize::from(crate::radio::CHANNELS), "{sleepy}");
        let each = burst_airtime(sleepy).div(u64::from(crate::radio::CHANNELS));
        let total = air.iter().fold(Duration::ZERO, |a, &b| a + b);
        match sleepy {
            true => assert_eq!(total, burst_airtime(true)),
            false => {
                assert!(air.iter().all(|&a| a <= each), "{air:?}");
                assert!(total > burst_airtime(true) && total <= burst_airtime(false));
            }
        }
    }
}

/// A timing is the time since the latest slot on its channel, less than a
/// rotation, and two bytes hold it at the longest interval: the timing
/// just before a slot on the channel, a rotation after the one before, is
/// whole, not cut to what two bytes hold, and goes on the wire (spec
/// "Heartbeat", the unit).
#[test]
fn a_timing_a_rotation_long_fits_two_bytes() {
    let interval = |seed| {
        crate::node::heartbeat_interval(Node::new(Config::default(), seed).id, &Config::default())
    };
    let seed = (1..=40).max_by_key(|&seed| interval(seed)).unwrap();
    let (r, _) = before_a_slot(seed, Duration::from_secs(1));
    let s = r.slots().unwrap();
    let rotation = s.interval.mul(u64::from(crate::radio::CHANNELS));
    let start = s.next + rotation - Duration::from_micros(1);
    let plan = r.heartbeat_plan(Beat::Tell, s.channel, MIN_PREAMBLE_SYMBOLS, start);
    let whole = (rotation - Duration::from_micros(1)).as_micros() / TIMING_UNIT.as_micros();
    assert_eq!(plan.slot, None);
    assert_eq!(plan.timing.map(u64::from), Some(whole));
    assert!(whole < u64::from(crate::wire::MAX_TIMING), "{whole}");
    let hb = Heartbeat {
        sent: 0,
        role: HeartbeatRole::Relay,
        carried: false,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: plan.timing,
        id: r.id,
        short: r.config.node.position.short(),
        section: None,
    };
    assert!(mac::frame(&Packet::Heartbeat(hb), s.channel, MIN_PREAMBLE_SYMBOLS).is_some());
}

/// Drive `r` to `until` as [`drive_band`] does, a check of channel `c`
/// begun at `t` finding it busy when `busy(c, t)` and answered `held(t)`
/// later, as the driver holds a check for a reception in progress.
fn drive_checks(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    busy: &dyn Fn(Channel, Instant) -> bool,
    held: &dyn Fn(Instant) -> Duration,
    seen: &mut dyn FnMut(Instant, Action),
) {
    drive_checks_from(r, now, until, Vec::new(), busy, held, seen);
}

/// [`drive_checks`] from the actions `pending` the node has asked for.
fn drive_checks_from(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    mut pending: Vec<Action>,
    busy: &dyn Fn(Channel, Instant) -> bool,
    held: &dyn Fn(Instant) -> Duration,
    seen: &mut dyn FnMut(Instant, Action),
) {
    loop {
        let event = match pending.pop() {
            Some(Action::Lbt(channel)) => {
                let begun = *now;
                *now += held(begun);
                Event::LbtDone {
                    channel,
                    busy: busy(channel, begun),
                    dbm: -130,
                }
            }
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
        r.handle(event, t, &mut |a| match a {
            Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) => pending.push(a),
            a => seen(t, a),
        });
    }
}

/// The heartbeats a relay sent on a slot's channel, and when, and its
/// slot heartbeats skipped, when and why.
type Outcome = (Vec<(Instant, Frame, Heartbeat)>, Vec<(Instant, SkipCause)>);

/// What became of the pending slot by `until` ([`Outcome`]).
fn slot_outcome(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    busy: &dyn Fn(Channel, Instant) -> bool,
    held: &dyn Fn(Instant) -> Duration,
) -> Outcome {
    let c = r.slots().unwrap().channel;
    let mut frames = Vec::new();
    let mut skips = Vec::new();
    drive_checks(r, now, until, busy, held, &mut |t, a| match a {
        Action::Transmit(f) => frames.push((t, f)),
        Action::Trace(Trace::HeartbeatSkipped {
            slot: true, cause, ..
        }) => skips.push((t, cause)),
        _ => {}
    });
    let sent = heartbeats_in(&frames)
        .into_iter()
        .filter(|(_, f, _)| f.channel == c)
        .collect();
    (sent, skips)
}

/// A slot heartbeat checks again a random 0–200 ms after each busy check
/// until the lateness: its channel busy 0.3 to 0.6 s from the slot, more
/// than three checks span, it goes late and tells how late; busy past
/// the lateness, it is skipped, for a busy channel, and not sent later
/// (spec "Heartbeat", slots).
#[test]
fn a_slot_heartbeat_checks_until_its_lateness() {
    let lag = heartbeat_lag(&Config::default());
    for seed in 1..=8 {
        // Busy to 0.3, 0.45 or 0.6 s, which leaves its 0–200 ms backoff
        // and a check within the lateness; or past the lateness.
        for busy_for in [ms(300), ms(450), ms(600), lag + ms(80)] {
            let (mut r, mut now) = before_a_slot(seed, ms(50));
            let s = r.slots().unwrap();
            let busy = |c: Channel, t: Instant| c == s.channel && t < s.next + busy_for;
            let until = s.next + ms(2000);
            let (sent, skips) = slot_outcome(&mut r, &mut now, until, &busy, &|_| Duration::ZERO);
            let case = std::format!("seed {seed}, busy {busy_for:?}: {sent:?} {skips:?}");
            if busy_for < lag {
                assert!(skips.is_empty(), "{case}");
                assert_eq!(sent.len(), 1, "{case}");
                let (t, _, hb) = sent[0];
                let start = t + TX_START;
                assert!(start >= s.next + busy_for, "{case}");
                assert!(start <= s.next + lag, "{case}");
                assert_eq!(hb.timing, units(start.since(s.next)), "{case}");
            } else {
                assert!(sent.is_empty(), "{case}");
                assert_eq!(skips.len(), 1, "{case}");
                let (t, cause) = skips[0];
                assert_eq!(cause, SkipCause::Busy, "{case}");
                assert!(t <= s.next + lag, "{case}");
            }
            // The slot passed either way.
            assert_eq!(r.slots().unwrap().channel, s.channel.next(), "{case}");
            // Its last check's backoff passed with the slot.
            let next = r.slots().unwrap().next;
            assert!(r.heartbeat_ready_at().is_some_and(|t| t >= next), "{case}");
        }
    }
}

/// A slot heartbeat held by the bucket past its lateness is skipped, not
/// for a busy channel, and not sent later (spec "Heartbeat", slots).
#[test]
fn a_slot_heartbeat_the_bucket_holds_past_its_lateness_is_skipped() {
    use crate::tables::budget::DEPTH;
    for seed in 1..=4 {
        let (mut r, mut now) = before_a_slot(seed, ms(50));
        let s = r.slots().unwrap();
        // Empty, and 150 ms of airtime owed: 1.5 s to refill a heartbeat.
        r.radio.budget_mut().record(DEPTH + ms(150), now);
        let until = s.next + ms(3000);
        let (sent, skips) =
            slot_outcome(&mut r, &mut now, until, &|_, _| false, &|_| Duration::ZERO);
        assert!(sent.is_empty(), "seed {seed}: {sent:?}");
        assert_eq!(skips.len(), 1, "seed {seed}");
        assert_eq!(skips[0].1, SkipCause::Bucket, "seed {seed}");
    }
}

/// A check that clears too late for the heartbeat to start within its
/// lateness, held for a reception, skips it: not for a busy channel
/// (spec "Heartbeat", slots).
#[test]
fn a_check_that_clears_too_late_skips_the_slot_heartbeat() {
    let lag = heartbeat_lag(&Config::default());
    let mut cleared = 0;
    for seed in 1..=8 {
        let (mut r, mut now) = before_a_slot(seed, ms(50));
        let s = r.slots().unwrap();
        // Busy to 0.7 s; a check from then on waits out a long frame.
        let busy = |c: Channel, t: Instant| c == s.channel && t < s.next + ms(700);
        let held = |t: Instant| match t >= s.next + ms(700) {
            true => time_on_air(255, crate::sniff::LONG_PREAMBLE_SYMBOLS),
            false => Duration::ZERO,
        };
        let (sent, skips) = slot_outcome(&mut r, &mut now, s.next + ms(2000), &busy, &held);
        assert!(sent.is_empty(), "seed {seed}: {sent:?}");
        assert_eq!(skips.len(), 1, "seed {seed}");
        let (t, cause) = skips[0];
        if cause == SkipCause::Reception {
            assert!(t > s.next + lag, "seed {seed}");
            cleared += 1;
        } else {
            assert_eq!(cause, SkipCause::Busy, "seed {seed}");
        }
    }
    assert!(cleared > 0, "no check cleared too late");
}

/// An answer to a ping due while the slot heartbeat waits out a busy
/// channel goes between its checks (spec "Heartbeat", slots).
#[test]
fn an_answer_goes_between_the_slot_heartbeat_s_checks() {
    let mut between = 0;
    for seed in 1..=24 {
        let (mut r, mut now) = before_a_slot(seed, ms(2000));
        let s = r.slots().unwrap();
        let asks = r.home.next().next().next().next().next().next();
        if asks == s.channel {
            continue;
        }
        ping_on(&mut r, name(5), asks, now);
        let busy = |c: Channel, t: Instant| c == s.channel && t < s.next + ms(2000);
        let mut frames = Vec::new();
        let mut skipped = None;
        drive_checks(
            &mut r,
            &mut now,
            s.next + ms(3000),
            &busy,
            &|_| Duration::ZERO,
            &mut |t, a| match a {
                Action::Transmit(f) => frames.push((t, f)),
                Action::Trace(Trace::HeartbeatSkipped { slot: true, .. }) => {
                    skipped.get_or_insert(t);
                }
                _ => {}
            },
        );
        let skipped = skipped.expect("the slot heartbeat skipped");
        let answers: Vec<_> = heartbeats_in(&frames)
            .into_iter()
            .filter(|(_, f, hb)| f.channel == asks && !hb.ping)
            .collect();
        assert_eq!(answers.len(), 1, "seed {seed}: {answers:?}");
        let t = answers[0].0;
        between += usize::from(t > s.next && t < skipped);
    }
    assert!(between > 0, "no answer fell between the checks");
}

/// The slot heartbeat's skips that came of `push`, run from `at` after its
/// slot to 2 s after it with the slot's channel, and `also`'s, busy
/// throughout: `push` makes something else of the node's take the radio.
fn skips_after(
    seed: u64,
    at: Duration,
    also: Option<Channel>,
    push: &dyn Fn(&mut Node, Instant) -> Vec<Action>,
) -> Option<Vec<SkipCause>> {
    let (mut r, mut now) = before_a_slot(seed, ms(2000));
    let s = r.slots().unwrap();
    if r.home == s.channel {
        return None;
    }
    hear_neighbour(&mut r, &mut now, name(9), false);
    let busy = |c: Channel, t: Instant| {
        (c == s.channel || Some(c) == also) && t >= s.next && t < s.next + ms(2000)
    };
    let mut skips = Vec::new();
    let mut seen = |_: Instant, a: Action| {
        if let Action::Trace(Trace::HeartbeatSkipped {
            slot: true, cause, ..
        }) = a
        {
            skips.push(cause);
        }
    };
    drive_checks(
        &mut r,
        &mut now,
        s.next + at,
        &busy,
        &|_| Duration::ZERO,
        &mut seen,
    );
    now = now.max(s.next + at);
    if r.slots().unwrap().next != s.next {
        // Skipped before `at`.
        return None;
    }
    let pending = push(&mut r, now);
    let until = s.next + ms(2000);
    drive_checks_from(
        &mut r,
        &mut now,
        until,
        pending,
        &busy,
        &|_| Duration::ZERO,
        &mut seen,
    );
    Some(skips)
}

/// A slot heartbeat that checked busy and was then held past its lateness
/// by the relay's own hand-over awaiting its ACK is skipped for the relay's
/// own sends, not for a busy channel; held so by another heartbeat, for
/// that heartbeat (spec "Heartbeat", slots).
#[test]
fn a_skip_after_a_busy_check_is_for_what_held_it() {
    let me = Config::default().node.position;
    let far = Position {
        lat: me.lat + 100_000,
        ..me
    };
    let send = |r: &mut Node, now: Instant| {
        let mut pending = Vec::new();
        let send = AppCommand::Send {
            notify: false,
            dst_pos: far,
            dst_id: name(70),
            payload: b"held",
            tag: 0,
        };
        r.handle(Event::App(send), now, &mut |a| pending.push(a));
        pending
    };
    let (mut sending, mut beat) = (0, 0);
    for seed in 1..=24 {
        if let Some(skips) = skips_after(seed, ms(780), None, &send) {
            assert_eq!(skips.len(), 1, "seed {seed}: {skips:?}");
            assert!(
                matches!(skips[0], SkipCause::Sending | SkipCause::Busy),
                "seed {seed}: {skips:?}"
            );
            sending += usize::from(skips[0] == SkipCause::Sending);
        }
        let home = before_a_slot(seed, ms(2000)).0.home;
        let change = |r: &mut Node, _: Instant| {
            r.changed();
            Vec::new()
        };
        if let Some(skips) = skips_after(seed, ms(650), Some(home), &change) {
            assert_eq!(skips.len(), 1, "seed {seed}: {skips:?}");
            assert!(
                matches!(skips[0], SkipCause::Heartbeat | SkipCause::Busy),
                "seed {seed}: {skips:?}"
            );
            beat += usize::from(skips[0] == SkipCause::Heartbeat);
        }
    }
    assert!(sending > 0, "no skip for the relay's own sends");
    assert!(beat > 0, "no skip for another heartbeat");
}

/// While the slot heartbeat waits for its next check, another heartbeat
/// due goes first, but a burst, begun or owed, waits for the slot
/// heartbeat: it has no deadline, the slot heartbeat has its lateness
/// (spec "Heartbeat", slots).
#[test]
fn between_a_slot_heartbeat_s_checks_others_go_and_its_check_goes_before_a_burst_due_with_it() {
    let (mut r, mut now) = before_a_slot(1, ms(50));
    let s = r.slots().unwrap();
    now = now.max(s.next + ms(100));
    r.slot_checks_again_at(now);
    r.changed();
    assert_eq!(r.heartbeat_taken(now), Some(Beat::Change));

    let (mut r, mut now) = before_a_slot(1, ms(50));
    now = now.max(s.next + ms(100));
    r.slot_checks_again_at(now);
    r.begin_burst(now);
    assert_eq!(r.heartbeat_taken(now), Some(Beat::Slot), "an owed burst");

    let (mut r, mut now) = before_a_slot(1, ms(50));
    now = now.max(s.next + ms(100));
    r.slot_checks_again_at(now + ms(50));
    r.begin_burst(now);
    assert_eq!(r.heartbeat_taken(now), Some(Beat::Burst));
    assert!(r.burst_goes());
    r.slot_checks_again_at(now);
    assert_eq!(r.heartbeat_taken(now), Some(Beat::Slot), "a burst going");
}

/// A heartbeat given up or sent back for the bucket leaves a change due
/// at once to go in the same step, not left for a wakeup: a move's
/// heartbeat, which must leave the reply reserve, and an answer to a ping.
#[test]
fn a_heartbeat_the_bucket_turns_back_lets_a_change_go_at_once() {
    use crate::tables::budget::REPLY_RESERVE;
    for beat in [Beat::Tell, Beat::PingAnswer(name(5))] {
        let (mut r, now) = before_a_slot(1, ms(2000));
        let other = Channel::new((r.home.index() + 1) % crate::CHANNELS).unwrap();
        if beat == Beat::Tell {
            r.moved_from(other, now);
        }
        r.heartbeat_under_way(other, beat);
        r.changed();
        let spend = r.radio.budget().available(now) - REPLY_RESERVE;
        r.radio.budget_mut().record(spend, now);
        let home = r.home;
        let mut checked = Vec::new();
        r.handle(Event::Wakeup, now, &mut |a| {
            if let Action::Lbt(c) = a {
                checked.push(c);
            }
        });
        assert_eq!(checked, [home], "{beat:?}");
    }
}

/// A slot heartbeat skipped when taken leaves the burst's next heartbeat
/// due: it is checked in the same step, not left for a wakeup.
#[test]
fn a_burst_goes_on_in_the_step_its_slot_heartbeat_is_skipped() {
    let (mut r, mut now) = before_a_slot(1, ms(50));
    let s = r.slots().unwrap();
    now = now.max(s.next + ms(100));
    r.slot_checks_again_at(now + ms(50));
    r.begin_burst(now);
    assert_eq!(r.heartbeat_taken(now), Some(Beat::Burst));
    let late = s.next + ms(1000);
    r.slot_checks_again_at(late);
    let mut skipped = false;
    let mut checked = false;
    r.handle(Event::Wakeup, late, &mut |a| match a {
        Action::Trace(Trace::HeartbeatSkipped { slot: true, .. }) => skipped = true,
        Action::Lbt(_) => checked = true,
        _ => {}
    });
    assert!(skipped && checked, "skipped {skipped}, checked {checked}");
}
