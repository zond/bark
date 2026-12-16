//! The external SPI NOR flash, a Zetta ZD25WQ16B
//! (`docs/external-flash-2026-11-06.md`), through its driver
//! (`bark_image::ext_flash`), on its pins.

use bark_image::ext_flash::{BitBang, Chip as Driver};
use embassy_nrf::gpio::{Input, Level, Output, OutputDrive, Pull};

use crate::{Cycles, Flash};

/// The chip's bus on its pins.
pub type Bus = BitBang<Output<'static>, Output<'static>, Output<'static>, Input<'static>, Cycles>;

/// The chip on its pins.
pub type Chip = Driver<Bus>;

/// WP# and HOLD# held high: the board has no pull-ups on them, a low WP#
/// locks the status register and a low HOLD# pauses a command. Dropped,
/// each pin is disconnected.
pub struct Held([Output<'static>; 2]);

impl Held {
    /// Drive both to `level`: low while the chip's rail is down, so that
    /// they do not feed it through its protection diodes (a bench loader's
    /// dropped rail, `bark_image::boot::cut`).
    pub fn drive(&mut self, level: Level) {
        for pin in &mut self.0 {
            pin.set_level(level);
        }
    }
}

/// The chip on `pins`, not yet asked whether it is there
/// (`Chip::init`), and its two pins held.
///
/// Call only while the switched rail that feeds the chip is up, and has
/// been for `bark_image::ext_flash::RAIL_SETTLE_US`: a pin driven high
/// into an unpowered chip feeds it through its protection diodes.
pub fn on(pins: Flash) -> (Chip, Held) {
    let (bus, held) = bus(pins);
    (Driver::new(bus), held)
}

/// The bus [`on`] puts the chip on, and the two pins it holds: for a
/// driver on a bus that wraps it.
pub fn bus(pins: Flash) -> (Bus, Held) {
    let held = Held([
        Output::new(pins.io2, Level::High, OutputDrive::Standard),
        Output::new(pins.io3, Level::High, OutputDrive::Standard),
    ]);
    let bus = BitBang {
        cs: Output::new(pins.cs, Level::High, OutputDrive::Standard),
        clk: Output::new(pins.sck, Level::Low, OutputDrive::Standard),
        di: Output::new(pins.io0, Level::Low, OutputDrive::Standard),
        // DO floats while the chip sleeps; pulled down, the input stays at
        // a rail, and the pull costs current only while the chip drives a
        // one.
        dout: Input::new(pins.io1, Pull::Down),
        delay: Cycles,
    };
    (bus, held)
}
