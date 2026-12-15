//! The answers to the phone's writes, one function for each
//! characteristic.

use bark_fw_logic::link::{self, Answer};
use bark_link::update::{Command, Piece, Refusal};
use bark_link::{neighbours, Malformed};
use bark_proto::wire::MAX_PAYLOAD;
use trouble_host::att::{AttClient, AttCmd, AttReq};
use trouble_host::prelude::*;

use super::bonds::hold_records;
use super::controller::trouble_host_random;
use super::node_side::{ask, ask_in_time, turn_moved};
use super::state::{notify_one, From, Notify, Request, LINK};
use super::values::{status_now, Reader};
use super::{Stack, Staging, LINKS};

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
pub(super) async fn write_update(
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
pub(super) async fn write_image(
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
pub(super) async fn write_send(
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
pub(super) async fn write_confirm(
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

pub(super) async fn write_map_point(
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
pub(super) fn write_recipient(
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
pub(super) fn write_public(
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

/// Home, written by the phone of record `i`: its person's key, or none,
/// at once, with the phone's `sent`, before which the record takes no
/// fetch of the key; another person's home stays (spec "Phone link",
/// Home).
pub(super) fn write_home(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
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
pub(super) fn write_phones(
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
pub(super) fn write_neighbours(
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
pub(super) async fn write_ask(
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

pub(super) async fn write_clock(
    from: From,
    w: &WriteEvent<'_, '_, DefaultPacketPool>,
) -> Result<(), AttErrorCode> {
    let c = value(w, bark_link::Clock::decode)?;
    ask(from, Request::Clock(c)).await;
    Ok(())
}
