//! The mailbox (spec "Mailbox"; `bark_app_layer::mailbox`): an
//! application on the node beside the phone link, its ring on the
//! external flash (`bark_image::layout::external::MAILBOX`). Its people,
//! their tags and keys, come from the phones' records (`phones.rs`),
//! which keep what it moves on. Every node keeps every message in it, its
//! phones' and its guests' (spec "Phone link", Receiving).
//!
//! The mailbox lives in a static, used by the node's loop (`node/`:
//! what the core delivers, the replies it sends) and by the phone link
//! (`ble/`: Home, and each phone's Inbox, read and confirmed). It reads
//! the ring when asked, 2.1 ms a slot on the external flash's bus, and
//! never waits on a write: what it writes is queued, and [`run`] does it
//! on the external flash with the executor free while the chip writes
//! (`ext_flash.rs`). A look through the ring for a phone, as it reads or
//! confirms, goes a step at a time with an await between ([`find`],
//! [`clear`]). A message the core delivered is confirmed to the core
//! only once its slot is written, so that one taken is not lost to a
//! reboot meanwhile (`node/app.rs`).

use core::cell::RefCell;

use bark_app_layer::flash_ring::{took, FlashRing, Op, Region};
use bark_app_layer::mailbox::{
    Arrival, Confirming, Found, Mailbox, Search, Step, MAX_SLOTS, SLOTS_PER_PAGE, SLOT_LEN,
};
use bark_image::ext_flash::{read_us, PROGRAM_TYP_US};
use bark_image::layout::{external, PAGE};
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::WireId;
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, ThreadModeRawMutex};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::Instant;
use embedded_storage::nor_flash::ReadNorFlash;

use crate::ext_flash;

/// The ring, on the external flash.
pub struct Ring;

impl Region for Ring {
    fn pages(&self) -> u32 {
        external::MAILBOX.len / PAGE
    }

    fn read(&self, offset: u32, out: &mut [u8]) {
        let read = ext_flash::with(|c| c.read(external::MAILBOX.start + offset, out));
        if read != Some(Ok(())) {
            // As erased: no item.
            out.fill(0xff);
        }
    }
}

type Home = Mailbox<FlashRing<Ring>>;

// The index the mailbox keeps of its ring has room for every slot of the
// layout's region: a changed layout fails the build, not every boot.
const _: () = assert!((external::MAILBOX.len / PAGE * SLOTS_PER_PAGE) as usize <= MAX_SLOTS);

// The mailbox is built at boot into a cell in zeroed RAM: a static with a
// non-zero initial value would keep a copy of it in flash. Its users all
// run in thread mode, and a read of the ring holds it for a millisecond,
// or until an erase under way ends: so it masks no interrupt.
static HOME: Mutex<ThreadModeRawMutex, RefCell<Option<&'static mut Home>>> =
    Mutex::new(RefCell::new(None));
static HOME_CELL: static_cell::StaticCell<Home> = static_cell::StaticCell::new();

/// Raised when the mailbox has queued a write.
static WRITE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// Open the mailbox as it was before the reboot, once at boot, after
/// `ext_flash::init`, with its people from their records: every slot of
/// the ring is read, and the time it takes is logged, the external
/// flash's bus speed on the board. Without the external flash there is
/// no mailbox this boot: the core is told that the application takes no
/// messages and nothing is placed (`node/app.rs`), and no phone makes the
/// node its home, and Node's `faults` says the flash fails (`ble/`); so
/// too from the first item not written.
pub fn open() {
    if !ext_flash::present() {
        log::warn!("mailbox: none this boot, the external flash is absent");
        return;
    }
    let t0 = Instant::now();
    let m = Mailbox::new(FlashRing::open(Ring), crate::node_id());
    let ms = t0.elapsed().as_millis();
    let m = HOME_CELL.init(m);
    HOME.lock(|c| *c.borrow_mut() = Some(m));
    crate::phones::to_mailbox();
    let (home, oldest, newest) =
        with(|m| (m.is_home(), m.oldest(), m.newest())).unwrap_or_default();
    log::info!(
        "mailbox: home={} oldest={} newest={}, {} slots read in {} ms",
        home,
        oldest,
        newest,
        Ring.pages() * SLOTS_PER_PAGE,
        ms
    );
}

/// Use the mailbox; what `f` queues is written soon after.
pub fn with<R>(f: impl FnOnce(&mut Home) -> R) -> Option<R> {
    let (r, queued) = HOME.lock(|c| {
        let mut c = c.borrow_mut();
        let m = c.as_mut()?;
        let r = f(m);
        Some((r, !m.ring().idle()))
    })?;
    if queued {
        WRITE.signal(());
    }
    Some(r)
}

/// Whether the node's application takes messages into the mailbox: it
/// opened this boot and has not stopped ([`stop`]).
pub fn takes() -> bool {
    with(|m| m.takes()).unwrap_or(false)
}

/// An item the node placed was not written: the mailbox takes no more
/// this boot (`Mailbox::stop`).
pub fn stop() {
    with(|m| m.stop());
}

/// Whether every write asked for is done.
pub fn idle() -> bool {
    with(|m| m.ring().idle()).unwrap_or(true)
}

/// A payload the core delivered, into the mailbox; a fetch taken moves
/// its person's last fetch, which their record keeps, and its command
/// runs on the records (`phones::fetched`). What it was, none with no
/// mailbox.
pub fn arrive(msg_id: WireId, payload: &[u8]) -> Option<Arrival> {
    let a = with(|m| m.arrive(msg_id, payload));
    match a {
        Some(Arrival::Kept(n)) => log::info!("mailbox: id={:08x} kept as {}", msg_id.0, n),
        Some(Arrival::Fetch {
            person,
            removed: true,
            ..
        }) => {
            log::info!(
                "mailbox: fetch id={:08x} record {}: home removed, nothing run",
                msg_id.0,
                person
            );
            crate::phones::fetched(person, None);
        }
        Some(Arrival::Fetch {
            person, command, ..
        }) => {
            log::info!(
                "mailbox: fetch id={:08x} record {} {:?}",
                msg_id.0,
                person,
                command.map(|c| c.op())
            );
            crate::phones::fetched(person, command);
        }
        Some(Arrival::Refused) => log::info!("mailbox: id={:08x} refused", msg_id.0),
        Some(Arrival::Busy) => log::info!("mailbox: id={:08x} busy", msg_id.0),
        None => {}
    }
    a
}

/// Whether the ring holds item `n`, written or queued to be.
pub fn holds(n: u32) -> bool {
    with(|m| m.holds(n)).unwrap_or(false)
}

/// The search for person `i`'s item with `id`, or with none their first,
/// after the last they confirmed.
pub fn search_of(i: usize, id: Option<WireId>) -> Option<Search> {
    with(|m| m.search_of(i, id)).flatten()
}

// A step of a search reads the flash for one item's ID, beside a look
// through the index in RAM; the item found is then read whole, 2.1 ms,
// as any item the mailbox hands on is (`README.md`, "Work beside the
// radio").
const _: () = assert!(read_us(4) as u64 <= bark_parts::radio::STRETCH.as_micros());

/// `s` to its end: the item found, its payload in `out`, or none. It
/// awaits after every step, the last too, so that the item found and what
/// its caller does next are two stretches, not one.
pub async fn find(mut s: Search, out: &mut [u8; MAX_PAYLOAD]) -> Option<Found> {
    loop {
        let step = with(|m| m.search(&mut s, out))?;
        embassy_futures::yield_now().await;
        if let Step::Done(f) = step {
            return f;
        }
    }
}

/// The confirmation of item `n`, which the person's search `s` found,
/// its person's bits up to it cleared a mark a step and on the flash, for
/// the node's loop to move their last confirmed to it
/// ([`Mailbox::confirm_read`]); none if the person is not the one who
/// searched or `n` is not after their last confirmed. A mark that finds
/// the queue without room, or one not yet written, waits a program's
/// time for the ring's writes.
pub async fn clear(s: &Search, n: u32) -> Option<Confirming> {
    let mut c = with(|m| m.confirming(s, n)).flatten()?;
    loop {
        match with(|m| m.clear(&mut c))? {
            Step::Done(()) => return Some(c),
            Step::Going => embassy_futures::yield_now().await,
            Step::Waiting => {
                embassy_time::Timer::after_micros(PROGRAM_TYP_US.into()).await;
            }
        }
    }
}

/// Write what the mailbox queues, for ever, one op at a time, on the
/// external flash.
#[embassy_executor::task]
pub fn run() -> impl core::future::Future<Output = ()> {
    crate::build::timed(crate::Task::Mailbox, work())
}

async fn work() {
    loop {
        WRITE.wait().await;
        while let Some(op) = with(|m| m.ring().op()).flatten() {
            let ok = match done(&op).await {
                Ok(ok) => ok,
                Err(e) => {
                    log::error!("mailbox: ring {:?}", e);
                    false
                }
            };
            if !ok {
                // The op's offset and length: its bytes would make a long
                // line and its `Debug` costs flash.
                match op {
                    Op::Erase { offset } => log::error!(
                        "mailbox: the flash did not take the erase at {:#x}; the ring follows it",
                        offset
                    ),
                    Op::Write { offset, len, .. } => log::error!(
                        "mailbox: the flash did not take {} bytes at {:#x}; the ring follows it",
                        len,
                        offset
                    ),
                }
            }
            with(|m| m.op_done(ok));
            // A page whose erase failed is read again, a slot a step.
            while with(|m| m.relearn()).unwrap_or(false) {
                embassy_futures::yield_now().await;
            }
        }
        if let Some(lost) = with(|m| m.ring().lost()).filter(|&l| l > 0) {
            log::error!("mailbox: {} writes lost", lost);
        }
        crate::node::WAKE.mailbox_changed();
    }
}

/// Do `op` on the external flash and read it back: whether the flash took
/// it as asked (`flash_ring::took`), so that a write cut or done over what
/// was not erased is known, not only one the chip refuses. The read back
/// costs a slot's 2.1 ms of the bus for an item, a page's 33 ms for an
/// erase, in parts with the executor free.
async fn done(op: &Op) -> Result<bool, bark_image::ext_flash::Error> {
    let mut back = [0u8; SLOT_LEN];
    match *op {
        Op::Erase { offset } => {
            let at = external::MAILBOX.start + offset;
            ext_flash::erase(at).await?;
            for part in 0..PAGE / SLOT_LEN as u32 {
                ext_flash::read(at + part * SLOT_LEN as u32, &mut back).await?;
                if back.iter().any(|&b| b != 0xff) {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Op::Write { offset, .. } => {
            // A mark is a byte programmed again over a written one, which
            // the chip takes, keeping the AND of the two (`README.md`,
            // "Verified and unverified").
            let at = external::MAILBOX.start + offset;
            ext_flash::program(at, op.data()).await?;
            let back = &mut back[..op.data().len()];
            ext_flash::read(at, back).await?;
            Ok(took(op, back))
        }
    }
}
