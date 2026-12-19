//! Who sent each message a node hands its core, by the tag the core hands
//! back with a give-back (`docs/core-interface.md`, "Application").

use bark_proto::Why;

/// Who sent a message, as its tag says. Every byte names one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    /// The mailbox's reply (spec "Mailbox"): tag 0.
    Mailbox,
    /// A bench build's command (`bench.rs`): tag 1.
    Bench,
    /// Told to no one, tag 2: a message the node kept across a reboot
    /// from an image that did not keep its sender, or one from a link that
    /// is no paired phone's and has written no recipient tag (spec
    /// "Sending", Given back).
    Unknown,
    /// A pairing, for as long as its record stays with that phone (spec
    /// "Sending", Given back). Its tag is drawn from one counter that wraps
    /// after the 189 tags from 3 to 191, skipping those in use, so a
    /// give-back reaches a later pairing of the same tag only after that
    /// many pairings.
    Phone(u8),
    /// A guest of this bit, 0 to 63, of its recipient tag (spec "Public
    /// nodes", The guests' bits): tag 192 and the bit. It names no one
    /// guest, as two may share a bit, and the node keeps nothing of a
    /// guest to tell them apart.
    Guest(u8),
}

const MAILBOX: u8 = 0;
const BENCH: u8 = 1;
const UNKNOWN: u8 = 2;
const FIRST_PHONE: u8 = 3;
const FIRST_GUEST: u8 = 192;

impl Sender {
    /// The first pairing's tag.
    pub const FIRST_PHONE: u8 = FIRST_PHONE;
    /// The last pairing's tag.
    pub const LAST_PHONE: u8 = FIRST_GUEST - 1;

    /// Its tag.
    pub const fn tag(self) -> u8 {
        match self {
            Sender::Mailbox => MAILBOX,
            Sender::Bench => BENCH,
            Sender::Unknown => UNKNOWN,
            Sender::Phone(t) => t,
            Sender::Guest(bit) => FIRST_GUEST + bit,
        }
    }

    /// Whose `tag` is.
    pub const fn of(tag: u8) -> Sender {
        match tag {
            MAILBOX => Sender::Mailbox,
            BENCH => Sender::Bench,
            UNKNOWN => Sender::Unknown,
            FIRST_GUEST..=u8::MAX => Sender::Guest(tag - FIRST_GUEST),
            t => Sender::Phone(t),
        }
    }

    /// A guest's whose recipient tag is `recipient`.
    pub const fn guest(recipient: u8) -> Sender {
        Sender::Guest(bark_link::GuestBits::bit(recipient))
    }

    /// The pairing's tag after `tag` in the counter's order.
    pub const fn next_phone(tag: u8) -> u8 {
        match tag {
            FIRST_PHONE..Self::LAST_PHONE => tag + 1,
            _ => FIRST_PHONE,
        }
    }
}

// The guests' tags are one for each of their bits, to the last tag.
const _: () =
    assert!(u8::MAX as u16 + 1 - FIRST_GUEST as u16 == bark_link::GuestBits::COUNT as u16);

/// Whether a message of the node's own, the mailbox's reply or the one
/// carried across a reboot, is offered again after it was given back for
/// `why`: busy or with no neighbour once the node takes one, but not one
/// whose search found no way, which the relays that searched would take
/// for one they have had (spec "Mailbox", The answer; "Message records").
pub const fn goes_again(why: Why) -> bool {
    !matches!(why, Why::NoWay)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tag_names_one_sender() {
        for tag in 0..=u8::MAX {
            assert_eq!(Sender::of(tag).tag(), tag);
        }
        assert_eq!(Sender::of(0), Sender::Mailbox);
        assert_eq!(Sender::of(1), Sender::Bench);
        assert_eq!(Sender::of(2), Sender::Unknown);
        assert_eq!(Sender::of(3), Sender::Phone(3));
        assert_eq!(Sender::of(191), Sender::Phone(191));
        assert_eq!(Sender::of(192), Sender::Guest(0));
        assert_eq!(Sender::of(255), Sender::Guest(63));
    }

    /// A guest's tag is 192 and the bit of its recipient tag, its
    /// recipient tag modulo 64 (spec "Sending", Given back).
    #[test]
    fn a_guests_tag_is_its_bits() {
        assert_eq!(Sender::guest(0x25).tag(), 192 + 37);
        assert_eq!(Sender::guest(0x25 + 64), Sender::guest(0x25));
        for recipient in 0..=u8::MAX {
            assert_eq!(Sender::guest(recipient).tag(), 192 + recipient % 64);
        }
    }

    /// A pairing's tags are 3 to 191, and the counter wraps within them.
    #[test]
    fn phone_tags_wrap_past_the_others() {
        assert_eq!(Sender::next_phone(3), 4);
        assert_eq!(Sender::next_phone(190), 191);
        assert_eq!(Sender::next_phone(191), 3);
        assert_eq!(Sender::next_phone(255), 3);
        assert_eq!(Sender::next_phone(0), 3);
        let mut tag = Sender::FIRST_PHONE;
        for _ in 0..189 {
            assert!(matches!(Sender::of(tag), Sender::Phone(_)));
            tag = Sender::next_phone(tag);
        }
        assert_eq!(tag, Sender::FIRST_PHONE, "189 tags in a round");
    }

    #[test]
    fn the_nodes_own_go_again_but_for_no_way() {
        assert!(goes_again(Why::Busy));
        assert!(goes_again(Why::NoNeighbour));
        assert!(!goes_again(Why::NoWay));
    }
}
