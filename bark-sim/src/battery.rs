//! Each node's battery, and the grid's outages that take USB power away
//! (`scenario::Battery`, spec "Nodes").
//!
//! On USB a cell charges at the charger's current less the load; on
//! battery it drains at the radio's currents of `bark_proto::sniff` for
//! the time the metrics counted in each radio state, the GPS's while it
//! runs (`gps.rs`), and a board current by role. The metrics count from
//! the settle time, so outages must begin after it. Once a minute the
//! driver reports a node on battery its cell's reading on the cell's
//! curve, off by its converter's gain error (`Platform::Battery`).

use crate::metrics::NodeMetrics;
use crate::rng::{Purpose, Stream};
use crate::scenario::Battery;
use crate::sim::{secs, Ev, Sim};
use bark_proto::gps::GPS_CURRENT_UA;
use bark_proto::sniff::{RX_CURRENT_UA, SNIFF_CURRENT_NA, TX_CURRENT_UA};
use bark_proto::{Event, Instant, Platform};

/// The cell's reading, V, at charge `soc`, 0 to 1: the core's curve
/// (`bark_node::battery::cell_mv`), straight between its whole percents.
pub fn cell_v(soc: f64) -> f64 {
    use bark_node::battery::cell_mv;
    let x = soc.clamp(0.0, 1.0) * 100.0;
    let i = (x.floor() as u8).min(99);
    let (lo, hi) = (f64::from(cell_mv(i)), f64::from(cell_mv(i + 1)));
    (lo + (hi - lo) * (x - f64::from(i))) / 1000.0
}

/// One node's cell.
struct Cell {
    /// Its capacity, mAh.
    capacity: f64,
    /// Its charge at the last reading, mAh.
    charge: f64,
    /// What its radio and GPS had drawn by the last reading, µA·µs.
    drawn: f64,
    /// Its reading's gain: 1 for a true reading.
    gain: f64,
    /// Whether it ever ran flat.
    flat: bool,
}

/// The cells and the outages.
pub(crate) struct BatteryModel {
    p: Battery,
    cells: Vec<Cell>,
    /// The nodes the outage under way took USB from.
    unplugged: Vec<u32>,
    /// The series written by `bark-sim --battery FILE`.
    rows: String,
    /// Turns to sleepy and to relay so far.
    turns: [u64; 2],
}

/// The series' columns (`Sim::battery_row`). Charges are shares of the
/// cell, by placement: relays and people's nodes; airtimes are by kind
/// (`metrics::TypeAirtime`), s.
const HEADER: &str = "t_s,usb,relays,leaving,relays_on_battery,sleepy,anchorless,\
relay_charge_mean,relay_charge_min,people_charge_mean,people_charge_p10,people_charge_min,\
flat,to_sleepy,to_relay,heartbeat_s,beat_s,reach_s,anchorless_s,answer_s,ack_s,data_s,long_data_s\n";

impl Sim {
    /// Draw every node's cell and schedule the readings and outages.
    pub(crate) fn battery_setup(&mut self, p: &Battery, seed: u64) -> Result<(), String> {
        if !p.on {
            return Ok(());
        }
        if p.capacity_mah <= 0.0 || p.read_s <= 0.0 {
            return Err("battery: capacity and reading interval must be positive".into());
        }
        let settle = self.settle.as_micros() as f64 / 1e6;
        for w in &p.outages {
            if w[0] < settle || w[1] <= w[0] {
                return Err(format!(
                    "battery: outage {w:?} must begin after the settle time, {settle} s, and end after it begins"
                ));
            }
        }
        let n = self.node_count();
        let draw = |r: &mut Stream, [lo, hi]: [f64; 2]| lo + (hi - lo) * r.uniform();
        let cells = (0..n as u32)
            .map(|i| {
                let mut r = Stream::new(seed, Purpose::Battery, i as u64);
                let capacity = p.capacity_mah * draw(&mut r, p.cell);
                let start = if self.nodes[i as usize].power.external {
                    p.charge_on_usb
                } else {
                    p.charge_on_battery
                };
                let charge = capacity * draw(&mut r, start);
                let gain = 1.0 + p.gain_error * (2.0 * r.uniform() - 1.0);
                Cell {
                    capacity,
                    charge,
                    drawn: 0.0,
                    gain,
                    flat: false,
                }
            })
            .collect();
        self.battery = Some(BatteryModel {
            p: p.clone(),
            cells,
            unplugged: Vec::new(),
            rows: HEADER.to_string(),
            turns: [0; 2],
        });
        for w in &p.outages {
            self.push(Instant::ZERO + secs(w[0]), Ev::Grid(false));
            self.push(Instant::ZERO + secs(w[1]), Ev::Grid(true));
        }
        self.push(self.settle, Ev::Battery);
        Ok(())
    }

    /// The grid goes down, taking USB from every node on it, or comes back.
    pub(crate) fn grid(&mut self, on: bool) {
        let on_usb: Vec<u32> = (0..self.node_count() as u32)
            .filter(|&i| self.nodes[i as usize].power.external)
            .collect();
        let Some(m) = self.battery.as_mut() else {
            return;
        };
        let nodes = if on {
            std::mem::take(&mut m.unplugged)
        } else {
            m.unplugged.clone_from(&on_usb);
            on_usb
        };
        for i in nodes {
            self.set_power(i, on);
        }
    }

    /// Every cell to now, each node on battery read, and a row of the
    /// series.
    pub(crate) fn battery_tick(&mut self) {
        let Some(mut m) = self.battery.take() else {
            return;
        };
        let since = |t: Instant| t.since(self.settle).as_micros() as f64;
        let window = since(self.now);
        let dt_h = m.p.read_s / 3600.0;
        for (i, c) in m.cells.iter_mut().enumerate() {
            let on = self.gps_on_us(i as u32) + self.relay_gps_on_us(i as u32);
            let gps = on as f64 * GPS_CURRENT_UA as f64;
            let drawn = radio_ua_us(&self.metrics.nodes[i], window) + gps;
            let board = if self.relay(i as u32).sleepy() {
                m.p.sleepy_ua
            } else {
                m.p.relay_ua
            };
            // µA·µs to mAh.
            let used = (drawn - c.drawn) / 3.6e12 + board * dt_h / 1e3;
            c.drawn = drawn;
            if !self.nodes[i].alive {
                continue;
            }
            if self.nodes[i].power.external {
                c.charge = (c.charge + m.p.charge_ma * dt_h - used).min(c.capacity);
            } else {
                c.charge = (c.charge - used).max(0.0);
                c.flat |= c.charge == 0.0;
            }
        }
        let readings: Vec<(u32, u16)> = m
            .cells
            .iter()
            .enumerate()
            .filter(|&(i, _)| !self.nodes[i].power.external && self.nodes[i].alive)
            .map(|(i, c)| {
                let v = cell_v(c.charge / c.capacity) * c.gain;
                (i as u32, (v * 1000.0).round() as u16)
            })
            .collect();
        let next = self.now + secs(m.p.read_s);
        // Put back first: a reading may turn a node, which is counted.
        self.battery = Some(m);
        for (i, millivolts) in readings {
            let local = self.nodes[i as usize].clock.local(self.now);
            let b = &mut self.nodes[i as usize].power.battery;
            let running = b.running(&self.relays[i as usize]);
            if let Some(r) = b.read(millivolts, running, local) {
                let (level, low) = (r.level, r.low);
                self.deliver(i, Event::Platform(Platform::Battery { level, low }));
            }
            self.battery_kept(i);
        }
        let mut m = self.battery.take().expect("put back");
        self.battery_row(&mut m);
        self.battery = Some(m);
        self.push(next, Ev::Battery);
    }

    /// What `node`'s battery read at the last reading, millivolts, as its
    /// driver hands it over; `None` without cells in the run.
    pub(crate) fn millivolts(&self, node: u32) -> Option<u16> {
        let c = self.battery.as_ref()?.cells.get(node as usize)?;
        Some((cell_v(c.charge / c.capacity) * c.gain * 1000.0).round() as u16)
    }

    /// A trace of a core about its role (`Trace::Role`).
    pub(crate) fn battery_turn(&mut self, sleepy: bool) {
        if let Some(m) = self.battery.as_mut() {
            m.turns[usize::from(!sleepy)] += 1;
        }
    }

    fn battery_row(&self, m: &mut BatteryModel) {
        let mut relays = (0u32, 0u32, 0u32);
        let (mut sleepy, mut anchorless) = (0u32, 0u32);
        let (mut rc, mut sc) = (Vec::new(), Vec::new());
        let mut air = [0u64; 8];
        for (i, c) in m.cells.iter().enumerate() {
            let a = &self.metrics.nodes[i].airtime_by_type;
            for (k, us) in [
                a.heartbeat_us,
                a.beat_us,
                a.reach_us,
                a.anchorless_us,
                a.answer_us,
                a.ack_us,
                a.data_us,
                a.long_data_us,
            ]
            .into_iter()
            .enumerate()
            {
                air[k] += us;
            }
            if !self.nodes[i].alive {
                continue;
            }
            let r = self.relay(i as u32);
            let share = c.charge / c.capacity;
            if (i as u32) < self.relays() {
                rc.push(share);
            } else {
                sc.push(share);
            }
            if r.sleepy() {
                sleepy += 1;
                anchorless += u32::from(r.in_anchorless_mode());
            } else {
                relays.0 += 1;
                relays.1 += u32::from(r.leaving());
                relays.2 += u32::from(!self.nodes[i].power.external);
            }
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        sc.sort_by(f64::total_cmp);
        let min = |v: &[f64]| v.iter().copied().fold(f64::NAN, f64::min);
        let p10 = sc.get(sc.len() / 10).copied().unwrap_or(f64::NAN);
        let flat = m.cells.iter().filter(|c| c.flat).count();
        let usb = self.nodes.iter().filter(|st| st.power.external).count();
        let s = |us: u64| us as f64 / 1e6;
        m.rows.push_str(&format!(
            "{:.0},{usb},{},{},{},{sleepy},{anchorless},{:.4},{:.4},{:.4},{:.4},{:.4},{flat},{},{},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1}\n",
            self.now.as_micros() as f64 / 1e6,
            relays.0,
            relays.1,
            relays.2,
            mean(&rc),
            min(&rc),
            mean(&sc),
            p10,
            min(&sc),
            m.turns[0],
            m.turns[1],
            s(air[0]),
            s(air[1]),
            s(air[2]),
            s(air[3]),
            s(air[4]),
            s(air[5]),
            s(air[6]),
            s(air[7]),
        ));
    }

    /// The series of the cells and roles, if the scenario has batteries.
    pub fn battery_csv(&self) -> Option<&str> {
        self.battery.as_ref().map(|m| m.rows.as_str())
    }
}

/// The charge `node`'s radio has drawn since the settle time, `window`
/// µs long, at the currents of `bark_proto::sniff`, µA·µs.
fn radio_ua_us(node: &NodeMetrics, window: f64) -> f64 {
    let tx = node.settled_airtime_us as f64;
    let sniff = node.sniff_us.saturating_sub(node.sniff_rx_us) as f64;
    let listen = (window - sniff - tx).max(0.0);
    listen * RX_CURRENT_UA as f64
        + sniff * SNIFF_CURRENT_NA as f64 / 1e3
        + tx * TX_CURRENT_UA as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The curve rises with the charge, passes through the core's whole
    /// percents, and puts the design's levels at 20 and 30 %
    /// (`BatteryLevels::DESIGN`).
    #[test]
    fn the_curve_and_the_levels() {
        let mv = |soc: f64| (cell_v(soc) * 1000.0).round() as u16;
        assert!((0..1000).all(|i| cell_v(i as f64 / 1000.0) < cell_v((i + 1) as f64 / 1000.0)));
        assert_eq!(mv(1.0), bark_node::battery::BATTERY_FULL_MV);
        let levels = bark_node::battery::BatteryLevels::DESIGN;
        assert_eq!(mv(0.2), levels.low_mv);
        assert_eq!(mv(0.3), levels.high_mv);
    }
}
