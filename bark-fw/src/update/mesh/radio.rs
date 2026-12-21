//! The radio's task's side of the update over the mesh (`node/app.rs`):
//! what the driver's application asks of it and hands to it, each short
//! enough to run in the radio's task, which meets the update's task only
//! through the statics (`mod.rs`).

use core::cell::Cell;
use core::sync::atomic::Ordering;

use bark_image::policy;
use bark_proto::update::{Image, Piece};
use bark_proto::wire::{Packet, Update, PIECE_HEADER_LEN};
use bark_proto::{Frame, Reboot, UpdateStore};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::{with_timeout, Duration};

use super::{
    given_up, phase, Phase, FILLED, GATHER, REQUESTS, SERVE, SOUGHT, STORE, TAKEN, USABLE, WAKE,
};
use crate::update::BARK_IMAGE_VERSION;
use bark_parts::update::BARK_SIGNING_KEYS;

/// Resolves when a request for the core waits.
pub async fn ready() {
    REQUESTS.ready_to_receive().await
}

/// The next request for the core.
pub fn request() -> Option<UpdateStore> {
    REQUESTS.try_receive().ok()
}

/// Whether the policy takes `image`, which a neighbour offers, newer than
/// this node's (`Core::offered`): asked in the radio's task, once an
/// image, of the version, the key and the page of versions given up,
/// read whole in some 80 µs at most (`bark_image::given_up`).
pub fn takes(flash: &crate::update::Flash, image: &Image) -> bool {
    if !USABLE.load(Ordering::Relaxed) {
        log::info!(
            "update: offered version={}: not taken, no store this boot",
            image.version
        );
        return false;
    }
    let gave_up = given_up(flash, image.version);
    let o = policy::Offer {
        version: image.version,
        key: image.key,
        running: BARK_IMAGE_VERSION,
        given_up: gave_up,
    };
    let takes = policy::takes(o, &BARK_SIGNING_KEYS);
    log::info!(
        "update: offered version={} blocks={} key={}: {}",
        image.version,
        image.blocks,
        image.key,
        match (takes, gave_up) {
            (true, _) => "taken",
            (false, true) => "not taken, given up",
            (false, false) => "not taken",
        }
    );
    takes
}

/// The core seeks `image`'s table (`Action::Seek`): the pieces kept are
/// those of the table sought last if it is this one's, and a table that
/// proved stays proven.
pub fn seek(image: &Image) {
    SOUGHT.lock(|s| {
        let mut s = s.borrow_mut();
        if s.seek.sought(*image) {
            s.table.reset(*image);
        }
    });
    WAKE.signal(());
}

/// The core asks the store to gather `image`, whose table proved
/// (`Action::Gather`).
pub fn gather(image: &Image) {
    GATHER.signal(*image);
    WAKE.signal(());
}

/// Keep a piece (`Action::StorePiece`): block 0's in the table sought,
/// any other's in the store. One the store has no room for now is lost,
/// as on the air: the holders send others.
pub fn store_piece(piece: &Piece) {
    TAKEN.fetch_add(1, Ordering::Relaxed);
    if piece.block == 0 {
        SOUGHT.lock(|s| {
            let mut s = s.borrow_mut();
            if s.seek.image().is_some() {
                s.table.take(piece.index, &piece.bytes);
            }
        });
    } else {
        STORE.lock(|s| s.borrow_mut().offer(piece.block, piece.index, &piece.bytes));
    }
    WAKE.signal(());
}

/// How long a piece may take to fill: a check of the channel may be held that
/// long for a packet under way (`docs/core-interface.md`, "Radio", rule 8),
/// so one sent later goes on a check older than any the core allows for.
const FILL_WITHIN: Duration = Duration::from_micros(bark_driver::MAX_AIRTIME.as_micros());

/// Write the bytes of the piece `frame` names into it (`Action::Serve`);
/// whether they came in time.
pub async fn serve(frame: &mut Frame) -> bool {
    let Ok(Packet::Update(Update {
        version,
        block,
        index,
        ..
    })) = Packet::decode(frame.payload())
    else {
        return false;
    };
    let named = (version, block, index);
    let Ok(true) = with_timeout(FILL_WITHIN, SERVE.ask(named)).await else {
        log::warn!(
            "update: piece block={} index={} not filled; not sent",
            block,
            index
        );
        return false;
    };
    let end = usize::from(frame.len);
    FILLED.lock(|p| frame.bytes[PIECE_HEADER_LEN..end].copy_from_slice(&p.borrow()[..]));
    true
}

/// The pieces the core took since boot, each new for a block it lacks of
/// the table sought or of the image gathered (`Action::StorePiece`),
/// whether there was room for them or not.
pub fn taken() -> u32 {
    TAKEN.load(Ordering::Relaxed)
}

/// The version staged, once the swap is asked for: the node is about to
/// reboot into it (`bark_node::install`).
pub fn staged() -> Option<u32> {
    match phase() {
        Phase::Staged(v) => Some(v),
        _ => None,
    }
}

// The write bound is the mailbox's queue at the flash's longest op.
const _: () = assert!(
    bark_node::install::WRITE_WAIT_MS
        == bark_app_layer::flash_ring::OPS as u64 * bark_image::ext_flash::ERASE_MAX_US as u64
            / 1000
);

/// The latest ask of [`ask_reboot`] that went in.
static ASKED_REBOOT: Mutex<CriticalSectionRawMutex, Cell<Option<Reboot>>> =
    Mutex::new(Cell::new(None));

/// Tell the core how near the reboot is, through the requests, which
/// wakes the driver's step; whether the ask went in. Every path to the
/// close passes here, a phone's and the install's, and a close begins the
/// clock chip's search for `c1` (`clock_chip.rs`).
pub fn ask_reboot(step: Reboot) -> bool {
    let sent = REQUESTS.try_send(UpdateStore::Reboot(step)).is_ok();
    if sent {
        let last = ASKED_REBOOT.lock(|a| a.replace(Some(step)));
        if bark_fw_logic::clock_chip::searches_for_c1(step, last) {
            crate::clock_chip::closing();
        }
        match step {
            Reboot::Soon => log::info!(
                "update: about to reboot: the node takes no message from its application"
            ),
            Reboot::Closing => {
                log::info!("update: closing for the reboot: ACKs only")
            }
            Reboot::Off => log::info!("update: no swap on this power; open"),
        }
    }
    sent
}
