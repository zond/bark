//! The bench build, `--features bench` (README, "Bench build"): the node
//! build that also takes commands on the serial port, for the acceptance
//! and stress tests of `docs/bench-suite-2026-11-13.md`. No release sets
//! it.
//!
//! The commands are parsed in `bark_fw_logic::bench`. What they change
//! reaches the node through three things it already has: the application
//! the driver runs, here wrapped in [`App`], which offers a message as a
//! phone's is offered, asks for a burst as a phone's empty write to Ask
//! does, and tells the core the power it is told; the node's loop between
//! two steps ([`serve`]), which sets the transmit power, holds the
//! oscillator's cold delay at its floor and sends a carrier; and the
//! radio, wrapped in [`Logged`], which reads a channel at the level
//! `loud` asks for. `forget` asks the update over the mesh
//! ([`forget_gathered`]), as the phone's update asks it to give up the
//! image gathered; `forget store` erases what the node stored
//! ([`forget_store`]).
//!
//! The node's sources reach all of it as `crate::build`, which in a build
//! that is no bench build is `release.rs`: the same names, with nothing
//! behind them.

use core::cell::{Cell, RefCell};

use bark_driver::sx1262::{LbtRead, LbtTiming, Start, Sx1262};
use bark_driver::{tcxo, Clock, Driver, Outgoing, Ready, Request};
use bark_fw_logic::bench::{parse, Command, Power, LINE};
use bark_fw_logic::given_back::why_text;
use bark_fw_logic::line::Line;
use bark_fw_logic::notices::kind_text;
use bark_node::sender::Sender;
use bark_proto::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS, SYMBOL_TIME};
use bark_proto::wire::{BENCH_FIRST, FORMAT, MAX_PAYLOAD};
use bark_proto::{AppEvent, Duration, Frame, MsgId, NodeId, Position, Stored, MAX_FRAME};
use embassy_futures::select::{select, Either};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;

use bark_parts::radio::{MAX_TX_DBM, MIN_TX_DBM};

/// The bench build's sync word, 0x21 as the SX126x writes it: neither
/// the nodes' 0x12 (0x1424) nor LoRaWAN's 0x34 (0x3444) in either half,
/// so bench boards and nodes in range of each other drop each other's
/// frames in the radio. Otherwise a bench board would take a node at
/// home as a neighbour and gather its release, which has the higher
/// version, and the node would relay through boards a test silences.
pub const SYNC_WORD: u16 = 0x2414;

/// The log's ring, bytes. The bench build logs each frame it sends and
/// each check before it, three lines a heartbeat, so a burst at boot adds
/// 39 lines there (37 and 39 records dropped at `bark_parts::usb_log::RING`,
/// two boards, 2026-11-29): twice the size.
pub const LOG_RING: usize = bark_parts::usb_log::RING * 2;

mod discharge;
mod timing;

pub use discharge::BENCH as DISCHARGE_BENCH;
use timing::Beside;
pub use timing::{at, during, start, timed, Enter, Leave};

/// The radio the driver runs on.
pub type Radio<R> = Logged<R>;

/// The application and the radio the driver runs, under the bench's.
pub fn wrap<A, R>(app: A, radio: R) -> (App<A>, Logged<R>) {
    (App::from(app), Logged::new(radio))
}

/// After each of the driver's steps: the minute's lines, what the
/// commands asked of the driver, and the discharge log's sample. A wait
/// the node's loop begins only if given one, as a release build gives
/// none (`release.rs`).
pub fn after_step<'d, 'r, K: Clock, A: bark_driver::Host>(
    driver: &'d mut Driver<crate::node::Static, Logged<crate::radio::Radio<'r>>, K, App<A>>,
) -> Option<impl core::future::Future<Output = ()> + use<'d, 'r, K, A>> {
    Some(stepped(driver))
}

async fn stepped<K: Clock, A: bark_driver::Host>(
    driver: &mut Driver<crate::node::Static, Logged<crate::radio::Radio<'_>>, K, App<A>>,
) {
    let core = &driver.core().core;
    log_busy(core.busy(), core.home());
    // Handed over in this step and not given back in it: the core holds it.
    if let Some((id, len)) = driver.app_mut().handed.take() {
        log::info!("bench: send id={:08x} len={} taken", id.wire().0, len);
    }
    if ASKED.lock(|a| a.borrow().stall) {
        stall().await;
    }
    serve(driver).await;
    let sleepy = driver.core().core.sleepy();
    driver.app_mut().discharge.note(sleepy).await;
}

/// What the commands asked of the node and it has not yet done. Every
/// part of it is touched from tasks alone, in thread mode.
struct Asked {
    power: Power,
    message: Option<Message>,
    tx_dbm: Option<i8>,
    /// The least cold oscillator delay, held from now on.
    tcxo_floor: Option<Duration>,
    carrier: Option<(Channel, u32)>,
    /// The level every reading of a channel is given as, held from now
    /// on ([`Logged`]).
    loud: Option<(Channel, i16)>,
    /// A burst asked for, which the driver passes on as a phone's.
    scan: bool,
    /// A neighbour to ask for its status, passed on as a phone's ask.
    ask: Option<NodeId>,
    /// The node's loop to stop at its next step.
    stall: bool,
}

#[derive(Clone, Copy)]
struct Message {
    notify: bool,
    dst_pos: Position,
    dst_id: NodeId,
    len: usize,
    payload: [u8; MAX_PAYLOAD],
}

static ASKED: Mutex<ThreadModeRawMutex, RefCell<Asked>> = Mutex::new(RefCell::new(Asked {
    power: Power::Real,
    message: None,
    tx_dbm: None,
    tcxo_floor: None,
    carrier: None,
    loud: None,
    scan: false,
    ask: None,
    stall: false,
}));

/// A command changed [`ASKED`].
static WAKE: Signal<ThreadModeRawMutex, ()> = Signal::new();

/// The line being typed.
static TYPED: Mutex<ThreadModeRawMutex, RefCell<Line<LINE>>> =
    Mutex::new(RefCell::new(Line::new()));

/// The driver's transmit power after the last step, for the status.
static TX_DBM: Mutex<ThreadModeRawMutex, Cell<Option<i8>>> = Mutex::new(Cell::new(None));

/// What a command leaves to be awaited once its line is read.
enum Then {
    Nothing,
    Reboot,
    Forget,
    ForgetStore,
    Spin,
    Fault,
}

/// Takes what the host types, and carries out each command as its line
/// ends.
pub async fn host_input(data: &[u8]) {
    for &byte in data {
        let then = TYPED.lock(|t| {
            let mut t = t.borrow_mut();
            if !t.push(byte) {
                return Then::Nothing;
            }
            match t.text() {
                Ok(line) => execute(line),
                Err(e) => {
                    log::warn!("bench: line refused: {:?}", e);
                    Then::Nothing
                }
            }
        });
        match then {
            Then::Nothing => {}
            Then::Reboot => crate::update::reboot().await,
            Then::Forget => forget().await,
            Then::ForgetStore => forget_store().await,
            Then::Spin => spin().await,
            Then::Fault => fault().await,
        }
    }
}

/// Drops the image gathered and the versions given up, so that a run may
/// use versions an earlier run did, then reboots, after which neither the
/// core nor the store names the image; the update's task tells the core
/// of the drop, as for a phone's update, which the reboot makes moot.
async fn forget() {
    match forget_gathered().await {
        Ok(()) => {
            log::info!("bench: forgot the image gathered and the versions given up");
            crate::update::reboot().await
        }
        Err(why) => log::warn!("bench: forget refused: {}", why),
    }
}

/// Erases the store's pages, then reboots, so that the node boots with
/// nothing stored, as a board never run: a scenario's board built with no
/// place would otherwise boot fixed at the place an earlier run stored
/// (`bark_proto::Node::reset`). The store's task may write between the
/// erase and the reboot: a slot so written lands on a page whose head is
/// erased, which the next boot reads as nothing (`bark_fw_logic::store`);
/// only a turn, at a full page, would write a head.
async fn forget_store() {
    use embedded_storage_async::nor_flash::NorFlash;
    let (_, internal) = flashes().await;
    let store = bark_image::layout::STORE;
    match internal.part(store).erase(0, store.len).await {
        Ok(()) => {
            log::info!("bench: forgot the store: the record, the offset and the phones");
            crate::update::reboot().await
        }
        Err(_) => log::warn!("bench: forget store refused: the store was not erased"),
    }
}

/// The update over the mesh's flashes, from its task's start at boot.
/// Held in thread mode, where every task runs, as the MPSL's flash is no
/// `Sync`.
static FLASHES: embassy_sync::blocking_mutex::ThreadModeMutex<Cell<Option<Flashes>>> =
    embassy_sync::blocking_mutex::ThreadModeMutex::new(Cell::new(None));

type Flashes = (
    &'static crate::update::Flash,
    &'static crate::store::SharedFlash,
);

/// [`FLASHES`] was set.
static FLASHES_SET: Signal<ThreadModeRawMutex, ()> = Signal::new();

/// The flashes of the update over the mesh, as its task starts.
pub fn update_flashes(
    flash: &'static crate::update::Flash,
    internal: &'static crate::store::SharedFlash,
) {
    FLASHES.lock(|o| o.set(Some((flash, internal))));
    FLASHES_SET.signal(());
}

/// The flashes, once the update over the mesh's task has started.
async fn flashes() -> Flashes {
    loop {
        if let Some(f) = FLASHES.lock(Cell::get) {
            break f;
        }
        FLASHES_SET.wait().await;
    }
}

/// The image gathered and the versions given up are dropped, unless the
/// staged slot is taken.
async fn forget_gathered() -> Result<(), &'static str> {
    use crate::update::mesh;
    let (flash, internal) = flashes().await;
    // An image on trial reads as a swap asked for, and is refused here.
    if let Some(busy) = mesh::busy(flash) {
        return Err(busy.text());
    }
    // Taken once the task has opened its store, which so cannot undo it;
    // answered at once if it has none.
    if mesh::forget().await.is_none() {
        return Err("the staged slot is taken");
    }
    let page = internal.part(bark_image::layout::GIVEN_UP);
    bark_image::given_up::clear(page)
        .await
        .map_err(|_| "the page of versions given up was not erased")
}

/// The table of a running image whose header proves nothing under the
/// keys this build holds, made as a forger makes one: the signed bytes and
/// the first slot's signature, named with that slot's key, its entries
/// still to be made (bench scenario `a8-forged-update`). A table is
/// handed its pieces as they travel, and a table's first pieces as data
/// pieces, indices 0 on, decode to themselves (`bark_image::code`).
pub fn forged_table(header: &[u8; bark_image::HEADER_LEN]) -> Option<bark_image::pieces::Table> {
    use bark_image::code::PIECE;
    use bark_image::pieces::{held, Table, TABLE_HEAD};
    use bark_image::sign::SIGNED_LEN;
    let h = bark_image::Header::decode(header).ok()?;
    let image = held(h.length, h.version, header[SIGNED_LEN])?;
    let mut head = [0u8; TABLE_HEAD];
    head[..SIGNED_LEN].copy_from_slice(&header[..SIGNED_LEN]);
    head[SIGNED_LEN..].copy_from_slice(&header[SIGNED_LEN + 1..TABLE_HEAD + 1]);
    let mut table = Table::seek(image);
    for i in 0..image.pieces(0) {
        let mut piece = [0u8; PIECE];
        let at = usize::from(i) * PIECE;
        if at < TABLE_HEAD {
            let n = (TABLE_HEAD - at).min(PIECE);
            piece[..n].copy_from_slice(&head[at..at + n]);
        }
        table.take(i, &piece);
    }
    table.decode().then(|| {
        log::warn!(
            "bench: the running image's header proves nothing here; served as a forger serves it, key={}",
            image.key
        );
        table
    })
}

/// The block the update over the mesh was decoding at its last step.
static DECODING: Mutex<ThreadModeRawMutex, Cell<Option<u8>>> = Mutex::new(Cell::new(None));

/// The update over the mesh stepped its store: a line as a block's decode
/// starts, so that a run can count the task's polls from here to the line
/// of the block decoded.
pub fn update_stepped(
    decoding: impl FnOnce() -> Option<u8>,
) -> Option<impl core::future::Future<Output = ()>> {
    let now = decoding();
    let began = now.filter(|_| DECODING.lock(|d| d.replace(now)) != now)?;
    Some(async move {
        embassy_futures::yield_now().await;
        log::info!("update: block {} decoding", began);
    })
}

/// Stop every task, as a task that never yields does, once the log has
/// reached the host: the watchdog's to end (README, "Hangs and faults").
async fn spin() -> ! {
    log::warn!("bench: spinning, every task stopped, until the watchdog resets the node");
    crate::LOGGER.flushed_wait().await;
    loop {
        cortex_m::asm::nop();
    }
}

/// Stop the node's loop for ever, the other tasks running on, as a step
/// that waits for what never comes: the watchdog's to end (README, "Hangs
/// and faults").
async fn stall() -> ! {
    log::warn!("bench: the node's loop stalled, the other tasks running, until the watchdog resets the node");
    core::future::pending().await
}

/// Fault once the log has reached the host: a read past the end of RAM,
/// a bus fault, and should that read pass, an undefined instruction. The
/// next boot logs the handler's record (`fault.rs`).
async fn fault() -> ! {
    log::warn!("bench: faulting");
    crate::LOGGER.flushed_wait().await;
    // SAFETY: none; the read is meant to fault.
    unsafe { core::ptr::read_volatile(bark_image::layout::RAM.end() as *const u32) };
    cortex_m::asm::udf()
}

/// Carries out `line`, all but what it leaves to be awaited.
fn execute(line: &str) -> Then {
    log::info!("bench> {}", line);
    let command = match parse(line) {
        Ok(c) => c,
        Err(why) => {
            log::warn!("bench: {}", why);
            return Then::Nothing;
        }
    };
    ASKED.lock(|a| {
        let mut a = a.borrow_mut();
        match command {
            Command::Send {
                to,
                at,
                payload,
                notify,
            } => {
                // Held in RAM, so lost to a reset before the core takes
                // it: said, so that no command goes unanswered.
                if a.message.is_some() {
                    log::warn!("bench: message refused: the one before is still held");
                    return;
                }
                log::info!("bench: message held until the core takes it");
                let mut bytes = [0; MAX_PAYLOAD];
                let len = payload.write(&mut bytes);
                a.message = Some(Message {
                    notify,
                    dst_pos: at,
                    dst_id: to,
                    len,
                    payload: bytes,
                });
            }
            Command::Power(p) => {
                a.power = p;
                log::info!("bench: power {:?}", p);
            }
            Command::TxPower(dbm) => a.tx_dbm = Some(dbm.clamp(MIN_TX_DBM, MAX_TX_DBM)),
            Command::Tcxo(us) => {
                let floor = Duration::from_micros(us.into()).clamp(tcxo::MIN, tcxo::MAX);
                a.tcxo_floor = Some(floor);
                log::info!("bench: tcxo floor {} us", floor.as_micros());
            }
            Command::Carrier { channel, seconds } => a.carrier = Some((channel, seconds)),
            Command::Loud(loud) => {
                a.loud = loud;
                match loud {
                    Some((c, dbm)) => log::info!("bench: loud ch={} dbm={}", c.index(), dbm),
                    None => log::info!("bench: loud off"),
                }
            }
            Command::Flip => {
                log::info!("bench: flipping the role");
                crate::button::hold();
            }
            Command::Scan => {
                log::info!("bench: asking who is in reach");
                a.scan = true;
            }
            Command::Ask(id) => {
                log::info!("bench: asking {:02x?} for its status", id.0);
                a.ask = Some(id);
            }
            Command::Stall => a.stall = true,
            Command::Reboot
            | Command::Status
            | Command::Forget
            | Command::ForgetStore
            | Command::Spin
            | Command::Fault => {}
        }
    });
    match command {
        Command::Reboot => return Then::Reboot,
        Command::Forget => return Then::Forget,
        Command::ForgetStore => return Then::ForgetStore,
        Command::Spin => return Then::Spin,
        Command::Fault => return Then::Fault,
        Command::Status => status(),
        _ => WAKE.signal(()),
    }
    Then::Nothing
}

/// What the 10 s line does not carry: the reset that started this boot,
/// and what the bench told the node.
fn status() {
    let (power, floor, loud) = ASKED.lock(|a| {
        let a = a.borrow();
        (a.power, a.tcxo_floor, a.loud)
    });
    let tx_dbm = TX_DBM.lock(Cell::get);
    log::info!(
        "bench: status reset={} power={:?} tx_dbm={:?} tcxo_floor_us={:?} loud={:?} stack_used={} of {}",
        bark_fw_logic::reset::Cause(crate::boot::facts().reset.map_or(0, |c| c.0)),
        power,
        tx_dbm,
        floor.map(|f| f.as_micros()),
        loud.map(|(c, dbm)| (c.index(), dbm)),
        crate::stack::used(),
        crate::stack::size()
    );
}

/// How often [`log_busy`] logs: each channel is read every 13 s and its
/// estimate moves by a 138th a reading (spec "Busy estimate").
const BUSY_EVERY: embassy_time::Duration = embassy_time::Duration::from_secs(60);

/// When [`log_busy`] logs next.
static BUSY_AT: Mutex<ThreadModeRawMutex, Cell<Option<embassy_time::Instant>>> =
    Mutex::new(Cell::new(None));

/// Once a minute: each channel's busy estimate in tenths of a percent and
/// its noise floor, with the home channel, which the move rule compares
/// (spec "Channel moves").
fn log_busy(busy: &bark_proto::tables::busy::BusyEstimator, home: Channel) {
    use bark_proto::tables::busy::ONE;
    let now = embassy_time::Instant::now();
    if BUSY_AT.lock(Cell::get).is_some_and(|at| now < at) {
        return;
    }
    BUSY_AT.lock(|at| at.set(Some(now + BUSY_EVERY)));
    let mut tenths = [0u16; bark_proto::radio::CHANNELS as usize];
    let mut floors = [0i16; bark_proto::radio::CHANNELS as usize];
    for c in Channel::all() {
        let i = usize::from(c.index());
        tenths[i] = (u64::from(busy.fraction(c)) * 1000 / u64::from(ONE)) as u16;
        floors[i] = busy.noise_floor_dbm(c);
    }
    log::info!(
        "bench: busy home={} tenths={:?} floor_dbm={:?}",
        home.index(),
        tenths,
        floors
    );
    timing::log_minute();
}

/// The node's application under the bench's commands: a message is offered
/// after whatever the application itself has, and the power the bench
/// tells it is the core's.
pub struct App<A> {
    inner: A,
    /// The power last given to the driver.
    reported: Option<bool>,
    /// The battery's discharge log, which only this build writes
    /// (`bench/discharge.rs`).
    discharge: discharge::Log,
    /// The bench's message handed to the core in this step, its long ID
    /// and length, until the step's end says whether the core kept it.
    handed: Option<(MsgId, usize)>,
}

impl<A> From<A> for App<A> {
    fn from(inner: A) -> App<A> {
        log::warn!("bench build: commands on the serial port (--features bench)");
        if crate::gps::NO_FIX {
            log::warn!("bench build: no fix handed to the node (BARK_NO_FIX)");
        }
        if crate::ext_flash::NO_EXT_FLASH {
            log::warn!("bench build: the external flash taken as absent (BARK_NO_EXT_FLASH)");
        }
        App {
            inner,
            reported: None,
            discharge: discharge::Log::open(),
            handed: None,
        }
    }
}

// The node's loop reads the application it wraps.
impl<A> core::ops::Deref for App<A> {
    type Target = A;
    fn deref(&self) -> &A {
        &self.inner
    }
}

impl<A> core::ops::DerefMut for App<A> {
    fn deref_mut(&mut self) -> &mut A {
        &mut self.inner
    }
}

impl<A> App<A> {
    /// What a command gives the driver or the node's loop now.
    fn asked(&self, offer: bool) -> Option<Ready> {
        ASKED.lock(|a| {
            let a = a.borrow();
            let power = a.power.told().or(Some(crate::power::reported()));
            if power != self.reported || a.scan || a.ask.is_some() || (offer && a.message.is_some())
            {
                Some(Ready::Driver)
            } else if a.tx_dbm.is_some() || a.carrier.is_some() {
                Some(Ready::Own)
            } else {
                None
            }
        })
    }
}

impl<A: bark_driver::Host> bark_driver::Host for App<A> {
    async fn ready(&mut self, offer: bool) -> Ready {
        loop {
            match select(self.inner.ready(offer), WAKE.wait()).await {
                Either::First(ready) => return ready,
                Either::Second(()) => {
                    if let Some(ready) = self.asked(offer) {
                        return ready;
                    }
                }
            }
        }
    }
}

impl<A: bark_driver::App> bark_driver::App for App<A> {
    fn request(&mut self) -> Option<Request> {
        self.inner.request().or_else(|| {
            ASKED.lock(|a| {
                let mut a = a.borrow_mut();
                match core::mem::take(&mut a.scan) {
                    true => Some(Request::Scan),
                    false => a.ask.take().map(Request::Ask),
                }
            })
        })
    }

    fn take(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        self.inner.take(payload).or_else(|| {
            let t = ASKED.lock(|a| a.borrow_mut().message.take())?;
            payload[..t.len].copy_from_slice(&t.payload[..t.len]);
            // Logged as taken at the step's end (`stepped`), as a phone's
            // is (`node/app.rs`), for `scripts/bench.py texts`, unless the
            // core gives it back at once: one it has had, for no way.
            self.handed = Some((MsgId::of(t.dst_pos, t.dst_id, &t.payload[..t.len]), t.len));
            Some(Outgoing {
                dst_pos: t.dst_pos,
                dst_id: t.dst_id,
                len: t.len,
                notify: t.notify,
                tag: Sender::Bench.tag(),
            })
        })
    }

    fn message(&mut self, event: &AppEvent) {
        match event {
            // Logged, not sent again: the bench's script decides.
            AppEvent::GivenBack {
                msg_id,
                retry_at,
                why,
                tag,
            } if Sender::of(*tag) == Sender::Bench => {
                if self.handed.is_some_and(|(id, _)| id == *msg_id) {
                    self.handed = None;
                }
                let wait = retry_at.since(crate::clock::core_now());
                log::warn!(
                    "bench: message id={:08x} given back why={} retry_in_ms={}",
                    msg_id.wire().0,
                    why_text(*why),
                    wait.as_micros() / 1000
                );
            }
            AppEvent::Notice { msg_id, kind, tag } if Sender::of(*tag) == Sender::Bench => {
                log::info!(
                    "bench: notice id={:08x} kind={}",
                    msg_id.wire().0,
                    kind_text((*kind).into())
                );
            }
            _ => self.inner.message(event),
        }
    }
}

impl<A: bark_driver::Board> bark_driver::Board for App<A> {
    fn power(&mut self) -> Option<bool> {
        let real = self.inner.power();
        let told = ASKED.lock(|a| a.borrow().power.told());
        self.reported = told.or(real);
        self.reported
    }

    async fn battery(&mut self) -> Option<u16> {
        let mv = self.inner.battery().await;
        if let Some(mv) = mv {
            self.discharge.read(mv);
        }
        mv
    }

    fn report(&mut self) -> Option<bark_driver::Report> {
        self.inner.report()
    }

    fn store(&mut self, stored: &Stored) {
        self.inner.store(stored)
    }

    fn gps(&mut self, gps: bark_driver::Gps) {
        self.inner.gps(gps)
    }

    fn fix_time(&mut self, time: bark_driver::utc::FixTime) {
        self.inner.fix_time(time)
    }
}

impl<A: bark_driver::Updates> bark_driver::Updates for App<A> {
    fn told(&mut self) -> Option<bark_proto::UpdateStore> {
        self.inner.told()
    }

    fn takes(&mut self, image: &bark_proto::update::Image) -> bool {
        self.inner.takes(image)
    }

    fn seek(&mut self, image: &bark_proto::update::Image) {
        self.inner.seek(image)
    }

    fn gather(&mut self, image: &bark_proto::update::Image) {
        self.inner.gather(image)
    }

    fn store_piece(&mut self, piece: &bark_proto::update::Piece) {
        self.inner.store_piece(piece)
    }

    async fn serve(&mut self, frame: &mut Frame) -> bool {
        self.inner.serve(frame).await
    }
}

/// Between two of the driver's steps: the transmit power asked for, the
/// cold delay raised to its floor, after the boot's search or a probe
/// below set it lower, and the carrier.
async fn serve<C: bark_driver::WithBattery, K: Clock, A: bark_driver::Host>(
    driver: &mut Driver<C, Logged<crate::radio::Radio<'_>>, K, A>,
) {
    let (tx_dbm, floor, carrier) = ASKED.lock(|a| {
        let mut a = a.borrow_mut();
        (a.tx_dbm.take(), a.tcxo_floor, a.carrier.take())
    });
    if let Some(dbm) = tx_dbm {
        driver.set_tx_dbm(dbm);
        log::info!("bench: tx_dbm={}", dbm);
    }
    // Lent only to change it: the driver takes a lent radio as having
    // left its channel, and would lose the reading its start is due.
    if let Some(floor) = floor.filter(|&f| driver.radio().cold().delay < f) {
        let radio = driver.radio_mut();
        let was = radio.cold().delay;
        radio.set_cold_delay(floor);
        log::info!(
            "bench: cold starts take {} us, the floor, not {}",
            floor.as_micros(),
            was.as_micros()
        );
    }
    TX_DBM.lock(|t| t.set(Some(driver.tx_dbm())));
    if let Some((channel, seconds)) = carrier {
        let dbm = driver.tx_dbm();
        send_carrier(driver.radio_mut(), channel, seconds, dbm).await;
    }
}

/// The carrier's frames: two bytes, a bench frame's first (README,
/// Console), which every node rejects, behind the longest preamble that
/// ends in time, so that the channel is busy, to listen-before-talk's CAD
/// and to its reading alike, from the first frame to the last.
const CARRIER_LEN: u8 = 2;

/// Transmit on `channel` for `seconds`, frame after frame, at `dbm`. A
/// bench transmission: it keeps to no duty cycle.
async fn send_carrier(
    radio: &mut Logged<crate::radio::Radio<'_>>,
    channel: Channel,
    seconds: u32,
    dbm: i8,
) {
    let mut frame = Frame {
        channel,
        preamble_symbols: MIN_PREAMBLE_SYMBOLS,
        len: CARRIER_LEN,
        bytes: [0; MAX_FRAME],
    };
    frame.bytes[..2].copy_from_slice(&[BENCH_FIRST, FORMAT]);
    let shortest = time_on_air(CARRIER_LEN, MIN_PREAMBLE_SYMBOLS).as_micros();
    // The part of a frame that is not its preamble.
    let rest = shortest - SYMBOL_TIME.as_micros() * u64::from(MIN_PREAMBLE_SYMBOLS);
    let start = embassy_time::Instant::now();
    let end = start + embassy_time::Duration::from_secs(seconds.into());
    log::info!(
        "bench: carrier ch={} for {} s at {} dBm",
        channel.index(),
        seconds,
        dbm
    );
    let mut frames = 0u32;
    loop {
        let now = embassy_time::Instant::now();
        if now >= end || (end - now).as_micros() < shortest {
            break;
        }
        let left = (end - now).as_micros();
        let symbols = (left - rest) / SYMBOL_TIME.as_micros();
        frame.preamble_symbols = symbols.clamp(MIN_PREAMBLE_SYMBOLS.into(), u16::MAX.into()) as u16;
        if let Err(e) = bark_driver::Radio::transmit(radio, &frame, dbm).await {
            log::warn!("bench: carrier: {}", e);
            break;
        }
        frames += 1;
    }
    log::info!(
        "bench: carrier ended frames={} ms={}",
        frames,
        start.elapsed().as_millis()
    );
}

/// A check without a reading: its phases, and what ran beside it.
type NoReading = (LbtTiming, Beside);

/// The radio with each transmission logged as it ends, its channel and
/// its time on air, and each listen-before-talk with its reading: the
/// bench's check of a skipped heartbeat asks which board sent then, and
/// what the node read (`scripts/checks.py`). A check that got no reading
/// inside its CAD also says why: a read woken after the CAD's sampling was
/// not made, one in time the chip answered with none; and how the
/// oscillator started for it. Each reading the core is given is logged,
/// and one of the home channel beside a read of the receiver as it runs,
/// which can read a fixed level once it has run a while (roadmap D225).
/// Under `loud`, every reading of its channel, the busy sweep's and the
/// home channel's alike, is the level asked for: the chip's frequency
/// says which channel a reading is of, as the driver reads only while
/// listening. Listen-before-talk reads as measured.
pub struct Logged<R> {
    radio: R,
    /// The last listen-before-talk, logged once the frame it let through
    /// is sent, or at the next: a line between the two would delay the
    /// frame. Its phases, and what ran beside it, if it got no reading.
    checked: Option<(Channel, bool, i16, Option<NoReading>)>,
}

impl<R> Logged<R> {
    pub fn new(radio: R) -> Logged<R> {
        Logged {
            radio,
            checked: None,
        }
    }

    fn log_checked(&mut self) {
        let Some((channel, preamble, dbm, none)) = self.checked.take() else {
            return;
        };
        log::info!(
            "lbt ch={} preamble={} dbm={}",
            channel.index(),
            preamble,
            dbm
        );
        if let Some((t, beside)) = none {
            let (start, off, delay) = match t.start {
                Start::Running => ("running", None, None),
                Start::Restart { gap, delay } => ("restart", Some(gap), Some(delay)),
                Start::Cold { gap, delay } => ("cold", gap, Some(delay)),
            };
            log::info!(
                "bench: no reading ch={} wake_us={} late={} start={} off_us={} delay_us={} cad_us={} entered_us={} read_us={} {}",
                channel.index(),
                t.wake.as_micros(),
                t.wake > bark_driver::sx1262::CAD_SAMPLING,
                start,
                Us(off),
                Us(delay),
                t.cad.as_micros(),
                t.entered.as_micros(),
                t.read.as_micros(),
                beside
            );
        }
    }
}

/// Milliseconds, or `-` for none.
struct Ms(Option<Duration>);

impl core::fmt::Display for Ms {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(d) => write!(f, "{}", d.as_micros() / 1000),
            None => f.write_str("-"),
        }
    }
}

/// Microseconds, or `-` for none.
struct Us(Option<Duration>);

impl core::fmt::Display for Us {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(d) => write!(f, "{}", d.as_micros()),
            None => f.write_str("-"),
        }
    }
}

// The node's loop reads the radio it wraps.
impl<R> core::ops::Deref for Logged<R> {
    type Target = R;
    fn deref(&self) -> &R {
        &self.radio
    }
}

impl<R> core::ops::DerefMut for Logged<R> {
    fn deref_mut(&mut self) -> &mut R {
        &mut self.radio
    }
}

impl<'a> bark_driver::Radio for Logged<crate::radio::Radio<'a>> {
    type Error = <crate::radio::Radio<'a> as bark_driver::Radio>::Error;
    const DEAF_TO: Option<NodeId> = <crate::radio::Radio<'a> as bark_driver::Radio>::DEAF_TO;

    async fn listen(&mut self, channel: Channel) -> Result<bool, Self::Error> {
        self.radio.listen(channel).await
    }

    async fn listen_afresh(&mut self, channel: Channel) -> Result<(), Self::Error> {
        self.radio.listen_afresh(channel).await
    }

    async fn sniff(&mut self, channel: Channel) -> Result<(), Self::Error> {
        self.radio.sniff(channel).await
    }

    async fn wait(&mut self) -> Result<(), Self::Error> {
        self.radio.wait().await
    }

    async fn service(
        &mut self,
        buf: &mut [u8; MAX_FRAME],
    ) -> Result<bark_driver::Heard, Self::Error> {
        self.radio.service(buf).await
    }

    async fn lbt(&mut self, channel: Channel) -> Result<(bool, i16), Self::Error> {
        self.log_checked();
        // As the radio's own listen-before-talk, its phases kept.
        timing::check_begins();
        let t = Sx1262::lbt(&mut self.radio, channel).await?;
        let beside = timing::check_ends();
        let inside = matches!(self.radio.lbt_read(), LbtRead::Inside);
        let none = (inside && t.inside_dbm.is_none()).then_some((t, beside));
        self.checked = Some((channel, t.busy, t.dbm, none));
        Ok((t.busy, t.dbm))
    }

    async fn rssi(&mut self) -> Result<i16, Self::Error> {
        let dbm = self.radio.rssi().await?;
        let loud = ASKED.lock(|a| a.borrow().loud);
        Ok(match loud {
            Some((c, level)) if self.radio.held().freq == Some(c) => level,
            _ => dbm,
        })
    }

    async fn transmit(
        &mut self,
        frame: &Frame,
        dbm: i8,
    ) -> Result<bark_driver::TxTiming, Self::Error> {
        let sent = bark_driver::Radio::transmit(&mut self.radio, frame, dbm).await;
        // After it, so that the log takes no time between the
        // listen-before-talk and the frame.
        log::info!(
            "tx ch={} airtime_us={}",
            frame.channel.index(),
            time_on_air(frame.len, frame.preamble_symbols).as_micros()
        );
        self.log_checked();
        sent
    }

    fn recover(&mut self) {
        self.radio.recover()
    }

    async fn handed(&mut self, channel: Channel, dbm: i16, kept: Option<bark_driver::Kept>) {
        log::info!("rssi ch={} dbm={}", channel.index(), dbm);
        let Some(kept) = kept else {
            return;
        };
        // The receiver keeps listening: the read is a register's, as
        // measured, under `loud` too.
        let running = match self.radio.rssi().await {
            Ok(dbm) => dbm,
            Err(e) => {
                log::warn!("bench: home reading: {}", e);
                return;
            }
        };
        log::info!(
            "bench: home ch={} kept_dbm={} kept_age_ms={} running_dbm={} running_ms={}",
            channel.index(),
            dbm,
            kept.age.as_micros() / 1000,
            running,
            Ms(kept.running)
        );
    }
}
