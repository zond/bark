//! The firmware's main loop around a protocol core.
//!
//! [`Driver`] feeds a [`Core`] what its [`Radio`] hears and its [`Clock`]
//! says, and carries out the actions the core emits, as
//! `docs/core-interface.md` requires of a driver. The radio, the clock and
//! the application are traits, so the loop that runs on the board also runs
//! on the host against a fake radio in a test.
//!
//! One step at a time: wait for the radio, the core's wakeup or the
//! application; hand the core the event; perform the one excursion it asked
//! for and hand it the completion. The radio keeps receiving meanwhile.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// One single-threaded executor polls every future, so none needs `Send`.
#![allow(async_fn_in_trait)]

#[cfg(test)]
extern crate std;

pub mod gnss;
pub mod record;
pub mod sx1262;
pub mod tcxo;
pub mod utc;

pub use sx1262::TxTiming;

use bark_proto::{
    Action, AppCommand, AppEvent, Core, Duration, Event, Frame, Instant, MsgId, NodeId, Platform,
    Position, SkipCause, Stored, Trace, UpdateStore, MAX_FRAME,
};
use core::fmt::Display;
use core::future::pending;

use bark_proto::radio::{time_on_air, Channel, CHANNELS, MIN_PREAMBLE_SYMBOLS, RSSI_SETTLE};
use bark_proto::sniff::LONG_PREAMBLE_SYMBOLS;
use bark_proto::time::earlier;
use bark_proto::update::{Image, Piece};
use bark_proto::wire::{Packet, MAX_PAYLOAD};
use embassy_futures::select::{select3, Either3};

/// Airtime of the longest frame with the long preamble: the longest a check
/// may be held for a reception in progress (`docs/core-interface.md`,
/// "Radio", rule 8).
pub const MAX_AIRTIME: Duration = time_on_air(MAX_FRAME as u8, LONG_PREAMBLE_SYMBOLS);

/// Wait between retuning and reading RSSI (spec "Busy estimate"); the
/// datasheet gives no settle time (SX1261/2 DS §13.5.4), the bench found one.
pub const RSSI_DWELL: Duration = RSSI_SETTLE;

/// How long a reading kept from a start on the resting channel stands
/// for it: one round of the busy sweep (spec "Busy estimate"). An older one
/// belongs to the round before. The design's round: a test that sets
/// another only changes how often the core asks.
pub const KEPT_FOR: Duration = bark_proto::node::SWEEP_INTERVAL;

/// RSSI reported for a failed reading: the top of the scale (GetRssiInst
/// gives −raw/2 dBm, raw ≥ 0; DS §13.5.4), so the core takes the channel as
/// busy rather than transmit on a reading it never got.
pub const FAILED_RSSI_DBM: i16 = 0;

/// Every channel, as a mask of bits by index.
const ALL_CHANNELS: u16 = (1 << CHANNELS) - 1;

/// How often the battery is read on battery (`docs/core-interface.md`,
/// "Application"). A minute late at the most a board draws (36 mA, a relay
/// with GPS tracking) is 0.6 mAh, under 0.1 % of the 767 mAh a board's cell
/// gave (spec "Sleepy nodes") and below a reading's noise.
pub const BATTERY_EVERY: Duration = Duration::from_secs(60);

/// The longest a step waits with nothing to do, so that a board's loop
/// that feeds its watchdog after each step feeds it at least this often
/// (`bark-fw/README.md`, "Hangs and faults"). As long as
/// [`BATTERY_EVERY`]: a node on battery, which reads its cell as often,
/// wakes no more for it.
pub const MAX_WAIT: Duration = BATTERY_EVERY;

/// How often a fault of the core or the application that can recur at
/// every event is logged, an empty readiness or a stuck wakeup: once a
/// minute shows it without filling the log.
pub const FAULT_LOG_EVERY: Duration = Duration::from_secs(60);

/// How late a wakeup that stays due is delivered again
/// (`docs/core-interface.md`, "Time"): a core that asks, after a wakeup,
/// for a time not after it would be woken again at once, for ever, and
/// the loop would never give the executor back. Held this long, it keeps
/// the processor a thousandth of the time at most, as a step takes under
/// a millisecond (`longest_handle_us`, `bark-fw/README.md`), and the
/// core's other deadlines, which the same wakeup serves, run this late.
pub const STUCK_WAKEUP_HOLD: Duration = Duration::from_secs(1);

/// What the radio found after [`Radio::wait`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A frame whose CRC passed; its bytes are in the buffer given to
    /// [`Radio::service`].
    Frame {
        /// Number of bytes.
        len: u8,
        /// Packet RSSI, dBm.
        rssi_dbm: i16,
        /// Packet SNR, dB.
        snr_db: i8,
        /// When the radio was seen to have it whole: the clock read right
        /// after its interrupt status showed it done, after its end and
        /// before its bytes are read.
        ended: Instant,
        /// The channel the radio was tuned to as it received it.
        channel: Channel,
    },
    /// A packet has begun (preamble or header seen) and is still arriving.
    Started,
    /// A packet ended without a frame.
    Failed(Failure),
    /// Nothing that concerns the core.
    Nothing,
}

/// Why a packet the radio began gave no frame. Counted apart: noise fails
/// at the header, a neighbouring channel's packet often fails the payload
/// (`docs/crc-failures-2026-11-10.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The header's CRC failed.
    Header,
    /// The header passed and the payload's CRC failed.
    Crc,
    /// The receive timed out.
    Timeout,
}

/// The node a bench build's radio is deaf to, from `BARK_IGNORE` (twelve
/// hex digits) at build time: boards on one desk all hear each other, so
/// two deaf to each other make a line through a third
/// (`docs/bringup-2026-11-06.md`). `None` in every other build.
pub const BENCH_DEAF_TO: Option<NodeId> = match option_env!("BARK_IGNORE") {
    None => None,
    Some(hex) => Some(node_id_of_hex(hex)),
};

/// A node ID from its twelve hex digits; any other text fails the build
/// when it is a constant's.
pub const fn node_id_of_hex(hex: &str) -> NodeId {
    let b = hex.as_bytes();
    assert!(b.len() == 2 * NodeId::LEN, "a node ID is twelve hex digits");
    let mut id = [0u8; NodeId::LEN];
    let mut i = 0;
    while i < b.len() {
        let digit = match b[i] {
            b'0'..=b'9' => b[i] - b'0',
            b'a'..=b'f' => b[i] - b'a' + 10,
            b'A'..=b'F' => b[i] - b'A' + 10,
            _ => panic!("a node ID is twelve hex digits"),
        };
        id[i / 2] = id[i / 2] << 4 | digit;
        i += 1;
    }
    NodeId(id)
}

/// The half-duplex LoRa radio at bark's modulation (spec "Physical layer").
pub trait Radio {
    /// A failure of the radio or its bus. `Display`, not `Debug`, for the
    /// log: the derived form of an error enum costs flash.
    type Error: Display;

    /// A node whose frames the driver drops; only a bench build has one
    /// ([`BENCH_DEAF_TO`]). They still keep the radio busy and show in its
    /// listen-before-talk.
    const DEAF_TO: Option<NodeId> = None;

    /// Listen on `channel` from whatever state the radio is in. Whether
    /// the receiver started: not if it listened there already.
    async fn listen(&mut self, channel: Channel) -> Result<bool, Self::Error>;

    /// Start the receiver on `channel` from whatever state the radio is
    /// in, even where it listens already.
    async fn listen_afresh(&mut self, channel: Channel) -> Result<(), Self::Error>;

    /// Receive duty-cycled on `channel` from whatever state the radio is in
    /// (`docs/core-interface.md`, "Radio", rule 10). It ends with the first
    /// packet that ends; the driver then starts it again.
    async fn sniff(&mut self, channel: Channel) -> Result<(), Self::Error>;

    /// While listening, wait until the radio has something to report.
    /// Cancel-safe: it only waits.
    async fn wait(&mut self) -> Result<(), Self::Error>;

    /// Find out what [`Radio::wait`] announced, reading a frame's bytes into
    /// `buf`. The radio keeps listening. Short, and not cancel-safe.
    async fn service(&mut self, buf: &mut [u8; MAX_FRAME]) -> Result<Heard, Self::Error>;

    /// Listen before talking on `channel`: one CAD, with the RSSI read
    /// `radio::RSSI_SETTLE` into it. Returns whether a preamble was seen
    /// and the reading in dBm. Leaves the radio not listening.
    async fn lbt(&mut self, channel: Channel) -> Result<(bool, i16), Self::Error>;

    /// Instantaneous RSSI on the channel being listened to, dBm.
    async fn rssi(&mut self) -> Result<i16, Self::Error>;

    /// Send `frame` on its channel at `dbm` conducted. Returns once it has
    /// left the antenna, with how long it took to start and to end. Leaves
    /// the radio not listening.
    async fn transmit(&mut self, frame: &Frame, dbm: i8) -> Result<TxTiming, Self::Error>;

    /// Bring the radio back as at boot before its next operation, as what
    /// it reads is no longer trusted ([`BusyRun`]). Leaves it not listening.
    fn recover(&mut self) {}

    /// The driver hands the core `dbm` for `Action::Rssi` on `channel`,
    /// kept from the receiver's last start there if `kept` says so. Only a
    /// bench build's radio does anything with it: it logs it.
    async fn handed(&mut self, channel: Channel, dbm: i16, kept: Option<Kept>) {
        let _ = (channel, dbm, kept);
    }
}

/// How a reading handed to the core was kept ([`Radio::handed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// How long ago it was read.
    pub age: Duration,
    /// How long the receiver has listened since it last started there,
    /// if the driver knows.
    pub running: Option<Duration>,
}

/// A monotonic clock in the core's units.
pub trait Clock {
    /// Now. Never decreases.
    fn now(&self) -> Instant;

    /// Resolves once `now() >= t`, possibly later. Cancel-safe.
    async fn at(&self, t: Instant);

    /// Returns once `now() >= t`, possibly later, keeping the processor
    /// meanwhile: no other task runs, only interrupts.
    fn hold(&self, t: Instant);
}

pub use bark_node::app::Outgoing;

/// What the application asks of the node besides a message to send
/// (`docs/core-interface.md`, "Application").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// It has the inbox's oldest message, this one: the node may forget
    /// it ([`Core::confirm`]).
    Confirm(MsgId),
    /// Set the node's position to this map point
    /// (`AppCommand::SetPosition`).
    SetPosition(Position),
    /// Clear the map point (`AppCommand::ClearMapPoint`).
    ClearMapPoint,
    /// Ask this neighbour for its status (`AppCommand::Ask`); its answer
    /// comes back to [`App::message`] as `AppEvent::Status`.
    Ask(NodeId),
    /// Ask who is in reach: begin a burst, which the relays in reach
    /// answer (`AppCommand::Scan`).
    Scan,
}

/// What the board reports besides its power and its battery
/// (`docs/core-interface.md`, "Application").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// A GPS fix that passed the receiver's check; accepted if it passes
    /// [`Core::fix_in_reach`] too: its time is then kept
    /// ([`Board::fix_time`]) and it is handed to the core as
    /// `Platform::Fix`.
    Fix(gnss::Checked),
    /// The GPS runs and its fixes stopped passing (`Platform::NoFix`);
    /// sent at the change.
    NoFix,
    /// The receiver's latest reading, the mean C/N0 of the satellites it
    /// used, the fix kept or dropped; 0 as it comes to rest
    /// (`Platform::Signal`, [`gnss::Fix::signal`]).
    Signal(u8),
    /// A person at the node forces the other role
    /// (`Platform::ForceRole`).
    ForceRole,
}

/// What the GPS is to do (`docs/core-interface.md`, "Application"): rest in
/// standby, search until an instant for one fix, or run all the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gps {
    /// In standby.
    Rest,
    /// Running until this instant, or until the driver says otherwise.
    Search(Instant),
    /// Running.
    Track,
}

/// What [`Host::ready`] resolved for (`docs/core-interface.md`,
/// "Application").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ready {
    /// Something for the driver: a request, a change of power or a
    /// message.
    Driver,
    /// Nothing for the driver: the step ends so the outer loop can serve
    /// the application from the core, such as a neighbour table page.
    Own,
}

/// The node's application (`docs/core-interface.md`, "Application").
pub trait App {
    /// The next request waiting, if any. The driver takes every one each
    /// time [`Host::ready`] resolves, before it offers a message.
    fn request(&mut self) -> Option<Request>;

    /// Hand over the waiting message: its payload into `payload`, the rest
    /// returned. Called only while the core accepts a message.
    fn take(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing>;

    /// What the core tells the application (`docs/core-interface.md`,
    /// "Application").
    fn message(&mut self, event: &AppEvent);
}

/// The node's board (`docs/core-interface.md`, "Application").
pub trait Board {
    /// Whether USB power is present now, if the node can tell.
    fn power(&mut self) -> Option<bool>;

    /// The battery's uncalibrated voltage in millivolts, or `None` if the
    /// board cannot read it. Asked only between radio operations, never
    /// while the radio transmits.
    async fn battery(&mut self) -> Option<u16>;

    /// The next report waiting, if any, taken as a request is
    /// ([`App::request`]).
    fn report(&mut self) -> Option<Report>;

    /// Keep `stored` across a reboot, for `NodeFacts::stored` at the next
    /// boot.
    fn store(&mut self, stored: &Stored);

    /// Run the GPS as `gps` says until told otherwise; fixes come back as
    /// [`Report::Fix`].
    fn gps(&mut self, gps: Gps);

    /// Keep the time of day an accepted fix gave (spec "Position", Time).
    fn fix_time(&mut self, time: utc::FixTime);
}

/// The store of the update's images and its policy
/// (`docs/core-interface.md`, "Application").
pub trait Updates {
    /// What the store next tells or asks the core, if anything, taken as
    /// a request is ([`App::request`]).
    fn told(&mut self) -> Option<UpdateStore>;

    /// Whether the store's policy takes `image`, which a neighbour that
    /// holds its proof offers, newer than what the node runs, holds and
    /// gathers (`Core::offered`): answered at once, as the driver hands
    /// the answer to the core after the step that heard the offer.
    fn takes(&mut self, image: &Image) -> bool;

    /// The node seeks `image`'s table (`Action::Seek`): keep its pieces in
    /// memory, those already kept if it is the image sought before, and
    /// once they are in decode and check them, answering at once
    /// `UpdateStore::Proof`, and keeping a table that proves until the
    /// core asks to gather it or seeks another image.
    fn seek(&mut self, image: &Image);

    /// Gather `image`, whose table proved (`Action::Gather`): the store
    /// begins it with that table once it is opened, resuming a gather of
    /// it that it kept, and answers `UpdateStore::Gather` with the blocks
    /// it holds. A store that cannot take an image now, or that no longer
    /// holds the table proven, does not answer.
    fn gather(&mut self, image: &Image);

    /// Keep this piece (`Action::StorePiece`): of the table sought if its
    /// block is 0, else of the image gathered, whose block it completes
    /// comes back as `UpdateStore::Block`.
    fn store_piece(&mut self, piece: &Piece);

    /// Fill in the bytes of the piece `frame`'s header names, from
    /// `wire::PIECE_HEADER_LEN` on (`Action::Serve`); whether it did.
    async fn serve(&mut self, frame: &mut Frame) -> bool;
}

/// What hosts the core beside its radio and its clock: its application,
/// its board and its update's store, and the one wait for all three.
pub trait Host: App + Board + Updates {
    /// Resolves when something new arrived since it last resolved: a
    /// request, a report or a word of the update's store, a change of
    /// power or, if `offer`, a message ([`Ready::Driver`], only when the
    /// driver will get something); or work for the outer loop
    /// ([`Ready::Own`]). `offer` is whether the core accepts a message
    /// now. Cancel-safe (`docs/core-interface.md`, "Application").
    async fn ready(&mut self, offer: bool) -> Ready;
}

/// Counters for the log, and the timings that say whether the loop keeps
/// up with the radio (`docs/firmware-adapter-2026-10-15.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Events handed to the core.
    pub events: u32,
    /// Frames received with a good CRC.
    pub frames: u32,
    /// Packets that began and gave no frame: the sum of the three below.
    pub failed: u32,
    /// Of `failed`, those whose header CRC failed.
    pub failed_header: u32,
    /// Of `failed`, those whose header passed and payload CRC failed.
    pub failed_crc: u32,
    /// Of `failed`, those that timed out.
    pub failed_timeout: u32,
    /// Checks held for a reception in progress.
    pub held: u32,
    /// Radio operations that failed.
    pub radio_errors: u32,
    /// Times duty-cycled receive was started.
    pub sniffs: u32,
    /// Longest single `handle` call.
    pub longest_handle: Duration,
    /// Longest stretch away from the radio while it kept listening: a
    /// frame that ends in it waits in the radio.
    pub longest_away: Duration,
    /// Times [`Host::ready`] resolved for the driver and the application
    /// gave nothing, against its contract.
    pub empty_readies: u32,
    /// Times [`Host::ready`] resolved for the application's own turn
    /// ([`Ready::Own`]).
    pub own_readies: u32,
    /// Pieces the application could not fill, not sent ([`Updates::serve`]).
    pub unserved: u32,
    /// Wakeups the core still asked for once it had handled them, against
    /// its contract: each held back by [`STUCK_WAKEUP_HOLD`].
    pub stuck_wakeups: u32,
    /// Times the radio was brought back as at boot because every channel
    /// read busy ([`BusyRun`]).
    pub recoveries: u32,
}

/// The listen-before-talk checks since the last one the core found clear.
///
/// A slot heartbeat skipped for a busy channel on all 13 channels, over 13
/// slots, with no check found clear and followed by its transmission
/// between (spec "Heartbeat"). Each skip followed every check its slot had
/// time for, a random 0–200 ms apart until the lateness: five or more where
/// nothing held them, but as few as one where a reception held checks, or
/// another heartbeat or the node's own sends held the first, until near
/// the lateness. At the 35 % airtime a channel carries (spec "Capacity and
/// sizing") a working radio so reads one slot by chance at most 0.35^5,
/// about 1/200, and 13 in a row at most 0.35^65, about 10^-30; only where
/// every slot's checks were so held, 13 slots running, could it be
/// 0.35^13, about 10^-6. The count rests on the run: any check found clear and
/// followed by its transmission ends it, so 13 slots of busy checks and
/// none clear means the radio reads wrong, and it is reset
/// (`docs/radio-recovery-2026-11-10.md`). A skip for another cause says
/// nothing of the radio: it neither counts nor ends the run, so it puts
/// the reset off until its channel comes round again, 13 slots on. A burst's heartbeats go on every channel within a
/// second, where one passing signal could fill the mask, and a sleepy node
/// has no slots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusyRun {
    /// The channels a heartbeat was skipped on, as a mask by index.
    pub skipped: u16,
    /// The checks made.
    pub checks: u32,
    /// Of `checks`, those whose CAD saw a preamble.
    pub cad: u32,
    /// The lowest and highest reading, dBm.
    pub dbm: Option<(i16, i16)>,
}

impl BusyRun {
    fn check(&mut self, cad: bool, dbm: i16) {
        self.checks += 1;
        self.cad += u32::from(cad);
        self.dbm = Some(match self.dbm {
            Some((lo, hi)) => (lo.min(dbm), hi.max(dbm)),
            None => (dbm, dbm),
        });
    }
}

/// A reading of a channel and when it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reading {
    channel: Channel,
    dbm: i16,
    at: Instant,
}

/// What a step does that its transmission does not wait for: a trace
/// line, a word to the application or what it keeps, none of which the
/// transmission reads (`docs/core-interface.md`, "Radio", rule 11).
#[derive(Clone, Copy)]
enum Later {
    Trace(Trace),
    App(AppEvent),
    Store(Stored),
}

impl Later {
    fn now<A: Host>(self, app: &mut A) {
        match self {
            Later::Trace(t) => log::info!("{:?}", t),
            Later::App(e) => app.message(&e),
            Later::Store(s) => app.store(&s),
        }
    }
}

/// How many [`Later`] a step holds for its transmission. The simulator's
/// scenarios emit at most three in a step that transmits (2026-12-08);
/// the core bounds no number, as timers that fall due together each add
/// theirs.
const LATER: usize = 8;

/// A step's [`Later`], in the order the core emitted them.
struct Deferred([Option<Later>; LATER]);

impl Deferred {
    /// Hold `later`. Full, it does what it holds and `later` at once, so
    /// that nothing is lost and the order stays.
    fn hold<A: Host>(&mut self, later: Later, app: &mut A) {
        match self.0.iter_mut().find(|l| l.is_none()) {
            Some(free) => *free = Some(later),
            None => {
                self.done(app);
                later.now(app);
            }
        }
    }

    /// Do what is held, in order.
    fn done<A: Host>(&mut self, app: &mut A) {
        for later in self.0.iter_mut().filter_map(Option::take) {
            later.now(app);
        }
    }
}

/// The core as the driver drives it, with the node's battery beside it:
/// what the node works out of a reading before its core is told
/// (`bark_node::battery`).
pub trait WithBattery: Core {
    /// The battery's uncalibrated reading in millivolts, on battery, at
    /// `now`: the node tells its core what comes of it
    /// ([`Platform::Battery`]), whose actions go to `emit`.
    fn battery(&mut self, millivolts: u16, now: Instant, emit: &mut dyn FnMut(Action));
}

/// What tells the core something at an instant, with where its actions go.
type Told<'a, C> = dyn FnMut(&mut C, Instant, &mut dyn FnMut(Action)) + 'a;

/// The loop: one core, one radio, one clock, one application.
pub struct Driver<C, R, K, A> {
    core: C,
    radio: R,
    clock: K,
    app: A,
    tx_dbm: i8,
    booted: bool,
    /// The power last reported to the core.
    power: Option<bool>,
    /// When the battery is read next: on battery only.
    battery_at: Option<Instant>,
    /// Until when the search the core asked for runs (`Action::Locate`).
    search_until: Option<Instant>,
    /// What the application was last told of the GPS.
    gps: Option<Gps>,
    /// The last fix was dropped as out of reach: the next is logged only
    /// once one is taken again.
    fix_dropped: bool,
    /// [`Host::ready`] last gave nothing: not waited on until the clock or
    /// the radio wakes the loop.
    app_empty: bool,
    /// When an empty readiness was last logged.
    empty_logged: Option<Instant>,
    /// The core's next wakeup stayed due after it was handled: none is
    /// delivered before this.
    stuck_until: Option<Instant>,
    /// When a stuck wakeup was last logged.
    stuck_logged: Option<Instant>,
    /// Where the core wants the radio to listen.
    resting: Option<Channel>,
    /// Until when the core lets the radio receive duty-cycled
    /// (`Action::Sniff`).
    sniff_until: Option<Instant>,
    /// Where the radio listens; `None` during an excursion and after a
    /// failure, until the next step puts it back.
    listening: Option<Channel>,
    /// The radio receives duty-cycled on `listening`.
    sniffing: bool,
    /// When a packet began on `listening` that has not yet ended.
    receiving: Option<Instant>,
    /// A reception failed where the radio listens, so its receiver is
    /// started again (`docs/core-interface.md`, "Radio", rule 12).
    restart: bool,
    /// Where and when the receiver last started, as far as the driver
    /// knows.
    started: Option<(Channel, Instant)>,
    /// When the reading of the receiver's last start falls due,
    /// [`RSSI_DWELL`] after it; `None` once taken or once the radio left.
    keep_at: Option<Instant>,
    /// The latest reading taken [`RSSI_DWELL`] after a start, not yet
    /// handed to the core.
    kept: Option<Reading>,
    /// The excursion the core asked for and is waiting on.
    excursion: Option<Action>,
    /// The `now` at which the core asked for it.
    asked: Instant,
    /// When the outstanding check began waiting for a reception to end.
    held_since: Option<Instant>,
    /// The busy checks since the last clear one.
    busy: BusyRun,
    /// What the step that asked for a transmission does after it.
    later: Deferred,
    rx: [u8; MAX_FRAME],
    payload: [u8; MAX_PAYLOAD],
    stats: Stats,
}

impl<C: WithBattery, R: Radio, K: Clock, A: Host> Driver<C, R, K, A> {
    /// A driver for `core`, transmitting at `tx_dbm` conducted
    /// (`NodeFacts::tx_power_dbm`).
    pub fn new(core: C, radio: R, clock: K, app: A, tx_dbm: i8) -> Self {
        Driver {
            core,
            radio,
            clock,
            app,
            tx_dbm,
            booted: false,
            power: None,
            battery_at: None,
            search_until: None,
            gps: None,
            fix_dropped: false,
            app_empty: false,
            empty_logged: None,
            stuck_until: None,
            stuck_logged: None,
            resting: None,
            sniff_until: None,
            listening: None,
            sniffing: false,
            restart: false,
            receiving: None,
            started: None,
            keep_at: None,
            kept: None,
            excursion: None,
            asked: Instant::ZERO,
            held_since: None,
            busy: BusyRun::default(),
            later: Deferred([None; LATER]),
            rx: [0; MAX_FRAME],
            payload: [0; MAX_PAYLOAD],
            stats: Stats::default(),
        }
    }

    /// The core.
    pub fn core(&self) -> &C {
        &self.core
    }

    /// The radio.
    pub fn radio(&self) -> &R {
        &self.radio
    }

    /// The radio, for the node's own use between steps. The driver takes
    /// it as having left its channel, and listens again at its next step.
    pub fn radio_mut(&mut self) -> &mut R {
        self.deaf();
        &mut self.radio
    }

    /// The transmit power, dBm conducted.
    pub fn tx_dbm(&self) -> i8 {
        self.tx_dbm
    }

    /// Transmit at `dbm` conducted from the next frame on.
    pub fn set_tx_dbm(&mut self, dbm: i8) {
        self.tx_dbm = dbm;
    }

    /// The application.
    pub fn app(&self) -> &A {
        &self.app
    }

    /// The application, to change.
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// Counters and timings so far.
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Wait for the next thing that happens and hand it to the core. An
    /// error is the radio's; the radio is put back to listening on the
    /// next step.
    pub async fn step(&mut self) -> Result<(), R::Error> {
        // The first event a core receives is a wakeup
        // (`docs/core-interface.md`, "Time").
        if !self.booted {
            self.booted = true;
            self.deliver(Event::Wakeup).await?;
            return self.report_power().await.map(drop);
        }
        self.listen_resting().await?;
        let now = self.clock.now();
        if let Some(action) = self.excursion {
            if !self.awaits_keep(&action, now) && !self.holds(&action, now) {
                self.excursion = None;
                self.held_since = None;
                let done = self.perform(action).await;
                return self.deliver(done).await;
            }
        }
        // No excursion is under way, so nothing transmits while the
        // converter samples.
        if self.battery_at.is_some_and(|t| now >= t) {
            return self.read_battery(now).await;
        }
        // A message that waits goes now, whatever woke the loop, as
        // `ready` resolves only for what is new.
        let offer = self.core.accepts_send(now);
        if offer && self.hand_over().await? {
            return Ok(());
        }

        let wake = self.core.next_wakeup();
        let wake_at = wake.map(|w| self.stuck_until.map_or(w, |t| w.max(t)));
        let hold_end = self.held_since.map(|t| t + MAX_AIRTIME);
        let deadline = earlier(
            earlier(earlier(wake_at, hold_end), self.radio_due()),
            earlier(earlier(self.battery_at, self.keep_at), Some(now + MAX_WAIT)),
        );
        let clock = &self.clock;
        let timer = async {
            match deadline {
                Some(t) => clock.at(t).await,
                None => pending().await,
            }
        };
        // An application whose readiness gave nothing may resolve at once
        // again and starve the executor, so it waits for another wake.
        let app_empty = self.app_empty;
        let app = &mut self.app;
        let ready = async {
            match app_empty {
                true => pending().await,
                false => app.ready(offer).await,
            }
        };
        let woke = select3(timer, self.radio.wait(), ready).await;
        self.app_empty = false;

        let start = self.clock.now();
        let listening = self.listening;
        let result = match woke {
            // Late is allowed, early is not (`docs/core-interface.md`,
            // "Time").
            Either3::First(()) => {
                self.keep(start).await?;
                match wake {
                    Some(w) if start >= w => {
                        let r = self.deliver(Event::Wakeup).await;
                        self.check_stuck(start);
                        r
                    }
                    _ => self.listen_resting().await,
                }
            }
            Either3::Second(Ok(())) => self.service().await,
            Either3::Second(Err(e)) => Err(self.failed(e)),
            Either3::Third(Ready::Driver) => self.serve_app(start).await,
            // Not a fault: the application gives the driver nothing by
            // design, and what woke it is served once the step returns.
            Either3::Third(Ready::Own) => {
                self.stats.own_readies += 1;
                Ok(())
            }
        };
        if listening.is_some() && self.listening == listening {
            let away = self.clock.now().since(start);
            self.stats.longest_away = self.stats.longest_away.max(away);
        }
        result
    }

    /// After a wakeup handled at `at`: a next wakeup not after it is a
    /// core's fault, held back by [`STUCK_WAKEUP_HOLD`] and logged at most
    /// once a minute; the hold ends once the core moves its wakeup on.
    fn check_stuck(&mut self, at: Instant) {
        let Some(w) = self.core.next_wakeup().filter(|&w| w <= at) else {
            self.stuck_until = None;
            return;
        };
        self.stuck_until = Some(at + STUCK_WAKEUP_HOLD);
        self.stats.stuck_wakeups += 1;
        if self.stuck_logged.is_none_or(|t| at >= t + FAULT_LOG_EVERY) {
            self.stuck_logged = Some(at);
            log::warn!(
                "core: its wakeup at {} us stays due after it was handled at {} us; held back {} ms",
                w.as_micros(),
                at.as_micros(),
                STUCK_WAKEUP_HOLD.as_micros() / 1000
            );
        }
    }

    /// Whether `action` must wait for the packet being received: a check that
    /// takes the radio off its channel would cut it short
    /// (spec "Busy estimate"), for at most one longest frame
    /// (`docs/core-interface.md`, "Radio", rule 8).
    fn holds(&mut self, action: &Action, now: Instant) -> bool {
        let leaves = match action {
            Action::Lbt(_) => true,
            Action::Rssi(c) => self.kept_for(*c, now).is_none(),
            _ => false,
        };
        if !leaves || self.receiving.is_none() {
            return false;
        }
        let stats = &mut self.stats;
        let since = *self.held_since.get_or_insert_with(|| {
            stats.held += 1;
            now
        });
        now < since + MAX_AIRTIME
    }

    /// Whether `action` is a reading that waits for the one the receiver's
    /// start is about to give, rather than start the receiver again.
    fn awaits_keep(&self, action: &Action, now: Instant) -> bool {
        let Action::Rssi(c) = *action else {
            return false;
        };
        self.keep_at.is_some()
            && self.started.is_some_and(|(s, _)| s == c)
            && self.kept_for(c, now).is_none()
    }

    /// The reading kept for `c` that a reading of it now is given: while
    /// the radio listens there, not duty-cycled, as a duty-cycled one
    /// keeps none, and for at most [`KEPT_FOR`].
    fn kept_for(&self, c: Channel, now: Instant) -> Option<Reading> {
        let listens = self.listening == Some(c) && !self.sniffing;
        self.kept
            .filter(|k| listens && k.channel == c && now.since(k.at) < KEPT_FOR)
    }

    /// Take the reading of the receiver's last start if it is due. Not
    /// inside a packet, which the reading would take for the channel's
    /// level: the reading before stands.
    async fn keep(&mut self, now: Instant) -> Result<(), R::Error> {
        if self.keep_at.is_none_or(|t| now < t) {
            return Ok(());
        }
        self.keep_at = None;
        let Some((channel, _)) = self.started else {
            return Ok(());
        };
        if self.receiving.is_some() {
            return Ok(());
        }
        match self.radio.rssi().await {
            Ok(dbm) => {
                self.kept = Some(Reading {
                    channel,
                    dbm,
                    at: now,
                });
                Ok(())
            }
            Err(e) => Err(self.failed(e)),
        }
    }

    /// What the radio has to report: a frame received is the core's at
    /// the instant the radio was seen to have it whole, its end
    /// (`docs/core-interface.md`, "Radio", rule 11), not after its bytes
    /// are read.
    async fn service(&mut self) -> Result<(), R::Error> {
        let heard = match self.radio.service(&mut self.rx).await {
            Ok(h) => h,
            Err(e) => return Err(self.failed(e)),
        };
        if heard == Heard::Started {
            let now = self.clock.now();
            self.receiving.get_or_insert(now);
            return Ok(());
        }
        self.receiving = None;
        if self.sniffing {
            // A packet, or a failed one, ends duty-cycled receive, and
            // after anything else the radio may have been woken out of
            // it; the next `listen_resting` starts it again.
            self.listening = None;
            self.sniffing = false;
        } else if matches!(heard, Heard::Failed(_)) {
            self.restart = true;
        }
        match heard {
            Heard::Started | Heard::Nothing => {}
            Heard::Failed(why) => {
                self.stats.failed += 1;
                *match why {
                    Failure::Header => &mut self.stats.failed_header,
                    Failure::Crc => &mut self.stats.failed_crc,
                    Failure::Timeout => &mut self.stats.failed_timeout,
                } += 1;
            }
            Heard::Frame {
                len,
                rssi_dbm,
                snr_db,
                ended,
                channel,
            } => {
                if let Some(id) = R::DEAF_TO {
                    let bytes = &self.rx[..len as usize];
                    if Packet::decode(bytes).is_ok_and(|p| p.sender() == Some(id)) {
                        return Ok(());
                    }
                }
                self.stats.frames += 1;
                // A copy, so the core can borrow it while the driver is
                // borrowed mutably.
                let bytes = self.rx;
                let event = Event::Received {
                    channel,
                    rssi_dbm,
                    snr_db,
                    bytes: &bytes[..len as usize],
                };
                return self.deliver_at(event, ended).await;
            }
        }
        Ok(())
    }

    /// Take what the application is ready with: the power, its requests,
    /// then its message. If it gave nothing, note it (`app_empty`).
    async fn serve_app(&mut self, now: Instant) -> Result<(), R::Error> {
        // `|`, not `||`: each is taken whatever the ones before gave.
        let gave = self.report_power().await? | self.requests().await? | self.offer().await?;
        if !gave {
            self.app_empty = true;
            self.stats.empty_readies += 1;
            if self.empty_logged.is_none_or(|t| now >= t + FAULT_LOG_EVERY) {
                self.empty_logged = Some(now);
                log::warn!("app said ready but offered nothing");
            }
        }
        Ok(())
    }

    /// Report the power to the core if the application can tell it and it
    /// is not what the core was last told; whether it was reported.
    async fn report_power(&mut self) -> Result<bool, R::Error> {
        let power = self.app.power();
        if power.is_none() || power == self.power {
            return Ok(false);
        }
        self.power = power;
        let external = power.unwrap_or_default();
        // On battery the first reading comes at the next step.
        self.battery_at = (!external).then(|| self.clock.now());
        self.deliver(Event::Platform(Platform::Power { external }))
            .await?;
        Ok(true)
    }

    /// Read the battery and report the reading to the core.
    async fn read_battery(&mut self, now: Instant) -> Result<(), R::Error> {
        self.battery_at = Some(now + BATTERY_EVERY);
        match self.app.battery().await {
            Some(millivolts) => {
                let now = self.clock.now();
                self.tell(false, now, &mut |core, now, emit| {
                    core.battery(millivolts, now, emit)
                })
                .await
            }
            None => Ok(()),
        }
    }

    /// Carry out what the board reports, the update's store tells and
    /// the application asks, each until it has no more; whether there was
    /// any.
    async fn requests(&mut self) -> Result<bool, R::Error> {
        let mut any = false;
        loop {
            if let Some(report) = self.app.report() {
                match report {
                    Report::Fix(fix) => self.fix(fix).await?,
                    Report::NoFix => self.deliver(Event::Platform(Platform::NoFix)).await?,
                    Report::Signal(cn0) => {
                        self.deliver(Event::Platform(Platform::Signal { cn0 }))
                            .await?
                    }
                    Report::ForceRole => self.deliver(Event::Platform(Platform::ForceRole)).await?,
                }
            } else if let Some(told) = self.app.told() {
                self.deliver(Event::UpdateStore(told)).await?;
            } else if let Some(request) = self.app.request() {
                match request {
                    Request::Confirm(msg_id) => {
                        self.core.confirm(msg_id);
                    }
                    Request::SetPosition(position) => {
                        self.deliver(Event::App(AppCommand::SetPosition { position }))
                            .await?
                    }
                    Request::ClearMapPoint => {
                        self.deliver(Event::App(AppCommand::ClearMapPoint)).await?
                    }
                    Request::Ask(neighbour) => {
                        self.deliver(Event::App(AppCommand::Ask { neighbour }))
                            .await?
                    }
                    Request::Scan => self.deliver(Event::App(AppCommand::Scan)).await?,
                }
            } else {
                return Ok(any);
            }
            any = true;
        }
    }

    /// Accept a fix if it is in reach of the relays the core knows (spec
    /// "Position"): keep its time and hand it to the core. The first such
    /// fix ends a search (`docs/core-interface.md`, "Application").
    async fn fix(&mut self, fix: gnss::Checked) -> Result<(), R::Error> {
        let position = fix.position;
        let in_reach = self.core.fix_in_reach(position, self.clock.now());
        if !in_reach && !self.fix_dropped {
            log::warn!("gps: fix {} beyond every known relay; dropped", position);
        }
        let was = self.fix_dropped;
        self.fix_dropped = !in_reach;
        if !in_reach {
            // A dropped fix is no fix (spec "Position").
            if !was {
                self.deliver(Event::Platform(Platform::NoFix)).await?;
            }
            return Ok(());
        }
        if let Some(time) = fix.time {
            self.app.fix_time(time);
        }
        self.search_until = None;
        self.deliver(Event::Platform(Platform::Fix { position }))
            .await
    }

    /// Tell the application what the GPS is to do now, if that changed.
    fn follow_gps(&mut self, now: Instant) {
        let search = self.search_until.filter(|&t| t > now);
        let gps = match (self.core.gps_tracks(), search) {
            (true, _) => Gps::Track,
            (false, Some(t)) => Gps::Search(t),
            (false, None) => Gps::Rest,
        };
        if self.gps != Some(gps) {
            self.gps = Some(gps);
            self.app.gps(gps);
        }
    }

    /// Hand the core the application's message if it accepts one; whether
    /// one was handed.
    async fn offer(&mut self) -> Result<bool, R::Error> {
        if !self.core.accepts_send(self.clock.now()) {
            return Ok(false);
        }
        self.hand_over().await
    }

    /// Hand the core the application's message, if it has one; whether
    /// it had. Only while the core accepts one.
    async fn hand_over(&mut self) -> Result<bool, R::Error> {
        let Some(out) = self.app.take(&mut self.payload) else {
            return Ok(false);
        };
        let payload = self.payload;
        let send = AppCommand::Send {
            dst_pos: out.dst_pos,
            dst_id: out.dst_id,
            payload: &payload[..out.len.min(MAX_PAYLOAD)],
            tag: out.tag,
        };
        self.deliver(Event::App(send)).await?;
        Ok(true)
    }

    /// Hand `event` to the core, keep what it asks for, and follow a change
    /// of resting channel at once.
    async fn deliver(&mut self, event: Event<'_>) -> Result<(), R::Error> {
        let now = self.clock.now();
        self.deliver_at(event, now).await
    }

    /// [`Self::deliver`] at `now`, an instant no earlier than the last the
    /// core was told.
    async fn deliver_at(&mut self, event: Event<'_>, now: Instant) -> Result<(), R::Error> {
        let lbt = matches!(event, Event::LbtDone { .. });
        let mut event = Some(event);
        self.tell(lbt, now, &mut |core, now, emit| {
            if let Some(event) = event.take() {
                core.handle(event, now, emit)
            }
        })
        .await
    }

    /// Have the core told something by `told` at `now`, once, keep what it
    /// asks for, and follow a change of resting channel at once. `lbt`: it
    /// is told the end of a listen before talk. A transmission it asks for
    /// starts at once, before anything else the driver does, the step's
    /// [`Later`] after it, and the core is told it is done, again until
    /// it asks for none (`docs/core-interface.md`, "Radio", rule 11). Not
    /// generic over `told`, so that the image holds what follows once.
    async fn tell(
        &mut self,
        lbt: bool,
        now: Instant,
        told: &mut Told<'_, C>,
    ) -> Result<(), R::Error> {
        self.told(lbt, now, told);
        let mut now = now;
        while let Some(sends @ (Action::Transmit(_) | Action::Serve(_))) = self.excursion {
            self.excursion = None;
            let done = self.perform(sends).await;
            self.later.done(&mut self.app);
            now = self.clock.now();
            let mut done = Some(done);
            self.told(false, now, &mut |core, now, emit| {
                if let Some(done) = done.take() {
                    core.handle(done, now, emit)
                }
            });
        }
        // The policy on each image the steps left offered.
        while let Some(image) = self.core.offered() {
            let takes = self.app.takes(&image);
            self.core.policy(image, takes, now);
        }
        self.follow_gps(now);
        self.listen_resting().await
    }

    /// [`Self::tell`]'s part with the core: tell it, and keep what it asks
    /// for. The step's [`Later`] are done at its end, unless it asked for
    /// a transmission: then after that.
    fn told(&mut self, lbt: bool, now: Instant, told: &mut Told<'_, C>) {
        // From here, so that the time the radio took to read a frame
        // before is not counted as the core's.
        let began = self.clock.now();
        let mut resting = self.resting;
        let mut excursion = self.excursion;
        let mut asked = self.asked;
        let mut sniff = self.sniff_until;
        let mut search = self.search_until;
        let mut skipped = 0u16;
        let app = &mut self.app;
        let later = &mut self.later;
        told(&mut self.core, now, &mut |action| match action {
            Action::Listen(c) => {
                resting = Some(c);
                sniff = None;
            }
            Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) | Action::Serve(_) => {
                assert!(
                    excursion.is_none(),
                    "second excursion outstanding (docs/core-interface.md, \"Radio\", rule 1)"
                );
                excursion = Some(action);
                asked = now;
                sniff = None;
            }
            Action::Sniff(until) => sniff = Some(until).filter(|&t| t > now),
            Action::App(e) => later.hold(Later::App(e), app),
            Action::Store(s) => later.hold(Later::Store(s), app),
            Action::Locate(until) => search = Some(until).filter(|&t| t > now),
            Action::Trace(t) => {
                if let Trace::HeartbeatSkipped {
                    channel,
                    slot: true,
                    cause: SkipCause::Busy,
                } = t
                {
                    skipped |= 1 << channel.index();
                }
                later.hold(Later::Trace(t), app)
            }
            // At once, as the store's answer to a piece served in the
            // same step may hang on them; they are quick and log nothing.
            Action::Seek(image) => app.seek(&image),
            Action::Gather(image) => app.gather(&image),
            Action::StorePiece(piece) => app.store_piece(&piece),
        });
        let took = self.clock.now().since(began);
        self.stats.events += 1;
        self.stats.longest_handle = self.stats.longest_handle.max(took);
        self.resting = resting;
        self.excursion = excursion;
        self.asked = asked;
        self.sniff_until = sniff;
        self.search_until = search;
        if !matches!(excursion, Some(Action::Transmit(_) | Action::Serve(_))) {
            self.later.done(&mut self.app);
        }
        // A check the core found clear is followed by what it checked for.
        if lbt && matches!(excursion, Some(Action::Transmit(_) | Action::Serve(_))) {
            self.busy = BusyRun::default();
        }
        self.busy.skipped |= skipped;
        if self.busy.skipped == ALL_CHANNELS {
            self.recover();
        }
    }

    /// Every channel read busy ([`BusyRun`]): bring the radio back as at
    /// boot.
    fn recover(&mut self) {
        let run = core::mem::take(&mut self.busy);
        let (lo, hi) = run.dbm.unwrap_or_default();
        log::warn!(
            "radio: a heartbeat skipped on every channel, {} checks busy in a row, {} with a preamble seen, readings {} to {} dBm; resetting the radio",
            run.checks,
            run.cad,
            lo,
            hi
        );
        self.stats.recoveries += 1;
        self.radio.recover();
        self.deaf();
    }

    /// Carry out an excursion and return its completion event. A radio
    /// failure still completes it (`docs/core-interface.md`, "Radio",
    /// rule 2), with an answer that keeps the core from transmitting into an
    /// unchecked channel.
    async fn perform(&mut self, action: Action) -> Event<'static> {
        let began = self.clock.now();
        let mut sent = None;
        let done = match action {
            Action::Lbt(channel) => {
                self.deaf();
                let (busy, dbm) = match self.radio.lbt(channel).await {
                    Ok(result) => result,
                    Err(e) => {
                        self.failed(e);
                        (true, FAILED_RSSI_DBM)
                    }
                };
                self.busy.check(busy, dbm);
                Event::LbtDone { channel, busy, dbm }
            }
            // Every reading is taken a dwell after the receiver starts on
            // its channel: one that has run a while can read a fixed level
            // whatever the channel's (roadmap D225).
            Action::Rssi(channel) => {
                let now = self.clock.now();
                let dbm = match self.kept_for(channel, now) {
                    Some(k) => {
                        self.kept = None;
                        let running = self
                            .started
                            .filter(|&(s, _)| s == channel)
                            .map(|(_, t)| now.since(t));
                        let age = now.since(k.at);
                        let kept = Kept { age, running };
                        self.radio.handed(channel, k.dbm, Some(kept)).await;
                        k.dbm
                    }
                    None => {
                        let dbm = self.read_afresh(channel).await;
                        self.radio.handed(channel, dbm, None).await;
                        dbm
                    }
                };
                Event::RssiSample { channel, dbm }
            }
            Action::Transmit(frame) => {
                assert!(
                    frame.preamble_symbols >= MIN_PREAMBLE_SYMBOLS,
                    "{}-symbol preamble (docs/core-interface.md, \"Radio\", rule 4)",
                    frame.preamble_symbols
                );
                sent = self.transmit(&frame).await.map(|t| (t, frame));
                Event::TxDone
            }
            // A piece the application could not fill is not sent: the
            // core counts it gone, as a piece lost on the air.
            Action::Serve(mut frame) => {
                if self.app.serve(&mut frame).await {
                    sent = self.transmit(&frame).await.map(|t| (t, frame));
                } else {
                    self.stats.unserved += 1;
                }
                Event::TxDone
            }
            Action::Listen(_)
            | Action::Sniff(_)
            | Action::App(_)
            | Action::Store(_)
            | Action::Locate(_)
            | Action::Trace(_)
            | Action::Seek(_)
            | Action::Gather(_)
            | Action::StorePiece(_) => {
                unreachable!("only excursions are kept")
            }
        };
        // Back to the resting channel before the core hears of it; a
        // failure here is retried by the next step.
        let _ = self.listen_resting().await;
        // A bench build logs when the core asked, when the driver began
        // the transmission, when the chip was told to send, when it was
        // done and the airtime, all on the core's clock: the frame's
        // start is the end less the airtime, which against when it was
        // asked measures `radio::TX_START`. Once the radio listens again,
        // so that the line does not keep it deaf.
        if let (Some(((called, t), frame)), true) = (sent, cfg!(feature = "bench")) {
            let settx = called + t.prepare;
            log::info!(
                "tx: asked_us={} began_us={} settx_us={} done_us={} air_us={}",
                self.asked.as_micros(),
                began.as_micros(),
                settx.as_micros(),
                (settx + t.tx).as_micros(),
                time_on_air(frame.len, frame.preamble_symbols).as_micros()
            );
        }
        done
    }

    /// Send `frame`: when the radio was asked to, and how long it took to
    /// start and to end, if it went.
    async fn transmit(&mut self, frame: &Frame) -> Option<(Instant, TxTiming)> {
        self.deaf();
        let called = self.clock.now();
        match self.radio.transmit(frame, self.tx_dbm).await {
            Ok(t) => Some((called, t)),
            Err(e) => {
                self.failed(e);
                None
            }
        }
    }

    /// Start the receiver on `channel` and read it a dwell later.
    async fn read_afresh(&mut self, channel: Channel) -> i16 {
        self.deaf();
        if let Err(e) = self.radio.listen_afresh(channel).await {
            self.failed(e);
            return FAILED_RSSI_DBM;
        }
        let start = self.clock.now();
        self.listening = Some(channel);
        self.started = Some((channel, start));
        self.clock.at(start + RSSI_DWELL).await;
        match self.radio.rssi().await {
            Ok(dbm) => dbm,
            Err(e) => {
                self.failed(e);
                FAILED_RSSI_DBM
            }
        }
    }

    /// Put the radio where the core wants it: on the resting channel,
    /// duty-cycled until the sniff's end, else listening. Not while an
    /// excursion waits: it would only delay it, and the excursion ends here.
    async fn listen_resting(&mut self) -> Result<(), R::Error> {
        let now = self.clock.now();
        if self.sniff_until.is_some_and(|t| t <= now) {
            self.sniff_until = None;
        }
        let Some(c) = self.resting.filter(|_| self.excursion.is_none()) else {
            return Ok(());
        };
        let sniff = self.sniff_until.is_some();
        if self.listening == Some(c) {
            // A switch waits for a packet under way, as a check does
            // (`docs/core-interface.md`, "Radio", rule 8), for at most one
            // longest frame. One that outlasts that has failed unreported.
            let arriving = self.receiving.is_some_and(|t| now < t + MAX_AIRTIME);
            self.restart |= self.receiving.is_some() && !arriving;
            if (self.sniffing == sniff || arriving) && !self.restart {
                return Ok(());
            }
        }
        let result = match (sniff, self.restart) {
            (true, _) => self.radio.sniff(c).await.map(|()| true),
            (false, true) => self.radio.listen_afresh(c).await.map(|()| true),
            (false, false) => self.radio.listen(c).await,
        };
        self.restart = false;
        match result {
            Ok(started) => {
                self.listening = Some(c);
                self.sniffing = sniff;
                self.receiving = None;
                self.stats.sniffs += u32::from(sniff);
                if started {
                    let now = self.clock.now();
                    self.started = Some((c, now));
                    // A duty-cycled radio reads no RSSI.
                    self.keep_at = (!sniff).then_some(now + RSSI_DWELL);
                }
                Ok(())
            }
            Err(e) => Err(self.failed(e)),
        }
    }

    /// When the radio's setting next changes without the core: the end of
    /// the sniff, or of the longest packet, which holds the sniff's end back
    /// and after which the receiver starts again.
    fn radio_due(&self) -> Option<Instant> {
        if self.resting.is_none() || self.excursion.is_some() {
            return None;
        }
        match self.receiving {
            Some(t) => Some(t + MAX_AIRTIME),
            None => self.sniff_until,
        }
    }

    /// The radio has left its channel.
    fn deaf(&mut self) {
        self.listening = None;
        self.sniffing = false;
        self.receiving = None;
        self.restart = false;
        self.keep_at = None;
    }

    /// Note a radio failure; the radio's state is unknown, so it is set
    /// listening again from scratch.
    fn failed(&mut self, e: R::Error) -> R::Error {
        log::warn!("radio: {}", e);
        self.stats.radio_errors += 1;
        self.deaf();
        e
    }
}
