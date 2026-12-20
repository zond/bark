//! The bench's probe of the board's PCF8563 clock chip
//! (`docs/clock-probe-2026-12-13.md`): whether it answers at the voltage
//! the pins run at, keeps counting through each kind of reset, and how
//! precisely its seconds edge is found by polling and by the node's
//! search. The registers are decoded in `bark_fw_logic::clock_chip`.
//!
//! The bus is the node's (`bark_parts::clock_chip`), driven here with the
//! processor held where an edge is to be found precisely.

use core::cell::RefCell;
use core::fmt;

use bark_fw_logic::clock_chip::{self as chip, Kept, Mark, Registers, MARK_WORDS};
use bark_fw_logic::reset::Cause;
use bark_image::layout::SPARE_RAM;
use bark_parts::clock_chip::wait_us;
pub use bark_parts::clock_chip::Error;
use embassy_nrf::gpio::{OutputDrive, Pull};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::Timer;

use crate::clock::Clock;

/// The longest wait for the seconds to change, µs: a second, and room
/// for the two clocks' rates and the reads.
const EDGE_LIMIT_US: u64 = 1_100_000;

/// After an edge, how long to sleep before polling for the next, µs:
/// the next is a second on, and this leaves 100 ms of polling, beyond
/// the two clocks' rates and the first edge's window.
const SLEEP_US: u64 = 900_000;

/// Now on the node's clock, µs: the embassy clock on RTC1 and the
/// 32.768 kHz clock, which the node image's core reads
/// (`bark-fw/src/clock.rs`, `core_now`), to 30.5 µs.
fn node_us() -> u64 {
    embassy_time::Instant::now().as_micros()
}

/// The sources of the chip's two clocks as they run now (nRF52840
/// Product Specification, CLOCK, LFCLKSTAT and HFCLKSTAT): the node's
/// clock counts the low-frequency one, the stopwatch the high.
pub struct Sources;

impl fmt::Display for Sources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use embassy_nrf::pac::clock::vals::{HfclkstatSrc, Lfclksrc};
        use embassy_nrf::pac::CLOCK;
        let lf = CLOCK.lfclkstat().read();
        let lf = match (lf.state(), lf.src()) {
            (false, _) => "stopped",
            (true, Lfclksrc::Xtal) => "crystal",
            (true, Lfclksrc::Rc) => "rc",
            (true, _) => "synthesized",
        };
        let hf = match CLOCK.hfclkstat().read().src() {
            HfclkstatSrc::Xtal => "crystal",
            HfclkstatSrc::Rc => "rc",
        };
        write!(f, "lfclk={lf} hfclk={hf}")
    }
}

/// PWR_EN and PWR_ON, P0.13 and P0.12 (`bark_board::Power`).
const PWR_EN: usize = 13;
const PWR_ON: usize = 12;

/// Raise the switched rail, `PWR_EN AND (PWR_ON OR VBUS)`
/// (`docs/external-flash-2026-11-06.md`, "The supply"), and wait for it
/// to settle, before the clock chip's first read. On the cell alone, the
/// rail down, SDA and SCL read low at boot (on a89b, 2026-12-13): the bus
/// needs the rail. The pins stay driven high; the radio's boot takes them
/// later and drives them the same, and holds them for as long as the
/// console runs.
pub fn rail_up(power: &mut bark_board::Power) {
    use embassy_nrf::gpio::{Level, Output};
    let en = Output::new(
        power.radio_en.reborrow(),
        Level::High,
        OutputDrive::Standard,
    );
    let on = Output::new(power.rail_on.reborrow(), Level::High, OutputDrive::Standard);
    // Dropping an Output disconnects its pin, which would cut the rail.
    core::mem::forget((en, on));
    wait_us(bark_image::ext_flash::RAIL_SETTLE_US);
}

/// Drive the rail's two pins, as `rail_up` left them configured.
pub fn set_rail(up: bool) {
    let p0 = embassy_nrf::pac::P0;
    match up {
        true => p0.outset().write(|w| {
            w.set_pin(PWR_EN, true);
            w.set_pin(PWR_ON, true);
        }),
        false => p0.outclr().write(|w| {
            w.set_pin(PWR_EN, true);
            w.set_pin(PWR_ON, true);
        }),
    }
}

/// The rail's state as its pins and VBUS say: `PWR_EN AND (PWR_ON OR
/// VBUS)`, each pin driven high or not.
pub struct Rail;

impl fmt::Display for Rail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use embassy_nrf::pac::gpio::vals::Dir;
        let p0 = embassy_nrf::pac::P0;
        let (dir, out) = (p0.dir().read(), p0.out().read());
        let high = |n| dir.pin(n) == Dir::Output && out.pin(n);
        let (en, on) = (high(PWR_EN), high(PWR_ON));
        let vbus = embassy_nrf::pac::POWER.usbregstatus().read().vbusdetect();
        let up = if en && (on || vbus) { "up" } else { "down" };
        write!(
            f,
            "rail={up} pwr_en={} pwr_on={} vbus={}",
            u8::from(en),
            u8::from(on),
            u8::from(vbus)
        )
    }
}

/// The 32 MHz crystal started for the stopwatch, if it does not run: a
/// TIMER on the internal oscillator counts its tolerance, a crystal's
/// many times over (Product Specification, HFINT and HFXO). Left
/// running: the console holds it on USB.
fn crystal() {
    use embassy_nrf::pac::clock::vals::HfclkstatSrc;
    use embassy_nrf::pac::CLOCK;
    if CLOCK.hfclkstat().read().src() == HfclkstatSrc::Xtal {
        return;
    }
    CLOCK.events_hfclkstarted().write_value(0);
    CLOCK.tasks_hfclkstart().write_value(1);
    while CLOCK.events_hfclkstarted().read() == 0 {}
}

/// An edge of the chip's seconds as the node's clock and the stopwatch
/// saw it.
#[derive(Clone, Copy)]
pub struct Edge {
    /// The node's clock ([`node_us`]) at the start of the first read
    /// that saw the new second.
    pub at: u64,
    /// The stopwatch at the same instant.
    pub fine: u64,
    /// On the stopwatch, from the start of the last read that saw the old
    /// second to the start of the first that saw the new: the edge lies
    /// in it, as a step due during a read waits for its end (§8.5). How
    /// precisely the edge is placed.
    pub window: u32,
    /// The length of the read that saw it, µs.
    pub read: u32,
    /// All the registers, read right after.
    pub registers: Registers,
    /// The count, seconds since 2000.
    pub c: u32,
    /// The reads of the seconds the polls or the search for it made, a
    /// second poll's included when the first's edge was refused; not the
    /// registers' reads after each.
    pub reads: u32,
}

/// The clock chip on the board's I2C pins, as the probe drives it.
pub struct ClockChip {
    chip: bark_parts::clock_chip::ClockChip,
    /// What the boot found of a mark, which `clock` repeats, as a boot
    /// on the cell alone logs it to no host.
    boot: AtBoot,
}

impl ClockChip {
    /// Take the pins and free the bus; then, as nothing else runs yet,
    /// read a kept mark and clear it, and if there was one, find the
    /// chip's next edge with the processor held.
    pub fn new(i2c: bark_board::I2c, clock: &Clock) -> ClockChip {
        let mut chip = ClockChip {
            chip: embassy_futures::block_on(bark_parts::clock_chip::ClockChip::new(i2c)),
            boot: AtBoot::None,
        };
        let kept = read_mark();
        if kept != Kept::None {
            write_mark([0; MARK_WORDS]);
        }
        chip.boot = match kept {
            Kept::None => AtBoot::None,
            Kept::Spoiled => AtBoot::Spoiled,
            Kept::Mark(mark) => {
                // Once more if the bus was busy, after the rail's settling
                // again and a recovery: the rail was raised just before.
                let edge = match chip.edge(clock) {
                    Err(Error::Busy) => {
                        wait_us(bark_image::ext_flash::RAIL_SETTLE_US);
                        embassy_futures::block_on(chip.chip.recover());
                        chip.edge(clock)
                    }
                    edge => edge,
                };
                match edge {
                    Ok(edge) => AtBoot::Away { mark, edge },
                    Err(error) => AtBoot::Failed { mark, error },
                }
            }
        };
        chip
    }

    /// Log what the boot found of a mark.
    pub fn log_boot(&self) {
        self.boot.log()
    }

    /// Every register, the processor held.
    fn registers(&mut self) -> Result<Registers, Error> {
        embassy_futures::block_on(self.chip.registers())
    }

    /// Poll the seconds register alone until it changes, each read right
    /// after the last, the processor held: at most [`EDGE_LIMIT_US`]. An
    /// edge is taken as the node takes one, by [`chip::Edge::found`], and
    /// with a second refused none (`bark_parts::clock_chip::ClockChip::edge`).
    fn edge(&mut self, clock: &Clock) -> Result<Edge, Error> {
        let mut reads = 0;
        for _ in 0..2 {
            let p = embassy_futures::block_on(self.chip.poll(|| clock.now_us(), EDGE_LIMIT_US))?;
            reads += p.reads;
            // The node's clock at the poll's start, back from now by the
            // stopwatch's time since.
            let at = node_us() - (clock.now_us() - p.new_us);
            let found = chip::Edge::found(
                (p.old_us, p.old),
                (p.end_us, p.polled),
                &p.registers,
                &p.again,
            );
            if let Some(found) = found {
                return Ok(Edge {
                    at,
                    fine: p.new_us,
                    window: (p.new_us - p.old_us) as u32,
                    read: (p.end_us - p.new_us) as u32,
                    registers: p.registers,
                    c: found.c,
                    reads,
                });
            }
        }
        Err(Error::NoTime)
    }

    /// An edge found precisely without holding the processor for a
    /// second: one found while yielding between reads, a sleep to just
    /// before the next, and that one polled for with the processor held.
    async fn edge_soon(&mut self, clock: &Clock) -> Result<Edge, Error> {
        let coarse = self.chip.poll(|| clock.now_us(), EDGE_LIMIT_US).await?;
        self.sleep_after(clock, coarse.new_us).await;
        self.edge(clock)
    }

    async fn sleep_after(&mut self, clock: &Clock, edge: u64) {
        sleep_until(clock, edge + SLEEP_US).await;
    }

    /// An edge found by the node's own search
    /// (`bark_parts::clock_chip::ClockChip::edge`), a read once a `step`;
    /// with `step` zero, by the poll back to back alone, as
    /// [`ClockChip::edge`] does.
    async fn search(&mut self, clock: &Clock, step: u64) -> Result<Edge, Error> {
        if step == 0 {
            return self.edge(clock);
        }
        let f = self.chip.edge(|| clock.now_us(), step).await?;
        Ok(probed(clock, &f))
    }
}

/// An edge the node's search found on the stopwatch, as the probe logs it.
fn probed(clock: &Clock, f: &bark_parts::clock_chip::Found) -> Edge {
    // As in `ClockChip::edge`.
    let at = node_us() - (clock.now_us() - f.new_us);
    Edge {
        at,
        fine: f.new_us,
        window: (f.new_us - f.old_us) as u32,
        read: (f.end_us - f.new_us) as u32,
        registers: f.registers,
        c: f.counted.edge.c,
        reads: f.reads,
    }
}

/// Sleep until `at` on the stopwatch, at once if it has passed.
async fn sleep_until(clock: &Clock, at: u64) {
    Timer::after_micros(at.saturating_sub(clock.now_us())).await;
}

/// Where in the second `clock search` starts each search after the first,
/// ms: search k starts `(k × SEARCH_PHASE_MS) mod 1000` ms after the edge
/// of search k − 1, 137 being prime to 1000 so that the phases run through
/// every millisecond of the second before one repeats.
const SEARCH_PHASE_MS: u64 = 137;

/// The kept mark's words: the last of the RAM nothing else uses, which a
/// reset through the board's bootloader and the loader leaves as it was
/// (`bark_image::layout`, SPARE_RAM). Not GPREGRET or GPREGRET2, which hold a byte each and
/// the first the bootloader's own (`bark_parts::touch`).
fn mark_words() -> *mut u32 {
    const BYTES: u32 = (4 * MARK_WORDS) as u32;
    const _: () = assert!(SPARE_RAM.end().is_multiple_of(4) && SPARE_RAM.len > 4 * BYTES);
    (SPARE_RAM.end() - BYTES) as *mut u32
}

fn read_mark() -> Kept {
    let mut w = [0; MARK_WORDS];
    for (i, x) in w.iter_mut().enumerate() {
        // SAFETY: RAM outside every section of the image, word-aligned
        // (`mark_words`).
        *x = unsafe { mark_words().add(i).read_volatile() };
    }
    Mark::read(&w)
}

fn write_mark(w: [u32; MARK_WORDS]) {
    for (i, x) in w.into_iter().enumerate() {
        // SAFETY: as in `read_mark`.
        unsafe { mark_words().add(i).write_volatile(x) };
    }
}

/// What the boot found of a mark.
enum AtBoot {
    None,
    Spoiled,
    Away { mark: Mark, edge: Edge },
    Failed { mark: Mark, error: Error },
}

impl AtBoot {
    fn log(&self) {
        match self {
            AtBoot::None => log::info!("clock: no mark"),
            AtBoot::Spoiled => log::warn!("clock: the mark is spoiled"),
            AtBoot::Failed { mark, error } => {
                log::warn!(
                    "clock: away not measured: {:?} (chip c1={})",
                    error,
                    mark.c1
                )
            }
            AtBoot::Away { mark, edge } => {
                let vl = match edge.registers.vl() {
                    true => " VL set: not a measurement",
                    false => "",
                };
                log::info!(
                    "clock: away {} ms (chip {}→{}, node e1={} left={} e2={} window_us={} {}){}",
                    Fixed(mark.away_us(edge.c, edge.at), 1000),
                    mark.c1,
                    edge.c,
                    mark.e1,
                    mark.left,
                    edge.at,
                    edge.window,
                    Sources,
                    vl
                );
            }
        }
    }
}

/// A count of thousandths, as µs to ms, or of hundredths, to its places.
struct Fixed(i64, u64);

impl fmt::Display for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let v = self.0.unsigned_abs();
        let places = if self.1 == 1000 { 3 } else { 2 };
        write!(f, "{sign}{}.{:0places$}", v / self.1, v % self.1)
    }
}

/// What `clock mark` does after storing the mark.
#[derive(Clone, Copy)]
pub enum Then {
    Stay,
    /// A soft reset.
    Reset,
    /// Hang, the processor held, until the watchdog resets the chip.
    Watchdog,
}

/// The supply's setting (nRF52840 Product Specification, POWER, Main
/// supply; UICR, REGOUT0): which regulator mode runs, and REGOUT0, the
/// voltage of VDD, at which the pins and the bus run, in high-voltage mode;
/// in normal mode VDD comes from outside the chip and REGOUT0 does not
/// apply.
struct Supply;

impl fmt::Display for Supply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use embassy_nrf::pac::power::vals::Mainregstatus;
        let mode = match embassy_nrf::pac::POWER
            .mainregstatus()
            .read()
            .mainregstatus()
        {
            Mainregstatus::High => "high (VDDH)",
            Mainregstatus::Normal => "normal (VDD)",
        };
        let raw = embassy_nrf::pac::UICR.regout0().read().0;
        let vout = match raw & 0x7 {
            0 => "1.8 V",
            1 => "2.1 V",
            2 => "2.4 V",
            3 => "2.7 V",
            4 => "3.0 V",
            5 => "3.3 V",
            7 => "1.8 V (erased, the default)",
            _ => "reserved",
        };
        write!(f, "mainreg={mode} regout0=0x{raw:08x} vout={vout}")
    }
}

fn line(sda_scl: (bool, bool)) -> &'static str {
    match sda_scl {
        (true, true) => "idle",
        (false, true) => "sda-low",
        (true, false) => "scl-low",
        (false, false) => "both-low",
    }
}

fn registers_hex(r: &Registers) -> impl fmt::Display + '_ {
    struct Hex<'a>(&'a [u8]);
    impl fmt::Display for Hex<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
        }
    }
    Hex(&r.0)
}

/// `clock`: the registers, VL, the time, the node's clock at the read,
/// the supply and this boot's reset; then what the boot found of a mark.
pub fn report(chip: &mut ClockChip, clock: &Clock, reset: Cause) {
    let now = chip.chip.lines();
    let node = node_us();
    let at = clock.now_us();
    let r = chip.registers();
    let read = clock.now_us() - at;
    match r {
        Err(e) => log::warn!(
            "clock: {:?} bus={} bus_at_boot={} {} {} reset={}",
            e,
            line(now),
            line(chip.chip.found()),
            Rail,
            Supply,
            reset
        ),
        Ok(r) => {
            struct Time(Option<chip::Time>);
            impl fmt::Display for Time {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    match self.0 {
                        Some(t) => write!(f, "time={} c={}", t, t.since_2000()),
                        None => f.write_str("time=none"),
                    }
                }
            }
            log::info!(
                "clock regs={} vl={} stop={} {} node_us={} fine_us={} read_us={} bus_at_boot={} {} {} {} reset={}",
                registers_hex(&r),
                u8::from(r.vl()),
                u8::from(r.stopped()),
                Time(r.time()),
                node,
                at,
                read,
                line(chip.chip.found()),
                Rail,
                Supply,
                Sources,
                reset
            );
        }
    }
    chip.log_boot();
}

/// `clock pins`: SDA and SCL read with the pins' pull-ups, pull-downs or
/// neither, nothing driven, with the rail as it is, then down, then up
/// again: with a pull-down a line that reads high has a live pull-up of
/// its own, and with a pull-up one that reads low is pulled low from
/// outside. The rail's cut takes the radio's, the external flash's and
/// the screen's supply; the console then resets the radio.
pub async fn pins(chip: &mut ClockChip) {
    /// How long the rail is left down: its loads, the radio, the GPS and
    /// the flash, draw it down within it, a guess the reading checks.
    const DOWN_MS: u64 = 100;
    struct Lines((bool, bool));
    impl fmt::Display for Lines {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            let hl = |b| if b { 'h' } else { 'l' };
            write!(f, "sda={},scl={}", hl(self.0 .0), hl(self.0 .1))
        }
    }
    for rail in [None, Some(false), Some(true)] {
        if let Some(up) = rail {
            set_rail(up);
            let ms = match up {
                true => u64::from(bark_image::ext_flash::RAIL_SETTLE_US) / 1000,
                false => DOWN_MS,
            };
            Timer::after_millis(ms).await;
        }
        let up = chip.chip.levels(Pull::Up);
        let down = chip.chip.levels(Pull::Down);
        let none = chip.chip.levels(Pull::None);
        log::info!(
            "clock pins {} pull_up={} pull_down={} no_pull={}",
            Rail,
            Lines(up),
            Lines(down),
            Lines(none)
        );
    }
}

/// `clock set`: VL cleared and the count started from 2000-01-01.
pub fn set(chip: &mut ClockChip, clock: &Clock, reset: Cause) {
    match embassy_futures::block_on(chip.chip.set()) {
        Ok(()) => report(chip, clock, reset),
        Err(e) => log::warn!("clock set: {:?}", e),
    }
}

/// `clock edge n`: n edges, a second apart, each on the node's clock and
/// the stopwatch, the latter on the 32 MHz crystal, and each clock's rate
/// against the chip's over them.
pub async fn edges(chip: &mut ClockChip, clock: &Clock, n: u32) {
    crystal();
    let mut first: Option<Edge> = None;
    let mut edge = chip.edge_soon(clock).await;
    for k in 0..n {
        let e = match edge {
            Ok(e) => e,
            Err(e) => {
                log::warn!("clock edge k={}: {:?}", k, e);
                return;
            }
        };
        let f = *first.get_or_insert(e);
        // A clock's time at this edge less at the first, less the chip's
        // seconds between them.
        let chip_us = (i64::from(e.c) - i64::from(f.c)) * 1_000_000;
        let off = (e.at - f.at) as i64 - chip_us;
        let fine_off = (e.fine - f.fine) as i64 - chip_us;
        log::info!(
            "clock edge k={} c={} vl={} node_us={} frac_us={} off_us={} fine_us={} fine_off_us={} window_us={} read_us={} reads={}",
            k,
            e.c,
            u8::from(e.registers.vl()),
            e.at,
            e.at % 1_000_000,
            off,
            e.fine,
            fine_off,
            e.window,
            e.read,
            e.reads
        );
        if k + 1 < n {
            chip.sleep_after(clock, e.fine).await;
            edge = chip.edge(clock);
        } else if e.c > f.c {
            // ppm in hundredths, each clock against the chip's.
            let ppm = |off: i64| Fixed(off * 100_000_000 / chip_us, 100);
            log::info!(
                "clock edges n={} span_us={} off_us={} node_vs_chip_ppm={} fine_off_us={} fine_vs_chip_ppm={} {}",
                n,
                chip_us,
                off,
                ppm(off),
                fine_off,
                ppm(fine_off),
                Sources
            );
        }
    }
}

/// Most searches `clock search` makes, whose edges it keeps for their
/// line: 600 searches in some 20 minutes measured `W` on board 9654
/// (`docs/node.md`, "The board's clock chip").
pub const SEARCHES_MAX: u32 = 1_000;

/// Each search's edge: its count since the first's, and the node's clock
/// at it against the first edge and the chip's seconds, µs.
static OFFSETS: Mutex<CriticalSectionRawMutex, RefCell<[(u32, i32); SEARCHES_MAX as usize]>> =
    Mutex::new(RefCell::new([(0, 0); SEARCHES_MAX as usize]));

/// The least-squares line through `points`, each a count of the chip's
/// seconds and an offset of the node's clock in µs: its slope, the node's
/// clock against the chip's, in hundredths of a ppm; and the spread of the
/// points about it, the most above it and the most below it, µs.
fn fitted(points: &[(u32, i32)]) -> (i64, i64) {
    let n = points.len() as f64;
    let (mx, my) = points.iter().fold((0.0, 0.0), |(x, y), &(c, off)| {
        (x + f64::from(c) / n, y + f64::from(off) / n)
    });
    let (sxx, sxy) = points.iter().fold((0.0, 0.0), |(xx, xy), &(c, off)| {
        let (dx, dy) = (f64::from(c) - mx, f64::from(off) - my);
        (xx + dx * dx, xy + dx * dy)
    });
    let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    let (lo, hi) = points.iter().fold((0.0f64, 0.0f64), |(lo, hi), &(c, off)| {
        let r = f64::from(off) - my - slope * (f64::from(c) - mx);
        (lo.min(r), hi.max(r))
    });
    ((slope * 100.0) as i64, (hi - lo) as i64)
}

/// `clock search n step_ms`: n edges found by the node's search
/// ([`ClockChip::search`]), each search started at another phase of the
/// second ([`SEARCH_PHASE_MS`]); each edge on the node's clock and the
/// stopwatch with the reads, the bytes and the window that found it; then
/// the edges' spread about their line and the node's clock against the
/// chip's along it, and the stopwatch's against the chip's from the first
/// edge to the last.
pub async fn searches(chip: &mut ClockChip, clock: &Clock, n: u32, step_ms: u32) {
    let n = n.min(SEARCHES_MAX);
    crystal();
    let step = u64::from(step_ms) * 1000;
    let mut first: Option<Edge> = None;
    let mut total = 0;
    for k in 0..n {
        let before = chip.chip.bytes();
        let e = match chip.search(clock, step).await {
            Ok(e) => e,
            Err(e) => {
                log::warn!("clock search k={}: {:?}", k, e);
                return;
            }
        };
        total += e.reads;
        let bytes = chip.chip.bytes().wrapping_sub(before);
        let f = *first.get_or_insert(e);
        // As in `edges`.
        let chip_us = (i64::from(e.c) - i64::from(f.c)) * 1_000_000;
        let off = (e.at - f.at) as i64 - chip_us;
        let fine_off = (e.fine - f.fine) as i64 - chip_us;
        OFFSETS.lock(|o| o.borrow_mut()[k as usize] = (e.c - f.c, off as i32));
        log::info!(
            "clock search k={} step_ms={} c={} vl={} node_us={} off_us={} fine_us={} fine_off_us={} window_us={} reads={} bytes={}",
            k,
            step_ms,
            e.c,
            u8::from(e.registers.vl()),
            e.at,
            off,
            e.fine,
            fine_off,
            e.window,
            e.reads,
            bytes
        );
        if k + 1 < n {
            let phase = u64::from(k + 1) * SEARCH_PHASE_MS % 1000;
            sleep_until(clock, e.fine + phase * 1000).await;
        } else if e.c > f.c {
            let (slope, spread) = OFFSETS.lock(|o| fitted(&o.borrow()[..n as usize]));
            let ppm = |off: i64| Fixed(off * 100_000_000 / chip_us, 100);
            log::info!(
                "clock searches n={} step_ms={} reads={} span_us={} spread_us={} node_vs_chip_ppm={} fine_off_us={} fine_vs_chip_ppm={} {}",
                n,
                step_ms,
                total,
                chip_us,
                spread,
                Fixed(slope, 100),
                fine_off,
                ppm(fine_off),
                Sources
            );
        }
    }
}

/// What `clock poke` repeats.
#[derive(Clone, Copy)]
pub enum Poke {
    /// The read of VL_seconds alone.
    Seconds,
    /// The read of every register.
    Registers,
    /// CLKOUT's write, which changes nothing, CLKOUT being off already.
    Write,
}

impl fmt::Display for Poke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Poke::Seconds => "seconds",
            Poke::Registers => "registers",
            Poke::Write => "write",
        })
    }
}

/// `clock poke n what`: an edge found by the node's search, n accesses of
/// one kind back to back, and the next edge found again; both edges as
/// `clock search` logs them, the bytes on the bus from the first edge's
/// new read to the second's by the bus's own count, and the time the n
/// took. From several n the advance of each kind is fitted.
pub async fn poke(chip: &mut ClockChip, clock: &Clock, n: u32, what: Poke) {
    crystal();
    let first = match chip.chip.edge(|| clock.now_us(), chip::STEP_US).await {
        Ok(f) => f,
        Err(e) => return log::warn!("clock poke: {:?}", e),
    };
    let begun = clock.now_us();
    for _ in 0..n {
        let done = match what {
            Poke::Seconds => chip.chip.vl_seconds().await.map(drop),
            Poke::Registers => chip.chip.registers().await.map(drop),
            Poke::Write => chip.chip.clkout_off().await,
        };
        if let Err(e) = done {
            return log::warn!("clock poke: {:?}", e);
        }
    }
    let took = clock.now_us() - begun;
    let second = match chip.chip.edge(|| clock.now_us(), chip::STEP_US).await {
        Ok(f) => f,
        Err(e) => return log::warn!("clock poke: {:?}", e),
    };
    let (a, b) = (probed(clock, &first), probed(clock, &second));
    log::info!(
        "clock poke what={} n={} c0={} node0_us={} fine0_us={} c1={} node1_us={} fine1_us={} bytes={} took_us={}",
        what,
        n,
        a.c,
        a.at,
        a.fine,
        b.c,
        b.at,
        b.fine,
        // From the first edge's new read to the second's, both counted
        // (`bark_fw_logic::clock_chip::Counted`).
        second
            .counted
            .bytes
            .wrapping_sub(first.counted.bytes)
            .wrapping_add(chip::SECONDS_BYTES),
        took
    );
}

/// `clock mark`: an edge kept for the next boot, which logs the time
/// away from it; then, if asked, a soft reset or a hang the watchdog
/// ends, each once the log has reached the host, the mark then holding
/// the time from the edge to that instant.
pub async fn mark(chip: &mut ClockChip, clock: &Clock, then: Then) {
    let e = match chip.edge_soon(clock).await {
        Ok(e) => e,
        Err(e) => {
            log::warn!("clock mark: {:?}", e);
            return;
        }
    };
    let mut mark = Mark {
        c1: e.c,
        e1: e.at as u32,
        left: 0,
    };
    write_mark(mark.words());
    log::info!(
        "clock mark c1={} e1={} vl={} window_us={} read_us={} {}",
        mark.c1,
        mark.e1,
        u8::from(e.registers.vl()),
        e.window,
        e.read,
        Sources
    );
    match then {
        Then::Stay => {}
        // Through the firmware's own reboot, whose log line says the reset
        // was asked for (`scripts/checks.py`, `resets`).
        Then::Reset => {
            bark_parts::update::reboot_then(&crate::LOGGER, || {
                mark.left = (node_us() - e.at) as u32;
                write_mark(mark.words());
            })
            .await
        }
        Then::Watchdog => {
            // Its line, which `scripts/checks.py` takes as a reset asked for.
            log::info!("clock mark: hanging until the watchdog resets the chip");
            crate::LOGGER.flushed_wait().await;
            mark.left = (node_us() - e.at) as u32;
            write_mark(mark.words());
            // The executor held, the watchdog's feeding starves.
            loop {
                core::hint::spin_loop()
            }
        }
    }
}
