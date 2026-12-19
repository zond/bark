//! End-of-run summary: JSON for machines, a short table for people.
//!
//! The summary is a pure function of the run (no wall-clock time), so two
//! runs of one scenario produce byte-identical JSON.

use crate::links::{BuildStats, Site};
use crate::metrics::{
    percentile, DropCounts, HopPlaceRefusals, NodeMetrics, RxCounts, SleepMetrics, SleepyReturns,
    TypeAirtime, WhyCounts, AFTER_BEAT, AFTER_TAKE, FIRST_TRIES,
};
use crate::sim::Sim;
use crate::siting::Sited;
use crate::texts::Fate;
use bark_proto::gps::{GPS_CURRENT_UA, GPS_STANDBY_UA};
use bark_proto::radio::CHANNELS;
use bark_proto::sniff::{RX_CURRENT_UA, SNIFF_CURRENT_NA, TX_CURRENT_UA};
use bark_proto::Instant;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::Write;

/// Latency percentiles in milliseconds.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Latency {
    pub p50_ms: f64,
    pub p90_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

/// Application-level summary.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AppSummary {
    pub originated: u64,
    /// How long applications waited for their core to take a message.
    pub offers: Offers,
    /// Delivered to the destination's application (distinct).
    pub delivered: u64,
    /// `delivered / originated`, 0 if nothing was originated.
    pub delivery_ratio: f64,
    /// Delivered, counting a text to a person's home only once its person
    /// read it through a fetch (`homes.rs`); with no homes, `delivered`.
    pub delivered_read: u64,
    pub duplicates: u64,
    /// Deliveries to the wrong node.
    pub misdelivered: u64,
    /// Pairs of messages with one ID.
    pub id_pairs: u64,
    /// Drop reports from cores, by reason.
    pub drops: DropCounts,
    /// Messages whose last reported fate is a drop, by reason.
    pub lost_dropped: DropCounts,
    /// Messages given back to their origin's application that it did not
    /// offer again, by why: busy past its patience, or no way.
    pub lost_given_back: WhyCounts,
    /// Messages held by a node that was restarted or removed.
    pub lost_died: u64,
    /// Messages kept across a reboot into a new image with no room to be
    /// put back.
    pub lost_at_reboot: u64,
    /// Messages given back to their applications, by why (events).
    pub given_back: WhyCounts,
    /// What became of the returns to sleepy parents
    /// (spec "Return to parent").
    pub returns: SleepyReturns,
    /// Mailbox replies given back as no way, and dropped.
    pub replies_no_way: u64,
    /// The texts' notices (spec "Notices"), if any text set the notify bit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notices: Option<crate::notices::NoticesSummary>,
    /// Of those, the ones dropped by a node other than their origin: lost
    /// in the network rather than refused or given up where they began.
    pub lost_in_network: DropCounts,
    /// Every message lost, by where and why: `"<node>: <reason>"`.
    pub lost_at: BTreeMap<String, u64>,
    /// Texts not sent because their sender had no address for anyone it
    /// would write to: no node has given it one yet, or one with no place
    /// gives none.
    pub unaddressed: u64,
    /// Messages a core still held at the end, neither delivered nor
    /// reported lost.
    pub in_flight: u64,
    /// Messages neither delivered, nor reported lost, nor held: lost
    /// without a trace.
    pub unaccounted: u64,
    /// Messages to a destination that could not be reached from the
    /// origin at the start of the run (`Sim::reachable`).
    pub unreachable: u64,
    /// Origination-to-delivery latency, of the texts delivered.
    pub latency: Option<Latency>,
    /// The texts originated at least a delivery TTL before the end.
    pub cohort: Cohort,
    /// Of those, with contacts, by where they were sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_destination: Option<[Dest; 5]>,
    /// With contacts, the texts sent to an address no longer their
    /// destination's: of the texts begun, and of the replies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<[Stale; 2]>,
    /// With contacts, whom people began to and answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contacts: Option<ContactsSummary>,
    /// The same messages split by origination time: before the
    /// scenario's settle time, from then until the first scripted
    /// removal, and after it. A message originated as the run ends has
    /// had no time to arrive and is in no phase. Empty phases are left out.
    pub phases: Vec<PhaseSummary>,
}

/// The texts originated at least a delivery TTL before the end: each has
/// had the time the network would keep a text for.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cohort {
    pub originated: u64,
    pub delivered: u64,
    /// `delivered / originated`, 0 if nothing was originated.
    pub delivery_ratio: f64,
    /// The share of `originated` delivered within 60 s, 300 s and 600 s
    /// of being written.
    pub within: [f64; 3],
    /// Of those delivered, after more than the TTL.
    pub late: u64,
    /// Not delivered and still held at the end: at the origin, in the
    /// delivery queue of the destination's anchor, in another's, in a
    /// send queue elsewhere.
    pub held: [u64; 4],
    /// Not delivered and lost: dropped, given back or died with a node.
    pub lost: u64,
}

/// Texts a delivery TTL before the end by where they were sent
/// ([`Dest::NAMES`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Dest {
    pub sent: u64,
    pub delivered: u64,
    /// The share of `sent` delivered within 60 s, 300 s and 600 s.
    pub within: [f64; 3],
}

impl Dest {
    /// What the split's entries are: a home, the share kept there and the
    /// share read by the person; a fixed node at its address; a sleepy
    /// node at its current address; any node at an out-of-date one.
    pub const NAMES: [&str; 5] = [
        "to a home, kept",
        "to a home, read by the person",
        "to a fixed node",
        "to a sleepy node at its address",
        "to an out-of-date address",
    ];
}

/// The texts to contacts sent to an address that was no longer their
/// destination's when they were sent (`contacts.rs`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stale {
    /// Texts to contacts in all.
    pub to_contacts: u64,
    /// By the address's age, up to each of [`STALE_AGES_S`] and beyond:
    /// those sent, and of them delivered, lost, and in flight or
    /// unaccounted at the end.
    pub stale: [[u64; 4]; 4],
}

/// Whom people began texts to, and answered (`contacts.rs`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ContactsSummary {
    pub begin: crate::scenario::Begin,
    /// Texts begun and replies, originated.
    pub begun: u64,
    pub replies: u64,
    /// Texts drawn to a contact whose card gives no stable address, and
    /// drawn again to another; texts not begun, the person having no
    /// contact with one; replies not sent for want of an address.
    pub not_begun_unstable: u64,
    pub begun_nothing: u64,
    pub replies_unaddressed: u64,
    /// People with no home whose node is not a fixed relay at the end: no
    /// contact can begin to them.
    pub unstable_people: u64,
    /// People who could begin a text at the end; the texts begun and
    /// replies per person and hour after the settle time, of all people and of those
    /// who could begin; and the scenario's rate.
    pub able: u64,
    pub per_person_hour: f64,
    pub per_able_hour: f64,
    pub rate: f64,
    /// Turns passed to another person (`hold_rate = "all"`).
    pub turns_passed: u64,
}

/// The bounds of the ages of [`Stale::stale`], seconds.
pub const STALE_AGES_S: [u64; 3] = [60, 600, 3600];

/// The bounds of [`Cohort::within`], seconds.
pub const WITHIN_S: [u64; 3] = [60, 300, 600];

/// The pushback applications felt (`docs/core-interface.md`
/// "Application"): each holds one message until its core takes it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Offers {
    /// Messages the core did not take the moment they were due, those
    /// still waiting at the end included.
    pub waited: u64,
    /// Of those, still waiting at the end.
    pub still_waiting: u64,
    /// The longest of those waits, ms, until the end for one still
    /// waiting.
    pub longest_wait_ms: f64,
    /// Messages not sent because the application still waited with the
    /// previous one.
    pub skipped: u64,
}

/// Delivery of the messages originated in one phase of the run.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PhaseSummary {
    /// Which phase: `"before settle"`, `"settled"` or `"after removal"`.
    pub phase: String,
    pub from_s: f64,
    /// End (exclusive), seconds.
    pub to_s: f64,
    pub originated: u64,
    /// Of those, delivered.
    pub delivered: u64,
    /// `delivered / originated`, 0 if nothing was originated.
    pub delivery_ratio: f64,
    /// Of those, lost, by where and why: `"<node>: <reason>"`.
    pub lost_at: BTreeMap<String, u64>,
    /// Of those, still held by a core at the end.
    pub in_flight: u64,
    /// Of those, neither delivered, nor reported lost, nor held.
    pub unaccounted: u64,
    /// Of those, to a destination that could not be reached from the
    /// origin at the start of the run; they count in `originated`.
    pub unreachable: u64,
    /// Of the unreachable ones, delivered anyway (the links changed).
    pub unreachable_delivered: u64,
    /// `delivered / originated` over the reachable ones only.
    pub reachable_delivery_ratio: f64,
}

/// Per-channel summary.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChannelSummary {
    pub channel: u8,
    /// Reception outcomes on this channel.
    pub rx: RxCounts,
    pub tx_frames: u64,
    pub airtime_s: f64,
    /// The same airtime by packet type.
    pub airtime_by_type: TypeAirtime,
    /// Busy fraction over the run, mean over observers.
    pub busy_fraction: Option<f64>,
}

/// One observer's busy fractions.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ObserverSummary {
    pub node: String,
    /// Busy fraction per channel over the run.
    pub busy_fraction: Vec<f64>,
}

/// One node.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NodeSummary {
    /// Index.
    pub id: u32,
    pub label: String,
    /// Metres east of the origin.
    pub x: f64,
    /// Metres north of the origin.
    pub y: f64,
    /// Where its antenna is.
    pub site: Site,
    /// The channel it rests on at the end: a relay's home channel.
    pub channel: Option<u8>,
    /// For a leaf, the relay it is attached to at the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay: Option<u32>,
    /// Whether it walks (`walk.rs`); `x`, `y` and `site` are where it
    /// was placed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub walks: bool,
    /// Whether it rides in a vehicle (`walk.rs`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vehicle: bool,
    #[serde(flatten)]
    pub m: NodeMetrics,
    /// Airtime as a fraction of the run (the duty-cycle cap is 0.10).
    pub airtime_fraction: f64,
}

/// How soon relays heard from leaves that came back into reach.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReturnsSummary {
    /// Leaves that came back into reach.
    pub returned: u64,
    /// Of those, ones a relay heard an ATTACH from before they went dark
    /// again or the run ended.
    pub known: u64,
    /// Back in reach to known, seconds, of those known.
    pub p50_s: Option<f64>,
    /// See `p50_s`.
    pub p90_s: Option<f64>,
    /// See `p50_s`.
    pub max_s: Option<f64>,
}

/// What sleeping does, after the settle time (`metrics::SleepMetrics`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SleepSummary {
    /// Listening time per sleepy node and hour it was on and sleepy,
    /// seconds: the time its radio did not receive duty-cycled; the mean
    /// over all that time, and the median and 90th percentile over the
    /// nodes that were sleepy.
    pub listen_s_per_h: [f64; 3],
    /// The time it received duty-cycled (`Action::Sniff`) less frames it
    /// caught, which count as listening; as `listen_s_per_h`.
    pub sniff_s_per_h: [f64; 3],
    /// The radio's mean current while on and sleepy, mA, at the currents
    /// of `bark_proto::sniff`; as `listen_s_per_h`.
    pub current_ma: [f64; 3],
    /// The mean of each part of `current_ma`: listening, receiving
    /// duty-cycled, transmitting.
    pub current_parts_ma: [f64; 3],
    /// Sleepy nodes that booted with no place (`scenario::Places`), of
    /// those, ones that had a place at the end, and the texts their
    /// people wrote and of them delivered. Nobody can write to them while
    /// they have none: they give no address.
    pub unplaced: (u64, u64, u64, u64),
    /// Texts sent to an address their destination no longer had, as a
    /// sender writes to the last it learnt, and of them delivered.
    pub old_address: (u64, u64),
    /// The GPS's mean current per sleepy node, mA, searching and in
    /// standby (`bark_proto::gps`); mean, median and 90th percentile.
    pub gps_ma: [f64; 3],
    /// Node-hours on and sleepy after the settle time.
    pub sleepy_hours: f64,
    /// GPS searches per sleepy node and hour.
    pub gps_searches_per_h: f64,
    /// The share of those searches that found a fix.
    pub gps_found: f64,
    /// Of those searches, how many the core ended at an anchor taken.
    pub gps_ended: u64,
    /// Spells without an anchor past the first rotation, all and those that
    /// began after the first scripted removal (`Sim::anchorless_spells`).
    pub anchorless_spells: [(u64, u64, Option<f64>, Option<f64>); 2],
    #[serde(flatten)]
    pub m: SleepMetrics,
    /// Sleepy nodes whose anchor the scenario removed or restarted, ones
    /// an anchor heard again, median and 90th percentile of how long that
    /// took (s), and the messages for them originated after it and a
    /// delivery TTL before the end, and of those delivered
    /// (`Sim::orphans`).
    pub orphans: (u64, u64, Option<f64>, Option<f64>, u64, u64),
    /// When the sleepy nodes first took an anchor, from each one's
    /// switch-on: those that never did, and the median, 90th percentile and
    /// latest of the others, s (`Sim::first_anchors`).
    pub first_anchor: (u64, Option<f64>, Option<f64>, Option<f64>),
    /// Once a minute from the start: the time, s, the mean and the most
    /// anchorless entries in a relay's neighbour table, and the sleepy
    /// nodes without an anchor.
    pub anchorless: Vec<(u64, f64, u32, u32)>,
}

/// The GPS of the nodes while they were relays, after the settle time
/// (`gps.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct RelayGpsSummary {
    /// Relay-hours on USB and on battery.
    pub hours: [f64; 2],
    /// The receiver's mean current over that time, on USB and on
    /// battery, mA, running and in standby (`bark_proto::gps`).
    pub gps_ma: [f64; 2],
    /// Searches a relay started, per relay-hour, and the share that found
    /// a fix.
    pub searches_per_h: f64,
    /// See `searches_per_h`.
    pub found: f64,
    /// Searches a relay that never walks started, per relay-hour of such
    /// relays: every one a search for nothing.
    pub still_searches_per_h: f64,
    /// The receiver's mean current of the nodes placed as relays that
    /// never walk and were relays all the time, mA, as `gps_ma`.
    pub still_gps_ma: f64,
    /// The radio's mean current of the nodes that were relays all the
    /// time, mA, at the currents of `bark_proto::sniff`.
    pub radio_ma: f64,
}

/// Writes of the state a node keeps across a reboot (`Action::Store`)
/// after the settle time, per node and day, mean and most, and in the
/// whole run.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct StoreWrites {
    /// Of the nodes placed as relays.
    pub relays_per_day: (f64, f64),
    /// Of the nodes placed as sleepy nodes.
    pub sleepy_per_day: (f64, f64),
    /// Every write of the run.
    pub total: u64,
}

/// The run summary.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub scenario: String,
    pub seed: u64,
    pub duration_s: f64,
    pub relays: u32,
    pub leaves: u32,
    /// Link table.
    pub links: BuildStats,
    /// The fixed relays put where they reach the mesh (`siting.rs`).
    pub sited: Sited,
    /// Events processed; a core timer counts when it fires, not when
    /// replaced.
    pub events: u64,
    pub app: AppSummary,
    /// Reception outcomes, all channels.
    pub rx: RxCounts,
    pub tx_frames: u64,
    pub airtime_s: f64,
    /// Largest per-node airtime fraction.
    pub max_airtime_fraction: f64,
    /// Largest per-node airtime fraction after the settle time: the duty
    /// cycle the busiest node used (spec "Regulatory limits").
    pub max_settled_airtime_fraction: f64,
    /// Resting-channel changes.
    pub home_moves: u64,
    /// Leaves attaching to a relay other than their last (spec "Relay choice").
    pub relay_changes: u64,
    /// Dark leaves coming back, if any went dark.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub returns: Option<ReturnsSummary>,
    /// Sleepy nodes, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep: Option<SleepSummary>,
    /// The sleepy nodes' checks of their anchors and listens for them.
    pub checks: Option<crate::checks::CheckSummary>,
    /// The people's homes, if any (`homes.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homes: Option<crate::homes::HomesSummary>,
    /// The relays' slot heartbeats given up to listen-before-talk.
    pub skips: crate::skips::SkipSummary,
    /// The relays' GPS, if any node was a relay after the settle time.
    pub relay_gps: Option<RelayGpsSummary>,
    /// Heartbeats at full neighbour tables, if a sleepy node's filled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_tables: Option<FullTablesSummary>,
    /// Heartbeats at their receivers, after the settle time.
    pub heartbeats: crate::metrics::HeartbeatFates,
    /// The same in the run's first minute (`metrics::BOOT_MINUTE`).
    pub boot_heartbeats: crate::metrics::HeartbeatFates,
    /// How soon nodes switched on took part, by what switched them on and
    /// their role (`boots.rs`).
    pub boots: Vec<crate::boots::BootRow>,
    /// Airtime of the bursts' heartbeats and of answers.
    pub boot_airtime: crate::metrics::BootAirtime,
    /// What relays' heartbeats say of their slots, after the settle time.
    pub slot_timing: crate::metrics::SlotTiming,
    /// Hours nodes were relays after the settle time.
    pub relay_hours: f64,
    /// How often nodes asked to keep their state across a reboot.
    pub store_writes: StoreWrites,
    /// Pairs of nodes that are not sleepy and are in reach of each other,
    /// and of those, ones with the same heartbeat interval
    /// (`bark_proto::node::heartbeat_interval`).
    pub interval_pairs: (u64, u64),
    /// Refusals for room, and the hop places free at them.
    #[serde(skip_serializing_if = "hop_places_none")]
    pub hop_places: HopPlaceRefusals,
    /// DATA for messages whose record their receiver had lost.
    pub records_lost: crate::metrics::RecordsLost,
    /// Refusals sent, by the wait each told, by its code on the wire
    /// (spec "Bans", `budget::told`).
    pub told_waits: Vec<u64>,
    /// Airtime of senders out of reach of every node when they sent, s.
    pub unheard_airtime_s: f64,
    /// The time the nodes waited for a clear channel before a
    /// transmission, summed, s.
    pub clear_wait_s: f64,
    /// The share of the time a channel was heard busy, mean over the
    /// channels and their observers; none without observers.
    pub busy_fraction: Option<f64>,
    /// Seen ACKs (spec "The ACK"); left out of runs without one.
    #[serde(skip_serializing_if = "SeenAcks::none")]
    pub seen: SeenAcks,
    /// Locks to frames on a neighbouring channel; left out of runs
    /// without one.
    #[serde(skip_serializing_if = "crate::metrics::NeighbourLocks::none")]
    pub neighbour_locks: crate::metrics::NeighbourLocks,
    /// Heartbeats heard that were sent on another channel, rejected
    /// (spec "Heartbeat").
    pub heartbeats_rejected: u64,
    /// Hand-overs taken, by the transmission that was answered: index 1
    /// the first (spec "Hand-over").
    pub taken_at_attempt: Vec<u64>,
    /// Messages held on a neighbour after a failed hand-over
    /// (`metrics::Holds`), and how long.
    pub holds: HoldsSummary,
    /// Silences, flaps and demoted neighbours answering again
    /// (`metrics::Pressure`).
    pub pressure: crate::metrics::Pressure,
    /// Frames addressed to a node that is not sleepy, by fate
    /// (`metrics::Addressed`).
    pub addressed: crate::metrics::Addressed,
    pub channels: Vec<ChannelSummary>,
    pub observers: Vec<ObserverSummary>,
    /// Per node, if requested.
    pub nodes: Option<Vec<NodeSummary>>,
    /// The research models (`metrics::Research`).
    pub research: crate::metrics::Research,
}

impl Sim {
    /// Summarise the run so far.
    pub fn summary(&self) -> Summary {
        let m = &self.metrics;
        let dur_us = self.now().as_micros().max(1);
        let dur_s = dur_us as f64 / 1e6;
        let mut lat = m.app.latencies_us.clone();
        lat.sort_unstable();
        let ms = |p: f64| percentile(&lat, p).expect("non-empty") as f64 / 1e3;
        let latency = (!lat.is_empty()).then(|| Latency {
            p50_ms: ms(50.0),
            p90_ms: ms(90.0),
            p99_ms: ms(99.0),
            max_ms: ms(100.0),
        });
        let (mut lost_dropped, mut unaccounted) = (DropCounts::default(), 0);
        let mut lost_given_back = WhyCounts::default();
        let (mut lost_died, mut lost_at_reboot) = (0, 0);
        let (mut in_flight, mut unreachable) = (0, 0);
        let mut lost_at = BTreeMap::new();
        for (_, f, reachable) in self.messages() {
            unreachable += u64::from(!reachable);
            match f {
                Fate::Dropped { reason, .. } => lost_dropped.add(reason),
                Fate::GivenBack { why, .. } => lost_given_back.add(why),
                Fate::Died { .. } => lost_died += 1,
                Fate::LostAtReboot { .. } => lost_at_reboot += 1,
                Fate::Unaccounted => unaccounted += 1,
                Fate::InFlight => in_flight += 1,
                Fate::Delivered => {}
            }
            if let Some(at) = self.lost_label(f) {
                *lost_at.entry(at).or_insert(0) += 1;
            }
        }
        let mut lost_in_network = DropCounts::default();
        for r in self.message_rows() {
            if let Fate::Dropped { node, reason } = r.fate {
                if node != r.src {
                    lost_in_network.add(reason);
                }
            }
        }
        let mut offers = Offers {
            waited: m.app.waited,
            still_waiting: 0,
            longest_wait_ms: m.app.longest_wait_us as f64 / 1e3,
            skipped: m.app.skipped,
        };
        for w in self.waiting() {
            offers.waited += 1;
            offers.still_waiting += 1;
            offers.longest_wait_ms = offers.longest_wait_ms.max(w.as_micros() as f64 / 1e3);
        }
        let busy_run =
            |o: &crate::metrics::Observer, c: usize| o.busy_until(c, dur_us) as f64 / dur_us as f64;
        let channels: Vec<ChannelSummary> = (0..CHANNELS as usize)
            .map(|c| {
                let ch = &m.channels[c];
                let busy = (!m.observers.is_empty()).then(|| {
                    m.observers.iter().map(|o| busy_run(o, c)).sum::<f64>()
                        / m.observers.len() as f64
                });
                ChannelSummary {
                    channel: c as u8,
                    rx: ch.rx,
                    tx_frames: ch.tx_frames,
                    airtime_s: ch.airtime_us as f64 / 1e6,
                    airtime_by_type: ch.airtime_by_type,
                    busy_fraction: busy,
                }
            })
            .collect();
        let observers = m
            .observers
            .iter()
            .map(|o| ObserverSummary {
                node: self.label(o.node),
                busy_fraction: (0..CHANNELS as usize).map(|c| busy_run(o, c)).collect(),
            })
            .collect();
        let airtime_us: u64 = m.nodes.iter().map(|n| n.airtime_us).sum();
        let max_air = m.nodes.iter().map(|n| n.airtime_us).max().unwrap_or(0);
        let nodes = self.per_node_summary.then(|| {
            m.nodes
                .iter()
                .enumerate()
                .map(|(i, n)| NodeSummary {
                    id: i as u32,
                    label: self.label(i as u32),
                    x: self.xy(i as u32).x,
                    y: self.xy(i as u32).y,
                    site: self.site(i as u32),
                    channel: self.resting(i as u32).map(|c| c.index()),
                    relay: (i as u32 >= self.relays())
                        .then(|| self.attached_relay(i as u32))
                        .flatten(),
                    walks: self.walks.as_ref().is_some_and(|w| w.walks(i as u32)),
                    vehicle: self
                        .walks
                        .as_ref()
                        .and_then(|w| w.walker(i as u32))
                        .is_some_and(|k| k.route.is_some()),
                    m: n.clone(),
                    airtime_fraction: n.airtime_us as f64 / dur_us as f64,
                })
                .collect()
        });
        Summary {
            scenario: self.scenario_name.clone(),
            seed: self.seed,
            duration_s: dur_s,
            relays: self.relays(),
            leaves: self.node_count() as u32 - self.relays(),
            links: self.links().stats,
            sited: self.sited,
            events: m.events,
            app: AppSummary {
                originated: m.app.originated,
                offers,
                delivered: m.app.delivered,
                delivery_ratio: if m.app.originated == 0 {
                    0.0
                } else {
                    m.app.delivered as f64 / m.app.originated as f64
                },
                delivered_read: m.app.delivered - self.kept_unread(),
                duplicates: m.app.duplicates,
                misdelivered: m.app.misdelivered,
                id_pairs: m.app.id_pairs,
                drops: m.app.drops,
                lost_dropped,
                lost_given_back,
                lost_died,
                lost_at_reboot,
                given_back: m.app.given_back,
                returns: {
                    let (at_end, lost) = self.returns_at_end();
                    SleepyReturns {
                        at_end,
                        lost,
                        ..m.app.returns
                    }
                },
                replies_no_way: m.app.replies_no_way,
                notices: self.notices_summary(airtime_us),
                lost_in_network,
                lost_at,
                unaddressed: m.app.unaddressed,
                in_flight,
                unaccounted,
                unreachable,
                latency,
                cohort: self.cohort(),
                by_destination: self.by_destination(),
                stale: self.stale(false).zip(self.stale(true)).map(|(a, b)| [a, b]),
                contacts: self.contacts_summary(),
                phases: self.phases(),
            },
            rx: m.rx_total(),
            tx_frames: m.channels.iter().map(|c| c.tx_frames).sum(),
            airtime_s: airtime_us as f64 / 1e6,
            max_airtime_fraction: max_air as f64 / dur_us as f64,
            max_settled_airtime_fraction: {
                let settled = m.nodes.iter().map(|n| n.settled_airtime_us).max();
                let window = self
                    .end()
                    .as_micros()
                    .saturating_sub(self.settle.as_micros());
                settled.unwrap_or(0) as f64 / window.max(1) as f64
            },
            home_moves: m.nodes.iter().map(|n| n.home_moves).sum(),
            relay_changes: m.nodes.iter().map(|n| n.relay_changes).sum(),
            returns: (m.returns.returned > 0).then(|| {
                let mut l = m.returns.latencies_us.clone();
                l.sort_unstable();
                let s = |p: f64| percentile(&l, p).map(|us| us as f64 / 1e6);
                ReturnsSummary {
                    returned: m.returns.returned,
                    known: m.returns.known,
                    p50_s: s(50.0),
                    p90_s: s(90.0),
                    max_s: s(100.0),
                }
            }),
            sleep: self.sleep_summary(),
            checks: self.check_summary(),
            homes: self.homes_summary(),
            skips: self.skip_summary(),
            relay_gps: self.relay_gps_summary(),
            full_tables: self.full_tables_summary(),
            heartbeats: m.heartbeats,
            boot_heartbeats: m.boot_heartbeats,
            boots: self.boot_rows(),
            boot_airtime: m.boot_airtime,
            slot_timing: m.slot_timing.clone(),
            relay_hours: m
                .nodes
                .iter()
                .map(|n| n.gps.relay_us.iter().sum::<u64>())
                .sum::<u64>() as f64
                / 3.6e9,
            store_writes: self.store_writes(),
            interval_pairs: self.interval_pairs(),
            hop_places: m.hop_places,
            records_lost: m.records_lost.clone(),
            told_waits: m.told_waits.clone(),
            unheard_airtime_s: m.unheard_airtime_us as f64 / 1e6,
            clear_wait_s: m.nodes.iter().map(|n| n.core.busy_wait_us).sum::<u64>() as f64 / 1e6,
            busy_fraction: {
                let heard: Vec<f64> = channels.iter().filter_map(|c| c.busy_fraction).collect();
                (!heard.is_empty()).then(|| heard.iter().sum::<f64>() / heard.len() as f64)
            },
            seen: SeenAcks {
                sent: m.seen_acks_sent,
                acted: m.nodes.iter().map(|n| n.core.seen_acted).sum(),
            },
            neighbour_locks: m.neighbour,
            heartbeats_rejected: m.nodes.iter().map(|n| n.core.heartbeats_rejected).sum(),
            taken_at_attempt: m.taken_at_attempt.clone(),
            holds: HoldsSummary::of(&m.holds),
            pressure: m.pressure.clone(),
            addressed: m.addressed,
            channels,
            observers,
            nodes,
            research: crate::metrics::Research {
                pairs: self.pairs.clone(),
                dense: m.research.dense.clone().map(|d| crate::metrics::Dense {
                    known_by: self.known_by(),
                    ..d
                }),
                tables: m.research.tables.clone().map(|t| crate::metrics::Tables {
                    known_by: self.known_by(),
                    ..t
                }),
                carried: m.research.carried.clone().map(|c| crate::metrics::Carried {
                    held: self.held_fates(),
                    delivered_by: self.delivered_by(),
                    ..c
                }),
                power: m
                    .research
                    .power
                    .clone()
                    .map(|p| crate::metrics::PowerMetrics {
                        held: self.power_held(),
                        ..p
                    }),
                ..m.research.clone()
            },
        }
    }
}

impl Sim {
    /// Pairs of nodes that are not sleepy and hear each other, and of those
    /// with the same heartbeat interval.
    fn interval_pairs(&self) -> (u64, u64) {
        let n = self.relays();
        let interval = |i: u32| {
            let r = self.relay(i);
            bark_proto::node::heartbeat_interval(r.id(), r.config())
        };
        let (mut pairs, mut same) = (0, 0);
        for a in 0..n {
            for l in self.links().row(a) {
                if l.rx > a && l.rx < n {
                    pairs += 1;
                    same += u64::from(interval(a) == interval(l.rx));
                }
            }
        }
        (pairs, same)
    }

    /// Heartbeats at full neighbour tables, if a sleepy node's filled:
    /// where none did, the run reads as before the count.
    fn full_tables_summary(&self) -> Option<FullTablesSummary> {
        let m = &self.metrics;
        let sleepy = m.full_tables.heard[1].iter().flatten().any(|&n| n > 0);
        let nodes = |k: usize| m.nodes.iter().filter(|n| n.core.full_table[k] > 0).count();
        sleepy.then(|| FullTablesSummary {
            heard: m.full_tables,
            nodes: [nodes(0), nodes(1)],
        })
    }

    /// The relays' GPS and radio after the settle time.
    fn relay_gps_summary(&self) -> Option<RelayGpsSummary> {
        let window = self
            .now()
            .as_micros()
            .saturating_sub(self.settle.as_micros());
        let nodes = &self.metrics.nodes;
        let sum = |f: &dyn Fn(&NodeMetrics) -> u64| nodes.iter().map(f).sum::<u64>() as f64;
        let relay_us = [sum(&|m| m.gps.relay_us[0]), sum(&|m| m.gps.relay_us[1])];
        let on_us = [
            sum(&|m| m.gps.relay_on_us[0]),
            sum(&|m| m.gps.relay_on_us[1]),
        ];
        let total = relay_us[0] + relay_us[1];
        if window == 0 || total == 0.0 {
            return None;
        }
        let ma = |on_us: f64, relay_us: f64| {
            if relay_us == 0.0 {
                return 0.0;
            }
            let on = on_us / relay_us;
            (on * GPS_CURRENT_UA as f64 + (1.0 - on) * GPS_STANDBY_UA as f64) / 1e3
        };
        let gps_ma = |b: usize| ma(on_us[b], relay_us[b]);
        let searches = sum(&|m| m.gps.relay_searches[0]);
        let found = sum(&|m| m.gps.relay_searches[1]);
        let walks = |i: usize| self.walks.as_ref().is_some_and(|w| w.walks(i as u32));
        let still = nodes.iter().enumerate().filter(|(i, _)| !walks(*i));
        let (still_searches, still_us) = still.clone().fold((0, 0), |(n, us), (_, m)| {
            let g = &m.gps;
            (n + g.relay_searches[0], us + g.relay_us[0] + g.relay_us[1])
        });
        let relays = self.relays() as usize;
        let (fixed_us, fixed_on_us) = still
            .filter(|&(i, _)| i < relays)
            .map(|(_, m)| &m.gps)
            .filter(|g| g.relay_us[0] + g.relay_us[1] == window)
            .fold((0, 0), |(us, on), g| {
                (
                    us + g.relay_us[0] + g.relay_us[1],
                    on + g.relay_on_us[0] + g.relay_on_us[1],
                )
            });
        let full: Vec<f64> = nodes
            .iter()
            .filter(|m| m.gps.relay_us[0] + m.gps.relay_us[1] == window)
            .map(|m| {
                let air = m.settled_airtime_us as f64 / window as f64;
                ((1.0 - air) * RX_CURRENT_UA as f64 + air * TX_CURRENT_UA as f64) / 1e3
            })
            .collect();
        Some(RelayGpsSummary {
            hours: [relay_us[0] / 3.6e9, relay_us[1] / 3.6e9],
            gps_ma: [gps_ma(0), gps_ma(1)],
            searches_per_h: searches * 3.6e9 / total,
            found: found / searches.max(1.0),
            still_searches_per_h: still_searches as f64 * 3.6e9 / (still_us as f64).max(1.0),
            still_gps_ma: ma(fixed_on_us as f64, fixed_us as f64),
            radio_ma: full.iter().sum::<f64>() / full.len().max(1) as f64,
        })
    }

    /// Listening time of the sleepy nodes after the settle time, and what
    /// sleeping did.
    fn sleep_summary(&self) -> Option<SleepSummary> {
        let n = self.relays() as usize;
        let window = self
            .now()
            .as_micros()
            .saturating_sub(self.settle.as_micros());
        if self.node_count() <= n || window == 0 {
            return None;
        }
        let nodes = &self.metrics.nodes[n..];
        // The radio's time and current are over the time each node was on
        // and sleepy, of every node that was: a person's node relaying on
        // USB, or off, is not sleeping. Duty-cycled receive happens only
        // while sleepy.
        let sleeping: Vec<&NodeMetrics> = self
            .metrics
            .nodes
            .iter()
            .filter(|m| m.sleepy_us > 0)
            .collect();
        let hour = |m: &NodeMetrics, us: u64| us as f64 / m.sleepy_us as f64 * 3600.0;
        // Listening: not receiving duty-cycled, or taking a frame it
        // caught then.
        let listen_us = |m: &NodeMetrics| (m.sleepy_us + m.sniff_rx_us).saturating_sub(m.sniff_us);
        let sniff_us = |m: &NodeMetrics| m.sniff_us.saturating_sub(m.sniff_rx_us);
        let parts = |m: &NodeMetrics| {
            let ua = |us: u64, ua: f64| us as f64 * ua / m.sleepy_us as f64 / 1e3;
            [
                ua(listen_us(m), RX_CURRENT_UA as f64),
                ua(sniff_us(m), SNIFF_CURRENT_NA as f64 / 1e3),
                ua(m.sleepy_airtime_us, TX_CURRENT_UA as f64),
            ]
        };
        // The mean over the time sleepy, and the median and 90th
        // percentile over the nodes, kept in thousandths.
        let sleepy_us: u64 = sleeping.iter().map(|m| m.sleepy_us).sum();
        let mean = |f: &dyn Fn(&NodeMetrics) -> f64| {
            let w = |m: &&NodeMetrics| f(m) * m.sleepy_us as f64;
            sleeping.iter().map(w).sum::<f64>() / sleepy_us.max(1) as f64
        };
        let stats = |f: &dyn Fn(&NodeMetrics) -> f64| {
            let mut v: Vec<u64> = sleeping.iter().map(|m| (f(m) * 1e3) as u64).collect();
            v.sort_unstable();
            let at = |p: f64| percentile(&v, p).unwrap_or(0) as f64 / 1e3;
            [mean(f), at(50.0), at(90.0)]
        };
        let part = |i: usize| mean(&|m| parts(m)[i]);
        let gps = |i: usize| {
            let on = self.gps_on_us(i as u32) as f64 / window as f64;
            (on * GPS_CURRENT_UA as f64 + (1.0 - on) * GPS_STANDBY_UA as f64) / 1e3
        };
        let gps_ma = {
            let mut v: Vec<u64> = (n..n + nodes.len())
                .map(|i| (gps(i) * 1e3) as u64)
                .collect();
            v.sort_unstable();
            let mean = v.iter().sum::<u64>() as f64 / v.len() as f64 / 1e3;
            let at = |p: f64| percentile(&v, p).unwrap_or(0) as f64 / 1e3;
            [mean, at(50.0), at(90.0)]
        };
        let searches: u64 = nodes.iter().map(|m| m.gps.searches).sum();
        let found: u64 = nodes.iter().map(|m| m.gps.fixes).sum();
        let ended: u64 = nodes.iter().map(|m| m.gps.ended).sum();
        Some(SleepSummary {
            listen_s_per_h: stats(&|m| hour(m, listen_us(m))),
            sniff_s_per_h: stats(&|m| hour(m, sniff_us(m))),
            current_ma: stats(&|m| parts(m).iter().sum()),
            current_parts_ma: [part(0), part(1), part(2)],
            unplaced: {
                let (wrote, got) = self.unplaced_texts();
                (
                    self.unplaced.len() as u64,
                    self.unplaced
                        .iter()
                        .filter(|&&i| self.relay(i).placed())
                        .count() as u64,
                    wrote,
                    got,
                )
            },
            old_address: self.old_address_texts(),
            gps_ma,
            sleepy_hours: sleepy_us as f64 / 3.6e9,
            gps_searches_per_h: searches as f64 * 3.6e9 / window as f64 / nodes.len() as f64,
            gps_found: found as f64 / searches.max(1) as f64,
            gps_ended: ended,
            anchorless_spells: [
                self.anchorless_spells(Instant::ZERO),
                self.anchorless_spells(self.script.first_removal().unwrap_or(Instant::MAX)),
            ],
            m: self.metrics.sleep,
            orphans: self.orphans(),
            first_anchor: self.first_anchors(),
            anchorless: self.anchorless_series().to_vec(),
        })
    }

    /// Where and why a lost message was lost; `None` unless it was.
    fn lost_label(&self, f: Fate) -> Option<String> {
        match f {
            Fate::Dropped { node, reason } => {
                Some(format!("{}: dropped {reason:?}", self.label(node)))
            }
            Fate::GivenBack { node, why } => {
                Some(format!("{}: given back {why:?}", self.label(node)))
            }
            Fate::Died { node } => Some(format!("{}: died with it", self.label(node))),
            Fate::LostAtReboot { node } => {
                Some(format!("{}: lost at the reboot", self.label(node)))
            }
            Fate::Delivered | Fate::Unaccounted | Fate::InFlight => None,
        }
    }

    fn phases(&self) -> Vec<PhaseSummary> {
        let end = self.end().min(self.now());
        let removal = self.script.first_removal().unwrap_or(end).min(end);
        let settle = self.settle.min(removal);
        let bounds = [
            ("before settle", Instant::ZERO, settle),
            ("settled", settle, removal),
            ("after removal", removal, end),
        ];
        bounds
            .into_iter()
            .filter(|(_, from, to)| from < to)
            .map(|(phase, from, to)| {
                let mut p = PhaseSummary {
                    phase: phase.into(),
                    from_s: from.as_micros() as f64 / 1e6,
                    to_s: to.as_micros() as f64 / 1e6,
                    originated: 0,
                    delivered: 0,
                    delivery_ratio: 0.0,
                    lost_at: BTreeMap::new(),
                    in_flight: 0,
                    unaccounted: 0,
                    unreachable: 0,
                    unreachable_delivered: 0,
                    reachable_delivery_ratio: 0.0,
                };
                for (_, f, reachable) in self.messages().filter(|(t, _, _)| from <= *t && *t < to) {
                    p.originated += 1;
                    match f {
                        Fate::Delivered => p.delivered += 1,
                        Fate::Unaccounted => p.unaccounted += 1,
                        Fate::InFlight => p.in_flight += 1,
                        _ => {}
                    }
                    if !reachable {
                        p.unreachable += 1;
                        p.unreachable_delivered += u64::from(f == Fate::Delivered);
                    }
                    if let Some(at) = self.lost_label(f) {
                        *p.lost_at.entry(at).or_insert(0) += 1;
                    }
                }
                if p.originated > 0 {
                    p.delivery_ratio = p.delivered as f64 / p.originated as f64;
                }
                let reachable = p.originated - p.unreachable;
                if reachable > 0 {
                    p.reachable_delivery_ratio =
                        (p.delivered - p.unreachable_delivered) as f64 / reachable as f64;
                }
                p
            })
            .collect()
    }
}

/// Heartbeats from nodes not in a full neighbour table
/// ([`crate::metrics::FullTables`]), and the nodes where they were heard.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FullTablesSummary {
    pub heard: crate::metrics::FullTables,
    /// Nodes that gave any place, and that turned any newcomer away.
    pub nodes: [usize; 2],
}

impl FullTablesSummary {
    /// One line for nodes not sleepy and one for sleepy nodes.
    fn lines(&self) -> String {
        use crate::metrics::FullTables;
        let mut s = String::new();
        for (at, name) in ["nodes not sleepy", "sleepy nodes"].iter().enumerate() {
            let by: Vec<String> = FullTables::KINDS
                .iter()
                .zip(self.heard.heard[at])
                .enumerate()
                .filter(|(_, (_, k))| k.iter().any(|&n| n > 0))
                .map(|(k, (kind, [d, q, z, f, anchor, away]))| match k {
                    // A sleepy node with an anchor takes only a free place.
                    FullTables::ANCHORED => format!("{kind}: turned away {away}"),
                    _ => format!(
                        "{kind}: places by step 1 / 2 / 3 / 4 {d} / {q} / {z} / {f}, as an anchor {anchor}, turned away {away}"
                    ),
                })
                .collect();
            if !by.is_empty() {
                let _ = writeln!(s, "full neighbour tables at {name}: {}", by.join("; "));
            }
        }
        let _ = writeln!(
            s,
            "full neighbour tables: {} nodes gave a place, {} turned a newcomer away",
            self.nodes[0], self.nodes[1]
        );
        s
    }
}

impl Summary {
    /// JSON.
    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).expect("summary serialises")
    }

    /// Short human-readable table.
    pub fn table(&self) -> String {
        let mut s = String::new();
        let a = &self.app;
        let _ = writeln!(
            s,
            "{} (seed {}): {:.0} s simulated, {} relays, {} leaves, {} links, {} events",
            self.scenario,
            self.seed,
            self.duration_s,
            self.relays,
            self.leaves,
            self.links.links,
            self.events
        );
        let lat = a
            .latency
            .as_ref()
            .map(|l| {
                format!(
                    "latency p50 {:.0} ms, p90 {:.0} ms, max {:.0} ms",
                    l.p50_ms, l.p90_ms, l.max_ms
                )
            })
            .unwrap_or_else(|| "no latency samples".into());
        let c = &a.cohort;
        let _ = writeln!(
            s,
            "messages: {} originated, {} delivered ({:.1}%{}), {} dropped, {} given back, \
             {} died with their node, {} lost at a reboot, {} in flight, {} unaccounted, {} skipped; {lat}; \
             of the {} a delivery TTL before the end, {:.1}% delivered, within 60 / 300 / \
             600 s {:.1} / {:.1} / {:.1}%",
            a.originated,
            a.delivered,
            100.0 * a.delivery_ratio,
            match a.by_destination.is_some_and(|d| d[0].sent > 0) {
                false => String::new(),
                true => format!(
                    " reached the home or the person; {:.1}% reached the person",
                    100.0 * a.delivered_read as f64 / a.originated.max(1) as f64
                ),
            },
            a.lost_dropped.total(),
            a.lost_given_back.total(),
            a.lost_died,
            a.lost_at_reboot,
            a.in_flight,
            a.unaccounted,
            a.offers.skipped,
            c.originated,
            100.0 * c.delivery_ratio,
            100.0 * c.within[0],
            100.0 * c.within[1],
            100.0 * c.within[2]
        );
        let _ = writeln!(
            s,
            "  of those, not delivered: {} lost; still held at the origin {}, in the destination's anchor's delivery queue {}, in another's {}, in a send queue {}; delivered after more than the TTL {}",
            c.lost, c.held[0], c.held[1], c.held[2], c.held[3], c.late
        );
        if let Some(c) = &a.contacts {
            let _ = writeln!(
                s,
                "  texts a person an hour after the settle time {:.3}, the scenario's {:.3}; {:.3} for each of the {} who could begin; {} turns passed to another",
                c.per_person_hour, c.rate, c.per_able_hour, c.able, c.turns_passed
            );
        }
        if let Some(d) = &a.by_destination {
            for (name, d) in Dest::NAMES.iter().zip(d) {
                let _ = writeln!(
                    s,
                    "  {name}: {} sent, {} delivered ({:.1}%), within 60 / 300 / 600 s {:.1} / {:.1} / {:.1}%",
                    d.sent,
                    d.delivered,
                    100.0 * d.delivered as f64 / d.sent.max(1) as f64,
                    100.0 * d.within[0],
                    100.0 * d.within[1],
                    100.0 * d.within[2]
                );
            }
        }
        if a.id_pairs > 0 {
            let _ = writeln!(s, "pairs of messages with one ID: {}", a.id_pairs);
        }
        let o = &a.offers;
        if o.waited + o.skipped > 0 {
            let _ = writeln!(
                s,
                "pushback: {} waited for their origin to take them ({} still at the end), \
                 longest {:.0} ms; {} skipped while one waited",
                o.waited, o.still_waiting, o.longest_wait_ms, o.skipped
            );
        }
        if let Some(c) = &a.contacts {
            let _ = writeln!(
                s,
                "contacts ({:?}): {} texts begun, {} replies; drawn to a contact with no stable address and drawn again {}, not begun for want of one {}, replies with no address {}; {} people no one can begin to",
                c.begin,
                c.begun,
                c.replies,
                c.not_begun_unstable,
                c.begun_nothing,
                c.replies_unaddressed,
                c.unstable_people
            );
        }
        for (what, st) in ["begun", "replies"].iter().zip(a.stale.iter().flatten()) {
            let sent: u64 = st.stale.iter().map(|b| b[0]).sum();
            let bins: Vec<String> = ["1 min", "10 min", "1 h", "more"]
                .iter()
                .zip(st.stale)
                .map(|(w, b)| {
                    format!(
                        "{w} {} ({} delivered, {} lost, {} on the way)",
                        b[0], b[1], b[2], b[3]
                    )
                })
                .collect();
            let _ = writeln!(
                s,
                "{what} to contacts: {}, of which to an address no longer the destination's {} ({:.1}%); by the address's age, up to {}",
                st.to_contacts,
                sent,
                100.0 * sent as f64 / st.to_contacts.max(1) as f64,
                bins.join(", ")
            );
        }
        if let Some(h) = &self.homes {
            let f = |x: Option<f64>| x.map_or_else(|| "-".into(), |x| format!("{x:.0}"));
            let _ = writeln!(
                s,
                "homes: {} people at {} homes ({} home nodes placed for them), {} wanting one with none free in reach; at p50 {:.0} m, p90 {:.0} m, most {:.0} m; texts kept at a home {}, read through a fetch {}, not read by the end {}",
                h.homed,
                h.homes,
                h.home_nodes,
                h.no_home,
                h.distance_m[0],
                h.distance_m[1],
                h.distance_m[2],
                h.kept,
                h.fetched,
                h.unfetched
            );
            let _ = writeln!(
                s,
                "fetches: {} sent, {} answered, {} given back for no way, {} not made for want of an address; items said {}, came {} with those sent on ({} of them again: only a fetch that says an item came clears its mark); fetch to last item p50 {} s, p90 {} s; airtime of fetches {:.1} s, of replies {:.1} s",
                h.fetches,
                h.answered,
                h.fetch_no_way,
                h.fetch_no_address,
                h.items_said,
                h.items_came,
                h.items_again,
                f(h.last_item_s.0),
                f(h.last_item_s.1),
                h.airtime_s[0],
                h.airtime_s[1]
            );
            let [summaries, items] = h.replies_sent;
            let per = |n: u64| n as f64 / h.fetched.max(1) as f64;
            let _ = writeln!(
                s,
                "replies sent: {summaries} summaries, {items} items; for each text read through a fetch {:.2} fetches, {:.2} summaries, {:.2} items",
                per(h.fetches),
                per(summaries),
                per(items)
            );
            let m = &h.mail;
            let pc = |n: u64| 100.0 * n as f64 / m.texts.max(1) as f64;
            let _ = writeln!(
                s,
                "mail read, of {} texts to a home begun after the settle time and 10 min before the end: kept {:.1}%, read {:.1}%, within 1 min {:.1}%, within 10 min {:.1}%; wait p50 {} s, p90 {} s",
                m.texts,
                pc(m.kept),
                pc(m.read),
                pc(m.within_1_min),
                pc(m.within_10_min),
                f(m.wait_s.0),
                f(m.wait_s.1)
            );
            let [person, address, back, missing, places, quiet, no_reply] = h.settled_fetches;
            let r = h.roof_load.map(|g| 100.0 * g);
            let _ = writeln!(
                s,
                "fetches after the settle time: {:.1} a homed person a day; asked {}, a new address {}, back in reach {}, a missing place {}, the places' count {}, quiet {}, no reply {}; heard load at a roof {:.1}%: texts and the rest {:.1}%, fetches {:.1}%, replies {:.1}%, notices {:.1}% (heartbeats and beats not counted)",
                h.fetches_a_day,
                person,
                address,
                back,
                missing,
                places,
                quiet,
                no_reply,
                r.iter().sum::<f64>(),
                r[0],
                r[1],
                r[2],
                r[3]
            );
        }
        if a.unreachable > 0 {
            let _ = writeln!(
                s,
                "to a destination unreachable from the origin: {}",
                a.unreachable
            );
        }
        if a.unaddressed > 0 {
            let _ = writeln!(s, "not sent: {} for want of an address", a.unaddressed);
        }
        for (what, counts) in [
            ("at the origin", a.lost_dropped.minus(&a.lost_in_network)),
            ("in the network", a.lost_in_network),
        ] {
            let causes = counts.nonzero();
            if !causes.is_empty() {
                let list: Vec<String> = causes.iter().map(|(k, n)| format!("{k} {n}")).collect();
                let _ = writeln!(s, "lost {what}, by cause: {}", list.join(", "));
            }
        }
        let g = &a.given_back;
        if g.total() > 0 {
            let _ = writeln!(
                s,
                "given back to the application: busy {}, no neighbour {}, no way {}; \
                 not offered again: busy {}, no neighbour {}, no way {}",
                g.busy,
                g.no_neighbour,
                g.no_way,
                a.lost_given_back.busy,
                a.lost_given_back.no_neighbour,
                a.lost_given_back.no_way
            );
        }
        if let Some(n) = &a.notices {
            n.write(&mut s);
        }
        let r = &a.returns;
        if r.held + r.no_place + r.unheard > 0 {
            let _ = writeln!(
                s,
                "returns to a sleepy parent: {} held, dropped {} for want of a place and {} \
                 with no holder; of the held, {} taken, {} gave up their place, {} not \
                 delivered in a flush, {} at a reboot, {} at a cap, {} otherwise, {} lost with \
                 their holder, {} held at the end",
                r.held,
                r.no_place,
                r.unheard,
                r.taken,
                r.evicted,
                r.not_flushed,
                r.rebooted,
                r.capped,
                r.other,
                r.lost,
                r.at_end
            );
        }
        if a.replies_no_way > 0 {
            let _ = writeln!(s, "mailbox replies dropped as no way: {}", a.replies_no_way);
        }
        for (at, n) in &a.lost_at {
            let _ = writeln!(s, "  lost {n:>5} at {at}");
        }
        for p in &a.phases {
            let _ = write!(
                s,
                "{} ({:.0}-{:.0} s): {} / {} ({:.3})",
                p.phase, p.from_s, p.to_s, p.delivered, p.originated, p.delivery_ratio
            );
            for (at, n) in &p.lost_at {
                let _ = write!(s, "; lost {n} at {at}");
            }
            if p.in_flight > 0 {
                let _ = write!(s, "; {} in flight", p.in_flight);
            }
            if p.unaccounted > 0 {
                let _ = write!(s, "; {} unaccounted", p.unaccounted);
            }
            if p.unreachable > 0 {
                let _ = write!(
                    s,
                    "; {} unreachable, reachable {:.3}",
                    p.unreachable, p.reachable_delivery_ratio
                );
            }
            let _ = writeln!(s);
        }
        let _ = writeln!(
            s,
            "radio: {} frames, {:.1} s airtime (max node {:.2}%, {:.2}% after the settle time), {} home moves, {} leaf relay changes",
            self.tx_frames,
            self.airtime_s,
            100.0 * self.max_airtime_fraction,
            100.0 * self.max_settled_airtime_fraction,
            self.home_moves,
            self.relay_changes
        );
        self.skips.write(&mut s);
        if let Some(g) = &self.relay_gps {
            let _ = writeln!(
                s,
                "relays' GPS: on USB {:.3} mA over {:.0} relay-hours, on battery {:.3} mA over {:.1}; {:.3} searches a relay-hour ({:.3} by relays that do not walk; placed relays that stay relays and do not walk, GPS {:.3} mA), {:.1} % found a fix; relays' radio {:.3} mA",
                g.gps_ma[0],
                g.hours[0],
                g.gps_ma[1],
                g.hours[1],
                g.searches_per_h,
                g.still_searches_per_h,
                g.still_gps_ma,
                g.found * 100.0,
                g.radio_ma
            );
        }
        if let Some(z) = &self.sleep {
            let m = &z.m;
            let share = |x: u64| x as f64 / m.anchored.max(1) as f64;
            let _ = writeln!(
                s,
                "sleepy nodes listen {:.1} s an hour of being sleepy and on (median {:.1}, p90 {:.1}); DATA to them received {}, sent where they could not hear it {}, lost otherwise {}; delivery TTL ran out at the anchor {} (node in reach) {} (dark), elsewhere {}; anchor on another channel {:.4}, anchor not hearing {:.4}",
                z.listen_s_per_h[0],
                z.listen_s_per_h[1],
                z.listen_s_per_h[2],
                m.to_sleepy[0],
                m.to_sleepy[1],
                m.to_sleepy[2],
                m.queue_expired[0],
                m.queue_expired[1],
                m.queue_expired[2],
                share(m.off_channel),
                share(m.unheard)
            );
            let _ = writeln!(
                s,
                "sleepy nodes receive duty-cycled {:.1} s an hour (median {:.1}); radio current {:.3} mA (median {:.3}, p90 {:.3}): listening {:.3}, duty-cycled {:.3}, transmitting {:.3}",
                z.sniff_s_per_h[0],
                z.sniff_s_per_h[1],
                z.current_ma[0],
                z.current_ma[1],
                z.current_ma[2],
                z.current_parts_ma[0],
                z.current_parts_ma[1],
                z.current_parts_ma[2]
            );
            let _ = writeln!(
                s,
                "sleepy nodes' GPS: {:.2} searches an hour, {:.1} % found a fix, {} ended at an anchor; current {:.3} mA (median {:.3}, p90 {:.3}); with the radio {:.3} mA",
                z.gps_searches_per_h,
                z.gps_found * 100.0,
                z.gps_ended,
                z.gps_ma[0],
                z.gps_ma[1],
                z.gps_ma[2],
                z.gps_ma[0] + z.current_ma[0]
            );
            if z.unplaced.0 > 0 {
                let _ = writeln!(
                    s,
                    "sleepy nodes with no place at boot: {}, of which placed by the end {}; their people wrote {} texts, {} delivered, counted in the delivered share above; nobody could write to them before they first had an address, as they give none, and no such text is counted",
                    z.unplaced.0, z.unplaced.1, z.unplaced.2, z.unplaced.3
                );
            }
            if z.old_address.0 > 0 {
                let _ = writeln!(
                    s,
                    "texts to an address the node no longer had, the last its sender learnt: {}, delivered {}",
                    z.old_address.0, z.old_address.1
                );
            }
            let f = |x: Option<f64>| x.map_or_else(|| "-".into(), |x| format!("{x:.0}"));
            let (never, p50, p90, last) = z.first_anchor;
            let _ = writeln!(
                s,
                "first anchor after p50 {} s, p90 {} s, last {} s; never {never}; anchor changes after the settle time {}",
                f(p50),
                f(p90),
                f(last),
                m.anchor_changes
            );
            if m.anchor_asks > 0 {
                let [n, sum, last] = m.addressed;
                let _ = writeln!(
                    s,
                    "asks of an anchor by nodes that knew no position after the settle time: {} by {} nodes, {:.1} each; answers taken {}, not taken {}; addressed by an answer {n}, after a mean {:.0} s and at most {:.0} s from their boot",
                    m.anchor_asks,
                    m.anchor_askers,
                    m.anchor_asks as f64 / m.anchor_askers.max(1) as f64,
                    m.anchor_told[0],
                    m.anchor_told[1],
                    sum as f64 / n.max(1) as f64 / 1e6,
                    last as f64 / 1e6
                );
            }
            let causes: Vec<String> = crate::metrics::ANCHOR_CAUSES
                .iter()
                .zip(m.anchor_changes_by)
                .map(|(c, n)| format!("{c} {:.0}", n as f64 / z.sleepy_hours.max(1e-9) * 1e3))
                .collect();
            let _ = writeln!(
                s,
                "anchor changes per 1000 sleepy node-hours after the settle time: {:.0}; by cause: {}",
                m.anchor_changes as f64 / z.sleepy_hours.max(1e-9) * 1e3,
                causes.join(", ")
            );
            for (what, (ended, open, p50, p90)) in ["", " begun after the removal"]
                .iter()
                .zip(z.anchorless_spells)
            {
                let _ = writeln!(
                    s,
                    "spells without an anchor{what}: {ended} ended with one, after p50 {} s, p90 {} s; {open} open at the end",
                    f(p50),
                    f(p90)
                );
            }
            if let Some(c) = &self.checks {
                c.write(&mut s);
            }
            let _ = writeln!(
                s,
                "DATA to sleepy nodes that could not hear it: from the anchor {} within 5 s of the node stopping listening, {} later; from others {}, {}",
                m.to_deaf[0][0], m.to_deaf[0][1], m.to_deaf[1][0], m.to_deaf[1][1]
            );
            let [a, o] = m.long_to_node;
            let _ = writeln!(
                s,
                "DATA with the long preamble to the sleepy node it is for: from the anchor {} frames, {:.1} s; from others {}, {:.1} s",
                a[0],
                a[1] as f64 / 1e6,
                o[0],
                o[1] as f64 / 1e6
            );
            let w = |r: &[u64; FIRST_TRIES]| r.map(|x| x.to_string()).join(" ");
            let _ = writeln!(
                s,
                "deliveries waiting for the next beat, by first DATA (not started, not sent, could not hear, absent, weak, collided, busy, other channel, received): after a beat {}; after a message taken {}",
                w(&m.waited[AFTER_BEAT]),
                w(&m.waited[AFTER_TAKE])
            );
            let (n, back, p50, p90, sent, got) = z.orphans;
            if n > 0 {
                let f = |x: Option<f64>| x.map_or_else(|| "-".into(), |x| format!("{x:.0}"));
                let _ = writeln!(
                    s,
                    "sleepy nodes whose anchor went: {n}, heard again {back}, after p50 {} s p90 {} s; messages for them after it {got} / {sent} delivered",
                    f(p50),
                    f(p90)
                );
            }
        }
        let b = &self.heartbeats;
        let _ = writeln!(
            s,
            "heartbeats: {} at their receivers, {} received, {} lost with another heartbeat on the air; {} pairs in reach, {} with the same interval",
            b.candidates, b.received, b.lost_with_heartbeat, self.interval_pairs.0, self.interval_pairs.1
        );
        let b = &self.boot_heartbeats;
        if b.candidates > 0 {
            let _ = writeln!(
                s,
                "heartbeats in the first minute: {} at their receivers, {} received, {} lost with another heartbeat on the air, {} to collisions",
                b.candidates, b.received, b.lost_with_heartbeat, b.lost_collided
            );
        }
        for r in &self.boots {
            s.push_str(&r.lines());
        }
        if let Some(f) = &self.full_tables {
            s.push_str(&f.lines());
        }
        let t = &self.slot_timing;
        let sent: u64 = t.sent.iter().sum();
        if sent > 0 {
            let (on_time, late) = (t.on_time, t.late);
            let promoted: u64 = t.promoted.iter().sum();
            let slots = [on_time + t.promoted[0], late + t.promoted[1]];
            let others: [u64; 2] = core::array::from_fn(|w| t.sent[w].saturating_sub(slots[w]));
            let at = |p: f64| t.lateness_at(p).map_or("-".into(), |ms| ms.to_string());
            let _ = writeln!(
                s,
                "relays' heartbeats {sent}, without a timing / with {} / {}: slot heartbeats on time {on_time}, late {late}, become the slot's {promoted} ({} without a timing); others {} ({} with a timing); the timing {:.1} ms a relay an hour; lateness p50 / p90 / p99 / max {} / {} / {} / {} ms; on the home channel {}, late {}",
                t.sent[0], t.sent[1], t.promoted[0],
                others.iter().sum::<u64>(), others[1],
                t.added_us as f64 / 1e3 / self.relay_hours.max(1e-9),
                at(0.5), at(0.9), at(0.99), at(1.0), t.home[0], t.home[1]
            );
        }
        let a = &self.boot_airtime;
        if a.burst_us[0] + a.answer_us[0] > 0 {
            let share = |x: u64, of: u64| 100.0 * x as f64 / of.max(1) as f64;
            let _ = writeln!(
                s,
                "bursts' heartbeats {:.1} s ({:.2} % of all airtime), answers {:.1} s ({:.2} %); in the first minute {:.2} % and {:.2} % of {:.1} s",
                a.burst_us[0] as f64 / 1e6,
                share(a.burst_us[0], a.all_us[0]),
                a.answer_us[0] as f64 / 1e6,
                share(a.answer_us[0], a.all_us[0]),
                share(a.burst_us[1], a.all_us[1]),
                share(a.answer_us[1], a.all_us[1]),
                a.all_us[1] as f64 / 1e6
            );
        }
        let w = &self.store_writes;
        if w.total > 0 {
            let _ = writeln!(
                s,
                "stored state written {} times; per node and day after the settle time, relays {:.1} (most {:.1}), sleepy nodes {:.1} (most {:.1})",
                w.total, w.relays_per_day.0, w.relays_per_day.1, w.sleepy_per_day.0, w.sleepy_per_day.1
            );
        }
        if !self.neighbour_locks.none() {
            let n = &self.neighbour_locks;
            let _ = writeln!(
                s,
                "locks to frames on a neighbouring channel: {}, failed at the header {}, \
                 corrupted {}, handed to the core {}, ended otherwise {}; frames on the \
                 channel lost to them {}; heartbeats handed over rejected as sent on \
                 another channel {}",
                n.locks,
                n.header_fails,
                n.corrupted,
                n.decoded,
                n.broken,
                n.wanted_lost,
                self.heartbeats_rejected
            );
        }
        if !self.seen.none() {
            let _ = writeln!(
                s,
                "seen ACKs: {} sent, {} acted on",
                self.seen.sent, self.seen.acted
            );
        }
        let p = &self.pressure;
        if p.silent_budget + p.silent_owed + p.flaps + p.demotions > 0 {
            let a = p.answered_within;
            let _ = writeln!(
                s,
                "DATA unanswered for want of reply budget {}, for a reply owed {}; offers to A, another, A again {}; demotions {}, answered within 1.58 / 5 / 15 / 60 / 390 s / later {} / {} / {} / {} / {} / {}, not answered {}",
                p.silent_budget,
                p.silent_owed,
                p.flaps,
                p.demotions,
                a[0],
                a[1],
                a[2],
                a[3],
                a[4],
                a[5],
                p.demotions - a.iter().sum::<u64>()
            );
        }
        if p.line_waits.iter().sum::<u64>() > 0 {
            let list = |v: &[u64]| v.iter().map(u64::to_string).collect::<Vec<_>>().join(" / ");
            let _ = writeln!(
                s,
                "places in a way's line: told 1 / 2-3 / 4-7 / ... / 1024-2047 / 2048+ bans {}; spaced by under 1 / 1 / 2-3 / 4-7 / 8-15 / 16-31 / 32+ bans {}, at the cap {}",
                list(&p.line_waits),
                list(&p.line_service),
                list(&p.line_service_at_cap)
            );
        }
        if p.way_waits.iter().flatten().sum::<u64>() > 0 {
            let list = |v: &[u64]| v.iter().map(u64::to_string).collect::<Vec<_>>().join(" / ");
            let _ = writeln!(
                s,
                "wait for the way on at the gate, settled: under 0.5 / 1 / 2 / 5 / 10 / 20 / 30 / 60 / 120 / 300 / 600 s / more: taken {}; refused {}",
                list(&p.way_waits[0]),
                list(&p.way_waits[1])
            );
        }
        if let Some(held) = &self.holds.held {
            let h = &self.holds;
            let list = |v: &[u64]| {
                v.iter()
                    .skip(1)
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(" / ")
            };
            let _ = writeln!(
                s,
                "held on a neighbour after a failure: {} holds, p50 {:.2} s, p90 {:.2} s, max {:.1} s; taken at the 1st / 2nd / ... offer again {}; moved on after 1 / 2 / ... failures {}; ended by a refusal {}, seen {}, a drop {}",
                held.count,
                held.p50_ms / 1e3,
                held.p90_ms / 1e3,
                held.max_ms / 1e3,
                list(&h.taken_after),
                list(&h.moved_on_after),
                h.ended_refused,
                h.ended_seen,
                h.ended_dropped
            );
        }
        let h = &self.hop_places;
        if h.refusals > 0 {
            let _ = writeln!(
                s,
                "refused for room: {}, {} with a hop place free for another message the sender held for it; waiting after them {:.1} s, {:.1} s after those",
                h.refusals,
                h.with_place,
                h.wait_us as f64 / 1e6,
                h.wait_with_place_us as f64 / 1e6
            );
        }
        if let Some(c) = &self.research.carried {
            let walking = |v: &[bool]| v.iter().filter(|&&w| w).count();
            let far: Vec<bool> = c.far_fixes.iter().map(|f| f.2).collect();
            let to: Vec<bool> = c.carried.iter().map(|f| f.2).collect();
            let back: Vec<bool> = c.fixed.iter().map(|f| f.2).collect();
            let mut runs: Vec<f64> = c.carried.iter().map(|f| f.3).collect();
            runs.sort_by(f64::total_cmp);
            let p = |q: f64| {
                let i = ((runs.len() as f64 * q).ceil() as usize).clamp(1, runs.len().max(1)) - 1;
                runs.get(i)
                    .map_or_else(|| "-".into(), |x| format!("{x:.0}"))
            };
            let _ = writeln!(
                s,
                "carried: first far fixes {} ({} walking); turned carried {} ({} walking), after the first far fix p50 {} s p90 {} s max {} s; fixed again {} ({} walking); sleepy nodes that left an anchor for the flag {}",
                far.len(),
                walking(&far),
                to.len(),
                walking(&to),
                p(0.5),
                p(0.9),
                p(1.0),
                back.len(),
                walking(&back),
                c.anchors_left
            );
            for (k, m) in c.move_sign.iter().enumerate().filter(|(_, m)| m[0] > 0.0) {
                let _ = writeln!(
                    s,
                    "radio sign of {} relays: {} rotations, mean squared surprise {:.2}, {} said moved ({:.2} %)",
                    if k == 0 { "still" } else { "walking" },
                    m[0],
                    m[2] / m[0],
                    m[1],
                    100.0 * m[1] / m[0]
                );
            }
            if !c.relay_walks.is_empty() {
                let w = &c.relay_walks;
                let mut after: Vec<f64> = w.iter().filter_map(|x| x.2).collect();
                after.sort_by(f64::total_cmp);
                let at = |q: f64| {
                    let i = ((after.len() as f64 * q).ceil() as usize).saturating_sub(1);
                    after
                        .get(i)
                        .map_or_else(|| "-".into(), |x| format!("{x:.0}"))
                };
                let fixed_h = |battery: bool| {
                    w.iter()
                        .filter(|x| !battery || x.3)
                        .map(|x| x.2.unwrap_or(x.1).min(x.1))
                        .sum::<f64>()
                        / 3600.0
                };
                let _ = writeln!(
                    s,
                    "walks of fixed relays: {} ({} on battery); carried within the walk {}, after p50 {} s p90 {} s; walked fixed {:.2} h ({:.2} h on battery)",
                    w.len(),
                    w.iter().filter(|x| x.3).count(),
                    after.len(),
                    at(0.5),
                    at(0.9),
                    fixed_h(false),
                    fixed_h(true)
                );
            }
            for (k, h) in c.held.iter().enumerate() {
                let _ = writeln!(
                    s,
                    "held at a first far fix{}: by a flush as the holder left to turn sleepy {}, at a beat {}, to the node as a relay {}, not by the holder {} (reached otherwise {})",
                    if k == 0 { "" } else { " after a turn to fixed" },
                    h[0],
                    h[1],
                    h[2],
                    h[3] + h[4],
                    h[4]
                );
            }
            let _ = writeln!(
                s,
                "carried sleepy nodes: turned carried {}, fixed again {}; beats flagged sleepy and carried {} ({:.1} s); heartbeats for their change {} ({:.1} s); plugged in while carried {}; texts queued at a carried node {}",
                c.carried.iter().filter(|f| f.4).count(),
                c.fixed.iter().filter(|f| f.3).count(),
                c.beats.frames,
                c.beats.airtime_s,
                c.sleepy_changed.frames,
                c.sleepy_changed.airtime_s,
                c.plugged_in,
                c.queued
            );
            let p = &c.plugged_fixed;
            let mut kept: Vec<f64> = p.iter().flatten().filter(|x| x.0).map(|x| x.1).collect();
            kept.sort_by(f64::total_cmp);
            let q = |v: &[f64], f: f64| {
                let i = ((v.len() as f64 * f).ceil() as usize).saturating_sub(1);
                v.get(i).map_or_else(|| "-".into(), |x| format!("{x:.0}"))
            };
            let _ = writeln!(
                s,
                "fixed nodes plugged in: {}; first fix within a search's limit {}, of which kept the place {}, truly from it p50 {} m p90 {} m max {} m",
                p.len(),
                p.iter().flatten().count(),
                kept.len(),
                q(&kept, 0.5),
                q(&kept, 0.9),
                q(&kept, 1.0)
            );
            let d = c.delivered_by;
            let _ = writeln!(
                s,
                "delivered by the holder: in the window {}, outside it {}, by the flush {}, to the node as a relay {}; flush frames {} ({:.1} s), to a relay {} ({:.1} s)",
                d[0], d[1], d[2], d[3], c.flush.frames, c.flush.airtime_s, c.to_relay.frames, c.to_relay.airtime_s
            );
        }
        if let Some(p) = &self.research.power {
            let walking = p.switchers.iter().filter(|w| w.2).count();
            let to_sleepy = p.turns.iter().filter(|t| t.2).count();
            let h = p.held;
            let _ = writeln!(
                s,
                "power: {} nodes switch ({} with their walks); {} changes reported; turns to sleepy {}, to relay {}; after the settle time USB back while relaying on battery {}, during the flush {}; carried on battery {}",
                p.switchers.len(),
                walking,
                p.changes.len(),
                to_sleepy,
                p.turns.len() - to_sleepy,
                p.back[0],
                p.back[1],
                p.carried
            );
            let _ = writeln!(
                s,
                "held when a relay left: by the flush {}, at a beat {}, to the node as a relay {}, handed on at the turn {}, dropped by the node that held it {}, otherwise {}; heartbeats for a change {} ({:.1} s); anchors left for one that turned sleepy {}",
                h[0], h[1], h[2], h[3], h[4], h[5],
                p.changed.frames, p.changed.airtime_s,
                p.anchors_left
            );
        }
        if let Some(r) = &self.returns {
            let f = |x: Option<f64>| x.map_or_else(|| "-".into(), |x| format!("{x:.1}"));
            let _ = writeln!(
                s,
                "leaves back in reach: {}, heard by a relay {}; after s p50 {} p90 {} max {}",
                r.returned,
                r.known,
                f(r.p50_s),
                f(r.p90_s),
                f(r.max_s)
            );
        }
        let _ = writeln!(
            s,
            "\n{:>3} {:>8} {:>9} {:>9} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>6}",
            "ch",
            "frames",
            "candid.",
            "delivrd",
            "noise",
            "capture",
            "later",
            "sinr",
            "deaf",
            "halfdpx",
            "trunc",
            "busy%"
        );
        let row = |s: &mut String, label: &str, frames: u64, r: &RxCounts, busy: Option<f64>| {
            let _ = writeln!(
                s,
                "{:>3} {:>8} {:>9} {:>9} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>6}",
                label,
                frames,
                r.candidates,
                r.delivered,
                r.below_sensitivity,
                r.lost_capture,
                r.lost_to_later,
                r.sinr_fail,
                r.deaf.total(),
                r.half_duplex,
                r.truncated,
                busy.map(|b| format!("{:.1}", 100.0 * b))
                    .unwrap_or_else(|| "-".into())
            );
        };
        for c in &self.channels {
            row(
                &mut s,
                &c.channel.to_string(),
                c.tx_frames,
                &c.rx,
                c.busy_fraction,
            );
        }
        row(&mut s, "all", self.tx_frames, &self.rx, None);
        let d = &self.rx.deaf;
        let _ = writeln!(
            s,
            "deaf by reason: retune {}, cad {}, rssi {}, tx {}, corrupt {}, absent {}, duty-cycled {}; sinr of which adjacent {}",
            d.retune,
            d.cad,
            d.rssi,
            d.tx,
            d.corrupt,
            d.absent,
            d.sniff,
            self.rx.sinr_fail_adjacent
        );
        let _ = writeln!(
            s,
            "error curve against threshold: lost {} it passes, received {} it fails",
            self.rx.curve_lost_threshold_passed, self.rx.curve_received_threshold_failed
        );
        s
    }
}

fn hop_places_none(h: &HopPlaceRefusals) -> bool {
    h.refusals == 0
}

/// Seen ACKs over a run (spec "The ACK"). Fewer acted on than sent means
/// some were lost and answered again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SeenAcks {
    pub sent: u64,
    /// Seen ACKs their sender acted on.
    pub acted: u64,
}

impl SeenAcks {
    fn none(&self) -> bool {
        self.sent == 0 && self.acted == 0
    }
}

/// Messages held on a neighbour after a failed hand-over
/// (spec "Hand-over"; `metrics::Holds`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct HoldsSummary {
    /// Hand-overs taken, by the failed hand-overs to the same neighbour
    /// before them: index 0 at the first offer, index k at the k-th offer
    /// again.
    pub taken_after: Vec<u64>,
    /// Hand-overs after which the message moved on, by the failed
    /// hand-overs to the neighbour it had made.
    pub moved_on_after: Vec<u64>,
    /// Holds ended by the neighbour refusing the message.
    pub ended_refused: u64,
    /// Holds ended by the neighbour answering seen.
    pub ended_seen: u64,
    /// Holds ended by the message being dropped.
    pub ended_dropped: u64,
    /// How long the holds lasted, from the first failure to the end;
    /// `None` when nothing was held.
    pub held: Option<Held>,
}

/// How long messages were held on one neighbour.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Held {
    /// Holds that ended.
    pub count: u64,
    pub p50_ms: f64,
    pub p90_ms: f64,
    pub max_ms: f64,
    /// All of them together, seconds.
    pub total_s: f64,
}

impl HoldsSummary {
    fn of(h: &crate::metrics::Holds) -> HoldsSummary {
        let mut v = h.held_us.clone();
        v.sort_unstable();
        let ms = |p: f64| percentile(&v, p).expect("non-empty") as f64 / 1e3;
        let held = (!v.is_empty()).then(|| Held {
            count: v.len() as u64,
            p50_ms: ms(50.0),
            p90_ms: ms(90.0),
            max_ms: ms(100.0),
            total_s: v.iter().sum::<u64>() as f64 / 1e6,
        });
        HoldsSummary {
            taken_after: h.taken_after.clone(),
            moved_on_after: h.moved_on_after.clone(),
            ended_refused: h.ended_refused,
            ended_seen: h.ended_seen,
            ended_dropped: h.ended_dropped,
            held,
        }
    }
}
