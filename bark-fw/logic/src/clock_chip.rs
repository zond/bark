//! The board's PCF8563 clock chip (U5) as its registers, and the mark the
//! console's probe keeps across a reset (`docs/clock-probe-2026-12-13.md`).
//! Register names, bits and sections are the PCF8563 datasheet's, Rev.
//! 11.1.

use core::fmt;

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

    /// The time, or none if a register holds what no time does.
    pub fn time(&self) -> Option<Time> {
        let r = &self.0;
        let year = 2000 + u16::from(bcd(r[8])?) + if r[7] & CENTURY != 0 { 100 } else { 0 };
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
}
