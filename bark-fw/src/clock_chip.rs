//! The board's clock chip, read in a task of its own (`docs/node.md`, "The
//! board's clock chip"): at every boot, once the rail is up, its registers,
//! to set a chip found unset; after a reboot the node closed for, the edge
//! `c2` for the time away, which the radio's task waits for before the
//! core's first event; and as the node closes for a reboot, the edge `c1`
//! that the tables' header keeps (`tables.rs`), searched for beside the
//! close so that the radio is not held.

use core::cell::Cell;

use bark_fw_logic::clock_chip::{C1Search, Counted, Taken, SEARCH_US, STEP_US, TAKEN_LEN};
use bark_parts::clock_chip::{ClockChip, Error};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;

/// What the boot's reads are for, told once the rail is up.
#[derive(Clone, Copy)]
pub struct Start {
    /// The node waits for the reading to give back what it kept
    /// (`tables::Back`).
    pub awaits: bool,
}

static START: Signal<CriticalSectionRawMutex, Start> = Signal::new();

/// The search for `c1`, one at a time.
static C1: Mutex<CriticalSectionRawMutex, Cell<C1Search>> = Mutex::new(Cell::new(C1Search::NEW));

/// A search for `c1` is to begin.
static CLOSING: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// A search for `c1` ended.
static ENDED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The boot's reading, for a node that waits for it: `c2`, or none where
/// the boot has no reading.
static READING: Signal<CriticalSectionRawMutex, Option<Counted>> = Signal::new();

/// The rail is up and settled: the boot's reads may begin.
pub fn start(s: Start) {
    START.signal(s);
}

/// The node closes for a reboot (`update::mesh::ask_reboot`): the search
/// for `c1` begins beside the close, unless one runs ([`C1Search`]).
pub fn closing() {
    let begins = C1.lock(|c| {
        let mut p = c.get();
        let begins = p.closing();
        c.set(p);
        begins
    });
    if begins {
        CLOSING.signal(());
    }
}

/// The boot's reading, for a boot that told [`start`] it awaits it.
pub async fn reading() -> Option<Counted> {
    READING.wait().await
}

/// The node's clock, µs: the embassy clock on RTC1 and the 32.768 kHz
/// clock, which the core reads (`clock.rs`).
fn now_us() -> u64 {
    embassy_time::Instant::now().as_micros()
}

/// The node's clock runs on its crystal: on the RC oscillator, to which
/// the image falls back when the crystal does not start, its second is
/// known only to 2 % (nRF52840 Product Specification, LFRC), and no edge
/// found on it is kept.
fn on_crystal() -> bool {
    use embassy_nrf::pac::clock::vals::Lfclksrc;
    let lf = embassy_nrf::pac::CLOCK.lfclkstat().read();
    lf.state() && lf.src() == Lfclksrc::Xtal
}

/// The chip's task: the boot's reads, then `c1` at each close.
pub async fn run(i2c: bark_board::I2c) {
    let start = START.wait().await;
    let mut chip = ClockChip::new(i2c).await;
    let c2 = match boot(&mut chip, start.awaits).await {
        Ok(c2) => c2.filter(|_| on_crystal()),
        Err(e) => {
            log::warn!("clock chip: at boot: {:?}", e);
            None
        }
    };
    if start.awaits {
        READING.signal(c2);
    }
    loop {
        CLOSING.wait().await;
        let c1 = chip.edge(now_us, STEP_US).await.map(|f| f.counted.edge);
        if let Err(e) = c1 {
            log::warn!("clock chip: no edge at the close: {:?}", e);
        }
        let c1 = c1.ok().filter(|_| on_crystal());
        C1.lock(|c| {
            let mut p = c.get();
            p.ended(c1);
            c.set(p);
        });
        ENDED.signal(());
    }
}

/// The boot's reads: the registers, the chip's time written afresh where
/// VL or STOP says it is unset, which starts its count again and so gives
/// no reading (`docs/node.md`, "The board's clock chip"), and CLKOUT off;
/// then, for a boot that `awaits` a reading, the edge `c2`.
async fn boot(chip: &mut ClockChip, awaits: bool) -> Result<Option<Counted>, Error> {
    let r = chip.registers().await?;
    let unset = r.vl() || r.stopped();
    if unset {
        log::warn!("clock chip: found unset; set to 2000");
        chip.set().await?;
    }
    chip.clkout_off().await?;
    if !awaits || unset {
        return Ok(None);
    }
    Ok(Some(chip.edge(now_us, STEP_US).await?.counted))
}

/// What the tables' header keeps of the chip at `taken`: `c1` as the
/// search begun at the close found it; all ones, which hold nothing, where
/// there is none. The reset waits for a running search at most its
/// longest, [`SEARCH_US`], after the taking, so that it cuts no transfer:
/// the search began at the close, before the taking, so with its reads on
/// time it has ended by then; past it the node keeps no reading, which a
/// cut transfer cannot then spoil.
pub async fn taken(taken: embassy_time::Instant) -> [u8; TAKEN_LEN] {
    let deadline = taken + embassy_time::Duration::from_micros(SEARCH_US);
    let c1 = loop {
        if let Some(c1) = C1.lock(|c| c.get().taken()) {
            break c1;
        }
        if embassy_time::with_deadline(deadline, ENDED.wait())
            .await
            .is_err()
        {
            break None;
        }
    };
    match c1.and_then(|c1| Taken::new(c1, taken.as_micros())) {
        Some(t) => t.encode(),
        None => {
            log::warn!("clock chip: nothing to keep");
            [0xFF; TAKEN_LEN]
        }
    }
}
