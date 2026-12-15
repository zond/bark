//! The reboot into an image gathered over the mesh, as the firmware's
//! driver does it (spec "Updates over the mesh"; `bark-fw/src/node.rs`,
//! `carry.rs`): a staged node tells its core how near the reboot is as
//! `bark_node::install` says, and once its core has closed keeps what the
//! core holds and its tables in the firmware's flash formats
//! (`bark_node::carry`, `tables`), goes off the air for the swap, and
//! boots a new core that takes them back.
//!
//! The image becomes whole from the update's pieces (`update.rs`, with
//! `[update]`) or at a time drawn per node (`scenario::Installs`). The
//! simulator has no phone links and its mailboxes write at once, so the
//! node never waits on links or writing: it closes as it is staged.

use crate::rng::{stream_seed, uniform_at, Purpose, Stream};
use crate::scenario::AwayForm;
use crate::sim::{secs, Ev, Sim};
use bark_node::battery::BatteryLevels;
use bark_node::carry::{decode, put_back, slots, Back, SLOT_LEN};
use bark_node::install::{Install, Links, Seen};
use bark_node::tables::{self, Header, Writing};
use bark_proto::node::NodeFacts;
use bark_proto::radio::{time_on_air, LBT_TIME, TX_RETURN, TX_START};
use bark_proto::sniff::LONG_PREAMBLE_SYMBOLS;
use bark_proto::tables::budget::ACK_AIRTIME;
use bark_proto::tables::ACK_TIMEOUT;
use bark_proto::update::Image;
use bark_proto::{
    Away, Config, Core, Duration, Event, HeldAt, Instant, KeptSlot, MsgId, Node, Reboot,
    UpdateStore, MAX_FRAME,
};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write;

/// A retune of the radio to another channel, 0.39 ms (spec "Busy
/// estimate").
const RETUNE_US: u64 = 390;

/// A frame's turns: from the core's send to its first symbol on the air,
/// and from its end to listening again.
const TURNS_US: u64 = TX_START.as_micros() + TX_RETURN.as_micros();

/// The most from the close to the reset, with no phone or mailbox to
/// wait for, 498.4 ms: the radio's wait (spec "Updates over the mesh",
/// the install). An attempt whose channel check has begun: the retune,
/// the check, the longest frame with the long preamble and its turns, the
/// retune home and the ACK timeout; then an ACK owed, its turns and two
/// retunes.
pub const RADIO_WAIT: Duration = Duration::from_micros(
    RETUNE_US
        + LBT_TIME.as_micros()
        + time_on_air(MAX_FRAME as u8, LONG_PREAMBLE_SYMBOLS).as_micros()
        + TURNS_US
        + RETUNE_US
        + ACK_TIMEOUT.as_micros()
        + ACK_AIRTIME.as_micros()
        + TURNS_US
        + 2 * RETUNE_US,
);

/// The length of the image an install swaps: one that fills the slot, the
/// longest swap, as the simulator does not carry an image's length to its
/// install.
pub const IMAGE_LEN: u32 = bark_image::layout::ACTIVE.len;

/// The swap's time off the air, 59.0 s: the loader's figures for an
/// image of [`IMAGE_LEN`] (`bark_image::boot::time`).
pub const SWAP_US: u64 = bark_image::boot::time::swap_us(IMAGE_LEN);

/// The longest from one edge of the clock chip's seconds to the next,
/// 1 002.14 ms (`bark_fw_logic::clock_chip::SECOND_MOST_US`): the boot's
/// search finds the first edge within it and takes the one after
/// (`docs/node.md`, "The board's clock chip").
pub const SECOND_MOST_US: u64 = 1_002_140;

/// The most from the boot to the clock chip's reading, which comes before
/// the core's first event: a try's whole, 2 018.82 ms
/// (`bark_fw_logic::clock_chip::TRY_US`). The model leaves out the
/// rare second try after an edge refused or a try lost. Both figures are
/// the firmware's, which a test here pins; the firmware's crate is not a
/// dependency: it would bring the firmware's workspace and the crates it
/// vendors under `cargo fmt --all`.
pub const READING_WAIT_US: u64 = 2_018_820;

/// Where a kept message was, for the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeptAt {
    Own,
    Forward,
    /// In the delivery queue, for a sleepy node or a leaving neighbour.
    Delivery,
    /// In the delivery queue, returning to a sleepy parent.
    Return,
    Inbox,
}

impl KeptAt {
    fn of(at: HeldAt) -> KeptAt {
        match at {
            HeldAt::Own { .. } => KeptAt::Own,
            HeldAt::Forward { .. } => KeptAt::Forward,
            HeldAt::Delivery { .. } | HeldAt::Waiting { .. } => KeptAt::Delivery,
            HeldAt::Return { .. } => KeptAt::Return,
            HeldAt::Inbox { .. } => KeptAt::Inbox,
        }
    }
}

/// Where a node's install stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// It runs; no image is staged.
    Running,
    /// An image is staged: it is about to reboot, and reboots once its
    /// core has closed.
    Staged,
    /// Off the air for the swap.
    Swapping,
}

/// One node's reboot into its image.
#[derive(Clone, Debug)]
pub struct InstallRow {
    pub node: u32,
    /// It was not sleepy when its image became whole.
    pub relay: bool,
    /// When its image became whole and was staged.
    pub staged: Instant,
    /// When its core was last asked to close.
    pub closing_from: Option<Instant>,
    /// When it went off the air for the swap.
    pub rebooted: Option<Instant>,
    /// Messages its core held then, kept across the reboot.
    pub kept: usize,
    /// Of them, those for its sleepy nodes and its own application.
    pub kept_delivering: usize,
    /// When it was back.
    pub back: Option<Instant>,
    /// Its neighbour entries and its message records kept across the
    /// reboot, and of them those its new core took back.
    pub tables: [usize; 4],
}

/// The installs of a run.
pub(crate) struct InstallModel {
    phase: Vec<Phase>,
    /// The image staged, for an update gathered from its pieces; `None`
    /// for an image whose pieces are not simulated.
    image: Vec<Option<Image>>,
    /// A check of the moment is queued.
    due: Vec<bool>,
    /// The messages kept across the reboot, until the node is back, in
    /// the slots the firmware writes.
    carry: Vec<VecDeque<[u8; SLOT_LEN]>>,
    /// The tables kept across the reboot, as the firmware writes them.
    tables: Vec<Vec<u8>>,
    /// The duty bucket's level at the reboot, which the firmware keeps in
    /// RAM across it (spec "Duty cycle cap").
    bucket: Vec<i64>,
    /// When the node took what it keeps, on its clock, and its next slot
    /// then, as the tables' header keeps them.
    taken: Vec<(Instant, Option<KeptSlot>)>,
    /// A relay's schedule of slots as its core held it at the taking: its
    /// pending slot, unstepped, on the node's clock, and that slot's
    /// channel.
    schedule: Vec<Option<(Instant, u8)>>,
    /// How the time away is learnt, and the measurement's error.
    away: (AwayForm, Duration),
    /// First slots kept across a reboot, those before the schedule held
    /// at the taking, those later on it than twice the slots' allowance,
    /// and those off its channel.
    pub(crate) first_slots: [u64; 4],
    /// The latest of those on the schedule, µs.
    pub(crate) latest_slot_us: i64,
    /// Per node, its row in `rows` while it installs.
    row: Vec<Option<usize>>,
    /// Per node, the loop's state for its install.
    policy: Vec<Install<Instant>>,
    pub(crate) rows: Vec<InstallRow>,
    /// Every message kept across a reboot, by its ID, and where it was
    /// the last time it was kept.
    pub(crate) kept: HashMap<MsgId, KeptAt>,
    /// Kept messages offered again, and given back.
    pub(crate) offered_again: [u64; 2],
}

impl InstallModel {
    /// Whether `node` has an image staged, or is in its swap: its store
    /// takes no gather then.
    pub(crate) fn staged(&self, node: u32) -> bool {
        self.phase[node as usize] != Phase::Running
    }

    fn new(n: usize, away: (AwayForm, Duration)) -> InstallModel {
        InstallModel {
            taken: vec![(Instant::ZERO, None); n],
            schedule: vec![None; n],
            away,
            first_slots: [0; 4],
            latest_slot_us: 0,
            phase: vec![Phase::Running; n],
            image: vec![None; n],
            due: vec![false; n],
            carry: vec![VecDeque::new(); n],
            tables: vec![Vec::new(); n],
            bucket: vec![0; n],
            row: vec![None; n],
            policy: vec![Install::new(); n],
            rows: Vec::new(),
            kept: HashMap::new(),
            offered_again: [0; 2],
        }
    }

    /// Whether the node is off the air for its swap.
    pub(crate) fn swapping(&self, node: u32) -> bool {
        self.phase[node as usize] == Phase::Swapping
    }

    /// The messages kept across reboots by nodes not yet back.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = MsgId> + '_ {
        self.carry
            .iter()
            .flatten()
            .filter_map(|s| decode(s).map(|m| m.msg_id()))
    }
}

/// The tables `core` keeps across a reboot at `now`, as the firmware
/// writes them (`bark-fw/src/tables.rs`), and how many neighbour entries
/// and records they hold.
fn written_tables(core: &Node, now: Instant) -> (Vec<u8>, [usize; 2]) {
    let mut writing = Writing::new();
    let mut body = Vec::new();
    for k in core.remembered(now) {
        body.extend_from_slice(writing.entry(&k));
    }
    let counts = writing.counts().map(usize::from);
    // No phones, and taken at the reset; the clock chip's reading is the
    // simulator's own (`InstallModel::taken`).
    let header = writing.header(
        0,
        [0; tables::PHONES_LEN],
        core.kept_slot(now),
        [0; tables::CLOCK_LEN],
    );
    let mut out = header.encode().to_vec();
    out.extend(body);
    (out, counts)
}

/// The firmware's bound on the time away with no reading, at its boot,
/// as `bark_fw_logic::kept::away_us` gives it after its own soft reset
/// with its mark left and an image of [`IMAGE_LEN`] swapped.
fn bounded(written: &[u8]) -> Option<Away> {
    let h = written
        .get(..tables::HEADER_LEN)
        .and_then(|b| Header::decode(b.try_into().ok()?))?;
    use bark_image::boot::time::{reset_to_clock_max_us, to_reset_max_us};
    // The mark is left at the reset, which `written_us` times; the reset
    // is a soft one, which bounds the time.
    let longer =
        to_reset_max_us(Some(h.written_us), h.written_us) + reset_to_clock_max_us(Some(IMAGE_LEN));
    Some(Away {
        shorter: Duration::ZERO,
        longer: Some(Duration::from_micros(longer)),
    })
}

/// Give `core`, new after the swap and told the time away, the tables
/// `written` kept, as the firmware does at `now`: the neighbour entries
/// and records it took back.
fn take_back(core: &mut Node, written: &[u8], now: Instant) -> [usize; 2] {
    let Some(h) = written
        .get(..tables::HEADER_LEN)
        .and_then(|b| Header::decode(b.try_into().ok()?))
    else {
        return [0; 2];
    };
    let read = |at: usize, out: &mut [u8]| match written.get(at..at + out.len()) {
        Some(b) => {
            out.copy_from_slice(b);
            true
        }
        None => false,
    };
    if tables::whole(&h, read) != Some(true) {
        return [0; 2];
    }
    tables::give_back(core, &h, read, now).map(usize::from)
}

impl Sim {
    /// Draw which nodes install and when (`scenario::Installs`); with an
    /// update, nodes also install as they gather it.
    pub(crate) fn install_setup(&mut self, sc: &crate::Scenario) -> Result<(), String> {
        let n = self.node_count();
        if sc.update.is_none() && sc.install.is_none() {
            return Ok(());
        }
        let p = sc.install.clone().unwrap_or_default();
        if !(0.0..=1_000.0).contains(&p.error_ms) {
            return Err("install: error_ms must be within 0 to 1 000".into());
        }
        let error = Duration::from_micros((p.error_ms * 1e3) as u64);
        self.install = Some(InstallModel::new(n, (p.away, error)));
        let Some(p) = &sc.install else {
            return Ok(());
        };
        if p.over_s < 0.0 || !(0.0..=1.0).contains(&p.share) {
            return Err("install: over_s must be at least 0 and share within 0 to 1".into());
        }
        let from = p.from_s.unwrap_or_else(|| sc.settled_s());
        for i in 0..n as u32 {
            let mut r = Stream::new(sc.seed, Purpose::Install, i as u64);
            if r.chance(p.share) {
                let at = from + r.uniform() * p.over_s;
                self.push(Instant::ZERO + secs(at), Ev::Stage(i));
            }
        }
        Ok(())
    }

    /// `node`'s image is whole and staged: `image` names it when its
    /// pieces were simulated. A node off, or with an image staged
    /// already, stages nothing.
    pub(crate) fn stage(&mut self, node: u32, image: Option<Image>) {
        let alive = self.nodes[node as usize].alive;
        let sleepy = self.relays[node as usize].sleepy();
        let Some(m) = self.install.as_mut() else {
            return;
        };
        let i = node as usize;
        if !alive || m.phase[i] != Phase::Running {
            return;
        }
        m.phase[i] = Phase::Staged;
        m.image[i] = image;
        m.policy[i] = Install::new();
        m.row[i] = Some(m.rows.len());
        m.rows.push(InstallRow {
            node,
            relay: !sleepy,
            staged: self.now,
            closing_from: None,
            rebooted: None,
            kept: 0,
            kept_delivering: 0,
            back: None,
            tables: [0; 4],
        });
        self.check_moment(node);
    }

    /// After an event at `node`: if it has an image staged, check the
    /// moment once the event is done, as the firmware does after each
    /// step of its driver.
    pub(crate) fn after_install_event(&mut self, node: u32) {
        let Some(m) = self.install.as_mut() else {
            return;
        };
        let i = node as usize;
        if m.phase[i] == Phase::Staged && !m.due[i] {
            m.due[i] = true;
            self.push(self.now, Ev::Install(node));
        }
    }

    /// Whether a swap may start on `node`'s power; without cells in the
    /// run, a battery is taken to allow it.
    fn swap_allowed(&self, node: u32) -> bool {
        let mv = self.millivolts(node).unwrap_or(u16::MAX);
        BatteryLevels::DESIGN.swap_allowed(self.external[node as usize], mv)
    }

    /// The firmware's step for a staged image (`bark-fw/src/node.rs`): tell
    /// the core how near the reboot is as the policy says, and reboot once
    /// it has closed.
    pub(crate) fn check_moment(&mut self, node: u32) {
        let i = node as usize;
        let Some(m) = self.install.as_mut() else {
            return;
        };
        m.due[i] = false;
        if m.phase[i] != Phase::Staged || !self.nodes[i].alive {
            return;
        }
        let core = &self.relays[i];
        let seen = Seen {
            // No phone or mailbox to wait for.
            links: Links::None,
            writing: false,
            power_allows: self.swap_allowed(node),
            closed: core.closed(),
            asked: false,
        };
        let now_step = core.reboot();
        let m = self.install.as_mut().expect("installs");
        let plan = m.policy[i].plan(Some(0), seen, self.now, |now, t| {
            now.since(t).as_micros() / 1000
        });
        // Asked as the firmware asks, until the core takes it; the ask
        // always finds room in the core's requests here.
        if let Some(want) = m.policy[i].ask(plan.step, now_step) {
            m.policy[i].asked(want, now_step);
            if want == Reboot::Closing {
                let row = m.row[i].expect("staged");
                m.rows[row].closing_from = Some(self.now);
            }
            self.deliver(node, Event::UpdateStore(UpdateStore::Reboot(want)));
        }
        if plan.reboot {
            self.install_reboot(node);
        }
    }

    /// Keep what the core holds and go off the air for the swap.
    fn install_reboot(&mut self, node: u32) {
        let i = node as usize;
        let local = self.clocks[i].local(self.now);
        // Its own message kept before and not yet taken is kept again.
        let own = self.app.nodes[i].reboot();
        let slots: Vec<[u8; SLOT_LEN]> = slots(own, self.relays[i].held(local)).collect();
        let core = &self.relays[i];
        let (written, counts) = written_tables(core, local);
        let delivering = core.delivery_queue().count() + core.inbox_len();
        let m = self.install.as_mut().expect("installs");
        let row = m.row[i].expect("staged");
        let r = &mut m.rows[row];
        r.rebooted = Some(self.now);
        r.kept = slots.len() - usize::from(own.is_some());
        r.kept_delivering = delivering;
        r.tables[..2].copy_from_slice(&counts);
        m.tables[i] = written;
        m.taken[i] = (local, core.kept_slot(local));
        // The first slot after an instant an interval earlier is the one
        // pending at the taking, however late, not stepped past it.
        let interval = bark_proto::node::heartbeat_interval(core.id(), core.config());
        let before = local - interval;
        m.schedule[i] = core
            .kept_slot(before)
            .map(|k| (before + k.after, k.channel.index()));
        m.bucket[i] = core.bucket(local);
        for s in &slots {
            if let Some(h) = decode(s) {
                m.kept.insert(h.msg_id(), KeptAt::of(h.at));
            }
        }
        m.carry[i].extend(slots);
        m.phase[i] = Phase::Swapping;
        // Measured, the clock chip's reading comes a second after its
        // first edge, which comes within a second after the swap, and the
        // core starts after it.
        let wait = match m.away.0 {
            AwayForm::Measured => {
                let u = uniform_at(
                    stream_seed(self.seed, Purpose::Away, 0),
                    node as u64,
                    row as u64,
                );
                (u * SECOND_MOST_US as f64) as u64 + 1_000_000
            }
            _ => 0,
        };
        self.power_off(node, "rebooting into the staged image");
        self.push(
            self.now + Duration::from_micros(SWAP_US + wait),
            Ev::Swapped(node),
        );
    }

    /// The swap is done: the node starts the new image, with what it kept
    /// in flash, puts back the kept messages and offers its application's
    /// own again.
    pub(crate) fn swapped(&mut self, node: u32) {
        let i = node as usize;
        let m = self.install.as_mut().expect("installs");
        let image = m.image[i].take();
        m.phase[i] = Phase::Running;
        let row = m.row[i].take().expect("staged");
        m.rows[row].back = Some(self.now);
        self.booted_at[i] = self.now;
        let st = &mut self.nodes[i];
        st.alive = true;
        // A stream apart from the restarts', as a board's hardware
        // generator gives another after each reset.
        let index = 1 << 63 | (row as u64) << 32 | node as u64;
        let seed = stream_seed(self.seed, Purpose::CoreSeed, index);
        let r = &mut self.relays[i];
        // A reboot of its own into the image begins no burst
        // (spec "Heartbeat").
        let config = Config {
            node: NodeFacts {
                stored: self.stored[i].map(|s| s.core),
                version: image.map_or(r.config().node.version, |im| im.version),
                own_reboot: true,
                ..r.config().node
            },
            ..*r.config()
        };
        *r = Node::new(config, seed);
        self.battery_boots(node);
        let r = &mut self.relays[i];
        let local = self.clocks[i].local(self.now);
        let m = self.install.as_mut().expect("installs");
        r.set_bucket(m.bucket[i], local);
        self.give_back(node);
        self.power_on(node);
        self.first_slot_kept(node);
        self.read_back(node);
        if let Some(im) = image {
            self.deliver(node, Event::UpdateStore(UpdateStore::Holds(im)));
        }
        self.set_presence(node);
    }

    /// Give `node`'s core, new after the swap, the time away, its tables
    /// and the messages it kept.
    fn give_back(&mut self, node: u32) {
        let i = node as usize;
        let local = self.clocks[i].local(self.now);
        let m = self.install.as_mut().expect("installs");
        let r = &mut self.relays[i];
        let (taken, slot) = m.taken[i];
        let away = match m.away.0 {
            AwayForm::Measured => {
                let truly = local.since(taken).as_micros() as i64;
                let e = m.away.1.as_micros() as i64;
                let u = uniform_at(
                    stream_seed(self.seed, Purpose::Away, 1),
                    node as u64,
                    taken.as_micros(),
                );
                let measured = truly + ((2.0 * u - 1.0) * e as f64) as i64;
                Some(Away {
                    shorter: Duration::from_micros((measured - e).max(0) as u64),
                    longer: Some(Duration::from_micros((measured + e) as u64)),
                })
            }
            AwayForm::Bounded => bounded(&m.tables[i]),
            AwayForm::Unknown => None,
        };
        let tags_kept = away.is_some();
        let away = away.unwrap_or(Away {
            shorter: Duration::ZERO,
            longer: None,
        });
        r.rebooted(away, slot.filter(|_| tags_kept), local);
        let written = core::mem::take(&mut m.tables[i]);
        let back = if tags_kept {
            take_back(r, &written, local)
        } else {
            [0; 2]
        };
        let row = m.rows.iter().rposition(|w| w.node == node).expect("a row");
        m.rows[row].tables[2..].copy_from_slice(&back);
        let mut lost = Vec::new();
        for s in core::mem::take(&mut m.carry[i]) {
            match put_back(r, &s, local) {
                Back::Own(_) => self.app.nodes[i].keep(s, tags_kept),
                Back::Core => {}
                Back::NoRoom(id) => lost.push(id),
                Back::Torn => unreachable!("a slot kept is whole"),
            }
        }
        for id in lost {
            // A return to a sleepy parent not put back is lost at the
            // reboot (spec "Return to parent").
            if self.texts.returns_held.remove(&(node, id)) {
                self.metrics.app.returns.rebooted += 1;
            }
            self.lost_at_reboot(node, id);
        }
    }

    /// What `node` put back in its inbox its application reads, and it
    /// offers its own kept messages again.
    fn read_back(&mut self, node: u32) {
        while let Some((msg_id, _)) = self.relays[node as usize].inbox() {
            self.app_event(node, bark_proto::AppEvent::Message { msg_id });
        }
        self.offer(node);
    }

    /// Check a relay's first slot after the boot against the schedule its
    /// core held at the taking, not the slot the tables kept: on it, never
    /// before it, late by no more than the ends' spread allows (spec
    /// "Heartbeat", first slot).
    fn first_slot_kept(&mut self, node: u32) {
        let i = node as usize;
        let local = self.clocks[i].local(self.now);
        let r = &self.relays[i];
        let m = self.install.as_mut().expect("installs");
        let (Some((due, on)), (_, Some(_))) = (m.schedule[i], m.taken[i]) else {
            return;
        };
        let Some(first) = r.kept_slot(local) else {
            return;
        };
        if r.sleepy() {
            return;
        }
        let interval = bark_proto::node::heartbeat_interval(r.id(), r.config()).as_micros() as i64;
        let since = (local + first.after).as_micros() as i64 - due.as_micros() as i64;
        let steps = (since + interval / 2).div_euclid(interval);
        let off = since - steps * interval;
        let channels = i64::from(bark_proto::radio::CHANNELS);
        let on = (i64::from(on) + steps).rem_euclid(channels);
        let late = 2 * bark_proto::SLOTS_ALLOWANCE.as_micros() as i64;
        m.first_slots[0] += 1;
        m.first_slots[1] += u64::from(off < 0);
        m.first_slots[2] += u64::from(off > late);
        m.first_slots[3] += u64::from(on != i64::from(first.channel.index()));
        m.latest_slot_us = m.latest_slot_us.max(off);
    }

    /// A node's own kept message is offered again.
    pub(crate) fn kept_offered(&mut self) {
        if let Some(m) = self.install.as_mut() {
            m.offered_again[0] += 1;
        }
    }

    /// Every node's reboot into its image, in the order they were staged.
    pub fn install_rows(&self) -> &[InstallRow] {
        self.install.as_ref().map_or(&[], |m| &m.rows)
    }

    /// First slots kept across a reboot: all, early on the schedule held
    /// at the taking, late on it past twice the slots' allowance, and off
    /// their channel.
    pub fn first_slots_kept(&self) -> [u64; 4] {
        self.install.as_ref().map_or([0; 4], |m| m.first_slots)
    }

    /// The kept message was given back, and offered again if `again`; if
    /// not, its sender is told as of any other message (`bark_node::app`).
    pub(crate) fn kept_given_back(&mut self, again: bool) {
        if let (true, Some(m)) = (again, self.install.as_mut()) {
            m.offered_again[1] += 1;
        }
    }

    /// The installs' report: per node, the time from its staging, or from
    /// when its power next allowed the swap, to its reboot against the
    /// radio's wait, what it kept, and what became of the messages kept.
    pub fn install_report(&self) -> Option<String> {
        let m = self.install.as_ref()?;
        let mut out = String::new();
        let staged = m.rows.len();
        let rebooted: Vec<&InstallRow> = m.rows.iter().filter(|r| r.rebooted.is_some()).collect();
        let back = m.rows.iter().filter(|r| r.back.is_some()).count();
        let _ = writeln!(
            out,
            "installs: {staged} staged, {} rebooted, {back} back",
            rebooted.len()
        );
        for (what, relay) in [("relays", true), ("sleepy", false)] {
            let mut waits: Vec<f64> = rebooted
                .iter()
                .filter(|r| r.relay == relay)
                .map(|r| r.rebooted.expect("rebooted").since(r.staged).as_micros() as f64 / 1e6)
                .collect();
            let mut closes: Vec<f64> = rebooted
                .iter()
                .filter(|r| r.relay == relay)
                .filter_map(|r| Some(r.rebooted?.since(r.closing_from?).as_micros() as f64 / 1e3))
                .collect();
            closes.sort_by(f64::total_cmp);
            if waits.is_empty() {
                continue;
            }
            waits.sort_by(f64::total_cmp);
            let keeping = rebooted
                .iter()
                .filter(|r| r.relay == relay && r.kept > 0)
                .count();
            let kept: usize = rebooted
                .iter()
                .filter(|r| r.relay == relay)
                .map(|r| r.kept)
                .sum();
            let _ = writeln!(
                out,
                "  {what}: {} rebooted; staging to reboot min {:.1} s, median {:.1} s, max {:.1} s; last close to reboot max {:.1} ms (radio's wait {:.1} ms); {keeping} kept messages, {kept} in all",
                waits.len(),
                waits[0],
                waits[waits.len() / 2],
                waits[waits.len() - 1],
                closes.last().copied().unwrap_or(0.0),
                RADIO_WAIT.as_micros() as f64 / 1e3,
            );
        }
        let _ = writeln!(
            out,
            "  first slots kept across a reboot: {}, early {}, late {}, off their channel {}; the latest {:.1} ms after the schedule",
            m.first_slots[0], m.first_slots[1], m.first_slots[2], m.first_slots[3],
            m.latest_slot_us as f64 / 1e3,
        );
        let sum = |k: usize| m.rows.iter().map(|r| r.tables[k]).sum::<usize>();
        let _ = writeln!(
            out,
            "  tables kept across a reboot: {} neighbour entries, {} taken back; {} records, {} taken back",
            sum(0),
            sum(2),
            sum(1),
            sum(3),
        );
        let fates = self.kept_fates();
        let _ = writeln!(
            out,
            "  kept across a reboot: {} messages; offered again {} times, given back {}; delivered {}, dropped {}, lost at the reboot {}, in flight {}, unaccounted {}",
            m.kept.len(),
            m.offered_again[0],
            m.offered_again[1],
            fates[0],
            fates[1],
            fates[2],
            fates[3],
            fates[4],
        );
        for (what, at) in [
            ("own", KeptAt::Own),
            ("forwards", KeptAt::Forward),
            ("in the delivery queue", KeptAt::Delivery),
            ("returns to a sleepy parent", KeptAt::Return),
            ("in the inbox", KeptAt::Inbox),
        ] {
            let [d, x, r, f, u] = self.kept_fates_of(|k| k == at);
            if d + x + r + f + u > 0 {
                let mut why = std::collections::BTreeMap::new();
                for f in self.kept_messages(|k| k == at) {
                    if let crate::texts::Fate::Dropped { reason, .. } = f {
                        *why.entry(format!("{reason:?}")).or_insert(0u64) += 1;
                    }
                }
                let _ = writeln!(
                    out,
                    "    {what}: delivered {d}, dropped {x} {why:?}, lost at the reboot {r}, in flight {f}, unaccounted {u}"
                );
            }
        }
        let mut why = std::collections::BTreeMap::new();
        for f in self.kept_messages(|_| true) {
            if let crate::texts::Fate::Dropped { reason, .. } = f {
                *why.entry(format!("{reason:?}")).or_insert(0u64) += 1;
            }
        }
        if !why.is_empty() {
            let _ = writeln!(out, "  kept and dropped, by cause: {why:?}");
        }
        Some(out)
    }

    /// The installs as CSV, one row per node that installed.
    pub fn install_csv(&self) -> Option<String> {
        let m = self.install.as_ref()?;
        let s = |t: Option<Instant>| {
            t.map_or(String::new(), |t| {
                format!("{:.3}", t.as_micros() as f64 / 1e6)
            })
        };
        let mut out = String::from("node,relay,staged_s,closing_from_s,rebooted_s,back_s,kept,kept_delivering,neighbours_kept,records_kept,neighbours_back,records_back\n");
        for r in &m.rows {
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{},{},{},{},{},{}",
                r.node,
                u8::from(r.relay),
                s(Some(r.staged)),
                s(r.closing_from),
                s(r.rebooted),
                s(r.back),
                r.kept,
                r.kept_delivering,
                r.tables[0],
                r.tables[1],
                r.tables[2],
                r.tables[3]
            );
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::RoleSpec;
    use crate::Scenario;

    /// The radio's wait is the spec's 498.5 ms, short of no more than the
    /// spec's rounding of its nine parts adds, 0.05 ms each.
    #[test]
    fn the_radio_s_wait_is_the_spec_s() {
        let wait = RADIO_WAIT.as_micros();
        assert!((498_500 - 9 * 50..=498_500).contains(&wait), "{wait}");
    }

    /// The figures of the clock chip's reading are the firmware's own, and
    /// the model's longest within the wait.
    #[test]
    fn the_reading_s_wait_is_the_firmware_s() {
        let source = include_str!("../../bark-fw/logic/src/clock_chip.rs");
        let firmware = |name: &str| -> u64 {
            let prefix = std::format!("pub const {name}: u64 = ");
            let value = source
                .lines()
                .find_map(|l| l.strip_prefix(prefix.as_str()))
                .and_then(|v| v.strip_suffix(';'))
                .expect(name);
            value.replace('_', "").parse().expect(name)
        };
        assert_eq!(firmware("TRY_US"), READING_WAIT_US);
        assert_eq!(firmware("SECOND_MOST_US"), SECOND_MOST_US);
        const { assert!(SECOND_MOST_US + 1_000_000 <= READING_WAIT_US) };
    }

    /// The application's own message kept across a reboot, offered to its
    /// core and given back, is counted as given back and kept to offer
    /// again when it may go again; given back for no way, it is not, and
    /// is left to its sender, the application keeping it no more.
    #[test]
    fn a_kept_message_given_back_to_go_again_is_counted() {
        use bark_proto::{AppEvent, Held, NodeId, Why};
        let held = Held {
            dst_pos: bark_proto::Position::default(),
            dst_id: NodeId([1; NodeId::LEN]),
            payload: b"kept",
            hops: 0,
            wrong: 0,
            at: HeldAt::Own { tag: 0 },
        };
        let slot = bark_node::carry::encode(&held).expect("a slot");
        let given_back = |why| {
            let sc = Scenario::new("kept", 1, 600.0)
                .point("A", RoleSpec::Relay, 0.0, 0.0)
                .point("B", RoleSpec::Relay, 100.0, 0.0)
                .link("A", "B", -80.0);
            let mut sim = Sim::new(&sc).unwrap();
            sim.install = Some(InstallModel::new(2, (AwayForm::Bounded, Duration::ZERO)));
            // Past its first rotation, with a way on, its core takes it.
            sim.run_until(Instant::ZERO + secs(300.0));
            sim.app.nodes[0].keep(slot, false);
            sim.offer(0);
            let e = AppEvent::GivenBack {
                msg_id: held.msg_id(),
                retry_at: Instant::ZERO,
                why,
                tag: 0,
            };
            sim.app_event(0, e);
            let offered = sim.install.as_ref().unwrap().offered_again;
            (offered, sim.app.nodes[0].own())
        };
        assert_eq!(given_back(Why::Busy), ([1, 1], Some(slot)));
        assert_eq!(given_back(Why::NoWay), ([1, 0], None));
    }

    /// The ask of the reboot's step is recorded as made, as the firmware
    /// records it, so that it is not asked again while the core is where
    /// it was.
    #[test]
    fn the_reboot_s_ask_is_recorded_as_made() {
        let sc = Scenario::new("ask", 1, 60.0).point("A", RoleSpec::Relay, 0.0, 0.0);
        let mut sim = Sim::new(&sc).unwrap();
        sim.install = Some(InstallModel::new(1, (AwayForm::Bounded, Duration::ZERO)));
        sim.nodes[0].alive = true;
        let before = sim.relays[0].reboot();
        sim.stage(0, None);
        let taken = sim.relays[0].reboot();
        assert_ne!(taken, before, "the core took the ask");
        let m = sim.install.as_mut().unwrap();
        assert_eq!(m.policy[0].ask(taken, before), None);
    }

    /// A node that spent part of its bucket before the reboot comes back
    /// with that level, filled for none of the swap's time, as the
    /// firmware's RAM keeps it.
    #[test]
    fn the_bucket_is_kept_across_the_reboot() {
        let sc = Scenario::new("bucket", 1, 600.0).point("A", RoleSpec::Relay, 0.0, 0.0);
        let mut sim = Sim::new(&sc).unwrap();
        sim.install = Some(InstallModel::new(1, (AwayForm::Bounded, Duration::ZERO)));
        // Switched on, as at its first event.
        sim.nodes[0].alive = true;
        sim.stage(0, None);
        let local = sim.clocks[0].local(sim.now);
        let spent = bark_proto::tables::budget::DEPTH.as_micros() as i64 / 3;
        sim.relays[0].set_bucket(spent, local);
        sim.install_reboot(0);
        sim.now += Duration::from_micros(SWAP_US);
        sim.swapped(0);
        let local = sim.clocks[0].local(sim.now);
        assert_eq!(sim.relays[0].bucket(local), spent);
    }
}
