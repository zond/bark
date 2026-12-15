//! Images gathered from their coded pieces into a flash in RAM, with
//! power cuts at every flash operation; blocks that fail their checks;
//! and an image gathered through the external flash's driver on a fake
//! chip.

use core::mem::size_of;
use std::vec;
use std::vec::Vec;

use super::*;
use crate::code::encode_piece;
use crate::ext_flash::fake;
use crate::layout::external::MAILBOX;

/// The power went: every later operation fails until the next boot.
#[derive(Debug, PartialEq)]
struct Cut;

/// The external flash in RAM, up to the mailbox: a program only clears
/// bits, an erase sets a sector to `0xFF`. The operation the power is cut
/// in is done half: the first half of the sector erased, or of the bytes
/// programmed, one of the states a real cut can leave.
struct Ram {
    mem: Vec<u8>,
    budget: Option<usize>,
    dead: bool,
    /// Polls of `done` before the operation under way ends.
    busy: u8,
    /// Programs and erases started.
    ops: usize,
}

impl Ram {
    fn new() -> Ram {
        Ram {
            mem: vec![0xff; MAILBOX.start as usize],
            budget: None,
            dead: false,
            busy: 0,
            ops: 0,
        }
    }

    fn cut_now(&mut self) -> Result<bool, Cut> {
        if self.dead {
            return Err(Cut);
        }
        assert_eq!(self.busy, 0, "an operation started over another");
        self.ops += 1;
        match &mut self.budget {
            Some(0) => {
                self.dead = true;
                Ok(true)
            }
            Some(n) => {
                *n -= 1;
                Ok(false)
            }
            None => Ok(false),
        }
    }

    /// The next boot.
    fn revive(&mut self) {
        self.dead = false;
        self.budget = None;
        self.busy = 0;
    }
}

impl Flash for Ram {
    type Error = Cut;

    fn read(&mut self, address: u32, bytes: &mut [u8]) -> Result<(), Cut> {
        if self.dead {
            return Err(Cut);
        }
        assert_eq!(self.busy, 0, "a read while the chip works");
        let at = address as usize;
        bytes.copy_from_slice(&self.mem[at..at + bytes.len()]);
        Ok(())
    }

    fn start_program(&mut self, address: u32, data: &[u8]) -> Result<(), Cut> {
        assert!(address % PROGRAM_PAGE + data.len() as u32 <= PROGRAM_PAGE);
        let cut = self.cut_now()?;
        let n = if cut { data.len() / 2 } else { data.len() };
        let at = address as usize;
        for (m, &d) in self.mem[at..at + n].iter_mut().zip(data) {
            *m &= d;
        }
        if cut {
            return Err(Cut);
        }
        self.busy = 2;
        Ok(())
    }

    fn start_erase(&mut self, address: u32) -> Result<(), Cut> {
        assert!(address.is_multiple_of(SECTOR));
        let cut = self.cut_now()?;
        let at = address as usize;
        let n = if cut { SECTOR / 2 } else { SECTOR } as usize;
        self.mem[at..at + n].fill(0xff);
        if cut {
            return Err(Cut);
        }
        self.busy = 3;
        Ok(())
    }

    fn done(&mut self) -> Result<bool, Cut> {
        if self.dead {
            return Err(Cut);
        }
        match self.busy {
            0 => Ok(true),
            _ => {
                self.busy -= 1;
                Ok(false)
            }
        }
    }

    fn finish(&mut self) -> Result<(), Cut> {
        match self.dead {
            true => Err(Cut),
            false => Ok(()),
        }
    }

    /// Never asked: RAM writes what it is given but in a cut.
    fn not_written(&self) -> Cut {
        Cut
    }
}

/// A fixed sequence of pseudo-random numbers (xorshift64).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// An image as a holder packs it.
#[derive(Clone)]
struct Built {
    image: Image,
    /// The header and the firmware, padded to whole pieces.
    stream: Vec<u8>,
    /// Each block's data pieces, the table's first.
    blocks: Vec<Vec<[u8; PIECE]>>,
}

fn sha(bytes: &[u8]) -> [u8; HASH_LEN] {
    Sha256::digest(bytes).into()
}

/// Where the header's first slot's signature ends.
const ONE_SLOT: usize = SIGNED_LEN + 1 + SIGNATURE_LEN;

/// An image of a random header with one signature slot, naming key 1, as
/// the mesh carries one, and `firmware` random bytes.
fn build(firmware: usize, seed: u64) -> Built {
    let mut rng = Rng(seed);
    let mut stream: Vec<u8> = (0..HEADER_LEN + firmware)
        .map(|_| rng.next() as u8)
        .collect();
    stream[SIGNED_LEN] = 1;
    stream[ONE_SLOT..HEADER_LEN].fill(0);
    from_stream(stream)
}

/// An image of `stream`, its header and firmware, as [`build`] makes it:
/// its table the header's signed bytes, its first slot's signature and
/// each other block's entry, the image named with the slot's key.
fn from_stream(mut stream: Vec<u8>) -> Built {
    let mut table = stream[..SIGNED_LEN].to_vec();
    table.extend_from_slice(&stream[SIGNED_LEN + 1..ONE_SLOT]);
    let key = stream[SIGNED_LEN];
    stream.resize(stream.len().next_multiple_of(PIECE), 0);
    let pieces: Vec<[u8; PIECE]> = stream
        .chunks(PIECE)
        .map(|c| c.try_into().unwrap())
        .collect();
    let mut blocks: Vec<Vec<[u8; PIECE]>> = pieces.chunks(DATA).map(|c| c.to_vec()).collect();
    for (b, data) in blocks.iter().enumerate() {
        // Block 1's entry leaves out the header.
        let from = if b == 0 { HEADER_LEN } else { 0 };
        table.extend_from_slice(&sha(&data.as_flattened()[from..])[..ENTRY]);
    }
    table.resize(table.len().next_multiple_of(PIECE), 0);
    blocks.insert(
        0,
        table.chunks(PIECE).map(|c| c.try_into().unwrap()).collect(),
    );
    let image = Image {
        blocks: blocks.len() as u8,
        last: blocks.last().unwrap().len() as u8,
        version: 7,
        key,
    };
    for (b, data) in blocks.iter().enumerate() {
        assert_eq!(usize::from(image.pieces(b as u8)), data.len());
    }
    Built {
        image,
        stream,
        blocks,
    }
}

/// The table of `built` as a node that seeks it gathers it: coded pieces
/// from `first` on, decoded.
fn sought(built: &Built, first: usize) -> Table {
    let mut t = Table::seek(built.image);
    let n = usize::from(built.image.pieces(0));
    for j in 0..n {
        let k = ((first + j) % CODED) as u8;
        assert_eq!(
            t.take(k, &encode_piece(&built.blocks[0], k).unwrap()),
            Offer::Kept
        );
    }
    assert!(t.complete());
    assert!(t.decode());
    t
}

/// Table and two blocks, of 64 pieces and of 5.
fn small() -> Built {
    build(69 * PIECE - HEADER_LEN - 100, 1)
}

/// Hands pieces to the store as holders would: each block's from a
/// random piece on, every seventh lost.
struct Feeder {
    next: Vec<u8>,
    /// A piece to send in place of the true one: block, index, bytes.
    forged: Option<(u8, u8, [u8; PIECE])>,
    events: Vec<Poll>,
}

impl Feeder {
    fn new(built: &Built, seed: u64) -> Feeder {
        let mut rng = Rng(seed);
        Feeder {
            next: built
                .blocks
                .iter()
                .map(|_| (rng.next() % CODED as u64) as u8)
                .collect(),
            forged: None,
            events: Vec::new(),
        }
    }

    /// Poll until idle, keeping the events.
    fn settle<F: Flash>(&mut self, store: &mut Store, flash: &mut F) -> Result<(), F::Error> {
        for _ in 0..1_000_000 {
            match store.poll(flash)? {
                Poll::Idle => return Ok(()),
                Poll::Busy | Poll::Again => {}
                e => self.events.push(e),
            }
        }
        panic!("the store never idles");
    }

    /// Gather until the image is whole.
    fn gather<F: Flash>(
        &mut self,
        built: &Built,
        store: &mut Store,
        flash: &mut F,
    ) -> Result<(), F::Error> {
        for _ in 0..100_000 {
            self.settle(store, flash)?;
            if store.whole() {
                return Ok(());
            }
            let first = store.lacks().unwrap();
            for b in first..(first + LANES as u8).min(built.image.blocks) {
                let k = self.next[usize::from(b)];
                self.next[usize::from(b)] = ((usize::from(k) + 1) % CODED) as u8;
                if k % 7 == 3 {
                    continue;
                }
                let piece = match self.forged {
                    Some((fb, fk, bytes)) if (fb, fk) == (b, k) => {
                        self.forged = None;
                        bytes
                    }
                    _ => encode_piece(&built.blocks[usize::from(b)], k).unwrap(),
                };
                store.offer(b, k, &piece);
                // A piece arrives while the store works.
                store.poll(flash)?;
            }
        }
        panic!("the image never came whole");
    }
}

/// The flash holds the image, the table and the header, and the store
/// says so, also after a reset.
fn check<F: Flash>(built: &Built, store: &Store, flash: &mut F)
where
    F::Error: core::fmt::Debug,
{
    assert!(store.whole());
    let table = built.blocks[0].as_flattened();
    let kept = store.table().unwrap().bytes().unwrap();
    assert_eq!(kept, &table[..kept.len()]);
    let header = store.header(flash).unwrap().unwrap();
    assert_eq!(&header[..], &built.stream[..HEADER_LEN]);
    let firmware = &built.stream[HEADER_LEN..];
    let mut dfu = vec![0u8; firmware.len()];
    flash.read(DFU.start, &mut dfu).unwrap();
    assert!(dfu == firmware, "the staged slot differs");
    let mut again = Store::open(flash).unwrap();
    assert_eq!(again.table().unwrap().bytes(), Some(kept));
    assert_eq!(again.begin(&sought(built, 0)), Begin::Resumed);
    while again.poll(flash).unwrap() != Poll::Idle {}
    assert!(again.whole());
}

fn gathered(built: &Built, seed: u64) -> (Ram, Feeder) {
    let mut flash = Ram::new();
    let mut store = Store::open(&mut flash).unwrap();
    assert_eq!(store.begin(&sought(built, seed as usize)), Begin::Started);
    let mut feeder = Feeder::new(built, seed);
    feeder.gather(built, &mut store, &mut flash).unwrap();
    check(built, &store, &mut flash);
    (flash, feeder)
}

#[test]
fn the_check_is_crc_32() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn an_image_is_gathered() {
    let built = small();
    let (flash, feeder) = gathered(&built, 2);
    // The short last block comes whole first; the table came with `begin`.
    let decoded = [Poll::Decoded(2), Poll::Decoded(1)];
    assert_eq!(feeder.events, decoded);
    // Clearing: the head, the two blocks' lanes and the 5 sectors of the
    // image, 14; the record; the table's piece in 16 parts of up to
    // `CHUNK` bytes and its byte; every slot in 16 programs; block 1's 64
    // slots and its byte, block 2's 5 slots and its byte, and 1 096 writes
    // of the two blocks' header and image, each group's two pieces in parts
    // of up to `CHUNK` bytes, split also where a page or the header ends;
    // the lanes of the two blocks erased, 8.
    let slot = WRITTEN.div_ceil(CHUNK);
    assert_eq!(slot, 16);
    assert_eq!(
        flash.ops,
        14 + 1 + (16 + 1) + (64 * slot + 1) + (5 * slot + 1) + 1096 + 8
    );
}

#[test]
fn a_larger_image_is_gathered_a_lane_a_block() {
    // Eight blocks of image, each in a lane of its own.
    let built = build(7 * DATA * PIECE + 3000, 3);
    assert_eq!(built.image.blocks, 9);
    let (_, feeder) = gathered(&built, 4);
    assert_eq!(feeder.events.len(), 8);
}

#[test]
fn the_largest_image_is_gathered() {
    // The most the lanes hold: 47 blocks of image behind the header, the
    // table in three pieces.
    let built = build((MAX_BLOCKS - 1) * DATA * PIECE - HEADER_LEN, 5);
    assert_eq!(usize::from(built.image.blocks), MAX_BLOCKS);
    assert_eq!(built.blocks[0].len(), TABLE_PIECES);
    gathered(&built, 6);
    let mut too_large = Table::seek(Image {
        last: DATA as u8,
        blocks: built.image.blocks + 1,
        ..built.image
    });
    too_large.decoded = true;
    let mut flash = Ram::new();
    let mut store = Store::open(&mut flash).unwrap();
    assert_eq!(store.begin(&too_large), Begin::Unfit);
    assert_eq!(store.begin(&Table::seek(built.image)), Begin::Unfit);
}

#[test]
fn a_power_cut_at_every_operation_loses_nothing() {
    let built = small();
    let table = sought(&built, 7);
    let (clean, _) = gathered(&built, 7);
    for budget in 0..clean.ops {
        let mut flash = Ram::new();
        flash.budget = Some(budget);
        let mut store = Store::open(&mut flash).unwrap();
        store.begin(&table);
        let mut feeder = Feeder::new(&built, 7);
        let mut cuts = 0;
        while let Err(Cut) = feeder.gather(&built, &mut store, &mut flash) {
            cuts += 1;
            flash.revive();
            store = Store::open(&mut flash).unwrap();
            // The table the head kept, if it kept it whole, is the one
            // written: the firmware proves it again before it goes on.
            if let Some(kept) = store.table() {
                assert_eq!(kept.bytes(), table.bytes(), "cut at operation {budget}");
            }
            assert_ne!(store.begin(&table), Begin::Unfit);
        }
        assert_eq!(cuts, 1, "cut at operation {budget}");
        check(&built, &store, &mut flash);
    }
}

/// A store cleared is the empty one, whatever it held: one that gathered
/// an image opens and gathers it again as a store built empty does.
#[test]
fn a_store_cleared_is_an_empty_one() {
    let built = small();
    let (fresh, events) = gathered(&built, 2);
    let mut used_flash = Ram::new();
    let mut store = Store::open(&mut used_flash).unwrap();
    store.begin(&sought(&built, 2));
    Feeder::new(&built, 2)
        .gather(&built, &mut store, &mut used_flash)
        .unwrap();
    assert!(store.whole());
    store.clear();
    let mut flash = Ram::new();
    store.reopen();
    while !store.opened() {
        store.poll(&mut flash).unwrap();
    }
    assert_eq!(store.begin(&sought(&built, 2)), Begin::Started);
    let mut feeder = Feeder::new(&built, 2);
    feeder.gather(&built, &mut store, &mut flash).unwrap();
    check(&built, &store, &mut flash);
    assert_eq!((flash.ops, feeder.events), (fresh.ops, events.events));
}

#[test]
fn a_block_that_fails_its_hash_is_gathered_again() {
    let built = small();
    let mut flash = Ram::new();
    let mut store = Store::open(&mut flash).unwrap();
    store.begin(&sought(&built, 8));
    let mut feeder = Feeder::new(&built, 8);
    let k = feeder.next[1];
    let mut forged = encode_piece(&built.blocks[1], k).unwrap();
    forged[100] ^= 1;
    feeder.forged = Some((1, k, forged));
    feeder.gather(&built, &mut store, &mut flash).unwrap();
    let failed = feeder.events.iter().position(|&e| e == Poll::Failed(1));
    let decoded = feeder.events.iter().position(|&e| e == Poll::Decoded(1));
    assert!(failed.unwrap() < decoded.unwrap(), "{:?}", feeder.events);
    check(&built, &store, &mut flash);
}

/// Block 1's header is the one the table gives, every byte of it: a
/// header that differs in the key's byte or the signature, that carries a
/// second slot, or a byte past it, fails its block, whose entry leaves the
/// header out (spec "Updates over the mesh").
#[test]
fn a_header_not_the_tables_fails_its_block() {
    let built = small();
    let table = sought(&built, 9);
    let header: [u8; HEADER_LEN] = built.stream[..HEADER_LEN].try_into().unwrap();
    assert_eq!(table.header(), header);
    let changed = |at: usize, to: u8| {
        let mut s = built.stream.clone();
        s[at] = to;
        s
    };
    for stream in [
        changed(SIGNED_LEN, 2),
        changed(ONE_SLOT - 1, !built.stream[ONE_SLOT - 1]),
        changed(ONE_SLOT, 2),
        changed(HEADER_LEN - 1, 1),
    ] {
        let mut wrong = from_stream(stream);
        // The entries alike, the header not the table's.
        wrong.blocks[0] = built.blocks[0].clone();
        let mut flash = Ram::new();
        let mut store = Store::open(&mut flash).unwrap();
        store.begin(&table);
        let mut feeder = Feeder::new(&wrong, 11);
        for _ in 0..80 {
            let k = feeder.next[1];
            feeder.next[1] = ((usize::from(k) + 1) % CODED) as u8;
            store.offer(1, k, &encode_piece(&wrong.blocks[1], k).unwrap());
            feeder.settle(&mut store, &mut flash).unwrap();
        }
        assert!(feeder.events.iter().all(|&e| e == Poll::Failed(1)));
        assert!(!feeder.events.is_empty());
        assert_eq!(store.lacks(), Some(1));
    }
}

/// The key the proof's tests sign with.
fn signer() -> ed25519_compact::KeyPair {
    ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([3; 32]))
}

fn proof_keys() -> [Key; KEYS] {
    let mut k = [Key::NONE; KEYS];
    k[1] = Key {
        id: 4,
        public: *signer().pk,
    };
    k
}

/// A second key held, and another's signer.
fn other_signer() -> ed25519_compact::KeyPair {
    ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([5; 32]))
}

/// The keys held: key 4 of [`signer`], and key 6 of [`other_signer`] first
/// if `other`.
fn keys_held(other: bool) -> [Key; KEYS] {
    let mut k = proof_keys();
    if other {
        k[0] = Key {
            id: 6,
            public: *other_signer().pk,
        };
    }
    k
}

/// `built`'s header with a signature by [`other_signer`], key 6, in its
/// second slot.
fn second_slot(built: &Built) -> [u8; HEADER_LEN] {
    let mut h: [u8; HEADER_LEN] = built.stream[..HEADER_LEN].try_into().unwrap();
    let signature = *other_signer().sk.sign(&h[..SIGNED_LEN], None);
    h[SIGNED_LEN + sign::SLOT_LEN] = 6;
    h[SIGNED_LEN + sign::SLOT_LEN + 1..SIGNED_LEN + 2 * sign::SLOT_LEN].copy_from_slice(&signature);
    h
}

/// An image of random firmware under a header of `version`, `table` its
/// table hash, signed by [`signer`] in its first slot.
fn signed(firmware: usize, version: u32, table: Option<[u8; HASH_LEN]>) -> Built {
    let mut rng = Rng(u64::from(version));
    let body: Vec<u8> = (0..firmware).map(|_| rng.next() as u8).collect();
    let mut entries = Entries::new();
    entries.feed(&[0; HEADER_LEN], |_, _| ());
    entries.feed(&body, |_, _| ());
    let mut h = Header {
        version,
        length: firmware as u32,
        hash: sha(&body),
        table: table.unwrap_or_else(|| entries.finish(firmware as u32, |_, _| ())),
    }
    .encode();
    h[SIGNED_LEN] = 4;
    let signature = *signer().sk.sign(&h[..SIGNED_LEN], None);
    h[SIGNED_LEN + 1..SIGNED_LEN + sign::SLOT_LEN].copy_from_slice(&signature);
    let mut stream = h.to_vec();
    stream.extend_from_slice(&body);
    let mut built = from_stream(stream);
    built.image.version = version;
    built
}

/// Block 0 alone, of an image signed by a held key whose header carries
/// the hash of its entries, proves it, gathered from coded pieces in RAM
/// and again as the store kept it after a reset; a table, a version, a
/// shape or a key not the header's does not (spec "Updates over the
/// mesh").
#[test]
fn the_table_proves_the_image() {
    let firmware = 44 * DATA * PIECE + 500;
    let built = signed(firmware, 9, None);
    assert_eq!(built.blocks[0].len(), 3);
    let image = built.image;
    let keys = proof_keys();
    // From the last three coded pieces, none of them data.
    let table = sought(&built, CODED - 3);
    let h = check_proof(&table, 8, &keys).unwrap();
    assert_eq!((h.version, h.length), (9, firmware as u32));
    // The table the holder makes of what it holds is the same.
    let header: &[u8; HEADER_LEN] = built.stream[..HEADER_LEN].try_into().unwrap();
    let mut made = Table::new(header, &keys).unwrap();
    assert_eq!(made.image(), image);
    let mut tabling = Tabling::new();
    tabling.feed(&mut made, &built.stream[..HEADER_LEN + firmware]);
    let hashes = tabling.finish(&mut made);
    assert_eq!(hashes.table, h.table);
    assert_eq!(hashes.firmware, h.hash);
    assert_eq!(made.bytes(), table.bytes());
    // The store begins with it, and after a reset it proves again.
    let mut flash = Ram::new();
    let mut store = Store::open(&mut flash).unwrap();
    assert_eq!(store.begin(&table), Begin::Started);
    Feeder::new(&built, 1)
        .settle(&mut store, &mut flash)
        .unwrap();
    assert_eq!(store.lacks(), Some(1));
    let store = Store::open(&mut flash).unwrap();
    assert_eq!(store.lacks(), Some(1));
    assert_eq!(check_proof(store.table().unwrap(), 8, &keys), Ok(h));
    // Running it already, or another version than the one sought.
    assert_eq!(check_proof(&table, 9, &keys), Err(ProofError::Version(9)));
    let as_sought = |image: Image| {
        let mut t = Table::seek(image);
        for k in 0..3 {
            t.take(k, &built.blocks[0][usize::from(k)]);
        }
        assert!(t.decode());
        t
    };
    let other = Image {
        version: 10,
        ..image
    };
    assert_eq!(
        check_proof(&as_sought(other), 8, &keys),
        Err(ProofError::Version(9))
    );
    let longer = Image {
        last: image.last - 1,
        ..image
    };
    assert_eq!(
        check_proof(&as_sought(longer), 8, &keys),
        Err(ProofError::Shape)
    );
    assert_eq!(
        check_proof(&table, 8, &[Key::NONE; KEYS]),
        Err(ProofError::Signature(SignatureError::UnknownKey))
    );
    // An entry changed.
    let mut junk = built.blocks[0][1];
    junk[3] ^= 1;
    let mut t = Table::seek(image);
    t.take(0, &built.blocks[0][0]);
    t.take(1, &junk);
    t.take(2, &built.blocks[0][2]);
    assert!(t.decode());
    assert_eq!(check_proof(&t, 8, &keys), Err(ProofError::Table));
    // Signed, but carrying another table's hash.
    let wrong = signed(firmware, 9, Some([1; HASH_LEN]));
    assert_eq!(
        check_proof(&sought(&wrong, 0), 8, &keys),
        Err(ProofError::Table)
    );
    // Not decoded.
    assert_eq!(
        check_proof(&Table::seek(image), 8, &keys),
        Err(ProofError::Unread)
    );
}

/// The table carries the one signature of the key it is named with, so a
/// header's second slot is not in it: a holder whose header also carries
/// another key's signature makes the same table, serves the same header in
/// block 1, and names the image with the first key it holds under which a
/// signature verifies (spec "Updates over the mesh").
#[test]
fn the_table_carries_one_signature() {
    let firmware = 3 * DATA * PIECE + 77;
    let built = signed(firmware, 9, None);
    let one: [u8; HEADER_LEN] = built.stream[..HEADER_LEN].try_into().unwrap();
    let two = second_slot(&built);
    let a = Table::new(&one, &keys_held(true)).unwrap();
    let b = Table::new(&two, &keys_held(false)).unwrap();
    assert_eq!(a.image(), built.image);
    assert_eq!(a.bytes(), b.bytes());
    assert_eq!(a.header(), one);
    assert_eq!(b.header(), one);
    // Named with the first key held that verifies: key 6, then its header
    // carries key 6's signature alone.
    let c = Table::new(&two, &keys_held(true)).unwrap();
    assert_eq!(c.image().key, 6);
    assert_eq!(c.header()[SIGNED_LEN], 6);
    assert_eq!(c.header()[ONE_SLOT..], [0; HEADER_LEN - ONE_SLOT]);
    assert_eq!(
        c.header()[SIGNED_LEN + 1..ONE_SLOT],
        two[SIGNED_LEN + sign::SLOT_LEN + 1..SIGNED_LEN + 2 * sign::SLOT_LEN]
    );
    // A first slot of junk under the key, the real signature in the
    // second: the table carries the one that verifies.
    let mut junk = one;
    junk[SIGNED_LEN + sign::SLOT_LEN..SIGNED_LEN + 2 * sign::SLOT_LEN]
        .copy_from_slice(&one[SIGNED_LEN..ONE_SLOT]);
    junk[SIGNED_LEN + 1..ONE_SLOT].fill(0x33);
    let d = Table::new(&junk, &keys_held(false)).unwrap();
    assert_eq!(d.header(), one);
    assert!(sign::verify(&d.header(), &keys_held(false)).is_ok());
    // A header no held key signed makes no table.
    assert_eq!(
        Table::new(&one, &[Key::NONE; KEYS]).map(|t| t.image()),
        Err(ProofError::Signature(SignatureError::UnknownKey))
    );
}

/// The signature must be that of the key the image is named with, which
/// the node holds, and the padding zero: a table named with another held
/// key, a key not held, or a byte past its entries, does not prove.
#[test]
fn the_proof_checks_every_byte_of_the_table() {
    let firmware = 3 * DATA * PIECE + 77;
    let built = signed(firmware, 9, None);
    let image = built.image;
    let keys = keys_held(true);
    assert!(check_proof(&sought(&built, 0), 8, &keys).is_ok());
    // The same bytes, named with key 6, which did not sign them.
    let mut renamed = built.clone();
    renamed.image.key = 6;
    assert_eq!(
        check_proof(&sought(&renamed, 0), 8, &keys),
        Err(ProofError::Signature(SignatureError::Bad))
    );
    // Named with a key not held.
    renamed.image.key = 9;
    assert_eq!(
        check_proof(&sought(&renamed, 0), 8, &keys),
        Err(ProofError::Signature(SignatureError::UnknownKey))
    );
    // A byte of the padding.
    let len = TABLE_HEAD + ENTRY * usize::from(image.blocks - 1);
    assert!(len < PIECE);
    let mut padded = built.clone();
    padded.blocks[0][0][PIECE - 1] = 1;
    assert_eq!(
        check_proof(&sought(&padded, 0), 8, &keys),
        Err(ProofError::Padding)
    );
}

/// A table sought takes each coded piece once and as many as it is made
/// of; one that failed takes them again.
#[test]
fn a_table_sought_takes_its_pieces() {
    // A table of three pieces.
    let built = build(44 * DATA * PIECE, 30);
    let block = &built.blocks[0];
    let piece = |k: u8| encode_piece(block, k).unwrap();
    let mut t = Table::seek(built.image);
    assert_eq!(t.piece(0), None);
    assert_eq!(t.bytes(), None);
    assert!(!t.decode());
    assert_eq!(t.take(NONE, &piece(0)), Offer::Outside);
    assert_eq!(t.take(200, &piece(200)), Offer::Kept);
    assert_eq!(t.take(200, &piece(200)), Offer::Held);
    assert_eq!(t.take(7, &piece(7)), Offer::Kept);
    assert!(!t.complete());
    assert_eq!(t.take(1, &piece(1)), Offer::Kept);
    assert!(t.complete());
    assert_eq!(t.take(2, &piece(2)), Offer::Enough);
    assert!(t.decode());
    assert_eq!(t.take(2, &piece(2)), Offer::Decoded);
    for (i, p) in block.iter().enumerate() {
        assert_eq!(t.piece(i), Some(p));
    }
    t.again();
    assert_eq!(t.bytes(), None);
    assert_eq!(t.take(200, &piece(200)), Offer::Kept);
}

/// A table decoded a part at a time is the table decoded whole, and takes
/// no piece while it decodes.
#[test]
fn a_table_decoded_in_parts_is_the_table() {
    let built = build(44 * DATA * PIECE, 30);
    let whole = sought(&built, 100);
    let mut t = Table::seek(built.image);
    for j in 0..usize::from(built.image.pieces(0)) {
        let k = (100 + j) as u8;
        t.take(k, &encode_piece(&built.blocks[0], k).unwrap());
    }
    let mut parts = 0;
    while !t.decode_part(16) {
        parts += 1;
        assert!(t.complete());
        assert_eq!(t.bytes(), None);
        assert_eq!(
            t.take(7, &encode_piece(&built.blocks[0], 7).unwrap()),
            Offer::Enough
        );
    }
    assert_eq!(parts, PIECE.div_ceil(16) - 1);
    assert_eq!(t.bytes(), whole.bytes());
    assert!(t.decode_part(16));
}

/// A table reset to another image holds none of the pieces it took.
#[test]
fn a_table_reset_seeks_its_new_image() {
    let built = build(44 * DATA * PIECE, 30);
    let other = build(3 * DATA * PIECE, 31);
    let mut t = sought(&built, 0);
    t.reset(other.image);
    assert_eq!(t.image(), other.image);
    assert_eq!(t.bytes(), None);
    assert!(!t.complete());
    let n = usize::from(other.image.pieces(0));
    for k in 0..n as u8 {
        assert_eq!(
            t.take(k, &encode_piece(&other.blocks[0], k).unwrap()),
            Offer::Kept
        );
    }
    assert!(t.decode());
    assert_eq!(t.bytes(), sought(&other, 0).bytes());
}

#[test]
fn every_block_of_the_image_is_taken() {
    let built = build(9 * DATA * PIECE, 12);
    let mut flash = Ram::new();
    let mut store = Store::open(&mut flash).unwrap();
    let piece = [0u8; PIECE];
    assert_eq!(store.offer(1, 0, &piece), Offer::NotReady);
    store.begin(&sought(&built, 12));
    assert_eq!(store.offer(1, 0, &piece), Offer::NotReady);
    let mut feeder = Feeder::new(&built, 13);
    feeder.settle(&mut store, &mut flash).unwrap();
    assert_eq!(store.lacks(), Some(1));
    assert_eq!(store.offer(0, 0, &piece), Offer::Decoded);
    assert_eq!(store.offer(4, 255, &piece), Offer::Outside);
    assert_eq!(store.offer(built.image.blocks, 0, &piece), Offer::Outside);
    assert_eq!(store.offer(1, 9, &piece), Offer::Kept);
    assert_eq!(store.offer(1, 9, &piece), Offer::Held);
    // The last block, far from the first lacked, is taken too.
    let last = built.image.blocks - 1;
    assert_eq!(store.offer(last, 0, &piece), Offer::Kept);
    assert_eq!(store.offer(5, 0, &piece), Offer::Busy);
    feeder.settle(&mut store, &mut flash).unwrap();
    assert!(feeder.events.is_empty());
    assert_eq!(store.offer(last, 0, &piece), Offer::Held);
    assert_eq!(store.offer(5, 0, &piece), Offer::Kept);
    assert_eq!(store.offer(6, 0, &piece), Offer::Kept);
    assert_eq!(store.offer(3, 0, &piece), Offer::Busy);
}

/// A full block decoded from none of its data pieces, the worst case,
/// takes the steps `bark-fw/README.md` gives ("Bench build"), by which a
/// bench run tells the update's task at work from one woken without end;
/// one from its data pieces alone takes under a twelfth of them.
#[test]
fn a_block_decoded_from_coded_pieces_takes_its_steps() {
    let built = build(4 * DATA * PIECE, 5);
    let table = sought(&built, 0);
    let steps = |first: usize| {
        let mut flash = Ram::new();
        let mut store = Store::open(&mut flash).unwrap();
        store.begin(&table);
        let mut feeder = Feeder::new(&built, 1);
        feeder.settle(&mut store, &mut flash).unwrap();
        let n = usize::from(built.image.pieces(1));
        for j in 0..n {
            let k = ((first + j) % CODED) as u8;
            store.offer(1, k, &encode_piece(&built.blocks[1], k).unwrap());
            if j + 1 < n {
                feeder.settle(&mut store, &mut flash).unwrap();
            }
        }
        assert_eq!(store.decoding(), None);
        let mut steps = 0;
        let mut seen = None;
        loop {
            steps += 1;
            match store.poll(&mut flash).unwrap() {
                Poll::Idle => break,
                Poll::Decoded(b) => assert_eq!(b, 1),
                _ => {}
            }
            seen = seen.or(store.decoding());
        }
        assert_eq!(seen, Some(1));
        assert_eq!(store.decoded(), 2);
        steps
    };
    let coded = steps(DATA);
    assert!((130_000..140_000).contains(&coded), "{coded} steps");
    assert!(steps(0) * 12 < coded);
}

#[test]
fn a_new_image_clears_the_old_and_forget_clears_the_head() {
    let old = small();
    let (mut flash, _) = gathered(&old, 14);
    let new = build(5000, 15);
    let mut store = Store::open(&mut flash).unwrap();
    assert_eq!(store.begin(&sought(&new, 0)), Begin::Started);
    let mut feeder = Feeder::new(&new, 16);
    feeder.gather(&new, &mut store, &mut flash).unwrap();
    check(&new, &store, &mut flash);
    store.forget();
    feeder.settle(&mut store, &mut flash).unwrap();
    let store = Store::open(&mut flash).unwrap();
    assert_eq!(store.image(), None);
}

#[test]
fn an_image_is_gathered_through_the_driver() {
    let built = build(2 * DATA * PIECE, 17);
    let mut chip = fake::chip();
    let mut store = Store::open(&mut chip).unwrap();
    store.begin(&sought(&built, 17));
    let mut feeder = Feeder::new(&built, 18);
    feeder.gather(&built, &mut store, &mut chip).unwrap();
    check(&built, &store, &mut chip);
    assert_eq!(chip.fake().ignored, 0);
    assert!(chip.fake().asleep());
}

/// The driver on the fake chip, its supply dipped as it programs, or
/// erases, in [`DFU`] for the `nth` time: back before the store looks,
/// the chip answers its identity, the operation half done.
struct Dipped {
    chip: Chip<fake::Fake>,
    erase: bool,
    nth: usize,
    seen: usize,
}

impl Dipped {
    fn dip_at(&mut self, address: u32, erase: bool) {
        if erase != self.erase || !(DFU.start..DFU.end()).contains(&address) {
            return;
        }
        self.seen += 1;
        if self.seen == self.nth {
            self.chip.fake().cut();
            self.chip.fake().restore();
            // Long past the chip's power-up (ZD25WQ16B datasheet, tVSL).
            self.chip.pause_us(1_000);
        }
    }
}

impl Flash for Dipped {
    type Error = ext_flash::Error;

    fn read(&mut self, address: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        Flash::read(&mut self.chip, address, bytes)
    }

    fn start_program(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error> {
        Flash::start_program(&mut self.chip, address, data)?;
        self.dip_at(address, false);
        Ok(())
    }

    fn start_erase(&mut self, address: u32) -> Result<(), Self::Error> {
        Flash::start_erase(&mut self.chip, address)?;
        self.dip_at(address, true);
        Ok(())
    }

    fn done(&mut self) -> Result<bool, Self::Error> {
        Flash::done(&mut self.chip)
    }

    fn finish(&mut self) -> Result<(), Self::Error> {
        Flash::finish(&mut self.chip)
    }

    fn not_written(&self) -> Self::Error {
        Flash::not_written(&self.chip)
    }
}

/// A program the chip lost, and an erase it cut short over an image
/// staged before, in the staged slot, the chip answering its identity
/// after each: the step fails as the flash's, the store programs or
/// erases again, and the image is gathered whole, so that its staging
/// finds it whole and no verdict falls on it.
#[test]
fn a_write_the_chip_lost_in_the_staged_slot_is_done_again() {
    let built = build(2 * DATA * PIECE, 17);
    for (erase, nth) in [(false, 1), (false, 40), (true, 1), (true, 3)] {
        let what = std::format!("erase {erase}, number {nth}");
        let mut chip = fake::chip();
        let dfu = DFU.start as usize;
        chip.fake().mem[dfu..dfu + 4 * SECTOR as usize].fill(0);
        let mut flash = Dipped {
            chip,
            erase,
            nth,
            seen: 0,
        };
        let mut store = Store::open(&mut flash).unwrap();
        store.begin(&sought(&built, 17));
        let mut feeder = Feeder::new(&built, 18);
        let mut failed = 0;
        while let Err(e) = feeder.gather(&built, &mut store, &mut flash) {
            assert_eq!(e, ext_flash::Error::NotWritten, "{what}");
            failed += 1;
            assert!(failed < 4, "{what}");
        }
        assert!(flash.seen >= nth, "{what}: no dip");
        check(&built, &store, &mut flash);
        assert_eq!(failed, 1, "{what}");
    }
}

/// A program into the staged slot that cleared a bit it sets, which no
/// program can mend: the store reads it again at each step, failing as
/// the flash's, programs nothing more, and marks no block done.
#[test]
fn a_program_that_cleared_a_bit_it_sets_is_read_again() {
    let built = build(2 * DATA * PIECE, 17);
    let mut flash = Ram::new();
    let mut store = Store::open(&mut flash).unwrap();
    store.begin(&sought(&built, 17));
    let mut feeder = Feeder::new(&built, 18);
    feeder.settle(&mut store, &mut flash).unwrap();
    // Block 1's pieces, polled a step at a time once offered, until a
    // program into the staged slot has ended and waits to be read back.
    let mut k = 0;
    let spoiled = loop {
        let pending = store
            .check
            .filter(|c| (DFU.start..DFU.end()).contains(&c.address) && store.op.is_none());
        if let Some(c) = pending {
            if let Some(i) = c.bytes[..usize::from(c.len)].iter().position(|&b| b != 0) {
                let at = c.address as usize + i;
                flash.mem[at] &= !(1 << c.bytes[i].trailing_zeros());
                break c;
            }
        }
        if store.poll(&mut flash).unwrap() == Poll::Idle {
            store.offer(1, k, &encode_piece(&built.blocks[1], k).unwrap());
            k += 1;
        }
    };
    let (ops, done) = (flash.ops, store.decoded());
    for _ in 0..10 {
        assert_eq!(store.poll(&mut flash), Err(Cut));
        assert!(store
            .check
            .is_some_and(|c| !c.again && c.address == spoiled.address));
    }
    assert_eq!((flash.ops, store.decoded()), (ops, done));
}

#[test]
fn the_store_and_a_table_sought_take_under_5_kib() {
    // On this 64-bit host; the decode's factors take half as many bytes on
    // the chip. The lanes' sets of pieces held are 47 × 32 B of the store,
    // the table it began with 741 B.
    let (store, table) = (size_of::<Store>(), size_of::<Table>());
    std::println!("Store {store} B, Table {table} B");
    assert!(store <= 4250);
    assert!(table <= 760);
}

#[test]
fn a_holder_makes_the_blocks_a_gatherer_takes() {
    let firmware = 3 * DATA * PIECE + 1234;
    let built = signed(firmware, 7, None);
    let header: &[u8; HEADER_LEN] = built.stream[..HEADER_LEN].try_into().unwrap();
    let image = held(firmware as u32, 7, 4).unwrap();
    assert_eq!(image, built.image);
    let mut table = Table::new(header, &proof_keys()).unwrap();
    let mut tabling = Tabling::new();
    for chunk in built.stream[..HEADER_LEN + firmware].chunks(1000) {
        tabling.feed(&mut table, chunk);
    }
    let hash = tabling.finish(&mut table);
    assert_eq!(
        hash.firmware,
        sha(&built.stream[HEADER_LEN..HEADER_LEN + firmware])
    );
    assert_eq!(hash.table, table_hash(&table.bytes, image.blocks));
    // Fed by halves, a part at a time, as the firmware feeds it.
    let mut halves = Table::new(header, &proof_keys()).unwrap();
    let mut tabling = Tabling::new();
    for chunk in built.stream[..HEADER_LEN + firmware].chunks(64) {
        tabling.firmware(chunk);
        tabling.blocks(&mut halves, chunk);
    }
    assert_eq!(tabling.finish(&mut halves), hash);
    assert_eq!(halves.bytes, table.bytes);
    assert_eq!(table.image(), image);
    for (i, piece) in built.blocks[0].iter().enumerate() {
        assert_eq!(table.piece(i), Some(piece));
    }
    assert_eq!(table.piece(built.blocks[0].len()), None);
    for b in 1..image.blocks {
        for i in 0..usize::from(image.pieces(b)) {
            let at = piece_offset(b, i) as usize;
            assert_eq!(
                &built.stream[at..at + PIECE],
                &built.blocks[usize::from(b)][i]
            );
        }
    }
    // One block more than the lanes is not held.
    let largest = ((MAX_BLOCKS - 1) * DATA * PIECE - HEADER_LEN) as u32;
    assert!(held(largest, 7, 1).is_some());
    assert_eq!(held(largest + 1, 7, 1), None);
}

#[test]
fn a_gatherer_sends_the_blocks_it_decoded() {
    let built = small();
    let (mut flash, _) = gathered(&built, 22);
    let mut store = Store::open(&mut flash).unwrap();
    while store.poll(&mut flash).unwrap() != Poll::Idle {}
    let mut out = [0u8; PIECE];
    for (b, block) in built.blocks.iter().enumerate() {
        for (i, piece) in block.iter().enumerate() {
            assert!(store.data_piece(&mut flash, b as u8, i, &mut out).unwrap());
            assert_eq!(&out, piece, "block {b} piece {i}");
        }
        let past = block.len();
        assert!(!store
            .data_piece(&mut flash, b as u8, past, &mut out)
            .unwrap());
    }
}

/// A flash that checks each step's work: every step sees first whether
/// the chip is done, then moves at most one transfer of at most `CHUNK`
/// bytes over the bus.
struct Metered {
    ram: Ram,
    /// Transfers since the last `done`.
    since_done: usize,
    reads: usize,
    programs: usize,
}

impl Metered {
    fn transfer(&mut self, len: usize) {
        assert!(len <= CHUNK, "a transfer of {len} bytes in a step");
        self.since_done += 1;
        assert_eq!(self.since_done, 1, "two transfers in a step");
    }
}

impl Flash for Metered {
    type Error = Cut;

    fn read(&mut self, address: u32, bytes: &mut [u8]) -> Result<(), Cut> {
        self.transfer(bytes.len());
        self.reads += 1;
        self.ram.read(address, bytes)
    }

    fn start_program(&mut self, address: u32, data: &[u8]) -> Result<(), Cut> {
        self.transfer(data.len());
        self.programs += 1;
        self.ram.start_program(address, data)
    }

    fn start_erase(&mut self, address: u32) -> Result<(), Cut> {
        self.transfer(0);
        self.ram.start_erase(address)
    }

    fn done(&mut self) -> Result<bool, Cut> {
        self.since_done = 0;
        self.ram.done()
    }

    fn finish(&mut self) -> Result<(), Cut> {
        self.ram.finish()
    }

    fn not_written(&self) -> Cut {
        self.ram.not_written()
    }
}

#[test]
fn every_step_moves_at_most_a_chunk() {
    // Three blocks, the pieces drawn at random, so that groups lack data
    // pieces and read every piece of their block; then reopened, so that
    // the head and every slot are read again.
    let built = build(2 * DATA * PIECE, 24);
    let mut flash = Metered {
        ram: Ram::new(),
        since_done: 0,
        reads: 0,
        programs: 0,
    };
    let mut store = Store::open(&mut flash).unwrap();
    store.begin(&sought(&built, 25));
    let mut feeder = Feeder::new(&built, 25);
    feeder.gather(&built, &mut store, &mut flash).unwrap();
    assert!(store.whole());
    let read = flash.reads;
    let mut again = Store::open(&mut flash).unwrap();
    assert_eq!(again.begin(&sought(&built, 0)), Begin::Resumed);
    while again.poll(&mut flash).unwrap() != Poll::Idle {}
    assert!(again.whole());
    // Some 4 000 slots were read again, a 256-byte slot in 16 steps.
    assert!(flash.reads - read >= LANES * DATA * 16);
    assert!(flash.programs > 0);
}

#[test]
fn a_step_waits_for_another_users_program() {
    let built = small();
    let (mut flash, _) = gathered(&built, 26);
    let mut store = Store::EMPTY;
    store.reopen();
    // The mailbox programs a page meanwhile: the store reads nothing
    // until it is done (the fake asserts no read while the chip works).
    flash.start_program(0, &[0xff]).unwrap();
    assert_eq!(store.poll(&mut flash).unwrap(), Poll::Busy);
    while !store.opened() {
        store.poll(&mut flash).unwrap();
    }
    assert_eq!(store.image(), Some(built.image));
}

#[test]
fn the_record_keeps_the_image_and_the_head_its_table() {
    let built = small();
    let table = sought(&built, 27);
    let mut flash = Ram::new();
    let mut store = Store::open(&mut flash).unwrap();
    store.begin(&table);
    while store.poll(&mut flash).unwrap() != Poll::Idle {}
    assert!(store.ready());
    let again = Store::open(&mut flash).unwrap();
    assert_eq!(again.image(), Some(built.image));
    assert_eq!(again.table().unwrap().bytes(), table.bytes());
    assert_eq!(again.lacks(), Some(1));
}

/// A record whose check holds but whose image has too few blocks, as a
/// corrupt write can leave, is no image, and nothing underflows.
#[test]
fn a_record_of_too_few_blocks_is_no_image() {
    for blocks in [0, 1] {
        let image = Image {
            blocks,
            last: 1,
            version: 1,
            key: 0,
        };
        assert_eq!(from_record(&record(&image)), None);
    }
}

/// A proof that comes while the store still reads what a reset left
/// begins nothing, so that the gather it kept is resumed, not cleared.
#[test]
fn a_proof_before_the_store_is_opened_waits() {
    let built = small();
    let (mut flash, _) = gathered(&built, 28);
    let mut store = Store::EMPTY;
    store.reopen();
    let table = sought(&built, 0);
    assert_eq!(store.begin(&table), Begin::Opening);
    while !store.opened() {
        assert_eq!(store.begin(&table), Begin::Opening);
        store.poll(&mut flash).unwrap();
    }
    assert_eq!(store.begin(&table), Begin::Resumed);
    while store.poll(&mut flash).unwrap() != Poll::Idle {}
    assert!(store.whole());
}

/// A gather resumed after a reset holds every block it decoded, those
/// past a block it lacks too, and says so: a piece of one of those is
/// refused as decoded, and the table proved again resumes it.
#[test]
fn a_resumed_gather_holds_the_blocks_past_its_gap() {
    let built = build(5 * DATA * PIECE, 31);
    assert_eq!(built.image.blocks, 7);
    let table = sought(&built, 0);
    let mut flash = Ram::new();
    let mut store = Store::open(&mut flash).unwrap();
    assert_eq!(store.begin(&table), Begin::Started);
    let mut feeder = Feeder::new(&built, 31);
    feeder.settle(&mut store, &mut flash).unwrap();
    for b in [1u8, 2, 4, 5] {
        for k in 0..built.image.pieces(b) {
            let piece = encode_piece(&built.blocks[usize::from(b)], k).unwrap();
            assert_eq!(store.offer(b, k, &piece), Offer::Kept);
            feeder.settle(&mut store, &mut flash).unwrap();
        }
    }
    assert_eq!(store.held(), 0b11_0111);
    let mut store = Store::open(&mut flash).unwrap();
    while store.poll(&mut flash).unwrap() != Poll::Idle {}
    assert_eq!(store.held(), 0b11_0111);
    assert_eq!(store.lacks(), Some(3));
    let four = encode_piece(&built.blocks[4], 0).unwrap();
    assert_eq!(store.offer(4, 0, &four), Offer::Decoded);
    assert_eq!(store.begin(&table), Begin::Resumed);
    assert_eq!(store.held(), 0b11_0111);
}

/// A table of the same version under another key, or of another shape,
/// is another image: the store kept for the first starts again.
#[test]
fn another_image_of_one_version_starts_again() {
    let built = small();
    let (mut flash, _) = gathered(&built, 32);
    for other in [
        Image {
            key: 2,
            ..built.image
        },
        Image {
            last: built.image.last - 1,
            ..built.image
        },
    ] {
        let mut store = Store::open(&mut flash).unwrap();
        assert_eq!(store.image(), Some(built.image));
        let mut t = sought(&built, 0);
        t.image = other;
        assert_eq!(store.begin(&t), Begin::Started);
        while store.poll(&mut flash).unwrap() != Poll::Idle {}
        // Back to the first, for the next.
        let mut store = Store::open(&mut flash).unwrap();
        assert_eq!(store.begin(&sought(&built, 0)), Begin::Started);
        while store.poll(&mut flash).unwrap() != Poll::Idle {}
    }
}

/// A holder makes every coded piece of a one-piece table, of full blocks
/// and of a short last block, as the gatherer's blocks are, and any of
/// them gives the block back.
#[test]
fn a_holder_serves_every_piece_of_every_block() {
    // Pieces 64 + 64 + 53 behind the table, the last padded.
    let firmware = 181 * PIECE - HEADER_LEN - 100;
    let built = signed(firmware, 7, None);
    let header: &[u8; HEADER_LEN] = built.stream[..HEADER_LEN].try_into().unwrap();
    let image = held(firmware as u32, 7, 4).unwrap();
    assert_eq!(image, built.image);
    assert_eq!(
        (0..image.blocks)
            .map(|b| usize::from(image.pieces(b)))
            .collect::<Vec<_>>(),
        [1, 64, 64, 53]
    );
    let mut table = Table::new(header, &proof_keys()).unwrap();
    assert_eq!(&table.header(), header);
    let mut tabling = Tabling::new();
    tabling.feed(&mut table, &built.stream[..HEADER_LEN + firmware]);
    tabling.finish(&mut table);
    let body = &built.stream[HEADER_LEN..HEADER_LEN + firmware];
    let data = |b: u8, i: usize| -> [u8; PIECE] {
        match b {
            0 => *table.piece(i).unwrap(),
            _ => {
                let mut out = [0u8; PIECE];
                held_piece(header, firmware as u32, b, i, &mut out, |at, bytes| {
                    let at = at as usize;
                    bytes.copy_from_slice(&body[at..at + bytes.len()]);
                    Ok::<(), ()>(())
                })
                .unwrap();
                out
            }
        }
    };
    for b in 0..image.blocks {
        let n = usize::from(image.pieces(b));
        let block = &built.blocks[usize::from(b)];
        let mut coded = Vec::new();
        for k in 0..CODED as u8 {
            let mut e = crate::code::Encoder::new(n, k).unwrap();
            for i in 0..n {
                if e.wants(i) {
                    e.add(i, &data(b, i));
                }
            }
            let piece = e.finish();
            assert_eq!(
                piece,
                encode_piece(block, k).unwrap(),
                "block {b} piece {k}"
            );
            coded.push(piece);
        }
        // The last n pieces, none of them data, give the block back.
        let indices: Vec<u8> = (CODED - n..CODED).map(|k| k as u8).collect();
        let mut out = vec![[0u8; PIECE]; n];
        crate::code::decode(&indices, &coded[CODED - n..], &mut out).unwrap();
        assert_eq!(&out, block, "block {b}");
    }
}

/// The table hash as `bark-fw/scripts/uf2.py`'s `table_hash` makes it, of
/// firmware of bytes `i % 251`: a short last block, two whole blocks, a
/// byte; `bark-fw/scripts/test_image.py` holds the script to the same.
#[test]
fn the_table_hash_is_the_scripts() {
    let hex = |s: &str| -> [u8; HASH_LEN] {
        core::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
    };
    for (n, want) in [
        (
            40_000,
            "60157232e6c3bf5dec13d14b5770636e0047f1d46b93521762a5db6a55817bb3",
        ),
        (
            2 * DATA * PIECE - HEADER_LEN,
            "838fcb1a622ac4ac1e1f104a28fbf8e7626d45465169447342cc09d85948b312",
        ),
        (
            1,
            "42c4462d671587364a6d739226b8c42ff1b1aa9f53399a8b25f723bb7b420efa",
        ),
    ] {
        let firmware: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
        let mut entries = Entries::new();
        entries.feed(&[0xee; HEADER_LEN], |_, _| ());
        entries.feed(&firmware, |_, _| ());
        assert_eq!(entries.finish(n as u32, |_, _| ()), hex(want), "{n} bytes");
    }
}
