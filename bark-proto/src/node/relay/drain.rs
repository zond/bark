//! The drain before a reboot into a new image (spec "Send queue",
//! "Updates over the mesh"), and what the driver keeps across the reboot
//! ([`Node::held`]) and puts back ([`Node::put_back`]).

use super::Node;
use crate::ids::{MsgId, NodeId};
use crate::position::Position;
use crate::radio::Channel;
use crate::tables::delivery::{Holds, Pushed, Queued};
use crate::tables::records::Record;
use crate::tables::send_queue::{Message, SEND_QUEUE};
use crate::time::{Duration, Instant, Mark};
use crate::wire::MAX_PAYLOAD;

/// A message the node holds, as a driver keeps it across a reboot: what
/// [`MsgId::of`] is taken of, so it is the same message after, and where it
/// was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held<'a> {
    /// Its destination's position.
    pub dst_pos: Position,
    /// Its destination node.
    pub dst_id: NodeId,
    /// Its payload.
    pub payload: &'a [u8],
    /// The count it goes on from (spec "Hop count").
    pub hops: crate::wire::Hops,
    /// The wrong-hop count it goes on from.
    pub wrong: u8,
    /// Where it was.
    pub at: HeldAt,
}

/// Where a held message was, and so where it goes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldAt {
    /// The application's own message, not yet taken by a first hop: the
    /// driver offers it again as the application's.
    Own,
    /// A forward or a return in the send queue.
    Forward {
        /// The neighbour it came from and its home channel then (spec
        /// "Return to parent"); `None` where the search began here.
        parent: Option<(NodeId, Channel)>,
        /// The send-queue place it held; 0 the regular room.
        place: u8,
    },
    /// In the delivery queue, to deliver from here.
    Delivery {
        /// How long it had been queued.
        age: Duration,
        /// It went once with the long preamble after a far fix.
        flushed: bool,
    },
    /// In the delivery queue, waiting for a neighbour leaving the air.
    Waiting {
        /// The neighbour.
        waits_for: NodeId,
        /// How long it had been queued.
        age: Duration,
    },
    /// In the inbox, for the node's own application.
    Inbox {
        /// How long it had been queued.
        age: Duration,
    },
}

impl Held<'_> {
    /// Its long ID, taken of the message, as after the reboot.
    pub fn msg_id(&self) -> MsgId {
        MsgId::of(self.dst_pos, self.dst_id, self.payload)
    }
}

impl<const H: usize, const Q: usize> Node<H, Q> {
    /// `UpdateStore::Drain`: take no message from now, or take them again.
    pub(super) fn drain(&mut self, on: bool, now: Instant) {
        let from = &mut self.forwarding.drain_from;
        *from = match on {
            true => Some(from.map_or(Mark::of(now), |f| f.min(Mark::of(now)))),
            false => None,
        };
    }

    /// Whether it drains for a reboot: it takes no message.
    pub fn draining(&self) -> bool {
        self.forwarding.drain_from.is_some()
    }

    /// Whether it is about to leave the air, for a reboot or to turn sleepy
    /// (spec "Packet formats", "Next hop").
    pub fn leaving_air(&self) -> bool {
        self.draining() || self.leaving()
    }

    /// Whether the node, draining, may reboot at `now`: it holds nothing a
    /// reset would lose but returns, which a reboot drops, or it has
    /// drained for the delivery TTL, by when every queued message has
    /// waited that long for its node (spec "Delivery queue", "Send queue").
    pub fn drained(&self, now: Instant) -> bool {
        let Some(from) = self.forwarding.drain_from else {
            return false;
        };
        let since = from.at();
        // A return held for a sleepy parent is lost to the reboot whether
        // or not it waits (`held_returns`).
        let returns = |o: &crate::tables::send_queue::Outgoing| {
            o.kind.delivers() && o.to != o.message.dst_id()
        };
        let empty = self.queue.iter().all(returns)
            && self.delivery.iter().all(Queued::returns)
            && self.inbox.is_empty()
            && !self.radio.replies.taking();
        empty || now.since(since) >= self.config.numbers.delivery_ttl
    }

    /// Every message the node holds at `now`, each once, in order: its send
    /// queue, its delivery queue and its inbox. A message on its way to a
    /// sleepy node is the delivery queue's. A return held for a sleepy
    /// parent is not: the reboot drops it ([`Node::held_returns`];
    /// spec "Return to parent").
    pub fn held(&self, now: Instant) -> impl Iterator<Item = Held<'_>> + '_ {
        let queued = self
            .queue
            .iter()
            .filter(|o| !o.kind.delivers())
            .map(move |o| {
                let id = o.msg_id();
                let record = self.records.get(id);
                let at = match self.own.id == Some(id) {
                    true => HeldAt::Own,
                    false => HeldAt::Forward {
                        parent: record.and_then(Record::parent),
                        place: o.place,
                    },
                };
                Held {
                    dst_pos: o.message.dst_pos(),
                    dst_id: o.message.dst_id(),
                    payload: o.message.payload(),
                    // It carries the count received plus one until its
                    // hand-over stamps it (`relay/forward.rs`).
                    hops: record.map_or(o.hops.saturating_sub(1), Record::highest_hops),
                    wrong: record.map_or(o.wrong, Record::highest_wrong),
                    at,
                }
            });
        fn held(q: &Queued, at: HeldAt) -> Held<'_> {
            Held {
                dst_pos: q.dst_pos,
                dst_id: q.dst_id,
                payload: q.payload(),
                hops: q.hops,
                wrong: q.wrong,
                at,
            }
        }
        let delivery = self.delivery.iter().filter(|q| !q.returns()).map(move |q| {
            let age = now.since(q.enqueued);
            let at = match q.holds {
                Holds::Here { flushed, .. } => HeldAt::Delivery { age, flushed },
                Holds::For(waits_for) => HeldAt::Waiting { waits_for, age },
            };
            held(q, at)
        });
        let inbox = self.inbox.iter().map(move |q| {
            let at = HeldAt::Inbox {
                age: now.since(q.enqueued),
            };
            held(q, at)
        });
        queued.chain(delivery).chain(inbox)
    }

    /// The returns it holds for sleepy parents: those [`Node::held`] leaves
    /// out, as a reboot into a new image drops them
    /// (`DropReason::ReturnRebooted`; spec "Return to parent"), for the
    /// driver's log.
    pub fn held_returns(&self) -> impl Iterator<Item = MsgId> + '_ {
        self.delivery
            .iter()
            .filter(|q| q.returns())
            .map(|q| q.msg_id)
    }

    /// Put back a message [`Node::held`] gave, taken `ago` before `now`;
    /// call after [`Node::remember`] and before the first event. Returns
    /// whether it was put back; the application's own never is, as the
    /// driver offers it again.
    pub fn put_back(&mut self, m: &Held<'_>, ago: Duration, now: Instant) -> bool {
        let id = m.msg_id();
        let queued = |age: Duration| {
            let enqueued = now.as_micros().saturating_sub((ago + age).as_micros());
            Queued::new(
                id,
                m.dst_pos,
                m.dst_id,
                m.payload,
                Instant::from_micros(enqueued),
            )
            .map(|mut q| {
                q.hops = m.hops;
                q.wrong = m.wrong;
                q
            })
        };
        match m.at {
            HeldAt::Own => false,
            HeldAt::Forward { parent, place } => {
                if m.payload.len() > MAX_PAYLOAD {
                    return false;
                }
                let out = self.onward(
                    Message::new(m.dst_pos, m.dst_id, m.payload),
                    (m.hops, m.wrong),
                );
                let free = match place {
                    0 => self.queue.regular() < SEND_QUEUE,
                    k => self.queue.iter().all(|o| o.place != k),
                };
                let place = match free {
                    true => place,
                    false => {
                        match self.admit(out.airtime(), Some(Duration::ZERO), m.hops, false, now) {
                            Ok(k) => k,
                            Err(_) => return false,
                        }
                    }
                };
                if self.records.get(id).is_none() {
                    // The table outnumbers what a node holds
                    // (`tables/records.rs`).
                    let Some(at) = self.record_place() else {
                        return false;
                    };
                    self.records
                        .put(at, Record::new(id, parent, (m.hops, m.wrong), now));
                }
                self.push_forward(out, place, now)
            }
            HeldAt::Delivery { age, .. } | HeldAt::Waiting { age, .. } => {
                let Some(mut q) = queued(age) else {
                    return false;
                };
                q.holds = match m.at {
                    HeldAt::Waiting { waits_for, .. } => Holds::For(waits_for),
                    _ => Holds::Here {
                        flushed: matches!(m.at, HeldAt::Delivery { flushed: true, .. }),
                        relay_home: None,
                    },
                };
                let pushed = self.delivery.push(q) == Pushed::Queued;
                self.forwarding.feed_due |= pushed;
                pushed
            }
            HeldAt::Inbox { age } => {
                let Some(q) = queued(age) else {
                    return false;
                };
                self.delivered.insert(id, q.enqueued);
                self.inbox.push(q) == Pushed::Queued
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::node::Config;
    use crate::Relay;

    fn at(s: u64) -> Instant {
        Instant::ZERO + Duration::from_secs(s)
    }

    /// A message queued 100 s before it was kept and put back 59 s later
    /// has been queued 159 s: it turns stale at the delivery TTL from its
    /// queueing, and not before.
    #[test]
    fn a_queued_message_put_back_expires_on_time() {
        let config = Config::default();
        let ttl = config.numbers.delivery_ttl;
        let mut r = Relay::new(config, 1);
        let node = NodeId([9; 6]);
        let dst_pos = Position::default();
        let id = |i: u32| MsgId::of(dst_pos, node, &i.to_be_bytes());
        let q =
            |i: u32, t: Instant| Queued::new(id(i), dst_pos, node, &i.to_be_bytes(), t).unwrap();
        r.delivery.push(q(1, at(1_000)));
        let held: std::vec::Vec<_> = r.held(at(1_100)).collect();
        let HeldAt::Delivery { age, .. } = held[0].at else {
            panic!("not in the delivery queue");
        };
        assert_eq!(age, Duration::from_secs(100));
        let mut back = Relay::new(config, 2);
        let away = Duration::from_secs(59);
        assert!(back.put_back(&held[0], away, at(5_000)));
        let stale = at(5_000) + ttl - Duration::from_secs(159);
        assert_eq!(back.delivery.stale_from(), Some(stale));
        for i in 2..=crate::tables::delivery::DELIVERY_QUEUE as u32 {
            back.delivery.push(q(i, at(5_000)));
        }
        let just_before = stale - Duration::from_millis(1);
        assert_eq!(back.delivery.make_room(just_before), None);
        let gone = back.delivery.make_room(stale).map(|q| q.msg_id);
        assert_eq!(gone, Some(id(1)));
    }
}
