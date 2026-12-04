//! Firmware images spreading over the mesh (spec "Updates over the mesh"):
//! how an image is named, its pieces, and the pace of its frames. The
//! node's side is in `node/relay/update.rs`, the frames in `wire.rs`. The
//! pieces' bytes, their coding, flash and signature check are the driver's
//! (`docs/core-interface.md`).

use crate::event::MAX_FRAME;
use crate::radio::{time_on_air, MIN_PREAMBLE_SYMBOLS};
use crate::tables::budget;
use crate::time::Duration;

/// An image as a heartbeat's section describes it. A version names one
/// image; block 0 carries its header's signed bytes and the signature of
/// the key it is named with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    /// The signed version number.
    pub version: u32,
    /// Blocks the image travels in, block 0 the block table; a node takes
    /// at most [`MAX_BLOCKS`].
    pub blocks: u8,
    /// Pieces in the last block, 1 to [`BLOCK_PIECES`]: with `blocks`, the
    /// pieces of every block ([`Image::pieces`]).
    pub last: u8,
    /// The key whose signature its block table carries: the policy takes
    /// only a key the node holds, and the proof checks under it.
    pub key: u8,
}

impl Image {
    /// The distinct pieces that give back block `b`, 0 past the last. The
    /// table holds [`TABLE_HEAD`] bytes and 8 of each other block's hash.
    pub fn pieces(&self, b: u8) -> u8 {
        match b {
            0 => table_pieces(self.blocks),
            _ if b >= self.blocks => 0,
            _ if b + 1 == self.blocks => self.last,
            _ => BLOCK_PIECES as u8,
        }
    }
}

/// Bytes that begin block 0: the header's 80 signed bytes and one
/// signature of them, 64 bytes (`bark-image`, `pieces.rs`, which asserts
/// the two agree).
pub const TABLE_HEAD: usize = 144;

/// Bytes of a block's entry in the table: the first of its SHA-256.
pub const ENTRY: usize = 8;

/// The pieces of the table of an image of `blocks`.
const fn table_pieces(blocks: u8) -> u8 {
    let entries = ENTRY * (blocks.saturating_sub(1) as usize);
    (TABLE_HEAD + entries).div_ceil(crate::wire::PIECE_BYTES) as u8
}

/// The pieces of the largest image's table, 3: what a node that seeks an
/// image keeps of it.
pub const TABLE_PIECES: u8 = table_pieces(MAX_BLOCKS as u8);

// One piece up to 13 blocks, two up to 44, three up to 48 (spec "Updates
// over the mesh").
const _: () = assert!(TABLE_PIECES == 3);
const _: () = assert!(table_pieces(13) == 1 && table_pieces(14) == 2);
const _: () = assert!(table_pieces(44) == 2 && table_pieces(45) == 3);

/// Any this many distinct pieces of a block give it back.
pub const BLOCK_PIECES: usize = 64;

/// Pieces a block can be sent as, indices 0 to 254: the code works in a
/// field of 256 elements, one of which is not a piece.
pub const PIECES: usize = 255;

/// What a node's heartbeat says of its images (spec "Packet formats").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    /// The version of the image it runs, 0 for none known.
    pub runs: u32,
    /// The image it seeks, else the one it gathers, else the one it holds
    /// whole, if any.
    pub image: Option<Image>,
    /// The blocks of that image it holds from the first: all of them when
    /// it holds it whole, else the first block it lacks; 0 while it seeks.
    pub complete: u8,
    /// The pieces it holds of block `complete`, the first it lacks.
    pub have: u8,
}

impl Section {
    /// Whether it gathers the image of `version` and lacks a block.
    pub fn gathers(&self, version: u32) -> bool {
        self.image
            .is_some_and(|i| i.version == version && self.complete < i.blocks)
    }

    /// The image it offers: the one it names, if it holds its proof, block
    /// 0. A node that seeks names what it lacks too, for the holders that
    /// stream to it, and offers nothing.
    pub fn offers(&self) -> Option<Image> {
        self.image.filter(|_| self.complete >= 1)
    }
}

/// The most blocks an image has, the table's among them: the lanes the
/// firmware keeps pieces in (`bark-image`, `pieces.rs`, which asserts
/// the two agree).
pub const MAX_BLOCKS: usize = 48;

/// The airtime of a full frame, a piece's, 138.6 ms.
pub const FULL_FRAME: Duration = time_on_air(MAX_FRAME as u8, MIN_PREAMBLE_SYMBOLS);

/// The pace: a full frame's airtime a hundred times over, 1 % of a
/// channel.
pub const PACE: Duration = FULL_FRAME.mul(100);

/// The fastest the duty cap lets a holder send pieces: one a refill of a
/// full frame, 138.6 ms × 600 / 59 = 1.41 s (spec "Duty cycle cap").
pub const FASTEST: Duration = budget::refill_time(FULL_FRAME);

const _: () = assert!(FASTEST.as_micros() / 10_000 == 140);

/// The most of a channel one holder's pieces take faster than the pace,
/// as an inverse: 1 in 30, 3.3 %. In the district it kept channels 2.0 %
/// busy, clear of the 3 to 4 % where the network collapses.
pub const GAP_FRAMES: u64 = 30;

/// The least time between a node's pieces on a channel, 4.16 s.
pub const GAP: Duration = FULL_FRAME.mul(GAP_FRAMES);

/// How many frames of the send queue may go before an update frame that
/// is due: the full frames the bucket refills in one [`PACE`], 9.83,
/// rounded, less the update frame itself, so a node at its cap sends one
/// about once a pace, as an idle one does.
pub const PASS: u8 = {
    let refilled = budget::most_on_air(PACE).as_micros() - budget::DEPTH.as_micros();
    let full = FULL_FRAME.as_micros();
    ((refilled + full / 2) / full - 1) as u8
};

const _: () = assert!(PASS == 9);

/// Channels a node sends update frames on within one [`PACE`]: it is
/// deaf on its home channel while it sends elsewhere.
pub const SERVED_CHANNELS: usize = 2;

/// How often a node's heartbeats carry its section when nothing makes
/// them carry it every time: one rotation an hour, so once on each channel.
pub const SECTION_EVERY: Duration = Duration::from_secs(3600);

/// How many of a gatherer's rotations of heartbeats a helper streams to it
/// after it last heard its section, said once a rotation: two ride out
/// one lost, and a stream to a gatherer that went stops within two.
pub const LEASE_ROTATIONS: u64 = 2;

/// How many worst-case rotations of heartbeats an image gathered over the
/// mesh listens for a node before it gives itself up. A listening receiver
/// loses about one heartbeat in ten (spec "Channel at boot"), so three
/// miss a lone neighbour one time in a thousand: a revert gives the image
/// up for good.
pub const HEARD_ROTATIONS: u64 = 3;

/// How long an image gathered over the mesh may run without hearing a
/// node, from its start: [`HEARD_ROTATIONS`] worst-case rotations, 13 ×
/// `heartbeat_max` each, and a heartbeat's lateness
/// ([`crate::node::heartbeat_lag`]), 3 × 195 s + 872.8 ms = 585.9 s at the
/// design's timing (spec "Heartbeat").
pub const fn heard_within(config: &crate::Config) -> Duration {
    Duration::from_micros(
        config
            .numbers
            .heartbeat_max
            .mul(crate::radio::CHANNELS as u64)
            .mul(HEARD_ROTATIONS)
            .as_micros()
            + crate::node::heartbeat_lag(config).as_micros(),
    )
}

/// Bytes of a heartbeat's section: the version it runs (4), its image's
/// version (4), key (1), blocks (1), last block's pieces (1), the
/// blocks it holds from the first (1), and the pieces it holds of the
/// block after them (1).
pub const SECTION_LEN: usize = 13;

/// The share of pieces a relay that lacked them missed, in percent: 20.5
/// in the district at the design rate, seed 1, over an update's first 6 h
/// (`docs/mesh-update-2026-11-07.md`).
pub const PIECE_LOSS_PERCENT: u64 = 20;

/// The pieces a helper sends of a block that a neighbour lacks `lacks`
/// of: enough at [`PIECE_LOSS_PERCENT`] lost.
pub const fn sweep_pieces(lacks: u8) -> u8 {
    let n = (lacks as u64 * 100).div_ceil(100 - PIECE_LOSS_PERCENT);
    if n < PIECES as u64 {
        n as u8
    } else {
        PIECES as u8
    }
}

/// How long a gather goes unfed, from its proof or its last piece, before
/// the node may seek a newer image. A holder that offered it tells its
/// section again at least every [`SECTION_EVERY`], and streams to it on a
/// lease once it hears that; a lease more rides out a telling lost, 3 600
/// s + 2 × 195 s + 872.8 ms = 3 990.9 s at the design's timing
/// (spec "Updates over the mesh"). A gather that is fed holds its place
/// against any offer.
pub const fn fed_within(config: &crate::Config) -> Duration {
    let rotation = config
        .numbers
        .heartbeat_max
        .mul(crate::radio::CHANNELS as u64);
    Duration::from_micros(
        SECTION_EVERY.as_micros()
            + rotation.mul(LEASE_ROTATIONS).as_micros()
            + crate::node::heartbeat_lag(config).as_micros(),
    )
}

/// How long a sleepy node that seeks or gathers listens after its anchor's slot
/// heartbeat, and after each piece of the run that follows it, for the
/// next: a full frame and the time the anchor takes from the end of one
/// transmission to the start of the next, its check of the channel within
/// it. The bench measured 8.0 to 19.4 ms of that between the pieces of a
/// run (`docs/sleepy-receive-2026-11-12.md`); 25 ms covers it.
pub const SLOT_LISTEN: Duration = Duration::from_micros(FULL_FRAME.as_micros() + 25_000);

/// A piece of the table the node seeks, or of a block it gathers, for
/// the driver to keep (`Action::StorePiece`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// The block.
    pub block: u8,
    /// Which of the block's [`PIECES`] it is.
    pub index: u8,
    /// Its bytes, as the frame carried them.
    pub bytes: [u8; crate::wire::PIECE_BYTES],
}
