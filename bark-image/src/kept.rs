//! The words kept in RAM across a reset that keeps the RAM, in their
//! region below every image's RAM ([`crate::layout::KEPT`]): the
//! firmware's, and the loader's count of its own work
//! (`docs/node.md`, "Across a reset").
//!
//! Each is a value and its check, so that RAM a reset did not keep, or
//! that something else wrote, is taken as no word at all.

/// Words in the region: each of [`Word`]'s value and check.
pub const WORDS: usize = 6;

/// A value kept in the region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// The duty bucket's level, µs, written after each event the core is
    /// told (`bark_fw_logic::kept::handle`).
    Bucket,
    /// The µs from taking what a reboot into a new image keeps to the
    /// reset, written last before a reset the node asks for and cleared
    /// as the next boot reads it.
    Mark,
    /// The loader's passes since an image last ran beyond the one swap or
    /// swap back the firmware can bound: each that ended in a reset, its
    /// own or the watchdog's it waited for ([`acts`]), and one that
    /// refused the staged image, started the new one again without the
    /// chip, or kept it after a swap back (`crate::boot::Boot`).
    /// Written by the loader, cleared as the next image's boot reads it.
    Loader,
}

impl Word {
    /// Its first word from the region's start; its check follows.
    pub const fn at(self) -> usize {
        match self {
            Word::Bucket => 0,
            Word::Mark => 2,
            Word::Loader => 4,
        }
    }

    /// What its check is taken against, so that one's value and check do
    /// not pass for another's: its name in ASCII.
    const fn kind(self) -> u32 {
        u32::from_be_bytes(match self {
            Word::Bucket => *b"buck",
            Word::Mark => *b"mark",
            Word::Loader => *b"load",
        })
    }

    /// `value` and its check. The check is the complement with the kind's
    /// bits flipped, so RAM all zeros or all ones fails it.
    pub const fn seal(self, value: u32) -> [u32; 2] {
        [value, !value ^ self.kind()]
    }

    /// The value of `words`, if they pass the check.
    pub const fn open(self, words: [u32; 2]) -> Option<u32> {
        if words[1] == !words[0] ^ self.kind() {
            Some(words[0])
        } else {
            None
        }
    }
}

const _: () = assert!(
    Word::Bucket.at() + 2 == Word::Mark.at()
        && Word::Mark.at() + 2 == Word::Loader.at()
        && Word::Loader.at() + 2 == WORDS
        && WORDS * 4 == crate::layout::KEPT.len as usize
);

/// The loader's count with one more of its passes ([`Word::Loader`]),
/// from the words as they are: from 1 if they fail their check, as after
/// a power-up, and held at the most a word holds.
pub const fn one_more(words: [u32; 2]) -> [u32; 2] {
    let n = match Word::Loader.open(words) {
        Some(n) => n.saturating_add(1),
        None => 1,
    };
    Word::Loader.seal(n)
}

/// The passes after which the loader's tries come no further apart: the
/// largest power of two of [`crate::TRIAL_SECONDS`], the watchdog's time,
/// within a day, 128 passes, 21.3 h. A chip that answers again, or one a
/// person mends, is taken up within that; and the one page of the slot a
/// try may erase ([`acts`]) meets some 420 erases a year, its 10 000
/// cycles (nRF52840 Product Specification, NVMC, endurance) in 24 years.
pub const SPREAD: u32 = 1 << (DAY_SECONDS / crate::TRIAL_SECONDS).ilog2();

const DAY_SECONDS: u32 = 24 * 60 * 60;

/// The longest the loader waits between its tries, s: [`SPREAD`]
/// watchdog periods, 76 800 s, 21.3 h. The firmware spaces what it tries
/// again after a fault of the flash by the same.
pub const SPREAD_S: u32 = SPREAD * crate::TRIAL_SECONDS;

/// Whether the loader tries its work at a pass that finds `words` as its
/// count ([`Word::Loader`]): at the first pass, then after 1, 2, 4, ...
/// passes up to [`SPREAD`], then after every [`SPREAD`]. At the others it
/// touches no flash and waits for the watchdog's reset, so that a flash
/// that keeps failing is tried after waits that double, each costing at
/// most one erase of a page of the slot, where embassy-boot begins a copy
/// again, and of a sector of the external flash.
pub const fn acts(words: [u32; 2]) -> bool {
    match Word::Loader.open(words) {
        None | Some(0) => true,
        Some(n) if n < SPREAD => n.is_power_of_two(),
        Some(n) => n.is_multiple_of(SPREAD),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loader counts from no word, or one that fails its check, and
    /// stops at the most a word holds.
    #[test]
    fn the_loader_counts_its_passes() {
        assert_eq!(Word::Loader.open(one_more([0, 0])), Some(1));
        assert_eq!(Word::Loader.open(one_more(Word::Mark.seal(7))), Some(1));
        assert_eq!(Word::Loader.open(one_more(Word::Loader.seal(1))), Some(2));
        let full = Word::Loader.seal(u32::MAX);
        assert_eq!(Word::Loader.open(one_more(full)), Some(u32::MAX));
    }

    /// The loader tries at the first pass and after 1, 2, 4, ..., 128
    /// passes, then every 128; some 420 tries in a year of passes ended by
    /// the watchdog.
    #[test]
    fn the_loader_tries_ever_further_apart() {
        assert_eq!(SPREAD, 128);
        assert!(acts([0, 0]));
        let tries = |to: u32| (1..to).filter(|&n| acts(Word::Loader.seal(n))).count();
        assert_eq!(tries(SPREAD + 1), 8);
        assert!(acts(Word::Loader.seal(3 * SPREAD)));
        assert!(!acts(Word::Loader.seal(3 * SPREAD + 64)));
        let year = 365 * DAY_SECONDS / crate::TRIAL_SECONDS;
        assert_eq!(1 + tries(year), 418);
    }
}
