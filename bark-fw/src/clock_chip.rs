//! The board's clock chip, read in a task of its own (`docs/node.md`, "The
//! board's clock chip"): at every boot, once the rail is up, an edge `c0`
//! for the rate, which is also the time away's `c2` after a reboot the
//! node closed for, and which the radio's task then waits for before the
//! core's first event; and as the node closes for a reboot, the edge `c1`
//! that the tables' header keeps (`tables.rs`), searched for beside the
//! close so that the radio is not held.

use core::cell::Cell;

use bark_fw_logic::clock_chip::{
    at_boot, C1Poll, Counted, Rate, Taken, AFTER_C1, SECONDS_BYTES, STEP_US, TAKEN_LEN, TRY_US,
};
use bark_parts::clock_chip::ClockChip;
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
static C0: Mutex<CriticalSectionRawMutex, Cell<Option<Counted>>> = Mutex::new(Cell::new(None));

/// The poll for `c1`, one at a time.
static C1: Mutex<CriticalSectionRawMutex, Cell<C1Poll>> = Mutex::new(Cell::new(C1Poll::NEW));

/// A poll for `c1` is to begin.
static CLOSING: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// A poll for `c1` ended.
static ENDED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The boot's reading, for a node that waits for it: `c2`, or none where
/// the boot has no reading.
static READING: Signal<CriticalSectionRawMutex, Option<Counted>> = Signal::new();

/// The rail is up and settled: the boot's poll may begin.
pub fn start(s: Start) {
    START.signal(s);
}

/// The node closes for a reboot (`update::mesh::ask_reboot`): the poll
/// for `c1` begins beside the close, unless one runs ([`C1Poll`]).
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
    let (edge, written) = boot(&mut chip, start.awaits).await;
    let (c0, c2) = at_boot(edge, written, on_crystal());
    C0.lock(|c| c.set(c0));
    // Signalled already where the chip was written, which ends no wait.
    if start.awaits {
        READING.signal(c2);
    }
    loop {
        CLOSING.wait().await;
        let c1 = chip.edge(now_us, STEP_US).await.map(|f| f.counted);
        if let Err(e) = c1 {
            log::warn!("clock chip: no edge at the close: {:?}", e);
        }
        // The next boot counts AFTER_C1 bytes from c1's new read: the
        // search's last, and nothing reads the chip until another search.
        let c1 = c1.ok().filter(|c| {
            let after = chip
                .bytes()
                .wrapping_sub(c.bytes)
                .wrapping_add(SECONDS_BYTES);
            after == AFTER_C1 && on_crystal()
        });
        C1.lock(|c| {
            let mut p = c.get();
            p.ended(c1);
            c.set(p);
        });
        ENDED.signal(());
    }
}

/// The boot's edge, and whether the chip's time was written first, which
/// VL or STOP asks for, as the count then began afresh (`docs/node.md`,
/// "The board's clock chip"); a boot that `awaits` a reading is then told
/// at once that there is none.
async fn boot(chip: &mut ClockChip, awaits: bool) -> (Option<Counted>, bool) {
    let found = async {
        let r = chip.registers().await?;
        let written = r.vl() || r.stopped();
        if written {
            if awaits {
                READING.signal(None);
            }
            chip.set().await?;
        }
        chip.clkout_off().await?;
        let e = chip.edge(now_us, STEP_US).await?;
        Ok::<_, bark_parts::clock_chip::Error>((e.counted, written))
    }
    .await;
    match found {
        Ok((e, written)) => {
            log::info!(
                "clock chip: c={} half_us={} written={} bytes={}",
                e.edge.c,
                e.edge.half_us,
                u8::from(written),
                e.bytes
            );
            (Some(e), written)
        }
        Err(e) => {
            log::warn!("clock chip: no edge at boot: {:?}", e);
            (None, false)
        }
    }
}

/// What the tables' header keeps of the chip at `taken`: `c1` as the poll
/// begun at the close found it, and the rate since this boot's edge; all
/// ones, which hold no rate, where there is none. The reset waits for a
/// running search at most a try's whole, [`TRY_US`], after the taking, so
/// that it cuts no transfer: the search began at the close, before the
/// taking, so its first try, its reads on time, has ended by then; a
/// second, after an edge refused or a try lost, has what is left of that
/// wait, and past it the node keeps no reading, which a cut transfer cannot
/// then spoil.
pub async fn taken(taken: embassy_time::Instant) -> [u8; TAKEN_LEN] {
    let deadline = taken + embassy_time::Duration::from_micros(TRY_US);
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
    let c0 = C0.lock(Cell::get);
    let kept = c0.zip(c1).and_then(|(c0, c1)| {
        let bytes = c0.to(&c1);
        let rate = Rate::measured(c0.edge, c1.edge, bytes)?;
        Some((Taken::new(c1.edge, rate, taken.as_micros())?, bytes))
    });
    match kept {
        Some((t, bytes)) => {
            log::info!("clock chip: keeps c1={} bytes={}", t.c1, bytes);
            t.encode()
        }
        None => {
            log::warn!("clock chip: nothing to keep");
            [0xFF; TAKEN_LEN]
        }
    }
}
