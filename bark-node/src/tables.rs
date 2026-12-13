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
use bark_proto::{Duration, Instant, Kept, Node};
use sha2::{Digest, Sha256};

/// Bytes of the header: a program page of the external flash
/// (`carry::SLOT_LEN`), so that it is one write.
pub const HEADER_LEN: usize = crate::carry::SLOT_LEN;

/// The most the tables take: the header, a full neighbour table and every
/// record. 29 215 bytes.
pub const MAX_LEN: usize = HEADER_LEN + NEIGHBOURS * NEIGHBOUR_LEN + RECORDS * RECORD_LEN;

const MAGIC: [u8; 4] = *b"tabl";

/// The tables' layout: tables of another are not taken, so an image that
/// changes an entry's layout or the header's raises it. Headers written
/// before it had the neighbour count's high byte, always 0, in its place;
/// those of 1 had no phones.
const VERSION: u8 = 2;

/// Bytes the application keeps of its phones in the header: each paired
/// record's tag and what it was given back and has not read, and the next
/// tag (`bark_fw_logic::given_back`, spec "Sending", Given back): a tag, a
/// record's number, a message's ID, why and a wait, 10 bytes each, and one.
pub const PHONES_LEN: usize = 1 + bark_link::phones::RECORDS * 10;

const PHONES: usize = 13 + CHECK_LEN;
const _: () = assert!(PHONES + PHONES_LEN <= HEADER_LEN);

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
    check: [u8; CHECK_LEN],
}

impl Header {
    /// The header of the entries `check` was fed, and of `phones`.
    pub fn new(
        neighbours: u16,
        records: u16,
        written_us: u32,
        phones: [u8; PHONES_LEN],
        check: Check,
    ) -> Header {
        Header {
            neighbours,
            records,
            written_us,
            phones,
            check: check.finish(&phones),
        }
    }

    /// Its bytes.
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0xFF; HEADER_LEN];
        b[0..4].copy_from_slice(&MAGIC);
        b[4] = VERSION;
        b[5..7].copy_from_slice(&self.neighbours.to_be_bytes());
        b[7..9].copy_from_slice(&self.records.to_be_bytes());
        b[9..13].copy_from_slice(&self.written_us.to_be_bytes());
        b[13..PHONES].copy_from_slice(&self.check);
        b[PHONES..PHONES + PHONES_LEN].copy_from_slice(&self.phones);
        b
    }

    /// The header in `b`: `None` for an erased or torn one, one of
    /// another layout, or counts beyond the tables'.
    pub fn decode(b: &[u8; HEADER_LEN]) -> Option<Header> {
        let h = Header {
            neighbours: u16::from_be_bytes([b[5], b[6]]),
            records: u16::from_be_bytes([b[7], b[8]]),
            written_us: u32::from_be_bytes([b[9], b[10], b[11], b[12]]),
            phones: b[PHONES..PHONES + PHONES_LEN].try_into().ok()?,
            check: b[13..PHONES].try_into().ok()?,
        };
        let fits = usize::from(h.neighbours) <= NEIGHBOURS && usize::from(h.records) <= RECORDS;
        (b[0..4] == MAGIC && b[4] == VERSION && fits).then_some(h)
    }

    /// Whether `b` is a header of another layout, which is no erased or
    /// torn region: tables to drop.
    pub fn of_another_layout(b: &[u8; HEADER_LEN]) -> bool {
        b[0..4] == MAGIC && b[4] != VERSION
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

    /// Whether `check`, fed the entries read, matches, with the phones.
    pub fn matches(&self, check: Check) -> bool {
        check.finish(&self.phones) == self.check
    }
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

    /// The check of what was fed and then `phones`.
    fn finish(mut self, phones: &[u8; PHONES_LEN]) -> [u8; CHECK_LEN] {
        self.0.update(phones);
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
    /// the tables, with `phones`.
    pub fn header(self, written_us: u32, phones: [u8; PHONES_LEN]) -> Header {
        Header::new(
            self.counts[0],
            self.counts[1],
            written_us,
            phones,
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

/// Give `core`, new after the swap, the entries `h` heads, at `now`, `ago`
/// after they were taken: the neighbour entries and the records it took.
pub fn give_back(
    core: &mut Node,
    h: &Header,
    mut read: impl FnMut(usize, &mut [u8]) -> bool,
    ago: Duration,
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
        if core.remember(&k, ago, now) {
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
        assert_eq!(back, e);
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
        b[4] = 0;
        assert!(read(&b).is_none(), "a header from before the version");
        b[4] = 1;
        assert!(read(&b).is_none(), "a header from before the phones");
        assert!(Header::of_another_layout(
            &b[..HEADER_LEN].try_into().unwrap()
        ));
        b[4] = VERSION + 1;
        assert!(read(&b).is_none());
        let header = |b: &[u8]| -> [u8; HEADER_LEN] { b[..HEADER_LEN].try_into().unwrap() };
        assert!(Header::of_another_layout(&header(&b)));
        let ours = written(&entries(), 0);
        assert!(!Header::of_another_layout(&header(&ours)));
        assert!(!Header::of_another_layout(&[0xFF; HEADER_LEN]), "erased");
    }

    #[test]
    fn the_most_it_takes() {
        assert_eq!(MAX_LEN, 256 + 64 * 57 + 649 * 39);
        assert_eq!(MAX_LEN, 29_215);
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
        let h = writing.header(5, PHONES_OF);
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
