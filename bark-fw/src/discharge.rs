//! The battery's discharge log on the external flash
//! (`bark_image::discharge`, roadmap D178, D269): a bench build's node
//! samples its cell an hour apart on battery and at each boot and change
//! of power or mode, and says at boot what the log holds; the console
//! (`bark-console`) prints it (`discharge`) and erases it
//! (`discharge erase`).
//!
//! A discharge bench build ([`BENCH`], roadmap D190) empties the cell in
//! about a day to learn the curve's shape: it relays at any battery level
//! (`node.rs`), keeps its GPS tracking as a steady load (`gps.rs`), and
//! samples every ten minutes, marking each sample.

/// A discharge bench build, from `BARK_DISCHARGE_BENCH=1` at build time:
/// a bench-only node image only, as it ignores the battery's low level and
/// would flatten a cell in the field. Any other value fails the build.
pub const BENCH: bool = match option_env!("BARK_DISCHARGE_BENCH") {
    None => false,
    Some(v) => {
        assert!(
            matches!(v.as_bytes(), b"1"),
            "BARK_DISCHARGE_BENCH is 1 or unset"
        );
        assert!(
            bark_parts::update::BENCH_ONLY,
            "BARK_DISCHARGE_BENCH needs BARK_BENCH_ONLY=1"
        );
        assert!(
            cfg!(feature = "bench"),
            "BARK_DISCHARGE_BENCH needs the bench build, which writes the log"
        );
        assert!(
            option_env!("BARK_ON_BATTERY").is_none(),
            "BARK_DISCHARGE_BENCH relays on battery; BARK_ON_BATTERY would make it sleepy"
        );
        true
    }
};

#[cfg(feature = "bench")]
pub use node::Log;

/// The bench node's side: the samples taken and written.
#[cfg(feature = "bench")]
mod node {
    use bark_image::discharge::{Now, Ring, Sampler, Summary};
    use bark_image::layout::external::DISCHARGE;

    use crate::ext_flash;
    use bark_parts::discharge::{reader, SLOTS};

    /// The log as the bench's application keeps it (`bench::App`).
    pub struct Log {
        /// The ring and when to sample, once [`Log::open`] found the chip.
        kept: Option<(Ring, Sampler)>,
        /// A reading of the battery the log has not yet seen.
        reading: Option<u16>,
    }

    impl Log {
        /// At boot, after `ext_flash::init`: find where the next sample goes
        /// and log what the log holds.
        pub fn open() -> Log {
            let mut log = Log {
                kept: None,
                reading: None,
            };
            if ext_flash::with(|_| ()).is_none() {
                return log;
            }
            let s = Summary::of(SLOTS, reader());
            if s.count == 0 {
                log::info!("discharge: no samples");
            } else {
                log::info!(
                "discharge: {} samples over {}.{} h, {} mV to {} mV; the console's `discharge` prints them",
                s.count,
                s.span_s / 3600,
                s.span_s % 3600 / 360,
                s.first_mv,
                s.last_mv
            );
            }
            let ring = Ring::open(SLOTS, reader());
            let sampler = if super::BENCH {
                Sampler::bench()
            } else {
                Sampler::new()
            };
            log.kept = Some((ring, sampler));
            log
        }

        /// The driver read the battery: `mv`, uncalibrated.
        pub fn read(&mut self, mv: u16) {
            self.reading = Some(mv);
        }

        /// After each of the driver's steps: take a sample if one is due, and
        /// write it.
        pub async fn note(&mut self, sleepy: bool) {
            let Some((ring, sampler)) = self.kept.as_mut() else {
                return;
            };
            let now = Now {
                uptime_s: embassy_time::Instant::now().as_secs() as u32,
                utc_s: crate::utc::time().utc_s,
                reading: self.reading.take(),
                external: crate::power::reported(),
                sleepy,
                gps: crate::gps::awake(),
            };
            let sample = sampler.note(now);
            let write = sample.map(|s| ring.append(s));
            let (Some(s), Some(w)) = (sample, write) else {
                return;
            };
            log::info!(
                "discharge: {} mv={} external={} sleepy={} gps={} bench={}",
                s.why.name(),
                s.mv,
                s.external,
                s.sleepy,
                s.gps,
                s.bench
            );
            let written = match w.erase {
                Some(e) => ext_flash::erase(DISCHARGE.start + e).await,
                None => Ok(()),
            };
            if let Err(e) = written.and(ext_flash::program(DISCHARGE.start + w.at, &w.bytes).await)
            {
                log::warn!("discharge: sample not written: {:?}", e);
            }
        }
    }
}
