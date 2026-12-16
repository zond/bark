//! The T-Echo's second-stage loader, where the board's bootloader jumps.
//!
//! At each boot it swaps in an image the firmware staged on the external
//! flash, once that image matches the length and hash the firmware
//! recorded; goes on with a swap a power cut stopped; or swaps the
//! previous image back when the new one did not confirm itself
//! (`bark_image::boot`). It starts an image a swap or a swap back put in
//! place only once it hashes to its header: a swap that copied the new
//! image wrongly is swapped back at once, and an image a swap back copied
//! wrongly is never started: the loader resets and hashes it again, until
//! a person loads an image through the board's bootloader (roadmap D308).
//! While a new image is on trial the watchdog runs, so that one that hangs is reset
//! and swapped back too; it holds the 32.768 kHz clock on its source until
//! a reset, so the loader first starts the clock as the firmware would
//! (`bark_image::lfclk`). Then it write-protects itself and everything
//! that boots the board, and jumps to the firmware. It holds no key and checks no signature: the running
//! firmware checks those before it stages.
//!
//! Only on the boots with a swap to do, or a swap back whose image has not
//! started, does it power the external flash: it raises the switched
//! rail, finds the chip, and lets the rail fall again before the jump, so
//! that the firmware starts from the board's state at reset. A chip that
//! does not answer, asked three times (`bark_image::ext_flash::TRIES`),
//! swaps nothing: the image the internal flash holds whole boots, and only
//! a swap stopped half way, which leaves none whole, or an image back not
//! whole, resets to try again (`bark_image::boot`, `without_chip`).
//!
//! It counts those resets in RAM (`bark_image::kept::Word::Loader`) and
//! tries again only after 1, 2, 4, ... of them, up to a day apart
//! (`bark_image::kept::acts`); at the passes between, it touches no flash
//! and sleeps until the watchdog resets it, so that a flash that keeps
//! failing wears neither flash.
//!
//! Built with `BARK_LOADER_BENCH=reset`, it resets the chip once in each
//! swap and once in each swap back, at a moment drawn from the RNG at the
//! boot that starts it (`bark_image::boot::cut`, roadmap D143), or at the
//! operation the record names, which the running image wrote there for a
//! bench script. Built with `BARK_LOADER_BENCH=rail`, it drops the
//! external flash's rail instead, once in each, until the reset or for a
//! while, and goes on: the driver fails what the silent chip did not do,
//! and the loader resets as on any flash error (roadmap D308).

#![no_std]
#![no_main]

use core::cell::RefCell;

use bark_board::flash::Held;
use bark_board::Cycles;
use bark_image::boot::cut::{
    prepare_cut, prepare_railed, written_by, Cutting, ExternalPartial, Partial, Plan, Railed, Side,
    Supply,
};
use bark_image::boot::{prepare, swap_pending, Boot, FlashError, Shared};
use bark_image::ext_flash::{Bus, Chip, RAIL_SETTLE_US};
use bark_image::kept::{acts, one_more, Word};
use bark_image::layout::{Region, ACTIVE, KEPT, PAGE, PROTECT_HIGH, PROTECT_LOW};
use bark_image::lfclk;
use cortex_m::peripheral::SCB;
use cortex_m_rt::{entry, exception, ExceptionFrame};
use embassy_boot_nrf::WatchdogFlash;
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::nvmc::Nvmc;
use embassy_nrf::pac::acl::vals::Write;
use embassy_nrf::pac::nvmc::vals::Wen;
use embassy_nrf::wdt;
use embassy_sync::blocking_mutex::Mutex;
use embedded_hal::delay::DelayNs;
use embedded_storage::nor_flash::NorFlash;

/// How this loader stops each swap and swap back once, from
/// `BARK_LOADER_BENCH` at build time: not at all, by a reset, or by the
/// external flash's rail dropped. Only a bench-only build takes it
/// (`BARK_BENCH_ONLY=1`, bark-fw/README.md), so that a bench loader never
/// goes out with a board that leaves the bench.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bench {
    None = 0,
    Reset = 1,
    Rail = 2,
}

const BENCH: Bench = {
    let bench = match option_env!("BARK_LOADER_BENCH") {
        None => Bench::None,
        Some(b) if same(b, "reset") => Bench::Reset,
        Some(b) if same(b, "rail") => Bench::Rail,
        Some(_) => panic!("BARK_LOADER_BENCH is reset, rail or unset"),
    };
    let only = match option_env!("BARK_BENCH_ONLY") {
        Some(o) => same(o, "1"),
        None => false,
    };
    if !matches!(bench, Bench::None) && !only {
        panic!("BARK_LOADER_BENCH needs BARK_BENCH_ONLY=1");
    }
    bench
};

/// [`BENCH`] as `bark-fw/scripts/uf2.py` reads it from the ELF: it packs
/// a bench loader only with a bench-only firmware.
#[used]
#[no_mangle]
static BARK_LOADER_BENCH: u32 = BENCH as u32;

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[entry]
fn main() -> ! {
    // SAFETY: nothing else runs: the board's bootloader has handed over,
    // and the firmware starts only when this function jumps to it.
    let p = unsafe { embassy_nrf::Peripherals::steal() };
    let flash: Shared<Nvmc> = Mutex::new(RefCell::new(Nvmc::new(p.NVMC)));
    let mut page = [0u8; PAGE as usize];
    let done = match swap_pending(&flash) {
        Ok(true) => {
            // The watchdog's clock: once the watchdog runs, the image can
            // no longer change its source.
            lfclk::probe(&mut Cycles);
            // The firmware takes the same for its own.
            let w = lfclk::TRIAL_WATCHDOG;
            let mut trial = wdt::Config::default();
            trial.timeout_ticks = w.crv;
            trial.action_during_sleep = w.sleep;
            trial.action_during_debug_halt = w.halt;
            let nvmc = flash.into_inner().into_inner();
            let watched = WatchdogFlash::start(nvmc, p.WDT, trial);
            if !acts(count()) {
                count_pass();
                wait();
            }
            let board = bark_board::take_board!(p);
            let (power, flash) = (board.power, board.flash);
            let on = |rail, pins| {
                let (chip, held) = bark_board::flash::on(pins);
                (chip, (rail, held))
            };
            match BENCH {
                Bench::None => swap(
                    &Mutex::new(RefCell::new(watched)),
                    power,
                    flash,
                    &mut page,
                    on,
                    |chip| chip,
                    prepare,
                ),
                Bench::Reset => {
                    let plan = Plan::new(draw());
                    let internal = Cutting::new(watched, InternalPartial, Side::Internal, &plan);
                    swap(
                        &Mutex::new(RefCell::new(internal)),
                        power,
                        flash,
                        &mut page,
                        on,
                        |chip| Cutting::new(chip, ExternalPartial, Side::External, &plan),
                        |i, e, page| prepare_cut(i, e, page, &plan),
                    )
                }
                Bench::Rail => {
                    let plan = Plan::rail(draw());
                    swap(
                        &Mutex::new(RefCell::new(watched)),
                        power,
                        flash,
                        &mut page,
                        |rail, pins| {
                            let (bus, held) = bark_board::flash::bus(pins);
                            let supply = Rail { rail, held };
                            (Chip::new(Railed::new(bus, supply, &plan)), ())
                        },
                        |chip| chip,
                        |i, e, page| prepare_railed(i, e, page, &plan),
                    )
                }
            }
        }
        Ok(false) => Ok(Boot::Normal),
        Err(e) => Err(e),
    };
    // A flash that fails half way through a swap, or an external flash
    // gone before it ends, leaves no image to run; the swap goes on from
    // where it stopped at the next boot. A bench loader's cut returns here
    // too. An image a swap back did not copy whole is not started, and is
    // hashed again at the next boot.
    if matches!(done, Err(_) | Ok(Boot::BackNotWhole)) {
        reset();
    }
    // Passes whose hashes and copies the firmware's mark does not bound:
    // its next boot takes the time away as not known, and learns of a
    // refusal (`bark_image::boot::start`).
    if matches!(done, Ok(Boot::KeptNew | Boot::Refused(_) | Boot::NotBack)) {
        count_pass();
    }
    feed();
    protect(0, PROTECT_LOW);
    protect(1, PROTECT_HIGH);
    // SAFETY: ACTIVE holds an image linked to run from its start, whose
    // first two words are its stack pointer and reset vector.
    unsafe {
        let core = cortex_m::Peripherals::steal();
        core.SCB.vtor.write(ACTIVE.start);
        cortex_m::asm::bootload(ACTIVE.start as *const u32)
    }
}

/// The switched rail's two enables, held high: the rail is `PWR_EN AND
/// (PWR_ON OR VBUS)` (`docs/external-flash-2026-11-06.md`, "The supply").
type RailPins = (Output<'static>, Output<'static>);

/// Prepare the boot with the external flash powered: the rail raised,
/// the chip put on its pins by `on`, which keeps what it is given, the
/// chip found, and everything let go again on return, the rail with it,
/// whose enable has a pull-down. `wrap` takes the chip as the swap sees
/// it, `run` is the swap.
fn swap<I: NorFlash, B: Bus, K, X: NorFlash>(
    internal: &Shared<I>,
    power: bark_board::Power,
    pins: bark_board::Flash,
    page: &mut [u8; PAGE as usize],
    on: impl FnOnce(RailPins, bark_board::Flash) -> (Chip<B>, K),
    wrap: impl FnOnce(Chip<B>) -> X,
    run: impl FnOnce(
        &Shared<I>,
        Option<&Shared<X>>,
        &mut [u8; PAGE as usize],
    ) -> Result<Boot, FlashError>,
) -> Result<Boot, FlashError> {
    let rail = (
        Output::new(power.radio_en, Level::High, OutputDrive::Standard),
        Output::new(power.rail_on, Level::High, OutputDrive::Standard),
    );
    Cycles.delay_us(RAIL_SETTLE_US);
    let (mut chip, _kept) = on(rail, pins);
    let found = chip.find().is_ok();
    let external = Mutex::new(RefCell::new(wrap(chip)));
    run(internal, found.then_some(&external), page)
}

/// A bench loader's hold on the external flash's supply: the rail, and
/// WP# and HOLD#, which with it high would feed the chip through its
/// protection diodes while it is down, as CS#, CLK and DI would.
struct Rail {
    rail: RailPins,
    held: Held,
}

impl Supply<bark_board::flash::Bus> for Rail {
    fn off(&mut self, bus: &mut bark_board::flash::Bus) {
        self.rail.0.set_low();
        self.rail.1.set_low();
        self.held.drive(Level::Low);
        bus.cs.set_low();
        bus.clk.set_low();
        bus.di.set_low();
    }

    fn on(&mut self, bus: &mut bark_board::flash::Bus) {
        self.rail.0.set_high();
        self.rail.1.set_high();
        bus.delay_us(RAIL_SETTLE_US);
        self.held.drive(Level::High);
    }
}

/// 32 random bits from the RNG, its bias corrected so that each bit is 0
/// or 1 evenly (nRF52840 Product Specification, RNG): a fresh draw at
/// every boot, with nothing kept.
fn draw() -> u32 {
    let rng = embassy_nrf::pac::RNG;
    rng.config().write(|w| w.set_dercen(true));
    rng.tasks_start().write_value(1);
    let mut v = 0;
    for _ in 0..4 {
        while rng.events_valrdy().read() == 0 {}
        rng.events_valrdy().write_value(0);
        v = v << 8 | u32::from(rng.value().read().value());
    }
    rng.tasks_stop().write_value(1);
    v
}

/// The internal flash's part of an operation (`bark_image::boot::cut`):
/// an erase as a partial erase as long as the erase had run, a write as
/// the words written by then.
struct InternalPartial;

impl<F: NorFlash> Partial<F> for InternalPartial {
    fn erase(&mut self, _: &mut F, from: u32, us: u32) -> Result<(), F::Error> {
        // A partial erase lasts whole milliseconds (Product Specification,
        // NVMC, ERASEPAGEPARTIALCFG).
        let ms = us / 1000;
        if ms > 0 {
            let nvmc = embassy_nrf::pac::NVMC;
            nvmc.config().write(|w| w.set_wen(Wen::Een));
            nvmc.erasepagepartialcfg()
                .write(|w| w.set_duration(ms as u8));
            nvmc.erasepagepartial().write_value(from);
            while !nvmc.ready().read().ready() {}
            nvmc.config().write(|w| w.set_wen(Wen::Ren));
        }
        Ok(())
    }

    fn write(&mut self, flash: &mut F, offset: u32, bytes: &[u8], us: u32) -> Result<(), F::Error> {
        let (done, _) = written_by(Side::Internal, offset, bytes.len() as u32, us);
        flash.write(offset, &bytes[..done as usize])
    }
}

/// Block writes and erases of `region` until the next reset, through ACL
/// region `n` (Product Specification, ACL: each region's registers take
/// one write, and only a reset clears them).
fn protect(n: usize, region: Region) {
    let acl = embassy_nrf::pac::ACL.acl(n);
    acl.addr().write_value(region.start);
    acl.size().write_value(region.len);
    acl.perm().write(|w| w.set_write(Write::Disable));
}

/// A panic is a bug here; reset, so that a fault that passes, such as a
/// flash read during a brown-out, does not leave the board stopped. The
/// board's bootloader still takes a double tap.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    reset()
}

/// A fault is a bug here too, and ends as a panic does.
#[exception]
unsafe fn HardFault(_: &ExceptionFrame) -> ! {
    reset()
}

/// Feed the watchdog, if it runs, at every reload register it enabled,
/// before the jump: the image starts with its whole period. A trial so
/// gets its 600 s, though a pass that wrote nothing, as `NotBack`, never
/// fed it; any other image feeds a watchdog it finds running at its start
/// (roadmap D253), so the feed only moves that earlier. A register written
/// while the watchdog is stopped does nothing (Product Specification,
/// WDT).
fn feed() {
    use embassy_nrf::pac::wdt::vals::Rr;
    let wdt = embassy_nrf::pac::WDT;
    let enabled = wdt.rren().read();
    for n in 0..8 {
        if enabled.rr(n) {
            wdt.rr(n).write(|w| w.set_rr(Rr::Reload));
        }
    }
}

/// Reset, counted ([`count_pass`]).
fn reset() -> ! {
    count_pass();
    SCB::sys_reset()
}

/// Wait for the watchdog's reset, touching nothing. It runs at every pass
/// that waits, started or taken up at its start, and resets within its
/// 600 s (`bark_image::TRIAL_SECONDS`). The rail is down, its enables
/// left at reset, and the processor sleeps, no interrupt enabled to wake
/// it: some 3 µA (nRF52840 Product Specification, System ON with RAM kept
/// and the 32.768 kHz clock running), not measured with the board's other
/// draws. A double tap still reaches the board's bootloader, which runs
/// first at every reset.
fn wait() -> ! {
    loop {
        cortex_m::asm::wfe();
    }
}

/// The loader's count's two words in RAM (`bark_image::kept::Word::Loader`).
/// The count lives in RAM, which a soft reset and the watchdog's keep; a
/// power cut loses it, and the next pass counts from 1.
fn words() -> *mut u32 {
    // SAFETY: KEPT is RAM below every section of the loader and of the
    // firmware (`bark_image::layout`), word-aligned, and the word and its
    // check lie within it.
    unsafe { (KEPT.start as *mut u32).add(Word::Loader.at()) }
}

/// The loader's count as RAM holds it.
fn count() -> [u32; 2] {
    let at = words();
    // SAFETY: as in `words`; nothing else runs.
    unsafe { [at.read_volatile(), at.add(1).read_volatile()] }
}

/// Count one more of the loader's passes beyond the one swap or swap back
/// the firmware bounds: one that ends in a reset, or that keeps the new
/// image after a swap back (`bark_image::kept::Word::Loader`). The
/// firmware's next boot then takes the time away as not known.
fn count_pass() {
    let at = words();
    let next = one_more(count());
    // SAFETY: as in `words`; nothing else runs.
    unsafe {
        at.write_volatile(next[0]);
        at.add(1).write_volatile(next[1]);
    }
}
