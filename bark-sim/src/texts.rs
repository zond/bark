//! What became of each text the traffic made: its record, from when it was
//! written to its delivery or its end, found by its message's ID; and the
//! returns to sleepy parents, counted to their ends. The engine reports
//! what the cores do with messages here; the summary and the per-message
//! table read the records.

use crate::ids::key;
use crate::metrics::DropReason;
use crate::sim::Sim;
use bark_app_layer::Address;
use bark_proto::{Duration, HeldAt, Instant, MsgId, Position, Why, WireId};
use std::collections::{HashMap, HashSet};

/// What became of a message, as far as the simulator has seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Still held at the end: waiting for its origin's core to take it,
    /// queued at a relay, waiting for its leaf, or held by the leaf that
    /// sent it.
    InFlight,
    /// Neither delivered, nor reported lost, nor held by any core: lost
    /// without a trace.
    Unaccounted,
    /// Reached its destination's application.
    Delivered,
    /// Dropped by a core; the last drop reported wins.
    Dropped {
        /// Where.
        node: u32,
        /// Why.
        reason: DropReason,
    },
    /// Given back to its application, which did not offer it again: busy
    /// and told to wait past its patience; busy or with no neighbour while
    /// the application held another text in its one place, as the
    /// traffic model's application holds one; or no way, which a person
    /// would decide (spec "Sending", Given back).
    GivenBack {
        /// Its origin.
        node: u32,
        /// Why.
        why: Why,
    },
    /// Held by a core when its node was restarted or removed, which
    /// keeps nothing of what it held (spec "Overload waits": a message
    /// ends when a node holding it dies).
    Died {
        /// Where.
        node: u32,
    },
    /// Kept across a reboot into a new image, and with no room to be put
    /// back in the new core (`bark_node::carry::Back::NoRoom`).
    LostAtReboot {
        /// Where.
        node: u32,
    },
}

/// A text the traffic made, and what became of it.
pub(crate) struct OriginRecord {
    pub(crate) src: u32,
    pub(crate) dst: u32,
    /// When the traffic model first had it for its origin.
    pub(crate) t: Instant,
    pub(crate) fate: Fate,
    /// Whether the destination could be reached from the origin at the
    /// start of the run; see [`Sim::reachable`].
    pub(crate) reachable: bool,
    /// When it first reached its destination's application.
    pub(crate) delivered_at: Option<Instant>,
    /// When its origin's core took it from the application.
    pub(crate) taken_at: Option<Instant>,
    /// When a node dropped it.
    pub(crate) dropped_at: Option<Instant>,
    /// When a node other than its origin first sent a DATA of it: when it
    /// entered the network past its first hop's admission.
    pub(crate) entered_at: Option<Instant>,
    /// The node that queued it for its destination node
    /// (spec "Delivery queue"), the beats of that node it heard while the
    /// message was queued, and the DATA it sent it.
    pub(crate) holder: Option<u32>,
    pub(crate) holder_beats: u32,
    pub(crate) holder_tries: u32,
    /// What became of its destination node's beats at the holder while
    /// it was queued.
    pub(crate) watch: HolderWatch,
    /// Frames that carried it or answered it (DATA and their ACKs),
    /// and their time on air, µs.
    pub(crate) frames: u32,
    pub(crate) airtime_us: u64,
    /// The largest hand-over count a DATA frame of it carried (spec "Hop count").
    pub(crate) hops: u32,
    /// The counts, hand-overs and wrong hops, of the last DATA of it its
    /// destination node received, addressed to it.
    pub(crate) at_dst: Option<(u32, u8)>,
    /// How far apart its origin and destination were when it was sent,
    /// and whether its destination was walking then.
    pub(crate) distance_m: f64,
    pub(crate) dst_walking: bool,
    /// The relays whose positions its origin's and its destination's
    /// addresses were when it was sent, if any.
    pub(crate) src_relay: Option<u32>,
    pub(crate) dst_relay: Option<u32>,
    /// It reached the application of a node with its destination's ID
    /// that is not its destination.
    pub(crate) to_twin: bool,
    /// Its origin was walking or driven when it was sent.
    pub(crate) src_moving: bool,
    /// Its destination's anchor then, if it had one.
    pub(crate) dst_anchor: Option<u32>,
    /// Whether its destination was sleepy then, and carried.
    pub(crate) dst_sleepy: bool,
    pub(crate) dst_carried: bool,
    /// Whether its origin was sleepy when it was sent.
    pub(crate) src_sleepy: bool,
    /// For a text to a contact: how old the address it went to was when it
    /// was sent, and whether it was no longer the destination's then.
    pub(crate) address_age: Option<Duration>,
    pub(crate) stale: bool,
    /// It went to an address its destination did not have when it was
    /// sent: one the sender learnt earlier, its contact's or not.
    pub(crate) to_old_address: bool,
    /// It went to its destination's home (`homes.rs`), and when its
    /// person read it there through a fetch.
    pub(crate) to_home: bool,
    pub(crate) fetched_at: Option<Instant>,
    /// It answers another text; and the address it carried, once read.
    pub(crate) reply: bool,
    pub(crate) carried: Option<Address>,
    /// Its sender's address and clock when they wrote it, which the app
    /// seals into it then.
    pub(crate) written_from: Option<Address>,
    pub(crate) written_s: u32,
}

/// One originated message, for the per-message table (`Sim::message_rows`).
#[derive(Clone, Debug, PartialEq)]
pub struct MessageRow {
    /// Traffic tag, in origination order.
    pub tag: u32,
    pub src: u32,
    pub dst: u32,
    /// When the traffic model had it, seconds.
    pub t_s: f64,
    pub fate: Fate,
    /// Whether its destination was reachable ([`Sim::reachable`]).
    pub reachable: bool,
    /// Origination to delivery, seconds.
    pub latency_s: Option<f64>,
    /// Frames that carried or answered it.
    pub frames: u32,
    /// Time on air of those frames, seconds.
    pub airtime_s: f64,
    /// The largest hand-over count it carried.
    pub hops: u32,
    /// The hand-over and wrong-hop counts of the last DATA of it its
    /// destination received.
    pub at_dst: Option<(u32, u8)>,
    /// Straight-line distance from origin to destination when it was
    /// sent, metres.
    pub distance_m: f64,
    /// Whether its destination was walking when it was sent.
    pub dst_walking: bool,
    /// Origination to its core taking it, seconds.
    pub taken_s: Option<f64>,
    /// Origination to its drop, seconds.
    pub dropped_s: Option<f64>,
    /// The relays at its origin's and its destination's addresses.
    pub src_relay: Option<u32>,
    /// See `src_relay`.
    pub dst_relay: Option<u32>,
    /// It reached a node with its destination's ID that is not its
    /// destination.
    pub to_twin: bool,
    /// Its origin was walking or driven when it was sent.
    pub src_moving: bool,
    /// Its destination's anchor then, if it had one.
    pub dst_anchor: Option<u32>,
    /// Whether its destination was sleepy when it was sent, and carried.
    pub dst_sleepy: bool,
    /// See `dst_sleepy`.
    pub dst_carried: bool,
    /// Whether its origin was sleepy when it was sent.
    pub src_sleepy: bool,
    /// Origination to the first DATA of it from a node other than its
    /// origin, seconds.
    pub entered_s: Option<f64>,
    /// Beats of its destination node its holder heard while it was
    /// queued, and the DATA the holder sent it.
    pub holder_beats: u32,
    /// See `holder_beats`.
    pub holder_tries: u32,
    /// The node that queued it for its destination, if one did.
    pub holder: Option<u32>,
    /// At the end of the run: whether its destination's anchor was that
    /// holder, and whether its destination was sleepy.
    pub holder_anchor_end: bool,
    /// See `holder_anchor_end`.
    pub dst_sleepy_end: bool,
    /// When its destination last changed anchor, seconds into the run,
    /// and how often it did.
    pub dst_switch_s: Option<f64>,
    /// See `dst_switch_s`.
    pub dst_switches: u32,
    /// Whether the holder and its destination's anchor at the end hear
    /// each other.
    pub holder_links_anchor_end: bool,
    /// Its destination node's beats at the holder while it was queued.
    pub watch: HolderWatch,
}

/// Fates of a sleepy node's beat at the holder of a message for it, the
/// index of [`HolderWatch::beats`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeatFate {
    Received = 0,
    /// The node was dark: the beat reached nobody.
    Dark = 1,
    /// No link from the node to the holder above sensitivity on average.
    Far = 2,
    /// The holder rested on another channel when the beat began.
    OffChannel = 3,
    /// Lost to noise: a weak link or a fade.
    Weak = 4,
    /// Lost to another frame: capture, interference, or the holder
    /// demodulating a corrupted one.
    Collided = 5,
    /// The holder was transmitting, or turning its radio round for it.
    Transmitting = 6,
    /// The holder was checking a channel or retuning.
    Checking = 7,
    /// Not received for another reason.
    Other = 8,
    /// The node's listen-before-talk found its channel busy each time and
    /// it skipped the beat.
    Skipped = 9,
    /// The node beat without an anchor: no window follows.
    Anchorless = 10,
}

impl BeatFate {
    pub const N: usize = 11;
    /// The names of the fates in the per-message table, in index order.
    pub const NAMES: [&str; Self::N] = [
        "rx",
        "dark",
        "far",
        "offch",
        "weak",
        "coll",
        "tx",
        "check",
        "other",
        "skip",
        "anchorless",
    ];
}

/// A message's wait at its holder, for [`MessageRow`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HolderWatch {
    /// When the holder queued it.
    pub queued_at: Option<Instant>,
    /// Its destination node was in the holder's heard table then.
    pub known: bool,
    /// Its destination's anchor was the holder then.
    pub anchored: bool,
    /// DATA of it the holder sent with the long preamble.
    pub long_tries: u32,
    /// Its destination's beats while it was queued, by [`BeatFate`].
    pub beats: [u32; BeatFate::N],
    /// Of the beats the holder did not receive, those another node that
    /// is not sleepy did.
    pub elsewhere: u32,
    /// For a node that does not walk, its link to the holder and to the
    /// strongest relay, dBm before fading, when the holder queued it.
    pub holder_dbm: Option<f32>,
    pub best_dbm: Option<f32>,
}

/// What a frame of a message was, for [`Sim::message_frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameKind {
    Data,
    /// An ACK that takes it.
    Taken,
    /// An ACK that refuses it.
    Refused,
    /// An ACK that has seen it.
    Seen,
}

/// The traffic's texts by their messages' long IDs, and by the ID alone,
/// which is all an ACK carries.
#[derive(Default)]
pub(crate) struct MsgTags {
    by_id: HashMap<MsgId, u32>,
    /// The tag of the latest text with each ID, and how many texts have it.
    by_wire: HashMap<WireId, (u32, u64)>,
}

impl MsgTags {
    /// The tag of the text that is message `id`.
    pub(crate) fn get(&self, id: &MsgId) -> Option<&u32> {
        self.by_id.get(id)
    }

    /// The tag of the latest text with the ID `id`, to name an ACK.
    pub(crate) fn of_wire(&self, id: WireId) -> Option<u32> {
        self.by_wire.get(&id).map(|&(tag, _)| tag)
    }

    /// Text `tag` is message `id`: returns how many other messages had its
    /// ID before it, each a pair. A text offered again is the same message.
    pub(crate) fn insert(&mut self, id: MsgId, tag: u32) -> u64 {
        let again = self.by_id.insert(id, tag).is_some();
        let (latest, texts) = self.by_wire.entry(id.wire()).or_insert((tag, 0));
        *latest = tag;
        if again {
            return 0;
        }
        *texts += 1;
        *texts - 1
    }
}
/// Every text the traffic made, and the returns to sleepy parents.
#[derive(Default)]
pub(crate) struct Texts {
    /// Each text by its tag, in the order they were written.
    pub(crate) records: Vec<OriginRecord>,
    /// The texts' tags by their messages' IDs.
    pub(crate) tags: MsgTags,
    /// The returns to sleepy parents held now: the holder and the message
    /// (`Sim::return_ended`).
    pub(crate) returns_held: HashSet<(u32, MsgId)>,
    /// Per relay, its connected component among the relays at the start
    /// of the run; see [`Sim::reachable`].
    pub(crate) component: Vec<u32>,
}

impl Sim {
    /// A message read from `node`'s inbox: counted against its origin by
    /// the tag its payload starts with.
    pub(crate) fn app_message(&mut self, node: u32, payload: &[u8]) {
        let len = payload.len();
        let m = &mut self.metrics;
        m.nodes[node as usize].messages_in += 1;
        let (tag, from) = match self.traffic.contacts.is_some() {
            true => match crate::contacts::read(payload) {
                Some(r) => (r.tag, r.from),
                None => {
                    m.app.misdelivered += 1;
                    return;
                }
            },
            false if len < 4 => {
                m.app.misdelivered += 1;
                return;
            }
            false => (
                u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]),
                None,
            ),
        };
        match self.texts.records.get_mut(tag as usize) {
            Some(o) if o.dst == node && o.fate != Fate::Delivered => {
                o.fate = Fate::Delivered;
                o.delivered_at = Some(self.now);
                m.app.delivered += 1;
                m.app.latencies_us.push(self.now.since(o.t).as_micros());
                self.contact_text(tag, from);
            }
            Some(o) if o.dst == node => m.app.duplicates += 1,
            Some(o) if self.ids[o.dst as usize] == self.ids[node as usize] => {
                m.app.misdelivered += 1;
                m.research.to_twin += 1;
                o.to_twin = true;
            }
            _ => m.app.misdelivered += 1,
        }
    }

    /// A core dropped message `msg_id` for `reason`, reported in
    /// `Trace::Dropped`. The protocol sends no failure notice, so this is
    /// the only record of where a lost message died.
    pub fn message_dropped(&mut self, node: u32, msg_id: MsgId, reason: DropReason) {
        if self.notice_dropped(msg_id, reason) {
            return;
        }
        self.return_ended(node, msg_id, Some(reason));
        self.metrics.app.drops.add(reason);
        self.metrics.nodes[node as usize].drops.add(reason);
        self.handover_dropped(node, msg_id);
        if reason == DropReason::GivenBack {
            // The message is its application's again, which decides its
            // fate on the `AppEvent::GivenBack` that follows.
            return;
        }
        let dst = self
            .texts
            .tags
            .get(&msg_id)
            .and_then(|&t| self.texts.records.get(t as usize))
            .map(|o| o.dst);
        if let (DropReason::QueueExpired, Some(dst), true) = (reason, dst, self.now >= self.settle)
        {
            let me = self.relays[node as usize].id();
            let anchor = self.relays[dst as usize].anchor().map(|a| a.id);
            let k = match (anchor == Some(me), self.nodes[dst as usize].present) {
                (true, true) => 0,
                (true, false) => 1,
                (false, _) => 2,
            };
            self.metrics.sleep.queue_expired[k] += 1;
        }
        self.mark_dropped(node, msg_id, reason);
    }

    /// A return to a sleepy parent ended at `node`: taken by the parent,
    /// `None`, or dropped for `reason`. Each is counted once, in one of
    /// `metrics::SleepyReturns`'s fates.
    pub(crate) fn return_ended(&mut self, node: u32, msg_id: MsgId, reason: Option<DropReason>) {
        let r = &mut self.metrics.app.returns;
        match reason {
            Some(DropReason::ReturnNoPlace) => return r.no_place += 1,
            Some(DropReason::ReturnUnheard) => return r.unheard += 1,
            _ => {}
        }
        if !self.texts.returns_held.remove(&(node, msg_id)) {
            return;
        }
        *match reason {
            None => &mut r.taken,
            Some(DropReason::ReturnEvicted) => &mut r.evicted,
            Some(DropReason::ReturnNotFlushed) => &mut r.not_flushed,
            Some(DropReason::HopCap | DropReason::WrongHopCap) => &mut r.capped,
            Some(_) => &mut r.other,
        } += 1;
    }

    /// The returns still held at the end, by their holders, and those lost
    /// with a holder that went off, as [`SleepyReturns`]' last fates.
    ///
    /// [`SleepyReturns`]: crate::metrics::SleepyReturns
    pub(crate) fn returns_at_end(&self) -> (u64, u64) {
        let held = |&(node, id): &(u32, MsgId)| {
            let now = self.clocks[node as usize].local(self.now);
            self.nodes[node as usize].alive
                && self.relays[node as usize]
                    .held(now)
                    .any(|h| h.msg_id() == id && matches!(h.at, HeldAt::Return { .. }))
        };
        let at_end = self.texts.returns_held.iter().filter(|k| held(k)).count() as u64;
        (at_end, self.texts.returns_held.len() as u64 - at_end)
    }

    /// Message `msg_id` ended at `node` for `reason`, unless it was
    /// delivered already.
    fn mark_dropped(&mut self, node: u32, msg_id: MsgId, reason: DropReason) {
        self.mark_ended(msg_id, Fate::Dropped { node, reason });
    }

    /// Message `msg_id` ended as `fate`, unless it was delivered already.
    pub(crate) fn mark_ended(&mut self, msg_id: MsgId, fate: Fate) {
        if let Some(o) = self
            .texts
            .tags
            .get(&msg_id)
            .and_then(|&t| self.texts.records.get_mut(t as usize))
        {
            if o.fate != Fate::Delivered {
                o.fate = fate;
                o.dropped_at = Some(self.now);
            }
        }
    }

    /// A frame of the text `tag` went on the air from `src`: it carried
    /// `hops` (DATA) and took `air_us`.
    pub(crate) fn message_frame(
        &mut self,
        tag: u32,
        hops: u32,
        air_us: u64,
        src: u32,
        kind: FrameKind,
        to_dst: bool,
    ) {
        let Some(o) = self.texts.records.get_mut(tag as usize) else {
            return;
        };
        o.frames += 1;
        o.airtime_us += air_us;
        o.hops = o.hops.max(hops);
        if to_dst && o.holder == Some(src) {
            o.holder_tries += 1;
        }
        let kind = match kind {
            FrameKind::Data if src == o.src => 0,
            FrameKind::Data => {
                o.entered_at.get_or_insert(self.now);
                1
            }
            FrameKind::Taken => 2,
            FrameKind::Refused => 3,
            FrameKind::Seen => 4,
        };
        self.reports
            .airtime(self.now.as_micros(), tag, kind, air_us);
    }

    /// What `node`'s core holds dies with it, if it is alive.
    pub(crate) fn died_holding(&mut self, node: u32) {
        if !self.nodes[node as usize].alive {
            return;
        }
        let held: Vec<MsgId> = self.relays[node as usize].holding().collect();
        for id in held {
            self.mark_ended(id, Fate::Died { node });
        }
    }

    /// `node` kept `msg_id` across a reboot into a new image and had no
    /// room to put it back.
    pub(crate) fn lost_at_reboot(&mut self, node: u32, msg_id: MsgId) {
        self.handover_dropped(node, msg_id);
        self.mark_ended(msg_id, Fate::LostAtReboot { node });
    }

    /// The tag of the message with the ID `msg_id`, if it is a text the
    /// traffic made.
    pub(crate) fn msg_tag(&self, msg_id: MsgId) -> Option<u32> {
        self.texts.tags.get(&msg_id).copied()
    }

    /// The tag of the latest text with the ID `id`, if the traffic made
    /// one: all an ACK says of its message.
    pub(crate) fn wire_tag(&self, id: WireId) -> Option<u32> {
        self.texts.tags.of_wire(id)
    }

    /// Whether the text `tag` is `node`'s own and has not yet passed its
    /// first hop.
    pub(crate) fn own_unsent(&self, node: u32, tag: u32) -> bool {
        let o = &self.texts.records[tag as usize];
        o.src == node && o.entered_at.is_none()
    }

    /// The fate of the message with the ID `msg_id`, if it is a text the
    /// traffic made.
    pub(crate) fn message_fate(&self, msg_id: MsgId) -> Option<Fate> {
        let &tag = self.texts.tags.get(&msg_id)?;
        Some(self.texts.records[tag as usize].fate)
    }

    /// Fate of every originated message, in origination order.
    pub fn fates(&self) -> impl Iterator<Item = Fate> + '_ {
        self.originated().map(|(_, f)| f)
    }

    /// When each message was originated, and its fate, in origination order.
    pub fn originated(&self) -> impl Iterator<Item = (Instant, Fate)> + '_ {
        self.messages().map(|(t, f, _)| (t, f))
    }

    /// When each message was originated, its fate, and whether its
    /// destination was reachable ([`Sim::reachable`]), in origination
    /// order. A message neither delivered nor reported lost is in flight
    /// if a core still holds it, and unaccounted otherwise.
    pub fn messages(&self) -> impl Iterator<Item = (Instant, Fate, bool)> + '_ {
        let held = self.held_tags();
        self.texts.records.iter().enumerate().map(move |(tag, o)| {
            let fate = match o.fate {
                Fate::Unaccounted if held.contains(&(tag as u32)) => Fate::InFlight,
                f => f,
            };
            (o.t, fate, o.reachable)
        })
    }

    /// Traffic tags of the messages some live core still holds, or its
    /// application still waits to hand it.
    pub(crate) fn held_tags(&self) -> std::collections::HashSet<u32> {
        // A node in its swap holds its application's message, and has
        // kept its core's in flash.
        let swapping = |i: usize| self.install.as_ref().is_some_and(|m| m.swapping(i as u32));
        let alive = |i: usize| self.nodes[i].alive || swapping(i);
        let relays = self
            .relays
            .iter()
            .enumerate()
            .filter(|(i, _)| alive(*i))
            // A DATA taken by an ACK owed and not yet sent, or still on
            // the air, at the end (`Node::taking`).
            .flat_map(|(_, r)| r.holding().chain(r.taking()));
        let waiting = self
            .traffic
            .offers
            .iter()
            .enumerate()
            .filter(|(i, _)| alive(*i))
            .filter_map(|(_, o)| o.as_ref().map(|o| o.tag));
        let own = self.app.nodes.iter().filter_map(|a| a.own());
        let own = own.filter_map(|s| bark_node::carry::decode(&s).map(|m| m.msg_id()));
        let kept = self.install.iter().flat_map(|m| m.waiting()).chain(own);
        relays
            .chain(kept)
            .filter_map(|id| self.texts.tags.get(&id).copied())
            .chain(waiting)
            .collect()
    }

    /// What became of the messages kept across a reboot into a new image
    /// (`install.rs`): delivered, dropped, lost at the reboot, in flight
    /// and unaccounted.
    pub fn kept_fates(&self) -> [u64; 5] {
        self.kept_fates_of(|_| true)
    }

    /// [`Sim::kept_fates`] of the messages kept from where `at` says.
    pub(crate) fn kept_fates_of(&self, at: impl Fn(crate::install::KeptAt) -> bool) -> [u64; 5] {
        let mut out = [0; 5];
        for f in self.kept_messages(at) {
            out[match f {
                Fate::Delivered => 0,
                Fate::Dropped { .. } | Fate::GivenBack { .. } | Fate::Died { .. } => 1,
                Fate::LostAtReboot { .. } => 2,
                Fate::InFlight => 3,
                Fate::Unaccounted => 4,
            }] += 1;
        }
        out
    }

    /// The fate of each message kept across a reboot into a new image from
    /// where `at` says, by where it was last kept.
    pub(crate) fn kept_messages(&self, at: impl Fn(crate::install::KeptAt) -> bool) -> Vec<Fate> {
        let Some(m) = &self.install else {
            return Vec::new();
        };
        let tags: std::collections::HashSet<u32> = m
            .kept
            .iter()
            .filter(|&(_, &k)| at(k))
            .filter_map(|(id, _)| self.texts.tags.get(id).copied())
            .collect();
        self.messages()
            .enumerate()
            .filter(|(tag, _)| tags.contains(&(*tag as u32)))
            .map(|(_, (_, fate, _))| fate)
            .collect()
    }

    /// The texts originated at least a delivery TTL before the end, and
    /// how soon they were delivered.
    pub(crate) fn cohort(&self) -> crate::summary::Cohort {
        let ttl = self.relays[0].config().numbers.delivery_ttl;
        let cohort = self
            .texts
            .records
            .iter()
            .filter(|o| o.t + ttl <= self.end());
        let (mut originated, mut delivered) = (0u64, 0u64);
        let mut within = [0u64; 3];
        for o in cohort {
            originated += 1;
            let Some(d) = o.delivered_at.filter(|_| o.fate == Fate::Delivered) else {
                continue;
            };
            delivered += 1;
            let s = d.since(o.t).as_micros();
            for (w, b) in within.iter_mut().zip(crate::summary::WITHIN_S) {
                *w += u64::from(s <= b * 1_000_000);
            }
        }
        let share = |n: u64| n as f64 / originated.max(1) as f64;
        let held = self.held_where();
        let (mut late, mut where_, mut lost) = (0, [0u64; 4], 0);
        for (tag, o) in self.texts.records.iter().enumerate() {
            if o.t + ttl > self.end() {
                continue;
            }
            match o.fate {
                Fate::Delivered => {
                    late += u64::from(o.delivered_at.is_some_and(|d| d.since(o.t) > ttl));
                }
                Fate::Dropped { .. }
                | Fate::GivenBack { .. }
                | Fate::Died { .. }
                | Fate::LostAtReboot { .. } => lost += 1,
                _ => {
                    if let Some(&k) = held.get(&(tag as u32)) {
                        where_[k] += 1;
                    }
                }
            }
        }
        crate::summary::Cohort {
            originated,
            delivered,
            delivery_ratio: share(delivered),
            within: within.map(share),
            late,
            held: where_,
            lost,
        }
    }

    /// Where each text still held at the end is, by tag: 0 at its origin,
    /// 1 in its destination's anchor's delivery queue, 2 in another's, 3
    /// in a send queue elsewhere.
    fn held_where(&self) -> HashMap<u32, usize> {
        let mut at = HashMap::new();
        for (i, r) in self.relays.iter().enumerate() {
            if !self.nodes[i].alive {
                continue;
            }
            let queued: std::collections::HashSet<MsgId> =
                r.delivery_queue().map(|(id, _)| id).collect();
            for id in r.holding() {
                let Some(&tag) = self.texts.tags.get(&id) else {
                    continue;
                };
                let o = &self.texts.records[tag as usize];
                let k = if i as u32 == o.src {
                    0
                } else if queued.contains(&id) {
                    let anchor = self.relays[o.dst as usize].anchor().map(|a| a.id);
                    if anchor == Some(r.id()) {
                        1
                    } else {
                        2
                    }
                } else {
                    3
                };
                at.entry(tag).or_insert(k);
            }
        }
        for o in self.traffic.offers.iter().flatten() {
            at.insert(o.tag, 0);
        }
        at
    }

    /// The texts to contacts a delivery TTL before the end by where they
    /// were sent (`summary::Dest`); `None` without contacts.
    pub(crate) fn by_destination(&self) -> Option<[crate::summary::Dest; 5]> {
        self.traffic.contacts.as_ref()?;
        let ttl = self.relays[0].config().numbers.delivery_ttl;
        let mut d = [crate::summary::Dest::default(); 5];
        let mut within = [[0u64; 3]; 5];
        let mut add = |k: usize, at: Option<Instant>, o: &OriginRecord| {
            d[k].sent += 1;
            let Some(at) = at else { return };
            d[k].delivered += 1;
            let s = at.since(o.t).as_micros();
            for (w, b) in within[k].iter_mut().zip(crate::summary::WITHIN_S) {
                *w += u64::from(s <= b * 1_000_000);
            }
        };
        for o in &self.texts.records {
            if o.address_age.is_none() || o.t + ttl > self.end() {
                continue;
            }
            let delivered = o.delivered_at.filter(|_| o.fate == Fate::Delivered);
            let k = match (o.to_home, o.stale, o.dst_sleepy) {
                (true, _, _) => {
                    add(1, o.fetched_at, o);
                    0
                }
                (false, true, _) => 4,
                (false, false, false) => 2,
                (false, false, true) => 3,
            };
            add(k, delivered, o);
        }
        for (d, w) in d.iter_mut().zip(within) {
            d.within = w.map(|n| n as f64 / d.sent.max(1) as f64);
        }
        Some(d)
    }

    /// The texts to contacts sent to an address that was no longer their
    /// destination's, by how old the address was, and what became of
    /// them; `None` without contacts.
    pub(crate) fn stale(&self, replies: bool) -> Option<crate::summary::Stale> {
        self.traffic.contacts.as_ref()?;
        let mut st = crate::summary::Stale {
            to_contacts: 0,
            stale: [[0; 4]; 4],
        };
        for ((_, fate, _), o) in self.messages().zip(&self.texts.records) {
            let Some(age) = o.address_age.filter(|_| o.reply == replies) else {
                continue;
            };
            st.to_contacts += 1;
            if !o.stale {
                continue;
            }
            let s = age.as_micros() / 1_000_000;
            let bin = crate::summary::STALE_AGES_S
                .iter()
                .take_while(|&&b| s > b)
                .count();
            let what = match fate {
                Fate::Delivered => 1,
                Fate::InFlight => 3,
                Fate::Unaccounted => 3,
                _ => 2,
            };
            st.stale[bin][0] += 1;
            st.stale[bin][what] += 1;
        }
        Some(st)
    }

    /// The texts sent to an address their destination did not have then,
    /// and of them delivered.
    pub(crate) fn old_address_texts(&self) -> (u64, u64) {
        let old = self.texts.records.iter().filter(|o| o.to_old_address);
        let got = old.clone().filter(|o| o.fate == Fate::Delivered).count();
        (old.count() as u64, got as u64)
    }

    /// The texts written by the people whose nodes booted with no place,
    /// and of them delivered.
    pub(crate) fn unplaced_texts(&self) -> (u64, u64) {
        let unplaced: std::collections::HashSet<u32> = self.unplaced.iter().copied().collect();
        let theirs = self
            .texts
            .records
            .iter()
            .filter(|o| unplaced.contains(&o.src));
        let got = theirs.clone().filter(|o| o.fate == Fate::Delivered).count();
        (theirs.count() as u64, got as u64)
    }

    /// Every originated message, in origination order.
    pub fn message_rows(&self) -> Vec<MessageRow> {
        self.messages()
            .zip(&self.texts.records)
            .enumerate()
            .map(|(tag, ((t, fate, reachable), o))| MessageRow {
                tag: tag as u32,
                src: o.src,
                dst: o.dst,
                t_s: t.as_micros() as f64 / 1e6,
                fate,
                reachable,
                latency_s: o.delivered_at.map(|d| d.since(t).as_micros() as f64 / 1e6),
                frames: o.frames,
                airtime_s: o.airtime_us as f64 / 1e6,
                hops: o.hops,
                at_dst: o.at_dst,
                distance_m: o.distance_m,
                dst_walking: o.dst_walking,
                taken_s: o.taken_at.map(|d| d.since(t).as_micros() as f64 / 1e6),
                dropped_s: o.dropped_at.map(|d| d.since(t).as_micros() as f64 / 1e6),
                src_relay: o.src_relay,
                dst_relay: o.dst_relay,
                to_twin: o.to_twin,
                src_moving: o.src_moving,
                dst_anchor: o.dst_anchor,
                dst_sleepy: o.dst_sleepy,
                dst_carried: o.dst_carried,
                src_sleepy: o.src_sleepy,
                entered_s: o.entered_at.map(|d| d.since(t).as_micros() as f64 / 1e6),
                holder_beats: o.holder_beats,
                holder_tries: o.holder_tries,
                holder: o.holder,
                holder_anchor_end: o.holder.is_some_and(|h| {
                    let id = self.relays[h as usize].id();
                    self.relays[o.dst as usize]
                        .anchor()
                        .is_some_and(|a| a.id == id)
                }),
                dst_sleepy_end: self.relays[o.dst as usize].sleepy(),
                dst_switch_s: self.anchors.switch[o.dst as usize]
                    .0
                    .map(|t| t.as_micros() as f64 / 1e6),
                dst_switches: self.anchors.switch[o.dst as usize].1,
                holder_links_anchor_end: o.holder.is_some_and(|h| {
                    let anchor = self.relays[o.dst as usize]
                        .anchor()
                        .and_then(|a| self.relay_index.get(&key(a.id)).copied());
                    anchor.is_some_and(|a| self.links.row(h).iter().any(|l| l.rx == a))
                }),
                watch: o.watch,
            })
            .collect()
    }

    /// Whether a message from `src` to the relay at `dst` could arrive,
    /// judged from the links between relays at the start of the run: the
    /// origin relay, `src` itself or the relay the leaf `src` is attached
    /// to, is joined to the relay at `dst` by relays that hear each other.
    /// A message to a relay that no route reaches is lost whatever the
    /// protocol does, and is counted apart. A leaf without a relay, or an
    /// address no relay has, counts as reachable: that loss is the
    /// protocol's.
    pub fn reachable(&self, src: u32, dst: Position) -> bool {
        let relay_at = |p: Position| {
            (0..self.relays()).find(|&r| self.relays[r as usize].config().node.position == p)
        };
        let from = if src < self.relays() {
            Some(src)
        } else {
            self.relays[src as usize].address().and_then(relay_at)
        };
        // A relay that walks has no stored links to judge by.
        let walks = |r: u32| self.walks.as_ref().is_some_and(|w| w.walks(r));
        match (from, relay_at(dst)) {
            (Some(a), Some(b)) if !walks(a) && !walks(b) => {
                self.texts.component[a as usize] == self.texts.component[b as usize]
            }
            _ => true,
        }
    }

    /// Per relay, a label of its connected component: relays joined by
    /// links that both ends hear above sensitivity without fading.
    pub(crate) fn components(&self) -> Vec<u32> {
        let n = self.relays() as usize;
        let mut comp: Vec<u32> = (0..n as u32).collect();
        fn root(comp: &mut [u32], mut i: u32) -> u32 {
            while comp[i as usize] != i {
                comp[i as usize] = comp[comp[i as usize] as usize];
                i = comp[i as usize];
            }
            i
        }
        for a in 0..self.relays() {
            for l in self.links.row(a) {
                if l.rx < self.relays() && self.hears_both(a, l.rx) {
                    let (ra, rb) = (root(&mut comp, a), root(&mut comp, l.rx));
                    comp[ra.max(rb) as usize] = ra.min(rb);
                }
            }
        }
        (0..n as u32).map(|i| root(&mut comp, i)).collect()
    }

    /// Whether `a` and `b` hear each other above sensitivity, before fading.
    fn hears_both(&self, a: u32, b: u32) -> bool {
        let up = |x, y| {
            self.links
                .get(x, y)
                .is_some_and(|l| l.base_dbm as f64 >= self.sens_of(y))
        };
        up(a, b) && up(b, a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::RoleSpec;
    use crate::sim::secs;
    use crate::Scenario;
    use bark_proto::{Config, Node, NodeId};

    /// A text from `src` to `dst` written at `t`, of which nothing is known
    /// yet.
    fn record(src: u32, dst: u32, t: Instant) -> OriginRecord {
        OriginRecord {
            src,
            dst,
            t,
            fate: Fate::Unaccounted,
            reachable: true,
            delivered_at: None,
            taken_at: None,
            dropped_at: None,
            entered_at: None,
            holder: None,
            holder_beats: 0,
            holder_tries: 0,
            watch: HolderWatch::default(),
            frames: 0,
            airtime_us: 0,
            hops: 0,
            at_dst: None,
            distance_m: 0.0,
            dst_walking: false,
            src_relay: None,
            dst_relay: None,
            to_twin: false,
            src_moving: false,
            dst_anchor: None,
            dst_sleepy: true,
            dst_carried: false,
            src_sleepy: false,
            address_age: None,
            stale: false,
            to_old_address: false,
            to_home: false,
            fetched_at: None,
            reply: false,
            carried: None,
            written_from: None,
            written_s: 0,
        }
    }

    /// The cohort is the texts written a delivery TTL before the end, and
    /// each counts within every bound its latency meets.
    #[test]
    fn the_cohort_is_the_texts_a_ttl_before_the_end() {
        let sc = Scenario::new("cohort", 1, 1000.0).point("A", RoleSpec::Relay, 0.0, 0.0);
        let mut sim = Sim::new(&sc).unwrap();
        let at = |s: f64| Instant::ZERO + secs(s);
        // Written at 0, 100, 300 and 500 s; the last is past the cohort.
        for (t, latency) in [(0.0, Some(30.0)), (100.0, Some(200.0)), (300.0, None)] {
            let mut o = record(0, 0, at(t));
            if let Some(l) = latency {
                o.fate = Fate::Delivered;
                o.delivered_at = Some(at(t + l));
            }
            sim.texts.records.push(o);
        }
        sim.texts.records.push(record(0, 0, at(500.0)));
        let c = sim.cohort();
        assert_eq!((c.originated, c.delivered), (3, 2));
        assert_eq!(c.within, [1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0]);
    }

    /// Drops are attributed to the node and reason the core reports, and a
    /// delivery of another copy overrides them.
    #[test]
    fn drops_are_attributed_to_node_and_reason() {
        let sc = Scenario::new("drops", 1, 10.0)
            .point("A", RoleSpec::Relay, 0.0, 0.0)
            .point("B", RoleSpec::Relay, 400.0, 0.0)
            .point("L", RoleSpec::Leaf, 450.0, 0.0)
            .link("A", "B", -100.0);
        let mut sim = Sim::new(&sc).unwrap();
        // Two messages from A to L, with the payloads 7 and 8.
        let id = |n: u32| MsgId::of(Position::default(), NodeId::NONE, &n.to_le_bytes());
        for n in [7, 8] {
            let tag = sim.texts.records.len() as u32;
            sim.texts.records.push(record(0, 2, Instant::ZERO));
            sim.texts.tags.insert(id(n), tag);
        }
        sim.message_dropped(1, id(7), DropReason::NoRoute);
        sim.message_dropped(1, id(8), DropReason::QueueExpired);
        sim.app_message(2, &1u32.to_le_bytes());
        let fates: Vec<Fate> = sim.fates().collect();
        let no_route = Fate::Dropped {
            node: 1,
            reason: DropReason::NoRoute,
        };
        assert_eq!(fates, vec![no_route, Fate::Delivered]);
        assert_eq!(sim.metrics.nodes[1].drops.total(), 2);
        let s = sim.summary();
        assert_eq!(
            (
                s.app.lost_dropped.no_route,
                s.app.lost_dropped.queue_expired
            ),
            (1, 0)
        );
        assert_eq!(
            (s.app.drops.total(), s.app.delivered, s.app.unaccounted),
            (2, 1, 0)
        );
    }

    /// A pair of messages with one ID is counted once, a text offered
    /// again never, and an ACK's ID names the latest.
    #[test]
    fn pairs_of_messages_with_one_id() {
        let (pos, dst) = (
            Config::default().node.position,
            Node::new(Config::default(), 1).id(),
        );
        let [a, b] = [61_134_650u32, 67_108_870].map(|n| MsgId::of(pos, dst, &n.to_le_bytes()));
        assert!(a.wire() == b.wire() && a != b);
        let mut t = MsgTags::default();
        assert_eq!(t.insert(a, 1), 0);
        assert_eq!(t.insert(a, 1), 0, "offered again");
        assert_eq!(t.insert(b, 2), 1);
        assert_eq!((t.get(&a), t.get(&b)), (Some(&1), Some(&2)));
        assert_eq!(t.of_wire(a.wire()), Some(2));
    }
}
