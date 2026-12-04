//! The signatures in a header, and the check the firmware makes of them
//! before it stages an image.
//!
//! A signature covers the header's first [`SIGNED_LEN`] bytes, which hold
//! the image's SHA-256 and that of its block table, so it is checked
//! before a byte of the image has come, and over the mesh once the table
//! and the header have.

#[cfg(feature = "verify")]
use ed25519_compact::{PublicKey, Signature};

use crate::HEADER_LEN;

/// The header's bytes a signature covers.
pub const SIGNED_LEN: usize = 80;

/// Bytes of a public key (RFC 8032, 5.1.5).
pub const KEY_LEN: usize = 32;

/// Bytes of a signature (RFC 8032, 5.1.6).
pub const SIGNATURE_LEN: usize = 64;

/// Bytes of a slot: the byte naming the key, then the signature.
pub const SLOT_LEN: usize = 1 + SIGNATURE_LEN;

/// Slots in a header: one to sign with, and one to bring in the next key
/// while the nodes in the field still hold only the one before. A third
/// does not fit beside the signed bytes.
pub const HEADER_SLOTS: usize = 2;

/// Keys a firmware holds: the project's two, one in use and the next, and
/// a bench key in a bench build.
pub const KEYS: usize = 3;

/// The byte of an empty slot, or of no key.
pub const NONE: u8 = 0;

const _: () = assert!(SIGNED_LEN + HEADER_SLOTS * SLOT_LEN <= HEADER_LEN);
const _: () = assert!(SIGNED_LEN + (HEADER_SLOTS + 1) * SLOT_LEN > HEADER_LEN);

/// A public key and the byte that names it in a slot. Laid out as 33
/// bytes, the byte first, so that the build scripts read a firmware's keys
/// from its image.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The byte naming the key, 1 to 255.
    pub id: u8,
    /// The Ed25519 public key.
    pub public: [u8; KEY_LEN],
}

impl Key {
    /// No key.
    pub const NONE: Key = Key {
        id: NONE,
        public: [0; KEY_LEN],
    };
}

/// Why a header's signatures were refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureError {
    /// No slot holds a signature.
    Unsigned,
    /// No slot names a key this firmware holds.
    UnknownKey,
    /// A slot names a held key, and its signature does not verify under it.
    Bad,
}

/// A signature that verified, and the id of its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signed {
    /// The byte naming the key.
    pub id: u8,
    /// The signature.
    pub signature: [u8; SIGNATURE_LEN],
}

/// The first key of `keys` under which a signature in `header` verifies,
/// and that signature: the key an image is named with over the mesh (spec
/// "Updates over the mesh").
#[cfg(feature = "verify")]
pub fn verify(header: &[u8; HEADER_LEN], keys: &[Key; KEYS]) -> Result<Signed, SignatureError> {
    let message = &header[..SIGNED_LEN];
    let slots = || {
        header[SIGNED_LEN..]
            .as_chunks::<SLOT_LEN>()
            .0
            .iter()
            .take(HEADER_SLOTS)
            .filter(|slot| slot[0] != NONE)
    };
    if slots().next().is_none() {
        return Err(SignatureError::Unsigned);
    }
    let mut found = SignatureError::UnknownKey;
    for key in keys.iter().filter(|k| k.id != NONE) {
        for slot in slots().filter(|slot| slot[0] == key.id) {
            found = SignatureError::Bad;
            let mut signature = [0u8; SIGNATURE_LEN];
            signature.copy_from_slice(&slot[1..]);
            // Refuses a weak key and a signature not in its one canonical
            // form (RFC 8032, 5.1.7), which no honest signer makes.
            if PublicKey::new(key.public)
                .verify(message, &Signature::new(signature))
                .is_ok()
            {
                return Ok(Signed {
                    id: key.id,
                    signature,
                });
            }
        }
    }
    Err(found)
}

#[cfg(all(test, feature = "verify"))]
mod tests {
    use super::*;
    use crate::{Header, HASH_LEN};
    use ed25519_compact::{KeyPair, Seed};

    fn signer(n: u8) -> KeyPair {
        KeyPair::from_seed(Seed::new([n; 32]))
    }

    fn key(id: u8, n: u8) -> Key {
        Key {
            id,
            public: *signer(n).pk,
        }
    }

    fn header() -> [u8; HEADER_LEN] {
        Header {
            version: 7,
            length: 167_996,
            hash: [0x5a; HASH_LEN],
            table: [0xa5; HASH_LEN],
        }
        .encode()
    }

    fn sign(header: &mut [u8; HEADER_LEN], slot: usize, id: u8, n: u8) {
        let signature = *signer(n).sk.sign(&header[..SIGNED_LEN], None);
        let at = SIGNED_LEN + slot * SLOT_LEN;
        header[at] = id;
        header[at + 1..at + SLOT_LEN].copy_from_slice(&signature);
    }

    fn keys(list: &[Key]) -> [Key; KEYS] {
        let mut k = [Key::NONE; KEYS];
        k[..list.len()].copy_from_slice(list);
        k
    }

    #[test]
    fn a_signature_by_a_held_key_verifies() {
        let mut h = header();
        sign(&mut h, 0, 1, 1);
        assert_eq!(verify(&h, &keys(&[key(1, 1)])).map(|s| s.id), Ok(1));
    }

    #[test]
    fn any_slot_and_any_held_key_will_do() {
        let mut h = header();
        sign(&mut h, 0, 9, 9);
        sign(&mut h, 1, 2, 2);
        assert_eq!(
            verify(&h, &keys(&[key(1, 1), key(2, 2)])).map(|s| s.id),
            Ok(2)
        );
    }

    /// Of two signatures that verify, the one of the key held first: the
    /// key the image is named with, whatever slot it is in.
    #[test]
    fn the_first_key_held_names_the_image() {
        let mut h = header();
        sign(&mut h, 0, 2, 2);
        sign(&mut h, 1, 1, 1);
        assert_eq!(
            verify(&h, &keys(&[key(1, 1), key(2, 2)])).map(|s| s.id),
            Ok(1)
        );
        assert_eq!(
            verify(&h, &keys(&[key(2, 2), key(1, 1)])).map(|s| s.id),
            Ok(2)
        );
        let first = verify(&h, &keys(&[key(1, 1), key(2, 2)])).unwrap();
        assert_eq!(first.signature, *signer(1).sk.sign(&h[..SIGNED_LEN], None));
    }

    /// Two slots naming one key: the signature given is the one that
    /// verified, not the first slot's.
    #[test]
    fn the_signature_given_is_the_one_that_verified() {
        let mut h = header();
        h[SIGNED_LEN] = 1;
        h[SIGNED_LEN + 1..SIGNED_LEN + SLOT_LEN].fill(0x33);
        sign(&mut h, 1, 1, 1);
        let signed = verify(&h, &keys(&[key(1, 1)])).unwrap();
        assert_eq!(signed.id, 1);
        assert_eq!(signed.signature, *signer(1).sk.sign(&h[..SIGNED_LEN], None));
    }

    #[test]
    fn an_unsigned_header_is_refused() {
        assert_eq!(
            verify(&header(), &keys(&[key(1, 1)])).map(|s| s.id),
            Err(SignatureError::Unsigned)
        );
    }

    #[test]
    fn a_signature_by_a_key_not_held_is_refused() {
        let mut h = header();
        sign(&mut h, 0, 3, 3);
        assert_eq!(
            verify(&h, &keys(&[key(1, 1)])).map(|s| s.id),
            Err(SignatureError::UnknownKey)
        );
    }

    #[test]
    fn a_signature_under_the_wrong_key_is_refused() {
        let mut h = header();
        // Names key 1, made with another.
        sign(&mut h, 0, 1, 2);
        assert_eq!(
            verify(&h, &keys(&[key(1, 1)])).map(|s| s.id),
            Err(SignatureError::Bad)
        );
    }

    #[test]
    fn every_signed_byte_counts() {
        let mut signed = header();
        sign(&mut signed, 0, 1, 1);
        for at in 0..SIGNED_LEN {
            let mut h = signed;
            h[at] ^= 1;
            assert_eq!(
                verify(&h, &keys(&[key(1, 1)])).map(|s| s.id),
                Err(SignatureError::Bad),
                "byte {at}"
            );
        }
    }

    fn hex(s: &str, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
        }
    }

    /// The keys a firmware built from `bark-fw/keys/` holds, as `build.rs`
    /// takes them: the project's, and the bench key in a bench-only build.
    fn built(bench_only: bool) -> [Key; KEYS] {
        let project = include_str!("../../bark-fw/keys/project.pub");
        let bench = include_str!("../../bark-fw/keys/bench.pub");
        let mut held = [Key::NONE; KEYS];
        let lines = project.lines().chain(bench.lines().filter(|_| bench_only));
        for (k, line) in held.iter_mut().zip(lines.filter(|l| !l.trim().is_empty())) {
            let (id, public) = line.trim().split_once(':').unwrap();
            k.id = id.parse().unwrap();
            hex(public, &mut k.public);
        }
        held
    }

    /// A header signed by the bench key as `scripts/image.py sign` signs:
    /// the script and the firmware agree.
    fn bench_signed() -> [u8; HEADER_LEN] {
        let mut h = header();
        h[SIGNED_LEN] = 255;
        hex(
            "4669022553081e366a2fb438ce233a36b20bcf8ac46048f685c90af3f94ca1bc\
             06399087014ff51dcd3e25b0d2fe2c936899fad485c7e8c02d6b3d3619bafc08",
            &mut h[SIGNED_LEN + 1..SIGNED_LEN + SLOT_LEN],
        );
        h
    }

    #[test]
    fn a_signature_from_the_script_verifies() {
        let mut h = bench_signed();
        assert_eq!(verify(&h, &built(true)).map(|s| s.id), Ok(255));
        h[8] ^= 1;
        assert_eq!(
            verify(&h, &built(true)).map(|s| s.id),
            Err(SignatureError::Bad)
        );
    }

    /// The header of the release v46's `bark-fw-46.img`, signed by the
    /// project's key 1 in the release workflow.
    fn release_signed() -> [u8; HEADER_LEN] {
        let mut h = [0; HEADER_LEN];
        hex(
            "6261726b020000002e000000f098080077baa1377a42850d53ba8da541852c7f\
             12f8f8c145dcf83807e6ea15dd720311f58d09de5addaa616f3092353ed1b0fb\
             d760bbd9ae67a970c7e76406ab1ef178",
            &mut h[..SIGNED_LEN],
        );
        h[SIGNED_LEN] = 1;
        hex(
            "275689ec8b135a88bef0c78773e4f6c97284e6d12d315fd244e6f7fc2e426324\
             ab290a4c338c8257317dc5896383c634205874bb18a6d15e7ec8561d1f084d0a",
            &mut h[SIGNED_LEN + 1..SIGNED_LEN + SLOT_LEN],
        );
        h
    }

    /// A node of any build takes the project's release.
    #[test]
    fn a_release_is_taken_by_a_bench_only_build_and_any_other() {
        assert_eq!(verify(&release_signed(), &built(true)).map(|s| s.id), Ok(1));
        assert_eq!(
            verify(&release_signed(), &built(false)).map(|s| s.id),
            Ok(1)
        );
    }

    #[test]
    fn only_a_bench_only_build_takes_the_bench_key() {
        assert_eq!(
            verify(&bench_signed(), &built(false)).map(|s| s.id),
            Err(SignatureError::UnknownKey)
        );
    }

    #[test]
    fn a_bench_only_build_holds_the_project_keys_and_the_bench_key() {
        let ids = built(true).map(|k| k.id);
        assert_eq!(ids, [1, 2, 255]);
        assert_eq!(built(false).map(|k| k.id), [1, 2, NONE]);
    }

    #[test]
    fn a_key_is_its_byte_then_its_public_key() {
        assert_eq!(core::mem::size_of::<[Key; KEYS]>(), KEYS * (1 + KEY_LEN));
    }
}
