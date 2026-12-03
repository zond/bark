//! Who sent each message a node hands its core, by the tag the core hands
//! back with a give-back (`docs/core-interface.md`, "Application").

use bark_link::phones::RECORDS;
use bark_proto::Why;

/// Who sent a message, as its tag says. Every byte names one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    /// The phone of the paired record at this place: tags 0 to 7.
    Record(usize),
    /// The mailbox's reply (spec "Mailbox"): tag 8.
    Mailbox,
    /// The message the node held across a reboot into a new image
    /// (`carry.rs`), whose sender the flash does not keep: tag 9.
    Carried,
    /// A bench build's command (`bench.rs`): tag 10.
    Bench,
    /// A guest's link, by its number among the node's guest links, which
    /// wraps after the 245 tags from 11 on. A guest's link ends 30 s after
    /// it began (spec "Public nodes"), so a give-back reaches a later
    /// guest only after that many links, and then names an ID its app
    /// never sent.
    Guest(u8),
}

const MAILBOX: u8 = RECORDS as u8;
const CARRIED: u8 = MAILBOX + 1;
const BENCH: u8 = CARRIED + 1;
const FIRST_GUEST: u8 = BENCH + 1;

impl Sender {
    /// The first guest link's tag.
    pub const FIRST_GUEST: u8 = FIRST_GUEST;

    /// Its tag.
    pub const fn tag(self) -> u8 {
        match self {
            Sender::Record(i) => i as u8,
            Sender::Mailbox => MAILBOX,
            Sender::Carried => CARRIED,
            Sender::Bench => BENCH,
            Sender::Guest(g) => g,
        }
    }

    /// Whose `tag` is.
    pub const fn of(tag: u8) -> Sender {
        match tag {
            MAILBOX => Sender::Mailbox,
            CARRIED => Sender::Carried,
            BENCH => Sender::Bench,
            t if t < MAILBOX => Sender::Record(t as usize),
            t => Sender::Guest(t),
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
        assert_eq!(Sender::of(3), Sender::Record(3));
        assert_eq!(Sender::of(8), Sender::Mailbox);
        assert_eq!(Sender::of(9), Sender::Carried);
        assert_eq!(Sender::of(10), Sender::Bench);
        assert_eq!(Sender::of(11), Sender::Guest(11));
    }

    #[test]
    fn the_nodes_own_go_again_but_for_no_way() {
        assert!(goes_again(Why::Busy));
        assert!(goes_again(Why::NoNeighbour));
        assert!(!goes_again(Why::NoWay));
    }
}
