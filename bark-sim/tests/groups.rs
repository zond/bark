//! Groups of sleepy nodes that go out of reach of the network together
//! (`scenario::DarkGroup`).

use bark_proto::{Duration, Instant};
use bark_sim::scenario::{DarkGroup, RoleSpec, TrafficSpec};
use bark_sim::texts::Fate;
use bark_sim::{Scenario, Sim};

/// A relay R and two sleepy nodes S1 and S2 that hear it and each other.
/// The two go out of reach from 600 s for half an hour, `together` or not.
fn walk_out(together: bool) -> Scenario {
    let mut sc = Scenario::new("walk-out", 1, 3600.0)
        .point("R", RoleSpec::Relay, 0.0, 0.0)
        .point("S1", RoleSpec::Leaf, 50.0, 0.0)
        .point("S2", RoleSpec::Leaf, 60.0, 0.0)
        .link("R", "S1", -90.0)
        .link("R", "S2", -90.0)
        .link("S1", "S2", -80.0);
    // A text from S1 to S2 every two minutes from the walk out.
    sc.traffic.push(TrafficSpec::Periodic {
        from: "S1".into(),
        to: "S2".into(),
        interval_s: 120.0,
        start_s: Some(600.0),
        payload_bytes: 20,
    });
    sc.dark_groups.push(DarkGroup {
        near: "S1".into(),
        count: 2,
        at_s: 600.0,
        for_s: 1800.0,
        together,
    });
    sc
}

/// Frames decoded at nodes R, S1 and S2 from `from` to `to`.
fn decoded(sim: &mut Sim, from: f64, to: f64) -> [u64; 3] {
    let at = |s: f64| Instant::ZERO + Duration::from_millis((s * 1000.0) as u64);
    sim.run_until(at(from));
    let before = [0, 1, 2].map(|i| sim.metrics.nodes[i].rx.delivered);
    sim.run_until(at(to));
    let after = [0, 1, 2].map(|i| sim.metrics.nodes[i].rx.delivered);
    [0, 1, 2].map(|i| after[i] - before[i])
}

/// Two sleepy nodes that walk out together still hear each other while
/// out, and nothing of theirs reaches the relay; apart, they hear nobody.
/// Each gives its anchor up for none at the first check past 600 s and
/// the listen after it, and together, in anchorless mode, the two pass a
/// text before they come back. Back, all three hear each other again
/// (spec "Relay choice", "Sleepy nodes alone").
#[test]
fn a_group_that_walks_out_together_still_hears_itself() {
    for together in [true, false] {
        let mut sim = Sim::new(&walk_out(together)).expect("scenario builds");
        let [r, s1, s2] = decoded(&mut sim, 660.0, 2340.0);
        assert_eq!(r, 0, "together {together}");
        assert_eq!(s1 > 0 && s2 > 0, together, "{s1} {s2}");
        for i in [1, 2] {
            assert!(sim.relay(i).in_anchorless_mode(), "together {together}");
        }
        let [r, s1, s2] = decoded(&mut sim, 2460.0, 3600.0);
        assert!(r > 0 && s1 > 0 && s2 > 0, "back: {r} {s1} {s2}");
        // Sent and delivered while out, in its last 600 s.
        let out = sim.message_rows().into_iter().any(|m| {
            m.fate == Fate::Delivered
                && m.t_s >= 1800.0
                && m.t_s + m.latency_s.unwrap_or(f64::MAX) < 2400.0
        });
        assert_eq!(out, together, "together {together}");
    }
}

/// A node is in one group that stays together at a time: two such groups
/// that share a node while both are out are refused, and the same two
/// apart in time, or one of them not together, are not.
#[test]
fn two_groups_together_that_share_a_node_at_once_are_refused() {
    let second = |at_s: f64, together: bool| {
        let mut sc = walk_out(true);
        sc.dark_groups.push(DarkGroup {
            near: "S2".into(),
            count: 1,
            at_s,
            for_s: 600.0,
            together,
        });
        Sim::new(&sc).err()
    };
    let refused = second(900.0, true).expect("refused");
    assert!(refused.contains("dark groups 0 and 1"), "{refused}");
    assert_eq!(second(2400.0, true), None);
    assert_eq!(second(900.0, false), None);
}
