//! Each node's radio environment (`scenario::Noise`): the noise it hears
//! on each channel, as a rise over the thermal floor drawn once per node
//! and channel. A node's reception, its sensitivity, its RSSI readings and
//! an observer's busy threshold use its own; the link table's cut-off stays
//! against the thermal floor, so that no link a quiet node could use is
//! left out. The run's events read it and add none.

use crate::links::Site;
use crate::phy::{self, Floor};
use crate::rng::{normal_at, stream_seed, Purpose};
use crate::scenario;
use crate::sim::Sim;
use bark_proto::radio::CHANNELS;

const N: usize = CHANNELS as usize;

/// The noise at every node on every channel.
pub(crate) struct Noise {
    /// By node and channel.
    floor: Vec<[Floor; N]>,
    /// The node's own rise, before its channels' offsets.
    node_db: Vec<f64>,
}

impl Noise {
    /// The noise of the nodes placed at `sites`, over a thermal floor of
    /// `floor_dbm`, each drawn by its key in `places`
    /// (`PlacedNode::place_key`).
    pub(crate) fn new(
        spec: &scenario::Noise,
        sites: &[Site],
        places: &[u64],
        seed: u64,
        floor_dbm: f64,
    ) -> Result<Noise, String> {
        let means = [
            spec.mean_db,
            spec.indoor_mean_db.unwrap_or(spec.mean_db),
            spec.outdoor_mean_db.unwrap_or(spec.mean_db),
            spec.rooftop_mean_db.unwrap_or(spec.mean_db),
        ];
        let sigmas = [spec.sigma_db, spec.channel_sigma_db];
        if means
            .iter()
            .chain(&sigmas)
            .any(|&x| !(x >= 0.0 && x.is_finite()))
        {
            return Err(format!(
                "[noise]: every figure is a dB at or above 0: {spec:?}"
            ));
        }
        let node_seed = stream_seed(seed, Purpose::Noise, 0);
        let channel_seed = stream_seed(seed, Purpose::Noise, 1);
        let mut noise = Noise {
            floor: Vec::with_capacity(sites.len()),
            node_db: Vec::with_capacity(sites.len()),
        };
        for (i, site) in sites.iter().enumerate() {
            let i = places[i];
            let mean = match site {
                Site::Indoor => means[1],
                Site::Outdoor => means[2],
                Site::Rooftop => means[3],
            };
            let node = truncated(node_seed, i, mean, spec.sigma_db);
            let rise: [f64; N] = core::array::from_fn(|c| {
                if spec.channel_sigma_db == 0.0 {
                    return node;
                }
                let offset = spec.channel_sigma_db * normal_at(channel_seed, i, c as u64);
                (node + offset).max(0.0)
            });
            noise.floor.push(rise.map(|rise_db| Floor {
                rise_db,
                mw: phy::mw(floor_dbm + rise_db),
            }));
            noise.node_db.push(node);
        }
        Ok(noise)
    }

    /// Node `b`'s noise on channel `c`.
    pub(crate) fn at(&self, b: u32, c: u8) -> Floor {
        self.floor[b as usize][c as usize]
    }

    /// Node `b`'s rise before its channels' offsets, dB: for what is told
    /// of a link without its channel.
    pub(crate) fn node_db(&self, b: u32) -> f64 {
        self.node_db[b as usize]
    }
}

impl Sim {
    /// Node `b`'s sensitivity on channel `c`, dBm.
    pub(crate) fn sens_at(&self, b: u32, c: u8) -> f64 {
        self.sens_dbm + self.noise.at(b, c).rise_db
    }

    /// Node `b`'s sensitivity before its channels' offsets, dBm: for
    /// whether a link reaches it, told without a channel.
    pub(crate) fn sens_of(&self, b: u32) -> f64 {
        self.sens_dbm + self.noise.node_db(b)
    }
}

/// A normal of `mean` and `sigma` kept between 0 and `mean + 3 sigma`, by
/// drawing again: the `i`-th node's from `seed`. With `mean` at or above
/// 0, half the draws or more are kept.
fn truncated(seed: u64, i: u64, mean: f64, sigma: f64) -> f64 {
    if sigma == 0.0 {
        return mean;
    }
    for k in 0..1000 {
        let x = mean + sigma * normal_at(seed, i, k);
        if (0.0..=mean + 3.0 * sigma).contains(&x) {
            return x;
        }
    }
    mean
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(n: usize, tries: u64) -> Vec<u64> {
        (0..n as u64).map(|i| i | tries << 40).collect()
    }

    fn spec(mean: f64, sigma: f64, channel: f64) -> scenario::Noise {
        scenario::Noise {
            mean_db: mean,
            sigma_db: sigma,
            channel_sigma_db: channel,
            ..Default::default()
        }
    }

    #[test]
    fn zero_is_the_thermal_floor_exactly() {
        let floor = -116.5;
        let n = Noise::new(
            &spec(0.0, 0.0, 0.0),
            &[Site::Indoor; 4],
            &[0, 1, 2, 3],
            3,
            floor,
        )
        .unwrap();
        for b in 0..4 {
            for c in 0..CHANNELS {
                assert_eq!(n.at(b, c).rise_db, 0.0);
                assert_eq!(n.at(b, c).mw, phy::mw(floor));
            }
        }
    }

    #[test]
    fn another_place_has_its_own_noise() {
        let sites = [Site::Indoor; 50];
        let at = |tries: u64| {
            Noise::new(&spec(10.0, 6.0, 2.0), &sites, &keys(50, tries), 1, -116.5).unwrap()
        };
        let (first, again, next) = (at(0), at(0), at(1));
        assert!((0..50).all(|b| first.node_db(b) == again.node_db(b)));
        let differ = (0..50).filter(|&b| first.node_db(b) != next.node_db(b));
        assert!(differ.count() > 45);
    }

    #[test]
    fn rises_are_truncated_normals_by_site() {
        let sites: Vec<Site> = (0..30_000).map(|i| Site::ALL[i % 3]).collect();
        let mut s = spec(4.0, 3.0, 0.0);
        s.rooftop_mean_db = Some(10.0);
        let n = Noise::new(&s, &sites, &keys(sites.len(), 0), 1, -116.5).unwrap();
        for (site, mean) in [(Site::Outdoor, 4.0), (Site::Rooftop, 10.0)] {
            let xs: Vec<f64> = (0..sites.len())
                .filter(|&i| sites[i] == site)
                .map(|i| n.node_db(i as u32))
                .collect();
            assert!(xs.iter().all(|&x| (0.0..=mean + 9.0).contains(&x)));
            let m = xs.iter().sum::<f64>() / xs.len() as f64;
            // A normal cut at a and b moves its mean by
            // σ (φ(α) − φ(β)) / (Φ(β) − Φ(α)): N(4, 3) cut at 0 and 13
            // by +0.53 dB, N(10, 3) at 0 and 19 by −0.01.
            let want = if mean == 4.0 { 4.53 } else { 9.99 };
            assert!((m - want).abs() < 0.1, "{site:?}: mean {m}");
        }
        // Channels apart from their node, never below 0, the same each time.
        let n2 = Noise::new(
            &spec(2.0, 0.0, 2.0),
            &sites[..100],
            &keys(100, 0),
            1,
            -116.5,
        )
        .unwrap();
        let again = Noise::new(
            &spec(2.0, 0.0, 2.0),
            &sites[..100],
            &keys(100, 0),
            1,
            -116.5,
        )
        .unwrap();
        let mut differ = 0;
        for b in 0..100 {
            assert_eq!(n2.node_db(b), 2.0);
            for c in 0..CHANNELS {
                assert!(n2.at(b, c).rise_db >= 0.0);
                assert_eq!(n2.at(b, c).rise_db, again.at(b, c).rise_db);
                differ += usize::from(n2.at(b, c).rise_db != n2.at(b, 0).rise_db);
            }
        }
        assert!(differ > 1000);
        assert!(Noise::new(&spec(-1.0, 0.0, 0.0), &sites[..1], &[0], 1, -116.5).is_err());
    }
}
