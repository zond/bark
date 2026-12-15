//! A ZD25WQ16B in RAM, at the level of the bytes on its bus: it acts on
//! a command when CS# rises, as the chip does, and ignores what the
//! datasheet says it ignores, so that a driver which skips a wait or a
//! Write Enable reads or writes nothing. Its supply can be cut, at once or
//! after some bytes on the bus, and given back, by hand or some bytes
//! later: a cut chip drives nothing, so DO reads as its pull leaves it, a
//! program or an erase under way is left half done, and a chip back
//! within a command ignores the rest of it, as it saw it from no start.

use std::vec;
use std::vec::Vec;

use super::*;

/// Microseconds a byte takes on the bus, eight clocks at about 4 MHz.
const BYTE_US: u64 = 2;

#[derive(Clone)]
pub(crate) struct Fake {
    pub mem: Vec<u8>,
    /// Microseconds since the supply came up.
    pub now: u64,
    /// No chip on the bus, or none powered: DO is never driven.
    pub absent: bool,
    /// What DO reads while the chip drives nothing: low through the
    /// board's pull-down.
    pub floating: u8,
    /// Bytes on the bus until the supply is cut, if it is to be.
    pub fuse: Option<u64>,
    /// Bytes on the bus from the cut until the supply is back, if it is
    /// to come back by itself.
    pub back: Option<u64>,
    /// Back within a command: it ignores the rest of it.
    deaf: bool,
    /// Times the supply was cut.
    pub cuts: u32,
    /// Bytes on the bus until a sag of the supply too small to reset the
    /// chip flips the lowest bit of the byte it then sends: it answers
    /// throughout, and keeps its write enable latch.
    pub sag: Option<u64>,
    /// Programs and erases take a quarter of their typical time, as a
    /// fast chip's may.
    pub fast: bool,
    /// Bytes on the bus since the supply came up.
    pub bytes: u64,
    /// The program's or the erase's bytes as they were before it, while it
    /// runs: a cut leaves the second half of them so.
    before: Option<(usize, Vec<u8>)>,
    asleep: bool,
    /// Commands before this are ignored: tRES1 after a Release.
    ready_at: u64,
    write_enabled: bool,
    busy_until: u64,
    selected: bool,
    command: Vec<u8>,
    /// Commands the chip ignored.
    pub ignored: u32,
    /// Programs and erases done.
    pub programs: u32,
    pub erases: u32,
}

impl Fake {
    /// A chip just powered, erased.
    pub fn new() -> Fake {
        Fake {
            mem: vec![0xff; CAPACITY as usize],
            now: 0,
            absent: false,
            floating: 0,
            fuse: None,
            back: None,
            deaf: false,
            cuts: 0,
            sag: None,
            fast: false,
            bytes: 0,
            before: None,
            asleep: false,
            ready_at: VSL_US as u64,
            write_enabled: false,
            busy_until: 0,
            selected: false,
            command: Vec::new(),
            ignored: 0,
            programs: 0,
            erases: 0,
        }
    }

    pub fn asleep(&self) -> bool {
        self.asleep
    }

    /// The supply cut: the chip answers nothing, and the program or erase
    /// under way stops half done.
    pub fn cut(&mut self) {
        self.absent = true;
        self.cuts += 1;
        self.fuse = None;
        if let Some((at, before)) = self.before.take() {
            if self.busy() {
                let half = before.len() / 2;
                self.mem[at + half..at + before.len()].copy_from_slice(&before[half..]);
            }
        }
        self.busy_until = 0;
    }

    /// The supply back, the chip in standby as at its power-up, what it
    /// holds kept.
    pub fn restore(&mut self) {
        self.absent = false;
        self.back = None;
        self.deaf = self.selected;
        self.command.clear();
        self.asleep = false;
        self.write_enabled = false;
        self.busy_until = 0;
        self.ready_at = self.now + VSL_US as u64;
    }

    /// The write under way never ends.
    pub fn stall(&mut self) {
        self.busy_until = u64::MAX;
    }

    fn pace(&self, typ_us: u32) -> u64 {
        u64::from(typ_us) / if self.fast { 4 } else { 1 }
    }

    fn busy(&self) -> bool {
        self.now < self.busy_until
    }

    /// Whether the chip takes the command under way.
    fn listening(&self) -> bool {
        !self.absent && !self.asleep && self.now >= self.ready_at
    }

    fn address(&self) -> u32 {
        u32::from_be_bytes([0, self.command[1], self.command[2], self.command[3]])
    }

    /// What DO carries during the next byte; when the chip drives
    /// nothing, as its pull leaves it.
    pub fn out(&self) -> u8 {
        if self.absent || self.deaf || !self.selected || !self.listening() {
            return self.floating;
        }
        let n = self.command.len();
        match self.command.first() {
            Some(&READ_STATUS) => u8::from(self.busy()) | u8::from(self.write_enabled) << 1,
            Some(&READ_ID) if !self.busy() && (1..=3).contains(&n) => JEDEC_ID[n - 1],
            Some(&READ) if !self.busy() && n >= 4 => {
                self.mem[(self.address() as usize + n - 4) % CAPACITY as usize]
            }
            _ => self.floating,
        }
    }

    pub fn select(&mut self) {
        self.selected = true;
        self.deaf = false;
        self.command.clear();
    }

    pub fn take(&mut self, byte: u8) {
        if self.selected {
            self.command.push(byte);
        }
        self.now += BYTE_US;
        self.bytes += 1;
        if let Some(n) = self.fuse {
            match n {
                0 => self.cut(),
                _ => self.fuse = Some(n - 1),
            }
        } else if let Some(n) = self.back.filter(|_| self.absent) {
            match n {
                0 => self.restore(),
                _ => self.back = Some(n - 1),
            }
        }
    }

    pub fn deselect(&mut self) {
        let was = core::mem::replace(&mut self.selected, false);
        let Some(&op) = self.command.first() else {
            return;
        };
        if self.absent || self.deaf || !was {
            return;
        }
        if self.asleep {
            match op == RELEASE && self.command.len() == 1 {
                true => {
                    self.asleep = false;
                    self.ready_at = self.now + RES1_US as u64;
                }
                false => self.ignored += 1,
            }
            return;
        }
        if self.now < self.ready_at || (self.busy() && op != READ_STATUS) {
            self.ignored += 1;
            return;
        }
        match op {
            WRITE_ENABLE => self.write_enabled = true,
            WRITE_DISABLE => self.write_enabled = false,
            PAGE_PROGRAM if self.write_enabled && self.command.len() > 4 => {
                let page = self.address() & !(PROGRAM_PAGE - 1);
                let mut at = self.address();
                let len = (self.command.len() - 4).min(PROGRAM_PAGE as usize);
                // A program within a page from its address, as the driver
                // sends; one that wraps keeps no half to cut.
                let start = at as usize;
                self.before = (start + len <= (page + PROGRAM_PAGE) as usize)
                    .then(|| (start, self.mem[start..start + len].to_vec()));
                for &b in &self.command[4..] {
                    self.mem[at as usize] &= b;
                    at = page + (at + 1) % PROGRAM_PAGE;
                }
                self.write_enabled = false;
                self.busy_until = self.now + self.pace(PROGRAM_TYP_US);
                self.programs += 1;
            }
            SECTOR_ERASE if self.write_enabled && self.command.len() == 4 => {
                let at = (self.address() & !(SECTOR - 1)) as usize;
                self.before = Some((at, self.mem[at..at + SECTOR as usize].to_vec()));
                self.mem[at..at + SECTOR as usize].fill(0xff);
                self.write_enabled = false;
                self.busy_until = self.now + self.pace(ERASE_TYP_US);
                self.erases += 1;
            }
            PAGE_PROGRAM | SECTOR_ERASE => self.ignored += 1,
            DEEP_POWER_DOWN => self.asleep = true,
            _ => {}
        }
    }
}

impl Bus for Fake {
    fn select(&mut self) {
        Fake::select(self)
    }

    fn deselect(&mut self) {
        Fake::deselect(self)
    }

    fn transfer(&mut self, out: u8) -> u8 {
        let mut back = self.out();
        match self.sag {
            Some(0) => {
                back ^= 1;
                self.sag = None;
            }
            Some(n) => self.sag = Some(n - 1),
            None => {}
        }
        self.take(out);
        back
    }

    fn delay_us(&mut self, us: u32) {
        self.now += u64::from(us);
    }
}

/// A chip on a fake bus, initialised.
pub(crate) fn chip() -> Chip<Fake> {
    let mut c = Chip::new(Fake::new());
    c.init().unwrap();
    c
}

impl Chip<Fake> {
    pub(crate) fn fake(&mut self) -> &mut Fake {
        &mut self.bus
    }
}
