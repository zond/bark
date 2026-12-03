//! What one node does above the protocol core (`bark-proto`), the same on
//! a board and in the simulator: who sent each message it hands the core,
//! when it reboots into an image it gathered, and what the core holds,
//! kept across that reboot (`docs/node-crate-2026-12-03.md`).

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod app;
pub mod battery;
pub mod carry;
pub mod drain;
pub mod install;
pub mod sender;
pub mod store;
pub mod tables;

#[cfg(test)]
extern crate std;
