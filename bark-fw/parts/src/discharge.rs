//! The battery's discharge log on the external flash
//! (`bark_image::discharge`), as its writer and its printer both read it.

use bark_image::discharge::LEN;
use bark_image::ext_flash::PROGRAM_PAGE;
use bark_image::layout::external::DISCHARGE;
use embedded_storage::nor_flash::ReadNorFlash;

use crate::ext_flash;

/// Slots in the region.
pub const SLOTS: u32 = DISCHARGE.len / LEN as u32;

/// The region's slots as the log reads them, a program page at a time,
/// so that a pass over the region wakes the chip once a page, not once a
/// record. A page that cannot be read reads as erased.
pub fn reader() -> impl FnMut(u32, &mut [u8; LEN]) {
    let mut page = [0u8; PROGRAM_PAGE as usize];
    let mut held: Option<u32> = None;
    move |offset, out| {
        let start = offset - offset % PROGRAM_PAGE;
        if held != Some(start) {
            if ext_flash::with(|c| c.read(DISCHARGE.start + start, &mut page)) != Some(Ok(())) {
                page.fill(0xff);
            }
            held = Some(start);
        }
        let at = (offset - start) as usize;
        out.copy_from_slice(&page[at..at + LEN]);
    }
}
