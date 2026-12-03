//! The radio on this board (`bark_parts::radio`) as the console runs it:
//! on its stopwatch, with the temperature sensor its own.

use crate::clock::Clock;

/// The radio.
pub type Radio<'a> = bark_parts::radio::Radio<Thermometer<'a>, &'a Clock>;

/// The processor's die temperature sensor.
pub struct Thermometer<'a>(pub embassy_nrf::temp::Temp<'a>);

impl bark_parts::radio::Thermometer for Thermometer<'_> {
    async fn quarters(&mut self) -> i32 {
        self.0.read().await.to_bits()
    }
}
