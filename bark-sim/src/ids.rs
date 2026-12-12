//! The IDs the simulator gives its nodes (spec "Addresses"), and the pairs
//! of nodes a scenario forces to share one.

use crate::links::LinkTable;
use crate::rng::{Purpose, Stream};
use crate::scenario::{PairKind, PairReach, SharedIds};
use bark_proto::NodeId;

/// The ID the simulator gives node `i`: `i + 1` times an odd constant,
/// a bijection on the 48 bits of an ID, so every node has its own and
/// none is zero, and the IDs spread over the range as random ones would.
/// The constant is 2⁴⁸ over the golden ratio, made odd; being odd, it
/// also gives 256 nodes in a row 256 different last bytes, which set
/// their heartbeat intervals (spec "Heartbeat").
pub(crate) fn node_id(i: u32) -> NodeId {
    NodeId::from_u64((i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4b))
}

/// A node ID as a map key.
pub(crate) fn key(id: NodeId) -> u64 {
    id.to_u64()
}

/// `n` node IDs drawn from the run's seed, each node from its own stream.
/// A draw that is zero, which names no node, or another node's ID is drawn
/// again: the simulator keys its own tables by ID. Among the 20 000 nodes
/// of a domain two share an ID about one run in a million and a half.
pub(crate) fn random_ids(seed: u64, n: usize) -> Vec<NodeId> {
    let mut seen = std::collections::HashSet::with_capacity(n);
    (0..n as u64)
        .map(|i| {
            let mut r = Stream::new(seed, Purpose::NodeId, i);
            loop {
                let id = NodeId::from_u64(r.next_u64());
                if id != NodeId::NONE && seen.insert(id) {
                    return id;
                }
            }
        })
        .collect()
}

/// The pairs of nodes `specs` force to share an ID, drawn from the run's
/// seed among the nodes that do not walk, whose links are stored; no node
/// is in two. Nodes `0..n_relays` are not sleepy. A pair in reach hears
/// each other both ways above `sens_dbm` before fading; one out of reach
/// has no link stored either way. Each pair also counts the relays that
/// hear both of its nodes above `sens_dbm`, which keep one entry for two.
pub(crate) fn draw_pairs(
    specs: &[SharedIds],
    seed: u64,
    n_relays: u32,
    walking: &[bool],
    links: &LinkTable,
    sens_dbm: f64,
) -> Result<Vec<crate::metrics::Pair>, String> {
    let n = walking.len() as u32;
    let mut used = vec![false; n as usize];
    let up = |a: u32, b: u32| {
        links
            .get(a, b)
            .is_some_and(|l| l.base_dbm as f64 >= sens_dbm)
    };
    let mut out = Vec::new();
    for (k, spec) in specs.iter().enumerate() {
        let mut r = Stream::new(seed, Purpose::SharedIds, k as u64);
        let (ga, gb) = match spec.kind {
            PairKind::RelayRelay => (0..n_relays, 0..n_relays),
            PairKind::RelaySleepy => (0..n_relays, n_relays..n),
            PairKind::SleepySleepy => (n_relays..n, n_relays..n),
        };
        let free = |i: u32, used: &[bool]| !used[i as usize] && !walking[i as usize];
        for _ in 0..spec.count {
            let mut found = None;
            for _ in 0..100_000 {
                if ga.is_empty() || gb.is_empty() {
                    break;
                }
                let a = r.range(ga.start as u64, ga.end as u64 - 1) as u32;
                if !free(a, &used) {
                    continue;
                }
                let b = match spec.reach {
                    PairReach::In => {
                        let c: Vec<u32> = links
                            .row(a)
                            .iter()
                            .map(|l| l.rx)
                            .filter(|&b| gb.contains(&b) && b != a && free(b, &used))
                            .filter(|&b| up(a, b) && up(b, a))
                            .collect();
                        if c.is_empty() {
                            continue;
                        }
                        c[r.range(0, c.len() as u64 - 1) as usize]
                    }
                    PairReach::Out => {
                        let b = r.range(gb.start as u64, gb.end as u64 - 1) as u32;
                        if b == a || !free(b, &used) || links.get(a, b).is_some() {
                            continue;
                        }
                        if links.get(b, a).is_some() {
                            continue;
                        }
                        b
                    }
                };
                found = Some((a, b));
                break;
            }
            let Some((a, b)) = found else {
                return Err(format!("shared_ids {k}: no pair found"));
            };
            used[a as usize] = true;
            used[b as usize] = true;
            let both = (0..n_relays)
                .filter(|&x| x != a && x != b && up(a, x) && up(b, x))
                .count() as u32;
            out.push(crate::metrics::Pair {
                kind: spec.kind,
                reach: spec.reach,
                a,
                b,
                shared: spec.share,
                relays_hearing_both: both,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::block_of;
    use crate::Sim;

    /// Random IDs are distinct, never zero, the same for a seed, and share
    /// last bytes at the chance rate: n nodes have n² / 512 pairs on one
    /// byte, where the sequence spreads them evenly.
    #[test]
    fn random_ids_share_last_bytes_by_chance() {
        let n = 2048;
        let ids = random_ids(7, n);
        assert_eq!(ids, random_ids(7, n));
        assert_ne!(ids, random_ids(8, n));
        let set: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(set.len(), n);
        assert!(!set.contains(&NodeId::NONE));
        let pairs = |ids: &[NodeId]| {
            let mut count = [0u64; 256];
            for id in ids {
                count[id.last() as usize] += 1;
            }
            count
                .iter()
                .map(|c| c * c.saturating_sub(1) / 2)
                .sum::<u64>()
        };
        // Expected 2048 × 2047 / 512 = 8188, standard deviation about 370.
        let chance = pairs(&ids);
        assert!((7100..9300).contains(&chance), "{chance} pairs");
        let sequence: Vec<NodeId> = (0..n as u32).map(node_id).collect();
        assert_eq!(pairs(&sequence), 256 * 8 * 7 / 2);
    }

    /// Forced pairs are of the kind and reach asked for, no node is in
    /// two, and they share an ID only when told to.
    #[test]
    fn forced_pairs_share_an_id() {
        use crate::scenario::{PairKind, PairReach};
        let mut sc = block_of(4000.0, 3, 1.0);
        for kind in [
            PairKind::RelayRelay,
            PairKind::RelaySleepy,
            PairKind::SleepySleepy,
        ] {
            for reach in [PairReach::In, PairReach::Out] {
                sc.shared_ids.push(SharedIds {
                    kind,
                    reach,
                    count: 2,
                    share: kind != PairKind::RelaySleepy,
                });
            }
        }
        let sim = Sim::new(&sc).unwrap();
        assert_eq!(sim.pairs.len(), 12);
        let mut seen = std::collections::HashSet::new();
        for p in &sim.pairs {
            assert!(seen.insert(p.a) && seen.insert(p.b), "{p:?} in two pairs");
            let relay = |i: u32| i < sim.relays();
            let kinds = match p.kind {
                PairKind::RelayRelay => (true, true),
                PairKind::RelaySleepy => (true, false),
                PairKind::SleepySleepy => (false, false),
            };
            assert_eq!((relay(p.a), relay(p.b)), kinds, "{p:?}");
            let up = |a, b| {
                sim.links
                    .get(a, b)
                    .is_some_and(|l| l.base_dbm as f64 >= sim.sens_dbm)
            };
            match p.reach {
                PairReach::In => assert!(up(p.a, p.b) && up(p.b, p.a), "{p:?}"),
                PairReach::Out => {
                    assert!(sim.links.get(p.a, p.b).is_none() && sim.links.get(p.b, p.a).is_none())
                }
            }
            assert_eq!(sim.node_id(p.a) == sim.node_id(p.b), p.shared, "{p:?}");
        }
    }
}
