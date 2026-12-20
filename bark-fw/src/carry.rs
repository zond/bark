//! What the node still holds when it reboots into an image gathered over
//! the mesh, kept across the reboot (spec "Updates over the mesh", the
//! install; roadmap D201; `bark_node::carry`): written to its region of
//! the external flash just before the reset, and at the boot after it put
//! back where it was, after the tables kept with it; then the region is
//! erased, so that it holds nothing a later reset would put back again.

use bark_image::layout::external::{CARRY, SECTOR};
use bark_image::layout::Region;
use bark_node::carry::{after, decode, erased, slots, Back, HELD_MAX, SLOT_LEN};
use bark_proto::{Held, Node};
use embedded_storage::nor_flash::ReadNorFlash;

use crate::ext_flash;

const SLOTS: usize = (CARRY.len as usize) / SLOT_LEN;
const _: () = assert!(SLOTS >= HELD_MAX);
const PER_SECTOR: usize = SECTOR as usize / SLOT_LEN;

/// Read `slot` of the region into `out`: whether the flash gave it.
fn read(slot: usize, out: &mut [u8; SLOT_LEN]) -> bool {
    let at = CARRY.start + (slot * SLOT_LEN) as u32;
    ext_flash::with(|c| c.read(at, out)) == Some(Ok(()))
}

/// After the tables (`tables::Back`): put back into `core`, told the time
/// away, what the region keeps, the application's own message under its
/// sender's tag if `tags_kept`; then erase what the region held.
pub async fn put_back(core: &mut Node, tags_kept: bool) {
    let now = crate::clock::core_now();
    let mut s = [0; SLOT_LEN];
    let (mut written, mut back, mut lost) = (0, 0, 0);
    while written < SLOTS && read(written, &mut s) && !erased(&s) {
        match bark_node::carry::put_back(core, &s, tags_kept, now) {
            Back::Core => back += 1,
            Back::NoRoom(id) => {
                log::error!("carry: id={:08x} not put back", id.wire().0);
                lost += 1;
            }
            Back::Torn => {
                log::error!("carry: slot {} fails its check", written);
                lost += 1;
            }
        }
        written += 1;
    }
    if written == 0 {
        return;
    }
    log::info!("carry: {} messages put back, {} not", back, lost);
    let sectors = written.div_ceil(PER_SECTOR) as u32;
    let region = Region {
        len: (sectors * SECTOR).min(CARRY.len),
        ..CARRY
    };
    ext_flash::erase_region(region, "carry").await;
}

/// Just before the reset: write `held`, what the core holds, to the
/// region, each message logged by its ID.
pub async fn keep<'a>(held: impl Iterator<Item = Held<'a>> + 'a) {
    // The whole region, as slots may lie past the first erased one after a
    // reset cut an erase short.
    ext_flash::erase_region(CARRY, "carry").await;
    let mut slot = 0;
    for s in slots(held) {
        let id = decode(&s).map_or(0, |m| m.msg_id().wire().0);
        let at = CARRY.start + (slot * SLOT_LEN) as u32;
        let wrote = match ext_flash::program(at, &s).await {
            Ok(()) => {
                log::info!("carry: id={:08x} kept across the reboot", id);
                true
            }
            Err(e) => {
                log::error!("carry: id={:08x} lost: {:?}", id, e);
                false
            }
        };
        // A failed program may have written part of the slot, which the
        // boot skips by its check, or none, which would end the slots.
        let mut back = [0; SLOT_LEN];
        slot = after(slot, wrote, || read(slot, &mut back).then_some(back));
    }
}
