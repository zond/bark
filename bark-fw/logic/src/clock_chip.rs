//! The board's PCF8563 clock chip (U5) as its registers, and the mark the
//! console's probe keeps across a reset (`docs/clock-probe-2026-12-13.md`).
//! Register names, bits and sections are the PCF8563 datasheet's, Rev.
//! 11.1.

use core::fmt;

use crate::lfclk::CRYSTAL_BOUND_PPM;

/// The chip's 7-bit bus address: A2h to write, A3h to read (datasheet,
/// I2C-bus interface, slave address).
pub const ADDRESS: u8 = 0x51;

/// Control_status_1, the first register; Control_status_2 follows it,
/// then the seven time registers, VL_seconds to Years (datasheet,
/// register overview).
pub const CONTROL_STATUS_1: u8 = 0x00;

/// VL_seconds, the first time register.
pub const VL_SECONDS: u8 = 0x02;

/// Control_status_1 to Years, read in one transfer: the chip holds its
/// counters still while it is read, so the seven agree (§8.5).
pub const REGISTERS: usize = 9;

/// The bytes on the bus of a read of `n` registers in one transfer: the
/// address to write, the register, the address to read, and the `n`
/// (datasheet, I2C-bus interface, master reads after setting register
/// address).
pub const fn read_bytes(n: usize) -> u32 {
    3 + n as u32
}

/// The bytes of a read of the seconds alone, and of every register.
pub const SECONDS_BYTES: u32 = read_bytes(1);
pub const REGISTERS_BYTES: u32 = read_bytes(REGISTERS);

/// VL_seconds bit 7: the supply fell below Vlow since the time was last
/// written, and the time is not to be trusted (§8.4.1.1).
const VL: u8 = 0x80;

/// Control_status_1 bit 5, STOP: the clock does not count.
const STOP: u8 = 0x20;

/// Century_months bit 7, C: the years have passed 99 once.
const CENTURY: u8 = 0x80;

/// What `clock set` writes from Control_status_1 on: no test mode, the
/// clock running, the alarm's and timer's flags and interrupts off, VL
/// clear, and 2000-01-01 00:00:00, a Saturday (Weekdays 6).
pub const START: [u8; REGISTERS] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x06, 0x01, 0x00];

/// Control_status_1 to Years as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registers(pub [u8; REGISTERS]);

impl Registers {
    /// VL: the time is not to be trusted.
    pub fn vl(&self) -> bool {
        self.0[2] & VL != 0
    }

    /// STOP: the clock does not count.
    pub fn stopped(&self) -> bool {
        self.0[0] & STOP != 0
    }

    /// The time, or none if a register holds what no time does, or a year
    /// past 2099: the node sets the chip to 2000 when it finds it unset,
    /// so a set century bit says a reading is wrong, and the seconds since
    /// 2000 fit in a `u32` until 2136.
    pub fn time(&self) -> Option<Time> {
        let r = &self.0;
        if r[7] & CENTURY != 0 {
            return None;
        }
        let year = 2000 + u16::from(bcd(r[8])?);
        let t = Time {
            year,
            month: bcd(r[7] & 0x1F)?,
            day: bcd(r[5] & 0x3F)?,
            hour: bcd(r[4] & 0x3F)?,
            minute: bcd(r[3] & 0x7F)?,
            second: seconds(r[2])?,
        };
        let month_ok = (1..=12).contains(&t.month);
        let ok = month_ok
            && t.day >= 1
            && t.day <= days_in_month(t.year, t.month)
            && t.hour < 24
            && t.minute < 60
            && t.second < 60;
        ok.then_some(t)
    }
}

/// The seconds in VL_seconds, VL left out, or none if not BCD.
pub fn seconds(vl_seconds: u8) -> Option<u8> {
    bcd(vl_seconds & !VL)
}

fn bcd(b: u8) -> Option<u8> {
    let (hi, lo) = (b >> 4, b & 0x0F);
    (hi < 10 && lo < 10).then_some(hi * 10 + lo)
}

fn leap(year: u16) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The chip's time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Time {
    /// Seconds since 2000-01-01 00:00:00: the count the probe compares
    /// across a reset.
    pub fn since_2000(&self) -> u32 {
        let years: u32 = (2000..self.year)
            .map(|y| if leap(y) { 366 } else { 365 })
            .sum();
        let months: u32 = (1..self.month)
            .map(|m| u32::from(days_in_month(self.year, m)))
            .sum();
        let days = years + months + u32::from(self.day) - 1;
        ((days * 24 + u32::from(self.hour)) * 60 + u32::from(self.minute)) * 60
            + u32::from(self.second)
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// The widest spread of the chip's edges about one straight line through
/// them, µs, as two edges' combined: an edge lay up to 1.86 ms from the
/// line on board 9654, over the second half of 600 searches in 20 minutes
/// with the reads' advance taken out, so two up to 3.72 ms apart from it,
/// rounded up. Provisional, and the one place to set it, until boards are
/// measured cold and warm. Every limit of the search follows from it.
pub const W_US: u64 = 4_000;

/// A margin for temperature on the two crystals, ppm: 32.768 kHz tuning
/// forks fall by at most 0.04 ppm/°C² from a turnover of 20 to 30 °C
/// (NX2012SE datasheet, MU01260), 0.04 × (30 + 20)² = 100 ppm from one
/// near its turnover to one at −20 °C. The two share the board's
/// temperature, and the crystals' bounds may include it already.
/// Provisional, as [`W_US`].
const TEMPERATURE_PPM: u64 = 100;

/// How far each byte on the chip's bus may put its count ahead, µs: twice
/// the most measured, 9.9 µs a byte in reads of the seconds on board 9654
/// (`docs/clock-reads-2026-12-15.md`), where the advance went with the
/// bytes of a transfer, whatever its kind. Provisional until more boards
/// are measured.
pub const ADVANCE_US: u64 = 20;

/// A read of the seconds alone, µs: 511 to 512 µs over the 1 196 edges of
/// board 3112 with the processor held (`tests/data/clock-3112-edges.txt`),
/// rounded up. A read that yields between its bytes is longer by what else
/// runs.
pub const READ_US: u64 = 520;

/// A read of every register, µs: twelve bytes on the bus against the
/// seconds' four, three times [`READ_US`].
pub const REGISTERS_US: u64 = 3 * READ_US;

/// The chip's crystal's tolerance, ppm: the datasheet states none, as the
/// chip's frequency is that of the crystal and the load the board puts on
/// it, beside the chip's own spread, ±5 ppm on average (§14.1). So it is
/// taken to the node's crystal's bound, [`CRYSTAL_BOUND_PPM`], as another
/// 32.768 kHz crystal on the same board. Measured: board 9654's chip,
/// left alone for 3.7 h, counted 13 208 s as an NTP-kept host did, to
/// whole seconds, some 100 ppm (2026-12-15;
/// `docs/clock-probe-2026-12-13.md`, the corrections at its end).
const CHIP_CRYSTAL_PPM: u64 = CRYSTAL_BOUND_PPM as u64;

/// `R`, the most a second of the chip may differ from a second of the
/// node's clock, ppm, µs a second: each crystal's tolerance and
/// [`TEMPERATURE_PPM`], 600 ppm. On the RC oscillator the node's clock
/// may stray further, but no edge found on it is kept (`bark-fw`,
/// `clock_chip.rs`). A chip past it costs a search its edge, never an
/// edge misplaced ([`Search`]).
pub const R_PPM: u64 = CRYSTAL_BOUND_PPM as u64 + CHIP_CRYSTAL_PPM + TEMPERATURE_PPM;

/// The least and the most from one edge to the next, µs on the node's
/// clock, before the reads' advance: a second at [`R_PPM`] either way,
/// and [`W_US`] either way, as edges that spread over at most `W` about a
/// straight line are as far apart as the line says, give or take `W`.
pub const SECOND_LEAST_US: u64 = 1_000_000 - R_PPM - W_US;

/// The longest second, written out for the simulator, which pins it
/// (`bark-sim`, `install.rs`); the assertion holds it to its derivation.
pub const SECOND_MOST_US: u64 = 1_004_600;
const _: () = assert!(SECOND_MOST_US == 1_000_000 + R_PPM + W_US);

/// The step at which the search's share of the error is least, µs. The
/// two edges' windows add a step and a read to it, and the advance of the
/// reads of the boot's search, each of four bytes at [`ADVANCE_US`], one
/// a step through the longest second, about `4 B × 1 s / step`: least
/// where the two are about equal, at `√(4 B × 1 s)`, 9.0 ms.
const STEP_LEAST_US: u64 = (SECONDS_BYTES as u64 * ADVANCE_US * SECOND_MOST_US).isqrt();

/// The step of a search, µs: [`STEP_LEAST_US`] rounded up to the
/// hundredth of a second, 10 ms, where the sum is within 1 % of its least.
pub const STEP_US: u64 = STEP_LEAST_US.div_ceil(10_000) * 10_000;
const _: () = assert!(STEP_US == 10_000);

/// The most reads of the seconds in a search with `step_us`, more than 0:
/// the first, and then one a step until one starts after the edge, which
/// comes within [`SECOND_MOST_US`] of any instant: a read starts no
/// earlier than its step, and an edge due during a read is held until it
/// ends (PCF8563 datasheet §8.5), so the next read sees it.
pub const fn reads_most(step_us: u64) -> u32 {
    (SECOND_MOST_US.div_ceil(step_us) + 1) as u32
}

/// The longest search with `step_us`, µs, its reads on time: its last
/// read begun and ended, and the registers read twice.
pub const fn search_us(step_us: u64) -> u64 {
    (reads_most(step_us) as u64 - 1) * step_us + READ_US + 2 * REGISTERS_US
}

/// A search with [`STEP_US`], µs: the most the reset waits for a search
/// running at the taking.
pub const SEARCH_US: u64 = search_us(STEP_US);
const _: () = assert!(reads_most(STEP_US) == 102 && SEARCH_US == 1_013_640);

/// An edge of the chip's seconds: its count `c`, seconds since 2000, at
/// `at_us` on the node's clock, the middle of the window the edge lies
/// in, and `half_us`, half that window rounded up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub c: u32,
    pub at_us: u64,
    pub half_us: u32,
}

impl Edge {
    /// The edge between the start of the last read of the seconds that saw
    /// the old second, `old`, at `old_us`, and the end of the first that saw
    /// the new, `new`, at `new_end_us`, if the new is the old's next, and
    /// `registers`, read twice alike after that read, hold a time whose
    /// seconds are that read's new second, and VL is clear: a pause between
    /// the reads would otherwise put `c` a second off, and a bit read wrong
    /// anywhere a time away a minute or more. A pause of whole minutes the
    /// seconds cannot show: the search bounds it ([`Search::registers`]).
    pub fn found(
        (old_us, old): (u64, u8),
        (new_end_us, new): (u64, u8),
        registers: &Registers,
        again: &Registers,
    ) -> Option<Edge> {
        let t = registers.time()?;
        let (old, new) = (seconds(old)?, seconds(new)?);
        let next = new == (old + 1) % 60;
        if !next || registers != again || registers.vl() || t.second != new || new_end_us < old_us {
            return None;
        }
        let window = new_end_us - old_us;
        Some(Edge {
            c: t.since_2000(),
            at_us: old_us + window / 2,
            half_us: u32::try_from(window.div_ceil(2)).ok()?,
        })
    }
}

/// An edge, and the bytes the chip's bus had carried by the end of the
/// read that saw its new second, on the bus's own count from 0 at this
/// boot (`bark_parts::clock_chip`). Each byte may have put the chip's count
/// ahead by [`ADVANCE_US`], so those between two edges are added to the
/// error of the time between them. The chip holds an increment due during
/// a read until the read ends (PCF8563 datasheet §8.5), so the new read
/// lies wholly after its edge; it is the old read, the last of the old
/// second, that may straddle it, and its bytes after the edge are not on
/// the later side's count. Each edge's new read, the same four bytes,
/// counts on both sides, which covers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counted {
    pub edge: Edge,
    pub bytes: u32,
}

impl Counted {
    /// The bytes from `c1`'s new read to this edge's, for `c2`:
    /// [`AFTER_C1`], and this boot's up to the end of its new read.
    pub fn after_c1(&self) -> u32 {
        AFTER_C1.saturating_add(self.bytes)
    }
}

/// The bytes from `c1`'s new read until the reset, that read counted: it
/// and the search's two reads of the registers after it, with which every
/// search ends. Nothing else reads the chip after it: one search runs at a
/// time, its edge replacing an earlier `c1`; the taking waits for a running
/// one and has none while it runs ([`C1Search`]); and the reset follows
/// the taking.
pub const AFTER_C1: u32 = SECONDS_BYTES + 2 * REGISTERS_BYTES;

/// A read of the seconds: its start and end on the node's clock, µs, and
/// VL_seconds as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Read {
    pub start_us: u64,
    pub end_us: u64,
    pub vl_seconds: u8,
}

/// What a [`Search`] asks of its driver next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Read the seconds, not before `at_us` on the node's clock, and give
    /// the read to [`Search::read`].
    Read {
        at_us: u64,
    },
    /// Read every register twice, and give both to [`Search::registers`].
    Registers,
    Found(Edge),
    /// No edge, and why.
    Failed(Failed),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// The seconds did not change within the longest second.
    NoEdge,
    /// The edge failed [`Edge::found`]'s checks, or the registers' reads
    /// ended too late.
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Reading,
    Registers { old: Read, new: Read },
    Done,
}

/// The search for an edge (`docs/node.md`, "The board's clock chip"), as
/// decisions on what was read and when; the driver reads and sleeps as
/// told. It reads the seconds once a step, on a schedule from the first
/// read, until they change, or a read starts more than the longest second
/// after the first; then the registers, twice.
///
/// The schedule says only when to read. The edge is placed by the last
/// read that saw the old second and the first that saw the new, from the
/// start of the one to the end of the other, and checked by
/// [`Edge::found`]; so a read that other tasks hold late widens the window
/// it states, but never makes the edge wrong. The search reads at most
/// [`reads_most`] times, its time bounded by the schedule,
/// [`search_us`] on time, and stretched by as much as other tasks hold
/// the reads. The bytes are counted ([`Counted`]), so the error needs no
/// bound on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    step_us: u64,
    part: Part,
    /// The start of the first read, which the schedule runs from.
    first_us: u64,
    /// The last read, to compare the next with.
    last: Option<Read>,
    /// The reads of the seconds.
    pub reads: u32,
    /// The bytes on the bus, the registers' reads included.
    pub bytes: u32,
}

impl Search {
    /// A search that reads once a `step_us`, more than 0, and what it asks
    /// first: a read at once.
    pub fn new(step_us: u64) -> (Search, Next) {
        let s = Search {
            step_us,
            part: Part::Reading,
            first_us: 0,
            last: None,
            reads: 0,
            bytes: 0,
        };
        (s, Next::Read { at_us: 0 })
    }

    /// The read asked for, made.
    pub fn read(&mut self, r: Read) -> Next {
        if self.part != Part::Reading {
            return Next::Failed(Failed::NoEdge);
        }
        self.bytes += SECONDS_BYTES;
        self.reads += 1;
        if self.reads == 1 {
            self.first_us = r.start_us;
        }
        if let Some(old) = self
            .last
            .filter(|l| seconds(l.vl_seconds) != seconds(r.vl_seconds))
        {
            self.part = Part::Registers { old, new: r };
            return Next::Registers;
        }
        if self.reads >= reads_most(self.step_us) {
            self.part = Part::Done;
            return Next::Failed(Failed::NoEdge);
        }
        self.last = Some(r);
        // On a schedule from the first read, so that each read starts no
        // earlier than its step, whatever came late.
        Next::Read {
            at_us: self.first_us + u64::from(self.reads) * self.step_us,
        }
    }

    /// The registers asked for, read twice, the second ending at `end_us`.
    /// A pause after the new read shorter than a minute shows in their
    /// seconds; a longer one only on the clock, so the reads must end
    /// before the next edge can come: the shortest second after the old
    /// read's start, less the advance of the bytes since the edge, the old
    /// read's, which may straddle it, the new read's and the registers'.
    pub fn registers(&mut self, registers: &Registers, again: &Registers, end_us: u64) -> Next {
        let Part::Registers { old, new } = self.part else {
            return Next::Failed(Failed::NoEdge);
        };
        self.bytes += 2 * REGISTERS_BYTES;
        self.part = Part::Done;
        let next_us = (old.start_us + SECOND_LEAST_US)
            .saturating_sub(u64::from(SECONDS_BYTES + AFTER_C1) * ADVANCE_US);
        let found = Edge::found(
            (old.start_us, old.vl_seconds),
            (new.end_us, new.vl_seconds),
            registers,
            again,
        )
        .filter(|_| end_us < next_us);
        match found {
            Some(e) => Next::Found(e),
            None => Next::Failed(Failed::Refused),
        }
    }
}

/// The RC oscillator's tolerance, ppm: ±2 % before calibration (nRF52840
/// Product Specification, LFRC, fTOL,LFRC).
pub const RC_TOLERANCE_PPM: u64 = 20_000;

/// The new boot's clock's own error, µs, after `ms` on the RC oscillator:
/// a clock a running watchdog held on it runs on it while the crystal
/// starts (`bark_image::lfclk::probe`, at most `START_MS`), at up to
/// [`RC_TOLERANCE_PPM`]; one that stood still or ran on the crystal has
/// none.
pub fn rc_held_us(ms: u32) -> u64 {
    (u64::from(ms) * 1_000 * RC_TOLERANCE_PPM).div_ceil(1_000_000)
}

/// Whether an ask of the core about the reboot, `step`, that went in
/// begins a search for `c1`: a close after none or after an open, not
/// another ask of the same close, whose edge the search begun has.
pub fn searches_for_c1(step: bark_proto::Reboot, last: Option<bark_proto::Reboot>) -> bool {
    use bark_proto::Reboot::Closing;
    step == Closing && last != Some(Closing)
}

/// The search for `c1` across the closes of a run. One search runs at a
/// time: a close asked while one runs takes its edge; a close after an
/// open searches again, as an older `c1` lengthens `H` and with it `e`,
/// by [`R_PPM`] a second, and past about 170 s before the taking leaves
/// the slots' allowance. The taking waits for a running search, so that
/// the reset never cuts a transfer: a cut access costs the chip up to a
/// second (PCF8563 datasheet §9.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct C1Search {
    searching: bool,
    c1: Option<Edge>,
}

impl C1Search {
    pub const NEW: C1Search = C1Search {
        searching: false,
        c1: None,
    };

    /// A close was asked: whether a search begins.
    pub fn closing(&mut self) -> bool {
        let begins = !self.searching;
        self.searching = true;
        begins
    }

    /// The search ended, with `c1` or none.
    pub fn ended(&mut self, c1: Option<Edge>) {
        self.searching = false;
        self.c1 = c1;
    }

    /// At the taking: `c1`, or `None` while a search runs, which the taking
    /// waits for.
    pub fn taken(&self) -> Option<Option<Edge>> {
        (!self.searching).then_some(self.c1)
    }
}

/// What the node keeps of the chip at the taking, in the tables' header:
/// the edge `c1`, `t1_us` its instant less the taking's, and half its
/// window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    pub c1: u32,
    pub t1_us: i32,
    pub h1_us: u16,
}

/// Bytes [`Taken`] takes in the tables' header (`bark_node::tables`).
pub const TAKEN_LEN: usize = 10;

impl Taken {
    /// The edge `c1`, the taking at `taken_us` on the node's clock; none
    /// where the edge lies more than an `i32` of µs from the taking, or its
    /// half-window is wider than a `u16` of µs.
    pub fn new(c1: Edge, taken_us: u64) -> Option<Taken> {
        let t1 = i64::try_from(c1.at_us).ok()? - i64::try_from(taken_us).ok()?;
        Some(Taken {
            c1: c1.c,
            t1_us: i32::try_from(t1).ok()?,
            h1_us: u16::try_from(c1.half_us).ok()?,
        })
    }

    /// Big-endian, as the header's other fields.
    pub fn encode(&self) -> [u8; TAKEN_LEN] {
        let mut b = [0; TAKEN_LEN];
        b[0..4].copy_from_slice(&self.c1.to_be_bytes());
        b[4..8].copy_from_slice(&self.t1_us.to_be_bytes());
        b[8..10].copy_from_slice(&self.h1_us.to_be_bytes());
        b
    }

    /// What `b` holds; none where `c1` is all ones, as when nothing was
    /// taken: no count up to 2099 is ([`Registers::time`]).
    pub fn decode(b: &[u8; TAKEN_LEN]) -> Option<Taken> {
        let c1 = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        (c1 != u32::MAX).then_some(Taken {
            c1,
            t1_us: i32::from_be_bytes([b[4], b[5], b[6], b[7]]),
            h1_us: u16::from_be_bytes([b[8], b[9]]),
        })
    }

    /// The time from the taking to the start of the new boot's clock, as
    /// its two ends in µs, from the edge `c2` found on that clock, whose
    /// own error at `c2` is `clock_us` ([`rc_held_us`]): with
    /// `H = c2 − c1` in seconds, `m = H + t1 − t2` and
    /// `e = W + a + h1 + h2 + R × H` and that error, `a` the `bytes`
    /// between `c1` and `c2` each [`ADVANCE_US`]; the shorter end `m − e`,
    /// at least 0, and the longer `m + e`. None where `c2` is before `c1`,
    /// or the longer end is below 0, which only a wrong reading gives.
    pub fn away(&self, c2: Edge, clock_us: u64, bytes: u32) -> Option<(u64, u64)> {
        // In i64 µs: `H` below 3.2e9 s (a count to 2099), so `H` s below
        // 3.2e15 µs and `R × H` below 2e12 µs; the rest below 1e11.
        let h = i64::from(c2.c.checked_sub(self.c1)?);
        let m = h * 1_000_000 + i64::from(self.t1_us) - i64::try_from(c2.at_us).ok()?;
        let a = u64::from(bytes) * ADVANCE_US;
        let fixed = W_US + a + u64::from(self.h1_us) + u64::from(c2.half_us) + clock_us;
        let e = i64::try_from(fixed).ok()? + h * R_PPM as i64;
        let longer = m.checked_add(e)?;
        if longer < 0 {
            return None;
        }
        Some(((m - e).max(0) as u64, longer as u64))
    }
}

/// An edge of the chip's seconds kept across a reset: its count `c1`
/// (seconds since 2000), the node's clock at it `e1` (µs, its low 32
/// bits), and `left`, µs from it to the old boot's last instant, the
/// reset asked for or the hang begun; 0 when no reset was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub c1: u32,
    pub e1: u32,
    pub left: u32,
}

/// Words a mark takes: a tag, its three values and a check.
pub const MARK_WORDS: usize = 5;

/// "CLK1": these words are a mark.
const MARK_TAG: u32 = 0x434C_4B31;

/// What the kept words hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// No mark: none was stored, or the RAM was lost.
    None,
    /// A mark whose check fails: overwritten in part.
    Spoiled,
    Mark(Mark),
}

impl Mark {
    fn check(&self) -> u32 {
        MARK_TAG.rotate_left(7)
            ^ self.c1.rotate_left(1)
            ^ self.e1.rotate_left(13)
            ^ self.left.rotate_left(23)
    }

    /// The words that keep it.
    pub fn words(&self) -> [u32; MARK_WORDS] {
        [MARK_TAG, self.c1, self.e1, self.left, self.check()]
    }

    /// What `w` holds.
    pub fn read(w: &[u32; MARK_WORDS]) -> Kept {
        if w[0] != MARK_TAG {
            return Kept::None;
        }
        let m = Mark {
            c1: w[1],
            e1: w[2],
            left: w[3],
        };
        match w[4] == m.check() {
            true => Kept::Mark(m),
            false => Kept::Spoiled,
        }
    }

    /// µs from the old boot's last instant to the start of the new boot's
    /// clock, given the edge `c2` found at `e2` µs on it: of the
    /// (c2 − c1) s between the two edges, `left` passed on the old clock
    /// and `e2` on the new. Negative only if a reading is wrong.
    pub fn away_us(&self, c2: u32, e2: u64) -> i64 {
        (i64::from(c2) - i64::from(self.c1)) * 1_000_000 - i64::from(self.left) - e2 as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The registers at `second` past a minute, VL clear.
    fn at(second: u8) -> Registers {
        let mut r = START;
        r[2] = ((second / 10) << 4) | (second % 10);
        Registers(r)
    }

    fn edge(c: u32, at_us: u64, half_us: u32) -> Edge {
        Edge { c, at_us, half_us }
    }

    #[test]
    fn an_edge_is_taken_only_if_the_registers_seconds_are_the_reads() {
        let found = |old: u8, new: u8, r: &Registers, again: &Registers| {
            Edge::found((1_000, old), (1_516, new), r, again)
        };
        let e = found(0x06, 0x07, &at(7), &at(7)).unwrap();
        assert_eq!(e, edge(7, 1_258, 258));
        // The registers read a second later than the seconds' read saw.
        assert_eq!(found(0x06, 0x07, &at(8), &at(8)), None);
        let mut vl = at(7);
        vl.0[2] |= 0x80;
        assert_eq!(found(0x06, 0x07, &vl, &vl), None, "VL");
        assert_eq!(found(0x06, 0x0A, &at(7), &at(7)), None, "not BCD");
        // The seconds wrap at the minute; a step of two is no edge.
        assert!(found(0x59, 0x00, &at(0), &at(0)).is_some());
        assert_eq!(found(0x05, 0x07, &at(7), &at(7)), None, "two seconds");
        // A bit of the minutes read wrong once.
        let mut flipped = at(7);
        flipped.0[3] ^= 0x10;
        assert_eq!(found(0x06, 0x07, &at(7), &flipped), None, "unalike");
    }

    /// Every path to the close searches once: a phone's reboot asks for it
    /// directly, the mesh's install after it is about to reboot; an ask
    /// again, as the loop's after a phone's, searches not again; a close
    /// after an open does.
    #[test]
    fn a_close_searches_for_c1_once() {
        use bark_proto::Reboot::{Closing, Off, Soon};
        assert!(searches_for_c1(Closing, None), "a phone's");
        assert!(searches_for_c1(Closing, Some(Soon)), "the mesh's");
        assert!(!searches_for_c1(Closing, Some(Closing)), "asked again");
        assert!(searches_for_c1(Closing, Some(Off)), "closed again");
        assert!(!searches_for_c1(Soon, None));
        assert!(!searches_for_c1(Off, Some(Closing)));
    }

    /// A close asked while a search runs begins none and takes its edge; a
    /// close after it ended searches again, and the taking waits for the
    /// search.
    #[test]
    fn one_search_for_c1_at_a_time() {
        let mut p = C1Search::NEW;
        assert_eq!(p.taken(), Some(None), "never closed: nothing to wait for");
        assert!(p.closing());
        assert_eq!(p.taken(), None, "the taking waits");
        assert!(!p.closing(), "closed again within the search");
        let a = edge(100, 1_000, 260);
        p.ended(Some(a));
        assert_eq!(p.taken(), Some(Some(a)));
        // Opened, and closed again later: a newer edge.
        assert!(p.closing());
        assert_eq!(p.taken(), None);
        let b = edge(400, 301_000, 260);
        p.ended(Some(b));
        assert_eq!(p.taken(), Some(Some(b)));
        p.closing();
        p.ended(None);
        assert_eq!(p.taken(), Some(None), "a search that found none");
    }

    /// `c2`'s bytes count from `c1`'s new read: it and the registers' two
    /// reads after it, and the new boot's up to its own new read.
    #[test]
    fn the_bytes_from_c1_to_c2() {
        assert_eq!((SECONDS_BYTES, REGISTERS_BYTES, AFTER_C1), (4, 12, 28));
        let c2 = Counted {
            edge: edge(960, 500_000, 500),
            bytes: 244,
        };
        assert_eq!(c2.after_c1(), 272);
    }

    #[test]
    fn what_is_taken_reads_back_and_all_ones_holds_nothing() {
        let t = Taken {
            c1: 9_843 * 86_400,
            t1_us: -1_234_567,
            h1_us: 5_260,
        };
        assert_eq!(Taken::decode(&t.encode()), Some(t));
        assert_eq!(Taken::decode(&[0xFF; TAKEN_LEN]), None, "erased");
        let c1 = edge(5, 10_000_000, 300);
        let t = Taken::new(c1, 11_000_000).unwrap();
        assert_eq!((t.c1, t.t1_us, t.h1_us), (5, -1_000_000, 300));
        assert_eq!(Taken::new(c1, 10_000_001 + (1 << 31)), None);
        assert_eq!(Taken::new(edge(5, 0, 1 << 16), 0), None, "too wide");
    }

    /// The most bytes from `c1` to `c2` at an install: those after `c1`'s
    /// new read; then at the boot the bus freed, the registers read,
    /// CLKOUT written, and the search's reads.
    const INSTALL_BYTES: u32 =
        AFTER_C1 + 1 + REGISTERS_BYTES + 3 + reads_most(STEP_US) * SECONDS_BYTES;

    /// An edge's half-window found on time at [`STEP_US`], µs.
    const H_US: u16 = (STEP_US + READ_US).div_ceil(2) as u16;

    /// `e` at an install with `H` s from `c1` to `c2` and the clock's own
    /// error `clock_us`: the ends' spread, halved.
    fn install_e(h: u32, clock_us: u64) -> u64 {
        let t = Taken {
            c1: 1_000,
            t1_us: 0,
            h1_us: H_US,
        };
        let c2 = edge(1_000 + h, 0, u32::from(H_US));
        let (shorter, longer) = t.away(c2, clock_us, INSTALL_BYTES).unwrap();
        (longer - shorter) / 2
    }

    /// The specification's figures: an install of about 64 s errs by
    /// about 62 ms, 82 ms with the RC oscillator's 20 ms; the first three
    /// terms take 23.6 ms; the slots stop being kept after about 170 s,
    /// 135 s with the RC oscillator (`docs/node.md`, "The board's clock
    /// chip").
    #[test]
    fn an_install_s_error_and_the_allowance() {
        assert_eq!(INSTALL_BYTES, 452);
        assert_eq!(H_US, 5_260);
        assert_eq!(
            W_US + u64::from(INSTALL_BYTES) * ADVANCE_US + 2 * u64::from(H_US),
            23_560
        );
        assert_eq!(install_e(64, 0), 23_560 + 38_400);
        assert_eq!(install_e(64, rc_held_us(1_000)), 81_960);
        let allowance = bark_proto::SLOTS_ALLOWANCE.as_micros();
        let within = |clock_us| {
            (0..)
                .take_while(|&h| install_e(h, clock_us) <= allowance)
                .last()
        };
        assert_eq!(within(0), Some(169));
        assert_eq!(within(rc_held_us(1_000)), Some(135));
    }

    #[test]
    fn the_time_away_and_its_ends() {
        // c1 0.4 s after the taking, c2 0.3 s after the new clock's start,
        // 60 chip seconds apart.
        let t = Taken {
            c1: 1_000,
            t1_us: 400_000,
            h1_us: 300,
        };
        let (shorter, longer) = t.away(edge(1_060, 300_000, 200), 0, 256).unwrap();
        let m = 60_100_000;
        // W, 256 bytes' advance, both half-windows, and R over 60 s.
        let e = 4_000 + 256 * 20 + 300 + 200 + 60 * 600;
        assert_eq!((shorter, longer), (m - e, m + e));
        // t1 negative: c1 before the taking.
        let t = Taken {
            t1_us: -400_000,
            ..t
        };
        let (shorter, _) = t.away(edge(1_060, 300_000, 200), 0, 256).unwrap();
        assert_eq!(shorter, 59_300_000 - e);
        assert_eq!(t.away(edge(999, 0, 0), 0, 256), None, "c2 before c1");
        // H = 0 and the clocks' parts larger: below 0 at both ends.
        assert_eq!(t.away(edge(1_000, 5_000_000, 0), 0, 256), None);
        // The new clock's own error widens both ends by itself.
        let (s3, l3) = t.away(edge(1_060, 300_000, 200), 0, 256).unwrap();
        let (s4, l4) = t.away(edge(1_060, 300_000, 200), 20_000, 256).unwrap();
        assert_eq!((s3 - s4, l4 - l3), (20_000, 20_000));
        // The largest values neither overflow nor wrap.
        let worst = Taken {
            c1: 0,
            t1_us: i32::MIN,
            h1_us: u16::MAX,
        };
        let end = edge(3_200_000_000, u64::from(u32::MAX), u32::MAX);
        let (s5, l5) = worst.away(end, 20_000, u32::MAX).unwrap();
        assert!(s5 < l5);
    }

    /// A clock held on the RC oscillator while the crystal started errs
    /// by up to 2 % of that time.
    #[test]
    fn a_clock_held_on_the_rc_counts_its_tolerance() {
        assert_eq!(rc_held_us(250), 5_000);
        assert_eq!(rc_held_us(1_000), 20_000);
        assert_eq!(rc_held_us(0), 0);
    }

    /// The edges board 3112 gave over 20 minutes: each a count, the node's
    /// clock at the start of the read that saw it, the window and the read.
    fn bench_edges() -> std::vec::Vec<Edge> {
        include_str!("../tests/data/clock-3112-edges.txt")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| {
                let v: std::vec::Vec<u64> = l.split(' ').map(|w| w.parse().unwrap()).collect();
                // The window ends with the read that saw the new second.
                let (start, end) = (v[1] - v[2], v[1] + v[3]);
                let w = end - start;
                edge(v[0] as u32, start + w / 2, w.div_ceil(2) as u32)
            })
            .collect()
    }

    /// Over the bench's edges, at every time away of the table in
    /// `docs/carry-all-2026-12-13.md` and the allowance's longest, the
    /// two ends hold the true time away: a test of the arithmetic, not a
    /// proof of `W` or `R`. The probe read the chip back to back before
    /// each edge, and those reads put the chip's count ahead by some
    /// 0.3 %, which the bytes between the two edges count.
    #[test]
    fn the_ends_hold_the_bench_s_time_away() {
        // The probe's reads before each edge, about 180 (`clock edge`),
        // each of four bytes.
        const BYTES: u32 = 180 * SECONDS_BYTES;
        let e = bench_edges();
        assert_eq!(e.len(), 1_196);
        let at_c = |c: u32| e.iter().find(|x| x.c == c).copied();
        let mut checked = 0;
        for away in [2u32, 30, 66, 100, 170, 600] {
            for c1 in e.iter().step_by(3) {
                let Some(c2) = at_c(c1.c + away) else {
                    continue;
                };
                // The taking 0.2 s before c1; the new clock started 0.5 s
                // before c2, on the same clock here.
                let taken_us = c1.at_us - 200_000;
                let start_us = c2.at_us - 500_000;
                let t = Taken::new(*c1, taken_us).unwrap();
                let c2 = Edge {
                    at_us: c2.at_us - start_us,
                    ..c2
                };
                let (shorter, longer) = t.away(c2, 0, away * BYTES).unwrap();
                let truly = start_us - taken_us;
                assert!(
                    shorter <= truly && truly <= longer,
                    "away {away} from {}: {shorter} {truly} {longer}",
                    c1.c
                );
                checked += 1;
            }
        }
        assert!(checked > 1_500, "{checked}");
    }

    #[test]
    fn the_start_reads_as_2000_with_vl_clear() {
        let r = Registers(START);
        assert!(!r.vl() && !r.stopped());
        let t = r.time().unwrap();
        assert_eq!(t.since_2000(), 0);
        assert_eq!(std::format!("{t}"), "2000-01-01T00:00:00");
    }

    #[test]
    fn a_time_decodes_from_bcd_with_vl_and_the_unused_bits_left_out() {
        // 2026-12-13 22:05:59, VL set, Weekdays and the unused bits high.
        let r = Registers([0x08, 0x00, 0xD9, 0x85, 0xE2, 0xD3, 0xF8, 0x12, 0x26]);
        assert!(r.vl() && !r.stopped());
        let t = r.time().unwrap();
        assert_eq!(std::format!("{t}"), "2026-12-13T22:05:59");
        // 9 843 days from 2000-01-01 to 2026-12-13.
        assert_eq!(t.since_2000(), 9_843 * 86_400 + 22 * 3600 + 5 * 60 + 59);
    }

    #[test]
    fn leap_days_count() {
        let mar_2000 = Registers([0, 0, 0, 0, 0, 0x01, 0, 0x03, 0x00])
            .time()
            .unwrap();
        assert_eq!(mar_2000.since_2000(), (31 + 29) * 86_400);
        let feb29 = Registers([0, 0, 0, 0, 0, 0x29, 0, 0x02, 0x01]);
        assert_eq!(feb29.time(), None);
        // 2100, the century bit, is not a leap year.
        let r = Registers([0, 0, 0, 0, 0, 0x29, 0, 0x82, 0x00]);
        assert_eq!(r.time(), None);
    }

    #[test]
    fn what_no_time_holds_is_refused() {
        let mut r = START;
        r[2] = 0x5A;
        assert_eq!(Registers(r).time(), None);
        r[2] = 0x60;
        assert_eq!(Registers(r).time(), None);
        assert_eq!(seconds(0xD9), Some(59));
        assert_eq!(seconds(0x0A), None);
        // A century passed: 2100 or later, which the chip set to 2000
        // does not reach.
        let mut r = START;
        r[7] |= 0x80;
        assert_eq!(Registers(r).time(), None);
        let last = Registers([0, 0, 0x59, 0x59, 0x23, 0x31, 0, 0x12, 0x99]);
        assert_eq!(last.time().map(|t| t.year), Some(2099));
        assert!(last.time().unwrap().since_2000() > 3_150_000_000);
        assert!(last.time().unwrap().since_2000() < u32::MAX, "no all ones");
    }

    #[test]
    fn a_mark_reads_back_and_a_changed_word_spoils_it() {
        let m = Mark {
            c1: 9_843 * 86_400,
            e1: 4_000_123_456,
            left: 1_234,
        };
        let mut w = m.words();
        assert_eq!(Mark::read(&w), Kept::Mark(m));
        w[2] ^= 1 << 9;
        assert_eq!(Mark::read(&w), Kept::Spoiled);
        assert_eq!(Mark::read(&[0; MARK_WORDS]), Kept::None);
    }

    #[test]
    fn the_time_away_is_the_edges_less_both_clocks() {
        let m = Mark {
            c1: 100,
            e1: 0,
            left: 250_000,
        };
        // Edges 3 s apart: 0.25 s on the old clock, 0.5 s on the new.
        assert_eq!(m.away_us(103, 500_000), 2_250_000);
    }

    /// The search against a chip modelled from what was measured, its
    /// driver reading and sleeping as told, and going wrong as told.
    mod search {
        use super::*;
        use std::boxed::Box;
        use std::vec::Vec;

        /// A chip whose count, from `base`, steps at `edges`, µs on the
        /// node's clock. A read latches the count at its start, so an edge
        /// due during a read is held until it ends (PCF8563 datasheet §8.5);
        /// each byte puts every edge still to come `advance_us` ahead.
        struct Chip {
            base: u32,
            edges: Vec<u64>,
            advance_us: u64,
            bytes: u32,
        }

        impl Chip {
            /// Edges from `first_us`, a nominal second apart, for two
            /// minutes.
            fn new(first_us: u64) -> Chip {
                Chip {
                    base: 1_000,
                    edges: (0..120).map(|k| first_us + k * 1_000_000).collect(),
                    advance_us: ADVANCE_US,
                    bytes: 0,
                }
            }

            fn advancing(self, advance_us: u64) -> Chip {
                Chip { advance_us, ..self }
            }

            fn stopped() -> Chip {
                Chip {
                    edges: Vec::new(),
                    ..Chip::new(0)
                }
            }

            fn count(&self, t: u64) -> u32 {
                self.base + self.edges.iter().filter(|&&e| e <= t).count() as u32
            }

            /// An access of `bytes` at `t`: its count, and the edges after
            /// it ahead.
            fn access(&mut self, t: u64, bytes: u32) -> u32 {
                self.bytes += bytes;
                let c = self.count(t);
                let ahead = u64::from(bytes) * self.advance_us;
                for e in self.edges.iter_mut().filter(|e| **e > t) {
                    *e = (*e - ahead).max(t + 1);
                }
                c
            }

            fn registers(c: u32) -> Registers {
                let mut r = START;
                r[2] = bcd(c % 60);
                r[3] = bcd(c / 60 % 60);
                Registers(r)
            }

            /// When the count became `c`.
            fn edge_of(&self, c: u32) -> u64 {
                self.edges[(c - self.base - 1) as usize]
            }
        }

        fn bcd(v: u32) -> u8 {
            (((v / 10) << 4) | (v % 10)) as u8
        }

        /// What changes a pair of the registers' reads.
        type Spoil = Box<dyn FnMut(&mut Registers, &mut Registers)>;

        /// How a run goes wrong: read `i` late by `late`, read as
        /// `misread` gives it; the registers' reads changed by `registers`,
        /// and begun `stall_us` late.
        struct Faults {
            late: Box<dyn FnMut(u32) -> u64>,
            misread: Box<dyn FnMut(u32, u8) -> u8>,
            registers: Spoil,
            stall_us: u64,
        }

        impl Faults {
            fn none() -> Faults {
                Faults {
                    late: Box::new(|_| 0),
                    misread: Box::new(|_, b| b),
                    registers: Box::new(|_, _| {}),
                    stall_us: 0,
                }
            }

            fn late(late: impl FnMut(u32) -> u64 + 'static) -> Faults {
                Faults {
                    late: Box::new(late),
                    ..Faults::none()
                }
            }

            fn registers(spoil: impl FnMut(&mut Registers, &mut Registers) + 'static) -> Faults {
                Faults {
                    registers: Box::new(spoil),
                    ..Faults::none()
                }
            }
        }

        /// How a search ran: what it came to, its counts, and its length.
        struct Ran {
            next: Next,
            search: Search,
            took_us: u64,
        }

        /// The search from `start_us`.
        fn run(chip: &mut Chip, start_us: u64, f: &mut Faults) -> Ran {
            let (mut search, mut next) = Search::new(STEP_US);
            let mut now = start_us;
            let mut i = 0;
            loop {
                match next {
                    Next::Read { at_us } => {
                        now = now.max(at_us) + (f.late)(i);
                        let start_us = now;
                        let c = chip.access(now, SECONDS_BYTES);
                        // Between the least and the most measured, 511 to
                        // 520 µs.
                        now += 511 + u64::from(i % 10);
                        next = search.read(Read {
                            start_us,
                            end_us: now,
                            vl_seconds: (f.misread)(i, bcd(c % 60)),
                        });
                        i += 1;
                    }
                    Next::Registers => {
                        now += f.stall_us;
                        let mut r = Chip::registers(chip.access(now, REGISTERS_BYTES));
                        now += REGISTERS_US;
                        let mut again = Chip::registers(chip.access(now, REGISTERS_BYTES));
                        now += REGISTERS_US;
                        (f.registers)(&mut r, &mut again);
                        next = search.registers(&r, &again, now);
                    }
                    Next::Found(_) | Next::Failed(_) => {
                        assert_eq!(search.bytes, chip.bytes, "every byte counted");
                        assert_eq!(search.reads, i);
                        return Ran {
                            next,
                            search,
                            took_us: now - start_us,
                        };
                    }
                }
            }
        }

        /// An edge found is the chip's, within its window; none is no
        /// fault. Returns the edge, if any.
        fn truthful(chip: &Chip, ran: &Ran) -> Option<Edge> {
            let Next::Found(e) = ran.next else {
                return None;
            };
            let truly = chip.edge_of(e.c);
            let half = u64::from(e.half_us);
            assert!(
                e.at_us - half <= truly && truly <= e.at_us + half,
                "{e:?} {truly}"
            );
            Some(e)
        }

        /// The edge found, true.
        fn found(chip: &Chip, ran: &Ran) -> Edge {
            truthful(chip, ran).unwrap_or_else(|| panic!("{:?}", ran.next))
        }

        /// The phases of the chip's first edge after the start, every
        /// `step` µs, up to the longest second.
        fn phases(step: usize) -> impl Iterator<Item = u64> {
            (1..SECOND_MOST_US).step_by(step)
        }

        const START_US: u64 = 5_000;

        /// The figures the specification states, and the step's reason:
        /// the windows' and the advance's sum at 10 ms within 1 % of its
        /// least.
        #[test]
        fn the_search_s_figures() {
            assert_eq!(R_PPM, 600);
            assert_eq!((SECOND_LEAST_US, SECOND_MOST_US), (995_400, 1_004_600));
            assert_eq!(STEP_LEAST_US, 8_964);
            assert_eq!(STEP_US, 10_000);
            let sum = |step: u64| {
                step + READ_US + u64::from(reads_most(step) * SECONDS_BYTES) * ADVANCE_US
            };
            assert!(100 * sum(STEP_US) <= 101 * sum(STEP_LEAST_US));
            assert_eq!(reads_most(STEP_US), 102);
            assert_eq!(
                u64::from(reads_most(STEP_US) * SECONDS_BYTES) * ADVANCE_US,
                8_160
            );
            assert_eq!(SEARCH_US, 1_013_640);
        }

        /// An edge at every phase, the chip advancing as measured or not at
        /// all: found within a step and a read, and within the longest
        /// search.
        #[test]
        fn an_edge_at_any_phase_is_found() {
            for advance in [0, ADVANCE_US] {
                for phase in phases(997) {
                    let mut chip = Chip::new(START_US + phase).advancing(advance);
                    let c = chip.count(START_US);
                    let ran = run(&mut chip, START_US, &mut Faults::none());
                    let e = found(&chip, &ran);
                    assert_eq!(e.c, c + 1, "the first edge");
                    assert!(
                        u64::from(e.half_us) <= (STEP_US + READ_US).div_ceil(2),
                        "{e:?}"
                    );
                    assert!(ran.search.reads <= reads_most(STEP_US), "{phase}");
                    assert!(ran.took_us <= SEARCH_US, "{phase}: {}", ran.took_us);
                }
            }
        }

        /// A chip that never changes, as with STOP set: none, after the
        /// most reads.
        #[test]
        fn a_chip_that_never_changes_gives_none() {
            let ran = run(&mut Chip::stopped(), START_US, &mut Faults::none());
            assert_eq!(ran.next, Next::Failed(Failed::NoEdge));
            assert_eq!(ran.search.reads, reads_most(STEP_US));
            assert_eq!(ran.search.bytes, reads_most(STEP_US) * SECONDS_BYTES);
            assert!(ran.took_us > SECOND_MOST_US && ran.took_us < SEARCH_US);
        }

        /// A read late by 5, 10 or 20 ms, as a flash erase may hold it,
        /// with the edge in the late part of its window: found, the window
        /// as wide as the lateness made it, and the schedule on as before.
        #[test]
        fn a_late_read_widens_the_window() {
            const LATE_READ: u32 = 10;
            let scheduled = START_US + u64::from(LATE_READ) * STEP_US;
            for advance in [0, ADVANCE_US] {
                for late in [5_000, 10_000, 20_000] {
                    for x in (1..late).step_by(97) {
                        let mut chip = Chip::new(scheduled + x).advancing(advance);
                        let c = chip.count(START_US);
                        let mut f = Faults::late(move |i| match i == LATE_READ {
                            true => late,
                            false => 0,
                        });
                        let ran = run(&mut chip, START_US, &mut f);
                        let e = found(&chip, &ran);
                        assert_eq!(e.c, c + 1, "{late} {x}");
                        assert!(u64::from(e.half_us) > (STEP_US + late) / 2, "{e:?}");
                    }
                }
            }
        }

        /// An edge refused by each of [`Edge::found`]'s checks, and by
        /// registers read too late: no edge, and none wrong.
        #[test]
        fn an_edge_is_refused_by_each_check() {
            let cases: [(&str, fn() -> Faults); 6] = [
                ("not the next second", || {
                    // Each read past the first's second read as the one
                    // after the next.
                    let mut first = None;
                    Faults {
                        misread: Box::new(move |_, b| {
                            let f = *first.get_or_insert(b);
                            match (b == f, seconds(f)) {
                                (false, Some(s)) => bcd((u32::from(s) + 2) % 60),
                                _ => b,
                            }
                        }),
                        ..Faults::none()
                    }
                }),
                ("not BCD", || Faults {
                    misread: Box::new(|i, b| if i == 3 { 0x5A } else { b }),
                    ..Faults::none()
                }),
                ("unalike", || {
                    Faults::registers(|_, again| again.0[3] ^= 0x10)
                }),
                ("a second off", || {
                    Faults::registers(|r, again| {
                        r.0[2] = bcd((u32::from(seconds(r.0[2]).unwrap()) + 1) % 60);
                        *again = *r;
                    })
                }),
                ("VL", || {
                    Faults::registers(|r, again| {
                        r.0[2] |= 0x80;
                        again.0[2] |= 0x80;
                    })
                }),
                ("a minute's pause", || Faults {
                    stall_us: 60_000_000,
                    ..Faults::none()
                }),
            ];
            for (what, faults) in cases {
                for phase in phases(10_007) {
                    let mut chip = Chip::new(START_US + phase);
                    let mut f = faults();
                    let ran = run(&mut chip, START_US, &mut f);
                    // A misread at the third read, past the edge, is no
                    // change; before it, one.
                    if what == "not BCD" && ran.search.reads <= 3 {
                        continue;
                    }
                    assert_eq!(ran.next, Next::Failed(Failed::Refused), "{what} {phase}");
                }
            }
        }

        /// The registers read after the shortest second since the old read
        /// began, less the advance since the edge: refused, as a pause the
        /// seconds cannot show; within it, found.
        #[test]
        fn the_registers_read_too_late_are_refused() {
            for phase in phases(50_021) {
                for (stall_us, kept) in [(990_000, false), (950_000, true)] {
                    let mut chip = Chip::new(START_US + phase).advancing(0);
                    let mut f = Faults {
                        stall_us,
                        ..Faults::none()
                    };
                    let ran = run(&mut chip, START_US, &mut f);
                    match kept {
                        true => {
                            found(&chip, &ran);
                        }
                        false => assert_eq!(ran.next, Next::Failed(Failed::Refused)),
                    }
                }
            }
        }

        /// Reads late by what other tasks hold, now and then long: every
        /// edge found is the chip's, and nearly every search finds one.
        #[test]
        fn late_reads_cost_width_never_truth() {
            let mut state = 0x2545_f491_4f6c_dd1d_u64;
            let mut random = move || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let mut edges = 0;
            for _ in 0..2_000 {
                let phase = 1 + random() % SECOND_MOST_US;
                let mut chip = Chip::new(START_US + phase);
                let mut draws = std::vec![];
                for _ in 0..400 {
                    draws.push(match random() % 100 {
                        0..=89 => random() % 200,
                        90..=97 => random() % 3_000,
                        _ => random() % 60_000,
                    });
                }
                let mut f = Faults::late(move |i| draws[i as usize % 400]);
                let ran = run(&mut chip, START_US, &mut f);
                edges += usize::from(truthful(&chip, &ran).is_some());
            }
            assert_eq!(edges, 2_000);
        }
    }
}
