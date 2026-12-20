//! The SX1262 on the board: power-up, the pins the chip is driven by, the
//! SPI bus, and the chip one command at a time, as the sequencer in
//! `bark_driver::sx1262` drives it (roadmap D88). The sequencer keeps what
//! the chip holds and sends only what changes; this module sends the
//! bytes.
//!
//! "DS" is the SX1261/2 datasheet, Rev 1.2 (June 2019).

use bark_driver::sx1262::{self, Chip, Sx1262};
use bark_driver::tcxo;
use bark_proto::radio::{
    Channel, BANDWIDTH_HZ, CHANNELS, CHANNEL_0_HZ, CHANNEL_SPACING_HZ, CODING_RATE_DENOMINATOR,
    MAX_ERP_DBM, SPREADING_FACTOR,
};
use bark_proto::{Duration, MAX_FRAME};
use embassy_nrf::gpio::{Input, Level, Output, OutputDrive, Pull};
use embassy_nrf::interrupt::typelevel::{Binding, SPI2};
use embassy_nrf::spim::{self, Spim};
use embassy_nrf::{peripherals, Peri};
use embassy_time::{with_timeout, Timer};

use bark_board::CPU_HZ;

/// Largest LoRa payload, in bytes.
pub const MAX_LEN: usize = MAX_FRAME;

/// Antenna gain over a half-wave dipole, dBd. ERP = conducted power + gain
/// in dBd. Assumption: the stock 433 MHz antenna is no better than a dipole.
pub const ANTENNA_GAIN_DBD: i8 = 0;

/// Highest conducted power the console allows: the regulatory ERP limit
/// (ERC/REC 70-03 band g1, 10 mW; spec "Regulatory limits") less antenna gain.
pub const MAX_TX_DBM: i8 = MAX_ERP_DBM - ANTENNA_GAIN_DBD;

/// Lowest power the SX1262 high-power PA can be set to (DS §13.4.4 SetTxParams).
pub const MIN_TX_DBM: i8 = -9;

/// The private sync word (spec "Physical layer") in the two-byte form
/// the SX126x writes, 0x1424 for the legacy 0x12; LoRaWAN's public one is
/// 0x3444.
pub const SYNC_WORD: u16 = 0x1424;

/// The TCXO's supply on DIO3, 1.8 V (DS §13.3.6; `bark_board::Radio`).
const TCXO_1V8: u8 = 0x02;

/// Cold start to STDBY_RC, the longest switching time in DS Table 8-2; a
/// full calibration takes as long (DS §13.1.12).
const COLD_START: Duration = Duration::from_micros(3500);

/// Bound on any one BUSY-high stretch: twice the longest the driver can
/// cause, a calibration after the longest oscillator start the search
/// allows. Past it the chip is absent, unpowered or wedged, and the
/// operation fails instead of hanging.
const BUSY_TIMEOUT: embassy_time::Duration =
    embassy_time::Duration::from_micros(2 * (COLD_START.as_micros() + tcxo::MAX.as_micros()));

/// NRESET low time: twice the typical 100 µs of DS §8.1.
const RESET_PULSE_US: u64 = 200;

/// The switched rail's ramp after PWR_EN rises, as the loader waits it
/// for the external flash (`bark_image::ext_flash::RAIL_SETTLE_US`).
/// NRESET is held low throughout, and the chip's own start-up is then
/// gated on BUSY, so only the ramp itself is assumed.
pub const RAIL_SETTLE: embassy_time::Duration =
    embassy_time::Duration::from_micros(bark_image::ext_flash::RAIL_SETTLE_US as u64);

/// The longest any other task holds the processor between two awaits
/// (`README.md`, "Work beside the radio"): a quarter of the window the
/// radio's task must wake in after a CAD for the oscillator to restart
/// warm, `tcxo::STILL_RUNNING`, so that it can wait out four such
/// stretches. 250 µs. The reading inside the CAD waits for no task: the
/// radio's task keeps the processor for it (`Chip::hold`).
pub const STRETCH: Duration = Duration::from_micros(tcxo::STILL_RUNNING.as_micros() / 4);

/// BUSY rises at most 600 ns after NSS rises (DS §8.3.1, T_SW). The driver
/// polls BUSY right after each command; polled sooner it can still read the
/// previous low, and the next command would reach a chip that is not ready.
/// `cortex_m::asm::delay` counts turns of a loop of three cycles each on
/// this processor, so the wait is 1.8 µs.
const BUSY_RISE_CYCLES: u32 = (600 * CPU_HZ).div_ceil(1_000_000_000) as u32;

/// What the chip's bus and pins fail with; the text is the log's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipError {
    /// The SPI transfer failed.
    Spi,
    /// BUSY stayed high past [`BUSY_TIMEOUT`].
    Busy,
    /// DIO1 did not rise in time.
    Dio1,
    /// The status byte of a read reports a command that failed (DS
    /// Table 13-76): the byte.
    OpError(u8),
    /// The retention list holds four registers, none of them ours.
    RetentionListFull,
}

impl core::fmt::Display for ChipError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let name = match self {
            ChipError::OpError(n) => return write!(f, "OpError({n})"),
            ChipError::Spi => "SPI",
            ChipError::Busy => "Busy",
            ChipError::Dio1 => "DIO1",
            ChipError::RetentionListFull => "RetentionListFull",
        };
        f.write_str(name)
    }
}

/// Opcodes (DS §11).
mod op {
    pub const CLEAR_IRQ: u8 = 0x02;
    pub const CLEAR_DEVICE_ERRORS: u8 = 0x07;
    pub const SET_DIO_IRQ_PARAMS: u8 = 0x08;
    pub const WRITE_REGISTER: u8 = 0x0D;
    pub const WRITE_BUFFER: u8 = 0x0E;
    pub const GET_IRQ_STATUS: u8 = 0x12;
    pub const GET_RX_BUFFER_STATUS: u8 = 0x13;
    pub const GET_PACKET_STATUS: u8 = 0x14;
    pub const GET_RSSI_INST: u8 = 0x15;
    pub const GET_DEVICE_ERRORS: u8 = 0x17;
    pub const READ_REGISTER: u8 = 0x1D;
    pub const READ_BUFFER: u8 = 0x1E;
    pub const SET_STANDBY: u8 = 0x80;
    pub const SET_RX: u8 = 0x82;
    pub const SET_TX: u8 = 0x83;
    pub const SET_RF_FREQUENCY: u8 = 0x86;
    pub const SET_CAD_PARAMS: u8 = 0x88;
    pub const CALIBRATE: u8 = 0x89;
    pub const SET_PACKET_TYPE: u8 = 0x8A;
    pub const SET_MODULATION_PARAMS: u8 = 0x8B;
    pub const SET_PACKET_PARAMS: u8 = 0x8C;
    pub const SET_TX_PARAMS: u8 = 0x8E;
    pub const SET_BUFFER_BASE_ADDRESS: u8 = 0x8F;
    pub const SET_RX_TX_FALLBACK_MODE: u8 = 0x93;
    pub const SET_RX_DUTY_CYCLE: u8 = 0x94;
    pub const SET_PA_CONFIG: u8 = 0x95;
    pub const SET_REGULATOR_MODE: u8 = 0x96;
    pub const SET_DIO3_AS_TCXO_CTRL: u8 = 0x97;
    pub const CALIBRATE_IMAGE: u8 = 0x98;
    pub const SET_DIO2_AS_RF_SWITCH_CTRL: u8 = 0x9D;
    pub const SET_LORA_SYMB_NUM_TIMEOUT: u8 = 0xA0;
    pub const GET_STATUS: u8 = 0xC0;
    pub const SET_CAD: u8 = 0xC5;
}

/// Registers (DS §12).
mod reg {
    /// The registers whose values a sleep keeps: a count and up to four
    /// addresses.
    pub const RETENTION_LIST: u16 = 0x029F;
    /// Bit 2 set for a normal IQ (DS §15.4).
    pub const IQ_POLARITY: u16 = 0x0736;
    /// The LoRa sync word, two bytes (DS §13.4.2).
    pub const LORA_SYNC_WORD: u16 = 0x0740;
    /// Bit 2 set below 500 kHz bandwidth (DS §15.1).
    pub const TX_MODULATION: u16 = 0x0889;
    /// The receiver's gain (DS §9.6).
    pub const RX_GAIN: u16 = 0x08AC;
    /// Bits 4:1 set for the PA's resistance to an antenna mismatch (DS
    /// §15.2).
    pub const TX_CLAMP_CONFIG: u16 = 0x08D8;
}

/// The receiver gain register's power-saving value (DS §9.6).
const RX_GAIN_POWER_SAVING: u8 = 0x94;

/// Registers the retention list holds at most.
const RETENTION_MAX: usize = 4;

/// `SetTxParams` power at the top of the high-power PA's lowest row, and
/// that row's `SetPaConfig` (DS Table 13-21: +14 dBm with paDutyCycle
/// 0x02, hpMax 0x02 and +22); a lower power takes the same row and lowers
/// `SetTxParams` one for one (DS §13.1.14).
const PA_ROW_DBM: i8 = 14;
const PA_ROW_TX_PARAMS: i8 = 22;
const PA_CONFIG: [u8; 5] = [op::SET_PA_CONFIG, 0x02, 0x02, 0x00, 0x01];
const _: () = assert!(
    MAX_TX_DBM <= PA_ROW_DBM,
    "the PA's lowest row covers every power sent"
);

/// `SetTxParams` ramp time, 40 µs (DS §13.4.4).
const RAMP_40_US: u8 = 0x02;

/// `SetCadParams`: 8 symbols (DS Table 13-72), the peak threshold the
/// spreading factor plus 13 and the minimum 10
/// (`docs/implementation-research-2026-10-14.md`), exit to standby, no
/// timeout (DS §13.4.8).
const CAD_PARAMS: [u8; 8] = [
    op::SET_CAD_PARAMS,
    0x03,
    SPREADING_FACTOR + 13,
    10,
    0,
    0,
    0,
    0,
];
const _: () = assert!(sx1262::CAD_SYMBOLS == 8);

/// `SetModulationParams`: SF5, 125 kHz, CR 4/5, and the low data rate
/// optimisation off, for symbols far shorter than the 16 ms it is for
/// (DS §13.4.5).
const MODULATION: [u8; 5] = [op::SET_MODULATION_PARAMS, 0x05, 0x04, 0x01, 0x00];
const _: () = assert!(
    SPREADING_FACTOR == 5 && BANDWIDTH_HZ == 125_000 && CODING_RATE_DENOMINATOR == 5,
    "MODULATION encodes bark_proto::radio's SF, BW and CR by hand"
);

/// `CalibrateImage` for the band 430 to 440 MHz (DS §9.2.1, §13.1.13).
const CALIBRATE_IMAGE: [u8; 3] = [op::CALIBRATE_IMAGE, 0x6B, 0x6F];
const _: () = assert!(
    CHANNEL_0_HZ >= 430_000_000
        && CHANNEL_0_HZ + (CHANNELS as u32 - 1) * CHANNEL_SPACING_HZ <= 440_000_000
);

/// The chip's crystal, which `SetRfFrequency` counts in steps of
/// 1/2^25 (DS §13.4.1).
const XTAL_HZ: u64 = 32_000_000;

/// A time in the chip's steps of 15.625 µs, 64 to the millisecond (DS
/// §13.1.4), rounded up if `up`, else down, as three bytes.
fn steps(d: Duration, up: bool) -> [u8; 3] {
    let sixty_fourths = d.as_micros() * 64;
    let n = match up {
        true => sixty_fourths.div_ceil(1000),
        false => sixty_fourths / 1000,
    };
    let [_, a, b, c] = (n as u32).to_be_bytes();
    [a, b, c]
}

/// Whether the status byte reports a command that timed out, failed to
/// process or to execute (DS Table 13-76, bits 3:1 as 3, 4 or 5).
fn failed(status: u8) -> bool {
    matches!((status >> 1) & 0x7, 3..=5)
}

/// The radio's pins and bus, and the processor's die temperature for the
/// oscillator's schedule: the chip one command at a time.
///
/// The SPI bus is driven blocking: a command is a few bytes at 8 MHz,
/// microseconds, and the interrupt and executor wake of a DMA transfer
/// cost 35 µs more on each, a third of every command
/// (`docs/bench-2026-10-30.md`, "What the retune is made of, an
/// experiment").
pub struct Hardware<T> {
    bus: Spim<'static>,
    nss: Output<'static>,
    reset: Output<'static>,
    dio1: Input<'static>,
    busy: Input<'static>,
    /// Wait for BUSY on the processor, letting no other task run
    /// ([`Chip::hold`]).
    hold: bool,
    temp: T,
    /// The sync word, in the two-byte form the chip is written.
    sync_word: u16,
}

/// The processor's die temperature, for the oscillator's schedule: the
/// sensor itself, or whoever owns it.
#[allow(async_fn_in_trait)]
pub trait Thermometer {
    /// Quarter degrees, the sensor's unit (nRF52840 Product
    /// Specification, TEMP).
    async fn quarters(&mut self) -> i32;
}

/// The radio: the sequencer on this board's chip, with the thermometer
/// `T` and the clock `K`.
pub type Radio<T, K> = Sx1262<Hardware<T>, K>;

/// The radio's start, logged: `us` from power to listening.
pub fn log_up<T: Thermometer, K: bark_driver::Clock>(radio: &Radio<T, K>, us: u32) {
    log::info!(
        "radio up in {} us, tcxo {} us after {} probes, restart {} us after {}, lbt reading {}",
        us,
        radio.cold().delay.as_micros(),
        radio.cold().probes,
        radio.restart_delay().as_micros(),
        radio.restart().probes,
        radio.lbt_read()
    );
}

/// What the radio fails with.
pub type Error = sx1262::Error<ChipError>;

/// Power the radio up and bring it up listening on `channel`
/// (`Sx1262::boot`), with `sync_word` ([`SYNC_WORD`] but on the bench).
///
/// Sequence: hold NRESET low; raise PWR_EN (radio and rail) and PWR_ON
/// (the rail when not on USB); wait [`RAIL_SETTLE`]; only then drive NSS
/// and the SPI lines, since a pin driven high into an unpowered chip
/// feeds it through its protection diodes; then the sequencer pulses
/// NRESET and waits for BUSY low before its first command.
#[allow(clippy::too_many_arguments)]
pub async fn boot<T: Thermometer, K: bark_driver::Clock>(
    pins: bark_board::Radio,
    power: bark_board::Power,
    spim: Peri<'static, peripherals::SPI2>,
    irq: impl Binding<SPI2, spim::InterruptHandler<peripherals::SPI2>> + 'static,
    temp: T,
    clock: K,
    channel: Channel,
    sync_word: u16,
) -> Result<Radio<T, K>, Error> {
    let reset = Output::new(pins.reset, Level::Low, OutputDrive::Standard);
    let radio_en = Output::new(power.radio_en, Level::High, OutputDrive::Standard);
    let rail_on = Output::new(power.rail_on, Level::High, OutputDrive::Standard);
    // Dropping an Output disconnects its pin, which would cut the rail the
    // screen, the GPS and the flash share: it stays up for good, also when
    // the radio fails to start.
    core::mem::forget((radio_en, rail_on));
    Timer::after(RAIL_SETTLE).await;

    let nss = Output::new(pins.nss, Level::High, OutputDrive::Standard);
    let mut config = spim::Config::default();
    // 8 MHz: the most SPIM0..2 run at (nRF52840 PS, SPIM), within the
    // SX1262's 16 MHz (DS §8.2). Mode 0 is the chip's (DS §8.2).
    config.frequency = spim::Frequency::M8;
    config.mode = spim::MODE_0;
    let hardware = Hardware {
        bus: Spim::new(spim, irq, pins.sck, pins.miso, pins.mosi, config),
        nss,
        reset,
        dio1: Input::new(pins.dio1, Pull::None),
        busy: Input::new(pins.busy, Pull::None),
        hold: false,
        temp,
        sync_word,
    };
    Sx1262::boot(hardware, clock, channel).await
}

impl<T> Hardware<T> {
    /// Wait for BUSY low: the chip takes no command while BUSY is high, as
    /// it also is while handling an interrupt of its own (DS §8.3.1).
    async fn wait_ready(&mut self) -> Result<(), ChipError> {
        cortex_m::asm::delay(BUSY_RISE_CYCLES);
        if self.hold {
            let until = embassy_time::Instant::now() + BUSY_TIMEOUT;
            while self.busy.is_high() {
                if embassy_time::Instant::now() > until {
                    return Err(ChipError::Busy);
                }
            }
            return Ok(());
        }
        with_timeout(BUSY_TIMEOUT, self.busy.wait_for_low())
            .await
            .map_err(|_| ChipError::Busy)
    }

    /// Under one NSS low, `out` and `payload` written and `read` read,
    /// then BUSY waited for: the chip raises it for every command (DS
    /// §8.3.1).
    async fn exchange(
        &mut self,
        out: &[u8],
        payload: &[u8],
        read: &mut [u8],
    ) -> Result<(), ChipError> {
        self.nss.set_low();
        let mut done = self.bus.blocking_write(out);
        if done.is_ok() && !payload.is_empty() {
            done = self.bus.blocking_write(payload);
        }
        if done.is_ok() && !read.is_empty() {
            done = self.bus.blocking_read(read);
        }
        self.nss.set_high();
        done.map_err(|_| ChipError::Spi)?;
        self.wait_ready().await
    }

    /// A command that returns nothing.
    async fn send(&mut self, out: &[u8]) -> Result<(), ChipError> {
        self.exchange(out, &[], &mut []).await
    }

    /// BUSY waited for, then [`Self::send`]: one command alone.
    async fn command(&mut self, out: &[u8]) -> Result<(), ChipError> {
        self.wait_ready().await?;
        self.send(out).await
    }

    /// A read command `op` into `out`: the status byte that comes first
    /// (DS §13.5.1), and the error a failed command reports there if
    /// `check`.
    async fn get(&mut self, op: u8, out: &mut [u8], check: bool) -> Result<u8, ChipError> {
        let mut buf = [0u8; 4];
        let buf = &mut buf[..=out.len()];
        self.exchange(&[op], &[], buf).await?;
        let status = buf[0];
        if check && failed(status) {
            return Err(ChipError::OpError(status));
        }
        out.copy_from_slice(&buf[1..]);
        Ok(status)
    }

    /// `ReadRegister` into `out` from `addr` (DS §13.2.2).
    async fn read_register(&mut self, addr: u16, out: &mut [u8]) -> Result<(), ChipError> {
        let [hi, lo] = addr.to_be_bytes();
        self.exchange(&[op::READ_REGISTER, hi, lo, 0], &[], out)
            .await
    }

    /// `WriteRegister` of `bytes` from `addr` (DS §13.2.1).
    async fn write_register(&mut self, addr: u16, bytes: &[u8]) -> Result<(), ChipError> {
        let [hi, lo] = addr.to_be_bytes();
        self.exchange(&[op::WRITE_REGISTER, hi, lo], bytes, &mut [])
            .await
    }

    /// The register at `addr` read and written back with `bits` set.
    async fn set_bits(&mut self, addr: u16, bits: u8) -> Result<(), ChipError> {
        let mut value = [0u8];
        self.read_register(addr, &mut value).await?;
        self.write_register(addr, &[value[0] | bits]).await
    }

    /// `addr` added to the retention list unless it is there.
    async fn retain(&mut self, addr: u16) -> Result<(), ChipError> {
        let mut list = [0u8; 1 + 2 * RETENTION_MAX];
        self.read_register(reg::RETENTION_LIST, &mut list).await?;
        let n = usize::from(list[0]).min(RETENTION_MAX);
        if list[1..1 + 2 * n]
            .chunks(2)
            .any(|a| a == addr.to_be_bytes())
        {
            return Ok(());
        }
        if n == RETENTION_MAX {
            return Err(ChipError::RetentionListFull);
        }
        list[0] += 1;
        list[1 + 2 * n..3 + 2 * n].copy_from_slice(&addr.to_be_bytes());
        self.write_register(reg::RETENTION_LIST, &list).await
    }
}

impl<T: Thermometer> Chip for Hardware<T> {
    type Error = ChipError;

    async fn reset(&mut self) -> Result<(), ChipError> {
        self.reset.set_low();
        Timer::after_micros(RESET_PULSE_US).await;
        self.reset.set_high();
        // BUSY is high from reset until the chip reaches STDBY_RC (DS §9.1).
        self.wait_ready().await
    }

    async fn wake(&mut self) -> Result<(), ChipError> {
        // GetStatus on a falling NSS edge, BUSY not waited for first: a
        // sleeping chip holds it high (DS §8.2.2, §13.1.7).
        self.send(&[op::GET_STATUS, 0]).await
    }

    async fn standby(&mut self, xosc: bool) -> Result<(), ChipError> {
        self.command(&[op::SET_STANDBY, xosc as u8]).await
    }

    async fn calibrate(&mut self) -> Result<(), ChipError> {
        // BUSY stays high through the calibration (DS §13.1.12).
        self.command(&[op::CALIBRATE, 0x7F]).await
    }

    async fn calibrate_image(&mut self) -> Result<(), ChipError> {
        self.command(&CALIBRATE_IMAGE).await
    }

    async fn configure(&mut self) -> Result<(), ChipError> {
        self.wait_ready().await?;
        // The DC-DC converter (DS §13.1.14); DIO2 drives the module's RF
        // switch (DS §13.3.5); LoRa (DS §13.4.2).
        self.send(&[op::SET_REGULATOR_MODE, 0x01]).await?;
        self.send(&[op::SET_DIO2_AS_RF_SWITCH_CTRL, 0x01]).await?;
        self.send(&[op::SET_PACKET_TYPE, 0x01]).await?;
        self.write_register(reg::LORA_SYNC_WORD, &self.sync_word.to_be_bytes())
            .await?;
        self.send(&[op::SET_BUFFER_BASE_ADDRESS, 0, 0]).await?;
        // Kept across the sleep of a duty-cycled receive.
        self.retain(reg::RX_GAIN).await?;
        self.retain(reg::TX_MODULATION).await?;
        // Transmit and receive end in STDBY_XOSC (DS Table 13-23).
        self.send(&[op::SET_RX_TX_FALLBACK_MODE, 0x30]).await?;
        self.send(&MODULATION).await?;
        self.set_bits(reg::TX_MODULATION, 1 << 2).await?;
        self.set_bits(reg::IQ_POLARITY, 1 << 2).await?;
        let all = sx1262::irq::ALL.to_be_bytes();
        self.send(&[
            op::SET_DIO_IRQ_PARAMS,
            all[0],
            all[1],
            all[0],
            all[1],
            0,
            0,
            0,
            0,
        ])
        .await?;
        // No symbol timeout (DS §13.4.9).
        self.send(&[op::SET_LORA_SYMB_NUM_TIMEOUT, 0]).await?;
        self.write_register(reg::RX_GAIN, &[RX_GAIN_POWER_SAVING])
            .await
    }

    async fn cad_params(&mut self) -> Result<(), ChipError> {
        self.command(&CAD_PARAMS).await
    }

    async fn set_tcxo(&mut self, delay: Duration) -> Result<(), ChipError> {
        let [a, b, c] = steps(delay, true);
        self.command(&[op::SET_DIO3_AS_TCXO_CTRL, TCXO_1V8, a, b, c])
            .await
    }

    async fn errors(&mut self) -> Result<(u16, u8), ChipError> {
        self.wait_ready().await?;
        let mut word = [0u8; 2];
        let status = self.get(op::GET_DEVICE_ERRORS, &mut word, false).await?;
        Ok((u16::from_be_bytes(word), status))
    }

    async fn clear_errors(&mut self) -> Result<(), ChipError> {
        self.wait_ready().await?;
        self.get(op::CLEAR_DEVICE_ERRORS, &mut [0u8; 2], false)
            .await
            .map(drop)
    }

    async fn set_frequency(&mut self, channel: Channel) -> Result<(), ChipError> {
        // Rounded to the nearest step.
        let steps = ((u64::from(channel.hz()) << 25) + XTAL_HZ / 2) / XTAL_HZ;
        let [a, b, c, d] = (steps as u32).to_be_bytes();
        self.command(&[op::SET_RF_FREQUENCY, a, b, c, d]).await
    }

    async fn set_packet_params(&mut self, preamble: u16, len: u8) -> Result<(), ChipError> {
        let [hi, lo] = preamble.to_be_bytes();
        // Explicit header, CRC on, IQ not inverted (DS §13.4.6).
        self.command(&[op::SET_PACKET_PARAMS, hi, lo, 0, len, 1, 0])
            .await
    }

    async fn set_tx_power(&mut self, dbm: i8) -> Result<(), ChipError> {
        self.wait_ready().await?;
        self.set_bits(reg::TX_CLAMP_CONFIG, 0b1_1110).await?;
        self.send(&PA_CONFIG).await?;
        let dbm = dbm.clamp(MIN_TX_DBM, MAX_TX_DBM);
        let power = (PA_ROW_TX_PARAMS - (PA_ROW_DBM - dbm)) as u8;
        self.send(&[op::SET_TX_PARAMS, power, RAMP_40_US]).await
    }

    async fn write_payload(&mut self, bytes: &[u8]) -> Result<(), ChipError> {
        self.wait_ready().await?;
        self.exchange(&[op::WRITE_BUFFER, 0], bytes, &mut []).await
    }

    async fn rx(&mut self) -> Result<(), ChipError> {
        // No timeout: continuous (DS §13.1.5).
        self.command(&[op::SET_RX, 0xFF, 0xFF, 0xFF]).await
    }

    async fn rx_duty_cycle(&mut self, rx: Duration, sleep: Duration) -> Result<(), ChipError> {
        let [a, b, c] = steps(rx, false);
        let [d, e, f] = steps(sleep, false);
        self.command(&[op::SET_RX_DUTY_CYCLE, a, b, c, d, e, f])
            .await
    }

    async fn cad(&mut self) -> Result<(), ChipError> {
        self.command(&[op::SET_CAD]).await
    }

    fn hold(&mut self, on: bool) {
        self.hold = on;
    }

    async fn tx(&mut self) -> Result<(), ChipError> {
        // No timeout (DS §13.1.4).
        self.command(&[op::SET_TX, 0, 0, 0]).await
    }

    async fn rssi(&mut self) -> Result<i16, ChipError> {
        self.wait_ready().await?;
        let mut raw = [0u8];
        self.get(op::GET_RSSI_INST, &mut raw, true).await?;
        // −raw/2 dBm (DS §13.5.4), rounded down.
        Ok((-i16::from(raw[0])) >> 1)
    }

    async fn irq_status(&mut self) -> Result<u16, ChipError> {
        self.wait_ready().await?;
        let mut flags = [0u8; 2];
        self.get(op::GET_IRQ_STATUS, &mut flags, true).await?;
        Ok(u16::from_be_bytes(flags))
    }

    async fn clear_irq(&mut self) -> Result<(), ChipError> {
        self.command(&[op::CLEAR_IRQ, 0xFF, 0xFF]).await
    }

    async fn await_irq(&mut self, timeout: Option<Duration>) -> Result<(), ChipError> {
        // Bounded if given: an operation whose interrupt never comes (wrong
        // wiring, the oscillator not starting) then fails, not hangs.
        match timeout {
            None => {
                self.dio1.wait_for_high().await;
                Ok(())
            }
            Some(t) => with_timeout(
                embassy_time::Duration::from_micros(t.as_micros()),
                self.dio1.wait_for_high(),
            )
            .await
            .map_err(|_| ChipError::Dio1),
        }
    }

    async fn read_frame(&mut self, buf: &mut [u8; MAX_FRAME]) -> Result<(u8, i16, i8), ChipError> {
        self.wait_ready().await?;
        let mut at = [0u8; 2];
        self.get(op::GET_RX_BUFFER_STATUS, &mut at, true).await?;
        let [len, offset] = at;
        self.exchange(
            &[op::READ_BUFFER, offset, 0],
            &[],
            &mut buf[..usize::from(len)],
        )
        .await?;
        let mut status = [0u8; 3];
        self.get(op::GET_PACKET_STATUS, &mut status, true).await?;
        // RssiPkt −raw/2 dBm, rounded down; SnrPkt in quarter dB, signed,
        // rounded to the nearest, halves up (DS §13.5.3).
        let rssi = (-2 * i16::from(status[0])) >> 2;
        let snr = (i16::from(status[1] as i8) + 2) >> 2;
        Ok((len, rssi, snr as i8))
    }

    async fn die_temperature(&mut self) -> Option<i16> {
        let quarters = self.temp.quarters().await;
        Some(quarters.clamp(i16::MIN.into(), i16::MAX.into()) as i16)
    }
}
