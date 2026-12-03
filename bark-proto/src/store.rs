//! What a node keeps across a reboot (node.md "Implementation notes").
//!
//! The core emits [`crate::Action::Store`] when it changes, and the driver
//! hands the last one back in [`crate::NodeFacts::stored`]. Only slow-changing
//! state is kept, so writes are rare; time is not, as the board has no
//! clock that runs while it is off.
//!
//! [`Stored::record`] is a fixed 32-byte record with a checksum: eight
//! words, the unit the nRF52840 writes, and a record cut short by a power
//! cut fails its checksum.

use crate::ids::{fnv1a, NodeId};
use crate::node::Anchor;
use crate::position::Position;
use crate::radio::Channel;

/// The state a node keeps across a reboot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    /// Its home channel; a sleepy node's is its anchor's.
    pub home: Channel,
    /// The place it stands while fixed (spec "Position"); while carried,
    /// where it stood when last fixed, as a moving place is not kept.
    pub place: Position,
    /// Whether it is carried.
    pub carried: bool,
    /// Whether `place` is a map point a person set in the app, not a fix.
    pub map_point: bool,
    /// A sleepy node's anchor, whose home channel is `home`.
    pub anchor: Option<Anchor>,
    /// Its role.
    pub role: Role,
    /// Its battery readings' scale from its last calibration, in 2^-15
    /// (`relay/battery.rs`).
    pub battery_scale: Option<u16>,
    /// The drains it learned on battery, a relay's and a sleepy node's,
    /// each as steps from its seed (`drain.rs`).
    pub drain: Option<[i8; 2]>,
    /// The whole hours it has stood still as a relay, up to
    /// [`STILL_KEPT_H`], after which its GPS does the same (`relay/gps.rs`).
    pub still_hours: u8,
}

/// The role a node keeps (spec "Sleepy nodes").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A relay: a fixed one that boots on battery relays on
    /// (`relay/power.rs`).
    Relay,
    /// Sleepy.
    Sleepy {
        /// Its battery turned it sleepy: it boots with its battery low,
        /// and relays again once that reads high (`relay/battery.rs`).
        by_battery: bool,
    },
}

/// The most still hours kept: past two days a still relay's GPS changes
/// no more (node.md "A relay's GPS").
pub const STILL_KEPT_H: u8 = 48;

/// Bytes in a [`Stored::record`].
pub const RECORD_LEN: usize = 32;

/// The layout's version: a record of another is not taken. A field added
/// in bytes older records leave zero, behind its own flag or with zero
/// for none, keeps it.
const VERSION: u8 = 1;

const FLAG_CARRIED: u8 = 0x1;
const FLAG_ANCHOR: u8 = 0x2;
const FLAG_MAP_POINT: u8 = 0x4;
const FLAG_RELAY: u8 = 0x8;
const FLAG_SCALE: u8 = 0x10;
const FLAG_DRAIN: u8 = 0x20;
const FLAG_BY_BATTERY: u8 = 0x40;

// Offsets in the record.
const AT_VERSION: usize = 0;
const AT_HOME: usize = 1;
const AT_FLAGS: usize = 2;
const AT_PLACE: usize = 3;
const AT_ANCHOR_ID: usize = AT_PLACE + Position::WIRE_LEN;
const AT_ANCHOR_POS: usize = AT_ANCHOR_ID + NodeId::LEN;
const AT_SCALE: usize = AT_ANCHOR_POS + Position::WIRE_LEN;
const AT_DRAIN: usize = AT_SCALE + 2;
const AT_STILL: usize = AT_DRAIN + 2;
const AT_CHECK: usize = RECORD_LEN - 4;
const _: () = assert!(AT_STILL < AT_CHECK);

impl Stored {
    /// The fixed-size record, its last four bytes a checksum of the rest.
    pub fn record(&self) -> [u8; RECORD_LEN] {
        let mut r = [0u8; RECORD_LEN];
        r[AT_VERSION] = VERSION;
        r[AT_HOME] = self.home.index();
        let anchor = self.anchor.map_or(0, |_| FLAG_ANCHOR);
        let flag = |set: bool, bit: u8| if set { bit } else { 0 };
        r[AT_FLAGS] = anchor
            | flag(self.carried, FLAG_CARRIED)
            | flag(self.map_point, FLAG_MAP_POINT)
            | match self.role {
                Role::Relay => FLAG_RELAY,
                Role::Sleepy { by_battery } => flag(by_battery, FLAG_BY_BATTERY),
            }
            | flag(self.battery_scale.is_some(), FLAG_SCALE)
            | flag(self.drain.is_some(), FLAG_DRAIN);
        if let Some(scale) = self.battery_scale {
            r[AT_SCALE..AT_SCALE + 2].copy_from_slice(&scale.to_be_bytes());
        }
        if let Some(drain) = self.drain {
            r[AT_DRAIN..AT_DRAIN + 2].copy_from_slice(&drain.map(|k| k as u8));
        }
        // Zero, as an older record leaves it, is no still time.
        r[AT_STILL] = self.still_hours.min(STILL_KEPT_H);
        r[AT_PLACE..AT_ANCHOR_ID].copy_from_slice(&self.place.encode());
        if let Some(a) = self.anchor {
            r[AT_ANCHOR_ID..AT_ANCHOR_POS].copy_from_slice(&a.id.0);
            r[AT_ANCHOR_POS..AT_ANCHOR_POS + Position::WIRE_LEN]
                .copy_from_slice(&a.position.encode());
        }
        let check = fnv1a(&[&r[..AT_CHECK]]);
        r[AT_CHECK..].copy_from_slice(&check.to_be_bytes());
        r
    }

    /// The state in `r`, if it is a whole record of this layout.
    pub fn from_record(r: &[u8; RECORD_LEN]) -> Option<Stored> {
        let check = u32::from_be_bytes([
            r[AT_CHECK],
            r[AT_CHECK + 1],
            r[AT_CHECK + 2],
            r[AT_CHECK + 3],
        ]);
        if r[AT_VERSION] != VERSION || fnv1a(&[&r[..AT_CHECK]]) != check {
            return None;
        }
        let pos = |at: usize| {
            let mut b = [0u8; Position::WIRE_LEN];
            b.copy_from_slice(&r[at..at + Position::WIRE_LEN]);
            Position::decode(&b)
        };
        let flags = r[AT_FLAGS];
        let anchor = (flags & FLAG_ANCHOR != 0).then(|| {
            let mut id = [0u8; NodeId::LEN];
            id.copy_from_slice(&r[AT_ANCHOR_ID..AT_ANCHOR_POS]);
            Anchor {
                id: NodeId(id),
                position: pos(AT_ANCHOR_POS),
            }
        });
        Some(Stored {
            home: Channel::new(r[AT_HOME])?,
            place: pos(AT_PLACE),
            carried: flags & FLAG_CARRIED != 0,
            map_point: flags & FLAG_MAP_POINT != 0,
            anchor,
            role: match flags & FLAG_RELAY != 0 {
                true => Role::Relay,
                false => Role::Sleepy {
                    by_battery: flags & FLAG_BY_BATTERY != 0,
                },
            },
            battery_scale: (flags & FLAG_SCALE != 0)
                .then(|| u16::from_be_bytes([r[AT_SCALE], r[AT_SCALE + 1]])),
            drain: (flags & FLAG_DRAIN != 0).then(|| [r[AT_DRAIN] as i8, r[AT_DRAIN + 1] as i8]),
            still_hours: r[AT_STILL].min(STILL_KEPT_H),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored() -> Stored {
        Stored {
            home: Channel::new(7).unwrap(),
            place: Position::from_degrees(50.45, 30.52),
            carried: true,
            map_point: false,
            anchor: Some(Anchor {
                id: NodeId([1, 2, 3, 4, 5, 6]),
                position: Position::from_degrees(50.46, 30.51),
            }),
            role: Role::Sleepy { by_battery: false },
            battery_scale: None,
            drain: None,
            still_hours: 0,
        }
    }

    #[test]
    fn a_record_round_trips() {
        let s = stored();
        assert_eq!(Stored::from_record(&s.record()), Some(s));
        let pinned = Stored {
            carried: false,
            map_point: true,
            ..s
        };
        assert_eq!(Stored::from_record(&pinned.record()), Some(pinned));
        let bare = Stored {
            anchor: None,
            carried: false,
            role: Role::Relay,
            battery_scale: Some(32_100),
            drain: Some([-3, 127]),
            still_hours: STILL_KEPT_H,
            ..s
        };
        assert_eq!(Stored::from_record(&bare.record()), Some(bare));
        let by_battery = Stored {
            anchor: None,
            carried: false,
            role: Role::Sleepy { by_battery: true },
            ..s
        };
        assert_eq!(Stored::from_record(&by_battery.record()), Some(by_battery));
    }

    /// Erased flash, a record cut short and one of another layout are
    /// not taken.
    #[test]
    fn a_damaged_record_is_not_taken() {
        assert_eq!(Stored::from_record(&[0xff; RECORD_LEN]), None);
        let r = stored().record();
        for cut in [8, 16, 24] {
            let mut partial = [0xff; RECORD_LEN];
            partial[..cut].copy_from_slice(&r[..cut]);
            assert_eq!(Stored::from_record(&partial), None, "cut at {cut}");
        }
        let mut other = r;
        other[AT_VERSION] = VERSION + 1;
        assert_eq!(Stored::from_record(&other), None);
    }
}
