//! A node that answers as the spec's "Phone link" says, built on
//! `bark-link`'s codecs as the firmware is, and a radio that hears a few
//! of them, for the tests of everything above the transport.

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use bark_link::home::{Home, SetHome};
use bark_link::neighbours::{self, Neighbour};
use bark_link::phones::{Keys, Paired, Phones, PhonesWrite, RECORDS};
use bark_link::update::{Command, Piece, Progress, Refusal, State as UpdateState};
use bark_link::{
    Answer, Ask, Clock, Confirm, GivenBack, GuestBits, MapPoint, Message, Node, NodeTime, Notices,
    Public, PublicWrite, Recipient, Send, Status, TimeSource,
};
use bark_proto::{NodeId, Position};

use crate::link::{id_text, Char, Error, Found, Link, Reach, Result, Transport};

/// This computer's identity address, as the node's records keep a phone's.
const ME: [u8; 6] = [1, 2, 3, 4, 5, 0xc6];

fn keys(addr: [u8; 6]) -> Keys {
    Keys {
        kind: 1,
        addr,
        irk: None,
        ltk: [7; 16],
        seen: bark_link::VERSION,
        service_changed: false,
    }
}

/// A node: what it advertises and what it holds.
#[derive(Clone, Debug)]
pub struct FakeNode {
    pub rssi: i16,
    pub node: Node,
    pub status: Status,
    /// The passkey it shows when a pairing asks, and the code it draws for
    /// a change to its records.
    pub code: u32,
    /// Its records, which say too whether it is public (spec "Public
    /// nodes").
    pub phones: Phones,
    /// A code for a change to the records is drawn and not yet tried
    /// (spec "Phones").
    code_drawn: bool,
    pub floor_dbm: i8,
    /// Its neighbour table, a neighbour a slot.
    pub neighbours: Vec<Neighbour>,
    /// The neighbours that answer an ask, and what they say.
    pub answers: Vec<(NodeId, bark_proto::status::Status)>,
    /// The bursts asked of it by empty writes to Ask.
    pub bursts: usize,
    pub clock: Option<Clock>,
    /// The ring: each item's number, the message ID it arrived with and its
    /// payload (spec "Mailbox", The ring).
    pub ring: Vec<(u32, bark_proto::WireId, Vec<u8>)>,
    /// Items the ring drops, oldest first, as each confirmation comes: a
    /// ring that wraps between a read and its confirmation.
    pub wraps: usize,
    /// Confirmations it answers 0x0E, its loop not finishing in time.
    pub late: usize,
    /// The values written to Send that it took.
    pub sent: Vec<Vec<u8>>,
    /// Sends it answers not ready before it takes one.
    pub busy: usize,
    /// Sends it takes before it answers every later one not ready, its
    /// turn never coming.
    pub takes: Option<usize>,
    /// The turn comes to a phone as it subscribes to Status, and is
    /// notified, and passes to another phone before the phone writes, as
    /// after a ban (spec "Sending", Turns).
    pub turn_passes: bool,
    /// Given back, kept by the message's sender (spec "Sending", Given
    /// back): a pairing's by its record's place, and the guests' by their
    /// recipient tag's bit.
    pub given_back: [Option<GivenBack>; RECORDS],
    pub guests_given_back: [Option<GivenBack>; GuestBits::COUNT as usize],
    /// What became of the messages sent through it: a list for each
    /// pairing, by its record's place, and one for the guests (spec
    /// "Sending", Notices).
    pub notices: [Notices; RECORDS],
    pub guests_notices: Notices,
    /// Where an update from the phone stands, and the bytes held.
    pub update: Progress,
    pub staged: Vec<u8>,
    staging: u32,
    /// Pieces it drops, as a full host queue does.
    pub drops: usize,
    /// After this many more pieces, Update reads this, the image taking
    /// them gone: a flash failed under a piece, or another phone's begin
    /// took its place (spec "Updates from the phone").
    pub interrupt: Option<(usize, Progress)>,
}

impl FakeNode {
    /// Public, on USB, placed, its link version this tool's, nobody
    /// paired.
    pub fn new(id: NodeId) -> FakeNode {
        let mut n = FakeNode {
            rssi: -60,
            node: Node {
                version: bark_link::VERSION,
                oldest: bark_link::OLDEST,
                id,
                image: 1,
                room: 0,
                faults: bark_link::Faults::default(),
            },
            status: Status {
                external_power: true,
                address: Some(Position::from_degrees(50.45, 30.52)),
                relays: 3,
                heard: 4,
                gps_cn0: 38,
                gps_age: bark_proto::status::ReadingAge(0),
                ..Status::EMPTY
            },
            code: 123_456,
            phones: Phones::EMPTY,
            code_drawn: false,
            floor_dbm: -110,
            neighbours: Vec::new(),
            answers: Vec::new(),
            bursts: 0,
            clock: None,
            ring: Vec::new(),
            wraps: 0,
            late: 0,
            sent: Vec::new(),
            busy: 0,
            takes: None,
            turn_passes: false,
            given_back: [None; RECORDS],
            guests_given_back: [None; GuestBits::COUNT as usize],
            notices: [Notices::EMPTY; RECORDS],
            guests_notices: Notices::EMPTY,
            update: Progress::IDLE,
            staged: Vec::new(),
            staging: 0,
            drops: 0,
            interrupt: None,
        };
        n.node.room = n.phones.room();
        n
    }

    pub fn rssi(mut self, rssi: i16) -> FakeNode {
        self.rssi = rssi;
        self
    }

    /// Made private by a phone paired with it, another's before this
    /// computer if none is: a node nobody has paired with is public
    /// (spec "Public nodes").
    pub fn private(mut self) -> FakeNode {
        self.make_private();
        self
    }

    /// See [`FakeNode::private`].
    pub fn make_private(&mut self) {
        if self.phones.paired() == 0 {
            self.add_other_phone();
        }
        self.phones.set_private(true);
    }

    pub fn public(&self) -> bool {
        self.phones.public()
    }

    pub fn image(mut self, image: u32) -> FakeNode {
        self.node.image = image;
        self
    }

    pub fn versions(mut self, version: u8, oldest: u8) -> FakeNode {
        self.node.version = version;
        self.node.oldest = oldest;
        self
    }

    /// Another phone paired with it before this computer.
    pub fn with_other_phone(mut self) -> FakeNode {
        self.add_other_phone();
        self
    }

    fn add_other_phone(&mut self) {
        self.phones
            .pair(keys([9, 9, 9, 9, 9, 0xc9]), 0)
            .expect("room");
        self.phones
            .set_recipient(0, 0x42, bark_link::phones::Name::new(b"Olga").unwrap());
        self.node.room = self.phones.room();
    }

    /// `n` neighbours, the ones with an even ID answering asks.
    pub fn with_neighbours(mut self, n: u64) -> FakeNode {
        for i in 1..=n {
            let id = NodeId::from_u64(0xbb00_0000_0000 + i);
            self.neighbours.push(Neighbour {
                id,
                position: Position::from_degrees(50.0 + i as f64 / 1000.0, 30.0),
                rssi_ddbm: -1000 + i as i16,
                age_s: i as u16,
                sleepy: i % 3 == 0,
                // Every fifth speaks format 2 alone, which the node does not.
                formats: if i % 5 == 0 { 0x02 } else { 0x01 },
                ..Neighbour::default()
            });
            if i % 2 == 0 {
                self.answers.push((
                    id,
                    bark_proto::status::Status {
                        address: Some(Position::from_degrees(50.45, 30.52)),
                        gps_cn0: 21,
                        gps_age: bark_proto::status::ReadingAge(20),
                        version: 46,
                        ..Default::default()
                    },
                ));
            }
        }
        self
    }

    /// The place of the record of this computer's bond, if the node holds
    /// it.
    pub fn mine(&self) -> Option<usize> {
        self.phones.with_phone(1, &ME)
    }

    /// The mailbox key of this computer's record, if it holds a home, not
    /// removed.
    pub fn my_home(&self) -> Option<[u8; 32]> {
        self.phones.get(self.mine()?)?.key.home()
    }

    /// The last of this computer's items it confirmed, kept in its record
    /// (spec "Receiving").
    pub fn my_read(&self) -> Option<u32> {
        Some(self.phones.get(self.mine()?)?.read)
    }

    /// Gives back a message of this computer's pairing (spec "Sending",
    /// Given back).
    pub fn give_back_mine(&mut self, g: GivenBack) {
        let i = self.mine().expect("paired");
        self.given_back[i] = Some(g);
    }

    /// Gives back a message of a guest whose recipient tag is `tag`, or
    /// that shares its bit.
    pub fn give_back_guest(&mut self, tag: u8, g: GivenBack) {
        self.guests_given_back[usize::from(GuestBits::bit(tag))] = Some(g);
    }

    /// Puts a notice in this computer's pairing's list (spec "Sending",
    /// Notices).
    pub fn told_mine(&mut self, n: bark_link::Notice) {
        let i = self.mine().expect("paired");
        self.notices[i].told(n);
    }

    /// What a link without a bond may use on a public node
    /// (spec "Phone link", Public): the rest needs a bond.
    fn open(&self, c: Char) -> bool {
        self.public()
            && matches!(
                c,
                Char::Node
                    | Char::Status
                    | Char::Send
                    | Char::Inbox
                    | Char::GivenBack
                    | Char::Recipient
                    | Char::Notices
            )
    }

    fn relisted(&mut self) {
        self.node.room = self.phones.room();
    }

    fn given_back_of(&self, s: Sender) -> &Option<GivenBack> {
        match s {
            Sender::Pairing(i) => &self.given_back[i],
            Sender::Guest(bit) => &self.guests_given_back[bit],
        }
    }

    fn given_back_of_mut(&mut self, s: Sender) -> &mut Option<GivenBack> {
        match s {
            Sender::Pairing(i) => &mut self.given_back[i],
            Sender::Guest(bit) => &mut self.guests_given_back[bit],
        }
    }
}

/// Whose a message is, by the sender tag the node keeps with it (spec
/// "Sending", Given back): a pairing's, by its record's place, or the
/// guests' of a recipient tag's bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sender {
    Pairing(usize),
    Guest(usize),
}

/// The radio: the nodes in reach, shared with their links, and the bonds
/// this computer holds.
pub struct FakeRadio {
    pub nodes: Vec<Rc<RefCell<FakeNode>>>,
    pub bonds: Rc<RefCell<HashSet<String>>>,
    pub connects: usize,
    pub scans: usize,
    /// Connects that time out before one goes through.
    pub failing: usize,
    /// Connects that find the device forgotten, before one goes through.
    pub lost: usize,
    /// Links that end before their first read, for no failed
    /// authentication, before one stays up.
    pub ending: usize,
    /// The last scan stopped before its time.
    pub scan_ended_early: bool,
    /// The addresses whose devices the radio holds, heard or linked.
    pub held: HashSet<String>,
    /// Another program scans on the radio.
    pub others: bool,
    /// What the tool told the person.
    pub warnings: Vec<String>,
    /// Of each address, whether the radio has seen the public node's UUID
    /// and the service's, kept for ever as BlueZ keeps them.
    pub uuids: std::collections::HashMap<String, (bool, bool)>,
    /// The time the links have waited for notifications, which pass at
    /// once: a wait with nothing notified takes all its time.
    pub clock: Rc<Cell<Duration>>,
}

impl FakeRadio {
    pub fn new(nodes: Vec<FakeNode>) -> FakeRadio {
        FakeRadio {
            nodes: nodes
                .into_iter()
                .map(|n| Rc::new(RefCell::new(n)))
                .collect(),
            bonds: Rc::default(),
            connects: 0,
            scans: 0,
            failing: 0,
            lost: 0,
            ending: 0,
            scan_ended_early: false,
            held: HashSet::new(),
            others: false,
            warnings: Vec::new(),
            uuids: Default::default(),
            clock: Rc::default(),
        }
    }

    fn address(i: usize) -> String {
        format!("fake-{i}")
    }

    fn found(&self, i: usize, n: &FakeNode) -> Found {
        Found {
            id: n.node.id,
            address: Self::address(i),
            rssi: Some(n.rssi),
            public: self
                .uuids
                .get(&Self::address(i))
                .map_or(Reach::Unknown, |&(p, s)| Reach::of_uuids(p, s)),
            bonded: self.bonds.borrow().contains(&Self::address(i)),
        }
    }
}

impl Transport for FakeRadio {
    type Link = FakeLink;

    fn scan(
        &mut self,
        time: Duration,
        enough: &mut dyn FnMut(&[Found], Duration) -> bool,
    ) -> Result<Vec<Found>> {
        self.scans += 1;
        self.scan_ended_early = false;
        let mut heard = Vec::new();
        // A node is heard an advertising interval after the one before.
        let step = time / (self.nodes.len() as u32 + 1);
        for (i, n) in self.nodes.clone().iter().enumerate() {
            self.held.insert(Self::address(i));
            // What it advertises now joins what was seen before.
            let public = n.borrow().public();
            let seen = self.uuids.entry(Self::address(i)).or_default();
            seen.0 |= public;
            seen.1 |= !public;
            heard.push(self.found(i, &n.borrow()));
            if enough(&heard, step * (i as u32 + 1)) {
                self.scan_ended_early = i + 1 < self.nodes.len();
                break;
            }
        }
        if !self.scan_ended_early {
            enough(&heard, time);
        }
        Ok(heard)
    }

    fn connect(&mut self, found: &Found) -> Result<FakeLink> {
        let i = self
            .nodes
            .iter()
            .position(|n| n.borrow().node.id == found.id)
            .ok_or_else(|| Error::Transport(format!("{} gone", id_text(found.id))))?;
        self.connects += 1;
        if self.failing > 0 {
            self.failing -= 1;
            return Err(Error::TimedOut("no connection within 70 s".into()));
        }
        if self.lost > 0 {
            self.lost -= 1;
            self.held.remove(&Self::address(i));
            return Err(Error::NoDevice);
        }
        let node = self.nodes[i].clone();
        // A link finds the service, which the radio keeps too.
        self.uuids.entry(Self::address(i)).or_default().1 = true;
        let address = Self::address(i);
        let bonded = self.bonds.borrow().contains(&address);
        let held = node.borrow().mine().is_some();
        // A node that no longer holds this computer's bond fails the
        // link's encryption, and the stack says so (spec "Phone link", The
        // removed phone).
        if bonded && !held {
            return Err(Error::Authentication);
        }
        let ending = self.ending > 0;
        self.ending = self.ending.saturating_sub(1);
        Ok(FakeLink {
            node,
            bonds: self.bonds.clone(),
            address,
            paired: bonded,
            ended: ending,
            subscribed: HashSet::new(),
            queue: VecDeque::new(),
            began: self.clock.get(),
            clock: self.clock.clone(),
            neighbours_from: 0,
            phones_from: 0,
            ready: false,
            tag: None,
            place: 0,
        })
    }

    fn bonded(&mut self, address: &str) -> Result<bool> {
        Ok(self.bonds.borrow().contains(address))
    }

    fn forget(&mut self, address: &str) -> Result<()> {
        self.bonds.borrow_mut().remove(address);
        self.held.remove(address);
        Ok(())
    }

    fn known(&mut self) -> Result<Vec<Found>> {
        let mut found = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if self.held.contains(&Self::address(i)) {
                found.push(self.found(i, &n.borrow()));
            }
        }
        Ok(found)
    }

    fn others_scanning(&mut self) -> Result<bool> {
        Ok(self.others)
    }

    fn warn(&mut self, line: &str) {
        self.warnings.push(line.to_string());
    }
}

pub struct FakeLink {
    node: Rc<RefCell<FakeNode>>,
    bonds: Rc<RefCell<HashSet<String>>>,
    address: String,
    paired: bool,
    ended: bool,
    subscribed: HashSet<Char>,
    /// What the node notified since the link's last request was answered
    /// ([`Link::notified`]).
    queue: VecDeque<(Char, Vec<u8>)>,
    clock: Rc<Cell<Duration>>,
    /// The radio's clock as the link began.
    began: Duration,
    neighbours_from: u8,
    phones_from: u8,
    /// The turn is this link's: Status's ready, as this link reads it.
    ready: bool,
    /// The recipient tag the link wrote.
    tag: Option<u8>,
    /// A guest's place on this link: the last of its items it
    /// confirmed, 0 before the oldest (spec "Public nodes").
    place: u32,
}

impl FakeLink {
    /// The link's items after its place, oldest first: a paired phone's
    /// after the last it confirmed, a guest's after its place on the link
    /// (spec "Receiving").
    fn ours<'a>(
        &self,
        n: &'a FakeNode,
    ) -> impl Iterator<Item = &'a (u32, bark_proto::WireId, Vec<u8>)> + 'a {
        let place = match self.record(n) {
            Some(i) => n.phones.get(i).map_or(0, |r| r.read),
            None => self.place,
        };
        let tag = self.tag;
        n.ring.iter().filter(move |i| {
            tag.is_some() && i.0 > place && bark_app_layer::seal::recipient_of(&i.2) == tag
        })
    }

    /// The place of the record whose bond this link is encrypted with:
    /// none on a guest's link.
    fn record(&self, n: &FakeNode) -> Option<usize> {
        self.paired.then(|| n.mine()).flatten()
    }

    /// Whose Given back this link reads and its messages set: its
    /// pairing's, or, once it has written Recipient, the guests' of its
    /// tag's bit; none before.
    fn sender(&self, n: &FakeNode) -> Option<Sender> {
        match self.record(n) {
            Some(i) => Some(Sender::Pairing(i)),
            None => Some(Sender::Guest(usize::from(GuestBits::bit(self.tag?)))),
        }
    }

    /// A request on the link, which is answered after what the node
    /// notified before it.
    fn request(&mut self, c: Char) -> Result<()> {
        self.queue.clear();
        self.allowed(c)
    }

    /// When the node ends the link if it is not paired: 30 s after it
    /// began (spec "Phone link", Pairing, Links).
    fn end(&self) -> Option<Duration> {
        (!self.paired).then_some(self.began + Duration::from_secs(30))
    }

    fn allowed(&self, c: Char) -> Result<()> {
        if self.ended || self.end().is_some_and(|end| self.clock.get() >= end) {
            return Err(Error::Ended);
        }
        if self.paired || self.node.borrow().open(c) {
            Ok(())
        } else {
            Err(Error::Att(0x05))
        }
    }
}

fn taken<T>(r: std::result::Result<T, bark_link::Malformed>) -> Result<T> {
    r.map_err(|m| Error::Att(m.att_error()))
}

impl Link for FakeLink {
    fn mtu(&self) -> u16 {
        bark_link::ATT_MTU
    }

    fn read(&mut self, c: Char) -> Result<Vec<u8>> {
        self.request(c)?;
        let n = self.node.borrow();
        match c {
            Char::Node => Ok(n.node.encode().to_vec()),
            // The messages not yet confirmed and the mark of the records
            // are the paired phone's; 0 on a guest's link.
            Char::Status => Ok(match self.record(&n) {
                Some(_) => Status {
                    ready: self.ready,
                    inbox: self.ours(&n).count().min(255) as u8,
                    phones: n.phones.listed(),
                    ..n.status
                },
                None => Status {
                    ready: self.ready,
                    inbox: 0,
                    phones: 0,
                    ..n.status
                },
            }
            .encode()
            .to_vec()),
            Char::Public => Ok(Public(n.public()).encode().to_vec()),
            Char::Clock => Ok(match n.clock {
                Some(c) => NodeTime {
                    utc_s: c.utc_s,
                    offset_min: c.offset_min,
                    source: TimeSource::Phone,
                },
                None => NodeTime {
                    utc_s: 0,
                    offset_min: 0,
                    source: TimeSource::None,
                },
            }
            .encode()
            .to_vec()),
            Char::Neighbours => {
                let from = usize::from(self.neighbours_from);
                let page: Vec<Neighbour> = n
                    .neighbours
                    .iter()
                    .skip(from)
                    .take(neighbours::PER_PAGE)
                    .copied()
                    .collect();
                let after = from + page.len();
                let header = neighbours::Header {
                    next: if after < n.neighbours.len() {
                        after as u8
                    } else {
                        0
                    },
                    floor_dbm: n.floor_dbm,
                    own: n.status.address.unwrap_or_default(),
                    formats: bark_proto::wire::Formats::OURS.0,
                };
                let mut b = [0; neighbours::MAX_LEN];
                let len = neighbours::encode(&header, &page, &mut b);
                Ok(b[..len].to_vec())
            }
            Char::Update => Ok(n.update.encode().to_vec()),
            Char::GivenBack => {
                let g = self.sender(&n).and_then(|s| *n.given_back_of(s));
                Ok(g.map_or(Vec::new(), |g| g.encode().to_vec()))
            }
            Char::Notices => {
                let list = match self.record(&n) {
                    Some(i) => &n.notices[i],
                    None => &n.guests_notices,
                };
                Ok(list
                    .encode(bark_link::value_room(bark_link::ATT_MTU))
                    .to_vec())
            }
            // Anyone's home, and this phone's person's; a node whose flash
            // does not work is nobody's (spec "Settings", Home).
            Char::Home => {
                let works = !n.node.faults.flash_fails;
                let home = |i: usize| n.phones.get(i).is_some_and(|r| r.key.home().is_some());
                Ok(Home {
                    set: works && (0..RECORDS).any(home),
                    mine: works && self.record(&n).is_some_and(home),
                    oldest: n.ring.first().map_or(0, |i| i.0),
                    newest: n.ring.last().map_or(0, |i| i.0),
                }
                .encode()
                .to_vec())
            }
            Char::Inbox => {
                let Some((_, id, p)) = self.ours(&n).next() else {
                    return Ok(Vec::new());
                };
                let mut b = [0; Message::MAX_LEN];
                let len = Message {
                    msg_id: *id,
                    payload: p,
                }
                .encode(&mut b);
                Ok(b[..len].to_vec())
            }
            Char::Phones => {
                let mut b = [0; bark_link::phones::MAX_LEN];
                let len = n.phones.page(
                    self.phones_from,
                    n.mine(),
                    1 << n.mine().unwrap_or(0),
                    &mut b,
                );
                Ok(b[..len].to_vec())
            }
            _ => Err(Error::Other(format!("the fake does not read {c:?}"))),
        }
    }

    fn write(&mut self, c: Char, v: &[u8]) -> Result<()> {
        self.request(c)?;
        let mut n = self.node.borrow_mut();
        match c {
            Char::Public => match taken(PublicWrite::decode(v))? {
                PublicWrite::Set(p) => n.phones.set_private(!p.0),
                PublicWrite::Unpair => {
                    let i = n.mine().expect("a paired phone's link");
                    n.phones.unpair(i);
                    n.relisted();
                    // The node answers, then ends the link.
                    self.ended = true;
                }
            },
            Char::Clock => n.clock = Some(taken(Clock::decode(v))?),
            Char::MapPoint => match taken(MapPoint::decode(v))? {
                MapPoint::Set(p) => {
                    n.status.map_point = true;
                    n.status.address = Some(p);
                }
                MapPoint::Clear => n.status.map_point = false,
            },
            Char::Neighbours => self.neighbours_from = taken(neighbours::decode_from(v))?,
            Char::Phones => match taken(PhonesWrite::decode(v))? {
                PhonesWrite::From(s) => self.phones_from = s,
                PhonesWrite::Code => n.code_drawn = true,
                w @ (PhonesWrite::Remove { number, code, .. }
                | PhonesWrite::Owner { number, code }) => {
                    // A part the record does not hold is answered before
                    // the code is tried, and the code stays; one try for
                    // each code drawn.
                    let parts = match w {
                        PhonesWrite::Remove { parts, .. } => parts,
                        _ => bark_link::phones::Parts {
                            bond: false,
                            home: true,
                        },
                    };
                    if n.phones.holding(number, parts).is_none() {
                        return Err(Error::Att(bark_link::att::VALUE_NOT_ALLOWED));
                    }
                    if !std::mem::take(&mut n.code_drawn) || code != n.code {
                        return Err(Error::Att(bark_link::att::REFUSED));
                    }
                    match w {
                        PhonesWrite::Remove { parts, .. } => {
                            let mine = n.mine();
                            let removed = n.phones.remove(number, parts).expect("held");
                            // A removed bond's link ends (spec "Phones").
                            if removed.bond.is_some() && Some(removed.index) == mine {
                                self.ended = true;
                            }
                        }
                        _ => {
                            n.phones.make_owner(number).expect("held");
                        }
                    }
                    n.relisted();
                }
            },
            Char::Update => {
                let refuse = |n: &mut FakeNode, why| {
                    n.update.refused = Some(why);
                    Err(Error::Att(bark_link::att::REFUSED))
                };
                match taken(Command::decode(v))? {
                    Command::Begin(h) => {
                        let word =
                            |at: usize| u32::from_le_bytes(h[at..at + 4].try_into().unwrap());
                        if &h[..4] != b"bark" {
                            return refuse(&mut n, Refusal::Header);
                        }
                        if word(8) <= n.node.image {
                            return refuse(&mut n, Refusal::Version);
                        }
                        // A swap asked for already, or an image from the
                        // mesh about to be installed.
                        if n.update.state == UpdateState::Committed || n.status.installing != 0 {
                            return refuse(&mut n, Refusal::Busy);
                        }
                        n.staged.clear();
                        n.staging = word(12);
                        n.update = Progress {
                            state: UpdateState::Receiving,
                            refused: None,
                            held: 0,
                            version: word(8),
                            hash: h[16..48].try_into().unwrap(),
                        };
                    }
                    Command::Commit => {
                        if n.update.state != UpdateState::Staged {
                            return refuse(&mut n, Refusal::Incomplete);
                        }
                        use sha2::Digest;
                        if sha2::Sha256::digest(&n.staged)[..] != n.update.hash {
                            n.update = Progress::IDLE;
                            return refuse(&mut n, Refusal::Hash);
                        }
                        n.update.state = UpdateState::Committed;
                    }
                    Command::Reboot => {
                        if n.update.state == UpdateState::Committed {
                            n.node.image = n.update.version;
                            n.update = Progress::IDLE;
                        }
                        // It answers, then resets.
                        self.ended = true;
                    }
                }
            }
            Char::Recipient => {
                let rec = taken(Recipient::decode(v))?;
                if !rec.compatible() {
                    self.ended = true;
                    return Err(Error::Att(bark_link::att::INCOMPATIBLE));
                }
                self.tag = Some(rec.tag);
                if let (true, Some(i)) = (self.paired, n.mine()) {
                    n.phones.set_recipient(i, rec.tag, rec.name);
                    n.relisted();
                }
            }
            Char::Send => {
                taken(Send::decode(v))?;
                // The turn, ready, is this link's until the node takes its
                // message (spec "Sending", Turns).
                if n.busy > 0 {
                    // Another phone has the turn, which comes to this one
                    // after the answer.
                    n.busy -= 1;
                    self.ready = true;
                    if self.subscribed.contains(&Char::Status) {
                        let ready = Status {
                            ready: true,
                            ..n.status
                        };
                        self.queue
                            .push_back((Char::Status, ready.encode().to_vec()));
                    }
                    return Err(Error::Att(bark_link::att::NOT_READY));
                }
                if n.takes.is_some_and(|t| n.sent.len() >= t) {
                    self.ready = false;
                    return Err(Error::Att(bark_link::att::NOT_READY));
                }
                self.ready = false;
                n.sent.push(v.to_vec());
                // What it gave back before with this sender is over (spec
                // "Sending", Given back).
                if let Some(s) = self.sender(&n) {
                    *n.given_back_of_mut(s) = None;
                }
            }
            Char::Inbox => {
                let Confirm(id) = taken(Confirm::decode(v))?;
                if n.late > 0 {
                    n.late -= 1;
                    return Err(Error::Att(bark_link::att::UNLIKELY));
                }
                if n.wraps > 0 && !n.ring.is_empty() {
                    n.wraps -= 1;
                    n.ring.remove(0);
                }
                // The oldest with the ID, of those after the place.
                let Some(number) = self.ours(&n).find(|i| i.1 == id).map(|i| i.0) else {
                    return Err(Error::Att(bark_link::att::VALUE_NOT_ALLOWED));
                };
                match self.record(&n) {
                    Some(i) => {
                        let fetch = n.phones.get(i).map_or(0, |r| r.last_fetch);
                        n.phones.progress(i, number, fetch);
                    }
                    None => self.place = number,
                }
            }
            Char::Home => {
                let i = self.record(&n).expect("a paired phone's link");
                match taken(SetHome::decode(v))? {
                    // A node whose flash does not work keeps no mailbox
                    // (spec "Settings", Home).
                    SetHome::Set { .. } if n.node.faults.flash_fails => {
                        return Err(Error::Att(bark_link::att::NOT_READY));
                    }
                    SetHome::Set { key, sent } => {
                        n.phones.set_home(i, Some(key), sent);
                    }
                    SetHome::Clear => {
                        n.phones.set_home(i, None, 0);
                    }
                }
                n.relisted();
            }
            Char::Ask => match taken(Ask::decode(v))? {
                Ask::Neighbour(id) => {
                    let answer = n.answers.iter().find(|a| a.0 == id);
                    if let (Some(&(from, status)), true) =
                        (answer, self.subscribed.contains(&Char::Ask))
                    {
                        self.queue.push_back((
                            Char::Ask,
                            Answer {
                                from,
                                addressed: status.address.is_some(),
                                status,
                            }
                            .encode()
                            .to_vec(),
                        ));
                    }
                }
                Ask::Scan => n.bursts += 1,
            },
            _ => return Err(Error::Other(format!("the fake does not write {c:?}"))),
        }
        Ok(())
    }

    fn write_command(&mut self, c: Char, v: &[u8]) -> Result<()> {
        self.request(c)?;
        let mut n = self.node.borrow_mut();
        if c != Char::Image {
            return Err(Error::Other(format!("the fake takes no command on {c:?}")));
        }
        if n.drops > 0 {
            n.drops -= 1;
            return Ok(());
        }
        if let Some((pieces, p)) = n.interrupt {
            match pieces {
                0 => {
                    n.interrupt = None;
                    n.update = p;
                    n.staged.clear();
                }
                _ => n.interrupt = Some((pieces - 1, p)),
            }
        }
        let piece = taken(Piece::decode(v))?;
        // A piece only where the bytes held end
        // (spec "Updates from the phone").
        if n.update.state == UpdateState::Receiving && piece.offset == n.update.held {
            n.staged.extend_from_slice(piece.bytes);
            n.update.held += piece.bytes.len() as u32;
            if n.update.held == n.staging {
                n.update.state = UpdateState::Staged;
            }
        }
        Ok(())
    }

    fn subscribe(&mut self, c: Char) -> Result<()> {
        self.request(c)?;
        self.subscribed.insert(c);
        let n = self.node.borrow();
        if c == Char::Status && n.turn_passes {
            let ready = Status {
                ready: true,
                ..n.status
            };
            self.queue
                .push_back((Char::Status, ready.encode().to_vec()));
        }
        Ok(())
    }

    fn notified(&mut self, wait: Duration) -> Result<Option<(Char, Vec<u8>)>> {
        if self.ended {
            return Err(Error::Ended);
        }
        let v = self.queue.pop_front();
        if v.is_none() {
            let until = self.clock.get() + wait;
            if let Some(end) = self.end().filter(|&end| until >= end) {
                self.clock.set(self.clock.get().max(end));
                self.ended = true;
                return Err(Error::Ended);
            }
            self.clock.set(until);
        }
        Ok(v)
    }

    fn pair(&mut self, code: Option<u32>) -> Result<()> {
        if self.ended {
            return Err(Error::Ended);
        }
        let mut n = self.node.borrow_mut();
        if code != Some(n.code) {
            return Err(Error::Transport(
                "org.bluez.Error.AuthenticationFailed Authentication Failed".into(),
            ));
        }
        let newest = n.ring.last().map_or(0, |i| i.0);
        match n.phones.pair(keys(ME), newest) {
            // A record that changes hands takes nothing of its pairing
            // before (spec "Sending", Given back).
            Ok(Paired::Added(i) | Paired::Took(i)) => {
                n.given_back[i] = None;
                n.notices[i] = Notices::EMPTY;
            }
            Ok(_) => {}
            Err(_) => {
                return Err(Error::Transport(
                    "org.bluez.Error.AuthenticationFailed Authentication Failed".into(),
                ))
            }
        }
        n.relisted();
        self.bonds.borrow_mut().insert(self.address.clone());
        self.paired = true;
        Ok(())
    }

    fn disconnect(self) -> Result<()> {
        match self.ended {
            true => Err(Error::Ended),
            false => Ok(()),
        }
    }
}
