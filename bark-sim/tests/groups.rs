//! Groups of sleepy nodes that go out of reach of the network together
//! (`scenario::DarkGroup`).

use bark_proto::{Duration, Instant};
use bark_sim::scenario::{DarkGroup, RoleSpec};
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
/// Back, all three hear each other again. With the check of the anchor by
/// a burst built, each should also be in anchorless mode by the spell's
/// end, its last 800 s, and a message between the two delivered then.
#[test]
fn a_group_that_walks_out_together_still_hears_itself() {
    for together in [true, false] {
        let mut sim = Sim::new(&walk_out(together)).expect("scenario builds");
        let [r, s1, s2] = decoded(&mut sim, 660.0, 2340.0);
        assert_eq!(r, 0, "together {together}");
        assert_eq!(s1 > 0 && s2 > 0, together, "{s1} {s2}");
        let [r, s1, s2] = decoded(&mut sim, 2460.0, 3600.0);
        assert!(r > 0 && s1 > 0 && s2 > 0, "back: {r} {s1} {s2}");
    }
}
