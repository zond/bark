//! The bench's probe of the board's PCF8563 clock chip
//! (`docs/clock-probe-2026-12-13.md`): whether it answers at the voltage
//! the pins run at, keeps counting through each kind of reset, and how
//! precisely its seconds edge is found by polling. The registers are
//! decoded in `bark_fw_logic::clock_chip`.
//!
//! The bus is driven in software on the two pins, as the node's driver is
//! planned to be (D294): open drain, with the pins' own pull-ups, as no
//! schematic fact in the repository says the board has its own.

use core::fmt;

use bark_fw_logic::clock_chip::{
    self as chip, Kept, Mark, Registers, ADDRESS, CONTROL_STATUS_1, MARK_WORDS, REGISTERS,
    VL_SECONDS,
};
use bark_fw_logic::reset::Cause;
use bark_image::layout::PANIC_DUMP;
use embassy_nrf::gpio::{Flex, OutputDrive, Pull};
use embassy_time::Timer;

use crate::clock::Clock;

/// Half a bit, µs, for each of SCL's low and high phases: above the
/// standard mode's least low and high times, 4.7 µs and 4.0 µs (I2C-bus
/// specification, UM10204, Table 10), about 100 kHz. Not the chip's
/// 400 kHz: the pins' pull-ups, 13 kΩ typical (nRF52840 Product
/// Specification, GPIO, RPU), rise slowly on the bus's capacitance, and
/// a slow rise of SDA must still end within the low phase.
const HALF_US: u32 = 5;

/// How long SCL may take to rise once released, µs, before the bus is
/// taken for held: far beyond any rise through a pull-up.
const RISE_LIMIT_US: u32 = 1_000;

/// The longest wait for the seconds to change, µs: a second, and room
/// for the two clocks' rates and the reads.
const EDGE_LIMIT_US: u64 = 1_100_000;

/// After an edge, how long to sleep before polling for the next, µs:
/// the next is a second on, and this leaves 100 ms of polling, beyond
/// the two clocks' rates and the first edge's window.
const SLEEP_US: u64 = 900_000;

/// Wait at least `us`. `cortex_m::asm::delay` counts iterations of a loop
/// that takes three cycles or more each on the Cortex-M4, as its own
/// documentation says; given the cycles it would wait three times as long.
fn wait_us(us: u32) {
    const LOOP_CYCLES: u32 = 3;
    cortex_m::asm::delay((us * (bark_board::CPU_HZ / 1_000_000) as u32).div_ceil(LOOP_CYCLES));
}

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
fn set_rail(up: bool) {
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
struct Rail;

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

/// What went wrong on the bus.
#[derive(Clone, Copy, Debug)]
pub enum Error {
    /// SDA or SCL low before a start: another driver, or the chip stuck.
    Busy,
    /// SCL did not rise once released.
    ClockHeld,
    /// No acknowledge of the address: no chip answers, or not at this
    /// supply.
    NoAnswer,
    /// No acknowledge of a byte written.
    Refused,
    /// The seconds did not change within [`EDGE_LIMIT_US`]: the clock is
    /// stopped.
    NoEdge,
    /// A register holds what no time does.
    NoTime,
}

/// The bus on SDA and SCL, open drain: a pin set high is released and the
/// pull-up raises it; set low, it is driven low.
struct Bus {
    sda: Flex<'static>,
    scl: Flex<'static>,
}

impl Bus {
    fn new(i2c: bark_board::I2c) -> Bus {
        let mut sda = Flex::new(i2c.sda);
        let mut scl = Flex::new(i2c.scl);
        for pin in [&mut sda, &mut scl] {
            pin.set_high();
            pin.set_as_input_output(Pull::Up, OutputDrive::Standard0Disconnect1);
        }
        // INT, P0.16, is not read: it stays in its reset state.
        Bus { sda, scl }
    }

    /// Free a bus a reset left in the middle of a read, the chip holding
    /// SDA low for a bit it is sending: nine clocks let it finish the byte
    /// and see no acknowledge, then a stop (UM10204, Bus clear). Returns
    /// the lines as found, SDA then SCL, high or not.
    fn recover(&mut self) -> (bool, bool) {
        wait_us(HALF_US);
        let found = (self.sda.is_high(), self.scl.is_high());
        for _ in 0..9 {
            self.scl.set_low();
            wait_us(HALF_US);
            let _ = self.scl_high();
            wait_us(HALF_US);
        }
        self.scl.set_low();
        wait_us(HALF_US);
        let _ = self.stop();
        found
    }

    /// Release SCL and wait for it to rise.
    fn scl_high(&mut self) -> Result<(), Error> {
        self.scl.set_high();
        for _ in 0..RISE_LIMIT_US {
            if self.scl.is_high() {
                return Ok(());
            }
            wait_us(1);
        }
        Err(Error::ClockHeld)
    }

    fn start(&mut self) -> Result<(), Error> {
        if !(self.sda.is_high() && self.scl.is_high()) {
            return Err(Error::Busy);
        }
        self.sda.set_low();
        wait_us(HALF_US);
        self.scl.set_low();
        wait_us(HALF_US);
        Ok(())
    }

    /// A repeated start, from SCL low.
    fn restart(&mut self) -> Result<(), Error> {
        self.sda.set_high();
        wait_us(HALF_US);
        self.scl_high()?;
        wait_us(HALF_US);
        self.sda.set_low();
        wait_us(HALF_US);
        self.scl.set_low();
        wait_us(HALF_US);
        Ok(())
    }

    /// A stop, from SCL low; the bus is then free for at least the half
    /// bit, above the standard mode's 4.7 µs between a stop and a start.
    /// Both lines are released whatever SCL does: a stop that left SDA
    /// driven low when SCL could not rise held the bus for good, until
    /// the next transfer's recovery (on a89b, 2026-12-13).
    fn stop(&mut self) -> Result<(), Error> {
        self.sda.set_low();
        wait_us(HALF_US);
        let up = self.scl_high();
        wait_us(HALF_US);
        self.sda.set_high();
        wait_us(HALF_US);
        up
    }

    /// SDA and SCL as they read now, high or not, both released.
    fn lines(&mut self) -> (bool, bool) {
        self.sda.set_high();
        self.scl.set_high();
        wait_us(HALF_US);
        (self.sda.is_high(), self.scl.is_high())
    }

    /// The lines read with the pins' pull-ups, pull-downs or neither,
    /// nothing driven; the bus is set back as it was.
    fn levels(&mut self, pull: Pull) -> (bool, bool) {
        self.sda.set_as_input(pull);
        self.scl.set_as_input(pull);
        // 13 kΩ on a few hundred pF settles in a few µs.
        wait_us(50);
        let read = (self.sda.is_high(), self.scl.is_high());
        for pin in [&mut self.sda, &mut self.scl] {
            pin.set_high();
            pin.set_as_input_output(Pull::Up, OutputDrive::Standard0Disconnect1);
        }
        read
    }

    /// One bit, from SCL low and back to it; what SDA read while SCL was
    /// high.
    fn bit(&mut self, one: bool) -> Result<bool, Error> {
        match one {
            true => self.sda.set_high(),
            false => self.sda.set_low(),
        }
        wait_us(HALF_US);
        self.scl_high()?;
        wait_us(HALF_US);
        let read = self.sda.is_high();
        self.scl.set_low();
        Ok(read)
    }

    /// Write a byte; whether it was acknowledged.
    fn write_byte(&mut self, byte: u8) -> Result<bool, Error> {
        for i in (0..8).rev() {
            self.bit(byte >> i & 1 != 0)?;
        }
        Ok(!self.bit(true)?)
    }

    /// Read a byte, and acknowledge it if more are to follow.
    fn read_byte(&mut self, more: bool) -> Result<u8, Error> {
        let mut byte = 0;
        for _ in 0..8 {
            byte = byte << 1 | u8::from(self.bit(true)?);
        }
        self.bit(!more)?;
        Ok(byte)
    }

    /// Read `out.len()` registers from `register` in one transfer.
    fn read(&mut self, register: u8, out: &mut [u8]) -> Result<(), Error> {
        let done = self.start().and_then(|()| {
            if !self.write_byte(ADDRESS << 1)? {
                return Err(Error::NoAnswer);
            }
            if !self.write_byte(register)? {
                return Err(Error::Refused);
            }
            self.restart()?;
            if !self.write_byte(ADDRESS << 1 | 1)? {
                return Err(Error::NoAnswer);
            }
            let n = out.len();
            for (i, b) in out.iter_mut().enumerate() {
                *b = self.read_byte(i + 1 < n)?;
            }
            Ok(())
        });
        self.end(done)
    }

    /// Write `bytes` to the registers from `register` in one transfer.
    fn write(&mut self, register: u8, bytes: &[u8]) -> Result<(), Error> {
        let done = self.start().and_then(|()| {
            if !self.write_byte(ADDRESS << 1)? {
                return Err(Error::NoAnswer);
            }
            for &b in core::iter::once(&register).chain(bytes) {
                if !self.write_byte(b)? {
                    return Err(Error::Refused);
                }
            }
            Ok(())
        });
        self.end(done)
    }

    /// A stop after a transfer begun, whatever it came to.
    fn end(&mut self, done: Result<(), Error>) -> Result<(), Error> {
        if matches!(done, Err(Error::Busy)) {
            // Freed for the next transfer, which then says whether it
            // helped.
            self.recover();
            return done;
        }
        let stopped = self.stop();
        done.and(stopped)
    }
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
}

/// The clock chip on the board's I2C pins.
pub struct ClockChip {
    bus: Bus,
    /// SDA and SCL as the boot found them, before the bus was freed.
    found: (bool, bool),
    /// What the boot found of a mark, which `clock` repeats, as a boot
    /// on the cell alone logs it to no host.
    boot: AtBoot,
}

impl ClockChip {
    /// Take the pins and free the bus; then, as nothing else runs yet,
    /// read a kept mark and clear it, and if there was one, find the
    /// chip's next edge with the processor held.
    pub fn new(i2c: bark_board::I2c, clock: &Clock) -> ClockChip {
        let mut bus = Bus::new(i2c);
        let found = bus.recover();
        let mut chip = ClockChip {
            bus,
            found,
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
                        chip.bus.recover();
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

    fn registers(&mut self) -> Result<Registers, Error> {
        let mut r = [0; REGISTERS];
        self.bus.read(CONTROL_STATUS_1, &mut r)?;
        Ok(Registers(r))
    }

    fn vl_seconds(&mut self) -> Result<u8, Error> {
        let mut s = [0];
        self.bus.read(VL_SECONDS, &mut s)?;
        Ok(s[0])
    }

    /// Poll the seconds register alone until it changes, each read right
    /// after the last, the processor held: at most [`EDGE_LIMIT_US`].
    fn edge(&mut self, clock: &Clock) -> Result<Edge, Error> {
        let begun = clock.now_us();
        let mut last = (begun, self.vl_seconds()?);
        loop {
            let fine = clock.now_us();
            let at = node_us();
            let s = self.vl_seconds()?;
            let read = clock.now_us() - fine;
            if chip::seconds(s) != chip::seconds(last.1) {
                let registers = self.registers()?;
                let t = registers.time().ok_or(Error::NoTime)?;
                return Ok(Edge {
                    at,
                    fine,
                    window: (fine - last.0) as u32,
                    read: read as u32,
                    registers,
                    c: t.since_2000(),
                });
            }
            if fine - begun > EDGE_LIMIT_US {
                return Err(Error::NoEdge);
            }
            last = (fine, s);
        }
    }

    /// An edge found precisely without holding the processor for a
    /// second: one found while yielding between reads, a sleep to just
    /// before the next, and that one polled for with the processor held.
    async fn edge_soon(&mut self, clock: &Clock) -> Result<Edge, Error> {
        let begun = clock.now_us();
        let first = self.vl_seconds()?;
        let coarse = loop {
            embassy_futures::yield_now().await;
            let at = clock.now_us();
            if chip::seconds(self.vl_seconds()?) != chip::seconds(first) {
                break at;
            }
            if at - begun > EDGE_LIMIT_US {
                return Err(Error::NoEdge);
            }
        };
        self.sleep_after(clock, coarse).await;
        self.edge(clock)
    }

    async fn sleep_after(&mut self, clock: &Clock, edge: u64) {
        let gone = clock.now_us() - edge;
        Timer::after_micros(SLEEP_US.saturating_sub(gone)).await;
    }
}

/// The kept mark's words: the last of the panic message's region, below
/// every other use of RAM, which a reset through the board's bootloader
/// and the loader leaves as it was (`bark_image::layout`, PANIC_DUMP). A
/// panic message long enough to reach them spoils the mark, which its
/// check then says. Not GPREGRET or GPREGRET2, which hold a byte each and
/// the first the bootloader's own (`bark_parts::touch`).
fn mark_words() -> *mut u32 {
    const BYTES: u32 = (4 * MARK_WORDS) as u32;
    const _: () = assert!(PANIC_DUMP.end().is_multiple_of(4) && PANIC_DUMP.len > 4 * BYTES);
    (PANIC_DUMP.end() - BYTES) as *mut u32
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
    let now = chip.bus.lines();
    let node = node_us();
    let at = clock.now_us();
    let r = chip.registers();
    let read = clock.now_us() - at;
    match r {
        Err(e) => log::warn!(
            "clock: {:?} bus={} bus_at_boot={} {} {} reset={}",
            e,
            line(now),
            line(chip.found),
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
                line(chip.found),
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
        let up = chip.bus.levels(Pull::Up);
        let down = chip.bus.levels(Pull::Down);
        let none = chip.bus.levels(Pull::None);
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
    match chip.bus.write(CONTROL_STATUS_1, &chip::START) {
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
            "clock edge k={} c={} vl={} node_us={} frac_us={} off_us={} fine_us={} fine_off_us={} window_us={} read_us={}",
            k,
            e.c,
            u8::from(e.registers.vl()),
            e.at,
            e.at % 1_000_000,
            off,
            e.fine,
            fine_off,
            e.window,
            e.read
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
    let reset = match then {
        Then::Stay => return,
        Then::Reset => true,
        Then::Watchdog => false,
    };
    if !reset {
        log::info!("clock mark: hanging until the watchdog resets the chip");
    }
    crate::LOGGER.drained().await;
    mark.left = (node_us() - e.at) as u32;
    write_mark(mark.words());
    if reset {
        cortex_m::peripheral::SCB::sys_reset()
    }
    // The executor held, the watchdog's feeding starves.
    loop {
        core::hint::spin_loop()
    }
}
