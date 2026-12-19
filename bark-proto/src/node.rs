//! The protocol core: configuration, the node, and the `Core` trait that
//! the driver programs against.
//!
//! The one node type, [`Node`], is in `node/relay.rs` and `node/relay/`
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
use crate::wire::{
    HEARTBEAT_LEN, HEARTBEAT_MAX as HEARTBEAT_MAX_LEN, MAX_TIMING, TIMING_LEN, TIMING_UNIT,
};

mod mac;
mod relay;
mod transfer;

pub use relay::{
    remembered_within, Anchor, AnchorView, Away, Forced, Held, HeldAt, Kept, KeptSlot, LeftDue,
    Load, NeighbourCounts, Node, CLOCK_DRIFT_PPM, SLOTS_ALLOWANCE,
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
    /// How long an owner keeps a message for a node in its delivery
    /// queue, and so the least the network keeps a node's mail (spec
    /// "Delivery queue", "Sleepy nodes").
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

/// How long a node is deaf for a heartbeat of `len` bytes, from listening
/// to listening (spec "Heartbeat", deaf time): its listen-before-talk
/// check, 3.12 ms, the turn to transmit, 1.59 ms, its airtime, and 0.37 ms
/// back to listening, rounded up to the half millisecond: 19.5 ms for 13
/// bytes, 14.4 ms on air, and 21 ms with the timing, 15.68 ms on air.
pub const fn heartbeat_deaf(len: usize) -> Duration {
    let half = 500;
    let deaf = LBT_TIME.as_micros()
        + TX_START.as_micros()
        + time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS).as_micros()
        + TX_RETURN.as_micros();
    Duration::from_micros(deaf.div_ceil(half) * half)
}

/// A relay's burst on a clear band, 13 heartbeats with their timing one
/// after another: 273 ms (spec "Heartbeat", the burst). A sleepy node's,
/// with none, takes 253.5 ms.
pub const BURST_CLEAR: Duration = heartbeat_deaf(HEARTBEAT_LEN + TIMING_LEN).mul(CHANNELS as u64);

/// When, after the ping it heard, a relay answers (spec "Heartbeat",
/// answers): from the end of a relay's burst on a clear band, so that the
/// asker is back on its home channel, to 13 listen-before-talk backoffs
/// later, the span the 13 heartbeats of a paced burst gave their answers:
/// 273 ms to 2 873 ms.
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
/// 2 873 + 872.8 + 22.08 ms = 3 767.88 ms.
pub const fn burst_tail(config: &Config) -> Duration {
    let airtime = time_on_air(HEARTBEAT_MAX_LEN as u8, MIN_PREAMBLE_SYMBOLS);
    Duration::from_micros(
        ANSWER_WINDOW.1.as_micros() + heartbeat_lag(config).as_micros() + airtime.as_micros(),
    )
}

const _: () = assert!(heartbeat_deaf(HEARTBEAT_LEN).as_micros() == 19_500);
const _: () = assert!(heartbeat_deaf(HEARTBEAT_LEN + TIMING_LEN).as_micros() == 21_000);
const _: () = assert!(BURST_CLEAR.as_micros() == 273_000);
const _: () = assert!(ANSWER_WINDOW.1.as_micros() == 2_873_000);
const _: () = assert!(burst_tail(&Config::DEFAULT).as_micros() == 3_767_880);

/// Whether a heartbeat's timing reaches the longest rotation `config`
/// gives, 13 of its longest intervals (spec "Heartbeat", slots). Past it a
/// timing is written as its largest, and hearers time the slots wrong.
pub const fn timing_reaches(config: &Config) -> bool {
    let rotation = config.numbers.heartbeat_max.as_micros() * CHANNELS as u64;
    rotation <= MAX_TIMING as u64 * TIMING_UNIT.as_micros()
}

// spec "Heartbeat": the timing reaches the longest rotation, and its unit is
// longer than a slot heartbeat on a clear channel takes to start, so that
// one on time carries none.
const _: () = {
    let unit = TIMING_UNIT.as_micros();
    assert!(timing_reaches(&Config::DEFAULT));
    assert!(unit > LBT_TIME.as_micros() + TX_START.as_micros());
};

/// The most wrong hops a search may take by default (spec "Hop count",
/// roadmap D290). Measured, not derived: in the simulated cities of 2.8 to
/// 28 km² it delivers as many texts as 64 did and cuts text airtime by a
/// quarter to a half, the copies a lost ACK leaves searching on to the cap.
/// A larger deployment may raise it by an update; the byte allows 255.
pub const WRONG_HOP_CAP: u8 = 32;

/// A relay within this distance of a destination, with no live, undemoted
/// neighbour closer, owns it (spec "Owner"): the allowance of spec
/// "Position", also the unit of [`CARRY_RADIUS_M`] and [`CARRY_AFTER`].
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
pub const SWEEP_INTERVAL: Duration = Duration::from_secs(CHANNELS as u64);

/// The busy estimate's window (spec "Busy estimate": 30 minutes), as the
/// samples a channel gets in it.
pub const BUSY_EMA_INVERSE: u16 =
    (Duration::from_secs(30 * 60).as_micros() / SWEEP_INTERVAL.as_micros()) as u16;

const _: () = assert!(BUSY_EMA_INVERSE == 138);

/// The delivery TTL (spec "Nodes": 600 s).
const DELIVERY_TTL: Duration = Duration::from_secs(600);

/// How long the home channel stays busier before a move, and the most a
/// node then waits at random (spec "Channel moves": 10 and 5 minutes).
const MOVE_DWELL: Duration = Duration::from_secs(10 * 60);
/// See [`MOVE_DWELL`].
const MOVE_WAIT_MAX: Duration = Duration::from_secs(5 * 60);

/// How long a carried node's fixes stay near one place before it is fixed
/// again (spec "Position": four hours).
const FIXED_AFTER: Duration = Duration::from_secs(4 * 3600);

/// How long a relay's GPS runs on battery before it rests (node.md "A
/// relay's GPS": an hour).
const GPS_AFTER_POWER: Duration = Duration::from_secs(3600);

impl Config {
    /// The design's values, as a constant.
    pub const DEFAULT: Config = Config {
        node: NodeFacts::DEFAULT,
        numbers: Numbers::DEFAULT,
        switches: Switches::DEFAULT,
    };
}

impl NodeFacts {
    /// A node placed at its `position`, as the simulator and the tests
    /// set one, with nothing stored.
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
        delivery_ttl: DELIVERY_TTL,
        sweep_interval: SWEEP_INTERVAL,
        move_dwell: MOVE_DWELL,
        move_wait_max: MOVE_WAIT_MAX,
        boot_listen: HEARTBEAT_MAX.mul(CHANNELS as u64),
        fixed_after: FIXED_AFTER,
        gps_after_power: GPS_AFTER_POWER,
        wrong_hop_cap: WRONG_HOP_CAP,
    };
}

impl Switches {
    /// All off.
    pub const DEFAULT: Switches = Switches {
        sleepy_listens: false,
        home_override: None,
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
    /// forget it; another ID changes nothing and returns false. The place
    /// it frees may be one a message set aside waits for, which makes
    /// `next_wakeup()` now: the driver re-reads it after each call.
    fn confirm(&mut self, msg_id: MsgId) -> bool;

    /// Whether the GPS is to run all the time now; the driver re-reads it
    /// after each call (`docs/core-interface.md`, "Application").
    fn gps_tracks(&self) -> bool;

    /// Whether a fix at `position` passes the check at `now` against the
    /// fixed relays the node knows; the driver hands only such a fix
    /// (`docs/core-interface.md`, "Application").
    fn fix_in_reach(&self, position: Position, now: Instant) -> bool;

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

    /// Uniform in `[lo, hi]` (inclusive), via the high bits; `lo` if
    /// `hi < lo`. The span is counted in 128 bits, as the whole range of
    /// `u64` has one more value than `u64` holds.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        let span = u128::from(hi.saturating_sub(lo)) + 1;
        lo + ((u128::from(self.next_u64()) * span) >> 64) as u64
    }

    /// A duration uniform in `[lo, hi]`; `lo` if `hi < lo`.
    pub fn duration(&mut self, lo: Duration, hi: Duration) -> Duration {
        Duration::from_micros(self.range(lo.as_micros(), hi.as_micros()))
    }
}

#[cfg(test)]
mod tests {
    use super::Rng;

    #[test]
    fn a_range_is_total() {
        let mut rng = Rng::new(1);
        for _ in 0..100 {
            let x = rng.range(10, 12);
            assert!((10..=12).contains(&x));
        }
        assert_eq!(rng.range(5, 3), 5);
        assert_eq!(rng.range(7, 7), 7);
        rng.range(0, u64::MAX);
        let top = rng.range(u64::MAX - 1, u64::MAX);
        assert!(top >= u64::MAX - 1);
    }
}
