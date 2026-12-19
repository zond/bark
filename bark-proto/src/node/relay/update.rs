//! Firmware images spreading over the mesh (spec "Updates over the mesh"):
//! the heartbeat's section, seeking an image's table and gathering its
//! pieces, and streaming the blocks this node holds to the neighbours that
//! lack them. `Spread` holds the state and reads the rest of the node
//! through a `View`; the node's methods at the end wire it in.

use super::radio::Radio;
use super::{Job, Node, Stage};
use crate::event::{Action, Frame, SlotPiece, Trace};
use crate::geo::Point;
use crate::ids::NodeId;
use crate::node::{heartbeat_interval, heartbeat_lag, mac};
use crate::node::{Config, Rng};
use crate::position::Position;
use crate::radio::{Channel, CHANNELS, MIN_PREAMBLE_SYMBOLS};
use crate::status::Gathering;
use crate::tables::budget::REPLY_RESERVE;
use crate::tables::heard::beat_period;
use crate::tables::neighbours::{Neighbour, Neighbours, IMAGES, NEIGHBOURS};
use crate::time::{Duration, Instant};
use crate::update::{
    fed_within, sweep_pieces, Image, Piece, Section, BLOCK_PIECES, FULL_FRAME, GAP,
    LEASE_ROTATIONS, MAX_BLOCKS, PACE, PASS, PIECES, SECTION_EVERY, SERVED_CHANNELS, SLOT_LISTEN,
};
use crate::wire::{Packet, Update, PIECE_BYTES};

/// How long after its slot heartbeat, or a piece of its run, a relay may
/// still start the check for the next frame for its sleepy nodes: at once.
/// The bench's 8.0 to 19.4 ms from one piece's end to the next's start were
/// of checks started in the event that ended the transmission; a later
/// start adds to them, and [`SLOT_LISTEN`]'s 25 ms leaves 5.6 ms beyond the
/// longest. 1 ms is well within that.
const SLOT_START: Duration = Duration::from_millis(1);

/// Other senders' pieces a node remembers, to count them against its own
/// pace and run on its home channel: the specification's 8 (spec "Updates
/// over the mesh", Sleepy nodes), which it states without a derivation.
const OTHERS: usize = 8;

/// What a section tells that starts a rotation of it when it changes: the
/// version the node runs, the image it names and the blocks of it held
/// from the first.
type Told = (u32, Option<u32>, u8);

const ALL_CHANNELS: u16 = (1 << CHANNELS) - 1;

// [`Spread::served`] keeps a bit for each slot of the neighbour table.
const _: () = assert!(NEIGHBOURS <= u64::BITS as usize);

fn bit(c: Channel) -> u16 {
    1 << c.index()
}

/// A set of piece indices, a bit each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen([u8; PIECES.div_ceil(8)]);

impl Seen {
    const EMPTY: Seen = Seen([0; PIECES.div_ceil(8)]);

    /// Marks piece `index`: whether it was new.
    fn mark(&mut self, index: u8) -> bool {
        let (byte, bit) = (usize::from(index / 8), 1 << (index % 8));
        let new = self.0[byte] & bit == 0;
        self.0[byte] |= bit;
        new
    }

    /// The pieces marked.
    fn count(&self) -> u8 {
        let n: u32 = self.0.iter().map(|x| x.count_ones()).sum();
        n.min(255) as u8
    }
}

/// The order of the images that count, newest first: by version, then
/// key, blocks and last block, so that two images of one version take
/// their turns too (spec "Updates over the mesh").
fn rank(i: &Image) -> (u32, u8, u8, u8) {
    (i.version, i.key, i.blocks, i.last)
}

/// Whether `image` has a table and a block behind it, and no more blocks
/// than a node takes.
fn fits(image: &Image) -> bool {
    (2..=MAX_BLOCKS).contains(&usize::from(image.blocks))
        && (1..=BLOCK_PIECES).contains(&usize::from(image.last))
}

/// What a node that gathers an image keeps. It holds the image's table,
/// block 0, which proved it.
#[derive(Clone, Copy, Debug)]
struct Gather {
    image: Image,
    /// The first block it lacks.
    block: u8,
    /// The pieces of each block from 1 handed to the driver, a bit each:
    /// block `b`'s at `b - 1`.
    seen: [Seen; MAX_BLOCKS - 1],
    /// The blocks that decoded and passed their hash, a bit each.
    done: u64,
    /// When it was proven or last took a piece, for [`fed_within`].
    fed: Instant,
}

impl Gather {
    /// A gather of `image` whose store holds the blocks `held`, a bit
    /// each: block 0, its proof, at least.
    fn new(image: Image, held: u64, now: Instant) -> Gather {
        let mut g = Gather {
            image,
            block: 0,
            seen: [Seen::EMPTY; MAX_BLOCKS - 1],
            done: 1,
            fed: now,
        };
        g.store_holds(held);
        g
    }

    /// The store holds the blocks `held`, a bit each, wherever they lie:
    /// one past a block it lacks is not taken again.
    fn store_holds(&mut self, held: u64) {
        let blocks = match self.image.blocks {
            64.. => u64::MAX,
            b => (1 << b) - 1,
        };
        self.done |= held & blocks;
        self.past_held();
    }

    /// The first block it lacks moves past those it holds.
    fn past_held(&mut self) {
        while self.block < self.image.blocks && self.holds(self.block) {
            self.block += 1;
        }
    }

    fn holds(&self, b: u8) -> bool {
        b < 64 && self.done >> b & 1 == 1
    }

    /// The pieces handed of block `b`, one it lacks.
    fn seen(&mut self, b: u8) -> Option<&mut Seen> {
        if b >= self.image.blocks || self.holds(b) {
            return None;
        }
        self.seen.get_mut(usize::from(b).checked_sub(1)?)
    }

    /// Whether piece `index` of block `b` is new for a block it lacks; it
    /// marks it.
    fn take(&mut self, b: u8, index: u8) -> bool {
        self.seen(b).is_some_and(|seen| seen.mark(index))
    }

    /// Block `b` decoded, or failed its check (`!ok`) and its pieces are
    /// taken again: whether it now holds a block it lacked.
    fn decoded(&mut self, b: u8, ok: bool) -> bool {
        let Some(seen) = self.seen(b) else {
            return false;
        };
        if !ok {
            *seen = Seen::EMPTY;
            return false;
        }
        self.done |= 1 << b;
        self.past_held();
        true
    }
}

/// The image whose table a node seeks, and what its driver keeps of it
/// until another image is sought: the table's pieces handed, and whether
/// they proved it.
#[derive(Clone, Copy, Debug)]
struct Seek {
    image: Image,
    seen: Seen,
    /// When the seek ends unless its table proves; none once it ended.
    ends: Option<Instant>,
    /// The driver said the table proves the image (`UpdateStore::Proof`):
    /// it keeps that table until its store begins it or another image is
    /// sought.
    proven: bool,
}

impl Seek {
    fn new(image: Image) -> Seek {
        Seek {
            image,
            seen: Seen::EMPTY,
            ends: None,
            proven: false,
        }
    }

    /// Whether the driver checks a table decoded from the pieces handed:
    /// it answers at once, and a seek ends at its lease only once it has.
    fn checking(&self) -> bool {
        !self.proven && self.seen.count() >= self.image.pieces(0)
    }

    /// Whether a piece of its table goes to the driver: not once they are
    /// all handed, nor once they proved it.
    fn takes(&self) -> bool {
        self.ends.is_some() && !self.proven && !self.checking()
    }
}

/// An image offered and the driver's policy's answer, none until the
/// driver gives it ([`Spread::offered`], [`Spread::policy`]).
#[derive(Clone, Copy, Debug)]
struct Answer {
    image: Image,
    takes: Option<bool>,
}

/// Where the stream's sweep is on one channel.
#[derive(Clone, Copy, Debug)]
struct Sweep {
    /// The block it is at; `u8::MAX` before the first.
    block: u8,
    /// The pieces of it sent.
    sent: u8,
    /// The pieces of it to send.
    quota: u8,
}

impl Sweep {
    const NONE: Sweep = Sweep {
        block: u8::MAX,
        sent: 0,
        quota: 0,
    };

    fn within_quota(&self) -> bool {
        self.sent < self.quota
    }
}

/// What the node keeps of the images spreading
/// (spec "Updates over the mesh", `docs/core-interface.md`, "Memory").
pub(super) struct Spread {
    own: Option<Image>,
    gather: Option<Gather>,
    seek: Option<Seek>,
    /// The gather it asked the store to begin (`Action::Gather`), not yet
    /// answered.
    asked: Option<Image>,
    /// The images offered and the policy's answers, at most one for each
    /// image the neighbour table keeps. The core cannot ask the driver, so
    /// it keeps each image until the driver has answered, and the answer
    /// while the table keeps the image.
    answers: [Option<Answer>; IMAGES],
    /// The image the round of seeks last sought; none to begin with the
    /// newest.
    round: Option<Image>,
    /// After the oldest, no seek begins before this.
    rest_until: Option<Instant>,
    /// When a seek may next begin, if an image counts.
    look_at: Option<Instant>,
    /// The last channels it sent a piece on, and when: the only ones that
    /// can still be within their pace, since a pace holds at most this
    /// many.
    sent: [Option<(Channel, Instant)>; SERVED_CHANNELS],
    /// Frames of the send queue sent while a piece was due.
    passed: u8,
    /// On each channel, where its sweep is.
    sweeps: [Sweep; CHANNELS as usize],
    /// The piece of each block it streams next: from a random start,
    /// climbing, so a block's pieces repeat only after [`PIECES`].
    index: [u8; MAX_BLOCKS],
    /// The channels, a bit each, whose next heartbeat carries its section.
    section_to: u16,
    /// When its heartbeats next carry it for a rotation, if nothing changes.
    section_at: Instant,
    /// When the last such rotation began: an answer starts one at most a
    /// rotation after it.
    rotation_at: Option<Instant>,
    /// A neighbour's section named nothing as new as what it streams: its
    /// next heartbeat starts a rotation of its section.
    answer: bool,
    told: Option<Told>,
    /// The neighbour it last took a piece of its gather from, as far as it
    /// can tell: a piece does not name its sender. Its section goes on
    /// that one's home channel every rotation.
    helper: Option<NodeId>,
    /// Until when the frame after its slot heartbeat on its home channel
    /// may start, where its sleepy nodes listen.
    slot_open: Option<Instant>,
    /// The pieces still to go in the run after its slot heartbeat, the one
    /// under way among them.
    run_left: u8,
    /// When its last slot heartbeat went on its home channel.
    slot_at: Instant,
    /// When it last heard a heartbeat, or a piece that followed one in a
    /// run: a piece that ends within [`SLOT_LISTEN`] of it goes on the run.
    beat_heard: Instant,
    /// A sleepy node heard its anchor's slot heartbeat, and has yet to
    /// decide whether it listens for the run.
    slot_heard: bool,
    /// When it last heard other nodes' pieces on its home channel, the
    /// last few: they share the channel's pace with it.
    others: [Instant; OTHERS],
    /// The channel of the piece under way, and its checks.
    current: Option<Channel>,
    busy_checks: u8,
    /// Not before this: a listen-before-talk backoff or the bucket.
    ready_at: Instant,
}

impl Spread {
    pub(super) const fn new() -> Spread {
        Spread {
            own: None,
            gather: None,
            seek: None,
            asked: None,
            answers: [None; IMAGES],
            round: None,
            rest_until: None,
            look_at: None,
            sent: [None; SERVED_CHANNELS],
            passed: 0,
            sweeps: [Sweep::NONE; CHANNELS as usize],
            index: [0; MAX_BLOCKS],
            section_to: 0,
            section_at: Instant::ZERO,
            rotation_at: None,
            answer: false,
            told: None,
            helper: None,
            slot_open: None,
            run_left: 0,
            slot_at: Instant::ZERO,
            beat_heard: Instant::ZERO,
            slot_heard: false,
            others: [Instant::ZERO; OTHERS],
            current: None,
            busy_checks: 0,
            ready_at: Instant::ZERO,
        }
    }
}

/// What a channel needs of what this node holds: the lowest block a
/// neighbour heard there lacks, how many lack something, and how many of
/// them are sleepy.
#[derive(Clone, Copy, Debug, Default)]
struct Need {
    from: u8,
    count: u8,
    sleepy: u8,
}

/// What the update reads of the rest of the node.
#[derive(Clone, Copy)]
pub(super) struct View<'a> {
    pub(super) neighbours: &'a Neighbours,
    pub(super) config: &'a Config,
    pub(super) home: Channel,
    /// Its address's position, if it has one: a relay's is its own.
    pub(super) position: Option<Position>,
    /// It knows a position: with none every distance is the same to it
    /// (spec "Next hop").
    pub(super) knows: bool,
    pub(super) id: NodeId,
    /// It streams: a relay past its first rotation.
    pub(super) spreads: bool,
    pub(super) sleepy: bool,
    /// A sleepy node's anchor, the one relay that offers it an image.
    pub(super) anchor: Option<NodeId>,
    /// Its send queue is empty.
    pub(super) idle: bool,
}

/// The [`View`] of `node`, borrowing only the fields it reads, so that
/// the spread can be changed beside it.
macro_rules! view {
    ($node:expr) => {
        View {
            neighbours: &$node.neighbours,
            config: &$node.config,
            home: $node.home,
            position: $node.address(),
            knows: $node.knows_position(),
            id: $node.id,
            spreads: $node.stage == Stage::Running && !$node.sleepy(),
            sleepy: $node.sleepy(),
            anchor: $node.anchor().map(|a| a.id),
            idle: $node.queue.is_empty(),
        }
    };
}

/// A node's lease, as its neighbours give it and as it counts its own
/// seek: [`LEASE_ROTATIONS`] of its rotations and a heartbeat's lag, a
/// sleepy node's rotation being its beat (spec "Updates over the mesh").
fn lease(config: &Config, id: NodeId, sleepy: bool) -> Duration {
    let rotation = match sleepy {
        true => beat_period(config.numbers.delivery_ttl),
        false => heartbeat_interval(id, config).mul(u64::from(CHANNELS)),
    };
    rotation.mul(LEASE_ROTATIONS) + heartbeat_lag(config)
}

impl Spread {
    pub(super) fn image(&self) -> Option<Image> {
        self.own
    }

    pub(super) fn gathering(&self) -> Option<(Image, u8)> {
        self.gather.map(|g| (g.image, g.block))
    }

    pub(super) fn seeking(&self) -> Option<Image> {
        self.active().map(|s| s.image)
    }

    /// The seek under way, if one is.
    fn active(&self) -> Option<&Seek> {
        self.seek.as_ref().filter(|s| s.ends.is_some())
    }

    /// Its section; `version` is its build's, 0 for none, when the image
    /// it holds says what it runs. `seek` if the image it seeks goes
    /// first.
    fn section(&self, version: u32, seek: bool) -> Option<Section> {
        let runs = match version {
            0 => self.own.map_or(0, |o| o.version),
            v => v,
        };
        let (image, complete, have) = match (self.active().filter(|_| seek), self.gather, self.own)
        {
            (Some(s), _, _) => (Some(s.image), 0, s.seen.count()),
            (None, Some(g), _) => (Some(g.image), g.block, Self::have(&g)),
            (None, None, Some(o)) => (Some(o), o.blocks, 0),
            (None, None, None) if runs == 0 => return None,
            (None, None, None) => (None, 0, 0),
        };
        Some(Section {
            runs,
            image,
            complete,
            have,
        })
    }

    fn have(g: &Gather) -> u8 {
        let at = usize::from(g.block).checked_sub(1);
        at.and_then(|b| g.seen.get(b)).map_or(0, Seen::count)
    }

    pub(super) fn gathering_status(&self) -> Gathering {
        self.gather.map_or(Gathering::default(), |g| Gathering {
            version: g.image.version,
            blocks: g.image.blocks,
            complete: g.block,
            have: Self::have(&g),
        })
    }

    /// The image it streams: the one it gathers, else the one it holds
    /// whole.
    fn streams(&self) -> Option<Image> {
        self.gather.map(|g| g.image).or(self.own)
    }

    fn holds_block(&self, b: u8) -> bool {
        match self.gather {
            Some(g) => g.holds(b),
            None => self.own.is_some_and(|o| b < o.blocks),
        }
    }

    /// What its section tells that starts a rotation of it when it
    /// changes; the pieces of the next block may be stale, which the
    /// loss margin covers.
    fn told_now(&self, version: u32) -> Option<Told> {
        self.section(version, true)
            .map(|t| (t.runs, t.image.map(|i| i.version), t.complete))
    }

    fn rotation_due(&self, version: u32, now: Instant) -> bool {
        self.told_now(version) != self.told || now >= self.section_at || self.answer
    }

    /// The section a heartbeat sent on `channel` at `now` carries, if any
    /// (spec "Updates over the mesh"). A heartbeat skipped for a busy
    /// channel leaves its channel's bit for the next.
    pub(super) fn heartbeat_section(
        &self,
        v: &View<'_>,
        now: Instant,
        channel: Channel,
    ) -> Option<Section> {
        let version = v.config.node.version;
        // Its sleepy nodes there hear what it streams them: the relays at
        // home there do not hear what it seeks.
        if self.serves_sleepy(v, now, channel) {
            return self.section(version, false);
        }
        // Every heartbeat while it seeks, so that one lost costs the seek
        // one channel's holders for a rotation.
        let every = self.active().is_some() || self.restates_on(v, now) == Some(channel);
        let due = every || self.rotation_due(version, now) || self.section_to & bit(channel) != 0;
        due.then(|| self.section(version, true)).flatten()
    }

    /// Whether a heartbeat on `channel` is the one its sleepy nodes hear
    /// while one of them lacks a block it holds: it then says what it
    /// streams them, since they hear no other of its heartbeats and listen
    /// for the piece after this one only if they know.
    fn serves_sleepy(&self, v: &View<'_>, now: Instant, channel: Channel) -> bool {
        channel == v.home && self.needs(v, now)[usize::from(v.home.index())].sleepy > 0
    }

    /// A heartbeat with the section went on `channel`: a rotation of them
    /// starts now if one is due. A sleepy node's rotation is its one beat,
    /// which its anchor hears.
    pub(super) fn section_sent(
        &mut self,
        version: u32,
        sleepy: bool,
        now: Instant,
        channel: Channel,
    ) {
        if self.rotation_due(version, now) {
            self.told = self.told_now(version);
            self.section_at = now + SECTION_EVERY;
            self.section_to = ALL_CHANNELS;
            self.rotation_at = Some(now);
            self.answer = false;
        }
        self.section_to &= match sleepy {
            true => 0,
            false => !bit(channel),
        };
    }

    fn rotation(v: &View<'_>) -> Duration {
        heartbeat_interval(v.id, v.config).mul(u64::from(CHANNELS))
    }

    /// Where a node that gathers says so again each rotation: on the home
    /// channel of the helper it last took a piece from, or before its
    /// first piece of the best holder it hears; a sleepy node on its
    /// anchor's, where all its beats go.
    fn restates_on(&self, v: &View<'_>, now: Instant) -> Option<Channel> {
        let g = self.gather.filter(|g| g.block < g.image.blocks)?;
        if v.sleepy {
            return Some(v.home);
        }
        let helper = self
            .helper
            .and_then(|id| v.neighbours.get(id))
            .or_else(|| self.holder_of(v, g.block, now))?;
        Some(helper.home)
    }

    /// The neighbour whose stream carries block `b` of the image it
    /// gathers to it, by the helpers' own rule: a relay at home on its
    /// channel that holds the block, else the best holder elsewhere, most
    /// blocks from the first, then the lowest ID.
    fn holder_of<'a>(&self, v: &View<'a>, b: u8, now: Instant) -> Option<&'a Neighbour> {
        let image = self.gather?.image;
        v.neighbours
            .unexpired(now)
            .map(|(_, m)| m)
            .filter(|m| !m.sleepy() && Self::complete_of(v, m, image) > b)
            .max_by_key(|m| {
                (
                    m.home == v.home,
                    Self::complete_of(v, m, image),
                    core::cmp::Reverse(m.id.0),
                )
            })
    }

    /// `UpdateStore::Holds`. A gather of no newer image ends, and a seek
    /// whose image no longer counts.
    pub(super) fn holds_image(&mut self, v: &View<'_>, image: Image, rng: &mut Rng, now: Instant) {
        if self.own == Some(image) {
            return;
        }
        self.random_starts(rng);
        self.own = Some(image);
        if self
            .gather
            .is_some_and(|g| g.image.version <= image.version)
        {
            self.gather = None;
            self.helper = None;
        }
        self.section_at = now;
        self.look(now);
        self.seek_counts(v, now);
    }

    /// `UpdateStore::Gather`: the store gathers `image`, holding the
    /// blocks `held`. The driver tells it as the store begins or resumes
    /// a gather, and its answers come in order, so it is what the store
    /// gathers now, asked or not: the gather under way learns what the
    /// store holds, and another begins in place of any, its seek ended and
    /// an ask of it answered. One of an image no newer than what the node
    /// runs and holds the driver never begins, and is not taken.
    pub(super) fn told_gather(
        &mut self,
        v: &View<'_>,
        image: Image,
        held: u64,
        rng: &mut Rng,
        now: Instant,
    ) {
        if self.asked == Some(image) {
            self.asked = None;
        }
        if let Some(g) = self.gather.as_mut().filter(|g| g.image == image) {
            g.store_holds(held);
            return;
        }
        let runs = v.config.node.version;
        let own = self.own.map_or(0, |o| o.version);
        if !fits(&image) || image.version <= runs.max(own) {
            return;
        }
        if self.seek.is_some_and(|s| s.image == image) {
            self.seek = None;
        }
        self.random_starts(rng);
        self.gather = Some(Gather::new(image, held, now));
        self.helper = None;
        // A new round from the newest, once this one starves.
        self.round = None;
        self.rest_until = None;
        self.section_at = now;
        self.look(now);
        self.seek_counts(v, now);
    }

    /// Each block's pieces from a random start, so that two holders of it
    /// seldom send the same, and every sweep from the first block.
    fn random_starts(&mut self, rng: &mut Rng) {
        self.sweeps = [Sweep::NONE; CHANNELS as usize];
        for index in &mut self.index {
            *index = rng.range(0, PIECES as u64 - 1) as u8;
        }
    }

    /// `UpdateStore::Proof`: the table of `image` was checked. It answers
    /// the seek only while all of the table's pieces are handed and none
    /// was answered: else it is stale, of a table the driver dropped when
    /// another image was sought. One that failed ends the seek, its pieces
    /// dropped, as a seek that ended without a proof; one that proves stays
    /// proven while no other image is sought, and the node asks its store
    /// to gather the image.
    pub(super) fn proof(
        &mut self,
        v: &View<'_>,
        image: Image,
        ok: bool,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let Some(s) = self
            .seek
            .as_mut()
            .filter(|s| s.image == image && s.checking())
        else {
            return;
        };
        if !ok {
            // The driver dropped the table with its pieces, and the seek
            // ends, so that pieces not of the image cost one signature's
            // check a seek (spec "Updates over the mesh", the proof).
            s.seen = Seen::EMPTY;
            self.end_seek(now);
            return;
        }
        s.proven = true;
        if s.ends.is_some() {
            self.ask_gather(v, now, emit);
        }
    }

    /// The seek's table is proven: it asks the store to gather the image,
    /// if the node still wants it. The gather begins with the store's
    /// answer; until then the seek goes on to its lease, its section
    /// telling every piece of the table, so that no holder streams to it.
    fn ask_gather(&mut self, v: &View<'_>, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(s) = self.seek.filter(|s| s.proven) else {
            return;
        };
        if !self.wanted(v, &s.image) {
            self.end_seek(now);
            return;
        }
        self.asked = Some(s.image);
        emit(Action::Gather(s.image));
    }

    /// `UpdateStore::Block`: a block of the gather decoded or failed; of
    /// another image than the one gathered it is stale.
    pub(super) fn block_done(&mut self, image: Image, index: u8, ok: bool) {
        if let Some(g) = self.gather.as_mut().filter(|g| g.image == image) {
            g.decoded(index, ok);
        }
    }

    /// An image offered whose policy the driver has not yet given
    /// (`Core::offered`).
    pub(super) fn offered(&self) -> Option<Image> {
        self.answers
            .iter()
            .flatten()
            .find(|a| a.takes.is_none())
            .map(|a| a.image)
    }

    /// The driver's policy on `image` (`Core::policy`): if it takes it, the
    /// node looks for a seek.
    pub(super) fn policy(&mut self, image: Image, takes: bool, now: Instant) {
        for a in self.answers.iter_mut().flatten() {
            if a.image == image {
                a.takes = Some(takes);
            }
        }
        if takes {
            self.look(now);
        }
    }

    /// `UpdateStore::Rejected`: the image gathered, of `version`, failed its
    /// check as it was staged, or cannot fit the slot. The gather ends, and
    /// no image of that version counts any more.
    pub(super) fn rejected(&mut self, v: &View<'_>, version: u32, now: Instant) {
        if self.gather.is_some_and(|g| g.image.version == version) {
            self.gather = None;
            self.helper = None;
            self.section_at = now;
        }
        for a in self.answers.iter_mut().flatten() {
            if a.image.version == version {
                a.takes = Some(false);
            }
        }
        if self.asked.is_some_and(|a| a.version == version) {
            self.asked = None;
        }
        self.look(now);
        self.seek_counts(v, now);
    }

    /// A seek the node no longer wants ends at once (spec "Updates over the
    /// mesh", rule 1): it came to run, hold or gather that version or a
    /// newer one, or its policy gave it up. Offers that lapse end it only
    /// at its lease, so that a forged heartbeat in a holder's name cannot.
    /// An answer of its driver that comes after is stale, and changes
    /// nothing.
    fn seek_counts(&mut self, v: &View<'_>, now: Instant) {
        let Some(s) = self.active() else {
            return;
        };
        if !self.wanted(v, &s.image) {
            self.end_seek(now);
        }
    }

    /// Whether the node wants `image` by its own state alone: newer than
    /// what it runs, holds and gathers, and taken by its policy.
    fn wanted(&self, v: &View<'_>, image: &Image) -> bool {
        self.above(v, image)
            && self
                .answers
                .iter()
                .flatten()
                .any(|a| a.takes == Some(true) && a.image == *image)
    }

    /// The seek under way ends; the driver keeps what it holds of the
    /// table until another image is sought.
    fn end_seek(&mut self, now: Instant) {
        if let Some(s) = self.seek.as_mut() {
            s.ends = None;
        }
        self.look(now);
    }

    /// Something changed that may let a seek begin: it is looked at now.
    fn look(&mut self, now: Instant) {
        self.look_at = Some(self.look_at.map_or(now, |t| t.min(now)));
    }

    /// When the seek ends, or one may begin: [`Spread::seek_step`] is due
    /// then.
    pub(super) fn seek_at(&self) -> Option<Instant> {
        match self.active() {
            // A table being checked is waited for.
            Some(s) => s.ends.filter(|_| !s.checking()),
            None => self
                .look_at
                .map(|t| self.rest_until.map_or(t, |r| t.max(r))),
        }
    }

    /// The seek ends if its lease is over; a seek begins if an image counts
    /// and no gather was fed within [`fed_within`]: the newest that counts,
    /// or after a seek the next below it, and after the oldest none for a
    /// lease (spec "Updates over the mesh").
    pub(super) fn seek_step(&mut self, v: &View<'_>, now: Instant, emit: &mut dyn FnMut(Action)) {
        if let Some(s) = self.active().copied() {
            let wanted = self.wanted(v, &s.image);
            if wanted && (s.checking() || s.ends.is_some_and(|t| now < t)) {
                return;
            }
            // Ended unproven: what the driver holds of it is kept.
            self.end_seek(now);
        }
        if self.rest_until.is_some_and(|r| now < r) {
            return;
        }
        self.rest_until = None;
        let mut any = false;
        let mut next = None;
        for image in v.neighbours.images().filter(|i| self.counts(v, i, now)) {
            any = true;
            let below = self.round.is_none_or(|r| rank(&image) < rank(&r));
            if below && next.is_none_or(|n| rank(&image) > rank(&n)) {
                next = Some(image);
            }
        }
        if !any {
            self.round = None;
            self.look_at = None;
            return;
        }
        if let Some(g) = self.gather.filter(|g| now < g.fed + fed_within(v.config)) {
            self.look_at = Some(g.fed + fed_within(v.config));
            return;
        }
        let lease = lease(v.config, v.id, v.sleepy);
        let Some(image) = next else {
            // After the oldest: a lease in which its neighbours hear what it
            // gathers or holds.
            self.round = None;
            self.rest_until = Some(now + lease);
            self.look_at = Some(now + lease);
            return;
        };
        let s = match self.seek.as_mut().filter(|s| s.image == image) {
            Some(s) => s,
            None => {
                // The driver drops the table it held, and so any gather
                // asked of it.
                self.asked = None;
                self.seek.insert(Seek::new(image))
            }
        };
        s.ends = Some(now + lease);
        let proven = s.proven;
        self.round = Some(image);
        self.look_at = None;
        match proven {
            // Its driver still holds the table that proved it, as no other
            // image was sought since: the store is asked again.
            true => self.ask_gather(v, now, emit),
            false => emit(Action::Seek(image)),
        }
    }

    /// Whether `image`, one of those the neighbour table keeps, counts: it
    /// is newer than what this node runs, holds and gathers, the policy
    /// took it, and a neighbour that may stream to this node offers it.
    fn counts(&self, v: &View<'_>, image: &Image, now: Instant) -> bool {
        self.wanted(v, image)
            && v.neighbours.unexpired(now).any(|(_, n)| {
                Self::offerer(v, n.id, n.sleepy())
                    && v.neighbours
                        .section(n)
                        .is_some_and(|u| u.offers() == Some(*image))
            })
    }

    /// Whether `image` is newer than what it runs, holds whole and
    /// gathers, and of a shape it can take.
    fn above(&self, v: &View<'_>, image: &Image) -> bool {
        let runs = v.config.node.version;
        let own = self.own.map_or(0, |o| o.version);
        let gathers = self.gather.map_or(0, |g| g.image.version);
        fits(image) && image.version > runs.max(own).max(gathers)
    }

    /// `UpdateStore::Dropped`: the store no longer gathers `image`. The
    /// gather ends, and the version is not given up: the image may count
    /// and be sought again. Of another image it changes nothing.
    pub(super) fn dropped(&mut self, v: &View<'_>, image: Image, now: Instant) {
        if self.gather.is_none_or(|g| g.image != image) {
            return;
        }
        self.gather = None;
        self.helper = None;
        self.section_at = now;
        self.look(now);
        self.seek_counts(v, now);
    }

    /// Whether the section of `id`, `sleepy` if its flag says so, may
    /// offer this node an image: a relay's, as a sleepy node serves
    /// nothing, and to a sleepy node only its anchor's, as it alone
    /// streams to it.
    fn offerer(v: &View<'_>, id: NodeId, sleepy: bool) -> bool {
        !sleepy && (!v.sleepy || v.anchor == Some(id))
    }

    /// A heartbeat of `from`, a relay that may stream to this node if
    /// `offerer`, carried `section`, which the neighbour table keeps (spec
    /// "Updates over the mesh"): an image it offers that is newer than what
    /// this node holds waits for the driver's policy, asked once, and a
    /// neighbour that lags is answered with a rotation of this node's
    /// section.
    pub(super) fn section_heard(
        &mut self,
        v: &View<'_>,
        section: Section,
        offerer: bool,
        now: Instant,
    ) {
        let told = section.image.map_or(0, |i| i.version).max(section.runs);
        let lags = self
            .streams()
            .is_some_and(|i| v.spreads && told < i.version);
        let rotated = self
            .rotation_at
            .is_some_and(|t| now < t + Self::rotation(v));
        if lags && !rotated {
            self.answer = true;
        }
        let Some(image) = section.offers().filter(|_| offerer) else {
            return;
        };
        // An image the table does not keep counts for nothing.
        if !self.above(v, &image) || !v.neighbours.images().any(|i| i == image) {
            return;
        }
        if let Some(a) = self.answers.iter().flatten().find(|a| a.image == image) {
            if a.takes == Some(true) && self.active().is_none() && self.look_at.is_none() {
                self.look(now);
            }
            return;
        }
        // A place whose image the table no longer keeps.
        let free = self
            .answers
            .iter()
            .position(|a| a.is_none_or(|a| !v.neighbours.images().any(|i| i == a.image)));
        let Some(k) = free else {
            return;
        };
        self.answers[k] = Some(Answer { image, takes: None });
    }

    /// Its slot heartbeat went on its home channel: if it was on time, a
    /// relay whose sleepy nodes there gather what it holds sends them a
    /// run of its stream's pieces at once, while they listen: the pieces
    /// the pace gives its home channel in a rotation, less those it heard
    /// others send there since its last slot heartbeat, and one at least.
    /// A late one carries its timing, after which they do not listen
    /// (spec "Updates over the mesh").
    pub(super) fn slot_heartbeat(&mut self, v: &View<'_>, now: Instant, on_time: bool) {
        let home = self.needs(v, now)[usize::from(v.home.index())];
        if on_time && home.sleepy > 0 {
            let paced = Self::rotation(v).as_micros() / PACE.as_micros();
            let others = self.others.iter().filter(|&&o| o > self.slot_at).count() as u64;
            self.run_left = paced.saturating_sub(others).clamp(1, u64::from(u8::MAX)) as u8;
            self.slot_open = Some(now + SLOT_START);
            // A wait for a pace that had nothing to send ends: this run
            // is its own chance, and the bucket is asked again.
            self.ready_at = self.ready_at.min(now);
        }
        self.slot_at = now;
    }

    /// A piece's transmission ended: the next of its run may start at
    /// once, while the sleepy nodes still listen.
    pub(super) fn piece_done(&mut self, now: Instant) {
        if self.run_left > 0 {
            self.slot_open = Some(now + SLOT_START);
            self.ready_at = self.ready_at.min(now);
        }
    }

    /// A sleepy node heard its anchor's slot heartbeat on time: it decides
    /// whether it listens once the heartbeat's section is taken.
    pub(super) fn slot_heard(&mut self) {
        self.slot_heard = true;
    }

    /// Whether its anchor's slot heartbeat on time was just heard, once.
    pub(super) fn take_slot_heard(&mut self) -> bool {
        core::mem::take(&mut self.slot_heard)
    }

    /// A sleepy node heard the slot heartbeat on time of its `anchor`:
    /// whether it listens for the piece after it, as it does while it seeks
    /// or gathers and its anchor holds a block it lacks.
    pub(super) fn helped_by(&self, neighbours: &Neighbours, anchor: Option<&Neighbour>) -> bool {
        let Some((i, complete)) = anchor
            .and_then(|n| neighbours.section(n))
            .and_then(|u| u.image.map(|i| (i, u.complete)))
        else {
            return false;
        };
        let seeks = self
            .active()
            .is_some_and(|s| s.image.version == i.version && complete > 0);
        let gathers = self
            .gather
            .is_some_and(|g| g.image.version == i.version && complete > g.block);
        seeks || gathers
    }

    /// A heartbeat was heard: a piece that ends within [`SLOT_LISTEN`] is
    /// its sender's piece after the slot.
    pub(super) fn beat_heard(&mut self, now: Instant) {
        self.beat_heard = now;
    }

    /// A piece was heard; whether it followed a heartbeat or a piece of
    /// its run within [`SLOT_LISTEN`], so that the next may follow it. A
    /// piece of the table it seeks, or of a block it lacks of its gather,
    /// goes to the driver once; a gather's feeds it.
    pub(super) fn update_heard(
        &mut self,
        v: &View<'_>,
        u: Update<'_>,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let Update {
            version,
            block,
            index,
            bytes,
        } = u;
        // Another node sends here: it shares the channel's pace.
        let o = &mut self.others;
        o.rotate_right(1);
        o[0] = now;
        let run = now.since(self.beat_heard) <= SLOT_LISTEN;
        if run {
            self.beat_heard = now;
        }
        if usize::from(index) >= PIECES {
            return run;
        }
        let sought = self
            .seek
            .as_mut()
            .filter(|s| s.takes() && s.image.version == version && block == 0);
        let gathered = self.gather.as_mut().filter(|g| g.image.version == version);
        let new = match (sought, gathered) {
            (Some(s), _) => s.seen.mark(index),
            (None, Some(g)) => {
                let new = g.take(block, index);
                if new {
                    g.fed = now;
                    self.helper = self.holder_of(v, block, now).map(|m| m.id);
                }
                new
            }
            (None, None) => false,
        };
        if new {
            let mut piece = Piece {
                block,
                index,
                bytes: [0; PIECE_BYTES],
            };
            piece.bytes.copy_from_slice(bytes);
            emit(Action::StorePiece(piece));
        }
        run
    }

    /// The blocks from the first of the image it streams that `m` holds,
    /// by its section.
    fn complete_of(v: &View<'_>, m: &Neighbour, image: Image) -> u8 {
        v.neighbours
            .section(m)
            .filter(|u| u.image.is_some_and(|i| i.version == image.version))
            .map_or(0, |u| u.complete)
    }

    /// Whether this node streams to the gatherer `n` on `n`'s channel. To
    /// a sleepy node only as its anchor, the one relay whose slot
    /// heartbeats it wakes for, known by its address. To another whose home
    /// is this node's, always, and to one that seeks, block 0, three pieces
    /// at most, whose seek ends before it could tell the same for a lease.
    /// Elsewhere, unless a better holder serves it:
    /// a relay this node hears, at home on another channel than `n`, that
    /// holds more blocks from the first than `n`, lies no farther from `n`
    /// than this node, and holds more of them than this node, or as many
    /// with a lower ID; but not once `n` shows no progress for its lease
    /// ([`Spread::stalled`]; spec "Updates over the mesh").
    /// `complete` holds [`Spread::complete_of`] by slot, and `mine` this
    /// node's own count.
    fn streams_to(
        v: &View<'_>,
        n: &Neighbour,
        complete: &[u8; NEIGHBOURS],
        mine: u8,
        now: Instant,
    ) -> bool {
        if n.sleepy() {
            return Some(n.position) == v.position;
        }
        if n.home == v.home {
            return true;
        }
        let Some(u) = v.neighbours.section(n) else {
            return false;
        };
        if u.complete == 0 || Self::stalled(v, n, now) {
            return true;
        }
        let far = n.local.distance2(Point::default());
        !v.neighbours.unexpired(now).any(|(j, m)| {
            let k = complete[j];
            !m.sleepy()
                && m.home != n.home
                && k > u.complete
                && (k > mine || k == mine && m.id.0 < v.id.0)
                && (!v.knows || m.local.distance2(n.local) <= far)
        })
    }

    /// The gatherers at home on `on`, or on every channel, that this node
    /// streams its image to ([`Spread::gatherer`], [`Spread::streams_to`]),
    /// a bit for each by its slot, none if it streams none: worked out once
    /// for every block a call looks at, as each is a pass over the table.
    fn served(&self, v: &View<'_>, on: Option<Channel>, now: Instant) -> u64 {
        let Some(image) = self.streams() else {
            return 0;
        };
        let mut complete = [0; NEIGHBOURS];
        for (j, m) in v.neighbours.unexpired(now) {
            complete[j] = Self::complete_of(v, m, image);
        }
        let mine = self
            .section(v.config.node.version, false)
            .map_or(0, |s| s.complete);
        v.neighbours
            .unexpired(now)
            .filter(|(_, n)| {
                on.is_none_or(|c| n.home == c)
                    && Self::gatherer(v, n, image, now).is_some()
                    && Self::streams_to(v, n, &complete, mine, now)
            })
            .fold(0, |served, (j, _)| served | 1 << j)
    }

    /// The section of `n` if it gathers `image` and was heard within its
    /// lease, [`LEASE_ROTATIONS`] of `n`'s rotations and a heartbeat's lag,
    /// a sleepy node's rotation being its beat: a stream to a gatherer that
    /// fell silent, moved away or completed then stops within that time,
    /// and one whose restatement was lost once goes on
    /// (spec "Updates over the mesh").
    fn gatherer(v: &View<'_>, n: &Neighbour, image: Image, now: Instant) -> Option<Section> {
        let lease = Self::lease_of(v, n);
        let at = Neighbours::section_at(n)?;
        if now > at + lease {
            return None;
        }
        v.neighbours.section(n).filter(|u| u.gathers(image.version))
    }

    /// Whether gatherer `n` shows no progress: its section has told the
    /// same for its lease, so whoever this node would stand back for does
    /// not reach it. Once its own pieces show, it stands back again: going
    /// on to the end of the block sent more pieces twice in the simulator
    /// (roadmap D247).
    fn stalled(v: &View<'_>, n: &Neighbour, now: Instant) -> bool {
        Neighbours::section_still(n, now).is_some_and(|still| still > Self::lease_of(v, n))
    }

    /// Gatherer `n`'s lease ([`lease`]).
    fn lease_of(v: &View<'_>, n: &Neighbour) -> Duration {
        lease(v.config, n.id, n.sleepy())
    }

    fn needs(&self, v: &View<'_>, now: Instant) -> [Need; CHANNELS as usize] {
        let mut need = [Need::default(); CHANNELS as usize];
        let Some(image) = self.streams() else {
            return need;
        };
        let served = self.served(v, None, now);
        for (j, n) in v.neighbours.unexpired(now) {
            let Some(u) = Self::gatherer(v, n, image, now) else {
                continue;
            };
            if served & 1 << j == 0 {
                continue;
            }
            let lacks = |b: u8| Self::lacking(image, &u, b) > 0;
            let Some(from) = (u.complete..image.blocks).find(|&b| self.holds_block(b) && lacks(b))
            else {
                continue;
            };
            let c = &mut need[usize::from(n.home.index())];
            if c.count == 0 {
                *c = Need {
                    from,
                    count: 0,
                    sleepy: 0,
                };
            }
            c.from = c.from.min(from);
            c.count = c.count.saturating_add(1);
            c.sleepy = c.sleepy.saturating_add(u8::from(n.sleepy()));
        }
        need
    }

    /// The channels it streams on: its home, then those whose neighbours
    /// lack the most of what it holds, at most [`SERVED_CHANNELS`].
    fn stream_channels(
        &self,
        v: &View<'_>,
        now: Instant,
    ) -> [Option<(Channel, Need)>; SERVED_CHANNELS] {
        let need = self.needs(v, now);
        let mut out = [None; SERVED_CHANNELS];
        for c in Channel::all() {
            let n = need[usize::from(c.index())];
            if n.count == 0 {
                continue;
            }
            let better = |o: &Option<(Channel, Need)>| match o {
                None => true,
                Some((oc, on)) => (c == v.home, n.count) > (*oc == v.home, on.count),
            };
            if let Some(i) = out.iter().position(better) {
                out[i..].rotate_right(1);
                out[i] = Some((c, n));
            }
        }
        out
    }

    /// The pieces of block `b` the neighbour on channel `c` furthest
    /// behind on it lacks, by their sections: all of the block for one
    /// that lacks an earlier block, what it lacks of it for one at it.
    /// `served` is [`Spread::served`].
    fn deficit(&self, v: &View<'_>, c: Channel, b: u8, served: u64, now: Instant) -> u8 {
        let Some(image) = self.streams() else {
            return 0;
        };
        v.neighbours
            .unexpired(now)
            .filter(|&(j, n)| n.home == c && served & 1 << j != 0)
            .filter_map(|(_, n)| Self::gatherer(v, n, image, now))
            .map(|u| Self::lacking(image, &u, b))
            .max()
            .unwrap_or(0)
    }

    /// The pieces of block `b` of `image` a neighbour's section `u` lacks:
    /// none of a block before the first it lacks, what it lacks of that
    /// one, all of any after. A seek, `complete` 0, takes block 0 alone,
    /// so it lacks no other (spec "Updates over the mesh").
    fn lacking(image: Image, u: &Section, b: u8) -> u8 {
        if u.complete == 0 && b > 0 {
            return 0;
        }
        let k = image.pieces(b);
        match u.complete.cmp(&b) {
            core::cmp::Ordering::Greater => 0,
            core::cmp::Ordering::Equal => k.saturating_sub(u.have),
            core::cmp::Ordering::Less => k,
        }
    }

    /// The block whose piece goes next on channel `c`: the block its sweep
    /// is at until it has sent what the neighbour furthest behind on it
    /// lacks and the loss margin, then the next block it holds that a
    /// neighbour there lacks, in order, and from the first again.
    fn stream_block(&self, v: &View<'_>, c: Channel, now: Instant) -> Option<u8> {
        let image = self.streams()?;
        let blocks = image.blocks;
        let sweep = self.sweeps[usize::from(c.index())];
        let cur = sweep.block;
        let served = self.served(v, Some(c), now);
        let wanted = |b: u8| self.holds_block(b) && self.deficit(v, c, b, served, now) > 0;
        if sweep.within_quota() && wanted(cur) {
            return Some(cur);
        }
        if let Some(b) = self.tail(v, c, served, now) {
            return Some(b);
        }
        (cur.saturating_add(1)..blocks)
            .find(|&b| wanted(b))
            .or_else(|| (0..blocks.min(cur.saturating_add(1))).find(|&b| wanted(b)))
    }

    /// The block whose quota went on `c` while a neighbour there still
    /// lacks it, the lowest such: the stream goes on with fresh pieces of
    /// it, at the pace, until the neighbour's section shows it complete or
    /// its lease ends, so that a quota cut short by lost pieces never
    /// leaves the channel silent (spec "Updates over the mesh"). `served`
    /// is [`Spread::served`].
    fn tail(&self, v: &View<'_>, c: Channel, served: u64, now: Instant) -> Option<u8> {
        let image = self.streams()?;
        let sweep = self.sweeps[usize::from(c.index())];
        let cur = sweep.block;
        if cur == u8::MAX || sweep.within_quota() {
            return None;
        }
        let lowest = (0..image.blocks)
            .find(|&b| self.holds_block(b) && self.deficit(v, c, b, served, now) > 0)?;
        (lowest == cur).then_some(cur)
    }

    /// Whether the channel's pace lets a piece go on `c` at `t`, and if not,
    /// when it will (spec "Updates over the mesh"): one a [`GAP`] or a
    /// [`PACE`] on each channel, on at most [`SERVED_CHANNELS`] in one pace.
    fn pace_allows(&self, v: &View<'_>, c: Channel, t: Instant) -> Instant {
        let mut at = t;
        for (d, x) in self.sent.iter().flatten() {
            if *d == c {
                // On its home channel it hears the others that send there,
                // and takes its share: one piece in k + 1 paces when k
                // others sent since its last.
                let k = if c == v.home {
                    self.others.iter().filter(|&&o| o > *x).count() as u64
                } else {
                    0
                };
                // The pace is a floor: with no other sender heard there
                // since its last piece and nothing else to send, the next
                // goes a gap after it.
                let alone =
                    k == 0 && v.idle && self.tail(v, c, self.served(v, Some(c), t), t).is_none();
                at = at.max(if alone {
                    *x + GAP
                } else {
                    *x + PACE.mul(k + 1)
                });
            }
        }
        let mut ends = [Instant::ZERO; SERVED_CHANNELS];
        let mut n = 0;
        for (d, x) in self.sent.iter().flatten() {
            if *d != c && *x + PACE > at {
                ends[n] = *x + PACE;
                n += 1;
            }
        }
        if n >= SERVED_CHANNELS {
            ends[..n].sort_unstable();
            at = at.max(ends[n - SERVED_CHANNELS]);
        }
        at
    }

    /// The channel of the next piece and when the pace lets it go. The
    /// run after the slot heartbeat is the home channel's pace for the
    /// rotation, sent together: while a sleepy node needs the stream
    /// there, it goes only then.
    fn next_out(&self, v: &View<'_>, now: Instant) -> Option<(Channel, Instant)> {
        let home = v.home;
        self.stream_channels(v, now)
            .into_iter()
            .flatten()
            .filter_map(|(c, need)| match self.slot_open {
                Some(_) if c == home => Some((c, now)),
                None if c == home && need.sleepy > 0 => None,
                _ => Some((c, self.pace_allows(v, c, now))),
            })
            .min_by_key(|x| x.1)
    }

    fn due_at(&self, v: &View<'_>, now: Instant) -> Option<Instant> {
        if !v.spreads {
            return None;
        }
        if let Some(c) = self.current {
            return Some(self.ready_at.max(self.pace_allows(v, c, now)));
        }
        if let Some(t) = self.slot_open {
            // The frame after the slot goes at once or not at all.
            return Some(t.max(self.ready_at));
        }
        self.next_out(v, now).map(|(_, t)| t.max(self.ready_at))
    }

    /// When the update job is next ready of its own accord: a time past
    /// is now. Asked with no time, it may name a time at which
    /// [`Spread::start`] then finds nothing; that one sets `ready_at` past
    /// the moment, so the node does not wake again for it.
    pub(super) fn ready_at(&self, v: &View<'_>) -> Option<Instant> {
        self.due_at(v, Instant::ZERO)
    }

    /// Whether a piece has waited behind [`PASS`] frames of the send
    /// queue, or is the frame after a slot heartbeat, and goes before the
    /// next.
    pub(super) fn first(&self) -> bool {
        self.passed >= PASS || self.slot_open.is_some()
    }

    /// A frame of the send queue went: it passed a piece that was due.
    pub(super) fn passed(&mut self, v: &View<'_>, now: Instant) {
        if self.due_at(v, now).is_some_and(|t| t <= now) {
            self.passed = self.passed.saturating_add(1);
        }
    }

    fn frame(&self, v: &View<'_>, c: Channel, now: Instant) -> Option<(Frame, u8)> {
        self.stream_channels(v, now)
            .into_iter()
            .flatten()
            .find(|(d, _)| *d == c)?;
        let block = self.stream_block(v, c, now)?;
        let image = self.streams()?;
        let packet = Update {
            version: image.version,
            block,
            index: self.index[usize::from(block)],
            bytes: &[0; PIECE_BYTES],
        };
        Some((
            mac::frame(&Packet::Update(packet), c, MIN_PREAMBLE_SYMBOLS)?,
            block,
        ))
    }

    /// Start the next piece that is due: its check of the channel, once
    /// the bucket holds it with the reply reserve left, as a forward must
    /// (spec "Duty cycle cap"); whether it took the radio.
    pub(super) fn start(
        &mut self,
        v: &View<'_>,
        radio: &mut Radio,
        rng: &mut Rng,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        if self.slot_open.is_some_and(|t| now > t) {
            // The frame after the slot heartbeat could not start at once.
            self.slot_end(SlotPiece::Late, emit);
        }
        if !v.spreads || now < self.ready_at {
            if now < self.ready_at {
                self.slot_end(SlotPiece::Late, emit);
            }
            return false;
        }
        if self.current.is_none() {
            let next = self.next_out(v, now);
            if self.slot_open.is_some() {
                match next {
                    Some((c, t)) if t <= now && c != v.home => {
                        self.slot_end(SlotPiece::OtherChannel, emit)
                    }
                    Some((_, t)) if t <= now => {}
                    _ => {
                        let why = self.slot_held(v, now);
                        self.slot_end(why, emit);
                    }
                }
            }
            let Some((c, _)) = next.filter(|o| o.1 <= now) else {
                self.slot_open = None;
                // Nothing goes now: not before the next that may, or a
                // pace on, when the neighbours' sections may need more.
                self.ready_at = next.map_or(now + PACE, |o| o.1);
                return false;
            };
            self.current = Some(c);
        }
        let Some(c) = self.current else {
            return false;
        };
        let Some((f, _)) = self.frame(v, c, now) else {
            self.current = None;
            self.ready_at = now + PACE;
            return false;
        };
        let airtime = mac::airtime(&f);
        if !affordable(radio, airtime, now) {
            self.slot_end(SlotPiece::Bucket, emit);
            // Two holders the bucket holds alike would wait out the same
            // refill and send together: each waits a random time more,
            // within two frames, as after a piece.
            let jitter = rng.duration(Duration::ZERO, FULL_FRAME.mul(2));
            self.ready_at = radio
                .budget()
                .allowed_at(airtime, REPLY_RESERVE, now)
                .map_or(now + PACE, |t| t + jitter);
            return false;
        }
        radio.check(Job::Update, c, emit);
        true
    }

    fn slot_end(&mut self, why: SlotPiece, emit: &mut dyn FnMut(Action)) {
        if why != SlotPiece::Sent {
            // The sleepy nodes stop listening when no piece follows.
            self.run_left = 0;
        }
        if self.slot_open.take().is_some() {
            emit(Action::Trace(Trace::SlotPiece(why)));
        }
    }

    /// A piece went on `c` at `now` in its pace: in place of this
    /// channel's entry of the last two, or of the oldest.
    fn paced(&mut self, c: Channel, now: Instant) {
        let slot = self
            .sent
            .iter()
            .position(|e| e.is_none_or(|(d, _)| d == c))
            .unwrap_or_else(|| {
                let oldest = self.sent.iter().flatten().map(|e| e.1).min();
                self.sent
                    .iter()
                    .position(|e| e.map(|e| e.1) == oldest)
                    .unwrap_or(0)
            });
        self.sent[slot] = Some((c, now));
    }

    fn slot_held(&self, v: &View<'_>, now: Instant) -> SlotPiece {
        let last = self.sent.iter().flatten().find(|(d, _)| *d == v.home);
        match last {
            Some((_, x)) if *x + PACE > now => SlotPiece::OwnPace,
            Some((_, x)) => {
                let k = self.others.iter().filter(|&&o| o > *x).count() as u64;
                if *x + PACE.mul(k + 1) > now {
                    SlotPiece::SharedPace
                } else {
                    SlotPiece::Channels
                }
            }
            None => SlotPiece::Channels,
        }
    }

    pub(super) fn check(
        &mut self,
        v: &View<'_>,
        radio: &mut Radio,
        rng: &mut Rng,
        busy: bool,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let Some(c) = self.current else {
            return;
        };
        if busy {
            self.busy_checks += 1;
            // After the slot heartbeat the sleepy nodes listen only now.
            let slot = self.slot_open.is_some();
            self.slot_end(SlotPiece::ChannelBusy, emit);
            if slot {
                self.current = None;
                self.busy_checks = 0;
            } else if let Some(at) = mac::check_again(self.busy_checks, None, rng, now) {
                self.ready_at = at;
            } else {
                // As a heartbeat is skipped: the piece waits its pace.
                self.sent_piece(rng, c, None, false, now);
            }
            return;
        }
        let Some((f, block)) = self.frame(v, c, now) else {
            self.current = None;
            return;
        };
        let airtime = mac::airtime(&f);
        if !affordable(radio, airtime, now) {
            // An owed reply spent the bucket since the check began.
            self.ready_at = now;
            return;
        }
        let deficit = self.deficit(v, c, block, self.served(v, Some(c), now), now);
        let slot = self.slot_open.is_some();
        self.slot_end(SlotPiece::Sent, emit);
        self.sent_piece(rng, c, Some((block, deficit)), slot, now);
        radio.serve(Job::Update, f, now, emit);
    }

    /// The piece went, or gave the channel up: the pace starts again,
    /// unless it was the piece after the slot heartbeat, which keeps none,
    /// and the stream moves on.
    fn sent_piece(
        &mut self,
        rng: &mut Rng,
        c: Channel,
        block: Option<(u8, u8)>,
        after_slot: bool,
        now: Instant,
    ) {
        // Two senders that start a pace together part by more than a frame,
        // and then hear each other, a quarter of the time each pace.
        let jitter = rng.duration(Duration::ZERO, FULL_FRAME.mul(2));
        self.current = None;
        self.busy_checks = 0;
        self.slot_open = None;
        if after_slot {
            self.run_left = self.run_left.saturating_sub(1);
        } else {
            self.passed = 0;
            self.paced(c, now + jitter);
        }
        if let Some((b, deficit)) = block {
            let at = &mut self.index[usize::from(b)];
            *at = ((usize::from(*at) + 1) % PIECES) as u8;
            let sweep = &mut self.sweeps[usize::from(c.index())];
            if sweep.block == b {
                // Within the quota, or past it in the block's tail.
                sweep.sent = sweep.sent.saturating_add(1);
            } else {
                // A new block of the sweep: what the neighbour furthest
                // behind on it lacks, and the margin for loss.
                *sweep = Sweep {
                    block: b,
                    sent: 1,
                    quota: sweep_pieces(deficit),
                };
            }
        }
    }
}

/// Whether a piece of `airtime` may go now: it must leave the reply
/// reserve, as a forward must (spec "Duty cycle cap").
fn affordable(radio: &Radio, airtime: Duration, now: Instant) -> bool {
    radio
        .budget()
        .would_allow_keeping(airtime, REPLY_RESERVE, now)
}

impl Node {
    /// The image this node holds whole, as its driver last said.
    pub fn image(&self) -> Option<Image> {
        self.spread.image()
    }

    /// The image it gathers and the first block it lacks.
    pub fn gathering(&self) -> Option<(Image, u8)> {
        self.spread.gathering()
    }

    /// The section a heartbeat sent on `channel` at `now` carries, if any
    /// ([`Spread::heartbeat_section`]).
    pub(super) fn heartbeat_section(&self, now: Instant, channel: Channel) -> Option<Section> {
        self.spread.heartbeat_section(&view!(self), now, channel)
    }

    pub(super) fn section_sent(&mut self, now: Instant, channel: Channel) {
        let sleepy = self.sleepy();
        self.spread
            .section_sent(self.config.node.version, sleepy, now, channel);
    }

    pub(super) fn holds_image(&mut self, image: Image, now: Instant) {
        let v = view!(self);
        self.spread.holds_image(&v, image, &mut self.rng, now);
    }

    pub(super) fn gather(&mut self, image: Image, held: u64, now: Instant) {
        let v = view!(self);
        self.spread.told_gather(&v, image, held, &mut self.rng, now);
    }

    pub(super) fn proof(
        &mut self,
        image: Image,
        ok: bool,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let v = view!(self);
        self.spread.proof(&v, image, ok, now, emit);
    }

    /// An image offered whose policy the driver has not yet given.
    pub fn offered(&self) -> Option<Image> {
        self.spread.offered()
    }

    /// The driver's policy on `image`, which [`Node::offered`] named.
    pub fn policy(&mut self, image: Image, takes: bool, now: Instant) {
        self.spread.policy(image, takes, now);
    }

    pub(super) fn dropped(&mut self, image: Image, now: Instant) {
        let v = view!(self);
        self.spread.dropped(&v, image, now);
    }

    pub(super) fn rejected(&mut self, version: u32, now: Instant) {
        let v = view!(self);
        self.spread.rejected(&v, version, now);
    }

    /// The image it seeks, while it seeks one.
    pub fn seeking(&self) -> Option<Image> {
        self.spread.seeking()
    }

    /// A seek ends or begins ([`Spread::seek_step`]).
    pub(super) fn seek_step(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let v = view!(self);
        self.spread.seek_step(&v, now, emit);
    }

    /// A heartbeat of `from`, `sleepy` if its flag says so, carried
    /// `section`: the neighbour table keeps it, and the spread hears it
    /// ([`Spread::section_heard`]).
    pub(super) fn section_heard(
        &mut self,
        from: NodeId,
        sleepy: bool,
        section: Section,
        now: Instant,
    ) {
        self.neighbours.section_heard(from, section, now);
        let v = view!(self);
        let offerer = Spread::offerer(&v, from, sleepy);
        self.spread.section_heard(&v, section, offerer, now);
    }

    /// Its slot heartbeat went on its home channel, on time or not
    /// ([`Spread::slot_heartbeat`]).
    pub(super) fn slot_heartbeat(&mut self, now: Instant, on_time: bool) {
        let v = view!(self);
        self.spread.slot_heartbeat(&v, now, on_time);
    }

    /// A sleepy node heard its anchor's slot heartbeat on time
    /// ([`Spread::helped_by`]).
    pub(super) fn anchor_slot_heard(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let anchor = self.anchor().and_then(|a| self.neighbours.get(a.id));
        if self.spread.helped_by(&self.neighbours, anchor) {
            emit(Action::Trace(Trace::PieceListen));
            self.awake_until_at_least(now + SLOT_LISTEN);
        }
    }

    /// A piece's transmission ended ([`Spread::piece_done`]).
    pub(super) fn update_sent(&mut self, now: Instant) {
        self.spread.piece_done(now);
    }

    pub(super) fn update_heard(
        &mut self,
        u: Update<'_>,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let v = view!(self);
        let run = self.spread.update_heard(&v, u, now, emit);
        // A sleepy node listens on while its anchor's run goes on.
        if run && self.sleepy() {
            self.awake_until_at_least(now + SLOT_LISTEN);
        }
    }

    pub(super) fn update_ready_at(&self) -> Option<Instant> {
        self.spread.ready_at(&view!(self))
    }

    pub(super) fn update_passed(&mut self, now: Instant) {
        let v = view!(self);
        self.spread.passed(&v, now);
    }

    /// Start the next piece that is due ([`Spread::start`]).
    pub(super) fn start_update(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        let v = view!(self);
        self.spread
            .start(&v, &mut self.radio, &mut self.rng, now, emit)
    }

    /// The check of the piece's channel completed ([`Spread::check`]).
    pub(super) fn update_check(&mut self, busy: bool, now: Instant, emit: &mut dyn FnMut(Action)) {
        let v = view!(self);
        self.spread
            .check(&v, &mut self.radio, &mut self.rng, busy, now, emit);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::node::Config;
    use crate::node::{Numbers, Switches};
    use crate::tables::send_queue::{Message, Outgoing};
    use crate::wire::{Heartbeat, HeartbeatRole};

    /// The pace is a floor: alone and idle, the next piece goes after the
    /// gap; with a frame queued or another sender heard, it keeps the pace.
    #[test]
    fn the_pace_is_a_floor() {
        let mut r = crate::Node::new(Config::default(), 1);
        let c = r.home;
        let x = Instant::ZERO + Duration::from_secs(100);
        r.spread.sent[0] = Some((c, x));
        assert_eq!(
            r.spread.pace_allows(&view!(r), c, x),
            x + GAP,
            "idle and alone: after the gap"
        );
        let message = Message::new(Default::default(), NodeId::NONE, &[], false);
        r.queue
            .push(Outgoing::new(
                message,
                1,
                NodeId::NONE,
                c,
                MIN_PREAMBLE_SYMBOLS,
                crate::tables::send_queue::Kind::Forward,
            ))
            .unwrap();
        assert_eq!(
            r.spread.pace_allows(&view!(r), c, x),
            x + PACE,
            "busy: the pace"
        );
        r.queue.clear();
        r.spread.others[0] = x + Duration::from_secs(1);
        assert_eq!(
            r.spread.pace_allows(&view!(r), c, x),
            x + PACE.mul(2),
            "another heard: shared"
        );
    }

    /// A slot heartbeat on its home channel that went late begins no run
    /// of pieces, but the pieces others sent there before it count no
    /// longer against the next run: the run's count is of those heard
    /// since the last slot heartbeat, late or not (spec "Updates over the
    /// mesh"). That a run follows one on time: `tests/update.rs`.
    #[test]
    fn a_late_slot_heartbeat_begins_no_run_but_counts_as_a_slot() {
        let mut r = crate::Node::new(Config::default(), 1);
        let heard = Instant::ZERO + Duration::from_secs(100);
        let late = heard + Duration::from_secs(1);
        r.spread.others[0] = heard;
        r.spread.slot_heartbeat(&view!(r), late, false);
        assert_eq!(r.spread.slot_at, late);
        assert_eq!((r.spread.run_left, r.spread.slot_open), (0, None));
        assert_eq!(
            r.spread
                .others
                .iter()
                .filter(|&&o| o > r.spread.slot_at)
                .count(),
            0
        );
    }

    /// A sleepy node streams nothing, so its section offers nothing, though
    /// it holds the proof: a relay that took it would gather what no
    /// neighbour may stream to it (spec "Updates over the mesh").
    #[test]
    fn a_sleepy_node_s_section_offers_nothing() {
        let now = Instant::ZERO + Duration::from_secs(10);
        let section = Section {
            complete: 1,
            ..holding(image(9, 1))
        };
        let offered = |sleepy| {
            let mut r = holder_of_2();
            let (mut hb, at) = neighbour(&r, 7, 5, 5_000);
            if sleepy {
                hb.role = HeartbeatRole::Sleepy;
            }
            hear(&mut r, (hb, at), section, now).map(|i| i.version)
        };
        assert_eq!(offered(true), None, "a sleepy sender offers nothing");
        assert_eq!(
            offered(false),
            Some(9),
            "a relay that holds the proof offers"
        );
    }

    /// A relay that shares no format with this node offers its image as
    /// any: the section is read in every format (spec "Updates over the
    /// mesh"; roadmap D295).
    #[test]
    fn a_relay_that_shares_no_format_offers_as_any() {
        let now = Instant::ZERO + Duration::from_secs(10);
        let section = Section {
            complete: 1,
            ..holding(image(9, 1))
        };
        for byte in [0x02, 0x03, 0x01, 0x00] {
            let mut r = holder_of_2();
            let (mut hb, at) = neighbour(&r, 7, 5, 5_000);
            hb.formats = crate::wire::Formats(byte);
            let offered = hear(&mut r, (hb, at), section, now).map(|i| i.version);
            assert_eq!(offered, Some(9), "{byte:#x}");
        }
    }

    /// A gatherer that shares no format with this node is streamed to as
    /// any: what updates over the mesh count is every entry not expired
    /// (spec "Neighbour table", Live; roadmap D295).
    #[test]
    fn a_gatherer_that_shares_no_format_is_streamed_to() {
        let now = Instant::ZERO + Duration::from_secs(10);
        for byte in [0x02, 0x03] {
            let mut r = holder_of_2();
            let (mut hb, at) = neighbour(&r, 7, 5, 5_000);
            hb.formats = crate::wire::Formats(byte);
            let gathering = Section {
                runs: 1,
                image: Some(image(2, 0)),
                complete: 1,
                have: 0,
            };
            hear(&mut r, (hb, at), gathering, now);
            let shares = r.neighbours.get(hb.id).unwrap().shares();
            assert_eq!(shares, byte == 0x02, "{byte:#x}: the setup");
            let lacking = r.spread.needs(&view!(r), now)[5].count;
            assert_eq!(lacking, 1, "{byte:#x}");
        }
    }

    /// A relay at home on channel 3 that holds version 2 whole, with the
    /// boot listen short.
    fn holder_of_2() -> crate::Node {
        let config = Config {
            numbers: Numbers {
                boot_listen: Duration::from_secs(1),
                ..Numbers::DEFAULT
            },
            switches: Switches {
                home_override: Channel::new(3),
                ..Switches::DEFAULT
            },
            ..Config::default()
        };
        let mut r = crate::Node::new(config, 1);
        r.holds_image(image(2, 0), Instant::ZERO + Duration::from_secs(2));
        r
    }

    /// An image of version `version` signed by key `key`.
    fn image(version: u32, key: u8) -> Image {
        Image {
            version,
            blocks: 4,
            last: 7,
            key,
        }
    }

    /// A relay `n` at home on `home`, `lat` north of `r`.
    fn neighbour(r: &crate::Node, n: u64, home: u8, lat: i32) -> (Heartbeat, Position) {
        let me = r.config.node.position;
        let at = Position {
            lat: me.lat + lat,
            ..me
        };
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(home).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: NodeId::from_u64(n),
            short: at.short(),
            section: None,
        };
        (hb, at)
    }

    /// `r` hears `n`'s heartbeat with `section` at `t`, and its driver
    /// takes every image offered: the image offered, if one.
    fn hear(
        r: &mut crate::Node,
        (hb, at): (Heartbeat, Position),
        section: Section,
        t: Instant,
    ) -> Option<Image> {
        let plane = r.plane;
        r.neighbours.heard(&hb, at, -80, &plane, t, r.hearer());
        r.section_heard(hb.id, hb.sleepy(), section, t);
        let offered = r.spread.offered();
        if let Some(i) = offered {
            r.spread.policy(i, true, t);
        }
        offered
    }

    /// A holder's section of `image`.
    fn holding(image: Image) -> Section {
        Section {
            runs: 1,
            image: Some(image),
            complete: image.blocks,
            have: 0,
        }
    }

    /// The seek `r` begins at `t`, if one.
    fn step(r: &mut crate::Node, t: Instant) -> Option<Image> {
        let mut sought = None;
        r.seek_step(t, &mut |a| {
            if let Action::Seek(i) = a {
                sought = Some(i);
            }
        });
        sought
    }

    /// `r` hears piece `index` of `block` of `version`: whether it went to
    /// the driver.
    fn piece(r: &mut crate::Node, version: u32, block: u8, index: u8, t: Instant) -> bool {
        let v = view!(r);
        let bytes = [0; PIECE_BYTES];
        let piece = Update {
            version,
            block,
            index,
            bytes: &bytes,
        };
        let mut stored = false;
        r.spread.update_heard(&v, piece, t, &mut |a| {
            stored |= matches!(a, Action::StorePiece(_));
        });
        stored
    }

    fn own_lease(r: &crate::Node) -> Duration {
        lease(&r.config, r.id, false)
    }

    /// The images that count take turns, newest first, those of one
    /// version by key; each seek lasts the node's own lease; after the
    /// oldest, a lease with no seek, and then the newest again (spec
    /// "Updates over the mesh").
    #[test]
    fn seeks_take_turns_newest_first_with_a_lease_without() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let lease = own_lease(&r);
        let holders = [
            (neighbour(&r, 7, 5, 5_000), image(4, 1)),
            (neighbour(&r, 8, 6, 5_000), image(5, 1)),
            (neighbour(&r, 9, 7, 5_000), image(5, 2)),
        ];
        let tell = |r: &mut crate::Node, t| {
            for (n, i) in holders {
                hear(r, n, holding(i), t);
            }
        };
        tell(&mut r, t0);
        assert!(
            r.spread.seek_at().is_some_and(|t| t <= t0),
            "an image counts"
        );
        assert_eq!(step(&mut r, t0), Some(image(5, 2)));
        assert_eq!(r.spread.seek_at(), Some(t0 + lease));
        let mut t = t0;
        for next in [image(5, 1), image(4, 1)] {
            tell(&mut r, t + lease - Duration::from_secs(1));
            assert_eq!(step(&mut r, t + lease - Duration::from_secs(1)), None);
            t += lease;
            assert_eq!(step(&mut r, t), Some(next));
            assert_eq!(r.seeking(), Some(next));
        }
        // After the oldest: none for a lease, its section the image held.
        t += lease;
        tell(&mut r, t);
        assert_eq!(step(&mut r, t), None);
        assert_eq!(r.seeking(), None);
        assert_eq!(r.spread.seek_at(), Some(t + lease));
        let named = r.heartbeat_section(t, Channel::new(9).unwrap());
        assert_eq!(named.and_then(|s| s.image), Some(image(2, 0)));
        tell(&mut r, t + lease);
        assert_eq!(
            step(&mut r, t + lease),
            Some(image(5, 2)),
            "the newest again"
        );
    }

    /// No seek begins while a gather was fed within [`fed_within`]: by
    /// its proof, then by every piece it takes (spec "Updates over the
    /// mesh").
    #[test]
    fn no_seek_begins_while_a_gather_is_fed() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let fed = fed_within(&r.config);
        r.gather(image(3, 0), below(1), t0);
        let holder = neighbour(&r, 7, 5, 5_000);
        hear(&mut r, holder, holding(image(5, 0)), t0);
        assert_eq!(step(&mut r, t0), None);
        assert_eq!(r.spread.seek_at(), Some(t0 + fed), "fed by its proof");
        let t1 = t0 + Duration::from_secs(600);
        assert!(piece(&mut r, 3, 1, 9, t1), "a piece of the gather");
        assert!(!piece(&mut r, 3, 1, 9, t1), "once");
        hear(&mut r, holder, holding(image(5, 0)), t0 + fed);
        assert_eq!(step(&mut r, t0 + fed), None);
        assert_eq!(r.spread.seek_at(), Some(t1 + fed), "fed by the piece");
        hear(&mut r, holder, holding(image(5, 0)), t1 + fed);
        assert_eq!(step(&mut r, t1 + fed), Some(image(5, 0)));
        assert_eq!(r.gathering(), Some((image(3, 0), 1)), "beside it");
        // A gather that starves beside a seek is named on no heartbeat
        // while the seek lasts.
        let named = r.heartbeat_section(t1 + fed, Channel::new(9).unwrap());
        assert_eq!(
            named.map(|s| (s.image, s.complete)),
            Some((Some(image(5, 0)), 0))
        );
    }

    /// The driver's answer to the table of `image`: the actions the core
    /// takes.
    fn proof(r: &mut crate::Node, image: Image, ok: bool, t: Instant) -> std::vec::Vec<Action> {
        let mut out = std::vec::Vec::new();
        r.proof(image, ok, t, &mut |a| out.push(a));
        out
    }

    /// The blocks before `n`, a bit each, as the store tells them.
    fn below(n: u8) -> u64 {
        (1 << n) - 1
    }

    /// The actions `r` takes at `t` as its seek ends or begins.
    fn steps(r: &mut crate::Node, t: Instant) -> std::vec::Vec<Action> {
        let mut out = std::vec::Vec::new();
        r.seek_step(t, &mut |a| out.push(a));
        out
    }

    /// A gather the store tells of after the core's ask of it was set
    /// aside, as another seek began, is what the store gathers: the core
    /// takes it in place of its own, so that the two gather one image.
    #[test]
    fn a_gather_answered_after_its_ask_was_set_aside_is_taken() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        r.gather(image(3, 0), below(1), t0);
        assert_eq!(r.gathering(), Some((image(3, 0), 1)));
        r.gather(image(5, 0), below(1), t0);
        assert_eq!(r.gathering(), Some((image(5, 0), 1)));
    }

    /// A gather the store drops, as a phone's image takes its slot, ends;
    /// its version is not given up, so the image counts and is sought
    /// again. A `Dropped` of another image changes nothing (spec "Updates
    /// over the mesh").
    #[test]
    fn a_dropped_gather_ends_and_its_image_is_sought_again() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let fed = fed_within(&r.config);
        let holder = neighbour(&r, 7, 5, 5_000);
        hear(&mut r, holder, holding(image(5, 0)), t0);
        r.gather(image(5, 0), below(1), t0);
        assert_eq!(r.gathering(), Some((image(5, 0), 1)));
        r.dropped(image(6, 0), t0);
        r.dropped(image(5, 1), t0);
        assert_eq!(r.gathering(), Some((image(5, 0), 1)), "stale");
        r.dropped(image(5, 0), t0);
        assert_eq!(r.gathering(), None);
        assert_eq!(r.image(), Some(image(2, 0)), "what it runs is held");
        let t1 = t0 + Duration::from_secs(1);
        hear(&mut r, holder, holding(image(5, 0)), t1);
        assert_eq!(step(&mut r, t1), Some(image(5, 0)), "sought again");
        // A gather does not hold seeks off once dropped.
        assert!(t1 < t0 + fed);
    }

    /// A table that proves has the core ask the store to gather its image,
    /// and the gather begins, in place of the older one, when the store
    /// answers; a table that fails ends its seek, and the seek waits at its
    /// lease for one being checked (spec "Updates over the mesh").
    #[test]
    fn a_proof_replaces_an_older_gather() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let fed = fed_within(&r.config);
        let lease = own_lease(&r);
        r.gather(image(3, 0), below(1), t0);
        assert_eq!(r.gathering(), Some((image(3, 0), 1)), "kept at boot");
        let holder = neighbour(&r, 7, 5, 5_000);
        let t1 = t0 + fed;
        hear(&mut r, holder, holding(image(5, 0)), t1);
        assert_eq!(step(&mut r, t1), Some(image(5, 0)));
        // Block 0 of the image sought, one piece: handed, then checked.
        assert!(!piece(&mut r, 5, 1, 0, t1), "no other block of it");
        assert!(piece(&mut r, 3, 1, 0, t1), "the gather's go on");
        assert!(piece(&mut r, 5, 0, 4, t1));
        assert_eq!(r.spread.seek_at(), None, "a table being checked");
        assert!(!piece(&mut r, 5, 0, 5, t1), "none while it is checked");
        // A table that fails ends the seek: no piece of it is taken, and
        // the image is sought again once the gather fed meanwhile starves
        // and a lease after the round's oldest.
        assert_eq!(proof(&mut r, image(5, 0), false, t1), []);
        assert_eq!(r.seeking(), None, "the seek ended");
        assert!(!piece(&mut r, 5, 0, 4, t1), "not taken again");
        assert_eq!(step(&mut r, t1), None, "the gather was fed");
        let t1 = t1 + fed;
        assert_eq!(r.spread.seek_at(), Some(t1));
        hear(&mut r, holder, holding(image(5, 0)), t1);
        assert_eq!(step(&mut r, t1), None, "a lease's rest after the oldest");
        let t1 = t1 + lease;
        hear(&mut r, holder, holding(image(5, 0)), t1);
        assert_eq!(step(&mut r, t1), Some(image(5, 0)));
        assert!(piece(&mut r, 5, 0, 4, t1), "from none");
        // At its lease the seek waits for the table being checked.
        hear(&mut r, holder, holding(image(5, 0)), t1 + lease);
        assert_eq!(step(&mut r, t1 + lease), None);
        assert_eq!(r.seeking(), Some(image(5, 0)));
        assert_eq!(
            proof(&mut r, image(5, 0), true, t1 + lease),
            [Action::Gather(image(5, 0))]
        );
        assert_eq!(proof(&mut r, image(5, 0), true, t1 + lease), [], "once");
        // The store has not answered: the old gather goes on.
        assert_eq!(r.gathering(), Some((image(3, 0), 1)));
        r.gather(image(5, 0), below(1), t1 + lease);
        assert_eq!(r.gathering(), Some((image(5, 0), 1)));
        assert_eq!(r.seeking(), None);
        let named = r.heartbeat_section(t1 + lease, Channel::new(9).unwrap());
        assert_eq!(
            named.map(|s| (s.image, s.complete)),
            Some((Some(image(5, 0)), 1))
        );
        // Fed by its proof: no seek of anything for a while.
        assert_eq!(r.spread.seek_at(), Some(t1 + lease));
        assert_eq!(step(&mut r, t1 + lease), None);
    }

    /// A store that resumed a gather it kept tells every block it holds,
    /// past a block it lacks too: the core takes no piece of those, and
    /// once the gap is filled it holds every block (spec "Updates over the
    /// mesh").
    #[test]
    fn a_resumed_gather_holds_the_blocks_past_its_gap() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let six = Image {
            blocks: 6,
            ..image(3, 0)
        };
        r.gather(six, 0b11_0111, t0);
        assert_eq!(r.gathering(), Some((six, 3)));
        assert!(!piece(&mut r, 3, 4, 1, t0), "a block the store holds");
        assert!(!piece(&mut r, 3, 5, 1, t0), "a block the store holds");
        assert!(piece(&mut r, 3, 3, 1, t0), "the gap");
        r.spread.block_done(six, 3, true);
        assert_eq!(r.gathering(), Some((six, 6)));
    }

    /// A store that cannot take an image now does not answer: the node
    /// seeks on, its table proven, takes no other block's piece and no
    /// more of the table, its section telling all of the table so that no
    /// holder streams to it, and the seek ends at its lease; its next seek
    /// of the image asks the store again, and seeks nothing (spec "Updates
    /// over the mesh").
    #[test]
    fn a_gather_not_answered_leaves_the_seek_to_its_lease() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let lease = own_lease(&r);
        let holder = neighbour(&r, 7, 5, 5_000);
        hear(&mut r, holder, holding(image(5, 0)), t0);
        assert_eq!(step(&mut r, t0), Some(image(5, 0)));
        assert!(piece(&mut r, 5, 0, 4, t0));
        assert_eq!(
            proof(&mut r, image(5, 0), true, t0),
            [Action::Gather(image(5, 0))]
        );
        assert_eq!(r.seeking(), Some(image(5, 0)));
        assert_eq!(r.gathering(), None);
        assert!(!piece(&mut r, 5, 0, 5, t0), "the table is proven");
        assert!(!piece(&mut r, 5, 1, 5, t0), "no gather");
        let told = r.heartbeat_section(t0, Channel::new(9).unwrap());
        assert_eq!(
            told.map(|s| (s.image, s.complete, s.have)),
            Some((Some(image(5, 0)), 0, 1))
        );
        assert_eq!(r.spread.seek_at(), Some(t0 + lease));
        hear(&mut r, holder, holding(image(5, 0)), t0 + lease);
        assert_eq!(steps(&mut r, t0 + lease), [], "the lease without");
        assert_eq!(r.seeking(), None);
        let t1 = t0 + lease + lease;
        hear(&mut r, holder, holding(image(5, 0)), t1);
        assert_eq!(steps(&mut r, t1), [Action::Gather(image(5, 0))]);
        assert_eq!(r.seeking(), Some(image(5, 0)));
        r.gather(image(5, 0), below(1), t1);
        assert_eq!(r.gathering(), Some((image(5, 0), 1)));
    }

    /// A proof or a block that names another image than the one it is
    /// about changes nothing: a proof of an image no longer sought, a
    /// block of an image not gathered. A gather told is the store's, asked
    /// or not (spec "Updates over the mesh").
    #[test]
    fn a_stale_answer_changes_nothing() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let five = neighbour(&r, 7, 5, 5_000);
        let four = neighbour(&r, 8, 6, 5_000);
        hear(&mut r, five, holding(image(5, 0)), t0);
        hear(&mut r, four, holding(image(4, 0)), t0);
        assert_eq!(step(&mut r, t0), Some(image(5, 0)));
        assert!(piece(&mut r, 5, 0, 4, t0), "its table being checked");
        // Its policy gives it up before the driver answers: the seek ends
        // at once, and the next begins.
        r.rejected(5, t0);
        assert_eq!(r.seeking(), None);
        assert_eq!(step(&mut r, t0), Some(image(4, 0)));
        assert_eq!(proof(&mut r, image(5, 0), true, t0), [], "stale");
        assert_eq!(proof(&mut r, image(5, 0), false, t0), [], "stale");
        assert_eq!(proof(&mut r, image(4, 0), true, t0), [], "none handed");
        assert_eq!(r.gathering(), None);
        assert_eq!(r.seeking(), Some(image(4, 0)));
        assert!(piece(&mut r, 4, 0, 9, t0), "its own pieces are its own");
        assert_eq!(proof(&mut r, image(9, 0), true, t0), [], "never sought");
        assert_eq!(r.seeking(), Some(image(4, 0)));
        assert_eq!(
            proof(&mut r, image(4, 0), true, t0),
            [Action::Gather(image(4, 0))]
        );
        // A gather told is what the store gathers now, asked or not: one
        // told while another is asked is taken, and ends the seek of an
        // older image; the one asked, told after, takes its place.
        r.gather(image(6, 0), below(3), t0);
        assert_eq!(r.gathering(), Some((image(6, 0), 3)));
        assert_eq!(r.seeking(), None);
        r.gather(image(4, 0), below(1), t0);
        assert_eq!(r.gathering(), Some((image(4, 0), 1)));
        // A block of another image.
        r.spread.block_done(image(5, 0), 1, true);
        assert_eq!(r.gathering(), Some((image(4, 0), 1)));
        r.spread.block_done(image(4, 0), 1, true);
        assert_eq!(r.gathering(), Some((image(4, 0), 2)));
    }

    /// A seek ends early only by the node's own state: it came to hold it
    /// or a newer one, or the store told of a newer gather. A section that
    /// names nothing, perhaps forged in the holder's name, does not end it;
    /// its lease does. A gather the store tells of, unasked, is taken only
    /// if it is newer than what the node runs and holds (spec "Updates over
    /// the mesh").
    #[test]
    fn a_seek_ends_early_only_by_the_node_s_own_state() {
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let seeking = |r: &mut crate::Node| {
            let holder = neighbour(r, 7, 5, 5_000);
            hear(r, holder, holding(image(5, 0)), t0);
            assert_eq!(step(r, t0), Some(image(5, 0)));
            holder
        };
        // It comes to hold it.
        let mut r = holder_of_2();
        seeking(&mut r);
        r.holds_image(image(5, 0), t0);
        assert_eq!(r.seeking(), None);
        assert_eq!(step(&mut r, t0), None);
        let named = r.heartbeat_section(t0, Channel::new(9).unwrap());
        assert_eq!(named.and_then(|s| s.image), Some(image(5, 0)));
        // The store tells of a gather of a newer one it kept.
        let mut r = holder_of_2();
        seeking(&mut r);
        r.gather(image(6, 0), below(2), t0);
        assert_eq!(r.seeking(), None);
        assert_eq!(r.gathering(), Some((image(6, 0), 2)));
        // Its one holder's section names nothing: the seek goes on to its
        // lease, and then ends.
        let mut r = holder_of_2();
        let holder = seeking(&mut r);
        let gone = Section {
            image: None,
            complete: 0,
            ..holding(image(5, 0))
        };
        hear(&mut r, holder, gone, t0);
        assert_eq!(r.seeking(), Some(image(5, 0)));
        let ends = t0 + own_lease(&r);
        assert_eq!(steps(&mut r, ends), []);
        assert_eq!(r.seeking(), None);
        // A gather the store tells of that is no newer is not taken.
        let mut r = holder_of_2();
        r.gather(image(2, 0), below(1), t0);
        r.gather(image(1, 0), below(1), t0);
        assert_eq!(r.gathering(), None);
    }

    /// The pieces of block 0 handed for an image stay handed across its
    /// seeks, and are forgotten once another image is sought (spec
    /// "Updates over the mesh").
    #[test]
    fn a_tables_pieces_are_kept_until_another_image_is_sought() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let lease = own_lease(&r);
        let big = Image {
            blocks: 48,
            ..image(5, 0)
        };
        let five = neighbour(&r, 7, 5, 5_000);
        hear(&mut r, five, holding(big), t0);
        assert_eq!(step(&mut r, t0), Some(big));
        assert!(piece(&mut r, 5, 0, 10, t0));
        assert!(piece(&mut r, 5, 0, 11, t0));
        let have = |r: &crate::Node, t| {
            r.heartbeat_section(t, Channel::new(9).unwrap())
                .map(|s| s.have)
        };
        assert_eq!(have(&r, t0), Some(2));
        // Alone, it is sought again after the lease without a seek.
        let t1 = t0 + lease + lease;
        hear(&mut r, five, holding(big), t0 + lease);
        assert_eq!(step(&mut r, t0 + lease), None);
        assert!(!piece(&mut r, 5, 0, 12, t0 + lease), "not while it rests");
        hear(&mut r, five, holding(big), t1);
        assert_eq!(step(&mut r, t1), Some(big));
        assert!(!piece(&mut r, 5, 0, 10, t1), "kept");
        assert_eq!(have(&r, t1), Some(2));
        // Another image sought: the pieces are forgotten.
        let four = neighbour(&r, 8, 6, 5_000);
        let older = Image {
            blocks: 48,
            ..image(4, 0)
        };
        hear(&mut r, four, holding(older), t1);
        hear(&mut r, five, holding(big), t1 + lease);
        assert_eq!(step(&mut r, t1 + lease), Some(older));
        assert_eq!(step(&mut r, t1 + lease + lease), None, "the rest");
        let t2 = t1 + lease + lease + lease;
        hear(&mut r, four, holding(older), t2);
        hear(&mut r, five, holding(big), t2);
        assert_eq!(step(&mut r, t2), Some(big));
        assert!(piece(&mut r, 5, 0, 10, t2), "handed again");
    }

    /// While it seeks, every heartbeat carries the seek's section, `complete`
    /// 0 and the table's pieces it has; but an anchor's on its home
    /// channel, whose sleepy nodes there lack a block it holds, names what
    /// it streams them (spec "Updates over the mesh").
    #[test]
    fn sections_while_seeking() {
        use crate::position::Position;
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let home = r.home;
        for c in Channel::all() {
            r.section_sent(t0, c);
        }
        let other = Channel::new(9).unwrap();
        assert_eq!(r.heartbeat_section(t0, other), None, "a rotation told");
        let holder = neighbour(&r, 7, 5, 5_000);
        hear(&mut r, holder, holding(image(5, 0)), t0);
        assert_eq!(step(&mut r, t0), Some(image(5, 0)));
        let seek = Section {
            runs: 2,
            image: Some(image(5, 0)),
            complete: 0,
            have: 0,
        };
        for c in Channel::all() {
            assert_eq!(r.heartbeat_section(t0, c), Some(seek), "{c:?}");
            r.section_sent(t0, c);
            assert_eq!(r.heartbeat_section(t0, c), Some(seek), "{c:?}, again");
        }
        // A sleepy node of its own, at home on its channel, lacks a block.
        let me = r.config.node.position;
        let (mut hb, _) = neighbour(&r, 11, home.index(), 0);
        hb.role = HeartbeatRole::Sleepy;
        let lacking = Section {
            complete: 1,
            ..holding(image(2, 0))
        };
        let plane = r.plane;
        r.neighbours
            .heard(&hb, Position { ..me }, -80, &plane, t0, r.hearer());
        r.neighbours.section_heard(hb.id, lacking, t0);
        let named = |c| r.heartbeat_section(t0, c).and_then(|s| s.image);
        assert_eq!(named(home), Some(image(2, 0)), "what it streams");
        assert_eq!(named(other), Some(image(5, 0)), "elsewhere its seek");
    }

    /// A relay elsewhere does not stand back for a better holder from a
    /// node that seeks: block 0 is three pieces at most, and the seek ends
    /// before its section could show no progress for a lease (spec
    /// "Updates over the mesh").
    #[test]
    fn no_holder_stands_back_for_a_seek() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let gatherer = neighbour(&r, 7, 5, 5_000);
        let better = neighbour(&r, 9, 7, 5_200);
        let told = |complete| Section {
            complete,
            have: 0,
            ..holding(image(2, 0))
        };
        hear(&mut r, better, told(4), t0);
        let served = |r: &crate::Node| {
            let v = view!(r);
            let (j, _) = v.neighbours.by_id(gatherer.0.id).unwrap();
            r.spread.served(&v, Some(Channel::new(5).unwrap()), t0) & 1 << j != 0
        };
        hear(&mut r, gatherer, told(1), t0);
        assert!(!served(&r), "it stands back for a gatherer");
        hear(&mut r, gatherer, told(0), t0);
        assert!(served(&r), "not for a seek");
    }

    /// A forged section naming an image nobody holds costs a node one
    /// lease of seeking in each round and no store: no piece of its other
    /// blocks goes to the driver, nothing begins the store, and between its
    /// seeks the node names the release it holds (spec "Updates over the
    /// mesh", "What the protocol omits").
    #[test]
    fn a_forged_offer_costs_no_store() {
        let mut r = holder_of_2();
        let t0 = Instant::ZERO + Duration::from_secs(100);
        let lease = own_lease(&r);
        let forged = Image {
            version: 0x7fff_ffff,
            ..image(0, 1)
        };
        let forger = neighbour(&r, 7, 5, 5_000);
        let claim = Section {
            complete: 1,
            ..holding(forged)
        };
        assert_eq!(hear(&mut r, forger, claim, t0), Some(forged));
        let mut t = t0;
        for _ in 0..4 {
            assert_eq!(hear(&mut r, forger, claim, t), None, "asked once");
            assert_eq!(step(&mut r, t), Some(forged));
            for b in 1..forged.blocks {
                assert!(!piece(&mut r, forged.version, b, 3, t), "no store");
            }
            assert!(r.gathering().is_none());
            t += lease;
            assert_eq!(step(&mut r, t), None, "the seek ends");
            let named = r.heartbeat_section(t, r.home);
            assert_eq!(named.and_then(|s| s.image), Some(image(2, 0)));
            t += lease;
        }
    }

    /// A seeker, `complete` 0, is sent block 0 alone: what it lacks of
    /// it, and nothing once it tells every piece of it (spec "Updates over
    /// the mesh").
    #[test]
    fn a_holder_sends_a_seeker_its_table_alone() {
        use crate::position::Position;
        use crate::wire::Heartbeat;
        let config = Config {
            numbers: Numbers {
                boot_listen: Duration::from_secs(1),
                ..Numbers::DEFAULT
            },
            switches: Switches {
                home_override: Channel::new(3),
                ..Switches::DEFAULT
            },
            ..Config::default()
        };
        let mut r = crate::Node::new(config, 1);
        let now = Instant::ZERO + Duration::from_secs(100);
        let image = Image {
            version: 2,
            blocks: 39,
            last: 7,
            key: 0,
        };
        r.holds_image(image, now);
        let me = r.config.node.position;
        let at = Position {
            lat: me.lat + 5_000,
            ..me
        };
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(5).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: crate::ids::NodeId::from_u64(at.short().0 as u64),
            short: at.short(),
            section: None,
        };
        let plane = r.plane;
        r.neighbours.heard(&hb, at, -80, &plane, now, r.hearer());
        let five = Channel::new(5).unwrap();
        let seeking = |have: u8| Section {
            runs: 1,
            image: Some(image),
            complete: 0,
            have,
        };
        r.neighbours.section_heard(hb.id, seeking(1), now);
        let need = r.spread.needs(&view!(r), now)[5];
        assert_eq!((need.count, need.from), (1, 0));
        assert_eq!(r.spread.stream_block(&view!(r), five, now), Some(0));
        let v = view!(r);
        let served = r.spread.served(&v, Some(five), now);
        for b in 1..image.blocks {
            assert_eq!(r.spread.deficit(&v, five, b, served, now), 0, "block {b}");
        }
        r.neighbours
            .section_heard(hb.id, seeking(image.pieces(0)), now);
        assert_eq!(
            r.spread.needs(&view!(r), now)[5].count,
            0,
            "the whole table"
        );
        assert_eq!(r.spread.stream_block(&view!(r), five, now), None);
    }

    /// A helper streams to a gatherer only within the lease since its last
    /// section; plain heartbeats do not renew it.
    #[test]
    fn a_helper_streams_to_a_gatherer_on_a_lease() {
        use crate::position::Position;
        use crate::wire::Heartbeat;
        let config = Config {
            numbers: Numbers {
                boot_listen: Duration::from_secs(1),
                ..Numbers::DEFAULT
            },
            switches: Switches {
                home_override: Channel::new(3),
                ..Switches::DEFAULT
            },
            ..Config::default()
        };
        let mut r = crate::Node::new(config, 1);
        let now = Instant::ZERO + Duration::from_secs(2);
        let image = Image {
            version: 2,
            blocks: 3,
            last: 7,
            key: 0,
        };
        r.holds_image(image, now);
        let me = r.config.node.position;
        let at = Position {
            lat: me.lat + 5_000,
            ..me
        };
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: Channel::new(5).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id: crate::ids::NodeId::from_u64(at.short().0 as u64),
            short: at.short(),
            section: None,
        };
        let section = Section {
            runs: 1,
            image: Some(image),
            complete: 1,
            have: 0,
        };
        let plane = r.plane;
        let beat = |r: &mut crate::Node, t: Instant| {
            r.neighbours.heard(&hb, at, -80, &plane, t, r.hearer());
        };
        beat(&mut r, now);
        r.neighbours.section_heard(hb.id, section, now);
        let lacking = |r: &crate::Node, t: Instant| r.spread.needs(&view!(r), t)[5].count;
        let lease = crate::node::heartbeat_interval(hb.id, &r.config)
            .mul(2 * u64::from(crate::radio::CHANNELS))
            + crate::node::heartbeat_lag(&r.config);
        let told = now;
        let mut t = now;
        while t < told + lease {
            beat(&mut r, t);
            t += Duration::from_secs(60);
        }
        let before = told + lease - Duration::from_secs(1);
        beat(&mut r, before);
        assert_eq!(lacking(&r, before), 1, "within the lease");
        let after = told + lease + Duration::from_secs(1);
        beat(&mut r, after);
        assert_eq!(lacking(&r, after), 0, "past the lease");
        r.neighbours.section_heard(hb.id, section, after);
        assert_eq!(lacking(&r, after), 1, "a section renews it");
    }

    /// A holder that stands back for a better one streams to a gatherer
    /// on another channel once the gatherer's section has told the same
    /// for its lease, and stands back again once it tells more
    /// (spec "Updates over the mesh").
    #[test]
    fn a_holder_stands_back_only_while_the_gatherer_progresses() {
        use crate::position::Position;
        use crate::wire::Heartbeat;
        let config = Config {
            numbers: Numbers {
                boot_listen: Duration::from_secs(1),
                ..Numbers::DEFAULT
            },
            switches: Switches {
                home_override: Channel::new(3),
                ..Switches::DEFAULT
            },
            ..Config::default()
        };
        let mut r = crate::Node::new(config, 1);
        let t0 = Instant::ZERO + Duration::from_secs(2);
        let image = Image {
            version: 2,
            blocks: 5,
            last: 7,
            key: 0,
        };
        // It holds three blocks; the better holder all five, nearer the
        // gatherer, on another channel.
        r.gather(image, below(3), t0);
        let me = r.config.node.position;
        let node = |lat: i32, home: u8, n: u64| {
            let at = Position {
                lat: me.lat + lat,
                ..me
            };
            let hb = Heartbeat {
                sent: 0,
                role: HeartbeatRole::Relay,
                carried: false,
                home: Channel::new(home).unwrap(),
                formats: crate::wire::Formats::OURS,
                map_point: false,
                ping: false,
                timing: None,
                id: NodeId::from_u64(n),
                short: at.short(),
                section: None,
            };
            (hb, at)
        };
        let gatherer = node(5_000, 5, 7);
        let better = node(5_200, 7, 9);
        let told = |complete, have| Section {
            runs: 1,
            image: Some(image),
            complete,
            have,
        };
        let plane = r.plane;
        let hear = |r: &mut crate::Node, (hb, at): (Heartbeat, Position), s: Section, t| {
            r.neighbours.heard(&hb, at, -80, &plane, t, r.hearer());
            r.neighbours.section_heard(hb.id, s, t);
        };
        let served = |r: &crate::Node, t: Instant| {
            let v = view!(r);
            let (j, _) = v.neighbours.by_id(gatherer.0.id).unwrap();
            r.spread.served(&v, Some(Channel::new(5).unwrap()), t) & 1 << j != 0
        };
        hear(&mut r, gatherer, told(1, 0), t0);
        let lease = {
            let v = view!(r);
            Spread::lease_of(&v, r.neighbours.get(gatherer.0.id).unwrap())
        };
        hear(&mut r, better, told(5, 0), t0);
        assert!(!served(&r, t0), "it stands back");
        // The gatherer tells the same each minute: no progress.
        let step = Duration::from_secs(60);
        let mut t = t0;
        while t + step <= t0 + lease {
            t += step;
            hear(&mut r, gatherer, told(1, 0), t);
            hear(&mut r, better, told(5, 0), t);
            assert!(!served(&r, t), "within the lease");
        }
        let stalled = t0 + lease + Duration::from_secs(1);
        hear(&mut r, better, told(5, 0), stalled);
        assert!(served(&r, stalled), "the gatherer shows no progress");
        // Its pieces show: it stands back again.
        hear(&mut r, gatherer, told(1, 3), stalled);
        assert!(!served(&r, stalled), "progress");
    }

    /// Whether this node streams to `n`, worked out alone, as
    /// [`Spread::served`] works it out for the whole table at once for the
    /// gatherers.
    fn streams_to_alone(
        s: &Spread,
        v: &View<'_>,
        n: &Neighbour,
        image: Image,
        now: Instant,
    ) -> bool {
        if n.sleepy() {
            return Some(n.position) == v.position;
        }
        if n.home == v.home {
            return true;
        }
        let Some(u) = v.neighbours.section(n) else {
            return false;
        };
        if u.complete == 0 || Spread::stalled(v, n, now) {
            return true;
        }
        let mine = s
            .section(v.config.node.version, false)
            .map_or(0, |s| s.complete);
        let far = n.local.distance2(Point::default());
        !v.neighbours.unexpired(now).any(|(_, m)| {
            let k = Spread::complete_of(v, m, image);
            !m.sleepy()
                && m.home != n.home
                && k > u.complete
                && (k > mine || k == mine && m.id.0 < v.id.0)
                && (!v.knows || m.local.distance2(n.local) <= far)
        })
    }

    /// The neighbours served, worked out for the table at once, are those
    /// each worked out alone would give, over random tables: full and
    /// sparse, near and far, at home and not, holding more or less.
    #[test]
    fn served_is_each_neighbour_alone() {
        use crate::wire::Heartbeat;
        let mut rng = Rng::new(7);
        let (mut yes, mut no) = (0, 0);
        for round in 0..300 {
            let config = Config {
                numbers: Numbers {
                    boot_listen: Duration::from_secs(1),
                    ..Numbers::DEFAULT
                },
                switches: Switches {
                    home_override: Channel::new(3),
                    ..Switches::DEFAULT
                },
                ..Config::default()
            };
            let mut r = crate::Node::new(config, round);
            let now = Instant::ZERO + Duration::from_secs(2);
            let blocks = rng.range(3, 12) as u8;
            let image = Image {
                version: 2,
                blocks,
                last: 7,
                key: 0,
            };
            match rng.range(0, 1) {
                0 => r.holds_image(image, now),
                _ => r.gather(image, below(rng.range(2, u64::from(blocks) - 1) as u8), now),
            }
            let me = r.config.node.position;
            let plane = r.plane;
            for i in 0..rng.range(1, NEIGHBOURS as u64) {
                let sleepy = rng.range(0, 3) == 0;
                let at = match sleepy && rng.range(0, 1) == 0 {
                    true => me,
                    false => Position {
                        lat: me.lat + rng.range(0, 20_000) as i32 - 10_000,
                        lon: me.lon + rng.range(0, 20_000) as i32 - 10_000,
                    },
                };
                let hb = Heartbeat {
                    sent: 0,
                    role: if sleepy {
                        HeartbeatRole::Sleepy
                    } else {
                        HeartbeatRole::Relay
                    },
                    carried: false,
                    home: Channel::new(rng.range(0, 5) as u8).unwrap(),
                    formats: crate::wire::Formats::OURS,
                    map_point: false,
                    ping: false,
                    timing: (!sleepy).then_some(0),
                    id: NodeId::from_u64(rng.range(1, 1 << 40) << 8 | i),
                    short: at.short(),
                    section: None,
                };
                r.neighbours.heard(&hb, at, -80, &plane, now, r.hearer());
                let version = match rng.range(0, 3) {
                    0 => continue,
                    1 => 3,
                    _ => 2,
                };
                let section = Section {
                    runs: 1,
                    image: Some(Image { version, ..image }),
                    complete: rng.range(0, u64::from(blocks)) as u8,
                    have: 0,
                };
                r.neighbours.section_heard(hb.id, section, now);
            }
            let v = view!(r);
            let served = r.spread.served(&v, None, now);
            let on: [u64; CHANNELS as usize] =
                core::array::from_fn(|c| r.spread.served(&v, Channel::new(c as u8), now));
            for (j, n) in v.neighbours.unexpired(now) {
                let alone = Spread::gatherer(&v, n, image, now).is_some()
                    && streams_to_alone(&r.spread, &v, n, image, now);
                assert_eq!(served & 1 << j != 0, alone, "round {round}, slot {j}");
                for (c, on) in on.iter().enumerate() {
                    let here = alone && usize::from(n.home.index()) == c;
                    assert_eq!(
                        on & 1 << j != 0,
                        here,
                        "round {round}, slot {j}, channel {c}"
                    );
                }
                if n.home != v.home && !n.sleepy() && v.neighbours.section(n).is_some() {
                    *if alone { &mut yes } else { &mut no } += 1;
                }
            }
        }
        // Both ways of the rule elsewhere were met, many times.
        assert!(yes > 1000 && no > 1000, "{yes} served, {no} not");
    }
}
