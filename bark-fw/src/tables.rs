//! The node's neighbour table and message records, and what its paired
//! phones were given back, kept across the reboot into a new image
//! (spec "Updates over the mesh", the install; roadmap D180, D293;
//! `bark_node::tables`): written to their region of the external
//! flash just before the reset, and given back to the core and the phone
//! link at the first boot of the new image, aged by the time away, then
//! erased.
//!
//! The time away is measured on the board's clock chip where it can be
//! (`clock_chip.rs`; `docs/node.md`, "The board's clock chip"), and else
//! taken at its longest (`bark_fw_logic::kept::away_us`), or not known.

use bark_fw_logic::clock_chip::{rc_held_us, Counted, Taken};
use bark_fw_logic::kept::{awaits_reading, away_ends};
use bark_fw_logic::reset::Cause;
use bark_image::ext_flash::PROGRAM_PAGE;
use bark_image::layout::external::TABLES;
use bark_node::tables::{give_back, whole, Header, Writing, HEADER_LEN, MAX_LEN, USED_AT};
use bark_proto::{Away, Duration, Node};
use embedded_storage::nor_flash::ReadNorFlash;

use crate::ext_flash;

// A full neighbour table and every record fit, so none is left out.
const _: () = assert!(MAX_LEN as u32 <= TABLES.len);

const PAGE: usize = PROGRAM_PAGE as usize;

async fn erase() {
    ext_flash::erase_region(TABLES, "tables").await;
}

/// Keep `core`'s tables as they were at `taken`, when what it holds was
/// kept too (`carry::Carry::hold`), just before the reset: the entries a
/// page at a time, then the header, with the time since `taken`, the
/// relay's next slot and the clock chip's reading.
pub async fn keep(core: &Node, taken: embassy_time::Instant) {
    erase().await;
    let now = crate::clock::core(taken);
    let mut page = [0xFFu8; PAGE];
    let mut fill = 0;
    let mut at = TABLES.start + HEADER_LEN as u32;
    let mut writing = Writing::new();
    let mut failed = false;
    for k in core.remembered(now) {
        let mut b = writing.entry(&k);
        while !b.is_empty() {
            let n = b.len().min(PAGE - fill);
            page[fill..fill + n].copy_from_slice(&b[..n]);
            (fill, b) = (fill + n, &b[n..]);
            if fill == PAGE {
                failed |= ext_flash::program(at, &page).await.is_err();
                (fill, at) = (0, at + PAGE as u32);
            }
        }
    }
    if fill > 0 {
        failed |= ext_flash::program(at, &page[..fill]).await.is_err();
    }
    if failed {
        log::error!("tables: a write failed; none kept");
        return;
    }
    let clock = crate::clock_chip::taken(taken).await;
    let written_us = taken.elapsed().as_micros() as u32;
    let counts = writing.counts();
    let phones = crate::ble::given_backs_kept(now);
    let header = writing.header(written_us, phones, core.kept_slot(now), clock);
    match ext_flash::program(TABLES.start, &header.encode()).await {
        Ok(()) => log::info!(
            "tables: {} neighbours and {} records kept across the reboot",
            counts[0],
            counts[1]
        ),
        Err(e) => log::error!("tables: header {:?}; none kept", e),
    }
}

/// Read the tables' bytes at `at` from the header's start into `out`.
fn read(at: usize, out: &mut [u8]) -> bool {
    ext_flash::with(|c| c.read(TABLES.start + at as u32, out)) == Some(Ok(()))
}

/// What a boot found kept across a reboot, to give back to the core and
/// the phone link once the time away is known.
pub struct Back {
    header: Header,
    cause: Cause,
    swapped: Option<u32>,
    mark: Option<u32>,
    loader: Option<u32>,
}

impl Back {
    /// At boot, after `update::started`: the tables' header, if one of this
    /// layout is kept whole, its clock chip's reading marked used, as the
    /// boot that reads the chip after it takes it; tables of another
    /// layout, or cut short, are erased. The reset was of `cause`, after a
    /// swap of an image of `swapped` bytes, and left `mark` and the
    /// `loader`'s count (`bark_fw_logic::kept`).
    pub async fn read(
        cause: Cause,
        swapped: Option<u32>,
        mark: Option<u32>,
        loader: Option<u32>,
    ) -> Option<Back> {
        let mut buf = [0u8; PAGE];
        if ext_flash::with(|c| c.read(TABLES.start, &mut buf)) != Some(Ok(())) {
            return None;
        }
        let Some(header) = Header::decode(&buf[..HEADER_LEN].try_into().ok()?) else {
            if Header::of_another_layout(&buf[..HEADER_LEN].try_into().ok()?) {
                log::warn!("tables: kept in another layout; erased unused");
                erase().await;
            }
            return None;
        };
        // A torn write fails the check: nothing of it is read, its clock
        // chip's bytes neither.
        if whole(&header, read) != Some(true) {
            log::warn!("tables: the write was cut short; erased unused");
            erase().await;
            return None;
        }
        let b = Back {
            header,
            cause,
            swapped,
            mark,
            loader,
        };
        if b.awaits()
            && ext_flash::program(TABLES.start + USED_AT as u32, &[0])
                .await
                .is_err()
        {
            log::error!("tables: the clock chip's reading not marked used");
        }
        Some(b)
    }

    /// The boot waits for the clock chip's reading.
    pub fn awaits(&self) -> bool {
        awaits_reading(&self.header.clock, self.header.used, self.cause)
    }

    /// The time from the taking to `at`, from the clock chip's edge `c2`
    /// on this boot's clock where it measures it, else the bound
    /// (`bark_fw_logic::kept::away_us`), else not known.
    fn away(&self, c2: Option<Counted>, at: embassy_time::Instant) -> Away {
        let since_start = at.as_micros();
        let reading = Taken::decode(&self.header.clock).zip(c2);
        let rc = rc_held_us(match crate::boot::facts().lfclk {
            Some(bark_image::lfclk::Found {
                source: bark_image::lfclk::Source::Crystal,
                started_ms: Some(ms),
                held: Some(bark_image::lfclk::Source::Rc),
            }) => ms,
            _ => 0,
        });
        let h = &self.header;
        let (shorter, longer) = away_ends(
            self.cause,
            self.swapped,
            self.mark,
            self.loader,
            h.written_us,
            reading,
            rc,
        );
        if longer.is_some() && shorter == 0 && self.mark.is_none() {
            log::warn!(
                "tables: no mark of the reset; the watchdog's period added to the time away"
            );
        }
        Away {
            shorter: Duration::from_micros(shorter + since_start),
            longer: longer.map(|l| Duration::from_micros(l + since_start)),
        }
    }

    /// Give `core` the time away from the clock chip's edge `c2`, the
    /// tables `back` holds, the messages kept, and the phone link what its
    /// phones were given back; then erase the tables and let the phone
    /// link start. With no tables, or the time away not known, only the
    /// messages go back, which the core ages by the delivery TTL.
    pub async fn give(
        back: Option<Back>,
        core: &mut Node,
        c2: Option<Counted>,
        kept: &mut crate::node::Kept,
    ) {
        let known = match back {
            Some(b) => b.give_tables(core, c2).await,
            None => false,
        };
        // The phones' tags came back with the tables, so the carried
        // message's tag still names its phone.
        kept.carry.put_back(core, known, &mut kept.app).await;
        crate::ble::MAY_START.signal(());
    }

    /// [`Back::give`]'s time away and tables: whether the time away is
    /// known.
    async fn give_tables(self, core: &mut Node, c2: Option<Counted>) -> bool {
        // The ends measured to one instant, the slot placed from it.
        let at = embassy_time::Instant::now();
        let now = crate::clock::core(at);
        let away = self.away(c2, at);
        let known = away.longer.is_some();
        let h = &self.header;
        core.rebooted(away, h.slot.filter(|_| known), now);
        match away.longer {
            None => log::info!("tables: kept, but the time away is not known; erased unused"),
            Some(longer) => {
                let back = give_back(core, h, read, now);
                crate::ble::given_backs_restore(&h.phones, now, away.shorter);
                log::info!(
                    "tables: {} of {} neighbours and {} of {} records back, away {} to {} ms{}",
                    back[0],
                    h.neighbours,
                    back[1],
                    h.records,
                    away.shorter.as_millis(),
                    longer.as_millis(),
                    if c2.is_some() { " measured" } else { "" }
                );
                // As `rebooted` decides, for the bench to tell the slots
                // kept from slots drawn afresh.
                if h.slot.is_some() {
                    match away.keeps_slots() {
                        true => log::info!("tables: the relay's slots kept"),
                        false => log::info!("tables: the relay's slots drawn afresh"),
                    }
                }
            }
        }
        erase().await;
        known
    }
}
