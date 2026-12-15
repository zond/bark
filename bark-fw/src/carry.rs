//! What the node still holds when it reboots into an image gathered over
//! the mesh, kept across the reboot (spec "Updates over the mesh", the
//! install; roadmap D201; `bark_node::carry`): written to its region of
//! the external flash just before the reset, and at the boot after it put
//! back where it was, after the tables kept with it. The application's
//! own message, if the node held one, is offered to the core again as the
//! application's, through its send slot, before the phone's and the
//! mailbox's, with a tag of its own, as the flash keeps no sender; given
//! back busy or with no neighbour, it is offered again once the node
//! takes one, and for no way it is let go.
//!
//! The region holds only what a reset would put back and nothing else
//! ([`bark_node::carry::tidy`]): once the messages are back, the own
//! message alone, written again to the first slot, until the core takes
//! it, then nothing. An unannounced reset meanwhile puts back that
//! message alone; one after the core took it, before the node's next ask
//! of the core shows so, offers it a second time, which the network knows
//! by its ID.

use bark_image::layout::external::{CARRY, SECTOR};
use bark_image::layout::Region;
use bark_node::app::App;
use bark_node::carry::{
    after, decode, erased, put_back, tidy, Back, Tidy, SLOTS as WRITTEN, SLOT_LEN,
};
use bark_proto::Held;
use embedded_storage::nor_flash::ReadNorFlash;

use crate::ext_flash;
use bark_proto::Node;

const SLOTS: usize = (CARRY.len as usize) / SLOT_LEN;
const _: () = assert!(SLOTS >= WRITTEN);
const PER_SECTOR: usize = SECTOR as usize / SLOT_LEN;

/// Where the region stands: the node's loop's own, from the boot's
/// [`Carry::put_back`] on.
pub struct Carry {
    /// The slots written, while the region holds them.
    written: usize,
}

/// Read `slot` of the region into `out`: whether the flash gave it.
pub fn read(slot: usize, out: &mut [u8; SLOT_LEN]) -> bool {
    let at = CARRY.start + (slot * SLOT_LEN) as u32;
    ext_flash::with(|c| c.read(at, out)) == Some(Ok(()))
}

impl Carry {
    /// Nothing kept.
    pub const fn new() -> Carry {
        Carry { written: 0 }
    }

    /// After the tables (`tables::Back`): put back into `core`, told the
    /// time away, what the region keeps, and give `app` the application's
    /// own message to offer, under its phone's tag if `tags_kept`; no
    /// phone draws that tag until the next reboot. The region then holds
    /// that message alone.
    pub async fn put_back(&mut self, core: &mut Node, tags_kept: bool, app: &mut App<usize>) {
        let now = crate::clock::core_now();
        let mut s = [0; SLOT_LEN];
        let (mut back, mut lost) = (0, 0);
        let mut own = None;
        while self.written < SLOTS && read(self.written, &mut s) && !erased(&s) {
            match put_back(core, &s, now) {
                Back::Own(tag) => {
                    own = Some(s);
                    crate::ble::given_backs_hold(tag);
                }
                Back::Core => back += 1,
                Back::NoRoom(id) => {
                    log::error!("carry: id={:08x} not put back", id.wire().0);
                    lost += 1;
                }
                Back::Torn => {
                    log::error!("carry: slot {} fails its check", self.written);
                    lost += 1;
                }
            }
            self.written += 1;
        }
        if self.written > 0 {
            log::info!(
                "carry: {} messages put back, {} not, own to offer: {}",
                back,
                lost,
                own.is_some()
            );
        }
        self.hold(own, core::iter::empty(), "alone until the core takes it")
            .await;
        if own.is_some() {
            // Found alone in the first slot, or written there.
            app.keep(0, tags_kept);
        }
    }

    /// Erase the region once the core has taken the own message.
    pub async fn tidy(&mut self, app: &App<usize>) {
        if app.own().is_none() {
            self.hold(None, core::iter::empty(), "").await;
        }
    }

    /// Leave the region holding the slots for `own`, the application's
    /// own message, read before the region is erased, and `held`, each
    /// message logged by its ID and `why`; and no other.
    pub async fn hold<'a>(
        &mut self,
        own: Option<[u8; SLOT_LEN]>,
        held: impl Iterator<Item = Held<'a>> + 'a,
        why: &str,
    ) {
        let slots = match tidy(self.written, own, held) {
            Tidy::Leave => return,
            Tidy::Erase => {
                let sectors = self.written.div_ceil(PER_SECTOR) as u32;
                let written = Region {
                    len: (sectors * SECTOR).min(CARRY.len),
                    ..CARRY
                };
                ext_flash::erase_region(written, "carry").await;
                log::info!("carry: nothing to keep; {} slots erased", self.written);
                self.written = 0;
                return;
            }
            Tidy::Write(slots) => slots,
        };
        // The whole region, as slots may lie past the first erased one
        // after a reset cut an erase short.
        ext_flash::erase_region(CARRY, "carry").await;
        let (mut slot, mut kept) = (0, 0);
        for s in slots {
            let id = decode(&s).map_or(0, |m| m.msg_id().wire().0);
            let at = CARRY.start + (slot * SLOT_LEN) as u32;
            let wrote = match ext_flash::program(at, &s).await {
                Ok(()) => {
                    log::info!("carry: id={:08x} kept {}", id, why);
                    kept += 1;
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
        self.written = slot;
        log::info!("carry: {} messages kept {}", kept, why);
    }
}
