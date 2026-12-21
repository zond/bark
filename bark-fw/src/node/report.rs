//! The 10 s report: the driver's counters, the radio's, the GPS's and the
//! update's, the time and the battery's estimate, in one log line, and
//! the boot's facts before the first. It reads the node and changes
//! nothing, so it stands apart from the loop (`mod.rs`), which asks for it
//! once a step.

use bark_proto::{Instant, Node};
use embassy_time::Duration;

use super::{Cell, NodeDriver};

/// How often the driver's counters are logged; the uptime line's period.
pub(super) const REPORT_EVERY: Duration = Duration::from_secs(10);

/// The periodic report: the driver's counters every [`REPORT_EVERY`], the
/// first time after the boot's facts.
pub(super) struct Report {
    at: embassy_time::Instant,
    first: bool,
}

impl Report {
    pub(super) fn new() -> Report {
        Report {
            at: embassy_time::Instant::now() + REPORT_EVERY,
            first: true,
        }
    }

    pub(super) fn log_if_due(&mut self, driver: &NodeDriver<'_>, now: Instant) {
        if embassy_time::Instant::now() < self.at {
            return;
        }
        self.at += REPORT_EVERY;
        if core::mem::take(&mut self.first) {
            let mut facts = crate::boot::facts();
            facts.display = bark_parts::display::OUTCOME.lock(core::cell::Cell::get);
            // A map point keeps the GPS at rest by rule (spec "Position").
            let map_point = driver.core().core.on_map_point();
            log::info!("boot: {} map_point={}", facts, map_point);
        }
        let s = driver.stats();
        let r = driver.radio().stats();
        let t = driver.radio().cold();
        let restart = driver.radio().restart();
        let (fixes, fixes_no_cn0) = crate::gps::fixes();
        log::info!(
            "driver events={} frames={} failed={} failed_header={} failed_crc={} failed_timeout={} held={} radio_errors={} recoveries={} sniffs={} longest_handle_us={} longest_away_us={} empty_readies={} own_readies={} stuck_wakeups={} \
resets={} configured={} cold_starts={} tcxo_us={} tcxo_errors={} restarts={} restart_us={} restart_errors={} lost_move={} lost_check={} lost_tx={} lost_sniff={} stack_used={} unserved={} fixes={} fixes_no_cn0={} pieces_taken={} update={}{}{}",
            s.events,
            s.frames,
            s.failed,
            s.failed_header,
            s.failed_crc,
            s.failed_timeout,
            s.held,
            s.radio_errors,
            s.recoveries,
            s.sniffs,
            s.longest_handle.as_micros(),
            s.longest_away.as_micros(),
            s.empty_readies,
            s.own_readies,
            s.stuck_wakeups,
            r.resets,
            r.configured,
            r.cold_starts,
            t.delay.as_micros(),
            t.errors,
            r.restarts,
            driver.radio().restart_delay().as_micros(),
            restart.errors,
            r.lost_moving,
            r.lost_checking,
            r.lost_sending,
            r.lost_sniff_end,
            crate::stack::used(),
            s.unserved,
            fixes,
            fixes_no_cn0,
            crate::update::mesh::taken(),
            crate::update::mesh::phase(),
            Time(crate::utc::time()),
            Drain(driver.core().core, &driver.core().cell, now)
        );
    }
}

/// The time for the 10 s line, once known.
struct Time(crate::utc::Time);

impl core::fmt::Display for Time {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match (self.0.utc_s, self.0.source) {
            (Some(s), Some(source)) => write!(
                f,
                " utc_s={} offset_min={:?} from={:?}",
                s, self.0.offset_min, source
            ),
            _ => Ok(()),
        }
    }
}

/// The battery's estimate for the 10 s line, on battery: the time left as
/// the node runs now in minutes, and the drains learned, a relay's and a
/// sleepy node's, in ten-thousandths of a percent of the cell an hour, as
/// the `Drain` line gives them at each sample (`bark_node::drain`).
struct Drain<'a>(&'a Node, &'a Cell, Instant);

impl core::fmt::Display for Drain<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Some(left) = self.1.left(self.0, self.2) else {
            return Ok(());
        };
        let [relay, sleepy] = self.1.drains().map(|r| (r * 10_000.0) as u32);
        write!(
            f,
            " battery_left_min={} drain_relay={} drain_sleepy={}",
            left.as_micros() / 60_000_000,
            relay,
            sleepy
        )
    }
}
