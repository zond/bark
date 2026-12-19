//! The heartbeat (spec "Heartbeat"), sent in its kinds ([`Beat`]): a
//! relay's slots, a sleepy node's beats, the burst and the answers, and
//! what a heartbeat heard does to the tables and to a sleepy node's anchor.

use super::anchor::drift;
use super::{Job, Node, Stage, Timer};
use crate::event::{Action, AppEvent, Frame, NoScan, SkipCause, Trace};
use crate::ids::NodeId;
use crate::node::{
    burst_tail, heartbeat_interval, heartbeat_lag, mac, ANSWER_WINDOW, FADE_RETRY, LBT_BACKOFF_MAX,
};
use crate::radio::{time_on_air, Channel, CHANNELS, LBT_TIME, MIN_PREAMBLE_SYMBOLS, TX_START};
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::tables::budget::REPLY_RESERVE;
use crate::tables::heard::beat_period;
use crate::tables::neighbours::{Heard, Neighbour, Neighbours, NEIGHBOURS};
use crate::time::{Duration, Instant};
use crate::wire::{
    Formats, Heartbeat, Packet, HEARTBEAT_LEN, HEARTBEAT_MAX, MAX_TIMING, TIMING_LEN, TIMING_UNIT,
};

/// The heartbeat job's state. What is owed (a move's heartbeats, a
/// change's, a burst, an answer, a beat's reach) is kept apart from the
/// one heartbeat under way, as several are owed at once and each is
/// served in its turn (`Node::heartbeat_candidates`).
pub(super) struct Beacon {
    /// The role's next heartbeat: a relay's slot or a sleepy node's beat.
    next_at: Instant,
    /// Not before this: a listen-before-talk backoff or a budget deferral.
    ready_at: Instant,
    rotation: Channel,
    tell: Tell,
    under_way: UnderWay,
    /// A sleepy node's beats still to come at the heartbeat interval after
    /// a change of anchor.
    quick: u8,
    /// A sleepy node's anchorless neighbours' channels, taken when its
    /// beat came due (spec "Beats").
    reach: Option<Reach>,
    /// A heartbeat owed for a change (`changed`): the home channel then.
    change: Option<Channel>,
    ping: Ping,
    slot: PendingSlot,
    /// A slot of the relay's, its pending one when it last sent a
    /// heartbeat as a relay: the slots it has told, kept while it is
    /// sleepy, as its beats use `next_at` and `rotation`.
    pub(super) told: Option<(Instant, Channel)>,
}

/// The heartbeat under way, from its take until it went or was given up.
#[derive(Clone, Copy)]
enum UnderWay {
    /// None: the beacon takes the next that is due.
    Idle,
    /// Taken, and checking its channel: `busy` checks found it busy so
    /// far, counted afresh after a wait for the bucket or a watch.
    Checking { taken: (Channel, Beat), busy: u8 },
    /// Handed to the radio, as its slot's heartbeat if `slot`
    /// (`Node::heartbeat_plan`).
    Sending {
        taken: (Channel, Beat),
        slot: Option<SlotSent>,
    },
}

impl UnderWay {
    fn taken(&self) -> Option<(Channel, Beat)> {
        match *self {
            UnderWay::Idle => None,
            UnderWay::Checking { taken, .. } | UnderWay::Sending { taken, .. } => Some(taken),
        }
    }
}

/// A slot heartbeat handed to the radio.
#[derive(Clone, Copy, Debug)]
pub(super) struct SlotSent {
    /// It starts less than a unit after its slot, and carries no timing.
    on_time: bool,
}

/// What befell a relay's pending slot heartbeat while due; nothing once
/// the slot passes.
#[derive(Clone, Copy)]
struct PendingSlot {
    /// It found its channel busy and checks again then; meanwhile it is
    /// not under way, so that what else is due may go (spec "Heartbeat",
    /// slots).
    check_at: Option<Instant>,
    /// What last held it back, and until when: the bucket's deferral, or
    /// another heartbeat taken while it was due, ended. A skip found when
    /// it is taken is for it if it held past the deadline, else for the
    /// relay's own other sends.
    held: Option<(Instant, SkipCause)>,
}

impl PendingSlot {
    const NONE: PendingSlot = PendingSlot {
        check_at: None,
        held: None,
    };
}

/// A relay's slots (spec "Heartbeat", slots): the pending one, neither
/// gone nor skipped, and its channel; one on each channel in turn every
/// `interval`, before the pending one as after.
#[derive(Clone, Copy, Debug)]
pub(super) struct Slots {
    pub(super) next: Instant,
    pub(super) channel: Channel,
    pub(super) interval: Duration,
}

impl Slots {
    /// The time from the latest slot on `c` at or before `t` to `t`,
    /// under a rotation; reckoned in signed microseconds, as that slot may
    /// fall before the first, or before the clock's zero.
    fn since_latest(&self, c: Channel, t: Instant) -> Duration {
        let steps = (c.index() + CHANNELS - self.channel.index()) % CHANNELS;
        let interval = self.interval.as_micros() as i64;
        let slot = self.next.as_micros() as i64 + i64::from(steps) * interval;
        let since = (t.as_micros() as i64 - slot).rem_euclid(interval * i64::from(CHANNELS));
        Duration::from_micros(since as u64)
    }

    /// The pending slot, if it is on `c`.
    fn due_on(&self, c: Channel) -> Option<Instant> {
        (c == self.channel).then_some(self.next)
    }
}

/// What the heartbeat under way says of its sender's slots, decided at
/// its clear check (spec "Heartbeat", slots).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub(super) timing: Option<u16>,
    /// The slot it is the slot heartbeat of, if any.
    pub(super) slot: Option<Instant>,
    /// It is another heartbeat that became its slot's.
    pub(super) promoted: bool,
}

impl Plan {
    pub(super) const NONE: Plan = Plan {
        timing: None,
        slot: None,
        promoted: false,
    };
}

/// `d` in whole units of the timing, at most what two bytes hold.
fn units(d: Duration) -> u16 {
    (d.as_micros() / TIMING_UNIT.as_micros()).min(u64::from(MAX_TIMING)) as u16
}

/// A sleepy node's anchorless neighbours' channels, as masks: all of them,
/// and those still to beat on before the beat itself goes.
#[derive(Clone, Copy)]
struct Reach {
    all: u16,
    left: u16,
}

/// The heartbeats a move of the home channel still has to send, one on
/// each channel in turn from the old home (spec "Channel moves").
#[derive(Clone, Copy)]
struct Tell {
    from: Channel,
    /// The channels still to go, as a mask.
    left: u16,
}

impl Tell {
    /// The next channel to tell, in turn from the old home.
    fn next(&self) -> Option<Channel> {
        (0..CHANNELS)
            .map(|k| (self.from.index() + k) % CHANNELS)
            .find(|&i| self.left & (1 << i) != 0)
            .and_then(Channel::new)
    }

    /// The heartbeat on `c` went or was skipped; a skip is not repeated.
    fn done(&mut self, c: Channel) {
        self.left &= !channel_bit(c);
    }
}

/// What the node keeps of pings (spec "Heartbeat"): its own burst, and its
/// answer to another's.
pub(super) struct Ping {
    burst: Burst,
    /// The answer owed to a ping: the asker, the channel it named, and
    /// when. A relay owes one such answer at a time: of the pings it has
    /// heard, the one whose answer is due first.
    answer: Option<(NodeId, Channel, Instant)>,
}

/// A burst's course (spec "Heartbeat").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Burst {
    Idle,
    /// To begin at `from`, once the node has a place, if the bucket then
    /// pays for it.
    Owed {
        from: Instant,
        marks: Marks,
    },
    /// Its heartbeats go one after another, `left` of them still to go.
    Going {
        left: u8,
        marks: Marks,
    },
    /// Its heartbeats went; it runs until its answers are in, at `ends`.
    Running {
        ends: Instant,
    },
}

/// What a burst that is owed or goes carries to its last heartbeat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Marks {
    /// Whether the boot began it: a sleepy node takes no anchor while it
    /// is owed (spec "Relay choice"), nor while it runs.
    boot: bool,
    /// Whether its last heartbeat is the one at the change, as when the
    /// button turns a sleepy node relay (spec "Heartbeat").
    says_change: bool,
}

impl Marks {
    const NONE: Marks = Marks {
        boot: false,
        says_change: false,
    };
}

impl Burst {
    fn marks_mut(&mut self) -> Option<&mut Marks> {
        match self {
            Burst::Owed { marks, .. } | Burst::Going { marks, .. } => Some(marks),
            Burst::Idle | Burst::Running { .. } => None,
        }
    }
}

impl Beacon {
    pub(super) const fn new(rotation: Channel) -> Beacon {
        Beacon {
            next_at: Instant::ZERO,
            ready_at: Instant::ZERO,
            rotation,
            tell: Tell {
                from: rotation,
                left: 0,
            },
            under_way: UnderWay::Idle,
            quick: 0,
            reach: None,
            change: None,
            ping: Ping {
                burst: Burst::Idle,
                answer: None,
            },
            slot: PendingSlot::NONE,
            told: None,
        }
    }

    /// The next beat at `at`, and `quick` beats after it at the
    /// heartbeat interval (`Node::beat_interval`).
    pub(super) fn beat(&mut self, at: Instant, quick: u8) {
        self.next_at = at;
        self.quick = quick;
    }

    pub(super) fn next_at(&mut self, at: Instant) {
        self.next_at = at;
    }

    pub(super) fn beat_by(&mut self, at: Instant) {
        self.next_at = self.next_at.min(at);
    }

    /// The home moved from `old`: a heartbeat on every channel in turn
    /// from `old`, in place of what an earlier move had still to send.
    pub(super) fn moved_from(&mut self, old: Channel) {
        self.tell = Tell {
            from: old,
            left: (1 << CHANNELS) - 1,
        };
    }

    pub(super) fn under_way(&self) -> bool {
        !matches!(self.under_way, UnderWay::Idle)
    }

    /// The heartbeat under way waits for the bucket or a watch: its busy
    /// checks are counted afresh.
    fn checks_afresh(&mut self) {
        if let UnderWay::Checking { busy, .. } = &mut self.under_way {
            *busy = 0;
        }
    }

    /// The node turned sleepy: no more of a move's heartbeats, no slots, and
    /// its anchorless neighbours' channels are taken afresh. An answer
    /// owed is judged when due, as ever.
    pub(super) fn sleepy(&mut self) {
        self.tell.left = 0;
        self.reach = None;
    }

    pub(super) fn no_change(&mut self) {
        self.change = None;
    }
}

/// Which heartbeat the beacon sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Beat {
    /// A relay's slot heartbeat, on the rotation's channel (spec
    /// "Heartbeat").
    Slot,
    /// A sleepy node's beat: on its home with an anchor, else on the
    /// rotation's channel (spec "Beats").
    Sleepy,
    /// One of a burst, with the ping flag (spec "Heartbeat").
    Burst,
    /// One of a move's, on each channel in turn, naming the new home
    /// (spec "Channel moves").
    Tell,
    /// A relay's answer to a ping, on the channel it named
    /// (spec "Heartbeat").
    PingAnswer(NodeId),
    /// A relay's answer to an anchorless node's beat, on that node's
    /// channel with the long preamble (spec "Sleepy nodes alone").
    Answer(NodeId),
    /// A sleepy node's beat, with the long preamble, on a channel its
    /// anchorless neighbours listen on (spec "Beats").
    Reach,
    /// The one after a change of flags or of the map point, on the home
    /// channel (spec "Heartbeat").
    Change,
}

/// How long a heartbeat of `len` bytes heard was on the air, as far as
/// its start is concerned: the long preamble on an anchorless node's but
/// its burst's. A relay's answer to an anchorless node also has the long
/// preamble, but its timing is reckoned from the start it would have had
/// with the ordinary one (spec "Heartbeat", slots).
fn heartbeat_airtime(hb: &Heartbeat, len: usize) -> Duration {
    let preamble = if hb.anchorless() && !hb.ping {
        LONG_PREAMBLE_SYMBOLS
    } else {
        MIN_PREAMBLE_SYMBOLS
    };
    time_on_air(len as u8, preamble)
}

fn channel_bit(c: Channel) -> u16 {
    1 << c.index()
}

/// The airtime of a burst's 13 heartbeats, which the bucket must hold
/// above the reply reserve for one to begin (spec "Heartbeat"): a relay's
/// carry their timing, 15.68 ms each, a sleepy node's none, 14.4 ms.
pub(super) const fn burst_airtime(sleepy: bool) -> Duration {
    let len = match sleepy {
        true => HEARTBEAT_LEN,
        false => HEARTBEAT_LEN + TIMING_LEN,
    };
    time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS).mul(CHANNELS as u64)
}

const _: () = assert!(burst_airtime(true).as_micros() == 187_200);
const _: () = assert!(burst_airtime(false).as_micros() == 203_840);

impl Node {
    /// Whether a burst is owed, goes or runs (spec "Heartbeat").
    #[cfg(test)]
    pub(super) fn bursting(&self) -> bool {
        self.radio.beacon.ping.burst != Burst::Idle
    }

    /// The pending slot heartbeat found its channel busy and checks again
    /// at `at`, as after a busy check. Set here, as a busy check draws the
    /// time of the next at random, and the tests need it at a set instant
    /// beside what else is due.
    #[cfg(test)]
    pub(super) fn slot_checks_again_at(&mut self, at: Instant) {
        let b = &mut self.radio.beacon;
        b.slot.check_at = Some(at);
        b.under_way = UnderWay::Idle;
    }

    /// `beat` on `c` is the heartbeat under way, as once taken. Set here,
    /// as the beacon takes each kind only once its own course leads to it:
    /// a move's at its turn, an answer once a ping is heard and its time
    /// comes.
    #[cfg(test)]
    pub(super) fn heartbeat_under_way(&mut self, c: Channel, beat: Beat) {
        self.radio.beacon.under_way = UnderWay::Checking {
            taken: (c, beat),
            busy: 0,
        };
    }

    /// The heartbeat the beacon takes at `now`, if any is due.
    #[cfg(test)]
    pub(super) fn heartbeat_taken(&mut self, now: Instant) -> Option<Beat> {
        self.take_heartbeat(now, &mut |_| {}).map(|(_, beat)| beat)
    }

    /// Whether a burst's heartbeats go (spec "Heartbeat").
    pub(super) fn burst_goes(&self) -> bool {
        matches!(self.radio.beacon.ping.burst, Burst::Going { .. })
    }

    /// Whether a burst runs: from its first heartbeat until its answers
    /// are in, [`burst_tail`] after its last (spec "Heartbeat").
    pub fn burst_runs(&self, now: Instant) -> bool {
        match self.radio.beacon.ping.burst {
            Burst::Going { .. } => true,
            Burst::Running { ends, .. } => now < ends,
            Burst::Idle | Burst::Owed { .. } => false,
        }
    }

    /// Whether the node may make a choice or a move at `now`: end its
    /// first rotation, choose its anchor, or move its home. Not
    /// while its burst runs, whose answers come to its home channel, which
    /// it keeps meanwhile, nor, a sleepy node, while the burst its boot
    /// began is owed, which comes before its first choice (spec
    /// "Heartbeat", "Relay choice").
    pub(super) fn chooses(&self, now: Instant) -> bool {
        !self.boot_burst_owed() && !self.burst_runs(now)
    }

    /// Whether a sleepy node owes the burst its boot began. It goes at once
    /// ([`Self::boot_burst_sleepy`]), unless the bucket cannot pay for it,
    /// which ends it.
    fn boot_burst_owed(&self) -> bool {
        self.sleepy()
            && matches!(
                self.radio.beacon.ping.burst,
                Burst::Owed { marks, .. } if marks.boot
            )
    }

    /// When work the burst holds back, ready at `at`, may begin: `None`
    /// while its heartbeats go, whose completions wake the core, else once
    /// it has run (spec "Heartbeat").
    pub(super) fn after_burst(&self, at: Instant) -> Option<Instant> {
        match self.radio.beacon.ping.burst {
            Burst::Going { .. } => None,
            Burst::Running { ends, .. } => Some(at.max(ends)),
            Burst::Idle | Burst::Owed { .. } => Some(at),
        }
    }

    /// When a hand-over from the send queue, due at `at`, may begin: as
    /// [`Self::after_burst`], and not once a burst owed is due, whose
    /// heartbeats wake the core and which begins no hand-over either
    /// (spec "Heartbeat").
    ///
    /// The one rule for the queue. The hand-over job is ready when this,
    /// asked of the queue's wake, gives a time; `prepare` looks at the
    /// queue at `now` when this, asked of `now`, gives `now` or earlier.
    /// While an owed burst holds the queue, `prepare` keeps the wake at or
    /// after the burst's start: the two then agree, and the burst's end,
    /// or its being given up, finds the queue due.
    pub(super) fn handover_after_burst(&self, at: Instant) -> Option<Instant> {
        match self.burst_due_at() {
            Some(from) if from <= at => None,
            _ => self.after_burst(at),
        }
    }

    /// When a choice or a move due at `at` may be made ([`Self::chooses`]):
    /// `None` while a sleepy node owes its boot's burst, which is due
    /// already and whose heartbeats wake the core, else as
    /// [`Self::after_burst`].
    pub(super) fn choice_after(&self, at: Instant) -> Option<Instant> {
        match self.boot_burst_owed() {
            true => None,
            false => self.after_burst(at),
        }
    }

    /// When the burst owed is due (spec "Heartbeat"): not before the node
    /// has a position to send, which its heartbeats carry. A relay with no
    /// place owes its boot's burst until it has one
    /// ([`Self::heartbeats_from`]), and that burst holds nothing back
    /// meanwhile.
    pub(super) fn burst_due_at(&self) -> Option<Instant> {
        match self.radio.beacon.ping.burst {
            Burst::Owed { from, .. } if self.sends_position() => Some(from),
            _ => None,
        }
    }

    /// When a sleepy node next sends of its own accord: its beat, or a
    /// burst owed.
    pub(super) fn beat_due_at(&self) -> Instant {
        let b = &self.radio.beacon;
        let owed = self.burst_due_at().unwrap_or(Instant::MAX);
        b.next_at.min(owed).max(b.ready_at)
    }

    /// When the burst has run, while it runs after its last heartbeat.
    pub(super) fn burst_ends(&self) -> Option<Instant> {
        match self.radio.beacon.ping.burst {
            Burst::Running { ends, .. } => Some(ends),
            _ => None,
        }
    }

    /// The boot, by power-on or the reset button, begins a burst, a
    /// relay's at `first`, its first slot, after that slot's heartbeat, which the beacon serves first; a reboot of
    /// the node's own begins none (spec "Heartbeat").
    pub(super) fn boot_burst(&mut self, first: Instant, now: Instant) {
        if self.config.node.own_reboot {
            return;
        }
        self.radio.beacon.ping.burst = Burst::Owed {
            from: first,
            marks: Marks {
                boot: true,
                ..Marks::NONE
            },
        };
        if self.sleepy() {
            self.boot_burst_sleepy(now);
        }
    }

    /// The node turned sleepy while it boots: a sleepy node's boot burst
    /// goes at once, and only if it has a position to send (spec
    /// "Heartbeat").
    pub(super) fn boot_burst_sleepy(&mut self, now: Instant) {
        let placed = self.sends_position();
        let burst = &mut self.radio.beacon.ping.burst;
        if let Burst::Owed { from, .. } = burst {
            match placed {
                true => *from = (*from).min(now),
                false => *burst = Burst::Idle,
            }
        }
    }

    /// The node has its first place and heartbeats from `now`, as at boot:
    /// a relay's first slot, then the boot's burst if it owes one; a sleepy
    /// node's burst if it owes one, else its beat (spec "Position",
    /// "Heartbeat").
    pub(super) fn heartbeats_from(&mut self, now: Instant) {
        let sleepy = self.sleepy();
        let b = &mut self.radio.beacon;
        let owed = match &mut b.ping.burst {
            Burst::Owed { from, .. } => {
                *from = now;
                true
            }
            _ => false,
        };
        if !(sleepy && owed) {
            b.next_at = now;
        }
    }

    /// A burst at once, ending one that runs, if the node has a position
    /// to send, which a heartbeat carries (spec "Heartbeat", "Position").
    /// Whether the bucket pays for it is asked as its first heartbeat goes.
    pub(super) fn begin_burst(&mut self, now: Instant) {
        match self.sends_position() {
            true => {
                self.radio.beacon.ping.burst = Burst::Owed {
                    from: now,
                    marks: Marks::NONE,
                };
            }
            false => self.end_burst(),
        }
    }

    /// The button turned a sleepy node relay: its burst's last heartbeat is
    /// the one at the change, if the burst goes (spec "Heartbeat").
    pub(super) fn burst_says_change(&mut self) {
        if let Some(m) = self.radio.beacon.ping.burst.marks_mut() {
            m.says_change = true;
        }
    }

    /// The burst ends, whatever is left of it; the slots are not its. A
    /// heartbeat of it under way still goes, with the ping flag, but counts
    /// for no burst.
    pub(super) fn end_burst(&mut self) {
        self.radio.beacon.ping.burst = Burst::Idle;
    }

    /// A person waits on who is in reach: a burst at once, unless one
    /// runs, the node has no position to send or it flushes to turn
    /// sleepy; one owed
    /// goes now. Whether the bucket pays for it is asked as its first
    /// heartbeat goes (spec "Heartbeat").
    pub(super) fn burst_at_once(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        if self.due(Timer::BurstEnd, now) {
            self.run(Timer::BurstEnd, now, emit);
        }
        // The turn would choose an anchor and may retune while the
        // burst's answers come to the home channel.
        if self.leaving() {
            return;
        }
        let sends = self.sends_position();
        match self.radio.beacon.ping.burst {
            Burst::Going { .. } | Burst::Running { .. } => {}
            Burst::Owed { ref mut from, .. } if sends => *from = now,
            Burst::Owed { .. } => {}
            Burst::Idle => self.begin_burst(now),
        }
    }

    /// The app asks who is in reach: [`Self::burst_at_once`], but refused,
    /// changing nothing, when no burst would begin as far as is known now,
    /// so that the app can say so; the bucket is asked here too (spec
    /// "Heartbeat", "The neighbour map"). One that passes may still be
    /// given up when its first heartbeat goes, a moment later, if the
    /// bucket has paid for something meanwhile.
    pub(super) fn scan(
        &mut self,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Result<(), NoScan> {
        if self.due(Timer::BurstEnd, now) {
            self.run(Timer::BurstEnd, now, emit);
        }
        if self.leaving() {
            return Err(NoScan::Leaving);
        }
        let runs = matches!(
            self.radio.beacon.ping.burst,
            Burst::Going { .. } | Burst::Running { .. }
        );
        if !runs && !self.sends_position() {
            return Err(NoScan::NoPosition);
        }
        if !runs && !self.burst_paid(now) {
            return Err(NoScan::Airtime);
        }
        self.burst_at_once(now, emit);
        Ok(())
    }

    /// Whether the bucket pays for a burst at `now` and keeps the reply
    /// reserve after its heartbeats (spec "Heartbeat").
    fn burst_paid(&self, now: Instant) -> bool {
        self.radio
            .budget()
            .would_allow_keeping(burst_airtime(self.sleepy()), REPLY_RESERVE, now)
    }

    /// The burst has run (spec "Heartbeat"), and a sleepy node chooses
    /// what it held back meanwhile: one in its first rotation takes the
    /// strongest fixed relay it heard, if any, and with none goes on
    /// listening for the first; one past it keeps or changes its anchor,
    /// and follows it to its home (spec "Relay choice").
    pub(super) fn burst_over(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.radio.beacon.ping.burst = Burst::Idle;
        if !self.sleepy() {
            return;
        }
        let heard = self.neighbours.live(now).any(|(_, n)| n.may_anchor());
        match self.stage {
            Stage::Booting { .. } if heard => self.finish_boot(now, emit),
            Stage::Running => {
                self.reconsider_anchor(now, emit);
            }
            Stage::Booting { .. } | Stage::Off => {}
        }
    }

    /// Whether the node heartbeats in its role now. A sleepy node waits for
    /// an anchor or the end of its first rotation, since every answer to it
    /// would carry the long preamble (spec "Channel at boot"); only its
    /// burst may go before.
    pub(super) fn heartbeats(&self) -> bool {
        // Every heartbeat carries a short position (spec "Position").
        if !self.sends_position() {
            return false;
        }
        match self.stage {
            Stage::Off => false,
            Stage::Booting { .. } => !self.sleepy(),
            Stage::Running => true,
        }
    }

    /// The channel of the burst's heartbeat with `left` to go, itself
    /// among them: each other channel in turn from the one after home,
    /// then home (spec "Heartbeat").
    fn burst_channel(&self, left: u8) -> Channel {
        let ahead = CHANNELS + 1 - left;
        Channel::new((self.home.index() + ahead) % CHANNELS).unwrap_or(self.home)
    }

    /// What the beacon may send, in the order it serves them, each with
    /// the time it is due. A relay's slot goes first, so that it is no
    /// later than its lateness allows, then its burst, then a move's
    /// heartbeats; a sleepy node's beats are timed by nothing, and its
    /// burst goes first, its last on the home channel the beat that is
    /// due. Each heartbeat of a burst is due as soon as the one before has
    /// gone, and the answers and a change wait for them; each of a move's
    /// once the one before has gone and the bucket keeps the reply reserve
    /// after it, and the answers and a change due while it waits for the
    /// bucket go meanwhile (spec "Heartbeat", "Channel moves"). A relay
    /// with no slots, as on its way to sleepy, sends no answer.
    fn heartbeat_candidates(&self) -> [Option<(Instant, Channel, Beat)>; 6] {
        let b = &self.radio.beacon;
        let on = self.heartbeats();
        let timed = self.sleepy() || self.slots().is_some();
        let beat = if self.sleepy() {
            Beat::Sleepy
        } else {
            Beat::Slot
        };
        let at = match beat {
            Beat::Slot => b.slot.check_at.unwrap_or(b.next_at),
            _ => b.next_at,
        };
        let role = on.then_some((at, b.rotation, beat));
        let placed = self.sends_position() && self.stage != Stage::Off;
        let burst = match b.ping.burst {
            Burst::Owed { .. } => self
                .burst_due_at()
                .map(|at| (at, self.burst_channel(CHANNELS))),
            Burst::Going { left, .. } => Some((Instant::ZERO, self.burst_channel(left))),
            Burst::Idle | Burst::Running { .. } => None,
        }
        .filter(|_| placed)
        .map(|(at, c)| (at, c, Beat::Burst));
        let going = matches!(b.ping.burst, Burst::Going { .. });
        let tell = b
            .tell
            .next()
            .filter(|_| timed)
            .map(|c| (self.tell_paid_at(c), c, Beat::Tell));
        let change = b
            .change
            .filter(|_| on && timed && !going)
            .map(|c| (Instant::ZERO, c, Beat::Change));
        let alone = self
            .answer_due()
            .filter(|_| on && timed)
            .map(|(id, c, at)| (at, c, Beat::Answer(id)));
        // Kept whatever the node is: it is judged when due, and a relay
        // that heartbeats keeps it until its slots are known. One with no
        // position to send, which sends no heartbeat, gives it up when due.
        let ping_answer = b
            .ping
            .answer
            .filter(|_| timed || !on)
            .map(|(id, c, at)| (at, c, Beat::PingAnswer(id)));
        // A sleepy node has none of a move's (`Beacon::sleepy`). Another
        // heartbeat due goes between a slot heartbeat's checks; when its
        // next check and a burst's heartbeat are due together, the check
        // goes first, as a burst has no deadline.
        if self.sleepy() {
            [burst, role, tell, change, alone, ping_answer]
        } else if b.slot.check_at.is_some() && burst.is_none() {
            [tell, change, alone, ping_answer, role, burst]
        } else {
            [role, burst, tell, change, alone, ping_answer]
        }
    }

    /// Whether a move's heartbeats are still to go (spec "Channel moves").
    pub(super) fn telling(&self) -> bool {
        self.radio.beacon.tell.next().is_some()
    }

    /// When the bucket keeps the reply reserve after a move's heartbeat on
    /// `c`, which carries its timing, if nothing else is sent meanwhile
    /// (spec "Channel moves"): at once if it does now, else when it will
    /// have filled. One that may become the slot heartbeat may carry the
    /// section.
    fn tell_paid_at(&self, c: Channel) -> Instant {
        let len = match self.may_be_slot(Beat::Tell, c, MIN_PREAMBLE_SYMBOLS) {
            true => HEARTBEAT_MAX,
            false => HEARTBEAT_LEN + TIMING_LEN,
        };
        let airtime = time_on_air(len as u8, MIN_PREAMBLE_SYMBOLS);
        self.radio
            .budget()
            .allowed_at(airtime, REPLY_RESERVE, Instant::ZERO)
            .unwrap_or(Instant::MAX)
    }

    /// When the beacon next has a heartbeat to send, if it has one.
    pub(super) fn heartbeat_ready_at(&self) -> Option<Instant> {
        let b = &self.radio.beacon;
        if b.under_way() {
            return Some(b.ready_at);
        }
        let at = self
            .heartbeat_candidates()
            .into_iter()
            .flatten()
            .map(|(at, _, _)| at)
            .min()?;
        Some(at.max(b.ready_at))
    }

    /// The time to a sleepy node's next beat (spec "Beats").
    pub(super) fn beat_interval(&mut self) -> Duration {
        if self.radio.beacon.quick > 0 {
            self.radio.beacon.quick -= 1;
            return self.rng.duration(
                self.config.numbers.heartbeat_min,
                self.config.numbers.heartbeat_max,
            );
        }
        let period = if self.anchored_sleepy() {
            beat_period(self.config.numbers.delivery_ttl)
        } else {
            self.anchorless_period()
        };
        self.rng.duration(period.div(2), period)
    }

    /// The node turned sleepy or relay, its carried flag or a relay's
    /// position changed: one
    /// heartbeat on its home channel at once, for any number of changes
    /// before it goes (spec "Heartbeat").
    pub(super) fn changed(&mut self) {
        if self.stage == Stage::Running {
            self.radio.beacon.change.get_or_insert(self.home);
        }
    }

    /// How many times a relay answers a beat of an anchorless node: once
    /// a fade for two of its beat periods (spec "Sleepy nodes alone").
    pub(super) fn answers(&self) -> u8 {
        let span = self.anchorless_period().mul(2).as_micros();
        span.div_ceil(FADE_RETRY.as_micros().max(1)) as u8
    }

    /// Whether the node answers: a relay neither carried nor leaving; a
    /// ping from its boot on, an anchorless beat past its first rotation
    /// (spec "Heartbeat", answers). An answer offers the node as a
    /// neighbour to rely on; a carried one moves, and a leaving one is
    /// about to turn sleepy (spec "Packet formats").
    fn may_answer(&self) -> bool {
        !self.sleepy() && !self.motion.carried() && !self.leaving()
    }

    /// The next answer a relay owes a neighbour in anchorless mode: its
    /// ID, the channel it listens on, and when; none in its first
    /// rotation (spec "Heartbeat", answers).
    pub(super) fn answer_due(&self) -> Option<(NodeId, Channel, Instant)> {
        if !self.may_answer() || self.booting() {
            return None;
        }
        self.neighbours.answer_due(FADE_RETRY, self.answers())
    }

    /// Whether the answer to a ping due now goes (spec "Heartbeat",
    /// answers).
    fn answers_ping(&self) -> bool {
        self.heartbeats() && self.may_answer()
    }

    /// The heartbeat `taken`, `beat` on `channel`, without an update's
    /// section or its timing: what it says, its channel and its preamble.
    /// Built when sent, so that one after a move names the new home even if
    /// the move came during its backoff.
    pub(super) fn heartbeat(&self, (channel, beat): (Channel, Beat)) -> (Heartbeat, Channel, u16) {
        let anchored = self.anchored_sleepy();
        let channel = match beat {
            Beat::Sleepy if anchored => self.home,
            _ => channel,
        };
        let hb = Heartbeat {
            role: self.told_role(),
            // Stamped from the frame's channel where it is framed
            // (`mac::frame`).
            sent: 0,
            carried: self.motion.carried(),
            home: self.home,
            formats: crate::wire::Formats::OURS,
            map_point: self.motion.map_point(),
            ping: beat == Beat::Burst,
            timing: None,
            id: self.id,
            // Sent only when there is one (`heartbeats`).
            short: self.short_to_send().unwrap_or_default(),
            section: None,
        };
        let reaches_home = self
            .radio
            .beacon
            .reach
            .is_some_and(|r| r.all & channel_bit(self.home) != 0);
        let preamble = match beat {
            // The asker listens until the answers are in.
            Beat::Burst | Beat::PingAnswer(_) => MIN_PREAMBLE_SYMBOLS,
            // A sleepy node receives duty-cycled.
            Beat::Answer(_) | Beat::Reach => LONG_PREAMBLE_SYMBOLS,
            _ if self.in_anchorless_mode() => LONG_PREAMBLE_SYMBOLS,
            // An anchorless neighbour listens on its home too.
            Beat::Sleepy if anchored && reaches_home => LONG_PREAMBLE_SYMBOLS,
            _ => MIN_PREAMBLE_SYMBOLS,
        };
        (hb, channel, preamble)
    }

    /// A relay's slots, its first set before it sends, so that every
    /// heartbeat can tell them: none for a sleepy node, nor for one that
    /// sends no heartbeat (spec "Heartbeat", slots).
    pub(super) fn slots(&self) -> Option<Slots> {
        let b = &self.radio.beacon;
        let known = !self.sleepy() && self.heartbeats();
        known.then(|| Slots {
            next: b.next_at,
            channel: b.rotation,
            interval: heartbeat_interval(self.id, &self.config),
        })
    }

    /// Whether the heartbeat in progress, on `channel` with `preamble`,
    /// may be the pending slot's: the slot heartbeat itself, or another of
    /// a relay's with the ordinary preamble on that slot's channel (spec
    /// "Heartbeat", slots). A burst's and a long preamble's never are.
    fn may_be_slot(&self, beat: Beat, channel: Channel, preamble: u16) -> bool {
        let other = matches!(beat, Beat::Tell | Beat::Change | Beat::PingAnswer(_))
            && preamble == MIN_PREAMBLE_SYMBOLS;
        (beat == Beat::Slot || other) && self.slots().and_then(|s| s.due_on(channel)).is_some()
    }

    /// What the heartbeat in progress, `beat` on `channel` with
    /// `preamble`, starting at `start`, says of the slots (spec
    /// "Heartbeat", slots). A sleepy node's say nothing. A heartbeat but a
    /// burst's that starts on the pending slot's channel within the
    /// lateness after it is the slot heartbeat, which carries its lateness
    /// unless it is on time; every other, a burst's among them, carries the
    /// time since its channel's latest slot, 0 written out. The slot
    /// heartbeat itself never starts past the lateness
    /// ([`Self::slot_late`]).
    pub(super) fn heartbeat_plan(
        &self,
        beat: Beat,
        channel: Channel,
        preamble: u16,
        start: Instant,
    ) -> Plan {
        let Some(slots) = self.slots() else {
            return Plan::NONE;
        };
        let lag = heartbeat_lag(&self.config);
        let slot = slots
            .due_on(channel)
            .filter(|&s| start >= s && start <= s + lag)
            .filter(|_| self.may_be_slot(beat, channel, preamble));
        match slot {
            Some(s) => {
                let late = start.since(s);
                Plan {
                    timing: (late >= TIMING_UNIT).then(|| units(late)),
                    slot: Some(s),
                    promoted: beat != Beat::Slot,
                }
            }
            None => Plan {
                timing: Some(units(slots.since_latest(channel, start))),
                ..Plan::NONE
            },
        }
    }

    /// The heartbeat `taken` as `plan` makes it, with the update's
    /// section when it carries one: a relay's slot heartbeats, and a
    /// sleepy node's beats but a burst's (spec "Updates over the mesh").
    fn heartbeat_frame(
        &self,
        taken: (Channel, Beat),
        plan: Plan,
        now: Instant,
    ) -> (Heartbeat, Channel, u16) {
        let (mut hb, channel, preamble) = self.heartbeat(taken);
        let carries = plan.slot.is_some()
            || match taken.1 {
                Beat::Burst | Beat::PingAnswer(_) | Beat::Answer(_) => false,
                Beat::Slot => true,
                _ => self.sleepy(),
            };
        hb.section = self.heartbeat_section(now, channel).filter(|_| carries);
        hb.timing = plan.timing;
        (hb, channel, preamble)
    }

    /// Take the heartbeat that is due, if any (`heartbeat_candidates`). A
    /// burst begins only if the bucket keeps the reply reserve after its
    /// heartbeats, else is dropped; an answer to a ping that may not go is given
    /// up.
    fn take_heartbeat(
        &mut self,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Option<(Channel, Beat)> {
        loop {
            let (_, channel, beat) = self
                .heartbeat_candidates()
                .into_iter()
                .flatten()
                .find(|&(at, _, _)| at <= now)?;
            match beat {
                Beat::Burst => {
                    if let Burst::Owed { marks, .. } = self.radio.beacon.ping.burst {
                        if !self.burst_paid(now) {
                            self.end_burst();
                            continue;
                        }
                        self.radio.beacon.ping.burst = Burst::Going {
                            left: CHANNELS,
                            marks,
                        };
                        emit(Action::Trace(Trace::BurstBegins));
                        self.ask_after_burst();
                    }
                }
                Beat::Change => self.radio.beacon.change = None,
                Beat::PingAnswer(_) if !self.answers_ping() => {
                    self.radio.beacon.ping.answer = None;
                    continue;
                }
                Beat::Sleepy => {
                    let reach = match self.radio.beacon.reach {
                        Some(r) => r,
                        None => {
                            let all = self.reach_channels(now);
                            let r = Reach {
                                all,
                                left: all & !channel_bit(self.home),
                            };
                            self.radio.beacon.reach = Some(r);
                            r
                        }
                    };
                    if let Some(c) = Channel::all().find(|c| reach.left & channel_bit(*c) != 0) {
                        return Some((c, Beat::Reach));
                    }
                }
                _ => {}
            }
            return Some((channel, beat));
        }
    }

    /// The next slot and its channel, as the boot drew them.
    pub(super) fn first_slot(&self) -> (Instant, Channel) {
        (self.radio.beacon.next_at, self.radio.beacon.rotation)
    }

    /// The first slot at `at` on `channel`, as a reboot gives it back
    /// (`relay/back.rs`); a boot's burst owed goes after it, as after any
    /// first slot (spec "Heartbeat").
    pub(super) fn set_first_slot(&mut self, at: Instant, channel: Channel) {
        let b = &mut self.radio.beacon;
        b.next_at = at;
        b.rotation = channel;
        if let Burst::Owed { from, marks } = &mut b.ping.burst {
            if marks.boot {
                *from = at;
            }
        }
    }

    /// A node that turns relay has no slots: its first is at a random
    /// phase of its interval, as at boot, so that nodes turned together do
    /// not heartbeat in step (spec "Heartbeat", first slot). What it sends
    /// before tells its timing from it. One that has told slots since its
    /// boot keeps them: its hearers time it by them.
    pub(super) fn begin_slots(&mut self, now: Instant) {
        let interval = heartbeat_interval(self.id, &self.config);
        let b = &mut self.radio.beacon;
        b.quick = 0;
        b.slot = PendingSlot::NONE;
        match b.told {
            Some((at, on)) => {
                let every = interval.as_micros().max(1);
                let k = now.since(at).as_micros().div_ceil(every);
                b.next_at = at + Duration::from_micros(k * every);
                let i = (u64::from(on.index()) + k) % u64::from(CHANNELS);
                b.rotation = Channel::new(i as u8).unwrap_or(on);
            }
            None => b.next_at = now + self.rng.duration(Duration::ZERO, interval),
        }
        // What its neighbours sent while it slept it could not hear.
        self.listening_began(now);
    }

    /// Check the budget before the channel: nothing else transmits between
    /// this check and the transmission, and the bucket only fills meanwhile.
    /// True too when a heartbeat is skipped or given up: another may be due
    /// at once, and the scheduler looks again.
    pub(super) fn start_heartbeat(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        // A person waits for a burst: it does not wait out a widened watch,
        // which may be minutes long.
        let burst = matches!(
            self.radio.beacon.ping.burst,
            Burst::Owed { .. } | Burst::Going { .. }
        );
        let waits = !(burst && self.watch_widened());
        if let Some((_, to)) = self.watching(now).filter(|_| waits) {
            // A sleeping node sends nothing of its own accord while it
            // watches for its anchor's heartbeat: what is due, a burst or a
            // change among them, or waits for its channel goes when the
            // watch has closed, before it is taken, so that nothing taken
            // is lost (spec "Beats").
            let b = &mut self.radio.beacon;
            b.ready_at = b.ready_at.max(to);
            b.checks_afresh();
            return false;
        }
        let taken = match self.radio.beacon.under_way.taken() {
            Some(taken) => taken,
            None => {
                let Some(next) = self.take_heartbeat(now, emit) else {
                    return false;
                };
                self.radio.beacon.under_way = UnderWay::Checking {
                    taken: next,
                    busy: 0,
                };
                if next.1 == Beat::Slot {
                    self.radio.beacon.slot.check_at = None;
                }
                if let (_, Beat::Answer(_)) = next {
                    // Every relay that heard the beat answers it: spread
                    // them so they do not all check the channel at once.
                    let wait = self.rng.duration(Duration::ZERO, LBT_BACKOFF_MAX);
                    self.radio.beacon.ready_at = now + wait;
                    return false;
                }
                next
            }
        };
        // Held by the bucket or the radio's own sends past the lateness,
        // or come due too late for a check: skipped, not sent later.
        if let Some(d) = self.slot_deadline(taken).filter(|&d| now > d) {
            // Its own checks never leave it past the deadline: a busy one
            // gives it up when the next would begin too late.
            let cause = match self.radio.beacon.slot.held {
                Some((until, cause)) if until > d => cause,
                _ => SkipCause::Sending,
            };
            self.slot_skipped(taken, cause, now, emit);
            return true;
        }
        // Asked before the channel as the heartbeat would go if the check
        // found it clear now; asked again at the check, which may find it
        // longer: a section fallen due, or a slot come meanwhile.
        // None only for a heartbeat too long to frame, a bug
        // ([`mac::frame`]): no test can reach it.
        let Some((_, _, _, f)) = self.heartbeat_going(taken, now) else {
            self.heartbeat_done(now, false);
            return true;
        };
        if !self.heartbeat_paid(taken, mac::airtime(&f), now, emit) {
            // An answer given up, or a move's heartbeat sent back to wait
            // for the bucket, which is not due again before it keeps the
            // reserve, leaves what else is due to go now.
            return !self.radio.beacon.under_way()
                && match taken {
                    (_, Beat::PingAnswer(_)) => true,
                    (c, Beat::Tell) => self.tell_paid_at(c) > now,
                    _ => false,
                };
        }
        self.radio.check(Job::Heartbeat, f.channel, emit);
        true
    }

    /// Whether the bucket pays for the heartbeat `taken`, `airtime` long,
    /// at `now`. A move's heartbeat and an answer to a ping must
    /// leave the reply reserve: the one goes back to wait for the bucket,
    /// behind a slot or a burst due meanwhile, the other is given up, as
    /// it takes on no work and costs the asker no more than waiting for a
    /// slot (spec "Heartbeat", "Channel moves"). Any other waits until the
    /// bucket allows it.
    fn heartbeat_paid(
        &mut self,
        taken: (Channel, Beat),
        airtime: Duration,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let keeps = self
            .radio
            .budget()
            .would_allow_keeping(airtime, REPLY_RESERVE, now);
        match taken.1 {
            Beat::Tell if !keeps => {
                self.radio.beacon.under_way = UnderWay::Idle;
                return false;
            }
            Beat::PingAnswer(_) if !keeps => {
                self.heartbeat_done(now, false);
                return false;
            }
            _ => {}
        }
        if !self.radio.budget().would_allow(airtime, now) {
            // Never none: any frame fits the bucket (`tables/budget.rs`).
            let until = self.radio.budget().allowed_at(airtime, Duration::ZERO, now);
            debug_assert!(until.is_some(), "a frame the bucket never allows");
            let until = until.unwrap_or(Instant::MAX);
            let slot = taken.1 == Beat::Slot;
            let b = &mut self.radio.beacon;
            b.ready_at = until;
            b.checks_afresh();
            if slot {
                b.slot.held = Some((until, SkipCause::Bucket));
            }
            emit(Action::Trace(Trace::HeartbeatDeferred { until }));
            return false;
        }
        true
    }

    /// The heartbeat `taken` as it goes if its channel's check, at `now`,
    /// finds it clear: what it says of the slots, its start and its
    /// frame. The start is the one it would have with the ordinary
    /// preamble: the driver's lead to the air after `now`
    /// (`docs/core-interface.md`, "Radio") and a long preamble's extra
    /// symbols (spec "Heartbeat", slots). None if it cannot be framed, a
    /// bug ([`mac::frame`]).
    fn heartbeat_going(
        &self,
        taken: (Channel, Beat),
        now: Instant,
    ) -> Option<(Plan, Instant, Heartbeat, Frame)> {
        let (_, channel, preamble) = self.heartbeat(taken);
        let long = time_on_air(HEARTBEAT_LEN as u8, preamble)
            - time_on_air(HEARTBEAT_LEN as u8, MIN_PREAMBLE_SYMBOLS);
        let start = now + TX_START + long;
        let plan = self.heartbeat_plan(taken.1, channel, preamble, start);
        let (hb, channel, preamble) = self.heartbeat_frame(taken, plan, now);
        let f = mac::frame(&Packet::Heartbeat(hb), channel, preamble)?;
        Some((plan, start, hb, f))
    }

    /// The channels a sleepy node with an anchor also beats on, as a mask:
    /// its anchorless neighbours' (spec "Beats").
    pub(super) fn reach_channels(&self, now: Instant) -> u16 {
        if !self.anchored_sleepy() {
            return 0;
        }
        self.neighbours
            .live(now)
            .filter(|(_, n)| n.stays_anchorless())
            .fold(0, |m, (_, n)| m | channel_bit(n.home))
    }

    /// The heartbeat's channel was checked. Clear, it goes, and says
    /// what it is by when it starts ([`Self::heartbeat_going`]), if the
    /// bucket pays for it as it now is.
    pub(super) fn heartbeat_check(
        &mut self,
        busy: bool,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        // A check is asked only for a heartbeat taken, and nothing between
        // gives it up or sends it.
        let UnderWay::Checking {
            taken,
            busy: checks,
        } = self.radio.beacon.under_way
        else {
            debug_assert!(false, "a heartbeat's check with none checking");
            return;
        };
        let (hb, channel, _) = self.heartbeat(taken);
        let beat = taken.1;
        let slot = self.slot_deadline(taken);
        if busy {
            let checks = checks.saturating_add(1);
            self.radio.beacon.under_way = UnderWay::Checking {
                taken,
                busy: checks,
            };
            match (mac::check_again(checks, slot, &mut self.rng, now), slot) {
                // It gives the beacon up to what else is due meanwhile.
                (Some(at), Some(_)) => {
                    let b = &mut self.radio.beacon;
                    b.slot.check_at = Some(at);
                    b.under_way = UnderWay::Idle;
                }
                (Some(at), None) => self.radio.beacon.ready_at = at,
                (None, Some(_)) => self.slot_skipped(taken, SkipCause::Busy, now, emit),
                (None, None) => {
                    emit(Action::Trace(Trace::HeartbeatSkipped {
                        channel,
                        slot: false,
                        cause: SkipCause::Busy,
                    }));
                    self.heartbeat_done(now, false);
                }
            }
            return;
        }
        if !hb.sleepy() && self.slots().is_none() {
            // A relay whose slots ceased to be known while it waited, as
            // when it lost its place: it could not tell them.
            self.heartbeat_done(now, false);
            return;
        }
        let Some((plan, start, hb, f)) = self.heartbeat_going(taken, now) else {
            self.heartbeat_done(now, false);
            return;
        };
        if slot.is_some() && self.slot_late(taken, start) {
            // A check that cleared too late, held for a reception.
            self.slot_skipped(taken, SkipCause::Reception, now, emit);
            return;
        }
        if !self.heartbeat_paid(taken, mac::airtime(&f), now, emit) {
            return;
        }
        let channel = f.channel;
        if let Some(s) = self.slots() {
            self.radio.beacon.told = Some((s.next, s.channel));
        }
        match beat {
            Beat::Change => emit(Action::Trace(Trace::Changed)),
            Beat::Answer(_) | Beat::PingAnswer(_) => emit(Action::Trace(Trace::Answer)),
            Beat::Burst => emit(Action::Trace(Trace::Burst)),
            _ => {}
        }
        if hb.section.is_some() {
            self.section_sent(now, channel);
        }
        self.radio.beacon.under_way = UnderWay::Sending {
            taken,
            slot: plan.slot.map(|_| SlotSent {
                on_time: plan.timing.is_none(),
            }),
        };
        if let Some(slot) = plan.slot {
            emit(Action::Trace(Trace::SlotHeartbeat {
                channel,
                slot,
                start,
                timing: plan.timing,
                promoted: plan.promoted,
            }));
        }
        self.radio.send(Job::Heartbeat, f, now, emit);
    }

    /// The latest a relay's slot heartbeat may start a check: one that
    /// finds the channel clear then starts it, with the driver's lead and
    /// its preamble's extra symbols, within the lateness after its slot
    /// (spec "Heartbeat", slots). None for any other heartbeat `taken`.
    fn slot_deadline(&self, taken: (Channel, Beat)) -> Option<Instant> {
        if taken.1 != Beat::Slot {
            return None;
        }
        let s = self.slots()?;
        let (_, _, preamble) = self.heartbeat(taken);
        let long = time_on_air(HEARTBEAT_LEN as u8, preamble)
            - time_on_air(HEARTBEAT_LEN as u8, MIN_PREAMBLE_SYMBOLS);
        let start = s.next + heartbeat_lag(&self.config);
        Some(start - TX_START - long - LBT_TIME)
    }

    /// Whether a relay's pending slot heartbeat is due by `now`: its slot
    /// or, after a busy check, its next check.
    fn slot_due(&self, now: Instant) -> bool {
        let b = &self.radio.beacon;
        !self.sleepy() && self.slots().is_some() && b.slot.check_at.unwrap_or(b.next_at) <= now
    }

    /// Whether the slot heartbeat `taken`, starting at `start` with the
    /// ordinary preamble's reckoning, would start past the lateness after
    /// its slot. False for any other heartbeat.
    fn slot_late(&self, taken: (Channel, Beat), start: Instant) -> bool {
        self.slot_deadline(taken).is_some()
            && self
                .slots()
                .is_some_and(|s| start > s.next + heartbeat_lag(&self.config))
    }

    /// The slot heartbeat `taken` is skipped, for `cause`.
    fn slot_skipped(
        &mut self,
        taken: (Channel, Beat),
        cause: SkipCause,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let (_, channel, _) = self.heartbeat(taken);
        emit(Action::Trace(Trace::HeartbeatSkipped {
            channel,
            slot: true,
            cause,
        }));
        self.heartbeat_done(now, false);
    }

    /// The heartbeat went out, or was skipped (spec "Heartbeat"). The slot
    /// heartbeat, or one that became it, passes its slot, gone or not, and
    /// one that became it does what it was for too.
    pub(super) fn heartbeat_done(&mut self, now: Instant, sent: bool) {
        let ((channel, beat), slot_sent) =
            match core::mem::replace(&mut self.radio.beacon.under_way, UnderWay::Idle) {
                UnderWay::Idle => return,
                UnderWay::Checking { taken, .. } => (taken, None),
                UnderWay::Sending { taken, slot } => (taken, slot),
            };
        if beat != Beat::Slot && self.slot_due(now) {
            self.radio.beacon.slot.held = Some((now, SkipCause::Heartbeat));
        }
        match beat {
            Beat::Tell => self.radio.beacon.tell.done(channel),
            Beat::PingAnswer(_) => {
                self.radio.beacon.ping.answer = None;
            }
            Beat::Answer(id) => self.neighbours.answer_sent(id, now, FADE_RETRY),
            Beat::Reach => {
                if let Some(r) = &mut self.radio.beacon.reach {
                    r.left &= !channel_bit(channel);
                }
            }
            Beat::Change => {
                // A sleepy node's heartbeat on its anchor's channel is a
                // beat to whoever hears it (spec "Beats").
                if sent && self.anchored_sleepy() && channel == self.home {
                    self.beat_went(now);
                }
            }
            Beat::Burst => self.burst_sent(channel, sent, now),
            // A sleepy node turned relay meanwhile heartbeats by its slots.
            Beat::Sleepy if self.sleepy() => {
                // The next beat takes its anchorless neighbours' channels
                // afresh.
                self.radio.beacon.reach = None;
                if sent && self.anchored_sleepy() {
                    self.beat_went(now);
                }
                // Without an anchor, the next channel each beat whether or
                // not this one went; with one, the rotation is not used.
                self.radio.beacon.rotation = self.radio.beacon.rotation.next();
                self.radio.beacon.next_at = now + self.beat_interval();
                // Its own beat stands in for the sweep's readings.
                self.neighbours.expire(now);
            }
            Beat::Slot | Beat::Sleepy => {}
        }
        // The slot passes with the heartbeat that was its slot's, or with
        // the slot heartbeat given up when due; not with one that went
        // before a slot set meanwhile, as when the node turned relay. A
        // relay turned sleepy meanwhile beats by its new schedule.
        let due = self.slots().is_some_and(|s| s.next <= now);
        if self.sleepy() || (slot_sent.is_none() && !(beat == Beat::Slot && due)) {
            return;
        }
        if let Some(s) = slot_sent.filter(|_| sent && channel == self.home && !self.burst_runs(now))
        {
            // Its sleepy nodes listen now if it is on time, but a burst
            // that runs begins no run of pieces (spec "Updates over the
            // mesh", "Heartbeat").
            self.slot_heartbeat(now, s.on_time);
        }
        self.slot_passes(now);
    }

    /// The pending slot passed, whether or not its heartbeat went, so that
    /// a neighbour that heard one knows when the next comes to its
    /// channel: the next is on the next channel, the first not yet due.
    fn slot_passes(&mut self, now: Instant) {
        let interval = heartbeat_interval(self.id, &self.config);
        let b = &mut self.radio.beacon;
        b.slot = PendingSlot::NONE;
        let mut next = b.next_at + interval;
        b.rotation = b.rotation.next();
        while next <= now {
            next += interval;
            b.rotation = b.rotation.next();
        }
        b.next_at = next;
    }

    /// A heartbeat of the burst went out, or was skipped. After the last,
    /// on the home channel, the burst runs until its answers are in. A
    /// sleepy node's heartbeat on its home is a beat, with its window, and
    /// stands for a beat that is due (spec "Heartbeat", "Beats").
    fn burst_sent(&mut self, channel: Channel, sent: bool, now: Instant) {
        // Of a burst that ended while it went.
        let Burst::Going { left, marks } = self.radio.beacon.ping.burst else {
            return;
        };
        let left = left - 1;
        self.radio.beacon.ping.burst = match left {
            0 => Burst::Running {
                ends: now + burst_tail(&self.config),
            },
            _ => Burst::Going { left, marks },
        };
        if left == 0 && sent && channel == self.home && marks.says_change {
            self.radio.beacon.change = None;
        }
        if sent && channel == self.home && self.anchored_sleepy() {
            self.beat_went(now);
            if self.radio.beacon.next_at <= now {
                self.radio.beacon.next_at = now + self.beat_interval();
            }
        }
    }

    /// A beat went to the anchor: the window after it (spec "Delivery"),
    /// and the ask of a node that does not know its anchor's position
    /// (spec "Beats").
    fn beat_went(&mut self, now: Instant) {
        self.awake_until(now + self.heard.params().awake);
        self.ask_anchor(now);
    }

    /// A ping was heard from `id`, which listens on `home`: the answer is
    /// owed at a random time in the window after it (spec "Heartbeat",
    /// answers).
    fn pinged(&mut self, id: NodeId, home: Channel, now: Instant) {
        let (from, to) = ANSWER_WINDOW;
        let at = now + self.rng.duration(from, to);
        let p = &mut self.radio.beacon.ping;
        if p.answer.is_none_or(|(_, _, t)| at < t) {
            p.answer = Some((id, home, at));
        }
    }

    /// A heartbeat heard on `channel`, `len` bytes with its section (spec
    /// "Neighbour table", "Delivery", "Relay choice"). The channel is the
    /// home, but for a frame the radio took on the old home just before a
    /// move: its timing names that channel's slot.
    pub(super) fn heard(
        &mut self,
        hb: Heartbeat,
        len: usize,
        channel: Channel,
        rssi: i16,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        if hb.id == self.id {
            return;
        }
        // Rebuilt near the position the node reads near, which with an
        // anchor is within reach of every node it hears (spec "Beats");
        // kept unread, its short position whole, while it knows none.
        let position = hb.position(self.reads_near().unwrap_or_default());
        // A fixed relay's averaged RSSI before this heartbeat, for a relay
        // that watches its radio for a sign that it moves (`relay/gps.rs`).
        let average = self
            .watches()
            .then(|| self.neighbours.get(hb.id))
            .flatten()
            .filter(|n| n.holds_mail() && !hb.sleepy() && !hb.carried)
            .map(|n| n.rssi);
        let by = self.hearer();
        let heard = self
            .neighbours
            .heard(&hb, position, rssi, &self.plane, now, by);
        if let Heard::Replaced(_, old, step) = heard {
            emit(Action::Trace(Trace::GaveWay {
                neighbour: old.id,
                to: hb.id,
                step,
            }));
        }
        if let Some(a) = average {
            let rotation = self.config.numbers.boot_listen;
            self.surprise(rssi as f32 - a, rotation, now, emit);
        }
        // When it started; a relay's heartbeat has the ordinary preamble's
        // start, whatever its preamble (spec "Heartbeat", slots).
        let started = now - heartbeat_airtime(&hb, len);
        if hb.ping && !self.sleepy() {
            self.pinged(hb.id, hb.home, now);
        }
        if hb.sleepy() {
            // A sleepy node has no slots: its last beat, not a burst's
            // heartbeat, which may be on another channel, times the answers
            // to it and its rotations (spec "Sleepy nodes alone", "Beats").
            if !hb.ping {
                self.neighbours.beat_heard(hb.id, channel, started);
            }
        } else {
            // Its slot on this channel was its timing before its start, or
            // up to a unit more (spec "Heartbeat", slots).
            let since = TIMING_UNIT.mul(u64::from(hb.timing.unwrap_or(0)));
            let interval = heartbeat_interval(hb.id, &self.config);
            self.neighbours
                .slot_heard(hb.id, channel, started, since, interval);
        }
        if let Some(slot) = heard.new_occupant() {
            self.records.slot_reoccupied(slot);
            self.queue.slot_reoccupied(slot);
            if let (Some(ends), false) = (self.stage.boot_ends(), hb.sleepy()) {
                // A relay learned in the first rotation: the application
                // shows it.
                emit(Action::App(AppEvent::Boot {
                    relays: self.relays_known(now),
                    ends: Some(ends),
                }));
            }
        }
        if hb.sleepy() {
            // A beat is a sleepy heartbeat on its sender's home channel: one
            // sent elsewhere, a burst's or one that reaches an anchorless
            // neighbour, is not (spec "Beats").
            let beat = !hb.anchorless() && hb.home == channel;
            if !self.sleepy() && beat && self.heard.heard(hb.id, hb.home, now) {
                self.deliver_now(hb.id, now, emit);
            }
            if self.anchor().is_some_and(|a| a.id == hb.id) && self.chooses(now) {
                // Its anchor turned sleepy (`relay/power.rs`).
                self.reconsider_anchor(now, emit);
            }
            return;
        }
        if !self.sleepy() && !hb.leaving() {
            self.heard_as_relay(hb.id, hb.home);
        }
        let shares = hb.formats.shares(Formats::OURS);
        if self.sleepy() && self.booting() && !hb.carried && shares && self.chooses(now) {
            // The first fixed relay it shares a format with ends the first
            // rotation, which chooses a home for a node that hears none;
            // one that bursts chooses once the burst has run (spec "Channel
            // at boot", "Relay choice").
            self.finish_boot(now, emit);
        }
        // Its watch and its misses go by the anchor's
        // heartbeats that time its slots, timed on the channel heard before
        // the node follows a move (spec "Relay choice").
        if self.anchor().is_some_and(|a| a.id == hb.id) {
            if let (Some(at), Some((from, to))) = (self.watch_at(), self.watch()) {
                if started >= from && started < to {
                    let offset = started.as_micros() as i64 - at.as_micros() as i64;
                    emit(Action::Trace(Trace::AnchorWatch {
                        heard: true,
                        offset_us: offset as i32,
                        listened: now.since(from),
                    }));
                }
            }
            self.anchor_timed(now, emit);
            // A run of pieces follows only a slot heartbeat on time, on its
            // channel (spec "Updates over the mesh").
            if self.sleepy() && hb.on_time_slot() {
                self.spread.slot_heard();
            }
        }
        if self.chooses(now) {
            self.reconsider_anchor(now, emit);
        }
    }

    /// Whether the node listens all the time: only such a node can tell a
    /// heartbeat that did not come from one it slept through.
    fn listens(&self) -> bool {
        !self.sleepy() && self.stage != Stage::Off
    }

    /// The window in which the next heartbeat of `n` is due on this node's
    /// channel, if its slots are known (spec "Heartbeat").
    pub(super) fn slot_window(&self, n: &Neighbour) -> Option<(Instant, Instant)> {
        if !n.slotted() || !n.relay() {
            return None;
        }
        let interval = heartbeat_interval(n.id, &self.config);
        let at = Neighbours::next_beat(n, interval, self.home);
        let drift = drift(at.since(n.beat_at));
        // The slot is known to a unit, and its heartbeat may come late
        // and carry the update's section.
        let airtime = time_on_air(HEARTBEAT_MAX as u8, MIN_PREAMBLE_SYMBOLS);
        Some((
            at - TIMING_UNIT - drift,
            at + heartbeat_lag(&self.config) + drift + airtime,
        ))
    }

    /// When the next such window opens or closes, if any: the core notes
    /// then how long the radio has been away, before anything else moves
    /// it.
    pub(super) fn next_slot_edge(&self) -> Option<Instant> {
        if !self.listens() {
            return None;
        }
        self.neighbours
            .iter()
            .filter_map(|n| {
                let (from, to) = self.slot_window(n)?;
                Some(if n.away_base.is_none() { from } else { to })
            })
            .min()
    }

    /// The node listens on its home channel from `now` only: the channel
    /// moved, or the node turned relay. A neighbour's window there that
    /// has closed passes with no reading, and one open counts the time
    /// before `now` away (spec "Heartbeat"); no window is then due before
    /// `now`.
    pub(super) fn listening_began(&mut self, now: Instant) {
        if !self.listens() {
            return;
        }
        let home = self.home;
        let away = self.radio.away_us(now, now);
        for slot in 0..NEIGHBOURS {
            while let Some(n) = self.neighbours.slot(slot).copied() {
                let Some((from, to)) = self.slot_window(&n) else {
                    break;
                };
                if to <= now {
                    let interval = heartbeat_interval(n.id, &self.config);
                    let next = Neighbours::next_beat(&n, interval, home);
                    self.neighbours.slot_passed(n.id, next, home);
                    continue;
                }
                let before = (from <= now).then(|| now.since(from).as_micros() as u32);
                self.neighbours
                    .window_opened(n.id, before.map(|b| away.wrapping_sub(b)));
                break;
            }
        }
    }

    /// Count the heartbeats due on this channel that did not come
    /// (spec "Heartbeat"). Asked before an event is applied, so that a
    /// frame or an excursion ending now counts as away until now.
    pub(super) fn count_missed_heartbeats(&mut self, now: Instant) {
        if !self.listens() {
            return;
        }
        let floor = self.radio.busy().noise_floor_dbm(self.home);
        let home = self.home;
        for slot in 0..NEIGHBOURS {
            while let Some(n) = self.neighbours.slot(slot).copied() {
                let Some((from, to)) = self.slot_window(&n).filter(|&(from, _)| from <= now) else {
                    break;
                };
                let Some(base) = n.away_base else {
                    // Away since before the window opened counts from then.
                    self.neighbours
                        .window_opened(n.id, Some(self.radio.away_us(now, from)));
                    continue;
                };
                if to > now {
                    break;
                }
                let away = self.radio.away_us(now, to).wrapping_sub(base);
                let window = to.since(from).as_micros() as f32;
                self.neighbours
                    .missed(n.id, floor, 1.0 - away as f32 / window);
                let interval = heartbeat_interval(n.id, &self.config);
                let next = Neighbours::next_beat(&n, interval, home);
                self.neighbours.slot_passed(n.id, next, home);
            }
        }
    }
}
