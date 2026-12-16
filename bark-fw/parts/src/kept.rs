//! The words kept in RAM across a reset that keeps the RAM
//! (`bark_image::kept`, `bark_fw_logic::kept`), in their region below
//! every image's RAM (`bark_image::layout::KEPT`).

use bark_fw_logic::kept::{Kept, Word, WORDS};
use bark_fw_logic::reset::Cause;
use bark_image::layout::KEPT;

/// The region's word `i`.
fn word_at(i: usize) -> *mut u32 {
    debug_assert!(i < WORDS);
    // SAFETY: KEPT is RAM outside every section of the image
    // (`bark_image::layout`), word-aligned, and `i` is within it.
    unsafe { (KEPT.start as *mut u32).add(i) }
}

fn at(word: Word) -> *mut u32 {
    word_at(word.at())
}

/// The two words of `word` as they are.
pub fn read(word: Word) -> [u32; 2] {
    // SAFETY: within the region (`word_at`); nothing else holds a
    // reference to it.
    unsafe { [at(word).read_volatile(), at(word).add(1).read_volatile()] }
}

/// Keep `value` as `word`, with its check.
pub fn write(word: Word, value: u32) {
    for (i, w) in word.seal(value).into_iter().enumerate() {
        // SAFETY: as in `read`.
        unsafe { at(word).add(i).write_volatile(w) };
    }
}

/// `word`'s value, if it passes its check; then the check cleared, so
/// that the next reader finds no word.
pub fn take(word: Word) -> Option<u32> {
    let value = word.open(read(word));
    // SAFETY: as in `read`.
    unsafe { at(word).add(1).write_volatile(0) };
    value
}

/// What the region kept, at a boot of `cause` (`bark_fw_logic::kept::at_boot`).
pub fn at_boot(cause: Cause) -> Kept {
    let mut region = [0; WORDS];
    for (i, w) in region.iter_mut().enumerate() {
        // SAFETY: as in `read`.
        *w = unsafe { word_at(i).read_volatile() };
    }
    let kept = bark_fw_logic::kept::at_boot(cause, &mut region);
    for (i, w) in region.into_iter().enumerate() {
        // SAFETY: as in `read`.
        unsafe { word_at(i).write_volatile(w) };
    }
    kept
}
