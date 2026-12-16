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

/// The processor's clock, Hz (nRF52840 Product Specification, CPU).
const CPU_HZ: u64 = 64_000_000;

/// Wait states of an access to the internal flash with the instruction
/// cache off, as the loader leaves it, at most (nRF52840 Product
/// Specification, CPU, WFLASH).
const FLASH_WAITS: u64 = 2;

/// Bytes SHA-256 takes at once.
const SHA_BLOCK: u64 = 64;

/// The loader's SHA-256 of one block of the internal flash, cycles, at
/// most. Its compression of a block runs 3 151 instructions, 1 053 of
/// them loads and 80 of those from the flash, the round constants: so
/// counted by running the loader's release build of 2026-12-15 in an
/// emulator. Each instruction is taken as fetched alone from the flash,
/// a cycle and the wait states; a load takes a cycle more (Cortex-M4
/// Technical Reference Manual, "Load/store timings"), and one from the
/// flash its wait states too; and the block's 16 words come from the slot
/// into the buffer, each a load with its wait states and a store.
const HASH_BLOCK_CYCLES: u64 =
    3_151 * (1 + FLASH_WAITS) + 1_053 + 80 * FLASH_WAITS + 16 * (2 + FLASH_WAITS + 1);

/// The loader's SHA-256 of an image of `length` bytes in the internal
/// flash, µs, at most: its blocks with the padding, which adds a byte
/// and the length's 8 (FIPS 180-4, 5.1.1), rounded up. 1.6 s for an
/// image of 600 000 bytes; not timed alone on a board.
pub const fn hash_us(length: u32) -> u64 {
    ((length as u64 + 9).div_ceil(SHA_BLOCK) * HASH_BLOCK_CYCLES * 1_000_000).div_ceil(CPU_HZ)
}

/// The longest the loader waits for the 32.768 kHz clock to start
/// (`lfclk::START_MS`).
pub const CLOCK_START_US: u64 = 1_000_000;

#[cfg(feature = "lfclk")]
const _: () = assert!(CLOCK_START_US == crate::lfclk::START_MS as u64 * 1000);

/// The swap of an image of `length` bytes, µs: every page of the slot,
/// which embassy-boot swaps whole whatever the length; the loader's
/// hashes, each taken at [`hash_us`], as the SHA-256 of a block read over
/// the bus costs no more than one read from the slot; and the clock's
/// start. The hashes of an install, in order:
///
/// 1. the staged image, read over the bus, before the swap;
/// 2. the running image in the slot, against the header kept for it,
///    before the swap, taken at the slot's longest;
/// 3. the new image in the slot, after the swap;
/// 4. after a swap back, the image back in the slot, against the header
///    kept for it. Where that fails, the slot against the new image's
///    header; the loader counts that pass, which bounds no time away
///    (`crate::kept::Word::Loader`).
///
/// A swap, the first three: 61.5 s to 73.8 s, 69.4 s for a node image
/// of 599 888 bytes, which took 65.1 s from the reboot to the port back
/// on a board, the bootloader and the firmware's start with it
/// (`docs/chip-silent-2026-12-15.md`, On the boards): the figures are
/// high by 4.3 s at least, where before the reads back and the hashes they
/// were within half a second of the bench. A swap back, its pages and the
/// fourth, takes less.
///
/// Not counted, some 0.5 s in all: the rail's settling and the chip's
/// identity, 10 ms, and 24 ms more for a chip that does not answer at
/// once (`crate::ext_flash::Chip::find`); and embassy-boot's search for
/// its progress before each copy, which reads the state page's progress
/// words from the first, some 10^5 word reads in a swap, about 0.5 s at
/// 300 cycles each, an estimate.
pub const fn swap_us(length: u32) -> u64 {
    (ACTIVE.len / PAGE) as u64 * PAGE_US
        + bus_us(length as u64)
        + 2 * hash_us(length)
        + hash_us(ACTIVE.len)
        + CLOCK_START_US
}

/// What one page of the swap adds at the external flash's maxima, 29.2 ms:
/// the erase and the page programs of a sector (ZD25WQ16B datasheet,
/// Table 4-3, maximum against typical).
const PAGE_MAX_MORE_US: u64 = (ERASE_MAX_US - ERASE_TYP_US) as u64
    + (PAGE / PROGRAM_PAGE * (PROGRAM_MAX_US - PROGRAM_TYP_US)) as u64;

/// [`swap_us`] with every external flash time at its maximum, 68.2 s to
/// 80.4 s, rounded up.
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
    fn the_hash_from_the_loaders_figures() {
        assert_eq!(HASH_BLOCK_CYCLES, 9_453 + 1_053 + 160 + 80);
        assert_eq!(hash_us(600_000) / 100_000, 15);
        assert_eq!(hash_us(ACTIVE.len) / 100_000, 24);
    }

    #[test]
    fn the_swap_from_the_loaders_figures() {
        assert_eq!(PAGE_US, 85_000 + 41_984 + 10_000 + 20_800 + 97_875);
        assert_eq!(swap_us(0) / 100_000, 614);
        assert_eq!(swap_us(ACTIVE.len) / 100_000, 737);
    }

    #[test]
    fn the_longest_swap_at_the_flash_maxima() {
        assert_eq!(PAGE_MAX_MORE_US, 2_000 + 16 * 1_700);
        assert_eq!(swap_max_us(0) / 100_000, 681);
        assert_eq!(swap_max_us(ACTIVE.len) / 100_000, 803);
    }

    /// The bounds the spec states, rounded up to a tenth of a second: a
    /// swap at the slot's longest with the bootloader, 81.4 s; without the
    /// mark, two of them and two watchdog periods, 1 362.8 s (spec "Updates
    /// over the mesh", the install).
    #[test]
    fn the_specs_bounds() {
        let tenths = |us: u64| us.div_ceil(100_000);
        assert_eq!(tenths(swap_max_us(0)), 682);
        assert_eq!(tenths(swap_max_us(ACTIVE.len)), 804);
        let swap = reset_to_clock_max_us(Some(ACTIVE.len));
        assert_eq!(tenths(swap), 814);
        assert_eq!(tenths(to_reset_max_us(None, 0) + swap), 13_628);
        assert_eq!(reset_to_clock_max_us(None), 2_000_000);
    }

    /// The app waits `swapAway` for a node that reboots into a new image
    /// before it looks for it as for any node: the bound, in whole seconds
    /// rounded up.
    #[test]
    fn the_apps_wait_for_a_swap_is_the_bound() {
        let dart = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../bark-app/lib/node_link.dart"
        ))
        .unwrap();
        let (_, rest) = dart
            .split_once("const Duration swapAway = Duration(seconds: ")
            .unwrap();
        let seconds: u64 = rest.split_once(')').unwrap().0.parse().unwrap();
        assert_eq!(
            seconds,
            reset_to_clock_max_us(Some(ACTIVE.len)).div_ceil(1_000_000)
        );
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
