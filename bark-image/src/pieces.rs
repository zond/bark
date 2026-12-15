//! The block table of an image a node seeks over the mesh, gathered in RAM
//! until it proves the image; then the pieces of the image's other blocks,
//! kept on the external flash until their block decodes, and the decoded
//! image, written into the staged slot as `crate::boot::Stager` writes it
//! (spec "Updates over the mesh"; `docs/mesh-update-2026-10-25.md`).
//!
//! Block 0, the [`Table`], is the header's signed bytes and one signature
//! of them, that of the key the image is named with, [`TABLE_HEAD`] bytes,
//! then an entry for each other block. The signature covers the hash of
//! the entries ([`table_hash`]), so block 0 alone proves the image
//! ([`check_proof`]) and, by its entries, every other block. Block 1's
//! entry hashes the block from the header's end: the header in block 1 is
//! the one the table gives ([`Table::header`]), checked whole.
//!
//! **Where it goes**, in [`PIECES`]' 189 sectors:
//!
//! | Sector | Holds |
//! |---|---|
//! | 0, the head | the image gathered and its check; a byte for each block, cleared once it is decoded and written; the block table, written as the store begins; the header |
//! | 1 to 188 | [`LANES`], 47, of four sectors, 64 slots: block `b`'s pieces in lane `b - 1` |
//!
//! A slot is a page of 256 bytes: the piece, its block, its index and a
//! CRC-32 of those 249 bytes. A slot cut short by a power cut
//! is neither erased nor passes its check, and holds nothing; slots are
//! written in order, so the first after the last not erased is the next.
//! The decoded image goes into [`DFU`] from its start, the header also
//! into the head.
//!
//! **Decoding.** A lane with as many pieces as its block has is decoded
//! twice, two data pieces at a time from one read of each piece
//! ([`crate::code`]). The first pass checks the block against the table
//! (and block 1's header against the table's); a block that fails is erased
//! and gathered again ([`Poll::Failed`]). The second pass writes it. So
//! every byte written is the one that belongs there, and a write done
//! again after a power cut writes the same bytes.
//!
//! **Read back.** The chip's identity after a program or an erase shows
//! only that it answers now: one that reset during the operation answers
//! too (`crate::ext_flash`). A lane's slot is checked by its CRC and its
//! block's hash as it is read; what the store writes into the head and
//! into [`DFU`] is checked by nothing after, and a block lost there would
//! fail only the whole image's hash at its staging, a verdict on the
//! image. So each sector of the head and of [`DFU`] the store erases is
//! read back as erased, and each program into them byte for byte, before
//! the step after it, [`CHUNK`] bytes a step. A sector not erased is
//! erased again. A program that reads back with bits still set that it
//! clears, as one cut short leaves them, is programmed again; one with a
//! bit clear that it sets cannot be mended by a program, and is read
//! again. Each is a [`Flash::not_written`] error from that step, so that
//! the firmware reports it as any flash error, and the store goes on only
//! once the bytes read back right. A block none of whose
//! data pieces came reads 4 096 pieces at 3 ms each over the bus
//! ([`ext_flash::read_us`] of 16 parts), about 12 s, and does 0.4 s of
//! sums: under 4 % of the 5.5 minutes its 80 pieces take to arrive a gap
//! apart.
//!
//! **What a reset keeps**: the head, the decoded blocks in [`DFU`], and
//! every slot written whole. [`Store::reopen`]'s steps read the head and
//! then every slot, erasing any lane that holds a
//! block done, a block in another's lane, or too few whole slots. Lost and
//! done again: pieces queued in RAM, a decode and an erase under way. The
//! firmware proves the table the head kept again ([`Store::table`]) before
//! it goes on, and forgets the image if it does not prove.
//!
//! **Pacing.** [`Store::poll`] does one step: it sees whether the chip is
//! done with a program or an erase, its own or another user's, and if so
//! starts one, reads [`CHUNK`] bytes or adds them in, weighs
//! [`WEIGH_ROWS`] of a decode's points or hashes [`HASH_PART`] bytes of
//! it. So no step holds
//! the processor much longer than a read of [`CHUNK`] bytes, which
//! the firmware checks against its bound (`bark-fw/README.md`, "Work
//! beside the radio"). The firmware calls it until [`Poll::Idle`]. It must
//! not stage
//! from the phone while a gathering's image is in [`DFU`], nor gather while
//! a swap is asked for or the image is on trial
//! ([`crate::boot::swap_requested`]): both write the same slot. Checking
//! the signature and recording the image for the loader is the firmware's.
//!
//! **RAM.** The store is 4 224 B in the node image with its cell's
//! borrow flag (`llvm-nm`, 2026-12-16), 1.5 KiB of it the lanes' sets of
//! pieces held and some 740 B the table it began with. A table sought,
//! with what is sought, is 776 B more. Decoding two data pieces at a
//! time, not eight, keeps 1.5 KB for the stack for 6 s more of reads a
//! block.

use core::cmp::min;

use sha2::{Digest, Sha256};

use crate::code::{mul, mul_add_part, At, Points, CODED, DATA, PIECE, WEIGH_ROWS};
use crate::ext_flash::{self, Bus, Chip, CHUNK, PROGRAM_PAGE};
use crate::layout::external::{DFU, PIECES, SECTOR};
use crate::layout::ACTIVE;
use crate::sign::{self, Key, SignatureError, KEYS, SIGNATURE_LEN, SIGNED_LEN};
use crate::{Header, HeaderError, HASH_LEN, HEADER_LEN};

/// An image to gather, as a neighbour's heartbeat names it.
pub use bark_proto::update::Image;

/// A NOR flash that erases and programs while the processor goes on: the
/// external chip ([`Chip`]), addressed from its start.
pub trait Flash {
    /// Why an operation failed.
    type Error;
    /// Read `bytes` at `address`; never called while a program or an erase
    /// runs.
    fn read(&mut self, address: u32, bytes: &mut [u8]) -> Result<(), Self::Error>;
    /// Start programming `data` at `address`, within one page of
    /// [`PROGRAM_PAGE`] bytes, erased since it was last programmed, or
    /// holding part of the same `data`, as a program cut short leaves it.
    fn start_program(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error>;
    /// Start erasing the sector at `address`.
    fn start_erase(&mut self, address: u32) -> Result<(), Self::Error>;
    /// Whether the last program or erase has ended.
    fn done(&mut self) -> Result<bool, Self::Error>;
    /// Whether the last program or erase, once [`Flash::done`], ended on a
    /// flash that is there: asked once by whoever started it.
    fn finish(&mut self) -> Result<(), Self::Error>;
    /// The error for bytes that read back other than the store wrote
    /// them, or a sector that reads back not erased.
    fn not_written(&self) -> Self::Error;
}

impl<B: Bus> Flash for Chip<B> {
    type Error = ext_flash::Error;

    fn read(&mut self, address: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        embedded_storage::nor_flash::ReadNorFlash::read(self, address, bytes)
    }

    fn start_program(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error> {
        Chip::start_program(self, address, data)
    }

    fn start_erase(&mut self, address: u32) -> Result<(), Self::Error> {
        Chip::start_erase(self, address)
    }

    fn done(&mut self) -> Result<bool, Self::Error> {
        // A chip stuck at an operation keeps the store at `Busy`: the
        // caller gives up after the operation's maximum time, as
        // `Chip::finish` does.
        Ok(Chip::done(self))
    }

    fn finish(&mut self) -> Result<(), Self::Error> {
        Chip::finish(self)
    }

    fn not_written(&self) -> Self::Error {
        ext_flash::Error::NotWritten
    }
}

/// Bytes of a slot: one page program.
pub const SLOT: u32 = PROGRAM_PAGE;

/// Blocks whose pieces the store keeps at once: every block of the image
/// but the table, which it begins with, since a node keeps every piece of
/// every block it lacks.
pub const LANES: usize = MAX_BLOCKS - 1;

/// The lane of block `b`, 1 or later.
fn lane_of(b: u8) -> usize {
    usize::from(b) - 1
}

const SLOTS_PER_SECTOR: usize = (SECTOR / SLOT) as usize;

/// A lane's sectors: room for a whole block's pieces.
const LANE_SECTORS: u32 = DATA.div_ceil(SLOTS_PER_SECTOR) as u32;

const HEAD: u32 = PIECES.start;
const LANES_START: u32 = HEAD + SECTOR;

// The slot: the piece, its block and index, the check.
const BLOCK_AT: usize = PIECE;
const INDEX_AT: usize = PIECE + 1;
const CHECK_AT: usize = PIECE + 2;
/// The slot's bytes programmed; the rest stay erased.
const WRITTEN: usize = CHECK_AT + 4;

/// Bytes of a whole block.
const BLOCK_BYTES: u32 = (DATA * PIECE) as u32;

/// Bytes of a block's entry in the table.
pub const ENTRY: usize = 8;

/// The most blocks an image can have, the table among them (spec
/// "Updates over the mesh"): a lane each for the others.
pub const MAX_BLOCKS: usize = bark_proto::update::MAX_BLOCKS;

/// Bytes the table begins with: the header's signed bytes and one
/// signature of them, 144.
pub const TABLE_HEAD: usize = SIGNED_LEN + SIGNATURE_LEN;

/// The longest table's pieces: 3.
pub const TABLE_PIECES: usize = table_len(MAX_BLOCKS as u8).div_ceil(PIECE);

/// Bytes of the longest table's pieces, 741.
pub const TABLE_BYTES: usize = TABLE_PIECES * PIECE;

/// Bytes of the table of an image of `blocks`: [`TABLE_HEAD`], then an
/// entry for each other block.
const fn table_len(blocks: u8) -> usize {
    TABLE_HEAD + ENTRY * (blocks.saturating_sub(1) as usize)
}

// The head: the image's record at its start, then the done bytes, the
// table and the header, each from a page of its own.
// The record: blocks, last, version, key, then the check.
const CHECKED: usize = 2 + 4 + 1;
const RECORD_LEN: usize = CHECKED + 4;
const DONE_AT: u32 = 64;
const TABLE_AT: u32 = SLOT;
const HEADER_AT: u32 = 4 * SLOT;

/// Pieces waiting in RAM to be written: one arrives at most every 4.16 s
/// from a holder, the update's gap, and is written in 1.3 ms
/// ([`ext_flash::PROGRAM_TYP_US`]) before any other step, so two are room
/// for two holders' pieces at once.
const QUEUE: usize = 2;

/// Data pieces decoded at once: 494 bytes of RAM, and the lane read 32
/// times a pass for a block of 64 none of whose data pieces came.
const GROUP: usize = 2;

/// Bytes of a decoded group hashed a step: one block of SHA-256 (FIPS
/// 180-4, §6.2). A whole piece took 0.5 to 0.7 ms on the board
/// (2026-11-14, the bench build's `sum`), so a block about 0.15 ms.
const HASH_PART: usize = 64;

/// A slot's piece index that is no piece.
const NONE: u8 = CODED as u8;

const _: () = {
    assert!(LANES_START + LANES as u32 * LANE_SECTORS * SECTOR <= PIECES.end());
    assert!(CHECK_AT + 4 <= SLOT as usize);
    // A block's done bit.
    assert!(MAX_BLOCKS <= 64);
    // The largest image fits the running slot behind its header.
    assert!(MAX_BLOCKS <= 1 + (HEADER_LEN as u32 + ACTIVE.len).div_ceil(BLOCK_BYTES) as usize);
    assert!(LANES == crate::layout::external::PIECE_LANES as usize);
    assert!(RECORD_LEN as u32 <= DONE_AT);
    assert!(DONE_AT + MAX_BLOCKS as u32 <= TABLE_AT);
    assert!(TABLE_AT + TABLE_BYTES as u32 <= HEADER_AT);
    assert!(HEADER_AT + HEADER_LEN as u32 <= SECTOR);
    assert!(HEADER_AT.is_multiple_of(PROGRAM_PAGE));
    assert!(TABLE_AT.is_multiple_of(PROGRAM_PAGE));
    // The protocol's table is the one made here.
    assert!(TABLE_HEAD == bark_proto::update::TABLE_HEAD);
    assert!(ENTRY == bark_proto::update::ENTRY);
    assert!(TABLE_PIECES == bark_proto::update::TABLE_PIECES as usize);
};

/// CRC-32, ISO-HDLC (ISO/IEC 13239; IEEE 802.3's): reflected polynomial
/// `0xEDB88320`, all ones in and out.
fn crc32(bytes: &[u8]) -> u32 {
    !crc32_on(!0, bytes)
}

/// [`crc32`] over more bytes, from the register `c` before them, all ones
/// at the start; the check is the register inverted.
fn crc32_on(mut c: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
    }
    c
}

/// What a slot held, read [`CHUNK`] bytes a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    /// Not erased.
    written: bool,
    /// Its check passes and it names a piece.
    whole: bool,
    block: u8,
    index: u8,
}

/// A slot being read, [`CHUNK`] bytes a step.
#[derive(Clone, Copy, Debug)]
struct SlotRead {
    /// Bytes read.
    at: u16,
    /// The check's register over the bytes before [`CHECK_AT`].
    crc: u32,
    written: bool,
    /// The bytes from [`BLOCK_AT`] on.
    tail: [u8; SLOT as usize - BLOCK_AT],
}

impl SlotRead {
    const START: SlotRead = SlotRead {
        at: 0,
        crc: !0,
        written: false,
        tail: [0; SLOT as usize - BLOCK_AT],
    };

    /// Read the next bytes of the slot at `address`; what it held, once
    /// read whole.
    fn step<F: Flash>(&mut self, flash: &mut F, address: u32) -> Result<Option<Slot>, F::Error> {
        let from = usize::from(self.at);
        let n = CHUNK.min(SLOT as usize - from);
        let mut bytes = [0u8; CHUNK];
        let bytes = &mut bytes[..n];
        flash.read(address + from as u32, bytes)?;
        self.written |= bytes.iter().any(|&b| b != 0xff);
        let checked = CHECK_AT.saturating_sub(from).min(n);
        self.crc = crc32_on(self.crc, &bytes[..checked]);
        for (o, &b) in bytes.iter().enumerate() {
            if let Some(t) = (from + o).checked_sub(BLOCK_AT) {
                self.tail[t] = b;
            }
        }
        self.at += n as u16;
        if usize::from(self.at) < SLOT as usize {
            return Ok(None);
        }
        let t = &self.tail;
        let c = CHECK_AT - BLOCK_AT;
        let check = u32::from_le_bytes([t[c], t[c + 1], t[c + 2], t[c + 3]]);
        let (block, index) = (t[0], t[INDEX_AT - BLOCK_AT]);
        let slot = Slot {
            written: self.written,
            whole: !self.crc == check && index != NONE,
            block,
            index,
        };
        *self = SlotRead::START;
        Ok(Some(slot))
    }
}

/// Bytes of `image` as gathered, its last piece padded.
fn gathered_len(image: &Image) -> u32 {
    (u32::from(image.blocks - 2) * DATA as u32 + u32::from(image.last)) * PIECE as u32
}

/// Whether `image` has a header and fits the running slot behind it.
fn fits(image: &Image) -> bool {
    if !(2..=MAX_BLOCKS).contains(&usize::from(image.blocks))
        || !(1..=DATA).contains(&usize::from(image.last))
    {
        return false;
    }
    let len = gathered_len(image);
    len > HEADER_LEN as u32 && len - (PIECE as u32) < HEADER_LEN as u32 + ACTIVE.len
}

/// The sectors of [`DFU`] `image` writes.
fn dfu_sectors(image: &Image) -> u32 {
    (gathered_len(image) - HEADER_LEN as u32).div_ceil(SECTOR)
}

/// The head's record of `image`: what the table the head keeps is of,
/// and how long it is, read back after a reset.
fn record(image: &Image) -> [u8; RECORD_LEN] {
    let mut r = [0u8; RECORD_LEN];
    r[0] = image.blocks;
    r[1] = image.last;
    r[2..6].copy_from_slice(&image.version.to_le_bytes());
    r[6] = image.key;
    let check = crc32(&r[..CHECKED]);
    r[CHECKED..].copy_from_slice(&check.to_le_bytes());
    r
}

fn from_record(r: &[u8; RECORD_LEN]) -> Option<Image> {
    let c = CHECKED;
    let check = u32::from_le_bytes([r[c], r[c + 1], r[c + 2], r[c + 3]]);
    if crc32(&r[..c]) != check {
        return None;
    }
    let image = Image {
        blocks: r[0],
        last: r[1],
        version: u32::from_le_bytes([r[2], r[3], r[4], r[5]]),
        key: r[6],
    };
    fits(&image).then_some(image)
}

/// The table hash a header carries of the table `table` of an image of
/// `blocks`: the SHA-256 of its entries, not of the signed bytes and the
/// signature before them, which the hash is part of.
pub fn table_hash(table: &[u8], blocks: u8) -> [u8; HASH_LEN] {
    let end = table_len(blocks.max(1)).min(table.len());
    Sha256::digest(&table[TABLE_HEAD.min(end)..end]).into()
}

/// The entries of an image's table, made from its packed bytes fed in
/// order, and their SHA-256, the header's table hash. Block 1's entry
/// leaves out the header.
pub struct Entries {
    block: Sha256,
    all: Sha256,
    /// Bytes fed.
    fed: u32,
}

impl Entries {
    /// Before any byte is fed.
    pub fn new() -> Entries {
        Entries {
            block: Sha256::new(),
            all: Sha256::new(),
            fed: 0,
        }
    }

    /// Feed the next packed bytes; each block's entry, once fed whole, is
    /// handed to `entry` with the block.
    pub fn feed(&mut self, mut bytes: &[u8], mut entry: impl FnMut(u8, &[u8; ENTRY])) {
        while !bytes.is_empty() {
            let room = BLOCK_BYTES - self.fed % BLOCK_BYTES;
            let n = bytes.len().min(room as usize);
            let header = (HEADER_LEN as u32).saturating_sub(self.fed) as usize;
            if header < n {
                self.block.update(&bytes[header..n]);
            }
            self.fed += n as u32;
            bytes = &bytes[n..];
            if self.fed.is_multiple_of(BLOCK_BYTES) {
                self.entry(&mut entry);
            }
        }
    }

    /// Once every byte of an image of `length` bytes of firmware was fed:
    /// its last piece padded with zeros, the last block's entry, and the
    /// table hash.
    pub fn finish(
        mut self,
        length: u32,
        mut entry: impl FnMut(u8, &[u8; ENTRY]),
    ) -> [u8; HASH_LEN] {
        let end = (HEADER_LEN as u32 + length).next_multiple_of(PIECE as u32);
        let zeros = [0u8; PIECE];
        while self.fed < end {
            let n = (end - self.fed).min(PIECE as u32) as usize;
            self.feed(&zeros[..n], &mut entry);
        }
        if !self.fed.is_multiple_of(BLOCK_BYTES) {
            self.entry(&mut entry);
        }
        self.all.finalize().into()
    }

    fn entry(&mut self, entry: &mut impl FnMut(u8, &[u8; ENTRY])) {
        let block = 1 + (self.fed - 1) / BLOCK_BYTES;
        let hash = core::mem::take(&mut self.block).finalize();
        let mut e = [0u8; ENTRY];
        e.copy_from_slice(&hash[..ENTRY]);
        self.all.update(e);
        entry(block as u8, &e);
    }
}

impl Default for Entries {
    fn default() -> Self {
        Entries::new()
    }
}

/// Why a table does not prove its image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofError {
    /// Not a header this firmware reads.
    Header(HeaderError),
    /// Not the version sought or gathered, or not above the running one.
    Version(u32),
    /// Its length does not give the blocks the section named.
    Shape,
    /// The signature does not verify under the key the image is named
    /// with, or this firmware does not hold that key.
    Signature(SignatureError),
    /// The entries do not hash to the header's table hash.
    Table,
    /// The last piece's padding is not zero.
    Padding,
    /// The table is not decoded, or the store kept none.
    Unread,
}

/// Whether `table`, block 0 of its image as decoded, proves it: signed
/// bytes of the image's version, above `running`, whose length gives the
/// image's blocks, signed by the key the image is named with, which is one
/// of `keys`, whose table hash is that of the entries, and zeros after
/// them. Every byte of block 0 is then the signer's, and every other block
/// by its entry (spec "Updates over the mesh").
pub fn check_proof(table: &Table, running: u32, keys: &[Key; KEYS]) -> Result<Header, ProofError> {
    let image = table.image;
    let bytes = table.bytes().ok_or(ProofError::Unread)?;
    // The header with that one signature, in its first slot.
    let header = table.header();
    let h = Header::decode(&header).map_err(ProofError::Header)?;
    if h.version != image.version || h.version <= running {
        return Err(ProofError::Version(h.version));
    }
    let shape = held(h.length, h.version, image.key)
        .is_some_and(|i| (i.blocks, i.last) == (image.blocks, image.last));
    if !shape {
        return Err(ProofError::Shape);
    }
    sign::verify(&header, keys).map_err(ProofError::Signature)?;
    if table_hash(bytes, image.blocks) != h.table {
        return Err(ProofError::Table);
    }
    let pieces = usize::from(image.pieces(0)) * PIECE;
    if table.bytes[bytes.len()..pieces].iter().any(|&b| b != 0) {
        return Err(ProofError::Padding);
    }
    Ok(h)
}

/// The image of a header with `length` bytes of firmware behind it, as
/// a holder tells and sends it: `None` if it has more blocks than a lane
/// each.
pub fn held(length: u32, version: u32, key: u8) -> Option<Image> {
    let pieces = (HEADER_LEN as u32 + length).div_ceil(PIECE as u32);
    let blocks = 1 + pieces.div_ceil(DATA as u32);
    if blocks as usize > MAX_BLOCKS {
        return None;
    }
    Some(Image {
        blocks: blocks as u8,
        last: (pieces - (blocks - 2) * DATA as u32) as u8,
        version,
        key,
    })
}

/// Where data piece `i` of block `block`, 1 or later, starts in the
/// packed image: blocks of [`DATA`] pieces from the header on.
pub fn piece_offset(block: u8, i: usize) -> u32 {
    ((u32::from(block) - 1) * DATA as u32 + i as u32) * PIECE as u32
}

/// Data piece `i` of block `block`, 1 or later, of an image a node
/// holds as its `length` bytes of firmware, which `read` gives from the
/// firmware's start, behind `header`, the one its table gives
/// ([`Table::header`]): the header's bytes, then the firmware's, then
/// zeros to the piece's end.
pub fn held_piece<E>(
    header: &[u8; HEADER_LEN],
    length: u32,
    block: u8,
    i: usize,
    out: &mut [u8; PIECE],
    mut read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
) -> Result<(), E> {
    let at = piece_offset(block, i);
    let end = at + PIECE as u32;
    out.fill(0);
    // The header's part.
    let head = (HEADER_LEN as u32).clamp(at, end);
    if at < head {
        out[..(head - at) as usize].copy_from_slice(&header[at as usize..head as usize]);
    }
    // The firmware's part, from where the header ends to the image's end.
    let to = (HEADER_LEN as u32 + length).clamp(head, end);
    if head < to {
        let o = (head - at) as usize;
        read(
            head - HEADER_LEN as u32,
            &mut out[o..o + (to - head) as usize],
        )?;
    }
    Ok(())
}

/// Block 0 of an image, in RAM: made by a holder from the image it holds
/// ([`Table::new`], [`Tabling`]), or gathered from its coded pieces by a
/// node that seeks the image ([`Table::seek`], [`Table::take`]) and decoded
/// in place ([`Table::decode`]). As it travels: the header's signed bytes
/// and the signature of the key the image is named with, an entry for each
/// other block, then zeros to the last piece's end.
#[derive(Clone)]
pub struct Table {
    image: Image,
    /// The pieces taken, in the order they came, until decoded; then the
    /// table's pieces.
    bytes: [u8; TABLE_BYTES],
    /// The index of each piece taken.
    indices: [u8; TABLE_PIECES],
    /// Pieces taken.
    taken: u8,
    /// Bytes of each piece decoded so far ([`Table::decode_part`]).
    decoding: u8,
    decoded: bool,
}

impl Table {
    /// No image's table: a store's or a seeker's that holds none.
    pub const NONE: Table = Table::seek(Image {
        version: 0,
        blocks: 0,
        last: 0,
        key: 0,
    });

    /// The table of the image a node holds behind `header`, its entries
    /// yet to be made ([`Tabling`]): named with the first of `keys` under
    /// which a signature of it verifies, and carrying that signature alone
    /// (spec "Updates over the mesh"). [`Table::image`] is the image as the
    /// node names it, and [`Table::header`] the header it serves in block 1.
    pub fn new(header: &[u8; HEADER_LEN], keys: &[Key; KEYS]) -> Result<Table, ProofError> {
        let h = Header::decode(header).map_err(ProofError::Header)?;
        let signed = sign::verify(header, keys).map_err(ProofError::Signature)?;
        let image = held(h.length, h.version, signed.id).ok_or(ProofError::Shape)?;
        let mut t = Table::seek(image);
        t.bytes[..SIGNED_LEN].copy_from_slice(&header[..SIGNED_LEN]);
        t.bytes[SIGNED_LEN..TABLE_HEAD].copy_from_slice(&signed.signature);
        t.decoded = true;
        Ok(t)
    }

    /// The table of `image` sought: no piece of it yet.
    pub const fn seek(image: Image) -> Table {
        Table {
            image,
            bytes: [0; TABLE_BYTES],
            indices: [0; TABLE_PIECES],
            taken: 0,
            decoding: 0,
            decoded: false,
        }
    }

    /// Seek `image` in place of what it held: no piece of it yet. Field by
    /// field, so that no whole table passes through the stack.
    pub fn reset(&mut self, image: Image) {
        self.image = image;
        self.again();
    }

    /// The image it is of.
    pub fn image(&self) -> Image {
        self.image
    }

    /// Keep coded piece `index` of the table sought.
    pub fn take(&mut self, index: u8, piece: &[u8; PIECE]) -> Offer {
        let n = self.image.pieces(0);
        if self.decoded {
            return Offer::Decoded;
        }
        if index == NONE || usize::from(n) > TABLE_PIECES {
            return Offer::Outside;
        }
        let taken = usize::from(self.taken);
        if self.indices[..taken].contains(&index) {
            return Offer::Held;
        }
        if self.taken >= n {
            return Offer::Enough;
        }
        self.bytes[taken * PIECE..(taken + 1) * PIECE].copy_from_slice(piece);
        self.indices[taken] = index;
        self.taken += 1;
        Offer::Kept
    }

    /// Whether it holds as many pieces as the table is made of, not yet
    /// decoded.
    pub fn complete(&self) -> bool {
        !self.decoded && self.taken == self.image.pieces(0)
    }

    /// Give the table back from the pieces taken, in place, a byte of each
    /// at a time, so that it needs no second buffer: whether it did.
    pub fn decode(&mut self) -> bool {
        self.complete() && self.decode_part(PIECE)
    }

    /// [`Table::decode`] a part at a time: the next `bytes` of each piece,
    /// so that a caller can await between parts; whether the table is now
    /// decoded. Each byte of a piece decodes from the same byte of every
    /// piece taken, so the parts give what one pass gives.
    pub fn decode_part(&mut self, bytes: usize) -> bool {
        if self.decoded {
            return true;
        }
        if !self.complete() {
            return false;
        }
        let n = usize::from(self.taken);
        let Ok(points) = Points::new(&self.indices[..n]) else {
            // Not reached: the indices are distinct and below `CODED`.
            return false;
        };
        let mut factors = [[0u8; TABLE_PIECES]; TABLE_PIECES];
        for (i, row) in factors.iter_mut().enumerate().take(n) {
            let at = points.at(i as u8);
            for (j, f) in row.iter_mut().enumerate().take(n) {
                *f = points.factor(&at, j);
            }
        }
        let from = usize::from(self.decoding);
        let to = PIECE.min(from + bytes);
        for k in from..to {
            let coded: [u8; TABLE_PIECES] =
                core::array::from_fn(|j| if j < n { self.bytes[j * PIECE + k] } else { 0 });
            for (i, row) in factors.iter().enumerate().take(n) {
                self.bytes[i * PIECE + k] = row
                    .iter()
                    .zip(&coded)
                    .take(n)
                    .fold(0, |sum, (&f, &c)| sum ^ mul(f, c));
            }
        }
        const _: () = assert!(PIECE <= u8::MAX as usize);
        self.decoding = to as u8;
        self.decoded = to == PIECE;
        self.decoded
    }

    /// Its pieces failed, as a table or as a proof: none is kept, and they
    /// are taken again.
    pub fn again(&mut self) {
        self.taken = 0;
        self.decoding = 0;
        self.decoded = false;
    }

    /// The table, once decoded: the signed bytes, the signature and the
    /// entries.
    pub fn bytes(&self) -> Option<&[u8]> {
        self.decoded
            .then(|| &self.bytes[..table_len(self.image.blocks).min(TABLE_BYTES)])
    }

    /// The header it gives, as block 1 carries it: the signed bytes, the
    /// key the image is named with and the signature in the first slot,
    /// then zeros.
    pub fn header(&self) -> [u8; HEADER_LEN] {
        let mut h = [0u8; HEADER_LEN];
        h[..SIGNED_LEN].copy_from_slice(&self.bytes[..SIGNED_LEN]);
        h[SIGNED_LEN] = self.image.key;
        h[SIGNED_LEN + 1..SIGNED_LEN + 1 + SIGNATURE_LEN]
            .copy_from_slice(&self.bytes[SIGNED_LEN..TABLE_HEAD]);
        h
    }

    fn set(&mut self, block: u8, entry: &[u8; ENTRY]) {
        let at = TABLE_HEAD + ENTRY * usize::from(block - 1);
        if let Some(e) = self.bytes.get_mut(at..at + ENTRY) {
            e.copy_from_slice(entry);
        }
    }

    /// Data piece `i` of block 0, once decoded.
    pub fn piece(&self, i: usize) -> Option<&[u8; PIECE]> {
        if !self.decoded || i >= usize::from(self.image.pieces(0)) {
            return None;
        }
        self.bytes[i * PIECE..(i + 1) * PIECE].try_into().ok()
    }
}

/// The making of a [`Table`] from the packed image's bytes, fed in order,
/// and the SHA-256 of its firmware and of its entries, to check against
/// its header's. It holds only the hashes, so that the table can lie where
/// it is kept.
pub struct Tabling {
    entries: Entries,
    firmware: Sha256,
    /// Bytes fed to the firmware's hash.
    fed: u32,
}

/// What a [`Tabling`] gives: the hashes its header must hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hashes {
    /// SHA-256 of the firmware, the header's `hash`.
    pub firmware: [u8; HASH_LEN],
    /// The header's `table`.
    pub table: [u8; HASH_LEN],
}

impl Tabling {
    /// Before any byte is fed.
    pub fn new() -> Tabling {
        Tabling {
            entries: Entries::new(),
            firmware: Sha256::new(),
            fed: 0,
        }
    }

    /// Feed the next bytes of the packed image into `table`: its header,
    /// then its firmware.
    pub fn feed(&mut self, table: &mut Table, bytes: &[u8]) {
        self.firmware(bytes);
        self.blocks(table, bytes);
    }

    /// [`Tabling::feed`]'s first half, the firmware's hash, so that a
    /// caller can await between the two hashes' work.
    pub fn firmware(&mut self, bytes: &[u8]) {
        let past_header = (HEADER_LEN as u32).saturating_sub(self.fed) as usize;
        if past_header < bytes.len() {
            self.firmware.update(&bytes[past_header..]);
        }
        self.fed += bytes.len() as u32;
    }

    /// [`Tabling::feed`]'s second half, the blocks' hashes, of the bytes
    /// [`Tabling::firmware`] took last.
    pub fn blocks(&mut self, table: &mut Table, bytes: &[u8]) {
        self.entries.feed(bytes, |b, e| table.set(b, e));
    }

    /// Once every byte was fed: the last block padded into `table`, and
    /// the hashes the header must hold.
    pub fn finish(self, table: &mut Table) -> Hashes {
        let length = gathered_len(&table.image).saturating_sub(HEADER_LEN as u32);
        let hash = self.entries.finish(length, |b, e| table.set(b, e));
        Hashes {
            firmware: self.firmware.finalize().into(),
            table: hash,
        }
    }
}

impl Default for Tabling {
    fn default() -> Self {
        Tabling::new()
    }
}

/// What a step did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// Nothing to do until a piece is offered.
    Idle,
    /// The chip is still at a program or an erase: poll again later.
    Busy,
    /// A step was done: poll again.
    Again,
    /// The block was decoded and written, and stays so across a reset.
    Decoded(u8),
    /// The block failed its check, and its pieces are erased: its pieces
    /// are wanted again.
    Failed(u8),
}

/// What became of a piece offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Queued, to be written.
    Kept,
    /// The lane holds this piece already.
    Held,
    /// The block has as many pieces as it needs.
    Enough,
    /// The block is decoded already.
    Decoded,
    /// No block of the image, or not a piece index.
    Outside,
    /// No room just now: the queue is full, or the lane is being erased.
    Busy,
    /// No image is gathered, or the store is still clearing or reading.
    NotReady,
}

/// What [`Store::begin`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    /// The store was gathering this image: it goes on.
    Resumed,
    /// A new image: the store clears its regions first.
    Started,
    /// The store is still reading what a reset left ([`Store::opened`]):
    /// nothing is done, so that a gather it kept is not lost; begin again
    /// once it is opened.
    Opening,
    /// A table not decoded, or of an image with no header or too large
    /// for the running slot: never one [`check_proof`] passed.
    Unfit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// No image.
    Empty,
    /// Reading the head's record after a reset.
    Open,
    /// Reading the head's done bytes and then the table, this many bytes
    /// read.
    Head(u16),
    /// Erasing the head, the lanes and the image's sectors of [`DFU`],
    /// this many done.
    Clear(u32),
    /// Writing the image's record into the head.
    Record,
    /// Writing the table into the head, this many bytes written.
    Table(u16),
    /// Reading the slots after a reset.
    Scan { lane: u8, slot: u8 },
    /// Taking pieces.
    Gather,
    /// Erasing the head.
    Forget,
}

#[derive(Clone, Copy, Debug)]
struct Lane {
    /// The block whose pieces it holds.
    block: Option<u8>,
    /// The pieces its slots hold or are queued for, a bit an index: which
    /// slot holds which is read from the slots when the block is decoded.
    held: [u8; CODED.div_ceil(8)],
    /// The first slot not written since the lane was erased.
    next: u8,
    /// Distinct pieces in its slots or queued for them.
    taken: u8,
    /// Of them, those written whole.
    whole: u8,
    /// Found holding pieces of two blocks.
    mixed: bool,
    /// Being erased: the next sector, and the block to report failed.
    erase: Option<(u8, Option<u8>)>,
}

impl Lane {
    const FREE: Lane = Lane {
        block: None,
        held: [0; CODED.div_ceil(8)],
        next: 0,
        taken: 0,
        whole: 0,
        mixed: false,
        erase: None,
    };

    fn holds(&self, index: u8) -> bool {
        self.held[usize::from(index / 8)] >> (index % 8) & 1 == 1
    }

    fn hold(&mut self, index: u8) {
        self.held[usize::from(index / 8)] |= 1 << (index % 8);
    }
}

#[derive(Clone, Copy, Debug)]
struct Queued {
    lane: u8,
    slot: u8,
    /// Bytes programmed.
    wrote: u16,
    bytes: [u8; WRITTEN],
}

/// A flash operation started and not yet seen done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    /// A part of a program that goes on.
    Part,
    Slot {
        lane: u8,
    },
    LaneSector {
        lane: u8,
    },
    Clear,
    Record,
    Mark {
        block: u8,
    },
    /// The table's done byte.
    Tabled,
    Forget,
    /// Started for an image since given up.
    Orphan,
    /// A program read back before its own op is done ([`Check`]).
    Checked,
}

/// A program into the head or [`DFU`], read back byte for byte before
/// what follows it is done.
#[derive(Clone, Copy, Debug)]
struct Check {
    address: u32,
    len: u8,
    bytes: [u8; CHUNK],
    /// The program's op, done once its bytes read back right.
    op: Op,
    /// The bytes read back with bits still set that the program clears:
    /// program them again.
    again: bool,
}

/// A sector of the head or [`DFU`] erased, read back [`CHUNK`] bytes a
/// step as erased.
#[derive(Clone, Copy, Debug)]
struct Erased {
    address: u32,
    /// Bytes read back.
    at: u16,
    /// A byte read back not erased: erase the sector again.
    again: bool,
}

/// Start programming `data` at `address`, read back before `then` is
/// done: the op under way and the check.
fn program_checked<F: Flash>(
    flash: &mut F,
    op: &mut Option<Op>,
    check: &mut Option<Check>,
    address: u32,
    data: &[u8],
    then: Op,
) -> Result<(), F::Error> {
    flash.start_program(address, data)?;
    let mut bytes = [0u8; CHUNK];
    bytes[..data.len()].copy_from_slice(data);
    *check = Some(Check {
        address,
        len: data.len() as u8,
        bytes,
        op: then,
        again: false,
    });
    *op = Some(Op::Checked);
    Ok(())
}

/// A block being decoded, a group of data pieces at a time.
struct Decode {
    lane: u8,
    block: u8,
    n: u8,
    /// The pieces used, and their slots: read from the lane's slots first,
    /// one a step, until `n` are found.
    points: Points,
    indices: [u8; DATA],
    slots: [u8; DATA],
    found: u8,
    /// The next slot to read for them.
    scan: u8,
    /// Second time through: writing.
    writing: bool,
    /// The group: data pieces from `group * GROUP`.
    group: u8,
    /// The next of the pieces used to read for this group, and its bytes
    /// read.
    next: u8,
    part: u8,
    /// The part at `part` is read into `bytes` and waits for its sums.
    read: bool,
    bytes: [u8; CHUNK],
    /// A data piece of the group is not among the pieces used.
    lacking: bool,
    /// Bytes of the group hashed.
    hashed: u16,
    /// Bytes of the group written.
    wrote: u16,
    /// The factors for each data piece of the group.
    at: [Option<At>; GROUP],
    sha: Sha256,
    /// Block 1's header is the one the table gives; `None` until it is
    /// compared.
    header_ok: Option<bool>,
    out: [[u8; PIECE]; GROUP],
}

impl Decode {
    fn first(&self) -> usize {
        usize::from(self.group) * GROUP
    }

    fn count(&self) -> usize {
        min(GROUP, usize::from(self.n) - self.first())
    }

    fn start_group(&mut self, group: u8) {
        self.group = group;
        self.next = 0;
        self.part = 0;
        self.read = false;
        // Block 1's entry leaves out the header, which the table checks.
        self.hashed = match (self.block, group) {
            (1, 0) => HEADER_LEN as u16,
            _ => 0,
        };
        self.wrote = 0;
        self.out = [[0; PIECE]; GROUP];
        let first = self.first();
        let count = self.count();
        for (o, at) in self.at.iter_mut().enumerate() {
            *at = (o < count).then(|| self.points.at((first + o) as u8));
        }
        self.lacking = (first..first + count).any(|i| self.points.position(i as u8).is_none());
    }

    /// Whether piece `j` counts towards this group: every piece if a data
    /// piece of the group is not held, else only those of the group.
    fn wants(&self, j: usize) -> bool {
        let first = self.first();
        self.lacking || (first..first + self.count()).contains(&usize::from(self.points.point(j)))
    }
}

/// An image's pieces and its decoded blocks on the external flash.
pub struct Store {
    image: Option<Image>,
    mode: Mode,
    /// A bit for each block decoded and written, block 0's once the table
    /// is in the head.
    done: u64,
    /// The table it began with, or read from the head after a reset.
    table: Table,
    lanes: [Lane; LANES],
    queue: [Option<Queued>; QUEUE],
    op: Option<Op>,
    /// A program to read back.
    check: Option<Check>,
    /// A sector to read back as erased.
    erased: Option<Erased>,
    decode: Option<Decode>,
    /// The slot being read, after a reset or for a decode.
    slot_read: SlotRead,
}

fn lane_address(lane: usize) -> u32 {
    LANES_START + lane as u32 * LANE_SECTORS * SECTOR
}

fn slot_address(lane: usize, slot: usize) -> u32 {
    lane_address(lane) + slot as u32 * SLOT
}

impl Store {
    /// A store holding nothing.
    pub const EMPTY: Store = Store {
        image: None,
        mode: Mode::Empty,
        done: 0,
        table: Table::NONE,
        lanes: [Lane::FREE; LANES],
        queue: [None; QUEUE],
        op: None,
        check: None,
        erased: None,
        decode: None,
        slot_read: SlotRead::START,
    };

    /// Make it [`Store::EMPTY`] in place, from any value, every field
    /// written: for a static the firmware keeps in zeroed memory and clears
    /// at boot, so that its flash holds no copy of the empty store.
    pub fn clear(&mut self) {
        self.drop_all();
        self.op = None;
        self.table = Table::NONE;
    }

    /// The store as the flash holds it after a reset: the image and what
    /// is done from the head; its slots are read by the steps that follow.
    pub fn open<F: Flash>(flash: &mut F) -> Result<Store, F::Error> {
        let mut s = Store::EMPTY;
        s.reopen();
        while !s.opened() {
            s.poll(flash)?;
        }
        Ok(s)
    }

    /// [`Store::open`], in place, its head read by the steps that follow
    /// until [`Store::opened`].
    pub fn reopen(&mut self) {
        self.drop_all();
        self.op = None;
        self.mode = Mode::Open;
    }

    /// Whether the head is read, and so whether [`Store::image`] says what
    /// a reset left.
    pub fn opened(&self) -> bool {
        !matches!(self.mode, Mode::Open | Mode::Head(_))
    }

    /// Read the record from the head.
    fn open_step<F: Flash>(&mut self, flash: &mut F) -> Result<Poll, F::Error> {
        const _: () = assert!(RECORD_LEN <= CHUNK);
        let mut record = [0u8; RECORD_LEN];
        flash.read(HEAD, &mut record)?;
        let Some(image) = from_record(&record) else {
            self.mode = Mode::Empty;
            return Ok(Poll::Idle);
        };
        self.image = Some(image);
        self.mode = Mode::Head(0);
        Ok(Poll::Again)
    }

    /// Read the next bytes of the head's done bytes, then of the table if
    /// block 0 is done.
    fn head_step<F: Flash>(
        &mut self,
        flash: &mut F,
        image: Image,
        at: u16,
    ) -> Result<Poll, F::Error> {
        let blocks = usize::from(image.blocks);
        let at = usize::from(at);
        if at < blocks {
            let mut done = [0xffu8; CHUNK];
            let n = CHUNK.min(blocks - at);
            flash.read(HEAD + DONE_AT + at as u32, &mut done[..n])?;
            for (o, &d) in done[..n].iter().enumerate() {
                // A byte cut short is cleared only once its block was
                // written.
                if d != 0xff {
                    self.done |= 1 << (at + o);
                }
            }
            self.mode = Mode::Head((at + n) as u16);
            return Ok(Poll::Again);
        }
        let len = usize::from(image.pieces(0)) * PIECE;
        let t = at - blocks;
        if !self.is_done(0) || t >= len {
            self.table.image = image;
            self.table.decoded = self.is_done(0);
            self.mode = Mode::Scan { lane: 0, slot: 0 };
            return Ok(Poll::Again);
        }
        let n = CHUNK.min(len - t);
        flash.read(HEAD + TABLE_AT + t as u32, &mut self.table.bytes[t..t + n])?;
        self.mode = Mode::Head((at + n) as u16);
        Ok(Poll::Again)
    }

    /// Gather the image `table` proves, from its table: go on with it if
    /// it is the one gathered, else clear what is kept, write the table
    /// into the head and start. Not before the store is opened, since what
    /// a reset left is known only then.
    pub fn begin(&mut self, table: &Table) -> Begin {
        let image = table.image;
        if !self.opened() {
            return Begin::Opening;
        }
        let Some(bytes) = table.bytes() else {
            return Begin::Unfit;
        };
        if !fits(&image) {
            return Begin::Unfit;
        }
        if self.image == Some(image) && self.table.bytes() == Some(bytes) {
            return Begin::Resumed;
        }
        self.drop_all();
        self.image = Some(image);
        // Field by field, so that no whole table passes through the stack.
        // The bytes whole, past the table's length too, which hold zeros
        // in a table that proved ([`check_proof`]).
        self.table.image = image;
        self.table.bytes = table.bytes;
        self.table.decoded = true;
        self.mode = Mode::Clear(0);
        Begin::Started
    }

    /// Give up the image: the head is erased, so that a reset finds none.
    pub fn forget(&mut self) {
        self.drop_all();
        self.mode = Mode::Forget;
    }

    /// Hold nothing, field by field, so that no whole store passes
    /// through the stack.
    fn drop_all(&mut self) {
        self.op = self.op.map(|_| Op::Orphan);
        self.image = None;
        self.mode = Mode::Empty;
        self.done = 0;
        self.table.again();
        self.lanes.fill(Lane::FREE);
        self.queue.fill(None);
        self.check = None;
        self.erased = None;
        self.decode = None;
        self.slot_read = SlotRead::START;
    }

    /// The image gathered.
    pub fn image(&self) -> Option<Image> {
        self.image
    }

    /// Whether it takes pieces: an image is gathered, and what a new one
    /// clears or a reset left is cleared and read.
    pub fn ready(&self) -> bool {
        self.image.is_some() && self.mode == Mode::Gather
    }

    /// Whether a flash operation it started may still run, or one is due:
    /// the head's erase after [`Store::forget`].
    pub fn busy(&self) -> bool {
        self.op.is_some() || self.mode == Mode::Forget
    }

    /// Data piece `i` of block `block`, once the block is decoded and
    /// written: what a node that gathers sends of it. False if it is not.
    pub fn data_piece<F: Flash>(
        &self,
        flash: &mut F,
        block: u8,
        i: usize,
        out: &mut [u8; PIECE],
    ) -> Result<bool, F::Error> {
        for from in (0..PIECE).step_by(CHUNK) {
            let to = PIECE.min(from + CHUNK);
            if !self.data_piece_part(flash, block, i, from, &mut out[from..to])? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The bytes of [`Store::data_piece`] from byte `from` on, as many as
    /// `out` takes, so that a caller reads a piece a part at a time.
    pub fn data_piece_part<F: Flash>(
        &self,
        flash: &mut F,
        block: u8,
        i: usize,
        from: usize,
        out: &mut [u8],
    ) -> Result<bool, F::Error> {
        let Some(image) = self.image else {
            return Ok(false);
        };
        if !self.is_done(block) || i >= usize::from(image.pieces(block)) || from + out.len() > PIECE
        {
            return Ok(false);
        }
        if block == 0 {
            let at = i * PIECE + from;
            out.copy_from_slice(&self.table.bytes[at..at + out.len()]);
            return Ok(true);
        }
        let at = piece_offset(block, i) + from as u32;
        // The header's part lies in the head, the rest in the staged slot.
        let head = (HEADER_LEN as u32).saturating_sub(at).min(out.len() as u32) as usize;
        if head > 0 {
            flash.read(HEAD + HEADER_AT + at, &mut out[..head])?;
        }
        if head < out.len() {
            let from = at + head as u32 - HEADER_LEN as u32;
            flash.read(DFU.start + from, &mut out[head..])?;
        }
        Ok(true)
    }

    fn is_done(&self, block: u8) -> bool {
        self.done >> block & 1 == 1
    }

    /// The first block not yet decoded; `None` when the image is whole or
    /// none is gathered.
    pub fn lacks(&self) -> Option<u8> {
        let image = self.image?;
        (0..image.blocks).find(|&b| !self.is_done(b))
    }

    /// What the next step does, a word for the log.
    pub fn doing(&self) -> &'static str {
        if self.op.is_some() {
            return "wait";
        }
        if self.check.is_some() || self.erased.is_some() {
            return "check";
        }
        match self.mode {
            Mode::Empty => "idle",
            Mode::Open | Mode::Head(_) => "open",
            Mode::Clear(_) => "clear",
            Mode::Record => "record",
            Mode::Table(_) => "table",
            Mode::Scan { .. } => "scan",
            Mode::Forget => "forget",
            Mode::Gather if self.queue[0].is_some() => "slot",
            Mode::Gather if self.lanes.iter().any(|l| l.erase.is_some()) => "erase",
            Mode::Gather => match &self.decode {
                None => "idle",
                Some(d) if d.found < d.n => "find",
                Some(d) if !d.points.weighed() => "weigh",
                Some(d) if !d.writing => "sum",
                Some(_) => "write",
            },
        }
    }

    /// The block being decoded, from its pieces' search to its mark.
    pub fn decoding(&self) -> Option<u8> {
        self.decode.as_ref().map(|d| d.block)
    }

    /// The blocks decoded and written, a bit each, block 0's once the
    /// table is in the head: what the driver tells the core it holds
    /// (`UpdateStore::Gather`), past a block it lacks too.
    pub fn held(&self) -> u64 {
        match self.image {
            Some(_) => self.done,
            None => 0,
        }
    }

    /// How many blocks are decoded and written.
    pub fn decoded(&self) -> u8 {
        self.done.count_ones() as u8
    }

    /// Whether every block is decoded and written.
    pub fn whole(&self) -> bool {
        self.image.is_some() && self.lacks().is_none() && self.mode == Mode::Gather
    }

    /// The table the store began with, once it is in the head, or that a
    /// reset found there: [`check_proof`] proves it again after a reset.
    pub fn table(&self) -> Option<&Table> {
        (self.image.is_some() && self.is_done(0)).then_some(&self.table)
    }

    /// The image's header, once block 1 is decoded.
    pub fn header<F: Flash>(&self, flash: &mut F) -> Result<Option<[u8; HEADER_LEN]>, F::Error> {
        let Some(at) = self.header_at() else {
            return Ok(None);
        };
        let mut h = [0u8; HEADER_LEN];
        flash.read(at, &mut h)?;
        Ok(Some(h))
    }

    /// Where on the flash [`Store::header`] lies, for a caller that reads
    /// it a part at a time.
    pub fn header_at(&self) -> Option<u32> {
        (self.image.is_some() && self.is_done(1)).then_some(HEAD + HEADER_AT)
    }

    /// Keep piece `index` of block `block`.
    pub fn offer(&mut self, block: u8, index: u8, piece: &[u8; PIECE]) -> Offer {
        let Some(image) = self.image else {
            return Offer::NotReady;
        };
        if self.mode != Mode::Gather {
            return Offer::NotReady;
        }
        if index == NONE || block >= image.blocks {
            return Offer::Outside;
        }
        if self.is_done(block) {
            return Offer::Decoded;
        }
        // The table comes only with `begin`.
        if block == 0 {
            return Offer::Outside;
        }
        let lane_no = lane_of(block);
        let lane = &mut self.lanes[lane_no];
        if lane.erase.is_some() || lane.block.is_some_and(|b| b != block) {
            return Offer::Busy;
        }
        let next = usize::from(lane.next);
        if lane.holds(index) {
            return Offer::Held;
        }
        if lane.taken >= image.pieces(block) {
            return Offer::Enough;
        }
        if next >= DATA {
            return Offer::Busy;
        }
        let Some(q) = self.queue.iter_mut().find(|q| q.is_none()) else {
            return Offer::Busy;
        };
        let mut bytes = [0u8; WRITTEN];
        bytes[..PIECE].copy_from_slice(piece);
        bytes[BLOCK_AT] = block;
        bytes[INDEX_AT] = index;
        let check = crc32(&bytes[..CHECK_AT]);
        bytes[CHECK_AT..CHECK_AT + 4].copy_from_slice(&check.to_le_bytes());
        *q = Some(Queued {
            lane: lane_no as u8,
            slot: next as u8,
            wrote: 0,
            bytes,
        });
        lane.block = Some(block);
        lane.hold(index);
        lane.next += 1;
        lane.taken += 1;
        Offer::Kept
    }

    /// Do one step.
    pub fn poll<F: Flash>(&mut self, flash: &mut F) -> Result<Poll, F::Error> {
        // Another user's program or erase holds the chip as one of ours
        // does: a read or a start now would wait it out on the processor.
        if !flash.done()? {
            return Ok(Poll::Busy);
        }
        if let Some(op) = self.op {
            // A chip that stopped answering reads as done: the step fails
            // until the chip answers again. An answer does not show that
            // the operation ran to its end: a slot is checked as it is
            // read, by its CRC and its block's hash, but a block decoded
            // into the staged slot only by the image's hash at its
            // staging, unless read back. The rest waits for the next step,
            // so that a step moves at most a chunk over the bus.
            flash.finish()?;
            self.op = None;
            return Ok(match op {
                Op::Checked => Poll::Again,
                op => self.finished(op).unwrap_or(Poll::Again),
            });
        }
        if let Some(c) = self.check {
            return self.check_step(flash, c);
        }
        if let Some(e) = self.erased {
            return self.erased_step(flash, e);
        }
        let image = match (self.image, self.mode) {
            (_, Mode::Forget) => {
                flash.start_erase(HEAD)?;
                return self.started(Op::Forget);
            }
            (_, Mode::Open) => return self.open_step(flash),
            (Some(image), _) => image,
            _ => return Ok(Poll::Idle),
        };
        match self.mode {
            Mode::Empty | Mode::Forget | Mode::Open => Ok(Poll::Idle),
            Mode::Head(at) => self.head_step(flash, image, at),
            Mode::Clear(done) => {
                let lanes = u32::from(image.blocks - 1) * LANE_SECTORS;
                let address = match done {
                    0 => HEAD,
                    _ if done <= lanes => LANES_START + (done - 1) * SECTOR,
                    _ if done <= lanes + dfu_sectors(&image) => {
                        DFU.start + (done - 1 - lanes) * SECTOR
                    }
                    _ => {
                        self.mode = Mode::Record;
                        return Ok(Poll::Again);
                    }
                };
                flash.start_erase(address)?;
                self.mode = Mode::Clear(done + 1);
                // The lanes' sectors need no reading back: their slots are
                // checked as they are read.
                if done == 0 || done > lanes {
                    self.erased = Some(Erased {
                        address,
                        at: 0,
                        again: false,
                    });
                }
                self.started(Op::Clear)
            }
            Mode::Record => {
                let (op, check) = (&mut self.op, &mut self.check);
                program_checked(flash, op, check, HEAD, &record(&image), Op::Record)?;
                Ok(Poll::Again)
            }
            Mode::Table(at) => {
                let len = usize::from(image.pieces(0)) * PIECE;
                let at = usize::from(at);
                let (op, check) = (&mut self.op, &mut self.check);
                if at >= len {
                    program_checked(flash, op, check, HEAD + DONE_AT, &[0], Op::Tabled)?;
                    return Ok(Poll::Again);
                }
                let address = HEAD + TABLE_AT + at as u32;
                let n = (len - at)
                    .min(CHUNK)
                    .min((PROGRAM_PAGE - address % PROGRAM_PAGE) as usize);
                let part = &self.table.bytes[at..at + n];
                program_checked(flash, op, check, address, part, Op::Part)?;
                self.mode = Mode::Table((at + n) as u16);
                Ok(Poll::Again)
            }
            Mode::Scan { lane, slot } => {
                self.scan(flash, usize::from(lane), usize::from(slot))?;
                Ok(Poll::Again)
            }
            Mode::Gather => self.gather(flash, image),
        }
    }

    fn started<E>(&mut self, op: Op) -> Result<Poll, E> {
        self.op = Some(op);
        Ok(Poll::Again)
    }

    /// Read back the program `c` ([`Check`]), or program it again: its op
    /// done once it reads back right.
    fn check_step<F: Flash>(&mut self, flash: &mut F, mut c: Check) -> Result<Poll, F::Error> {
        let len = usize::from(c.len);
        if c.again {
            flash.start_program(c.address, &c.bytes[..len])?;
            c.again = false;
            self.check = Some(c);
            self.op = Some(Op::Checked);
            return Ok(Poll::Again);
        }
        let mut back = [0u8; CHUNK];
        flash.read(c.address, &mut back[..len])?;
        let sent = &c.bytes[..len];
        if back[..len] != *sent {
            // Only bits the program clears and that read set can a program
            // mend; else the bytes are read again.
            c.again = back[..len].iter().zip(sent).all(|(&b, &s)| !b & s == 0);
            self.check = Some(c);
            return Err(flash.not_written());
        }
        self.check = None;
        Ok(self.finished(c.op).unwrap_or(Poll::Again))
    }

    /// Read back the next bytes of the erased sector `e` ([`Erased`]), or
    /// erase it again.
    fn erased_step<F: Flash>(&mut self, flash: &mut F, mut e: Erased) -> Result<Poll, F::Error> {
        if e.again {
            flash.start_erase(e.address)?;
            self.erased = Some(Erased {
                at: 0,
                again: false,
                ..e
            });
            return self.started(Op::Clear);
        }
        let mut back = [0u8; CHUNK];
        flash.read(e.address + u32::from(e.at), &mut back)?;
        if back.iter().any(|&b| b != 0xff) {
            e.again = true;
            self.erased = Some(e);
            return Err(flash.not_written());
        }
        e.at += CHUNK as u16;
        self.erased = (u32::from(e.at) < SECTOR).then_some(e);
        Ok(Poll::Again)
    }

    /// What follows `op` once the chip is done with it.
    fn finished(&mut self, op: Op) -> Option<Poll> {
        match op {
            Op::Slot { lane } => self.lanes[usize::from(lane)].whole += 1,
            Op::LaneSector { lane } => {
                let l = &mut self.lanes[usize::from(lane)];
                let (sector, failed) = l.erase?;
                if u32::from(sector) + 1 < LANE_SECTORS {
                    l.erase = Some((sector + 1, failed));
                } else {
                    *l = Lane::FREE;
                    return failed.map(Poll::Failed);
                }
            }
            Op::Record => self.mode = Mode::Table(0),
            Op::Tabled => {
                self.done |= 1;
                self.mode = Mode::Gather;
            }
            Op::Mark { block } => {
                self.done |= 1 << block;
                self.decode = None;
                self.lanes[lane_of(block)].erase = Some((0, None));
                return Some(Poll::Decoded(block));
            }
            Op::Forget => self.mode = Mode::Empty,
            Op::Part | Op::Clear | Op::Orphan | Op::Checked => {}
        }
        None
    }

    /// Read the next part of a slot after a reset.
    fn scan<F: Flash>(&mut self, flash: &mut F, lane: usize, slot: usize) -> Result<(), F::Error> {
        let Some(read) = self.slot_read.step(flash, slot_address(lane, slot))? else {
            return Ok(());
        };
        let l = &mut self.lanes[lane];
        if read.written {
            l.next = slot as u8 + 1;
            if read.whole {
                match l.block {
                    None => l.block = Some(read.block),
                    Some(b) if b != read.block => l.mixed = true,
                    _ => {}
                }
                if !l.holds(read.index) {
                    l.hold(read.index);
                    l.taken += 1;
                    l.whole += 1;
                }
            }
        }
        self.mode = match (slot + 1 < DATA, lane + 1 < LANES) {
            (true, _) => Mode::Scan {
                lane: lane as u8,
                slot: slot as u8 + 1,
            },
            (false, more) => {
                self.judge(lane);
                match more {
                    true => Mode::Scan {
                        lane: lane as u8 + 1,
                        slot: 0,
                    },
                    false => Mode::Gather,
                }
            }
        };
        Ok(())
    }

    /// After a reset, erase a lane that holds what is not wanted.
    fn judge(&mut self, lane: usize) {
        let Some(image) = self.image else {
            return;
        };
        let l = self.lanes[lane];
        let keep = match l.block {
            None => l.next == 0,
            Some(b) => {
                let need = usize::from(image.pieces(b));
                !l.mixed
                    && b < image.blocks
                    && usize::from(b) == lane + 1
                    && !self.is_done(b)
                    && need - min(need, usize::from(l.whole)) <= DATA - usize::from(l.next)
            }
        };
        if !keep {
            self.lanes[lane].erase = Some((0, None));
        }
    }

    fn gather<F: Flash>(&mut self, flash: &mut F, image: Image) -> Result<Poll, F::Error> {
        if let Some(q) = self.queue[0].as_mut() {
            let from = usize::from(q.wrote);
            let n = CHUNK.min(WRITTEN - from);
            let address = slot_address(usize::from(q.lane), usize::from(q.slot));
            flash.start_program(address + from as u32, &q.bytes[from..from + n])?;
            q.wrote += n as u16;
            if from + n < WRITTEN {
                return self.started(Op::Part);
            }
            let lane = q.lane;
            self.queue.rotate_left(1);
            self.queue[QUEUE - 1] = None;
            return self.started(Op::Slot { lane });
        }
        if let Some(lane) = self.lanes.iter().position(|l| l.erase.is_some()) {
            let (sector, _) = self.lanes[lane].erase.unwrap_or_default();
            flash.start_erase(lane_address(lane) + u32::from(sector) * SECTOR)?;
            return self.started(Op::LaneSector { lane: lane as u8 });
        }
        if self.decode.is_some() {
            return self.decode_step(flash);
        }
        let ready = self.lanes.iter().enumerate().find_map(|(lane, l)| {
            let b = l.block?;
            let n = usize::from(image.pieces(b));
            // A block is checked against the table's entry.
            (usize::from(l.whole) >= n && l.taken == l.whole && self.is_done(0))
                .then_some((lane, b, n))
        });
        match ready {
            Some((lane, block, n)) => {
                self.start_decode(lane, block, n);
                Ok(Poll::Again)
            }
            None => Ok(Poll::Idle),
        }
    }

    fn start_decode(&mut self, lane: usize, block: u8, n: usize) {
        self.decode = Some(Decode {
            lane: lane as u8,
            block,
            n: n as u8,
            points: Points::EMPTY,
            indices: [0; DATA],
            slots: [0; DATA],
            found: 0,
            scan: 0,
            writing: false,
            group: 0,
            next: 0,
            part: 0,
            read: false,
            bytes: [0; CHUNK],
            lacking: false,
            hashed: 0,
            wrote: 0,
            at: [None; GROUP],
            sha: Sha256::new(),
            header_ok: (block != 1).then_some(true),
            out: [[0; PIECE]; GROUP],
        });
    }

    /// Read the next part of the next slot of the lane decoded for the
    /// pieces to use: one written whole, of the block, not taken already.
    fn find_step<F: Flash>(&mut self, flash: &mut F) -> Result<Poll, F::Error> {
        let Some(d) = self.decode.as_mut() else {
            return Ok(Poll::Again);
        };
        let lane = usize::from(d.lane);
        if d.scan >= self.lanes[lane].next {
            // Not reached: the lane holds as many whole pieces as the block
            // has, each counted once.
            self.lanes[lane].erase = Some((0, Some(d.block)));
            self.decode = None;
            return Ok(Poll::Again);
        }
        let slot = usize::from(d.scan);
        let Some(read) = self.slot_read.step(flash, slot_address(lane, slot))? else {
            return Ok(Poll::Again);
        };
        d.scan += 1;
        let found = usize::from(d.found);
        if read.whole && read.block == d.block && !d.indices[..found].contains(&read.index) {
            d.indices[found] = read.index;
            d.slots[found] = slot as u8;
            d.found += 1;
        }
        if d.found == d.n {
            // Weighed by the steps that follow.
            match Points::start(&d.indices[..usize::from(d.n)]) {
                Ok(points) => d.points = points,
                // Not reached: the indices are distinct and below `CODED`.
                Err(_) => {
                    self.lanes[lane].erase = Some((0, Some(d.block)));
                    self.decode = None;
                }
            }
        }
        Ok(Poll::Again)
    }

    fn decode_step<F: Flash>(&mut self, flash: &mut F) -> Result<Poll, F::Error> {
        let Store {
            decode,
            table,
            lanes,
            op,
            check,
            ..
        } = self;
        let Some(d) = decode.as_mut() else {
            return Ok(Poll::Again);
        };
        if d.found < d.n {
            return self.find_step(flash);
        }
        if !d.points.weighed() {
            if d.points.weigh(WEIGH_ROWS) {
                d.start_group(0);
            }
            return Ok(Poll::Again);
        }
        let n = usize::from(d.n);
        let count = d.count();
        // Read the next part of the next piece the group wants, then add it
        // in: a step each, since the read alone is most of a stretch.
        if let Some(j) = (usize::from(d.next)..n).find(|&j| d.wants(j)) {
            let from = usize::from(d.part);
            let len = CHUNK.min(PIECE - from);
            let part = &mut d.bytes[..len];
            if !d.read {
                let slot = usize::from(d.slots[j]);
                flash.read(slot_address(usize::from(d.lane), slot) + from as u32, part)?;
                d.read = true;
                return Ok(Poll::Again);
            }
            d.read = false;
            for (out, at) in d.out.iter_mut().zip(&d.at).take(count) {
                if let Some(at) = at {
                    mul_add_part(&mut out[from..from + len], d.points.factor(at, j), part);
                }
            }
            match from + len {
                PIECE => (d.next, d.part) = (j as u8 + 1, 0),
                to => (d.next, d.part) = (j as u8, to as u8),
            }
            return Ok(Poll::Again);
        }
        let more = d.first() + count < n;
        if !d.writing {
            // Block 1's header, a step of its own, before the group's
            // first part is hashed.
            if d.header_ok.is_none() {
                d.header_ok = Some(d.out.as_flattened()[..HEADER_LEN] == table.header());
                return Ok(Poll::Again);
            }
            // The group hashed a part a step.
            let end = count * PIECE;
            let hashed = usize::from(d.hashed);
            if hashed < end {
                let to = end.min(hashed + HASH_PART);
                d.sha.update(&d.out.as_flattened()[hashed..to]);
                d.hashed = to as u16;
                return Ok(Poll::Again);
            }
            if more {
                d.start_group(d.group + 1);
                return Ok(Poll::Again);
            }
            let at = TABLE_HEAD + ENTRY * usize::from(d.block - 1);
            let hash = core::mem::take(&mut d.sha).finalize();
            let ok = d.header_ok == Some(true) && hash[..ENTRY] == table.bytes[at..at + ENTRY];
            if ok {
                d.writing = true;
                d.start_group(0);
            } else {
                lanes[usize::from(d.lane)].erase = Some((0, Some(d.block)));
                *decode = None;
            }
            return Ok(Poll::Again);
        }
        // Write the group, up to a page of the destination at a time.
        let bytes = count * PIECE;
        let wrote = usize::from(d.wrote);
        if wrote < bytes {
            let at = d.first() * PIECE + wrote;
            let o = (u32::from(d.block) - 1) * BLOCK_BYTES + at as u32;
            let (address, room) = match o.checked_sub(HEADER_LEN as u32) {
                None => (HEAD + HEADER_AT + o, HEADER_LEN - o as usize),
                Some(o) => (DFU.start + o, usize::MAX),
            };
            let len = (bytes - wrote)
                .min(CHUNK)
                .min(room)
                .min((PROGRAM_PAGE - address % PROGRAM_PAGE) as usize);
            let part = &d.out.as_flattened()[wrote..wrote + len];
            program_checked(flash, op, check, address, part, Op::Part)?;
            d.wrote += len as u16;
            return Ok(Poll::Again);
        }
        if more {
            d.start_group(d.group + 1);
            return Ok(Poll::Again);
        }
        let block = d.block;
        let mark = HEAD + DONE_AT + u32::from(block);
        program_checked(flash, op, check, mark, &[0], Op::Mark { block })?;
        Ok(Poll::Again)
    }
}

#[cfg(test)]
mod tests;
