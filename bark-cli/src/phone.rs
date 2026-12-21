//! What the tool does over a link that is up, as the app does it, above
//! any transport (spec "Phone link"): the node's settings, its neighbour
//! map and records, and the messages it takes and holds. Setting the link
//! up is [`crate::connect`].

use std::time::Duration;

use bark_app_layer::Address;
use bark_link::neighbours::{self, Header, Neighbour};
use bark_link::phones::{self, Parts, PhonesWrite, RECORDS};
use bark_link::{att, Answer, Ask, MapPoint, Node, NodeTime, Public, PublicWrite, Status};
use bark_link::{GivenBack, Why};
use bark_proto::{NodeId, Position, WireId};

use crate::connect::{here, Select};
use crate::link::{id_text, Char, Error, Link, Result};

/// How long the tool waits for an answer to an ask before it asks again,
/// and how many asks it makes: the app's (`bark-app/lib/asks.dart`), 2 s
/// for an ask and its answer over a loaded channel, three asks.
const ASK_WAIT: Duration = Duration::from_secs(2);
const ASK_ROUNDS: usize = 3;

/// How long a ping waits after its write before it reads the neighbours:
/// a relay's burst on a clear band and the time after its last heartbeat
/// until every answer is in, 273 + 3 767.9 ms (spec "Heartbeat").
pub const PING_WAIT: Duration = Duration::from_micros(
    bark_proto::node::BURST_CLEAR.as_micros()
        + bark_proto::node::burst_tail(&bark_proto::Config::DEFAULT).as_micros(),
);

pub fn status<L: Link>(l: &mut L) -> Result<Status> {
    Status::decode(&l.read(Char::Status)?)
        .map_err(|_| Error::Other("the node's Status value is too short".into()))
}

/// Whether the link ends within `wait`.
pub(crate) fn ends<L: Link>(l: &mut L, wait: Duration) -> bool {
    let until = std::time::Instant::now() + wait;
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match l.notified(left) {
            Err(Error::Ended) => return true,
            Ok(None) => return false,
            _ => {}
        }
    }
}

/// The neighbour table, page by page (spec "The neighbour map"): the
/// header of the last page and every neighbour.
pub fn neighbours<L: Link>(l: &mut L) -> Result<(Header, Vec<Neighbour>)> {
    let mut list = Vec::new();
    let mut slot = 0u8;
    loop {
        l.write(Char::Neighbours, &[slot])?;
        let page = l.read(Char::Neighbours)?;
        let (header, entries) = neighbours::decode(&page)
            .map_err(|_| Error::Other("the node's Neighbours page is malformed".into()))?;
        list.extend(entries);
        // 0 ends the table; slots only grow, so a node naming one already
        // read would otherwise loop.
        if header.next <= slot {
            return Ok((header, list));
        }
        slot = header.next;
    }
}

/// The neighbour `sel` names: a whole ID as it is, a part of one among the
/// node's neighbours.
pub fn neighbour<L: Link>(l: &mut L, sel: &Select) -> Result<NodeId> {
    if let Some(id) = sel.whole() {
        return Ok(id);
    }
    let (_, list) = neighbours(l)?;
    let mut matching: Vec<NodeId> = list
        .iter()
        .map(|n| n.id)
        .filter(|&id| sel.matches(id))
        .collect();
    match matching.len() {
        0 => Err(Error::Other(format!("the node has no neighbour {sel}"))),
        1 => Ok(matching.remove(0)),
        _ => Err(Error::Other(format!(
            "{sel} names more than one neighbour: give more of the ID"
        ))),
    }
}

/// Asks who is in reach of the node (spec "The neighbour map", Ask): it
/// bursts, and the relays in reach answer it; the neighbour table `wait`
/// after the write.
pub fn ping<L: Link>(l: &mut L, wait: Duration) -> Result<(Header, Vec<Neighbour>)> {
    l.write(Char::Ask, Ask::Scan.encode())
        .map_err(|e| match e {
            Error::Att(att::NOT_READY) => Error::Other(
                "the node began no burst: it has no position to send, or it is turning sleepy"
                    .into(),
            ),
            e => e,
        })?;
    std::thread::sleep(wait);
    neighbours(l)
}

/// Asks the neighbour `id` for its status, through the node
/// (spec "The neighbour map", Ask), as the app does: up to [`ASK_ROUNDS`]
/// asks, each waited for [`ASK_WAIT`].
pub fn ask<L: Link>(l: &mut L, id: NodeId) -> Result<Answer> {
    l.subscribe(Char::Ask)?;
    for _ in 0..ASK_ROUNDS {
        l.write(Char::Ask, Ask::Neighbour(id).encode())?;
        let until = std::time::Instant::now() + ASK_WAIT;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match l.notified(left)? {
                None => break,
                Some((Char::Ask, v)) => {
                    if let Ok(Some(a)) = Answer::decode(&v) {
                        if a.from == id {
                            return Ok(a);
                        }
                    }
                }
                Some(_) => {}
            }
        }
    }
    Err(Error::Other(format!(
        "{} did not answer {ASK_ROUNDS} asks",
        id_text(id)
    )))
}

pub fn clock<L: Link>(l: &mut L) -> Result<NodeTime> {
    NodeTime::decode(&l.read(Char::Clock)?)
        .map_err(|_| Error::Other("the node's Clock value is malformed".into()))
}

/// Sets the node's map point, or clears it with none, and reads Status.
pub fn map_point<L: Link>(l: &mut L, at: Option<Position>) -> Result<Status> {
    let mut b = [0; MapPoint::MAX_LEN];
    let len = match at {
        Some(p) => MapPoint::Set(p),
        None => MapPoint::Clear,
    }
    .encode(&mut b);
    l.write(Char::MapPoint, &b[..len])?;
    status(l)
}

/// Makes the node public or private, if `set`, and reads it back.
pub fn public<L: Link>(l: &mut L, set: Option<bool>) -> Result<bool> {
    if let Some(p) = set {
        l.write(Char::Public, &PublicWrite::Set(Public(p)).encode())?;
    }
    Public::decode(&l.read(Char::Public)?)
        .map(|p| p.0)
        .map_err(|_| Error::Other("the node's Public value is malformed".into()))
}

/// A record as the tool keeps it from a Phones read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub number: u16,
    pub paired: bool,
    pub home: bool,
    pub linked: bool,
    pub mine: bool,
    pub owner: bool,
    pub tag: Option<u8>,
    pub day: u16,
    pub name: String,
}

/// Reads of the phones list that may each find it changed before the tool
/// gives up on a still list.
const PHONES_TRIES: usize = 4;

/// The node's records, page by page, read again while Status's `phones`
/// moved since the first page (spec "Phones").
pub fn phones<L: Link>(l: &mut L) -> Result<Vec<Record>> {
    for _ in 0..PHONES_TRIES {
        let at = status(l)?.phones;
        let mut all = Vec::new();
        let mut from = 0u8;
        loop {
            let mut b = [0; PhonesWrite::MAX_LEN];
            let len = PhonesWrite::From(from).encode(&mut b);
            l.write(Char::Phones, &b[..len])?;
            let page = l.read(Char::Phones)?;
            let mut out = [None; RECORDS];
            let (next, n) = phones::decode_page(&page, &mut out)
                .map_err(|_| Error::Other("the node's Phones page is malformed".into()))?;
            all.extend(out[..n].iter().flatten().map(|r| Record {
                number: r.number,
                paired: r.paired,
                home: r.home,
                linked: r.linked,
                mine: r.mine,
                owner: r.owner,
                tag: r.tag,
                day: r.day,
                name: String::from_utf8_lossy(r.name).into_owned(),
            }));
            // A next place at or before the last guards against a loop.
            if next <= from {
                break;
            }
            from = next;
        }
        if status(l)?.phones == at {
            return Ok(all);
        }
    }
    Err(Error::Other(
        "the node's phones kept changing while they were read".into(),
    ))
}

/// What a paired phone changes of a record at the node (spec "Phones").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Remove these parts of it.
    Remove(Parts),
    /// Make its key the owner's.
    Owner,
}

/// Changes the record numbered `number`: the node draws a code on its
/// screen, `code` gives it as the person reads it there, and the node
/// takes the change only with it (spec "Phones").
pub fn change<L: Link>(
    l: &mut L,
    number: u16,
    what: Change,
    code: impl FnOnce() -> Result<u32>,
) -> Result<()> {
    let mut b = [0; PhonesWrite::MAX_LEN];
    let len = PhonesWrite::Code.encode(&mut b);
    l.write(Char::Phones, &b[..len])?;
    let code = code()?;
    let write = match what {
        Change::Remove(parts) => PhonesWrite::Remove {
            number,
            parts,
            code,
        },
        Change::Owner => PhonesWrite::Owner { number, code },
    };
    let len = write.encode(&mut b);
    l.write(Char::Phones, &b[..len]).map_err(|e| match e {
        Error::Att(att::REFUSED) => Error::Other(
            "refused: not the code on the node's screen, or typed after its 30 s; ask again".into(),
        ),
        Error::Att(att::VALUE_NOT_ALLOWED) => {
            Error::Other(format!("no record {number} holds that; nothing changed"))
        }
        e => e,
    })
}

/// How long an app with a message waits for ready after asking for the
/// turn, before it asks again: a ban for each of the eight other links,
/// 8 × 1.58 s (spec "Sending").
const READY_WAIT: Duration = Duration::from_millis(12_640);

/// Asks for the turn before a paired phone gives up: a choice, about a
/// minute of [`READY_WAIT`]s, as a person at a terminal waits; the app,
/// which holds a queue, waits for as long as its link lasts.
const SEND_ASKS: usize = 5;

/// How long a guest's link lasts: the node ends a link that is neither
/// paired nor pairing 30 s after it began, the ATT transaction's timeout
/// (spec "Phone link", Pairing, Links; "Public nodes").
const GUEST_LINK: Duration = Duration::from_secs(30);

/// Asks for the turn a guest makes: those that begin within its link, one
/// each [`READY_WAIT`], three. The link ends in the last one's wait; a
/// guest cannot wait longer.
const GUEST_ASKS: usize = GUEST_LINK.as_millis().div_ceil(READY_WAIT.as_millis()) as usize;

/// Hands the node a message for `dst` (spec "Sending"), its notify bit
/// `notify`: written while the node takes one; answered not ready,
/// the tool waits for ready, which Status notifies, and asks again if it
/// has not come within [`READY_WAIT`], as long as the link lasts for a
/// `guest`. Its ID, by which a message given back and a notice are named.
pub fn send<L: Link>(
    l: &mut L,
    dst: Address,
    payload: &[u8],
    notify: bool,
    guest: bool,
) -> Result<WireId> {
    let s = bark_link::Send {
        notify,
        dst_pos: dst.position,
        dst_id: dst.node,
        payload,
    };
    let mut b = [0; bark_link::Send::MAX_LEN];
    let len = s.encode(&mut b);
    // A guest's link ends before its last ask's wait, and Status and Given
    // back can no longer be read: what they said after the first answer
    // not ready, Status as notified since, tells why then.
    let mut known = None;
    match ask_turn(l, &b[..len], guest, &mut known) {
        Ok(true) => Ok(s.msg_id()),
        Ok(false) => {
            let (s, g) = (status(l).ok(), given_back(l).ok().flatten());
            Err(Error::Other(format!(
                "the node took no message: {}; try again",
                why_not(s, g)
            )))
        }
        Err(Error::Ended) if guest => Err(Error::Other(format!(
            "the node ended this guest's link, {} s after it began, before it took the message{}; try again",
            GUEST_LINK.as_secs(),
            known.map_or(String::new(), |(s, g)| format!(": {}", why_not(s, g)))
        ))),
        Err(e) => Err(e),
    }
}

/// Writes Send, the message `v`, and asks again while the node answers
/// not ready, [`SEND_ASKS`] times, or a guest's [`GUEST_ASKS`]: whether
/// the node took it. For a guest, `known` is what Status and Given back
/// said after the first answer not ready.
fn ask_turn<L: Link>(
    l: &mut L,
    v: &[u8],
    guest: bool,
    known: &mut Option<(Option<Status>, Option<GivenBack>)>,
) -> Result<bool> {
    l.subscribe(Char::Status)?;
    for _ in 0..if guest { GUEST_ASKS } else { SEND_ASKS } {
        match l.write(Char::Send, v) {
            Ok(()) => return Ok(true),
            Err(Error::Att(bark_link::att::NOT_READY)) => {}
            Err(e) => return Err(e),
        }
        if guest && known.is_none() {
            let g = given_back(l)?;
            let s = status(l)?;
            *known = Some((Some(s), g));
            // Ready notified before the read was answered is in the value
            // read, and is not notified again.
            if s.ready {
                continue;
            }
        }
        let until = std::time::Instant::now() + READY_WAIT;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            let s = match l.notified(left)? {
                None => break,
                Some((Char::Status, v)) => Status::decode(&v),
                Some(_) => continue,
            };
            let Ok(s) = s else { continue };
            if s.ready {
                break;
            }
            if let Some(k) = known {
                k.0 = Some(s);
            }
        }
    }
    Ok(false)
}

/// Why the node takes no message, as Status and Given back tell it (spec
/// "Sending"): no place and no anchor, a busy wait, no neighbour; else
/// other phones hold its turn.
fn why_not(s: Option<Status>, g: Option<GivenBack>) -> String {
    if s.is_some_and(|s| s.address.is_none() && (!s.sleepy || s.anchorless)) {
        "it has no place yet, and takes none until it has one".to_string()
    } else if let Some(g) = g.filter(|g| g.why == Why::Busy && g.wait_s > 0) {
        format!("it waits out a busy channel, {} s more", g.wait_s)
    } else if g.is_some_and(|g| g.why == Why::NoNeighbour) && s.is_some_and(|s| s.heard == 0) {
        "it hears no neighbour".to_string()
    } else {
        "other phones hold its turn".to_string()
    }
}

/// The message the node gave back to this phone, if any (spec "Sending",
/// Given back).
pub fn given_back<L: Link>(l: &mut L) -> Result<Option<GivenBack>> {
    bark_link::GivenBack::decode(&l.read(Char::GivenBack)?)
        .map_err(|_| Error::Other("the node's Given back value is malformed".into()))
}

/// What the notices told of this phone's messages, newest first (spec
/// "Sending", Notices). A value longer than one read's part is read in
/// several, between which a notice may be put in, so it is read until two
/// reads agree, [`NOTICES_READS`] times at most.
pub fn notices<L: Link>(l: &mut L) -> Result<bark_link::Notices> {
    let mut last = l.read(Char::Notices)?;
    for _ in 1..NOTICES_READS {
        let again = l.read(Char::Notices)?;
        if again == last {
            return bark_link::Notices::decode(&again)
                .map_err(|_| Error::Other("the node's Notices value is malformed".into()));
        }
        last = again;
    }
    Err(Error::Other(
        "the node's Notices changed at every read: try again".into(),
    ))
}

/// Reads of Notices at most (spec "Sending", Notices).
const NOTICES_READS: usize = 3;

/// The ring's items, as many as it holds at most: a bound on a loop of
/// reads that a node answering wrong would make endless.
const RING: usize = 1024;

/// The phone's messages, oldest first: each read from Inbox, kept by
/// `keep`, then confirmed by its ID, the app's word that it has it
/// (spec "Receiving"). A guest first writes `last`, the ID of the last
/// message it kept from this node, if it has one: found, it reads on from
/// there, and answered 0x13, from the oldest (spec "Public nodes"). A
/// confirmation answered 0x13 changed nothing: the ring wrapped past the
/// message between its read and its confirmation, and the next read gives
/// the oldest the node still holds. How many.
pub fn inbox<L: Link>(
    l: &mut L,
    last: Option<WireId>,
    keep: &mut dyn FnMut(WireId, &[u8]) -> Result<()>,
) -> Result<usize> {
    if let Some(id) = last {
        confirm(l, id)?;
    }
    let mut refused = None;
    for n in 0..RING {
        let v = l.read(Char::Inbox)?;
        let Some(m) = bark_link::Message::decode(&v)
            .map_err(|_| Error::Other("the node's Inbox value is malformed".into()))?
        else {
            return Ok(n);
        };
        // One not among the phone's messages read again would be read for
        // ever.
        if refused == Some(m.msg_id) {
            return Err(Error::Other(format!(
                "the node gave message {:08x} again after refusing it",
                m.msg_id.0
            )));
        }
        keep(m.msg_id, m.payload)?;
        refused = (!confirm(l, m.msg_id)?).then_some(m.msg_id);
    }
    Ok(RING)
}

/// Confirm the message with `id` (spec "Receiving"): whether the node
/// took it, false for an ID not among the phone's messages. A node that
/// did not finish in time, 0x0E, moved nothing, and the message is still
/// the oldest: it is confirmed again, [`CONFIRM_TRIES`] times at most.
fn confirm<L: Link>(l: &mut L, id: WireId) -> Result<bool> {
    let mut tries = 1;
    loop {
        match l.write(Char::Inbox, &bark_link::Confirm(id).encode()) {
            Ok(()) => return Ok(true),
            Err(Error::Att(bark_link::att::VALUE_NOT_ALLOWED)) => return Ok(false),
            Err(Error::Att(bark_link::att::UNLIKELY)) if tries < CONFIRM_TRIES => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Writes of one confirmation at most: a node that misses the time it has
/// for one (spec "Receiving") three times running is not answering, and
/// the tool says so.
const CONFIRM_TRIES: usize = 3;

pub(crate) fn home_of<L: Link>(l: &mut L) -> Result<bark_link::home::Home> {
    bark_link::home::Home::decode(&l.read(Char::Home)?)
        .map_err(|_| Error::Other("the node's Home value is malformed".into()))
}

/// Makes the node `n` this person's home with their mailbox `key`, or,
/// with none, forgets it there (spec "Settings", Home); `sent` is this
/// person's next, from which the node takes their fetches. A home is a
/// fixed relay, neither sleepy nor carried, so that its address stays
/// (spec "Mailbox"), and one with no place yet has no address to put on
/// a card: either is refused before the key is written. What Home reads
/// after, and the home's address when set.
pub fn home<L: Link>(
    l: &mut L,
    n: &Node,
    key: Option<[u8; 32]>,
    sent: u32,
) -> Result<(bark_link::home::Home, Option<Address>)> {
    let (set, at) = match key {
        Some(key) => {
            let s = status(l)?;
            if s.sleepy || s.carried {
                return Err(Error::Other(
                    "a home is a node that stays put on power: this one is sleepy or carried"
                        .into(),
                ));
            }
            let at = here(n, &s).ok_or_else(|| {
                Error::Other("the node has no place yet, so it cannot be a home on a card".into())
            })?;
            (bark_link::home::SetHome::Set { key, sent }, Some(at))
        }
        None => (bark_link::home::SetHome::Clear, None),
    };
    let mut b = [0; bark_link::home::SetHome::MAX_LEN];
    let len = set.encode(&mut b);
    l.write(Char::Home, &b[..len])?;
    Ok((home_of(l)?, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect::{pair, paired_link, SCAN_TIME};
    use crate::fake::{FakeNode, FakeRadio};
    use crate::state::State;
    use bark_link::Clock;

    fn id(n: u64) -> NodeId {
        NodeId::from_u64(n)
    }

    const CLOCK: Clock = Clock {
        utc_s: 1_795_000_000,
        offset_min: 60,
    };

    fn sel(s: &str) -> Select {
        s.parse().unwrap()
    }

    #[test]
    fn the_neighbour_table_comes_in_pages() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1)).with_neighbours(30)]);
        let mut state = State::in_memory();
        pair(
            &mut radio,
            &mut state,
            &sel("1"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        let (_, mut l) = paired_link(&mut radio, &mut state, &sel("1"), CLOCK).unwrap();
        let (header, list) = neighbours(&mut l).unwrap();
        assert_eq!(list.len(), 30);
        assert_eq!(header.floor_dbm, -110);
        assert_eq!(list[29].id, id(0xbb00_0000_0000 + 30));
        assert_eq!(neighbour(&mut l, &sel("1e")).unwrap(), id(0xbb00_0000_001e));
        let a = ask(&mut l, id(0xbb00_0000_0002)).unwrap();
        assert_eq!(a.status.version, 46);
        let e = ask(&mut l, id(0xbb00_0000_0001)).unwrap_err();
        assert!(e.to_string().contains("did not answer"), "{e}");
        assert_eq!(radio.nodes[0].borrow().bursts, 0);
        let (_, list) = ping(&mut l, Duration::ZERO).unwrap();
        assert_eq!(list.len(), 30);
        assert_eq!(radio.nodes[0].borrow().bursts, 1);
    }

    /// The node notified ready as the tool subscribed, and the turn went
    /// to another phone before the tool wrote: that ready is from before
    /// the write it answered not ready, and ends no wait.
    #[test]
    fn a_ready_from_before_the_write_ends_no_wait() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        let mut state = State::in_memory();
        pair(
            &mut radio,
            &mut state,
            &sel("1"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        let (_, mut l) = paired_link(&mut radio, &mut state, &sel("1"), CLOCK).unwrap();
        {
            let mut n = radio.nodes[0].borrow_mut();
            n.turn_passes = true;
            n.takes = Some(0);
        }
        let dst = Address {
            position: Position::from_degrees(50.4, 30.6),
            node: id(3),
        };
        let e = send(&mut l, dst, &[0x20, 0], true, false).unwrap_err();
        assert!(e.to_string().contains("other phones hold its turn"), "{e}");
        // Every ask waited for its whole time, less what the computer's
        // clock ran between.
        let waited = READY_WAIT * SEND_ASKS as u32;
        assert!(waited - radio.clock.get() < Duration::from_millis(100));
    }

    /// A guest asks for the turn while its link lasts, three times, the
    /// last cut by the link's end, which it tells as that.
    #[test]
    fn a_guest_waits_for_the_turn_while_its_link_lasts() {
        assert_eq!(GUEST_ASKS, 3);
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        radio.nodes[0].borrow_mut().takes = Some(0);
        let mut l = crate::connect::guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        crate::connect::attach_guest(&mut l, &mut State::in_memory(), 0).unwrap();
        let dst = Address {
            position: Position::from_degrees(50.4, 30.6),
            node: id(3),
        };
        let e = send(&mut l, dst, &[0x20, 0], true, true).unwrap_err();
        assert!(e.to_string().contains("ended this guest's link"), "{e}");
        assert_eq!(radio.clock.get(), GUEST_LINK);
    }

    #[test]
    fn a_ping_waits_for_the_answers_of_a_burst() {
        assert_eq!(PING_WAIT, Duration::from_micros(4_040_880));
    }

    /// A record changes only with the code the node shows: a home is
    /// removed and the owner made with it, and neither without.
    #[test]
    fn a_record_changes_with_the_node_s_code_alone() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1)).with_other_phone()]);
        let mut state = State::in_memory();
        pair(
            &mut radio,
            &mut state,
            &sel("1"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        let (n, mut l) = paired_link(&mut radio, &mut state, &sel("1"), CLOCK).unwrap();
        home(&mut l, &n, Some([7; 32]), CLOCK.utc_s).unwrap();
        let mine = |l: &mut _| phones(l).unwrap().into_iter().find(|r| r.mine).unwrap();
        let me = mine(&mut l);
        assert!(me.home);
        let part = Change::Remove(Parts {
            bond: false,
            home: true,
        });
        let e = change(&mut l, me.number, part, || Ok(1)).unwrap_err();
        assert!(e.to_string().contains("refused"), "{e}");
        assert!(mine(&mut l).home);
        let e = change(&mut l, 999, part, || Ok(123_456)).unwrap_err();
        assert!(e.to_string().contains("no record 999"), "{e}");
        change(&mut l, me.number, part, || Ok(123_456)).unwrap();
        assert!(!mine(&mut l).home);
        home(&mut l, &n, Some([7; 32]), CLOCK.utc_s + 1).unwrap();
        let other = phones(&mut l)
            .unwrap()
            .into_iter()
            .find(|r| !r.mine)
            .unwrap();
        assert!(mine(&mut l).owner && !other.home);
        let e = change(&mut l, other.number, Change::Owner, || Ok(123_456)).unwrap_err();
        assert!(e.to_string().contains("holds that"), "{e}");
    }

    #[test]
    fn the_phones_list_names_this_computer() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1)).with_other_phone()]);
        let mut state = State::in_memory();
        pair(
            &mut radio,
            &mut state,
            &sel("1"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        let (_, mut l) = paired_link(&mut radio, &mut state, &sel("1"), CLOCK).unwrap();
        let list = phones(&mut l).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Olga");
        assert!(list[1].mine && list[1].paired);
        let s = map_point(&mut l, Some(Position::from_degrees(59.2, 18.2))).unwrap();
        assert!(s.map_point);
        let t = clock(&mut l).unwrap();
        assert_eq!(t.utc_s, CLOCK.utc_s);
    }
}
