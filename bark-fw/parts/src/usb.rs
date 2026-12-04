//! The board as a USB device: one serial port, which carries the log
//! (`usb_log`) and the way into the bootloader (`touch`).

use embassy_nrf::interrupt::typelevel::{Binding, CLOCK_POWER, USBD};
use embassy_nrf::usb::vbus_detect::{self, HardwareVbusDetect};
use embassy_nrf::{peripherals, usb, Peri};
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::UsbDevice;

/// USB vendor ID of pid.codes, the open-source VID registry.
pub const VID: u16 = 0x1209;
/// pid.codes test PID 0x0001, "reserved for use in private testing"; it must
/// not ship on a distributed device. Register a bark PID before that.
pub const PID: u16 = 0x0001;

/// Full-speed bulk and control endpoint size (USB 2.0 §5.5.3, §5.8.3).
pub const PACKET: u16 = 64;

/// The USB driver on this chip.
pub type Driver = usb::Driver<'static, HardwareVbusDetect>;

/// The device's buffers and its two handlers, kept for as long as it
/// runs.
pub struct Parts {
    config_descriptor: [u8; 128],
    bos_descriptor: [u8; 16],
    msos_descriptor: [u8; 256],
    control_buf: [u8; 64],
    cdc_state: State<'static>,
    touch: crate::touch::Touch,
}

impl Parts {
    /// Empty.
    pub fn new() -> Parts {
        Parts {
            config_descriptor: [0; 128],
            bos_descriptor: [0; 16],
            msos_descriptor: [0; 256],
            control_buf: [0; 64],
            cdc_state: State::new(),
            // The serial port's way into the bootloader.
            touch: crate::touch::Touch,
        }
    }
}

impl Default for Parts {
    fn default() -> Parts {
        Parts::new()
    }
}

/// The device, to be run, and its serial port. `serial` is its serial
/// number, the node's ID, so that the host names each board's port by it
/// (`/dev/serial/by-id/`); the descriptor is read for as long as the
/// device runs.
pub fn build<I>(
    usbd: Peri<'static, peripherals::USBD>,
    irq: I,
    serial: &'static str,
    parts: &'static mut Parts,
) -> (UsbDevice<'static, Driver>, CdcAcmClass<'static, Driver>)
where
    I: Binding<USBD, usb::InterruptHandler<peripherals::USBD>>
        + Binding<CLOCK_POWER, vbus_detect::InterruptHandler>
        + Copy
        + 'static,
{
    let driver = usb::Driver::new(usbd, irq, HardwareVbusDetect::new(irq));
    let mut config = embassy_usb::Config::new(VID, PID);
    config.manufacturer = Some("bark");
    config.product = Some("bark T-Echo");
    config.serial_number = Some(serial);
    // Current we ask the host for, mA: one unit load, granted by every port
    // without negotiation (USB 2.0 §7.2.1).
    config.max_power = 100;
    config.max_packet_size_0 = PACKET as u8;
    let mut builder = embassy_usb::Builder::new(
        driver,
        config,
        &mut parts.config_descriptor,
        &mut parts.bos_descriptor,
        &mut parts.msos_descriptor,
        &mut parts.control_buf,
    );
    // Before the class, so that it sees the line coding first.
    builder.handler(&mut parts.touch);
    let class = CdcAcmClass::new(&mut builder, &mut parts.cdc_state, PACKET);
    (builder.build(), class)
}
