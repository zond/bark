//! Whether the firmware takes an image spreading over the mesh (spec
//! "Updates over the mesh"). Pure, so that the host tests it.

use crate::sign::{Key, KEYS, NONE};

/// What the node knows when a neighbour's image is offered to it.
#[derive(Clone, Copy, Debug)]
pub struct Offer {
    /// The image's version.
    pub version: u32,
    /// The key the neighbour's section says signed it.
    pub key: u8,
    /// The running image's version.
    pub running: u32,
    /// The node gave up an image of this version: it was swapped back, or
    /// failed as it was staged (`crate::given_up`).
    pub given_up: bool,
}

/// Whether the node takes the image, to seek and gather it: above the
/// version it runs, said to be signed by a key it holds, and of a version
/// it has not given up. The signature itself is checked once the image's
/// table, block 0, has come (`pieces::check_proof`), and again as the
/// whole image is staged. Whether the store can take an image just now is
/// not the policy's: the answer stands while the offer does.
pub fn takes(offer: Offer, keys: &[Key; KEYS]) -> bool {
    offer.version > offer.running
        && offer.key != NONE
        && keys.iter().any(|k| k.id == offer.key)
        && !offer.given_up
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> [Key; KEYS] {
        let mut k = [Key::NONE; KEYS];
        k[0].id = 1;
        k[1].id = 2;
        k
    }

    fn offer() -> Offer {
        Offer {
            version: 8,
            key: 2,
            running: 7,
            given_up: false,
        }
    }

    #[test]
    fn a_newer_image_by_a_key_held_is_taken() {
        assert!(takes(offer(), &keys()));
        // A bench image, version 0, takes any signed version.
        assert!(takes(
            Offer {
                version: 1,
                running: 0,
                ..offer()
            },
            &keys()
        ));
    }

    #[test]
    fn an_image_not_newer_is_not_taken() {
        for version in [6, 7] {
            assert!(!takes(Offer { version, ..offer() }, &keys()));
        }
    }

    #[test]
    fn an_image_by_a_key_not_held_is_not_taken() {
        assert!(!takes(Offer { key: 3, ..offer() }, &keys()));
        assert!(!takes(
            Offer {
                key: NONE,
                ..offer()
            },
            &keys()
        ));
        assert!(!takes(offer(), &[Key::NONE; KEYS]));
    }

    #[test]
    fn a_version_given_up_is_not_taken() {
        let given_up = Offer {
            given_up: true,
            ..offer()
        };
        assert!(!takes(given_up, &keys()));
    }
}
