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

use core::cell::{Cell, RefCell};
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bark_fw_logic::ahead::{self, Ahead, Named};
use bark_fw_logic::ask::Mark;
use bark_fw_logic::mesh::{self as logic, Kept, Seek, Slot, Unstaged};
use bark_image::boot::StageError;
use bark_image::code::{Encoder, PIECE};
use bark_image::ext_flash::POLL_US;
use bark_image::layout::{ACTIVE, GIVEN_UP, RECORD, STATE};
use bark_image::pieces::{self, Begin, Poll, ProofError, Store, Table, Tabling};
use bark_image::policy;
use bark_image::{Header, HEADER_LEN};
use bark_proto::update::{Image, Piece};
use bark_proto::wire::{Packet, Update, PIECE_BYTES, PIECE_HEADER_LEN};
use bark_proto::{Frame, Reboot, UpdateStore};
use embassy_futures::select::{select, select3};
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, ThreadModeRawMutex};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{with_timeout, Duration, Instant, Timer};
use embedded_storage::nor_flash::ReadNorFlash;

use super::{Power, BARK_IMAGE_VERSION};
use crate::ext_flash::{Dfu, CHUNK};
use crate::store::SharedFlash;
use crate::turn::Ask;
use bark_parts::update::BARK_SIGNING_KEYS;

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

/// The image the node runs, as it serves it, once checked at boot. It is
/// built into a cell of zeroed memory ([`running`]): as a static's value,
/// its empty form would be copied from the flash at boot.
static RUNNING: Mutex<ThreadModeRawMutex, RefCell<Option<&'static mut Running>>> =
    Mutex::new(RefCell::new(None));

struct Running {
    /// The header as block 1 carries it: the one signature of the key the
    /// image is named with (`Table::header`).
    header: [u8; HEADER_LEN],
    length: u32,
    table: Table,
    /// The slot hashed to the header, and the table is whole.
    checked: bool,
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
/// (`node.rs`). A block decoded is never dropped, or the core would wait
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

// The radio's task's side (`node.rs`).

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
pub fn takes(flash: &super::Flash, image: &Image) -> bool {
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
                log::info!("update: closing for the reboot: the node sends nothing but its ACKs and the attempt under way")
            }
            Reboot::Off => log::info!("update: the power allows no swap: open until it does"),
        }
    }
    sent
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
                log::info!("update: the phone's update replaces the image gathered");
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

// The task.

/// Run the mesh's update for ever, once the running image is kept.
pub async fn run(flash: &'static super::Flash, internal: &'static SharedFlash) -> ! {
    crate::build::update_flashes(flash, internal);
    super::kept_for_mesh().await;
    if crate::ext_flash::with(|_| ()).is_none() {
        log::error!("update: no external flash; nothing gathered or served");
        unusable();
        core::future::pending::<()>().await;
    }
    work(flash, internal).await
}

/// Fill the piece the radio's task asks for, from the piece built ahead if
/// it is that one, else now; then, while it is on the air, build the one
/// most likely asked for next. Between the store's steps, in the same
/// future as they, so that its state shares room with the staging's: a
/// piece asked for while a whole image is checked and staged, about 6 s,
/// is not filled in time.
async fn answer(flash: &super::Flash, (mark, named): (Mark, Named)) {
    let ahead = AHEAD.lock(|a| {
        let mut a = a.borrow_mut();
        let built = a.take(named);
        if let Some(piece) = built {
            FILLED.lock(|p| *p.borrow_mut() = *piece);
        }
        built.is_some()
    });
    let ok = ahead || fill(flash, named, false).await;
    SERVE.answer(mark, ok);
    // The radio's task takes the piece before its line is formatted, and
    // the line is a stretch of its own.
    embassy_futures::yield_now().await;
    if !ok {
        return;
    }
    let (_, block, index) = named;
    let (last, count) = STANDING.lock(Cell::get).serving;
    let count = if last == block { count + 1 } else { 1 };
    standing(|s| s.serving = (block, count));
    log::info!(
        "update: serving block={} piece={} ({} of this block) built={}",
        block,
        index,
        count,
        if ahead { "ahead" } else { "now" }
    );
    embassy_futures::yield_now().await;
    fill(flash, ahead::next(named), true).await;
}

/// Piece `named` into [`FILLED`], or into [`AHEAD`] if `ahead`, which a
/// piece asked for meanwhile cuts short: coded from the block's data pieces,
/// read one at a time, those of the external flash [`CHUNK`] bytes at a
/// time and those of the running image summed [`SUMMED_AT_ONCE`] bytes at
/// a time; the executor runs between each and the next, and between the
/// steps that weigh the code's points. Whether it was built.
async fn fill(flash: &super::Flash, named: Named, ahead: bool) -> bool {
    let (version, block, index) = named;
    let wanted = || !ahead || !SERVE.waits();
    let running = RUNNING.lock(|r| {
        r.borrow()
            .as_ref()
            .filter(|r| r.checked)
            .map(|r| r.table.image())
    });
    let gathered = STORE.lock(|s| s.borrow().image());
    let (image, from_store) = match (running, gathered) {
        (Some(i), _) if i.version == version => (i, false),
        (_, Some(i)) if i.version == version => (i, true),
        _ => return false,
    };
    let n = usize::from(image.pieces(block));
    let Ok(mut encoder) = Encoder::start(n, index) else {
        return false;
    };
    loop {
        crate::at("fill");
        let weighed = encoder.weigh();
        embassy_futures::yield_now().await;
        if !wanted() {
            return false;
        }
        if weighed {
            break;
        }
    }
    for i in 0..n {
        if !encoder.wants(i) {
            continue;
        }
        crate::at("fill");
        if from_store {
            for from in (0..PIECE).step_by(CHUNK) {
                let mut part = [0u8; CHUNK];
                let part = &mut part[..CHUNK.min(PIECE - from)];
                crate::ext_flash::free().await;
                crate::at("fill");
                let read = crate::ext_flash::with(|chip| {
                    STORE.lock(|s| s.borrow().data_piece_part(chip, block, i, from, part))
                })
                .and_then(Result::ok)
                .unwrap_or(false);
                if !read {
                    return false;
                }
                encoder.add_part(i, from, part);
                embassy_futures::yield_now().await;
                if !wanted() {
                    return false;
                }
            }
        } else {
            let mut piece = [0u8; PIECE];
            if !running_piece(flash, block, i, &mut piece) {
                return false;
            }
            for from in (0..PIECE).step_by(SUMMED_AT_ONCE) {
                crate::at("fill");
                let to = PIECE.min(from + SUMMED_AT_ONCE);
                encoder.add_part(i, from, &piece[from..to]);
                embassy_futures::yield_now().await;
                if !wanted() {
                    return false;
                }
            }
        }
    }
    crate::at("fill");
    let out = encoder.finish();
    match ahead {
        true => AHEAD.lock(|a| a.borrow_mut().keep(named, &out)),
        false => FILLED.lock(|p| *p.borrow_mut() = out),
    }
    true
}

/// Bytes of a piece of the running image added into a coded one between
/// two awaits. A whole piece's sums are 3 500 cycles by
/// `bark_image::code`'s count, which the weights there took four and a
/// half times on the chip: some 0.25 ms, so a quarter at a time.
const SUMMED_AT_ONCE: usize = 64;

/// Data piece `i` of block `block` of the running image: the table's, or
/// the packed image's, its header then the active slot, padded with zeros.
fn running_piece(flash: &super::Flash, block: u8, i: usize, out: &mut [u8; PIECE]) -> bool {
    RUNNING.lock(|r| {
        let r = r.borrow();
        let Some(r) = r.as_ref() else {
            return false;
        };
        if block == 0 {
            return r.table.piece(i).map(|p| *out = *p).is_some();
        }
        pieces::held_piece(&r.header, r.length, block, i, out, |at, bytes| {
            flash.lock(|f| f.borrow_mut().read(ACTIVE.start + at, bytes))
        })
        .is_ok()
    })
}

/// The running image, if the record holds its header, a signature in it
/// verifies under a key this firmware holds, and the active slot hashes to
/// it: what the node holds whole and serves, named with the first such key
/// and carrying that signature alone (spec "Updates over the mesh"). The
/// record keeps two headers, found by their version
/// (`bark_image::record::own`): the image swapped in names itself first,
/// and after a swap back the image swapped out again finds its own in the
/// second place; a UF2 made without one leaves neither.
async fn running(flash: &super::Flash) -> Option<(Image, [u8; 4])> {
    // In a scope of its own, so that the header is not kept in the task's
    // future across the hashing's waits: it is kept once, in `RUNNING`.
    let h = {
        let mut header = [0u8; HEADER_LEN];
        let mut found = false;
        for at in bark_image::record::PLACES {
            let at = RECORD.start + at;
            flash.lock(|f| f.borrow_mut().read(at, &mut header)).ok()?;
            if bark_image::record::own(&header, BARK_IMAGE_VERSION) {
                found = true;
                break;
            }
        }
        let h = match Header::decode(&header) {
            Ok(h) if found && h.length <= ACTIVE.len => h,
            _ => {
                log::info!(
                    "update: the record holds no header of the running version {}; it serves none",
                    BARK_IMAGE_VERSION
                );
                return None;
            }
        };
        crate::at("verify");
        let table = match Table::new(&header, &BARK_SIGNING_KEYS) {
            Ok(t) => t,
            Err(e) => match crate::build::forged_table(&header) {
                Some(t) => t,
                None => {
                    log::warn!(
                        "update: the running image's header proves nothing here ({:?}); it serves none",
                        e
                    );
                    return None;
                }
            },
        };
        // Once a boot, as `run` calls this once.
        static CELL: static_cell::StaticCell<Running> = static_cell::StaticCell::new();
        let running = CELL.init(Running {
            header: table.header(),
            length: h.length,
            table,
            checked: false,
        });
        RUNNING.lock(|r| *r.borrow_mut() = Some(running));
        h
    };
    let mut tabling = Tabling::new();
    let mut done = 0;
    // The header, then the slot, a block of SHA-256 at a time from flash,
    // each of the two hashes in a poll of its own.
    let total = HEADER_LEN as u32 + h.length;
    let mut buf = [0u8; HASHED_AT_ONCE];
    while done < total {
        crate::at("hash");
        let n = (total - done).min(HASHED_AT_ONCE as u32) as usize;
        let read = RUNNING.lock(|r| {
            let r = r.borrow();
            let r = r.as_ref()?;
            if done < HEADER_LEN as u32 {
                let n = n.min(HEADER_LEN - done as usize);
                buf[..n].copy_from_slice(&r.header[done as usize..done as usize + n]);
                return Some(n);
            }
            let at = ACTIVE.start + done - HEADER_LEN as u32;
            flash
                .lock(|f| f.borrow_mut().read(at, &mut buf[..n]))
                .ok()?;
            Some(n)
        });
        let Some(n) = read else {
            RUNNING.lock(|r| *r.borrow_mut() = None);
            return None;
        };
        tabling.firmware(&buf[..n]);
        embassy_futures::yield_now().await;
        crate::at("hash");
        RUNNING.lock(|r| {
            if let Some(r) = r.borrow_mut().as_mut() {
                tabling.blocks(&mut r.table, &buf[..n]);
            }
        });
        done += n as u32;
        embassy_futures::yield_now().await;
    }
    // The last block, the entries' hash and the firmware's: some ten
    // blocks of SHA-256 in one poll, once a boot.
    crate::at("finish");
    let image = RUNNING.lock(|r| {
        let mut r = r.borrow_mut();
        let r = r.as_mut()?;
        let hashes = tabling.finish(&mut r.table);
        // A table the header does not name would fail every gatherer's
        // proof.
        r.checked = hashes.firmware == h.hash && hashes.table == h.table;
        r.checked.then(|| r.table.image())
    });
    let Some(image) = image else {
        log::warn!(
            "update: the running image does not hash to its record's header; it serves none"
        );
        RUNNING.lock(|r| *r.borrow_mut() = None);
        return None;
    };
    Some((image, [h.hash[0], h.hash[1], h.hash[2], h.hash[3]]))
}

/// Bytes of the running image hashed by one of its two hashes between two
/// awaits: one block of SHA-256 (FIPS 180-4, §6.2), some 0.15 ms
/// (`bark_image::pieces`, the store's hash). With 256 bytes by both, eight
/// blocks, the longest poll at boot was 2.7 ms (2026-11-14, the bench
/// build's `hash`).
const HASHED_AT_ONCE: usize = 64;

/// Bytes of each of the table's pieces decoded between two awaits. A byte
/// of each of three pieces is nine products of a factor and a byte, each
/// two logarithms and a power, some 60 cycles by the 27 a logarithm took
/// on the chip (`bark_image::code`): 8.4 µs at 64 MHz. 16 bytes are some
/// 0.14 ms, with the factors worked out again for each part, within
/// `radio::STRETCH`.
const DECODED_AT_ONCE: usize = 16;

/// One step of the store: `None` without the chip.
fn step() -> Option<Result<Poll, bark_image::ext_flash::Error>> {
    crate::at(STORE.lock(|s| s.borrow().doing()));
    crate::ext_flash::with(|chip| STORE.lock(|s| s.borrow_mut().poll(chip)))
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

/// Failed blocks of one image after which the node says its blocks keep
/// failing. A failed block is gathered again, the store's one answer to a
/// failure; on one build the frames' and the slots' CRCs leave a block no
/// cause to fail, so one failure is taken for a fault and a second for
/// that answer not helping: pieces of another build under the same
/// version, which the mesh cannot tell apart
/// (spec "Updates over the mesh").
const KEEP_FAILING: u8 = 2;

/// How long a whole image waits before the power is read again for its
/// swap: as often as the battery is read on battery, so that each look
/// sees a new reading (`bark_driver::BATTERY_EVERY`).
const POWER_AGAIN: Duration = Duration::from_micros(bark_driver::BATTERY_EVERY.as_micros());

/// Tell the core, waiting for room.
async fn tell(r: UpdateStore) {
    REQUESTS.send(r).await;
}

/// What the task does with the table sought at one step.
enum Seeking {
    /// Nothing to do.
    Idle,
    /// A part was done; more follows.
    Again,
    /// The core sought it again.
    Sought(Image),
    /// It decoded and was checked.
    Checked(Image, Result<(), ProofError>),
}

/// One step of the table sought: a log of a seek, a part of its decoding,
/// or its check.
fn seeking() -> Seeking {
    SOUGHT.lock(|s| {
        let mut s = s.borrow_mut();
        let Some(image) = s.seek.image() else {
            return Seeking::Idle;
        };
        if let Some(i) = s.seek.unlogged() {
            return Seeking::Sought(i);
        }
        if s.table.complete() {
            crate::at("table");
            s.table.decode_part(DECODED_AT_ONCE);
            return Seeking::Again;
        }
        if s.seek.proven().is_some() || s.table.bytes().is_none() {
            return Seeking::Idle;
        }
        // The signature's check is one call into the library, some 45 ms
        // (`README.md`, "Work beside the radio").
        crate::at("verify");
        let checked = pieces::check_proof(&s.table, BARK_IMAGE_VERSION, &BARK_SIGNING_KEYS);
        s.seek.checked(checked.is_ok());
        if checked.is_err() {
            s.table.again();
        }
        Seeking::Checked(image, checked.map(drop))
    })
}

/// Why a staging of `e` did not end: a verdict on the image, or one cut
/// short.
fn unstaged(e: StageError) -> Unstaged {
    match e {
        e if e.verdict() => Unstaged::Image,
        StageError::Flash(_) => Unstaged::Flash,
        _ => Unstaged::Node,
    }
}

/// What the task gathers.
struct Gathering {
    /// The image the store gathers.
    image: Image,
    /// Blocks of it that failed their check.
    failed: u8,
    /// Its stagings the flash or the node's state cut short.
    unstaged: u8,
    /// Whole, when the power is next read for its swap.
    power_at: Option<Instant>,
}

impl Gathering {
    fn new(image: Image) -> Gathering {
        Gathering {
            image,
            failed: 0,
            unstaged: 0,
            power_at: None,
        }
    }
}

/// The blocks the store holds of the image it gathers, as the core is
/// told them: block 0 among them, held in RAM from the store's beginning
/// and in its head once its regions are cleared.
fn held() -> u64 {
    STORE.lock(|s| s.borrow().held()) | 1
}

async fn work(flash: &'static super::Flash, internal: &'static SharedFlash) -> ! {
    let held_image = running(flash).await;
    embassy_futures::yield_now().await;
    match held_image {
        Some((image, hash)) => {
            // The hash's first bytes tell builds apart, which the mesh
            // names by version alone.
            log::info!(
                "update: holds version={} blocks={} key={} hash={:02x?}",
                image.version,
                image.blocks,
                image.key,
                hash
            );
            set_phase(Phase::Holds(image.version));
            tell(UpdateStore::Holds(image)).await;
        }
        None => set_phase(Phase::Idle),
    }
    // The hash's end, the line above and the store's opening, each a
    // stretch of its own.
    embassy_futures::yield_now().await;
    STORE.lock(|s| s.borrow_mut().reopen());
    while !STORE.lock(|s| s.borrow().opened()) {
        match step() {
            Some(Ok(Poll::Busy)) => Timer::after_micros(POLL_US.into()).await,
            Some(Ok(_)) => embassy_futures::yield_now().await,
            _ => {
                log::error!(
                    "update: the store's head could not be read; nothing gathered this boot"
                );
                unusable();
                break;
            }
        }
    }
    // A gather a reset left is told before any ask is taken, so that the
    // core and the store name one image from the start. A store that
    // could not open gathers none.
    let mut gather = match USABLE.load(Ordering::Relaxed) {
        true => kept_gather(flash).await,
        false => None,
    };
    if let (Some(s), Some(g)) = (
        logic::refused_wait_s(REFUSED.load(Ordering::Relaxed)),
        gather.as_mut(),
    ) {
        g.power_at = Some(Instant::now() + Duration::from_secs(s.into()));
        embassy_futures::yield_now().await;
        log::warn!(
            "update: version {} is not staged again for {} s, as the loader refused it",
            g.image.version,
            s
        );
    }
    if let Some(g) = gather.as_ref() {
        tell(UpdateStore::Gather {
            image: g.image,
            held: held(),
        })
        .await;
    }
    let mut pass = Pass {
        flash,
        internal,
        held: held_image.map(|(i, _)| i),
        gather,
        asked: None,
        forgetting: None,
        failing: Failing::default(),
    };
    // Each part of a pass ends in an await, so that none runs on into the
    // next within one poll (`README.md`, "Work beside the radio").
    loop {
        // The core's asks first, at every pass.
        let sought = seek_step().await;
        pass.gather_asked().await;
        pass.stage_whole().await;
        if let Some(asked) = SERVE.take() {
            answer(flash, asked).await;
        }
        pass.forget().await;
        pass.step_store(sought).await;
    }
}

/// What the task's loop keeps from one pass to the next.
struct Pass {
    flash: &'static super::Flash,
    internal: &'static SharedFlash,
    /// The image the node runs, if it holds it to serve.
    held: Option<Image>,
    /// What the store gathers.
    gather: Option<Gathering>,
    /// The gather the core asked for last, not yet begun.
    asked: Option<Image>,
    /// An ask to forget the image gathered, taken and not yet answered,
    /// and whether an image was held.
    forgetting: Option<(Mark, bool)>,
    failing: Failing,
}

/// The store's flash failing: when it was last logged, and the failures
/// since, so that one that keeps failing logs a line at most every
/// [`bark_driver::FAULT_LOG_EVERY`], as the driver's faults do; and the
/// failed steps since the store last came to an outcome, which space the
/// next (`logic::store_again_s`), and when it is due.
#[derive(Default)]
struct Failing {
    logged: Option<Instant>,
    unlogged: u32,
    in_a_row: u32,
    again_at: Option<Instant>,
}

/// How often a store whose flash keeps failing is logged.
const FAULT_LOG_EVERY: Duration = Duration::from_micros(bark_driver::FAULT_LOG_EVERY.as_micros());

/// The table sought's step, and its log or its proof told the core:
/// whether it did anything.
async fn seek_step() -> bool {
    let sought = seeking();
    let stepped = !matches!(sought, Seeking::Idle);
    match sought {
        Seeking::Idle => {}
        Seeking::Again => embassy_futures::yield_now().await,
        Seeking::Sought(image) => {
            embassy_futures::yield_now().await;
            log::info!(
                "update: seeking version={} blocks={} key={}",
                image.version,
                image.blocks,
                image.key
            );
        }
        Seeking::Checked(image, checked) => {
            embassy_futures::yield_now().await;
            match checked {
                Ok(()) => log::info!("update: table of version {} proven", image.version),
                Err(e) => log::warn!(
                    "update: table of version {} not proven ({:?}); its seek ends",
                    image.version,
                    e
                ),
            }
            tell(UpdateStore::Proof {
                image,
                ok: checked.is_ok(),
            })
            .await;
        }
    }
    stepped
}

impl Pass {
    /// The phase with nothing gathered.
    fn idle(&self) -> Phase {
        match self.held {
            Some(i) => Phase::Holds(i.version),
            None => Phase::Idle,
        }
    }

    /// The core's ask to gather an image, answered or begun.
    async fn gather_asked(&mut self) {
        if let Some(i) = GATHER.try_take() {
            self.asked = Some(i);
        }
        let Some(i) = self.asked.take() else {
            return;
        };
        let store = self.gather.as_ref().map(|g| g.image);
        let proven = SOUGHT.lock(|s| s.borrow().seek.proven());
        match logic::gather(i, busy(self.flash), store, proven) {
            logic::Gather::NotNow(why) => log::info!(
                "update: table of version {} proven; not gathered now: {}",
                i.version,
                why.text()
            ),
            logic::Gather::NotProven => log::info!(
                "update: gather of version {} asked, its table not held proven; not answered",
                i.version
            ),
            logic::Gather::Older => log::warn!(
                "update: gather of version {} asked while the store gathers a newer one; not answered",
                i.version
            ),
            logic::Gather::Gathers => {
                tell(UpdateStore::Gather {
                    image: i,
                    held: held(),
                })
                .await;
            }
            logic::Gather::Begin => {
                let begun = STORE
                    .lock(|st| SOUGHT.lock(|s| st.borrow_mut().begin(&s.borrow().table)));
                match begun {
                    // Not reached: the store opens before the loop, and
                    // one that could not is not used, nor offered to.
                    Begin::Opening => {}
                    Begin::Unfit => {
                        log::warn!("update: version {} does not fit the slot", i.version);
                        give_up(self.flash, self.internal, i.version, Unstaged::Image).await;
                    }
                    b => {
                        // The store holds the table now.
                        SOUGHT.lock(|s| s.borrow_mut().seek.begun());
                        AHEAD.lock(|a| a.borrow_mut().forget());
                        self.gather = Some(Gathering::new(i));
                        set_phase(gathering(&i));
                        // Told at once, so that the core gathers what
                        // the store does; the pieces handed while the
                        // store clears its regions are refused.
                        tell(UpdateStore::Gather {
                            image: i,
                            held: held(),
                        })
                        .await;
                        embassy_futures::yield_now().await;
                        log::info!(
                            "update: gathering version={} blocks={} ({:?})",
                            i.version,
                            i.blocks,
                            b
                        );
                    }
                }
            }
        }
        embassy_futures::yield_now().await;
    }

    /// The whole image staged, once the power allows its swap.
    async fn stage_whole(&mut self) {
        let whole = self
            .gather
            .as_ref()
            .filter(|_| STORE.lock(|s| s.borrow().whole()))
            .map(|g| (g.image, g.power_at));
        let Some((i, power_at)) = whole else {
            return;
        };
        let now = Instant::now();
        if power_at.is_none_or(|t| now >= t) {
            let power = super::power();
            if super::swap_allowed(power) {
                match install(self.internal, &i, power).await {
                    Ok(()) => {
                        // The store keeps the image until the reboot,
                        // which forgets it as no longer above the
                        // running one: the node holds it, and serves it.
                        self.gather = None;
                        set_phase(Phase::Staged(i.version));
                        tell(UpdateStore::Holds(i)).await;
                    }
                    Err(why) if why.gives_up() => {
                        self.gather = None;
                        forget_gathered();
                        set_phase(self.idle());
                        give_up(self.flash, self.internal, i.version, why).await;
                    }
                    Err(why) => {
                        // No verdict on the image: it stays whole in
                        // the store, and is staged again.
                        set_phase(gathering(&i));
                        let wait = self.gather.as_mut().map_or(0, |g| {
                            g.unstaged = g.unstaged.saturating_add(1);
                            let s = logic::staging_again_s(g.unstaged);
                            g.power_at = Some(Instant::now() + Duration::from_secs(s.into()));
                            s
                        });
                        embassy_futures::yield_now().await;
                        log::warn!(
                            "update: version {} not staged ({:?}); staged again in {} s",
                            i.version,
                            why,
                            wait
                        );
                    }
                }
            } else {
                if power_at.is_none() {
                    log::info!(
                        "update: version {} whole; waiting for the power a swap needs",
                        i.version
                    );
                }
                if let Some(g) = self.gather.as_mut() {
                    g.power_at = Some(now + POWER_AGAIN);
                }
            }
        }
        embassy_futures::yield_now().await;
    }

    /// An ask to forget the image gathered, taken; answered once the
    /// store has let go of the slot.
    async fn forget(&mut self) {
        if let Some((mark, ())) = FORGET.take() {
            if staged().is_some() {
                // The slot is the mesh's.
                FORGET.answer(mark, None);
            } else {
                let held = STORE.lock(|s| s.borrow().image().is_some());
                if held {
                    forget_gathered();
                    set_phase(self.idle());
                }
                // The core was told of the gather as the store began it,
                // and is told it ends: the version is not given up.
                if let Some(g) = self.gather.take() {
                    tell(UpdateStore::Dropped(g.image)).await;
                    embassy_futures::yield_now().await;
                    log::info!(
                        "update: version {} gathered no more: the staged slot is taken",
                        g.image.version
                    );
                }
                self.forgetting = Some((mark, held));
            }
        }
        if !STORE.lock(|s| s.borrow().busy()) {
            if let Some((mark, held)) = self.forgetting.take() {
                FORGET.answer(mark, Some(held));
            }
        }
    }

    /// One step of the store, and what it ended told; with nothing to do
    /// and nothing `sought` this pass, a wait for the next ask.
    async fn step_store(&mut self, sought: bool) {
        // A store that could not open is not stepped: it would fail again
        // each pass. One whose flash failed waits its turn, the rest of
        // the pass going on.
        let now = Instant::now();
        let waits = self.failing.again_at.is_some_and(|t| now < t);
        let stepped = (USABLE.load(Ordering::Relaxed) && !waits)
            .then(step)
            .flatten();
        let polled = match stepped {
            Some(Ok(p)) => {
                // An outcome, past every read back before it; a step
                // under way, `Busy` or `Again`, may be the erase or
                // program the next failure follows.
                if matches!(p, Poll::Decoded(_) | Poll::Failed(_) | Poll::Idle) {
                    self.failing.in_a_row = 0;
                }
                self.failing.again_at = None;
                p
            }
            Some(Err(e)) => {
                let f = &mut self.failing;
                f.in_a_row = f.in_a_row.saturating_add(1);
                let wait = logic::store_again_s(f.in_a_row);
                f.again_at = Some(now + Duration::from_secs(wait.into()));
                if f.logged.is_none_or(|t| now >= t + FAULT_LOG_EVERY) {
                    let unlogged = core::mem::take(&mut f.unlogged);
                    f.logged = Some(now);
                    embassy_futures::yield_now().await;
                    log::error!(
                        "update: the store's flash failed: {:?} ({} more since the last line); stepped again in {} s",
                        e,
                        unlogged,
                        wait
                    );
                } else {
                    f.unlogged = f.unlogged.saturating_add(1);
                }
                embassy_futures::yield_now().await;
                return;
            }
            None => Poll::Idle,
        };
        if let Some(more) = crate::build::update_stepped(|| STORE.lock(|s| s.borrow().decoding())) {
            more.await;
        }
        match (polled, self.gather.as_mut()) {
            (Poll::Again, _) => embassy_futures::yield_now().await,
            // A program of a part may end well before a page's typical
            // time, which is all the datasheet gives.
            (Poll::Busy, _) => Timer::after_micros(POLL_US.into()).await,
            (Poll::Decoded(b), Some(g)) => {
                let image = g.image;
                let p = gathering(&image);
                set_phase(p);
                let held = match p {
                    Phase::Gathering { held, .. } => held,
                    _ => 0,
                };
                // The line apart from the step.
                embassy_futures::yield_now().await;
                log::info!(
                    "update: block {} of version {} decoded and written, {} of {}",
                    b,
                    image.version,
                    held,
                    image.blocks
                );
                tell(UpdateStore::Block {
                    image,
                    index: b,
                    ok: true,
                })
                .await;
                embassy_futures::yield_now().await;
            }
            (Poll::Failed(b), Some(g)) => {
                let image = g.image;
                g.failed = g.failed.saturating_add(1);
                let failing = g.failed == KEEP_FAILING;
                embassy_futures::yield_now().await;
                log::warn!("update: block {} failed its check; gathered again", b);
                if failing {
                    embassy_futures::yield_now().await;
                    log::warn!(
                        "update: blocks of version {} keep failing their check: two builds under one number?",
                        image.version
                    );
                }
                tell(UpdateStore::Block {
                    image,
                    index: b,
                    ok: false,
                })
                .await;
                embassy_futures::yield_now().await;
            }
            // A block of no gather: nothing to tell.
            (Poll::Decoded(_) | Poll::Failed(_), None) => embassy_futures::yield_now().await,
            (Poll::Idle, _) => {
                // More of the table sought, or an ask, waits.
                let more = sought || GATHER.signaled() || self.asked.is_some();
                if more {
                    embassy_futures::yield_now().await;
                    return;
                }
                let power_at = self.gather.as_ref().and_then(|g| g.power_at);
                let due = match (power_at, self.failing.again_at) {
                    (Some(p), Some(a)) => Some(p.min(a)),
                    (p, a) => p.or(a),
                };
                let timer = async {
                    match due {
                        Some(t) => Timer::at(t).await,
                        None => core::future::pending().await,
                    }
                };
                select3(WAKE.wait(), select(SERVE.asked(), FORGET.asked()), timer).await;
            }
        }
    }
}

/// What a reset left in the store: gone on with if it is still wanted and
/// the table the store kept proves it again, the checks that cost nothing
/// first; else forgotten, as after the swap into it.
async fn kept_gather(flash: &super::Flash) -> Option<Gathering> {
    let image = STORE.lock(|s| s.borrow().image())?;
    let gave_up = given_up(flash, image.version);
    let why = match logic::kept(image, BARK_IMAGE_VERSION, gave_up, busy(flash)) {
        Kept::Prove => {
            embassy_futures::yield_now().await;
            crate::at("verify");
            let proof = STORE.lock(|s| {
                let s = s.borrow();
                let table = s.table().ok_or(ProofError::Unread)?;
                pieces::check_proof(table, BARK_IMAGE_VERSION, &BARK_SIGNING_KEYS).map(drop)
            });
            embassy_futures::yield_now().await;
            match proof {
                Ok(()) => {
                    log::info!(
                        "update: going on gathering version={} blocks={}, its table proven again",
                        image.version,
                        image.blocks
                    );
                    set_phase(gathering(&image));
                    return Some(Gathering::new(image));
                }
                Err(e) => {
                    log::info!(
                        "update: version {} gathered before is not wanted (its table does not prove it: {:?}); forgotten",
                        image.version,
                        e
                    );
                    forget_gathered();
                    return None;
                }
            }
        }
        why => why,
    };
    log::info!(
        "update: version {} gathered before is not wanted ({}); forgotten",
        image.version,
        why.text()
    );
    forget_gathered();
    None
}

/// The phase of gathering `i`: the blocks decoded so far.
fn gathering(i: &Image) -> Phase {
    let held = STORE.lock(|s| s.borrow().decoded());
    Phase::Gathering {
        version: i.version,
        blocks: i.blocks,
        held,
    }
}

/// The image of `version` is wrong, `why`: kept in the page of versions
/// given up, which the policy takes no more, and the core told
/// (`UpdateStore::Rejected`).
async fn give_up(
    flash: &super::Flash,
    internal: &'static SharedFlash,
    version: u32,
    why: Unstaged,
) {
    crate::at("give up");
    match bark_image::given_up::add_after(flash, internal.part(GIVEN_UP), version).await {
        Ok(()) => log::warn!(
            "update: version {} given up: never gathered again ({:?})",
            version,
            why
        ),
        Err(e) => log::error!("update: version {} not kept as given up: {:?}", version, e),
    }
    tell(UpdateStore::Rejected(version)).await;
}

/// The gathered image is whole: check its header and its bytes, record
/// it and ask for the swap, as the phone's update does (`super::commit`),
/// on the reading of the power that let it start.
async fn install(internal: &'static SharedFlash, i: &Image, power: Power) -> Result<(), Unstaged> {
    set_phase(Phase::Installing(i.version));
    let mut header = [0u8; HEADER_LEN];
    let at = STORE.lock(|s| s.borrow().header_at());
    let read = match at {
        Some(at) => crate::ext_flash::read(at, &mut header).await.is_ok(),
        None => false,
    };
    if !read {
        log::error!("update: version {} whole, its header unread", i.version);
        return Err(Unstaged::Flash);
    }
    // The commit is judged on the reading of the power that let the
    // staging start.
    let part = |r| internal.part(r);
    crate::at("stage");
    let written = bark_image::boot::Stager::written(
        part(RECORD),
        part(STATE),
        Dfu,
        &header,
        BARK_IMAGE_VERSION,
        &BARK_SIGNING_KEYS,
    )
    .await;
    let mut staging = match written {
        Ok(s) => Some(s),
        Err(e) => {
            log::error!("update: version {} refused={:?}", i.version, e);
            return Err(unstaged(e));
        }
    };
    crate::at("commit");
    match super::commit(&mut staging, power).await {
        Ok(h) => {
            log::info!(
                "update: version={} length={} whole and checked: the loader swaps it in at the next boot",
                h.version,
                h.length
            );
            Ok(())
        }
        Err(e) => {
            log::error!("update: version {} refused={:?}", i.version, e);
            Err(match e {
                super::Refused::Stage(e) => unstaged(e),
                super::Refused::Nothing | super::Refused::BatteryLow => Unstaged::Node,
            })
        }
    }
}
