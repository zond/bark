//! The external SPI NOR flash, a Zetta ZD25WQ16B
//! (`docs/external-flash-2026-11-06.md`), through its driver
//! (`bark_image::ext_flash`), on its pins.

use bark_image::ext_flash::{BitBang, Chip as Driver};
use embassy_nrf::gpio::{Input, Level, Output, OutputDrive, Pull};

use crate::{Cycles, Flash};

/// The chip on its pins.
pub type Chip =
    Driver<BitBang<Output<'static>, Output<'static>, Output<'static>, Input<'static>, Cycles>>;

/// WP# and HOLD# held high: the board has no pull-ups on them, a low WP#
/// locks the status register and a low HOLD# pauses a command. Dropped,
/// each pin is disconnected.
pub struct Held(#[allow(dead_code)] [Output<'static>; 2]);

/// The chip on `pins`, not yet asked whether it is there
/// (`Chip::init`), and its two pins held.
///
/// Call only while the switched rail that feeds the chip is up, and has
/// been for `bark_image::ext_flash::RAIL_SETTLE_US`: a pin driven high
/// into an unpowered chip feeds it through its protection diodes.
pub fn on(pins: Flash) -> (Chip, Held) {
    let held = Held([
        Output::new(pins.io2, Level::High, OutputDrive::Standard),
        Output::new(pins.io3, Level::High, OutputDrive::Standard),
    ]);
    let chip = Driver::new(BitBang {
        cs: Output::new(pins.cs, Level::High, OutputDrive::Standard),
        clk: Output::new(pins.sck, Level::Low, OutputDrive::Standard),
        di: Output::new(pins.io0, Level::Low, OutputDrive::Standard),
        // DO floats while the chip sleeps; pulled down, the input stays at
        // a rail, and the pull costs current only while the chip drives a
        // one.
        dout: Input::new(pins.io1, Pull::Down),
        delay: Cycles,
    });
    (chip, held)
}
