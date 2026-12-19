//! Whole-scenario tests: determinism, the capacity-sized run, and S1.

use bark_proto::node::CLOCK_DRIFT_PPM;
use bark_proto::Why;
use bark_sim::links::{FadingParams, Model, Site};
use bark_sim::scenario::{
    Availability, Destination, InterfererSpec, Placement, RoleSpec, ScriptAction, TrafficSpec,
};
use bark_sim::texts::Fate;
use bark_sim::{Scenario, Sim};
use std::time::Instant as Wall;

/// A city block with every moving part switched on: generated nodes,
/// shadowing, indoor loss, fading, interferers, Poisson traffic, dark
/// leaves, scripted test signals, observers and a time series.
fn busy_block(seed: u64) -> Scenario {
    let mut sc = Scenario::new("busy-block", seed, 120.0)
        .place(Placement::Lattice {
            role: RoleSpec::Relay,
            x0: 0.0,
            y0: 0.0,
            width_m: 2000.0,
            height_m: 2000.0,
            spacing_m: 500.0,
            jitter_m: 50.0,
            indoor: false,
            rooftop: false,
        })
        .place(Placement::Density {
            role: RoleSpec::Leaf,
            x0: 0.0,
            y0: 0.0,
            width_m: 2000.0,
            height_m: 2000.0,
            per_km2: 50.0,
            indoor: true,
            rooftop: false,
            relay_share: 0.0,
        });
    sc.links.exponent = 3.5;
    sc.links.indoor_loss_db = 10.0;
    sc.links.shadowing_sigma_db = 6.0;
    sc.links.fading = FadingParams {
        sigma_db: 4.0,
        correlation_time_s: 30.0,
        step_s: 5.0,
    };
    sc.interferers.push(InterfererSpec {
        x: 1000.0,
        y: 1000.0,
        channel: 6,
        power_dbm: 10.0,
        lora: false,
        mean_on_s: 2.0,
        mean_off_s: 5.0,
        from_s: 0.0,
    });
    sc.traffic.push(TrafficSpec::Poisson {
        per_leaf_per_hour: 60.0,
        payload_min: 20,
        payload_max: 120,
        destination: Destination::Within { radius_m: 800.0 },
    });
    sc.availability = Some(Availability {
        mean_available_s: 60.0,
        mean_dark_s: 20.0,
    });
    sc.metrics.observers = vec!["relay:0".into(), "relay:12".into()];
    sc.metrics.cadence_s = Some(10.0);
    // The air is the cores' own traffic: a scripted frame from a node
    // whose core uses its radio could start while the core's excursion
    // is out, which the radio does not allow.
    sc.events.push(bark_sim::scenario::ScriptedEvent {
        at_s: 60.0,
        node: "relay:5".into(),
        action: ScriptAction::Remove,
        channel: None,
        len: None,
        preamble_symbols: None,
        dbm: None,
        own_reboot: false,
        boot_text: true,
    });
    sc
}

/// No message to a destination reachable from its origin is lost without
/// a trace: each is delivered, reported lost where it died, or still held
/// by a core at the end (`Sim::messages`). A message to an unreachable
/// destination can end untraced when it has split in two
/// (spec "Why the search finds a path"): both copies search the same
/// relays, and a relay whose search for one copy has ended absorbs the
/// other. It would be lost anyway, and is only counted.
fn accounted(sim: &Sim, what: &str) {
    let lost: Vec<_> = sim
        .messages()
        .enumerate()
        .filter(|(_, (_, f, reachable))| *f == Fate::Unaccounted && *reachable)
        .map(|(tag, (t, _, _))| (tag, t))
        .collect();
    assert!(lost.is_empty(), "{what}: lost without a trace {lost:?}");
    // Every return held for a sleepy parent has one fate.
    let r = sim.summary().app.returns;
    assert_eq!(r.held, r.held_fates(), "{what}: {r:?}");
}

/// Load a scenario from `scenarios/`.
fn scenario(file: &str) -> Scenario {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../scenarios")
        .join(file);
    Scenario::load(&path).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn run(sc: &Scenario) -> (String, String) {
    let mut sim = Sim::new(sc).expect("builds");
    sim.run();
    (sim.summary().json(), sim.metrics.csv())
}

#[test]
fn same_seed_gives_bit_identical_output() {
    let sc = busy_block(42);
    let (j1, c1) = run(&sc);
    let (j2, c2) = run(&sc);
    assert_eq!(j1, j2);
    assert_eq!(c1, c2);
    // And the run did something worth comparing.
    let mut sim = Sim::new(&sc).unwrap();
    sim.run();
    let s = sim.summary();
    assert!(s.rx.candidates > 100, "{}", s.table());
    assert!(
        s.rx.delivered > 0 && s.rx.deaf.total() + s.rx.lost_capture + s.rx.sinr_fail > 0,
        "{}",
        s.table()
    );
    assert!(s.app.originated + s.app.unaddressed > 100);
    assert!(
        s.channels[6].busy_fraction.unwrap() > 0.0,
        "the interferer shows"
    );
    assert_ne!(run(&busy_block(43)).0, j1);
}

#[test]
fn capacity_scenario_runs_a_minute_quickly() {
    // S4 with its sparse relays alone (`scenarios/s4-sparse.toml`): the
    // collision domain of spec "Capacity and sizing", 28 km² with 269
    // relays, a fifth of them on roofs, and 20 000 leaves. The bound is
    // the sparse case's; `s4-capacity.toml` adds its people's home nodes.
    let mut sc = scenario("s4-sparse.toml");
    sc.duration_s = 60.0;
    // Every node switched on at once, so that the minute holds all of them,
    // as by a reboot of its own, so that the minute is the boot listen this
    // measures: switched on by people every node would burst at once, 13
    // heartbeats each, six times the frames, which the scenario spreads over
    // half an hour (spec "Heartbeat").
    sc.boot = Default::default();
    sc.protocol.own_reboot = Some(true);
    let t0 = Wall::now();
    let mut sim = Sim::new(&sc).expect("builds");
    let built = t0.elapsed();
    sim.run();
    let total = t0.elapsed();
    let s = sim.summary();
    println!(
        "capacity scenario: {} relays, {} leaves, {} links ({} pairs, cut-off {:.0} m), {} events; \
         build {:.2} s, run {:.2} s, total {:.2} s",
        s.relays,
        s.leaves,
        s.links.links,
        s.links.pairs,
        s.links.cutoff_m,
        s.events,
        built.as_secs_f64(),
        (total - built).as_secs_f64(),
        total.as_secs_f64()
    );
    assert_eq!((s.relays, s.leaves), (269, 20_000));
    let roofs = (0..s.relays)
        .filter(|&r| sim.site(r) == Site::Rooftop)
        .count();
    assert_eq!(roofs, 53);
    // Two rooftops 3 km apart hear each other at sensitivity on average
    // (spec "Physical layer", "Capacity and sizing"); a windowsill pair
    // that far apart does not.
    let p = &sc.links;
    let at_3km = 10.0 - p.path_loss_db(3000.0);
    let sens = sc.radio.sensitivity_dbm();
    assert!((at_3km - p.site_loss_db(Site::Rooftop, Site::Rooftop) - sens).abs() < 0.1);
    assert!(at_3km - p.site_loss_db(Site::Outdoor, Site::Rooftop) < sens - 20.0);
    // In the first minute nobody has a card yet: people swap them once
    // the run has settled (docs/simulator-realism-2026-12-09.md), so each
    // person's turn to write, some 320 in all, begins nothing.
    let c = s.app.contacts.as_ref().expect("contacts");
    assert_eq!(s.app.originated, 0);
    assert!(
        c.begun_nothing > 200,
        "{} turns in a minute",
        c.begun_nothing
    );
    // "A few seconds" on an optimised build, and the minute is all boot
    // listen, in which each of the 20 000 sleepy nodes sweeps thirteen
    // channels a second; unoptimised test builds are several times
    // slower, and CI's runners take 80 to 105 s by their load: the bound
    // there catches a run twice as slow, not a slow runner.
    let limit = if cfg!(debug_assertions) { 200.0 } else { 20.0 };
    assert!(
        total.as_secs_f64() < limit,
        "took {:.2} s",
        total.as_secs_f64()
    );
}

/// S1 seeds run by the test: the first ten, and four that once lost
/// messages at B (roadmap D21).
const S1_SEEDS: [u64; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 27, 32, 40];

#[test]
fn s1_parses_and_runs() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scenarios/s1-line.toml");
    let sc = Scenario::load(&path).expect("S1 parses");
    assert_eq!(sc.links.model, Model::Table);
    let sim = Sim::new(&sc).expect("S1 builds");
    // A and C cannot hear each other.
    let p = sc.radio.sensitivity_dbm();
    let (a, c) = (0, 2);
    let ac = sim
        .links()
        .get(a, c)
        .map(|l| l.base_dbm as f64)
        .unwrap_or(f64::NEG_INFINITY);
    assert!(ac < p, "A hears C at {ac} dBm");
    assert!(
        sim.links()
            .get(a, 1)
            .is_some_and(|l| l.base_dbm as f64 > p + 10.0),
        "A hears B"
    );
    let c = bark_proto::Config::default();
    let settled = bark_proto::Instant::ZERO
        + c.numbers.boot_listen
        + c.numbers
            .heartbeat_max
            .mul(bark_proto::radio::CHANNELS.into());
    assert_eq!(
        settled.as_micros() as f64 / 1e6,
        sc.settle_s,
        "the scenario's settle time is one rotation after the first"
    );
    for seed in S1_SEEDS {
        let mut sc = sc.clone();
        sc.seed = seed;
        s1_seed(&sc, settled);
    }
}

/// One run of S1. Once the relays know each other, a worst-case rotation
/// after their first (spec "Channel at boot", "Heartbeat"), every text
/// with an address is delivered until B is removed at 20 minutes. After
/// that the search of each from LA, a sleepy node, ends at its anchor A,
/// which returns it to LA in LA's window, and LA, its origin, gives it
/// back to its application, no way (spec "Return to parent"); or, while A
/// waits out the ban on B, A refuses it and LA gives it back with that
/// wait, busy, and the application gives up a wait past its patience
/// (spec "A sleepy node's own message"). The last may still wait at A for
/// LA's next beat as the run ends. The application skips the texts due
/// while LA holds one. Every message has a fate, except one sent as the
/// run ends.
fn s1_seed(sc: &Scenario, settled: bark_proto::Instant) {
    let seed = sc.seed;
    let mut sim = Sim::new(sc).expect("S1 builds");
    sim.run();
    let s = sim.summary();
    let skipped = s.app.offers.skipped;
    assert_eq!(
        s.app.originated + s.app.unaddressed + skipped,
        60,
        "seed {seed}: one text every 30 s for 30 minutes"
    );
    let removal = bark_proto::Instant::ZERO + bark_proto::Duration::from_secs(1200);
    let fates: Vec<_> = sim.originated().filter(|(t, _)| *t < sim.end()).collect();
    assert!(
        fates.iter().all(|(_, f)| *f != Fate::Unaccounted),
        "seed {seed}: {fates:?}"
    );
    let (before, after): (Vec<_>, Vec<_>) = fates.iter().partition(|(t, _)| *t < removal);
    let on: Vec<_> = before.iter().filter(|(t, _)| *t >= settled).collect();
    assert!(
        on.iter().all(|(_, f)| *f == Fate::Delivered),
        "seed {seed}: {before:?}\n{}",
        s.table()
    );
    // Texts skipped while LA held one fall before the removal or after it.
    let after_n = after.len() as u64;
    assert_eq!(after_n, 20 - sim.skipped_since(removal), "seed {seed}");
    let la = sim
        .message_rows()
        .iter()
        .map(|r| r.src)
        .next()
        .expect("texts");
    let given_back = |f: &Fate| matches!(f, Fate::GivenBack { node, .. } if *node == la);
    assert!(
        after
            .iter()
            .all(|(_, f)| given_back(f) || *f == Fate::InFlight),
        "seed {seed}: {after:?}"
    );
    assert!(
        after.iter().any(|(_, f)| *f
            == Fate::GivenBack {
                node: la,
                why: Why::NoWay
            }),
        "seed {seed}: {after:?}"
    );
    assert!(s.app.returns.taken > 0, "seed {seed}");
    assert_eq!(
        s.app.returns.held,
        s.app.returns.held_fates(),
        "seed {seed}"
    );
    assert_eq!(s.app.lost_dropped.total(), 0, "seed {seed}");
    // The summary splits the run the same way.
    let phases = &s.app.phases;
    let names: Vec<_> = phases.iter().map(|p| p.phase.as_str()).collect();
    assert_eq!(names, ["before settle", "settled", "after removal"]);
    let (mid, off) = (&phases[1], &phases[2]);
    assert_eq!(mid.originated as usize, on.len(), "seed {seed}");
    assert_eq!(
        (mid.delivery_ratio, mid.lost_at.len(), mid.unaccounted),
        (1.0, 0, 0),
        "seed {seed}"
    );
    assert_eq!(
        (off.originated, off.delivered, off.unaccounted),
        (after_n, 0, 0),
        "seed {seed}"
    );
    let back = after.iter().filter(|(_, f)| given_back(f)).count() as u64;
    assert_eq!(off.lost_at.values().sum::<u64>(), back, "seed {seed}");
    assert_eq!(back + off.in_flight, after_n, "seed {seed}");
    // B was removed at 20 minutes and its relay core stopped.
    assert!(sim.resting(1).is_none());
    assert!(sim.resting(0).is_some() && sim.resting(2).is_some());
}

/// A sleepy node LA whose anchor A has no way to the destination, a relay
/// nobody hears: A returns each text to LA in LA's window, and LA, the
/// origin, gives it back to its application, no way, which does not offer
/// it again (spec "Return to parent", "Sending"). Nothing is dropped and
/// nothing is left over.
#[test]
fn a_sleepy_node_whose_anchor_has_no_way_gets_its_text_back() {
    let mut sc = Scenario::new("no-way", 1, 1800.0)
        .point("A", RoleSpec::Relay, 0.0, 0.0)
        .point("LA", RoleSpec::Leaf, 50.0, 0.0)
        .point("C", RoleSpec::Relay, 5_000.0, 0.0)
        .link("A", "LA", -80.0);
    sc.settle_s = 390.0;
    sc.traffic.push(TrafficSpec::Periodic {
        from: "LA".into(),
        to: "C".into(),
        interval_s: 120.0,
        start_s: Some(600.0),
        payload_bytes: 40,
    });
    let mut sim = Sim::new(&sc).expect("builds");
    sim.run();
    let s = sim.summary();
    let rows = sim.message_rows();
    let la = rows.first().expect("texts").src;
    let ended: Vec<_> = rows
        .iter()
        .filter(|r| r.t_s + 600.0 < sc.duration_s)
        .collect();
    assert!(ended.len() >= 5, "{} texts", ended.len());
    for r in &ended {
        assert_eq!(
            r.fate,
            Fate::GivenBack {
                node: la,
                why: Why::NoWay
            },
            "text {}\n{}",
            r.tag,
            s.table()
        );
    }
    assert_eq!(s.app.delivered, 0);
    assert_eq!(s.app.lost_dropped.total(), 0, "{}", s.table());
    assert!(s.app.given_back.no_way >= ended.len() as u64);
    let r = s.app.returns;
    assert!(r.taken >= ended.len() as u64);
    assert_eq!((r.no_place, r.unheard), (0, 0));
    // Every held return is in one fate.
    assert_eq!(r.held, r.held_fates(), "{r:?}");
    accounted(&sim, "no way");
}

/// S1b: A and C, which cannot hear each other, hand to B at the same
/// instant every 30 s, so every first hand-over collides at B. The retry
/// wait (spec "Retry wait") pulls them apart: over 100 seeds the settled
/// phase delivers 0.961 on average, worst seed 0.900. What is lost is a
/// message whose three attempts all collided. B demoted by A or C after
/// two such failures is still tried, as their last neighbour.
#[test]
fn s1b_hidden_terminals_come_apart() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scenarios/s1b-hidden.toml");
    let mut sc = Scenario::load(&path).expect("S1b parses");
    // Its sleepy nodes take what is held for them at once, so that what
    // is measured is the hand-over at B, not the wait for a beat at the end
    // of the run.
    sc.protocol.sleepy_listens = Some(true);
    let seeds = 1..=10;
    let mut ratios = Vec::new();
    for seed in seeds {
        let mut sc = sc.clone();
        sc.seed = seed;
        let mut sim = Sim::new(&sc).expect("S1b builds");
        sim.run();
        let s = sim.summary();
        let settled = &s.app.phases[1];
        assert_eq!(settled.phase, "settled");
        assert!(settled.delivery_ratio >= 0.85, "seed {seed}: {}", s.table());
        accounted(&sim, &format!("S1b seed {seed}"));
        ratios.push(settled.delivery_ratio);
        let b = &s.nodes.as_ref().expect("per-node metrics")[1];
        assert!(
            b.m.rx.lost_capture + b.m.rx.sinr_fail > 0,
            "seed {seed}: no collisions at B; the scenario no longer tests hidden terminals"
        );
    }
    let mean = ratios.iter().sum::<f64>() / ratios.len() as f64;
    assert!(mean >= 0.93, "{ratios:?}");
}

/// S2, the block (docs/simulator-design.md, "Scenario catalogue"): ten
/// windowsill relays and eighty indoor leaves over a square kilometre for
/// an hour. A smoke test on one seed: it runs, delivers most texts, and
/// the relays neither oscillate between channels nor approach their duty
/// cycle.
///
/// Over seeds 1 to 10 the settled phase delivers 0.86, worst seed 0.70
/// (seed 1: 0.78), and the 80 leaves change relay 70 times an hour. The
/// bounds leave a margin below seed 1's 0.78 and 65. Indoors at the
/// design's relay density half the leaves hear their relay less than
/// 12 dB above sensitivity; a leaf still changes relay about once an
/// hour, when it has missed its anchor's heartbeat two rotations running
/// and its check hears another relay (spec "Relay choice"), and texts
/// already queued at the old relay expire there.
#[test]
fn s2_block_smoke() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scenarios/s2-block.toml");
    let sc = Scenario::load(&path).expect("S2 parses");
    let c = bark_proto::Config::default();
    let settled = (c.numbers.boot_listen
        + c.numbers
            .heartbeat_max
            .mul(bark_proto::radio::CHANNELS.into()))
    .as_micros() as f64
        / 1e6;
    assert_eq!(settled, sc.settle_s, "settle time derived as in S1");
    let mut sim = Sim::new(&sc).expect("S2 builds");
    sim.run();
    let s = sim.summary();
    assert_eq!((s.relays, s.leaves), (10, 80));
    let phase = &s.app.phases[1];
    assert_eq!(phase.phase, "settled");
    assert!(phase.originated >= 15, "{}", s.table());
    assert!(phase.delivery_ratio >= 0.7, "{}", s.table());
    assert!(s.relay_changes <= 100, "{}", s.table());
    assert_eq!((s.app.duplicates, s.app.misdelivered), (0, 0));
    accounted(&sim, "S2");
    let nodes = s.nodes.as_ref().expect("per-node metrics");
    for n in nodes.iter().filter(|n| n.label.starts_with("relay")) {
        // The choice at the end of the first rotation and no move after it
        // (spec "Channel at boot", "Channel moves").
        assert!(
            n.m.home_moves <= 1,
            "{}: {} home moves",
            n.label,
            n.m.home_moves
        );
        assert!(
            n.airtime_fraction < 0.02,
            "{}: airtime {:.3}",
            n.label,
            n.airtime_fraction
        );
    }
}

/// The event trace (`--trace FILE`) records a message from end to end and
/// does not change the run.
#[test]
fn trace_follows_a_message_and_changes_nothing() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scenarios/s1-line.toml");
    let sc = Scenario::load(&path).expect("S1 parses");
    let (plain, _) = run(&sc);
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("s1.trace");
    let mut sim = Sim::new(&sc).expect("S1 builds");
    sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
    sim.run();
    assert_eq!(sim.summary().json(), plain);
    let trace = std::fs::read_to_string(&file).unwrap();
    let lines: Vec<_> = trace.lines().filter(|l| l.contains("#20")).collect();
    for step in [
        "leaf 3 (LA): app send #20",
        "relay 0 (A): forwarded #20 to relay 1 (B)",
        "relay 2 (C): queued #20 for leaf 4 (LC)",
        "leaf 4 (LC): app message #20",
    ] {
        assert!(
            lines.iter().any(|l| l.contains(step)),
            "{step:?} not in\n{}",
            lines.join("\n")
        );
    }
}

/// The corridor (`scenarios/corridor.toml`): two flows meet head on at
/// every relay of a line of five. Seeds 1 to 3 deliver at least 0.93 of
/// the settled phase; the bound leaves room for the spread between seeds.
///
/// Its sleepy nodes take what is held for them at once here
/// (`sleepy_listens`), so that what is measured is the corridor, not the
/// wait for a beat at the end of the run.
#[test]
fn corridor_carries_crossing_flows() {
    let mut sc = scenario("corridor.toml");
    sc.protocol.sleepy_listens = Some(true);
    for seed in 1..=3 {
        let mut sc = sc.clone();
        sc.seed = seed;
        let mut sim = Sim::new(&sc).expect("builds");
        sim.run();
        let s = sim.summary();
        let settled = &s.app.phases[1];
        assert_eq!(settled.phase, "settled");
        assert_eq!(settled.unreachable, 0, "the corridor is connected");
        assert!(settled.delivery_ratio >= 0.9, "seed {seed}: {}", s.table());
        assert_eq!((s.app.duplicates, s.app.misdelivered), (0, 0));
        accounted(&sim, &format!("corridor seed {seed}"));
    }
}

/// Sleepy nodes alone (`scenarios/sleepy-only.toml`): sixty sleepy nodes
/// and no relay. Every node turns anchorless and they route among
/// themselves; seeds 1 to 3 deliver at least 0.9 of the settled phase,
/// the bound leaving room for a message still on its way at the end.
#[test]
fn sleepy_nodes_with_no_relay_deliver_among_themselves() {
    let sc = scenario("sleepy-only.toml");
    for seed in 1..=3 {
        let mut sc = sc.clone();
        sc.seed = seed;
        let mut sim = Sim::new(&sc).expect("builds");
        sim.run();
        let s = sim.summary();
        assert_eq!(s.relays, 0);
        let settled = &s.app.phases[1];
        assert_eq!(settled.phase, "settled");
        assert!(settled.originated >= 40, "seed {seed}: {}", s.table());
        assert!(settled.delivery_ratio >= 0.9, "seed {seed}: {}", s.table());
        assert_eq!((s.app.duplicates, s.app.misdelivered), (0, 0));
        accounted(&sim, &format!("sleepy-only seed {seed}"));
    }
}

/// A pocket of lone nodes behind a sleepy one (`scenarios/pocket.toml`):
/// four sleepy nodes in anchorless mode whose only way to a mesh of two
/// relays is a sleepy node anchored there, known to them by its long
/// beats on their channels (spec "Beats"). Texts cross both ways and
/// within the pocket: seeds 1 to 3 each deliver 0.9 or more of the 55 or
/// more texts of the settled phase.
#[test]
fn a_pocket_of_lone_nodes_reaches_the_mesh_through_a_sleepy_one() {
    let sc = scenario("pocket.toml");
    for seed in 1..=3 {
        let mut sc = sc.clone();
        sc.seed = seed;
        let mut sim = Sim::new(&sc).expect("builds");
        sim.run();
        let s = sim.summary();
        assert_eq!(s.relays, 2);
        let settled = &s.app.phases[1];
        assert_eq!(settled.phase, "settled");
        assert!(settled.originated >= 55, "seed {seed}: {}", s.table());
        assert!(settled.delivery_ratio >= 0.9, "seed {seed}: {}", s.table());
        assert_eq!((s.app.duplicates, s.app.misdelivered), (0, 0));
        accounted(&sim, &format!("pocket seed {seed}"));
    }
}

/// The ring (`scenarios/ring.toml`): eight relays, each leaf sending to
/// the leaf three relays on, every 2 s. The relays run at their duty cap
/// with messages waiting for each other round the ring, and none is
/// dropped for want of room: seeds 1 to 40 deliver 0.958 to 0.982 of the
/// settled phase. The bound leaves room for the spread between seeds
/// (`docs/ring-jam-2026-10-18.md`).
///
/// Its sleepy nodes take what is held for them at once here
/// (`sleepy_listens`): on the beat a node can take only what its holder's
/// delivery queue held at the beat, 41 messages, against the 150 a beat
/// period of this flow brings (`docs/one-node-type-2026-10-16.md`).
#[test]
fn ring_carries_flows_that_wait_for_each_other() {
    let mut sc = scenario("ring.toml");
    sc.protocol.sleepy_listens = Some(true);
    for seed in 1..=3 {
        let mut sc = sc.clone();
        sc.seed = seed;
        let mut sim = Sim::new(&sc).expect("builds");
        sim.run();
        let s = sim.summary();
        let settled = &s.app.phases[1];
        assert_eq!(settled.phase, "settled");
        assert_eq!(settled.unreachable, 0, "the ring is connected");
        assert!(settled.delivery_ratio >= 0.95, "seed {seed}: {}", s.table());
        assert_eq!((s.app.duplicates, s.app.misdelivered), (0, 0));
        accounted(&sim, &format!("ring seed {seed}"));
    }
}

/// The random mesh (`scenarios/mesh-burst.toml`, `mesh-spread.toml`):
/// every leaf sends across the mesh, all at once or each at its own time,
/// and in the spread run the middle relay restarts. Seed 5 leaves a relay
/// that nothing reaches; its messages count as unreachable and the rest
/// are delivered.
#[test]
fn mesh_routes_bursts_and_a_restart() {
    for file in ["mesh-burst.toml", "mesh-spread.toml"] {
        let sc = scenario(file);
        for seed in [1, 5] {
            let mut sc = sc.clone();
            sc.seed = seed;
            let mut sim = Sim::new(&sc).expect("builds");
            sim.run();
            let s = sim.summary();
            let settled = &s.app.phases[1];
            assert_eq!(settled.phase, "settled");
            assert!(
                settled.originated >= 75,
                "{file} seed {seed}: {}",
                s.table()
            );
            assert_eq!(settled.unreachable > 0, seed == 5, "{file} seed {seed}");
            assert!(
                settled.reachable_delivery_ratio >= 0.9,
                "{file} seed {seed}: {}",
                s.table()
            );
            assert_eq!((s.app.duplicates, s.app.misdelivered), (0, 0));
            accounted(&sim, &format!("{file} seed {seed}"));
        }
    }
}

/// The desk (`scenarios/desk.toml`): four relays with one position, so
/// each of A, B and C owns D's. A text for D is handed to D at once, by
/// its origin A or by whichever of A, B, C it reaches from F, not queued
/// for D's beat on its channel (spec "Owner",
/// `docs/addressed-2026-11-06.md`). The bound is the shortest heartbeat
/// interval: no text to D waits for a beat.
#[test]
fn on_the_desk_a_text_reaches_its_node_at_once() {
    let sc = scenario("desk.toml");
    let settle = sc.settle_s;
    let beat = bark_proto::Config::default()
        .numbers
        .heartbeat_min
        .as_micros() as f64
        / 1e6;
    // Every placement is one point, numbered in order.
    let d = sc
        .nodes
        .iter()
        .position(|p| matches!(p, Placement::Point { name: Some(n), .. } if n == "D"))
        .expect("D") as u32;
    for seed in 1..=3 {
        let mut sc = sc.clone();
        sc.seed = seed;
        let mut sim = Sim::new(&sc).expect("builds");
        sim.run();
        let to_d: Vec<_> = sim
            .message_rows()
            .into_iter()
            .filter(|r| r.dst == d && r.t_s >= settle && r.t_s + beat < sc.duration_s)
            .collect();
        assert!(to_d.len() >= 80, "seed {seed}: {} texts to D", to_d.len());
        for r in &to_d {
            assert_eq!(r.fate, Fate::Delivered, "seed {seed}: text {}", r.tag);
            let l = r.latency_s.expect("delivered");
            assert!(l < beat, "seed {seed}: text {} took {l} s", r.tag);
        }
        accounted(&sim, &format!("desk seed {seed}"));
    }
}

/// The bench line of bring-up step 4 (`scenarios/line.toml`,
/// `docs/bringup-2026-11-06.md`): three relays on one desk, A and C deaf
/// to each other. Settled, every text between A and C goes through B, two
/// hand-overs, in under a second. With C off, B demotes it on the first
/// text within the bound of a message held on one neighbour, 14.2 s (spec
/// "Bounds"), and returns each text to A, which gives it back to its
/// application, no way; with B off too, A demotes B within the same bound
/// and gives its texts back for no neighbour, as no node took them. Its
/// application offers each again when A is ready, which B's doubling ban
/// paces, and the texts due meanwhile are skipped
/// (spec "Neighbour table", "Return to parent").
#[test]
fn on_the_bench_line_a_text_goes_through_the_middle() {
    for seed in 1..=5 {
        let mut sc = scenario("line.toml");
        sc.seed = seed;
        bench_line(&sc);
    }
}

fn bench_line(sc: &Scenario) {
    let seed = sc.seed;
    let (a, b, c) = (0u32, 1u32, 2u32);
    let at = |s: u64| bark_proto::Instant::ZERO + bark_proto::Duration::from_secs(s);
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("line-{seed}.trace"));
    let mut sim = Sim::new(sc).expect("builds");
    sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
    sim.run_until(at(1100));
    let ids = |n: u32| -> Vec<_> { sim.relay(n).neighbours().map(|x| x.id).collect() };
    assert_eq!(ids(a), [sim.relay(b).id()], "A hears B alone");
    assert_eq!(ids(c), [sim.relay(b).id()], "C hears B alone");
    assert_eq!(ids(b).len(), 2, "B hears both");
    sim.run();
    let rows = sim.message_rows();
    let (c_off, b_off) = (1200.0, 1800.0);
    let settled: Vec<_> = rows
        .iter()
        .filter(|r| r.t_s >= sc.settle_s && r.t_s < c_off)
        .collect();
    assert_eq!(settled.len(), 27, "a text a minute each way, 13.5 minutes");
    for r in &settled {
        assert_eq!(r.fate, Fate::Delivered, "seed {seed}: text {}", r.tag);
        assert_eq!(r.hops, 2, "seed {seed}: text {} went through B", r.tag);
        // Each hand-over approaches the destination, or is to it.
        assert_eq!(r.at_dst, Some((2, 0)), "seed {seed}: text {}", r.tag);
        let l = r.latency_s.expect("delivered");
        assert!(l < 1.0, "seed {seed}: text {} took {l} s", r.tag);
    }
    let a_no_way = Fate::GivenBack {
        node: a,
        why: Why::NoWay,
    };
    let trace = std::fs::read_to_string(&file).unwrap();
    let time = |line: &str| -> f64 { line.split(' ').next().unwrap().parse().unwrap() };
    let first = |what: &str, from: f64| -> f64 {
        trace
            .lines()
            .filter(|l| l.contains(what) && time(l) >= from)
            .map(time)
            .next()
            .unwrap_or_else(|| panic!("no {what:?} after {from} s"))
    };
    let bound = 14.2;
    for (off, demoter, demoted) in [
        (c_off, "relay 1 (B)", "relay 2 (C)"),
        (b_off, "relay 0 (A)", "relay 1 (B)"),
    ] {
        let demotion = first(&format!("{demoter}: demoted {demoted}"), off);
        assert!(
            demotion - off < bound,
            "{demoted} demoted {} s after it went",
            demotion - off
        );
    }
    // Before B's entry at A can expire: 390 s after its last heartbeat,
    // at most a heartbeat interval, 15 s, before it went.
    let off: Vec<_> = rows
        .iter()
        .filter(|r| r.src == a && r.t_s >= c_off && r.t_s < b_off + 330.0)
        .collect();
    let skipped =
        sim.skipped_since(bark_proto::Instant::ZERO + bark_proto::Duration::from_secs(1200));
    assert!(
        off.len() as u64 + skipped >= 16,
        "a text a minute from A for 15.5 minutes"
    );
    let a_no_neighbour = Fate::GivenBack {
        node: a,
        why: Why::NoNeighbour,
    };
    for r in &off {
        let returned = format!("relay 1 (B): returned #{} to relay 0 (A)", r.tag);
        if r.t_s < b_off {
            assert_eq!(r.fate, a_no_way, "seed {seed}: text {}", r.tag);
            assert!(
                trace.contains(&returned),
                "seed {seed}: text {} returned by B while C is off and B on",
                r.tag
            );
        } else {
            assert!(
                [a_no_neighbour, Fate::InFlight].contains(&r.fate),
                "seed {seed}: text {}: {:?}",
                r.tag,
                r.fate
            );
        }
    }
    accounted(&sim, &format!("line seed {seed}"));
}

/// A restarted relay keeps its position, loses its neighbours and boots
/// again, on the home channel it stored (spec "Channel at boot";
/// node.md "Implementation notes"), and its neighbours are heard again within its
/// first rotation (spec "Heartbeat").
#[test]
fn a_restarted_relay_boots_again_with_its_identity() {
    use bark_proto::{Duration, Instant};
    let sc = Scenario::new("restart", 1, 1200.0)
        .point("A", RoleSpec::Relay, 0.0, 0.0)
        .point("B", RoleSpec::Relay, 400.0, 0.0)
        .link("A", "B", -100.0);
    let mut sim = Sim::new(&sc).unwrap();
    let c = bark_proto::Config::default();
    let settled = Instant::ZERO
        + c.numbers.boot_listen
        + c.numbers
            .heartbeat_max
            .mul(bark_proto::radio::CHANNELS.into());
    sim.run_until(settled);
    let position = sim.relay(0).config().node.position;
    assert!(!sim.relay(0).booting());
    assert_eq!(sim.relay(0).neighbours().count(), 1);
    let home = sim.relay(0).home();
    sim.restart(0);
    assert!(sim.relay(0).booting());
    assert_eq!(sim.relay(0).home(), home);
    assert_eq!(sim.relay(0).neighbours().count(), 0);
    assert_eq!(sim.relay(0).config().node.position, position);
    sim.run_until(
        settled
            + c.numbers.boot_listen
            + c.numbers
                .heartbeat_max
                .mul(bark_proto::radio::CHANNELS.into())
            + Duration::from_secs(1),
    );
    assert!(!sim.relay(0).booting());
    assert_eq!(sim.relay(0).neighbours().count(), 1);
    assert_eq!(sim.resting(0), Some(home));
}

/// Staggered switch-on: each node comes on within its kind's window and
/// is deaf and silent until then, and the run settles the settle time
/// after the last switch-on.
#[test]
fn nodes_switch_on_within_their_windows() {
    use bark_proto::Instant;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scenarios/s2-block.toml");
    let mut sc = Scenario::load(&path).expect("S2 parses");
    sc.boot.relays_s = 300.0;
    sc.boot.sleepy_s = 900.0;
    sc.duration_s = 1200.0;
    assert_eq!(sc.settled_s(), sc.settle_s + 900.0);
    let mut sim = Sim::new(&sc).unwrap();
    let at = |s: f64| Instant::from_micros((s * 1e6) as u64);
    sim.run_until(at(150.0));
    let relays = sim.relays();
    let on = |sim: &Sim, from: u32, to: u32| {
        (from..to).filter(|&n| sim.switched_on(n).is_some()).count()
    };
    let n = sim.node_count() as u32;
    let (r, l) = (on(&sim, 0, relays), on(&sim, relays, n));
    assert!(r > 0 && r < relays as usize, "{r} relays on at 150 s");
    assert!(
        l > 0 && l < (n - relays) as usize / 2,
        "{l} sleepy nodes on at 150 s"
    );
    for k in 0..n {
        if sim.switched_on(k).is_none() {
            assert!(sim.resting(k).is_none(), "node {k} listens before it is on");
        }
    }
    sim.run_until(at(1200.0));
    for k in 0..n {
        let t = sim.switched_on(k).expect("all on by the end");
        let window = if k < relays { 300.0 } else { 900.0 };
        assert!(t <= at(window), "node {k} on at {t:?}");
    }
}

/// Every scenario that drifts its clocks drifts them as far as the core
/// allows (spec "Heartbeat"), so that a change to the bound reaches them.
#[test]
fn drifting_scenarios_take_the_cores_bound() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scenarios");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "toml") {
            let sc = Scenario::load(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            let drift = sc.clocks.drift_ppm;
            assert!(
                drift == 0.0 || drift == CLOCK_DRIFT_PPM as f64,
                "{path:?}: {drift} ppm"
            );
        }
    }
}

/// Clocks off by as much as the core allows (spec "Heartbeat"): a
/// sleeping node still wakes in time for every heartbeat of its anchor
/// (spec "Relay choice"), and never checks its anchor for want of one.
#[test]
fn drifting_clocks_keep_the_anchor_watch() {
    for seed in 1..=4 {
        let mut sc = Scenario::new("drift", seed, 3.0 * 3600.0)
            .point("R", RoleSpec::Relay, 0.0, 0.0)
            .point("L0", RoleSpec::Leaf, 50.0, 0.0)
            .point("L1", RoleSpec::Leaf, 100.0, 0.0)
            .point("L2", RoleSpec::Leaf, 150.0, 0.0)
            .link("R", "L0", -90.0)
            .link("R", "L1", -90.0)
            .link("R", "L2", -90.0);
        sc.clocks.drift_ppm = CLOCK_DRIFT_PPM as f64;
        sc.settle_s = 900.0;
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let s = &sim.metrics.sleep;
        assert!(
            s.watches[0] > 3 * 60,
            "seed {seed}: {} watches",
            s.watches[0]
        );
        assert_eq!(s.watches[1], 0, "seed {seed}: heartbeats missed");
        for (n, node) in sim.metrics.nodes.iter().enumerate().take(4).skip(1) {
            let checks = node.core.anchor_listens;
            assert_eq!(checks, 0, "seed {seed}: node {n} checked its anchor");
        }
    }
}

/// S2 with every sleepy node walking, stops of ten minutes: walkers walk
/// out of their anchor's reach, check it and change anchors
/// (spec "Relay choice"), and their texts still arrive or are accounted
/// for. A walker searches for a fix only at a new anchor, and that fix
/// is where it chose from (spec "Beats"), so no check follows a fix.
#[test]
fn walkers_check_and_change_their_anchor() {
    let mut sc = scenario("s2-block.toml");
    sc.movement.fraction = 1.0;
    sc.movement.stop_s = 600.0;
    sc.duration_s = 2.0 * 3600.0;
    let mut sim = Sim::new(&sc).expect("S2 builds");
    sim.run();
    let s = sim.summary();
    let z = s.sleep.as_ref().expect("sleepy nodes");
    assert!(z.m.walks[1] > 80, "{} walks", z.m.walks[1]);
    let checks: u64 = (sim.relays()..sim.node_count() as u32)
        .map(|n| sim.metrics.nodes[n as usize].core.anchor_listens)
        .sum();
    assert!(checks > 10, "{checks} anchor checks");
    assert_eq!(z.m.fix_listens, 0, "checks after a fix");
    assert!(
        z.m.anchor_changes > 20,
        "{} anchor changes",
        z.m.anchor_changes
    );
    let phase = &s.app.phases[1];
    assert!(phase.delivery_ratio >= 0.6, "{}", s.table());
    accounted(&sim, "S2 walking");
}

/// The strip (`scenarios/strip.toml`): three S4 domains side by side and a
/// centre with twice the people in the middle one. Only placed here; a
/// run takes three to four times an S4 run's memory.
#[test]
fn strip_places_three_domains_and_a_centre() {
    let sc = scenario("strip.toml");
    let n = sc.placed().expect("places");
    let relays = n
        .iter()
        .filter(|p| p.role == RoleSpec::Relay && !p.home_node)
        .count();
    assert_eq!(relays, 3 * 664);
    // One home node for every three of the 70 % homed people.
    let people = n.iter().filter(|p| p.person).count() as f64;
    let homes = n.iter().filter(|p| p.home_node).count() as f64;
    assert_eq!(homes, (0.7 * people / 3.0).ceil());
    let centre = |p: &&&bark_sim::scenario::PlacedNode| {
        (6637.25..9237.25).contains(&p.xy.x) && (1345.75..3945.75).contains(&p.xy.y)
    };
    let leaves: Vec<_> = n.iter().filter(|p| p.role == RoleSpec::Leaf).collect();
    assert_eq!(leaves.len(), 3 * 20_000 + 4829);
    let inside = leaves.iter().filter(centre).count() as f64;
    // Twice the density over 6.76 km²: about 9 657, give or take its root.
    assert!((inside - 9657.0).abs() < 300.0, "{inside} in the centre");
    assert_eq!(sc.settled_s(), 2700.0);
}

/// The district (`scenarios/district.toml`) is the city of
/// `dense-power.toml` cut to a tenth of its area and switched on at once:
/// everything else, the densities among it, stays the city's.
#[test]
fn district_is_a_tenth_of_the_city() {
    let district = scenario("district.toml");
    let mut city = scenario("dense-power.toml");
    // A tenth of the city's 28 km² square.
    let side = 5291.5 / 10f64.sqrt();
    for p in &mut city.nodes {
        if let Placement::Density {
            width_m, height_m, ..
        } = p
        {
            *width_m = (side * 10.0).round() / 10.0;
            *height_m = *width_m;
        }
    }
    city.name = district.name.clone();
    city.duration_s = district.duration_s;
    city.boot = district.boot;
    assert_eq!(district, city);
    assert_eq!(district.settled_s(), 900.0);
    let n = district.placed().expect("places");
    let people = n.iter().filter(|p| p.person).count();
    // 67 relays placed as such, and 140 home nodes: one for every three of
    // the 1 400 homed people, less the 327 people's relays expected to
    // stay fixed.
    assert_eq!((n.len() - people, people), (67 + 140, 2000));
}

/// S2 with a third of the sleepy nodes walking, on battery while they
/// walk and on USB at their stops, and a third of the others switching
/// at random (`[power]`): with no battery levels fixed nodes relay on,
/// carried ones turn sleepy as they leave the charger, and both relay at
/// once on it; some power comes back while a node relays on battery, what
/// a node held when it left goes on, and texts still arrive or are
/// accounted for.
#[test]
fn nodes_switch_with_their_power() {
    let mut sc = scenario("s2-block.toml");
    sc.movement.fraction = 0.3;
    sc.movement.stop_s = 900.0;
    sc.power.walkers = true;
    sc.power.fraction = 0.3;
    sc.power.usb_s = 900.0;
    sc.power.battery_s = 600.0;
    sc.duration_s = 2.0 * 3600.0;
    let mut sim = Sim::new(&sc).expect("S2 builds");
    sim.run();
    let s = sim.summary();
    let p = s.research.power.as_ref().expect("nodes switch");
    let to_sleepy = p.turns.iter().filter(|t| t.2).count();
    let to_relay = p.turns.len() - to_sleepy;
    assert!(p.switchers.len() > 30, "{} switch", p.switchers.len());
    assert!(to_sleepy > 20 && to_relay > 20, "{to_sleepy} / {to_relay}");
    assert!(p.back[0] > 5, "{:?} back on battery", p.back);
    assert!(p.carried > 10, "{} carried on battery", p.carried);
    // What a node held when it left goes on, never dropped there (spec
    // "Sleepy nodes").
    assert_eq!(
        p.held[4], 0,
        "{:?} dropped by the node that held them",
        p.held
    );
    let phase = &s.app.phases[1];
    assert!(phase.delivery_ratio >= 0.6, "{}", s.table());
    accounted(&sim, "S2 switching");
}

/// The battery series' last row, by column name.
fn battery_last(sim: &Sim) -> std::collections::HashMap<String, f64> {
    let csv = sim.battery_csv().expect("batteries");
    let mut lines = csv.lines();
    let head: Vec<&str> = lines.next().expect("header").split(',').collect();
    let last = lines.last().expect("a row");
    head.iter()
        .zip(last.split(','))
        .map(|(h, v)| (h.to_string(), v.parse().unwrap_or(f64::NAN)))
        .collect()
}

/// The grid goes down for two hours: the relays, full, relay through it;
/// relays whose battery is low turn sleepy within it.
#[test]
fn relays_on_battery_in_an_outage() {
    let outage = |charge: f64| {
        let mut sc = scenario("s2-block.toml");
        let from = sc.settled_s();
        sc.protocol.gps_after_power_ms = Some(600_000);
        sc.battery.on = true;
        sc.battery.charge_on_usb = [charge, charge];
        // A board that draws a GPS's current besides the radio, to reach
        // the low level within the run (L76K: 29 mA tracking).
        sc.battery.relay_ua = 29_000.0;
        sc.battery.outages = vec![[from, from + 7200.0]];
        sc.duration_s = from + 3600.0;
        let mut sim = Sim::new(&sc).expect("S2 builds");
        sim.run();
        accounted(&sim, "S2 grid down");
        battery_last(&sim)
    };
    let full = outage(1.0);
    assert_eq!(full["usb"], 0.0);
    assert_eq!(full["to_sleepy"], 0.0, "{full:?}");
    assert!(full["relays_on_battery"] >= 10.0, "{full:?}");
    // 2 % above the low level: 17 mAh, 35 minutes at 29 mA.
    let low = outage(0.22);
    assert!(low["to_sleepy"] >= 10.0, "{low:?}");
    assert!(low["relay_charge_min"] > 0.15, "{low:?}");
}

/// The runs of nodes rebooting into a new image at the design rate are
/// their baselines with the installs added and run longer, and nothing
/// else (`docs/three-removals-2026-12-13.md`).
#[test]
fn the_install_runs_at_the_design_rate_are_their_baselines_with_installs() {
    for (base, install) in [
        ("district.toml", "district-install.toml"),
        ("ring.toml", "ring-install.toml"),
    ] {
        let base = scenario(base);
        let mut install = scenario(install);
        assert!(install.install.is_some());
        install.install = None;
        install.name = base.name.clone();
        install.duration_s = base.duration_s;
        assert_eq!(base, install);
    }
}

/// The run of nodes rebooting into a new image at 64 times the rate is
/// the district at that rate with the installs added, and nothing else
/// (`docs/update-under-load-2026-11-10.md`).
#[test]
fn the_install_run_is_its_baseline_with_installs() {
    let base = scenario("district-x64.toml");
    let mut install = scenario("district-x64-install.toml");
    assert!(install.install.is_some());
    install.install = None;
    install.name = base.name.clone();
    assert_eq!(base, install);
    let mut district = scenario("district.toml");
    district.name = base.name.clone();
    district.duration_s = base.duration_s;
    let rate = |sc: &Scenario| match sc.traffic[..] {
        [TrafficSpec::Contacts {
            per_person_per_hour,
            ..
        }] => per_person_per_hour,
        _ => panic!("one contacts flow"),
    };
    // 64 times 23 texts a day, to the file's six decimals.
    assert!((rate(&base) - 64.0 * 23.0 / 24.0).abs() < 1e-6);
    if let TrafficSpec::Contacts {
        per_person_per_hour,
        ..
    } = &mut district.traffic[0]
    {
        *per_person_per_hour = rate(&base);
    }
    assert_eq!(base, district);
}

/// Every node of a mesh reboots into a new image over its settled half
/// hour (spec "Updates over the mesh", the install): each closes, with no
/// phone or mailbox to wait for, and reboots within the radio's wait of
/// its close, comes back after the swap and the clock chip's reading with
/// its relays and records, and what it kept, if anything, is put back,
/// none of it lost.
#[test]
fn nodes_reboot_into_a_staged_image_within_the_radio_s_wait() {
    for seed in 1..=4 {
        let mut sc = scenario("mesh-spread.toml");
        sc.seed = seed;
        sc.install = Some(bark_sim::scenario::Installs {
            from_s: Some(600.0),
            over_s: 1500.0,
            share: 1.0,
            ..Default::default()
        });
        let mut sim = Sim::new(&sc).expect("builds");
        sim.run();
        let rows = sim.install_rows();
        assert_eq!(rows.len(), 50, "every node stages its image");
        let swap = bark_proto::Duration::from_micros(bark_sim::install::SWAP_US);
        for r in rows {
            let rebooted = r.rebooted.expect("rebooted");
            // No phone or mailbox to wait for: from the close, the radio's
            // wait at most.
            let closed = r.closing_from.expect("closed");
            assert!(
                rebooted.since(closed) <= bark_sim::install::RADIO_WAIT,
                "{r:?}"
            );
            // Back after the swap and the clock chip's reading.
            let back = r.back.expect("back").since(rebooted + swap);
            assert!(
                back.as_micros() <= bark_sim::install::READING_MOST_US,
                "{r:?}"
            );
            // What was kept comes back, but what expired in the swap.
            assert!(r.tables[2] <= r.tables[0] && r.tables[3] <= r.tables[1]);
        }
        let back = |k: usize| {
            rows.iter()
                .filter(|r| r.relay)
                .map(|r| r.tables[k])
                .sum::<usize>()
        };
        // A relay hears its neighbours all the time, so most of its table
        // outlasts the swap; a sleepy node's entries are older.
        assert!(back(2) * 4 >= back(0) * 3, "{} of {}", back(2), back(0));
        let [_, dropped, lost, _, unaccounted] = sim.kept_fates();
        assert_eq!((dropped, lost, unaccounted), (0, 0, 0), "seed {seed}");
        // A relay's kept slot is never early nor off its channel.
        let [kept, early, _, off] = sim.first_slots_kept();
        assert!(kept > 0, "seed {seed}");
        assert_eq!((early, off), (0, 0), "seed {seed}");
        accounted(&sim, "mesh-spread installing");
    }
}

/// A relay that holds an image of a version far above any release whose
/// table proves nothing, from the start to an hour into a release given
/// eight hours in, and streams its table to those that seek it: the nodes
/// that hear it seek that image a lease at a time, take its table's pieces
/// and fail its check, begin no store with it, and no other node is
/// offered it; the release still comes to every node (spec "Updates over
/// the mesh").
#[test]
fn a_forged_section_holds_no_node_and_spreads_no_further() {
    a_forged_section(1);
}

/// As above at seed 10, where a relay's one holder in reach stood back
/// for a nearer one that did not hear it.
#[test]
fn a_forged_section_holds_no_node_and_spreads_no_further_at_seed_10() {
    a_forged_section(10);
}

fn a_forged_section(seed: u64) {
    let config = bark_proto::Config::default();
    // The longest lease, a sleepy node's: two beat periods and a
    // heartbeat's lateness.
    let lease = bark_proto::tables::heard::beat_period(config.numbers.delivery_ttl).mul(2)
        + bark_proto::node::heartbeat_lag(&config);
    let release = bark_proto::Duration::from_secs(8 * 3600);
    let mut sc = scenario("mesh-spread.toml");
    sc.seed = seed;
    sc.duration_s = (release + bark_proto::Duration::from_secs(8 * 3600)).as_micros() as f64 / 1e6;
    sc.update = Some(bark_sim::scenario::UpdateSpec {
        at_s: Some(release.as_micros() as f64 / 1e6),
        // The table and three blocks, the last short.
        image_bytes: 40_000,
        forger: Some("R5".into()),
        forged_until_s: Some(release.as_micros() as f64 / 1e6 + 3600.0),
        ..Default::default()
    });
    let mut sim = Sim::new(&sc).expect("builds");
    sim.run();
    let u = sim.update().expect("an update");
    let end = bark_proto::Instant::ZERO
        + bark_proto::Duration::from_micros(sc.duration_s as u64 * 1_000_000);
    let (longest, _) = u.forged_seeking(end);
    let lacking: Vec<usize> = (0..u.holds_at.len())
        .filter(|&i| u.holds_at[i].is_none())
        .collect();
    println!(
        "heard the forger {:?}, offered its image {:?}, seeks of it {}, its table's pieces stored {}, checks failed {}, gathers {}, longest {longest:?}, in all {:?}, by holders of a release {:?}, without the release {lacking:?}",
        u.forged_heard,
        u.forged_offered,
        u.forged_seeks,
        u.forged_pieces,
        u.forged_failed,
        u.forged_gathers,
        u.forged_total,
        u.hidden_total
    );
    assert!(!u.forged_offered.is_empty(), "nobody took the forged image");
    assert!(u.forged_offered.is_subset(&u.forged_heard), "it spread");
    assert!(u.forged_seeks > 0, "nobody sought it");
    assert!(u.forged_failed > 0, "no table of it was checked");
    // A failed check ends its seek: one check a seek at most.
    assert!(
        u.forged_failed <= u.forged_seeks as u64,
        "{} checks failed in {} seeks",
        u.forged_failed,
        u.forged_seeks
    );
    assert_eq!(u.forged_gathers, 0, "a store began with its table");
    // On a node's own clock, which runs within 100 ppm of the shared rate.
    assert!(
        longest <= lease.mul(10_001).div(10_000),
        "{longest:?} over {lease:?}"
    );
    assert!(lacking.is_empty(), "nodes without the release: {lacking:?}");
}

/// One release, given to the relay nearest the middle, which restarts
/// at 1 500 s and keeps it, as its flash does: every node comes to hold it
/// (spec "Updates over the mesh").
#[test]
fn a_release_reaches_every_node() {
    a_release(1);
}

/// As above at seed 10, where a relay's one holder in reach stood back
/// for a nearer one that did not hear it.
#[test]
fn a_release_reaches_every_node_at_seed_10() {
    a_release(10);
}

fn a_release(seed: u64) {
    let mut sc = scenario("mesh-spread.toml");
    sc.seed = seed;
    sc.duration_s = 12.0 * 3600.0;
    sc.update = Some(bark_sim::scenario::UpdateSpec {
        image_bytes: 40_000,
        ..Default::default()
    });
    let mut sim = Sim::new(&sc).expect("builds");
    sim.run();
    let u = sim.update().expect("an update");
    let lacking: Vec<usize> = (0..u.holds_at.len())
        .filter(|&i| u.holds_at[i].is_none())
        .collect();
    let last = u.holds_at.iter().flatten().max().map(|t| t.since(u.at));
    println!("the last node held it {last:?} after it was given; without it: {lacking:?}");
    assert!(lacking.is_empty(), "nodes without the release: {lacking:?}");
}

/// Two releases in a row, the second given while nodes still gather the
/// first: every node comes to hold the second
/// (spec "Updates over the mesh").
#[test]
fn a_release_that_follows_another_reaches_every_node() {
    a_release_follows_another(1);
}

/// As above at seed 5, where a relay at a corner heard a sleepy node's
/// section name the first release, which no neighbour then streamed, left
/// its unfed gather of the second for it, and held the second off.
#[test]
fn a_release_that_follows_another_reaches_every_node_at_seed_5() {
    a_release_follows_another(5);
}

/// As above at seed 10, where a relay's one holder in reach stood back
/// for a nearer one that did not hear it, and its other holder was too
/// weakly linked to feed it.
#[test]
fn a_release_that_follows_another_reaches_every_node_at_seed_10() {
    a_release_follows_another(10);
}

fn a_release_follows_another(seed: u64) {
    let mut sc = scenario("mesh-spread.toml");
    sc.seed = seed;
    sc.duration_s = 12.0 * 3600.0;
    sc.update = Some(bark_sim::scenario::UpdateSpec {
        image_bytes: 40_000,
        next_at_s: Some(3600.0),
        ..Default::default()
    });
    let mut sim = Sim::new(&sc).expect("builds");
    sim.run();
    let u = sim.update().expect("an update");
    let s = |t: &Option<bark_proto::Instant>| t.map(|t| t.as_micros() / 1_000_000);
    let first: Vec<_> = u.holds_at.iter().map(s).collect();
    let next: Vec<_> = u.next_holds_at.iter().map(s).collect();
    let lacking: Vec<usize> = (0..next.len()).filter(|&i| next[i].is_none()).collect();
    println!(
        "the first release held by {} nodes, the second by {}, the last at {:?} s; without it: {lacking:?}",
        first.iter().flatten().count(),
        next.iter().flatten().count(),
        next.iter().flatten().max(),
    );
    assert!(
        lacking.is_empty(),
        "nodes without the second release: {lacking:?}"
    );
}

/// A trace of `sc` run whole, by its lines.
fn traced(sc: &Scenario, name: &str) -> Vec<(f64, String)> {
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.trace"));
    let mut sim = Sim::new(sc).expect("builds");
    sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
    sim.run();
    drop(sim);
    std::fs::read_to_string(&file)
        .unwrap()
        .lines()
        .map(|l| {
            let (t, rest) = l.split_once(' ').unwrap();
            (t.parse().unwrap(), rest.to_string())
        })
        .collect()
}

/// The twin of the bench's give-back (`scenarios/bench/d244-give-back.toml`):
/// a node switched off by `remove` and on again by `start` boots from what
/// it stored and takes a text, as a board back from its bootloader does.
#[test]
fn a_node_removed_and_started_again_takes_a_text() {
    for seed in 1..=3 {
        let mut sc = scenario("bench/d244-give-back.toml");
        sc.seed = seed;
        let tr = traced(&sc, &format!("d244-{seed}"));
        let after = |from: f64, what: &str| {
            tr.iter()
                .find(|(t, l)| *t >= from && l.contains(what))
                .map(|(t, _)| t - from)
        };
        let no_way = after(240.0, "(A): app given back #0 NoWay").expect("no way");
        assert!(no_way < 30.0, "seed {seed}: {no_way} s");
        let alone = after(310.0, "(A): app given back #1 NoNeighbour").expect("alone");
        assert!(alone < 100.0, "seed {seed}: {alone} s");
        assert!(
            after(419.0, "(B): app boot").is_some(),
            "seed {seed}: B boots"
        );
        let back = after(520.0, "(B): app message #2").expect("back");
        assert!(back < 30.0, "seed {seed}: {back} s");
    }
}

/// The twin of the bench's move (`scenarios/bench/d267-move.toml`): with
/// every reading of its home loud, a relay moves off it.
#[test]
fn a_relay_whose_home_reads_loud_moves() {
    let sc = scenario("bench/d267-move.toml");
    let tr = traced(&sc, "d267");
    let home = |l: &str| -> Option<u32> {
        let rest = l.split("(A): store Stored { home: Channel(").nth(1)?;
        rest.split(')').next()?.parse().ok()
    };
    let before = tr
        .iter()
        .rev()
        .filter(|(t, _)| *t < 241.0)
        .find_map(|(_, l)| home(l))
        .expect("a home");
    let moved = tr
        .iter()
        .filter(|(t, _)| *t >= 241.0)
        .find(|(_, l)| home(l).is_some_and(|h| h != before));
    let (t, _) = moved.expect("moved");
    assert!(*t - 241.0 < 1060.0, "moved {} s after", t - 241.0);
}

/// The twin of the bench's S2 (`scenarios/bench/s2-silenced.toml`): the
/// relay silenced at 5 410 s is the one S held as its anchor then, and the
/// same relay comes back at 6 000 s; S, above the release, runs a version
/// above it and gathers nothing, while A and C install it.
#[test]
fn the_anchor_named_by_its_sleepy_node_is_silenced_and_back() {
    let sc = scenario("bench/s2-silenced.toml");
    let at = |s: u64| bark_proto::Instant::ZERO + bark_proto::Duration::from_secs(s);
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("s2.trace");
    let mut sim = Sim::new(&sc).expect("builds");
    sim.trace_to(Box::new(std::fs::File::create(&file).unwrap()));
    // Relays first, in file order: A, B, C; then S.
    let s = 3;
    let next = sim.update().expect("an update").next.version;
    assert!(sim.relay(s).config().node.version > next);
    sim.run_until(at(5409));
    let anchor = sim.relay(s).anchor().expect("S has an anchor").id;
    let a = (0..3)
        .find(|&r| sim.relay(r).id() == anchor)
        .expect("a relay");
    sim.run_until(at(5411));
    for r in 0..3 {
        assert_eq!(
            sim.switched_on(r).is_none(),
            r == a,
            "relay {r}, anchor {a}"
        );
    }
    sim.run_until(at(6001));
    assert!(sim.switched_on(a).is_some(), "the anchor is back");
    sim.run();
    drop(sim);
    let trace = std::fs::read_to_string(&file).unwrap();
    let installs = |n: &str| trace.contains(&format!("({n}): rebooting into the staged image"));
    assert!(installs("A") && installs("C"), "A and C install");
    assert!(!trace.contains("(S): seek image"), "S takes no image");
}

/// A sleepy node's texts set the notify bit (spec "Notices"): each delivered one brings
/// its sender an arrived notice, in its window at its anchor, and none of
/// the protocol's rules on notices is broken.
#[test]
fn a_sleepy_sender_is_told_its_texts_arrived() {
    let mut sc = Scenario::new("notices", 1, 3600.0)
        .point("A", RoleSpec::Relay, 0.0, 0.0)
        .point("LA", RoleSpec::Leaf, 50.0, 0.0)
        .point("B", RoleSpec::Relay, 400.0, 0.0)
        .link("A", "LA", -80.0)
        .link("A", "B", -80.0);
    sc.settle_s = 390.0;
    sc.traffic.push(TrafficSpec::Periodic {
        from: "LA".into(),
        to: "B".into(),
        interval_s: 120.0,
        start_s: Some(600.0),
        payload_bytes: 40,
    });
    let mut sim = Sim::new(&sc).expect("builds");
    sim.run();
    let s = sim.summary();
    let n = s.app.notices.as_ref().expect("texts set the notify bit");
    assert!(n.delivered >= 10, "{}", s.table());
    assert_eq!(n.arrived_told, n.delivered, "{}", s.table());
    assert_eq!(
        n.passed[0], n.at_origin[0],
        "each passed once, to the sender"
    );
    assert!(n.arrived_delay_s[2].is_some_and(|d| d <= 600.0), "{n:?}");
    assert_eq!((n.not_there_told, n.not_there_delivered), (0, 0));
    assert_eq!(
        (n.arrived_undelivered, n.told_again, n.out_of_order),
        (0, 0, 0)
    );
    assert!(n.frames >= n.at_origin[0] && n.acks >= n.at_origin[0]);
    assert!(n.airtime_share > 0.0);
}

/// A relay's texts to a sleepy node away for good: its anchor drops each
/// it holds at the delivery TTL, and the sender is told it was not there
/// (spec "Delivery queue", "Notices").
#[test]
fn a_sender_is_told_a_text_was_not_there() {
    let mut sc = Scenario::new("not-there", 1, 3600.0)
        .point("A", RoleSpec::Relay, 0.0, 0.0)
        .point("B", RoleSpec::Relay, 400.0, 0.0)
        .point("LB", RoleSpec::Leaf, 450.0, 0.0)
        .link("A", "B", -80.0)
        .link("B", "LB", -80.0);
    sc.settle_s = 390.0;
    // Away from just after the settle time to past the end.
    sc.absent = bark_sim::scenario::Absent {
        share: 1.0,
        within_s: 1.0,
        for_s: [10_000.0, 10_000.0],
    };
    sc.traffic.push(TrafficSpec::Periodic {
        from: "A".into(),
        to: "LB".into(),
        interval_s: 300.0,
        start_s: Some(900.0),
        payload_bytes: 40,
    });
    let mut sim = Sim::new(&sc).expect("builds");
    sim.run();
    let s = sim.summary();
    let n = s.app.notices.as_ref().expect("texts set the notify bit");
    assert_eq!(s.app.delivered, 0, "{}", s.table());
    // Each dropped at the TTL is told; one sent once the node has gone
    // from its anchor's table comes back to the sender as no way.
    assert!(n.not_there_told >= 3, "{}", s.table());
    assert_eq!(
        n.not_there_told,
        s.app.lost_dropped.queue_expired,
        "{}",
        s.table()
    );
    assert!(
        n.not_there_delay_s[1].is_some_and(|d| (600.0..700.0).contains(&d)),
        "{n:?}"
    );
    assert_eq!(
        (n.at_origin[0], n.arrived_undelivered, n.out_of_order),
        (0, 0, 0)
    );
}
