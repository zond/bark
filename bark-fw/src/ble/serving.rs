//! One link, served until it ends: the phone's reads and writes, the
//! notifications, and the pairing's events.

use bark_fw_logic::link;
use bark_link::{le_bytes, uuid};
use embassy_futures::select::{select3, Either3};
use trouble_host::att::{AttClient, AttCmd, AttReq};
use trouble_host::prelude::*;

use super::bonds::{linked, record_of, settle, unpair};
use super::fmt::{log_request, HostError};
use super::gatt::{access, open_handles, tell_of_change, Cccd, Gatt, Server};
use super::node_side::{ask, phones_moved, public, turn_moved};
use super::state::{From, Notify, Request, LINK, NOTIFY};
use super::values::{
    answer_now, given_back_now, inbox_now, inbox_read, notices_now, progress, refresh, status_now,
};
use super::writes::{
    write_ask, write_clock, write_confirm, write_home, write_image, write_map_point,
    write_neighbours, write_phones, write_public, write_recipient, write_send, write_update,
};
use super::{Stack, Update};

/// A link [`slot`] serves, and what it serves it with.
pub(super) struct Serving<'a, 's, 'v> {
    pub(super) slot: usize,
    pub(super) stack: &'static Stack,
    pub(super) server: &'static Server<'static>,
    pub(super) gatt: &'static Gatt,
    /// Service Changed's subscription.
    pub(super) changes: Cccd,
    pub(super) conn: &'a GattConnection<'s, 'v, DefaultPacketPool>,
    pub(super) update: &'static Update,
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
    pub(super) async fn serve(&self) {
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
            log::info!("ble: private now; guest in slot {} closed", slot);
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
        // The newest that fit the link's MTU; the value read stays whole.
        if n.notices {
            let room = bark_link::value_room(conn.raw().att_mtu());
            let _ = link
                .notices
                .notify_raw(conn, &notices_now(slot, room), false)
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
                    log::info!("ble: pairing refused, phones full");
                    crate::display::full();
                } else {
                    log::info!("ble: pairing failed {}", HostError(&e));
                    crate::display::pairing(None);
                }
                settle(self.stack, conn, SecurityLevel::NoEncryption, None);
            }
            GattConnectionEvent::Encrypted { .. } => {
                LINK.lock(|l| l.borrow_mut().phones[slot].record = record_of(conn));
                phones_moved();
                linked(conn);
                return true;
            }
            GattConnectionEvent::BondLost => {
                log::info!("ble: a bonded phone pairs again");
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
            _ => {}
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
            // Not answered in time, the read gives the page last served.
            let _ = ask(from, Request::Neighbours(start)).await;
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
        // So is Notices, read in parts only below the MTU the app asks for:
        // a later part reads this phone's, unless a notice came between.
        if continued && read_of(&incoming) == Some(link.notices.handle) {
            let all = bark_link::Notices::MAX_LEN;
            if let Err(e) = conn.set(&link.notices, &notices_now(slot, all)) {
                log::error!("ble: notices {}", HostError(&e));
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
