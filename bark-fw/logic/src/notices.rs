//! What the notices told each phone of its messages (spec "Phone link",
//! Sending, Notices): a list for each pairing, kept across its links, and
//! one for the guest's link, the one guest a public node serves at a time
//! (spec "Public nodes"). In RAM alone: any reboot empties them.

use bark_link::phones::RECORDS;
use bark_link::Notice;
use bark_proto::NoticeKind;

use crate::given_back::To;

/// The kind as the log says it, `bench: notice …` and `notice …`.
pub const fn kind_text(kind: NoticeKind) -> &'static str {
    match kind {
        NoticeKind::Arrived => "arrived",
        NoticeKind::NotThere => "not-there",
    }
}

/// Every phone's notices.
pub struct Notices {
    records: [bark_link::Notices; RECORDS],
    guest: bark_link::Notices,
    /// The slot of the guest's link that `guest` is for.
    guest_slot: Option<usize>,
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
            guest: bark_link::Notices::EMPTY,
            guest_slot: None,
        }
    }

    /// A notice for the phone `to`, which the tag of the message's record
    /// names (`GivenBacks::whose`), put first in its list.
    pub fn told(&mut self, to: To, notice: Notice) {
        match to {
            To::Record(i) => self.records[i].told(notice),
            To::Guest(slot) => {
                if self.guest_slot != Some(slot) {
                    self.guest = bark_link::Notices::EMPTY;
                    self.guest_slot = Some(slot);
                }
                self.guest.told(notice);
            }
        }
    }

    /// What the link in `slot` reads, as `record`'s phone or a guest.
    pub fn read(&self, slot: usize, record: Option<usize>) -> &bark_link::Notices {
        match record {
            Some(i) => &self.records[i],
            None if self.guest_slot == Some(slot) => &self.guest,
            None => &bark_link::Notices::EMPTY,
        }
    }

    /// The link in `slot` ended: a guest's notices end with it.
    pub fn ended(&mut self, slot: usize) {
        if self.guest_slot == Some(slot) {
            self.guest = bark_link::Notices::EMPTY;
            self.guest_slot = None;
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

    fn arrived(id: u32) -> Notice {
        Notice {
            msg_id: WireId(id),
            kind: NoticeKind::Arrived,
        }
    }

    fn ids(n: &bark_link::Notices) -> std::vec::Vec<u32> {
        n.iter().map(|e| e.msg_id.0).collect()
    }

    /// The newest 48, newest first.
    #[test]
    fn a_phone_reads_the_newest_48_newest_first() {
        let mut t = Notices::new();
        for id in 0..50 {
            t.told(To::Record(3), arrived(id));
        }
        assert_eq!(
            ids(t.read(0, Some(3))),
            (2..50).rev().collect::<std::vec::Vec<_>>()
        );
        assert!(t.read(0, Some(2)).is_empty());
    }

    /// A pairing's notices wait for its next link, in any slot; a record
    /// that changes hands is emptied.
    #[test]
    fn a_pairings_are_kept_across_its_links_until_its_record_changes_hands() {
        let mut g = GivenBacks::<LINKS>::new();
        let mut t = Notices::new();
        g.linked(0);
        let tag = g.tag(0, Some(4)).unwrap();
        g.ended(0);
        t.ended(0);
        t.told(g.whose(tag).unwrap(), arrived(7));
        assert_eq!(ids(t.read(5, Some(4))), [7]);
        t.record_changed(4);
        assert!(t.read(5, Some(4)).is_empty());
    }

    /// A guest's notices end with its link, and the next guest, in the
    /// same slot, neither reads them nor is told of the old guest's
    /// messages.
    #[test]
    fn a_guests_end_with_its_link_and_never_reach_the_next_guest() {
        let mut g = GivenBacks::<LINKS>::new();
        let mut t = Notices::new();
        g.linked(8);
        let tag = g.tag(8, None).unwrap();
        t.told(g.whose(tag).unwrap(), arrived(1));
        assert_eq!(ids(t.read(8, None)), [1]);
        // A paired phone's link reads none of the guest's.
        assert!(t.read(8, Some(0)).is_empty());
        assert!(t.read(7, None).is_empty());
        g.ended(8);
        t.ended(8);
        g.linked(8);
        assert!(t.read(8, None).is_empty());
        assert_eq!(g.whose(tag), None);
    }

    /// The mailbox's replies, the bench's messages and a tag nobody holds
    /// reach no phone.
    #[test]
    fn the_nodes_own_reach_no_phone() {
        let mut g = GivenBacks::<LINKS>::new();
        g.linked(0);
        let _ = g.tag(0, Some(0));
        for s in [Sender::Mailbox, Sender::Unknown, Sender::Bench] {
            assert_eq!(g.whose(s.tag()), None);
        }
    }

    #[test]
    fn kinds_read_as_the_log_says_them() {
        assert_eq!(kind_text(NoticeKind::Arrived), "arrived");
        assert_eq!(kind_text(NoticeKind::NotThere), "not-there");
    }
}
