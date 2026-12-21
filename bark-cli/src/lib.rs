//! A phone for a bark node on the command line: what the app does over
//! the phone link (spec "Phone link"), from a Linux computer's Bluetooth.
//! The transport is a trait ([`link`]); the tool's steps above it,
//! setting a link up ([`connect`]) and using it ([`phone`]), are tested
//! against a fake node.

#![forbid(unsafe_code)]

pub mod bluez;
pub mod connect;
#[cfg(test)]
mod fake;
pub mod link;
pub mod messages;
pub mod person;
pub mod phone;
pub mod show;
pub mod state;
pub mod update;
