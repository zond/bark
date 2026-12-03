//! The radio on this board (`bark_parts::radio`) as this build runs it:
//! its clock, its thermometer and its sync word.

use crate::clock::Clock;

/// The radio.
pub type Radio<'a> = bark_parts::radio::Radio<Thermometer<'a>, &'a Clock>;

/// The processor's die temperature sensor: the sensor itself, or the
/// MPSL's reading of it once the MPSL owns it (`ble.rs`).
pub enum Thermometer<'a> {
    /// The sensor.
    #[cfg(feature = "console")]
    Sensor(embassy_nrf::temp::Temp<'a>),
    /// The MPSL's reading.
    #[cfg(not(feature = "console"))]
    Mpsl(&'a nrf_mpsl::MultiprotocolServiceLayer<'static>),
}

impl bark_parts::radio::Thermometer for Thermometer<'_> {
    async fn quarters(&mut self) -> i32 {
        match self {
            #[cfg(feature = "console")]
            Thermometer::Sensor(t) => t.read().await.to_bits(),
            #[cfg(not(feature = "console"))]
            Thermometer::Mpsl(m) => m.get_temperature().raw(),
        }
    }
}

/// The sync word: the nodes', or the bench build's own (`bench.rs`).
#[cfg(not(feature = "bench"))]
pub const SYNC_WORD: u16 = bark_parts::radio::SYNC_WORD;
#[cfg(feature = "bench")]
pub const SYNC_WORD: u16 = crate::bench::SYNC_WORD;
