//! The log, to the host over the USB serial port, one whole line at a time.
//!
//! A record is formatted into one line buffer, then copied into the ring
//! the port drains only if the ring has room for all of it; otherwise it
//! is dropped and counted, and the count is logged once a minute as
//! `log: N records dropped` (`bark_driver::record`). Lines never merge and
//! a loss is seen.
//!
//! The line buffer is held by a thread-mode lock while a record is
//! formatted: no interrupt is masked and nothing waits for it, since every
//! task logs from thread mode, one poll at a time. A record logged while
//! the buffer is held, from an interrupt or from inside another record's
//! formatting, is dropped and counted rather than waited for. So the
//! record in the buffer is the ring's only writer, and the room it found
//! only grows while it is copied in, one piece of at most [`PIECE`] bytes
//! at a time: interrupts are masked only for one piece's copy.
//!
//! A printer of many lines, the console's, awaits [`Logger::room`] before
//! each, so that none is dropped however fast the host reads.

use core::cell::RefCell;

use bark_driver::record::{put_whole, Drops, Line};
use cortex_m::peripheral::scb::VectActive;
use cortex_m::peripheral::SCB;
use embassy_futures::join::join3;
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, ThreadModeRawMutex};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::pipe::Pipe;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Ticker};
use embassy_usb::class::cdc_acm::CdcAcmClass;
use embassy_usb::driver::{Driver, EndpointError};

use bark_proto::MAX_FRAME;

/// Ring size, bytes. Lines logged before the host opens the port wait
/// here; once it is full, new lines are dropped, so the banner survives.
/// A node logs 2048 bytes in its first 1.7 s and some 500 more before a
/// host that waited for the port has opened it (four boards, 2026-11-13);
/// twice that, for a slower host.
pub const RING: usize = 4096;

/// The longest line, bytes, with its end: the console's report of a
/// received frame, its bytes in hex at two digits each, and 128 for the
/// time, the level and the fields beside them. A longer line is cut and
/// ends in `...`.
pub const RECORD: usize = 2 * MAX_FRAME + 128;

/// What the ring takes under one critical section, and what the port
/// sends in one packet: the bulk endpoint's size.
pub const PIECE: usize = crate::usb::PACKET as usize;

/// How often a loss is reported.
const REPORT: Duration = Duration::from_secs(60);

/// How a build writes its lines.
pub trait Format {
    /// `record` as a line, before its line end.
    fn line(record: &log::Record<'_>, line: &mut Line<RECORD>);
}

/// The line every build writes: the time since boot, the level and the
/// message.
pub fn stamped(record: &log::Record<'_>, line: &mut Line<RECORD>) {
    use core::fmt::Write as _;
    let ms = embassy_time::Instant::now().as_millis();
    let _ = write!(
        line,
        "[{:>6}.{:03} {:<5}] {}",
        ms / 1000,
        ms % 1000,
        record.level(),
        record.args()
    );
}

/// [`stamped`], as a build with no line of its own writes its log.
pub struct Stamped;

impl Format for Stamped {
    fn line(record: &log::Record<'_>, line: &mut Line<RECORD>) {
        stamped(record, line)
    }
}

/// The global logger, its lines written by `F`, with a ring of `N` bytes
/// ([`RING`], or a build's own). All zeros, so that it lies in .bss and
/// flash holds no copy of it.
pub struct Logger<F, const N: usize> {
    format: core::marker::PhantomData<fn() -> F>,
    ring: Pipe<CriticalSectionRawMutex, N>,
    line: Mutex<ThreadModeRawMutex, RefCell<Line<RECORD>>>,
    drops: Drops,
    /// The port took bytes from the ring.
    drained: Signal<CriticalSectionRawMutex, ()>,
}

impl<F: Format, const N: usize> Logger<F, N> {
    /// Empty, nothing dropped.
    pub const fn new() -> Logger<F, N> {
        Logger {
            format: core::marker::PhantomData,
            ring: Pipe::new(),
            line: Mutex::new(RefCell::new(Line::new())),
            drops: Drops::new(),
            drained: Signal::new(),
        }
    }

    /// Waits until the ring has room for the longest line, which the next
    /// line logged before an await then takes whole. While the port is
    /// closed nothing drains it, and this waits for the host.
    pub async fn room(&self) {
        while self.ring.free_capacity() < RECORD {
            self.drained.wait().await;
        }
    }

    /// Waits as long as a full ring takes to reach a host that reads it:
    /// the ring in full packets and the empty one that ends their
    /// transfer, taken at one a 1 ms frame (USB 2.0 full speed, bulk).
    pub async fn flushed_wait(&self) {
        embassy_time::Timer::after(Duration::from_millis((N / PIECE + 1) as u64)).await
    }

    /// Formats `record` and puts it in the ring whole; false if it was
    /// dropped, and then counted.
    fn put(&self, record: &log::Record<'_>) -> bool {
        // The thread-mode lock would panic in an interrupt.
        if SCB::vect_active() != VectActive::ThreadMode {
            self.drops.count();
            return false;
        }
        let whole = self.line.lock(|line| {
            let Ok(mut line) = line.try_borrow_mut() else {
                return false;
            };
            line.clear();
            F::line(record, &mut line);
            put_whole(line.finish(), self.ring.free_capacity(), PIECE, |b| {
                self.ring.try_write(b).unwrap_or(0)
            })
        });
        if !whole {
            self.drops.count();
        }
        whole
    }

    /// Logs the records dropped in the last minute, if any. A report that
    /// is itself dropped puts its count back, with itself.
    fn report(&self) {
        let n = self.drops.take();
        if n == 0 {
            return;
        }
        let args = format_args!("log: {} records dropped", n);
        let record = log::Record::builder()
            .args(args)
            .level(log::Level::Warn)
            .target("log")
            .build();
        if !self.put(&record) {
            // `put` counted the report; add what it reported.
            self.drops.add(n);
        }
    }

    /// Drains the ring to the host while the port is open, hands what the
    /// host sends to `input`, and reports losses. Never returns.
    pub async fn run<'d, D: Driver<'d>>(
        &self,
        class: CdcAcmClass<'d, D>,
        input: impl AsyncFn(&[u8]),
    ) -> ! {
        let (mut sender, mut receiver) = class.split();
        let out = async {
            let mut packet = [0u8; PIECE];
            sender.wait_connection().await;
            loop {
                let len = self.ring.read(&mut packet).await;
                self.drained.signal(());
                // A transfer ends at a packet shorter than the endpoint's
                // size (USB 2.0 §5.8.3): a full packet with nothing after
                // it is followed by an empty one, so that the host sees
                // the end; one with more after it goes on into the next.
                let sent = match sender.write_packet(&packet[..len]).await {
                    Ok(()) if len == PIECE && self.ring.is_empty() => {
                        sender.write_packet(&[]).await
                    }
                    r => r,
                };
                if sent == Err(EndpointError::Disabled) {
                    sender.wait_connection().await;
                }
            }
        };
        let r#in = async {
            let mut packet = [0u8; PIECE];
            receiver.wait_connection().await;
            loop {
                match receiver.read_packet(&mut packet).await {
                    Ok(n) => input(&packet[..n]).await,
                    Err(EndpointError::Disabled) => receiver.wait_connection().await,
                    Err(_) => {}
                }
            }
        };
        let losses = async {
            let mut every = Ticker::every(REPORT);
            loop {
                every.next().await;
                self.report();
            }
        };
        join3(out, r#in, losses).await;
        unreachable!("the three loops never end")
    }
}

impl<F: Format, const N: usize> Default for Logger<F, N> {
    fn default() -> Logger<F, N> {
        Logger::new()
    }
}

impl<F: Format, const N: usize> log::Log for Logger<F, N> {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        self.put(record);
    }

    fn flush(&self) {}
}
