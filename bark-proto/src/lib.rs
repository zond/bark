//! Sans-IO protocol core for the bark mesh.
//!
//! The core is a state machine. A driver (firmware or simulator) feeds it
//! [`Event`]s stamped with the current [`Instant`] and collects the
//! [`Action`]s it emits. The core never blocks, never sleeps, never allocates
//! and never touches a radio; everything it needs from the world arrives as
//! an event. `docs/core-interface.md` is the contract a driver must honour.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "std")]
extern crate std;

pub mod event;
pub mod geo;
pub mod gps;
pub mod ids;
pub mod node;
pub mod position;
pub mod radio;
pub mod sniff;
pub mod status;
pub mod store;
pub mod tables;
pub mod time;
pub mod update;
pub mod wire;

pub use event::{
    Action, AppCommand, AppEvent, Delivery, DropReason, Event, Frame, NoScan, Platform, Reboot,
    Refused, SkipCause, SlotPiece, Trace, UpdateStore, Why, MAX_FRAME,
};
pub use ids::{MsgId, NodeId, WireId};
pub use node::{
    remembered_within, Anchor, Away, Config, Core, Forced, Held, HeldAt, Kept, KeptSlot, Load,
    NeighbourCounts, Node, NodeFacts, Numbers, Switches, SLOTS_ALLOWANCE,
};
pub use position::{Position, ShortName};
pub use radio::{Channel, CHANNELS};
pub use store::Stored;
pub use time::{Duration, Instant};
pub use wire::NoticeKind;
