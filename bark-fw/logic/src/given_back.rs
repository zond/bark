//! What each phone was given back (spec "Phone link", Given back), and
//! whose Notices list what became of a message goes in (Notices), by the
//! tag that names a message's sender (`bark_node::sender`).

use bark_link::phones::RECORDS;
use bark_link::{seconds_left, GivenBack, Why};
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

/// What each phone was last given back, until the node takes another
/// message from it, over `N` links, and each pairing's tag (spec
/// "Sending", Given back). A pairing's tag and give-back are kept with its
/// record across its links, and across a reboot into a new image with the
/// tables ([`GivenBacks::keep`]); a guest's link has no tag of its own, as
/// its messages go with the tag of its recipient tag's bit, and what it
/// was given back lasts as long as the link.
#[derive(Clone, Copy, Debug)]
pub struct GivenBacks<const N: usize> {
    records: [Phone; RECORDS],
    /// What the link in each slot was given back as a guest's.
    guests: [Option<Given>; N],
    /// The tag drawn next, if no pairing holds it.
    next: u8,
    /// The tag of the message of its own the node kept across a reboot,
    /// which no pairing draws until the next reboot: a give-back of it may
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

/// Whose list of Notices what became of a message goes in (spec
/// "Sending", Notices).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// The paired record's.
    Record(usize),
    /// The guests' one list.
    Guests,
}

impl<const N: usize> Default for GivenBacks<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> GivenBacks<N> {
    /// Nothing given back, no tag drawn.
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

    /// No pairing draws `tag`, that of a message the node kept ([`GivenBacks::held`]).
    pub fn hold(&mut self, tag: Option<u8>) {
        self.held = tag;
    }

    /// The tag [`GivenBacks::hold`] keeps from the pairings.
    pub fn held(&self) -> Option<u8> {
        self.held
    }

    /// The next pairing's tag that no pairing and no kept message
    /// ([`GivenBacks::hold`]) holds. Of the 189, at most `RECORDS + 1` are
    /// held, so one is free.
    fn draw(&mut self) -> u8 {
        loop {
            let tag = self.next;
            self.next = Sender::next_phone(tag);
            if self.held != Some(tag) && !self.records.iter().any(|p| p.tag == Some(tag)) {
                return tag;
            }
        }
    }

    /// The link in `slot` ended: what it was given back as a guest's ends
    /// with it.
    pub fn ended(&mut self, slot: usize) {
        self.guests[slot] = None;
    }

    /// The record at `i` changed hands: its pairing has ended, and its
    /// tag and what its phone was given back are not the new one's.
    pub fn record_changed(&mut self, i: usize) {
        self.records[i] = Phone::default();
    }

    /// The tag for a message from the link in `slot`: `record`'s, drawn at
    /// the pairing's first, if a paired phone's; else that of the bit of
    /// `recipient`, the recipient tag the link last wrote, or with none the
    /// tag that is told to no one.
    pub fn tag(&mut self, record: Option<usize>, recipient: Option<u8>) -> u8 {
        match record {
            Some(i) => match self.records[i].tag {
                Some(t) => t,
                None => {
                    let t = self.draw();
                    self.records[i].tag = Some(t);
                    t
                }
            },
            None => recipient.map_or(Sender::Unknown, Sender::guest).tag(),
        }
    }

    /// The node took a message from the link in `slot`, `record`'s if a
    /// paired phone's: what it was given back before is over.
    pub fn taken(&mut self, slot: usize, record: Option<usize>) {
        match record {
            Some(i) => self.records[i].given = None,
            None => self.guests[slot] = None,
        }
    }

    /// The record whose pairing's tag is `tag`.
    fn record(&self, tag: u8) -> Option<usize> {
        self.records.iter().position(|p| p.tag == Some(tag))
    }

    /// The core gave back a message sent with `tag`, which did not leave:
    /// the phone to tell. A pairing's goes to its record; a guest's to the
    /// first link in `guests`, the recipient tags of the links that are no
    /// paired phone's by their slots, whose bit is the tag's, which may be
    /// another guest's of that bit; any other to no one.
    pub fn give_back(&mut self, tag: u8, given: Given, guests: [Option<u8>; N]) -> Option<To> {
        let to = match Sender::of(tag) {
            Sender::Phone(_) => To::Record(self.record(tag)?),
            Sender::Guest(_) => To::Guest(
                guests
                    .iter()
                    .position(|r| r.is_some_and(|r| Sender::guest(r).tag() == tag))?,
            ),
            Sender::Mailbox | Sender::Bench | Sender::Unknown => return None,
        };
        match to {
            To::Record(i) => self.records[i].given = Some(given),
            To::Guest(slot) => self.guests[slot] = Some(given),
        }
        Some(to)
    }

    /// Whose list of Notices what became of a message sent with `tag` goes
    /// in: a pairing's, the guests' for a guest's tag, or none's for an
    /// ended pairing's or the node's own.
    pub fn list(&self, tag: u8) -> Option<List> {
        match Sender::of(tag) {
            Sender::Phone(_) => self.record(tag).map(List::Record),
            Sender::Guest(_) => Some(List::Guests),
            Sender::Mailbox | Sender::Bench | Sender::Unknown => None,
        }
    }

    /// What the link in `slot` reads, as `record`'s phone or a guest.
    pub fn read(&self, slot: usize, record: Option<usize>) -> Option<Given> {
        match record {
            Some(i) => self.records[i].given,
            None => self.guests[slot],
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

    const LINKS: usize = RECORDS + 1;
    const NO_GUESTS: [Option<u8>; LINKS] = [None; LINKS];

    fn given(id: u32, why: Why) -> Given {
        Given {
            msg_id: WireId(id),
            retry_at: Instant::ZERO + Duration::from_secs(30),
            why,
        }
    }

    fn guests(slot: usize, recipient: u8) -> [Option<u8>; LINKS] {
        let mut g = NO_GUESTS;
        g[slot] = Some(recipient);
        g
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
        let mut g = GivenBacks::<LINKS>::new();
        let first = g.tag(Some(2), Some(9));
        g.taken(0, Some(2));
        // Another phone sends after it.
        let _ = g.tag(Some(5), Some(9));
        g.taken(1, Some(5));
        assert_eq!(
            g.give_back(first, given(1, Why::NoNeighbour), NO_GUESTS),
            Some(To::Record(2))
        );
        assert_eq!(g.read(0, Some(2)), Some(given(1, Why::NoNeighbour)));
        assert_eq!(g.read(1, Some(5)), None);
        assert_eq!(g.list(first), Some(List::Record(2)));
    }

    #[test]
    fn a_paired_phones_is_kept_while_away_until_it_sends_again() {
        let mut g = GivenBacks::<LINKS>::new();
        let tag = g.tag(Some(4), None);
        g.ended(3);
        assert_eq!(
            g.give_back(tag, given(1, Why::Busy), NO_GUESTS),
            Some(To::Record(4))
        );
        // A later one replaces it.
        assert_eq!(
            g.give_back(tag, given(2, Why::NoNeighbour), NO_GUESTS),
            Some(To::Record(4))
        );
        // Read at its next link, in any slot.
        assert_eq!(g.read(6, Some(4)), Some(given(2, Why::NoNeighbour)));
        g.taken(6, Some(4));
        assert_eq!(g.read(6, Some(4)), None);
    }

    #[test]
    fn a_records_new_phone_reads_nothing_of_the_old() {
        let mut g = GivenBacks::<LINKS>::new();
        let tag = g.tag(Some(1), None);
        g.give_back(tag, given(1, Why::Busy), NO_GUESTS);
        g.record_changed(1);
        assert_eq!(g.read(0, Some(1)), None);
        // A message of the old pairing's, given back later, is told to no
        // one, nor is what became of it, and the new pairing takes a tag
        // of its own.
        assert_eq!(g.give_back(tag, given(2, Why::Busy), NO_GUESTS), None);
        assert_eq!(g.list(tag), None);
        assert_ne!(g.tag(Some(1), None), tag);
        assert_eq!(g.read(0, Some(1)), None);
    }

    /// A guest's message has the tag of its recipient tag's bit, 192 and
    /// the bit, whatever the slot; with no recipient tag written, the tag
    /// told to no one.
    #[test]
    fn a_guests_tag_is_its_recipient_tags_bit() {
        let mut g = GivenBacks::<LINKS>::new();
        assert_eq!(g.tag(None, Some(0x25)), 192 + 0x25);
        assert_eq!(g.tag(None, Some(0x25 + 64)), 192 + 0x25);
        assert_eq!(g.tag(None, Some(0)), 192);
        assert_eq!(g.tag(None, None), Sender::Unknown.tag());
        // A link that is a paired phone's sends with its pairing's.
        let paired = g.tag(Some(0), Some(0x25));
        assert!((3..=191).contains(&paired));
    }

    /// A guest's give-back goes to the link then up whose recipient tag's
    /// bit is the tag's, and lasts as long as that link.
    #[test]
    fn a_guests_goes_to_a_link_of_its_bit_while_it_lasts() {
        let mut g = GivenBacks::<LINKS>::new();
        let tag = g.tag(None, Some(0x25));
        assert_eq!(
            g.give_back(tag, given(1, Why::Busy), guests(8, 0x25)),
            Some(To::Guest(8))
        );
        assert_eq!(g.read(8, None), Some(given(1, Why::Busy)));
        // A paired phone's link reads its record's.
        assert_eq!(g.read(8, Some(0)), None);
        g.taken(8, None);
        assert_eq!(g.read(8, None), None);
        g.give_back(tag, given(2, Why::Busy), guests(8, 0x25));
        g.ended(8);
        assert_eq!(g.read(8, None), None, "ended with its link");
        // No link of its bit: told to no one.
        assert_eq!(g.give_back(tag, given(3, Why::Busy), NO_GUESTS), None);
        assert_eq!(g.give_back(tag, given(3, Why::Busy), guests(8, 0x26)), None);
        assert_eq!(g.read(8, None), None);
    }

    /// Two guests of one bit: what was given back to the first after its
    /// link ended goes to the second's link, whose app does not know its
    /// ID; what becomes of either's message goes in the guests' list.
    #[test]
    fn two_guests_of_one_bit() {
        let mut g = GivenBacks::<LINKS>::new();
        let first = g.tag(None, Some(5));
        g.ended(8);
        let second = g.tag(None, Some(5 + 64));
        assert_eq!(first, second);
        assert_eq!(
            g.give_back(first, given(1, Why::NoNeighbour), guests(2, 5 + 64)),
            Some(To::Guest(2))
        );
        assert_eq!(g.read(2, None), Some(given(1, Why::NoNeighbour)));
        assert_eq!(g.list(first), Some(List::Guests));
    }

    /// A pairing's tags are drawn from 3 to 191, wrapping past those a
    /// pairing holds.
    #[test]
    fn tags_wrap_past_the_others_and_those_held() {
        let mut g = GivenBacks::<LINKS>::new();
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

    /// The tag of a message the node kept across a reboot, whose phone's
    /// tag was not kept, is drawn by no pairing: a give-back of it reaches
    /// none.
    #[test]
    fn a_kept_messages_tag_is_drawn_by_no_pairing() {
        let mut g = GivenBacks::<LINKS>::new();
        g.hold(Some(Sender::FIRST_PHONE + 2));
        for i in 0..RECORDS {
            assert_ne!(g.tag(Some(i), None), Sender::FIRST_PHONE + 2);
        }
        assert_eq!(
            g.give_back(Sender::FIRST_PHONE + 2, given(1, Why::Busy), NO_GUESTS),
            None
        );
        assert_eq!(g.list(Sender::FIRST_PHONE + 2), None);
    }

    #[test]
    fn the_nodes_own_reach_no_phone() {
        let mut g = GivenBacks::<LINKS>::new();
        let all = [Some(0); LINKS];
        for s in [Sender::Mailbox, Sender::Unknown, Sender::Bench] {
            assert_eq!(g.give_back(s.tag(), given(1, Why::Busy), all), None);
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
    /// goes on.
    #[test]
    fn a_pairings_tag_and_give_back_are_kept_across_a_reboot() {
        let mut g = GivenBacks::<LINKS>::new();
        let a = g.tag(Some(2), None);
        let b = g.tag(Some(5), None);
        let c = g.tag(Some(6), None);
        g.give_back(a, given(1, Why::Busy), NO_GUESTS);
        g.give_back(c, given(3, Why::NoNeighbour), NO_GUESTS);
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
        assert_eq!(back.give_back(c, given(4, Why::Busy), NO_GUESTS), None);
        assert_eq!(back.tag(Some(2), None), a);
        assert_eq!(back.tag(Some(5), None), b);
        assert_eq!(back.tag(Some(7), None), c + 1, "the counter went on");
        // Nothing kept: nothing restored.
        let none = GivenBacks::<LINKS>::kept(&[0; PHONES_LEN], numbers, now, away);
        assert_eq!(none.read(0, Some(2)), None);
        // A tag no pairing has, a guest's, is not read as a pairing's.
        let mut guest = bytes;
        guest[1 + 2 * KEPT_RECORD] = 200;
        let back = GivenBacks::<LINKS>::kept(&guest, numbers, now, away);
        assert_eq!(back.list(200), Some(List::Guests));
        assert_eq!(back.read(0, Some(2)), None);
    }
}
