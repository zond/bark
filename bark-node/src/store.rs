//! What a node keeps across a reboot (node.md "Implementation notes"):
//! its core's part ([`bark_proto::Stored`]) and its battery's
//! ([`crate::battery::Kept`]), as one record.
//!
//! [`Stored::record`] is a fixed 32-byte record with a checksum: eight
//! words, the unit the nRF52840 writes, and a record cut short by a power
//! cut fails its checksum.

use crate::battery::Kept;
use bark_proto::ids::fnv1a;
use bark_proto::store::{Role, STILL_KEPT_H};
use bark_proto::{Anchor, Channel, NodeId, Position};

/// What a node keeps across a reboot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    /// The core's part, which it hands out when it changes
    /// ([`bark_proto::Action::Store`]).
    pub core: bark_proto::Stored,
    /// The battery's calibration and the drains learned.
    pub battery: Kept,
}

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
        r[AT_HOME] = self.core.home.index();
        let anchor = self.core.anchor.map_or(0, |_| FLAG_ANCHOR);
        let flag = |set: bool, bit: u8| if set { bit } else { 0 };
        r[AT_FLAGS] = anchor
            | flag(self.core.carried, FLAG_CARRIED)
            | flag(self.core.map_point, FLAG_MAP_POINT)
            | match self.core.role {
                Role::Relay => FLAG_RELAY,
                Role::Sleepy { by_battery } => flag(by_battery, FLAG_BY_BATTERY),
            }
            | flag(self.battery.scale.is_some(), FLAG_SCALE)
            | flag(self.battery.drain.is_some(), FLAG_DRAIN);
        if let Some(scale) = self.battery.scale {
            r[AT_SCALE..AT_SCALE + 2].copy_from_slice(&scale.to_be_bytes());
        }
        if let Some(drain) = self.battery.drain {
            r[AT_DRAIN..AT_DRAIN + 2].copy_from_slice(&drain.map(|k| k as u8));
        }
        // Zero, as an older record leaves it, is no still time.
        r[AT_STILL] = self.core.still_hours.min(STILL_KEPT_H);
        r[AT_PLACE..AT_ANCHOR_ID].copy_from_slice(&self.core.place.encode());
        if let Some(a) = self.core.anchor {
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
        let core = bark_proto::Stored {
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
            still_hours: r[AT_STILL].min(STILL_KEPT_H),
        };
        let battery = Kept {
            scale: (flags & FLAG_SCALE != 0)
                .then(|| u16::from_be_bytes([r[AT_SCALE], r[AT_SCALE + 1]])),
            drain: (flags & FLAG_DRAIN != 0).then(|| [r[AT_DRAIN] as i8, r[AT_DRAIN + 1] as i8]),
        };
        Some(Stored { core, battery })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored() -> Stored {
        Stored {
            core: bark_proto::Stored {
                home: Channel::new(7).unwrap(),
                place: Position::from_degrees(50.45, 30.52),
                carried: true,
                map_point: false,
                anchor: Some(Anchor {
                    id: NodeId([1, 2, 3, 4, 5, 6]),
                    position: Position::from_degrees(50.46, 30.51),
                }),
                role: Role::Sleepy { by_battery: false },
                still_hours: 0,
            },
            battery: Kept::default(),
        }
    }

    #[test]
    fn a_record_round_trips() {
        let s = stored();
        assert_eq!(Stored::from_record(&s.record()), Some(s));
        let pinned = Stored {
            core: bark_proto::Stored {
                carried: false,
                map_point: true,
                ..s.core
            },
            ..s
        };
        assert_eq!(Stored::from_record(&pinned.record()), Some(pinned));
        let bare = Stored {
            core: bark_proto::Stored {
                anchor: None,
                carried: false,
                role: Role::Relay,
                still_hours: STILL_KEPT_H,
                ..s.core
            },
            battery: Kept {
                scale: Some(32_100),
                drain: Some([-3, 127]),
            },
        };
        assert_eq!(Stored::from_record(&bare.record()), Some(bare));
        let by_battery = Stored {
            core: bark_proto::Stored {
                anchor: None,
                carried: false,
                role: Role::Sleepy { by_battery: true },
                ..s.core
            },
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
