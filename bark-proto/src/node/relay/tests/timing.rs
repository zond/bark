//! A relay's heartbeats tell its slots (spec "Heartbeat", slots): what
//! each heartbeat carries, which one is the slot heartbeat, and what the
//! slot heartbeat does once it goes.

use super::super::heartbeat::{Beat, Plan};
use super::*;
use crate::node::{heartbeat_lag, NodeFacts, Numbers};
use crate::radio::TX_START;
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
    // Late: its lateness, one byte to the lateness and past it.
    assert_eq!(plan(Beat::Slot, c, min, at + ms(12)), slot(Some(1), false));
    assert_eq!(plan(Beat::Slot, c, min, at + lag), slot(Some(72), false));
    assert_eq!(
        plan(Beat::Slot, c, min, at + ms(2000)),
        slot(Some(166), false)
    );
    for beat in [Beat::PingAnswer(name(5)), Beat::Tell, Beat::Change] {
        // From the slot to the lateness after it: the slot heartbeat.
        assert_eq!(plan(beat, c, min, at + on_time), slot(None, true));
        assert_eq!(plan(beat, c, min, at + ms(100)), slot(Some(8), true));
        assert_eq!(plan(beat, c, min, at + lag), slot(Some(72), true));
        // Before the slot or past the lateness: its timing.
        assert_eq!(plan(beat, c, min, at + lag + ms(1)), timed(lag + ms(1)));
        assert_eq!(plan(beat, c, min, at - ms(1)), timed(t.mul(13) - ms(1)));
        assert_eq!(plan(beat, c, min, at - on_time), timed(t.mul(13) - on_time));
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
    // A burst's carries none.
    assert_eq!(plan(Beat::Burst, c, min, at + on_time), Plan::NONE);
}

/// A sleepy node has no slots, and its heartbeats say nothing of them
/// (spec "Heartbeat", slots).
#[test]
fn a_sleepy_node_tells_no_slots() {
    let mut s = Relay::new(Config::default(), 3);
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
            .all(|(_, _, hb)| hb.sleepy && hb.timing.is_none()),
        "{hbs:?}"
    );
    let plan = s.heartbeat_plan(Beat::Sleepy, s.home, MIN_PREAMBLE_SYMBOLS, now);
    assert_eq!(plan, Plan::NONE);
}

/// The slot heartbeat sent and how late it started: when it was handed
/// to the radio, its trace's start against it, its timing in the frame.
fn slot_sent(
    r: &mut Relay,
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
/// after its backoff and carries its lateness in whole units: one byte
/// (spec "Heartbeat", slots).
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
        let mut r = Relay::new(config, seed);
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
        // The answer counts: no other within an interval.
        let pending = ping_on(&mut r, name(6), s.channel, now);
        let until = now + Duration::from_secs(4);
        let traces = drive_traces(&mut r, &mut now, until, pending);
        assert!(!traces.contains(&Trace::Answer), "seed {seed}");
    }
    assert!(found >= 2, "{found}");
}

/// An answer to a ping that starts on the slot's channel within the
/// lateness after the slot, but after the slot heartbeat went, is not the
/// slot heartbeat: a slot has one only, and the answer carries its timing
/// (spec "Heartbeat", slots).
#[test]
fn an_answer_after_the_slot_heartbeat_is_no_slot_heartbeat() {
    let (mut r, mut now) = before_a_slot(4, ms(50));
    let s = r.slots().unwrap();
    let after = s.next + ms(10);
    let traces = drive_traces(&mut r, &mut now, after, Vec::new());
    now = now.max(after);
    assert!(
        traces.iter().any(
            |x| matches!(x, Trace::SlotHeartbeat { slot, promoted: false, .. } if *slot == s.next)
        ),
        "the slot heartbeat went: {traces:?}"
    );
    // Its answer comes 253.5 ms or more later.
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
        "none in 4 s, the slot's gone and the next is later"
    );
    let answers: Vec<_> = heartbeats_in(&frames)
        .into_iter()
        .filter(|(_, f, hb)| f.channel == s.channel && !hb.ping)
        .collect();
    assert_eq!(answers.len(), 1, "{answers:?}");
    let (t, _, hb) = answers[0];
    assert_eq!(hb.timing, units((t + TX_START).since(s.next)));
    assert!(hb.section.is_none());
}

/// A relay whose slots were set anew while its slot heartbeat waited out a
/// busy channel, as when it turned relay again, sends it as a heartbeat of
/// no slot, with its timing, and its new first slot is not passed by it
/// (spec "Heartbeat", slots).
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
        assert_eq!(hbs.len(), 1, "seed {seed}: {hbs:?}");
        assert_eq!(slots, 0, "seed {seed}");
        let (t, f, hb) = hbs[0];
        // Its new slots run back from the first as forward: the latest
        // on the frame's channel before it started.
        let start = (t + TX_START).as_micros() as i64;
        let interval = fresh.interval.as_micros() as i64;
        let latest = (-26..13)
            .map(|k: i64| (k, fresh.next.as_micros() as i64 + k * interval))
            .filter(|&(k, at)| {
                (i64::from(fresh.channel.index()) + k).rem_euclid(13)
                    == i64::from(f.channel.index())
                    && at <= start
            })
            .map(|(_, at)| at)
            .max()
            .unwrap();
        let since = Duration::from_micros((start - latest) as u64);
        assert_eq!(hb.timing, units(since), "seed {seed}");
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
fn ping_on(r: &mut Relay, asker: NodeId, home: Channel, now: Instant) -> Vec<Action> {
    let hb = Heartbeat {
        sleepy: false,
        anchorless: false,
        carried: false,
        home,
        format: crate::wire::FORMAT,
        map_point: false,
        leaving: false,
        ping: true,
        timing: None,
        id: asker,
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
    let mut pending = Vec::new();
    r.handle(event, now, &mut |a| pending.push(a));
    pending
}

/// A relay whose first slot waits for its boot's burst sends, of
/// heartbeats, only the burst's: an answer to a ping heard before then
/// waits for the burst's last heartbeat, which sets the slots, and then
/// tells them (spec "Heartbeat", slots).
#[test]
fn a_relay_before_its_first_slot_answers_after_its_burst() {
    let mut r = Relay::new(Config::default(), 5);
    let mut now = Instant::ZERO;
    let home = r.home;
    let pending = ping_on(&mut r, name(5), home, now);
    assert!(r.slots().is_none(), "its slots wait for its burst");
    let mut frames = Vec::new();
    let mut traces = Vec::new();
    let until = Instant::ZERO + Duration::from_secs(20);
    drive_all(&mut r, &mut now, until, pending, &mut |t, a| match a {
        Action::Transmit(f) => frames.push((t, f)),
        Action::Trace(x) => traces.push((t, x)),
        _ => {}
    });
    let hbs = heartbeats_in(&frames);
    let last_ping = hbs
        .iter()
        .filter(|(_, _, hb)| hb.ping)
        .nth(12)
        .expect("a burst")
        .0;
    let answered = traces
        .iter()
        .find(|(_, x)| *x == Trace::Answer)
        .expect("an answer")
        .0;
    assert!(answered > last_ping, "{answered:?} before {last_ping:?}");
    assert!(
        hbs.iter().all(|(t, _, hb)| hb.ping || *t > last_ping),
        "only the burst's before: {hbs:?}"
    );
    let (_, _, answer) = hbs.iter().find(|(t, _, _)| *t == answered).unwrap();
    assert!(answer.timing.is_some() || slot_heartbeat_at(answer.id, answered) == Some(true));
}

/// A relay that boots by a reboot of its own begins no burst, and its
/// slots are known from its boot: an answer before its first slot tells
/// them by a timing reckoned back from it, as if its slots had gone
/// before (spec "Heartbeat", slots).
#[test]
fn an_answer_before_the_first_slot_reckons_back() {
    let config = Config {
        node: NodeFacts {
            own_reboot: true,
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Relay::new(config, 6);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + ms(1));
    now = now.max(Instant::ZERO + ms(1));
    let s = r.slots().expect("known from its boot");
    assert!(s.next > now, "its first slot is to come");
    // The next channel's first slot is an interval after it; its slot a
    // rotation before that, before the clock's zero, was the latest.
    let since = now + s.interval.mul(12) - s.next;
    let plan = r.heartbeat_plan(
        Beat::PingAnswer(name(5)),
        s.channel.next(),
        MIN_PREAMBLE_SYMBOLS,
        now,
    );
    assert_eq!(plan.timing, units(since));
    assert_eq!(plan.slot, None);
}

/// A relay with no place given one by a map point heartbeats from then as
/// at boot: its boot's burst, which sets its first slot; the heartbeat at
/// the change, due at once, waits for the burst's last and then tells the
/// slots (spec "Heartbeat", slots; "Position").
#[test]
fn a_change_due_before_the_first_slot_waits_for_it() {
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
    let mut r = Relay::new(config, 7);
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
    assert!(r.slots().is_none(), "its slots wait for its burst");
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
    assert_eq!(changed.len(), 1, "{hbs:?}");
    assert!(changed[0] > pings[12].0, "after the burst's last: {hbs:?}");
    let (_, _, change) = hbs.iter().find(|(t, _, _)| *t == changed[0]).unwrap();
    assert!(change.map_point && change.timing.is_some(), "{change:?}");
}
