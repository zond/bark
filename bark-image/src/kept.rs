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
    /// The loader's work since the firmware last ran beyond the one swap
    /// or swap back the firmware can bound: each reset the loader made,
    /// and a new image swapped in again after a swap back
    /// (`crate::boot::Boot::KeptNew`), counted. Written by the loader,
    /// cleared as the firmware's next boot reads it.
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

/// The loader's count with one more of its passes: a reset it makes, or a
/// new image swapped in again ([`Word::Loader`]), from the words as they
/// are.
pub const fn one_more(words: [u32; 2]) -> [u32; 2] {
    let n = match Word::Loader.open(words) {
        Some(n) => n.saturating_add(1),
        None => 1,
    };
    Word::Loader.seal(n)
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
}
