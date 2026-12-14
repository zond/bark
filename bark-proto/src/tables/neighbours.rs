//! The neighbour table (spec "Neighbour table"): relays heard by
//! heartbeat, keyed by node ID, each with the position its heartbeat gave;
//! their bans (spec "Bans"), service times and lines, eviction, and the
//! answers owed to anchorless neighbours (spec "Sleepy nodes alone").
//!
//! An entry keeps its slot from when it is added until it expires or is
//! replaced, so a slot index names a neighbour for as long as it is in the
//! table: the message records and the send queue mark neighbours by slot.
//!
//! A heartbeat, or a frame a neighbour sends to another node, refreshes
//! its entry but leaves `fail_count` alone: it proves the neighbour is
//! alive, not that it hears this relay.

use crate::geo::{LocalPlane, Point};
use crate::ids::NodeId;
use crate::node::{heartbeat_lag, Config, OWNER_RADIUS_M};
use crate::position::Position;
use crate::radio::{full_frame_rssi_above_noise_db, Channel, CHANNELS};
use crate::sniff::anchorless_beat_period;
use crate::tables::budget::{hold, BAN, LONGEST_BAN, LONGEST_TOLD};
use crate::tables::heard::beat_period;
use crate::tables::DEMOTE_AFTER_FAILURES;
use crate::time::{Duration, Instant};
use crate::wire::{Formats, Heartbeat, HeartbeatRole};

/// Table capacity (spec "Neighbour table").
pub const NEIGHBOURS: usize = 64;

/// The heartbeat rotations after which a neighbour not heard expires
/// (spec "Neighbour table").
const EXPIRY_ROTATIONS: u64 = 3;

/// The rotations a demotion lasts without an ACK (spec "Neighbour table").
const DEMOTION_ROTATIONS: u64 = 3;

/// One neighbouring relay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbour {
    /// Its ID: the key.
    pub id: NodeId,
    /// Its position, rebuilt from its heartbeat's short form.
    pub position: Position,
    /// Its position in this node's local plane.
    pub local: Point,
    /// Its home channel, where to transmit to it.
    pub home: Channel,
    /// The formats it speaks, from its heartbeat: one that shares none
    /// with this node is not live ([`Neighbours::live`]).
    pub formats: Formats,
    /// Whether its position is a map point a person set: shown to a person;
    /// the check of GPS fixes is to trust it, and no rule reads it yet.
    pub map_point: bool,
    /// The role its last heartbeat told: of a sleepy one, it is sent to
    /// with the long preamble; one leaving is a next hop only where no
    /// other is (spec "Next hop"); whether an anchorless one is in
    /// anchorless mode is [`Neighbour::in_anchorless_mode`].
    pub role: HeartbeatRole,
    /// What the last heartbeat that carried a section said of its images
    /// ([`Neighbours::section`]).
    pub update: Told,
    /// When its last heartbeat or answer was heard.
    pub last_heard: Instant,
    /// When `fail_count` last reached the demotion threshold.
    pub demoted_at: Instant,
    /// Until when it is banned (spec "Bans").
    pub banned_until: Instant,
    /// Averaged packet RSSI of the frames heard from it, dBm.
    pub rssi: f32,
    /// Failed hand-overs to it in a row, with no answer between.
    pub fail_count: u8,
    /// The heartbeat's carried flag ([`Neighbour::holds_mail`]).
    pub carried: bool,
    /// Heartbeats heard from it, up to [`BEATS`].
    pub beats: u8,
    /// Of an anchorless one, the consecutive rotations of its beats in
    /// which one was heard here, up to [`BEATS`]
    /// ([`Neighbour::stays_anchorless`]): 0 while none has been, as when
    /// its burst said it anchorless, and for any other.
    pub rotations: u8,
    /// When its last heartbeat or beat heard started, or one of its slots,
    /// as `beat` says, and on which channel ([`Neighbours::next_beat`]).
    pub beat_at: Instant,
    /// See `beat_at`.
    pub beat_on: Channel,
    /// What `beat_at` is.
    pub beat: Beat,
    /// How long the radio had been away from listening, in all, when the
    /// window of its next heartbeat on this channel opened: what it is
    /// away beyond this is the share of the window it may have missed.
    pub away_base: Option<u32>,
    /// Of an anchorless neighbour, the answers sent since its last beat
    /// ([`Neighbours::answer_due`]).
    pub answered: u8,
    /// Its service time ([`Neighbours::took`]), in [`SERVICE_UNIT`]s.
    pub service: u32,
    /// The waits its refusals told this relay since its last take, in
    /// [`SERVICE_UNIT`]s ([`Neighbours::told`]).
    pub told: u32,
    /// When it last took a hand-over from this relay.
    pub taken_at: Instant,
    /// When the line of senders this relay refused for it ends
    /// ([`Neighbours::place_in_line`]).
    pub line_end: Instant,
    /// Of a sleepy one with an anchor, whether a hand-over to it with the
    /// long preamble went unanswered since it was last heard
    /// (spec "Next hop").
    pub unanswered: bool,
    /// This node's application asked for its status, and the question
    /// has not gone (spec "Neighbour status").
    pub ask: bool,
    /// It asked for this node's status, and the answer has not gone.
    pub tell: bool,
    /// How long, in whole seconds, its section had told the same image,
    /// blocks and pieces when it was last heard: a holder that stands back
    /// for a better one does not for a gatherer that shows no progress
    /// (spec "Updates over the mesh"). A span before the section's own
    /// time, it needs no aging; it stops at 18 h, far past any lease; it
    /// fits the entry's padding.
    pub(crate) still_s: u16,
    /// A heartbeat of it was heard since this node's last listen for its
    /// anchor began ([`Neighbours::listen_begins`]): a reboot's listen
    /// takes only a relay heard so (spec "Relay choice", after a reboot).
    pub(crate) beat_in_listen: bool,
}

/// What a neighbour's `beat_at` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beat {
    /// The start of a heartbeat or beat that times no slot: of a sleepy
    /// one, which has no slots, or one not heard to time them yet.
    Heard,
    /// One of its slots, so that they can be timed: the latest at or
    /// before its last heartbeat heard that times them, or a slot of its
    /// that passed unheard.
    Slot,
    /// One of its slots still to come, as when it was heard before this
    /// node's clock had run an interval: the next on `beat_on` is then that
    /// slot, not one a rotation later.
    SlotAhead,
}

impl Neighbour {
    /// Whether its slots are timed: `beat_at` is one of them.
    pub fn slotted(&self) -> bool {
        self.beat != Beat::Heard
    }

    /// Whether it is a sleepy node.
    pub fn sleepy(&self) -> bool {
        self.role.sleepy()
    }

    /// Whether it is a sleepy node with no anchor.
    pub fn anchorless(&self) -> bool {
        self.role == HeartbeatRole::Anchorless
    }

    /// Whether it is a relay about to turn sleepy.
    pub fn leaving(&self) -> bool {
        self.role == HeartbeatRole::Leaving
    }

    /// Whether it is a sleepy node with an anchor: a next hop only where
    /// no other is (spec "Next hop").
    pub fn last_resort(&self) -> bool {
        self.role == HeartbeatRole::Sleepy
    }

    /// Whether it is in anchorless mode: a sleepy node without an anchor
    /// whose anchorless beat was heard, a burst's heartbeat not counted. A
    /// next hop like any other, answered and sent beats with the long
    /// preamble (spec "Neighbour table", "Sleepy nodes alone").
    pub fn in_anchorless_mode(&self) -> bool {
        self.anchorless() && self.rotations > 0
    }

    /// Whether it is a way on: a relay, a sleepy node with an anchor or one
    /// in anchorless mode. A sleepy node heard without an anchor only in
    /// its burst looks for one and will anchor, likely elsewhere: no next
    /// hop, not even the last.
    pub fn way_on(&self) -> bool {
        self.relay() || self.last_resort() || self.in_anchorless_mode()
    }

    /// Its service time ([`Neighbours::took`]).
    pub fn service(&self) -> Duration {
        SERVICE_UNIT.mul(self.service as u64)
    }

    /// Whether it is not sleepy: it listens all the time.
    pub fn relay(&self) -> bool {
        !self.sleepy()
    }

    /// Whether it holds mail: only such a node is an anchor, or keeps
    /// another from owning a destination it is nearer
    /// (spec "Relay choice", "Owner").
    pub fn holds_mail(&self) -> bool {
        !self.sleepy() && !self.carried
    }

    /// Whether it shares a format with this node (spec "Packet formats").
    pub fn shares(&self) -> bool {
        self.formats.shares(Formats::OURS)
    }

    /// Whether a sleepy node may have it as its anchor: it holds mail and
    /// shares a format (spec "Relay choice").
    pub fn may_anchor(&self) -> bool {
        self.holds_mail() && self.shares()
    }

    /// Whether it is anchorless and was heard so in two consecutive
    /// rotations of its beats: not switching on, about to anchor, but in a
    /// pocket with no relay (spec "Beats").
    pub fn stays_anchorless(&self) -> bool {
        self.in_anchorless_mode() && self.rotations >= BEATS
    }
}

/// A neighbour's section as its entry keeps it, and when it was heard:
/// the image it names is kept once in the table, among [`IMAGES`], by its
/// place there, so that each entry does not keep the image itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told {
    heard: bool,
    /// When: a helper streams to a gatherer only while its section is
    /// fresh (spec "Updates over the mesh").
    at: Instant,
    runs: u32,
    /// The image's place in the table, [`NO_IMAGE`] for none.
    image: u8,
    /// The blocks held from the first.
    complete: u8,
    have: u8,
}

const NO_IMAGE: u8 = u8::MAX;

impl Told {
    /// No section heard.
    pub const NONE: Told = Told {
        heard: false,
        at: Instant::ZERO,
        runs: 0,
        image: NO_IMAGE,
        complete: 0,
        have: 0,
    };
}

/// Distinct images the neighbours' sections name that a node keeps at
/// once: the release spreading, the one before it, the older one of a node
/// that was away through a release, and one of another key. A fifth takes
/// the place of the lowest version, which no neighbour that runs a newer
/// one gathers (spec "Updates over the mesh").
pub const IMAGES: usize = 4;

/// The unit of a service time: 1/1024 of a ban, 1.5 ms
/// (spec "Neighbour table").
pub const SERVICE_UNIT: Duration = BAN.div(1024);

/// A service time before any take: one ban, the least wait a refusal
/// tells (spec "Bans").
const FIRST_SERVICE: u32 = 1024;

/// How many takes the service time remembers: one a ban over
/// [`LONGEST_BAN`], 39 (spec "Neighbour table").
pub const SERVICE_TAKES: u64 = LONGEST_BAN.as_micros().div_ceil(BAN.as_micros());

const _: () = assert!(SERVICE_TAKES == 39);
const _: () = assert!(
    LONGEST_TOLD.as_micros() / SERVICE_UNIT.as_micros() <= u32::MAX as u64,
    "the longest told wait fits a service time"
);

/// The heartbeats counted per neighbour: a sleepy node switches to a
/// stronger node only once it has heard two of its heartbeats
/// (spec "Relay choice").
pub const BEATS: u8 = 2;

/// Timing parameters of the table, derived from [`Config`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeighbourParams {
    /// Failures at which a neighbour is demoted.
    pub demote_after: u8,
    /// How long a demotion lasts without an ACK.
    pub demotion: Duration,
    /// Age at which an entry expires.
    pub expire_after: Duration,
    /// Age at which an entry may be evicted for a newcomer.
    pub stale_after: Duration,
    /// Age at which an anchorless entry expires.
    pub anchorless_expire_after: Duration,
    /// The longest rotation of an anchorless node's beats: 13 beats, each
    /// at most an anchorless beat period after the last
    /// ([`NeighbourParams::anchorless_rotations`]).
    pub anchorless_rotation: Duration,
    /// Age at which the entry of a sleepy node with an anchor expires.
    pub sleepy_expire_after: Duration,
}

impl NeighbourParams {
    /// From the protocol configuration (spec "Neighbour table").
    pub const fn from_config(c: &Config) -> NeighbourParams {
        let mean_rotation = Duration::from_micros(
            (c.numbers.heartbeat_min.as_micros() + c.numbers.heartbeat_max.as_micros())
                * CHANNELS as u64
                / 2,
        );
        NeighbourParams {
            demote_after: DEMOTE_AFTER_FAILURES,
            demotion: mean_rotation.mul(DEMOTION_ROTATIONS),
            expire_after: mean_rotation.mul(EXPIRY_ROTATIONS),
            stale_after: c.numbers.heartbeat_max.mul(CHANNELS as u64),
            anchorless_expire_after: Duration::from_micros(
                anchorless_beat_period(c.numbers.delivery_ttl).as_micros() * (2 * CHANNELS as u64)
                    + heartbeat_lag(c).as_micros(),
            ),
            sleepy_expire_after: beat_period(c.numbers.delivery_ttl).mul(2),
            anchorless_rotation: anchorless_beat_period(c.numbers.delivery_ttl)
                .mul(CHANNELS as u64),
        }
    }

    /// The least and the most time between two anchorless beats heard in
    /// consecutive rotations of their sender's beats: half a rotation,
    /// since each beat comes at least half a period after the last, and a
    /// rotation and a heartbeat's lag.
    pub fn anchorless_rotations(&self) -> (Duration, Duration) {
        let rotation = self.anchorless_rotation;
        let lag = self.anchorless_expire_after - rotation.mul(2);
        (rotation.div(2), rotation + lag)
    }
}

/// What [`Neighbours::heard`] did. Slots are indices into the table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    /// A known neighbour was refreshed.
    Refreshed(usize),
    /// A new neighbour was added to a free slot.
    Added(usize),
    /// A new neighbour took the slot of this one, which gave way by
    /// that eviction step.
    Replaced(usize, Neighbour, GaveWay),
    /// The newcomer was not added: the table is full of live, working
    /// neighbours, or it is a sleepy node's burst.
    Rejected,
}

impl Heard {
    /// The slot that now holds a neighbour it did not hold before.
    pub fn new_occupant(self) -> Option<usize> {
        match self {
            Heard::Added(i) | Heard::Replaced(i, ..) => Some(i),
            Heard::Refreshed(_) | Heard::Rejected => None,
        }
    }
}

/// The eviction step by which an entry of a full table gave way to a
/// newcomer, in their order (spec "Neighbour table").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GaveWay {
    /// Before the steps: the newcomer is this node's own anchor, which
    /// takes the place of the least recently heard entry.
    Anchor,
    /// Step 1: it was demoted, and does not answer.
    Demoted,
    /// Step 2: it had missed a worst-case rotation, and has fallen silent.
    Silent,
    /// Step 3: at a sleepy node, a sleepy node with an anchor, for a relay
    /// that holds mail.
    Sleepy,
    /// Step 4: an entry beyond the owner radius, for a fixed relay that
    /// holds mail within it.
    Far,
}

/// The neighbour table.
#[derive(Clone)]
pub struct Neighbours {
    slots: [Option<Neighbour>; NEIGHBOURS],
    /// The images the entries' sections name ([`Told`]).
    images: [Option<crate::update::Image>; IMAGES],
    params: NeighbourParams,
    /// The entry kept whatever its age ([`Neighbours::pin`]).
    pinned: Option<NodeId>,
}

/// What the node that hears a newcomer is, which the eviction steps ask
/// (spec "Neighbour table").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hearer {
    /// It is sleepy: a relay that holds mail takes the place of a sleepy
    /// node with an anchor.
    pub sleepy: bool,
    /// It reads the positions it hears: one that knows no position keeps
    /// them unread, and no distance of them decides an eviction (spec
    /// "Positions on the wire").
    pub reads: bool,
}

impl Neighbours {
    /// An empty table.
    pub const fn new(params: NeighbourParams) -> Neighbours {
        Neighbours {
            slots: [None; NEIGHBOURS],
            images: [None; IMAGES],
            params,
            pinned: None,
        }
    }

    /// What [`Neighbours::new`] builds, made where the table lies, with
    /// no copy of it on the stack.
    pub fn reset(&mut self, params: NeighbourParams) {
        self.slots.fill(None);
        self.images.fill(None);
        self.params = params;
        self.pinned = None;
    }

    /// The parameters.
    pub fn params(&self) -> &NeighbourParams {
        &self.params
    }

    /// Number of entries, expired ones not yet removed included.
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    /// Whether there are no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// All entries with their slots, in slot order.
    pub fn slots(&self) -> impl Iterator<Item = (usize, &Neighbour)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.as_ref().map(|n| (i, n)))
    }

    /// All entries, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = &Neighbour> {
        self.slots.iter().flatten()
    }

    /// The entry in `slot`.
    pub fn slot(&self, slot: usize) -> Option<&Neighbour> {
        self.slots.get(slot)?.as_ref()
    }

    /// The slot of `id`.
    pub fn slot_of(&self, id: NodeId) -> Option<usize> {
        self.by_id(id).map(|(i, _)| i)
    }

    /// A heartbeat of `id` carried `section`, at `now`.
    pub fn section_heard(&mut self, id: NodeId, section: crate::update::Section, now: Instant) {
        let Some(i) = self.slot_of(id) else {
            return;
        };
        let Some(old) = self.slots[i].as_ref().map(|n| (n.update, self.section(n))) else {
            return;
        };
        // Its own image no longer counts as named while its new one is placed.
        if let Some(n) = &mut self.slots[i] {
            n.update = Told::NONE;
        }
        let image = section.image.map_or(NO_IMAGE, |m| self.place(m));
        if let Some(n) = &mut self.slots[i] {
            // Rounded down, so that a gatherer is never taken for stalled
            // before it is.
            let same = old.1.is_some_and(|u| {
                u.image == section.image && (u.complete, u.have) == (section.complete, section.have)
            });
            let since = (now.since(old.0.at).as_micros() / 1_000_000).min(u16::MAX.into()) as u16;
            n.still_s = match same {
                true => n.still_s.saturating_add(since),
                false => 0,
            };
            n.update = Told {
                heard: true,
                at: now,
                runs: section.runs,
                image,
                complete: section.complete,
                have: section.have,
            };
        }
    }

    /// The place of `image` among the images kept: its own, a free one, or
    /// the lowest version's if that is below it, whose entries then name
    /// none; else none.
    fn place(&mut self, image: crate::update::Image) -> u8 {
        if let Some(k) = self.images.iter().position(|m| *m == Some(image)) {
            return k as u8;
        }
        let named = |k: usize| {
            self.slots
                .iter()
                .flatten()
                .any(|n| n.update.heard && usize::from(n.update.image) == k)
        };
        let free = (0..IMAGES).find(|&k| self.images[k].is_none() || !named(k));
        let k = match free {
            Some(k) => k,
            None => {
                let (k, lowest) = self
                    .images
                    .iter()
                    .enumerate()
                    .filter_map(|(k, m)| m.map(|m| (k, m.version)))
                    .min_by_key(|x| x.1)
                    .unwrap_or((0, 0));
                if lowest >= image.version {
                    return NO_IMAGE;
                }
                for n in self.slots.iter_mut().flatten() {
                    if usize::from(n.update.image) == k {
                        n.update.image = NO_IMAGE;
                    }
                }
                k
            }
        };
        self.images[k] = Some(image);
        k as u8
    }

    /// The images the entries' sections name, at most [`IMAGES`].
    pub fn images(&self) -> impl Iterator<Item = crate::update::Image> + '_ {
        self.images.iter().flatten().copied()
    }

    /// The section `n`'s last heartbeat that carried one said.
    pub fn section(&self, n: &Neighbour) -> Option<crate::update::Section> {
        let t = n.update;
        t.heard.then_some(crate::update::Section {
            runs: t.runs,
            image: self.images.get(usize::from(t.image)).copied().flatten(),
            complete: t.complete,
            have: t.have,
        })
    }

    /// How long `n`'s section has told the same image, blocks and pieces,
    /// at `now`; none if none was heard since its entry was made.
    pub fn section_still(n: &Neighbour, now: Instant) -> Option<crate::time::Duration> {
        let told = crate::time::Duration::from_secs(n.still_s.into());
        n.update.heard.then(|| told + now.since(n.update.at))
    }

    /// When `n`'s last heartbeat that carried a section was heard.
    pub fn section_at(n: &Neighbour) -> Option<Instant> {
        n.update.heard.then_some(n.update.at)
    }

    /// The entry for `id`.
    pub fn get(&self, id: NodeId) -> Option<&Neighbour> {
        self.by_id(id).map(|(_, n)| n)
    }

    /// The slot and entry of `id`.
    pub fn by_id(&self, id: NodeId) -> Option<(usize, &Neighbour)> {
        self.slots().find(|(_, n)| n.id == id)
    }

    /// Whether `n` is demoted at `now`.
    pub fn is_demoted(&self, n: &Neighbour, now: Instant) -> bool {
        n.fail_count >= self.params.demote_after && now.since(n.demoted_at) < self.params.demotion
    }

    /// The averaged RSSI, dBm, from which a neighbour has margin, with the
    /// noise floor at `noise_floor_dbm` (spec "Neighbour table").
    pub fn margin_dbm(noise_floor_dbm: i16) -> f32 {
        noise_floor_dbm as f32 + full_frame_rssi_above_noise_db()
    }

    /// Whether `n` has margin with the noise floor at `noise_floor_dbm`.
    pub fn has_margin(n: &Neighbour, noise_floor_dbm: i16) -> bool {
        n.rssi >= Neighbours::margin_dbm(noise_floor_dbm)
    }

    /// Whether `n` is banned at `now`.
    pub fn is_banned(&self, n: &Neighbour, now: Instant) -> bool {
        now < n.banned_until
    }

    /// Whether `n` has expired at `now`.
    pub fn is_expired(&self, n: &Neighbour, now: Instant) -> bool {
        !self.is_pinned(n) && now.since(n.last_heard) >= self.expire_after(n)
    }

    fn expire_after(&self, n: &Neighbour) -> Duration {
        if n.in_anchorless_mode() {
            self.params.anchorless_expire_after
        } else if n.sleepy() {
            self.params.sleepy_expire_after
        } else {
            self.params.expire_after
        }
    }

    /// Keep the entry of `id`, if any, whatever its age and against any
    /// newcomer: this node's own anchor (spec "Relay choice"). `None`
    /// keeps none.
    pub fn pin(&mut self, id: Option<NodeId>) {
        self.pinned = id;
    }

    /// Whether `n` is the entry kept against any newcomer.
    fn is_pinned(&self, n: &Neighbour) -> bool {
        Some(n.id) == self.pinned
    }

    /// Neighbours that work at `now`, with their slots: live and not
    /// demoted. The owner rule (spec "Owner") looks only at these.
    pub fn candidates(&self, now: Instant) -> impl Iterator<Item = (usize, &Neighbour)> {
        self.live(now)
            .filter(move |(_, n)| !self.is_demoted(n, now))
    }

    /// Entries not expired at `now`, demoted or not, live or not, with
    /// their slots: what updates over the mesh and the phone link's
    /// Neighbours count.
    pub fn unexpired(&self, now: Instant) -> impl Iterator<Item = (usize, &Neighbour)> {
        self.slots().filter(move |(_, n)| !self.is_expired(n, now))
    }

    /// Live entries at `now`, demoted or not, with their slots: not
    /// expired, and sharing a format with this node, so that it can read
    /// what this node sends it (spec "Neighbour table", Live).
    pub fn live(&self, now: Instant) -> impl Iterator<Item = (usize, &Neighbour)> {
        self.unexpired(now).filter(|(_, n)| n.shares())
    }

    /// Whether `n` is live at `now` ([`Neighbours::live`]).
    pub fn is_live(&self, n: &Neighbour, now: Instant) -> bool {
        !self.is_expired(n, now) && n.shares()
    }

    /// The live entries that are a way on ([`Neighbour::way_on`]): those
    /// routing weighs, and the neighbours an application's message needs.
    pub fn ways_on(&self, now: Instant) -> impl Iterator<Item = (usize, &Neighbour)> {
        self.live(now).filter(|(_, n)| n.way_on())
    }

    /// A heartbeat from `hb.id` at `position` was heard at `now` with
    /// packet RSSI `rssi`, by a node that is as `by` says. Refreshes its
    /// entry, or adds it; a sleepy node with an anchor only into a free
    /// slot, and a sleepy node's burst not at all (spec "Neighbour table").
    pub fn heard(
        &mut self,
        hb: &Heartbeat,
        position: Position,
        rssi: i16,
        plane: &LocalPlane,
        now: Instant,
        by: Hearer,
    ) -> Heard {
        if let Some(i) = self.slot_of(hb.id) {
            if let Some(n) = &mut self.slots[i] {
                if n.position != position {
                    n.position = position;
                    n.local = plane.point(position);
                }
                n.home = hb.home;
                n.formats = hb.formats;
                n.map_point = hb.map_point;
                let anchorless = hb.anchorless();
                let (min, max) = self.params.anchorless_rotations();
                let gap = now.since(n.beat_at);
                let alone = n.in_anchorless_mode();
                // A burst asks for answers to the ping alone: of an
                // anchorless node it is no beat, counted for its rotations
                // or answered with the long preamble, and it does not put
                // the node in anchorless mode (spec "Heartbeat", "Beats").
                n.beats = (n.beats + 1).min(BEATS);
                n.rotations = match (anchorless, hb.ping) {
                    (false, _) => 0,
                    // As it was: 0 unless it is in anchorless mode.
                    (true, true) => n.rotations,
                    (true, false) if !alone => 1,
                    // On this channel twice in one rotation: no new one.
                    (true, false) if gap < min => n.rotations,
                    // A rotation missed: not consecutive.
                    (true, false) if gap > max => 1,
                    _ => (n.rotations + 1).min(BEATS),
                };
                n.role = hb.role;
                n.carried = hb.carried;
                if !hb.ping {
                    n.answered = 0;
                }
                n.unanswered = false;
                n.last_heard = now;
                n.beat_in_listen = true;
                n.rssi = average(n.rssi, rssi);
            }
            return Heard::Refreshed(i);
        }
        if hb.sleepy() && hb.ping {
            // It looks for neighbours and is no way on: as it chooses an
            // anchor, every relay in reach would keep it.
            return Heard::Rejected;
        }
        let new = Neighbour {
            id: hb.id,
            position,
            local: plane.point(position),
            home: hb.home,
            formats: hb.formats,
            map_point: hb.map_point,
            role: hb.role,
            update: Told::NONE,
            last_heard: now,
            demoted_at: Instant::ZERO,
            banned_until: Instant::ZERO,
            rssi: rssi as f32,
            fail_count: 0,
            carried: hb.carried,
            beats: 1,
            rotations: u8::from(hb.anchorless()),
            beat_at: now,
            beat_on: hb.home,
            beat: Beat::Heard,
            away_base: None,
            answered: 0,
            service: FIRST_SERVICE,
            told: 0,
            taken_at: Instant::ZERO,
            line_end: Instant::ZERO,
            unanswered: false,
            ask: false,
            still_s: 0,
            tell: false,
            beat_in_listen: true,
        };
        if let Some(i) = self.slots.iter().position(Option::is_none) {
            self.slots[i] = Some(new);
            return Heard::Added(i);
        }
        if self.pinned == Some(new.id) {
            // This node's own anchor, heard back after a reboot that kept
            // no entry of it (spec "Neighbour table", eviction).
            let oldest = self
                .slots()
                .min_by_key(|(_, n)| n.last_heard)
                .map(|(i, _)| i);
            if let Some(i) = oldest {
                if let Some(old) = self.slots[i].replace(new) {
                    return Heard::Replaced(i, old, GaveWay::Anchor);
                }
            }
        }
        if new.last_resort() {
            return Heard::Rejected;
        }
        match self.victim(&new, by, now) {
            Some((i, step)) => match self.slots[i].replace(new) {
                Some(old) => Heard::Replaced(i, old, step),
                None => Heard::Added(i),
            },
            None => Heard::Rejected,
        }
    }

    /// A heartbeat of `id` that times its slots, every `interval`, was
    /// heard on channel `on`, starting at `started`, `since` after its
    /// slot there (spec "Heartbeat", slots). Its latest slot on any channel
    /// at or before then is kept, so that the clocks' drift is reckoned
    /// from within an interval of the heartbeat. On a clock that has run
    /// less than that interval, as when a node hears its neighbours soon
    /// after its boot, that slot may fall before the clock's zero: the
    /// first slot after it is kept, on the next channel, an interval later,
    /// and marked as still to come, so that it is the next on its channel
    /// ([`Self::next_beat`]).
    pub fn slot_heard(
        &mut self,
        id: NodeId,
        on: Channel,
        started: Instant,
        since: Duration,
        interval: Duration,
    ) {
        let every = interval.as_micros().max(1);
        let (whole, part) = (since.as_micros() / every, since.as_micros() % every);
        let (at, steps, ahead) = match started.as_micros().checked_sub(part) {
            Some(at) => (at, whole, false),
            None => (started.as_micros() + every - part, whole + 1, true),
        };
        let beat_on = (u64::from(on.index()) + steps) % u64::from(CHANNELS);
        if let Some(n) = self.entry_mut(id) {
            n.beat_at = Instant::from_micros(at);
            n.beat_on = Channel::new(beat_on as u8).unwrap_or(on);
            n.beat = match ahead {
                true => Beat::SlotAhead,
                false => Beat::Slot,
            };
            n.away_base = None;
        }
    }

    /// A beat of the sleepy node `id` was heard on channel `on`, starting
    /// at `now`: it times no slot.
    pub fn beat_heard(&mut self, id: NodeId, on: Channel, now: Instant) {
        if let Some(n) = self.entry_mut(id) {
            n.beat_at = now;
            n.beat_on = on;
            n.beat = Beat::Heard;
            n.away_base = None;
        }
    }

    /// The slot of `id`'s heartbeat on channel `on`, due at `at`, has
    /// passed: its next there comes a rotation later.
    pub fn slot_passed(&mut self, id: NodeId, at: Instant, on: Channel) {
        if let Some(n) = self.entry_mut(id) {
            n.beat_at = at;
            n.beat_on = on;
            if n.slotted() {
                n.beat = Beat::Slot;
            }
            n.away_base = None;
        }
    }

    /// The window of `id`'s next heartbeat on this channel opened with the
    /// radio away `away_us` in all so far, or has not opened, `None`.
    pub fn window_opened(&mut self, id: NodeId, away_us: Option<u32>) {
        if let Some(n) = self.entry_mut(id) {
            n.away_base = away_us;
        }
    }

    /// A heartbeat of `id` was due on this node's channel and not heard:
    /// a reading at `floor_dbm` weighted by `heard_chance`, the share of
    /// its window the radio listened through (spec "Neighbour table").
    pub fn missed(&mut self, id: NodeId, floor_dbm: i16, heard_chance: f32) {
        if let Some(n) = self.entry_mut(id) {
            n.rssi += (floor_dbm as f32 - n.rssi) * heard_chance.clamp(0.0, 1.0) / 2.0;
        }
    }

    /// When the next heartbeat of `n`, which steps through the channels
    /// one a heartbeat at its fixed `interval` (spec "Heartbeat"), comes to
    /// channel `ch`, after the last one heard.
    pub fn next_beat(n: &Neighbour, interval: Duration, ch: Channel) -> Instant {
        let steps = (ch.index() + CHANNELS - n.beat_on.index()) % CHANNELS;
        let steps = if steps == 0 && n.beat != Beat::SlotAhead {
            CHANNELS
        } else {
            steps
        };
        n.beat_at + interval.mul(steps as u64)
    }

    /// The next answer due to a neighbour in anchorless mode (spec
    /// "Heartbeat", "Sleepy nodes alone"): the `k`-th, counted from 0,
    /// `k` × `every` after the start of its last beat, for the first
    /// `answers`. Its ID, its home, where it listens, and when; none before
    /// its first anchorless beat, and none to a node that shares no
    /// format. The answers end long before the entry expires, so expiry
    /// is not checked.
    pub fn answer_due(&self, every: Duration, answers: u8) -> Option<(NodeId, Channel, Instant)> {
        self.iter()
            .filter(|n| n.in_anchorless_mode() && n.shares() && n.answered < answers)
            .map(|n| (n.id, n.home, n.beat_at + every.mul(n.answered as u64)))
            .min_by_key(|&(_, _, at)| at)
    }

    /// An answer to `id` went at `now`, or was given up: the next is due
    /// `every` after the start of its beat for each sent, and never before
    /// one `every` from now.
    pub fn answer_sent(&mut self, id: NodeId, now: Instant, every: Duration) {
        if let Some(n) = self.entry_mut(id) {
            let past = now.since(n.beat_at).as_micros() / every.as_micros().max(1);
            n.answered = n.answered.saturating_add(1).max(past.min(254) as u8 + 1);
        }
    }

    /// `id` answered this relay at `now`: an ACK to it, or a DATA
    /// addressed to it. Its failures in a row are over and any demotion
    /// lifts (spec "Neighbour table").
    pub fn answered(&mut self, id: NodeId, now: Instant) {
        if let Some(n) = self.entry_mut(id) {
            n.fail_count = 0;
            n.unanswered = false;
            n.last_heard = n.last_heard.max(now);
        }
    }

    /// A DATA or ACK frame from neighbour `id` was heard with packet RSSI
    /// `rssi`.
    pub fn frame_heard(&mut self, id: NodeId, rssi: i16) {
        if let Some(n) = self.entry_mut(id) {
            n.rssi = average(n.rssi, rssi);
        }
    }

    /// A packet from neighbour `id` gave its home channel in `aux` (spec
    /// "Packet formats"): that is where it listens now, newer than its last
    /// heartbeat if it has moved since.
    pub fn home_heard(&mut self, id: NodeId, home: Channel) {
        if let Some(n) = self.entry_mut(id) {
            n.home = home;
        }
    }

    /// `id` took a hand-over from this relay at `now` of a message that
    /// began to wait for it here at `since`: one sample of its service
    /// time (spec "Neighbour table").
    pub fn took(&mut self, id: NodeId, since: Instant, now: Instant) {
        if let Some(n) = self.entry_mut(id) {
            let told = SERVICE_UNIT.mul(n.told as u64);
            let sample = (now.since(since.max(n.taken_at)) - told).min(LONGEST_TOLD);
            let sample = (sample.as_micros() / SERVICE_UNIT.as_micros()) as i64;
            n.told = 0;
            let old = n.service as i64;
            let step = (sample - old) / SERVICE_TAKES as i64;
            n.service = (old + step).clamp(0, u32::MAX as i64) as u32;
            n.taken_at = now;
        }
    }

    /// How long this relay takes to get one message through to `id` now:
    /// its service time, or the time the message waiting for `id` here
    /// since `oldest` has waited, its refusals' waits aside, if that is
    /// longer, so that a rising load is seen before the next take (spec
    /// "Bans"). `None` if `id` is not in the table.
    pub fn service_now(
        &self,
        id: NodeId,
        oldest: Option<Instant>,
        now: Instant,
    ) -> Option<Duration> {
        let n = self.get(id)?;
        // What its refusals made the message wait is its own line, told
        // here: not this relay's service time.
        let told = SERVICE_UNIT.mul(n.told as u64).min(LONGEST_TOLD) - n.banned_until.since(now);
        let waited = oldest.map_or(Duration::ZERO, |t| now.since(t.max(n.taken_at)) - told);
        Some(n.service().max(waited).min(LONGEST_TOLD))
    }

    /// A refusal for want of `id` as the way on, told at `now`, the
    /// messages queued for it here taking `queue` to go: the place it
    /// gives its sender in `id`'s line, from now, and the service time
    /// that spaced it (spec "Bans"). Places are at least a ban apart, since
    /// closer ones would be told the same wait and come back together; a
    /// place is at most `limit` from now. `None` if `id` is not in the
    /// table.
    pub fn place_in_line(
        &mut self,
        id: NodeId,
        queue: Duration,
        oldest: Option<Instant>,
        limit: Duration,
        now: Instant,
    ) -> Option<(Duration, Duration)> {
        let service = self.service_now(id, oldest, now)?;
        let n = self.entry_mut(id)?;
        let place = (n.line_end.max(now) + service.max(BAN)).max(now + queue);
        n.line_end = place.min(now + limit);
        Some((n.line_end.since(now), service))
    }

    /// Set `id`'s service time, for tests of what it decides.
    #[cfg(test)]
    pub(crate) fn set_service(&mut self, id: NodeId, service: Duration) {
        if let Some(n) = self.entry_mut(id) {
            n.service = (service.as_micros() / SERVICE_UNIT.as_micros()) as u32;
        }
    }

    /// `id` refused a hand-over, telling this relay to wait `wait`: not
    /// part of its service time ([`Neighbours::took`]).
    pub fn told(&mut self, id: NodeId, wait: Duration) {
        if let Some(n) = self.entry_mut(id) {
            let units = wait.as_micros() / SERVICE_UNIT.as_micros();
            n.told = (n.told as u64 + units).min(u32::MAX as u64) as u32;
        }
    }

    /// `id` refused a hand-over: banned until `until`.
    pub fn refused(&mut self, id: NodeId, until: Instant) {
        if let Some(n) = self.entry_mut(id) {
            n.banned_until = until;
        }
    }

    /// A hand-over to `id` failed at `now`: it is banned, longer after each
    /// failure in a row (spec "Bans"). Returns whether it is now demoted,
    /// or `None` if it is not in the table.
    pub fn failed(&mut self, id: NodeId, now: Instant) -> Option<bool> {
        let params = self.params;
        let n = self.entry_mut(id)?;
        if n.fail_count >= params.demote_after && now.since(n.demoted_at) >= params.demotion {
            n.fail_count = 0;
        }
        n.fail_count = n.fail_count.saturating_add(1);
        if n.fail_count >= params.demote_after {
            n.demoted_at = now;
        }
        n.banned_until = n.banned_until.max(now + hold(n.fail_count));
        Some(n.fail_count >= params.demote_after)
    }

    /// A hand-over to the sleepy `id` with the long preamble went
    /// unanswered ([`Neighbour::unanswered`]).
    pub fn unanswered(&mut self, id: NodeId) {
        if let Some(n) = self.entry_mut(id) {
            n.unanswered = true;
        }
    }

    /// This node's listen for its anchor begins: no heartbeat is heard in
    /// it yet.
    pub fn listen_begins(&mut self) {
        for n in self.slots.iter_mut().flatten() {
            n.beat_in_listen = false;
        }
    }

    /// Remove the entry of `id`, if any.
    pub fn forget(&mut self, id: NodeId) {
        if let Some(i) = self.slot_of(id) {
            self.slots[i] = None;
        }
    }

    /// Remove every entry expired at `now`.
    pub fn expire(&mut self, now: Instant) {
        for i in 0..NEIGHBOURS {
            if self.slots[i].is_some_and(|n| self.is_expired(&n, now)) {
                self.slots[i] = None;
            }
        }
    }

    /// When the entry of `id` expires, if there is one and it is not kept.
    pub fn expiry_of(&self, id: NodeId) -> Option<Instant> {
        self.get(id)
            .filter(|n| !self.is_pinned(n))
            .map(|n| n.last_heard + self.expire_after(n))
    }

    /// When the last way on expires, so that none is live: `None` while
    /// one is kept whatever its age, and the start of time with none.
    pub fn last_way_expiry(&self) -> Option<Instant> {
        let mut last = Instant::ZERO;
        for n in self.iter().filter(|n| n.way_on() && n.shares()) {
            if self.is_pinned(n) {
                return None;
            }
            last = last.max(n.last_heard + self.expire_after(n));
        }
        Some(last)
    }

    /// When the next entry expires, if any.
    pub fn next_expiry(&self) -> Option<Instant> {
        self.iter()
            .filter(|n| !self.is_pinned(n))
            .map(|n| n.last_heard + self.expire_after(n))
            .min()
    }

    /// Each position rebuilt from its short form near `near`, for a node
    /// that has just learned where it is (spec "Positions on the wire").
    pub fn rebuild(&mut self, near: Position) {
        for n in self.slots.iter_mut().flatten() {
            n.position = Position::from_short(n.position.short(), near);
        }
    }

    /// Recompute every entry's local point after own position changed.
    pub fn replane(&mut self, plane: &LocalPlane) {
        for n in self.slots.iter_mut().flatten() {
            n.local = plane.point(n.position);
        }
    }

    /// Mark live neighbour `id` to be asked for its status, `tell` false,
    /// or told this node's, `tell` true (spec "Neighbour status"); whether it is
    /// one.
    pub fn status_due(&mut self, id: NodeId, tell: bool, now: Instant) -> bool {
        let live = self.get(id).is_some_and(|n| self.is_live(n, now));
        match self.entry_mut(id).filter(|_| live) {
            Some(n) if tell => n.tell = true,
            Some(n) => n.ask = true,
            None => return false,
        }
        true
    }

    /// Whether an answer to a neighbour's question is due.
    pub fn tells(&self) -> bool {
        self.iter().any(|n| n.tell)
    }

    /// The next status frame due: to a live neighbour, an answer before a
    /// question, and a question only if `asks`, as `(id, tell)`. Marks of
    /// neighbours no longer live are cleared.
    pub fn next_status(&mut self, now: Instant, asks: bool) -> Option<(NodeId, bool)> {
        let mut next = None;
        for i in 0..NEIGHBOURS {
            let Some(n) = self.slots[i].as_ref().filter(|n| n.ask || n.tell) else {
                continue;
            };
            if !self.is_live(n, now) {
                let n = self.slots[i].as_mut().expect("an entry");
                (n.ask, n.tell) = (false, false);
                continue;
            }
            if n.tell {
                return Some((n.id, true));
            }
            if asks {
                next = next.or(Some((n.id, false)));
            }
        }
        next
    }

    /// The status frame to `id` went, or was given up.
    pub fn status_gone(&mut self, id: NodeId, tell: bool) {
        if let Some(n) = self.entry_mut(id) {
            match tell {
                true => n.tell = false,
                false => n.ask = false,
            }
        }
    }

    fn entry_mut(&mut self, id: NodeId) -> Option<&mut Neighbour> {
        self.slots.iter_mut().flatten().find(|n| n.id == id)
    }
}

/// Where each field of a neighbour entry kept across a reset begins
/// ([`Neighbours::kept`]): its slot, its ID, its position, its home channel,
/// its formats' byte, its flags, [`KEPT_TIMES`] times, and what it counts.
const AT_SLOT: usize = 0;
const AT_ID: usize = AT_SLOT + 1;
const AT_POSITION: usize = AT_ID + 6;
const AT_HOME: usize = AT_POSITION + 7;
const AT_FORMAT: usize = AT_HOME + 1;
const AT_FLAGS: usize = AT_FORMAT + 1;
const AT_TIMES: usize = AT_FLAGS + 1;
const AT_RSSI: usize = AT_TIMES + KEPT_TIMES * super::kept::LEN;
const AT_FAIL_COUNT: usize = AT_RSSI + 4;
const AT_BEATS: usize = AT_FAIL_COUNT + 1;
const AT_ROTATIONS: usize = AT_BEATS + 1;
const AT_BEAT_ON: usize = AT_ROTATIONS + 1;
const AT_ANSWERED: usize = AT_BEAT_ON + 1;
const AT_SERVICE: usize = AT_ANSWERED + 1;
const AT_TOLD: usize = AT_SERVICE + 4;

/// The times kept of an entry, in this order: last heard, demoted, banned
/// until, its beat, taken, and its line's end.
const KEPT_TIMES: usize = 6;
const LAST_HEARD: usize = 0;
const DEMOTED_AT: usize = 1;
const BANNED_UNTIL: usize = 2;
const BEAT_AT: usize = 3;
const TAKEN_AT: usize = 4;
const LINE_END: usize = 5;

/// Bytes of a neighbour entry kept across a reset ([`Neighbours::kept`]).
pub const KEPT_LEN: usize = AT_TOLD + 4;

const _: () = assert!(KEPT_LEN == 58);

const MAP_POINT: u8 = 1;
const SLEEPY: u8 = 2;
const ANCHORLESS: u8 = 4;
const CARRIED: u8 = 8;
const SLOTTED: u8 = 16;
const UNANSWERED: u8 = 32;
const LEAVING: u8 = 64;

impl Neighbours {
    /// Every entry as kept across a reset, taken at `now`, with its slot,
    /// which the records' tried sets name (`tables/records.rs`). Its local
    /// point is the plane's, its section is heard again with its next
    /// heartbeat that carries one, how long the radio had been away when
    /// its window opened is the radio's before the reset, and a status
    /// asked or owed went with the application's link: none is kept.
    pub fn kept(&self, now: Instant) -> impl Iterator<Item = [u8; KEPT_LEN]> + '_ {
        use super::kept::{put, Round, LEN};
        self.slots().map(move |(slot, n)| {
            let mut b = [0u8; KEPT_LEN];
            b[AT_SLOT] = slot as u8;
            b[AT_ID..AT_POSITION].copy_from_slice(&n.id.0);
            b[AT_POSITION..AT_HOME].copy_from_slice(&n.position.encode());
            b[AT_HOME] = n.home.index();
            b[AT_FORMAT] = n.formats.0;
            let flags = [
                (n.map_point, MAP_POINT),
                (n.sleepy(), SLEEPY),
                (n.anchorless(), ANCHORLESS),
                (n.carried, CARRIED),
                (n.slotted(), SLOTTED),
                (n.unanswered, UNANSWERED),
                (n.leaving(), LEAVING),
            ];
            b[AT_FLAGS] = flags
                .iter()
                .filter(|(on, _)| *on)
                .fold(0, |f, (_, bit)| f | bit);
            for (k, t, round) in [
                (LAST_HEARD, n.last_heard, Round::Earlier),
                (DEMOTED_AT, n.demoted_at, Round::Earlier),
                (BANNED_UNTIL, n.banned_until, Round::Later),
                (BEAT_AT, n.beat_at, Round::Earlier),
                (TAKEN_AT, n.taken_at, Round::Earlier),
                (LINE_END, n.line_end, Round::Later),
            ] {
                put(&mut b[AT_TIMES + k * LEN..], t, now, round);
            }
            b[AT_RSSI..AT_FAIL_COUNT].copy_from_slice(&n.rssi.to_bits().to_be_bytes());
            b[AT_FAIL_COUNT] = n.fail_count;
            b[AT_BEATS] = n.beats;
            b[AT_ROTATIONS] = n.rotations;
            b[AT_BEAT_ON] = n.beat_on.index();
            b[AT_ANSWERED] = n.answered;
            b[AT_SERVICE..AT_TOLD].copy_from_slice(&n.service.to_be_bytes());
            b[AT_TOLD..].copy_from_slice(&n.told.to_be_bytes());
            b
        })
    }

    /// Put back an entry [`Neighbours::kept`] gave, taken at `then`, into
    /// its slot, its local point on `plane`: its slot's entry, or `None`
    /// if the slot is taken or out of the table, or the entry has expired
    /// by `now` or was last heard before the clock's epoch.
    pub fn restore(
        &mut self,
        b: &[u8; KEPT_LEN],
        then: super::kept::Then,
        plane: &LocalPlane,
        now: Instant,
    ) -> Option<&Neighbour> {
        use super::kept::{get, LEN};
        let slot = usize::from(b[AT_SLOT]);
        if self.slots.get(slot)?.is_some() {
            return None;
        }
        let word = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let at = |k: usize| get(&b[AT_TIMES + k * LEN..], then);
        let position = Position::decode(b[AT_POSITION..AT_HOME].try_into().ok()?);
        let flag = |bit: u8| b[AT_FLAGS] & bit != 0;
        let n = Neighbour {
            id: NodeId(b[AT_ID..AT_POSITION].try_into().ok()?),
            position,
            local: plane.point(position),
            home: Channel::new(b[AT_HOME])?,
            formats: Formats(b[AT_FORMAT]),
            map_point: flag(MAP_POINT),
            update: Told::NONE,
            last_heard: at(LAST_HEARD)?,
            demoted_at: at(DEMOTED_AT).unwrap_or(Instant::ZERO),
            banned_until: at(BANNED_UNTIL).unwrap_or(Instant::ZERO),
            rssi: f32::from_bits(word(AT_RSSI)),
            fail_count: b[AT_FAIL_COUNT],
            // Until its next heartbeat, as any.
            role: match (flag(SLEEPY), flag(ANCHORLESS), flag(LEAVING)) {
                (true, true, _) => HeartbeatRole::Anchorless,
                (true, false, _) => HeartbeatRole::Sleepy,
                (false, _, true) => HeartbeatRole::Leaving,
                (false, _, false) => HeartbeatRole::Relay,
            },
            carried: flag(CARRIED),
            beats: b[AT_BEATS],
            rotations: b[AT_ROTATIONS],
            beat_at: at(BEAT_AT).unwrap_or(Instant::ZERO),
            beat_on: Channel::new(b[AT_BEAT_ON])?,
            // Its slots are timed from a heartbeat the clock still holds. A
            // slot still ahead is kept as one passed, as that never matters
            // where tables are kept: it is ahead only on a clock that has run
            // less than an interval, at most 15 s, and a driver that keeps
            // tables starts its clock 1 200.9 s before the boot
            // (`remembered_within`). The simulator's clocks start at zero,
            // but its swap, at least 51.6 s, outlasts the interval, so the
            // slot has passed by the boot, and `Node::remember` steps it on
            // as it would have.
            beat: match flag(SLOTTED) && at(BEAT_AT).is_some() {
                true => Beat::Slot,
                false => Beat::Heard,
            },
            away_base: None,
            answered: b[AT_ANSWERED],
            service: word(AT_SERVICE),
            told: word(AT_TOLD),
            taken_at: at(TAKEN_AT).unwrap_or(Instant::ZERO),
            line_end: at(LINE_END).unwrap_or(Instant::ZERO),
            unanswered: flag(UNANSWERED),
            ask: false,
            still_s: 0,
            tell: false,
            beat_in_listen: false,
        };
        if self.slot_of(n.id).is_some() || self.is_expired(&n, now) {
            return None;
        }
        self.slots[slot] = Some(n);
        self.slots[slot].as_ref()
    }
}

/// `avg` with a new reading `dbm` counting half.
fn average(avg: f32, dbm: i16) -> f32 {
    (avg + dbm as f32) / 2.0
}

impl Neighbours {
    /// The slot a newcomer `new` takes in a full table at `now`, and the
    /// step that gave it: the least recently heard entry of the first step
    /// that has one, this node's own anchor never among them (spec
    /// "Neighbour table", eviction).
    fn victim(&self, new: &Neighbour, by: Hearer, now: Instant) -> Option<(usize, GaveWay)> {
        let r2 = OWNER_RADIUS_M * OWNER_RADIUS_M;
        let near = |n: &Neighbour| n.local.distance2(Default::default()) <= r2;
        let gives_way = |step: GaveWay, n: &Neighbour| match step {
            GaveWay::Demoted => self.is_demoted(n, now),
            GaveWay::Silent => now.since(n.last_heard) >= self.params.stale_after,
            GaveWay::Sleepy => by.sleepy && new.holds_mail() && n.last_resort(),
            // A node that reads no positions knows no distance.
            GaveWay::Far => by.reads && new.holds_mail() && near(new) && !near(n),
            // Not a step: the anchor takes its place before them (`heard`).
            GaveWay::Anchor => false,
        };
        [
            GaveWay::Demoted,
            GaveWay::Silent,
            GaveWay::Sleepy,
            GaveWay::Far,
        ]
        .into_iter()
        .find_map(|step| {
            self.slots()
                .filter(|(_, n)| !self.is_pinned(n) && gives_way(step, n))
                .min_by_key(|(_, n)| n.last_heard)
                .map(|(i, _)| (i, step))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::DEMOTE_AFTER_FAILURES;

    /// A relay that reads positions, as the tests hear by unless they say.
    const RELAY: Hearer = Hearer {
        sleepy: false,
        reads: true,
    };

    fn params() -> NeighbourParams {
        NeighbourParams::from_config(&Config::default())
    }

    /// Neighbour `i`'s heartbeat, its position and ID following from `i`.
    fn hb(i: i32, home: u8) -> (Heartbeat, Position) {
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(home).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: Some(0),
            id: id(i),
            short: pos(i).short(),
            section: None,
        };
        (hb, pos(i))
    }

    /// Hear anchorless node `i`'s heartbeat.
    fn hear_anchorless(t: &mut Neighbours, i: i32, rssi: i16, now: Instant) -> Heard {
        let (hb, p) = hb(i, 0);
        let hb = Heartbeat {
            role: HeartbeatRole::Anchorless,
            carried: false,
            ..hb
        };
        t.heard(&hb, p, rssi, &plane(), now, RELAY)
    }

    /// A neighbour's entry says it is leaving the air while its last
    /// heartbeat did: a heartbeat that tells it a relay, from a node come
    /// back or one that never left, clears it (spec "Neighbour table").
    #[test]
    fn the_last_heartbeat_says_whether_it_is_leaving() {
        let mut t = Neighbours::new(params());
        let (hb, p) = hb(1, 0);
        let mut at = Instant::ZERO;
        for leaving in [true, true, false, true] {
            at += Duration::from_secs(10);
            t.heard(
                &Heartbeat {
                    role: if leaving {
                        HeartbeatRole::Leaving
                    } else {
                        HeartbeatRole::Relay
                    },
                    ..hb
                },
                p,
                -90,
                &plane(),
                at,
                RELAY,
            );
            let n = t.get(id(1)).unwrap();
            assert_eq!(n.leaving(), leaving);
            assert!(!t.is_banned(n, at) && !t.is_demoted(n, at));
        }
    }

    /// A neighbour heard on channel 3 is next on channel 5 two intervals
    /// later, and on channel 3 itself a whole rotation later.
    #[test]
    fn the_next_heartbeat_follows_the_rotation() {
        let mut t = Neighbours::new(params());
        let (hb, p) = hb(1, 0);
        t.heard(&hb, p, -90, &plane(), Instant::ZERO, RELAY);
        let at = Instant::from_micros(7_000_000);
        let interval = Duration::from_secs(10);
        t.slot_heard(
            id(1),
            Channel::new(3).unwrap(),
            at,
            Duration::ZERO,
            interval,
        );
        let n = *t.get(id(1)).unwrap();
        let next = |c| Neighbours::next_beat(&n, interval, Channel::new(c).unwrap());
        assert_eq!(next(5), at + interval.mul(2));
        assert_eq!(next(3), at + interval.mul(CHANNELS as u64));
        assert_eq!(next(2), at + interval.mul(CHANNELS as u64 - 1));
    }

    /// A heartbeat that came `since` after its slot on its channel times
    /// the same slots as one on time would have, for every count of
    /// intervals it came after, and keeps the latest slot before it, on
    /// whichever channel, as the base of the clocks' drift.
    #[test]
    fn a_timing_names_the_slots_of_any_heartbeat() {
        let interval = Duration::from_secs(10);
        let on = Channel::new(3).unwrap();
        // Its slots: on channel 3 at 200 s, on 4 at 210 s, and so on.
        let slot = at(200);
        for steps in 0..CHANNELS as u64 {
            for part_ms in [0, 4, 900, 9_999] {
                let mut t = Neighbours::new(params());
                let (hb, p) = hb(1, 0);
                t.heard(&hb, p, -90, &plane(), Instant::ZERO, RELAY);
                let since = interval.mul(steps) + Duration::from_millis(part_ms);
                t.slot_heard(id(1), on, slot + since, since, interval);
                let n = *t.get(id(1)).unwrap();
                assert_eq!(n.beat_at, slot + interval.mul(steps), "{steps} {part_ms}");
                assert_eq!(n.beat_on.index() as u64, (3 + steps) % CHANNELS as u64);
                assert!(n.slotted());
                for c in 0..CHANNELS {
                    // The first slot on `c` after the one kept.
                    let ahead = (u64::from(c) + 2 * CHANNELS as u64 - 3 - steps) % CHANNELS as u64;
                    let ahead = if ahead == 0 { CHANNELS as u64 } else { ahead };
                    let want = slot + interval.mul(steps + ahead);
                    let next = Neighbours::next_beat(&n, interval, Channel::new(c).unwrap());
                    assert_eq!(next, want, "{steps} {part_ms} {c}");
                }
            }
        }
    }

    /// A heartbeat whose latest slot falls before the clock's zero, on a
    /// clock that has run less than an interval, keeps the first slot after
    /// zero, still to come: for every count of intervals its timing names,
    /// the next slot on each channel is exact, the kept slot's own among
    /// them; once that slot has passed, its channel's next is a rotation
    /// later.
    #[test]
    fn a_slot_before_the_clock_s_zero_keeps_the_first_after_it() {
        let interval = Duration::from_secs(10);
        let rotation = interval.mul(CHANNELS as u64);
        let on = Channel::new(3).unwrap();
        // Heard at 3 s, 5 s and `steps` intervals after its slot on channel
        // 3, which was at -2 s less `steps` intervals.
        for steps in 0..CHANNELS as u64 {
            let mut t = Neighbours::new(params());
            let (hb, p) = hb(1, 0);
            t.heard(&hb, p, -90, &plane(), Instant::ZERO, RELAY);
            let since = interval.mul(steps) + Duration::from_secs(5);
            t.slot_heard(id(1), on, at(3), since, interval);
            let n = *t.get(id(1)).unwrap();
            assert!(n.slotted());
            assert_eq!(n.beat_at, at(8), "{steps}");
            let first_on = (3 + steps + 1) % CHANNELS as u64;
            assert_eq!(u64::from(n.beat_on.index()), first_on, "{steps}");
            for c in 0..CHANNELS {
                // The true next slot on `c` after the heartbeat: the slots
                // fall on channel 3 + steps + k at 8 s + (k - 1) intervals.
                let k = (u64::from(c) + 2 * CHANNELS as u64 - 3 - steps - 1) % CHANNELS as u64;
                let truth = at(8) + interval.mul(k);
                let next = Neighbours::next_beat(&n, interval, Channel::new(c).unwrap());
                assert_eq!(next, truth, "{steps} {c}");
            }
            t.slot_passed(id(1), n.beat_at, n.beat_on);
            let n = *t.get(id(1)).unwrap();
            assert_eq!(
                Neighbours::next_beat(&n, interval, n.beat_on),
                at(8) + rotation
            );
        }
    }

    fn id(i: i32) -> NodeId {
        NodeId::from_u64(i as u64 + 1)
    }

    fn pos(i: i32) -> Position {
        Position { lat: i, lon: -i }
    }

    /// Hear neighbour `i`'s heartbeat on channel `home`.
    fn hear(t: &mut Neighbours, i: i32, home: u8, rssi: i16, now: Instant) -> Heard {
        let (hb, p) = hb(i, home);
        t.heard(&hb, p, rssi, &plane(), now, RELAY)
    }

    fn at(s: u64) -> Instant {
        Instant::from_micros(s * 1_000_000)
    }

    fn plane() -> LocalPlane {
        LocalPlane::new(Position::default())
    }

    /// A full table of live relays turns a newcomer away, but not one
    /// within the owner radius: it takes the place of the least recently
    /// heard relay beyond it (spec "Neighbour table", "Owner").
    #[test]
    fn a_relay_within_the_owner_radius_finds_a_place() {
        let mut t = Neighbours::new(params());
        // Far ones, a count of latitude and longitude about 0.85 m apart.
        for k in 0..NEIGHBOURS as i32 {
            assert!(hear(&mut t, 2000 + k, 0, -90, at(1 + k as u64))
                .new_occupant()
                .is_some());
        }
        assert_eq!(hear(&mut t, 3000, 0, -90, at(100)), Heard::Rejected);
        let near = hear(&mut t, 10, 0, -90, at(100));
        assert!(
            matches!(near, Heard::Replaced(_, old, GaveWay::Far) if old.id == id(2000)),
            "{near:?}"
        );
        // Near ones are not made way for.
        for k in 11..20 {
            hear(&mut t, k, 0, -90, at(101));
        }
        assert!(t.get(id(10)).is_some());
        assert_eq!(hear(&mut t, 3001, 0, -90, at(102)), Heard::Rejected);
    }

    /// A node that knows no position reads no distance: a newcomer that
    /// would be within the owner radius takes no place by it (spec
    /// "Neighbour table").
    #[test]
    fn a_node_that_knows_no_position_takes_no_step_4() {
        let mut t = Neighbours::new(params());
        for k in 0..NEIGHBOURS as i32 {
            hear(&mut t, 2000 + k, 0, -90, at(1 + k as u64));
        }
        let unread = Hearer {
            reads: false,
            ..RELAY
        };
        let got = heard_by(&mut t, unread, Kind::Relay, 10, at(100));
        assert_eq!(got, Heard::Rejected);
        let got = heard_by(&mut t, RELAY, Kind::Relay, 10, at(100));
        assert!(
            matches!(got, Heard::Replaced(_, _, GaveWay::Far)),
            "{got:?}"
        );
    }

    #[test]
    fn params_follow_the_design() {
        let p = params();
        assert_eq!(p.demote_after, 3);
        assert_eq!(
            p.demotion,
            Duration::from_secs(390),
            "three rotations of 13 × 10 s"
        );
        assert_eq!(
            p.expire_after,
            Duration::from_secs(390),
            "3 × 13 × 10 s ≈ the design's 400 s"
        );
        assert_eq!(p.stale_after, Duration::from_secs(195));
    }

    /// An anchorless entry expires two of its sender's worst-case
    /// rotations and a beat's lag after its last heartbeat: 26 beat
    /// periods of 600 / 13 s, and a long full frame, the ACK timeout and
    /// two backoffs, 0.87 s.
    #[test]
    fn anchorless_entries_expire_after_two_rotations() {
        let mut t = Neighbours::new(params());
        assert_eq!(
            params().anchorless_expire_after,
            Duration::from_micros(1_200_872_796)
        );
        hear_anchorless(&mut t, 0, -80, at(0));
        hear(&mut t, 1, 0, -80, at(1000));
        assert!(t.get(id(0)).unwrap().anchorless());
        assert_eq!(t.live(at(1200)).count(), 2);
        assert_eq!(t.live(at(1201)).count(), 1);
        assert_eq!(
            t.next_expiry(),
            Some(Instant::ZERO + params().anchorless_expire_after)
        );
    }

    /// An anchorless neighbour stays anchorless once heard so in two
    /// consecutive rotations of its beats: not twice within half a
    /// rotation, 300 s, not across a rotation missed, more than 600 s and a
    /// heartbeat's lag, and no more once heard with the role sleepy.
    #[test]
    fn an_anchorless_neighbour_stays_anchorless_over_two_rotations() {
        let mut t = Neighbours::new(params());
        let (min, max) = params().anchorless_rotations();
        assert_eq!(min, Duration::from_micros(299_999_999));
        assert_eq!(max, Duration::from_micros(600_872_798));
        let beat = |t: &mut Neighbours, s: u64| {
            hear_anchorless(t, 0, -80, at(s));
            t.beat_heard(id(0), Channel::new(0).unwrap(), at(s));
            t.get(id(0)).unwrap().stays_anchorless()
        };
        assert!(!beat(&mut t, 0), "once");
        assert!(!beat(&mut t, 200), "twice in one rotation");
        assert!(beat(&mut t, 500), "a rotation later");
        assert!(beat(&mut t, 1000));
        hear_sleepy(&mut t, 0, -80, at(1100));
        assert!(!t.get(id(0)).unwrap().stays_anchorless(), "anchored");
        assert!(!beat(&mut t, 1200), "anchorless again: once");
        assert!(!beat(&mut t, 1900), "a rotation missed");
        assert!(beat(&mut t, 2400));
    }

    /// An anchorless node's burst, its heartbeats with the anchorless and
    /// ping flags, is no beat: it counts for no rotation of its beats, owes
    /// no answer with the long preamble, and leaves the answers to its last
    /// beat as they were; an entry it turns anchorless owes none until its
    /// first beat (spec "Heartbeat", "Beats").
    #[test]
    fn an_anchorless_burst_is_no_beat() {
        let mut t = Neighbours::new(params());
        let ch0 = Channel::new(0).unwrap();
        let ping = |t: &mut Neighbours, i: i32, s: u64| {
            let (hb, p) = hb(i, 0);
            let hb = Heartbeat {
                role: HeartbeatRole::Anchorless,
                ping: true,
                ..hb
            };
            t.heard(&hb, p, -80, &plane(), at(s), RELAY);
        };
        let every = Duration::from_secs(60);
        hear_anchorless(&mut t, 0, -80, at(0));
        t.beat_heard(id(0), ch0, at(0));
        t.answer_sent(id(0), at(0), every);
        let due = t.answer_due(every, 20);
        assert_eq!(due.map(|d| d.2), Some(at(60)));
        ping(&mut t, 0, 30);
        ping(&mut t, 0, 400);
        assert_eq!(t.answer_due(every, 20), due, "the answers to its beat");
        assert_eq!(t.get(id(0)).unwrap().rotations, 1, "no rotation counted");
        hear_anchorless(&mut t, 0, -80, at(450));
        assert_eq!(t.get(id(0)).unwrap().rotations, 2, "its beat counts");
        // A sleepy node with an anchor, heard to burst without one; node 0
        // owes no more.
        t.answer_sent(id(0), at(3000), every);
        hear_sleepy(&mut t, 1, -80, at(0));
        hear_sleepy(&mut t, 1, -80, at(200));
        t.beat_heard(id(1), ch0, at(200));
        ping(&mut t, 1, 300);
        let n = *t.get(id(1)).unwrap();
        assert!(n.anchorless() && !n.in_anchorless_mode() && n.rotations == 0);
        assert_eq!(t.answer_due(every, 20), None);
        hear_anchorless(&mut t, 1, -80, at(320));
        t.beat_heard(id(1), ch0, at(320));
        assert_eq!(t.get(id(1)).unwrap().rotations, 1, "its first beat");
        assert_eq!(t.answer_due(every, 20), Some((id(1), ch0, at(320))));
    }

    /// A relay that reboots sleepy bursts without an anchor: its entry says
    /// so, but takes it for no node in anchorless mode until its anchorless
    /// beat is heard. Until then it is no way on, owes no answer, and
    /// expires as a sleepy node's entry does; a node in anchorless mode
    /// that bursts stays one (spec "Neighbour table").
    #[test]
    fn a_burst_puts_no_node_in_anchorless_mode() {
        let mut t = Neighbours::new(params());
        let every = Duration::from_secs(60);
        let ping = |t: &mut Neighbours, s: u64| {
            let (hb, p) = hb(0, 0);
            let hb = Heartbeat {
                role: HeartbeatRole::Anchorless,
                ping: true,
                ..hb
            };
            t.heard(&hb, p, -80, &plane(), at(s), RELAY);
        };
        hear(&mut t, 0, 0, -80, at(0));
        assert!(t.get(id(0)).unwrap().way_on());
        ping(&mut t, 10);
        let n = *t.get(id(0)).unwrap();
        assert!(n.sleepy() && n.anchorless(), "its flags as heard");
        assert!(!n.in_anchorless_mode() && !n.last_resort() && !n.way_on());
        assert_eq!(t.ways_on(at(10)).count(), 0);
        assert_eq!(t.live(at(10)).count(), 1);
        assert_eq!(t.answer_due(every, 20), None);
        assert_eq!(t.expiry_of(id(0)), Some(at(610)), "a sleepy node's");
        assert_eq!(t.last_way_expiry(), Some(Instant::ZERO), "no way on");
        hear_anchorless(&mut t, 0, -80, at(40));
        t.beat_heard(id(0), Channel::new(0).unwrap(), at(40));
        let n = *t.get(id(0)).unwrap();
        assert!(n.in_anchorless_mode() && n.way_on());
        assert_eq!(t.answer_due(every, 20).map(|d| d.0), Some(id(0)));
        assert_eq!(
            t.expiry_of(id(0)),
            Some(at(40) + params().anchorless_expire_after)
        );
        // It scans for neighbours from its application.
        ping(&mut t, 100);
        assert!(t.get(id(0)).unwrap().in_anchorless_mode());
        assert_eq!(t.ways_on(at(100)).count(), 1);
    }

    /// A neighbour that shares no format is not live: no way on, no
    /// candidate, owed no answer, asked nothing, and no way on that keeps
    /// the node's own message; it is in the table, not expired, its byte
    /// kept as heard and across a reboot. One that shares one, as by 0x22,
    /// is live (spec "Neighbour table", Live; "Packet formats").
    #[test]
    fn a_neighbour_that_shares_no_format_is_not_live() {
        use crate::wire::Formats;
        let every = Duration::from_secs(60);
        for (byte, shares) in [(0x01, true), (0x22, true), (0x02, false), (0x00, false)] {
            let mut t = Neighbours::new(params());
            let (relay, p) = hb(1, 0);
            let relay = Heartbeat {
                formats: Formats(byte),
                ..relay
            };
            t.heard(&relay, p, -80, &plane(), at(0), RELAY);
            let (alone, q) = hb(2, 0);
            let alone = Heartbeat {
                role: HeartbeatRole::Anchorless,
                timing: None,
                formats: Formats(byte),
                ..alone
            };
            t.heard(&alone, q, -80, &plane(), at(0), RELAY);
            t.beat_heard(id(2), Channel::new(0).unwrap(), at(0));
            let n = *t.get(id(1)).unwrap();
            assert_eq!(n.formats, Formats(byte), "{byte:#x}");
            assert_eq!(n.shares(), shares, "{byte:#x}");
            assert_eq!(n.may_anchor(), shares, "{byte:#x}");
            assert_eq!(t.unexpired(at(1)).count(), 2, "{byte:#x}");
            let live = if shares { 2 } else { 0 };
            assert_eq!(t.live(at(1)).count(), live, "{byte:#x}");
            assert_eq!(t.ways_on(at(1)).count(), live, "{byte:#x}");
            assert_eq!(t.candidates(at(1)).count(), live, "{byte:#x}");
            assert_eq!(t.is_live(&n, at(1)), shares, "{byte:#x}");
            assert_eq!(
                t.answer_due(every, 20).map(|d| d.0),
                shares.then_some(id(2)),
                "{byte:#x}"
            );
            assert_eq!(t.status_due(id(1), false, at(1)), shares, "{byte:#x}");
            assert_eq!(t.status_due(id(1), true, at(1)), shares, "{byte:#x}");
            assert_eq!(t.next_status(at(1), true).is_some(), shares, "{byte:#x}");
            let last = t.last_way_expiry();
            assert_eq!(last == Some(Instant::ZERO), !shares, "{byte:#x}");
            let kept: [_; 2] = core::array::from_fn(|k| t.kept(at(1)).nth(k).unwrap());
            let mut back = Neighbours::new(params());
            let then = crate::tables::kept::Then::before(at(1), Duration::ZERO);
            for b in &kept {
                back.restore(b, then, &plane(), at(1));
            }
            assert_eq!(back.get(id(1)).unwrap().formats, Formats(byte));
        }
    }

    /// Hear sleepy node `i`'s beat, with an anchor.
    fn hear_sleepy(t: &mut Neighbours, i: i32, rssi: i16, now: Instant) -> Heard {
        let (hb, p) = hb(i, 0);
        let hb = Heartbeat {
            role: HeartbeatRole::Sleepy,
            ..hb
        };
        t.heard(&hb, p, rssi, &plane(), now, RELAY)
    }

    /// A sleepy node with an anchor is in the table, marked sleepy, a last
    /// resort, and expires two beat periods after its last beat, 600 s.
    #[test]
    fn sleepy_entries_expire_after_two_beat_periods() {
        let mut t = Neighbours::new(params());
        assert_eq!(params().sleepy_expire_after, Duration::from_secs(600));
        hear_sleepy(&mut t, 0, -80, at(0));
        let n = *t.get(id(0)).unwrap();
        assert!(n.sleepy() && !n.anchorless() && n.last_resort() && !n.relay());
        assert_eq!(t.live(at(599)).count(), 1);
        assert_eq!(t.live(at(600)).count(), 0);
        assert_eq!(t.next_expiry(), Some(at(600)));
        hear_anchorless(&mut t, 1, -80, at(0));
        let n = *t.get(id(1)).unwrap();
        assert!(n.sleepy() && n.anchorless() && !n.last_resort());
    }

    /// A sleepy node with an anchor takes a free slot but makes nobody
    /// give up theirs, where any other newcomer would.
    #[test]
    fn a_sleepy_newcomer_takes_only_a_free_slot() {
        let mut t = Neighbours::new(params());
        for i in 0..NEIGHBOURS as i32 - 1 {
            hear(&mut t, i, 0, -80, at(0));
        }
        assert_eq!(hear_sleepy(&mut t, 200, -80, at(1)), Heard::Added(63));
        assert_eq!(hear_sleepy(&mut t, 201, -80, at(300)), Heard::Rejected);
        assert!(matches!(
            hear_anchorless(&mut t, 202, -80, at(300)),
            Heard::Replaced(..)
        ));
    }

    /// A node sleepy that reads positions.
    const SLEEPY: Hearer = Hearer {
        sleepy: true,
        reads: true,
    };

    /// A newcomer's kind, by its heartbeat's flags.
    #[derive(Clone, Copy)]
    enum Kind {
        Relay,
        Carried,
        Sleepy,
        Anchorless,
    }

    /// `by` hears node `i`'s heartbeat as a node of `kind` at `now`.
    fn heard_by(t: &mut Neighbours, by: Hearer, kind: Kind, i: i32, now: Instant) -> Heard {
        let (hb, p) = hb(i, 0);
        let (role, carried) = match kind {
            Kind::Relay => (HeartbeatRole::Relay, false),
            Kind::Carried => (HeartbeatRole::Relay, true),
            Kind::Sleepy => (HeartbeatRole::Sleepy, false),
            Kind::Anchorless => (HeartbeatRole::Anchorless, false),
        };
        let hb = Heartbeat {
            role,
            carried,
            ..hb
        };
        t.heard(&hb, p, -80, &plane(), now, by)
    }

    /// A table full of sleepy nodes with an anchor, heard at 0..63 s by
    /// `by`.
    fn full_of_sleepers(by: Hearer) -> Neighbours {
        let mut t = Neighbours::new(params());
        for k in 0..NEIGHBOURS as i32 {
            let got = heard_by(&mut t, by, Kind::Sleepy, 2000 + k, at(k as u64));
            assert!(got.new_occupant().is_some());
        }
        t
    }

    /// At a sleepy node a relay that holds mail takes the place of the
    /// sleepy node with an anchor heard longest ago; a carried relay, a
    /// sleepy node with an anchor or one in anchorless mode is turned away
    /// while none is demoted or silent (spec "Neighbour table", step 3).
    #[test]
    fn at_a_sleepy_node_a_relay_takes_a_sleepy_node_s_place() {
        let mut t = full_of_sleepers(SLEEPY);
        for (kind, i) in [
            (Kind::Carried, 10),
            (Kind::Sleepy, 11),
            (Kind::Anchorless, 12),
        ] {
            assert_eq!(heard_by(&mut t, SLEEPY, kind, i, at(100)), Heard::Rejected);
        }
        for (i, old_id) in [(13, 2000), (14, 2001)] {
            let got = heard_by(&mut t, SLEEPY, Kind::Relay, i, at(100));
            assert!(
                matches!(got, Heard::Replaced(_, old, GaveWay::Sleepy) if old.id == id(old_id)),
                "{got:?}"
            );
        }
    }

    /// At a relay the same table turns a relay away, as its sleepy nodes'
    /// entries tell it what update each gathers (spec "Neighbour table").
    #[test]
    fn at_a_relay_a_relay_is_turned_away_by_sleepy_nodes() {
        let mut t = full_of_sleepers(RELAY);
        let got = heard_by(&mut t, RELAY, Kind::Relay, 3000, at(100));
        assert_eq!(got, Heard::Rejected);
    }

    /// A sleepy node in anchorless mode does not give way by step 3: it
    /// relays for other anchorless nodes.
    #[test]
    fn an_anchorless_sleepy_node_does_not_give_way_to_a_relay() {
        let mut t = Neighbours::new(params());
        for k in 0..NEIGHBOURS as i32 {
            heard_by(&mut t, SLEEPY, Kind::Anchorless, 2000 + k, at(k as u64));
            t.beat_heard(id(2000 + k), Channel::new(0).unwrap(), at(k as u64));
            assert!(t.get(id(2000 + k)).unwrap().in_anchorless_mode());
        }
        let got = heard_by(&mut t, SLEEPY, Kind::Relay, 3000, at(100));
        assert_eq!(got, Heard::Rejected);
        // One with an anchor among them is the one that gives way.
        heard_by(&mut t, SLEEPY, Kind::Sleepy, 2030, at(100));
        let got = heard_by(&mut t, SLEEPY, Kind::Relay, 3000, at(101));
        assert!(
            matches!(got, Heard::Replaced(_, old, GaveWay::Sleepy) if old.id == id(2030)),
            "{got:?}"
        );
    }

    /// This node's own anchor never gives way, whatever its age or state.
    #[test]
    fn this_node_s_own_anchor_never_gives_way() {
        let mut t = full_of_sleepers(SLEEPY);
        t.pin(Some(id(2000)));
        let got = heard_by(&mut t, SLEEPY, Kind::Relay, 3000, at(100));
        assert!(
            matches!(got, Heard::Replaced(_, old, GaveWay::Sleepy) if old.id == id(2001)),
            "{got:?}"
        );
        // Demoted, and later silent, it is still kept.
        for _ in 0..DEMOTE_AFTER_FAILURES {
            t.failed(id(2000), at(100));
        }
        for s in [101, 400] {
            let got = heard_by(&mut t, SLEEPY, Kind::Relay, 3000 + s as i32, at(s));
            assert!(
                matches!(got, Heard::Replaced(_, old, _) if old.id != id(2000)),
                "{got:?}"
            );
        }
        assert!(t.get(id(2000)).is_some());
    }

    /// A demoted entry, then one silent for a worst-case rotation, goes
    /// before a sleepy node with an anchor, though heard after it.
    #[test]
    fn demoted_and_silent_entries_go_before_a_sleepy_node() {
        let mut t = Neighbours::new(params());
        heard_by(&mut t, SLEEPY, Kind::Relay, 1, at(0));
        heard_by(&mut t, SLEEPY, Kind::Relay, 2, at(10));
        for k in 2..NEIGHBOURS as i32 {
            heard_by(&mut t, SLEEPY, Kind::Sleepy, 2000 + k, at(250));
        }
        for _ in 0..DEMOTE_AFTER_FAILURES {
            t.failed(id(2), at(250));
        }
        let mut next = |i| heard_by(&mut t, SLEEPY, Kind::Relay, i, at(260));
        let got = next(3000);
        assert!(
            matches!(got, Heard::Replaced(_, old, GaveWay::Demoted) if old.id == id(2)),
            "{got:?}"
        );
        let got = next(3001);
        assert!(
            matches!(got, Heard::Replaced(_, old, GaveWay::Silent) if old.id == id(1)),
            "{got:?}"
        );
        let got = next(3002);
        assert!(
            matches!(got, Heard::Replaced(_, _, GaveWay::Sleepy)),
            "{got:?}"
        );
    }

    /// A node that knows no position reads no distance, but takes step 3,
    /// which needs none.
    #[test]
    fn a_node_that_knows_no_position_takes_step_3() {
        let by = Hearer {
            sleepy: true,
            reads: false,
        };
        let mut t = full_of_sleepers(by);
        let got = heard_by(&mut t, by, Kind::Relay, 3000, at(100));
        assert!(
            matches!(got, Heard::Replaced(_, old, GaveWay::Sleepy) if old.id == id(2000)),
            "{got:?}"
        );
    }

    /// A sleepy node's burst adds no entry, with an anchor or without,
    /// into a free slot or not; it refreshes the entry there is. A relay's
    /// adds one as any heartbeat (spec "Neighbour table").
    #[test]
    fn a_sleepy_node_s_burst_adds_no_entry() {
        let mut t = Neighbours::new(params());
        let ping = |t: &mut Neighbours, i: i32, role: HeartbeatRole, s: u64| {
            let (hb, p) = hb(i, 0);
            let hb = Heartbeat {
                role,
                ping: true,
                ..hb
            };
            t.heard(&hb, p, -80, &plane(), at(s), RELAY)
        };
        assert_eq!(ping(&mut t, 0, HeartbeatRole::Sleepy, 0), Heard::Rejected);
        assert_eq!(
            ping(&mut t, 1, HeartbeatRole::Anchorless, 0),
            Heard::Rejected
        );
        assert!(t.is_empty());
        assert_eq!(ping(&mut t, 2, HeartbeatRole::Relay, 0), Heard::Added(0));
        hear_sleepy(&mut t, 0, -80, at(10));
        assert_eq!(
            ping(&mut t, 0, HeartbeatRole::Sleepy, 500),
            Heard::Refreshed(1)
        );
        assert_eq!(t.get(id(0)).unwrap().last_heard, at(500));
    }

    /// A relay answers an anchorless neighbour's beat at once and a fade
    /// later, and starts again at its next beat.
    #[test]
    fn answers_follow_each_anchorless_beat() {
        let mut t = Neighbours::new(params());
        let fade = Duration::from_secs(60);
        hear_anchorless(&mut t, 0, -80, at(0));
        t.beat_heard(id(0), Channel::new(0).unwrap(), at(0));
        let due = |t: &Neighbours| t.answer_due(fade, 2).map(|a| a.2);
        assert_eq!(due(&t), Some(at(0)));
        t.answer_sent(id(0), at(1), fade);
        assert_eq!(due(&t), Some(at(60)));
        // Late, it never sends two at once.
        t.answer_sent(id(0), at(130), fade);
        assert_eq!(due(&t), None);
        hear_anchorless(&mut t, 0, -80, at(780));
        t.beat_heard(id(0), Channel::new(0).unwrap(), at(780));
        assert_eq!(due(&t), Some(at(780)));
    }

    /// The service time starts at a ban and takes each take's interval
    /// at a weight of one in 39, counted from the later of the last take
    /// and when the message began to wait, less what the neighbour's
    /// refusals told (spec "Neighbour table").
    #[test]
    fn the_service_time_averages_the_takes() {
        let mut t = Neighbours::new(params());
        hear(&mut t, 1, 0, -80, at(0));
        let service = |t: &Neighbours| t.get(id(1)).unwrap().service();
        assert!(BAN - service(&t) < SERVICE_UNIT.mul(1024 / 1000 + 1));
        // Waited 40 bans from its queueing, nothing told.
        let start = at(10);
        let took = start + BAN.mul(40);
        t.took(id(1), start, took);
        let after = service(&t);
        let want = BAN + (BAN.mul(40) - BAN).div(SERVICE_TAKES);
        assert!(after.as_micros().abs_diff(want.as_micros()) < 2 * SERVICE_UNIT.as_micros());
        // Idle since that take: the next counts from its queueing, and a
        // refusal's wait is not this relay's time.
        t.told(id(1), BAN.mul(10));
        let queued = took + Duration::from_secs(600);
        t.took(id(1), queued, queued + BAN.mul(10));
        let unchanged = after - (after - Duration::ZERO).div(SERVICE_TAKES);
        assert!(
            service(&t).as_micros().abs_diff(unchanged.as_micros()) < 2 * SERVICE_UNIT.as_micros()
        );
        // Never past the longest told wait.
        for k in 0..400 {
            t.took(
                id(1),
                at(1000 + k),
                at(1000 + k) + Duration::from_secs(3600),
            );
        }
        assert!(service(&t) <= LONGEST_TOLD);
    }

    /// Senders refused for one way stand in its line, each a service time
    /// after the one before, a ban at least, or after the queue ahead of
    /// them if that ends later, the message that bars them raising it when
    /// it has waited longer; time shortens the line, and no place passes
    /// its limit (spec "Bans").
    #[test]
    fn places_in_a_line_are_a_service_time_apart() {
        let mut t = Neighbours::new(params());
        hear(&mut t, 1, 0, -80, at(0));
        let now = at(10);
        let limit = BAN.mul(100);
        let place = |t: &mut Neighbours, queue, oldest, now| {
            t.place_in_line(id(1), queue, oldest, limit, now).unwrap().0
        };
        let first = place(&mut t, Duration::ZERO, None, now);
        assert_eq!(first, BAN.max(t.get(id(1)).unwrap().service()));
        let second = place(&mut t, Duration::ZERO, None, now);
        assert_eq!(second, first + BAN);
        // Two bans later the line has moved up by two: it is empty.
        let later = now + BAN.mul(2);
        assert_eq!(place(&mut t, Duration::ZERO, None, later), first);
        // The message barring the way has waited 5 bans: that spaces it.
        let (third, spaced) = t
            .place_in_line(
                id(1),
                Duration::ZERO,
                Some(later - BAN.mul(5)),
                limit,
                later,
            )
            .unwrap();
        assert_eq!(spaced, BAN.mul(5));
        assert_eq!(third, first + BAN.mul(5));
        // A queue that ends later than the line places the sender after it.
        assert_eq!(place(&mut t, BAN.mul(40), None, later), BAN.mul(40));
        assert_eq!(place(&mut t, Duration::ZERO, None, later), BAN.mul(41));
        for _ in 0..100 {
            place(&mut t, Duration::ZERO, None, later);
        }
        assert_eq!(place(&mut t, Duration::ZERO, None, later), limit);
    }

    #[test]
    fn heartbeats_are_counted_up_to_two() {
        let mut t = Neighbours::new(params());
        hear(&mut t, 1, 0, -80, at(0));
        assert_eq!(t.get(id(1)).unwrap().beats, 1);
        hear(&mut t, 1, 0, -80, at(130));
        hear(&mut t, 1, 0, -80, at(260));
        assert_eq!(t.get(id(1)).unwrap().beats, BEATS);
    }

    #[test]
    fn margin_follows_every_frame_heard() {
        // Noise floor −117 dBm: a full frame through a 4 dB fade needs a
        // packet RSSI of −117 + 4.1 dBm.
        let floor = -117;
        let mut t = Neighbours::new(params());
        hear(&mut t, 1, 0, -114, at(0));
        let n = *t.get(id(1)).unwrap();
        assert!(!Neighbours::has_margin(&n, floor), "a faint heartbeat");
        t.frame_heard(n.id, -110);
        let n = *t.get(id(1)).unwrap();
        assert_eq!(n.rssi, -112.0, "a new frame counts half");
        assert!(Neighbours::has_margin(&n, floor), "an ACK heard well");
        hear(&mut t, 1, 0, -118, at(130));
        assert!(!Neighbours::has_margin(t.get(id(1)).unwrap(), floor));
    }

    #[test]
    fn heard_adds_and_refreshes() {
        let mut t = Neighbours::new(params());
        assert_eq!(hear(&mut t, 1000, 3, -80, at(0)), Heard::Added(0));
        let n = *t.get(id(1000)).unwrap();
        assert_eq!(n.home.index(), 3);
        assert!((n.local.north - 1000.0 * crate::position::UNIT_M as f32).abs() < 0.01);
        t.failed(n.id, at(5));
        assert_eq!(hear(&mut t, 1000, 4, -80, at(10)), Heard::Refreshed(0));
        let n = *t.get(n.id).unwrap();
        assert_eq!(
            (n.home.index(), n.fail_count, n.last_heard),
            (4, 1, at(10)),
            "a heartbeat is not an ACK"
        );
        assert_eq!(t.len(), 1);
        t.home_heard(n.id, Channel::new(7).unwrap());
        assert_eq!(t.get(n.id).unwrap().home.index(), 7);
        assert_eq!(
            t.get(n.id).unwrap().last_heard,
            at(10),
            "a packet's channel is not a heartbeat"
        );
    }

    #[test]
    fn lookup_by_id() {
        let mut t = Neighbours::new(params());
        hear(&mut t, 7, 0, -80, at(0));
        hear(&mut t, 9, 0, -80, at(0));
        assert_eq!(
            t.by_id(id(9)).map(|(i, n)| (i, n.position)),
            Some((1, pos(9)))
        );
        assert_eq!(t.by_id(id(8)), None);
    }

    #[test]
    fn demotion_ends_on_ack_or_after_three_rotations_not_on_heartbeat() {
        let mut t = Neighbours::new(params());
        hear(&mut t, 1, 0, -80, at(0));
        let p = id(1);
        assert_eq!(t.candidates(at(1)).count(), 1);
        assert_eq!(t.failed(p, at(1)), Some(false));
        assert_eq!(t.failed(p, at(1)), Some(false));
        t.answered(p, at(1));
        assert_eq!(
            t.failed(p, at(1)),
            Some(false),
            "an ACK resets: failures are consecutive"
        );
        assert_eq!(t.failed(p, at(2)), Some(false));
        assert_eq!(t.failed(p, at(2)), Some(true));
        assert_eq!(t.candidates(at(2)).count(), 0);
        assert_eq!(t.failed(id(2), at(2)), None);

        // Heartbeats keep it alive but demoted.
        hear(&mut t, 1, 0, -80, at(300));
        assert_eq!(
            t.candidates(at(300)).count(),
            0,
            "a heartbeat does not lift demotion"
        );
        // Three rotations after the demoting failure it is back.
        assert_eq!(t.candidates(at(391)).count(), 0);
        assert_eq!(t.candidates(at(392)).count(), 1);
        // And starts counting again from zero.
        assert_eq!(t.failed(p, at(393)), Some(false));
        assert_eq!(t.failed(p, at(393)), Some(false));
        assert_eq!(t.failed(p, at(394)), Some(true));
        // An ACK lifts it at once.
        t.answered(p, at(394));
        assert_eq!(t.candidates(at(395)).count(), 1);
    }

    #[test]
    fn expiry_frees_the_slot_and_keeps_the_others() {
        let mut t = Neighbours::new(params());
        hear(&mut t, 1, 0, -80, at(0));
        hear(&mut t, 2, 0, -80, at(100));
        assert_eq!(t.next_expiry(), Some(at(390)));
        assert_eq!(
            t.candidates(at(390)).count(),
            1,
            "expired entries are not candidates"
        );
        t.expire(at(389));
        assert_eq!(t.len(), 2);
        t.expire(at(390));
        assert_eq!(t.len(), 1);
        assert_eq!(t.slot_of(id(2)), Some(1), "slots do not move");
        assert_eq!(t.next_expiry(), Some(at(490)));
        assert_eq!(
            hear(&mut t, 3, 0, -80, at(400)),
            Heard::Added(0),
            "the free slot is reused"
        );
    }

    #[test]
    fn eviction_prefers_demoted_then_stale_then_keeps_incumbents() {
        let mut t = Neighbours::new(params());
        for i in 0..NEIGHBOURS as i32 {
            assert_eq!(
                hear(&mut t, i, 0, -80, at(i as u64)),
                Heard::Added(i as usize)
            );
        }
        // All live and recently heard: the newcomer is turned away.
        assert_eq!(hear(&mut t, 100, 0, -80, at(100)), Heard::Rejected);
        // A demoted entry goes first, even though others are older.
        for _ in 0..DEMOTE_AFTER_FAILURES {
            t.failed(id(40), at(100));
        }
        match hear(&mut t, 101, 0, -80, at(101)) {
            Heard::Replaced(40, old, GaveWay::Demoted) => assert_eq!(old.position, pos(40)),
            other => panic!("{other:?}"),
        }
        // Entry 0, last heard at 0 s, is stale at 195 s.
        assert_eq!(hear(&mut t, 102, 0, -80, at(194)), Heard::Rejected);
        match hear(&mut t, 103, 0, -80, at(195)) {
            Heard::Replaced(0, old, GaveWay::Silent) => assert_eq!(old.position, pos(0)),
            other => panic!("{other:?}"),
        }
        assert_eq!(t.len(), NEIGHBOURS);
    }

    #[test]
    fn a_lapsed_demotion_is_not_preferred_for_eviction() {
        let mut t = Neighbours::new(params());
        for i in 0..NEIGHBOURS as i32 {
            hear(&mut t, i, 0, -80, at(0));
        }
        t.failed(id(5), at(0));
        t.failed(id(5), at(0));
        for i in 0..NEIGHBOURS as i32 {
            hear(&mut t, i, 0, -80, at(390));
        }
        assert_eq!(hear(&mut t, 100, 0, -80, at(391)), Heard::Rejected);
    }

    /// The sections' images are kept once, at most [`IMAGES`]: a newer one
    /// takes the place of the lowest version, whose namers then name none,
    /// and an older one than all kept is kept by no entry.
    #[test]
    fn the_images_named_are_kept_once_and_at_most_four() {
        use crate::update::{Image, Section};
        let image = |v: u32| Image {
            version: v,
            blocks: 26,
            last: 61,
            key: 1,
        };
        let section = |v: u32| Section {
            runs: 1,
            image: Some(image(v)),
            complete: 3,
            have: 9,
        };
        let mut t = Neighbours::new(params());
        for i in 1..=7 {
            hear(&mut t, i, 1, -80, at(0));
        }
        let named = |t: &Neighbours, i: i32| t.section(t.get(id(i)).unwrap()).and_then(|s| s.image);
        assert_eq!(t.section(t.get(id(1)).unwrap()), None);
        for (i, v) in [(1, 5), (2, 5), (3, 6), (4, 7), (5, 8)] {
            t.section_heard(id(i), section(v), at(0));
        }
        assert_eq!(t.section(t.get(id(1)).unwrap()), Some(section(5)));
        assert_eq!(named(&t, 2), Some(image(5)));
        // A fifth, newer: version 5's place, and its namers name none.
        t.section_heard(id(6), section(9), at(0));
        assert_eq!(named(&t, 6), Some(image(9)));
        assert_eq!(named(&t, 1), None);
        assert_eq!(named(&t, 2), None);
        assert_eq!(t.section(t.get(id(1)).unwrap()).unwrap().complete, 3);
        // An older one than every image kept is kept by none.
        t.section_heard(id(7), section(4), at(0));
        assert_eq!(named(&t, 7), None);
        // A place no entry names is free again.
        t.section_heard(id(3), section(8), at(0));
        t.section_heard(id(7), section(4), at(0));
        assert_eq!(named(&t, 7), Some(image(4)));
        assert_eq!(named(&t, 3), Some(image(8)));
    }

    /// How long a section has told the same: none before one is heard,
    /// growing while it repeats itself, from nothing again once its image,
    /// blocks or pieces change, at most 18 h, and from nothing for a new
    /// entry in a slot (spec "Updates over the mesh").
    #[test]
    fn how_long_a_section_has_told_the_same() {
        use crate::update::{Image, Section};
        let section = |version: u32, complete: u8, have: u8| Section {
            runs: 1,
            image: Some(Image {
                version,
                blocks: 5,
                last: 7,
                key: 1,
            }),
            complete,
            have,
        };
        let mut t = Neighbours::new(params());
        hear(&mut t, 1, 1, -80, at(0));
        let still = |t: &Neighbours, now| Neighbours::section_still(t.get(id(1)).unwrap(), now);
        assert_eq!(still(&t, at(10)), None, "none heard");
        t.section_heard(id(1), section(2, 1, 5), at(100));
        assert_eq!(still(&t, at(100)), Some(Duration::ZERO));
        assert_eq!(still(&t, at(150)), Some(Duration::from_secs(50)));
        t.section_heard(id(1), section(2, 1, 5), at(300));
        assert_eq!(still(&t, at(400)), Some(Duration::from_secs(300)));
        for changed in [section(2, 1, 6), section(2, 2, 6), section(3, 2, 6)] {
            t.section_heard(id(1), section(2, 1, 5), at(500));
            t.section_heard(id(1), changed, at(600));
            assert_eq!(still(&t, at(600)), Some(Duration::ZERO), "{changed:?}");
        }
        // It stops at 18 h, far past any lease.
        let day = 24 * 3600;
        for h in 1..=24 {
            hear(&mut t, 1, 1, -80, at(600 + h * 3600));
            t.section_heard(id(1), section(3, 2, 6), at(600 + h * 3600));
        }
        let held = still(&t, at(600 + day)).unwrap();
        assert_eq!(held, Duration::from_secs(u16::MAX.into()));
        // A new entry in the slot starts with none.
        t.expire(at(10 * day));
        hear(&mut t, 1, 1, -80, at(10 * day));
        assert_eq!(still(&t, at(10 * day)), None);
    }
}
