//! The board's external SPI NOR flash, a Zetta ZD25WQ16B
//! (`docs/external-flash-2026-11-06.md`), through its driver
//! (`bark_image::ext_flash`), on its pins.
//!
//! Idle it stands by at 12 µA typical, a tenth of the radio's 0.11 to
//! 0.14 mA on a sleepy node (README, "The current on battery"); in deep
//! power-down it takes 0.5 µA typical, 1.5 µA max (ZD25WQ16B datasheet,
//! Table 4-2, ISB and IDPD). So [`init`] puts it there once the rail is
//! up, and the driver wakes it for each use and puts it back.
//!
//! One chip, kept here: its users all run in thread mode.

use core::cell::RefCell;

use bark_board::flash::Chip;
use bark_image::ext_flash::{Error, CAPACITY, SECTOR};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embedded_storage::nor_flash::{ErrorType, NorFlash, ReadNorFlash};

static CHIP: Mutex<ThreadModeRawMutex, RefCell<Option<Chip>>> = Mutex::new(RefCell::new(None));

/// Take the chip's pins, check the chip is there, asked up to
/// [`bark_image::ext_flash::TRIES`] times, put it in deep power-down and
/// keep it for [`with`]; log what it answered. A chip that does not
/// answer is not used this boot: the node runs without what it holds
/// (`bark-fw/README.md`, Flash layout, "Without the external flash").
///
/// Call only while the switched rail that feeds the chip is up (after
/// `radio::boot` succeeds): a pin driven high into an unpowered chip
/// feeds it through its protection diodes. The rail stays up from then
/// on.
pub fn init(pins: bark_board::Flash) {
    let (mut chip, held) = bark_board::flash::on(pins);
    // Held high for good.
    core::mem::forget(held);
    match chip.find() {
        Ok(status) => {
            log::info!(
                "ext flash: id {:02x?}, status {:#04x}, asleep",
                bark_image::ext_flash::JEDEC_ID,
                status
            );
            CHIP.lock(|c| *c.borrow_mut() = Some(chip));
        }
        Err(e) => {
            match e {
                Error::Absent(id) => log::error!(
                    "ext flash: absent, id {:02x?} after {} tries; no update staged, mailbox or carry this boot",
                    id,
                    bark_image::ext_flash::TRIES
                ),
                e => log::error!("ext flash: {:?}", e),
            }
            // Not used, but its pins held where its current needs them,
            // should it be there after all.
            core::mem::forget(chip);
        }
    }
}

/// Whether [`init`] found the chip.
pub fn present() -> bool {
    with(|_| ()).is_some()
}

/// Use the chip, if [`init`] found it.
pub fn with<R>(f: impl FnOnce(&mut Chip) -> R) -> Option<R> {
    CHIP.lock(|c| c.borrow_mut().as_mut().map(f))
}

/// What a use of a chip [`init`] did not find fails with.
pub const NO_CHIP: Error = Error::Absent([0; 3]);

pub use bark_image::ext_flash::CHUNK;

// A transfer of a chunk is one stretch of work beside the radio.
const _: () = assert!(
    bark_image::ext_flash::read_us(CHUNK) as u64 <= crate::radio::STRETCH.as_micros()
        && bark_image::ext_flash::program_us(CHUNK) as u64 <= crate::radio::STRETCH.as_micros()
);

/// The chip kept here, as a flash the update's staging writes
/// (`bark_image::boot::Stager`), blocking.
pub struct Kept;

impl ErrorType for Kept {
    type Error = Error;
}

impl ReadNorFlash for Kept {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Error> {
        with(|c| c.read(offset, bytes)).unwrap_or(Err(NO_CHIP))
    }

    fn capacity(&self) -> usize {
        CAPACITY as usize
    }
}

impl NorFlash for Kept {
    const WRITE_SIZE: usize = 1;
    const ERASE_SIZE: usize = SECTOR as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Error> {
        with(|c| c.erase(from, to)).unwrap_or(Err(NO_CHIP))
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Error> {
        with(|c| c.write(offset, bytes)).unwrap_or(Err(NO_CHIP))
    }
}
