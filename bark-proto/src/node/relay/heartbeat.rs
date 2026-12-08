//! The heartbeat (spec "Heartbeat"), sent in its kinds ([`Beat`]): a
//! relay's slots, a sleepy node's beats, the burst and the answers, and
//! what a heartbeat heard does to the tables and to a sleepy node's anchor.

use super::anchor::drift;
use super::{Job, Node, Stage, Timer};
use crate::event::{Action, AppEvent, Frame, Trace};
use crate::ids::NodeId;
use crate::node::{
    burst_tail, heartbeat_interval, heartbeat_lag, mac, ANSWER_WINDOW, FADE_RETRY, LBT_BACKOFF_MAX,
};
use crate::radio::{time_on_air, Channel, CHANNELS, MIN_PREAMBLE_SYMBOLS, TX_START};
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::tables::budget::{DEPTH, REPLY_RESERVE};
use crate::tables::heard::beat_period;
use crate::tables::neighbours::{Neighbour, Neighbours, NEIGHBOURS};
use crate::time::{Duration, Instant};
use crate::wire::{
    Heartbeat, Packet, HEARTBEAT_LEN, HEARTBEAT_MAX, MAX_TIMING, TIMING_LONG, TIMING_UNIT,
};

/// The heartbeat job's state.
pub(super) struct Beacon {
    /// The role's next heartbeat: a relay's slot or a sleepy node's beat.
    /// While a relay's slots wait for its burst (`Marks::slots_wait`) it
    /// holds an old time, which is not read; the burst's last heartbeat
    /// sets it.
    next_at: Instant,
    /// Not before this: a listen-before-talk backoff or a budget deferral.
    ready_at: Instant,
    rotation: Channel,
    tell: Tell,
    current: Option<(Channel, Beat)>,
    busy_checks: u8,
    /// A sleepy node's beats still to come at the heartbeat interval after
    /// a change of anchor.
    quick: u8,
    /// A sleepy node's anchorless neighbours' channels, taken when its
    /// beat came due (spec "Beats").
    reach: Option<Reach>,
    /// A heartbeat owed for a change (`changed`): the home channel then.
    change: Option<Channel>,
    ping: Ping,
    /// The heartbeat under way is its slot's (`Node::heartbeat_plan`).
    sending: Option<SlotSent>,
}

/// A slot heartbeat handed to the radio.
#[derive(Clone, Copy, Debug)]
pub(super) struct SlotSent {
    /// It starts less than a unit after its slot, and carries no timing.
    on_time: bool,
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
    /// when. A relay answers one ping a heartbeat interval at most, and an
    /// interval is longer than the window the answers are drawn in, so of
    /// the pings it hears together the first answer due is the one that
    /// goes; a ping whose answer would come within an interval of the last
    /// is owed none.
    answer: Option<(NodeId, Channel, Instant)>,
    /// Before when it answers no ping: a heartbeat interval after its last
    /// answer.
    answer_from: Instant,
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
    /// Its heartbeats go one after another, `left` of them still to go;
    /// the first began at `began`, the last handed to the radio at `sent`.
    Going {
        left: u8,
        began: Instant,
        sent: Instant,
        marks: Marks,
    },
    /// Its first heartbeat began at `began`, its last at `last`; it runs
    /// until its answers are in, at `ends`.
    Running {
        began: Instant,
        last: Instant,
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
    /// Whether a relay with no slots begins them a heartbeat interval
    /// after its last heartbeat (spec "Heartbeat", first slot).
    slots_wait: bool,
    /// Whether, owed when the bucket would not keep the reply reserve
    /// after it, it waits until it would, rather than being dropped (spec
    /// "Heartbeat").
    waits: bool,
}

impl Marks {
    const NONE: Marks = Marks {
        boot: false,
        says_change: false,
        slots_wait: false,
        waits: false,
    };
}

impl Burst {
    fn marks_mut(&mut self) -> Option<&mut Marks> {
        match self {
            Burst::Owed { marks, .. } | Burst::Going { marks, .. } => Some(marks),
            Burst::Idle | Burst::Running { .. } => None,
        }
    }

    /// Whether a relay's slots wait for it.
    fn slots_wait(&self) -> bool {
        match *self {
            Burst::Owed { marks, .. } | Burst::Going { marks, .. } => marks.slots_wait,
            Burst::Idle | Burst::Running { .. } => false,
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
            current: None,
            busy_checks: 0,
            quick: 0,
            reach: None,
            change: None,
            ping: Ping {
                burst: Burst::Idle,
                answer: None,
                answer_from: Instant::ZERO,
            },
            sending: None,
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
        self.current.is_some()
    }

    /// The node turned sleepy: no more of a move's heartbeats, no slots, and
    /// its anchorless neighbours' channels are taken afresh. An answer
    /// owed is judged when due, as ever.
    pub(super) fn sleepy(&mut self) {
        self.tell.left = 0;
        if let Some(m) = self.ping.burst.marks_mut() {
            m.slots_wait = false;
        }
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
    let preamble = if hb.anchorless && hb.sleepy && !hb.ping {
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
/// above the reply reserve for one to begin (spec "Heartbeat").
pub(super) const BURST_AIRTIME: Duration =
    time_on_air(HEARTBEAT_LEN as u8, MIN_PREAMBLE_SYMBOLS).mul(CHANNELS as u64);

// A burst that waits for the bucket can begin once it has filled.
const _: () = assert!(BURST_AIRTIME.as_micros() + REPLY_RESERVE.as_micros() <= DEPTH.as_micros());

impl<const H: usize, const Q: usize> Node<H, Q> {
    /// Whether a burst is owed, goes or runs (spec "Heartbeat").
    pub(super) fn bursting(&self) -> bool {
        self.radio.beacon.ping.burst != Burst::Idle
    }

    /// A burst owed from `now`, which waits for the bucket if `waits`.
    #[cfg(test)]
    pub(super) fn owe_burst(&mut self, waits: bool, now: Instant) {
        self.begin_burst(now);
        if let Some(m) = self.radio.beacon.ping.burst.marks_mut() {
            m.waits = waits;
        }
    }

    /// The burst ends without having run.
    #[cfg(test)]
    pub(super) fn drop_burst(&mut self, now: Instant) {
        self.end_burst(now);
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
    /// first rotation, choose or check its anchor, or move its home. Not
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

    /// When the burst owed is due: when it was owed from, or, one that
    /// waits, once the bucket would keep the reply reserve after its 13
    /// heartbeats, if nothing else is sent meanwhile (spec "Heartbeat").
    pub(super) fn burst_due_at(&self) -> Option<Instant> {
        let Burst::Owed { from, marks } = self.radio.beacon.ping.burst else {
            return None;
        };
        if !marks.waits {
            return Some(from);
        }
        let paid = self
            .radio
            .budget()
            .allowed_at(BURST_AIRTIME, REPLY_RESERVE, from);
        Some(paid.unwrap_or(Instant::MAX))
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
    /// relay's at its first heartbeat, at `first`; a reboot of the node's
    /// own begins none (spec "Heartbeat"). A relay's slots follow its burst.
    pub(super) fn boot_burst(&mut self, first: Instant, now: Instant) {
        if self.config.node.own_reboot {
            return;
        }
        self.radio.beacon.ping.burst = Burst::Owed {
            from: first,
            marks: Marks {
                boot: true,
                slots_wait: !self.sleepy(),
                ..Marks::NONE
            },
        };
        if self.sleepy() {
            self.boot_burst_sleepy(now);
        }
    }

    /// The node turned sleepy while it boots: a sleepy node's boot burst
    /// goes at once, and only if it has a place (spec "Heartbeat").
    pub(super) fn boot_burst_sleepy(&mut self, now: Instant) {
        let placed = self.motion.placed();
        let burst = &mut self.radio.beacon.ping.burst;
        if let Some(m) = burst.marks_mut() {
            m.slots_wait = false;
        }
        if let Burst::Owed { from, .. } = burst {
            match placed {
                true => *from = (*from).min(now),
                false => *burst = Burst::Idle,
            }
        }
    }

    /// The node has its first place and heartbeats from `now`, as at boot:
    /// a relay's first heartbeat, the boot's burst if it owes one, else its
    /// first slot (spec "Position", "Heartbeat").
    pub(super) fn heartbeats_from(&mut self, now: Instant) {
        match &mut self.radio.beacon.ping.burst {
            Burst::Owed { from, .. } => *from = now,
            _ => self.radio.beacon.next_at = now,
        }
    }

    /// A burst at once, ending one that runs, if the node has a place,
    /// which a heartbeat carries (spec "Heartbeat", "Position"). Whether
    /// the bucket pays for it is asked as its first heartbeat goes. Slots
    /// that waited for the burst it replaces wait for it.
    pub(super) fn begin_burst(&mut self, now: Instant) {
        match self.motion.placed() {
            true => {
                let burst = &mut self.radio.beacon.ping.burst;
                *burst = Burst::Owed {
                    from: now,
                    marks: Marks {
                        slots_wait: burst.slots_wait(),
                        ..Marks::NONE
                    },
                };
            }
            false => self.end_burst(now),
        }
    }

    /// A check of the anchor is served by a burst: one owed or running
    /// already, which waits for the bucket if it must, else its own at
    /// `at` (spec "Heartbeat", "Relay choice").
    pub(super) fn burst_for_check(&mut self, at: Instant) {
        match &mut self.radio.beacon.ping.burst {
            Burst::Idle => {
                self.radio.beacon.ping.burst = Burst::Owed {
                    from: at,
                    marks: Marks {
                        waits: true,
                        ..Marks::NONE
                    },
                }
            }
            Burst::Owed { marks, .. } => marks.waits = true,
            Burst::Going { .. } | Burst::Running { .. } => {}
        }
    }

    /// A sleepy node turns relay: a check of its anchor ends with the mode,
    /// and so does the burst owed only for it, which waits; a burst its
    /// boot began goes on, waiting no more (spec "Heartbeat").
    pub(super) fn check_burst_ends(&mut self, now: Instant) {
        if let Burst::Owed { marks, .. } = &mut self.radio.beacon.ping.burst {
            match (marks.waits, marks.boot) {
                (true, false) => self.end_burst(now),
                (true, true) => marks.waits = false,
                (false, _) => {}
            }
        }
    }

    /// The button turned a sleepy node relay: its burst's last heartbeat is
    /// the one at the change, if the burst goes (spec "Heartbeat").
    pub(super) fn burst_says_change(&mut self) {
        if let Some(m) = self.radio.beacon.ping.burst.marks_mut() {
            m.says_change = true;
        }
    }

    /// The burst ends, whatever is left of it, and a relay that waited for
    /// it to begin its slots begins them now, as with no burst. A heartbeat
    /// of it under way still goes, with the ping flag, but counts for no
    /// burst.
    pub(super) fn end_burst(&mut self, now: Instant) {
        let burst = core::mem::replace(&mut self.radio.beacon.ping.burst, Burst::Idle);
        if burst.slots_wait() {
            self.radio.beacon.next_at = now;
        }
    }

    /// The app asks who is in reach: a burst at once, unless one runs, the
    /// node has no place or it flushes to turn sleepy; one owed goes now
    /// (spec "Heartbeat", "The neighbour map").
    pub(super) fn scan(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        if self.due(Timer::BurstEnd, now) {
            self.run(Timer::BurstEnd, now, emit);
        }
        // The turn would choose an anchor and may retune while the
        // burst's answers come to the home channel.
        if self.leaving() {
            return;
        }
        match self.radio.beacon.ping.burst {
            Burst::Going { .. } | Burst::Running { .. } => {}
            Burst::Owed { ref mut from, .. } if self.motion.placed() => *from = now,
            Burst::Owed { .. } => {}
            Burst::Idle => self.begin_burst(now),
        }
    }

    /// The burst has run (spec "Heartbeat"), and a sleepy node chooses
    /// what it held back meanwhile: one in its first rotation takes the
    /// strongest fixed relay it heard, if any, and with none goes on
    /// listening for the first; one past it keeps or changes its anchor,
    /// and follows it to its home (spec "Relay choice").
    pub(super) fn burst_over(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let began = match self.radio.beacon.ping.burst {
            Burst::Running { began, .. } => Some(began),
            _ => None,
        };
        self.radio.beacon.ping.burst = Burst::Idle;
        if !self.sleepy() {
            return;
        }
        self.check_decided(began, now, emit);
        let heard = self.neighbours.live(now).any(|(_, n)| n.holds_mail());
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
        // A heartbeat carries only the short position, which a node with
        // no place cannot give (spec "Position").
        if !self.motion.placed() {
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
    /// whose slots are not known sends only its burst's: the rest, which
    /// tell its slots, wait for them.
    fn heartbeat_candidates(&self) -> [Option<(Instant, Channel, Beat)>; 6] {
        let b = &self.radio.beacon;
        let on = self.heartbeats();
        let timed = self.sleepy() || self.slots().is_some();
        let beat = if self.sleepy() {
            Beat::Sleepy
        } else {
            Beat::Slot
        };
        let role = (on && !(b.ping.burst.slots_wait() && beat == Beat::Slot))
            .then_some((b.next_at, b.rotation, beat));
        let placed = self.motion.placed() && self.stage != Stage::Off;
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
        // place, which sends no heartbeat, gives it up when due.
        let ping_answer = b
            .ping
            .answer
            .filter(|_| timed || !on)
            .map(|(id, c, at)| (at, c, Beat::PingAnswer(id)));
        // A sleepy node has none of a move's (`Beacon::sleepy`).
        if self.sleepy() {
            [burst, role, tell, change, alone, ping_answer]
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
            false => HEARTBEAT_LEN + TIMING_LONG,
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
        if b.current.is_some() {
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

    /// The node's flags or its map point changed: one heartbeat on its home
    /// channel at once, for any number of changes before it goes
    /// (spec "Heartbeat").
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

    /// Whether the node answers: a relay neither carried nor leaving, for
    /// either cause; a ping from its boot on, an anchorless beat past its
    /// first rotation (spec "Heartbeat", answers). Nobody anchors to a
    /// node that holds no mail.
    fn may_answer(&self) -> bool {
        !self.sleepy() && !self.motion.carried() && !self.leaving_air()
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

    /// Whether the answer to a ping due now goes: one a heartbeat interval
    /// at most (spec "Heartbeat", answers).
    fn answers_ping(&self, now: Instant) -> bool {
        self.heartbeats() && self.may_answer() && now >= self.radio.beacon.ping.answer_from
    }

    /// The heartbeat in progress, without an update's section or its
    /// timing: what it says, its channel and its preamble. Built when
    /// sent, so that one after a move names the new home even if the move
    /// came during its backoff.
    pub(super) fn heartbeat(&self) -> (Heartbeat, Channel, u16) {
        let (channel, beat) = self
            .radio
            .beacon
            .current
            .unwrap_or((self.radio.beacon.rotation, Beat::Slot));
        let anchored = self.anchored_sleepy();
        let channel = match beat {
            Beat::Sleepy if anchored => self.home,
            _ => channel,
        };
        let sleepy = self.sleepy();
        let hb = Heartbeat {
            sleepy,
            // True of every heartbeat, a burst's too, booting or not
            // (spec "Packet formats").
            anchorless: sleepy && !anchored,
            carried: self.motion.carried(),
            home: self.home,
            format: crate::wire::FORMAT,
            map_point: self.motion.map_point(),
            leaving: self.leaving_air(),
            ping: beat == Beat::Burst,
            timing: None,
            id: self.id,
            short: self.address().short(),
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

    /// A relay's slots, once its first is set: none for a sleepy node, nor
    /// for one that sends no heartbeat, nor while its slots wait for its
    /// burst, when `next_at` holds an old time (spec "Heartbeat", slots).
    pub(super) fn slots(&self) -> Option<Slots> {
        let b = &self.radio.beacon;
        let known = !self.sleepy() && self.heartbeats() && !b.ping.burst.slots_wait();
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
    /// "Heartbeat", slots). A burst's and a sleepy node's say nothing. The
    /// slot heartbeat carries its lateness unless it is on time; another
    /// heartbeat that starts on the pending slot's channel within the
    /// lateness after it is the slot heartbeat; every other carries the
    /// time since its channel's latest slot, 0 written out.
    pub(super) fn heartbeat_plan(
        &self,
        beat: Beat,
        channel: Channel,
        preamble: u16,
        start: Instant,
    ) -> Plan {
        let Some(slots) = self.slots().filter(|_| beat != Beat::Burst) else {
            return Plan::NONE;
        };
        let lag = heartbeat_lag(&self.config);
        let slot = slots
            .due_on(channel)
            .filter(|&s| start >= s && (beat == Beat::Slot || start <= s + lag))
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

    /// The heartbeat in progress as `plan` makes it, with the update's
    /// section when it carries one: a relay's slot heartbeats, and a
    /// sleepy node's beats but a burst's (spec "Updates over the mesh").
    fn heartbeat_frame(&self, plan: Plan, now: Instant) -> (Heartbeat, Channel, u16) {
        let (mut hb, channel, preamble) = self.heartbeat();
        let carries = plan.slot.is_some()
            || match self.radio.beacon.current {
                Some((_, Beat::Burst | Beat::PingAnswer(_) | Beat::Answer(_))) => false,
                Some((_, Beat::Slot)) | None => true,
                Some(_) => self.sleepy(),
            };
        hb.section = self.heartbeat_section(now, channel).filter(|_| carries);
        hb.timing = plan.timing;
        (hb, channel, preamble)
    }

    /// Take the heartbeat that is due, if any (`heartbeat_candidates`). A
    /// burst begins only if the bucket keeps the reply reserve after its
    /// heartbeats, else is dropped, but one that waits for the bucket is
    /// due only once it does; an answer to a ping that may not go is given
    /// up.
    fn take_heartbeat(&mut self, now: Instant) -> Option<(Channel, Beat)> {
        loop {
            let (_, channel, beat) = self
                .heartbeat_candidates()
                .into_iter()
                .flatten()
                .find(|&(at, _, _)| at <= now)?;
            match beat {
                Beat::Burst => {
                    if let Burst::Owed { marks, .. } = self.radio.beacon.ping.burst {
                        let paid = self.radio.budget().would_allow_keeping(
                            BURST_AIRTIME,
                            REPLY_RESERVE,
                            now,
                        );
                        debug_assert!(paid || !marks.waits, "a burst that waits is due unpaid");
                        if !paid {
                            self.end_burst(now);
                            continue;
                        }
                        self.radio.beacon.ping.burst = Burst::Going {
                            left: CHANNELS,
                            began: now,
                            sent: now,
                            marks,
                        };
                        self.ask_after_burst();
                    }
                }
                Beat::Change => self.radio.beacon.change = None,
                Beat::PingAnswer(_) if !self.answers_ping(now) => {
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

    /// A node that turns relay has no slots: they follow its burst if one
    /// is owed or goes (spec "Heartbeat", first slot), a heartbeat interval
    /// after its last if that has gone, else begin at a random phase of its
    /// interval, as at boot, so that nodes turned together do not heartbeat
    /// in step.
    pub(super) fn begin_slots(&mut self, now: Instant) {
        let interval = heartbeat_interval(self.id, &self.config);
        let b = &mut self.radio.beacon;
        b.quick = 0;
        match &mut b.ping.burst {
            Burst::Owed { marks, .. } | Burst::Going { marks, .. } => marks.slots_wait = true,
            Burst::Running { last, .. } => b.next_at = *last + interval,
            Burst::Idle => b.next_at = now + self.rng.duration(Duration::ZERO, interval),
        }
        // What its neighbours sent while it slept it could not hear.
        self.listening_began(now);
    }

    /// Check the budget before the channel: nothing else transmits between
    /// this check and the transmission, and the bucket only fills meanwhile.
    pub(super) fn start_heartbeat(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        if let Some((_, to)) = self.watching(now) {
            // A sleeping node sends nothing of its own accord while it
            // watches for its anchor's heartbeat: what is due, a burst or a
            // change among them, or waits for its channel goes when the
            // watch has closed, before it is taken, so that nothing taken
            // is lost (spec "Beats").
            let b = &mut self.radio.beacon;
            b.ready_at = b.ready_at.max(to);
            b.busy_checks = 0;
            return false;
        }
        if self.radio.beacon.current.is_none() {
            let Some(next) = self.take_heartbeat(now) else {
                return false;
            };
            self.radio.beacon.current = Some(next);
            if let (_, Beat::Answer(_)) = next {
                // Every relay that heard the beat answers it: spread them
                // so they do not all check the channel at once.
                let wait = self.rng.duration(Duration::ZERO, LBT_BACKOFF_MAX);
                self.radio.beacon.ready_at = now + wait;
                return false;
            }
        }
        // Asked before the channel as the heartbeat would go if the check
        // found it clear now; asked again at the check, which may find it
        // longer: a section fallen due, or a slot come meanwhile.
        let (_, _, _, f) = self.heartbeat_going(now);
        if !self.heartbeat_paid(mac::airtime(&f), now, emit) {
            return false;
        }
        self.radio.check(Job::Heartbeat, f.channel, emit);
        true
    }

    /// Whether the bucket pays for the heartbeat in progress, `airtime`
    /// long, at `now`. A move's heartbeat and an answer to a ping must
    /// leave the reply reserve: the one goes back to wait for the bucket,
    /// behind a slot or a burst due meanwhile, the other is given up, as
    /// it takes on no work and costs the asker no more than waiting for a
    /// slot (spec "Heartbeat", "Channel moves"). Any other waits until the
    /// bucket allows it.
    fn heartbeat_paid(
        &mut self,
        airtime: Duration,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let keeps = self
            .radio
            .budget()
            .would_allow_keeping(airtime, REPLY_RESERVE, now);
        match self.radio.beacon.current {
            Some((_, Beat::Tell)) if !keeps => {
                let b = &mut self.radio.beacon;
                b.current = None;
                b.busy_checks = 0;
                return false;
            }
            Some((_, Beat::PingAnswer(_))) if !keeps => {
                self.heartbeat_done(now, false);
                return false;
            }
            _ => {}
        }
        if !self.radio.budget().would_allow(airtime, now) {
            let until = self
                .radio
                .budget()
                .allowed_at(airtime, Duration::ZERO, now)
                .unwrap_or(now + self.config.numbers.heartbeat_max);
            self.radio.beacon.ready_at = until;
            emit(Action::Trace(Trace::HeartbeatDeferred { until }));
            return false;
        }
        true
    }

    /// The heartbeat in progress as it goes if its channel's check, at
    /// `now`, finds it clear: what it says of the slots, its start and its
    /// frame. The start is the one it would have with the ordinary
    /// preamble: the driver's lead to the air after `now`
    /// (`docs/core-interface.md`, "Radio") and a long preamble's extra
    /// symbols (spec "Heartbeat", slots).
    fn heartbeat_going(&self, now: Instant) -> (Plan, Instant, Heartbeat, Frame) {
        let (_, channel, preamble) = self.heartbeat();
        let beat = self.radio.beacon.current.map_or(Beat::Slot, |(_, b)| b);
        let long = time_on_air(HEARTBEAT_LEN as u8, preamble)
            - time_on_air(HEARTBEAT_LEN as u8, MIN_PREAMBLE_SYMBOLS);
        let start = now + TX_START + long;
        let plan = self.heartbeat_plan(beat, channel, preamble, start);
        let (hb, channel, preamble) = self.heartbeat_frame(plan, now);
        (
            plan,
            start,
            hb,
            mac::frame(&Packet::Heartbeat(hb), channel, preamble),
        )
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
        let (hb, channel, _) = self.heartbeat();
        let beat = self.radio.beacon.current.map_or(Beat::Slot, |(_, b)| b);
        if busy {
            self.radio.beacon.busy_checks += 1;
            let checks = self.radio.beacon.busy_checks;
            match mac::check_again(checks, &mut self.rng, now) {
                Some(at) => self.radio.beacon.ready_at = at,
                None => {
                    emit(Action::Trace(Trace::HeartbeatSkipped {
                        channel,
                        slot: beat == Beat::Slot && !self.sleepy(),
                    }));
                    self.heartbeat_done(now, false);
                }
            }
            return;
        }
        if !hb.sleepy && !hb.ping && self.slots().is_none() {
            // A relay whose slots ceased to be known while it waited, as
            // when it lost its place: it could not tell them.
            self.heartbeat_done(now, false);
            return;
        }
        let (plan, start, hb, f) = self.heartbeat_going(now);
        if !self.heartbeat_paid(mac::airtime(&f), now, emit) {
            self.radio.beacon.busy_checks = 0;
            return;
        }
        let channel = f.channel;
        match beat {
            Beat::Change => emit(Action::Trace(Trace::Changed)),
            Beat::Answer(_) | Beat::PingAnswer(_) => emit(Action::Trace(Trace::Answer)),
            Beat::Burst => emit(Action::Trace(Trace::Burst)),
            _ => {}
        }
        if hb.section.is_some() {
            self.section_sent(now, channel);
        }
        if let (Beat::Burst, Burst::Going { sent, .. }) = (beat, &mut self.radio.beacon.ping.burst)
        {
            *sent = now;
        }
        if let Some(slot) = plan.slot {
            self.radio.beacon.sending = Some(SlotSent {
                on_time: plan.timing.is_none(),
            });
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

    /// The heartbeat went out, or was skipped (spec "Heartbeat"). The slot
    /// heartbeat, or one that became it, passes its slot, gone or not, and
    /// one that became it does what it was for too.
    pub(super) fn heartbeat_done(&mut self, now: Instant, sent: bool) {
        self.radio.beacon.busy_checks = 0;
        let sending = self.radio.beacon.sending.take();
        let Some((channel, beat)) = self.radio.beacon.current.take() else {
            return;
        };
        match beat {
            Beat::Tell => self.radio.beacon.tell.done(channel),
            Beat::PingAnswer(_) => {
                self.radio.beacon.ping.answer = None;
                if sent {
                    let interval = heartbeat_interval(self.id, &self.config);
                    self.radio.beacon.ping.answer_from = now + interval;
                }
            }
            Beat::Answer(id) => self.neighbours.answer_sent(id, now, FADE_RETRY),
            Beat::Reach => {
                if let Some(r) = &mut self.radio.beacon.reach {
                    r.left &= !channel_bit(channel);
                }
            }
            Beat::Change => {
                // A sleepy node's heartbeat on its anchor's channel is a
                // beat to whoever hears it: its window follows (spec "Beats").
                if sent && self.anchored_sleepy() && channel == self.home {
                    self.awake_until(now + self.heard.params().awake);
                }
            }
            Beat::Burst => self.burst_sent(channel, sent, now),
            // A sleepy node turned relay meanwhile heartbeats by its slots.
            Beat::Sleepy if self.sleepy() => {
                // The next beat takes its anchorless neighbours' channels
                // afresh.
                self.radio.beacon.reach = None;
                if sent && self.anchored_sleepy() {
                    // The window after its beat (spec "Delivery").
                    self.awake_until(now + self.heard.params().awake);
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
        if self.sleepy() || (sending.is_none() && !(beat == Beat::Slot && due)) {
            return;
        }
        if let Some(s) = sending.filter(|_| sent && channel == self.home && !self.burst_runs(now)) {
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
        let mut next = b.next_at + interval;
        b.rotation = b.rotation.next();
        while next <= now {
            next += interval;
            b.rotation = b.rotation.next();
        }
        b.next_at = next;
    }

    /// A heartbeat of the burst went out, or was skipped. After the last,
    /// on the home channel, the burst runs until its answers are in, and a
    /// relay with no slots begins them a heartbeat interval after it. A
    /// sleepy node's heartbeat on its home is a beat, with its window, and
    /// stands for a beat that is due (spec "Heartbeat", "Beats").
    fn burst_sent(&mut self, channel: Channel, sent: bool, now: Instant) {
        // Of a burst that ended while it went.
        let Burst::Going {
            left,
            began,
            sent: last,
            marks,
        } = self.radio.beacon.ping.burst
        else {
            return;
        };
        let left = left - 1;
        let at = if sent { last } else { now };
        self.radio.beacon.ping.burst = match left {
            0 => Burst::Running {
                began,
                last: at,
                ends: now + burst_tail(&self.config),
            },
            _ => Burst::Going {
                left,
                began,
                sent: last,
                marks,
            },
        };
        if left == 0 && marks.slots_wait {
            self.radio.beacon.next_at = at + heartbeat_interval(self.id, &self.config);
        }
        if left == 0 && sent && channel == self.home && marks.says_change {
            self.radio.beacon.change = None;
        }
        if sent && channel == self.home && self.anchored_sleepy() {
            self.awake_until(now + self.heard.params().awake);
            if self.radio.beacon.next_at <= now {
                self.radio.beacon.next_at = now + self.beat_interval();
            }
        }
    }

    /// A ping was heard from `id`, which listens on `home`: the answer is
    /// owed at a random time in the window after it, unless it would come
    /// within a heartbeat interval of the last answer (spec "Heartbeat",
    /// answers).
    fn pinged(&mut self, id: NodeId, home: Channel, now: Instant) {
        let (from, to) = ANSWER_WINDOW;
        let at = now + self.rng.duration(from, to);
        let p = &mut self.radio.beacon.ping;
        if at < p.answer_from {
            return;
        }
        if p.answer.is_none_or(|(_, _, t)| at < t) {
            p.answer = Some((id, home, at));
        }
    }

    /// A heartbeat heard, `len` bytes with its section
    /// (spec "Neighbour table", "Delivery", "Relay choice").
    pub(super) fn heard(
        &mut self,
        hb: Heartbeat,
        len: usize,
        rssi: i16,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        if hb.id == self.id {
            return;
        }
        // Rebuilt near the position the node works by, which with an
        // anchor is within reach of every node it hears (spec "Beats").
        let position = hb.position(self.address());
        // A fixed relay's averaged RSSI before this heartbeat, for a relay
        // that watches its radio for a sign that it moves (`relay/gps.rs`).
        let average = self
            .watches()
            .then(|| self.neighbours.get(hb.id))
            .flatten()
            .filter(|n| n.holds_mail() && !hb.sleepy && !hb.carried)
            .map(|n| n.rssi);
        let heard = self.neighbours.heard(&hb, position, rssi, &self.plane, now);
        if let Some(a) = average {
            let rotation = self.config.numbers.boot_listen;
            self.surprise(rssi as f32 - a, rotation, now, emit);
        }
        // When it started; a relay's heartbeat, but a burst's, has the
        // ordinary preamble's start, whatever its preamble (spec
        // "Heartbeat", slots).
        let started = now - heartbeat_airtime(&hb, len);
        if hb.ping {
            if self.listens() {
                // Its next slot heartbeat times its slots again
                // (spec "Heartbeat").
                self.neighbours.burst_heard(hb.id);
            }
            if !self.sleepy() {
                self.pinged(hb.id, hb.home, now);
            }
        } else if hb.sleepy {
            // A sleepy node has no slots: its last beat times the answers
            // to it and its rotations (spec "Sleepy nodes alone", "Beats").
            self.neighbours.beat_heard(hb.id, self.home, started);
        } else {
            // Its slot on this channel was its timing before its start, or
            // up to a unit more (spec "Heartbeat", slots).
            let since = TIMING_UNIT.mul(u64::from(hb.timing.unwrap_or(0)));
            let interval = heartbeat_interval(hb.id, &self.config);
            self.neighbours
                .slot_heard(hb.id, self.home, started, since, interval);
        }
        if let Some(slot) = heard.new_occupant() {
            self.records.slot_reoccupied(slot);
            self.queue.slot_reoccupied(slot);
            if let (Some(ends), false) = (self.stage.boot_ends(), hb.sleepy) {
                // A relay learned in the first rotation: the application
                // shows it.
                emit(Action::App(AppEvent::Boot {
                    relays: self.relays_known(now),
                    ends: Some(ends),
                }));
            }
        }
        if hb.sleepy {
            // A burst's heartbeat is a beat only on the sender's home
            // channel (spec "Beats").
            let beat = !hb.anchorless && (!hb.ping || hb.home == self.home);
            if !self.sleepy() && beat && self.heard.heard(hb.id, hb.home, now) {
                self.deliver_now(hb.id, now);
            }
            if self.anchor().is_some_and(|a| a.id == hb.id) && self.chooses(now) {
                // Its anchor turned sleepy (`relay/power.rs`).
                self.reconsider_anchor(now, emit);
            }
            return;
        }
        if !self.sleepy() && !hb.leaving {
            self.heard_as_relay(hb.id, hb.home);
        }
        if self.sleepy() && self.booting() && !hb.carried && self.chooses(now) {
            // The first fixed relay ends the first rotation, which chooses
            // a home for a node that hears none; one that bursts chooses
            // once the burst has run (spec "Channel at boot", "Relay choice").
            self.finish_boot(now, emit);
        }
        // Its watch, its misses and its check go by the anchor's
        // heartbeats that time its slots, timed on the channel heard before
        // the node follows a move (spec "Relay choice").
        if !hb.ping && self.anchor().is_some_and(|a| a.id == hb.id) {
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
            // A run of pieces follows only a slot heartbeat on time (spec
            // "Updates over the mesh").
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
        if !n.slotted || !n.relay() {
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
