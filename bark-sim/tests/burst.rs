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
