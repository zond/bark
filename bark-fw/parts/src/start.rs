//! What every program on the board starts with: the chip's configuration
//! and the first lines of its log.

use bark_fw_logic::reset::{Cause, Fault};
use bark_image::lfclk;
use embassy_nrf::config::{Config, HfclkSource, LfclkSource};

/// Heartbeat airtime as the core computes it (the heartbeat frame, minimum SF5
/// preamble). A compile-time call into `bark-proto` for the target.
const HEARTBEAT_AIRTIME_US: u64 = bark_proto::radio::time_on_air(
    bark_proto::wire::HEARTBEAT_LEN as u8,
    bark_proto::radio::MIN_PREAMBLE_SYMBOLS,
)
.as_micros();

/// Turn the instruction cache on. Off from reset, it cuts the longest
/// polls by a fifth, which the 250 µs bound needs (README, "Work beside
/// the radio"). Flash writes need nothing more: write and erase modes
/// invalidate it and keep it invalidated (nRF52840 Product Specification,
/// NVMC, CONFIG and ICACHECNF).
pub fn cache() {
    embassy_nrf::pac::NVMC
        .icachecnf()
        .write(|w| w.set_cacheen(true));
}

/// The chip's configuration, with the 32 MHz clock on `hfclk`.
pub fn chip_config(hfclk: HfclkSource) -> Config {
    let mut config = Config::default();
    // Not the default, `Allowed`, which on build code F writes
    // UICR.APPROTECT and opens the port at every boot: the firmware leaves
    // the port as the board came (`crate::protect`).
    config.debug = embassy_nrf::config::Debug::NotConfigured;
    config.hfclk_source = hfclk;
    // The 32.768 kHz clock starts on the internal RC oscillator, which
    // assumes nothing about a fitted crystal; the node then tries the
    // crystal, and the console keeps the RC oscillator. But a watchdog the
    // loader started holds the clock running until a reset, and init
    // writes LFCLKSRC and starts the clock even while it runs, which moves
    // a held clock to the source written (`bark_image::lfclk`); given the
    // source the clock runs from, it changes nothing.
    config.lfclk_source = match lfclk::held() {
        Some(lfclk::Source::Crystal) => LfclkSource::ExternalXtal,
        Some(lfclk::Source::Rc) | None => LfclkSource::InternalRC,
    };
    config
}

/// The banner and the read-out protection, which it returns. `image` says
/// which program this is, `serial` is the ID in hex.
pub fn banner(image: &str, serial: &str) -> crate::protect::State {
    log::info!(
        "bark-fw {} on LILYGO T-Echo, {} image version {}, id={}",
        env!("CARGO_PKG_VERSION"),
        image,
        crate::update::BARK_IMAGE_VERSION,
        serial
    );
    log::info!(
        "bark-proto: {} channels from {} Hz, spacing {} Hz, SF{}, symbol {} us, heartbeat {} us",
        bark_proto::radio::CHANNELS,
        bark_proto::radio::CHANNEL_0_HZ,
        bark_proto::radio::CHANNEL_SPACING_HZ,
        bark_proto::radio::SPREADING_FACTOR,
        bark_proto::radio::SYMBOL_TIME.as_micros(),
        HEARTBEAT_AIRTIME_US,
    );
    let protection = crate::protect::read();
    log::info!("{}", protection);
    protection
}

/// The last reset's causes, and the previous boot's panic or fault.
pub fn causes(reset: Cause, previous_panic: Option<&str>, previous_fault: Option<Fault>) {
    log::info!("reset: {}", reset);
    if let Some(msg) = previous_panic {
        log::error!("previous boot panicked: {}", msg);
    }
    if let Some(fault) = previous_fault {
        log::error!("previous boot faulted: {}", fault);
    }
}
