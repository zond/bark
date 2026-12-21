//! The protocol core on the board, a relay on USB and on battery what its
//! motion and its battery make it (`power.rs`, spec "Nodes"), driven by
//! `bark_driver::Driver` against the SX1262. Its node ID is the chip's
//! (`crate::node_id`).
//!
//! Its application is the phone link (`ble/`) and the update over the
//! mesh (`update/mesh.rs`). The node's place comes
//! from `BARK_LAT` and `BARK_LON` (degrees) at build time, or from a map
//! point the phone sets (spec "Node identity", "Position"). Built without
//! them, and with no place stored as a fixed node, the node has none: it
//! sends no heartbeat until its first accepted fix or a map point (roadmap
//! D83, D133). Its seed comes from the chip's random number generator
//! (`docs/core-interface.md`, "What the driver must simulate or implement").
//!
//! This file holds the node's loop: the driver's step, then what follows
//! each step, the install among it. The rest is apart by job, each read
//! alone: the application the driver runs (`app.rs`), what the phones and
//! the screen are shown of the core (`shown.rs`), the configuration and
//! the core built at boot (`boot.rs`), and the 10 s report (`report.rs`).

mod app;
mod boot;
mod report;
mod shown;

pub use app::WAKE;
pub use bark_node::battery::Battery as Cell;
pub use boot::{as_built, cell, config, core, Static};

use bark_driver::Driver;
use bark_node::install::{Install, Seen};
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{Config, Core, Instant, Node};
use embassy_time::{Duration, Timer};

use crate::clock::Clock;
use crate::radio::Radio;
use app::LinkApp;
use bark_parts::battery::Battery;
use bark_parts::radio::{MAX_TX_DBM, MIN_TX_DBM};
use report::Report;
use shown::{neighbours_page, publish_ring, screen, status};

/// After a radio failure, how long to wait before trying again, so that a
/// radio that stays broken logs once a second instead of filling the log.
const RETRY_PAUSE: Duration = Duration::from_secs(1);

/// The driver on the board.
type NodeDriver<'a> = Driver<Static, NodeRadio<'a>, &'a Clock, NodeApp<'a>>;

/// The radio the driver runs: in a bench build each transmission is
/// logged (`bench.rs`).
type NodeRadio<'a> = crate::build::Radio<Radio<'a>>;

/// The application the driver runs: the phone link's, in a bench build
/// under the bench's commands (`bench.rs`).
type NodeApp<'a> = crate::build::App<LinkApp<'a>>;

// The loop's feeds of the watchdog come at most a step's longest wait and
// the reboot after it apart, which holds it with as long again to spare
// (README, "Hangs and faults"). The reboot's wait for the clock chip lies
// within the links' ending (`watchdog::reboot_us`).
const _: () = assert!(bark_fw_logic::watchdog::fed_in_time(
    bark_fw_logic::watchdog::crv(bark_image::TRIAL_SECONDS),
    bark_fw_logic::watchdog::loop_gap_us(
        bark_driver::MAX_WAIT.as_micros(),
        crate::ble::SUPERVISION_MAX.as_micros()
    )
));
const _: () =
    assert!(bark_fw_logic::clock_chip::SEARCH_US <= crate::ble::SUPERVISION_MAX.as_micros());

/// Run the core forever: after each step of the driver, the node's loop
/// feeds the watchdog, places the core's inbox's head in the ring,
/// publishes what the phones and the screen show, serves the phone's
/// read, reboots into an image gathered over the mesh, and logs its
/// counters every [`report::REPORT_EVERY`].
pub async fn run<'a>(
    node: Static,
    radio: Radio<'a>,
    battery: Battery<'a>,
    config: &Config,
    clock: &'a Clock,
    flash: &'static crate::update::Flash,
) -> ! {
    let dbm = config.node.tx_power_dbm.clamp(MIN_TX_DBM, MAX_TX_DBM);
    let app = LinkApp {
        battery,
        clock,
        battery_mv: 0,
        serving: false,
        scanning: false,
        power: None,
        app: bark_node::app::App::new(),
        flash,
    };
    let (app, radio) = crate::build::wrap(app, radio);
    let mut driver = Driver::new(node, radio, clock, app, dbm);
    log_start(config, dbm);
    let mut install = Install::new();
    let mut report = Report::new();
    loop {
        if driver.step().await.is_err() {
            Timer::after(RETRY_PAUSE).await;
        }
        // A step ends at least every `bark_driver::MAX_WAIT`, so the
        // watchdog resets a node whose loop has stopped.
        crate::update::fed();
        let now = bark_driver::Clock::now(&clock);
        place_inbox_head(&mut driver);
        if let Some(version) = publish(&mut driver, &mut install, now) {
            reboot_into(driver.core().core, version).await;
        }
        report.log_if_due(&driver, now);
        if let Some(more) = crate::build::after_step(&mut driver) {
            more.await;
        }
    }
}

/// The node's first lines, and a bench build's.
fn log_start(config: &Config, dbm: i8) {
    log::info!(
        "node id={:02x?} at {} power_dbm={} usb={}",
        config.node.node_id.0,
        config.node.position,
        dbm,
        crate::power::reported()
    );
    if crate::build::DISCHARGE_BENCH {
        log::warn!(
            "bench build: DISCHARGE BENCH (BARK_DISCHARGE_BENCH): relays at any battery level, GPS tracking, a discharge sample every {} s",
            bark_image::discharge::BENCH_EVERY_S
        );
    }
    if let Some(id) = bark_driver::BENCH_DEAF_TO {
        log::warn!("bench build: deaf to {:02x?} (BARK_IGNORE)", id.0);
    }
}

/// Every message is placed in the ring one at a time, each confirmed to
/// the core once it is (`request`); the phones read their own from the
/// ring. Closing for a reboot it places no more: what the inbox holds is
/// kept across the reboot, and placed after it (`bark_node::install`).
fn place_inbox_head(driver: &mut NodeDriver<'_>) {
    if driver.core().core.reboot() == bark_proto::Reboot::Closing {
        return;
    }
    let head = driver.core().core.inbox().map(|(id, p)| {
        let mut payload = [0; MAX_PAYLOAD];
        payload[..p.len()].copy_from_slice(p);
        (id, p.len() as u8, payload)
    });
    let oldest = head.as_ref().map(|(id, n, p)| (*id, &p[..usize::from(*n)]));
    driver.app_mut().place(oldest);
}

/// After a step: the status and the power published, the phone's read
/// served, the screen's state published, the phone's request answered,
/// and the install's step asked of the core; the version to reboot into,
/// once the core has closed.
///
/// An image gathered over the mesh and staged: the node is about to
/// reboot into it, waits once for its phones, then closes, and reboots
/// once the core has closed and the mailbox's write is done
/// (`bark_node::install`). The status that tells the phones goes first,
/// so that its notification is under way when the links are looked at,
/// and the reboot waits for it. The step that first tells it cannot
/// reboot: the core's `closed()` holds only once it has taken the close
/// that step asks for, which reaches it through the requests.
fn publish(
    driver: &mut NodeDriver<'_>,
    install: &mut Install<embassy_time::Instant>,
    now: Instant,
) -> Option<u32> {
    let core = &driver.core().core;
    // A phone's reboot goes as one into an image gathered over the mesh;
    // one into the image running installs nothing and needs no power for
    // a swap.
    let asked = crate::update::reboot_asked();
    let staged = asked.map(|a| a.version).or(crate::update::mesh::staged());
    let swaps = asked.is_none_or(|a| a.swaps);
    let cell = &driver.core().cell;
    let battery_mv = driver.app().battery_mv;
    let swap_allowed = publish_status(core, cell, now, battery_mv, staged.filter(|_| swaps));
    serve_reads(core, now);
    crate::display::publish(screen(core, cell, now));
    // A request the step was woken for and did not take is answered no: a
    // message the core does not take now.
    driver.app_mut().scanning = false;
    crate::ble::answer(core::mem::take(&mut driver.app_mut().serving));
    let placing = driver.app().app.placing();
    let core = &driver.core().core;
    let seen = seen(core, placing, swap_allowed || !swaps);
    if bark_node::install::drops_ask(seen) {
        crate::update::reboot_dropped();
    }
    let plan = install.plan(staged, seen, embassy_time::Instant::now(), |now, t| {
        (now - t).as_millis()
    });
    // Asked until the core takes it, `Off` too with nothing staged, so
    // that a close whose reboot was dropped opens again.
    let state = core.reboot();
    if let Some(want) = install.ask(plan.step, state) {
        if crate::update::mesh::ask_reboot(want) {
            install.asked(want, state);
        }
    }
    staged.filter(|_| plan.reboot)
}

/// What the phones read of the node, `staged` the version gathered over
/// the mesh and staged, and the power the update checks: whether it
/// allows a swap.
fn publish_status(
    core: &Node,
    cell: &Cell,
    now: Instant,
    battery_mv: u16,
    staged: Option<u32>,
) -> bool {
    let power = crate::update::Power {
        external: crate::power::reported(),
        battery_mv: cell.millivolts(battery_mv),
    };
    crate::update::note_power(power);
    let swap_allowed = crate::update::swap_allowed(power);
    let installing = bark_node::install::installing(staged, swap_allowed);
    publish_ring(status(core, now, battery_mv, installing));
    swap_allowed
}

/// The value a phone reads now, if it asks for one of the core's
/// (`ble::serve_read`).
fn serve_reads(core: &Node, now: Instant) {
    crate::ble::serve_read(|r, b| match *r {
        crate::ble::Request::Neighbours(from) => neighbours_page(core, now, from, b),
        _ => 0,
    });
}

/// Once the core has closed the node keeps what the core still holds and
/// its tables, ends the phones' links, and reboots into `version`.
async fn reboot_into(core: &Node, version: u32) -> ! {
    log::info!(
        "update: rebooting into version {}: the core has closed",
        version
    );
    // One moment for all that is kept, which the tables' header times
    // from.
    let taken = embassy_time::Instant::now();
    let now = crate::clock::core(taken);
    crate::carry::keep(core.held(now)).await;
    crate::ble::close_all().await;
    crate::tables::keep(core, taken).await;
    crate::update::reboot().await
}

/// What the node is doing as a step ends, for the install
/// (`bark_node::install`).
fn seen(core: &Node, placing: bool, power_allows: bool) -> Seen {
    Seen {
        links: crate::ble::doing(),
        writing: placing || !crate::mailbox::idle(),
        power_allows,
        closed: core.closed(),
        asked: crate::update::reboot_asked().is_some(),
    }
}
