use std::format;
use std::string::String;
use std::vec::Vec;

use crypto_box::aead::{AeadInPlace, KeyInit};
use crypto_box::{PublicKey, SecretKey};

use crate::card::{self, Card};
use crate::command::Summary;
use crate::keys::{self, Keys};
use crate::plain::{self, Header, Part, Record, Writer};
use crate::seal::{self, Fetch, Form};
use crate::text::{self, Encoding};
use crate::vectors::{self, fixture, hex};
use crate::{Error, MAX_APP_PAYLOAD, MAX_PAYLOAD};

#[test]
fn vectors_file_is_current() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/vectors.json");
    let made = vectors::json();
    if std::env::var_os("BARK_WRITE_VECTORS").is_some() {
        std::fs::write(path, &made).unwrap();
    }
    let kept = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        kept == made,
        "vectors.json is not what this code makes; BARK_WRITE_VECTORS=1 rewrites it"
    );
}

#[test]
fn the_sizes_are_the_notes() {
    assert_eq!(MAX_APP_PAYLOAD, 219);
    assert_eq!(seal::BOX_OVERHEAD, 18);
    assert_eq!(seal::INTRO_OVERHEAD, 50);
    assert_eq!(seal::REPLY_OVERHEAD, 5);
    assert_eq!(seal::SUMMARY_LEN, 22);
    assert_eq!(Fetch::PLAIN_LEN, 26);
    assert_eq!(Fetch::LEN, 44);
    assert_eq!(Fetch::MAX_LEN, 44 + 66);
    assert_eq!(crate::command::LIST_LEN, 201);
    assert_eq!(card::FIXED_LEN, 38);
    assert_eq!(card::MAX_LEN, 100);
    assert_eq!(card::MAX_TEXT_LEN, 5 + 160);
    // The longest text: 219 less the box, the header and the record's type.
    assert_eq!(seal::MAX_BOX_PLAIN - plain::HEADER_LEN - 1, 195);
    // A part's: one byte more, its number and the count; 16 parts.
    assert_eq!(seal::MAX_BOX_PLAIN - plain::HEADER_LEN - 2, 194);
    assert_eq!(16 * (seal::MAX_BOX_PLAIN - plain::HEADER_LEN - 2), 3_104);
}

/// A card's or a summary's newest version of 15 says the number follows
/// elsewhere, and each is dropped; 14 is a version yet to come, and read.
#[test]
fn a_newest_version_of_15_is_dropped() {
    let f = fixture();
    for (reads, ok) in [(14, true), (15, false)] {
        let c = Card {
            reads,
            identity: f.bob.identity,
            home: None,
            now: None,
            time: 0,
            name: "Bob",
        };
        let mut b = [0u8; card::MAX_LEN];
        let n = c.encode(&mut b).unwrap();
        assert_eq!(Card::decode(&b[..n]).is_ok(), ok, "card {reads}");
        let s = Summary {
            newest: reads,
            items: 0,
            remaining: 0,
            owner: false,
            outcome: None,
        };
        let mut b = [0u8; crate::command::SUMMARY_PLAIN_LEN + crate::command::Outcome::MAX_LEN];
        let n = s.encode(&mut b);
        assert_eq!(Summary::decode(&b[..n]).is_ok(), ok, "summary {reads}");
    }
}

#[test]
fn the_word_list_is_sorted_and_whole() {
    let w: Vec<&str> = keys::words().collect();
    assert_eq!(w.len(), 2048);
    assert!(w.windows(2).all(|p| p[0] < p[1]));
}

#[test]
fn a_phrase_gives_back_its_seed() {
    for seed in [
        [0u8; 16],
        [0xff; 16],
        fixture().alice_seed,
        fixture().bob_seed,
    ] {
        let p = keys::phrase(&seed);
        assert_eq!(keys::seed_of(p), Ok(seed));
        let upper: Vec<String> = p.iter().map(|w| w.to_uppercase()).collect();
        assert_eq!(keys::seed_of(upper.iter().map(|s| s.as_str())), Ok(seed));
    }
}

#[test]
fn a_phrase_with_a_wrong_word_is_refused() {
    let seed = fixture().alice_seed;
    let mut p = keys::phrase(&seed);
    // The last word holds the checksum: another one breaks it, but for
    // the one in 16 with the same top 7 bits.
    p[11] = if p[11] == "zoo" { "abandon" } else { "zoo" };
    assert_eq!(keys::seed_of(p), Err(Error::Malformed));
    assert_eq!(
        keys::seed_of(p[..11].iter().copied()),
        Err(Error::Malformed)
    );
    assert_eq!(
        keys::seed_of(["notaword"; 12].iter().copied()),
        Err(Error::Malformed)
    );
}

#[test]
fn keys_differ_by_seed() {
    let f = fixture();
    assert_ne!(f.alice.identity, f.bob.identity);
    assert_ne!(f.alice.mailbox, f.bob.mailbox);
    assert_ne!(f.alice.mailbox, f.alice.secret);
}

fn boxed_text(from: &Keys, to: &Keys, s: &str) -> Vec<u8> {
    let mut b = [0u8; MAX_PAYLOAD];
    let mut t = [0u8; MAX_PAYLOAD];
    let (encoding, n) = text::encode(s, &mut t).unwrap();
    let mut w = Writer::new(
        &mut b,
        &Header {
            greater: plain::greater(&from.identity, &to.identity),
            sent: 7,
            attempt: 0,
            address: None,
        },
    )
    .unwrap();
    w.push(&Record::Text {
        encoding,
        part: None,
        bytes: &t[..n],
    })
    .unwrap();
    let len = w.finish();
    let pair = seal::pair(&PublicKey::from(to.identity.0), &from.secret_key()).unwrap();
    let mut out = [0u8; MAX_PAYLOAD];
    let m = seal::seal_box(&pair, 7, &b[..len], &mut out).unwrap();
    out[..m].to_vec()
}

#[test]
fn a_box_opens_for_its_pair_only() {
    let f = fixture();
    let carol = Keys::from_seed(&[3; 16]);
    let payload = boxed_text(&f.alice, &f.bob, "hi");
    let mut out = [0u8; MAX_PAYLOAD];
    let bob_from_alice =
        seal::pair(&PublicKey::from(f.alice.identity.0), &f.bob.secret_key()).unwrap();
    let n = seal::open_box(&bob_from_alice, &payload, &mut out).unwrap();
    let (h, mut r) = plain::read(&out[..n]).unwrap();
    assert_eq!(
        h.greater,
        plain::greater(&f.alice.identity, &f.bob.identity)
    );
    assert_eq!(
        r.next(),
        Some(Ok(Record::Text {
            encoding: Encoding::Windows1251,
            part: None,
            bytes: b"hi"
        }))
    );
    let bob_from_carol =
        seal::pair(&PublicKey::from(carol.identity.0), &f.bob.secret_key()).unwrap();
    assert_eq!(
        seal::open_box(&bob_from_carol, &payload, &mut out),
        Err(Error::Open)
    );
}

#[test]
fn a_header_names_where_its_sender_writes_from_not_their_cards_home() {
    let f = fixture();
    let mut b = [0u8; MAX_PAYLOAD];
    let h = Header {
        greater: false,
        sent: 9,
        attempt: 0,
        address: Some(f.away),
    };
    let w = Writer::new(&mut b, &h).unwrap();
    let n = w.finish();
    assert_eq!(n, plain::HEADER_LEN + 13);
    assert_eq!(b[0], 1);
    assert_eq!(&b[5..n], &f.away.encode());
    assert_eq!(plain::read(&b[..n]).unwrap().0, h);
    // The vectors' text is written from away from the home on the card.
    let v = vectors::json();
    assert!(v.contains(&format!("\"address\": \"{}\"", hex(&f.away.encode()))));
}

// "bits 2 to 4: the attempt, `(flags >> 2) & 7`, 0 to 7, 0 when first
// sent; the others zero" (spec "The payload", Plaintext).
#[test]
fn the_attempt_is_bits_2_to_4_of_the_flags() {
    let mut b = [0u8; MAX_PAYLOAD];
    for attempt in 0..=plain::MAX_ATTEMPT {
        let h = Header {
            greater: true,
            sent: 9,
            attempt,
            address: None,
        };
        let n = Writer::new(&mut b, &h).unwrap().finish();
        assert_eq!(b[0], 2 | attempt << 2);
        assert_eq!(plain::read(&b[..n]).unwrap().0, h);
    }
    // With the address too: bit 0 beside the attempt, the address after
    // `sent`, as the vector sent again with one.
    let f = fixture();
    let h = Header {
        greater: plain::greater(&f.bob.identity, &f.alice.identity),
        sent: 1_000_060,
        attempt: 3,
        address: Some(f.away),
    };
    let n = Writer::new(&mut b, &h).unwrap().finish();
    assert_eq!(b[0], 1 | u8::from(h.greater) << 1 | 3 << 2);
    assert!(b[0] == 0x0d || b[0] == 0x0f);
    assert_eq!(&b[5..n], &f.away.encode());
    assert_eq!(plain::read(&b[..n]).unwrap().0, h);
    let v = vectors::json();
    let at = v.find("\"box_attempt_address\"").unwrap();
    assert!(v[at..].contains(&format!("\"plaintext\": \"{}", hex(&b[..n]))));
    let h = Header {
        greater: false,
        sent: 9,
        attempt: plain::MAX_ATTEMPT + 1,
        address: None,
    };
    assert_eq!(Writer::new(&mut b, &h).err(), Some(Error::Malformed));
    // Bits 5 to 7 stay zero: a reader drops a header with any set.
    for bit in 5..8 {
        let mut p = [0u8; plain::HEADER_LEN];
        p[0] = 1 << bit;
        assert_eq!(plain::read(&p).err(), Some(Error::Malformed));
    }
}

#[test]
fn a_changed_byte_does_not_open() {
    let f = fixture();
    let pair = seal::pair(&PublicKey::from(f.alice.identity.0), &f.bob.secret_key()).unwrap();
    let payload = boxed_text(&f.alice, &f.bob, "hi");
    // The recipient tag is not sealed: changed, it only sends the payload
    // to a phone that cannot open it.
    for i in (1..payload.len()).filter(|&i| i != seal::RECIPIENT_AT) {
        let mut p = payload.clone();
        p[i] ^= 1;
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(
            seal::open_box(&pair, &p, &mut out),
            Err(Error::Open),
            "byte {i}"
        );
    }
}

#[test]
fn the_direction_bit_tells_a_reflected_message() {
    let f = fixture();
    // Alice's message to Bob, sent back to Alice, opens under the same
    // pair key; its bit says its sender was Alice.
    let payload = boxed_text(&f.alice, &f.bob, "hi");
    let alice_from_bob =
        seal::pair(&PublicKey::from(f.bob.identity.0), &f.alice.secret_key()).unwrap();
    let mut out = [0u8; MAX_PAYLOAD];
    let n = seal::open_box(&alice_from_bob, &payload, &mut out).unwrap();
    let (h, _) = plain::read(&out[..n]).unwrap();
    assert_ne!(
        h.greater,
        plain::greater(&f.bob.identity, &f.alice.identity)
    );
}

#[test]
fn our_sealed_box_is_the_librarys() {
    let f = fixture();
    let bob = f.bob.secret_key();
    let mut out = [0u8; MAX_PAYLOAD];
    let n = seal::seal_intro(
        &bob.public_key(),
        7,
        &SecretKey::from([5; 32]),
        b"abc",
        &mut out,
    )
    .unwrap();
    assert_eq!(bob.unseal(&out[seal::HEAD_LEN..n]).unwrap(), b"abc");
    let theirs = bob
        .public_key()
        .seal(&mut crypto_box::aead::OsRng, b"xyz")
        .unwrap();
    let mut p = Vec::from([Form::Introduction.format(), 7]);
    p.extend_from_slice(&theirs);
    let n = seal::open_intro(&bob, &p, &mut out).unwrap();
    assert_eq!(&out[..n], b"xyz");
}

#[test]
fn too_long_is_refused() {
    let f = fixture();
    let pair = seal::pair(&PublicKey::from(f.bob.identity.0), &f.alice.secret_key()).unwrap();
    let mut out = [0u8; MAX_PAYLOAD];
    let plain = [0u8; seal::MAX_BOX_PLAIN + 1];
    assert_eq!(
        seal::seal_box(&pair, 7, &plain, &mut out),
        Err(Error::TooLong)
    );
    let n = seal::seal_box(&pair, 7, &plain[1..], &mut out).unwrap();
    assert_eq!(n, MAX_APP_PAYLOAD);
    // The longest box goes on as a reply of the longest payload.
    let item = out;
    let mut reply = [0u8; MAX_PAYLOAD];
    let r = seal::seal_item(&f.alice.mailbox, 7, 1, 1, &item[..n], &mut reply);
    assert_eq!(r, Ok(MAX_PAYLOAD));
    let mut long = [0u8; MAX_APP_PAYLOAD + 1];
    long[0] = Form::Boxed.format();
    assert_eq!(
        seal::seal_item(&f.alice.mailbox, 7, 1, 1, &long, &mut reply),
        Err(Error::TooLong)
    );
}

#[test]
fn a_fetch_opens_under_its_key_only() {
    let f = fixture();
    let fetch = Fetch {
        sent: 3,
        address: f.away,
        recipient: 9,
        came: seal::Came {
            round: 2,
            places: 0x8000_0005,
        },
        command: None,
    };
    assert!(fetch.came.has(1) && fetch.came.has(3) && fetch.came.has(32));
    assert!(!fetch.came.has(2) && !fetch.came.has(0) && !fetch.came.has(33));
    let p = fetch.seal(&f.alice.mailbox, f.home.node, 7);
    assert_eq!(p.len(), Fetch::LEN);
    assert_eq!(seal::recipient_of(&p), Some(7));
    assert_eq!(Fetch::open(&f.alice.mailbox, f.home.node, &p), Ok(fetch));
    assert_eq!(
        Fetch::open(&f.bob.mailbox, f.home.node, &p),
        Err(Error::Open)
    );
    // Another node under the same key, an earlier home, cannot take it.
    assert_eq!(
        Fetch::open(&f.alice.mailbox, f.away.node, &p),
        Err(Error::Open)
    );
    // A bit changed anywhere but the recipient tag, `siv` too, is refused.
    for i in (1..p.len()).filter(|&i| i != seal::RECIPIENT_AT) {
        let mut q = p;
        q[i] ^= 0x80;
        assert_eq!(
            Fetch::open(&f.alice.mailbox, f.home.node, &q),
            Err(Error::Open),
            "{i}"
        );
    }
}

/// Our `crypto_box_beforenm` is the one the crypto_box crate, checked
/// against libsodium, keeps inside: its box and a secretbox under our key
/// make the same bytes.
#[test]
fn our_shared_key_is_crypto_box_s() {
    let f = fixture();
    let (theirs, mine) = (PublicKey::from(f.bob.identity.0), f.alice.secret_key());
    let key = seal::beforenm(&theirs, &mine).unwrap();
    let nonce = [7u8; seal::NONCE_LEN];
    let mut a = *b"the same bytes";
    let mut b = a;
    let ta = crypto_box::SalsaBox::new(&theirs, &mine)
        .encrypt_in_place_detached((&nonce).into(), &[], &mut a)
        .unwrap();
    let tb = crypto_secretbox::XSalsa20Poly1305::new((&key).into())
        .encrypt_in_place_detached((&nonce).into(), &[], &mut b)
        .unwrap();
    assert_eq!((a, ta), (b, tb));
}

/// Both people of a pair derive the same two keys, and they differ from
/// each other and from the shared key.
#[test]
fn both_sides_of_a_pair_have_the_same_keys() {
    let f = fixture();
    let ab = seal::pair(&PublicKey::from(f.bob.identity.0), &f.alice.secret_key()).unwrap();
    let ba = seal::pair(&PublicKey::from(f.alice.identity.0), &f.bob.secret_key()).unwrap();
    assert_eq!((ab.mac, ab.enc), (ba.mac, ba.enc));
    let shared = seal::beforenm(&PublicKey::from(f.bob.identity.0), &f.alice.secret_key()).unwrap();
    assert!(ab.mac != ab.enc && ab.mac != shared && ab.enc != shared);
}

/// A public key of small order gives no shared key, as libsodium's
/// `crypto_box_beforenm` refuses it.
#[test]
fn a_public_key_of_small_order_has_no_pair() {
    let me = fixture().alice.secret_key();
    for small in [[0u8; 32], {
        let mut one = [0u8; 32];
        one[0] = 1;
        one
    }] {
        assert!(seal::pair(&PublicKey::from(small), &me).is_err());
    }
}

/// One plaintext makes one payload: no randomness enters. The direction
/// bit makes a message and its reflection two plaintexts.
#[test]
fn a_box_is_its_plaintext_s_alone() {
    let f = fixture();
    assert_eq!(
        boxed_text(&f.alice, &f.bob, "hi"),
        boxed_text(&f.alice, &f.bob, "hi")
    );
    let ab = boxed_text(&f.alice, &f.bob, "hi");
    let ba = boxed_text(&f.bob, &f.alice, "hi");
    assert_ne!(
        ab[seal::HEAD_LEN..seal::BOX_OVERHEAD],
        ba[seal::HEAD_LEN..seal::BOX_OVERHEAD]
    );
}

/// A box that does not check leaves nothing of its plaintext behind.
#[test]
fn a_forged_siv_opens_nothing() {
    let f = fixture();
    let pair = seal::pair(&PublicKey::from(f.alice.identity.0), &f.bob.secret_key()).unwrap();
    let mut p = boxed_text(&f.alice, &f.bob, "hi");
    p[seal::HEAD_LEN] ^= 1;
    let mut out = [0xaau8; MAX_PAYLOAD];
    assert_eq!(seal::open_box(&pair, &p, &mut out), Err(Error::Open));
    let len = p.len() - seal::BOX_OVERHEAD;
    assert!(out[..len].iter().all(|&b| b == 0));
}

/// A summary of the counts alone, as a fetch without a command gets
/// from a person who is not the owner.
fn counts(items: u8, remaining: u16) -> Summary {
    Summary {
        newest: crate::VERSION,
        items,
        remaining,
        owner: false,
        outcome: None,
    }
}

/// That summary, sealed.
fn summary_of(key: &[u8; 32], to: u8, round: u32, items: u8, remaining: u16) -> Vec<u8> {
    let mut out = [0u8; MAX_PAYLOAD];
    let n = seal::seal_summary(key, to, round, &counts(items, remaining), &mut out);
    out[..n].to_vec()
}

#[test]
fn a_summary_opens_in_its_round_only_and_tells_what_comes_and_what_remains() {
    let k = fixture().alice.mailbox;
    let p = summary_of(&k, 7, 10, seal::MAX_REPLIES, 1000);
    assert_eq!(
        (p[0], seal::recipient_of(&p)),
        (Form::Summary.format(), Some(7))
    );
    assert_eq!(
        seal::open_summary(&k, 10, &p),
        Ok(counts(seal::MAX_REPLIES, 1000))
    );
    assert_eq!(seal::open_summary(&k, 11, &p), Err(Error::Open));
    assert_eq!(
        seal::open_summary(&fixture().bob.mailbox, 10, &p),
        Err(Error::Open)
    );
    // Under its own key, derived: the mailbox key itself encrypts nothing.
    let r = seal::reply_key(&k);
    let fetch = seal::SivKeys::of(&k);
    assert!(r != k && r != fetch.mac && r != fetch.enc);
    assert_eq!(
        seal::open_summary(&r, 10, &summary_of(&r, 7, 10, 1, 0)),
        Ok(counts(1, 0))
    );
    assert_ne!(summary_of(&r, 7, 10, 1, 0), summary_of(&k, 7, 10, 1, 0));
    let mut q = p.clone();
    q[seal::SUMMARY_LEN - 1] ^= 1;
    assert_eq!(seal::open_summary(&k, 10, &q), Err(Error::Open));
    assert_eq!(
        seal::open_summary(&k, 10, &p[..seal::SUMMARY_LEN - 1]),
        Err(Error::Malformed)
    );
}

/// A reply gives back the item the mailbox kept, its form from the
/// reply's, its tag the reply's, once its check holds; at another round
/// or place, or under another key, the check does not hold, and a reply
/// of an older round, a straggler, is known as not this round's.
#[test]
fn a_reply_gives_back_its_item_which_proves_itself() {
    let f = fixture();
    let k = f.alice.mailbox;
    let item = boxed_text(&f.bob, &f.alice, "kept");
    let alice = seal::pair(&PublicKey::from(f.bob.identity.0), &f.alice.secret_key()).unwrap();
    let mut out = [0u8; MAX_PAYLOAD];
    let n = seal::seal_item(&k, 9, 10, seal::MAX_REPLIES, &item, &mut out).unwrap();
    assert_eq!(n, item.len() + seal::REPLY_OVERHEAD);
    let reply = out[..n].to_vec();
    assert_eq!(
        (Form::of(&reply), seal::recipient_of(&reply)),
        (Ok(Form::BoxedItem), Some(9))
    );
    let mut got = [0u8; MAX_PAYLOAD];
    let m = seal::open_item(&k, 10, &reply, &mut got).unwrap();
    assert_eq!(got[0], item[0]);
    assert_eq!(got[seal::RECIPIENT_AT], 9);
    assert_eq!(got[seal::HEAD_LEN..m], item[seal::HEAD_LEN..]);
    let mut plain = [0u8; MAX_PAYLOAD];
    assert!(seal::open_box(&alice, &got[..m], &mut plain).is_ok());
    assert_eq!(seal::place_of(&reply), Some(seal::MAX_REPLIES));
    let changed = |at: usize| {
        let mut r = reply.clone();
        r[at] ^= 1;
        r
    };
    // A straggler of round 9, the place changed, the check changed, the
    // item changed, another key: the check holds for none, and nothing of
    // the item is given.
    let straggler = {
        let n = seal::seal_item(&k, 9, 9, seal::MAX_REPLIES, &item, &mut out).unwrap();
        out[..n].to_vec()
    };
    for (key, round, r) in [
        (k, 10, &straggler),
        (k, 11, &reply),
        (f.bob.mailbox, 10, &reply),
        (k, 10, &{
            let mut r = reply.clone();
            r[seal::HEAD_LEN] = 1;
            r
        }),
        (k, 10, &changed(seal::HEAD_LEN + seal::PLACE_LEN)),
        (k, 10, &changed(reply.len() - 1)),
    ] {
        let mut got = [0xaau8; MAX_PAYLOAD];
        assert_eq!(seal::open_item(&key, round, r, &mut got), Err(Error::Open));
        assert!(got[seal::HEAD_LEN..r.len() - seal::REPLY_OVERHEAD]
            .iter()
            .all(|&b| b == 0));
    }
    assert!(seal::open_item(&k, 9, &straggler, &mut got).is_ok());
    // Place 0 is the summary's, and no place passes the batch.
    for place in [0, seal::MAX_REPLIES + 1] {
        assert_eq!(
            seal::seal_item(&k, 9, 10, place, &item, &mut out),
            Err(Error::Malformed)
        );
        let mut r = reply.clone();
        r[seal::HEAD_LEN] = place;
        assert_eq!(seal::open_item(&k, 10, &r, &mut got), Err(Error::Malformed));
    }
    // An introduction goes as its own form; nothing else goes at all.
    let mut intro = [0u8; MAX_PAYLOAD];
    let i = seal::seal_intro(
        &PublicKey::from(f.alice.identity.0),
        7,
        &SecretKey::from([5; 32]),
        b"abc",
        &mut intro,
    )
    .unwrap();
    let n = seal::seal_item(&k, 9, 10, 2, &intro[..i], &mut out).unwrap();
    assert_eq!(Form::of(&out[..n]), Ok(Form::IntroductionItem));
    let m = seal::open_item(&k, 10, &out[..n], &mut got).unwrap();
    assert!(seal::open_intro(&f.alice.secret_key(), &got[..m], &mut plain).is_ok());
    let summary = summary_of(&k, 9, 10, 1, 0);
    let fetch = Fetch {
        sent: 1,
        address: f.away,
        recipient: 9,
        came: seal::Came::NONE,
        command: None,
    }
    .seal(&k, f.home.node, 7);
    let cut = [Form::Boxed.format()];
    for not in [&summary[..], &fetch[..], b"item", &cut] {
        assert!(!seal::forwardable(not));
        assert_eq!(
            seal::seal_item(&k, 9, 10, 1, not, &mut out),
            Err(Error::Malformed)
        );
    }
}

/// A payload delivered and the same item a reply carries are known by
/// the same bytes, whatever their recipient tags; another payload by
/// others.
#[test]
fn a_payload_is_known_by_the_same_hash_on_both_routes() {
    let f = fixture();
    let k = f.alice.mailbox;
    let item = boxed_text(&f.bob, &f.alice, "kept");
    let mut out = [0u8; MAX_PAYLOAD];
    let n = seal::seal_item(&k, 9, 10, 3, &item, &mut out).unwrap();
    let mut got = [0u8; MAX_PAYLOAD];
    let m = seal::open_item(&k, 10, &out[..n], &mut got).unwrap();
    assert_ne!(got[seal::RECIPIENT_AT], item[seal::RECIPIENT_AT]);
    assert_eq!(seal::taken_hash(&got[..m]), seal::taken_hash(&item));
    let other = boxed_text(&f.bob, &f.alice, "kepT");
    assert_ne!(seal::taken_hash(&other), seal::taken_hash(&item));
    // `crypto_generichash` at its default 32 bytes, its first 8.
    use blake2::Digest;
    let full = blake2::Blake2b::<blake2::digest::consts::U32>::digest(&item[seal::HEAD_LEN..]);
    assert_eq!(seal::taken_hash(&item), full[..seal::TAKEN_LEN]);
}

/// An introduction from or to a key of small order is refused, as
/// libsodium refuses it: its shared key is the zero point's, known to all.
#[test]
fn an_introduction_with_a_small_order_key_is_refused() {
    use blake2::Digest;
    let f = fixture();
    let me = f.bob.secret_key();
    let small = PublicKey::from([0u8; 32]);
    let mut out = [0u8; MAX_PAYLOAD];
    assert_eq!(
        seal::seal_intro(&small, 7, &me, b"hi", &mut out),
        Err(Error::Malformed)
    );
    // Sealed as an ephemeral key of small order would: any secret with it
    // makes the zero point.
    let mut h = blake2::Blake2b::<blake2::digest::consts::U24>::new();
    h.update(small.as_bytes());
    h.update(me.public_key().as_bytes());
    let nonce: [u8; 24] = h.finalize().into();
    let mut sealed = std::vec![Form::Introduction.format(), 7];
    sealed.extend_from_slice(small.as_bytes());
    let mut body = *b"hi";
    let tag = crypto_box::SalsaBox::new(&small, &f.alice.secret_key())
        .encrypt_in_place_detached((&nonce).into(), &[], &mut body)
        .unwrap();
    sealed.extend_from_slice(&tag);
    sealed.extend_from_slice(&body);
    assert_eq!(
        seal::open_intro(&me, &sealed, &mut out),
        Err(Error::Malformed)
    );
}

#[test]
fn a_card_reads_back_as_bytes_and_as_text() {
    let f = fixture();
    let c = Card {
        reads: crate::VERSION,
        identity: f.alice.identity,
        home: Some(f.home),
        now: None,
        time: 42,
        name: "Ім'я",
    };
    let mut b = [0u8; card::MAX_LEN];
    let n = c.encode(&mut b).unwrap();
    assert_eq!(n, 51 + 7);
    // The flags' high four bits: the newest payload version Alice reads.
    assert_eq!(&b[..2], &[3, 0x31]);
    assert_eq!(Card::decode(&b[..n]), Ok(c));
    let later = Card { reads: 14, ..c };
    let m = later.encode(&mut b).unwrap();
    assert_eq!(
        (b[1], Card::decode(&b[..m]).map(|c| c.reads)),
        (0xe1, Ok(14))
    );
    assert_eq!(
        Card { reads: 16, ..c }.encode(&mut b),
        Err(Error::Malformed)
    );
    c.encode(&mut b).unwrap();
    let away = card::Linked {
        address: f.away,
        at: 0x0102_0304,
    };
    let both = Card {
        now: Some(away),
        ..c
    };
    let n = both.encode(&mut b).unwrap();
    assert_eq!(n, 68 + 7);
    assert_eq!(b[1], 0x33);
    assert_eq!(&b[51..64], &f.away.encode());
    assert_eq!(&b[64..68], &[1, 2, 3, 4]);
    assert_eq!(Card::decode(&b[..n]), Ok(both));
    let temporary = Card {
        home: None,
        now: Some(away),
        ..c
    };
    let n = temporary.encode(&mut b).unwrap();
    assert_eq!(n, 55 + 7);
    // A node flag without room for the time.
    assert_eq!(
        Card::decode(&b[..card::FIXED_LEN + 15]),
        Err(Error::Malformed)
    );
    assert_eq!(b[1], 0x32);
    assert_eq!(Card::decode(&b[..n]), Ok(temporary));
    let homeless = Card { home: None, ..c };
    let n = homeless.encode(&mut b).unwrap();
    assert_eq!(n, 38 + 7);
    assert_eq!(b[1], 0x30);
    assert_eq!(Card::decode(&b[..n]), Ok(homeless));
    let mut t = [0u8; card::MAX_TEXT_LEN];
    let tn = c.to_text(&mut t).unwrap();
    let s = core::str::from_utf8(&t[..tn]).unwrap();
    assert!(s.starts_with("BARK:"));
    let mut buf = [0u8; card::MAX_LEN];
    assert_eq!(Card::parse(s, &mut buf), Ok(c));
    let lower = String::from(s).to_lowercase();
    let mut buf = [0u8; card::MAX_LEN];
    assert_eq!(Card::parse(&format!(" {lower}\n"), &mut buf), Ok(c));
}

#[test]
fn a_card_that_is_not_one_is_refused() {
    let mut buf = [0u8; card::MAX_LEN];
    for s in ["", "BARK:", "hello", "BARK:A1", "BARK:AAAA"] {
        assert_eq!(Card::parse(s, &mut buf), Err(Error::Malformed), "{s}");
    }
    let f = fixture();
    let long = Card {
        reads: crate::VERSION,
        identity: f.alice.identity,
        home: Some(f.home),
        now: None,
        time: 0,
        name: "a name of more than thirty-two bytes",
    };
    assert_eq!(long.encode(&mut [0u8; 100]), Err(Error::TooLong));
    // A card of another version, and a flag this version does not know.
    let short = Card { name: "", ..long };
    let mut b = [0u8; card::MAX_LEN];
    let n = short.encode(&mut b).unwrap();
    for (at, v) in [(0, 1), (0, 2), (0, 4), (1, 4), (1, 0x28)] {
        let mut bad = b;
        bad[at] = v;
        assert_eq!(Card::decode(&bad[..n]), Err(Error::Malformed), "{at}");
    }
    // A home flag with no room for the address, and a name too long for
    // a card without one.
    assert_eq!(
        Card::decode(&b[..card::FIXED_LEN + 12]),
        Err(Error::Malformed)
    );
    let mut too_long = [b'a'; card::FIXED_LEN + card::MAX_NAME + 1];
    too_long[..card::FIXED_LEN].copy_from_slice(&b[..card::FIXED_LEN]);
    too_long[1] = 0;
    assert_eq!(Card::decode(&too_long), Err(Error::Malformed));
}

#[test]
fn text_takes_windows_1251_when_it_can() {
    let mut b = [0u8; 64];
    assert_eq!(text::encode("Їжак", &mut b), Ok((Encoding::Windows1251, 4)));
    assert_eq!(&b[..4], &[0xaf, 0xe6, 0xe0, 0xea]);
    let s: String = text::decode(Encoding::Windows1251, &b[..4])
        .unwrap()
        .collect();
    assert_eq!(s, "Їжак");
    assert_eq!(text::encode("Їжак 🦔", &mut b).unwrap().0, Encoding::Utf8);
    assert_eq!(
        text::decode(Encoding::Windows1251, &[0x98]).err(),
        Some(Error::Malformed)
    );
    assert_eq!(
        text::decode(Encoding::Utf8, &[0xff]).err(),
        Some(Error::Malformed)
    );
}

#[test]
fn records_read_back_in_order() {
    let f = fixture();
    let c = Card {
        reads: crate::VERSION,
        identity: f.bob.identity,
        home: None,
        now: Some(card::Linked {
            address: f.away,
            at: 1,
        }),
        time: 1,
        name: "",
    };
    let mut b = [0u8; MAX_PAYLOAD];
    let h = Header {
        greater: true,
        sent: 0xdead_beef,
        attempt: 0,
        address: Some(f.home),
    };
    let mut w = Writer::new(&mut b, &h).unwrap();
    w.push(&Record::Card(c)).unwrap();
    let t = Record::Text {
        encoding: Encoding::Utf8,
        part: None,
        bytes: b"end",
    };
    w.push(&t).unwrap();
    assert_eq!(w.push(&t), Err(Error::Malformed));
    let n = w.finish();
    assert_eq!(n, 5 + 13 + 2 + 38 + 17 + 4);
    let (got, r) = plain::read(&b[..n]).unwrap();
    assert_eq!(got, h);
    let rs: Vec<_> = r.collect();
    assert_eq!(rs, [Ok(Record::Card(c)), Ok(t)]);
    assert!(plain::read(&[0x80, 0, 0, 0, 0]).is_err());
    // A home given: its address and key, 46 bytes with its type, and
    // records may follow it.
    let home = Record::Home {
        address: f.home,
        key: [7; 32],
    };
    let mut w = Writer::new(&mut b, &Header { address: None, ..h }).unwrap();
    w.push(&home).unwrap();
    w.push(&t).unwrap();
    let n = w.finish();
    assert_eq!(n, 5 + 46 + 4);
    assert_eq!(b[5], 7);
    let (_, r) = plain::read(&b[..n]).unwrap();
    assert_eq!(r.collect::<Vec<_>>(), [Ok(home), Ok(t)]);
    let (_, mut r) = plain::read(&b[..5 + 45]).unwrap();
    assert_eq!(r.next(), Some(Err(Error::Malformed)), "cut short");
    let (_, mut r) = plain::read(&[0, 0, 0, 0, 0, 12]).unwrap();
    assert_eq!(r.next(), Some(Err(Error::Malformed)));
    assert_eq!(r.next(), None);
}

#[test]
fn a_reaction_is_the_text_it_answers_and_one_emoji() {
    let h = Header {
        greater: false,
        sent: 7,
        attempt: 0,
        address: None,
    };
    let kiss = "🧑🏻\u{200d}❤️\u{200d}💋\u{200d}🧑🏿";
    assert_eq!(kiss.len(), plain::MAX_REACTION);
    // A flag, a keycap, a family and a letter are each one character.
    for emoji in ["👍", "❤️", "🇺🇦", "#️⃣", "👨\u{200d}👩\u{200d}👧", "é", kiss]
    {
        let r = Record::React { sent: 5, emoji };
        let mut b = [0u8; MAX_PAYLOAD];
        let mut w = Writer::new(&mut b, &h).unwrap();
        w.push(&r).unwrap();
        // It runs to the end, so nothing follows it.
        assert_eq!(w.push(&r), Err(Error::Malformed));
        let n = w.finish();
        assert_eq!(
            &b[plain::HEADER_LEN..plain::HEADER_LEN + 5],
            &[3, 0, 0, 0, 5]
        );
        assert_eq!(&b[plain::HEADER_LEN + 5..n], emoji.as_bytes());
        let (_, mut rs) = plain::read(&b[..n]).unwrap();
        assert_eq!(rs.next(), Some(Ok(r)));
        assert_eq!(rs.next(), None);
    }
    // None, two, or one too long is not written and does not read.
    let mut kiss_more = String::from(kiss);
    kiss_more.push('\u{fe0f}');
    assert_eq!(kiss_more.len(), plain::MAX_REACTION + 3);
    for emoji in ["", "👍👍", "ok", kiss_more.as_str()] {
        let mut b = [0u8; MAX_PAYLOAD];
        let mut w = Writer::new(&mut b, &h).unwrap();
        assert_eq!(
            w.push(&Record::React { sent: 5, emoji }),
            Err(Error::Malformed)
        );
        let mut bad = std::vec![0, 0, 0, 0, 0, 3, 0, 0, 0, 5];
        bad.extend_from_slice(emoji.as_bytes());
        let (_, mut rs) = plain::read(&bad).unwrap();
        assert_eq!(rs.next(), Some(Err(Error::Malformed)));
    }
    // Cut short, not UTF-8, or of a type no longer used.
    for bad in [
        &[0, 0, 0, 0, 0, 3, 0, 0, 0][..],
        &[0, 0, 0, 0, 0, 3, 0, 0, 0, 5, 0xff],
        &[0, 0, 0, 0, 0, 7, 0, 0, 0, 5],
    ] {
        let (_, mut rs) = plain::read(bad).unwrap();
        assert_eq!(rs.next(), Some(Err(Error::Malformed)));
    }
}

#[test]
fn a_text_part_carries_its_number_and_count_in_one_byte() {
    let h = Header {
        greater: false,
        sent: 7,
        attempt: 0,
        address: None,
    };
    for (number, of, byte) in [(1, 2, 0x01), (2, 3, 0x12), (16, 16, 0xff), (1, 16, 0x0f)] {
        let t = Record::Text {
            encoding: Encoding::Windows1251,
            part: Some(Part { number, of }),
            bytes: b"ab",
        };
        let mut b = [0u8; MAX_PAYLOAD];
        let mut w = Writer::new(&mut b, &h).unwrap();
        w.push(&t).unwrap();
        let n = w.finish();
        assert_eq!(&b[plain::HEADER_LEN..n], &[6, byte, b'a', b'b']);
        let (_, mut r) = plain::read(&b[..n]).unwrap();
        assert_eq!(r.next(), Some(Ok(t)));
        assert_eq!(r.next(), None);
    }
    // A UTF-8 part is type 5, and a whole text keeps types 1 and 2.
    let mut b = [0u8; MAX_PAYLOAD];
    let mut w = Writer::new(&mut b, &h).unwrap();
    w.push(&Record::Text {
        encoding: Encoding::Utf8,
        part: Some(Part { number: 1, of: 2 }),
        bytes: b"x",
    })
    .unwrap();
    let n = w.finish();
    assert_eq!(&b[plain::HEADER_LEN..n], &[5, 0x01, b'x']);
}

#[test]
fn a_part_out_of_its_count_is_refused() {
    let h = Header {
        greater: false,
        sent: 7,
        attempt: 0,
        address: None,
    };
    for (number, of) in [(1, 1), (0, 2), (3, 2), (1, 17)] {
        let mut b = [0u8; MAX_PAYLOAD];
        let mut w = Writer::new(&mut b, &h).unwrap();
        let t = Record::Text {
            encoding: Encoding::Utf8,
            part: Some(Part { number, of }),
            bytes: b"x",
        };
        assert_eq!(w.push(&t), Err(Error::Malformed), "{number} of {of}");
    }
    // Read: one of one, a number past the count, no part byte.
    for rec in [&[5u8, 0x00, b'x'][..], &[6, 0x21, b'x'], &[5]] {
        let mut p = std::vec![0, 0, 0, 0, 7];
        p.extend_from_slice(rec);
        let (_, mut r) = plain::read(&p).unwrap();
        assert_eq!(r.next(), Some(Err(Error::Malformed)), "{rec:?}");
    }
}

#[test]
fn the_longest_parts_fill_a_box() {
    let f = fixture();
    let pair = seal::pair(&PublicKey::from(f.bob.identity.0), &f.alice.secret_key()).unwrap();
    let h = Header {
        greater: true,
        sent: 1,
        attempt: 0,
        address: None,
    };
    let part = seal::MAX_BOX_PLAIN - plain::HEADER_LEN - 2;
    for (len, fits) in [(part, true), (part + 1, false)] {
        let mut b = [0u8; MAX_PAYLOAD];
        let mut w = Writer::new(&mut b, &h).unwrap();
        w.push(&Record::Text {
            encoding: Encoding::Utf8,
            part: Some(Part { number: 1, of: 2 }),
            bytes: &[b'a'; MAX_PAYLOAD][..len],
        })
        .unwrap();
        let n = w.finish();
        let mut out = [0u8; MAX_PAYLOAD];
        let r = seal::seal_box(&pair, 7, &b[..n], &mut out);
        assert_eq!(
            r.map(|m| m == MAX_APP_PAYLOAD),
            if fits { Ok(true) } else { Err(Error::TooLong) }
        );
    }
}

mod mailbox {
    use std::boxed::Box;
    use std::vec::Vec;

    use bark_link::phones::HomeKey;
    use bark_proto::WireId;

    use crate::mailbox::{
        Arrival, Confirming, Found, Mailbox, Person, RamRing, Ring, Search, Step,
    };
    use crate::seal::{self, Came, Fetch, Form};
    use crate::vectors::fixture;
    use crate::MAX_PAYLOAD;

    /// `s` to its end, a step at a time as the firmware looks: the item
    /// found, with its payload.
    pub(super) fn found<R: Ring>(m: &Mailbox<R>, mut s: Search) -> Option<(Found, Vec<u8>)> {
        let mut out = [0u8; MAX_PAYLOAD];
        loop {
            match m.search(&mut s, &mut out) {
                Step::Done(f) => return f.map(|f| (f, out[..f.len].to_vec())),
                Step::Going => {}
                Step::Waiting => panic!("a search writes nothing"),
            }
        }
    }

    /// The number of the item `s` finds.
    pub(super) fn find<R: Ring>(m: &Mailbox<R>, s: Search) -> Option<u32> {
        found(m, s).map(|(f, _)| f.number)
    }

    /// What a person's phone reads of its inbox, as `Mailbox` had it before
    /// a paired phone's read went by a search.
    pub(super) trait Reads {
        /// The oldest of person `i`'s unread items: its number, ID and
        /// length in `out`.
        fn unread(&self, i: usize, out: &mut [u8; MAX_PAYLOAD]) -> Option<(u32, WireId, usize)>;
        /// Its number and ID.
        fn unread_head(&self, i: usize) -> Option<(u32, WireId)>;
    }

    impl<R: Ring> Reads for Mailbox<R> {
        fn unread(&self, i: usize, out: &mut [u8; MAX_PAYLOAD]) -> Option<(u32, WireId, usize)> {
            let (f, p) = found(self, self.search_of(i, None)?)?;
            out[..f.len].copy_from_slice(&p);
            Some((f.number, f.msg_id, f.len))
        }
        fn unread_head(&self, i: usize) -> Option<(u32, WireId)> {
            self.unread(i, &mut [0u8; MAX_PAYLOAD])
                .map(|(n, id, _)| (n, id))
        }
    }

    /// Person `i`'s confirmation of item `n`, by their search.
    pub(super) fn confirming<R: Ring>(m: &Mailbox<R>, i: usize, n: u32) -> Option<Confirming> {
        m.confirming(&m.search_of(i, None)?, n)
    }

    /// Person `i`'s phone confirms item `n`, as the firmware does once it
    /// has found it: their bits cleared a mark a step, then their last
    /// confirmed moved. Whether it moved.
    pub(super) fn confirm<R: Ring>(m: &mut Mailbox<R>, i: usize, n: u32) -> bool {
        let Some(mut c) = confirming(m, i, n) else {
            return false;
        };
        loop {
            match m.clear(&mut c) {
                Step::Done(()) => return m.confirm_read(c),
                Step::Going => {}
                Step::Waiting => panic!("no room for a mark"),
            }
        }
    }

    /// Person `i`'s phone writes `id` to Inbox: the item it names, found
    /// among theirs after the last they confirmed, and every one of theirs
    /// before it confirmed. The item, or none for an ID not among them.
    fn confirm_id<R: Ring>(m: &mut Mailbox<R>, i: usize, id: WireId) -> Option<u32> {
        let n = find(m, m.search_of(i, Some(id))?)?;
        assert!(confirm(m, i, n));
        Some(n)
    }

    type Small = RamRing<32>;

    /// The tag `item` payloads carry: their second byte, `t` of "item".
    const ITEM_TAG: u8 = b't';

    /// Alice, whose home the node is, at place 0, her tag the items'.
    fn alice() -> Person {
        Person {
            number: 1,
            tag: Some(ITEM_TAG),
            key: HomeKey::Home(fixture().alice.mailbox),
            ..Person::default()
        }
    }

    fn home() -> Mailbox<Box<Small>> {
        let mut m = Mailbox::new(Box::new(Small::new()), fixture().home.node);
        m.set_person(0, Some(alice()));
        m
    }

    impl<R: Ring> Ring for Box<R> {
        fn pages(&self) -> u32 {
            (**self).pages()
        }
        fn read(&self, slot: u32, out: &mut [u8; 256]) {
            (**self).read(slot, out)
        }
        fn write(&mut self, slot: u32, bytes: &[u8; 256]) {
            (**self).write(slot, bytes)
        }
        fn clear(&mut self, slot: u32, at: usize, bits: u8) {
            (**self).clear(slot, at, bits)
        }
        fn erase(&mut self, page: u32) {
            (**self).erase(page)
        }
    }

    fn fetch(key: &[u8; 32], sent: u32) -> crate::seal::FetchPayload {
        fetch_came(key, sent, Came::NONE)
    }

    /// A fetch that says `came` of an earlier round.
    fn fetch_came(key: &[u8; 32], sent: u32, came: Came) -> crate::seal::FetchPayload {
        Fetch {
            sent,
            address: fixture().away,
            recipient: 9,
            came,
            command: None,
        }
        .seal(key, fixture().home.node, 7)
    }

    /// Round `round`'s places in `places`, 1 to 32.
    fn came(round: u32, places: &[u8]) -> Came {
        Came {
            round,
            places: places.iter().fold(0, |b, &p| b | 1 << (p - 1)),
        }
    }

    /// Every place of round `round`, as a phone that had all its replies
    /// says.
    fn all_of(round: u32) -> Came {
        Came {
            round,
            places: u32::MAX,
        }
    }

    /// What a requester gets from a reply.
    #[derive(Debug, PartialEq)]
    enum Got {
        /// The summary: the round's items and the marked ones after them.
        Summary(u8, u16),
        /// The item's number, as the node handed it over, and the item as
        /// the requester rebuilds it.
        Item(u32, Vec<u8>),
    }

    fn open(key: &[u8; 32], round: u32, reply: &[u8], number: u32) -> Got {
        if Form::of(reply) == Ok(Form::Summary) {
            assert_eq!(number, 0);
            let s = seal::open_summary(key, round, reply).unwrap();
            return Got::Summary(s.items, s.remaining);
        }
        let mut item = [0u8; MAX_PAYLOAD];
        let len = seal::open_item(key, round, reply, &mut item).unwrap();
        Got::Item(number, item[..len].to_vec())
    }

    /// Item `i` as the requester rebuilds it: with the fetch's recipient
    /// tag in place of the one it was kept with.
    fn opened(i: u32) -> Vec<u8> {
        let mut b = item(i);
        b[seal::RECIPIENT_AT] = 9;
        b
    }

    /// Every reply due now, opened as Alice opens them, in order.
    fn drain<R: Ring>(m: &mut Mailbox<R>, round: u32) -> Vec<Got> {
        let key = fixture().alice.mailbox;
        let mut got = Vec::new();
        let mut out = [0u8; MAX_PAYLOAD];
        while let Some(o) = m.next(&mut out) {
            assert_eq!(o.address, fixture().away);
            assert_eq!(o.person, 0);
            // The fetch's recipient tag, for the node it is answered at.
            assert_eq!(seal::recipient_of(&out[..o.len]), Some(9));
            got.push(open(&key, round, &out[..o.len], o.number));
        }
        assert!(!m.reply_due());
        got
    }

    /// A payload of the format's version for the recipient tag `tag`.
    fn tagged(tag: u8, i: u8) -> Vec<u8> {
        std::vec![seal::Form::Boxed.format(), tag, i, i, i]
    }

    /// A node nobody is paired with keeps everything, for guests: no fetch
    /// opens, and no person's inbox holds it.
    #[test]
    fn a_node_with_no_people_keeps_everything_for_guests() {
        let mut m = Mailbox::new(Small::new(), fixture().home.node);
        assert_eq!(m.arrive(WireId(1), &tagged(3, 1)), Arrival::Kept(1));
        assert!(!m.is_home());
        let f = fetch(&fixture().alice.mailbox, 5);
        assert_eq!(m.arrive(WireId(3), &f), Arrival::Refused);
        assert!(!m.reply_due());
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!((m.unread_count(0), m.unread(0, &mut out)), (0, None));
        assert_eq!(find(&m, Search::new(3, 0, None)), Some(1));
        // The item's recipient tag, which raises its guests' bit.
        assert_eq!(m.tag_of(1), Some(3));
        assert_eq!(m.tag_of(2), None);
    }

    /// A fetch sealed for one node is refused at another that holds the
    /// same person's key, as an earlier home does, and taken at its own:
    /// two homes never answer one round.
    #[test]
    fn a_fetch_for_one_home_is_refused_at_another_with_the_same_key() {
        let mut earlier = Mailbox::new(Small::new(), fixture().away.node);
        earlier.set_person(0, Some(alice()));
        earlier.arrive(WireId(1), &item(1));
        let f = fetch(&fixture().alice.mailbox, 5);
        assert_eq!(earlier.arrive(WireId(2), &f), Arrival::Refused);
        assert!(!earlier.reply_due());
        assert_eq!(earlier.person(0).map(|p| p.last_fetch), Some(0));
        let mut m = home();
        m.arrive(WireId(1), &item(1));
        assert_eq!(
            m.arrive(WireId(2), &f),
            Arrival::Fetch {
                person: 0,
                command: None,
                removed: false,
            }
        );
        assert!(m.reply_due());
    }

    /// Each person's inbox holds the items with their tag, read after the
    /// last they confirmed; a guest reads its own by tag, and reading takes
    /// nothing.
    #[test]
    fn each_person_and_each_guest_reads_by_tag() {
        let mut m = Mailbox::new(Small::new(), fixture().home.node);
        m.set_person(
            0,
            Some(Person {
                tag: Some(1),
                ..alice()
            }),
        );
        m.set_person(
            5,
            Some(Person {
                number: 2,
                tag: Some(6),
                key: HomeKey::None,
                ..alice()
            }),
        );
        for (i, tag) in [(1u8, 1u8), (2, 5), (3, 6), (4, 1), (5, 5)] {
            assert_eq!(
                m.arrive(WireId(i.into()), &tagged(tag, i)),
                Arrival::Kept(i.into())
            );
        }
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.unread_count(0), 2);
        assert_eq!(m.unread(0, &mut out).map(|u| u.0), Some(1));
        assert!(confirm(&mut m, 0, 1));
        assert!(!confirm(&mut m, 0, 1), "confirmed already");
        assert_eq!(m.person(0).map(|p| p.read), Some(1));
        assert_eq!(m.unread(0, &mut out).map(|u| u.0), Some(4));
        assert_eq!(m.unread_head(0), Some((4, WireId(4))));
        assert_eq!(m.unread_count(0), 1);
        // One more for her, counted without a scan.
        m.arrive(WireId(6), &tagged(1, 6));
        assert_eq!(
            (m.unread_count(0), m.unread_head(0)),
            (2, Some((4, WireId(4))))
        );
        confirm(&mut m, 0, 4);
        assert_eq!(
            (m.unread_count(0), m.unread_head(0)),
            (1, Some((6, WireId(6))))
        );
        confirm(&mut m, 0, 6);
        assert_eq!((m.unread_count(0), m.unread_head(0)), (0, None));
        assert_eq!(
            (m.unread_count(5), m.unread(5, &mut out).map(|u| u.0)),
            (1, Some(3))
        );
        assert_eq!(find(&m, Search::new(1, 0, None)), Some(1));
        // Nobody's at place 2.
        assert_eq!(m.unread_count(2), 0);
        assert!(!confirm(&mut m, 2, 1));
        assert_eq!(m.search_of(2, None), None);
        // A guest reads its own after its place.
        assert_eq!(find(&m, Search::new(5, 0, None)), Some(2));
        assert_eq!(m.message(2, &mut out), Some((WireId(2), 5)));
        assert_eq!(&out[..5], &tagged(5, 2)[..]);
        assert_eq!(find(&m, Search::new(5, 2, None)), Some(5));
        assert_eq!(find(&m, Search::new(5, 5, None)), None);
        assert_eq!(find(&m, Search::new(9, 0, None)), None);
        // A fetch sends its person's alone, and of those the unconfirmed:
        // hers are all confirmed, and the guests' are not hers.
        let f = fetch(&fixture().alice.mailbox, 50);
        assert_eq!(
            m.arrive(WireId(9), &f),
            Arrival::Fetch {
                person: 0,
                command: None,
                removed: false,
            }
        );
        assert_eq!(m.person(0).map(|p| p.last_fetch), Some(50));
        assert_eq!(drain(&mut m, 50), [Got::Summary(0, 0)]);
    }

    /// One person's reading and fetching clears their own bit alone: the
    /// other person's fetch still sends the item they share.
    #[test]
    fn one_person_s_reading_marks_nothing_of_another_s() {
        let mut m = Mailbox::new(Small::new(), fixture().home.node);
        let bob = Person {
            number: 2,
            tag: Some(ITEM_TAG),
            key: HomeKey::Home(fixture().bob.mailbox),
            ..Person::default()
        };
        m.set_person(0, Some(alice()));
        m.set_person(3, Some(bob));
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        confirm(&mut m, 0, 2);
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [3]);
        // Bob's fetch gets all three, his bits untouched.
        let k = fixture().bob.mailbox;
        assert_eq!(
            m.arrive(WireId(0), &fetch(&k, 7)),
            Arrival::Fetch {
                person: 3,
                command: None,
                removed: false,
            }
        );
        let mut out = [0u8; MAX_PAYLOAD];
        let mut got = Vec::new();
        while let Some(o) = m.next(&mut out) {
            assert_eq!(o.person, 3);
            got.push(open(&k, 7, &out[..o.len], o.number));
        }
        assert_eq!(numbers(&got), [3, 2, 1]);
    }

    /// Two people's rounds take the send slot in turn.
    #[test]
    fn rounds_take_turns() {
        let mut m = Mailbox::new(Small::new(), fixture().home.node);
        let bob = Person {
            number: 2,
            tag: Some(ITEM_TAG),
            key: HomeKey::Home(fixture().bob.mailbox),
            ..Person::default()
        };
        m.set_person(1, Some(alice()));
        m.set_person(4, Some(bob));
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        assert_eq!(
            m.arrive(WireId(0), &fetch(&fixture().alice.mailbox, 9)),
            Arrival::Fetch {
                person: 1,
                command: None,
                removed: false,
            }
        );
        assert_eq!(
            m.arrive(WireId(0), &fetch(&fixture().bob.mailbox, 9)),
            Arrival::Fetch {
                person: 4,
                command: None,
                removed: false,
            }
        );
        let mut out = [0u8; MAX_PAYLOAD];
        let mut order = Vec::new();
        while let Some(o) = m.next(&mut out) {
            order.push((o.person, o.number));
        }
        assert_eq!(
            order,
            [
                (1, 0),
                (4, 0),
                (1, 3),
                (4, 3),
                (1, 2),
                (4, 2),
                (1, 1),
                (4, 1)
            ]
        );
    }

    /// A record made anew claims nothing kept before it for a fetch: a
    /// bit left set by the person before it at its place counts for
    /// nothing. Its phone reads every item with its tag, as a person who
    /// pairs again wants the mail that came for them meanwhile.
    #[test]
    fn a_new_person_claims_no_older_item_but_reads_it() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        let newcomer = Person {
            number: 7,
            from: 3,
            ..alice()
        };
        m.set_person(0, Some(newcomer));
        m.arrive(WireId(4), &item(4));
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [4]);
        // The inbox goes by tag: the newcomer's phone reads the older ones.
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.unread(0, &mut out).map(|u| u.0), Some(1));
        assert_eq!(m.unread_count(0), 4);
        assert!(confirm(&mut m, 0, 1));
        assert_eq!(m.unread(0, &mut out).map(|u| u.0), Some(2));
    }

    /// Two phones of one person: the same key and tag at two places. A
    /// fetch opens under the first and clears its bit alone.
    #[test]
    fn two_phones_of_one_person() {
        let mut m = Mailbox::new(Small::new(), fixture().home.node);
        m.set_person(2, Some(alice()));
        m.set_person(
            6,
            Some(Person {
                number: 9,
                ..alice()
            }),
        );
        m.arrive(WireId(1), &item(1));
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.unread(2, &mut out).map(|u| u.0), Some(1));
        assert_eq!(m.unread(6, &mut out).map(|u| u.0), Some(1));
        assert_eq!(
            m.arrive(WireId(0), &fetch(&fixture().alice.mailbox, 5)),
            Arrival::Fetch {
                person: 2,
                command: None,
                removed: false,
            }
        );
        while m.next(&mut out).is_some() {}
        // The second place's bit is still set: its own fetch gets it.
        m.set_person(2, None);
        assert_eq!(
            m.arrive(WireId(0), &fetch(&fixture().alice.mailbox, 6)),
            Arrival::Fetch {
                person: 6,
                command: None,
                removed: false,
            }
        );
        assert_eq!(m.next(&mut out).map(|o| (o.person, o.number)), Some((6, 0)));
        assert_eq!(m.next(&mut out).map(|o| (o.person, o.number)), Some((6, 1)));
    }

    /// A confirmation by ID: of the oldest unread, or of one past others,
    /// whose bits it clears, so that a fetch then sends none of them; an
    /// ID not among the person's unread changes nothing (spec "Receiving").
    #[test]
    fn a_confirmation_by_id_takes_every_unread_up_to_it() {
        let mut m = home();
        for i in 1..=5 {
            m.arrive(WireId(0xa0 + i), &item(i));
        }
        // At the head.
        assert_eq!(confirm_id(&mut m, 0, WireId(0xa1)), Some(1));
        assert_eq!(m.person(0).map(|p| p.read), Some(1));
        assert_eq!(m.unread_head(0), Some((2, WireId(0xa2))));
        // Not among them: one confirmed already, and one never kept.
        for id in [WireId(0xa1), WireId(0x99)] {
            assert_eq!(confirm_id(&mut m, 0, id), None);
        }
        assert_eq!(m.person(0).map(|p| p.read), Some(1));
        assert_eq!(m.unread_count(0), 4);
        // Past two unread: theirs are confirmed with it.
        assert_eq!(confirm_id(&mut m, 0, WireId(0xa4)), Some(4));
        assert_eq!(
            (m.unread_count(0), m.unread_head(0)),
            (1, Some((5, WireId(0xa5))))
        );
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [5]);
    }

    /// The items between belong to others: the search passes them by their
    /// tag, and the confirmation clears none of the others' bits.
    #[test]
    fn a_search_passes_another_tag_s_items() {
        let mut m = home();
        let bob = Person {
            number: 2,
            tag: Some(b'b'),
            key: HomeKey::Home(fixture().bob.mailbox),
            ..Person::default()
        };
        m.set_person(3, Some(bob));
        m.arrive(WireId(1), &item(1));
        let mut his = item(2);
        his[seal::RECIPIENT_AT] = b'b';
        // Bob's item carries Alice's ID, as no ID is unique across tags.
        m.arrive(WireId(3), &his);
        m.arrive(WireId(3), &item(3));
        // A guest with her tag finds hers, the third item, not Bob's.
        let guest = Search::new(ITEM_TAG, 0, Some(WireId(3)));
        assert_eq!(find(&m, guest), Some(3));
        assert_eq!(find(&m, Search::new(b'b', 0, Some(WireId(3)))), Some(2));
        assert_eq!(find(&m, Search::new(ITEM_TAG, 1, None)), Some(3));
        assert_eq!(confirm_id(&mut m, 0, WireId(3)), Some(3));
        assert_eq!(m.unread_count(3), 1);
        let k = fixture().bob.mailbox;
        assert!(matches!(
            m.arrive(WireId(0), &fetch(&k, 7)),
            Arrival::Fetch { person: 3, .. }
        ));
        let mut out = [0u8; MAX_PAYLOAD];
        let numbers: Vec<u32> = core::iter::from_fn(|| m.next(&mut out))
            .map(|o| o.number)
            .collect();
        assert_eq!(numbers, [0, 2]);
    }

    /// A message stored twice, as after a reboot that forgot it was
    /// delivered, is found at its older copy: the phone reads the newer
    /// again and loses nothing.
    #[test]
    fn a_message_stored_twice_is_found_at_the_older() {
        let mut m = home();
        m.arrive(WireId(7), &item(1));
        m.arrive(WireId(8), &item(2));
        m.arrive(WireId(7), &item(3));
        let guest = Search::new(ITEM_TAG, 0, Some(WireId(7)));
        assert_eq!(find(&m, guest), Some(1));
        assert_eq!(find(&m, Search::new(ITEM_TAG, 1, Some(WireId(7)))), Some(3));
        assert_eq!(confirm_id(&mut m, 0, WireId(7)), Some(1));
        assert_eq!(m.unread_head(0), Some((2, WireId(8))));
        assert_eq!(m.unread_count(0), 2);
    }

    /// An ID the ring has written over since is not among the items: the
    /// search starts at the oldest the ring holds.
    #[test]
    fn an_id_the_ring_wrapped_past_is_not_found() {
        let mut m = Mailbox::new(RamRing::<32>::new(), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=33 {
            m.arrive(WireId(0xa0 + i), &item(i));
        }
        // The page of 1 to 16 made room for 33.
        assert_eq!(m.oldest(), 17);
        let gone = WireId(0xa1);
        assert_eq!(find(&m, Search::new(ITEM_TAG, 0, Some(gone))), None);
        assert_eq!(confirm_id(&mut m, 0, gone), None);
        assert_eq!(confirm_id(&mut m, 0, WireId(0xa0 + 17)), Some(17));
        assert_eq!(m.unread_head(0), Some((18, WireId(0xa0 + 18))));
    }

    /// A search reads the flash for one item with its tag a step, the
    /// others passed by the index, and goes on where it stopped.
    #[test]
    fn a_search_reads_one_item_a_step() {
        let mut m = home();
        for i in 1..=4 {
            m.arrive(WireId(i), &item(i));
            m.arrive(WireId(i), &tagged(9, 0));
        }
        let mut out = [0u8; MAX_PAYLOAD];
        let mut s = Search::new(ITEM_TAG, 0, Some(WireId(4)));
        for _ in 0..3 {
            assert_eq!(m.search(&mut s, &mut out), Step::Going);
        }
        let four = Found {
            number: 7,
            msg_id: WireId(4),
            len: item(4).len(),
        };
        assert_eq!(m.search(&mut s, &mut out), Step::Done(Some(four)));
        assert_eq!(&out[..four.len], &item(4)[..]);
        let mut s = Search::new(ITEM_TAG, 0, Some(WireId(9)));
        for _ in 0..4 {
            assert_eq!(m.search(&mut s, &mut out), Step::Going);
        }
        assert_eq!(m.search(&mut s, &mut out), Step::Done(None));
        // Found as the ring stands at each step: an item kept while a
        // search goes on is looked at too.
        let mut s = Search::new(ITEM_TAG, 6, Some(WireId(5)));
        assert_eq!(m.search(&mut s, &mut out), Step::Going, "item 7, not it");
        m.arrive(WireId(5), &item(5));
        assert!(matches!(m.search(&mut s, &mut out), Step::Done(Some(f)) if f.number == 9));
    }

    /// A search taken for one person confirms nothing for another who
    /// takes their place meanwhile, a record freed and made again.
    #[test]
    fn a_search_confirms_for_its_own_person_alone() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(0xa0 + i), &item(i));
        }
        let s = m.search_of(0, Some(WireId(0xa2))).unwrap();
        let n = find(&m, s).unwrap();
        assert_eq!(n, 2);
        let newcomer = Person {
            number: 9,
            from: 3,
            ..alice()
        };
        m.set_person(0, Some(newcomer));
        assert_eq!(m.confirming(&s, n), None);
        assert_eq!(m.person(0).unwrap().read, 0);
        assert_eq!(m.unread_count(0), 3);
    }

    /// A guest's search hands back the item it found with its payload,
    /// read in the same step: a read after it could miss the item, as an
    /// arrival that erases its page shows.
    #[test]
    fn a_guest_s_read_hands_back_the_item_it_found() {
        let mut m = Mailbox::new(RamRing::<32>::new(), fixture().home.node);
        for i in 1..=32u8 {
            m.arrive(WireId(i.into()), &tagged(7, i));
        }
        let (f, payload) = found(&m, Search::new(7, 0, None)).unwrap();
        assert_eq!((f.number, f.msg_id), (1, WireId(1)));
        assert_eq!(payload, tagged(7, 1));
        m.arrive(WireId(33), &tagged(7, 33));
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.message(1, &mut out), None, "the page is gone");
    }

    /// A guest's confirmation is its own place moved: a guest's search
    /// gives no person's confirmation, so it clears no bit and changes no
    /// record (spec "Public nodes").
    #[test]
    fn a_guest_s_confirmation_clears_no_bit_and_changes_no_record() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        let guest = Search::new(ITEM_TAG, 0, Some(WireId(2)));
        assert_eq!(find(&m, guest), Some(2));
        assert_eq!(m.confirming(&guest, 2), None);
        assert_eq!(m.person(0).unwrap().read, 0);
        assert_eq!(m.unread_count(0), 3);
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [3, 2, 1]);
    }

    /// A ring that counts its reads: whole slots, and bytes read alone.
    struct Counting {
        r: Box<RamRing<1024>>,
        whole: core::cell::Cell<u32>,
        bytes: core::cell::Cell<u32>,
    }

    impl Ring for Counting {
        fn pages(&self) -> u32 {
            self.r.pages()
        }
        fn read(&self, slot: u32, out: &mut [u8; 256]) {
            self.whole.set(self.whole.get() + 1);
            self.r.read(slot, out)
        }
        fn read_at(&self, slot: u32, at: usize, out: &mut [u8]) {
            self.bytes.set(self.bytes.get() + out.len() as u32);
            let mut b = [0u8; 256];
            self.r.read(slot, &mut b);
            out.copy_from_slice(&b[at..at + out.len()]);
        }
        fn write(&mut self, slot: u32, bytes: &[u8; 256]) {
            self.r.write(slot, bytes)
        }
        fn clear(&mut self, slot: u32, at: usize, bits: u8) {
            self.r.clear(slot, at, bits)
        }
        fn erase(&mut self, page: u32) {
            self.r.erase(page)
        }
    }

    impl Counting {
        /// Reads since the last call: whole slots, bytes alone.
        fn reads(&self) -> (u32, u32) {
            (self.whole.replace(0), self.bytes.replace(0))
        }
    }

    /// A count, a fetch's round and the oldest come from the index: the
    /// flash is read only for what is then taken, so that none is a long
    /// stretch of the node's loop (`bark-fw/README.md`, "Work beside the
    /// radio"). The counts stay exact as items come, are confirmed and go.
    #[test]
    fn counts_and_rounds_read_the_flash_only_for_what_they_take() {
        let ring = Counting {
            r: Box::new(RamRing::new()),
            whole: 0.into(),
            bytes: 0.into(),
        };
        let mut m = Mailbox::new(ring, fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=300 {
            m.arrive(WireId(i), &item(i));
            if i % 3 == 0 {
                m.arrive(WireId(i), &tagged(9, 0));
            }
        }
        m.ring().reads();
        assert_eq!(m.unread_count(0), 300);
        assert!(confirm(&mut m, 0, 1));
        assert_eq!(m.unread_count(0), 299);
        assert_eq!(m.oldest(), 1);
        assert_eq!(m.ring().reads(), (0, 0));
        // A paired phone's read: one whole slot.
        assert_eq!(m.unread_head(0), Some((2, WireId(2))));
        assert_eq!(m.ring().reads(), (1, 0));
        // A fetch's round: a whole slot for each reply it seals.
        m.arrive(WireId(0), &fetch(&fixture().alice.mailbox, 50));
        assert_eq!(m.ring().reads(), (0, 0));
        let mut out = [0u8; MAX_PAYLOAD];
        let mut items = 0;
        while let Some(o) = m.next(&mut out) {
            items += u32::from(o.number != 0);
        }
        assert_eq!(m.ring().reads().0, items);
        // The ring wraps: the counts lose what the erased pages held.
        for i in 301..=1100 {
            m.arrive(WireId(i), &item(i));
        }
        assert!(m.oldest() > 2);
        let truth = (m.oldest()..=m.newest())
            .filter(|&n| {
                let mut b = [0u8; MAX_PAYLOAD];
                m.item(n, &mut b)
                    .is_some_and(|l| b[..l].get(seal::RECIPIENT_AT) == Some(&ITEM_TAG))
            })
            .count() as u32;
        assert_eq!(m.unread_count(0), truth);
        // And a confirmation past many of them.
        let n = m.oldest() + 500;
        assert!(confirm(&mut m, 0, n));
        let left = (n + 1..=m.newest())
            .filter(|&k| {
                let mut b = [0u8; MAX_PAYLOAD];
                m.item(k, &mut b)
                    .is_some_and(|l| b[..l].get(seal::RECIPIENT_AT) == Some(&ITEM_TAG))
            })
            .count() as u32;
        assert_eq!(m.unread_count(0), left);
    }

    /// A record whose tag changed claims no item of its old tag: its bit
    /// there counts for nothing, as the items are no longer its own.
    #[test]
    fn a_record_s_new_tag_claims_none_of_its_old() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        m.set_person(
            0,
            Some(Person {
                tag: Some(b'n'),
                ..alice()
            }),
        );
        let mut mine = item(4);
        mine[seal::RECIPIENT_AT] = b'n';
        m.arrive(WireId(4), &mine);
        assert_eq!(m.unread_count(0), 1);
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [4]);
    }

    /// A confirmation whose person's record changed meanwhile clears no
    /// more of the new person's bits and moves nothing.
    #[test]
    fn a_confirmation_ends_with_its_person() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        let mut c = confirming(&m, 0, 3).unwrap();
        assert_eq!(m.clear(&mut c), Step::Going);
        let newcomer = Person {
            number: 9,
            ..alice()
        };
        m.set_person(0, Some(newcomer));
        assert_eq!(m.clear(&mut c), Step::Done(()));
        assert!(!m.confirm_read(c));
        assert_eq!(m.person(0).map(|p| p.read), Some(0));
        // Item 1's bit was Alice's, and cleared: the newcomer's fetch
        // sends the rest.
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [3, 2]);
    }

    #[test]
    fn a_guest_s_item_leaves_only_as_the_ring_wraps() {
        // Two pages of 16.
        let mut m = Mailbox::new(RamRing::<32>::new(), fixture().home.node);
        for i in 1..=32u8 {
            m.arrive(WireId(i.into()), &tagged(7, i));
        }
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(find(&m, Search::new(7, 0, None)), Some(1));
        m.arrive(WireId(33), &tagged(7, 33));
        // The page of 1 to 16 made room.
        assert_eq!(find(&m, Search::new(7, 0, None)), Some(17));
        assert_eq!(m.message(17, &mut out), Some((WireId(17), 5)));
    }

    /// The erased slots of the page a wrapped ring makes room in read tag
    /// 0xFF: a person whose tag that is has no item there.
    #[test]
    fn an_erased_slot_is_nobody_s_item() {
        let mut m = Mailbox::new(RamRing::<32>::new(), fixture().home.node);
        let ff = Person {
            number: 1,
            tag: Some(0xFF),
            ..Person::default()
        };
        m.set_person(0, Some(ff));
        for i in 1..=33u8 {
            m.arrive(WireId(i.into()), &tagged(7, i));
        }
        assert_eq!(m.unread_count(0), 0);
        assert_eq!(m.unread_head(0), None);
    }

    /// The numbers of the items a round's replies carried, the summary
    /// left out.
    fn numbers(got: &[Got]) -> Vec<u32> {
        got.iter()
            .filter_map(|g| match g {
                Got::Item(n, _) => Some(*n),
                Got::Summary(..) => None,
            })
            .collect()
    }

    /// A boxed payload for Alice's tag, `t`, numbered `i`.
    fn item(i: u32) -> Vec<u8> {
        let mut b = std::format!("item {i}").into_bytes();
        b[0] = Form::Boxed.format();
        b
    }

    /// The marked items after the batch, as its summary, first, says.
    fn remaining(got: &[Got]) -> u16 {
        match got.first() {
            Some(Got::Summary(_, r)) => *r,
            g => panic!("no summary first: {g:?}"),
        }
    }

    /// A fetch from Alice as `round`, and every reply it gets: the summary
    /// first, counting the items after it.
    /// The fetch says that every reply of Alice's last round came, as when
    /// her phone had them all.
    fn fetch_all<R: Ring>(m: &mut Mailbox<R>, round: u32) -> Vec<Got> {
        let last = m.person(0).map_or(0, |p| p.last_fetch);
        fetch_saying(m, round, all_of(last))
    }

    /// A fetch from Alice as `round` that says `came`, and every reply it
    /// gets.
    fn fetch_saying<R: Ring>(m: &mut Mailbox<R>, round: u32, came: Came) -> Vec<Got> {
        let k = fixture().alice.mailbox;
        assert_eq!(
            m.arrive(WireId(0), &fetch_came(&k, round, came)),
            Arrival::Fetch {
                person: 0,
                command: None,
                removed: false,
            }
        );
        let got = drain(m, round);
        let items = numbers(&got).len();
        assert!(matches!(got[0], Got::Summary(n, _) if usize::from(n) == items));
        got
    }

    #[test]
    fn a_fetch_gets_the_marked_newest_first() {
        let mut m = home();
        for i in 1..=5 {
            assert_eq!(m.arrive(WireId(i), &item(i)), Arrival::Kept(i));
        }
        assert_eq!(
            fetch_all(&mut m, 100),
            [
                Got::Summary(5, 0),
                Got::Item(5, opened(5)),
                Got::Item(4, opened(4)),
                Got::Item(3, opened(3)),
                Got::Item(2, opened(2)),
                Got::Item(1, opened(1))
            ]
        );
        // Sent, they stay in the ring.
        assert_eq!(m.oldest(), 1);
        assert_eq!(fetch_all(&mut m, 101), [Got::Summary(0, 0)]);
    }

    #[test]
    fn a_fetch_with_nothing_new_gets_one_reply_that_says_so() {
        let mut m = home();
        assert_eq!(fetch_all(&mut m, 100), [Got::Summary(0, 0)]);
        // And nothing after it.
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.next(&mut out), None);
    }

    /// An item written during a round goes at once, at the round's next
    /// place, after the summary and the batch, under the round's key and
    /// to its address; the summary counts it in neither of its counts.
    #[test]
    fn an_item_written_in_a_round_is_sent_on_at_the_next_place() {
        let mut m = home();
        m.arrive(WireId(1), &item(1));
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        m.arrive(WireId(2), &item(2));
        assert_eq!(
            drain(&mut m, 100),
            [
                Got::Summary(1, 0),
                Got::Item(1, opened(1)),
                Got::Item(2, opened(2))
            ]
        );
        m.arrive(WireId(3), &item(3));
        let mut out = [0u8; MAX_PAYLOAD];
        let o = m.next(&mut out).unwrap();
        assert_eq!((o.number, seal::place_of(&out[..o.len])), (3, Some(3)));
        assert_eq!(open(&k, 100, &out[..o.len], 3), Got::Item(3, opened(3)));
        assert!(!m.reply_due());
        // All three came: the next fetch confirms them by their places.
        assert_eq!(fetch_all(&mut m, 101), [Got::Summary(0, 0)]);
    }

    /// What no reply carries, a box longer than the app writes, a
    /// mailbox's reply delivered here or a payload of another version, is
    /// kept and read at the node, as a guest's item is, and no fetch
    /// counts or sends it.
    #[test]
    fn an_item_no_reply_carries_is_read_at_the_node_alone() {
        let mut m = home();
        m.arrive(WireId(1), &item(1));
        let mut long = [0x42; MAX_PAYLOAD];
        long[0] = Form::Boxed.format();
        long[seal::RECIPIENT_AT] = ITEM_TAG;
        let summary = super::summary_of(&fixture().alice.mailbox, ITEM_TAG, 5, 1, 0);
        let mut other = item(4);
        other[0] = 0x20;
        for (n, p) in [(2, &long[..]), (3, &summary[..]), (4, &other[..])] {
            assert!(!seal::forwardable(p));
            assert_eq!(m.arrive(WireId(n), p), Arrival::Kept(n));
        }
        assert_eq!(m.unread_count(0), 4);
        assert_eq!(
            fetch_all(&mut m, 100),
            [Got::Summary(1, 0), Got::Item(1, opened(1))]
        );
        let mut b = [0u8; MAX_PAYLOAD];
        confirm(&mut m, 0, 1);
        assert_eq!(m.unread(0, &mut b), Some((2, WireId(2), MAX_PAYLOAD)));
    }

    #[test]
    fn a_backlog_comes_in_batches_newest_first_down_to_none_remaining() {
        let mut m = Mailbox::new(Box::new(RamRing::<128>::new()), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=70 {
            m.arrive(WireId(i), &item(i));
        }
        let mut batches = Vec::new();
        for round in 100.. {
            let got = fetch_all(&mut m, round);
            let n = numbers(&got);
            assert!(n.windows(2).all(|w| w[0] == w[1] + 1));
            batches.push((n[0], *n.last().unwrap(), remaining(&got)));
            if remaining(&got) == 0 {
                break;
            }
        }
        assert_eq!(batches, [(70, 39, 38), (38, 7, 6), (6, 1, 0)]);
    }

    #[test]
    fn a_ring_larger_than_a_batch_sends_its_newest_and_overwrites_by_age() {
        let mut m = Mailbox::new(Box::new(RamRing::<64>::new()), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=70 {
            m.arrive(WireId(i), &item(i));
        }
        // Item 65 erased the page of 1 to 16: 17 to 70 are marked.
        let got = fetch_all(&mut m, 100);
        assert_eq!(numbers(&got), (39..=70).rev().collect::<Vec<_>>());
        assert_eq!(remaining(&got), 22);
        // Items 81 on erase the page of 17 to 32, sent or not.
        for i in 71..=81 {
            m.arrive(WireId(i), &item(i));
        }
        let got = fetch_all(&mut m, 101);
        let want: Vec<u32> = (71..=81).rev().chain((33..=38).rev()).collect();
        assert_eq!(numbers(&got), want);
        assert_eq!(remaining(&got), 0);
    }

    #[test]
    fn a_fetch_under_another_key_is_refused_and_not_kept() {
        let mut m = home();
        m.arrive(WireId(1), &item(1));
        let other = fixture().bob.mailbox;
        assert_eq!(m.arrive(WireId(0), &fetch(&other, 100)), Arrival::Refused);
        assert_eq!(m.newest(), 1);
        assert!(drain(&mut m, 100).is_empty());
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [1]);
    }

    /// The last fetch is the record's: after a reboot the node gives it
    /// back with the person, and a replay is refused.
    #[test]
    fn a_replayed_fetch_is_refused_even_after_a_reboot() {
        let mut m = home();
        m.arrive(WireId(1), &item(1));
        let k = fixture().alice.mailbox;
        let f = fetch(&k, 100);
        assert_eq!(
            m.arrive(WireId(0), &f),
            Arrival::Fetch {
                person: 0,
                command: None,
                removed: false,
            }
        );
        assert_eq!(m.arrive(WireId(0), &f), Arrival::Refused);
        assert_eq!(m.arrive(WireId(0), &fetch(&k, 99)), Arrival::Refused);
        let kept = m.person(0);
        let ring = Box::new(clone_ring(m.ring()));
        let mut m = Mailbox::new(ring, fixture().home.node);
        m.set_person(0, kept);
        assert!(m.is_home());
        assert_eq!(m.newest(), 1);
        assert_eq!(m.arrive(WireId(0), &f), Arrival::Refused);
        assert_eq!(
            m.arrive(WireId(0), &fetch(&k, 101)),
            Arrival::Fetch {
                person: 0,
                command: None,
                removed: false,
            }
        );
    }

    #[test]
    fn a_reboot_between_two_fetches_keeps_the_marks() {
        let mut m = Mailbox::new(Box::new(RamRing::<64>::new()), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=40 {
            m.arrive(WireId(i), &item(i));
        }
        let got = fetch_all(&mut m, 100);
        assert_eq!(numbers(&got), (9..=40).rev().collect::<Vec<_>>());
        assert_eq!(remaining(&got), 8);
        // The round is forgotten at the reboot: the fetch after it
        // confirms nothing, and the round goes again.
        let kept = m.person(0);
        let mut m = Mailbox::new(Box::new(clone_ring(m.ring())), fixture().home.node);
        m.set_person(0, kept);
        assert_eq!(m.newest(), 40);
        let got = fetch_all(&mut m, 101);
        assert_eq!(numbers(&got), (9..=40).rev().collect::<Vec<_>>());
        assert_eq!(remaining(&got), 8);
        let got = fetch_all(&mut m, 102);
        assert_eq!(numbers(&got), (1..=8).rev().collect::<Vec<_>>());
        assert_eq!(remaining(&got), 0);
    }

    /// A reboot ends the round and forgets it: what it had handed over
    /// keeps its marks too, and all of it goes in the next fetch.
    #[test]
    fn a_reboot_in_a_round_forgets_it() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(0));
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(3));
        let kept = m.person(0);
        let mut m = Mailbox::new(Box::new(clone_ring(m.ring())), fixture().home.node);
        m.set_person(0, kept);
        assert!(!m.reply_due());
        assert_eq!(
            numbers(&fetch_saying(&mut m, 101, came(100, &[1]))),
            [3, 2, 1]
        );
    }

    /// A reboot also stops what a round would send on: an item written
    /// after it waits for the next fetch.
    #[test]
    fn a_reboot_ends_the_sending_on() {
        let mut m = home();
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        assert_eq!(drain(&mut m, 100), [Got::Summary(0, 0)]);
        let kept = m.person(0);
        let mut m = Mailbox::new(Box::new(clone_ring(m.ring())), fixture().home.node);
        m.set_person(0, kept);
        m.arrive(WireId(1), &item(1));
        assert!(!m.reply_due());
        assert_eq!(numbers(&fetch_all(&mut m, 101)), [1]);
    }

    /// An item sent on whose reply was lost keeps its mark: the next
    /// fetch, which does not name its place, carries it again.
    #[test]
    fn an_item_sent_on_and_lost_comes_in_the_next_round() {
        let mut m = home();
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        assert_eq!(drain(&mut m, 100), [Got::Summary(0, 0)]);
        m.arrive(WireId(1), &item(1));
        assert_eq!(numbers(&drain(&mut m, 100)), [1]);
        // Only the summary came.
        let got = fetch_saying(&mut m, 101, came(100, &[]));
        assert_eq!(got, [Got::Summary(1, 0), Got::Item(1, opened(1))]);
    }

    /// The next fetch confirms what was sent on by the places it names, as
    /// it confirms the batch: those alone.
    #[test]
    fn an_item_sent_on_is_confirmed_by_the_next_fetch_s_places() {
        let mut m = home();
        for i in 1..=2 {
            m.arrive(WireId(i), &item(i));
        }
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        for i in 3..=4 {
            m.arrive(WireId(i), &item(i));
        }
        // Places 1 to 4: items 2, 1, then 3 and 4 as they were written.
        assert_eq!(numbers(&drain(&mut m, 100)), [2, 1, 3, 4]);
        let got = fetch_saying(&mut m, 101, came(100, &[2, 4]));
        assert_eq!(numbers(&got), [3, 2]);
    }

    /// A fetch taken while a reply of the round before is on its way:
    /// that reply's item, not yet named, goes again in the new round, and
    /// the old reply given back goes in neither.
    #[test]
    fn a_fetch_that_crosses_an_item_in_flight() {
        let mut m = home();
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        assert_eq!(drain(&mut m, 100), [Got::Summary(0, 0)]);
        m.arrive(WireId(1), &item(1));
        let mut out = [0u8; MAX_PAYLOAD];
        let o = m.next(&mut out).unwrap();
        assert_eq!(o.number, 1);
        m.arrive(WireId(0), &fetch_came(&k, 101, came(100, &[])));
        m.given_back(o.msg_id);
        assert_eq!(
            drain(&mut m, 101),
            [Got::Summary(1, 0), Got::Item(1, opened(1))]
        );
        // The old reply then came, late: the phone names round 100, which
        // is not the home's last, and nothing is cleared.
        let got = fetch_saying(&mut m, 102, came(100, &[1]));
        assert_eq!(numbers(&got), [1]);
    }

    /// A fetch not later than the round's, repeated or stale, is refused
    /// and ends nothing: the round goes on sending on.
    #[test]
    fn a_stale_or_repeated_fetch_ends_no_round() {
        let mut m = home();
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        m.arrive(WireId(0), &fetch(&k, 101));
        assert_eq!(drain(&mut m, 101), [Got::Summary(0, 0)]);
        for stale in [100, 101] {
            assert_eq!(m.arrive(WireId(0), &fetch(&k, stale)), Arrival::Refused);
        }
        m.arrive(WireId(1), &item(1));
        assert_eq!(numbers(&drain(&mut m, 101)), [1]);
    }

    /// A round's 32 places used, what is written after waits for the next
    /// fetch, which counts it.
    #[test]
    fn items_past_the_round_s_places_wait_for_the_next_fetch() {
        let mut m = Mailbox::new(Box::new(RamRing::<64>::new()), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=30 {
            m.arrive(WireId(i), &item(i));
        }
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        for i in 31..=35 {
            m.arrive(WireId(i), &item(i));
        }
        let got = drain(&mut m, 100);
        assert_eq!(got[0], Got::Summary(30, 0));
        let want: Vec<u32> = (1..=30).rev().chain([31, 32]).collect();
        assert_eq!(numbers(&got), want);
        let got = fetch_saying(&mut m, 101, all_of(100));
        assert_eq!(numbers(&got), [35, 34, 33]);
    }

    /// An item the ring erases before its reply goes leaves its place
    /// empty: the replies after it keep theirs.
    #[test]
    fn an_item_erased_before_its_reply_leaves_its_place_empty() {
        let mut m = home();
        for i in 1..=20 {
            m.arrive(WireId(i), &item(i));
        }
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        // Item 33 erases the page of 1 to 16, at places 5 to 20; 21 to 32
        // take places 21 to 32, and 33 waits.
        for i in 21..=33 {
            m.arrive(WireId(i), &item(i));
        }
        let mut out = [0u8; MAX_PAYLOAD];
        let mut places = Vec::new();
        while let Some(o) = m.next(&mut out) {
            places.extend(seal::place_of(&out[..o.len]).map(|p| (o.number, p)));
        }
        let want: Vec<(u32, u8)> = (17..=20)
            .rev()
            .zip(1..)
            .chain((21..=32).zip(21..))
            .collect();
        assert_eq!(places, want);
        // Every place named: 1 to 16 confirm nothing; 33 is new.
        let got = fetch_saying(&mut m, 101, all_of(100));
        assert_eq!(numbers(&got), [33]);
    }

    /// Two records with one key, a person's two phones: a link by either
    /// phone ends the round of each, which then sends nothing on and
    /// confirms nothing (spec "Mailbox", What came). Another person's link
    /// ends neither.
    #[test]
    fn a_link_by_a_record_with_the_key_ends_the_round() {
        let bob = Person {
            number: 3,
            tag: Some(b'b'),
            key: HomeKey::Home(fixture().bob.mailbox),
            ..Person::default()
        };
        for linked in [0, 1] {
            let mut m = home();
            m.set_person(
                1,
                Some(Person {
                    number: 2,
                    ..alice()
                }),
            );
            m.set_person(2, Some(bob));
            m.arrive(WireId(1), &item(1));
            let k = fixture().alice.mailbox;
            // The fetch opens under the first record that holds the key.
            assert_eq!(numbers(&fetch_all(&mut m, 100)), [1]);
            m.linked(2);
            m.arrive(WireId(2), &item(2));
            assert_eq!(numbers(&drain(&mut m, 100)), [2], "Bob's link");
            m.linked(linked);
            m.arrive(WireId(3), &item(3));
            assert!(!m.reply_due(), "the link of record {linked}");
            let got = fetch_saying(&mut m, 101, all_of(100));
            assert_eq!(numbers(&got), [3, 2, 1], "the link of record {linked}");
            assert!(m.arrive(WireId(0), &fetch(&k, 99)) == Arrival::Refused);
        }
    }

    /// A fetch under a removed key is answered by its summary alone, and
    /// what is written for the record during its round is not sent on.
    #[test]
    fn a_fetch_under_a_removed_key_sends_nothing_on() {
        let mut m = home();
        m.set_person(
            0,
            Some(Person {
                key: HomeKey::Removed(fixture().alice.mailbox),
                ..alice()
            }),
        );
        m.arrive(WireId(1), &item(1));
        let k = fixture().alice.mailbox;
        assert_eq!(
            m.arrive(WireId(0), &fetch(&k, 100)),
            Arrival::Fetch {
                person: 0,
                command: None,
                removed: true,
            }
        );
        m.arrive(WireId(2), &item(2));
        assert_eq!(drain(&mut m, 100), [Got::Summary(0, 0)]);
    }

    /// Whatever arrives, is given back, forgotten or fetched again, each
    /// place of a round is sealed with one item only, as its nonce is the
    /// round's `sent` and the place; the summary, place 0, with one
    /// summary only.
    #[test]
    fn a_place_is_sealed_with_one_plaintext_a_round() {
        use std::collections::HashMap;
        let k = fixture().alice.mailbox;
        let mut m = Mailbox::new(Box::new(RamRing::<64>::new()), fixture().home.node);
        m.set_person(0, Some(alice()));
        let mut sealed: HashMap<(u32, u8), Vec<u8>> = HashMap::new();
        let (mut round, mut number, mut last) = (100, 0, None);
        let mut x = 7u32;
        let mut out = [0u8; MAX_PAYLOAD];
        for _ in 0..4000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            match (x >> 16) % 8 {
                0 | 1 => {
                    number += 1;
                    m.arrive(WireId(number), &item(number));
                }
                2 | 3 => {
                    if let Some(o) = m.next(&mut out) {
                        let place = seal::place_of(&out[..o.len]).unwrap_or(0);
                        let bytes = out[..o.len].to_vec();
                        let was = sealed.entry((round, place)).or_insert(bytes.clone());
                        assert_eq!(*was, bytes, "round {round} place {place}");
                        last = Some(o.msg_id);
                    }
                }
                4 => {
                    if let Some(id) = last.take() {
                        m.given_back(id);
                    }
                }
                5 => m.linked(0),
                6 => {
                    let p = m.person(0).unwrap();
                    m.set_person(
                        0,
                        Some(Person {
                            tag: Some(b'n'),
                            ..p
                        }),
                    );
                    m.set_person(0, Some(p));
                }
                _ => {
                    round += 1;
                    let named = came(round - 1, &[1, 2, 3, (x >> 8) as u8 % 32 + 1]);
                    m.arrive(WireId(0), &fetch_came(&k, round, named));
                }
            }
        }
        assert!(sealed.len() > 300, "{}", sealed.len());
    }

    /// A fetch clears the items at the places it names of the round
    /// before, and those alone: one whose reply did not come, lost or
    /// given back for no way, keeps its mark and goes in the next round.
    #[test]
    fn a_fetch_clears_only_what_came() {
        let mut m = home();
        for i in 1..=5 {
            m.arrive(WireId(i), &item(i));
        }
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [5, 4, 3, 2, 1]);
        // Places 1 and 3, items 5 and 3, came.
        let got = fetch_saying(&mut m, 101, came(100, &[1, 3]));
        assert_eq!(numbers(&got), [4, 2, 1]);
        // In this round 4, 2 and 1 are at places 1 to 3; a place past the
        // round names no item.
        let got = fetch_saying(&mut m, 102, came(101, &[2, 4, 32]));
        assert_eq!(numbers(&got), [4, 1]);
        assert_eq!(fetch_all(&mut m, 103), [Got::Summary(0, 0)]);
    }

    /// The replies carry their places as ranked when the fetch was taken,
    /// newest first, and every reply of the round keeps its place.
    #[test]
    fn a_reply_s_place_is_its_rank_in_the_round() {
        let mut m = home();
        for i in 1..=4 {
            m.arrive(WireId(i), &item(i));
        }
        m.arrive(WireId(0), &fetch(&fixture().alice.mailbox, 100));
        let mut out = [0u8; MAX_PAYLOAD];
        let mut places = Vec::new();
        while let Some(o) = m.next(&mut out) {
            places.extend(seal::place_of(&out[..o.len]).map(|p| (o.number, p)));
        }
        assert_eq!(places, [(4, 1), (3, 2), (2, 3), (1, 4)]);
    }

    /// Two fetches in flight: the second confirms what had come of the
    /// first, and carries the rest again. A late reply of the first then
    /// confirms nothing for the second's round, as the phone names a round
    /// by the check its replies carry.
    #[test]
    fn a_second_fetch_before_the_first_s_replies_came() {
        let mut m = home();
        for i in 1..=5 {
            m.arrive(WireId(i), &item(i));
        }
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [5, 4, 3, 2, 1]);
        // Of round 100 places 1 and 2 came, then 101 was sent.
        let got = fetch_saying(&mut m, 101, came(100, &[1, 2]));
        assert_eq!(numbers(&got), [3, 2, 1]);
        // None of 101's came; place 3 of 100 came late. The phone names
        // 100, the newest round under which a check held: the home took
        // 101 since, and clears nothing.
        let got = fetch_saying(&mut m, 102, came(100, &[1, 2, 3]));
        assert_eq!(numbers(&got), [3, 2, 1]);
        // 102's came whole.
        assert_eq!(
            fetch_saying(&mut m, 103, came(102, &[1, 2, 3])),
            [Got::Summary(0, 0)]
        );
    }

    /// A fetch lost on its way: the next names the round before it, which
    /// is still the home's last, and confirms it.
    #[test]
    fn a_lost_fetch_loses_nothing() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [3, 2, 1]);
        // 101 never reached the home.
        let got = fetch_saying(&mut m, 102, came(100, &[1, 2, 3]));
        assert_eq!(got, [Got::Summary(0, 0)]);
    }

    /// A fetch naming a round the home no longer knows, an old one or none,
    /// clears nothing: what came goes again, a duplicate, never a loss.
    #[test]
    fn an_old_round_named_clears_nothing() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        fetch_all(&mut m, 100);
        fetch_saying(&mut m, 101, Came::NONE);
        for (round, named) in [(102, 100), (103, 0), (104, 5)] {
            let got = fetch_saying(&mut m, round, all_of(named));
            assert_eq!(numbers(&got), [3, 2, 1], "{round}");
        }
    }

    /// The ring erases its oldest page under a round: places count from
    /// the newest, so every item left keeps its place, and the erased
    /// ones' places name nothing.
    #[test]
    fn the_ring_s_erasure_under_a_round_moves_no_place() {
        let mut m = home();
        for i in 1..=20 {
            m.arrive(WireId(i), &item(i));
        }
        assert_eq!(
            numbers(&fetch_all(&mut m, 100)),
            (1..=20).rev().collect::<Vec<_>>()
        );
        // Item 33 erases the page of 1 to 16.
        for i in 21..=33 {
            m.arrive(WireId(i), &item(i));
        }
        assert_eq!(m.oldest(), 17);
        // Places 1, 2 and 20: items 20, 19 and the erased 1.
        let got = fetch_saying(&mut m, 101, came(100, &[1, 2, 20]));
        let want: Vec<u32> = (21..=33).rev().chain([18, 17]).collect();
        assert_eq!(numbers(&got), want);
    }

    /// A confirmation through Inbox forgets no round: the places keep
    /// their items, and the fetch after it confirms them; an item it
    /// confirmed before its reply went is passed over.
    #[test]
    fn an_inbox_confirmation_forgets_no_round() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [3, 2, 1]);
        assert!(confirm(&mut m, 0, 1));
        assert_eq!(fetch_saying(&mut m, 101, all_of(100)), [Got::Summary(0, 0)]);
        // Items 4 and 5 are sent on in round 101, and read at the node
        // before their replies go.
        for i in 4..=5 {
            m.arrive(WireId(i), &item(i));
        }
        assert!(m.reply_due());
        assert!(confirm(&mut m, 0, 5));
        assert!(drain(&mut m, 101).is_empty());
    }

    /// A round forgotten before its summary went still sends it, as the
    /// node answers each fetch it takes: no item, and as remaining every
    /// item the round would have carried, as the fetch was taken.
    #[test]
    fn a_round_forgotten_before_its_summary_still_sends_it() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        let k = fixture().alice.mailbox;
        assert!(matches!(
            m.arrive(WireId(0), &fetch(&k, 100)),
            Arrival::Fetch { .. }
        ));
        m.linked(0);
        assert_eq!(drain(&mut m, 100), [Got::Summary(0, 3)]);
        assert_eq!(numbers(&fetch_all(&mut m, 101)), [3, 2, 1]);
    }

    /// A summary handed over and then given back goes again though its
    /// round was forgotten meanwhile, as it went: its nonce is the
    /// round's, place 0, and seals one plaintext only. No item follows.
    #[test]
    fn a_forgotten_round_s_summary_given_back_goes_again_as_it_went() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        let mut out = [0u8; MAX_PAYLOAD];
        let o = m.next(&mut out).unwrap();
        let first = out;
        assert_eq!(o.number, 0);
        m.linked(0);
        assert!(!m.reply_due());
        m.given_back(o.msg_id);
        assert_eq!(m.next(&mut out), Some(o));
        assert_eq!(out[..o.len], first[..o.len]);
        assert_eq!(m.next(&mut out), None);
    }

    /// A change to the record's tag, or to its last fetch but by a fetch,
    /// forgets its round; a change to what the mailbox does not read of
    /// the record does not.
    #[test]
    fn a_record_s_change_forgets_its_round() {
        let changes: [fn(Person) -> Person; 3] = [
            |p| Person {
                tag: Some(b'n'),
                ..p
            },
            |p| Person {
                number: p.number + 1,
                ..p
            },
            |p| Person {
                last_fetch: p.last_fetch + 1,
                ..p
            },
        ];
        for (k, change) in changes.into_iter().enumerate() {
            let mut m = home();
            for i in 1..=3 {
                m.arrive(WireId(i), &item(i));
            }
            fetch_all(&mut m, 100);
            let p = m.person(0).unwrap();
            m.set_person(0, Some(change(p)));
            // Back as it was, under its round's `sent`.
            m.set_person(0, Some(p));
            let got = fetch_saying(&mut m, 101, all_of(100));
            assert_eq!(numbers(&got), [3, 2, 1], "change {k}");
        }
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        fetch_all(&mut m, 100);
        let p = m.person(0).unwrap();
        m.set_person(0, Some(Person { owner: true, ..p }));
        assert_eq!(fetch_saying(&mut m, 101, all_of(100)), [Got::Summary(0, 0)]);
    }

    /// The summary counts the round's items and the record's other marked
    /// items, as they stand once what came is cleared.
    #[test]
    fn the_summary_counts_what_stays_marked() {
        let mut m = Mailbox::new(Box::new(RamRing::<64>::new()), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=40 {
            m.arrive(WireId(i), &item(i));
        }
        let got = fetch_all(&mut m, 100);
        assert_eq!(got[0], Got::Summary(32, 8));
        // All but place 5, item 36.
        let all_but = !(1 << 4);
        let got = fetch_saying(
            &mut m,
            101,
            Came {
                round: 100,
                places: all_but,
            },
        );
        assert_eq!(numbers(&got), [36, 8, 7, 6, 5, 4, 3, 2, 1]);
        assert_eq!(remaining(&got), 0);
    }

    /// A key changed ends the round under the old one: its summary alone
    /// goes, under the old key.
    #[test]
    fn a_new_key_ends_the_round() {
        let mut m = home();
        m.arrive(WireId(1), &item(1));
        m.arrive(WireId(0), &fetch(&fixture().alice.mailbox, 100));
        assert!(m.reply_due());
        m.set_person(
            0,
            Some(Person {
                key: HomeKey::None,
                ..alice()
            }),
        );
        assert_eq!(drain(&mut m, 100), [Got::Summary(0, 1)]);
    }

    /// A reply lost on the way is still in the ring: the phone reads it at
    /// home, after the last item it confirmed.
    #[test]
    fn a_lost_reply_s_item_is_still_read_at_home() {
        let mut m = home();
        m.arrive(WireId(0xa1), &item(1));
        m.arrive(WireId(0xa2), &item(2));
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [2, 1]);
        let mut b = [0u8; MAX_PAYLOAD];
        assert_eq!(m.unread(0, &mut b), Some((1, WireId(0xa1), item(1).len())));
        confirm(&mut m, 0, 1);
        assert_eq!(m.unread(0, &mut b), Some((2, WireId(0xa2), item(2).len())));
        assert_eq!(&b[..item(2).len()], item(2).as_slice());
    }

    /// What the phone at the node confirms is not sent to a fetch.
    #[test]
    fn an_item_read_at_home_counts_as_sent() {
        let mut m = home();
        for i in 1..=3 {
            m.arrive(WireId(i), &item(i));
        }
        confirm(&mut m, 0, 1);
        confirm(&mut m, 0, 2);
        assert_eq!(numbers(&fetch_all(&mut m, 100)), [3]);
    }

    fn clone_ring<const N: usize>(r: &RamRing<N>) -> RamRing<N> {
        let mut c = RamRing::<N>::new();
        let mut b = [0u8; 256];
        for s in 0..N as u32 {
            r.read(s, &mut b);
            c.write(s, &b);
        }
        c
    }

    #[test]
    fn the_ring_overwrites_the_oldest() {
        let mut m = home();
        for i in 1..=40 {
            m.arrive(WireId(i), &item(i));
        }
        // 32 slots in two pages: writing item 33 erased the page of 1 to 16.
        assert_eq!(m.oldest(), 17);
        assert_eq!(m.unread_count(0), 24);
        let mut b = [0u8; MAX_PAYLOAD];
        assert_eq!(m.item(16, &mut b), None);
        assert_eq!(m.item(17, &mut b), Some(item(17).len()));
        let got = fetch_all(&mut m, 100);
        assert_eq!(numbers(&got), (17..=40).rev().collect::<Vec<_>>());
        assert_eq!(remaining(&got), 0);
    }

    #[test]
    fn a_reply_given_back_goes_again() {
        let mut m = home();
        m.arrive(WireId(1), &item(1));
        m.arrive(WireId(2), &item(2));
        let k = fixture().alice.mailbox;
        m.arrive(WireId(0), &fetch(&k, 100));
        let mut out = [0u8; MAX_PAYLOAD];
        // The summary first, again first when given back.
        let summary = m.next(&mut out).unwrap();
        assert_eq!(summary.number, 0);
        m.given_back(summary.msg_id);
        assert_eq!(m.next(&mut out), Some(summary));
        let first = m.next(&mut out).unwrap();
        assert_eq!(first.number, 2);
        m.given_back(first.msg_id);
        let again = m.next(&mut out).unwrap();
        assert_eq!(again, first);
        assert_eq!(numbers(&drain(&mut m, 100)), [1]);
        // Nothing new, given back, goes again too.
        m.arrive(WireId(0), &fetch_came(&k, 101, all_of(100)));
        let nothing = m.next(&mut out).unwrap();
        assert_eq!(nothing.number, 0);
        assert_eq!(m.next(&mut out), None);
        m.given_back(nothing.msg_id);
        assert_eq!(m.next(&mut out), Some(nothing));
    }

    /// The phone's Inbox: the oldest item not confirmed, with the ID it
    /// arrived with, the same at every read until it is confirmed.
    #[test]
    fn unread_is_the_oldest_unconfirmed_with_its_arrival_id() {
        let mut m = home();
        m.arrive(WireId(0xa1), &item(1));
        m.arrive(WireId(0xa2), &item(2));
        let mut b = [0u8; MAX_PAYLOAD];
        let first = (1, WireId(0xa1), item(1).len());
        assert_eq!(m.unread(0, &mut b), Some(first));
        assert_eq!(m.unread(0, &mut b), Some(first));
        confirm(&mut m, 0, 1);
        assert_eq!(m.unread(0, &mut b), Some((2, WireId(0xa2), item(2).len())));
        assert_eq!(&b[..item(2).len()], item(2).as_slice());
        confirm(&mut m, 0, 2);
        assert_eq!(m.unread(0, &mut b), None);
    }
}

/// The mailbox on its ring in flash, the board's pages in RAM: what it
/// keeps survives a reboot, and a power cut at any write or erase leaves
/// every item whole or gone.
mod flash_ring {
    use std::vec::Vec;

    use bark_proto::WireId;

    use core::cell::RefCell;

    use super::mailbox::{confirming, find, Reads};
    use crate::flash_ring::{FlashRing, Op, Region, PAGE_LEN};
    use crate::mailbox::{Arrival, Mailbox, Person, Ring, Search, Step};
    use crate::seal::{Came, Fetch};
    use crate::vectors::fixture;
    use crate::MAX_PAYLOAD;
    use bark_link::phones::HomeKey;

    /// The ring's pages.
    const PAGES: u32 = 4;

    /// Flash in RAM, as NOR flash behaves: a write clears bits, an erase
    /// sets a page's.
    #[derive(Clone)]
    struct Ram(Vec<u8>);

    impl Ram {
        fn erased(pages: u32) -> Ram {
            Ram(std::vec![0xff; (pages * PAGE_LEN) as usize])
        }

        /// Do `op`, or as a power cut leaves it: of a write its first
        /// `cut` bytes, of an erase nothing.
        fn apply(&mut self, op: &Op, cut: Option<usize>) {
            match *op {
                // An erase cut short has erased its first bytes alone.
                Op::Erase { offset } => {
                    let o = offset as usize;
                    let n = cut.unwrap_or(PAGE_LEN as usize).min(PAGE_LEN as usize);
                    self.0[o..o + n].fill(0xff);
                }
                Op::Write { offset, .. } => {
                    let d = op.data();
                    let n = cut.unwrap_or(d.len()).min(d.len());
                    for (i, b) in d[..n].iter().enumerate() {
                        self.0[offset as usize + i] &= b;
                    }
                }
            }
        }

        fn open(&self) -> Home<'_> {
            Mailbox::new(FlashRing::open(self), fixture().home.node)
        }

        /// The mark byte of item `n`'s slot, as the flash holds it.
        fn mark(&self, n: u32) -> u8 {
            let s = (n - 1) % (self.0.len() as u32 / 256);
            let at = PAGE_LEN * (s / 16) + (s % 16) * 256 + crate::mailbox::MARK_AT as u32;
            self.0[at as usize]
        }
    }

    impl Region for &Ram {
        fn pages(&self) -> u32 {
            self.0.len() as u32 / PAGE_LEN
        }
        fn read(&self, offset: u32, out: &mut [u8]) {
            let o = offset as usize;
            out.copy_from_slice(&self.0[o..o + out.len()]);
        }
    }

    type Home<'a> = Mailbox<FlashRing<&'a Ram>>;

    /// Flash in RAM that the mailbox reading it sees written as its ops
    /// are done ([`done`]).
    impl Region for &RefCell<Ram> {
        fn pages(&self) -> u32 {
            self.borrow().0.len() as u32 / PAGE_LEN
        }
        fn read(&self, offset: u32, out: &mut [u8]) {
            let o = offset as usize;
            out.copy_from_slice(&self.borrow().0[o..o + out.len()]);
        }
    }

    /// The ops `m` queued, done on `flash` and given back in order.
    fn done(m: &mut Mailbox<FlashRing<&RefCell<Ram>>>, flash: &RefCell<Ram>) -> Vec<Op> {
        let ops = take_ops(m);
        for op in &ops {
            flash.borrow_mut().apply(op, None);
        }
        ops
    }

    /// A boxed payload for Alice's tag, `t`, numbered `i`.
    fn item(i: u32) -> Vec<u8> {
        let mut b = std::format!("item {i}").into_bytes();
        b[0] = crate::seal::Form::Boxed.format();
        b
    }

    fn fetch(sent: u32) -> crate::seal::FetchPayload {
        fetch_came(sent, Came::NONE)
    }

    /// A fetch that says `came` of an earlier round.
    fn fetch_came(sent: u32, came: Came) -> crate::seal::FetchPayload {
        Fetch {
            sent,
            address: fixture().away,
            recipient: 9,
            came,
            command: None,
        }
        .seal(&fixture().alice.mailbox, fixture().home.node, 7)
    }

    /// Every place of round `round`.
    fn all_of(round: u32) -> Came {
        Came {
            round,
            places: u32::MAX,
        }
    }

    fn alice() -> Person {
        Person {
            number: 1,
            tag: Some(b't'),
            key: HomeKey::Home(fixture().alice.mailbox),
            ..Person::default()
        }
    }

    /// The ops the mailbox has queued, taken from it in order, each done
    /// as the flash took it, so that marks waiting for room follow.
    fn take_ops<G: Region>(m: &mut Mailbox<FlashRing<G>>) -> Vec<Op> {
        let mut q = Vec::new();
        while let Some(op) = m.ring().op() {
            q.push(op);
            m.op_done(true);
        }
        assert_eq!(m.ring().lost(), 0);
        q
    }

    /// Boot a mailbox from `flash` with Alice as `person` left her, do
    /// `f`, do every op it queued, and give back what Alice's record keeps.
    fn step(flash: &mut Ram, person: Person, f: impl FnOnce(&mut Home<'_>)) -> Person {
        let view = flash.clone();
        let mut m = view.open();
        m.set_person(0, Some(person));
        f(&mut m);
        let kept = m.person(0).unwrap();
        for op in take_ops(&mut m) {
            flash.apply(&op, None);
        }
        kept
    }

    /// Alice's phone confirms item `n`, every op the queue holds when the
    /// confirmation waits taken into `ops`, as the firmware's writer does
    /// them meanwhile. Whether her place moved.
    fn confirm_here<G: Region>(m: &mut Mailbox<FlashRing<G>>, n: u32, ops: &mut Vec<Op>) -> bool {
        let Some(mut c) = confirming(m, 0, n) else {
            return false;
        };
        loop {
            match m.clear(&mut c) {
                Step::Done(()) => return m.confirm_read(c),
                Step::Going => {}
                Step::Waiting => ops.extend(take_ops(m)),
            }
        }
    }

    /// As [`step`], Alice's phone confirming item `n`: the queue drained
    /// whenever it has no room for a mark, as the firmware's writer drains
    /// it meanwhile.
    fn confirm_in_steps(flash: &mut Ram, person: Person, n: u32) -> Person {
        let view = flash.clone();
        let mut m = view.open();
        m.set_person(0, Some(person));
        let mut c = confirming(&m, 0, n).unwrap();
        let mut ops = Vec::new();
        loop {
            match m.clear(&mut c) {
                Step::Done(()) => break,
                Step::Going => {}
                Step::Waiting => ops.extend(take_ops(&mut m)),
            }
        }
        assert!(m.confirm_read(c));
        ops.extend(take_ops(&mut m));
        for op in &ops {
            flash.apply(op, None);
        }
        m.person(0).unwrap()
    }

    #[test]
    fn items_survive_a_reboot() {
        let mut flash = Ram::erased(PAGES);
        let mut alice = alice();
        for i in 1..=70 {
            alice = step(&mut flash, alice, |m| {
                assert_eq!(m.arrive(WireId(i), &item(i)), Arrival::Kept(i))
            });
        }
        alice = step(&mut flash, alice, |m| {
            assert_eq!(
                m.arrive(WireId(0), &fetch(100)),
                Arrival::Fetch {
                    person: 0,
                    command: None,
                    removed: false,
                }
            )
        });
        alice = confirm_in_steps(&mut flash, alice, 60);
        let mut m = flash.open();
        m.set_person(0, Some(alice));
        assert_eq!(m.newest(), 70);
        // Four pages of 16: item 65 erased the page of 1 to 16.
        assert_eq!(m.oldest(), 17);
        let mut b = [0u8; MAX_PAYLOAD];
        assert_eq!(m.item(17, &mut b), Some(item(17).len()));
        assert_eq!(&b[..item(17).len()], item(17).as_slice());
        assert_eq!(
            m.unread(0, &mut b).map(|u| (u.0, u.1)),
            Some((61, WireId(61)))
        );
        assert_eq!(m.unread_count(0), 10);
        assert_eq!(
            m.arrive(WireId(0), &fetch(100)),
            Arrival::Refused,
            "replayed"
        );
    }

    /// An item shows to a phone only once its slot is written: until then
    /// it cannot be confirmed, nor a guest's number pass it, so a reboot
    /// that loses its slot gives its number to the next item, which the
    /// phone and the guest then read, rather than skip as read.
    #[test]
    fn an_item_shows_once_its_slot_is_written() {
        let mut flash = Ram::erased(PAGES);
        let mut alice = alice();
        alice.tag = Some(b'm');
        let mine = |i: u32| {
            let mut p = item(i);
            p[crate::seal::RECIPIENT_AT] = b'm';
            p
        };
        // Item 1 kept, its slot still queued, and the node reboots.
        let view = flash.clone();
        let mut m = view.open();
        m.set_person(0, Some(alice));
        assert_eq!(m.arrive(WireId(1), &mine(1)), Arrival::Kept(1));
        assert_eq!(m.unread_head(0), None);
        assert_eq!(m.unread_count(0), 0);
        assert_eq!(find(&m, Search::new(b'm', 0, None)), None);
        assert_eq!(find(&m, Search::new(b'm', 0, Some(WireId(1)))), None);
        assert_eq!(confirming(&m, 0, 1), None);
        assert_eq!(m.person(0).unwrap().read, 0);
        // After the reboot the next item takes number 1, and shows once
        // written.
        alice = step(&mut flash, alice, |m| {
            assert_eq!(m.arrive(WireId(2), &mine(2)), Arrival::Kept(1));
            assert_eq!(m.unread_head(0), None);
        });
        // One written and one queued: the queued one waits.
        alice = step(&mut flash, alice, |m| {
            assert_eq!(m.unread_head(0), Some((1, WireId(2))));
            assert_eq!(find(m, Search::new(b'm', 0, None)), Some(1));
            assert_eq!(m.arrive(WireId(3), &mine(3)), Arrival::Kept(2));
            assert_eq!(m.unread_count(0), 1);
            assert_eq!(find(m, Search::new(b'm', 1, None)), None);
            assert_eq!(find(m, Search::new(b'm', 0, Some(WireId(3)))), None);
        });
        step(&mut flash, alice, |m| {
            assert_eq!(m.unread_count(0), 2);
            assert!(confirm_here(m, 2, &mut Vec::new()));
        });
    }

    /// Items a page away from their place, as a ring laid out otherwise
    /// before leaves them, are not taken for items, and new ones are kept
    /// whole from the first slot.
    #[test]
    fn items_out_of_place_are_ignored() {
        let mut flash = Ram::erased(PAGES);
        for i in 1..=20 {
            step(&mut flash, alice(), |m| {
                m.arrive(WireId(i), &item(i));
            });
        }
        flash.0.rotate_right(PAGE_LEN as usize);
        let m = flash.open();
        assert_eq!(m.newest(), 0);
        let mut kept = flash.clone();
        for i in 1..=3 {
            step(&mut kept, alice(), |m| {
                assert_eq!(m.arrive(WireId(i), &item(i)), Arrival::Kept(i))
            });
        }
        let m = kept.open();
        assert_eq!((m.oldest(), m.newest()), (1, 3));
        let mut b = [0u8; MAX_PAYLOAD];
        assert_eq!(m.item(3, &mut b), Some(item(3).len()));
    }

    /// A power cut at every op of a run, at every eighth byte of a
    /// write: the mailbox comes back with every item it reads whole and
    /// right, and no number above what was kept.
    #[test]
    fn a_cut_anywhere_leaves_items_whole_or_gone() {
        // The run: 100 items, so that the ring wraps, a fetch, a read
        // confirmed; one mailbox throughout, its ops collected in order.
        let mut all: Vec<Op> = Vec::new();
        let view = RefCell::new(Ram::erased(PAGES));
        let mut m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=100 {
            assert_eq!(m.arrive(WireId(i), &item(i)), Arrival::Kept(i));
            all.extend(done(&mut m, &view));
        }
        m.arrive(WireId(0), &fetch(100));
        let mut out = [0u8; MAX_PAYLOAD];
        while m.next(&mut out).is_some() {
            all.extend(done(&mut m, &view));
        }
        let mut c = confirming(&m, 0, 80).unwrap();
        loop {
            match m.clear(&mut c) {
                Step::Done(()) => break,
                _ => all.extend(done(&mut m, &view)),
            }
        }
        assert!(m.confirm_read(c));
        all.extend(done(&mut m, &view));
        let alice = m.person(0).unwrap();
        let mut flash = Ram::erased(PAGES);
        let mut cuts = 0;
        for (k, op) in all.iter().enumerate() {
            let points: Vec<usize> = match op {
                Op::Erase { .. } => (0..PAGE_LEN as usize).step_by(1024).collect(),
                Op::Write { .. } => (0..op.data().len()).step_by(8).collect(),
            };
            for cut in points {
                let mut f = flash.clone();
                f.apply(op, Some(cut));
                cuts += 1;
                let ctx = std::format!("op {k} {op:?} cut {cut}");
                let mut m = f.open();
                let mut b = [0u8; MAX_PAYLOAD];
                for n in 1..=m.newest() {
                    if let Some(l) = m.item(n, &mut b) {
                        assert_eq!(&b[..l], item(n).as_slice(), "{ctx}");
                    }
                }
                assert!(m.newest() <= 100, "{ctx}");
                // Every answer of the index, against reading every item.
                let person = Person {
                    read: 0,
                    last_fetch: 0,
                    ..alice
                };
                m.set_person(0, Some(person));
                let held: Vec<u32> = (1..=m.newest())
                    .filter(|&n| m.item(n, &mut b).is_some())
                    .collect();
                let gone = m.newest().saturating_sub(PAGES * 16);
                assert!(held.iter().all(|&n| n > gone), "{ctx}");
                assert_eq!(m.oldest(), held.first().copied().unwrap_or(0), "{ctx}");
                assert_eq!(m.unread_count(0), held.len() as u32, "{ctx}");
                assert_eq!(
                    m.unread_head(0).map(|h| h.0),
                    held.first().copied(),
                    "{ctx}"
                );
                for &n in &held {
                    assert!(m.holds(n), "{ctx} {n}");
                }
                let unsent = held.iter().filter(|&&n| f.mark(n) & 1 != 0).count() as u32;
                m.arrive(WireId(0), &fetch(200));
                let o = m.next(&mut out).expect("the summary");
                let sum = crate::seal::open_summary(&fixture().alice.mailbox, 200, &out[..o.len])
                    .expect("a summary");
                let (items, rest) = (u32::from(sum.items), u32::from(sum.remaining));
                assert_eq!(items + rest, unsent, "{ctx}");
            }
            flash.apply(op, None);
        }
        assert!(cuts > 1000, "{cuts}");
        let mut m = flash.open();
        m.set_person(0, Some(alice));
        assert_eq!((m.newest(), m.unread_count(0)), (100, 20));
    }

    /// A guest's item cut short by a power cut is not read; written whole,
    /// it is read after the reboot, by the number the guest keeps.
    #[test]
    fn a_cut_between_a_guest_s_write_and_its_read() {
        let payload = std::vec![crate::seal::Form::Boxed.format(), 5, 1, 2, 3];
        let view = Ram::erased(PAGES);
        let mut m = view.open();
        assert_eq!(m.arrive(WireId(1), &payload), Arrival::Kept(1));
        let ops = take_ops(&mut m);
        let write = ops
            .iter()
            .position(|o| matches!(o, Op::Write { .. }))
            .expect("the slot's write");
        let mut b = [0u8; MAX_PAYLOAD];
        for cut in (0..ops[write].data().len()).step_by(8) {
            let mut f = Ram::erased(PAGES);
            for op in &ops[..write] {
                f.apply(op, None);
            }
            f.apply(&ops[write], Some(cut));
            let m = f.open();
            assert_eq!(find(&m, Search::new(5, 0, None)), None, "cut {cut}");
            let by_id = Search::new(5, 0, Some(WireId(1)));
            assert_eq!(find(&m, by_id), None, "cut {cut}");
        }
        let mut f = Ram::erased(PAGES);
        for op in &ops {
            f.apply(op, None);
        }
        let m = f.open();
        assert_eq!(find(&m, Search::new(5, 0, None)), Some(1));
        assert_eq!(find(&m, Search::new(5, 0, Some(WireId(1)))), Some(1));
        assert_eq!(m.message(1, &mut b), Some((WireId(1), payload.len())));
        assert_eq!(&b[..payload.len()], &payload[..]);
        assert_eq!(find(&m, Search::new(5, 1, None)), None);
    }

    /// A mark is a write of one byte over a written slot, a bit cleared:
    /// it is kept across a reboot, and the item stays whole.
    #[test]
    fn marks_survive_a_reboot_in_flash() {
        let mut flash = Ram::erased(PAGES);
        let mut alice = alice();
        for i in 1..=40 {
            alice = step(&mut flash, alice, |m| {
                m.arrive(WireId(i), &item(i));
            });
        }
        let view = flash.clone();
        let mut m = view.open();
        m.set_person(0, Some(alice));
        assert_eq!(
            m.arrive(WireId(0), &fetch(100)),
            Arrival::Fetch {
                person: 0,
                command: None,
                removed: false,
            }
        );
        let mut out = [0u8; MAX_PAYLOAD];
        let mut sent = Vec::new();
        while let Some(o) = m.next(&mut out) {
            sent.extend((o.number != 0).then_some(o.number));
        }
        assert_eq!(sent, (9..=40).rev().collect::<Vec<_>>());
        assert!(m.ring().idle(), "a reply marks nothing");
        // The next fetch confirms them all: a mark each, as the queue has
        // room beside an arrival's two ops.
        m.arrive(WireId(0), &fetch_came(101, all_of(100)));
        assert_eq!(m.ring().free(), crate::mailbox::ARRIVAL_OPS);
        let ops = take_ops(&mut m);
        assert_eq!(ops.len(), 32);
        // Each the byte as the index holds it: Alice's bit cleared.
        assert!(ops.iter().all(|o| o.data() == [0]));
        let alice = m.person(0).unwrap();
        for op in &ops {
            flash.apply(op, None);
        }
        let mut m = flash.open();
        m.set_person(0, Some(alice));
        let mut b = [0u8; MAX_PAYLOAD];
        assert_eq!(m.item(40, &mut b), Some(item(40).len()));
        assert_eq!(&b[..item(40).len()], item(40).as_slice());
        m.arrive(WireId(0), &fetch(102));
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(0));
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(8));
    }

    /// A confirmation's marks not yet written when the node reboots: the
    /// round they were of is forgotten, and their items go again, a
    /// duplicate, never a loss. The index takes them at once, so the
    /// round after the confirmation leaves them out.
    #[test]
    fn a_confirmation_s_marks_cut_by_a_reboot_go_again() {
        let mut flash = Ram::erased(PAGES);
        let mut alice = alice();
        for i in 1..=10 {
            alice = step(&mut flash, alice, |m| {
                m.arrive(WireId(i), &item(i));
            });
        }
        let view = flash.clone();
        let mut m = view.open();
        m.set_person(0, Some(alice));
        m.arrive(WireId(0), &fetch(100));
        let mut out = [0u8; MAX_PAYLOAD];
        while m.next(&mut out).is_some() {}
        m.arrive(WireId(0), &fetch_came(101, all_of(100)));
        let mut sent = Vec::new();
        while let Some(o) = m.next(&mut out) {
            sent.push(o.number);
        }
        assert_eq!(sent, [0], "the index took every mark");
        // Two of the ten written before the power went.
        let alice = m.person(0).unwrap();
        for op in take_ops(&mut m).iter().take(2) {
            flash.apply(op, None);
        }
        let mut m = flash.open();
        m.set_person(0, Some(alice));
        m.arrive(WireId(0), &fetch_came(102, all_of(101)));
        let mut sent = Vec::new();
        while let Some(o) = m.next(&mut out) {
            sent.extend((o.number != 0).then_some(o.number));
        }
        // The marks go to the flash by slot, the oldest items' first.
        assert_eq!(sent, (3..=10).rev().collect::<Vec<_>>());
    }

    #[test]
    fn a_mark_queued_is_read_through_the_queue() {
        let mut flash = Ram::erased(PAGES);
        step(&mut flash, alice(), |m| {
            m.arrive(WireId(1), &item(1));
            m.arrive(WireId(2), &item(2));
        });
        let mut m = flash.open();
        m.set_person(0, Some(alice()));
        let mut c = confirming(&m, 0, 1).unwrap();
        assert_eq!(m.clear(&mut c), Step::Going);
        // Its mark is queued, and the confirmation waits for it.
        assert_eq!(m.clear(&mut c), Step::Waiting);
        assert!(!m.ring().idle());
        m.arrive(WireId(0), &fetch(100));
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(0));
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(2));
        assert_eq!(m.next(&mut out), None);
    }

    /// A confirmation's marks wait while the queue has no more room than
    /// an arrival's erase and write, which stay free for it: no op is ever
    /// dropped. The place moves only once the last mark is on the flash.
    /// A reply writes nothing, and goes; the confirmation ends no round.
    #[test]
    fn marks_leave_an_arrival_its_room() {
        let mut flash = Ram::erased(PAGES);
        for i in 1..=16 {
            step(&mut flash, alice(), |m| {
                assert_eq!(m.arrive(WireId(i), &item(i)), Arrival::Kept(i));
            });
        }
        let mut m = flash.open();
        m.set_person(0, Some(alice()));
        let mut c = confirming(&m, 0, 5).unwrap();
        for _ in 0..4 {
            assert_eq!(m.clear(&mut c), Step::Going);
        }
        // Four marks queued, two free: the arrival's.
        assert_eq!(m.clear(&mut c), Step::Waiting);
        m.arrive(WireId(0), &fetch(100));
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(0));
        assert_eq!(
            m.next(&mut out).map(|o| o.number),
            Some(16),
            "a reply writes nothing"
        );
        // Item 17 begins a page: its erase and write take the two.
        assert_eq!(m.arrive(WireId(17), &item(17)), Arrival::Kept(17));
        assert_eq!(m.ring().free(), 0);
        assert_eq!(m.arrive(WireId(18), &item(18)), Arrival::Busy);
        assert_eq!(m.clear(&mut c), Step::Waiting);
        assert!(!m.confirm_read(c));
        let mut done = 0;
        loop {
            match m.clear(&mut c) {
                Step::Done(()) => break,
                Step::Going => {}
                Step::Waiting => done += take_ops(&mut m).len(),
            }
        }
        assert!(m.confirm_read(c));
        // The five items' marks and item 17's erase and write.
        assert_eq!(done, 5 + crate::mailbox::ARRIVAL_OPS);
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(15));
        assert_eq!(m.ring().lost(), 0);
    }

    /// A slot's write the flash did not take: the item is not held, so
    /// that the node does not confirm it to the core, and stops the
    /// mailbox (`bark_node::app`); its slot is passed over until its page
    /// is erased; the counts never had it. The mailbox itself takes the
    /// item again, as the next boot's may.
    #[test]
    fn a_failed_write_is_no_item_and_its_slot_is_passed_over() {
        let view = RefCell::new(Ram::erased(PAGES));
        let mut m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        m.set_person(0, Some(alice()));
        m.arrive(WireId(1), &item(1));
        done(&mut m, &view);
        assert_eq!(m.arrive(WireId(2), &item(2)), Arrival::Kept(2));
        // Half of it reaches the flash, and reads back wrong.
        let op = m.ring().op().unwrap();
        view.borrow_mut().apply(&op, Some(100));
        m.op_done(false);
        assert!(!m.holds(2));
        assert_eq!((m.newest(), m.unread_count(0)), (1, 1));
        // Arriving again, it takes the next slot, and the mailbox agrees
        // with one built from the flash.
        assert_eq!(m.arrive(WireId(2), &item(2)), Arrival::Kept(3));
        done(&mut m, &view);
        assert!(m.holds(3));
        let again = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        assert_eq!((again.newest(), again.oldest()), (3, 1));
        assert!(!again.holds(2));
        assert_eq!(m.unread_count(0), 2);
    }

    /// An item sent on whose write then fails is no item: its place sends
    /// nothing again, and the round goes on at the next place with the
    /// item as it arrives again, under the next number.
    #[test]
    fn a_failed_write_leaves_its_place_empty() {
        let view = RefCell::new(Ram::erased(PAGES));
        let mut m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        m.set_person(0, Some(alice()));
        m.arrive(WireId(1), &item(1));
        done(&mut m, &view);
        m.arrive(WireId(0), &fetch(100));
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(0));
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(1));
        assert_eq!(m.arrive(WireId(2), &item(2)), Arrival::Kept(2));
        let op = m.ring().op().unwrap();
        view.borrow_mut().apply(&op, Some(100));
        m.op_done(false);
        assert_eq!(m.next(&mut out), None);
        assert_eq!(m.arrive(WireId(2), &item(2)), Arrival::Kept(3));
        let o = m.next(&mut out).unwrap();
        assert_eq!(
            (o.number, crate::seal::place_of(&out[..o.len])),
            (3, Some(3))
        );
    }

    /// A mailbox stopped for a failed write takes no more for the boot
    /// and is nobody's home, though a person's key stays and its ring is
    /// read as before; the next boot's takes again (spec "Phone link",
    /// Home; "Receiving DATA").
    #[test]
    fn a_stopped_mailbox_takes_none_and_is_nobodys_home() {
        let view = RefCell::new(Ram::erased(PAGES));
        let mut m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        m.set_person(0, Some(alice()));
        m.arrive(WireId(1), &item(1));
        done(&mut m, &view);
        assert!(m.takes() && m.is_home());
        m.stop();
        assert!(!m.takes() && !m.is_home());
        assert!(m.person(0).is_some_and(|p| p.key.home().is_some()));
        assert!(m.holds(1));
        assert_eq!(m.unread_count(0), 1);
        let mut again = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        again.set_person(0, Some(alice()));
        assert!(again.takes() && again.is_home());
    }

    /// A page whose erase failed is read again from the flash: its items
    /// are back, and the item to begin it is not written over them.
    #[test]
    fn a_failed_erase_reads_its_page_again() {
        let view = RefCell::new(Ram::erased(PAGES));
        let mut m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=64 {
            m.arrive(WireId(i), &item(i));
            done(&mut m, &view);
        }
        assert_eq!(m.arrive(WireId(65), &item(65)), Arrival::Kept(65));
        assert_eq!(m.oldest(), 17);
        assert_eq!(m.ring().queued().count(), 2);
        m.op_done(false);
        assert!(m.ring().idle(), "the item's write is dropped");
        assert_eq!(m.arrive(WireId(65), &item(65)), Arrival::Busy);
        assert_eq!(m.counts(), None);
        while m.relearn() {}
        assert_eq!((m.newest(), m.oldest()), (64, 1));
        assert_eq!(m.unread_count(0), 64);
        assert_eq!(m.arrive(WireId(65), &item(65)), Arrival::Kept(65));
        done(&mut m, &view);
        assert_eq!((m.oldest(), m.unread_count(0)), (17, 49));
    }

    /// An item sent on, its page's erase then failing, is no item, and the
    /// next takes its number: the place it was handed over at, which the
    /// next fetch names, confirms nothing, so the new item is not lost.
    #[test]
    fn a_failed_erase_s_item_leaves_its_place_empty() {
        let view = RefCell::new(Ram::erased(PAGES));
        let mut m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        m.set_person(0, Some(alice()));
        for i in 1..=16 {
            m.arrive(WireId(i), &item(i));
            done(&mut m, &view);
        }
        m.arrive(WireId(0), &fetch(100));
        let mut out = [0u8; MAX_PAYLOAD];
        for _ in 0..=16 {
            m.next(&mut out).unwrap();
        }
        // Item 17 begins a page; it is sent on, read through the queue.
        assert_eq!(m.arrive(WireId(17), &item(17)), Arrival::Kept(17));
        assert_eq!(m.next(&mut out).map(|o| o.number), Some(17));
        m.op_done(false);
        while m.relearn() {}
        let mut other = item(18);
        other[2] = b'X';
        assert_eq!(m.arrive(WireId(18), &other), Arrival::Kept(17));
        done(&mut m, &view);
        let got = fetch_came(
            101,
            Came {
                round: 100,
                places: u32::MAX >> 15,
            },
        );
        assert!(matches!(m.arrive(WireId(0), &got), Arrival::Fetch { .. }));
        let numbers: Vec<u32> = std::iter::from_fn(|| m.next(&mut out))
            .map(|o| o.number)
            .collect();
        assert_eq!(numbers, [0, 17]);
    }

    /// No place of a round is ever sealed with two plaintexts, as its
    /// nonce is the round's and the place's: through arrivals, replies
    /// and replies given back, fetches new, repeated and stale, links,
    /// flash operations that fail, and reboots, after which the record
    /// keeps its last fetch and the rounds are gone. The mailbox alone, as
    /// a node would stop it at a failed item.
    #[test]
    fn a_place_is_sealed_with_one_plaintext_through_failures_and_reboots() {
        use std::collections::HashMap;
        let view = RefCell::new(Ram::erased(PAGES));
        let mut m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        m.set_person(0, Some(alice()));
        let mut sealed: HashMap<(u32, u8), Vec<u8>> = HashMap::new();
        let (mut round, mut number, mut last) = (100u32, 0u32, None);
        let (mut x, mut out) = (11u32, [0u8; MAX_PAYLOAD]);
        let (mut reboots, mut failures, mut stale) = (0, 0, 0);
        for _ in 0..6000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let r = x >> 16;
            match r % 16 {
                0..=2 => {
                    number += 1;
                    m.arrive(WireId(number), &item(number));
                }
                3..=5 => {
                    if let Some(o) = m.next(&mut out) {
                        let place = crate::seal::place_of(&out[..o.len]).unwrap_or(0);
                        let sent = m.person(0).unwrap().last_fetch;
                        let bytes = out[..o.len].to_vec();
                        let was = sealed.entry((sent, place)).or_insert(bytes.clone());
                        assert_eq!(*was, bytes, "round {sent} place {place}");
                        last = Some(o.msg_id);
                    }
                }
                6 => {
                    if let Some(id) = last.take() {
                        m.given_back(id);
                    }
                }
                7..=9 => {
                    if let Some(op) = m.ring().op() {
                        view.borrow_mut().apply(&op, None);
                        m.op_done(true);
                    }
                }
                10 => {
                    // The flash takes part of it, and reads back wrong.
                    if let Some(op) = m.ring().op() {
                        view.borrow_mut().apply(&op, Some(100));
                        m.op_done(false);
                        while m.relearn() {}
                        failures += 1;
                    }
                }
                11 => {
                    // A reset: what the queue held is lost.
                    let p = m.person(0);
                    m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
                    m.set_person(0, p);
                    last = None;
                    reboots += 1;
                }
                12 => m.linked(0),
                13 => {
                    // A fetch repeated, or one older than the last.
                    let sent = round - (r >> 4) % 3;
                    m.arrive(WireId(0), &fetch_came(sent, all_of(sent - 1)));
                    stale += 1;
                }
                _ => {
                    round += 1;
                    let places = (r >> 4) | 1;
                    let named = Came {
                        round: round - 1,
                        places,
                    };
                    m.arrive(WireId(0), &fetch_came(round, named));
                }
            }
        }
        assert!(sealed.len() > 300, "{}", sealed.len());
        assert!(reboots > 100 && failures > 100 && stale > 100);
    }

    /// A record without a tag has no count to make: counting every record
    /// ends.
    #[test]
    fn counts_end_with_a_record_without_a_tag() {
        let view = RefCell::new(Ram::erased(PAGES));
        let mut m = Mailbox::new(FlashRing::open(&view), fixture().home.node);
        m.set_person(0, Some(alice()));
        m.set_person(
            1,
            Some(Person {
                tag: None,
                number: 2,
                ..alice()
            }),
        );
        m.arrive(WireId(1), &item(1));
        done(&mut m, &view);
        assert_eq!(m.counts(), None, "one record counted a call");
        assert_eq!(m.counts().map(|c| c[..2].to_vec()), Some(std::vec![1, 0]));
    }

    #[test]
    fn reads_see_what_is_queued() {
        let flash = Ram::erased(PAGES);
        let mut m = flash.open();
        m.arrive(WireId(1), &item(1));
        assert!(!m.ring().idle());
        let mut b = [0u8; MAX_PAYLOAD];
        assert_eq!(m.item(1, &mut b), Some(item(1).len()));
    }
}

/// The owner's commands, on a fetch, run on the node's records, answered
/// in the summary (spec "Mailbox", The owner's commands).
mod commands {
    use std::vec::Vec;

    use bark_link::phones::{HomeKey, Keys, Name, Phones, RECORDS};
    use bark_proto::WireId;

    use crate::command::{self, Code, Command, Outcome, Summary};
    use crate::mailbox::{Arrival, Mailbox, Person, RamRing};
    use crate::seal::{self, Fetch, Form};
    use crate::vectors::fixture;
    use crate::{Error, MAX_PAYLOAD};

    type Home = Mailbox<RamRing<32>>;

    fn bond(n: u8) -> Keys {
        Keys {
            kind: 1,
            addr: [n, 2, 3, 4, 5, 0xc6],
            irk: None,
            ltk: [n; 16],
            seen: 1,
            service_changed: false,
        }
    }

    /// A node whose records are Alice's, the owner, paired, at place 0,
    /// and Bob's, paired and homed, at place 1.
    fn node() -> (Home, Phones) {
        let f = fixture();
        let mut p = Phones::EMPTY;
        p.pair(bond(1), 0).unwrap();
        p.set_recipient(0, 0x11, Name::new(b"Alice").unwrap());
        p.set_home(0, Some(f.alice.mailbox), 0);
        p.pair(bond(2), 0).unwrap();
        p.set_recipient(1, 0x22, Name::new(b"Bob").unwrap());
        p.set_home(1, Some(f.bob.mailbox), 0);
        let mut m = Mailbox::new(RamRing::new(), f.home.node);
        for i in 0..RECORDS {
            m.set_person(i, p.get(i).map(Person::of));
        }
        (m, p)
    }

    fn fetch(key: &[u8; 32], sent: u32, command: Option<Command>) -> seal::FetchPayload {
        Fetch {
            sent,
            address: fixture().away,
            recipient: 9,
            came: seal::Came::NONE,
            command,
        }
        .seal(key, fixture().home.node, 7)
    }

    /// The fetch arrives, its command runs on the records, and the
    /// summary and the items come out, opened under `key`.
    fn ask(
        m: &mut Home,
        p: &mut Phones,
        key: &[u8; 32],
        sent: u32,
        c: Option<Command>,
    ) -> (Summary, usize) {
        let Arrival::Fetch {
            person, command, ..
        } = m.arrive(WireId(sent), &fetch(key, sent, c))
        else {
            panic!("the fetch is taken");
        };
        assert_eq!(command, c);
        command::obey(m, p, person, command, 300, 0);
        drain(m, key, sent)
    }

    /// The round's summary and its count of items, opened under `key`.
    fn drain(m: &mut Home, key: &[u8; 32], sent: u32) -> (Summary, usize) {
        let mut out = [0u8; MAX_PAYLOAD];
        let mut summary = None;
        let mut items = 0;
        while let Some(o) = m.next(&mut out) {
            match Form::of(&out[..o.len]) {
                Ok(Form::Summary) => {
                    assert!(summary.is_none() && items == 0, "the summary first");
                    summary = Some(seal::open_summary(key, sent, &out[..o.len]).unwrap());
                }
                _ => items += 1,
            }
        }
        (summary.expect("a summary"), items)
    }

    fn done(code: Code) -> Option<Outcome> {
        Some(Outcome::Done(code))
    }

    #[test]
    fn a_command_is_read_whole_or_not_at_all() {
        let mut b = [0u8; Command::MAX_LEN];
        let add = Command::Add {
            key: [7; 32],
            tag: 0x42,
            name: Name::new("Åsa".as_bytes()).unwrap(),
        };
        for c in [
            add,
            Command::Remove(0x0102),
            Command::List,
            Command::HandOver(9),
            Command::Leave,
        ] {
            let n = c.encode(&mut b);
            assert_eq!(Command::decode(&b[..n]), Ok(c));
        }
        let n = add.encode(&mut b);
        assert_eq!((n, b[0], b[33]), (38, 1, 0x42));
        let n = Command::Remove(0x0102).encode(&mut b);
        assert_eq!(&b[..n], &[2, 1, 2]);
        for bad in [
            &[][..],
            &[0],
            &[6],
            &[2, 1],
            &[2, 1, 2, 3],
            &[3, 0],
            &[5, 0],
            &[1; 33],
        ] {
            assert_eq!(Command::decode(bad), Err(Error::Malformed), "{bad:?}");
        }
        // A name that is not UTF-8, or longer than a card's.
        let mut bad = [1u8; 2 + 32 + 33];
        assert_eq!(
            Command::decode(&bad[..35]),
            Ok(Command::Add {
                key: [1; 32],
                tag: 1,
                name: Name::new(&[1]).unwrap()
            })
        );
        bad[34] = 0xff;
        assert_eq!(Command::decode(&bad[..35]), Err(Error::Malformed));
        bad[34] = b'a';
        assert_eq!(Command::decode(&bad), Err(Error::Malformed));
    }

    /// A fetch with a command opens as one without; one whose command the
    /// node does not read opens as nothing.
    #[test]
    fn a_fetch_carries_its_command_under_its_proof() {
        let f = fixture();
        let c = Some(Command::HandOver(3));
        let p = fetch(&f.alice.mailbox, 5, c);
        assert_eq!(p.len(), Fetch::LEN + 3);
        let got = Fetch::open(&f.alice.mailbox, f.home.node, &p).unwrap();
        assert_eq!((got.sent, got.command), (5, c));
        let longest = fetch(
            &f.alice.mailbox,
            5,
            Some(Command::Add {
                key: [1; 32],
                tag: 1,
                name: Name::new(&[b'a'; 32]).unwrap(),
            }),
        );
        assert_eq!(longest.len(), Fetch::MAX_LEN);
        assert!(Fetch::open(&f.alice.mailbox, f.home.node, &longest).is_ok());
        let mut q = p;
        let last = q.len() - 1;
        q[last] ^= 1;
        assert_eq!(
            Fetch::open(&f.alice.mailbox, f.home.node, &q),
            Err(Error::Open)
        );
    }

    #[test]
    fn a_summary_carries_the_owner_and_what_a_command_did() {
        let k = fixture().alice.mailbox;
        let mut out = [0u8; MAX_PAYLOAD];
        for s in [
            Summary {
                newest: crate::VERSION,
                items: 3,
                remaining: 700,
                owner: true,
                outcome: None,
            },
            Summary {
                newest: crate::VERSION,
                items: 0,
                remaining: 0,
                owner: false,
                outcome: done(Code::NoSuchHome),
            },
        ] {
            let n = seal::seal_summary(&k, 7, 10, &s, &mut out);
            assert_eq!(n, seal::SUMMARY_LEN + usize::from(s.outcome.is_some()));
            assert_eq!(seal::open_summary(&k, 10, &out[..n]), Ok(s));
        }
        // The flags: the owner in bit 0, the home's newest payload version
        // in the high four bits.
        let s = Summary {
            items: 0,
            remaining: 0,
            owner: true,
            newest: 9,
            outcome: None,
        };
        let mut plain = [0u8; command::SUMMARY_PLAIN_LEN + Outcome::MAX_LEN];
        assert_eq!(s.encode(&mut plain), command::SUMMARY_PLAIN_LEN);
        assert_eq!(plain[3], 0x91);
        assert_eq!(Summary::decode(&plain[..4]), Ok(s));
        // A home's mailbox says its own.
        let (mut m, mut p) = node();
        let (s, _) = ask(&mut m, &mut p, &fixture().alice.mailbox, 1, None);
        assert_eq!(s.newest, crate::VERSION);
    }

    /// Eight records with names of 32 bytes: the list all but fills a
    /// payload.
    #[test]
    fn the_longest_list_fits_one_summary() {
        let (mut m, mut p) = node();
        for k in 2..RECORDS as u8 {
            p.add([k; 32], k, Name::new(&[b'n'; 32]).unwrap(), 0, 0, 0)
                .unwrap();
        }
        p.set_recipient(0, 0x11, Name::new(&[b'a'; 32]).unwrap());
        p.set_recipient(1, 0x22, Name::new(&[b'b'; 32]).unwrap());
        for i in 0..RECORDS {
            m.set_person(i, p.get(i).map(Person::of));
        }
        let k = fixture().alice.mailbox;
        let Arrival::Fetch {
            person, command, ..
        } = m.arrive(WireId(1), &fetch(&k, 1, Some(Command::List)))
        else {
            panic!()
        };
        command::obey(&mut m, &mut p, person, command, 0, 0);
        let mut out = [0u8; MAX_PAYLOAD];
        let o = m.next(&mut out).unwrap();
        // Eight records of 25 bytes take 200 of the list's 201.
        assert_eq!(o.len, MAX_PAYLOAD - 1);
        let s = seal::open_summary(&k, 1, &out[..o.len]).unwrap();
        let Some(Outcome::List(list)) = s.outcome else {
            panic!("a list")
        };
        let mut listed = [None; RECORDS];
        assert_eq!(list.records(&mut listed), Ok(RECORDS));
        assert!(listed.iter().flatten().all(|l| l.name.len() == 18));
        assert!(listed[0].unwrap().mine && listed[0].unwrap().owner);
    }

    /// The owner adds a person with no phone at the node, lists, removes
    /// a home and hands the mark over; a person not the owner is not
    /// allowed, and still gets their mail.
    #[test]
    fn the_owner_manages_the_node_over_the_mesh() {
        let f = fixture();
        let (alice, bob) = (f.alice.mailbox, f.bob.mailbox);
        let carol = [3u8; 32];
        let (mut m, mut p) = node();
        let add = Command::Add {
            key: carol,
            tag: 0x33,
            name: Name::new(b"Carol").unwrap(),
        };
        let (s, _) = ask(&mut m, &mut p, &alice, 10, Some(add));
        assert_eq!((s.owner, s.outcome), (true, done(Code::Ok)));
        let r = *p.get(2).unwrap();
        assert_eq!(
            (r.bond, r.key, r.tag, r.day),
            (None, HomeKey::Home(carol), Some(0x33), 300)
        );
        assert_eq!(m.person(2).map(|p| p.key), Some(HomeKey::Home(carol)));
        // A retry, its answer lost, changes nothing.
        let (s, _) = ask(&mut m, &mut p, &alice, 11, Some(add));
        assert_eq!(s.outcome, done(Code::Already));
        // Bob is not the owner, but his fetch is answered and his mail
        // comes.
        let mut item = std::vec![Form::Boxed.format(), 0x22, 1, 2, 3];
        m.arrive(WireId(100), &item);
        item[4] = 4;
        m.arrive(WireId(101), &item);
        let (s, items) = ask(&mut m, &mut p, &bob, 12, Some(Command::Remove(1)));
        assert_eq!(
            (s.owner, s.outcome, s.items, items),
            (false, done(Code::NotAllowed), 2, 2)
        );
        // Carol fetches, as anyone homed does.
        let (s, _) = ask(&mut m, &mut p, &carol, 13, None);
        assert_eq!((s.owner, s.outcome), (false, None));
        // The list.
        let (s, _) = ask(&mut m, &mut p, &alice, 14, Some(Command::List));
        let Some(Outcome::List(list)) = s.outcome else {
            panic!("a list")
        };
        let mut listed = [None; RECORDS];
        assert_eq!(list.records(&mut listed), Ok(3));
        let names: Vec<_> = listed.iter().flatten().map(|l| l.name).collect();
        assert_eq!(names, [&b"Alice"[..], b"Bob", b"Carol"]);
        assert!(listed[0].unwrap().mine && listed[0].unwrap().owner);
        assert!(!listed[2].unwrap().paired && listed[2].unwrap().home);
        // Bob's home goes; his bond stays.
        let bob_number = p.get(1).unwrap().number;
        let (s, _) = ask(
            &mut m,
            &mut p,
            &alice,
            15,
            Some(Command::Remove(bob_number)),
        );
        assert_eq!(s.outcome, done(Code::Ok));
        assert_eq!(
            p.get(1).map(|r| (r.bond.is_some(), r.key.home())),
            Some((true, None))
        );
        let (s, _) = ask(
            &mut m,
            &mut p,
            &alice,
            16,
            Some(Command::Remove(bob_number)),
        );
        assert_eq!(s.outcome, done(Code::NoSuchHome));
        let (s, _) = ask(
            &mut m,
            &mut p,
            &alice,
            17,
            Some(Command::HandOver(bob_number)),
        );
        assert_eq!(s.outcome, done(Code::NoSuchHome));
        // Carol is the owner now, and Alice stays homed.
        let carol_number = p.get(2).unwrap().number;
        let (s, _) = ask(
            &mut m,
            &mut p,
            &alice,
            18,
            Some(Command::HandOver(carol_number)),
        );
        assert_eq!((s.owner, s.outcome), (false, done(Code::Ok)));
        let (s, _) = ask(&mut m, &mut p, &alice, 19, Some(Command::List));
        assert_eq!((s.owner, s.outcome), (false, done(Code::NotAllowed)));
        let (s, _) = ask(&mut m, &mut p, &carol, 20, None);
        assert!(s.owner);
    }

    /// A leave takes the key the round is under: the summary still goes,
    /// under it, alone, counting what the person leaves behind, and no
    /// later fetch of theirs is answered.
    #[test]
    fn a_leave_is_answered_by_its_summary_alone() {
        let f = fixture();
        let (mut m, mut p) = node();
        let mut item = std::vec![Form::Boxed.format(), 0x22, 1, 2, 3];
        m.arrive(WireId(100), &item);
        item[4] = 4;
        m.arrive(WireId(101), &item);
        let (s, items) = ask(&mut m, &mut p, &f.bob.mailbox, 10, Some(Command::Leave));
        assert_eq!(
            (s.owner, s.outcome, s.items, s.remaining, items),
            (false, done(Code::Ok), 0, 2, 0)
        );
        assert_eq!(
            p.get(1).map(|r| (r.bond.is_some(), r.key)),
            Some((true, HomeKey::None))
        );
        assert_eq!(
            m.arrive(WireId(11), &fetch(&f.bob.mailbox, 11, None)),
            Arrival::Refused
        );
        // The owner who leaves leaves the seat empty, and the next home set
        // takes it.
        let (s, _) = ask(&mut m, &mut p, &f.alice.mailbox, 12, Some(Command::Leave));
        assert_eq!((s.owner, s.outcome), (false, done(Code::Ok)));
        assert_eq!(p.owner(), None);
        p.set_home(1, Some(f.bob.mailbox), 0);
        assert_eq!(p.owner(), Some(f.bob.mailbox));
    }

    /// An owner's round forgotten before its summary went, as their tag
    /// changed, still says they are the owner: they hold the key.
    #[test]
    fn a_forgotten_round_says_the_owner_as_the_record_does() {
        let f = fixture();
        let (mut m, mut p) = node();
        let key = f.alice.mailbox;
        let Arrival::Fetch {
            person, command, ..
        } = m.arrive(WireId(10), &fetch(&key, 10, Some(Command::List)))
        else {
            panic!("the fetch is taken")
        };
        let a = m.person(person).unwrap();
        m.set_person(
            person,
            Some(Person {
                tag: Some(0x33),
                ..a
            }),
        );
        command::obey(&mut m, &mut p, person, command, 300, 0);
        let (s, items) = drain(&mut m, &key, 10);
        assert_eq!((s.owner, s.outcome.is_some(), items), (true, true, 0));
    }

    /// The owner's command runs on a fetch as before: what arrives for
    /// them while it waits to run is sent on after the summary, which
    /// says what it did, and which counts the items as the fetch was
    /// taken.
    #[test]
    fn the_owner_s_command_runs_and_what_arrives_is_sent_on() {
        let f = fixture();
        let (mut m, mut p) = node();
        let item = |i: u8| std::vec![Form::Boxed.format(), 0x11, i, i, i];
        m.arrive(WireId(100), &item(1));
        let key = f.alice.mailbox;
        let Arrival::Fetch {
            person, command, ..
        } = m.arrive(WireId(10), &fetch(&key, 10, Some(Command::List)))
        else {
            panic!("the fetch is taken")
        };
        m.arrive(WireId(101), &item(2));
        assert!(!m.reply_due(), "the summary waits for the command");
        command::obey(&mut m, &mut p, person, command, 300, 0);
        m.arrive(WireId(102), &item(3));
        let (s, items) = drain(&mut m, &key, 10);
        assert!(matches!(s.outcome, Some(Outcome::List(_))));
        assert_eq!((s.owner, s.items, s.remaining, items), (true, 1, 0, 3));
    }

    /// A summary given back goes again; an orphan's too.
    #[test]
    fn a_leave_s_summary_given_back_goes_again() {
        let f = fixture();
        let (mut m, mut p) = node();
        let key = f.bob.mailbox;
        let Arrival::Fetch {
            person, command, ..
        } = m.arrive(WireId(1), &fetch(&key, 1, Some(Command::Leave)))
        else {
            panic!()
        };
        // Nothing goes before the command has run.
        assert!(!m.reply_due());
        command::obey(&mut m, &mut p, person, command, 0, 0);
        let mut out = [0u8; MAX_PAYLOAD];
        let o = m.next(&mut out).unwrap();
        assert!(m.next(&mut out).is_none());
        m.given_back(o.msg_id);
        let again = m.next(&mut out).unwrap();
        let s = seal::open_summary(&key, 1, &out[..again.len]).unwrap();
        assert_eq!(s.outcome, done(Code::Ok));
    }

    /// The people as the records say them, as the firmware hands them
    /// over after any change.
    fn sync(m: &mut Home, p: &Phones) {
        for i in 0..RECORDS {
            m.set_person(i, p.get(i).map(Person::of));
        }
    }

    /// A key set again takes no fetch from before it was set: a captured
    /// leave, replayed once the person has made the node their home again,
    /// is refused (spec "Settings", Home; roadmap D236).
    #[test]
    fn a_captured_leave_is_refused_once_the_key_is_set_again() {
        let f = fixture();
        let bob = f.bob.mailbox;
        let (mut m, mut p) = node();
        let leave = fetch(&bob, 10, Some(Command::Leave));
        let Arrival::Fetch {
            person, command, ..
        } = m.arrive(WireId(1), &leave)
        else {
            panic!("taken")
        };
        command::obey(&mut m, &mut p, person, command, 0, 0);
        assert_eq!(p.get(1).map(|r| r.key), Some(HomeKey::None));
        // Home again, from his phone, at its `sent` of 50.
        p.set_home(1, Some(bob), 50);
        sync(&mut m, &p);
        assert_eq!(m.arrive(WireId(2), &leave), Arrival::Refused);
        assert_eq!(p.get(1).map(|r| r.key), Some(HomeKey::Home(bob)));
        let (s, _) = ask(&mut m, &mut p, &bob, 51, None);
        assert_eq!(s.outcome, None, "a later fetch is taken");
    }

    /// An owner's command captured before the owner left, replayed once
    /// they are home and the owner again, is refused.
    #[test]
    fn a_captured_owner_command_is_refused_once_the_key_is_set_again() {
        let f = fixture();
        let alice = f.alice.mailbox;
        let (mut m, mut p) = node();
        let bob_number = p.get(1).unwrap().number;
        // Captured on its way, never delivered.
        let remove = fetch(&alice, 10, Some(Command::Remove(bob_number)));
        let (s, _) = ask(&mut m, &mut p, &alice, 11, Some(Command::Leave));
        assert_eq!(s.outcome, done(Code::Ok));
        assert_eq!(p.owner(), None);
        p.set_home(0, Some(alice), 40);
        sync(&mut m, &p);
        assert_eq!(p.owner(), Some(alice), "the empty seat");
        assert_eq!(m.arrive(WireId(3), &remove), Arrival::Refused);
        assert_eq!(p.get(1).map(|r| r.key), Some(HomeKey::Home(f.bob.mailbox)));
    }

    /// A person added again after a leave takes none of their fetches from
    /// before the add: the record starts at the add's own `sent`.
    #[test]
    fn an_add_after_a_leave_refuses_the_old_fetches() {
        let f = fixture();
        let alice = f.alice.mailbox;
        let carol = [3u8; 32];
        let (mut m, mut p) = node();
        let add = Command::Add {
            key: carol,
            tag: 0x33,
            name: Name::EMPTY,
        };
        let (s, _) = ask(&mut m, &mut p, &alice, 20, Some(add));
        assert_eq!(s.outcome, done(Code::Ok));
        assert_eq!(p.get(2).map(|r| r.last_fetch), Some(20));
        let old = fetch(&carol, 25, None);
        let (s, _) = ask(&mut m, &mut p, &carol, 30, Some(Command::Leave));
        assert_eq!(s.outcome, done(Code::Ok));
        let (s, _) = ask(&mut m, &mut p, &alice, 40, Some(add));
        assert_eq!(s.outcome, done(Code::Ok));
        assert_eq!(p.get(2).map(|r| r.last_fetch), Some(40));
        assert_eq!(m.arrive(WireId(4), &old), Arrival::Refused);
        assert_eq!(
            m.arrive(WireId(5), &fetch(&carol, 30, Some(Command::Leave))),
            Arrival::Refused
        );
        let (s, _) = ask(&mut m, &mut p, &carol, 41, None);
        assert_eq!(s.outcome, None);
    }

    /// A fetch under a removed home's key: taken as any other, its command
    /// not run, and answered by a summary alone that says so.
    fn told(
        m: &mut Home,
        p: &mut Phones,
        key: &[u8; 32],
        sent: u32,
        c: Option<Command>,
    ) -> Summary {
        let Arrival::Fetch {
            person,
            command,
            removed,
        } = m.arrive(WireId(sent), &fetch(key, sent, c))
        else {
            panic!("the fetch is taken");
        };
        assert!(removed, "under a removed home's key");
        assert_eq!(command, None, "no command runs");
        command::obey(m, p, person, command, 300, 0);
        let (s, items) = drain(m, key, sent);
        assert_eq!(items, 0, "no item goes");
        s
    }

    /// The person whose home was removed is told at their next fetch, once
    /// for each later `sent`, and never sent their mail; their command
    /// does not run (spec "Mailbox", The answer; roadmap D239).
    #[test]
    fn a_fetch_under_a_removed_home_is_told_so() {
        let f = fixture();
        let (alice, bob) = (f.alice.mailbox, f.bob.mailbox);
        let (mut m, mut p) = node();
        let mut item = std::vec![Form::Boxed.format(), 0x22, 1, 2, 3];
        m.arrive(WireId(100), &item);
        item[4] = 4;
        m.arrive(WireId(101), &item);
        let bob_number = p.get(1).unwrap().number;
        let (s, _) = ask(&mut m, &mut p, &bob, 10, None);
        assert_eq!(s.items, 2);
        m.arrive(WireId(102), &item);
        let (s, _) = ask(
            &mut m,
            &mut p,
            &alice,
            11,
            Some(Command::Remove(bob_number)),
        );
        assert_eq!(s.outcome, done(Code::Ok));
        assert!(
            m.person(1)
                .is_some_and(|p| matches!(p.key, HomeKey::Removed(_)))
                && m.is_home()
        );
        let removed = Summary {
            items: 0,
            remaining: 0,
            owner: false,
            newest: crate::VERSION,
            outcome: done(Code::Removed),
        };
        assert_eq!(told(&mut m, &mut p, &bob, 20, None), removed);
        assert_eq!(p.get(1).map(|r| r.last_fetch), Some(20));
        // Once for each later `sent`.
        assert_eq!(
            m.arrive(WireId(1), &fetch(&bob, 20, None)),
            Arrival::Refused
        );
        assert_eq!(
            m.arrive(WireId(2), &fetch(&bob, 19, None)),
            Arrival::Refused
        );
        assert_eq!(told(&mut m, &mut p, &bob, 21, None), removed);
        // A command is not run, a leave nor the owner's.
        assert_eq!(
            told(&mut m, &mut p, &bob, 22, Some(Command::Leave)),
            removed
        );
        assert_eq!(p.get(1).map(|r| r.key), Some(HomeKey::Removed(bob)));
        let alice_number = p.get(0).unwrap().number;
        assert_eq!(
            told(
                &mut m,
                &mut p,
                &bob,
                23,
                Some(Command::Remove(alice_number))
            ),
            removed
        );
        assert_eq!(p.get(0).and_then(|r| r.key.home()), Some(alice));
        // Home again from his phone, from that write's `sent`: his mail
        // waited.
        p.set_home(1, Some(bob), 30);
        sync(&mut m, &p);
        assert_eq!(
            m.arrive(WireId(3), &fetch(&bob, 30, None)),
            Arrival::Refused
        );
        let (s, items) = ask(&mut m, &mut p, &bob, 31, None);
        // The round of 10 was forgotten with his key: its two items wait
        // too.
        assert_eq!((s.outcome, s.items, items), (None, 3, 3));
    }

    /// The owner who removes their own home is answered as any command
    /// that takes the sender's key, and told so at their next fetch,
    /// without the owner's flag; their list is not given.
    #[test]
    fn the_owner_s_own_removed_home_is_told_so() {
        let f = fixture();
        let alice = f.alice.mailbox;
        let (mut m, mut p) = node();
        let alice_number = p.get(0).unwrap().number;
        let (s, _) = ask(
            &mut m,
            &mut p,
            &alice,
            10,
            Some(Command::Remove(alice_number)),
        );
        assert_eq!((s.owner, s.outcome), (false, done(Code::Ok)));
        assert_eq!(p.owner(), None);
        let s = told(&mut m, &mut p, &alice, 11, Some(Command::List));
        assert_eq!((s.owner, s.outcome), (false, done(Code::Removed)));
    }

    /// A key a removed record and a home both hold opens as the home's.
    #[test]
    fn a_home_s_key_opens_before_a_removed_one() {
        let f = fixture();
        let bob = f.bob.mailbox;
        let (mut m, mut p) = node();
        p.remove(
            p.get(1).unwrap().number,
            bark_link::phones::Parts {
                bond: false,
                home: true,
            },
        )
        .unwrap();
        p.pair(bond(3), 0).unwrap();
        p.set_home(2, Some(bob), 0);
        sync(&mut m, &p);
        let (s, _) = ask(&mut m, &mut p, &bob, 5, None);
        assert_eq!(s.outcome, None);
    }
}
