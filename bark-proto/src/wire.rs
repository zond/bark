//! Encoding and decoding of every packet in spec "Packet formats". The
//! choices the spec leaves open are listed in `docs/core-interface.md`,
//! "The wire formats".
//!
//! This code speaks format [`FORMAT`] only: it rejects a DATA, ACK, ask,
//! status or notice of any other, and reads every heartbeat, whose first
//! [`HEARTBEAT_LEN`] bytes, section and timing never change, keeping the
//! formats its sender speaks ([`Formats`]), and every piece. Lengths, in bytes:
//!
//! ```text
//! HEARTBEAT  first format flags id pos                            = 13
//! ACK        first format msg from to                             = 18
//! DATA       first format dst_hop src_hop dst_pos dst_id wrong
//!            hops payload                                         = 29 + payload,
//!                                                    30 from 128 hops, 31 from 16 384
//! HEARTBEAT  + section: runs version key blocks last complete have = 26
//! HEARTBEAT  + timing, after the section if any               = 15, 28
//! PIECE      first format version block index bytes               = 255
//! NOTICE     first format dst_hop src_hop channel id              = 21
//! ASK        first format to from                                 = 14
//! STATUS     first format to from flags battery heard strong
//!            proven gps version gathers blocks complete have
//!            address                                              = 39
//! ```

use crate::event::MAX_FRAME;
use crate::ids::{MsgId, NodeId, WireId};
use crate::node::NeighbourCounts;
use crate::position::{Position, ShortName};
use crate::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS};
use crate::status::{Battery, Status};
use crate::time::Duration;
use crate::update::{Image, Section, SECTION_LEN};

/// The wire format this code speaks, and so sends and reads.
pub const FORMAT: u8 = 2;

/// The packet formats a node speaks, as the second byte of its heartbeat
/// or piece tells them (spec "Packet formats"): of formats 1 to 31, the
/// newest in the low five bits, 0 for none of them, and in the high three
/// how many formats just below it the node speaks too, a count that
/// reaches below format 1 read as reaching down to 1. Every byte means
/// something, so none is rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formats(pub u8);

/// The bits of [`Formats`] that hold the newest.
const NEWEST_MASK: u8 = 0x1f;
/// Where the count of older formats begins.
const OLDER_SHIFT: u32 = 5;

impl Formats {
    /// What this node speaks: [`FORMAT`] alone.
    pub const OURS: Formats = Formats(FORMAT);

    /// The newest format spoken, 0 for none of formats 1 to 31.
    pub const fn newest(self) -> u8 {
        self.0 & NEWEST_MASK
    }

    /// The oldest format spoken: the newest less the count, not below 1;
    /// above the newest when that is 0.
    pub const fn oldest(self) -> u8 {
        let low = self.newest().saturating_sub(self.0 >> OLDER_SHIFT);
        if low < 1 {
            1
        } else {
            low
        }
    }

    /// Whether format `f` is spoken.
    pub const fn speaks(self, f: u8) -> bool {
        f >= self.oldest() && f <= self.newest()
    }

    /// The newest format both speak, if any: the one two nodes use.
    pub const fn shared(self, other: Formats) -> Option<u8> {
        let (a, b) = (self.newest(), other.newest());
        let newest = if a < b { a } else { b };
        let (a, b) = (self.oldest(), other.oldest());
        let oldest = if a > b { a } else { b };
        if newest >= oldest {
            Some(newest)
        } else {
            None
        }
    }

    /// Whether the two share a format: each speaks it.
    pub const fn shares(self, other: Formats) -> bool {
        self.shared(other).is_some()
    }
}

// Field widths.
const FIRST_LEN: usize = 1;
const FORMAT_LEN: usize = 1;
const FLAGS_LEN: usize = 1;
const POS_LEN: usize = Position::WIRE_LEN;
const SHORT_LEN: usize = 4;
const MSG_ID_LEN: usize = 4;
const ID_LEN: usize = NodeId::LEN;
const WRONG_LEN: usize = 1;
/// The hop count's shortest form, and its longest (spec "Hop count").
const HOPS_SHORT: usize = 1;
const HOPS_LONG: usize = 3;
/// A count written in 7-bit groups, as the hop count is
/// (spec "Packet formats"): bits of the count in each byte, and the top
/// bit, which says another byte follows.
const GROUP_BITS: u32 = 7;
const GROUP_MORE: u8 = 0x80;

// First byte.
const FIRST: usize = 0;
// Set in an ACK: the answer. Clear, the top bit tells a heartbeat from DATA.
const ANSWER_BIT: u8 = 0x40;
const HEARTBEAT_BIT: u8 = 0x80;
// In an ACK, the top bit is the seen flag (spec "The ACK").
const SEEN_BIT: u8 = HEARTBEAT_BIT;
/// An ACK's `wait`, below its two top bits: the code of the longest wait
/// it asks for.
pub const WAIT_MASK: u8 = 0x3f;
// In a DATA, below its two top bits: the notify bit (spec "Notices"), then
// `aux`, the sender's home channel or a frame's kind.
const NOTIFY_BIT: u8 = 0x20;
const KIND_MASK: u8 = 0x1f;
const DATA_LOW: u8 = NOTIFY_BIT | KIND_MASK;
// A heartbeat's sender's role, then its home channel.
const ROLE_SHIFT: u32 = 4;
const ROLE_MASK: u8 = 0x30;
const CHANNEL_MASK: u8 = 0x0f;
const _: () = assert!(
    HEARTBEAT_BIT | ANSWER_BIT | ROLE_MASK | CHANNEL_MASK == 0xff
        && SEEN_BIT | ANSWER_BIT | WAIT_MASK == 0xff
        && HEARTBEAT_BIT | ANSWER_BIT | NOTIFY_BIT | KIND_MASK == 0xff,
    "spec \"Packet formats\": each bit of the first byte has one meaning"
);
// The channel field of a bench frame's first byte: no node's home.
const BENCH_CHANNEL: u8 = CHANNEL_MASK;
const _: () = assert!(Channel::new(BENCH_CHANNEL).is_none());

/// The first byte of a firmware bench frame: a heartbeat byte on channel
/// 15, which no node sends and every node rejects.
pub const BENCH_FIRST: u8 = HEARTBEAT_BIT | BENCH_CHANNEL;

// The second byte, the format version.
const VERSION: usize = FIRST + FIRST_LEN;

// HEARTBEAT.
const HEARTBEAT_FLAGS: usize = VERSION + FORMAT_LEN;
const HEARTBEAT_ID: usize = HEARTBEAT_FLAGS + FLAGS_LEN;
// The flags byte: what follows the first 13 bytes, what the frame asks,
// the kind of the sender's position, and the channel it is sent on.
const SECTION: u8 = 0x80;
const TIMING: u8 = 0x40;
const PING: u8 = 0x20;
const MAP_POINT: u8 = 0x10;
const CARRIED: u8 = 0x08;
const _: () = assert!(
    SECTION | TIMING | PING | MAP_POINT | CARRIED | SENT_BITS == 0xff,
    "spec \"Packet formats\": each bit of the flags byte has one meaning"
);
const HEARTBEAT_POS: usize = HEARTBEAT_ID + ID_LEN;
/// HEARTBEAT length.
pub const HEARTBEAT_LEN: usize = HEARTBEAT_POS + SHORT_LEN;
// Where an update's section begins, after the first 13 bytes every format
// keeps.
const HEARTBEAT_SECTION: usize = HEARTBEAT_LEN;
/// The timing's length, two bytes (spec "Packet formats").
pub const TIMING_LEN: usize = 2;
/// HEARTBEAT's longest: with the update's section and the timing, 28.
pub const HEARTBEAT_MAX: usize = HEARTBEAT_LEN + SECTION_LEN + TIMING_LEN;
/// The largest timing, 65 535 units, 786 s: past the longest rotation,
/// 13 × 15 s (`node.rs` asserts it against the configuration).
pub const MAX_TIMING: u16 = u16::MAX;
/// The timing's unit (spec "Heartbeat"): longer than a slot heartbeat on
/// a clear channel takes to start, so that one on time carries none.
pub const TIMING_UNIT: Duration = Duration::from_millis(12);

// ACK.
const ACK_ID: usize = VERSION + FORMAT_LEN;
const ACK_FROM: usize = ACK_ID + MSG_ID_LEN;
const ACK_TO: usize = ACK_FROM + ID_LEN;
/// ACK length (spec "Packet formats": 18).
pub const ACK_LEN: usize = ACK_TO + ID_LEN;

// DATA.
const DATA_DST_HOP: usize = VERSION + FORMAT_LEN;
const DATA_SRC_HOP: usize = DATA_DST_HOP + ID_LEN;
const DATA_DST_POS: usize = DATA_SRC_HOP + ID_LEN;
const DATA_DST_ID: usize = DATA_DST_POS + POS_LEN;
const DATA_WRONG: usize = DATA_DST_ID + ID_LEN;
const DATA_HOPS: usize = DATA_WRONG + WRONG_LEN;
/// DATA header length with the count's shortest form, below 128
/// (spec "Packet formats": 29).
pub const DATA_HEADER_LEN: usize = DATA_HOPS + HOPS_SHORT;
/// DATA header length with the count's longest form: 31.
pub const DATA_HEADER_MAX: usize = DATA_HOPS + HOPS_LONG;

/// A hand-over count (spec "Hop count").
pub type Hops = u32;
/// The largest count, the longest form's 21 bits: 2 097 151
/// (spec "Hop count").
pub const MAX_HOPS: Hops = (1 << (GROUP_BITS * HOPS_LONG as u32)) - 1;

/// Largest application payload: [`MAX_FRAME`] less the longest DATA
/// header, 255 − 31 = 224 bytes, since the count grows on the way and a
/// full frame cannot.
pub const MAX_PAYLOAD: usize = MAX_FRAME - DATA_HEADER_MAX;

/// The bytes the count `v` takes: as many 7-bit groups as it needs, at
/// most `longest`.
const fn groups_len(v: u32, longest: usize) -> usize {
    let mut n = 1;
    while n < longest && v >> (GROUP_BITS * n as u32) != 0 {
        n += 1;
    }
    n
}

/// The DATA header's length for a count of `hops`.
pub const fn data_header_len(hops: Hops) -> usize {
    DATA_HOPS + groups_len(hops, HOPS_LONG)
}

/// Write `v` at `b[0..]` in its form of at most `longest` groups, the most
/// significant first; returns its length.
fn put_groups(b: &mut [u8], v: u32, longest: usize) -> usize {
    let n = groups_len(v, longest);
    for (i, byte) in b[..n].iter_mut().enumerate() {
        let group = (v >> (GROUP_BITS * (n - 1 - i) as u32)) as u8 & !GROUP_MORE;
        *byte = group | if i + 1 < n { GROUP_MORE } else { 0 };
    }
    n
}

/// Why a count in 7-bit groups did not read.
enum GroupsError {
    /// The bytes ended where the form says another follows.
    Short,
    /// A form longer than the count needs, or one that runs past the
    /// longest: each count has one form.
    Form,
}

/// The count at `b[0..]` in at most `longest` groups, and its length.
fn get_groups(b: &[u8], longest: usize) -> Result<(u32, usize), GroupsError> {
    let mut v: u32 = 0;
    for i in 0..longest {
        let byte = *b.get(i).ok_or(GroupsError::Short)?;
        if i == 0 && byte == GROUP_MORE {
            return Err(GroupsError::Form);
        }
        v = v << GROUP_BITS | u32::from(byte & !GROUP_MORE);
        if byte & GROUP_MORE == 0 {
            return Ok((v, i + 1));
        }
    }
    Err(GroupsError::Form)
}

// The frames from node to node (spec "Packet formats").
/// DATA `aux` of the update's piece (spec "Updates over the mesh").
pub const PIECE_AUX: u8 = 15;
const _: () = assert!(Channel::new(PIECE_AUX).is_none());
const BODY: usize = VERSION + FORMAT_LEN;
const PIECE_VERSION: usize = BODY;
const PIECE_BLOCK: usize = PIECE_VERSION + 4;
const PIECE_INDEX: usize = PIECE_BLOCK + 1;
/// Where a piece's bytes start in its frame: the driver writes them there
/// (`Action::Serve`).
pub const PIECE_HEADER_LEN: usize = PIECE_INDEX + 1;
/// A piece's bytes: what a full frame holds after the piece's header.
pub const PIECE_BYTES: usize = MAX_FRAME - PIECE_HEADER_LEN;

const _: () = assert!(PIECE_HEADER_LEN == 8 && PIECE_BYTES == 247);

// A notice: the DATA header's `dst_hop` and `src_hop` at their places, so
// that every other node can stop reading after 8 bytes.
const NOTICE_DST_HOP: usize = BODY;
const NOTICE_SRC_HOP: usize = NOTICE_DST_HOP + ID_LEN;
const NOTICE_CHANNEL: usize = NOTICE_SRC_HOP + ID_LEN;
const NOTICE_ID: usize = NOTICE_CHANNEL + 1;
/// A notice's length (spec "Packet formats": 21).
pub const NOTICE_LEN: usize = NOTICE_ID + MsgId::LEN;
const _: () = assert!(NOTICE_DST_HOP == DATA_DST_HOP && NOTICE_SRC_HOP == DATA_SRC_HOP);
const _: () = assert!(NOTICE_LEN == 21);

/// DATA `aux` of a neighbour's status asked, and told (spec "Neighbour status").
pub const ASK_AUX: u8 = 16;
/// See [`ASK_AUX`].
pub const STATUS_AUX: u8 = 17;
// The node asked or answered first, so that every other node on the
// channel can stop reading after 8 bytes, as at a DATA's `dst_hop`.
const STATUS_TO: usize = BODY;
const STATUS_FROM: usize = STATUS_TO + ID_LEN;
/// A status asked's length: whom, and who asks (spec "Neighbour status").
pub const ASK_LEN: usize = STATUS_FROM + ID_LEN;
const STATUS_FLAGS: usize = ASK_LEN;
const STATUS_BATTERY: usize = STATUS_FLAGS + FLAGS_LEN;
const STATUS_HEARD: usize = STATUS_BATTERY + 1;
const STATUS_STRONG: usize = STATUS_HEARD + 1;
const STATUS_PROVEN: usize = STATUS_STRONG + 1;
const STATUS_CN0: usize = STATUS_PROVEN + 1;
const STATUS_AGE: usize = STATUS_CN0 + 1;
const STATUS_VERSION: usize = STATUS_AGE + 1;
const STATUS_GATHERS: usize = STATUS_VERSION + VERSION_LEN;
const STATUS_BLOCKS: usize = STATUS_GATHERS + VERSION_LEN;
const STATUS_COMPLETE: usize = STATUS_BLOCKS + 1;
const STATUS_HAVE: usize = STATUS_COMPLETE + 1;
const STATUS_ADDRESS: usize = STATUS_HAVE + 1;
/// Bytes of the status itself, after whom and from whom: what the phone
/// link passes on as it is (spec "Phone link").
pub const STATUS_LEN: usize = STATUS_ADDRESS + POS_LEN - ASK_LEN;
/// A status told's length (spec "Neighbour status").
pub const STATUS_FRAME_LEN: usize = ASK_LEN + STATUS_LEN;
// An image's version is 4 bytes, as in a heartbeat's section.
const VERSION_LEN: usize = 4;
// The status's flags.
const ADDRESSED: u8 = 0x01;
const STATUS_SLEEPY: u8 = 0x02;
const ANCHORED: u8 = 0x04;
const STATUS_CARRIED: u8 = 0x08;
const USB: u8 = 0x10;
// The battery byte: at or below the low level, and not read. A percent
// above the low level is never 0, and never above 100.
const BATTERY_LOW: u8 = 0;
const BATTERY_NOT_READ: u8 = u8::MAX;
const _: () = assert!(
    crate::tables::neighbours::NEIGHBOURS <= u8::MAX as usize,
    "a neighbour count fits a byte"
);
const _: () = assert!(ASK_LEN == 14 && STATUS_LEN == 25 && STATUS_FRAME_LEN == 39);

const _: () = assert!(HEARTBEAT_LEN == 13 && ACK_LEN == 18);
const _: () = assert!(DATA_HEADER_LEN == 29 && DATA_HEADER_MAX == 31);
const _: () = assert!(MAX_HOPS == 2_097_151);
const _: () = assert!(MAX_PAYLOAD == 224);

/// Whether a frame of `len` bytes takes as long on air as one `less`
/// bytes shorter: the bytes fill a block of symbols already begun. The
/// version and flags bytes were placed so (roadmap D77).
const fn free(len: usize, less: usize) -> bool {
    time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS).as_micros()
        == time_on_air((len - less) as u8, MIN_PREAMBLE_SYMBOLS).as_micros()
}
const _: () = assert!(
    free(HEARTBEAT_LEN, FORMAT_LEN + FLAGS_LEN) && free(ACK_LEN, FORMAT_LEN),
    "the version and flags bytes cost no airtime"
);
const _: () = assert!(
    !free(HEARTBEAT_LEN + 1, 1),
    "the heartbeat's 13 bytes fill their blocks: a byte appended costs one"
);
const _: () = assert!(
    free(HEARTBEAT_LEN + TIMING_LEN, 1) && free(HEARTBEAT_MAX, TIMING_LEN),
    "the timing's second byte costs nothing, and the timing nothing after the section"
);
const _: () = assert!(HEARTBEAT_MAX == 28);

/// What the sender of a heartbeat is (spec "Packet formats").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeartbeatRole {
    /// A relay (spec "Nodes").
    Relay = 0,
    /// A relay about to turn sleepy, flushing what it holds (spec "Sleepy
    /// nodes").
    Leaving = 1,
    /// A sleepy node with an anchor (spec "Nodes").
    Sleepy = 2,
    /// A sleepy node with no anchor, in anchorless mode (spec "Sleepy
    /// nodes alone") or not.
    Anchorless = 3,
}

impl HeartbeatRole {
    /// The role of these two bits.
    pub(crate) const fn of(bits: u8) -> HeartbeatRole {
        match bits & 3 {
            0 => HeartbeatRole::Relay,
            1 => HeartbeatRole::Leaving,
            2 => HeartbeatRole::Sleepy,
            _ => HeartbeatRole::Anchorless,
        }
    }

    /// A sleepy node's, with an anchor or not.
    pub const fn sleepy(self) -> bool {
        matches!(self, HeartbeatRole::Sleepy | HeartbeatRole::Anchorless)
    }
}

/// HEARTBEAT (spec "Heartbeat").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heartbeat {
    /// What the sender is.
    pub role: HeartbeatRole,
    /// The low three bits of the channel it is sent on, [`sent_bits`]: a
    /// hearer on another channel tells by them that it came from there,
    /// and rejects it (spec "Heartbeat").
    pub sent: u8,
    /// Carried: the sender moves (spec "Nodes").
    pub carried: bool,
    /// The sender's home channel.
    pub home: Channel,
    /// The formats the sender speaks.
    pub formats: Formats,
    /// The sender's position is a map point a person set, not a GPS fix:
    /// shown to a person; the check of GPS fixes is to trust it as no
    /// receiver's, and no rule reads it yet (spec "Packet formats").
    pub map_point: bool,
    /// Ping: a burst's heartbeat, which asks the relays in reach to answer
    /// on the channel it names (spec "Heartbeat").
    pub ping: bool,
    /// The timing, in [`TIMING_UNIT`]s from the sender's latest slot on
    /// this heartbeat's channel to its start; the
    /// timing flag says whether it follows (spec "Heartbeat"). A relay's
    /// heartbeat has one but a burst's and a slot heartbeat on time.
    pub timing: Option<u16>,
    /// The sender.
    pub id: NodeId,
    /// The sender's position in short form; [`Heartbeat::position`]
    /// rebuilds it.
    pub short: ShortName,
    /// What the sender says of its images, if it says it (spec "Updates
    /// over the mesh").
    pub section: Option<Section>,
}

/// The bits of a channel that a heartbeat sent on it carries, the flags
/// byte's lowest.
pub const SENT_BITS: u8 = 0x07;

/// The low three bits of `channel`, which a heartbeat sent on it carries:
/// channels one to seven apart differ in them (spec "Heartbeat", slots).
pub const fn sent_bits(channel: Channel) -> u8 {
    channel.index() & SENT_BITS
}

impl Heartbeat {
    /// Whether it was sent on `channel`, as far as its bits tell: a
    /// channel eight apart reads alike, and the filter's rejection keeps
    /// those out (spec "Heartbeat").
    pub fn sent_on(&self, channel: Channel) -> bool {
        self.sent == sent_bits(channel)
    }

    /// Whether its sender is a sleepy node.
    pub fn sleepy(&self) -> bool {
        self.role.sleepy()
    }

    /// Whether its sender is a sleepy node with no anchor.
    pub fn anchorless(&self) -> bool {
        self.role == HeartbeatRole::Anchorless
    }

    /// Whether its sender is a relay about to turn sleepy.
    pub fn leaving(&self) -> bool {
        self.role == HeartbeatRole::Leaving
    }

    /// Whether it is a relay's slot heartbeat on time: a relay's, not a
    /// burst's, with no timing (spec "Heartbeat").
    pub fn on_time_slot(&self) -> bool {
        !self.ping && !self.sleepy() && self.timing.is_none()
    }

    /// The sender's position, rebuilt by a receiver at `near`
    /// ([`Position::from_short`]).
    pub fn position(&self, near: Position) -> Position {
        Position::from_short(self.short, near)
    }
}

/// ACK (spec "The ACK"): the answer to an offer, taken, refused or seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ack {
    /// The answered message's ID; it names the message only for the one
    /// hand-over under way between the two nodes (spec "The ACK").
    pub msg_id: WireId,
    /// The answering node.
    pub from: NodeId,
    /// The answered node.
    pub to: NodeId,
    /// What it answers.
    pub outcome: Outcome,
}

/// What an ACK answers to an offer (spec "The ACK").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Taken.
    Taken,
    /// Refused (spec "Receiving DATA"): the ACK's sender does not take it,
    /// and asks for a wait of this code, 1 to [`WAIT_MASK`]
    /// (`tables/budget.rs` `told`).
    Refused(u8),
    /// Seen, not taken.
    Seen,
}

impl Ack {
    /// Whether this answers the same offer as `other`: the same message
    /// between the same two nodes, so a sender takes only its own answer.
    pub fn answers(&self, other: &Ack) -> bool {
        self.msg_id == other.msg_id && self.from == other.from && self.to == other.to
    }
}

/// DATA (spec "Forwarding", "Packet formats").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Data<'a> {
    /// The sender's home channel, where the ACK goes (`aux`).
    pub sender_home: Channel,
    /// The notify bit: the message's origin is to be told what became of
    /// it (spec "Notices"). Set by the origin's application, carried as
    /// received by every node; not part of the message's ID.
    pub notify: bool,
    /// The node this transmission is addressed to.
    pub dst_hop: NodeId,
    /// The node that sent this transmission.
    pub src_hop: NodeId,
    /// The destination position (spec "Addresses").
    pub dst_pos: Position,
    /// The destination node.
    pub dst_id: NodeId,
    /// The search's wrong hops so far: hand-overs to a node not closer to
    /// `dst_pos` than its sender (spec "Hop count").
    pub wrong: u8,
    /// Hand-overs so far, at most [`MAX_HOPS`] (spec "Hop count").
    pub hops: Hops,
    /// Opaque application payload, at most [`MAX_PAYLOAD`] bytes.
    pub payload: &'a [u8],
}

impl Data<'_> {
    /// The message's long ID, the same on every hop.
    pub fn msg_id(&self) -> MsgId {
        MsgId::of(self.dst_pos, self.dst_id, self.payload)
    }
}

/// The kind of a notice, its value of the first byte (spec "Notices",
/// "Packet formats").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoticeKind {
    /// The node the message is addressed to took it.
    Arrived = 13,
    /// The owner that queued the message for its node dropped it untaken.
    NotThere = 14,
}

impl NoticeKind {
    /// Its value of the first byte, as on the air and the phone link.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The kind of value `code`, if it is one.
    pub const fn of(code: u8) -> Option<NoticeKind> {
        match code {
            13 => Some(NoticeKind::Arrived),
            14 => Some(NoticeKind::NotThere),
            _ => None,
        }
    }
}

/// A notice: one hop of the word of what became of a message, back toward
/// its origin (spec "Notices").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Which word it carries.
    pub kind: NoticeKind,
    /// The node this transmission is addressed to.
    pub dst_hop: NodeId,
    /// The node that sent this transmission.
    pub src_hop: NodeId,
    /// The sender's home channel, where the ACK goes.
    pub channel: Channel,
    /// The long ID of the message it tells of.
    pub of: MsgId,
}

/// An update frame, one coded piece of a block of an image (spec "Updates
/// over the mesh").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update<'a> {
    /// The image's version.
    pub version: u32,
    /// The block.
    pub block: u8,
    /// Which of the block's pieces, 0 to 254.
    pub index: u8,
    /// Its [`PIECE_BYTES`] bytes.
    pub bytes: &'a [u8],
}

/// A neighbour's status asked or told (spec "Neighbour status").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusFrame {
    /// `from` asks `to` for its status.
    Ask {
        /// The node asked.
        to: NodeId,
        /// The node that asks.
        from: NodeId,
    },
    /// `from` tells `to`, which asked, its status.
    Tell {
        /// The node that asked.
        to: NodeId,
        /// The node that answers.
        from: NodeId,
        /// What it says of itself.
        status: Status,
    },
}

/// Encode `s` into the [`STATUS_LEN`] bytes of a status told after whom
/// and from whom (spec "Neighbour status"): the versions big-endian.
pub fn encode_status(s: &Status, b: &mut [u8; STATUS_LEN]) {
    let flag = |set: bool, bit: u8| if set { bit } else { 0 };
    let at = |i: usize| i - ASK_LEN;
    b[at(STATUS_FLAGS)] = flag(s.address.is_some(), ADDRESSED)
        | flag(s.sleepy, STATUS_SLEEPY)
        | flag(s.anchored, ANCHORED)
        | flag(s.carried, STATUS_CARRIED)
        | flag(s.battery == Battery::Usb, USB);
    b[at(STATUS_BATTERY)] = match s.battery {
        Battery::Usb | Battery::NotRead => BATTERY_NOT_READ,
        Battery::Low => BATTERY_LOW,
        Battery::Percent(p) => p.clamp(1, 100),
    };
    b[at(STATUS_HEARD)] = s.neighbours.heard;
    b[at(STATUS_STRONG)] = s.neighbours.strong;
    b[at(STATUS_PROVEN)] = s.neighbours.both_ways;
    b[at(STATUS_CN0)] = s.gps_cn0;
    b[at(STATUS_AGE)] = s.gps_age.0;
    b[at(STATUS_VERSION)..at(STATUS_GATHERS)].copy_from_slice(&s.version.to_be_bytes());
    let g = &s.gathering;
    b[at(STATUS_GATHERS)..at(STATUS_BLOCKS)].copy_from_slice(&g.version.to_be_bytes());
    b[at(STATUS_BLOCKS)] = g.blocks;
    b[at(STATUS_COMPLETE)] = g.complete;
    b[at(STATUS_HAVE)] = g.have;
    let address = s.address.map_or([0; POS_LEN], Position::encode);
    b[at(STATUS_ADDRESS)..].copy_from_slice(&address);
}

/// The status in the [`STATUS_LEN`] bytes `b`; flag bits it does not
/// know are ignored, a battery byte that is no percent is not read, and
/// the address only with its flag.
pub fn decode_status(b: &[u8; STATUS_LEN]) -> Status {
    let at = |i: usize| i - ASK_LEN;
    let word = |i: usize| {
        let i = at(i);
        u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
    };
    let flags = b[at(STATUS_FLAGS)];
    let battery = match (flags & USB != 0, b[at(STATUS_BATTERY)]) {
        (true, _) => Battery::Usb,
        (false, BATTERY_LOW) => Battery::Low,
        (false, p @ 1..=100) => Battery::Percent(p),
        (false, _) => Battery::NotRead,
    };
    Status {
        address: (flags & ADDRESSED != 0)
            .then(|| Position::decode(b[at(STATUS_ADDRESS)..].try_into().expect("POS_LEN bytes"))),
        sleepy: flags & STATUS_SLEEPY != 0,
        anchored: flags & ANCHORED != 0,
        carried: flags & STATUS_CARRIED != 0,
        battery,
        neighbours: NeighbourCounts {
            heard: b[at(STATUS_HEARD)],
            strong: b[at(STATUS_STRONG)],
            both_ways: b[at(STATUS_PROVEN)],
        },
        gps_cn0: b[at(STATUS_CN0)],
        gps_age: crate::status::ReadingAge(b[at(STATUS_AGE)]),
        version: word(STATUS_VERSION),
        gathering: crate::status::Gathering {
            version: word(STATUS_GATHERS),
            blocks: b[at(STATUS_BLOCKS)],
            complete: b[at(STATUS_COMPLETE)],
            have: b[at(STATUS_HAVE)],
        },
    }
}

// A heartbeat's section, from its start (spec "Packet formats").
const SECTION_RUNS: usize = 0;
const SECTION_VERSION: usize = SECTION_RUNS + VERSION_LEN;
const SECTION_KEY: usize = SECTION_VERSION + VERSION_LEN;
const SECTION_BLOCKS: usize = SECTION_KEY + 1;
const SECTION_LAST: usize = SECTION_BLOCKS + 1;
const SECTION_COMPLETE: usize = SECTION_LAST + 1;
const SECTION_HAVE: usize = SECTION_COMPLETE + 1;
const _: () = assert!(SECTION_HAVE + 1 == SECTION_LEN);

/// Encode `s` as a heartbeat's section, into the [`SECTION_LEN`] bytes
/// after its first [`HEARTBEAT_LEN`]: multi-byte numbers big-endian.
fn encode_section(s: &Section, b: &mut [u8]) {
    put(b, SECTION_RUNS, &s.runs.to_be_bytes());
    match s.image {
        Some(i) => {
            put(b, SECTION_VERSION, &i.version.to_be_bytes());
            b[SECTION_KEY] = i.key;
            b[SECTION_BLOCKS] = i.blocks;
            b[SECTION_LAST] = i.last;
        }
        None => b[SECTION_VERSION..SECTION_COMPLETE].fill(0),
    }
    b[SECTION_COMPLETE] = s.complete;
    b[SECTION_HAVE] = s.have;
}

/// The heartbeat's section in its [`SECTION_LEN`] bytes `b`; a version of
/// 0 names no image.
fn decode_section(b: &[u8]) -> Section {
    let word = |at: usize| u32::from_be_bytes(get4(b, at));
    let version = word(SECTION_VERSION);
    let image = (version != 0).then(|| Image {
        version,
        key: b[SECTION_KEY],
        blocks: b[SECTION_BLOCKS],
        last: b[SECTION_LAST],
    });
    Section {
        runs: word(SECTION_RUNS),
        image,
        complete: b[SECTION_COMPLETE],
        have: b[SECTION_HAVE],
    }
}

/// Any packet. Payloads borrow from the received frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packet<'a> {
    /// HEARTBEAT.
    Heartbeat(Heartbeat),
    /// ACK.
    Ack(Ack),
    /// DATA.
    Data(Data<'a>),
    /// An update frame.
    Update(Update<'a>),
    /// A neighbour's status asked or told.
    Status(StatusFrame),
    /// A notice.
    Notice(Notice),
}

/// Why a frame did not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// Fewer bytes than the packet's fields need.
    Short,
    /// Longer than [`MAX_FRAME`], or trailing bytes after an ACK.
    BadLength,
    /// A channel field outside the plan.
    ChannelOutOfRange(u8),
    /// A payload longer than [`MAX_PAYLOAD`].
    PayloadTooLong,
    /// A first byte of no kind: an ACK's with the seen flag and a wait.
    Kind(u8),
    /// A DATA or ACK in a format this code does not speak.
    Format(u8),
    /// A DATA hop count in a longer form than it needs, or longer than the
    /// longest: each count has one form.
    Hops,
    /// A heartbeat with the timing flag and a sleepy role, or with the
    /// ping flag, a relay's role and no timing.
    Timing,
    /// A frame from node to node of a kind reserved for later, DATA `aux`
    /// 18 to 31, or one of any kind with the notify bit set, `aux` 45 to
    /// 63; the value is `aux` with the notify bit.
    Reserved(u8),
}

/// Why a packet did not encode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// The payload is longer than [`MAX_PAYLOAD`], or a piece's bytes are
    /// not [`PIECE_BYTES`].
    PayloadTooLong,
    /// A DATA count above [`MAX_HOPS`].
    Hops,
    /// A heartbeat's timing with a sleepy role, or the ping flag with a
    /// relay's role and no timing, which every hearer rejects (spec
    /// "Packet formats").
    Timing,
    /// A heartbeat's channel bits above [`SENT_BITS`]: the field is a
    /// byte, as its packet's fields are open to every builder of one, and
    /// a larger value would spill into the frame's kind bits.
    Sent,
}

fn put(buf: &mut [u8], at: usize, bytes: &[u8]) {
    buf[at..at + bytes.len()].copy_from_slice(bytes);
}

fn get4(b: &[u8], at: usize) -> [u8; 4] {
    let mut a = [0; 4];
    a.copy_from_slice(&b[at..at + 4]);
    a
}

fn get_pos(b: &[u8], at: usize) -> Position {
    let mut a = [0; POS_LEN];
    a.copy_from_slice(&b[at..at + POS_LEN]);
    Position::decode(&a)
}

fn get_short(b: &[u8], at: usize) -> ShortName {
    ShortName(u32::from_be_bytes(get4(b, at)))
}

fn get_id(b: &[u8], at: usize) -> NodeId {
    let mut a = [0; ID_LEN];
    a.copy_from_slice(&b[at..at + ID_LEN]);
    NodeId(a)
}

fn get_msg_id(b: &[u8], at: usize) -> WireId {
    WireId(u32::from_be_bytes(get4(b, at)))
}

/// The format of a DATA, ACK, ask, status or notice, if this code speaks it.
fn format(b: &[u8]) -> Result<(), DecodeError> {
    match b[VERSION] {
        FORMAT => Ok(()),
        other => Err(DecodeError::Format(other)),
    }
}

fn channel(aux: u8) -> Result<Channel, DecodeError> {
    Channel::new(aux).ok_or(DecodeError::ChannelOutOfRange(aux))
}

/// Exactly `len` bytes, or the error that describes the mismatch.
fn exact(b: &[u8], len: usize) -> Result<(), DecodeError> {
    match b.len().cmp(&len) {
        core::cmp::Ordering::Less => Err(DecodeError::Short),
        core::cmp::Ordering::Equal => Ok(()),
        core::cmp::Ordering::Greater => Err(DecodeError::BadLength),
    }
}

/// The payload after a `header`-byte header: there must be a header, and
/// the payload must be within [`MAX_PAYLOAD`].
fn payload(b: &[u8], header: usize) -> Result<&[u8], DecodeError> {
    let p = b.get(header..).ok_or(DecodeError::Short)?;
    if p.len() > MAX_PAYLOAD {
        return Err(DecodeError::PayloadTooLong);
    }
    Ok(p)
}

impl Packet<'_> {
    /// Encode into `buf` and return the frame length.
    pub fn encode(&self, buf: &mut [u8; MAX_FRAME]) -> Result<usize, EncodeError> {
        match self {
            Packet::Heartbeat(h) => {
                let flag = |set: bool, bit: u8| if set { bit } else { 0 };
                if h.sent > SENT_BITS {
                    return Err(EncodeError::Sent);
                }
                buf[FIRST] = HEARTBEAT_BIT | (h.role as u8) << ROLE_SHIFT | h.home.index();
                buf[VERSION] = h.formats.0;
                buf[HEARTBEAT_FLAGS] = flag(h.section.is_some(), SECTION)
                    | flag(h.timing.is_some(), TIMING)
                    | flag(h.ping, PING)
                    | flag(h.map_point, MAP_POINT)
                    | flag(h.carried, CARRIED)
                    | h.sent;
                put(buf, HEARTBEAT_ID, &h.id.0);
                put(buf, HEARTBEAT_POS, &h.short.0.to_be_bytes());
                let mut len = HEARTBEAT_LEN;
                if let Some(section) = &h.section {
                    encode_section(section, &mut buf[HEARTBEAT_SECTION..]);
                    len += SECTION_LEN;
                }
                if h.ping && !h.sleepy() && h.timing.is_none() {
                    return Err(EncodeError::Timing);
                }
                if let Some(timing) = h.timing {
                    if h.sleepy() {
                        return Err(EncodeError::Timing);
                    }
                    put(buf, len, &timing.to_be_bytes());
                    len += TIMING_LEN;
                }
                Ok(len)
            }
            Packet::Ack(a) => {
                buf[FIRST] = ANSWER_BIT
                    | match a.outcome {
                        Outcome::Taken => 0,
                        // Never told as 0, which means taken.
                        Outcome::Refused(wait) => wait.clamp(1, WAIT_MASK),
                        Outcome::Seen => SEEN_BIT,
                    };
                buf[VERSION] = FORMAT;
                put(buf, ACK_ID, &a.msg_id.0.to_be_bytes());
                put(buf, ACK_FROM, &a.from.0);
                put(buf, ACK_TO, &a.to.0);
                Ok(ACK_LEN)
            }
            Packet::Data(d) => {
                if d.payload.len() > MAX_PAYLOAD {
                    return Err(EncodeError::PayloadTooLong);
                }
                if d.hops > MAX_HOPS {
                    return Err(EncodeError::Hops);
                }
                buf[FIRST] = d.sender_home.index() | if d.notify { NOTIFY_BIT } else { 0 };
                // The newest it shares with any neighbour that shares one,
                // as it speaks no other (spec "Hand-over", Format).
                buf[VERSION] = FORMAT;
                put(buf, DATA_DST_HOP, &d.dst_hop.0);
                put(buf, DATA_SRC_HOP, &d.src_hop.0);
                put(buf, DATA_DST_POS, &d.dst_pos.encode());
                put(buf, DATA_DST_ID, &d.dst_id.0);
                buf[DATA_WRONG] = d.wrong;
                let header = DATA_HOPS + put_groups(&mut buf[DATA_HOPS..], d.hops, HOPS_LONG);
                put(buf, header, d.payload);
                Ok(header + d.payload.len())
            }
            Packet::Update(u) => {
                if u.bytes.len() != PIECE_BYTES {
                    return Err(EncodeError::PayloadTooLong);
                }
                buf[FIRST] = PIECE_AUX;
                buf[VERSION] = Formats::OURS.0;
                put(buf, PIECE_VERSION, &u.version.to_be_bytes());
                buf[PIECE_BLOCK] = u.block;
                buf[PIECE_INDEX] = u.index;
                put(buf, PIECE_HEADER_LEN, u.bytes);
                Ok(MAX_FRAME)
            }
            Packet::Status(f) => {
                buf[VERSION] = FORMAT;
                let (aux, to, from, status) = match f {
                    StatusFrame::Ask { to, from } => (ASK_AUX, to, from, None),
                    StatusFrame::Tell { to, from, status } => (STATUS_AUX, to, from, Some(status)),
                };
                buf[FIRST] = aux;
                put(buf, STATUS_TO, &to.0);
                put(buf, STATUS_FROM, &from.0);
                let Some(status) = status else {
                    return Ok(ASK_LEN);
                };
                let b = (&mut buf[ASK_LEN..STATUS_FRAME_LEN])
                    .try_into()
                    .expect("STATUS_LEN bytes");
                encode_status(status, b);
                Ok(STATUS_FRAME_LEN)
            }
            Packet::Notice(n) => {
                buf[FIRST] = n.kind.code();
                buf[VERSION] = FORMAT;
                put(buf, NOTICE_DST_HOP, &n.dst_hop.0);
                put(buf, NOTICE_SRC_HOP, &n.src_hop.0);
                buf[NOTICE_CHANNEL] = n.channel.index();
                put(buf, NOTICE_ID, &n.of.to_bytes());
                Ok(NOTICE_LEN)
            }
        }
    }
}

impl Packet<'_> {
    /// The node that sent the frame, if it names it: a heartbeat its
    /// sender, an ACK the answering node, a DATA and a notice `src_hop`
    /// and a status frame `from`; a piece does not.
    pub fn sender(&self) -> Option<NodeId> {
        match self {
            Packet::Heartbeat(h) => Some(h.id),
            Packet::Ack(a) => Some(a.from),
            Packet::Data(d) => Some(d.src_hop),
            Packet::Notice(n) => Some(n.src_hop),
            Packet::Update(_) => None,
            Packet::Status(StatusFrame::Ask { from, .. } | StatusFrame::Tell { from, .. }) => {
                Some(*from)
            }
        }
    }
}

impl<'a> Packet<'a> {
    /// Decode a received frame. Never panics, whatever the bytes.
    pub fn decode(b: &'a [u8]) -> Result<Packet<'a>, DecodeError> {
        if b.len() > MAX_FRAME {
            return Err(DecodeError::BadLength);
        }
        let first = *b.first().ok_or(DecodeError::Short)?;
        if first & ANSWER_BIT != 0 {
            // Seen and refused at once is of no kind.
            let outcome = match (first & SEEN_BIT != 0, first & WAIT_MASK) {
                (false, 0) => Outcome::Taken,
                (false, wait) => Outcome::Refused(wait),
                (true, 0) => Outcome::Seen,
                (true, _) => return Err(DecodeError::Kind(first)),
            };
            exact(b, ACK_LEN)?;
            format(b)?;
            return Ok(Packet::Ack(Ack {
                msg_id: get_msg_id(b, ACK_ID),
                from: get_id(b, ACK_FROM),
                to: get_id(b, ACK_TO),
                outcome,
            }));
        }
        if first & HEARTBEAT_BIT != 0 {
            if b.len() < HEARTBEAT_LEN {
                return Err(DecodeError::Short);
            }
            let home = channel(first & CHANNEL_MASK)?;
            let role = HeartbeatRole::of(first >> ROLE_SHIFT);
            let flags = b[HEARTBEAT_FLAGS];
            let timed = flags & TIMING != 0;
            // A relay's burst tells its timing; a sleepy node has none
            // (spec "Packet formats").
            if (timed && role.sleepy()) || (flags & PING != 0 && !timed && !role.sleepy()) {
                return Err(DecodeError::Timing);
            }
            let mut at = HEARTBEAT_LEN;
            let section = match flags & SECTION != 0 {
                false => None,
                true => {
                    let s = b.get(at..at + SECTION_LEN).ok_or(DecodeError::Short)?;
                    at += SECTION_LEN;
                    Some(decode_section(s))
                }
            };
            let timing = match timed {
                false => None,
                true => {
                    let t = b.get(at..at + TIMING_LEN).ok_or(DecodeError::Short)?;
                    Some(u16::from_be_bytes([t[0], t[1]]))
                }
            };
            return Ok(Packet::Heartbeat(Heartbeat {
                role,
                sent: flags & SENT_BITS,
                carried: flags & CARRIED != 0,
                home,
                formats: Formats(b[VERSION]),
                map_point: flags & MAP_POINT != 0,
                ping: flags & PING != 0,
                timing,
                id: get_id(b, HEARTBEAT_ID),
                short: get_short(b, HEARTBEAT_POS),
                section,
            }));
        }
        let aux = first & DATA_LOW;
        let kind = aux & KIND_MASK;
        if Channel::new(kind).is_none() {
            // A frame from node to node: never with the notify bit (spec "Packet
            // formats").
            if aux & NOTIFY_BIT != 0 {
                return Err(DecodeError::Reserved(aux));
            }
            if kind == ASK_AUX || kind == STATUS_AUX {
                return Self::decode_status(kind, b).map(Packet::Status);
            }
            if let Some(kind) = NoticeKind::of(kind) {
                return Self::decode_notice(kind, b).map(Packet::Notice);
            }
            return Self::decode_update(kind, b).map(Packet::Update);
        }
        if b.len() <= VERSION {
            return Err(DecodeError::Short);
        }
        // Another format may lay out the rest otherwise.
        format(b)?;
        let hops = b.get(DATA_HOPS..).ok_or(DecodeError::Short)?;
        let (hops, len) = get_groups(hops, HOPS_LONG).map_err(|e| match e {
            GroupsError::Short => DecodeError::Short,
            GroupsError::Form => DecodeError::Hops,
        })?;
        let payload = payload(b, DATA_HOPS + len)?;
        Ok(Packet::Data(Data {
            sender_home: channel(kind)?,
            notify: aux & NOTIFY_BIT != 0,
            dst_hop: get_id(b, DATA_DST_HOP),
            src_hop: get_id(b, DATA_SRC_HOP),
            dst_pos: get_pos(b, DATA_DST_POS),
            dst_id: get_id(b, DATA_DST_ID),
            wrong: b[DATA_WRONG],
            hops,
            payload,
        }))
    }
}

impl Packet<'_> {
    fn decode_status(aux: u8, b: &[u8]) -> Result<StatusFrame, DecodeError> {
        let len = if aux == ASK_AUX {
            ASK_LEN
        } else {
            STATUS_FRAME_LEN
        };
        exact(b, len)?;
        format(b)?;
        let (to, from) = (get_id(b, STATUS_TO), get_id(b, STATUS_FROM));
        if aux == ASK_AUX {
            return Ok(StatusFrame::Ask { to, from });
        }
        let status = decode_status(b[ASK_LEN..].try_into().expect("STATUS_LEN bytes"));
        Ok(StatusFrame::Tell { to, from, status })
    }
}

impl Packet<'_> {
    fn decode_notice(kind: NoticeKind, b: &[u8]) -> Result<Notice, DecodeError> {
        exact(b, NOTICE_LEN)?;
        format(b)?;
        let mut of = [0; MsgId::LEN];
        of.copy_from_slice(&b[NOTICE_ID..NOTICE_LEN]);
        Ok(Notice {
            kind,
            dst_hop: get_id(b, NOTICE_DST_HOP),
            src_hop: get_id(b, NOTICE_SRC_HOP),
            channel: channel(b[NOTICE_CHANNEL])?,
            of: MsgId::from_bytes(of),
        })
    }
}

impl<'a> Packet<'a> {
    fn decode_update(aux: u8, b: &'a [u8]) -> Result<Update<'a>, DecodeError> {
        if aux != PIECE_AUX {
            return Err(DecodeError::Reserved(aux));
        }
        // Its second byte, the formats its sender speaks, rejects none
        // (spec "Packet formats").
        exact(b, MAX_FRAME)?;
        let v = PIECE_VERSION;
        Ok(Update {
            version: u32::from_be_bytes([b[v], b[v + 1], b[v + 2], b[v + 3]]),
            block: b[PIECE_BLOCK],
            index: b[PIECE_INDEX],
            bytes: &b[PIECE_HEADER_LEN..],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radio::CHANNELS;
    use proptest::prelude::*;

    fn position() -> impl Strategy<Value = Position> {
        (-(1i32 << 24)..(1 << 24), -(1i32 << 25)..(1 << 25))
            .prop_map(|(lat, lon)| Position { lat, lon })
    }

    fn chan() -> impl Strategy<Value = Channel> {
        (0..CHANNELS).prop_map(|c| Channel::new(c).unwrap())
    }

    fn id() -> impl Strategy<Value = NodeId> {
        any::<[u8; ID_LEN]>().prop_map(NodeId)
    }

    fn msg() -> impl Strategy<Value = WireId> {
        any::<u32>().prop_map(WireId)
    }

    fn payload() -> impl Strategy<Value = std::vec::Vec<u8>> {
        proptest::collection::vec(any::<u8>(), 0..=MAX_PAYLOAD)
    }

    extern crate std;

    /// A relay's heartbeat with no flags and no section.
    fn heartbeat() -> Heartbeat {
        Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(4).unwrap(),
            formats: Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: NodeId([1, 2, 3, 4, 5, 6]),
            short: ShortName(0x0708_090a),
            section: None,
        }
    }

    /// Encode, check the length, decode, compare.
    fn round_trip(p: &Packet<'_>) {
        let mut buf = [0; MAX_FRAME];
        let len = p.encode(&mut buf).unwrap();
        let expected = match p {
            Packet::Heartbeat(h) => {
                13 + if h.section.is_some() { 13 } else { 0 } + h.timing.map_or(0, |_| TIMING_LEN)
            }
            Packet::Ack(_) => 18,
            Packet::Data(d) => {
                29 + usize::from(d.hops >= 128) + usize::from(d.hops >= 16_384) + d.payload.len()
            }
            Packet::Update(Update { .. }) => 255,
            Packet::Status(StatusFrame::Ask { .. }) => 14,
            Packet::Status(StatusFrame::Tell { .. }) => 39,
            Packet::Notice(_) => 21,
        };
        assert_eq!(len, expected);
        assert_eq!(Packet::decode(&buf[..len]).as_ref(), Ok(p));
    }

    /// spec "Neighbour status": the frames' airtimes.
    #[test]
    fn a_status_takes_the_airtime_the_spec_gives() {
        use crate::sniff::LONG_PREAMBLE_SYMBOLS;
        let us = |len: usize, pre| time_on_air(len as u8, pre).as_micros();
        assert_eq!(us(ASK_LEN, MIN_PREAMBLE_SYMBOLS), 15_680);
        assert_eq!(us(STATUS_FRAME_LEN, MIN_PREAMBLE_SYMBOLS), 28_480);
        assert_eq!(us(ASK_LEN, LONG_PREAMBLE_SYMBOLS), 249_920);
        assert_eq!(us(STATUS_FRAME_LEN, LONG_PREAMBLE_SYMBOLS), 262_720);
    }

    /// spec "Packet formats": the answer is 39 bytes, and one of the 32 it
    /// had before the address is no answer.
    #[test]
    fn a_status_answer_is_39_bytes_and_one_of_32_is_rejected() {
        let status = Status {
            address: Some(Position::from_degrees(50.45, 30.52)),
            ..Status::default()
        };
        let tell = Packet::Status(StatusFrame::Tell {
            to: NodeId::from_u64(1),
            from: NodeId::from_u64(2),
            status,
        });
        let mut buf = [0; MAX_FRAME];
        assert_eq!(tell.encode(&mut buf), Ok(39));
        assert_eq!(Packet::decode(&buf[..39]), Ok(tell));
        assert_eq!(Packet::decode(&buf[..32]), Err(DecodeError::Short));
        let none = Packet::Status(StatusFrame::Tell {
            to: NodeId::from_u64(1),
            from: NodeId::from_u64(2),
            status: Status::default(),
        });
        none.encode(&mut buf).unwrap();
        assert_eq!(buf[ASK_LEN] & ADDRESSED, 0);
        assert_eq!(&buf[STATUS_ADDRESS..39], &[0; 7], "zero with no address");
    }

    proptest! {
        #[test]
        fn update_frames_round_trip(
            runs: u32,
            version in 1u32..,
            blocks: u8,
            last: u8,
            key: u8,
            complete: u8,
            have: u8,
            piece_version: u32,
            block: u8,
            index: u8,
            bytes in proptest::collection::vec(any::<u8>(), PIECE_BYTES),
        ) {
            let piece = Packet::Update(Update { version: piece_version, block, index, bytes: &bytes });
            round_trip(&piece);
            prop_assert_eq!(piece.sender(), None);
            let image = Image { version, blocks, last, key };
            for image in [Some(image), None] {
                let section = Section { runs, image, complete, have };
                let hb = Heartbeat { section: Some(section), ..heartbeat() };
                round_trip(&Packet::Heartbeat(hb));
                // A section is read by its flag: one cut short is rejected.
                let mut buf = [0; MAX_FRAME];
                let len = Packet::Heartbeat(hb).encode(&mut buf).unwrap();
                prop_assert_eq!(Packet::decode(&buf[..len - 1]), Err(DecodeError::Short));
            }
        }

        #[test]
        fn status_frames_round_trip(
            to in id(),
            from in id(),
            flags in 0..32u8,
            battery in prop_oneof![
                Just(Battery::NotRead),
                Just(Battery::Low),
                (1..=100u8).prop_map(Battery::Percent),
            ],
            heard: u8,
            strong: u8,
            both_ways: u8,
            gps_cn0: u8,
            gps_age: u8,
            version: u32,
            gathering in (any::<u32>(), any::<u8>(), any::<u8>(), any::<u8>()),
            address in position(),
        ) {
            let ask = Packet::Status(StatusFrame::Ask { to, from });
            round_trip(&ask);
            prop_assert_eq!(ask.sender(), Some(from));
            let usb = flags & 0x10 != 0;
            let status = Status {
                address: (flags & 0x01 != 0).then_some(address),
                sleepy: flags & 0x02 != 0,
                anchored: flags & 0x04 != 0,
                carried: flags & 0x08 != 0,
                battery: if usb { Battery::Usb } else { battery },
                neighbours: NeighbourCounts { heard, strong, both_ways },
                gps_cn0,
                gps_age: crate::status::ReadingAge(gps_age),
                version,
                gathering: crate::status::Gathering {
                    version: gathering.0,
                    blocks: gathering.1,
                    complete: gathering.2,
                    have: gathering.3,
                },
            };
            let tell = Packet::Status(StatusFrame::Tell { to, from, status });
            round_trip(&tell);
            prop_assert_eq!(tell.sender(), Some(from));
            let mut buf = [0; MAX_FRAME];
            tell.encode(&mut buf).unwrap();
            prop_assert_eq!(buf[ASK_LEN], flags, "the flags in their bits");
            prop_assert_eq!(buf[STATUS_CN0], gps_cn0, "the signal after the counts");
            prop_assert_eq!(buf[STATUS_AGE], gps_age, "its age after it");
            prop_assert_eq!(&buf[STATUS_GATHERS..STATUS_BLOCKS], &gathering.0.to_be_bytes()[..]);
            prop_assert_eq!(&buf[STATUS_BLOCKS..STATUS_ADDRESS], &[gathering.1, gathering.2, gathering.3][..]);
        }

        #[test]
        fn heartbeat_round_trips(
            role in 0..4u8,
            carried: bool,
            home in chan(),
            sent in 0..=SENT_BITS,
            byte: u8,
            map_point: bool,
            ping: bool,
            timing in proptest::option::of(0..=MAX_TIMING),
            id in id(),
            position in position(),
            runs: u32,
        ) {
            // Every heartbeat is read, whatever format its sender speaks.
            let section = (runs % 2 == 0).then_some(Section { runs, image: None, complete: 0, have: 0 });
            // A timing is a relay's, never a sleepy node's, and a relay's
            // burst always tells it.
            let role = HeartbeatRole::of(role);
            let timing = match (role.sleepy(), ping) {
                (true, _) => None,
                (false, true) => Some(timing.unwrap_or(0)),
                (false, false) => timing,
            };
            let hb = Heartbeat { role, sent, carried, home, formats: Formats(byte), map_point, ping, timing, id, short: position.short(), section };
            round_trip(&Packet::Heartbeat(hb));
            prop_assert_eq!(Packet::Heartbeat(hb).sender(), Some(id));
            prop_assert_eq!(hb.position(position), position);
        }

        #[test]
        fn ack_round_trips(
            msg_id in msg(),
            from in id(),
            to in id(),
            answer in 0..3u8,
            step in 1..=WAIT_MASK,
        ) {
            let outcome = [Outcome::Taken, Outcome::Refused(step), Outcome::Seen][usize::from(answer)];
            let ack = Ack { msg_id, from, to, outcome };
            round_trip(&Packet::Ack(ack));
            prop_assert_eq!(Packet::Ack(ack).sender(), Some(from));
            let flipped = match outcome {
                Outcome::Taken => Ack { outcome: Outcome::Refused(step), ..ack },
                _ => Ack { outcome: Outcome::Taken, ..ack },
            };
            prop_assert!(ack.answers(&flipped));
            // A seen ACK with a wait is of no kind.
            let mut buf = [0; MAX_FRAME];
            let len = Packet::Ack(ack).encode(&mut buf).unwrap();
            buf[0] = SEEN_BIT | ANSWER_BIT | step;
            prop_assert_eq!(Packet::decode(&buf[..len]), Err(DecodeError::Kind(buf[0])));
            let mut flipped_to = to;
            flipped_to.0[0] = !flipped_to.0[0];
            let other = Ack { to: flipped_to, ..ack };
            prop_assert!(!ack.answers(&other), "another sender's answer");
        }

        #[test]
        fn data_round_trips(
            sender_home in chan(),
            dst_hop in id(),
            src_hop in id(),
            dst_pos in position(),
            dst_id in id(),
            wrong: u8,
            hops in 0..=MAX_HOPS,
            payload in payload(),
            notify: bool,
        ) {
            let d = Data { sender_home, notify, dst_hop, src_hop, dst_pos, dst_id, wrong, hops, payload: &payload };
            round_trip(&Packet::Data(d));
            prop_assert_eq!(Packet::Data(d).sender(), Some(src_hop));
            // The ID survives the trip: it depends only on fields every hop
            // keeps, and not on the notify bit.
            let mut buf = [0; MAX_FRAME];
            let len = Packet::Data(d).encode(&mut buf).unwrap();
            let Ok(Packet::Data(back)) = Packet::decode(&buf[..len]) else { panic!() };
            prop_assert_eq!(back.msg_id(), MsgId::of(dst_pos, dst_id, &payload));
            prop_assert_eq!(Data { notify: !notify, ..d }.msg_id(), d.msg_id());
        }

        #[test]
        fn notices_round_trip(
            arrived: bool,
            dst_hop in id(),
            src_hop in id(),
            channel in chan(),
            dst_pos in position(),
            dst_id in id(),
            payload in payload(),
        ) {
            let kind = if arrived { NoticeKind::Arrived } else { NoticeKind::NotThere };
            let of = MsgId::of(dst_pos, dst_id, &payload);
            let n = Notice { kind, dst_hop, src_hop, channel, of };
            round_trip(&Packet::Notice(n));
            prop_assert_eq!(Packet::Notice(n).sender(), Some(src_hop));
        }

        #[test]
        fn decode_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..=MAX_FRAME + 2)) {
            // Whatever decodes must re-encode to the same length and decode
            // the same, apart from bits the decoder ignores (spare position
            // bits).
            if let Ok(p) = Packet::decode(&bytes) {
                let mut buf = [0; MAX_FRAME];
                let len = p.encode(&mut buf).unwrap();
                if !matches!(p, Packet::Heartbeat(_)) {
                    prop_assert_eq!(len, bytes.len());
                }
                prop_assert_eq!(Packet::decode(&buf[..len]), Ok(p));
            }
        }

        #[test]
        fn every_first_byte_never_panics(first: u8, rest in proptest::collection::vec(any::<u8>(), 0..=MAX_FRAME)) {
            // Cut at every length a decoder checks, so that each length
            // path runs whatever the first byte.
            let mut bytes = std::vec![first];
            bytes.extend_from_slice(&rest);
            let _ = Packet::decode(&bytes);
            for cut in [0, 1, 2, 3, 7, 8, 12, 13, 14, 15, 17, 18, 19, 22, 23, 24, 27, 28, 29, 30, 31] {
                let _ = Packet::decode(&bytes[..cut.min(bytes.len())]);
            }
        }
    }

    /// What a status's battery byte says, and that the flag bits no format
    /// defines are ignored.
    #[test]
    fn a_status_battery_byte() {
        let read = |flags: u8, battery: u8| {
            let mut b = [0; STATUS_LEN];
            (b[0], b[1]) = (flags, battery);
            decode_status(&b)
        };
        assert_eq!(read(0, 0).battery, Battery::Low);
        assert_eq!(read(0, 1).battery, Battery::Percent(1));
        assert_eq!(read(0, 100).battery, Battery::Percent(100));
        for no_percent in [101, 200, 254, 255] {
            assert_eq!(read(0, no_percent).battery, Battery::NotRead);
        }
        assert_eq!(read(USB, 57).battery, Battery::Usb);
        assert_eq!(read(0xe0, 57), read(0, 57));
        let mut b = [0; STATUS_LEN];
        let usb = Status {
            battery: Battery::Usb,
            ..Status::default()
        };
        encode_status(&usb, &mut b);
        assert_eq!((b[0], b[1]), (USB, BATTERY_NOT_READ));
        // Each frame has one length, and a status frame in another format
        // is not read.
        let ask = Packet::Status(StatusFrame::Ask {
            to: NodeId([1; ID_LEN]),
            from: NodeId([2; ID_LEN]),
        });
        let mut buf = [0; MAX_FRAME];
        let len = ask.encode(&mut buf).unwrap();
        assert_eq!(Packet::decode(&buf[..len - 1]), Err(DecodeError::Short));
        assert_eq!(Packet::decode(&buf[..len + 1]), Err(DecodeError::BadLength));
        buf[VERSION] = FORMAT + 1;
        assert_eq!(
            Packet::decode(&buf[..len]),
            Err(DecodeError::Format(FORMAT + 1))
        );
    }

    #[test]
    fn full_frame_fits() {
        let payload = [0xa5; MAX_PAYLOAD];
        let d = Data {
            notify: false,
            sender_home: Channel::new(3).unwrap(),
            dst_hop: NodeId([1; ID_LEN]),
            src_hop: NodeId([2; ID_LEN]),
            dst_pos: Position::default(),
            dst_id: NodeId([3; ID_LEN]),
            wrong: 0,
            hops: MAX_HOPS,
            payload: &payload,
        };
        let mut buf = [0; MAX_FRAME];
        assert_eq!(Packet::Data(d).encode(&mut buf), Ok(MAX_FRAME));
        assert_eq!(
            Packet::Data(Data { hops: 0, ..d }).encode(&mut buf),
            Ok(MAX_FRAME - 2),
            "a full payload leaves room for the count's longest form"
        );
        assert_eq!(
            Packet::Data(Data {
                hops: MAX_HOPS + 1,
                ..d
            })
            .encode(&mut buf),
            Err(EncodeError::Hops)
        );
        let long = [0; MAX_PAYLOAD + 1];
        assert_eq!(
            Packet::Data(Data {
                payload: &long,
                ..d
            })
            .encode(&mut buf),
            Err(EncodeError::PayloadTooLong)
        );
    }

    #[test]
    fn malformed_frames() {
        use DecodeError::*;
        assert_eq!(Packet::decode(&[]), Err(Short));
        assert_eq!(Packet::decode(&[0x80, 0, 0, 0, 0]), Err(Short));
        let mut hb = [0u8; HEARTBEAT_LEN + 1];
        hb[FIRST] = 0x8d;
        assert_eq!(
            Packet::decode(&hb[..HEARTBEAT_LEN]),
            Err(ChannelOutOfRange(13))
        );
        for role in 0..4u8 {
            for home in 13..=15u8 {
                hb[FIRST] = HEARTBEAT_BIT | role << ROLE_SHIFT | home;
                assert_eq!(
                    Packet::decode(&hb[..HEARTBEAT_LEN]),
                    Err(ChannelOutOfRange(home)),
                    "a home off the plan, whatever the role: {role} {home}"
                );
            }
        }
        for first in [0xcc, 0xff] {
            hb[FIRST] = first;
            assert_eq!(Packet::decode(&hb[..HEARTBEAT_LEN]), Err(Kind(first)));
        }
        hb[FIRST] = 0x80;
        assert_eq!(Packet::decode(&hb[..HEARTBEAT_LEN - 1]), Err(Short));
        let mut long = [0xa5u8; HEARTBEAT_LEN + 7];
        long[..HEARTBEAT_LEN].copy_from_slice(&hb[..HEARTBEAT_LEN]);
        for len in [HEARTBEAT_LEN + 1, HEARTBEAT_LEN + 7] {
            assert_eq!(
                Packet::decode(&long[..len]),
                Packet::decode(&hb[..HEARTBEAT_LEN]),
                "what follows a heartbeat's first 13 bytes is ignored"
            );
        }
        assert!(Packet::decode(&hb[..HEARTBEAT_LEN]).is_ok());
        for first in [0x40, 0x41, 0x7f] {
            assert_eq!(Packet::decode(&[first; ACK_LEN - 1]), Err(Short));
            assert_eq!(Packet::decode(&[first; ACK_LEN + 1]), Err(BadLength));
        }
        assert_eq!(Packet::decode(&[0; MAX_FRAME + 1]), Err(BadLength));

        let mut data = [0u8; DATA_HEADER_LEN];
        data[VERSION] = FORMAT;
        for aux in [18, 31, NOTIFY_BIT | 18, DATA_LOW] {
            data[FIRST] = aux;
            assert_eq!(Packet::decode(&data), Err(Reserved(aux)), "reserved");
        }
        data[FIRST] = PIECE_AUX;
        assert!(
            Packet::decode(&data).is_err(),
            "a piece of the wrong length"
        );
        data[FIRST] = 0;
        assert!(
            Packet::decode(&data).is_ok(),
            "an empty payload is a payload"
        );
        assert_eq!(Packet::decode(&data[..DATA_HEADER_LEN - 1]), Err(Short));
        data[DATA_HOPS] = 0x81;
        assert_eq!(
            Packet::decode(&data),
            Err(Short),
            "a longer form's next byte"
        );
        let mut long = [0u8; DATA_HEADER_MAX];
        long[VERSION] = FORMAT;
        // A form longer than its count needs: a first group of 0.
        for form in [&[0x80, 0x05][..], &[0x80, 0x81, 0x00], &[0x80, 0x80, 0x00]] {
            long[DATA_HOPS..DATA_HOPS + form.len()].copy_from_slice(form);
            assert_eq!(
                Packet::decode(&long[..DATA_HOPS + form.len()]),
                Err(Hops),
                "{form:?}"
            );
        }
        // Past the longest form: a third byte that says a fourth follows.
        long[DATA_HOPS..].copy_from_slice(&[0x81, 0x80, 0x80]);
        assert_eq!(Packet::decode(&long), Err(Hops), "no fourth byte");
        for (form, hops) in [
            (&[0x81, 0x00][..], 128),
            (&[0xff, 0x7f], 16_383),
            (&[0x81, 0x80, 0x00], 16_384),
            (&[0xff, 0xff, 0x7f], MAX_HOPS),
        ] {
            long[DATA_HOPS..DATA_HOPS + form.len()].copy_from_slice(form);
            let Ok(Packet::Data(d)) = Packet::decode(&long[..DATA_HOPS + form.len()]) else {
                panic!("{form:?}")
            };
            assert_eq!((d.hops, d.payload.len()), (hops, 0));
        }
    }

    #[test]
    fn formats() {
        // A DATA, ACK, ask or status in a format this code does not speak
        // is rejected; a heartbeat and a piece are read whatever their
        // sender speaks.
        let mut data = [0u8; DATA_HEADER_LEN + 1];
        let mut ack = [ANSWER_BIT; ACK_LEN];
        let mut ask = [ASK_AUX; ASK_LEN];
        let mut status = [STATUS_AUX; STATUS_FRAME_LEN];
        let mut notice = [0u8; NOTICE_LEN];
        notice[FIRST] = NoticeKind::Arrived.code();
        let mut hb = [0; HEARTBEAT_LEN];
        hb[FIRST] = HEARTBEAT_BIT;
        let mut piece = [0u8; MAX_FRAME];
        piece[FIRST] = PIECE_AUX;
        for f in 0..=u8::MAX {
            data[VERSION] = f;
            ack[VERSION] = f;
            ask[VERSION] = f;
            status[VERSION] = f;
            notice[VERSION] = f;
            hb[VERSION] = f;
            piece[VERSION] = f;
            let Ok(Packet::Heartbeat(h)) = Packet::decode(&hb) else {
                panic!("a heartbeat of byte {f:#x}")
            };
            assert_eq!(h.formats, Formats(f));
            assert!(
                matches!(Packet::decode(&piece), Ok(Packet::Update(_))),
                "a piece of byte {f:#x}"
            );
            if f == FORMAT {
                continue;
            }
            for frame in [&data[..], &ack, &ask, &status, &notice] {
                assert_eq!(Packet::decode(frame), Err(DecodeError::Format(f)));
            }
        }
        // Another format's DATA is reported as such, whatever its hop count
        // or length would mean in this one.
        let other = FORMAT + 1;
        let mut hops = [0u8; DATA_HEADER_MAX];
        hops[VERSION] = other;
        hops[DATA_HOPS..].copy_from_slice(&[0x81, 0x80, 0x80]);
        assert_eq!(Packet::decode(&hops), Err(DecodeError::Format(other)));
        let mut long = [0u8; MAX_FRAME];
        long[VERSION] = other;
        assert_eq!(Packet::decode(&long[..2]), Err(DecodeError::Format(other)));
        assert_eq!(Packet::decode(&long), Err(DecodeError::Format(other)));
        assert_eq!(Packet::decode(&long[..1]), Err(DecodeError::Short));
    }

    /// spec "Packet formats": DATA's first byte `00nk kkkk`, the notify bit
    /// beside each channel; a frame from node to node never with it; 18 to
    /// 31 reserved.
    #[test]
    fn the_notify_bit_in_data_s_first_byte() {
        let mut buf = [0; MAX_FRAME];
        for c in 0..CHANNELS {
            for notify in [false, true] {
                let d = Data {
                    sender_home: Channel::new(c).unwrap(),
                    notify,
                    dst_hop: NodeId([1; ID_LEN]),
                    src_hop: NodeId([2; ID_LEN]),
                    dst_pos: Position::default(),
                    dst_id: NodeId([3; ID_LEN]),
                    wrong: 0,
                    hops: 0,
                    payload: b"hi",
                };
                let len = Packet::Data(d).encode(&mut buf).unwrap();
                assert_eq!(buf[FIRST], c | u8::from(notify) << 5, "{c} {notify}");
                assert_eq!(Packet::decode(&buf[..len]), Ok(Packet::Data(d)));
            }
        }
        // Each frame from node to node, at its own length, read without the
        // notify bit and rejected with it.
        let ask = Packet::Status(StatusFrame::Ask {
            to: NodeId([1; ID_LEN]),
            from: NodeId([2; ID_LEN]),
        });
        let tell = Packet::Status(StatusFrame::Tell {
            to: NodeId([1; ID_LEN]),
            from: NodeId([2; ID_LEN]),
            status: Status::default(),
        });
        let notice = |kind| {
            Packet::Notice(Notice {
                kind,
                dst_hop: NodeId([1; ID_LEN]),
                src_hop: NodeId([2; ID_LEN]),
                channel: Channel::new(4).unwrap(),
                of: MsgId::of(Position::default(), NodeId([3; ID_LEN]), b"hi"),
            })
        };
        let piece_bytes = [7; PIECE_BYTES];
        let piece = Packet::Update(Update {
            version: 1,
            block: 0,
            index: 0,
            bytes: &piece_bytes,
        });
        for (kind, p) in [
            (13, notice(NoticeKind::Arrived)),
            (14, notice(NoticeKind::NotThere)),
            (PIECE_AUX, piece),
            (ASK_AUX, ask),
            (STATUS_AUX, tell),
        ] {
            let len = p.encode(&mut buf).unwrap();
            assert_eq!(buf[FIRST], kind);
            assert_eq!(Packet::decode(&buf[..len]), Ok(p));
            buf[FIRST] = kind | NOTIFY_BIT;
            assert_eq!(
                Packet::decode(&buf[..len]),
                Err(DecodeError::Reserved(kind | NOTIFY_BIT)),
                "{kind} with the notify bit"
            );
        }
        let mut frame = [0u8; MAX_FRAME];
        frame[VERSION] = FORMAT;
        for kind in 18..=31 {
            for len in [ASK_LEN, NOTICE_LEN, MAX_FRAME] {
                frame[FIRST] = kind;
                assert_eq!(
                    Packet::decode(&frame[..len]),
                    Err(DecodeError::Reserved(kind)),
                    "{kind} reserved"
                );
            }
        }
    }

    /// spec "Packet formats": a notice is 21 bytes, its `channel` a channel;
    /// its airtimes those of "Notices".
    #[test]
    fn a_notice_s_bytes() {
        use crate::sniff::LONG_PREAMBLE_SYMBOLS;
        let of = MsgId::of(Position::default(), NodeId([3; ID_LEN]), b"hi");
        let n = Notice {
            kind: NoticeKind::NotThere,
            dst_hop: NodeId([1, 2, 3, 4, 5, 6]),
            src_hop: NodeId([7, 8, 9, 10, 11, 12]),
            channel: Channel::new(12).unwrap(),
            of,
        };
        let mut buf = [0; MAX_FRAME];
        let len = Packet::Notice(n).encode(&mut buf).unwrap();
        let mut want = std::vec![14, FORMAT, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 12];
        want.extend_from_slice(&of.to_bytes());
        assert_eq!(&buf[..len], &want[..]);
        assert_eq!(&buf[NOTICE_ID..NOTICE_ID + 4], &of.wire().0.to_be_bytes());
        let us = |len: usize, pre| time_on_air(len as u8, pre).as_micros();
        assert_eq!(us(NOTICE_LEN, MIN_PREAMBLE_SYMBOLS), 19_520);
        assert_eq!(us(NOTICE_LEN, LONG_PREAMBLE_SYMBOLS), 253_760);
        use DecodeError::*;
        assert_eq!(Packet::decode(&buf[..len - 1]), Err(Short));
        let mut long = buf;
        assert_eq!(Packet::decode(&long[..len + 1]), Err(BadLength));
        for channel in [13, 15, 0xff] {
            long[NOTICE_CHANNEL] = channel;
            assert_eq!(
                Packet::decode(&long[..len]),
                Err(ChannelOutOfRange(channel)),
                "channel {channel}"
            );
        }
    }

    /// Every value of the byte, by the rule: the newest in the low five
    /// bits, how many below it in the high three, never below format 1
    /// (spec "Packet formats").
    #[test]
    fn every_formats_byte_reads_as_the_rule_says() {
        for b in 0..=u8::MAX {
            let f = Formats(b);
            let (newest, older) = (b & 0x1f, b >> 5);
            assert_eq!(f.newest(), newest, "{b:#x}");
            for k in 0..=u8::MAX {
                let spoken = newest != 0 && k >= 1 && k <= newest && k + older >= newest;
                assert_eq!(f.speaks(k), spoken, "{b:#x} speaks {k}");
            }
        }
        assert_eq!(Formats::OURS, Formats(2));
        assert!((0..=u8::MAX).filter(|&k| Formats::OURS.speaks(k)).eq([2]));
        // The bench build's byte that tests the rule (roadmap D208).
        assert!((0..=u8::MAX)
            .filter(|&k| Formats(0x23).speaks(k))
            .eq([2, 3]));
        assert!((0..=u8::MAX)
            .filter(|&k| Formats(0x22).speaks(k))
            .eq([1, 2]));
        assert!((0..=u8::MAX).filter(|&k| Formats(0xe3).speaks(k)).eq(1..=3));
        assert!((0..=u8::MAX)
            .filter(|&k| Formats(0xff).speaks(k))
            .eq(24..=31));
        assert!(!(0..=u8::MAX).any(|k| Formats(0xe0).speaks(k)));
    }

    /// The format two nodes use is the newest both speak; with none, they
    /// share none (spec "Packet formats").
    #[test]
    fn the_format_shared_is_the_newest_both_speak() {
        let f = Formats;
        for (a, b, shared) in [
            (0x01, 0x01, Some(1)),
            (0x22, 0x01, Some(1)),
            (0x22, 0x22, Some(2)),
            (0x02, 0x01, None),
            (0x02, 0x22, Some(2)),
            (0x00, 0x01, None),
            (0x00, 0x00, None),
            (0xe0, 0xe0, None),
            (0x45, 0x23, Some(3)),
            (0x45, 0x02, None),
        ] {
            assert_eq!(f(a).shared(f(b)), shared, "{a:#x} {b:#x}");
            assert_eq!(f(b).shared(f(a)), shared, "{b:#x} {a:#x}");
            assert_eq!(f(a).shares(f(b)), shared.is_some());
        }
        // Against every byte, the rule by enumeration.
        for a in 0..=u8::MAX {
            for b in 0..=u8::MAX {
                let both = (1..=31).rev().find(|&k| f(a).speaks(k) && f(b).speaks(k));
                assert_eq!(f(a).shared(f(b)), both, "{a:#x} {b:#x}");
            }
        }
    }

    /// Each flag in its bit, read whatever the others say; the flags
    /// that say what follows the 13 bytes are read as they say, and
    /// what follows beyond is ignored (spec "Packet formats").
    #[test]
    fn every_flags_byte_reads_as_it_says() {
        let mut hb = [0u8; HEARTBEAT_MAX + 3];
        hb[FIRST] = HEARTBEAT_BIT;
        hb[VERSION] = Formats::OURS.0;
        for flags in 0..=u8::MAX {
            hb[HEARTBEAT_FLAGS] = flags;
            let follows = (flags & SECTION != 0) as usize * SECTION_LEN
                + (flags & TIMING != 0) as usize * TIMING_LEN;
            let got = Packet::decode(&hb[..HEARTBEAT_LEN + follows]);
            if flags & (PING | TIMING) == PING {
                assert_eq!(
                    got,
                    Err(DecodeError::Timing),
                    "{flags:#x}: a relay's burst untimed"
                );
                continue;
            }
            let Ok(Packet::Heartbeat(h)) = got else {
                panic!("{flags:#x}: {got:?}")
            };
            assert_eq!(h.section.is_some(), flags & SECTION != 0, "{flags:#x}");
            assert_eq!(h.timing.is_some(), flags & TIMING != 0, "{flags:#x}");
            assert_eq!(h.ping, flags & PING != 0, "{flags:#x}");
            assert_eq!(h.map_point, flags & MAP_POINT != 0, "{flags:#x}");
            assert_eq!(h.carried, flags & CARRIED != 0, "{flags:#x}");
            assert_eq!(h.sent, flags & SENT_BITS, "{flags:#x}");
            assert_eq!(h.role, HeartbeatRole::Relay, "{flags:#x}");
            assert_eq!(
                Packet::decode(&hb[..HEARTBEAT_LEN + follows + 3]),
                got,
                "{flags:#x}: bytes after what the flags say are ignored"
            );
            if follows > 0 {
                assert_eq!(
                    Packet::decode(&hb[..HEARTBEAT_LEN + follows - 1]),
                    Err(DecodeError::Short),
                    "{flags:#x}"
                );
            }
        }
    }

    /// The role in its two bits of the first byte, over the home channel.
    #[test]
    fn the_role_in_the_first_byte() {
        let mut buf = [0; MAX_FRAME];
        for (role, first) in [
            (HeartbeatRole::Relay, 0x84),
            (HeartbeatRole::Leaving, 0x94),
            (HeartbeatRole::Sleepy, 0xa4),
            (HeartbeatRole::Anchorless, 0xb4),
        ] {
            let hb = Heartbeat {
                role,
                ..heartbeat()
            };
            let len = Packet::Heartbeat(hb).encode(&mut buf).unwrap();
            assert_eq!(buf[FIRST], first, "{role:?}");
            assert_eq!(Packet::decode(&buf[..len]), Ok(Packet::Heartbeat(hb)));
        }
    }

    /// The timing after the 13 bytes and the section, two bytes
    /// big-endian (spec "Packet formats").
    #[test]
    fn a_heartbeat_s_timing() {
        let mut buf = [0; MAX_FRAME];
        let section = Section {
            runs: 0x0102_0304,
            image: None,
            complete: 0,
            have: 0,
        };
        for (timing, form) in [
            (0, [0x00, 0x00]),
            (127, [0x00, 0x7f]),
            (128, [0x00, 0x80]),
            (MAX_TIMING, [0xff, 0xff]),
        ] {
            for section in [None, Some(section)] {
                let hb = Heartbeat {
                    timing: Some(timing),
                    section,
                    ..heartbeat()
                };
                let len = Packet::Heartbeat(hb).encode(&mut buf).unwrap();
                let at = if section.is_some() { 26 } else { 13 };
                assert_eq!(len, at + TIMING_LEN);
                assert_eq!(buf[at..len], form, "{timing}");
                let flags = if section.is_some() {
                    SECTION | TIMING
                } else {
                    TIMING
                };
                assert_eq!(buf[HEARTBEAT_FLAGS], flags);
                assert_eq!(Packet::decode(&buf[..len]), Ok(Packet::Heartbeat(hb)));
            }
        }
        // A sleepy node's heartbeat carries none, and a relay's burst
        // always carries it.
        for (ping, role, timing) in [
            (false, HeartbeatRole::Sleepy, Some(0)),
            (true, HeartbeatRole::Anchorless, Some(0)),
            (true, HeartbeatRole::Relay, None),
            (true, HeartbeatRole::Leaving, None),
        ] {
            let hb = Heartbeat {
                timing,
                ping,
                role,
                ..heartbeat()
            };
            assert_eq!(
                Packet::Heartbeat(hb).encode(&mut buf),
                Err(EncodeError::Timing),
                "{ping} {role:?}"
            );
        }
        let burst = Heartbeat {
            timing: Some(300),
            ping: true,
            ..heartbeat()
        };
        let len = Packet::Heartbeat(burst).encode(&mut buf).unwrap();
        assert_eq!(len, 15);
        assert_eq!(buf[HEARTBEAT_FLAGS], PING | TIMING);
        assert_eq!(Packet::decode(&buf[..len]), Ok(Packet::Heartbeat(burst)));
    }

    /// The heartbeats whose timing is rejected (spec "Packet formats").
    #[test]
    fn a_heartbeat_s_timing_rejected() {
        let mut buf = [0; MAX_FRAME];
        let hb = Heartbeat {
            timing: Some(200),
            ..heartbeat()
        };
        let len = Packet::Heartbeat(hb).encode(&mut buf).unwrap();
        // A sleepy node's, whatever the ping flag.
        for role in [HeartbeatRole::Sleepy, HeartbeatRole::Anchorless] {
            for ping in [0, PING] {
                let mut b = buf;
                b[FIRST] |= (role as u8) << ROLE_SHIFT;
                b[HEARTBEAT_FLAGS] |= ping;
                assert_eq!(
                    Packet::decode(&b[..len]),
                    Err(DecodeError::Timing),
                    "{role:?} {ping:#x}"
                );
            }
        }
        // A relay's burst with no timing.
        let mut b = [0u8; HEARTBEAT_LEN];
        b[FIRST] = HEARTBEAT_BIT;
        b[VERSION] = FORMAT;
        b[HEARTBEAT_FLAGS] = PING;
        assert_eq!(
            Packet::decode(&b),
            Err(DecodeError::Timing),
            "a burst's untimed"
        );
        b[FIRST] |= (HeartbeatRole::Sleepy as u8) << ROLE_SHIFT;
        assert!(Packet::decode(&b).is_ok(), "a sleepy node's burst");
    }

    /// The version byte's cost in DATA (spec "Hand-over"): a block of
    /// symbols for 90 of the 225 payload lengths, those whose frame is 1
    /// or 4 bytes mod 5, 0.51 ms on average;
    /// and the wrong-hop count's: a block for the 100-byte text of spec
    /// "Capacity and sizing", 73.28 to 74.56 ms.
    #[test]
    fn the_version_byte_in_data() {
        let air = |len: usize| time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS).as_micros();
        let block = air(16) - air(15);
        assert_eq!(block, 1280, "5 symbols of 256 µs");
        let grows: std::vec::Vec<usize> = (0..=MAX_PAYLOAD)
            .filter(|p| air(DATA_HEADER_LEN + p) > air(DATA_HEADER_LEN - FORMAT_LEN + p))
            .collect();
        assert_eq!(grows.len(), 90);
        let mean_us = grows.len() as u64 * block / (MAX_PAYLOAD as u64 + 1);
        assert_eq!(mean_us, 512);
        assert!(grows
            .iter()
            .all(|p| matches!((DATA_HEADER_LEN + p) % 5, 1 | 4)));
        let text = DATA_HEADER_LEN + 100;
        assert_eq!(air(text - WRONG_LEN), 73_280);
        assert_eq!(air(text), 74_560);
    }

    #[test]
    fn bench_frames_are_rejected() {
        let mut frame = [0u8; HEARTBEAT_LEN];
        frame[FIRST] = BENCH_FIRST;
        for kind in 0..=u8::MAX {
            frame[HEARTBEAT_FLAGS] = kind;
            assert_eq!(
                Packet::decode(&frame),
                Err(DecodeError::ChannelOutOfRange(BENCH_CHANNEL))
            );
        }
    }

    #[test]
    fn exact_bytes() {
        // Pin the layouts: field order, big-endian positions and IDs.
        let mut buf = [0; MAX_FRAME];
        let position = Position::from_degrees(50.45, 30.52);
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(12).unwrap(),
            formats: Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: NodeId([1, 2, 3, 4, 5, 6]),
            short: ShortName(0x0708_090a),
            section: None,
        };
        let len = Packet::Heartbeat(hb).encode(&mut buf).unwrap();
        assert_eq!(
            &buf[..len],
            &[0x8c, FORMAT, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
        );
        let section = Section {
            runs: 0,
            image: None,
            complete: 0,
            have: 0,
        };
        for (bit, set) in [
            (0x01, Heartbeat { sent: 1, ..hb }),
            (0x07, Heartbeat { sent: 7, ..hb }),
            (
                0x08,
                Heartbeat {
                    carried: true,
                    ..hb
                },
            ),
            (
                0x10,
                Heartbeat {
                    map_point: true,
                    ..hb
                },
            ),
            (
                0x60,
                Heartbeat {
                    ping: true,
                    timing: Some(0),
                    ..hb
                },
            ),
            (
                0x40,
                Heartbeat {
                    timing: Some(0),
                    ..hb
                },
            ),
            (
                0x80,
                Heartbeat {
                    section: Some(section),
                    ..hb
                },
            ),
        ] {
            Packet::Heartbeat(set).encode(&mut buf).unwrap();
            assert_eq!(buf[..2], [0x8c, FORMAT], "{bit:#x}: only the flags byte");
            assert_eq!(buf[2], bit);
        }
        assert_eq!(
            time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS),
            Duration::from_micros(14_400),
            "56.25 symbols at SF5"
        );

        let ack = Ack {
            msg_id: WireId(0x0102_0304),
            from: NodeId([5, 6, 7, 8, 9, 10]),
            to: NodeId([11, 12, 13, 14, 15, 16]),
            outcome: Outcome::Taken,
        };
        let len = Packet::Ack(ack).encode(&mut buf).unwrap();
        assert_eq!(
            &buf[..len],
            &[0x40, FORMAT, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
        );
        assert_eq!(
            time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS),
            Duration::from_micros(16_960),
            "66.25 symbols at SF5"
        );
        let refused = Ack {
            outcome: Outcome::Refused(24),
            ..ack
        };
        let len = Packet::Ack(refused).encode(&mut buf).unwrap();
        assert_eq!(
            &buf[..len],
            &[0x58, FORMAT, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
            "the wait"
        );
        let unsaid = Ack {
            outcome: Outcome::Refused(0),
            ..ack
        };
        Packet::Ack(unsaid).encode(&mut buf).unwrap();
        assert_eq!(buf[0], 0x41, "a refusal is never told as taken");
        let longest = Ack {
            outcome: Outcome::Refused(u8::MAX),
            ..ack
        };
        Packet::Ack(longest).encode(&mut buf).unwrap();
        assert_eq!(buf[0], 0x7f, "nor past the longest wait");
        let seen = Ack {
            outcome: Outcome::Seen,
            ..ack
        };
        let len = Packet::Ack(seen).encode(&mut buf).unwrap();
        assert_eq!(buf[0], 0xc0, "the seen flag over the ACK kind, wait 0");
        assert_eq!(Packet::decode(&buf[..len]), Ok(Packet::Ack(seen)));
        assert_eq!(
            time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS),
            Duration::from_micros(16_960),
            "a seen ACK costs what any ACK costs"
        );
        for (first, role, home) in [
            (0x80, HeartbeatRole::Relay, 0),
            (0x9c, HeartbeatRole::Leaving, 12),
            (0xa5, HeartbeatRole::Sleepy, 5),
            (0xb3, HeartbeatRole::Anchorless, 3),
        ] {
            let Ok(Packet::Heartbeat(hb)) =
                Packet::decode(&[first, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
            else {
                panic!("{first:#x} is a heartbeat");
            };
            assert_eq!((hb.role, hb.home.index()), (role, home), "{first:#x}");
        }
        assert_eq!(
            Packet::Heartbeat(Heartbeat {
                sent: 8,
                ..heartbeat()
            })
            .encode(&mut buf),
            Err(EncodeError::Sent),
            "three bits"
        );

        let d = Data {
            notify: false,
            sender_home: Channel::new(9).unwrap(),
            dst_hop: NodeId([1, 2, 3, 4, 5, 6]),
            src_hop: NodeId([7, 8, 9, 10, 11, 12]),
            dst_pos: position,
            dst_id: NodeId([13, 14, 15, 16, 17, 18]),
            wrong: 20,
            hops: 19,
            payload: &[21, 22],
        };
        let len = Packet::Data(d).encode(&mut buf).unwrap();
        let mut want = std::vec![0x09, FORMAT, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        want.extend_from_slice(&position.encode());
        want.extend_from_slice(&[13, 14, 15, 16, 17, 18, 20, 19, 21, 22]);
        assert_eq!(&buf[..len], &want[..]);
        for (hops, form) in [
            (127, &[0x7f][..]),
            (128, &[0x81, 0x00]),
            (0x1234, &[0xa4, 0x34]),
            (16_383, &[0xff, 0x7f]),
            (16_384, &[0x81, 0x80, 0x00]),
            (MAX_HOPS, &[0xff, 0xff, 0x7f]),
        ] {
            let len = Packet::Data(Data { hops, ..d }).encode(&mut buf).unwrap();
            let end = DATA_HOPS + form.len();
            assert_eq!(
                &buf[DATA_HOPS..end],
                form,
                "{hops}: 7-bit groups, most significant first"
            );
            assert_eq!(&buf[end..len], &[21, 22]);
        }
        let header = Data { payload: &[], ..d };
        let len = Packet::Data(header).encode(&mut buf).unwrap();
        assert_eq!(
            time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS),
            Duration::from_micros(23_360),
            "91.25 symbols at SF5"
        );
    }
}
