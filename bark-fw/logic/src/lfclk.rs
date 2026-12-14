//! The tolerances of the node's 32.768 kHz clock, ppm, stated once: its
//! crystal's and its RC oscillator's (`bark_image::lfclk` starts it on
//! one or the other).
//!
//! No note on the board names its crystal. A 32.768 kHz crystal of its
//! size, the NDK NX2012SE, holds ±20 ppm at 25 °C, and slows by up to
//! 0.04 ppm/°C² away from a turnover of 20 to 30 °C (datasheet MU01260;
//! `docs/node.md`, "The board's clock chip"): [`CRYSTAL_PPM`], where a
//! figure of the part is wanted. Where a bound must hold whatever part
//! is fitted, the node takes [`CRYSTAL_BOUND_PPM`].
//!
//! On boards a89b and 3112, at room temperature, the node's crystal ran
//! within about 10 ppm of the host's clock (`docs/clock-probe-2026-12-13.md`,
//! the node against the clock chip and the chip against the host). The
//! chip ran 3 178 to 7 015 ppm fast of the node on the boards measured
//! to 2026-12-14: that is the clock chip's own crystal, not the node's.

/// The crystal's tolerance at 25 °C, ppm: that of a crystal of the
/// board's size (above), not of the fitted part.
pub const CRYSTAL_PPM: u32 = 20;

/// The crystal's tolerance as a bound that holds whatever part is fitted,
/// ppm: the most the nRF52840 Product Specification lets the crystal of
/// a BLE stack be (32.768 kHz crystal oscillator, fTOL,LFXO,BLE), as the
/// BLE controller is told it and as the time of day is kept on it.
pub const CRYSTAL_BOUND_PPM: u32 = 250;

/// The RC oscillator's tolerance, calibrated every 4 s and at least
/// every 8 s as the MPSL recommends, ppm (Product Specification, LFRC).
pub const RC_CALIBRATED_PPM: u32 = 500;
