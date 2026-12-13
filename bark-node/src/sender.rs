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
    /// A message the node kept across a reboot from an image that did not
    /// keep its sender: tag 2. Told to no one.
    Unknown,
    /// A phone: a pairing, for as long as its record stays with that
    /// phone, or a guest's link, for as long as it lasts (spec "Sending",
    /// Given back). Its tag is drawn from one counter that wraps after the
    /// 253 tags from 3 on, skipping those in use, so a give-back reaches a
    /// later sender of the same tag only after that many pairings and links.
    Phone(u8),
}

const MAILBOX: u8 = 0;
const BENCH: u8 = 1;
const UNKNOWN: u8 = 2;
const FIRST_PHONE: u8 = 3;

impl Sender {
    /// The first phone's tag.
    pub const FIRST_PHONE: u8 = FIRST_PHONE;

    /// Its tag.
    pub const fn tag(self) -> u8 {
        match self {
            Sender::Mailbox => MAILBOX,
            Sender::Bench => BENCH,
            Sender::Unknown => UNKNOWN,
            Sender::Phone(t) => t,
        }
    }

    /// Whose `tag` is.
    pub const fn of(tag: u8) -> Sender {
        match tag {
            MAILBOX => Sender::Mailbox,
            BENCH => Sender::Bench,
            UNKNOWN => Sender::Unknown,
            t => Sender::Phone(t),
        }
    }

    /// The phone's tag after `tag` in the counter's order.
    pub const fn next_phone(tag: u8) -> u8 {
        match tag.checked_add(1) {
            Some(t) if t >= FIRST_PHONE => t,
            _ => FIRST_PHONE,
        }
    }
}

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
    }

    #[test]
    fn phone_tags_wrap_past_the_others() {
        assert_eq!(Sender::next_phone(3), 4);
        assert_eq!(Sender::next_phone(255), 3);
        assert_eq!(Sender::next_phone(0), 3);
    }

    #[test]
    fn the_nodes_own_go_again_but_for_no_way() {
        assert!(goes_again(Why::Busy));
        assert!(goes_again(Why::NoNeighbour));
        assert!(!goes_again(Why::NoWay));
    }
}
