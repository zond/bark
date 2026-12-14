//! The page [`GIVEN_UP`]: the versions of the images this node swapped
//! back, written by [`crate::boot::start`], and of those that failed as
//! they were staged from the mesh, written by the firmware ([`add_after`];
//! spec "Updates over the mesh"); erased by the bench build's `forget`
//! (`bark-fw/README.md`, "Bench build").
//!
//! Each version is a little-endian word appended in the first erased slot.
//! A full page is erased and starts again with the newest: each version
//! costs a whole gathering and a swap back, so the page outlasts what a
//! node meets, and a version given up long ago is below the running one,
//! which refuses it anyway.

use embedded_storage::nor_flash::{NorFlash, ReadNorFlash};
use embedded_storage_async::nor_flash::NorFlash as AsyncNorFlash;

use crate::boot::{flash_error, part, FlashError, Shared};
use crate::layout::GIVEN_UP;

/// Bytes of a slot: one version.
const SLOT: u32 = 4;

/// Slots in the page.
pub const SLOTS: u32 = GIVEN_UP.len / SLOT;

/// The erased value of a slot (nRF52840 Product Specification, NVMC): no
/// version, as no release is numbered 2³² − 1.
const ERASED: u32 = u32::MAX;

/// Slots read at once: 256 bytes, so that a whole page is 16 reads. The
/// firmware asks of every image offered, in the radio's task; the internal
/// flash is memory-mapped, so a full page, 4 KiB copied and 1 024 words
/// compared, is some 5 000 cycles, 80 µs at 64 MHz.
const READ_SLOTS: u32 = 64;

const _: () = assert!(SLOTS.is_multiple_of(READ_SLOTS));

/// Where `version` goes in the page.
enum Place {
    /// It is there already.
    Held,
    /// In the erased slot at this offset.
    At(u32),
    /// The page is full: erased, and it goes first.
    Erase,
}

/// Where `version` is or goes: the slots read in order up to the first
/// erased one.
fn place<F: NorFlash>(flash: &Shared<F>, version: u32) -> Result<Place, FlashError> {
    let mut page = part(flash, GIVEN_UP);
    let mut words = [0u8; (READ_SLOTS * SLOT) as usize];
    for first in (0..SLOTS).step_by(READ_SLOTS as usize) {
        page.read(first * SLOT, &mut words).map_err(flash_error)?;
        for (k, word) in words.as_chunks::<{ SLOT as usize }>().0.iter().enumerate() {
            match u32::from_le_bytes(*word) {
                ERASED => return Ok(Place::At((first + k as u32) * SLOT)),
                v if v == version => return Ok(Place::Held),
                _ => {}
            }
        }
    }
    Ok(Place::Erase)
}

/// Whether the node gave up the image of `version`.
pub fn contains<F: NorFlash>(flash: &Shared<F>, version: u32) -> Result<bool, FlashError> {
    Ok(matches!(place(flash, version)?, Place::Held))
}

/// Give up the image of `version`. Appends it only if absent, as a boot
/// cut short before it confirmed its image writes it again. The boot's
/// own ([`crate::boot::start`]), which writes before anything else runs;
/// the node's firmware writes by [`add_after`].
pub fn add<F: NorFlash>(flash: &Shared<F>, version: u32) -> Result<(), FlashError> {
    let mut page = part(flash, GIVEN_UP);
    let at = match place(flash, version)? {
        Place::Held => return Ok(()),
        Place::At(at) => at,
        Place::Erase => {
            page.erase(0, GIVEN_UP.len).map_err(flash_error)?;
            0
        }
    };
    page.write(at, &version.to_le_bytes()).map_err(flash_error)
}

/// [`add`] by a firmware that writes its internal flash between radio
/// events: the page read through `flash`, and written through `page`,
/// [`GIVEN_UP`] as a flash that may wait.
pub async fn add_after<F: NorFlash, P: AsyncNorFlash>(
    flash: &Shared<F>,
    mut page: P,
    version: u32,
) -> Result<(), FlashError> {
    let at = match place(flash, version)? {
        Place::Held => return Ok(()),
        Place::At(at) => at,
        Place::Erase => {
            page.erase(0, GIVEN_UP.len).await.map_err(flash_error)?;
            0
        }
    };
    page.write(at, &version.to_le_bytes())
        .await
        .map_err(flash_error)
}

/// Forget every version given up: the page erased. `page` is [`GIVEN_UP`]
/// as a flash that may wait, as a firmware writes its internal flash
/// between radio events.
pub async fn clear<F: AsyncNorFlash>(mut page: F) -> Result<(), FlashError> {
    page.erase(0, GIVEN_UP.len).await.map_err(flash_error)
}
