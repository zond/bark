//! What every image does about an update (`bark_image::boot`,
//! `docs/mesh-update-2026-10-25.md`): it says which image it is, finds at
//! boot whether the loader swapped it in ([`started`]), feeds the watchdog
//! the loader started for its trial, which runs on until the next reset
//! (nRF52840 Product Specification, WDT: once started it cannot be
//! stopped), and on a boot with none starts one of its own
//! ([`watchdog`]). An image is staged, committed and rebooted into through
//! the same functions here ([`stage`], [`commit`], [`reboot`]) however it
//! came, so that every way checks the same.

use core::cell::RefCell;

use bark_image::boot::{
    cut, start, swap_requested, swapped_back, Admitted, Shared, StageError, Stager, Started,
};
use bark_image::layout::{LOADER, PAGE};
use bark_image::sign::{Key, KEYS};
use bark_image::{Header, HEADER_LEN};
use bark_node::battery::BatteryLevels;
use embassy_nrf::nvmc::Nvmc;
use embassy_nrf::{peripherals, wdt, Peri};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};

use embedded_storage::nor_flash::NorFlash;
use embedded_storage_async::nor_flash::NorFlash as AsyncNorFlash;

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

/// This image's version, from `BARK_IMAGE_VERSION` at build time, 0
/// without it. An image is staged only above the running one's. Kept
/// under its own symbol so that `scripts/image.py` reads it from the ELF
/// and the header can never say another.
#[used]
#[no_mangle]
pub static BARK_IMAGE_VERSION: u32 = match option_env!("BARK_IMAGE_VERSION") {
    Some(v) => decimal(v),
    None => 0,
};

/// The keys an image to stage must be signed by one of: the project's,
/// and in a bench-only build the bench key as well (`build.rs`). Kept under
/// its own symbol so that `scripts/uf2.py` and `scripts/image.py` read
/// them from the ELF.
#[used]
#[no_mangle]
pub static BARK_SIGNING_KEYS: [Key; KEYS] = include!(concat!(env!("OUT_DIR"), "/keys.rs"));

/// What a bench image does instead of confirming itself, from
/// `BARK_UPDATE_BENCH` at build time (roadmap Phase 2, the loader's rows).
enum Bench {
    /// Runs on and never confirms: the watchdog ends its trial.
    Unconfirmed,
    /// Panics: the soft reset ends its trial.
    Panic,
    /// Spins with the executor blocked: the watchdog ends its trial.
    Hang,
    /// Tries to erase the loader's first page, which the loader's write
    /// protection must stop with a bus fault. Should it get through, the
    /// board's bootloader finds nothing to start and waits for a UF2.
    EraseLoader,
    /// A node on the boot that swapped it in drops every frame it receives
    /// ([`deaf`]): gathered over the mesh, it hears no node and resets
    /// itself, so that the loader swaps the previous image back, which
    /// gives it up; staged from the phone, it keeps itself and hears no one
    /// until the next reset, for the app's warning. Any other boot hears,
    /// so a holder flashed by UF2 serves it.
    Deaf,
}

const BENCH: Option<Bench> = match option_env!("BARK_UPDATE_BENCH") {
    None => None,
    Some(v) if same(v, "unconfirmed") => Some(Bench::Unconfirmed),
    Some(v) if same(v, "panic") => Some(Bench::Panic),
    Some(v) if same(v, "hang") => Some(Bench::Hang),
    Some(v) if same(v, "erase-loader") => Some(Bench::EraseLoader),
    Some(v) if same(v, "deaf") => Some(Bench::Deaf),
    Some(_) => panic!("BARK_UPDATE_BENCH is unconfirmed, panic, hang, erase-loader or deaf"),
};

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

/// A build-time variable as a number; the build fails on anything else.
pub const fn decimal(s: &str) -> u32 {
    let b = s.as_bytes();
    assert!(!b.is_empty(), "a build-time number is empty");
    let mut v: u32 = 0;
    let mut i = 0;
    while i < b.len() {
        assert!(b[i].is_ascii_digit(), "a build-time number has a non-digit");
        v = v * 10 + (b[i] - b'0') as u32;
        i += 1;
    }
    v
}

/// The internal flash, shared by everything that reads or writes it.
pub type Flash = Shared<Nvmc<'static>>;

/// The flash behind `nvmc`, once.
pub fn flash(nvmc: Nvmc<'static>) -> &'static Flash {
    static FLASH: static_cell::StaticCell<Flash> = static_cell::StaticCell::new();
    FLASH.init(Mutex::new(RefCell::new(nvmc)))
}

/// The image is kept: tells [`feed`], which feeds a watchdog the boot
/// found running only from then on.
static KEPT: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// Where the image stands after [`started`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Kept by the loader, now or before.
    Kept,
    /// On trial: a reset swaps the previous image back until the image is
    /// confirmed (`bark_image::boot::confirm`) and [`kept`] is called.
    OnTrial,
    /// A bench image that does not confirm itself.
    Unconfirmed,
}

/// What [`started`] found.
#[derive(Clone, Copy)]
pub struct Boot {
    /// Where the image stands. The caller calls [`kept`] once it is kept.
    pub standing: Standing,
    /// This is the boot that swapped the image in.
    pub first: bool,
    /// The length of the image a swap has just put in place, at that
    /// boot, for the time the swap took.
    pub swapped: Option<u32>,
    /// A swap back has just put this image in place again, as the state
    /// page read before the start said, or that read failed.
    pub back: bool,
    /// The loader refused the staged image at this boot.
    pub refused: bool,
}

impl Boot {
    /// A bench image that never confirms.
    const UNCONFIRMED: Boot = Boot {
        standing: Standing::Unconfirmed,
        first: false,
        swapped: None,
        back: false,
        refused: false,
    };
}

/// The program has started, its radio up: tell the loader's record so
/// (`bark_image::boot::start`), which keeps an image a person staged and
/// leaves one that came over the mesh on trial, and log what it found.
/// Until the image is kept, a reset swaps the previous image back. It
/// writes the internal flash through the NVMC directly, so it runs before
/// anything else writes it.
///
/// `loader` says whether the loader counted a pass of its own before this
/// boot (`bark_image::kept::Word::Loader`).
pub fn started(flash: &Flash, loader: bool) -> Boot {
    // What the loader protected, as the ACL reads back (nRF52840 Product
    // Specification, ACL): all zeros if this image runs without it.
    for n in 0..2 {
        let acl = embassy_nrf::pac::ACL.acl(n);
        log::info!(
            "update: acl {} start={:#x} len={:#x} write={:?}",
            n,
            acl.addr().read(),
            acl.size().read(),
            acl.perm().read().write()
        );
    }
    match BENCH {
        None | Some(Bench::Deaf) => {}
        Some(Bench::EraseLoader) => {
            log::warn!("bench image: erasing the loader's first page");
            let page = LOADER.start..LOADER.start + PAGE;
            let erased = flash.lock(|f| f.borrow_mut().erase(page.start, page.end));
            log::error!(
                "the loader's page erase returned {:?}: not protected",
                erased
            );
            return Boot::UNCONFIRMED;
        }
        Some(Bench::Unconfirmed) => {
            log::warn!("bench image: not confirming");
            return Boot::UNCONFIRMED;
        }
        Some(Bench::Panic) => panic!("bench image: panicking before it confirms"),
        Some(Bench::Hang) => {
            log::warn!("bench image: hanging before it confirms");
            loop {
                cortex_m::asm::nop();
            }
        }
    }
    // Read before `start`, which ends it, and whatever `start` then does:
    // a read that fails is taken as a swap back, which bounds less.
    let back = swapped_back(flash) != Ok(false);
    let started = start(flash, loader);
    let on_trial = match started {
        Ok(Started::Normal) => false,
        Ok(Started::Confirmed) => {
            log::info!("update: version {} confirmed", BARK_IMAGE_VERSION);
            false
        }
        Ok(Started::OnTrial) => {
            log::info!(
                "update: version {} on trial: it confirms once it hears a node, within {} s",
                BARK_IMAGE_VERSION,
                HEARD_WITHIN.as_secs()
            );
            true
        }
        Ok(Started::Reverted { gave_up }) => {
            log::warn!(
                "update: the new image did not confirm itself, or the swap did not copy it whole; version {} is back",
                BARK_IMAGE_VERSION
            );
            match gave_up {
                Some(v) => log::warn!("update: version {} given up: never gathered again", v),
                None => log::warn!("update: the image swapped back is not named; none given up"),
            }
            false
        }
        Ok(Started::Refused { checked: true }) => {
            log::warn!(
                "update: the loader refused the staged image: the external flash failed before the swap began"
            );
            false
        }
        Ok(Started::Refused { checked: false }) => {
            log::warn!(
                "update: the loader refused the staged image: its header or hash was wrong, or the external flash failed as it was checked"
            );
            false
        }
        Ok(Started::Unoffered) => {
            log::warn!("update: a reset kept the staged image from the loader");
            false
        }
        Err(e) => {
            log::error!("update: confirming failed: {:?}", e);
            false
        }
    };
    // What a bench loader noted in the record of the last update's resets;
    // nothing from any other loader.
    match cut::recorded(flash) {
        Ok(cuts) => cuts
            .iter()
            .flatten()
            .for_each(|c| log::info!("update: {}", c)),
        Err(e) => log::error!("update: reading the record failed: {:?}", e),
    }
    let first = matches!(started, Ok(Started::Confirmed | Started::OnTrial));
    Boot {
        standing: match on_trial {
            true => Standing::OnTrial,
            false => Standing::Kept,
        },
        first,
        swapped: first.then(|| recorded(flash)).flatten().map(|h| h.length),
        back,
        refused: matches!(started, Ok(Started::Refused { .. })),
    }
}

/// The header of the image the record names: the one a commit staged,
/// and after a swap the one swapped in.
pub fn recorded(flash: &Flash) -> Option<Header> {
    use embedded_storage::nor_flash::ReadNorFlash;
    let mut b = [0u8; HEADER_LEN];
    let at = bark_image::layout::RECORD.start + bark_image::record::HEADER_AT;
    flash.lock(|f| f.borrow_mut().read(at, &mut b)).ok()?;
    Header::decode(&b).ok()
}

/// The image is kept: the watchdog is fed from now on.
pub fn kept() {
    KEPT.signal(());
    LOOP.lock(|l| {
        let mut l = l.borrow_mut();
        *l = match core::mem::replace(&mut *l, Fed::Not) {
            Fed::Waiting(dog, running) => handle(dog, running).map_or(Fed::Not, Fed::Feeding),
            other => other,
        };
    });
}

/// Whether this is a bench image whose node is deaf on the boot that
/// swapped it in ([`Bench::Deaf`]).
pub const DEAF: bool = matches!(BENCH, Some(Bench::Deaf));

/// How long an image gathered over the mesh waits to hear a node, from its
/// start (`bark_proto::update::heard_within`): 585.9 s.
pub const HEARD_WITHIN: Duration = Duration::from_micros(
    bark_proto::update::heard_within(&bark_proto::Config::DEFAULT).as_micros(),
);

// The watchdog, fed only once the image is kept, bounds the wait: it
// resets an image that hangs, or whose own deadline never fires, 600 s
// after the loader's last feed, just before the jump.
const _: () = assert!(HEARD_WITHIN.as_micros() < bark_image::TRIAL_SECONDS as u64 * 1_000_000);

/// The watchdog's configuration, the loader's for a trial
/// (`bark_image::lfclk::TRIAL_WATCHDOG`). Its timeout,
/// [`bark_image::TRIAL_SECONDS`], is the one every boot after an update
/// runs with in any case, as nothing stops a watchdog but a reset
/// (Product Specification, WDT).
fn config() -> wdt::Config {
    let w = bark_image::lfclk::TRIAL_WATCHDOG;
    let mut c = wdt::Config::default();
    c.timeout_ticks = w.crv;
    c.action_during_sleep = w.sleep;
    c.action_during_debug_halt = w.halt;
    c
}

// The trial's timeout, as the firmware's watchdog logic counts it.
const _: () = assert!(
    bark_image::lfclk::TRIAL_WATCHDOG.crv
        == bark_fw_logic::watchdog::crv(bark_image::TRIAL_SECONDS)
);

// The longest the feeding task can wait for the processor is the
// console's `commit` (`bark-console`), which hashes a staged image in one
// call: 7.4 s over the external flash's bus and the SHA-256 beside it.
// Every other stretch between two awaits is under a few seconds (README,
// "Hangs and faults").
const _: () = assert!(bark_fw_logic::watchdog::holds(
    bark_fw_logic::watchdog::crv(bark_image::TRIAL_SECONDS),
    bark_image::boot::time::bus_us(bark_image::layout::ACTIVE.len as u64)
));

/// The watchdog as the boot found it.
pub enum Watchdog {
    /// Running already: the loader's for a trial, or one started before a
    /// soft reset, which runs on through it.
    Running(Peri<'static, peripherals::WDT>, wdt::Config),
    /// Started now, by this boot.
    Started(wdt::WatchdogHandle),
    /// None, as the watchdog refused to start: never, as no watchdog ran.
    None,
}

/// The watchdog, started if none runs; once, at boot, after the
/// 32.768 kHz clock has its source, which a running watchdog holds
/// (`bark_image::lfclk`). One running is left untouched, as the driver
/// would feed it: a trial ends 600 s after the loader's last feed.
pub fn watchdog(dog: Peri<'static, peripherals::WDT>) -> Watchdog {
    if let Some(running) = wdt::Config::try_new(&dog) {
        return Watchdog::Running(dog, running);
    }
    match wdt::Watchdog::try_new::<_, 1>(dog, config()) {
        Ok((_, [handle])) => Watchdog::Started(handle),
        Err(_) => Watchdog::None,
    }
}

/// The watchdog as the node's loop feeds it ([`fed`]).
enum Fed {
    /// Not fed: none runs, or one runs with handles this image does not
    /// know, which is logged.
    Not,
    /// Found running, the loader's for a trial or one from before a soft
    /// reset: fed only once the image is kept, as the loader's watchdog is
    /// what ends a trial whose image hangs.
    Waiting(Peri<'static, peripherals::WDT>, wdt::Config),
    /// Fed at each step.
    Feeding(wdt::WatchdogHandle),
}

static LOOP: Mutex<CriticalSectionRawMutex, RefCell<Fed>> = Mutex::new(RefCell::new(Fed::Not));

/// A handle on the running watchdog of configuration `running`, read back
/// from it, so this cannot fail but for handles this image does not know.
fn handle(
    dog: Peri<'static, peripherals::WDT>,
    running: wdt::Config,
) -> Option<wdt::WatchdogHandle> {
    match wdt::Watchdog::try_new::<_, 1>(dog, running) {
        Ok((_, [handle])) => Some(handle),
        Err(_) => {
            log::error!("watchdog: runs with handles this image does not know");
            None
        }
    }
}

/// Hand the watchdog to the node's loop, which feeds it after each step
/// ([`fed`]), so that it resets a node whose loop has stopped as well as
/// one whose executor has; once, at boot.
pub fn fed_by_loop(dog: Watchdog) {
    let (fed, from) = match dog {
        Watchdog::Started(handle) => (Fed::Feeding(handle), ""),
        Watchdog::Running(dog, running) => (Fed::Waiting(dog, running), ", once the image is kept"),
        Watchdog::None => {
            log::error!("watchdog: refused to start");
            return;
        }
    };
    log::info!(
        "watchdog: {} s, fed at each step of the node's loop{}",
        bark_image::TRIAL_SECONDS,
        from
    );
    LOOP.lock(|l| *l.borrow_mut() = fed);
}

/// Feed the watchdog, from the node's loop after a step: nothing before the
/// image is kept, if the boot found the watchdog running.
pub fn fed() {
    LOOP.lock(|l| {
        if let Fed::Feeding(h) = &mut *l.borrow_mut() {
            h.pet();
        }
    });
}

/// Feed the watchdog twice in each timeout from a task of the executor every
/// other task runs on, so that a task that never yields starves it too
/// and the watchdog resets the board: the console's, which runs no node's
/// loop. One the boot found running is fed only once the image is kept:
/// the loader's watchdog is what ends a trial whose image hangs.
pub async fn feed(dog: Watchdog) {
    use bark_fw_logic::watchdog::{feed, feed_every_us, Feed};
    if feed(matches!(dog, Watchdog::Running(..))) == Feed::OnceKept {
        KEPT.wait().await;
    }
    let (mut handle, crv) = match dog {
        Watchdog::Started(handle) => (handle, config().timeout_ticks),
        // The configuration read back is the running one, so this cannot
        // fail but for handles this image does not know.
        Watchdog::Running(dog, running) => {
            let crv = running.timeout_ticks;
            match handle(dog, running) {
                Some(handle) => (handle, crv),
                None => return,
            }
        }
        Watchdog::None => {
            log::error!("watchdog: refused to start");
            return;
        }
    };
    let every = Duration::from_micros(feed_every_us(crv));
    log::info!(
        "watchdog: {} s, fed every {} s",
        2 * every.as_secs(),
        every.as_secs()
    );
    loop {
        handle.pet();
        Timer::after(every).await;
    }
}

/// Whether this image accepts the header `header`, before anything is
/// written: above its own version and signed by one of its keys
/// (`bark_image::sign`). The console's `stage` and the phone link's begin
/// both come here.
pub fn admit(header: &[u8; HEADER_LEN]) -> Result<Admitted, StageError> {
    bark_image::boot::admit(header, BARK_IMAGE_VERSION, &BARK_SIGNING_KEYS)
}

/// Start staging the image of the header `admitted` on `record`, `state`
/// and `dfu`. The hash is checked when the staging finishes ([`commit`]).
pub async fn stage<R, S, D>(
    record: R,
    state: S,
    dfu: D,
    admitted: Admitted,
) -> Result<Stager<R, S, D>, StageError>
where
    R: AsyncNorFlash,
    S: AsyncNorFlash,
    D: AsyncNorFlash,
{
    Stager::start(record, state, dfu, admitted).await
}

/// What the node runs on, for the rule on a swap.
#[derive(Clone, Copy, Debug, Default)]
pub struct Power {
    /// On external power, USB.
    pub external: bool,
    /// The battery's last reading, millivolts; 0 before one.
    pub battery_mv: u16,
}

/// Whether a swap may start on `power`: on external power, or on a
/// battery above the low level of spec "Sleepy nodes" (node.md
/// "Implementation notes"; roadmap D143).
pub fn swap_allowed(power: Power) -> bool {
    BatteryLevels::DESIGN.swap_allowed(power.external, power.battery_mv)
}

/// Why a commit was refused.
#[derive(Clone, Copy, Debug)]
pub enum Refused {
    /// Nothing is being staged.
    Nothing,
    /// On battery at or below the low level ([`swap_allowed`]).
    BatteryLow,
    /// The staged image's own checks ([`Stager::finish`]).
    Stage(StageError),
}

/// Check the image `staging` holds and ask the loader to swap it in at
/// the next boot, on `power`. The console's `commit` and the phone
/// link's both come here, so that every check applies to both. An image
/// not yet whole, or refused for the battery, stays staged, to be
/// finished or committed later; one its checks refuse is forgotten.
pub async fn commit<R, S, D>(
    staging: &mut Option<Stager<R, S, D>>,
    power: Power,
) -> Result<Header, Refused>
where
    R: AsyncNorFlash,
    S: AsyncNorFlash,
    D: AsyncNorFlash,
{
    let Some(s) = staging.as_ref() else {
        return Err(Refused::Nothing);
    };
    if s.next() != s.header().length {
        return Err(Refused::Stage(StageError::Incomplete { got: s.next() }));
    }
    if !swap_allowed(power) {
        return Err(Refused::BatteryLow);
    }
    // Taken only now, and moved straight into `finish`: taken first and
    // put back on a refusal, the stager took its room twice in the phone
    // link's tasks, 3 KiB of static RAM.
    staging
        .take()
        .ok_or(Refused::Nothing)?
        .finish()
        .await
        .map_err(Refused::Stage)
}

/// Whether a reboot may go ahead on `power`: refused only when it would
/// start a swap on a low battery ([`swap_allowed`]).
pub fn reboot_allowed(flash: &Flash, power: Power) -> bool {
    swap_requested(flash) != Ok(true) || swap_allowed(power)
}

/// Reset the chip, to let the loader swap, once `log` has reached the
/// host.
pub async fn reboot<F: crate::usb_log::Format, const N: usize>(
    log: &crate::usb_log::Logger<F, N>,
) -> ! {
    reboot_then(log, || {}).await
}

/// [`reboot`], with `last` done just before the reset.
pub async fn reboot_then<F: crate::usb_log::Format, const N: usize>(
    log: &crate::usb_log::Logger<F, N>,
    last: impl FnOnce(),
) -> ! {
    log::info!("reboot");
    log.flushed_wait().await;
    last();
    cortex_m::peripheral::SCB::sys_reset()
}
