//! Identifiers of nodes and messages (spec "Addresses", "Packet formats").

use crate::position::Position;

/// A node's identifier, six opaque bytes (spec "Node identity"). Zero
/// names no node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct NodeId(pub [u8; NodeId::LEN]);

impl NodeId {
    /// Bytes in an ID (spec "Node identity").
    pub const LEN: usize = 6;

    /// No node: a record with no parent, and a node configured with it
    /// draws its own.
    pub const NONE: NodeId = NodeId([0; NodeId::LEN]);

    /// The ID whose bytes are the low 48 bits of `n`, big-endian.
    pub const fn from_u64(n: u64) -> NodeId {
        let b = n.to_be_bytes();
        NodeId([b[2], b[3], b[4], b[5], b[6], b[7]])
    }

    /// The ID as a number, the inverse of [`NodeId::from_u64`].
    pub const fn to_u64(self) -> u64 {
        let b = self.0;
        u64::from_be_bytes([0, 0, b[0], b[1], b[2], b[3], b[4], b[5]])
    }

    /// The last byte, which sets the node's heartbeat interval
    /// (spec "Heartbeat").
    pub const fn last(self) -> u8 {
        self.0[NodeId::LEN - 1]
    }
}

/// A message's long ID (spec "Packet formats"): its ID, which the ACK,
/// the phone link and the mailbox carry, and the top 16 bits of the
/// 64-bit FNV-1a hash of the same bytes. A node knows a message by it and
/// sends it whole only in a notice (spec "Notices"); every hop computes it
/// with [`MsgId::of`] from fields no hop changes.
///
/// Among n messages about n²/2³³ pairs share the 32-bit ID, one pair
/// among 93 000 messages; with the long ID n²/2⁴⁹, one among 24 million.
// The ID first, so that the order is the ID's; size 8, align 4, so a
// record and a delivered entry keep their sizes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MsgId {
    id: u32,
    top: u16,
    // A byte of the padding with one value, so that an `Option` of a long
    // ID, as a relay keeps its application's message, is no larger.
    pad: Pad,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
enum Pad {
    Zero = 0,
}

impl core::fmt::Debug for MsgId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "MsgId({:08x}:{:04x})", self.id, self.top)
    }
}

impl MsgId {
    /// Bytes of a long ID as a kept record stores it and a notice carries
    /// it ([`MsgId::to_bytes`]).
    pub(crate) const LEN: usize = 6;

    /// The long ID of a message to `(dst_pos, dst_id)` carrying `payload`,
    /// over the three in wire bytes, concatenated. FNV-1a because the
    /// phone app computes the ID too. The top bits of the 64-bit hash, as
    /// its low bits go together with the 32-bit hash's: bit 0 of each is
    /// the parity of the bytes' bit 0.
    pub fn of(dst_pos: Position, dst_id: NodeId, payload: &[u8]) -> MsgId {
        let parts: [&[u8]; 3] = [&dst_pos.encode(), &dst_id.0, payload];
        MsgId {
            id: fnv1a(&parts),
            top: (fnv1a_64(&parts) >> 48) as u16,
            pad: Pad::Zero,
        }
    }

    /// The ID that leaves the node: in the ACK, over the phone link and in
    /// the mailbox. It names the message only where one is meant, as an
    /// ACK answers the one hand-over under way (spec "The ACK").
    pub const fn wire(self) -> WireId {
        WireId(self.id)
    }

    /// Its bytes, big-endian, as a record kept across a reset stores them
    /// and a notice carries them: the ID, then the top 16 bits.
    pub(crate) fn to_bytes(self) -> [u8; MsgId::LEN] {
        let [a, b, c, d] = self.id.to_be_bytes();
        let [e, f] = self.top.to_be_bytes();
        [a, b, c, d, e, f]
    }

    /// The long ID [`MsgId::to_bytes`] gave.
    pub(crate) fn from_bytes(b: [u8; MsgId::LEN]) -> MsgId {
        MsgId {
            id: u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            top: u16::from_be_bytes([b[4], b[5]]),
            pad: Pad::Zero,
        }
    }

    /// The own ID of the notice of `kind` of this message (spec
    /// "Notices"): the kind XORed into the 32-bit ID's lowest byte, so
    /// that a message and its two notices differ in what an ACK carries.
    /// Its own inverse: the notice's ID gives back the message's.
    pub const fn notice(self, kind: crate::wire::NoticeKind) -> MsgId {
        MsgId {
            id: self.id ^ kind.code() as u32,
            top: self.top,
            pad: Pad::Zero,
        }
    }

    /// Stands in an unused place of a table; no lookup reaches it.
    pub(crate) const UNUSED: MsgId = MsgId {
        id: 0,
        top: 0,
        pad: Pad::Zero,
    };
}

#[cfg(test)]
impl MsgId {
    /// The long ID of a test's message `n`.
    pub(crate) fn test(n: u32) -> MsgId {
        MsgId::of(Position::default(), NodeId::NONE, &n.to_be_bytes())
    }
}

/// Two unique payloads to one destination that share the ID and not the
/// long ID (spec "Packet formats"), found by a search: four bytes that
/// differ share an ID far more seldom than random bits. The destination
/// is `Node::new(Config::default(), 1)` at the default position.
#[cfg(test)]
pub(crate) fn sharing_an_id() -> (Position, NodeId, [[u8; 4]; 2]) {
    let (pos, dst) = (Position::default(), NodeId([45, 236, 137, 2, 92, 193]));
    let pair = [61_134_650u32, 67_108_870].map(u32::to_le_bytes);
    let [a, b] = pair.map(|p| MsgId::of(pos, dst, &p));
    assert!(a.wire() == b.wire() && a != b, "{a:?} {b:?}");
    (pos, dst, pair)
}

/// A message's ID as it leaves the node (spec "Packet formats"): the
/// 32-bit FNV-1a hash in [`MsgId`], carried by the ACK, the phone link and
/// the mailbox. Two messages may share one, so it is never taken back for
/// a message's identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WireId(pub u32);

/// 32-bit FNV-1a of `parts`, concatenated. The message ID, the stored
/// records' checks and the phone's own copies of both use it, so one
/// definition keeps them the same.
pub fn fnv1a(parts: &[&[u8]]) -> u32 {
    // Plain loops: an unoptimised build, as the simulator's tests are,
    // hashes every message through here.
    let mut h: u32 = 0x811c_9dc5;
    for part in parts {
        for &b in *part {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    }
    h
}

/// 64-bit FNV-1a of `parts`, concatenated, for the long ID.
fn fnv1a_64(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &b in *part {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_is_as_published() {
        assert_eq!(fnv1a(&[]), 0x811c_9dc5);
        assert_eq!(fnv1a(&[b""]), 0x811c_9dc5);
        assert_eq!(fnv1a(&[b"a"]), 0xe40c_292c);
        assert_eq!(fnv1a(&[b"foobar"]), 0xbf9c_f968);
        assert_eq!(fnv1a(&[b"foo", b"", b"bar"]), 0xbf9c_f968);
    }

    #[test]
    fn fnv1a_64_is_as_published() {
        assert_eq!(fnv1a_64(&[b""]), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(&[b"a"]), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(&[b"foobar"]), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a_64(&[b"foo", b"", b"bar"]), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn msg_id_is_fnv1a_over_the_concatenation() {
        let p = Position::from_degrees(50.45, 30.52);
        let leaf = NodeId([1, 2, 3, 4, 5, 6]);
        let mut all = [0u8; 7 + 6 + 5];
        all[..7].copy_from_slice(&p.encode());
        all[7..13].copy_from_slice(&leaf.0);
        all[13..].copy_from_slice(b"hello");
        let id = MsgId::of(p, leaf, b"hello");
        assert_eq!(id.wire(), WireId(fnv1a(&[&all])));
        assert_eq!(id.top, (fnv1a_64(&[&all]) >> 48) as u16);
    }

    #[test]
    fn a_long_id_round_trips_its_bytes() {
        let id = MsgId::of(Position::from_degrees(50.45, 30.52), NodeId([9; 6]), b"x");
        assert_eq!(MsgId::from_bytes(id.to_bytes()), id);
        assert_eq!(id.to_bytes()[..4], id.wire().0.to_be_bytes());
    }

    /// spec "Notices": a message and its two notices have three IDs, in
    /// the 32 bits an ACK carries; the kind in the lowest byte, the top 16
    /// bits kept, each its own inverse.
    #[test]
    fn a_notice_s_id_is_the_kind_in_the_lowest_byte() {
        use crate::wire::NoticeKind::{Arrived, NotThere};
        let id = MsgId::of(Position::from_degrees(50.45, 30.52), NodeId([9; 6]), b"x");
        let (arrived, not_there) = (id.notice(Arrived), id.notice(NotThere));
        let wires = [id.wire(), arrived.wire(), not_there.wire()];
        for (i, a) in wires.iter().enumerate() {
            for b in &wires[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(arrived.wire().0, id.wire().0 ^ 13);
        assert_eq!(not_there.wire().0, id.wire().0 ^ 14);
        assert_eq!(arrived.wire().0 & !0xff, id.wire().0 & !0xff);
        assert_eq!((arrived.top, not_there.top), (id.top, id.top));
        assert_eq!(arrived.notice(Arrived), id);
        assert_eq!(not_there.notice(NotThere), id);
    }

    #[test]
    fn sizes() {
        // A record and a delivered entry keep their sizes (spec "Bounds").
        assert_eq!(core::mem::size_of::<MsgId>(), 8);
        assert_eq!(core::mem::align_of::<MsgId>(), 4);
        assert_eq!(core::mem::size_of::<Option<MsgId>>(), 8);
    }

    #[test]
    fn numbers_are_the_low_48_bits() {
        let id = NodeId::from_u64(0xffff_0102_0304_0506);
        assert_eq!(id, NodeId([1, 2, 3, 4, 5, 6]));
        assert_eq!(id.to_u64(), 0x0102_0304_0506);
        assert_eq!(id.last(), 6);
    }

    #[test]
    fn every_field_counts() {
        let p = Position::from_degrees(50.45, 30.52);
        let a = MsgId::of(p, NodeId([1, 2, 3, 4, 5, 6]), b"a");
        assert_ne!(
            a,
            MsgId::of(
                Position {
                    lat: p.lat + 1,
                    ..p
                },
                NodeId([1, 2, 3, 4, 5, 6]),
                b"a"
            )
        );
        assert_ne!(a, MsgId::of(p, NodeId([1, 2, 3, 4, 5, 7]), b"a"));
        assert_ne!(a, MsgId::of(p, NodeId([1, 2, 3, 4, 5, 6]), b"b"));
        assert_ne!(a, MsgId::of(p, NodeId([1, 2, 3, 4, 5, 6]), b"a\0"));
    }
}
