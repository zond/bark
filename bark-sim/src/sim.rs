//! The engine: one event heap, the cores, and the driver side of
//! `docs/core-interface.md`.
//!
//! Everything that happens is a heap entry `(Instant, sequence, event)`:
//! boots, core wakeups, transmissions reaching the air and leaving it, RSSI
//! sample instants, excursion completions, traffic, fading steps,
//! interferer and availability toggles, scripted events, metric samples.
//! The sequence number breaks ties in insertion order, so a run is a pure
//! function of its scenario. Nothing iterates over all nodes per event.
//!
//! Each core has at most one wakeup entry in the heap that counts: entries
//! carry the core's wakeup generation and stale ones are dropped on pop.
//! Excursion events are invalidated the same way.
//!
//! The reception model is in `radio.rs`.

use crate::app::Applications;
use crate::boots::{BootKind, Boots};
use crate::clock::Clock;
use crate::geo::{Origin, Xy};
use crate::ids::{draw_pairs, key, node_id, random_ids};
use crate::links::{LinkTable, NodeRadio, Site};
use crate::metrics::{Metrics, Observer, Outcome};
use crate::noise::Noise;
use crate::phy::{self, Deaf, ErrorCurve, Loss, RadioParams};
use crate::queue::{self, Events, Wakeups};
use crate::rng::{stream_seed, uniform_at, Purpose, Stream};
use crate::scenario::{resolve, Ids, PlacedNode, RoleSpec, Scenario};
use crate::script::Script;
use crate::siting::{self, Sited};
use crate::texts::{BeatFate, Fate, Texts};
use crate::trace::{Names, Tracer};
use crate::traffic::Traffic;
use crate::walk::{MovingLink, Walks};
use bark_node::battery::{Battery, BatteryLevels};
use bark_proto::node::{NodeFacts, Switches};
use bark_proto::radio::{time_on_air, MIN_PREAMBLE_SYMBOLS, SYMBOL_TIME};
use bark_proto::sniff::{DETECT_SYMBOLS, LONG_PREAMBLE_SYMBOLS};
use bark_proto::{
    Action, Channel, Config, Core, Duration, Event, Frame, Instant, NodeId, Platform, Position,
    Relay, Stored, Trace, UpdateStore, MAX_FRAME,
};
use std::collections::HashMap;

/// Something scheduled. Indices are node, slot, flow or script indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ev {
    /// Power-on of a node.
    Boot(u32),
    /// A transmission's first symbol reaches the air (slot, slot generation).
    AirStart(u32, u32),
    /// A transmission's last symbol leaves the air (slot, slot generation).
    AirEnd(u32, u32),
    /// The instant an RSSI excursion reads the register (node, excursion generation).
    RssiRead(u32, u32),
    /// Excursion complete (node, excursion generation).
    ExcursionEnd(u32, u32),
    /// Periodic flow fires.
    Flow(u32),
    /// Poisson arrival at a leaf (global node index).
    Poisson(u32),
    /// A person answers a text (their node, the text's tag;
    /// `contacts.rs`).
    Reply(u32, u32),
    /// A homed person fetches (person; `homes.rs`).
    Fetch(u32),
    /// Fading step.
    FadeTick,
    /// Interferer toggles (interferer, generation).
    Interferer(u32, u32),
    /// An interferer that is on reaches the walkers where they are now
    /// (interferer, generation).
    InterfererMoves(u32, u32),
    /// Leaf availability toggles.
    Availability(u32),
    /// Scripted event.
    Script(u32),
    /// A check held during a reception starts (node, hold generation).
    Held(u32, u32),
    /// Time-series sample.
    Sample,
    /// The update's first relay is given the image
    /// (spec "Updates over the mesh").
    Update,
    /// The update's first relay is given a second release.
    UpdateNext,
    /// The forger is given its image, `true`, or restarts without it.
    Forge(bool),
    /// A row of the update's series.
    UpdateSample,
    /// A node's image, gathered over the mesh, is whole and staged
    /// (`install.rs`).
    Stage(u32),
    /// A node with an image staged checks the moment (`install.rs`).
    Install(u32),
    /// A node's swap is done and it starts the new image (`install.rs`).
    Swapped(u32),
    /// A walker ends its stop or its walk (walker index).
    Leg(u32),
    /// A walking node takes a GPS fix (node).
    Fix(u32),
    /// A group of sleepy nodes goes dark, or comes back (group, dark).
    Group(u32, bool),
    /// A group of sleepy nodes reboots (`scenario::RebootGroup`).
    Reboots(u32),
    /// A relay with a GPS fault takes a fix (node).
    Gps(u32),
    /// A sleepy node's search finds its fix (node, search; `gps.rs`).
    GpsFix(u32, u32),
    /// A sleepy node's search reaches its end (node, search).
    GpsEnd(u32, u32),
    /// A node whose power switches at random changes it (node).
    Power(u32),
    /// The grid's outage begins, `false`, or ends (`battery.rs`).
    Grid(bool),
    /// Every cell is brought up to now and read (`battery.rs`).
    Battery,
}

/// Kind of excursion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExKind {
    Lbt,
    Rssi,
    Transmit,
}

/// An excursion in progress.
#[derive(Clone, Debug)]
pub(crate) struct Excursion {
    pub kind: ExKind,
    pub channel: Channel,
    /// End of each phase.
    pub bounds: [Instant; 3],
    /// Why the node is deaf in each phase.
    pub reasons: [Deaf; 3],
    /// Started by a scripted event: complete into the log, not the core.
    pub scripted: bool,
    /// Listen-before-talk: a qualifying signal overlapped the CAD's
    /// sampling window.
    pub cad_seen: bool,
    /// Listen-before-talk and RSSI: the value read.
    pub rssi_dbm: Option<i16>,
    /// Whether the node stops receiving for it. An RSSI reading on the
    /// resting channel does not (docs/core-interface.md, "Radio", rule 7).
    pub deaf: bool,
    /// Transmit: the air slot.
    pub slot: Option<u32>,
}

impl Excursion {
    pub fn reason_at(&self, t: Instant) -> Deaf {
        for (b, r) in self.bounds.iter().zip(self.reasons) {
            if t < *b {
                return r;
            }
        }
        self.reasons[2]
    }
}

/// A signal on the air at a node: a packet or an interferer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Arrival {
    /// Unique per transmission or interferer burst.
    pub key: u64,
    pub channel: u8,
    pub dbm: f64,
    pub mw: f64,
    pub end: Instant,
    /// CAD can see it.
    pub lora: bool,
    /// One of ours: a packet a receiver can lock to, at our spreading
    /// factor, as opposed to an interferer burst.
    pub frame: bool,
    /// For a frame over a stored link to a receiver that does not hear its
    /// channel, which reads none of its power: `dbm` and `mw` are NaN, and
    /// this is the link's place in the sender's row, from which they are
    /// worked out when the receiver comes to hear the channel
    /// (`Sim::hear`). `u32::MAX` otherwise.
    pub link: u32,
}

/// What a receiver's demodulator is doing.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Lock {
    /// Searching for a preamble.
    Idle,
    /// Locked to a packet.
    Rx(Rx),
    /// Demodulating a corrupted packet; deaf until then.
    Corrupt(Instant),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rx {
    pub key: u64,
    pub channel: u8,
    pub dbm: f64,
    pub mw: f64,
    pub preamble_end: Instant,
    /// Until here a lost packet frees the receiver: the header has not
    /// yet told it the packet's length.
    pub header_end: Instant,
    pub end: Instant,
    /// When a duty-cycled receiver detected its preamble, if it was one.
    pub caught: Option<Instant>,
    /// Weight of a preamble symbol in the hazard (`radio::Packet`).
    pub preamble_weight: f64,
    /// Worst instantaneous interference so far, harmless frames included,
    /// mW: the reported SNR.
    pub max_i_mw: f64,
    /// Worst interference so far that the hazard counted, mW, and what
    /// the strongest frame it counted was then (`Addressed::lost_how`).
    pub max_hurt_mw: f64,
    pub max_i_how: crate::metrics::LostHow,
    /// Error hazard accrued up to `since`, and the hazard at which the
    /// packet is lost, drawn at lock.
    pub spent: f64,
    pub budget: f64,
    /// Since when `rate` (hazard per symbol) and `cause` hold.
    pub since: Instant,
    pub rate: f64,
    pub cause: Loss,
    /// Whether the threshold rule would pass the packet so far.
    pub threshold_ok: bool,
    /// The interference `rate` was computed for, co-channel and adjacent
    /// mW, so that a change elsewhere in the band costs no recomputation.
    pub rated_for: Option<(f64, f64)>,
    /// A lock to a frame on a neighbouring channel, and how it ends
    /// (`RadioParams::neighbour_lock`); its fate is drawn at lock, and it
    /// is no candidate reception.
    pub neighbour: Option<crate::radio::Neighbour>,
}

/// Driver state of one node.
pub(crate) struct NodeState {
    pub alive: bool,
    /// In radio reach (false while a leaf is dark).
    pub present: bool,
    /// Dark by its own availability process, and in how many groups that
    /// are dark (`scenario::DarkGroup`): present only when neither.
    pub avail_dark: bool,
    pub group_dark: u32,
    /// The dark group it is in whose members stay in reach of each other,
    /// if any (`DarkGroup::together`).
    pub group_together: Option<u32>,
    /// Out of reach, the group whose members it still reaches: when it is
    /// dark by that group alone.
    pub with: Option<u32>,
    pub resting: Option<Channel>,
    /// After a `Listen` retune, the radio listens from here.
    pub listen_from: Instant,
    pub ex: Option<Excursion>,
    pub ex_gen: u32,
    pub wake_at: Option<Instant>,
    /// The instant it was last woken at, and how many times at it.
    pub woken: (Instant, u32),
    pub lock: Lock,
    pub arrivals: Vec<Arrival>,
    pub observer: Option<u32>,
    /// Frames it has put on the air, and CAD checks it has finished: with
    /// the node they name each reception's and each CAD's draw
    /// (`rng::uniform_at`), which two variants of a run then share
    /// wherever the node sends its n-th frame or makes its n-th check.
    pub frames: u64,
    pub checks: u64,
    /// A CAD or RSSI held while a packet is being received
    /// (docs/core-interface.md, "Radio", rule 8), and its generation.
    pub held: Option<(ExKind, Channel)>,
    pub held_gen: u32,
    /// Times the node was restarted (`ScriptAction::Restart`).
    pub restarts: u32,
    /// The last heartbeats to reach this node, for [`crate::metrics::Addressed`].
    pub beats: BeatRing,
    /// The radio receives duty-cycled (`Action::Sniff`): its cycle began
    /// then, with a receive window, and it ends then.
    pub sniff: Option<(Instant, Instant)>,
    /// Since when it has, for the count of that time.
    pub sniff_since: Instant,
    /// Switched off by a scripted `remove` after it ran: a `start` boots it
    /// again from what it stored.
    pub off: bool,
    /// Every RSSI reading on this channel reads this level
    /// (`ScriptAction::Loud`), until the node powers off.
    pub loud: Option<(Channel, i16)>,
}

impl NodeState {
    /// When the duty cycle of a radio receiving duty-cycled at `t` began.
    pub(crate) fn sniffing_at(&self, t: Instant) -> Option<Instant> {
        self.sniff.filter(|&(_, u)| t < u).map(|(t0, _)| t0)
    }
}

/// The last few heartbeats to reach a node: when each was on the air, its
/// channel, and whether a sleepy node sent it. A frame lasts at most a full
/// frame's 139 ms and a heartbeat 14.40 ms, so eight cover what a frame can
/// overlap at any heartbeat rate a node hears.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BeatRing {
    beats: [(Instant, Instant, u8, bool); 8],
    next: usize,
}

impl BeatRing {
    pub(crate) fn push(&mut self, start: Instant, end: Instant, channel: u8, sleepy: bool) {
        self.beats[self.next] = (start, end, channel, sleepy);
        self.next = (self.next + 1) % self.beats.len();
    }

    /// How many heartbeats, sleepy or not, were on the air on `channel`
    /// during `[start, end)`.
    pub(crate) fn count(&self, start: Instant, end: Instant, channel: u8) -> usize {
        self.beats
            .iter()
            .filter(|&&(s, e, c, _)| c == channel && s < end && e > start)
            .count()
    }

    /// Whether a heartbeat, a sleepy node's or another's, was on the air
    /// on `channel` during `[start, end)`.
    pub(crate) fn during(&self, start: Instant, end: Instant, channel: u8, sleepy: bool) -> bool {
        self.beats
            .iter()
            .any(|&(s, e, c, z)| c == channel && z == sleepy && s < end && e > start)
    }
}

/// A transmission, from excursion start until it leaves the air.
pub(crate) struct AirTx {
    pub src: u32,
    pub key: u64,
    pub gen: u32,
    pub frame: Frame,
    pub on_air: bool,
    pub start: Instant,
    pub end: Instant,
    /// Its receivers over links with a walker at either end, from when it
    /// reached the air.
    pub extra: Vec<MovingLink>,
    /// The fading step when it reached the air.
    pub fade_tick: u64,
}

pub(crate) struct Interferer {
    pub channel: u8,
    pub lora: bool,
    pub mean_on_s: f64,
    pub mean_off_s: f64,
    /// Where it is and how strong, for the walkers it reaches.
    pub at: Xy,
    pub power_dbm: f64,
    /// The nodes that do not walk it reaches, and the power at each.
    pub reach: Vec<(u32, f32)>,
    /// The walkers it reaches while it is on, as of its last look.
    pub moving: Vec<(u32, f32)>,
    pub on: bool,
    pub gen: u32,
    pub key: u64,
    pub end: Instant,
    pub rng: Stream,
}

/// The most entries a node's send queue held at once.
#[derive(Clone, Copy, Default)]
struct QueuePeak {
    /// In its regular room.
    regular: u16,
    /// In hop places.
    places: u16,
}

/// How often a node asked to keep its state across a reboot.
#[derive(Clone, Copy, Default)]
struct StoreCount {
    all: u32,
    /// After the settle time.
    settled: u32,
}

/// The most times a node is woken at one instant before the run stops
/// as stuck: a core that asks again and again for a time already past
/// would otherwise hold simulated time still for ever. Honest runs wake a
/// node once an instant: 6.9 million wakeups of 3 619 nodes in
/// `review-s4-small.toml`, seed 1, and every test of the simulator with
/// a limit of 1. A stuck node is woken millions of times a second.
const WAKES_AT_ONE_INSTANT: u32 = 1000;

/// The mean C/N0 of every simulated GPS reading, dB-Hz: an open sky's,
/// about 40 on the boards (`docs/gps-bench-2026-11-20.md`). The simulator
/// has no satellites; the number only fills the node's status.
const SIM_CN0: u8 = 40;

/// The simulator.
pub struct Sim {
    pub(crate) radio: RadioParams,
    pub(crate) curve: ErrorCurve,
    /// Sensitivity over the thermal floor; a node's own is
    /// [`Sim::sens_at`].
    pub(crate) sens_dbm: f64,
    /// Each node's noise on each channel.
    pub(crate) noise: Noise,
    /// Linear rejection factor by channel offset 0, 1, 2.
    pub(crate) rej: [f64; 3],
    /// Busy threshold for observers, as a share of the noise: signal power
    /// above which RSSI exceeds the noise by the protocol's busy threshold.
    pub(crate) busy_over_noise: f64,
    pub(crate) links: LinkTable,
    names: Vec<Option<String>>,
    pub(crate) xy: Vec<Xy>,
    pub(crate) sites: Vec<Site>,
    /// The walking nodes, if any walk.
    pub(crate) walks: Option<Walks>,
    /// Where the local grid is on the Earth.
    pub(crate) origin: Origin,
    /// Whether the core being handed a GPS fix (`Ev::Fix`) is.
    pub(crate) fixing: bool,
    /// Each node's ID, assigned here (spec "Addresses"): one per node but
    /// for the pairs the scenario forces to share one.
    pub(crate) ids: Vec<NodeId>,
    /// The forced pairs, and whether each shares its ID (`SharedIds`).
    pub(crate) pairs: Vec<crate::metrics::Pair>,
    /// Per node, its GPS fault: from when, how, and in which direction;
    /// whether fixes are checked.
    gps_fault: Vec<Option<(Instant, crate::scenario::FaultKind, f64, Xy)>>,
    pub(crate) gps: crate::scenario::Gps,
    /// Per node that is not sleepy, with `[gps] error_m`, the error of its
    /// fixes, when it was last drawn, and the stream it is drawn from.
    gps_error: Vec<(Xy, Instant, Stream)>,
    /// Per node, its GPS receiver's searches (`gps.rs`).
    pub(crate) receivers: Vec<crate::gps::Receiver>,
    /// What is followed of the nodes that move (`carried.rs`).
    pub(crate) carried: crate::carried::CarriedWatch,
    /// The nodes about to send a heartbeat for a change
    /// (`Trace::Changed`), which is no beat to take a fix at.
    changing: std::collections::HashSet<u32>,
    /// Relay node by ID, as [`key`] gives it.
    pub(crate) relay_index: HashMap<u64, u32>,
    /// Per node, the most entries its send queue held at once in its
    /// regular room and in hop places; and every DATA received by the
    /// node it was for, by its hop count.
    queue_peaks: Vec<QueuePeak>,
    arrival_hops: [u64; 256],
    /// Whether the relay a core event is being delivered to was booting
    /// before it, so that its boot choice is not counted as a move.
    pub(crate) was_booting: bool,
    pub(crate) positions: Vec<Position>,
    /// Nodes `0..n_relays` are not sleepy at boot; the rest, placed as
    /// leaves, are.
    pub(crate) n_relays: u32,
    /// Per node, whether it is on USB now (`power.rs`): at first the
    /// relays.
    pub(crate) external: Vec<bool>,
    /// The nodes whose power switches, if any (`scenario::Power`).
    pub(crate) power: Option<crate::power::PowerModel>,
    /// The nodes' batteries and the grid's outages, if any
    /// (`scenario::Battery`).
    pub(crate) battery: Option<crate::battery::BatteryModel>,
    /// The update spreading, if the scenario has one (`update.rs`).
    pub(crate) update: Option<crate::update::UpdateRun>,
    /// The reboots into images gathered over the mesh, if any
    /// (`install.rs`).
    pub(crate) install: Option<crate::install::InstallModel>,
    /// Every node's core.
    pub(crate) relays: Vec<Relay>,
    pub(crate) nodes: Vec<NodeState>,
    pub(crate) now: Instant,
    heap: Events<Ev>,
    /// The cores' wakeups, apart from `heap` (`queue.rs`).
    wakeups: Wakeups,
    /// For the test of the guard against a wakeup that changes nothing:
    /// the node whose core asks always to be woken at once.
    #[cfg(test)]
    stuck_at_now: Option<u32>,
    seq: u64,
    pub(crate) txs: Vec<Option<AirTx>>,
    free_slots: Vec<u32>,
    slot_gen: Vec<u32>,
    next_key: u64,
    pub(crate) interferers: Vec<Interferer>,
    /// The texts the scenario's traffic writes (`traffic.rs`).
    pub(crate) traffic: Traffic,
    /// The people's homes, if any (`homes.rs`), and the home nodes placed
    /// for them.
    pub(crate) homes: Option<Box<crate::homes::Homes>>,
    pub(crate) home_nodes_placed: u64,
    /// Per node, whether it has been told its power since it was first
    /// switched on: until then its core's role is not its own.
    pub(crate) powered: Vec<bool>,
    /// The people's nodes, in node order: relays placed as leaves, then the
    /// sleepy nodes. They send and receive the texts.
    pub(crate) people: Vec<u32>,
    /// Per node, its index in `people`, or `u32::MAX`.
    pub(crate) person_of: Vec<u32>,
    /// When each node is switched on, and whether it is still to be.
    boot_at: Vec<Instant>,
    pending_boot: Vec<bool>,
    /// Each node's clock.
    pub(crate) clocks: Vec<Clock>,
    /// Since when each node has been on and sleepy, if it is
    /// ([`Sim::sleepy_clock`]).
    sleepy_since: Vec<Option<Instant>>,
    /// The sleepy nodes that booted with no place (`scenario::Places`).
    pub(crate) unplaced: Vec<u32>,
    /// When each sleepy node first took an anchor.
    first_anchor: Vec<Option<Instant>>,
    /// Per node, when its core last checked its anchor
    /// (`Trace::AnchorListen`), and when it last came back into reach.
    pub(crate) anchor_listen_at: Vec<Option<Instant>>,
    back_since: Vec<Option<Instant>>,
    /// Per node, when it last changed anchor, and how often.
    pub(crate) anchor_switch: Vec<(Option<Instant>, u32)>,
    /// Since when each sleepy node has been without an anchor, past its
    /// first rotation; and every such spell that ended with an anchor, from
    /// when to when.
    anchorless_since: Vec<Option<Instant>>,
    spells: Vec<(Instant, Instant)>,
    /// Once a minute from the start: the time, s, the mean and the most
    /// anchorless entries in a relay's neighbour table, and the sleepy
    /// nodes without an anchor.
    anchorless: Vec<(u64, f64, u32, u32)>,
    availability: Option<(f64, f64)>,
    avail_rng: Vec<Stream>,
    /// Per leaf, when it came back into reach, until a relay hears it.
    back_at: Vec<Option<Instant>>,
    /// Leaf ID to node index, for the leaves that go dark.
    leaf_nodes: HashMap<[u8; NodeId::LEN], u32>,
    /// Sleepy node by ID, as [`key`] gives it.
    pub(crate) sleepy_index: HashMap<u64, u32>,
    /// What DATA to sleepy nodes meets (`sleepy_data.rs`).
    pub(crate) sleepy_data: crate::sleepy_data::SleepyDataWatch,
    /// Heartbeats on air of nodes that are not sleepy, after the settle
    /// time: key to the receivers that lost them, and why.
    pub(crate) beat_losses: HashMap<u64, Vec<(u32, crate::metrics::Outcome)>>,
    /// The sleepy nodes' checks of their anchors (`checks.rs`).
    pub(crate) checks: crate::checks::Checks,
    /// Per dark group, whether its members stay in reach of each other.
    groups_together: Vec<bool>,
    /// Per reboot group, its members and whether their reboots are their
    /// own.
    reboot_groups: Vec<(Vec<u32>, bool)>,
    /// Sleepy nodes whose anchor the scenario removed or restarted, and
    /// when; and, once an anchor hears them again, when that was.
    pub(crate) orphans: HashMap<u32, (Instant, Option<Instant>)>,
    /// What became of each text (`texts.rs`).
    pub(crate) texts: Texts,
    /// Each node's application above its core (`app.rs`).
    pub(crate) app: Applications,
    /// Per minute and message tag, airtime by frame kind, when asked for.
    pub(crate) msg_minutes: Option<HashMap<(u32, u32), [u64; 5]>>,
    /// The beats of sleepy nodes at the holders of messages for them
    /// (`holders.rs`).
    pub(crate) holder_beats: crate::holders::HolderBeats,
    /// The scenario's scripted events (`script.rs`).
    pub(crate) script: Script,
    cadence: Option<Duration>,
    end: Instant,
    actions: Vec<Action>,
    pub metrics: Metrics,
    /// Scenario name and seed, for the summary.
    pub(crate) scenario_name: String,
    pub(crate) seed: u64,
    pub(crate) per_node_summary: bool,
    /// The scenario's settle time, a phase boundary of the summary.
    pub(crate) settle: Instant,
    /// The event trace, when asked for (`Sim::trace_to`).
    tracer: Option<Tracer>,
    /// What putting the fixed relays where they reach the mesh took.
    pub(crate) sited: Sited,
    /// The per-minute series, when asked for (`Sim::series_on`).
    series: Option<String>,
    /// What becomes of frames addressed to relays (`addressed.rs`).
    pub(crate) addressed: crate::addressed::AddressedWatch,
    /// What the neighbour tables hold, with `tables_on` (`tables.rs`).
    pub(crate) tables: crate::tables::TablesWatch,
    /// The log of what each DATA's sender knew of its next hop, when asked
    /// for (`Sim::margin_to`).
    pub(crate) margin: Option<crate::margin::MarginLog>,
    /// How hand-overs go (`handovers.rs`).
    pub(crate) handovers: crate::handovers::HandOverWatch,
    /// Every boot, watched until the node takes part (`boots.rs`).
    pub(crate) boots: Boots,
    /// Per node, what the trace before its next transmission said it is.
    next_tx: Vec<TxMark>,
    /// Per node, what it last asked to keep across a reboot, and how
    /// often it asked: in all, and after the settle time.
    pub(crate) stored: Vec<Option<bark_node::store::Stored>>,
    /// Each node's battery as its driver knows it (`bark_node::battery`),
    /// and the levels of a driver that reads one.
    pub(crate) batteries: Vec<Battery>,
    levels: Option<BatteryLevels>,
    store_writes: Vec<StoreCount>,
}

/// The interval of the series, µs.
pub(crate) const SERIES_EVERY_US: u64 = 60_000_000;

/// What the trace before a node's transmission said the frame is
/// (`metrics::BootAirtime`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TxMark {
    #[default]
    None,
    Burst,
    Answer,
}

pub(crate) fn secs(s: f64) -> Duration {
    Duration::from_micros((s * 1e6).round() as u64)
}

impl Sim {
    /// Build a simulator from a scenario.
    pub fn new(sc: &Scenario) -> Result<Sim, String> {
        // However the scenario was made, from a file or in code.
        sc.radio.check()?;
        let placed = sc.placed()?;
        if placed.is_empty() {
            return Err("scenario has no nodes".into());
        }
        let mut base = sc.protocol.config();
        if !bark_proto::node::timing_reaches(&base) {
            return Err(format!(
                "heartbeat_max_ms {} is past what a heartbeat's timing reaches, {} ms",
                base.numbers.heartbeat_max.as_millis(),
                u64::from(bark_proto::wire::MAX_TIMING) * bark_proto::wire::TIMING_UNIT.as_millis()
                    / u64::from(bark_proto::radio::CHANNELS),
            ));
        }
        let (placed, sited) = siting::sited(sc, placed, base.node.tx_power_dbm as f64)?;
        let n = placed.len();
        let n_relays = placed.iter().filter(|p| p.role == RoleSpec::Relay).count() as u32;
        // A node whose driver reads its battery has the design's levels
        // (`battery.rs`); without `[battery]` no driver reports one.
        base.node.reads_battery = sc.battery.on;
        let levels = sc.battery.on.then_some(BatteryLevels::DESIGN);
        let radio = sc.radio.clone();
        let origin: Origin = sc.origin;
        let xy: Vec<Xy> = placed.iter().map(|p| p.xy).collect();
        let positions: Vec<Position> = xy.iter().map(|&p| origin.position(p)).collect();
        let names: Vec<Option<String>> = placed.iter().map(|p| p.name.clone()).collect();
        let tx_dbm = vec![base.node.tx_power_dbm as f64; n];
        let site: Vec<Site> = placed.iter().map(PlacedNode::site).collect();
        let people: Vec<u32> = (0..n as u32)
            .filter(|&i| placed[i as usize].person)
            .collect();
        let mut person_of = vec![u32::MAX; n];
        for (k, &i) in people.iter().enumerate() {
            person_of[i as usize] = k as u32;
        }
        let relay_people: Vec<u32> = people.iter().copied().filter(|&i| i < n_relays).collect();
        let moves = sc.movement.fraction > 0.0
            || sc.vehicles.fraction > 0.0
            || (!relay_people.is_empty()
                && (sc.movement.relay_fraction > 0.0 || sc.vehicles.relay_fraction > 0.0));
        let walks = moves.then(|| {
            Walks::new(
                &sc.movement,
                &sc.vehicles,
                &sc.links,
                base.node.tx_power_dbm as f64,
                radio.cutoff_dbm(),
                &xy,
                &site,
                n_relays..n as u32,
                &relay_people,
                sc.seed,
            )
        });
        let walking: Vec<bool> = (0..n as u32)
            .map(|i| walks.as_ref().is_some_and(|w| w.walks(i)))
            .collect();
        let keys: Vec<u32> = placed.iter().map(|p| p.key).collect();
        let links = LinkTable::build(
            &sc.links,
            &NodeRadio {
                xy: &xy,
                tx_dbm: &tx_dbm,
                site: &site,
                names: &names,
                walks: &walking,
                keys: Some(&keys),
            },
            radio.cutoff_dbm(),
            sc.seed,
        )?;

        let mut ids: Vec<NodeId> = match sc.ids {
            Ids::Sequence => (0..n as u32).map(node_id).collect(),
            Ids::Random => random_ids(sc.seed, n),
        };
        let pairs = draw_pairs(
            &sc.shared_ids,
            sc.seed,
            n_relays,
            &walking,
            &links,
            radio.sensitivity_dbm(),
        )?;
        for p in &pairs {
            if p.shared {
                ids[p.b as usize] = ids[p.a as usize];
            }
        }
        let app = Applications::new(sc, &placed, &ids)?;
        let mut homes = vec![None; n];
        for h in &sc.homes {
            let c = Channel::new(h.channel)
                .ok_or_else(|| format!("home {}: no channel {}", h.node, h.channel))?;
            homes[resolve(&placed, &h.node)? as usize] = Some(c);
        }
        let core_seed = |i: usize| stream_seed(sc.seed, Purpose::CoreSeed, i as u64);
        let channels = Channel::all().count();
        let stored: Vec<Option<Stored>> = (0..n)
            .map(|i| {
                let hours = sc.gps.relays_still_h.filter(|_| i < n_relays as usize)?;
                Some(Stored {
                    home: Channel::all().nth(core_seed(i) as usize % channels)?,
                    place: positions[i],
                    carried: false,
                    map_point: false,
                    anchor: None,
                    role: bark_proto::store::Role::Relay,
                    still_hours: hours,
                })
            })
            .collect();
        // A sleepy node placed indoors may have no place: built with
        // none, as a board whose person set no point on the map.
        let unplaced: Vec<bool> = (0..n)
            .map(|i| {
                i >= n_relays as usize
                    && placed[i].indoor
                    && Stream::new(sc.seed, Purpose::Places, i as u64).chance(sc.places.none)
            })
            .collect();
        let config_for = |i: usize| Config {
            node: NodeFacts {
                position: match unplaced[i] {
                    true => Position::default(),
                    false => positions[i],
                },
                placed: !unplaced[i],
                node_id: ids[i],
                stored: stored[i],
                ..base.node
            },
            switches: Switches {
                home_override: homes[i],
                ..base.switches
            },
            ..base
        };
        let relays: Vec<Relay> = (0..n)
            .map(|i| Relay::new(config_for(i), core_seed(i)))
            .collect();

        let nodes: Vec<NodeState> = (0..n)
            .map(|_| NodeState {
                alive: true,
                present: true,
                avail_dark: false,
                group_dark: 0,
                group_together: None,
                with: None,
                resting: None,
                listen_from: Instant::ZERO,
                ex: None,
                ex_gen: 0,
                wake_at: None,
                woken: (Instant::ZERO, 0),
                lock: Lock::Idle,
                arrivals: Vec::new(),
                observer: None,
                frames: 0,
                checks: 0,
                held: None,
                held_gen: 0,
                restarts: 0,
                beats: BeatRing::default(),
                sniff: None,
                sniff_since: Instant::ZERO,
                off: false,
                loud: None,
            })
            .collect();

        let noise_dbm = radio.noise_floor_dbm();
        let sens_dbm = radio.sensitivity_dbm();
        let rej = [0u8, 1, 2].map(|o| {
            phy::mw(
                -radio
                    .rejection_db(o)
                    .expect("offsets 0..=2 have a rejection"),
            )
        });
        let busy_over_noise = phy::mw(bark_proto::tables::busy::BUSY_THRESHOLD_DB as f64) - 1.0;
        let tries: Vec<u64> = placed.iter().map(PlacedNode::place_key).collect();
        let noise = Noise::new(&sc.noise, &site, &tries, sc.seed, noise_dbm)?;

        let mut sim = Sim {
            curve: ErrorCurve::new(&radio),
            radio,
            sens_dbm,
            noise,
            rej,
            busy_over_noise,
            links,
            names,
            xy,
            relay_index: (0..n_relays).map(|i| (key(ids[i as usize]), i)).collect(),
            queue_peaks: vec![QueuePeak::default(); ids.len()],
            arrival_hops: [0; 256],
            sleepy_index: (n_relays..n as u32)
                .map(|i| (key(ids[i as usize]), i))
                .collect(),
            sleepy_data: crate::sleepy_data::SleepyDataWatch::new(n - n_relays as usize),
            beat_losses: HashMap::new(),
            groups_together: Vec::new(),
            checks: crate::checks::Checks::new(n),
            reboot_groups: Vec::new(),
            orphans: HashMap::new(),
            ids,
            pairs,
            gps_fault: vec![None; n],
            gps: sc.gps.clone(),
            gps_error: Vec::new(),
            receivers: vec![Default::default(); n],
            carried: Default::default(),
            changing: Default::default(),
            positions,
            sites: site,
            walks,
            origin,
            fixing: false,
            was_booting: false,
            n_relays,
            external: (0..n as u32).map(|i| i < n_relays).collect(),
            power: None,
            battery: None,
            update: None,
            install: None,
            relays,
            nodes,
            now: Instant::ZERO,
            heap: Events::new(),
            wakeups: Wakeups::new(n),
            #[cfg(test)]
            stuck_at_now: None,
            seq: 0,
            txs: Vec::new(),
            free_slots: Vec::new(),
            slot_gen: Vec::new(),
            next_key: 0,
            interferers: Vec::new(),
            traffic: Traffic::new(n, sc.seed),
            homes: None,
            home_nodes_placed: placed.iter().filter(|p| p.home_node).count() as u64,
            powered: vec![false; n],
            people,
            person_of,
            boot_at: vec![Instant::ZERO; n],
            clocks: (0..n as u64)
                .map(|i| {
                    let drift = sc.clocks.drift_ppm;
                    if drift > 0.0 {
                        let u = Stream::new(sc.seed, Purpose::Clock, i).uniform();
                        Clock::off_by((2.0 * u - 1.0) * drift)
                    } else {
                        Clock::default()
                    }
                })
                .collect(),
            pending_boot: vec![true; n],
            sleepy_since: vec![None; n],
            unplaced: (0..n as u32).filter(|&i| unplaced[i as usize]).collect(),
            first_anchor: vec![None; n],
            anchor_listen_at: vec![None; n],
            back_since: vec![None; n],
            anchor_switch: vec![(None, 0); n],
            anchorless_since: vec![None; n],
            spells: Vec::new(),
            anchorless: Vec::new(),
            availability: None,
            avail_rng: Vec::new(),
            back_at: Vec::new(),
            leaf_nodes: HashMap::new(),
            texts: Texts::default(),
            app,
            msg_minutes: None,
            holder_beats: Default::default(),
            script: Script::default(),
            cadence: sc.metrics.cadence_s.map(secs),
            end: Instant::ZERO + secs(sc.duration_s),
            actions: Vec::new(),
            metrics: Metrics::new(n),
            scenario_name: sc.name.clone(),
            seed: sc.seed,
            per_node_summary: sc.metrics.per_node,
            settle: Instant::ZERO + secs(sc.settled_s()),
            tracer: None,
            sited,
            series: None,
            addressed: Default::default(),
            tables: Default::default(),
            margin: None,
            handovers: Default::default(),
            boots: Boots::new(n),
            next_tx: vec![TxMark::None; n],
            batteries: stored
                .iter()
                .map(|s| Battery::at_boot(Default::default(), levels, s.map(|s| s.role)))
                .collect(),
            levels,
            stored: stored
                .into_iter()
                .map(|s| {
                    s.map(|core| bark_node::store::Stored {
                        core,
                        battery: Default::default(),
                    })
                })
                .collect(),
            store_writes: vec![StoreCount::default(); n],
        };
        sim.texts.component = sim.components();
        sim.setup(sc, &placed)?;
        Ok(sim)
    }

    fn setup(&mut self, sc: &Scenario, placed: &[PlacedNode]) -> Result<(), String> {
        let n = placed.len();
        // Switch-on: every node is off until its boot.
        for i in 0..n {
            // A person switches a relay on as a sleepy node.
            let window = if (i as u32) < self.n_relays && self.person_of[i] == u32::MAX {
                sc.boot.relays_s
            } else {
                sc.boot.sleepy_s
            };
            let at = if window > 0.0 {
                let mut r = Stream::new(sc.seed, Purpose::Boot, i as u64);
                Instant::ZERO + secs(r.uniform() * window)
            } else {
                Instant::ZERO
            };
            self.boot_at[i] = at;
            self.nodes[i].alive = false;
            self.push(at, Ev::Boot(i as u32));
        }
        // The relays placed as such: those placed as people may be many.
        let all_relays: Vec<String> = (0..self.n_relays)
            .filter(|&i| self.person_of[i as usize] == u32::MAX)
            .map(|i| format!("relay:{i}"))
            .collect();
        let observers = sc.metrics.observers.iter().flat_map(|o| {
            if o == "relay:*" {
                all_relays.clone()
            } else {
                vec![o.clone()]
            }
        });
        for o in observers {
            let i = resolve(placed, &o)?;
            self.nodes[i as usize].observer = Some(self.metrics.observers.len() as u32);
            self.metrics.observers.push(Observer {
                node: i,
                ..Observer::default()
            });
        }
        for (k, s) in sc.interferers.iter().enumerate() {
            if Channel::new(s.channel).is_none() {
                return Err(format!("interferer {k}: channel {} out of plan", s.channel));
            }
            if s.mean_on_s <= 0.0 {
                return Err(format!("interferer {k}: mean_on_s must be positive"));
            }
            let at = Xy { x: s.x, y: s.y };
            let floor = self.radio.cutoff_dbm();
            let walks = self.walks.as_ref();
            let reach = self
                .xy
                .iter()
                .enumerate()
                .filter(|(i, _)| !walks.is_some_and(|w| w.walks(*i as u32)))
                .filter_map(|(i, &p)| {
                    let mut dbm = s.power_dbm - sc.links.path_loss_db(at.dist(p));
                    if placed[i].indoor {
                        dbm -= sc.links.indoor_loss_db;
                    }
                    (dbm >= floor).then_some((i as u32, dbm as f32))
                })
                .collect();
            let mut rng = Stream::new(sc.seed, Purpose::Interferer, k as u64);
            // Start in the stationary state.
            let p_on = if s.mean_off_s > 0.0 {
                s.mean_on_s / (s.mean_on_s + s.mean_off_s)
            } else {
                1.0
            };
            let start_on = rng.chance(p_on) || s.mean_off_s <= 0.0;
            self.interferers.push(Interferer {
                channel: s.channel,
                lora: s.lora,
                mean_on_s: s.mean_on_s,
                mean_off_s: s.mean_off_s,
                at,
                power_dbm: s.power_dbm,
                reach,
                moving: Vec::new(),
                on: false,
                gen: 0,
                key: 0,
                end: Instant::ZERO,
                rng,
            });
            let from = Instant::ZERO + secs(s.from_s.max(0.0));
            if start_on {
                self.push(from, Ev::Interferer(k as u32, 0));
            } else {
                let off = secs(self.interferers[k].rng.exponential(s.mean_off_s));
                self.push(from + off, Ev::Interferer(k as u32, 0));
            }
        }
        self.traffic_setup(sc, placed)?;
        if let Some(a) = &sc.availability {
            if a.mean_available_s <= 0.0 || a.mean_dark_s <= 0.0 {
                return Err("availability periods must be positive".into());
            }
            self.availability = Some((a.mean_available_s, a.mean_dark_s));
            // Each sleepy node's process starts at its switch-on.
            for i in self.n_relays..n as u32 {
                let r = Stream::new(sc.seed, Purpose::Availability, i as u64);
                self.avail_rng.push(r);
                self.leaf_nodes.insert(self.node_id(i).0, i);
            }
            self.back_at = vec![None; self.avail_rng.len()];
        }
        self.script = Script::new(sc, placed, &mut self.pending_boot)?;
        let times: Vec<Instant> = self.script.times().collect();
        for (k, at) in times.into_iter().enumerate() {
            self.push(at, Ev::Script(k as u32));
        }
        if let Some(step) = self.links.fading_step() {
            self.push(Instant::ZERO + step, Ev::FadeTick);
        }
        // Walkers move whether their node is on or not.
        let legs: Vec<Instant> = self
            .walks
            .iter()
            .flat_map(|w| w.walkers.iter().map(|k| k.until))
            .collect();
        for (w, until) in legs.into_iter().enumerate() {
            self.push(until, Ev::Leg(w as u32));
        }
        for (k, f) in sc.gps.faults.iter().enumerate() {
            let mut r = Stream::new(sc.seed, Purpose::Gps, k as u64);
            let walks = self.walks.as_ref();
            let pool: Vec<u32> = if f.sleepy {
                (self.n_relays..n as u32)
                    .filter(|&i| !walks.is_some_and(|w| w.walks(i)))
                    .collect()
            } else {
                (0..self.n_relays)
                    .filter(|&i| !walks.is_some_and(|w| w.walks(i)))
                    .collect()
            };
            let mut pool: Vec<u32> = pool
                .into_iter()
                .filter(|&i| self.gps_fault[i as usize].is_none())
                .collect();
            if pool.len() < f.count as usize {
                return Err(format!("gps fault {k}: only {} nodes", pool.len()));
            }
            for _ in 0..f.count {
                let i = pool.swap_remove(r.range(0, pool.len() as u64 - 1) as usize);
                let a = r.uniform() * std::f64::consts::TAU;
                let size = match f.kind {
                    crate::scenario::FaultKind::Jump => f.distance_m,
                    crate::scenario::FaultKind::Drift => f.speed_m_s,
                };
                let dir = Xy {
                    x: a.cos(),
                    y: a.sin(),
                };
                let at = Instant::ZERO + secs(f.at_s);
                self.gps_fault[i as usize] = Some((at, f.kind, size, dir));
                self.metrics.research.gps_nodes[usize::from(f.sleepy)].push(i);
                if !f.sleepy {
                    self.push(at, Ev::Gps(i));
                }
            }
        }
        if sc.gps.error_m > 0.0 {
            self.gps_error = (0..self.n_relays)
                .map(|i| {
                    let mut r = Stream::new(sc.seed, Purpose::GpsError, i as u64);
                    let e = Xy {
                        x: r.normal() * sc.gps.error_m,
                        y: r.normal() * sc.gps.error_m,
                    };
                    (e, Instant::ZERO, r)
                })
                .collect();
        }
        if sc.gps.relays_every_s > 0.0 {
            for i in 0..self.n_relays {
                if self.gps_fault[i as usize].is_none() {
                    let at = self.boot_at[i as usize] + secs(sc.gps.relays_every_s);
                    self.push(at, Ev::Gps(i));
                }
            }
        }
        for (k, g) in sc.dark_groups.iter().enumerate() {
            let near = resolve(placed, &g.near)?;
            let c = self
                .nearest_still_sleepy(near, g.count, n as u32)
                .ok_or(format!("dark group {k}: too few sleepy nodes"))?;
            self.groups_together.push(g.together);
            self.metrics.research.groups.push(crate::metrics::Group {
                near,
                from_s: g.at_s,
                to_s: g.at_s + g.for_s,
                members: c,
            });
            self.push(Instant::ZERO + secs(g.at_s), Ev::Group(k as u32, true));
            self.push(
                Instant::ZERO + secs(g.at_s + g.for_s),
                Ev::Group(k as u32, false),
            );
        }
        for (k, g) in sc.reboot_groups.iter().enumerate() {
            let near = resolve(placed, &g.near)?;
            let c = self
                .nearest_still_sleepy(near, g.count, n as u32)
                .ok_or(format!("reboot group {k}: too few sleepy nodes"))?;
            self.reboot_groups.push((c, g.own_reboot));
            self.push(Instant::ZERO + secs(g.at_s), Ev::Reboots(k as u32));
        }
        if let Some(c) = self.cadence {
            self.push(Instant::ZERO + c, Ev::Sample);
        }
        if let Some(u) = &sc.update {
            self.update_setup(u, sc, placed)?;
        }
        self.install_setup(sc)?;
        self.power_setup(&sc.power, sc.seed)?;
        self.battery_setup(&sc.battery, sc.seed)?;
        // After the power: a home is a fixed relay.
        self.homes_setup(&sc.homes_of_people)
    }

    /// The send queue's peaks over relays and the hop counts DATA arrived
    /// with (spec "Send queue"): the most, and the 99th and 99.9th
    /// percentiles.
    pub fn places_report(&self) -> String {
        let pct = |v: &[u16], p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)];
        let mut places: Vec<u16> = self.queue_peaks.iter().map(|p| p.places).collect();
        let mut regular: Vec<u16> = self.queue_peaks.iter().map(|p| p.regular).collect();
        places.sort_unstable();
        regular.sort_unstable();
        let all: u64 = self.arrival_hops.iter().sum();
        let count_at = |p: f64| {
            let want = (all as f64 * p).ceil() as u64;
            let mut seen = 0;
            for (h, &n) in self.arrival_hops.iter().enumerate() {
                seen += n;
                if seen >= want {
                    return h;
                }
            }
            255
        };
        let most = self.arrival_hops.iter().rposition(|&n| n > 0).unwrap_or(0);
        let busy = places.iter().filter(|&&p| p > 0).count();
        format!(
            "send queue peaks over {} nodes: hop places held at once max {} p99.9 {} p99 {} ({} nodes held any); regular room max {} p99.9 {} p99 {}\nDATA received by the node it was for: {all}, hop count p99 {} p99.9 {} max {most}\n",
            places.len(),
            places[places.len() - 1],
            pct(&places, 0.999),
            pct(&places, 0.99),
            busy,
            regular[regular.len() - 1],
            pct(&regular, 0.999),
            pct(&regular, 0.99),
            count_at(0.99),
            count_at(0.999),
        )
    }

    pub(crate) fn push(&mut self, t: Instant, ev: Ev) {
        self.seq += 1;
        self.heap.push(queue::order(t, self.seq), ev);
    }

    /// Current simulated time.
    pub fn now(&self) -> Instant {
        self.now
    }

    /// Scenario end.
    pub fn end(&self) -> Instant {
        self.end
    }

    /// Number of nodes.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Number of relays (nodes `0..relays()` are relays, the rest leaves).
    pub fn relays(&self) -> u32 {
        self.n_relays
    }

    /// Whether node `i` was placed as a relay, not as one of the people.
    pub(crate) fn placed_relay(&self, i: u32) -> bool {
        i < self.n_relays && self.person_of[i as usize] == u32::MAX
    }

    /// The link table.
    pub fn links(&self) -> &LinkTable {
        &self.links
    }

    /// A node's resting channel.
    pub fn resting(&self, node: u32) -> Option<Channel> {
        self.nodes[node as usize].resting
    }

    /// A node's core.
    pub fn relay(&self, i: u32) -> &Relay {
        &self.relays[i as usize]
    }

    /// Human label for a node, for messages.
    pub fn label(&self, node: u32) -> String {
        let role = if node < self.n_relays {
            "relay"
        } else {
            "leaf"
        };
        match &self.names[node as usize] {
            Some(n) => format!("{role} {node} ({n})"),
            None => format!("{role} {node}"),
        }
    }

    /// Write the per-node event trace (`trace.rs`) to `out` from now on.
    pub fn trace_to(&mut self, out: Box<dyn std::io::Write>) {
        let n = self.nodes.len() as u32;
        let names = Names {
            labels: (0..n).map(|i| self.label(i)).collect(),
            ids: (0..n).map(|i| (self.node_id(i).0, i)).collect(),
        };
        self.tracer = Some(Tracer::new(out, names));
    }

    /// Run to the scenario end.
    pub fn run(&mut self) {
        self.run_until(self.end);
        for n in 0..self.node_count() as u32 {
            self.wake(n);
            if let Some(t) = self.sleepy_since[n as usize].take() {
                self.count_sleepy(n, t);
            }
            // Searches under way count to the end, and the relays' time
            // and walks.
            self.gps_off(n);
            self.gps_flush(n);
            self.carried_walk_end(n);
        }
        if let Some(t) = &mut self.tracer {
            t.flush();
        }
    }

    /// Process every event at or before `t`, then set the clock to `t`.
    pub fn run_until(&mut self, t: Instant) {
        loop {
            let event = self.heap.peek();
            let wakeup = self.wakeups.peek();
            let next = match (event, wakeup) {
                (Some(e), Some((w, _))) => e.min(w),
                (Some(e), None) => e,
                (None, Some((w, _))) => w,
                (None, None) => break,
            };
            if queue::time(next) > t {
                break;
            }
            self.now = queue::time(next);
            self.metrics.events += 1;
            if let Some((_, n)) = wakeup.filter(|&(w, _)| w == next) {
                // The wakeup stays queued while the core runs, so that the
                // one it sets next takes its place in one move.
                let st = &mut self.nodes[n as usize];
                if st.alive {
                    st.wake_at = None;
                    st.woken = match st.woken {
                        (at, times) if at == self.now => (at, times + 1),
                        _ => (self.now, 1),
                    };
                    if st.woken.1 > WAKES_AT_ONE_INSTANT {
                        self.stuck(n);
                    }
                    self.deliver(n, Event::Wakeup);
                }
                if self.wakeups.get(n) == Some(next) {
                    self.wakeups.set(n, None);
                }
            } else {
                let (_, ev) = self.heap.pop().expect("peeked");
                self.dispatch(ev);
            }
        }
        self.now = self.now.max(t);
    }

    /// Stop the run: `node` asks to be woken at the instant it was just
    /// woken at, and would be for ever, as simulated time does not pass.
    #[cold]
    fn stuck(&self, node: u32) -> ! {
        let local = self.clocks[node as usize].local(self.now);
        panic!(
            "node {} woken {} times at {} s without time passing; due: {:?}",
            self.label(node),
            WAKES_AT_ONE_INSTANT,
            self.now.as_micros() as f64 / 1e6,
            self.relays[node as usize].left_due(local),
        );
    }

    fn dispatch(&mut self, ev: Ev) {
        match ev {
            Ev::Boot(n) => {
                if std::mem::take(&mut self.pending_boot[n as usize]) {
                    self.start(n, BootKind::Initial);
                }
            }
            Ev::AirStart(slot, g) => self.air_start(slot, g),
            Ev::AirEnd(slot, g) => self.air_end(slot, g, false),
            Ev::RssiRead(n, g) => self.rssi_read(n, g),
            Ev::ExcursionEnd(n, g) => self.excursion_end(n, g),
            Ev::Flow(k) => self.flow(k),
            Ev::Poisson(n) => self.poisson_arrival(n),
            Ev::Reply(src, tag) => self.reply(src, tag),
            Ev::Fetch(p) => self.fetch_due(p),
            Ev::FadeTick => {
                self.links.fading_tick();
                let step = self.links.fading_step().expect("fading on");
                self.push(self.now + step, Ev::FadeTick);
            }
            Ev::Interferer(k, g) => self.interferer_toggle(k, g),
            Ev::InterfererMoves(k, g) => {
                if self.interferers[k as usize].gen == g && self.interferers[k as usize].on {
                    self.interferer_reaches_walkers(k);
                    self.push(self.now + crate::walk::REGRID, Ev::InterfererMoves(k, g));
                }
            }
            Ev::Availability(n) => self.availability_toggle(n),
            Ev::Script(k) => self.run_script(k),
            Ev::Held(n, g) => {
                let st = &mut self.nodes[n as usize];
                if st.alive && st.held_gen == g {
                    if let Some((kind, c)) = st.held.take() {
                        self.begin_excursion(n, kind, c, None, false);
                    }
                }
            }
            Ev::Update => {
                if let Some(u) = self.update.as_mut() {
                    let (holder, image) = (u.holder, u.image);
                    u.give(self.now);
                    self.deliver(holder, Event::UpdateStore(UpdateStore::Holds(image)));
                }
            }
            Ev::UpdateNext => {
                if let Some(u) = self.update.as_mut() {
                    let (holder, image) = (u.holder, u.next);
                    u.give_next(self.now);
                    self.deliver(holder, Event::UpdateStore(UpdateStore::Holds(image)));
                }
            }
            Ev::UpdateSample => self.update_sample(),
            Ev::Forge(on) => self.forge(on),
            Ev::Stage(n) => self.stage(n, None),
            Ev::Install(n) => self.check_moment(n),
            Ev::Swapped(n) => self.swapped(n),
            Ev::Sample => {
                self.metrics.sample(self.now.as_micros());
                self.sample_load();
                if self.now.as_micros().is_multiple_of(SERIES_EVERY_US) {
                    self.series_rows();
                    self.sample_anchors();
                    self.sample_anchorless();
                    self.sample_dense();
                    self.sample_tables();
                }
                let c = self.cadence.expect("sampling on");
                self.push(self.now + c, Ev::Sample);
            }
            Ev::Leg(w) => {
                let walks = self.walks.as_mut().expect("walkers");
                let until = walks.next_leg(w, self.now);
                let k = &walks.walkers[w as usize];
                let (node, walking) = (k.node, k.walking);
                if self.now >= self.settle {
                    self.metrics.sleep.walks[usize::from(walking)] += 1;
                }
                self.power_walk(node, walking);
                self.carried_walk(node, walking);
                self.gps_moved(node);
                self.push(until, Ev::Leg(w));
            }
            Ev::Group(k, dark) => {
                let members = self.metrics.research.groups[k as usize].members.clone();
                let together = self.groups_together[k as usize];
                for n in members {
                    let st = &mut self.nodes[n as usize];
                    if dark {
                        st.group_dark += 1;
                        if together {
                            st.group_together = Some(k);
                        }
                    } else {
                        st.group_dark -= 1;
                        if st.group_together == Some(k) {
                            st.group_together = None;
                        }
                    }
                    self.set_presence(n);
                }
            }
            Ev::Reboots(k) => {
                let (members, own) = self.reboot_groups[k as usize].clone();
                let kind = if own {
                    BootKind::Own
                } else {
                    BootKind::Restart
                };
                for n in members {
                    self.reboot(n, kind, true);
                }
            }
            Ev::Fix(n) => self.fix(n),
            Ev::GpsFix(n, run) => self.gps_fix(n, run),
            Ev::GpsEnd(n, run) => self.gps_end(n, run),
            Ev::Power(n) => self.power_toggle(n),
            Ev::Grid(on) => self.grid(on),
            Ev::Battery => self.battery_tick(),
            Ev::Gps(n) => {
                self.fix(n);
                let every = match self.gps.relays_every_s {
                    s if s > 0.0 => secs(s),
                    _ => Duration::from_secs(1),
                };
                self.push(self.now + every, Ev::Gps(n));
            }
        }
    }

    /// Keep the per-minute series (`bark-sim --series FILE`); needs the
    /// metrics cadence to divide a minute.
    pub fn series_on(&mut self) {
        let mut s = String::new();
        for i in 0..self.n_relays {
            let xy = self.xy(i);
            s.push_str(&format!(
                "{{\"relay\":{i},\"x\":{:.0},\"y\":{:.0},\"site\":\"{:?}\"}}\n",
                xy.x,
                xy.y,
                self.site(i)
            ));
        }
        self.series = Some(s);
    }

    /// The series so far, one JSON object a line: each relay once with
    /// its place, then per minute each relay's counters and load, and the
    /// leaves' counters summed.
    pub fn series(&self) -> Option<&str> {
        self.series.as_deref()
    }

    fn series_rows(&mut self) {
        let Some(mut s) = self.series.take() else {
            return;
        };
        let t = self.now.as_micros() / 1_000_000;
        for (i, r) in self.relays[..self.n_relays as usize].iter().enumerate() {
            let l = r.load(self.clocks[i].local(self.now));
            let rec = r.records(self.clocks[i].local(self.now));
            let m = serde_json::to_string(&self.metrics.nodes[i]).expect("serialisable");
            s.push_str(&format!(
                "{{\"t\":{t},\"n\":{i},\"alive\":{},\"booting\":{},\"home\":{},\"busy\":{:.5},\"busy_min\":{:.5},\"bucket_us\":{},\"sq\":{},\"dq\":{},\"lv\":{},\"nb\":{},\"hp\":{},\"wt\":{},\"rt\":{},\"rc\":{},\"rb\":{},\"rec\":{},\"rec_idle_s\":{},\"m\":{m}}}\n",
                self.nodes[i].alive,
                r.booting(),
                r.home().index(),
                r.busy().fraction(r.home()) as f64 / bark_proto::tables::busy::ONE as f64,
                bark_proto::Channel::all()
                    .map(|c| r.busy().fraction(c))
                    .min()
                    .unwrap_or(0) as f64
                    / bark_proto::tables::busy::ONE as f64,
                l.bucket.as_micros(),
                l.send_queue,
                l.delivery_queue,
                l.heard,
                l.neighbours,
                l.hop_places,
                l.waiting,
                l.returns,
                l.candidates,
                l.banned,
                rec.0,
                rec.1.map_or(-1, |d| (d.as_micros() / 1_000_000) as i64)
            ));
        }
        self.addressed_unanswered();
        let mut a = crate::metrics::LeafSums::default();
        for (k, leaf) in self.relays[self.n_relays as usize..].iter().enumerate() {
            let n = self.n_relays as usize + k;
            a.add(
                &self.metrics.nodes[n],
                leaf.anchor().is_some(),
                leaf.holding().next().is_some(),
                self.traffic.offers[n].is_some(),
                self.nodes[n].present,
            );
        }
        let app = &self.metrics.app;
        s.push_str(&format!(
            "{{\"t\":{t},\"leaves\":{},\"addressed\":{},\"sleep\":{},\"originated\":{},\"delivered\":{},\"skipped\":{}}}\n",
            serde_json::to_string(&a).expect("serialisable"),
            serde_json::to_string(&self.metrics.addressed).expect("serialisable"),
            serde_json::to_string(&self.metrics.sleep).expect("serialisable"),
            app.originated,
            app.delivered,
            app.skipped
        ));
        self.series = Some(s);
    }

    /// Sample every running relay's bucket, queues and tables.
    fn sample_load(&mut self) {
        use bark_proto::tables::budget::REPLY_RESERVE;
        use bark_proto::tables::neighbours::NEIGHBOURS;
        let full_frame = time_on_air(MAX_FRAME as u8, MIN_PREAMBLE_SYMBOLS);
        for (i, r) in self.relays[..self.n_relays as usize].iter().enumerate() {
            if !self.nodes[i].alive || r.booting() {
                continue;
            }
            let l = r.load(self.clocks[i].local(self.now));
            self.metrics.nodes[i]
                .load
                .get_or_insert_with(Default::default)
                .add(&l, REPLY_RESERVE + full_frame, REPLY_RESERVE, NEIGHBOURS);
            if r.handing_over() {
                if let Some(load) = &mut self.metrics.nodes[i].load {
                    load.handing_over += 1;
                }
            }
        }
    }

    // ---- Core boundary -------------------------------------------------

    /// Hand one event to a core, then perform the actions it emitted, in
    /// order, and re-read its wakeup.
    pub(crate) fn deliver(&mut self, node: u32, ev: Event<'_>) {
        let mut buf = std::mem::take(&mut self.actions);
        buf.clear();
        let now = self.now;
        if let Some(t) = &mut self.tracer {
            t.event(now, node, &ev, &self.texts.tags);
        }
        self.note_beat(node, &ev);
        if let Event::Received { bytes, .. } = &ev {
            if let Ok(bark_proto::wire::Packet::Data(d)) = bark_proto::wire::Packet::decode(bytes) {
                if d.dst_hop == self.relays[node as usize].id() {
                    self.arrival_hops[d.hops.min(255) as usize] += 1;
                    if d.dst_id == d.dst_hop {
                        let tag = self.texts.tags.get(&d.msg_id()).copied();
                        if let Some(o) = tag.and_then(|t| self.texts.records.get_mut(t as usize)) {
                            o.at_dst = Some((d.hops, d.wrong));
                        }
                    }
                }
            }
        }
        if let Event::Received { bytes, .. } = &ev {
            self.update_received(node, bytes);
        }
        self.handover_before(node, &ev);
        let clock = self.clocks[node as usize];
        let c = &mut self.relays[node as usize];
        self.was_booting = c.booting();
        let received = matches!(ev, Event::Received { .. });
        c.handle(ev, clock.local(now), &mut |a| buf.push(a));
        // The policy, asked of each image the step left offered: with an
        // update the driver takes every image, without one none.
        while let Some(image) = c.offered() {
            let takes = self.update.as_mut().is_some_and(|u| u.offered(node, image));
            c.policy(image, takes, clock.local(now));
        }
        let (regular, places) = c.queue_use();
        let peak = &mut self.queue_peaks[node as usize];
        peak.regular = peak.regular.max(regular as u16);
        peak.places = peak.places.max(places as u16);
        let relays = &self.relays;
        self.boots
            .after_event(node, &relays[node as usize], now, received, |n| {
                relays[n as usize].home()
            });
        self.handover_after(node);
        let c = &mut self.relays[node as usize];
        let wake = c.next_wakeup().map(|t| clock.true_time(t));
        // A core stuck at the instant it was woken at, for the guard's test.
        #[cfg(test)]
        let wake = if self.stuck_at_now == Some(node) {
            Some(now)
        } else {
            wake
        };
        if node >= self.n_relays || c.sleepy() {
            let anchor = c.anchor().map(|a| a.position);
            let alone = c.in_anchorless_mode();
            let since = &mut self.anchorless_since[node as usize];
            match (*since, alone) {
                (None, true) => *since = Some(now),
                (Some(t), false) => {
                    if anchor.is_some() {
                        self.spells.push((t, now));
                        let s = |t: Instant| t.as_micros() as f64 / 1e6;
                        self.metrics.nodes[node as usize]
                            .anchored_s
                            .push((s(now), s(t)));
                    }
                    *since = None;
                }
                _ => {}
            }
            self.attached(node, anchor);
            self.checks_after(node);
            self.power_after(node);
        }
        for a in buf.drain(..) {
            self.apply(node, a, false);
        }
        self.actions = buf;
        self.sleepy_clock(node);
        self.card_due(node);
        // What the update's driver side owes the cores, after the event.
        let owed = self
            .update
            .as_mut()
            .map(|u| (u.holder, std::mem::take(&mut u.owed)));
        if let Some((holder, owed)) = owed {
            for (n, cmd) in owed {
                // An image gathered whole is checked and staged; the first
                // holder was given its image and runs it.
                let staged = match cmd {
                    UpdateStore::Holds(image) if n != holder => Some(image),
                    _ => None,
                };
                self.deliver(n, Event::UpdateStore(cmd));
                if let Some(image) = staged {
                    self.stage(n, Some(image));
                }
            }
        }
        self.after_install_event(node);
        if let Some(u) = self.update.as_mut() {
            u.sought_now(node, self.relays[node as usize].seeking(), self.now);
        }
        self.gps_account(node);
        let st = &mut self.nodes[node as usize];
        if st.wake_at != wake {
            st.wake_at = wake;
            let order = wake.map(|t| {
                self.seq += 1;
                // Late is allowed, early is not: a past deadline fires now.
                queue::order(t.max(now), self.seq)
            });
            self.wakeups.set(node, order);
        }
        // The application asks again after every event
        // (docs/core-interface.md, "Application").
        if self.has_to_offer(node) {
            self.offer(node);
        }
    }

    /// Sleepy nodes whose anchor was removed or restarted: how many, how
    /// many an anchor heard again and the median and 90th percentile of
    /// how long that took, s; and the messages for them originated after
    /// that, and of those delivered.
    pub fn orphans(&self) -> (u64, u64, Option<f64>, Option<f64>, u64, u64) {
        let mut back: Vec<u64> = self
            .orphans
            .values()
            .filter_map(|&(t, b)| b.map(|b| b.since(t).as_micros()))
            .collect();
        back.sort_unstable();
        let at = |p| crate::metrics::percentile(&back, p).map(|us| us as f64 / 1e6);
        let (mut sent, mut got) = (0, 0);
        for o in &self.texts.records {
            if let Some(&(t, _)) = self.orphans.get(&o.dst) {
                if o.t >= t && o.t + Duration::from_secs(600) <= self.end {
                    sent += 1;
                    got += u64::from(o.fate == Fate::Delivered);
                }
            }
        }
        let n = self.orphans.len() as u64;
        (n, back.len() as u64, at(50.0), at(90.0), sent, got)
    }

    /// The radio of `node` receives duty-cycled until `until`, its cycle
    /// starting now. A packet it was receiving is lost unless enough of
    /// its preamble is left for the first window to detect it.
    fn sniff(&mut self, node: u32, until: Instant) {
        self.wake(node);
        if until <= self.now {
            return;
        }
        let detect = SYMBOL_TIME.mul(DETECT_SYMBOLS);
        let st = &self.nodes[node as usize];
        let keeps = matches!(st.lock, Lock::Rx(r) if r.preamble_end >= self.now + detect);
        if !keeps {
            self.abort_lock(node, Deaf::Sniff);
        }
        let st = &mut self.nodes[node as usize];
        st.sniff = Some((self.now, until));
        st.sniff_since = self.now;
    }

    /// The radio of `node` listens in full from now: count the time it
    /// received duty-cycled after the settle time.
    fn wake(&mut self, node: u32) {
        let (now, settle) = (self.now, self.settle);
        let st = &mut self.nodes[node as usize];
        let m = &mut self.metrics.nodes[node as usize];
        if let Some((_, until)) = st.sniff.take() {
            let (from, to) = (st.sniff_since.max(settle), until.min(now));
            if to > from {
                m.sniff_us += to.since(from).as_micros();
            }
        }
    }

    /// Follow whether `node` is on and sleepy, for the time its radio
    /// current is counted over.
    fn sleepy_clock(&mut self, node: u32) {
        let i = node as usize;
        let sleepy = self.nodes[i].alive && self.relays[i].sleepy();
        match (self.sleepy_since[i], sleepy) {
            (None, true) => self.sleepy_since[i] = Some(self.now),
            (Some(t), false) => {
                self.sleepy_since[i] = None;
                self.count_sleepy(node, t);
            }
            _ => {}
        }
    }

    /// `node` was on and sleepy from `t` until now: count the part after
    /// the settle time.
    fn count_sleepy(&mut self, node: u32, t: Instant) {
        let from = t.max(self.settle);
        if self.now > from {
            self.metrics.nodes[node as usize].sleepy_us += self.now.since(from).as_micros();
        }
    }

    /// Once a minute: anchorless entries in the relays' neighbour tables,
    /// and the sleepy nodes without an anchor.
    fn sample_anchorless(&mut self) {
        let n = self.n_relays as usize;
        if n == 0 {
            return;
        }
        let counts: Vec<u32> = self.relays[..n]
            .iter()
            .map(|r| r.neighbours().filter(|e| e.in_anchorless_mode()).count() as u32)
            .collect();
        let mean = counts.iter().sum::<u32>() as f64 / n as f64;
        let most = counts.iter().copied().max().unwrap_or(0);
        let alone = self.relays[n..]
            .iter()
            .filter(|r| r.anchor().is_none())
            .count() as u32;
        self.anchorless
            .push((self.now.as_micros() / 1_000_000, mean, most, alone));
    }

    /// The spells sleepy nodes spent without an anchor past their boot
    /// listen and that began from `from` on: how many ended with an
    /// anchor, how many were still open at the end, and the median and
    /// 90th percentile of the length of those that ended, s.
    pub fn anchorless_spells(&self, from: Instant) -> (u64, u64, Option<f64>, Option<f64>) {
        let mut len: Vec<u64> = self
            .spells
            .iter()
            .filter(|(t, _)| *t >= from)
            .map(|(t, u)| u.since(*t).as_micros())
            .collect();
        len.sort_unstable();
        let open = self
            .anchorless_since
            .iter()
            .flatten()
            .filter(|&&t| t >= from)
            .count() as u64;
        let p = |p| crate::metrics::percentile(&len, p).map(|us| us as f64 / 1e6);
        (len.len() as u64, open, p(50.0), p(90.0))
    }

    /// When the sleepy nodes first took an anchor, s from each one's
    /// switch-on: those that never did, and the median, 90th percentile
    /// and latest of the others.
    pub fn first_anchors(&self) -> (u64, Option<f64>, Option<f64>, Option<f64>) {
        let n = self.n_relays as usize;
        let mut at: Vec<u64> = self.first_anchor[n..]
            .iter()
            .zip(&self.boot_at[n..])
            .filter_map(|(t, b)| t.map(|t| t.since(*b).as_micros()))
            .collect();
        at.sort_unstable();
        let never = (self.first_anchor.len() - n - at.len()) as u64;
        let p = |p| crate::metrics::percentile(&at, p).map(|us| us as f64 / 1e6);
        (
            never,
            p(50.0),
            p(90.0),
            at.last().map(|&us| us as f64 / 1e6),
        )
    }

    /// See `anchorless`.
    pub fn anchorless_series(&self) -> &[(u64, f64, u32, u32)] {
        &self.anchorless
    }

    /// Once a minute after the settle time: sleepy nodes whose anchor would
    /// not hear their beat, on another channel or not in its heard table.
    fn sample_anchors(&mut self) {
        if self.now < self.settle || self.n_relays == 0 {
            return;
        }
        let homes = &mut self.metrics.research.homes;
        homes.resize(
            self.n_relays as usize,
            [0; bark_proto::radio::CHANNELS as usize],
        );
        for (i, h) in homes.iter_mut().enumerate() {
            let r = &self.relays[i];
            if self.nodes[i].alive && !r.booting() {
                h[r.home().index() as usize] += 1;
            }
        }
        let s = &mut self.metrics.sleep;
        s.samples += 1;
        for n in self.n_relays as usize..self.relays.len() {
            let (leaf, st) = (&self.relays[n], &self.nodes[n]);
            let Some(a) = leaf.anchor() else { continue };
            if !st.alive {
                continue;
            }
            let Some(&ai) = self.relay_index.get(&key(a.id)) else {
                continue;
            };
            let anchor = &self.relays[ai as usize];
            s.anchored += 1;
            let off = anchor.home() != leaf.home();
            let unheard = anchor.heard_nodes().get(leaf.id()).is_none();
            s.off_channel += u64::from(off);
            s.unheard += u64::from(unheard);
            let hears = self.nodes[ai as usize].alive && !off && !unheard;
            if let Some(k) = self.walks.as_ref().and_then(|w| w.walker(n as u32)) {
                use crate::metrics::MOVER_STOPS_S;
                let bin = if k.walking {
                    0
                } else {
                    let at = self.now.since(k.since).as_micros() / 1_000_000;
                    1 + MOVER_STOPS_S.iter().take_while(|&&s| at >= s).count()
                };
                let m = &mut self.metrics.research.movers[usize::from(k.route.is_some())][bin];
                m.0 += 1;
                m.1 += u64::from(hears);
            }
            if let Some((_, back @ None)) = self.orphans.get_mut(&(n as u32)) {
                if hears {
                    *back = Some(self.now);
                }
            }
        }
    }

    /// A node hears the beat of a sleepy node that came back into reach,
    /// and is its anchor, or any node if it has none: the network knows the
    /// sleepy node is back.
    fn note_beat(&mut self, receiver: u32, ev: &Event<'_>) {
        if self.leaf_nodes.is_empty() {
            return;
        }
        let Event::Received { bytes, .. } = ev else {
            return;
        };
        let Ok(bark_proto::wire::Packet::Heartbeat(hb)) = bark_proto::wire::Packet::decode(bytes)
        else {
            return;
        };
        self.holder_heard(receiver, hb.id);
        let Some(&leaf) = self.leaf_nodes.get(&hb.id.0) else {
            return;
        };
        let anchor = self.relays[leaf as usize].anchor().map(|a| a.id);
        if anchor.is_some_and(|a| a != self.relays[receiver as usize].id()) {
            return;
        }
        let li = (leaf - self.n_relays) as usize;
        if let Some(t) = self.back_at[li].take() {
            let r = &mut self.metrics.returns;
            r.known += 1;
            r.latencies_us.push(self.now.since(t).as_micros());
        }
    }

    /// Perform one action for `node`. `scripted` actions come from the
    /// scenario rather than the core; their completions go to the log.
    pub(crate) fn apply(&mut self, node: u32, a: Action, scripted: bool) {
        let traced = (!scripted && self.tracer.is_some()).then_some(a);
        if matches!(
            a,
            Action::Listen(_)
                | Action::Lbt(_)
                | Action::Rssi(_)
                | Action::Transmit(_)
                | Action::Serve(_)
        ) {
            // Any use of the radio ends a sniff
            // (docs/core-interface.md, "Radio", rule 10).
            self.wake(node);
        }
        // The core's instants are on its own clock; a script's are true.
        let true_time = |t: Instant| {
            if scripted {
                t
            } else {
                self.clocks[node as usize].true_time(t)
            }
        };
        match a {
            Action::Sniff(until) => self.sniff(node, true_time(until)),
            Action::Locate(until) => self.locate(node, true_time(until)),
            Action::Listen(c) => self.listen(node, c),
            Action::Lbt(c) => self.check(node, ExKind::Lbt, c, scripted),
            Action::Rssi(c) => self.check(node, ExKind::Rssi, c, scripted),
            Action::Seek(_)
            | Action::Gather(_)
            | Action::StorePiece(_)
            | Action::Trace(Trace::SlotPiece(_)) => self.update_action(node, a),
            Action::Transmit(f) | Action::Serve(f) => self.transmit(node, f, scripted),
            Action::App(e) => self.app_event(node, e),
            Action::Store(core) => {
                let battery = self.batteries[node as usize].kept();
                self.keep(node, bark_node::store::Stored { core, battery });
            }
            Action::Trace(Trace::Dropped { msg_id, reason }) => {
                self.power_trace(node, &Trace::Dropped { msg_id, reason });
                self.message_dropped(node, msg_id, reason)
            }
            Action::Trace(t) => self.trace(node, t),
        }
        if let (Some(a), Some(t)) = (traced, &mut self.tracer) {
            t.action(self.now, node, &a, &self.texts.tags);
        }
    }

    /// `node` sends `f`: what is counted of it, then the frame goes out.
    fn transmit(&mut self, node: u32, f: Frame, scripted: bool) {
        self.update_transmit(node, &f);
        let mark = std::mem::take(&mut self.next_tx[node as usize]);
        let air = time_on_air(f.len, f.preamble_symbols).as_micros();
        if self.now >= self.settle && self.relays[node as usize].sleepy() {
            self.metrics.nodes[node as usize].sleepy_airtime_us += air;
        }
        self.metrics
            .boot_airtime
            .add(self.now, mark == TxMark::Burst, mark == TxMark::Answer, air);
        if let (Ok(bark_proto::wire::Packet::Heartbeat(hb)), true) = (
            bark_proto::wire::Packet::decode(f.payload()),
            self.now >= self.settle,
        ) {
            if !hb.ping && !hb.sleepy {
                let bytes = crate::metrics::SlotTiming::bytes(hb.timing);
                let bare = time_on_air(f.len - bytes as u8, f.preamble_symbols).as_micros();
                let t = &mut self.metrics.slot_timing;
                t.sent[bytes] += 1;
                t.added_us += air - bare;
            }
        }
        self.carried_transmit(node, &f);
        self.handover_transmit(node, &f);
        if self.changing.remove(&node) {
            self.power_changed(&f);
            self.carried_changed(node, &f);
        } else {
            self.note_beat_fix(node, &f, scripted);
        }
        self.begin_excursion(node, ExKind::Transmit, f.channel, Some(f), scripted)
    }

    /// A trace of `node`'s core: what it changes here, then what is
    /// counted of it.
    fn trace(&mut self, node: u32, t: Trace) {
        match t {
            Trace::Changed => {
                self.changing.insert(node);
            }
            Trace::Burst => self.next_tx[node as usize] = TxMark::Burst,
            Trace::Answer => self.next_tx[node as usize] = TxMark::Answer,
            _ => {}
        }
        self.power_trace(node, &t);
        self.carried_trace(node, &t);
        self.handover_trace(node, &t);
        self.holders_trace(node, &t);
        self.sleepy_data_trace(node, &t);
        if let Trace::Role { sleepy } = t {
            self.battery_turn(sleepy);
        }
        self.count_trace(node, &t);
    }

    /// `node` takes a GPS fix: where it is, or where a fault says. With
    /// the checks on (spec "Position"), a fix the core finds out of reach
    /// of every relay it knows (`Node::fix_in_reach`) is not handed over.
    /// The check of the satellites' C/N0 cannot be modelled: the
    /// simulator has no satellites.
    fn fix(&mut self, n: u32) {
        self.fix_now(n);
    }

    /// As [`Sim::fix`]; returns whether the core was handed the fix.
    pub(crate) fn fix_now(&mut self, n: u32) -> bool {
        if !self.nodes[n as usize].alive {
            return false;
        }
        // Every reading's signal, as an open sky's, the fix kept or not.
        let cn0 = SIM_CN0;
        self.deliver(n, Event::Platform(Platform::Signal { cn0 }));
        let mut at = self.place(n);
        let fault = self.gps_fault[n as usize].filter(|f| self.now >= f.0);
        if let Some((from, kind, size, dir)) = fault {
            let off = match kind {
                crate::scenario::FaultKind::Jump => size,
                crate::scenario::FaultKind::Drift => {
                    size * self.now.since(from).as_micros() as f64 / 1e6
                }
            };
            at = Xy {
                x: at.x + dir.x * off,
                y: at.y + dir.y * off,
            };
        }
        if let Some((e, last, r)) = self.gps_error.get_mut(n as usize) {
            // A Gauss-Markov step from the last draw (`scenario::Gps`).
            let tau = self.gps.error_correlation_s.max(1e-9);
            let rho = (-(self.now.since(*last).as_micros() as f64 / 1e6) / tau).exp();
            let fresh = self.gps.error_m * (1.0 - rho * rho).sqrt();
            e.x = e.x * rho + fresh * r.normal();
            e.y = e.y * rho + fresh * r.normal();
            *last = self.now;
            at = Xy {
                x: at.x + e.x,
                y: at.y + e.y,
            };
        }
        let position = self.origin.position(at);
        let k = usize::from(n >= self.n_relays);
        // The check of spec "Position" the core answers, unchecked while
        // the node has no place.
        if self.gps.checks && !self.relays[n as usize].fix_in_reach(position) {
            if fault.is_some() {
                self.metrics.research.fixes[k][1] += 1;
            }
            // A dropped fix is no fix, as the firmware's driver tells it.
            self.deliver(n, Event::Platform(Platform::NoFix));
            return false;
        }
        if fault.is_some() {
            self.metrics.research.fixes[k][0] += 1;
        }
        self.fixing = true;
        self.deliver(n, Event::Platform(Platform::Fix { position }));
        self.fixing = false;
        self.carried_fix(n);
        true
    }

    /// `node` sends `f`: if it is a relay that walks, its GPS runs, and
    /// `f` is its heartbeat, it takes a GPS fix as it goes, which its core
    /// is handed next. A sleepy node's fixes, and a resting relay's, come
    /// from the searches its core asks for (`gps.rs`).
    fn note_beat_fix(&mut self, node: u32, f: &Frame, scripted: bool) {
        let walks = self.walks.as_ref().is_some_and(|w| w.walks(node));
        let own_fixes = node < self.n_relays && self.gps.relays_every_s > 0.0;
        if scripted || !walks || own_fixes || !self.relays[node as usize].gps_tracks() {
            return;
        }
        if let Ok(bark_proto::wire::Packet::Heartbeat(_)) =
            bark_proto::wire::Packet::decode(f.payload())
        {
            self.push(self.now, Ev::Fix(node));
        }
    }

    pub(crate) fn listen(&mut self, node: u32, c: Channel) {
        let now = self.now;
        let retune = self.radio.retune();
        let boot = Duration::from_micros(self.radio.stby_to_rx_us);
        let st = &mut self.nodes[node as usize];
        if st.resting == Some(c) {
            return;
        }
        let first = st.resting.is_none();
        st.resting = Some(c);
        self.hear(node, c.index());
        let st = &mut self.nodes[node as usize];
        if !first {
            self.metrics.nodes[node as usize].home_moves += 1;
        }
        if st.ex.is_none() {
            // Not an excursion, but the synthesiser still takes time to
            // settle; nothing that starts before then can be locked.
            st.listen_from = now + if first { boot } else { retune };
            self.abort_lock(node, Deaf::Retune);
        }
    }

    /// A listen-before-talk or an RSSI reading. One that would take the
    /// node off a packet it is receiving waits for the packet's end, at
    /// most one longest frame (docs/core-interface.md, "Radio", rule 8;
    /// spec "Busy estimate": a reading is taken only when no packet is in
    /// progress). Scripted checks are not held.
    fn check(&mut self, node: u32, kind: ExKind, c: Channel, scripted: bool) {
        self.settle(node);
        let now = self.now;
        let st = &mut self.nodes[node as usize];
        let deaf = !(kind == ExKind::Rssi && st.resting == Some(c));
        let receiving = match &st.lock {
            Lock::Rx(r) if !scripted && deaf => Some(r.end),
            _ => None,
        };
        if let Some(end) = receiving {
            if st.alive && st.ex.is_none() && st.held.is_none() {
                let longest = time_on_air(MAX_FRAME as u8, LONG_PREAMBLE_SYMBOLS);
                st.held = Some((kind, c));
                st.held_gen = st.held_gen.wrapping_add(1);
                let g = st.held_gen;
                self.push(end.min(now + longest), Ev::Held(node, g));
                return;
            }
        }
        self.begin_excursion(node, kind, c, None, scripted);
    }

    fn begin_excursion(
        &mut self,
        node: u32,
        kind: ExKind,
        c: Channel,
        frame: Option<Frame>,
        scripted: bool,
    ) {
        let now = self.now;
        // Only a broken rule needs the name.
        let label = || self.label(node);
        let st = &self.nodes[node as usize];
        if !st.alive {
            return;
        }
        if st.held.is_some() && !scripted {
            panic!(
                "{}: core started {kind:?} while a held check is outstanding \
                 (docs/core-interface.md, \"Radio\": one excursion outstanding at a time)",
                label()
            );
        }
        if let Some(ex) = &st.ex {
            let who = if scripted { "scripted event" } else { "core" };
            panic!(
                "{}: {who} started {kind:?} on channel {} while a {}{:?} excursion is outstanding \
                 (docs/core-interface.md, \"Radio\": one excursion outstanding at a time)",
                label(),
                c.index(),
                if ex.scripted { "scripted " } else { "" },
                ex.kind
            );
        }
        if let Some(f) = &frame {
            assert!(
                f.preamble_symbols >= MIN_PREAMBLE_SYMBOLS,
                "{}: transmit with a {}-symbol preamble, below the {MIN_PREAMBLE_SYMBOLS}-symbol minimum \
                 (docs/core-interface.md, \"Radio\")",
                label(),
                f.preamble_symbols
            );
            assert!(
                f.len as usize <= MAX_FRAME,
                "{}: frame longer than MAX_FRAME",
                label()
            );
        }
        let off = st.resting != Some(c);
        let phases = match kind {
            ExKind::Lbt => self.radio.lbt_phases(),
            ExKind::Rssi => self.radio.rssi_phases(off),
            ExKind::Transmit => {
                let f = frame.as_ref().expect("transmit has a frame");
                self.radio
                    .tx_phases(off, time_on_air(f.len, f.preamble_symbols))
            }
        };
        let mut bounds = [now; 3];
        let mut t = now;
        for (b, p) in bounds.iter_mut().zip(phases) {
            t += p.0;
            *b = t;
        }
        let reasons = phases.map(|p| p.1);
        let mut ex = Excursion {
            kind,
            channel: c,
            bounds,
            reasons,
            scripted,
            cad_seen: false,
            rssi_dbm: None,
            deaf: !(kind == ExKind::Rssi && !off),
            slot: None,
        };
        if ex.deaf {
            let first_reason = ex.reason_at(now);
            self.abort_lock(node, first_reason);
        }
        self.hear(node, c.index());
        let st = &mut self.nodes[node as usize];
        st.ex_gen = st.ex_gen.wrapping_add(1);
        let g = st.ex_gen;
        match kind {
            ExKind::Lbt => {
                self.metrics.nodes[node as usize].cad += 1;
                // Signals already on the air that overlap the sampling window.
                let sens = self.sens_dbm + self.noise.at(node, c.index()).rise_db;
                ex.cad_seen = st.arrivals.iter().any(|a| {
                    debug_assert!(a.channel != c.index() || !a.dbm.is_nan());
                    a.lora && a.channel == c.index() && a.dbm >= sens && a.end > bounds[0]
                });
                // The reading is taken inside the sampling, once the
                // receiver has settled (`RadioParams::rssi_dwell_us`).
                let read = bounds[0] + Duration::from_micros(self.radio.rssi_dwell_us);
                self.push(read.min(bounds[1]), Ev::RssiRead(node, g));
            }
            ExKind::Rssi => {
                self.metrics.nodes[node as usize].rssi += 1;
                self.push(bounds[1], Ev::RssiRead(node, g));
            }
            ExKind::Transmit => {
                let f = frame.expect("transmit has a frame");
                let slot = self.alloc_slot(AirTx {
                    src: node,
                    key: 0,
                    gen: 0,
                    frame: f,
                    on_air: false,
                    start: bounds[0],
                    end: bounds[1],
                    extra: Vec::new(),
                    fade_tick: 0,
                });
                ex.slot = Some(slot);
                let sg = self.slot_gen[slot as usize];
                self.push(bounds[0], Ev::AirStart(slot, sg));
            }
        }
        self.nodes[node as usize].ex = Some(ex);
        self.push(bounds[2], Ev::ExcursionEnd(node, g));
    }

    fn alloc_slot(&mut self, mut tx: AirTx) -> u32 {
        let slot = match self.free_slots.pop() {
            Some(s) => s,
            None => {
                self.txs.push(None);
                self.slot_gen.push(0);
                (self.txs.len() - 1) as u32
            }
        };
        self.slot_gen[slot as usize] = self.slot_gen[slot as usize].wrapping_add(1);
        tx.gen = self.slot_gen[slot as usize];
        tx.key = self.next_key;
        self.next_key += 1;
        self.txs[slot as usize] = Some(tx);
        slot
    }

    pub(crate) fn free_slot(&mut self, slot: u32) {
        self.txs[slot as usize] = None;
        self.slot_gen[slot as usize] = self.slot_gen[slot as usize].wrapping_add(1);
        self.free_slots.push(slot);
    }

    pub(crate) fn slot_valid(&self, slot: u32, g: u32) -> bool {
        self.slot_gen.get(slot as usize) == Some(&g) && self.txs[slot as usize].is_some()
    }

    fn rssi_read(&mut self, node: u32, g: u32) {
        let st = &self.nodes[node as usize];
        if !st.alive || st.ex_gen != g {
            return;
        }
        let ex = st.ex.as_ref().expect("RSSI read during an excursion");
        let c = ex.channel.index();
        let mw = self.noise.at(node, c).mw + self.in_channel_mw(node, c, None);
        let dbm = match st.loud {
            Some((l, level)) if ex.kind == ExKind::Rssi && l == ex.channel => level,
            _ => phy::dbm(mw).round() as i16,
        };
        self.nodes[node as usize]
            .ex
            .as_mut()
            .expect("checked")
            .rssi_dbm = Some(dbm);
    }

    fn excursion_end(&mut self, node: u32, g: u32) {
        let st = &mut self.nodes[node as usize];
        if !st.alive || st.ex_gen != g {
            return;
        }
        let ex = st.ex.take().expect("excursion end without excursion");
        // Back on the resting channel; the radio restarts its preamble search.
        if ex.deaf {
            st.lock = Lock::Idle;
        }
        let c = ex.channel;
        let result = match ex.kind {
            ExKind::Lbt => {
                // A miss of what is there, or a preamble seen where none
                // is, each with its own chance.
                let luck = stream_seed(self.seed, Purpose::CadMiss, u64::from(node));
                let (p, wrong) = if ex.cad_seen {
                    (self.radio.cad_miss_probability, 0)
                } else {
                    (self.radio.cad_false_busy_probability, 1)
                };
                let flipped = p > 0.0 && uniform_at(luck, st.checks, wrong) < p;
                st.checks += 1;
                Event::LbtDone {
                    channel: c,
                    busy: ex.cad_seen != flipped,
                    dbm: ex.rssi_dbm.expect("RSSI read before end"),
                }
            }
            ExKind::Rssi => Event::RssiSample {
                channel: c,
                dbm: ex.rssi_dbm.expect("RSSI read before end"),
            },
            ExKind::Transmit => Event::TxDone,
        };
        if ex.scripted {
            self.script.completed(node, self.now, result);
        } else {
            self.deliver(node, result);
        }
    }

    // ---- Application ---------------------------------------------------

    /// Keep, per minute and message, the airtime of its frames by
    /// [`FrameKind`] (`bark-sim --message-minutes FILE`).
    pub fn message_minutes_on(&mut self) {
        self.msg_minutes = Some(HashMap::new());
    }

    /// `minute,tag,origin_data_us,data_us,ack_us,refused_us,seen_us`,
    /// sorted: DATA from the message's origin, DATA from any other node,
    /// ACKs that take it, ACKs that refuse it and ACKs that have seen it.
    pub fn message_minutes_csv(&self) -> Option<String> {
        let mm = self.msg_minutes.as_ref()?;
        let mut rows: Vec<_> = mm.iter().collect();
        rows.sort_unstable_by_key(|(k, _)| **k);
        let mut s = String::from("minute,tag,origin_data_us,data_us,ack_us,refused_us,seen_us\n");
        for ((m, t), a) in rows {
            s.push_str(&format!(
                "{m},{t},{},{},{},{},{}\n",
                a[0], a[1], a[2], a[3], a[4]
            ));
        }
        Some(s)
    }

    /// Whether relay `r`'s neighbour table holds `id`, and how many entries
    /// it has.
    pub(crate) fn table_holds(&self, r: u32, id: NodeId) -> (bool, usize) {
        let t = self.relays[r as usize].neighbours();
        t.fold((false, 0), |(held, n), e| (held || e.id == id, n + 1))
    }

    /// Links between relays as `a,b,dbm`: the base receive power at `b`
    /// when `a` transmits at the configured power, before fading.
    pub fn relay_links_csv(&self) -> String {
        let mut s = String::from("a,b,dbm\n");
        for a in 0..self.n_relays {
            for l in self.links.row(a) {
                if l.rx < self.n_relays {
                    s.push_str(&format!("{},{},{:.2}\n", a, l.rx, l.base_dbm));
                }
            }
        }
        s
    }

    /// The per-message table as CSV.
    pub fn messages_csv(&self) -> String {
        let mut s = String::from(
            "tag,src,dst,t_s,fate,drop_node,drop_reason,reachable,latency_s,frames,airtime_s,hops,distance_m,taken_s,dropped_s,dst_walking,src_relay,dst_relay,to_twin,src_moving,dst_anchor,src_x,dst_x,entered_s,holder_beats,holder_tries,queued_s,holder_knew,holder_anchor,holder_long,holder_dbm,best_dbm,dst_sleepy,dst_carried",
        );
        for n in BeatFate::NAMES {
            s.push_str(",b_");
            s.push_str(n);
        }
        s.push_str(",b_elsewhere,offers,next_hops,flaps,holder,holder_anchor_end,dst_sleepy_end,dst_switch_s,dst_switches,holder_links_anchor_end,src_sleepy,dst_hops,dst_wrong,address_age_s,stale,to_home,fetched_s\n");
        for r in self.message_rows() {
            let (fate, node, reason) = match r.fate {
                Fate::Delivered => ("delivered", String::new(), String::new()),
                Fate::InFlight => ("in_flight", String::new(), String::new()),
                Fate::Unaccounted => ("unaccounted", String::new(), String::new()),
                Fate::Dropped { node, reason } => {
                    ("dropped", node.to_string(), format!("{reason:?}"))
                }
                Fate::GivenBack { node, why } => {
                    ("given_back", node.to_string(), format!("{why:?}"))
                }
                Fate::Died { node } => ("died", node.to_string(), String::new()),
            };
            let latency = r.latency_s.map(|l| format!("{l:.6}")).unwrap_or_default();
            let taken = r.taken_s.map(|l| format!("{l:.6}")).unwrap_or_default();
            let dropped = r.dropped_s.map(|l| format!("{l:.6}")).unwrap_or_default();
            let entered = r.entered_s.map(|l| format!("{l:.6}")).unwrap_or_default();
            let relay = |r: Option<u32>| r.map(|r| r.to_string()).unwrap_or_default();
            s.push_str(&format!(
                "{},{},{},{:.6},{fate},{node},{reason},{},{latency},{},{:.6},{},{:.1},{taken},{dropped},{},{},{},{},{},{},{:.0},{:.0},{entered},{},{}\n",
                r.tag,
                r.src,
                r.dst,
                r.t_s,
                r.reachable,
                r.frames,
                r.airtime_s,
                r.hops,
                r.distance_m,
                r.dst_walking,
                relay(r.src_relay),
                relay(r.dst_relay),
                r.to_twin,
                r.src_moving,
                relay(r.dst_anchor),
                self.xy(r.src).x,
                self.xy(r.dst).x,
                r.holder_beats,
                r.holder_tries
            ));
            s.pop();
            let w = &r.watch;
            let queued = w
                .queued_at
                .map(|q| format!("{:.6}", q.as_micros() as f64 / 1e6 - r.t_s))
                .unwrap_or_default();
            s.push_str(&format!(
                ",{queued},{},{},{}",
                w.known, w.anchored, w.long_tries
            ));
            let dbm = |d: Option<f32>| d.map(|d| format!("{d:.1}")).unwrap_or_default();
            s.push_str(&format!(",{},{}", dbm(w.holder_dbm), dbm(w.best_dbm)));
            s.push_str(&format!(",{},{}", r.dst_sleepy, r.dst_carried));
            for b in w.beats {
                s.push_str(&format!(",{b}"));
            }
            let (offers, hops, flaps) = self.offers_of(r.tag);
            let (dst_hops, dst_wrong) =
                r.at_dst.map_or((String::new(), String::new()), |(h, w)| {
                    (h.to_string(), w.to_string())
                });
            s.push_str(&format!(
                ",{},{offers},{hops},{flaps},{},{},{},{},{},{},{},{dst_hops},{dst_wrong}",
                w.elsewhere,
                relay(r.holder),
                r.holder_anchor_end,
                r.dst_sleepy_end,
                r.dst_switch_s
                    .map(|t| format!("{t:.1}"))
                    .unwrap_or_default(),
                r.dst_switches,
                r.holder_links_anchor_end,
                r.src_sleepy
            ));
            let o = &self.texts.records[r.tag as usize];
            let s_of = |d: Duration| format!("{:.1}", d.as_micros() as f64 / 1e6);
            s.push_str(&format!(
                ",{},{},{},{}\n",
                o.address_age.map(s_of).unwrap_or_default(),
                o.stale,
                o.to_home,
                o.fetched_at.map(|f| s_of(f.since(o.t))).unwrap_or_default()
            ));
        }
        s
    }

    /// Position on the local grid.
    pub fn xy(&self, node: u32) -> Xy {
        self.xy[node as usize]
    }

    /// Where a node's antenna is.
    pub fn site(&self, node: u32) -> Site {
        self.sites[node as usize]
    }

    /// A sleepy node's anchor now, as a node index.
    pub fn attached_relay(&self, leaf: u32) -> Option<u32> {
        let a = self.relays[leaf as usize].anchor()?;
        let relay = self.relay_index.get(&key(a.id)).copied();
        relay.or_else(|| self.switcher_by_id(a.id))
    }

    /// Leaf `node` is attached to `relay` after an event: keep its address
    /// and count a change of relay.
    fn attached(&mut self, node: u32, relay: Option<Position>) {
        let Some(p) = relay else { return };
        let last = self.traffic.address[node as usize];
        if last != Some(p) {
            if let Some(old) = last {
                self.metrics.nodes[node as usize].relay_changes += 1;
                let w = &mut self.anchor_switch[node as usize];
                *w = (Some(self.now), w.1 + 1);
                if self.now >= self.settle {
                    let cause = self.anchor_cause(node, old);
                    let s = &mut self.metrics.sleep;
                    s.anchor_changes += 1;
                    s.anchor_changes_by[cause] += 1;
                }
            } else {
                self.first_anchor[node as usize] = Some(self.now);
            }
            self.traffic.address[node as usize] = Some(p);
        }
    }

    /// Why sleepy node `node` leaves the anchor at `old` now, as an index
    /// of [`crate::metrics::ANCHOR_CAUSES`]: the first that applies of no
    /// place, walking, a walker at a stop, the old anchor no longer a
    /// relay that is on and not carried, within a boot listen of the first
    /// anchor, within two boot listens and a delivery TTL of coming back
    /// into reach, within a boot listen of a listen for the anchor, else a switch
    /// to a better margin.
    fn anchor_cause(&self, node: u32, old: Position) -> usize {
        let i = node as usize;
        let listen = self.relays[i].config().numbers.boot_listen;
        let ttl = self.relays[i].config().numbers.delivery_ttl;
        let within = |t: Option<Instant>, d: Duration| t.is_some_and(|t| self.now.since(t) <= d);
        let walker = self.walks.as_ref().and_then(|w| w.walker(node));
        let gone = (0..self.n_relays)
            .find(|&r| self.relays[r as usize].config().node.position == old)
            .is_some_and(|r| {
                let c = &self.relays[r as usize];
                !self.nodes[r as usize].alive || c.sleepy() || c.carried()
            });
        let second = Duration::from_secs(1);
        if !self.relays[i].placed() {
            0
        } else if walker.is_some_and(|k| k.walking) {
            1
        } else if walker.is_some() {
            2
        } else if gone {
            3
        } else if within(self.first_anchor[i], listen + second) {
            4
        } else if within(self.back_since[i], listen.mul(2) + ttl) {
            5
        } else if within(self.anchor_listen_at[i], listen + second) {
            6
        } else {
            7
        }
    }

    /// When a node was switched on, if it has been.
    pub fn switched_on(&self, node: u32) -> Option<Instant> {
        let i = node as usize;
        (!self.pending_boot[i] && self.nodes[i].alive).then_some(self.boot_at[i])
    }

    /// Where a node is now.
    pub fn place(&self, node: u32) -> Xy {
        match self.walks.as_ref().and_then(|w| w.walker(node)) {
            Some(k) => k.at(self.now),
            None => self.xy[node as usize],
        }
    }

    /// A node's ID.
    pub fn node_id(&self, node: u32) -> NodeId {
        self.ids[node as usize]
    }

    // ---- People and their contacts (`contacts.rs`) ----------------------

    /// Whether `node` is a person's.
    pub(crate) fn is_person(&self, node: u32) -> bool {
        self.person_of[node as usize] != u32::MAX
    }

    /// The person whose node `node` is, if any.
    pub(crate) fn person(&self, node: u32) -> Option<u32> {
        Some(self.person_of[node as usize]).filter(|&p| p != u32::MAX)
    }

    // ---- Switching nodes off and on -------------------------------------

    /// Power a node off: its excursion, transmission, reception
    /// and timers end now.
    pub fn remove(&mut self, node: u32) {
        self.died_holding(node);
        self.power_off(node, "removed");
    }

    /// Power on a node that has been off since the start: it boots.
    pub fn start(&mut self, node: u32, kind: BootKind) {
        if self.nodes[node as usize].alive {
            return;
        }
        self.nodes[node as usize].alive = true;
        self.boot_at[node as usize] = self.now;
        if let Some(mean_up) = self.availability.map(|a| a.0) {
            if node >= self.n_relays {
                let li = (node - self.n_relays) as usize;
                let first = secs(self.avail_rng[li].exponential(mean_up));
                self.push(self.now + first, Ev::Availability(node));
            }
        }
        self.power_on(node);
        // An image given to it while it was off is in its flash.
        if let Some(image) = self.update.as_ref().and_then(|u| u.held(node)) {
            self.deliver(node, Event::UpdateStore(UpdateStore::Holds(image)));
        }
        self.watch_boot(node, kind, true);
    }

    /// Watch the boot of `node` (`boots.rs`). A scripted boot's application
    /// offers a text at once if `text` ([`Sim::boot_text`]).
    fn watch_boot(&mut self, node: u32, kind: BootKind, text: bool) {
        let sleepy = self.relays[node as usize].sleepy();
        let in_range: Vec<u32> = if sleepy {
            Vec::new()
        } else {
            self.links
                .row(node)
                .iter()
                .filter(|l| l.base_dbm as f64 >= self.sens_of(l.rx))
                .map(|l| l.rx)
                .filter(|&b| {
                    b != node && self.nodes[b as usize].alive && !self.relays[b as usize].sleepy()
                })
                .collect()
        };
        let id = self.relays[node as usize].id();
        let k = self
            .boots
            .begin(node, id, kind, sleepy, self.now, &in_range);
        if kind != BootKind::Initial && text {
            self.boot_text(node, k);
        }
    }

    /// How often nodes asked their drivers to keep their state across a
    /// reboot (`Action::Store`), after the settle time, per node and day:
    /// of the nodes placed as relays and of those placed as sleepy nodes,
    /// the mean and the most; and the writes in the whole run.
    pub(crate) fn store_writes(&self) -> crate::summary::StoreWrites {
        let window = self.end().since(self.settle).as_micros() as f64 / 86_400e6;
        let per_day = |r: std::ops::Range<usize>| {
            let w: Vec<f64> = self.store_writes[r]
                .iter()
                .map(|w| w.settled as f64 / window.max(1e-9))
                .collect();
            let mean = w.iter().sum::<f64>() / w.len().max(1) as f64;
            (mean, w.iter().cloned().fold(0.0, f64::max))
        };
        let n = self.n_relays as usize;
        crate::summary::StoreWrites {
            relays_per_day: per_day(0..n),
            sleepy_per_day: per_day(n..self.node_count()),
            total: self.store_writes.iter().map(|w| w.all as u64).sum(),
        }
    }

    /// The boots so far, by kind and role (`boots.rs`).
    pub(crate) fn boot_rows(&self) -> Vec<crate::boots::BootRow> {
        self.boots.summary(|tag| {
            self.texts
                .records
                .get(tag as usize)
                .and_then(|o| o.delivered_at)
        })
    }

    /// Power-on is delivered as a wakeup (docs/core-interface.md, "Time"),
    /// and then the power the node has ("Application").
    pub(crate) fn power_on(&mut self, node: u32) {
        self.deliver(node, Event::Wakeup);
        let external = self.external(node);
        self.tell_power(node, external);
    }

    /// Tell `node`'s battery and its core its power.
    pub(crate) fn tell_power(&mut self, node: u32, external: bool) {
        let local = self.clocks[node as usize].local(self.now);
        self.batteries[node as usize].power(external, local);
        self.powered[node as usize] = true;
        self.deliver(node, Event::Platform(Platform::Power { external }));
        self.battery_kept(node);
    }

    /// `node` writes `record`, what it keeps across a reboot.
    fn keep(&mut self, node: u32, record: bark_node::store::Stored) {
        self.stored[node as usize] = Some(record);
        let w = &mut self.store_writes[node as usize];
        w.all += 1;
        w.settled += u32::from(self.now >= self.settle);
    }

    /// `node`'s battery may keep something new: written with the core's
    /// part, once the core has given one.
    pub(crate) fn battery_kept(&mut self, node: u32) {
        let battery = self.batteries[node as usize].kept();
        if let Some(r) = self.stored[node as usize].filter(|r| r.battery != battery) {
            self.keep(node, bark_node::store::Stored { battery, ..r });
        }
    }

    /// `node` boots: its battery as its flash keeps it.
    pub(crate) fn battery_boots(&mut self, node: u32) {
        let s = self.stored[node as usize];
        let kept = s.map(|s| s.battery).unwrap_or_default();
        self.batteries[node as usize] = Battery::at_boot(kept, self.levels, s.map(|s| s.core.role));
    }

    /// Whether `node` is on external power now (`power.rs`).
    fn external(&self, node: u32) -> bool {
        self.external[node as usize]
    }

    /// The `count` sleepy nodes of the first `n` that do not walk nearest
    /// to the node `near`, nearest first; `None` if there are fewer.
    fn nearest_still_sleepy(&self, near: u32, count: u32, n: u32) -> Option<Vec<u32>> {
        let at = self.xy[near as usize];
        let mut c: Vec<u32> = (self.n_relays..n)
            .filter(|&i| !self.walks.as_ref().is_some_and(|w| w.walks(i)))
            .collect();
        c.sort_by(|&a, &b| {
            let d = |i: u32| self.xy[i as usize].dist(at);
            d(a).total_cmp(&d(b)).then(a.cmp(&b))
        });
        c.truncate(count as usize);
        (c.len() == count as usize).then_some(c)
    }

    /// Power a node off and on again: it boots afresh with every table
    /// lost and its ID and position kept.
    pub fn restart(&mut self, node: u32) {
        self.reboot(node, BootKind::Restart, true);
    }

    /// As [`Sim::restart`], with the node's stored state erased: a fresh
    /// board in its place.
    pub fn wipe(&mut self, node: u32) {
        self.stored[node as usize] = None;
        self.reboot(node, BootKind::Wipe, true);
    }

    /// Power a node off and on again. Its new core draws from a new
    /// random stream, as a board's hardware generator would after a
    /// reboot.
    pub(crate) fn reboot(&mut self, node: u32, kind: BootKind, text: bool) {
        if !self.nodes[node as usize].alive {
            return;
        }
        self.died_holding(node);
        self.power_off(node, "restarted");
        self.boot_stored(node, kind, text);
    }

    /// `node`, off, boots from what it stored; its application offers a
    /// text at once if `text` (`watch_boot`).
    pub(crate) fn boot_stored(&mut self, node: u32, kind: BootKind, text: bool) {
        let st = &mut self.nodes[node as usize];
        st.off = false;
        st.alive = true;
        st.restarts += 1;
        let index = (st.restarts as u64) << 32 | node as u64;
        let seed = stream_seed(self.seed, Purpose::CoreSeed, index);
        let r = &mut self.relays[node as usize];
        // The flash survives: the core gets back what it kept. A scripted
        // restart is a person's, by the power or the reset button; a
        // reboot group's may be the node's own.
        let config = Config {
            node: NodeFacts {
                stored: self.stored[node as usize].map(|s| s.core),
                own_reboot: kind == BootKind::Own,
                ..r.config().node
            },
            ..*r.config()
        };
        *r = Relay::new(config, seed);
        self.battery_boots(node);
        self.power_on(node);
        // The flash keeps the image and the gather, as it keeps the stored
        // state, unless wiped.
        let told = self
            .update
            .as_mut()
            .map(|u| u.rebooted(node, kind == BootKind::Wipe, self.now))
            .unwrap_or_default();
        for c in told {
            self.deliver(node, Event::UpdateStore(c));
        }
        self.watch_boot(node, kind, text);
    }

    pub(crate) fn power_off(&mut self, node: u32, why: &str) {
        if !self.nodes[node as usize].alive {
            return;
        }
        if let Some(t) = &mut self.tracer {
            t.note(self.now, node, why);
        }
        self.abort_lock(node, Deaf::Absent);
        self.clear_arrivals(node);
        self.wake(node);
        let st = &mut self.nodes[node as usize];
        st.alive = false;
        st.loud = None;
        st.resting = None;
        st.wake_at = None;
        self.wakeups.set(node, None);
        self.sleepy_clock(node);
        self.gps_account(node);
        let st = &mut self.nodes[node as usize];
        st.ex_gen = st.ex_gen.wrapping_add(1);
        st.held = None;
        st.held_gen = st.held_gen.wrapping_add(1);
        if let Some(ex) = st.ex.take() {
            if let Some(slot) = ex.slot {
                let tx = self.txs[slot as usize]
                    .as_ref()
                    .expect("slot of live excursion");
                if tx.on_air {
                    let g = tx.gen;
                    self.air_end(slot, g, true);
                } else {
                    self.free_slot(slot);
                }
            }
        }
    }

    // ---- Interferers and availability -------------------------------------

    fn interferer_toggle(&mut self, k: u32, g: u32) {
        let now = self.now;
        let i = &mut self.interferers[k as usize];
        if i.gen != g {
            return;
        }
        i.gen = i.gen.wrapping_add(1);
        let g = i.gen;
        if i.on {
            i.on = false;
            let key = i.key;
            let off = secs(i.rng.exponential(i.mean_off_s));
            let reach = std::mem::take(&mut i.reach);
            let moving = std::mem::take(&mut i.moving);
            for &(n, _) in reach.iter().chain(&moving) {
                self.remove_arrival(n, key);
            }
            self.interferers[k as usize].reach = reach;
            self.push(now + off, Ev::Interferer(k, g));
        } else {
            i.on = true;
            i.key = (1u64 << 63) | self.next_key;
            self.next_key += 1;
            let always = i.mean_off_s <= 0.0;
            i.end = if always {
                Instant::from_micros(u64::MAX)
            } else {
                now + secs(i.rng.exponential(i.mean_on_s))
            };
            let (key, end, ch, lora) = (i.key, i.end, i.channel, i.lora);
            let reach = std::mem::take(&mut i.reach);
            for &(n, dbm) in &reach {
                let dbm = dbm as f64;
                self.arrive(
                    n,
                    Arrival {
                        key,
                        channel: ch,
                        dbm,
                        mw: phy::mw(dbm),
                        end,
                        lora,
                        frame: false,
                        link: u32::MAX,
                    },
                    None,
                );
            }
            self.interferers[k as usize].reach = reach;
            if !always {
                self.push(end, Ev::Interferer(k, g));
            }
            if self.walks.is_some() {
                self.interferer_reaches_walkers(k);
                self.push(now + crate::walk::REGRID, Ev::InterfererMoves(k, g));
            }
        }
    }

    /// Interferer `k`, which is on, reaches the walkers where they are
    /// now. Looked at again as often as the walkers' grids are built, a
    /// walk of 14 m, which moves the path loss of a walker 300 m away by
    /// under a decibel; a stop that begins or ends between two looks
    /// keeps its wall or its lack of one until the next.
    fn interferer_reaches_walkers(&mut self, k: u32) {
        let i = &self.interferers[k as usize];
        let (key, end, ch, lora) = (i.key, i.end, i.channel, i.lora);
        let floor = self.radio.cutoff_dbm();
        let now = self.now;
        let new = self
            .walks
            .as_ref()
            .expect("walkers")
            .reached_from(i.at, i.power_dbm, floor, now);
        let old = std::mem::replace(&mut self.interferers[k as usize].moving, new.clone());
        for (n, _) in old {
            self.remove_arrival(n, key);
        }
        for (n, dbm) in new {
            let dbm = dbm as f64;
            self.arrive(
                n,
                Arrival {
                    key,
                    channel: ch,
                    dbm,
                    mw: phy::mw(dbm),
                    end,
                    lora,
                    frame: false,
                    link: u32::MAX,
                },
                None,
            );
        }
    }

    fn availability_toggle(&mut self, n: u32) {
        let (mean_up, mean_dark) = self.availability.expect("availability configured");
        let li = (n - self.n_relays) as usize;
        // A node in its swap goes on: it comes back as it would be.
        let swapping = self.install.as_ref().is_some_and(|m| m.swapping(n));
        if !self.nodes[n as usize].alive && !swapping {
            return;
        }
        let dark = !self.nodes[n as usize].avail_dark;
        self.nodes[n as usize].avail_dark = dark;
        let next = if dark {
            self.avail_rng[li].exponential(mean_dark)
        } else {
            self.avail_rng[li].exponential(mean_up)
        };
        self.set_presence(n);
        self.push(self.now + secs(next), Ev::Availability(n));
    }

    /// `n` is in reach unless its availability process or a group has it
    /// dark: bring its radio in or out of reach to match. Dark by a group
    /// alone that stays together, it reaches that group's members.
    pub(crate) fn set_presence(&mut self, n: u32) {
        let st = &self.nodes[n as usize];
        // A node on USB does not go dark (`power.rs`).
        let dark = st.avail_dark && !self.external[n as usize];
        let present = !dark && st.group_dark == 0;
        let with = st.group_together.filter(|_| !dark && st.group_dark == 1);
        if (present, with) == (st.present, st.with) || !st.alive {
            return;
        }
        if let Some(t) = &mut self.tracer {
            t.note(self.now, n, if present { "back" } else { "dark" });
        }
        self.nodes[n as usize].with = with;
        let back = (n >= self.n_relays)
            .then(|| self.back_at.get_mut((n - self.n_relays) as usize))
            .flatten();
        if present {
            // Back in reach. Signals already on the air are not added: the
            // error is at most one packet's worth of interference.
            if let Some(b) = back {
                *b = Some(self.now);
            }
            self.back_since[n as usize] = Some(self.now);
            self.nodes[n as usize].present = true;
            self.metrics.returns.returned += 1;
            self.checks_presence(n, true);
        } else {
            // Going dark: out of reach of everything now on the air.
            if let Some(b) = back {
                *b = None;
            }
            self.abort_lock(n, Deaf::Absent);
            self.clear_arrivals(n);
            self.nodes[n as usize].present = false;
            self.checks_presence(n, false);
        }
    }

    // ---- Helpers for the reception model --------------------------------

    /// Abort a reception in progress at `node`, recording why.
    pub(crate) fn abort_lock(&mut self, node: u32, why: Deaf) {
        self.settle(node);
        let st = &mut self.nodes[node as usize];
        if let Lock::Rx(r) = st.lock {
            st.lock = Lock::Idle;
            if r.neighbour.is_some() {
                self.metrics.neighbour.broken += 1;
            } else {
                self.metrics.outcome(node, r.channel, Outcome::Deaf(why));
                self.note_beat_loss(r.key, node, Outcome::Deaf(why));
            }
        }
        self.nodes[node as usize].lock = Lock::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::block;

    /// A node whose core asks to be woken at the instant it was just
    /// woken at stops the run, named, rather than holding time still for
    /// ever.
    #[test]
    #[should_panic(expected = "node relay 0 (A) woken 1000 times at 1 s without time passing")]
    fn a_node_woken_again_and_again_at_one_instant_stops_the_run() {
        let sc =
            Scenario::new("stuck", 1, 10.0).point("A", crate::scenario::RoleSpec::Relay, 0.0, 0.0);
        let mut sim = Sim::new(&sc).unwrap();
        sim.run_until(Instant::from_micros(1_000_000));
        sim.stuck_at_now = Some(0);
        sim.deliver(0, Event::Wakeup);
        sim.run_until(Instant::from_micros(2_000_000));
    }

    /// A dark group is the sleepy nodes nearest its node; they go out of
    /// reach together for the spell and come back, whatever their own
    /// availability says.
    #[test]
    fn a_dark_group_goes_dark_together() {
        let mut sc = block(4, 400.0);
        sc.availability = Some(crate::scenario::Availability {
            mean_available_s: 100.0,
            mean_dark_s: 50.0,
        });
        sc.dark_groups.push(crate::scenario::DarkGroup {
            near: "relay:0".into(),
            count: 20,
            at_s: 100.0,
            for_s: 200.0,
            together: false,
        });
        let mut sim = Sim::new(&sc).unwrap();
        let g = sim.metrics.research.groups[0].clone();
        let at = sim.xy(0);
        let far = g
            .members
            .iter()
            .map(|&i| sim.xy(i).dist(at))
            .fold(0.0, f64::max);
        let nearer = (sim.n_relays..sim.node_count() as u32)
            .filter(|i| !g.members.contains(i))
            .filter(|&i| sim.xy(i).dist(at) < far)
            .count();
        assert_eq!((g.members.len(), nearer), (20, 0));
        sim.run_until(Instant::ZERO + secs(150.0));
        assert!(g.members.iter().all(|&i| !sim.nodes[i as usize].present));
        sim.run_until(Instant::ZERO + secs(350.0));
        for &i in &g.members {
            let st = &sim.nodes[i as usize];
            assert_eq!(st.present, !st.avail_dark, "node {i}");
        }
    }

    /// A relay whose GPS jumps beyond the hearing radius is handed the fix
    /// unchecked, and with the checks the jump is refused as far from every
    /// neighbour; a drift inside the radius passes. The fault begins once
    /// the relays know each other: a node that knows no relay takes every
    /// fix.
    #[test]
    fn checks_refuse_a_far_jump_and_pass_a_drift() {
        use crate::scenario::{FaultKind, GpsFault};
        let fault = |kind, checks| {
            let mut sc = block(5, 600.0);
            sc.gps.checks = checks;
            sc.gps.faults.push(GpsFault {
                kind,
                sleepy: false,
                count: 1,
                at_s: 400.0,
                distance_m: 5000.0,
                // Carried within the run: past the carried radius,
                // 250 m, in 83 s, and 72 s on.
                speed_m_s: 3.0,
            });
            let mut sim = Sim::new(&sc).unwrap();
            sim.run();
            let n = sim.metrics.research.gps_nodes[0][0];
            let moved = sim.relay(n).config().node.position != sim.positions[n as usize];
            (sim.metrics.research.fixes[0], moved)
        };
        let (f, moved) = fault(FaultKind::Jump, false);
        assert!(f[0] > 150 && f[1] == 0 && moved, "{f:?}");
        let (f, moved) = fault(FaultKind::Jump, true);
        assert!(f[0] == 0 && f[1] > 150 && !moved, "{f:?}");
        let (f, moved) = fault(FaultKind::Drift, true);
        assert!(f[0] > 150 && f[1] == 0 && moved, "{f:?}");
    }

    /// With an error on every relay's fixes, a relay whose fixes stray far
    /// from where it stands for long enough turns carried, and with a
    /// small error none does; with no fixes asked for, nothing of it is in
    /// the summary.
    #[test]
    fn relays_with_a_large_gps_error_turn_carried() {
        let run = |error_m: f64, every_s: f64| {
            let mut sc = block(7, 900.0);
            sc.gps.checks = true;
            sc.gps.relays_every_s = every_s;
            sc.gps.error_m = error_m;
            sc.gps.error_correlation_s = 300.0;
            let mut sim = Sim::new(&sc).unwrap();
            sim.run();
            sim.summary().research.carried
        };
        let c = run(200.0, 1.0).expect("far fixes");
        assert!(!c.far_fixes.is_empty() && !c.carried.is_empty(), "{c:?}");
        assert!(c
            .carried
            .iter()
            .all(|&(_, _, walks, run, _)| !walks && run >= 72.0));
        assert!(run(1.0, 1.0).is_none());
        assert!(run(0.0, 0.0).is_none());
    }

    /// A relay's GPS runs all the time: its time as a relay is counted, on
    /// USB, all of it at the receiver's current.
    #[test]
    fn a_relay_s_gps_runs_all_the_time() {
        let sc = block(7, 900.0);
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let g = sim.summary().relay_gps.expect("relays");
        let hours = sim.relays() as f64 * (sc.duration_s - sc.settle_s) / 3600.0;
        assert!((g.hours[0] - hours).abs() < 1e-6 * hours, "{g:?}");
        assert_eq!(g.hours[1], 0.0);
        assert!((g.gps_ma[0] - 29.0).abs() < 1e-9, "{g:?}");
        assert!(g.radio_ma > 5.8 && g.radio_ma < 7.0, "{g:?}");
    }

    /// A relay runs its GPS for an hour after power is lost and then rests
    /// it (node.md "A relay's GPS"): its GPS on battery draws far less
    /// than the receiver's current, and more than its standby.
    #[test]
    fn a_relay_s_gps_rests_after_its_hour_on_battery() {
        let mut sc = block(7, 1800.0);
        sc.battery.on = true;
        sc.battery.capacity_mah = 850.0;
        sc.battery.cell = [1.0, 1.0];
        sc.battery.charge_on_usb = [1.0, 1.0];
        sc.battery.charge_on_battery = [1.0, 1.0];
        sc.battery.read_s = 60.0;
        // After the relays' first rotation, in which a report of the
        // power sets their role at once.
        sc.battery.outages = vec![[300.0, 1800.0]];
        sc.protocol.gps_after_power_ms = Some(300_000);
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let g = sim.summary().relay_gps.expect("relays");
        assert!(g.hours[1] > 0.0, "{g:?}");
        // Its hour is 300 s here, of the 1500 s on battery.
        let bound = bark_proto::gps::GPS_CURRENT_UA as f64 / 1e3 * 300.0 / 1500.0;
        assert!(g.gps_ma[1] < 1.2 * bound, "{g:?}");
        assert!(g.gps_ma[1] > bark_proto::gps::GPS_STANDBY_UA as f64 / 1e3);
    }

    /// An interferer reaches walkers where they are: one that walks out of
    /// its reach no longer hears it.
    #[test]
    fn interferers_reach_walkers_where_they_are() {
        let mut sc = block(6, 4000.0);
        sc.movement.fraction = 1.0;
        sc.movement.stop_s = 300.0;
        sc.interferers.push(crate::scenario::InterfererSpec {
            x: 500.0,
            y: 500.0,
            channel: 6,
            power_dbm: 10.0,
            lora: false,
            mean_on_s: 1.0,
            mean_off_s: 0.0,
            from_s: 0.0,
        });
        let mut sim = Sim::new(&sc).unwrap();
        let mut changed = 0;
        let mut last: Option<Vec<u32>> = None;
        for t in 1..40 {
            sim.run_until(Instant::ZERO + secs(t as f64 * 100.0));
            let i = &sim.interferers[0];
            assert!(i.reach.iter().all(|&(n, _)| n < sim.n_relays));
            let now: Vec<u32> = i.moving.iter().map(|m| m.0).collect();
            for &(n, dbm) in &i.moving {
                let w = sim.walks.as_ref().unwrap().walker(n).unwrap();
                let mut want = 10.0 - sc.links.path_loss_db(w.at(sim.now).dist(i.at));
                if !w.walking {
                    want -= sc.links.indoor_loss_db;
                }
                // Looked at again within the walkers' regrid interval.
                assert!((dbm as f64 - want).abs() < 3.0, "{dbm} against {want}");
            }
            if last.as_ref().is_some_and(|l| *l != now) {
                changed += 1;
            }
            last = Some(now);
        }
        assert!(changed > 10, "{changed} changes in the walkers reached");
    }

    /// The sleepy radio is counted over the time a node is on and sleepy:
    /// a sleepy node's whole settled time, a relay's none.
    #[test]
    fn sleepy_time_is_counted_while_sleepy_and_on() {
        let mut sc = block(4, 900.0);
        sc.settle_s = 300.0;
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let settled = secs(600.0).as_micros();
        for i in 0..sim.node_count() {
            let m = &sim.metrics.nodes[i];
            match (i as u32) < sim.n_relays {
                true => assert_eq!(m.sleepy_us, 0, "relay {i}"),
                false => assert_eq!(m.sleepy_us, settled, "sleepy node {i}"),
            }
        }
    }

    /// A share of the sleepy nodes indoors boots with no place; a walker
    /// takes its place from its first fix under the sky, and a node that
    /// stays indoors keeps none.
    #[test]
    fn nodes_with_no_place_take_one_from_a_fix() {
        let mut sc = block(4, 3600.0);
        sc.places.none = 0.5;
        sc.movement.fraction = 0.5;
        sc.movement.stop_s = 300.0;
        let mut sim = Sim::new(&sc).unwrap();
        let leaves = sim.node_count() as u32 - sim.n_relays;
        let unplaced = sim.unplaced.clone();
        let share = unplaced.len() as f64 / leaves as f64;
        assert!((share - 0.5).abs() < 0.1, "{share}");
        assert!(unplaced.iter().all(|&i| !sim.relay(i).placed()));
        sim.run();
        let walks = |i: u32| sim.walks.as_ref().unwrap().walks(i);
        let placed = |i: u32| sim.relay(i).placed();
        assert!(unplaced.iter().any(|&i| walks(i) && placed(i)));
        assert!(unplaced.iter().all(|&i| walks(i) || !placed(i)));
        assert!(sim.summary().table().contains("with no place at boot"));
    }

    /// A sleepy node with an anchor receives duty-cycled between its
    /// windows (spec "Sleepy nodes", "Delivery"); one with no place takes
    /// an anchor, though it cannot beat, and sleeps too. From the review
    /// of 2026-12-08.
    #[test]
    fn review_unplaced_sleepy_node_with_an_anchor_sleeps() {
        let mut sc = block(4, 1800.0);
        sc.settle_s = 600.0;
        sc.places.none = 1.0;
        let mut sim = Sim::new(&sc).unwrap();
        sim.run();
        let unplaced = sim.unplaced.clone();
        assert!(!unplaced.is_empty());
        let anchored: Vec<u32> = unplaced
            .iter()
            .copied()
            .filter(|&i| sim.relay(i).anchor().is_some())
            .collect();
        assert!(!anchored.is_empty(), "no unplaced node took an anchor");
        let asleep = anchored
            .iter()
            .filter(|&&i| sim.metrics.nodes[i as usize].sniff_us > 0)
            .count();
        assert!(
            asleep * 2 > anchored.len(),
            "{asleep} of {} unplaced anchored nodes ever received duty-cycled",
            anchored.len()
        );
    }
}
