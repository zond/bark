//! The attribute table: the GAP and GATT services and the link's, the
//! handles a guest may use, and Service Changed for a phone whose table is
//! old.

use core::mem::MaybeUninit;

use bark_fw_logic::link::Access;
use bark_link::update::Progress;
use bark_link::{le_bytes, neighbours, uuid, Message, Node, Status};
use static_cell::StaticCell;
use trouble_host::att::{AttClient, AttCmd, AttReq};
use trouble_host::prelude::*;

use super::bonds::record_of;
use super::fmt::HostError;
use super::LINKS;

/// The GATT server: the GAP and GATT services, which [`server`] builds,
/// and the link's.
#[gatt_server(attribute_table_size = GAP_GATT_ATTRIBUTES + Link::ATTRIBUTE_COUNT, connections_max = LINKS)]
pub struct Server {
    pub link: Link,
}

/// Attributes of the GAP and GATT services: each service's declaration;
/// the device name and appearance, a declaration and a value each; Service
/// Changed, a declaration, a value and its descriptor; the database hash,
/// a declaration and a value.
const GAP_GATT_ATTRIBUTES: usize = 1 + 2 * 2 + 1 + 3 + 2;

/// The GATT service's characteristics (Vol 3 Part G §7).
pub(super) struct Gatt {
    /// Service Changed, indicated to a bonded phone whose table is old
    /// ([`tell_of_change`]).
    pub(super) service_changed: Characteristic<[u8; 4]>,
}

/// Every handle, the range Service Changed names (Vol 3 Part G §7.1):
/// the phone discovers the whole table again, which costs it a few round
/// trips once per version.
const ALL_HANDLES: [u8; 4] = {
    let [a, b] = 0x0001u16.to_le_bytes();
    let [c, d] = 0xffffu16.to_le_bytes();
    [a, b, c, d]
};

/// A client characteristic configuration descriptor, whose value the
/// server keeps for each client (Vol 3 Part G §3.3.3.3).
pub(super) struct Cccd(pub(super) u16);

impl AttributeHandle for Cccd {
    type Value = [u8; 2];
    fn handle(&self) -> u16 {
        self.0
    }
}

/// Build the attribute table: the GAP service, with `name`; the GATT
/// service, with Service Changed (Vol 3 Part G §7.1) and the database
/// hash (Bluetooth Core 5.1, Vol 3 Part G §7.3); and the link's
/// service.
///
/// The host's own GAP builder leaves the GATT service empty, which tells
/// a phone that the table never changes, so the phone would keep a table
/// it cached for good. The hash lets a phone that reads it see a change
/// without waiting for an indication.
///
/// Built in its static, as `Server::new` would build it on the stack,
/// where the table and its copies took 9.7 KB. Not inlined, so that its
/// frame and the host's ([`host`]) are not held at once.
#[inline(never)]
pub(super) fn server(name: &'static str) -> &'static (Server<'static>, Gatt) {
    static SERVER: StaticCell<(Server<'static>, Gatt)> = StaticCell::new();
    // Readable by any link: discovery shows the same table to anyone.
    static HASH: StaticCell<[u8; 16]> = StaticCell::new();
    let slot = SERVER.uninit();
    let whole = slot.as_mut_ptr();
    // SAFETY: a field's place in the static, not yet set up, which
    // `MaybeUninit` allows.
    let attributes = unsafe { place(&raw mut (*whole).0.server) };
    let (_, (link, service_changed, hash)) = AttributeServer::new_in(attributes, |table| {
        let mut gap = table.add_service(Service::new(service::GAP));
        gap.add_characteristic_ro(characteristic::DEVICE_NAME, name);
        gap.add_characteristic_ro(characteristic::APPEARANCE, &appearance::UNKNOWN);
        gap.build();
        let mut gatt = table.add_service(Service::new(service::GATT));
        let service_changed = gatt
            .add_characteristic_small(
                characteristic::SERVICE_CHANGED,
                [CharacteristicProp::Indicate],
                ALL_HANDLES,
            )
            .build();
        let hash = gatt
            .add_characteristic_ro(characteristic::DATABASE_HASH, &[0u8; 16])
            .build();
        gatt.build();
        (Link::new(table), service_changed, hash)
    });
    // Fails to build if `Server` gains a field the writes below leave out.
    let _ = |Server { server: _, link: _ }: Server<'_>| ();
    // SAFETY: the attribute server is set up above, and these are the
    // other two fields; the whole is then set up.
    let built: &'static (Server<'static>, Gatt) = unsafe {
        (&raw mut (*whole).0.link).write(link);
        (&raw mut (*whole).1).write(Gatt { service_changed });
        let slot: &'static MaybeUninit<_> = slot;
        slot.assume_init_ref()
    };
    // The hash covers the hash's declaration but not its value (5.1,
    // Vol 3 Part G §7.3.1), so it is taken once the table is whole.
    let value = HASH.init(built.0.table().hash().to_le_bytes());
    hash.set_ro(&built.0, value)
        .unwrap_or_else(|e| panic!("the database hash: {}", HostError(&e)));
    built
}

/// The place `p` points to, as one not yet set up.
///
/// # Safety
///
/// `p` points into a static, and nothing else refers to its place.
unsafe fn place<T>(p: *mut T) -> &'static mut MaybeUninit<T> {
    unsafe { &mut *p.cast() }
}

/// The service and its characteristics, each with room for its value's
/// longest form (spec "Phone link"), and each open only to a link
/// encrypted with an authenticated key, which only a pairing by the code
/// on the node's screen makes: any other read, write or subscription is
/// answered with ATT's insufficient authentication (Vol 3 Part F
/// §3.4.1.1), the phone's cue to pair. Those a guest needs open on a
/// public node, which the host cannot tell: they are open here, and
/// [`allowed`] answers for them.
///
/// A write's values are not kept: the node takes each as a request
/// ([`Request`]), so Send, Map point, Image and Recipient have no
/// storage.
#[gatt_service(uuid = le_bytes(uuid::SERVICE))]
pub struct Link {
    #[characteristic(uuid = le_bytes(uuid::NODE), read)]
    pub node: [u8; Node::LEN],
    #[characteristic(uuid = le_bytes(uuid::STATUS), read, notify)]
    pub status: [u8; Status::LEN],
    #[characteristic(uuid = le_bytes(uuid::SEND), write)]
    pub send: (),
    #[characteristic(uuid = le_bytes(uuid::INBOX), read, write)]
    pub inbox: heapless::Vec<u8, { Message::MAX_LEN }>,
    #[characteristic(uuid = le_bytes(uuid::GIVEN_BACK), read, notify)]
    pub given_back: heapless::Vec<u8, { bark_link::GivenBack::LEN }>,
    #[characteristic(uuid = le_bytes(uuid::MAP_POINT), write, permissions(authenticated))]
    pub map_point: (),
    #[characteristic(uuid = le_bytes(uuid::CLOCK), read, write, permissions(authenticated))]
    pub clock: [u8; bark_link::NodeTime::LEN],
    #[characteristic(uuid = le_bytes(uuid::HOME), read, write, permissions(authenticated))]
    pub home: [u8; bark_link::home::Home::LEN],
    #[characteristic(uuid = le_bytes(uuid::NEIGHBOURS), read, write, permissions(authenticated))]
    pub neighbours: heapless::Vec<u8, { neighbours::MAX_LEN }>,
    #[characteristic(uuid = le_bytes(uuid::UPDATE), read, write, permissions(authenticated))]
    pub update: heapless::Vec<u8, { Progress::LEN }>,
    #[characteristic(uuid = le_bytes(uuid::IMAGE), write, write_without_response, permissions(authenticated))]
    pub image: (),
    #[characteristic(uuid = le_bytes(uuid::RECIPIENT), write)]
    pub recipient: (),
    #[characteristic(uuid = le_bytes(uuid::PUBLIC), read, write, permissions(authenticated))]
    pub public: [u8; bark_link::Public::LEN],
    #[characteristic(uuid = le_bytes(uuid::ASK), read, write, notify, permissions(authenticated))]
    pub ask: heapless::Vec<u8, { bark_link::Answer::LEN }>,
    #[characteristic(uuid = le_bytes(uuid::PHONES), read, write, permissions(authenticated))]
    pub phones: heapless::Vec<u8, { bark_link::phones::MAX_LEN }>,
    #[characteristic(uuid = le_bytes(uuid::NOTICES), read, notify)]
    pub notices: heapless::Vec<u8, { bark_link::Notices::MAX_LEN }>,
}

/// The handles a guest may use on a public node: the values of Node,
/// Status, Send, Inbox, Given back, Notices and Recipient, and the
/// subscriptions to Status, Given back and Notices (spec "Phone link",
/// Public nodes).
pub(super) fn open_handles(link: &Link) -> [u16; 10] {
    let cccd = |h: Option<u16>| h.expect("it notifies");
    [
        link.node.handle,
        link.status.handle,
        cccd(link.status.cccd_handle),
        link.send.handle,
        link.inbox.handle,
        link.given_back.handle,
        cccd(link.given_back.cccd_handle),
        link.notices.handle,
        cccd(link.notices.cccd_handle),
        link.recipient.handle,
    ]
}

/// What `att` touches, for [`link::allowed`]: a read by type of an open
/// value's type or a subscription's is told apart here, where the
/// host's UUIDs are.
pub(super) fn access<'a>(att: &'a AttClient<'_>) -> Access<'a> {
    match att {
        AttClient::Request(
            AttReq::Read { handle }
            | AttReq::ReadBlob { handle, .. }
            | AttReq::Write { handle, .. }
            | AttReq::PrepareWrite { handle, .. },
        )
        | AttClient::Command(AttCmd::Write { handle, .. }) => Access::One(*handle),
        AttClient::Request(AttReq::ReadMultiple { handles }) => Access::Several(handles),
        AttClient::Request(AttReq::ReadByType {
            start,
            end,
            attribute_type,
        }) => {
            let open_types = [
                uuid::NODE,
                uuid::STATUS,
                uuid::SEND,
                uuid::INBOX,
                uuid::GIVEN_BACK,
                uuid::NOTICES,
                uuid::RECIPIENT,
            ]
            .map(|u| Uuid::new_long(le_bytes(u)));
            Access::ByType {
                start: *start,
                end: *end,
                open_type: open_types.contains(attribute_type)
                    || *attribute_type == Uuid::new_short(CCCD_TYPE),
            }
        }
        _ => Access::Other,
    }
}

/// The client characteristic configuration descriptor's type (Bluetooth
/// Assigned Numbers, Descriptors).
const CCCD_TYPE: u16 = 0x2902;

/// Bring a paired phone's attribute table up to date
/// (spec "Phone link", Changes to the table): on its link, encrypted with
/// its record's bond, keep its subscription to Service Changed with the
/// bond, as a bonded client's is kept across connections (Vol 3 Part G
/// §3.3.3.3), and while it is subscribed and the table it last saw is of
/// another link version, indicate Service Changed over every handle; once
/// the phone confirms, it has the table of this version. `written` is
/// whether the phone has just written its subscription, which then stands
/// as written; else the kept one is put back.
pub(super) async fn tell_of_change(
    gatt: &Gatt,
    changes: &Cccd,
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    written: bool,
) {
    let Some(i) = record_of(conn) else {
        return;
    };
    let Some(mut bond) = crate::phones::read(|p| p.get(i).and_then(|r| r.bond)) else {
        return;
    };
    let before = bond;
    let live = conn
        .get(changes)
        .is_ok_and(|v| CCCD::from(u16::from_le_bytes(v)).should_indicate());
    bond.service_changed = live || (!written && bond.service_changed);
    if bond.service_changed && !live {
        let mut on = CCCD::default();
        on.set_indicate(true);
        if let Err(e) = conn.set(changes, &on.raw().to_le_bytes()) {
            log::error!("ble: the kept subscription {}", HostError(&e));
        }
    }
    if bond.service_changed && bond.seen != bark_link::VERSION {
        log::info!(
            "ble: service changed: the phone of record {} saw version {}, this is {}",
            i,
            bond.seen,
            bark_link::VERSION
        );
        match gatt
            .service_changed
            .indicate(conn, &ALL_HANDLES, false)
            .await
        {
            Ok(()) => {
                log::info!("ble: service changed confirmed");
                bond.seen = bark_link::VERSION;
            }
            Err(e) => log::warn!("ble: service changed {}", HostError(&e)),
        }
    }
    if bond != before {
        crate::phones::with(|p| p.set_keys(i, bond));
    }
}
