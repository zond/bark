//! Radio-model tests, driven by scripted driver-level actions so they hold
//! whatever the protocol cores do. Sleepy nodes (placed as leaves) are
//! used throughout, booted as by a reboot of their own, which sends no
//! burst, and kept in a first rotation of a day: there a sleepy node that
//! hears no relay never transmits, and with the sweep slowed to one
//! reading a day it does not leave its channel either.

use bark_proto::radio::{time_on_air, MIN_PREAMBLE_SYMBOLS, SYMBOL_TIME};
use bark_proto::Instant;
use bark_sim::metrics::RxCounts;
use bark_sim::phy::{RadioParams, Reception};
use bark_sim::scenario::{RoleSpec::Leaf, ScriptAction};
use bark_sim::script::ScriptResult;
use bark_sim::{Scenario, Sim};

/// Two transmitters T1 (node 0) and T2 (node 1) heard by receiver R (node
/// 2) at the given powers; R listens on channel 3 from t = 0. T1 and T2 do
/// not hear each other. Threshold reception, so that single packets have
/// exact outcomes; the error curve has its own tests below.
fn trio(t1_dbm: f64, t2_dbm: f64) -> Scenario {
    let mut sc = curve_trio(t1_dbm, t2_dbm);
    sc.radio.reception = Reception::Threshold;
    sc
}

/// [`trio`] with the error curve.
fn curve_trio(t1_dbm: f64, t2_dbm: f64) -> Scenario {
    let mut sc = Scenario::new("trio", 1, 2.0)
        .point("T1", Leaf, 0.0, 0.0)
        .point("T2", Leaf, 10.0, 0.0)
        .point("R", Leaf, 5.0, 0.0)
        .link("T1", "R", t1_dbm)
        .link("T2", "R", t2_dbm)
        .script(0.0, "R", ScriptAction::Listen, Some(3));
    sc.protocol.sweep_interval_ms = Some(13 * DAY_MS);
    sc.protocol.boot_listen_ms = Some(DAY_MS);
    sc.protocol.own_reboot = Some(true);
    sc
}

/// Longer than any test here: the sweep takes one reading at start and the
/// next a day later, and the first rotation ends then.
const DAY_MS: u64 = 86_400_000;

fn run(sc: &Scenario) -> Sim {
    let mut sim = Sim::new(sc).expect("scenario builds");
    sim.run();
    sim
}

fn rx(sim: &Sim, node: usize) -> RxCounts {
    let r = sim.metrics.nodes[node].rx;
    assert_eq!(
        r.candidates,
        r.decided(),
        "every candidate reception has exactly one outcome: {r:?}"
    );
    r
}

#[test]
fn single_packet_airtime_matches_datasheet_formula() {
    for (len, preamble) in [(8u8, 12u16), (40, 12), (255, 12), (100, 2000), (0, 12)] {
        let sc = trio(-100.0, -100.0).script_tx(1.0, "T1", 3, len, preamble);
        let sim = run(&sc);
        // SX1261/2 datasheet §6.1.4, SF5, explicit header, CRC on, CR 4/5:
        // preamble + 6.25 + 8 + ceil(max(8·len + 16 − 20 + 8, 0) / 20) · 5 symbols.
        let bits = (8 * len as i64 + 4).max(0);
        let quarter_symbols = 4 * preamble as u64 + 25 + 32 + 4 * ((bits + 19) / 20 * 5) as u64;
        let expect_us = quarter_symbols * 256 / 4;
        assert_eq!(time_on_air(len, preamble).as_micros(), expect_us);
        let m = &sim.metrics.nodes[0];
        assert_eq!(
            (m.tx_frames, m.airtime_us),
            (1, expect_us),
            "len {len}, preamble {preamble}"
        );
        // The excursion: RX→TX plus a synthesiser hop (T1 was not listening
        // on channel 3), airtime, STBY_RC→RX.
        let p = RadioParams::default();
        let done = 1_000_000 + p.rx_to_tx_us + p.synth_hop_us + expect_us + p.stby_to_rx_us;
        assert_eq!(
            sim.script_log(),
            vec![ScriptResult::TxDone {
                node: 0,
                at: Instant::from_micros(done)
            }]
        );
        assert_eq!(rx(&sim, 2).delivered, 1);
    }
}

#[test]
fn a_weaker_frame_in_the_preamble_is_harmless_at_exactly_the_level() {
    // T1 locks first; T2 arrives 0.5 ms later, inside T1's preamble but
    // weaker. Harmless from 3 dB down; above that the threshold rule
    // counts it against the 5 dB capture threshold.
    for (t2, t1_survives) in [(-103.0, true), (-102.9, false), (-110.0, true)] {
        let sc = trio(-100.0, t2)
            .script_tx(1.0, "T1", 3, 40, 12)
            .script_tx(1.0005, "T2", 3, 40, 12);
        let sim = run(&sc);
        let r = rx(&sim, 2);
        assert_eq!(r.candidates, 2);
        assert_eq!(r.lost_capture, 1, "T2 never gets the lock (T2 at {t2})");
        if t1_survives {
            assert_eq!((r.delivered, r.sinr_fail), (1, 0), "T2 at {t2}");
        } else {
            assert_eq!((r.delivered, r.sinr_fail), (0, 1), "T2 at {t2}");
            assert_eq!(r.sinr_fail_adjacent, 0);
        }
    }
}

#[test]
fn stronger_preamble_steals_the_lock_at_exactly_the_threshold() {
    // T1 is weaker and first; T2 arrives during T1's preamble.
    for (t2, steals) in [(-100.0, true), (-100.1, false)] {
        let sc = trio(-105.0, t2)
            .script_tx(1.0, "T1", 3, 40, 12)
            .script_tx(1.0005, "T2", 3, 40, 12);
        let sim = run(&sc);
        let r = rx(&sim, 2);
        if steals {
            // T1 lost to capture, T2 delivered: exactly 5 dB both ways.
            assert_eq!(
                (r.delivered, r.lost_capture, r.sinr_fail),
                (1, 1, 0),
                "T2 at {t2}"
            );
        } else {
            // T2 cannot steal; it is lost to capture and kills T1 (4.9 dB).
            assert_eq!(
                (r.delivered, r.lost_capture, r.sinr_fail),
                (0, 1, 1),
                "T2 at {t2}"
            );
        }
    }
    // After T1's preamble no steal is possible: T2 at +10 dB arriving 4 ms
    // later (preamble is 12 × 256 µs = 3.07 ms) is lost, and T1 with it.
    assert!(SYMBOL_TIME.mul(MIN_PREAMBLE_SYMBOLS as u64).as_micros() < 4000);
    let sc = trio(-105.0, -95.0)
        .script_tx(1.0, "T1", 3, 40, 12)
        .script_tx(1.004, "T2", 3, 40, 12);
    let r = rx(&run(&sc), 2);
    assert_eq!(
        (r.delivered, r.lost_capture, r.lost_to_later, r.sinr_fail),
        (0, 1, 1, 0)
    );
}

/// T1 at −100 dBm is locked and past its preamble when T2 arrives 4 ms
/// later at `t2`: the receiver's counts.
fn payload_overlap(sc: Scenario) -> RxCounts {
    let sc = sc
        .script_tx(1.0, "T1", 3, 40, 12)
        .script_tx(1.004, "T2", 3, 40, 12);
    rx(&run(&sc), 2)
}

#[test]
fn a_later_packet_breaks_the_held_one_unless_weaker_by_the_harmless_level() {
    // With the capture threshold at the harmless level, the threshold
    // rule passes what the harmless level spares, so only the harmless
    // level decides: exactly 3 dB weaker spares T1, 2.9 dB breaks it.
    for (t2, spared) in [(-103.0, true), (-102.9, false), (-100.0, false)] {
        let mut sc = trio(-100.0, t2);
        sc.radio.capture_db = sc.radio.harmless_below_db;
        let r = payload_overlap(sc);
        // T2 is never received, however it compares.
        assert_eq!(r.lost_capture, 1, "T2 at {t2}");
        let expect = if spared { (1, 0) } else { (0, 1) };
        assert_eq!((r.delivered, r.lost_to_later), expect, "T2 at {t2}");
        assert_eq!(r.sinr_fail, 0, "T2 at {t2}");
    }
    // At the defaults a packet between the two thresholds is harmless, so
    // the threshold rule does not count it either.
    let p = RadioParams::default();
    assert_eq!((p.capture_db, p.harmless_below_db), (5.0, 3.0));
    let r = payload_overlap(trio(-100.0, -104.0));
    assert_eq!((r.delivered, r.lost_to_later, r.sinr_fail), (1, 0, 0));
}

#[test]
fn a_harmless_frame_costs_the_held_one_nothing_over_a_long_overlap() {
    // The bench's two long frames: a 255-byte frame held, a 200-byte one
    // arriving 10 ms in and overlapping it for 130 ms, twenty times. On
    // the error curve, interference 3 dB down would lose nearly all of
    // them; harmless, it costs nothing, and 0.1 dB stronger breaks each.
    for (t2, spared) in [(-93.0, true), (-92.9, false)] {
        let mut sc = curve_trio(-90.0, t2);
        sc.duration_s = 12.0;
        for i in 0..20 {
            let t = 1.0 + i as f64 * 0.5;
            sc = sc
                .script_tx(t, "T1", 3, 255, MIN_PREAMBLE_SYMBOLS)
                .script_tx(t + 0.01, "T2", 3, 200, MIN_PREAMBLE_SYMBOLS);
        }
        let r = rx(&run(&sc), 2);
        assert_eq!(r.lost_capture, 20, "T2 at {t2}: {r:?}");
        let expect = if spared { (20, 0) } else { (0, 20) };
        assert_eq!((r.delivered, r.lost_to_later), expect, "T2 at {t2}");
        assert_eq!((r.sinr_fail, r.below_sensitivity), (0, 0), "T2 at {t2}");
    }
}

#[test]
fn the_harmless_level_reads_from_the_scenario() {
    // At 6 dB, a T2 5.5 dB weaker passes the 5 dB threshold rule but
    // breaks T1 all the same.
    let mut sc = trio(-100.0, -105.5);
    sc.radio.harmless_below_db = 6.0;
    let r = payload_overlap(sc);
    assert_eq!((r.delivered, r.lost_to_later, r.sinr_fail), (0, 1, 0));
}

#[test]
fn receiver_mid_excursion_misses_packet_and_says_why() {
    let p = RadioParams::default();
    // R's excursion starts at 1.0 s. T1 is scripted at `tx_at`; its signal
    // reaches the air rx_to_tx + hop later.
    let lead = (p.rx_to_tx_us + p.synth_hop_us) as f64 / 1e6;
    let cases: [(ScriptAction, f64, &str); 5] = [
        // 40 µs into a listen-before-talk: still preparing.
        (ScriptAction::Lbt, 1.0 + 40e-6 - lead, "retune"),
        // 1 ms into it, past its preparation: the CAD sampling.
        (ScriptAction::Lbt, 1.001 - lead, "cad"),
        // 200 µs into an off-channel RSSI: dwelling.
        (
            ScriptAction::Rssi,
            1.0 + (p.retune().as_micros() as f64 + 200.0) * 1e-6 - lead,
            "rssi",
        ),
        // 50 µs into R's own transmission: turnaround.
        (ScriptAction::Transmit, 1.0 + 50e-6 - lead, "tx"),
        // 5 ms into R's own transmission: on the air.
        (ScriptAction::Transmit, 1.005 - lead, "half_duplex"),
    ];
    for (action, tx_at, why) in cases {
        let mut sc = trio(-90.0, -200.0).script_tx(tx_at, "T1", 3, 40, 12);
        if action == ScriptAction::Transmit {
            sc = sc.script_tx(1.0, "R", 5, 40, 12);
        } else {
            sc = sc.script(1.0, "R", action, Some(5));
        }
        let r = rx(&run(&sc), 2);
        assert_eq!(r.candidates, 1, "{why}");
        assert_eq!(r.delivered, 0, "{why}");
        let got = [
            ("retune", r.deaf.retune),
            ("cad", r.deaf.cad),
            ("rssi", r.deaf.rssi),
            ("tx", r.deaf.tx),
            ("half_duplex", r.half_duplex),
        ];
        for (name, n) in got {
            assert_eq!(
                n,
                (name == why) as u64,
                "packet during {why}: counter {name} = {n}"
            );
        }
    }
    // Control: no excursion, delivered.
    let r = rx(
        &run(&trio(-90.0, -200.0).script_tx(1.0, "T1", 3, 40, 12)),
        2,
    );
    assert_eq!(r.delivered, 1);
}

#[test]
fn reception_aborted_by_an_excursion_is_counted_deaf() {
    // R locks to T1's packet, then starts a CAD 5 ms into it.
    let sc = trio(-90.0, -200.0).script_tx(1.0, "T1", 3, 40, 12).script(
        1.005,
        "R",
        ScriptAction::Lbt,
        Some(7),
    );
    let r = rx(&run(&sc), 2);
    assert_eq!((r.candidates, r.delivered, r.deaf.retune), (1, 0, 1));
}

#[test]
fn rssi_on_the_resting_channel_keeps_receiving() {
    // docs/core-interface.md, "Radio", rule 7: not an excursion.
    let sc = trio(-90.0, -200.0).script_tx(1.0, "T1", 3, 40, 12).script(
        1.005,
        "R",
        ScriptAction::Rssi,
        Some(3),
    );
    let r = rx(&run(&sc), 2);
    assert_eq!((r.candidates, r.delivered, r.deaf.total()), (1, 1, 0));
}

#[test]
fn adjacent_channel_leakage_depends_on_rejection() {
    // Wanted on channel 3 at -100 dBm; T2 on channel 4, 10 dB stronger,
    // overlapping. R rests on 3, so T2 is not a candidate there.
    for (acr1, blocked) in [(0.0, true), (60.0, false)] {
        let mut sc = trio(-100.0, -90.0)
            .script_tx(1.0, "T1", 3, 40, 12)
            .script_tx(1.002, "T2", 4, 40, 12);
        sc.radio.acr1_db = acr1;
        let r = rx(&run(&sc), 2);
        assert_eq!(r.candidates, 1, "ACR {acr1}");
        if blocked {
            assert_eq!(
                (r.delivered, r.sinr_fail, r.sinr_fail_adjacent),
                (0, 1, 1),
                "ACR {acr1}"
            );
        } else {
            assert_eq!((r.delivered, r.sinr_fail), (1, 0), "ACR {acr1}");
        }
    }
    // Three channels away nothing leaks, whatever the rejection setting.
    let mut sc = trio(-100.0, -60.0)
        .script_tx(1.0, "T1", 3, 40, 12)
        .script_tx(1.002, "T2", 6, 40, 12);
    sc.radio.acr1_db = 0.0;
    sc.radio.acr2_db = 0.0;
    assert_eq!(rx(&run(&sc), 2).delivered, 1);
}

#[test]
fn below_sensitivity_is_counted_and_still_interferes() {
    let p = RadioParams::default();
    let s = p.sensitivity_dbm();
    let r = rx(
        &run(&trio(s - 0.5, -200.0).script_tx(1.0, "T1", 3, 40, 12)),
        2,
    );
    assert_eq!((r.below_sensitivity, r.delivered), (1, 0));
    let r = rx(
        &run(&trio(s + 0.5, -200.0).script_tx(1.0, "T1", 3, 40, 12)),
        2,
    );
    assert_eq!(r.delivered, 1);
    // A packet 1.5 dB above sensitivity is killed by one 1 dB below it,
    // which arrives in its preamble and is not weaker by the harmless level.
    let sc = trio(s + 1.5, s - 1.0)
        .script_tx(1.0, "T1", 3, 40, 12)
        .script_tx(1.002, "T2", 3, 40, 12);
    let r = rx(&run(&sc), 2);
    assert_eq!((r.delivered, r.sinr_fail, r.lost_capture), (0, 1, 1));
}

#[test]
fn lbt_sees_lora_above_sensitivity_and_rssi_sums_power() {
    let p = RadioParams::default();
    // T1 transmits on 5 at -100 dBm; R does CAD and later RSSI on 5 while
    // it is on air.
    let sc = trio(-100.0, -200.0)
        .script_tx(1.0, "T1", 5, 100, 12)
        .script(1.002, "R", ScriptAction::Lbt, Some(5))
        .script(1.010, "R", ScriptAction::Rssi, Some(5))
        .script(1.030, "R", ScriptAction::Lbt, Some(5))
        .script(1.040, "R", ScriptAction::Rssi, Some(5));
    let sim = run(&sc);
    let got: Vec<_> = sim
        .script_log()
        .iter()
        .filter_map(|r| match *r {
            ScriptResult::Lbt { busy, dbm, .. } => Some(format!("lbt {busy} {dbm}")),
            ScriptResult::Rssi { dbm, .. } => Some(format!("rssi {dbm}")),
            _ => None,
        })
        .collect();
    let noise = p.noise_floor_dbm().round() as i16;
    let with_signal = (10.0 * (10f64.powf(-10.0) + 10f64.powf(p.noise_floor_dbm() / 10.0)).log10())
        .round() as i16;
    assert_eq!(with_signal, -100);
    // 100 bytes at SF5 is 59 ms, so the second pair is still on air.
    assert!(time_on_air(100, 12).as_micros() > 41_000);
    assert_eq!(
        got,
        vec![
            format!("lbt true {with_signal}"),
            format!("rssi {with_signal}"),
            format!("lbt true {with_signal}"),
            format!("rssi {with_signal}")
        ]
    );
    // Quiet channel: CAD false, RSSI at the noise floor.
    let sim = run(&trio(-100.0, -200.0)
        .script(1.0, "R", ScriptAction::Lbt, Some(5))
        .script(1.1, "R", ScriptAction::Rssi, Some(5)));
    assert_eq!(
        sim.script_log()
            .iter()
            .filter(|r| matches!(
                r,
                ScriptResult::Lbt { busy: false, .. } | ScriptResult::Rssi { .. }
            ))
            .count(),
        2
    );
    assert!(sim
        .script_log()
        .iter()
        .any(|r| matches!(r, ScriptResult::Rssi { dbm, .. } if *dbm == noise)));
    // CAD misses with probability 1 never report busy.
    let mut sc = trio(-100.0, -200.0)
        .script_tx(1.0, "T1", 5, 100, 12)
        .script(1.002, "R", ScriptAction::Lbt, Some(5));
    sc.radio.cad_miss_probability = 1.0;
    let sim = run(&sc);
    assert!(sim
        .script_log()
        .iter()
        .any(|r| matches!(r, ScriptResult::Lbt { busy: false, .. })));
}

#[test]
fn interferers_are_heard_by_rssi_and_by_the_cad_only_if_lora_like() {
    for lora in [false, true] {
        let mut sc = trio(-100.0, -200.0)
            .script(1.0, "R", ScriptAction::Lbt, Some(6))
            .script(1.1, "R", ScriptAction::Rssi, Some(6));
        sc.links.reference_loss_db = Some(40.0);
        sc.links.exponent = 2.0;
        sc.interferers.push(bark_sim::scenario::InterfererSpec {
            x: 105.0,
            y: 0.0,
            channel: 6,
            power_dbm: 0.0,
            lora,
            mean_on_s: 10.0,
            mean_off_s: 0.0,
            from_s: 0.0,
        });
        let sim = run(&sc);
        // 100 m at exponent 2 from 40 dB at 1 m: 80 dB loss, -80 dBm.
        assert!(sim.script_log().iter().any(|r| matches!(
            *r,
            ScriptResult::Lbt {
                node: 2,
                channel: 6,
                busy,
                ..
            } if busy == lora
        )));
        assert!(sim
            .script_log()
            .iter()
            .any(|r| matches!(r, ScriptResult::Rssi { dbm: -80, .. })));
    }
}

#[test]
#[should_panic(expected = "leaf 0 (T1): scripted event started Transmit")]
fn two_outstanding_excursions_panic_naming_the_node() {
    run(&trio(-100.0, -100.0)
        .script_tx(1.0, "T1", 3, 40, 12)
        .script_tx(1.001, "T1", 3, 40, 12));
}

#[test]
#[should_panic(expected = "leaf 1 (T2): transmit with a 8-symbol preamble")]
fn short_preamble_panics_naming_the_node() {
    run(&trio(-100.0, -100.0).script_tx(1.0, "T2", 3, 40, 8));
}

/// `n` packets of `len` bytes from T1 at `dbm`, 0.2 s apart, through the
/// error curve. Returns R's counters.
fn curve_burst(dbm: f64, len: u8, n: u32, seed: u64) -> RxCounts {
    let mut sc = curve_trio(dbm, -200.0);
    sc.seed = seed;
    sc.duration_s = 1.0 + n as f64 * 0.2;
    for i in 0..n {
        sc = sc.script_tx(1.0 + i as f64 * 0.2, "T1", 3, len, MIN_PREAMBLE_SYMBOLS);
    }
    rx(&run(&sc), 2)
}

#[test]
fn the_curve_loses_one_reference_packet_in_a_hundred_at_sensitivity() {
    // The datasheet's sensitivity packet has 64 bytes; ours has a 12-symbol
    // preamble where it has 8, 161.25 symbols to its 157.25, so 1.03 %.
    let s = RadioParams::default().sensitivity_dbm();
    let r = curve_burst(s, 64, 4000, 1);
    let lost = r.candidates - r.delivered;
    assert!((20..=65).contains(&lost), "lost {lost} of 4000");
    assert_eq!(lost, r.below_sensitivity, "noise alone");
    assert_eq!(r.curve_lost_threshold_passed, lost);
    assert_eq!(r.curve_received_threshold_failed, 0);
}

#[test]
fn the_curve_is_steep_and_longer_packets_fail_more() {
    let s = RadioParams::default().sensitivity_dbm();
    // 2 dB below sensitivity half the reference packets get through, and
    // each of them is one the threshold would have lost.
    let r = curve_burst(s - 2.0, 64, 1000, 2);
    assert!((400..=640).contains(&r.delivered), "{r:?}");
    assert_eq!(r.curve_received_threshold_failed, r.delivered);
    // 4 dB below nearly none; 1 dB above nearly all.
    assert!(curve_burst(s - 4.0, 64, 1000, 3).delivered < 10);
    assert!(curve_burst(s + 1.0, 64, 1000, 4).delivered > 995);
    // At one SNR, a 200-byte packet fails more often than an 8-byte one.
    let short = curve_burst(s - 1.0, 8, 1000, 5).delivered;
    let long = curve_burst(s - 1.0, 200, 1000, 5).delivered;
    assert!(short > 900 && long < 850, "short {short}, long {long}");
}

#[test]
fn the_curve_is_deterministic_per_seed() {
    let s = RadioParams::default().sensitivity_dbm();
    let a = curve_burst(s - 1.0, 64, 200, 7);
    assert_eq!(a, curve_burst(s - 1.0, 64, 200, 7));
    assert_ne!(a, curve_burst(s - 1.0, 64, 200, 8));
}

#[test]
fn a_weak_packet_frees_the_receiver_and_a_late_loss_deafens_it() {
    // T1 far below sensitivity (but above the link cut-off) is lost
    // within its preamble, so T2 arriving 1 ms later, inside T1's preamble
    // but not stronger by the capture threshold, still gets the receiver.
    let s = RadioParams::default().sensitivity_dbm();
    let sc = curve_trio(s - 9.0, s - 8.0)
        .script_tx(1.0, "T1", 3, 40, 12)
        .script_tx(1.001, "T2", 3, 40, 12);
    let r = rx(&run(&sc), 2);
    assert_eq!((r.below_sensitivity, r.lost_capture), (2, 0));
    let sc = curve_trio(s - 9.0, s + 3.0)
        .script_tx(1.0, "T1", 3, 40, 12)
        .script_tx(1.001, "T2", 3, 40, 12);
    let r = rx(&run(&sc), 2);
    assert_eq!(
        (r.delivered, r.below_sensitivity, r.lost_capture),
        (1, 1, 0)
    );
    // T1 locked at -100 dBm is broken after its header (6.7 ms) by T2 at
    // -95 dBm; the receiver demodulates garbage to T1's end and misses T3,
    // which starts after T2 has ended.
    let air40 = time_on_air(40, 12).as_micros() as f64 / 1e6;
    let air8 = time_on_air(8, 12).as_micros() as f64 / 1e6;
    let sc = curve_trio(-100.0, -95.0)
        .point("T3", Leaf, 5.0, 5.0)
        .link("T3", "R", -90.0)
        .script_tx(1.0, "T1", 3, 40, 12)
        .script_tx(1.010, "T2", 3, 8, 12)
        .script_tx(1.0102 + air8, "T3", 3, 8, 12);
    assert!(1.0102 + air8 < 1.0 + air40);
    let r = rx(&run(&sc), 2);
    assert_eq!(
        (r.delivered, r.lost_to_later, r.lost_capture, r.deaf.corrupt),
        (0, 1, 1, 1)
    );
}

/// A receiver in duty-cycled receive (`Action::Sniff`) takes every frame
/// with the long preamble, and a frame with the shortest only when it
/// starts within a window: from two detections less than the preamble
/// before one opens to a detection before it closes, 2.0 % of the cycle.
/// The rest it misses, counted as such.
#[test]
fn a_sniffing_receiver_takes_long_preambles_and_misses_most_short_ones() {
    use bark_proto::sniff::{DETECT_SYMBOLS, LONG_PREAMBLE_SYMBOLS, SNIFF_CYCLE, SNIFF_RX};
    // Frames half a second apart plus a part of a cycle drawn by a hash
    // of their index, so that their starts fall evenly over the cycle:
    // the radio restarts its cycle after each frame it takes, so a fixed
    // step or a low-discrepancy spread falls in step with it.
    let step = 0.5;
    let (short, long) = (2000, 50);
    let mut sc = trio(-100.0, -130.0).script(0.5, "R", ScriptAction::Sniff, None);
    sc.duration_s = 1.0 + step * (short + long) as f64 + 1.0;
    let cycle_s = SNIFF_CYCLE.as_micros() as f64 / 1e6;
    let hash = |i: u64| {
        let mut x = (i + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x ^= x >> 31;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        (x ^ (x >> 29)) as f64 / 2f64.powi(64)
    };
    for i in 0..short + long {
        let preamble = if i < short {
            MIN_PREAMBLE_SYMBOLS
        } else {
            LONG_PREAMBLE_SYMBOLS
        };
        let spread = hash(i) * cycle_s;
        sc = sc.script_tx(1.0 + step * i as f64 + spread, "T1", 3, 8, preamble);
    }
    let sim = run(&sc);
    let r = rx(&sim, 2);
    assert_eq!(r.candidates, short + long);
    let caught = r.delivered - long;
    let window = SNIFF_RX.as_micros() + SYMBOL_TIME.mul(MIN_PREAMBLE_SYMBOLS as u64).as_micros()
        - 2 * SYMBOL_TIME.mul(DETECT_SYMBOLS).as_micros();
    let expected = short as f64 * window as f64 / SNIFF_CYCLE.as_micros() as f64;
    assert!(
        (caught as f64 - expected).abs() < expected * 0.25,
        "{caught} short frames caught, about {expected:.0} expected: {r:?}"
    );
    assert_eq!(r.deaf.sniff, short - caught, "{r:?}");
}

/// Two variants of a run share each reception's draw wherever the same
/// node sends its n-th frame to the same receiver: here R hears 200 of
/// T1's frames 2 dB below sensitivity, where half are lost, and in the
/// second variant also one frame of T2's half-way through. Frame by frame
/// R's counts agree, apart from T2's frame, although R drew for it.
#[test]
fn receptions_share_their_luck_across_variants() {
    let s = RadioParams::default().sensitivity_dbm();
    let n = 200;
    let variant = |extra: bool| {
        let mut sc = curve_trio(s - 2.0, -90.0);
        sc.duration_s = 1.0 + n as f64 * 0.2;
        for i in 0..n {
            sc = sc.script_tx(1.0 + i as f64 * 0.2, "T1", 3, 64, MIN_PREAMBLE_SYMBOLS);
        }
        if extra {
            sc = sc.script_tx(
                1.1 + (n / 2) as f64 * 0.2,
                "T2",
                3,
                40,
                MIN_PREAMBLE_SYMBOLS,
            );
        }
        Sim::new(&sc).expect("scenario builds")
    };
    let (mut a, mut b) = (variant(false), variant(true));
    for i in 0..n {
        // Each of T1's frames has ended by the next one's start.
        let t = Instant::from_micros(1_190_000 + i * 200_000);
        a.run_until(t);
        b.run_until(t);
        let (ra, mut rb) = (rx(&a, 2), rx(&b, 2));
        if i >= n / 2 {
            assert_eq!(
                (rb.candidates, rb.delivered),
                (ra.candidates + 1, ra.delivered + 1)
            );
            rb.candidates -= 1;
            rb.delivered -= 1;
        }
        assert_eq!(ra, rb, "after T1's frame {i}");
    }
    let r = rx(&a, 2);
    assert!((60..=140).contains(&r.delivered), "{r:?}");
}

/// Two variants share each CAD's draw wherever the same node makes its
/// n-th check: here R checks channel 5 forty times while T1 sends there,
/// with a miss probability of one half, and in the second variant T1
/// leaves out the tenth frame. Every other check reads the same.
#[test]
fn cad_checks_share_their_luck_across_variants() {
    let n = 40;
    let checks = |skip: Option<u64>| {
        let mut sc = trio(-100.0, -200.0);
        sc.radio.cad_miss_probability = 0.5;
        sc.duration_s = 1.0 + n as f64 * 0.2;
        for i in 0..n {
            let t = 1.0 + i as f64 * 0.2;
            if skip != Some(i) {
                sc = sc.script_tx(t, "T1", 5, 100, 12);
            }
            sc = sc.script(t + 0.002, "R", ScriptAction::Lbt, Some(5));
        }
        let busy: Vec<bool> = run(&sc)
            .script_log()
            .iter()
            .filter_map(|r| match *r {
                ScriptResult::Lbt { busy, .. } => Some(busy),
                _ => None,
            })
            .collect();
        assert_eq!(busy.len(), n as usize);
        busy
    };
    let (a, mut b) = (checks(None), checks(Some(9)));
    assert!(!b[9]);
    b[9] = a[9];
    assert_eq!(a, b);
    let seen = a.iter().filter(|&&x| x).count();
    assert!((8..=32).contains(&seen), "{seen} of {n} busy");
}

/// R's noise sits `rise_db` over the thermal floor on every channel.
fn noisy(mut sc: Scenario, rise_db: f64) -> Scenario {
    sc.noise.mean_db = rise_db;
    sc
}

/// The results of R's scripted checks, in order.
fn checks(sim: &Sim) -> Vec<String> {
    sim.script_log()
        .iter()
        .filter_map(|r| match *r {
            ScriptResult::Lbt { busy, .. } => Some(format!("lbt {busy}")),
            ScriptResult::Rssi { channel, dbm, .. } => Some(format!("rssi {channel} {dbm}")),
            _ => None,
        })
        .collect()
}

#[test]
fn a_nodes_noise_costs_its_sensitivity_its_cad_and_shows_in_its_rssi() {
    let p = RadioParams::default();
    let s = p.sensitivity_dbm();
    // A frame 1 dB over sensitivity is received, and seen by the CAD,
    // until R's noise rises 2 dB.
    for (rise, heard) in [(0.0, true), (2.0, false)] {
        let mut sc = noisy(trio(s + 1.0, -200.0), rise);
        sc.duration_s = 4.0;
        let sc = sc
            .script_tx(1.0, "T1", 3, 40, 12)
            .script_tx(2.0, "T1", 5, 100, 12)
            .script(2.002, "R", ScriptAction::Lbt, Some(5))
            .script(3.0, "R", ScriptAction::Rssi, Some(5));
        let sim = run(&sc);
        let r = rx(&sim, 2);
        assert_eq!(
            (r.delivered, r.below_sensitivity),
            (u64::from(heard), u64::from(!heard)),
            "rise {rise}"
        );
        let quiet = (p.noise_floor_dbm() + rise).round() as i16;
        assert_eq!(
            checks(&sim),
            vec![format!("lbt {heard}"), format!("rssi 5 {quiet}")],
            "rise {rise}"
        );
    }
    // On the error curve too: at sensitivity one reference packet in a
    // hundred is lost, and 4 dB of noise loses nearly all.
    let mut sc = noisy(curve_trio(s, -200.0), 4.0);
    sc.duration_s = 1.0 + 100.0 * 0.2;
    for i in 0..100 {
        sc = sc.script_tx(1.0 + i as f64 * 0.2, "T1", 3, 64, MIN_PREAMBLE_SYMBOLS);
    }
    assert!(rx(&run(&sc), 2).delivered < 3);
}

#[test]
fn channels_hear_noise_of_their_own_and_none_below_the_floor() {
    let read = |sigma: f64| {
        let mut sc = trio(-100.0, -200.0);
        sc.noise.channel_sigma_db = sigma;
        // At seed 1 none of R's 13 draws is below 0, a chance of 1 in 8192.
        sc.seed = 2;
        sc.duration_s = 3.0;
        for c in 0..13u8 {
            sc = sc.script(1.0 + c as f64 * 0.1, "R", ScriptAction::Rssi, Some(c));
        }
        let sim = run(&sc);
        let read: Vec<i16> = sim
            .script_log()
            .iter()
            .filter_map(|r| match *r {
                ScriptResult::Rssi { dbm, .. } => Some(dbm),
                _ => None,
            })
            .collect();
        assert_eq!(read.len(), 13);
        read
    };
    let thermal = read(0.0);
    let floor = thermal[0];
    assert!(thermal.iter().all(|&d| d == floor), "{thermal:?}");
    // Half the channels' offsets are cut at the floor.
    let noisy = read(3.0);
    assert!(noisy.iter().all(|&d| d >= floor), "{noisy:?}");
    assert!(noisy.iter().any(|&d| d > floor + 1), "{noisy:?}");
    assert!(noisy.contains(&floor), "{noisy:?}");
}

#[test]
fn a_cad_sees_a_preamble_where_none_is_with_its_chance() {
    let n = 40;
    let busy = |p: f64| {
        let mut sc = trio(-100.0, -200.0);
        sc.radio.cad_false_busy_probability = p;
        sc.duration_s = 1.0 + n as f64 * 0.2;
        for i in 0..n {
            sc = sc.script(1.0 + i as f64 * 0.2, "R", ScriptAction::Lbt, Some(5));
        }
        let sim = run(&sc);
        let c = checks(&sim);
        assert_eq!(c.len(), n);
        c.iter().filter(|c| *c == "lbt true").count()
    };
    assert_eq!(busy(0.0), 0);
    assert_eq!(busy(1.0), n);
    assert!((8..=32).contains(&busy(0.5)));
}

/// R rests on channel 3; T1 sends on channel `t1_channel` at `t1_dbm` at
/// 1.0 s, a 100-byte frame, and T2 on channel 3 at `t2_dbm` at `t2_at`,
/// 40 bytes: with locks to neighbouring channels on, the rejection the
/// measurements give, and their fates as given.
fn neighbour(
    t1_channel: u8,
    t1_dbm: f64,
    t2: Option<(f64, f64)>,
    header_fail: f64,
    decode: f64,
) -> Scenario {
    let (t2_at, t2_dbm) = t2.unwrap_or((0.0, -200.0));
    let mut sc = trio(t1_dbm, t2_dbm).script_tx(1.0, "T1", t1_channel, 100, 12);
    if t2.is_some() {
        sc = sc.script_tx(t2_at, "T2", 3, 40, 12);
    }
    sc.radio.neighbour_lock = true;
    sc.radio.acr1_db = 18.0;
    sc.radio.acr2_db = 30.0;
    sc.radio.neighbour_header_fail = header_fail;
    sc.radio.neighbour_decode = decode;
    sc
}

fn locks(sim: &Sim) -> bark_sim::metrics::NeighbourLocks {
    sim.metrics.neighbour
}

/// A shared buffer for a trace.
#[derive(Clone, Default)]
struct Shared(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

impl std::io::Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_frame_next_door_takes_an_idle_receiver_only_with_the_model_on_and_above_detection() {
    // Off by default, and with it off nothing locks.
    assert!(!RadioParams::default().neighbour_lock);
    assert!(!Scenario::new("default", 1, 1.0).radio.neighbour_lock);
    let mut sc = neighbour(4, -80.0, None, 1.0, 0.0);
    sc.radio.neighbour_lock = false;
    assert_eq!(locks(&run(&sc)), Default::default());
    // 18 dB down is -98 dBm, detected; 30 dB down two channels away
    // too; -105 dBm next door is -123 dBm, under sensitivity.
    for (ch, dbm, taken) in [(4, -80.0, 1), (5, -80.0, 1), (4, -105.0, 0), (6, -60.0, 0)] {
        let sim = run(&neighbour(ch, dbm, None, 1.0, 0.0));
        let n = locks(&sim);
        assert_eq!(
            (n.locks, n.header_fails),
            (taken, taken),
            "ch {ch} at {dbm}"
        );
        // No candidate reception on R's channel.
        assert_eq!(rx(&sim, 2).candidates, 0);
    }
}

#[test]
fn a_lock_next_door_that_fails_at_its_header_frees_the_receiver_then() {
    // T2 starts 10 ms in, past T1's header (6.7 ms) and before its end.
    let sim = run(&neighbour(4, -80.0, Some((1.010, -80.0)), 1.0, 0.0));
    let n = locks(&sim);
    assert_eq!((n.locks, n.header_fails, n.wanted_lost), (1, 1, 0));
    assert_eq!(rx(&sim, 2).delivered, 1);
}

#[test]
fn a_lock_next_door_that_runs_to_its_end_loses_the_wanted_frame() {
    // Alone, it ends corrupted.
    let n = locks(&run(&neighbour(4, -80.0, None, 0.0, 0.0)));
    assert_eq!((n.locks, n.corrupted), (1, 1));
    // A wanted frame past its preamble is lost, and, stronger than its
    // level by more than the harmless margin, breaks it, as it would a
    // frame held on the channel.
    let sim = run(&neighbour(4, -80.0, Some((1.010, -80.0)), 0.0, 0.0));
    let n = locks(&sim);
    assert_eq!((n.locks, n.broken, n.wanted_lost), (1, 1, 1));
    let r = rx(&sim, 2);
    assert_eq!((r.delivered, r.lost_capture), (0, 1));
    // One weaker than its level by the harmless margin only is lost.
    let sim = run(&neighbour(4, -80.0, Some((1.010, -110.0)), 0.0, 0.0));
    let n = locks(&sim);
    assert_eq!((n.locks, n.corrupted, n.wanted_lost), (1, 1, 1));
}

#[test]
fn a_lock_next_door_may_reach_the_core_as_on_the_receivers_channel() {
    let mut sc = neighbour(4, -80.0, None, 0.0, 1.0);
    sc.duration_s = 2.0;
    let mut sim = Sim::new(&sc).expect("scenario builds");
    let trace = Shared::default();
    sim.trace_to(Box::new(trace.clone()));
    sim.run();
    assert_eq!(locks(&sim).decoded, 1);
    let text = String::from_utf8(trace.0.borrow().clone()).unwrap();
    let rx_lines: Vec<&str> = text.lines().filter(|l| l.contains(" rx ch ")).collect();
    assert_eq!(rx_lines.len(), 1, "{text}");
    // 18 dB down, as the radio reports it, on R's channel.
    assert!(
        rx_lines[0].contains("(R): rx ch 3 -98 dBm"),
        "{}",
        rx_lines[0]
    );
}

#[test]
fn locks_next_door_meet_the_capture_rule_both_ways() {
    // A wanted frame 18 dB stronger than the lock's level, within its
    // preamble, takes the receiver.
    let sim = run(&neighbour(4, -80.0, Some((1.001, -80.0)), 0.0, 0.0));
    let n = locks(&sim);
    assert_eq!((n.locks, n.broken, n.wanted_lost), (1, 1, 0));
    assert_eq!(rx(&sim, 2).delivered, 1);
    // A frame next door 13 dB over a weak wanted one's level, within its
    // preamble, takes it.
    let mut sc = neighbour(4, -80.0, Some((0.999, -111.0)), 1.0, 0.0);
    sc.radio.reception = bark_sim::phy::Reception::Threshold;
    let sim = run(&sc);
    let n = locks(&sim);
    assert_eq!((n.locks, n.wanted_lost), (1, 1));
    assert_eq!(rx(&sim, 2).lost_capture, 1);
}
