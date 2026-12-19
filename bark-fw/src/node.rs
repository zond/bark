//! The protocol core on the board, a relay on USB and on battery what its
//! motion and its battery make it (`power.rs`, spec "Nodes"), driven by
//! `bark_driver::Driver` against the SX1262. Its node ID is the chip's
//! (`crate::node_id`).
//!
//! Its application is the phone link (`ble/`) and the update over the
//! mesh (`update/mesh.rs`). The node's place comes
//! from `BARK_LAT` and `BARK_LON` (degrees) at build time, or from a map
//! point the phone sets (spec "Node identity", "Position"). Built without
//! them, and with no place stored as a fixed node, the node has none: it
//! sends no heartbeat until its first accepted fix or a map point (roadmap
//! D83, D133). Its seed comes from the chip's random number generator
//! (`docs/core-interface.md`, "What the driver must simulate or implement").

use bark_proto::node::NodeFacts;
use core::mem::MaybeUninit;

use bark_driver::{App, Board, Driver, Host, Outgoing, Ready, Request, Updates};
use bark_fw_logic::given_back::{why_text, Given};
use bark_fw_logic::notices::kind_text;
use bark_link::Status;
use bark_node::app::{Parts, Placed};
pub use bark_node::battery::Battery as Cell;
use bark_node::battery::BatteryLevels;
use bark_node::install::{Install, Seen};
use bark_node::sender::Sender;
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{
    AppEvent, Config, Core, Event, Instant, MsgId, Node, Platform, Position, Stored, Why,
};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};

use crate::clock::Clock;
use crate::radio::Radio;
use bark_parts::battery::Battery;
use bark_parts::radio::{MAX_TX_DBM, MIN_TX_DBM};

/// How often the driver's counters are logged; the uptime line's period.
const REPORT_EVERY: Duration = Duration::from_secs(10);

/// After a radio failure, how long to wait before trying again, so that a
/// radio that stays broken logs once a second instead of filling the log.
const RETRY_PAUSE: Duration = Duration::from_secs(1);

/// What wakes the node's loop for its application ([`LinkApp::ready`]):
/// a signal for each part that tells it something, raised by that part
/// alone, so that the loop looks only at what the signal stands for.
pub struct Wake {
    power: Signal<CriticalSectionRawMutex, ()>,
    link: Signal<CriticalSectionRawMutex, ()>,
    gps: Signal<CriticalSectionRawMutex, ()>,
    mailbox: Signal<CriticalSectionRawMutex, ()>,
    button: Signal<CriticalSectionRawMutex, ()>,
}

impl Wake {
    const fn new() -> Wake {
        Wake {
            power: Signal::new(),
            link: Signal::new(),
            gps: Signal::new(),
            mailbox: Signal::new(),
            button: Signal::new(),
        }
    }

    /// USB power came or went (`power.rs`).
    pub fn power_changed(&self) {
        self.power.signal(());
    }

    /// A phone's request waits (`ble/`).
    pub fn link_asks(&self) {
        self.link.signal(());
    }

    /// A fix, or its loss, waits (`gps.rs`).
    pub fn gps_has_news(&self) {
        self.gps.signal(());
    }

    /// The mailbox's queued writes are done, the records were kept, or a
    /// phone's home, the records or the links changed: the loop confirms
    /// what was kept and publishes the change. A reply that falls due
    /// needs no wake of its own, as the driver offers before every wait;
    /// only one held until the records were kept does
    /// (`store::phones_kept`).
    pub fn mailbox_changed(&self) {
        self.mailbox.signal(());
    }

    /// The button asks to flip the role (`button.rs`).
    pub fn button_held(&self) {
        self.button.signal(());
    }
}

pub static WAKE: Wake = Wake::new();

/// The node's application: the phone link (`ble/`), which offers the
/// phone's messages and requests and reads what the core tells it; the
/// power from USB (`power.rs`); and what the core keeps, written to flash
/// after the step that asked (`store.rs`).
pub struct LinkApp<'a> {
    battery: Battery<'a>,
    clock: &'a Clock,
    /// The last battery reading, for the status.
    battery_mv: u16,
    /// The step was woken for the link's request.
    serving: bool,
    /// The step took a link's scan, which the core may refuse.
    scanning: bool,
    /// The power last told the driver.
    power: Option<bool>,
    kept: &'a mut Kept,
    /// The internal flash, memory-mapped, for the update's policy.
    flash: &'static crate::update::Flash,
}

/// What the node's loop keeps beside the core: what it held across the
/// reboot into a gathered image (`carry.rs`), and the application's step,
/// which offers its own kept message again
/// (`bark_node::app`).
pub struct Kept {
    pub carry: crate::carry::Carry,
    pub app: bark_node::app::App<usize>,
}

/// The board's parts of the application's step: the kept slots on the
/// external flash, the phones' messages, and the mailbox's ring, which
/// takes every node's messages (spec "Mailbox"; "Phone link", Receiving),
/// a paired phone's and a guest's alike.
struct OnBoard {
    now: Instant,
}

impl Parts for OnBoard {
    type Slot = usize;

    fn kept(&mut self, slot: usize, out: &mut [u8; bark_node::carry::SLOT_LEN]) -> bool {
        crate::carry::read(slot, out)
    }

    /// The phone's message, if it wrote one (`ble/`, Send).
    fn person(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        crate::ble::take_send(|dst_pos, dst_id, p, notify, tag| {
            payload[..p.len()].copy_from_slice(p);
            let id = bark_proto::MsgId::of(dst_pos, dst_id, p);
            log::info!(
                "ble: send id={:08x} len={} taken tag={} notify={}",
                id.wire().0,
                p.len(),
                tag,
                notify
            );
            Outgoing {
                dst_pos,
                dst_id,
                len: p.len(),
                notify,
                tag,
            }
        })
    }

    fn reply(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        if !crate::store::phones_kept() {
            return None;
        }
        let out = crate::mailbox::with(|m| m.next(payload)).flatten()?;
        if out.number == 0 {
            log::info!(
                "mailbox: reply id={:08x} len={} summary, taken",
                out.msg_id.wire().0,
                out.len
            );
        } else {
            log::info!(
                "mailbox: reply id={:08x} len={} item {} taken",
                out.msg_id.wire().0,
                out.len,
                out.number
            );
        }
        Some(Outgoing {
            dst_pos: out.address.position,
            dst_id: out.address.node,
            len: out.len,
            notify: false,
            tag: Sender::Mailbox.tag(),
        })
    }

    fn kept_offered(&mut self, msg_id: MsgId) {
        log::info!("carry: id={:08x} offered again", msg_id.wire().0);
    }

    fn kept_given_back(&mut self, msg_id: MsgId, why: Why, again: bool) {
        log::info!(
            "carry: id={:08x} given back why={} again={}",
            msg_id.wire().0,
            why_text(why),
            again
        );
    }

    fn reply_given_back(&mut self, msg_id: MsgId, why: Why, again: bool) {
        log::info!(
            "mailbox: reply id={:08x} given back why={} again={}",
            msg_id.wire().0,
            why_text(why),
            again
        );
        if again {
            crate::mailbox::with(|m| m.given_back(msg_id));
        }
    }

    fn person_given_back(&mut self, tag: u8, msg_id: MsgId, retry_at: Instant, why: Why) {
        log::warn!(
            "given back id={:08x} tag={} why={} retry_in_ms={}",
            msg_id.wire().0,
            tag,
            why_text(why),
            retry_at.since(self.now).as_micros() / 1000
        );
        match bark_link::Why::of(why) {
            Some(why) => crate::ble::given_back(
                tag,
                Given {
                    msg_id: msg_id.wire(),
                    retry_at,
                    why,
                },
            ),
            // What became of a message that left: told with the notices
            // (spec "Phone link", Notices).
            None => crate::ble::notice(
                tag,
                bark_link::Notice {
                    msg_id: msg_id.wire(),
                    kind: bark_link::Kind::NoWay,
                },
            ),
        }
    }

    fn arrive(&mut self, msg_id: MsgId, payload: &[u8]) -> Placed {
        use bark_app_layer::mailbox::Arrival;
        let placed = match crate::mailbox::arrive(msg_id.wire(), payload) {
            // Asked only while the mailbox takes messages (`takes`).
            None | Some(Arrival::Busy) => return Placed::Busy,
            Some(Arrival::Kept(n)) => Placed::Kept(n),
            _ => Placed::Taken,
        };
        log::info!(
            "ring: id={:08x} tag={:02x?} kept",
            msg_id.wire().0,
            bark_app_layer::seal::recipient_of(payload)
        );
        placed
    }

    fn idle(&mut self) -> bool {
        crate::mailbox::idle()
    }

    fn holds(&mut self, item: u32) -> bool {
        crate::mailbox::holds(item)
    }

    fn takes(&mut self) -> bool {
        crate::mailbox::takes()
    }

    fn not_written(&mut self, msg_id: MsgId) {
        log::error!(
            "ring: id={:08x} not written; the node takes no messages until it boots again",
            msg_id.wire().0
        );
        crate::mailbox::stop();
    }
}

impl Host for LinkApp<'_> {
    /// At each signal, resolves if the driver, or the node's loop, gets
    /// something for it, and otherwise takes it and waits on: the driver
    /// offers a message that waits, the mailbox's reply among them, by
    /// itself.
    async fn ready(&mut self, offer: bool) -> Ready {
        use embassy_futures::select::{select6, Either6};
        loop {
            // The core is told as soon as the mailbox takes none.
            if self.takes_none() {
                return Ready::Driver;
            }
            let w = &WAKE;
            let fix = w.gps.wait();
            let new = match select6(
                w.power.wait(),
                w.link.wait(),
                fix,
                w.mailbox.wait(),
                crate::update::mesh::ready(),
                w.button.wait(),
            )
            .await
            {
                Either6::First(()) => {
                    (Some(crate::power::reported()) != self.power).then_some(Ready::Driver)
                }
                Either6::Second(()) => {
                    let new = self.serve_own(offer);
                    self.serving = new.is_some();
                    new
                }
                Either6::Third(()) => crate::gps::waiting().then_some(Ready::Driver),
                Either6::Fourth(()) => {
                    publish_ring(crate::ble::status());
                    // A reply held until the records were kept goes now.
                    let reply = offer
                        && crate::store::phones_kept()
                        && crate::mailbox::with(|m| m.reply_due()).unwrap_or(false);
                    (self.placed().is_some() || reply).then_some(Ready::Driver)
                }
                Either6::Fifth(()) => Some(Ready::Driver),
                // A press an earlier step took leaves its signal behind.
                Either6::Sixth(()) => crate::button::force_waiting().then_some(Ready::Driver),
            };
            if let Some(ready) = new {
                return ready;
            }
        }
    }
}

impl Board for LinkApp<'_> {
    fn power(&mut self) -> Option<bool> {
        self.power = Some(crate::power::reported());
        self.power
    }

    async fn battery(&mut self) -> Option<u16> {
        let mv = self.battery.read().await;
        self.battery_mv = mv;
        Some(mv)
    }

    fn report(&mut self) -> Option<bark_driver::Report> {
        use bark_driver::Report;
        if crate::button::take_force() {
            return Some(Report::ForceRole);
        }
        if crate::gps::take_lost() {
            return Some(Report::NoFix);
        }
        if let Some(fix) = crate::gps::take_fix() {
            return Some(Report::Fix(fix));
        }
        crate::gps::take_signal().map(Report::Signal)
    }

    fn store(&mut self, stored: &Stored) {
        // In `Debug`, the form the bench's scenarios read: too large for
        // a release, as the `status of` and `stored` lines.
        #[cfg(feature = "bench")]
        log::info!("store {:?}", stored);
        crate::store::keep(*stored);
    }

    fn gps(&mut self, gps: bark_driver::Gps) {
        crate::gps::want(gps);
    }

    fn fix_time(&mut self, time: bark_driver::utc::FixTime) {
        crate::utc::gps(time);
    }
}

impl App for LinkApp<'_> {
    fn request(&mut self) -> Option<Request> {
        use crate::ble::Request as Link;
        if self.takes_none() {
            self.kept.app.none_told();
            log::warn!("core: told the application takes no messages this boot");
            return Some(Request::TakesMessages(false));
        }
        // What is placed for good, confirmed to the core.
        if let Some(id) = self.placed() {
            // Written: its recipient tag's guests' bit goes up, whoever's
            // the tag is (spec "Phone link", The guests' bits).
            let tag = self.kept.app.placed_item();
            if let Some(tag) = tag.and_then(|n| crate::mailbox::with(|m| m.tag_of(n)).flatten()) {
                crate::ble::raise(bark_link::GuestBits::bit(tag));
            }
            self.kept.app.confirmed();
            return Some(Request::Confirm(id));
        }
        // The rest is the application's own (`serve_own`).
        let scanning = &mut self.scanning;
        crate::ble::take_request(|_, r| match *r {
            Link::Core(request) => {
                match request {
                    Request::SetPosition(position) => log::info!("ble: map point {}", position),
                    Request::ClearMapPoint => log::info!("ble: map point cleared"),
                    Request::Ask(id) => log::info!("ble: ask {:02x?}", id.0),
                    Request::Scan => {
                        log::info!("ble: scan");
                        *scanning = true;
                    }
                    // The node's own, above: no link asks them.
                    Request::Confirm(_) | Request::TakesMessages(_) => {}
                }
                Some((request, true))
            }
            Link::Send { .. } | Link::Confirm(_) | Link::Clock(_) | Link::Neighbours(_) => None,
        })
    }

    fn take(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        let now = bark_driver::Clock::now(&self.clock);
        self.kept.app.take(&mut OnBoard { now }, payload)
    }

    fn message(&mut self, event: &AppEvent) {
        let now = bark_driver::Clock::now(&self.clock);
        match event {
            AppEvent::Message { msg_id } => log::info!("message id={:08x}", msg_id.wire().0),
            AppEvent::GivenBack {
                msg_id,
                retry_at,
                why,
                tag,
            } => self
                .kept
                .app
                .given_back(&mut OnBoard { now }, *msg_id, *retry_at, *why, *tag),
            AppEvent::Boot { relays, ends } => {
                let left = ends.map(|t| t.since(now).as_micros() / 1_000_000);
                log::info!("boot relays={} first_rotation_left_s={:?}", relays, left);
                crate::ble::booting(*ends);
            }
            AppEvent::Heard => crate::update::heard(),
            AppEvent::Notice { msg_id, kind, tag } => {
                let kind = bark_link::Kind::from(*kind);
                log::info!(
                    "notice id={:08x} kind={} tag={}",
                    msg_id.wire().0,
                    kind_text(kind),
                    tag
                );
                crate::ble::notice(
                    *tag,
                    bark_link::Notice {
                        msg_id: msg_id.wire(),
                        kind,
                    },
                );
            }
            AppEvent::ScanRefused(why) => {
                log::info!(
                    "scan refused: {}",
                    match why {
                        bark_proto::NoScan::NoPosition => "no position",
                        bark_proto::NoScan::Airtime => "airtime",
                        bark_proto::NoScan::Leaving => "leaving",
                    }
                );
                // The bench's scan is no link's request.
                if self.scanning {
                    use bark_fw_logic::link::Answer;
                    crate::ble::refuse_taken(match why {
                        bark_proto::NoScan::Airtime => Answer::NoAirtime,
                        bark_proto::NoScan::NoPosition | bark_proto::NoScan::Leaving => Answer::Not,
                    });
                }
            }
            AppEvent::Status { from, status } => {
                #[cfg(feature = "bench")]
                log::info!("status of {:02x?}: {:?}", from.0, status);
                crate::ble::told_status(bark_link::Answer {
                    from: *from,
                    addressed: status.address.is_some(),
                    status: *status,
                });
            }
        }
    }
}

impl Updates for LinkApp<'_> {
    fn told(&mut self) -> Option<bark_proto::UpdateStore> {
        crate::update::mesh::request()
    }

    fn takes(&mut self, image: &bark_proto::update::Image) -> bool {
        crate::update::mesh::takes(self.flash, image)
    }

    fn seek(&mut self, image: &bark_proto::update::Image) {
        crate::update::mesh::seek(image);
    }

    fn gather(&mut self, image: &bark_proto::update::Image) {
        crate::update::mesh::gather(image);
    }

    fn store_piece(&mut self, piece: &bark_proto::update::Piece) {
        crate::update::mesh::store_piece(piece);
    }

    async fn serve(&mut self, frame: &mut bark_proto::Frame) -> bool {
        crate::update::mesh::serve(frame).await
    }
}

impl LinkApp<'_> {
    /// Serve the phone's request waiting if the driver gets nothing of it,
    /// and answer it at once: the clock; a paired phone's confirmation,
    /// its bits cleared, which moves its record's last confirmed, so that
    /// the record keeps it and its count is published before the phone's
    /// write is answered; and a message while the core takes none.
    /// Whether a request waits, for the driver or, a read of what the core
    /// holds, for the node's loop after the step (`ble::serve_read`).
    fn serve_own(&mut self, offer: bool) -> Option<Ready> {
        use crate::ble::Request as Link;
        let mut confirmed = None;
        let own = crate::ble::take_request(|from, r| match *r {
            Link::Send { .. } if !offer => {
                log::info!("ble: send refused, the node takes none now");
                Some((false, false))
            }
            // A phone's inbox is the ring's: the core holds nothing for it.
            Link::Confirm(c) => {
                let moved = crate::mailbox::with(|m| m.confirm_read(c)).unwrap_or(false);
                confirmed = from.record.filter(|_| moved);
                Some((true, moved))
            }
            Link::Clock(c) => {
                if crate::utc::phone(c.utc_s.into(), c.offset_min) {
                    crate::store::keep_offset(c.offset_min);
                }
                Some((false, true))
            }
            _ => None,
        });
        let Some(ring) = own else {
            return crate::ble::waiting(|_, r| match r {
                Link::Neighbours(_) => Ready::Own,
                _ => Ready::Driver,
            });
        };
        if let Some(i) = confirmed {
            crate::phones::progress(i);
        }
        // What the phone reads after its answer shows its write.
        if ring {
            publish_ring(crate::ble::status());
        }
        crate::ble::answer(false);
        self.placed().map(|_| Ready::Driver)
    }

    /// Whether the core is still to be told that the application takes
    /// no messages.
    fn takes_none(&mut self) -> bool {
        let now = bark_driver::Clock::now(&self.clock);
        self.kept.app.takes_none(&mut OnBoard { now })
    }

    /// The message placed, once the ring has it written, to confirm to
    /// the core.
    fn placed(&mut self) -> Option<MsgId> {
        let now = bark_driver::Clock::now(&self.clock);
        self.kept.app.placed(&mut OnBoard { now })
    }

    /// Place the core's inbox's oldest message as it arrives.
    fn place(&mut self, oldest: Option<(MsgId, &[u8])>) {
        let now = bark_driver::Clock::now(&self.clock);
        self.kept.app.place(&mut OnBoard { now }, oldest);
    }
}

/// What the phone reads of `core` now, `installing` the version it is
/// about to install (spec "Phone link", Status).
fn status(core: &Node, now: Instant, battery_mv: u16, installing: Option<u32>) -> Status {
    let external_power = crate::power::reported();
    let told = core.status(now);
    Status {
        ready: core.accepts_send(now),
        external_power,
        sleepy: core.sleepy(),
        carried: core.carried(),
        map_point: core.on_map_point(),
        booting: core.booting(),
        anchorless: core.in_anchorless_mode(),
        relays: core.relays_known(now),
        // The phone link's, as its phone reads it (`ble/`).
        boot_left_s: 0,
        address: core.address(),
        battery_mv: if external_power { 0 } else { battery_mv },
        inbox: core.inbox_len().min(u8::MAX as usize) as u8,
        heard: core.neighbour_counts(now).heard,
        // Its low 16 bits, which wrap after 65 535 releases.
        installing: installing.map_or(0, |v| v as u16),
        // Each link's own, as its phone reads it (`ble/`).
        phones: 0,
        gps_cn0: told.gps_cn0,
        gps_age: told.gps_age,
    }
}

/// The page of the neighbour table of `core` from slot `from`, as the
/// phone reads it, into `b`: the neighbours not expired from that slot
/// on, live or not, as many as fit, and the slot to ask for next, 0 at
/// the table's end (spec "Phone link", Neighbours); its length.
fn neighbours_page(
    core: &Node,
    now: Instant,
    from: u8,
    b: &mut [u8; bark_link::neighbours::MAX_LEN],
) -> usize {
    use bark_link::neighbours::{ddbm, encode, Header, Neighbour, PER_PAGE};
    let table = core.neighbour_table();
    let anchor = core.anchor().map(|a| a.id);
    // Unread while the node knows no position to rebuild them near (spec
    // "Positions on the wire").
    let knows = core.knows_position();
    let mut page = [Neighbour::default(); PER_PAGE];
    let mut len = 0;
    let mut next = 0;
    for (slot, n) in table
        .unexpired(now)
        .filter(|&(s, _)| s >= usize::from(from))
    {
        if len == page.len() {
            next = slot as u8;
            break;
        }
        let age_s = now.since(n.last_heard).as_micros() / 1_000_000;
        let position = match knows {
            true => n.position,
            false => Position::default(),
        };
        page[len] = Neighbour {
            id: n.id,
            position,
            rssi_ddbm: ddbm(n.rssi),
            age_s: age_s.min(u64::from(u16::MAX)) as u16,
            sleepy: n.sleepy(),
            map_point: n.map_point,
            demoted: table.is_demoted(n, now),
            banned: table.is_banned(n, now),
            anchor: Some(n.id) == anchor,
            carried: n.carried,
            anchorless: n.anchorless(),
            proven: n.taken_at > Instant::ZERO,
            formats: n.formats.0,
        };
        len += 1;
    }
    let header = Header {
        floor_dbm: core
            .busy()
            .noise_floor_dbm(core.home())
            .clamp(i8::MIN.into(), i8::MAX.into()) as i8,
        next,
        own: match core.placed() {
            true => core.config().node.position,
            false => Position::default(),
        },
        formats: bark_proto::wire::Formats::OURS.0,
    };
    encode(&header, &page[..len], b)
}

/// Publish `status` with the count of each record's person's unread
/// items in the ring, at most 255 (spec "Phone link", Receiving, Status).
fn publish_ring(status: Status) {
    use bark_link::phones::RECORDS;
    // A record counted again takes a step of its own; until all are,
    // the counts last published stand, and the loop comes round again.
    let counts = match crate::mailbox::with(|m| m.counts()) {
        None => Some([0; RECORDS]),
        Some(Some(c)) => Some(core::array::from_fn(|i| c[i].min(u32::from(u8::MAX)) as u8)),
        Some(None) => {
            WAKE.mailbox_changed();
            None
        }
    };
    crate::ble::publish(Status { inbox: 0, ..status }, counts);
}

/// What the e-paper shows of `core` now (`display.rs`, `bark-screen`):
/// the status the node tells a neighbour that asks
/// (spec "Neighbour status"), so that the two agree; but a relay that
/// leaves to turn sleepy shows as sleepy, the role it is turning to; and
/// what a hold of the button gives, as the core takes it
/// (node.md "Screen and buttons").
fn screen(core: &Node, cell: &Cell, now: Instant) -> bark_screen::State {
    use bark_proto::status::Battery as Told;
    use bark_proto::Forced;
    use bark_screen::{Battery, Hold};
    let s = core.status(now);
    let battery = match s.battery {
        Told::Usb => Battery::Usb,
        Told::NotRead => Battery::NotRead,
        Told::Low => Battery::Low,
        Told::Percent(p) => Battery::Percent(p),
    };
    bark_screen::State {
        starting: core.booting(),
        placed: core.placed(),
        sleepy: s.sleepy || core.leaving(),
        anchored: s.anchored,
        carried: s.carried,
        battery,
        battery_left: cell
            .left(core, now)
            .map(|d| bark_screen::Left::from_minutes((d.as_micros() / 60_000_000) as u32)),
        heard: s.neighbours.heard,
        strong: s.neighbours.strong,
        both_ways: s.neighbours.both_ways,
        // The phone link's, which the screen fills in (`display::phone`).
        phone: bark_screen::Phone::Unpaired,
        // Not the pieces of the next block, which would redraw the
        // screen each gap for a figure nobody acts on.
        getting: (s.gathering.version != 0).then_some(bark_screen::Getting {
            version: s.gathering.version,
            complete: s.gathering.complete,
            blocks: s.gathering.blocks,
        }),
        hold: core.hold().map(|role| match role {
            Forced::Sleepy => Hold::Sleepy,
            Forced::Relay => Hold::Relay,
        }),
    }
}

/// The position set at build time, or none, converted by `build.rs`.
const BUILT: Option<Position> = include!(concat!(env!("OUT_DIR"), "/place.rs"));

/// Built with `BARK_PERSON_BOOT=1`: a bench-only image that takes every
/// boot for a person's, by power-on or the reset button. The bench starts
/// its boards by soft resets alone, which are the node's own
/// ([`bark_fw_logic::reset::Cause::own`]), and has no hand on the button or
/// the power. Any other value fails the build.
const PERSON_BOOT: bool = match option_env!("BARK_PERSON_BOOT") {
    None => false,
    Some(v) => {
        assert!(
            matches!(v.as_bytes(), b"1"),
            "BARK_PERSON_BOOT is 1 or unset"
        );
        assert!(
            bark_parts::update::BENCH_ONLY,
            "BARK_PERSON_BOOT needs BARK_BENCH_ONLY=1"
        );
        true
    }
};

/// What the core stored before its last reboot, as this build takes it
/// ([`bark_fw_logic::store::as_built`]).
pub fn as_built(stored: Option<Stored>) -> Option<Stored> {
    #[cfg(feature = "bench")]
    log::info!("stored {:?}", stored);
    bark_fw_logic::store::as_built(stored, BUILT, crate::power::ON_BATTERY)
}

/// The protocol configuration for this board, with what it stored before
/// its last reboot, [`as_built`], and the causes of the reset that began
/// this boot.
pub fn config(stored: Option<Stored>, reset: bark_fw_logic::reset::Cause) -> Config {
    let built = BUILT;
    if built.is_none() {
        log::warn!("no built-in place: none until a fix");
    }
    let position = built.unwrap_or_default();
    let own_reboot = reset.own() && !PERSON_BOOT;
    match (own_reboot, PERSON_BOOT) {
        (true, _) => log::info!("booted by a reboot of its own"),
        (false, false) => log::info!("booted by power-on or the reset button"),
        (false, true) => log::warn!("bench build: boot taken for a person's (BARK_PERSON_BOOT)"),
    }
    Config {
        node: NodeFacts {
            position,
            placed: built.is_some(),
            node_id: crate::node_id(),
            tx_power_dbm: MAX_TX_DBM,
            stored,
            own_reboot,
            reads_battery: levels().is_some(),
            version: crate::update::BARK_IMAGE_VERSION,
        },
        ..Config::default()
    }
}

/// The battery's levels (`bark_node::battery`). On the bench's USB, built
/// to report battery (`power.rs`), the readings are the charger's, so no
/// levels apply to them; the node boots sleepy by its record (`as_built`)
/// and stays so. A discharge bench build's levels no reading reaches, so
/// that it relays until the cell is flat (roadmap D190).
fn levels() -> Option<BatteryLevels> {
    match (crate::power::ON_BATTERY, crate::build::DISCHARGE_BENCH) {
        (_, true) => Some(BatteryLevels {
            low_mv: 0,
            high_mv: 0,
        }),
        (true, false) => None,
        (false, false) => Some(BatteryLevels::DESIGN),
    }
}

/// The node's battery at boot, with what the flash kept of it and the
/// role the core's stored state, [`as_built`], boots in.
pub fn cell(kept: Option<bark_node::battery::Kept>, role: Option<bark_proto::store::Role>) -> Cell {
    Cell::at_boot(kept.unwrap_or_default(), levels(), role)
}

/// All zero bytes are a node, though not a set-up one. rustc checks that
/// the value of a constant is valid for its type, so this fails to build
/// once a field of the core cannot be zero (a `NonZero`, a reference, an
/// enum without a zero discriminant), and [`core`] must change with it.
/// It is never used, so it is never copied, the lint's concern.
#[allow(clippy::large_const_arrays)]
const _: Node = unsafe { MaybeUninit::zeroed().assume_init() };

/// The node, in static memory and set up in place: `Node::new` builds the
/// relay on the stack, which cannot hold it (`docs/core-interface.md`,
/// "Memory"). The static is all zeros, so it lives in `.bss`, which the
/// startup code zeroes, instead of being stored in flash and copied to RAM at
/// boot. Once only.
pub fn core(config: Config, seed: u64) -> &'static mut Node {
    static CORE: static_cell::ConstStaticCell<MaybeUninit<Node>> =
        static_cell::ConstStaticCell::new(MaybeUninit::zeroed());
    // SAFETY: the slot holds zero bytes, a valid `Node` (the constant
    // above), and `reset` sets every field the node reads to what
    // `Node::new` would (bark-driver's test
    // `a_relay_reset_in_zeroed_memory_is_a_new_one`).
    let relay = unsafe { CORE.take().assume_init_mut() };
    relay.reset(config, seed);
    relay
}

/// The driver on the board.
type NodeDriver<'a> = Driver<Static, NodeRadio<'a>, &'a Clock, NodeApp<'a>>;

/// The radio the driver runs: in a bench build each transmission is
/// logged (`bench.rs`).
type NodeRadio<'a> = crate::build::Radio<Radio<'a>>;

/// The application the driver runs: the phone link's, in a bench build
/// under the bench's commands (`bench.rs`).
type NodeApp<'a> = crate::build::App<LinkApp<'a>>;

// The loop's feeds of the watchdog come at most a step's longest wait and
// the reboot after it apart, which holds it with as long again to spare
// (README, "Hangs and faults"). The reboot's wait for the clock chip lies
// within the links' ending (`watchdog::reboot_us`).
const _: () = assert!(bark_fw_logic::watchdog::fed_in_time(
    bark_fw_logic::watchdog::crv(bark_image::TRIAL_SECONDS),
    bark_fw_logic::watchdog::loop_gap_us(
        bark_driver::MAX_WAIT.as_micros(),
        crate::ble::SUPERVISION_MAX.as_micros()
    )
));
const _: () =
    assert!(bark_fw_logic::clock_chip::ATTEMPT_US <= crate::ble::SUPERVISION_MAX.as_micros());

/// Run the core forever: after each step of the driver, the node's loop
/// feeds the watchdog, places the core's inbox's head in the ring,
/// publishes what the phones and the screen show, serves the phone's
/// read, reboots into an image gathered over the mesh, keeps its flash
/// tidy and logs its counters every [`REPORT_EVERY`].
pub async fn run<'a>(
    node: Static,
    radio: Radio<'a>,
    battery: Battery<'a>,
    kept: &'a mut Kept,
    config: &Config,
    clock: &'a Clock,
    flash: &'static crate::update::Flash,
) -> ! {
    let dbm = config.node.tx_power_dbm.clamp(MIN_TX_DBM, MAX_TX_DBM);
    let app = LinkApp {
        battery,
        clock,
        battery_mv: 0,
        serving: false,
        scanning: false,
        power: None,
        kept,
        flash,
    };
    let (app, radio) = crate::build::wrap(app, radio);
    let mut driver = Driver::new(node, radio, clock, app, dbm);
    log_start(config, dbm);
    let mut install = Install::new();
    let mut report = Report::new();
    loop {
        if driver.step().await.is_err() {
            Timer::after(RETRY_PAUSE).await;
        }
        // A step ends at least every `bark_driver::MAX_WAIT`, so the
        // watchdog resets a node whose loop has stopped.
        crate::update::fed();
        let now = bark_driver::Clock::now(&clock);
        place_inbox_head(&mut driver);
        if let Some(version) = publish(&mut driver, &mut install, now) {
            let kept = &mut *driver.app_mut().kept;
            let own = kept.app.reboot();
            let carry = core::mem::replace(&mut kept.carry, crate::carry::Carry::new());
            reboot_into(driver.core().core, carry, own, version).await;
        }
        let kept = &mut *driver.app_mut().kept;
        kept.carry.tidy(&kept.app).await;
        report.log_if_due(&driver, now);
        if let Some(more) = crate::build::after_step(&mut driver) {
            more.await;
        }
    }
}

/// The node's first lines, and a bench build's.
fn log_start(config: &Config, dbm: i8) {
    log::info!(
        "node id={:02x?} at {} power_dbm={} usb={}",
        config.node.node_id.0,
        config.node.position,
        dbm,
        crate::power::reported()
    );
    if crate::build::DISCHARGE_BENCH {
        log::warn!(
            "bench build: DISCHARGE BENCH (BARK_DISCHARGE_BENCH): relays at any battery level, GPS tracking, a discharge sample every {} s",
            bark_image::discharge::BENCH_EVERY_S
        );
    }
    if let Some(id) = bark_driver::BENCH_DEAF_TO {
        log::warn!("bench build: deaf to {:02x?} (BARK_IGNORE)", id.0);
    }
}

/// Every message is placed in the ring one at a time, each confirmed to
/// the core once it is (`request`); the phones read their own from the
/// ring. Closing for a reboot it places no more: what the inbox holds is
/// kept across the reboot, and placed after it (`bark_node::install`).
fn place_inbox_head(driver: &mut NodeDriver<'_>) {
    if driver.core().core.reboot() == bark_proto::Reboot::Closing {
        return;
    }
    let head = driver.core().core.inbox().map(|(id, p)| {
        let mut payload = [0; MAX_PAYLOAD];
        payload[..p.len()].copy_from_slice(p);
        (id, p.len() as u8, payload)
    });
    let oldest = head.as_ref().map(|(id, n, p)| (*id, &p[..usize::from(*n)]));
    driver.app_mut().place(oldest);
}

/// After a step: the status and the power published, the phone's read
/// served, the screen's state published, the phone's request answered,
/// and the install's step asked of the core; the version to reboot into,
/// once the core has closed.
///
/// An image gathered over the mesh and staged: the node is about to
/// reboot into it, waits once for its phones, then closes, and reboots
/// once the core has closed and the mailbox's write is done
/// (`bark_node::install`). The status that tells the phones goes first,
/// so that its notification is under way when the links are looked at,
/// and the reboot waits for it. The step that first tells it cannot
/// reboot: the core's `closed()` holds only once it has taken the close
/// that step asks for, which reaches it through the requests.
fn publish(
    driver: &mut NodeDriver<'_>,
    install: &mut Install<embassy_time::Instant>,
    now: Instant,
) -> Option<u32> {
    let core = &driver.core().core;
    // A phone's reboot goes as one into an image gathered over the mesh;
    // one into the image running installs nothing and needs no power for
    // a swap.
    let asked = crate::update::reboot_asked();
    let staged = asked.map(|a| a.version).or(crate::update::mesh::staged());
    let swaps = asked.is_none_or(|a| a.swaps);
    let cell = &driver.core().cell;
    let battery_mv = driver.app().battery_mv;
    let swap_allowed = publish_status(core, cell, now, battery_mv, staged.filter(|_| swaps));
    serve_reads(core, now);
    crate::display::publish(screen(core, cell, now));
    // A request the step was woken for and did not take is answered no: a
    // message the core does not take now.
    driver.app_mut().scanning = false;
    crate::ble::answer(core::mem::take(&mut driver.app_mut().serving));
    let placing = driver.app().kept.app.placing();
    let core = &driver.core().core;
    let seen = seen(core, placing, swap_allowed || !swaps);
    if bark_node::install::drops_ask(seen) {
        crate::update::reboot_dropped();
    }
    let plan = install.plan(staged, seen, embassy_time::Instant::now(), |now, t| {
        (now - t).as_millis()
    });
    // Asked until the core takes it, `Off` too with nothing staged, so
    // that a close whose reboot was dropped opens again.
    let state = core.reboot();
    if let Some(want) = install.ask(plan.step, state) {
        if crate::update::mesh::ask_reboot(want) {
            install.asked(want, state);
        }
    }
    staged.filter(|_| plan.reboot)
}

/// What the phones read of the node, `staged` the version gathered over
/// the mesh and staged, and the power the update checks: whether it
/// allows a swap.
fn publish_status(
    core: &Node,
    cell: &Cell,
    now: Instant,
    battery_mv: u16,
    staged: Option<u32>,
) -> bool {
    let power = crate::update::Power {
        external: crate::power::reported(),
        battery_mv: cell.millivolts(battery_mv),
    };
    crate::update::note_power(power);
    let swap_allowed = crate::update::swap_allowed(power);
    let installing = bark_node::install::installing(staged, swap_allowed);
    publish_ring(status(core, now, battery_mv, installing));
    swap_allowed
}

/// The value a phone reads now, if it asks for one of the core's
/// (`ble::serve_read`).
fn serve_reads(core: &Node, now: Instant) {
    crate::ble::serve_read(|r, b| match *r {
        crate::ble::Request::Neighbours(from) => neighbours_page(core, now, from, b),
        _ => 0,
    });
}

/// Once the core has closed the node keeps what the core still holds and
/// its tables, ends the phones' links, and reboots into `version`. Its
/// own message kept at the reboot before, in the slot `own` if the core
/// has not taken it since, is kept again; `carry` is left holding nothing
/// else.
async fn reboot_into(
    core: &Node,
    mut carry: crate::carry::Carry,
    own: Option<usize>,
    version: u32,
) -> ! {
    log::info!(
        "update: rebooting into version {}: the core has closed",
        version
    );
    // One moment for all that is kept, which the tables' header times
    // from.
    let taken = embassy_time::Instant::now();
    let now = crate::clock::core(taken);
    let mut slot = [0; bark_node::carry::SLOT_LEN];
    let own = own
        .filter(|&s| crate::carry::read(s, &mut slot))
        .map(|_| slot);
    carry.hold(own, core.held(now), "across the reboot").await;
    crate::ble::close_all().await;
    // Last, so that the time it took is known after the reset.
    crate::tables::keep(core, taken).await;
    crate::update::reboot_marked(taken).await
}

/// The periodic report: the driver's counters every [`REPORT_EVERY`], the
/// first time after the boot's facts.
struct Report {
    at: embassy_time::Instant,
    first: bool,
}

impl Report {
    fn new() -> Report {
        Report {
            at: embassy_time::Instant::now() + REPORT_EVERY,
            first: true,
        }
    }

    fn log_if_due(&mut self, driver: &NodeDriver<'_>, now: Instant) {
        if embassy_time::Instant::now() < self.at {
            return;
        }
        self.at += REPORT_EVERY;
        if core::mem::take(&mut self.first) {
            let mut facts = crate::boot::facts();
            facts.display = bark_parts::display::OUTCOME.lock(core::cell::Cell::get);
            // A map point keeps the GPS at rest by rule (spec "Position").
            let map_point = driver.core().core.on_map_point();
            log::info!("boot: {} map_point={}", facts, map_point);
        }
        let s = driver.stats();
        let r = driver.radio().stats();
        let t = driver.radio().cold();
        let restart = driver.radio().restart();
        let (fixes, fixes_no_cn0) = crate::gps::fixes();
        log::info!(
            "driver events={} frames={} failed={} failed_header={} failed_crc={} failed_timeout={} held={} radio_errors={} recoveries={} sniffs={} longest_handle_us={} longest_away_us={} empty_readies={} own_readies={} stuck_wakeups={} \
resets={} configured={} cold_starts={} tcxo_us={} tcxo_errors={} restarts={} restart_us={} restart_errors={} lost_move={} lost_check={} lost_tx={} lost_sniff={} stack_used={} unserved={} fixes={} fixes_no_cn0={} pieces_taken={} update={}{}{}",
            s.events,
            s.frames,
            s.failed,
            s.failed_header,
            s.failed_crc,
            s.failed_timeout,
            s.held,
            s.radio_errors,
            s.recoveries,
            s.sniffs,
            s.longest_handle.as_micros(),
            s.longest_away.as_micros(),
            s.empty_readies,
            s.own_readies,
            s.stuck_wakeups,
            r.resets,
            r.configured,
            r.cold_starts,
            t.delay.as_micros(),
            t.errors,
            r.restarts,
            driver.radio().restart_delay().as_micros(),
            restart.errors,
            r.lost_moving,
            r.lost_checking,
            r.lost_sending,
            r.lost_sniff_end,
            crate::stack::used(),
            s.unserved,
            fixes,
            fixes_no_cn0,
            crate::update::mesh::taken(),
            crate::update::mesh::phase(),
            Time(crate::utc::time()),
            Drain(driver.core().core, &driver.core().cell, now)
        );
    }
}

/// What the node is doing as a step ends, for the install
/// (`bark_node::install`).
fn seen(core: &Node, placing: bool, power_allows: bool) -> Seen {
    Seen {
        links: crate::ble::doing(),
        writing: placing || !crate::mailbox::idle(),
        power_allows,
        closed: core.closed(),
        asked: crate::update::reboot_asked().is_some(),
    }
}

/// The time for the 10 s line, once known.
struct Time(crate::utc::Time);

impl core::fmt::Display for Time {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match (self.0.utc_s, self.0.source) {
            (Some(s), Some(source)) => write!(
                f,
                " utc_s={} offset_min={:?} from={:?}",
                s, self.0.offset_min, source
            ),
            _ => Ok(()),
        }
    }
}

/// The battery's estimate for the 10 s line, on battery: the time left as
/// the node runs now in minutes, and the drains learned, a relay's and a
/// sleepy node's, in ten-thousandths of a percent of the cell an hour, as
/// the `Drain` line gives them at each sample (`bark_node::drain`).
struct Drain<'a>(&'a Node, &'a Cell, Instant);

impl core::fmt::Display for Drain<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Some(left) = self.1.left(self.0, self.2) else {
            return Ok(());
        };
        let [relay, sleepy] = self.1.drains().map(|r| (r * 10_000.0) as u32);
        write!(
            f,
            " battery_left_min={} drain_relay={} drain_sleepy={}",
            left.as_micros() / 60_000_000,
            relay,
            sleepy
        )
    }
}

/// The core in static memory: at 93 KiB a relay is kept out of every
/// task's future and stack. `deaf`: a bench image's deafness
/// (`update::Boot`).
pub struct Static {
    pub core: &'static mut Node,
    /// The node's battery, from its board's readings.
    pub cell: Cell,
    pub deaf: bool,
}

impl bark_driver::WithBattery for Static {
    fn battery(&mut self, millivolts: u16, now: Instant, emit: &mut dyn FnMut(bark_proto::Action)) {
        let running = self.cell.running(self.core);
        if let Some(read) = self.cell.read(millivolts, running, now) {
            if let Some(step) = read.step {
                // Ten-thousandths of a percent of the cell an hour.
                let e4 = |pph: f32| (pph * 10_000.0) as i32;
                log::info!(
                    "Drain {{ sleepy: {}, measured: {}, rate: {} }}",
                    step.running == bark_node::drain::Running::Sleepy,
                    e4(step.measured),
                    e4(step.rate)
                );
            }
            let told = Platform::Battery {
                level: read.level,
                low: read.low,
            };
            handle(self.core, Event::Platform(told), now, emit);
        }
        crate::store::keep_battery(self.cell.kept());
    }
}

/// Tell `core` `event`, and keep the bucket's level in the RAM before the
/// driver sends what it asked for (`bark_fw_logic::kept::handle`).
fn handle(
    core: &mut Node,
    event: Event<'_>,
    now: Instant,
    emit: &mut dyn FnMut(bark_proto::Action),
) {
    bark_fw_logic::kept::handle(core, event, now, emit, |level| {
        bark_parts::kept::write(bark_fw_logic::kept::Word::Bucket, level)
    });
}

impl Core for Static {
    fn handle(&mut self, event: Event<'_>, now: Instant, emit: &mut dyn FnMut(bark_proto::Action)) {
        // A bench image's deafness: the frame never reached the core.
        if self.deaf && matches!(event, Event::Received { .. }) {
            return;
        }
        // The battery is told the power its core is told.
        let power = match event {
            Event::Platform(Platform::Power { external }) => Some(external),
            _ => None,
        };
        if let Some(external) = power {
            self.cell.power(external, now);
        }
        handle(self.core, event, now, emit);
        if power.is_some() {
            crate::store::keep_battery(self.cell.kept());
        }
    }

    fn next_wakeup(&self) -> Option<Instant> {
        self.core.next_wakeup()
    }

    fn accepts_send(&self, now: Instant) -> bool {
        self.core.accepts_send(now)
    }

    fn inbox(&self) -> Option<(bark_proto::MsgId, &[u8])> {
        self.core.inbox()
    }

    fn inbox_len(&self) -> usize {
        self.core.inbox_len()
    }

    fn confirm(&mut self, msg_id: bark_proto::MsgId) -> bool {
        self.core.confirm(msg_id)
    }

    fn gps_tracks(&self) -> bool {
        self.core.gps_tracks()
    }

    fn fix_in_reach(&self, position: Position, now: Instant) -> bool {
        self.core.fix_in_reach(position, now)
    }

    fn offered(&self) -> Option<bark_proto::update::Image> {
        self.core.offered()
    }

    fn policy(&mut self, image: bark_proto::update::Image, takes: bool, now: Instant) {
        self.core.policy(image, takes, now)
    }
}
