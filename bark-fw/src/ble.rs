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

use core::cell::{Cell, RefCell};
use core::mem::MaybeUninit;

use bark_app_layer::mailbox::{Confirming, Search};
use bark_fw_logic::abandoned::{Abandoned, Look};
use bark_fw_logic::ask::Mark;
use bark_fw_logic::given_back::{Given, GivenBacks, To};
use bark_fw_logic::link::{self, Access, Answer};
use bark_link::neighbours;
use bark_link::phones::{Keys, RECORDS};
use bark_link::turn::Turn;
use bark_link::update::{Command, Piece, Progress, Refusal};
use bark_link::{
    le_bytes, seconds_left, uuid, GivenBack, Malformed, Message, Node, Status, ATT_MTU,
};
use bark_node::install::Links;
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{Instant, NodeId, Position, WireId};
use embassy_futures::select::{select, select3, Either, Either3};
use embassy_nrf::{peripherals, rng, Peri};
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, NoopRawMutex};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use nrf_mpsl::{raw as mpsl_raw, MultiprotocolServiceLayer};
use nrf_sdc::{self as sdc, SoftdeviceController};
use static_cell::StaticCell;
use trouble_host::att::{AttClient, AttCmd, AttReq};
use trouble_host::prelude::*;

/// Links at once: one for each phone the node keeps a record for and one
/// more, for a phone that pairs or a guest (spec "Phone link", Pairing;
/// roadmap D168). Each costs 5.6 KB of static RAM, the controller's
/// [`PER_LINK`], the host's 1.2 KB and its slot's task, all taken from the
/// stack (`bark-fw/README.md`, "Tasks and the stack").
pub const LINKS: usize = RECORDS + 1;
/// Room for L2CAP's connection-oriented channels (Vol 3 Part A §10),
/// none: the node registers no protocol for them, so it opens none and
/// refuses every one a phone asks for, and ATT and the signalling run on
/// fixed channels, which take no room (Vol 3 Part A §2.1).
const CHANNELS: usize = 0;
/// Advertising sets: the one advertisement.
const ADV_SETS: usize = 1;
/// Bonds the host holds: the records', and the one a pairing adds before
/// [`settle`] takes it into a record or away.
const BONDS: usize = RECORDS + 1;
/// Link-layer buffers each way: the controller's default for transmit,
/// three (`SDC_DEFAULT_TX_PACKET_COUNT`, `sdc.h`), and as many to receive.
const LL_BUFFERS: u8 = 3;
/// The link-layer payload: the ATT MTU and the 4-byte L2CAP header in one
/// packet (roadmap D119).
const LL_PAYLOAD: u16 = ATT_MTU + 4;

// The controller's memory for the peripheral links, one advertising set of
// a legacy advertisement's 31 bytes and the default filter accept list of
// 8, by the formulas of `sdc.h` (`SDC_MEM_PER_PERIPHERAL_LINK`,
// `SDC_MEM_PERIPHERAL_LINKS_SHARED`, `SDC_MEM_PER_ADV_SET`, `SDC_MEM_FAL`),
// which are upper bounds; the controller's own count is logged at boot.
const LL_OVERHEAD: usize = 15;
const LL_DEFAULT: usize = 27;
const PER_LINK: usize = 923
    + 2 * (LL_BUFFERS as usize * (LL_PAYLOAD as usize + LL_OVERHEAD) - (LL_DEFAULT + LL_OVERHEAD));
const LINKS_SHARED: usize = 17;
const ADV_DATA: usize = 31;
const ADV_SET: usize = (5184 + ADV_DATA * 18) / 10;
const FAL: usize = 4 + 8 * 8;
const SDC_MEM: usize = LINKS * PER_LINK + LINKS_SHARED + ADV_SET + FAL;

/// The advertising interval, 1022.5 ms, 1636 of the 0.625 ms units of the
/// advertising parameters (Vol 4 Part E §7.8.5; roadmap D120). The host
/// takes it as an embassy duration, in ticks of 1/32 768 s, and truncates
/// it to the units: so it is given as the ticks just over 1636 units,
/// since 1 022 500 µs truncated to ticks would make 1635.
///
/// For the bench, `BARK_ADV_INTERVAL_MS` at build time sets another, in
/// whole ms that are whole units (multiples of 5 ms), from the 20 ms the
/// advertising parameters allow (Vol 4 Part E §7.8.5): to see whether how
/// often the node advertises changes how often a central connects.
const ADV_UNITS: u64 = match option_env!("BARK_ADV_INTERVAL_MS") {
    None => 1636,
    Some(ms) => {
        let us = bark_parts::update::decimal(ms) as u64 * 1000;
        assert!(
            us.is_multiple_of(625),
            "BARK_ADV_INTERVAL_MS is a multiple of 5"
        );
        assert!(
            us >= 20_000 && us <= 10_240_000,
            "BARK_ADV_INTERVAL_MS is 20 to 10240"
        );
        us / 625
    }
};
const ADV_INTERVAL: embassy_time::Duration = embassy_time::Duration::from_ticks(
    (ADV_UNITS * 625 * embassy_time::TICK_HZ).div_ceil(1_000_000),
);
const _: () = assert!(ADV_INTERVAL.as_micros() / 625 == ADV_UNITS);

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
struct Gatt {
    /// Service Changed, indicated to a bonded phone whose table is old
    /// ([`tell_of_change`]).
    service_changed: Characteristic<[u8; 4]>,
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
struct Cccd(u16);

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
fn server(name: &'static str) -> &'static (Server<'static>, Gatt) {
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
}

/// What the MPSL takes.
pub struct MpslParts {
    pub rtc0: Peri<'static, peripherals::RTC0>,
    pub timer0: Peri<'static, peripherals::TIMER0>,
    pub temp: Peri<'static, peripherals::TEMP>,
    pub ppi19: Peri<'static, peripherals::PPI_CH19>,
    pub ppi30: Peri<'static, peripherals::PPI_CH30>,
    pub ppi31: Peri<'static, peripherals::PPI_CH31>,
}

/// Start the MPSL, once, on the 32.768 kHz clock's source found at boot
/// (`bark_image::lfclk`): it starts the clock again on any other source,
/// which a running watchdog's hold on the clock does not allow. The
/// accuracy it is told is the bound that holds whatever crystal is fitted
/// (`bark_fw_logic::lfclk`): a figure too small would narrow the windows
/// in which the controller listens for the phone. The RC oscillator is
/// calibrated as often as the MPSL recommends, which holds it to its own
/// bound.
pub fn mpsl(
    p: MpslParts,
    source: bark_image::lfclk::Source,
) -> &'static MultiprotocolServiceLayer<'static> {
    static MPSL: StaticCell<MultiprotocolServiceLayer<'static>> = StaticCell::new();
    let lfclk = match source {
        bark_image::lfclk::Source::Crystal => mpsl_raw::mpsl_clock_lfclk_cfg_t {
            source: mpsl_raw::MPSL_CLOCK_LF_SRC_XTAL as u8,
            rc_ctiv: 0,
            rc_temp_ctiv: 0,
            accuracy_ppm: bark_fw_logic::lfclk::CRYSTAL_BOUND_PPM as u16,
            skip_wait_lfclk_started: mpsl_raw::MPSL_DEFAULT_SKIP_WAIT_LFCLK_STARTED != 0,
        },
        bark_image::lfclk::Source::Rc => mpsl_raw::mpsl_clock_lfclk_cfg_t {
            source: mpsl_raw::MPSL_CLOCK_LF_SRC_RC as u8,
            rc_ctiv: mpsl_raw::MPSL_RECOMMENDED_RC_CTIV as u8,
            rc_temp_ctiv: mpsl_raw::MPSL_RECOMMENDED_RC_TEMP_CTIV as u8,
            accuracy_ppm: bark_fw_logic::lfclk::RC_CALIBRATED_PPM as u16,
            skip_wait_lfclk_started: mpsl_raw::MPSL_DEFAULT_SKIP_WAIT_LFCLK_STARTED != 0,
        },
    };
    // One timeslot session: the stored state's flash writes (`store.rs`).
    static SESSIONS: StaticCell<nrf_mpsl::SessionMem<1>> = StaticCell::new();
    let parts = nrf_mpsl::Peripherals::new(p.rtc0, p.timer0, p.temp, p.ppi19, p.ppi30, p.ppi31);
    let mpsl = MultiprotocolServiceLayer::with_timeslots(
        parts,
        crate::Irqs,
        lfclk,
        SESSIONS.init(nrf_mpsl::SessionMem::new()),
    )
    // The errno as a number: the error's `Debug` names every errno.
    .unwrap_or_else(|e| panic!("the MPSL did not start: {}", i32::from(e)));
    MPSL.init(mpsl)
}

/// Build the controller: a peripheral that advertises, with the data
/// length extension (roadmap D119).
pub fn controller(
    p: sdc::Peripherals<'static>,
    rng: Peri<'static, peripherals::RNG>,
    mpsl: &'static MultiprotocolServiceLayer<'static>,
) -> Result<SoftdeviceController<'static>, sdc::Error> {
    static RNG: StaticCell<rng::Rng<'static, embassy_nrf::mode::Blocking>> = StaticCell::new();
    static MEM: StaticCell<sdc::Mem<SDC_MEM>> = StaticCell::new();
    // Privacy: once a phone bonds, the host puts its identity key in the
    // controller's resolving list, and its run ends if a command of the
    // list fails; the controller takes them only with privacy (`sdc.h`,
    // `sdc_support_le_privacy`).
    let builder = sdc::Builder::new()?
        .support_adv()
        .support_peripheral()
        .support_dle_peripheral()
        .support_le_privacy()
        .peripheral_count(LINKS as u8)?
        .buffer_cfg(LL_PAYLOAD, LL_PAYLOAD, LL_BUFFERS, LL_BUFFERS)?;
    let need = builder.required_memory()?;
    log::info!("ble: controller memory {} of {} bytes", need, SDC_MEM);
    crate::boot::note(|f| f.controller = Some((need, SDC_MEM)));
    // Bias correction makes the generator's bits uniform (nRF52840 Product
    // Specification, RNG); it is off at reset. The host's keys and nonces
    // come from it through LE Rand, with no generator of the host's own
    // between.
    let rng = rng::Rng::new_blocking(rng);
    rng.set_bias_correction(true);
    builder.build(p, RNG.init(rng), mpsl, MEM.init(sdc::Mem::new()))
}

/// The BLE host's AES-128 (`vendor/README.md`), on the chip's AES block.
/// While the controller is enabled, the block is reached only through the
/// MPSL's function, which shares it with the controller (`sdc_soc.h`).
#[no_mangle]
fn trouble_host_aes128(key: &[u8; 16], block: &mut [u8; 16]) {
    let clear = *block;
    // SAFETY: the MPSL is started in `main` before the host exists, and the
    // three buffers are 16 bytes each, as the function reads and writes.
    // `clear` is on the stack, in the RAM the block reads directly.
    unsafe {
        mpsl_raw::mpsl_ecb_block_encrypt_extended(
            key.as_ptr(),
            clear.as_ptr(),
            block.as_mut_ptr(),
            mpsl_raw::MPSL_ECB_CLEARTEXT_IN_LOCAL_RAM,
        )
    }
}

/// The BLE host's random numbers (`vendor/README.md`), from the
/// controller's LE Rand (Bluetooth Core Vol 4 Part E §7.8.23), which draws
/// on the chip's generator given to the controller in [`controller`] and is
/// specified fit for keys (Vol 2 Part H §2). The host draws them in its
/// pairing's synchronous steps, so the controller's command is called
/// directly, not through the host's asynchronous HCI path.
#[no_mangle]
fn trouble_host_random(dest: &mut [u8]) {
    for chunk in dest.chunks_mut(8) {
        let mut out = sdc::raw::sdc_hci_cmd_le_rand_return_t { random_number: 0 };
        // SAFETY: the controller is built before the host exists, and its
        // commands are synchronous calls from thread mode, so none is in
        // progress when this one starts.
        let status = unsafe { sdc::raw::sdc_hci_cmd_le_rand(&mut out) };
        // A key from a failed draw would be guessable.
        assert!(status == 0, "LE Rand failed: {status:#x}");
        chunk.copy_from_slice(&out.random_number.to_le_bytes()[..chunk.len()]);
    }
}

/// What the phone asks of the node, one at a time: the link answers the
/// phone's write once the node has answered it.
// One request at a time waits ([`REQUEST`]); the small ones costing a
// message's room there is what a single place for any request takes.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy)]
pub enum Request {
    /// A message to send (spec "Phone link", Sending).
    Send {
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
struct Peer {
    /// A link is up in the slot.
    live: bool,
    /// Counts the slot's links, for the log.
    link: u32,
    /// The record whose bond the link is encrypted with: a paired
    /// phone's.
    record: Option<usize>,
    /// The recipient tag it wrote (spec "Phone link", Public nodes).
    tag: Option<u8>,
    /// A guest's place on this link: the last of its messages it
    /// confirmed, 0 before the oldest the ring holds (spec "Public
    /// nodes").
    place: u32,
    /// A pairing runs on its link.
    pairing: bool,
    /// A pairing on its link would be refused, every record being in use
    /// ([`refresh`]).
    refuses: bool,
    /// A reply to its write or a notification is on its way to it, until
    /// it is sent.
    sending: bool,
    /// The slot it reads the neighbour table from (spec "Phone link",
    /// Neighbours); 0 at each connection.
    neighbours_from: u8,
    /// The place it reads the records from (spec "Phone link", Phones); 0
    /// at each connection.
    phones_from: u8,
    /// The version its phone was last told the node is about to install,
    /// for the log; 0 at each connection.
    installing: u16,
}

impl Peer {
    const NONE: Peer = Peer {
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
struct Published {
    /// The status but for the countdown, which is read against `boot_ends`,
    /// and what each phone reads of it alone.
    status: Status,
    /// When the first rotation ends, while it runs.
    boot_ends: Option<Instant>,
    /// For each record, its person's items not yet confirmed, as Status
    /// says them to its phone.
    counts: [u8; RECORDS],
    /// The last neighbour's status the node was told, which Ask reads
    /// (spec "Phone link", Ask).
    told_status: Option<bark_link::Answer>,
}

/// What the phones were last told of what the node publishes, for when to
/// tell them again: the publisher's own.
struct Told {
    status: Status,
    counts: [u8; RECORDS],
    /// The flags byte last logged.
    flags: Option<u8>,
}

/// What the links keep of their phones. The links' tasks write it; the
/// node's loop does at two moments, as it takes a phone's message
/// ([`take_request`]) and as it gives one back ([`given_back`]): the core
/// may give a message back in the step that takes it, and the two are
/// kept in their order by being written as they happen.
struct State {
    /// What each phone was last given back, a paired phone's kept across
    /// its links.
    given_back: GivenBacks<LINKS>,
    /// The records' numbers as last followed ([`records_changed`]).
    numbers: [Option<u16>; RECORDS],
    /// What else of the records was last followed.
    followed: Followed,
    /// The phones, by their links' slots.
    phones: [Peer; LINKS],
    /// Whose turn it is at the one message the node holds for its phones,
    /// and so whose Ready is set (spec "Phone link", Sending).
    turn: Turn<LINKS>,
    /// The code of a change to the phones on the screen, if one is (spec "Phone link",
    /// Phones).
    confirm: Option<bark_link::phones::Code>,
    /// What Phones lists as last followed: the records' `listed` and the
    /// places whose phones are linked ([`phones_moved`]).
    listed: (u8, u8),
    /// Status's `phones`, moved at each change of `listed`.
    phones_told: u8,
    /// When the last paired phone's link ended, for an image its phone
    /// began and left ([`abandoned`]).
    abandoned: Abandoned,
}

/// What the links follow of the records besides their numbers
/// ([`records_changed`]).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Followed {
    /// Whether the node is public.
    public: bool,
    /// Phones paired, which the advertising follows.
    paired: usize,
}

impl State {
    /// Whether `slot` is a guest's link: the node is public and the link
    /// is not a paired phone's.
    fn guest(&self, slot: usize) -> bool {
        public() && self.phones[slot].record.is_none()
    }

    /// The live links of record `i`'s phone: one, as a link is known by
    /// its phone's identity.
    fn slots_of(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        (0..LINKS).filter(move |&s| self.phones[s].live && self.phones[s].record == Some(i))
    }

    /// A bit for each record whose phone is linked now.
    fn linked(&self) -> u8 {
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
static NEIGHBOURS: Mutex<CriticalSectionRawMutex, RefCell<heapless::Vec<u8, READ_LEN>>> =
    Mutex::new(RefCell::new(heapless::Vec::new()));
const READ_LEN: usize = neighbours::MAX_LEN;

/// The Inbox each link's phone read last, by the link's slot: each link's
/// task writes its own ([`inbox_read`]), so that no link's read waits on
/// another's or overwrites it, and sets the value from it before each of
/// its requests, as the attribute table is every link's.
static INBOXES: Mutex<CriticalSectionRawMutex, RefCell<[InboxValue; LINKS]>> =
    Mutex::new(RefCell::new([const { heapless::Vec::new() }; LINKS]));
type InboxValue = heapless::Vec<u8, { Message::MAX_LEN }>;

static PUBLISHED: Mutex<CriticalSectionRawMutex, RefCell<Published>> =
    Mutex::new(RefCell::new(Published {
        status: Status::EMPTY,
        boot_ends: None,
        counts: [0; RECORDS],
        told_status: None,
    }));

static TOLD: Mutex<CriticalSectionRawMutex, RefCell<Told>> = Mutex::new(RefCell::new(Told {
    status: Status::EMPTY,
    counts: [0; RECORDS],
    flags: None,
}));

/// What the links keep of their phones. Zero bytes until [`init`] sets
/// it, before any task runs: as the static's value, its first form would
/// be copied from the flash at boot.
// SAFETY: all zero bytes are a valid `State`: rustc checks the value of a
// static when it is built.
static LINK: Mutex<CriticalSectionRawMutex, RefCell<State>> =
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

/// The phone's request of the node, and the node's answer: taken, or
/// not.
static REQUEST: crate::turn::Ask<(From, Request), Answer> = crate::turn::Ask::new();
/// The node's answer to the request it took, until the step that gave it
/// has published what it changed ([`answer`]).
static ANSWERING: Mutex<CriticalSectionRawMutex, Cell<Option<(Mark, Answer)>>> =
    Mutex::new(Cell::new(None));
/// A turn that every link's slot may wait for at once.
type Queue = crate::turn::Queue<LINKS>;

/// One request at a time goes to the node, from whichever link.
static ASKING: Queue = Queue::new();
/// Raised for each link when its phone is to be notified: the status or a
/// message given back.
static NOTIFY: [Signal<CriticalSectionRawMutex, Notify>; LINKS] = [const { Signal::new() }; LINKS];
/// Raised when the advertisement is to change or may start again: the
/// public setting changed, a link ended, or a phone's reboot was asked for
/// or dropped.
static ADVERTISE: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// Raised once the image's start has written the flash (`update::started`):
/// the controller starts only then, since that writes the flash directly,
/// which the controller's radio timing could not wait for.
pub static MAY_START: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// What to notify, and whether a guest's link, or the link itself, is to
/// close.
#[derive(Clone, Copy, Default)]
struct Notify {
    status: bool,
    given_back: bool,
    answer: bool,
    close_guests: bool,
    /// The link is to end: its phone's bond was removed
    /// (spec "Phone link", Phones), or the node reboots.
    close: bool,
}

/// Notify every link's phone of `n`.
fn notify(n: Notify) {
    for slot in 0..LINKS {
        notify_one(slot, n);
    }
}

fn notify_one(slot: usize, n: Notify) {
    let both = match NOTIFY[slot].try_take() {
        Some(o) => Notify {
            status: o.status || n.status,
            given_back: o.given_back || n.given_back,
            answer: o.answer || n.answer,
            close_guests: o.close_guests || n.close_guests,
            close: o.close || n.close,
        },
        None => n,
    };
    NOTIFY[slot].signal(both);
}

/// The battery step the status is notified at: 1 % of a cell's charge
/// between the low level and full on the cell's curve
/// (`BatteryLevels::DESIGN`, `BATTERY_FULL_MV`), on average, rounded up.
const BATTERY_STEP_MV: u16 = (bark_node::battery::BATTERY_FULL_MV
    - bark_node::battery::BatteryLevels::DESIGN.low_mv)
    .div_ceil(100 - bark_node::battery::BATTERY_LOW_PERCENT as u16);

// The step spec "Phone link", Status, states.
const _: () = assert!(BATTERY_STEP_MV == 8);

/// The node's side, after a step: publish the status and, for each
/// record, the count of its person's items its phone has not confirmed
/// (spec "Phone link", Receiving; "Mailbox"), the last counts standing
/// while none are given. The phones are notified of a change of the
/// flags, the relays, the neighbours heard, a count, the address or the
/// version it is about to install, or of the battery by a step (spec
/// "Phone link", Status).
pub fn publish(status: Status, counts: Option<[u8; RECORDS]>) {
    let counts = PUBLISHED.lock(|p| {
        let mut p = p.borrow_mut();
        let counts = counts.unwrap_or(p.counts);
        p.counts = counts;
        p.status = status;
        counts
    });
    let (changed, flags) = TOLD.lock(|t| {
        let mut t = t.borrow_mut();
        // The GPS's signal moves every second while it runs, and its age
        // every minute: read, not notified.
        let quiet = |s: Status| Status {
            boot_left_s: 0,
            battery_mv: 0,
            gps_cn0: 0,
            gps_age: Status::EMPTY.gps_age,
            ..s
        };
        let changed = quiet(t.status) != quiet(status)
            || t.status.battery_mv.abs_diff(status.battery_mv) >= BATTERY_STEP_MV
            || t.counts != counts;
        if changed {
            t.status = status;
            t.counts = counts;
        }
        // The flags as the phone reads them, at the first publish and each
        // change, for the bench to check reads against.
        let flags = status.encode()[0];
        let new_flags = t.flags != Some(flags);
        t.flags = Some(flags);
        (changed, new_flags.then_some(flags))
    });
    if let Some(flags) = flags {
        log::info!(
            "ble: status flags={:#04x} relays={} heard={} address={}",
            flags,
            status.relays,
            status.heard,
            status.address.unwrap_or_default()
        );
    }
    let turn = turn_advanced();
    if changed || turn {
        notify(Notify {
            status: true,
            ..Notify::default()
        });
    }
}

/// The status as the node last published it.
pub fn status() -> Status {
    PUBLISHED.lock(|p| p.borrow().status)
}

/// Whether the node is public (spec "Phone link", Public nodes).
pub fn public() -> bool {
    crate::phones::read(|p| p.public())
}

/// The node's side: the value a phone reads now, if one asks
/// ([`NEIGHBOURS`]), written by `write` for the request into its buffer.
pub fn serve_read(write: impl FnOnce(&Request, &mut [u8; READ_LEN]) -> usize) {
    take_request(|_, r| match *r {
        Request::Neighbours(_) => {
            let mut b = [0; READ_LEN];
            let n = write(r, &mut b);
            NEIGHBOURS.lock(|v| {
                let mut v = v.borrow_mut();
                v.clear();
                let _ = v.extend_from_slice(&b[..n]);
            });
            Some(((), true))
        }
        _ => None,
    });
}

/// The node's side: the first rotation's end, from `AppEvent::Boot`.
pub fn booting(ends: Option<Instant>) {
    PUBLISHED.lock(|p| p.borrow_mut().boot_ends = ends);
}

/// The node's side: a phone's message was given back, to the phone its
/// `tag` names: a guest's while its link lasts, a paired phone's kept with
/// its record for its next (spec "Phone link", Given back, Public nodes).
pub fn given_back(tag: u8, given: Given) {
    let to = LINK.lock(|l| {
        let mut l = l.borrow_mut();
        match l.given_back.give_back(tag, given) {
            Some(To::Record(i)) => l.slots_of(i).next(),
            Some(To::Guest(slot)) => Some(slot),
            None => {
                log::info!(
                    "ble: given back id={:08x} tag={}: no pairing or guest's link holds the tag; dropped",
                    given.msg_id.0,
                    tag
                );
                None
            }
        }
    });
    if let Some(slot) = to {
        notify_one(
            slot,
            Notify {
                given_back: true,
                ..Notify::default()
            },
        );
    }
}

/// The node's side: a neighbour told its status, for every paired phone
/// (spec "Phone link", Ask).
pub fn told_status(answer: bark_link::Answer) {
    PUBLISHED.lock(|p| p.borrow_mut().told_status = Some(answer));
    let to = LINK.lock(|l| {
        let l = l.borrow();
        let paired = (0..LINKS).filter(|&i| l.phones[i].live && l.phones[i].record.is_some());
        paired.fold(0u16, |m, i| m | 1 << i)
    });
    for slot in (0..LINKS).filter(|&i| to & (1 << i) != 0) {
        notify_one(
            slot,
            Notify {
                answer: true,
                ..Notify::default()
            },
        );
    }
}

/// The last answer as Ask reads it: empty before the first.
fn answer_now() -> heapless::Vec<u8, { bark_link::Answer::LEN }> {
    PUBLISHED.lock(|p| match p.borrow().told_status {
        Some(a) => heapless::Vec::from_slice(&a.encode()).expect("it fits"),
        None => heapless::Vec::new(),
    })
}

/// The node's side: take the request waiting if `f` takes it, with the
/// answer `f` gives, which goes to the phone after the step ([`answer`]).
pub fn take_request<R>(f: impl FnOnce(From, &Request) -> Option<(R, bool)>) -> Option<R> {
    let (mark, (r, answer, sent)) = REQUEST.take_if(|(from, request)| {
        let (r, answer) = f(*from, request)?;
        let sent = matches!(request, Request::Send { .. }).then_some(*from);
        Some((r, answer, sent.filter(|_| answer)))
    })?;
    if let Some(from) = sent {
        // A phone's message taken: what it was given back before is
        // over, and the turn passes on.
        LINK.lock(|l| {
            let mut l = l.borrow_mut();
            l.given_back.taken(from.slot, from.record);
            l.turn.taken(from.slot);
        });
    }
    let answer = if answer { Answer::Taken } else { Answer::Not };
    ANSWERING.lock(|a| a.set(Some((mark, answer))));
    Some(r)
}

/// The node's side: the request the step took is refused after all, as
/// the core told in that step, with `why` ([`answer`]).
pub fn refuse_taken(why: Answer) {
    ANSWERING.lock(|a| a.set(a.get().map(|(mark, _)| (mark, why))));
}

/// The node's side: what `f` makes of the request that waits, which
/// waits on.
pub fn waiting<R>(f: impl FnOnce(From, &Request) -> R) -> Option<R> {
    let mut seen = None;
    REQUEST.take_if(|(from, request)| {
        seen = Some(f(*from, request));
        None::<()>
    });
    seen
}

/// The node's side: take the phone's message if one waits, as `f` hands
/// it to the core with the tag of its sender (`bark_fw_logic::given_back`).
pub fn take_send<R>(f: impl FnOnce(Position, NodeId, &[u8], u8) -> R) -> Option<R> {
    let from = waiting(|from, _| from)?;
    let tag = LINK.lock(|l| l.borrow_mut().given_back.tag(from.slot, from.record))?;
    take_request(|_, r| match r {
        Request::Send {
            dst_pos,
            dst_id,
            len,
            payload,
        } => Some((
            f(*dst_pos, *dst_id, &payload[..usize::from(*len)], tag),
            true,
        )),
        _ => None,
    })
}

/// The node's side, after a step and its [`publish`]: answer the request
/// the step took, or one it was woken for and did not take, no; so that
/// what the phone reads after its write is answered shows the write.
pub fn answer(woken: bool) {
    if woken {
        if let Some((mark, ())) = REQUEST.take_if(|_| Some(())) {
            ANSWERING.lock(|a| a.set(Some((mark, Answer::Not))));
        }
    }
    if let Some((mark, a)) = ANSWERING.lock(|a| a.take()) {
        REQUEST.answer(mark, a);
    }
}

/// Whether a request waits for the node or for its answer.
fn asking() -> bool {
    REQUEST.waits() || ANSWERING.lock(|a| a.get().is_some())
}

/// How long the link waits for the node to take its request: half the ATT
/// transaction's 30 s (Vol 3 Part F §3.3.3), so that the phone has its
/// answer before it gives up. The node takes it within one step of its
/// driver, at most a frame's airtime and a flash erase, and answers what
/// it took at that step's end.
const ANSWER_WAIT: embassy_time::Duration = embassy_time::Duration::from_secs(15);

/// Hand `request` from `from` to the node and wait for its answer, after
/// any other link's.
async fn ask(from: From, request: Request) -> bool {
    ask_in_time(from, request).await == Some(Answer::Taken)
}

/// As [`ask`], none when the node did not take the request within
/// [`ANSWER_WAIT`]: the request is given up then, and the node does not
/// take it later.
async fn ask_in_time(from: From, request: Request) -> Option<Answer> {
    let _one = ASKING.turn().await;
    let mut asking = core::pin::pin!(REQUEST.ask((from, request)));
    // The request is made as `asking` is first polled, before the node is
    // woken for it.
    let late = async {
        crate::node::WAKE.link_asks();
        embassy_time::Timer::after(ANSWER_WAIT).await
    };
    match select(asking.as_mut(), late).await {
        Either::First(answer) => Some(answer),
        // Taken, its answer comes at the step's end: a message the node
        // took is not answered as refused.
        Either::Second(()) if !REQUEST.waits() => Some(asking.await),
        Either::Second(()) => {
            log::warn!("ble: the node did not answer");
            None
        }
    }
}

/// Move the turn on to now (`bark_link::turn`). Whether it moved.
fn turn_advanced() -> bool {
    let ready = status().ready;
    LINK.lock(|l| l.borrow_mut().turn.advance(now(), ready))
}

/// Move the turn on to now, and tell every phone if it moved.
fn turn_moved() {
    if turn_advanced() {
        notify(Notify {
            status: true,
            ..Notify::default()
        });
    }
}

fn now() -> Instant {
    crate::clock::core_now()
}

/// The status as the phone in `slot` reads it now: ready in its turn
/// alone, its count its own person's items not confirmed, and `phones`,
/// both none for a guest. It moves no turn: whatever moves it tells every
/// phone ([`turn_moved`], [`publish`]).
fn status_now(slot: usize) -> Status {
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

fn given_back_now(slot: usize) -> heapless::Vec<u8, { GivenBack::LEN }> {
    LINK.lock(|l| {
        let l = l.borrow();
        match l.given_back.read(slot, l.phones[slot].record) {
            Some(g) => heapless::Vec::from_slice(&g.value(now()).encode()).expect("it fits"),
            None => heapless::Vec::new(),
        }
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
fn inbox_now(slot: usize) -> InboxValue {
    INBOXES.lock(|v| v.borrow()[slot].clone())
}

/// Who reads an Inbox, and from where (spec "Receiving", "Public
/// nodes"): a paired phone after the last its record says it confirmed, a
/// guest after its place on its link.
#[derive(Clone, Copy)]
enum Reader {
    Record(usize),
    Guest { tag: u8, place: u32 },
}

impl Reader {
    /// The one reading on `from`'s link; none for a guest without a tag,
    /// which has no messages, and for a link that is neither.
    fn of(from: From) -> Option<Reader> {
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
    fn search(self, id: Option<WireId>) -> Option<Search> {
        match self {
            Reader::Record(i) => crate::mailbox::search_of(i, id),
            Reader::Guest { tag, place } => Some(Search::new(tag, place, id)),
        }
    }
}

/// The Inbox `from` reads now, which becomes its link's value: the oldest
/// of its messages after its place, with the message ID it arrived with,
/// empty when none (spec "Receiving"), looked for a step at a time.
async fn inbox_read(from: From) {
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
                match select(advertise(&mut p, server, name, public), ADVERTISE.wait()).await {
                    Either::First(Ok(conn)) => break conn,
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
            l.given_back.linked(i);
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

/// What the phones were given back and their pairings' tags, to keep
/// across a reboot into a new image, at `now` (`tables.rs`).
pub fn given_backs_kept(now: bark_proto::Instant) -> [u8; bark_node::tables::PHONES_LEN] {
    LINK.lock(|l| {
        let l = l.borrow();
        l.given_back.keep(l.numbers, now)
    })
}

/// At boot, before the links start: what [`given_backs_kept`] kept, read
/// at `now` against the records as they are now.
pub fn given_backs_restore(
    kept: &[u8; bark_node::tables::PHONES_LEN],
    now: bark_proto::Instant,
    away: bark_proto::Duration,
) {
    let numbers = crate::phones::read(|p| p.records.map(|r| r.map(|r| r.number)));
    LINK.lock(|l| {
        let mut l = l.borrow_mut();
        let held = l.given_back.held();
        l.given_back = GivenBacks::kept(kept, numbers, now, away);
        l.given_back.hold(held);
        l.numbers = numbers;
    });
}

/// At boot: the tag of the message of its own the node kept, which no
/// phone takes while the node may give it back (`given_back::GivenBacks::hold`).
pub fn given_backs_hold(tag: u8) {
    LINK.lock(|l| l.borrow_mut().given_back.hold(Some(tag)));
}

/// The records changed (`phones::with`): if their numbers, the public
/// setting or the phones paired did, the links, the advertising, the
/// node's loop and the phones follow what they say now (the mailbox and
/// the screen follow in `phones.rs`).
pub fn records_changed() {
    let (followed, numbers) = crate::phones::read(|p| {
        let followed = Followed {
            public: p.public(),
            paired: p.paired(),
        };
        (followed, p.records.map(|r| r.map(|r| r.number)))
    });
    let (was, renumbered) = LINK.lock(|l| {
        let mut l = l.borrow_mut();
        // A message given back to a record's phone is not a new record's.
        let l = &mut *l;
        let mut renumbered = false;
        for (i, (was, now)) in l.numbers.iter().zip(numbers).enumerate() {
            if *was != now {
                l.given_back.record_changed(i);
                renumbered = true;
            }
        }
        l.numbers = numbers;
        (core::mem::replace(&mut l.followed, followed), renumbered)
    });
    if was == followed && !renumbered {
        return;
    }
    ADVERTISE.signal(());
    crate::node::WAKE.mailbox_changed();
    notify(Notify {
        status: true,
        close_guests: was.public && !followed.public,
        ..Notify::default()
    });
}

/// The records whose phones are linked now, a bit each.
pub fn linked_records() -> u8 {
    LINK.lock(|l| l.borrow().linked())
}

/// What Phones lists may have changed: the records, as `with` changed
/// them (`phones.rs`), or which of their phones are linked. If it did,
/// Status's `phones` moves and every phone still paired whose link is up
/// is told; a guest is told nothing (spec "Phone link", Status).
pub fn phones_moved() {
    let (listed, bonded) = crate::phones::read(|p| {
        let bonded = (0..RECORDS)
            .filter(|&i| p.get(i).is_some_and(|r| r.bond.is_some()))
            .fold(0u8, |m, i| m | 1 << i);
        (p.listed(), bonded)
    });
    let to = LINK.lock(|l| {
        let mut l = l.borrow_mut();
        let now = (listed, l.linked());
        if l.listed == now {
            return 0;
        }
        l.listed = now;
        l.phones_told = l.phones_told.wrapping_add(1);
        if l.abandoned
            .seen(embassy_time::Instant::now().as_micros(), now.1 != 0)
        {
            crate::update::CHANGED.signal(());
        }
        let paired = (0..LINKS).filter(|&s| {
            let p = &l.phones[s];
            p.live && p.record.is_some_and(|i| bonded & (1 << i) != 0)
        });
        paired.fold(0u16, |m, s| m | 1 << s)
    });
    for slot in (0..LINKS).filter(|&s| to & (1 << s) != 0) {
        notify_one(
            slot,
            Notify {
                status: true,
                ..Notify::default()
            },
        );
    }
}

/// The host holds the records' bonds and no other: one a pairing added
/// that no record took goes, and one a record holds that the host does
/// not comes back.
fn hold_records(stack: &Stack) {
    let mut want: heapless::Vec<BondInformation, RECORDS> = heapless::Vec::new();
    for b in crate::phones::read(|p| p.records.map(|r| r.and_then(|r| r.bond)))
        .into_iter()
        .flatten()
    {
        let _ = want.push(information(&b));
    }
    let mut other: heapless::Vec<Identity, BONDS> = heapless::Vec::new();
    let mut held: heapless::Vec<BondInformation, BONDS> = heapless::Vec::new();
    stack.with_bond_information(|bonds| {
        for b in bonds {
            match want.contains(b) {
                true => {
                    let _ = held.push(b.clone());
                }
                false => {
                    let _ = other.push(b.identity);
                }
            }
        }
    });
    for i in other {
        if let Err(e) = stack.remove_bond_information(i) {
            log::error!("ble: removing a bond {}", HostError(&e));
        }
    }
    for b in want.into_iter().filter(|b| !held.contains(b)) {
        if let Err(e) = stack.add_bond_information(b) {
            log::error!("ble: a record's bond {}", HostError(&e));
        }
    }
}

/// The phone of record `i` unpairs (spec "Phone link", Public nodes): its bond
/// goes, in the host and in flash, and its home stays; with the last bond
/// gone the node is public, as one nobody has paired with is, and its
/// screen says `PHONE UNPAIRED`.
fn unpair(stack: &Stack, i: usize) {
    crate::phones::with(|p| p.unpair(i));
    hold_records(stack);
    log::info!("ble: record {} unpaired by its phone; its home stays", i);
}

/// The controller's resolving list, which holds each bonded phone's
/// identity key so that the controller knows the phone's changing address
/// (Bluetooth Core Vol 6 Part B §4.7): logged at boot against the
/// records, for the bench, as the controller's documentation does not
/// give its size.
fn resolving_list() {
    let mut out = sdc::raw::sdc_hci_cmd_le_read_resolving_list_size_return_t {
        resolving_list_size: 0,
    };
    // SAFETY: the controller is built before the host runs, and its
    // commands are synchronous calls from thread mode, so none is in
    // progress when this one starts.
    let status = unsafe { sdc::raw::sdc_hci_cmd_le_read_resolving_list_size(&mut out) };
    let size = out.resolving_list_size;
    match (status, usize::from(size) >= RECORDS) {
        (0, true) => log::info!(
            "ble: resolving list holds {} keys, the {} records need {}",
            size,
            RECORDS,
            RECORDS
        ),
        (0, false) => log::error!(
            "ble: resolving list holds {} keys, the {} records need {}: phones past it are not known by their address",
            size,
            RECORDS,
            RECORDS
        ),
        (e, _) => log::error!("ble: LE Read Resolving List Size failed: {:#x}", e),
    }
}

/// The node's random static address: the factory's DEVICEADDR (nRF52840
/// Product Specification, FICR), its top two bits set as a static address
/// has them (Vol 6 Part B §1.3.2.1).
fn address() -> Address {
    let ficr = embassy_nrf::pac::FICR;
    let low = ficr.deviceaddr(0).read().to_le_bytes();
    let high = ficr.deviceaddr(1).read().to_le_bytes();
    Address::random([
        low[0],
        low[1],
        low[2],
        low[3],
        high[0],
        high[1] | 0b1100_0000,
    ])
}

/// The pause after advertising fails to start, so that a controller that
/// refuses keeps the log readable and the executor free.
const ADV_RETRY: embassy_time::Duration = embassy_time::Duration::from_secs(1);

/// Advertise until a phone connects (roadmap D120): the service's UUID,
/// or on a public node the public node's (spec "Phone link", Public nodes).
async fn advertise<'v, 's>(
    peripheral: &mut Peripheral<'v, SoftdeviceController<'static>, DefaultPacketPool>,
    server: &'s Server<'v>,
    name: &str,
    public: bool,
) -> Result<GattConnection<'v, 's, DefaultPacketPool>, BleHostError<sdc::Error>> {
    let uuid = match public {
        true => uuid::PUBLIC_NODE,
        false => uuid::SERVICE,
    };
    let mut adv = [0; ADV_DATA];
    let adv_len = AdStructure::encode_slice(
        &[
            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
            AdStructure::CompleteServiceUuids128(&[le_bytes(uuid)]),
        ],
        &mut adv,
    )?;
    let mut scan = [0; ADV_DATA];
    let scan_len = AdStructure::encode_slice(
        &[AdStructure::CompleteLocalName(name.as_bytes())],
        &mut scan,
    )?;
    let params = AdvertisementParameters {
        interval_min: ADV_INTERVAL,
        interval_max: ADV_INTERVAL,
        ..Default::default()
    };
    let advertiser = peripheral
        .advertise(
            &params,
            Advertisement::ConnectableScannableUndirected {
                adv_data: &adv[..adv_len],
                scan_data: &scan[..scan_len],
            },
        )
        .await?;
    log::info!(
        "ble: advertising every {} us, public {}",
        ADV_UNITS * 625,
        public
    );
    let conn = advertiser.accept().await?;
    let p = conn.params();
    // The record whose bond's identity, by its address or its IRK, is
    // this peer's: a bonded phone that has none is refused its key by the
    // host, and its link ends at once (spec "Phone link", The removed
    // phone).
    let peer = conn.peer_address();
    let bonded = crate::phones::read(|p| {
        (0..RECORDS).find(|&i| {
            p.get(i)
                .and_then(|r| r.bond)
                .is_some_and(|b| information(&b).identity.match_address(&peer))
        })
    });
    log::info!(
        "ble: connected peer={:?} record={:?} interval_us={} latency={} timeout_ms={}",
        peer,
        bonded,
        p.conn_interval.as_micros(),
        p.peripheral_latency,
        p.supervision_timeout.as_millis()
    );
    Ok(conn.with_attribute_server(server)?)
}

/// The record whose phone the link is: encrypted with an authenticated
/// key, which only a record's bond gives, as the host holds no other
/// ([`hold_records`]), and the record whose bond names the peer.
fn record_of(conn: &GattConnection<'_, '_, DefaultPacketPool>) -> Option<usize> {
    let raw = conn.raw();
    if raw.security_level().ok() != Some(SecurityLevel::EncryptedAuthenticated) {
        return None;
    }
    let peer = raw.peer_identity();
    crate::phones::read(|p| {
        (0..RECORDS).find(|&i| {
            p.get(i)
                .and_then(|r| r.bond)
                .is_some_and(|b| information(&b).identity.match_identity(&peer))
        })
    })
}

/// The phone's identity address, as the host knows it: a pairing from a
/// phone a record's bond names is taken on a full node
/// (spec "Phone link", Pairing).
fn identity(conn: &GattConnection<'_, '_, DefaultPacketPool>) -> (u8, [u8; 6]) {
    let a = conn.raw().peer_identity().addr;
    let mut addr = [0u8; 6];
    addr.copy_from_slice(a.addr.raw());
    (a.kind.into_inner(), addr)
}

/// The handles a guest may use on a public node: the values of Node,
/// Status, Send, Inbox, Given back and Recipient, and the subscriptions
/// to Status and Given back (spec "Phone link", Public nodes).
fn open_handles(link: &Link) -> [u16; 8] {
    let cccd = |h: Option<u16>| h.expect("it notifies");
    [
        link.node.handle,
        link.status.handle,
        cccd(link.status.cccd_handle),
        link.send.handle,
        link.inbox.handle,
        link.given_back.handle,
        cccd(link.given_back.cccd_handle),
        link.recipient.handle,
    ]
}

/// What `att` touches, for [`link::allowed`]: a read by type of an open
/// value's type or a subscription's is told apart here, where the
/// host's UUIDs are.
fn access<'a>(att: &'a AttClient<'_>) -> Access<'a> {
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

/// A link [`slot`] serves, and what it serves it with.
struct Serving<'a, 's, 'v> {
    slot: usize,
    stack: &'static Stack,
    server: &'static Server<'static>,
    gatt: &'static Gatt,
    /// Service Changed's subscription.
    changes: Cccd,
    conn: &'a GattConnection<'s, 'v, DefaultPacketPool>,
    update: &'static Update,
}

/// What a write asks of the link once it is answered.
#[derive(Default)]
struct After {
    /// The phone subscribed to Service Changed, or ended it.
    wrote_changes: bool,
    /// End the link.
    close: bool,
    /// Reboot, into the image the phone staged or the one running.
    reboot: Option<crate::update::Asked>,
}

impl Serving<'_, '_, '_> {
    /// Serve the link until it ends: answer its reads and writes, notify
    /// what changes, and pair.
    async fn serve(&self) {
        // A pairing that does not bond is refused ([`settle`]); the phone asks
        // to bond, and so the node offers it.
        if let Err(e) = self.conn.raw().set_bondable(true) {
            log::error!("ble: bondable {}", HostError(&e));
        }
        // What changed while no phone was connected is read, not notified.
        NOTIFY[self.slot].reset();
        refresh(self.slot, self.server, self.conn, self.update);
        let began = embassy_time::Instant::now();
        // When the code of the pairing under way was shown.
        let mut code = None;
        // The link was asked to close: its end takes a moment to come, and
        // the time that is up must not wake the loop again meanwhile.
        let mut closing = false;
        // A paired phone's link. Once the link is asked to close the host
        // no longer tells its security, so this is what it was last told.
        let mut paired = false;
        loop {
            if self.conn.raw().security_level().is_ok() {
                paired = record_of(self.conn).is_some();
            }
            // A link not a paired phone's ends in its time, a guest's and a
            // stranger's on a private node alike, one that pairs in its
            // pairing's (spec "Phone link", Pairing).
            let now = embassy_time::Instant::now();
            let pairing = LINK.lock(|l| l.borrow().phones[self.slot].pairing);
            code = pairing.then(|| code.unwrap_or(now));
            let ends = link::ends_at(
                paired,
                began.as_micros(),
                code.map(|c: embassy_time::Instant| c.as_micros()),
            )
            .map(embassy_time::Instant::from_micros)
            .filter(|_| !closing);
            if ends.is_some_and(|e| now >= e) {
                log::info!(
                    "ble: the link in slot {} ended after its time, {}",
                    self.slot,
                    if pairing {
                        "still pairing"
                    } else {
                        "not paired"
                    }
                );
                self.conn.raw().disconnect();
                closing = true;
            }
            let turn_ends = LINK.lock(|l| l.borrow().turn.ends());
            let next = link::wake_at(turn_ends.map(crate::clock::embassy), ends);
            let turn = async {
                match next {
                    Some(t) => embassy_time::Timer::at(t).await,
                    None => core::future::pending().await,
                }
            };
            match select3(self.conn.next(), NOTIFY[self.slot].wait(), turn).await {
                Either3::First(GattConnectionEvent::Gatt { event }) => self.request(event).await,
                Either3::First(GattConnectionEvent::Disconnected { reason }) => {
                    log::info!(
                        "ble: disconnected 0x{:02x} slot {}",
                        u8::from(reason),
                        self.slot
                    );
                    if paired {
                        self.update.take().await.phone.link_closed();
                    }
                    // A pairing cut short leaves no code on the screen.
                    if LINK.lock(|l| l.borrow().phones[self.slot].pairing) {
                        crate::display::pairing(None);
                    }
                    return;
                }
                Either3::First(event) => {
                    if self.link_event(event) {
                        tell_of_change(self.gatt, &self.changes, self.conn, false).await;
                    }
                }
                Either3::Second(n) => self.notified(n).await,
                // The turn passed on unused, or the link's time is up, which
                // the loop's start sees.
                Either3::Third(()) => turn_moved(),
            }
        }
    }

    /// Notify what changed for this link, and close it if asked.
    async fn notified(&self, n: Notify) {
        let (slot, conn, link) = (self.slot, self.conn, &self.server.link);
        LINK.lock(|l| l.borrow_mut().phones[slot].sending = true);
        // A guest's link ends with the public setting: a link that was a
        // guest's on the node public until now, not one that pairs.
        let pairing = LINK.lock(|l| l.borrow().phones[slot].pairing);
        if n.close_guests && link::guest(true, pairing, record_of(conn).is_some()) {
            log::info!("ble: no longer public; the guest in slot {} closed", slot);
            conn.raw().disconnect();
        }
        // Its phone's bond was removed by another phone, or the node
        // reboots.
        if n.close {
            log::info!("ble: the link in slot {} closed", slot);
            conn.raw().disconnect();
        }
        refresh(slot, self.server, conn, self.update);
        if n.status {
            let status = status_now(slot);
            let told = link.status.notify(conn, &status.encode(), true).await;
            // The bench checks that a phone hears of an install before
            // the reset.
            let new = LINK.lock(|l| {
                let p = &mut l.borrow_mut().phones[slot];
                let new = told.is_ok() && p.installing != status.installing;
                if new {
                    p.installing = status.installing;
                }
                new
            });
            if new && status.installing != 0 {
                log::info!(
                    "ble: the phone in slot {} told version {} is about to be installed",
                    slot,
                    status.installing
                );
            }
        }
        if n.given_back {
            let _ = link
                .given_back
                .notify(conn, &given_back_now(slot), true)
                .await;
        }
        if n.answer && record_of(conn).is_some() {
            let _ = link.ask.notify(conn, &answer_now(), true).await;
        }
        LINK.lock(|l| l.borrow_mut().phones[slot].sending = false);
    }

    /// A change of the link other than its end or a request: the pairing
    /// and the encryption, and what the controller settled. Whether the
    /// link was encrypted, and its phone is to be told of a changed table.
    fn link_event(&self, event: GattConnectionEvent<'_, '_, DefaultPacketPool>) -> bool {
        let (slot, conn) = (self.slot, self.conn);
        match event {
            GattConnectionEvent::PassKeyDisplay(key) => {
                // Whoever reads the USB log is at the node, as whoever
                // reads its screen is (spec "Phone link", Pairing).
                log::info!("ble: pairing, the code shown: {:06}", key.value());
                LINK.lock(|l| l.borrow_mut().phones[slot].pairing = true);
                crate::display::pairing(Some(key.value()));
            }
            GattConnectionEvent::PairingComplete {
                security_level,
                bond,
            } => {
                settle(self.stack, conn, security_level, bond);
                crate::display::pairing(None);
                LINK.lock(|l| {
                    let p = &mut l.borrow_mut().phones[slot];
                    p.record = record_of(conn);
                    p.pairing = false;
                });
                phones_moved();
                linked(conn);
            }
            GattConnectionEvent::PairingFailed(e) => {
                let refused = LINK.lock(|l| {
                    let mut l = l.borrow_mut();
                    l.phones[slot].pairing = false;
                    l.phones[slot].refuses
                });
                if refused {
                    log::info!(
                        "ble: pairing refused, every record in use; the screen says PHONES FULL"
                    );
                    crate::display::full();
                } else {
                    log::info!("ble: pairing failed {}", HostError(&e));
                    crate::display::pairing(None);
                }
                settle(self.stack, conn, SecurityLevel::NoEncryption, None);
            }
            GattConnectionEvent::Encrypted { security_level, .. } => {
                log::info!("ble: encrypted {:?}", security_level);
                LINK.lock(|l| l.borrow_mut().phones[slot].record = record_of(conn));
                phones_moved();
                linked(conn);
                return true;
            }
            GattConnectionEvent::BondLost => {
                log::info!("ble: a phone the node holds a bond with pairs again");
            }
            GattConnectionEvent::ConnectionParamsUpdated {
                conn_interval,
                peripheral_latency,
                supervision_timeout,
            } => {
                log::info!(
                    "ble: parameters interval_us={} latency={} timeout_ms={}",
                    conn_interval.as_micros(),
                    peripheral_latency,
                    supervision_timeout.as_millis()
                );
            }
            GattConnectionEvent::PhyUpdated { tx_phy, rx_phy } => {
                log::info!("ble: phy tx={:?} rx={:?}", tx_phy, rx_phy);
            }
            GattConnectionEvent::DataLengthUpdated {
                max_tx_octets,
                max_rx_octets,
                ..
            } => {
                log::info!("ble: data length tx={} rx={}", max_tx_octets, max_rx_octets);
            }
            _ => log::info!("ble: other connection event"),
        }
        false
    }

    /// Answer a read or a write of the phone's, and do what a write then
    /// asks.
    async fn request(&self, event: GattEvent<'_, '_, DefaultPacketPool>) {
        let (slot, conn, link) = (self.slot, self.conn, &self.server.link);
        // The update's pieces and its progress reads come many to a
        // second; the update logs its own changes instead.
        let incoming = event.payload().incoming();
        let piece = written(&incoming) == Some(link.image.handle);
        if !piece && read_of(&incoming) != Some(link.update.handle) {
            log_request(&incoming);
        }
        let from = From {
            slot,
            record: record_of(conn),
        };
        if !link::allowed(
            from.paired(),
            public(),
            &open_handles(link),
            access(&incoming),
        ) {
            if let Ok(reply) = event.reject(AttErrorCode::INSUFFICIENT_AUTHENTICATION) {
                reply.send().await;
            }
            return;
        }
        // The attribute server answers every kind of read from the values
        // it holds, a read by handle or by type, of one value or several:
        // they are brought up to date before each request is answered, but
        // for the later parts of a long read, which must read on in the
        // value its first part began, and a piece, which reads nothing.
        // Each phone's values are its own, set for its link before each
        // request, with no wait between.
        let continued = matches!(
            incoming,
            AttClient::Request(AttReq::ReadBlob { offset, .. }) if offset > 0
        );
        // A read of Neighbours asks the node for the page first: the table
        // is the core's, which only the node's task reads.
        if !continued && from.paired() && read_of(&incoming) == Some(link.neighbours.handle) {
            let start = LINK.lock(|l| l.borrow().phones[slot].neighbours_from);
            ask(from, Request::Neighbours(start)).await;
        }
        // Inbox is this link's own: however the phone reads it, it reads
        // its oldest message now, and a long read's later parts the value
        // its first part began, put back into the table with no wait
        // before the answer, as another link's request may have set it.
        let inbox = is_read(&incoming)
            && link::reads(
                link.inbox.handle,
                access(&incoming),
                of_type(&incoming, uuid::INBOX),
            );
        if inbox && !continued {
            inbox_read(from).await;
        }
        if !continued && !piece {
            refresh(slot, self.server, conn, self.update);
        }
        if inbox && continued {
            if let Err(e) = conn.set(&link.inbox, &inbox_now(slot)) {
                log::error!("ble: inbox {}", HostError(&e));
            }
        }
        let writing = written(&incoming).is_some();
        LINK.lock(|l| l.borrow_mut().phones[slot].sending = writing);
        let mut after = After::default();
        let reply = match event {
            GattEvent::Write(w) => {
                let answer = self.write(from, &w, &mut after).await;
                match answer {
                    Some(Ok(())) => w.accept_unprocessed(),
                    Some(Err(e)) => w.reject(e),
                    None => w.accept(),
                }
            }
            other => other.accept(),
        };
        if let Ok(reply) = reply {
            reply.send().await;
        }
        LINK.lock(|l| l.borrow_mut().phones[slot].sending = false);
        if after.wrote_changes {
            tell_of_change(self.gatt, &self.changes, conn, true).await;
        }
        if after.close {
            conn.raw().disconnect();
        }
        if let Some(asked) = after.reboot {
            // Asked once the answer is sent and before the link ends, so
            // that no link is taken from then on; the node's loop closes,
            // keeps what it holds and ends every link before it resets
            // (spec "Phone link", Updates from the phone). Its end comes
            // to [`serve`] as any link's does, which the host tells once.
            crate::update::reboot_now(asked);
            conn.raw().disconnect();
        }
    }

    /// The answer to a write by `from`, with what it asks of the link
    /// after: `None` for one the attribute server takes by its own rules,
    /// a subscription's descriptor above all.
    async fn write(
        &self,
        from: From,
        w: &WriteEvent<'_, '_, DefaultPacketPool>,
        after: &mut After,
    ) -> Option<Result<(), AttErrorCode>> {
        let (link, update) = (&self.server.link, self.update);
        let h = w.handle();
        after.wrote_changes = h == self.changes.0;
        Some(if h == link.image.handle {
            let taken = write_image(w, &mut update.take().await.phone).await;
            // A write without response has no answer to refuse with; the
            // phone reads Update instead.
            match w.payload().incoming() {
                AttClient::Command(_) => Ok(()),
                _ => taken,
            }
        } else if h == link.update.handle {
            let mut u = update.take().await;
            let answer = write_update(w, &mut u).await;
            after.reboot = answer.ok().flatten();
            let _ = self.conn.set(&link.update, &progress(&u.phone));
            answer.map(|_| ())
        } else if h == link.send.handle {
            write_send(from, w).await
        } else if h == link.inbox.handle {
            write_confirm(from, w).await
        } else if h == link.map_point.handle {
            write_map_point(from, w).await
        } else if h == link.clock.handle {
            let r = write_clock(from, w).await;
            // The node may have the time only now.
            linked(self.conn);
            r
        } else if h == link.home.handle {
            write_home(from, w)
        } else if h == link.phones.handle {
            write_phones(from, self.stack, w)
        } else if h == link.neighbours.handle {
            write_neighbours(self.slot, w)
        } else if h == link.ask.handle {
            write_ask(from, w).await
        } else if h == link.recipient.handle {
            let (r, end) = write_recipient(from, w);
            after.close = end;
            r
        } else if h == link.public.handle {
            let r = write_public(from, w);
            if let (Ok(true), Some(i)) = (r, from.record) {
                unpair(self.stack, i);
                // The link was a paired phone's, which it is no longer.
                after.close = true;
            }
            r.map(|_| ())
        } else {
            return None;
        })
    }
}

/// The longest supervision timeout a link has, 32 s (Bluetooth Core
/// Vol 6 Part B §4.5.2): by then a link whose end the phone does not
/// acknowledge has ended anyway.
pub const SUPERVISION_MAX: embassy_time::Duration = embassy_time::Duration::from_secs(32);

/// Update as the phone reads it.
fn progress(update: &crate::update::Phone) -> heapless::Vec<u8, { Progress::LEN }> {
    heapless::Vec::from_slice(&update.progress().encode()).expect("it fits")
}

/// The handle an ATT write writes, by request or command.
fn written(att: &AttClient<'_>) -> Option<u16> {
    match att {
        AttClient::Request(AttReq::Write { handle, .. })
        | AttClient::Command(AttCmd::Write { handle, .. }) => Some(*handle),
        _ => None,
    }
}

/// Whether `att` is a read request, of any kind.
fn is_read(att: &AttClient<'_>) -> bool {
    matches!(
        att,
        AttClient::Request(
            AttReq::Read { .. }
                | AttReq::ReadBlob { .. }
                | AttReq::ReadMultiple { .. }
                | AttReq::ReadByType { .. }
        )
    )
}

/// Whether `att` is a read by the type `u`.
fn of_type(att: &AttClient<'_>, u: u128) -> bool {
    matches!(
        att,
        AttClient::Request(AttReq::ReadByType { attribute_type, .. })
            if *attribute_type == Uuid::new_long(le_bytes(u))
    )
}

/// The handle an ATT read reads, whole or in part.
fn read_of(att: &AttClient<'_>) -> Option<u16> {
    match att {
        AttClient::Request(AttReq::Read { handle } | AttReq::ReadBlob { handle, .. }) => {
            Some(*handle)
        }
        _ => None,
    }
}

/// Bring a paired phone's attribute table up to date
/// (spec "Phone link", Changes to the table): on its link, encrypted with
/// its record's bond, keep its subscription to Service Changed with the
/// bond, as a bonded client's is kept across connections (Vol 3 Part G
/// §3.3.3.3), and while it is subscribed and the table it last saw is of
/// another link version, indicate Service Changed over every handle; once
/// the phone confirms, it has the table of this version. `written` is
/// whether the phone has just written its subscription, which then stands
/// as written; else the kept one is put back.
async fn tell_of_change(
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

/// The paired phone on `conn` is linked today: its record keeps the day,
/// written when it changes (spec "Phone link", Phones).
fn linked(conn: &GattConnection<'_, '_, DefaultPacketPool>) {
    let Some(i) = record_of(conn) else {
        return;
    };
    let day = crate::phones::today();
    let known = crate::phones::read(|p| p.get(i).map(|r| r.day));
    if day != 0 && known.is_some_and(|d| d != day) {
        crate::phones::with(|p| p.seen(i, day));
    }
}

/// After a pairing: an authenticated pairing that bonds, by the code on
/// the node's screen, so someone was at the node, takes a record, or
/// replaces the bond of the record whose bond names the same phone; on a
/// node with every record in use and a phone paired it is refused, and
/// its link closed (spec "Phone link", Pairing). A Just Works pairing, or
/// one that does not bond, changes no record, and its link is closed. The
/// host then holds the records' bonds and no other, so that a refused
/// pairing leaves every record's bond as it was, even one the host
/// replaced as the same phone's.
fn settle(
    stack: &Stack,
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    level: SecurityLevel,
    bond: Option<BondInformation>,
) {
    let authenticated = level == SecurityLevel::EncryptedAuthenticated;
    let paired = bond
        .as_ref()
        .filter(|b| b.is_bonded && authenticated)
        .map(keys_of);
    match paired {
        Some(keys) => {
            let newest = crate::mailbox::with(|m| m.newest()).unwrap_or(0);
            match crate::phones::with(|p| p.pair(keys, newest)) {
                Ok(how) => {
                    log::info!("ble: paired, {:?}, {}", how, Whose(&keys));
                }
                Err(bark_link::phones::Full) => {
                    log::warn!("ble: paired, but every record is in use; refused and closed");
                    crate::display::full();
                    conn.raw().disconnect();
                }
            }
        }
        None if level != SecurityLevel::NoEncryption => {
            log::warn!("ble: a pairing that is not authenticated or does not bond; closed");
            conn.raw().disconnect();
        }
        None => {}
    }
    hold_records(stack);
}

/// Whose a bond is, for the log: the identity address's kind and bytes,
/// most significant first as phones show them, and a fingerprint of its
/// IRK, the first byte of its sum, so that two logs tell whether the bond
/// is the same phone's.
struct Whose<'a>(&'a Keys);

impl core::fmt::Display for Whose<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let a = self.0.addr;
        write!(
            f,
            "phone kind={} addr={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} irk=",
            self.0.kind, a[5], a[4], a[3], a[2], a[1], a[0]
        )?;
        match self.0.irk {
            Some(k) => write!(f, "{:02x}", k.iter().fold(0u8, |s, b| s.wrapping_add(*b))),
            None => f.write_str("none"),
        }
    }
}

/// The host's bond of a record's.
fn information(b: &Keys) -> BondInformation {
    BondInformation::new(
        Identity {
            addr: Address::new(AddrKind::new(b.kind), BdAddr::new(b.addr)),
            irk: b.irk.and_then(IdentityResolvingKey::from_le_bytes),
        },
        LongTermKey::from_le_bytes(b.ltk),
        SecurityLevel::EncryptedAuthenticated,
        true,
    )
}

/// The keys to keep of a new pairing's bond: the phone discovers the table
/// of this version as it pairs, and has not subscribed yet.
fn keys_of(b: &BondInformation) -> Keys {
    let mut addr = [0u8; 6];
    addr.copy_from_slice(b.identity.addr.addr.raw());
    Keys {
        kind: b.identity.addr.kind.into_inner(),
        addr,
        irk: b.identity.irk.map(|k| k.to_le_bytes()),
        ltk: b.ltk.to_le_bytes(),
        seen: bark_link::VERSION,
        service_changed: false,
    }
}

/// Log an ATT request from the phone, the written bytes only by count, so
/// that the bench sees each step of a connection.
fn log_request(att: &AttClient<'_>) {
    log::info!("ble: att {}", AttLine(att));
}

/// An ATT request, each field by itself: the PDUs' derived `Debug` cost
/// 1.2 KB of flash.
struct AttLine<'a, 'd>(&'a AttClient<'d>);

impl core::fmt::Display for AttLine<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            AttClient::Request(AttReq::Write { handle, data })
            | AttClient::Command(AttCmd::Write { handle, data }) => {
                write!(f, "write handle={} len={}", handle, data.len())
            }
            AttClient::Request(AttReq::PrepareWrite {
                handle,
                offset,
                value,
            }) => write!(
                f,
                "prepare write handle={} offset={} len={}",
                handle,
                offset,
                value.len()
            ),
            AttClient::Request(AttReq::Read { handle }) => write!(f, "read handle={}", handle),
            AttClient::Request(AttReq::ReadBlob { handle, offset }) => {
                write!(f, "read blob handle={} offset={}", handle, offset)
            }
            AttClient::Request(AttReq::ReadMultiple { handles }) => {
                write!(f, "read multiple handles={}", handles.len() / 2)
            }
            AttClient::Request(AttReq::ReadByGroupType {
                start,
                end,
                group_type: uuid,
            }) => write!(
                f,
                "read by group type start={} end={} type={}",
                start,
                end,
                UuidHex(uuid)
            ),
            AttClient::Request(AttReq::ReadByType {
                start,
                end,
                attribute_type: uuid,
            }) => write!(
                f,
                "read by type start={} end={} type={}",
                start,
                end,
                UuidHex(uuid)
            ),
            AttClient::Request(AttReq::FindInformation {
                start_handle,
                end_handle,
            }) => write!(
                f,
                "find information start={} end={}",
                start_handle, end_handle
            ),
            AttClient::Request(AttReq::FindByTypeValue {
                start_handle,
                end_handle,
                att_type,
                att_value,
            }) => write!(
                f,
                "find by type value start={} end={} type={:04x} len={}",
                start_handle,
                end_handle,
                att_type,
                att_value.len()
            ),
            AttClient::Request(AttReq::ExchangeMtu { mtu }) => write!(f, "exchange mtu={}", mtu),
            AttClient::Request(AttReq::ExecuteWrite { flags }) => {
                write!(f, "execute write flags={}", flags)
            }
            AttClient::Confirmation(_) => f.write_str("confirmation"),
        }
    }
}

/// A UUID as hex digits, most significant first, as the specification
/// writes them.
struct UuidHex<'a>(&'a Uuid);

impl core::fmt::Display for UuidHex<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0
            .as_raw()
            .iter()
            .rev()
            .try_for_each(|b| write!(f, "{:02x}", b))
    }
}

/// Put what the node publishes now, as the phone in `slot` reads it,
/// into the attribute server's values. Update's is left as it was while
/// an update's write holds it, on the paired phone's link, which sets it
/// after.
fn refresh(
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

fn malformed(m: Malformed) -> AttErrorCode {
    AttErrorCode::new(m.att_error())
}

/// A written value, taken whole by `decode`; a write at an offset, the
/// later part of a long write, is refused.
fn value<T>(
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
    decode: impl FnOnce(&[u8]) -> Result<T, Malformed>,
) -> Result<T, AttErrorCode> {
    w.with_data(|offset, data| match offset {
        0 => decode(data).map_err(malformed),
        _ => Err(AttErrorCode::INVALID_OFFSET),
    })
}

const NOT_READY: AttErrorCode = AttErrorCode::new(bark_link::att::NOT_READY);
const REFUSED: AttErrorCode = AttErrorCode::new(bark_link::att::REFUSED);

/// Update, written: begin, commit or reboot (spec "Phone link", Updates
/// from the phone); the version a reboot asked for goes into, if it may go
/// ahead, or the refusal, which Update's read then says.
async fn write_update(
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
    staging: &mut Staging,
) -> Result<Option<crate::update::Asked>, AttErrorCode> {
    enum Asked {
        Begin,
        Commit,
        Reboot,
    }
    let Staging {
        phone: update,
        header,
    } = staging;
    let asked = w.with_data(|offset, data| match offset {
        0 => Ok(match Command::decode(data).map_err(malformed)? {
            Command::Begin(h) => {
                header.copy_from_slice(h);
                Asked::Begin
            }
            Command::Commit => Asked::Commit,
            Command::Reboot => Asked::Reboot,
        }),
        _ => Err(AttErrorCode::INVALID_OFFSET),
    })?;
    let done: Result<Option<crate::update::Asked>, Refusal> = match asked {
        Asked::Begin => update.begin(header).await.map(|()| None),
        Asked::Commit => update.commit().await.map(|()| None),
        Asked::Reboot => update.reboot().map(Some),
    };
    done.map_err(|_| REFUSED)
}

/// Image, written: a piece, taken where the bytes held end; one written
/// with a response elsewhere is answered 0x13.
async fn write_image(
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
    update: &mut crate::update::Phone,
) -> Result<(), AttErrorCode> {
    // A piece is one PDU, by request or command, never a long write
    // (spec "Phone link", Updates from the phone), so its bytes are read
    // where the event holds them, with no copy in the link's task.
    let data = match w.payload().incoming() {
        AttClient::Request(AttReq::Write { data, .. })
        | AttClient::Command(AttCmd::Write { data, .. }) => data,
        _ => return Err(AttErrorCode::INVALID_OFFSET),
    };
    let p = Piece::decode(data).map_err(malformed)?;
    match update.piece(p.offset, p.bytes).await {
        true => Ok(()),
        false => Err(malformed(Malformed::Value)),
    }
}

/// Send, written: the node takes the message, or answers not ready, as
/// it does a phone whose turn it is not, which the write asks for (spec
/// "Phone link", Sending).
async fn write_send(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
    let request = w.with_data(|offset, data| {
        if offset != 0 {
            return Err(AttErrorCode::INVALID_OFFSET);
        }
        let s = bark_link::Send::decode(data).map_err(malformed)?;
        let mut payload = [0; MAX_PAYLOAD];
        payload[..s.payload.len()].copy_from_slice(s.payload);
        Ok(Request::Send {
            dst_pos: s.dst_pos,
            dst_id: s.dst_id,
            len: s.payload.len() as u8,
            payload,
        })
    })?;
    // Out of turn, the write asks for the turn, which may pass to it now.
    LINK.lock(|l| l.borrow_mut().turn.ask(from.slot));
    turn_moved();
    if !status_now(from.slot).ready {
        return Err(NOT_READY);
    }
    // Ready says the turn is this phone's (roadmap D184): a request of
    // another phone's under way is waited for, not answered not ready.
    match ask(from, request).await {
        true => Ok(()),
        false => Err(NOT_READY),
    }
}

/// Inbox, written: the phone has the message with this ID and every one
/// of its before it (spec "Receiving"). The ID is looked for among the
/// phone's messages after its place, oldest first, a step at a time;
/// found, a paired phone's bits of them are cleared, and once those marks
/// are on the flash its record's last confirmed moves to it, and a guest's
/// place on its link does, which clears no bit and changes no record
/// (spec "Public nodes"). An ID not among them is answered 0x13 and
/// changes nothing; a node's loop that does not answer in time, 0x0E
/// (`bark_fw_logic::link::confirmed`).
async fn write_confirm(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
    let id = value(w, bark_link::Confirm::decode)?.0;
    let reader = Reader::of(from);
    let search = reader.and_then(|r| r.search(Some(id)));
    let mut item = [0u8; MAX_PAYLOAD];
    let found = match search {
        Some(s) => crate::mailbox::find(s, &mut item).await.map(|f| f.number),
        None => None,
    };
    let moved = match (reader, search, found) {
        (Some(Reader::Record(_)), Some(s), Some(n)) => match crate::mailbox::clear(&s, n).await {
            Some(c) => ask_in_time(from, Request::Confirm(c))
                .await
                .map(|a| a == Answer::Taken),
            None => Some(false),
        },
        (Some(Reader::Guest { .. }), _, Some(n)) => {
            LINK.lock(|l| l.borrow_mut().phones[from.slot].place = n);
            Some(true)
        }
        _ => Some(false),
    };
    log::info!(
        "ble: confirm id={:08x} record={:?} item={:?}",
        id.0,
        from.record,
        found.filter(|_| moved == Some(true))
    );
    link::confirmed(moved).map_err(AttErrorCode::new)
}

async fn write_map_point(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
    let m = value(w, bark_link::MapPoint::decode)?;
    let request = match m {
        bark_link::MapPoint::Set(position) => bark_driver::Request::SetPosition(position),
        bark_link::MapPoint::Clear => bark_driver::Request::ClearMapPoint,
    };
    ask(from, Request::Core(request)).await;
    Ok(())
}

/// Recipient, written: the phone's recipient tag at the node, and its
/// person's name; a paired phone's record keeps both,
/// so that the node knows its person's messages while they are away and
/// the node's phones see who is paired (spec "Phone link", Pairing,
/// Public). A guest's name is not kept.
///
/// The answer, and whether to close the link: an app whose link version
/// and the node's do not serve each other is answered with the ATT error
/// 0x82 and its link ended (spec "Phone link", Versions); and one guest
/// at a time, so a phone's that is not paired is closed while another
/// guest's link is up, as the other links are the paired phones' to take.
fn write_recipient(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> (Result<(), AttErrorCode>, bool) {
    let r = value(w, bark_link::Recipient::decode);
    let r = match r {
        Ok(r) => r,
        Err(e) => return (Err(e), false),
    };
    if !r.compatible() {
        log::warn!(
            "ble: the app in slot {} speaks link version {} and serves nodes from version {}; \
this node speaks {} and serves apps from {}: they do not serve each other, closed",
            from.slot,
            r.version,
            r.oldest,
            bark_link::VERSION,
            bark_link::OLDEST
        );
        return (Err(AttErrorCode::new(bark_link::att::INCOMPATIBLE)), true);
    }
    let busy = LINK.lock(|l| {
        let mut l = l.borrow_mut();
        let others = (0..LINKS).filter(|&i| i != from.slot).map(|i| {
            let p = &l.phones[i];
            link::Other {
                live: p.live,
                paired: p.record.is_some(),
                tagged: p.tag.is_some(),
            }
        });
        let busy = link::second_guest(from.paired(), others);
        if !busy {
            l.phones[from.slot].tag = Some(r.tag);
        }
        busy
    });
    if busy {
        log::info!("ble: a second guest in slot {}, closed", from.slot);
        return (Ok(()), true);
    }
    if let Some(i) = from.record {
        let changed = crate::phones::read(|p| {
            p.get(i)
                .is_some_and(|rec| rec.tag != Some(r.tag) || rec.name != r.name)
        });
        if changed {
            crate::phones::with(|p| p.set_recipient(i, r.tag, r.name));
        }
    }
    log::info!(
        "ble: recipient {:02x} slot {} record {:?} name {} bytes",
        r.tag,
        from.slot,
        from.record,
        r.name.as_bytes().len()
    );
    (Ok(()), false)
}

/// Public, written by a paired phone: 0 makes the node private, its
/// paired phones' alone, and 1 public again, as it is by default, at once and
/// across reboots, the node's one setting for all its phones; made
/// private, its guests' links close; 2 unpairs the writing phone, for the
/// caller to [`unpair`]. Whether it unpairs (spec "Phone link", Public nodes).
fn write_public(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<bool, AttErrorCode> {
    let write = value(w, bark_link::PublicWrite::decode)?;
    if !from.paired() {
        // Only a paired phone's link writes it.
        return Err(AttErrorCode::INSUFFICIENT_AUTHENTICATION);
    }
    let set = match write {
        bark_link::PublicWrite::Unpair => return Ok(true),
        bark_link::PublicWrite::Set(set) => set,
    };
    if crate::phones::read(|p| p.public()) != set.0 {
        crate::phones::with(|p| p.set_private(!set.0));
        log::info!("ble: public {}", set.0);
    }
    Ok(false)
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
        mine,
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

/// Home, written by the phone of record `i`: its person's key, or none,
/// at once, with the phone's `sent`, before which the record takes no
/// fetch of the key; another person's home stays (spec "Phone link",
/// Home).
fn write_home(from: From, w: &WriteEvent<'_, '_, DefaultPacketPool>) -> Result<(), AttErrorCode> {
    use bark_link::home::SetHome;
    let set = value(w, SetHome::decode)?;
    let Some(i) = from.record else {
        return Err(AttErrorCode::INSUFFICIENT_AUTHENTICATION);
    };
    // No mailbox this boot, its external flash absent: the node is
    // nobody's home.
    if matches!(set, SetHome::Set { .. }) && crate::mailbox::with(|_| ()).is_none() {
        return Err(NOT_READY);
    }
    let (key, sent) = match set {
        SetHome::Set { key, sent } => (Some(key), sent),
        SetHome::Clear => (None, 0),
    };
    let now = crate::phones::with(|p| p.set_home(i, key, sent));
    if now != i {
        log::info!(
            "ble: record {} joins the home record {} left by its person's phone",
            i,
            now
        );
        LINK.lock(|l| l.borrow_mut().phones[from.slot].record = Some(now));
    }
    crate::node::WAKE.mailbox_changed();
    log::info!(
        "ble: home of record {} {}",
        now,
        if key.is_some() { "set" } else { "cleared" }
    );
    Ok(())
}

fn ms_now() -> u64 {
    embassy_time::Instant::now().as_millis()
}

/// Phones, written by a paired phone: the place to read from, a code
/// drawn on the screen, or a removal or a new owner with that code, taken
/// within 30 s and on one try (spec "Phone link", Phones).
fn write_phones(
    from: From,
    stack: &Stack,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
    use bark_link::phones::{Code, PhonesWrite};
    let write = value(w, PhonesWrite::decode)?;
    if from.record.is_none() {
        return Err(AttErrorCode::INSUFFICIENT_AUTHENTICATION);
    }
    match write {
        PhonesWrite::From(place) => {
            LINK.lock(|l| l.borrow_mut().phones[from.slot].phones_from = place);
            Ok(())
        }
        PhonesWrite::Code => {
            let code = loop {
                let mut r = [0u8; 4];
                trouble_host_random(&mut r);
                if let Some(c) = Code::draw(u32::from_le_bytes(r), ms_now()) {
                    break c;
                }
            };
            LINK.lock(|l| l.borrow_mut().confirm = Some(code));
            // In the log as a pairing's is (spec "Phone link", Pairing).
            log::info!("ble: phones, the code shown: {:06}", code.code);
            crate::display::confirm(Some(code.code));
            Ok(())
        }
        PhonesWrite::Remove {
            number,
            parts,
            code,
        } => {
            if crate::phones::read(|p| p.holding(number, parts)).is_none() {
                return Err(malformed(Malformed::Value));
            }
            take_code(code, "removal")?;
            let Some(removed) = crate::phones::with(|p| p.remove(number, parts)) else {
                return Err(malformed(Malformed::Value));
            };
            log::info!(
                "ble: record {} number {} removed: bond {}, home {}",
                removed.index,
                number,
                parts.bond,
                parts.home
            );
            if removed.bond.is_some() {
                hold_records(stack);
                let slots = LINK.lock(|l| {
                    let l = l.borrow();
                    l.slots_of(removed.index).fold(0u16, |m, s| m | 1 << s)
                });
                for s in (0..LINKS).filter(|&s| slots & (1 << s) != 0) {
                    notify_one(
                        s,
                        Notify {
                            close: true,
                            ..Notify::default()
                        },
                    );
                }
            }
            Ok(())
        }
        PhonesWrite::Owner { number, code } => {
            let home = bark_link::phones::Parts {
                bond: false,
                home: true,
            };
            if crate::phones::read(|p| p.holding(number, home)).is_none() {
                return Err(malformed(Malformed::Value));
            }
            take_code(code, "owner")?;
            if crate::phones::with(|p| p.make_owner(number)).is_none() {
                return Err(malformed(Malformed::Value));
            }
            log::info!("ble: record number {} the owner's", number);
            Ok(())
        }
    }
}

/// The code shown on the screen, taken by a write of `what` that gives
/// `code`, and cleared from the screen, taken or not: one try.
fn take_code(code: u32, what: &str) -> Result<(), AttErrorCode> {
    let taken =
        LINK.lock(|l| bark_link::phones::Code::take(&mut l.borrow_mut().confirm, code, ms_now()));
    crate::display::confirm(None);
    if !taken {
        log::info!("ble: {} refused: not the code shown, or too late", what);
        return Err(REFUSED);
    }
    Ok(())
}

/// Neighbours, written: the next read on the link in `slot` starts at
/// this slot of the table.
fn write_neighbours(
    slot: usize,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
    let from = value(w, neighbours::decode_from)?;
    LINK.lock(|l| l.borrow_mut().phones[slot].neighbours_from = from);
    Ok(())
}

/// Ask, written: the node asks the neighbour for its status, and the
/// answer, if one comes, is notified; or, written empty, it bursts, and
/// the relays in reach answer it (spec "The neighbour map", Ask).
async fn write_ask(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
    match value(w, bark_link::Ask::decode)? {
        bark_link::Ask::Neighbour(id) => {
            ask(from, Request::Core(bark_driver::Request::Ask(id))).await;
            Ok(())
        }
        bark_link::Ask::Scan => {
            let taken = ask_in_time(from, Request::Core(bark_driver::Request::Scan)).await;
            link::scanned(taken).map_err(AttErrorCode::new)
        }
    }
}

async fn write_clock(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
    let c = value(w, bark_link::Clock::decode)?;
    ask(from, Request::Clock(c)).await;
    Ok(())
}

/// A host error as its variant's name and, where it carries one, the
/// code a specification gives it. The derived `Debug` would bring in the
/// controller's status names and every nested error's `Debug`, kilobytes
/// of flash for lines that rarely print.
struct HostError<'a>(&'a trouble_host::Error);

/// [`HostError`], or the controller's error: an nRF errno, negated
/// (`nrf_mpsl::Error`).
struct StackError<'a>(&'a BleHostError<sdc::Error>);

impl core::fmt::Display for StackError<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            BleHostError::Controller(c) => write!(f, "controller {}", i32::from(*c)),
            BleHostError::BleHost(e) => HostError(e).fmt(f),
        }
    }
}

impl core::fmt::Display for HostError<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use trouble_host::Error as H;
        let name = match self.0 {
            // Bluetooth Core, Vol 1, Part F: controller error codes.
            H::Hci(s) => return write!(f, "hci 0x{:02x}", u8::from(*s)),
            // Bluetooth Core, Vol 3, Part F, 3.4.1.1: ATT error codes.
            H::Att(c) => return write!(f, "att 0x{:02x}", c.to_u8()),
            H::Security(r) => return write!(f, "security {r:?}"),
            H::HciDecode(_) => "HciDecode",
            H::InsufficientSpace => "InsufficientSpace",
            H::InvalidValue => "InvalidValue",
            H::UnexpectedDataLength { .. } => "UnexpectedDataLength",
            H::CannotConstructGattValue(_) => "CannotConstructGattValue",
            H::ConfigFilterAcceptListIsEmpty => "ConfigFilterAcceptListIsEmpty",
            H::UnexpectedGattResponse => "UnexpectedGattResponse",
            H::MalformedCharacteristicDeclaration { .. } => "MalformedCharacteristicDeclaration",
            H::InvalidCharacteristicDeclarationData => "InvalidCharacteristicDeclarationData",
            H::FailedToFinalize { .. } => "FailedToFinalize",
            H::CodecError(_) => "CodecError",
            H::ExtendedAdvertisingNotSupported => "ExtendedAdvertisingNotSupported",
            H::InvalidUuidLength(_) => "InvalidUuidLength",
            H::Advertisement(_) => "Advertisement",
            H::L2capConnectError(_) => "L2capConnectError",
            H::InvalidChannelId => "InvalidChannelId",
            H::NoChannelAvailable => "NoChannelAvailable",
            H::NotFound => "NotFound",
            H::InvalidState => "InvalidState",
            H::OutOfMemory => "OutOfMemory",
            H::NotSupported => "NotSupported",
            H::ChannelClosed => "ChannelClosed",
            H::Timeout => "Timeout",
            H::Busy => "Busy",
            H::NoPermits => "NoPermits",
            H::Disconnected => "Disconnected",
            H::ConnectionLimitReached => "ConnectionLimitReached",
            H::GattSubscriberLimitReached => "GattSubscriberLimitReached",
            H::AlreadyInUse => "AlreadyInUse",
            H::Other => "Other",
        };
        f.write_str(name)
    }
}
