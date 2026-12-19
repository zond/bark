//! The node and its loop: one event applied, the deadlines fired, the
//! radio's jobs scheduled. Every node is a `Node`, sleepy or not by its
//! power (spec "Nodes", "Sleepy nodes").
//!
//! The parts live in `relay/`: `boot.rs` (spec "Home channel selection"),
//! `sweep.rs` (spec "Busy estimate", "Channel moves"), `heartbeat.rs`
//! (spec "Heartbeat"), `anchor.rs` (spec "Sleepy nodes"), `forward.rs`
//! (spec "Forwarding"), `delivery.rs`, `power.rs`, `battery.rs`,
//! `motion.rs`, `gps.rs`, `radio.rs`, `status.rs` (spec "Neighbour status"),
//! `update.rs`, `reboot.rs`, `remember.rs` and `back.rs` (spec "Updates over
//! the mesh").
//!
//! Each use of the radio is a job, one excursion at a time (`mac::Excursion`,
//! `docs/core-interface.md`, "Radio", rule 1). When the radio is free the
//! first ready job in `JOBS` starts. While a hand-over waits for its ACK only
//! an owed reply uses the radio: the others could take the node off its home
//! channel, where the ACK arrives. While a burst's heartbeats go only a reply
//! and the heartbeat use the radio, so that between their checks the node
//! listens on its home channel; and until the burst has run no hand-over,
//! run of pieces or ask begins, whose frames would keep it from the answers
//! there (spec "Heartbeat").

mod anchor;
mod back;
mod battery;
mod boot;
mod delivery;
mod forward;
mod gps;
mod heartbeat;
mod motion;
mod notice;
mod power;
mod radio;
mod reboot;
mod remember;
mod status;
mod sweep;
mod update;

use anchor::Anchored;
pub use anchor::CLOCK_DRIFT_PPM;
use back::Back;
pub use back::{Away, KeptSlot, SLOTS_ALLOWANCE};
use boot::random_channel;
use radio::Radio;
pub use reboot::{Held, HeldAt};
pub use remember::{remembered_within, Kept};
use update::Spread;

use battery::Battery;
use forward::{Forwarding, OwnMessage};
pub use power::Forced;

use crate::event::{Action, AppCommand, AppEvent, Event, Platform, Reboot, UpdateStore};
use crate::geo::LocalPlane;
use crate::ids::{MsgId, NodeId};
use crate::node::{Config, Core, Rng};
use crate::position::{Position, ShortName};
use crate::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS};
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::store::{Role, Stored, STILL_KEPT_H};
use crate::tables::busy::BusyEstimator;
use crate::tables::delivered::Delivered;
use crate::tables::delivery::{DeliveryQueue, Inbox, DELIVERY_QUEUE};
use crate::tables::heard::{Heard, HEARD};
use crate::tables::neighbours::{Hearer, Neighbour, NeighbourParams, Neighbours};
use crate::tables::records::Records;
use crate::tables::send_queue::{Kind, SendQueue, State};
use crate::time::{earlier, Duration, Instant, Mark};
use crate::wire::Packet;

/// A sleepy node's anchor as it may be read outside the core: its ID, and
/// its position only where the node knows it (spec "Beats").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorView {
    /// The anchor's ID.
    pub id: NodeId,
    /// Its position, if the node knows it.
    pub position: Option<Position>,
}
use motion::Motion;

/// A use of the radio: what owns the outstanding excursion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Sweep,
    Heartbeat,
    HandOver,
    Reply,
    Update,
    Status,
}

/// The jobs in the order the scheduler serves them: an owed reply is
/// worth nothing once its sender stops waiting; the heartbeat keeps its
/// slot; a status, which a person waits for, after the texts; an update
/// last, unless it has waited behind enough hand-overs (`relay/update.rs`).
const JOBS: [Job; 6] = [
    Job::Reply,
    Job::Heartbeat,
    Job::HandOver,
    Job::Status,
    Job::Sweep,
    Job::Update,
];

/// The jobs when an update frame goes before the next hand-over.
const JOBS_UPDATE_FIRST: [Job; 6] = [
    Job::Reply,
    Job::Heartbeat,
    Job::Update,
    Job::HandOver,
    Job::Status,
    Job::Sweep,
];

/// A deadline of the node's own, which falls due with no event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timer {
    /// A window in which a neighbour's heartbeat is due on the home channel
    /// opens or closes: how long the radio has been away is noted then,
    /// before anything else moves it (spec "Heartbeat").
    SlotEdge,
    /// The burst has run (spec "Heartbeat").
    BurstEnd,
    /// The first rotation ends (spec "Channel at boot").
    BootEnd,
    /// A listen for the anchor ends (spec "Relay choice").
    AnchorListen,
    /// The listen after the first anchor ends, to choose again.
    AnchorChoice,
    /// The random wait before a move of the home channel ends (spec
    /// "Channel moves").
    Move,
    /// The wait for the hand-over's ACK runs out (spec "The ACK").
    AckWait,
    /// The flush of a relay that leaves is over, and it turns sleepy (spec
    /// "Sleepy nodes").
    Role,
    /// The GPS starts a search or drops one asked for, a search reaches
    /// its limit, or a relay's GPS's hour on battery passes (spec
    /// "Position"; node.md "A relay's GPS").
    Gps,
    /// A sleepy node's watch for its anchor's heartbeat closes, a miss if
    /// it did not hear it, or a worst-case rotation passes without the
    /// anchor's slots known, a miss (spec "Relay choice").
    AnchorWatch,
    /// The application's message held here has no live way on left (spec
    /// "Receiving DATA").
    OwnAlone,
    /// A node that turned sleepy hands on what its delivery queue still
    /// holds (spec "Sleepy nodes").
    HandOn,
    /// A message for a node has waited the delivery TTL in the delivery
    /// queue, and is dropped (spec "Delivery queue").
    DeliveryAge,
    /// A sleepy node not heard for its time leaves the heard table, and
    /// what is held for it as its parent is dropped (spec "Heard table",
    /// "Delivery queue").
    HeardExpiry,
    /// A neighbour a message in the delivery queue waits for expires: its
    /// entry goes, and the message waits for it no longer (spec "Delivery
    /// queue").
    WaitedExpiry,
    /// With [`Switches::sleepy_listens`], the delivery queue is offered again
    /// to the nodes not heard to listen.
    DeliveryRetry,
    /// A seek of an update's image ends, or one begins (spec "Updates over
    /// the mesh").
    Seek,
}

/// The timers in the order `fire` runs them. A slot's edge comes first,
/// before anything moves the radio. Then the burst's end:
/// it frees the choices and the move, which wait for it. The ACK's wait
/// comes before the role, as its end can end the flush; the role before
/// the GPS, the watch for the anchor and the application's message, which
/// a turn to sleepy changes; the delivery queue's age after the
/// hand-overs' ends, which end a delivery under way, and before the
/// hand-on, so that nothing past it is handed on; the hand-on after the
/// hand-overs' ends that make room for it.
const TIMERS: [Timer; 17] = [
    Timer::SlotEdge,
    Timer::BurstEnd,
    Timer::BootEnd,
    Timer::AnchorListen,
    Timer::AnchorChoice,
    Timer::Move,
    Timer::AckWait,
    // Before the turn to sleepy, which hands on what the node holds: a
    // message aged in the flush is dropped, with its notice (spec
    // "Delivery queue", "Notices").
    Timer::DeliveryAge,
    Timer::Role,
    // After the watch, whose miss may leave the anchor not heard, which
    // starts a search of a node with no place (spec "Beats").
    Timer::AnchorWatch,
    Timer::Gps,
    Timer::OwnAlone,
    Timer::HandOn,
    Timer::HeardExpiry,
    Timer::WaitedExpiry,
    Timer::DeliveryRetry,
    Timer::Seek,
];

/// What a node finds due at an instant (`Node::left_due`): the first
/// timer, the first job ready, and the times of the steps every event
/// takes that are past. For a driver's report; read through `Debug`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeftDue {
    timer: Option<Timer>,
    job: Option<Job>,
    window_ends: Option<Instant>,
    feed: Option<Instant>,
    app_ready: Option<Instant>,
}

/// A sleepy node's anchor: the node that is not sleepy whose home channel
/// it listens on and whose position is its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    /// Its ID.
    pub id: NodeId,
    /// Its position.
    pub position: Position,
}

/// What the node is by its power (spec "Nodes"); the heartbeat's flags are
/// read off it.
#[derive(Clone, Copy, Debug)]
enum Mode {
    /// A relay, and its GPS's watch on its radio (`relay/gps.rs`).
    Relay(Power, gps::Watch),
    Sleepy(Sleep),
}

/// A relay's power (`relay/power.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Power {
    External,
    /// Relaying on battery since then: since the power was lost, the boot,
    /// or its turn to relay on battery; its GPS's hour counts from then
    /// (`relay/gps.rs`).
    Battery(Instant),
    /// Its battery low, carried on battery or forced sleepy, since then:
    /// it flushes its delivery queue, and then turns sleepy.
    Leaving(Instant),
}

/// What a sleepy node keeps (`relay/anchor.rs`).
#[derive(Clone, Copy, Debug)]
struct Sleep {
    /// Its anchor, kept while it hears no better one, and how it follows
    /// it.
    anchor: Option<Anchored>,
    /// It turned sleepy by its battery, so relays again when that is high.
    by_battery: bool,
    /// Its GPS's searches (`relay/gps.rs`).
    searches: gps::Searches,
    /// Until when it listens after its beat or a message it took.
    awake_until: Instant,
    /// When the window, or the watch for the anchor's heartbeat, opens or
    /// closes next.
    window_ends: Option<Instant>,
    /// Until when the driver was told the radio may receive duty-cycled.
    sniff_until: Option<Instant>,
}

impl Sleep {
    /// Sleepy, with no anchor yet.
    const fn new(by_battery: bool) -> Sleep {
        Sleep {
            anchor: None,
            by_battery,
            searches: gps::Searches::NONE,
            awake_until: Instant::ZERO,
            window_ends: None,
            sniff_until: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Not started: the driver's first `Wakeup` starts it.
    Off,
    /// In its first rotation (spec "Channel at boot"), begun at `from`.
    /// Its end is kept, not derived from the mode: a relay forced sleepy
    /// while it boots keeps its single rotation (`relay/power.rs`).
    Booting {
        from: Instant,
        ends: Instant,
    },
    Running,
}

impl Stage {
    /// When the first rotation ends, while it runs.
    fn boot_ends(self) -> Option<Instant> {
        match self {
            Stage::Booting { ends, .. } => Some(ends),
            Stage::Off | Stage::Running => None,
        }
    }
}

/// A snapshot of a relay's tables and budget ([`Node::load`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Load {
    /// Airtime in the duty-cycle bucket (spec "Duty cycle cap").
    pub bucket: Duration,
    /// Frames in the send queue, hop places and a place held for the
    /// delivery queue included (spec "Send queue").
    pub send_queue: usize,
    /// Messages waiting for a sleepy node (spec "Delivery queue").
    pub delivery_queue: usize,
    /// Heard table entries, expired ones included.
    pub heard: usize,
    /// Neighbour table entries, expired ones included.
    pub neighbours: usize,
    /// Of `send_queue`, the frames in hop places (spec "Send queue").
    pub hop_places: usize,
    /// Of `send_queue`, the frames waiting for a ban to end (spec "Overload waits").
    pub waiting: usize,
    /// Of `send_queue`, returns to the parent (spec "Return to parent").
    pub returns: usize,
    /// Live ways on that are not a last resort: the next hops a message
    /// chooses among (spec "Next hop").
    pub candidates: usize,
    /// Of `candidates`, the banned ones (spec "Bans").
    pub banned: usize,
}

/// A node's live neighbours by what it knows of each
/// ([`Node::neighbour_counts`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NeighbourCounts {
    /// Whose heartbeats it hears.
    pub heard: u8,
    /// Of them, heard with margin: a full frame reaches this node through
    /// a fade, so one from it likely reaches them; not proven.
    pub strong: u8,
    /// Of them, those that have taken a message from it since it first
    /// heard them: proven to hear it.
    pub both_ways: u8,
}

/// The node, with room for [`HEARD`] sleepy nodes heard and
/// [`DELIVERY_QUEUE`] messages for them, which a sleepy node does not fill
/// (`docs/core-interface.md`, "Memory").
///
/// Laid out as declared, what an event reads first and the tables after,
/// so an event touches few memory pages: in a city-sized simulation the
/// pages touched, not the instructions, set the speed.
#[repr(C)]
pub struct Node {
    stage: Stage,
    /// The minutes this relay has stood still, up to `still_counted`, a
    /// whole second as the GPS keeps its times (`relay/gps.rs`).
    still_min: u16,
    still_counted: Option<Mark>,
    mode: Mode,
    battery: Battery,
    config: Config,
    radio: Radio,
    forwarding: Forwarding,
    own: OwnMessage,
    spread: Spread,
    motion: Motion,
    gps: gps::Gps,
    /// What the node last told its driver to keep across a reboot, or was
    /// handed back at boot.
    stored: Option<Stored>,
    /// What a reboot the node closed for gave back.
    back: Back,
    id: NodeId,
    home: Channel,
    /// The GPS receiver's latest reading (spec "Neighbour status").
    gps_reading: gps::Reading,
    /// The last anchor's position the node knew: what it reads near with
    /// no place and no anchor whose position it knows (spec "Positions on
    /// the wire").
    last_anchor: Option<Position>,
    plane: LocalPlane,
    rng: Rng,
    delivered: Delivered,
    heard: Heard<HEARD>,
    delivery: DeliveryQueue<DELIVERY_QUEUE>,
    /// The messages for its own application, until the application
    /// confirms each (spec "Receiving DATA", "Phone link").
    inbox: Inbox,
    neighbours: Neighbours,
    queue: SendQueue,
    records: Records,
}

impl Node {
    /// A relay until its power says otherwise (`relay/power.rs`).
    const fn mode_at_boot() -> Mode {
        Mode::Relay(Power::External, gps::Watch::NONE)
    }

    /// A relay with empty tables, not set up, built at compile time so a
    /// driver can keep it in a static and set it up in place with
    /// [`Node::reset`]: a relay is 150 KiB, and [`Node::new`] needs as much
    /// again on the stack (`docs/core-interface.md`, "Memory").
    pub const UNSET: Self = {
        let config = Config::DEFAULT;
        let channel = match Channel::new(0) {
            Some(c) => c,
            None => unreachable!(),
        };
        Node {
            stored: None,
            back: Back::NONE,
            id: NodeId::NONE,
            plane: LocalPlane::ORIGIN,
            home: channel,
            stage: Stage::Off,
            still_min: 0,
            still_counted: None,
            mode: Self::mode_at_boot(),
            battery: Battery::UNSET,
            radio: Radio::new(&config, channel, channel),
            neighbours: Neighbours::new(NeighbourParams::from_config(&config)),
            records: Records::new(),
            queue: SendQueue::new(),
            forwarding: Forwarding::IDLE,
            heard: Heard::from_config(&config),
            gps_reading: gps::Reading::NONE,
            last_anchor: None,
            motion: Motion::at_boot(&config),
            gps: gps::Gps::NONE,
            delivery: DeliveryQueue::from_config(&config),
            inbox: Inbox::new(),
            delivered: Delivered::new(),
            own: OwnMessage::NONE,
            spread: Spread::new(),
            config,
            rng: Rng::new(0),
        }
    };

    /// Create a relay. `seed` drives every random choice the relay makes;
    /// two relays with the same config and seed behave identically.
    pub fn new(config: Config, seed: u64) -> Self {
        let mut relay = Self::UNSET;
        relay.reset(config, seed);
        relay
    }

    /// Make this relay, in place, what [`Node::new`] would build from
    /// `config` and `seed`: everything it held is gone.
    pub fn reset(&mut self, config: Config, seed: u64) {
        let mut rng = Rng::new(seed);
        let mut node_id = config.node.node_id;
        while node_id == NodeId::NONE {
            node_id = NodeId::from_u64(rng.next_u64());
        }
        let mut config = config;
        // A fixed node stands where it stood before the reboot (spec
        // "Position").
        if let Some(s) = config.node.stored.filter(|s| !s.carried) {
            config.node.position = s.place;
        }
        let home = config
            .switches
            .home_override
            .or(config.node.stored.map(|s| s.home))
            .unwrap_or_else(|| random_channel(&mut rng));
        let rotation = random_channel(&mut rng);
        // Every field by name, so that a new one cannot be left out. The
        // large tables are emptied in place: built and assigned, each would
        // pass through the stack (`bark-fw/README.md`).
        let Node {
            config: c,
            stored,
            back,
            id,
            plane,
            rng: r,
            home: h,
            stage,
            still_min,
            still_counted,
            mode,
            battery,
            gps_reading,
            last_anchor,
            radio,
            neighbours,
            records,
            queue,
            forwarding,
            heard,
            motion,
            gps,
            delivery,
            inbox,
            delivered,
            own,
            spread,
        } = self;
        *stored = config.node.stored;
        *back = Back::NONE;
        *id = node_id;
        // Centred where it reads near, once its place is known, below.
        *plane = LocalPlane::ORIGIN;
        *h = home;
        *stage = Stage::Off;
        // It counts on from what it had stood still, once it is a relay
        // that stands at its place (`relay/gps.rs`).
        *still_min = config
            .node
            .stored
            .filter(|s| !s.carried)
            .map_or(0, |s| u16::from(s.still_hours) * 60);
        *still_counted = None;
        *mode = Self::mode_at_boot();
        *battery = Battery::at_boot(Self::low_at_boot(&config));
        *gps_reading = gps::Reading::NONE;
        *last_anchor = None;
        *radio = Radio::new(
            &config,
            Channel::all().next().expect("the plan has channels"),
            rotation,
        );
        neighbours.reset(NeighbourParams::from_config(&config));
        records.clear();
        queue.clear();
        *forwarding = Forwarding::IDLE;
        heard.reset(&config);
        *motion = Motion::at_boot(&config);
        *gps = gps::Gps::NONE;
        delivery.reset(&config);
        inbox.clear();
        *delivered = Delivered::new();
        *own = OwnMessage::NONE;
        *spread = Spread::new();
        *c = config;
        *r = rng;
        self.replane();
    }

    /// Current home channel.
    pub fn home(&self) -> Channel {
        self.home
    }

    /// Configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Before when its application should not offer a message again: the
    /// wait the last refusal of its message asked for.
    pub fn retry_at(&self) -> Instant {
        self.own.retry_at
    }

    /// This node's ID (spec "Addresses").
    pub fn id(&self) -> NodeId {
        self.id
    }

    /// The position of this node's address, if it has one (spec
    /// "Addresses"): a relay's own; a sleepy node's anchor's once it knows
    /// it; a sleepy node's without an anchor, its own when it has a place.
    /// `NodeFacts::position` stays its own position, for when it relays
    /// again.
    pub fn address(&self) -> Option<Position> {
        match self.followed() {
            Some(a) => a.known.then_some(a.anchor.position),
            None => self.motion.placed().then_some(self.config.node.position),
        }
    }

    /// The position this node rebuilds short positions near, if it knows
    /// one (spec "Positions on the wire", "Position"): a sleepy node's
    /// anchor's while it has one and knows it; else its own place; else,
    /// with no place, the last anchor's it knew.
    pub fn reads_near(&self) -> Option<Position> {
        if let Some(a) = self.followed().filter(|a| a.known) {
            return Some(a.anchor.position);
        }
        if self.motion.placed() {
            return Some(self.config.node.position);
        }
        self.last_anchor
    }

    /// Whether this node knows a position (spec "Position"): with none it
    /// reads none of the short positions it hears, and every neighbour's
    /// distance is the same to it.
    pub fn knows_position(&self) -> bool {
        self.reads_near().is_some()
    }

    /// What this node is as its neighbour table's eviction asks it.
    fn hearer(&self) -> Hearer {
        Hearer {
            sleepy: self.sleepy(),
            reads: self.knows_position(),
        }
    }

    /// The short position this node's heartbeats carry, if it has a
    /// position to send (spec "Position"): a sleepy node's anchor's, as its
    /// heartbeats carry it, known or not; else its own place's.
    pub(super) fn short_to_send(&self) -> Option<ShortName> {
        match self.anchor_held() {
            Some(a) => Some(a.position.short()),
            None => self
                .motion
                .placed()
                .then(|| self.config.node.position.short()),
        }
    }

    /// Whether this node has a position to send, which every heartbeat
    /// carries (spec "Position").
    pub(super) fn sends_position(&self) -> bool {
        self.short_to_send().is_some()
    }

    /// A sleepy node's anchor, if it has chosen one, with its position
    /// where the node knows it (spec "Beats").
    pub fn anchor(&self) -> Option<AnchorView> {
        let a = self.followed()?;
        Some(AnchorView {
            id: a.anchor.id,
            position: a.known.then_some(a.anchor.position),
        })
    }

    /// The anchor as the node holds it: a position it does not know is the
    /// short position heard, kept unread (spec "Positions on the wire").
    pub(super) fn anchor_held(&self) -> Option<Anchor> {
        Some(self.followed()?.anchor)
    }

    /// What the node keeps as a sleepy node, if it is one.
    fn sleep(&self) -> Option<&Sleep> {
        match &self.mode {
            Mode::Sleepy(s) => Some(s),
            Mode::Relay(..) => None,
        }
    }

    fn sleep_mut(&mut self) -> Option<&mut Sleep> {
        match &mut self.mode {
            Mode::Sleepy(s) => Some(s),
            Mode::Relay(..) => None,
        }
    }

    /// A sleepy node's anchor, and how it follows it, if it has one.
    fn followed(&self) -> Option<Anchored> {
        self.sleep()?.anchor
    }

    /// See [`Node::followed`].
    fn followed_mut(&mut self) -> Option<&mut Anchored> {
        self.sleep_mut()?.anchor.as_mut()
    }

    /// Whether this is a sleepy node with an anchor: it beats on its
    /// anchor's channel and listens in the windows after its beats.
    fn anchored_sleepy(&self) -> bool {
        self.anchor().is_some()
    }

    /// Whether this node is in anchorless mode: a sleepy node without an
    /// anchor, past its boot listen (spec "Sleepy nodes alone"). Its
    /// heartbeats tell the role anchorless before that too.
    pub fn in_anchorless_mode(&self) -> bool {
        self.sleep().is_some_and(|s| s.anchor.is_none()) && self.stage == Stage::Running
    }

    /// Whether its position is a map point a person set in the app (spec
    /// "Position").
    pub fn on_map_point(&self) -> bool {
        self.motion.map_point()
    }

    /// The preamble the frames this node forwards are counted with before
    /// their next hop is chosen: the long one at an anchorless node, whose
    /// neighbours are sleepy, else the shortest.
    pub(super) fn forward_preamble(&self) -> u16 {
        if self.in_anchorless_mode() {
            LONG_PREAMBLE_SYMBOLS
        } else {
            MIN_PREAMBLE_SYMBOLS
        }
    }

    /// Whether the radio is free of anything the node does: no excursion,
    /// hand-over, owed reply or heartbeat under way.
    fn radio_free(&self) -> bool {
        self.radio.idle()
            && self.handover_idle()
            && !self.radio.replies.pending()
            && !self.radio.beacon.under_way()
    }

    /// The heard table.
    pub fn heard_nodes(&self) -> &Heard<HEARD> {
        &self.heard
    }

    /// Whether its first rotation (spec "Channel at boot") has not ended:
    /// it runs, or the node has not started, which the driver's first
    /// event does. Within an event, it runs.
    pub fn booting(&self) -> bool {
        !matches!(self.stage, Stage::Running)
    }

    /// The neighbour table.
    pub fn neighbours(&self) -> impl Iterator<Item = &Neighbour> {
        self.neighbours.iter()
    }

    /// The neighbour table with its slots and its rules: which entries
    /// are live, demoted, banned.
    pub fn neighbour_table(&self) -> &Neighbours {
        &self.neighbours
    }

    /// The busy estimates and noise floor.
    pub fn busy(&self) -> &BusyEstimator {
        self.radio.busy()
    }

    /// The messages waiting in the delivery queue for their nodes.
    pub fn delivery_queue(&self) -> impl Iterator<Item = (MsgId, NodeId)> + '_ {
        self.delivery.iter().map(|q| (q.msg_id, q.node))
    }

    /// The messages this relay holds, queued to send or for a sleepy node:
    /// to tell a message still in the network from one lost.
    pub fn holding(&self) -> impl Iterator<Item = MsgId> + '_ {
        self.queue
            .iter()
            .map(|o| o.msg_id())
            .chain(self.delivery.iter().map(|q| q.msg_id))
    }

    /// The messages whose DATA an ACK this node owes or sends takes: the
    /// node acts on each once the ACK has gone out (spec "The ACK").
    pub fn taking(&self) -> impl Iterator<Item = MsgId> + '_ {
        self.radio.replies.takes()
    }

    /// Whether this relay has a record of message `id`
    /// (spec "Message records").
    pub fn knows(&self, id: MsgId) -> bool {
        self.records.get(id).is_some()
    }

    /// How many records this relay keeps, and, once the table is full, how
    /// long its least recently active one has been idle: about how long a
    /// record lasts here (spec "Message records").
    pub fn records(&self, now: Instant) -> (usize, Option<Duration>) {
        let idle = self.records.least_recent().map(|t| now.since(t));
        (self.records.len(), idle)
    }

    /// The lowest count a packet may carry to be taken into a free hop
    /// place now (spec "Send queue").
    pub fn lowest_free_hop_place(&self) -> Option<u8> {
        self.queue.lowest_free_place()
    }

    /// The highest count this relay would send to the neighbour `to`, of
    /// the forwards that could go to it (spec "Next hop", "Hop count").
    pub fn highest_count_for(&self, to: NodeId, now: Instant) -> Option<crate::wire::Hops> {
        let (slot, n) = self.neighbours.by_id(to)?;
        if !self.neighbours.is_live(n, now) {
            return None;
        }
        self.queue
            .iter()
            .filter(|o| o.kind == Kind::Forward && !o.held())
            .filter_map(|o| self.records.get(o.msg_id()))
            .filter(|r| !r.handed(slot) && r.parent().map(|(p, _)| p) != Some(to))
            .map(|r| r.highest_hops().saturating_add(1))
            .max()
    }

    /// Whether the hand-over under way takes a message from the delivery
    /// queue to its node whether or not it is in a window
    /// (`relay/delivery.rs`).
    pub fn sending_direct(&self) -> bool {
        self.in_flight().is_some_and(|o| o.kind == Kind::Direct)
    }

    /// Whether a hand-over is under way, its waits included.
    pub fn handing_over(&self) -> bool {
        !self.handover_idle()
    }

    /// The send queue's entries in its regular room and in hop places.
    pub fn queue_use(&self) -> (usize, usize) {
        let regular = self.queue.regular();
        (regular, self.queue.len() - regular)
    }

    /// How loaded the relay is at `now`.
    pub fn load(&self, now: Instant) -> Load {
        Load {
            bucket: self.radio.budget().available(now),
            send_queue: self.queue.len(),
            delivery_queue: self.delivery.len(),
            heard: self.heard.len(),
            neighbours: self.neighbours.len(),
            hop_places: self.queue_use().1,
            waiting: self.queue.iter().filter(|o| o.not_before > now).count(),
            returns: self
                .queue
                .iter()
                .filter(|o| o.kind == Kind::Return && o.message.notice().is_none())
                .count(),
            candidates: self
                .neighbours
                .ways_on(now)
                .filter(|(_, n)| !n.last_resort())
                .count(),
            banned: self
                .neighbours
                .ways_on(now)
                .filter(|(_, n)| !n.last_resort() && self.neighbours.is_banned(n, now))
                .count(),
        }
    }

    /// What the node keeps across a reboot now. A carried node keeps the
    /// place and, if sleepy, the home it had when last fixed, and no anchor:
    /// one that boots elsewhere chooses afresh.
    fn to_keep(&self, place: Position) -> Stored {
        let carried = self.motion.carried();
        let kept = self.stored.filter(|_| carried);
        Stored {
            home: match kept {
                Some(s) if self.sleepy() => s.home,
                _ => self.home,
            },
            place: kept.map_or(place, |s| s.place),
            carried,
            map_point: kept.map_or(self.motion.map_point(), |s| s.map_point),
            anchor: self.anchor_held().filter(|_| !carried),
            role: match self.mode {
                Mode::Relay(..) => Role::Relay,
                Mode::Sleepy(s) => Role::Sleepy {
                    by_battery: s.by_battery,
                },
            },
            still_hours: (self.still_min / 60).min(u16::from(STILL_KEPT_H)) as u8,
        }
    }

    /// Tell the driver to keep what changed.
    fn keep(&mut self, emit: &mut dyn FnMut(Action)) {
        // A node with no place has none to keep: it boots without one. Its
        // role is not known before the first power report.
        let Some(place) = self.motion.place() else {
            return;
        };
        if !self.battery.reported() {
            return;
        }
        let now = self.to_keep(place);
        if self.stored != Some(now) {
            self.stored = Some(now);
            emit(Action::Store(now));
        }
    }

    /// When `t` is due; `None` while it is not set or may not go. What may
    /// change the home channel or the anchor waits for the burst
    /// ([`Self::choice_after`], spec "Heartbeat").
    fn at(&self, t: Timer) -> Option<Instant> {
        let choice = |at: Option<Instant>| at.and_then(|at| self.choice_after(at));
        match t {
            Timer::SlotEdge => self.next_slot_edge(),
            Timer::BurstEnd => self.burst_ends(),
            Timer::BootEnd => choice(self.stage.boot_ends()),
            Timer::AnchorListen => choice(self.listen_ends()),
            Timer::AnchorChoice => choice(self.choice_ends()),
            Timer::AnchorWatch => self.anchor_watch_at(),
            Timer::Move => choice(self.radio.sweep.move_at()),
            Timer::Role => self.flush_over_at(),
            Timer::Gps => self.gps_at(),
            Timer::AckWait => self.ack_wait_ends(),
            Timer::OwnAlone => self.own_alone_at(),
            Timer::DeliveryAge => self.age_at(),
            Timer::HandOn => self.hand_on_at(),
            Timer::HeardExpiry => self.heard.next_expiry(),
            Timer::WaitedExpiry => self.waited_expiry(),
            Timer::DeliveryRetry => self.delivery_retry_at(),
            Timer::Seek => self.spread.seek_at(),
        }
    }

    fn due(&self, t: Timer, now: Instant) -> bool {
        self.at(t).is_some_and(|at| at <= now)
    }

    /// What `t` does once due. After it, `at(t)` is later than `now` or
    /// `None`.
    fn run(&mut self, t: Timer, now: Instant, emit: &mut dyn FnMut(Action)) {
        match t {
            Timer::SlotEdge => self.count_missed_heartbeats(now),
            Timer::BurstEnd => self.burst_over(now, emit),
            Timer::BootEnd => self.finish_boot(now, emit),
            Timer::AnchorListen => {
                if let Some(anchor::Follow::Listen { since, why, .. }) = self.follow() {
                    self.listen_ended(since, why, now, emit);
                }
            }
            Timer::AnchorChoice => {
                self.reconsider_anchor(now, emit);
            }
            Timer::AnchorWatch => self.watch_anchor(now, emit),
            Timer::Move => self.move_home(now, emit),
            Timer::Role => self.turn_sleepy(now, emit),
            Timer::Gps => self.gps_fire(now, emit),
            Timer::AckWait => self.ack_wait_over(now, emit),
            Timer::OwnAlone => self.own_alone(now, emit),
            Timer::DeliveryAge => self.expire(now, emit),
            Timer::HandOn => self.hand_on(now, emit),
            Timer::HeardExpiry => self.heard_expired(now, emit),
            Timer::WaitedExpiry => self.neighbours.expire(now),
            Timer::DeliveryRetry => self.delivery_retry(now, emit),
            Timer::Seek => self.seek_step(now, emit),
        }
    }

    /// Fire what is due at `now`: each timer due, in the list's order.
    fn fire(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        for t in TIMERS {
            if self.due(t, now) {
                self.run(t, now, emit);
                debug_assert!(!self.due(t, now), "{t:?} is due again after it ran");
            }
        }
    }

    /// When the core next needs a wakeup: the earliest timer or job, or
    /// time of a step that every event takes. Those are not timers, as each
    /// has its place among the event's steps, which `fire` would not keep.
    fn due_at(&self) -> Option<Instant> {
        let timers = TIMERS.iter().filter_map(|&t| self.at(t));
        let jobs = JOBS.iter().filter_map(|&job| self.ready_at(job));
        [
            // Where a sleepy node may receive duty-cycled again: decided
            // last (`sniff`), once the jobs have taken the radio or not.
            self.window_ends(),
            // The send queue's feed, in `schedule` after what the event
            // freed and before the jobs.
            self.feed_wakeup(),
            // When `accepts_send` changes: nothing runs in the core then,
            // and the driver asks it again after every event.
            self.own.app_ready_at,
        ]
        .into_iter()
        .flatten()
        .chain(timers)
        .chain(jobs)
        .min()
    }

    /// What [`Self::due_at`] finds due at `now`. After `handle` nothing
    /// is; a driver that is asked to wake the node again and again at one
    /// instant names with this what the node did not act on.
    pub fn left_due(&self, now: Instant) -> LeftDue {
        let past = |t: Option<Instant>| t.filter(|&t| t <= now);
        LeftDue {
            timer: TIMERS.iter().copied().find(|&t| self.due(t, now)),
            job: JOBS
                .iter()
                .copied()
                .find(|&j| self.ready_at(j).is_some_and(|t| t <= now)),
            window_ends: past(self.window_ends()),
            feed: past(self.feed_wakeup()),
            app_ready: past(self.own.app_ready_at),
        }
    }

    /// Serve the radio: feed the send queue, then start ready jobs in order
    /// until one takes the radio. A job that needed no excursion lets the
    /// next be tried. Not inlined: in `handle` it took 0.9 KB more of the
    /// node image's flash, and no measurable time.
    #[inline(never)]
    fn schedule(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        // Closing for a reboot the node chooses nothing: it sends the ACKs
        // it owes and ends the attempt under way (spec "Updates over the
        // mesh", the install), and what it holds stays as it is, to be kept.
        let closing = self.reboot() == Reboot::Closing;
        if !closing {
            self.release_held(now, emit);
            self.release(now, emit);
            if self.forwarding.feed_due || self.forwarding.feed_at.is_some_and(|t| t <= now) {
                self.feed(false, now, emit);
            }
        }
        while self.radio.idle() {
            if !closing {
                self.prepare(now, emit);
            }
            let jobs = if self.spread.first() {
                JOBS_UPDATE_FIRST
            } else {
                JOBS
            };
            if !jobs.iter().any(|&job| self.start_job(job, now, emit)) {
                break;
            }
        }
    }

    /// Whether `job` waits while a burst's or a move's heartbeats go. While
    /// a burst's go the node sends nothing else but ACKs and answers to
    /// asks, and between their checks listens on its home channel (spec
    /// "Heartbeat"). While a move's go no hand-over and no piece of an
    /// image goes: one in a heartbeat's backoff would put a slot due
    /// meanwhile later than its lateness allows (spec "Channel moves"). A
    /// hand-over that awaits its ACK listens at home already and holds the
    /// heartbeats back until it ends. The status job takes no question
    /// while a burst runs ([`Self::ask_after_burst`]). Closing for a
    /// reboot, nothing goes but its ACKs and the attempt under way.
    fn job_held(&self, job: Job) -> bool {
        let burst = self.burst_goes()
            && match job {
                Job::Reply | Job::Heartbeat | Job::Status => false,
                Job::HandOver => !self.awaiting_ack(),
                Job::Sweep | Job::Update => true,
            };
        let tells = self.telling() && matches!(job, Job::HandOver | Job::Update);
        // Closing for a reboot, an attempt on the air or awaiting its ACK
        // still ends; no other begins (spec "Hand-over", step 6).
        let closing = self.reboot() == Reboot::Closing
            && match job {
                Job::Reply => false,
                Job::HandOver => !self.attempting(),
                Job::Heartbeat | Job::Sweep | Job::Update | Job::Status => true,
            };
        burst || tells || closing
    }

    /// Start `job` if it is ready by `now` ([`Self::ready_at`]); the
    /// update whenever it may go ([`Self::may_go`]).
    fn start_job(&mut self, job: Job, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        let ready = match job {
            // The update looks for a piece whenever its backoff and the
            // bucket allow, though none is due: a look that finds none holds
            // the next off a pace ([`Spread::start`]), and how fast an image
            // spreads hangs on it.
            Job::Update => self.may_go(job),
            _ => self.ready_at(job).is_some_and(|t| t <= now),
        };
        ready && self.begin(job, now, emit)
    }

    /// Start `job`, ready: whether it acted, so that the scheduler looks
    /// again.
    fn begin(&mut self, job: Job, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        match job {
            Job::Reply => self.start_reply(now, emit),
            Job::Heartbeat => self.start_heartbeat(now, emit),
            Job::HandOver => self.start_handover(now, emit),
            Job::Sweep => self.start_sweep(emit),
            Job::Update => self.start_update(now, emit),
            Job::Status => self.start_status(now, emit),
        }
    }

    /// Whether `job` may go now, its own time aside: it is not held, the
    /// radio is free, and, but for a reply or a hand-over, no ACK is
    /// awaited. Jobs say they are ready only while the radio is free: its
    /// completion event wakes the core otherwise. The heartbeats'
    /// completions wake the core, and a move's wait for the bucket is the
    /// heartbeat job's own time.
    fn may_go(&self, job: Job) -> bool {
        let listens = match job {
            Job::Reply | Job::HandOver => false,
            Job::Heartbeat | Job::Sweep | Job::Update | Job::Status => self.awaiting_ack(),
        };
        !self.job_held(job) && self.radio.idle() && !listens
    }

    /// When `job` is next ready of its own accord, if it may go
    /// ([`Self::may_go`]).
    fn ready_at(&self, job: Job) -> Option<Instant> {
        if !self.may_go(job) {
            return None;
        }
        match job {
            // Owed, a reply is ready at once: a time past is now.
            Job::Reply => self.radio.replies.pending().then_some(Instant::ZERO),
            Job::Heartbeat => self.heartbeat_ready_at(),
            Job::HandOver => {
                // A waiting entry, once nothing else is under way and no
                // burst runs or is due, which begins no hand-over (spec
                // "Heartbeat"): `prepare` looks at the queue then.
                let queued = self
                    .forwarding
                    .wake
                    .filter(|_| self.handover_idle())
                    .and_then(|at| self.handover_after_burst(at));
                earlier(self.flight_wake(), queued)
            }
            Job::Sweep => self.sweeping().then_some(self.radio.sweep.next_at()),
            Job::Update => self.update_ready_at(),
            Job::Status => self.status_ready_at(),
        }
    }

    // --- Reception ---

    /// A frame received while listening on `channel`.
    fn received(
        &mut self,
        bytes: &[u8],
        channel: Channel,
        rssi: i16,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let decoded = Packet::decode(bytes);
        // A heartbeat sent on another channel and taken on this one by the
        // radio was not meant for it: nothing of it is used (spec
        // "Heartbeat").
        if let Ok(Packet::Heartbeat(hb)) = decoded {
            if !hb.sent_on(channel) {
                emit(Action::Trace(crate::event::Trace::OffChannel {
                    id: hb.id,
                    channel,
                }));
                return;
            }
        }
        self.set_aside_own(decoded.ok(), bytes.len(), now);
        // A decoded frame proves this image works with another node's
        // (spec "Updates over the mesh"); a piece names no sender, but no
        // node hears its own.
        if decoded.as_ref().is_ok_and(|p| p.sender() != Some(self.id)) && self.radio.first_heard() {
            emit(Action::App(AppEvent::Heard));
        }
        match decoded {
            Ok(Packet::Heartbeat(hb)) => {
                self.spread.beat_heard(now);
                self.heard(hb, bytes.len(), channel, rssi, now, emit);
                if let Some(section) = hb.section {
                    self.section_heard(hb.id, hb.sleepy(), section, now);
                }
                // After the section, which says what the anchor holds.
                if self.spread.take_slot_heard() {
                    self.anchor_slot_heard(now, emit);
                }
            }
            Ok(Packet::Ack(ack)) => {
                // Its ACKs show how well it is heard (spec "Neighbour table").
                self.neighbours.frame_heard(ack.from, rssi);
                self.ack_received(ack, now, emit);
            }
            Ok(Packet::Update(u)) => self.update_heard(u, now, emit),
            Ok(Packet::Status(f)) => self.status_heard(f, now, emit),
            // Noted as a DATA is, its `channel` for `aux` (spec "Notices").
            Ok(Packet::Notice(n)) => {
                self.neighbours.home_heard(n.src_hop, n.channel);
                self.neighbours.frame_heard(n.src_hop, rssi);
                self.heard.sent(n.src_hop, n.channel, now);
                if n.dst_hop == self.id {
                    self.answer_from(n.src_hop, now, emit);
                    self.notice_heard(n, now, emit);
                }
            }
            Ok(Packet::Data(d)) => {
                let here = d.dst_hop == self.id;
                if here {
                    // Its sender hands this node its mail (spec "Relay
                    // choice", after a reboot).
                    self.anchor_sent_here(d.src_hop, now);
                }
                // A node's DATA says where it listens now (spec "Packet
                // sender"), a sleepy node's that it is still in reach (spec
                // "Heard table"), and how well it is heard (spec
                // "Neighbour table").
                self.neighbours.home_heard(d.src_hop, d.sender_home);
                self.neighbours.frame_heard(d.src_hop, rssi);
                self.heard.sent(d.src_hop, d.sender_home, now);
                if here {
                    // It chose this node from heartbeats it heard: it hears
                    // us (spec "Neighbour table").
                    self.answer_from(d.src_hop, now, emit);
                    self.data(d, now, emit)
                }
            }
            Err(_) => {}
        }
        if let Some(sender) = decoded.ok().and_then(|p| p.sender()) {
            self.frame_heard(sender, now);
        }
    }

    fn set_position(&mut self, position: Position) {
        self.config.node.position = position;
        self.replane();
    }

    /// The plane is centred on the position the node reads near, which is
    /// its address where it has one, and every neighbour's point is on it.
    /// A node that knows no position reads no point (`relay/forward.rs`).
    pub(super) fn replane(&mut self) {
        self.plane = LocalPlane::new(self.reads_near().unwrap_or_default());
        self.neighbours.replane(&self.plane);
    }

    /// The node has come to know `near`, or a place there: every short
    /// position it holds is rebuilt near it, and the plane centred anew
    /// (spec "Positions on the wire").
    pub(super) fn rebuild_near(&mut self, near: Position) {
        self.neighbours.rebuild(near);
        self.replane();
    }

    fn app(&mut self, cmd: AppCommand<'_>, now: Instant, emit: &mut dyn FnMut(Action)) {
        match cmd {
            AppCommand::Send {
                dst_pos,
                dst_id,
                payload,
                notify,
                tag,
            } => {
                // A person waits: a node in doubt of its anchor asks who
                // is in reach (spec "Heartbeat").
                if self.anchor_in_doubt() {
                    self.burst_at_once(now, emit);
                }
                self.originate((dst_pos, dst_id), payload, (notify, tag), now, emit)
            }
            AppCommand::ClearMapPoint => self.clear_map_point(),
            AppCommand::Ask { neighbour } => self.ask(neighbour, now),
            AppCommand::Scan => {
                if let Err(why) = self.scan(now, emit) {
                    emit(Action::App(AppEvent::ScanRefused(why)));
                }
            }
            AppCommand::TakesMessages(takes) => self.takes_messages(takes, now, emit),
            AppCommand::SetPosition { position } => {
                // A sleepy node's position is no news, but a change of
                // its carried flag is.
                if self.map_point(position, now) || !self.sleepy() {
                    self.changed();
                }
                self.follow_power(now, emit);
            }
        }
    }

    fn platform(&mut self, told: Platform, now: Instant, emit: &mut dyn FnMut(Action)) {
        match told {
            Platform::Power { external } => {
                self.power(external, now, emit);
                self.follow_power(now, emit);
            }
            Platform::ForceRole => {
                self.force(now, emit);
                self.follow_power(now, emit);
            }
            Platform::Battery { level, low } => {
                self.battery_read(level, low);
                self.follow_power(now, emit);
            }
            Platform::Fix { position } => {
                self.gps_fixed();
                self.fix(position, now, emit);
                self.gps_after_fix();
                self.follow_power(now, emit);
            }
            Platform::NoFix => self.motion.no_fix(),
            Platform::Signal { cn0 } => self.signal(cn0, now),
        }
    }

    fn update_store(&mut self, told: UpdateStore, now: Instant, emit: &mut dyn FnMut(Action)) {
        match told {
            UpdateStore::Holds(image) => self.holds_image(image, now),
            UpdateStore::Proof { image, ok } => self.proof(image, ok, now, emit),
            UpdateStore::Gather { image, held } => self.gather(image, held, now),
            UpdateStore::Block { image, index, ok } => self.spread.block_done(image, index, ok),
            UpdateStore::Rejected(version) => self.rejected(version, now),
            UpdateStore::Dropped(image) => self.dropped(image, now),
            UpdateStore::Reboot(step) => self.set_reboot(step),
        }
    }
}

impl Core for Node {
    fn handle(&mut self, event: Event<'_>, now: Instant, emit: &mut dyn FnMut(Action)) {
        // Any use of the radio ends a sniff (`docs/core-interface.md`,
        // "Radio", rule 10), and an excursion takes it away from listening.
        let woke = core::cell::Cell::new(false);
        let away = core::cell::Cell::new(false);
        let mut wake = |a: Action| {
            let excursion = matches!(
                a,
                Action::Lbt(_) | Action::Rssi(_) | Action::Transmit(_) | Action::Serve(_)
            );
            woke.set(woke.get() || excursion || matches!(a, Action::Listen(_)));
            away.set(away.get() || excursion);
            emit(a)
        };
        let emit: &mut dyn FnMut(Action) = &mut wake;
        // The floors fade by the clock, and this event reads them as of now.
        self.radio.age_noise(now);
        self.count_still(now);
        if self.stage == Stage::Off {
            self.start(now, emit);
        }
        // A frame received now took the radio since it started; a
        // heartbeat due meanwhile is counted first, against that. The
        // receiver is not told the preamble's length, so the start assumes
        // the shortest. A frame with the long preamble, which goes only
        // where nothing else reaches, began that much earlier, and a
        // heartbeat missed under it only pulls that neighbour's level
        // toward the floor a little more than it should.
        if let Event::Received { bytes, .. } = event {
            let started = now - time_on_air(bytes.len() as u8, MIN_PREAMBLE_SYMBOLS);
            self.radio.received_from(started);
        }
        // Before the event, as well as at its time (`Timer::SlotEdge`).
        self.count_missed_heartbeats(now);
        match event {
            Event::Wakeup => {}
            Event::Received {
                bytes,
                channel,
                rssi_dbm,
                ..
            } => self.received(bytes, channel, rssi_dbm, now, emit),
            // The channel is clear only if neither the CAD saw a preamble
            // nor the reading was above the channel's busy threshold (spec
            // "Heartbeat", "Busy estimate").
            Event::LbtDone {
                channel,
                busy: preamble,
                dbm,
            } => {
                let job = self.radio.complete();
                // A reply goes without a check (spec "The ACK").
                let checks = !matches!(job, Some(Job::Sweep | Job::Reply) | None);
                // A node that does not sweep keeps its floors by its
                // heartbeats' checks, which come at a known rate whatever
                // it has to send (spec "Busy estimate").
                let keeps = job == Some(Job::Heartbeat) && !self.sweeping();
                let busy = checks && self.radio.check_done(channel, dbm, preamble, keeps, now);
                match job {
                    Some(Job::Heartbeat) => self.heartbeat_check(busy, now, emit),
                    Some(Job::HandOver) => self.handover_check(busy, now, emit),
                    Some(Job::Update) => self.update_check(busy, now, emit),
                    Some(Job::Status) => self.status_check(busy, now, emit),
                    Some(Job::Sweep | Job::Reply) | None => {}
                }
            }
            Event::RssiSample { channel, dbm } => match self.radio.complete() {
                Some(Job::Sweep) => self.sweep_sample(channel, dbm, now),
                Some(Job::Heartbeat | Job::HandOver | Job::Reply | Job::Update | Job::Status)
                | None => {}
            },
            Event::TxDone => match self.radio.complete() {
                Some(Job::Heartbeat) => self.heartbeat_done(now, true),
                // Unless the hand-over was given up meanwhile (a displaced record).
                Some(Job::HandOver) => {
                    self.update_passed(now);
                    let timeout = self.config.numbers.ack_timeout;
                    if let Some((mut h, _)) = self.handover() {
                        if h.state() == State::Radio {
                            h.sent(now, timeout);
                        }
                    }
                }
                Some(Job::Reply) => {
                    let (listens_on, taken) = self.radio.replies.sent();
                    if listens_on {
                        self.took(now);
                    }
                    if let Some(take) = taken {
                        self.taken(take, now, emit);
                    }
                }
                Some(Job::Update) => self.update_sent(now),
                _ => {}
            },
            Event::App(cmd) => self.app(cmd, now, emit),
            Event::Platform(told) => self.platform(told, now, emit),
            Event::UpdateStore(told) => self.update_store(told, now, emit),
        }
        if !matches!(
            event,
            Event::Wakeup | Event::App(_) | Event::Platform(_) | Event::UpdateStore(_)
        ) {
            // The excursion or the reception is over, unless a held excursion
            // is still out (`docs/core-interface.md`, "Radio", rule 8).
            self.radio.back(now);
        }
        self.fire(now, emit);
        self.count_still(now);
        self.schedule(now, emit);
        if away.get() {
            self.radio.went(now);
        }
        self.note_alone(now);
        // Its readiness changes at the first.
        self.own.app_ready_at = earlier(self.send_ready_at(now), self.ready_ends_at(now));
        if woke.get() {
            self.radio_used();
        }
        self.sniff(now, emit);
        self.keep(emit);
        // Nothing is left due: no timer, no job ready while the radio is
        // free, no step's time (`docs/core-interface.md`, "Time").
        debug_assert!(
            self.due_at().is_none_or(|t| t > now),
            "left due: {:?}",
            self.left_due(now)
        );
        debug_assert!(
            self.follow_timed(),
            "the anchor's follow has no due time: {:?}",
            self.follow()
        );
        debug_assert!(
            self.burst_due_at() != Some(Instant::MAX),
            "an owed burst is never due"
        );
        debug_assert!(self.power_followed(), "the power calls for a turn");
    }

    fn inbox(&self) -> Option<(MsgId, &[u8])> {
        self.inbox.iter().next().map(|q| (q.msg_id, q.payload()))
    }

    fn inbox_len(&self) -> usize {
        self.inbox.len()
    }

    fn confirm(&mut self, msg_id: MsgId) -> bool {
        self.inbox.confirm(msg_id)
    }

    fn gps_tracks(&self) -> bool {
        Node::gps_tracks(self)
    }

    fn fix_in_reach(&self, position: Position, now: Instant) -> bool {
        Node::fix_in_reach(self, position, now)
    }

    fn offered(&self) -> Option<crate::update::Image> {
        Node::offered(self)
    }

    fn policy(&mut self, image: crate::update::Image, takes: bool, now: Instant) {
        Node::policy(self, image, takes, now)
    }

    fn next_wakeup(&self) -> Option<Instant> {
        if self.stage == Stage::Off {
            return Some(Instant::ZERO);
        }
        self.due_at()
    }

    fn accepts_send(&self, now: Instant) -> bool {
        Self::accepts_send(self, now)
    }
}

#[cfg(test)]
mod handle_time;
#[cfg(test)]
mod tests;
