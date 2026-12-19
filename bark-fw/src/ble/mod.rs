//! The phone link (spec "Phone link"): Nordic's SoftDevice Controller
//! under its multiprotocol service layer (MPSL), and TrouBLE's host over
//! it, serving the GATT service whose values `bark-link` encodes.
//!
//! The MPSL takes RTC0, TIMER0, the TEMP sensor, PPI channels 19, 30 and
//! 31 and the clocks, and runs the RADIO, RTC0 and TIMER0 interrupts at
//! priority 0; the controller takes PPI channels 17, 18 and 20 to 29
//! (nrf-sdc's documentation). So the embassy clock runs on RTC1, every
//! other interrupt runs below priority 0 (`main.rs`), the die temperature
//! comes from the MPSL (`radio.rs`), and the 32 MHz crystal is asked of
//! it (`main.rs`).
//!
//! The node's side (`node.rs`) and this side meet in two places: the node
//! publishes what the phone reads after every step of its driver
//! ([`PUBLISHED`]), and takes what the phone writes as requests, one at a
//! time, each answered before the phone's write is ([`REQUEST`]; roadmap
//! D117). What the links keep of their phones is their own ([`LINK`]).
//!
//! The link is the paired phones' (spec "Phone link", Pairing; roadmap
//! D135, D168): every characteristic of the service needs a link
//! encrypted with an authenticated key, the node shows the passkey of a
//! pairing on its screen, and it keeps a record for each phone paired,
//! up to eight, in flash (`phones.rs`, `store.rs`), all alike.
//! On a public node guests use it too (spec "Phone link", Public nodes; roadmap
//! D150): a link for each paired phone and one more, [`LINKS`] at most,
//! each served by a slot of its own ([`slot`]), the characteristics a
//! guest needs open on any of them ([`allowed`]), every phone's inbox read
//! and confirmed one way, from the place of whoever reads ([`Reader`];
//! `mailbox.rs`), and the one message the node holds for its phones taken
//! in turn ([`Turn`]).
//!
//! A paired phone keeps the attribute table it discovered; the node tells
//! it when the table has changed since, by the link version its record
//! keeps ([`tell_of_change`]; spec "Phone link", Changes to the table).
//!
//! A paired phone stages a new image through Update and Image, which this
//! task serves itself, across its connections (`update::Phone`; spec
//! "Phone link", Updates from the phone).

mod advertising;
mod bonds;
mod controller;
mod fmt;
mod gatt;
mod node_side;
mod serving;
mod state;
mod values;
mod writes;

use bark_fw_logic::abandoned::Look;
use bark_fw_logic::link;
use bark_link::phones::RECORDS;
use bark_node::install::Links;
use embassy_futures::select::{select, Either};
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, NoopRawMutex};
use embassy_sync::signal::Signal;
use nrf_sdc::SoftdeviceController;
use static_cell::StaticCell;
use trouble_host::prelude::*;

use advertising::{advertise, ADV_RETRY};
use bonds::{information, Whose};
use controller::{address, resolving_list};
pub use controller::{controller, mpsl, MpslParts};
use fmt::{HostError, StackError};
use gatt::{server, Cccd, Gatt, Server};
pub use node_side::{
    answer, booting, given_back, given_backs_hold, given_backs_kept, given_backs_restore,
    linked_records, notice, phones_moved, publish, raise, records_changed, refuse_taken,
    serve_read, status, take_request, take_send, told_status, waiting,
};
use node_side::{asking, public, turn_moved};
use serving::Serving;
pub use state::{init, Request, MAY_START};
use state::{notify, Notify, Peer, ADVERTISE, INBOXES, LINK, NOTIFY};

/// Links at once: one for each phone the node keeps a record for and one
/// more, for a phone that pairs or a guest (spec "Phone link", Pairing;
/// roadmap D168). Each costs 5.4 KB of static RAM, the controller's
/// [`PER_LINK`], the host's 1.0 KB and its slot's task, all taken from the
/// stack (`bark-fw/README.md`, "Tasks and the stack").
pub const LINKS: usize = RECORDS + 1;
/// Room for L2CAP's connection-oriented channels (Vol 3 Part A §10),
/// none: the node registers no protocol for them, so it opens none and
/// refuses every one a phone asks for, and ATT and the signalling run on
/// fixed channels, which take no room (Vol 3 Part A §2.1).
const CHANNELS: usize = 0;
/// Advertising sets: the advertisement, and the second that carries the
/// guests' bits (spec "Phone link", The guests' bits).
const ADV_SETS: usize = 2;
/// Bonds the host holds: the records', and the one a pairing adds before
/// [`settle`] takes it into a record or away.
const BONDS: usize = RECORDS + 1;

type Stack = trouble_host::Stack<'static, SoftdeviceController<'static>, DefaultPacketPool>;

/// The update a paired phone stages, across its links, a link at a time,
/// and [`abandoned`], which drops an image left.
type Update = crate::turn::Shared<NoopRawMutex, Staging, { LINKS + 1 }>;

/// The update, and room for the header a begin carries, kept here rather
/// than in every link's task, as one is staged at a time.
pub struct Staging {
    phone: crate::update::Phone,
    header: [u8; bark_link::update::HEADER_LEN],
}

/// The advertising, which one slot does at a time.
type Advertising = crate::turn::Shared<
    NoopRawMutex,
    Peripheral<'static, SoftdeviceController<'static>, DefaultPacketPool>,
    LINKS,
>;

/// Run the host, and the links' slots each in a task of its own
/// ([`slot`]), for ever. `internal` and `flash` are the internal flash,
/// through the MPSL and read directly, for the update (`update::Phone`).
pub async fn run(
    spawner: embassy_executor::Spawner,
    controller: SoftdeviceController<'static>,
    internal: &'static crate::store::SharedFlash,
    flash: &'static crate::update::Flash,
) {
    let stack = start(spawner, controller, internal, flash);
    let mut runner = stack.runner();
    loop {
        if let Err(e) = runner.run().await {
            log::error!("ble: host {}", StackError(&e));
        }
    }
}

/// Set up the host, the attribute table and the slots, in their statics.
/// Not inlined, so that what building them takes of the stack is given
/// back once they are built, not held in [`run`]'s frame by every poll
/// of the host for as long as the node runs.
#[inline(never)]
fn start(
    spawner: embassy_executor::Spawner,
    controller: SoftdeviceController<'static>,
    internal: &'static crate::store::SharedFlash,
    flash: &'static crate::update::Flash,
) -> &'static Stack {
    let stack = host(controller);
    resolving_list();
    for i in 0..RECORDS {
        let Some(r) = crate::phones::read(|p| p.get(i).copied()) else {
            continue;
        };
        let Some(b) = r.bond else {
            let what = if r.only_removed() {
                "a removed home"
            } else {
                "a home"
            };
            log::info!("ble: record {} number {}, {}, no bond", i, r.number, what);
            continue;
        };
        match stack.add_bond_information(information(&b)) {
            Ok(()) => log::info!(
                "ble: record {} number {} table seen at version {}, service changed {}, home {}, {}",
                i,
                r.number,
                b.seen,
                b.service_changed,
                r.key.home().is_some(),
                Whose(&b)
            ),
            Err(e) => log::error!("ble: record {}'s bond {}", i, HostError(&e)),
        }
    }
    records_changed();
    static NAME: StaticCell<[u8; bark_link::NAME_LEN]> = StaticCell::new();
    let name = core::str::from_utf8(NAME.init(bark_link::name(crate::node_id())))
        .expect("the name is ASCII");
    let (server, gatt) = server(name);
    static ADVERTISING: StaticCell<Advertising> = StaticCell::new();
    let advertising = ADVERTISING.init(Advertising::new(stack.peripheral()));
    static UPDATE: StaticCell<Update> = StaticCell::new();
    let update = UPDATE.init(Update::new(Staging {
        phone: crate::update::Phone::new(internal, flash),
        header: [0; bark_link::update::HEADER_LEN],
    }));
    for i in 0..LINKS {
        let token = slot(i, stack, advertising, server, gatt, name, update);
        spawner.spawn(token.expect("one task a slot"));
    }
    spawner.spawn(abandoned(update).expect("one task"));
    stack
}

/// Drop an image a paired phone began and left, once no paired phone has
/// been linked for the delivery TTL (`bark_fw_logic::abandoned`; spec
/// "Phone link", "Updates from the phone"), for ever. It sleeps until
/// that time, or until the links or the update change.
#[embassy_executor::task]
fn abandoned(update: &'static Update) -> impl core::future::Future<Output = ()> {
    crate::build::timed(crate::Task::Link, async move {
        let look = || {
            let now = embassy_time::Instant::now().as_micros();
            let begun = crate::update::begun();
            LINK.lock(|l| l.borrow().abandoned.look(now, begun))
        };
        loop {
            match look() {
                Look::Keep => crate::update::CHANGED.wait().await,
                Look::Until(t) => {
                    let at = embassy_time::Instant::from_micros(t);
                    let _ =
                        select(embassy_time::Timer::at(at), crate::update::CHANGED.wait()).await;
                }
                Look::Drop => {
                    let mut u = update.take().await;
                    // Looked at again with the turn held: a phone may have
                    // linked, or the image moved on, meanwhile.
                    if look() == Look::Drop {
                        u.phone.abandon();
                    }
                }
            }
        }
    })
}

/// The host, in its static. Not inlined, as [`server`] is not: its state
/// passes through this frame.
#[inline(never)]
fn host(controller: SoftdeviceController<'static>) -> &'static Stack {
    static RESOURCES: StaticCell<
        HostResources<DefaultPacketPool, LINKS, CHANNELS, ADV_SETS, BONDS>,
    > = StaticCell::new();
    static STACK: StaticCell<Stack> = StaticCell::new();
    let resources = RESOURCES.init(HostResources::new());
    // The node shows a passkey and takes none: passkey entry, the phone
    // typing what the node displays (Vol 3 Part H §2.3.5.1, Table 2.8).
    STACK.init(
        trouble_host::new(controller, resources)
            .set_random_address(address())
            .set_io_capabilities(IoCapabilities::DisplayOnly)
            .build(),
    )
}

/// A slot for one link, for ever: advertise while the node may take a
/// link, one slot at a time, and serve the link that comes. Each is a task
/// of its own, so that its future lies in its own static storage, and the
/// stack holds one poll at a time.
#[embassy_executor::task(pool_size = LINKS)]
fn slot(
    i: usize,
    stack: &'static Stack,
    advertising: &'static Advertising,
    server: &'static Server<'static>,
    gatt: &'static Gatt,
    name: &'static str,
    update: &'static Update,
) -> impl core::future::Future<Output = ()> {
    crate::build::timed(
        crate::Task::Link,
        serve(i, stack, advertising, server, gatt, name, update),
    )
}

/// [`slot`]'s work.
async fn serve(
    i: usize,
    stack: &'static Stack,
    advertising: &'static Advertising,
    server: &'static Server<'static>,
    gatt: &'static Gatt,
    name: &'static str,
    update: &'static Update,
) {
    loop {
        let conn = {
            let mut p = advertising.take().await;
            loop {
                let public = public();
                let paired = crate::phones::read(|p| p.paired());
                let rebooting = crate::update::reboot_asked().is_some();
                if !link::takes_link(links(), paired, LINKS, rebooting) {
                    ADVERTISE.wait().await;
                    continue;
                }
                // Stopped and begun again as the setting changes, a link
                // ends or a phone pairs, which may free a link.
                match select(
                    advertise(&mut p, stack, server, name, public),
                    ADVERTISE.wait(),
                )
                .await
                {
                    Either::First(Ok(Some(conn))) => break conn,
                    // The guests' bits ask for the second advertisement, or
                    // no longer do.
                    Either::First(Ok(None)) => {}
                    Either::First(Err(e)) => {
                        log::error!("ble: advertising {}", StackError(&e));
                        embassy_time::Timer::after(ADV_RETRY).await;
                    }
                    Either::Second(()) => {}
                }
            }
        };
        let link = LINK.lock(|l| {
            let mut l = l.borrow_mut();
            let p = &mut l.phones[i];
            *p = Peer {
                live: true,
                link: p.link.wrapping_add(1),
                ..Peer::NONE
            };
            let link = p.link;
            l.turn.linked(i);
            link
        });
        log::info!("ble: link {} in slot {}", link, i);
        Serving {
            slot: i,
            stack,
            server,
            gatt,
            changes: Cccd(
                gatt.service_changed
                    .cccd_handle
                    .expect("Service Changed indicates"),
            ),
            conn: &conn,
            update,
        }
        .serve()
        .await;
        LINK.lock(|l| {
            let mut l = l.borrow_mut();
            let link = l.phones[i].link;
            l.phones[i] = Peer { link, ..Peer::NONE };
            l.turn.ended(i);
            INBOXES.lock(|v| v.borrow_mut()[i].clear());
            l.given_back.ended(i);
        });
        phones_moved();
        // A message waiting for this guest alone is now nobody's, and its
        // turn passes on.
        crate::node::WAKE.mailbox_changed();
        ADVERTISE.signal(());
        ENDED.signal(());
        turn_moved();
    }
}

/// Links up now.
pub fn links() -> usize {
    LINK.lock(|l| l.borrow().phones.iter().filter(|p| p.live).count())
}

/// What the links are doing, for a reboot into an image gathered over
/// the mesh (`bark_node::install::waits_for`). Mid-way is what a reset would
/// cut: a request written that the node has not answered, or whose reply
/// is not yet sent, a notification not yet sent, such as a message given
/// back, and a pairing. A link that is up and doing none of these is
/// idle however long it stays.
pub fn doing() -> Links {
    LINK.lock(|l| {
        let l = l.borrow();
        let links = (0..LINKS).map(|i| {
            let p = &l.phones[i];
            link::Doing {
                live: p.live,
                busy: p.sending || p.pairing || NOTIFY[i].signaled(),
            }
        });
        link::doing(asking(), links)
    })
}

/// Raised when a link has ended.
static ENDED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// Stop or start the advertising again, as a phone's reboot is asked for
/// or dropped (`update::reboot_now`).
pub fn advertise_anew() {
    ADVERTISE.signal(());
}

/// End every link before a reboot, so that each phone sees the node leave
/// at once rather than after its link's supervision timeout; resolves
/// once they have ended, or after the longest such timeout.
pub async fn close_all() {
    notify(Notify {
        close: true,
        ..Notify::default()
    });
    let ended = async {
        while links() > 0 {
            ENDED.wait().await;
        }
    };
    let _ = embassy_time::with_timeout(SUPERVISION_MAX, ended).await;
}

/// The longest supervision timeout a link has, 32 s (Bluetooth Core
/// Vol 6 Part B §4.5.2): by then a link whose end the phone does not
/// acknowledge has ended anyway.
pub const SUPERVISION_MAX: embassy_time::Duration = embassy_time::Duration::from_secs(32);
