//! The phone link's decisions (spec "Phone link"): what a link may ask
//! of the attribute table, when the node takes another link, which link
//! is a guest's, when a link not a paired phone's ends, and what the
//! links are doing for a reboot (`bark_node::install::waits_for`).

use bark_node::install::Links;

/// An ATT request as [`allowed`] judges it, by what it touches.
#[derive(Clone, Copy, Debug)]
pub enum Access<'a> {
    /// A read, a long read's part, a write or a prepared write of one
    /// handle, by request or command.
    One(u16),
    /// A read of several handles, as little-endian pairs.
    Several(&'a [u8]),
    /// A read by type over `start..=end`; `open_type` whether the type is
    /// an open value's or a subscription's.
    ByType {
        start: u16,
        end: u16,
        open_type: bool,
    },
    /// Discovery, and whatever else the host answers by its own rules.
    Other,
}

/// Whether a link may make a request touching `access`: a paired phone's
/// may make any the host allows; on a public node any link may; on a
/// private one, any link may but for the `open` handles, those the host
/// leaves open for a guest (spec "Phone link", Public nodes). A read by type
/// reads an open value only by the type of one (Vol 3 Part F §3.4.4.1).
pub fn allowed(paired: bool, public: bool, open: &[u16], access: Access<'_>) -> bool {
    if paired || public {
        return true;
    }
    let touches = |h: u16| open.contains(&h);
    match access {
        Access::One(h) => !touches(h),
        Access::Several(handles) => !handles
            .as_chunks::<2>()
            .0
            .iter()
            .any(|h| touches(u16::from_le_bytes(*h))),
        Access::ByType {
            start,
            end,
            open_type,
        } => !open_type || !open.iter().any(|h| (start..=end).contains(h)),
        Access::Other => true,
    }
}

/// Whether a read request touching `access` reads the value at `handle`:
/// by its handle, among several, or by type when `of_its_type` says the
/// request names that value's type. Inbox is each link's own and read
/// from the ring as it is read, however the phone reads it.
pub fn reads(handle: u16, access: Access<'_>, of_its_type: bool) -> bool {
    match access {
        Access::One(h) => h == handle,
        Access::Several(handles) => handles
            .as_chunks::<2>()
            .0
            .iter()
            .any(|h| u16::from_le_bytes(*h) == handle),
        Access::ByType { start, end, .. } => of_its_type && (start..=end).contains(&handle),
        Access::Other => false,
    }
}

/// Whether the node takes another link with `links` up: one for each of
/// its `paired` phones and one more, `most` at all; none while a reboot a
/// phone asked for goes ahead (`rebooting`), from its answer to the
/// reset, so that a phone back meanwhile does not find the old image.
pub fn takes_link(links: usize, paired: usize, most: usize, rebooting: bool) -> bool {
    !rebooting && links < (paired + 1).min(most)
}

/// Whether a link is a guest's: on a public node, neither a paired
/// phone's nor one that pairs.
pub fn guest(public: bool, pairing: bool, paired: bool) -> bool {
    public && !pairing && !paired
}

/// How long a link neither paired nor pairing lasts, µs: the ATT
/// transaction's timeout, 30 s (Bluetooth Core Vol 3 Part F §3.3.3),
/// longer than a guest's errand, a tag, a message and a few reads, and
/// than a phone takes from connecting to the code that starts its
/// pairing (spec "Phone link", Pairing).
pub const UNPAIRED_US: u64 = 30_000_000;

/// The Security Manager's timeout, µs, 30 s (Vol 3 Part H §3.4): the
/// longest a pairing waits for its next message. The timer starts again
/// at each, so it bounds a pause, not a pairing.
pub const SMP_TIMEOUT_US: u64 = 30_000_000;

/// How long a link may go on pairing from its code shown, µs: the
/// person's Security Manager timeout to type the code, and as long again
/// for the exchange after it, some tens of messages that take some
/// seconds at the connection intervals phones ask for.
pub const PAIRING_US: u64 = 2 * SMP_TIMEOUT_US;

/// When a link that `began`, its pairing's code shown at `code`, if one
/// is, ends unless it is `paired`, µs on one clock: a link neither paired
/// nor pairing [`UNPAIRED_US`] after it began, one pairing [`PAIRING_US`]
/// after its code was shown, whatever the node's public setting; a
/// paired phone's keeps its link.
pub fn ends_at(paired: bool, began: u64, code: Option<u64>) -> Option<u64> {
    match (paired, code) {
        (true, _) => None,
        (false, Some(c)) => Some(c + PAIRING_US),
        (false, None) => Some(began + UNPAIRED_US),
    }
}

/// When a link's task is to look again: when the turn ends, or the link's
/// time does, whichever is first.
pub fn wake_at<T: Ord>(turn_ends: Option<T>, link_ends: Option<T>) -> Option<T> {
    match (turn_ends, link_ends) {
        (Some(t), Some(g)) => Some(t.min(g)),
        (t, g) => t.or(g),
    }
}

/// The node's loop's answer to a request a link hands it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Taken,
    /// Not taken, or refused.
    Not,
    /// Refused for want of airtime now: the bucket cannot pay for it.
    NoAirtime,
}

/// The loop's answer to a write's request, or none when the loop did not
/// take it in time, which every write answers 0x0E, unlikely error (spec
/// "The service"): no state of the node, so the phone may write again.
pub fn in_time(answer: Option<Answer>) -> Result<Answer, u8> {
    answer.ok_or(bark_link::att::UNLIKELY)
}

/// What a write whose request the loop takes whenever it is handed one is
/// answered (map point, clock, a neighbour's ask): an answer other than
/// taken says the loop did not take it, as [`in_time`] does.
pub fn done(answer: Answer) -> Result<(), u8> {
    match answer {
        Answer::Taken => Ok(()),
        Answer::Not | Answer::NoAirtime => Err(bark_link::att::UNLIKELY),
    }
}

/// What Send is answered (spec "Sending"): not ready when the node takes
/// no message from the phone now.
pub fn sent(answer: Answer) -> Result<(), u8> {
    match answer {
        Answer::Taken => Ok(()),
        Answer::Not | Answer::NoAirtime => Err(bark_link::att::NOT_READY),
    }
}

/// What a phone's confirmation through Inbox is answered, by whether its
/// place moved (spec "Receiving"): an ID not among the phone's messages
/// changes nothing and is answered 0x13.
pub fn confirmed(moved: bool) -> Result<(), u8> {
    match moved {
        true => Ok(()),
        false => Err(bark_link::att::VALUE_NOT_ALLOWED),
    }
}

/// What the empty Ask is answered, by the node's answer to the scan
/// (spec "The neighbour map", Ask): 0x83 when the bucket cannot pay for
/// the burst, 0x80 when it begins none for another reason, so that the
/// app shows no search that is not on the air.
pub fn scanned(answer: Answer) -> Result<(), u8> {
    match answer {
        Answer::Taken => Ok(()),
        Answer::NoAirtime => Err(bark_link::att::NO_AIRTIME),
        Answer::Not => Err(bark_link::att::NOT_READY),
    }
}

/// Another link, as [`second_guest`] sees it.
#[derive(Clone, Copy, Debug)]
pub struct Other {
    pub live: bool,
    pub paired: bool,
    /// It wrote a recipient tag.
    pub tagged: bool,
}

/// Whether a link that writes its recipient tag is a second guest, to be
/// closed: not a paired phone's, while another link is a guest's that
/// wrote its tag. The other links are the paired phones' to take.
pub fn second_guest(paired: bool, others: impl IntoIterator<Item = Other>) -> bool {
    !paired && others.into_iter().any(|o| o.live && !o.paired && o.tagged)
}

/// A link, as [`doing`] sees it.
#[derive(Clone, Copy, Debug)]
pub struct Doing {
    pub live: bool,
    /// A reply or a notification is on its way to its phone, one waits
    /// to be sent, or a pairing runs on it.
    pub busy: bool,
}

/// What the links are doing: mid-way through what a reset would cut, a
/// request the node has not answered or whose answer is not yet sent
/// (`asking`), or a link that is busy; idle with a link up and none of
/// these, however long it stays; or no link at all.
pub fn doing(asking: bool, links: impl IntoIterator<Item = Doing> + Clone) -> Links {
    let live = || links.clone().into_iter().filter(|l| l.live);
    let mid_way = asking || live().any(|l| l.busy);
    match (mid_way, live().next()) {
        (true, _) => Links::MidWay,
        (false, Some(_)) => Links::Idle,
        (false, None) => Links::None,
    }
}

#[cfg(test)]
mod tests {
    /// A read of one value is told by handle, among several, or by its
    /// type over a range that holds it.
    #[test]
    fn a_read_of_a_value_is_told_however_it_reads() {
        use super::{reads, Access};
        let by_type = |start, end| Access::ByType {
            start,
            end,
            open_type: true,
        };
        assert!(reads(7, Access::One(7), false));
        assert!(!reads(7, Access::One(8), false));
        assert!(reads(7, Access::Several(&[3, 0, 7, 0]), false));
        assert!(!reads(7, Access::Several(&[3, 0, 8, 0]), false));
        assert!(reads(7, by_type(1, 9), true));
        assert!(!reads(7, by_type(1, 9), false));
        assert!(!reads(7, by_type(8, 9), true));
        assert!(!reads(7, Access::Other, true));
    }

    /// A request the loop did not take in time is answered 0x0E, whatever
    /// the write, and no state of the node.
    #[test]
    fn a_request_not_taken_in_time_is_0x0e() {
        use super::{in_time, Answer};
        assert_eq!(in_time(None), Err(0x0E));
        for a in [Answer::Taken, Answer::Not, Answer::NoAirtime] {
            assert_eq!(in_time(Some(a)), Ok(a));
        }
    }

    /// A request the loop takes whenever handed one, not taken, is not
    /// answered as a state of the node.
    #[test]
    fn a_request_never_refused_not_taken_is_0x0e() {
        assert_eq!(super::done(Answer::Taken), Ok(()));
        assert_eq!(super::done(Answer::Not), Err(0x0E));
    }

    /// A message not taken is not ready: the node takes none now.
    #[test]
    fn a_message_not_taken_is_not_ready() {
        assert_eq!(super::sent(Answer::Taken), Ok(()));
        assert_eq!(super::sent(Answer::Not), Err(0x80));
    }

    /// A confirmation that moved nothing is answered as an ID not among
    /// the phone's messages.
    #[test]
    fn a_confirmation_that_moved_nothing_is_0x13() {
        use super::confirmed;
        assert_eq!(confirmed(true), Ok(()));
        assert_eq!(confirmed(false), Err(0x13));
    }

    /// A scan taken is answered Ok.
    #[test]
    fn a_scan_taken_is_answered_ok() {
        assert_eq!(super::scanned(Answer::Taken), Ok(()));
    }

    /// A scan the bucket cannot pay for is answered no airtime, which the
    /// app tells the person as such.
    #[test]
    fn a_scan_refused_for_airtime_is_0x83() {
        assert_eq!(super::scanned(Answer::NoAirtime), Err(0x83));
    }

    /// A scan refused for another reason is answered not ready.
    #[test]
    fn a_scan_refused_otherwise_is_not_ready() {
        assert_eq!(super::scanned(Answer::Not), Err(0x80));
    }

    use super::*;

    const OPEN: [u16; 3] = [3, 7, 8];

    #[test]
    fn a_private_node_keeps_the_open_handles_from_a_link_that_is_no_phones() {
        let several = |h: &[u16]| -> Vec<u8> { h.iter().flat_map(|h| h.to_le_bytes()).collect() };
        let open_two = several(&[2, 7]);
        let closed_two = several(&[2, 9]);
        let by_type = |start, end, open_type| Access::ByType {
            start,
            end,
            open_type,
        };
        // (paired, public, access) -> allowed
        let table: [(bool, bool, Access<'_>, bool); 14] = [
            (false, false, Access::One(3), false),
            (false, false, Access::One(4), true),
            (false, false, Access::Several(&open_two), false),
            (false, false, Access::Several(&closed_two), true),
            (false, false, by_type(1, 5, true), false),
            (false, false, by_type(4, 6, true), true),
            (false, false, by_type(1, 0xffff, false), true),
            (false, false, by_type(8, 8, true), false),
            (false, false, Access::Other, true),
            (true, false, Access::One(3), true),
            (true, false, by_type(1, 0xffff, true), true),
            (false, true, Access::One(3), true),
            (false, true, Access::Several(&open_two), true),
            (false, true, by_type(1, 0xffff, true), true),
        ];
        for (paired, public, access, want) in table {
            assert_eq!(
                allowed(paired, public, &OPEN, access),
                want,
                "paired {paired} public {public} {access:?}"
            );
        }
    }

    #[test]
    fn a_link_more_than_the_paired_phones_and_never_more_than_the_most() {
        // (links, paired) -> takes, of at most 9
        for (links, paired, takes) in [
            (0, 0, true),
            (1, 0, false),
            (1, 1, true),
            (2, 1, false),
            (8, 8, true),
            (8, 9, true),
            (9, 9, false),
            (9, 12, false),
        ] {
            assert_eq!(
                takes_link(links, paired, 9, false),
                takes,
                "{links} {paired}"
            );
            // From a phone's reboot's answer to the reset, none.
            assert!(!takes_link(links, paired, 9, true));
        }
    }

    #[test]
    fn a_guest_is_a_public_nodes_link_that_neither_pairs_nor_is_paired() {
        // (public, pairing, paired) -> guest
        for (public, pairing, paired, g) in [
            (true, false, false, true),
            (true, true, false, false),
            (true, false, true, false),
            (false, false, false, false),
        ] {
            assert_eq!(guest(public, pairing, paired), g);
        }
    }

    #[test]
    fn a_link_not_paired_ends_30_s_after_it_began_and_one_pairing_60_s_after_its_code() {
        // (paired, began, code) -> ends
        for (paired, began, code, ends) in [
            (true, 0, None, None),
            (true, 0, Some(5), None),
            (false, 0, None, Some(30_000_000)),
            (false, 7, None, Some(30_000_007)),
            (false, 0, Some(4_000_000), Some(64_000_000)),
        ] {
            assert_eq!(ends_at(paired, began, code), ends);
        }
    }

    #[test]
    fn a_pairing_has_the_persons_30_s_and_as_long_again() {
        assert_eq!(UNPAIRED_US, 30_000_000);
        assert_eq!(PAIRING_US, 60_000_000);
        // A pairing that fails is neither: its link's 30 s, long past.
        assert_eq!(ends_at(false, 0, None), Some(UNPAIRED_US));
    }

    #[test]
    fn a_link_wakes_at_the_first_of_its_ends() {
        for (turn, guest, at) in [
            (None, None, None),
            (Some(5), None, Some(5)),
            (None, Some(7), Some(7)),
            (Some(5), Some(7), Some(5)),
            (Some(9), Some(7), Some(7)),
        ] {
            assert_eq!(wake_at(turn, guest), at);
        }
    }

    #[test]
    fn one_guest_with_a_tag_at_a_time() {
        let other = |live, paired, tagged| Other {
            live,
            paired,
            tagged,
        };
        // (paired, others) -> a second guest
        let table: [(bool, &[Other], bool); 6] = [
            (false, &[], false),
            (false, &[other(true, false, true)], true),
            (false, &[other(true, false, false)], false),
            (false, &[other(false, false, true)], false),
            (false, &[other(true, true, true)], false),
            (true, &[other(true, false, true)], false),
        ];
        for (paired, others, second) in table {
            assert_eq!(second_guest(paired, others.iter().copied()), second);
        }
    }

    #[test]
    fn the_links_are_mid_way_while_anything_would_be_cut() {
        let link = |live, busy| Doing { live, busy };
        // (asking, links) -> doing
        let table: [(bool, &[Doing], Links); 7] = [
            (false, &[], Links::None),
            (true, &[], Links::MidWay),
            (false, &[link(false, true)], Links::None),
            (false, &[link(true, false)], Links::Idle),
            (false, &[link(true, false), link(true, true)], Links::MidWay),
            (true, &[link(true, false)], Links::MidWay),
            (false, &[link(false, true), link(true, false)], Links::Idle),
        ];
        for (asking, links, want) in table {
            assert_eq!(doing(asking, links.iter().copied()), want);
        }
    }
}
