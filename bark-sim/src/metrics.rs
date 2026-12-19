//! Counters, per node and per channel, with drop reasons as first-class data.
//!
//! A transmission on channel `c` reaching a node resting on `c` is a
//! *candidate* reception, and each candidate ends in exactly one
//! [`Outcome`]. Nodes resting elsewhere are not candidates: a packet sent
//! on another channel is not a loss.

use crate::phy::Deaf;
use bark_proto::radio::CHANNELS;
use bark_proto::time::Duration;
use serde::Serialize;

const NCH: usize = CHANNELS as usize;

/// How one candidate reception ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Delivered to the core as `Event::Received`.
    Delivered,
    /// Lost with receiver noise the larger part of what it faced: below
    /// sensitivity, under the threshold rule.
    BelowSensitivity,
    /// Another packet held the receiver's lock (or a stronger one stole it
    /// during the preamble).
    LostCapture,
    /// A later packet, not weaker by the harmless level, arrived past
    /// this one's preamble and broke it.
    LostToLater,
    /// Lost with interference the larger part of what it faced; `adjacent`
    /// if adjacent-channel leakage was the larger part of that.
    SinrFail {
        /// Adjacent channels dominated the interference.
        adjacent: bool,
    },
    /// The transmitter vanished mid-packet (scripted removal).
    Truncated,
    /// The receiver was not listening; [`Deaf::HalfDuplex`] is counted apart.
    Deaf(Deaf),
}

/// Deaf counters by reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DeafCounts {
    /// Retune or mode switch.
    pub retune: u64,
    /// CAD in progress.
    pub cad: u64,
    /// RSSI sample in progress.
    pub rssi: u64,
    /// TX turnaround.
    pub tx: u64,
    /// Demodulating a corrupted packet.
    pub corrupt: u64,
    /// Out of radio reach (dark leaf).
    pub absent: u64,
    /// No window of the duty-cycled receive detected it (`Action::Sniff`).
    pub sniff: u64,
}

impl DeafCounts {
    fn add(&mut self, r: Deaf) {
        match r {
            Deaf::Retune => self.retune += 1,
            Deaf::Cad => self.cad += 1,
            Deaf::Rssi => self.rssi += 1,
            Deaf::Tx => self.tx += 1,
            Deaf::Corrupt => self.corrupt += 1,
            Deaf::Absent => self.absent += 1,
            Deaf::Sniff => self.sniff += 1,
            Deaf::HalfDuplex => unreachable!("counted as half_duplex"),
        }
    }

    pub fn total(&self) -> u64 {
        self.retune + self.cad + self.rssi + self.tx + self.corrupt + self.absent + self.sniff
    }

    fn merge(&mut self, o: &DeafCounts) {
        self.retune += o.retune;
        self.cad += o.cad;
        self.rssi += o.rssi;
        self.tx += o.tx;
        self.corrupt += o.corrupt;
        self.absent += o.absent;
        self.sniff += o.sniff;
    }
}

/// Reception counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RxCounts {
    pub candidates: u64,
    pub delivered: u64,
    pub below_sensitivity: u64,
    pub lost_capture: u64,
    pub lost_to_later: u64,
    pub sinr_fail: u64,
    /// Of `sinr_fail`, those where adjacent-channel leakage dominated.
    pub sinr_fail_adjacent: u64,
    pub truncated: u64,
    pub deaf: DeafCounts,
    /// Receiver transmitting.
    pub half_duplex: u64,
    /// Locked packets the error curve lost that the threshold rule would
    /// have passed, judged against the same signal and interference.
    pub curve_lost_threshold_passed: u64,
    /// Packets the error curve delivered that the threshold rule would
    /// have lost.
    pub curve_received_threshold_failed: u64,
}

impl RxCounts {
    fn add(&mut self, o: Outcome) {
        match o {
            Outcome::Delivered => self.delivered += 1,
            Outcome::BelowSensitivity => self.below_sensitivity += 1,
            Outcome::LostCapture => self.lost_capture += 1,
            Outcome::LostToLater => self.lost_to_later += 1,
            Outcome::SinrFail { adjacent } => {
                self.sinr_fail += 1;
                self.sinr_fail_adjacent += adjacent as u64;
            }
            Outcome::Truncated => self.truncated += 1,
            Outcome::Deaf(Deaf::HalfDuplex) => self.half_duplex += 1,
            Outcome::Deaf(r) => self.deaf.add(r),
        }
    }

    /// Outcomes decided so far; equals `candidates` once nothing is in flight.
    pub fn decided(&self) -> u64 {
        self.delivered
            + self.below_sensitivity
            + self.lost_capture
            + self.lost_to_later
            + self.sinr_fail
            + self.truncated
            + self.deaf.total()
            + self.half_duplex
    }

    pub fn merge(&mut self, o: &RxCounts) {
        self.candidates += o.candidates;
        self.delivered += o.delivered;
        self.below_sensitivity += o.below_sensitivity;
        self.lost_capture += o.lost_capture;
        self.lost_to_later += o.lost_to_later;
        self.sinr_fail += o.sinr_fail;
        self.sinr_fail_adjacent += o.sinr_fail_adjacent;
        self.truncated += o.truncated;
        self.deaf.merge(&o.deaf);
        self.half_duplex += o.half_duplex;
        self.curve_lost_threshold_passed += o.curve_lost_threshold_passed;
        self.curve_received_threshold_failed += o.curve_received_threshold_failed;
    }
}

/// A node's GPS after the settle time (`gps.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct GpsCounts {
    /// Searches started while sleepy.
    pub searches: u64,
    /// Of those, searches that found a fix.
    pub fixes: u64,
    /// Of those, searches the core ended before their end: at an anchor
    /// taken (`bark_proto::gps`).
    pub ended: u64,
    /// Time the receiver ran in those searches, µs.
    pub on_us: u64,
    /// Time the node was a relay, on USB and on battery, µs.
    pub relay_us: [u64; 2],
    /// Of that time, time its receiver ran, tracking or searching, µs.
    pub relay_on_us: [u64; 2],
    /// Searches started while a relay, and those that found a fix.
    pub relay_searches: [u64; 2],
}

/// Per-node counters.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct NodeMetrics {
    pub rx: RxCounts,
    pub tx_frames: u64,
    pub airtime_us: u64,
    pub airtime_by_type: TypeAirtime,
    /// CAD excursions.
    pub cad: u64,
    /// RSSI excursions.
    pub rssi: u64,
    /// Resting-channel changes after the first `Listen`.
    pub home_moves: u64,
    /// For a sleepy node: times it took an anchor other than the one it
    /// last had (spec "Relay choice").
    pub relay_changes: u64,
    /// For a sleepy node: time its radio received duty-cycled after the
    /// settle time, µs, a frame it caught included.
    pub sniff_us: u64,
    /// Of `sniff_us`, the time from detecting the preamble of a frame it
    /// caught to the frame's end, when the radio receives in full.
    pub sniff_rx_us: u64,
    /// Time on air after the settle time, µs.
    pub settled_airtime_us: u64,
    /// Time after the settle time the node was on and sleepy, µs, and its
    /// time on air then: what a sleepy node's radio current is over.
    pub sleepy_us: u64,
    pub sleepy_airtime_us: u64,
    /// For a sleepy node: when it took an anchor after a spell without
    /// one past its first rotation, and when the spell began, s.
    pub anchored_s: Vec<(f64, f64)>,
    /// Messages originated here by the traffic model.
    pub originated: u64,
    /// `AppEvent::Message` at this node.
    pub messages_in: u64,
    pub drops: DropCounts,
    pub core: CoreCounts,
    /// For a sleepy node: its GPS searches after the settle time
    /// (`gps.rs`).
    pub gps: GpsCounts,
    /// A node's tables and bucket, sampled; `None` for a sleepy node or
    /// when not sampled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load: Option<LoadStats>,
}

/// Counts of what a core reported in its traces (`bark_proto::Trace`), and
/// of what heartbeats did to its neighbour table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CoreCounts {
    /// Home channel moves after the boot choice (spec "Channel moves").
    pub home_moves: u64,
    /// Heartbeats skipped because every listen-before-talk check was busy
    /// (spec "Heartbeat").
    pub heartbeats_skipped: u64,
    /// Heartbeats the bucket held back (spec "Duty cycle cap").
    pub heartbeats_deferred: u64,
    /// Heartbeats heard that were sent on another channel, rejected
    /// (spec "Heartbeat").
    pub heartbeats_rejected: u64,
    /// DATA this relay refused, by what it lacked (spec "Receiving DATA").
    pub refused: DropCounts,
    /// Refusals this node received, each a ban on the refuser (spec "Bans").
    pub turned_away: u64,
    /// Count-0 DATA, a sleepy node's own message, this relay answered
    /// taken (spec "Receiving DATA").
    pub fresh_taken: u64,
    /// The same, answered refused.
    pub fresh_refused: u64,
    /// Hand-overs the bucket held back (spec "Duty cycle cap").
    pub handovers_deferred: u64,
    /// Listen-before-talk give-ups on a receiver's channel
    /// (spec "Hand-over" step 2).
    pub lbt_gave_up: u64,
    /// The waits those give-ups caused before the hand-over listened
    /// again.
    pub busy_wait_us: u64,
    /// Neighbours demoted (spec "Neighbour table").
    pub demoted: u64,
    /// Rotations a sleepy node listened to check its anchor
    /// (spec "Relay choice").
    pub anchor_listens: u64,
    /// Asks of an anchor whose position the node did not know (spec
    /// "Beats").
    pub anchor_asks: u64,
    /// Messages a sleepy node took from this node as their holder.
    pub delivered: u64,
    /// Messages a neighbour took: sent on or returned to the parent
    /// (spec "Next hop", "Return to parent").
    pub handed_over: u64,
    /// Of those, returned to the parent (spec "Return to parent").
    pub returned: u64,
    /// Of the forwards, the first hand-over at the message's origin, count 1
    /// (spec "Hop count").
    pub originated_out: u64,
    /// Hand-overs to a neighbour whose every attempt went unanswered
    /// (spec "Hand-over" step 6).
    pub failed: u64,
    /// Of those, whose receiver had the message by then, most likely
    /// because only its ACKs were lost.
    pub failed_taken: u64,
    /// Of the failed, those after which the message moved on to its next
    /// candidate, or a return was dropped, instead of waiting for the
    /// neighbour's ban (spec "Next hop").
    pub moved_on: u64,
    /// Of those, whose receiver had the message: a copy left searching
    /// on its own, the split the storm is made of.
    pub moved_on_taken: u64,
    /// Copies of a message answered that were not retransmissions and
    /// came from no neighbour this node had handed the message to
    /// (spec "Receiving DATA" cases 4 to 6): a split's second copy, or the
    /// search coming back by another way.
    pub copies: u64,
    /// Of those, merged with a copy held here (case 4).
    pub merged: u64,
    /// Of those, answered seen: this node held none, and the copy stayed
    /// with its sender (case 6).
    pub seen: u64,
    /// Seen ACKs this node acted on: the receiver of its hand-over had
    /// the record and no copy, and this node went on (spec "The ACK").
    pub seen_acted: u64,
    /// Returns taken from a neighbour this node handed the message to.
    pub returns_in: u64,
    /// Deliveries to a sleepy node whose every attempt went unanswered
    /// (spec "Delivery").
    pub deliveries_failed: u64,
    /// Deliveries whose node had stopped listening when their hand-over
    /// would have started (spec "Delivery queue").
    pub deliveries_late: u64,
    /// Heartbeats from a node not in its full neighbour table: given a
    /// place, then turned away ([`FullTables`]).
    pub full_table: [u64; 2],
}

/// Heartbeats from a node not in a full neighbour table, a burst's not
/// counted, over the whole run (spec "Neighbour table", eviction): by
/// where heard, at a node not sleepy then at a sleepy one; by the
/// newcomer's kind ([`FullTables::kind`]); places given by each step, in
/// the order of `bark_proto::tables::neighbours::GaveWay`'s steps, then to
/// a sleepy node's own anchor, then turned away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FullTables {
    pub heard: [[[u64; 6]; 4]; 2],
}

impl FullTables {
    /// The newcomer kinds, in the order of their index.
    pub const KINDS: [&'static str; 4] = [
        "relays that hold mail",
        "carried relays",
        "sleepy nodes in anchorless mode",
        "sleepy nodes with an anchor",
    ];

    /// The index of a newcomer's kind by its heartbeat's flags.
    pub fn kind(sleepy: bool, anchorless: bool, carried: bool) -> usize {
        match (sleepy, anchorless, carried) {
            (false, _, false) => 0,
            (false, _, true) => 1,
            (true, true, _) => 2,
            (true, false, _) => 3,
        }
    }

    /// The column of a place given by `step`.
    pub fn step(step: bark_proto::tables::neighbours::GaveWay) -> usize {
        use bark_proto::tables::neighbours::GaveWay;
        match step {
            GaveWay::Demoted => 0,
            GaveWay::Silent => 1,
            GaveWay::Sleepy => 2,
            GaveWay::Far => 3,
            GaveWay::Anchor => 4,
        }
    }

    /// The column of a newcomer turned away.
    pub const TURNED_AWAY: usize = 5;

    /// The kind of a sleepy node with an anchor, which takes only a free
    /// place: its places by step stay 0.
    pub const ANCHORED: usize = 3;
}

/// The kind of a frame [`Addressed`] follows, its first index. The
/// numbers are the indices, which the outputs print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddrKind {
    /// DATA from a relay.
    RelayData = 0,
    /// An ACK from a relay.
    RelayAck = 1,
    /// DATA from a sleepy node.
    SleepyData = 2,
    /// A sleepy node's beat at its anchor.
    Beat = 3,
}

impl AddrKind {
    pub const N: usize = 4;
}

/// What became of a frame addressed to a node, [`Addressed`]'s second
/// index: received, or lost in the state its receiver was in when the
/// frame started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddrFate {
    Received = 0,
    /// Listening and free.
    Free = 1,
    /// Receiving another frame.
    Receiving = 2,
    /// Deaf on the channel: checking, transmitting, retuning.
    Deaf = 3,
    /// On another channel.
    OffChannel = 4,
}

impl AddrFate {
    pub const N: usize = 5;
}

/// What a frame lost at the node it was addressed to met, the last index
/// of [`Addressed::lost_how`]: noise was the larger part of what it
/// faced, or else the strongest frame on the air at the receiver while it
/// was lost was the one named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LostHow {
    Noise = 0,
    /// A DATA addressed to that receiver from a sender the later of the
    /// two senders could not hear (its link from the earlier one, in the
    /// link table, below sensitivity: a hidden pair). Links with a walker
    /// are not in the table, so such a pair counts as hidden.
    HiddenData = 1,
    /// A DATA to another node.
    OtherData = 2,
    Ack = 3,
    /// A relay's heartbeat.
    Heartbeat = 4,
    /// A sleepy node's beat.
    Beat = 5,
    /// None of these: the receiver deaf after a frame it lost past its
    /// header, which the fates count as free, adjacent-channel leakage, or
    /// an interferer.
    Other = 6,
    /// A DATA addressed to that receiver from a sender the later sender
    /// could hear.
    HeardData = 7,
}

impl LostHow {
    pub const N: usize = 8;

    /// How a frame lost to `o` is classed, where `met` classes the
    /// strongest frame it met.
    pub fn of(o: Outcome, met: LostHow) -> LostHow {
        match o {
            Outcome::BelowSensitivity => LostHow::Noise,
            Outcome::LostCapture | Outcome::LostToLater | Outcome::SinrFail { .. } => met,
            _ => LostHow::Other,
        }
    }
}

/// The answer to a DATA a relay received, [`Addressed::replies`]'s
/// second index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// An ACK that takes it.
    Taken = 0,
    /// One that refuses it.
    Refused = 1,
    /// Either, started later than the ACK timeout after the frame's end.
    Late = 2,
    None = 3,
}

impl Reply {
    pub const N: usize = 4;
}

/// What became of frames addressed to one node that is not sleepy, by
/// what that node was doing when the frame started: `[kind][fate]`, by
/// [`AddrKind`] and [`AddrFate`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Addressed {
    pub counts: [[u64; AddrFate::N]; AddrKind::N],
    /// Of `counts`, the frames during which a sleepy node's heartbeat was
    /// on the air at the receiver: a presence frame sent at a time its
    /// sender chose is a hidden-terminal risk.
    pub with_beat: [[u64; AddrFate::N]; AddrKind::N],
    /// The same for the heartbeat of a node that is not sleepy.
    pub with_heartbeat: [[u64; AddrFate::N]; AddrKind::N],
    /// Of `counts`, the frames lost, `[kind][fate][how]`, by [`LostHow`].
    pub lost_how: [[[u64; LostHow::N]; AddrFate::N]; AddrKind::N],
    /// Of `lost_how`, `[kind][fate]`, the frames a later frame broke by
    /// arriving past their preamble no weaker than the harmless level
    /// (`Outcome::LostToLater`); counted under that frame's class.
    pub lost_to_later: [[u64; AddrFate::N]; AddrKind::N],
    /// A relay's heartbeats in their slots after the settle time, by how
    /// far behind its slot grid each started, in its own clock: 40 ms
    /// bins, the last holding 960 ms and more. The grid is the earliest
    /// phase seen (`addressed.rs`).
    pub heartbeat_late: [u64; 25],
    /// Of the DATA frames received, `[relay's, leaf's][answer]`, by
    /// [`Reply`].
    pub replies: [[u64; Reply::N]; 2],
    /// Refusing ACKs by the wait they ask for, in bans: 0, 1, 2–3, 4–7 and
    /// so on doubling, 64 and more.
    pub refusal_steps: [u64; 8],
    /// The same, by the count of the refused DATA: 0 (fresh work), 1,
    /// 2–3, 4 and more.
    pub refusal_by_hops: [[u64; 8]; 4],
}

/// Refusals of a relay's DATA for want of room (spec "Receiving DATA"),
/// and whether the refuser then had a free hop place at a count another
/// of the sender's queued messages for it had: whether naming the lowest
/// count it would take could have let the sender offer that one instead.
/// Waiting is from each refusal to the refused message's next DATA from
/// that sender.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct HopPlaceRefusals {
    /// Refusals of a relay's DATA for its bucket or a full room.
    pub refusals: u64,
    /// Of those, with a hop place free for another message the sender held
    /// for the refuser.
    pub with_place: u64,
    pub wait_us: u64,
    /// Of that, after those with a hop place free.
    pub wait_with_place_us: u64,
}

/// DATA a relay received for a message whose record had made way for
/// another (spec "Message records"), so the relay takes it for new.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RecordsLost {
    pub packets: u64,
    /// The tag of each such packet's message.
    pub tags: Vec<u32>,
}

/// The sleepy nodes' counters summed, for the series (`Sim::series_on`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct LeafSums {
    /// Sleepy nodes in reach (not dark).
    pub present: u64,
    /// Sleepy nodes with an anchor.
    pub attached: u64,
    /// Sleepy nodes holding a message.
    pub holding: u64,
    /// Sleepy nodes whose application waits to hand one over.
    pub waiting: u64,
    pub tx_frames: u64,
    pub airtime_by_type: TypeAirtime,
    /// Anchor changes.
    pub relay_changes: u64,
    pub messages_in: u64,
}

impl LeafSums {
    pub fn add(
        &mut self,
        m: &NodeMetrics,
        attached: bool,
        holding: bool,
        waiting: bool,
        present: bool,
    ) {
        self.present += present as u64;
        self.attached += attached as u64;
        self.holding += holding as u64;
        self.waiting += waiting as u64;
        self.tx_frames += m.tx_frames;
        let (a, b) = (&mut self.airtime_by_type, &m.airtime_by_type);
        a.heartbeat_us += b.heartbeat_us;
        a.beat_us += b.beat_us;
        a.reach_us += b.reach_us;
        a.anchorless_us += b.anchorless_us;
        a.answer_us += b.answer_us;
        a.long_data_us += b.long_data_us;
        a.to_dst_us += b.to_dst_us;
        a.ack_us += b.ack_us;
        a.data_us += b.data_us;
        a.update_us += b.update_us;
        a.notice_us += b.notice_us;
        a.other_us += b.other_us;
        self.relay_changes += m.relay_changes;
        self.messages_in += m.messages_in;
    }
}

/// A relay's load, sampled at the metrics cadence: the bucket, the queues
/// and the tables (`bark_proto::Load`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct LoadStats {
    /// Samples taken while running (after the first rotation).
    pub samples: u64,
    /// Samples at the cap: the bucket held less than the reply reserve and
    /// one full frame, so the relay could take no full frame of new work.
    pub at_cap: u64,
    /// Samples below the reply reserve: only heartbeats and replies go.
    pub below_reserve: u64,
    /// Samples with a hand-over under way (`Node::handing_over`).
    pub handing_over: u64,
    /// Runs of consecutive samples at the cap.
    pub cap_episodes: u64,
    /// The longest such run, samples.
    pub longest_cap: u64,
    #[serde(skip)]
    pub cap_run: u64,
    /// Bucket content, then each queue's and table's length: largest, and
    /// summed over samples.
    pub bucket_sum_us: u64,
    pub send_queue_max: u64,
    pub send_queue_sum: u64,
    pub delivery_max: u64,
    pub delivery_sum: u64,
    pub neighbours_max: u64,
    pub neighbours_sum: u64,
    /// Samples with the neighbour table full.
    pub neighbours_full: u64,
    /// The heard table.
    pub leaves_max: u64,
    pub leaves_sum: u64,
}

impl LoadStats {
    /// Add one sample. `cap` is the bucket content below which the
    /// relay is at the cap, `reserve` the reply reserve.
    pub fn add(
        &mut self,
        l: &bark_proto::Load,
        cap: bark_proto::Duration,
        reserve: bark_proto::Duration,
        full_table: usize,
    ) {
        self.samples += 1;
        if l.bucket < cap {
            self.at_cap += 1;
            if self.cap_run == 0 {
                self.cap_episodes += 1;
            }
            self.cap_run += 1;
            self.longest_cap = self.longest_cap.max(self.cap_run);
        } else {
            self.cap_run = 0;
        }
        self.below_reserve += u64::from(l.bucket < reserve);
        self.bucket_sum_us += l.bucket.as_micros();
        let (sq, dq, nb, lv) = (
            l.send_queue as u64,
            l.delivery_queue as u64,
            l.neighbours as u64,
            l.heard as u64,
        );
        self.send_queue_max = self.send_queue_max.max(sq);
        self.send_queue_sum += sq;
        self.delivery_max = self.delivery_max.max(dq);
        self.delivery_sum += dq;
        self.neighbours_max = self.neighbours_max.max(nb);
        self.neighbours_sum += nb;
        self.neighbours_full += u64::from(l.neighbours >= full_table);
        self.leaves_max = self.leaves_max.max(lv);
        self.leaves_sum += lv;
    }
}

/// Why a node dropped a message, as `Trace::Dropped` reports it, or refused
/// one, as `Trace::Refused` does. The protocol sends no failure notice, so a
/// loss is visible only where it happened.
pub use bark_proto::{DropReason, Refused};

/// `DropCounts`, its counter per reason and its methods, from one list
/// of the reasons.
macro_rules! drop_counts {
    ($($(#[$attr:meta])* $field:ident,)*) => {
        /// Counters by reason, of messages dropped or of DATA refused.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
        pub struct DropCounts {
            $($(#[$attr])* pub $field: u64,)*
        }

        impl DropCounts {
            /// The number of reasons.
            pub const N: usize = [$(stringify!($field),)*].len();


            /// Every counter with its name, as in the JSON output.
            pub fn fields(&self) -> [(&'static str, u64); Self::N] {
                [$((stringify!($field), self.$field),)*]
            }

            /// These counts less `other`'s, counter by counter.
            pub fn minus(&self, other: &DropCounts) -> DropCounts {
                DropCounts {
                    $($field: self.$field.saturating_sub(other.$field),)*
                }
            }
        }
    };
}

drop_counts! {
    /// Mail handed on when its node turned sleepy, with no neighbour left
    /// there (spec "Sleepy nodes", "Return to parent").
    no_route,
    /// The hop cap (spec "Hop count").
    hop_cap,
    /// The wrong-hop cap (spec "Hop count"); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    wrong_hop_cap,
    /// No place for its record (spec "Message records").
    no_record,
    /// The send queue was full (spec "Send queue").
    send_queue_full,
    /// The duty-cycle budget (spec "Duty cycle cap").
    budget,
    /// Fresh work refused while every way on was banned
    /// (spec "Receiving DATA").
    banned,
    /// Refused while another message here went to the same next hop
    /// (spec "Receiving DATA"); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    same_hop,
    /// The return to the parent failed (spec "Return to parent").
    return_failed,
    /// The parent answered the return seen (spec "Return to parent");
    /// left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    return_seen,
    /// A return to a sleepy parent found no place in the delivery queue
    /// (spec "Return to parent"); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    return_no_place,
    /// A return's sleepy parent was no longer heard
    /// (spec "Return to parent"); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    return_unheard,
    /// A return the flush of a relay turning sleepy did not deliver
    /// (spec "Return to parent"); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    return_not_flushed,
    /// A held return gave its place up to a message for a node
    /// (spec "Delivery queue"); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    return_evicted,
    /// A notice gave its place up to a packet that had none (spec
    /// "Notices", Giving its place); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    notice_gave_place,
    /// The delivery TTL ran out (spec "Delivery queue").
    queue_expired,
    /// The delivery queue was full (spec "Delivery queue").
    delivery_full,
    /// For a node whose application takes no messages (spec "Receiving
    /// DATA"); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    takes_no_messages,
    /// The payload was too long (spec "Packet formats").
    payload_too_long,
    /// The application's message given back to it, for the why the
    /// application's counters tell (spec "Addresses").
    given_back,
    /// Received and not taken because the ACK that takes it could not go
    /// out (spec "The ACK"); left out where none was.
    #[serde(skip_serializing_if = "is_zero")]
    unanswered,
}

impl DropCounts {
    /// Count a message dropped. One an ACK took that found its place gone
    /// counts under what took the place.
    pub fn add(&mut self, r: DropReason) {
        let c = match r {
            DropReason::NoRoute => &mut self.no_route,
            DropReason::HopCap => &mut self.hop_cap,
            DropReason::WrongHopCap => &mut self.wrong_hop_cap,
            DropReason::NoRecord => &mut self.no_record,
            DropReason::SendQueueFull => &mut self.send_queue_full,
            DropReason::ReturnFailed => &mut self.return_failed,
            DropReason::ReturnSeen => &mut self.return_seen,
            DropReason::ReturnNoPlace => &mut self.return_no_place,
            DropReason::ReturnUnheard => &mut self.return_unheard,
            DropReason::ReturnEvicted => &mut self.return_evicted,
            DropReason::NoticeGavePlace => &mut self.notice_gave_place,
            DropReason::ReturnNotFlushed => &mut self.return_not_flushed,
            DropReason::QueueExpired => &mut self.queue_expired,
            DropReason::DeliveryFull => &mut self.delivery_full,
            DropReason::PayloadTooLong => &mut self.payload_too_long,
            DropReason::GivenBack => &mut self.given_back,
            DropReason::NoPlaceLeft(r) => return self.add_refused(r),
        };
        *c += 1;
    }

    /// Count a DATA refused.
    pub fn add_refused(&mut self, r: Refused) {
        let c = match r {
            Refused::NoRecord => &mut self.no_record,
            Refused::SendQueueFull => &mut self.send_queue_full,
            Refused::Budget => &mut self.budget,
            Refused::Banned => &mut self.banned,
            Refused::SameHop => &mut self.same_hop,
            Refused::DeliveryFull => &mut self.delivery_full,
            Refused::TakesNoMessages => &mut self.takes_no_messages,
            Refused::Unanswered => &mut self.unanswered,
        };
        *c += 1;
    }
}

/// What became of the returns to sleepy parents
/// (spec "Return to parent"): each is in one of these, those `held` in
/// one of the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SleepyReturns {
    /// Dropped before a place: no place in the delivery queue.
    pub no_place: u64,
    /// Dropped before a place: no holder for the window it needs.
    pub unheard: u64,
    /// Held in a holder's delivery queue; of those:
    pub held: u64,
    /// taken by the parent;
    pub taken: u64,
    /// gave their place up to a message for a node, stale or not;
    pub evicted: u64,
    /// not delivered by the flush of a holder turning sleepy;
    pub not_flushed: u64,
    /// held when the holder rebooted into a new image and not put back
    /// after it, which should not happen;
    pub rebooted: u64,
    /// at a count cap when they went;
    pub capped: u64,
    /// dropped otherwise;
    pub other: u64,
    /// lost with a holder that went off;
    pub lost: u64,
    /// still held at the end.
    pub at_end: u64,
}

impl SleepyReturns {
    /// The held ones' fates, summed, which equal `held`.
    pub fn held_fates(&self) -> u64 {
        self.taken
            + self.evicted
            + self.not_flushed
            + self.rebooted
            + self.capped
            + self.other
            + self.lost
            + self.at_end
    }
}

/// Counters by why a message was given back to its application
/// (spec "Sending", Given back).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WhyCounts {
    pub busy: u64,
    pub no_neighbour: u64,
    pub no_way: u64,
}

impl WhyCounts {
    pub fn add(&mut self, why: bark_proto::Why) {
        use bark_proto::Why;
        *match why {
            Why::Busy => &mut self.busy,
            Why::NoNeighbour => &mut self.no_neighbour,
            Why::NoWay => &mut self.no_way,
        } += 1;
    }

    pub fn total(&self) -> u64 {
        self.busy + self.no_neighbour + self.no_way
    }
}

/// Whether a counter is zero: counters of what only some scenarios do are
/// left out of the others' output.
pub(crate) fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl DropCounts {
    /// The counters that are not zero, with their names.
    pub fn nonzero(&self) -> Vec<(&'static str, u64)> {
        self.fields().into_iter().filter(|&(_, n)| n > 0).collect()
    }

    pub fn total(&self) -> u64 {
        self.fields().iter().map(|&(_, n)| n).sum::<u64>()
    }
}

/// Per-channel counters.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ChannelMetrics {
    pub rx: RxCounts,
    pub tx_frames: u64,
    pub airtime_us: u64,
    pub airtime_by_type: TypeAirtime,
}

/// Time on air by packet type (spec "Packet formats"), µs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TypeAirtime {
    /// HEARTBEAT of a node that is not sleepy, with the short preamble:
    /// in its slot, of its burst, or its answer to one.
    pub heartbeat_us: u64,
    /// HEARTBEAT of a sleepy node with the short preamble: a beat, or one
    /// of its burst, with an anchor or without.
    pub beat_us: u64,
    /// HEARTBEAT of a sleepy node with an anchor, with the long preamble,
    /// to its anchorless neighbours (spec "Beats").
    pub reach_us: u64,
    /// HEARTBEAT of a sleepy node without an anchor, with the long
    /// preamble.
    pub anchorless_us: u64,
    /// HEARTBEAT of a relay answering a sleepy node without an anchor,
    /// with the long preamble.
    pub answer_us: u64,
    pub ack_us: u64,
    pub data_us: u64,
    /// Of `data_us`, DATA with the long preamble, to a sleepy node
    /// receiving duty-cycled.
    pub long_data_us: u64,
    /// Of `data_us`, DATA to the node it is addressed to: a delivery by
    /// its holder (spec "Delivery"), or the last hop to a relay.
    pub to_dst_us: u64,
    /// The update's frames (spec "Updates over the mesh").
    pub update_us: u64,
    /// NOTICE frames (spec "Notices"); their ACKs are in `ack_us`.
    pub notice_us: u64,
    /// Anything else: a status asked or told, which no scenario asks
    /// for, or a scripted test signal.
    pub other_us: u64,
}

impl TypeAirtime {
    /// Count `us` against the type of `p`, sent with `preamble` symbols.
    pub fn add(&mut self, p: Option<&bark_proto::wire::Packet<'_>>, preamble: u16, us: u64) {
        use bark_proto::wire::Packet;
        let long = preamble >= bark_proto::sniff::LONG_PREAMBLE_SYMBOLS;
        let c = match p {
            Some(Packet::Heartbeat(h)) if h.anchorless() && h.sleepy() && long => {
                &mut self.anchorless_us
            }
            Some(Packet::Heartbeat(h)) if h.sleepy() && long => &mut self.reach_us,
            Some(Packet::Heartbeat(h)) if h.sleepy() => &mut self.beat_us,
            Some(Packet::Heartbeat(_)) if long => &mut self.answer_us,
            Some(Packet::Heartbeat(_)) => &mut self.heartbeat_us,
            Some(Packet::Ack(_)) => &mut self.ack_us,
            Some(Packet::Data(d)) => {
                if long {
                    self.long_data_us += us;
                }
                if d.dst_hop == d.dst_id {
                    self.to_dst_us += us;
                }
                &mut self.data_us
            }
            Some(Packet::Update(_)) => &mut self.update_us,
            Some(Packet::Notice(_)) => &mut self.notice_us,
            Some(Packet::Status(_)) | None => &mut self.other_us,
        };
        *c += us;
    }
}

/// Application-level counters, matched through a tag the traffic model
/// writes into each payload. Delivery is known only from
/// `AppEvent::Message` at the destination: the protocol reports nothing
/// back.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AppMetrics {
    /// Messages the traffic model had for a core to send.
    pub originated: u64,
    /// Of those, ones the core did not take the moment they were due, so
    /// the application waited (`Core::accepts_send`).
    pub waited: u64,
    pub longest_wait_us: u64,
    /// Messages the traffic model did not send because its application
    /// still waited with the previous one.
    pub skipped: u64,
    /// Distinct messages that reached their destination's application.
    pub delivered: u64,
    /// Further copies of already delivered messages.
    pub duplicates: u64,
    /// Messages that reached a node other than their destination.
    pub misdelivered: u64,
    /// Pairs of messages with one ID, not one long ID (spec "Packet
    /// formats"). An ACK carries only the ID, so the ACK frames of either
    /// are booked to the later (`MsgTags::of_wire`).
    pub id_pairs: u64,
    /// Messages the traffic model did not send because their destination
    /// leaf had never attached, so no sender could know its address
    /// (spec "Addresses").
    pub unaddressed: u64,
    /// Drops reported by cores, by reason (events, not messages: two
    /// copies of one message may be dropped in two places).
    pub drops: DropCounts,
    /// Messages given back to their applications, by why (events: one
    /// message may come back more than once; spec "Addresses").
    pub given_back: WhyCounts,
    /// Returns to a sleepy parent (spec "Return to parent").
    pub returns: SleepyReturns,
    /// Replies of a mailbox given back as no way, which it drops
    /// (spec "Mailbox").
    pub replies_no_way: u64,
    /// Origination to destination application, µs, in arrival order.
    #[serde(skip)]
    pub latencies_us: Vec<u64>,
}

/// Airtime, µs, over the whole run and in its first [`BOOT_MINUTE`]: of
/// the heartbeats of bursts, at boot, after the button turned a node
/// relay, or asked for by the application (`Trace::Burst`), of relays'
/// answers to them and to nodes in anchorless mode (`Trace::Answer`), and
/// of everything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BootAirtime {
    pub burst_us: [u64; 2],
    pub answer_us: [u64; 2],
    pub all_us: [u64; 2],
}

impl BootAirtime {
    /// Count `us` of airtime that began at `at`, of a frame that is part of
    /// a burst, an answer, or neither.
    pub fn add(&mut self, at: bark_proto::Instant, burst: bool, answer: bool, us: u64) {
        let first = at < bark_proto::Instant::ZERO + BOOT_MINUTE;
        for k in [0, 1] {
            if k == 1 && !first {
                break;
            }
            self.all_us[k] += us;
            self.burst_us[k] += if burst { us } else { 0 };
            self.answer_us[k] += if answer { us } else { 0 };
        }
    }
}

/// What relays' heartbeats say of their slots (spec "Heartbeat", slots),
/// after the settle time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SlotTiming {
    /// Relays' heartbeats but a burst's, without a timing and with.
    pub sent: [u64; 2],
    /// Of them, slot heartbeats (`Trace::SlotHeartbeat`): on time, which
    /// carry no timing; late, which carry one; and other heartbeats that
    /// became the slot's, without a timing and with.
    pub on_time: u64,
    pub late: u64,
    pub promoted: [u64; 2],
    /// The airtime the timing added to them, µs.
    pub added_us: u64,
    /// Slot heartbeats by how late they started after their slot, in
    /// whole ms; the last counts every one later.
    pub lateness_ms: Vec<u64>,
    /// Slot heartbeats on their sender's home channel: all, and late, after
    /// which no run of pieces follows (spec "Updates over the mesh").
    pub home: [u64; 2],
    /// Slot heartbeats with a timing past the lateness, which none may be
    /// (`bark_proto::node::heartbeat_lag`), and the latest start after its
    /// slot of any with a timing, µs.
    pub past_lateness: u64,
    pub latest_timed_us: u64,
}

/// `SlotTiming::lateness_ms`'s bins: past the lateness
/// (`bark_proto::node::heartbeat_lag`), with room for a heartbeat held
/// behind another.
pub const LATENESS_MS: usize = 2000;

impl SlotTiming {
    /// A slot heartbeat `late` after its slot, with `timing`, another
    /// heartbeat become the slot's if `promoted`, on its sender's home if
    /// `home`, from a sender whose lateness is `lag`.
    pub fn slot(
        &mut self,
        late: bark_proto::Duration,
        timing: Option<u16>,
        promoted: bool,
        home: bool,
        lag: bark_proto::Duration,
    ) {
        match (promoted, timing) {
            (true, _) => self.promoted[usize::from(timing.is_some())] += 1,
            (false, None) => self.on_time += 1,
            (false, Some(_)) => self.late += 1,
        }
        if self.lateness_ms.is_empty() {
            self.lateness_ms = vec![0; LATENESS_MS];
        }
        let ms = (late.as_micros() / 1000).min(LATENESS_MS as u64 - 1);
        self.lateness_ms[ms as usize] += 1;
        if home {
            self.home[0] += 1;
            self.home[1] += u64::from(timing.is_some());
        }
        if timing.is_some() {
            self.past_lateness += u64::from(late > lag);
            self.latest_timed_us = self.latest_timed_us.max(late.as_micros());
        }
    }

    /// Slot heartbeats sent with a timing, late or become the slot's.
    pub fn timed(&self) -> u64 {
        self.late + self.promoted[1]
    }

    /// The lateness in ms below which a share `p` of slot heartbeats
    /// started.
    pub fn lateness_at(&self, p: f64) -> Option<usize> {
        let all: u64 = self.lateness_ms.iter().sum();
        let want = (p * all as f64).ceil() as u64;
        let mut seen = 0;
        self.lateness_ms.iter().position(|&n| {
            seen += n;
            all > 0 && seen >= want.max(1)
        })
    }
}

/// The start of a run in which the heartbeats of nodes switched on
/// together are followed (`Metrics::boot_heartbeats`): a minute covers the
/// first rotation's quick heartbeats and their answers.
pub const BOOT_MINUTE: bark_proto::Duration = bark_proto::Duration::from_secs(60);

/// Heartbeats of nodes that are not sleepy, after the settle time, at the
/// nodes listening on their channel: how many arrived, and how many were
/// lost with another heartbeat on the air there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct HeartbeatFates {
    /// Receivers alive, in reach, awake, resting on the heartbeat's
    /// channel, and reached above sensitivity on average.
    pub candidates: u64,
    /// Of those, ones that received it.
    pub received: u64,
    /// Of the others, ones with another heartbeat on the air there.
    pub lost_with_heartbeat: u64,
    /// Of the others, by why: to another frame (capture, a later frame or
    /// symbol errors); to a receiver deaf, retuning, checking, sending or
    /// locked to another frame's garbage; and below sensitivity.
    pub lost_collided: u64,
    /// See `lost_collided`.
    pub lost_deaf: u64,
    /// See `lost_collided`.
    pub lost_weak: u64,
}

/// What became of a DATA addressed to a sleepy node, the index of
/// [`SleepMetrics::to_sleepy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToSleepyFate {
    Received = 0,
    /// Sent while the node could not hear it.
    Unheard = 1,
    /// Lost otherwise.
    Lost = 2,
}

impl ToSleepyFate {
    pub const N: usize = 3;
}

/// The causes of a sleepy node's change of anchor, as the review of
/// 2026-12-08 split them (`Sim::anchor_cause`), first to apply.
pub const ANCHOR_CAUSES: [&str; 8] = [
    "no place",
    "walking",
    "walker stopped",
    "old anchor sleepy, carried or off",
    "first choice",
    "after dark",
    "after missed heartbeats",
    "margin switch",
];

/// What sleepy nodes do and what is sent to them, counted after the
/// settle time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SleepMetrics {
    /// DATA addressed to a sleepy node, by [`ToSleepyFate`].
    pub to_sleepy: [u64; ToSleepyFate::N],
    /// DATA sent to a sleepy node receiving duty-cycled with a short
    /// preamble: by its anchor, and by any other node; and whether it had
    /// been so under 5 s or longer.
    pub to_deaf: [[u64; 2]; 2],
    /// DATA with the long preamble to a sleepy node with an anchor that
    /// is the message's destination: frames and their airtime, µs; from
    /// its anchor, and from any other node.
    pub long_to_node: [[u64; 2]; 2],
    /// Changes of a sleepy node's anchor.
    pub anchor_changes: u64,
    /// The same by cause, [`ANCHOR_CAUSES`] in order.
    pub anchor_changes_by: [u64; ANCHOR_CAUSES.len()],
    /// Messages a holder dropped at the end of the delivery TTL: held by
    /// the node's anchor while the node was in reach, by its anchor while
    /// it was dark, by a node that was no longer its anchor.
    pub queue_expired: [u64; 3],
    pub samples: u64,
    /// Summed over the samples, sleepy nodes with an anchor; of those,
    /// ones on another channel than their anchor's home, and ones their
    /// anchor does not have in its heard table.
    pub anchored: u64,
    /// See `anchored`.
    pub off_channel: u64,
    /// See `anchored`.
    pub unheard: u64,
    /// Deliveries that left their holder's send queue to wait for the
    /// node's next beat (`Trace::DeliveryWaits`), by the window they went
    /// in, [`AFTER_BEAT`] or [`AFTER_TAKE`], and by what became of the
    /// first DATA of their hand-over, a [`FirstTry`].
    pub waited: [[u64; FIRST_TRIES]; 2],
    /// Windows a sleeping node woke for its anchor's heartbeat in
    /// (`Trace::AnchorWatch`): with the heartbeat, and without it.
    pub watches: [u64; 2],
    /// Time the node listened in them, µs.
    pub watch_listen_us: u64,
    /// Heartbeats heard in them that started before the time expected,
    /// and how early the earliest was, µs, negative; 0 if none was.
    pub watch_early: u64,
    /// See `watch_early`.
    pub watch_earliest_us: i64,
    /// Heartbeats of its anchor that reached a sleepy node on its channel
    /// above sensitivity on average: with its radio on throughout, and
    /// with it receiving duty-cycled at the start or the end.
    pub anchor_beats: [u64; 2],
    /// Stops and walks walkers began (`walk.rs`).
    pub walks: [u64; 2],
    /// Checks of the anchor a GPS fix started: the node had moved too far
    /// from where it chose (spec "Relay choice").
    pub fix_listens: u64,
    /// Asks of an anchor whose position the node did not know (spec
    /// "Beats").
    pub anchor_asks: u64,
    /// The nodes that asked so at least once.
    pub anchor_askers: u64,
    /// The first answers from the anchor after an ask: taken as the node's
    /// address, and not.
    pub anchor_told: [u64; 2],
    /// Answers taken: how many, and the time from each node's boot to its
    /// answer, µs, summed and the longest.
    pub addressed: [u64; 3],
}

/// `SleepMetrics::waited`: the window after the node's beat.
pub const AFTER_BEAT: usize = 0;
/// `SleepMetrics::waited`: the window after a message the node took.
pub const AFTER_TAKE: usize = 1;

/// What became of the first DATA of a delivery's hand-over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstTry {
    /// The node stopped listening before the hand-over started.
    NotStarted,
    /// It started, but no DATA went on the air: the channel stayed busy.
    NotSent,
    /// It reached the node receiving duty-cycled, with a short preamble.
    Deaf,
    /// The node was out of reach (dark or gone).
    Absent,
    /// It reached the node below sensitivity.
    Weak,
    /// Another frame at the node took the receiver or broke it.
    Collided,
    /// The node's radio was busy: retuning, checking a channel or sending.
    Busy,
    /// It did not reach the node where it listened: another channel, or
    /// out of range.
    Unheard,
    /// The node received it; its answers were lost.
    Received,
}

/// The number of [`FirstTry`] cases.
pub const FIRST_TRIES: usize = 9;

/// How soon the network learns that a dark sleepy node is back
/// (spec "Delivery queue"): from the moment it is in reach again to the
/// first beat of it its anchor, or any node if it has none, receives.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LeafReturns {
    /// Leaves that came back into reach.
    pub returned: u64,
    /// Of those, ones a relay heard from before they went dark again or
    /// the run ended.
    pub known: u64,
    /// Back in reach to known, µs, in order.
    #[serde(skip)]
    pub latencies_us: Vec<u64>,
}

/// Busy-time tracker for one observer node: the time the in-channel
/// power there, adjacent leakage included, exceeds the noise floor by the
/// busy threshold. The ground truth the core's sampled estimate
/// approximates.
#[derive(Clone, Debug, Default)]
pub struct Observer {
    pub node: u32,
    pub busy: [bool; NCH],
    /// Since when `busy` holds, µs.
    pub since: [u64; NCH],
    pub total_us: [u64; NCH],
    /// `total_us` at the last sample.
    pub at_sample_us: [u64; NCH],
}

impl Observer {
    /// Set channel `c` busy or idle at `now_us`.
    pub fn set(&mut self, c: usize, busy: bool, now_us: u64) {
        if self.busy[c] == busy {
            return;
        }
        if self.busy[c] {
            self.total_us[c] += now_us - self.since[c];
        }
        self.busy[c] = busy;
        self.since[c] = now_us;
    }

    /// Busy time up to `now_us` on channel `c`.
    pub fn busy_until(&self, c: usize, now_us: u64) -> u64 {
        self.total_us[c]
            + if self.busy[c] {
                now_us - self.since[c]
            } else {
                0
            }
    }
}

/// One row of the time series.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SampleRow {
    /// End of the interval.
    pub t_s: f64,
    pub channel: u8,
    /// Mean over observers.
    pub busy_fraction: f64,
    /// In the interval, on this channel.
    pub tx_frames: u64,
    /// See `tx_frames`.
    pub delivered: u64,
    /// So far, end to end.
    pub app_originated: u64,
    /// See `app_originated`.
    pub app_delivered: u64,
}

/// Two nodes the scenario forced to share an ID (`scenario::SharedIds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Pair {
    pub kind: crate::scenario::PairKind,
    pub reach: crate::scenario::PairReach,
    /// The two nodes; `b` took `a`'s ID.
    pub a: u32,
    /// See `a`.
    pub b: u32,
    /// Whether they share it, or are only marked.
    pub shared: bool,
    /// Relays that hear both above sensitivity before fading.
    pub relays_hearing_both: u32,
}

/// Counts for the research models that are off by default
/// (`docs/simulator-design.md`, "Research models").
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Research {
    pub pairs: Vec<Pair>,
    /// Messages that reached the application of a node with their
    /// destination's ID that is not their destination.
    pub to_twin: u64,
    pub groups: Vec<Group>,
    /// Once a minute after the settle time, walkers (0) and riders (1)
    /// with an anchor: by what they do, moving or at a stop for less than
    /// 1, 2, 5 and 10 minutes or longer, how many were sampled and how
    /// many of them their anchor would hear (`Sim::sample_anchors`).
    pub movers: [[(u64, u64); MOVER_BINS]; 2],
    /// Once a minute after the settle time, per relay, the samples it
    /// was running on each home channel.
    pub homes: Vec<[u32; CHANNELS as usize]>,
    /// Every move of a relay's home after its boot: when, s, the relay,
    /// and the channels it left and took.
    pub moves: Vec<(f64, u32, u8, u8)>,
    /// The nodes with a GPS fault (`scenario::GpsFault`), relays and
    /// sleepy nodes.
    pub gps_nodes: [Vec<u32>; 2],
    /// Their fixes after the fault began: handed to the core, and rejected
    /// as beyond the hearing radius of every neighbour; relays and sleepy
    /// nodes.
    pub fixes: [[u64; 2]; 2],
    /// With relays among the people (`scenario` `relay_share`), what their
    /// density does to the relays' tables; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dense: Option<Dense>,
    /// What the neighbour tables hold, when asked for (`Sim::tables_on`);
    /// absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tables: Option<Tables>,
    /// What the nodes that move do; absent where none had a far fix, left
    /// an anchor for the flag, or delivered to its node whether or not the
    /// node was in a window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carried: Option<Carried>,
    /// What the nodes whose power switches do; absent without `[power]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<PowerMetrics>,
}

/// Frames and their airtime, seconds; printed as the pair.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frames {
    pub frames: u64,
    pub airtime_s: f64,
}

impl Frames {
    /// Count a frame of `airtime_s`.
    pub fn add(&mut self, airtime_s: f64) {
        self.frames += 1;
        self.airtime_s += airtime_s;
    }
}

impl Serialize for Frames {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (self.frames, self.airtime_s).serialize(s)
    }
}

/// How a text a relay held when it left went first, the index of
/// [`PowerMetrics::held`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftFate {
    /// By the flush.
    Flush = 0,
    /// At its node's beat, in or outside its window.
    Beat = 1,
    /// To its node as a relay.
    AsRelay = 2,
    /// Handed on toward its address at the turn to sleepy.
    HandedOn = 3,
    /// Dropped by its holder.
    Dropped = 4,
    None = 5,
}

impl LeftFate {
    pub const N: usize = 6;
}

/// How the holder of a text held at a first far fix delivered it, the
/// second index of [`Carried::held`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FarFate {
    /// By its holder's flush as it left to turn sleepy, later.
    Flush = 0,
    /// At a later beat, or outside the window as before.
    Beat = 1,
    /// To the node as a relay.
    AsRelay = 2,
    /// Not at all, and the text did not reach its node.
    None = 3,
    /// Not at all, and the text reached its node otherwise.
    Otherwise = 4,
}

impl FarFate {
    pub const N: usize = 5;
}

/// What the nodes whose power switches do (`Research::power`). Times in
/// seconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PowerMetrics {
    /// The nodes whose power switches: the node, whether it was placed as
    /// a relay, and whether its power follows its walks.
    pub switchers: Vec<(u32, bool, bool)>,
    /// Every change of power reported to a running core: when, the node,
    /// and whether it is on USB now.
    pub changes: Vec<(f64, u32, bool)>,
    /// Every turn of a running node's role: when, the node, and whether it
    /// is sleepy now.
    pub turns: Vec<(f64, u32, bool)>,
    /// After the settle time, USB back at a node that still relayed:
    /// while it relayed on battery, and during the flush before a turn
    /// to sleepy.
    pub back: [u64; 2],
    /// Relays that left after the settle time for being carried on
    /// battery.
    pub carried: u64,
    /// The texts a relay held when it left after the settle time, by how
    /// they went first, by [`LeftFate`].
    pub held: [u64; LeftFate::N],
    /// Heartbeats for a change of flags or map point after the settle
    /// time.
    pub changed: Frames,
    /// Anchor changes after the settle time of sleepy nodes whose old
    /// anchor was sleepy, or leaving, by then.
    pub anchors_left: u64,
}

/// What the nodes that move do (`Research::carried`). Times in seconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Carried {
    /// Every first far fix of a run: when, the relay, and whether it walks.
    pub far_fixes: Vec<(f64, u32, bool)>,
    /// Every turn to carried: when, the node, whether it walks, how long
    /// after the first far fix of its run, and whether it is sleepy.
    pub carried: Vec<(f64, u32, bool, f64, bool)>,
    /// Every turn to fixed again: when, the node, whether it walks, and
    /// whether it is sleepy.
    pub fixed: Vec<(f64, u32, bool, bool)>,
    /// The texts a relay held in its delivery queue at a first far fix
    /// after the settle time, by how their holder delivered them
    /// ([`FarFate`]); at the relay's first far fix, then at a later one,
    /// after it had turned fixed again.
    pub held: [[u64; FarFate::N]; 2],
    /// Sleepy nodes that left an anchor that turned carried, after the
    /// settle time.
    pub anchors_left: u64,
    /// Deliveries by the way they went, after the settle time: in the
    /// window, outside it with the long preamble, by the flush, to the
    /// node as a relay.
    pub delivered_by: [u64; 4],
    /// Frames of the flush, and to a node as a relay, after the settle
    /// time.
    pub flush: Frames,
    /// See `flush`.
    pub to_relay: Frames,
    /// Heartbeats flagged sleepy and carried after the settle time.
    pub beats: Frames,
    /// Heartbeats for a change sent by sleepy nodes whose carried flag
    /// changed, after the settle time.
    pub sleepy_changed: Frames,
    /// Nodes plugged in while carried, after the settle time.
    pub plugged_in: u64,
    /// Every plug-in of a fixed node with a place, and of those whose
    /// first fix came within a search's limit, whether that fix left its
    /// position as it was, and how far the node truly was from that
    /// position, m.
    pub plugged_fixed: Vec<Option<(bool, f64)>>,
    /// Texts queued for a sleepy node at a node while it was carried: none
    /// is, since a carried node owns nothing by position.
    pub queued: u64,
    /// Every walk begun after the settle time by a walker that was a fixed
    /// relay when it set off: the node, how long the walk lasted, s (to
    /// the end of the run if it had not ended), how long after it set off
    /// it turned carried, if it did in the walk, and whether it was on
    /// battery.
    pub relay_walks: Vec<(u32, f64, Option<f64>, bool)>,
    /// The rotations of surprises that relays resting their GPS closed
    /// after the settle time (`Trace::MoveSign`), by relays not walking
    /// and walking then: how many, how many said the relay moved, and
    /// the sum of their mean squared surprises.
    pub move_sign: [[f64; 3]; 2],
}

/// What the neighbour tables hold (`Research::tables`), sampled once a
/// minute after the settle time.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Tables {
    /// Per relay: the samples it was running in, and its entries and its
    /// entries that are relays with margin, summed over them.
    pub relays: Vec<(u32, u64, u64)>,
    /// Over the same samples, the entries of every relay's table by the
    /// sector of the bearing to them, north first and clockwise, and
    /// those with margin.
    pub sectors: [[u64; SECTORS]; 2],
    /// Every five minutes, of the sleepy nodes with an anchor that do not
    /// walk or ride: how many, whose anchor is the strongest relay they
    /// hear (base link, before fading), and whose strongest is in their
    /// neighbour table.
    pub anchors: (u64, u64, u64),
    /// Of the same, how far the anchor's base link is below the strongest
    /// one, by whole dB from 0 to 29, 30 and more in the last.
    pub anchor_gap_db: [u64; 31],
    /// At the end, per relay: how many running relays keep it in their
    /// neighbour tables, and how many of those with margin.
    pub known_by: Vec<(u32, u32)>,
    /// Over the samples of `relays`, the entries that are relays with
    /// margin by distance, in bins of [`REACH_BIN_M`], the last for farther.
    pub margin_by_distance: [u64; REACH_BINS],
    /// DATA from a relay to a relay after the settle time: `[margin][bin]`
    /// by whether the sender keeps the receiver with margin and by the
    /// distance in bins of [`REACH_BIN_M`]; sent, and received.
    pub data_by_reach: [[[u64; 2]; REACH_BINS]; 2],
    /// Entries that left a relay's table as a newcomer was heard: sleepy
    /// ones, then relays; how many, of them banned then, and with margin.
    pub made_way: [[u64; 3]; 2],
}

/// The sectors of [`Tables::sectors`].
pub const SECTORS: usize = 8;

/// The distance bins of [`Tables`], m.
pub const REACH_BIN_M: f32 = 250.0;
/// See [`REACH_BIN_M`]: to 3 km, and one for farther.
pub const REACH_BINS: usize = 13;

/// What dense relays do to the relays' neighbour tables
/// (`Research::dense`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Dense {
    /// Once a minute after the settle time: the time, s, and of the
    /// running relays, how many no other running relay keeps in its
    /// neighbour table, and how many none keeps with margin; those placed
    /// as relays and those placed as people apart.
    pub unknown: Vec<(u64, [u32; 2], [u32; 2])>,
    /// At the end, per relay: how many running relays keep it in their
    /// neighbour tables, and how many of those with margin.
    pub known_by: Vec<(u32, u32)>,
}

/// Bins of `Research::movers`: moving, then at a stop for less than each
/// of these many seconds, then longer.
pub const MOVER_STOPS_S: [u64; 4] = [60, 120, 300, 600];
/// See [`MOVER_STOPS_S`].
pub const MOVER_BINS: usize = MOVER_STOPS_S.len() + 2;

/// Sleepy nodes that went dark together (`scenario::DarkGroup`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Group {
    /// The node whose area it is.
    pub near: u32,
    /// When it went dark and came back, seconds.
    pub from_s: f64,
    /// See `from_s`.
    pub to_s: f64,
    pub members: Vec<u32>,
}

/// All counters of a run.
#[derive(Clone, Debug, Default)]
pub struct Metrics {
    /// Per node, indexed like the simulator's nodes.
    pub nodes: Vec<NodeMetrics>,
    pub channels: [ChannelMetrics; NCH],
    pub app: AppMetrics,
    /// Dark leaves coming back.
    pub returns: LeafReturns,
    /// What sleeping does to sleepy nodes and their holders.
    pub sleep: SleepMetrics,
    /// Heartbeats at their receivers, after the settle time.
    pub heartbeats: HeartbeatFates,
    /// The same in the run's first [`BOOT_MINUTE`], before the settle
    /// time: what nodes switched on together meet.
    pub boot_heartbeats: HeartbeatFates,
    /// Airtime of the bursts' heartbeats and of the answers to them and to
    /// nodes in anchorless mode.
    pub boot_airtime: BootAirtime,
    /// What relays' heartbeats say of their slots.
    pub slot_timing: SlotTiming,
    /// Frames addressed to a relay, by fate.
    pub addressed: Addressed,
    /// Refusals for room, and the hop places free at them.
    pub hop_places: HopPlaceRefusals,
    /// DATA for messages whose record their receiver had lost.
    pub records_lost: RecordsLost,
    /// Refusals sent, by the wait each told, by its code on the wire
    /// (spec "Bans", `budget::told`).
    pub told_waits: Vec<u64>,
    /// Airtime of senders out of reach of every node when they sent, µs:
    /// it uses a battery and no channel.
    pub unheard_airtime_us: u64,
    /// Seen ACKs transmitted (spec "The ACK").
    pub seen_acks_sent: u64,
    /// Locks to frames on a neighbouring channel
    /// (`RadioParams::neighbour_lock`).
    pub neighbour: NeighbourLocks,
    /// Hand-overs taken, by the transmission that was answered: index 1
    /// the first (spec "Hand-over").
    pub taken_at_attempt: Vec<u64>,
    /// Messages held on a neighbour after a failed hand-over.
    pub holds: Holds,
    /// What pushback costs: silences, flaps, demoted neighbours that
    /// answer again.
    pub pressure: Pressure,
    pub observers: Vec<Observer>,
    /// The time series.
    pub samples: Vec<SampleRow>,
    /// Events processed; a core timer counts when it fires, not when
    /// replaced.
    pub events: u64,
    pub research: Research,
    /// Heartbeats at full neighbour tables.
    pub full_tables: FullTables,
    last_sample: SampleMark,
}

/// Counters of what pushback costs, for counting only.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Pressure {
    /// DATA addressed to a node that it did not answer for want of reply
    /// budget (spec "Duty cycle cap").
    pub silent_budget: u64,
    /// The same, because another reply was owed (spec "The ACK").
    pub silent_owed: u64,
    /// Offers of a message to a neighbour, then another, then the first
    /// again, at one relay.
    pub flaps: u64,
    /// Demotions of a neighbour not already demoted and unanswered.
    pub demotions: u64,
    /// Of them, answered by the neighbour, by the time from the demotion
    /// to the answer: under 1.58 s (a ban), 5 s, 15 s, 60 s, 390 s (a
    /// demotion's length), and later.
    pub answered_within: [u64; 6],
    /// Refusals for want of the way on that gave a place in its line
    /// (spec "Bans"), by the wait told, in bans: 1, 2–3, 4–7 and so on
    /// doubling, 2048 and more.
    pub line_waits: [u64; 12],
    /// The same, by the service time the place was spaced by, in bans:
    /// under 1, 1, 2–3, 4–7 and so on doubling, 32 and more.
    pub line_service: [u64; 7],
    /// Of `line_service`, at a relay at its cap.
    pub line_service_at_cap: [u64; 7],
    /// Messages to send on that the gate weighed after the settle time,
    /// by their wait here for their way on, at the edges of
    /// [`Pressure::WAIT_EDGES`]: `[taken by the gate, refused]`.
    pub way_waits: [[u64; 12]; 2],
    /// Refusals of a relay origin's own message before its first hop
    /// took it, at the origin (spec "Bans").
    pub own_refused: u64,
    /// Of them, followed by the origin's next hand-over of the message
    /// ending at another neighbour than the refuser.
    pub own_round: u64,
}

impl Pressure {
    /// Edges of `answered_within`, seconds.
    pub const EDGES: [f64; 5] = [1.58, 5.0, 15.0, 60.0, 390.0];

    /// Edges of `way_waits`, seconds.
    pub const WAIT_EDGES: [f64; 11] = [
        0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0,
    ];

    /// The gate found a message's wait for its way `wait`, and refused
    /// it or not.
    pub fn way_wait(&mut self, wait: Duration, refused: bool) {
        let s = wait.as_micros() as f64 / 1e6;
        let i = Self::WAIT_EDGES.iter().take_while(|&&e| s >= e).count();
        self.way_waits[usize::from(refused)][i] += 1;
    }

    /// A refusal for want of the way on told `wait`, its place spaced by
    /// `service`, at a relay `at_cap` or not.
    pub fn in_line(&mut self, wait: Duration, service: Duration, at_cap: bool) {
        let bans = |d: Duration| d.as_micros() / bark_proto::tables::budget::BAN.as_micros();
        let bin = |b: u64| ((u64::BITS - b.leading_zeros()) as usize).min(6);
        let wide = ((u64::BITS - bans(wait).leading_zeros()) as usize).min(12);
        self.line_waits[wide.saturating_sub(1)] += 1;
        let s = bin(bans(service));
        self.line_service[s] += 1;
        if at_cap {
            self.line_service_at_cap[s] += 1;
        }
    }

    /// A demoted neighbour answered `s` seconds after its demotion.
    pub fn answered_after(&mut self, s: f64) {
        let i = Self::EDGES.iter().take_while(|&&e| s >= e).count();
        self.answered_within[i] += 1;
    }
}

/// What holding a message on a neighbour after a failed hand-over does
/// (spec "Hand-over", "Next hop"). A hold starts at a node's first failed
/// hand-over of a message to a neighbour and ends when a hand-over to it
/// is taken, the message moves on at its last failure, it refuses or
/// answers seen, or the message is dropped.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Holds {
    /// Hand-overs taken, by the failed hand-overs to the same neighbour
    /// before them: index 0 taken at the first offer, index k at the k-th
    /// offer again.
    pub taken_after: Vec<u64>,
    /// Hand-overs after which the message moved on, by the failed
    /// hand-overs to the neighbour it had made, that one included.
    pub moved_on_after: Vec<u64>,
    /// Holds ended by the neighbour refusing the message.
    pub ended_refused: u64,
    /// Holds ended by the neighbour answering seen.
    pub ended_seen: u64,
    /// Holds ended by the message being dropped, its time gone.
    pub ended_dropped: u64,
    /// How long each hold lasted, from its first failure to its end.
    #[serde(skip)]
    pub held_us: Vec<u64>,
}

impl Holds {
    fn bump(v: &mut Vec<u64>, i: usize) {
        if v.len() <= i {
            v.resize(i + 1, 0);
        }
        v[i] += 1;
    }

    /// A hand-over was taken after `failures` failed ones to the same
    /// neighbour.
    pub fn taken_after(&mut self, failures: u8) {
        Self::bump(&mut self.taken_after, failures as usize);
    }

    /// The message moved on after `failures` failed hand-overs to the
    /// neighbour.
    pub fn moved_on_after(&mut self, failures: u8) {
        Self::bump(&mut self.moved_on_after, failures as usize);
    }
}

#[derive(Clone, Debug, Default)]
struct SampleMark {
    t_us: u64,
    tx: [u64; NCH],
    delivered: [u64; NCH],
}

/// What the locks to frames on a neighbouring channel came to
/// (`RadioParams::neighbour_lock`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NeighbourLocks {
    /// Locks taken.
    pub locks: u64,
    /// Of them, failed at the header.
    pub header_fails: u64,
    /// Ran to the frame's end corrupted.
    pub corrupted: u64,
    /// Handed to the core whole, as received on the receiver's channel.
    pub decoded: u64,
    /// Ended otherwise: taken over by a stronger frame, or cut short by
    /// the receiver leaving its channel or the sender stopping.
    pub broken: u64,
    /// Frames on the receiver's channel lost because it was so locked.
    pub wanted_lost: u64,
}

impl NeighbourLocks {
    /// Whether none was taken.
    pub fn none(&self) -> bool {
        *self == NeighbourLocks::default()
    }
}

impl Metrics {
    pub fn new(n: usize) -> Metrics {
        Metrics {
            nodes: vec![NodeMetrics::default(); n],
            ..Metrics::default()
        }
    }

    /// A hand-over was taken on its `attempt`-th transmission.
    pub fn taken_at_attempt(&mut self, attempt: u8) {
        let i = attempt as usize;
        if self.taken_at_attempt.len() <= i {
            self.taken_at_attempt.resize(i + 1, 0);
        }
        self.taken_at_attempt[i] += 1;
    }

    /// A candidate reception at `node` on `channel`.
    pub fn candidate(&mut self, node: u32, channel: u8) {
        self.nodes[node as usize].rx.candidates += 1;
        self.channels[channel as usize].rx.candidates += 1;
    }

    /// The outcome of a candidate reception.
    pub fn outcome(&mut self, node: u32, channel: u8, o: Outcome) {
        self.nodes[node as usize].rx.add(o);
        self.channels[channel as usize].rx.add(o);
    }

    /// A locked packet on which the error curve and the threshold rule
    /// disagree: `delivered` is the curve's verdict.
    pub fn disagreement(&mut self, node: u32, channel: u8, delivered: bool) {
        for r in [
            &mut self.nodes[node as usize].rx,
            &mut self.channels[channel as usize].rx,
        ] {
            if delivered {
                r.curve_received_threshold_failed += 1;
            } else {
                r.curve_lost_threshold_passed += 1;
            }
        }
    }

    /// Reception totals over all channels.
    pub fn rx_total(&self) -> RxCounts {
        let mut t = RxCounts::default();
        for c in &self.channels {
            t.merge(&c.rx);
        }
        t
    }

    /// Close a time-series interval at `now_us`.
    pub fn sample(&mut self, now_us: u64) {
        let dt = now_us.saturating_sub(self.last_sample.t_us);
        for c in 0..NCH {
            let busy = if self.observers.is_empty() || dt == 0 {
                0.0
            } else {
                let mut sum = 0.0;
                for o in &mut self.observers {
                    let b = o.busy_until(c, now_us);
                    sum += (b - o.at_sample_us[c]) as f64 / dt as f64;
                    o.at_sample_us[c] = b;
                }
                sum / self.observers.len() as f64
            };
            let ch = &self.channels[c];
            self.samples.push(SampleRow {
                t_s: now_us as f64 / 1e6,
                channel: c as u8,
                busy_fraction: busy,
                tx_frames: ch.tx_frames - self.last_sample.tx[c],
                delivered: ch.rx.delivered - self.last_sample.delivered[c],
                app_originated: self.app.originated,
                app_delivered: self.app.delivered,
            });
            self.last_sample.tx[c] = ch.tx_frames;
            self.last_sample.delivered[c] = ch.rx.delivered;
        }
        self.last_sample.t_us = now_us;
    }

    /// The time series as CSV.
    pub fn csv(&self) -> String {
        let mut s = String::from(
            "t_s,channel,busy_fraction,tx_frames,delivered,app_originated,app_delivered\n",
        );
        for r in &self.samples {
            s.push_str(&format!(
                "{},{},{:.6},{},{},{},{}\n",
                r.t_s,
                r.channel,
                r.busy_fraction,
                r.tx_frames,
                r.delivered,
                r.app_originated,
                r.app_delivered
            ));
        }
        s
    }
}

/// Nearest-rank percentile of a sorted slice.
pub fn percentile(sorted: &[u64], p: f64) -> Option<u64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    Some(sorted[rank.min(sorted.len()) - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slot heartbeat is counted by its kind and its timing's length,
    /// its lateness to the ms, on its home channel late or not, and with a
    /// timing past the lateness or not.
    #[test]
    fn slot_heartbeats_are_counted_by_kind_and_lateness() {
        let ms = bark_proto::Duration::from_millis;
        let lag = ms(873);
        let mut t = SlotTiming::default();
        t.slot(ms(3), None, false, true, lag);
        t.slot(ms(30), Some(2), false, true, lag);
        t.slot(ms(400), Some(33), true, false, lag);
        t.slot(ms(5000), Some(416), false, false, lag);
        assert_eq!((t.on_time, t.late, t.promoted), (1, 2, [0, 1]));
        assert_eq!(t.home, [2, 1]);
        assert_eq!(t.lateness_at(0.5), Some(30));
        assert_eq!(t.lateness_at(1.0), Some(LATENESS_MS - 1));
        assert_eq!((t.timed(), t.past_lateness), (3, 1));
        assert_eq!(t.latest_timed_us, 5_000_000);
    }

    /// The lateness's bins reach past the design's lateness.
    #[test]
    fn the_lateness_bins_reach_past_the_lateness() {
        let lag = bark_proto::node::heartbeat_lag(&bark_proto::Config::default());
        assert!(lag.as_micros() < LATENESS_MS as u64 * 1000, "{lag:?}");
    }

    #[test]
    fn a_place_in_line_falls_in_its_bins() {
        use bark_proto::tables::budget::BAN;
        let mut p = Pressure::default();
        p.in_line(BAN, BAN.div(2), false);
        p.in_line(BAN.mul(3), BAN.mul(2), true);
        p.in_line(BAN.mul(63), BAN.mul(63), true);
        p.in_line(BAN.mul(3000), BAN.mul(63), true);
        assert_eq!(p.line_waits, [1, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1]);
        assert_eq!(p.line_service, [1, 0, 1, 0, 0, 0, 2]);
        assert_eq!(p.line_service_at_cap, [0, 0, 1, 0, 0, 0, 2]);
    }

    #[test]
    fn an_answer_after_a_demotion_falls_in_its_bin() {
        let mut p = Pressure::default();
        for s in [0.5, 1.58, 4.9, 14.0, 59.0, 389.0, 400.0] {
            p.answered_after(s);
        }
        assert_eq!(p.answered_within, [1, 2, 1, 1, 1, 1]);
    }

    #[test]
    fn outcomes_balance_candidates() {
        let mut m = Metrics::new(2);
        let outcomes = [
            Outcome::Delivered,
            Outcome::BelowSensitivity,
            Outcome::LostCapture,
            Outcome::LostToLater,
            Outcome::SinrFail { adjacent: true },
            Outcome::Truncated,
            Outcome::Deaf(Deaf::Cad),
            Outcome::Deaf(Deaf::HalfDuplex),
        ];
        for o in outcomes {
            m.candidate(1, 4);
            m.outcome(1, 4, o);
        }
        let t = m.rx_total();
        assert_eq!(t.candidates, 8);
        assert_eq!(t.decided(), 8);
        assert_eq!(t.half_duplex, 1);
        assert_eq!(t.deaf.cad, 1);
        assert_eq!(t.sinr_fail_adjacent, 1);
        assert_eq!(m.nodes[1].rx, t);
    }

    #[test]
    fn load_counts_runs_at_the_cap() {
        let ms = bark_proto::Duration::from_millis;
        let mut l = LoadStats::default();
        for bucket in [500, 100, 100, 500, 100, 10, 100, 500] {
            let load = bark_proto::Load {
                bucket: ms(bucket),
                send_queue: 2,
                delivery_queue: 1,
                heard: 70,
                neighbours: 64,
                hop_places: 0,
                waiting: 0,
                returns: 0,
                candidates: 0,
                banned: 0,
            };
            l.add(&load, ms(380), ms(242), 64);
        }
        assert_eq!((l.samples, l.at_cap, l.below_reserve), (8, 5, 5));
        assert_eq!((l.cap_episodes, l.longest_cap), (2, 3));
        assert_eq!((l.neighbours_full, l.send_queue_sum), (8, 16));
    }

    #[test]
    fn percentiles() {
        let v = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        assert_eq!(percentile(&v, 50.0), Some(5));
        assert_eq!(percentile(&v, 90.0), Some(9));
        assert_eq!(percentile(&v, 100.0), Some(10));
        assert_eq!(percentile(&[], 50.0), None);
    }
}
