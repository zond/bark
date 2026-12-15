//! How long the loader's swap of a staged image keeps a node off the air:
//! the simulator's swap, and the longest time a node back from it tells
//! its core it was away (spec "Updates over the mesh", the install).

use super::cut::{INTERNAL_ERASE_US, INTERNAL_WORD_US};
use crate::ext_flash::{ERASE_MAX_US, ERASE_TYP_US, PROGRAM_MAX_US, PROGRAM_PAGE, PROGRAM_TYP_US};
use crate::layout::{ACTIVE, PAGE};

/// The external flash's bus as measured on two boards: 256 KiB read in
/// 2 088 ms, about 1 Mbit/s from the software bus (roadmap, Phase 2, "The
/// external flash's bus").
const BUS_BYTES: u64 = 256 * 1024;
/// See [`BUS_BYTES`].
const BUS_US: u64 = 2_088_000;

/// µs to move `bytes` over the external flash's bus, rounded up.
pub const fn bus_us(bytes: u64) -> u64 {
    (bytes * BUS_US).div_ceil(BUS_BYTES)
}

/// One page of the swap, 255.7 ms: an internal erase and a page of word
/// writes (nRF52840 Product Specification, NVMC), an external erase and
/// the page programs of a sector (ZD25WQ16B datasheet, Table 4-3,
/// typical), and over the bus a page each way and the page written to
/// the external flash read back (`ext_flash`).
pub const PAGE_US: u64 = INTERNAL_ERASE_US as u64
    + (PAGE / 4 * INTERNAL_WORD_US) as u64
    + ERASE_TYP_US as u64
    + (PAGE / PROGRAM_PAGE * PROGRAM_TYP_US) as u64
    + bus_us(3 * PAGE as u64);

/// The longest the loader waits for the 32.768 kHz clock to start
/// (`lfclk::START_MS`).
pub const CLOCK_START_US: u64 = 1_000_000;

#[cfg(feature = "lfclk")]
const _: () = assert!(CLOCK_START_US == crate::lfclk::START_MS as u64 * 1000);

/// The swap of an image of `length` bytes, µs: every page of the slot,
/// which embassy-boot swaps whole whatever the length, the image's bytes
/// read over the bus for its hash, and the clock's start. 59.0 s to 66.4 s;
/// the bench measured 55 s where these figures gave 59.0 s, before the
/// loader read back what it writes to the external flash (roadmap, Phase
/// 2, "A swap").
pub const fn swap_us(length: u32) -> u64 {
    (ACTIVE.len / PAGE) as u64 * PAGE_US + bus_us(length as u64) + CLOCK_START_US
}

/// What one page of the swap adds at the external flash's maxima, 29.2 ms:
/// the erase and the page programs of a sector (ZD25WQ16B datasheet,
/// Table 4-3, maximum against typical).
const PAGE_MAX_MORE_US: u64 = (ERASE_MAX_US - ERASE_TYP_US) as u64
    + (PAGE / PROGRAM_PAGE * (PROGRAM_MAX_US - PROGRAM_TYP_US)) as u64;

/// [`swap_us`] with every external flash time at its maximum, 65.7 s to
/// 73.1 s, rounded up.
pub const fn swap_max_us(length: u32) -> u64 {
    swap_us(length) + (ACTIVE.len / PAGE) as u64 * PAGE_MAX_MORE_US
}

/// The longest the board's bootloader takes from a reset to the loader,
/// µs: its wait for a second press of the reset button, half a second
/// (`docs/bench-2026-10-30.md`), and its start, taken at as much again
/// until the bench measures it.
pub const BOOTLOADER_MAX_US: u64 = 1_000_000;

/// The longest time from the reset to the image's clock, µs: with a swap
/// of an image of `length` bytes, or with none, the board's bootloader
/// and the clock's start alone.
pub const fn reset_to_clock_max_us(swapped: Option<u32>) -> u64 {
    BOOTLOADER_MAX_US
        + match swapped {
            Some(length) => swap_max_us(length),
            None => CLOCK_START_US,
        }
}

/// The longest time from taking what a reboot into a new image keeps to
/// the reset that began the boot, µs: the mark the node left; or without
/// it, as when the watchdog or a fault reset the node after it wrote its
/// tables, `written_us` and the watchdog's period, which ends any wait
/// (`crate::TRIAL_SECONDS`); and as the new image may have taken the
/// mark, never confirmed and been swapped back, a swap at the slot's
/// longest and the trial's period, which the watchdog ends too.
pub const fn to_reset_max_us(mark: Option<u32>, written_us: u32) -> u64 {
    match mark {
        Some(us) => us as u64,
        None => {
            written_us as u64
                + 2 * crate::TRIAL_SECONDS as u64 * 1_000_000
                + reset_to_clock_max_us(Some(ACTIVE.len))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swap_from_the_loaders_figures() {
        assert_eq!(PAGE_US, 85_000 + 41_984 + 10_000 + 20_800 + 97_875);
        assert_eq!(swap_us(0) / 100_000, 590);
        assert_eq!(swap_us(ACTIVE.len) / 100_000, 664);
    }

    #[test]
    fn the_longest_swap_at_the_flash_maxima() {
        assert_eq!(PAGE_MAX_MORE_US, 2_000 + 16 * 1_700);
        assert_eq!(swap_max_us(0) / 100_000, 656);
        assert_eq!(swap_max_us(ACTIVE.len) / 100_000, 730);
    }

    /// The bounds the spec states, rounded up to a tenth of a second: a
    /// swap at the slot's longest with the bootloader, 74.1 s; without the
    /// mark, two of them and two watchdog periods, 1 348.2 s (spec "Updates
    /// over the mesh", the install).
    #[test]
    fn the_specs_bounds() {
        let tenths = |us: u64| us.div_ceil(100_000);
        assert_eq!(tenths(swap_max_us(0)), 657);
        assert_eq!(tenths(swap_max_us(ACTIVE.len)), 731);
        let swap = reset_to_clock_max_us(Some(ACTIVE.len));
        assert_eq!(tenths(swap), 741);
        assert_eq!(tenths(to_reset_max_us(None, 0) + swap), 13_482);
        assert_eq!(reset_to_clock_max_us(None), 2_000_000);
    }

    #[test]
    fn without_a_swap_the_bootloader_and_the_clock_alone() {
        assert_eq!(reset_to_clock_max_us(None), 2_000_000);
        assert_eq!(
            reset_to_clock_max_us(Some(0)),
            BOOTLOADER_MAX_US + swap_max_us(0)
        );
    }

    #[test]
    fn without_the_mark_a_swap_and_the_watchdogs_period_are_added() {
        assert_eq!(to_reset_max_us(Some(700_000), 500_000), 700_000);
        assert_eq!(
            to_reset_max_us(None, 500_000),
            500_000 + 2 * 600_000_000 + BOOTLOADER_MAX_US + swap_max_us(ACTIVE.len)
        );
    }
}
