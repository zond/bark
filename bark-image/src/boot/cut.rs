//! A bench loader's reset in the middle of a swap (`BARK_LOADER_BENCH`):
//! once in each swap and each swap back it stops the copy at a moment
//! drawn evenly over the time the flashes spend erasing and writing, as a
//! power cut would, and resets the chip. The next boot goes on from there.
//! Or, built to drop the external flash's rail instead ([`Stop`]), it
//! takes the chip's supply away once in each phase, at a moment drawn
//! evenly over the time the chip's bus is busy, inside whatever command
//! falls there, until the reset or for a drawn while, and goes on: the
//! driver must fail what the chip did not do, and the loader then resets
//! as on any flash error.
//!
//! A reset cannot land inside an internal flash operation: the CPU halts
//! while the NVMC erases or writes (nRF52840 Product Specification, NVMC).
//! So the operation the moment falls in is done in part: an erase as a
//! partial erase that long, which leaves the page's bits undefined (same
//! section); a write as the words written by then. The external chip is
//! left running its operation, and the reset drops its rail
//! (`docs/external-flash-2026-11-06.md`, "The supply"). Reads take no
//! time: a cut during one is as between two operations.
//!
//! The moment is written to the record before the first copy, and a boot
//! that finds it there draws none, so a phase is stopped at most once.
//!
//! Or the moment is chosen ([`choose`]) as an operation's index, counted as
//! the host test's power cuts count them (`boot/tests.rs`,
//! `cut_everywhere`), and that operation is done half way.

use core::cell::Cell;

use embedded_storage::nor_flash::{
    ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};

use super::{
    part, prepare_with, progress_done, state, state_word, Boot, FlashError, Shared, ERASED,
};
use crate::ext_flash::{self, Bus, Chip, ERASE_TYP_US, PROGRAM_PAGE, PROGRAM_TYP_US};
use crate::layout::{ACTIVE, PAGE, RECORD, STATE};
use crate::record::{CUTS_AT, CUTS_LEN};
use embassy_boot::State;

/// An erase of a page of the internal flash, tERASEPAGE (nRF52840 Product
/// Specification, NVMC); a partial erase is timed against it.
pub const INTERNAL_ERASE_US: u32 = 85_000;

/// A word written to the internal flash, tWRITE (same section).
pub const INTERNAL_WORD_US: u32 = 41;

/// The internal flash's word.
const WORD: u32 = 4;

/// The pages each slot holds; the swap copies every one, whatever the
/// image's length.
const PAGES: u32 = ACTIVE.len / PAGE;

/// Which half of an update the copy is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The staged image in, the running one out to the external flash.
    Swap,
    /// Back again, as the new image did not confirm itself.
    Back,
}

impl Phase {
    fn index(self) -> u32 {
        match self {
            Phase::Swap => 0,
            Phase::Back => 1,
        }
    }
}

/// Which flash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The nRF52840's.
    Internal,
    /// The external chip.
    External,
}

/// What a flash was doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Erasing a page or sector.
    Erase,
    /// Writing.
    Write,
    /// Reading, which only a dropped rail stops in.
    Read,
}

/// How a bench loader stops a phase at its moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// It does the operation in part, as a power cut would leave it, and
    /// resets the chip.
    Reset,
    /// It drops the external flash's rail and goes on, the rail down until
    /// the reset that follows.
    Rail,
    /// It drops the rail for one of [`RAIL_OFF_MS`], then raises it and
    /// goes on.
    RailWhile,
}

/// How long a bench loader's rail stays down when it comes back in the
/// boot, in milliseconds: from about three times the least time below
/// 1 V that the datasheet says ensures the chip's power-up, tPWD of
/// 300 µs (ZD25WQ16B datasheet, "Power Up/Down and Voltage Drop"), to ten
/// times the rise the driver allows the rail
/// ([`ext_flash::RAIL_SETTLE_US`]). No
/// source gives the rail's fall, so how deep each drop takes the chip's
/// supply is not known: the lengths span it.
pub const RAIL_OFF_MS: [u32; 5] = [1, 3, 10, 30, 100];

impl Stop {
    /// The kind a loader that drops the rail takes from a boot's draw, and
    /// how long the rail stays down for [`Stop::RailWhile`]: each of
    /// [`RAIL_OFF_MS`] and until the reset alike likely. The low bits
    /// choose, which move the moment drawn from the high ones by less than
    /// a microsecond.
    pub const fn drawn(draw: u32) -> (Stop, u32) {
        match (draw % (RAIL_OFF_MS.len() as u32 + 1)) as usize {
            0 => (Stop::Rail, 0),
            n => (Stop::RailWhile, RAIL_OFF_MS[n - 1]),
        }
    }

    /// As the record's moment word holds it, in bits 29 and 30.
    const fn bits(self) -> u32 {
        match self {
            Stop::Reset => 0,
            Stop::Rail => 1 << 29,
            Stop::RailWhile => 3 << 29,
        }
    }

    const fn of(word: u32) -> Stop {
        match (word >> 29) & 3 {
            0 => Stop::Reset,
            1 => Stop::Rail,
            _ => Stop::RailWhile,
        }
    }
}

/// The time `op` takes on `side` over `len` bytes from `from`. External
/// times are typical (ZD25WQ16B datasheet, Table 4-3), as the wait for the
/// cut must stay inside the chip's own time.
pub const fn cost(side: Side, op: Op, from: u32, len: u32) -> u32 {
    match (side, op) {
        (Side::Internal, Op::Erase) => len / PAGE * INTERNAL_ERASE_US,
        (Side::Internal, Op::Write) => len / WORD * INTERNAL_WORD_US,
        (Side::External, Op::Erase) => len / PAGE * ERASE_TYP_US,
        (Side::External, Op::Write) => programs(from, len) * PROGRAM_TYP_US,
        (_, Op::Read) => 0,
    }
}

/// The page programs a write of `len` bytes from `from` takes.
const fn programs(from: u32, len: u32) -> u32 {
    match len {
        0 => 0,
        _ => (from + len - 1) / PROGRAM_PAGE - from / PROGRAM_PAGE + 1,
    }
}

/// The erases, a page each, and the writes a phase makes at the boot that
/// starts it: the swap's record word, then six a page (each copy an erase,
/// a write and a progress word); the swap back's six a page, then the
/// invalid mark, the state page's erase and its word.
pub const fn operations(phase: Phase) -> u32 {
    match phase {
        Phase::Swap => 1 + 6 * PAGES,
        Phase::Back => 6 * PAGES + 3,
    }
}

/// The time a whole phase spends erasing and writing, in the order of
/// embassy-boot 0.7.0's `prepare_boot` ("SWAPPING", "REVERTING").
pub const fn phase_us(phase: Phase) -> u32 {
    let word = cost(Side::Internal, Op::Write, 0, WORD);
    let out = cost(Side::External, Op::Erase, 0, PAGE) + cost(Side::External, Op::Write, 0, PAGE);
    let into = cost(Side::Internal, Op::Erase, 0, PAGE) + cost(Side::Internal, Op::Write, 0, PAGE);
    let copy = PAGES * (out + into + 2 * word);
    match phase {
        Phase::Swap => copy,
        Phase::Back => copy + 2 * word + cost(Side::Internal, Op::Erase, 0, STATE.len),
    }
}

/// The moment, in microseconds of a phase's `total`, that a draw of 32
/// random bits picks, evenly to within one draw.
pub fn moment(draw: u32, total: u32) -> u32 {
    ((u64::from(draw) * u64::from(total)) >> 32) as u32
}

/// The bytes the driver sends to copy a page of a phase, the swap or the
/// swap back alike, but for its status reads, whose number goes with the
/// chip's speed: the sector's erase, woken, Write Enable and the command,
/// then its ID and Deep Power-down; the sector's page programs, woken
/// once, each Write Enable, the command and the page; the sector read
/// back, and read again from the chip for the copy in, each Write
/// Enable, the command, the bytes, Write Disable and Deep Power-down,
/// woken for the second.
const RAIL_PAGE_BYTES: u32 = (1 + 1 + 4 + 4 + 1)
    + (1 + PAGE / PROGRAM_PAGE * (1 + 4 + PROGRAM_PAGE))
    + (1 + 4 + PAGE + 1 + 1)
    + (1 + 1 + 4 + PAGE + 1 + 1);

/// A phase's time as a dropped rail counts it ([`Railed`]): every byte
/// on the bus but a status read's, and each program or erase for its
/// typical time, whatever the chip takes. It does not hang on the chip's
/// speed, so that a moment drawn over it falls in every phase.
pub const RAIL_PHASE_US: u32 = PAGES
    * (RAIL_PAGE_BYTES * ext_flash::BYTE_US + ERASE_TYP_US + PAGE / PROGRAM_PAGE * PROGRAM_TYP_US);

/// A record word with this bit holds a chosen moment, an operation's
/// index, in its other bits; without it, a drawn moment in microseconds,
/// which never reaches it. Bits 29 and 30 say how the phase is stopped
/// ([`Stop`]).
pub const CHOSEN: u32 = 1 << 31;

/// The bits of a record word below those that say how a phase is stopped.
const MOMENT: u32 = (1 << 29) - 1;

const _: () = assert!(
    phase_us(Phase::Swap) < MOMENT
        && phase_us(Phase::Back) < MOMENT
        && RAIL_PHASE_US < MOMENT
        && operations(Phase::Back) < MOMENT
);

/// When in a phase the copy is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// Drawn: microseconds of erasing and writing.
    Us(u32),
    /// Chosen: the index of an operation (`operations`).
    Op(u32),
}

impl Moment {
    fn encode(self, stop: Stop) -> u32 {
        stop.bits()
            | match self {
                Moment::Us(us) => us,
                Moment::Op(n) => CHOSEN | n,
            }
    }

    fn decode(w: u32) -> Moment {
        match w & CHOSEN {
            0 => Moment::Us(w & MOMENT),
            _ => Moment::Op(w & MOMENT),
        }
    }
}

/// Where a copy was stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fell {
    /// On which flash.
    pub side: Side,
    /// In an erase or a write.
    pub op: Op,
    /// The page, or sector, by its number on that flash.
    pub page: u32,
    /// How far into the operation, in thousandths of its time, for a
    /// reset; for a dropped rail, how many milliseconds it stayed down, 0
    /// until the reset.
    pub permille: u32,
}

impl Fell {
    /// As the record holds it: the page in the low 16 bits, the
    /// thousandths or milliseconds in the next 10, bit 30 for an erase,
    /// bit 29 for a read and bit 31 for the external flash. Never all ones,
    /// an erased word.
    fn encode(self) -> u32 {
        (self.page & 0xffff)
            | self.permille << 16
            | match self.op {
                Op::Write => 0,
                Op::Read => 1 << 29,
                Op::Erase => 1 << 30,
            }
            | u32::from(self.side == Side::External) << 31
    }

    fn decode(w: u32) -> Option<Fell> {
        (w != ERASED).then_some(Fell {
            side: match w >> 31 {
                1 => Side::External,
                _ => Side::Internal,
            },
            op: match (w >> 29) & 3 {
                2 => Op::Erase,
                1 => Op::Read,
                _ => Op::Write,
            },
            page: w & 0xffff,
            permille: (w >> 16) & 0x3ff,
        })
    }
}

/// One boot's cut: what the loader drew, and, once the copy has come to
/// it, where it fell.
pub struct Plan {
    draw: u32,
    stop: Stop,
    /// How long a dropped rail stays down, 0 until the reset.
    off_ms: u32,
    /// The phase and the moment, while the copy has yet to reach it.
    armed: Cell<Option<(Phase, Moment)>>,
    /// Erasing and writing so far in this boot: microseconds for a drawn
    /// moment, operations for a chosen one.
    elapsed: Cell<u32>,
    fell: Cell<Option<(Phase, Fell)>>,
}

impl Plan {
    /// A plan from 32 random bits, fresh at every boot.
    pub const fn new(draw: u32) -> Plan {
        Plan::stopping(draw, (Stop::Reset, 0))
    }

    /// A plan that drops the external flash's rail, from 32 random bits,
    /// fresh at every boot; how long, the draw says too ([`Stop::drawn`]).
    pub const fn rail(draw: u32) -> Plan {
        Plan::stopping(draw, Stop::drawn(draw))
    }

    const fn stopping(draw: u32, (stop, off_ms): (Stop, u32)) -> Plan {
        Plan {
            draw,
            stop,
            off_ms,
            armed: Cell::new(None),
            elapsed: Cell::new(0),
            fell: Cell::new(None),
        }
    }

    /// Where the copy was stopped in this boot, if it was.
    pub fn fell(&self) -> Option<(Phase, Fell)> {
        self.fell.get()
    }

    /// How the phase is stopped.
    pub fn stop(&self) -> Stop {
        self.stop
    }

    /// How long a dropped rail stays down, µs; 0 until the reset.
    pub fn off_us(&self) -> u32 {
        self.off_ms * 1000
    }

    /// Account for `us` of the external flash's bus, as a loader that
    /// drops the rail counts it; whether the moment falls in them, which
    /// is then noted as falling in `doing`, an operation on that page of
    /// the chip.
    pub fn bus(&self, us: u32, doing: (Op, u32)) -> bool {
        let Some((phase, Moment::Us(at))) = self.armed.get() else {
            return false;
        };
        let spent = self.elapsed.get() + us;
        self.elapsed.set(spent);
        if spent < at {
            return false;
        }
        self.armed.set(None);
        let (op, page) = doing;
        self.fell.set(Some((
            phase,
            Fell {
                side: Side::External,
                op,
                page,
                permille: self.off_ms,
            },
        )));
        true
    }

    /// Account for `op` over `len` bytes from `from`; the time into it
    /// the cut falls at, if it falls in it.
    fn step(&self, side: Side, op: Op, from: u32, len: u32) -> Option<u32> {
        let (phase, at) = self.armed.get()?;
        let spent = self.elapsed.get();
        let takes = cost(side, op, from, len);
        let into = match at {
            Moment::Us(at) if at >= spent + takes => {
                self.elapsed.set(spent + takes);
                return None;
            }
            Moment::Us(at) => at - spent,
            Moment::Op(n) if n > spent => {
                self.elapsed.set(spent + 1);
                return None;
            }
            Moment::Op(_) => takes / 2,
        };
        self.armed.set(None);
        let permille = (u64::from(into) * 1000 / u64::from(takes)) as u32;
        let page = from / PAGE;
        self.fell.set(Some((
            phase,
            Fell {
                side,
                op,
                page,
                permille,
            },
        )));
        Some(into)
    }
}

/// How a flash does part of an operation, as far as a power cut `us`
/// into it would leave it.
pub trait Partial<F: NorFlash> {
    /// Erase the page or sector at `from`, stopped `us` into it.
    fn erase(&mut self, flash: &mut F, from: u32, us: u32) -> Result<(), F::Error>;
    /// Write `bytes` at `offset`, stopped `us` into it.
    fn write(&mut self, flash: &mut F, offset: u32, bytes: &[u8], us: u32) -> Result<(), F::Error>;
}

/// The bytes of a write of `len` from `offset` that are whole `us` into
/// it, on `side`, and the time into the next piece.
pub fn written_by(side: Side, offset: u32, len: u32, us: u32) -> (u32, u32) {
    match side {
        Side::Internal => ((us / INTERNAL_WORD_US * WORD).min(len), 0),
        Side::External => {
            let whole = us / PROGRAM_TYP_US;
            let end = match whole {
                0 => offset,
                n => (offset / PROGRAM_PAGE + n) * PROGRAM_PAGE,
            };
            ((end - offset).min(len), us % PROGRAM_TYP_US)
        }
    }
}

/// The external chip's part of an operation: the program or erase in
/// progress started and left running for its share of the time.
pub struct ExternalPartial;

impl<B: Bus> Partial<Chip<B>> for ExternalPartial {
    fn erase(
        &mut self,
        chip: &mut Chip<B>,
        from: u32,
        us: u32,
    ) -> Result<(), crate::ext_flash::Error> {
        chip.start_erase(from)?;
        chip.pause_us(us);
        Ok(())
    }

    fn write(
        &mut self,
        chip: &mut Chip<B>,
        offset: u32,
        bytes: &[u8],
        us: u32,
    ) -> Result<(), crate::ext_flash::Error> {
        let (done, rest) = written_by(Side::External, offset, bytes.len() as u32, us);
        chip.write(offset, &bytes[..done as usize])?;
        let at = offset + done;
        if (done as usize) < bytes.len() {
            let piece = (PROGRAM_PAGE - at % PROGRAM_PAGE).min(bytes.len() as u32 - done);
            chip.start_program(at, &bytes[done as usize..(done + piece) as usize])?;
            chip.pause_us(rest);
        }
        Ok(())
    }
}

/// A flash whose erases and writes count towards the plan's moment and
/// whose operation at that moment is done only in part.
pub struct Cutting<'p, F, P> {
    flash: F,
    partial: P,
    side: Side,
    plan: &'p Plan,
}

impl<'p, F, P> Cutting<'p, F, P> {
    /// `flash`, which is the `side` flash, under `plan`.
    pub fn new(flash: F, partial: P, side: Side, plan: &'p Plan) -> Self {
        Cutting {
            flash,
            partial,
            side,
            plan,
        }
    }

    /// The flash, back.
    pub fn into_inner(self) -> F {
        self.flash
    }
}

/// A flash's error, or the cut.
#[derive(Debug)]
pub enum CutError<E> {
    /// The flash failed.
    Flash(E),
    /// The copy stopped here, as a power cut would stop it.
    Cut,
}

impl<E: NorFlashError> NorFlashError for CutError<E> {
    fn kind(&self) -> NorFlashErrorKind {
        match self {
            CutError::Flash(e) => e.kind(),
            CutError::Cut => NorFlashErrorKind::Other,
        }
    }
}

impl<F: ErrorType, P> ErrorType for Cutting<'_, F, P> {
    type Error = CutError<F::Error>;
}

impl<F: ReadNorFlash, P> ReadNorFlash for Cutting<'_, F, P> {
    const READ_SIZE: usize = F::READ_SIZE;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.flash.read(offset, bytes).map_err(CutError::Flash)
    }

    fn capacity(&self) -> usize {
        self.flash.capacity()
    }
}

impl<F: NorFlash, P: Partial<F>> NorFlash for Cutting<'_, F, P> {
    const WRITE_SIZE: usize = F::WRITE_SIZE;
    const ERASE_SIZE: usize = F::ERASE_SIZE;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        // A page at a time, as the flashes time it.
        for page in (from..to).step_by(PAGE as usize) {
            let end = (page + PAGE).min(to);
            match self.plan.step(self.side, Op::Erase, page, end - page) {
                None => self.flash.erase(page, end).map_err(CutError::Flash)?,
                Some(us) => {
                    self.partial
                        .erase(&mut self.flash, page, us)
                        .map_err(CutError::Flash)?;
                    return Err(CutError::Cut);
                }
            }
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        match self
            .plan
            .step(self.side, Op::Write, offset, bytes.len() as u32)
        {
            None => self.flash.write(offset, bytes).map_err(CutError::Flash),
            Some(us) => {
                self.partial
                    .write(&mut self.flash, offset, bytes, us)
                    .map_err(CutError::Flash)?;
                Err(CutError::Cut)
            }
        }
    }
}

/// The external flash's supply as a loader that drops it holds it: its
/// rail, and the pins that would feed the chip through its protection
/// diodes while the rail is down.
pub trait Supply<B> {
    /// The rail down, and every pin the processor drives to the chip low:
    /// those, CS#, CLK and DI.
    fn off(&mut self, bus: &mut B);
    /// The rail up again and settled, WP# and HOLD# back; CS# as the
    /// bus then puts it.
    fn on(&mut self, bus: &mut B);
}

/// What DO reads with nothing driving it: low, through the board's
/// pull-down (`bark_board::flash`).
const DO_PULLED: u8 = 0;

/// The external flash's bus, which drops the chip's rail at the plan's
/// moment ([`Plan::bus`]), between two bytes of whatever command it falls
/// in, and every pin to the chip low with it, so that none feeds the
/// chip through its protection diodes.
///
/// For a while ([`Plan::off_us`]), the driver waits as a supply dip
/// would hold it, the rail comes up again, CS# goes back high if no
/// command was under way, and the driver goes on with the bus as it is:
/// a chip whose supply fell comes up ignoring the command it was in, and
/// one whose supply held up goes on with it, as across a real dip. Until
/// the reset, the driver goes on with nothing clocked, as a chip would
/// that drives nothing: each byte takes its time and reads as DO's
/// pull-down leaves it.
pub struct Railed<'p, B, S> {
    bus: B,
    supply: S,
    plan: &'p Plan,
    /// The rail down until the reset.
    down: bool,
    /// Within a command: CS# low.
    selected: bool,
    /// The command under way reads the status.
    status: bool,
    /// What is left uncounted of the typical time of the program or erase
    /// last started.
    writing: u32,
    /// The command under way, its first four bytes, and how many came.
    command: [u8; 4],
    taken: usize,
    /// The last read, program or erase begun, and the chip's page.
    doing: (Op, u32),
}

impl<'p, B: Bus, S: Supply<B>> Railed<'p, B, S> {
    /// `bus`, its chip fed by `supply`, under `plan`.
    pub fn new(bus: B, supply: S, plan: &'p Plan) -> Self {
        Railed {
            bus,
            supply,
            plan,
            down: false,
            selected: false,
            status: false,
            writing: 0,
            command: [0; 4],
            taken: 0,
            doing: (Op::Read, 0),
        }
    }

    /// The bus, its supply as left.
    pub fn into_inner(self) -> (B, S) {
        (self.bus, self.supply)
    }

    fn off(&mut self) {
        self.supply.off(&mut self.bus);
    }

    /// Count `us` of the bus, and drop the rail if the moment falls in
    /// them.
    fn spent(&mut self, us: u32) {
        if self.down || !self.plan.bus(us, self.doing) {
            return;
        }
        self.off();
        match self.plan.stop {
            Stop::RailWhile => {
                self.bus.delay_us(self.plan.off_us());
                self.supply.on(&mut self.bus);
                if !self.selected {
                    self.bus.deselect();
                }
            }
            Stop::Rail | Stop::Reset => self.down = true,
        }
    }
}

impl<B: Bus, S: Supply<B>> Bus for Railed<'_, B, S> {
    fn select(&mut self) {
        self.taken = 0;
        self.selected = true;
        if !self.down {
            self.bus.select();
        }
    }

    fn deselect(&mut self) {
        self.selected = false;
        if !self.down {
            self.bus.deselect();
        }
        if self.taken == self.command.len() {
            self.writing = match self.command[0] {
                ext_flash::PAGE_PROGRAM => PROGRAM_TYP_US,
                ext_flash::SECTOR_ERASE => ERASE_TYP_US,
                _ => self.writing,
            };
        }
    }

    fn transfer(&mut self, out: u8) -> u8 {
        if self.taken == 0 {
            self.status = out == ext_flash::READ_STATUS;
            // Any other command comes once the write has ended: the rest of
            // its typical time counts now.
            if !self.status && self.writing > 0 {
                let rest = core::mem::take(&mut self.writing);
                self.spent(rest);
            }
        }
        if self.taken < self.command.len() {
            self.command[self.taken] = out;
            self.taken += 1;
            if self.taken == self.command.len() {
                let [op, a2, a1, a0] = self.command;
                let page = u32::from_be_bytes([0, a2, a1, a0]) / PAGE;
                match op {
                    ext_flash::READ => self.doing = (Op::Read, page),
                    ext_flash::PAGE_PROGRAM => self.doing = (Op::Write, page),
                    ext_flash::SECTOR_ERASE => self.doing = (Op::Erase, page),
                    _ => {}
                }
            }
        }
        let back = match self.down {
            true => {
                self.bus.delay_us(ext_flash::BYTE_US);
                DO_PULLED
            }
            false => self.bus.transfer(out),
        };
        if !self.status {
            self.spent(ext_flash::BYTE_US);
        }
        back
    }

    /// Only a wait for a program or an erase counts, up to its typical
    /// time.
    fn delay_us(&mut self, us: u32) {
        self.bus.delay_us(us);
        let part = us.min(self.writing);
        self.writing -= part;
        self.spent(part);
    }
}

/// The phase a boot with a swap asked for is in, read as embassy-boot
/// reads its state page: the state word, the invalid mark, then a progress
/// word for each copy of the swap and each of the swap back. `None`
/// without a swap.
pub fn phase<F: NorFlash>(internal: &Shared<F>) -> Result<Option<Phase>, FlashError> {
    if state(internal)? != State::Swap {
        return Ok(None);
    }
    if state_word(internal, 1)? != ERASED {
        return Ok(Some(Phase::Back));
    }
    Ok(Some(match progress_done(internal, 2 * PAGES - 1)? {
        false => Phase::Swap,
        true => Phase::Back,
    }))
}

/// Whether nothing of `phase` has been done yet, so that this boot's
/// count of operations is the phase's from its start.
fn at_start<F: NorFlash>(internal: &Shared<F>, phase: Phase) -> Result<bool, FlashError> {
    Ok(match phase {
        Phase::Swap => !super::was_checked(internal)? && !progress_done(internal, 0)?,
        Phase::Back => state_word(internal, 1)? == ERASED && !progress_done(internal, 2 * PAGES)?,
    })
}

fn read_word<F: NorFlash>(internal: &Shared<F>, at: u32) -> Result<u32, FlashError> {
    let mut b = [0u8; 4];
    part(internal, RECORD)
        .read(at, &mut b)
        .map_err(super::flash_error)?;
    Ok(u32::from_le_bytes(b))
}

fn write_word<F: NorFlash>(internal: &Shared<F>, at: u32, w: u32) -> Result<(), FlashError> {
    part(internal, RECORD)
        .write(at, &w.to_le_bytes())
        .map_err(super::flash_error)
}

/// Where the record keeps `phase`'s moment; its fall is the word after.
fn at_of(phase: Phase) -> u32 {
    CUTS_AT + 8 * phase.index()
}

// Both phases' words lie within the record's room for them.
const _: () = assert!(8 * 2 == CUTS_LEN);

/// Draw the phase's moment, if no earlier boot did and none was chosen,
/// note it, and arm the plan.
fn arm<F: NorFlash>(internal: &Shared<F>, plan: &Plan) -> Result<(), FlashError> {
    let Some(phase) = phase(internal)? else {
        return Ok(());
    };
    if read_word(internal, at_of(phase))? != ERASED {
        return Ok(());
    }
    let total = match plan.stop {
        Stop::Reset => phase_us(phase),
        Stop::Rail | Stop::RailWhile => RAIL_PHASE_US,
    };
    let at = Moment::Us(moment(plan.draw, total));
    write_word(internal, at_of(phase), at.encode(plan.stop))?;
    plan.elapsed.set(0);
    plan.armed.set(Some((phase, at)));
    Ok(())
}

/// Arm the plan with the phase's chosen moment, if one is chosen, it has
/// not fallen yet, and this boot starts the phase.
fn arm_chosen<F: NorFlash>(internal: &Shared<F>, plan: &Plan) -> Result<(), FlashError> {
    let Some(phase) = phase(internal)? else {
        return Ok(());
    };
    let word = read_word(internal, at_of(phase))?;
    // Only a reset stops in a chosen operation: a dropped rail is timed by
    // the bus, not counted in operations.
    if plan.stop != Stop::Reset
        || word == ERASED
        || word & CHOSEN == 0
        || read_word(internal, at_of(phase) + 4)? != ERASED
    {
        return Ok(());
    }
    if at_start(internal, phase)? {
        plan.elapsed.set(0);
        plan.armed.set(Some((phase, Moment::decode(word))));
    }
    Ok(())
}

/// Why a moment was not chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChooseError {
    /// No swap is asked for, or it has begun.
    NoSwap,
    /// The phase's moment is already in the record.
    Chosen,
    /// Past the phase's last operation, `operations`.
    Beyond(u32),
    /// The flash failed.
    Flash(FlashError),
}

impl From<FlashError> for ChooseError {
    fn from(e: FlashError) -> Self {
        ChooseError::Flash(e)
    }
}

/// Choose where a bench loader stops `phase` of the swap asked for: at
/// operation `op` (`operations`), or nowhere with `None`. Written once the
/// swap is asked for, as the staging's finish erases the record.
pub fn choose<F: NorFlash>(
    internal: &Shared<F>,
    phase: Phase,
    op: Option<u32>,
) -> Result<(), ChooseError> {
    if self::phase(internal)? != Some(Phase::Swap) || !at_start(internal, Phase::Swap)? {
        return Err(ChooseError::NoSwap);
    }
    let last = operations(phase);
    let op = match op {
        // The index after the last, which the copy never reaches.
        None => last,
        Some(n) if n < last => n,
        Some(_) => return Err(ChooseError::Beyond(last)),
    };
    if read_word(internal, at_of(phase))? != ERASED {
        return Err(ChooseError::Chosen);
    }
    write_word(internal, at_of(phase), Moment::Op(op).encode(Stop::Reset))?;
    Ok(())
}

/// [`super::prepare`] on flashes under `plan`. A cut is noted in the
/// record and returned as an error, on which the loader resets as on any
/// flash error.
pub fn prepare_cut<I, PI, E, PE>(
    internal: &Shared<Cutting<'_, I, PI>>,
    external: Option<&Shared<Cutting<'_, E, PE>>>,
    page: &mut [u8; PAGE as usize],
    plan: &Plan,
) -> Result<Boot, FlashError>
where
    I: NorFlash,
    PI: Partial<I>,
    E: NorFlash,
    PE: Partial<E>,
{
    // A chosen moment counts from the boot's first operation, the
    // record's word among them, as the host test counts.
    arm_chosen(internal, plan)?;
    let boot = prepare_with(
        internal,
        external,
        page,
        |i| arm(i, plan),
        || plan.fell().is_some(),
    );
    plan.armed.set(None);
    match plan.fell() {
        Some((phase, fell)) => {
            write_word(internal, at_of(phase) + 4, fell.encode())?;
            Err(FlashError(NorFlashErrorKind::Other))
        }
        None => boot,
    }
}

/// [`super::prepare`] on the external flash whose bus drops its rail
/// under `plan` (`Plan::bus`). Where the rail dropped is noted in the
/// record; the boot then returns what the swap made of the silent chip,
/// a flash error on which the loader resets, or the swap whole if the
/// chip went on or came back in time.
pub fn prepare_railed<I: NorFlash, E: NorFlash>(
    internal: &Shared<I>,
    external: Option<&Shared<E>>,
    page: &mut [u8; PAGE as usize],
    plan: &Plan,
) -> Result<Boot, FlashError> {
    // A rail dropped is a chip silent, not a power cut.
    let boot = prepare_with(internal, external, page, |i| arm(i, plan), || false);
    plan.armed.set(None);
    if let Some((phase, fell)) = plan.fell() {
        write_word(internal, at_of(phase) + 4, fell.encode())?;
    }
    boot
}

/// What the record says of a phase's cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// Which phase.
    pub phase: Phase,
    /// How it was stopped.
    pub stop: Stop,
    /// The moment, drawn or chosen.
    pub at: Moment,
    /// Where the copy was stopped; `None` if it never came to the moment,
    /// as when the phase began at an earlier boot.
    pub fell: Option<Fell>,
}

/// The cuts the record notes, for the swap and the swap back; both
/// `None` from a loader built without the bench.
pub fn recorded<F: NorFlash>(internal: &Shared<F>) -> Result<[Option<Recorded>; 2], FlashError> {
    let mut out = [None; 2];
    for (slot, phase) in out.iter_mut().zip([Phase::Swap, Phase::Back]) {
        let at = read_word(internal, at_of(phase))?;
        if at != ERASED {
            let fell = Fell::decode(read_word(internal, at_of(phase) + 4)?);
            *slot = Some(Recorded {
                phase,
                stop: Stop::of(at),
                at: Moment::decode(at),
                fell,
            });
        }
    }
    Ok(out)
}

impl core::fmt::Display for Recorded {
    /// As the firmware logs it, and `bark-fw/scripts/swapbench.py` and
    /// `cutbench.py` read it.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let phase = match self.phase {
            Phase::Swap => "swap",
            Phase::Back => "swap back",
        };
        let stop = match self.stop {
            Stop::Reset => "reset",
            Stop::Rail => "rail off until the reset",
            Stop::RailWhile => "rail off for a while",
        };
        match self.at {
            Moment::Us(us) => write!(f, "bench {stop} in the {phase} at {us} us: ")?,
            Moment::Op(n) => write!(f, "bench {stop} in the {phase} at operation {n}: ")?,
        }
        let Some(fell) = self.fell else {
            return f.write_str("not reached");
        };
        let side = match fell.side {
            Side::Internal => "internal",
            Side::External => "external",
        };
        let op = match fell.op {
            Op::Erase => "erase",
            Op::Write => "write",
            Op::Read => "read",
        };
        write!(f, "{side} {op} of page {}", fell.page)?;
        match self.stop {
            // The bus does not know how far into its operation it is.
            Stop::Rail => Ok(()),
            Stop::RailWhile => write!(f, ", down {} ms", fell.permille),
            Stop::Reset => write!(
                f,
                ", {}.{} % through",
                fell.permille / 10,
                fell.permille % 10
            ),
        }
    }
}
