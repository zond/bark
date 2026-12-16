//! Where everything sits in the T-Echo's flash, external flash and RAM:
//! the one table the firmware, its loader, their linker scripts and
//! `bark-fw/scripts/uf2.py` all take it from.
//!
//! The internal flash, 1 MiB in 4 KiB pages (nRF52840 Product
//! Specification, Memory, NVMC). The board's bootloader fixes the ends;
//! what lies between is ours (`docs/flash-plan-2026-11-06.md`):
//!
//! | Region | Holds |
//! |---|---|
//! | `0x00000`–`0x01000` | MBR |
//! | [`LOADER`] | our loader, where the bootloader jumps |
//! | [`STATE`] | the loader's state: swap requested, progress, confirmed |
//! | [`ACTIVE`] | the running image |
//! | [`RECORD`] | the staged image's header, which the loader checks |
//! | [`GIVEN_UP`] | the images this node swapped back, never gathered again |
//! | [`SPARE`] | nothing yet: room for secrets to come |
//! | [`STORE`] | the node's stored state, two pages that take turns |
//! | `0xF4000`–`0x100000` | the bootloader, its settings, the MBR's parameters |
//!
//! What is large and not secret lies on the [`external`] flash. What
//! runs, boots or is secret stays inside, the secrets above [`DRIVE_END`].

/// The erase unit (nRF52840 Product Specification, NVMC).
pub const PAGE: u32 = 4096;

/// A range of flash or RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// First byte.
    pub start: u32,
    /// Bytes.
    pub len: u32,
}

impl Region {
    /// One past the last byte.
    pub const fn end(self) -> u32 {
        self.start + self.len
    }

    const fn pages_from(start: u32, pages: u32) -> Region {
        Region {
            start,
            len: pages * PAGE,
        }
    }
}

/// Where the board's bootloader jumps when no SoftDevice is present: the
/// MBR's end (`docs/softdevice-2026-11-05.md`). A UF2 that writes the
/// loader here also erases what is left of the SoftDevice up to
/// [`SOFTDEVICE_END`], and the loader's word at [`SOFTDEVICE_MAGIC_AT`]
/// must not be [`SOFTDEVICE_MAGIC`], or the bootloader takes it for one.
pub const APPLICATION_START: u32 = 0x1000;

/// The end of the S140 6.1.1 SoftDevice the boards came with.
pub const SOFTDEVICE_END: u32 = 0x26000;

/// Where the SoftDevice's information structure keeps its magic number.
pub const SOFTDEVICE_MAGIC_AT: u32 = 0x3004;

/// The magic number the bootloader looks for there.
pub const SOFTDEVICE_MAGIC: u32 = 0x51B1_E5DB;

/// The end of the flash the board's bootloader serves on its drive as
/// `CURRENT.UF2` and writes from a UF2 (`docs/softdevice-2026-11-05.md`):
/// anyone with the board reads every byte below it.
pub const DRIVE_END: u32 = 0xEA000;

/// The first page of the board's bootloader, above everything of ours.
pub const BOOTLOADER_START: u32 = 0xF4000;

/// The end of flash, 1 MiB.
pub const FLASH_END: u32 = 0x10_0000;

/// Pages for the loader: it builds to 8.5 KiB, three pages, and the fourth
/// leaves room to grow, since the layout cannot move once boards are in
/// the field.
const LOADER_PAGES: u32 = 4;

/// The image's pages: everything between the loader's state and the
/// record, which takes the last page the drive writes, so that every UF2
/// writes it erased. 227 pages, 908 KiB.
const ACTIVE_PAGES: u32 = (DRIVE_END - PAGE - STATE.end()) / PAGE;

/// Pages for the stored state: two, so that one is whole while the other
/// is erased and written (`bark_fw_logic::store`).
const STORE_PAGES: u32 = 2;

const STORE_START: u32 = BOOTLOADER_START - STORE_PAGES * PAGE;

/// The loader.
pub const LOADER: Region = Region::pages_from(APPLICATION_START, LOADER_PAGES);
/// The loader's state page (embassy-boot's STATE partition).
pub const STATE: Region = Region::pages_from(LOADER.end(), 1);
/// The running image (embassy-boot's ACTIVE partition).
pub const ACTIVE: Region = Region::pages_from(STATE.end(), ACTIVE_PAGES);
/// The staged image's record (`crate::record`). Inside, where no clip on
/// the external flash reaches it: it holds the hash the firmware checked
/// before it staged.
pub const RECORD: Region = Region::pages_from(ACTIVE.end(), 1);
/// The versions of the images this node swapped back (`crate::given_up`):
/// above [`DRIVE_END`], so that a UF2 copied over USB leaves them.
pub const GIVEN_UP: Region = Region::pages_from(RECORD.end(), 1);
/// Unused, above [`DRIVE_END`], for secrets to come. Its pages may hold
/// what earlier layouts left there, so a use erases them first.
pub const SPARE: Region = Region {
    start: GIVEN_UP.end(),
    len: STORE_START - GIVEN_UP.end(),
};
/// The node's stored state. Its first page was the spare's last before
/// the store took two, and the store erases a page before it writes it.
pub const STORE: Region = Region::pages_from(STORE_START, STORE_PAGES);

/// The external flash, a ZD25WQ16B of 2 MiB in sectors of 4 KiB
/// (`docs/external-flash-2026-11-06.md`). Addresses are the chip's, from 0,
/// outside the processor's address space.
///
/// | Region | Holds |
/// |---|---|
/// | [`external::DFU`] | the staged image, one sector larger than [`ACTIVE`] |
/// | [`external::PIECES`] | coded pieces of an update arriving over the mesh |
/// | [`external::SPARE`] | nothing |
/// | [`external::MAILBOX`] | the mailbox's ring |
/// | [`external::CARRY`] | what a node carries across a reboot into a new image |
/// | [`external::DISCHARGE`] | the battery's discharge log |
/// | [`external::TABLES`] | the neighbours and records a node keeps across a reboot into a new image |
pub mod external {
    use super::{Region, ACTIVE_PAGES};

    /// The erase unit (ZD25WQ16B datasheet, "Sector Erase"), the size of
    /// an internal page, so that the swap copies one into the other.
    pub const SECTOR: u32 = super::PAGE;

    /// The chip's end, 16 Mbit (datasheet, "Features").
    pub const END: u32 = 2 * 1024 * 1024;

    /// Lanes of four sectors, 64 pieces of 256 bytes, for the blocks of an
    /// image the mesh carries but its table, which waits in RAM, since a
    /// node keeps the pieces of every block it lacks (`crate::pieces`): 47
    /// blocks of image, 743 KB packed.
    pub const PIECE_LANES: u32 = 47;

    /// Sectors for coded pieces: a head of what has been gathered, then a
    /// lane of four sectors for each block (`crate::pieces`).
    const PIECES_SECTORS: u32 = 1 + PIECE_LANES * 4;

    /// Sectors no region uses: a lane's, between the pieces and the
    /// mailbox, so that the regions after them stay where nodes have
    /// written them.
    const SPARE_SECTORS: u32 = 4;

    /// Sectors for the mailbox's ring: 64 of 16 items of 256 bytes, 1024
    /// items, 44 days at 23 a day (`docs/app-layer-2026-11-05.md`).
    const MAILBOX_SECTORS: u32 = 64;

    /// Sectors for what a node carries across a reboot: 168 slots of 256
    /// bytes, the 167 its core holds at most and its application's own
    /// message, 16 to a sector, rounded up.
    const CARRY_SECTORS: u32 = 168u32.div_ceil(16);

    /// Sectors for the discharge log (`crate::discharge`): a sleepy node
    /// runs 54 days on its cell (node.md "The battery"), 1296 hourly samples,
    /// 5.1 sectors of 256; a sector is erased whole before it is rewritten,
    /// and boots and changes of power add samples, so 8.
    const DISCHARGE_SECTORS: u32 = 8;

    /// Sectors for the tables kept across a reboot into a new image
    /// (`bark_node::tables`): 29 343 bytes at most, 7.2 sectors; the 8
    /// the chip had left.
    const TABLES_SECTORS: u32 = 8;

    /// The staged image (embassy-boot's DFU partition), one sector more
    /// than the running one as `BootLoader::new` requires. After a swap it
    /// holds the previous image, for the swap back.
    pub const DFU: Region = Region::pages_from(0, ACTIVE_PAGES + 1);
    /// Coded pieces of an update arriving over the mesh (`crate::pieces`).
    pub const PIECES: Region = Region::pages_from(DFU.end(), PIECES_SECTORS);
    /// Unused ([`SPARE_SECTORS`]).
    pub const SPARE: Region = Region::pages_from(PIECES.end(), SPARE_SECTORS);
    /// The mailbox's ring. Its items are sealed to the phone, so whoever
    /// reads the chip learns nothing from them.
    pub const MAILBOX: Region = Region::pages_from(SPARE.end(), MAILBOX_SECTORS);
    /// The messages a node still holds when it reboots into a new image
    /// (`bark_node::carry`): a 256-byte slot for each of the 167 its
    /// core holds at most and its application's own message. Their
    /// payloads are sealed by their senders.
    pub const CARRY: Region = Region::pages_from(MAILBOX.end(), CARRY_SECTORS);
    /// The battery's discharge log (`crate::discharge`), kept across
    /// reboots and image swaps.
    pub const DISCHARGE: Region = Region::pages_from(CARRY.end(), DISCHARGE_SECTORS);
    /// The neighbour table and message records a node keeps across a
    /// reboot into an image gathered over the mesh. They hold only IDs, as
    /// every frame on the air does.
    pub const TABLES: Region = Region::pages_from(DISCHARGE.end(), TABLES_SECTORS);
}

/// What the loader write-protects before it jumps (nRF52840 Product
/// Specification, ACL): the MBR and itself, from the bottom of flash, so
/// that a faulty image cannot erase what boots it.
pub const PROTECT_LOW: Region = Region {
    start: 0,
    len: LOADER.end(),
};
/// The second region the loader write-protects: the bootloader, its
/// settings and the MBR's parameter page.
pub const PROTECT_HIGH: Region = Region {
    start: BOOTLOADER_START,
    len: FLASH_END - BOOTLOADER_START,
};

/// RAM, 256 KiB (nRF52840 Product Specification, Memory).
const RAM_START: u32 = 0x2000_0000;
const RAM_END: u32 = 0x2004_0000;

/// The MBR's RAM words, left untouched: builds against the MBR start RAM
/// at `0x20000008`, and the bootloader calls into the MBR on every reset.
const MBR_RAM: u32 = 8;

/// Where the RAM for `.data`, `.bss` and the stack starts, in the
/// firmware and the loader alike; what lies below it outlives a reset.
const KEPT_END: u32 = 0x2000_0400;

/// Bytes of the record a fault leaves for the next boot: ten words
/// (`bark-fw-logic`, `reset::Fault`, whose build checks the two agree).
const FAULT_LEN: u32 = 10 * 4;

/// Bytes of the words kept across a reset: six ([`crate::kept::WORDS`],
/// whose build checks the two agree).
const KEPT_LEN: u32 = 6 * 4;

/// Where a panic message waits for the next boot (`panic-persist` in
/// `bark-fw`): below every other use of RAM. The bootloader's RAM starts at
/// `0x20007F7C`, so a soft reset through it leaves this intact, as the
/// boards' logs show (`previous boot panicked`, 2026-11-13).
pub const PANIC_DUMP: Region = Region {
    start: RAM_START + MBR_RAM,
    len: KEPT_END - FAULT_LEN - KEPT_LEN - (RAM_START + MBR_RAM),
};

/// The words kept across a reset: the duty bucket's level, the mark of a
/// reset the node asked for, and the loader's count of its work
/// ([`crate::kept`]), beside the panic message and kept the same way.
pub const KEPT: Region = Region {
    start: PANIC_DUMP.end(),
    len: KEPT_LEN,
};

/// Where the firmware's fault handler leaves its record for the next boot,
/// beside the panic message and kept the same way (`bark-fw/parts/src/fault.rs`).
pub const FAULT: Region = Region {
    start: KEPT.end(),
    len: FAULT_LEN,
};

/// RAM for `.data`, `.bss` and the stack, in the firmware and the loader
/// alike. The board's bootloader does not enable the SoftDevice on a boot
/// to the application, so all of it is ours.
pub const RAM: Region = Region {
    start: KEPT_END,
    len: RAM_END - KEPT_END,
};

const _: () = assert!(
    FAULT.end() == RAM.start && FAULT.start.is_multiple_of(4) && KEPT.start.is_multiple_of(4)
);

// Each protected region is what the ACL takes: page-aligned, at most half
// the flash (Product Specification, ACL).
const _: () = {
    // Every UF2 writes the running slot and the record.
    assert!(RECORD.end() == DRIVE_END);
    // The secrets lie where the drive neither reads nor writes.
    assert!(SPARE.start >= DRIVE_END && STORE.start >= DRIVE_END);
    // No UF2 erases what the node gave up.
    assert!(GIVEN_UP.start >= DRIVE_END);
    assert!(SPARE.end() == STORE.start);
    assert!(STORE.start == 0xF2000);
    assert!(STORE.end() == BOOTLOADER_START);
    assert!(external::DFU.len == ACTIVE.len + external::SECTOR);
    // The chip is full.
    assert!(external::TABLES.end() == external::END);
    assert!(PROTECT_LOW.len.is_multiple_of(PAGE) && PROTECT_LOW.len <= FLASH_END / 2);
    assert!(PROTECT_HIGH.start.is_multiple_of(PAGE) && PROTECT_HIGH.len <= FLASH_END / 2);
    // The state page holds two words, then two progress words a page for
    // the swap and two for the swap back (embassy-boot,
    // `assert_partitions`).
    assert!(2 + 4 * ACTIVE_PAGES <= PAGE / 4);
};

/// Which linker script to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Image {
    /// The firmware, in [`ACTIVE`].
    Firmware,
    /// The loader, in [`LOADER`].
    Loader,
}

/// Write `memory.x` for `image`: cortex-m-rt's `FLASH` and `RAM`, and
/// symbols for every internal region, which `scripts/uf2.py` reads.
pub fn write_memory_x(out: &mut impl core::fmt::Write, image: Image) -> core::fmt::Result {
    let flash = match image {
        Image::Firmware => ACTIVE,
        Image::Loader => LOADER,
    };
    writeln!(
        out,
        "/* Written by build.rs from bark-image/src/layout.rs; edit that. */"
    )?;
    writeln!(out, "MEMORY\n{{")?;
    let region = |out: &mut dyn core::fmt::Write, name: &str, r: Region| {
        writeln!(
            out,
            "  {name:<7} : ORIGIN = {:#010x}, LENGTH = {:#x}",
            r.start, r.len
        )
    };
    region(out, "FLASH", flash)?;
    if image == Image::Firmware {
        region(out, "STORE", STORE)?;
        region(out, "PANDUMP", PANIC_DUMP)?;
    }
    region(out, "RAM", RAM)?;
    writeln!(out, "}}\n")?;
    let symbols = [
        ("__bark_loader", LOADER),
        ("__bootloader_state", STATE),
        ("__bootloader_active", ACTIVE),
        ("__bark_record", RECORD),
        ("__bark_given_up", GIVEN_UP),
        ("__bark_spare", SPARE),
        ("__bark_store", STORE),
    ];
    for (name, r) in symbols {
        writeln!(out, "{name}_start = {:#010x};", r.start)?;
        writeln!(out, "{name}_end = {:#010x};", r.end())?;
    }
    if image == Image::Firmware {
        writeln!(out, "_panic_dump_start = ORIGIN(PANDUMP);")?;
        writeln!(out, "_panic_dump_end = ORIGIN(PANDUMP) + LENGTH(PANDUMP);")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    #[test]
    fn the_regions_are_the_plans() {
        assert_eq!(
            LOADER,
            Region {
                start: 0x1000,
                len: 0x4000
            }
        );
        assert_eq!(STATE.start, 0x5000);
        assert_eq!(
            ACTIVE,
            Region {
                start: 0x6000,
                len: 227 * PAGE
            }
        );
        assert_eq!(RECORD.start, 0xE9000);
        assert_eq!(GIVEN_UP.start, 0xEA000);
        assert_eq!(
            SPARE,
            Region {
                start: 0xEB000,
                len: 7 * PAGE
            }
        );
        assert_eq!(
            STORE,
            Region {
                start: 0xF2000,
                len: 2 * PAGE
            }
        );
        assert_eq!(
            external::DFU,
            Region {
                start: 0,
                len: 228 * PAGE
            }
        );
        assert_eq!(
            external::PIECES,
            Region {
                start: 0xE4000,
                len: 189 * PAGE
            }
        );
        assert_eq!(
            external::SPARE,
            Region {
                start: 0x1A1000,
                len: 4 * PAGE
            }
        );
        assert_eq!(
            external::MAILBOX,
            Region {
                start: 0x1A5000,
                len: 64 * PAGE
            }
        );
        assert_eq!(
            external::CARRY,
            Region {
                start: 0x1E5000,
                len: 11 * PAGE
            }
        );
        assert_eq!(
            external::DISCHARGE,
            Region {
                start: 0x1F0000,
                len: 8 * PAGE
            }
        );
        assert_eq!(
            external::TABLES,
            Region {
                start: 0x1F8000,
                len: 8 * PAGE
            }
        );
    }

    #[test]
    fn the_regions_follow_each_other() {
        let inside = [LOADER, STATE, ACTIVE, RECORD, GIVEN_UP, SPARE, STORE];
        let outside = [
            external::DFU,
            external::PIECES,
            external::SPARE,
            external::MAILBOX,
            external::CARRY,
            external::DISCHARGE,
            external::TABLES,
        ];
        for order in [&inside[..], &outside[..]] {
            for pair in order.windows(2) {
                assert_eq!(pair[0].end(), pair[1].start);
            }
            for r in order {
                assert_eq!(r.start % PAGE, 0);
                assert_eq!(r.len % PAGE, 0);
            }
        }
        assert_eq!(inside[0].start, APPLICATION_START);
        assert_eq!(inside[inside.len() - 1].end(), BOOTLOADER_START);
        assert_eq!(outside[0].start, 0);
        assert_eq!(outside[outside.len() - 1].end(), external::END);
    }

    #[test]
    fn the_firmware_script_names_its_slot() {
        let mut s = String::new();
        write_memory_x(&mut s, Image::Firmware).unwrap();
        assert!(s.contains("FLASH   : ORIGIN = 0x00006000, LENGTH = 0xe3000"));
        assert!(s.contains("__bootloader_state_start = 0x00005000;"));
        assert!(s.contains("_panic_dump_start"));
        let mut l = String::new();
        write_memory_x(&mut l, Image::Loader).unwrap();
        assert!(l.contains("FLASH   : ORIGIN = 0x00001000, LENGTH = 0x4000"));
        assert!(!l.contains("PANDUMP"));
    }
}
