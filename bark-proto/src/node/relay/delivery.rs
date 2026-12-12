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
use crate::event::{Action, Delivery, DropReason, Refused, Trace};
use crate::ids::{MsgId, NodeId};
use crate::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS};
use crate::sniff::LONG_PREAMBLE_SYMBOLS;
use crate::tables::budget::REPLY_RESERVE;
use crate::tables::delivery::{Holds, Queued};
use crate::tables::send_queue::{Kind, Outgoing};
use crate::time::{earlier, Duration, Instant};
use crate::wire::{data_header_len, Hops, MAX_HOPS};

/// How often a delivery is tried again under `sleepy_listens`, besides the
/// retry on each beat; for that research switch only.
const DELIVERY_RETRY: Duration = Duration::from_secs(60);

/// The count a message that arrived with `hops` goes on with.
pub(super) fn onward(hops: Hops) -> Hops {
    hops.saturating_add(1).min(MAX_HOPS)
}

impl<const H: usize, const Q: usize> Node<H, Q> {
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
        // but a return, which never goes so and keeps nothing newer
        // waiting (spec "Return to parent").
        let early = !listens && !self.config.switches.sleepy_listens && !n.missed();
        if !listens && !early {
            return Ok(());
        }
        let Some(q) = self
            .delivery
            .iter()
            .find(|q| q.node == node && !q.waits() && !(early && q.returns()))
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
    pub(super) fn feed(&mut self, retry: bool, now: Instant) {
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
                if let Err(at) = self.try_deliver(node, retry, now) {
                    self.forwarding.feed_at = at;
                    return;
                }
            }
            i += 1;
        }
        if let Err(at) = self.feed_direct(now) {
            self.forwarding.feed_at = at;
        }
    }

    /// Hand `node`'s oldest message to the send queue as [`Self::feed`]
    /// would.
    pub(super) fn deliver_now(&mut self, node: NodeId, now: Instant) {
        if let Err(Some(at)) = self.try_deliver(node, false, now) {
            self.forwarding.feed_at = Some(self.forwarding.feed_at.map_or(at, |t| t.min(at)));
        }
    }

    /// `node` ACKed `msg_id`: it listens one hand-over for the next.
    pub(super) fn delivered_to(
        &mut self,
        msg_id: MsgId,
        node: NodeId,
        by: Delivery,
        now: Instant,
        emit: &mut dyn FnMut(Action),
    ) {
        self.delivery.remove(msg_id);
        self.delivered.insert(msg_id, now);
        self.heard.took(node, now);
        emit(Action::Trace(Trace::Delivered { msg_id, node, by }));
        self.deliver_now(node, now);
    }

    /// Hand the send queue the next message that goes whether or not its
    /// node is in a window, one at a time: to a node heard as a relay, or
    /// the flush once this node is far or leaving (spec "Delivery").
    /// Returns when the bucket will fit it, if only the bucket lacks.
    fn feed_direct(&mut self, now: Instant) -> Result<(), Option<Instant>> {
        if self.queue.iter().any(|o| o.kind == Kind::Direct) {
            return Ok(());
        }
        // At a first far fix, or once it is leaving to turn sleepy.
        let far = self.far() || self.leaving();
        let queued = |q: &Queued| self.queue.iter().any(|o| o.msg_id() == q.msg_id);
        let Some(q) = self
            .delivery
            .iter()
            .find(|q| {
                // A return goes in a turn to sleepy's flush alone (spec
                // "Return to parent").
                let Holds::Here {
                    flushed,
                    relay_home,
                } = q.holds
                else {
                    return false;
                };
                let flush = far && !flushed && (!q.returns() || self.leaving());
                (relay_home.is_some() || flush) && !queued(q)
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

    /// Make a place in the full delivery queue for a message arriving at
    /// `now`, if a stale one or a held return can give it up
    /// (spec "Delivery queue").
    pub(super) fn make_room(&mut self, now: Instant, emit: &mut dyn FnMut(Action)) {
        let Some(q) = self.delivery.make_room(now) else {
            return;
        };
        // A hand-over of it not yet on its way goes with it.
        let id = q.msg_id;
        let active = !self.handover_idle();
        self.queue
            .retain(|current, o| (current && active) || !o.kind.delivers() || o.msg_id() != id);
        self.forwarding.feed_due = true;
        let reason = match q.returns() {
            true => DropReason::ReturnEvicted,
            false => DropReason::QueueExpired,
        };
        emit(Action::Trace(Trace::Dropped { msg_id: id, reason }));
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

    pub(super) fn delivery_retry(&mut self, now: Instant) {
        self.forwarding.delivery_retry_at = now + DELIVERY_RETRY;
        self.feed(true, now);
    }

    /// When the send queue's feed, which `schedule` runs on every event,
    /// may next have a message to take by time alone: the bucket fits
    /// one, or a message of its own finds a place (`release_held`).
    pub(super) fn feed_wakeup(&self) -> Option<Instant> {
        let held = self
            .queue
            .iter()
            .any(Outgoing::held)
            .then(|| earlier(self.delivery.stale_from(), self.inbox.stale_from()))
            .flatten();
        earlier(self.forwarding.feed_at, held)
    }
}
