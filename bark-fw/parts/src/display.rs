//! The e-paper: the panel driven through its controller, a picture at a
//! time ([`Screen::draw`]), asleep between.
//!
//! The 1.54" panel (GDEH0154D67, 200 × 200, `bark_board::Eink`) is driven by
//! an SSD1681, whose commands below are from its datasheet's command
//! table ("DS"). The controller holds the picture in its own RAM, one bit
//! a pixel, so after one full refresh it can be put in deep sleep, where
//! it draws nothing and keeps the picture on the glass; only a hardware
//! reset wakes it, so each refresh starts from one. The panel has its own
//! SPI (SPIM1) and never shares the radio's bus, and its refreshes run as
//! a task of their own beside the radio's loop: every wait is on an
//! interrupt, bounded, and each of the picture's two planes goes out in
//! one transfer by EasyDMA, the executor free meanwhile, so that the
//! radio's loop does not wait on it.
//!
//! Not SPIM3, the nRF52840's fast instance: its transmitted data can be
//! corrupted while the CPU or another EasyDMA master uses the same RAM
//! block as its buffer (nRF52840 Errata, anomaly 198). The node, with the
//! BLE controller and the radio busy beside the panel, sent the panel
//! commands it did not act on, where the console drew. SPIM1 has no such
//! erratum, and its 8 MHz at most is more than the panel is driven at
//! ([`Screen::new`]).

use embassy_nrf::gpio::{Input, Level, Output, OutputDrive, Pull};
use embassy_nrf::interrupt::typelevel::{Binding, TWISPI1};
use embassy_nrf::peripherals;
use embassy_nrf::spim::{self, Spim};
use embassy_nrf::Peri;
use embassy_time::{with_timeout, Duration, Instant, Timer};

use bark_screen::{Picture, HEIGHT, ROW_BYTES};

use crate::radio::RAIL_SETTLE;

/// A full refresh as the board's label gives it, 2 s (`bark_board::Eink`).
const REFRESH: Duration = Duration::from_millis(bark_screen::schedule::REFRESH_MS);

/// How long after MASTER_ACTIVATION BUSY must have risen: far more than
/// the controller's reaction to a command, far less than the refresh.
const REFRESH_START: Duration = Duration::from_millis(100);

/// Bound on any one BUSY-high stretch: three refreshes. Past it the
/// controller is absent, unpowered or wedged, and the boot goes on without
/// a picture instead of hanging.
const BUSY_TIMEOUT: Duration = Duration::from_secs(3 * REFRESH.as_secs());

/// RES# held low, and the wait after it rises before the first command.
/// The datasheet asks for microseconds; 10 ms costs nothing once a boot.
const RESET_PULSE: Duration = Duration::from_millis(10);

// Commands (DS, command table). Each is followed by its parameter bytes.
/// Driver Output Control: the number of gate lines less one, and the scan
/// order.
const DRIVER_OUTPUT_CONTROL: u8 = 0x01;
/// Deep Sleep Mode: parameter 0x01 is mode 1, RAM kept, exit by RES# only.
const DEEP_SLEEP: u8 = 0x10;
/// Data Entry Mode: parameter 0x03 steps X then Y, both increasing, so RAM
/// is written row by row from the top-left corner.
const DATA_ENTRY_MODE: u8 = 0x11;
/// Software Reset: the command and parameter registers to their defaults;
/// BUSY is high while it runs.
const SW_RESET: u8 = 0x12;
/// Temperature Sensor Control: parameter 0x80 selects the internal sensor,
/// which the waveform's timing is read against.
const TEMPERATURE_SENSOR: u8 = 0x18;
/// Master Activation: run the update sequence set by Display Update
/// Control 2; BUSY is high until it ends.
const MASTER_ACTIVATION: u8 = 0x20;
/// Display Update Control 2: parameter 0xF7 is the whole sequence of a full
/// refresh (clock and analog on, temperature read, the waveform loaded from
/// the controller's own storage, the display driven, analog and clock off).
const DISPLAY_UPDATE_CONTROL_2: u8 = 0x22;
/// Write RAM, the black-and-white plane.
const WRITE_RAM_BW: u8 = 0x24;
/// Write RAM, the second plane, which the full-refresh waveform reads as
/// the previous picture; written with the same picture so nothing is left
/// undefined.
const WRITE_RAM_RED: u8 = 0x26;
/// Border Waveform Control: parameter 0x05 drives the border through the
/// picture's own waveform, so it refreshes to white with the rest.
const BORDER_WAVEFORM: u8 = 0x3C;
/// RAM X address start and end, in bytes of 8 pixels.
const RAM_X_RANGE: u8 = 0x44;
/// RAM Y address start and end, rows.
const RAM_Y_RANGE: u8 = 0x45;
/// RAM X address counter: where the next Write RAM starts.
const RAM_X_COUNTER: u8 = 0x4E;
/// RAM Y address counter.
const RAM_Y_COUNTER: u8 = 0x4F;

/// How a picture went.
#[derive(Clone, Copy, Debug)]
pub enum Outcome {
    /// On the glass, the draw having taken this long from its reset.
    Shown { ms: u32 },
    /// BUSY stayed high past [`BUSY_TIMEOUT`] at this step.
    Busy(&'static str),
    /// The refresh never started: the panel did not act on the commands.
    NoRefresh,
    /// The bus failed.
    Spi,
}

/// The outcome of the first picture's [`Screen::draw`], once known, as
/// the node's screen task sets it, for the boot's line in the log.
pub static OUTCOME: embassy_sync::blocking_mutex::Mutex<
    embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex,
    core::cell::Cell<Option<Outcome>>,
> = embassy_sync::blocking_mutex::Mutex::new(core::cell::Cell::new(None));

/// Why the picture did not reach the glass.
#[derive(Debug)]
enum Error {
    /// BUSY stayed high past [`BUSY_TIMEOUT`] at this step.
    Busy(&'static str),
    /// BUSY never rose after the refresh was asked for.
    NoRefresh,
    Spi(spim::Error),
}

impl From<spim::Error> for Error {
    fn from(e: spim::Error) -> Error {
        Error::Spi(e)
    }
}

/// The panel's pins and bus while it is being written.
struct Panel {
    spi: Spim<'static>,
    cs: Output<'static>,
    dc: Output<'static>,
    busy: Input<'static>,
}

impl Panel {
    /// One command with its parameter bytes. CS frames the whole, and D/C
    /// tells the controller which bytes are which (DS, serial interface).
    async fn command(&mut self, command: u8, data: &[u8]) -> Result<(), Error> {
        self.cs.set_low();
        self.dc.set_low();
        let result = async {
            self.spi.write(&[command]).await?;
            self.dc.set_high();
            if !data.is_empty() {
                self.spi.write(data).await?;
            }
            Ok(())
        }
        .await;
        self.cs.set_high();
        result
    }

    /// Wait for the controller to finish `step`.
    async fn wait_ready(&mut self, step: &'static str) -> Result<(), Error> {
        with_timeout(BUSY_TIMEOUT, self.busy.wait_for_low())
            .await
            .map_err(|_| Error::Busy(step))
    }

    /// From reset to the picture on the glass and the controller asleep.
    async fn show(&mut self, picture: &Picture) -> Result<(), Error> {
        self.wait_ready("reset").await?;
        self.command(SW_RESET, &[]).await?;
        self.wait_ready("software reset").await?;
        let last_row = (HEIGHT - 1) as u8;
        let last_column = (ROW_BYTES - 1) as u8;
        self.command(DRIVER_OUTPUT_CONTROL, &[last_row, 0x00, 0x00])
            .await?;
        self.command(DATA_ENTRY_MODE, &[0x03]).await?;
        self.command(RAM_X_RANGE, &[0x00, last_column]).await?;
        self.command(RAM_Y_RANGE, &[0x00, 0x00, last_row, 0x00])
            .await?;
        self.command(BORDER_WAVEFORM, &[0x05]).await?;
        self.command(TEMPERATURE_SENSOR, &[0x80]).await?;
        for plane in [WRITE_RAM_BW, WRITE_RAM_RED] {
            self.command(RAM_X_COUNTER, &[0x00]).await?;
            self.command(RAM_Y_COUNTER, &[0x00, 0x00]).await?;
            self.command(plane, &picture.bytes).await?;
        }
        self.command(DISPLAY_UPDATE_CONTROL_2, &[0xF7]).await?;
        self.command(MASTER_ACTIVATION, &[]).await?;
        // A refresh holds BUSY high for its 2 s; a controller that never
        // raises it did not take the commands, and the glass is unchanged.
        with_timeout(REFRESH_START, self.busy.wait_for_high())
            .await
            .map_err(|_| Error::NoRefresh)?;
        self.wait_ready("refresh").await?;
        self.command(DEEP_SLEEP, &[0x01]).await
    }
}

/// The panel set up: its pins driven, RES# among them, for as long as the
/// firmware runs, since a disconnected RES# could wake the controller into
/// drawing again. The pins are driven only once the switched rail is up,
/// which the radio raises first thing and holds for good
/// (`radio::boot`), as a pin driven high into an unpowered chip feeds it
/// through its protection diodes.
pub struct Screen {
    panel: Panel,
    reset: Output<'static>,
}

impl Screen {
    /// The panel on its pins, once the rail has settled.
    pub async fn new(
        pins: bark_board::Eink,
        spim: Peri<'static, peripherals::TWISPI1>,
        irq: impl Binding<TWISPI1, spim::InterruptHandler<peripherals::TWISPI1>> + 'static,
    ) -> Screen {
        let reset = Output::new(pins.reset, Level::Low, OutputDrive::Standard);
        Timer::after(RAIL_SETTLE).await;
        let mut config = spim::Config::default();
        // 4 MHz writes the 5000-byte picture in 10 ms, nothing beside the
        // 2 s refresh, and leaves the flex cable to the panel margin. Mode
        // 0 is the controller's (DS, serial interface).
        config.frequency = spim::Frequency::M4;
        config.mode = spim::MODE_0;
        let panel = Panel {
            spi: Spim::new_txonly(spim, irq, pins.sclk, pins.mosi, config),
            cs: Output::new(pins.cs, Level::High, OutputDrive::Standard),
            dc: Output::new(pins.dc, Level::Low, OutputDrive::Standard),
            busy: Input::new(pins.busy, Pull::None),
        };
        Screen { panel, reset }
    }

    /// Wake the controller by a hardware reset, draw `picture`, and put it
    /// back to sleep; how it went, logged.
    pub async fn draw(&mut self, picture: &Picture) -> Outcome {
        let t0 = Instant::now();
        self.reset.set_low();
        Timer::after(RESET_PULSE).await;
        self.reset.set_high();
        Timer::after(RESET_PULSE).await;
        match self.panel.show(picture).await {
            Ok(()) => {
                let ms = t0.elapsed().as_millis() as u32;
                log::info!("display: shown in {} ms, asleep", ms);
                Outcome::Shown { ms }
            }
            Err(Error::Busy(step)) => {
                log::warn!(
                    "display: busy past {} s at {}; no picture",
                    BUSY_TIMEOUT.as_secs(),
                    step
                );
                Outcome::Busy(step)
            }
            Err(Error::NoRefresh) => {
                log::warn!("display: the refresh never started; no picture");
                Outcome::NoRefresh
            }
            Err(Error::Spi(e)) => {
                log::warn!("display: spi {:?}; no picture", e);
                Outcome::Spi
            }
        }
    }
}
