//! The node's side of an update over the mesh (spec "Updates over the mesh";
//! `bark-fw/README.md`, "Updates"): it tells the core the image it runs,
//! answers each image a neighbour offers by its policy
//! (`bark_image::policy`), in the radio's task as the core asks, keeps the
//! pieces of the table the core seeks in
//! RAM and checks the table once they are in (`pieces::check_proof`),
//! begins the store on the external flash with a table that proved when
//! the core asks to gather its image, keeps the pieces of the other blocks
//! there (`bark_image::pieces`), fills the pieces the core serves, and
//! stages a gathered image as the phone's update does, to reboot into it
//! (`bark_node::install`).
//!
//! Its task steps the store one flash operation or one part of a piece
//! at a time, and decodes the table sought a part at a time, letting the
//! executor run between, waiting out the chip's erases and programs with a
//! timer, so that no stretch of its work is longer than `radio::STRETCH`
//! (`README.md`, "Work beside the radio"). It takes the core's asks at
//! every pass, so that none waits for the store's work. The radio's task
//! hands pieces straight into the store's queue or the table sought, and
//! asks this task for the bytes of a piece to serve, which it reads from
//! the running image, memory-mapped in the internal flash, or from the
//! blocks of the gathered image on the external one.
//!
//! This file holds what the task and the radio's task share: the statics
//! they meet in, where the update stands, and the phone's side. The rest
//! is apart by who runs it: the radio's task's side (`radio.rs`), the
//! task's pass over the core's asks and the store (`pass.rs`), and the
//! running image's table and the pieces filled to serve (`served.rs`).

mod pass;
mod radio;
mod served;

pub use pass::run;
pub use radio::{
    ask_reboot, gather, ready, request, seek, serve, staged, store_piece, taken, takes,
};

use core::cell::{Cell, RefCell};
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bark_fw_logic::ahead::{Ahead, Named};
use bark_fw_logic::mesh::{self as logic, Seek, Slot};
use bark_image::code::PIECE;
use bark_image::pieces::{Store, Table};
use bark_proto::update::Image;
use bark_proto::wire::PIECE_BYTES;
use bark_proto::UpdateStore;
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, ThreadModeRawMutex};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;

use crate::turn::Ask;

const _: () = assert!(PIECE == PIECE_BYTES);

/// The pieces of the image gathered: the radio's task offers, this one
/// steps. At about 4 KB it is never built on the stack, and it starts as
/// zero bytes, so that the flash holds no copy of it to load at boot;
/// [`init`] empties it before any task runs.
// SAFETY: all zero bytes are a valid `Store`: rustc checks the value of a
// static when it is built.
static STORE: Mutex<ThreadModeRawMutex, RefCell<Store>> =
    Mutex::new(RefCell::new(unsafe { MaybeUninit::zeroed().assume_init() }));

/// Make the store empty, once at boot, before any task runs.
pub fn init() {
    STORE.lock(|s| s.borrow_mut().clear());
}

/// The table of the image the core seeks (`Action::Seek`), in RAM: the
/// radio's task puts block 0's pieces into it, this task decodes and
/// checks it.
static SOUGHT: Mutex<ThreadModeRawMutex, RefCell<Sought>> = Mutex::new(RefCell::new(Sought {
    table: Table::NONE,
    seek: Seek::NONE,
}));

struct Sought {
    /// The pieces of the table of the image sought last, decoded once
    /// they are in.
    table: Table,
    /// What is sought, and whether its table proved (`bark_fw_logic::mesh`).
    seek: Seek,
}

/// What the core is to be told: read by the driver's application
/// (`node/app.rs`). A block decoded is never dropped, or the core would wait
/// for it for ever, so the task waits for room.
static REQUESTS: Channel<CriticalSectionRawMutex, UpdateStore, 4> = Channel::new();

/// The image the core asks the store to gather last (`Action::Gather`).
static GATHER: Signal<CriticalSectionRawMutex, Image> = Signal::new();

/// The radio's task gave the task something: a seek, a piece, a gather to
/// begin.
static WAKE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// A piece the core serves, which the radio's task asks this one to fill:
/// whether its bytes are in [`FILLED`].
static SERVE: Ask<Named, bool> = Ask::new();

/// The piece filled last, written by this task before it answers and read
/// by the radio's as it takes the answer.
static FILLED: Mutex<ThreadModeRawMutex, RefCell<[u8; PIECE]>> =
    Mutex::new(RefCell::new([0; PIECE]));

/// The phone's update asks the task to forget the image it gathers, from
/// the link whose turn the update is (`ble::Update`): whether it held
/// one, once the store has let go of the slot, or none if the slot is the
/// mesh's, an image being staged in it or staged. The store's decoded
/// blocks lie in the slot the phone's image is staged into, so the gather
/// cannot outlast it; the core is told (`UpdateStore::Dropped`). The
/// bench's `forget` asks it too, in runs that begin no phone's update
/// meanwhile.
static FORGET: Ask<(), Option<bool>> = Ask::new();

/// The piece the core most likely serves next, built while the one before
/// it is on the air (`bark_fw_logic::ahead`); dropped as the store begins
/// or forgets an image, since it may be built from the store's bytes.
static AHEAD: Mutex<ThreadModeRawMutex, RefCell<Ahead>> = Mutex::new(RefCell::new(Ahead::EMPTY));

/// The pieces the core took, for the 10 s line.
static TAKEN: AtomicU32 = AtomicU32::new(0);

/// The loader refused the staged image at this boot ([`refused`]).
static REFUSED: AtomicBool = AtomicBool::new(false);

/// The loader refused the staged image at this boot: the gather is not
/// staged again for a while (`logic::refused_wait_s`). Told before the
/// task runs.
pub fn refused() {
    REFUSED.store(true, Ordering::Relaxed);
}

/// The store can work this boot: cleared when the node has no external
/// flash, the store's head could not be read, or the task will not run
/// ([`never_runs`]), so that the policy takes no image no store can
/// gather, no seek waits for a proof nobody makes, and no ask waits for a
/// task that takes none. Until the task has looked, as while a new image
/// is on trial, it is taken to work: a proof then comes late, within the
/// bound the interface states.
static USABLE: AtomicBool = AtomicBool::new(true);

fn unusable() {
    USABLE.store(false, Ordering::Relaxed);
    // An ask made before is answered as one after would be: the task may
    // never take it.
    if let Some((mark, ())) = FORGET.take() {
        FORGET.answer(mark, Some(false));
    }
}

/// The task will not run this boot: the radio did not start, or a bench
/// image is left unconfirmed, so the image is never kept, which the task
/// waits for ([`run`]). Called at boot, before the phone link starts.
pub fn never_runs() {
    log::warn!("update: the image is not kept this boot; nothing gathered or served");
    unusable();
}

/// The store forgets the image it gathers (`Store::forget`).
fn forget_gathered() {
    STORE.lock(|s| s.borrow_mut().forget());
    AHEAD.lock(|a| a.borrow_mut().forget());
}

/// Where the update stands, for the log and the install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No image held or gathered.
    Idle,
    /// It holds the running image whole and serves it.
    Holds(u32),
    /// It gathers this version: its blocks, and those decoded.
    Gathering { version: u32, blocks: u8, held: u8 },
    /// It checks the gathered image and records it.
    Installing(u32),
    /// The image is staged and the swap asked for: it reboots at a quiet
    /// moment.
    Staged(u32),
}

/// Where the update stands, which the task alone writes: its phase, and
/// the last block served with the pieces served of it.
#[derive(Clone, Copy)]
struct Standing {
    phase: Phase,
    serving: (u8, u32),
}

static STANDING: Mutex<CriticalSectionRawMutex, Cell<Standing>> = Mutex::new(Cell::new(Standing {
    phase: Phase::Idle,
    serving: (0, 0),
}));

fn standing<R>(f: impl FnOnce(&mut Standing) -> R) -> R {
    STANDING.lock(|c| {
        let mut s = c.get();
        let r = f(&mut s);
        c.set(s);
        r
    })
}

fn set_phase(p: Phase) {
    standing(|s| s.phase = p);
}

/// Where the update stands.
pub fn phase() -> Phase {
    STANDING.lock(Cell::get).phase
}

impl core::fmt::Display for Phase {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Phase::Idle => f.write_str("idle")?,
            Phase::Holds(v) => {
                let (block, pieces) = STANDING.lock(Cell::get).serving;
                write!(f, "holds:{} serving:{}:{}", v, block, pieces)?
            }
            Phase::Gathering {
                version,
                blocks,
                held,
            } => write!(f, "gathering:{} blocks:{}/{}", version, held, blocks)?,
            Phase::Installing(v) => write!(f, "installing:{}", v)?,
            Phase::Staged(v) => write!(f, "staged:{}", v)?,
        }
        // The image sought, from its seek until the store begins it or
        // another is sought, unless it is the one gathered.
        let gathering = STORE.lock(|s| s.borrow().image());
        match SOUGHT.lock(|s| s.borrow().seek.shown(gathering)) {
            Some((i, true)) => write!(f, " sought:{} proven", i.version),
            Some((i, false)) => write!(f, " sought:{}", i.version),
            None => Ok(()),
        }
    }
}

/// What holds the staged slot now, if anything.
pub fn busy(flash: &super::Flash) -> Option<logic::Busy> {
    logic::busy(slot(flash))
}

/// What holds the staged slot now. An image gathered and staged asks for
/// the swap as its staging ends, so it is busy as a swap asked for.
fn slot(flash: &super::Flash) -> Slot {
    Slot {
        staging: matches!(phase(), Phase::Installing(_)),
        phone: super::phone::holds_slot(),
        swap_asked: bark_image::boot::swap_requested(flash) == Ok(true),
    }
}

/// Whether this node gave up the image of `version`
/// (`bark_image::given_up`): swapped back, or failed as it was staged. A
/// flash that cannot be read gives up nothing.
fn given_up(flash: &super::Flash, version: u32) -> bool {
    bark_image::given_up::contains(flash, version) == Ok(true)
}

// The phone's side (`phone.rs`).

/// The phone's update begins: the phone wins the staged slot, and the
/// image gathered is given up, unless it is being staged or is: then the
/// slot is the mesh's and the phone is refused. Resolves once the store
/// has let go of the slot.
pub async fn yield_to_phone() -> bool {
    match forget().await {
        Some(held) => {
            if held {
                log::info!("update: the phone's image replaces the one gathered");
            }
            true
        }
        None => false,
    }
}

/// Ask the task to forget the image it gathers: whether it held one, once
/// the store has let go of the slot, its head erased, so that a reset
/// finds no image; none if the slot is the mesh's, an image being staged
/// in it or staged.
pub async fn forget() -> Option<bool> {
    // Refused here while an image is staged: the task takes no ask until
    // it is done.
    if matches!(phase(), Phase::Installing(_) | Phase::Staged(_)) {
        return None;
    }
    // With no store this boot nothing is gathered, and the task takes no
    // ask.
    if !USABLE.load(Ordering::Relaxed) {
        return Some(false);
    }
    FORGET.ask(()).await
}
