//! The page [`crate::layout::RECORD`]: the header of the image staged in
//! [`crate::layout::external::DFU`], written before the swap is asked for,
//! the loader's word once the image matches it, how the image came, and
//! the header of the image that ran when it was staged.
//!
//! The loader's word tells a swap yet to start, whose image it must check,
//! from one a power cut stopped half way, whose staged slot holds half of
//! each image and matches nothing.
//!
//! The running image finds its own header by its version ([`own`]): the
//! staged one's once a swap has put it in place, the second one's after a
//! swap back, so that a node whose new image failed serves its own again.

use crate::layout::RECORD;
use crate::{Header, HEADER_LEN};

/// Where the header starts in the page.
pub const HEADER_AT: u32 = 0;

/// Where the loader's word sits.
pub const CHECKED_AT: u32 = HEADER_LEN as u32;

/// The word once the loader has checked the image: every bit cleared, so
/// that a write a power cut stopped part way, which clears only some,
/// reads as unchecked, and the image is checked again.
pub const CHECKED: u32 = 0;

/// Where a bench loader's words sit (`crate::boot::cut`): for the swap,
/// then the swap back, the moment it drew and where the copy stopped. A
/// loader built without the bench leaves them erased.
pub const CUTS_AT: u32 = CHECKED_AT + 4;

/// Bytes of a bench loader's words: two for each of its two phases.
pub const CUTS_LEN: u32 = 16;

/// Where the word that says how the image came sits. Erased, a person
/// staged it and it confirms itself at its start; [`FROM_MESH`], it was
/// gathered over the mesh and confirms itself once it hears a node (spec
/// "Updates over the mesh").
pub const ORIGIN_AT: u32 = CUTS_AT + CUTS_LEN;

/// The word at [`ORIGIN_AT`] for an image gathered over the mesh, all bits
/// cleared as [`CHECKED`]. Written before the swap is asked for, so a write
/// a power cut stopped part way never reaches a trial.
pub const FROM_MESH: u32 = 0;

/// Where the header of the image that ran when the staged one was
/// recorded sits, erased if the page held none for it, as on a board
/// flashed without one. The loader checks it against the running slot
/// before the swap, striking its magic if the slot does not hash to it,
/// and checks the image a swap back puts in place against it before
/// starting it (`crate::boot`).
pub const RUNNING_AT: u32 = ORIGIN_AT + 4;

const _: () = assert!(RUNNING_AT + HEADER_LEN as u32 <= RECORD.len);
// Whole words of the internal flash (nRF52840 Product Specification, NVMC).
const _: () = assert!(RUNNING_AT.is_multiple_of(4));

/// The places of the page's two headers, the staged image's first.
pub const PLACES: [u32; 2] = [HEADER_AT, RUNNING_AT];

/// Whether `header` is the header of the image of `version`: how the
/// running image tells its own among the page's two ([`PLACES`]).
pub fn own(header: &[u8; HEADER_LEN], version: u32) -> bool {
    Header::decode(header).is_ok_and(|h| h.version == version)
}
