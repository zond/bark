//! The node's side of the link: what the node's loop publishes, how it
//! takes the phones' requests and how a link asks it, and the turn and the
//! records that the links follow.

use bark_fw_logic::given_back::{guests_bit, Given, GivenBacks, List, To};
use bark_fw_logic::link::{self, Answer};
use bark_link::phones::RECORDS;
use bark_link::Status;
use bark_proto::{Instant, NodeId, Position};
use embassy_futures::select::{select, Either};
use trouble_host::att::AttErrorCode;

use super::state::{
    notify, notify_one, Followed, From, Notify, Request, State, ADVERTISE, ANSWERING, ASKING,
    GUEST_BITS, LINK, NEIGHBOURS, NOTICES, PUBLISHED, READ_LEN, REQUEST, TOLD,
};
use super::LINKS;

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

/// The node's side: a phone's message was given back, one that did not
/// leave, to the phone its `tag` names: a paired phone's kept with its
/// record for its next link, a guest's to a guest's link of its bit while
/// one is up (spec "Phone link", Given back).
pub fn given_back(tag: u8, given: Given) {
    let to = LINK.lock(|l| {
        let mut l = l.borrow_mut();
        let guests = l.guests();
        match l.given_back.give_back(tag, given, guests) {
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

/// The node's side: what became of a phone's message, an arrived or a
/// not-there notice or a no way, for the phone its `tag` names: put first
/// in that pairing's Notices, or for a guest's tag the guests', which
/// raises the tag's bit; each link that reads the list is notified (spec
/// "Phone link", Notices, The guests' bits).
pub fn notice(tag: u8, notice: bark_link::Notice) {
    let to = LINK.lock(|l| {
        let l = l.borrow();
        let list = l.given_back.list(tag);
        if let Some(list) = list {
            NOTICES.lock(|n| n.borrow_mut().told(list, notice));
        }
        match list {
            Some(List::Record(i)) => l.slots_of(i).fold(0u16, |m, s| m | 1 << s),
            Some(List::Guests) => (0..super::LINKS)
                .filter(|&s| l.phones[s].live && l.phones[s].record.is_none())
                .fold(0u16, |m, s| m | 1 << s),
            None => {
                log::info!(
                    "ble: notice id={:08x} tag={}: no pairing or guest holds the tag; dropped",
                    notice.msg_id.0,
                    tag
                );
                0
            }
        }
    });
    if let Some(bit) = guests_bit(tag) {
        raise(bit);
    }
    for slot in (0..super::LINKS).filter(|&s| to & (1 << s) != 0) {
        notify_one(
            slot,
            Notify {
                notices: true,
                ..Notify::default()
            },
        );
    }
}

/// The node's side: raise the guests' bit `bit` (spec "Phone link", The
/// guests' bits), which the advertising follows. Only a public node keeps
/// the bits: one not public raises none, so that made public it does not
/// advertise what came while it served no guest.
pub fn raise(bit: u8) {
    if !public() {
        return;
    }
    let now = embassy_time::Instant::now().as_micros();
    GUEST_BITS.lock(|b| b.borrow_mut().raise(bit, now));
    super::state::BITS_RAISED.signal(());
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
/// it to the core with its notify bit and the tag of its
/// sender (`bark_fw_logic::given_back`).
pub fn take_send<R>(f: impl FnOnce(Position, NodeId, &[u8], bool, u8) -> R) -> Option<R> {
    let from = waiting(|from, _| from)?;
    let tag = LINK.lock(|l| {
        let mut l = l.borrow_mut();
        let State {
            given_back, phones, ..
        } = &mut *l;
        let p = &phones[from.slot];
        p.live.then(|| given_back.tag(from.record, p.tag))
    })?;
    take_request(|_, r| match r {
        Request::Send {
            notify,
            dst_pos,
            dst_id,
            len,
            payload,
        } => Some((
            f(
                *dst_pos,
                *dst_id,
                &payload[..usize::from(*len)],
                *notify,
                tag,
            ),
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
pub(super) fn asking() -> bool {
    REQUEST.waits() || ANSWERING.lock(|a| a.get().is_some())
}

/// How long the link waits for the node to take its request: half the ATT
/// transaction's 30 s (Vol 3 Part F §3.3.3), so that the phone has its
/// answer before it gives up. The node takes it within one step of its
/// driver, at most a frame's airtime and a flash erase, and answers what
/// it took at that step's end.
const ANSWER_WAIT: embassy_time::Duration = embassy_time::Duration::from_secs(15);

/// Hand `request` from `from` to the node and wait for its answer, after
/// any other link's. Not taken within [`ANSWER_WAIT`], the request is
/// given up, and the node does not take it later: the write is answered
/// 0x0E (`bark_fw_logic::link::in_time`).
pub(super) async fn ask(from: From, request: Request) -> Result<Answer, AttErrorCode> {
    let _one = ASKING.turn().await;
    let mut asking = core::pin::pin!(REQUEST.ask((from, request)));
    // The request is made as `asking` is first polled, before the node is
    // woken for it.
    let late = async {
        crate::node::WAKE.link_asks();
        embassy_time::Timer::after(ANSWER_WAIT).await
    };
    let answer = match select(asking.as_mut(), late).await {
        Either::First(answer) => Some(answer),
        // Taken, its answer comes at the step's end: a message the node
        // took is not answered as refused.
        Either::Second(()) if !REQUEST.waits() => Some(asking.await),
        Either::Second(()) => {
            log::warn!("ble: the node did not answer");
            None
        }
    };
    link::in_time(answer).map_err(AttErrorCode::new)
}

/// Move the turn on to now (`bark_link::turn`). Whether it moved.
fn turn_advanced() -> bool {
    let ready = status().ready;
    LINK.lock(|l| l.borrow_mut().turn.advance(now(), ready))
}

/// Move the turn on to now, and tell every phone if it moved.
pub(super) fn turn_moved() {
    if turn_advanced() {
        notify(Notify {
            status: true,
            ..Notify::default()
        });
    }
}

pub(super) fn now() -> Instant {
    crate::clock::core_now()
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
        // A message given back to a record's phone, or a notice, is not a
        // new record's.
        let l = &mut *l;
        let mut renumbered = false;
        for (i, (was, now)) in l.numbers.iter().zip(numbers).enumerate() {
            if *was != now {
                l.given_back.record_changed(i);
                NOTICES.lock(|n| n.borrow_mut().record_changed(i));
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
/// is told; a guest is told nothing (spec "Phone link", Status). A record
/// whose phone has just linked ends the mailbox's rounds under its key:
/// the person is here and reads their mail through Inbox (spec
/// "Mailbox", What came).
pub fn phones_moved() {
    let (listed, bonded) = crate::phones::read(|p| {
        let bonded = (0..RECORDS)
            .filter(|&i| p.get(i).is_some_and(|r| r.bond.is_some()))
            .fold(0u8, |m, i| m | 1 << i);
        (p.listed(), bonded)
    });
    let (to, rose) = LINK.lock(|l| {
        let mut l = l.borrow_mut();
        let now = (listed, l.linked());
        if l.listed == now {
            return (0, 0);
        }
        let rose = now.1 & !l.listed.1;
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
        (paired.fold(0u16, |m, s| m | 1 << s), rose)
    });
    for i in (0..RECORDS).filter(|&i| rose & (1 << i) != 0) {
        log::info!("mailbox: record {} linked, the rounds under its key end", i);
        crate::mailbox::with(|m| m.linked(i));
    }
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
