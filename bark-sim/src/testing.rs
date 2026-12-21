//! Scenarios the tests of several modules share.

use crate::scenario::{Placement, RoleSpec};
use crate::Scenario;

/// A block of relays and sleepy nodes on the log-distance links of the
/// scenarios (`scenarios/s2-block.toml`), for the research models.
pub(crate) fn block(seed: u64, duration_s: f64) -> Scenario {
    block_of(1000.0, seed, duration_s)
}

/// [`block`], `side` metres square.
pub(crate) fn block_of(side: f64, seed: u64, duration_s: f64) -> Scenario {
    let mut sc = Scenario::new("block", seed, duration_s)
        .place(Placement::Density {
            role: RoleSpec::Relay,
            x0: 0.0,
            y0: 0.0,
            width_m: side,
            height_m: side,
            per_km2: 10.0,
            indoor: false,
            rooftop: false,
            relay_share: 0.0,
        })
        .place(Placement::Density {
            role: RoleSpec::Leaf,
            x0: 0.0,
            y0: 0.0,
            width_m: side,
            height_m: side,
            per_km2: 200.0,
            indoor: true,
            rooftop: false,
            relay_share: 0.0,
        });
    sc.links.exponent = 3.6;
    sc.links.indoor_loss_db = 14.4;
    sc.links.shadowing_sigma_db = 6.0;
    sc
}

/// The scenario `name` of the directory `scenarios/`.
pub(crate) fn file(name: &str) -> Scenario {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../scenarios")
        .join(name);
    Scenario::load(&p).expect("scenario")
}
