//! The reboot into a new image (spec "Updates over the mesh", the
//! install): how near the driver is to it, when the node may reset
//! ([`Node::closed`]), what the driver keeps across the reboot
//! ([`Node::held`]) and puts back ([`Node::put_back`]).

use super::Node;
use crate::event::Reboot;
use crate::ids::{MsgId, NodeId};
use crate::position::Position;
use crate::radio::Channel;
use crate::tables::delivery::{Holds, Pushed, Queued};
use crate::tables::records::Record;
use crate::tables::send_queue::{Kind, Message, Outgoing, State, SEND_QUEUE};
use crate::time::{Duration, Instant};
use crate::wire::{NoticeKind, MAX_PAYLOAD};

/// A message the node holds, as a driver keeps it across a reboot: what
/// [`MsgId::of`] is taken of, so it is the same message after, and where it
/// was. Or a notice queued or held for a sleepy parent (spec "Notices"):
/// its kind and the message it tells of, the message's fields then empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held<'a> {
    /// Its destination's position.
    pub dst_pos: Position,
    /// Its destination node.
    pub dst_id: NodeId,
    /// Its payload.
    pub payload: &'a [u8],
    /// Its notify bit (spec "Notices").
    pub notify: bool,
    /// A notice of this kind of this message, in place of a message.
    pub notice: Option<(NoticeKind, MsgId)>,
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
    /// The application's own message, not yet taken by a first hop, in
    /// the regular room: it goes back as the application's own, given
    /// back to the sender its tag names as at any time.
    Own {
        /// Its sender's tag (`docs/core-interface.md`, "Application").
        tag: u8,
    },
    /// A forward, a return or a notice in the send queue.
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
        /// It went once in a flush to turn sleepy, which it does not again
        /// while it is held.
        flushed: bool,
    },
    /// In the delivery queue, waiting for a neighbour about to turn
    /// sleepy.
    Waiting {
        /// The neighbour.
        waits_for: NodeId,
        /// How long it had been queued.
        age: Duration,
    },
    /// A return or a notice held for a sleepy parent, to hand it in its
    /// window (spec "Return to parent").
    Return {
        /// The sleepy parent.
        parent: NodeId,
        /// How long it had been queued.
        age: Duration,
        /// It went once in a flush to turn sleepy.
        flushed: bool,
    },
    /// In the inbox, for the node's own application.
    Inbox {
        /// How long it had been queued.
        age: Duration,
    },
}

impl Held<'_> {
    /// What a notice's fields of a message hold.
    const NONE: Held<'static> = Held {
        dst_pos: Position { lat: 0, lon: 0 },
        dst_id: NodeId::NONE,
        payload: &[],
        notify: false,
        notice: None,
        hops: 0,
        wrong: 0,
        at: HeldAt::Own { tag: 0 },
    };

    /// Its long ID, taken of the message, as after the reboot; a notice's
    /// own.
    pub fn msg_id(&self) -> MsgId {
        match self.notice {
            Some((kind, of)) => of.notice(kind),
            None => MsgId::of(self.dst_pos, self.dst_id, self.payload),
        }
    }
}

impl Node {
    /// `UpdateStore::Reboot`: how near the driver is to the reboot.
    pub(super) fn set_reboot(&mut self, step: Reboot) {
        self.forwarding.reboot = step;
    }

    /// How near the driver is to rebooting into a staged image, as it
    /// last said: from [`Reboot::Soon`] the node takes no message from its
    /// application; closing, it begins no hand-over.
    pub fn reboot(&self) -> Reboot {
        self.forwarding.reboot
    }

    /// Whether an attempt of its own is on the radio, its channel checked
    /// or its frame on the air, or awaits its ACK.
    pub(super) fn attempting(&self) -> bool {
        self.in_flight()
            .is_some_and(|o| matches!(o.state, State::Radio | State::AwaitAck))
    }

    /// Whether the node, closing, may reset now: no attempt of its own is
    /// on the air or awaiting its ACK and it owes no ACK. A hand-over left
    /// off stays queued and is kept ([`Node::held`]).
    pub fn closed(&self) -> bool {
        self.reboot() == Reboot::Closing && !self.attempting() && !self.radio.replies.pending()
    }

    /// Every message the node holds at `now`, each once, in order: its send
    /// queue, its delivery queue and its inbox. A message on its way to a
    /// sleepy node, and a return held for a sleepy parent, are the delivery
    /// queue's.
    pub fn held(&self, now: Instant) -> impl Iterator<Item = Held<'_>> + '_ {
        let queued = self
            .queue
            .iter()
            .filter(|o| !o.kind.delivers())
            .map(move |o| {
                let id = o.msg_id();
                let notice = o.message.notice().map(|k| (k, o.message.record_id()));
                if let Some(notice) = notice {
                    // Routed by its message's record, kept with the tables.
                    return Held {
                        notice: Some(notice),
                        hops: 0,
                        wrong: 0,
                        at: HeldAt::Forward {
                            parent: None,
                            place: o.place,
                        },
                        ..Held::NONE
                    };
                }
                let record = self.records.get(id);
                let at = match self.own.id == Some(id) {
                    true => HeldAt::Own {
                        tag: record.and_then(Record::tag).unwrap_or_default(),
                    },
                    false => HeldAt::Forward {
                        parent: record.and_then(Record::parent),
                        place: o.place,
                    },
                };
                Held {
                    dst_pos: o.message.dst_pos(),
                    dst_id: o.message.dst_id(),
                    payload: o.message.payload(),
                    notify: o.message.notify(),
                    notice: None,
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
                notify: q.notify(),
                notice: q.notice().map(|k| (k, q.record_id())),
                hops: q.hops,
                wrong: q.wrong,
                at,
            }
        }
        let delivery = self.delivery.iter().map(move |q| {
            let age = now.since(q.enqueued);
            let at = match q.holds {
                Holds::Here { flushed, .. } if q.for_parent() => HeldAt::Return {
                    parent: q.node,
                    age,
                    flushed,
                },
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

    /// Put back a message [`Node::held`] gave, after [`Node::rebooted`]
    /// and [`Node::remember`], aged by the time away's longer end, or by
    /// the delivery TTL where it is not known, so that none is taken as
    /// fresher than it is. Returns whether it was put back.
    pub fn put_back(&mut self, m: &Held<'_>, now: Instant) -> bool {
        let ago = self
            .away_longer()
            .unwrap_or(self.config.numbers.delivery_ttl);
        let id = m.msg_id();
        // For `node`, its destination or the sleepy parent it returns to.
        let queued = |age: Duration, node: NodeId, holds: Holds| {
            let enqueued = now.as_micros().saturating_sub((ago + age).as_micros());
            Queued::new(
                id,
                m.dst_pos,
                node,
                m.payload,
                m.notify,
                Instant::from_micros(enqueued),
            )
            .map(|mut q| {
                q.dst_id = m.dst_id;
                q.hops = m.hops;
                q.wrong = m.wrong;
                q.holds = holds;
                q
            })
        };
        let here = |flushed| Holds::Here {
            flushed,
            relay_home: None,
        };
        if let Some((kind, of)) = m.notice {
            return self.put_back_notice((of, kind), m.at, ago, now);
        }
        match m.at {
            HeldAt::Own { .. } | HeldAt::Forward { .. } => self.put_back_to_send(m, now),
            HeldAt::Delivery { age, flushed } => {
                self.put_back_delivery(queued(age, m.dst_id, here(flushed)))
            }
            HeldAt::Waiting { waits_for, age } => {
                self.put_back_delivery(queued(age, m.dst_id, Holds::For(waits_for)))
            }
            HeldAt::Return {
                parent,
                age,
                flushed,
            } => self.put_back_delivery(queued(age, parent, here(flushed))),
            HeldAt::Inbox { age } => {
                let Some(q) = queued(age, m.dst_id, Holds::HERE) else {
                    return false;
                };
                self.delivered.insert(id, q.enqueued);
                self.inbox.push(q) == Pushed::Queued
            }
        }
    }

    /// Put back at `now` a message that was in the send queue, the
    /// application's own or one to send on, into the place it held: whether
    /// it was. The queue is empty at the boot, and what was kept held each
    /// place once, so that place is free. The application's own goes back
    /// as its own under its kept record or one made afresh with its
    /// sender's tag ([`Node::queue_own`]), taken already, so that nothing
    /// gates it; one to send on under its kept record or one made afresh
    /// with its parent.
    fn put_back_to_send(&mut self, m: &Held<'_>, now: Instant) -> bool {
        let place = match m.at {
            HeldAt::Forward { place, .. } => place,
            _ => 0,
        };
        let free = match place {
            0 => self.queue.regular() < SEND_QUEUE,
            k => self.queue.iter().all(|o| o.place != k),
        };
        if m.payload.len() > MAX_PAYLOAD || !free {
            return false;
        }
        let out = self.onward(
            Message::new(m.dst_pos, m.dst_id, m.payload, m.notify),
            (m.hops, m.wrong),
        );
        let id = m.msg_id();
        match m.at {
            HeldAt::Own { tag } => {
                // One set aside to deliver here, its record done, is set
                // aside again: it needs no neighbour.
                let aside = self.records.get(id).is_some_and(Record::done);
                let out = Outgoing {
                    state: if aside { State::Held } else { out.state },
                    ..out
                };
                let queued = self.queue_own(out, tag, now, &mut |_| {});
                self.forwarding.feed_due |= queued;
                queued
            }
            HeldAt::Forward { parent, .. } => {
                if self.records.get(id).is_none() {
                    // The table outnumbers what a node holds
                    // (`tables/records.rs`).
                    let Some(at) = self.record_place() else {
                        return false;
                    };
                    self.records
                        .put(at, Record::new(id, parent, (m.hops, m.wrong), now));
                }
                self.push_forward(out, place, now, &mut |_| {})
            }
            _ => false,
        }
    }

    /// The duty bucket's level at `now`, µs, negative for a debt, which a
    /// driver keeps across a reset (spec "Duty cycle cap").
    pub fn bucket(&self, now: Instant) -> i64 {
        self.radio.budget().level(now)
    }

    /// The bucket holds `level_us` µs at `now`, at most its depth, a debt
    /// below zero, as kept across a reset; call before the first event,
    /// `now` no later than that event's, and the bucket fills from `now`.
    pub fn set_bucket(&mut self, level_us: i64, now: Instant) {
        self.radio.set_budget(level_us, now);
    }

    /// Put back at `now` a notice of `kind` of `of` that was at `at`, kept
    /// `ago`: whether it was. One queued to send goes back to the regular
    /// room, routed by its message's record, which the tables kept; with
    /// none it is not put back.
    fn put_back_notice(
        &mut self,
        (of, kind): (MsgId, NoticeKind),
        at: HeldAt,
        ago: Duration,
        now: Instant,
    ) -> bool {
        match at {
            HeldAt::Forward { .. } => {
                let out = Outgoing::new(
                    Message::notice_of(of, kind),
                    0,
                    NodeId::NONE,
                    self.home,
                    self.forward_preamble(),
                    Kind::Forward,
                );
                let room = self.queue.regular() < SEND_QUEUE;
                room && self.records.get(of).is_some()
                    && self.push_forward(out, 0, now, &mut |_| {})
            }
            HeldAt::Return {
                parent,
                age,
                flushed,
            } => {
                let enqueued = now.as_micros().saturating_sub((ago + age).as_micros());
                let mut q = Queued::notice_of(of, kind, parent, Instant::from_micros(enqueued));
                q.holds = Holds::Here {
                    flushed,
                    relay_home: None,
                };
                self.put_back_delivery(Some(q))
            }
            _ => false,
        }
    }

    /// Put `q` back in the delivery queue: whether there was room.
    fn put_back_delivery(&mut self, q: Option<Queued>) -> bool {
        let Some(q) = q else {
            return false;
        };
        let pushed = self.delivery.push(q, self.delivery_claims()) == Pushed::Queued;
        self.forwarding.feed_due |= pushed;
        pushed
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::node::Config;
    use crate::Node;

    fn at(s: u64) -> Instant {
        Instant::ZERO + Duration::from_secs(s)
    }

    /// A message queued 100 s before it was kept and put back 59 s later
    /// has been queued 159 s: it is dropped at the delivery TTL from its
    /// queueing, and not before (spec "Delivery queue").
    #[test]
    fn a_queued_message_put_back_expires_on_time() {
        let config = Config::default();
        let ttl = config.numbers.delivery_ttl;
        let mut r = Node::new(config, 1);
        let node = NodeId([9; 6]);
        let dst_pos = Position::default();
        let id = |i: u32| MsgId::of(dst_pos, node, &i.to_be_bytes());
        let q = |i: u32, t: Instant| {
            Queued::new(id(i), dst_pos, node, &i.to_be_bytes(), false, t).unwrap()
        };
        r.delivery.push(q(1, at(1_000)), Default::default());
        let held: std::vec::Vec<_> = r.held(at(1_100)).collect();
        let HeldAt::Delivery { age, .. } = held[0].at else {
            panic!("not in the delivery queue");
        };
        assert_eq!(age, Duration::from_secs(100));
        let mut back = Node::new(config, 2);
        let away = Duration::from_secs(59);
        let exactly = crate::Away {
            shorter: away,
            longer: away,
        };
        back.rebooted(Some(exactly), None, at(5_000));
        assert!(back.put_back(&held[0], at(5_000)));
        let expires = at(5_000) + ttl - Duration::from_secs(159);
        assert_eq!(back.delivery.expires_at(None), Some(expires));
        let just_before = expires - Duration::from_millis(1);
        assert_eq!(back.delivery.expired(just_before, None), None);
        let gone = back.delivery.expired(expires, None).map(|q| q.msg_id);
        assert_eq!(gone, Some(id(1)));
    }

    /// A message with its notify bit set, kept in the delivery queue to
    /// deliver, waiting for a neighbour or held as a return for a sleepy
    /// parent, is put back with it set (spec "Notices": a node keeps the
    /// bit with each copy).
    #[test]
    fn a_message_put_back_in_the_delivery_queue_keeps_its_notify_bit() {
        let config = Config::default();
        let node = NodeId([9; 6]);
        let age = Duration::from_secs(5);
        let ats = [
            HeldAt::Delivery {
                age,
                flushed: false,
            },
            HeldAt::Waiting {
                waits_for: NodeId([8; 6]),
                age,
            },
            HeldAt::Return {
                parent: NodeId([7; 6]),
                age,
                flushed: false,
            },
        ];
        for at_ in ats {
            for notify in [false, true] {
                let m = Held {
                    dst_pos: Position::default(),
                    dst_id: node,
                    payload: b"asks",
                    notify,
                    at: at_,
                    ..Held::NONE
                };
                let mut back = Node::new(config, 2);
                let away = Duration::from_secs(10);
                let exactly = crate::Away {
                    shorter: away,
                    longer: away,
                };
                back.rebooted(Some(exactly), None, at(5_000));
                assert!(back.put_back(&m, at(5_000)), "{at_:?}");
                let q = back.delivery.iter().find(|q| q.msg_id == m.msg_id());
                assert_eq!(q.map(Queued::notify), Some(notify), "{at_:?}");
            }
        }
    }

    /// A message with its notify bit set, queued for a node, kept across an install
    /// whose time away passes the delivery TTL: it is dropped at the first
    /// step, and as its record, active no later than its queueing, was not
    /// kept either, no not-there notice begins (spec "Updates over the
    /// mesh", the install; "Notices", Where one begins). With a time away
    /// short of it, the notice begins at the age.
    #[test]
    fn a_time_away_past_the_ttl_drops_a_queued_message_and_begins_no_notice() {
        use crate::event::{Action, DropReason, Event, Trace};
        use crate::node::Core;
        let config = Config::default();
        let ttl = config.numbers.delivery_ttl;
        let parent = NodeId([4; 6]);
        let node = NodeId([9; 6]);
        let dst_pos = Position::default();
        for away in [Duration::from_secs(400), Duration::from_secs(700)] {
            let mut r = Node::new(config, 1);
            let id = MsgId::of(dst_pos, node, b"asks");
            let place = r.record_place().unwrap();
            r.records.put(
                place,
                Record::new(id, Some((parent, r.home)), (2, 0), at(1_000)),
            );
            let q = Queued::new(id, dst_pos, node, b"asks", true, at(1_000)).unwrap();
            r.delivery.push(q, Default::default());
            let now = at(1_100);
            let held: std::vec::Vec<_> = r.held(now).collect();
            let kept: std::vec::Vec<_> = r.remembered(now).collect();
            let mut back = Node::new(config, 2);
            let later = at(5_000);
            let exactly = crate::Away {
                shorter: away,
                longer: away,
            };
            back.rebooted(Some(exactly), None, later);
            let restored = kept.iter().filter(|k| back.remember(k, later)).count();
            assert!(back.put_back(&held[0], later));
            let mut traces = std::vec::Vec::new();
            let ages = later + ttl - Duration::from_secs(100) - away;
            let t = later.max(ages);
            back.handle(Event::Wakeup, t, &mut |a| {
                if let Action::Trace(x) = a {
                    traces.push(x)
                }
            });
            let expired = Trace::Dropped {
                msg_id: id,
                reason: DropReason::QueueExpired,
            };
            let begun = traces
                .iter()
                .any(|x| matches!(x, Trace::NoticeBegun { .. }));
            assert!(traces.contains(&expired), "{away:?}: {traces:?}");
            assert_eq!(restored == 1, away < ttl - Duration::from_secs(100));
            assert_eq!(begun, restored == 1, "{away:?}: {traces:?}");
        }
    }

    /// The bucket's level kept across a reset comes back as it was, filled
    /// from then on, and never past the depth (spec "Duty cycle cap").
    #[test]
    fn the_buckets_level_comes_back_as_kept() {
        use crate::tables::budget::{refill_time, DEPTH};
        let us = |d: Duration| d.as_micros() as i64;
        let mut r = Node::new(Config::default(), 1);
        assert_eq!(r.bucket(at(10)), us(DEPTH), "full at boot");
        let level = Duration::from_millis(250);
        r.set_bucket(us(level), at(10));
        assert_eq!(r.bucket(at(10)), us(level));
        let full_at = at(10) + refill_time(DEPTH - level);
        assert!(r.bucket(full_at - Duration::from_secs(1)) < us(DEPTH));
        assert_eq!(r.bucket(full_at + Duration::from_millis(1)), us(DEPTH));
        r.set_bucket(us(DEPTH + DEPTH), at(20));
        assert_eq!(r.bucket(at(20)), us(DEPTH), "never past the depth");
        // A debt, from a frame the bucket did not allow, comes back as one.
        r.set_bucket(-us(level), at(30));
        assert_eq!(r.bucket(at(30)), -us(level));
        assert!(!r
            .radio
            .budget()
            .would_allow(Duration::from_micros(1), at(30)));
        assert_eq!(r.bucket(at(30) + refill_time(level)), 0);
    }
}
