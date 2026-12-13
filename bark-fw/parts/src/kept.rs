//! The words kept in RAM across a reset that keeps the RAM
//! (`bark_fw_logic::kept`), in their region below every image's RAM
//! (`bark_image::layout::KEPT`).

use bark_fw_logic::kept::{Word, WORDS};
use bark_image::layout::KEPT;

const _: () = assert!(WORDS * 4 == KEPT.len as usize);

fn at(word: Word) -> *mut u32 {
    // SAFETY: KEPT is RAM outside every section of the image
    // (`bark_image::layout`), word-aligned, and `at` is within it.
    unsafe { (KEPT.start as *mut u32).add(word.at()) }
}

/// The two words of `word` as they are.
pub fn read(word: Word) -> [u32; 2] {
    // SAFETY: as in `at`; nothing else holds a reference to the region.
    unsafe { [at(word).read_volatile(), at(word).add(1).read_volatile()] }
}

/// Keep `value` as `word`, with its check.
pub fn write(word: Word, value: u32) {
    for (i, w) in word.seal(value).into_iter().enumerate() {
        // SAFETY: as in `read`.
        unsafe { at(word).add(i).write_volatile(w) };
    }
}

/// The value of `word`, if whole; then it is cleared, so that the next
/// boot finds it only if written again.
pub fn take(word: Word) -> Option<u32> {
    let value = word.open(read(word));
    // SAFETY: as in `read`.
    unsafe { at(word).add(1).write_volatile(0) };
    value
}
