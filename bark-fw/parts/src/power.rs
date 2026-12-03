//! Whether USB power is present, from the nRF52840's VBUS detection: the
//! USBREGSTATUS register's VBUSDETECT field, and the USBDETECTED and
//! USBREMOVED events at each change (nRF52840 Product Specification,
//! POWER, USB supply). A node on USB is a relay, and on battery its motion
//! and its battery decide (spec "Nodes", roadmap D71); the LED and the
//! 32 MHz crystal follow it too ([`on_usb_only`]).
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

/// Blink half-period: 1 Hz means 500 ms on, 500 ms off.
const BLINK_HALF_PERIOD: embassy_time::Duration = embassy_time::Duration::from_millis(500);
/// Half-periods between uptime lines: 20 × 500 ms = 10 s.
const UPTIME_EVERY: u32 = 20;

/// While on USB, blink the green LED on `pin`, log the uptime and hold
/// what `hold` gives, the 32 MHz crystal USB needs (nRF52840 Product
/// Specification, USBD) where the program does not run it for good; a
/// `hold` that gives nothing is asked again. On battery none of these:
/// the LED would dwarf the radio's current, a blink would wake the CPU
/// twice a second, and the crystal, once started, runs on while the CPU
/// sleeps, where the internal oscillator starts only while something
/// needs it.
pub async fn on_usb_only<C>(
    pin: embassy_nrf::Peri<'static, embassy_nrf::peripherals::P1_01>,
    hold: impl AsyncFn() -> Option<C>,
) -> ! {
    use embassy_futures::select::{select, Either};
    use embassy_nrf::gpio::{Level, Output, OutputDrive};
    // LED assumed active low (`bark_board`, Leds): start dark.
    let mut green = Output::new(pin, Level::High, OutputDrive::Standard);
    let mut half_periods: u32 = 0;
    let mut held = None;
    loop {
        if !usb() {
            green.set_high();
            drop(held.take());
            FOR_LED.wait().await;
            continue;
        }
        if held.is_none() {
            held = hold().await;
        }
        let half = embassy_time::Timer::after(BLINK_HALF_PERIOD);
        if let Either::First(()) = select(half, FOR_LED.wait()).await {
            green.toggle();
            half_periods = half_periods.wrapping_add(1);
            if half_periods.is_multiple_of(UPTIME_EVERY) {
                log::info!("uptime {} s", embassy_time::Instant::now().as_secs());
            }
        }
    }
}
