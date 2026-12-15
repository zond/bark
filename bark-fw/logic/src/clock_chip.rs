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

/// How far the rate over the time away may differ from the rate over the
/// image's run, ns per second of the chip: two 32.768 kHz tuning forks
/// fall by at most 0.04 ppm/°C² from a turnover of 20 to 30 °C (NX2012SE
/// datasheet, MU01260), 0.04 × (30 + 20)² = 100 ppm from a run near one
/// turnover to a time away at −20 °C. Provisional, as [`W_US`].
pub const D_NS: u64 = 100_000;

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

/// The least a read of the seconds takes, µs: the least of those 1 196.
/// The bus's timing is the code's own, and a read that yields is only
/// longer, so back-to-back reads cover at least this much time each.
pub const READ_LEAST_US: u64 = 511;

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

/// How far the chip's second may differ from the node's, µs per second:
/// each crystal's tolerance and [`D_NS`], 600 ppm. On the RC oscillator
/// the node's clock may stray further, but no edge found on it is kept
/// ([`at_boot`]; `bark-fw`, `clock_chip.rs`). A chip past it costs a
/// search an attempt, never an edge misplaced ([`Search`]).
const TOLERANCE_US: u64 =
    ((CRYSTAL_BOUND_PPM as u64 + CHIP_CRYSTAL_PPM) * 1_000 + D_NS).div_ceil(1_000);

/// The least and the most from an edge to the `n`-th after it, µs on the
/// node's clock, before the reads' advance: `n` seconds at the rate's
/// [`TOLERANCE_US`] either way, and [`W_US`] either way, as edges that
/// spread over at most `W` about a straight line are as far apart as the
/// line says, give or take `W`.
pub const fn span_least_us(n: u64) -> u64 {
    n * (1_000_000 - TOLERANCE_US) - W_US
}

pub const fn span_most_us(n: u64) -> u64 {
    n * (1_000_000 + TOLERANCE_US) + W_US
}

/// The step of the seldom part of a search, µs. A search reads about one
/// second over the step seldom, and then, back to back, about the step
/// over a read closely, as the seldom part places the edge within a step:
/// `1 s / step + step / read`, which is least at `√(1 s × read)`, 22.8 ms
/// with [`READ_US`], here rounded up to the millisecond.
pub const STEP_US: u64 = (1_000_000 * READ_US).isqrt().div_ceil(1_000) * 1_000;

/// How long before the earliest the next edge can come the close part of
/// a search begins, µs: room for its wake to be late, at the embassy
/// clock's next tick, 30.5 µs, and by what else runs. A wake later still
/// costs the attempt, not the edge's truth ([`Search`]).
pub const MARGIN_US: u64 = 2_000;

/// The most reads of the seconds in the seldom part of a search with
/// `step_us`: the first, and then one a step until one starts after the
/// edge, which comes within [`span_most_us`]`(1)` of any instant: a read
/// starts no earlier than its step, and an edge due during a read is held
/// until it ends (PCF8563 datasheet §8.5), so the next read sees it.
pub const fn seldom_most(step_us: u64) -> u32 {
    (span_most_us(1).div_ceil(step_us) + 1) as u32
}

/// The longest close part of a first attempt with `step_us`, µs, its
/// reads on time: the window of the seldom part's edge, a step and a read;
/// the spread of the next edge's distance from it, [`span_most_us`]`(1)`
/// less [`span_least_us`]`(1)`; the advance of the read that saw the edge;
/// and [`MARGIN_US`]. A figure of the search on time, as the specification
/// states it: each close part runs to the end of its own window, wider
/// where a read came late.
pub const fn close_us(step_us: u64) -> u64 {
    let advance_us = SECONDS_BYTES as u64 * ADVANCE_US;
    step_us + READ_US + span_most_us(1) - span_least_us(1) + advance_us + MARGIN_US
}

/// The most reads of the seconds in a close part of [`close_us`]: back to
/// back, each at least [`READ_LEAST_US`], until one starts past it.
pub const fn close_most(step_us: u64) -> u32 {
    (close_us(step_us).div_ceil(READ_LEAST_US) + 1) as u32
}

/// The longest first attempt of a search with `step_us`, µs, its reads on
/// time: the seldom part's last read begun, and ended; the next edge at
/// most [`span_most_us`]`(1)` after; the read during which it falls and
/// the read that sees it; and the registers read twice.
pub const fn attempt_us(step_us: u64) -> u64 {
    (seldom_most(step_us) as u64 - 1) * step_us
        + READ_US
        + span_most_us(1)
        + 2 * READ_US
        + 2 * REGISTERS_US
}

/// A whole attempt with [`STEP_US`], µs: the most the reset waits for a
/// search running at the taking.
pub const ATTEMPT_US: u64 = attempt_us(STEP_US);

/// The longest from one edge to the next, µs: [`span_most_us`]`(1)`.
/// Written out for the simulator, which pins it (`bark-sim`,
/// `install.rs`); the assertion holds it to its derivation.
pub const SECOND_MOST_US: u64 = 1_004_600;
const _: () = assert!(SECOND_MOST_US == span_most_us(1));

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
    /// The bytes from this edge's new read to `later`'s, both counted.
    pub fn to(&self, later: &Counted) -> u32 {
        later
            .bytes
            .wrapping_sub(self.bytes)
            .wrapping_add(SECONDS_BYTES)
    }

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
    /// No edge, and why the last attempt failed.
    Failed(Failed),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// The seconds did not change where the edge was due.
    NoEdge,
    /// The edge failed [`Edge::found`]'s checks.
    Refused,
}

/// Where an edge was seen, and what is known since: the edge lies after
/// `from_us` and before `to_us`; the target is the `n`-th edge after it,
/// whose old second is `old`, if known; `after` bytes have come since
/// the edge, and each may have put the target ahead: from the old read's,
/// which may straddle the edge ([`Counted`]), on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    from_us: u64,
    to_us: u64,
    n: u64,
    old: Option<u8>,
    after: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Seldom { first_us: u64 },
    Close { hi_us: u64 },
    Registers { old: Read, new: Read },
    Done,
}

/// The search for an edge with few reads (`docs/node.md`, "The board's
/// clock chip"), as decisions on what was read and when; the driver reads
/// and sleeps as told. The seldom part reads the seconds once a step until
/// they change, which places an edge within about a step; the close part
/// then reads nothing until [`MARGIN_US`] before the earliest the next
/// edge can come, and back to back from there until the seconds change.
/// Where they do not by the latest it can come, or the edge is refused, a
/// second attempt waits for the edge after, again in silence; then none.
///
/// The plan says only when to read. The edge itself is placed by two
/// consecutive reads of a close part, from the start of the one that saw
/// the old second to the end of the one that saw the new, and checked by
/// [`Edge::found`]; so a read or a wake that comes late, as other tasks
/// may make it, widens the window it states, or costs the attempt, but
/// never makes the edge wrong. The seldom part reads at most
/// [`seldom_most`] times; a close part reads until a read starts past the
/// latest its edge can come, so its reads are what its window holds, a
/// window a late read widened included. The time is bounded by the
/// schedule, [`attempt_us`] for a first attempt on time, and stretched by
/// as much as other tasks hold the reads. The bytes are counted
/// ([`Counted`]), so the error needs no bound on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    step_us: u64,
    part: Part,
    /// The last read of this part, to compare the next with.
    last: Option<Read>,
    seen: Option<Seen>,
    /// The close parts begun.
    attempts: u8,
    /// The reads of the seconds in the seldom part, and in the close parts.
    pub seldom: u32,
    pub close: u32,
    /// The bytes on the bus, the registers' reads included.
    pub bytes: u32,
}

impl Search {
    /// A search that reads seldom once a `step_us`, more than 0, and what
    /// it asks first: a read at once.
    pub fn new(step_us: u64) -> (Search, Next) {
        let s = Search {
            step_us,
            part: Part::Seldom { first_us: 0 },
            last: None,
            seen: None,
            attempts: 0,
            seldom: 0,
            close: 0,
            bytes: 0,
        };
        (s, Next::Read { at_us: 0 })
    }

    /// The read asked for, made.
    pub fn read(&mut self, r: Read) -> Next {
        self.bytes += SECONDS_BYTES;
        if let Some(seen) = &mut self.seen {
            seen.after += u64::from(SECONDS_BYTES);
        }
        let changed = self
            .last
            .is_some_and(|l| seconds(l.vl_seconds) != seconds(r.vl_seconds));
        match self.part {
            Part::Seldom { first_us } => {
                self.seldom += 1;
                let first_us = if self.seldom == 1 {
                    r.start_us
                } else {
                    first_us
                };
                if changed {
                    let old = self.last.expect("changed from a read");
                    self.seen = Some(Seen {
                        from_us: old.start_us,
                        to_us: r.end_us,
                        n: 1,
                        old: seconds(r.vl_seconds),
                        after: u64::from(2 * SECONDS_BYTES),
                    });
                    return self.close_part();
                }
                if self.seldom >= seldom_most(self.step_us) {
                    return self.done(Failed::NoEdge);
                }
                self.part = Part::Seldom { first_us };
                self.last = Some(r);
                // On a schedule from the first read, so that each read
                // starts no earlier than its step, whatever came late.
                Next::Read {
                    at_us: first_us + u64::from(self.seldom) * self.step_us,
                }
            }
            Part::Close { hi_us } => {
                self.close += 1;
                // The first read of a part that sees other than the
                // target's old second: its wake came after the edge, or it
                // read wrong, and the change to the next read would place
                // no edge.
                let passed = self.last.is_none()
                    && self
                        .seen
                        .and_then(|s| s.old)
                        .is_some_and(|old| seconds(r.vl_seconds) != Some(old));
                if changed {
                    let old = self.last.expect("changed from a read");
                    self.part = Part::Registers { old, new: r };
                    return Next::Registers;
                }
                if passed || r.start_us > hi_us {
                    return self.again(Failed::NoEdge);
                }
                self.last = Some(r);
                Next::Read { at_us: r.end_us }
            }
            Part::Registers { .. } | Part::Done => Next::Failed(Failed::NoEdge),
        }
    }

    /// The registers asked for, read twice, the second ending at `end_us`.
    /// A pause after the new read shorter than a minute shows in their
    /// seconds; a longer one only on the clock, so the reads must end
    /// before the next edge can come: the shortest second after the old
    /// read's start, less the advance of the bytes since.
    pub fn registers(&mut self, registers: &Registers, again: &Registers, end_us: u64) -> Next {
        self.bytes += 2 * REGISTERS_BYTES;
        let Part::Registers { old, new } = self.part else {
            return Next::Failed(Failed::NoEdge);
        };
        // The bytes since the edge: the old read's, which may straddle it,
        // the new read's and the registers'.
        let next_us = (old.start_us + span_least_us(1))
            .saturating_sub(u64::from(SECONDS_BYTES + AFTER_C1) * ADVANCE_US);
        let found = Edge::found(
            (old.start_us, old.vl_seconds),
            (new.end_us, new.vl_seconds),
            registers,
            again,
        )
        .filter(|_| end_us < next_us);
        if let Some(e) = found {
            self.part = Part::Done;
            return Next::Found(e);
        }
        // The next attempt aims at the edge after the refused one, which
        // was seen, rightly or not, within these two reads.
        self.seen = Some(Seen {
            from_us: old.start_us,
            to_us: new.end_us,
            n: 1,
            old: seconds(new.vl_seconds),
            after: u64::from(SECONDS_BYTES + AFTER_C1),
        });
        self.again(Failed::Refused)
    }

    /// The `n`-th edge after the one seen is due no earlier than the least
    /// span after it, less what the bytes since may have put it ahead,
    /// and no later than the most.
    fn close_part(&mut self) -> Next {
        let Some(seen) = self.seen else {
            return self.done(Failed::NoEdge);
        };
        self.attempts += 1;
        let earliest =
            (seen.from_us + span_least_us(seen.n)).saturating_sub(seen.after * ADVANCE_US);
        self.part = Part::Close {
            hi_us: seen.to_us + span_most_us(seen.n),
        };
        self.last = None;
        Next::Read {
            at_us: earliest.saturating_sub(MARGIN_US),
        }
    }

    /// An attempt failed: a second aims at the edge after the target, which
    /// a late wake may have passed, or after the edge refused.
    fn again(&mut self, why: Failed) -> Next {
        if self.attempts >= 2 {
            return self.done(why);
        }
        if let (Failed::NoEdge, Some(seen)) = (why, &mut self.seen) {
            seen.n += 1;
            seen.old = seen.old.map(|s| (s + 1) % 60);
        }
        self.close_part()
    }

    fn done(&mut self, why: Failed) -> Next {
        self.part = Part::Done;
        Next::Failed(why)
    }
}

/// The most the node's second may differ from the chip's, ns, for a rate
/// to be taken: 2 %. A check that the edges were read right, not a bound
/// of the parts: a chip left alone kept the node's second within 0.1 %
/// (`docs/node.md`, "The board's clock chip"), and the two crystals are
/// within [`TOLERANCE_US`], 0.06 %, of each other; an edge a minute off
/// over a run under fifty minutes fails it.
pub const RATE_SANE_NS: u64 = 20_000_000;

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

/// What the boot's edge gives: `c0`, for the rate at the next taking, if
/// the node's clock ran on its crystal (on the RC oscillator, to which the
/// image falls back when the crystal does not start, its rate is known
/// only to 2 %, nRF52840 Product Specification, LFRC); and `c2`, for the
/// time away, if besides the chip's count was not written afresh at this
/// boot.
pub fn at_boot<T: Copy>(
    edge: Option<T>,
    written: bool,
    on_crystal: bool,
) -> (Option<T>, Option<T>) {
    let c0 = edge.filter(|_| on_crystal);
    (c0, c0.filter(|_| !written))
}

/// Whether an ask of the core about the reboot, `step`, that went in
/// begins a search for `c1`: a close after none or after an open, not
/// another ask of the same close, whose edge the search begun has.
pub fn searches_for_c1(step: bark_proto::Reboot, last: Option<bark_proto::Reboot>) -> bool {
    use bark_proto::Reboot::Closing;
    step == Closing && last != Some(Closing)
}

/// The search for `c1` across the closes of a run. One search runs at a
/// time: a close asked while one runs takes its edge, which is after this
/// run's `c0` and so a true `c1`; a close after an open searches again, as an
/// older `c1` lengthens `H` and with it `e`, by `(δk + D)` a second, some
/// 9 ms a minute after a ten-minute run, and past 35 minutes before the
/// taking no longer fits the header. The taking waits for a running search,
/// so that the reset never cuts a transfer: a cut access costs the chip
/// up to a second (PCF8563 datasheet §9.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct C1Search {
    searching: bool,
    c1: Option<Counted>,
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
    pub fn ended(&mut self, c1: Option<Counted>) {
        self.searching = false;
        self.c1 = c1;
    }

    /// At the taking: `c1`, or `None` while a search runs, which the taking
    /// waits for.
    pub fn taken(&self) -> Option<Option<Counted>> {
        (!self.searching).then_some(self.c1)
    }
}

/// The node's seconds per second of the chip, measured between two edges:
/// `k_ns` ns, and its error `dk_ns`, both per second of the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub k_ns: u32,
    pub dk_ns: u32,
}

impl Rate {
    /// `k = (t1 − t0) / (c1 − c0)`, to the nearest ns, and
    /// `δk = (W + A + h0 + h1) / (c1 − c0)`, `A` the `bytes` between the
    /// two edges each [`ADVANCE_US`], with the half ns of `k`'s rounding,
    /// rounded up and all ones where larger; none where `c1` is not after
    /// `c0`, the node's clock went back, or `k` is further than
    /// [`RATE_SANE_NS`] from a second.
    pub fn measured(c0: Edge, c1: Edge, bytes: u32) -> Option<Rate> {
        let n = u64::from(c1.c.checked_sub(c0.c).filter(|&n| n > 0)?);
        let t_ns = c1.at_us.checked_sub(c0.at_us)? * 1_000;
        let k = (t_ns + n / 2) / n;
        let a_us = u64::from(bytes) * ADVANCE_US;
        let spread_ns = (W_US + a_us + u64::from(c0.half_us) + u64::from(c1.half_us)) * 1_000;
        let dk = spread_ns.div_ceil(n) + 1;
        Some(Rate {
            k_ns: u32::try_from(k)
                .ok()
                .filter(|&k| u64::from(k).abs_diff(1_000_000_000) <= RATE_SANE_NS)?,
            dk_ns: u32::try_from(dk).unwrap_or(u32::MAX),
        })
    }
}

/// What the node keeps of the chip at the taking, in the tables' header:
/// the edge `c1`, `e1_us` its instant less the taking's, half its window,
/// and the rate measured up to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    pub c1: u32,
    pub e1_us: i32,
    pub h1_us: u16,
    pub rate: Rate,
}

/// Bytes [`Taken`] takes in the tables' header (`bark_node::tables`).
pub const TAKEN_LEN: usize = 18;

impl Taken {
    /// The edge `c1` and the rate up to it, the taking at `taken_us` on
    /// the node's clock; none where the edge lies more than an `i32` of µs
    /// from the taking, or its window is that wide.
    pub fn new(c1: Edge, rate: Rate, taken_us: u64) -> Option<Taken> {
        let e1 = i64::try_from(c1.at_us).ok()? - i64::try_from(taken_us).ok()?;
        Some(Taken {
            c1: c1.c,
            e1_us: i32::try_from(e1).ok()?,
            h1_us: u16::try_from(c1.half_us).ok()?,
            rate,
        })
    }

    /// Big-endian, as the header's other fields.
    pub fn encode(&self) -> [u8; TAKEN_LEN] {
        let mut b = [0; TAKEN_LEN];
        b[0..4].copy_from_slice(&self.c1.to_be_bytes());
        b[4..8].copy_from_slice(&self.e1_us.to_be_bytes());
        b[8..10].copy_from_slice(&self.h1_us.to_be_bytes());
        b[10..14].copy_from_slice(&self.rate.k_ns.to_be_bytes());
        b[14..18].copy_from_slice(&self.rate.dk_ns.to_be_bytes());
        b
    }

    /// What `b` holds; none where it holds no rate, as when nothing was
    /// taken.
    pub fn decode(b: &[u8; TAKEN_LEN]) -> Option<Taken> {
        let u = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let k_ns = u(10);
        (k_ns != 0 && k_ns != u32::MAX).then_some(Taken {
            c1: u(0),
            e1_us: u(4) as i32,
            h1_us: u16::from_be_bytes([b[8], b[9]]),
            rate: Rate { k_ns, dk_ns: u(14) },
        })
    }

    /// The time from the taking to the start of the new boot's clock, as
    /// its two ends in µs, from the edge `c2` found on that clock, whose
    /// own error at `c2` is `clock_us` ([`rc_held_us`]):
    /// `m = k × H + e1 − e2`, `e = W + A + h1 + h2 + (δk + D) × H` and that
    /// error, with `H = c2 − c1` and `A` the `bytes` between `c1` and `c2`
    /// each [`ADVANCE_US`]; the shorter end `m − e` rounded down and
    /// at least 0, the longer `m + e` rounded up. None where `c2` is before
    /// `c1`, or the longer end is below 0, which only a wrong reading gives.
    pub fn away(&self, c2: Edge, clock_us: u64, bytes: u32) -> Option<(u64, u64)> {
        // In i64 ns: `H` below 3.2e9 s (a count to 2099), `k` within
        // `RATE_SANE_NS` of a second, at most 1.02e9, and `δk + D` at most
        // 1.0001e9, so that `k × H` and `(δk + D) × H` are each below
        // 3.3e18 and their sum with the µs terms below i64's 9.2e18. A rate
        // beyond them, which no node keeps, gives no reading.
        let h = i64::from(c2.c.checked_sub(self.c1)?);
        let sane = |ns: u32, most: u64| (u64::from(ns) <= most).then_some(i64::from(ns));
        let k = sane(self.rate.k_ns, 1_000_000_000 + RATE_SANE_NS)?;
        let dk = sane(self.rate.dk_ns, 1_000_000_000)?;
        let e2_ns = i64::try_from(c2.at_us).ok()?.checked_mul(1_000)?;
        let m_ns = k * h + i64::from(self.e1_us) * 1_000 - e2_ns;
        let a_us = u64::from(bytes) * ADVANCE_US;
        let fixed_us = W_US + a_us + u64::from(self.h1_us) + u64::from(c2.half_us) + clock_us;
        let e_ns = i64::try_from(fixed_us).ok()?.checked_mul(1_000)? + (dk + D_NS as i64) * h;
        let longer = m_ns.checked_add(e_ns)?;
        if longer < 0 {
            return None;
        }
        let shorter = (m_ns - e_ns).max(0) / 1_000;
        let longer = (longer + 999) / 1_000;
        Some((u64::try_from(shorter).ok()?, u64::try_from(longer).ok()?))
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

    #[test]
    fn the_boot_s_edge_times_the_rate_on_the_crystal_and_the_time_away_unwritten() {
        let e = Some(edge(7, 1_000, 260));
        assert_eq!(at_boot(e, false, true), (e, e));
        assert_eq!(at_boot(e, true, true), (e, None), "the count begun afresh");
        assert_eq!(at_boot(e, false, false), (None, None), "on the RC");
        assert_eq!(at_boot::<Edge>(None, false, true), (None, None));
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
        let a = Counted {
            edge: edge(100, 1_000, 260),
            bytes: 500,
        };
        p.ended(Some(a));
        assert_eq!(p.taken(), Some(Some(a)));
        // Opened, and closed again later: a newer edge.
        assert!(p.closing());
        assert_eq!(p.taken(), None);
        let b = Counted {
            edge: edge(400, 301_000, 260),
            bytes: 760,
        };
        p.ended(Some(b));
        assert_eq!(p.taken(), Some(Some(b)));
        p.closing();
        p.ended(None);
        assert_eq!(p.taken(), Some(None), "a search that found none");
    }

    #[test]
    fn the_rate_and_its_error_from_two_edges() {
        // 100 chip seconds over 99.68 s of the node's: the chip 3 210 ppm
        // fast.
        let r = Rate::measured(edge(10, 1_000_000, 300), edge(110, 100_680_000, 200), 256).unwrap();
        assert_eq!(r.k_ns, 996_800_000);
        // W, 256 bytes' advance and the half-windows,
        // (4 000 + 5 120 + 300 + 200) µs, over 100 s, and the rounding's
        // 1 ns.
        assert_eq!((W_US, ADVANCE_US), (4_000, 20));
        assert_eq!(r.dk_ns, 96_201);
        assert_eq!(
            Rate::measured(edge(10, 0, 0), edge(10, 5, 0), 0),
            None,
            "c1 = c0"
        );
        assert_eq!(Rate::measured(edge(11, 0, 0), edge(10, 5, 0), 0), None);
        // Over 100 chip seconds, 98 s and 102 s pass; 97.9 s does not.
        assert!(Rate::measured(edge(10, 0, 0), edge(110, 98_000_000, 0), 0).is_some());
        assert!(Rate::measured(edge(10, 0, 0), edge(110, 102_000_000, 0), 0).is_some());
        assert_eq!(
            Rate::measured(edge(10, 0, 0), edge(110, 97_900_000, 0), 0),
            None,
            "an edge a few seconds off"
        );
    }

    /// The bytes between two edges count each edge's new read on both
    /// sides. A close, an open and a second close: the second search's `c1`
    /// replaces the first, and the bytes from `c0` to it, the first
    /// search's among them, widen the rate's error.
    #[test]
    fn the_bytes_between_two_edges_widen_the_rate_s_error() {
        let counted = |c, at_us, bytes| Counted {
            edge: edge(c, at_us, 500),
            bytes,
        };
        assert_eq!((SECONDS_BYTES, REGISTERS_BYTES, AFTER_C1), (4, 12, 28));
        // c0's new read ending at the boot's 240th byte.
        let c0 = counted(100, 1_000_000, 240);
        let first = counted(700, 601_000_000, 500);
        let second = counted(900, 801_000_000, 760);
        // From c0's new read, its 4 bytes counted, to each c1's.
        assert_eq!((c0.to(&first), c0.to(&second)), (264, 524));
        let mut p = C1Search::NEW;
        p.closing();
        p.ended(Some(first));
        p.closing();
        p.ended(Some(second));
        let c1 = p.taken().flatten().unwrap();
        let rate = |c1: Counted| Rate::measured(c0.edge, c1.edge, c0.to(&c1)).unwrap();
        let (once, twice) = (rate(first), rate(second));
        assert_eq!(c1, second);
        // Over 600 s and 800 s: (4 000 + 264 × 20 + 1 000) µs and
        // (4 000 + 524 × 20 + 1 000) µs, and the rounding's 1 ns.
        assert_eq!((once.dk_ns, twice.dk_ns), (17_135, 19_351));
        // c2's new read ending at the new boot's 244th byte: with c1's new
        // read and its registers' two, 28 more.
        assert_eq!(counted(960, 500_000, 244).after_c1(), 272);
    }

    #[test]
    fn what_is_taken_reads_back_and_none_holds_no_rate() {
        let t = Taken {
            c1: 9_843 * 86_400,
            e1_us: -1_234_567,
            h1_us: 260,
            rate: Rate {
                k_ns: 996_800_000,
                dk_ns: 30,
            },
        };
        assert_eq!(Taken::decode(&t.encode()), Some(t));
        assert_eq!(Taken::decode(&[0xFF; TAKEN_LEN]), None, "erased");
        assert_eq!(Taken::decode(&[0; TAKEN_LEN]), None);
        let c1 = edge(5, 10_000_000, 300);
        assert_eq!(
            Taken::new(c1, t.rate, 11_000_000).unwrap().e1_us,
            -1_000_000
        );
        assert_eq!(Taken::new(c1, t.rate, 10_000_001 + (1 << 31)), None);
    }

    #[test]
    fn the_time_away_and_its_ends() {
        // A nominal chip, the rate exact; c1 0.4 s after the taking, c2
        // 0.3 s after the new clock's start, 60 chip seconds apart.
        let t = Taken {
            c1: 1_000,
            e1_us: 400_000,
            h1_us: 300,
            rate: Rate {
                k_ns: 1_000_000_000,
                dk_ns: 0,
            },
        };
        let (shorter, longer) = t.away(edge(1_060, 300_000, 200), 0, 256).unwrap();
        let m = 60_100_000;
        // W, 256 bytes' advance, both half-windows, and D over 60 s, 6 ms.
        let e = 4_000 + 256 * 20 + 300 + 200 + 6_000;
        assert_eq!((shorter, longer), (m - e, m + e));
        // e1 negative: c1 before the taking.
        let t = Taken {
            e1_us: -400_000,
            ..t
        };
        let (shorter, _) = t.away(edge(1_060, 300_000, 200), 0, 256).unwrap();
        assert_eq!(shorter, 59_300_000 - e);
        // δk over H.
        let t = Taken {
            rate: Rate {
                k_ns: 1_000_000_000,
                dk_ns: 1_000,
            },
            ..t
        };
        let (s2, _) = t.away(edge(1_060, 300_000, 200), 0, 256).unwrap();
        assert_eq!(shorter - s2, 60);
        assert_eq!(t.away(edge(999, 0, 0), 0, 256), None, "c2 before c1");
        // H = 0 and the clocks' parts larger: below 0 at both ends.
        assert_eq!(t.away(edge(1_000, 5_000_000, 0), 0, 256), None);
        // The new clock's own error widens both ends by itself.
        let (s3, l3) = t.away(edge(1_060, 300_000, 200), 0, 256).unwrap();
        let (s4, l4) = t.away(edge(1_060, 300_000, 200), 20_000, 256).unwrap();
        assert_eq!((s3 - s4, l4 - l3), (20_000, 20_000));
        // The largest values the bounds allow neither overflow nor wrap.
        let worst = Taken {
            c1: 0,
            e1_us: i32::MIN,
            h1_us: u16::MAX,
            rate: Rate {
                k_ns: u32::MAX - 1,
                dk_ns: u32::MAX,
            },
        };
        let end = edge(3_200_000_000, u64::from(u32::MAX), u32::MAX);
        assert_eq!(
            worst.away(end, 20_000, u32::MAX),
            None,
            "a rate beyond the bounds"
        );
        let bounded = Taken {
            rate: Rate {
                k_ns: 1_000_000_000 + RATE_SANE_NS as u32,
                dk_ns: 1_000_000_000,
            },
            ..worst
        };
        let (s5, l5) = bounded.away(end, 20_000, u32::MAX).unwrap();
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

    #[test]
    fn the_ends_err_safe_in_their_rounding() {
        let t = Taken {
            c1: 0,
            e1_us: 0,
            h1_us: 0,
            rate: Rate {
                k_ns: 999_999_999,
                dk_ns: 0,
            },
        };
        // m = 0.999 999 999 s and e = W + D × 1 s = 4.1 ms: m − e and
        // m + e fall between microseconds.
        let (shorter, longer) = t.away(edge(1, 0, 0), 0, 0).unwrap();
        assert_eq!((shorter, longer), (995_899, 1_004_100));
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

    /// Over the bench's edges, at every span of the rate and every time
    /// away of the table in `docs/carry-all-2026-12-13.md`, the two ends
    /// hold the true time away: a test of the arithmetic, not a proof of
    /// `W` or `D`.
    #[test]
    fn the_ends_hold_the_bench_s_time_away() {
        // The probe's reads before each edge, about 180 (`clock edge`),
        // each of four bytes.
        const BYTES: u32 = 180 * SECONDS_BYTES;
        let e = bench_edges();
        assert_eq!(e.len(), 1_196);
        let at_c = |c: u32| e.iter().find(|x| x.c == c).copied();
        let mut checked = 0;
        for span in [1u32, 5, 10, 30, 60, 300] {
            for away in [2u32, 30, 66, 100, 600] {
                for c0 in e.iter().step_by(7) {
                    let (Some(c1), Some(c2)) = (at_c(c0.c + span), at_c(c0.c + span + away)) else {
                        continue;
                    };
                    let rate = Rate::measured(*c0, c1, BYTES).unwrap();
                    // The taking 0.2 s before c1; the new clock started
                    // 0.5 s before c2, on the same clock here.
                    let taken_us = c1.at_us - 200_000;
                    let start_us = c2.at_us - 500_000;
                    let t = Taken::new(c1, rate, taken_us).unwrap();
                    let c2 = Edge {
                        at_us: c2.at_us - start_us,
                        ..c2
                    };
                    let (shorter, longer) = t.away(c2, 0, BYTES).unwrap();
                    let truly = start_us - taken_us;
                    assert!(
                        shorter <= truly && truly <= longer,
                        "span {span} away {away} from {}: {shorter} {truly} {longer}",
                        c0.c
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 3_000, "{checked}");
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
            /// Edges from `first_us`, each the next of `seconds` after the
            /// last, then nominal seconds, for two minutes.
            fn new(first_us: u64, seconds: &[u64]) -> Chip {
                let mut edges = std::vec![first_us];
                for k in 0..120 {
                    let s = seconds.get(k).copied().unwrap_or(1_000_000);
                    edges.push(edges[k] + s);
                }
                Chip {
                    base: 1_000,
                    edges,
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
                    ..Chip::new(0, &[])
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

        /// Where a read of the seconds falls: its index, the attempt, and
        /// whether it is the seldom part's or a close part's first.
        #[derive(Clone, Copy, Debug)]
        struct At {
            i: u32,
            attempt: u8,
            seldom: bool,
            first: bool,
        }

        /// What changes a pair of the registers' reads, given its index.
        type Spoil = Box<dyn FnMut(u32, &mut Registers, &mut Registers)>;

        /// How a run goes wrong: each read late by `late`, read as
        /// `misread` gives it; each pair of the registers' reads, from 0,
        /// changed by `registers`, and the first begun `stall_us` late.
        struct Faults {
            late: Box<dyn FnMut(At) -> u64>,
            misread: Box<dyn FnMut(At, u8) -> u8>,
            registers: Spoil,
            stall_us: u64,
        }

        impl Faults {
            fn none() -> Faults {
                Faults {
                    late: Box::new(|_| 0),
                    misread: Box::new(|_, b| b),
                    registers: Box::new(|_, _, _| {}),
                    stall_us: 0,
                }
            }

            fn late(late: impl FnMut(At) -> u64 + 'static) -> Faults {
                Faults {
                    late: Box::new(late),
                    ..Faults::none()
                }
            }

            /// The second reads of the first `n` pairs a bit off.
            fn refusing(n: u32) -> Faults {
                Faults {
                    registers: Box::new(move |k, _, again| {
                        if k < n {
                            again.0[3] ^= 0x10;
                        }
                    }),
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
            let (mut i, mut pairs) = (0, 0);
            loop {
                match next {
                    Next::Read { at_us } => {
                        let at = At {
                            i,
                            attempt: search.attempts,
                            seldom: matches!(search.part, Part::Seldom { .. }),
                            first: matches!(search.part, Part::Close { .. })
                                && search.last.is_none(),
                        };
                        now = now.max(at_us) + (f.late)(at);
                        let start_us = now;
                        let c = chip.access(now, SECONDS_BYTES);
                        // Between the least and the most measured.
                        now += READ_LEAST_US + u64::from(i % 10);
                        i += 1;
                        next = search.read(Read {
                            start_us,
                            end_us: now,
                            vl_seconds: (f.misread)(at, bcd(c % 60)),
                        });
                    }
                    Next::Registers => {
                        if pairs == 0 {
                            now += f.stall_us;
                        }
                        let mut r = Chip::registers(chip.access(now, REGISTERS_BYTES));
                        now += REGISTERS_US;
                        let mut again = Chip::registers(chip.access(now, REGISTERS_BYTES));
                        now += REGISTERS_US;
                        (f.registers)(pairs, &mut r, &mut again);
                        pairs += 1;
                        next = search.registers(&r, &again, now);
                    }
                    Next::Found(_) | Next::Failed(_) => {
                        assert_eq!(search.bytes, chip.bytes, "every byte counted");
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

        /// The edge found, true, on the attempt given.
        fn found(chip: &Chip, ran: &Ran, attempt: u8) -> Edge {
            let e = truthful(chip, ran).unwrap_or_else(|| panic!("{:?}", ran.next));
            assert_eq!(ran.search.attempts, attempt, "{e:?}");
            e
        }

        /// The most bytes a search clocks before its edge, its reads on
        /// time: its seldom part, a close part, the registers' two reads
        /// after an edge refused, and the second attempt's close part.
        fn most(step_us: u64) -> u32 {
            let reads = seldom_most(step_us) + 2 * close_most(step_us);
            reads * SECONDS_BYTES + 2 * REGISTERS_BYTES
        }

        /// The search's bytes before its edge, the registers' after it
        /// left out, within [`most`].
        fn on_time(ran: &Ran) {
            let after = match ran.next {
                Next::Found(_) => 2 * REGISTERS_BYTES,
                _ => 0,
            };
            assert!(ran.search.bytes - after <= most(STEP_US));
            assert!(ran.search.seldom <= seldom_most(STEP_US));
        }

        /// The phases of the chip's first edge after the start, every
        /// `step` µs, up to the longest second.
        fn phases(step: usize) -> impl Iterator<Item = u64> {
            (1..span_most_us(1)).step_by(step)
        }

        const START_US: u64 = 5_000;

        /// The figures the specification states.
        #[test]
        fn the_search_s_figures() {
            assert_eq!(STEP_US, 23_000);
            assert_eq!(TOLERANCE_US, 600);
            assert_eq!((span_least_us(1), span_most_us(1)), (995_400, 1_004_600));
            assert_eq!(seldom_most(STEP_US), 45);
            assert_eq!(close_us(STEP_US), 34_800);
            assert_eq!(close_most(STEP_US), 70);
            assert_eq!(most(STEP_US), 764);
            assert_eq!(ATTEMPT_US, 2_021_280);
            assert_eq!(SECOND_MOST_US, span_most_us(1));
        }

        /// An edge at every phase, the next a nominal second on, the chip
        /// advancing as measured or not at all: found on the first attempt,
        /// within a read or two, and within a whole attempt.
        #[test]
        fn an_edge_at_any_phase_is_found_at_once() {
            for advance in [0, ADVANCE_US] {
                for phase in phases(997) {
                    let mut chip = Chip::new(START_US + phase, &[]).advancing(advance);
                    let c = chip.count(START_US);
                    let ran = run(&mut chip, START_US, &mut Faults::none());
                    let e = found(&chip, &ran, 1);
                    assert!(u64::from(e.half_us) <= READ_US + 10, "{e:?}");
                    assert_eq!(e.c, c + 2, "the edge after the seldom part's");
                    assert!(ran.search.close < close_most(STEP_US), "{phase}");
                    assert!(ran.took_us <= ATTEMPT_US, "{phase}: {}", ran.took_us);
                    on_time(&ran);
                }
            }
        }

        /// The second after the seldom part's edge as short and as long as
        /// the rate and `W` allow: found on the first attempt.
        #[test]
        fn a_second_that_strays_by_the_most_is_found() {
            for advance in [0, ADVANCE_US] {
                for second in [span_least_us(1), span_most_us(1)] {
                    for phase in phases(1_009) {
                        let mut chip = Chip::new(START_US + phase, &[second]).advancing(advance);
                        let c = chip.count(START_US);
                        let ran = run(&mut chip, START_US, &mut Faults::none());
                        assert_eq!(found(&chip, &ran, 1).c, c + 2, "{second} {phase}");
                        assert!(ran.took_us <= ATTEMPT_US);
                        on_time(&ran);
                    }
                }
            }
        }

        /// A seldom read late by 5, 10 or 20 ms, as a flash erase may hold
        /// it, with the edge in the late part of its window: the close
        /// part runs to the end of its own, wider window, and the edge is
        /// found on the first attempt.
        #[test]
        fn a_late_seldom_read_widens_its_close_part() {
            const LATE_READ: u32 = 10;
            let scheduled = START_US + u64::from(LATE_READ) * STEP_US;
            for advance in [0, ADVANCE_US] {
                for late in [5_000, 10_000, 20_000] {
                    for x in (1..late).step_by(97) {
                        let mut chip = Chip::new(scheduled + x, &[]).advancing(advance);
                        let c = chip.count(START_US);
                        let mut f = Faults::late(move |at| match at.seldom && at.i == LATE_READ {
                            true => late,
                            false => 0,
                        });
                        let ran = run(&mut chip, START_US, &mut f);
                        assert_eq!(found(&chip, &ran, 1).c, c + 2, "{late} {x}");
                    }
                }
            }
        }

        /// The first close part's wake late past its edge, in every phase:
        /// the attempt is lost at its first read, and the second finds the
        /// edge after.
        #[test]
        fn a_wake_after_the_edge_costs_the_attempt() {
            for advance in [0, ADVANCE_US] {
                for phase in phases(1_009) {
                    let mut chip = Chip::new(START_US + phase, &[]).advancing(advance);
                    let c = chip.count(START_US);
                    let mut f = Faults::late(|at| match at.first && at.attempt == 1 {
                        true => 40_000,
                        false => 0,
                    });
                    let ran = run(&mut chip, START_US, &mut f);
                    assert_eq!(found(&chip, &ran, 2).c, c + 3, "{advance} {phase}");
                }
            }
        }

        /// A close part's wake late by nearly the margin, its edge at the
        /// earliest it can come, the shortest second after an edge that
        /// fell right after the old read began, and the bytes since put it
        /// ahead: the attempt still finds it. Its plan counts those bytes;
        /// the margin is the wake's.
        #[test]
        fn a_wake_late_within_the_margin_keeps_the_attempt() {
            let late = MARGIN_US - 50;
            for phase in phases(STEP_US as usize) {
                // The first edge just after a seldom read's start.
                let mut chip = Chip::new(START_US + phase + 1, &[span_least_us(1)]);
                let c = chip.count(START_US);
                let mut f = Faults::late(move |at| match at.first {
                    true => late,
                    false => 0,
                });
                let ran = run(&mut chip, START_US, &mut f);
                assert_eq!(found(&chip, &ran, 1).c, c + 2, "{phase}");
            }
            // After an edge refused, the shortest second to the next.
            for phase in (0..STEP_US).step_by(37) {
                let seconds = [1_000_000, span_least_us(1)];
                let mut chip = Chip::new(START_US + 10 * STEP_US + phase, &seconds);
                let c = chip.count(START_US);
                let mut f = Faults::refusing(1);
                f.late = Box::new(move |at| match at.first && at.attempt == 2 {
                    true => late,
                    false => 0,
                });
                let ran = run(&mut chip, START_US, &mut f);
                assert_eq!(found(&chip, &ran, 2).c, c + 3, "{phase}");
            }
        }

        /// An edge refused once: the next is found after silence; refused
        /// twice, none.
        #[test]
        fn an_edge_refused_once_then_twice() {
            for phase in phases(7_919) {
                let mut chip = Chip::new(START_US + phase, &[]);
                let c = chip.count(START_US);
                let ran = run(&mut chip, START_US, &mut Faults::refusing(1));
                assert_eq!(found(&chip, &ran, 2).c, c + 3);
                on_time(&ran);
                let longest = ATTEMPT_US + span_most_us(1) + 2 * READ_US;
                assert!(ran.took_us <= longest, "{}", ran.took_us);
                let mut chip = Chip::new(START_US + phase, &[]);
                let ran = run(&mut chip, START_US, &mut Faults::refusing(2));
                assert_eq!(ran.next, Next::Failed(Failed::Refused));
                on_time(&ran);
            }
        }

        /// A close part's first read wrong by one, the target's old second
        /// read as the one before it, and the next read right: the change
        /// between them is no edge, and the attempt is lost, not taken.
        #[test]
        fn a_misread_at_a_close_part_s_first_read_places_no_edge() {
            for phase in phases(10_007) {
                let mut chip = Chip::new(START_US + phase, &[]);
                let c = chip.count(START_US);
                let mut f = Faults::none();
                f.misread = Box::new(|at, b| match at.first && at.attempt == 1 {
                    // 0x05 read as 0x04, 0x00 as 0x59.
                    true => bcd((u32::from(seconds(b).unwrap()) + 59) % 60),
                    false => b,
                });
                let ran = run(&mut chip, START_US, &mut f);
                assert_eq!(found(&chip, &ran, 2).c, c + 3, "{phase}");
            }
        }

        /// Seconds not BCD in a seldom read or a close read, and VL set in
        /// a seconds read or the registers: each costs the search at most
        /// an attempt or its reading, and gives no wrong edge.
        #[test]
        fn what_no_time_holds_costs_the_search_never_its_truth() {
            let mut found_any = [0; 4];
            for phase in phases(10_007) {
                let cases: [Faults; 4] = [
                    Faults {
                        misread: Box::new(|at, b| if at.seldom && at.i == 3 { 0x5A } else { b }),
                        ..Faults::none()
                    },
                    Faults {
                        misread: Box::new(|at, b| {
                            if !at.seldom && !at.first && at.attempt == 1 {
                                0xFA
                            } else {
                                b
                            }
                        }),
                        ..Faults::none()
                    },
                    Faults {
                        misread: Box::new(|_, b| b | 0x80),
                        ..Faults::none()
                    },
                    Faults {
                        registers: Box::new(|k, r, again| {
                            if k == 0 {
                                r.0[2] |= 0x80;
                                again.0[2] |= 0x80;
                            }
                        }),
                        ..Faults::none()
                    },
                ];
                for (k, mut f) in cases.into_iter().enumerate() {
                    let mut chip = Chip::new(START_US + phase, &[]);
                    let ran = run(&mut chip, START_US, &mut f);
                    if truthful(&chip, &ran).is_some() {
                        found_any[k] += 1;
                    }
                    // Not BCD in a close part, VL in the registers: refused.
                    if k == 1 || k == 3 {
                        assert_ne!(ran.search.attempts, 1, "{k} {phase}");
                    }
                }
            }
            // VL in a seconds read alone changes nothing: it is not the
            // seconds.
            assert_eq!(found_any[2], phases(10_007).count());
        }

        /// A pause of whole minutes between the new read and the registers'
        /// reads, which their seconds cannot show: refused, not an edge a
        /// minute off.
        #[test]
        fn a_minute_s_pause_before_the_registers_is_refused() {
            for stall_us in [60_000_000, 59_990_000] {
                for phase in phases(50_021) {
                    let mut chip = Chip::new(START_US + phase, &[]);
                    let mut f = Faults {
                        stall_us,
                        ..Faults::none()
                    };
                    let ran = run(&mut chip, START_US, &mut f);
                    truthful(&chip, &ran);
                    assert_ne!(ran.search.attempts, 1, "{stall_us} {phase}");
                }
            }
        }

        /// A chip that never ticks, as with STOP set: none, after the
        /// seldom part's reads alone.
        #[test]
        fn a_chip_that_never_ticks_gives_none() {
            let ran = run(&mut Chip::stopped(), START_US, &mut Faults::none());
            assert_eq!(ran.next, Next::Failed(Failed::NoEdge));
            assert_eq!(ran.search.bytes, seldom_most(STEP_US) * SECONDS_BYTES);
            assert!(ran.took_us < span_most_us(1) + STEP_US);
        }

        /// Reads late by what other tasks hold, now and then long: every
        /// edge found is the chip's, and nearly every search finds one.
        #[test]
        fn late_reads_cost_attempts_never_truth() {
            let mut state = 0x2545_f491_4f6c_dd1d_u64;
            let mut random = move || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let mut edges = 0;
            for _ in 0..2_000 {
                let phase = 1 + random() % span_most_us(1);
                let mut chip = Chip::new(START_US + phase, &[]);
                let mut draws = std::vec![];
                for _ in 0..400 {
                    draws.push(match random() % 100 {
                        0..=89 => random() % 200,
                        90..=97 => random() % 3_000,
                        _ => random() % 60_000,
                    });
                }
                let mut f = Faults::late(move |at| draws[at.i as usize % 400]);
                let ran = run(&mut chip, START_US, &mut f);
                edges += usize::from(truthful(&chip, &ran).is_some());
            }
            assert!((EDGES_LATE - 5..=2_000).contains(&edges), "{edges}");
        }

        /// How many of the 2 000 searches with late reads find an edge.
        const EDGES_LATE: usize = 2_000;
    }
}
