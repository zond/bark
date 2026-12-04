//! The radio on this board (`bark_parts::radio`) as the node runs it:
//! its clock, its thermometer and its sync word.

use crate::clock::Clock;

/// The radio.
pub type Radio<'a> = bark_parts::radio::Radio<Thermometer<'a>, &'a Clock>;

/// The processor's die temperature, as the MPSL reads its sensor, which
/// it owns (`ble.rs`).
pub struct Thermometer<'a>(pub &'a nrf_mpsl::MultiprotocolServiceLayer<'static>);

impl bark_parts::radio::Thermometer for Thermometer<'_> {
    async fn quarters(&mut self) -> i32 {
        self.0.get_temperature().raw()
    }
}

/// The sync word: the nodes', or the bench build's own (`bench.rs`).
#[cfg(not(feature = "bench"))]
pub const SYNC_WORD: u16 = bark_parts::radio::SYNC_WORD;
#[cfg(feature = "bench")]
pub const SYNC_WORD: u16 = crate::bench::SYNC_WORD;
