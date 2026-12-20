//! The values the phone reads, as the phone of each link reads them now,
//! set in the attribute server before each request.

use bark_app_layer::mailbox::Search;
use bark_link::update::Progress;
use bark_link::{neighbours, seconds_left, GivenBack, Message, Node, Notices, Status};
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::WireId;
use trouble_host::prelude::*;

use super::bonds::{identity, record_of};
use super::fmt::HostError;
use super::gatt::Server;
use super::node_side::{now, phones_moved, public, turn_moved};
use super::state::{From, InboxValue, INBOXES, LINK, NEIGHBOURS, NOTICES, PUBLISHED};
use super::Update;

/// The last answer as Ask reads it: empty before the first.
pub(super) fn answer_now() -> heapless::Vec<u8, { bark_link::Answer::LEN }> {
    PUBLISHED.lock(|p| match p.borrow().told_status {
        Some(a) => heapless::Vec::from_slice(&a.encode()).expect("it fits"),
        None => heapless::Vec::new(),
    })
}

/// The status as the phone in `slot` reads it now: ready in its turn
/// alone, its count its own person's items not confirmed, and `phones`,
/// both none for a guest. It moves no turn: whatever moves it tells every
/// phone ([`turn_moved`], [`publish`]).
pub(super) fn status_now(slot: usize) -> Status {
    let (record, holds, phones) = LINK.lock(|l| {
        let l = l.borrow();
        let record = l.phones[slot].record;
        (record, l.turn.holder() == Some(slot), l.phones_told)
    });
    PUBLISHED.lock(|p| {
        let p = p.borrow();
        Status {
            ready: p.status.ready && holds,
            boot_left_s: p.boot_ends.map_or(0, |e| seconds_left(now(), e)),
            inbox: record.map_or(0, |i| p.counts[i]),
            phones: record.map_or(0, |_| phones),
            ..p.status
        }
    })
}

pub(super) fn given_back_now(slot: usize) -> heapless::Vec<u8, { GivenBack::LEN }> {
    LINK.lock(|l| {
        let l = l.borrow();
        match l.sender(slot).and_then(|t| l.given_back.read(t)) {
            Some(g) => heapless::Vec::from_slice(&g.value(now()).encode()).expect("it fits"),
            None => heapless::Vec::new(),
        }
    })
}

/// Notices as the phone in `slot` reads it, in `room` bytes: the newest
/// entries that fit of its pairing's list, or of the guests' for a link
/// that is no paired phone's.
pub(super) fn notices_now(
    slot: usize,
    room: usize,
) -> heapless::Vec<u8, { bark_link::Notices::MAX_LEN }> {
    let record = LINK.lock(|l| l.borrow().phones[slot].record);
    NOTICES.lock(|n| {
        let n = n.borrow();
        heapless::Vec::from_slice(n.read(record).encode(room)).expect("it fits")
    })
}

/// The node's time as the phone reads it (`utc.rs`).
fn clock_now() -> [u8; bark_link::NodeTime::LEN] {
    use bark_driver::utc::Source;
    use bark_link::TimeSource;
    let t = crate::utc::time();
    bark_link::NodeTime {
        // Seconds since 1970 fit 32 bits until 2106.
        utc_s: t.utc_s.unwrap_or(0) as u32,
        offset_min: t.offset_min.unwrap_or(0),
        source: match t.source {
            None => TimeSource::None,
            Some(Source::Gps) => TimeSource::Gps,
            Some(Source::Phone) => TimeSource::Phone,
        },
    }
    .encode()
}

/// The page of the neighbour table as the node last wrote it.
fn neighbours_now() -> heapless::Vec<u8, { neighbours::MAX_LEN }> {
    NEIGHBOURS.lock(|v| v.borrow().clone())
}

/// The Inbox the phone in `slot` reads, as its link's task wrote it as
/// the phone read ([`inbox_read`]).
pub(super) fn inbox_now(slot: usize) -> InboxValue {
    INBOXES.lock(|v| v.borrow()[slot].clone())
}

/// Who reads an Inbox, and from where (spec "Receiving", "Public
/// nodes"): a paired phone after the last its record says it confirmed, a
/// guest after its place on its link.
#[derive(Clone, Copy)]
pub(super) enum Reader {
    Record(usize),
    Guest { tag: u8, place: u32 },
}

impl Reader {
    /// The one reading on `from`'s link; none for a guest without a tag,
    /// which has no messages, and for a link that is neither.
    pub(super) fn of(from: From) -> Option<Reader> {
        if let Some(i) = from.record {
            return Some(Reader::Record(i));
        }
        LINK.lock(|l| {
            let l = l.borrow();
            let tag = l.phones[from.slot].tag.filter(|_| l.guest(from.slot))?;
            Some(Reader::Guest {
                tag,
                place: l.phones[from.slot].place,
            })
        })
    }

    /// Its search for `id`, or with none for its first message, among its
    /// messages after its place; none for a record without a tag.
    pub(super) fn search(self, id: Option<WireId>) -> Option<Search> {
        match self {
            Reader::Record(i) => crate::mailbox::search_of(i, id),
            Reader::Guest { tag, place } => Some(Search::new(tag, place, id)),
        }
    }
}

/// The Inbox `from` reads now, which becomes its link's value: the oldest
/// of its messages after its place, with the message ID it arrived with,
/// empty when none (spec "Receiving"), looked for a step at a time.
pub(super) async fn inbox_read(from: From) {
    let mut item = [0u8; MAX_PAYLOAD];
    let found = match Reader::of(from).and_then(|r| r.search(None)) {
        Some(s) => crate::mailbox::find(s, &mut item).await,
        None => None,
    };
    let mut b = [0u8; Message::MAX_LEN];
    let len = found.map_or(0, |f| {
        Message {
            msg_id: f.msg_id,
            payload: &item[..f.len],
        }
        .encode(&mut b)
    });
    INBOXES.lock(|v| {
        let v = &mut v.borrow_mut()[from.slot];
        v.clear();
        let _ = v.extend_from_slice(&b[..len]);
    });
}

/// Update as the phone reads it.
pub(super) fn progress(update: &crate::update::Phone) -> heapless::Vec<u8, { Progress::LEN }> {
    heapless::Vec::from_slice(&update.progress().encode()).expect("it fits")
}

/// Put what the node publishes now, as the phone in `slot` reads it,
/// into the attribute server's values. Update's is left as it was while
/// an update's write holds it, on the paired phone's link, which sets it
/// after.
pub(super) fn refresh(
    slot: usize,
    server: &Server<'_>,
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    update: &Update,
) {
    let link = &server.link;
    let record = record_of(conn);
    // A pairing is refused while no record would take it: the phone's
    // own, a free one, or any on a node nobody is paired with.
    let refuses = !crate::phones::read(|p| p.takes(Some(identity(conn))));
    LINK.lock(|l| {
        let mut l = l.borrow_mut();
        l.phones[slot].record = record;
        l.phones[slot].refuses = refuses;
    });
    phones_moved();
    match conn.raw().set_refuses_pairing(refuses) {
        // The link has ended already, as a removed phone's does: nothing to set.
        Ok(()) | Err(trouble_host::Error::Disconnected) => {}
        Err(e) => log::error!("ble: refusing pairing {}", HostError(&e)),
    }
    turn_moved();
    let status = status_now(slot).encode();
    let staged = update
        .try_take()
        .and_then(|u| conn.set(&link.update, &progress(&u.phone)).err());
    for e in [
        staged,
        conn.set(&link.node, &node_now()).err(),
        conn.set(&link.status, &status).err(),
        conn.set(&link.inbox, &inbox_now(slot)).err(),
        conn.set(&link.given_back, &given_back_now(slot)).err(),
        conn.set(&link.notices, &notices_now(slot, Notices::MAX_LEN))
            .err(),
        conn.set(&link.clock, &clock_now()).err(),
        conn.set(&link.home, &home_now(record).encode()).err(),
        conn.set(&link.neighbours, &neighbours_now()).err(),
        conn.set(&link.ask, &answer_now()).err(),
        conn.set(&link.public, &bark_link::Public(public()).encode())
            .err(),
        conn.set(&link.phones, &phones_now(slot, record)).err(),
    ]
    .into_iter()
    .flatten()
    {
        log::error!("ble: setting a value {}", HostError(&e));
    }
}

/// Node as the phone reads it: what the node is, and how many more
/// phones may pair with it.
fn node_now() -> [u8; Node::LEN] {
    Node {
        version: bark_link::VERSION,
        oldest: bark_link::OLDEST,
        id: crate::node_id(),
        image: crate::update::BARK_IMAGE_VERSION,
        room: crate::phones::read(|p| p.room()),
        // No mailbox: the flash did not answer at boot, or the mailbox
        // stopped at an item not written (`mailbox::stop`).
        faults: bark_link::Faults {
            flash_fails: !crate::mailbox::takes(),
        },
    }
    .encode()
}

/// Home as the phone of record `record` reads it: whether the node is
/// anyone's home, the numbers its ring holds, and whether it is this
/// phone's person's home.
fn home_now(record: Option<usize>) -> bark_link::home::Home {
    let mine = record
        .is_some_and(|i| crate::phones::read(|p| p.get(i).is_some_and(|r| r.key.home().is_some())));
    crate::mailbox::with(|m| bark_link::home::Home {
        set: m.is_home(),
        mine: mine && m.takes(),
        oldest: m.oldest(),
        newest: m.newest(),
    })
    .unwrap_or_default()
}

/// Phones as the phone in `slot`, of record `record`, reads it: the
/// records from the place it wrote (spec "Phone link", Phones).
fn phones_now(
    slot: usize,
    record: Option<usize>,
) -> heapless::Vec<u8, { bark_link::phones::MAX_LEN }> {
    let (from, linked) = LINK.lock(|l| {
        let l = l.borrow();
        (l.phones[slot].phones_from, l.linked())
    });
    let mut b = [0u8; bark_link::phones::MAX_LEN];
    let n = crate::phones::read(|p| p.page(from, record, linked, &mut b));
    heapless::Vec::from_slice(&b[..n]).expect("it fits")
}
