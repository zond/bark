//! The watchdog's timeout and its feeding (`bark-fw/README.md`, "Hangs and
//! faults"; `parts/src/update.rs`, `watchdog`).

/// The watchdog's clock, the 32.768 kHz low-frequency clock (nRF52840
/// Product Specification, WDT).
pub const HZ: u32 = 32_768;

/// The CRV that times out after `seconds`: the timeout is (CRV + 1) /
/// 32 768 s (Product Specification, WDT).
pub const fn crv(seconds: u32) -> u32 {
    seconds * HZ - 1
}

/// µs between two feeds of a watchdog whose CRV is `crv`: half its
/// timeout, so that a feed a whole period late still comes in time.
pub const fn feed_every_us(crv: u32) -> u64 {
    (crv as u64 + 1) * 1_000_000 / HZ as u64 / 2
}

/// Whether a watchdog fed every [`feed_every_us`] still holds when the
/// feeding task waits `block_us` beyond its period for the processor.
pub const fn holds(crv: u32, block_us: u64) -> bool {
    feed_every_us(crv) + block_us < (crv as u64 + 1) * 1_000_000 / HZ as u64
}

/// When the firmware starts to feed the watchdog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    /// At once: this boot started it, so no image is on trial.
    AtOnce,
    /// Once the image is kept: it was running at boot, the loader's for a
    /// trial or one from before a soft reset, which runs on through it.
    OnceKept,
}

/// When to feed a watchdog this boot found `running` or started itself.
pub const fn feed(running: bool) -> Feed {
    match running {
        true => Feed::OnceKept,
        false => Feed::AtOnce,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trials_timeout_is_fed_every_five_minutes() {
        let crv = crv(bark_image::TRIAL_SECONDS);
        assert_eq!(crv, 600 * 32_768 - 1);
        assert_eq!(feed_every_us(crv), 300_000_000);
    }

    #[test]
    fn a_block_beyond_half_the_timeout_does_not_hold() {
        let crv = crv(bark_image::TRIAL_SECONDS);
        assert!(holds(crv, 299_999_999));
        assert!(!holds(crv, 300_000_000));
    }

    #[test]
    fn a_running_watchdog_waits_for_the_image_to_be_kept() {
        assert_eq!(feed(true), Feed::OnceKept);
        assert_eq!(feed(false), Feed::AtOnce);
    }
}
