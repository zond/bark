//! The board's external SPI NOR flash, a Zetta ZD25WQ16B
//! (`docs/external-flash-2026-11-06.md`), as the loader and the firmware
//! drive it: SPI mode 0 in software ([`BitBang`]) and the few commands
//! they need ([`Chip`]).
//!
//! The chip sleeps in deep power-down between uses, 0.5 µA against 12 µA
//! in standby (datasheet Table 4-2, IDPD and ISB); a program or an erase
//! keeps it awake until it ends, since the chip ignores deep power-down
//! while it writes.
//!
//! A chip that stops answering, its supply dipped or a joint open, drives
//! nothing on DO, which then reads as its pull leaves it: zeros on the
//! board. Zeros pass for data, and for a status of "not busy", so that
//! programs and erases would seem to end at once. A dip shorter than a
//! read leaves the chip answering again by its end, the bytes between
//! lost. So the driver sets the chip's write enable latch before every
//! read and finds it still set after, which only a chip powered
//! throughout can show ([`ReadNorFlash::read`]); asks the chip its identity
//! after a program or an erase, which a chip silent then fails; and reads
//! back what it programs, as an identity shows only that the chip answers
//! now: one that reset during the operation answers too. A chip that was
//! not there throughout fails a read and the read back of a program, and
//! never passes its silence off as bytes or as a write done.
//!
//! Software, not an SPIM, drives the pins: every input stays at a rail
//! between uses, which deep power-down's current needs; loader and firmware
//! share no peripheral or interrupt; and the loop's few megahertz are close
//! to SPIM0-2's 8 MHz (nRF52840 Product Specification, SPIM), while SPIM3's
//! 32 MHz comes with an erratum on its transmit buffer.

use core::convert::Infallible;

use embedded_hal::delay::DelayNs;
use embedded_hal::digital::{InputPin, OutputPin};
use embedded_storage::nor_flash::{
    ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};

/// Bytes on the chip, 16 Mbit (datasheet, "Features").
pub const CAPACITY: u32 = 2 * 1024 * 1024;

/// The erase unit, a sector (datasheet, "Sector Erase (SE)").
pub const SECTOR: u32 = 4096;

/// A Page Program writes within one page of this many bytes, wrapping
/// at its end (datasheet, "Page Program (PP)").
pub const PROGRAM_PAGE: u32 = 256;

/// What Read Identification answers: manufacturer, memory type and
/// density (datasheet, "Table ID Definitions").
pub const JEDEC_ID: [u8; 3] = [0xBA, 0x60, 0x15];

// Commands (datasheet, "Commands listing").
const WRITE_ENABLE: u8 = 0x06;
const WRITE_DISABLE: u8 = 0x04;
pub(crate) const READ_STATUS: u8 = 0x05;
pub(crate) const READ: u8 = 0x03;
pub(crate) const PAGE_PROGRAM: u8 = 0x02;
pub(crate) const SECTOR_ERASE: u8 = 0x20;
const READ_ID: u8 = 0x9F;
const DEEP_POWER_DOWN: u8 = 0xB9;
const RELEASE: u8 = 0xAB;

/// The status register's write-in-progress bit (datasheet, "Status
/// Register").
const WIP: u8 = 0x01;
/// The status register's write enable latch: set by Write Enable, cleared
/// at power-up, by Write Disable and as a write ends, and by nothing a
/// read does (datasheet, "Status Register", "Write Disable (WRDI)").
pub const WEL: u8 = 0x02;

/// The switched rail that feeds the chip, from its enable to the chip's
/// supply: no source gives the ramp, so 10 ms, far beyond a load switch's
/// typical sub-millisecond one, once per boot
/// (`docs/external-flash-2026-11-06.md`, "The supply"). The radio waits it
/// too.
pub const RAIL_SETTLE_US: u32 = 10_000;

/// From the supply's minimum to the first command, tVSL (datasheet 4.5,
/// "Operation Conditions").
const VSL_US: u32 = 70;
/// From Release's CS# rising to the next command, tRES1 (Table 4-3).
const RES1_US: u32 = 8;
/// From Deep Power-down's CS# rising to the chip down, tDP (Table 4-3).
const DP_US: u32 = 3;

/// A Page Program's time, typical and maximum, tPP (Table 4-3).
pub const PROGRAM_TYP_US: u32 = 1_300;
/// See [`PROGRAM_TYP_US`].
pub const PROGRAM_MAX_US: u32 = 3_000;
/// A Sector Erase's time, typical and maximum, tSE (Table 4-3).
pub const ERASE_TYP_US: u32 = 10_000;
/// See [`ERASE_TYP_US`].
pub const ERASE_MAX_US: u32 = 12_000;

/// How many times [`Chip::find`] asks the chip for its ID before it takes
/// the chip to be absent. A chip whose supply stayed up through a reset of
/// the processor may be finishing a program or an erase begun before it,
/// which it lets no command interrupt and during which it gives no ID: a
/// second try, [`ERASE_MAX_US`] later, finds it idle, and comes when the
/// rail has had more than twice its [`RAIL_SETTLE_US`]. The software bus has no
/// check, so a third, as long after, keeps one misread from passing for a
/// dead chip: two wrong answers from a chip that must be idle are a chip
/// that does not answer. The tries cost 24 ms more only on a board whose
/// chip does not answer.
pub const TRIES: u32 = 3;

/// How often a write in progress is polled: a twenty-sixth of a page
/// program, so the wait overshoots its end by at most 4 %.
pub const POLL_US: u32 = PROGRAM_TYP_US / 26;

/// A byte over the software bus, rounded up: 1 024 reads of 256 bytes
/// took 2 088 ms on two boards, 7.8 µs a byte with each read's command
/// (roadmap, Phase 2, "The external flash's bus").
pub const BYTE_US: u32 = 8;

/// A [`ReadNorFlash::read`] of `len` bytes, or [`Chip::programmed`]'s
/// check of as many: Release and tRES1, Write Enable, the command and its
/// address, the bytes, Read Status Register and its answer, Write
/// Disable, Deep Power-down and tDP.
pub const fn read_us(len: usize) -> u32 {
    (len as u32 + 10) * BYTE_US + RES1_US + DP_US
}

/// A [`Chip::start_program`] of `len` bytes: Release and tRES1, Write
/// Enable, the command and its address, the bytes.
pub const fn program_us(len: usize) -> u32 {
    (len as u32 + 6) * BYTE_US + RES1_US
}

/// A [`Chip::finish`] of an operation [`Chip::done`] saw end: Release and
/// tRES1, Read Identification and its answer, Deep Power-down and tDP.
pub const FINISH_US: u32 = 6 * BYTE_US + RES1_US + DP_US;

/// The most bytes a user moves over the bus at once where other work
/// waits on the processor: a read of them, or the check of a program of
/// them, takes 219 µs, a program's start 184 µs, within the firmware's
/// bound on a stretch of work
/// (`bark-fw/README.md`, "Work beside the radio"). A page programmed in
/// parts is the same bytes programmed: a Page Program sets only the bytes
/// it is sent (datasheet, "Page Program (PP)").
pub const CHUNK: usize = 16;

/// One SPI device: its select line, a byte exchanged, and a clock to
/// wait by.
pub trait Bus {
    /// CS# low: a command starts.
    fn select(&mut self);
    /// CS# high: the command ends, and the chip acts on it.
    fn deselect(&mut self);
    /// Send `out`, most significant bit first, and return the byte the
    /// chip sent in the same eight clocks.
    fn transfer(&mut self, out: u8) -> u8;
    /// Wait at least `us` microseconds.
    fn delay_us(&mut self, us: u32);
}

/// SPI mode 0 on four pins (datasheet, "SPI Modes"): the chip takes DI
/// on the clock's rising edge and moves DO on its falling one, so DI is
/// set and DO read while the clock is low and high.
pub struct BitBang<Cs, Clk, Di, Do, D> {
    /// CS#, idle high.
    pub cs: Cs,
    /// CLK, idle low.
    pub clk: Clk,
    /// The chip's DI.
    pub di: Di,
    /// The chip's DO.
    pub dout: Do,
    /// The clock to wait by.
    pub delay: D,
}

impl<Cs, Clk, Di, Do, D> Bus for BitBang<Cs, Clk, Di, Do, D>
where
    Cs: OutputPin<Error = Infallible>,
    Clk: OutputPin<Error = Infallible>,
    Di: OutputPin<Error = Infallible>,
    Do: InputPin<Error = Infallible>,
    D: DelayNs,
{
    fn select(&mut self) {
        let Ok(()) = self.cs.set_low();
    }

    fn deselect(&mut self) {
        let Ok(()) = self.cs.set_high();
    }

    #[inline(always)]
    fn transfer(&mut self, out: u8) -> u8 {
        let mut back = 0;
        for bit in (0..8).rev() {
            let Ok(()) = match out >> bit & 1 {
                1 => self.di.set_high(),
                _ => self.di.set_low(),
            };
            let Ok(()) = self.clk.set_high();
            let Ok(high) = self.dout.is_high();
            back = back << 1 | u8::from(high);
            let Ok(()) = self.clk.set_low();
        }
        back
    }

    fn delay_us(&mut self, us: u32) {
        self.delay.delay_us(us);
    }
}

/// Why the chip failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Read Identification answered this, not [`JEDEC_ID`]: no chip, an
    /// unpowered one, or another.
    Absent([u8; 3]),
    /// Bytes programmed read back other than they were sent: the chip did
    /// not write them, as when its supply dipped while it wrote.
    NotWritten,
    /// The status after a read, this, did not show the write enable latch
    /// set before the read and nothing in progress: the chip lost its
    /// supply during the read, or did not answer, and the bytes read are
    /// not all its own.
    Unpowered(u8),
    /// A program or an erase still in progress past its maximum time.
    Timeout,
    /// Past the chip's end, or a program across a page's end.
    OutOfBounds,
    /// An erase not on whole sectors.
    NotAligned,
}

impl NorFlashError for Error {
    fn kind(&self) -> NorFlashErrorKind {
        match self {
            Error::OutOfBounds => NorFlashErrorKind::OutOfBounds,
            Error::NotAligned => NorFlashErrorKind::NotAligned,
            _ => NorFlashErrorKind::Other,
        }
    }
}

/// The chip on its bus: asleep between uses, or awake while a program
/// or an erase runs.
pub struct Chip<B: Bus> {
    bus: B,
    /// The maximum time of the program or erase in progress.
    busy_max_us: Option<u32>,
}

impl<B: Bus> Chip<B> {
    /// The chip on `bus`, its CS# already high. Call [`Chip::init`] before
    /// anything else.
    pub fn new(bus: B) -> Self {
        Chip {
            bus,
            busy_max_us: None,
        }
    }

    /// Check that the chip is there and put it in deep power-down; its
    /// status register, whose block-protect bits make it ignore programs
    /// and erases. Call once its supply has been up for [`RAIL_SETTLE_US`].
    /// After a reset of the processor alone the chip may still be in deep
    /// power-down; Release wakes it from that or standby.
    pub fn init(&mut self) -> Result<u8, Error> {
        self.bus.delay_us(VSL_US);
        self.wake();
        let found = self.answers();
        let status = self.status();
        self.sleep();
        found.map(|()| status)
    }

    /// [`Chip::init`], tried [`TRIES`] times, [`ERASE_MAX_US`] apart, as a
    /// chip that does answer may miss one: the answer of the last try.
    pub fn find(&mut self) -> Result<u8, Error> {
        let mut found = self.init();
        for _ in 1..TRIES {
            if found.is_ok() {
                break;
            }
            self.bus.delay_us(ERASE_MAX_US);
            found = self.init();
        }
        found
    }

    /// Start programming `data` at `address`, within one page of
    /// [`PROGRAM_PAGE`] bytes, erased since it was last programmed. The
    /// chip stays awake until [`Chip::done`] or [`Chip::finish`] sees the
    /// program end.
    pub fn start_program(&mut self, address: u32, data: &[u8]) -> Result<(), Error> {
        let len = data.len() as u32;
        if address % PROGRAM_PAGE + len > PROGRAM_PAGE || address + len > CAPACITY {
            return Err(Error::OutOfBounds);
        }
        if data.is_empty() {
            return Ok(());
        }
        self.ready()?;
        self.command(&[WRITE_ENABLE], &[], &mut []);
        self.command(&addressed(PAGE_PROGRAM, address), data, &mut []);
        self.busy_max_us = Some(PROGRAM_MAX_US);
        Ok(())
    }

    /// Start erasing the sector at `address`; as [`Chip::start_program`].
    pub fn start_erase(&mut self, address: u32) -> Result<(), Error> {
        if !address.is_multiple_of(SECTOR) {
            return Err(Error::NotAligned);
        }
        if address >= CAPACITY {
            return Err(Error::OutOfBounds);
        }
        self.ready()?;
        self.command(&[WRITE_ENABLE], &[], &mut []);
        self.command(&addressed(SECTOR_ERASE, address), &[], &mut []);
        self.busy_max_us = Some(ERASE_MAX_US);
        Ok(())
    }

    /// Whether the last program or erase has ended, without waiting; once
    /// it has, the chip sleeps. Whoever started it learns from
    /// [`Chip::finish`] whether it ended well: a chip that stopped
    /// answering reads as not busy, and this does not ask it more.
    pub fn done(&mut self) -> bool {
        if self.busy_max_us.is_none() {
            return true;
        }
        if self.status() & WIP != 0 {
            return false;
        }
        self.busy_max_us = None;
        self.sleep();
        true
    }

    /// Set the write enable latch and read the status, the chip left awake
    /// in standby: the first half of a bench's measurement of whether the
    /// chip meets a power-up, [`Chip::latched`] the second. Nothing is
    /// written meanwhile unless a program or an erase is sent.
    pub fn latch(&mut self) -> Result<u8, Error> {
        self.ready()?;
        self.command(&[WRITE_ENABLE], &[], &mut []);
        Ok(self.status())
    }

    /// After [`Chip::latch`]: Release, which wakes a chip that came up in
    /// standby as well, the status, whose latch only a power-up has
    /// cleared since ([`WEL`]), Write Disable, and what Read Identification
    /// answers; then the chip sleeps.
    pub fn latched(&mut self) -> (u8, [u8; 3]) {
        self.wake();
        let status = self.status();
        self.command(&[WRITE_DISABLE], &[], &mut []);
        let mut id = [0u8; 3];
        self.command(&[READ_ID], &[], &mut id);
        self.sleep();
        (status, id)
    }

    /// The bus, the chip let go.
    pub fn into_bus(self) -> B {
        self.bus
    }

    /// Wait `us` microseconds by the bus's clock, a program or erase
    /// running on meanwhile.
    pub fn pause_us(&mut self, us: u32) {
        self.bus.delay_us(us);
    }

    /// Wait for the last program or erase to end, then ask the chip its
    /// identity and put it to sleep, so that a chip silent now, whose
    /// status reads as not busy, fails. Asked even when [`Chip::done`] saw
    /// the end, or another user's wait took it. An answer shows only that
    /// the chip is there now, not that the operation ran to its end: a
    /// chip that reset during it answers too. What a program wrote is
    /// known from its read back ([`Chip::programmed`]).
    pub fn finish(&mut self) -> Result<(), Error> {
        let ended = self.ready();
        let answered = self.answers();
        self.sleep();
        ended.and(answered)
    }

    /// Check a program of `data` at `address` that [`Chip::start_program`]
    /// began, once it has ended: every bit `data` clears reads clear, as a
    /// Page Program leaves it whatever the bytes held, read from a chip
    /// powered throughout. Its time is a [`read_us`] of `data`.
    pub fn programmed(&mut self, address: u32, data: &[u8]) -> Result<(), Error> {
        self.read_back(address, data, |back, sent| back & !sent == 0)
    }

    /// Read `data.len()` bytes back from `address` after the program that
    /// wrote them has ended, and whether each `took` from the byte sent.
    fn read_back(
        &mut self,
        address: u32,
        data: &[u8],
        took: impl Fn(u8, u8) -> bool,
    ) -> Result<(), Error> {
        let mut sent = data.iter();
        let mut all = true;
        self.held(address, data.len(), |back| {
            all &= sent.next().is_some_and(|&s| took(back, s));
        })?;
        match all {
            true => Ok(()),
            false => Err(Error::NotWritten),
        }
    }

    /// Read `len` bytes from `address` into `each`, from a chip powered
    /// throughout: Write Enable before the read, and after it the status,
    /// whose latch only a power-up clears of all the chip could have met
    /// (`WEL`); then Write Disable, so that no stray command finds the
    /// latch set. A chip that does not answer gives the status DO's pull
    /// leaves: zeros, the latch clear, or ones, a write in progress; so the
    /// identity, which a chip back by then would answer, adds nothing.
    fn held(&mut self, address: u32, len: usize, each: impl FnMut(u8)) -> Result<(), Error> {
        let mut each = each;
        if address as usize + len > CAPACITY as usize {
            return Err(Error::OutOfBounds);
        }
        self.ready()?;
        self.command(&[WRITE_ENABLE], &[], &mut []);
        self.bus.select();
        for b in addressed(READ, address) {
            self.bus.transfer(b);
        }
        for _ in 0..len {
            each(self.bus.transfer(0));
        }
        self.bus.deselect();
        let status = self.status();
        self.command(&[WRITE_DISABLE], &[], &mut []);
        self.sleep();
        match status & (WEL | WIP) == WEL {
            true => Ok(()),
            false => Err(Error::Unpowered(status)),
        }
    }

    /// Ask the awake chip its identity: one that stopped answering gives
    /// what DO's pull leaves, never [`JEDEC_ID`].
    fn answers(&mut self) -> Result<(), Error> {
        let mut id = [0u8; 3];
        self.command(&[READ_ID], &[], &mut id);
        match id == JEDEC_ID {
            true => Ok(()),
            false => Err(Error::Absent(id)),
        }
    }

    /// The chip awake for a command: woken, or, if a program or an erase
    /// keeps it awake, once that has ended.
    fn ready(&mut self) -> Result<(), Error> {
        match self.busy_max_us {
            None => {
                self.wake();
                Ok(())
            }
            Some(_) => self.wait(),
        }
    }

    /// Poll the program or erase in progress until it ends, or its
    /// maximum time has passed. The polls' own time is not counted, so
    /// the wait is never shorter than that maximum.
    fn wait(&mut self) -> Result<(), Error> {
        let max = self.busy_max_us.take().unwrap_or(0);
        let mut waited = 0;
        while self.status() & WIP != 0 {
            if waited >= max {
                return Err(Error::Timeout);
            }
            self.bus.delay_us(POLL_US);
            waited += POLL_US;
        }
        Ok(())
    }

    fn status(&mut self) -> u8 {
        let mut s = [0u8];
        self.command(&[READ_STATUS], &[], &mut s);
        s[0]
    }

    fn wake(&mut self) {
        self.command(&[RELEASE], &[], &mut []);
        self.bus.delay_us(RES1_US);
    }

    fn sleep(&mut self) {
        self.command(&[DEEP_POWER_DOWN], &[], &mut []);
        self.bus.delay_us(DP_US);
    }

    /// One command: `head`, then `out` sent, then `back` read.
    fn command(&mut self, head: &[u8], out: &[u8], back: &mut [u8]) {
        self.bus.select();
        for &b in head.iter().chain(out) {
            self.bus.transfer(b);
        }
        for b in back {
            *b = self.bus.transfer(0);
        }
        self.bus.deselect();
    }
}

/// A command with a 24-bit address, most significant byte first.
fn addressed(command: u8, address: u32) -> [u8; 4] {
    let [_, a2, a1, a0] = address.to_be_bytes();
    [command, a2, a1, a0]
}

impl<B: Bus> ErrorType for Chip<B> {
    type Error = Error;
}

impl<B: Bus> ReadNorFlash for Chip<B> {
    const READ_SIZE: usize = 1;

    /// On an error `bytes` hold whatever the bus gave, not the chip's.
    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Error> {
        let mut into = bytes.iter_mut();
        let len = into.len();
        self.held(offset, len, |b| {
            if let Some(x) = into.next() {
                *x = b;
            }
        })
    }

    fn capacity(&self) -> usize {
        CAPACITY as usize
    }
}

impl<B: Bus> NorFlash for Chip<B> {
    // A Page Program sets any bytes of a page.
    const WRITE_SIZE: usize = 1;
    const ERASE_SIZE: usize = SECTOR as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Error> {
        if !from.is_multiple_of(SECTOR) || !to.is_multiple_of(SECTOR) {
            return Err(Error::NotAligned);
        }
        if from > to || to > CAPACITY {
            return Err(Error::OutOfBounds);
        }
        for sector in (from..to).step_by(SECTOR as usize) {
            self.start_erase(sector)?;
        }
        self.finish()
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Error> {
        if offset as usize + bytes.len() > CAPACITY as usize {
            return Err(Error::OutOfBounds);
        }
        let mut at = offset;
        let mut rest = bytes;
        while !rest.is_empty() {
            let n = rest.len().min((PROGRAM_PAGE - at % PROGRAM_PAGE) as usize);
            self.start_program(at, &rest[..n])?;
            at += n as u32;
            rest = &rest[n..];
        }
        // Bytes written are erased first (`NorFlash`), so each must read
        // back as sent: which also fails an erase the chip did not finish.
        self.read_back(offset, bytes, |back, sent| back == sent)
    }
}

#[cfg(test)]
pub(crate) mod fake;

#[cfg(test)]
mod tests;
