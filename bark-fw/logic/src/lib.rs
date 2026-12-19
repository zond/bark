//! The firmware's decisions, each a function of a plain value, so that
//! they are tested on the host: the firmware itself builds only for the
//! board (`bark-fw/README.md`, "Tasks and the stack").
//!
//! ```text
//! cd bark-fw && cargo test -p bark-fw-logic --target x86_64-unknown-linux-gnu
//! ```

#![cfg_attr(not(test), no_std)]

pub mod abandoned;
pub mod ahead;
pub mod ask;
pub mod bench;
pub mod clock_chip;
pub mod given_back;
pub mod guest_bits;
pub mod kept;
pub mod lfclk;
pub mod line;
pub mod link;
pub mod mesh;
pub mod notices;
pub mod reset;
pub mod store;
pub mod watchdog;
pub mod widen;
