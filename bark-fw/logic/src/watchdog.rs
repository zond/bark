//! The watchdog's timeout and its feeding (`bark-fw/README.md`, "Hangs and
//! faults"; `parts/src/update.rs`, `watchdog`).
//!
//! The node feeds it after each step of its loop, so that it resets a
//! node whose loop has stopped, not only one whose executor has; the
//! console, which runs no such loop, feeds it from a task of its own
//! ([`feed_every_us`]).

use bark_image::ext_flash::{
    program_us, read_us, CHUNK, ERASE_MAX_US, FINISH_US, PROGRAM_MAX_US, SECTOR,
};
use bark_image::layout::external::{CARRY, TABLES};

/// The watchdog's clock, the 32.768 kHz low-frequency clock (nRF52840
/// Product Specification, WDT).
pub const HZ: u32 = 32_768;

/// The CRV that times out after `seconds`: the timeout is (CRV + 1) /
/// 32 768 s (Product Specification, WDT).
pub const fn crv(seconds: u32) -> u32 {
    seconds * HZ - 1
}

/// The timeout of a watchdog whose CRV is `crv`, µs.
pub const fn timeout_us(crv: u32) -> u64 {
    (crv as u64 + 1) * 1_000_000 / HZ as u64
}

/// Whether feeds at most `gap_us` apart hold a watchdog whose CRV is
/// `crv` with room to spare: within half its timeout, so that one gap as
/// long again still comes in time.
pub const fn fed_in_time(crv: u32, gap_us: u64) -> bool {
    2 * gap_us <= timeout_us(crv)
}

/// µs between two feeds from a task of a watchdog whose CRV is `crv`:
/// half its timeout, so that a feed a whole period late still comes in
/// time.
pub const fn feed_every_us(crv: u32) -> u64 {
    timeout_us(crv) / 2
}

/// Whether a watchdog fed every [`feed_every_us`] still holds when the
/// feeding task waits `block_us` beyond its period for the processor.
pub const fn holds(crv: u32, block_us: u64) -> bool {
    feed_every_us(crv) + block_us < timeout_us(crv)
}

/// The longest the external flash takes to erase `sectors` and program
/// `bytes` in chunks, each waited out to its maximum: tSE and tPP max
/// (ZD25WQ16B datasheet, Table 4-3), and on the bus each erase's check
/// and each chunk's program and its read back.
pub const fn written_us(bytes: u32, sectors: u32) -> u64 {
    let chunks = bytes.div_ceil(CHUNK as u32) as u64;
    sectors as u64 * (ERASE_MAX_US + FINISH_US) as u64
        + chunks * (PROGRAM_MAX_US + program_us(CHUNK) + read_us(CHUNK)) as u64
}

/// The longest the node's reboot into a new image takes, its loop's last
/// stretch (`node/mod.rs`, `reboot_into`): what the core holds written to its
/// region, the phones' links ended within `supervision_us`, and the
/// tables written to theirs, each at the flash's maximum times. The
/// tables' wait for a running search of the clock chip ends at most
/// [`SEARCH_US`](crate::clock_chip::SEARCH_US) after the taking, which
/// the links' ending before it may outlast alone, so it adds nothing.
/// The core's close before it, up to 498.5 ms, runs in the loop's steps,
/// each followed by a feed.
pub const fn reboot_us(supervision_us: u64) -> u64 {
    let carried = (bark_node::carry::HELD_MAX * bark_node::carry::SLOT_LEN) as u32;
    let tables = bark_node::tables::MAX_LEN as u32;
    written_us(carried, CARRY.len / SECTOR)
        + supervision_us
        + written_us(tables, TABLES.len / SECTOR)
}

/// The longest gap between two feeds from the node's loop: the driver's
/// longest wait for something to do, `wait_us`, and the reboot after it
/// ([`reboot_us`]). The rest of a step and of the loop's work around it
/// is milliseconds (README, "Hangs and faults").
pub const fn loop_gap_us(wait_us: u64, supervision_us: u64) -> u64 {
    wait_us + reboot_us(supervision_us)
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
    fn the_trials_timeout_is_fed_every_five_minutes_by_a_task() {
        let crv = crv(bark_image::TRIAL_SECONDS);
        assert_eq!(crv, 600 * 32_768 - 1);
        assert_eq!(timeout_us(crv), 600_000_000);
        assert_eq!(feed_every_us(crv), 300_000_000);
    }

    #[test]
    fn a_block_beyond_half_the_timeout_does_not_hold() {
        let crv = crv(bark_image::TRIAL_SECONDS);
        assert!(holds(crv, 299_999_999));
        assert!(!holds(crv, 300_000_000));
    }

    #[test]
    fn a_gap_up_to_half_the_timeout_is_in_time() {
        let crv = crv(bark_image::TRIAL_SECONDS);
        assert!(fed_in_time(crv, 300_000_000));
        assert!(!fed_in_time(crv, 300_000_001));
    }

    #[test]
    fn the_reboots_writes_at_the_flash_maxima() {
        // 167 slots of 256 bytes, 2 672 chunks of 3.403 ms, and 11 erases
        // of 12.059 ms: 9.23 s.
        assert_eq!(
            written_us(167 * 256, 11),
            11 * (12_000 + 59) + 2_672 * (3_000 + 184 + 219)
        );
        assert_eq!(bark_node::carry::HELD_MAX, 167);
        // The phones' 32 s dominate; some 46 s in all.
        let reboot = reboot_us(32_000_000);
        assert!(reboot > 40_000_000 && reboot < 50_000_000, "{reboot}");
    }

    #[test]
    fn a_minutes_wait_and_the_reboot_feed_the_trials_watchdog_in_time() {
        let crv = crv(bark_image::TRIAL_SECONDS);
        let gap = loop_gap_us(60_000_000, 32_000_000);
        assert!(fed_in_time(crv, gap));
        // With room for a wait of more than four minutes.
        assert!(fed_in_time(crv, loop_gap_us(240_000_000, 32_000_000)));
    }

    #[test]
    fn a_running_watchdog_waits_for_the_image_to_be_kept() {
        assert_eq!(feed(true), Feed::OnceKept);
        assert_eq!(feed(false), Feed::AtOnce);
    }
}
