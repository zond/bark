//! What a node held at a reboot into a new image, put back where it was
//! (spec "Updates over the mesh", the install): the application's own
//! message in each state it may be held in, a message with neither a
//! parent nor a sender, and a full send queue.

use super::anchor_wait::{anchored, entry, silenced};
use super::watch::boot_at;
use super::*;
use crate::ids::MsgId;
use crate::node::FADE_RETRY;
use crate::tables::delivery::{Queued, INBOX};
use crate::tables::records::Record;
use crate::tables::send_queue::{HOP_PLACES, HOP_SLOTS, SEND_QUEUE};
use crate::{Held, HeldAt, Why};

fn s(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn relay(seed: u64) -> Node {
    let config = Config {
        numbers: Numbers {
            boot_listen: s(5),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    Node::new(config, seed)
}

/// The time away measured as `away`, so that the tables are kept.
fn exactly(away: Duration) -> Option<crate::Away> {
    Some(crate::Away {
        shorter: away,
        longer: away,
    })
}

/// `old`'s tables and what it holds at `taken`, given to `fresh` back
/// `away` later; whether each message was put back, in order.
fn swap(old: &Node, taken: Instant, fresh: &mut Node, away: Duration) -> Vec<bool> {
    let kept: Vec<_> = old.remembered(taken).collect();
    let held: Vec<_> = old.held(taken).collect();
    let now = taken + away;
    fresh.rebooted(exactly(away), None, now);
    for k in &kept {
        fresh.remember(k, now);
    }
    held.iter().map(|m| fresh.put_back(m, now)).collect()
}

/// Its application's messages and the traces, driven from `pending` until
/// `until`.
fn run_app(
    r: &mut Node,
    now: &mut Instant,
    until: Instant,
    pending: Vec<Action>,
) -> (Vec<AppEvent>, Vec<Trace>) {
    let (mut app, mut traces) = (Vec::new(), Vec::new());
    drive_all(r, now, until, pending, &mut |_, a| match a {
        Action::App(e) => app.push(e),
        Action::Trace(t) => traces.push(t),
        _ => {}
    });
    *now = (*now).max(until);
    (app, traces)
}

/// A message to a place nobody is, held in the send queue as `at`.
fn far(r: &Node, payload: &'static [u8], at: HeldAt) -> Held<'static> {
    Held {
        dst_pos: Position {
            lat: r.config.node.position.lat + 100_000,
            ..r.config.node.position
        },
        dst_id: NOBODY,
        payload,
        notify: false,
        notice: None,
        hops: 0,
        wrong: 0,
        at,
    }
}

/// Where no tables were kept, the application's own message goes back
/// as one to send on that started here with neither a parent nor a
/// sender. On a relay and on a sleepy node alike it waits while the node
/// knows no neighbour at all, rather than end its search, and goes to the
/// first neighbour heard (spec "Updates over the mesh", the install;
/// "Sleepy nodes", Turning sleepy).
#[test]
fn a_message_with_neither_parent_nor_sender_waits_for_a_neighbour() {
    for sleepy in [false, true] {
        let mut r = relay(5);
        let m = far(
            &r,
            b"mine",
            HeldAt::Forward {
                parent: None,
                place: 0,
            },
        );
        let id = m.msg_id();
        let t0 = Instant::ZERO;
        r.rebooted(None, None, t0);
        assert!(r.put_back(&m, t0));
        let pending = match sleepy {
            true => boot_at(&mut r, t0),
            false => {
                let mut pending = Vec::new();
                r.handle(Event::Wakeup, t0, &mut |a| pending.push(a));
                pending
            }
        };
        let mut now = t0;
        let (app, traces) = run_app(&mut r, &mut now, t0 + s(1_200), pending);
        assert!(app.iter().all(|e| !matches!(e, AppEvent::GivenBack { .. })));
        let dropped = |t: &Trace| matches!(t, Trace::Dropped { msg_id, .. } if *msg_id == id);
        assert!(!traces.iter().any(dropped), "sleepy {sleepy}: {traces:?}");
        assert!(r.holding().any(|h| h == id), "sleepy {sleepy}");
        // Routed again each minute while it waits.
        hear_neighbour(&mut r, &mut now, name(70), false);
        let until = now + FADE_RETRY + s(1);
        let sent = drive(&mut r, &mut now, until);
        assert_eq!(
            data_to(&sent).first().map(|d| d.0),
            Some(name(70)),
            "sleepy {sleepy}"
        );
    }
}

/// A relay past its boot with a way on, ready for its application.
fn ready(seed: u64) -> (Node, Instant) {
    let mut r = relay(seed);
    let mut now = Instant::ZERO;
    let mut pending = Vec::new();
    r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    drive_from(&mut r, &mut now, Instant::ZERO + s(10), pending);
    hear_neighbour(&mut r, &mut now, name(70), false);
    assert!(r.accepts_send(now));
    (r, now)
}

/// The application's own message to its own node, set aside as the inbox
/// is full, is kept with its record and put back as its own with the
/// inbox after it: set aside again at the boot, the application offered
/// nothing meanwhile, and delivered once a place frees (spec "Receiving
/// DATA"; "Updates over the mesh", the install).
#[test]
fn the_own_message_set_aside_is_set_aside_again_and_delivered() {
    let (mut r, now) = ready(11);
    let me = r.id();
    let here = r.config.node.position;
    for i in 0..INBOX as u32 {
        let p = i.to_be_bytes();
        let q = Queued::new(MsgId::of(here, me, &p), here, me, &p, false, now).unwrap();
        r.inbox.push(q);
    }
    let send = AppCommand::Send {
        notify: false,
        dst_pos: here,
        dst_id: me,
        payload: b"to myself",
        tag: 9,
    };
    r.handle(Event::App(send), now, &mut |_| {});
    let id = MsgId::of(here, me, b"to myself");
    assert!(r.queue.iter().any(|o| o.held() && o.msg_id() == id));
    let own: Vec<_> = r.held(now).filter(|m| m.msg_id() == id).collect();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].at, HeldAt::Own { tag: 9 });
    // The same node, as its ID is.
    let mut b = relay(11);
    let away = s(60);
    let back = swap(&r, now, &mut b, away);
    assert_eq!(back.len(), 1 + INBOX);
    assert!(back.iter().all(|&b| b), "{back:?}");
    assert_eq!(b.records.get(id).and_then(Record::tag), Some(9));
    let mut now = now + away;
    let mut pending = Vec::new();
    b.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let until = now + s(10);
    let (app, _) = run_app(&mut b, &mut now, until, pending);
    assert!(b.queue.iter().any(|o| o.held() && o.msg_id() == id));
    let told = |e: &AppEvent| matches!(e, AppEvent::Message { .. } | AppEvent::GivenBack { .. });
    assert!(!app.iter().any(told), "{app:?}");
    hear_neighbour(&mut b, &mut now, name(70), false);
    assert!(!b.accepts_send(now), "its own message is still held");
    let (oldest, _) = b.inbox().expect("the inbox put back");
    assert!(b.confirm(oldest));
    let until = now + s(1);
    let (app, _) = run_app(&mut b, &mut now, until, Vec::new());
    assert!(app.contains(&AppEvent::Message { msg_id: id }), "{app:?}");
    assert!(b.accepts_send(now), "its own message gone");
}

/// The same where no neighbour came back with the tables: set aside
/// again, it is not given back for want of a neighbour, which it does not
/// need (spec "Receiving DATA").
#[test]
fn the_own_message_set_aside_needs_no_neighbour_after_the_boot() {
    let (mut r, now) = ready(11);
    let me = r.id();
    let here = r.config.node.position;
    for i in 0..INBOX as u32 {
        let p = i.to_be_bytes();
        let q = Queued::new(MsgId::of(here, me, &p), here, me, &p, false, now).unwrap();
        r.inbox.push(q);
    }
    let send = AppCommand::Send {
        notify: false,
        dst_pos: here,
        dst_id: me,
        payload: b"to myself",
        tag: 9,
    };
    r.handle(Event::App(send), now, &mut |_| {});
    let id = MsgId::of(here, me, b"to myself");
    let kept: Vec<_> = r.remembered(now).collect();
    let held: Vec<_> = r.held(now).collect();
    let mut b = relay(11);
    let away = s(60);
    let mut now = now + away;
    b.rebooted(exactly(away), None, now);
    for k in kept.iter().filter(|k| matches!(k, Kept::Record(_))) {
        b.remember(k, now);
    }
    assert!(held.iter().all(|m| b.put_back(m, now)));
    let mut pending = Vec::new();
    b.handle(Event::Wakeup, now, &mut |a| pending.push(a));
    let until = now + s(10);
    let (app, _) = run_app(&mut b, &mut now, until, pending);
    assert!(b.queue.iter().any(|o| o.held() && o.msg_id() == id));
    assert!(
        !app.iter().any(|e| matches!(e, AppEvent::GivenBack { .. })),
        "{app:?}"
    );
    let (oldest, _) = b.inbox().expect("the inbox put back");
    assert!(b.confirm(oldest));
    let until = now + s(1);
    let (app, _) = run_app(&mut b, &mut now, until, Vec::new());
    assert!(app.contains(&AppEvent::Message { msg_id: id }), "{app:?}");
}

/// A sleepy node's own message that waits for its silent anchor is put
/// back as its own with its tag, and goes to the anchor it kept; that
/// anchor still silent, it goes back to the application for no neighbour
/// with its tag once the anchor's entry ends (spec "A sleepy node's own
/// message"; "Receiving DATA").
#[test]
fn the_own_message_waiting_for_its_anchor_goes_back_with_its_tag() {
    let (mut r, mut now) = anchored(91);
    let id = silenced(&mut r, &mut now);
    assert!(entry(&r, id).for_anchor);
    let held: Vec<_> = r.held(now).collect();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].at, HeldAt::Own { tag: 3 });
    // Back to the boot's listen of a second, so that the silent anchor's
    // entry ends within the test.
    let config = Config {
        numbers: Numbers {
            boot_listen: s(1),
            ..r.config.numbers
        },
        ..r.config
    };
    let mut b = Node::new(config, 91);
    let away = s(60);
    assert_eq!(swap(&r, now, &mut b, away), [true]);
    let mut now = now + away;
    let pending = boot_at(&mut b, now);
    assert!(!b.accepts_send(now), "its own message is held");
    let until = now + s(2_000);
    let (app, traces) = run_app(&mut b, &mut now, until, pending);
    let given: Vec<_> = app
        .iter()
        .filter(|e| matches!(e, AppEvent::GivenBack { msg_id, .. } if *msg_id == id))
        .collect();
    assert!(
        matches!(
            given[..],
            [AppEvent::GivenBack {
                why: Why::NoNeighbour,
                tag: 3,
                ..
            }]
        ),
        "{given:?} {traces:?}"
    );
}

/// The send queue is empty when what was held is put back, and what was
/// held took each place once: a full queue, the regular room and every
/// hop place, goes back whole, its places free. So the place a message
/// held is never taken at the boot, and nothing is admitted afresh.
#[test]
fn a_full_send_queue_goes_back_whole() {
    let mut r = relay(21);
    let home = r.home;
    let base = far(&r, b"", HeldAt::Own { tag: 4 });
    let payloads: Vec<[u8; 2]> = (0..(SEND_QUEUE + HOP_SLOTS + 2) as u16)
        .map(|i| i.to_be_bytes())
        .collect();
    let at = |i: usize| match i {
        0 => HeldAt::Own { tag: 4 },
        i if i < SEND_QUEUE => HeldAt::Forward {
            parent: Some((name(70), home)),
            place: 0,
        },
        i => HeldAt::Forward {
            parent: Some((name(70), home)),
            place: (HOP_PLACES - (i - SEND_QUEUE) % HOP_SLOTS) as u8,
        },
    };
    let held: Vec<_> = payloads
        .iter()
        .enumerate()
        .map(|(i, p)| Held {
            payload: p,
            hops: 100,
            at: at(i),
            ..base
        })
        .collect();
    r.rebooted(exactly(s(60)), None, Instant::ZERO);
    let (whole, more) = held.split_at(SEND_QUEUE + HOP_SLOTS);
    assert!(whole.iter().all(|m| r.put_back(m, Instant::ZERO)));
    assert_eq!(r.queue.len(), SEND_QUEUE + HOP_SLOTS);
    // One more of the regular room, or of a hop place taken: no room.
    assert!(!r.put_back(
        &Held {
            at: at(1),
            ..more[0]
        },
        Instant::ZERO
    ));
    assert!(!r.put_back(&more[1], Instant::ZERO));
}
