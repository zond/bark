//! Tests from the second review of the realism work (2026-12-08), each
//! taken over once the simulator was mended.

use crate::sim::{Fate, Sim};
use crate::Scenario;
use std::path::Path;

fn scenario(name: &str) -> Scenario {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../scenarios")
        .join(name);
    Scenario::load(&p).expect("scenario")
}

/// A reply goes to the address its text carried only while that text is
/// under `fresh_s` old, counted from when it was written: the app knows
/// it from the text's `sent` (phone-link.md, "The payload"). A text read
/// late through a fetch is answered at the stable address, or not at all.
/// Replies to a fixed relay at the address its card gave are not carried
/// addresses, and are left out.
#[test]
fn replies_use_a_carried_address_only_while_it_is_fresh() {
    let sc = scenario("review-s4-small.toml");
    let fresh = bark_proto::Duration::from_secs(600);
    let mut sim = Sim::new(&sc).unwrap();
    sim.run();
    let old: Vec<_> = sim
        .origins
        .iter()
        .filter(|o| o.reply && !o.to_home && o.dst_sleepy)
        .filter(|o| o.address_age.is_some_and(|a| a > fresh))
        .collect();
    assert!(
        old.is_empty(),
        "{} replies to a carried address older than fresh_s",
        old.len()
    );
}

/// A person whose home is their own node, a relay left at home, reads
/// what it keeps for them at once, as their phone reads its node's inbox.
#[test]
fn a_person_homed_at_their_own_node_reads_its_texts() {
    let sc = scenario("district.toml");
    let mut sim = Sim::new(&sc).unwrap();
    sim.run();
    let homes = sim.homes.as_ref().unwrap();
    let own: Vec<u32> = (0..sim.people.len() as u32)
        .filter(|&p| {
            homes
                .home(p)
                .is_some_and(|h| h.home == sim.people[p as usize])
        })
        .collect();
    let kept: Vec<_> = sim
        .origins
        .iter()
        .filter(|o| o.to_home && o.fate == Fate::Delivered)
        .filter(|o| sim.person(o.dst).is_some_and(|p| own.contains(&p)))
        .collect();
    let read = kept.iter().filter(|o| o.fetched_at.is_some()).count();
    assert!(!own.is_empty());
    assert_eq!(
        read,
        kept.len(),
        "{} people homed at their own node; {} texts kept there, {read} read",
        own.len(),
        kept.len()
    );
}
