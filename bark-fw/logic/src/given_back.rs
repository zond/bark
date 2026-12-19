//! What each phone was given back (spec "Phone link", Given back), by the
//! tag that names a message's sender (`bark_node::sender`).

use bark_link::phones::RECORDS;
use bark_link::{seconds_left, GivenBack};
use bark_node::sender::Sender;
use bark_node::tables::PHONES_LEN;
use bark_proto::{Duration, Instant, Why, WireId};

/// `why` as the log says it, as `bark-cli` prints it.
pub const fn why_text(why: Why) -> &'static str {
    match why {
        Why::Busy => "busy",
        Why::NoNeighbour => "no-neighbour",
        Why::NoWay => "no-way",
    }
}

/// A message given back to a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Given {
    pub msg_id: WireId,
    /// The end of a busy one's wait.
    pub retry_at: Instant,
    pub why: Why,
}

impl Given {
    /// Given back as the phone reads it at `now`: the wait counts down for
    /// busy and is 0 otherwise (spec "Sending", Given back).
    pub fn value(&self, now: Instant) -> GivenBack {
        GivenBack {
            msg_id: self.msg_id,
            wait_s: match self.why {
                Why::Busy => seconds_left(now, self.retry_at),
                Why::NoNeighbour | Why::NoWay => 0,
            },
            why: self.why,
        }
    }
}

/// A pairing's or a guest's link's tag and what it was given back.
#[derive(Clone, Copy, Debug, Default)]
struct Phone {
    /// Drawn at its first message ([`GivenBacks::tag`]).
    tag: Option<u8>,
    given: Option<Given>,
}

/// What each phone was last given back, until the node takes another
/// message from it, over `N` links, and the tag that names it (spec
/// "Sending", Given back). A pairing's tag and give-back are kept with its
/// record across its links, and across a reboot into a new image with the
/// tables ([`GivenBacks::keep`]); a guest's last as long as its link.
#[derive(Clone, Copy, Debug)]
pub struct GivenBacks<const N: usize> {
    records: [Phone; RECORDS],
    guests: [Option<Phone>; N],
    /// The tag drawn next, if no sender holds it.
    next: u8,
    /// The tag of the message of its own the node kept across a reboot,
    /// which no phone draws until the next reboot: a give-back of it may
    /// still come.
    held: Option<u8>,
}

/// Bytes of one record's in what is kept: its tag, 0 for none; the
/// record's number, which says it has not changed hands; the message's ID;
/// why, `NONE_GIVEN` for nothing; and the seconds left of a wait.
const KEPT_RECORD: usize = 10;
const NONE_GIVEN: u8 = 0xFF;
const _: () = assert!(PHONES_LEN == 1 + RECORDS * KEPT_RECORD);

/// Which phone a give-back is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// The paired record's phone, if linked, notified now; else it reads
    /// it when it next links.
    Record(usize),
    /// The guest on the link in this slot.
    Guest(usize),
}

impl<const N: usize> Default for GivenBacks<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> GivenBacks<N> {
    /// Nothing given back, no tag drawn, no guest.
    pub const fn new() -> Self {
        GivenBacks {
            records: [Phone {
                tag: None,
                given: None,
            }; RECORDS],
            guests: [None; N],
            next: Sender::FIRST_PHONE,
            held: None,
        }
    }

    /// No phone draws `tag`, that of a message the node kept ([`GivenBacks::held`]).
    pub fn hold(&mut self, tag: Option<u8>) {
        self.held = tag;
    }

    /// The tag [`GivenBacks::hold`] keeps from the phones.
    pub fn held(&self) -> Option<u8> {
        self.held
    }

    /// The next tag no pairing, no guest's link and no kept message
    /// ([`GivenBacks::hold`]) holds. Of the 253, at most `RECORDS + N + 1`
    /// are held, so one is free.
    fn draw(&mut self) -> u8 {
        loop {
            let tag = self.next;
            self.next = Sender::next_phone(tag);
            let held = |p: &Phone| p.tag == Some(tag);
            if self.held != Some(tag)
                && !self.records.iter().any(held)
                && !self.guests.iter().flatten().any(held)
            {
                return tag;
            }
        }
    }

    /// A link came up in `slot`: as a guest's, until it turns out a paired
    /// phone's, it takes a tag of its own.
    pub fn linked(&mut self, slot: usize) {
        let tag = Some(self.draw());
        self.guests[slot] = Some(Phone { tag, given: None });
    }

    /// The link in `slot` ended: a guest's give-back is dropped with it.
    pub fn ended(&mut self, slot: usize) {
        self.guests[slot] = None;
    }

    /// The record at `i` changed hands: its pairing has ended, and its
    /// tag and what its phone was given back are not the new one's.
    pub fn record_changed(&mut self, i: usize) {
        self.records[i] = Phone::default();
    }

    /// The tag for a message from the link in `slot`, encrypted with
    /// `record`'s bond if a paired phone's, drawn at the pairing's first;
    /// `None` for a link that is down.
    pub fn tag(&mut self, slot: usize, record: Option<usize>) -> Option<u8> {
        match record {
            Some(i) => match self.records[i].tag {
                Some(t) => Some(t),
                None => {
                    let t = self.draw();
                    self.records[i].tag = Some(t);
                    Some(t)
                }
            },
            None => self.guests[slot].and_then(|g| g.tag),
        }
    }

    /// The node took a message from that link: what it was given back
    /// before is over.
    pub fn taken(&mut self, slot: usize, record: Option<usize>) {
        let phone = match record {
            Some(i) => Some(&mut self.records[i]),
            None => self.guests[slot].as_mut(),
        };
        if let Some(p) = phone {
            p.given = None;
        }
    }

    /// The phone whose messages are sent with `tag`, or `None` for a tag
    /// no pairing and no guest's link holds, one whose pairing or link has
    /// ended, or the node's own.
    pub fn whose(&self, tag: u8) -> Option<To> {
        let held = |p: &Phone| p.tag == Some(tag);
        match self.records.iter().position(held) {
            Some(i) => Some(To::Record(i)),
            None => self
                .guests
                .iter()
                .position(|g| g.as_ref().is_some_and(held))
                .map(To::Guest),
        }
    }

    /// The core gave back a message sent with `tag`: the phone to tell
    /// ([`GivenBacks::whose`]).
    pub fn give_back(&mut self, tag: u8, given: Given) -> Option<To> {
        let to = self.whose(tag)?;
        let phone = match to {
            To::Record(i) => Some(&mut self.records[i]),
            To::Guest(slot) => self.guests[slot].as_mut(),
        };
        if let Some(p) = phone {
            p.given = Some(given);
        }
        Some(to)
    }

    /// What the link in `slot` reads, as `record`'s phone or a guest.
    pub fn read(&self, slot: usize, record: Option<usize>) -> Option<Given> {
        match record {
            Some(i) => self.records[i].given,
            None => self.guests[slot].and_then(|g| g.given),
        }
    }

    /// What is kept across a reboot into a new image, taken at `now`: each
    /// pairing's tag and give-back, of the record whose number is in
    /// `numbers`, and the next tag. A guest's link ends at the reboot.
    pub fn keep(&self, numbers: [Option<u16>; RECORDS], now: Instant) -> [u8; PHONES_LEN] {
        let mut b = [0; PHONES_LEN];
        b[0] = self.next;
        for ((p, number), r) in self
            .records
            .iter()
            .zip(numbers)
            .zip(b[1..].as_chunks_mut::<KEPT_RECORD>().0)
        {
            let (Some(tag), Some(number)) = (p.tag, number) else {
                continue;
            };
            r[0] = tag;
            r[1..3].copy_from_slice(&number.to_be_bytes());
            r[7] = NONE_GIVEN;
            if let Some(g) = p.given {
                let v = g.value(now);
                r[3..7].copy_from_slice(&v.msg_id.0.to_be_bytes());
                r[7] = v.why.code();
                r[8..10].copy_from_slice(&v.wait_s.to_be_bytes());
            }
        }
        b
    }

    /// What [`GivenBacks::keep`] kept, read at `now`, `away` the time away's
    /// shorter end: a record whose number is no longer in `numbers` changed
    /// hands meanwhile. A busy wait runs on by `away`, so that the phone
    /// waits at least what it was told.
    pub fn kept(
        b: &[u8; PHONES_LEN],
        numbers: [Option<u16>; RECORDS],
        now: Instant,
        away: Duration,
    ) -> Self {
        let mut g = Self::new();
        if b[0] >= Sender::FIRST_PHONE {
            g.next = b[0];
        }
        for ((p, number), r) in g
            .records
            .iter_mut()
            .zip(numbers)
            .zip(b[1..].as_chunks::<KEPT_RECORD>().0)
        {
            let kept_number = u16::from_be_bytes([r[1], r[2]]);
            if r[0] < Sender::FIRST_PHONE || number != Some(kept_number) {
                continue;
            }
            p.tag = Some(r[0]);
            p.given = Why::from_code(r[7]).map(|why| {
                let wait = Duration::from_secs(u64::from(u16::from_be_bytes([r[8], r[9]])));
                let left = wait.as_micros().saturating_sub(away.as_micros());
                Given {
                    msg_id: WireId(u32::from_be_bytes([r[3], r[4], r[5], r[6]])),
                    retry_at: now + Duration::from_micros(left),
                    why,
                }
            });
        }
        g
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bark_proto::Duration;

    const LINKS: usize = RECORDS + 1;

    fn given(id: u32, why: Why) -> Given {
        Given {
            msg_id: WireId(id),
            retry_at: Instant::ZERO + Duration::from_secs(30),
            why,
        }
    }

    #[test]
    fn the_wait_counts_down_for_busy_alone() {
        let at = Instant::ZERO + Duration::from_millis(10_500);
        assert_eq!(given(1, Why::Busy).value(at).wait_s, 20);
        assert_eq!(given(1, Why::NoNeighbour).value(at).wait_s, 0);
        assert_eq!(given(1, Why::NoWay).value(at).wait_s, 0);
        assert_eq!(given(1, Why::NoWay).value(at).why, Why::NoWay);
    }

    #[test]
    fn a_paired_phones_reaches_its_record_whoever_sent_last() {
        let mut g = GivenBacks::<LINKS>::new();
        g.linked(0);
        g.linked(1);
        let first = g.tag(0, Some(2)).unwrap();
        g.taken(0, Some(2));
        // Another phone sends after it.
        let _ = g.tag(1, Some(5));
        g.taken(1, Some(5));
        assert_eq!(
            g.give_back(first, given(1, Why::NoWay)),
            Some(To::Record(2))
        );
        assert_eq!(g.read(0, Some(2)), Some(given(1, Why::NoWay)));
        assert_eq!(g.read(1, Some(5)), None);
    }

    #[test]
    fn a_paired_phones_is_kept_while_away_until_it_sends_again() {
        let mut g = GivenBacks::<LINKS>::new();
        g.linked(3);
        let tag = g.tag(3, Some(4)).unwrap();
        g.ended(3);
        assert_eq!(g.give_back(tag, given(1, Why::Busy)), Some(To::Record(4)));
        // A later one replaces it.
        assert_eq!(g.give_back(tag, given(2, Why::NoWay)), Some(To::Record(4)));
        // Read at its next link, in any slot.
        g.linked(6);
        assert_eq!(g.read(6, Some(4)), Some(given(2, Why::NoWay)));
        g.taken(6, Some(4));
        assert_eq!(g.read(6, Some(4)), None);
    }

    #[test]
    fn a_records_new_phone_reads_nothing_of_the_old() {
        let mut g = GivenBacks::<LINKS>::new();
        g.linked(0);
        let tag = g.tag(0, Some(1)).unwrap();
        g.give_back(tag, given(1, Why::Busy));
        g.record_changed(1);
        assert_eq!(g.read(0, Some(1)), None);
        // A message of the old pairing's, given back later, is told to no
        // one, and the new pairing takes a tag of its own.
        assert_eq!(g.give_back(tag, given(2, Why::NoWay)), None);
        assert_ne!(g.tag(0, Some(1)), Some(tag));
        assert_eq!(g.read(0, Some(1)), None);
    }

    #[test]
    fn a_guests_is_dropped_with_its_link_and_never_the_next_guests() {
        let mut g = GivenBacks::<LINKS>::new();
        g.linked(8);
        let tag = g.tag(8, None).unwrap();
        assert_eq!(g.give_back(tag, given(1, Why::Busy)), Some(To::Guest(8)));
        assert_eq!(g.read(8, None), Some(given(1, Why::Busy)));
        g.taken(8, None);
        assert_eq!(g.read(8, None), None);
        g.ended(8);
        // The next guest, in the same slot.
        g.linked(8);
        assert_ne!(g.tag(8, None), Some(tag));
        assert_eq!(g.give_back(tag, given(2, Why::NoWay)), None);
        assert_eq!(g.read(8, None), None);
    }

    /// The tags wrap past the node's own, skipping those a pairing holds.
    #[test]
    fn tags_wrap_past_the_others_and_those_held() {
        let mut g = GivenBacks::<LINKS>::new();
        g.linked(1);
        let paired = g.tag(1, Some(0)).unwrap();
        let mut seen = std::vec::Vec::new();
        for _ in 0..300 {
            g.linked(0);
            let tag = g.tag(0, None).unwrap();
            assert!(matches!(Sender::of(tag), Sender::Phone(_)));
            assert_ne!(tag, paired);
            seen.push(tag);
        }
        // 253 tags, less the pairing's and the guest's in slot 1.
        assert_eq!(seen[0], seen[251]);
        assert_ne!(seen[0], seen[250]);
    }

    /// The tag of a message the node kept across a reboot, whose phone's
    /// tag was not kept, is drawn by no phone: a give-back of it reaches
    /// none.
    #[test]
    fn a_kept_messages_tag_is_drawn_by_no_phone() {
        let mut g = GivenBacks::<LINKS>::new();
        g.hold(Some(Sender::FIRST_PHONE + 2));
        for slot in 0..LINKS {
            g.linked(slot);
            assert_ne!(g.tag(slot, None), Some(Sender::FIRST_PHONE + 2));
        }
        assert_eq!(
            g.give_back(Sender::FIRST_PHONE + 2, given(1, Why::NoWay)),
            None
        );
    }

    #[test]
    fn the_nodes_own_reach_no_phone() {
        let mut g = GivenBacks::<LINKS>::new();
        for s in [Sender::Mailbox, Sender::Unknown, Sender::Bench] {
            assert_eq!(g.give_back(s.tag(), given(1, Why::Busy)), None);
        }
    }

    /// Across a reboot into a new image a pairing keeps its tag and its
    /// unread give-back, a busy wait run on by the time away's shorter end;
    /// a record
    /// that changed hands meanwhile keeps nothing; the counter goes on.
    #[test]
    fn a_pairings_tag_and_give_back_are_kept_across_a_reboot() {
        let mut g = GivenBacks::<LINKS>::new();
        g.linked(0);
        let a = g.tag(0, Some(2)).unwrap();
        let b = g.tag(0, Some(5)).unwrap();
        let c = g.tag(0, Some(6)).unwrap();
        g.give_back(a, given(1, Why::Busy));
        g.give_back(c, given(3, Why::NoWay));
        let numbers = core::array::from_fn(|i| Some(100 + i as u16));
        let at = Instant::ZERO + Duration::from_secs(10);
        let bytes = g.keep(numbers, at);
        let mut now_numbers = numbers;
        now_numbers[6] = Some(900);
        let now = Instant::ZERO + Duration::from_secs(2);
        let away = Duration::from_millis(1_500);
        let mut back = GivenBacks::<LINKS>::kept(&bytes, now_numbers, now, away);
        let read = back.read(0, Some(2)).expect("kept");
        assert_eq!((read.msg_id, read.why), (WireId(1), Why::Busy));
        // 20 s were left at the reboot, 18.5 s after it: 19 in whole
        // seconds rounded up.
        assert_eq!(read.value(now).wait_s, 19);
        assert_eq!(back.read(0, Some(5)), None);
        assert_eq!(back.read(0, Some(6)), None, "changed hands");
        assert_eq!(back.give_back(c, given(4, Why::NoWay)), None);
        assert_eq!(back.tag(0, Some(2)), Some(a));
        assert_eq!(back.tag(0, Some(5)), Some(b));
        back.linked(1);
        assert_eq!(back.tag(1, None), Some(c + 1), "the counter went on");
        // Nothing kept: nothing restored.
        let none = GivenBacks::<LINKS>::kept(&[0; PHONES_LEN], numbers, now, away);
        assert_eq!(none.read(0, Some(2)), None);
    }
}
