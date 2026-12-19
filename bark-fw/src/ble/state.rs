//! What the links and the node's loop share: the phone's requests, what
//! the links keep of their phones, and the signals between them.

use core::cell::{Cell, RefCell};
use core::mem::MaybeUninit;

use bark_app_layer::mailbox::Confirming;
use bark_fw_logic::abandoned::Abandoned;
use bark_fw_logic::ask::Mark;
use bark_fw_logic::given_back::GivenBacks;
use bark_fw_logic::guest_bits::Bits;
use bark_fw_logic::link::Answer;
use bark_fw_logic::notices::Notices;
use bark_link::phones::RECORDS;
use bark_link::turn::Turn;
use bark_link::{neighbours, Message, Status};
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{Instant, NodeId, Position};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;

use super::node_side::public;
use super::LINKS;

/// What the phone asks of the node, one at a time: the link answers the
/// phone's write once the node has answered it.
// One request at a time waits ([`REQUEST`]); the small ones costing a
// message's room there is what a single place for any request takes.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy)]
pub enum Request {
    /// A message to send (spec "Phone link", Sending).
    Send {
        /// Its notify bit (spec "Notices").
        notify: bool,
        dst_pos: Position,
        dst_id: NodeId,
        len: u8,
        payload: [u8; MAX_PAYLOAD],
    },
    /// A paired phone has one of its messages and every one of its
    /// before it, its bits of them cleared: its record's last confirmed
    /// moves to it ([`write_confirm`]).
    Confirm(Confirming),
    /// The phone's time and UTC offset.
    Clock(bark_link::Clock),
    /// The page of the neighbour table from this slot, which the phone
    /// reads now.
    Neighbours(u8),
    /// What the core is asked, as the driver takes it: the map point set
    /// or cleared, a neighbour asked for its status, a burst.
    Core(bark_driver::Request),
}

/// Which phone a request is from: its link's slot, and the record whose
/// bond its link is encrypted with, a paired phone's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct From {
    pub slot: usize,
    pub record: Option<usize>,
}

impl From {
    /// Whether it is a paired phone's.
    pub fn paired(&self) -> bool {
        self.record.is_some()
    }
}

/// A phone connected in a slot.
#[derive(Clone, Copy)]
pub(super) struct Peer {
    /// A link is up in the slot.
    pub(super) live: bool,
    /// Counts the slot's links, for the log.
    pub(super) link: u32,
    /// The record whose bond the link is encrypted with: a paired
    /// phone's.
    pub(super) record: Option<usize>,
    /// The recipient tag it wrote (spec "Phone link", Public nodes).
    pub(super) tag: Option<u8>,
    /// A guest's place on this link: the last of its messages it
    /// confirmed, 0 before the oldest the ring holds (spec "Public
    /// nodes").
    pub(super) place: u32,
    /// A pairing runs on its link.
    pub(super) pairing: bool,
    /// A pairing on its link would be refused, every record being in use
    /// ([`refresh`]).
    pub(super) refuses: bool,
    /// A reply to its write or a notification is on its way to it, until
    /// it is sent.
    pub(super) sending: bool,
    /// The slot it reads the neighbour table from (spec "Phone link",
    /// Neighbours); 0 at each connection.
    pub(super) neighbours_from: u8,
    /// The place it reads the records from (spec "Phone link", Phones); 0
    /// at each connection.
    pub(super) phones_from: u8,
    /// The version its phone was last told the node is about to install,
    /// for the log; 0 at each connection.
    pub(super) installing: u16,
}

impl Peer {
    pub(super) const NONE: Peer = Peer {
        live: false,
        link: 0,
        record: None,
        tag: None,
        place: 0,
        pairing: false,
        refuses: false,
        sending: false,
        neighbours_from: 0,
        phones_from: 0,
        installing: 0,
    };
}

/// What the node publishes and the phones read: written by the node's
/// loop alone.
pub(super) struct Published {
    /// The status but for the countdown, which is read against `boot_ends`,
    /// and what each phone reads of it alone.
    pub(super) status: Status,
    /// When the first rotation ends, while it runs.
    pub(super) boot_ends: Option<Instant>,
    /// For each record, its person's items not yet confirmed, as Status
    /// says them to its phone.
    pub(super) counts: [u8; RECORDS],
    /// The last neighbour's status the node was told, which Ask reads
    /// (spec "Phone link", Ask).
    pub(super) told_status: Option<bark_link::Answer>,
}

/// What the phones were last told of what the node publishes, for when to
/// tell them again: the publisher's own.
pub(super) struct Told {
    pub(super) status: Status,
    pub(super) counts: [u8; RECORDS],
    /// The flags byte last logged.
    pub(super) flags: Option<u8>,
}

/// What the links keep of their phones. The links' tasks write it; the
/// node's loop does at two moments, as it takes a phone's message
/// ([`take_request`]) and as it gives one back ([`given_back`]): the core
/// may give a message back in the step that takes it, and the two are
/// kept in their order by being written as they happen.
pub(super) struct State {
    /// What each phone was last given back, a paired phone's kept across
    /// its links.
    pub(super) given_back: GivenBacks<LINKS>,
    /// The records' numbers as last followed ([`records_changed`]).
    pub(super) numbers: [Option<u16>; RECORDS],
    /// What else of the records was last followed.
    pub(super) followed: Followed,
    /// The phones, by their links' slots.
    pub(super) phones: [Peer; LINKS],
    /// Whose turn it is at the one message the node holds for its phones,
    /// and so whose Ready is set (spec "Phone link", Sending).
    pub(super) turn: Turn<LINKS>,
    /// The code of a change to the phones on the screen, if one is (spec "Phone link",
    /// Phones).
    pub(super) confirm: Option<bark_link::phones::Code>,
    /// What Phones lists as last followed: the records' `listed` and the
    /// places whose phones are linked ([`phones_moved`]).
    pub(super) listed: (u8, u8),
    /// Status's `phones`, moved at each change of `listed`.
    pub(super) phones_told: u8,
    /// When the last paired phone's link ended, for an image its phone
    /// began and left ([`abandoned`]).
    pub(super) abandoned: Abandoned,
}

/// What the links follow of the records besides their numbers
/// ([`records_changed`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Followed {
    /// Whether the node is public.
    pub(super) public: bool,
    /// Phones paired, which the advertising follows.
    pub(super) paired: usize,
}

impl State {
    /// Whether `slot` is a guest's link: the node is public and the link
    /// is not a paired phone's.
    pub(super) fn guest(&self, slot: usize) -> bool {
        public() && self.phones[slot].record.is_none()
    }

    /// The live links of record `i`'s phone: one, as a link is known by
    /// its phone's identity.
    pub(super) fn slots_of(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        (0..LINKS).filter(move |&s| self.phones[s].live && self.phones[s].record == Some(i))
    }

    /// The recipient tag each live link that is no paired phone's last
    /// wrote, by its slot: the guests' links a guest's give-back may go to
    /// (`GivenBacks::give_back`).
    pub(super) fn guests(&self) -> [Option<u8>; LINKS] {
        self.phones
            .map(|p| p.tag.filter(|_| p.live && p.record.is_none()))
    }

    /// A bit for each record whose phone is linked now.
    pub(super) fn linked(&self) -> u8 {
        (0..LINKS)
            .filter_map(|s| self.phones[s].record.filter(|_| self.phones[s].live))
            .fold(0u8, |m, i| m | 1 << i)
    }
}

/// The page of the neighbour table the node wrote as a phone read it, so
/// that the link keeps no copy of what the core holds (spec "Phone link",
/// Neighbours; [`Request::Neighbours`]). Only the node writes it, for the
/// link whose turn at asking it is ([`ASKING`]), and that link sets its
/// value from it with no wait between.
pub(super) static NEIGHBOURS: Mutex<CriticalSectionRawMutex, RefCell<heapless::Vec<u8, READ_LEN>>> =
    Mutex::new(RefCell::new(heapless::Vec::new()));
pub(super) const READ_LEN: usize = neighbours::MAX_LEN;

/// The Inbox each link's phone read last, by the link's slot: each link's
/// task writes its own ([`inbox_read`]), so that no link's read waits on
/// another's or overwrites it, and sets the value from it before each of
/// its requests, as the attribute table is every link's.
pub(super) static INBOXES: Mutex<CriticalSectionRawMutex, RefCell<[InboxValue; LINKS]>> =
    Mutex::new(RefCell::new([const { heapless::Vec::new() }; LINKS]));
pub(super) type InboxValue = heapless::Vec<u8, { Message::MAX_LEN }>;

pub(super) static PUBLISHED: Mutex<CriticalSectionRawMutex, RefCell<Published>> =
    Mutex::new(RefCell::new(Published {
        status: Status::EMPTY,
        boot_ends: None,
        counts: [0; RECORDS],
        told_status: None,
    }));

pub(super) static TOLD: Mutex<CriticalSectionRawMutex, RefCell<Told>> =
    Mutex::new(RefCell::new(Told {
        status: Status::EMPTY,
        counts: [0; RECORDS],
        flags: None,
    }));

/// What the links keep of their phones. Zero bytes until [`init`] sets
/// it, before any task runs: as the static's value, its first form would
/// be copied from the flash at boot.
// SAFETY: all zero bytes are a valid `State`: rustc checks the value of a
// static when it is built.
pub(super) static LINK: Mutex<CriticalSectionRawMutex, RefCell<State>> =
    Mutex::new(RefCell::new(unsafe { MaybeUninit::zeroed().assume_init() }));

/// What the links keep, set up once at boot, before any task runs.
pub fn init() {
    LINK.lock(|l| {
        *l.borrow_mut() = State {
            given_back: GivenBacks::new(),
            numbers: [None; RECORDS],
            // As no records say.
            followed: Followed {
                public: true,
                paired: 0,
            },
            phones: [Peer::NONE; LINKS],
            turn: Turn::new(),
            confirm: None,
            listed: (0, 0),
            phones_told: 0,
            abandoned: Abandoned::new(),
        }
    });
}

/// What became of each pairing's messages and the guests', apart from
/// [`LINK`] so that its 2 KB start as zero bytes rather than be built at
/// [`init`] (`bark_fw_logic::notices`).
pub(super) static NOTICES: Mutex<CriticalSectionRawMutex, RefCell<Notices>> =
    Mutex::new(RefCell::new(Notices::new()));

/// The guests' bits (`bark_fw_logic::guest_bits`), raised by the node's
/// loop (`node_side::raise`) and followed by the advertising; zero bytes,
/// all down, at boot.
pub(super) static GUEST_BITS: Mutex<CriticalSectionRawMutex, RefCell<Bits>> =
    Mutex::new(RefCell::new(Bits::new()));
/// Raised when a guests' bit is raised: the advertising looks at the bits
/// again.
pub(super) static BITS_RAISED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The phone's request of the node, and the node's answer: taken, or
/// not.
pub(super) static REQUEST: crate::turn::Ask<(From, Request), Answer> = crate::turn::Ask::new();
/// The node's answer to the request it took, until the step that gave it
/// has published what it changed ([`answer`]).
pub(super) static ANSWERING: Mutex<CriticalSectionRawMutex, Cell<Option<(Mark, Answer)>>> =
    Mutex::new(Cell::new(None));
/// A turn that every link's slot may wait for at once.
type Queue = crate::turn::Queue<LINKS>;

/// One request at a time goes to the node, from whichever link.
pub(super) static ASKING: Queue = Queue::new();
/// Raised for each link when its phone is to be notified: the status, a
/// message given back, a notice.
pub(super) static NOTIFY: [Signal<CriticalSectionRawMutex, Notify>; LINKS] =
    [const { Signal::new() }; LINKS];
/// Raised when the advertisement is to change or may start again: the
/// public setting changed, a link ended, or a phone's reboot was asked for
/// or dropped.
pub(super) static ADVERTISE: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// Raised once the image's start has written the flash (`update::started`):
/// the controller starts only then, since that writes the flash directly,
/// which the controller's radio timing could not wait for.
pub static MAY_START: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// What to notify, and whether a guest's link, or the link itself, is to
/// close.
#[derive(Clone, Copy, Default)]
pub(super) struct Notify {
    pub(super) status: bool,
    pub(super) given_back: bool,
    pub(super) notices: bool,
    pub(super) answer: bool,
    pub(super) close_guests: bool,
    /// The link is to end: its phone's bond was removed
    /// (spec "Phone link", Phones), or the node reboots.
    pub(super) close: bool,
}

/// Notify every link's phone of `n`.
pub(super) fn notify(n: Notify) {
    for slot in 0..LINKS {
        notify_one(slot, n);
    }
}

pub(super) fn notify_one(slot: usize, n: Notify) {
    let both = match NOTIFY[slot].try_take() {
        Some(o) => Notify {
            status: o.status || n.status,
            given_back: o.given_back || n.given_back,
            notices: o.notices || n.notices,
            answer: o.answer || n.answer,
            close_guests: o.close_guests || n.close_guests,
            close: o.close || n.close,
        },
        None => n,
    };
    NOTIFY[slot].signal(both);
}
