//! What a node keeps across a reboot (node.md "Implementation notes").
//!
//! The core emits [`crate::Action::Store`] when it changes, and the driver
//! hands the last one back in [`crate::NodeFacts::stored`]. Only slow-changing
//! state is kept, so writes are rare; time is not, as the board has no
//! clock that runs while it is off.
//!
//! The driver writes it with what it keeps beside the core
//! (`bark_node::store`).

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
        /// and relays again once that reads high (`relay/power.rs`).
        by_battery: bool,
    },
}

/// The most still hours kept: past two days a still relay's GPS changes
/// no more (node.md "A relay's GPS").
pub const STILL_KEPT_H: u8 = 48;
