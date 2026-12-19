//! What became of the phones' messages (spec "Phone link", Sending,
//! Notices): a list for each pairing, kept across its links, and one for
//! the guests together, which any link that is no paired phone's reads
//! whole. In RAM alone: any reboot empties them.

use bark_link::phones::RECORDS;
use bark_link::{Kind, Notice};

use crate::given_back::List;

/// The kind as the log says it, `bench: notice …` and `notice …`.
pub const fn kind_text(kind: Kind) -> &'static str {
    match kind {
        Kind::NoWay => "no-way",
        Kind::Arrived => "arrived",
        Kind::NotThere => "not-there",
    }
}

/// Every phone's notices.
pub struct Notices {
    records: [bark_link::Notices; RECORDS],
    guests: bark_link::Notices,
}

impl Default for Notices {
    fn default() -> Self {
        Self::new()
    }
}

impl Notices {
    /// None for any phone.
    pub const fn new() -> Self {
        Notices {
            records: [bark_link::Notices::EMPTY; RECORDS],
            guests: bark_link::Notices::EMPTY,
        }
    }

    /// What became of a message, put first in `list`, which the tag of the
    /// message's record names (`GivenBacks::list`).
    pub fn told(&mut self, list: List, notice: Notice) {
        match list {
            List::Record(i) => self.records[i].told(notice),
            List::Guests => self.guests.told(notice),
        }
    }

    /// What a link reads, as `record`'s phone, or the guests' list as a
    /// link that is no paired phone's.
    pub fn read(&self, record: Option<usize>) -> &bark_link::Notices {
        match record {
            Some(i) => &self.records[i],
            None => &self.guests,
        }
    }

    /// The record at `i` changed hands: its notices are not the new
    /// pairing's.
    pub fn record_changed(&mut self, i: usize) {
        self.records[i] = bark_link::Notices::EMPTY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::given_back::GivenBacks;
    use bark_node::sender::Sender;
    use bark_proto::WireId;

    const LINKS: usize = RECORDS + 1;

    fn entry(id: u32, kind: Kind) -> Notice {
        Notice {
            msg_id: WireId(id),
            kind,
        }
    }

    fn arrived(id: u32) -> Notice {
        entry(id, Kind::Arrived)
    }

    fn ids(n: &bark_link::Notices) -> std::vec::Vec<u32> {
        n.iter().map(|e| e.msg_id.0).collect()
    }

    /// The newest 48, newest first.
    #[test]
    fn a_phone_reads_the_newest_48_newest_first() {
        let mut t = Notices::new();
        for id in 0..50 {
            t.told(List::Record(3), arrived(id));
        }
        assert_eq!(
            ids(t.read(Some(3))),
            (2..50).rev().collect::<std::vec::Vec<_>>()
        );
        assert!(t.read(Some(2)).is_empty());
        assert!(t.read(None).is_empty());
    }

    /// A pairing's notices, a no way among them, wait for its next link;
    /// a record that changes hands is emptied.
    #[test]
    fn a_pairings_are_kept_across_its_links_until_its_record_changes_hands() {
        let mut g = GivenBacks::<LINKS>::new();
        let mut t = Notices::new();
        let tag = g.tag(Some(4), None);
        g.ended(0);
        t.told(g.list(tag).unwrap(), arrived(7));
        t.told(g.list(tag).unwrap(), entry(8, Kind::NoWay));
        assert_eq!(ids(t.read(Some(4))), [8, 7]);
        assert_eq!(t.read(Some(4)).iter().next().unwrap().kind, Kind::NoWay);
        t.record_changed(4);
        assert!(t.read(Some(4)).is_empty());
    }

    /// The guests have one list, whatever their bits, kept when their
    /// links end, which every link that is no paired phone's reads whole,
    /// and no paired phone's link does.
    #[test]
    fn the_guests_have_one_list_that_outlasts_their_links() {
        let mut g = GivenBacks::<LINKS>::new();
        let mut t = Notices::new();
        let one = g.tag(None, Some(0x25));
        g.ended(8);
        let other = g.tag(None, Some(0x30));
        g.ended(8);
        t.told(g.list(one).unwrap(), arrived(1));
        t.told(g.list(other).unwrap(), entry(2, Kind::NoWay));
        t.told(g.list(one).unwrap(), entry(3, Kind::NotThere));
        assert_eq!(ids(t.read(None)), [3, 2, 1]);
        assert!(t.read(Some(0)).is_empty());
        // A guest of a tag never seen reads it too.
        let _ = g.tag(None, Some(0x01));
        assert_eq!(ids(t.read(None)), [3, 2, 1]);
    }

    /// The mailbox's replies, the bench's messages, a message with no
    /// sender kept and an ended pairing's reach no list.
    #[test]
    fn the_nodes_own_reach_no_list() {
        let mut g = GivenBacks::<LINKS>::new();
        let tag = g.tag(Some(0), None);
        for s in [Sender::Mailbox, Sender::Unknown, Sender::Bench] {
            assert_eq!(g.list(s.tag()), None);
        }
        g.record_changed(0);
        assert_eq!(g.list(tag), None);
    }

    #[test]
    fn kinds_read_as_the_log_says_them() {
        assert_eq!(kind_text(Kind::Arrived), "arrived");
        assert_eq!(kind_text(Kind::NotThere), "not-there");
        assert_eq!(kind_text(Kind::NoWay), "no-way");
    }
}
