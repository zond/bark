//! The board's GNSS receiver, a Quectel L76K (`bark_board`, Gps), as its
//! core asks: in standby, searching for one fix, or running all the time
//! (`bark_driver::Gps`, spec "Position", "Beats"; roadmap D80, D82).
//!
//! The receiver sits on the switched rail with the radio and is powered
//! whenever the radio is (README, Radio power). Its WAKEUP line, P1.02,
//! is driven high to run it and low to let it rest in standby, 20 µA with
//! its RAM and clock kept for a hot start (L76K Hardware Design V1.0,
//! Table 2, §3.3.3). Its reset line is never driven. It talks NMEA 0183
//! at 9600 bps, 8N1, its default (`docs/gps-time-2026-11-05.md`), over
//! UARTE1, which is on only while it runs: at rest the UART is off and
//! drives nothing into it. At each start it is told which sentences to
//! send (`bark_driver::gnss::OUTPUT`).
//!
//! The task is its own and touches nothing of the radio's: it parses the
//! sentences (`bark_driver::gnss`) and hands each fix whose satellites
//! pass the C/N0 check, with its time, to the node, whose driver accepts
//! it if it is in reach of a known relay: keeps its time (`utc.rs`) and
//! hands it to the core. Its UART's interrupt runs at the priority of the
//! node's others, below the MPSL's (`main.rs`).

use core::cell::Cell;
use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bark_driver::gnss::{Checked, Fix, FixLine, Nmea, OUTPUT};
use bark_driver::Gps;
use bark_proto::Instant;
use embassy_futures::select::{select3, Either3};
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::{peripherals, uarte, Peri};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;

/// The receiver's rate (module documentation).
const BAUD: uarte::Baudrate = uarte::Baudrate::Baud9600;

/// Bytes read at once: a second's sentences come together and end in a
/// pause, at which a read returns. A whole second's, about 760 B of
/// [`OUTPUT`]'s sentences with 28 satellites in view and 960 B at most at
/// 9600 bps, so that a read ends at the pause and not within the burst,
/// where the UART's FIFO of a few bytes would overrun if the task were
/// late to start the next.
const READ: usize = 1024;

/// Bytes parsed between two awaits: a second's sentences took 1.5 to
/// 1.9 ms with its fix's line on the boards (2026-11-14, the bench build's
/// `gps`), at most 2.4 µs a byte, so 64 bytes at most 0.15 ms, within the
/// bound on a stretch of work (`README.md`, "Work beside the radio").
const PARSED_AT_ONCE: usize = 64;

/// What the node last asked of the GPS.
static WANT: Signal<CriticalSectionRawMutex, Gps> = Signal::new();
/// What the receiver has for the node, until the node takes it.
#[derive(Clone, Copy)]
struct News {
    /// The last fix that passed the receiver's check.
    fix: Option<Checked>,
    /// The receiver lost its fix since the node last took one.
    lost: bool,
    /// The latest reading's signal not yet taken (`Fix::signal`). None
    /// is handed as the receiver comes to rest: the core keeps the last
    /// reading, with its age (spec "Neighbour status").
    signal: Option<u8>,
}

static NEWS: Mutex<CriticalSectionRawMutex, Cell<News>> = Mutex::new(Cell::new(News {
    fix: None,
    lost: false,
    signal: None,
}));

/// Change the news, under one lock.
fn news<R>(f: impl FnOnce(&mut News) -> R) -> R {
    NEWS.lock(|c| {
        let mut n = c.get();
        let r = f(&mut n);
        c.set(n);
        r
    })
}
/// The receiver runs, its WAKEUP line high, for the discharge log
/// (`bench/discharge.rs`): it draws some 29 mA then (spec "Sleepy nodes").
pub static AWAKE: AtomicBool = AtomicBool::new(false);

/// A discharge bench build's receiver tracks from boot on, whatever the
/// node asks, as the steady load that empties the cell in a day, and
/// hands the node no fix, so that the board's role does not follow its
/// fixes' wander: a carried node on battery is sleepy (roadmap D190, D152).
const LOAD_ONLY: bool = crate::build::DISCHARGE_BENCH;

/// The node's side: run the GPS as `gps` says.
pub fn want(gps: Gps) {
    if !LOAD_ONLY {
        WANT.signal(gps);
    }
}

/// The node's side: the fix waiting, if any.
pub fn take_fix() -> Option<Checked> {
    news(|n| n.fix.take())
}

/// The node's side: the latest reading's signal, if one waits.
pub fn take_signal() -> Option<u8> {
    news(|n| n.signal.take())
}

/// Hand the node the reading's signal, kept fix or not.
fn signal(cn0: u8) {
    if !LOAD_ONLY {
        news(|n| n.signal = Some(cn0));
        crate::node::WAKE.gps_has_news();
    }
}

/// The node's side: whether the receiver lost its fix since it last
/// asked. It hands this before the fix waiting, which came after.
pub fn take_lost() -> bool {
    news(|n| core::mem::take(&mut n.lost))
}

/// The node's side: whether anything its wake was raised for waits,
/// so that a signal whose fix was taken wakes no one.
pub fn waiting() -> bool {
    news(|n| n.fix.is_some() || n.lost || n.signal.is_some())
}

/// Fixes that passed the C/N0 check, and of them those whose satellites
/// used reported no C/N0, which the check cannot judge and takes
/// (`Cn0::real`), for the 10 s line: how often the second happens.
static FIXES: AtomicU32 = AtomicU32::new(0);
static FIXES_NO_CN0: AtomicU32 = AtomicU32::new(0);

/// The node's side: [`FIXES`] and [`FIXES_NO_CN0`] since boot.
pub fn fixes() -> (u32, u32) {
    (
        FIXES.load(Ordering::Relaxed),
        FIXES_NO_CN0.load(Ordering::Relaxed),
    )
}

/// What the task takes.
pub struct Parts {
    pub uarte: Peri<'static, peripherals::UARTE1>,
    pub timer: Peri<'static, peripherals::TIMER2>,
    pub ppi0: Peri<'static, peripherals::PPI_CH0>,
    pub ppi1: Peri<'static, peripherals::PPI_CH1>,
    pub pins: bark_board::Gps,
}

/// Where the receiver stands, for the log at each change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Searching,
    Fixed,
    /// A fix whose satellites' C/N0 is not a real sky's.
    Dropped,
}

/// The end of a search, on the embassy clock (`clock.rs`).
fn end(gps: Gps) -> Option<embassy_time::Instant> {
    match gps {
        Gps::Search(t) => Some(crate::clock::embassy(t)),
        Gps::Rest | Gps::Track => None,
    }
}

fn runs(gps: Gps) -> bool {
    match gps {
        Gps::Rest => false,
        Gps::Track => true,
        Gps::Search(_) => end(gps).is_some_and(|t| t > embassy_time::Instant::now()),
    }
}

#[embassy_executor::task]
pub fn run(p: Parts) -> impl core::future::Future<Output = ()> {
    crate::build::timed(crate::Task::Gps, work(p))
}

async fn work(mut p: Parts) {
    let mut wake = Output::new(p.pins.standby, Level::Low, OutputDrive::Standard);
    let mut config = uarte::Config::default();
    config.baudrate = BAUD;
    let mut want = if LOAD_ONLY { Gps::Track } else { Gps::Rest };
    let mut nmea = Nmea::default();
    let mut buf = [0u8; READ];
    loop {
        while !runs(want) {
            want = WANT.wait().await;
        }
        wake.set_high();
        AWAKE.store(true, Ordering::Relaxed);
        log::info!("gps: searching");
        note("searching");
        let mut state = State::Searching;
        let (mut tx, mut rx) = uarte::Uarte::new(
            p.uarte.reborrow(),
            p.pins.rx.reborrow(),
            p.pins.tx.reborrow(),
            crate::Irqs,
            config.clone(),
        )
        .split_with_idle(p.timer.reborrow(), p.ppi0.reborrow(), p.ppi1.reborrow());
        let mut told = false;
        while runs(want) {
            let until = async {
                match end(want) {
                    Some(t) => embassy_time::Timer::at(t).await,
                    None => core::future::pending().await,
                }
            };
            match select3(rx.read_until_idle(&mut buf), WANT.wait(), until).await {
                Either3::First(Ok(n)) => {
                    // A fix's time is of the read that brought its RMC,
                    // which ends in the pause after its second's sentences.
                    let read = crate::utc::now();
                    // Told once it is heard, so that it is up, and in the
                    // pause after a second's sentences, so that nothing
                    // arrives while the UART sends.
                    if !told && n < buf.len() {
                        let mut out = [0u8; OUTPUT.len()];
                        out.copy_from_slice(OUTPUT);
                        told = tx.write_from_ram(&out).await.is_ok();
                    }
                    let mut first = None;
                    for part in buf[..n].chunks(PARSED_AT_ONCE) {
                        // A fix comes at an RMC, once a second, and a part
                        // is less than a second's sentences: one at most.
                        let mut heard = None;
                        nmea.feed(part, &mut |f| heard = Some(f));
                        embassy_futures::yield_now().await;
                        if let Some(f) = heard {
                            let was = state;
                            state = fixed(f, state, read).await;
                            if was != State::Fixed && state == State::Fixed {
                                first = Some(f);
                            }
                        }
                    }
                    // A first fix with satellites but none of their C/N0
                    // found: the kinds of sentence sent, once a search.
                    if let Some(f) = first.filter(|f| f.satellites > 0 && f.cn0.count == 0) {
                        log::warn!(
                            "gps: no c/n0 for {} sats, {} listed, {} in view, bad_sentences={}, told={}; sentences{}",
                            f.satellites,
                            f.cn0.listed,
                            f.cn0.in_view,
                            nmea.bad,
                            told,
                            Lines(nmea.addresses())
                        );
                    }
                }
                // A framing or overrun error loses a sentence, which the
                // checksum would drop anyway.
                Either3::First(Err(_)) => nmea.bad += 1,
                Either3::Second(w) => want = w,
                Either3::Third(()) => want = Gps::Rest,
            }
        }
        drop((tx, rx));
        wake.set_low();
        AWAKE.store(false, Ordering::Relaxed);
        // The line in a poll of its own, as every line of the task.
        embassy_futures::yield_now().await;
        let found = if state == State::Fixed {
            ""
        } else {
            " without a fix"
        };
        log::info!("gps: rest{} bad_sentences={}", found, nmea.bad);
        note("rest");
    }
}

/// A fix is lost: the core counts no time without one towards a run of
/// far fixes (spec "Position").
fn lose(state: State) {
    if state == State::Fixed && HANDS_FIXES {
        news(|n| n.lost = true);
        crate::node::WAKE.gps_has_news();
    }
}

/// Lines of text, each after a space.
struct Lines<I>(I);

impl<'a, I: Iterator<Item = &'a [u8]> + Clone> core::fmt::Display for Lines<I> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for line in self.0.clone() {
            write!(f, " {}", core::str::from_utf8(line).unwrap_or("?"))?;
        }
        Ok(())
    }
}

/// The receiver's state for the `boot:` line, whose lines a host that
/// opens the port late still reads (`boot.rs`).
fn note(state: &'static str) {
    crate::boot::note(|f| f.gps = state);
}

/// Take a second's [`Fix`], its sentences read at `read`: hand it to the
/// node if its satellites look like a real sky's, and log it and a change
/// of state. Each line is in a poll of its own: a line holds the processor
/// some 0.2 ms, and more with each value it formats (README, "Work
/// beside the radio").
async fn fixed(f: Fix, state: State, read: Instant) -> State {
    signal(f.signal());
    let Some(position) = f.position else {
        if state != State::Searching {
            log::info!("gps: no fix, searching");
            note("searching");
        }
        lose(state);
        embassy_futures::yield_now().await;
        return State::Searching;
    };
    let c = f.cn0;
    let Some(checked) = f.checked(read) else {
        if state != State::Dropped {
            log::warn!(
                "gps: fix dropped, mean c/n0 {} dB-Hz under the floor, {}",
                c.mean,
                bark_driver::gnss::CN0_FLOOR
            );
        }
        lose(state);
        embassy_futures::yield_now().await;
        return State::Dropped;
    };
    FIXES.fetch_add(1, Ordering::Relaxed);
    if c.count == 0 {
        FIXES_NO_CN0.fetch_add(1, Ordering::Relaxed);
    }
    // Every fix, for the bench: how a still board's fixes wander, with
    // what quality, and what speed its receiver measures meanwhile,
    // decides the carried rule (spec "Open items", O16, O18;
    // `docs/gps-bench-2026-11-06.md`). Formatted a part at a time.
    let line = FixLine { fix: f, position };
    let mut text = heapless::String::<{ FixLine::LEN }>::new();
    for k in 0..FixLine::PARTS {
        let _ = write!(text, "{}", line.part(k));
        embassy_futures::yield_now().await;
    }
    log::info!("gps: fix at {}", text);
    embassy_futures::yield_now().await;
    if state != State::Fixed {
        note("fix");
    }
    if HANDS_FIXES {
        news(|n| n.fix = Some(checked));
        crate::node::WAKE.gps_has_news();
    }
    State::Fixed
}

// At the file's end, so that no line above moves: a release image is the
// same byte for byte with or without it (panics name their lines).

/// Built with `BARK_NO_FIX=1`, a bench build: the receiver searches as
/// the node asks and logs its fixes, but hands the node none, so that a
/// board on a desk the sky reaches stays with no place (bench scenario
/// `d276-no-place`). Any other value fails the build.
pub const NO_FIX: bool = match option_env!("BARK_NO_FIX") {
    None => false,
    Some(v) => {
        assert!(matches!(v.as_bytes(), b"1"), "BARK_NO_FIX is 1 or unset");
        assert!(
            bark_parts::update::BENCH_ONLY && cfg!(feature = "bench"),
            "BARK_NO_FIX needs BARK_BENCH_ONLY=1 and --features bench"
        );
        true
    }
};

/// Whether the node is handed the receiver's fixes, and told when they
/// are lost.
const HANDS_FIXES: bool = !LOAD_ONLY && !NO_FIX;
