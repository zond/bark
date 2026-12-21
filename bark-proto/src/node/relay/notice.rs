//! Notices (spec "Notices"): where one begins, how a node takes one, and
//! its way back to the origin, routed as a return with the parent the only
//! candidate.
//!
//! A notice waiting here is a [`Message`] whose notice is set, so the send
//! queue, the delivery queue, admission, the gate and the hand-over serve
//! it as they serve a return; its ID is the notice's own
//! ([`MsgId::notice`]), which its ACK carries, and it is routed by the
//! record of the message it tells of. The beginnings are called from
//! `relay/forward.rs` (a hand-over the addressed node took; a full queue at
//! an owner) and `relay/delivery.rs` (a delivery taken; the age).

use super::forward::{Offer, Routed, Taking};
use super::Node;
use crate::event::{Action, AppEvent, DropReason, Refused, Trace};
use crate::ids::{MsgId, NodeId};
use crate::node::transfer::{Promised, Take};
use crate::radio::{time_on_air, MIN_PREAMBLE_SYMBOLS};
use crate::tables::budget::{wait_units, ACK_AIRTIME};
use crate::tables::delivery::{Pushed, Queued};
use crate::tables::send_queue::{Kind, Message, Outgoing, State};
use crate::time::{Duration, Instant};
use crate::wire::{Notice, NoticeKind, Outcome, NOTICE_LEN};

/// What a notice of a message is to this node, by the message's record
/// (spec "Notices", Taking one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// The origin: its application is told, with this sender's tag.
    Origin(u8),
    /// On to the parent, through the send queue.
    Parent(NodeId),
    /// On to a sleepy parent this node holds for, as a message for it goes.
    Held(NodeId),
    /// The parent is a sleepy node this node cannot reach: it ends here,
    /// nobody told, as a return to it would.
    Unheard,
    /// No record of the message is left: it ends here, nobody told.
    NoRecord,
    /// The record has neither a parent nor a sender, as for a message
    /// handed on after a flush: it ends here, nobody told.
    Nowhere,
    /// It would not move the record forward: a notice of its kind or of a
    /// later one went from here already. It goes no further.
    Told,
}

/// The airtime of a notice with `preamble` symbols.
fn airtime(preamble: u16) -> Duration {
    time_on_air(NOTICE_LEN as u8, preamble)
}

impl Node {
    /// Where a notice of `kind` of message `of` goes from here now.
    fn notice_way(&self, of: MsgId, kind: NoticeKind) -> Way {
        let Some(r) = self.records.get(of) else {
            return Way::NoRecord;
        };
        if !r.moves_to(kind) {
            return Way::Told;
        }
        if let Some(tag) = r.tag() {
            return Way::Origin(tag);
        }
        let Some((parent, _)) = r.parent() else {
            return Way::Nowhere;
        };
        if self.holds_for(parent) {
            Way::Held(parent)
        } else if self.needs_window(r, parent) {
            Way::Unheard
        } else {
            Way::Parent(parent)
        }
    }

    /// Whether a notice of `kind` of `of` that goes `way` has the place it
    /// would take here, as `taking` stands (spec "Notices", Taking one): in
    /// the regular room with the bucket, as any packet to send on, never a
    /// hop place and not by the gate; for a sleepy parent, a place in the
    /// delivery queue that a return held there would take, or the place of
    /// the not-there notice of its message that an arrived one ends. A node
    /// about to turn sleepy takes no more mail, and has none. Whether it
    /// takes the place of another notice, in a full regular room or
    /// delivery queue.
    fn notice_room(
        &self,
        way: Way,
        (of, kind): (MsgId, NoticeKind),
        taking: Taking,
        now: Instant,
    ) -> Result<bool, Refused> {
        // An arrived notice takes the place of the not-there one it ends.
        let replaces =
            |held| kind == NoticeKind::Arrived && self.waiting_not_there(of) == Some((held, true));
        match way {
            Way::Parent(parent) => {
                let air = airtime(self.preamble_to(parent));
                // Count 0: no hop place.
                match self.admit_giving(air, taking, 0, false, now) {
                    Err(Refused::SendQueueFull) if replaces(false) => Ok(true),
                    room => room.map(|(_, gives)| gives),
                }
            }
            Way::Held(_) if self.leaving() => Err(Refused::DeliveryFull),
            Way::Held(_) => {
                let claims = self.delivery_claims();
                match self.delivery.is_full(claims) {
                    false => Ok(false),
                    true if replaces(true) || self.delivery.notice_gives_place(claims) => Ok(true),
                    true => Err(Refused::DeliveryFull),
                }
            }
            _ => Ok(false),
        }
    }

    /// Begin a notice of `kind` of message `of`, if `notify`, its notify bit, is set (spec
    /// "Notices", Where one begins): at the origin its application is told,
    /// elsewhere it goes toward the parent, where it has the place it would
    /// take. A node whose record is gone, or holds neither a parent nor a
    /// sender, begins none.
    pub(super) fn begin_notice(
        &mut self,
        of: MsgId,
        kind: NoticeKind,
        notify: bool,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        if !notify {
            return;
        }
        let way = self.notice_way(of, kind);
        if matches!(way, Way::NoRecord | Way::Nowhere | Way::Told) {
            return;
        }
        let begin = Taking::Offered(Duration::ZERO);
        if self.notice_room(way, (of, kind), begin, now).is_err() {
            return;
        }
        emit(Action::Trace(Trace::NoticeBegun { of, kind }));
        self.send_notice(way, of, kind, now, emit);
    }

    /// A notice addressed to this node (spec "Notices", Taking one):
    /// answered as a DATA is, refused only for want of the place it would
    /// take, and acted on once its ACK has gone ([`Self::notice_taken`]).
    pub(super) fn notice_heard(&mut self, n: Notice, now: Instant, emit: &mut dyn FnMut(Action)) {
        let (of, kind) = (n.of, n.kind);
        let way = self.notice_way(of, kind);
        let offered = Taking::Offered(ACK_AIRTIME);
        let room = self.notice_room(way, (of, kind), offered, now);
        let refusal = room.err();
        let outcome = match refusal {
            Some(why) => {
                let air = airtime(MIN_PREAMBLE_SYMBOLS);
                let told = self.refusal_wait(why, air, Duration::ZERO, None, None, now, emit);
                Outcome::Refused(wait_units(told))
            }
            None => Outcome::Taken,
        };
        let offer = Offer {
            id: of.notice(kind),
            from: n.src_hop,
            home: n.channel,
        };
        let take = Take {
            message: Message::notice_of(of, kind),
            from: n.src_hop,
            home: n.channel,
            hops: 0,
            wrong: 0,
            returned: false,
            holds: match way {
                _ if room.is_err() => None,
                Way::Parent(_) => Some(Promised::Regular),
                Way::Held(_) => Some(Promised::Delivery),
                _ => None,
            },
        };
        // A copy of a notice whose reply is owed already has its place.
        let promised = self.radio.replies.takes().any(|m| m == offer.id);
        // A sleepy node listens a hand-over more after a notice it takes,
        // as after a DATA (spec "Delivery").
        let taken = self.answer(offer, outcome, refusal, (true, Some(take)), now, emit);
        // The place it takes in a full room is given up as it is taken,
        // and held for it until its ACK has gone (spec "Notices", Giving
        // its place).
        if taken && room == Ok(true) && !promised {
            let held = matches!(way, Way::Held(_));
            match self.waiting_not_there(of) {
                Some((h, true)) if h == held && kind == NoticeKind::Arrived => {
                    self.end_not_there(of)
                }
                _ if held => self.keep_delivery_promise(true, emit),
                _ => self.give_notice_place(emit),
            }
        }
    }

    /// The ACK that takes a notice of `kind` of `of` has gone: the node
    /// moves its record and passes it on, or tells its application, where
    /// the place it would take is still there; its sender is done with it
    /// (spec "Notices").
    pub(super) fn notice_taken(
        &mut self,
        of: MsgId,
        kind: NoticeKind,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let id = of.notice(kind);
        let way = self.notice_way(of, kind);
        let reason = match way {
            Way::Told => return,
            Way::NoRecord => Some(DropReason::NoRecord),
            _ => self
                .notice_room(way, (of, kind), Taking::Taken, now)
                .err()
                .map(DropReason::NoPlaceLeft),
        };
        match reason {
            Some(reason) => self.drop_msg(id, reason, emit),
            None => self.send_notice(way, of, kind, now, emit),
        }
    }

    /// Move the record of `of` to `kind` and send the notice `way`, or end
    /// it there; the place it takes was found.
    fn send_notice(
        &mut self,
        way: Way,
        of: MsgId,
        kind: NoticeKind,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        if let Some(r) = self.records.get_mut(of) {
            r.set_notice(kind);
        }
        let id = of.notice(kind);
        if kind == NoticeKind::Arrived {
            self.end_not_there(of);
        }
        match way {
            Way::Origin(tag) => emit(Action::App(AppEvent::Notice {
                msg_id: of,
                kind,
                tag,
            })),
            Way::Held(parent) => self.hold_notice(of, kind, parent, now, emit),
            Way::Parent(_) => {
                let out = Outgoing::new(
                    Message::notice_of(of, kind),
                    0,
                    NodeId::NONE,
                    self.home,
                    self.forward_preamble(),
                    Kind::Forward,
                );
                if !self.push_forward(out, 0, now, emit) {
                    self.drop_msg(id, DropReason::SendQueueFull, emit);
                }
            }
            Way::Unheard => self.drop_msg(id, DropReason::ReturnUnheard, emit),
            Way::Nowhere => self.drop_msg(id, DropReason::NoRoute, emit),
            Way::NoRecord | Way::Told => {}
        }
    }

    /// Hold the notice of `kind` of `of` in the delivery queue for its
    /// sleepy `parent`, as a return held there (spec "Return to parent").
    fn hold_notice(
        &mut self,
        of: MsgId,
        kind: NoticeKind,
        parent: NodeId,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let id = of.notice(kind);
        if !self.delivery.iter().any(|e| e.msg_id == id) {
            self.give_place(true, emit);
        }
        let claims = self.delivery_claims();
        match self
            .delivery
            .push(Queued::notice_of(of, kind, parent, now), claims)
        {
            Pushed::Full => self.drop_msg(id, DropReason::ReturnNoPlace, emit),
            Pushed::Duplicate => {}
            Pushed::Queued => {
                self.forwarding.feed_due = true;
                self.deliver_now(parent, now, emit);
            }
        }
    }

    /// Where the not-there notice of `of` waits here, if it does: whether
    /// in the delivery queue, and whether it may be ended, its hand-over
    /// not under way.
    fn waiting_not_there(&self, of: MsgId) -> Option<(bool, bool)> {
        let id = of.notice(NoticeKind::NotThere);
        let under_way = self.in_flight().is_some_and(|o| o.msg_id() == id);
        let held = self.delivery.iter().any(|q| q.msg_id == id);
        let queued = self.queue.iter().any(|o| o.msg_id() == id);
        (held || queued).then_some((held, !under_way))
    }

    /// An arrived notice of `of` ends the not-there notice of it that waits
    /// here, unless its hand-over is under way (spec "Notices", The record).
    fn end_not_there(&mut self, of: MsgId) {
        let id = of.notice(NoticeKind::NotThere);
        if self.waiting_not_there(of).is_none_or(|(_, free)| !free) {
            return;
        }
        self.delivery.remove(id);
        self.queue.retain(|_, o| o.msg_id() != id);
        self.forwarding.feed_due = true;
    }

    /// Route the queued notice `out` of `kind` (spec "Notices", The way back): to
    /// the parent of its message's record, its only candidate, which it
    /// waits for while it is banned. An untried neighbour never takes it.
    pub(super) fn route_notice(
        &mut self,
        mut out: Outgoing,
        kind: NoticeKind,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Routed {
        let (id, of) = (out.msg_id(), out.message.record_id());
        let Some(record) = self.records.get(of).copied() else {
            self.drop_msg(id, DropReason::NoRecord, emit);
            return Routed::Done;
        };
        let Some((parent, stored)) = record.parent() else {
            self.drop_msg(id, DropReason::NoRoute, emit);
            return Routed::Done;
        };
        let toward = self.toward(parent);
        out.routed(toward, now);
        if let Some(current) = self.queue.current_mut() {
            current.routed(toward, now);
        }
        let ban = self.ban_of(parent);
        if ban > now {
            return Routed::Banned(ban);
        }
        if self.holds_for(parent) {
            self.hold_notice(of, kind, parent, now, emit);
            return Routed::Done;
        }
        if self.needs_window(&record, parent) {
            self.drop_msg(id, DropReason::ReturnUnheard, emit);
            return Routed::Done;
        }
        Routed::To(Outgoing {
            to: parent,
            channel: self.home_of(parent).unwrap_or(stored),
            preamble: self.preamble_to(parent),
            kind: Kind::Return,
            tries: 0,
            state: State::Queued,
            ..out
        })
    }

    /// The parent took the notice `out` of `kind`: it is passed on. A sleepy
    /// parent, which took it from the delivery queue, listens a hand-over
    /// more, for the next.
    pub(super) fn notice_passed(
        &mut self,
        out: &Outgoing,
        kind: NoticeKind,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let (id, to) = (out.msg_id(), out.to);
        self.answer_from(to, now, emit);
        let sleepy = out.kind.delivers();
        if sleepy {
            self.delivery.remove(id);
            self.heard.took(to, now);
        } else {
            self.neighbours.took(to, out.since, now);
        }
        emit(Action::Trace(Trace::NoticePassed {
            of: out.message.record_id(),
            kind,
            to,
            sleepy,
        }));
        if sleepy {
            self.deliver_now(to, now, emit);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::tables::records::Record;
    use crate::Config;
    use std::vec::Vec;

    const PARENT: NodeId = NodeId([4; 6]);

    /// A relay with a record of message 1: from `PARENT`, or its own with
    /// tag 7 if `own`.
    fn node(own: bool) -> (Node, MsgId) {
        let mut r = Node::new(Config::default(), 1);
        let of = MsgId::test(1);
        let record = match own {
            true => Record::own(of, 7, Instant::ZERO),
            false => Record::new(of, Some((PARENT, r.home)), (1, 0), Instant::ZERO),
        };
        let at = r.record_place().unwrap();
        r.records.put(at, record);
        (r, of)
    }

    fn begin(r: &mut Node, of: MsgId, kind: NoticeKind, notify: bool) -> Vec<Action> {
        let mut seen = Vec::new();
        r.begin_notice(of, kind, notify, Instant::ZERO, &mut |a| seen.push(a));
        seen
    }

    /// The notices waiting in the send queue, by kind.
    fn queued(r: &Node) -> Vec<NoticeKind> {
        r.queue.iter().filter_map(|o| o.message.notice()).collect()
    }

    /// spec "Notices", Where one begins: only for a message with its notify bit set, and
    /// only where the record is; at the origin its application is told,
    /// with the sender's tag, once for each kind.
    #[test]
    fn a_notice_begins_for_a_message_with_the_notify_bit() {
        let (mut r, of) = node(true);
        assert!(begin(&mut r, of, NoticeKind::Arrived, false).is_empty());
        assert!(begin(&mut r, MsgId::test(2), NoticeKind::Arrived, true).is_empty());
        let told = Action::App(AppEvent::Notice {
            msg_id: of,
            kind: NoticeKind::Arrived,
            tag: 7,
        });
        assert!(begin(&mut r, of, NoticeKind::Arrived, true).contains(&told));
        assert_eq!(
            r.records.get(of).unwrap().notice(),
            Some(NoticeKind::Arrived)
        );
        assert!(
            begin(&mut r, of, NoticeKind::Arrived, true).is_empty(),
            "once"
        );
        assert!(
            begin(&mut r, of, NoticeKind::NotThere, true).is_empty(),
            "never after"
        );
    }

    /// spec "Notices", The record: an arrived notice may follow a
    /// not-there one, and ends it while it waits; never the reverse.
    #[test]
    fn an_arrived_notice_ends_the_not_there_one() {
        let (mut r, of) = node(false);
        begin(&mut r, of, NoticeKind::NotThere, true);
        assert_eq!(queued(&r), [NoticeKind::NotThere]);
        let id = of.notice(NoticeKind::NotThere);
        assert_eq!(
            r.queue.iter().find(|o| o.msg_id() == id).map(|o| o.hops),
            Some(0)
        );
        begin(&mut r, of, NoticeKind::Arrived, true);
        assert_eq!(queued(&r), [NoticeKind::Arrived]);
        assert_eq!(
            r.records.get(of).unwrap().notice(),
            Some(NoticeKind::Arrived)
        );
        begin(&mut r, of, NoticeKind::NotThere, true);
        assert_eq!(queued(&r), [NoticeKind::Arrived]);
    }

    /// spec "Notices", Taking one: a notice that would not move the record
    /// forward is taken, and goes no further; one with no record left too.
    #[test]
    fn a_notice_that_moves_nothing_goes_no_further() {
        let (mut r, of) = node(false);
        let mut seen = Vec::new();
        r.notice_taken(of, NoticeKind::Arrived, Instant::ZERO, &mut |a| {
            seen.push(a)
        });
        assert_eq!(queued(&r), [NoticeKind::Arrived]);
        r.notice_taken(of, NoticeKind::Arrived, Instant::ZERO, &mut |a| {
            seen.push(a)
        });
        r.notice_taken(of, NoticeKind::NotThere, Instant::ZERO, &mut |a| {
            seen.push(a)
        });
        assert_eq!(queued(&r), [NoticeKind::Arrived]);
        let other = MsgId::test(3);
        r.notice_taken(other, NoticeKind::Arrived, Instant::ZERO, &mut |a| {
            seen.push(a)
        });
        let none = Action::Trace(Trace::Dropped {
            msg_id: other.notice(NoticeKind::Arrived),
            reason: DropReason::NoRecord,
        });
        assert_eq!(seen, [none]);
    }

    /// spec "Notices", Taking one and Giving its place: one to pass on takes a
    /// place in the regular room, never a hop place; with the room full of
    /// other packets it takes the place of the oldest notice waiting there,
    /// and with none there it is refused.
    #[test]
    fn a_notice_takes_a_place_in_the_regular_room() {
        let (mut r, of) = node(false);
        begin(&mut r, of, NoticeKind::NotThere, true);
        let mut k = 10;
        while r.queue.regular() < crate::tables::send_queue::SEND_QUEUE {
            let m = Message::new(Default::default(), NodeId([3; 6]), &[k], false);
            let out = Outgoing::new(m, 1, NodeId::NONE, r.home, 8, Kind::Forward);
            assert!(r.push_forward(out, 0, Instant::ZERO, &mut |_| {}));
            k += 1;
        }
        let other = MsgId::test(2);
        let at = r.record_place().unwrap();
        r.records.put(
            at,
            Record::new(other, Some((PARENT, r.home)), (1, 0), Instant::ZERO),
        );
        let way = Way::Parent(PARENT);
        let room = |r: &Node, of, kind| {
            r.notice_room(way, (of, kind), Taking::Offered(ACK_AIRTIME), Instant::ZERO)
        };
        assert_eq!(room(&r, other, NoticeKind::Arrived), Ok(true), "its place");
        assert_eq!(room(&r, of, NoticeKind::Arrived), Ok(true));
        let mut seen = Vec::new();
        r.begin_notice(other, NoticeKind::Arrived, true, Instant::ZERO, &mut |a| {
            seen.push(a)
        });
        assert_eq!(queued(&r), [NoticeKind::Arrived]);
        let gave = Action::Trace(Trace::Dropped {
            msg_id: of.notice(NoticeKind::NotThere),
            reason: DropReason::NoticeGavePlace,
        });
        assert!(seen.contains(&gave), "{seen:?}");
        assert_eq!(
            r.records.get(of).unwrap().notice(),
            Some(NoticeKind::NotThere),
            "its record stays moved"
        );
        // None waits now that is not this one's: refused.
        let third = MsgId::test(3);
        let at = r.record_place().unwrap();
        r.records.put(
            at,
            Record::new(third, Some((PARENT, r.home)), (1, 0), Instant::ZERO),
        );
        r.queue.retain(|_, o| o.message.notice().is_none());
        let m = Message::new(Default::default(), NodeId([3; 6]), &[k], false);
        let out = Outgoing::new(m, 1, NodeId::NONE, r.home, 8, Kind::Forward);
        assert!(r.push_forward(out, 0, Instant::ZERO, &mut |_| {}));
        assert_eq!(
            room(&r, third, NoticeKind::Arrived),
            Err(Refused::SendQueueFull)
        );
    }

    /// A node holding notices of messages `ofs`, queued in that order, its
    /// regular room filled with forwards.
    fn full_of(ofs: &[u32]) -> (Node, Vec<MsgId>) {
        let mut r = Node::new(Config::default(), 1);
        let ids: Vec<MsgId> = ofs.iter().map(|&k| MsgId::test(k)).collect();
        for &of in &ids {
            let at = r.record_place().unwrap();
            let rec = Record::new(of, Some((PARENT, r.home)), (1, 0), Instant::ZERO);
            r.records.put(at, rec);
            begin(&mut r, of, NoticeKind::Arrived, true);
        }
        let mut k = 10u8;
        while r.queue.regular() < crate::tables::send_queue::SEND_QUEUE {
            let m = Message::new(Default::default(), NodeId([3; 6]), &[k], false);
            let out = Outgoing::new(m, 1, NodeId::NONE, r.home, 8, Kind::Forward);
            assert!(r.push_forward(out, 0, Instant::ZERO, &mut |_| {}));
            k += 1;
        }
        (r, ids)
    }

    /// What gave its place as a packet entered the full room.
    fn enter(r: &mut Node) -> Vec<MsgId> {
        let m = Message::new(Default::default(), NodeId([3; 6]), b"fresh", false);
        let out = Outgoing::new(m, 1, NodeId::NONE, r.home, 8, Kind::Forward);
        let mut gave = Vec::new();
        assert!(r.push_forward(out, 0, Instant::ZERO, &mut |a| {
            if let Action::Trace(Trace::Dropped {
                msg_id,
                reason: DropReason::NoticeGavePlace,
            }) = a
            {
                gave.push(msg_id)
            }
        }));
        gave
    }

    /// spec "Send queue", "Notices", Giving its place: a message that finds
    /// the regular room full and no hop place, here one with no hop
    /// travelled, is admitted to the place of the oldest notice, which
    /// gives it up as the message enters; with no notice there it is
    /// refused as before.
    #[test]
    fn a_message_takes_the_oldest_notice_s_place() {
        let (mut r, ids) = full_of(&[1, 2]);
        let air = airtime(MIN_PREAMBLE_SYMBOLS);
        let fresh = |r: &Node| r.admit(air, Taking::Offered(ACK_AIRTIME), 0, false, Instant::ZERO);
        assert_eq!(fresh(&r), Ok(0));
        assert_eq!(enter(&mut r), [ids[0].notice(NoticeKind::Arrived)]);
        assert_eq!(fresh(&r), Ok(0), "the second notice's place");
        assert_eq!(enter(&mut r), [ids[1].notice(NoticeKind::Arrived)]);
        assert_eq!(fresh(&r), Err(Refused::SendQueueFull), "no notice left");
        assert_eq!(r.queue.regular(), crate::tables::send_queue::SEND_QUEUE);
    }

    /// spec "Notices", Giving its place: the notice whose hand-over is
    /// under way keeps its place; the next oldest gives it.
    #[test]
    fn the_notice_under_hand_over_keeps_its_place() {
        let (mut r, ids) = full_of(&[1, 2]);
        let first = ids[0].notice(NoticeKind::Arrived);
        let i = r.queue.iter().position(|o| o.msg_id() == first).unwrap();
        r.queue.select(i);
        r.queue.current_mut().unwrap().state = State::AwaitAck;
        assert_eq!(enter(&mut r), [ids[1].notice(NoticeKind::Arrived)]);
        assert!(r.queue.iter().any(|o| o.msg_id() == first));
        let air = airtime(MIN_PREAMBLE_SYMBOLS);
        let fresh = r.admit(air, Taking::Offered(ACK_AIRTIME), 0, false, Instant::ZERO);
        assert_eq!(fresh, Err(Refused::SendQueueFull), "only it waits");
    }

    /// spec "Updates over the mesh", the install; "Notices", Giving its
    /// place: the notices queued come back in the order they were queued,
    /// so the oldest still gives its place first.
    #[test]
    fn the_oldest_notice_stays_the_oldest_across_an_install() {
        let (r, ids) = full_of(&[1, 2, 3]);
        let now = Instant::ZERO + Duration::from_secs(10);
        let held: Vec<_> = r.held(now).collect();
        let kept: Vec<_> = r.remembered(now).collect();
        let mut back = Node::new(Config::default(), 2);
        let away = Duration::from_secs(30);
        let exactly = crate::Away {
            shorter: away,
            longer: away,
        };
        let later = Instant::ZERO + Duration::from_secs(5_000);
        back.rebooted(Some(exactly), None, later);
        for k in &kept {
            back.remember(k, later);
        }
        let back_in = held.iter().filter(|m| back.put_back(m, later)).count();
        assert_eq!(back_in, held.len(), "all of it fitted");
        let order: Vec<MsgId> = back
            .queue
            .iter()
            .filter_map(|o| o.message.notice().map(|_| o.message.record_id()))
            .collect();
        assert_eq!(order, ids);
        assert_eq!(enter(&mut back), [ids[0].notice(NoticeKind::Arrived)]);
    }
}
