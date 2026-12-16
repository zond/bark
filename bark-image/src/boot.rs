//! Both sides of a swap: what the loader does at each boot ([`prepare`]),
//! and what the application does to stage an image ([`Stager`]) and to
//! keep the one it runs ([`start`], [`confirm`])
//! (spec "Updates over the mesh").
//!
//! The swap is `embassy_boot::BootLoader::prepare_boot`: it swaps
//! [`ACTIVE`] and [`DFU`] a page at a time, marking each copy done in the
//! state page only once it is whole, so a power cut is taken up again from
//! the copy it stopped; an image not confirmed by the next boot is swapped
//! back the same way. This module adds the check of the staged image
//! against the header in [`RECORD`] before the swap starts, and of the
//! image a swap or a swap back leaves in [`ACTIVE`] before it starts:
//! a copy can go wrong without a flash reporting it, through a sag in
//! the external flash's supply too small to reset it
//! (`docs/chip-silent-2026-12-15.md`).

use core::cell::RefCell;

use embassy_boot::{
    AlignedBuffer, BlockingFirmwareState, BootError, BootLoader, BootLoaderConfig, FirmwareState,
    FirmwareUpdaterError, State,
};
use embassy_embedded_hal::adapter::BlockingAsync;
use embassy_embedded_hal::flash::partition::BlockingPartition;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embedded_storage::nor_flash::{NorFlash, NorFlashErrorKind, ReadNorFlash};
use embedded_storage_async::nor_flash::NorFlash as AsyncNorFlash;
use sha2::{Digest, Sha256};

use crate::layout::external::DFU;
use crate::layout::{Region, ACTIVE, PAGE, RECORD, STATE};
use crate::record::{
    self, CHECKED, CHECKED_AT, FROM_MESH, HEADER_AT, ORIGIN_AT, PLACES, RUNNING_AT,
};
use crate::sign::{self, Key, SignatureError, KEYS};
use crate::{Header, HeaderError, HASH_LEN, HEADER_LEN, MAGIC};

/// The flash, shared by the partitions that each see one region of it.
pub type Shared<F> = Mutex<NoopRawMutex, RefCell<F>>;

/// One region of a shared blocking flash.
pub type Part<'a, F> = BlockingPartition<'a, NoopRawMutex, F>;

pub(crate) fn part<F: NorFlash>(flash: &Shared<F>, r: Region) -> Part<'_, F> {
    BlockingPartition::new(flash, r.start, r.len)
}

/// The flash failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashError(pub NorFlashErrorKind);

impl From<BootError> for FlashError {
    fn from(e: BootError) -> Self {
        match e {
            BootError::Flash(kind) => FlashError(kind),
            BootError::BadMagic => FlashError(NorFlashErrorKind::Other),
        }
    }
}

impl From<FirmwareUpdaterError> for FlashError {
    fn from(e: FirmwareUpdaterError) -> Self {
        match e {
            FirmwareUpdaterError::Flash(kind) => FlashError(kind),
            _ => FlashError(NorFlashErrorKind::Other),
        }
    }
}

pub(crate) fn flash_error<E: embedded_storage::nor_flash::NorFlashError>(e: E) -> FlashError {
    FlashError(e.kind())
}

/// The state page's word, as embassy-boot reads it.
fn state<F: NorFlash>(flash: &Shared<F>) -> Result<State, FlashError> {
    let mut word = AlignedBuffer([0u8; 4]);
    Ok(BlockingFirmwareState::new(part(flash, STATE), &mut word.0).get_state()?)
}

/// Whether a swap is asked for, under way, or to be undone.
pub fn swap_requested<F: NorFlash>(flash: &Shared<F>) -> Result<bool, FlashError> {
    Ok(state(flash)? == State::Swap)
}

/// Whether a swap back put the previous image in place, which has not
/// yet started ([`start`] ends this).
pub fn swapped_back<F: NorFlash>(flash: &Shared<F>) -> Result<bool, FlashError> {
    Ok(state(flash)? == State::Revert)
}

/// Whether the loader has work at this boot ([`prepare`]): a swap is
/// asked for, under way or to be undone, or one was undone and the image
/// back has not started. These are the boots on which it arms the
/// watchdog and powers the external flash.
pub fn swap_pending<F: NorFlash>(flash: &Shared<F>) -> Result<bool, FlashError> {
    Ok(matches!(state(flash)?, State::Swap | State::Revert))
}

/// What the loader did at this boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boot {
    /// Nothing: the running image boots.
    Normal,
    /// Swapped in the staged image, which must now confirm itself.
    Trial,
    /// Swapped the previous image back, the new one not having confirmed.
    Reverted,
    /// Swapped in the staged image, which then did not hash to its
    /// header: the swap copied it wrongly, and the previous image was
    /// swapped back at once, never having started it.
    BadCopy,
    /// The image a swap back put in place does not hash to the header the
    /// record kept for it, and the new image is whole neither in the slot
    /// nor on the external flash, or the chip did not answer: nothing
    /// whole is left to start. The loader starts nothing and resets, at
    /// every boot, until the chip answers or a person loads an image
    /// through the board's bootloader.
    BackNotWhole,
    /// The image a swap back put in place does not hash to the header the
    /// record kept for it, or the slot holds the new image whole: the new
    /// image, whole in the slot or swapped in again from the external
    /// flash, is kept ([`back`]).
    KeptNew,
    /// Refused the staged image and boots the running one.
    Refused(Refusal),
    /// Boots the image a swap put in place, again on trial: the swap back
    /// needs the external flash, which did not answer.
    NotBack,
}

/// Why the loader refused a staged image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The external flash did not answer, or failed an operation, before
    /// the swap had touched [`ACTIVE`] ([`chip_failed`]).
    Chip,
    /// The record holds no header the loader can read.
    Header(HeaderError),
    /// The staged image does not hash to the record's hash.
    Hash,
}

/// The loader's work at a boot ([`swap_pending`]): check a staged image
/// against its record, then swap, go on with a swap a power cut stopped,
/// or swap back; and start no image a swap or a swap back put in place
/// that does not hash to its header ([`back`]). `external` is `None` if
/// the external flash failed its presence check ([`without_chip`]); one
/// that fails later, before the swap has touched [`ACTIVE`], is the same
/// ([`chip_failed`]). `page` is the copy buffer.
pub fn prepare<I: NorFlash, E: NorFlash>(
    internal: &Shared<I>,
    external: Option<&Shared<E>>,
    page: &mut [u8; PAGE as usize],
) -> Result<Boot, FlashError> {
    prepare_with(internal, external, page, |_| Ok(()), || false)
}

/// [`prepare`], with `before_copy` run once the staged image has passed
/// its check, just before embassy-boot copies, and `cut` saying whether a
/// bench's cut stopped the copy, as a power cut would, rather than a flash
/// (`cut`).
fn prepare_with<I: NorFlash, E: NorFlash>(
    internal: &Shared<I>,
    external: Option<&Shared<E>>,
    page: &mut [u8; PAGE as usize],
    before_copy: impl FnOnce(&Shared<I>) -> Result<(), FlashError>,
    cut: impl Fn() -> bool,
) -> Result<Boot, FlashError> {
    match state(internal)? {
        State::Swap => {}
        // A swap back whose image has not started, as after a cut.
        State::Revert => return back(internal, external, page, Boot::Normal),
        _ => return Ok(Boot::Normal),
    }
    let external = match external {
        Some(external) => external,
        None => return without_chip(internal, page),
    };
    if let Err(why) = check(internal, external, page)? {
        return refuse(internal, why);
    }
    before_copy(internal)?;
    let config = BootLoaderConfig {
        active: part(internal, ACTIVE),
        dfu: part(external, DFU),
        state: part(internal, STATE),
    };
    let mut loader = BootLoader::new(config);
    if let Err(e) = loader.prepare_boot(page) {
        return match cut() || progress_done(internal, 0)? {
            true => Err(e.into()),
            false => chip_failed(internal),
        };
    }
    if state(internal)? == State::Revert {
        return back(internal, Some(external), page, Boot::Reverted);
    }
    // The swap is whole. A header that no longer decodes cannot vouch for
    // the image either.
    if whole(internal, HEADER_AT, page)? == Some(true) {
        return Ok(Boot::Trial);
    }
    // The swap back now, as the next boot would do it: the staged image
    // is gone from the external flash, which holds the previous one.
    loader.prepare_boot(page)?;
    back(internal, Some(external), page, Boot::BadCopy)
}

/// After a swap back, until the image back has started: `done` if it
/// hashes to the header the record kept for it; else the new image kept
/// ([`Boot::KeptNew`]) if it is whole in the slot or on the external
/// flash ([`swap_new`]); else [`Boot::BackNotWhole`]. Where the record kept
/// no header, as when the board was flashed without one, there is nothing
/// to check the image back against, and it is `done` unless the slot holds
/// the new image whole.
///
/// The slot hashed to the kept header before the swap ([`check`]), so a
/// mismatch is the swap back's: a copy gone wrong, or no copy at all.
/// embassy-boot takes a state page whose progress was cleared but not yet
/// erased as a swap done, and swaps back without copying, after a cut in
/// the marking of the image as booted, by the firmware as it keeps it or
/// by [`keep`]: the new image, whole in the slot, was being kept.
fn back<I: NorFlash, E: NorFlash>(
    internal: &Shared<I>,
    external: Option<&Shared<E>>,
    page: &mut [u8; PAGE as usize],
    done: Boot,
) -> Result<Boot, FlashError> {
    let back_whole = whole(internal, RUNNING_AT, page)?;
    if back_whole == Some(true) {
        return Ok(done);
    }
    if whole(internal, HEADER_AT, page)? == Some(true) {
        return keep(internal);
    }
    match back_whole {
        None => Ok(done),
        Some(_) => swap_new(internal, external, page),
    }
}

/// After a swap back that copied the previous image wrongly ([`back`]):
/// the new image swapped in again and kept, if the external flash holds
/// it whole; else, or without the chip, [`Boot::BackNotWhole`].
///
/// The swap back copied each page of the slot to the external flash's
/// same page before it copied the previous image's back, so the staged
/// slot holds the new image as the slot held it, which hashed to its
/// header after its swap. Asked as the firmware asks a swap, the state
/// page erased with the swap's magic (embassy-boot's `mark_updated`), the
/// swap runs from its first copy, and the image is started only if it
/// hashes to its header again. It is kept, not tried: the swap puts the
/// previous image, as the swap back left it, on the external flash, so a
/// swap back after a failed trial would only bring that back again.
fn swap_new<I: NorFlash, E: NorFlash>(
    internal: &Shared<I>,
    external: Option<&Shared<E>>,
    page: &mut [u8; PAGE as usize],
) -> Result<Boot, FlashError> {
    let Some(external) = external else {
        return Ok(Boot::BackNotWhole);
    };
    let mut bytes = [0u8; HEADER_LEN];
    part(internal, RECORD)
        .read(HEADER_AT, &mut bytes)
        .map_err(flash_error)?;
    let staged_whole = match Header::decode(&bytes) {
        Ok(h) => hash(external, DFU, h.length, page)? == h.hash,
        Err(_) => false,
    };
    if !staged_whole {
        return Ok(Boot::BackNotWhole);
    }
    let mut word = AlignedBuffer([0u8; 4]);
    BlockingFirmwareState::new(part(internal, STATE), &mut word.0).mark_updated()?;
    let config = BootLoaderConfig {
        active: part(internal, ACTIVE),
        dfu: part(external, DFU),
        state: part(internal, STATE),
    };
    BootLoader::new(config).prepare_boot(page)?;
    if whole(internal, HEADER_AT, page)? != Some(true) {
        return Ok(Boot::BackNotWhole);
    }
    keep(internal)
}

/// Keep the new image, whole in the slot after a swap back: marked
/// booted, so that it starts as the running image ([`Boot::KeptNew`]).
fn keep<I: NorFlash>(internal: &Shared<I>) -> Result<Boot, FlashError> {
    let mut word = AlignedBuffer([0u8; 4]);
    BlockingFirmwareState::new(part(internal, STATE), &mut word.0).mark_booted()?;
    Ok(Boot::KeptNew)
}

/// Whether [`ACTIVE`]'s first `length` bytes hash to the header at `at` in
/// the record, of that length; `None` if no header decodes there.
fn whole<I: NorFlash>(
    internal: &Shared<I>,
    at: u32,
    page: &mut [u8; PAGE as usize],
) -> Result<Option<bool>, FlashError> {
    let mut bytes = [0u8; HEADER_LEN];
    part(internal, RECORD)
        .read(at, &mut bytes)
        .map_err(flash_error)?;
    match Header::decode(&bytes) {
        Ok(h) => Ok(Some(hash(internal, ACTIVE, h.length, page)? == h.hash)),
        Err(_) => Ok(None),
    }
}

/// A swap asked for, with no external flash to swap with: whatever
/// [`ACTIVE`] holds whole boots. Before the copy has touched it, the
/// running image does, the swap cancelled; once the swap is whole and
/// before its swap back has touched it, the new image does, again on
/// trial, and the swap back waits for a boot that finds the chip, if it
/// hashes to its header: the boot that swapped it in may have been cut
/// before its check. Between, or if it does not, [`ACTIVE`] holds no
/// image whole and nothing can boot: the copy goes on at a boot that
/// finds the chip.
fn without_chip<I: NorFlash>(
    internal: &Shared<I>,
    page: &mut [u8; PAGE as usize],
) -> Result<Boot, FlashError> {
    if !was_checked(internal)? || !progress_done(internal, 0)? {
        return chip_failed(internal);
    }
    let swapped = progress_done(internal, 2 * COPIES - 1)?;
    let back_begun = state_word(internal, 1)? != ERASED || progress_done(internal, 2 * COPIES)?;
    match swapped && !back_begun && whole(internal, HEADER_AT, page)? == Some(true) {
        true => Ok(Boot::NotBack),
        false => Err(FlashError(NorFlashErrorKind::Other)),
    }
}

/// The pages each slot holds; the swap copies every one, out and in.
const COPIES: u32 = ACTIVE.len / PAGE;

/// A word of the internal flash before anything is written to it.
pub(crate) const ERASED: u32 = u32::MAX;

/// The internal flash's word, bytes.
const WORD: u32 = 4;

/// The state page's `n`th word, as embassy-boot lays it out: the state, a
/// mark that the progress is invalid, then a progress word for each copy
/// of the swap and each of the swap back.
pub(crate) fn state_word<F: NorFlash>(internal: &Shared<F>, n: u32) -> Result<u32, FlashError> {
    const { assert!(F::WRITE_SIZE == WORD as usize) };
    let mut word = [0u8; WORD as usize];
    part(internal, STATE)
        .read(n * WORD, &mut word)
        .map_err(flash_error)?;
    Ok(u32::from_le_bytes(word))
}

/// Whether progress word `index` is written, as embassy-boot reads it:
/// no byte of it erased.
pub(crate) fn progress_done<F: NorFlash>(
    internal: &Shared<F>,
    index: u32,
) -> Result<bool, FlashError> {
    Ok(!state_word(internal, 2 + index)?
        .to_le_bytes()
        .contains(&0xff))
}

/// Strike the staged header's magic, as [`start`] strikes a refused one,
/// so that the image it names, checked and never swapped in, is taken
/// for nobody's.
fn strike<I: NorFlash>(internal: &Shared<I>) -> Result<(), FlashError> {
    part(internal, RECORD)
        .write(HEADER_AT, &[0; MAGIC.len()])
        .map_err(flash_error)
}

/// The external flash failed, or did not answer, before the swap's first
/// copy was marked done (progress word 0): the swap is cancelled and the
/// running image boots, as it is. That copy is a page of [`ACTIVE`] out to
/// the external flash; the second, after the mark, erases a page of
/// [`ACTIVE`] first (embassy-boot's `swap`). A record checked is struck
/// ([`strike`]), as [`start`] strikes only one unchecked.
fn chip_failed<I: NorFlash>(internal: &Shared<I>) -> Result<Boot, FlashError> {
    if was_checked(internal)? {
        strike(internal)?;
    }
    refuse(internal, Refusal::Chip)
}

/// Cancel the swap: the running image boots, and finds the record it
/// left unchecked (`confirm`).
fn refuse<I: NorFlash>(internal: &Shared<I>, why: Refusal) -> Result<Boot, FlashError> {
    let mut word = AlignedBuffer([0u8; 4]);
    BlockingFirmwareState::new(part(internal, STATE), &mut word.0).mark_booted()?;
    Ok(Boot::Refused(why))
}

/// Whether the record notes its image checked: a swap has started.
fn was_checked<I: NorFlash>(internal: &Shared<I>) -> Result<bool, FlashError> {
    let mut word = [0u8; 4];
    part(internal, RECORD)
        .read(CHECKED_AT, &mut word)
        .map_err(flash_error)?;
    Ok(u32::from_le_bytes(word) == CHECKED)
}

/// Whether the staged image may be swapped in: it was checked before, or
/// it hashes to its record's hash now, which is then noted, once the
/// header kept for the running image has been checked against the slot.
fn check<I: NorFlash, E: NorFlash>(
    internal: &Shared<I>,
    external: &Shared<E>,
    page: &mut [u8; PAGE as usize],
) -> Result<Result<(), Refusal>, FlashError> {
    if was_checked(internal)? {
        return Ok(Ok(()));
    }
    let mut record = part(internal, RECORD);
    let mut bytes = [0u8; HEADER_LEN];
    record.read(HEADER_AT, &mut bytes).map_err(flash_error)?;
    let header = match Header::decode(&bytes) {
        Ok(h) => h,
        Err(e) => return Ok(Err(Refusal::Header(e))),
    };
    match hash(external, DFU, header.length, page) {
        Ok(staged) if staged == header.hash => {}
        Ok(_) => return Ok(Err(Refusal::Hash)),
        Err(_) => return Ok(Err(Refusal::Chip)),
    }
    // The header kept for the running image is believed only if the slot
    // hashes to it now, before the swap: then an image back that does not
    // ([`back`]) was copied wrongly. One for other bytes, which a firmware
    // could keep by a fault of its own, or an earlier loader that did not
    // check its swap, is struck out, as [`strike`] does,
    // and the swap back finds nothing to check against. A power cut after
    // the strike and before the word below makes the next boot check
    // again, and find no header kept.
    if whole(internal, RUNNING_AT, page)? == Some(false) {
        record
            .write(RUNNING_AT, &[0; MAGIC.len()])
            .map_err(flash_error)?;
    }
    record
        .write(CHECKED_AT, &CHECKED.to_le_bytes())
        .map_err(flash_error)?;
    Ok(Ok(()))
}

/// SHA-256 of the first `length` bytes of `region`, read through `buf`.
fn hash<F: NorFlash>(
    flash: &Shared<F>,
    region: Region,
    length: u32,
    buf: &mut [u8],
) -> Result<[u8; HASH_LEN], FlashError> {
    let mut slot = part(flash, region);
    let mut digest = Sha256::new();
    let mut at = 0;
    while at < length {
        let n = buf.len().min((length - at) as usize);
        slot.read(at, &mut buf[..n]).map_err(flash_error)?;
        digest.update(&buf[..n]);
        at += n as u32;
    }
    Ok(digest.finalize().into())
}

/// What the running image found at its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Started {
    /// An ordinary boot.
    Normal,
    /// The first boot of a new image a person staged, now confirmed: the
    /// loader will not swap it back.
    Confirmed,
    /// The first boot of a new image gathered over the mesh, not yet
    /// confirmed: it keeps itself only once it hears a node ([`confirm`]).
    OnTrial,
    /// The previous image is back: the new one did not confirm itself, or
    /// the swap did not copy it whole ([`Boot::BadCopy`]); either way it is
    /// given up ([`crate::given_up`]).
    Reverted {
        /// The version given up, if the record still names it.
        gave_up: Option<u32>,
    },
    /// The loader refused the staged image (`Boot::Refused`), or a reset
    /// came between its record's write and the swap's request, so that it
    /// was never offered; its header is now struck out, and the running
    /// image's kept.
    Refused,
}

/// What the running image does at its start: keep itself if a person
/// staged it, or wait to hear a node if it came over the mesh; after a swap
/// back, give up the image that failed and keep the one it runs. Only the
/// internal flash takes part.
pub fn start<F: NorFlash>(flash: &Shared<F>) -> Result<Started, FlashError> {
    let found = state(flash)?;
    let mut record = part(flash, RECORD);
    let mut bytes = [0u8; HEADER_LEN];
    record.read(HEADER_AT, &mut bytes).map_err(flash_error)?;
    let word = |record: &mut Part<'_, F>, at| -> Result<u32, FlashError> {
        let mut w = [0u8; 4];
        record.read(at, &mut w).map_err(flash_error)?;
        Ok(u32::from_le_bytes(w))
    };
    if found == State::Boot {
        // A record never checked, with no swap asked for, is one the
        // loader refused or one a reset kept from being offered. Its
        // magic is cleared, which needs no erase, so that the running
        // image's header beside it is kept whatever a power cut leaves:
        // a write cut part way clears only some bits, and any bit cleared
        // ends the magic. It is the word's second write since the page's
        // erase, the most a word takes (nRF52840 Product Specification,
        // NVMC, nWRITE: 2). A header unchecked is never the running image's,
        // which the loader checked before its swap, or `uf2.py` wrote
        // checked; the running one's is at `RUNNING_AT`.
        if bytes[..MAGIC.len()] == MAGIC && word(&mut record, CHECKED_AT)? != CHECKED {
            record
                .write(HEADER_AT, &[0; MAGIC.len()])
                .map_err(flash_error)?;
            return Ok(Started::Refused);
        }
        return Ok(Started::Normal);
    }
    let started = match found {
        State::Swap if word(&mut record, ORIGIN_AT)? == FROM_MESH => return Ok(Started::OnTrial),
        State::Swap => Started::Confirmed,
        State::Revert => {
            // Before the image it runs is kept, so that a reset between
            // the two gives it up at the next start all the same.
            let gave_up = match Header::decode(&bytes) {
                Ok(h) => {
                    crate::given_up::add(flash, h.version)?;
                    Some(h.version)
                }
                Err(_) => None,
            };
            Started::Reverted { gave_up }
        }
        _ => Started::Normal,
    };
    let mut word = AlignedBuffer([0u8; 4]);
    BlockingFirmwareState::new(part(flash, STATE), &mut word.0).mark_booted()?;
    Ok(started)
}

/// Keep the running image, on trial since [`start`] said
/// [`Started::OnTrial`], once it has heard a node. `state` is the
/// [`STATE`] page as a flash that may wait, so that a firmware writing its
/// internal flash between radio events can use it. Whether there was a
/// trial to end.
pub async fn confirm<S: AsyncNorFlash>(mut state: S) -> Result<bool, FlashError> {
    let mut word = AlignedBuffer([0u8; 4]);
    let mut s = FirmwareState::new(&mut state, &mut word.0);
    if s.get_state().await.map_err(FlashError::from)? != State::Swap {
        return Ok(false);
    }
    s.mark_booted().await.map_err(FlashError::from)?;
    Ok(true)
}

/// Bytes [`Stager::write`] takes at once.
pub const CHUNK: usize = 256;

/// Why staging stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    /// Not a header this firmware can stage.
    Header(HeaderError),
    /// Not above the running image's version.
    Version {
        /// The running image's.
        running: u32,
        /// The header's.
        staged: u32,
    },
    /// No signature in the header verifies under a key the running image
    /// holds.
    Signature(SignatureError),
    /// A swap is asked for or the running image is on trial: confirm or
    /// reboot first.
    Busy,
    /// A chunk not where the last one ended, or past the image's end.
    Offset {
        /// Where the next chunk must start.
        expected: u32,
    },
    /// A chunk longer than [`CHUNK`], or, before the end, not whole
    /// writes of the external flash.
    Chunk,
    /// Asked to finish before every byte came.
    Incomplete {
        /// Bytes so far.
        got: u32,
    },
    /// The staged bytes do not hash to the header's hash.
    Hash,
    /// The staged bytes' block table does not hash to the header's table
    /// hash: the mesh would refuse the image as its node served it.
    Table,
    /// The flash failed.
    Flash(FlashError),
}

impl StageError {
    /// Whether it is a verdict on the image: its header, version,
    /// signature, hash or table is wrong, and staging it again gives the
    /// same. A flash that failed, a swap asked meanwhile or a chunk out of
    /// place is no verdict on the image.
    pub fn verdict(&self) -> bool {
        match self {
            StageError::Header(_)
            | StageError::Version { .. }
            | StageError::Signature(_)
            | StageError::Hash
            | StageError::Table => true,
            StageError::Busy
            | StageError::Offset { .. }
            | StageError::Chunk
            | StageError::Incomplete { .. }
            | StageError::Flash(_) => false,
        }
    }
}

impl From<FlashError> for StageError {
    fn from(e: FlashError) -> Self {
        StageError::Flash(e)
    }
}

/// A region of a blocking flash as staging takes it: its operations end
/// before they return, so each future is ready at its first poll.
pub type Blocking<'a, F> = BlockingAsync<Part<'a, F>>;

/// The record, the state page and the staged slot on two blocking
/// flashes, for [`Stager::begin`].
pub fn blocking<'a, I: NorFlash, E: NorFlash>(
    internal: &'a Shared<I>,
    external: &'a Shared<E>,
) -> (Blocking<'a, I>, Blocking<'a, I>, Blocking<'a, E>) {
    (
        BlockingAsync::new(part(internal, RECORD)),
        BlockingAsync::new(part(internal, STATE)),
        BlockingAsync::new(part(external, DFU)),
    )
}

/// How a staged image came, which decides how it keeps itself at its
/// first boot ([`start`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A person staged it, from the phone or over USB, and is there to see
    /// whether it works: it keeps itself at once.
    Person,
    /// It was gathered over the mesh, so the node had a neighbour to take
    /// it from: it keeps itself only once it hears a node.
    Mesh,
}

/// An image being written into [`DFU`], in order, a chunk at a time.
///
/// Its regions are flashes that may wait, so that a firmware writing
/// between radio events stages with the same steps as one that blocks
/// ([`blocking`]): `record` is [`RECORD`], `state` the [`STATE`] page,
/// `dfu` the staged slot, each addressed from its start.
pub struct Stager<R, S, D> {
    record: R,
    state: S,
    dfu: D,
    origin: Origin,
    header: Header,
    /// The header as it came, its signatures among it: what the record
    /// keeps, so that the image swapped in still names the key that
    /// signed it.
    signed: [u8; HEADER_LEN],
    running: u32,
    next: u32,
}

/// Forget the image the mesh's store gathers, on `external`: its head,
/// the first sector of [`crate::layout::external::PIECES`], erased, so
/// that the store opens with none (`crate::pieces`). Its decoded blocks
/// lie in the staged slot, so an image staged by a person, over USB by a
/// program that runs no store, takes the gather's place this way before
/// it writes the slot.
pub fn forget_gathered<E: NorFlash>(external: &Shared<E>) -> Result<(), FlashError> {
    use crate::layout::external::{PIECES, SECTOR};
    part(external, PIECES).erase(0, SECTOR).map_err(flash_error)
}

/// A header [`admit`] passed: one that may be staged.
#[derive(Clone, Copy, Debug)]
pub struct Admitted {
    header: Header,
    signed: [u8; HEADER_LEN],
    /// The running image's version, by which [`Stager::finish`] finds its
    /// header.
    running: u32,
}

impl Admitted {
    /// The header, decoded.
    pub fn header(&self) -> &Header {
        &self.header
    }
}

/// Whether the header `bytes` may be staged, before anything is written:
/// a header this firmware reads, above the running image's `running`
/// version, and signed by one of its `keys`. The signature covers the
/// hash, which [`Stager::finish`] checks against the staged bytes, so a
/// refusal here spares sending the image.
pub fn admit(
    bytes: &[u8; HEADER_LEN],
    running: u32,
    keys: &[Key; KEYS],
) -> Result<Admitted, StageError> {
    let header = Header::decode(bytes).map_err(StageError::Header)?;
    if header.version <= running {
        return Err(StageError::Version {
            running,
            staged: header.version,
        });
    }
    sign::verify(bytes, keys).map_err(StageError::Signature)?;
    Ok(Admitted {
        header,
        signed: *bytes,
        running,
    })
}

impl<R: AsyncNorFlash, S: AsyncNorFlash, D: AsyncNorFlash> Stager<R, S, D> {
    /// Start staging the image the header `bytes` describes, above the
    /// running image's `running` version and signed by one of its
    /// `keys`. Forgets any image staged before.
    pub async fn begin(
        record: R,
        state: S,
        dfu: D,
        bytes: &[u8; HEADER_LEN],
        running: u32,
        keys: &[Key; KEYS],
    ) -> Result<Self, StageError> {
        Self::start(record, state, dfu, admit(bytes, running, keys)?).await
    }

    /// [`Stager::begin`] of a header [`admit`] passed already. The record
    /// is left as it is until [`Stager::finish`] has checked the image.
    pub async fn start(
        record: R,
        mut state: S,
        dfu: D,
        admitted: Admitted,
    ) -> Result<Self, StageError> {
        let mut word = AlignedBuffer([0u8; 4]);
        let now = FirmwareState::new(&mut state, &mut word.0)
            .get_state()
            .await
            .map_err(FlashError::from)?;
        if now == State::Swap {
            return Err(StageError::Busy);
        }
        Ok(Stager {
            record,
            state,
            dfu,
            origin: Origin::Person,
            header: admitted.header,
            signed: admitted.signed,
            running: admitted.running,
            next: 0,
        })
    }

    /// [`Stager::begin`] for an image the mesh's store (`crate::pieces`)
    /// already wrote into the staged slot; [`Stager::finish`] then records
    /// it as [`Origin::Mesh`].
    pub async fn written(
        record: R,
        state: S,
        dfu: D,
        bytes: &[u8; HEADER_LEN],
        running: u32,
        keys: &[Key; KEYS],
    ) -> Result<Self, StageError> {
        let mut s = Self::begin(record, state, dfu, bytes, running, keys).await?;
        s.next = s.header.length;
        s.origin = Origin::Mesh;
        Ok(s)
    }

    /// Where the next chunk starts.
    pub fn next(&self) -> u32 {
        self.next
    }

    /// The header being staged.
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Write the chunk at `offset`, erasing each sector as the image
    /// enters it.
    pub async fn write(&mut self, offset: u32, data: &[u8]) -> Result<u32, StageError> {
        if offset != self.next || offset + data.len() as u32 > self.header.length {
            return Err(StageError::Offset {
                expected: self.next,
            });
        }
        let end = offset + data.len() as u32;
        let last = end == self.header.length;
        if data.len() > CHUNK || (!last && !data.len().is_multiple_of(D::WRITE_SIZE)) {
            return Err(StageError::Chunk);
        }
        let first_new_page = offset.div_ceil(PAGE) * PAGE;
        for page in (first_new_page..end).step_by(PAGE as usize) {
            self.dfu
                .erase(page, page + PAGE)
                .await
                .map_err(flash_error)?;
        }
        // A flash that writes more than a byte at once has the image's
        // last write padded with the erased value, as the UF2 pads the
        // internal flash.
        let mut padded = [0xffu8; CHUNK];
        padded[..data.len()].copy_from_slice(data);
        let len = data.len().next_multiple_of(D::WRITE_SIZE);
        self.dfu
            .write(offset, &padded[..len])
            .await
            .map_err(flash_error)?;
        self.next = end;
        Ok(end)
    }

    /// Check the staged bytes against the header, record it for the
    /// loader, with the running image's own beside it, and ask for the
    /// swap at the next boot. A staging refused, or never finished,
    /// leaves the record as it was.
    pub async fn finish(mut self) -> Result<Header, StageError> {
        if self.next != self.header.length {
            return Err(StageError::Incomplete { got: self.next });
        }
        let mut digest = Sha256::new();
        let mut entries = crate::pieces::Entries::new();
        entries.feed(&self.signed, |_, _| ());
        let mut buf = [0u8; CHUNK];
        let mut at = 0;
        while at < self.header.length {
            let n = buf.len().min((self.header.length - at) as usize);
            self.dfu
                .read(at, &mut buf[..n])
                .await
                .map_err(flash_error)?;
            digest.update(&buf[..n]);
            entries.feed(&buf[..n], |_, _| ());
            at += n as u32;
        }
        if <[u8; HASH_LEN]>::from(digest.finalize()) != self.header.hash {
            return Err(StageError::Hash);
        }
        if entries.finish(self.header.length, |_, _| ()) != self.header.table {
            return Err(StageError::Table);
        }
        // The running image's header, wherever the page holds it, in the
        // buffer the hash is done with, so that a swap back finds it.
        const _: () = assert!(CHUNK == HEADER_LEN);
        let running = &mut buf;
        let mut found = false;
        for at in PLACES {
            self.record.read(at, running).await.map_err(flash_error)?;
            if record::own(running, self.running) {
                found = true;
                break;
            }
        }
        // Erased only now, every check passed, so that a staging refused
        // or abandoned leaves the running image's header. A power cut from
        // here until it is written again, an erase of 85 ms and a write
        // of 64 words, 2.6 ms (nRF52840 Product Specification, NVMC),
        // leaves the page without it: the node then serves no image until
        // it records another. It is written before the new one, whose
        // header unchecked, a reset after, is struck out at the start
        // (`start`) with the running one's kept.
        self.record
            .erase(0, RECORD.len)
            .await
            .map_err(flash_error)?;
        if found {
            self.record
                .write(RUNNING_AT, running)
                .await
                .map_err(flash_error)?;
        }
        self.record
            .write(HEADER_AT, &self.signed)
            .await
            .map_err(flash_error)?;
        if self.origin == Origin::Mesh {
            self.record
                .write(ORIGIN_AT, &FROM_MESH.to_le_bytes())
                .await
                .map_err(flash_error)?;
        }
        let mut word = AlignedBuffer([0u8; 4]);
        FirmwareState::new(&mut self.state, &mut word.0)
            .mark_updated()
            .await
            .map_err(FlashError::from)?;
        Ok(self.header)
    }
}

pub mod cut;
pub mod time;

#[cfg(test)]
mod tests;
