//! Whether USB power is present, from the nRF52840's VBUS detection: the
//! USBREGSTATUS register's VBUSDETECT field, and the USBDETECTED and
//! USBREMOVED events at each change (nRF52840 Product Specification,
//! POWER, USB supply). A node on USB is a relay, and on battery its motion
//! and its battery decide (spec "Nodes", roadmap D71); the LED and the
//! 32 MHz crystal follow it too (`main.rs`).
//!
//! The USB driver enables the two events and its own handler clears them
//! (embassy-nrf `vbus_detect`); the handler here, bound to the same
//! interrupt, only tells the LED's task to read the register again; the
//! node binds its own beside it.

use embassy_nrf::interrupt::typelevel::{Handler, CLOCK_POWER};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;

/// Whether USB power is present now.
pub fn usb() -> bool {
    embassy_nrf::pac::POWER.usbregstatus().read().vbusdetect()
}

/// Raised at every USB power event, for the LED.
pub static FOR_LED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The CLOCK_POWER interrupt, beside the USB driver's handler.
pub struct InterruptHandler;

impl Handler<CLOCK_POWER> for InterruptHandler {
    unsafe fn on_interrupt() {
        FOR_LED.signal(());
    }
}
