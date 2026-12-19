//! The phone link's values, one codec for the firmware and the app's tests
//! (spec "Phone link"). Positions and node IDs keep the radio's encodings;
//! integers are big-endian. Decoders of what the node writes ignore trailing
//! bytes a later version may append; values the app writes are taken only
//! whole (spec "Versions").

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use bark_proto::status::ReadingAge;
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{Instant, MsgId, NodeId, NoticeKind, Position, WireId};

/// The link version this crate speaks, in [`Node::version`]. Every change
/// to the attribute table takes a new one: the node tells a bonded phone of
/// a change by the version it last saw (spec "Versions").
pub const VERSION: u8 = 5;

/// The oldest link version whose apps this node serves, in
/// [`Node::oldest`] (spec "Versions").
pub const OLDEST: u8 = VERSION;

/// Whether an app of link version `version`, serving nodes from `oldest`
/// on, and this node serve each other (spec "Versions").
pub const fn compatible(version: u8, oldest: u8) -> bool {
    version >= OLDEST && VERSION >= oldest
}

/// The ATT MTU the node offers: the longest LL data PDU payload with the
/// data length extension, 251 bytes (Bluetooth Core Specification 5.0,
/// Vol 6 Part B §2.4), less the 4-byte L2CAP header (Vol 3 Part A §3.1).
pub const ATT_MTU: u16 = 251 - 4;

/// Bytes of a value an ATT PDU carries at an MTU: a write request and a
/// notification each spend 3 on the opcode and the handle (Vol 3 Part F
/// §3.4.5.1, §3.4.7.1).
pub const fn value_room(mtu: u16) -> usize {
    mtu as usize - 3
}

/// The ATT MTU every connection starts with (Vol 3 Part F §3.2.8).
pub const DEFAULT_ATT_MTU: u16 = 23;

/// The 128-bit UUIDs, as numbers; [`le_bytes`] gives the order on the air.
/// One random version-4 UUID, its second 16 bits counting the service and
/// its characteristics in the order of the spec's table (spec "The service").
pub mod uuid {
    /// The service.
    pub const SERVICE: u128 = 0x28bc0001_a1b8_4893_9537_2ee3559d7644;
    /// Node: read ([`crate::Node`]).
    pub const NODE: u128 = 0x28bc0002_a1b8_4893_9537_2ee3559d7644;
    /// Status: read, notify ([`crate::Status`]).
    pub const STATUS: u128 = 0x28bc0003_a1b8_4893_9537_2ee3559d7644;
    /// Send: write ([`crate::Send`]).
    pub const SEND: u128 = 0x28bc0004_a1b8_4893_9537_2ee3559d7644;
    /// Inbox: read the oldest message, write an ID to confirm it and those
    /// before it ([`crate::Message`], [`crate::Confirm`]). `000f` after
    /// [`PUBLIC`] is not used again.
    pub const INBOX: u128 = 0x28bc0005_a1b8_4893_9537_2ee3559d7644;
    /// Given back: read, notify ([`crate::GivenBack`]).
    pub const GIVEN_BACK: u128 = 0x28bc0006_a1b8_4893_9537_2ee3559d7644;
    /// Map point: write ([`crate::MapPoint`]).
    pub const MAP_POINT: u128 = 0x28bc0007_a1b8_4893_9537_2ee3559d7644;
    /// Clock: write the phone's time, read the node's ([`crate::Clock`],
    /// [`crate::NodeTime`]).
    pub const CLOCK: u128 = 0x28bc0008_a1b8_4893_9537_2ee3559d7644;
    /// Home: write the mailbox key or clear it, read the mailbox's
    /// numbers ([`crate::home`]).
    pub const HOME: u128 = 0x28bc0009_a1b8_4893_9537_2ee3559d7644;
    /// Neighbours: write a slot, read the neighbour table from it
    /// ([`crate::neighbours`]).
    pub const NEIGHBOURS: u128 = 0x28bc000a_a1b8_4893_9537_2ee3559d7644;
    /// Update: begin, commit and reboot, and read where the update stands
    /// ([`crate::update`]).
    pub const UPDATE: u128 = 0x28bc000b_a1b8_4893_9537_2ee3559d7644;
    /// Image: write the image's bytes, with or without a response
    /// ([`crate::update::Piece`]).
    pub const IMAGE: u128 = 0x28bc000c_a1b8_4893_9537_2ee3559d7644;
    /// Recipient: write the phone's recipient tag at this node
    /// ([`crate::Recipient`]).
    pub const RECIPIENT: u128 = 0x28bc000d_a1b8_4893_9537_2ee3559d7644;
    /// Public: read and write whether the node serves phones without
    /// pairing ([`crate::Public`]).
    pub const PUBLIC: u128 = 0x28bc000e_a1b8_4893_9537_2ee3559d7644;
    /// Ask: write a neighbour's ID to ask it for its status, read and
    /// notify the last answer ([`crate::Ask`], [`crate::Answer`]).
    pub const ASK: u128 = 0x28bc0010_a1b8_4893_9537_2ee3559d7644;
    /// Phones: list the node's records, and remove one with a code drawn
    /// on the screen ([`crate::phones`]).
    pub const PHONES: u128 = 0x28bc0011_a1b8_4893_9537_2ee3559d7644;
    /// Notices: read, notify what became of the phone's messages
    /// ([`crate::Notices`]).
    pub const NOTICES: u128 = 0x28bc0012_a1b8_4893_9537_2ee3559d7644;
    /// What a public node advertises in place of [`SERVICE`], and under
    /// which its second advertisement carries the guests' bits
    /// ([`crate::GuestBits`]); no attribute has it (spec "Public nodes").
    pub const PUBLIC_NODE: u128 = 0x28bc1001_a1b8_4893_9537_2ee3559d7644;
}

/// A UUID's bytes in the order BLE sends them, least significant first
/// (Vol 3 Part B §2.5.1).
pub const fn le_bytes(uuid: u128) -> [u8; 16] {
    uuid.to_le_bytes()
}

/// The prefix of the node's advertised name; the twelve hex digits of its
/// ID follow, as on its display.
pub const NAME_PREFIX: &str = "bark-";

/// The advertised name: [`NAME_PREFIX`] and the ID in lowercase hex.
pub fn name(id: NodeId) -> [u8; NAME_LEN] {
    let digit = |n: u8| b"0123456789abcdef"[usize::from(n)];
    let mut name = [0u8; NAME_LEN];
    name[..NAME_PREFIX.len()].copy_from_slice(NAME_PREFIX.as_bytes());
    for (i, byte) in id.0.into_iter().enumerate() {
        name[NAME_PREFIX.len() + 2 * i] = digit(byte >> 4);
        name[NAME_PREFIX.len() + 2 * i + 1] = digit(byte & 0x0F);
    }
    name
}

/// Bytes in the advertised name.
pub const NAME_LEN: usize = NAME_PREFIX.len() + 2 * NodeId::LEN;

/// ATT error codes the node answers a write with (Vol 3 Part F §3.4.1.1).
pub mod att {
    /// The link is not authenticated: the node no longer holds the bond.
    pub const INSUFFICIENT_AUTHENTICATION: u8 = 0x05;
    /// The link is not encrypted: as above, from a phone that has a key.
    pub const INSUFFICIENT_ENCRYPTION: u8 = 0x0F;
    /// The value's length is not one the characteristic takes.
    pub const INVALID_LENGTH: u8 = 0x0D;
    /// The value has the right length and a field it does not take.
    pub const VALUE_NOT_ALLOWED: u8 = 0x13;
    /// The node did not take the write in time, whatever the write: no
    /// state of the node, and the app may write it again (spec "The
    /// service"; Vol 3 Part F §3.4.1.1, Unlikely Error).
    pub const UNLIKELY: u8 = 0x0E;
    /// Not now, a state of the node: it takes no message, or the turn is
    /// another phone's ([`crate::turn`]), and the app waits for
    /// [`crate::Status::ready`]; to the empty [`crate::Ask`], it begins no
    /// burst, for a reason other than [`NO_AIRTIME`] (spec "The neighbour
    /// map"); to a home set, it has no mailbox this boot (spec
    /// "Settings"). The first application error code, 0x80 to 0x9F.
    pub const NOT_READY: u8 = 0x80;
    /// The node refused a begin, a commit or a reboot of an update; Update
    /// says why ([`crate::update::Refusal`]).
    pub const REFUSED: u8 = 0x81;
    /// The app's link version and the node's do not serve each other; the
    /// node answers Recipient's write so, then ends the link (spec "Versions").
    pub const INCOMPATIBLE: u8 = 0x82;
    /// No airtime for it now: the node's duty-cycle bucket cannot pay for
    /// what the write asks, and refills within a minute. Answered only to
    /// the empty [`crate::Ask`] (spec "The neighbour map").
    pub const NO_AIRTIME: u8 = 0x83;
}

/// Why a value was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Malformed {
    /// Too short, too long, or not a length the value has.
    Length,
    /// A field holds what it may not.
    Value,
}

impl Malformed {
    /// The ATT error the node answers a write with.
    pub const fn att_error(self) -> u8 {
        match self {
            Malformed::Length => att::INVALID_LENGTH,
            Malformed::Value => att::VALUE_NOT_ALLOWED,
        }
    }
}

const POS: usize = Position::WIRE_LEN;
const ID: usize = NodeId::LEN;
const MSG_ID: usize = 4;

fn position(b: &[u8]) -> Position {
    Position::decode(b[..POS].try_into().expect("seven bytes"))
}

fn node_id(b: &[u8]) -> NodeId {
    NodeId(b[..ID].try_into().expect("six bytes"))
}

fn msg_id(b: &[u8]) -> WireId {
    WireId(u32::from_be_bytes(
        b[..MSG_ID].try_into().expect("four bytes"),
    ))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Whole seconds from `now` to `until`, rounded up so an app that waits
/// them is never early; 0 once past. Capped at `u16::MAX`, 18 h, beyond the
/// longest wait a refusal tells, 89 min (spec "Bans").
pub fn seconds_left(now: Instant, until: Instant) -> u16 {
    const SECOND_US: u64 = 1_000_000;
    let us = until.since(now).as_micros();
    us.div_ceil(SECOND_US).min(u16::MAX as u64) as u16
}

/// Node, read: what the node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    /// The link version the node speaks.
    pub version: u8,
    /// The oldest link version whose apps it serves ([`OLDEST`]).
    pub oldest: u8,
    /// The node's ID, the second half of its address (spec "Addresses").
    pub id: NodeId,
    /// The firmware image's version (`bark-fw/README.md`, "Updates").
    pub image: u32,
    /// How many more phones may pair with it (spec "Pairing").
    pub room: u8,
    /// What is wrong with the node since it booted.
    pub faults: Faults,
}

/// Node's faults, each holding, once found, until the node boots again
/// (spec "Phone link", Node). A reader ignores the bits it does not know, and so this keeps
/// none of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Faults {
    /// Bit 0: the external flash does not work: it did not answer at boot,
    /// or an item of the mailbox was not written since. The node has no
    /// mailbox until it boots with one.
    pub flash_fails: bool,
}

impl Node {
    /// Bytes in the value.
    pub const LEN: usize = 1 + 1 + ID + 4 + 1 + 1;
    const AT_ID: usize = 2;
    const AT_IMAGE: usize = Self::AT_ID + ID;
    const AT_ROOM: usize = Self::AT_IMAGE + 4;
    const AT_FAULTS: usize = Self::AT_ROOM + 1;

    /// The value.
    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        b[0] = self.version;
        b[1] = self.oldest;
        b[Self::AT_ID..Self::AT_IMAGE].copy_from_slice(&self.id.0);
        b[Self::AT_IMAGE..Self::AT_ROOM].copy_from_slice(&self.image.to_be_bytes());
        b[Self::AT_ROOM] = self.room;
        b[Self::AT_FAULTS] = u8::from(self.faults.flash_fails);
        b
    }

    /// Read a value, ignoring what a later version appends. An older
    /// node's ends before the faults: it is read without them, so that its
    /// version can be told.
    pub fn decode(b: &[u8]) -> Result<Node, Malformed> {
        if b.len() < Self::AT_FAULTS {
            return Err(Malformed::Length);
        }
        Ok(Node {
            version: b[0],
            oldest: b[1],
            id: node_id(&b[Self::AT_ID..]),
            image: u32_at(b, Self::AT_IMAGE),
            room: b[Self::AT_ROOM],
            faults: Faults {
                flash_fails: b.get(Self::AT_FAULTS).is_some_and(|f| f & 1 != 0),
            },
        })
    }
}

/// Status, read and notify: how the node stands now. Notified whenever a
/// field changes but [`Status::boot_left_s`] counting down, the GPS's
/// signal and its age moving, and the battery moving less than 8 mV from
/// the value last notified (spec "Phone link", Status). Fits a
/// notification at the default MTU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The node takes a message from the app now ([`Send`]).
    pub ready: bool,
    /// External power, USB, is present.
    pub external_power: bool,
    /// The node is sleepy (spec "Nodes").
    pub sleepy: bool,
    /// The node is carried (spec "Nodes").
    pub carried: bool,
    /// The node's position is a map point, not a GPS fix (spec "Position").
    pub map_point: bool,
    /// The first rotation is under way (spec "Channel at boot").
    pub booting: bool,
    /// A sleepy node without an anchor (spec "Sleepy nodes alone").
    pub anchorless: bool,
    /// The position of the node's address, if it has one: its own, or a
    /// sleepy node's anchor's (spec "Addresses"). Bit 5 of the flags; the
    /// field is zero without it.
    pub address: Option<Position>,
    /// The battery in millivolts as last read, uncalibrated; 0 on external
    /// power and before the first reading.
    pub battery_mv: u16,
    /// The relays (nodes not sleepy) it knows.
    pub relays: u8,
    /// Its live neighbours, sleepy or not (spec "Neighbour status").
    pub heard: u8,
    /// Seconds left of the first rotation, rounded up; 0 once it is over.
    pub boot_left_s: u16,
    /// The low 16 bits of the image version the node is about to install;
    /// 0 when none (spec "Updates over the mesh").
    pub installing: u16,
    /// The phone's messages in the node's ring not yet confirmed, at most
    /// 255; 0 on a guest's link (spec "Phone link", Status).
    pub inbox: u8,
    /// Moves, wrapping, whenever what a Phones read lists changes; 0 on a
    /// guest's link (spec "Phone link", Status).
    pub phones: u8,
    /// The mean C/N0, dB-Hz, of the satellites its GPS used in its latest
    /// reading, the fix kept or not; 0 when that used none, or there was
    /// none (spec "Neighbour status").
    pub gps_cn0: u8,
    /// How long ago that reading was.
    pub gps_age: ReadingAge,
}

impl Status {
    /// Bytes in the value.
    pub const LEN: usize = 1 + POS + 2 + 1 + 1 + 2 + 2 + 1 + 1 + 1 + 1;
    const AT_ADDRESS: usize = 1;
    const AT_BATTERY: usize = Self::AT_ADDRESS + POS;
    const AT_RELAYS: usize = Self::AT_BATTERY + 2;
    const AT_HEARD: usize = Self::AT_RELAYS + 1;
    const AT_BOOT_LEFT: usize = Self::AT_HEARD + 1;
    const AT_INSTALLING: usize = Self::AT_BOOT_LEFT + 2;
    const AT_INBOX: usize = Self::AT_INSTALLING + 2;
    const AT_PHONES: usize = Self::AT_INBOX + 1;
    const AT_GPS: usize = Self::AT_PHONES + 1;
    const AT_GPS_AGE: usize = Self::AT_GPS + 1;

    /// Every flag clear and every count zero.
    pub const EMPTY: Status = Status {
        ready: false,
        external_power: false,
        sleepy: false,
        carried: false,
        map_point: false,
        booting: false,
        anchorless: false,
        address: None,
        battery_mv: 0,
        relays: 0,
        heard: 0,
        boot_left_s: 0,
        installing: 0,
        inbox: 0,
        phones: 0,
        gps_cn0: 0,
        gps_age: ReadingAge::NONE,
    };

    fn flags(&self) -> u8 {
        [
            self.ready,
            self.external_power,
            self.sleepy,
            self.carried,
            self.map_point,
            self.address.is_some(),
            self.booting,
            self.anchorless,
        ]
        .iter()
        .enumerate()
        .fold(0, |f, (bit, &set)| f | (u8::from(set) << bit))
    }

    /// The value.
    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        b[0] = self.flags();
        if let Some(a) = self.address {
            b[Self::AT_ADDRESS..Self::AT_BATTERY].copy_from_slice(&a.encode());
        }
        b[Self::AT_BATTERY..Self::AT_RELAYS].copy_from_slice(&self.battery_mv.to_be_bytes());
        b[Self::AT_RELAYS] = self.relays;
        b[Self::AT_HEARD] = self.heard;
        b[Self::AT_BOOT_LEFT..Self::AT_INSTALLING].copy_from_slice(&self.boot_left_s.to_be_bytes());
        b[Self::AT_INSTALLING..Self::AT_INBOX].copy_from_slice(&self.installing.to_be_bytes());
        b[Self::AT_INBOX] = self.inbox;
        b[Self::AT_PHONES] = self.phones;
        b[Self::AT_GPS] = self.gps_cn0;
        b[Self::AT_GPS_AGE] = self.gps_age.0;
        b
    }

    /// Read a value, ignoring what a later version appends.
    pub fn decode(b: &[u8]) -> Result<Status, Malformed> {
        if b.len() < Self::LEN {
            return Err(Malformed::Length);
        }
        let flag = |bit: u8| b[0] & (1 << bit) != 0;
        Ok(Status {
            ready: flag(0),
            external_power: flag(1),
            sleepy: flag(2),
            carried: flag(3),
            map_point: flag(4),
            booting: flag(6),
            anchorless: flag(7),
            address: flag(5).then(|| position(&b[Self::AT_ADDRESS..])),
            battery_mv: u16_at(b, Self::AT_BATTERY),
            relays: b[Self::AT_RELAYS],
            heard: b[Self::AT_HEARD],
            boot_left_s: u16_at(b, Self::AT_BOOT_LEFT),
            installing: u16_at(b, Self::AT_INSTALLING),
            inbox: b[Self::AT_INBOX],
            phones: b[Self::AT_PHONES],
            gps_cn0: b[Self::AT_GPS],
            gps_age: ReadingAge(b[Self::AT_GPS_AGE]),
        })
    }
}

/// Send, write: a message for the node to originate (spec "Sending").
/// Written while ready is not set, it asks for the turn ([`turn`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Send<'a> {
    /// The notify bit ([`Notices`]; spec "Notices"): the value's first
    /// byte, 1 for set, 0 for not.
    pub notify: bool,
    /// The destination's position (spec "Addresses").
    pub dst_pos: Position,
    /// The destination node.
    pub dst_id: NodeId,
    /// The opaque payload, at most `MAX_PAYLOAD` bytes.
    pub payload: &'a [u8],
}

impl<'a> Send<'a> {
    /// Bytes before the payload.
    pub const HEADER: usize = 1 + POS + ID;
    /// Bytes in the longest value.
    pub const MAX_LEN: usize = Self::HEADER + MAX_PAYLOAD;

    /// The message's ID, by which [`GivenBack`] and [`Notices`] name it;
    /// the notify bit is not hashed (spec "Packet formats").
    pub fn msg_id(&self) -> WireId {
        MsgId::of(self.dst_pos, self.dst_id, self.payload).wire()
    }

    /// The value, into `b`; returns its length.
    pub fn encode(&self, b: &mut [u8; Send::<'static>::MAX_LEN]) -> usize {
        let len = Self::HEADER + self.payload.len();
        assert!(self.payload.len() <= MAX_PAYLOAD, "payload too long");
        b[0] = u8::from(self.notify);
        b[1..1 + POS].copy_from_slice(&self.dst_pos.encode());
        b[1 + POS..Self::HEADER].copy_from_slice(&self.dst_id.0);
        b[Self::HEADER..len].copy_from_slice(self.payload);
        len
    }

    /// Take a written value whole; a notify byte other than 0 or 1 is not
    /// taken.
    pub fn decode(b: &'a [u8]) -> Result<Send<'a>, Malformed> {
        if !(Self::HEADER..=Self::MAX_LEN).contains(&b.len()) {
            return Err(Malformed::Length);
        }
        let notify = match b[0] {
            0 => false,
            1 => true,
            _ => return Err(Malformed::Value),
        };
        Ok(Send {
            notify,
            dst_pos: position(&b[1..]),
            dst_id: node_id(&b[1 + POS..]),
            payload: &b[Self::HEADER..],
        })
    }
}

/// Inbox, read: the oldest message the node holds for the app; empty when
/// none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    /// Its ID, which [`Confirm`] names.
    pub msg_id: WireId,
    /// The opaque payload.
    pub payload: &'a [u8],
}

impl<'a> Message<'a> {
    /// Bytes before the payload.
    pub const HEADER: usize = MSG_ID;
    /// Bytes in the longest value.
    pub const MAX_LEN: usize = Self::HEADER + MAX_PAYLOAD;

    /// The value, into `b`; returns its length.
    pub fn encode(&self, b: &mut [u8; Message::<'static>::MAX_LEN]) -> usize {
        let len = Self::HEADER + self.payload.len();
        assert!(self.payload.len() <= MAX_PAYLOAD, "payload too long");
        b[..MSG_ID].copy_from_slice(&self.msg_id.0.to_be_bytes());
        b[MSG_ID..len].copy_from_slice(self.payload);
        len
    }

    /// Read a value: `None` when the inbox is empty. All past the ID is the
    /// payload, so this value never grows.
    pub fn decode(b: &'a [u8]) -> Result<Option<Message<'a>>, Malformed> {
        match b.len() {
            0 => Ok(None),
            n if (Self::HEADER..=Self::MAX_LEN).contains(&n) => Ok(Some(Message {
                msg_id: msg_id(b),
                payload: &b[MSG_ID..],
            })),
            _ => Err(Malformed::Length),
        }
    }
}

/// Inbox, write: the app has the message with this ID, one of its
/// messages after the last it confirmed, and every one of its before it;
/// an ID not among them is answered 0x13 (spec "Receiving").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirm(pub WireId);

impl Confirm {
    /// Bytes in the value.
    pub const LEN: usize = MSG_ID;

    /// The value.
    pub fn encode(&self) -> [u8; Self::LEN] {
        self.0 .0.to_be_bytes()
    }

    /// Take a written value whole.
    pub fn decode(b: &[u8]) -> Result<Confirm, Malformed> {
        if b.len() != Self::LEN {
            return Err(Malformed::Length);
        }
        Ok(Confirm(msg_id(b)))
    }
}

/// Why a message was given back that did not leave and may go again as
/// it is (spec "Sending", Given back): Given back's `why`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Refused, with a wait.
    Busy = 0,
    /// The node has no live neighbour.
    NoNeighbour = 1,
}

impl Why {
    /// The core's why as Given back tells it: none for no way, which
    /// [`Notices`] tells ([`Kind::NoWay`]).
    pub const fn of(why: bark_proto::Why) -> Option<Why> {
        match why {
            bark_proto::Why::Busy => Some(Why::Busy),
            bark_proto::Why::NoNeighbour => Some(Why::NoNeighbour),
            bark_proto::Why::NoWay => None,
        }
    }

    /// Its code in the value.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The why of `code`, if it is one.
    pub const fn from_code(code: u8) -> Option<Why> {
        match code {
            0 => Some(Why::Busy),
            1 => Some(Why::NoNeighbour),
            _ => None,
        }
    }
}

/// Given back, read and notify: the app's message the node gave back, the
/// wait before it takes another, and why; empty when none was given back
/// since the node last took one (spec "Sending").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GivenBack {
    /// The message's ID ([`Send::msg_id`]).
    pub msg_id: WireId,
    /// Seconds left of the wait ([`seconds_left`]); 0 but for busy.
    pub wait_s: u16,
    /// Why.
    pub why: Why,
}

impl GivenBack {
    /// Bytes in the value.
    pub const LEN: usize = MSG_ID + 2 + 1;

    /// The value.
    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        b[..MSG_ID].copy_from_slice(&self.msg_id.0.to_be_bytes());
        b[MSG_ID..MSG_ID + 2].copy_from_slice(&self.wait_s.to_be_bytes());
        b[MSG_ID + 2] = self.why.code();
        b
    }

    /// Read a value, `None` when empty, ignoring what a later version
    /// appends.
    pub fn decode(b: &[u8]) -> Result<Option<GivenBack>, Malformed> {
        match b.len() {
            0 => Ok(None),
            n if n < Self::LEN => Err(Malformed::Length),
            _ => Ok(Some(GivenBack {
                msg_id: msg_id(b),
                wait_s: u16_at(b, MSG_ID),
                why: Why::from_code(b[MSG_ID + 2]).ok_or(Malformed::Value)?,
            })),
        }
    }
}

/// What became of a message, as an entry of [`Notices`] says it (spec
/// "Sending", Notices).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Its search found no way: the core gave it back for it, which no
    /// notice on the air says.
    NoWay = 0,
    /// An arrived notice named it; the code is the notice's on the air.
    Arrived = 13,
    /// A not-there notice named it; the same.
    NotThere = 14,
}

impl Kind {
    /// Its code in an entry.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The kind of `code`, if it is one.
    pub const fn of(code: u8) -> Option<Kind> {
        match code {
            0 => Some(Kind::NoWay),
            13 => Some(Kind::Arrived),
            14 => Some(Kind::NotThere),
            _ => None,
        }
    }
}

impl From<NoticeKind> for Kind {
    fn from(kind: NoticeKind) -> Kind {
        match kind {
            NoticeKind::Arrived => Kind::Arrived,
            NoticeKind::NotThere => Kind::NotThere,
        }
    }
}

// An arrived or a not-there entry has the notice's code on the air.
const _: () = assert!(Kind::Arrived.code() == NoticeKind::Arrived.code());
const _: () = assert!(Kind::NotThere.code() == NoticeKind::NotThere.code());

/// One entry of [`Notices`]: a message of the phone's and what became of
/// it (spec "Notices").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The message's ID ([`Send::msg_id`]).
    pub msg_id: WireId,
    /// What became of it.
    pub kind: Kind,
}

impl Notice {
    /// Bytes in an entry.
    pub const LEN: usize = MSG_ID + 1;

    fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        b[..MSG_ID].copy_from_slice(&self.msg_id.0.to_be_bytes());
        b[MSG_ID] = self.kind.code();
        b
    }

    fn decode(b: &[u8; Self::LEN]) -> Result<Notice, Malformed> {
        Ok(Notice {
            msg_id: msg_id(b),
            kind: Kind::of(b[MSG_ID]).ok_or(Malformed::Value)?,
        })
    }
}

/// Notices, read and notify: what became of the phone's messages, or the
/// guests', newest first; empty when none (spec "Sending", Notices). As
/// many as one notification carries at the MTU the node offers; a
/// notification at a smaller MTU carries the newest that fit
/// ([`Notices::encode`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notices {
    /// The entries' bytes, newest first.
    bytes: [u8; Self::MAX_LEN],
    /// Entries held.
    len: u8,
}

impl Default for Notices {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Notices {
    /// The most entries: those one notification carries at [`ATT_MTU`].
    pub const MAX: usize = value_room(ATT_MTU) / Notice::LEN;
    /// Bytes in the longest value.
    pub const MAX_LEN: usize = Self::MAX * Notice::LEN;
    /// None.
    pub const EMPTY: Notices = Notices {
        bytes: [0; Self::MAX_LEN],
        len: 0,
    };

    /// Put `n` first; past [`Notices::MAX`], the oldest goes.
    pub fn told(&mut self, n: Notice) {
        let kept = usize::from(self.len).min(Self::MAX - 1) * Notice::LEN;
        self.bytes.copy_within(..kept, Notice::LEN);
        self.bytes[..Notice::LEN].copy_from_slice(&n.encode());
        self.len = (usize::from(self.len) + 1).min(Self::MAX) as u8;
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The entries, newest first.
    pub fn iter(&self) -> impl Iterator<Item = Notice> + '_ {
        self.bytes[..usize::from(self.len) * Notice::LEN]
            .as_chunks::<{ Notice::LEN }>()
            .0
            .iter()
            .map(|e| Notice::decode(e).expect("only whole entries are held"))
    }

    /// The value as `room` bytes carry it: the newest whole entries that
    /// fit, all of them in [`value_room`] of [`ATT_MTU`].
    pub fn encode(&self, room: usize) -> &[u8] {
        let n = usize::from(self.len).min(room / Notice::LEN);
        &self.bytes[..n * Notice::LEN]
    }

    /// Read a value: whole entries, each of a kind there is.
    pub fn decode(b: &[u8]) -> Result<Notices, Malformed> {
        if b.len() > Self::MAX_LEN || !b.len().is_multiple_of(Notice::LEN) {
            return Err(Malformed::Length);
        }
        for e in b.as_chunks::<{ Notice::LEN }>().0 {
            Notice::decode(e)?;
        }
        let mut n = Self::EMPTY;
        n.bytes[..b.len()].copy_from_slice(b);
        n.len = (b.len() / Notice::LEN) as u8;
        Ok(n)
    }
}

/// The guests' bits, one for each recipient tag modulo 64, which a public
/// node's second advertisement carries while one is up (spec "Public
/// nodes", The guests' bits).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GuestBits(pub u64);

impl GuestBits {
    /// How many there are.
    pub const COUNT: u8 = 64;
    /// Bytes of the bits.
    pub const LEN: usize = 8;
    /// The AD type of Service Data under a 128-bit UUID (Bluetooth Core
    /// Specification Supplement, Part A §1.11).
    pub const AD_TYPE: u8 = 0x21;
    /// Bytes of the Service Data: the public node's UUID, then the bits.
    pub const SERVICE_DATA_LEN: usize = 16 + Self::LEN;

    /// The bit of recipient tag `tag`.
    pub const fn bit(tag: u8) -> u8 {
        tag % Self::COUNT
    }

    /// Only the bit of `tag` up.
    pub const fn of(tag: u8) -> GuestBits {
        GuestBits(1 << Self::bit(tag))
    }

    /// Whether the bit of `tag` is up.
    pub const fn has(self, tag: u8) -> bool {
        self.0 & Self::of(tag).0 != 0
    }

    /// The bits in 8 bytes: bit b of byte b / 8 holds the bit b, counted
    /// from the least significant.
    pub const fn encode(self) -> [u8; Self::LEN] {
        self.0.to_le_bytes()
    }

    /// Read the 8 bytes.
    pub const fn decode(b: [u8; Self::LEN]) -> GuestBits {
        GuestBits(u64::from_le_bytes(b))
    }

    /// The Service Data's bytes after its AD type: the public node's UUID,
    /// least significant byte first as in the UUID list, then the bits.
    pub fn service_data(self) -> [u8; Self::SERVICE_DATA_LEN] {
        let mut b = [0; Self::SERVICE_DATA_LEN];
        b[..16].copy_from_slice(&le_bytes(uuid::PUBLIC_NODE));
        b[16..].copy_from_slice(&self.encode());
        b
    }

    /// The bits in a Service Data's bytes after its AD type: none for
    /// another UUID's; what a later version appends is ignored.
    pub fn of_service_data(b: &[u8]) -> Option<GuestBits> {
        let (uuid, bits) = b.split_first_chunk::<16>()?;
        let bits = bits.first_chunk::<{ Self::LEN }>()?;
        (*uuid == le_bytes(uuid::PUBLIC_NODE)).then(|| Self::decode(*bits))
    }
}

/// Map point, write: set the node's position to a map point, or clear it
/// (spec "Settings").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapPoint {
    /// Clear the map point: one byte, 0.
    Clear,
    /// Set it: one byte, 1, then the position.
    Set(Position),
}

impl MapPoint {
    const CLEAR: u8 = 0;
    const SET: u8 = 1;
    /// Bytes in the longest value.
    pub const MAX_LEN: usize = 1 + POS;

    /// The value, into `b`; returns its length.
    pub fn encode(&self, b: &mut [u8; Self::MAX_LEN]) -> usize {
        match self {
            MapPoint::Clear => {
                b[0] = Self::CLEAR;
                1
            }
            MapPoint::Set(p) => {
                b[0] = Self::SET;
                b[1..].copy_from_slice(&p.encode());
                Self::MAX_LEN
            }
        }
    }

    /// Take a written value whole.
    pub fn decode(b: &[u8]) -> Result<MapPoint, Malformed> {
        match (b.first(), b.len()) {
            (Some(&Self::CLEAR), 1) => Ok(MapPoint::Clear),
            (Some(&Self::SET), Self::MAX_LEN) => Ok(MapPoint::Set(position(&b[1..]))),
            (Some(&Self::CLEAR | &Self::SET), _) | (None, _) => Err(Malformed::Length),
            (Some(_), _) => Err(Malformed::Value),
        }
    }
}

/// The UTC offsets in use, minutes: UTC−12:00 to UTC+14:00 (the time
/// zone database's range).
pub const OFFSETS_MIN: core::ops::RangeInclusive<i16> = -12 * 60..=14 * 60;

/// Clock, write: the phone's time and UTC offset. The node takes the
/// offset always, the time only while it has none from its GPS (spec
/// "Settings").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// UTC seconds since 1970.
    pub utc_s: u32,
    /// Minutes to add to UTC for the phone's local time.
    pub offset_min: i16,
}

impl Clock {
    /// Bytes in the value.
    pub const LEN: usize = 4 + 2;

    /// The value.
    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        b[..4].copy_from_slice(&self.utc_s.to_be_bytes());
        b[4..].copy_from_slice(&self.offset_min.to_be_bytes());
        b
    }

    /// Take a written value whole; an offset outside [`OFFSETS_MIN`] is
    /// not taken.
    pub fn decode(b: &[u8]) -> Result<Clock, Malformed> {
        if b.len() != Self::LEN {
            return Err(Malformed::Length);
        }
        let offset_min = u16_at(b, 4) as i16;
        if !OFFSETS_MIN.contains(&offset_min) {
            return Err(Malformed::Value);
        }
        Ok(Clock {
            utc_s: u32::from_be_bytes(b[..4].try_into().expect("four bytes")),
            offset_min,
        })
    }
}

/// Where the node's time came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeSource {
    /// It has no time: none came, or the one that came has drifted past a
    /// minute.
    None = 0,
    /// Its GPS.
    Gps = 1,
    /// The phone.
    Phone = 2,
}

/// Clock, read: the node's time as it keeps it, and the offset it keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeTime {
    /// UTC seconds since 1970; 0 when the source is none.
    pub utc_s: u32,
    /// The UTC offset the phone last gave, minutes; 0 before one.
    pub offset_min: i16,
    /// Where the time came from.
    pub source: TimeSource,
}

impl NodeTime {
    /// Bytes in the value.
    pub const LEN: usize = Clock::LEN + 1;

    /// The value.
    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        let utc_s = match self.source {
            TimeSource::None => 0,
            _ => self.utc_s,
        };
        b[..Clock::LEN].copy_from_slice(
            &Clock {
                utc_s,
                offset_min: self.offset_min,
            }
            .encode(),
        );
        b[Clock::LEN] = self.source as u8;
        b
    }

    /// Read a value, ignoring what a later version appends.
    pub fn decode(b: &[u8]) -> Result<NodeTime, Malformed> {
        if b.len() < Self::LEN {
            return Err(Malformed::Length);
        }
        let source = match b[Clock::LEN] {
            0 => TimeSource::None,
            1 => TimeSource::Gps,
            2 => TimeSource::Phone,
            _ => return Err(Malformed::Value),
        };
        Ok(NodeTime {
            utc_s: u32::from_be_bytes(b[..4].try_into().expect("four bytes")),
            offset_min: u16_at(b, 4) as i16,
            source,
        })
    }
}

/// Recipient, write: the phone's recipient tag at this node, by which the
/// node picks the payloads that are its own (spec "Receiving"), the app's
/// link versions (spec "Versions"), and its person's name, which a paired
/// phone's record keeps (spec "Pairing").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recipient {
    /// The tag.
    pub tag: u8,
    /// The app's link version.
    pub version: u8,
    /// The oldest node link version the app serves.
    pub oldest: u8,
    /// The name: UTF-8, at most [`phones::NAME_MAX`] bytes; empty for a
    /// guest.
    pub name: phones::Name,
}

impl Recipient {
    /// Bytes before the name.
    const HEADER: usize = 3;
    /// Bytes in the longest value.
    pub const MAX_LEN: usize = Self::HEADER + phones::NAME_MAX;

    /// The value, into `b`; its length.
    pub fn encode(&self, b: &mut [u8; Self::MAX_LEN]) -> usize {
        let name = self.name.as_bytes();
        b[..Self::HEADER].copy_from_slice(&[self.tag, self.version, self.oldest]);
        b[Self::HEADER..Self::HEADER + name.len()].copy_from_slice(name);
        Self::HEADER + name.len()
    }

    /// Take a written value whole; a name that is not UTF-8 is not taken.
    pub fn decode(b: &[u8]) -> Result<Recipient, Malformed> {
        match b {
            [tag, version, oldest, name @ ..] => Ok(Recipient {
                tag: *tag,
                version: *version,
                oldest: *oldest,
                name: phones::Name::new(name)?,
            }),
            _ => Err(Malformed::Length),
        }
    }

    /// Whether the app and this node serve each other ([`compatible`]).
    pub fn compatible(&self) -> bool {
        compatible(self.version, self.oldest)
    }
}

/// Public, read and write: whether the node serves phones that have not
/// paired with it (spec "Public nodes").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Public(pub bool);

impl Public {
    /// Bytes in the value.
    pub const LEN: usize = 1;

    /// The value.
    pub fn encode(&self) -> [u8; Self::LEN] {
        [u8::from(self.0)]
    }

    /// Take a written value whole.
    pub fn decode(b: &[u8]) -> Result<Public, Malformed> {
        match b {
            [0] => Ok(Public(false)),
            [1] => Ok(Public(true)),
            [_] => Err(Malformed::Value),
            _ => Err(Malformed::Length),
        }
    }
}

/// Public, as a paired phone writes it: set public or private, or unpair
/// (spec "Public nodes").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublicWrite {
    /// Public or private.
    Set(Public),
    /// Forget the bond.
    Unpair,
}

impl PublicWrite {
    /// The byte of an unpairing.
    pub const UNPAIR: u8 = 2;

    /// The value.
    pub fn encode(&self) -> [u8; Public::LEN] {
        match self {
            PublicWrite::Set(p) => p.encode(),
            PublicWrite::Unpair => [Self::UNPAIR],
        }
    }

    /// Take a written value whole.
    pub fn decode(b: &[u8]) -> Result<PublicWrite, Malformed> {
        match b {
            [Self::UNPAIR] => Ok(PublicWrite::Unpair),
            _ => Public::decode(b).map(PublicWrite::Set),
        }
    }
}

/// Ask, write (spec "The service", "The neighbour map").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Ask this neighbour for its status (spec "Neighbour status"): its ID.
    Neighbour(NodeId),
    /// Ask who is in reach: the node bursts (spec "Heartbeat"). Empty.
    Scan,
}

impl Ask {
    /// The most bytes in the value.
    pub const MAX_LEN: usize = ID;

    /// The value.
    pub fn encode(&self) -> &[u8] {
        match self {
            Ask::Neighbour(id) => &id.0,
            Ask::Scan => &[],
        }
    }

    /// Take a written value whole.
    pub fn decode(b: &[u8]) -> Result<Ask, Malformed> {
        match b.len() {
            0 => Ok(Ask::Scan),
            ID => Ok(Ask::Neighbour(node_id(b))),
            _ => Err(Malformed::Length),
        }
    }
}

/// Ask, read and notify: the last answer the node was given, in the radio's
/// encoding; empty before the first since boot. A notification at the
/// default MTU carries all but the image the neighbour gathers and its
/// address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The neighbour that answered.
    pub from: NodeId,
    /// Whether it has an address: bit 0 of the flags as it sent them,
    /// read also where the address was cut off. A writer sets it with
    /// the address, which is what is encoded.
    pub addressed: bool,
    /// What it says of itself: its address only where it has one and the
    /// value carried it.
    pub status: bark_proto::status::Status,
}

impl Answer {
    /// Bytes in the value.
    pub const LEN: usize = ID + STATUS;

    /// The value.
    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        b[..ID].copy_from_slice(&self.from.0);
        let status: &mut [u8; STATUS] = (&mut b[ID..]).try_into().expect("STATUS bytes");
        bark_proto::wire::encode_status(&self.status, status);
        b
    }

    /// Read a value, `None` when empty, ignoring what a later version
    /// appends. One cut short of the gathered image, as a notification at
    /// the default MTU is, reads as gathering none and with no address,
    /// whether it has one told by `addressed`.
    pub fn decode(b: &[u8]) -> Result<Option<Answer>, Malformed> {
        let mut status = [0u8; STATUS];
        match b.len() {
            0 => Ok(None),
            n if n < ID + STATUS_UNGATHERED => Err(Malformed::Length),
            n => {
                let whole = n >= Self::LEN;
                let len = if whole { STATUS } else { STATUS_UNGATHERED };
                status[..len].copy_from_slice(&b[ID..ID + len]);
                let status = bark_proto::wire::decode_status(&status);
                Ok(Some(Answer {
                    from: node_id(b),
                    addressed: status.address.is_some(),
                    status: bark_proto::status::Status {
                        address: status.address.filter(|_| whole),
                        ..status
                    },
                }))
            }
        }
    }
}

/// Bytes of a status, as on the radio.
const STATUS: usize = bark_proto::wire::STATUS_LEN;

/// Bytes of a status before the image it gathers, which a notification at
/// the default MTU carries whole: the flags, battery, the three counts,
/// the GPS's signal and its age, and the version.
const STATUS_UNGATHERED: usize = 11;

// Every value fits one ATT PDU at the MTU the node offers; Status and
// Given back fit one at the default MTU, Ask's answer all but the
// gathered image and the address, and Notices its newest four.
const _: () = assert!(Send::MAX_LEN <= value_room(ATT_MTU));
const _: () = assert!(Message::MAX_LEN <= value_room(ATT_MTU));
const _: () = assert!(Status::LEN <= value_room(DEFAULT_ATT_MTU));
const _: () = assert!(GivenBack::LEN <= value_room(DEFAULT_ATT_MTU));
const _: () = assert!(Answer::LEN <= value_room(ATT_MTU));
const _: () = assert!(Notices::MAX_LEN <= value_room(ATT_MTU));
const _: () = assert!(value_room(DEFAULT_ATT_MTU) / Notice::LEN == 4);
const _: () = assert!(ID + STATUS_UNGATHERED <= value_room(DEFAULT_ATT_MTU));
const _: () = assert!(Send::MAX_LEN == 238);
const _: () = assert!(Notices::MAX == 48 && Notices::MAX_LEN == 240);
const _: () = assert!(neighbours::MAX_LEN <= value_room(ATT_MTU));
const _: () = assert!(update::Piece::MAX_LEN == value_room(ATT_MTU));
const _: () = assert!(update::Progress::LEN <= value_room(ATT_MTU));
const _: () = assert!(Recipient::MAX_LEN <= value_room(ATT_MTU));
const _: () = assert!(phones::PhonesWrite::MAX_LEN <= value_room(DEFAULT_ATT_MTU));

pub mod home;
pub mod neighbours;
pub mod phones;
pub mod turn;
pub mod update;

#[cfg(test)]
mod tests;
