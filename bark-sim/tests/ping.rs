//! Bursts and their answers in the simulated radio (roadmap D254; spec
//! "Heartbeat"): a relay with a full neighbour table bursts; relays
//! switched on together burst together; a crowd reloads its maps; nodes
//! that reboot into an update burst not.

use bark_proto::node::{burst_tail, heartbeat_interval, BURST_CLEAR};
use bark_proto::{Config, Instant};
use bark_sim::scenario::{RoleSpec, ScriptAction, TrafficSpec};
use bark_sim::{Scenario, Sim};
use std::path::{Path, PathBuf};

fn at(s: f64) -> Instant {
    Instant::from_micros((s * 1e6) as u64)
}

/// How long a burst and its answers take on a clear band, seconds.
fn burst_s() -> f64 {
    (BURST_CLEAR + burst_tail(&Config::default())).as_micros() as f64 / 1e6
}

fn trace_file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.trace"))
}

/// The lines of the trace in `file`, with their times.
fn lines(file: &Path) -> Vec<(f64, String)> {
    std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .filter_map(|l| {
            let t = l.split(' ').next()?.parse::<f64>().ok()?;
            Some((t, l.to_string()))
        })
        .collect()
}

/// Of `lines`, those of node `label` from `from` to `to` s that hold `what`.
fn count(lines: &[(f64, String)], label: &str, from: f64, to: f64, what: &str) -> usize {
    let who = format!("{label}: ");
    lines
        .iter()
        .filter(|(t, l)| *t >= from && *t < to && l.contains(&who) && l.contains(what))
        .count()
}

/// Burst heartbeats sent by `label` in `[from, to)`: `Trace::Burst`, one
/// each, and not the `BurstBegins` that opens a burst.
fn burst_heartbeats(lines: &[(f64, String)], label: &str, from: f64, to: f64) -> usize {
    let who = format!("{label}: ");
    lines
        .iter()
        .filter(|(t, l)| *t >= from && *t < to && l.contains(&who) && l.ends_with(": Burst"))
        .count()
}

/// An answer received: a heartbeat with a timing, a relay's but its slot
/// heartbeat's on time. A heartbeat at a change or a move's would count too: none of the
/// first comes here, and a window near a move is left out ([`near_a_move`]).
fn answers_heard(lines: &[(f64, String)], label: &str, from: f64, to: f64) -> usize {
    let who = format!("{label}: rx ");
    lines
        .iter()
        .filter(|(t, l)| {
            *t >= from
                && *t < to
                && l.contains(&who)
                && l.contains("HEARTBEAT")
                && l.contains(", timing")
        })
        .count()
}

/// Whether any node moved its home from 10 s before `from` to `to`: its
/// heartbeats on every channel would count as answers.
fn near_a_move(lines: &[(f64, String)], from: f64, to: f64) -> bool {
    lines
        .iter()
        .any(|(t, l)| *t >= from - 10.0 && *t < to && l.contains("HomeChannelMoved"))
}

/// A relay with 64 relays in reach, 25 m apart in a square, asks ten
/// times, a minute apart: how many answer, and how many of their answers
/// reach it, 922 ms of airtime in the 2 600 ms window each time. All hear
/// each other, so the answers' listen-before-talk spreads them, and an
/// answer whose every check is busy is skipped as any heartbeat.
#[test]
fn a_relay_with_64_relays_in_reach_bursts() {
    let mut sc = Scenario::new("ping-64", 1, 1100.0).point("R0", RoleSpec::Relay, 100.0, 100.0);
    let mut k = 1;
    for i in 0..9 {
        for j in 0..9 {
            if k > 64 || (i == 4 && j == 4) {
                continue;
            }
            let name = format!("R{k}");
            sc = sc.point(&name, RoleSpec::Relay, 25.0 * i as f64, 25.0 * j as f64);
            k += 1;
        }
    }
    let asks: Vec<f64> = (0..10).map(|n| 400.0 + 60.0 * n as f64).collect();
    for &t in &asks {
        sc = sc.script(t, "R0", ScriptAction::Scan, None);
    }
    let file = trace_file("ping-64");
    let mut sim = Sim::new(&sc).expect("builds");
    sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
    sim.run();
    let l = lines(&file);
    let r0 = sim.label(0);
    let (mut sent, mut skipped, mut heard) = (0, 0, 0);
    let asks: Vec<f64> = asks
        .into_iter()
        .filter(|&t| !near_a_move(&l, t, t + burst_s()))
        .collect();
    for &t in &asks {
        for i in 1..sim.node_count() as u32 {
            let label = sim.label(i);
            sent += count(&l, &label, t, t + burst_s(), ": Answer");
            skipped += count(&l, &label, t, t + burst_s(), "HeartbeatSkipped");
        }
        heard += answers_heard(&l, &r0, t, t + burst_s());
    }
    assert!(asks.len() >= 8, "{} asks far from a move", asks.len());
    let asked = 64 * asks.len();
    println!(
        "64 relays in reach, {} asks: {sent} answers sent of {asked}, {skipped} skipped for a busy \
         channel, {heard} heard by the asker ({:.0} %)",
        asks.len(),
        100.0 * heard as f64 / sent.max(1) as f64
    );
    assert!(
        sent + skipped >= asked * 9 / 10,
        "{sent} + {skipped} of {asked}"
    );
    assert!(heard * 10 >= sent * 6, "{heard} of {sent}");
}

/// A hundred relays 40 m apart in a square, switched on in the same
/// second, as after a power cut: each bursts at its first heartbeat,
/// unanswered, since all are in their first rotation, and each learns the
/// others from their pings. By a heartbeat interval and a burst after the
/// switch-on each has filled its table of 64 (spec "Neighbour table").
#[test]
fn a_hundred_relays_switched_on_together() {
    let mut sc = Scenario::new("boot-100", 2, 120.0);
    for i in 0..10 {
        for j in 0..10 {
            let name = format!("R{}", 10 * i + j);
            sc = sc.point(&name, RoleSpec::Relay, 40.0 * i as f64, 40.0 * j as f64);
        }
    }
    sc.boot = Default::default();
    let mut sim = Sim::new(&sc).expect("builds");
    let by = Config::default().numbers.heartbeat_max.as_micros() as f64 / 1e6 + burst_s();
    sim.run_until(at(by));
    let known: Vec<usize> = (0..100)
        .map(|i| sim.relay(i).neighbours().filter(|n| !n.sleepy()).count())
        .collect();
    let least = *known.iter().min().unwrap();
    let mean = known.iter().sum::<usize>() as f64 / 100.0;
    sim.run();
    let s = sim.summary();
    println!(
        "100 relays switched on together: by {by:.1} s each knows {mean:.1} of 99 on average, \
         {least} at least; {} frames, {:.1} s on the air in {} s",
        s.tx_frames, s.airtime_s, sc.duration_s
    );
    let full = bark_proto::tables::neighbours::NEIGHBOURS;
    assert!(least >= full, "{known:?}");
}

/// A crowd: 8 relays 150 m from its middle and 120 sleepy nodes within
/// 100 m of it, all in reach of each other, each sleepy node texting six
/// times an hour; with `scans`, each of the 128 reloads its map once a
/// minute from 600 s to 2100 s. The askers, relays first.
fn crowd(scans: bool, seed: u64) -> (Scenario, Vec<String>) {
    let mut sc = Scenario::new("crowd", seed, 2400.0);
    let mut askers = Vec::new();
    for k in 0..8 {
        let a = k as f64 * std::f64::consts::TAU / 8.0;
        let name = format!("R{k}");
        sc = sc.point(&name, RoleSpec::Relay, 150.0 * a.cos(), 150.0 * a.sin());
        askers.push(name);
    }
    for k in 0..120 {
        let name = format!("S{k}");
        let (x, y) = (
            ((k * 37) % 200) as f64 - 100.0,
            ((k * 53) % 200) as f64 - 100.0,
        );
        sc = sc.point(&name, RoleSpec::Leaf, x, y);
        askers.push(name);
    }
    sc.traffic.push(TrafficSpec::Poisson {
        per_leaf_per_hour: 6.0,
        payload_min: 100,
        payload_max: 100,
        destination: bark_sim::scenario::Destination::Uniform,
    });
    if scans {
        // Each of the 128 reloads its map every minute from 600 s to
        // 2100 s, at its own phase: two bursts a second in reach of every
        // relay.
        for (k, name) in askers.iter().enumerate() {
            let mut t = 600.0 + (k as f64 * 0.47) % 60.0;
            while t < 2100.0 {
                sc = sc.script(t, name, ScriptAction::Scan, None);
                t += 60.0;
            }
        }
    }
    (sc, askers)
}

/// A crowd of 120 sleepy nodes and 8 relays, all in reach of each other,
/// reloads its maps, every node once a minute, two bursts a second in
/// every relay's reach, while the sleepy nodes text at six times the rate
/// of spec "Capacity and sizing". A relay answers the pings from its
/// bucket, with the reply reserve kept: its texts are delivered as without
/// the reloads, an asker learns relays from what answers come, and no
/// sleepy node loses its anchor to the answers (spec "Heartbeat",
/// "Relay choice").
#[test]
fn a_crowd_reloads_its_maps() {
    let mut results = Vec::new();
    for scans in [false, true] {
        let (sc, askers) = crowd(scans, 3);
        let file = trace_file(&format!("crowd-{scans}"));
        let mut sim = Sim::new(&sc).expect("builds");
        sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
        sim.run();
        let l = lines(&file);
        let s = sim.summary();
        let mut answers = 0;
        let mut most = 0.0f64;
        for i in 0..8u32 {
            let label = sim.label(i);
            let n = count(&l, &label, 600.0, 2100.0, ": Answer");
            let t = heartbeat_interval(sim.node_id(i), &Config::default()).as_micros() as f64 / 1e6;
            answers += n;
            most = most.max(n as f64 * t / 1500.0);
        }
        let checks: usize = (8..sim.node_count() as u32)
            .map(|i| count(&l, &sim.label(i), 600.0, 2100.0, "AnchorListen {"))
            .sum();
        // What an asker heard in its bursts' answers.
        let mut learned = 0;
        let mut bursts = 0;
        if scans {
            for (k, name) in askers.iter().enumerate() {
                let label = sim.label(k as u32);
                assert!(label.ends_with(&format!("({name})")));
                let mut t = 600.0 + (k as f64 * 0.47) % 60.0;
                while t < 2100.0 {
                    if !near_a_move(&l, t, t + burst_s()) {
                        learned += answers_heard(&l, &label, t, t + burst_s());
                        bursts += 1;
                    }
                    t += 60.0;
                }
            }
            // At least one relay a burst, of the 8 that answer from their
            // buckets: about 5 are heard.
            assert!(
                learned >= bursts,
                "{learned} answers heard in {bursts} bursts"
            );
        }
        println!(
            "crowd, reloads {scans}: delivered {}/{} ({:.3}), latency p90 {} ms, airtime {:.1} s, \
             relays' answers {answers} (the busiest at {:.0} % of one an interval), listens \
             for the anchor {checks}, answers heard per burst {:.2}",
            s.app.delivered,
            s.app.originated,
            s.app.delivered as f64 / s.app.originated.max(1) as f64,
            s.app.latency.as_ref().map_or(0.0, |l| l.p90_ms),
            s.airtime_s,
            100.0 * most,
            learned as f64 / bursts.max(1) as f64
        );
        results.push((
            s.app.delivered as f64 / s.app.originated.max(1) as f64,
            checks,
        ));
    }
    let (quiet, busy) = (results[0], results[1]);
    assert!(busy.0 >= quiet.0 - 0.02, "{quiet:?} {busy:?}");
    assert!(busy.1 <= quiet.1 + 2, "{quiet:?} {busy:?}");
}

/// A relay and the twenty sleepy nodes anchored to it take an image over
/// the mesh and reboot into it within the same second, as the nodes of an
/// area do: a reboot of a node's own begins no burst, so the relay bursts
/// not. With the time away measured each sleepy node keeps its watches and
/// hears its anchor in them; not known, each listens for its stored
/// anchor at once; and each comes back to it (spec "Heartbeat", "Relay choice",
/// "Updates over the mesh").
#[test]
fn nodes_that_reboot_into_an_update_together_burst_not() {
    use bark_sim::scenario::AwayForm;
    for (away, listens) in [(AwayForm::Measured, 0), (AwayForm::Unknown, 20)] {
        let mut sc =
            Scenario::new("update-together", 4, 2400.0).point("R", RoleSpec::Relay, 0.0, 0.0);
        for k in 0..20 {
            let a = k as f64 * std::f64::consts::TAU / 20.0;
            sc = sc.point(
                &format!("S{k}"),
                RoleSpec::Leaf,
                60.0 * a.cos(),
                60.0 * a.sin(),
            );
        }
        sc.install = Some(bark_sim::scenario::Installs {
            from_s: Some(900.0),
            over_s: 1.0,
            share: 1.0,
            away,
            ..Default::default()
        });
        let file = trace_file(&format!("update-together-{away:?}"));
        let mut sim = Sim::new(&sc).expect("builds");
        sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
        sim.run();
        let rows = sim.install_rows();
        assert_eq!(rows.len(), 21, "every node installs");
        let first = rows
            .iter()
            .filter_map(|r| r.rebooted)
            .min()
            .expect("rebooted");
        let from = first.as_micros() as f64 / 1e6;
        let l = lines(&file);
        let bursts = burst_heartbeats(&l, &sim.label(0), from, sc.duration_s);
        // The boot comes a swap after the reboot, a measured time away's
        // reading after that.
        use bark_sim::install::{READING_MOST_US, SWAP_US};
        let booted = from + (SWAP_US + READING_MOST_US) as f64 / 1e6;
        let checks: usize = (1..sim.node_count() as u32)
            .map(|i| {
                count(
                    &l,
                    &sim.label(i),
                    from,
                    booted + 1.0,
                    ": AnchorListen { why: Reboot",
                )
            })
            .sum();
        let before: usize = (0..sim.node_count() as u32)
            .map(|i| burst_heartbeats(&l, &sim.label(i), 0.0, from))
            .sum();
        println!(
            "21 nodes rebooted into an update from {from:.1} s, the time away {away:?}: the \
             relay's burst heartbeats after {bursts}, listens for the anchor at once {checks}, \
             {before} before (their switch-on)"
        );
        assert_eq!(bursts, 0);
        assert_eq!(checks, listens, "{away:?}");
        assert_eq!(before, 21 * usize::from(bark_proto::radio::CHANNELS));
        let rid = sim.node_id(0);
        for i in 1..sim.node_count() as u32 {
            assert_eq!(
                sim.relay(i).anchor().map(|a| a.id),
                Some(rid),
                "{} {away:?}",
                sim.label(i)
            );
        }
    }
}
