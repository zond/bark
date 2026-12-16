//! The external flash (`bark_parts::ext_flash`) as the node's tasks use
//! it: in steps, the executor free between them and while the chip works.
//!
//! A read or a start while another user's program or erase runs would
//! wait it out in the driver, up to 12 ms, holding up the executor, so the
//! asynchronous users here wait for the chip with a timer first
//! ([`free`]), and move at most [`CHUNK`] bytes between two awaits
//! (`README.md`, "Work beside the radio").

pub use bark_parts::ext_flash::{present, with, CHUNK};

pub use stepped::{erase, erase_region, free, program, read};

/// Built with `BARK_NO_EXT_FLASH=1`, a bench build: the chip is taken as
/// absent at boot without being asked, so that a board whose chip answers
/// runs exactly as one whose chip does not (`README.md`, Flash layout,
/// "Without the external flash"; bench scenario `d307-no-chip`). The
/// loader, which asks the chip only for a swap, is the same. Any other
/// value fails the build.
pub const NO_EXT_FLASH: bool = match option_env!("BARK_NO_EXT_FLASH") {
    None => false,
    Some(v) => {
        assert!(
            matches!(v.as_bytes(), b"1"),
            "BARK_NO_EXT_FLASH is 1 or unset"
        );
        assert!(
            bark_parts::update::BENCH_ONLY && cfg!(feature = "bench"),
            "BARK_NO_EXT_FLASH needs BARK_BENCH_ONLY=1 and --features bench"
        );
        true
    }
};

/// Take the chip's pins and look for it (`bark_parts::ext_flash::init`);
/// in a build with [`NO_EXT_FLASH`], hold its pins as for a chip that did
/// not answer, and leave it unused this boot.
pub fn init(pins: bark_board::Flash) {
    if !NO_EXT_FLASH {
        return bark_parts::ext_flash::init(pins);
    }
    let (chip, held) = bark_board::flash::on(pins);
    core::mem::forget(held);
    core::mem::forget(chip);
    log::error!(
        "ext flash: absent, as the bench build asks (BARK_NO_EXT_FLASH); no update staged, mailbox or carry this boot"
    );
}

pub use dfu::Dfu;

/// Reads, programs and erases in steps, the executor free between them
/// and while the chip works: what every asynchronous user of the chip
/// goes through.
mod stepped {
    use bark_image::ext_flash::{
        Error, ERASE_MAX_US, ERASE_TYP_US, POLL_US, PROGRAM_MAX_US, SECTOR,
    };
    use bark_image::layout::Region;
    use embassy_time::Timer;
    use embedded_storage::nor_flash::ReadNorFlash;

    use super::{with, CHUNK};
    use bark_parts::ext_flash::NO_CHIP;

    /// Resolves once no program or erase runs on the chip, whoever
    /// started it, so that the next command does not wait it out on the
    /// processor. It waits no longer than the chip's longest operation,
    /// an erase: past that the chip is stuck, and the command that follows
    /// fails on the driver's own bounded wait.
    pub async fn free() {
        let mut waited = 0;
        while waited < ERASE_MAX_US && !with(|c| c.done()).unwrap_or(true) {
            Timer::after_micros(POLL_US.into()).await;
            waited += POLL_US;
        }
    }

    /// Read `bytes` at `address`, [`CHUNK`] bytes between two awaits.
    pub async fn read(address: u32, bytes: &mut [u8]) -> Result<(), Error> {
        let mut at = address;
        for part in bytes.chunks_mut(CHUNK) {
            free().await;
            crate::at("read");
            with(|c| c.read(at, part)).unwrap_or(Err(NO_CHIP))?;
            at += part.len() as u32;
            embassy_futures::yield_now().await;
        }
        Ok(())
    }

    /// Erase the sector at `address`, the executor free while the chip
    /// erases.
    pub async fn erase(address: u32) -> Result<(), Error> {
        free().await;
        let started = with(|c| c.start_erase(address));
        ended(started, ERASE_TYP_US, ERASE_MAX_US).await?;
        with(|c| c.finish()).unwrap_or(Err(NO_CHIP))
    }

    /// Erase the sectors `region` spans, a failure logged as `user`'s.
    pub async fn erase_region(region: Region, user: &str) {
        for at in (region.start..region.end()).step_by(SECTOR as usize) {
            if let Err(e) = erase(at).await {
                log::error!("{}: erase {:?}", user, e);
            }
        }
    }

    /// Program `data` at `address`, within one page of the chip, the
    /// executor free while the chip programs: [`CHUNK`] bytes a Page
    /// Program, each looked at from [`POLL_US`] on, since the datasheet
    /// gives a page's time alone (Table 4-3, tPP), and read back once it
    /// has ended.
    pub async fn program(address: u32, data: &[u8]) -> Result<(), Error> {
        let mut at = address;
        for part in data.chunks(CHUNK) {
            free().await;
            crate::at("program");
            let started = with(|c| c.start_program(at, part));
            ended(started, POLL_US, PROGRAM_MAX_US).await?;
            with(|c| c.programmed(at, part)).unwrap_or(Err(NO_CHIP))?;
            at += part.len() as u32;
        }
        Ok(())
    }

    /// Wait out a program or an erase that `started`: `typ_us`, then a
    /// poll every [`POLL_US`] up to its maximum. Its starter then checks
    /// it, as the driver waits out what is left of it.
    async fn ended(
        started: Option<Result<(), Error>>,
        typ_us: u32,
        max_us: u32,
    ) -> Result<(), Error> {
        started.unwrap_or(Err(NO_CHIP))?;
        Timer::after_micros(typ_us.into()).await;
        let mut waited = typ_us;
        while waited < max_us && !with(|c| c.done()).unwrap_or(true) {
            Timer::after_micros(POLL_US.into()).await;
            waited += POLL_US;
        }
        Ok(())
    }
}

/// What the phone link's staging writes with.
mod dfu {
    use bark_image::ext_flash::{Error, PROGRAM_PAGE, SECTOR};
    use bark_image::layout::external::DFU;
    use embedded_storage_async::nor_flash::{ErrorType, NorFlash, ReadNorFlash};

    use super::{erase, program, read};

    /// The staged slot, addressed from its start, as the update's staging
    /// writes it (`bark_image::boot::Stager`): its erases and programs as
    /// the mailbox's, the executor free while the chip works; and each
    /// read, as the staged image is hashed, [`super::CHUNK`] bytes at a
    /// time with the executor let run between, so that the hash of a
    /// whole slot, some seconds on this bus, holds nothing up for longer
    /// than a chunk.
    pub struct Dfu;

    fn within(offset: u32, len: usize) -> Result<u32, Error> {
        match offset.checked_add(len as u32) {
            Some(end) if end <= DFU.len => Ok(DFU.start + offset),
            _ => Err(Error::OutOfBounds),
        }
    }

    impl ErrorType for Dfu {
        type Error = Error;
    }

    impl ReadNorFlash for Dfu {
        const READ_SIZE: usize = 1;

        async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Error> {
            read(within(offset, bytes.len())?, bytes).await
        }

        fn capacity(&self) -> usize {
            DFU.len as usize
        }
    }

    impl NorFlash for Dfu {
        const WRITE_SIZE: usize = 1;
        const ERASE_SIZE: usize = SECTOR as usize;

        async fn erase(&mut self, from: u32, to: u32) -> Result<(), Error> {
            if !from.is_multiple_of(SECTOR) || !to.is_multiple_of(SECTOR) || from > to {
                return Err(Error::NotAligned);
            }
            let start = within(from, (to - from) as usize)?;
            for sector in (start..start + (to - from)).step_by(SECTOR as usize) {
                erase(sector).await?;
            }
            Ok(())
        }

        async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Error> {
            let mut at = within(offset, bytes.len())?;
            let mut rest = bytes;
            while !rest.is_empty() {
                let n = rest.len().min((PROGRAM_PAGE - at % PROGRAM_PAGE) as usize);
                program(at, &rest[..n]).await?;
                at += n as u32;
                rest = &rest[n..];
            }
            Ok(())
        }
    }
}
