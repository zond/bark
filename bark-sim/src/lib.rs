//! Discrete-event simulator for the bark mesh.
//!
//! The simulator drives the real protocol core (`bark_proto::Node`)
//! through the contract in `docs/core-interface.md`, with
//! a radio model built from SX1262 datasheet numbers (`phy`), a sparse
//! time-varying link table (`links`), and per-reason accounting of every
//! packet a node could have heard (`metrics`). `docs/simulator-design.md` is
//! the specification.

#![forbid(unsafe_code)]

mod addressed;
mod anchors;
mod app;
mod battery;
pub mod boots;
mod carried;
pub mod checks;
mod clock;
mod contacts;
mod counts;
pub mod geo;
mod gps;
mod handovers;
mod holders;
pub mod homes;
mod ids;
pub mod install;
pub mod links;
pub mod margin;
pub mod metrics;
mod noise;
pub mod notices;
pub mod phy;
mod power;
mod queue;
mod radio;
mod report;
#[cfg(test)]
mod review2;
pub mod rng;
pub mod scenario;
pub mod script;
pub mod sim;
pub mod siting;
pub mod skips;
mod sleepy_data;
pub mod summary;
mod tables;
#[cfg(test)]
mod testing;
pub mod texts;
mod trace;
mod traffic;
mod update;
mod walk;

pub use scenario::Scenario;
pub use sim::Sim;
