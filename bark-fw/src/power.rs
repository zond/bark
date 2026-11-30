//! Whether USB power is present, from the nRF52840's VBUS detection: the
//! USBREGSTATUS register's VBUSDETECT field, and the USBDETECTED and
//! USBREMOVED events at each change (nRF52840 Product Specification,
//! POWER, USB supply). A node on USB is a relay, and on battery its motion
//! and its battery decide (spec "Nodes", roadmap D71); the LED and the
//! 32 MHz crystal follow it too (`main.rs`).
//!
//! The USB driver enables the two events and its own handler clears them
//! (embassy-nrf `vbus_detect`); the handler here, bound to the same
//! interrupt, only tells the waiters to read the register again.

use embassy_nrf::interrupt::typelevel::{Handler, CLOCK_POWER};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;

/// Whether USB power is present now.
pub fn usb() -> bool {
    embassy_nrf::pac::POWER.usbregstatus().read().vbusdetect()
}

/// Built with `BARK_ON_BATTERY=1` for bench work: the node reports battery
/// whatever USB says, so that a node on the bench's USB runs sleepy and
/// logs (`scripts/measure.md` step 5).
#[cfg(not(feature = "console"))]
pub const ON_BATTERY: bool = match option_env!("BARK_ON_BATTERY") {
    Some(v) => matches!(v.as_bytes(), b"1"),
    None => false,
};

/// The power the node reports to its core: USB's, or battery for
/// [`ON_BATTERY`].
#[cfg(not(feature = "console"))]
pub fn reported() -> bool {
    usb() && !ON_BATTERY
}

/// Raised at every USB power event for the LED; the node's loop has its
/// own (`node::WAKE`).
pub static FOR_LED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The CLOCK_POWER interrupt, beside the USB driver's handler.
pub struct InterruptHandler;

impl Handler<CLOCK_POWER> for InterruptHandler {
    unsafe fn on_interrupt() {
        #[cfg(not(feature = "console"))]
        crate::node::WAKE.power_changed();
        FOR_LED.signal(());
    }
}
