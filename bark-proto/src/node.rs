//! The protocol core: configuration, the node, and the `Core` trait that
//! the driver programs against.
//!
//! The one node type, [`Relay`], is in `node/relay.rs` and `node/relay/`
//! (spec "Nodes", "Sleepy nodes"); the radio discipline is in `node/mac.rs`,
//! the per-hop transfer in `node/transfer.rs`.

use crate::event::{Action, Event, MAX_FRAME};
use crate::ids::{MsgId, NodeId};
use crate::position::Position;
use crate::radio::{
    time_on_air, Channel, CHANNELS, LBT_TIME, MIN_PREAMBLE_SYMBOLS, TX_RETURN, TX_START,
};
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::store::Stored;
use crate::time::{Duration, Instant};
use crate::wire::{HEARTBEAT_LEN, HEARTBEAT_MAX as HEARTBEAT_MAX_LEN, MAX_TIMING, TIMING_UNIT};

mod mac;
mod relay;
mod transfer;

pub use relay::{
    remembered_within, Anchor, Forced, Held, HeldAt, Kept, Load, NeighbourCounts, Node, Relay,
    SleepyNode, CLOCK_DRIFT_PPM,
};

/// What a node is built with: its own facts, the protocol's numbers and the
/// research switches. The defaults are the design's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// What the board and its driver know of this node.
    pub node: NodeFacts,
    /// The protocol's times and counts.
    pub numbers: Numbers,
    /// Switches for research and tests.
    pub switches: Switches,
}

/// What the board and its driver know of this node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeFacts {
    /// Own position.
    pub position: Position,
    /// Whether `position` is the node's place, as on a bench board or in the
    /// simulator. Without it, and without a stored place, the node has none
    /// until its first accepted fix or a map point (spec "Position").
    pub placed: bool,
    /// The node's ID; a node given [`NodeId::NONE`] draws one from its seed.
    pub node_id: NodeId,
    /// Transmit power in dBm, at most `radio::MAX_ERP_DBM` minus antenna gain.
    pub tx_power_dbm: i8,
    /// What the node stored before its last reboot
    /// (node.md "Implementation notes"); `None` for a fresh board.
    pub stored: Option<Stored>,
    /// This boot is a reboot of the node's own, into a new image or after
    /// a fault or the watchdog, not a power-on or a press of its reset
    /// button: it begins no burst (spec "Heartbeat"). The driver tells it
    /// from the reset's cause.
    pub own_reboot: bool,
    /// The driver reports the battery ([`Platform::Battery`]). One that
    /// does not never tells it low, and the relay relays on; nor does the
    /// node then boot sleepy by a battery it would never be told is high
    /// (spec "Sleepy nodes").
    pub reads_battery: bool,
    /// The firmware image version its status tells
    /// (spec "Neighbour status"); 0 where none is known.
    pub version: u32,
}

/// The protocol's times and counts that a test may set to others than the
/// design's, to shorten a wait or reach a case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbers {
    /// Heartbeat interval bounds ([`heartbeat_interval`], spec "Heartbeat").
    pub heartbeat_min: Duration,
    /// See `heartbeat_min`.
    pub heartbeat_max: Duration,
    /// Per-hop ACK timeout (spec "Hand-over").
    pub ack_timeout: Duration,
    /// Per-hop transmit attempts before giving up on a neighbour (spec
    /// "Hand-over").
    pub hop_attempts: u8,
    /// Unit of the random wait before a retry after a missing ACK: retry
    /// `k` waits up to `2^k` units (spec "Retry wait").
    pub retry_backoff: Duration,
    /// The delivery queue's stale age and the least the network keeps a
    /// node's mail (spec "Sleepy nodes").
    pub delivery_ttl: Duration,
    /// Interval between 13-channel RSSI sweeps (spec "Busy estimate").
    pub sweep_interval: Duration,
    /// How long the home channel must stay busier than the least busy by
    /// the move threshold before the node moves (spec "Channel moves").
    pub move_dwell: Duration,
    /// Maximum random wait before moving (spec "Channel moves").
    pub move_wait_max: Duration,
    /// A node's first rotation, by whose end every relay in range has been
    /// heard (spec "Channel at boot": 13 × 15 s = 195 s).
    pub boot_listen: Duration,
    /// How long a carried node's fixes must stay within [`CARRY_RADIUS_M`]
    /// of one place before it is fixed again (spec "Position"). Long, so a
    /// node that stops a while does not take mail it would strand.
    pub fixed_after: Duration,
    /// How long a relay's GPS runs on once it relays on battery, from the
    /// loss of power, a boot or a turn to relay, before it rests
    /// (node.md "A relay's GPS"):
    /// a relay unplugged for a moment keeps its fix, and an hour of the
    /// GPS's 29 mA on battery is 4 % of the cell.
    pub gps_after_power: Duration,
    /// The most wrong hops a search may take: a relay that would send a
    /// higher wrong-hop count drops the message (spec "Hop count").
    pub wrong_hop_cap: u8,
}

/// Switches for research and tests; no node in the field sets one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    /// Research switch, off in the design: holders send to a sleepy node
    /// whenever they hold a message for it, as if it listened all the time,
    /// to separate what sending on the beat costs.
    pub sleepy_listens: bool,
    /// Fixed home channel for bench work; the move rule is off while set.
    pub home_override: Option<Channel>,
    /// Research switch: when a check of the anchor begins its own burst
    /// (spec "Relay choice"); the design's is within a burst's time.
    pub check_start: CheckStart,
    /// Research switch, off in the design: a check that hears another
    /// relay that holds mail, and not the anchor, takes it, though the
    /// check before did not hear one.
    pub check_takes_other: bool,
}

/// When a check of the anchor begins its own burst, at a random time
/// from its start within (spec "Relay choice").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStart {
    /// None: at once.
    AtOnce,
    /// A burst on a clear band, [`BURST_CLEAR`]: the design's.
    Burst,
    /// The anchor's heartbeat interval.
    Interval,
}

impl Default for Config {
    fn default() -> Self {
        Config::DEFAULT
    }
}

/// The heartbeat intervals a node can have, one ID byte's worth (spec
/// "Heartbeat"). Intervals at least two heartbeats' airtime apart
/// (2 × 14.40 ms) meet at most once in a row; 10 s / 28.80 ms = 347 would
/// do, and the largest power of two below it is 256.
pub const INTERVALS: u64 = 256;

/// Node `id`'s fixed heartbeat interval, from the last byte of its ID (spec
/// "Heartbeat"), so a neighbour that hears one knows when the next comes.
pub const fn heartbeat_interval(id: NodeId, config: &Config) -> Duration {
    let min = config.numbers.heartbeat_min.as_micros();
    let span = config.numbers.heartbeat_max.as_micros().saturating_sub(min);
    Duration::from_micros(min + span * id.last() as u64 / INTERVALS)
}

/// How long a noise reading keeps half its weight in its channel's floor
/// (spec "Busy estimate"). A node that does not sweep reads its floor only
/// at its beats, at most a beat period, 300 s, apart, and one beat under a
/// passing signal can give all [`LBT_ATTEMPTS`] of its checks loud. With a
/// half-life of that many beat periods, the readings before a halving keep
/// at least those checks' weight after it, so the checks cannot move the
/// median. That is 900 s, much longer than any exchange holds a channel,
/// a hand-over with every attempt 3.1 s (spec "Delivery"); a floor follows
/// a change in about a half-life, so a longer one is no better.
pub const fn noise_half_life(config: &Config) -> Duration {
    crate::tables::heard::beat_period(config.numbers.delivery_ttl).mul(LBT_ATTEMPTS as u64)
}

const _: () = assert!(noise_half_life(&Config::DEFAULT).as_micros() == 900_000_000);

/// The longest a heartbeat waits behind its slot (spec "Heartbeat",
/// "Hand-over"): a hand-over attempt under way, a full long-preamble frame
/// and the ACK timeout, 472.8 ms (longer than any reception its check waits
/// for), plus two listen-before-talk backoffs, 400 ms: 872.8 ms.
pub const fn heartbeat_lag(config: &Config) -> Duration {
    let attempt = time_on_air(MAX_FRAME as u8, LONG_PREAMBLE_SYMBOLS).as_micros()
        + config.numbers.ack_timeout.as_micros();
    let backoffs = LBT_BACKOFF_MAX.as_micros() * (LBT_ATTEMPTS - 1) as u64;
    Duration::from_micros(attempt + backoffs)
}

/// How long a node is deaf for one heartbeat, from listening to listening
/// (spec "Heartbeat", deaf time): its listen-before-talk check, 3.12 ms,
/// the turn to transmit, 1.59 ms, its airtime, 14.4 ms, and 0.37 ms back
/// to listening, 19.48 ms, rounded up to the half millisecond: 19.5 ms.
pub const HEARTBEAT_DEAF: Duration = {
    let half = 500;
    let deaf = LBT_TIME.as_micros()
        + TX_START.as_micros()
        + time_on_air(HEARTBEAT_LEN as u8, MIN_PREAMBLE_SYMBOLS).as_micros()
        + TX_RETURN.as_micros();
    Duration::from_micros(deaf.div_ceil(half) * half)
};

/// A burst on a clear band, 13 heartbeats one after another: 253.5 ms
/// (spec "Heartbeat", the burst).
pub const BURST_CLEAR: Duration = HEARTBEAT_DEAF.mul(CHANNELS as u64);

/// When, after the ping it heard, a relay answers (spec "Heartbeat",
/// answers): from the end of a burst on a clear band, so that the asker
/// is back on its home channel, to 13 listen-before-talk backoffs later,
/// the span the 13 heartbeats of a paced burst gave their answers:
/// 253.5 ms to 2 853.5 ms.
pub const ANSWER_WINDOW: (Duration, Duration) = (
    BURST_CLEAR,
    Duration::from_micros(
        BURST_CLEAR.as_micros() + LBT_BACKOFF_MAX.mul(CHANNELS as u64).as_micros(),
    ),
);

/// How long a burst runs after its last heartbeat, until every answer is in
/// (spec "Heartbeat"): the window's end, an answer's lateness,
/// [`heartbeat_lag`], and its airtime, the longest heartbeat's since an
/// answer may be a slot heartbeat with an update's section:
/// 2 853.5 + 872.8 + 22.08 ms = 3 748.38 ms.
pub const fn burst_tail(config: &Config) -> Duration {
    let airtime = time_on_air(HEARTBEAT_MAX_LEN as u8, crate::radio::MIN_PREAMBLE_SYMBOLS);
    Duration::from_micros(
        ANSWER_WINDOW.1.as_micros() + heartbeat_lag(config).as_micros() + airtime.as_micros(),
    )
}

const _: () = assert!(HEARTBEAT_DEAF.as_micros() == 19_500);
const _: () = assert!(BURST_CLEAR.as_micros() == 253_500);
const _: () = assert!(ANSWER_WINDOW.1.as_micros() == 2_853_500);
const _: () = assert!(burst_tail(&Config::DEFAULT).as_micros() == 3_748_380);

/// Whether a heartbeat's timing reaches the longest rotation `config`
/// gives, 13 of its longest intervals (spec "Heartbeat", slots). Past it a
/// timing is written as its largest, and hearers time the slots wrong.
pub const fn timing_reaches(config: &Config) -> bool {
    let rotation = config.numbers.heartbeat_max.as_micros() * CHANNELS as u64;
    rotation <= MAX_TIMING as u64 * TIMING_UNIT.as_micros()
}

// spec "Heartbeat": the timing's unit is the fewest whole milliseconds with
// which its two bytes reach the longest rotation, and one byte holds a late
// slot heartbeat's lateness.
const _: () = {
    let rotation = Config::DEFAULT.numbers.heartbeat_max.as_micros() * CHANNELS as u64;
    let unit = TIMING_UNIT.as_micros();
    assert!(unit.is_multiple_of(1000));
    assert!(timing_reaches(&Config::DEFAULT) && rotation > MAX_TIMING as u64 * (unit - 1000));
    assert!(127 * unit > heartbeat_lag(&Config::DEFAULT).as_micros());
};

/// The most wrong hops a search may take by default (spec "Hop count",
/// roadmap D220). The lowest cap measured that delivers every text today's
/// hop cap does in the simulated scenarios, with leeway over the most any
/// text through a gap needed there (45 wrong hops; 48 left a margin of 3),
/// at about today's air spent on lost texts in the simulated city. The
/// byte allows 255: the cap is a node's setting, not a limit of the format.
pub const WRONG_HOP_CAP: u8 = 64;

/// A relay within this distance of a destination, with no live, undemoted
/// neighbour closer, owns it (spec "Owner"): what spec "Position" allows
/// between two fixes of a relay that has not moved.
pub const OWNER_RADIUS_M: f32 = 50.0;

/// A common walking speed, metres a second: the comfortable gait of
/// adults, about 1.3 to 1.5 m/s (Bohannon, "Comfortable and maximum
/// walking speed of adults aged 20–79 years", Age and Ageing 26, 1997).
pub const WALKING_SPEED_M_S: f32 = 1.4;

/// How often the GPS gives a fix: once a second, the Quectel L76K's
/// default output rate (L76K hardware design and specification).
pub const FIX_INTERVAL: Duration = Duration::from_secs(1);

/// How far a fixed node's fix must lie from its place to count towards
/// making it carried (spec "Position"): beyond a still board's wander,
/// whose fixes lay at most 218 m apart (`docs/gps-bench-2026-11-06.md`). A
/// place is one fix, so the radius must hold the wander's whole width, not
/// its distance from a mean: five allowances, the fewest whole ones above
/// 218 m (roadmap D136).
pub const CARRY_RADIUS_M: f32 = 5.0 * OWNER_RADIUS_M;

/// How long a fixed node's fixes must all lie beyond [`CARRY_RADIUS_M`]
/// before it is carried (spec "Position"): a walker crossing the owner
/// allowance, 2 × 50 m at [`WALKING_SPEED_M_S`], in whole fixes: 72 s.
/// A still node's stray fix comes back within the radius.
pub const CARRY_AFTER: Duration = {
    let walk_us = (2.0 * OWNER_RADIUS_M / WALKING_SPEED_M_S * 1e6) as u64;
    let fix_us = FIX_INTERVAL.as_micros();
    Duration::from_micros(walk_us.div_ceil(fix_us) * fix_us)
};

const _: () = assert!(CARRY_AFTER.as_micros() == 72_000_000);

/// The listen-before-talk checks a heartbeat, a status frame or a piece of
/// an update gets before it is given up, with a random wait of up to
/// [`LBT_BACKOFF_MAX`] after each busy one (spec "Heartbeat").
pub const LBT_ATTEMPTS: u8 = 3;

/// See [`LBT_ATTEMPTS`].
pub const LBT_BACKOFF_MAX: Duration = Duration::from_millis(200);

/// The length of a fade: how long a sleepy node's own message waits before
/// it is offered again to an anchor that did not answer, the first of the
/// doubling waits (spec "A sleepy node's own message"); how often mail
/// handed on at turning sleepy is routed again with no live neighbour (spec
/// "Sleepy nodes"); and the gap between a relay's answers to an anchorless
/// beat (spec "Sleepy nodes alone").
pub const FADE_RETRY: Duration = Duration::from_secs(60);

/// Longest heartbeat interval (spec "Heartbeat": 15 s); the first rotation derives from it.
const HEARTBEAT_MAX: Duration = Duration::from_secs(15);

/// One channel read a second, so each channel every 13 s: a reading of
/// another channel deafens the node for 1.9 ms (spec "Busy estimate").
const SWEEP_INTERVAL: Duration = Duration::from_secs(CHANNELS as u64);

/// The busy estimate's window (spec "Busy estimate": 30 minutes), as the
/// samples a channel gets in it.
pub const BUSY_EMA_INVERSE: u16 =
    (Duration::from_secs(30 * 60).as_micros() / SWEEP_INTERVAL.as_micros()) as u16;

const _: () = assert!(BUSY_EMA_INVERSE == 138);

impl Config {
    /// The design's values, as a constant.
    pub const DEFAULT: Config = Config {
        node: NodeFacts::DEFAULT,
        numbers: Numbers::DEFAULT,
        switches: Switches::DEFAULT,
    };
}

impl NodeFacts {
    /// A node at no place of its own, with nothing stored.
    pub const DEFAULT: NodeFacts = NodeFacts {
        position: Position { lat: 0, lon: 0 },
        placed: true,
        node_id: NodeId::NONE,
        tx_power_dbm: 10,
        stored: None,
        own_reboot: false,
        reads_battery: false,
        version: 0,
    };
}

impl Numbers {
    /// The design's values.
    pub const DEFAULT: Numbers = Numbers {
        heartbeat_min: crate::tables::budget::HEARTBEAT_EVERY,
        heartbeat_max: HEARTBEAT_MAX,
        ack_timeout: crate::tables::ACK_TIMEOUT,
        hop_attempts: crate::tables::HOP_ATTEMPTS,
        retry_backoff: crate::tables::RETRY_BACKOFF,
        delivery_ttl: Duration::from_secs(600),
        sweep_interval: SWEEP_INTERVAL,
        move_dwell: Duration::from_secs(600),
        move_wait_max: Duration::from_secs(300),
        boot_listen: HEARTBEAT_MAX.mul(CHANNELS as u64),
        fixed_after: Duration::from_secs(4 * 3600),
        gps_after_power: Duration::from_secs(3600),
        wrong_hop_cap: WRONG_HOP_CAP,
    };
}

impl Switches {
    /// All off.
    pub const DEFAULT: Switches = Switches {
        sleepy_listens: false,
        home_override: None,
        check_start: CheckStart::Burst,
        check_takes_other: false,
    };
}

/// A protocol state machine. The node implements it; drivers program
/// against it.
pub trait Core {
    /// Deliver one event at time `now`. The core calls `emit` zero or more
    /// times, in the order the actions must be performed, and returns.
    ///
    /// The first call is `Event::Wakeup`, at start. After that `now` never
    /// decreases between calls, and `Event::Wakeup` is delivered when
    /// `now >= next_wakeup()`, possibly later than that instant, never earlier.
    fn handle(&mut self, event: Event<'_>, now: Instant, emit: &mut dyn FnMut(Action));

    /// When the core next needs `Event::Wakeup`, if ever. May change after
    /// every `handle` call; the driver re-reads it after each call.
    fn next_wakeup(&self) -> Option<Instant>;

    /// Whether the core would take an `AppCommand::Send` at `now`; until it
    /// does the application waits, which is how a busy network pushes back
    /// on its user. A `Send` offered while false is ignored
    /// (`docs/core-interface.md`, "Application").
    fn accepts_send(&self, now: Instant) -> bool;

    /// The oldest unconfirmed message for this node's application: its long
    /// ID and payload (`docs/core-interface.md`, "Application").
    fn inbox(&self) -> Option<(MsgId, &[u8])>;

    /// Messages in the inbox.
    fn inbox_len(&self) -> usize;

    /// The application has the oldest message, `msg_id`, and the node may
    /// forget it; another ID changes nothing and returns false.
    fn confirm(&mut self, msg_id: MsgId) -> bool;

    /// Whether the GPS is to run all the time now; the driver re-reads it
    /// after each call (`docs/core-interface.md`, "Application").
    fn gps_tracks(&self) -> bool;

    /// Whether a fix at `position` passes the check against the relays
    /// the node knows; the driver hands only such a fix
    /// (`docs/core-interface.md`, "Application").
    fn fix_in_reach(&self, position: Position) -> bool;

    /// An image a neighbour offers, newer than what the node runs, holds
    /// and gathers, whose policy the driver has not yet given; the driver
    /// re-reads it after each call and answers each with [`Core::policy`]
    /// (`docs/core-interface.md`, "Application"). The core keeps it until
    /// then, one for each image the neighbour table keeps.
    fn offered(&self) -> Option<crate::update::Image>;

    /// The driver's policy on `image`, which [`Core::offered`] named:
    /// whether it takes it. The core keeps the answer while the neighbour
    /// table keeps the image; one that takes it may begin a seek, at the
    /// core's next wakeup, which may then be `now`.
    fn policy(&mut self, image: crate::update::Image, takes: bool, now: Instant);
}

/// SplitMix64: 64 bits of state, full-period, every bit of output usable.
/// Used for all protocol randomness so a run is a function of its seeds.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// Seed.
    pub const fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    /// Next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[lo, hi]` (inclusive), via the high bits.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        let span = hi - lo + 1;
        lo + ((self.next_u64() as u128 * span as u128) >> 64) as u64
    }

    /// A duration uniform in `[lo, hi]`; `lo` if `hi < lo`.
    pub fn duration(&mut self, lo: Duration, hi: Duration) -> Duration {
        Duration::from_micros(self.range(lo.as_micros(), hi.as_micros().max(lo.as_micros())))
    }
}
