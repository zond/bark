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

use crate::rng::{stream_seed, Purpose, Stream};
use crate::sim::{secs, Ev, Sim};
use bark_node::battery::BatteryLevels;
use bark_node::carry::{decode, put_back, slots, Back, SLOT_LEN};
use bark_node::install::{Install, Links, Seen};
use bark_node::tables::{self, Header, Writing};
use bark_proto::node::NodeFacts;
use bark_proto::update::Image;
use bark_proto::{
    Config, Core, Duration, Event, HeldAt, Instant, MsgId, Node, Reboot, UpdateStore,
};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write;

/// The most from the close to the reset, with no phone or mailbox to
/// wait for, 498.5 ms: the radio's wait (spec "Updates over the mesh",
/// the install).
pub const RADIO_WAIT: Duration = Duration::from_micros(498_500);

/// The swap's time off the air, 59.0 s: the loader's figures for an image
/// that fills the slot (`bark_image::boot::time`), as the simulator does
/// not model the image's length.
pub const SWAP_US: u64 = bark_image::boot::time::swap_us(bark_image::layout::ACTIVE.len);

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
    bucket: Vec<Duration>,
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

    fn new(n: usize) -> InstallModel {
        InstallModel {
            phase: vec![Phase::Running; n],
            image: vec![None; n],
            due: vec![false; n],
            carry: vec![VecDeque::new(); n],
            tables: vec![Vec::new(); n],
            bucket: vec![Duration::ZERO; n],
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
    // No phones, and taken at the reset.
    let mut out = writing.header(0, [0; tables::PHONES_LEN]).encode().to_vec();
    out.extend(body);
    (out, counts)
}

/// Give `core`, new after the swap, the tables `written` kept, as the
/// firmware does at its boot at `now`, which takes the time away at its
/// longest (`bark_image::boot::time`) where the swap took [`SWAP_US`]:
/// the neighbour entries and records it took back, and how long before
/// `now` it takes them to have been taken.
fn take_back(core: &mut Node, written: &[u8], now: Instant) -> ([usize; 2], Option<Duration>) {
    let Some(h) = written
        .get(..tables::HEADER_LEN)
        .and_then(|b| Header::decode(b.try_into().ok()?))
    else {
        return ([0; 2], None);
    };
    let read = |at: usize, out: &mut [u8]| match written.get(at..at + out.len()) {
        Some(b) => {
            out.copy_from_slice(b);
            true
        }
        None => false,
    };
    use bark_image::boot::time::{reset_to_clock_max_us, to_reset_max_us};
    // The mark is left at the reset, which `written_us` times.
    let ago = Duration::from_micros(
        to_reset_max_us(Some(h.written_us), h.written_us)
            + reset_to_clock_max_us(Some(bark_image::layout::ACTIVE.len)),
    );
    if tables::whole(&h, read) != Some(true) {
        return ([0; 2], Some(ago));
    }
    let back = tables::give_back(core, &h, read, ago, now);
    (back.map(usize::from), Some(ago))
}

impl Sim {
    /// Draw which nodes install and when (`scenario::Installs`); with an
    /// update, nodes also install as they gather it.
    pub(crate) fn install_setup(&mut self, sc: &crate::Scenario) -> Result<(), String> {
        let n = self.node_count();
        if sc.update.is_none() && sc.install.is_none() {
            return Ok(());
        }
        self.install = Some(InstallModel::new(n));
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
        let want = plan.step.expect("staged");
        // The core takes the ask at once: nothing is left asked.
        if m.policy[i].ask(want, now_step).is_some() {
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
        m.bucket[i] = core.bucket(local);
        for s in &slots {
            if let Some(h) = decode(s) {
                m.kept.insert(h.msg_id(), KeptAt::of(h.at));
            }
        }
        m.carry[i].extend(slots);
        m.phase[i] = Phase::Swapping;
        self.power_off(node, "rebooting into the staged image");
        self.push(self.now + Duration::from_micros(SWAP_US), Ev::Swapped(node));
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
        let written = core::mem::take(&mut m.tables[i]);
        let (back, ago) = take_back(r, &written, local);
        m.rows[row].tables[2..].copy_from_slice(&back);
        let tags_kept = ago.is_some();
        // Unknown, the time away is taken as the delivery TTL: a queued
        // message is then stale, never fresher than it is.
        let ago = ago.unwrap_or(r.config().numbers.delivery_ttl);
        let mut lost = Vec::new();
        for s in core::mem::take(&mut m.carry[i]) {
            match put_back(r, &s, ago, local) {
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
            self.message_dropped(node, id, bark_proto::DropReason::SendQueueFull);
        }
        self.power_on(node);
        // What it put back in its inbox, its application reads now.
        while let Some((msg_id, _)) = self.relays[i].inbox() {
            self.app_event(node, bark_proto::AppEvent::Message { msg_id });
        }
        if let Some(im) = image {
            self.deliver(node, Event::UpdateStore(UpdateStore::Holds(im)));
        }
        self.set_presence(node);
        self.offer(node);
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
            "  kept across a reboot: {} messages; offered again {} times, given back {}; delivered {}, dropped {}, in flight {}, unaccounted {}",
            m.kept.len(),
            m.offered_again[0],
            m.offered_again[1],
            fates[0],
            fates[1],
            fates[2],
            fates[3],
        );
        for (what, at) in [
            ("own", KeptAt::Own),
            ("forwards", KeptAt::Forward),
            ("in the delivery queue", KeptAt::Delivery),
            ("returns to a sleepy parent", KeptAt::Return),
            ("in the inbox", KeptAt::Inbox),
        ] {
            let [d, x, f, u] = self.kept_fates_of(|k| k == at);
            if d + x + f + u > 0 {
                let mut why = std::collections::BTreeMap::new();
                for f in self.kept_messages(|k| k == at) {
                    if let crate::texts::Fate::Dropped { reason, .. } = f {
                        *why.entry(format!("{reason:?}")).or_insert(0u64) += 1;
                    }
                }
                let _ = writeln!(
                    out,
                    "    {what}: delivered {d}, dropped {x} {why:?}, in flight {f}, unaccounted {u}"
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

    /// The application's own message kept across a reboot and given back
    /// to go again is counted as given back; one given back for no way is
    /// its sender's to count.
    #[test]
    fn a_kept_message_given_back_to_go_again_is_counted() {
        let sc = Scenario::new("kept", 1, 60.0).point("A", RoleSpec::Relay, 0.0, 0.0);
        let mut sim = Sim::new(&sc).unwrap();
        sim.install = Some(InstallModel::new(1));
        sim.kept_given_back(false);
        sim.kept_given_back(true);
        assert_eq!(sim.install.as_ref().unwrap().offered_again, [0, 1]);
    }

    /// A node that spent part of its bucket before the reboot comes back
    /// with that level, filled for no time, as the firmware's RAM keeps it.
    #[test]
    fn the_bucket_is_kept_across_the_reboot() {
        let sc = Scenario::new("bucket", 1, 60.0).point("A", RoleSpec::Relay, 0.0, 0.0);
        let mut sim = Sim::new(&sc).unwrap();
        sim.install = Some(InstallModel::new(1));
        // Switched on, as at its first event.
        sim.nodes[0].alive = true;
        sim.stage(0, None);
        let local = sim.clocks[0].local(sim.now);
        let spent = Duration::from_micros(bark_proto::tables::budget::DEPTH.as_micros() / 3);
        sim.relays[0].set_bucket(spent, local);
        sim.install_reboot(0);
        sim.swapped(0);
        let local = sim.clocks[0].local(sim.now);
        assert_eq!(sim.relays[0].bucket(local), spent);
    }
}
