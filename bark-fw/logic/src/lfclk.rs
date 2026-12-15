//! The tolerances of the node's 32.768 kHz clock, ppm, stated once: its
//! crystal's and its RC oscillator's (`bark_image::lfclk` starts it on
//! one or the other).
//!
//! No note on the board names its crystal, so the node takes the bound
//! that holds whatever part is fitted, [`CRYSTAL_BOUND_PPM`]. Against an
//! NTP-kept host at room temperature (`bark-fw/scripts/checks.py`,
//! `rates`) every board measured ran fast: a89b, b41e, f308 and c367 by
//! 109 to 135 ppm (±6 to ±25) over 1.5 to 6 h a run, 2026-12-13 to 15;
//! 9654 by 75 and 84 ppm (±15) over 3 minutes a run, 2026-12-15. That is
//! far beyond a 32.768 kHz crystal's own ±20 ppm at 25 °C, probably the
//! board's load on it (roadmap D230), and alike from board to board:
//! the long runs lie within 26 ppm of each other.

/// The crystal's tolerance as a bound that holds whatever part is fitted,
/// ppm: the most the nRF52840 Product Specification lets the crystal of
/// a BLE stack be (32.768 kHz crystal oscillator, fTOL,LFXO,BLE), as the
/// BLE controller is told it and as the time of day is kept on it.
pub const CRYSTAL_BOUND_PPM: u32 = 250;

/// The RC oscillator's tolerance, calibrated every 4 s and at least
/// every 8 s as the MPSL recommends, ppm (Product Specification, LFRC).
pub const RC_CALIBRATED_PPM: u32 = 500;
