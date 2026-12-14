//! What a reset leaves for the next boot to log (`bark-fw/README.md`,
//! "Hangs and faults"): the causes the chip records, and the record the
//! fault handler writes (`parts/src/fault.rs`).

use core::fmt;

/// The causes the nRF52840 records for the resets since the register was
/// last cleared, a set of bits (Product Specification, POWER, RESETREAS);
/// none is a power-on or brown-out reset, which clears the register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cause(pub u32);

/// RESETREAS's bits (Product Specification, POWER): the reset pin, the
/// watchdog, a soft reset (SYSRESETREQ), a lockup, and the wakes from
/// System OFF.
const PIN: u32 = 1 << 0;
const WATCHDOG: u32 = 1 << 1;
const SOFTWARE: u32 = 1 << 2;
const LOCKUP: u32 = 1 << 3;

const CAUSES: [(u32, &str); 9] = [
    (PIN, "pin"),
    (WATCHDOG, "watchdog"),
    (SOFTWARE, "software"),
    (LOCKUP, "lockup"),
    (1 << 16, "off-gpio"),
    (1 << 17, "off-lpcomp"),
    (1 << 18, "debug"),
    (1 << 19, "off-nfc"),
    (1 << 20, "off-vbus"),
];

impl Cause {
    /// Nothing bounds the time before this boot: a power-on or a
    /// brown-out, which leave no bit, may have cut a swap or a reboot and
    /// counts no time without power; and the reset button, the pin, may
    /// have held the board's bootloader, which a second press keeps
    /// waiting for a UF2 for as long as it is left.
    pub const fn untimed(self) -> bool {
        self.0 == 0 || self.0 & PIN != 0
    }

    /// A power-on or a brown-out, which leave no bit: the board's supply
    /// fell, and the clock chip's with it, which may then have counted
    /// slowly with VL clear (`docs/node.md`, "The board's clock chip").
    pub const fn power_lost(self) -> bool {
        self.0 == 0
    }

    /// The boot is a reboot of the node's own, which begins no burst
    /// (spec "Heartbeat"; `bark_proto::NodeFacts::own_reboot`): a soft
    /// reset, which the firmware asks for to reboot into a new image or
    /// its bootloader, and after a panic or a fault, and which the board's
    /// bootloader makes after a UF2 copy and the loader after a swap that
    /// failed; the watchdog; or a lockup. The loader jumps to the image
    /// after a swap, so an update's bit is the firmware's own. Not a
    /// power-on or brown-out, which leaves no bit; nor the reset button,
    /// the pin; nor a wake from System OFF, which the firmware never
    /// enters, so only a person or the power can end it.
    ///
    /// Every boot clears the bits first thing (`fault.rs`), so a reset
    /// loop begun at the button reads `pin` at its first boot and the
    /// loop's own bit after. `pin` reads beside a soft reset only when
    /// the bootloader or the loader reset the chip after the pin and
    /// before the firmware ran: a UF2 copied after a double tap, or a
    /// press of the button to leave the bootloader after a 1200-baud
    /// touch. Such a boot is taken for the node's own, and does not burst.
    pub const fn own(self) -> bool {
        self.0 & (WATCHDOG | SOFTWARE | LOCKUP) != 0
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut named = CAUSES.iter().filter(|(bit, _)| self.0 & bit != 0);
        match named.next() {
            None => f.write_str("power-on")?,
            Some((_, name)) => f.write_str(name)?,
        }
        for (_, name) in named {
            write!(f, "+{name}")?;
        }
        let known = CAUSES.iter().fold(0, |m, (bit, _)| m | bit);
        match self.0 & !known {
            0 => Ok(()),
            other => write!(f, "+0x{other:x}"),
        }
    }
}

/// A fault as its handler found it: the exception taken, what the
/// processor stacked as it took it, and the fault status registers
/// (Armv7-M Architecture Reference Manual, B1.5.6 and B3.2.15 to B3.2.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    /// The exception's number, VECTACTIVE: 3 for HardFault.
    pub exception: u32,
    /// The stacked PC, LR and xPSR; zero where no frame was read.
    pub pc: u32,
    pub lr: u32,
    pub xpsr: u32,
    pub cfsr: u32,
    pub hfsr: u32,
    /// The addresses, which mean something only when the CFSR's
    /// MMARVALID and BFARVALID say so.
    pub mmfar: u32,
    pub bfar: u32,
}

/// Words of a kept record: a mark, the fields, and a check.
pub const WORDS: usize = 10;

/// The record's first word, and with the check what keeps the RAM a
/// power-on leaves from reading as one.
const MARK: u32 = u32::from_le_bytes(*b"bark");

const MMARVALID: u32 = 1 << 7;
const BFARVALID: u32 = 1 << 15;

/// The CFSR's bits and the HFSR's, by their names in the Armv7-M
/// Architecture Reference Manual, B3.2.15 and B3.2.16.
const CFSR_BITS: [(u32, &str); 19] = [
    (1 << 0, "IACCVIOL"),
    (1 << 1, "DACCVIOL"),
    (1 << 3, "MUNSTKERR"),
    (1 << 4, "MSTKERR"),
    (1 << 5, "MLSPERR"),
    (MMARVALID, "MMARVALID"),
    (1 << 8, "IBUSERR"),
    (1 << 9, "PRECISERR"),
    (1 << 10, "IMPRECISERR"),
    (1 << 11, "UNSTKERR"),
    (1 << 12, "STKERR"),
    (1 << 13, "LSPERR"),
    (BFARVALID, "BFARVALID"),
    (1 << 16, "UNDEFINSTR"),
    (1 << 17, "INVSTATE"),
    (1 << 18, "INVPC"),
    (1 << 19, "NOCP"),
    (1 << 24, "UNALIGNED"),
    (1 << 25, "DIVBYZERO"),
];
const HFSR_BITS: [(u32, &str); 3] = [
    (1 << 1, "VECTTBL"),
    (1 << 30, "FORCED"),
    (1 << 31, "DEBUGEVT"),
];

impl Fault {
    /// The record as it is kept.
    pub const fn words(&self) -> [u32; WORDS] {
        let mut w = [
            MARK,
            self.exception,
            self.pc,
            self.lr,
            self.xpsr,
            self.cfsr,
            self.hfsr,
            self.mmfar,
            self.bfar,
            0,
        ];
        w[WORDS - 1] = check(&w);
        w
    }

    /// The fault a kept record holds, if `w` is one.
    pub fn read(w: &[u32; WORDS]) -> Option<Fault> {
        if w[0] != MARK || w[WORDS - 1] != check(w) {
            return None;
        }
        Some(Fault {
            exception: w[1],
            pc: w[2],
            lr: w[3],
            xpsr: w[4],
            cfsr: w[5],
            hfsr: w[6],
            mmfar: w[7],
            bfar: w[8],
        })
    }
}

/// The words before the last folded, inverted so that a record of zeros
/// fails it.
const fn check(w: &[u32; WORDS]) -> u32 {
    let mut c = 0;
    let mut i = 0;
    while i < WORDS - 1 {
        c ^= w[i].rotate_left(i as u32);
        i += 1;
    }
    !c
}

fn bits(f: &mut fmt::Formatter<'_>, value: u32, names: &[(u32, &str)]) -> fmt::Result {
    for (bit, name) in names {
        if value & bit != 0 {
            write!(f, " {name}")?;
        }
    }
    Ok(())
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.exception {
            2 => f.write_str("NMI")?,
            3 => f.write_str("HardFault")?,
            4 => f.write_str("MemManage")?,
            5 => f.write_str("BusFault")?,
            6 => f.write_str("UsageFault")?,
            11 => f.write_str("SVCall")?,
            12 => f.write_str("DebugMonitor")?,
            14 => f.write_str("PendSV")?,
            15 => f.write_str("SysTick")?,
            n if n >= 16 => write!(f, "interrupt {} unhandled", n - 16)?,
            n => write!(f, "exception {n}")?,
        }
        write!(
            f,
            " pc=0x{:08x} lr=0x{:08x} xpsr=0x{:08x} cfsr=0x{:08x}",
            self.pc, self.lr, self.xpsr, self.cfsr
        )?;
        bits(f, self.cfsr, &CFSR_BITS)?;
        write!(f, " hfsr=0x{:08x}", self.hfsr)?;
        bits(f, self.hfsr, &HFSR_BITS)?;
        if self.cfsr & MMARVALID != 0 {
            write!(f, " mmfar=0x{:08x}", self.mmfar)?;
        }
        if self.cfsr & BFARVALID != 0 {
            write!(f, " bfar=0x{:08x}", self.bfar)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reboot_of_its_own_is_told_from_a_persons_boot() {
        // Power-on or brown-out, the reset button, a wake from System OFF.
        for bits in [0, PIN, 1 << 16, 1 << 18, 1 << 20, PIN | 1 << 20] {
            assert!(!Cause(bits).own(), "{}", Cause(bits));
        }
        // A reboot it asked for, into a new image or after a panic or a
        // fault, and the bootloader's or the loader's soft reset; the
        // watchdog; a lockup; and a soft reset after the button's, before
        // the firmware ran.
        for bits in [
            SOFTWARE,
            WATCHDOG,
            LOCKUP,
            WATCHDOG | SOFTWARE,
            LOCKUP | SOFTWARE,
            PIN | SOFTWARE,
            PIN | WATCHDOG,
        ] {
            assert!(Cause(bits).own(), "{}", Cause(bits));
        }
    }

    #[test]
    fn reset_causes_are_named() {
        let s = |bits| Cause(bits).to_string();
        assert_eq!(s(0), "power-on");
        assert_eq!(s(1 << 1), "watchdog");
        assert_eq!(s(1 << 2 | 1 << 3), "software+lockup");
        assert_eq!(s(1 << 0 | 1 << 8), "pin+0x100");
    }

    const BUS: Fault = Fault {
        exception: 3,
        pc: 0x0001_2345,
        lr: 0x0001_0001,
        xpsr: 0x6100_0000,
        cfsr: 1 << 9 | BFARVALID,
        hfsr: 1 << 30,
        mmfar: 0xE000_EDF8,
        bfar: 0x2004_0000,
    };

    #[test]
    fn a_kept_record_reads_back() {
        assert_eq!(Fault::read(&BUS.words()), Some(BUS));
    }

    #[test]
    fn what_is_not_a_record_is_not_read() {
        assert_eq!(Fault::read(&[0; WORDS]), None);
        assert_eq!(Fault::read(&[u32::MAX; WORDS]), None);
        // A record cleared at its boot, as `fault.rs` clears it.
        let mut w = BUS.words();
        w[0] = 0;
        assert_eq!(Fault::read(&w), None);
        // Any one word changed.
        for i in 1..WORDS {
            let mut w = BUS.words();
            w[i] ^= 1 << 5;
            assert_eq!(Fault::read(&w), None, "word {i}");
        }
    }

    #[test]
    fn a_fault_names_its_bits_and_valid_addresses() {
        assert_eq!(
            BUS.to_string(),
            "HardFault pc=0x00012345 lr=0x00010001 xpsr=0x61000000 cfsr=0x00008200 \
             PRECISERR BFARVALID hfsr=0x40000000 FORCED bfar=0x20040000"
        );
        let undefined = Fault {
            cfsr: 1 << 16,
            ..BUS
        };
        assert_eq!(
            undefined.to_string(),
            "HardFault pc=0x00012345 lr=0x00010001 xpsr=0x61000000 cfsr=0x00010000 \
             UNDEFINSTR hfsr=0x40000000 FORCED"
        );
        let stray = Fault {
            exception: 16 + 7,
            pc: 0,
            lr: 0,
            xpsr: 0,
            cfsr: 0,
            hfsr: 0,
            ..BUS
        };
        assert!(stray
            .to_string()
            .starts_with("interrupt 7 unhandled pc=0x00000000"));
    }
}
