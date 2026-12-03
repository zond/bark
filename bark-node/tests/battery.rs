//! A node's battery from its board's readings (`bark_node::battery`): the
//! low level and the high one, the calibration by a rested full cell, and
//! the drain it learns and keeps.

use bark_node::battery::{
    battery_percent, cell_mv, Battery, BatteryLevels, Kept, BATTERY_CHARGED_AFTER, BATTERY_FULL_MV,
};
use bark_node::drain::{Running, SAMPLE, TIME_CONSTANT};
use bark_proto::status;
use bark_proto::store::Role;
use bark_proto::{Duration, Instant};

const LEVELS: BatteryLevels = BatteryLevels::DESIGN;

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn on_battery() -> (Battery, Instant) {
    let mut b = Battery::at_boot(Kept::default(), Some(LEVELS), None);
    b.power(false, Instant::ZERO);
    (b, Instant::ZERO)
}

/// A battery long enough on the charger to be full, then unplugged.
fn charged() -> (Battery, Instant) {
    let mut b = Battery::at_boot(Kept::default(), Some(LEVELS), None);
    b.power(true, Instant::ZERO);
    let now = Instant::ZERO + BATTERY_CHARGED_AFTER + secs(60);
    b.power(false, now);
    (b, now)
}

/// What a board that reads 2.9 % low reads for a calibrated `mv`.
fn low_board(mv: u16) -> u16 {
    (u32::from(mv) * 971 / 1000) as u16
}

/// Low at or below the low level, and until a reading at or above the
/// high one or external power (spec "Sleepy nodes").
#[test]
fn it_is_low_from_the_low_level_to_the_high_one() {
    let (mut b, now) = on_battery();
    let low = |b: &mut Battery, mv| b.read(mv, None, now).expect("on battery").low;
    assert!(!low(&mut b, LEVELS.low_mv + 100));
    assert!(low(&mut b, LEVELS.low_mv));
    assert!(low(&mut b, LEVELS.high_mv - 1));
    assert!(!low(&mut b, LEVELS.high_mv));
    assert!(low(&mut b, LEVELS.low_mv - 50));
    b.power(true, now);
    assert_eq!(b.read(LEVELS.low_mv, None, now), None, "the charger's");
    b.power(false, now);
    assert!(!low(&mut b, LEVELS.high_mv - 1));
}

/// A node its battery turned sleepy boots low, whatever it reads until
/// it reads high; one without levels never is.
#[test]
fn it_boots_low_if_its_battery_had_turned_it_sleepy() {
    let by_battery = Some(Role::Sleepy { by_battery: true });
    let mut b = Battery::at_boot(Kept::default(), Some(LEVELS), by_battery);
    b.power(false, Instant::ZERO);
    assert!(b.read(LEVELS.high_mv - 1, None, Instant::ZERO).unwrap().low);
    assert!(!b.read(LEVELS.high_mv, None, Instant::ZERO).unwrap().low);
    for role in [
        None,
        Some(Role::Relay),
        Some(Role::Sleepy { by_battery: false }),
    ] {
        let mut b = Battery::at_boot(Kept::default(), Some(LEVELS), role);
        b.power(false, Instant::ZERO);
        assert!(!b.read(LEVELS.high_mv - 1, None, Instant::ZERO).unwrap().low);
    }
    let mut b = Battery::at_boot(Kept::default(), None, by_battery);
    b.power(false, Instant::ZERO);
    let read = b.read(LEVELS.low_mv - 100, None, Instant::ZERO).unwrap();
    assert_eq!((read.low, read.level), (false, status::Battery::Low));
    assert_eq!(b.left_as(true, Instant::ZERO), None);
}

/// The level its status tells: the charge on the cell's curve, low at or
/// below the low level.
#[test]
fn a_reading_tells_the_charge_left() {
    let (mut b, now) = on_battery();
    let p = battery_percent(3900).unwrap();
    assert_eq!(
        b.read(3900, None, now).unwrap().level,
        status::Battery::Percent(p)
    );
    assert_eq!(b.read(3400, None, now).unwrap().level, status::Battery::Low);
    assert_eq!(b.read(0, None, now), None, "no reading");
}

/// A full cell's first reading after its rest scales the readings: a
/// board that reads 2.9 % low is read as full there, and the levels apply
/// to its scaled readings; a reading within the rest calibrates nothing.
/// The scale is kept, and a battery booted with it reads alike.
#[test]
fn a_rested_full_cell_calibrates_the_readings() {
    let (mut b, unplugged) = charged();
    // Within the rest: not yet a full cell's reading.
    b.read(3900, None, unplugged + secs(1800));
    assert_eq!(b.kept().scale, None);
    b.read(low_board(BATTERY_FULL_MV), None, unplugged + secs(3601));
    let scale = b.kept().scale;
    assert!(scale.is_some_and(|s| s > 33_000), "{scale:?}");
    // Below the low level as read, above it scaled.
    let above = low_board(LEVELS.low_mv) + 15;
    assert!(above < LEVELS.low_mv);
    let now = unplugged + secs(3700);
    assert!(!b.read(above, None, now).unwrap().low);
    // Kept across a reboot.
    let mut back = Battery::at_boot(b.kept(), Some(LEVELS), Some(Role::Relay));
    back.power(false, Instant::ZERO);
    assert!(
        !back.read(above, None, Instant::ZERO).unwrap().low,
        "scaled after the reboot"
    );
    // Low, scaled.
    assert!(
        back.read(low_board(LEVELS.low_mv) - 10, None, Instant::ZERO)
            .unwrap()
            .low
    );
}

/// A reading that would scale by more than the converter's gain error is
/// no full cell's, and calibrates nothing: the readings stay as they are.
#[test]
fn a_calibration_beyond_the_gain_error_is_not_taken() {
    let (mut b, unplugged) = charged();
    let now = unplugged + secs(3601);
    // Scale 1.058: a cell that was not full.
    b.read(3900, None, now);
    assert_eq!(b.kept().scale, None);
    // Low as read, though not if scaled by 1.058.
    assert!(b.read(LEVELS.low_mv - 50, None, now).unwrap().low);
}

/// The reading of `percent` on the cell's curve, as a board that reads
/// 2.9 % low reads it.
fn reading(percent: f32) -> u16 {
    low_board(cell_mv(percent.round() as u8))
}

/// A relay on battery whose cell drains faster than its seed says learns
/// from its readings: after the quiet hour and a sample of 13 h, its
/// estimate moves toward the drain by the weight of a sample, the reading
/// that closed the sample says so, and its time left is the time to the
/// low level. What it learned is kept across a reboot.
#[test]
fn a_relay_on_battery_learns_its_drain() {
    let (mut b, unplugged) = charged();
    let start = unplugged + secs(3601);
    b.read(low_board(BATTERY_FULL_MV), Some(Running::Relay), start);
    let seed = Running::Relay.seed();
    let truth = 1.0;
    let hours = |t: Instant| t.since(start).as_micros() as f32 / 3.6e9;
    let (mut now, mut level, mut steps) = (start, 100.0, 0);
    while level > 60.0 && b.kept().drain.is_none() {
        now += secs(600);
        level = 100.0 - truth * hours(now);
        let read = b.read(reading(level), Some(Running::Relay), now).unwrap();
        steps += usize::from(read.step.is_some_and(|s| s.running == Running::Relay));
    }
    assert_eq!(steps, 1);
    let sample_h = SAMPLE.as_micros() as f32 / 3.6e9;
    // The quiet hour, the sample, and up to a reading's 10 minutes.
    assert!(
        (1.0 + sample_h..1.0 + sample_h + 0.5).contains(&hours(now)),
        "a sample after {} h",
        hours(now)
    );
    let [relay, sleepy] = b.drains();
    let tau_h = TIME_CONSTANT.as_micros() as f32 / 3.6e9;
    let weight = 1.0 - (-sample_h / tau_h).exp();
    let want = seed + weight * (truth - seed);
    assert!((relay - want).abs() < 0.02, "{relay} for {want}");
    assert_eq!(sleepy, Running::Sleepy.seed());
    // The time left, from the last reading's level on the curve.
    let now_level = battery_percent(b.millivolts(reading(level)));
    let left = b.left_as(true, now).unwrap();
    let to_low = (f32::from(now_level.unwrap()) - 20.0) / relay;
    let left_h = left.as_micros() as f32 / 3.6e9;
    assert!((left_h - to_low).abs() < 0.02, "{left_h} h for {to_low} h");
    // Kept across a reboot.
    let back = Battery::at_boot(b.kept(), Some(LEVELS), Some(Role::Relay)).drains()[0];
    assert!(((back - relay) / relay).abs() < 0.012, "{back} for {relay}");
}
