//! The application the driver runs: the phone link's requests and
//! messages, the mailbox's ring, the power, the GPS, the button and the
//! update over the mesh, under the driver's traits; and what wakes the
//! node's loop for them. Apart from the loop (`mod.rs`), which only builds
//! it and reads what the step left in it.

use bark_driver::{App, Board, Host, Outgoing, Ready, Request, Updates};
use bark_fw_logic::given_back::{why_text, Given};
use bark_fw_logic::notices::kind_text;
use bark_node::app::{Parts, Placed};
use bark_node::sender::Sender;
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{AppEvent, Instant, MsgId, Stored, Why};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;

use super::shown::publish_ring;
use crate::clock::Clock;
use bark_parts::battery::Battery;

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
    pub(super) battery: Battery<'a>,
    pub(super) clock: &'a Clock,
    /// The last battery reading, for the status.
    pub(super) battery_mv: u16,
    /// The step was woken for the link's request.
    pub(super) serving: bool,
    /// The step took a link's scan, which the core may refuse.
    pub(super) scanning: bool,
    /// The power last told the driver.
    pub(super) power: Option<bool>,
    /// The application's step: what it places and confirms (`bark_node::app`).
    pub(super) app: bark_node::app::App,
    /// The internal flash, memory-mapped, for the update's policy.
    pub(super) flash: &'static crate::update::Flash,
}

/// The board's parts of the application's step: the phones' messages,
/// and the mailbox's ring, which takes every node's messages (spec
/// "Mailbox"; "Phone link", Receiving), a paired phone's and a guest's
/// alike.
struct OnBoard {
    now: Instant,
}

impl Parts for OnBoard {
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
            self.app.none_told();
            log::warn!("core: told the application takes no messages this boot");
            return Some(Request::TakesMessages(false));
        }
        // What is placed for good, confirmed to the core.
        if let Some(id) = self.placed() {
            // Written: its recipient tag's guests' bit goes up, whoever's
            // the tag is (spec "Phone link", The guests' bits).
            let tag = self.app.placed_item();
            if let Some(tag) = tag.and_then(|n| crate::mailbox::with(|m| m.tag_of(n)).flatten()) {
                crate::ble::raise(bark_link::GuestBits::bit(tag));
            }
            self.app.confirmed();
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
        self.app.take(&mut OnBoard { now }, payload)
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
        self.app.takes_none(&mut OnBoard { now })
    }

    /// The message placed, once the ring has it written, to confirm to
    /// the core.
    fn placed(&mut self) -> Option<MsgId> {
        let now = bark_driver::Clock::now(&self.clock);
        self.app.placed(&mut OnBoard { now })
    }

    /// Place the core's inbox's oldest message as it arrives.
    pub(super) fn place(&mut self, oldest: Option<(MsgId, &[u8])>) {
        let now = bark_driver::Clock::now(&self.clock);
        self.app.place(&mut OnBoard { now }, oldest);
    }
}
