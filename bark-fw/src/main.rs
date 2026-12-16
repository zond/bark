//! bark firmware for the LILYGO T-Echo.
//!
//! Blinks the green LED at 1 Hz while on USB, logs over USB CDC-ACM,
//! shows the node ID and the image on the e-paper (`display.rs`), powers
//! up the SX1262 at bark's modulation and runs the protocol core on it
//! (`node.rs`), a relay on USB and on battery what its motion and its
//! battery make it (`power.rs`). Reads the battery
//! (`bark_parts::battery`), runs the phone link (`ble/`) and the GPS
//! (`gps.rs`); with the `bench` feature it takes the bench's commands
//! (`bench.rs`). The bring-up measurement console is a program of its own
//! (`console/`).

#![no_std]
#![no_main]

#[cfg(feature = "bench")]
mod bench;
mod ble;
mod boot;
mod button;
mod carry;
mod clock;
mod clock_chip;
mod display;
mod ext_flash;
mod gps;
mod mailbox;
mod node;
mod phones;
mod power;
mod radio;
#[cfg(not(feature = "bench"))]
mod release;
mod stack;
mod store;
mod tables;
mod turn;
mod update;
mod utc;

use bark_image::lfclk;
use bark_parts::usb_log;
use bark_proto::NodeId;
use embassy_executor::Spawner;
use embassy_nrf::config::{Config, HfclkSource};
use embassy_nrf::usb::vbus_detect;
use embassy_nrf::{bind_interrupts, peripherals, spim, usb};
use embassy_usb::class::cdc_acm::CdcAcmClass;
use panic_persist as _;

/// What the build has at the places a bench build adds to the node: the
/// bench's commands, logs and timings (`bench.rs`), or nothing
/// (`release.rs`).
#[cfg(feature = "bench")]
use self::bench as build;
#[cfg(not(feature = "bench"))]
use self::release as build;

pub use build::{at, during};

/// A task, for the bench build's timing of its polls (`bench/timing.rs`).
#[derive(Clone, Copy)]
pub enum Task {
    Update,
    /// The phone link's host; each link's slot is [`Task::Link`].
    Phone,
    Link,
    Gps,
    Screen,
    Store,
    Mailbox,
    Log,
    Usb,
    Mpsl,
    Trial,
    Led,
    Button,
    Touch,
    ClockChip,
}

// The MPSL's interrupts beside ours (`ble/`); TEMP is the MPSL's. The
// bench build times each (`bench/timing.rs`).
bind_interrupts!(struct Irqs {
    USBD => build::Enter, usb::InterruptHandler<peripherals::USBD>, build::Leave;
    CLOCK_POWER => build::Enter, vbus_detect::InterruptHandler, bark_parts::power::InterruptHandler, power::Changed, nrf_mpsl::ClockInterruptHandler, build::Leave;
    SPI2 => build::Enter, spim::InterruptHandler<peripherals::SPI2>, build::Leave;
    TWISPI1 => build::Enter, spim::InterruptHandler<peripherals::TWISPI1>, build::Leave;
    SAADC => build::Enter, embassy_nrf::saadc::InterruptHandler, build::Leave;
    EGU0_SWI0 => build::Enter, nrf_mpsl::LowPrioInterruptHandler, build::Leave;
    RADIO => build::Enter, nrf_mpsl::HighPrioInterruptHandler, build::Leave;
    TIMER0 => build::Enter, nrf_mpsl::HighPrioInterruptHandler, build::Leave;
    RTC0 => build::Enter, nrf_mpsl::HighPrioInterruptHandler, build::Leave;
    UARTE1 => build::Enter, embassy_nrf::uarte::InterruptHandler<peripherals::UARTE1>, build::Leave;
});

/// The priority of every interrupt of ours in the node build: below the
/// MPSL's radio timing at 0, whose deadlines nothing may delay
/// (`ble/`), and above its low-priority work at 4.
const APP_PRIORITY: embassy_nrf::interrupt::Priority = embassy_nrf::interrupt::Priority::P2;

/// Which image this is, for the display and the log.
const IMAGE: &str = "node";

// A survey is a console; set for a node build the variable would be
// ignored, and the board would not do what was asked of it.
const _: () = assert!(
    option_env!("BARK_SURVEY").is_none(),
    "BARK_SURVEY is the console's (`console/`)"
);

pub use bark_parts::id::node_id;

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // No `.await` from here until `start_node` has set the statics that
    // start as zero bytes (the update's store, the phones, the link): a task
    // spawned before then, the log's with its console among them, would
    // otherwise read them unset.
    bark_parts::start::cache();
    // Read before anything else can panic or fault and overwrite them.
    let previous_panic = panic_persist::get_panic_message_utf8();
    let previous_fault = bark_parts::fault::previous();
    let cause = bark_parts::fault::read_cause();
    // What the RAM kept across the reset, taken as the cause is, before
    // this boot can hang or panic (`bark_fw_logic::kept::at_boot`).
    let reset = Reset {
        cause,
        kept: bark_parts::kept::at_boot(cause),
    };
    stack::paint();
    let mut p = embassy_nrf::init(chip_config());
    build::start();
    let clocks = Clocks::start(
        ble::MpslParts {
            rtc0: p.RTC0,
            timer0: p.TIMER0,
            temp: p.TEMP,
            ppi19: p.PPI_CH19,
            ppi30: p.PPI_CH30,
            ppi31: p.PPI_CH31,
        },
        p.RNG.reborrow(),
    );
    let board = bark_board::take_board!(p);
    let hex = start_usb_and_log(spawner, board.usbd);
    let protection = bark_parts::start::banner(
        IMAGE,
        core::str::from_utf8(hex).expect("hex digits are ASCII"),
    );
    boot::note(|f| f.protection = Some(protection));
    log_lfclk(clocks.lf_found);
    bark_parts::start::causes(cause, previous_panic, previous_fault);
    boot::note(|f| f.reset = Some(cause));
    spawner.spawn(touch_task().expect("spawned once"));
    // After the 32.768 kHz clock's probe, as the watchdog holds the clock;
    // the node's loop feeds it (`node::run`).
    update::fed_by_loop(update::watchdog(p.WDT));
    let battery = bark_parts::battery::Battery::new(embassy_nrf::saadc::Saadc::new(
        p.SAADC,
        Irqs,
        bark_parts::battery::Battery::config(),
        [bark_parts::battery::Battery::channel(board.battery.adc)],
    ));

    let chip = NodeChip {
        sdc: nrf_sdc::Peripherals::new(
            p.PPI_CH17, p.PPI_CH18, p.PPI_CH20, p.PPI_CH21, p.PPI_CH22, p.PPI_CH23, p.PPI_CH24,
            p.PPI_CH25, p.PPI_CH26, p.PPI_CH27, p.PPI_CH28, p.PPI_CH29,
        ),
        nvmc: p.NVMC,
        rng: p.RNG,
        gps: gps::Parts {
            uarte: p.UARTE1,
            timer: p.TIMER2,
            ppi0: p.PPI_CH0,
            ppi1: p.PPI_CH1,
            pins: board.gps,
        },
        spi2: p.SPI2,
        twispi1: p.TWISPI1,
    };
    let parts = NodeBoard {
        radio: board.radio,
        power: board.power,
        flash: board.flash,
        eink: board.eink,
        green: board.leds.green,
        user: board.buttons.user,
        i2c: board.i2c,
    };
    start_node(spawner, clocks, chip, parts, battery, hex, reset);
}

/// What the reset that began this boot left, taken first thing at boot.
struct Reset {
    /// Its causes.
    cause: bark_fw_logic::reset::Cause,
    /// What the RAM kept across it.
    kept: bark_fw_logic::kept::Kept,
}

/// The chip's configuration (`bark_parts::start::chip_config`), with every
/// interrupt of ours below the MPSL's radio timing.
fn chip_config() -> Config {
    // USBD needs the 32 MHz crystal oscillator running (nRF52840 Product
    // Specification, USBD chapter). The MPSL owns the clock, starts the
    // crystal for its radio, and holds it while asked to, on USB
    // (`blink`).
    let mut config = bark_parts::start::chip_config(HfclkSource::Internal);
    config.gpiote_interrupt_priority = APP_PRIORITY;
    config.time_interrupt_priority = APP_PRIORITY;
    use embassy_nrf::interrupt::{Interrupt, InterruptExt as _};
    for irq in [
        Interrupt::USBD,
        Interrupt::SPI2,
        Interrupt::TWISPI1,
        Interrupt::SAADC,
        Interrupt::UARTE1,
    ] {
        irq.set_priority(APP_PRIORITY);
    }
    config
}

/// The node build's clocks: the 32.768 kHz clock's source found, the MPSL
/// started on it, and the core's seed.
struct Clocks {
    lf_found: lfclk::Found,
    mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
    seed: u64,
}

impl Clocks {
    fn start(parts: ble::MpslParts, rng: embassy_nrf::Peri<'_, peripherals::RNG>) -> Clocks {
        // The 32.768 kHz clock's source, before the MPSL takes the clock. The
        // embassy clock, on RTC1, stands still while the crystal starts, up to
        // `lfclk::START_MS`, so the wait counts the CPU's cycles.
        let lf_found = lfclk::probe(&mut bark_board::Cycles);
        boot::note(|f| f.lfclk = Some(lf_found));
        let mpsl = ble::mpsl(parts, lf_found.source);
        // The core's seed, before the controller takes the generator.
        let seed = embassy_nrf::rng::Rng::new_blocking(rng).blocking_next_u64();
        Clocks {
            lf_found,
            mpsl,
            seed,
        }
    }
}

/// The USB device with one CDC-ACM interface carrying the log, and the
/// log, each in a task of its own; the ID as twelve hex digits, which the
/// device gives as its serial number.
fn start_usb_and_log(
    spawner: Spawner,
    usbd: embassy_nrf::Peri<'static, peripherals::USBD>,
) -> &'static [u8; 2 * NodeId::LEN] {
    // The ID as the USB serial number, so that the host names each board's
    // port by it (`/dev/serial/by-id/`). The descriptor is read for as
    // long as the device runs.
    static SERIAL: static_cell::StaticCell<[u8; 2 * NodeId::LEN]> = static_cell::StaticCell::new();
    let hex: &'static [u8; 2 * NodeId::LEN] = SERIAL.init(bark_parts::id::node_id_hex());
    let serial = core::str::from_utf8(hex).expect("hex digits are ASCII");

    // Its buffers live in a static, since the device runs in a task of its
    // own for as long as the firmware runs.
    static USB: static_cell::StaticCell<bark_parts::usb::Parts> = static_cell::StaticCell::new();
    let parts = USB.init(bark_parts::usb::Parts::new());
    let (device, class) = bark_parts::usb::build(usbd, Irqs, serial, parts);
    spawner.spawn(usb_device(device).expect("spawned once"));

    // The global logger, installed now; its task drains it to the host
    // once the device is configured, which a host that reads only while
    // the port is open sees as lines waiting at the open, and feeds what
    // the host sends to the bench build.
    if log::set_logger(&Log).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    spawner.spawn(log_sink(class).expect("spawned once"));
    hex
}

/// The 32.768 kHz clock's source and how it got there, so that one boot
/// says whether the crystal runs (`bark_image::lfclk`).
fn log_lfclk(found: lfclk::Found) {
    use lfclk::Source::{Crystal, Rc};
    match (found.source, found.started_ms, found.held) {
        (Crystal, Some(ms), Some(Rc)) => log::info!(
            "lfclk: crystal, started in {} ms, moved from the RC oscillator the watchdog held",
            ms
        ),
        (Crystal, Some(ms), _) => log::info!("lfclk: crystal, started in {} ms", ms),
        (Crystal, None, _) => log::info!("lfclk: crystal, already running under the watchdog"),
        (Rc, _, None) => log::warn!("lfclk: no crystal started; RC oscillator, calibrated"),
        (Rc, _, Some(_)) => {
            log::warn!("lfclk: no crystal started under the watchdog; RC oscillator, calibrated")
        }
    }
}

/// What the node takes of the chip beside the board's pins and its
/// clocks.
struct NodeChip {
    sdc: nrf_sdc::Peripherals<'static>,
    nvmc: embassy_nrf::Peri<'static, peripherals::NVMC>,
    rng: embassy_nrf::Peri<'static, peripherals::RNG>,
    gps: gps::Parts,
    spi2: embassy_nrf::Peri<'static, peripherals::SPI2>,
    twispi1: embassy_nrf::Peri<'static, peripherals::TWISPI1>,
}

/// The board's pins the node's tasks take.
struct NodeBoard {
    radio: bark_board::Radio,
    power: bark_board::Power,
    flash: bark_board::Flash,
    eink: bark_board::Eink,
    green: embassy_nrf::Peri<'static, peripherals::P1_01>,
    user: embassy_nrf::Peri<'static, peripherals::P1_10>,
    i2c: bark_board::I2c,
}

/// The node: every long-lived part a task of its own, so that none passes
/// through the main task's stack frame, and the main task ends here. In
/// order: the LED and the MPSL; the flashes; the phone link, the update
/// over the mesh and the trial; the stored state read; the mailbox's
/// writes; the core built; the store, the GPS, the radio and the core;
/// the screen and the button.
fn start_node(
    spawner: Spawner,
    clocks: Clocks,
    chip: NodeChip,
    board: NodeBoard,
    battery: bark_parts::battery::Battery<'static>,
    hex: &'static [u8; 2 * NodeId::LEN],
    reset: Reset,
) {
    let mpsl = clocks.mpsl;
    // Statics that start as zero bytes, set before any task reads them.
    update::mesh::init();
    ble::init();
    spawner.spawn(blink(board.green, mpsl).expect("spawned once"));
    spawner.spawn(mpsl_task(mpsl).expect("spawned once"));
    let (internal, shared) = flashes(mpsl, chip.nvmc);
    spawner
        .spawn(phone(spawner, chip.sdc, chip.rng, mpsl, internal, shared).expect("spawned once"));
    spawner.spawn(mesh(shared, internal).expect("spawned once"));
    spawner.spawn(trial(internal).expect("spawned once"));
    let (store, stored, offset_min) = read_stored(internal);
    // The mailbox's writes (`mailbox.rs`); the mailbox opens once the
    // radio has raised the rail its ring's flash is on (`node_radio`).
    spawner.spawn(mailbox::run().expect("spawned once"));
    utc::init(utc::ppm(clocks.lf_found.source), offset_min);
    let core_stored = node::as_built(stored.map(|s| s.core));
    let config = node::config(core_stored, reset.cause);
    let cell = node::cell(stored.map(|s| s.battery), core_stored.map(|s| s.role));
    let core = node::core(config, clocks.seed);
    // Its flash writes in a task of their own (`store.rs`).
    spawner.spawn(store::run(store).expect("spawned once"));
    // Its own task, so that its UART's bytes wake nothing else.
    spawner.spawn(gps::run(chip.gps).expect("spawned once"));
    // Its own task, so that its polls never hold the radio; it waits for
    // the rail, which the radio's task raises.
    spawner.spawn(clock_chip(board.i2c).expect("spawned once"));
    spawner.spawn(
        node_radio(NodeRadio {
            radio: board.radio,
            power: board.power,
            flash: board.flash,
            spi: chip.spi2,
            mpsl,
            shared,
            battery,
            cell,
            core,
            config,
            reset: reset.cause,
            mark: reset.kept.mark,
            bucket: reset.kept.bucket,
            loader: reset.kept.loader,
        })
        .expect("spawned once"),
    );
    // After the radio's task, which raises the switched rail first thing.
    let fixed = bark_screen::Fixed {
        id: hex,
        image: IMAGE,
        version: update::BARK_IMAGE_VERSION,
        discharge_bench: build::DISCHARGE_BENCH,
    };
    spawner.spawn(screen(board.eink, chip.twispi1, fixed).expect("spawned once"));
    spawner.spawn(user_button(board.user).expect("spawned once"));
}

/// The node's flash: the stored state through the MPSL's timeslots
/// (`store.rs`), and the update's start through the NVMC driver directly,
/// which runs once at boot before the BLE controller starts
/// (`ble::MAY_START`); a gathered image's later confirmation goes through
/// the timeslots (`update::trial`).
fn flashes(
    mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
    nvmc: embassy_nrf::Peri<'static, peripherals::NVMC>,
) -> (&'static store::SharedFlash, &'static update::Flash) {
    let mpsl_flash = nrf_mpsl::Flash::take(mpsl, nvmc);
    // SAFETY: a second handle on the NVMC, which writes only in
    // `update::started`, before the controller starts and so before
    // anything writes through the MPSL: the core asks to store only once
    // the node runs, after `update::started`. The phone link's update
    // reads through it, which the NVMC serves as any read of flash.
    let shared = update::flash(embassy_nrf::nvmc::Nvmc::new(unsafe {
        embassy_nrf::peripherals::NVMC::steal()
    }));
    (store::shared(mpsl_flash), shared)
}

/// The stored state: the store's page opened, the phones' records handed
/// to the phone link and the stored record to the store; the flash, the
/// record and the UTC offset returned to the boot.
fn read_stored(
    internal: &'static store::SharedFlash,
) -> (store::Flash, Option<bark_node::store::Stored>, Option<i16>) {
    let (flash, kept) = store::Flash::open(internal);
    phones::init(kept.phones.phones());
    store::kept(kept.stored);
    (flash, kept.stored, kept.offset_min)
}

type UsbDriver = bark_parts::usb::Driver;

/// The log (`bark_parts::usb_log`).
pub static LOGGER: usb_log::Logger<usb_log::Stamped, { build::LOG_RING }> = usb_log::Logger::new();

/// The global logger: [`LOGGER`], its time counted as the log's in the
/// bench build's longest poll.
struct Log;

impl log::Log for Log {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        LOGGER.enabled(metadata)
    }

    fn log(&self, record: &log::Record<'_>) {
        during("log", || LOGGER.log(record))
    }

    fn flush(&self) {}
}

/// The USB device.
#[embassy_executor::task]
async fn usb_device(mut device: embassy_usb::UsbDevice<'static, UsbDriver>) {
    build::timed(Task::Usb, device.run()).await
}

/// The log, to the host, and what the host types: commands for the bench
/// build, nothing to any other.
#[embassy_executor::task]
async fn log_sink(class: CdcAcmClass<'static, UsbDriver>) {
    build::timed(Task::Log, LOGGER.run(class, build::host_input)).await
}

/// The bootloader from the serial port (`bark_parts::touch`).
#[embassy_executor::task]
async fn touch_task() {
    build::timed(Task::Touch, bark_parts::touch::run()).await
}

/// The LED and the crystal while on USB (`bark_parts::power::on_usb_only`):
/// the crystal is asked of the MPSL, which owns the clock (`ble/`).
#[embassy_executor::task]
async fn blink(
    pin: embassy_nrf::Peri<'static, peripherals::P1_01>,
    mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
) {
    let hold = async || mpsl.request_hfclk().await.ok();
    build::timed(Task::Led, bark_parts::power::on_usb_only(pin, hold)).await
}

/// The MPSL's own work (`ble/`).
#[embassy_executor::task]
async fn mpsl_task(mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>) {
    build::timed(Task::Mpsl, mpsl.run()).await
}

/// The phone link: the controller once the image has confirmed itself
/// (`ble::MAY_START`), and the host and the service over it (`ble/`).
#[embassy_executor::task]
async fn phone(
    spawner: Spawner,
    parts: nrf_sdc::Peripherals<'static>,
    rng: embassy_nrf::Peri<'static, peripherals::RNG>,
    mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
    internal: &'static store::SharedFlash,
    flash: &'static update::Flash,
) {
    ble::MAY_START.wait().await;
    match ble::controller(parts, rng, mpsl) {
        Ok(c) => build::timed(Task::Phone, ble::run(spawner, c, internal, flash)).await,
        // An nRF errno, negated (`nrf_mpsl::Error`).
        Err(e) => log::error!("ble: controller {}", i32::from(e)),
    }
}

/// The update over the mesh (`update::mesh`).
#[embassy_executor::task]
async fn mesh(flash: &'static update::Flash, internal: &'static store::SharedFlash) {
    build::timed(Task::Update, update::mesh::run(flash, internal)).await
}

/// The board's clock chip (`clock_chip.rs`).
#[embassy_executor::task]
async fn clock_chip(i2c: bark_board::I2c) {
    build::timed(Task::ClockChip, clock_chip::run(i2c)).await
}

/// A gathered image's trial (`update::trial`).
#[embassy_executor::task]
async fn trial(internal: &'static store::SharedFlash) {
    build::timed(Task::Trial, update::trial(internal)).await
}

/// What the radio's task takes.
struct NodeRadio {
    radio: bark_board::Radio,
    power: bark_board::Power,
    flash: bark_board::Flash,
    spi: embassy_nrf::Peri<'static, peripherals::SPI2>,
    mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
    shared: &'static update::Flash,
    battery: bark_parts::battery::Battery<'static>,
    cell: node::Cell,
    core: &'static mut bark_proto::Node,
    config: bark_proto::Config,
    /// The causes of the reset that began this boot.
    reset: bark_fw_logic::reset::Cause,
    /// The µs from taking what a reboot keeps to the reset, if this boot
    /// follows the reset the node asked for.
    mark: Option<u32>,
    /// The duty bucket's level kept, µs, negative for a debt, if the
    /// reset kept it.
    bucket: Option<i32>,
    /// The loader's passes beyond the one swap or swap back since an
    /// image last ran, if any (`bark_image::kept::Word::Loader`).
    loader: Option<u32>,
}

/// The radio and the core on it: the radio up, the external flash found
/// and in deep power-down (`ext_flash.rs`), the mailbox opened on it
/// (`mailbox.rs`), the image confirmed, the phone link let start, and the
/// driver's loop (`node.rs`).
#[embassy_executor::task]
async fn node_radio(n: NodeRadio) {
    let clock = clock::Clock;
    // Where the radio's self-check reads the channel at boot: the home
    // channel if one is stored, else the first.
    let channel = n
        .config
        .node
        .stored
        .map_or(bark_proto::Channel::new(0).expect("in the plan"), |s| {
            s.home
        });
    let t0 = clock.now();
    match bark_parts::radio::boot(
        n.radio,
        n.power,
        n.spi,
        Irqs,
        radio::Thermometer(n.mpsl),
        &clock,
        channel,
        radio::SYNC_WORD,
    )
    .await
    {
        Ok(radio) => {
            bark_parts::radio::log_up(&radio, clock.since(t0));
            ext_flash::init(n.flash);
            mailbox::open();
            let boot = update::started(n.shared, n.loader.is_some());
            // Full unless kept (spec "Duty cycle cap").
            if let Some(us) = n.bucket {
                n.core.set_bucket(i64::from(us), clock::core_now());
                log::info!("radio: the duty bucket holds {} ms, as kept", us / 1000);
            }
            // After a swap back the mark bounds nothing: the loader may
            // have swapped the new image in and back in one boot, a copy
            // gone wrong (`bark_image::boot::Boot::BadCopy`), the new
            // image never started to take the mark. The time away is then
            // known only from the clock chip.
            let mark = n.mark.filter(|_| !boot.back);
            if let Some(passes) = n.loader {
                log::warn!(
                    "boot: the loader passed {} more times; the time away is known only from the clock chip",
                    passes
                );
            }
            let back = tables::Back::read(n.reset, boot.swapped, mark, n.loader).await;
            let awaits = back.as_ref().is_some_and(tables::Back::awaits);
            clock_chip::start(clock_chip::Start { awaits });
            // A reboot the node closed for is measured on the clock chip
            // before the core's first event: about a second and a half,
            // at most 3.03 s (`docs/node.md`, "Where it runs"). The time
            // away is measured to after the wait, and a relay's kept slot
            // that fell within it is skipped, never sent early or late
            // (`bark-proto`, `relay/back.rs`, `Node::first_slot_kept`).
            let c2 = match awaits {
                true => clock_chip::reading().await,
                false => None,
            };
            // The loop's, held here so that one copy lies in this task's
            // future, not one in each of the two futures.
            let mut kept = node::Kept {
                carry: carry::Carry::new(),
                app: bark_node::app::App::new(),
            };
            tables::Back::give(back, n.core, c2, &mut kept).await;
            let node = node::Static {
                core: n.core,
                cell: n.cell,
                deaf: boot.deaf,
            };
            node::run(
                node, radio, n.battery, &mut kept, &n.config, &clock, n.shared,
            )
            .await;
        }
        // Without a radio USB and the log keep running so the error can be
        // read, and the phone link still comes up, so the node can be found,
        // with the phones' records but without the ring.
        Err(e) => {
            log::error!("radio init failed: {}", e);
            // The image is never kept, which the mesh's update waits for.
            update::mesh::never_runs();
            mailbox::open();
            ble::MAY_START.signal(());
        }
    }
}

/// The node's screen (`display::run`).
#[embassy_executor::task]
async fn screen(
    pins: bark_board::Eink,
    spim: embassy_nrf::Peri<'static, peripherals::TWISPI1>,
    fixed: bark_screen::Fixed<'static>,
) {
    build::timed(Task::Screen, display::run(pins, spim, Irqs, fixed)).await
}

/// The user button (`button.rs`).
#[embassy_executor::task]
async fn user_button(pin: embassy_nrf::Peri<'static, peripherals::P1_10>) {
    build::timed(Task::Button, button::run(pin)).await
}
