//! Forwarding (spec "Forwarding"): what a node does with a DATA addressed
//! to it, and the hand-overs of its send queue.
//!
//! First the types a received DATA is judged by, and three pure functions
//! that say where a queued entry stands after a failed hand-over
//! (`failure`), a refused one (`refusal`) and a routing (`way`), with
//! their table tests at the end of the file. Then the node's methods, in
//! sections:
//!
//! - the send queue's bookkeeping: the hand-over in flight, the wait a
//!   refusal tells, the gate and admission (spec "Send queue", "Bans");
//! - the owner and the next hop (spec "Owner", "Next hop");
//! - receiving DATA, judged when it arrives and checked again when its
//!   take is final, and messages that enter the send queue from the
//!   delivery queue (spec "Receiving DATA", "The ACK", "Delivery queue");
//! - the application's own message (spec "Addresses", "Receiving DATA");
//! - the hand-over: routing an entry, stamping its count, and what an
//!   answer or a silence makes of it (spec "Hand-over", "Hop count",
//!   "Return to parent", "Overload waits");
//! - the owed reply (spec "The ACK") and the timers.
//!
//! The radio steps of one hand-over are in `node/transfer.rs`, the
//! queue's order in `tables/send_queue.rs`, and delivery to sleepy nodes
//! in `relay/delivery.rs`.

use super::{Job, Node};
use crate::event::{
    Action, AppEvent, Delivery, DropReason, Frame, Reboot, Refused, Trace, Why, MAX_FRAME,
};
use crate::geo::{LocalPlane, Point};
use crate::ids::{MsgId, NodeId};
use crate::node::transfer::{Check, Flight, HandOver, Missed, Owed, Promised, Take};
use crate::node::Rng;
use crate::node::FADE_RETRY;
use crate::node::{heartbeat_interval, mac, OWNER_RADIUS_M};
use crate::position::Position;
use crate::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS};
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::tables::budget::{
    told, told_up, wait_units, ACK_AIRTIME, BAN, HEARTBEAT_RESERVE, LONGEST_TOLD, REPLY_RESERVE,
};
use crate::tables::delivery::{Holds, Pushed, Queued};
use crate::tables::neighbours::{Neighbour, Neighbours};
use crate::tables::records::{Record, HELD};
use crate::tables::send_queue::{Kind, Message, Outgoing, State, ENTRIES, HOP_WAIT, SEND_QUEUE};
use crate::time::{earlier, Duration, Instant, Mark};
use crate::wire::{
    data_header_len, Ack, Data, Hops, NoticeKind, Outcome, Packet, MAX_HOPS, MAX_PAYLOAD,
};

/// What a received DATA packet is (spec "Receiving DATA").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    /// Case 2: no record.
    New,
    /// Cases 1, 3 and 4: ACK only.
    AckOnly,
    /// Case 5: it goes on with this relay's own search.
    Search,
    /// Case 6: answered seen; the copy stays with its sender.
    Seen,
}

/// What a received DATA is to this relay (spec "Receiving DATA").
#[derive(Clone, Copy, Debug)]
struct Arrival {
    case: Case,
    slot: Option<usize>,
    /// A copy of a message with a record here, other than its last packet
    /// again.
    copy: bool,
    /// From a node that has the message from this relay: a return.
    returned: bool,
    /// This relay owns the destination.
    owner: bool,
    /// A sleepy node's own message, count 0: fresh work, which comes back
    /// to that node if its search finds nothing (spec "Hop count").
    fresh: bool,
}

impl Arrival {
    /// Whether the packet is work: sent on or delivered (cases 2 and 5).
    fn acts(&self) -> bool {
        matches!(self.case, Case::New | Case::Search)
    }
}

/// How a frame admitted to the send queue stands (`Node::admit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Taking {
    /// Offered, not yet taken: this relay spends this first, the ACK that
    /// takes it or nothing, and it may be refused for want of budget.
    Offered(Duration),
    /// Taken already: no want of budget turns it away.
    Taken,
}

/// A frame addressed to this node that its ACK answers (spec "The ACK"):
/// what it is of, its sender and the sender's home channel, where the ACK
/// goes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Offer {
    pub(super) id: MsgId,
    pub(super) from: NodeId,
    pub(super) home: Channel,
}

/// Where a packet taken goes.
#[derive(Clone, Copy, Debug, Default)]
struct Room {
    record_at: Option<usize>,
    /// The send-queue place of one to send on; 0 the regular room.
    place: u8,
    /// Where one to send on is routed, as [`Outgoing::toward`] says it.
    toward: u8,
    /// The place it holds until its ACK has gone: the regular room for one
    /// to send on, the delivery queue for a message for another node.
    holds: Option<Promised>,
    /// The regular room is full, and the oldest notice waiting there gives
    /// it its place (spec "Notices", Giving its place).
    gives: bool,
}

/// Whether a DATA is taken, decided when it arrives (spec "Receiving DATA").
#[derive(Clone, Copy, Debug)]
struct Verdict {
    arrival: Arrival,
    refusal: Option<Refused>,
    /// Its way on, for a refusal's place in that way's line.
    way: Option<NodeId>,
    /// The rest of the ban on its way on, for the wait a refusal tells.
    pushback: Duration,
    /// What the gate found on its way on.
    gate: Option<Gate>,
    /// Where it goes, taken with work to do.
    room: Option<Room>,
}

/// What the gate finds on a message's way on (spec "Send queue").
#[derive(Clone, Copy, Debug)]
pub(super) struct Gate {
    /// How long the messages queued here for the way take to go: the
    /// message's wait here before its hand-over.
    queue: Duration,
    /// When the longest waiting of them began to wait for the way.
    oldest: Option<Instant>,
    /// The wait passes [`HOP_WAIT`] and one of them has come as far or
    /// farther: the message is refused.
    over: bool,
}

/// Where an entry whose hand-over failed stands (spec "Hand-over").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    /// A sleepy node's own message, handed to its anchor.
    OwnAtAnchor,
    Forward,
    /// A return whose parent is a neighbour not demoted.
    Return,
    /// A return whose parent is demoted or gone.
    ReturnWithoutParent,
    /// A delivery in its node's window.
    Deliver,
    /// A delivery whether or not its node is in a window.
    Direct,
}

/// Where an entry of `kind` stands once its hand-over failed:
/// `own_at_anchor`, a sleepy node's own message at its anchor; `gone`, its
/// receiver is demoted or no longer in the neighbour table.
fn failure(kind: Kind, own_at_anchor: bool, gone: bool) -> Failure {
    match kind {
        Kind::Deliver => Failure::Deliver,
        Kind::Direct => Failure::Direct,
        _ if own_at_anchor => Failure::OwnAtAnchor,
        Kind::Forward => Failure::Forward,
        Kind::Return if gone => Failure::ReturnWithoutParent,
        Kind::Return => Failure::Return,
    }
}

/// What a refusal of its hand-over makes of an entry (spec "Bans").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    /// Waits in the delivery queue for its refuser, which is leaving the
    /// air and where it may end.
    WaitsForRefuser,
    /// A sleepy node's own message, given back to its application.
    GivenBack,
    /// A forward or a return, which goes round its refuser.
    GoesRound,
    /// A notice, whose one candidate is its parent: it waits.
    WaitsForParent,
    /// A delivery, which has no other receiver: it waits.
    Waits,
}

/// What a refusal makes of an entry of `kind`: `waits_for_refuser`, its
/// refuser is leaving the air where it may end and the delivery queue
/// has a place; `sleepy_own`, a sleepy node's own message; `notice`, a
/// notice.
fn refusal(kind: Kind, waits_for_refuser: bool, sleepy_own: bool, notice: bool) -> Refusal {
    match kind {
        Kind::Deliver | Kind::Direct => Refusal::Waits,
        _ if notice => Refusal::WaitsForParent,
        _ if waits_for_refuser => Refusal::WaitsForRefuser,
        Kind::Forward if sleepy_own => Refusal::GivenBack,
        Kind::Forward | Kind::Return => Refusal::GoesRound,
    }
}

/// Where routing sends a queued forward now: `N` its next hop, `P` its
/// parent (spec "Next hop", "Return to parent").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way<N, P> {
    /// It ends here.
    EndsHere,
    /// It ends here, the application's own message, with no place here
    /// yet: set aside until there is.
    SetAside,
    /// Its next hop, or its parent, is banned until then.
    Banned(Instant),
    /// To its next hop.
    Next(N),
    /// It waits where its search began until then, with no neighbour to
    /// take it (spec "Sleepy nodes").
    WaitsUntil(Instant),
    /// Back to its parent.
    Parent(P),
    /// No candidate is left and it has no parent: its search ends, back
    /// to its application if it has one (spec "Return to parent").
    Exhausted,
}

/// Where routing sends a queued forward at `now`: `ends_here`, this node
/// owns its destination; `room_here`, it has a place here if it ends
/// here; `next`, its next hop and when that one's ban ends; `waits`,
/// until when it waits with no next hop; `parent`, its parent and when
/// that one's ban ends.
fn way<N, P>(
    ends_here: bool,
    room_here: bool,
    next: Option<(N, Instant)>,
    waits: Option<Instant>,
    parent: Option<(P, Instant)>,
    now: Instant,
) -> Way<N, P> {
    if ends_here {
        return match room_here {
            true => Way::EndsHere,
            false => Way::SetAside,
        };
    }
    match (next, waits, parent) {
        (Some((_, ban)), _, _) if ban > now => Way::Banned(ban),
        (Some((n, _)), _, _) => Way::Next(n),
        (None, Some(t), _) => Way::WaitsUntil(t),
        (None, None, Some((_, ban))) if ban > now => Way::Banned(ban),
        (None, None, Some((p, _))) => Way::Parent(p),
        (None, None, None) => Way::Exhausted,
    }
}

/// What became of a forward when it was addressed. Short-lived, so the
/// frame it carries by value costs nothing.
#[allow(clippy::large_enum_variant)]
pub(super) enum Routed {
    /// Addressed: send this frame.
    To(Outgoing),
    /// Dropped or delivered here; it leaves the queue.
    Done,
    /// The application's message, which ends here, waits set aside for a
    /// place in the delivery queue or the inbox.
    Hold,
    /// It waits in its place until then, for a neighbour to be heard.
    Wait(Instant),
    /// Its next hop, or its parent, is banned until then: routed again
    /// once the ban ends.
    Banned(Instant),
}

/// Whether neighbour-table `slot` is tried for the message of `record`:
/// it has the message from this relay, or the queued entry held for it
/// through its demotion (`passed`, spec "Next hop").
fn tried(record: &Record, passed: u64, slot: usize) -> bool {
    record.handed(slot) || passed & (1u64 << slot) != 0
}

/// The live ways on as routing weighs them at `now`, one bit per
/// neighbour-table slot in each mask: worked out once for every message
/// routed in one call, as the pick may route the whole send queue.
#[derive(Clone, Copy)]
struct Ways {
    now: Instant,
    live: u64,
    /// A last resort at `now` (`Node::last_resort`).
    resort: u64,
    /// An anchored sleepy node ([`Neighbour::last_resort`]).
    anchored: u64,
    /// Without margin over the noise floor.
    faint: u64,
    demoted: u64,
    banned: u64,
    leaving: u64,
    /// Holds mail ([`Neighbour::holds_mail`]).
    mail: u64,
    /// Where a sleepy node hands its own message (`Node::first_hop`).
    first: Option<NodeId>,
}

impl Ways {
    fn has(mask: u64, slot: usize) -> bool {
        mask & (1u64 << slot) != 0
    }
}

/// The slots of `mask`, lowest first, as the table lists them.
fn slots(mut mask: u64) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        let slot = mask.trailing_zeros() as usize;
        mask &= mask.wrapping_sub(1);
        (slot < 64).then_some(slot)
    })
}

/// The frame of the owed reply.
fn reply_frame(o: Owed) -> Option<Frame> {
    mac::frame(&Packet::Ack(o.reply()), o.channel, MIN_PREAMBLE_SYMBOLS)
}

/// A full DATA frame with the long preamble, 372.8 ms
/// (spec "Duty-cycled receive and the long preamble"): what a relay must
/// spare to send at once to a sleepy node, as routing does not know the
/// frame's length (spec "Next hop").
const LONG_FRAME: Duration = time_on_air(MAX_FRAME as u8, LONG_PREAMBLE_SYMBOLS);

/// The preamble a DATA to `n` needs (spec "Sleepy nodes").
fn preamble(n: &Neighbour) -> u16 {
    if n.sleepy() {
        LONG_PREAMBLE_SYMBOLS
    } else {
        MIN_PREAMBLE_SYMBOLS
    }
}

/// What forwarding keeps beside the send queue.
#[derive(Clone, Copy, Debug)]
pub(super) struct Forwarding {
    /// The radio side of the current entry's hand-over.
    pub(super) flight: Flight,
    /// The send queue may have room for the delivery queue: a hand-over
    /// ended or the delivery queue changed.
    pub(super) feed_due: bool,
    /// How near the driver is to rebooting into a staged image.
    pub(super) reboot: Reboot,
    /// When the send queue was last looked at with nothing to send: the
    /// earliest end of a wait or a ban that held an entry back.
    pub(super) wake: Option<Instant>,
    /// When the bucket will fit the DATA to a sleepy node the send queue
    /// last had no room for (`relay/delivery.rs`).
    pub(super) feed_at: Option<Instant>,
    /// When queued deliveries are next retried under `sleepy_listens`.
    pub(super) delivery_retry_at: Instant,
    /// The next place in the room's line: a ban after the last place
    /// given to a sender refused here (spec "Bans").
    pub(super) promised: Instant,
}

impl Forwarding {
    pub(super) const IDLE: Forwarding = Forwarding {
        flight: Flight::NONE,
        feed_due: false,
        reboot: Reboot::Off,
        wake: None,
        feed_at: None,
        delivery_retry_at: Instant::ZERO,
        promised: Instant::ZERO,
    };
}

/// What the node keeps of its application: its own message, from when it
/// is taken until its first hop takes it, it takes its place here, or it
/// is dropped; and whether the application takes messages.
#[derive(Clone, Copy, Debug)]
pub(super) struct OwnMessage {
    pub(super) id: Option<MsgId>,
    /// Whether the application takes the messages for this node
    /// (`AppCommand::TakesMessages`); in what the alignment left free.
    pub(super) takes: bool,
    /// While the node is anchorless, the whole second it turned so.
    pub(super) alone_from: Option<Mark>,
    /// Before this the application is not offered a send
    /// (spec "A sleepy node's own message").
    pub(super) retry_at: Instant,
    /// When the application's readiness may change by time alone: the
    /// bucket and bans allow a send, or the last live way on's entry
    /// expires while it would take a message.
    pub(super) app_ready_at: Option<Instant>,
}

impl OwnMessage {
    pub(super) const NONE: OwnMessage = OwnMessage {
        id: None,
        takes: true,
        alone_from: None,
        retry_at: Instant::ZERO,
        app_ready_at: None,
    };
}

impl Node {
    /// The send queue's current entry while its hand-over is under way.
    pub(super) fn in_flight(&self) -> Option<&Outgoing> {
        self.queue.current().filter(|o| o.in_flight())
    }

    pub(super) fn handover_idle(&self) -> bool {
        self.in_flight().is_none()
    }

    /// Whether the hand-over under way listens at home for its ACK.
    pub(super) fn awaiting_ack(&self) -> bool {
        self.in_flight().is_some_and(|o| o.state == State::AwaitAck)
    }

    /// The hand-over of the send queue's current entry, to advance, with
    /// the random source its waits draw from.
    pub(super) fn handover(&mut self) -> Option<(HandOver<'_>, &mut Rng)> {
        let me = self.id;
        let out = self.queue.current_mut()?;
        Some((
            HandOver::of(out, &mut self.forwarding.flight, me),
            &mut self.rng,
        ))
    }

    /// Give the hand-over under way up: its entry is queued again.
    pub(super) fn cancel_handover(&mut self) {
        if let Some((mut h, _)) = self.handover() {
            h.cancel();
        }
    }

    /// The wait a refusal for `reason` asks for (spec "Bans"), never less
    /// than `pushback`, the rest of the way on's ban, so a wait told at the
    /// centre passes back hop by hop toward the origin. Senders refused in
    /// one moment get successive places in a line, so they come back one
    /// after another as the room or the way `way` frees, not all at once.
    /// A place is told rounded up, so its sender does not come back before
    /// it to cost a frame and a refusal.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn refusal_wait(
        &mut self,
        reason: Refused,
        airtime: Duration,
        pushback: Duration,
        way: Option<NodeId>,
        gate: Option<Gate>,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Duration {
        if matches!(reason, Refused::SameHop | Refused::Banned) {
            if let Some(wait) = way.and_then(|to| self.line_wait(to, gate, pushback, now, emit)) {
                return wait;
            }
        }
        let room = match reason {
            Refused::Budget | Refused::SendQueueFull => {
                // Each queued frame as often as it may still go: on a
                // lossy link the queue takes that long, and a sender told
                // less comes back to be refused again. Past the bucket's
                // depth, what is queued goes as the bucket refills, so
                // the time is the refill of all of it.
                let queued = self.queue.airtime_left(self.config.numbers.hop_attempts);
                let need = airtime + queued + ACK_AIRTIME + REPLY_RESERVE;
                self.radio.budget().refilled_at(need, now).since(now)
            }
            _ => BAN,
        };
        // Only the room is a line; a wait for the way on passes on as it
        // is, so it cannot grow around a loop of relays. The line goes on
        // from the place, not the wait told: rounding passed down the line
        // would compound from one sender to the next.
        let place = self.forwarding.promised.max(now + room);
        self.forwarding.promised = place + BAN;
        told_up(place.since(now)).max(pushback)
    }

    /// The wait told a sender refused for want of the way on, `to`: until
    /// its place in `to`'s line is [`HOP_WAIT`] away, rounded up so it never
    /// comes back early to cost a frame and a refusal (spec "Bans"). `None`
    /// if `to` is not in the table.
    fn line_wait(
        &mut self,
        to: NodeId,
        gate: Option<Gate>,
        pushback: Duration,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Option<Duration> {
        let (queue, oldest) = gate.map_or((Duration::ZERO, None), |g| (g.queue, g.oldest));
        let limit = HOP_WAIT + LONGEST_TOLD;
        let (place, service) = self
            .neighbours
            .place_in_line(to, queue, oldest, limit, now)?;
        let wait = told_up(place - HOP_WAIT).max(pushback);
        emit(Action::Trace(Trace::InLine {
            neighbour: to,
            wait,
            service,
            at_cap: !self.affordable(self.data_airtime(MAX_PAYLOAD, MAX_HOPS), now),
        }));
        Some(wait)
    }

    /// Where the message of `record` to `dst` goes if routed now, and when
    /// that one's ban ends (spec "Next hop", "Return to parent").
    fn heads_to(
        &self,
        w: &Ways,
        record: &Record,
        passed: u64,
        avoid: u64,
        dst: (NodeId, Position),
    ) -> Option<(NodeId, Instant)> {
        if let Some((_, n)) = self.next_hop(w, record, passed, avoid, dst) {
            return Some((n.id, n.banned_until));
        }
        let (parent, _) = record.parent()?;
        Some((parent, self.ban_of(parent)))
    }

    /// When the ban on neighbour `id` ends; long past if it is not in the
    /// table.
    pub(super) fn ban_of(&self, id: NodeId) -> Instant {
        self.neighbours
            .get(id)
            .map_or(Instant::ZERO, |n| n.banned_until)
    }

    /// Where queued forward `o` goes if routed now, when that one's ban
    /// ends, and where its record is: `None` if this relay owns its
    /// destination now, or it has no record.
    fn heading(&self, w: &Ways, o: &Outgoing) -> Option<(NodeId, Instant, u16)> {
        let (at, record) = self.records.find(o.message.record_id(), o.record)?;
        if o.message.notice().is_some() {
            // Its parent is its only candidate (spec "Notices").
            let (parent, _) = record.parent()?;
            return Some((parent, self.ban_of(parent), at));
        }
        let dst = (o.message.dst_id(), o.message.dst_pos());
        if self.ends_here(w, dst, Some(record), o.passed, None) {
            return None;
        }
        self.heads_to(w, record, o.passed, o.avoid, dst)
            .map(|(to, ban)| (to, ban, at))
    }

    /// Route queued forward `i` from `w`, keeping where it goes: the end
    /// of its way's ban if that is banned, and then it has waited.
    fn reroute(&mut self, w: &Ways, i: usize, now: Instant) -> Option<Instant> {
        let o = self.queue.get(i)?;
        let heading = self.heading(w, o);
        let toward = heading.map_or(0, |(to, _, _)| self.toward(to));
        let o = self.queue.get_mut(i)?;
        o.routed(toward, now);
        let (_, ban, at) = heading?;
        o.record = at;
        o.waited |= ban > now;
        (ban > now).then_some(ban)
    }

    /// The end of the ban on where `o` was last routed, if it is banned.
    fn kept_ban(&self, o: &Outgoing, now: Instant) -> Option<Instant> {
        let slot = usize::from(o.toward.checked_sub(1)?);
        let n = self.neighbours.slot(slot)?;
        self.neighbours.is_banned(n, now).then_some(n.banned_until)
    }

    /// The entry the next hand-over goes to (spec "Send queue"): the
    /// entries are considered in their order, each forward routed from the
    /// state as it is now when it comes, until one may go. With none to
    /// send, every due entry has been routed, and the earliest end of what
    /// holds them back is kept for the wakeup. At most queue entries ×
    /// neighbour entries per call, only when nothing may go or a ban has
    /// just begun.
    pub(super) fn pick(&mut self, now: Instant) -> Option<usize> {
        if self.queue.is_empty() {
            self.forwarding.wake = None;
            return None;
        }
        let w = self.ways(now);
        let banned = w.live & w.banned;
        let mut routed = 0u128;
        for i in 0..self.queue.len() {
            let Some(o) = self.queue.get_mut(i) else {
                continue;
            };
            o.keep_avoiding(banned);
            // Its way as last routed is banned and not gone round: routed
            // again, it is marked if it waits for the ban, so that it keeps
            // its turn though it is not chosen before the ban ends
            // (spec "Overload waits"). Marked or routed elsewhere, it is
            // not routed here again for the same ban.
            let slot = o.toward.checked_sub(1).map(usize::from);
            if o.kind == Kind::Forward
                && !o.held()
                && !o.waited()
                && slot.is_some_and(|s| Ways::has(banned & !o.avoid, s))
            {
                self.reroute(&w, i, now);
                routed |= 1 << i;
            }
        }
        let mut order = [0u8; ENTRIES];
        let due = self.queue.due_order(now, &mut order);
        let mut wake: Option<Instant> = None;
        for &i in &order[..due] {
            let i = usize::from(i);
            let Some(o) = self.queue.get(i) else {
                continue;
            };
            let ban = match o.kind {
                // Routed above in this call: its way kept is current.
                Kind::Forward if routed & 1 << i != 0 => self.kept_ban(o, now),
                Kind::Forward => self.reroute(&w, i, now),
                _ => None,
            };
            let Some(ban) = ban else {
                self.forwarding.wake = None;
                return Some(i);
            };
            wake = earlier(wake, Some(ban));
        }
        for o in self
            .queue
            .iter()
            .filter(|o| !o.held() && o.not_before > now)
        {
            wake = earlier(wake, Some(o.not_before));
        }
        self.forwarding.wake = wake;
        None
    }

    /// The gate of the send queue (spec "Send queue"): what a message
    /// received with `hops`, other than `id`, going to `to`, finds there.
    /// Each queued message counts where it was last routed, one in flight
    /// where it goes; a delivery and one set aside do not count. A queued
    /// message's count here is one less than it is sent with.
    fn gate(&self, id: MsgId, to: NodeId, hops: Hops, now: Instant) -> Gate {
        let (mut ahead, mut barred, mut oldest) = (0, false, None::<Instant>);
        let toward = self.toward(to);
        let bound = |o: &Outgoing| match o.in_flight() {
            true => o.to == to,
            false => toward != 0 && o.toward == toward,
        };
        for o in self.queue.iter().filter(|o| o.msg_id() != id) {
            if !o.kind.delivers() && !o.held() && bound(o) {
                ahead += 1;
                barred |= o.hops.saturating_sub(1) >= hops;
                oldest = Some(oldest.map_or(o.since, |t| t.min(o.since)));
            }
        }
        // The oldest's wait is one silence of the next hop, which all the
        // queued shared: it counts for the head alone.
        let head = self.neighbours.service_now(to, oldest, now);
        let each = self.neighbours.get(to).map(|n| n.service());
        let queue = match head.zip(each) {
            Some((head, each)) if ahead > 0 => head + each.mul(ahead - 1),
            _ => Duration::ZERO,
        };
        Gate {
            queue,
            oldest,
            over: barred && queue > HOP_WAIT,
        }
    }

    /// What [`Self::gate`] finds: the wait and whether it refuses.
    #[cfg(test)]
    pub(super) fn gate_for(
        &self,
        id: MsgId,
        to: NodeId,
        hops: Hops,
        now: Instant,
    ) -> (Duration, bool) {
        let g = self.gate(id, to, hops, now);
        (g.queue, g.over)
    }

    /// Neighbour `to` as [`Outgoing::toward`] says it: its slot plus one,
    /// 0 if it is not in the table.
    pub(super) fn toward(&self, to: NodeId) -> u8 {
        self.neighbours.slot_of(to).map_or(0, |s| s as u8 + 1)
    }

    /// Whether forwarding, or an ACK that takes on work, may spend
    /// `airtime` now: it must leave the reply reserve (spec "Duty cycle cap").
    pub(super) fn affordable(&self, airtime: Duration, now: Instant) -> bool {
        self.radio
            .budget()
            .would_allow_keeping(airtime, REPLY_RESERVE, now)
    }

    /// The place in the send queue for a frame of `airtime`, received with
    /// `hops`, as `taking` stands; 0 is the regular room (spec "Receiving
    /// DATA", "Send queue"). A frame taken already, which no want of budget
    /// turns away, waits in the regular room with no hop place free.
    /// `freed`: the current hand-over ends first, giving up its place.
    pub(super) fn admit(
        &self,
        airtime: Duration,
        taking: Taking,
        hops: Hops,
        freed: bool,
        now: Instant,
    ) -> Result<u8, Refused> {
        self.admit_giving(airtime, taking, hops, freed, now)
            .map(|(place, _)| place)
    }

    /// [`Self::admit`], with whether the oldest notice in the full regular
    /// room gives the packet its place.
    pub(super) fn admit_giving(
        &self,
        airtime: Duration,
        taking: Taking,
        hops: Hops,
        freed: bool,
        now: Instant,
    ) -> Result<(u8, bool), Refused> {
        let current = self.queue.current().filter(|_| freed);
        let current_air = current.map_or(Duration::ZERO, Outgoing::airtime);
        let queued = self.queue.airtime() - current_air;
        let regular = self.regular() - usize::from(current.is_some_and(|o| o.place == 0));
        let spend = match taking {
            Taking::Offered(spend) => spend,
            Taking::Taken => Duration::ZERO,
        };
        let needs = queued + airtime + spend + REPLY_RESERVE;
        let why = if regular >= SEND_QUEUE {
            Refused::SendQueueFull
        } else if self.radio.budget().available(now) < needs {
            Refused::Budget
        } else {
            return Ok((0, false));
        };
        let freed_place = current.map(|o| o.place).filter(|&k| k > 0);
        let notice = (why == Refused::SendQueueFull)
            .then(|| self.notice_place().and_then(|i| self.queue.get(i)))
            .flatten();
        match (self.queue.free_place(hops, freed_place), notice) {
            (Some(place), _) => Ok((place, false)),
            // The oldest notice gives its place, its frame no longer queued.
            (None, Some(n)) => match self.radio.budget().available(now) + n.airtime() >= needs {
                true => Ok((0, true)),
                false if taking == Taking::Taken => Ok((0, true)),
                false => Err(Refused::Budget),
            },
            (None, None) if taking == Taking::Taken && why == Refused::Budget => Ok((0, false)),
            (None, None) => Err(why),
        }
    }

    /// The oldest notice waiting in the regular room to be passed on whose
    /// hand-over is not under way: its place is the one a packet that finds
    /// no other takes (spec "Notices", Giving its place). A delivery of one
    /// held for a sleepy parent is not such: the notice waits in the
    /// delivery queue, and gives its place there.
    fn notice_place(&self) -> Option<usize> {
        let under_way = self.in_flight().map(Outgoing::msg_id);
        self.queue.iter().position(|o| {
            o.place == 0
                && !o.kind.delivers()
                && o.message.notice().is_some()
                && Some(o.msg_id()) != under_way
        })
    }

    /// Before a packet enters the regular room, or as one offered is taken
    /// for it: if the room is full, its oldest notice, which admission let
    /// the packet take the place of, gives it up and is lost (spec
    /// "Notices", Giving its place).
    pub(super) fn give_notice_place(&mut self, emit: &mut dyn FnMut(Action)) {
        if self.regular() < SEND_QUEUE {
            return;
        }
        if let Some(o) = self.notice_place().and_then(|i| self.queue.remove(i)) {
            self.drop_msg(o.msg_id(), DropReason::NoticeGavePlace, emit);
        }
    }

    /// Why the regular room cannot take a frame of `airtime`, if it cannot;
    /// for what enters the network here and has no hop place.
    pub(super) fn no_room(
        &self,
        airtime: Duration,
        spend: Duration,
        now: Instant,
    ) -> Option<Refused> {
        self.admit(airtime, Taking::Offered(spend), 0, false, now)
            .err()
    }

    /// Why a DATA to a sleepy node in its window, of `airtime`, cannot enter
    /// the regular room now, if it cannot (spec "Delivery queue"). It goes
    /// ahead of everything queued (spec "Delivery"), so the bucket need fit
    /// only its own frame.
    pub(super) fn no_room_to_deliver(&self, airtime: Duration, now: Instant) -> Option<Refused> {
        if self.regular() >= SEND_QUEUE && self.notice_place().is_none() {
            Some(Refused::SendQueueFull)
        } else if !self.affordable(airtime, now) {
            Some(Refused::Budget)
        } else {
            None
        }
    }

    /// Entries in the regular room, one set aside counting as one, and the
    /// place a packet taken there holds until its ACK has gone (spec "The
    /// ACK").
    fn regular(&self) -> usize {
        self.queue.regular() + usize::from(self.radio.replies.holds(Promised::Regular))
    }

    /// Whether a reply may spend `airtime` now: it must leave the
    /// heartbeat reserve (spec "Duty cycle cap").
    pub(super) fn can_reply(&self, airtime: Duration, now: Instant) -> bool {
        self.radio
            .budget()
            .would_allow_keeping(airtime, HEARTBEAT_RESERVE, now)
    }

    pub(super) fn drop_msg(
        &mut self,
        msg_id: MsgId,
        reason: DropReason,
        emit: &mut dyn FnMut(Action),
    ) {
        if self.own.id == Some(msg_id) {
            self.own.id = None;
        }
        emit(Action::Trace(Trace::Dropped { msg_id, reason }));
    }

    /// Give the application's message `msg_id`, sent with `tag`, back to
    /// it for `why` (spec "Addresses"). Busy or with no neighbour it never
    /// left the node: its record goes, so that offered again it is new
    /// here. After a no way the record stays and says it has arrived, so
    /// that a copy still searching ends here at once
    /// (spec "Return to parent").
    fn give_back(
        &mut self,
        msg_id: MsgId,
        tag: u8,
        why: Why,
        retry_at: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        match why {
            Why::Busy | Why::NoNeighbour => self.records.forget(msg_id),
            Why::NoWay => {
                if let Some(r) = self.records.get_mut(msg_id) {
                    r.set_done();
                }
            }
        }
        self.drop_msg(msg_id, DropReason::GivenBack, emit);
        emit(Action::App(AppEvent::GivenBack {
            msg_id,
            retry_at,
            why,
            tag,
        }));
    }

    // --- Owner and next hop (spec "Next hop", "Owner") ---

    /// The live ways on ([`Neighbour::way_on`]) as routing weighs them at
    /// `now`.
    fn ways(&self, now: Instant) -> Ways {
        // Once a call: it takes a logarithm.
        let margin = Neighbours::margin_dbm(self.radio.busy().noise_floor_dbm(self.home));
        let mut w = Ways {
            now,
            live: 0,
            resort: 0,
            anchored: 0,
            faint: 0,
            demoted: 0,
            banned: 0,
            leaving: 0,
            mail: 0,
            first: self.first_hop(now),
        };
        for (slot, n) in self.neighbours.ways_on(now) {
            let bit = 1u64 << slot;
            let mark = |mask: &mut u64, on: bool| *mask |= if on { bit } else { 0 };
            mark(&mut w.live, true);
            mark(&mut w.resort, self.last_resort(n, now));
            mark(&mut w.anchored, n.last_resort());
            mark(&mut w.faint, n.rssi < margin);
            mark(&mut w.demoted, self.neighbours.is_demoted(n, now));
            mark(&mut w.banned, self.neighbours.is_banned(n, now));
            mark(&mut w.leaving, n.leaving());
            mark(&mut w.mail, n.holds_mail());
        }
        w
    }

    /// The live neighbour in `slot` of `w`.
    fn in_slot(&self, slot: usize) -> &Neighbour {
        self.neighbours
            .slot(slot)
            .expect("a live slot of the ways is occupied")
    }

    /// Whether the message of `record` to `dst_id` at `dst_pos` ends here
    /// (spec "Owner"). `from` is the node it comes from now, if any.
    fn ends_here(
        &self,
        w: &Ways,
        (dst_id, dst_pos): (NodeId, Position),
        record: Option<&Record>,
        passed: u64,
        from: Option<NodeId>,
    ) -> bool {
        dst_id == self.id
            || (self.owns(w, dst_pos) && !self.addressed_open(w, dst_id, record, passed, from))
    }

    /// Whether `dst_id` is a live neighbour, no anchored sleepy node, that
    /// the message of `record` may still be handed to: the owner then hands
    /// it over at once rather than wait for the node's beat (spec "Owner",
    /// "Next hop").
    fn addressed_open(
        &self,
        w: &Ways,
        dst_id: NodeId,
        record: Option<&Record>,
        passed: u64,
        from: Option<NodeId>,
    ) -> bool {
        let parent = record.and_then(|r| r.parent()).map(|(name, _)| name);
        slots(w.live & !w.anchored).any(|slot| {
            let id = self.in_slot(slot).id;
            id == dst_id
                && Some(id) != parent
                && Some(id) != from
                && !record.is_some_and(|r| tried(r, passed, slot))
        })
    }

    /// Whether this relay owns the destination `dst` of another node's
    /// message (spec "Owner"): only by its own position, its address, so
    /// not with no place.
    fn owns(&self, w: &Ways, dst: Position) -> bool {
        if self.sleepy() || self.motion.carried() || self.leaving() {
            return false;
        }
        let Some(me) = self.address() else {
            return false;
        };
        if dst == me {
            return true;
        }
        if self.booting() {
            // Its table may not yet hold a relay within the radius that is
            // nearer (spec "Owner").
            return false;
        }
        let target = self.plane.point(dst);
        let mine = target.distance2(Default::default());
        mine <= OWNER_RADIUS_M * OWNER_RADIUS_M
            && !slots(w.live & !w.demoted & w.mail)
                .any(|slot| self.in_slot(slot).local.distance2(target) < mine)
    }

    /// Whether `n` is a last resort at `now` (spec "Next hop").
    fn last_resort(&self, n: &Neighbour, now: Instant) -> bool {
        n.last_resort()
            || (n.carried
                && n.relay()
                && now.since(n.last_heard) >= heartbeat_interval(n.id, &self.config))
            // A sleepy node's anchor of which it hears nothing (spec "A
            // sleepy node's own message").
            || (self.anchor_silent() && self.anchor().is_some_and(|a| a.id == n.id))
    }

    /// Whether the anchored sleepy neighbour `n`, a message's destination,
    /// is sent the message now with the long preamble rather than through
    /// its anchor (spec "Next hop").
    fn reach_now(&self, n: &Neighbour, now: Instant) -> bool {
        !n.unanswered && self.spares_long(LONG_FRAME, None, now)
    }

    /// Whether `n` is among the neighbours to choose from: a last resort
    /// only where no other is open, banned or not, so a message whose other
    /// neighbours are banned waits for them
    /// (spec "Next hop", "Overload waits").
    fn tier(&self, n: &Neighbour, others_open: bool, now: Instant) -> bool {
        self.last_resort(n, now) != others_open
    }

    /// The next hop for the message of `record` to node and position `dst`
    /// (spec "Next hop"). A banned next hop is waited for, not gone round,
    /// unless it refused this message (`avoid`); one about to leave the air
    /// where the message cannot end ([`Self::ends_at`]) is gone round too.
    /// Either only where another no worse a last resort is left.
    fn next_hop(
        &self,
        w: &Ways,
        record: &Record,
        passed: u64,
        avoid: u64,
        dst: (NodeId, Position),
    ) -> Option<(usize, Neighbour)> {
        let hop = self.choose(w, record, passed, dst);
        let (slot, n) = hop?;
        let refused = Ways::has(avoid & w.banned, slot);
        if !refused && !(n.leaving() && !self.ends_at(&n, dst)) {
            return hop;
        }
        let round = (avoid & w.live & w.banned) | self.leaving_slots(w, dst);
        self.choose(w, record, passed | round, dst)
            .filter(|&(s, _)| !Ways::has(w.resort, s) || Ways::has(w.resort, slot))
            .or(hop)
    }

    /// [`Self::next_hop`] with every slot of `passed` taken out.
    fn choose(
        &self,
        w: &Ways,
        record: &Record,
        passed: u64,
        (dst_id, dst): (NodeId, Position),
    ) -> Option<(usize, Neighbour)> {
        let target = self.plane.point(dst);
        let parent = record.parent().map(|(name, _)| name);
        let open =
            |slot: usize| !tried(record, passed, slot) && Some(self.in_slot(slot).id) != parent;
        // Only a carried node itself can end the search for it, and a
        // frame to it costs little against a search through the city:
        // first even when stale. An anchored sleepy node is first only
        // while this relay spares the long frame; else its anchor delivers.
        let first = w.first.filter(|_| parent.is_none());
        let others = slots(w.live & !w.resort).any(open);
        let tier = |slot: usize| Ways::has(w.resort, slot) != others;
        let addressed = |slot: usize| self.in_slot(slot).id == dst_id;
        // A node that knows no position reads none of its neighbours':
        // every distance is the same to it (spec "Next hop").
        let knows = self.knows_position();
        let distance = |n: &Neighbour| match knows {
            true => n.local.distance2(target),
            false => 0.0,
        };
        let rank = |a: usize, b: usize| {
            let (na, nb) = (self.in_slot(a), self.in_slot(b));
            let (da, db) = (distance(na), distance(nb));
            addressed(b)
                .cmp(&addressed(a))
                .then(Ways::has(w.faint, a).cmp(&Ways::has(w.faint, b)))
                .then(Ways::has(w.demoted, a).cmp(&Ways::has(w.demoted, b)))
                .then(da.total_cmp(&db))
                .then(na.id.0.cmp(&nb.id.0))
        };
        slots(w.live)
            .filter(|&slot| {
                let n = self.in_slot(slot);
                first.is_none_or(|a| n.id == a)
                    && (first.is_some()
                        || (addressed(slot)
                            && (!Ways::has(w.anchored, slot) || self.reach_now(n, w.now)))
                        || tier(slot))
                    && open(slot)
            })
            .min_by(|&a, &b| rank(a, b))
            .map(|slot| (slot, *self.in_slot(slot)))
    }

    /// The slots of the live neighbours about to leave the air, but for
    /// those where a message to `dst` may end.
    fn leaving_slots(&self, w: &Ways, dst: (NodeId, Position)) -> u64 {
        slots(w.live & w.leaving)
            .filter(|&slot| !self.ends_at(self.in_slot(slot), dst))
            .fold(0, |m, slot| m | 1u64 << slot)
    }

    /// Whether a message to `dst` may end at `n`: it is the destination or
    /// may own it (spec "Owner"); by position only where this node knows
    /// one to read `n`'s near. Gone round such a node, a message would
    /// only wander among its neighbours to the hop cap.
    fn ends_at(&self, n: &Neighbour, (dst_id, dst): (NodeId, Position)) -> bool {
        n.id == dst_id
            || (self.knows_position()
                && n.holds_mail()
                && n.local.distance2(self.plane.point(dst)) <= OWNER_RADIUS_M * OWNER_RADIUS_M)
    }

    /// Where a sleepy node hands its own message: its anchor while that is
    /// live and not silent (spec "A sleepy node's own message").
    pub(super) fn first_hop(&self, now: Instant) -> Option<NodeId> {
        let a = self.anchor().filter(|_| !self.anchor_silent())?;
        self.neighbours
            .live(now)
            .any(|(_, n)| n.id == a.id)
            .then_some(a.id)
    }

    // --- Receiving (spec "Receiving DATA") ---

    /// A DATA packet addressed to this relay.
    pub(super) fn data(&mut self, d: Data<'_>, now: Instant, emit: &mut dyn FnMut(Action)) {
        let id = d.msg_id();
        let repeat = self
            .records
            .get(id)
            .is_some_and(|r| r.repeats(d.src_hop, d.hops));
        // A packet from the relay this one is handing the message to shows
        // that it took it, and ends that hand-over.
        let completes = !repeat && self.handing(id, d.src_hop);
        let v = self.verdict(&d, completes, now);
        let air = self.data_airtime(d.payload.len(), d.hops.saturating_add(1));
        if let Some(g) = v.gate {
            emit(Action::Trace(Trace::WayWait {
                wait: g.queue,
                refused: g.over,
            }));
        }
        let outcome = match v.refusal {
            Some(why) => {
                let told = self.refusal_wait(why, air, v.pushback, v.way, v.gate, now, emit);
                Outcome::Refused(wait_units(told))
            }
            None if v.arrival.case == Case::Seen => Outcome::Seen,
            None => Outcome::Taken,
        };
        let offer = Offer {
            id,
            from: d.src_hop,
            home: d.sender_home,
        };
        // A sleepy node listens on once it has answered, for the next
        // (spec "Delivery"): a message for it, or its own come back
        // (spec "Return to parent").
        let renews = d.dst_id == self.id || v.arrival.returned;
        // A packet with work waits for its reply to go out
        // (spec "The ACK"); one with none is acted on now: nothing is lost
        // if its ACK never goes.
        let later = v.arrival.acts();
        let holds = v.room.and_then(|r| r.holds);
        let takes = later.then(|| Take::of(&d, completes, holds));
        // A copy of a packet whose reply is owed already has its place.
        let promised = self.radio.replies.takes().any(|m| m == id);
        if !self.answer(offer, outcome, v.refusal, (renews, takes), now, emit) {
            return;
        }
        if completes {
            self.handover_done(now, emit);
        }
        if !promised {
            match holds {
                Some(Promised::Regular) if v.room.is_some_and(|r| r.gives) => {
                    self.give_notice_place(emit)
                }
                Some(Promised::Delivery) => self.keep_delivery_promise(false, emit),
                _ => {}
            }
        }
        if !later {
            self.act_on(&d, v.arrival, Room::default(), now, emit);
        }
    }

    /// Owe the ACK `outcome` to `offer`, refused for `refusal` if it is,
    /// else taking it or seen, and noting `renews` and `takes` for when the
    /// ACK has gone (spec "The ACK"). Whether it is owed and does not
    /// refuse: the frame is then this node's to act on.
    pub(super) fn answer(
        &mut self,
        offer: Offer,
        outcome: Outcome,
        refusal: Option<Refused>,
        (renews, takes): (bool, Option<Take>),
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let Offer { id, from, home } = offer;
        let deadline = now + self.config.numbers.ack_timeout;
        let reply = Ack {
            msg_id: id.wire(),
            from: self.id,
            to: from,
            outcome,
        };
        if !self.radio.can_owe(reply, id, home, now) {
            // Unanswered, its sender's retry brings it again
            // (spec "The ACK").
            emit(Action::Trace(Trace::Silent {
                msg_id: id,
                owed: true,
            }));
            self.note_untaken(emit);
            return false;
        }
        // The late replies the question gave up.
        self.note_untaken(emit);
        if let Some(reason) = refusal {
            emit(Action::Trace(Trace::Refused { msg_id: id, reason }));
            if self.can_reply(ACK_AIRTIME, now) {
                self.radio.owe(reply, id, home, deadline, false, None, now);
                self.note_untaken(emit);
            } else {
                emit(Action::Trace(Trace::Silent {
                    msg_id: id,
                    owed: false,
                }));
            }
            return false;
        }
        if !self.can_reply(ACK_AIRTIME, now) {
            emit(Action::Trace(Trace::Refused {
                msg_id: id,
                reason: Refused::Budget,
            }));
            emit(Action::Trace(Trace::Silent {
                msg_id: id,
                owed: false,
            }));
            return false;
        }
        self.radio
            .owe(reply, id, home, deadline, renews, takes, now);
        self.note_untaken(emit);
        true
    }

    /// Whether `d`, just arrived, is taken or refused, and what it is (spec
    /// "Receiving DATA"), the ACK that would take it still to pay for.
    /// `completes`: it comes from the neighbour being handed the message,
    /// whose hand-over ends first, giving up its place.
    fn verdict(&self, d: &Data<'_>, completes: bool, now: Instant) -> Verdict {
        let arrival = self.arrival(d, completes, now);
        let heads = self.way_on(d, &arrival, now);
        let gate = heads.map(|(to, _)| self.gate(d.msg_id(), to, d.hops, now));
        let room = arrival.acts().then(|| {
            self.room(
                d,
                &arrival,
                heads,
                gate,
                Taking::Offered(ACK_AIRTIME),
                completes,
                now,
            )
        });
        Verdict {
            arrival,
            refusal: room.and_then(Result::err),
            way: heads.map(|(to, _)| to),
            pushback: heads.map_or(Duration::ZERO, |(_, ban)| ban.since(now)),
            gate,
            room: room.and_then(Result::ok),
        }
    }

    /// `d` checked again once its ACK has gone out (spec "The ACK"): things
    /// may have changed meanwhile. Only for a place to keep it: its sender
    /// is done with it, so the gate, the bucket and a ban on the
    /// way on, which only make it wait here, are not asked. `returned`: it came from
    /// the neighbour being handed the message, whose hand-over its arrival
    /// ended, so no state here shows it any more.
    fn when_taken(
        &self,
        d: &Data<'_>,
        returned: bool,
        now: Instant,
    ) -> Result<(Arrival, Room), Refused> {
        let arrival = self.arrival(d, returned, now);
        if !arrival.acts() {
            return Ok((arrival, Room::default()));
        }
        let heads = self.way_on(d, &arrival, now);
        let toward = heads.map_or(0, |(to, _)| self.toward(to));
        self.room(d, &arrival, heads, None, Taking::Taken, false, now)
            .map(|room| (arrival, Room { toward, ..room }))
    }

    /// What `d` is to this relay: its case of spec "Receiving DATA" and
    /// what that was decided from. `handing`: it came, when it arrived,
    /// from the neighbour this relay was handing the message to.
    fn arrival(&self, d: &Data<'_>, handing: bool, now: Instant) -> Arrival {
        let id = d.msg_id();
        let record = self.records.get(id);
        let repeat = record.is_some_and(|r| r.repeats(d.src_hop, d.hops));
        // A return. The one being handed to has it too, though its ACK has
        // not come.
        let slot = self.neighbours.slot_of(d.src_hop);
        let returned = handing || record.zip(slot).is_some_and(|(r, s)| r.handed(s));
        let w = self.ways(now);
        let owner = self.ends_here(&w, (d.dst_id, d.dst_pos), record, 0, Some(d.src_hop));
        let case = self.classify(id, repeat, returned, owner);
        Arrival {
            case,
            slot,
            copy: record.is_some_and(|r| !repeat && !r.done()),
            returned,
            owner: owner && matches!(case, Case::New | Case::Search),
            // Count 0: a sleepy node's own message (spec "Hop count").
            fresh: d.hops == 0,
        }
    }

    /// Where the message of `d`, to send on, would go from here now, and
    /// when that one's ban ends, routed as the record it would have.
    fn way_on(&self, d: &Data<'_>, a: &Arrival, now: Instant) -> Option<(NodeId, Instant)> {
        if !a.acts() || a.owner {
            return None;
        }
        let id = d.msg_id();
        let mut probe = match self.records.get(id) {
            Some(r) if a.case == Case::Search => *r,
            _ => Record::new(id, Some((d.src_hop, d.sender_home)), (d.hops, d.wrong), now),
        };
        if let Some(s) = a.slot.filter(|_| a.case == Case::Search) {
            probe.handed_to(s);
        }
        self.heads_to(&self.ways(now), &probe, 0, 0, (d.dst_id, d.dst_pos))
    }

    /// The room a packet with work takes, or why there is none (spec
    /// "Receiving DATA"), as `taking` stands; `gate`, the bucket and the
    /// bans: asked only for a frame offered; `completes`: as for
    /// [`Self::verdict`].
    #[allow(clippy::too_many_arguments)]
    fn room(
        &self,
        d: &Data<'_>,
        a: &Arrival,
        heads: Option<(NodeId, Instant)>,
        gate: Option<Gate>,
        taking: Taking,
        completes: bool,
        now: Instant,
    ) -> Result<Room, Refused> {
        let record_at = match a.case {
            Case::New => self.record_place(),
            _ => None,
        };
        if a.case == Case::New && record_at.is_none() {
            return Err(Refused::NoRecord);
        }
        if gate.is_some_and(|g| g.over) {
            return Err(Refused::SameHop);
        }
        if a.owner {
            // Decided on reception only: a take decided before is kept
            // as "The ACK" says.
            let offered = taking != Taking::Taken;
            if offered && d.dst_id == self.id && !self.own.takes {
                return Err(Refused::TakesNoMessages);
            }
            // A DATA offered is taken only for a place beyond the one a
            // message set aside waits for, which it would otherwise fill
            // once the ACK had gone (spec "Delivery queue").
            let set_aside = offered && self.set_aside_for(d.dst_id);
            if self.places_for(d.dst_id) <= usize::from(set_aside) {
                return Err(Refused::DeliveryFull);
            }
            if matches!(taking, Taking::Offered(spend) if !self.affordable(spend, now)) {
                return Err(Refused::Budget);
            }
            return Ok(Room {
                record_at,
                holds: (d.dst_id != self.id).then_some(Promised::Delivery),
                ..Room::default()
            });
        }
        let air = self.data_airtime(d.payload.len(), d.hops.saturating_add(1));
        let (place, gives) = self.admit_giving(air, taking, d.hops, completes, now)?;
        // Only fresh work is refused for a banned way on: a message already
        // in the network would be sent round the pushback, and around a
        // ring of relays the refusals would keep each other up.
        let banned = heads.is_some_and(|(_, ban)| ban > now);
        if taking != Taking::Taken && a.fresh && (self.bans_end(now).is_some() || banned) {
            return Err(Refused::Banned);
        }
        Ok(Room {
            record_at,
            place,
            holds: (place == 0).then_some(Promised::Regular),
            gives,
            ..Room::default()
        })
    }

    /// Act on `d`, which is `a` to this relay and taken into `room`: its
    /// record, then its work.
    fn act_on(
        &mut self,
        d: &Data<'_>,
        a: Arrival,
        room: Room,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let id = d.msg_id();
        if a.case == Case::New {
            // A sleepy node's own message too: its search comes back to it
            // (spec "Hop count").
            let parent = Some((d.src_hop, d.sender_home));
            let mut record = Record::new(id, parent, (d.hops, d.wrong), now);
            if a.owner {
                record.set_done();
            }
            if let Some(at) = room.record_at {
                self.records.put(at, record);
            }
        } else if let Some(r) = self.records.get_mut(id) {
            if a.case == Case::Seen {
                // The sender has the message and searches on from its own
                // record; it need not be offered this one.
                r.seen(d.src_hop, (d.hops, d.wrong), now);
                if let Some(s) = a.slot {
                    r.handed_to(s);
                }
            } else {
                r.received(d.src_hop, (d.hops, d.wrong), now);
            }
            if a.owner {
                r.set_done();
            }
        }
        if a.fresh && a.acts() && !self.sleepy() {
            // A sleepy node's own message taken: a return of it is held
            // for the node, which no beat may have told of yet (spec
            // "Heard table").
            self.heard.own_taken(d.src_hop, d.sender_home, now);
        }
        if a.copy {
            emit(Action::Trace(Trace::Copy {
                msg_id: id,
                returned: a.returned,
                merged: a.case == Case::AckOnly,
                seen: a.case == Case::Seen,
            }));
        }
        match a.case {
            Case::AckOnly => {
                self.delivered.offered(id, now);
                // One held here goes on from the highest count it came
                // with, so that no hop sees a pair of sender and count
                // twice (spec "Delivery queue").
                if let Some(q) = self.delivery.iter_mut().find(|q| q.msg_id == id) {
                    q.hops = q.hops.max(d.hops);
                    q.wrong = q.wrong.max(d.wrong);
                }
            }
            // The copy stays with its sender, which goes on.
            Case::Seen => {}
            Case::New | Case::Search if a.owner => {
                self.arrive(id, d, now, emit);
            }
            Case::New | Case::Search => self.send_on(d, room, now, emit),
        }
    }

    /// The ACK that takes the DATA of `take` has left the antenna: act on it
    /// now (spec "The ACK"). Should no place be left to keep it after all,
    /// the copy ends here, since its sender is done with it.
    pub(super) fn taken(&mut self, take: Take, now: Instant, emit: &mut dyn FnMut(Action)) {
        if let Some(kind) = take.message.notice() {
            return self.notice_taken(take.message.record_id(), kind, now, emit);
        }
        let d = take.data(self.id);
        match self.when_taken(&d, take.returned, now) {
            Ok((a, room)) => self.act_on(&d, a, room, now, emit),
            Err(why) => self.drop_msg(d.msg_id(), DropReason::NoPlaceLeft(why), emit),
        }
    }

    /// Report a DATA that a reply given up left untaken: refused, for its
    /// sender retries it (spec "The ACK").
    pub(super) fn note_untaken(&mut self, emit: &mut dyn FnMut(Action)) {
        if let Some(msg_id) = self.radio.replies.untaken() {
            emit(Action::Trace(Trace::Refused {
                msg_id,
                reason: Refused::Unanswered,
            }));
        }
    }

    /// The case of spec "Receiving DATA" for a DATA of message `id`;
    /// `repeat`: from the sender and with the count of the last one
    /// received.
    fn classify(&self, id: MsgId, repeat: bool, returned: bool, owner: bool) -> Case {
        if self.delivered.contains(id) || self.delivery.iter().any(|q| q.msg_id == id) {
            return Case::AckOnly;
        }
        let Some(r) = self.records.get(id) else {
            return Case::New;
        };
        if r.done() {
            return Case::AckOnly;
        }
        if repeat {
            // Answered as the first was (case 3).
            return if r.last_seen() {
                Case::Seen
            } else {
                Case::AckOnly
            };
        }
        if self.holds(id) {
            return Case::AckOnly;
        }
        if returned || owner {
            return Case::Search;
        }
        Case::Seen
    }

    /// Whether this relay holds a copy of message `id` sure to live on: not
    /// the frame of a hand-over once on air, as its receiver may have taken
    /// it, lost only the ACK, and be offering it back.
    fn holds(&self, id: MsgId) -> bool {
        let sent = self.in_flight().is_some_and(|o| o.transmitted());
        let current = self.queue.current_index().filter(|_| sent);
        self.queue
            .iter()
            .enumerate()
            .any(|(i, o)| Some(i) != current && o.msg_id() == id)
    }

    /// Whether the current hand-over is of message `id` to `to`, sent at
    /// least once: by the long ID, as a DATA of another message with the
    /// same ID does not end it (spec "Packet formats").
    fn handing(&self, id: MsgId, to: NodeId) -> bool {
        self.in_flight()
            .is_some_and(|o| o.transmitted() && o.msg_id() == id && o.to == to)
    }

    /// Where a new record goes: never in place of one of a message this
    /// relay holds, which it needs for routing. `None` only if every record
    /// is such, which the table's size rules out.
    pub(super) fn record_place(&self) -> Option<usize> {
        let mut held = [MsgId::UNUSED; HELD + 1];
        let mut n = 0;
        if self.records.is_full() {
            // Each put in order as it comes, for the search below: a sort's
            // code would cost 2.7 KB of the node's flash.
            for id in self.queue.iter().map(|o| o.message.record_id()) {
                let at = held[..n].partition_point(|h| *h < id);
                held.copy_within(at..n, at + 1);
                held[at] = id;
                n += 1;
            }
            // Admission keeps the held message within the send queue's places.
            debug_assert!(n <= HELD, "{n} messages held");
        }
        let held = &held[..n];
        self.records.place(|id| held.binary_search(&id).is_ok())
    }

    /// Queue `d` onward into `room`, routed as it says. It carries the
    /// received count plus one until its hand-over stamps the count it is
    /// sent with (spec "Hop count").
    fn send_on(&mut self, d: &Data<'_>, room: Room, now: Instant, emit: &mut dyn FnMut(Action)) {
        let id = d.msg_id();
        if d.hops == MAX_HOPS {
            self.drop_msg(id, DropReason::HopCap, emit);
            return;
        }
        let out = Outgoing {
            place: room.place,
            toward: room.toward,
            since: now,
            ..self.onward(Message::of(d), (d.hops, d.wrong))
        };
        if out.place == 0 {
            self.give_notice_place(emit);
        }
        if self.queue.push(out).is_err() {
            self.drop_msg(id, DropReason::SendQueueFull, emit);
        }
    }

    /// The message has reached its owner, this relay (spec "Owner").
    fn arrive(&mut self, id: MsgId, d: &Data<'_>, now: Instant, emit: &mut dyn FnMut(Action)) {
        let (node, payload) = (d.dst_id, d.payload);
        if self.own.id == Some(id) {
            self.own.id = None;
        }
        let Some(mut q) = Queued::new(id, d.dst_pos, node, payload, d.notify, now) else {
            self.drop_msg(id, DropReason::PayloadTooLong, emit);
            return;
        };
        // The record has counted this packet, and any before it.
        let record = self.records.get(id);
        q.hops = record.map_or(d.hops, Record::highest_hops);
        q.wrong = record.map_or(d.wrong, Record::highest_wrong);
        if node == self.id {
            self.delivered.insert(id, now);
            // The inbox keeps it until the application confirms it, and
            // gives no place away (spec "Delivery queue").
            match self.inbox.push(q) {
                Pushed::Queued => emit(Action::App(AppEvent::Message { msg_id: id })),
                Pushed::Duplicate => {}
                // Only when ownership is found at the hand-over, as below.
                Pushed::Full => self.drop_msg(id, DropReason::DeliveryFull, emit),
            }
            return;
        }
        if !self.delivery.iter().any(|e| e.msg_id == id) {
            self.give_place(false, emit);
        }
        match self.delivery.push(q, self.delivery_claims()) {
            Pushed::Duplicate => return,
            Pushed::Full => {
                // Only when ownership is found at the hand-over, too late
                // to refuse: its owner drops it undelivered (spec
                // "Notices").
                self.drop_msg(id, DropReason::DeliveryFull, emit);
                self.begin_notice(id, NoticeKind::NotThere, d.notify, now, emit);
                return;
            }
            Pushed::Queued => self.forwarding.feed_due = true,
        }
        emit(Action::Trace(Trace::Queued { msg_id: id, node }));
        self.deliver_now(node, now, emit);
    }

    /// When a sleepy node next hands on the first message of its delivery
    /// queue ([`Self::hand_on`]): at once if it is dropped or a hop place
    /// takes it, else once the bucket fits it and all that is queued
    /// ([`Self::admit`]); `None` while the regular room is full, until a
    /// hand-over ends. The record table outnumbers what a node holds, so
    /// a record always has a place (`tables/records.rs`).
    pub(super) fn hand_on_at(&self) -> Option<Instant> {
        if !self.sleepy() || self.booting() {
            return None;
        }
        let q = self.delivery.iter().next()?;
        if q.for_parent() || q.hops == MAX_HOPS || self.queue.free_place(q.hops, None).is_some() {
            return Some(Instant::ZERO);
        }
        if self.regular() >= SEND_QUEUE {
            return None;
        }
        let out = self.onward(q.message(), (q.hops, q.wrong));
        let queued = self.queue.airtime() + REPLY_RESERVE;
        self.radio
            .budget()
            .allowed_at(out.airtime(), queued, Instant::ZERO)
    }

    /// A node that turned sleepy holds mail for nobody: its delivery queue
    /// goes into its send queue as forwards from here, but for the returns
    /// and notices it held for sleepy parents that the flush did not
    /// deliver, which it drops (spec "Sleepy nodes", "Return to parent").
    /// Each starts a search here, with no parent and no application to go
    /// back to, so that a copy that comes back is searched on and not taken
    /// for delivered.
    pub(super) fn hand_on(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        loop {
            let Some(q) = self.delivery.iter().next() else {
                return;
            };
            let (id, hops) = (q.msg_id, q.hops);
            if q.for_parent() {
                // The flush gave it its one chance; its parent's window is
                // no longer this node's to serve (spec "Return to parent",
                // "Notices").
                self.delivery.remove(id);
                self.drop_msg(id, DropReason::ReturnNotFlushed, emit);
                continue;
            }
            if hops == MAX_HOPS {
                self.delivery.remove(id);
                self.drop_msg(id, DropReason::HopCap, emit);
                continue;
            }
            let out = self.onward(q.message(), (hops, q.wrong));
            let Ok(place) = self.admit(
                out.airtime(),
                Taking::Offered(Duration::ZERO),
                hops,
                false,
                now,
            ) else {
                return;
            };
            self.records.forget(id);
            // The table outnumbers what a node holds (`tables/records.rs`).
            let Some(at) = self.record_place() else {
                return;
            };
            self.records
                .put(at, Record::new(id, None, (hops, q.wrong), now));
            if !self.push_forward(out, place, now, emit) {
                return;
            }
            self.delivery.remove(id);
            emit(Action::Trace(Trace::HandedOn { msg_id: id }));
        }
    }

    /// Whether the forward `out`, refused by `by`, waits for it in the
    /// delivery queue: `by` is leaving the air and the message may end
    /// there ([`Self::ends_at`]); sent round it, it would only wander to
    /// the hop cap (spec "Delivery queue").
    fn waits_for_refuser(&self, out: &Outgoing, by: NodeId) -> bool {
        if self.sleepy() || self.leaving() || out.message.notice().is_some() {
            return false;
        }
        let m = &out.message;
        let ends = self
            .neighbours
            .get(by)
            .is_some_and(|n| n.leaving() && self.ends_at(n, (m.dst_id(), m.dst_pos())));
        let id = m.id();
        ends && (self.delivery.has_room(self.delivery_claims())
            || self.delivery.iter().any(|q| q.msg_id == id))
    }

    /// The current forward `out` leaves the send queue to wait for `by`
    /// in the delivery queue ([`Self::waits_for_refuser`]).
    fn wait_for(&mut self, out: &Outgoing, by: NodeId, now: Instant, emit: &mut dyn FnMut(Action)) {
        let m = &out.message;
        let id = m.id();
        let Some(mut q) = Queued::new(id, m.dst_pos(), m.dst_id(), m.payload(), m.notify(), now)
        else {
            return;
        };
        // The counts it arrived with, which it goes on from (`release`).
        let record = self.records.get(id);
        q.hops = record.map_or(out.hops.saturating_sub(1), Record::highest_hops);
        q.wrong = record.map_or(out.wrong, Record::highest_wrong);
        q.holds = Holds::For(by);
        self.give_place(false, emit);
        let pushed = self.delivery.push(q, self.delivery_claims());
        debug_assert!(pushed != Pushed::Full, "a place was found for it");
        self.cancel_handover();
        self.queue.take_current();
        self.forwarding.feed_due = true;
        if self.own.id == Some(id) {
            // The node keeps it now, as a first hop would.
            self.own.id = None;
        }
        emit(Action::Trace(Trace::Waits {
            msg_id: id,
            node: by,
        }));
    }

    /// Whether a message that waits for `id` waits no longer at `now`: `id`
    /// no longer says it is leaving, or its entry has expired.
    fn waited(&self, id: NodeId, now: Instant) -> bool {
        self.neighbours
            .unexpired(now)
            .find(|(_, n)| n.id == id)
            .is_none_or(|(_, n)| !n.leaving())
    }

    /// Each message that waits for a neighbour that has come back, or is
    /// gone, goes into the send queue as a forward from here, routed as any
    /// (spec "Delivery queue").
    pub(super) fn release(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        if self.sleepy() {
            // What it held goes on by `hand_on`.
            return;
        }
        loop {
            let Some(q) = self
                .delivery
                .iter()
                .find(|q| q.waits_for().is_some_and(|id| self.waited(id, now)))
                .copied()
            else {
                return;
            };
            let (id, hops) = (q.msg_id, q.hops);
            if hops == MAX_HOPS {
                self.delivery.remove(id);
                self.drop_msg(id, DropReason::HopCap, emit);
                continue;
            }
            let out = self.onward(q.message(), (hops, q.wrong));
            let Ok(place) = self.admit(
                out.airtime(),
                Taking::Offered(Duration::ZERO),
                hops,
                false,
                now,
            ) else {
                return;
            };
            if self.records.get(id).is_none() {
                // Its record made way meanwhile: its search starts here.
                let Some(at) = self.record_place() else {
                    return;
                };
                self.records
                    .put(at, Record::new(id, None, (hops, q.wrong), now));
            }
            if !self.push_forward(out, place, now, emit) {
                return;
            }
            self.delivery.remove(id);
            emit(Action::Trace(Trace::Released { msg_id: id }));
        }
    }

    /// `message` as a forward this node sends on, going on from counts
    /// `hops` and `wrong` (spec "Hop count"), addressed when its hand-over
    /// starts.
    pub(super) fn onward(&self, message: Message, (hops, wrong): (Hops, u8)) -> Outgoing {
        Outgoing {
            wrong,
            ..Outgoing::new(
                message,
                hops.saturating_add(1).min(MAX_HOPS),
                NodeId::NONE,
                self.home,
                self.forward_preamble(),
                Kind::Forward,
            )
        }
    }

    /// Queue the forward `out`, whose record is in the table, into
    /// `place`, routed from the state as it is now, and have the send
    /// queue fed: whether it was.
    pub(super) fn push_forward(
        &mut self,
        out: Outgoing,
        place: u8,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let pushed = self.queue_forward(out, place, now, emit);
        self.forwarding.feed_due |= pushed;
        pushed
    }

    /// [`Self::push_forward`] without the feed.
    fn queue_forward(
        &mut self,
        out: Outgoing,
        place: u8,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        if place == 0 {
            self.give_notice_place(emit);
        }
        let mut out = Outgoing {
            place,
            since: now,
            ..out
        };
        let toward = self
            .heading(&self.ways(now), &out)
            .map_or(0, |(to, _, _)| self.toward(to));
        out.routed(toward, now);
        self.queue.push(out).is_ok()
    }

    // --- The relay's own application (spec "Routing") ---

    /// Whether the application may send now: it holds no message of the
    /// application's, it has a live way on, in its first rotation a live
    /// relay, it knows a position or has an anchor, which routes the
    /// message, its send queue takes a full frame, and the way on is not
    /// banned (spec "Receiving DATA", "Channel at boot").
    pub(super) fn accepts_send(&self, now: Instant) -> bool {
        self.own.id.is_none()
            && (self.knows_position() || self.anchor().is_some())
            && self.reboot() == Reboot::Off
            && now >= self.own.retry_at
            && self.neighbours.ways_on(now).next().is_some()
            && (!self.booting() || self.neighbours.live(now).any(|(_, n)| n.relay()))
            && self.alone_ends().is_none_or(|t| now >= t)
            && self
                .no_room(
                    self.data_airtime(MAX_PAYLOAD, MAX_HOPS),
                    Duration::ZERO,
                    now,
                )
                .is_none()
            && self.bans_end(now).is_none()
    }

    /// When the application may send again, if only the bucket and bans
    /// keep it waiting; anything else ends with an event, a neighbour or a
    /// relay heard, or the first rotation's end, which is a wakeup of its
    /// own.
    pub(super) fn send_ready_at(&self, now: Instant) -> Option<Instant> {
        if self.own.id.is_some() || self.reboot() != Reboot::Off || self.regular() >= SEND_QUEUE {
            return None;
        }
        self.neighbours.ways_on(now).next()?;
        let need = self.queue.airtime() + self.data_airtime(MAX_PAYLOAD, MAX_HOPS) + REPLY_RESERVE;
        let bucket = self
            .radio
            .budget()
            .allowed_at(Duration::ZERO, need, now)
            .filter(|&t| t > now);
        let retry = Some(self.own.retry_at).filter(|&t| t > now);
        let alone = self.alone_ends().filter(|&t| t > now);
        [bucket, self.bans_end(now), retry, alone]
            .into_iter()
            .flatten()
            .max()
    }

    /// When the application's message, which this node still holds, has
    /// no live way on left and goes back to it (spec "Receiving DATA"):
    /// the last way on's expiry, already past when none is left. Not one
    /// set aside to deliver here, which needs no neighbour and is set
    /// aside again when put back after a reboot, nor one whose
    /// receiver may have it: the hand-over's end decides that one.
    pub(super) fn own_alone_at(&self) -> Option<Instant> {
        let id = self.own.id?;
        let i = self
            .queue
            .iter()
            .position(|o| o.msg_id() == id && !o.held())?;
        let sent = self.queue.current_index() == Some(i)
            && self.in_flight().is_some_and(Outgoing::transmitted);
        if sent {
            return None;
        }
        self.neighbours.last_way_expiry()
    }

    /// The application's message goes back once it has no live way on
    /// ([`Self::own_alone_at`]).
    pub(super) fn own_alone(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(id) = self.own.id else {
            return;
        };
        let Some(i) = self
            .queue
            .iter()
            .position(|o| o.msg_id() == id && !o.held())
        else {
            return;
        };
        if self.queue.current_index() == Some(i) {
            self.cancel_handover();
            self.queue.take_current();
        } else {
            self.queue.remove(i);
        }
        self.forwarding.feed_due = true;
        let tag = self.records.get(id).and_then(Record::tag);
        debug_assert!(tag.is_some(), "the application's own keeps its tag");
        self.give_back(id, tag.unwrap_or(0), Why::NoNeighbour, now, emit);
    }

    /// When the node, ready for its application now, stops being so as its
    /// last live way on's entry expires: a wakeup, so that its driver
    /// sees it on time (`docs/core-interface.md`, "Application").
    pub(super) fn ready_ends_at(&self, now: Instant) -> Option<Instant> {
        self.accepts_send(now)
            .then(|| self.neighbours.last_way_expiry())
            .flatten()
    }

    /// Note when the node turned anchorless, each time it does, and forget
    /// it once it anchors or relays.
    pub(super) fn note_alone(&mut self, now: Instant) {
        let alone = self.in_anchorless_mode();
        let from = &mut self.own.alone_from;
        *from = match alone {
            false => None,
            true => Some(from.unwrap_or(Mark::of(now))),
        };
    }

    /// When a node that turned anchorless may take its application's
    /// message again: a delivery TTL on, by when every neighbour in
    /// anchorless mode has beaten on its channel
    /// (spec "Sleepy nodes alone"). What it forwards for others is not
    /// held.
    fn alone_ends(&self) -> Option<Instant> {
        Some(self.own.alone_from?.at() + self.config.numbers.delivery_ttl)
    }

    /// Deliver the message set aside once the delivery queue, or for this
    /// node's application the inbox, has a place: the first that comes.
    /// A DATA from the air is taken only for a place beyond it (`room`).
    pub(super) fn release_held(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(i) = self.queue.iter().position(Outgoing::held) else {
            return;
        };
        let room = self
            .queue
            .get(i)
            .is_none_or(|h| self.has_room_for(h.message.dst_id()));
        if !room {
            return;
        }
        let Some(h) = self.queue.remove(i) else {
            return;
        };
        self.arrive(h.msg_id(), &h.data(self.id, self.home), now, emit);
    }

    /// Whether a message for `node` that ends here finds a place
    /// (spec "Delivery queue").
    pub(super) fn has_room_for(&self, node: NodeId) -> bool {
        self.places_for(node) > 0
    }

    /// How many messages for `node` that end here find a place,
    /// one after another (spec "Delivery queue").
    fn places_for(&self, node: NodeId) -> usize {
        match node == self.id {
            true => self.inbox.free(),
            false => self.delivery.places(self.delivery_claims()),
        }
    }

    /// Whether a message set aside waits for the place a message for
    /// `node` would take: in the inbox for this node, else in the
    /// delivery queue.
    fn set_aside_for(&self, node: NodeId) -> bool {
        let inbox = node == self.id;
        self.queue
            .iter()
            .any(|o| o.held() && (o.message.dst_id() == self.id) == inbox)
    }

    /// `AppCommand::TakesMessages`: whether the application takes the
    /// messages for this node (spec "Receiving DATA", An application that
    /// takes no messages). Once it takes none, the message set aside for
    /// the inbox goes back to it, no way, as one sent now would.
    pub(super) fn takes_messages(
        &mut self,
        takes: bool,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        self.own.takes = takes;
        if takes {
            return;
        }
        let me = self.id;
        let Some(i) = self
            .queue
            .iter()
            .position(|o| o.held() && o.message.dst_id() == me)
        else {
            return;
        };
        let Some(h) = self.queue.remove(i) else {
            return;
        };
        self.forwarding.feed_due = true;
        let id = h.msg_id();
        let tag = self.records.get(id).and_then(Record::tag);
        debug_assert!(tag.is_some(), "the application's own keeps its tag");
        // Its record goes, as one sent now makes none (`originate`): it
        // never reached the inbox, and offered again once the application
        // takes messages it is delivered.
        self.records.forget(id);
        self.give_back(id, tag.unwrap_or(0), Why::NoWay, now, emit);
    }

    /// When a message for `node` that ends here finds a place: in the
    /// delivery queue by [`DeliveryQueue::room_at`], once a message there
    /// is dropped for its age; in the inbox at once while it has one free,
    /// else only once the application confirms a message, never by time
    /// (spec "Delivery queue").
    ///
    /// [`DeliveryQueue::room_at`]: crate::tables::delivery::DeliveryQueue::room_at
    pub(super) fn room_for(&self, node: NodeId) -> Option<Instant> {
        if node == self.id {
            (!self.inbox.is_full()).then_some(Instant::ZERO)
        } else {
            self.delivery.room_at(self.delivery_claims())
        }
    }

    /// `AppCommand::Send`: this node is the origin; ignored unless
    /// [`Node::accepts_send`]. The message is the application's until its
    /// first hop takes it (`own`); its record keeps `tag` for as long as it
    /// may come back (spec "Message records").
    ///
    /// The application sends count 0 and this node sends 1: count 0 on the
    /// air means a sleepy node handing over its own (spec "Hop count").
    pub(super) fn originate(
        &mut self,
        (dst_pos, dst_id): (Position, NodeId),
        payload: &[u8],
        (notify, tag): (bool, u8),
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        if payload.len() > MAX_PAYLOAD || !self.accepts_send(now) {
            return;
        }
        let id = MsgId::of(dst_pos, dst_id, payload);
        if self.records.get(id).is_some() || self.delivered.contains(id) {
            // This node has had it: it is not searched again (spec
            // "Sending", Given back).
            self.give_back(id, tag, Why::NoWay, now, emit);
            return;
        }
        if dst_id == self.id && !self.own.takes {
            // It cannot get there (spec "Receiving DATA"); no record is
            // made, so that offered again once the application takes
            // messages it is delivered.
            self.give_back(id, tag, Why::NoWay, now, emit);
            return;
        }
        let d = Data {
            sender_home: self.home,
            notify,
            dst_hop: NodeId::NONE,
            src_hop: self.id,
            dst_pos,
            dst_id,
            wrong: 0,
            hops: 0,
            payload,
        };
        if self.ends_here(&self.ways(now), (dst_id, dst_pos), None, 0, None) {
            // The table outnumbers what a relay holds (`tables/records.rs`).
            let Some(at) = self.record_place() else {
                return;
            };
            self.own.id = Some(id);
            let mut record = Record::own(id, tag, now);
            record.set_done();
            self.records.put(at, record);
            if !self.has_room_for(dst_id) {
                // Set aside until the delivery queue or the inbox has a
                // place (spec "Delivery queue"); admission left it a
                // send-queue place.
                let out = Outgoing {
                    state: State::Held,
                    since: now,
                    ..Outgoing::new(
                        Message::of(&d),
                        d.hops,
                        NodeId::NONE,
                        self.home,
                        self.forward_preamble(),
                        Kind::Forward,
                    )
                };
                self.give_notice_place(emit);
                let _ = self.queue.push(out);
            } else {
                self.arrive(id, &d, now, emit);
            }
            return;
        }
        let record = Record::own(id, tag, now);
        let w = self.ways(now);
        let heads = self.heads_to(&w, &record, 0, 0, (dst_id, dst_pos));
        if let Some((to, ban)) = heads {
            // Fresh work, gated as a sleepy node's own is at its anchor
            // (spec "Receiving DATA").
            let gate = self.gate(id, to, 0, now);
            emit(Action::Trace(Trace::WayWait {
                wait: gate.queue,
                refused: gate.over,
            }));
            if gate.over || ban > now {
                let pushback = ban.since(now);
                let wait = self
                    .line_wait(to, Some(gate), pushback, now, emit)
                    .unwrap_or(pushback)
                    .max(BAN);
                self.own.retry_at = now + wait;
                self.give_back(id, tag, Why::Busy, self.own.retry_at, emit);
                return;
            }
        }
        let out = self.onward(Message::of(&d), (d.hops, d.wrong));
        if !self.queue_own(out, tag, now, emit) {
            self.drop_msg(id, DropReason::SendQueueFull, emit);
        }
    }

    /// Queue `out`, the application's message sent with `tag`, in the
    /// regular room as its own: the node holds it until its first hop
    /// takes it ([`OwnMessage`]), under its record, the one kept across a
    /// reboot or one made now. Whether it was. After [`Self::originate`]'s
    /// gates, and for the own message put back after a reboot, which the
    /// node had taken already ([`Node::put_back`]).
    pub(super) fn queue_own(
        &mut self,
        out: Outgoing,
        tag: u8,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> bool {
        let id = out.msg_id();
        if self.records.get(id).is_none() {
            // The table outnumbers what a relay holds (`tables/records.rs`).
            let Some(at) = self.record_place() else {
                return false;
            };
            self.records.put(at, Record::own(id, tag, now));
        }
        let queued = self.queue_forward(out, 0, now, emit);
        if queued {
            self.own.id = Some(id);
        }
        queued
    }

    // --- The hand-over (spec "Hand-over") ---

    /// Make sure the send queue's next due entry has a hand-over: address
    /// a forward, or drop what cannot be sent. The entry stays where it is
    /// in the queue.
    pub(super) fn prepare(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        // A burst that runs, or is due, begins no hand-over (spec
        // "Heartbeat"); one under way goes on. The rule is the hand-over
        // job's readiness, so that a wakeup it asks for is acted on.
        if !self.handover_after_burst(now).is_some_and(|t| t <= now) {
            // Held by an owed burst, the queue wakes no earlier than the
            // burst's start, and so not while the burst is owed; it is
            // due once the burst is given up, which may happen later in
            // this pass of the jobs ([`Self::handover_after_burst`]).
            // A burst that goes or runs ends in an event of its own.
            if let Some(from) = self.burst_due_at().filter(|_| !self.queue.is_empty()) {
                let wake = self.forwarding.wake.map_or(from, |t| t.max(from));
                self.forwarding.wake = Some(wake);
            }
            return;
        }
        self.make_way(now);
        while self.handover_idle() {
            let Some(i) = self.pick(now) else {
                return;
            };
            if self.queue.current_index() != Some(i) {
                self.queue.select(i);
            }
            let Some(out) = self.queue.current().copied() else {
                return;
            };
            let routed = match out.kind {
                Kind::Forward => self.route(out, now, emit),
                Kind::Return => Routed::To(out),
                // Stays in the delivery queue while its node sleeps.
                Kind::Deliver if self.listening(out.to, now) || self.early(&out) => Routed::To(out),
                Kind::Deliver => {
                    emit(Action::Trace(Trace::DeliveryWaits {
                        msg_id: out.msg_id(),
                        node: out.to,
                        tried: false,
                    }));
                    Routed::Done
                }
                // Goes whether or not its node is in a window
                // (`relay/delivery.rs`).
                Kind::Direct => Routed::To(out),
            };
            match routed {
                Routed::To(out) => {
                    if let Some(current) = self.queue.current_mut() {
                        *current = out;
                    }
                    if let Some((mut h, _)) = self.handover() {
                        h.start(now);
                    }
                }
                Routed::Done => {
                    self.queue.take_current();
                    self.forwarding.feed_due = true;
                }
                Routed::Hold => {
                    if let Some(current) = self.queue.current_mut() {
                        current.state = State::Held;
                    }
                    self.queue.deselect();
                    self.forwarding.feed_due = true;
                }
                Routed::Wait(t) => {
                    if let Some(current) = self.queue.current_mut() {
                        current.wait(t);
                    }
                }
                // Only if the state changed since the pick; the next
                // look at the queue sees it.
                Routed::Banned(t) => {
                    self.forwarding.wake = earlier(self.forwarding.wake, Some(t));
                    return;
                }
            }
        }
    }

    /// A DATA to a sleepy node goes first (spec "Delivery"): a waiting
    /// hand-over steps aside for it; a forward or return starts afresh, as
    /// it is routed again when its turn comes.
    fn make_way(&mut self, now: Instant) {
        let Some(current) = self.queue.current().copied() else {
            return;
        };
        let waiting = matches!(current.state, State::Waiting(_)) && self.radio.idle();
        if !waiting || current.kind.delivers() || self.queue.delivery_due(now).is_none() {
            return;
        }
        if let Some(c) = self.queue.current_mut() {
            if c.kind == Kind::Return {
                c.kind = Kind::Forward;
            }
            if c.kind == Kind::Forward {
                c.tries = 0;
            }
            c.state = State::Queued;
        }
    }

    /// Whether the delivery `out` goes outside its node's window, with the
    /// long preamble (spec "Delivery").
    fn early(&self, out: &Outgoing) -> bool {
        out.preamble >= LONG_PREAMBLE_SYMBOLS && self.heard.get(out.to).is_some_and(|n| !n.missed())
    }

    /// Address the forward `out` from the state as it is now
    /// (spec "Next hop", "Return to parent"). Nothing of an earlier choice
    /// is kept: a neighbour that refused or failed it is chosen again while
    /// it ranks first. Ownership is checked again: a closer neighbour may
    /// have been demoted since.
    pub(super) fn route(
        &mut self,
        mut out: Outgoing,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Routed {
        if let Some(kind) = out.message.notice() {
            return self.route_notice(out, kind, now, emit);
        }
        let id = out.msg_id();
        let dst = (out.message.dst_id(), out.message.dst_pos());
        // One held for delivery may have outlived its record, which only
        // the send queue's messages keep (spec "Message records").
        debug_assert!(
            out.kind.delivers() || self.records.get(id).is_some(),
            "a message to send on keeps its record"
        );
        let Some(record) = self.records.get(id).copied() else {
            self.drop_msg(id, DropReason::NoRecord, emit);
            return Routed::Done;
        };
        if let Some(tag) = record.tag().filter(|_| self.anchored_sleepy()) {
            if self.own.id != Some(id) {
                // Its own come back: whoever returned it, it searches on
                // from nowhere else (spec "Return to parent").
                self.give_back(id, tag, Why::NoWay, now, emit);
                return Routed::Done;
            }
        }
        let w = self.ways(now);
        let next = self
            .next_hop(&w, &record, out.passed, out.avoid, dst)
            .map(|(_, n)| (n, n.banned_until));
        let parent = record
            .parent()
            .map(|(p, stored)| ((p, stored), self.ban_of(p)));
        let ends_here = self.ends_here(&w, dst, Some(&record), out.passed, None);
        let heads = next.map(|(n, _)| n.id).or(parent.map(|((p, _), _)| p));
        let toward = heads.filter(|_| !ends_here).map_or(0, |to| self.toward(to));
        out.routed(toward, now);
        // Kept also where it waits in its place: the gate counts it there.
        if let Some(current) = self.queue.current_mut() {
            current.routed(toward, now);
        }
        let found = way(
            ends_here,
            self.own.id != Some(id) || self.has_room_for(out.message.dst_id()),
            next,
            self.waits_alone(&record, now),
            parent,
            now,
        );
        match found {
            Way::EndsHere => {
                if let Some(r) = self.records.get_mut(id) {
                    r.set_done();
                }
                self.arrive(id, &out.data(self.id, self.home), now, emit);
                Routed::Done
            }
            Way::SetAside => {
                if let Some(r) = self.records.get_mut(id) {
                    r.set_done();
                }
                Routed::Hold
            }
            // A ban is a wait, not an exclusion (spec "Next hop").
            Way::Banned(t) => Routed::Banned(t),
            // Addressed afresh, its attempts start afresh.
            Way::Next(n) => Routed::To(Outgoing {
                to: n.id,
                channel: n.home,
                preamble: preamble(&n),
                kind: Kind::Forward,
                tries: 0,
                state: State::Queued,
                ..out
            }),
            Way::WaitsUntil(t) => Routed::Wait(t),
            Way::Parent((parent, _)) if self.holds_for(parent) => {
                self.return_held(&out, &record, parent, now, emit);
                Routed::Done
            }
            Way::Parent((parent, _)) if self.needs_window(&record, parent) => {
                // No holder here for the window it needs
                // (spec "Return to parent").
                self.drop_msg(id, DropReason::ReturnUnheard, emit);
                Routed::Done
            }
            Way::Parent((parent, stored)) => Routed::To(Outgoing {
                to: parent,
                channel: self.home_of(parent).unwrap_or(stored),
                preamble: self.preamble_to(parent),
                kind: Kind::Return,
                tries: 0,
                state: State::Queued,
                ..out
            }),
            Way::Exhausted => {
                match record.tag() {
                    Some(tag) => self.give_back(id, tag, Self::exhausted(&record), now, emit),
                    None => self.drop_msg(id, DropReason::NoRoute, emit),
                }
                Routed::Done
            }
        }
    }

    /// Until when a message whose search starts here with neither a
    /// parent nor an application to go back to waits with no way on at all
    /// rather than end its search (spec "Return to parent").
    fn waits_alone(&self, record: &Record, now: Instant) -> Option<Instant> {
        let mail = record.parent().is_none() && record.tag().is_none();
        let alone = self.neighbours.ways_on(now).next().is_none();
        (mail && alone).then(|| now + FADE_RETRY)
    }

    /// Why an origin's search that has no candidate left gives the message
    /// back: no neighbour if no node ever took it or answered it seen, so
    /// that it never left the node; else no way (spec "Return to parent").
    fn exhausted(record: &Record) -> Why {
        match record.handed_any() {
            true => Why::NoWay,
            false => Why::NoNeighbour,
        }
    }

    /// Whether the return of the message of `record` to `parent` needs a
    /// holder's window: `parent` handed it over as a sleepy node's own and
    /// is not known now as a relay or a node in anchorless mode
    /// (spec "Return to parent").
    pub(super) fn needs_window(&self, record: &Record, parent: NodeId) -> bool {
        record.from_sleepy()
            && self
                .neighbours
                .get(parent)
                .is_none_or(|n| n.sleepy() && !n.in_anchorless_mode())
    }

    /// Whether this node is the holder of `id`, a sleepy node with an
    /// anchor in its heard table: a return to it waits here for it
    /// (spec "Return to parent"). Not if the neighbour table has it now as
    /// a relay or a node in anchorless mode, nor at a node that holds no
    /// mail, being sleepy or carried.
    pub(super) fn holds_for(&self, id: NodeId) -> bool {
        !self.sleepy()
            && !self.motion.carried()
            && self.heard.get(id).is_some()
            && self
                .neighbours
                .get(id)
                .is_none_or(|n| n.sleepy() && !n.in_anchorless_mode())
    }

    /// The return of `out` to the sleepy node `parent`, which this node
    /// holds for, waits in the delivery queue and goes as a message for
    /// that node does. It takes only a free place, and gives it up to a
    /// message for a node (spec "Return to parent", "Delivery queue").
    fn return_held(
        &mut self,
        out: &Outgoing,
        record: &Record,
        parent: NodeId,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let (id, m) = (out.msg_id(), &out.message);
        let Some(mut q) = Queued::new(id, m.dst_pos(), m.dst_id(), m.payload(), m.notify(), now)
        else {
            return self.drop_msg(id, DropReason::PayloadTooLong, emit);
        };
        q.node = parent;
        q.hops = record.highest_hops();
        q.wrong = record.highest_wrong();
        if !self.delivery.iter().any(|e| e.msg_id == id) {
            self.give_place(true, emit);
        }
        match self.delivery.push(q, self.delivery_claims()) {
            Pushed::Full => self.drop_msg(id, DropReason::ReturnNoPlace, emit),
            Pushed::Duplicate => {}
            Pushed::Queued => {
                emit(Action::Trace(Trace::ReturnHeld {
                    msg_id: id,
                    node: parent,
                }));
                self.forwarding.feed_due = true;
                self.deliver_now(parent, now, emit);
            }
        }
    }

    /// When fresh work could next start moving, if every candidate it would
    /// have is banned now: the earliest end of those bans. Fresh work waits
    /// at its origin meanwhile, where its application sees it. With no live
    /// neighbour at all it is no ban.
    fn bans_end(&self, now: Instant) -> Option<Instant> {
        if let Some((_, a)) = self.first_hop(now).and_then(|a| self.neighbours.by_id(a)) {
            return self.neighbours.is_banned(a, now).then_some(a.banned_until);
        }
        let others = self
            .neighbours
            .ways_on(now)
            .any(|(_, n)| !self.last_resort(n, now));
        let mut until: Option<Instant> = None;
        for (_, n) in self
            .neighbours
            .ways_on(now)
            .filter(|(_, n)| self.tier(n, others, now))
        {
            if !self.neighbours.is_banned(n, now) {
                return None;
            }
            until = Some(until.map_or(n.banned_until, |t| t.min(n.banned_until)));
        }
        until
    }

    /// The home channel of neighbour `id`, as last heard.
    pub(super) fn home_of(&self, id: NodeId) -> Option<Channel> {
        self.neighbours
            .by_id(id)
            .map(|(_, n)| n.home)
            .or_else(|| self.heard.get(id).map(|n| n.home))
    }

    /// The preamble of a DATA to `id`.
    /// One not in the table, from an anchorless node, gets the long one:
    /// its neighbours receive duty-cycled (spec "Return to parent").
    pub(super) fn preamble_to(&self, id: NodeId) -> u16 {
        self.neighbours
            .get(id)
            .map_or(self.forward_preamble(), preamble)
    }

    /// The airtime of a DATA with `payload` bytes as this node forwards it
    /// with count `hops`.
    pub(super) fn data_airtime(&self, payload: usize, hops: Hops) -> Duration {
        time_on_air(
            (data_header_len(hops) + payload) as u8,
            self.forward_preamble(),
        )
    }

    /// The unit of the retry wait of the current hand-over: one hand-over
    /// of a full frame with its preamble (spec "Retry wait").
    fn retry_unit(&self) -> Duration {
        let preamble = self
            .queue
            .current()
            .map_or(MIN_PREAMBLE_SYMBOLS, |o| o.preamble);
        let longer = time_on_air(MAX_FRAME as u8, preamble)
            .as_micros()
            .saturating_sub(time_on_air(MAX_FRAME as u8, MIN_PREAMBLE_SYMBOLS).as_micros());
        self.config.numbers.retry_backoff + Duration::from_micros(longer)
    }

    /// Address the current frame as its receiver is now, before each
    /// attempt (spec "Hand-over"): it may have moved home or turned sleepy
    /// or not. A receiver no longer in the table keeps the address it had.
    fn readdress(&mut self, now: Instant) -> Option<Outgoing> {
        let mut out = self.queue.current().copied()?;
        let to = out.to;
        let (channel, preamble) = match out.kind {
            // Its preamble is chosen when it is queued.
            Kind::Direct => (self.home_of(to), None),
            Kind::Forward | Kind::Return => {
                (self.home_of(to), self.neighbours.get(to).map(preamble))
            }
            // Its holder moves its sleepy nodes with it (`take_listeners`);
            // one that listens now needs no long preamble.
            Kind::Deliver => (
                self.heard.get(to).map(|n| n.home),
                self.listening(to, now).then_some(MIN_PREAMBLE_SYMBOLS),
            ),
        };
        out.channel = channel.unwrap_or(out.channel);
        out.preamble = preamble.unwrap_or(out.preamble);
        if let Some(current) = self.queue.current_mut() {
            *current = out;
        }
        Some(out)
    }

    /// Start listen-before-talk for the current hand-over if it is due and
    /// the budget lets it; else it is deferred (spec "Duty cycle cap"). The
    /// job is also ready when the send queue is due a look. `schedule`
    /// looks before the jobs; this looks again for a queue that a job
    /// before this one made due, by giving a burst up for the bucket.
    pub(super) fn start_handover(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        if self.handover_idle() {
            self.prepare(now, emit);
        }
        if !self.flight_wake().is_some_and(|t| t <= now) {
            return false;
        }
        let Some(out) = self.readdress(now) else {
            return false;
        };
        if !self.affordable(out.airtime(), now) {
            self.defer_handover(&out, now, emit);
            return false;
        }
        if let Some((mut h, _)) = self.handover() {
            h.begin_lbt(now);
        }
        self.radio.check(Job::HandOver, out.channel, emit);
        true
    }

    fn defer_handover(&mut self, out: &Outgoing, now: Instant, emit: &mut dyn FnMut(Action)) {
        let airtime = out.airtime();
        // Never none: any frame fits the bucket with the reserve after it
        // (`tables/budget.rs`).
        let until = self.radio.budget().allowed_at(airtime, REPLY_RESERVE, now);
        debug_assert!(until.is_some(), "a frame the bucket never allows");
        let until = until.unwrap_or(Instant::MAX);
        if let Some((mut h, _)) = self.handover() {
            h.defer(until);
        }
        emit(Action::Trace(Trace::HandOverDeferred {
            msg_id: out.msg_id(),
            until,
        }));
    }

    /// The listen-before-talk check of the current hand-over completed.
    pub(super) fn handover_check(
        &mut self,
        busy: bool,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        // The hand-over may have ended meanwhile.
        let Some(out) = self.queue.current().copied() else {
            return;
        };
        if out.state != State::Radio {
            return;
        }
        let Some((mut h, rng)) = self.handover() else {
            return;
        };
        match h.checked(busy, now, rng) {
            Check::Clear => self.transmit_current(out, now, emit),
            Check::Busy => {}
            Check::GaveUp => self.handover_gave_up(out, now, emit),
        }
    }

    /// Listen-before-talk is clear: transmit the current frame with this
    /// relay's home channel as it is now (spec "Packet formats"). An owed
    /// ACK goes first, and the check is then repeated.
    fn transmit_current(&mut self, out: Outgoing, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(out) = self.stamp(out, now, emit) else {
            return;
        };
        let airtime = out.airtime();
        if !self.affordable(airtime, now) {
            // An owed reply spent the budget since the check began.
            self.defer_handover(&out, now, emit);
            return;
        }
        if let Some(current) = self.queue.current_mut() {
            current.hops = out.hops;
            current.wrong = out.wrong;
        }
        let frame = out.frame(self.id, self.home);
        self.radio.send(Job::HandOver, frame, now, emit);
    }

    /// The current entry as it goes now, its counts stamped, or `None`
    /// where it is dropped at a cap, or held for an owed reply.
    fn stamp(
        &mut self,
        out: Outgoing,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Option<Outgoing> {
        if self.radio.replies.pending() {
            if let Some((mut h, _)) = self.handover() {
                h.hold(now);
            }
            return None;
        }
        let id = out.msg_id();
        let (hops, wrong) = match self.count(id, &out) {
            Ok(counts) => counts,
            Err(cap) => {
                self.queue.take_current();
                self.forwarding.feed_due = true;
                if out.kind.delivers() {
                    self.delivery.remove(id);
                }
                self.drop_msg(id, cap, emit);
                return None;
            }
        };
        if let Some(r) = self.records.get_mut(id) {
            r.sent(now);
        }
        Some(Outgoing { hops, wrong, ..out })
    }

    /// The counts the current hand-over of `out`, of message `id`, carries
    /// (spec "Hop count"): stamped at its first transmission, not when
    /// queued, so they are never older than counts this relay has since
    /// received or sent. The cap passed, if one is: the wrong-hop cap not
    /// for an owner's delivery, whose search has ended (roadmap D256).
    fn count(&self, id: MsgId, out: &Outgoing) -> Result<(Hops, u8), DropReason> {
        // A notice carries no counts (spec "Notices").
        if out.transmitted() || out.message.notice().is_some() {
            return Ok((out.hops, out.wrong));
        }
        // One held for delivery may have outlived its record, which only
        // the send queue's messages keep (spec "Message records"); it goes
        // on from the delivery queue's counts, judged as with its record.
        debug_assert!(
            out.kind.delivers() || self.records.get(id).is_some(),
            "a message to send on keeps its record"
        );
        let (hops, wrong) = match self.records.get(id) {
            // A sleepy node hands its own message over as fresh work
            // (spec "Hop count").
            Some(r)
                if self.anchored_sleepy() && self.own.id == Some(id) && r.parent().is_none() =>
            {
                return Ok((0, 0));
            }
            Some(r) => (r.highest_hops(), r.highest_wrong()),
            None => match self.delivery.iter().find(|q| q.msg_id == id) {
                Some(q) => (q.hops, q.wrong),
                None => return Ok((out.hops, out.wrong)),
            },
        };
        if hops >= MAX_HOPS {
            return Err(DropReason::HopCap);
        }
        // An owner's delivery to its node; a return held for a sleepy
        // parent is judged as any return (spec "Return to parent").
        if out.kind.delivers() && out.to == out.message.dst_id() {
            return Ok((hops + 1, wrong));
        }
        let wrong = u16::from(wrong) + u16::from(self.wrong_hop(out));
        match wrong > u16::from(self.config.numbers.wrong_hop_cap) {
            true => Err(DropReason::WrongHopCap),
            false => Ok((hops + 1, wrong as u8)),
        }
    }

    /// Whether the hand-over of `out` to its receiver is a wrong hop: the
    /// receiver's position is not strictly closer to the destination than
    /// this node's, or not known (spec "Hop count"). Both are measured in
    /// the plane centred on the destination, the same at every node, so
    /// that the hops that are not wrong strictly approach it and form no
    /// loop. A hand-over to the addressed node ends the search, and is
    /// never wrong. A node measures from its place: a sleepy node that
    /// drains what it held as a relay too, though it reads near its
    /// anchor. One with no place measures from the position it reads near,
    /// within reach of it; one that knows no position knows no receiver's,
    /// and every hop of it is wrong.
    fn wrong_hop(&self, out: &Outgoing) -> bool {
        let m = &out.message;
        if out.to == m.dst_id() {
            return false;
        }
        let Some(to) = self.neighbours.get(out.to) else {
            return true;
        };
        let own = match self.placed() {
            true => Some(self.config.node.position),
            false => self.reads_near(),
        };
        let Some(own) = own else {
            return true;
        };
        let plane = LocalPlane::new(m.dst_pos());
        let origin = Point::default();
        let (mine, theirs) = (
            plane.point(own).distance2(origin),
            plane.point(to.position).distance2(origin),
        );
        theirs >= mine
    }

    /// Listen-before-talk gave up on the current hand-over's channel.
    fn handover_gave_up(&mut self, out: Outgoing, now: Instant, emit: &mut dyn FnMut(Action)) {
        let (msg_id, to) = (out.msg_id(), out.to);
        match out.kind {
            Kind::Forward | Kind::Return => {
                // The channel says nothing about the neighbour: the same
                // neighbour again, after a retry wait (spec "Hand-over").
                let unit = self.retry_unit();
                let Some((mut h, rng)) = self.handover() else {
                    return;
                };
                let until = h.channel_busy(now, rng, unit);
                emit(Action::Trace(Trace::ChannelBusy { msg_id, to, until }));
            }
            // A failed delivery stays in the delivery queue and waits for
            // its node's next beat, so a give-up counts as an attempt.
            Kind::Deliver | Kind::Direct => {
                let (max, retry) = (self.config.numbers.hop_attempts, self.retry_unit());
                let Some((mut h, rng)) = self.handover() else {
                    return;
                };
                let missed = h.lost_attempt(now, max, rng, retry);
                let until = self.forwarding.flight.until().max(now);
                emit(Action::Trace(Trace::ChannelBusy { msg_id, to, until }));
                if missed == Missed::Failed {
                    self.handover_failed(out, now, emit);
                }
            }
        }
    }

    /// An ACK arrived (spec "The ACK", "Bans").
    pub(super) fn ack_received(&mut self, ack: Ack, now: Instant, emit: &mut dyn FnMut(Action)) {
        match ack.outcome {
            Outcome::Refused(wait) => self.refused(ack, wait, now, emit),
            Outcome::Seen => self.seen(ack, now, emit),
            Outcome::Taken => {
                if self.handover().is_some_and(|(mut h, _)| h.acked(ack)) {
                    self.handover_done(now, emit);
                }
            }
        }
    }

    /// The receiver of the current hand-over has the message's record and
    /// no copy of it (spec "The ACK"): it counts as tried, and a forward
    /// goes on to its next candidate. A return has nowhere else to go: the
    /// parent has gone on without this copy, and it ends here, held for a
    /// sleepy parent or not (spec "Return to parent"). The parent renews
    /// no window for a packet it answers seen, so none is noted.
    fn seen(&mut self, ack: Ack, now: Instant, emit: &mut dyn FnMut(Action)) {
        if !self
            .in_flight()
            .is_some_and(|o| o.answered_by(ack, self.id))
        {
            return;
        }
        let Some(out) = self.queue.current().copied() else {
            return;
        };
        let (id, to) = (out.msg_id(), out.to);
        emit(Action::Trace(Trace::Seen { msg_id: id, by: to }));
        self.tried(id, to, (out.hops, out.wrong), now, emit);
        if out.kind == Kind::Forward {
            self.cancel_handover();
            return;
        }
        self.queue.take_current();
        self.forwarding.feed_due = true;
        if out.kind.delivers() {
            self.delivery.remove(id);
        }
        self.drop_msg(id, DropReason::ReturnSeen, emit);
    }

    /// `id` answered this relay (spec "Neighbour table"); traced if it was
    /// demoted, to measure how long demoted neighbours stay silent.
    pub(super) fn answer_from(&mut self, id: NodeId, now: Instant, emit: &mut dyn FnMut(Action)) {
        let after = self.neighbours.params().demote_after;
        if self
            .neighbours
            .get(id)
            .is_some_and(|n| n.fail_count >= after)
        {
            emit(Action::Trace(Trace::Answered { neighbour: id }));
        }
        self.neighbours.answered(id, now);
    }

    /// The receiver `to` of a hand-over of `id` sent at count `hops` has
    /// the packet, taken or seen: it is alive and tried, and the count is
    /// spent (spec "The ACK", "Message records", "Hop count").
    fn tried(
        &mut self,
        id: MsgId,
        to: NodeId,
        counts: (Hops, u8),
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let slot = self.neighbours.slot_of(to);
        if slot.is_some() {
            self.answer_from(to, now, emit);
        }
        if let Some(r) = self.records.get_mut(id) {
            r.handed_over(counts);
            // The parent that took a return has the message from this
            // relay as much as a child has (spec "Message records").
            if let Some(s) = slot {
                r.handed_to(s);
            }
        }
    }

    /// The receiver of the current hand-over refused it with `ack`, asking
    /// for the wait of code `wait` (spec "Bans").
    fn refused(&mut self, ack: Ack, wait: u8, now: Instant, emit: &mut dyn FnMut(Action)) {
        if !self
            .in_flight()
            .is_some_and(|o| o.answered_by(ack, self.id))
        {
            return;
        }
        let Some(out) = self.queue.current().copied() else {
            return;
        };
        let msg_id = out.msg_id();
        let by = ack.from;
        emit(Action::Trace(Trace::TurnedAway { msg_id, by }));
        // As long as the refuser asks: its pushback, learned per neighbour
        // and ending with the ban (spec "Bans").
        let wait = told(wait);
        let slot = self.neighbours.slot_of(by);
        if slot.is_some() {
            self.answer_from(by, now, emit);
            self.neighbours.refused(by, now + wait);
            self.neighbours.told(by, wait);
        }
        let waits = !out.kind.delivers() && self.waits_for_refuser(&out, by);
        let own = self.own.id == Some(msg_id);
        let notice = out.message.notice().is_some();
        match refusal(out.kind, waits, self.sleepy() && own, notice) {
            // Leaves for the delivery queue, to wait for the refuser.
            Refusal::WaitsForRefuser => self.wait_for(&out, by, now, emit),
            // Back to its application, which may offer it again after the
            // wait: refused at the origin, it does not age here.
            Refusal::GivenBack => {
                self.queue.take_current();
                self.forwarding.feed_due = true;
                self.own.retry_at = now + wait;
                let tag = self.records.get(msg_id).and_then(Record::tag);
                debug_assert!(tag.is_some(), "the application's own keeps its tag");
                let tag = tag.unwrap_or(0);
                self.give_back(msg_id, tag, Why::Busy, self.own.retry_at, emit);
            }
            // Its parent is its only candidate: it goes to it again after
            // the wait told, its parent in the table or not (spec
            // "Notices").
            Refusal::WaitsForParent => {
                self.cancel_handover();
                if let Some(current) = self.queue.current_mut() {
                    current.kind = Kind::Forward;
                    current.tries = 0;
                    current.wait(now + wait);
                }
            }
            // Routed again round the refuser for the wait it told: its
            // queue that way is full, and a neighbour with room may sit
            // beside it.
            Refusal::GoesRound => {
                self.go_round(by);
                self.cancel_handover();
                if let Some(current) = self.queue.current_mut() {
                    current.kind = Kind::Forward;
                    current.tries = 0;
                }
            }
            // It has no other receiver: it waits the told wait, keeping
            // its transmissions but the refused one, which was answered.
            Refusal::Waits => {
                let tries = self.handover().map_or(0, |(mut h, _)| h.refused());
                if let Some(current) = self.queue.current_mut() {
                    current.wait(now + wait);
                    current.tries = tries;
                }
            }
        }
    }

    /// The current hand-over succeeded: its receiver has the packet.
    pub(super) fn handover_done(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(out) = self.queue.take_current() else {
            return;
        };
        self.forwarding.feed_due = true;
        let (id, to) = (out.msg_id(), out.to);
        if let Some(kind) = out.message.notice() {
            return self.notice_passed(&out, kind, now, emit);
        }
        if out.kind.delivers() && out.message.dst_id() != to {
            return self.returned_held(&out, now, emit);
        }
        if out.kind.delivers() {
            self.answer_from(to, now, emit);
            let long = out.preamble >= LONG_PREAMBLE_SYMBOLS;
            let by = match (out.kind, long) {
                (Kind::Direct, true) => Delivery::Flush,
                (Kind::Direct, false) => Delivery::Relay,
                (_, true) => Delivery::Long,
                (_, false) => Delivery::Window,
            };
            return self.delivered_to(&out.message, to, by, now, emit);
        }
        self.neighbours.took(to, out.since, now);
        self.tried(id, to, (out.hops, out.wrong), now, emit);
        if to == out.message.dst_id() {
            // The node it is addressed to took it: it has arrived.
            if let Some(r) = self.records.get_mut(id) {
                r.set_done();
            }
            self.begin_notice(id, NoticeKind::Arrived, out.message.notify(), now, emit);
        }
        let trace = match out.kind {
            Kind::Forward => {
                if self.own.id == Some(id) {
                    self.own.id = None;
                }
                Trace::Forwarded {
                    msg_id: id,
                    to,
                    hops: out.hops,
                    attempts: out.tries,
                }
            }
            Kind::Return | Kind::Deliver | Kind::Direct => Trace::ReturnedToParent {
                msg_id: id,
                to,
                sleepy: false,
                attempts: out.tries,
            },
        };
        emit(Action::Trace(trace));
    }

    /// The sleepy parent of a return held in the delivery queue took it
    /// (`return_held`): it listens a hand-over more, for the next.
    fn returned_held(&mut self, out: &Outgoing, now: Instant, emit: &mut dyn FnMut(Action)) {
        let (id, to) = (out.msg_id(), out.to);
        self.answer_from(to, now, emit);
        self.delivery.remove(id);
        self.heard.took(to, now);
        self.tried(id, to, (out.hops, out.wrong), now, emit);
        emit(Action::Trace(Trace::ReturnedToParent {
            msg_id: id,
            to,
            sleepy: true,
            attempts: out.tries,
        }));
        self.deliver_now(to, now, emit);
    }

    /// Every attempt of the current hand-over went unanswered
    /// (spec "Hand-over").
    fn handover_failed(&mut self, out: Outgoing, now: Instant, emit: &mut dyn FnMut(Action)) {
        let (id, to) = (out.msg_id(), out.to);
        // Only a hand-over to the anchor the node has now: one that went
        // elsewhere, or whose anchor changed meanwhile, fails as any
        // forward does.
        let own_at_anchor = self.sleepy()
            && out.hops == 0
            && out.message.notice().is_none()
            && self.anchor().is_some_and(|a| a.id == to);
        let mut gone = false;
        if !out.kind.delivers() {
            if out.preamble >= LONG_PREAMBLE_SYMBOLS && to == out.message.dst_id() {
                // Not again at once before it beats: its anchor delivers
                // it (spec "Next hop").
                self.neighbours.unanswered(to);
            }
            self.count_failure(to, now, emit);
            if out.kind == Kind::Forward && !own_at_anchor {
                self.passed_if_demoted(to, now);
            }
            gone = self
                .neighbours
                .get(to)
                .is_none_or(|n| self.neighbours.is_demoted(n, now));
            let moves_on = match out.kind {
                Kind::Forward => {
                    let (passed, avoid) =
                        self.queue.current().map_or((0, 0), |o| (o.passed, o.avoid));
                    !own_at_anchor
                        && self
                            .goes_to(&out.message, passed, avoid, now)
                            .is_some_and(|next| next != to)
                }
                _ => gone,
            };
            emit(Action::Trace(Trace::HandOverFailed {
                msg_id: id,
                to,
                moves_on,
            }));
        }
        match failure(out.kind, own_at_anchor, gone) {
            // Waits a fade, doubled for each silence in a row: a ban or a
            // fixed fade would offer it too often to a full channel.
            Failure::OwnAtAnchor => {
                let neighbour = self.neighbours.by_id(to).map(|(_, n)| *n);
                let ban = neighbour
                    .map(|n| n.banned_until)
                    .filter(|&t| t > now)
                    .unwrap_or(now);
                let silences = neighbour.map_or(1, |n| n.fail_count.max(1));
                let mut fade = FADE_RETRY;
                for _ in 1..silences {
                    fade = fade.mul(2).min(self.config.numbers.delivery_ttl);
                }
                if let Some(current) = self.queue.current_mut() {
                    current.not_before = ban.max(now + fade);
                    current.for_anchor = true;
                    current.tries = 0;
                }
            }
            // Routed again with fresh attempts: the neighbour is waited
            // for while it ranks first. Most likely the frame, not the ACK,
            // was lost, so the neighbour stays untried.
            Failure::Forward | Failure::Return => {
                if let Some(current) = self.queue.current_mut() {
                    current.kind = Kind::Forward;
                    current.tries = 0;
                }
            }
            // Leaves, and ends.
            Failure::ReturnWithoutParent => {
                self.queue.take_current();
                self.forwarding.feed_due = true;
                self.drop_msg(id, DropReason::ReturnFailed, emit);
            }
            // Leaves; the delivery queue keeps it, for its node's next beat.
            Failure::Deliver => {
                self.heard.missed(to);
                emit(Action::Trace(Trace::DeliveryWaits {
                    msg_id: id,
                    node: to,
                    tried: true,
                }));
                self.queue.take_current();
                self.forwarding.feed_due = true;
            }
            // Leaves; the delivery queue keeps it, for its node heard again.
            Failure::Direct => {
                self.direct_failed(to);
                self.queue.take_current();
                self.forwarding.feed_due = true;
            }
        }
    }

    /// The anchor is another or none: the wait of the node's own message
    /// for the anchor that left it unanswered ends, and the queue is looked
    /// at again, where routing weighs the new anchor's ban as for any send
    /// (spec "A sleepy node's own message").
    pub(super) fn anchor_wait_ends(&mut self, now: Instant) {
        let mut ended = false;
        for i in 0..self.queue.len() {
            let Some(o) = self.queue.get_mut(i) else {
                continue;
            };
            if o.for_anchor && o.not_before > now {
                o.wait(now);
                ended = true;
            }
        }
        if ended {
            // Not looked at during a burst, the queue would otherwise
            // sleep to the old wait's end.
            self.forwarding.wake = earlier(self.forwarding.wake, Some(now));
        }
    }

    /// The current forward, which failed at `to`, has held for `to`
    /// through its demotion: `to` counts as tried while it is queued here,
    /// else a one-way link, the only candidate left, would hold it as long
    /// as its heartbeats keep its entry (spec "Next hop"). Not in the
    /// record: `to` does not have the message, so a copy it offers later
    /// is no return.
    fn passed_if_demoted(&mut self, to: NodeId, now: Instant) {
        let Some((slot, n)) = self.neighbours.by_id(to) else {
            return;
        };
        if !self.neighbours.is_demoted(n, now) {
            return;
        }
        if let Some(o) = self.queue.current_mut() {
            o.passed |= 1u64 << slot;
        }
    }

    /// The current forward goes round `to` while `to` is banned.
    fn go_round(&mut self, to: NodeId) {
        let Some(slot) = self.neighbours.slot_of(to) else {
            return;
        };
        if let Some(o) = self.queue.current_mut() {
            o.go_round(slot);
        }
    }

    /// Where the forward of `m` would go if routed now
    /// (spec "Next hop", "Return to parent").
    fn goes_to(&self, m: &Message, passed: u64, avoid: u64, now: Instant) -> Option<NodeId> {
        let record = self.records.get(m.id())?;
        let w = self.ways(now);
        self.next_hop(&w, record, passed, avoid, (m.dst_id(), m.dst_pos()))
            .map(|(_, n)| n.id)
            .or_else(|| record.parent().map(|(p, _)| p))
    }

    fn count_failure(&mut self, id: NodeId, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some((_, n)) = self.neighbours.by_id(id) else {
            return;
        };
        let was = self.neighbours.is_demoted(n, now);
        if self.neighbours.failed(id, now) == Some(true) && !was {
            emit(Action::Trace(Trace::Demoted { neighbour: id }));
        }
    }

    // --- The owed reply (spec "The ACK") ---

    /// Send the owed reply if it is ready (spec "The ACK"); without budget
    /// it is abandoned (spec "Duty cycle cap").
    pub(super) fn start_reply(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) -> bool {
        let due = self.radio.replies.due(now);
        self.note_untaken(emit);
        let Some(o) = due else {
            return false;
        };
        let frame = reply_frame(o);
        let airtime = frame.as_ref().map_or(Duration::ZERO, mac::airtime);
        let Some(frame) = frame.filter(|_| self.can_reply(airtime, now)) else {
            emit(Action::Trace(Trace::Silent {
                msg_id: o.msg,
                owed: false,
            }));
            self.radio.replies.abandon();
            self.note_untaken(emit);
            return true;
        };
        self.radio.send(Job::Reply, frame, now, emit);
        true
    }

    // --- Timers ---

    /// When the wait for the hand-over's ACK runs out, while it waits.
    pub(super) fn ack_wait_ends(&self) -> Option<Instant> {
        self.awaiting_ack().then(|| self.forwarding.flight.until())
    }

    /// The ACK did not come in time: the hand-over tries again or fails.
    pub(super) fn ack_wait_over(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let (max, retry) = (self.config.numbers.hop_attempts, self.retry_unit());
        let missed = self
            .handover()
            .and_then(|(mut h, rng)| h.timeout(now, max, rng, retry));
        if missed == Some(Missed::Failed) {
            if let Some(out) = self.queue.current().copied() {
                self.handover_failed(out, now, emit);
            }
        }
    }

    /// When the hand-over in flight, waiting to try again, may go on.
    pub(super) fn flight_wake(&self) -> Option<Instant> {
        match self.in_flight()?.state {
            State::Waiting(_) => Some(self.forwarding.flight.until()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::HeartbeatRole;

    /// spec "Notices": a copy that waits in the delivery queue, for a
    /// refuser or as a return for a sleepy parent, keeps its notify bit, and
    /// its DATA carries it when it goes on.
    #[test]
    fn a_copy_held_in_the_delivery_queue_keeps_its_notify_bit() {
        let now = Instant::ZERO;
        let (by, parent) = (NodeId([4; 6]), NodeId([6; 6]));
        for notify in [false, true] {
            let mut r = Node::new(crate::Config::default(), 1);
            let message =
                |text: &[u8]| Message::new(Position::default(), NodeId([3; 6]), text, notify);
            let (waits, returns) = (message(b"waits"), message(b"returns"));
            let out = Outgoing::new(waits, 2, by, r.home, 8, Kind::Forward);
            r.wait_for(&out, by, now, &mut |_| {});
            let out = Outgoing::new(returns, 2, by, r.home, 8, Kind::Return);
            let record = Record::new(returns.id(), None, (0, 0), now);
            r.return_held(&out, &record, parent, now, &mut |_| {});
            for m in [waits, returns] {
                let q = r
                    .delivery
                    .iter()
                    .find(|q| q.msg_id == m.id())
                    .expect("held");
                assert_eq!(
                    (q.notify(), q.message().notify()),
                    (notify, notify),
                    "{q:?}"
                );
            }
        }
    }

    #[test]
    fn a_failed_hand_over() {
        use Failure::*;
        use Kind::{Deliver as D, Direct as X, Forward as F, Return as R};
        // (rule, kind, a sleepy node's own message, receiver demoted or gone, outcome)
        let rows = [
            (
                "spec \"Hand-over\": a forward keeps its place",
                F,
                false,
                false,
                Forward,
            ),
            (
                "spec \"Hand-over\": it goes elsewhere once demoted",
                F,
                false,
                true,
                Forward,
            ),
            (
                "spec \"A sleepy node's own message\"",
                F,
                true,
                false,
                OwnAtAnchor,
            ),
            (
                "spec \"A sleepy node's own message\", demoted",
                F,
                true,
                true,
                OwnAtAnchor,
            ),
            (
                "spec \"Return to parent\": a parent is waited for",
                R,
                false,
                false,
                Return,
            ),
            (
                "spec \"Return to parent\": demoted or gone, dropped",
                R,
                false,
                true,
                ReturnWithoutParent,
            ),
            (
                "spec \"Delivery queue\": kept whatever its hand-over does",
                D,
                false,
                false,
                Deliver,
            ),
            (
                "spec \"Delivery queue\": kept, demoted or not",
                D,
                false,
                true,
                Deliver,
            ),
            (
                "spec \"Delivery\": a node heard as a relay",
                X,
                false,
                false,
                Direct,
            ),
            ("spec \"Delivery\": the flush", X, false, true, Direct),
        ];
        for (rule, kind, own, gone, then) in rows {
            assert_eq!(failure(kind, own, gone), then, "{rule}");
        }
    }

    #[test]
    fn a_refused_hand_over() {
        use Kind::{Deliver as D, Direct as X, Forward as F, Return as R};
        use Refusal::*;
        // (rule, kind, the refuser leaving where it may end, a sleepy node's own message, outcome)
        let rows = [
            (
                "spec \"Bans\": a refused forward goes round",
                F,
                false,
                false,
                GoesRound,
            ),
            (
                "spec \"Bans\": a refused return goes on as a forward",
                R,
                false,
                false,
                GoesRound,
            ),
            (
                "spec \"Next hop\": waits for a leaving neighbour",
                F,
                true,
                false,
                WaitsForRefuser,
            ),
            (
                "spec \"Next hop\": a return too",
                R,
                true,
                false,
                WaitsForRefuser,
            ),
            (
                "spec \"A sleepy node's own message\"",
                F,
                false,
                true,
                GivenBack,
            ),
            (
                "spec \"Next hop\": waiting goes before giving back",
                F,
                true,
                true,
                WaitsForRefuser,
            ),
            (
                "spec \"Bans\": a refused delivery waits the told wait",
                D,
                false,
                false,
                Waits,
            ),
            ("spec \"Bans\": whatever its refuser", D, true, false, Waits),
            ("spec \"Bans\": a direct delivery too", X, true, true, Waits),
        ];
        for (rule, kind, leaving, sleepy_own, then) in rows {
            assert_eq!(refusal(kind, leaving, sleepy_own, false), then, "{rule}");
        }
        // spec "Notices": refused, it waits the told wait and goes to its
        // parent again, never round it; held for a sleepy parent, it waits
        // as a delivery does.
        for kind in [F, R] {
            assert_eq!(refusal(kind, false, false, true), WaitsForParent);
        }
        assert_eq!(refusal(D, false, false, true), Waits);
    }

    #[test]
    fn where_routing_sends_a_forward() {
        let t = |s| Instant::ZERO + Duration::from_secs(s);
        let now = t(10);
        let (free, banned) = (t(5), t(20));
        type W = Way<&'static str, &'static str>;
        // (rule, ends here, room here, next hop, origin waits, parent, outcome)
        let rows: [(&str, bool, bool, _, _, _, W); 9] = [
            (
                "spec \"Owner\"",
                true,
                true,
                Some(("n", free)),
                None,
                Some(("p", free)),
                Way::EndsHere,
            ),
            (
                "spec \"Receiving DATA\": set aside",
                true,
                false,
                None,
                None,
                None,
                Way::SetAside,
            ),
            (
                "spec \"Next hop\"",
                false,
                true,
                Some(("n", free)),
                None,
                Some(("p", free)),
                Way::Next("n"),
            ),
            (
                "spec \"Next hop\": a ban is a wait",
                false,
                true,
                Some(("n", banned)),
                None,
                None,
                Way::Banned(banned),
            ),
            (
                "spec \"Next hop\": a ban that ended",
                false,
                true,
                Some(("n", now)),
                None,
                None,
                Way::Next("n"),
            ),
            (
                "spec \"Return to parent\"",
                false,
                true,
                None,
                None,
                Some(("p", free)),
                Way::Parent("p"),
            ),
            (
                "spec \"Return to parent\": waits while banned",
                false,
                true,
                None,
                None,
                Some(("p", banned)),
                Way::Banned(banned),
            ),
            (
                "spec \"Return to parent\": the origin's search ends",
                false,
                true,
                None,
                None,
                None,
                Way::Exhausted,
            ),
            (
                "spec \"Sleepy nodes\": mail handed on waits alone",
                false,
                true,
                None,
                Some(t(70)),
                None,
                Way::WaitsUntil(t(70)),
            ),
        ];
        for (rule, ends, room, next, waits, parent, then) in rows {
            assert_eq!(way(ends, room, next, waits, parent, now), then, "{rule}");
        }
    }

    /// A node that knows no position counts every distance as equal (spec
    /// "Next hop"): of two relays, it does not take the one nearer the
    /// destination for that, where a node that knows its place does.
    #[test]
    fn a_node_that_knows_no_position_counts_every_distance_equal() {
        use crate::node::{Config, Core, NodeFacts};
        use crate::wire::Heartbeat;
        let at = |lat: i32| Position { lat, lon: 0 };
        let dst = (NodeId::from_u64(99), at(3000));
        for placed in [true, false] {
            let config = Config {
                node: NodeFacts {
                    placed,
                    ..NodeFacts::DEFAULT
                },
                ..Config::default()
            };
            let mut r = crate::node::Node::new(config, 3);
            let now = Instant::ZERO + Duration::from_secs(1);
            // The far relay has the lower ID, which breaks a tie.
            for (id, p) in [(5, at(-2000)), (9, at(2000))] {
                let hb = Heartbeat {
                    sent: 0,
                    role: HeartbeatRole::Relay,
                    carried: false,
                    home: r.home,
                    formats: crate::wire::Formats::OURS,
                    map_point: false,
                    ping: true,
                    timing: Some(0),
                    id: NodeId::from_u64(id),
                    short: p.short(),
                    section: None,
                };
                let f = mac::frame(&Packet::Heartbeat(hb), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
                let event = crate::event::Event::Received {
                    channel: r.home,
                    rssi_dbm: -80,
                    snr_db: 10,
                    bytes: &f.bytes[..f.len as usize],
                };
                r.handle(event, now, &mut |_| {});
            }
            assert_eq!(r.knows_position(), placed);
            let record = Record::new(MsgId::test(7), None, (0, 0), now);
            let w = r.ways(now);
            let hop = r.next_hop(&w, &record, 0, 0, dst).map(|(_, n)| n.id);
            let want = if placed { 9 } else { 5 };
            assert_eq!(hop, Some(NodeId::from_u64(want)), "placed {placed}");
        }
    }
}
