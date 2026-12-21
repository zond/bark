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

#[cfg(test)]
mod tests {
    use super::*;
    use bark_proto::Duration;

    fn ch(i: u8) -> Channel {
        Channel::new(i).unwrap()
    }

    fn at(ms: u64) -> Instant {
        Instant::ZERO + Duration::from_millis(ms)
    }

    /// A receiver the core rests on channel 1, started there listening at
    /// 0 ms.
    fn listening() -> Receiver {
        let mut r = Receiver::default();
        r.rest_on(ch(1));
        let start = r.start_needed(at(0), true).unwrap();
        assert_eq!(start.how, How::Listen);
        r.started(start, Some(at(0)));
        r
    }

    #[test]
    fn nothing_to_start_until_the_core_rests_it() {
        let mut r = Receiver::default();
        assert_eq!(r.start_needed(at(0), true), None);
        assert_eq!(r.due(true), None);
        r.rest_on(ch(1));
        let want = Start {
            channel: ch(1),
            how: How::Listen,
        };
        assert_eq!(r.start_needed(at(0), true), Some(want));
    }

    #[test]
    fn nothing_starts_while_an_excursion_waits() {
        let mut r = Receiver::default();
        r.rest_on(ch(1));
        assert_eq!(r.start_needed(at(0), false), None);
        assert_eq!(r.due(false), None);
    }

    #[test]
    fn a_start_sets_where_it_listens_and_the_reading_due() {
        let r = listening();
        assert_eq!(r.listening(), Some(ch(1)));
        assert_eq!(r.reading_due(), Some(at(0) + RSSI_DWELL));
    }

    #[test]
    fn where_it_listens_already_nothing_starts() {
        let mut r = listening();
        assert_eq!(r.start_needed(at(5), true), None);
    }

    #[test]
    fn a_new_resting_channel_is_started() {
        let mut r = listening();
        r.rest_on(ch(2));
        let start = r.start_needed(at(5), true).unwrap();
        assert_eq!((start.channel, start.how), (ch(2), How::Listen));
    }

    #[test]
    fn a_start_on_a_receiver_running_already_keeps_the_last_start() {
        let mut r = listening();
        r.rest_on(ch(2));
        let start = r.start_needed(at(5), true).unwrap();
        r.started(start, None);
        assert_eq!(r.listening(), Some(ch(2)));
        assert_eq!(r.started, Some((ch(1), at(0))));
        assert_eq!(r.reading_due(), Some(at(0) + RSSI_DWELL));
    }

    #[test]
    fn a_sniff_is_started_and_reads_nothing() {
        let mut r = listening();
        r.let_sniff(at(100), at(5));
        assert_eq!(r.due(true), Some(at(100)));
        let start = r.start_needed(at(5), true).unwrap();
        assert_eq!(start.how, How::Sniff);
        r.started(start, Some(at(5)));
        assert_eq!(r.reading_due(), None);
        assert_eq!(r.start_needed(at(6), true), None);
    }

    #[test]
    fn a_sniff_over_already_lets_nothing() {
        let mut r = listening();
        r.let_sniff(at(5), at(5));
        assert_eq!(r.due(true), None);
        assert_eq!(r.start_needed(at(5), true), None);
    }

    #[test]
    fn a_sniff_ends_at_its_end_and_listening_follows() {
        let mut r = listening();
        r.let_sniff(at(100), at(5));
        let start = r.start_needed(at(5), true).unwrap();
        r.started(start, Some(at(5)));
        let start = r.start_needed(at(100), true).unwrap();
        assert_eq!(start.how, How::Listen);
        assert_eq!(r.due(true), None);
    }

    #[test]
    fn a_new_resting_channel_or_an_excursion_ends_a_sniff() {
        let mut r = listening();
        r.let_sniff(at(100), at(5));
        r.rest_on(ch(1));
        assert_eq!(r.due(true), None);
        r.let_sniff(at(100), at(5));
        r.excursion_asked();
        assert_eq!(r.due(true), None);
    }

    #[test]
    fn a_packet_ending_a_sniff_leaves_the_channel_for_a_new_sniff() {
        let mut r = listening();
        r.let_sniff(at(100), at(5));
        let start = r.start_needed(at(5), true).unwrap();
        r.started(start, Some(at(5)));
        r.packet_began(at(10));
        r.packet_ended(false);
        assert_eq!(r.listening(), None);
        assert_eq!(r.start_needed(at(20), true).unwrap().how, How::Sniff);
    }

    #[test]
    fn a_switch_waits_for_a_packet_under_way() {
        let mut r = listening();
        r.packet_began(at(10));
        r.packet_began(at(20));
        let end = at(10) + MAX_AIRTIME;
        r.let_sniff(at(5000), at(15));
        assert_eq!(r.due(true), Some(end));
        assert_eq!(r.start_needed(at(15), true), None);
        // One that outlasts the longest frame failed unreported.
        let start = r.start_needed(end, true).unwrap();
        assert_eq!(start.how, How::Sniff);
    }

    #[test]
    fn a_packet_that_outlasts_the_longest_frame_restarts_the_receiver() {
        let mut r = listening();
        r.packet_began(at(10));
        let start = r.start_needed(at(10) + MAX_AIRTIME, true).unwrap();
        assert_eq!(start.how, How::Afresh);
        r.started(start, Some(at(10) + MAX_AIRTIME));
        assert_eq!(r.due(true), None);
        assert_eq!(r.start_needed(at(10) + MAX_AIRTIME, true), None);
    }

    #[test]
    fn a_failed_reception_restarts_the_receiver_once() {
        let mut r = listening();
        r.packet_began(at(10));
        r.packet_ended(true);
        let start = r.start_needed(at(20), true).unwrap();
        assert_eq!(start.how, How::Afresh);
        r.started(start, Some(at(20)));
        assert_eq!(r.start_needed(at(21), true), None);
    }

    #[test]
    fn a_frame_received_restarts_nothing() {
        let mut r = listening();
        r.packet_began(at(10));
        r.packet_ended(false);
        assert_eq!(r.start_needed(at(20), true), None);
    }

    #[test]
    fn leaving_forgets_the_packet_the_restart_and_the_reading_due() {
        let mut r = listening();
        r.packet_began(at(10));
        r.packet_ended(true);
        r.left();
        assert_eq!(r.listening(), None);
        assert_eq!(r.reading_due(), None);
        assert_eq!(r.start_needed(at(20), true).unwrap().how, How::Listen);
    }

    #[test]
    fn a_restart_owed_where_it_listens_nowhere_starts_afresh() {
        let mut r = Receiver::default();
        r.packet_ended(true);
        r.rest_on(ch(1));
        assert_eq!(r.start_needed(at(0), true).unwrap().how, How::Afresh);
    }

    #[test]
    fn the_reading_is_taken_once_at_its_time() {
        let mut r = listening();
        let due = at(0) + RSSI_DWELL;
        assert_eq!(r.reading_to_take(at(0)), None);
        assert_eq!(r.reading_due(), Some(due));
        assert_eq!(r.reading_to_take(due), Some(ch(1)));
        assert_eq!(r.reading_due(), None);
        assert_eq!(r.reading_to_take(due), None);
    }

    #[test]
    fn no_reading_is_taken_inside_a_packet() {
        let mut r = listening();
        r.packet_began(at(0));
        assert_eq!(r.reading_to_take(at(0) + RSSI_DWELL), None);
        assert_eq!(r.reading_due(), None);
    }

    #[test]
    fn a_kept_reading_answers_one_reading_where_it_listens() {
        let mut r = listening();
        let c = r.reading_to_take(at(0) + RSSI_DWELL).unwrap();
        let reading = Reading {
            channel: c,
            dbm: -100,
            at: at(0) + RSSI_DWELL,
        };
        r.keep(reading);
        assert_eq!(r.hand_kept(ch(2), at(50)), None);
        let want = Kept {
            age: at(50).since(reading.at),
            running: Some(at(50).since(at(0))),
        };
        assert_eq!(r.hand_kept(ch(1), at(50)), Some((-100, want)));
        assert_eq!(r.hand_kept(ch(1), at(50)), None);
    }

    #[test]
    fn a_kept_reading_stands_neither_for_long_nor_duty_cycled_nor_away() {
        let keep = |r: &mut Receiver| {
            r.keep(Reading {
                channel: ch(1),
                dbm: -100,
                at: at(0),
            })
        };
        let mut r = listening();
        keep(&mut r);
        assert_eq!(r.hand_kept(ch(1), at(0) + KEPT_FOR), None);
        let mut r = listening();
        keep(&mut r);
        r.left();
        assert_eq!(r.hand_kept(ch(1), at(1)), None);
        let mut r = listening();
        keep(&mut r);
        r.let_sniff(at(100), at(0));
        let start = r.start_needed(at(0), true).unwrap();
        r.started(start, Some(at(0)));
        assert_eq!(r.hand_kept(ch(1), at(1)), None);
    }

    #[test]
    fn a_reading_waits_for_the_one_a_start_is_about_to_give() {
        let mut r = listening();
        assert!(r.awaits_reading(&Action::Rssi(ch(1)), at(1)));
        assert!(!r.awaits_reading(&Action::Rssi(ch(2)), at(1)));
        assert!(!r.awaits_reading(&Action::Lbt(ch(1)), at(1)));
        let due = at(0) + RSSI_DWELL;
        let c = r.reading_to_take(due).unwrap();
        r.keep(Reading {
            channel: c,
            dbm: -100,
            at: due,
        });
        assert!(!r.awaits_reading(&Action::Rssi(ch(1)), due));
    }

    #[test]
    fn only_a_check_that_leaves_the_channel_cuts_a_packet_short() {
        let mut r = listening();
        assert!(!r.would_cut(&Action::Lbt(ch(1)), at(1)));
        r.packet_began(at(1));
        assert!(r.would_cut(&Action::Lbt(ch(1)), at(2)));
        assert!(r.would_cut(&Action::Rssi(ch(1)), at(2)));
        r.keep(Reading {
            channel: ch(1),
            dbm: -100,
            at: at(0),
        });
        assert!(!r.would_cut(&Action::Rssi(ch(1)), at(2)));
        assert!(r.would_cut(&Action::Rssi(ch(2)), at(2)));
    }

    #[test]
    fn a_start_for_a_reading_listens_there_with_none_due() {
        let mut r = listening();
        r.left();
        r.started_for_reading(ch(3), at(7));
        assert_eq!(r.listening(), Some(ch(3)));
        assert_eq!(r.started, Some((ch(3), at(7))));
        assert_eq!(r.reading_due(), None);
    }
}
