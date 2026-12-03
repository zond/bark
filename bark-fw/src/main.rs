//! bark firmware for the LILYGO T-Echo.
//!
//! Blinks the green LED at 1 Hz while on USB, logs over USB CDC-ACM,
//! shows the node ID and the image on the e-paper (`display.rs`), powers
//! up the SX1262 at bark's modulation and runs the protocol core on it
//! (`node.rs`), a relay on USB and on battery what its motion and its
//! battery make it (`power.rs`), or with the `console` feature the
//! bring-up measurement console (`console.rs`) on the serial port. Reads
//! the battery (`bark_parts::battery`).
//! The node build runs the phone link (`ble.rs`) and the GPS (`gps.rs`);
//! with the `bench` feature it takes the bench's commands (`bench.rs`).

#![no_std]
#![no_main]

/// The future `run`, each of its polls timed as `timing::$task`'s in the
/// bench build (`timing.rs`), as it is in others.
macro_rules! timed {
    ($task:ident, $run:expr) => {{
        #[cfg(feature = "bench")]
        let run = crate::timing::timed(&crate::timing::$task, $run);
        #[cfg(not(feature = "bench"))]
        let run = $run;
        run
    }};
}

#[cfg(feature = "bench")]
mod bench;
#[cfg(not(feature = "console"))]
mod ble;
#[cfg(not(feature = "console"))]
mod boot;
#[cfg(not(feature = "console"))]
mod button;
#[cfg(not(feature = "console"))]
mod carry;
mod clock;
#[cfg(feature = "console")]
mod console;
mod discharge;
mod display;
mod ext_flash;
mod fault;
#[cfg(not(feature = "console"))]
mod gps;
#[cfg(not(feature = "console"))]
mod mailbox;
#[cfg(not(feature = "console"))]
mod node;
#[cfg(not(feature = "console"))]
mod phones;
#[cfg(not(feature = "console"))]
mod power;
mod radio;
#[cfg(not(feature = "console"))]
mod stack;
#[cfg(not(feature = "console"))]
mod store;
#[cfg(not(feature = "console"))]
mod tables;
#[cfg(feature = "bench")]
mod timing;
#[cfg(not(feature = "console"))]
mod turn;
mod update;
mod usb_log;
#[cfg(not(feature = "console"))]
mod utc;

#[cfg(feature = "console")]
use core::fmt::Write as _;

use bark_image::lfclk;
use bark_proto::NodeId;
use embassy_executor::Spawner;
#[cfg(feature = "console")]
use embassy_futures::join::join3;
use embassy_nrf::config::{Config, HfclkSource, LfclkSource};
use embassy_nrf::usb::vbus_detect::{self, HardwareVbusDetect};
use embassy_nrf::{bind_interrupts, peripherals, spim, usb};
use embassy_time::Instant;
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use panic_persist as _;
// The critical section, in both builds: it masks every interrupt but the
// MPSL's radio timing (`ble.rs`); the console links it for that alone.
use nrf_mpsl as _;

#[cfg(feature = "console")]
bind_interrupts!(struct Irqs {
    USBD => usb::InterruptHandler<peripherals::USBD>;
    CLOCK_POWER => vbus_detect::InterruptHandler, bark_parts::power::InterruptHandler;
    SPI2 => spim::InterruptHandler<peripherals::SPI2>;
    TWISPI1 => spim::InterruptHandler<peripherals::TWISPI1>;
    SAADC => embassy_nrf::saadc::InterruptHandler;
    TEMP => embassy_nrf::temp::InterruptHandler;
});

/// Where the task being polled is, for the bench build's longest poll
/// (`timing::at`); nothing in other builds.
#[inline(always)]
pub fn at(_place: &'static str) {
    #[cfg(feature = "bench")]
    timing::at(_place);
}

/// `f`, its time counted at `place` in the bench build's longest poll,
/// and the task back where it was after.
#[inline(always)]
pub fn during<R>(_place: &'static str, f: impl FnOnce() -> R) -> R {
    #[cfg(feature = "bench")]
    let was = timing::place();
    #[cfg(feature = "bench")]
    timing::at(_place);
    let r = f();
    #[cfg(feature = "bench")]
    timing::at(was);
    r
}

// The MPSL's interrupts beside ours (`ble.rs`); TEMP is the MPSL's. The
// bench build times each (`timing.rs`).
#[cfg(not(feature = "console"))]
bind_interrupts!(struct Irqs {
    USBD => #[cfg(feature = "bench")] timing::Enter, usb::InterruptHandler<peripherals::USBD>, #[cfg(feature = "bench")] timing::Leave;
    CLOCK_POWER => #[cfg(feature = "bench")] timing::Enter, vbus_detect::InterruptHandler, bark_parts::power::InterruptHandler, power::Changed, nrf_mpsl::ClockInterruptHandler, #[cfg(feature = "bench")] timing::Leave;
    SPI2 => #[cfg(feature = "bench")] timing::Enter, spim::InterruptHandler<peripherals::SPI2>, #[cfg(feature = "bench")] timing::Leave;
    TWISPI1 => #[cfg(feature = "bench")] timing::Enter, spim::InterruptHandler<peripherals::TWISPI1>, #[cfg(feature = "bench")] timing::Leave;
    SAADC => #[cfg(feature = "bench")] timing::Enter, embassy_nrf::saadc::InterruptHandler, #[cfg(feature = "bench")] timing::Leave;
    EGU0_SWI0 => #[cfg(feature = "bench")] timing::Enter, nrf_mpsl::LowPrioInterruptHandler, #[cfg(feature = "bench")] timing::Leave;
    RADIO => #[cfg(feature = "bench")] timing::Enter, nrf_mpsl::HighPrioInterruptHandler, #[cfg(feature = "bench")] timing::Leave;
    TIMER0 => #[cfg(feature = "bench")] timing::Enter, nrf_mpsl::HighPrioInterruptHandler, #[cfg(feature = "bench")] timing::Leave;
    RTC0 => #[cfg(feature = "bench")] timing::Enter, nrf_mpsl::HighPrioInterruptHandler, #[cfg(feature = "bench")] timing::Leave;
    UARTE1 => #[cfg(feature = "bench")] timing::Enter, embassy_nrf::uarte::InterruptHandler<peripherals::UARTE1>, #[cfg(feature = "bench")] timing::Leave;
});

/// The priority of every interrupt of ours in the node build: below the
/// MPSL's radio timing at 0, whose deadlines nothing may delay
/// (`ble.rs`), and above its low-priority work at 4.
#[cfg(not(feature = "console"))]
const APP_PRIORITY: embassy_nrf::interrupt::Priority = embassy_nrf::interrupt::Priority::P2;

/// USB vendor ID of pid.codes, the open-source VID registry.
const USB_VID: u16 = 0x1209;
/// pid.codes test PID 0x0001, "reserved for use in private testing"; it must
/// not ship on a distributed device. Register a bark PID before that.
const USB_PID: u16 = 0x0001;

/// Full-speed bulk and control endpoint size (USB 2.0 §5.5.3, §5.8.3).
const USB_PACKET: u16 = 64;

/// Which image this is, for the display and the log.
#[cfg(feature = "console")]
const IMAGE: &str = match console::SURVEY {
    None => "console",
    Some(_) => "survey",
};
#[cfg(not(feature = "console"))]
const IMAGE: &str = "node";

/// Built with `BARK_BENCH_ONLY=1`: an image for the bench alone, which
/// takes images signed by the bench key (`build.rs`) and allows the
/// bench's own build switches and commands.
/// Any other value fails the build rather than guess.
pub const BENCH_ONLY: bool = match option_env!("BARK_BENCH_ONLY") {
    None => false,
    Some(v) => {
        assert!(
            matches!(v.as_bytes(), b"1"),
            "BARK_BENCH_ONLY is 1 or unset"
        );
        true
    }
};

/// [`BENCH_ONLY`] as `scripts/uf2.py` reads it from the ELF: it packs a
/// bench loader only with a bench-only image.
#[used]
#[no_mangle]
pub static BARK_BENCH_ONLY: u32 = BENCH_ONLY as u32;

// A survey is a console; set for a node build the variable would be
// ignored, and the board would not do what was asked of it.
#[cfg(not(feature = "console"))]
const _: () = assert!(
    option_env!("BARK_SURVEY").is_none(),
    "BARK_SURVEY needs --features console"
);

// Taking every boot for a person's is a node image's: the console has
// no core to tell, and would ignore it.
#[cfg(feature = "console")]
const _: () = assert!(
    option_env!("BARK_PERSON_BOOT").is_none(),
    "BARK_PERSON_BOOT is a node image's, not the console's"
);

/// The node's ID: the low 48 bits of the 64-bit factory device ID, all 32
/// of DEVICEID[0] and the low 16 of DEVICEID[1] (nRF52840 Product
/// Specification, FICR DEVICEID; spec "Node identity"). The same at every
/// boot.
pub fn node_id() -> NodeId {
    let ficr = embassy_nrf::pac::FICR;
    let low = ficr.deviceid(0).read() as u64;
    let high = ficr.deviceid(1).read() as u64;
    NodeId::from_u64(high << 32 | low)
}

/// The ID as twelve lowercase hex digits, the form every log line and the
/// USB serial number use.
pub fn node_id_hex() -> [u8; 2 * NodeId::LEN] {
    let digit = |n: u8| b"0123456789abcdef"[usize::from(n)];
    let mut hex = [0u8; 2 * NodeId::LEN];
    for (i, byte) in node_id().0.into_iter().enumerate() {
        hex[2 * i] = digit(byte >> 4);
        hex[2 * i + 1] = digit(byte & 0x0F);
    }
    hex
}

/// The boot picture: the ID in two rows of six digits, large, then the
/// image and its version.
#[cfg(feature = "console")]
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
    let _ = write!(line, "V{}", update::BARK_IMAGE_VERSION);
    if let Some(ch) = console::SURVEY {
        let _ = write!(line, " CH{}", ch.index());
    }
    picture.text(line.bytes(), TEXT_SCALE, y);
    picture
}

/// Heartbeat airtime as the core computes it (the heartbeat frame, minimum SF5
/// preamble). A compile-time call into `bark-proto` for the target.
const HEARTBEAT_AIRTIME_US: u64 = bark_proto::radio::time_on_air(
    bark_proto::wire::HEARTBEAT_LEN as u8,
    bark_proto::radio::MIN_PREAMBLE_SYMBOLS,
)
.as_micros();

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // The instruction cache, off from reset, cuts the longest polls by a
    // fifth, which the 250 µs bound needs (README, "Work beside the
    // radio"). Flash writes need nothing more: write and erase modes
    // invalidate it and keep it invalidated (nRF52840 Product
    // Specification, NVMC, CONFIG and ICACHECNF).
    embassy_nrf::pac::NVMC
        .icachecnf()
        .write(|w| w.set_cacheen(true));
    // Read before anything else can panic or fault and overwrite them.
    let previous_panic = panic_persist::get_panic_message_utf8();
    let previous_fault = fault::previous();
    let reset = fault::read_cause();
    #[cfg(not(feature = "console"))]
    stack::paint();
    // Mutable for the seed's borrow of the generator in the node build.
    #[cfg_attr(feature = "console", allow(unused_mut))]
    let mut p = embassy_nrf::init(chip_config());
    #[cfg(feature = "bench")]
    timing::start();
    #[cfg(not(feature = "console"))]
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
    #[cfg(feature = "console")]
    let lf_found = None;
    #[cfg(not(feature = "console"))]
    let lf_found = Some(clocks.lf_found);
    log_boot(hex, lf_found, reset, previous_panic, previous_fault);
    spawner.spawn(touch_task().expect("spawned once"));
    // After the 32.768 kHz clock's probe, as the watchdog holds the clock.
    let dog = update::watchdog(p.WDT);
    spawner.spawn(watchdog(dog).expect("spawned once"));
    let battery = bark_parts::battery::Battery::new(embassy_nrf::saadc::Saadc::new(
        p.SAADC,
        Irqs,
        bark_parts::battery::Battery::config(),
        [bark_parts::battery::Battery::channel(board.battery.adc)],
    ));

    #[cfg(feature = "console")]
    run_console(
        ConsoleChip {
            nvmc: p.NVMC,
            timer1: p.TIMER1,
            spi2: p.SPI2,
            temp: p.TEMP,
            twispi1: p.TWISPI1,
        },
        ConsoleBoard {
            radio: board.radio,
            power: board.power,
            flash: board.flash,
            eink: board.eink,
            green: board.leds.green,
        },
        battery,
        hex,
    )
    .await;

    #[cfg(not(feature = "console"))]
    {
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
        };
        start_node(spawner, clocks, chip, parts, battery, hex, reset);
    }
}

/// The chip's configuration: the clocks' sources and, in the node build,
/// every interrupt of ours below the MPSL's radio timing.
fn chip_config() -> Config {
    let mut config = Config::default();
    // Not the default, `Allowed`, which on build code F writes
    // UICR.APPROTECT and opens the port at every boot: the firmware leaves
    // the port as the board came (`bark_parts::protect`).
    config.debug = embassy_nrf::config::Debug::NotConfigured;
    // USBD needs the 32 MHz crystal oscillator running (nRF52840 Product
    // Specification, USBD chapter). The console starts it at boot, for its
    // stopwatch too (clock.rs); in the node build the MPSL owns the clock,
    // starts the crystal for its radio, and holds it while asked to, on
    // USB (`on_usb_only`).
    config.hfclk_source = match cfg!(feature = "console") {
        true => HfclkSource::ExternalXtal,
        false => HfclkSource::Internal,
    };
    // The 32.768 kHz clock starts on the internal RC oscillator, which
    // assumes nothing about a fitted crystal; the node build then tries the
    // crystal, and the console keeps the RC oscillator. But a watchdog the
    // loader started holds the clock running until a reset, and init
    // writes LFCLKSRC and starts the clock even while it runs, which moves
    // a held clock to the source written (`bark_image::lfclk`); given the
    // source the clock runs from, it changes nothing.
    config.lfclk_source = match lfclk::held() {
        Some(lfclk::Source::Crystal) => LfclkSource::ExternalXtal,
        Some(lfclk::Source::Rc) | None => LfclkSource::InternalRC,
    };
    #[cfg(not(feature = "console"))]
    {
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
    }
    config
}

/// The node build's clocks: the 32.768 kHz clock's source found, the MPSL
/// started on it, and the core's seed.
#[cfg(not(feature = "console"))]
struct Clocks {
    lf_found: lfclk::Found,
    mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
    seed: u64,
}

#[cfg(not(feature = "console"))]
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
    let hex: &'static [u8; 2 * NodeId::LEN] = SERIAL.init(node_id_hex());
    let serial = core::str::from_utf8(hex).expect("hex digits are ASCII");

    // Its buffers live in a static, since the device runs in a task of its
    // own for as long as the firmware runs.
    let driver = usb::Driver::new(usbd, Irqs, HardwareVbusDetect::new(Irqs));
    let mut usb_config = embassy_usb::Config::new(USB_VID, USB_PID);
    usb_config.manufacturer = Some("bark");
    usb_config.product = Some("bark T-Echo");
    usb_config.serial_number = Some(serial);
    // Current we ask the host for, mA: one unit load, granted by every port
    // without negotiation (USB 2.0 §7.2.1).
    usb_config.max_power = 100;
    usb_config.max_packet_size_0 = USB_PACKET as u8;
    static USB: static_cell::StaticCell<UsbParts> = static_cell::StaticCell::new();
    let UsbParts {
        config_descriptor,
        bos_descriptor,
        msos_descriptor,
        control_buf,
        cdc_state,
        touch,
    } = USB.init(UsbParts {
        config_descriptor: [0; 128],
        bos_descriptor: [0; 16],
        msos_descriptor: [0; 256],
        control_buf: [0; 64],
        cdc_state: State::new(),
        // The serial port's way into the bootloader (`bark_parts::touch`).
        touch: bark_parts::touch::Touch,
    });
    let mut builder = embassy_usb::Builder::new(
        driver,
        usb_config,
        config_descriptor,
        bos_descriptor,
        msos_descriptor,
        control_buf,
    );
    // Before the class, so that it sees the line coding first.
    builder.handler(touch);
    let class = CdcAcmClass::new(&mut builder, cdc_state, USB_PACKET);
    spawner.spawn(usb_device(builder.build()).expect("spawned once"));

    // The global logger, installed now; its task drains it to the host
    // once the device is configured, which a host that reads only while
    // the port is open sees as lines waiting at the open, and feeds what
    // the host sends to the console.
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    spawner.spawn(log_sink(class).expect("spawned once"));
    hex
}

/// The banner, the read-out protection, the 32.768 kHz clock's source the
/// node build found, the last reset's causes, and the previous boot's
/// panic or fault.
fn log_boot(
    hex: &[u8; 2 * NodeId::LEN],
    lf_found: Option<lfclk::Found>,
    reset: bark_fw_logic::reset::Cause,
    previous_panic: Option<&str>,
    previous_fault: Option<bark_fw_logic::reset::Fault>,
) {
    let serial = core::str::from_utf8(hex).expect("hex digits are ASCII");
    log::info!(
        "bark-fw {} on LILYGO T-Echo, {} image version {}, id={}",
        env!("CARGO_PKG_VERSION"),
        IMAGE,
        update::BARK_IMAGE_VERSION,
        serial
    );
    log::info!(
        "bark-proto: {} channels from {} Hz, spacing {} Hz, SF{}, symbol {} us, heartbeat {} us",
        bark_proto::radio::CHANNELS,
        bark_proto::radio::CHANNEL_0_HZ,
        bark_proto::radio::CHANNEL_SPACING_HZ,
        bark_proto::radio::SPREADING_FACTOR,
        bark_proto::radio::SYMBOL_TIME.as_micros(),
        HEARTBEAT_AIRTIME_US,
    );
    let protection = bark_parts::protect::read();
    log::info!("{}", protection);
    #[cfg(not(feature = "console"))]
    boot::note(|f| f.protection = Some(protection));
    if let Some(found) = lf_found {
        log_lfclk(found);
    }
    log::info!("reset: {}", reset);
    #[cfg(not(feature = "console"))]
    boot::note(|f| f.reset = Some(reset));
    if let Some(msg) = previous_panic {
        log::error!("previous boot panicked: {}", msg);
    }
    if let Some(fault) = previous_fault {
        log::error!("previous boot faulted: {}", fault);
    }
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

/// What the console takes of the chip beside the board's pins.
#[cfg(feature = "console")]
struct ConsoleChip {
    nvmc: embassy_nrf::Peri<'static, peripherals::NVMC>,
    timer1: embassy_nrf::Peri<'static, peripherals::TIMER1>,
    spi2: embassy_nrf::Peri<'static, peripherals::SPI2>,
    temp: embassy_nrf::Peri<'static, peripherals::TEMP>,
    twispi1: embassy_nrf::Peri<'static, peripherals::TWISPI1>,
}

/// The board's pins the console takes.
#[cfg(feature = "console")]
struct ConsoleBoard {
    radio: bark_board::Radio,
    power: bark_board::Power,
    flash: bark_board::Flash,
    eink: bark_board::Eink,
    green: embassy_nrf::Peri<'static, peripherals::P1_01>,
}

/// The console keeps its one-shot structure in the main task: it holds no
/// relay, and its frame is small.
#[cfg(feature = "console")]
async fn run_console(
    p: ConsoleChip,
    board: ConsoleBoard,
    battery: bark_parts::battery::Battery<'static>,
    hex: &'static [u8; 2 * NodeId::LEN],
) {
    let shared = update::flash(embassy_nrf::nvmc::Nvmc::new(p.nvmc));
    let external = update::external();
    let clock = clock::Clock::new(p.timer1);
    let mut lines = console::Lines::new();
    let channel = console::SURVEY.unwrap_or(bark_proto::Channel::new(0).expect("in the plan"));
    let flash = board.flash;
    let radio_task = async {
        let t0 = clock.now();
        match bark_parts::radio::boot(
            board.radio,
            board.power,
            p.spi2,
            Irqs,
            radio::Thermometer::Sensor(embassy_nrf::temp::Temp::new(p.temp, Irqs)),
            &clock,
            channel,
            radio::SYNC_WORD,
        )
        .await
        {
            Ok(radio) => {
                radio_up(&radio, &clock, t0);
                ext_flash::init(flash);
                update::started(shared);
                console::Console::new(radio, &clock, battery, shared, external)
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
    let shown = display::show(board.eink, p.twispi1, Irqs, &picture);
    join3(on_usb_only(board.green), radio_task, shown).await;
}

/// What the node takes of the chip beside the board's pins and its
/// clocks.
#[cfg(not(feature = "console"))]
struct NodeChip {
    sdc: nrf_sdc::Peripherals<'static>,
    nvmc: embassy_nrf::Peri<'static, peripherals::NVMC>,
    rng: embassy_nrf::Peri<'static, peripherals::RNG>,
    gps: gps::Parts,
    spi2: embassy_nrf::Peri<'static, peripherals::SPI2>,
    twispi1: embassy_nrf::Peri<'static, peripherals::TWISPI1>,
}

/// The board's pins the node's tasks take.
#[cfg(not(feature = "console"))]
struct NodeBoard {
    radio: bark_board::Radio,
    power: bark_board::Power,
    flash: bark_board::Flash,
    eink: bark_board::Eink,
    green: embassy_nrf::Peri<'static, peripherals::P1_01>,
    user: embassy_nrf::Peri<'static, peripherals::P1_10>,
}

/// The node: every long-lived part a task of its own, so that none passes
/// through the main task's stack frame, and the main task ends here. In
/// order: the LED and the MPSL; the flashes; the phone link, the update
/// over the mesh and the trial; the stored state read; the mailbox's
/// writes; the core built; the store, the GPS, the radio and the core;
/// the screen and the button.
#[cfg(not(feature = "console"))]
fn start_node(
    spawner: Spawner,
    clocks: Clocks,
    chip: NodeChip,
    board: NodeBoard,
    battery: bark_parts::battery::Battery<'static>,
    hex: &'static [u8; 2 * NodeId::LEN],
    reset: bark_fw_logic::reset::Cause,
) {
    let mpsl = clocks.mpsl;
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
    let config = node::config(stored.map(|s| s.core), reset);
    let cell = node::cell(stored);
    let core = node::core(config, clocks.seed);
    // Its flash writes in a task of their own (`store.rs`).
    spawner.spawn(store::run(store).expect("spawned once"));
    // Its own task, so that its UART's bytes wake nothing else.
    spawner.spawn(gps::run(chip.gps).expect("spawned once"));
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
        })
        .expect("spawned once"),
    );
    // After the radio's task, which raises the switched rail first thing.
    let fixed = bark_screen::Fixed {
        id: hex,
        image: IMAGE,
        version: update::BARK_IMAGE_VERSION,
        discharge_bench: discharge::BENCH,
    };
    spawner.spawn(screen(board.eink, chip.twispi1, fixed).expect("spawned once"));
    spawner.spawn(user_button(board.user).expect("spawned once"));
}

/// The node's flash: the stored state through the MPSL's timeslots
/// (`store.rs`), and the update's start through the NVMC driver directly,
/// which runs once at boot before the BLE controller starts
/// (`ble::MAY_START`); a gathered image's later confirmation goes through
/// the timeslots (`update::trial`).
#[cfg(not(feature = "console"))]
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
/// to the phone link, the mailbox and the first picture; the core's state
/// and the UTC offset kept.
#[cfg(not(feature = "console"))]
fn read_stored(
    internal: &'static store::SharedFlash,
) -> (store::Flash, Option<bark_node::store::Stored>, Option<i16>) {
    let (flash, kept) = store::Flash::open(internal);
    phones::init(kept.phones.phones());
    store::kept(kept.stored);
    (flash, kept.stored, kept.offset_min)
}

/// The USB device's buffers and its two handlers, kept for as long as it
/// runs.
struct UsbParts {
    config_descriptor: [u8; 128],
    bos_descriptor: [u8; 16],
    msos_descriptor: [u8; 256],
    control_buf: [u8; 64],
    cdc_state: State<'static>,
    touch: bark_parts::touch::Touch,
}

type UsbDriver = usb::Driver<'static, HardwareVbusDetect>;

/// The log (`usb_log.rs`). All zeros, so it lies in .bss and flash holds no
/// copy of it.
static LOGGER: usb_log::Logger = usb_log::Logger::new();

/// Waits until the log has room for a whole line (`usb_log::Logger::room`).
#[cfg(feature = "console")]
async fn log_room() {
    LOGGER.room().await
}

/// One log line as the host reads it, before its line end: the time since
/// boot, the level and the message; in the console, the host's own command
/// echoed.
fn log_line(record: &log::Record<'_>, line: &mut bark_driver::record::Line<{ usb_log::RECORD }>) {
    use core::fmt::Write as _;
    #[cfg(feature = "console")]
    if record.target() == console::ECHO {
        let _ = write!(line, "> {}", record.args());
        return;
    }
    let ms = Instant::now().as_millis();
    let _ = write!(
        line,
        "[{:>6}.{:03} {:<5}] {}",
        ms / 1000,
        ms % 1000,
        record.level(),
        record.args()
    );
}

/// The USB device.
#[embassy_executor::task]
async fn usb_device(mut device: embassy_usb::UsbDevice<'static, UsbDriver>) {
    timed!(USB, device.run()).await
}

/// The log, to the host, and what the host types: commands for the
/// console or the bench build, nothing to the node.
#[embassy_executor::task]
async fn log_sink(class: CdcAcmClass<'static, UsbDriver>) {
    #[cfg(feature = "console")]
    let input = console::host_input;
    #[cfg(feature = "bench")]
    let input = bench::host_input;
    #[cfg(not(any(feature = "console", feature = "bench")))]
    let input = async |_: &[u8]| {};
    timed!(LOG, LOGGER.run(class, input)).await
}

/// The bootloader from the serial port (`bark_parts::touch`).
#[embassy_executor::task]
async fn touch_task() {
    timed!(TOUCH, bark_parts::touch::run()).await
}

/// The watchdog's feeding (`update::feed`).
#[embassy_executor::task]
async fn watchdog(dog: update::Watchdog) {
    timed!(WATCHDOG, update::feed(dog)).await
}

/// The radio's start, logged.
fn radio_up(radio: &radio::Radio<'_>, clock: &clock::Clock, t0: u32) {
    log::info!(
        "radio up in {} us, tcxo {} us after {} probes, restart {} us after {}, lbt reading {:?}",
        clock.since(t0),
        radio.cold().delay.as_micros(),
        radio.cold().probes,
        radio.restart_delay().as_micros(),
        radio.restart().probes,
        radio.lbt_read()
    );
}

/// The LED and the crystal while on USB (`on_usb_only`).
#[cfg(not(feature = "console"))]
#[embassy_executor::task]
async fn blink(
    pin: embassy_nrf::Peri<'static, peripherals::P1_01>,
    mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
) {
    timed!(LED, on_usb_only(pin, mpsl)).await
}

/// The MPSL's own work (`ble.rs`).
#[cfg(not(feature = "console"))]
#[embassy_executor::task]
async fn mpsl_task(mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>) {
    timed!(MPSL, mpsl.run()).await
}

/// The phone link: the controller once the image has confirmed itself
/// (`ble::MAY_START`), and the host and the service over it (`ble.rs`).
#[cfg(not(feature = "console"))]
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
        Ok(c) => {
            let image = update::BARK_IMAGE_VERSION;
            timed!(
                PHONE,
                ble::run(spawner, c, node_id(), image, internal, flash)
            )
            .await
        }
        // An nRF errno, negated (`nrf_mpsl::Error`).
        Err(e) => log::error!("ble: controller {}", i32::from(e)),
    }
}

/// The update over the mesh (`update::mesh`).
#[cfg(not(feature = "console"))]
#[embassy_executor::task]
async fn mesh(flash: &'static update::Flash, internal: &'static store::SharedFlash) {
    timed!(UPDATE, update::mesh::run(flash, internal)).await
}

/// A gathered image's trial (`update::trial`).
#[cfg(not(feature = "console"))]
#[embassy_executor::task]
async fn trial(internal: &'static store::SharedFlash) {
    timed!(TRIAL, update::trial(internal)).await
}

/// What the radio's task takes.
#[cfg(not(feature = "console"))]
struct NodeRadio {
    radio: bark_board::Radio,
    power: bark_board::Power,
    flash: bark_board::Flash,
    spi: embassy_nrf::Peri<'static, peripherals::SPI2>,
    mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
    shared: &'static update::Flash,
    battery: bark_parts::battery::Battery<'static>,
    cell: node::Cell,
    core: &'static mut node::Role,
    config: bark_proto::Config,
}

/// The radio and the core on it: the radio up, the external flash found
/// and in deep power-down (`ext_flash.rs`), the mailbox opened on it
/// (`mailbox.rs`), the image confirmed, the phone link let start, and the
/// driver's loop (`node.rs`).
#[cfg(not(feature = "console"))]
#[embassy_executor::task]
async fn node_radio(n: NodeRadio) {
    let clock = clock::Clock::new();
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
        radio::Thermometer::Mpsl(n.mpsl),
        &clock,
        channel,
        radio::SYNC_WORD,
    )
    .await
    {
        Ok(radio) => {
            radio_up(&radio, &clock, t0);
            ext_flash::init(n.flash);
            mailbox::open();
            let boot = update::started(n.shared);
            let ago = tables::restore(n.core, boot.swapped).await;
            // Unknown, the time away is taken as the delivery TTL: a queued
            // message is then stale, never fresher than it is.
            let ago = ago.unwrap_or(n.core.config().numbers.delivery_ttl);
            // The loop's, held here so that one copy lies in this task's
            // future, not one in each of the two futures.
            let mut kept = node::Kept {
                carry: carry::Carry::new(),
                app: bark_node::app::App::new(),
            };
            kept.carry.put_back(n.core, ago, &mut kept.app).await;
            ble::MAY_START.signal(());
            let node = node::Static {
                core: n.core,
                cell: n.cell,
                deaf: boot.deaf,
            };
            node::run(node, radio, n.battery, &mut kept, &n.config, &clock).await;
        }
        // Without a radio USB and the log keep running so the error can be
        // read, and the phone link still comes up, so the node can be found,
        // with the phones' records but without the ring.
        Err(e) => {
            log::error!("radio init failed: {}", e);
            mailbox::open();
            ble::MAY_START.signal(());
        }
    }
}

/// The node's screen (`display::run`).
#[cfg(not(feature = "console"))]
#[embassy_executor::task]
async fn screen(
    pins: bark_board::Eink,
    spim: embassy_nrf::Peri<'static, peripherals::TWISPI1>,
    fixed: bark_screen::Fixed<'static>,
) {
    timed!(SCREEN, display::run(pins, spim, Irqs, fixed)).await
}

/// The user button (`button.rs`).
#[cfg(not(feature = "console"))]
#[embassy_executor::task]
async fn user_button(pin: embassy_nrf::Peri<'static, peripherals::P1_10>) {
    timed!(BUTTON, button::run(pin)).await
}

/// Blink half-period: 1 Hz means 500 ms on, 500 ms off.
const BLINK_HALF_PERIOD: embassy_time::Duration = embassy_time::Duration::from_millis(500);
/// Half-periods between uptime lines: 20 × 500 ms = 10 s.
const UPTIME_EVERY: u32 = 20;

/// While on USB, blink the green LED, log the uptime and keep the 32 MHz
/// crystal running, which USB needs (nRF52840 Product Specification,
/// USBD). On battery none of these: the LED would dwarf the radio's
/// current, a blink would wake the CPU twice a second, and the crystal,
/// once started, runs on while the CPU sleeps, where the internal
/// oscillator starts only while something needs it.
async fn on_usb_only(
    pin: embassy_nrf::Peri<'static, peripherals::P1_01>,
    #[cfg(not(feature = "console"))] mpsl: &'static nrf_mpsl::MultiprotocolServiceLayer<'static>,
) {
    use embassy_futures::select::{select, Either};
    use embassy_nrf::gpio::{Level, Output, OutputDrive};
    // LED assumed active low (`bark_board`, Leds): start dark.
    let mut green = Output::new(pin, Level::High, OutputDrive::Standard);
    let mut half_periods: u32 = 0;
    // The crystal, held for USB while on it: asked of the MPSL, which owns
    // the clock in the node build (`ble.rs`); the console starts it for
    // good at boot.
    #[cfg(not(feature = "console"))]
    let mut crystal = None;
    loop {
        let usb = bark_parts::power::usb();
        if !usb {
            green.set_high();
            #[cfg(not(feature = "console"))]
            drop(crystal.take());
            bark_parts::power::FOR_LED.wait().await;
            continue;
        }
        #[cfg(not(feature = "console"))]
        if crystal.is_none() {
            crystal = mpsl.request_hfclk().await.ok();
        }
        let half = embassy_time::Timer::after(BLINK_HALF_PERIOD);
        if let Either::First(()) = select(half, bark_parts::power::FOR_LED.wait()).await {
            green.toggle();
            half_periods = half_periods.wrapping_add(1);
            if half_periods.is_multiple_of(UPTIME_EVERY) {
                log::info!("uptime {} s", Instant::now().as_secs());
            }
        }
    }
}
