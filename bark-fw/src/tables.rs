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
//! not known.

use bark_fw_logic::clock_chip::{rc_held_us, Counted, Taken};
use bark_fw_logic::kept::{awaits_reading, away};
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
/// kept too (`carry::keep`), just before the reset: the entries a
/// page at a time, then the header, with what the phones were given back,
/// the relay's next slot and the clock chip's reading.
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
    let counts = writing.counts();
    let phones = crate::ble::given_backs_kept(now);
    let header = writing.header(phones, core.kept_slot(now), clock);
    match ext_flash::program(TABLES.start, &header.encode()).await {
        Ok(()) => log::info!(
            "tables: {} neighbours, {} records kept",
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
}

impl Back {
    /// At boot, after `update::started`: the tables' header, if one of this
    /// layout is kept whole, its clock chip's reading marked used, as the
    /// boot that reads the chip after it takes it; tables of another
    /// layout, or cut short, are erased. The reset was of `cause`.
    pub async fn read(cause: Cause) -> Option<Back> {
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
        let b = Back { header, cause };
        // Marked at every boot, one that will not read the chip too: a
        // reset before the erase would else leave the next boot a
        // reading across this one.
        if ext_flash::program(TABLES.start + USED_AT as u32, &[0])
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
    /// on this boot's clock where it measures it, else not known.
    fn away(&self, c2: Option<Counted>, at: embassy_time::Instant) -> Option<Away> {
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
        let (shorter, longer) = away(self.cause, reading, rc)?;
        Some(Away {
            shorter: Duration::from_micros(shorter + since_start),
            longer: Duration::from_micros(longer + since_start),
        })
    }

    /// Give `core` the time away from the clock chip's edge `c2`, the
    /// tables `back` holds, the messages kept, and the phone link what its
    /// phones were given back; then erase the tables and let the phone
    /// link start. With no tables only the messages go back; with the time
    /// away not known, the messages, aged by the delivery TTL in the core,
    /// and what the phones were given back, which needs no time.
    pub async fn give(back: Option<Back>, core: &mut Node, c2: Option<Counted>) {
        let whole = match back {
            Some(b) => {
                b.give_tables(core, c2).await;
                true
            }
            None => false,
        };
        // The phones' tags came back with the tables, so the carried
        // message's tag still names its phone.
        crate::carry::put_back(core, whole).await;
        // After the messages: a reset before this gives them back again
        // with their senders' tags, not without.
        if whole {
            erase().await;
        }
        crate::ble::MAY_START.signal(());
    }

    /// [`Back::give`]'s time away, tables and phones.
    async fn give_tables(self, core: &mut Node, c2: Option<Counted>) {
        // The ends measured to one instant, the slot placed from it.
        let at = embassy_time::Instant::now();
        let now = crate::clock::core(at);
        let away = self.away(c2, at);
        let h = &self.header;
        core.rebooted(away, h.slot, now);
        // A busy wait runs on by the shorter end; with the time away not
        // known, it starts again at the boot, the clock's start.
        let since_boot = Duration::from_micros(at.as_micros());
        let shorter = away.map_or(since_boot, |a| a.shorter);
        crate::ble::given_backs_restore(&h.phones, now, shorter);
        match away {
            None => log::info!("tables: kept, but the time away is not known; erased unused"),
            Some(away) => {
                let back = give_back(core, h, read, now);
                log::info!(
                    "tables: {} of {} neighbours and {} of {} records back, away {} to {} ms",
                    back[0],
                    h.neighbours,
                    back[1],
                    h.records,
                    away.shorter.as_millis(),
                    away.longer.as_millis(),
                );
            }
        }
    }
}
