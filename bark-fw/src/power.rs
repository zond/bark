//! The power the node reports to its core, and its loop's wake when USB
//! power comes or goes (`bark_parts::power`).

use embassy_nrf::interrupt::typelevel::{Handler, CLOCK_POWER};

/// Built with `BARK_ON_BATTERY=1` for bench work, in a bench-only image:
/// the node reports battery whatever USB says, so that a node on the
/// bench's USB runs sleepy and logs (`scripts/measure.md` step 5). Any
/// other value fails the build.
pub const ON_BATTERY: bool = match option_env!("BARK_ON_BATTERY") {
    None => false,
    Some(v) => {
        assert!(
            matches!(v.as_bytes(), b"1"),
            "BARK_ON_BATTERY is 1 or unset"
        );
        assert!(
            bark_parts::update::BENCH_ONLY,
            "BARK_ON_BATTERY needs BARK_BENCH_ONLY=1"
        );
        true
    }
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
