//! Where a fixed relay is put (`scenario::Siting`): its owner checks that
//! it reaches the mesh and tries another place when it does not. A relay
//! placed by density or as a home node that is not joined to the largest
//! group of such relays, by links both ends hear with the margin to spare
//! before fading, is drawn again with a new place and its own noise; one
//! that finds none in `tries` draws is left out of the run. People's own
//! nodes take no part: nobody sites a relay by a node that may leave.

use crate::links::{LinkTable, NodeRadio, Site};
use crate::noise::Noise;
use crate::rng::{Purpose, Stream};
use crate::scenario::{PlacedNode, RoleSpec, Scenario, Spot};
use serde::Serialize;

/// What the siting did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Sited {
    /// Relays the rule holds for.
    pub relays: u32,
    /// Of them, drawn again at least once.
    pub moved: u32,
    /// Draws beyond each relay's first, summed.
    pub draws: u32,
    /// Relays that found no place and were left out.
    pub left_out: u32,
}

/// The relays' indices that are not joined to the largest group.
fn apart(
    sc: &Scenario,
    relays: &[PlacedNode],
    tx_dbm: f64,
    margin_db: f64,
) -> Result<Vec<usize>, String> {
    let n = relays.len();
    let xy: Vec<_> = relays.iter().map(|p| p.xy).collect();
    let site: Vec<Site> = relays.iter().map(PlacedNode::site).collect();
    let names: Vec<_> = relays.iter().map(|p| p.name.clone()).collect();
    let person: Vec<bool> = relays.iter().map(|p| p.person).collect();
    let places: Vec<u64> = relays.iter().map(PlacedNode::place_key).collect();
    let keys: Vec<u32> = relays.iter().map(|p| p.key).collect();
    let links = LinkTable::build(
        &sc.links,
        &NodeRadio {
            xy: &xy,
            tx_dbm: &vec![tx_dbm; n],
            site: &site,
            names: &names,
            walks: &person,
            keys: Some(&keys),
        },
        sc.radio.cutoff_dbm(),
        sc.seed,
    )?;
    let noise = Noise::new(
        &sc.noise,
        &site,
        &places,
        sc.seed,
        sc.radio.noise_floor_dbm(),
    )?;
    let needs = |b: u32| sc.radio.sensitivity_dbm() + noise.node_db(b) + margin_db;
    let mut group: Vec<u32> = (0..n as u32).collect();
    fn root(group: &mut [u32], mut i: u32) -> u32 {
        while group[i as usize] != i {
            group[i as usize] = group[group[i as usize] as usize];
            i = group[i as usize];
        }
        i
    }
    for a in 0..n as u32 {
        for l in links.row(a) {
            let back = links
                .get(l.rx, a)
                .is_some_and(|k| k.base_dbm as f64 >= needs(a));
            if l.base_dbm as f64 >= needs(l.rx) && back {
                let (ra, rb) = (root(&mut group, a), root(&mut group, l.rx));
                group[ra.max(rb) as usize] = ra.min(rb);
            }
        }
    }
    let mut size = vec![0u32; n];
    for i in 0..n as u32 {
        if !person[i as usize] {
            size[root(&mut group, i) as usize] += 1;
        }
    }
    let largest = (0..n)
        .max_by_key(|&i| (size[i], core::cmp::Reverse(i)))
        .unwrap_or(0) as u32;
    Ok((0..n)
        .filter(|&i| {
            !person[i] && relays[i].spot != Spot::Fixed && root(&mut group, i as u32) != largest
        })
        .collect())
}

/// `placed` with every relay the rule holds for sited, and what that took.
pub(crate) fn sited(
    sc: &Scenario,
    mut placed: Vec<PlacedNode>,
    tx_dbm: f64,
) -> Result<(Vec<PlacedNode>, Sited), String> {
    let Some(rule) = sc.siting else {
        return Ok((placed, Sited::default()));
    };
    if !(rule.margin_db >= 0.0 && rule.margin_db.is_finite()) || rule.tries == 0 {
        return Err(format!(
            "[siting]: a margin at or above 0 dB and one try or more: {rule:?}"
        ));
    }
    let people: Vec<_> = placed.iter().filter(|p| p.person).map(|p| p.xy).collect();
    let mut out = Sited {
        relays: placed
            .iter()
            .filter(|p| p.role == RoleSpec::Relay && !p.person && p.spot != Spot::Fixed)
            .count() as u32,
        ..Sited::default()
    };
    // Relays come first in `placed`. A round draws every relay apart again;
    // one out of tries leaves, and the rounds go on until none is apart.
    for round in 0u64.. {
        let n_relays = placed.iter().filter(|p| p.role == RoleSpec::Relay).count();
        let bad = apart(sc, &placed[..n_relays], tx_dbm, rule.margin_db)?;
        if bad.is_empty() {
            break;
        }
        let mut rng = Stream::new(sc.seed, Purpose::Siting, round);
        let mut leave = Vec::new();
        for i in bad {
            let p = &mut placed[i];
            if p.tries + 1 >= rule.tries {
                leave.push(i);
                continue;
            }
            out.moved += u32::from(p.tries == 0);
            out.draws += 1;
            p.tries += 1;
            match p.spot {
                Spot::Area {
                    x0,
                    y0,
                    width_m,
                    height_m,
                } => {
                    p.xy.x = x0 + rng.uniform() * width_m;
                    p.xy.y = y0 + rng.uniform() * height_m;
                }
                Spot::Home => p.xy = people[rng.range(0, people.len() as u64 - 1) as usize],
                Spot::Fixed => unreachable!("a fixed relay is never apart"),
            }
        }
        out.left_out += leave.len() as u32;
        for i in leave.into_iter().rev() {
            placed.remove(i);
        }
    }
    Ok((placed, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::{Placement, Siting};

    /// Relays too thin to be one mesh where they are first drawn.
    fn thin(siting: Option<Siting>) -> Scenario {
        let mut s = Scenario::new("t", 7, 1.0).place(Placement::Density {
            role: RoleSpec::Relay,
            x0: 0.0,
            y0: 0.0,
            width_m: 20_000.0,
            height_m: 20_000.0,
            per_km2: 0.25,
            indoor: true,
            rooftop: false,
            relay_share: 0.0,
        });
        s.siting = siting;
        s
    }

    #[test]
    fn without_the_rule_every_relay_stays_where_it_was_drawn() {
        let s = thin(None);
        let placed = s.placed().unwrap();
        assert!(!apart(&s, &placed, 10.0, 6.0).unwrap().is_empty());
        let (after, sited) = sited(&s, placed.clone(), 10.0).unwrap();
        assert_eq!(after, placed);
        assert_eq!(sited, Sited::default());
    }

    #[test]
    fn every_relay_left_is_joined_to_the_largest_group() {
        let rule = Siting {
            margin_db: 6.0,
            tries: 10,
        };
        let s = thin(Some(rule));
        let placed = s.placed().unwrap();
        let (after, sited_a) = sited(&s, placed.clone(), 10.0).unwrap();
        assert!(apart(&s, &after, 10.0, 6.0).unwrap().is_empty());
        assert!(sited_a.moved > 0);
        assert_eq!(after.len() as u32 + sited_a.left_out, placed.len() as u32);
        assert!(after.iter().all(|p| p.tries < rule.tries));
        // The same run again.
        assert_eq!(sited(&s, placed, 10.0).unwrap(), (after, sited_a));
    }

    #[test]
    fn a_relay_placed_at_a_point_is_not_moved() {
        let rule = Siting {
            margin_db: 6.0,
            tries: 10,
        };
        let s = thin(Some(rule)).point("far", RoleSpec::Relay, 90_000.0, 0.0);
        let (after, _) = sited(&s, s.placed().unwrap(), 10.0).unwrap();
        let far = after.iter().find(|p| p.name.is_some()).unwrap();
        assert_eq!((far.xy.x, far.tries), (90_000.0, 0));
    }
}
