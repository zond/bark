//! What the T-Echo firmware and its loader must agree on: the flash
//! [`layout`], the external flash driver (`ext_flash`), the [`Header`] a
//! staged image travels with, the loader's [`record`] of it, signatures
//! (`sign`), read-out [`protect`]ion, the 32.768 kHz clock start
//! (`lfclk`), the words [`kept`] in RAM across a reset, the [`code`] of
//! update blocks, the store of gathered pieces (`pieces`), the update
//! [`policy`], images given up (`given_up`) and the battery's
//! [`discharge`] log (spec "Updates over the mesh").
//! `docs/mesh-update-2026-10-25.md` is the design.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(test)]
extern crate std;

#[cfg(feature = "boot")]
pub mod boot;
pub mod code;
pub mod discharge;
#[cfg(feature = "boot")]
pub mod ext_flash;
#[cfg(feature = "boot")]
pub mod given_up;
pub mod kept;
pub mod layout;
#[cfg(feature = "lfclk")]
pub mod lfclk;
#[cfg(feature = "boot")]
pub mod pieces;
pub mod policy;
pub mod protect;
pub mod record;
pub mod sign;

/// Seconds a new image has to confirm itself before the watchdog resets
/// the node and the loader swaps the previous image back: above the
/// 585.9 s a mesh image may need to hear a node
/// (`bark_proto::update::heard_within`; spec "Updates over the mesh").
/// The loader is never updated, so it holds the longest bound any image
/// needs.
pub const TRIAL_SECONDS: u32 = 600;

/// Bytes of a header: 80 of fields, two slots of a key byte and a
/// 64-byte Ed25519 signature (RFC 8032), and 46 zero bytes.
pub const HEADER_LEN: usize = 256;

/// The first bytes of every header.
pub const MAGIC: [u8; 4] = *b"bark";

/// This header's layout.
pub const FORMAT: u8 = 2;

/// The bytes of [`Header::hash`]: SHA-256 (FIPS 180-4).
pub const HASH_LEN: usize = 32;

/// What travels in front of an image to be staged.
///
/// ```text
/// 0   magic "bark"
/// 4   format, 2
/// 5   3 bytes, zero
/// 8   version, u32 little-endian, raised with every image
/// 12  length of the image in bytes, u32 little-endian
/// 16  SHA-256 of the image's bytes
/// 48  SHA-256 of the entries of its block table (`pieces`), so that the
///     table, which begins with bytes 0..80 and one signature of them,
///     proves the rest
/// 80  2 slots of 65 bytes, each a byte naming a key, then an Ed25519
///     signature (RFC 8032) of bytes 0..80 by that key; zero if empty
/// 210 46 bytes, zero
/// ```
///
/// [`Header`] holds bytes 0..80; `sign` reads the slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The image's version: an image is staged only above the running one's.
    pub version: u32,
    /// The image's bytes, from the start of [`layout::ACTIVE`].
    pub length: u32,
    /// SHA-256 of those bytes.
    pub hash: [u8; HASH_LEN],
    /// SHA-256 of the block table's entries of blocks 1 on
    /// (`pieces::table_hash`).
    pub table: [u8; HASH_LEN],
}

/// Why a header was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    /// Not a header: the magic is wrong.
    Magic,
    /// A format this firmware does not read.
    Format(u8),
    /// An image of no bytes, or larger than the slot it must run from.
    Length(u32),
}

impl Header {
    /// The header as bytes.
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[0..4].copy_from_slice(&MAGIC);
        b[4] = FORMAT;
        b[8..12].copy_from_slice(&self.version.to_le_bytes());
        b[12..16].copy_from_slice(&self.length.to_le_bytes());
        b[16..48].copy_from_slice(&self.hash);
        b[48..80].copy_from_slice(&self.table);
        b
    }

    /// A header from bytes, if it is one this firmware can stage.
    pub fn decode(b: &[u8; HEADER_LEN]) -> Result<Header, HeaderError> {
        if b[0..4] != MAGIC {
            return Err(HeaderError::Magic);
        }
        if b[4] != FORMAT {
            return Err(HeaderError::Format(b[4]));
        }
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let length = word(12);
        if length == 0 || length > layout::ACTIVE.len {
            return Err(HeaderError::Length(length));
        }
        let mut hash = [0u8; HASH_LEN];
        hash.copy_from_slice(&b[16..48]);
        let mut table = [0u8; HASH_LEN];
        table.copy_from_slice(&b[48..80]);
        Ok(Header {
            version: word(8),
            length,
            hash,
            table,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> Header {
        Header {
            version: 7,
            length: 167_996,
            hash: core::array::from_fn(|i| i as u8),
            table: core::array::from_fn(|i| 0x80 | i as u8),
        }
    }

    #[test]
    fn a_header_round_trips() {
        assert_eq!(Header::decode(&header().encode()), Ok(header()));
    }

    #[test]
    fn the_bytes_are_the_documented_ones() {
        let b = header().encode();
        assert_eq!(&b[0..8], b"bark\x02\0\0\0");
        assert_eq!(&b[8..12], &7u32.to_le_bytes());
        assert_eq!(&b[12..16], &167_996u32.to_le_bytes());
        assert_eq!(b[16], 0);
        assert_eq!(b[47], 31);
        assert_eq!(b[48], 0x80);
        assert_eq!(b[79], 0x80 | 31);
        assert!(b[80..].iter().all(|&x| x == 0));
    }

    #[test]
    fn a_wrong_header_is_refused() {
        let mut b = header().encode();
        b[0] = b'B';
        assert_eq!(Header::decode(&b), Err(HeaderError::Magic));
        let mut b = header().encode();
        b[4] = 1;
        assert_eq!(Header::decode(&b), Err(HeaderError::Format(1)));
        let too_long = layout::ACTIVE.len + 1;
        let b = Header {
            length: too_long,
            ..header()
        }
        .encode();
        assert_eq!(Header::decode(&b), Err(HeaderError::Length(too_long)));
        let b = Header {
            length: 0,
            ..header()
        }
        .encode();
        assert_eq!(Header::decode(&b), Err(HeaderError::Length(0)));
    }
}
