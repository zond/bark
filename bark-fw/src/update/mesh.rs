//! The node's side of an update over the mesh (spec "Updates over the mesh";
//! `bark-fw/README.md`, "Updates"): it tells the core the image it runs,
//! answers each image a neighbour offers by its policy
//! (`bark_image::policy`), keeps the pieces the core hands it in the store
//! on the external flash (`bark_image::pieces`), checks the image's proof
//! once blocks 0 and 1 are in (`pieces::check_proof`), fills the pieces the
//! core serves, and stages a gathered image as the phone's update does, to
//! reboot into it at a quiet moment.
//!
//! Its task steps the store one flash operation or one part of a piece
//! at a time and lets the executor run between, waiting out the chip's
//! erases and programs with a timer, so that no stretch of its work is
//! longer than `radio::STRETCH` (`README.md`, "Work beside the radio").
//! The radio's task hands pieces straight into the store's queue, and asks
//! this task for the bytes of a piece to serve, which it reads from the
//! running image, memory-mapped in the internal flash, or from the blocks
//! of the gathered image on the external one.

use core::cell::{Cell, RefCell};
use core::sync::atomic::{AtomicU32, Ordering};

use bark_fw_logic::ahead::{self, Ahead, Named};
use bark_image::code::{Encoder, PIECE};
use bark_image::ext_flash::POLL_US;
use bark_image::layout::{ACTIVE, RECORD, STATE};
use bark_image::pieces::{self, Begin, Poll, Store, Table, Tabling};
use bark_image::policy;
use bark_image::{sign, Header, HEADER_LEN};
use bark_proto::update::{Image, Piece, PROOF_BLOCKS};
use bark_proto::wire::{Packet, Update, PIECE_BYTES, PIECE_HEADER_LEN};
use bark_proto::{Frame, UpdateStore};
use embassy_futures::select::{select, select4, Either, Either4};
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, ThreadModeRawMutex};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{with_timeout, Duration, Timer};
use embedded_storage::nor_flash::ReadNorFlash;

use super::{Power, BARK_IMAGE_VERSION};
use crate::ext_flash::{Dfu, CHUNK};
use crate::store::SharedFlash;
use bark_parts::update::BARK_SIGNING_KEYS;

const _: () = assert!(PIECE == PIECE_BYTES);

/// The pieces of the image gathered: the radio's task offers, this one
/// steps. At about 4 KB it is built in place, never on the stack.
static STORE: Mutex<ThreadModeRawMutex, RefCell<Store>> = Mutex::new(RefCell::new(Store::EMPTY));

/// The image the node runs, as it serves it, once checked at boot.
static RUNNING: Mutex<ThreadModeRawMutex, RefCell<Option<Running>>> =
    Mutex::new(RefCell::new(None));

struct Running {
    header: [u8; HEADER_LEN],
    length: u32,
    table: Table,
    /// The slot hashed to the header, and the table is whole.
    checked: bool,
}

/// What the core is to be told: read by the driver's application
/// (`node.rs`). A block decoded is never dropped, or the core would wait
/// for it for ever, so the task waits for room.
static REQUESTS: Channel<CriticalSectionRawMutex, UpdateStore, 4> = Channel::new();

/// What the task waits on beside the store's steps.
struct ToTask {
    /// The newest image a neighbour's section offered.
    offered: Signal<CriticalSectionRawMutex, Image>,
    /// The version the core gave up unproven.
    unproven: Signal<CriticalSectionRawMutex, u32>,
    /// A piece went into the store's queue, or the store let go of its
    /// image.
    piece_in: Signal<CriticalSectionRawMutex, ()>,
    /// A piece the core serves, to fill.
    serve: Signal<CriticalSectionRawMutex, Named>,
}

static TO_TASK: ToTask = ToTask {
    offered: Signal::new(),
    unproven: Signal::new(),
    piece_in: Signal::new(),
    serve: Signal::new(),
};

/// The task's answer to [`ToTask::serve`]: the piece named and whether its
/// bytes were written into `out`, so that a fill that came too late is
/// never taken for the next piece's.
struct Filled {
    served: Signal<CriticalSectionRawMutex, (Named, bool)>,
    out: Mutex<ThreadModeRawMutex, RefCell<[u8; PIECE]>>,
}

static FILLED: Filled = Filled {
    served: Signal::new(),
    out: Mutex::new(RefCell::new([0; PIECE])),
};

/// The piece the core most likely serves next, built while the one before
/// it is on the air (`bark_fw_logic::ahead`).
static AHEAD: Mutex<ThreadModeRawMutex, RefCell<Ahead>> = Mutex::new(RefCell::new(Ahead::EMPTY));

/// Counts each change of the image the store gathers, its begin and its
/// forget, so that a piece built ahead from the store before is never
/// served.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// The pieces the core took, for the 10 s line.
static TAKEN: AtomicU32 = AtomicU32::new(0);

/// The store forgets the image it gathers (`Store::forget`).
fn forget_gathered() {
    STORE.lock(|s| s.borrow_mut().forget());
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Where the update stands, for the log and the quiet moment.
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
            Phase::Idle => f.write_str("idle"),
            Phase::Holds(v) => {
                let (block, pieces) = STANDING.lock(Cell::get).serving;
                write!(f, "holds:{} serving:{}:{}", v, block, pieces)
            }
            Phase::Gathering {
                version,
                blocks,
                held,
            } => write!(f, "gathering:{} blocks:{}/{}", version, held, blocks),
            Phase::Installing(v) => write!(f, "installing:{}", v),
            Phase::Staged(v) => write!(f, "staged:{}", v),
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

/// A neighbour's image newer than this node's (`Action::Offered`).
pub fn offered(image: &Image) {
    TO_TASK.offered.signal(*image);
}

/// The core gave up the image gathered, unproven (`Action::Unproven`).
pub fn unproven(version: u32) {
    TO_TASK.unproven.signal(version);
}

/// Keep a piece (`Action::StorePiece`). One the store has no room for
/// now is lost, as on the air: the holders send others.
pub fn store_piece(piece: &Piece) {
    TAKEN.fetch_add(1, Ordering::Relaxed);
    STORE.lock(|s| s.borrow_mut().offer(piece.block, piece.index, &piece.bytes));
    TO_TASK.piece_in.signal(());
}

/// How long a piece may take to fill: a check of the channel may be held that
/// long for a packet under way (`docs/core-interface.md`, "Radio", rule 8),
/// so one sent later goes on a check older than any the core allows for.
const FILL_WITHIN: Duration = Duration::from_micros(bark_driver::MAX_AIRTIME.as_micros());

/// Write the bytes of the piece `frame` names into it (`Action::Serve`);
/// whether they came in time.
pub async fn serve(frame: &mut Frame) -> bool {
    let Ok(Packet::Update(Update::Piece {
        version,
        block,
        index,
        ..
    })) = Packet::decode(frame.payload())
    else {
        return false;
    };
    let named = (version, block, index);
    FILLED.served.reset();
    TO_TASK.serve.signal(named);
    let filled = async {
        loop {
            let (n, ok) = FILLED.served.wait().await;
            if n == named {
                return ok;
            }
        }
    };
    let Ok(true) = with_timeout(FILL_WITHIN, filled).await else {
        log::warn!(
            "update: piece block={} index={} not filled; not sent",
            block,
            index
        );
        return false;
    };
    let end = usize::from(frame.len);
    FILLED
        .out
        .lock(|o| frame.bytes[PIECE_HEADER_LEN..end].copy_from_slice(&o.borrow()[..]));
    true
}

/// The pieces the core took since boot, each new for a block it lacks
/// (`Action::StorePiece`), whether the store had room for them or not.
pub fn taken() -> u32 {
    TAKEN.load(Ordering::Relaxed)
}

/// The version staged, once the swap is asked for: the node reboots into
/// it at a quiet moment.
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

/// Ask the core to drain, or to take messages again, through the
/// requests, which wakes the driver's step; whether the ask went in.
pub fn ask_drain(want: bool) -> bool {
    let sent = REQUESTS.try_send(UpdateStore::Drain(want)).is_ok();
    if sent {
        match want {
            true => log::info!("update: draining for the reboot: the node takes no message"),
            false => log::info!("update: taking messages again until the reboot may come"),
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
    if matches!(phase(), Phase::Installing(_) | Phase::Staged(_)) {
        return false;
    }
    if let_go().await {
        log::info!("update: the phone's update replaces the image gathered");
    }
    true
}

/// The store forgets the image gathered, if it holds one; whether it did.
/// Resolves once the store has let go of the slot, its head erased, so
/// that a reset finds no image.
async fn let_go() -> bool {
    let held = STORE.lock(|s| s.borrow().image().is_some());
    if held {
        forget_gathered();
        TO_TASK.piece_in.signal(());
    }
    while STORE.lock(|s| s.borrow().busy()) {
        Timer::after_micros(bark_image::ext_flash::PROGRAM_TYP_US.into()).await;
    }
    held
}

// The bench's side (`crate::bench`).

/// The flashes, once the task has opened the store: a forget before then
/// would be undone as it opens. Held in thread mode, where every task
/// runs, as the MPSL's flash is no `Sync`.
#[cfg(feature = "bench")]
static OPENED: ThreadModeMutex<Cell<Option<Flashes>>> = ThreadModeMutex::new(Cell::new(None));

#[cfg(feature = "bench")]
type Flashes = (&'static super::Flash, &'static SharedFlash);

#[cfg(feature = "bench")]
use embassy_sync::blocking_mutex::ThreadModeMutex;

/// [`OPENED`] was set.
#[cfg(feature = "bench")]
static OPENED_NOW: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The bench's `forget`: the image gathered and the versions given up are
/// dropped, unless the staged slot is taken. The task's own state and the
/// core's still name the image until the node reboots.
#[cfg(feature = "bench")]
pub async fn forget() -> Result<(), &'static str> {
    use bark_image::layout::GIVEN_UP;
    let (flash, internal) = loop {
        if let Some(f) = OPENED.lock(Cell::get) {
            break f;
        }
        OPENED_NOW.wait().await;
    };
    if matches!(phase(), Phase::Installing(_) | Phase::Staged(_)) || slot_taken(flash) {
        return Err("the staged slot is taken");
    }
    let_go().await;
    let page = internal.part(GIVEN_UP);
    bark_image::given_up::clear(page)
        .await
        .map_err(|_| "the page of versions given up was not erased")
}

// The task.

/// Run the mesh's update for ever, once the running image is kept.
pub async fn run(flash: &'static super::Flash, internal: &'static SharedFlash) -> ! {
    super::kept_for_mesh().await;
    if crate::ext_flash::with(|_| ()).is_none() {
        log::error!("update: no external flash; nothing gathered or served");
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
async fn answer(flash: &super::Flash, named: Named) {
    let generation = GENERATION.load(Ordering::Relaxed);
    let ahead = AHEAD.lock(|a| {
        FILLED
            .out
            .lock(|o| a.borrow_mut().take(named, generation, &mut o.borrow_mut()))
    });
    let ok = ahead || fill(flash, named, false).await;
    FILLED.served.signal((named, ok));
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

/// Piece `named` into `FILLED`, or into `AHEAD` if `ahead`, which a piece
/// asked for meanwhile cuts short: coded from the block's data pieces,
/// read one at a time, those of the external flash [`CHUNK`] bytes at a
/// time and those of the running image summed [`SUMMED_AT_ONCE`] bytes at
/// a time; the executor runs between each and the next, and between the
/// steps that weigh the code's points. Whether it was built.
async fn fill(flash: &super::Flash, named: Named, ahead: bool) -> bool {
    let (version, block, index) = named;
    let generation = GENERATION.load(Ordering::Relaxed);
    let wanted = || !ahead || !TO_TASK.serve.signaled();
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
        // Kept under the store's generation at the start: one that changed
        // meanwhile may have read another image's bytes.
        true => AHEAD.lock(|a| a.borrow_mut().keep(named, generation, &out)),
        false => FILLED.out.lock(|o| *o.borrow_mut() = out),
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

/// The running image, if the record holds its header and the active slot
/// hashes to it: what the node holds whole and serves. The record keeps
/// the header of the image swapped in; a UF2 leaves none, and a swap
/// back leaves the newer one's, which the version tells.
async fn running(flash: &super::Flash) -> Option<Image> {
    // In a scope of its own, so that the header is not kept in the task's
    // future across the hashing's waits: it is kept once, in `RUNNING`.
    let (image, h) = {
        let mut header = [0u8; HEADER_LEN];
        let at = RECORD.start + bark_image::record::HEADER_AT;
        flash.lock(|f| f.borrow_mut().read(at, &mut header)).ok()?;
        let Ok(h) = Header::decode(&header) else {
            log::info!("update: no header for the running image; it serves none");
            return None;
        };
        if h.version != BARK_IMAGE_VERSION || h.length > ACTIVE.len {
            log::info!(
                "update: the record's header is version {}, not the running {}; it serves none",
                h.version,
                BARK_IMAGE_VERSION
            );
            return None;
        }
        // The key the section names: one this firmware checks it with,
        // else the first slot's.
        crate::at("verify");
        let key = sign::verify(&header, &BARK_SIGNING_KEYS).unwrap_or(header[sign::SIGNED_LEN]);
        let image = pieces::held(h.length, h.version, key)?;
        RUNNING.lock(|r| {
            *r.borrow_mut() = Some(Running {
                header,
                length: h.length,
                table: Table::new(image, &pieces::name(&header)),
                checked: false,
            })
        });
        (image, h)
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
    // The last block, the table's own entry and the firmware's hash: some
    // ten blocks of SHA-256 in one poll, once a boot.
    crate::at("finish");
    let ok = RUNNING.lock(|r| {
        let mut r = r.borrow_mut();
        let r = r.as_mut()?;
        let hashes = tabling.finish(&mut r.table);
        // A table the header does not name would fail every gatherer's
        // proof.
        r.checked = hashes.firmware == h.hash && hashes.table == h.table;
        Some(r.checked)
    });
    if ok != Some(true) {
        log::warn!(
            "update: the running image does not hash to its record's header; it serves none"
        );
        RUNNING.lock(|r| *r.borrow_mut() = None);
        return None;
    }
    Some(image)
}

/// Bytes of the running image hashed by one of its two hashes between two
/// awaits: one block of SHA-256 (FIPS 180-4, §6.2), some 0.15 ms
/// (`bark_image::pieces`, the store's hash). With 256 bytes by both, eight
/// blocks, the longest poll at boot was 2.7 ms (2026-11-14, the bench
/// build's `hash`).
const HASHED_AT_ONCE: usize = 64;

/// One step of the store: `None` without the chip.
fn step() -> Option<Result<Poll, bark_image::ext_flash::Error>> {
    crate::at(STORE.lock(|s| s.borrow().doing()));
    crate::ext_flash::with(|chip| STORE.lock(|s| s.borrow_mut().poll(chip)))
}

/// Whether the phone's update or a swap holds the staged slot.
fn slot_taken(flash: &super::Flash) -> bool {
    super::phone::holds_slot() || bark_image::boot::swap_requested(flash) == Ok(true)
}

/// Whether this node swapped back the image of `version` once
/// (`bark_image::given_up`): it never gathers it again. A flash that
/// cannot be read gives up nothing.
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

/// Tell the core, waiting for room.
async fn tell(r: UpdateStore) {
    REQUESTS.send(r).await;
}

async fn work(flash: &'static super::Flash, internal: &'static SharedFlash) -> ! {
    let held = running(flash).await;
    embassy_futures::yield_now().await;
    match held {
        Some(image) => {
            // The name is the build's, known here alone: the mesh names an
            // image by its version.
            let name = RUNNING.lock(|r| r.borrow().as_ref().map(|r| pieces::name(&r.header)));
            log::info!(
                "update: holds version={} blocks={} name={:02x?} key={}",
                image.version,
                image.blocks,
                name.map(|n| [n[0], n[1], n[2], n[3]]),
                image.key
            );
            set_phase(Phase::Holds(image.version));
            tell(UpdateStore::Holds(image)).await;
        }
        None => set_phase(Phase::Idle),
    }
    // The hash's end, the line above and the store's opening, each a
    // stretch of its own.
    embassy_futures::yield_now().await;
    let idle = || match held {
        Some(i) => Phase::Holds(i.version),
        None => Phase::Idle,
    };
    STORE.lock(|s| s.borrow_mut().reopen());
    while !STORE.lock(|s| s.borrow().opened()) {
        match step() {
            Some(Ok(Poll::Busy)) => Timer::after_micros(POLL_US.into()).await,
            Some(Ok(_)) => embassy_futures::yield_now().await,
            _ => {
                log::error!("update: the store's head could not be read");
                break;
            }
        }
    }
    // What a reset left: gone on with if it is still wanted and proven,
    // proven again since a reset may have come between the decoding of
    // blocks 0 and 1 and the proof; else given up, as after the swap into
    // it. One not yet proven is given up too: the core's bound on it does
    // not outlast a reset, and at most two blocks are lost.
    let mut gather = STORE.lock(|s| s.borrow().image());
    if let Some(i) = gather {
        let unproven = !holds_proof() || proof(&i).await.is_err();
        if i.version <= BARK_IMAGE_VERSION
            || slot_taken(flash)
            || given_up(flash, i.version)
            || unproven
        {
            log::info!(
                "update: version {} gathered before is not wanted; forgotten",
                i.version
            );
            forget_gathered();
            gather = None;
        } else {
            log::info!(
                "update: going on gathering version={} blocks={}",
                i.version,
                i.blocks
            );
        }
    }
    #[cfg(feature = "bench")]
    {
        OPENED.lock(|o| o.set(Some((flash, internal))));
        OPENED_NOW.signal(());
    }
    // The image to tell the core of once the store takes pieces.
    let mut told = false;
    // An image whose header failed its checks: not taken again until a
    // reboot.
    let mut refused: Option<u32> = None;
    // Blocks of the image gathered that failed their check.
    let mut failed: u8 = 0;
    // The block being decoded, for the bench's line as its decode starts.
    #[cfg(feature = "bench")]
    let mut decoding: Option<u8> = None;
    // Each part of a pass ends in an await, so that none runs on into the
    // next within one poll (`README.md`, "Work beside the radio").
    loop {
        if let Some(i) = gather.filter(|_| !told) {
            if STORE.lock(|s| s.borrow().ready()) {
                let from = STORE.lock(|s| s.borrow().lacks()).unwrap_or(i.blocks);
                tell(UpdateStore::Gather { image: i, from }).await;
                told = true;
                set_phase(gathering(&i));
                embassy_futures::yield_now().await;
            }
        }
        if let Some(i) = gather.filter(|_| told && STORE.lock(|s| s.borrow().whole())) {
            match install(internal, &i).await {
                Ok(()) => {
                    set_phase(Phase::Staged(i.version));
                    // The pieces are spent; the staged slot keeps the image.
                    forget_gathered();
                }
                Err(()) => {
                    refused = Some(i.version);
                    forget_gathered();
                    set_phase(idle());
                    tell(UpdateStore::Rejected(i.version)).await;
                }
            }
            gather = None;
            told = false;
            embassy_futures::yield_now().await;
        }
        if let Some(named) = TO_TASK.serve.try_take() {
            answer(flash, named).await;
        }
        let polled = match step() {
            Some(Ok(p)) => p,
            Some(Err(e)) => {
                log::error!("update: the store's flash failed: {:?}", e);
                Timer::after_secs(1).await;
                continue;
            }
            None => Poll::Idle,
        };
        // So that a run can count the task's polls from here to the line
        // of the block decoded.
        #[cfg(feature = "bench")]
        {
            let now = STORE.lock(|s| s.borrow().decoding());
            if core::mem::replace(&mut decoding, now) != now {
                if let Some(b) = now {
                    embassy_futures::yield_now().await;
                    log::info!("update: block {} decoding", b);
                }
            }
        }
        match polled {
            Poll::Again => embassy_futures::yield_now().await,
            // A program of a part may end well before a page's typical
            // time, which is all the datasheet gives.
            Poll::Busy => Timer::after_micros(POLL_US.into()).await,
            Poll::Decoded(b) => {
                let p = gather.map(|i| gathering(&i));
                if let Some(p) = p {
                    set_phase(p);
                }
                let held = match p {
                    Some(Phase::Gathering { held, .. }) => held,
                    _ => 0,
                };
                // The line apart from the step.
                embassy_futures::yield_now().await;
                log::info!(
                    "update: block {} decoded and written, {} of {}",
                    b,
                    held,
                    gather.map_or(0, |i| i.blocks)
                );
                // The block that completes the proof is told only once it
                // holds: the core passes on only a proven image.
                let proved = match gather {
                    Some(i) if b < PROOF_BLOCKS && holds_proof() => Some((i, proof(&i).await)),
                    _ => None,
                };
                match proved {
                    Some((i, Err(e))) => {
                        embassy_futures::yield_now().await;
                        log::warn!(
                            "update: version {} not proven by its blocks 0 and 1 ({:?}); forgotten",
                            i.version,
                            e
                        );
                        forget_gathered();
                        set_phase(idle());
                        tell(UpdateStore::Rejected(i.version)).await;
                        gather = None;
                        told = false;
                    }
                    _ => {
                        if let Some((i, Ok(()))) = proved {
                            embassy_futures::yield_now().await;
                            log::info!(
                                "update: version {} proven by its blocks 0 and 1",
                                i.version
                            );
                        }
                        tell(UpdateStore::Block { index: b, ok: true }).await;
                    }
                }
                embassy_futures::yield_now().await;
            }
            Poll::Failed(b) => {
                embassy_futures::yield_now().await;
                log::warn!("update: block {} failed its check; gathered again", b);
                failed = failed.saturating_add(1);
                if failed == KEEP_FAILING {
                    embassy_futures::yield_now().await;
                    log::warn!(
                        "update: blocks of version {} keep failing their check: two builds under one number?",
                        gather.map_or(0, |i| i.version)
                    );
                }
                tell(UpdateStore::Block {
                    index: b,
                    ok: false,
                })
                .await;
                embassy_futures::yield_now().await;
            }
            Poll::Idle => {
                // Staged, it only serves until the reboot.
                while staged().is_some() {
                    answer(flash, TO_TASK.serve.wait().await).await;
                }
                let wait = select4(
                    select(TO_TASK.offered.wait(), TO_TASK.unproven.wait()),
                    TO_TASK.piece_in.wait(),
                    until_ready(gather, told),
                    TO_TASK.serve.wait(),
                )
                .await;
                match wait {
                    Either4::First(Either::First(image)) => {
                        if let Some(i) = offer(flash, &image, refused).await {
                            gather = Some(i);
                            told = false;
                            failed = 0;
                        }
                        embassy_futures::yield_now().await;
                    }
                    Either4::First(Either::Second(version)) => {
                        if gather.is_some_and(|i| i.version == version) {
                            log::info!("update: version {} given up unproven; forgotten", version);
                            forget_gathered();
                            set_phase(idle());
                            gather = None;
                            told = false;
                        }
                        embassy_futures::yield_now().await;
                    }
                    Either4::Fourth(named) => answer(flash, named).await,
                    _ => {}
                }
            }
        }
    }
}

/// Whether the store holds blocks 0 and 1 of the image it gathers.
fn holds_proof() -> bool {
    STORE.lock(|s| {
        let s = s.borrow();
        s.image().is_some() && s.lacks().is_none_or(|b| b >= PROOF_BLOCKS)
    })
}

/// Whether blocks 0 and 1 the store holds prove `i`
/// (`pieces::check_proof`): its header signed by a key this firmware
/// holds, and naming the table gathered.
async fn proof(i: &Image) -> Result<(), pieces::ProofError> {
    let mut header = [0u8; HEADER_LEN];
    let at = STORE.lock(|s| s.borrow().header_at());
    let read = match at {
        Some(at) => crate::ext_flash::read(at, &mut header).await.is_ok(),
        None => false,
    };
    if !read {
        return Err(pieces::ProofError::Unread);
    }
    crate::at("verify");
    STORE.lock(|s| {
        let s = s.borrow();
        let table = s.table().ok_or(pieces::ProofError::Unread)?;
        pieces::check_proof(&header, table, i, BARK_IMAGE_VERSION, &BARK_SIGNING_KEYS).map(|_| ())
    })
}

/// While a new image's regions are cleared the store is busy, never
/// idle; this only covers the moment between.
async fn until_ready(gather: Option<Image>, told: bool) {
    match gather.is_some() && !told {
        true => Timer::after_millis(10).await,
        false => core::future::pending().await,
    }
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

/// A neighbour offers `image`: the image to gather, if the policy takes
/// it and the store can. Each line in a poll of its own.
async fn offer(flash: &super::Flash, image: &Image, refused: Option<u32>) -> Option<Image> {
    crate::at("offer");
    let o = policy::Offer {
        version: image.version,
        key: image.key,
        running: BARK_IMAGE_VERSION,
        slot_taken: slot_taken(flash),
    };
    let gave_up = given_up(flash, image.version);
    let takes = policy::takes(o, &BARK_SIGNING_KEYS) && refused != Some(image.version) && !gave_up;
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
    if !takes {
        return None;
    }
    embassy_futures::yield_now().await;
    crate::at("offer");
    let begun = STORE.lock(|s| s.borrow_mut().begin(*image));
    GENERATION.fetch_add(1, Ordering::Relaxed);
    match begun {
        Begin::Unfit => {
            log::warn!("update: version {} does not fit the slot", image.version);
            None
        }
        b => {
            log::info!(
                "update: gathering version={} blocks={} ({:?})",
                image.version,
                image.blocks,
                b
            );
            Some(*image)
        }
    }
}

/// The gathered image is whole: check its header and its bytes, record
/// it and ask for the swap, as the phone's update does (`super::commit`).
async fn install(internal: &'static SharedFlash, i: &Image) -> Result<(), ()> {
    set_phase(Phase::Installing(i.version));
    let mut header = [0u8; HEADER_LEN];
    let at = STORE.lock(|s| s.borrow().header_at());
    let read = match at {
        Some(at) => crate::ext_flash::read(at, &mut header).await.is_ok(),
        None => false,
    };
    if !read {
        log::error!("update: version {} whole, its header unread", i.version);
        return Err(());
    }
    // The record is erased as the staging begins, so the power is checked
    // first, and the same reading goes to the commit: a second, lower one
    // would refuse it with the record erased.
    let mut told = false;
    let power: Power = loop {
        let p = super::power();
        if super::swap_allowed(p) {
            break p;
        }
        if !core::mem::replace(&mut told, true) {
            log::info!(
                "update: version {} whole; waiting for the power a swap needs",
                i.version
            );
        }
        Timer::after_secs(60).await;
    };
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
            return Err(());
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
            Err(())
        }
    }
}
