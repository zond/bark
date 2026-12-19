//! Delivery to the sleepy nodes a node holds messages for
//! (spec "Delivery", "Delivery queue"): what leaves the delivery queue
//! for the send queue, when, and with which preamble. The queue itself is
//! `tables/delivery.rs`, the listening windows `tables/heard.rs`.
//!
//! A message that waits for a neighbour leaving the air is not delivered
//! from here: it goes back into the send queue as a forward once that
//! neighbour is back or gone (`relay/forward.rs` `release`).
//!
//! With [`Switches::sleepy_listens`], a research switch, a node heard is
//! taken to listen all the time: its messages go at once, and after an
//! unanswered one every [`DELIVERY_RETRY`] as well as on its beats.
//!
//! [`Switches::sleepy_listens`]: crate::Switches::sleepy_listens

use super::Node;
use crate::event::{Action, Delivery, DropReason, Reboot, Refused, Trace};
use crate::ids::{MsgId, NodeId};
use crate::node::transfer::Promised;
use crate::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS};
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::tables::budget::REPLY_RESERVE;
use crate::tables::delivery::{Claims, Holds, Queued};
use crate::tables::send_queue::{Kind, Message, Outgoing};
use crate::time::{earlier, Duration, Instant};
use crate::wire::{data_header_len, Hops, NoticeKind, MAX_HOPS};

/// How often a delivery is tried again under `sleepy_listens`, besides the
/// retry on each beat; for that research switch only.
const DELIVERY_RETRY: Duration = Duration::from_secs(60);

/// The count a message that arrived with `hops` goes on with.
pub(super) fn onward(hops: Hops) -> Hops {
    hops.saturating_add(1).min(MAX_HOPS)
}

impl Node {
    /// Whether the sleepy node `id` may be sent to with the short preamble
    /// at `now`: in the window after a beat, or with `sleepy_listens`
    /// whenever it is heard.
    pub(super) fn listening(&self, id: NodeId, now: Instant) -> bool {
        if self.config.switches.sleepy_listens {
            return self.heard.get(id).is_some();
        }
        self.heard.awake(id, now)
    }

    /// Hand the oldest message queued for `node` to the send queue, if the
    /// node listens and has none there already (spec "Delivery"). No room:
    /// `Err(Some(t))` when the bucket will fit it at `t`, `Err(None)` when
    /// only a hand-over ending will make room.
    pub(super) fn try_deliver(
        &mut self,
        node: NodeId,
        retry: bool,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Result<(), Option<Instant>> {
        let Some(n) = self.heard.get(node).copied() else {
            return Ok(());
        };
        let listens = if self.config.switches.sleepy_listens {
            !n.missed() || retry
        } else {
            self.heard.awake(node, now)
        };
        let is_for = |o: &Outgoing| o.kind.delivers() && o.to == node;
        if self.queue.iter().any(is_for) {
            return Ok(());
        }
        let home = n.home;
        // Outside its window, and not known to be out of reach, its oldest
        // but a return or a notice, which never goes so and keeps nothing
        // newer waiting (spec "Return to parent").
        let early = !listens && !self.config.switches.sleepy_listens && !n.missed();
        if !listens && !early {
            return Ok(());
        }
        let Some(q) = self
            .delivery
            .iter()
            .find(|q| q.node == node && !q.waits() && !(early && q.for_parent()))
        else {
            return Ok(());
        };
        let preamble = if early {
            LONG_PREAMBLE_SYMBOLS
        } else {
            MIN_PREAMBLE_SYMBOLS
        };
        // The count is stamped when its hand-over starts (spec "Hop count"),
        // from the record, else from what it arrived with.
        let out = Outgoing {
            wrong: q.wrong,
            ..Outgoing::new(
                q.message(),
                onward(q.hops),
                node,
                home,
                preamble,
                Kind::Deliver,
            )
        };
        let (msg_id, airtime) = (q.msg_id, out.airtime());
        if early {
            if self.spares_long(airtime, Some(msg_id), now) {
                self.give_notice_place(emit);
                let _ = self.queue.push(out);
            }
            return Ok(());
        }
        // In its window it goes ahead of everything queued and needs room
        // for itself only, or a capped holder's deliveries miss their
        // windows (spec "Delivery queue").
        match self.no_room_to_deliver(airtime, now) {
            None => {}
            Some(Refused::SendQueueFull) => return Err(None),
            Some(_) => return Err(self.radio.budget().allowed_at(airtime, REPLY_RESERVE, now)),
        }
        self.give_notice_place(emit);
        let _ = self.queue.push(out);
        Ok(())
    }

    /// Whether the bucket holds a long-preamble frame of `airtime` beyond
    /// everything else this node has to send: its send queue, its delivery
    /// queue but `except` at the ordinary preamble, and the reply reserve
    /// (spec "Next hop", "Delivery").
    pub(super) fn spares_long(
        &self,
        airtime: Duration,
        except: Option<MsgId>,
        now: Instant,
    ) -> bool {
        let held = self
            .delivery
            .iter()
            .filter(|o| Some(o.msg_id) != except)
            .map(|o| {
                time_on_air(
                    (data_header_len(o.hops.saturating_add(1)) + o.payload().len()) as u8,
                    MIN_PREAMBLE_SYMBOLS,
                )
            })
            .fold(Duration::ZERO, |a, b| a + b);
        self.no_room(airtime, held, now).is_none()
    }

    /// Offer the send queue the oldest queued message of each node, oldest
    /// first, until it has no room, and note when to offer again.
    pub(super) fn feed(&mut self, retry: bool, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.forwarding.feed_due = false;
        self.forwarding.feed_at = None;
        if self.sleepy() {
            // What it held waits to be handed on (`hand_on`).
            return;
        }
        let mut i = 0;
        // The windows first: their nodes listen only briefly.
        loop {
            let Some(q) = self.delivery.iter().nth(i).copied() else {
                break;
            };
            let node = q.node;
            let first = !self
                .delivery
                .iter()
                .take(i)
                .any(|q| q.node == node && !q.waits());
            if first && !q.waits() {
                if let Err(at) = self.try_deliver(node, retry, now, emit) {
                    self.forwarding.feed_at = at;
                    return;
                }
            }
            i += 1;
        }
        if let Err(at) = self.feed_direct(now, emit) {
            self.forwarding.feed_at = at;
        }
    }

    /// Hand `node`'s oldest message to the send queue as [`Self::feed`]
    /// would.
    pub(super) fn deliver_now(&mut self, node: NodeId, now: Instant, emit: &mut dyn FnMut(Action)) {
        if let Err(Some(at)) = self.try_deliver(node, false, now, emit) {
            self.forwarding.feed_at = Some(self.forwarding.feed_at.map_or(at, |t| t.min(at)));
        }
    }

    /// `node`, the node `m` is addressed to, ACKed it: it listens one
    /// hand-over for the next, and an arrived notice begins here if `m`'s
    /// notify bit is set (spec "Notices").
    pub(super) fn delivered_to(
        &mut self,
        m: &Message,
        node: NodeId,
        by: Delivery,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        let msg_id = m.id();
        self.delivery.remove(msg_id);
        self.delivered.insert(msg_id, now);
        self.heard.took(node, now);
        emit(Action::Trace(Trace::Delivered { msg_id, node, by }));
        self.begin_notice(msg_id, NoticeKind::Arrived, m.notify(), now, emit);
        self.deliver_now(node, now, emit);
    }

    /// Hand the send queue the next message that goes whether or not its
    /// node is in a window, one at a time: to a node heard as a relay, or
    /// the flush once this node leaves to turn sleepy (spec "Delivery").
    /// Returns when the bucket will fit it, if only the bucket lacks.
    fn feed_direct(
        &mut self,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) -> Result<(), Option<Instant>> {
        if self.queue.iter().any(|o| o.kind == Kind::Direct) {
            return Ok(());
        }
        let leaving = self.leaving();
        let queued = |q: &Queued| self.queue.iter().any(|o| o.msg_id() == q.msg_id);
        let Some(q) = self
            .delivery
            .iter()
            .find(|q| {
                let Holds::Here {
                    flushed,
                    relay_home,
                } = q.holds
                else {
                    return false;
                };
                (relay_home.is_some() || leaving && !flushed) && !queued(q)
            })
            .copied()
        else {
            return Ok(());
        };
        let (channel, preamble, tries) = if let Some(home) = q.relay_home() {
            (home, MIN_PREAMBLE_SYMBOLS, 0)
        } else {
            let home = self
                .heard
                .get(q.node)
                .map(|n| n.home)
                .or_else(|| self.neighbours.get(q.node).map(|n| n.home))
                .unwrap_or(self.home);
            // One attempt: the flush only gives each message a chance.
            let once = self.config.numbers.hop_attempts.saturating_sub(1);
            (home, LONG_PREAMBLE_SYMBOLS, once)
        };
        let out = Outgoing {
            tries,
            wrong: q.wrong,
            ..Outgoing::new(
                q.message(),
                onward(q.hops),
                q.node,
                channel,
                preamble,
                Kind::Direct,
            )
        };
        let airtime = out.airtime();
        match self.no_room_to_deliver(airtime, now) {
            None => {}
            Some(Refused::SendQueueFull) => return Err(None),
            Some(_) => return Err(self.radio.budget().allowed_at(airtime, REPLY_RESERVE, now)),
        }
        if let Some(e) = self.delivery.iter_mut().find(|e| e.msg_id == q.msg_id) {
            if let Holds::Here { flushed, .. } = &mut e.holds {
                *flushed |= q.relay_home().is_none();
            }
        }
        self.give_notice_place(emit);
        let _ = self.queue.push(out);
        Ok(())
    }

    /// A hand-over to `node` as a relay went unanswered: its messages wait
    /// for its next heartbeat heard, or its beat.
    pub(super) fn direct_failed(&mut self, node: NodeId) {
        for q in self.delivery.iter_mut().filter(|q| q.node == node) {
            if let Holds::Here { relay_home, .. } = &mut q.holds {
                *relay_home = None;
            }
        }
    }

    /// `node` was heard as a relay not leaving the air: what is queued for
    /// it goes to it directly, in the neighbour table or not
    /// (spec "Delivery").
    pub(super) fn heard_as_relay(&mut self, node: NodeId, home: Channel) {
        let mut any = false;
        for q in self.delivery.iter_mut().filter(|q| q.node == node) {
            if let Holds::Here { relay_home, .. } = &mut q.holds {
                *relay_home = Some(home);
                any = true;
            }
        }
        self.forwarding.feed_due |= any;
    }

    /// The message whose delivery is under way, from the delivery queue to
    /// its node: it waits for its hand-over's end (spec "Delivery queue").
    pub(super) fn delivery_under_way(&self) -> Option<MsgId> {
        self.in_flight()
            .filter(|o| o.kind.delivers())
            .map(Outgoing::msg_id)
    }

    /// `id` leaves the delivery queue: a hand-over of it not yet on its way
    /// goes with it.
    fn unqueue(&mut self, id: MsgId) -> Option<Queued> {
        let q = self.delivery.remove(id)?;
        let active = !self.handover_idle();
        self.queue
            .retain(|current, o| (current && active) || !o.kind.delivers() || o.msg_id() != id);
        self.forwarding.feed_due = true;
        Some(q)
    }

    /// What the delivery queue's places answer to besides its entries:
    /// the delivery under way, and a place promised to a packet taken
    /// whose ACK has not gone (spec "The ACK").
    pub(super) fn delivery_claims(&self) -> Claims {
        Claims {
            under_way: self.delivery_under_way(),
            promised: self.radio.replies.holds(Promised::Delivery),
        }
    }

    /// Make a place in the full delivery queue: for a message for a node
    /// a return or a notice held for a sleepy parent gives it up, for a
    /// return or a notice, `notices`, a notice held there; never the one
    /// whose hand-over is under way (spec "Delivery queue", "Notices").
    /// Nobody is told.
    pub(super) fn give_place(&mut self, notices: bool, emit: &mut dyn FnMut(Action)) {
        let claims = self.delivery_claims();
        self.give_place_in(notices, claims, emit);
    }

    /// A packet just taken into the delivery queue holds its place there
    /// until its ACK has gone: a full queue gives it that place now, so
    /// that nothing begun meanwhile keeps it (spec "The ACK"; "Notices",
    /// Giving its place).
    pub(super) fn keep_delivery_promise(&mut self, notices: bool, emit: &mut dyn FnMut(Action)) {
        let claims = Claims {
            promised: false,
            ..self.delivery_claims()
        };
        self.give_place_in(notices, claims, emit);
    }

    /// [`Self::give_place`], the queue as `claims` stand.
    fn give_place_in(&mut self, notices: bool, claims: Claims, emit: &mut dyn FnMut(Action)) {
        let Some(q) = self.delivery.give_place(notices, claims) else {
            return;
        };
        self.unqueue(q.msg_id);
        let reason = match q.notice() {
            Some(_) => DropReason::NoticeGavePlace,
            None => DropReason::ReturnEvicted,
        };
        emit(Action::Trace(Trace::Dropped {
            msg_id: q.msg_id,
            reason,
        }));
    }

    /// When a message for a node in the delivery queue has waited the
    /// delivery TTL, but the one whose hand-over is under way, which waits
    /// for its end (spec "Delivery queue").
    pub(super) fn age_at(&self) -> Option<Instant> {
        self.delivery.expires_at(self.delivery_under_way())
    }

    /// Drop each message for a node that has waited the delivery TTL,
    /// undelivered, with a not-there notice where its notify bit is set (spec "Delivery
    /// queue", "Notices").
    pub(super) fn expire(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let under_way = self.delivery_under_way();
        loop {
            let Some(id) = self.delivery.expired(now, under_way).map(|q| q.msg_id) else {
                return;
            };
            let Some(q) = self.unqueue(id) else {
                return;
            };
            emit(Action::Trace(Trace::Dropped {
                msg_id: id,
                reason: DropReason::QueueExpired,
            }));
            self.begin_notice(id, NoticeKind::NotThere, q.notify(), now, emit);
        }
    }

    /// The heard table drops the sleepy nodes not heard for their time,
    /// and each return or notice held for one of them is dropped, nobody
    /// told, but one whose hand-over is under way (spec "Delivery queue").
    pub(super) fn heard_expired(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.heard.expire(now);
        let under_way = self.delivery_under_way();
        loop {
            let heard = &self.heard;
            let Some(id) = self
                .delivery
                .iter()
                .find(|q| {
                    q.for_parent() && heard.get(q.node).is_none() && Some(q.msg_id) != under_way
                })
                .map(|q| q.msg_id)
            else {
                return;
            };
            self.unqueue(id);
            emit(Action::Trace(Trace::Dropped {
                msg_id: id,
                reason: DropReason::ReturnUnheard,
            }));
        }
    }

    /// When the first neighbour a queued message waits for expires
    /// (`release`).
    pub(super) fn waited_expiry(&self) -> Option<Instant> {
        self.delivery
            .iter()
            .filter_map(|q| q.waits_for())
            .filter_map(|id| self.neighbours.expiry_of(id))
            .min()
    }

    /// With [`Switches::sleepy_listens`](crate::node::Switches::sleepy_listens),
    /// when the queue is next offered to the nodes not heard to listen: a
    /// retry after the last, and none sooner than one after its oldest
    /// message came, which was offered then.
    pub(super) fn delivery_retry_at(&self) -> Option<Instant> {
        if !self.config.switches.sleepy_listens {
            return None;
        }
        let oldest = self.delivery.iter().map(|q| q.enqueued).min()?;
        Some(
            self.forwarding
                .delivery_retry_at
                .max(oldest + DELIVERY_RETRY),
        )
    }

    pub(super) fn delivery_retry(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.forwarding.delivery_retry_at = now + DELIVERY_RETRY;
        self.feed(true, now, emit);
    }

    /// When the send queue's feed, which `schedule` runs on every event,
    /// may next have a message to take by time alone: the bucket fits
    /// one, or the application's message set aside finds its place
    /// (`release_held`). A place in the inbox comes free only by a
    /// confirmation, after which the driver asks again. None while the
    /// node closes for a reboot, as then the feed does not run (`schedule`).
    pub(super) fn feed_wakeup(&self) -> Option<Instant> {
        if self.reboot() == Reboot::Closing {
            return None;
        }
        let held = self
            .queue
            .iter()
            .find(|o| o.held())
            .and_then(|h| self.room_for(h.message.dst_id()));
        earlier(self.forwarding.feed_at, held)
    }
}
