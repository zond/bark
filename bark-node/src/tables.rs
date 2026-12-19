//! What a node keeps of its tables across a reboot into a new image (spec
//! "Updates over the mesh"): the entries its core gives
//! ([`bark_proto::Node::remembered`]), neighbours then message records, in
//! the core's encoding, behind a header.
//!
//! The header is written last and holds a check of the entries and of what
//! the application keeps of its phones in it, so a write a power cut
//! stopped, or an erased region, keeps nothing.

use bark_proto::tables::neighbours::{KEPT_LEN as NEIGHBOUR_LEN, NEIGHBOURS};
use bark_proto::tables::records::{KEPT_LEN as RECORD_LEN, RECORDS};
use bark_proto::{Channel, Duration, Instant, Kept, KeptSlot, Node};
use sha2::{Digest, Sha256};

/// Bytes of the header: a program page of the external flash
/// (`carry::SLOT_LEN`), so that it is one write.
pub const HEADER_LEN: usize = crate::carry::SLOT_LEN;

/// The most the tables take: the header, a full neighbour table and every
/// record. 29 343 bytes.
pub const MAX_LEN: usize = HEADER_LEN + NEIGHBOURS * NEIGHBOUR_LEN + RECORDS * RECORD_LEN;

const MAGIC: [u8; 4] = *b"tabl";

/// The tables' layout: tables of another are not taken, so an image that
/// changes an entry's layout or the header's raises it.
const VERSION: u8 = 6;

/// Where the header's fields lie: the magic, the layout, the neighbour and
/// record counts, the µs to the header's write, the check, then the phones'
/// bytes, the kept slot and the clock chip's reading, and the used byte.
const VERSION_AT: usize = MAGIC.len();
const NEIGHBOURS_AT: usize = VERSION_AT + 1;
const RECORDS_AT: usize = NEIGHBOURS_AT + 2;
const WRITTEN_AT: usize = RECORDS_AT + 2;
const CHECK_AT: usize = WRITTEN_AT + 4;

/// Bytes the application keeps of its phones in the header: each paired
/// record's tag and what it was given back and has not read, and the next
/// tag (`bark_fw_logic::given_back`, spec "Sending", Given back): a tag, a
/// record's number, a message's ID, why as Given back says it
/// (`bark_link::Why`) and a wait, 10 bytes each, and one.
pub const PHONES_LEN: usize = 1 + bark_link::phones::RECORDS * 10;

const PHONES: usize = CHECK_AT + CHECK_LEN;

/// Bytes of the clock chip's reading at the taking, which the firmware
/// encodes (`bark_fw_logic::clock_chip::Taken`).
pub const CLOCK_LEN: usize = 18;

/// The relay's next slot, µs after the taking, all ones for none, and its
/// channel; then the clock chip's reading.
const KEPT: usize = PHONES + PHONES_LEN;
const KEPT_LEN: usize = 5 + CLOCK_LEN;

/// The byte the boot programs to 0 as it reads the clock chip, outside the
/// check: 0xFF as written, and anything else reads as used, so that a
/// program a reset cut reads as used (node.md, "Implementation notes").
pub const USED_AT: usize = KEPT + KEPT_LEN;
const _: () = assert!(USED_AT < HEADER_LEN);

/// Bytes of the check: the first of the entries' SHA-256.
const CHECK_LEN: usize = 8;

/// What the header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Neighbour entries, first.
    pub neighbours: u16,
    /// Records, after them.
    pub records: u16,
    /// µs from when the core gave the tables to the header's write: time
    /// away the core is told of after the reboot.
    pub written_us: u32,
    /// What the application keeps of its phones ([`PHONES_LEN`]).
    pub phones: [u8; PHONES_LEN],
    /// The relay's next slot at the taking.
    pub slot: Option<KeptSlot>,
    /// The clock chip's reading at the taking ([`CLOCK_LEN`]).
    pub clock: [u8; CLOCK_LEN],
    /// The clock chip's reading has been used, by a boot that read the
    /// chip after it.
    pub used: bool,
    check: [u8; CHECK_LEN],
}

impl Header {
    /// The header of the entries `check` was fed, and of `phones`.
    pub fn new(
        neighbours: u16,
        records: u16,
        written_us: u32,
        phones: [u8; PHONES_LEN],
        slot: Option<KeptSlot>,
        clock: [u8; CLOCK_LEN],
        check: Check,
    ) -> Header {
        let kept = kept_bytes(slot, &clock);
        Header {
            neighbours,
            records,
            written_us,
            phones,
            slot,
            clock,
            used: false,
            check: check.finish(&phones, &kept),
        }
    }

    /// Its bytes.
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0xFF; HEADER_LEN];
        b[..VERSION_AT].copy_from_slice(&MAGIC);
        b[VERSION_AT] = VERSION;
        b[NEIGHBOURS_AT..RECORDS_AT].copy_from_slice(&self.neighbours.to_be_bytes());
        b[RECORDS_AT..WRITTEN_AT].copy_from_slice(&self.records.to_be_bytes());
        b[WRITTEN_AT..CHECK_AT].copy_from_slice(&self.written_us.to_be_bytes());
        b[CHECK_AT..PHONES].copy_from_slice(&self.check);
        b[PHONES..PHONES + PHONES_LEN].copy_from_slice(&self.phones);
        b[KEPT..KEPT + KEPT_LEN].copy_from_slice(&kept_bytes(self.slot, &self.clock));
        b[USED_AT] = if self.used { 0 } else { 0xFF };
        b
    }

    /// The header in `b`: `None` for an erased or torn one, one of
    /// another layout, or counts beyond the tables'.
    pub fn decode(b: &[u8; HEADER_LEN]) -> Option<Header> {
        let k = &b[KEPT..KEPT + KEPT_LEN];
        let after = u32::from_be_bytes([k[0], k[1], k[2], k[3]]);
        let slot = match (after, Channel::new(k[4])) {
            (u32::MAX, _) | (_, None) => None,
            (after, Some(channel)) => Some(KeptSlot {
                after: Duration::from_micros(u64::from(after)),
                channel,
            }),
        };
        let h = Header {
            neighbours: u16::from_be_bytes(b[NEIGHBOURS_AT..RECORDS_AT].try_into().ok()?),
            records: u16::from_be_bytes(b[RECORDS_AT..WRITTEN_AT].try_into().ok()?),
            written_us: u32::from_be_bytes(b[WRITTEN_AT..CHECK_AT].try_into().ok()?),
            phones: b[PHONES..PHONES + PHONES_LEN].try_into().ok()?,
            slot,
            clock: k[5..].try_into().ok()?,
            used: b[USED_AT] != 0xFF,
            check: b[CHECK_AT..PHONES].try_into().ok()?,
        };
        let fits = usize::from(h.neighbours) <= NEIGHBOURS && usize::from(h.records) <= RECORDS;
        (b[..VERSION_AT] == MAGIC && b[VERSION_AT] == VERSION && fits).then_some(h)
    }

    /// Whether `b` is a header of another layout, which is no erased or
    /// torn region: tables to drop.
    pub fn of_another_layout(b: &[u8; HEADER_LEN]) -> bool {
        b[..VERSION_AT] == MAGIC && b[VERSION_AT] != VERSION
    }

    /// The entries it counts.
    pub fn entries(&self) -> usize {
        usize::from(self.neighbours) + usize::from(self.records)
    }

    /// Where entry `i` lies, from the header's start, and its length.
    pub fn place(&self, i: usize) -> (usize, usize) {
        let n = usize::from(self.neighbours);
        match i < n {
            true => (HEADER_LEN + i * NEIGHBOUR_LEN, NEIGHBOUR_LEN),
            false => (
                HEADER_LEN + n * NEIGHBOUR_LEN + (i - n) * RECORD_LEN,
                RECORD_LEN,
            ),
        }
    }

    /// Entry `i`, from its bytes at [`Header::place`].
    pub fn entry(&self, i: usize, b: &[u8]) -> Option<Kept> {
        match i < usize::from(self.neighbours) {
            true => b.try_into().ok().map(Kept::Neighbour),
            false => b.try_into().ok().map(Kept::Record),
        }
    }

    /// Whether `check`, fed the entries read, matches, with the phones,
    /// the slot and the clock chip's reading.
    pub fn matches(&self, check: Check) -> bool {
        check.finish(&self.phones, &kept_bytes(self.slot, &self.clock)) == self.check
    }
}

/// The slot and the clock chip's reading as the header holds them: the
/// slot's time after the taking in µs, rounded up and all ones for none,
/// and its channel.
fn kept_bytes(slot: Option<KeptSlot>, clock: &[u8; CLOCK_LEN]) -> [u8; KEPT_LEN] {
    let mut b = [0xFF; KEPT_LEN];
    if let Some(s) = slot {
        let us = s.after.as_micros().min(u64::from(u32::MAX - 1)) as u32;
        b[0..4].copy_from_slice(&us.to_be_bytes());
        b[4] = s.channel.index();
    }
    b[5..].copy_from_slice(clock);
    b
}

/// An entry's bytes, as they are written.
pub fn bytes(k: &Kept) -> &[u8] {
    match k {
        Kept::Neighbour(b) => b,
        Kept::Record(b) => b,
    }
}

/// The check of the entries, fed each in turn.
#[derive(Clone, Default)]
pub struct Check(Sha256);

impl Check {
    /// Fed nothing yet.
    pub fn new() -> Check {
        Check(Sha256::new())
    }

    /// Feed one entry's bytes.
    pub fn add(&mut self, b: &[u8]) {
        self.0.update(b);
    }

    /// The check of what was fed and then `phones` and `kept`.
    fn finish(mut self, phones: &[u8; PHONES_LEN], kept: &[u8; KEPT_LEN]) -> [u8; CHECK_LEN] {
        self.0.update(phones);
        self.0.update(kept);
        let full = self.0.finalize();
        let mut c = [0; CHECK_LEN];
        c.copy_from_slice(&full[..CHECK_LEN]);
        c
    }
}

/// The tables as a node writes them at its reboot: each entry counted
/// and fed to the check as its bytes are written, then the header.
#[derive(Clone, Default)]
pub struct Writing {
    check: Check,
    counts: [u16; 2],
}

impl Writing {
    /// Nothing written yet.
    pub fn new() -> Writing {
        Writing::default()
    }

    /// The bytes of `k`, the next entry, to write after the last.
    pub fn entry<'a>(&mut self, k: &'a Kept) -> &'a [u8] {
        self.counts[usize::from(matches!(k, Kept::Record(_)))] += 1;
        let b = bytes(k);
        self.check.add(b);
        b
    }

    /// The neighbour entries and the records written.
    pub fn counts(&self) -> [u16; 2] {
        self.counts
    }

    /// The header of what was written, `written_us` after the core gave
    /// the tables, with `phones`, the relay's `slot` and the clock chip's
    /// reading.
    pub fn header(
        self,
        written_us: u32,
        phones: [u8; PHONES_LEN],
        slot: Option<KeptSlot>,
        clock: [u8; CLOCK_LEN],
    ) -> Header {
        Header::new(
            self.counts[0],
            self.counts[1],
            written_us,
            phones,
            slot,
            clock,
            self.check,
        )
    }
}

/// An entry's most bytes.
const ENTRY_MAX: usize = if NEIGHBOUR_LEN > RECORD_LEN {
    NEIGHBOUR_LEN
} else {
    RECORD_LEN
};

/// Whether the entries `h` heads are whole, so that a write cut short
/// gives nothing back; `None` if one could not be read. `read` fills its
/// buffer from the bytes at an offset from the header's start, and says
/// whether it could.
pub fn whole(h: &Header, mut read: impl FnMut(usize, &mut [u8]) -> bool) -> Option<bool> {
    let mut buf = [0u8; ENTRY_MAX];
    let mut check = Check::new();
    for i in 0..h.entries() {
        let (at, len) = h.place(i);
        if !read(at, &mut buf[..len]) {
            return None;
        }
        check.add(&buf[..len]);
    }
    Some(h.matches(check))
}

/// Give `core`, new after the swap and told the time away
/// ([`Node::rebooted`]), the entries `h` heads, at `now`: the neighbour
/// entries and the records it took.
pub fn give_back(
    core: &mut Node,
    h: &Header,
    mut read: impl FnMut(usize, &mut [u8]) -> bool,
    now: Instant,
) -> [u16; 2] {
    let mut buf = [0u8; ENTRY_MAX];
    let mut back = [0; 2];
    for i in 0..h.entries() {
        let (at, len) = h.place(i);
        if !read(at, &mut buf[..len]) {
            continue;
        }
        let Some(k) = h.entry(i, &buf[..len]) else {
            continue;
        };
        if core.remember(&k, now) {
            back[usize::from(matches!(k, Kept::Record(_)))] += 1;
        }
    }
    back
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn written(entries: &[Kept], written_us: u32) -> Vec<u8> {
        let mut check = Check::new();
        let mut body = Vec::new();
        for k in entries {
            check.add(bytes(k));
            body.extend_from_slice(bytes(k));
        }
        let n = entries
            .iter()
            .filter(|k| matches!(k, Kept::Neighbour(_)))
            .count();
        let h = Header::new(
            n as u16,
            (entries.len() - n) as u16,
            written_us,
            PHONES_OF,
            SLOT_OF,
            CLOCK_OF,
            check,
        );
        let mut out = h.encode().to_vec();
        out.extend(body);
        out
    }

    fn read(b: &[u8]) -> Option<(Header, Vec<Kept>)> {
        let h = Header::decode(b[..HEADER_LEN].try_into().ok()?)?;
        let mut check = Check::new();
        let mut out = Vec::new();
        for i in 0..h.entries() {
            let (at, len) = h.place(i);
            let e = b.get(at..at + len)?;
            check.add(e);
            out.push(h.entry(i, e)?);
        }
        h.matches(check).then_some((h, out))
    }

    const PHONES_OF: [u8; PHONES_LEN] = [0x5A; PHONES_LEN];
    const CLOCK_OF: [u8; CLOCK_LEN] = [0x3C; CLOCK_LEN];
    const SLOT_OF: Option<KeptSlot> = Some(KeptSlot {
        after: Duration::from_micros(7_654_321),
        channel: match Channel::new(9) {
            Some(c) => c,
            None => unreachable!(),
        },
    });

    fn entries() -> Vec<Kept> {
        let mut v = Vec::new();
        for i in 0..3u8 {
            v.push(Kept::Neighbour([i; NEIGHBOUR_LEN]));
        }
        for i in 0..5u8 {
            v.push(Kept::Record([0x40 + i; RECORD_LEN]));
        }
        v
    }

    #[test]
    fn the_tables_read_back_as_written() {
        let e = entries();
        let (h, back) = read(&written(&e, 123_456)).expect("whole");
        assert_eq!((h.neighbours, h.records, h.written_us), (3, 5, 123_456));
        assert_eq!(h.phones, PHONES_OF);
        assert_eq!((h.slot, h.clock, h.used), (SLOT_OF, CLOCK_OF, false));
        assert_eq!(back, e);
    }

    /// The used byte lies outside the check: programmed to 0 the tables
    /// still read, and any value but 0xFF, as a program cut short leaves,
    /// reads as used; a changed slot or reading fails the check.
    #[test]
    fn the_used_byte_is_outside_the_check() {
        let mut b = written(&entries(), 0);
        b[USED_AT] = 0;
        let (h, _) = read(&b).expect("whole");
        assert!(h.used);
        b[USED_AT] = 0xF7;
        assert!(read(&b).expect("whole").0.used, "a torn program");
        let mut b = written(&entries(), 0);
        b[USED_AT - 1] ^= 1;
        assert!(read(&b).is_none(), "the reading's bytes torn");
        let mut b = written(&entries(), 0);
        b[KEPT] ^= 1;
        assert!(read(&b).is_none(), "the slot's bytes torn");
    }

    #[test]
    fn a_torn_write_or_an_erased_region_keeps_nothing() {
        let e = entries();
        let mut b = written(&e, 0);
        assert!(read(&[0xFF; MAX_LEN]).is_none(), "erased");
        let end = b.len();
        b[end - 7..].fill(0xFF);
        assert!(read(&b).is_none(), "the last entry cut short");
        let mut b = written(&e, 0);
        b[..HEADER_LEN].fill(0xFF);
        assert!(read(&b).is_none(), "no header");
        let mut b = written(&e, 0);
        b[PHONES + 3] ^= 1;
        assert!(read(&b).is_none(), "the phones' bytes torn");
    }

    #[test]
    fn tables_of_another_layout_keep_nothing() {
        let mut b = written(&entries(), 0);
        b[VERSION_AT] = 0;
        assert!(read(&b).is_none(), "a header from before the version");
        b[VERSION_AT] = 1;
        assert!(read(&b).is_none(), "a header from before the phones");
        b[VERSION_AT] = 2;
        assert!(read(&b).is_none(), "a header from before the clock chip");
        b[VERSION_AT] = 3;
        assert!(read(&b).is_none(), "a header from before the role byte");
        b[VERSION_AT] = 4;
        assert!(read(&b).is_none(), "a header from before a record's notice");
        b[VERSION_AT] = 5;
        assert!(
            read(&b).is_none(),
            "a header from before the guests' tags and Given back without no way"
        );
        assert!(Header::of_another_layout(
            &b[..HEADER_LEN].try_into().unwrap()
        ));
        b[VERSION_AT] = VERSION + 1;
        assert!(read(&b).is_none());
        let header = |b: &[u8]| -> [u8; HEADER_LEN] { b[..HEADER_LEN].try_into().unwrap() };
        assert!(Header::of_another_layout(&header(&b)));
        let ours = written(&entries(), 0);
        assert!(!Header::of_another_layout(&header(&ours)));
        assert!(!Header::of_another_layout(&[0xFF; HEADER_LEN]), "erased");
    }

    #[test]
    fn the_most_it_takes() {
        assert_eq!(MAX_LEN, 256 + 64 * 59 + 649 * 39);
        assert_eq!(MAX_LEN, 29_343);
    }

    fn bytes_at(written: &[u8]) -> impl FnMut(usize, &mut [u8]) -> bool + '_ {
        |at, out| match written.get(at..at + out.len()) {
            Some(b) => {
                out.copy_from_slice(b);
                true
            }
            None => false,
        }
    }

    #[test]
    fn what_is_written_is_whole_until_a_byte_changes_or_is_missing() {
        let entries = [
            Kept::Neighbour([1; NEIGHBOUR_LEN]),
            Kept::Neighbour([2; NEIGHBOUR_LEN]),
            Kept::Record([3; RECORD_LEN]),
        ];
        let mut writing = Writing::new();
        let mut body = Vec::new();
        for k in &entries {
            body.extend_from_slice(writing.entry(k));
        }
        assert_eq!(writing.counts(), [2, 1]);
        let h = writing.header(5, PHONES_OF, SLOT_OF, CLOCK_OF);
        let mut written = h.encode().to_vec();
        written.extend(body);
        let h = Header::decode(written[..HEADER_LEN].try_into().unwrap()).expect("a header");
        assert_eq!((h.neighbours, h.records, h.written_us), (2, 1, 5));
        assert_eq!(whole(&h, bytes_at(&written)), Some(true));
        let last = written.len() - 1;
        written[last] ^= 1;
        assert_eq!(whole(&h, bytes_at(&written)), Some(false));
        assert_eq!(whole(&h, bytes_at(&written[..last])), None);
    }
}
