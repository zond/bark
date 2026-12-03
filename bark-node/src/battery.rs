//! What a node knows of its battery: its readings and their calibration,
//! the cell's curve, the levels between which a fixed relay on battery
//! relays, and how fast the cell drains (`drain.rs`). The core is told
//! what comes of a reading, the charge left and whether the battery is
//! low ([`bark_proto::Platform::Battery`]); the role that follows is its
//! own (spec "Sleepy nodes").

use crate::drain::{Drain, Running, Step};
use bark_proto::status;
use bark_proto::store::Role;
use bark_proto::{Duration, Instant, Relay};

/// A calibrated battery reading, millivolts, at which a fixed relay on
/// battery turns sleepy, `low`, and at which a node its battery turned
/// sleepy relays again, `high` (spec "Sleepy nodes").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatteryLevels {
    /// Turn sleepy at or below this.
    pub low_mv: u16,
    /// Relay again at or above this.
    pub high_mv: u16,
}

impl BatteryLevels {
    /// The cell's curve at [`BATTERY_LOW_PERCENT`] and
    /// [`BATTERY_HIGH_PERCENT`], 3504 and 3611 mV. The gap is many times
    /// the readings' noise and the few millivolts a change of load moves
    /// them, so the role does not flap.
    pub const DESIGN: BatteryLevels = BatteryLevels {
        low_mv: cell_mv(BATTERY_LOW_PERCENT),
        high_mv: cell_mv(BATTERY_HIGH_PERCENT),
    };

    /// Whether a node may start swapping in a new image (spec
    /// "Implementation notes"). `millivolts` is a calibrated reading; 0, no
    /// reading yet, is below the low level.
    pub fn swap_allowed(self, external_power: bool, millivolts: u16) -> bool {
        external_power || millivolts > self.low_mv
    }
}

/// What a calibrated reading of a full cell is, millivolts: the curve's
/// 100 % (node.md "The battery"). The curve and the calibration so share one
/// scale, the board's whose run fitted the curve; a board calibrated to
/// it also has its lighter load's higher reading scaled away near full.
pub const BATTERY_FULL_MV: u16 = cell_mv(100);

/// The charge at the low level, percent: a fixed relay keeps a fifth of
/// its cell for its owner when it turns sleepy (spec "Sleepy nodes").
pub const BATTERY_LOW_PERCENT: u8 = 20;

/// The charge at which a node its battery turned sleepy relays again.
pub const BATTERY_HIGH_PERCENT: u8 = 30;

/// The cell's curve, charge left in millionths of a percent against `u`,
/// mV above [`CURVE_FROM_MV`]: `[a, b, c]` of a + b·u + c·u², that is
/// 5 % + 60 %/V + 66 %/V². A least-squares fit to the T-Echo cell's
/// discharge at a constant 35.4 mA, its readings at 3 % and above
/// (`docs/data/discharge-f4f5-2026-11-11.csv`, reproduced by
/// `bark-fw/scripts/discharge.py`; `docs/discharge-2026-11-11.md`),
/// rounded to two figures, which costs nothing: against the run's 131
/// samples it is within 1.1 % rms and 3.1 % at most, the ADC's 1.76 mV
/// step being 0.1 to 0.3 % of the charge.
const CURVE: [i64; 3] = [5_000_000, 60_000, 66];

/// The curve's origin, mV.
const CURVE_FROM_MV: i64 = 3300;

/// A whole percent in [`CURVE`]'s units.
const PERCENT: i64 = 1_000_000;

/// How much of its charge the cell has left at reading `mv`, calibrated,
/// in whole percent, on the cell's curve ([`CURVE`]), 0 to 100.
pub const fn cell_percent(mv: u16) -> u8 {
    let [a, b, c] = CURVE;
    let u = mv as i64 - CURVE_FROM_MV;
    // Below its lowest point the parabola rises again; it is below 0 there.
    if b + 2 * c * u <= 0 {
        return 0;
    }
    let p = a + b * u + c * u * u;
    if p <= 0 {
        0
    } else if p >= 100 * PERCENT {
        100
    } else {
        ((p + PERCENT / 2) / PERCENT) as u8
    }
}

/// The reading, mV, at which the cell has `percent` of its charge left:
/// the inverse of [`cell_percent`], rounded to the millivolt.
pub const fn cell_mv(percent: u8) -> u16 {
    let [a, b, c] = CURVE;
    let p = (if percent > 100 { 100 } else { percent }) as i64 * PERCENT;
    let root = (b * b + 4 * c * (p - a)) as u64;
    let u = (root.isqrt() as i64 - b + c).div_euclid(2 * c);
    (CURVE_FROM_MV + u) as u16
}

/// About how much charge is left at `mv`, a calibrated reading, in percent
/// ([`cell_percent`]); `None` at or below the low level, where a node shows
/// it low rather than a number.
pub const fn battery_percent(mv: u16) -> Option<u8> {
    if mv <= BatteryLevels::DESIGN.low_mv {
        None
    } else {
        Some(cell_percent(mv))
    }
}

/// How long on external power a cell is full: the charger's 500 mA
/// (LILYGO T-Echo, "Electrical Parameters") brings an empty 850 mAh cell
/// to its end voltage within 1.7 h, and its constant-voltage end is
/// assumed to take under 1.3 h more.
pub const BATTERY_CHARGED_AFTER: Duration = Duration::from_secs(3 * 3600);

/// How long a full cell rests on battery before its reading calibrates:
/// in the cell's measured run the charger's lift, some 35 mV beyond what
/// the charge used explains, was gone within 40 minutes
/// (`docs/discharge-2026-11-11.md`).
pub const BATTERY_REST: Duration = Duration::from_secs(3600);

/// A calibration that would scale the readings by more than this,
/// thousandths, is not taken: the SAADC's gain error at gain 1/6 is ±3 %
/// (nRF52840 Product Specification, SAADC), so a reading further off is
/// not of a full cell.
pub const BATTERY_GAIN_BOUND_PERMILLE: u32 = 30;

/// One, in the units of a battery reading's scale: a calibrated reading
/// is the driver's times the scale over this (`store::Stored`).
pub const BATTERY_SCALE_ONE: u32 = 1 << 15;

/// What a node's power says of its cell. Times are whole seconds of the
/// node's clock: half the room of an `Instant` in the node's 1 KiB outside
/// its tables (`docs/core-interface.md`, "Memory"), and a u32 of seconds
/// lasts 136 years.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Charge {
    /// No power reported since the boot: read as on battery, and the
    /// node's role is not yet known.
    Unreported,
    /// On external power since then.
    Usb(u32),
    /// On battery.
    Battery,
    /// On battery after a full charge: its first reading from then is a
    /// full cell's, rested.
    Rested(u32),
}

impl Charge {
    fn secs(t: Instant) -> u32 {
        Self::secs_of(t.since(Instant::ZERO))
    }

    fn secs_of(d: Duration) -> u32 {
        (d.as_micros() / 1_000_000) as u32
    }
}

/// What the node keeps of its battery across a reboot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The scale of the board's readings ([`BATTERY_SCALE_ONE`] is one);
    /// `None` before the first calibration.
    pub scale: Option<u16>,
    /// The drains it learned on battery, a relay's and a sleepy node's,
    /// each as steps from its seed (`drain.rs`).
    pub drain: Option<[i8; 2]>,
}

/// What a reading on battery came to, for the node's core.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// The charge left, as the node's status tells it.
    pub level: status::Battery,
    /// Read at or below the low level since it last read at or above the
    /// high one, or since its external power.
    pub low: bool,
    /// The sample of the drain this reading closed, if it closed one.
    pub step: Option<Step>,
}

/// What the node knows of its battery.
#[derive(Clone, Copy, Debug)]
pub struct Battery {
    /// The levels it turns at; `None` for a board that reads no battery.
    levels: Option<BatteryLevels>,
    low: bool,
    /// The scale of the board's readings; `None` before the first
    /// calibration.
    scale: Option<u16>,
    /// Since when it has been on external power as last reported, or
    /// when on battery its next reading is taken as a full cell's.
    charge: Charge,
    /// The board's last reading on battery, uncalibrated; 0 before the
    /// first.
    last_mv: u16,
    drain: Drain,
}

impl Battery {
    /// At boot, with what the node kept: low if its battery had turned it
    /// sleepy, as `role` kept says, whatever it reads until it reads high
    /// (spec "Sleepy nodes"). Not without levels, which would never read
    /// high.
    pub fn at_boot(kept: Kept, levels: Option<BatteryLevels>, role: Option<Role>) -> Battery {
        Battery {
            levels,
            low: levels.is_some() && role == Some(Role::Sleepy { by_battery: true }),
            scale: kept.scale,
            charge: Charge::Unreported,
            last_mv: 0,
            drain: Drain::from_kept(kept.drain),
        }
    }

    /// What it keeps across a reboot now.
    pub fn kept(&self) -> Kept {
        Kept {
            scale: self.scale,
            drain: self.drain.kept(),
        }
    }

    /// Whether the node was last reported on external power.
    pub fn on_usb(&self) -> bool {
        matches!(self.charge, Charge::Usb(_))
    }

    /// External power was reported, present or not, as the core is told
    /// ([`bark_proto::Platform::Power`]).
    pub fn power(&mut self, external: bool, now: Instant) {
        let s = Charge::secs(now);
        if external != self.on_usb() {
            // The charger holds the cell up, and it settles after.
            self.drain.charged(s);
        }
        self.charge = match (external, self.charge) {
            (true, Charge::Usb(since)) => Charge::Usb(since),
            (true, _) => {
                self.low = false;
                Charge::Usb(s)
            }
            // Long enough on the charger to be full: its first reading
            // after a rest calibrates.
            (false, Charge::Usb(since)) if s >= since + Charge::secs_of(BATTERY_CHARGED_AFTER) => {
                Charge::Rested(s + Charge::secs_of(BATTERY_REST))
            }
            (false, Charge::Usb(_) | Charge::Unreported) => Charge::Battery,
            (false, c) => c,
        };
    }

    /// How `core` runs now, for learning its drain; `None` while it
    /// leaves, which lasts a TTL at most, and while a relay is on
    /// external power or its GPS tracks, whose 29 mA would be taken for
    /// the relay's own drain.
    pub fn running(&self, core: &Relay) -> Option<Running> {
        if core.sleepy() {
            Some(Running::Sleepy)
        } else if self.on_usb() || core.leaving() || core.gps_tracks() {
            None
        } else {
            Some(Running::Relay)
        }
    }

    /// The board's reading `raw_mv`, uncalibrated, with the node running
    /// as `running` ([`Battery::running`]): what to tell the core, nothing
    /// on external power, where the reading is the charger's.
    pub fn read(&mut self, raw_mv: u16, running: Option<Running>, now: Instant) -> Option<Reading> {
        if self.on_usb() || raw_mv == 0 {
            return None;
        }
        self.last_mv = raw_mv;
        let Some(levels) = self.levels else {
            return Some(Reading {
                level: self.level(),
                low: self.low,
                step: None,
            });
        };
        let s = Charge::secs(now);
        if matches!(self.charge, Charge::Rested(t) if s >= t) {
            self.charge = Charge::Battery;
            let scale = u32::from(BATTERY_FULL_MV) * BATTERY_SCALE_ONE / u32::from(raw_mv);
            let bound = BATTERY_SCALE_ONE * BATTERY_GAIN_BOUND_PERMILLE / 1000;
            if scale.abs_diff(BATTERY_SCALE_ONE) <= bound {
                self.scale = Some(scale as u16);
                // The levels before and after it are not comparable.
                self.drain.interrupt(s);
            }
        }
        let millivolts = self.millivolts(raw_mv);
        if millivolts <= levels.low_mv {
            self.low = true;
        } else if millivolts >= levels.high_mv {
            self.low = false;
        }
        let step = self.drain.read(battery_percent(millivolts), running, s);
        Some(Reading {
            level: self.level(),
            low: self.low,
            step,
        })
    }

    /// How long the node can go on: as a relay (`relay`) until its battery
    /// is low, else as a sleepy node until the cell is flat. `None` on
    /// external power and before a reading.
    pub fn left_as(&self, relay: bool, now: Instant) -> Option<Duration> {
        // Without levels it follows their rules, not its drain.
        self.levels?;
        if self.on_usb() || self.last_mv == 0 {
            return None;
        }
        let level = battery_percent(self.millivolts(self.last_mv));
        self.drain.left(level, relay, Charge::secs(now))
    }

    /// The drains learned, a relay's and a sleepy node's, in percent of the
    /// cell an hour.
    pub fn drains(&self) -> [f32; 2] {
        [Running::Relay, Running::Sleepy].map(|r| self.drain.rate(r))
    }

    /// The charge left at its last reading on battery, as the node's
    /// status tells it (spec "Neighbour status").
    fn level(&self) -> status::Battery {
        if self.last_mv == 0 {
            return status::Battery::NotRead;
        }
        match battery_percent(self.millivolts(self.last_mv)) {
            Some(p) => status::Battery::Percent(p),
            None => status::Battery::Low,
        }
    }

    /// A driver's reading, calibrated once there is a calibration.
    pub fn millivolts(&self, raw_mv: u16) -> u16 {
        match self.scale {
            Some(s) => (u32::from(raw_mv) * u32::from(s) / BATTERY_SCALE_ONE) as u16,
            None => raw_mv,
        }
    }

    /// How long `core` can go on as it runs now (spec "Sleepy nodes"):
    /// `None` on external power, before a reading, past the time, and
    /// without battery levels.
    pub fn left(&self, core: &Relay, now: Instant) -> Option<Duration> {
        self.left_as(!core.sleepy() && !core.leaving(), now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_on_the_curve() {
        let levels = BatteryLevels::DESIGN;
        assert_eq!((levels.low_mv, levels.high_mv), (3504, 3611));
        assert_eq!(BATTERY_FULL_MV, 4128);
        assert_eq!(battery_percent(levels.low_mv), None);
        assert_eq!(battery_percent(levels.low_mv + 1), Some(20));
        assert_eq!(battery_percent(levels.high_mv), Some(30));
        assert_eq!(battery_percent(BATTERY_FULL_MV), Some(100));
        assert_eq!(battery_percent(4300), Some(100));
        // The old low level, 3741 mV, is about half the charge.
        assert_eq!(battery_percent(3741), Some(44));
    }

    /// The inverse is the curve's: each percent's reading reads back as
    /// it, and the curve never falls.
    #[test]
    fn the_inverse_and_the_curve_agree() {
        for p in 0..=100 {
            assert_eq!(cell_percent(cell_mv(p)), p, "{p} %");
        }
        assert_eq!(cell_mv(0), 3207);
        assert_eq!(cell_percent(0), 0);
        assert_eq!(cell_percent(3300), 5);
        let mut last = 0;
        for mv in 0..=u16::MAX {
            let p = cell_percent(mv);
            assert!(p >= last, "{mv} mV");
            last = p;
        }
    }

    #[test]
    fn a_swap_waits_for_power_above_the_low_level() {
        let levels = BatteryLevels::DESIGN;
        assert!(!levels.swap_allowed(false, 0));
        assert!(!levels.swap_allowed(false, levels.low_mv));
        assert!(levels.swap_allowed(false, levels.low_mv + 1));
        assert!(levels.swap_allowed(true, 0));
    }
}
