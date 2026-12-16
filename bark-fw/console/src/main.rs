//! The bring-up measurement console for the LILYGO T-Echo
//! (`console.rs`; `../README.md`, "Console"): in place of the node, it
//! takes commands on the USB serial port and drives the radio, the
//! flashes and the battery's reading one measurement at a time. It runs
//! no protocol core and no phone link, and keeps the GPS in standby.
//! Built with `BARK_SURVEY=<channel>` it is a survey's beacon.
//!
//! What it shares with the node is `bark_parts`.

#![no_std]
#![no_main]

mod clock;
mod clock_chip;
mod console;
mod discharge;
mod radio;
mod rail_fall;
mod update;

use core::fmt::Write as _;

use bark_parts::{fault, start, usb_log};
use bark_proto::NodeId;
use embassy_executor::Spawner;
use embassy_futures::join::join3;
use embassy_nrf::config::HfclkSource;
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::usb::vbus_detect;
use embassy_nrf::{bind_interrupts, peripherals, spim, usb};
use embassy_usb::class::cdc_acm::CdcAcmClass;
// The critical section the node runs under, linked for that alone.
use nrf_mpsl as _;
use panic_persist as _;

bind_interrupts!(struct Irqs {
    USBD => usb::InterruptHandler<peripherals::USBD>;
    CLOCK_POWER => vbus_detect::InterruptHandler, bark_parts::power::InterruptHandler;
    SPI2 => spim::InterruptHandler<peripherals::SPI2>;
    TWISPI1 => spim::InterruptHandler<peripherals::TWISPI1>;
    SAADC => embassy_nrf::saadc::InterruptHandler;
    TEMP => embassy_nrf::temp::InterruptHandler;
});

/// Which image this is, for the display and the log.
const IMAGE: &str = match (console::SURVEY, console::QUIET) {
    (None, _) => "console",
    (Some(_), false) => "survey",
    (Some(_), true) => "quiet survey",
};

// Taking every boot for a person's is a node image's: the console has
// no core to tell, and would ignore it.
const _: () = assert!(
    option_env!("BARK_PERSON_BOOT").is_none(),
    "BARK_PERSON_BOOT is a node image's, not the console's"
);

/// The boot picture: the ID in two rows of six digits, large, then the
/// image and its version.
fn boot_picture(hex: &[u8; 2 * NodeId::LEN]) -> bark_screen::Picture {
    // Twelve 5-pixel glyphs with a column between, at 2 pixels each, span
    // 142 of the 200 columns: the largest the whole ID fits on one row,
    // which reads as one word.
    const ID_SCALE: usize = 2;
    const TEXT_SCALE: usize = 2;
    const TOP: usize = 60;
    let mut picture = bark_screen::Picture::white();
    let mut y = TOP;
    picture.text(hex, ID_SCALE, y);
    y += bark_screen::line_height(ID_SCALE);
    y += bark_screen::line_height(TEXT_SCALE) / 2;
    picture.text(IMAGE.as_bytes(), TEXT_SCALE, y);
    y += bark_screen::line_height(TEXT_SCALE);
    let mut line = bark_screen::Line::<32>::new();
    let _ = write!(line, "V{}", bark_parts::update::BARK_IMAGE_VERSION);
    if let Some(ch) = console::SURVEY {
        let _ = write!(line, " CH{}", ch.index());
    }
    picture.text(line.bytes(), TEXT_SCALE, y);
    picture
}

/// The log (`bark_parts::usb_log`).
static LOGGER: usb_log::Logger<Line, { usb_log::RING }> = usb_log::Logger::new();

/// Waits until the log has room for a whole line (`usb_log::Logger::room`).
async fn log_room() {
    LOGGER.room().await
}

/// One log line as the host reads it, before its line end: the host's own
/// command echoed, or the line every build writes.
struct Line;

impl usb_log::Format for Line {
    fn line(record: &log::Record<'_>, line: &mut bark_driver::record::Line<{ usb_log::RECORD }>) {
        if record.target() == console::ECHO {
            let _ = write!(line, "> {}", record.args());
            return;
        }
        usb_log::stamped(record, line)
    }
}

/// The console keeps its one-shot structure in the main task: it holds no
/// relay, and its frame is small.
#[embassy_executor::main]
async fn main(spawner: Spawner) {
    start::cache();
    // Read before anything else can panic or fault and overwrite them.
    let previous_panic = panic_persist::get_panic_message_utf8();
    let previous_fault = fault::previous();
    let reset = fault::read_cause();
    // The loader counts its passes since an image last ran, and spaces its
    // tries by the count (`bark_image::kept::acts`): this one runs.
    let loader = bark_parts::kept::take(bark_fw_logic::kept::Word::Loader);
    // USBD needs the 32 MHz crystal oscillator running (nRF52840 Product
    // Specification, USBD chapter), and the stopwatch counts it
    // (`clock.rs`): started here, for good. A survey's runs only while on
    // USB, as a node's does ([`Crystal`]).
    let hfclk = match console::SURVEY {
        None => HfclkSource::ExternalXtal,
        Some(_) => HfclkSource::Internal,
    };
    let p = embassy_nrf::init(start::chip_config(hfclk));
    let mut board = bark_board::take_board!(p);
    // The 32.768 kHz clock on the crystal if it starts, as the node's
    // (`bark-fw/src/main.rs`), so that the embassy clock is the node's.
    // It stands still while the crystal starts, so the wait counts the
    // CPU's cycles.
    let lf_found = bark_image::lfclk::probe(&mut bark_board::Cycles);
    // The stopwatch and the clock chip's probe first, so that a mark kept
    // across the reset is met as close to the boot's start as can be
    // (`clock_chip.rs`).
    let clock = clock::Clock::new(console::SURVEY.is_none().then_some(p.TIMER1));
    clock_chip::rail_up(&mut board.power);
    let clock_chip = clock_chip::ClockChip::new(board.i2c, &clock);
    // The GPS rests in standby, its WAKEUP line low, as a node's does while
    // its core wants no fix (`src/gps.rs`): left floating, the receiver
    // may run, drawing tens of mA beside the radio. Held for good.
    let _gps_standby = Output::new(board.gps.standby, Level::Low, OutputDrive::Standard);

    // The ID as the USB serial number, so that the host names each board's
    // port by it (`/dev/serial/by-id/`). The descriptor is read for as
    // long as the device runs.
    static SERIAL: static_cell::StaticCell<[u8; 2 * NodeId::LEN]> = static_cell::StaticCell::new();
    let hex: &'static [u8; 2 * NodeId::LEN] = SERIAL.init(bark_parts::id::node_id_hex());
    let serial = core::str::from_utf8(hex).expect("hex digits are ASCII");
    static USB: static_cell::StaticCell<bark_parts::usb::Parts> = static_cell::StaticCell::new();
    let parts = USB.init(bark_parts::usb::Parts::new());
    let (device, class) = bark_parts::usb::build(board.usbd, Irqs, serial, parts);
    spawner.spawn(usb_device(device).expect("spawned once"));
    // The global logger, installed now; its task drains it to the host
    // once the device is configured, and feeds what the host sends to the
    // console.
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    spawner.spawn(log_sink(class).expect("spawned once"));

    start::banner(IMAGE, serial);
    start::causes(reset, previous_panic, previous_fault);
    log_lfclk(lf_found);
    clock_chip.log_boot();
    spawner.spawn(touch_task().expect("spawned once"));
    let dog = bark_parts::update::watchdog(p.WDT);
    spawner.spawn(watchdog(dog).expect("spawned once"));
    let battery = bark_parts::battery::Battery::new(embassy_nrf::saadc::Saadc::new(
        p.SAADC,
        Irqs,
        bark_parts::battery::Battery::config(),
        [bark_parts::battery::Battery::channel(board.battery.adc)],
    ));

    let shared = bark_parts::update::flash(embassy_nrf::nvmc::Nvmc::new(p.NVMC));
    let external = update::external();
    let mut lines = console::Lines::new();
    let channel = console::SURVEY.unwrap_or(bark_proto::Channel::new(0).expect("in the plan"));
    let flash = board.flash;
    let radio_task = async {
        let t0 = clock.now();
        match bark_parts::radio::boot(
            board.radio,
            board.power,
            p.SPI2,
            Irqs,
            radio::Thermometer(embassy_nrf::temp::Temp::new(p.TEMP, Irqs)),
            &clock,
            channel,
            bark_parts::radio::SYNC_WORD,
        )
        .await
        {
            Ok(radio) => {
                bark_parts::radio::log_up(&radio, clock.since(t0));
                bark_parts::ext_flash::init(flash);
                update::started(shared, loader.is_some());
                console::Console::new(radio, &clock, battery, shared, external, clock_chip, reset)
                    .run(&mut lines)
                    .await;
            }
            // Without a radio there is nothing to measure; USB and the
            // log keep running so the error can be read.
            Err(e) => log::error!("radio init failed: {}", e),
        }
    };
    let picture = boot_picture(hex);
    // After the radio's future, which raises the switched rail first
    // thing.
    // Shown once, and the panel left asleep with it, for good.
    let shown = async {
        let mut screen = bark_parts::display::Screen::new(board.eink, p.TWISPI1, Irqs).await;
        screen.draw(&picture).await;
        core::future::pending::<()>().await
    };
    // The LED and the crystal while on USB.
    let led = bark_parts::power::on_usb_only(board.leds.green, async || Some(Crystal::hold()));
    join3(led, radio_task, shown).await;
}

/// The 32 MHz crystal held while on USB, which USBD needs. The console's
/// runs for good from boot, for its stopwatch (`clock.rs`); a survey's is
/// started here and stopped when USB goes, as a node's is, so that on its
/// cell the high-frequency clock is the internal oscillator, started only
/// while something needs it (`../README.md`, "The current on battery").
struct Crystal;

impl Crystal {
    fn hold() -> Crystal {
        if console::SURVEY.is_some() {
            let clock = embassy_nrf::pac::CLOCK;
            clock.events_hfclkstarted().write_value(0);
            clock.tasks_hfclkstart().write_value(1);
            while clock.events_hfclkstarted().read() == 0 {}
        }
        Crystal
    }
}

impl Drop for Crystal {
    fn drop(&mut self) {
        if console::SURVEY.is_some() {
            embassy_nrf::pac::CLOCK.tasks_hfclkstop().write_value(1);
        }
    }
}

/// The 32.768 kHz clock's source, as the node logs it; with no radio
/// stack to calibrate it, the RC oscillator runs uncalibrated here.
fn log_lfclk(found: bark_image::lfclk::Found) {
    use bark_image::lfclk::Source::{Crystal, Rc};
    match (found.source, found.started_ms) {
        (Crystal, Some(ms)) => log::info!("lfclk: crystal, started in {} ms", ms),
        (Crystal, None) => log::info!("lfclk: crystal, already running under the watchdog"),
        (Rc, _) => log::warn!("lfclk: no crystal started; RC oscillator, uncalibrated"),
    }
}

/// The USB device.
#[embassy_executor::task]
async fn usb_device(mut device: embassy_usb::UsbDevice<'static, bark_parts::usb::Driver>) {
    device.run().await
}

/// The log, to the host, and what the host types, the console's commands.
#[embassy_executor::task]
async fn log_sink(class: CdcAcmClass<'static, bark_parts::usb::Driver>) {
    LOGGER.run(class, console::host_input).await
}

/// The bootloader from the serial port (`bark_parts::touch`).
#[embassy_executor::task]
async fn touch_task() {
    bark_parts::touch::run().await
}

/// The watchdog's feeding (`bark_parts::update::feed`).
#[embassy_executor::task]
async fn watchdog(dog: bark_parts::update::Watchdog) {
    bark_parts::update::feed(dog).await
}
