//! `railfall`: how long the switched rail must be down for the external
//! flash to meet a power-up, which the datasheet ensures only below 1 V
//! for at least 300 µs (ZD25WQ16B datasheet, "Power Up/Down and Voltage
//! Drop"). No source gives the rail's fall: its regulator, its switch and
//! its capacitors hold it up, and the chip in standby draws microamperes.
//! The bench loader's drops (`bark_image::boot::cut::RAIL_OFF_MS`) and a
//! power cycle of the chip both need the figure
//! (`docs/chip-silent-2026-12-15.md`).
//!
//! For each time: the chip's write enable latch set, the rail dropped for
//! that time, raised and settled, and the latch read again. Only a
//! power-up clears it meanwhile (datasheet, "Write Disable (WRDI)"), so a
//! clear latch says the chip met one. Each time is tried with the chip's
//! pins low, as the bench loader leaves them, and as the driver leaves
//! them between commands, CS#, WP# and HOLD# high, as a dip on a running
//! board finds them; each pin high feeds the unpowered chip through its
//! protection diodes. DO keeps its pull-down.
//!
//! The rail feeds the radio, the GPS and the screen too (`bark-fw/README.md`,
//! "Radio power"; `docs/external-flash-2026-11-06.md`, "The supply"). On USB
//! only `PWR_EN` can drop it, `PWR_EN AND (PWR_ON OR VBUS)`; the console drops
//! both. While the rail is down the pins into those loads are let go, as
//! at a reset, so that none holds the rail up through a load's diodes;
//! they are given back after. The radio is reset at the end, as after
//! `clock pins`; the GPS and the screen's controller lose what they held,
//! which the console does not use again, and the screen's picture stays.
//! USB, the clock chip and the nRF52840 are not on the rail.

use embassy_nrf::pac::gpio::regs::PinCnf;
use embassy_nrf::pac::gpio::vals::Input;
use embassy_nrf::pac::{P0, P1};
use embassy_time::Timer;

use bark_image::ext_flash::{JEDEC_ID, RAIL_SETTLE_US, WEL};

use crate::clock_chip::{set_rail, Rail};

/// The times tried when none are given, µs: from tPWD up past any fall a
/// rail of a few microfarads under microamperes would plausibly take.
pub const LADDER_US: [u32; 10] = [
    300, 1_000, 3_000, 10_000, 30_000, 100_000, 300_000, 1_000_000, 3_000_000, 10_000_000,
];

/// Most times a command takes.
pub const TIMES_MAX: usize = 12;

/// The longest time taken, µs.
pub const TIME_MAX_US: u32 = 60_000_000;

/// Tries of each time and pin state: near the threshold the outcome may
/// vary.
const TRIES: u32 = 5;

/// A pin, by port and number.
#[derive(Clone, Copy)]
struct Pin(u8, usize);

/// The flash's pins the console drives (`bark_board::Flash`): CS#, CLK,
/// DI, WP#, HOLD#.
const CS: Pin = Pin(1, 15);
const CLK: Pin = Pin(1, 14);
const DI: Pin = Pin(1, 12);
const WP: Pin = Pin(0, 7);
const HOLD: Pin = Pin(0, 5);

/// The pins into the rail's other loads and the board's pull-ups that may
/// sit on it (`bark_board::Radio`, `Eink`, `Gps`, `I2c`): the radio's SPI,
/// NSS, NRESET, BUSY and DIO1; the screen's SPI, CS, D/C, reset, BUSY and
/// front light; the GPS's UART, standby, reset and PPS; the clock chip's
/// SDA and SCL. The radio's DIO3, P0.21, is never driven.
const LOADS: [Pin; 22] = [
    Pin(0, 19),
    Pin(0, 23),
    Pin(0, 22),
    Pin(0, 24),
    Pin(0, 25),
    Pin(0, 17),
    Pin(0, 20),
    Pin(0, 31),
    Pin(0, 29),
    Pin(1, 6),
    Pin(0, 30),
    Pin(0, 28),
    Pin(0, 2),
    Pin(0, 3),
    Pin(1, 11),
    Pin(1, 9),
    Pin(1, 8),
    Pin(1, 2),
    Pin(1, 5),
    Pin(1, 4),
    Pin(0, 26),
    Pin(0, 27),
];

impl Pin {
    fn port(self) -> embassy_nrf::pac::gpio::Gpio {
        match self.0 {
            0 => P0,
            _ => P1,
        }
    }

    fn set(self, high: bool) {
        let p = self.port();
        match high {
            true => p.outset().write(|w| w.set_pin(self.1, true)),
            false => p.outclr().write(|w| w.set_pin(self.1, true)),
        }
    }

    fn cnf(self) -> PinCnf {
        self.port().pin_cnf(self.1).read()
    }

    fn set_cnf(self, cnf: PinCnf) {
        self.port().pin_cnf(self.1).write_value(cnf);
    }
}

/// How the flash's pins stand while the rail is down.
#[derive(Clone, Copy)]
enum Pins {
    /// All low, as the bench loader leaves them.
    Low,
    /// As the driver leaves them between commands: CS#, WP#, HOLD# high,
    /// CLK and DI low.
    Idle,
}

impl Pins {
    fn name(self) -> &'static str {
        match self {
            Pins::Low => "low",
            Pins::Idle => "idle",
        }
    }
}

/// The flash's pins as the driver leaves them between commands.
fn idle() {
    CS.set(true);
    WP.set(true);
    HOLD.set(true);
    CLK.set(false);
    DI.set(false);
}

/// One try: the latch set, the rail down for `t_us` with the pins as
/// `pins` says, up again: the status before and after and the ID after;
/// why not, if the chip was not found at boot or failed.
async fn once(t_us: u32, pins: Pins) -> Result<(u8, u8, [u8; 3]), Stopped> {
    let before = bark_parts::ext_flash::with(|c| c.latch())
        .ok_or(Stopped::NoChip)?
        .map_err(Stopped::Chip)?;
    if before & WEL == 0 {
        return Err(Stopped::NoLatch(before));
    }
    // The loads' pins let go, as at a reset.
    let mut kept = [PinCnf(0); LOADS.len()];
    for (k, pin) in kept.iter_mut().zip(LOADS) {
        *k = pin.cnf();
    }
    // An input, its buffer disconnected, no pull: the reset state.
    let mut free = PinCnf(0);
    free.set_input(Input::Disconnect);
    for pin in LOADS {
        pin.set_cnf(free);
    }
    // The rail first, as the bench loader drops it: CS# taken low on a
    // powered chip would select it.
    set_rail(false);
    match pins {
        Pins::Low => [CS, CLK, DI, WP, HOLD]
            .into_iter()
            .for_each(|p| p.set(false)),
        Pins::Idle => idle(),
    }
    Timer::after_micros(u64::from(t_us)).await;
    set_rail(true);
    Timer::after_micros(u64::from(RAIL_SETTLE_US)).await;
    idle();
    for (k, pin) in kept.iter().zip(LOADS) {
        pin.set_cnf(*k);
    }
    let (after, id) = bark_parts::ext_flash::with(|c| c.latched()).ok_or(Stopped::NoChip)?;
    Ok((before, after, id))
}

/// Why the measurement stopped.
enum Stopped {
    /// No external flash this boot.
    NoChip,
    /// The chip failed to set the latch.
    Chip(bark_image::ext_flash::Error),
    /// Write Enable left this status, the latch clear.
    NoLatch(u8),
}

impl core::fmt::Display for Stopped {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Stopped::NoChip => f.write_str("no external flash this boot"),
            Stopped::Chip(e) => write!(f, "the chip failed: {:?}", e),
            Stopped::NoLatch(s) => write!(f, "the latch did not set, status {:#04x}", s),
        }
    }
}

/// `railfall [t_us ...]`: each time, or [`LADDER_US`], [`TRIES`] times
/// with each pin state; a line a try, one a time and pin state, and
/// `railfall done` at the end, stopped or not.
pub async fn run(times: &[u32]) {
    let times = match times.is_empty() {
        true => &LADDER_US[..],
        false => times,
    };
    // The rail as it stands: each drop drives PWR_EN and PWR_ON low, which
    // takes it down on USB too.
    log::info!(
        "railfall: {} tries of each time and pin state, {}; each drop takes the radio, \
         the GPS and the screen down too, and the radio is reset at the end",
        TRIES,
        Rail
    );
    match ladder(times).await {
        Ok(()) => log::info!("railfall done"),
        Err(why) => log::warn!("railfall done: stopped, {}", why),
    }
}

async fn ladder(times: &[u32]) -> Result<(), Stopped> {
    for &t_us in times {
        for pins in [Pins::Low, Pins::Idle] {
            let mut ups = 0;
            for k in 1..=TRIES {
                let (before, after, id) = once(t_us, pins).await?;
                let up = after & WEL == 0;
                ups += u32::from(up);
                log::info!(
                    "railfall t_us={} pins={} k={} before={:#04x} after={:#04x} id={:02x}{:02x}{:02x} id_ok={} power_up={}",
                    t_us,
                    pins.name(),
                    k,
                    before,
                    after,
                    id[0],
                    id[1],
                    id[2],
                    u8::from(id == JEDEC_ID),
                    u8::from(up)
                );
            }
            log::info!(
                "railfall t_us={} pins={} power_ups={}/{}",
                t_us,
                pins.name(),
                ups,
                TRIES
            );
        }
    }
    Ok(())
}
