//! The neighbour table and the message records, kept across the reboot
//! into a new image (spec "Updates over the mesh"), beside what the node
//! holds ([`Node::held`]): without them a node just back knows no way on for
//! what it carries, and a return to it finds no record.
//!
//! Each instant is kept as an age at the moment the tables were taken, and
//! put back that age plus the time away: each entry ages as if the node had
//! heard nothing meanwhile, so nothing is taken as fresher than it is.

use super::Node;
use crate::ids::MsgId;
use crate::node::{heartbeat_interval, Config};
use crate::tables::kept::Then;
use crate::tables::neighbours::{NeighbourParams, Neighbours, KEPT_LEN as NEIGHBOUR_LEN};
use crate::tables::records::KEPT_LEN as RECORD_LEN;
use crate::time::{Duration, Instant};

/// One entry kept across a reset, in the core's own encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// A neighbour-table entry, with its slot.
    Neighbour([u8; NEIGHBOUR_LEN]),
    /// A message record.
    Record([u8; RECORD_LEN]),
}

/// The longest a kept entry counts for after it was last renewed: the
/// longest neighbour expiry (an anchorless sleepy one's, 1 200.9 s by
/// default, spec "Neighbour table") or the delivery TTL. A driver whose
/// clock starts at its reset puts the core's epoch at least this before
/// it: an entry still alive after the time away was renewed less than this
/// before, so it has an instant, and an older one has expired.
pub const fn remembered_within(config: &Config) -> Duration {
    let p = NeighbourParams::from_config(config);
    let mut d = config.numbers.delivery_ttl.as_micros();
    let expiries = [
        p.expire_after,
        p.sleepy_expire_after,
        p.anchorless_expire_after,
    ];
    let mut k = 0;
    while k < expiries.len() {
        if expiries[k].as_micros() > d {
            d = expiries[k].as_micros();
        }
        k += 1;
    }
    Duration::from_micros(d)
}

impl Node {
    /// What to keep across a reset at `now`: every neighbour entry, then
    /// every record within the delivery TTL of its last activity or of a
    /// message whose notice is queued or held here, which [`Node::held`]
    /// keeps and its record routes, but the application's own message's,
    /// which the application offers again.
    pub fn remembered(&self, now: Instant) -> impl Iterator<Item = Kept> + '_ {
        let own = self.own.id;
        let noticed = move |id: MsgId| {
            let queued = self.queue.iter().map(|o| &o.message);
            let queued = queued
                .filter(|m| m.notice().is_some())
                .map(|m| m.record_id());
            let held = self.delivery.iter().filter(|q| q.notice().is_some());
            queued.chain(held.map(|q| q.record_id())).any(|of| of == id)
        };
        self.neighbours.kept(now).map(Kept::Neighbour).chain(
            self.records
                .kept(
                    self.config.numbers.delivery_ttl,
                    noticed,
                    move |id: MsgId| Some(id) == own,
                    now,
                )
                .map(Kept::Record),
        )
    }

    /// Put back an entry [`Node::remembered`] gave, after
    /// [`Node::rebooted`], aged by the time away's longer end: whether it
    /// was kept. None is where the time away is not known. Expired entries
    /// and those from before the clock's epoch are dropped. Heartbeat
    /// slots that passed meanwhile pass unheard with no reading, as any the
    /// radio was away for (spec "Heartbeat").
    pub fn remember(&mut self, kept: &Kept, now: Instant) -> bool {
        let Some(ago) = self.away_longer() else {
            return false;
        };
        let then = Then::before(now, ago);
        match kept {
            Kept::Record(b) => self
                .records
                .restore(b, then, self.config.numbers.delivery_ttl, now),
            Kept::Neighbour(b) => {
                let Some(mut n) = self.neighbours.restore(b, then, &self.plane, now).copied()
                else {
                    return false;
                };
                let interval = heartbeat_interval(n.id, &self.config);
                while self.slot_window(&n).is_some_and(|(from, _)| from <= now) {
                    let next = Neighbours::next_beat(&n, interval, self.home);
                    self.neighbours.slot_passed(n.id, next, self.home);
                    n = *self.neighbours.get(n.id).expect("just put back");
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::ids::NodeId;
    use crate::position::Position;
    use crate::radio::Channel;
    use crate::tables::neighbours::NEIGHBOURS;
    use crate::tables::records::{Record, RECORDS};
    use crate::wire::Heartbeat;
    use crate::Node;
    use std::vec::Vec;

    fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn at(secs: u64) -> Instant {
        Instant::ZERO + s(secs)
    }

    /// Neighbour `i` heard at `now`, a relay on channel `i` mod 13.
    fn hear(r: &mut Node, i: u32, now: Instant) {
        let position = Position {
            lat: 1_000 * i as i32,
            lon: -700 * i as i32,
        };
        let hb = Heartbeat {
            sent: 0,
            role: match (i % 10, i % 4 == 3) {
                (1, _) => crate::wire::HeartbeatRole::Sleepy,
                (6, _) => crate::wire::HeartbeatRole::Anchorless,
                (_, true) => crate::wire::HeartbeatRole::Leaving,
                (_, false) => crate::wire::HeartbeatRole::Relay,
            },
            carried: i % 7 == 2,
            ping: false,
            timing: (i % 5 != 1).then_some(0),
            home: Channel::new((i % 13) as u8).unwrap(),
            formats: crate::wire::Formats::OURS,
            map_point: i.is_multiple_of(3),
            id: NodeId::from_u64(100 + i as u64),
            short: position.short(),
            section: None,
        };
        let plane = r.plane;
        r.neighbours
            .heard(&hb, position, -90 + i as i16 % 20, &plane, now, r.hearer());
    }

    fn record(r: &mut Node, id: u32, now: Instant) {
        let parent = id
            .is_multiple_of(2)
            .then(|| (NodeId::from_u64(id as u64), Channel::new(3).unwrap()));
        let mut rec = Record::new(
            MsgId::test(id),
            parent,
            (id % 9 * 30_000, (id % 7) as u8),
            now,
        );
        rec.handed_to(id as usize % NEIGHBOURS);
        rec.received(NodeId::from_u64(7 + id as u64), (4, 2), now);
        let at = r.records.place(|_| false).unwrap();
        r.records.put(at, rec);
    }

    fn taken(r: &Node, now: Instant) -> Vec<Kept> {
        r.remembered(now).collect()
    }

    fn put_back(r: &mut Node, kept: &[Kept], ago: Duration, now: Instant) -> usize {
        let exactly = crate::Away {
            shorter: ago,
            longer: Some(ago),
        };
        r.rebooted(exactly, None, now);
        kept.iter().filter(|k| r.remember(k, now)).count()
    }

    #[test]
    fn a_full_table_and_every_record_come_back() {
        let config = Config::default();
        let mut r = Node::new(config, 1);
        let now = at(1_000);
        for i in 0..NEIGHBOURS as u32 {
            hear(&mut r, i, now - s(u64::from(i)));
        }
        let id = NodeId::from_u64(100);
        r.neighbours.failed(id, now);
        // A whole millisecond, so that its rounding later changes nothing.
        r.neighbours.refused(id, now + s(2));
        r.neighbours.refused(NodeId::from_u64(101), now + s(20));
        r.neighbours.told(NodeId::from_u64(102), s(5));
        for k in 0..RECORDS as u32 {
            record(&mut r, k, now - Duration::from_millis(u64::from(k) * 100));
        }
        let kept = taken(&r, now);
        assert_eq!(kept.len(), NEIGHBOURS + RECORDS);
        let mut back = Node::new(config, 2);
        assert_eq!(put_back(&mut back, &kept, Duration::ZERO, now), kept.len());
        for slot in 0..NEIGHBOURS {
            // A heartbeat heard before the reboot is in no listen after it.
            let a = r
                .neighbours
                .slot(slot)
                .map(|&n| crate::tables::neighbours::Neighbour {
                    beat_in_listen: false,
                    ..n
                });
            assert_eq!(a.as_ref(), back.neighbours.slot(slot), "slot {slot}");
        }
        for k in 0..RECORDS as u32 {
            assert_eq!(
                r.records.get(MsgId::test(k)),
                back.records.get(MsgId::test(k))
            );
        }
    }

    #[test]
    fn every_instant_moves_by_the_time_away() {
        let config = Config::default();
        let mut r = Node::new(config, 3);
        let now = at(5_000);
        hear(&mut r, 0, now - s(100));
        let id = NodeId::from_u64(100);
        r.neighbours.refused(id, now + s(30));
        // Its slots are known: one was heard 100 s before.
        let home = r.home;
        r.neighbours
            .slot_heard(id, home, now - s(100), Duration::ZERO, s(10));
        let rssi = r.neighbours.get(id).unwrap().rssi;
        record(&mut r, 1, now - s(50));
        let kept = taken(&r, now);
        // The tables were taken 60 s before the new clock's 2 000 s.
        let mut back = Node::new(config, 4);
        let later = at(2_000);
        assert_eq!(put_back(&mut back, &kept, s(60), later), 2);
        let n = back.neighbours.get(id).unwrap();
        assert_eq!(n.last_heard, later - s(160));
        assert_eq!(n.banned_until, later - s(30), "the ban ran on");
        assert_eq!(
            back.records.get(MsgId::test(1)).unwrap().last_active(),
            later - s(110)
        );
        // Its heartbeat came due on this channel while the node was off:
        // it passed with no reading, and the next is ahead.
        assert_eq!(n.rssi, rssi);
        let (from, _) = back.slot_window(n).unwrap();
        assert!(from > later);
        assert!(n.beat_at > later - s(160));
    }

    #[test]
    fn an_entry_that_expires_meanwhile_is_dropped() {
        let config = Config::default();
        let expiry = NeighbourParams::from_config(&config).expire_after;
        assert_eq!(expiry, s(390));
        let mut r = Node::new(config, 5);
        let now = at(5_000);
        hear(&mut r, 0, now - s(300));
        let kept = taken(&r, now);
        let mut back = Node::new(config, 6);
        assert_eq!(put_back(&mut back, &kept, s(89), now), 1, "301 s + 89 s");
        let mut back = Node::new(config, 6);
        assert_eq!(put_back(&mut back, &kept, s(90), now), 0, "300 s + 90 s");
        assert!(back.neighbours.is_empty());
    }

    #[test]
    fn a_record_past_the_delivery_ttl_is_not_kept() {
        let config = Config::default();
        assert_eq!(config.numbers.delivery_ttl, s(600));
        let mut r = Node::new(config, 7);
        let now = at(5_000);
        record(&mut r, 1, now - s(600));
        record(&mut r, 2, now - s(590));
        let kept = taken(&r, now);
        assert_eq!(kept.len(), 1, "600 s idle is past the TTL");
        let mut back = Node::new(config, 8);
        assert_eq!(put_back(&mut back, &kept, s(9), now), 1);
        let mut back = Node::new(config, 8);
        assert_eq!(put_back(&mut back, &kept, s(10), now), 0, "590 s + 10 s");
        assert!(back.records.is_empty());
    }

    /// spec "Updates over the mesh", the install; "Notices": a notice
    /// queued or held is kept, so the record that routes it is kept
    /// whatever its age, as last active, which the notice does not touch.
    /// Here the not-there notice of a message queued at 1 000 s begins at
    /// the delivery TTL and waits; the install comes 10 s later.
    #[test]
    fn the_record_of_a_queued_notice_is_kept_whatever_its_age() {
        use crate::wire::NoticeKind;
        let config = Config::default();
        let ttl = config.numbers.delivery_ttl;
        let mut r = Node::new(config, 11);
        record(&mut r, 2, at(1_000));
        let of = MsgId::test(2);
        record(&mut r, 4, at(1_000));
        let now = at(1_000) + ttl + s(10);
        r.begin_notice(of, NoticeKind::NotThere, true, now, &mut |_| {});
        let notice = of.notice(NoticeKind::NotThere);
        assert!(r.queue.iter().any(|o| o.msg_id() == notice), "queued");
        let held: Vec<_> = r.held(now).collect();
        assert_eq!(held.len(), 1);
        let kept = taken(&r, now);
        assert_eq!(kept.len(), 1, "the other record is past the TTL");
        for (ago, later, last_active) in [
            (s(30), at(5_000), at(5_000) - s(30) - ttl - s(10)),
            // Before the epoch of a clock started 100 s ago: its oldest.
            (s(30), at(100), Instant::ZERO),
        ] {
            let mut back = Node::new(config, 12);
            assert_eq!(put_back(&mut back, &kept, ago, later), 1);
            let r = back.records.get(of).expect("its record");
            assert_eq!(r.last_active(), last_active);
            assert!(back.put_back(&held[0], later));
            assert!(back.queue.iter().any(|o| o.msg_id() == notice), "back");
        }
    }

    #[test]
    fn an_entry_from_before_the_epoch_is_dropped() {
        let config = Config::default();
        let mut r = Node::new(config, 9);
        let now = at(5_000);
        hear(&mut r, 0, now - s(10));
        record(&mut r, 1, now - s(10));
        let kept = taken(&r, now);
        // A clock that started 30 s ago, the tables taken 25 s before it.
        let mut back = Node::new(config, 10);
        assert_eq!(put_back(&mut back, &kept, s(55), at(30)), 0);
    }

    #[test]
    fn the_longest_a_kept_entry_counts() {
        // An anchorless neighbour's: 26 beat periods of 600 s / 13 and a
        // heartbeat's lag (spec "Neighbour table").
        let d = remembered_within(&Config::DEFAULT);
        assert_eq!(d.as_millis(), 1_200_000 + 872);
    }
}
