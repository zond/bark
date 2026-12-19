//! The controller and the MPSL under it: their memory and their start,
//! the AES and random numbers the host takes from them, and the node's
//! address.

use bark_link::phones::RECORDS;
use bark_link::ATT_MTU;
use embassy_nrf::{peripherals, rng, Peri};
use nrf_mpsl::{raw as mpsl_raw, MultiprotocolServiceLayer};
use nrf_sdc::{self as sdc, SoftdeviceController};
use static_cell::StaticCell;
use trouble_host::prelude::*;

use super::{ADV_SETS, LINKS};

/// Link-layer buffers each way: the controller's default for transmit,
/// three (`SDC_DEFAULT_TX_PACKET_COUNT`, `sdc.h`), and as many to receive.
const LL_BUFFERS: u8 = 3;
/// The link-layer payload: the ATT MTU and the 4-byte L2CAP header in one
/// packet (roadmap D119).
const LL_PAYLOAD: u16 = ATT_MTU + 4;

// The controller's memory for the peripheral links, the advertising sets,
// each of a legacy advertisement's 31 bytes, and the default filter accept
// list of 8, by the formulas of `sdc.h` (`SDC_MEM_PER_PERIPHERAL_LINK`,
// `SDC_MEM_PERIPHERAL_LINKS_SHARED`, `SDC_MEM_PER_ADV_SET`, `SDC_MEM_FAL`),
// which are upper bounds; the controller's own count is logged at boot.
const LL_OVERHEAD: usize = 15;
const LL_DEFAULT: usize = 27;
const PER_LINK: usize = 923
    + 2 * (LL_BUFFERS as usize * (LL_PAYLOAD as usize + LL_OVERHEAD) - (LL_DEFAULT + LL_OVERHEAD));
const LINKS_SHARED: usize = 17;
pub(super) const ADV_DATA: usize = 31;
const ADV_SET: usize = (5184 + ADV_DATA * 18) / 10;
const FAL: usize = 4 + 8 * 8;
const SDC_MEM: usize = LINKS * PER_LINK + LINKS_SHARED + ADV_SETS * ADV_SET + FAL;

/// What the MPSL takes.
pub struct MpslParts {
    pub rtc0: Peri<'static, peripherals::RTC0>,
    pub timer0: Peri<'static, peripherals::TIMER0>,
    pub temp: Peri<'static, peripherals::TEMP>,
    pub ppi19: Peri<'static, peripherals::PPI_CH19>,
    pub ppi30: Peri<'static, peripherals::PPI_CH30>,
    pub ppi31: Peri<'static, peripherals::PPI_CH31>,
}

/// Start the MPSL, once, on the 32.768 kHz clock's source found at boot
/// (`bark_image::lfclk`): it starts the clock again on any other source,
/// which a running watchdog's hold on the clock does not allow. The
/// accuracy it is told is the bound that holds whatever crystal is fitted
/// (`bark_fw_logic::lfclk`): a figure too small would narrow the windows
/// in which the controller listens for the phone. The RC oscillator is
/// calibrated as often as the MPSL recommends, which holds it to its own
/// bound.
pub fn mpsl(
    p: MpslParts,
    source: bark_image::lfclk::Source,
) -> &'static MultiprotocolServiceLayer<'static> {
    static MPSL: StaticCell<MultiprotocolServiceLayer<'static>> = StaticCell::new();
    let lfclk = match source {
        bark_image::lfclk::Source::Crystal => mpsl_raw::mpsl_clock_lfclk_cfg_t {
            source: mpsl_raw::MPSL_CLOCK_LF_SRC_XTAL as u8,
            rc_ctiv: 0,
            rc_temp_ctiv: 0,
            accuracy_ppm: bark_fw_logic::lfclk::CRYSTAL_BOUND_PPM as u16,
            skip_wait_lfclk_started: mpsl_raw::MPSL_DEFAULT_SKIP_WAIT_LFCLK_STARTED != 0,
        },
        bark_image::lfclk::Source::Rc => mpsl_raw::mpsl_clock_lfclk_cfg_t {
            source: mpsl_raw::MPSL_CLOCK_LF_SRC_RC as u8,
            rc_ctiv: mpsl_raw::MPSL_RECOMMENDED_RC_CTIV as u8,
            rc_temp_ctiv: mpsl_raw::MPSL_RECOMMENDED_RC_TEMP_CTIV as u8,
            accuracy_ppm: bark_fw_logic::lfclk::RC_CALIBRATED_PPM as u16,
            skip_wait_lfclk_started: mpsl_raw::MPSL_DEFAULT_SKIP_WAIT_LFCLK_STARTED != 0,
        },
    };
    // One timeslot session: the stored state's flash writes (`store.rs`).
    static SESSIONS: StaticCell<nrf_mpsl::SessionMem<1>> = StaticCell::new();
    let parts = nrf_mpsl::Peripherals::new(p.rtc0, p.timer0, p.temp, p.ppi19, p.ppi30, p.ppi31);
    let mpsl = MultiprotocolServiceLayer::with_timeslots(
        parts,
        crate::Irqs,
        lfclk,
        SESSIONS.init(nrf_mpsl::SessionMem::new()),
    )
    // The errno as a number: the error's `Debug` names every errno.
    .unwrap_or_else(|e| panic!("the MPSL did not start: {}", i32::from(e)));
    MPSL.init(mpsl)
}

/// Build the controller: a peripheral that advertises, in two sets with
/// the extended advertising commands (spec "Phone link", The guests'
/// bits), with the data length extension (roadmap D119).
pub fn controller(
    p: sdc::Peripherals<'static>,
    rng: Peri<'static, peripherals::RNG>,
    mpsl: &'static MultiprotocolServiceLayer<'static>,
) -> Result<SoftdeviceController<'static>, sdc::Error> {
    static RNG: StaticCell<rng::Rng<'static, embassy_nrf::mode::Blocking>> = StaticCell::new();
    static MEM: StaticCell<sdc::Mem<SDC_MEM>> = StaticCell::new();
    // Privacy: once a phone bonds, the host puts its identity key in the
    // controller's resolving list, and its run ends if a command of the
    // list fails; the controller takes them only with privacy (`sdc.h`,
    // `sdc_support_le_privacy`).
    //
    // The library with extended advertising is the one that is also
    // central (`Cargo.toml`), which keeps memory for one central link
    // unless told otherwise (`SDC_DEFAULT_CENTRAL_COUNT`, `sdc.h`): the node
    // is never central, so none.
    let builder = sdc::Builder::new()?
        .support_ext_adv()
        .support_peripheral()
        .support_dle_peripheral()
        .support_le_privacy()
        .central_count(0)?
        .peripheral_count(LINKS as u8)?
        .adv_count(ADV_SETS as u8)?
        .buffer_cfg(LL_PAYLOAD, LL_PAYLOAD, LL_BUFFERS, LL_BUFFERS)?;
    let need = builder.required_memory()?;
    crate::boot::note(|f| f.controller = Some((need, SDC_MEM)));
    // Bias correction makes the generator's bits uniform (nRF52840 Product
    // Specification, RNG); it is off at reset. The host's keys and nonces
    // come from it through LE Rand, with no generator of the host's own
    // between.
    let rng = rng::Rng::new_blocking(rng);
    rng.set_bias_correction(true);
    builder.build(p, RNG.init(rng), mpsl, MEM.init(sdc::Mem::new()))
}

/// The BLE host's AES-128 (`vendor/README.md`), on the chip's AES block.
/// While the controller is enabled, the block is reached only through the
/// MPSL's function, which shares it with the controller (`sdc_soc.h`).
#[no_mangle]
fn trouble_host_aes128(key: &[u8; 16], block: &mut [u8; 16]) {
    let clear = *block;
    // SAFETY: the MPSL is started in `main` before the host exists, and the
    // three buffers are 16 bytes each, as the function reads and writes.
    // `clear` is on the stack, in the RAM the block reads directly.
    unsafe {
        mpsl_raw::mpsl_ecb_block_encrypt_extended(
            key.as_ptr(),
            clear.as_ptr(),
            block.as_mut_ptr(),
            mpsl_raw::MPSL_ECB_CLEARTEXT_IN_LOCAL_RAM,
        )
    }
}

/// The BLE host's random numbers (`vendor/README.md`), from the
/// controller's LE Rand (Bluetooth Core Vol 4 Part E §7.8.23), which draws
/// on the chip's generator given to the controller in [`controller`] and is
/// specified fit for keys (Vol 2 Part H §2). The host draws them in its
/// pairing's synchronous steps, so the controller's command is called
/// directly, not through the host's asynchronous HCI path.
#[no_mangle]
pub(super) fn trouble_host_random(dest: &mut [u8]) {
    for chunk in dest.chunks_mut(8) {
        let mut out = sdc::raw::sdc_hci_cmd_le_rand_return_t { random_number: 0 };
        // SAFETY: the controller is built before the host exists, and its
        // commands are synchronous calls from thread mode, so none is in
        // progress when this one starts.
        let status = unsafe { sdc::raw::sdc_hci_cmd_le_rand(&mut out) };
        // A key from a failed draw would be guessable.
        assert!(status == 0, "LE Rand failed: {status:#x}");
        chunk.copy_from_slice(&out.random_number.to_le_bytes()[..chunk.len()]);
    }
}

/// The controller's resolving list, which holds each bonded phone's
/// identity key so that the controller knows the phone's changing address
/// (Bluetooth Core Vol 6 Part B §4.7): checked at boot against the
/// records, as the controller's documentation does not give its size, and
/// logged if it is short.
pub(super) fn resolving_list() {
    let mut out = sdc::raw::sdc_hci_cmd_le_read_resolving_list_size_return_t {
        resolving_list_size: 0,
    };
    // SAFETY: the controller is built before the host runs, and its
    // commands are synchronous calls from thread mode, so none is in
    // progress when this one starts.
    let status = unsafe { sdc::raw::sdc_hci_cmd_le_read_resolving_list_size(&mut out) };
    let size = out.resolving_list_size;
    match (status, usize::from(size) >= RECORDS) {
        (0, true) => {}
        (0, false) => log::error!(
            "ble: resolving list holds {} keys, the {} records need {}: phones past it go unknown",
            size,
            RECORDS,
            RECORDS
        ),
        (e, _) => log::error!("ble: LE Read Resolving List Size failed: {:#x}", e),
    }
}

/// The node's random static address: the factory's DEVICEADDR (nRF52840
/// Product Specification, FICR), its top two bits set as a static address
/// has them (Vol 6 Part B §1.3.2.1).
pub(super) fn address() -> Address {
    let ficr = embassy_nrf::pac::FICR;
    let low = ficr.deviceaddr(0).read().to_le_bytes();
    let high = ficr.deviceaddr(1).read().to_le_bytes();
    Address::random([
        low[0],
        low[1],
        low[2],
        low[3],
        high[0],
        high[1] | 0b1100_0000,
    ])
}
