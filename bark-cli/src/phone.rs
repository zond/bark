//! What the tool does with a node, as the app does it, above any
//! transport (spec "Phone link").

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use bark_link::neighbours::{self, Header, Neighbour};
use bark_link::phones::{self, Parts, PhonesWrite, RECORDS};
use bark_link::Why;
use bark_link::{att, Answer, Ask, Clock, MapPoint, Node, NodeTime, Public, PublicWrite, Status};
use bark_proto::{NodeId, Position};

use crate::link::{id_text, Char, Error, Found, Link, Reach, Result, Transport};
use crate::person::{self, Me};
use crate::state::{Paired, State};
use bark_app_layer::Address;
use bark_proto::WireId;

/// A node's advertising interval, 1022.5 ms (spec "Phone link", Finding
/// the node).
const ADVERTISING_US: u64 = 1_022_500;

/// How long a scan looks for nodes: ten advertising intervals, so that a
/// node whose advertisements are missed now and then is still heard, as
/// the app's look for one node waits.
pub const SCAN_TIME: Duration = Duration::from_micros(10 * ADVERTISING_US);

/// How long a scan for a part of an ID listens on after it first hears a
/// node that ends so, for another that ends so too: two advertising
/// intervals, in which a node in reach that the radio hears well
/// advertises twice.
const SETTLE: Duration = Duration::from_micros(2 * ADVERTISING_US);

/// Attempts to connect before the tool gives up: the first and one more, a
/// choice. Each is long, as long as BlueZ's own (`bluez.rs`); the second
/// is for an attempt BlueZ ended early.
const CONNECT_TRIES: usize = 2;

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

/// How long the tool waits for the link to end after an unpairing write
/// that failed: the longest supervision timeout, 32 s (Vol 6 Part B
/// §4.5.2), by which a link the node ended is over for this side too, as
/// the app waits.
const UNPAIR_END: Duration = Duration::from_secs(32);

/// Reads of the phones list that may each find it changed before the tool
/// gives up on a still list.
const PHONES_TRIES: usize = 4;

/// A node as the person names it: its ID's twelve hex digits, or the last
/// few of them, as long as one node ends so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Select(String);

impl FromStr for Select {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Select, String> {
        let s = s.strip_prefix(bark_link::NAME_PREFIX).unwrap_or(s);
        let whole = 2 * NodeId::LEN;
        if s.is_empty() || s.len() > whole || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "{s:?} is not a node's ID: up to {whole} hex digits"
            ));
        }
        Ok(Select(s.to_ascii_lowercase()))
    }
}

impl fmt::Display for Select {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Select {
    pub fn matches(&self, id: NodeId) -> bool {
        id_text(id).ends_with(&self.0)
    }

    /// Names one node by all of its ID.
    fn whole(&self) -> Option<NodeId> {
        (self.0.len() == 2 * NodeId::LEN)
            .then(|| NodeId::from_u64(u64::from_str_radix(&self.0, 16).expect("hex digits")))
    }
}

/// The nodes in reach, strongest first.
pub fn scan<T: Transport>(t: &mut T, time: Duration) -> Result<Vec<Found>> {
    let mut found = t.scan(time, &mut |_, _| false)?;
    found.sort_by(|a, b| b.rssi.cmp(&a.rssi).then(a.id.0.cmp(&b.id.0)));
    Ok(found)
}

/// The one node `sel` names among those in reach. A whole ID ends the
/// scan as soon as its node is heard; a part of one [`SETTLE`] after a
/// node that ends so was heard, if no other has been.
pub fn find<T: Transport>(t: &mut T, sel: &Select, time: Duration) -> Result<Found> {
    // A node the transport holds, the only one `sel` names among them, is
    // connected to without a scan: it was heard lately.
    let mut held: Vec<Found> = t
        .known()?
        .into_iter()
        .filter(|f| sel.matches(f.id))
        .collect();
    if held.len() == 1 {
        return Ok(held.remove(0));
    }
    let mut first = None;
    let found = t.scan(time, &mut |f, ran| {
        let n = f.iter().filter(|f| sel.matches(f.id)).count();
        let since = *first.get_or_insert(ran);
        if n == 0 {
            first = None;
        }
        n == 1 && (sel.whole().is_some() || ran.saturating_sub(since) >= SETTLE)
    })?;
    let mut matching: Vec<Found> = found.into_iter().filter(|f| sel.matches(f.id)).collect();
    match matching.len() {
        0 => Err(Error::Other(format!(
            "no node {sel} heard in {:.1} s: come nearer, or listen longer (--scan-time 30)",
            time.as_secs_f64()
        ))),
        1 => Ok(matching.remove(0)),
        _ => {
            let ids: Vec<String> = matching.iter().map(|f| id_text(f.id)).collect();
            Err(Error::Other(format!(
                "{sel} names {}: give more of the ID",
                ids.join(", ")
            )))
        }
    }
}

/// What may go better at another try: the radio, not the node's answer.
fn retried(e: &Error) -> bool {
    matches!(
        e,
        Error::TimedOut(_) | Error::Transport(_) | Error::Ended | Error::NoDevice
    )
}

/// What the person is told when another program scans on the radio: its
/// scan takes the radio's time, and on the bench connects then failed,
/// and went through once it stopped (2026-11-21).
pub const OTHERS_SCANNING: &str =
    "another program is scanning for Bluetooth devices, so connecting may fail; closing it helps";

/// Whether another program scans, said to the person if so.
fn others_scanning<T: Transport>(t: &mut T) -> bool {
    let busy = t.others_scanning().unwrap_or(false);
    if busy {
        t.warn(OTHERS_SCANNING);
    }
    busy
}

fn gave_up(id: NodeId, e: &Error, busy: bool) -> Error {
    let advice = match busy {
        true => OTHERS_SCANNING,
        false => "come nearer, or try again",
    };
    Error::Other(format!(
        "could not connect to {} in {CONNECT_TRIES} tries ({e}): {advice}",
        id_text(id)
    ))
}

/// How many scans' time the look for a node may take when the transport
/// no longer holds its device before a new try. While another program's
/// discovery runs, the controller may report the node again only after a
/// while: on the bench, scans of 30 s heard nodes that scans of 10 s
/// missed (2026-11-21). A look ends as soon as the node is heard.
const RETRY_SCANS: u32 = 3;

/// Connects to `found`, heard in a scan for `sel`, trying again on the
/// same device, and looking for the node again only where the transport
/// no longer holds it.
fn connect_heard<T: Transport>(
    t: &mut T,
    sel: &Select,
    time: Duration,
    mut found: Found,
) -> Result<T::Link> {
    let busy = others_scanning(t);
    let mut tries = 1;
    loop {
        match t.connect(&found) {
            Ok(l) => return Ok(l),
            Err(Error::NoDevice) if tries < CONNECT_TRIES => {
                tries += 1;
                found = find(t, sel, time * RETRY_SCANS)?;
            }
            Err(e) if retried(&e) && tries < CONNECT_TRIES => tries += 1,
            Err(e) if retried(&e) => return Err(gave_up(found.id, &e, busy)),
            Err(e) => return Err(e),
        }
    }
}

/// A guest's link to the node `sel` names: a node takes one only while it
/// is public (spec "Phone link", Public). A private node refuses a guest's
/// read for want of a bond, at which BlueZ starts a pairing by itself, so
/// a guest does not connect to one it knows to be private.
pub fn guest<T: Transport>(t: &mut T, sel: &Select, time: Duration) -> Result<T::Link> {
    let found = find(t, sel, time)?;
    if found.public == Reach::Private {
        return Err(Error::Other(format!(
            "{} is private: only its paired phones use it",
            id_text(found.id)
        )));
    }
    connect_heard(t, sel, time, found)
}

/// Node, the link's first read: the node, and whether it and this tool
/// serve each other (spec "Phone link", Versions), whose answer the node
/// gives too as the phone writes Recipient.
pub fn node<L: Link>(l: &mut L) -> Result<Node> {
    Node::decode(&l.read(Char::Node)?)
        .map_err(|_| Error::Other("the node's Node value is too short".into()))
}

/// Whether the node `n` and this tool serve each other; if not, which of
/// them to update.
pub fn served(n: &Node) -> Result<()> {
    if bark_link::compatible(n.version, n.oldest) {
        return Ok(());
    }
    let side = if n.version < bark_link::OLDEST {
        "the node needs newer firmware"
    } else {
        "the node needs a newer tool"
    };
    Err(Error::Other(format!(
        "{side}: it speaks link version {}, oldest {}; this tool {}, oldest {}",
        n.version,
        n.oldest,
        bark_link::VERSION,
        bark_link::OLDEST
    )))
}

pub fn status<L: Link>(l: &mut L) -> Result<Status> {
    Status::decode(&l.read(Char::Status)?)
        .map_err(|_| Error::Other("the node's Status value is too short".into()))
}

/// Node, as a guest's link reads it first. BlueZ keeps the UUIDs a device
/// once advertised, so a node made private since may still look public;
/// it then refuses the read for want of a bond, or ends the link.
pub fn guest_node<L: Link>(l: &mut L) -> Result<Node> {
    match node(l) {
        Err(
            Error::Ended
            | Error::Att(att::INSUFFICIENT_AUTHENTICATION | att::INSUFFICIENT_ENCRYPTION),
        ) => Err(Error::Other(
            "the node refused this guest: it is private now, and only its paired phones use it"
                .into(),
        )),
        n => n,
    }
}

/// Writes Recipient: this person's tag at the node, the tool's link
/// versions, and on a paired phone's link their name (spec "Phone link", The
/// service). The node answers 0x82 and ends the link when it and the
/// tool do not serve each other (spec "Versions").
pub fn recipient<L: Link>(l: &mut L, me: &Me, n: &Node, name: &str) -> Result<()> {
    let r = bark_link::Recipient {
        tag: person::tag(me, n.id),
        version: bark_link::VERSION,
        oldest: bark_link::OLDEST,
        name: bark_link::phones::Name::new(name.as_bytes())
            .map_err(|_| Error::Other("the name is longer than 32 bytes".into()))?,
    };
    let mut b = [0; bark_link::Recipient::MAX_LEN];
    let len = r.encode(&mut b);
    match l.write(Char::Recipient, &b[..len]) {
        Err(Error::Att(bark_link::att::INCOMPATIBLE)) => Err(Error::Other(
            "the node and this tool do not serve each other's link versions: update one".into(),
        )),
        r => r,
    }
}

/// The address messages to this person reach them at while they are
/// linked to the node: the node's ID and the position of its address,
/// once it has one (spec "Addresses").
pub fn here(n: &Node, s: &Status) -> Option<Address> {
    s.address.map(|position| Address {
        position,
        node: n.id,
    })
}

/// Keeps the node the person is linked to for their card
/// (spec "The payload", The card).
fn linked(state: &mut State, n: &Node, s: &Status, now_s: u64) -> Result<()> {
    if let Some(a) = here(n, s) {
        let me = state.me()?;
        me.linked = Some((a, person::sent_of(now_s)));
    }
    state.save()
}

/// A guest's link as the app sets it up: Node, then Recipient with this
/// person's tag and no name, then Status (spec "Phone link", Public).
pub fn attach_guest<L: Link>(l: &mut L, state: &mut State, now_s: u64) -> Result<(Node, Status)> {
    let n = guest_node(l)?;
    served(&n)?;
    recipient(l, state.me()?, &n, "")?;
    let s = status(l)?;
    linked(state, &n, &s, now_s)?;
    Ok((n, s))
}

fn no_longer(id: NodeId) -> Error {
    let id = id_text(id);
    Error::Other(format!(
        "{id} no longer knows this computer: pair again (bark pair {id})"
    ))
}

/// A bonded link that ended as it came up, each try: a stack that does
/// not tell why, as BlueZ before its Disconnected signal, leaves the
/// person to tell a node that removed this computer from one that
/// failed.
fn ended_as_it_came_up(id: NodeId) -> Error {
    let id = id_text(id);
    Error::Other(format!(
        "{id} ended the link as it came up, {CONNECT_TRIES} times: try again; \
         if it removed this computer, pair again (bark pair {id})"
    ))
}

/// A paired phone's link to the node `sel` names, as the app makes one:
/// over the bond, without a scan, as BlueZ finds a bonded device itself;
/// Node read first, which shows whether the node still holds the bond
/// (spec "Phone link", The removed phone); then the computer's time, at
/// every connection (spec "Settings").
pub fn paired_link<T: Transport>(
    t: &mut T,
    state: &mut State,
    sel: &Select,
    clock: Clock,
) -> Result<(Node, T::Link)> {
    let p = state.pick(sel)?;
    if !t.bonded(&p.address)? {
        let id = id_text(p.id);
        return Err(Error::Other(format!(
            "this computer no longer holds its pairing with {id}: pair again (bark pair {id})"
        )));
    }
    let found = Found {
        id: p.id,
        address: p.address.clone(),
        rssi: None,
        public: Reach::Unknown,
        bonded: true,
    };
    let busy = others_scanning(t);
    let mut tries = 1;
    // Only an authentication failure says the node no longer holds the
    // bond; a link lost for any other reason is a failed connect, tried
    // again, as the node still holds the bond.
    let (mut l, n) = loop {
        match t
            .connect(&found)
            .and_then(|mut l| node(&mut l).map(|n| (l, n)))
        {
            Ok(up) => break up,
            Err(
                Error::Authentication
                | Error::Att(att::INSUFFICIENT_AUTHENTICATION | att::INSUFFICIENT_ENCRYPTION),
            ) => return Err(no_longer(p.id)),
            Err(e) if retried(&e) && tries < CONNECT_TRIES => tries += 1,
            Err(Error::Ended) => return Err(ended_as_it_came_up(p.id)),
            Err(e) if retried(&e) => return Err(gave_up(p.id, &e, busy)),
            Err(e) => return Err(e),
        }
    };
    attach_paired(t, &mut l, state, &n, p.id, clock)?;
    // The person's home tells whether it still keeps their mail; a phone
    // paired with it may have removed it (spec "Phones"), which the person
    // is told rather than overruled, as the app does. A node whose flash
    // fails is nobody's home as a read says, and of that nothing is said
    // (spec "Settings", Home).
    let home = state
        .me
        .as_ref()
        .and_then(|m| m.home)
        .filter(|h| h.node == n.id && !n.faults.flash_fails);
    if home.is_some() && !home_of(&mut l)?.mine {
        t.warn(&format!(
            "your home no longer keeps your mail: set it again (bark home {} on)",
            id_text(n.id)
        ));
    }
    Ok((n, l))
}

/// A paired phone's link as the app sets it up: Node read, then Recipient with
/// the person's tag and name, the computer's time, and Status.
fn attach_paired<T: Transport>(
    t: &mut T,
    l: &mut T::Link,
    state: &mut State,
    n: &Node,
    id: NodeId,
    clock: Clock,
) -> Result<()> {
    served(n)?;
    if n.id != id {
        return Err(Error::Other(format!(
            "the node at this address is {}, not {}",
            id_text(n.id),
            id_text(id)
        )));
    }
    let name = state.me()?.name.clone();
    recipient(l, state.me()?, n, &name)?;
    // As the app, the node only shows no time without it: told, and the
    // command goes on.
    match l.write(Char::Clock, &clock.encode()) {
        Err(Error::Ended) => return Err(Error::Ended),
        Err(Error::Att(att::VALUE_NOT_ALLOWED)) => t.warn(&format!(
            "the node did not take this computer's time: its UTC offset, {} min, is none in use",
            clock.offset_min
        )),
        Err(e) => t.warn(&format!("the node did not take this computer's time: {e}")),
        Ok(()) => {}
    }
    let s = status(l)?;
    linked(state, n, &s, u64::from(clock.utc_s))
}

/// Pairs with the node `sel` names (spec "Phone link", Pairing). As the
/// app, only once this computer holds no bond with it: any goes first, as
/// pairing over an old bond fails whatever code is typed.
pub fn pair<T: Transport>(
    t: &mut T,
    state: &mut State,
    sel: &Select,
    time: Duration,
    code: Option<u32>,
    clock: Clock,
) -> Result<Node> {
    let mut found = find(t, sel, time)?;
    if found.bonded || state.paired.iter().any(|p| p.id == found.id) {
        t.forget(&found.address)?;
        state.remove(found.id);
        state.save()?;
        found = find(t, sel, time)?;
    }
    let mut l = connect_heard(t, sel, time, found.clone())?;
    if let Err(e) = l.pair(code) {
        let _ = l.disconnect();
        let _ = t.forget(&found.address);
        return Err(Error::Other(format!(
            "not paired ({e}): a wrong code, too slow, or the node is full (its screen says PHONES FULL)"
        )));
    }
    let n = node(&mut l)?;
    attach_paired(t, &mut l, state, &n, found.id, clock)?;
    state.add(Paired {
        id: found.id,
        address: found.address,
    });
    state.save()?;
    let _ = l.disconnect();
    Ok(n)
}

/// Has the node forget this computer's bond, then forgets its own copy
/// (spec "Public nodes"). The node answers the write and ends the link; a
/// write whose answer the end overtook counts once the link ends.
pub fn unpair<T: Transport>(
    t: &mut T,
    state: &mut State,
    sel: &Select,
    clock: Clock,
) -> Result<NodeId> {
    let p = state.pick(sel)?;
    let (_, mut l) = paired_link(t, &mut *state, sel, clock)?;
    match l.write(Char::Public, &PublicWrite::Unpair.encode()) {
        Ok(()) | Err(Error::Ended) => {}
        Err(e) => {
            if !ends(&mut l, UNPAIR_END) {
                return Err(e);
            }
        }
    }
    drop(l);
    t.forget(&p.address)?;
    state.remove(p.id);
    state.save()?;
    Ok(p.id)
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

/// Asks for the turn before the tool gives up: a choice, about a minute
/// of [`READY_WAIT`]s, as a person at a terminal waits; the app, which
/// holds a queue, waits for as long as its link lasts.
const SEND_ASKS: usize = 5;

/// The link to the node `sel` names: a paired phone's if this computer is
/// paired with it, else a guest's.
pub fn connect<T: Transport>(
    t: &mut T,
    state: &mut State,
    sel: &Select,
    time: Duration,
    clock: Clock,
) -> Result<(Node, T::Link)> {
    if state.pick(sel).is_ok() {
        return paired_link(t, state, sel, clock);
    }
    let mut l = guest(t, sel, time)?;
    let (n, _) = attach_guest(&mut l, state, u64::from(clock.utc_s))?;
    Ok((n, l))
}

/// Hands the node a message for `dst` (spec "Sending"), its notify bit
/// `notify`: written while the node takes one; answered not ready,
/// the tool waits for ready, which Status notifies, and asks again if it
/// has not come within [`READY_WAIT`]. Its ID, by which a message given
/// back and a notice are named.
pub fn send<L: Link>(l: &mut L, dst: Address, payload: &[u8], notify: bool) -> Result<WireId> {
    let s = bark_link::Send {
        notify,
        dst_pos: dst.position,
        dst_id: dst.node,
        payload,
    };
    let mut b = [0; bark_link::Send::MAX_LEN];
    let len = s.encode(&mut b);
    l.subscribe(Char::Status)?;
    for _ in 0..SEND_ASKS {
        match l.write(Char::Send, &b[..len]) {
            Ok(()) => return Ok(s.msg_id()),
            Err(Error::Att(bark_link::att::NOT_READY)) => {}
            Err(e) => return Err(e),
        }
        let until = std::time::Instant::now() + READY_WAIT;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match l.notified(left)? {
                None => break,
                Some((Char::Status, v)) if Status::decode(&v).is_ok_and(|s| s.ready) => break,
                Some(_) => {}
            }
        }
    }
    Err(not_taken(l))
}

/// Why the node took no message in [`SEND_ASKS`] asks, as Status and Given
/// back tell it (spec "Sending"): no place and no anchor, a busy wait, no
/// neighbour; else other phones held its turn.
fn not_taken<L: Link>(l: &mut L) -> Error {
    let s = status(l).ok();
    let g = given_back(l).ok().flatten();
    let why = if s.is_some_and(|s| s.address.is_none() && (!s.sleepy || s.anchorless)) {
        "it has no place yet, and takes none until it has one".to_string()
    } else if let Some(g) = g.filter(|g| g.why == Why::Busy && g.wait_s > 0) {
        format!("it waits out a busy channel, {} s more", g.wait_s)
    } else if g.is_some_and(|g| g.why == Why::NoNeighbour) && s.is_some_and(|s| s.heard == 0) {
        "it hears no neighbour".to_string()
    } else {
        "other phones hold its turn".to_string()
    };
    Error::Other(format!("the node took no message: {why}; try again"))
}

/// The message the node gave back to this phone, if any (spec "Sending",
/// Given back).
pub fn given_back<L: Link>(l: &mut L) -> Result<Option<bark_link::GivenBack>> {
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

fn home_of<L: Link>(l: &mut L) -> Result<bark_link::home::Home> {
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
    use crate::fake::{FakeNode, FakeRadio};

    fn id(n: u64) -> NodeId {
        NodeId::from_u64(n)
    }

    const CLOCK: Clock = Clock {
        utc_s: 1_795_000_000,
        offset_min: 60,
    };

    /// Node, Recipient and Status, as a guest's link comes up.
    fn node_status<L: Link>(l: &mut L) -> Result<Status> {
        attach_guest(l, &mut State::in_memory(), 0).map(|(_, s)| s)
    }

    fn sel(s: &str) -> Select {
        s.parse().unwrap()
    }

    #[test]
    fn a_selection_is_hex_digits_of_an_id() {
        assert!("".parse::<Select>().is_err());
        assert!("12g".parse::<Select>().is_err());
        assert!("1234567890abc".parse::<Select>().is_err());
        let s = sel("bark-ABCDEF");
        assert!(s.matches(id(0x0000_00ab_cdef)));
        assert!(!s.matches(id(0x0000_00ab_cdee)));
    }

    #[test]
    fn a_scan_lists_strongest_first_and_says_public() {
        let mut radio = FakeRadio::new(vec![
            FakeNode::new(id(0xfa4e_0000_0001)).rssi(-80),
            FakeNode::new(id(0xfa4e_0000_0002)).rssi(-50).private(),
        ]);
        let found = scan(&mut radio, SCAN_TIME).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].id, id(0xfa4e_0000_0002));
        assert_eq!(found[0].public, Reach::Private);
        assert_eq!(found[1].public, Reach::Public);
    }

    #[test]
    fn find_takes_a_unique_suffix_and_refuses_an_ambiguous_one() {
        let mut radio = FakeRadio::new(vec![
            FakeNode::new(id(0xfa4e_0000_0011)),
            FakeNode::new(id(0xfa4e_0000_0021)),
        ]);
        let f = find(&mut radio, &sel("11"), SCAN_TIME).unwrap();
        assert_eq!(f.id, id(0xfa4e_0000_0011));
        let e = find(&mut radio, &sel("1"), SCAN_TIME).unwrap_err();
        assert!(e.to_string().contains("give more"), "{e}");
        let e = find(&mut radio, &sel("31"), SCAN_TIME).unwrap_err();
        assert!(e.to_string().contains("--scan-time"), "{e}");
    }

    #[test]
    fn a_whole_id_ends_the_scan_at_its_node() {
        let mut radio = FakeRadio::new(vec![
            FakeNode::new(id(0xfa4e_0000_0001)),
            FakeNode::new(id(0xfa4e_0000_0002)),
            FakeNode::new(id(0xfa4e_0000_0003)),
        ]);
        find(&mut radio, &sel("fa4e00000001"), SCAN_TIME).unwrap();
        assert!(radio.scan_ended_early);
    }

    #[test]
    fn a_suffix_ends_the_scan_once_settled() {
        // Heard at 1/11, 2/11, ... of the scan: the settle time, 2 of its 10
        // intervals after the first, passes at the fourth node.
        let nodes = (1..=10)
            .map(|i| FakeNode::new(id(0xfa4e_0000_0000 + i)))
            .collect();
        let mut radio = FakeRadio::new(nodes);
        let f = find(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        assert_eq!(f.id, id(0xfa4e_0000_0001));
        assert!(radio.scan_ended_early);
    }

    #[test]
    fn a_guest_reads_node_and_status() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(0xfa4e_0000_0001)).image(46)]);
        let mut l = guest(&mut radio, &sel("01"), SCAN_TIME).unwrap();
        let read = node(&mut l).unwrap();
        assert_eq!(read.id, id(0xfa4e_0000_0001));
        assert_eq!(read.image, 46);
        let s = node_status(&mut l).unwrap();
        assert!(s.address.is_some() && s.external_power);
    }

    #[test]
    fn a_node_seen_public_and_linked_is_still_used_by_a_guest() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        let l = guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        l.disconnect().unwrap();
        // The link added the service's UUID to what the radio keeps.
        assert_eq!(
            scan(&mut radio, SCAN_TIME).unwrap()[0].public,
            Reach::Unknown
        );
        guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
    }

    #[test]
    fn a_node_made_private_since_refuses_the_guest() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        radio.nodes[0].borrow_mut().public = false;
        let mut l = guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        let e = node_status(&mut l).unwrap_err();
        assert!(e.to_string().contains("private now"), "{e}");
    }

    /// The bench, 2026-11-21: after `public off`, a scan still said public.
    #[test]
    fn a_scan_after_public_off_does_not_say_public() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(0xbae6_e6cb_f4f5))]);
        assert_eq!(
            scan(&mut radio, SCAN_TIME).unwrap()[0].public,
            Reach::Public
        );
        let mut state = State::in_memory();
        pair(
            &mut radio,
            &mut state,
            &sel("f4f5"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        let (_, mut l) = paired_link(&mut radio, &mut state, &sel("f4f5"), CLOCK).unwrap();
        assert!(!public(&mut l, Some(false)).unwrap());
        assert_eq!(
            scan(&mut radio, SCAN_TIME).unwrap()[0].public,
            Reach::Unknown
        );
    }

    #[test]
    fn a_guest_does_not_connect_to_a_private_node() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1)).private()]);
        let e = guest(&mut radio, &sel("1"), SCAN_TIME).err().unwrap();
        assert!(e.to_string().contains("private"), "{e}");
        assert_eq!(radio.connects, 0);
    }

    #[test]
    fn a_connect_that_times_out_is_tried_again_on_the_same_device() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        radio.failing = 1;
        guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        assert_eq!((radio.connects, radio.scans), (2, 1));
        radio.failing = 2;
        let e = guest(&mut radio, &sel("1"), SCAN_TIME).err().unwrap();
        assert!(e.to_string().contains("in 2 tries"), "{e}");
    }

    #[test]
    fn another_program_scanning_is_said_before_the_connect_and_after_its_failure() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        radio.others = true;
        guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        assert_eq!(radio.warnings, [OTHERS_SCANNING]);
        radio.failing = 2;
        let e = guest(&mut radio, &sel("1"), SCAN_TIME).err().unwrap();
        assert!(e.to_string().ends_with(OTHERS_SCANNING), "{e}");
        radio.others = false;
        radio.warnings.clear();
        guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        assert!(radio.warnings.is_empty());
    }

    #[test]
    fn a_node_heard_lately_is_connected_to_without_a_scan() {
        let mut radio = FakeRadio::new(vec![
            FakeNode::new(id(0xfa4e_0000_0001)),
            FakeNode::new(id(0xfa4e_0000_0002)),
        ]);
        guest(&mut radio, &sel("01"), SCAN_TIME).unwrap();
        assert_eq!(radio.scans, 1);
        guest(&mut radio, &sel("02"), SCAN_TIME).unwrap();
        guest(&mut radio, &sel("fa4e00000001"), SCAN_TIME).unwrap();
        assert_eq!((radio.scans, radio.connects), (1, 3));
        // A part of an ID that names two held still scans, and is refused.
        assert!(find(&mut radio, &sel("0"), SCAN_TIME).is_err());
        assert_eq!(radio.scans, 2);
    }

    #[test]
    fn a_device_forgotten_is_looked_for_again() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        radio.lost = 1;
        guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        assert_eq!((radio.connects, radio.scans), (2, 2));
    }

    #[test]
    fn a_node_of_another_link_version_is_not_served() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1)).versions(9, 9)]);
        let mut l = guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        let e = node_status(&mut l).unwrap_err();
        assert!(e.to_string().contains("newer tool"), "{e}");
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1)).versions(0, 0)]);
        let mut l = guest(&mut radio, &sel("1"), SCAN_TIME).unwrap();
        let e = node_status(&mut l).unwrap_err();
        assert!(e.to_string().contains("newer firmware"), "{e}");
    }

    /// A radio with one private node, paired with.
    fn paired() -> (FakeRadio, State) {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(0xbae6_e6cb_f4f5)).private()]);
        let mut state = State::in_memory();
        let n = pair(
            &mut radio,
            &mut state,
            &sel("f4f5"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        assert_eq!(n.room, bark_link::phones::RECORDS as u8 - 1);
        (radio, state)
    }

    #[test]
    fn pairing_takes_the_code_and_keeps_the_node() {
        let (radio, state) = paired();
        assert_eq!(state.paired.len(), 1);
        assert!(radio.bonds.borrow().contains("fake-0"));
        assert_eq!(radio.nodes[0].borrow().clock, Some(CLOCK));
    }

    #[test]
    fn a_wrong_code_pairs_nothing() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        let mut state = State::in_memory();
        let e = pair(&mut radio, &mut state, &sel("1"), SCAN_TIME, Some(1), CLOCK).unwrap_err();
        assert!(e.to_string().starts_with("not paired"), "{e}");
        assert!(state.paired.is_empty() && radio.bonds.borrow().is_empty());
    }

    #[test]
    fn pairing_again_forgets_the_old_bond_first() {
        let (mut radio, mut state) = paired();
        pair(
            &mut radio,
            &mut state,
            &sel("f4f5"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        assert_eq!(state.paired.len(), 1);
    }

    #[test]
    fn a_paired_phone_connects_without_a_scan() {
        let (mut radio, mut state) = paired();
        let scans = radio.scans;
        let (n, mut l) = paired_link(&mut radio, &mut state, &sel("f4f5"), CLOCK).unwrap();
        assert_eq!(n.id, id(0xbae6_e6cb_f4f5));
        assert_eq!(radio.scans, scans);
        assert!(!public(&mut l, None).unwrap());
        assert!(public(&mut l, Some(true)).unwrap());
    }

    #[test]
    fn a_paired_command_needs_a_pairing() {
        let mut radio = FakeRadio::new(vec![FakeNode::new(id(1))]);
        let e = paired_link(&mut radio, &mut State::in_memory(), &sel("1"), CLOCK)
            .err()
            .unwrap();
        assert!(e.to_string().contains("bark pair 1"), "{e}");
    }

    #[test]
    fn a_node_that_lost_the_bond_says_so() {
        let (mut radio, mut state) = paired();
        radio.nodes[0].borrow_mut().phones.unpair(0);
        let e = paired_link(&mut radio, &mut state, &sel("f4f5"), CLOCK)
            .err()
            .unwrap();
        assert!(e.to_string().contains("no longer knows"), "{e}");
    }

    /// A link that ends before its first read for no failed
    /// authentication is a failed connect, tried again, and the bond
    /// stays; ended every try, it is reported as that.
    #[test]
    fn a_link_lost_as_it_comes_up_is_tried_again() {
        let (mut radio, mut state) = paired();
        radio.ending = 1;
        paired_link(&mut radio, &mut state, &sel("f4f5"), CLOCK).unwrap();
        radio.ending = CONNECT_TRIES;
        let e = paired_link(&mut radio, &mut state, &sel("f4f5"), CLOCK)
            .err()
            .unwrap();
        assert!(e.to_string().contains("ended the link"), "{e}");
        assert!(!e.to_string().contains("no longer knows"), "{e}");
        assert_eq!(state.paired.len(), 1);
        assert_eq!(radio.bonds.borrow().len(), 1);
    }

    #[test]
    fn unpairing_forgets_both_sides() {
        let (mut radio, mut state) = paired();
        unpair(&mut radio, &mut state, &sel("f4f5"), CLOCK).unwrap();
        assert!(state.paired.is_empty());
        assert!(radio.bonds.borrow().is_empty());
        assert_eq!(radio.nodes[0].borrow().phones.paired(), 0);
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

    /// An ATT error is told in plain words, its code beside them.
    #[test]
    fn an_att_error_says_what_it_means() {
        assert_eq!(
            Error::Att(att::NO_AIRTIME).to_string(),
            "the node has no airtime for it now; it refills within a minute (ATT error 0x83)"
        );
        assert!(Error::Att(att::UNLIKELY).to_string().contains("in time"));
    }

    /// A time the node does not take is told, and the command goes on.
    #[test]
    fn a_time_not_taken_is_told() {
        let (mut radio, mut state) = paired();
        let odd = Clock {
            offset_min: 15 * 60,
            ..CLOCK
        };
        paired_link(&mut radio, &mut state, &sel("f4f5"), odd).unwrap();
        assert!(
            radio.warnings.iter().any(|w| w.contains("did not take")),
            "{:?}",
            radio.warnings
        );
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
