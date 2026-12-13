//! The words the node keeps in RAM across a reset that keeps the RAM
//! (`docs/node.md`, "Across a reset"; `bark_image::layout::KEPT`): the
//! duty bucket's level, and the mark a reset the node asks for leaves.
//!
//! Each is a value and its check, so that RAM a reset did not keep, or
//! that something else wrote, is taken as no word at all.

use crate::reset::Cause;

/// Words in the region: each of [`Word`]'s value and check.
pub const WORDS: usize = 4;

/// A value kept in the region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// The duty bucket's level, µs, written after each step of the driver.
    Bucket,
    /// The µs from taking what a reboot into a new image keeps to the
    /// reset, written last before a reset the node asks for and cleared
    /// as the next boot reads it.
    Mark,
}

impl Word {
    /// Its first word from the region's start; its check follows.
    pub const fn at(self) -> usize {
        match self {
            Word::Bucket => 0,
            Word::Mark => 2,
        }
    }

    /// What its check is taken against, so that one's value and check do
    /// not pass for the other's: its name in ASCII.
    const fn kind(self) -> u32 {
        u32::from_be_bytes(match self {
            Word::Bucket => *b"buck",
            Word::Mark => *b"mark",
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

const _: () = assert!(Word::Mark.at() + 2 == WORDS && Word::Bucket.at() + 2 == Word::Mark.at());

/// The bucket's level kept, µs, at a boot of `cause` with `words`: none
/// after a power-on or a brown-out, which leaves no cause and need not
/// keep the RAM, so that the bucket starts full (spec "Duty cycle cap"),
/// nor for words that fail their check. The core takes no more than its
/// depth.
pub const fn bucket(cause: Cause, words: [u32; 2]) -> Option<u32> {
    if cause.0 == 0 {
        return None;
    }
    Word::Bucket.open(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_read_back_as_written() {
        for v in [0, 1, 6_000_000, u32::MAX] {
            assert_eq!(Word::Bucket.open(Word::Bucket.seal(v)), Some(v));
            assert_eq!(Word::Mark.open(Word::Mark.seal(v)), Some(v));
        }
    }

    #[test]
    fn a_corrupt_word_erased_ram_or_the_others_is_no_word() {
        let mut w = Word::Bucket.seal(250_000);
        w[0] ^= 1 << 7;
        assert_eq!(Word::Bucket.open(w), None);
        assert_eq!(Word::Bucket.open([0, 0]), None);
        assert_eq!(Word::Mark.open([u32::MAX, u32::MAX]), None);
        assert_eq!(Word::Bucket.open(Word::Mark.seal(5)), None);
        assert_eq!(Word::Mark.open(Word::Bucket.seal(5)), None);
    }

    /// A power-on or a brown-out starts full whatever the RAM holds; a
    /// reset with a cause takes the level kept, if whole.
    #[test]
    fn the_bucket_is_full_after_a_power_on_alone() {
        let w = Word::Bucket.seal(250_000);
        assert_eq!(bucket(Cause(0), w), None);
        for bit in 0..4 {
            assert_eq!(bucket(Cause(1 << bit), w), Some(250_000));
        }
        assert_eq!(bucket(Cause(1 << 2), [0, 0]), None);
    }
}
