//! The board's PCF8563 clock chip on its I2C pins, SDA P0.26 and SCL
//! P0.27, driven in software: open drain at about 100 kHz, with a
//! recovery for a bus a reset left mid-read, yielding after each byte
//! (roadmap D218), so that the search for an edge runs beside the radio
//! (`docs/node.md`, "The board's clock chip"). The registers and the
//! arithmetic are `bark_fw_logic::clock_chip`'s. The node and the console's
//! probe both use it. The chip is read only with the switched rail up and
//! settled: its bus's pull-ups hang on it.

use bark_fw_logic::clock_chip::{
    Counted, Failed, Next, Read, Registers, Search, ADDRESS, CONTROL_STATUS_1, REGISTERS, START,
    VL_SECONDS,
};
use embassy_futures::yield_now;
use embassy_nrf::gpio::{Flex, OutputDrive, Pull};
use embassy_time::Timer;

/// Half a bit, µs, for each of SCL's low and high phases: above the
/// standard mode's least low and high times, 4.7 µs and 4.0 µs (I2C-bus
/// specification, UM10204, Table 10), about 100 kHz. Not the chip's
/// 400 kHz: the pull-ups rise slowly on the bus's capacitance, and a slow
/// rise of SDA must still end within the low phase.
const HALF_US: u32 = 5;

/// How long SCL may take to rise once released, µs, before the bus is
/// taken for held: ten times a rise through the 13 kΩ pull-up on a few
/// hundred pF, about 4 µs, so that a held clock holds the processor no
/// longer than a bit does.
const RISE_LIMIT_US: u32 = 40;

/// CLKOUT_control, and its value with the output off (datasheet, Table
/// 22): CLKOUT is on after the chip's power-up, and draws more.
const CLKOUT_CONTROL: u8 = 0x0D;
const CLKOUT_OFF: u8 = 0x00;

/// Wait at least `us`. `cortex_m::asm::delay` counts iterations of a loop
/// that takes three cycles or more each on the Cortex-M4, as its own
/// documentation says; given the cycles it would wait three times as long.
pub fn wait_us(us: u32) {
    const LOOP_CYCLES: u32 = 3;
    cortex_m::asm::delay((us * (bark_board::CPU_HZ / 1_000_000) as u32).div_ceil(LOOP_CYCLES));
}

/// What went wrong on the bus or with the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// The seconds did not change where the edge was due: the clock is
    /// stopped, or both attempts came too late to see it.
    NoEdge,
    /// The registers read after the edge hold no time, VL is set, differ
    /// between two reads, or their seconds are not those the poll saw
    /// arrive as the next, twice.
    NoTime,
}

/// The bus on SDA and SCL, open drain: a pin set high is released and the
/// pull-up raises it; set low, it is driven low.
struct Bus {
    sda: Flex<'static>,
    scl: Flex<'static>,
    /// Every byte clocked since the bus was taken, wrapping, addresses
    /// included, and the nine clocks that free it as one: each may put the
    /// chip's count ahead (`docs/node.md`, "The board's clock chip").
    bytes: u32,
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
        Bus { sda, scl, bytes: 0 }
    }

    /// Free a bus a reset left in the middle of a read, the chip holding
    /// SDA low for a bit it is sending: nine clocks let it finish the byte
    /// and see no acknowledge, then a stop (UM10204, Bus clear), yielding
    /// after each clock, which holds the processor at most two half bits
    /// and the rise's limit, 50 µs. Returns the lines as found, SDA then
    /// SCL, high or not.
    async fn recover(&mut self) -> (bool, bool) {
        wait_us(HALF_US);
        let found = (self.sda.is_high(), self.scl.is_high());
        for _ in 0..9 {
            self.scl.set_low();
            wait_us(HALF_US);
            let _ = self.scl_high();
            wait_us(HALF_US);
            yield_now().await;
        }
        self.scl.set_low();
        wait_us(HALF_US);
        let _ = self.stop();
        // Nine clocks, as a byte and its acknowledge.
        self.bytes = self.bytes.wrapping_add(1);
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
    /// driven low when SCL could not rise held the bus for good (on a89b,
    /// 2026-12-13).
    fn stop(&mut self) -> Result<(), Error> {
        self.sda.set_low();
        wait_us(HALF_US);
        let up = self.scl_high();
        wait_us(HALF_US);
        self.sda.set_high();
        wait_us(HALF_US);
        up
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

    /// Clock a byte, every byte the bus carries: `out` sent, all ones to
    /// leave SDA to the chip, and `ninth` as the acknowledge's bit; the
    /// eight bits read, and the ninth. SCL is held low after it, so the
    /// chip waits while the task yields.
    async fn byte(&mut self, out: u8, ninth: bool) -> Result<(u8, bool), Error> {
        self.bytes = self.bytes.wrapping_add(1);
        let mut read = 0;
        for i in (0..8).rev() {
            read = read << 1 | u8::from(self.bit(out >> i & 1 != 0)?);
        }
        let ninth = self.bit(ninth)?;
        yield_now().await;
        Ok((read, ninth))
    }

    /// Write a byte; whether it was acknowledged.
    async fn write_byte(&mut self, byte: u8) -> Result<bool, Error> {
        Ok(!self.byte(byte, true).await?.1)
    }

    /// Read a byte, and acknowledge it if more are to follow.
    async fn read_byte(&mut self, more: bool) -> Result<u8, Error> {
        Ok(self.byte(0xFF, !more).await?.0)
    }

    /// Write `bytes` to the registers from `register`, then read
    /// `out.len()` from where that left the chip's address, in one
    /// transfer.
    async fn transfer(&mut self, register: u8, bytes: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let done = async {
            self.start()?;
            if !self.write_byte(ADDRESS << 1).await? {
                return Err(Error::NoAnswer);
            }
            for &b in core::iter::once(&register).chain(bytes) {
                if !self.write_byte(b).await? {
                    return Err(Error::Refused);
                }
            }
            if !out.is_empty() {
                self.restart()?;
                if !self.write_byte(ADDRESS << 1 | 1).await? {
                    return Err(Error::NoAnswer);
                }
                let n = out.len();
                for (i, b) in out.iter_mut().enumerate() {
                    *b = self.read_byte(i + 1 < n).await?;
                }
            }
            Ok(())
        }
        .await;
        self.end(done).await
    }

    /// Read `out.len()` registers from `register` in one transfer.
    async fn read(&mut self, register: u8, out: &mut [u8]) -> Result<(), Error> {
        self.transfer(register, &[], out).await
    }

    /// Write `bytes` to the registers from `register` in one transfer.
    async fn write(&mut self, register: u8, bytes: &[u8]) -> Result<(), Error> {
        self.transfer(register, bytes, &mut []).await
    }

    /// A stop after a transfer begun, whatever it came to.
    async fn end(&mut self, done: Result<(), Error>) -> Result<(), Error> {
        if matches!(done, Err(Error::Busy)) {
            // Freed for the next transfer, which then says whether it
            // helped.
            self.recover().await;
            return done;
        }
        let stopped = self.stop();
        done.and(stopped)
    }
}

/// A poll that saw the seconds change: the start of the last read of the
/// old second and its byte, the start and end of the first of the new, on
/// the clock the poll was given, in µs; the new seconds' byte; every
/// register, read twice right after; and how many times the seconds were
/// read, which the console's probe logs, as each read moves the chip's
/// count (`docs/node.md`, "The board's clock chip").
#[derive(Clone, Copy, Debug)]
pub struct Polled {
    pub old_us: u64,
    pub old: u8,
    pub new_us: u64,
    pub end_us: u64,
    pub polled: u8,
    pub registers: Registers,
    pub again: Registers,
    pub reads: u32,
}

/// An edge the search found ([`ClockChip::edge`]), with what the
/// console's probe logs of it: the start of the last read of the old
/// second, the start and end of the first of the new, on the clock the
/// search was given, in µs; the registers read right after; and the reads
/// of the seconds in the search's seldom and close parts, each of which
/// moves the chip's count (`docs/node.md`, "The board's clock chip").
/// `counted` is the edge with the bus's count of bytes at the end of the
/// read that saw its new second.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub counted: Counted,
    pub old_us: u64,
    pub new_us: u64,
    pub end_us: u64,
    pub registers: Registers,
    pub seldom: u32,
    pub close: u32,
}

/// The clock chip on the board's I2C pins.
pub struct ClockChip {
    bus: Bus,
    /// SDA and SCL as the chip was taken, before the bus was freed.
    found: (bool, bool),
}

impl ClockChip {
    /// Take the pins and free the bus.
    pub async fn new(i2c: bark_board::I2c) -> ClockChip {
        let mut bus = Bus::new(i2c);
        let found = bus.recover().await;
        ClockChip { bus, found }
    }

    /// Every byte on the chip's bus since it was taken, wrapping
    /// (`Bus::bytes`).
    pub fn bytes(&self) -> u32 {
        self.bus.bytes
    }

    /// SDA and SCL as the chip was taken, high or not.
    pub fn found(&self) -> (bool, bool) {
        self.found
    }

    /// Free the bus again, as after the rail's settling.
    pub async fn recover(&mut self) {
        self.bus.recover().await;
    }

    /// SDA and SCL as they read now, high or not, both released.
    pub fn lines(&mut self) -> (bool, bool) {
        self.bus.sda.set_high();
        self.bus.scl.set_high();
        wait_us(HALF_US);
        (self.bus.sda.is_high(), self.bus.scl.is_high())
    }

    /// The lines read with the pins' pull-ups, pull-downs or neither,
    /// nothing driven; the bus is set back as it was.
    pub fn levels(&mut self, pull: Pull) -> (bool, bool) {
        let b = &mut self.bus;
        b.sda.set_as_input(pull);
        b.scl.set_as_input(pull);
        // 13 kΩ on a few hundred pF settles in a few µs.
        wait_us(50);
        let read = (b.sda.is_high(), b.scl.is_high());
        for pin in [&mut b.sda, &mut b.scl] {
            pin.set_high();
            pin.set_as_input_output(Pull::Up, OutputDrive::Standard0Disconnect1);
        }
        read
    }

    /// Control_status_1 to Years, in one read, which holds the time
    /// counters still (datasheet, §8.5).
    pub async fn registers(&mut self) -> Result<Registers, Error> {
        let mut r = [0; REGISTERS];
        self.bus.read(CONTROL_STATUS_1, &mut r).await?;
        Ok(Registers(r))
    }

    /// VL_seconds alone, the poll's read.
    pub async fn vl_seconds(&mut self) -> Result<u8, Error> {
        let mut s = [0];
        self.bus.read(VL_SECONDS, &mut s).await?;
        Ok(s[0])
    }

    /// Write Control_status_1, Control_status_2 and the time in one access
    /// ([`START`]): VL and STOP cleared and the count started (§8.4.1.1).
    pub async fn set(&mut self) -> Result<(), Error> {
        self.bus.write(CONTROL_STATUS_1, &START).await
    }

    /// CLKOUT off.
    pub async fn clkout_off(&mut self) -> Result<(), Error> {
        self.bus.write(CLKOUT_CONTROL, &[CLKOUT_OFF]).await
    }

    /// Poll the seconds until they change, at most `limit_us` on `now`,
    /// each read after the last; then read every register. The console's
    /// probe's, for edges a second apart; a search reads far less
    /// ([`ClockChip::edge`]).
    pub async fn poll(&mut self, now: impl Fn() -> u64, limit_us: u64) -> Result<Polled, Error> {
        let begun = now();
        let mut last = (begun, self.vl_seconds().await?);
        let mut reads = 1;
        loop {
            let new_us = now();
            let s = self.vl_seconds().await?;
            let end_us = now();
            reads += 1;
            if bark_fw_logic::clock_chip::seconds(s) != bark_fw_logic::clock_chip::seconds(last.1) {
                return Ok(Polled {
                    old_us: last.0,
                    old: last.1,
                    new_us,
                    end_us,
                    polled: s,
                    registers: self.registers().await?,
                    again: self.registers().await?,
                    reads,
                });
            }
            if new_us - begun > limit_us {
                return Err(Error::NoEdge);
            }
            last = (new_us, s);
        }
    }

    /// The next edge on `now` found with few reads, the seldom part a read
    /// once a `step_us` ([`Search`]), sleeping between as it tells.
    pub async fn edge(&mut self, now: impl Fn() -> u64, step_us: u64) -> Result<Found, Error> {
        let (mut search, mut next) = Search::new(step_us);
        let mut last = None;
        let mut read = None;
        let mut new_bytes = 0;
        loop {
            next = match next {
                Next::Read { at_us } => {
                    // Again until `at_us` on `now`, which the embassy
                    // clock's timer need not count at the same rate.
                    while let Some(us) = at_us.checked_sub(now()).filter(|&us| us > 0) {
                        Timer::after_micros(us).await;
                    }
                    let start_us = now();
                    let vl_seconds = self.vl_seconds().await?;
                    let r = Read {
                        start_us,
                        end_us: now(),
                        vl_seconds,
                    };
                    last = Some((last.map_or(r, |(_, new)| new), r));
                    new_bytes = self.bus.bytes;
                    search.read(r)
                }
                Next::Registers => {
                    let registers = self.registers().await?;
                    let again = self.registers().await?;
                    read = Some(registers);
                    search.registers(&registers, &again, now())
                }
                Next::Found(edge) => {
                    let ((old, new), registers) = last.zip(read).expect("found by reads");
                    return Ok(Found {
                        counted: Counted {
                            edge,
                            bytes: new_bytes,
                        },
                        old_us: old.start_us,
                        new_us: new.start_us,
                        end_us: new.end_us,
                        registers,
                        seldom: search.seldom,
                        close: search.close,
                    });
                }
                Next::Failed(Failed::NoEdge) => return Err(Error::NoEdge),
                Next::Failed(Failed::Refused) => return Err(Error::NoTime),
            };
        }
    }
}
