//! Where the receiver is and what it is doing, as far as the driver knows.
//!
//! [`Receiver`] holds no radio: the driver asks it what to do, does it on
//! the radio, and tells it what came of it. So each transition is a plain
//! method a test can call.

use bark_proto::radio::Channel;
use bark_proto::{Action, Instant};

use crate::{Kept, KEPT_FOR, MAX_AIRTIME, RSSI_DWELL};

/// A reading of a channel and when it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) channel: Channel,
    pub(crate) dbm: i16,
    pub(crate) at: Instant,
}

/// How the receiver is to be started ([`Receiver::start_needed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    /// Duty-cycled (`Radio::sniff`).
    Sniff,
    /// Listening, started again even where it listens already
    /// (`Radio::listen_afresh`).
    Afresh,
    /// Listening, left running where it listens already (`Radio::listen`).
    Listen,
}

/// Where to start the receiver and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Start {
    pub(crate) channel: Channel,
    pub(crate) how: How,
}

/// What the core wants of the receiver, and what the radio is doing.
///
/// Wanted: a resting channel ([`Receiver::rest_on`]) and, until an instant,
/// leave to receive there duty-cycled ([`Receiver::let_sniff`]). Done: the
/// channel the radio listens on, whether duty-cycled, a packet under way,
/// a receiver to start again, the last start and the reading a dwell after
/// it.
///
/// Invariants, checked in a debug build after every change:
/// - The radio receives duty-cycled only where it listens.
/// - A reading is due only while the radio listens without duty-cycling,
///   and [`RSSI_DWELL`] after the last start.
///
/// A packet under way and a restart owed may outlive the channel they were
/// seen on, as a radio may report while the driver takes it as nowhere: the
/// packet then ends at the next start, and the restart makes a listening
/// start afresh.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Receiver {
    /// Where the core wants the radio to listen.
    resting: Option<Channel>,
    /// Until when the core lets the radio receive duty-cycled
    /// (`Action::Sniff`).
    sniff_until: Option<Instant>,
    /// Where the radio listens; `None` during an excursion and after a
    /// failure, until the next step puts it back.
    listening: Option<Channel>,
    /// The radio receives duty-cycled on `listening`.
    sniffing: bool,
    /// When a packet began on `listening` that has not yet ended.
    receiving: Option<Instant>,
    /// A reception failed where the radio listens, so its receiver is
    /// started again (`docs/core-interface.md`, "Radio", rule 12).
    restart: bool,
    /// Where and when the receiver last started, as far as the driver
    /// knows.
    started: Option<(Channel, Instant)>,
    /// When the reading of the receiver's last start falls due,
    /// [`RSSI_DWELL`] after it; `None` once taken or once the radio left.
    keep_at: Option<Instant>,
    /// The latest reading taken [`RSSI_DWELL`] after a start, not yet
    /// handed to the core.
    kept: Option<Reading>,
}

impl Receiver {
    /// The core sets the resting channel (`Action::Listen`); a sniff it
    /// allowed ends with it.
    pub(crate) fn rest_on(&mut self, channel: Channel) {
        self.resting = Some(channel);
        self.sniff_until = None;
    }

    /// The core lets the radio receive duty-cycled until `until`
    /// (`Action::Sniff`); one already over lets nothing.
    pub(crate) fn let_sniff(&mut self, until: Instant, now: Instant) {
        self.sniff_until = Some(until).filter(|&t| t > now);
    }

    /// The core asked for an excursion: a sniff it allowed ends.
    pub(crate) fn excursion_asked(&mut self) {
        self.sniff_until = None;
    }

    /// Where the radio listens, if anywhere.
    pub(crate) fn listening(&self) -> Option<Channel> {
        self.listening
    }

    /// How to start the receiver to put the radio where the core wants it:
    /// on the resting channel, duty-cycled until the sniff's end, else
    /// listening; `None` if it is there already, or `free` is false (an
    /// excursion waits). A sniff over at `now` ends here.
    pub(crate) fn start_needed(&mut self, now: Instant, free: bool) -> Option<Start> {
        if self.sniff_until.is_some_and(|t| t <= now) {
            self.sniff_until = None;
        }
        let channel = self.resting.filter(|_| free)?;
        let sniff = self.sniff_until.is_some();
        if self.listening == Some(channel) {
            // A switch waits for a packet under way, as a check does
            // (`docs/core-interface.md`, "Radio", rule 8), for at most one
            // longest frame. One that outlasts that has failed unreported.
            let arriving = self.receiving.is_some_and(|t| now < t + MAX_AIRTIME);
            self.restart |= self.receiving.is_some() && !arriving;
            if (self.sniffing == sniff || arriving) && !self.restart {
                return None;
            }
        }
        let how = match (sniff, self.restart) {
            (true, _) => How::Sniff,
            (false, true) => How::Afresh,
            (false, false) => How::Listen,
        };
        self.restart = false;
        Some(Start { channel, how })
    }

    /// The radio did `start`, and its receiver started at `began`, or was
    /// listening there already if `None`.
    pub(crate) fn started(&mut self, start: Start, began: Option<Instant>) {
        let sniff = start.how == How::Sniff;
        self.listening = Some(start.channel);
        self.sniffing = sniff;
        self.receiving = None;
        self.restart = false;
        if let Some(at) = began {
            self.started = Some((start.channel, at));
            // A duty-cycled radio reads no RSSI.
            self.keep_at = (!sniff).then_some(at + RSSI_DWELL);
        }
        self.check();
    }

    /// The receiver was started on `channel` at `at` for a reading of it
    /// now, which the driver takes itself.
    pub(crate) fn started_for_reading(&mut self, channel: Channel, at: Instant) {
        debug_assert!(self.listening.is_none(), "the radio left first");
        self.listening = Some(channel);
        self.started = Some((channel, at));
        self.check();
    }

    /// The radio has left its channel, or what it does is unknown.
    pub(crate) fn left(&mut self) {
        self.listening = None;
        self.sniffing = false;
        self.receiving = None;
        self.restart = false;
        self.keep_at = None;
    }

    /// The radio saw a packet begin at `now`; one already under way keeps
    /// its start.
    pub(crate) fn packet_began(&mut self, now: Instant) {
        self.receiving.get_or_insert(now);
        self.check();
    }

    /// The radio reported something other than a packet beginning: a
    /// packet ended, `failed` if it gave no frame, or nothing.
    pub(crate) fn packet_ended(&mut self, failed: bool) {
        self.receiving = None;
        if self.sniffing {
            // A packet, or a failed one, ends duty-cycled receive, and
            // after anything else the radio may have been woken out of
            // it; the next start begins it again.
            self.listening = None;
            self.sniffing = false;
        } else if failed {
            self.restart = true;
        }
        self.check();
    }

    /// When the radio's setting next changes without the core: the end of
    /// the sniff, or of the longest packet, which holds the sniff's end back
    /// and after which the receiver starts again. `None` if `free` is false
    /// (an excursion waits).
    pub(crate) fn due(&self, free: bool) -> Option<Instant> {
        if self.resting.is_none() || !free {
            return None;
        }
        match self.receiving {
            Some(t) => Some(t + MAX_AIRTIME),
            None => self.sniff_until,
        }
    }

    /// When the reading of the receiver's last start falls due, if it is
    /// still to be taken.
    pub(crate) fn reading_due(&self) -> Option<Instant> {
        self.keep_at
    }

    /// The channel to read now for the reading of the receiver's last
    /// start, if it is due; it is then no longer due. Not inside a packet,
    /// which the reading would take for the channel's level: the reading
    /// before stands.
    pub(crate) fn reading_to_take(&mut self, now: Instant) -> Option<Channel> {
        if self.keep_at.is_none_or(|t| now < t) {
            return None;
        }
        self.keep_at = None;
        let (channel, _) = self.started?;
        self.receiving.is_none().then_some(channel)
    }

    /// Keep `reading`, taken as [`Self::reading_to_take`] asked.
    pub(crate) fn keep(&mut self, reading: Reading) {
        self.kept = Some(reading);
    }

    /// The reading kept for `c` that a reading of it now is given: while
    /// the radio listens there, not duty-cycled, as a duty-cycled one
    /// keeps none, and for at most [`KEPT_FOR`].
    fn kept_for(&self, c: Channel, now: Instant) -> Option<Reading> {
        let listens = self.listening == Some(c) && !self.sniffing;
        self.kept
            .filter(|k| listens && k.channel == c && now.since(k.at) < KEPT_FOR)
    }

    /// Hand over the reading kept for `c` (see [`Self::kept_for`]), with
    /// how it was kept; it answers one reading only.
    pub(crate) fn hand_kept(&mut self, c: Channel, now: Instant) -> Option<(i16, Kept)> {
        let k = self.kept_for(c, now)?;
        self.kept = None;
        let running = self
            .started
            .filter(|&(s, _)| s == c)
            .map(|(_, t)| now.since(t));
        let age = now.since(k.at);
        Some((k.dbm, Kept { age, running }))
    }

    /// Whether `action` is a reading that waits for the one the receiver's
    /// start is about to give, rather than start the receiver again.
    pub(crate) fn awaits_reading(&self, action: &Action, now: Instant) -> bool {
        let Action::Rssi(c) = *action else {
            return false;
        };
        self.keep_at.is_some()
            && self.started.is_some_and(|(s, _)| s == c)
            && self.kept_for(c, now).is_none()
    }

    /// Whether `action` takes the radio off its channel while a packet is
    /// under way, and so would cut it short (spec "Busy estimate").
    pub(crate) fn would_cut(&self, action: &Action, now: Instant) -> bool {
        let leaves = match action {
            Action::Lbt(_) => true,
            Action::Rssi(c) => self.kept_for(*c, now).is_none(),
            _ => false,
        };
        leaves && self.receiving.is_some()
    }

    /// The invariants of the type's doc comment.
    fn check(&self) {
        let listens = self.listening.is_some();
        debug_assert!(listens || !self.sniffing, "sniffing nowhere");
        debug_assert!(
            self.keep_at.is_none()
                || (listens
                    && !self.sniffing
                    && self.keep_at == self.started.map(|(_, t)| t + RSSI_DWELL)),
            "a reading due with no start to take it of"
        );
    }
}
