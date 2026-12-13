//! The relay's medium access, driven through real bytes on the test medium.

mod common;

use bark_proto::node::{NodeFacts, Numbers, Switches};
use bark_proto::radio::{time_on_air, CHANNELS, DUTY_CYCLE_WINDOW, MIN_PREAMBLE_SYMBOLS};
use bark_proto::tables::budget::{BUDGET, DEPTH};
use bark_proto::wire::{Packet, HEARTBEAT_LEN};
use bark_proto::{Action, Channel, Config, Duration, Instant, Node, Position, Trace};
use common::{at, ch, secs, Harness};

/// A position `east`, `north` metres from a point in Kyiv.
fn pos(east: f64, north: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(
        lat + north / m_per_deg,
        lon + east / (m_per_deg * lat.to_radians().cos()),
    )
}

fn relay(east: f64, seed: u64) -> Node {
    Node::new(
        Config {
            node: NodeFacts {
                position: pos(east, 0.0),
                ..NodeFacts::DEFAULT
            },
            ..Config::default()
        },
        seed,
    )
}

fn knows(h: &Harness<Node>, a: usize, b: usize) -> bool {
    let (id, position) = (h.nodes[b].core.id(), h.nodes[b].core.config().node.position);
    h.nodes[a]
        .core
        .neighbours()
        .any(|n| n.id == id && n.position == position)
}

/// Worst case for one rotation: thirteen heartbeats at the longest interval.
fn rotation(c: &Config) -> Duration {
    c.numbers.heartbeat_max.mul(CHANNELS as u64)
}

/// A relay switched on bursts at its first heartbeat (spec "Heartbeat"),
/// so each hears the other's ping on its home, or the answer to its own,
/// within an interval for that heartbeat, the burst on a clear band and the
/// time its answers take, unless both arrive while the receiver is off its
/// home channel: twelve sweep readings of 0.7 ms a second here, ≈1 % of
/// frames, since this medium loses a frame to any overlap and ignores the
/// preamble the modem can lock on after a short gap
/// (spec "Busy estimate"). Then it takes the next rotation.
#[test]
fn two_relays_discover_each_other_in_their_first_burst() {
    let c = Config::default();
    let burst =
        c.numbers.heartbeat_max + bark_proto::node::BURST_CLEAR + bark_proto::node::burst_tail(&c);
    let mut worst = Duration::ZERO;
    let mut total = Duration::ZERO;
    let mut late = 0;
    let seeds = 20;
    for seed in 0..seeds {
        let mut h = Harness::new(vec![relay(0.0, 2 * seed), relay(500.0, 2 * seed + 1)]);
        h.link(0, 1);
        let boot_end = Instant::ZERO + c.numbers.boot_listen;
        assert!(
            h.run_until(boot_end + rotation(&c), |h| knows(h, 0, 1)
                && knows(h, 1, 0)),
            "seed {seed}: not discovered within two rotations"
        );
        let took = h.now.since(Instant::ZERO);
        if took > burst {
            late += 1;
        }
        worst = worst.max(took);
        total = total + took;
        // Both listen on their homes, and each records the other's
        // channel, after the first rotation too.
        h.run_until(boot_end + rotation(&c), |_| false);
        for i in 0..2 {
            assert!(!h.nodes[i].core.booting());
            assert_eq!(h.resting(i), Some(h.nodes[i].core.home()));
        }
        let n = h.nodes[0].core.neighbours().next().unwrap();
        assert_eq!(n.home, h.nodes[1].core.home());
    }
    println!(
        "discovery after boot: mean {:.1} s, worst {:.1} s, {late} of {seeds} past the burst ({:.1} s)",
        total.as_millis() as f64 / 1000.0 / seeds as f64,
        worst.as_millis() as f64 / 1000.0,
        burst.as_millis() as f64 / 1000.0
    );
    assert!(late <= 2, "{late} of {seeds} pairs needed a later rotation");
}

#[test]
fn sweep_reads_one_channel_at_a_time_spread_over_the_interval() {
    // Spec "Busy estimate": one reading every interval / 13, channels in
    // turn, so the relay is off its home for one reading at a time.
    let home = ch(4);
    let c = Config {
        node: NodeFacts {
            position: pos(0.0, 0.0),
            ..NodeFacts::DEFAULT
        },
        switches: Switches {
            home_override: Some(home),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::new(vec![Node::new(c, 5)]);
    let (from, to) = (at(200), at(260));
    h.run_until(to, |_| false);
    let checks = &h.nodes[0].checks;
    // Every RSSI reading is the sweep's: a heartbeat's listen-before-talk
    // reads the channel inside its own check.
    let sweep: Vec<_> = checks
        .iter()
        .filter(|c| c.0 >= from && matches!(c.2, Action::Rssi(_)))
        .copied()
        .collect();
    let step = c.numbers.sweep_interval.div(CHANNELS as u64);
    let expected = to.since(from).as_micros() / step.as_micros();
    assert!(
        sweep.len() as u64 + 1 >= expected && sweep.len() as u64 <= expected + 1,
        "{} readings",
        sweep.len()
    );
    // A heartbeat (its checks and 12 ms frame) may delay one reading; the
    // next is back on schedule.
    let slack = Duration::from_millis(20).as_micros() as i64;
    for w in sweep.windows(2) {
        let (Action::Rssi(a), Action::Rssi(b)) = (w[0].2, w[1].2) else {
            unreachable!()
        };
        assert_eq!(b, a.next(), "channels in turn");
        let gap = w[1].0.since(w[0].0).as_micros() as i64;
        assert!(
            (gap - step.as_micros() as i64).abs() < slack,
            "{gap} µs between readings"
        );
        // Back on home well before the next reading leaves it.
        assert!(w[1].0.since(w[0].1) > Duration::from_millis(50));
    }
    // The reading of the home channel does not leave it
    // (`docs/core-interface.md`, "Radio", rule 7); every other one does.
    for (_, _, a, off) in &sweep {
        assert_eq!(*off, *a != Action::Rssi(home), "{a:?}");
    }
}

/// A relay switched on sends its first slot's heartbeat, then its burst,
/// from the channel after its home round to its home, one heartbeat after
/// another, each with its timing; then its slots, the next a heartbeat
/// interval after the first and each a channel on (spec "Heartbeat").
#[test]
fn heartbeat_rotates_through_every_channel_in_order() {
    let c = Config::default();
    let mut h = Harness::new(vec![relay(0.0, 7)]);
    let end = Instant::ZERO + c.numbers.boot_listen + rotation(&c).mul(2);
    h.run_until(end, |_| false);
    let interval = bark_proto::node::heartbeat_interval(h.nodes[0].core.id(), &c);
    let home = h.nodes[0].core.home();
    let (first, rest) = h.nodes[0].sent.split_at(1);
    let (burst, after) = rest.split_at(CHANNELS as usize);
    let mut on = home;
    for (k, (t, f)) in burst.iter().enumerate() {
        on = on.next();
        assert_eq!(f.channel, on, "{k}");
        let Ok(Packet::Heartbeat(hb)) = Packet::decode(f.payload()) else {
            panic!("not a heartbeat")
        };
        assert!(hb.ping && hb.timing.is_some() && !hb.on_time_slot() && !hb.anchorless());
        assert!(t.since(burst[0].0) < bark_proto::node::BURST_CLEAR);
    }
    assert_eq!(on, home, "its home last");
    let sent: Vec<_> = first.iter().chain(after).copied().collect();
    let gap = sent[1].0.since(sent[0].0);
    // Give or take a check and the radio's start, each a few milliseconds.
    assert!(
        gap.as_micros().abs_diff(interval.as_micros()) <= 5000,
        "{gap:?}"
    );
    assert!(
        sent.len() >= 2 * CHANNELS as usize,
        "{} heartbeats",
        sent.len()
    );
    for w in sent.windows(2) {
        let (t0, f0) = w[0];
        let (t1, f1) = w[1];
        assert_eq!(
            f1.channel,
            f0.channel.next(),
            r#"k ← k + 1 (spec "Heartbeat")"#
        );
        let gap = t1.since(t0);
        // Its own fixed interval, from its ID; the listen-before-talk
        // checks on an idle channel take about the same time each.
        assert!(interval >= c.numbers.heartbeat_min && interval < c.numbers.heartbeat_max);
        assert!(
            gap.as_micros().abs_diff(interval.as_micros()) <= 1000,
            "{gap:?} against {interval:?}"
        );
        let Ok(Packet::Heartbeat(hb)) = Packet::decode(f0.payload()) else {
            panic!("not a heartbeat")
        };
        let me = h.nodes[0].core.config().node.position;
        assert_eq!(
            (
                hb.home,
                hb.id,
                hb.position(me),
                hb.sleepy(),
                hb.on_time_slot()
            ),
            (
                h.nodes[0].core.home(),
                h.nodes[0].core.id(),
                me,
                false,
                true
            )
        );
        assert_eq!(f0.len as usize, HEARTBEAT_LEN);
    }
}

#[test]
fn boot_avoids_busy_channels_and_spreads_ties() {
    // A relay that hears a carrier on ten channels homes on one of the
    // other three. (With twelve jammed, fewer than a tenth of the readings
    // are quiet and the floor of all channels, a 10th percentile, rises to the
    // carrier: every channel then looks idle. `tables/busy.rs`.)
    let chosen = Instant::ZERO + Config::default().numbers.boot_listen + secs(1);
    for first in [0u8, 1, 4] {
        let free = [first, first + 4, first + 8];
        let mut h = Harness::new(vec![relay(0.0, first as u64)]);
        for c in Channel::all().filter(|c| !free.contains(&c.index())) {
            h.jam(0, c);
        }
        h.run_until(chosen, |_| false);
        assert!(
            free.contains(&h.nodes[0].core.home().index()),
            "{:?}",
            h.nodes[0].core.home()
        );
    }
    // Relays that hear nothing do not all pick channel 0
    // (spec "Channel at boot").
    let mut h = Harness::new(
        (0..26)
            .map(|i| relay(i as f64 * 10_000.0, 100 + i))
            .collect(),
    );
    h.run_until(chosen, |_| false);
    let homes: std::collections::HashSet<_> = h.nodes.iter().map(|n| n.core.home()).collect();
    assert!(homes.len() >= 8, "{} distinct homes among 26", homes.len());
}

#[test]
fn home_override_skips_the_choice() {
    let c = Config {
        switches: Switches {
            home_override: Some(ch(4)),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::new(vec![Node::new(c, 1)]);
    for c in Channel::all().filter(|c| c.index() != 9) {
        h.jam(0, c);
    }
    h.run_until(at(2000), |_| false);
    assert_eq!(h.nodes[0].core.home(), ch(4));
    assert_eq!(h.resting(0), Some(ch(4)));
}

/// A relay whose home is busier than the quietest channel moves, once,
/// and tells the new home with a heartbeat on every channel in turn from
/// the old one (spec "Channel moves").
#[test]
fn a_busy_home_moves_and_is_told_on_every_channel() {
    // B is pinned to A's home, so it hears A's first heartbeat after the
    // move there at once.
    let c = Config::default();
    let mut h = Harness::new(vec![relay(0.0, 3), relay(400.0, 4)]);
    h.link(0, 1);
    h.run_until(Instant::ZERO + c.numbers.boot_listen, |_| false);
    let old = h.nodes[0].core.home();
    let mut h = Harness::new(vec![
        relay(0.0, 3),
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(400.0, 0.0),
                    ..NodeFacts::DEFAULT
                },
                switches: Switches {
                    home_override: Some(old),
                    ..Switches::DEFAULT
                },
                ..Config::default()
            },
            4,
        ),
    ]);
    h.link(0, 1);
    // Past A's first rotation, whose end would choose a home as well.
    let boot_end = Instant::ZERO + c.numbers.boot_listen;
    h.run_until(boot_end, |_| false);
    h.run_until(boot_end + rotation(&c), |h| knows(h, 1, 0));
    assert!(knows(&h, 1, 0));
    // A foreign carrier appears on A's home, on 30 % of the time. (A
    // channel busy all the time would also refuse the heartbeat below on
    // the channel being left: listen-before-talk.) Its period shares no
    // factor with the sweep's, so the home readings fall on every phase of
    // it rather than always in its on or its off part.
    let jam_at = h.now;
    h.jam_part(
        0,
        old,
        Duration::from_millis(32),
        Duration::from_millis(107),
    );
    let moved = |h: &Harness<Node>| {
        h.nodes[0].traces.iter().any(|(_, t)| {
            matches!(t, Trace::HomeChannelMoved { .. }) && h.nodes[0].core.home() != old
        })
    };
    // The estimate must first cross 5 %, then hold for the dwell, then the
    // random wait: well within dwell + wait + a few minutes.
    let limit = jam_at + c.numbers.move_dwell + c.numbers.move_wait_max + secs(120);
    assert!(h.run_until(limit, moved), "no move");
    let (moved_at, new) = (h.now, h.nodes[0].core.home());
    assert_ne!(new, old);
    assert!(
        moved_at.since(jam_at) >= c.numbers.move_dwell,
        "moved before the dwell"
    );
    assert_eq!(h.resting(0), Some(new));
    // The first, on the old channel, carries the new home; B learns it
    // within a heartbeat's listen-before-talk, not a rotation.
    let learnt = |h: &Harness<Node>| h.nodes[1].core.neighbours().any(|n| n.home == new);
    assert!(
        h.run_until(moved_at + secs(1), learnt),
        "B did not hear the move"
    );
    h.run_for(secs(1));
    let told: Vec<_> = h.nodes[0]
        .sent
        .iter()
        .filter(|(t, _)| *t >= moved_at)
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Heartbeat(hb)) if !hb.on_time_slot() && !hb.ping => Some((f.channel, hb)),
            _ => None,
        })
        .collect();
    let order: Vec<_> = (0..CHANNELS)
        .map(|k| ch((old.index() + k) % CHANNELS))
        .collect();
    assert_eq!(
        told.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        order,
        "{told:?}"
    );
    assert!(told.iter().all(|(_, hb)| hb.home == new));
    // No second move: the new home is quiet.
    h.run_for(c.numbers.move_dwell + c.numbers.move_wait_max);
    let moves = h.nodes[0]
        .traces
        .iter()
        .filter(|(t, tr)| *t >= jam_at && matches!(tr, Trace::HomeChannelMoved { .. }))
        .count();
    assert_eq!(moves, 1, "one move");
    println!(
        "moved {:.0} s after the jam began",
        moved_at.since(jam_at).as_millis() as f64 / 1000.0
    );
}

#[test]
fn two_relays_at_one_position_are_two_nodes() {
    // A is running when B boots at the same position: their IDs tell them
    // apart, and neither moves.
    let c = Config::default();
    let p = pos(0.0, 0.0);
    let mut h = Harness::new(vec![
        Node::new(
            Config {
                node: NodeFacts {
                    position: p,
                    ..c.node
                },
                numbers: Numbers {
                    boot_listen: secs(10),
                    ..c.numbers
                },
                switches: Switches {
                    home_override: Some(ch(2)),
                    ..c.switches
                },
            },
            1,
        ),
        Node::new(
            Config {
                node: NodeFacts {
                    position: p,
                    ..c.node
                },
                numbers: Numbers {
                    boot_listen: rotation(&c),
                    ..c.numbers
                },
                switches: Switches {
                    home_override: Some(ch(2)),
                    ..c.switches
                },
            },
            2,
        ),
    ]);
    h.link(0, 1);
    h.start_at(1, at(60));
    h.run_until(at(60) + rotation(&c).mul(3), |_| false);
    assert_eq!(h.nodes[1].core.config().node.position, p);
    assert_ne!(h.nodes[0].core.id(), h.nodes[1].core.id());
    assert!(
        knows(&h, 1, 0) && knows(&h, 0, 1),
        "both run as distinct relays"
    );
}

#[test]
fn duty_budget_defers_heartbeats_and_never_drops_them() {
    // Heartbeats every 50 ms ask for 14.40 / 50 ≈ 29 % of airtime, over the
    // 10 % cap. The harness panics if any hour holds more than 360 s. B
    // watches A throughout.
    let fast = Config {
        numbers: Numbers {
            heartbeat_min: Duration::from_millis(50),
            heartbeat_max: Duration::from_millis(50),
            boot_listen: secs(1),
            ..Numbers::DEFAULT
        },
        switches: Switches {
            home_override: Some(ch(5)),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::new(vec![
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(0.0, 0.0),
                    ..fast.node
                },
                ..fast
            },
            1,
        ),
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(300.0, 0.0),
                    ..NodeFacts::DEFAULT
                },
                ..Config::default()
            },
            2,
        ),
    ]);
    h.link(0, 1);
    let end = Instant::ZERO + DUTY_CYCLE_WINDOW + secs(1200);
    h.run_until(end, |_| false);

    let a = &h.nodes[0];
    let hb = time_on_air(HEARTBEAT_LEN as u8, MIN_PREAMBLE_SYMBOLS);
    let deferrals: Vec<Instant> = a
        .traces
        .iter()
        .filter_map(|(_, t)| match t {
            Trace::HeartbeatDeferred { until } => Some(*until),
            _ => None,
        })
        .collect();
    assert!(!deferrals.is_empty(), "the budget never bound");
    assert!(!a
        .traces
        .iter()
        .any(|(_, t)| matches!(t, Trace::HeartbeatSkipped { .. })));
    // Deferred, not dropped: the held heartbeat goes out at the instant the
    // budget allows it again, or as soon after as listen-before-talk takes:
    // a few milliseconds, or its backoffs when B's heartbeat is on the
    // channel (spec "Heartbeat").
    let lbt = bark_proto::node::LBT_BACKOFF_MAX.mul(bark_proto::node::LBT_ATTEMPTS as u64);
    let mut checked = 0;
    for until in &deferrals {
        if *until >= end {
            continue;
        }
        let (t, _) = a
            .sent
            .iter()
            .find(|(t, _)| t >= until)
            .expect("a heartbeat after the deferral");
        assert!(
            t.since(*until) < lbt,
            "held {:?} past {until:?}",
            t.since(*until)
        );
        checked += 1;
    }
    assert!(checked > 0);
    // The heartbeat after the first deferral is the one that was held: no
    // heartbeat was produced and discarded meanwhile, so the rotation
    // continues one channel on.
    let first = deferrals[0];
    let before = a
        .sent
        .iter()
        .rev()
        .find(|(t, _)| *t < first)
        .unwrap()
        .1
        .channel;
    let after = a.sent.iter().find(|(t, _)| *t >= first).unwrap().1.channel;
    assert_eq!(after, before.next());
    // At the cap, the last hour carries what the bucket lets in over an
    // hour (`tables/budget.rs`), the budget less the bucket's depth, less
    // a frame.
    let from = end.as_micros() - DUTY_CYCLE_WINDOW.as_micros();
    let spent: u64 = a
        .airtime
        .iter()
        .filter(|(t, _)| t.as_micros() >= from)
        .map(|(_, d)| d.as_micros())
        .sum();
    let floor = (BUDGET - DEPTH).as_micros() - hb.as_micros();
    assert!(
        spent >= floor && spent <= BUDGET.as_micros(),
        "{spent} µs in the last hour"
    );
    // Rationed heartbeats still reach B.
    assert!(knows(&h, 1, 0));
    println!(
        "{} heartbeats, {} deferrals, {:.1} s on air in the last hour",
        a.sent.len(),
        deferrals.len(),
        spent as f64 / 1e6
    );
}
