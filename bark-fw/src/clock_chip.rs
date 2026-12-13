//! The board's clock chip, read in a task of its own so that the radio is
//! never held for a wait of a second (`docs/node.md`, "The board's clock
//! chip"): at every boot, once the rail is up, an edge `c0` for the rate,
//! which is also the time away's `c2` after a reboot the node closed for;
//! and as the node becomes about to reboot, the edge `c1` that the tables'
//! header keeps (`tables.rs`).

use core::cell::Cell;

use bark_fw_logic::clock_chip::{Edge, Rate, Taken, TAKEN_LEN, WAIT_US};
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
static READING: Mutex<CriticalSectionRawMutex, Cell<Option<Option<Edge>>>> =
    Mutex::new(Cell::new(None));

/// The rail is up and settled: the boot's poll may begin.
pub fn start(s: Start) {
    START.signal(s);
}

/// The node is about to reboot: the poll for `c1` begins beside the close.
pub fn closing() {
    CLOSING.signal(());
}

/// The boot's reading, once it has ended, taken once.
pub fn reading() -> Option<Option<Edge>> {
    READING.lock(Cell::take)
}

/// The node's clock, µs: the embassy clock on RTC1 and the 32.768 kHz
/// clock, which the core reads (`clock.rs`).
fn now_us() -> u64 {
    embassy_time::Instant::now().as_micros()
}

/// The node's clock runs on its crystal: on the RC oscillator, which the
/// image falls back to when the crystal does not start, its rate is known
/// only to 2 % (nRF52840 Product Specification, LFRC), and the chip's
/// edges then time nothing.
fn on_crystal() -> bool {
    use embassy_nrf::pac::clock::vals::Lfclksrc;
    let lf = embassy_nrf::pac::CLOCK.lfclkstat().read();
    lf.state() && lf.src() == Lfclksrc::Xtal
}

/// The chip's task: the boot's edge, then `c1` at each close.
pub async fn run(i2c: bark_board::I2c) {
    let start = START.wait().await;
    let mut chip = ClockChip::new(i2c);
    let (edge, timed) = boot(&mut chip).await;
    let edge = edge.filter(|_| on_crystal());
    C0.lock(|c| c.set(edge));
    if start.awaits {
        READING.lock(|r| r.set(Some(edge.filter(|_| timed))));
        crate::node::WAKE.clock();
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

/// The boot's edge, and whether it times the time away: not after a write
/// of the chip's time, which VL or STOP asks for, as the count then began
/// afresh (`docs/node.md`, "The board's clock chip").
async fn boot(chip: &mut ClockChip) -> (Option<Edge>, bool) {
    let r = match chip.registers().await {
        // Once more after the rail's settling and a recovery.
        Err(Error::Busy) => {
            embassy_time::Timer::after_micros(u64::from(bark_image::ext_flash::RAIL_SETTLE_US))
                .await;
            chip.recover();
            chip.registers().await
        }
        r => r,
    };
    let r = match r {
        Ok(r) => r,
        Err(e) => {
            log::warn!("clock chip: {:?}", e);
            return (None, false);
        }
    };
    let timed = !(r.vl() || r.stopped());
    if !timed {
        log::warn!(
            "clock chip: vl={} stop={}; its time written",
            u8::from(r.vl()),
            u8::from(r.stopped())
        );
        if let Err(e) = chip.set().await {
            log::warn!("clock chip: the write failed: {:?}", e);
            return (None, false);
        }
    }
    if let Err(e) = chip.clkout_off().await {
        log::warn!("clock chip: CLKOUT not set off: {:?}", e);
    }
    match chip.edge(now_us, WAIT_US).await {
        Ok(e) => {
            log::info!("clock chip: c={} half_us={}", e.c, e.half_us);
            (Some(e), timed)
        }
        Err(e) => {
            log::warn!("clock chip: no edge: {:?}", e);
            (None, false)
        }
    }
}

/// What the tables' header keeps of the chip at `taken`: `c1` as the poll
/// begun at the close found it, waiting for it at most two edges' wait,
/// and the rate since this boot's edge; all ones, which hold no rate,
/// where there is none.
pub async fn taken(taken: embassy_time::Instant) -> [u8; TAKEN_LEN] {
    let wait = embassy_time::Duration::from_micros(2 * WAIT_US);
    let c1 = embassy_time::with_timeout(wait, C1.wait())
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
