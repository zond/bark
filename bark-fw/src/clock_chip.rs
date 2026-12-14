//! The board's clock chip, read in a task of its own (`docs/node.md`, "The
//! board's clock chip"): at every boot, once the rail is up, an edge `c0`
//! for the rate, which is also the time away's `c2` after a reboot the
//! node closed for, and which the radio's task then waits for before the
//! core's first event; and as the node closes for a reboot, the edge `c1`
//! that the tables' header keeps (`tables.rs`), polled beside the close
//! so that the radio is not held.

use core::cell::Cell;

use bark_fw_logic::clock_chip::{at_boot, Edge, Rate, Taken, TAKEN_LEN, WAIT_US};
use bark_parts::clock_chip::{ClockChip, Error};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;

/// What the boot's poll is for, told once the rail is up.
#[derive(Clone, Copy)]
pub struct Start {
    /// The node waits for the reading to give back what it kept
    /// (`tables::Back`).
    pub awaits: bool,
}

static START: Signal<CriticalSectionRawMutex, Start> = Signal::new();

/// The edge found at this boot, for the rate at the next taking.
static C0: Mutex<CriticalSectionRawMutex, Cell<Option<Edge>>> = Mutex::new(Cell::new(None));

/// The node is about to reboot: poll for `c1`.
static CLOSING: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// `c1`, or none if the poll found no edge.
static C1: Signal<CriticalSectionRawMutex, Option<Edge>> = Signal::new();

/// The boot's reading, for a node that waits for it: `c2`, or none where
/// the boot has no reading.
static READING: Signal<CriticalSectionRawMutex, Option<Edge>> = Signal::new();

/// The rail is up and settled: the boot's poll may begin.
pub fn start(s: Start) {
    START.signal(s);
}

/// The node closes for a reboot: the poll for `c1` begins beside the
/// close, and an edge an earlier close found is forgotten
/// (`update::mesh::ask_reboot`).
pub fn closing() {
    C1.reset();
    CLOSING.signal(());
}

/// The boot's reading, for a boot that told [`start`] it awaits it.
pub async fn reading() -> Option<Edge> {
    READING.wait().await
}

/// The node's clock, µs: the embassy clock on RTC1 and the 32.768 kHz
/// clock, which the core reads (`clock.rs`).
fn now_us() -> u64 {
    embassy_time::Instant::now().as_micros()
}

/// The node's clock runs on its crystal (`at_boot`).
fn on_crystal() -> bool {
    use embassy_nrf::pac::clock::vals::Lfclksrc;
    let lf = embassy_nrf::pac::CLOCK.lfclkstat().read();
    lf.state() && lf.src() == Lfclksrc::Xtal
}

/// The chip's task: the boot's edge, then `c1` at each close.
pub async fn run(i2c: bark_board::I2c) {
    let start = START.wait().await;
    let mut chip = ClockChip::new(i2c).await;
    let (edge, written) = boot(&mut chip).await;
    let (c0, c2) = at_boot(edge, written, on_crystal());
    C0.lock(|c| c.set(c0));
    if start.awaits {
        READING.signal(c2);
    }
    loop {
        CLOSING.wait().await;
        let c1 = chip.edge(now_us, WAIT_US).await;
        if let Err(e) = c1 {
            log::warn!("clock chip: no edge at the close: {:?}", e);
        }
        C1.signal(c1.ok().filter(|_| on_crystal()));
    }
}

/// The boot's edge, and whether the chip's time was written first, which
/// VL or STOP asks for, as the count then began afresh (`docs/node.md`,
/// "The board's clock chip").
async fn boot(chip: &mut ClockChip) -> (Option<Edge>, bool) {
    let r = match chip.registers().await {
        // Once more after the rail's settling and a recovery.
        Err(Error::Busy) => {
            embassy_time::Timer::after_micros(u64::from(bark_image::ext_flash::RAIL_SETTLE_US))
                .await;
            chip.recover().await;
            chip.registers().await
        }
        r => r,
    };
    let r = match r {
        Ok(r) => r,
        Err(e) => {
            log::warn!("clock chip: {:?}", e);
            return (None, true);
        }
    };
    let written = r.vl() || r.stopped();
    if written {
        log::warn!(
            "clock chip: vl={} stop={}; its time written",
            u8::from(r.vl()),
            u8::from(r.stopped())
        );
        if let Err(e) = chip.set().await {
            log::warn!("clock chip: the write failed: {:?}", e);
            return (None, true);
        }
    }
    if let Err(e) = chip.clkout_off().await {
        log::warn!("clock chip: CLKOUT not set off: {:?}", e);
    }
    match chip.edge(now_us, WAIT_US).await {
        Ok(e) => {
            log::info!("clock chip: c={} half_us={}", e.c, e.half_us);
            (Some(e), written)
        }
        Err(e) => {
            log::warn!("clock chip: no edge: {:?}", e);
            (None, written)
        }
    }
}

/// What the tables' header keeps of the chip at `taken`: `c1` as the poll
/// begun at the close found it, and the rate since this boot's edge; all
/// ones, which hold no rate, where there is none. The reset waits for the
/// poll at most [`WAIT_US`] after the taking: the poll began at the close,
/// before the taking, so its first try has ended by then; a second, after
/// a read whose seconds did not match, has what is left of that wait, and
/// past it the node keeps no reading.
pub async fn taken(taken: embassy_time::Instant) -> [u8; TAKEN_LEN] {
    let wait = embassy_time::Duration::from_micros(WAIT_US);
    let c1 = embassy_time::with_deadline(taken + wait, C1.wait())
        .await
        .ok()
        .flatten();
    let c0 = C0.lock(Cell::get);
    let kept = c0
        .zip(c1)
        .and_then(|(c0, c1)| Taken::new(c1, Rate::measured(c0, c1)?, taken.as_micros()));
    match kept {
        Some(t) => {
            log::info!(
                "clock chip: c1={} e1_us={} k_ns={} dk_ns={}",
                t.c1,
                t.e1_us,
                t.rate.k_ns,
                t.rate.dk_ns
            );
            t.encode()
        }
        None => {
            log::warn!("clock chip: nothing to keep");
            [0xFF; TAKEN_LEN]
        }
    }
}
