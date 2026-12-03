//! A fixed relay on battery relays until its battery is low (spec "Nodes",
//! `relay/power.rs`): the low level turns it sleepy, the high level or
//! external power makes it a relay again, a carried relay on battery turns
//! sleepy at once, a fixed relay that reboots on battery relays on, and
//! without levels a fixed relay relays on.

mod common;

use bark_proto::node::BATTERY_FULL_MV;
use bark_proto::node::{NodeFacts, Numbers};
use bark_proto::store::Role;
use bark_proto::{AppCommand, BatteryLevels, Config, Position, Relay, Trace};
use common::{secs, Harness};

/// A position `east` metres from a point in Kyiv.
fn pos(east: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(lat, lon + east / (m_per_deg * lat.to_radians().cos()))
}

/// How long a relay's GPS runs after power is lost here, in seconds,
/// shorter than the design's hour to keep the tests quick; the waits below
/// are counted in it.
const AFTER_POWER: u64 = 600;

const LEVELS: BatteryLevels = BatteryLevels::DESIGN;

fn config(east: f64) -> Config {
    Config {
        node: NodeFacts {
            position: pos(east),
            battery: Some(LEVELS),
            ..NodeFacts::DEFAULT
        },
        numbers: Numbers {
            gps_after_power: secs(AFTER_POWER),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    }
}

fn node(east: f64, external: bool, seed: u64) -> (Relay, bool) {
    (Relay::new(config(east), seed), external)
}

fn power(h: &mut Harness<Relay>, i: usize, external: bool) {
    h.command(i, AppCommand::Power { external });
}

fn battery(h: &mut Harness<Relay>, i: usize, millivolts: u16) {
    h.command(i, AppCommand::Battery { millivolts });
}

fn traced(h: &Harness<Relay>, i: usize, want: Trace) -> usize {
    h.nodes[i].traces.iter().filter(|(_, t)| *t == want).count()
}

/// Two relays in reach of each other, settled.
fn pair(seed: u64) -> Harness<Relay> {
    let mut h = Harness::powered(vec![node(0.0, true, seed), node(300.0, true, seed + 1)]);
    h.link(0, 1);
    h.run_until(common::at(600), |_| false);
    h
}

/// Unplugged, a fixed relay relays on while its battery is above the low
/// level; at the low level it flushes and turns sleepy,
/// saying so at once; a reading between the levels keeps it sleepy, and
/// one at the high level makes it a relay again.
#[test]
fn a_fixed_relay_on_battery_relays_until_its_battery_is_low() {
    let (r, o) = (0, 1);
    let mut h = pair(11);
    power(&mut h, r, false);
    for _ in 0..3 {
        battery(&mut h, r, LEVELS.low_mv + 100);
        h.run_for(secs(AFTER_POWER));
    }
    assert!(!h.nodes[r].core.sleepy() && !h.nodes[r].core.leaving());
    battery(&mut h, r, LEVELS.low_mv);
    assert!(h.run_until(h.now + secs(60), |h| h.nodes[r].core.sleepy()));
    assert_eq!(traced(&h, r, Trace::BatteryLow), 1);
    h.run_for(secs(2));
    assert_eq!(traced(&h, r, Trace::Changed), 1, "its change, at once");
    let oid = h.nodes[o].core.id();
    assert_eq!(h.nodes[r].core.anchor().map(|a| a.id), Some(oid));
    battery(&mut h, r, LEVELS.high_mv - 1);
    h.run_for(secs(60));
    assert!(h.nodes[r].core.sleepy(), "between the levels");
    battery(&mut h, r, LEVELS.high_mv);
    h.run_for(secs(1));
    assert!(!h.nodes[r].core.sleepy(), "at the high level");
    assert_eq!(h.nodes[r].core.address(), pos(0.0));
}

/// A relay its battery turned sleepy is a relay again on external power,
/// and its low reading is forgotten: unplugged again it relays on.
#[test]
fn external_power_clears_a_low_battery() {
    let r = 0;
    let mut h = pair(21);
    power(&mut h, r, false);
    battery(&mut h, r, LEVELS.low_mv - 50);
    assert!(h.run_until(h.now + secs(60), |h| h.nodes[r].core.sleepy()));
    power(&mut h, r, true);
    assert!(!h.nodes[r].core.sleepy());
    power(&mut h, r, false);
    h.run_for(secs(3 * AFTER_POWER));
    assert!(!h.nodes[r].core.sleepy() && !h.nodes[r].core.leaving());
}

/// On external power a reading changes nothing: it is the charger's.
#[test]
fn a_reading_on_external_power_is_not_taken() {
    let r = 0;
    let mut h = pair(31);
    battery(&mut h, r, LEVELS.low_mv - 50);
    power(&mut h, r, false);
    h.run_for(secs(2 * AFTER_POWER));
    assert!(!h.nodes[r].core.sleepy() && !h.nodes[r].core.leaving());
}

/// A relay on battery that turns carried leaves at once whatever its
/// battery, soon after it is unplugged or long after: its owner's node is
/// not to run flat relaying in a pocket.
#[test]
fn a_relay_carried_on_battery_leaves_at_once() {
    for within in [true, false] {
        let r = 0;
        let mut h = pair(41);
        power(&mut h, r, false);
        battery(&mut h, r, LEVELS.high_mv + 300);
        let wait = if within { 60 } else { AFTER_POWER + 60 };
        h.run_for(secs(wait));
        assert!(!h.nodes[r].core.sleepy() && !h.nodes[r].core.leaving());
        let mut east = 300.0;
        while !h.nodes[r].core.carried() {
            h.command(
                r,
                AppCommand::Fix {
                    position: pos(east),
                },
            );
            east += 10.0;
            h.run_for(secs(10));
        }
        assert!(h.run_until(h.now + secs(60), |h| h.nodes[r].core.sleepy()));
        assert_eq!(traced(&h, r, Trace::CarriedOnBattery), 1, "{within}");
        assert_eq!(traced(&h, r, Trace::BatteryLow), 0);
    }
}

/// Reboot node `r` on battery with `stored`, as its driver would: the
/// same node, so the same ID.
#[inline(never)]
fn reboot_on_battery(h: &mut Harness<Relay>, r: usize, stored: bark_proto::Stored, seed: u64) {
    let core = Relay::new(
        Config {
            node: NodeFacts {
                node_id: h.nodes[r].core.id(),
                stored: Some(stored),
                ..config(0.0).node
            },
            ..config(0.0)
        },
        seed,
    );
    h.nodes[r].power = Some(false);
    h.reboot(r, core);
}

/// A fixed relay that reboots on battery relays on, from what it stored;
/// one whose record says it was sleepy boots sleepy.
#[test]
fn a_fixed_relay_rebooted_on_battery_relays_on() {
    let (r, o) = (0, 1);
    let mut h = pair(51);
    power(&mut h, r, false);
    h.run_for(secs(60));
    let stored = h.nodes[r].stored.expect("kept");
    assert_eq!(stored.role, Role::Relay);
    reboot_on_battery(&mut h, r, stored, 52);
    h.run_for(secs(2 * AFTER_POWER));
    assert!(!h.nodes[r].core.sleepy() && !h.nodes[r].core.leaving());
    let sleepy = bark_proto::Stored {
        role: Role::Sleepy { by_battery: false },
        ..stored
    };
    reboot_on_battery(&mut h, r, sleepy, 53);
    h.run_for(secs(400));
    assert!(h.nodes[r].core.sleepy());
    let oid = h.nodes[o].core.id();
    assert_eq!(h.nodes[r].core.anchor().map(|a| a.id), Some(oid));
    // Sleepy by its power, not its battery: a high reading keeps it so.
    battery(&mut h, r, LEVELS.high_mv + 100);
    h.run_for(secs(60));
    assert!(h.nodes[r].core.sleepy());
}

/// A relay its battery turned sleepy, rebooted on battery, boots sleepy
/// with its battery low and keeps that until a reading: one between the
/// levels keeps it sleepy, one at the high level makes it a relay again,
/// as before the reboot. With its stored anchor it runs at once, without
/// one once its first rotation has ended (spec "Sleepy nodes").
#[test]
fn a_node_its_battery_turned_sleepy_knows_it_after_a_reboot() {
    for anchored in [true, false] {
        let (r, o) = (0, 1);
        let mut h = pair(71);
        power(&mut h, r, false);
        battery(&mut h, r, LEVELS.low_mv);
        assert!(h.run_until(h.now + secs(60), |h| h.nodes[r].core.sleepy()));
        h.run_for(secs(2));
        let stored = h.nodes[r].stored.expect("kept");
        assert_eq!(stored.role, Role::Sleepy { by_battery: true });
        let stored = bark_proto::Stored {
            anchor: stored.anchor.filter(|_| anchored),
            ..stored
        };
        reboot_on_battery(&mut h, r, stored, 72);
        h.run_for(secs(2));
        assert_eq!(h.nodes[r].core.booting(), !anchored, "anchored {anchored}");
        let rotations = Config::default().numbers.boot_listen.mul(2);
        h.run_for(rotations + secs(60));
        let core = &h.nodes[r].core;
        assert!(core.sleepy(), "anchored {anchored}: before any reading");
        assert_eq!(core.hold(), None, "low: no relay by the button");
        let oid = h.nodes[o].core.id();
        assert_eq!(
            core.anchor().map(|a| a.id),
            Some(oid),
            "anchored {anchored}"
        );
        let kept = h.nodes[r].stored.expect("kept");
        assert_eq!(kept.role, stored.role, "kept as it was");
        battery(&mut h, r, LEVELS.high_mv - 1);
        h.run_for(secs(60));
        assert!(
            h.nodes[r].core.sleepy(),
            "anchored {anchored}: between the levels"
        );
        battery(&mut h, r, LEVELS.high_mv);
        h.run_for(secs(1));
        assert!(
            !h.nodes[r].core.sleepy(),
            "anchored {anchored}: at the high level"
        );
        assert_eq!(h.nodes[r].stored.expect("kept").role, Role::Relay);
    }
}

/// A relay its battery turned sleepy, sleepy again, and kept with no
/// anchor, so that it reboots into its first rotation.
fn turned_sleepy_by_its_battery(seed: u64) -> (Harness<Relay>, bark_proto::Stored) {
    let r = 0;
    let mut h = pair(seed);
    power(&mut h, r, false);
    battery(&mut h, r, LEVELS.low_mv);
    assert!(h.run_until(h.now + secs(60), |h| h.nodes[r].core.sleepy()));
    h.run_for(secs(2));
    let stored = h.nodes[r].stored.expect("kept");
    assert_eq!(stored.role, Role::Sleepy { by_battery: true });
    let stored = bark_proto::Stored {
        anchor: None,
        ..stored
    };
    (h, stored)
}

/// Rebooted on battery, it reads its battery while it boots, right after
/// the power is reported as a driver does, or before: a high reading makes
/// it a relay once its first rotation has ended, and it keeps that; one
/// between the levels keeps it sleepy (spec "Sleepy nodes").
#[test]
fn a_reading_during_its_boot_decides_at_the_boot_s_end() {
    let cases = [
        (LEVELS.high_mv, true, false),
        (LEVELS.high_mv - 1, false, false),
        (LEVELS.high_mv, true, true),
    ];
    for (mv, relays, before) in cases {
        let r = 0;
        let (mut h, stored) = turned_sleepy_by_its_battery(73);
        reboot_on_battery(&mut h, r, stored, 74);
        if before {
            battery(&mut h, r, mv);
        }
        h.run_for(secs(1));
        if !before {
            battery(&mut h, r, mv);
        }
        h.run_for(secs(1));
        let case = (mv, before);
        let core = &h.nodes[r].core;
        assert!(core.booting() && core.sleepy(), "{case:?}");
        let rotations = Config::default().numbers.boot_listen.mul(2);
        assert!(h.run_until(h.now + rotations, |h| !h.nodes[r].core.booting()));
        h.run_for(secs(1));
        assert_eq!(h.nodes[r].core.sleepy(), !relays, "{case:?}");
        let kept = h.nodes[r].stored.expect("kept").role;
        let want = match relays {
            true => Role::Relay,
            false => Role::Sleepy { by_battery: true },
        };
        assert_eq!(kept, want, "{case:?}");
    }
}

/// Plugged in while it boots, it is a relay, and its battery is low no
/// more; unplugged again while it boots, it is sleepy as its battery had
/// turned it, and relays once its first rotation has ended, as a relay
/// unplugged would relay on.
#[test]
fn plugged_in_at_its_boot_it_relays_once_the_boot_ends() {
    let r = 0;
    let (mut h, stored) = turned_sleepy_by_its_battery(75);
    reboot_on_battery(&mut h, r, stored, 76);
    h.run_for(secs(1));
    assert!(h.nodes[r].core.booting());
    power(&mut h, r, true);
    assert!(!h.nodes[r].core.sleepy());
    power(&mut h, r, false);
    assert!(h.nodes[r].core.sleepy());
    let rotations = Config::default().numbers.boot_listen.mul(2);
    assert!(h.run_until(h.now + rotations, |h| !h.nodes[r].core.booting()));
    h.run_for(secs(1));
    assert!(!h.nodes[r].core.sleepy());
    assert_eq!(h.nodes[r].stored.expect("kept").role, Role::Relay);
}

/// A carried node its battery turned sleepy stays sleepy at a high
/// reading until it stands still long enough to be fixed, and relays then
/// (spec "Sleepy nodes", "Position").
#[test]
fn a_carried_node_its_battery_turned_sleepy_relays_once_fixed() {
    let r = 0;
    let still = 600;
    let stored = bark_proto::Stored {
        home: common::ch(3),
        place: pos(0.0),
        carried: true,
        map_point: false,
        anchor: None,
        role: Role::Sleepy { by_battery: true },
        battery_scale: None,
        drain: None,
        still_hours: 0,
    };
    let config = Config {
        node: NodeFacts {
            stored: Some(stored),
            ..config(0.0).node
        },
        numbers: Numbers {
            fixed_after: secs(still),
            ..config(0.0).numbers
        },
        ..config(0.0)
    };
    let mut h = Harness::powered(vec![(Relay::new(config, 75), false)]);
    h.run_for(secs(1));
    battery(&mut h, r, LEVELS.high_mv + 100);
    h.run_for(secs(60));
    assert!(h.nodes[r].core.carried() && h.nodes[r].core.sleepy());
    let mut stood = 0;
    while h.nodes[r].core.carried() {
        assert!(h.nodes[r].core.sleepy(), "carried, at {stood} s");
        assert!(stood <= 2 * still, "never fixed");
        h.command(r, AppCommand::Fix { position: pos(0.0) });
        h.run_for(secs(60));
        stood += 60;
    }
    h.run_for(secs(1));
    assert!(!h.nodes[r].core.sleepy(), "fixed");
}

/// The record's flag is not taken by a node without battery levels, which
/// would never read high, nor by a node built only to be sleepy: each
/// boots sleepy by its power, and keeps that it is.
#[test]
fn without_levels_or_room_to_relay_the_flag_is_not_taken() {
    let stored = bark_proto::Stored {
        home: common::ch(3),
        place: pos(0.0),
        carried: false,
        map_point: false,
        anchor: None,
        role: Role::Sleepy { by_battery: true },
        battery_scale: None,
        drain: None,
        still_hours: 0,
    };
    let unread = Config {
        node: NodeFacts {
            stored: Some(stored),
            battery: None,
            ..config(0.0).node
        },
        ..config(0.0)
    };
    let mut h = Harness::powered(vec![(Relay::new(unread, 76), false)]);
    h.run_for(secs(60));
    assert!(h.nodes[0].core.sleepy());
    assert_eq!(h.nodes[0].core.hold(), Some(bark_proto::Forced::Relay));
    let kept = h.nodes[0].stored.expect("kept");
    assert_eq!(kept.role, Role::Sleepy { by_battery: false });
    let built = Config {
        node: NodeFacts {
            stored: Some(stored),
            ..config(0.0).node
        },
        ..config(0.0)
    };
    let mut h = Harness::powered(vec![(bark_proto::SleepyNode::new(built, 77), false)]);
    h.run_for(secs(60));
    let millivolts = LEVELS.high_mv + 100;
    h.command(0, AppCommand::Battery { millivolts });
    h.run_for(secs(60));
    assert!(h.nodes[0].core.sleepy());
    let kept = h.nodes[0].stored.expect("kept");
    assert_eq!(kept.role, Role::Sleepy { by_battery: false });
}

/// Without battery levels a fixed relay on battery relays on, with no
/// level to turn at, whatever its battery reads, and so does one that
/// reboots on battery.
#[test]
fn without_levels_a_fixed_relay_relays_on() {
    let r = 0;
    let unread = |seed, stored| {
        let config = Config {
            node: NodeFacts {
                battery: None,
                stored,
                ..config(0.0).node
            },
            ..config(0.0)
        };
        Relay::new(config, seed)
    };
    let mut h = Harness::powered(vec![(unread(61, None), true), node(300.0, true, 62)]);
    h.link(0, 1);
    h.run_until(common::at(600), |_| false);
    power(&mut h, r, false);
    battery(&mut h, r, LEVELS.low_mv - 100);
    h.run_for(secs(3 * AFTER_POWER));
    assert!(!h.nodes[r].core.sleepy() && !h.nodes[r].core.leaving());
    assert_eq!(traced(&h, r, Trace::Role { sleepy: true }), 0);
    let stored = h.nodes[r].stored.expect("kept");
    assert_eq!(stored.role, Role::Relay);
    h.nodes[r].power = Some(false);
    // The same node, so the same seed and ID.
    h.reboot(r, unread(61, Some(stored)));
    h.run_for(secs(3 * AFTER_POWER));
    assert!(!h.nodes[r].core.sleepy() && !h.nodes[r].core.leaving());
}

/// A pair whose relay 0 has been on the charger long enough to be full
/// and was then unplugged, rested for an hour.
fn rested(seed: u64) -> Harness<Relay> {
    let mut h = pair(seed);
    let full = bark_proto::node::BATTERY_CHARGED_AFTER;
    h.run_until(common::at(0) + full + secs(60), |_| false);
    power(&mut h, 0, false);
    h
}

/// What a board that reads 2.9 % low reads for a calibrated `mv`.
fn low_board(mv: u16) -> u16 {
    (u32::from(mv) * 971 / 1000) as u16
}

/// A full cell's first reading after its rest scales the readings: a
/// board that reads 2.9 % low is read as full there, and the levels apply
/// to its scaled readings; a reading within the rest calibrates nothing.
/// The scale is stored, and a relay rebooted with it reads alike.
#[test]
fn a_rested_full_cell_calibrates_the_readings() {
    let r = 0;
    let mut h = rested(71);
    // Within the rest: not yet a full cell's reading.
    h.run_for(secs(1800));
    battery(&mut h, r, 3900);
    assert_eq!(h.nodes[r].stored.and_then(|s| s.battery_scale), None);
    h.run_for(secs(1801));
    battery(&mut h, r, low_board(BATTERY_FULL_MV));
    h.run_for(secs(1));
    let scale = h.nodes[r].stored.and_then(|s| s.battery_scale);
    assert!(scale.is_some_and(|s| s > 33_000), "{scale:?}");
    // Below the low level as read, above it scaled.
    let above = low_board(LEVELS.low_mv) + 15;
    assert!(above < LEVELS.low_mv);
    battery(&mut h, r, above);
    h.run_for(secs(60));
    assert!(!h.nodes[r].core.sleepy() && !h.nodes[r].core.leaving());
    // Kept across a reboot.
    let stored = h.nodes[r].stored.expect("kept");
    reboot_on_battery(&mut h, r, stored, 72);
    h.run_for(secs(400));
    battery(&mut h, r, above);
    h.run_for(secs(60));
    assert!(!h.nodes[r].core.sleepy(), "scaled after the reboot");
    // Low, scaled.
    battery(&mut h, r, low_board(LEVELS.low_mv) - 10);
    assert!(h.run_until(h.now + secs(60), |h| h.nodes[r].core.sleepy()));
}

/// A reading that would scale by more than the converter's gain error is
/// no full cell's, and calibrates nothing: the readings stay as they are.
#[test]
fn a_calibration_beyond_the_gain_error_is_not_taken() {
    let r = 0;
    let mut h = rested(81);
    h.run_for(secs(3601));
    // Scale 1.058: a cell that was not full.
    battery(&mut h, r, 3900);
    h.run_for(secs(1));
    assert_eq!(h.nodes[r].stored.and_then(|s| s.battery_scale), None);
    // Low as read, though not if scaled by 1.058.
    battery(&mut h, r, LEVELS.low_mv - 50);
    assert!(h.run_until(h.now + secs(60), |h| h.nodes[r].core.sleepy()));
}

/// The reading of `percent` on the cell's curve, as a board that reads
/// 2.9 % low reads it.
fn reading(percent: f32) -> u16 {
    low_board(bark_proto::node::cell_mv(percent.round() as u8))
}

/// A fixed relay on battery whose cell drains faster than its seed says
/// learns from its readings: after the quiet hour and a sample of 13 h,
/// its estimate moves toward the drain by the weight of a sample, it
/// says so and keeps it, and its time left is the time to the low level,
/// where it turns sleepy. A reboot keeps what it learned.
#[test]
fn a_relay_on_battery_learns_its_drain() {
    use bark_proto::drain::{Running, SAMPLE, TIME_CONSTANT};
    let r = 0;
    let mut h = rested(91);
    h.run_for(secs(3601));
    battery(&mut h, r, low_board(BATTERY_FULL_MV));
    let seed = Running::Relay.seed();
    let truth = 1.0;
    let start = h.now;
    let mut level = 100.0;
    while level > 60.0 && h.nodes[r].stored.and_then(|s| s.drain).is_none() {
        h.run_for(secs(600));
        level = 100.0 - truth * h.now.since(start).as_micros() as f32 / 3.6e9;
        battery(&mut h, r, reading(level));
    }
    h.run_for(secs(1));
    let hours = h.now.since(start).as_micros() as f32 / 3.6e9;
    let sample_h = SAMPLE.as_micros() as f32 / 3.6e9;
    // The quiet hour, the sample, and up to a reading's 10 minutes.
    assert!(
        (1.0 + sample_h..1.0 + sample_h + 0.5).contains(&hours),
        "a sample after {hours} h"
    );
    let [relay, sleepy] = h.nodes[r].core.battery_drains();
    let tau_h = TIME_CONSTANT.as_micros() as f32 / 3.6e9;
    let weight = 1.0 - (-sample_h / tau_h).exp();
    let want = seed + weight * (truth - seed);
    assert!((relay - want).abs() < 0.02, "{relay} for {want}");
    assert_eq!(sleepy, Running::Sleepy.seed());
    let said = h.nodes[r]
        .traces
        .iter()
        .filter(|(_, t)| matches!(t, Trace::Drain { sleepy: false, .. }))
        .count();
    assert_eq!(said, 1);
    // The time left, from the last reading's level on the curve.
    let now_level =
        bark_proto::node::battery_percent(h.nodes[r].core.battery_millivolts(reading(level)));
    let left = h.nodes[r].core.battery_left(h.now).unwrap();
    let to_low = (f32::from(now_level.unwrap()) - 20.0) / relay;
    let left_h = left.as_micros() as f32 / 3.6e9;
    assert!((left_h - to_low).abs() < 0.02, "{left_h} h for {to_low} h");
    // Kept across a reboot.
    let stored = h.nodes[r].stored.expect("kept");
    reboot_on_battery(&mut h, r, stored, 92);
    let back = h.nodes[r].core.battery_drains()[0];
    assert!(((back - relay) / relay).abs() < 0.012, "{back} for {relay}");
}
