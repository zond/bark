//! Scenarios: a TOML file format and the builder API behind it.
//!
//! The file format is the stable interface: scenarios are shared and
//! diffed as files, and tests build the same [`Scenario`] with the builder
//! methods. `scenarios/s1-line.toml` shows every common section.
//!
//! Nodes are referenced by a point node's name or by role and index:
//! `"relay:3"` is the fourth relay placed, `"leaf:0"` the first leaf,
//! across all placements in file order.
//!
//! A leaf is a sleepy node (spec "Sleepy nodes"): the file format and the
//! metrics keep the older name; the simulator's code says sleepy node.

use crate::geo::{Origin, Xy};
use crate::links::{LinkParams, Site};
use crate::phy::RadioParams;
use crate::rng::{Purpose, Stream};
use bark_proto::{Config, Duration};
use serde::{Deserialize, Serialize};

/// Node role in a scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleSpec {
    /// A node on external power at boot: a relay.
    Relay,
    /// A node on battery at boot: sleepy; the name is the file format's.
    Leaf,
}

/// How nodes are placed. Coordinates are metres east (`x`) and north (`y`)
/// of the origin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "snake_case", deny_unknown_fields)]
pub enum Placement {
    /// One node.
    Point {
        #[serde(default)]
        name: Option<String>,
        role: RoleSpec,
        x: f64,
        y: f64,
        /// Indoor (adds the link model's indoor loss at this end).
        #[serde(default)]
        indoor: bool,
        /// On a roof (the link model's rooftop bonus to other rooftops).
        #[serde(default)]
        rooftop: bool,
    },
    /// A square lattice over a rectangle, each point jittered uniformly by
    /// up to `jitter_m` in x and y.
    Lattice {
        role: RoleSpec,
        /// South-west corner, metres east.
        #[serde(default)]
        x0: f64,
        /// South-west corner, metres north.
        #[serde(default)]
        y0: f64,
        width_m: f64,
        height_m: f64,
        spacing_m: f64,
        #[serde(default)]
        jitter_m: f64,
        #[serde(default)]
        indoor: bool,
        #[serde(default)]
        rooftop: bool,
    },
    /// Uniformly random over a rectangle, `round(per_km2 × area)` nodes.
    Density {
        role: RoleSpec,
        /// South-west corner, metres east.
        #[serde(default)]
        x0: f64,
        /// South-west corner, metres north.
        #[serde(default)]
        y0: f64,
        width_m: f64,
        height_m: f64,
        per_km2: f64,
        #[serde(default)]
        indoor: bool,
        #[serde(default)]
        rooftop: bool,
        /// Of leaves, the share that are relays, as a person's node on USB
        /// is. Drawn apart from the positions, so the people stand where
        /// they would with none; they stay people who text and may walk.
        #[serde(default)]
        relay_share: f64,
    },
}

/// Overrides of the protocol [`Config`]; absent fields keep the design's
/// defaults. Durations in milliseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(missing_docs)]
pub struct ProtocolOverrides {
    pub tx_power_dbm: Option<i8>,
    pub heartbeat_min_ms: Option<u64>,
    pub heartbeat_max_ms: Option<u64>,
    pub ack_timeout_ms: Option<u64>,
    pub hop_attempts: Option<u8>,
    pub delivery_ttl_ms: Option<u64>,
    pub sweep_interval_ms: Option<u64>,
    pub move_dwell_ms: Option<u64>,
    pub move_wait_max_ms: Option<u64>,
    pub retry_backoff_ms: Option<u64>,
    pub boot_listen_ms: Option<u64>,
    pub sleepy_listens: Option<bool>,
    pub fixed_after_ms: Option<u64>,
    pub gps_after_power_ms: Option<u64>,
    pub wrong_hop_cap: Option<u8>,
    /// Every node boots as by a reboot of its own, which begins no burst
    /// (spec "Heartbeat"); a scripted restart is a person's all the same.
    pub own_reboot: Option<bool>,
}

impl ProtocolOverrides {
    /// The design's defaults with these overrides applied.
    pub fn config(&self) -> Config {
        let mut c = Config::default();
        let ms = Duration::from_millis;
        macro_rules! set {
            ($g:ident.$f:ident) => {
                if let Some(v) = self.$f {
                    c.$g.$f = v;
                }
            };
            ($g:ident.$f:ident, $src:ident, ms) => {
                if let Some(v) = self.$src {
                    c.$g.$f = ms(v);
                }
            };
        }
        set!(node.tx_power_dbm);
        set!(numbers.heartbeat_min, heartbeat_min_ms, ms);
        set!(numbers.heartbeat_max, heartbeat_max_ms, ms);
        set!(numbers.ack_timeout, ack_timeout_ms, ms);
        set!(numbers.hop_attempts);
        set!(numbers.delivery_ttl, delivery_ttl_ms, ms);
        set!(numbers.sweep_interval, sweep_interval_ms, ms);
        set!(numbers.retry_backoff, retry_backoff_ms, ms);
        set!(numbers.move_dwell, move_dwell_ms, ms);
        set!(numbers.move_wait_max, move_wait_max_ms, ms);
        set!(numbers.boot_listen, boot_listen_ms, ms);
        set!(switches.sleepy_listens);
        set!(numbers.fixed_after, fixed_after_ms, ms);
        set!(numbers.gps_after_power, gps_after_power_ms, ms);
        set!(numbers.wrong_hop_cap);
        set!(node.own_reboot);
        c
    }
}

/// A foreign transmitter (key fob, LPD433 handheld) on one channel with an
/// on/off process: exponential on and off periods.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterfererSpec {
    /// Metres east.
    pub x: f64,
    /// Metres north.
    pub y: f64,
    pub channel: u8,
    pub power_dbm: f64,
    /// Whether CAD detects it (LoRa-like modulation).
    #[serde(default)]
    pub lora: bool,
    /// Mean on period, seconds.
    pub mean_on_s: f64,
    /// Mean off period, seconds; 0 means always on.
    #[serde(default)]
    pub mean_off_s: f64,
    /// Silent until then, seconds: one that appears among settled nodes.
    #[serde(default)]
    pub from_s: f64,
}

/// Destination choice for Poisson traffic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Destination {
    /// Any other leaf, uniformly.
    Uniform,
    /// Any other leaf within `radius_m`, uniformly (most texts are local).
    Within {
        /// Radius in metres.
        radius_m: f64,
    },
}

/// Traffic sources. Every message carries a 4-byte tag in its payload so
/// delivery can be matched end to end; payloads are at least 4 bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TrafficSpec {
    /// One message from `from` to `to` every `interval_s`.
    Periodic {
        from: String,
        to: String,
        interval_s: f64,
        /// First message, seconds; defaults to one interval.
        #[serde(default)]
        start_s: Option<f64>,
        payload_bytes: u8,
    },
    /// Every leaf originates messages as a Poisson process.
    Poisson {
        /// Mean messages per leaf per hour.
        per_leaf_per_hour: f64,
        payload_min: u8,
        /// Payload bytes are uniform between the two.
        payload_max: u8,
        destination: Destination,
    },
    /// Every person writes to their contacts and answers some of what
    /// they get (`contacts.rs`; `docs/simulator-realism-2026-12-09.md`):
    /// a Poisson process of turns at `per_person_per_hour`, each of which
    /// begins a text unless, by the share of replies among the run's texts
    /// so far, a reply takes it, so that texts begun and replies keep the
    /// rate. A text goes to an address the sender has
    /// learnt, never to one the simulator hands it.
    Contacts {
        /// Mean texts per person per hour, replies included.
        per_person_per_hour: f64,
        /// Contacts per person, at most; being a contact is mutual.
        #[serde(default = "ten")]
        contacts: u32,
        /// Of them, those drawn among the people within `near_m`.
        #[serde(default = "seven")]
        near: u32,
        #[serde(default = "a_kilometre")]
        near_m: f64,
        /// The chance a text delivered to a person is answered.
        #[serde(default = "a_half")]
        reply_share: f64,
        /// The answer's delay after delivery, uniform between the two,
        /// seconds.
        #[serde(default = "reply_after")]
        reply_after_s: [f64; 2],
        payload_min: u8,
        payload_max: u8,
        /// Whom a person begins a text to.
        #[serde(default)]
        begin: Begin,
        /// How long after a text reaches its person its address is used
        /// for a reply, seconds.
        #[serde(default = "ten_minutes")]
        fresh_s: f64,
        /// How long a person's node keeps one anchor, or relays, without a
        /// break before their card is made, and no earlier than the
        /// settle time, seconds.
        #[serde(default = "card_after")]
        card_after_s: f64,
        /// Whose rate is held: each person who can begin's, or the whole
        /// scenario's, the others' turns passing to them.
        #[serde(default)]
        hold_rate: HoldRate,
    },
}

/// Whose rate of texts is held (`TrafficSpec::Contacts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldRate {
    /// Each person who can begin a text writes at the rate; the others
    /// write only replies, and the whole carries less.
    #[default]
    Able,
    /// The whole scenario's rate: the turn of a person who can begin to
    /// nobody passes to another, drawn at random, who can.
    All,
}

/// Whom a person begins a text to (`TrafficSpec::Contacts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Begin {
    /// Only a contact with a stable address the person knows: their home,
    /// or their node if the card says it is a fixed relay. A reply goes
    /// to the address its text carried while it is fresh.
    #[default]
    Stable,
    /// Any contact, at their home, else the latest address the person
    /// learnt.
    Any,
    /// As the app does (`bark-app` `contacts.dart` `towards`; roadmap
    /// D162): the place a contact was last known at while it is under a
    /// minute old, else their home, else that place whatever its age.
    App,
}

fn card_after() -> f64 {
    400.0
}

fn ten_minutes() -> f64 {
    600.0
}

fn ten() -> u32 {
    10
}
fn seven() -> u32 {
    7
}
fn a_kilometre() -> f64 {
    1000.0
}
fn a_half() -> f64 {
    0.5
}
fn reply_after() -> [f64; 2] {
    [20.0, 120.0]
}

/// Leaf availability: alternating exponential available and dark periods.
/// A dark leaf is out of radio reach (pocket, basement, metro): nothing
/// reaches it and its transmissions reach nobody, while its person writes
/// as before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Availability {
    pub mean_available_s: f64,
    pub mean_dark_s: f64,
}

/// What a scripted event does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptAction {
    /// Power the node off: it keeps only what it stored, and stays off
    /// unless a later `start` powers it on again.
    Remove,
    /// Power the node off and on again at once: it loses every table and
    /// timer and boots afresh with the same ID and position, as a solar
    /// relay does after a night.
    Restart,
    /// Driver-level `Listen(channel)`, as if the core had asked.
    Listen,
    /// Driver-level transmit of `len` bytes with `preamble_symbols`; a test
    /// signal. The completion is logged, not given to the core.
    Transmit,
    /// Driver-level listen-before-talk, a CAD with the RSSI read inside
    /// it; the result is logged, not given to the core.
    Lbt,
    /// Driver-level RSSI sample; the result is logged, not given to the core.
    Rssi,
    /// Driver-level `Sniff` on the resting channel until the run ends, as
    /// if the core had asked; a test of duty-cycled receive.
    Sniff,
    /// Power on a node that is off: a node with a `start` event is off
    /// until it, and then boots, as a relay planted during the run does;
    /// one a `remove` switched off boots afresh from what it stored, as
    /// after a `restart`.
    Start,
    /// As `restart`, with the node's stored state erased: a fresh board
    /// in its place.
    Wipe,
    /// Plug the node in: on external power from now, as `[power]` and
    /// `[battery]` switch it.
    Plug,
    /// Unplug it: on battery from now.
    Unplug,
    /// A person holds the node's button: its role flips
    /// (`Platform::ForceRole`).
    Hold,
    /// A person reloads the node's map in the app: it asks who is in reach
    /// (`AppCommand::Scan`).
    Scan,
    /// From now every RSSI reading the node's driver hands its core on
    /// `channel`, or on its home channel at this moment if none is given,
    /// reads `dbm`, as the firmware's bench command `loud` makes it;
    /// listen-before-talk reads as measured.
    Loud,
}

/// A scripted event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptedEvent {
    pub at_s: f64,
    /// A node reference, or `anchor:` and one: the relay that sleepy node
    /// holds as its anchor when the first event naming its anchor runs,
    /// the same relay for every later one; none if it holds no anchor.
    pub node: String,
    pub action: ScriptAction,
    /// Channel for listen, transmit, lbt and rssi.
    #[serde(default)]
    pub channel: Option<u8>,
    /// Payload bytes for transmit.
    #[serde(default)]
    pub len: Option<u8>,
    /// Preamble symbols for transmit; default the minimum.
    #[serde(default)]
    pub preamble_symbols: Option<u16>,
    /// The level for loud, dBm.
    #[serde(default)]
    pub dbm: Option<i16>,
    /// A restart, or a start after a remove, is a reboot of the node's
    /// own, which begins no burst (spec "Heartbeat"); else a person's.
    #[serde(default)]
    pub own_reboot: bool,
    /// A scripted boot's application offers a text at once (`boots.rs`);
    /// false for none, as a bench board's does not.
    #[serde(default = "yes")]
    pub boot_text: bool,
}

/// Metrics options.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MetricsParams {
    /// Time-series interval, seconds; `None` for no time series.
    pub cadence_s: Option<f64>,
    /// Nodes at which per-channel busy time is measured.
    pub observers: Vec<String>,
    /// Include per-node counters in the JSON summary.
    pub per_node: bool,
}

/// When nodes are switched on: each at a time drawn uniformly from its
/// kind's window from the start of the run. Both windows 0 switch every
/// node on at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Boot {
    /// The window for nodes that are not sleepy, seconds.
    pub relays_s: f64,
    /// The window for sleepy nodes, seconds.
    pub sleepy_s: f64,
}

impl Boot {
    /// The latest a node is switched on, seconds.
    pub fn last_s(&self) -> f64 {
        self.relays_s.max(self.sleepy_s)
    }
}

/// How the simulator gives nodes their IDs (spec "Node identity").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ids {
    /// Node `i` gets `i + 1` times an odd constant: every node its own
    /// and the last bytes, which set heartbeat intervals, spread evenly.
    #[default]
    Sequence,
    /// Drawn from the run's seed, as the chip's factory ID is taken to be random:
    /// last bytes shared at their chance rate. Two nodes never get one ID.
    Random,
}

/// Which nodes of a forced pair share an ID ([`SharedIds`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairKind {
    /// Two nodes that are not sleepy.
    RelayRelay,
    /// One that is not sleepy and one that is.
    RelaySleepy,
    /// Two sleepy nodes.
    SleepySleepy,
}

/// Whether the two nodes of a forced pair hear each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairReach {
    /// Each hears the other above sensitivity before fading.
    In,
    /// No link is stored between them either way: neither even adds to
    /// the other's noise.
    Out,
}

/// Pairs of nodes forced to share an ID (spec "Node identity"), which a
/// real domain has about one run in twenty and the simulator otherwise
/// never makes. The pairs are drawn from the run's seed among nodes that
/// do not walk, no node in two. With `share = false` the same pairs are
/// drawn and marked but keep their own IDs, the comparison run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedIds {
    /// What the two nodes are.
    pub kind: PairKind,
    /// Whether they hear each other.
    pub reach: PairReach,
    /// How many such pairs.
    pub count: u32,
    /// Whether they share the ID, or are only marked.
    #[serde(default = "yes")]
    pub share: bool,
}

fn yes() -> bool {
    true
}

/// Sleepy nodes that go dark together, as the people in one train or one
/// basement do (spec "Delivery queue"): the `count` that do not walk
/// nearest to the node `near`, from `at_s` for `for_s` seconds. Each goes
/// dark whatever its own availability process says, and back to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DarkGroup {
    /// The node whose area it is, as a node reference.
    pub near: String,
    /// How many sleepy nodes.
    pub count: u32,
    /// When they go dark, seconds.
    pub at_s: f64,
    /// For how long, seconds.
    pub for_s: f64,
    /// Whether they stay in reach of each other, as a group that walks
    /// out of coverage together: out of reach of every other node, and
    /// on their links among themselves, as they stood. Not while a
    /// member's own availability has it dark too.
    #[serde(default)]
    pub together: bool,
}

/// Sleepy nodes that reboot together, as after a power cut to a building's
/// chargers: the `count` that do not walk nearest to the node `near`,
/// from `at_s`, each with what it stored (`bark_proto::store`). By their
/// power or reset button, each boot begins a burst (spec "Heartbeat");
/// with `own_reboot`, as after a fault, none does. Nothing of what an
/// install keeps comes back, the time away, the tables, the kept slot
/// and messages: a reboot into a new image is the install's
/// (`install.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RebootGroup {
    /// The node whose area it is, as a node reference.
    pub near: String,
    /// How many sleepy nodes.
    pub count: u32,
    /// When they reboot, seconds.
    pub at_s: f64,
    /// Whether each reboot is the node's own, which begins no burst.
    #[serde(default)]
    pub own_reboot: bool,
    /// Over how many seconds after `at_s` the members reboot, each at a
    /// time drawn uniformly; 0 reboots them all at the same instant, the
    /// worst case. By default ([`RebootGroup::spread_s`]) a power cut's
    /// boards come back within a second of each other, and the reboots of
    /// their own within a minute.
    #[serde(default)]
    pub over_s: Option<f64>,
    /// Whether each member's application offers a text the moment its
    /// node hears another after the reboot (`Sim::boot_text`); by default
    /// it does not, and its person writes when the traffic says.
    #[serde(default)]
    pub boot_text: bool,
}

impl RebootGroup {
    /// The spread of the members' reboots, s. A board's start after its
    /// power returns varies by its regulator and its crystal's start, a
    /// fraction of a second; faults that a group's nodes meet are each
    /// their own, met as each node's traffic and state lead to them.
    /// Neither figure is measured: 1 s and 60 s are the defaults chosen,
    /// and 0 gives the worst case.
    pub fn spread_s(&self) -> f64 {
        self.over_s.unwrap_or(match self.own_reboot {
            true => 60.0,
            false => 1.0,
        })
    }
}

/// Node clocks. Each node's clock runs at its own rate, drawn uniformly
/// within `drift_ppm` of true time from the run's seed; the simulator's
/// time is true time. 0 keeps every clock true.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Clocks {
    /// The most a clock runs fast or slow, parts per million.
    pub drift_ppm: f64,
}

/// Nodes with no place (spec "Position"): a share of the sleepy nodes
/// placed indoors boot as a board whose person set no point on the map,
/// with no position of their own until a fix gives them one. Drawn once
/// per node from the run's seed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Places {
    /// The share with no place; 0 for none.
    pub none: f64,
}

/// Sleepy nodes out of reach for hours, as people who go away and come
/// back: a share of the sleepy nodes whose person has no home and does
/// not walk, drawn once per node from the run's seed, goes out of reach
/// once, at a time drawn in `within_s` after the settle time, for a time
/// drawn between `for_s`, and comes back where it was. What is sent to
/// them meanwhile tests the delivery TTL and the not-there notice (spec
/// "Delivery queue", "Notices").
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Absent {
    /// The share that goes; 0 for none.
    pub share: f64,
    /// The span after the settle time in which each goes, seconds.
    pub within_s: f64,
    /// The least and the most each stays away, seconds.
    pub for_s: [f64; 2],
}

impl Default for Absent {
    fn default() -> Self {
        Absent {
            share: 0.0,
            within_s: 1800.0,
            for_s: [3600.0, 10_800.0],
        }
    }
}

/// People's homes (spec "Mailbox"; `homes.rs`), with contacts traffic: a
/// share of the people, drawn from the run's seed, each take as their home
/// the nearest fixed relay within `within_m` that has a record free, and
/// fetch from it: by the app's own rules, and when the person asks, at
/// the times of a Poisson process. Not the
/// fixed channels of [`HomeSpec`], nor the owners' homes of
/// [`Scenario::mailboxes`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HomesOfPeople {
    /// The share of the people who want a home; 0 for none.
    pub share: f64,
    /// How far from a person their home may be, metres.
    pub within_m: f64,
    /// Mean time between a homed person's own fetches, seconds; 0 for
    /// none.
    pub fetch_every_s: f64,
    /// The app fetches by itself (spec "Mailbox", When the app fetches).
    /// Off, the person's fetches alone, as the runs before the app did.
    pub app: bool,
    /// Home nodes placed for them: one for this many homed people, less
    /// the people's nodes that are fixed relays already; 0 for none.
    pub people_per_node: f64,
    /// How far a placed home node stands from the person it is placed
    /// by, at most, in each direction, metres: drawn uniformly. A
    /// household's node stands near another, never on its very spot, as
    /// no two real nodes share coordinates to a position's resolution;
    /// two relays at one position are a bench's making
    /// (`docs/mail-by-itself-2026-12-17.md`, Found on the way).
    pub home_node_off_m: f64,
}

impl Default for HomesOfPeople {
    fn default() -> Self {
        HomesOfPeople {
            share: 0.0,
            within_m: 300.0,
            // Ten a day.
            fetch_every_s: 8640.0,
            app: false,
            people_per_node: 0.0,
            // A house's rooms.
            home_node_off_m: 10.0,
        }
    }
}

/// Each node's radio environment: how far its noise sits above the
/// thermal floor (`RadioParams::noise_floor_dbm`), in dB. A node's rise is
/// drawn once from the run's seed, from a normal of `sigma_db` about the
/// mean for the site it is placed at, kept between 0 and three standard
/// deviations above that mean; each of its channels adds an offset drawn
/// once from a normal of `channel_sigma_db`, and the sum is never below
/// 0. Everything 0, the default, is the thermal floor everywhere
/// (`noise.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Noise {
    /// The mean rise, dB.
    pub mean_db: f64,
    /// Its standard deviation over the nodes, dB.
    pub sigma_db: f64,
    /// The standard deviation of a channel's offset from its node's rise,
    /// dB.
    pub channel_sigma_db: f64,
    /// The mean for nodes placed indoors, outdoors and on a roof; each
    /// `mean_db` when not given.
    pub indoor_mean_db: Option<f64>,
    pub outdoor_mean_db: Option<f64>,
    pub rooftop_mean_db: Option<f64>,
}

/// Walking sleepy nodes. A share of them walk: each stops indoors at a
/// point, then walks outdoors in a straight line to another, and so on.
/// Nodes that are not sleepy never move.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Movement {
    /// The share of sleepy nodes that walk; 0 for none.
    pub fraction: f64,
    /// The share of relays placed as leaves (`relay_share`) that walk:
    /// a person's node on a power bank. 0 for none.
    pub relay_fraction: f64,
    /// Walking speed, metres a second.
    pub speed_m_s: f64,
    /// Mean straight-line length of a walk, metres; exponential, in a
    /// random direction, folded back at the edges of the area the nodes
    /// were placed in.
    pub trip_m: f64,
    /// Mean time at a stop, seconds; exponential.
    pub stop_s: f64,
    /// Walks in a trip: between them a pause of `pause_s`, between trips
    /// a stop of `stop_s`.
    pub walks_per_trip: u32,
    /// Mean time of a pause between the walks of a trip, seconds;
    /// exponential.
    pub pause_s: f64,
    /// The distance over which the shadowing of a walker's links changes,
    /// metres.
    pub shadow_decorrelation_m: f64,
}

impl Default for Movement {
    fn default() -> Self {
        Movement {
            fraction: 0.0,
            relay_fraction: 0.0,
            // A common pedestrian walking speed.
            speed_m_s: 1.4,
            trip_m: 1000.0,
            stop_s: 3600.0,
            walks_per_trip: 1,
            // A moment at a crossing or a door.
            pause_s: 20.0,
            // 3GPP TR 38.901, urban macro, not in line of sight.
            shadow_decorrelation_m: 50.0,
        }
    }
}

/// People's nodes whose power switches between USB and battery, and with
/// it their role (spec "Nodes", `power.rs`). A node that does not switch
/// keeps its placement's power: a relay on USB, a sleepy node on battery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Power {
    /// The share of the people's nodes that neither walk nor ride whose
    /// power switches at random; 0 for none.
    pub fraction: f64,
    /// Mean time on USB, seconds; exponential.
    pub usb_s: f64,
    /// Mean time on battery, seconds; exponential.
    pub battery_s: f64,
    /// Every walking person's node is on battery while it walks and on USB
    /// at its stops, as people charge where they stop.
    pub walkers: bool,
}

impl Default for Power {
    fn default() -> Self {
        Power {
            fraction: 0.0,
            usb_s: 7200.0,
            battery_s: 1800.0,
            walkers: false,
        }
    }
}

/// Each node's battery, and the grid's outages, which take USB power
/// from every node on it (`battery.rs`). With it every node's core has
/// the design's battery levels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Battery {
    pub on: bool,
    /// A cell's charge, mAh, as the core counts it
    /// (`bark_node::drain::CELL_MAH`).
    pub capacity_mah: f64,
    /// Each cell's capacity as a share of `capacity_mah`, drawn uniformly
    /// between the two.
    pub cell: [f64; 2],
    /// The charge of a node on USB at the start as a share of its cell's
    /// capacity, drawn uniformly between the two.
    pub charge_on_usb: [f64; 2],
    /// The same for a node on battery.
    pub charge_on_battery: [f64; 2],
    /// Each node's converter reads off by a factor drawn uniformly within
    /// 1 ± this, until its core calibrates its readings.
    pub gain_error: f64,
    /// The charging current on USB.
    pub charge_ma: f64,
    /// The board's current besides the radio, µA, of a relay and of a
    /// sleepy node.
    pub relay_ua: f64,
    /// See `relay_ua`.
    pub sleepy_ua: f64,
    /// How often the driver reads the battery, seconds.
    pub read_s: f64,
    /// The grid's outages, `[from, to]` seconds, each after the settle
    /// time.
    pub outages: Vec<[f64; 2]>,
}

impl Default for Battery {
    fn default() -> Self {
        Battery {
            on: false,
            capacity_mah: bark_node::drain::CELL_MAH as f64,
            cell: [1.0, 1.0],
            charge_on_usb: [1.0, 1.0],
            charge_on_battery: [1.0, 1.0],
            gain_error: 0.0,
            charge_ma: 500.0,
            relay_ua: 0.0,
            sleepy_ua: 0.0,
            read_s: 60.0,
            outages: Vec::new(),
        }
    }
}

/// Sleepy nodes carried in vehicles. A share of the sleepy nodes that do
/// not walk ride: each stops indoors at a point of a straight route, then
/// is driven along the route to another point drawn uniformly on it, and
/// so on. Driven, its links are outdoor ones less the vehicle's body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Vehicles {
    /// The share of sleepy nodes that ride; 0 for none.
    pub fraction: f64,
    /// The share of relays placed as leaves that do not walk and ride.
    pub relay_fraction: f64,
    /// Driving speed, metres a second.
    pub speed_m_s: f64,
    /// Mean time at a stop, seconds; exponential.
    pub stop_s: f64,
    /// The route's two ends, `[x0, y0, x1, y1]`, metres.
    pub route: [f64; 4],
    /// What the vehicle's body takes from every link of a node inside it
    /// while it drives, dB.
    pub loss_db: f64,
}

impl Default for Vehicles {
    fn default() -> Self {
        Vehicles {
            fraction: 0.0,
            relay_fraction: 0.0,
            speed_m_s: 10.0,
            stop_s: 600.0,
            route: [0.0; 4],
            // 3GPP TR 38.901 §7.4.3.2: the mean penetration loss of a car.
            loss_db: 9.0,
        }
    }
}

/// A node held on one home channel from its boot, for a scenario that
/// needs two nodes on one channel (`Switches::home_override`): it neither
/// chooses nor moves its home, and a sleepy one does not follow its
/// anchor's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HomeSpec {
    /// The node, as a node reference.
    pub node: String,
    /// Its channel.
    pub channel: u8,
}

/// How a GPS fix goes wrong (`GpsFault`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// From `at_s` every fix is `distance_m` off, in one direction: a
    /// spoofed position.
    Jump,
    /// From `at_s` the fixes walk away at `speed_m_s`, in one direction:
    /// a spoofer that pulls the position slowly.
    Drift,
}

/// Nodes whose GPS gives wrong fixes from a time on
/// (spec "Position"), drawn from the run's seed among the relays or among the sleepy
/// nodes that do not move, each in its own random direction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GpsFault {
    /// How the fixes go wrong.
    pub kind: FaultKind,
    /// Sleepy nodes, or relays.
    pub sleepy: bool,
    pub count: u32,
    /// From when, seconds.
    pub at_s: f64,
    /// How far off a jump puts the fixes, metres.
    #[serde(default)]
    pub distance_m: f64,
    /// How fast a drift pulls them, metres a second.
    #[serde(default)]
    pub speed_m_s: f64,
}

/// GPS fixes that go wrong, and whether a node's driver applies the
/// plausibility checks of spec "Position" before handing a fix to its
/// core. A relay with a fault takes a fix every second, the receiver's
/// usual output rate; one that walks, one at each heartbeat; a sleepy node
/// one from each search its core asks for (`gps.rs`), where it hears the
/// sky. Other nodes are handed no fixes,
/// since a true one changes nothing, unless `relays_every_s` or
/// `error_m` says otherwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gps {
    /// The faults.
    pub faults: Vec<GpsFault>,
    /// Whether the checks are applied.
    pub checks: bool,
    /// Every node that is not sleepy takes a fix this often, seconds,
    /// walking or not, and none at its heartbeats; 0 for the default
    /// above.
    pub relays_every_s: f64,
    /// The error of a fix of a node that is not sleepy, metres: on each
    /// axis a Gauss-Markov process of this standard deviation and
    /// `error_correlation_s`; 0 for none. A research model: the L76K's
    /// specification gives 2 m CEP under open sky, and nothing is measured
    /// for a windowsill.
    pub error_m: f64,
    /// See `error_m`, seconds.
    pub error_correlation_s: f64,
    /// The share of the sleepy nodes placed indoors, and of the walkers at
    /// their stops, whose GPS hears no sky there, drawn once per node. The
    /// default is all: indoors is a wall of 14.4 dB at 433 MHz, more at
    /// 1575 MHz, and floors above, while the L76K acquires only 18 dB below
    /// the open-sky level (Table 2 of its hardware design;
    /// `docs/gps-schedule-2026-10-25.md`).
    pub no_sky: f64,
    /// Every relay boots as one restarted after standing still at its
    /// place this many hours, from a stored record with a home drawn from
    /// its core's seed (node.md "A relay's GPS", "Implementation
    /// notes", stored state); none for a first boot.
    pub relays_still_h: Option<u8>,
}

impl Default for Gps {
    fn default() -> Self {
        Gps {
            faults: Vec::new(),
            checks: false,
            relays_every_s: 0.0,
            error_m: 0.0,
            error_correlation_s: 0.0,
            no_sky: 1.0,
            relays_still_h: None,
        }
    }
}

/// A firmware image that spreads over the mesh from one relay
/// (spec "Updates over the mesh"). The simulator's driver side keeps no bytes:
/// a block decodes when the node has been handed as many distinct pieces
/// as it is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UpdateSpec {
    /// When the relay is given the image, seconds; `None` for the time the
    /// run has settled ([`Scenario::settled_s`]).
    pub at_s: Option<f64>,
    /// The image's length in bytes as it travels, behind its 256-byte
    /// header (`bark-image`, `pieces.rs`): by default the node image built
    /// from `ea1141f` on 2026-11-08, 420 552 B, plus the header.
    pub image_bytes: u32,
    /// The relay given the image: the one placed as a relay nearest the
    /// centre of the nodes, or the named node.
    pub holder: Option<String>,
    /// A relay that holds, from the start until `forged_until_s`, an image
    /// of a version far above the release whose table proves nothing, as a
    /// forged or mis-built image would: it offers it and streams its block
    /// 0 to those that seek it. `None` for none (spec "Updates over the
    /// mesh").
    pub forger: Option<String>,
    /// When the forger stops, restarting without its image, seconds;
    /// `None` for never.
    pub forged_until_s: Option<f64>,
    /// When the relay is given a second release, one version up, seconds;
    /// `None` for none.
    pub next_at_s: Option<f64>,
    /// Nodes that run a version above every release (`update::ABOVE`),
    /// and so take none: their cores seek no image their version is not
    /// below.
    pub above: Vec<String>,
}

impl Default for UpdateSpec {
    fn default() -> Self {
        UpdateSpec {
            at_s: None,
            image_bytes: 420_808,
            holder: None,
            forger: None,
            forged_until_s: None,
            next_at_s: None,
            above: Vec::new(),
        }
    }
}

/// Nodes whose image becomes whole at a drawn time, without the pieces,
/// and which then reboot into it (`install.rs`). For runs too short for
/// the gathering itself, which takes the district's relays 13 to 15 hours
/// (`docs/mesh-update-2026-11-07.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Installs {
    /// When the first image may become whole, seconds; `None` for the
    /// time the run has settled ([`Scenario::settled_s`]).
    pub from_s: Option<f64>,
    /// The window after it, seconds, over which the times are uniform.
    pub over_s: f64,
    /// The share of the nodes that install.
    pub share: f64,
    /// How the node learns its time away after the swap.
    pub away: AwayForm,
    /// For [`AwayForm::Measured`], the error `e`, ms: the measurement is
    /// drawn uniform within it of the true time away, and its ends are the
    /// measurement less and plus it. The default is an install's
    /// (`docs/node.md`, "The board's clock chip").
    pub error_ms: f64,
}

/// How a node learns its time away across an install (spec "Updates over
/// the mesh", the install).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AwayForm {
    /// Measured on the board's clock chip, the reading arriving a second
    /// after the chip's first edge after the boot.
    #[default]
    Measured,
    /// No reading: the firmware's bound, given at the boot.
    Bounded,
    /// Not known: the tables are dropped and the messages aged by the
    /// delivery TTL.
    Unknown,
}

impl Default for Installs {
    fn default() -> Self {
        Installs {
            from_s: None,
            over_s: 3600.0,
            share: 1.0,
            away: AwayForm::Measured,
            error_ms: 17.0,
        }
    }
}

/// A complete scenario.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scenario {
    /// Name, carried into the summary.
    pub name: String,
    pub seed: u64,
    /// Simulated duration, seconds.
    pub duration_s: f64,
    /// How nodes get their IDs.
    pub ids: Ids,
    /// When nodes are switched on.
    pub boot: Boot,
    /// How their clocks run.
    pub clocks: Clocks,
    /// Which of them have no place at boot.
    pub places: Places,
    /// Which of them walk, and how.
    pub movement: Movement,
    /// Which of them ride in vehicles, and how.
    pub vehicles: Vehicles,
    /// Pairs forced to share an ID.
    pub shared_ids: Vec<SharedIds>,
    /// Groups of sleepy nodes that go dark together.
    pub dark_groups: Vec<DarkGroup>,
    /// Groups of sleepy nodes that reboot at once.
    pub reboot_groups: Vec<RebootGroup>,
    /// GPS fixes that go wrong.
    pub gps: Gps,
    /// Whose power switches between USB and battery.
    pub power: Power,
    /// The nodes' batteries and the grid's outages.
    pub battery: Battery,
    /// A firmware image given to one relay, to spread over the mesh;
    /// `None` for none.
    pub update: Option<UpdateSpec>,
    /// Nodes that reboot into an image gathered over the mesh at
    /// scheduled times; `None` for none. With [`Scenario::update`] each
    /// node also reboots into the image once it has gathered it whole.
    pub install: Option<Installs>,
    /// How long a node takes to settle after it is switched on, seconds
    /// ([`Scenario::settled_s`]). Messages originated before the run has
    /// settled are summarised apart, so start-up losses do not mask the
    /// steady state.
    pub settle_s: f64,
    pub origin: Origin,
    pub radio: RadioParams,
    /// Each node's noise above the thermal floor.
    pub noise: Noise,
    /// Fixed relays are put where they reach the mesh; none for where
    /// they were drawn.
    #[serde(default)]
    pub siting: Option<Siting>,
    pub links: LinkParams,
    pub protocol: ProtocolOverrides,
    pub nodes: Vec<Placement>,
    pub interferers: Vec<InterfererSpec>,
    pub traffic: Vec<TrafficSpec>,
    /// Leaf availability process; `None` keeps every leaf available.
    pub availability: Option<Availability>,
    pub events: Vec<ScriptedEvent>,
    pub metrics: MetricsParams,
    /// Nodes held on one home channel.
    pub homes: Vec<HomeSpec>,
    /// People's homes, with contacts traffic.
    pub homes_of_people: HomesOfPeople,
    /// Sleepy nodes out of reach for hours.
    pub absent: Absent,
    /// Nodes that are a person's home and keep a mailbox
    /// (spec "Mailbox"), as node references; each person's key is
    /// `Sim::mailbox_key` and their tag at their home `Sim::mailbox_tag`.
    pub mailboxes: Vec<String>,
}

impl Default for Scenario {
    fn default() -> Self {
        Scenario {
            name: "unnamed".into(),
            seed: 1,
            duration_s: 60.0,
            ids: Ids::default(),
            boot: Boot::default(),
            clocks: Clocks::default(),
            places: Places::default(),
            movement: Movement::default(),
            vehicles: Vehicles::default(),
            shared_ids: Vec::new(),
            dark_groups: Vec::new(),
            reboot_groups: Vec::new(),
            gps: Gps::default(),
            power: Power::default(),
            battery: Battery::default(),
            update: None,
            install: None,
            settle_s: 0.0,
            origin: Origin::default(),
            radio: RadioParams::default(),
            noise: Noise::default(),
            siting: None,
            links: LinkParams::default(),
            protocol: ProtocolOverrides::default(),
            nodes: Vec::new(),
            interferers: Vec::new(),
            traffic: Vec::new(),
            availability: None,
            events: Vec::new(),
            homes: Vec::new(),
            homes_of_people: HomesOfPeople::default(),
            absent: Absent::default(),
            mailboxes: Vec::new(),
            metrics: MetricsParams {
                per_node: true,
                ..MetricsParams::default()
            },
        }
    }
}

/// A placed node.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedNode {
    pub name: Option<String>,
    pub role: RoleSpec,
    pub xy: Xy,
    pub indoor: bool,
    pub rooftop: bool,
    /// A person's node: a leaf, or a relay placed as a leaf
    /// (`relay_share`). People send and receive texts and may walk.
    pub person: bool,
    /// A home node placed for people (`HomesOfPeople::people_per_node`):
    /// a household's node, a fixed relay on USB indoors.
    pub home_node: bool,
    /// How its place was drawn, for drawing it again (`siting.rs`).
    pub spot: Spot,
    /// The places drawn for it before this one.
    pub tries: u32,
    /// Its number among the nodes as first placed, by which its noise and
    /// its links' shadowing are drawn: its own when another node is left
    /// out (`siting.rs`).
    pub key: u32,
}

/// How a node's place was chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// Given by the scenario: a point or a lattice.
    Fixed,
    /// Uniform in a rectangle.
    Area {
        x0: f64,
        y0: f64,
        width_m: f64,
        height_m: f64,
    },
    /// At a person's position.
    Home,
}

/// A fixed relay's owner puts it where it reaches the mesh (`siting.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Siting {
    /// What a link to the mesh has to spare over sensitivity, dB, in both
    /// directions before fading.
    pub margin_db: f64,
    /// The places an owner tries before giving up.
    #[serde(default = "siting_tries")]
    pub tries: u32,
}

fn siting_tries() -> u32 {
    10
}

impl PlacedNode {
    /// What its place's noise is drawn by: the node and the place.
    pub fn place_key(&self) -> u64 {
        u64::from(self.key) | u64::from(self.tries) << 40
    }

    /// Where its antenna is, for the link generator.
    pub fn site(&self) -> Site {
        match (self.indoor, self.rooftop) {
            (true, _) => Site::Indoor,
            (false, true) => Site::Rooftop,
            (false, false) => Site::Outdoor,
        }
    }
}

impl Scenario {
    pub fn from_toml(s: &str) -> Result<Scenario, String> {
        toml::from_str(s).map_err(|e| e.to_string())
    }

    pub fn load(path: &std::path::Path) -> Result<Scenario, String> {
        let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Scenario::from_toml(&s).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// When the run has settled, seconds: [`Scenario::settle_s`] after the
    /// last node is switched on.
    pub fn settled_s(&self) -> f64 {
        self.settle_s.max(0.0) + self.boot.last_s()
    }

    /// Builder: a named scenario with a seed and duration.
    pub fn new(name: &str, seed: u64, duration_s: f64) -> Scenario {
        Scenario {
            name: name.into(),
            seed,
            duration_s,
            ..Scenario::default()
        }
    }

    /// Builder: add a named point node.
    pub fn point(mut self, name: &str, role: RoleSpec, x: f64, y: f64) -> Scenario {
        self.nodes.push(Placement::Point {
            name: Some(name.into()),
            role,
            x,
            y,
            indoor: false,
            rooftop: false,
        });
        self
    }

    /// Builder: add a placement.
    pub fn place(mut self, p: Placement) -> Scenario {
        self.nodes.push(p);
        self
    }

    /// Builder: add an explicit symmetric link of `dbm` (table model).
    pub fn link(mut self, a: &str, b: &str, dbm: f64) -> Scenario {
        self.links.model = crate::links::Model::Table;
        self.links.table.push(crate::links::TableLink {
            a: a.into(),
            b: b.into(),
            dbm,
            dbm_back: None,
            channel_offsets_db: None,
            deaf: false,
        });
        self
    }

    /// Builder: add a scripted event.
    pub fn script(
        mut self,
        at_s: f64,
        node: &str,
        action: ScriptAction,
        channel: Option<u8>,
    ) -> Scenario {
        self.events.push(ScriptedEvent {
            at_s,
            node: node.into(),
            action,
            channel,
            len: None,
            preamble_symbols: None,
            dbm: None,
            own_reboot: false,
            boot_text: true,
        });
        self
    }

    /// Builder: add a scripted transmission.
    pub fn script_tx(
        mut self,
        at_s: f64,
        node: &str,
        channel: u8,
        len: u8,
        preamble: u16,
    ) -> Scenario {
        self.events.push(ScriptedEvent {
            at_s,
            node: node.into(),
            action: ScriptAction::Transmit,
            channel: Some(channel),
            len: Some(len),
            preamble_symbols: Some(preamble),
            dbm: None,
            own_reboot: false,
            boot_text: true,
        });
        self
    }

    /// Expand placements into nodes, relays first then leaves, each group
    /// in file order. Deterministic in the seed.
    pub fn placed(&self) -> Result<Vec<PlacedNode>, String> {
        let mut out = Vec::new();
        for (pi, p) in self.nodes.iter().enumerate() {
            let mut rng = Stream::new(self.seed, Purpose::Placement, pi as u64);
            match p {
                Placement::Point {
                    name,
                    role,
                    x,
                    y,
                    indoor,
                    rooftop,
                } => out.push(PlacedNode {
                    name: name.clone(),
                    role: *role,
                    xy: Xy { x: *x, y: *y },
                    indoor: *indoor,
                    rooftop: *rooftop,
                    person: *role == RoleSpec::Leaf,
                    home_node: false,
                    spot: Spot::Fixed,
                    tries: 0,
                    key: 0,
                }),
                Placement::Lattice {
                    role,
                    x0,
                    y0,
                    width_m,
                    height_m,
                    spacing_m,
                    jitter_m,
                    indoor,
                    rooftop,
                } => {
                    if *spacing_m <= 0.0 {
                        return Err("lattice spacing_m must be positive".into());
                    }
                    let nx = (width_m / spacing_m).floor() as usize + 1;
                    let ny = (height_m / spacing_m).floor() as usize + 1;
                    for j in 0..ny {
                        for i in 0..nx {
                            let jx = (rng.uniform() * 2.0 - 1.0) * jitter_m;
                            let jy = (rng.uniform() * 2.0 - 1.0) * jitter_m;
                            out.push(PlacedNode {
                                name: None,
                                role: *role,
                                xy: Xy {
                                    x: x0 + i as f64 * spacing_m + jx,
                                    y: y0 + j as f64 * spacing_m + jy,
                                },
                                indoor: *indoor,
                                rooftop: *rooftop,
                                person: *role == RoleSpec::Leaf,
                                home_node: false,
                                spot: Spot::Fixed,
                                tries: 0,
                                key: 0,
                            });
                        }
                    }
                }
                Placement::Density {
                    role,
                    x0,
                    y0,
                    width_m,
                    height_m,
                    per_km2,
                    indoor,
                    rooftop,
                    relay_share,
                } => {
                    let n = (per_km2 * width_m * height_m / 1e6).round() as usize;
                    let mut share = Stream::new(self.seed, Purpose::RelayShare, pi as u64);
                    for _ in 0..n {
                        let relay = *role == RoleSpec::Leaf && share.chance(*relay_share);
                        out.push(PlacedNode {
                            name: None,
                            role: if relay { RoleSpec::Relay } else { *role },
                            xy: Xy {
                                x: x0 + rng.uniform() * width_m,
                                y: y0 + rng.uniform() * height_m,
                            },
                            indoor: *indoor,
                            rooftop: *rooftop,
                            person: *role == RoleSpec::Leaf,
                            home_node: false,
                            spot: Spot::Area {
                                x0: *x0,
                                y0: *y0,
                                width_m: *width_m,
                                height_m: *height_m,
                            },
                            tries: 0,
                            key: 0,
                        });
                    }
                }
            }
        }
        out.extend(self.home_nodes(&out));
        if let Some(n) = out.iter().find(|n| n.indoor && n.rooftop) {
            return Err(format!("node at {:?} is both indoor and on a roof", n.xy));
        }
        // Stable partition: relays first.
        let (mut relays, leaves): (Vec<_>, Vec<_>) =
            out.into_iter().partition(|n| n.role == RoleSpec::Relay);
        relays.extend(leaves);
        for (i, n) in relays.iter_mut().enumerate() {
            n.key = i as u32;
        }
        let mut names: Vec<&str> = relays.iter().filter_map(|n| n.name.as_deref()).collect();
        names.sort_unstable();
        if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
            return Err(format!("node name {:?} used twice", w[0]));
        }
        Ok(relays)
    }
}

impl Scenario {
    /// The home nodes to place among the people `out`
    /// (`HomesOfPeople::people_per_node`): one for that many homed people,
    /// less the people's nodes that are relays expected to stay fixed, not
    /// walked, driven or switching power; each at a person's position
    /// drawn from the run's seed, indoors, a household's node.
    fn home_nodes(&self, out: &[PlacedNode]) -> Vec<PlacedNode> {
        let h = &self.homes_of_people;
        let people: Vec<Xy> = out.iter().filter(|n| n.person).map(|n| n.xy).collect();
        if h.people_per_node <= 0.0 || h.share <= 0.0 || people.is_empty() {
            return Vec::new();
        }
        let theirs = out
            .iter()
            .filter(|n| n.person && n.role == RoleSpec::Relay)
            .count();
        let still = 1.0 - self.movement.relay_fraction - self.vehicles.relay_fraction;
        let fixed = theirs as f64 * still.max(0.0) * (1.0 - self.power.fraction.max(0.0));
        let needed = (h.share * people.len() as f64 / h.people_per_node).ceil();
        let add = (needed - fixed.round()).max(0.0) as usize;
        let mut r = Stream::new(self.seed, Purpose::HomeNodes, 0);
        (0..add)
            .map(|_| PlacedNode {
                name: None,
                role: RoleSpec::Relay,
                xy: {
                    let at = people[r.range(0, people.len() as u64 - 1) as usize];
                    let mut off = || match h.home_node_off_m > 0.0 {
                        true => (r.uniform() * 2.0 - 1.0) * h.home_node_off_m,
                        false => 0.0,
                    };
                    Xy {
                        x: at.x + off(),
                        y: at.y + off(),
                    }
                },
                indoor: true,
                rooftop: false,
                person: false,
                home_node: true,
                spot: Spot::Home,
                tries: 0,
                key: 0,
            })
            .collect()
    }
}

/// Resolve a node reference (a name, `relay:N` or `leaf:N`) to a global index.
pub fn resolve(nodes: &[PlacedNode], r: &str) -> Result<u32, String> {
    if let Some(i) = nodes.iter().position(|n| n.name.as_deref() == Some(r)) {
        return Ok(i as u32);
    }
    let relays = nodes.iter().filter(|n| n.role == RoleSpec::Relay).count();
    let parse = |s: &str, count: usize, offset: usize| -> Result<u32, String> {
        let i: usize = s.parse().map_err(|_| format!("bad node reference {r:?}"))?;
        if i >= count {
            return Err(format!(
                "node reference {r:?} out of range ({count} placed)"
            ));
        }
        Ok((offset + i) as u32)
    };
    if let Some(s) = r.strip_prefix("relay:") {
        parse(s, relays, 0)
    } else if let Some(s) = r.strip_prefix("leaf:") {
        parse(s, nodes.len() - relays, relays)
    } else {
        Err(format!("unknown node {r:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_reads_from_its_table() {
        let s = Scenario::from_toml(
            "[noise]\nmean_db = 3.0\nsigma_db = 2.0\nchannel_sigma_db = 1.0\nrooftop_mean_db = 6.0\n",
        )
        .unwrap();
        assert_eq!(
            s.noise,
            Noise {
                mean_db: 3.0,
                sigma_db: 2.0,
                channel_sigma_db: 1.0,
                indoor_mean_db: None,
                outdoor_mean_db: None,
                rooftop_mean_db: Some(6.0),
            }
        );
        assert_eq!(Scenario::default().noise, Noise::default());
        assert!(Scenario::from_toml("[noise]\nmean = 3.0\n").is_err());
    }

    #[test]
    fn placements_expand_relays_first() {
        let s = Scenario::new("t", 3, 1.0)
            .point("L", RoleSpec::Leaf, 0.0, 0.0)
            .point("R", RoleSpec::Relay, 10.0, 0.0)
            .place(Placement::Lattice {
                role: RoleSpec::Relay,
                x0: 0.0,
                y0: 0.0,
                width_m: 1000.0,
                height_m: 500.0,
                spacing_m: 500.0,
                jitter_m: 20.0,
                indoor: false,
                rooftop: false,
            })
            .place(Placement::Density {
                role: RoleSpec::Leaf,
                x0: 0.0,
                y0: 0.0,
                width_m: 1000.0,
                height_m: 1000.0,
                per_km2: 25.0,
                indoor: true,
                rooftop: false,
                relay_share: 0.0,
            });
        let n = s.placed().unwrap();
        assert_eq!(n.len(), 1 + 1 + 6 + 25);
        assert!(n[..7].iter().all(|n| n.role == RoleSpec::Relay));
        assert_eq!(resolve(&n, "R").unwrap(), 0);
        assert_eq!(resolve(&n, "L").unwrap(), 7);
        assert_eq!(resolve(&n, "relay:6").unwrap(), 6);
        assert_eq!(resolve(&n, "leaf:25").unwrap(), 32);
        assert!(resolve(&n, "leaf:26").is_err());
        assert_eq!(s.placed().unwrap(), n, "deterministic");
    }

    /// A share of a leaf placement are relays, drawn apart from where the
    /// people stand: the places are those of no share, and every node
    /// placed is still a person's.
    #[test]
    fn a_share_of_people_are_relays_where_they_stand() {
        let people = |share: f64| {
            Scenario::new("t", 3, 1.0)
                .place(Placement::Density {
                    role: RoleSpec::Leaf,
                    x0: 0.0,
                    y0: 0.0,
                    width_m: 1000.0,
                    height_m: 1000.0,
                    per_km2: 400.0,
                    indoor: true,
                    rooftop: false,
                    relay_share: share,
                })
                .placed()
                .unwrap()
        };
        let (none, some) = (people(0.0), people(0.25));
        let relays = some.iter().filter(|n| n.role == RoleSpec::Relay).count();
        assert!((80..120).contains(&relays), "{relays} relays of 400");
        assert!(some.iter().all(|n| n.person));
        let mut a: Vec<(i64, i64)> = none
            .iter()
            .map(|n| (n.xy.x as i64, n.xy.y as i64))
            .collect();
        let mut b: Vec<(i64, i64)> = some
            .iter()
            .map(|n| (n.xy.x as i64, n.xy.y as i64))
            .collect();
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b);
    }

    #[test]
    fn overrides_apply() {
        let o = ProtocolOverrides {
            ack_timeout_ms: Some(250),
            tx_power_dbm: Some(7),
            wrong_hop_cap: Some(64),
            ..Default::default()
        };
        let c = o.config();
        assert_eq!(c.numbers.ack_timeout, Duration::from_millis(250));
        assert_eq!(c.node.tx_power_dbm, 7);
        assert_eq!(c.numbers.wrong_hop_cap, 64);
        assert_eq!(
            Config::default().numbers.wrong_hop_cap,
            bark_proto::node::WRONG_HOP_CAP
        );
        assert_eq!(
            c.numbers.heartbeat_min,
            Config::default().numbers.heartbeat_min
        );
    }

    #[test]
    fn toml_rejects_unknown_fields() {
        assert!(Scenario::from_toml("name = \"x\"\nbogus = 1\n").is_err());
        assert!(Scenario::from_toml("[radio]\ncapture_db = 6.0\n").is_ok());
        assert!(Scenario::from_toml("[radio]\nharmless_below_db = 2.0\n").is_ok());
        let e = Scenario::from_toml(
            "[[nodes]]\nplace = \"point\"\nrole = \"relay\"\nx = 0\ny = 0\nz = 1\n",
        );
        assert!(e.is_err());
    }
}
