//! What a reset leaves for the next boot (README, "Hangs and faults"): a
//! fault's record, which the handlers here write before they reset
//! instead of spinning, and the chip's causes of the reset, each read once
//! at boot (`bark_fw_logic::reset`).
//!
//! The handlers assume only that the exception's frame was stacked, which
//! the processor did before it entered them, and that FAULT can be
//! written: a fault while stacking the frame, on a stack pointer gone
//! wrong, locks the processor up instead, and the chip resets itself and
//! records a lockup (nRF52840 Product Specification, POWER, RESETREAS).

#[cfg(feature = "bench")]
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use bark_fw_logic::reset::{Cause, Fault, WORDS};
use bark_image::layout::FAULT;
use cortex_m::peripheral::SCB;
use cortex_m_rt::{exception, ExceptionFrame};

const _: () = assert!(WORDS * 4 == FAULT.len as usize);

/// HardFault's exception number (Armv7-M Architecture Reference Manual,
/// B1.5.2). MemManage, BusFault and UsageFault, never enabled, escalate
/// to it.
const HARD_FAULT: u32 = 3;

/// The first exception number that is an interrupt (same section).
const FIRST_INTERRUPT: i32 = 16;

fn record() -> *mut u32 {
    FAULT.start as *mut u32
}

/// Keep the fault for the next boot, with the fault status registers, and
/// reset. Nothing allocates, and nothing loops but `sys_reset` while the
/// reset takes hold.
fn keep_and_reset(exception: u32, pc: u32, lr: u32, xpsr: u32) -> ! {
    // SAFETY: the System Control Block's fault registers, read only.
    let scb = unsafe { &*SCB::PTR };
    let fault = Fault {
        exception,
        pc,
        lr,
        xpsr,
        cfsr: scb.cfsr.read(),
        hfsr: scb.hfsr.read(),
        mmfar: scb.mmfar.read(),
        bfar: scb.bfar.read(),
    };
    for (i, w) in fault.words().into_iter().enumerate() {
        // SAFETY: FAULT is RAM outside every section of the image
        // (`bark_image::layout`), word-aligned.
        unsafe { record().add(i).write_volatile(w) };
    }
    SCB::sys_reset()
}

#[exception]
unsafe fn HardFault(frame: &ExceptionFrame) -> ! {
    keep_and_reset(HARD_FAULT, frame.pc(), frame.lr(), frame.xpsr())
}

/// Every other exception without a handler of its own, and an interrupt
/// enabled without one: a bug, and the default handler would spin.
#[exception]
unsafe fn DefaultHandler(irqn: i16) -> ! {
    keep_and_reset((i32::from(irqn) + FIRST_INTERRUPT) as u32, 0, 0, 0)
}

/// The fault the previous boot recorded, if it did; once, as the record is
/// cleared as it is read.
pub fn previous() -> Option<Fault> {
    let mut w = [0; WORDS];
    for (i, x) in w.iter_mut().enumerate() {
        // SAFETY: as in `keep_and_reset`.
        *x = unsafe { record().add(i).read_volatile() };
    }
    // SAFETY: as in `keep_and_reset`.
    unsafe { record().write_volatile(0) };
    Fault::read(&w)
}

/// The causes [`read_cause`] read, for the bench build's status.
#[cfg(feature = "bench")]
static CAUSE: AtomicU32 = AtomicU32::new(0);

/// The causes of the reset that started this boot, read once at boot and
/// cleared, as the register keeps every cause until it is (Product
/// Specification, POWER, RESETREAS), so that the next boot reads its own.
/// The board's bootloader reads the pin's bit and leaves the clearing to
/// the application.
pub fn read_cause() -> Cause {
    use embassy_nrf::pac::{power::regs::Resetreas, POWER};
    let bits = POWER.resetreas().read().0;
    // Written ones clear.
    POWER.resetreas().write_value(Resetreas(bits));
    #[cfg(feature = "bench")]
    CAUSE.store(bits, Relaxed);
    Cause(bits)
}

/// What [`read_cause`] read at this boot.
#[cfg(feature = "bench")]
pub fn cause() -> Cause {
    Cause(CAUSE.load(Relaxed))
}
