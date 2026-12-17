//! What every program on the board starts with: the chip's configuration
//! and the first lines of its log.

use bark_fw_logic::reset::Fault;
use bark_image::lfclk;
use embassy_nrf::config::{Config, HfclkSource, LfclkSource};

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
    // assumes nothing about a fitted crystal; the node and the console
    // then try the crystal. But a watchdog the loader started holds the
    // clock running until a reset, and init writes LFCLKSRC and starts
    // the clock even while it runs, which moves a held clock to the
    // source written (`bark_image::lfclk`); given the source the clock
    // runs from, it changes nothing.
    config.lfclk_source = match lfclk::held() {
        Some(lfclk::Source::Crystal) => LfclkSource::ExternalXtal,
        Some(lfclk::Source::Rc) | None => LfclkSource::InternalRC,
    };
    config
}

/// The banner; returns the read-out protection, which the node's `boot:`
/// line gives (`bark-fw/src/boot.rs`). `image` says which program this
/// is, `serial` is the ID in hex.
pub fn banner(image: &str, serial: &str) -> crate::protect::State {
    log::info!(
        "bark-fw {} on LILYGO T-Echo, {} image version {}, id={}",
        env!("CARGO_PKG_VERSION"),
        image,
        crate::update::BARK_IMAGE_VERSION,
        serial
    );
    crate::protect::read()
}

/// The previous boot's fault, a panic among them.
pub fn fault(previous_fault: Option<Fault>) {
    if let Some(fault) = previous_fault {
        log::error!("previous boot faulted: {}", fault);
    }
}
