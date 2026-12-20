//! What was given back with each sender tag (spec "Phone link", Given
//! back), and whose Notices list what became of a message goes in
//! (Notices), by the tag that names a message's sender
//! (`bark_node::sender`).

use bark_link::phones::RECORDS;
use bark_link::{seconds_left, GivenBack, GuestBits, Why};
use bark_node::sender::Sender;
use bark_node::tables::PHONES_LEN;
use bark_proto::{Duration, Instant, WireId};

/// The core's `why` as the log says it, as `bark-cli` prints it.
pub const fn why_text(why: bark_proto::Why) -> &'static str {
    match why {
        bark_proto::Why::Busy => "busy",
        bark_proto::Why::NoNeighbour => "no-neighbour",
        bark_proto::Why::NoWay => "no-way",
    }
}

/// A message given back to a phone: one that did not leave.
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
                Why::NoNeighbour => 0,
            },
            why: self.why,
        }
    }
}

/// A pairing's tag and what it was given back.
#[derive(Clone, Copy, Debug, Default)]
struct Phone {
    /// Drawn at its first message ([`GivenBacks::tag`]).
    tag: Option<u8>,
    given: Option<Given>,
}

/// The guests' sender tags, one for each bit.
const GUESTS: usize = GuestBits::COUNT as usize;

/// What was last given back with each sender tag, until the node takes
/// another message with that tag, and each pairing's tag (spec "Sending",
/// Given back). A pairing's tag and value are kept with its record, and
/// across a reboot into a new image with the tables
/// ([`GivenBacks::keep`]); the guests' 64 values, by their tags' bits, only
/// until the node reboots.
#[derive(Clone, Copy, Debug)]
pub struct GivenBacks {
    records: [Phone; RECORDS],
    guests: [Option<Given>; GUESTS],
    /// The tag drawn next, if no pairing holds it.
    next: u8,
}

/// Bytes of one record's in what is kept: its tag, 0 for none; the
/// record's number, which says it has not changed hands; the message's ID;
/// why, `NONE_GIVEN` for nothing; and the seconds left of a wait.
const KEPT_RECORD: usize = 10;
const NONE_GIVEN: u8 = 0xFF;
const _: () = assert!(PHONES_LEN == 1 + RECORDS * KEPT_RECORD);

/// Whose value a sender tag names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// The pairing's in the record at this place.
    Record(usize),
    /// The guests' of this bit.
    Guest(u8),
}

/// Whose list of Notices what became of a message goes in (spec
/// "Sending", Notices).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// The paired record's.
    Record(usize),
    /// The guests' one list.
    Guests,
}

impl Default for GivenBacks {
    fn default() -> Self {
        Self::new()
    }
}

impl GivenBacks {
    /// Nothing given back, no tag drawn.
    pub const fn new() -> Self {
        GivenBacks {
            records: [Phone {
                tag: None,
                given: None,
            }; RECORDS],
            guests: [None; GUESTS],
            next: Sender::FIRST_PHONE,
        }
    }

    /// The next pairing's tag that no pairing holds. Of the 189, at most
    /// `RECORDS` are held, so one is free. The counter is kept across a
    /// reboot, so that a message the node kept and gives back after it
    /// reaches no pairing drawn since.
    fn draw(&mut self) -> u8 {
        loop {
            let tag = self.next;
            self.next = Sender::next_phone(tag);
            if !self.records.iter().any(|p| p.tag == Some(tag)) {
                return tag;
            }
        }
    }

    /// The record at `i` changed hands: its pairing has ended, and its
    /// tag and what its phone was given back are not the new one's.
    pub fn record_changed(&mut self, i: usize) {
        self.records[i] = Phone::default();
    }

    /// The sender tag of a link, if it has one: `record`'s, if a paired
    /// phone's; else that of the bit of `recipient`, the recipient tag the
    /// link last wrote.
    pub fn sender(&self, record: Option<usize>, recipient: Option<u8>) -> Option<u8> {
        match record {
            Some(i) => self.records[i].tag,
            None => recipient.map(|r| Sender::guest(r).tag()),
        }
    }

    /// The tag for a message from a link: its [`GivenBacks::sender`],
    /// drawn at a pairing's first message, or with none the tag that is
    /// told to no one.
    pub fn tag(&mut self, record: Option<usize>, recipient: Option<u8>) -> u8 {
        if let Some(i) = record {
            if self.records[i].tag.is_none() {
                self.records[i].tag = Some(self.draw());
            }
        }
        self.sender(record, recipient)
            .unwrap_or(Sender::Unknown.tag())
    }

    /// Whose value `tag` names: the pairing's that holds it, or the
    /// guests' of its bit; an ended pairing's and the node's own, none.
    pub fn to(&self, tag: u8) -> Option<To> {
        match Sender::of(tag) {
            Sender::Phone(_) => self.record(tag).map(To::Record),
            Sender::Guest(bit) => Some(To::Guest(bit)),
            Sender::Mailbox | Sender::Bench | Sender::Unknown => None,
        }
    }

    fn value(&mut self, to: To) -> &mut Option<Given> {
        match to {
            To::Record(i) => &mut self.records[i].given,
            To::Guest(bit) => &mut self.guests[usize::from(bit)],
        }
    }

    /// The node took a message with `tag`: what was given back with it
    /// before is over.
    pub fn taken(&mut self, tag: u8) {
        if let Some(to) = self.to(tag) {
            *self.value(to) = None;
        }
    }

    /// The record whose pairing's tag is `tag`.
    fn record(&self, tag: u8) -> Option<usize> {
        self.records.iter().position(|p| p.tag == Some(tag))
    }

    /// The core gave back a message sent with `tag`, which did not leave:
    /// it is that tag's value now, and whose it is says whom to tell.
    pub fn give_back(&mut self, tag: u8, given: Given) -> Option<To> {
        let to = self.to(tag)?;
        *self.value(to) = Some(given);
        Some(to)
    }

    /// Whose list of Notices what became of a message sent with `tag` goes
    /// in: a pairing's, the guests' for a guest's tag, or none's for an
    /// ended pairing's or the node's own.
    pub fn list(&self, tag: u8) -> Option<List> {
        self.to(tag).map(|to| match to {
            To::Record(i) => List::Record(i),
            To::Guest(_) => List::Guests,
        })
    }

    /// What was last given back with `tag`.
    pub fn read(&self, tag: u8) -> Option<Given> {
        match self.to(tag)? {
            To::Record(i) => self.records[i].given,
            To::Guest(bit) => self.guests[usize::from(bit)],
        }
    }

    /// What is kept across a reboot into a new image, taken at `now`: each
    /// pairing's tag and give-back, of the record whose number is in
    /// `numbers`, and the next tag. The guests' are not kept.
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
        let pairing = |t: u8| matches!(Sender::of(t), Sender::Phone(_));
        if pairing(b[0]) {
            g.next = b[0];
        }
        for ((p, number), r) in g
            .records
            .iter_mut()
            .zip(numbers)
            .zip(b[1..].as_chunks::<KEPT_RECORD>().0)
        {
            let kept_number = u16::from_be_bytes([r[1], r[2]]);
            if !pairing(r[0]) || number != Some(kept_number) {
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

/// The guests' bit a message's `tag` raises when what became of it goes in
/// the guests' list: a guest's tag's (spec "Public nodes", The guests'
/// bits).
pub const fn guests_bit(tag: u8) -> Option<u8> {
    match Sender::of(tag) {
        Sender::Guest(bit) => Some(bit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bark_proto::Duration;

    fn given(id: u32, why: Why) -> Given {
        Given {
            msg_id: WireId(id),
            retry_at: Instant::ZERO + Duration::from_secs(30),
            why,
        }
    }

    /// What a link reads, as `record`'s phone or a guest that wrote
    /// `recipient`.
    fn read(g: &GivenBacks, record: Option<usize>, recipient: Option<u8>) -> Option<Given> {
        g.sender(record, recipient).and_then(|t| g.read(t))
    }

    #[test]
    fn the_wait_counts_down_for_busy_alone() {
        let at = Instant::ZERO + Duration::from_millis(10_500);
        assert_eq!(given(1, Why::Busy).value(at).wait_s, 20);
        assert_eq!(given(1, Why::NoNeighbour).value(at).wait_s, 0);
        assert_eq!(given(1, Why::NoNeighbour).value(at).why, Why::NoNeighbour);
    }

    #[test]
    fn a_paired_phones_reaches_its_record_whoever_sent_last() {
        let mut g = GivenBacks::new();
        let first = g.tag(Some(2), Some(9));
        g.taken(first);
        // Another phone sends after it.
        let other = g.tag(Some(5), Some(9));
        g.taken(other);
        assert_eq!(
            g.give_back(first, given(1, Why::NoNeighbour)),
            Some(To::Record(2))
        );
        assert_eq!(read(&g, Some(2), None), Some(given(1, Why::NoNeighbour)));
        assert_eq!(read(&g, Some(5), None), None);
        assert_eq!(g.list(first), Some(List::Record(2)));
    }

    #[test]
    fn a_paired_phones_is_kept_while_away_until_it_sends_again() {
        let mut g = GivenBacks::new();
        let tag = g.tag(Some(4), None);
        assert_eq!(g.give_back(tag, given(1, Why::Busy)), Some(To::Record(4)));
        // A later one replaces it.
        assert_eq!(
            g.give_back(tag, given(2, Why::NoNeighbour)),
            Some(To::Record(4))
        );
        assert_eq!(read(&g, Some(4), None), Some(given(2, Why::NoNeighbour)));
        g.taken(tag);
        assert_eq!(read(&g, Some(4), None), None);
    }

    /// A pairing that has sent nothing has no tag, and reading draws none.
    #[test]
    fn reading_draws_no_tag() {
        let mut g = GivenBacks::new();
        assert_eq!(g.sender(Some(3), Some(5)), None);
        assert_eq!(read(&g, Some(3), Some(5)), None);
        let first = g.tag(Some(0), None);
        assert_eq!(first, Sender::FIRST_PHONE, "the counter did not move");
    }

    #[test]
    fn a_records_new_phone_reads_nothing_of_the_old() {
        let mut g = GivenBacks::new();
        let tag = g.tag(Some(1), None);
        g.give_back(tag, given(1, Why::Busy));
        g.record_changed(1);
        assert_eq!(read(&g, Some(1), None), None);
        // A message of the old pairing's, given back later, is told to no
        // one, nor is what became of it, and the new pairing takes a tag
        // of its own.
        assert_eq!(g.give_back(tag, given(2, Why::Busy)), None);
        assert_eq!(g.list(tag), None);
        assert_ne!(g.tag(Some(1), None), tag);
        assert_eq!(read(&g, Some(1), None), None);
    }

    /// A guest's message has the tag of its recipient tag's bit, 192 and
    /// the bit; with no recipient tag written, the tag told to no one.
    #[test]
    fn a_guests_tag_is_its_recipient_tags_bit() {
        let mut g = GivenBacks::new();
        assert_eq!(g.tag(None, Some(0x25)), 192 + 0x25);
        assert_eq!(g.tag(None, Some(0x25 + 64)), 192 + 0x25);
        assert_eq!(g.tag(None, Some(0)), 192);
        assert_eq!(g.tag(None, None), Sender::Unknown.tag());
        // A link that is a paired phone's sends with its pairing's.
        let paired = g.tag(Some(0), Some(0x25));
        assert!((3..=191).contains(&paired));
    }

    /// A guest's give-back with no link up is kept under its tag, and the
    /// next link of that bit reads it, once it has written Recipient.
    #[test]
    fn a_guests_is_read_by_the_next_link_of_its_bit() {
        let mut g = GivenBacks::new();
        let tag = g.tag(None, Some(0x25));
        assert_eq!(
            g.give_back(tag, given(1, Why::NoNeighbour)),
            Some(To::Guest(0x25))
        );
        assert_eq!(read(&g, None, None), None, "no Recipient written");
        assert_eq!(read(&g, None, Some(0x26)), None);
        assert_eq!(read(&g, None, Some(0x25)), Some(given(1, Why::NoNeighbour)));
        // A paired phone's link reads its record's.
        assert_eq!(read(&g, Some(0), Some(0x25)), None);
    }

    /// The node taking a message with a guest's tag ends its value.
    #[test]
    fn a_guests_ends_as_a_message_with_its_tag_is_taken() {
        let mut g = GivenBacks::new();
        let tag = g.tag(None, Some(0x25));
        g.give_back(tag, given(1, Why::Busy));
        let other = g.tag(None, Some(0x26));
        g.taken(other);
        assert_eq!(read(&g, None, Some(0x25)), Some(given(1, Why::Busy)));
        g.taken(tag);
        assert_eq!(read(&g, None, Some(0x25)), None);
    }

    /// Two guests whose recipient tags share a bit share the value: one
    /// reads what was given back to the other, and the other's take ends
    /// it; what becomes of either's message goes in the guests' list.
    #[test]
    fn two_guests_of_one_bit_share_the_value() {
        let mut g = GivenBacks::new();
        let first = g.tag(None, Some(5));
        let second = g.tag(None, Some(5 + 64));
        assert_eq!(first, second);
        g.give_back(first, given(1, Why::NoNeighbour));
        assert_eq!(
            read(&g, None, Some(5 + 64)),
            Some(given(1, Why::NoNeighbour))
        );
        g.taken(second);
        assert_eq!(read(&g, None, Some(5)), None);
        assert_eq!(g.list(first), Some(List::Guests));
    }

    /// A guest's value, whatever its bit, is never a pairing's, nor a
    /// pairing's a guest's.
    #[test]
    fn a_pairings_and_the_guests_are_apart() {
        let mut g = GivenBacks::new();
        let paired = g.tag(Some(2), None);
        g.give_back(paired, given(1, Why::Busy));
        for bit in 0..GuestBits::COUNT {
            let tag = g.tag(None, Some(bit));
            g.give_back(tag, given(2, Why::NoNeighbour));
            g.taken(tag);
        }
        assert_eq!(read(&g, Some(2), None), Some(given(1, Why::Busy)));
        g.taken(paired);
        let guest = g.tag(None, Some(paired));
        g.give_back(guest, given(3, Why::Busy));
        assert_eq!(read(&g, Some(2), None), None);
        assert_eq!(read(&g, None, Some(paired)), Some(given(3, Why::Busy)));
    }

    /// A pairing's tags are drawn from 3 to 191, wrapping past those a
    /// pairing holds.
    #[test]
    fn tags_wrap_past_the_others_and_those_held() {
        let mut g = GivenBacks::new();
        let paired = g.tag(Some(0), None);
        let mut seen = std::vec::Vec::new();
        for _ in 0..400 {
            g.record_changed(1);
            let tag = g.tag(Some(1), None);
            assert!(matches!(Sender::of(tag), Sender::Phone(_)));
            assert!((3..=191).contains(&tag));
            assert_ne!(tag, paired);
            seen.push(tag);
        }
        // 189 tags, less the other pairing's.
        assert_eq!(seen[0], seen[188]);
        assert_ne!(seen[0], seen[187]);
    }

    #[test]
    fn the_nodes_own_reach_no_phone() {
        let mut g = GivenBacks::new();
        for s in [Sender::Mailbox, Sender::Unknown, Sender::Bench] {
            assert_eq!(g.give_back(s.tag(), given(1, Why::Busy)), None);
            assert_eq!(g.read(s.tag()), None);
            assert_eq!(g.list(s.tag()), None);
        }
    }

    /// A guest's tag raises its bit when its message's entry goes in the
    /// guests' list; no other tag does.
    #[test]
    fn a_guests_tag_says_its_bit() {
        assert_eq!(guests_bit(192), Some(0));
        assert_eq!(guests_bit(192 + 0x25), Some(0x25));
        assert_eq!(guests_bit(255), Some(63));
        for tag in 0..192 {
            assert_eq!(guests_bit(tag), None);
        }
    }

    /// Across a reboot into a new image a pairing keeps its tag and its
    /// unread give-back, a busy wait run on by the time away's shorter end;
    /// a record that changed hands meanwhile keeps nothing; the counter
    /// goes on; the guests keep nothing.
    #[test]
    fn a_pairings_tag_and_give_back_are_kept_across_a_reboot() {
        let mut g = GivenBacks::new();
        let a = g.tag(Some(2), None);
        let b = g.tag(Some(5), None);
        let c = g.tag(Some(6), None);
        g.give_back(a, given(1, Why::Busy));
        g.give_back(c, given(3, Why::NoNeighbour));
        let guest = g.tag(None, Some(0x25));
        g.give_back(guest, given(5, Why::Busy));
        let numbers = core::array::from_fn(|i| Some(100 + i as u16));
        let at = Instant::ZERO + Duration::from_secs(10);
        let bytes = g.keep(numbers, at);
        let mut now_numbers = numbers;
        now_numbers[6] = Some(900);
        let now = Instant::ZERO + Duration::from_secs(2);
        let away = Duration::from_millis(1_500);
        let mut back = GivenBacks::kept(&bytes, now_numbers, now, away);
        let kept = read(&back, Some(2), None).expect("kept");
        assert_eq!((kept.msg_id, kept.why), (WireId(1), Why::Busy));
        // 20 s were left at the reboot, 18.5 s after it: 19 in whole
        // seconds rounded up.
        assert_eq!(kept.value(now).wait_s, 19);
        assert_eq!(read(&back, Some(5), None), None);
        assert_eq!(read(&back, Some(6), None), None, "changed hands");
        assert_eq!(back.read(guest), None, "a guest's is not kept");
        assert_eq!(back.give_back(c, given(4, Why::Busy)), None);
        assert_eq!(back.tag(Some(2), None), a);
        assert_eq!(back.tag(Some(5), None), b);
        assert_eq!(back.tag(Some(7), None), c + 1, "the counter went on");
        // Nothing kept: nothing restored.
        let none = GivenBacks::kept(&[0; PHONES_LEN], numbers, now, away);
        assert_eq!(read(&none, Some(2), None), None);
        // A tag no pairing has, a guest's, is not read as a pairing's.
        let mut guest = bytes;
        guest[1 + 2 * KEPT_RECORD] = 200;
        let back = GivenBacks::kept(&guest, numbers, now, away);
        assert_eq!(back.list(200), Some(List::Guests));
        assert_eq!(read(&back, Some(2), None), None);
    }
}
