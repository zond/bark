//! The power the node reports to its core, and its loop's wake when USB
//! power comes or goes (`bark_parts::power`).

use embassy_nrf::interrupt::typelevel::{Handler, CLOCK_POWER};

/// Built with `BARK_ON_BATTERY=1` for bench work: the node reports battery
/// whatever USB says, so that a node on the bench's USB runs sleepy and
/// logs (`scripts/measure.md` step 5).
pub const ON_BATTERY: bool = match option_env!("BARK_ON_BATTERY") {
    Some(v) => matches!(v.as_bytes(), b"1"),
    None => false,
};

/// The power the node reports to its core: USB's, or battery for
/// [`ON_BATTERY`].
pub fn reported() -> bool {
    bark_parts::power::usb() && !ON_BATTERY
}

/// The CLOCK_POWER interrupt, beside the USB driver's handler and the
/// LED's: the node's loop reads the power again.
pub struct Changed;

impl Handler<CLOCK_POWER> for Changed {
    unsafe fn on_interrupt() {
        crate::node::WAKE.power_changed();
    }
}
