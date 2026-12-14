//! A sleepy node the button turns relay bursts (roadmap D246, D254; spec
//! "Heartbeat", "Nodes"): it knows the relays in reach when the burst has
//! run. One turned by its power does not.

use bark_proto::node::{burst_tail, heartbeat_deaf, ANSWER_WINDOW, BURST_CLEAR};
use bark_proto::radio::{time_on_air, MIN_PREAMBLE_SYMBOLS};
use bark_proto::wire::HEARTBEAT_LEN;
use bark_proto::{Config, Duration, Instant};
use bark_sim::scenario::{RoleSpec, ScriptAction};
use bark_sim::{Scenario, Sim};

/// A slot of the new relay's that falls in its burst: its heartbeat, on
/// time and so with no timing, goes then (spec "Heartbeat", the burst):
/// 19.5 ms.
fn slot_in_burst() -> Duration {
    heartbeat_deaf(HEARTBEAT_LEN)
}

/// From the turn to the last answer: the burst on a clear band, a slot
/// heartbeat that may fall in it, and the time it runs after its last
/// heartbeat (spec "Heartbeat"): 4.06 s.
fn bound() -> Duration {
    slot_in_burst() + BURST_CLEAR + burst_tail(&Config::default())
}

fn at(s: f64) -> Instant {
    Instant::from_micros((s * 1e6) as u64)
}

/// The node named `name`.
fn node(sim: &Sim, name: &str) -> u32 {
    let tail = format!("({name})");
    (0..sim.node_count() as u32)
        .find(|&i| sim.label(i).ends_with(&tail))
        .unwrap_or_else(|| panic!("no node {name}"))
}

fn knows(sim: &Sim, i: u32, j: u32) -> bool {
    let id = sim.node_id(j);
    sim.relay(i).neighbours().any(|n| n.id == id)
}

/// The answers each node sent after `from`, by the trace in `file`.
fn answers(sim: &Sim, file: &std::path::Path, i: u32, from: f64) -> usize {
    let line = format!("{}: Answer", sim.label(i));
    std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .filter(|l| l.ends_with(&line))
        .filter(|l| l.split(' ').next().unwrap().parse::<f64>().unwrap() >= from)
        .count()
}

/// Six relays in a ring 300 m round a sleepy node, each in its reach and
/// none in another's; the node is anchored to the first. Its button is
/// held, or it is plugged in, at 1500 s.
fn ring(seed: u64, action: ScriptAction) -> Scenario {
    let mut sc = Scenario::new("ring-wake", seed, 1600.0).point("S", RoleSpec::Leaf, 0.0, 0.0);
    for k in 0..6 {
        let a = k as f64 * std::f64::consts::TAU / 6.0;
        let name = format!("R{k}");
        sc = sc
            .point(&name, RoleSpec::Relay, 300.0 * a.cos(), 300.0 * a.sin())
            .link("S", &name, if k == 0 { -85.0 } else { -100.0 });
    }
    sc.script(1500.0, "S", action, None)
}

/// The chance that one of two relays that cannot hear each other loses
/// its answer to the other's at the node: each answers at a random time in
/// the 2 600 ms window after the ping it heard, all on the node's home
/// channel, and the two overlap when they start within an airtime,
/// 14.4 ms, of each other: 2a/T - (a/T)², 0.011. The pings they heard
/// went within 273 ms of each other, which moves their windows that much
/// at most.
fn overlap() -> f64 {
    let a = time_on_air(HEARTBEAT_LEN as u8, MIN_PREAMBLE_SYMBOLS).as_micros() as f64;
    let (from, to) = ANSWER_WINDOW;
    let t = (to - from).as_micros() as f64;
    2.0 * a / t - (a / t).powi(2)
}

/// Whether relay `i`, which hears the node alone, heard a heartbeat of its
/// burst from `from` to `to` s, by the trace in `file`.
fn heard(sim: &Sim, file: &std::path::Path, i: u32, from: f64, to: f64) -> bool {
    let line = format!("{}: rx ", sim.label(i));
    std::fs::read_to_string(file).unwrap().lines().any(|l| {
        let t = l.split(' ').next().unwrap().parse::<f64>().unwrap();
        t >= from && t < to && l.contains(&line) && l.contains("HEARTBEAT") && l.contains("ping")
    })
}

/// Over seeds 1 to 20, the node woken by the button knows the relays of
/// the ring when its burst has run, and each relay that heard its ping
/// answers it once. A relay off its home channel at the ping, sending its
/// own heartbeat or taking a reading, misses it, a few in a hundred. The
/// relays cannot hear each other, so two answers may collide at the node:
/// no more are missed than twice the rate `overlap` gives. Without the
/// burst it heard the relays only as their rotations came to its channel:
/// up to 195 s.
#[test]
fn the_button_wakes_a_node_that_knows_its_relays_within_the_bound() {
    let limit = bound().as_micros() as f64 / 1e6;
    let (mut missed, mut expected, mut deaf) = (0usize, 0.0, 0);
    for seed in 1..=20 {
        let sc = ring(seed, ScriptAction::Hold);
        let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("ring-wake-{seed}.trace"));
        let mut sim = Sim::new(&sc).expect("builds");
        sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
        let s = node(&sim, "S");
        let relays: Vec<u32> = (0..6).map(|k| node(&sim, &format!("R{k}"))).collect();
        sim.run_until(at(1499.0));
        assert!(sim.relay(s).sleepy());
        let anchor = sim.relay(s).anchor().map(|a| a.id);
        assert_eq!(anchor, Some(sim.node_id(relays[0])));
        sim.run_until(at(1500.0 + limit));
        assert!(!sim.relay(s).sleepy());
        let known: Vec<bool> = relays.iter().map(|&r| knows(&sim, s, r)).collect();
        sim.run();
        let burst_ends = 1500.0 + (slot_in_burst() + BURST_CLEAR).as_micros() as f64 / 1e6;
        for (k, &r) in relays.iter().enumerate() {
            let pinged = heard(&sim, &file, r, 1500.0, burst_ends);
            let answered = answers(&sim, &file, r, 1500.0);
            assert_eq!(
                answered,
                usize::from(pinged),
                "seed {seed}: {}",
                sim.label(r)
            );
            if !pinged {
                deaf += 1;
                continue;
            }
            if !known[k] {
                missed += 1;
            }
            expected += 1.0 - (1.0 - overlap()).powi(relays.len() as i32 - 1);
        }
    }
    println!("{deaf} missed the ping, {missed} answers lost, {expected:.2} expected");
    assert!(deaf <= 4, "{deaf} of 120 missed the ping");
    assert!(
        missed as f64 <= 2.0 * expected,
        "{missed} missed, {expected:.2} expected"
    );
}

/// Plugging in sends no burst: a node plugged in draws no answer.
#[test]
fn plugging_in_draws_no_answer() {
    for seed in 1..=3 {
        let sc = ring(seed, ScriptAction::Plug);
        let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("ring-plug-{seed}.trace"));
        let mut sim = Sim::new(&sc).expect("builds");
        sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
        sim.run();
        let s = node(&sim, "S");
        assert!(!sim.relay(s).sleepy());
        for k in 0..6 {
            let r = node(&sim, &format!("R{k}"));
            assert_eq!(
                answers(&sim, &file, r, 1500.0),
                0,
                "seed {seed}: {}",
                sim.label(r)
            );
        }
    }
}

/// One of `r`'s slots and its channel, and its interval, by its slot
/// heartbeats in the trace `file`.
fn grid(sim: &Sim, file: &std::path::Path, r: u32) -> (i64, i64, i64) {
    let line = format!("{}: SlotHeartbeat {{ channel: Channel(", sim.label(r));
    let slots: Vec<(i64, i64)> = std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .filter_map(|l| {
            let rest = &l[l.find(&line)? + line.len()..];
            let c = rest[..rest.find(')')?].parse().ok()?;
            let at = &rest[rest.find("slot: Instant(")? + 14..];
            Some((c, at[..at.find(')')?].parse().ok()?))
        })
        .collect();
    let (c0, t0) = slots[0];
    let (c1, t1) = slots[1];
    let steps = (c1 - c0)
        .rem_euclid(i64::from(bark_proto::radio::CHANNELS))
        .max(1);
    (c0, t0, (t1 - t0) / steps)
}

/// A relay's burst beside strong neighbours, whose radios take a frame
/// from a channel nearby as their own, 18 dB down from the next channel
/// and 30 dB from the one after, as measured on the desk (2026-12-09): a
/// hearer may decode the burst's heartbeat on its own channel and others
/// sent one or two channels off, whose timing names those channels' slots.
/// Each names the channel it was sent on, and one from another channel
/// is rejected, so no hearer keeps slots that are not the relay's (spec
/// "Heartbeat", slots). The simulator takes frames from at most two
/// channels away; up to eight apart is the core's test
/// (`a_heartbeat_one_to_seven_channels_off_is_rejected_eight_off_taken`).
#[test]
fn a_burst_heard_from_channels_nearby_sets_no_false_slots() {
    let (mut leaks, mut timed) = ([0; 3], 0);
    for seed in 1..=6 {
        let mut sc = Scenario::new("burst-leak", seed, 620.0).point("R", RoleSpec::Relay, 0.0, 0.0);
        for k in 0..6 {
            let name = format!("H{k}");
            sc = sc
                .point(&name, RoleSpec::Relay, 10.0, k as f64)
                .link("R", &name, -40.0);
        }
        let mut sc = sc.script(600.0, "R", ScriptAction::Scan, None);
        sc.radio.neighbour_lock = true;
        sc.radio.acr1_db = 18.0;
        sc.radio.acr2_db = 30.0;
        sc.radio.neighbour_header_fail = 0.0;
        sc.radio.neighbour_decode = 0.3;
        let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("burst-leak-{seed}.trace"));
        let mut sim = Sim::new(&sc).expect("builds");
        sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
        let r = node(&sim, "R");
        // The burst has gone, and no slot heartbeat of R's since.
        sim.run_until(at(600.3));
        let id = sim.node_id(r);
        let trace = std::fs::read_to_string(&file).unwrap();
        let (c0, t0, every) = grid(&sim, &file, r);
        let home = format!(
            " from {} home {} sent bits ",
            sim.label(r),
            sim.relay(r).home().index()
        );
        for k in 0..6 {
            let h = node(&sim, &format!("H{k}"));
            let rx = format!("{}: rx ch ", sim.label(h));
            for l in trace
                .lines()
                .filter(|l| l.split(' ').next().unwrap().parse::<f64>().unwrap() >= 600.0)
                .filter(|l| l.contains(&rx) && l.contains(&home))
            {
                let field = |after: &str| -> u8 {
                    let rest = &l[l.find(after).unwrap() + after.len()..];
                    rest.split(' ').next().unwrap().parse().unwrap()
                };
                // Two bits tell 0, 1 and 2 channels off, the model's reach.
                let off = (field(&rx) + 4 - field("sent bits ")) % 4;
                leaks[usize::from(off.min(4 - off))] += 1;
            }
            let n = sim.relay(h).neighbours().find(|n| n.id == id).unwrap();
            if !n.slotted() {
                continue;
            }
            timed += 1;
            let at = n.beat_at.as_micros() as i64;
            let k = ((at - t0) as f64 / every as f64).round() as i64;
            let on = (c0 + k).rem_euclid(i64::from(bark_proto::radio::CHANNELS));
            let label = sim.label(h);
            assert_eq!(i64::from(n.beat_on.index()), on, "seed {seed}: {label}");
            assert!(
                (at - (t0 + k * every)).abs() < 500_000,
                "seed {seed}: {label}"
            );
        }
    }
    println!("heard {leaks:?} of R's heartbeats sent 0, 1 and 2 channels off; {timed} timed it");
    assert!(
        leaks[1] > 0 && leaks[2] > 0,
        "taken from one and two channels off: {leaks:?}"
    );
    assert!(timed > 0, "no hearer kept the burst's slots");
}
