//! A node takes part from its boot (spec "Channel at boot", "Heartbeat",
//! "Relay choice"): switched on, it bursts, a relay at its first heartbeat
//! and a sleepy node at once, then heartbeats in its slots, takes and
//! forwards traffic, and comes back with what it stored before a reboot; a
//! reboot of its own begins no burst.

mod common;

use bark_proto::node::NodeFacts;
use bark_proto::node::{burst_tail, ANSWER_WINDOW, BURST_CLEAR};
use bark_proto::radio::{CHANNELS, MIN_PREAMBLE_SYMBOLS};
use bark_proto::sniff::LONG_PREAMBLE_SYMBOLS;
use bark_proto::wire::Packet;
use bark_proto::{
    AppCommand, AppEvent, Config, Duration, Instant, MsgId, Node, Platform, Position, Trace,
};
use common::{at, heartbeat_flags, secs, Harness, ANCHORLESS, RELAY, SLEEPY};

/// A position `east` metres from a point in Kyiv.
fn pos(east: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(lat, lon + east / (m_per_deg * lat.to_radians().cos()))
}

fn config(east: f64) -> Config {
    Config {
        node: NodeFacts {
            position: pos(east),
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    }
}

/// A node at `east`, and whether it is on external power.
fn node(east: f64, external: bool, seed: u64) -> (Node, bool) {
    (Node::new(config(east), seed), external)
}

/// Node `i`'s heartbeats from `from` on: when, the type, the channel and
/// the preamble.
fn heartbeats(h: &Harness<Node>, i: usize, from: Instant) -> Vec<(Instant, u8, u8, u16)> {
    heartbeats_of(h, i, from)
        .into_iter()
        .map(|(t, kind, c, p, _)| (t, kind, c, p))
        .collect()
}

/// The same, with whether each had the ping flag.
fn heartbeats_of(h: &Harness<Node>, i: usize, from: Instant) -> Vec<(Instant, u8, u8, u16, bool)> {
    h.nodes[i]
        .sent
        .iter()
        .filter(|(t, f)| {
            *t >= from && matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_)))
        })
        .map(|(t, f)| {
            let kind = heartbeat_flags(f.payload()).unwrap();
            let Ok(Packet::Heartbeat(hb)) = Packet::decode(f.payload()) else {
                unreachable!()
            };
            (*t, kind, f.channel.index(), f.preamble_symbols, hb.ping)
        })
        .collect()
}

/// When node `i`'s burst from `from` on has run: its last ping and the
/// time its answers take (spec "Heartbeat").
fn burst_ran(h: &Harness<Node>, i: usize, from: Instant) -> Instant {
    let pings: Vec<_> = heartbeats_of(h, i, from)
        .into_iter()
        .filter(|b| b.4)
        .collect();
    assert_eq!(pings.len(), CHANNELS as usize, "{pings:?}");
    pings[CHANNELS as usize - 1].0 + burst_tail(&Config::default())
}

fn knows(h: &Harness<Node>, a: usize, b: usize) -> bool {
    let id = h.nodes[b].core.id();
    h.nodes[a].core.neighbours().any(|n| n.id == id)
}

fn delivered(h: &Harness<Node>, i: usize, id: MsgId) -> bool {
    h.nodes[i]
        .app
        .iter()
        .any(|(_, e)| matches!(e, AppEvent::Message { msg_id, .. } if *msg_id == id))
}

fn send(h: &mut Harness<Node>, from: usize, to: usize, text: &[u8]) -> MsgId {
    let dst_pos = h.nodes[to].core.config().node.position;
    let dst_id = h.nodes[to].core.id();
    h.command(
        from,
        AppCommand::Send {
            dst_pos,
            dst_id,
            payload: text,
            tag: 0,
        },
    );
    MsgId::of(dst_pos, dst_id, text)
}

/// A relay switched on beside a running one bursts at its first
/// heartbeat, within an interval of its boot: its first slot, whose
/// heartbeat goes first, the burst's after it, and its next slot an
/// interval after the first. The running relay, which reads the slots
/// from the burst's timing, answers the ping on its channel once, with the
/// ordinary preamble, at a random time in the window after it, on the new
/// relay's channel, and each knows the other when the burst has run.
#[test]
fn a_relay_bursts_and_is_answered() {
    let (a, b) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, true, 1), node(300.0, true, 2)]);
    h.link(a, b);
    let planted = at(400);
    h.start_at(b, planted);
    h.run_until(planted + secs(60), |_| false);
    let c = Config::default();
    let beats = heartbeats_of(&h, b, planted);
    assert!(!beats[0].4 && beats[0].1 == RELAY, "its first slot first");
    assert!(
        beats[0].0 < planted + c.numbers.heartbeat_max,
        "its first heartbeat"
    );
    let burst: Vec<_> = beats.iter().skip(1).take(CHANNELS as usize).collect();
    assert!(burst.iter().all(|x| x.4 && x.1 == RELAY), "{burst:?}");
    let channels: std::collections::HashSet<u8> = burst.iter().map(|b| b.2).collect();
    assert_eq!(channels.len(), CHANNELS as usize, "every channel once");
    let span = burst[CHANNELS as usize - 1].0.since(burst[0].0);
    assert!(span < BURST_CLEAR, "{span:?}");
    let interval = bark_proto::node::heartbeat_interval(h.nodes[b].core.id(), &c);
    let next = beats[CHANNELS as usize + 1];
    assert!(!next.4, "the burst is over");
    let after = next.0.since(beats[0].0);
    assert!(after.as_micros().abs_diff(interval.as_micros()) <= 5000);
    let id = h.nodes[b].core.id();
    let slotted = h.nodes[a]
        .core
        .neighbours()
        .any(|n| n.id == id && n.slotted());
    assert!(slotted, "A knows B's slots from its burst");
    // A's answer: one heartbeat on B's channel, out of A's slots.
    let home_b = h.nodes[b].core.home().index();
    let heard_at = burst
        .iter()
        .find(|x| x.2 == h.nodes[a].core.home().index())
        .unwrap()
        .0;
    let answers: Vec<_> = heartbeats(&h, a, planted)
        .into_iter()
        .filter(|x| x.2 == home_b && x.0 > heard_at && x.0 < heard_at + secs(4))
        .collect();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(answers[0].3, MIN_PREAMBLE_SYMBOLS);
    let (from, _) = ANSWER_WINDOW;
    assert!(answers[0].0 >= heard_at + from);
    let ran = burst[CHANNELS as usize - 1].0 + burst_tail(&c);
    assert!(answers[0].0 < ran);
    assert!(knows(&h, a, b) && knows(&h, b, a));
    // B's application hears how its boot goes.
    let mut relays: Vec<u8> = h.nodes[b]
        .boot
        .iter()
        .map(|(_, e)| match e {
            AppEvent::Boot { relays, .. } => *relays,
            _ => unreachable!(),
        })
        .collect();
    relays.dedup();
    assert_eq!(relays[..2], [0, 1]);
}

/// A relay that reboots of its own, into a new image or after a fault,
/// bursts not: its first heartbeat is its first slot (spec "Heartbeat").
#[test]
fn a_relay_s_reboot_of_its_own_begins_no_burst() {
    let (a, b) = (0, 1);
    let restarted = Config {
        node: NodeFacts {
            own_reboot: true,
            ..config(300.0).node
        },
        ..config(300.0)
    };
    let mut h = Harness::powered(vec![node(0.0, true, 1), (Node::new(restarted, 2), true)]);
    h.link(a, b);
    let planted = at(400);
    h.start_at(b, planted);
    h.run_until(planted + secs(120), |_| false);
    let beats = heartbeats_of(&h, b, planted);
    assert!(beats.len() >= 5 && beats.iter().all(|x| !x.4), "{beats:?}");
    let answers = h.nodes[a]
        .traces
        .iter()
        .filter(|(_, t)| *t == Trace::Answer)
        .count();
    assert_eq!(answers, 0);
    assert!(knows(&h, a, b) && knows(&h, b, a));
}

/// A relay's application may send only while it has a live neighbour,
/// in its first rotation a relay
/// (spec "Receiving DATA", "Channel at boot"): booting alone it takes no
/// text; once it hears a relay it does, and the text is delivered within
/// the burst.
#[test]
fn a_booting_relay_takes_a_text_once_it_hears_a_relay() {
    let (a, b) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, true, 3), node(300.0, true, 4)]);
    h.link(a, b);
    let planted = at(400);
    h.start_at(b, planted);
    h.run_until(planted, |_| false);
    h.run_until(planted + secs(1), |h| !h.nodes[b].boot.is_empty());
    assert!(h.nodes[b].core.booting());
    assert!(!h.accepts(b), "alone, it takes no text");
    assert!(h.run_until(planted + secs(40), |h| h.accepts(b)));
    assert!(h.nodes[b].core.booting(), "within its first rotation");
    let text = send(&mut h, b, a, b"from the first relay heard");
    assert!(h.run_until(planted + secs(45), |h| delivered(h, a, text)));
    let dropped = h.nodes[b]
        .traces
        .iter()
        .any(|(_, t)| matches!(t, Trace::Dropped { .. }));
    assert!(!dropped);
}

/// When the delivery TTL after `since` ends, as the node counts it: from
/// the whole second, rounded up (spec "Sleepy nodes alone").
fn alone_ends(since: Instant) -> Instant {
    let s = since.as_micros().div_ceil(1_000_000);
    Instant::from_micros(s * 1_000_000) + Config::default().numbers.delivery_ttl
}

/// Run until node `i` turns anchorless; when it did.
fn turns_anchorless(h: &mut Harness<Node>, i: usize, within: Instant) -> Instant {
    assert!(
        h.run_until(within, |h| h.nodes[i].core.in_anchorless_mode()),
        "node {i} never anchorless"
    );
    h.now
}

/// A sleepy node in its first rotation that hears only another sleepy
/// node, one without an anchor, takes no message from its application: it
/// knows no relay (spec "Channel at boot"). Once anchorless, it takes none
/// for a delivery TTL, 600 s, though its neighbour is live, and takes one
/// at that time's end, woken for it (spec "Sleepy nodes alone").
#[test]
fn a_node_newly_anchorless_takes_no_text_for_a_delivery_ttl() {
    let (a, b) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 5), node(50.0, false, 6)]);
    h.link(a, b);
    let planted = at(900);
    h.start_at(b, planted);
    h.run_until(planted, |_| false);
    assert!(h.nodes[a].core.in_anchorless_mode());
    let heard = |h: &Harness<Node>| h.nodes[b].core.neighbours().next().is_some();
    assert!(h.run_until(planted + secs(120), heard), "B never heard A");
    assert!(h.nodes[b].core.booting());
    assert!(!h.accepts(b), "it knows no relay");
    let since = turns_anchorless(&mut h, b, planted + secs(900));
    let ends = alone_ends(since);
    let ready = |h: &Harness<Node>| h.accepts(b);
    assert!(h.run_until(ends + secs(60), ready));
    assert_eq!(h.now, ends, "ready at the end, woken for it");
}

/// The hold starts again each time the node turns anchorless: B, alone,
/// anchors at relay R when R comes, and is ready at once; when R turns
/// sleepy, B leaves it, anchorless again, and takes no text for another
/// delivery TTL (spec "Sleepy nodes alone", "Relay choice").
#[test]
fn turning_anchorless_again_starts_the_hold_again() {
    let (a, b, r) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, false, 7),
        node(50.0, false, 8),
        node(100.0, true, 9),
    ]);
    h.link(a, b);
    h.link(b, r);
    h.start_at(r, at(100_000));
    let first = turns_anchorless(&mut h, b, at(1000));
    let comes = first + secs(300);
    h.start_at(r, comes);
    h.run_until(comes, |_| false);
    assert!(!h.accepts(b), "held the first time");
    assert!(h.run_until(comes + secs(1500), |h| h.nodes[b].core.anchor().is_some()));
    assert!(
        h.run_until(h.now + secs(30), |h| h.accepts(b)),
        "anchored, ready"
    );
    h.deliver_app(r, Platform::ForceRole);
    let within = h.now + secs(2400);
    let second = turns_anchorless(&mut h, b, within);
    assert!(!h.accepts(b), "held again");
    assert!(h.run_until(alone_ends(second) + secs(60), |h| h.accepts(b)));
    assert_eq!(h.now, alone_ends(second));
}

/// The hold keeps only the node's own application waiting: B, newly
/// anchorless and not ready, forwards A's text to C as ever
/// (spec "Sleepy nodes alone").
#[test]
fn a_node_newly_anchorless_forwards_for_others() {
    let (a, b, c) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, false, 11),
        node(300.0, false, 12),
        node(600.0, false, 13),
    ]);
    h.link(a, b);
    h.link(b, c);
    h.start_at(b, at(1500));
    let since = turns_anchorless(&mut h, b, at(2500));
    let ready = |h: &Harness<Node>| h.accepts(a) && h.nodes[b].core.neighbours().count() == 2;
    assert!(h.run_until(alone_ends(since) - secs(200), ready));
    assert!(!h.accepts(b), "B is held");
    let text = send(&mut h, a, c, b"through B");
    assert!(h.run_until(h.now + secs(120), |h| delivered(h, c, text)));
    assert!(h.now < alone_ends(since), "while B was held");
}

/// A sleepy node switched on with no relay in reach bursts at once and
/// hears no answer; it listens on as one that sent none, two worst-case
/// rotations from its boot, is anchorless at their end, and beats with the
/// long preamble.
#[test]
fn a_sleepy_node_alone_is_anchorless_after_its_first_rotation() {
    let mut h = Harness::powered(vec![node(0.0, false, 5)]);
    let rotation = Config::default().numbers.boot_listen.mul(2);
    h.run_until(Instant::ZERO + rotation - secs(1), |_| false);
    assert!(!h.nodes[0].core.in_anchorless_mode());
    let ran = burst_ran(&h, 0, Instant::ZERO);
    assert!(ran < at(5), "its burst at boot");
    assert!(heartbeats_of(&h, 0, ran).is_empty(), "silent after it");
    h.run_until(Instant::ZERO + rotation + secs(60), |_| false);
    assert!(h.nodes[0].core.in_anchorless_mode());
    let beats: Vec<_> = heartbeats_of(&h, 0, ran);
    assert!(!beats.is_empty());
    assert!(beats
        .iter()
        .all(|b| b.1 == SLEEPY | ANCHORLESS && b.3 == LONG_PREAMBLE_SYMBOLS));
}

/// A sleepy node switched on beside three relays takes none while its
/// burst runs, though it hears their answers, and takes the strongest
/// when the burst has run, then stays awake a rotation as after any first
/// choice (spec "Relay choice"). Its burst says it has no anchor, with the
/// ordinary preamble, and is answered as a ping alone: no relay answers it
/// with the long preamble (spec "Heartbeat", "Packet formats").
#[test]
fn a_sleepy_node_s_boot_takes_the_strongest_after_its_burst() {
    let s = 3;
    let mut h = Harness::powered(vec![
        node(0.0, true, 21),
        node(200.0, true, 22),
        node(-200.0, true, 23),
        node(20.0, false, 24),
    ]);
    for r in 0..3 {
        h.link(r, s);
        h.set_rssi(r, s, [-100, -70, -90][r]);
    }
    h.start_at(s, at(400));
    h.run_until(at(400) + secs(1), |_| false);
    assert!(h.nodes[s].core.anchor().is_none(), "none while it runs");
    assert!(h.run_until(at(420), |h| h.nodes[s].core.anchor().is_some()));
    let ran = burst_ran(&h, s, at(400));
    // From its last ping's start: its airtime and the radio's start more.
    assert!(
        h.now >= ran && h.now < ran + Duration::from_millis(20),
        "at its end"
    );
    assert_eq!(h.nodes[s].core.relays_known(h.now), 3, "all three answered");
    let strongest = h.nodes[1].core.id();
    assert_eq!(h.nodes[s].core.anchor().unwrap().id, strongest);
    assert!(!h.nodes[s].core.booting());
    assert_eq!(h.nodes[s].core.home(), h.nodes[1].core.home());
    let pings: Vec<_> = heartbeats_of(&h, s, at(400))
        .into_iter()
        .filter(|b| b.4)
        .collect();
    assert!(
        pings
            .iter()
            .all(|b| b.1 == SLEEPY | ANCHORLESS && b.3 == MIN_PREAMBLE_SYMBOLS),
        "{pings:?}"
    );
    h.run_until(at(600), |_| false);
    for r in 0..3 {
        let long = heartbeats(&h, r, at(400))
            .into_iter()
            .filter(|b| b.3 == LONG_PREAMBLE_SYMBOLS)
            .count();
        assert_eq!(long, 0, "relay {r}");
    }
}

/// A sleepy node switched on seconds after a relay, which is still in its
/// first rotation, is answered, and takes the relay as its anchor when its
/// burst has run (spec "Heartbeat", answers; "Relay choice").
#[test]
fn a_sleepy_node_beside_a_relay_in_its_first_rotation() {
    let (r, s) = (0, 1);
    let restarted = Config {
        node: NodeFacts {
            own_reboot: true,
            ..config(0.0).node
        },
        ..config(0.0)
    };
    let mut h = Harness::powered(vec![
        (Node::new(restarted, 25), true),
        node(20.0, false, 26),
    ]);
    h.link(r, s);
    h.start_at(s, at(10));
    let rid = h.nodes[r].core.id();
    let anchored = |h: &Harness<Node>| h.nodes[s].core.anchor().is_some_and(|a| a.id == rid);
    assert!(h.run_until(at(30), anchored));
    assert!(h.nodes[r].core.booting());
    let ran = burst_ran(&h, s, at(10));
    assert!(h.now >= ran && h.now < ran + secs(1), "{:?} {ran:?}", h.now);
    let answers = h.nodes[r]
        .traces
        .iter()
        .filter(|(_, t)| *t == Trace::Answer)
        .count();
    assert_eq!(answers, 1, "a relay in its first rotation answers");
}

/// A sleepy node switched on beside only a carried relay takes it not: no
/// answer comes, its heartbeats hold no mail, and the node is anchorless
/// two rotations after its boot
/// (spec "Relay choice", "Sleepy nodes alone").
#[test]
fn a_sleepy_node_beside_only_a_carried_relay_is_anchorless() {
    let (d, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, true, 27), node(20.0, false, 28)]);
    h.start_at(s, at(100_000));
    let mut east = 100.0;
    while !h.nodes[d].core.carried() {
        h.command(
            d,
            Platform::Fix {
                position: pos(east),
            },
        );
        east += 10.0;
        h.run_for(secs(10));
    }
    h.link(d, s);
    let t0 = h.now;
    h.start_at(s, t0);
    let heard = |h: &Harness<Node>| h.nodes[s].core.neighbours().count() == 1;
    assert!(
        h.run_until(t0 + Config::default().numbers.boot_listen, heard),
        "it hears it"
    );
    assert!(h.nodes[s].core.anchor().is_none() && h.nodes[s].core.booting());
    let rotation = Config::default().numbers.boot_listen.mul(2);
    assert!(h.run_until(t0 + rotation + secs(5), |h| h.nodes[s]
        .core
        .in_anchorless_mode()));
    assert!(h.now >= t0 + rotation);
}

/// A sleepy node that reboots of its own beside a relay bursts not, and
/// takes the relay at its first heartbeat heard, as before the change; one
/// with no place bursts not, and owes none when it gets one (spec
/// "Heartbeat").
#[test]
fn a_sleepy_node_s_reboot_of_its_own_or_with_no_place_begins_no_burst() {
    for placed in [true, false] {
        let (r, s) = (0, 1);
        let sleepy = Config {
            node: NodeFacts {
                own_reboot: placed,
                placed,
                ..config(20.0).node
            },
            ..config(20.0)
        };
        let mut h = Harness::powered(vec![node(0.0, true, 29), (Node::new(sleepy, 30), false)]);
        h.link(r, s);
        h.start_at(s, at(400));
        h.run_until(
            at(400) + Config::default().numbers.boot_listen.mul(2),
            |_| false,
        );
        if !placed {
            h.command(
                s,
                AppCommand::SetPosition {
                    position: pos(20.0),
                },
            );
            h.run_for(secs(600));
        }
        let pings = heartbeats_of(&h, s, Instant::ZERO)
            .into_iter()
            .filter(|b| b.4)
            .count();
        assert_eq!(pings, 0, "placed {placed}");
        assert!(h.nodes[s].core.anchor().is_some(), "placed {placed}");
    }
}

/// Noise at a desk on the bench of 2026-11-30, far above the nominal
/// floor (roadmap D260).
const DESK_DBM: i16 = -92;

/// A sleepy node switched on with `home` stored and no anchor, in noise of
/// `noise(channel)`: how many of its burst's pings went.
fn sleepy_burst_in(home: u8, noise: impl Fn(u8) -> i16) -> usize {
    let stored = bark_proto::Stored {
        home: common::ch(home),
        place: pos(0.0),
        carried: false,
        map_point: false,
        anchor: None,
        role: bark_proto::store::Role::Sleepy { by_battery: false },
        still_hours: 0,
    };
    let sleepy = Config {
        node: NodeFacts {
            stored: Some(stored),
            ..config(0.0).node
        },
        ..config(0.0)
    };
    let mut h = Harness::powered(vec![(Node::new(sleepy, 31), false)]);
    for c in bark_proto::Channel::all() {
        h.channel_noise.insert((0, c), noise(c.index()));
    }
    h.start_at(0, at(10));
    h.run_until(at(10) + secs(30), |_| false);
    assert_eq!(h.nodes[0].core.home().index(), home);
    heartbeats_of(&h, 0, at(10))
        .into_iter()
        .filter(|b| b.4)
        .count()
}

/// A sleepy node that boots in noise far above the nominal floor sends
/// its whole burst: a check of a channel it has not read is clear but for
/// a preamble. With its stored home channel 0 it had read none when the
/// burst began; with channel 2, channel 0 alone, and a channel 8 dB
/// louder read busy against it (spec "Busy estimate").
#[test]
fn a_sleepy_node_s_burst_goes_in_noise_it_has_not_read() {
    let all = CHANNELS as usize;
    assert_eq!(sleepy_burst_in(0, |_| DESK_DBM), all, "home 0");
    let uneven = |c: u8| if c % 2 == 1 { DESK_DBM + 8 } else { DESK_DBM };
    assert_eq!(sleepy_burst_in(2, uneven), all, "home 2");
}

/// A relay that boots in noise far above the nominal floor finds every
/// channel as quiet as the others at the end of its first rotation, the
/// first it read among them, so that it may choose any (spec "Busy
/// estimate", "Channel at boot").
#[test]
fn a_relay_booting_in_noise_may_choose_the_channel_it_read_first() {
    let mut h = Harness::powered(vec![node(0.0, true, 32)]);
    h.noise.insert(0, DESK_DBM);
    h.start_at(0, at(10));
    let ran = |h: &Harness<Node>| h.now > at(10) && !h.nodes[0].core.booting();
    assert!(h.run_until(at(10) + Config::default().numbers.boot_listen.mul(2), ran));
    let busy = h.nodes[0].core.busy();
    for c in bark_proto::Channel::all() {
        assert_eq!(busy.fraction(c), 0, "channel {}", c.index());
    }
}

/// A relay restarted with what it stored comes back on its home channel
/// and stays there; its neighbours, which kept its entry, reach it at
/// once. Restarted without, it boots on a channel of its own.
#[test]
fn a_restarted_relay_comes_back_on_its_stored_home() {
    let (a, b) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, true, 6), node(300.0, true, 7)]);
    h.link(a, b);
    h.run_until(at(600), |_| false);
    let stored = h.nodes[b].stored.expect("kept");
    let home = h.nodes[b].core.home();
    assert_eq!(stored.home, home);
    assert_eq!(stored.place, h.nodes[b].core.config().node.position);
    let core = Node::new(
        Config {
            node: NodeFacts {
                node_id: h.nodes[b].core.id(),
                stored: Some(stored),
                ..config(300.0).node
            },
            ..config(300.0)
        },
        70,
    );
    h.reboot(b, core);
    h.run_until(at(900), |_| false);
    assert_eq!(h.nodes[b].core.home(), home);
    let moved = h.nodes[b]
        .traces
        .iter()
        .any(|(t, tr)| *t >= at(600) && matches!(tr, Trace::HomeChannelMoved { .. }));
    assert!(!moved, "no choice at the end of its first rotation");
    // Its text to A goes at once: A is heard within the burst.
    let text = send(&mut h, b, a, b"back");
    assert!(h.run_until(h.now + secs(5), |h| delivered(h, a, text)));
}

/// A sleepy node restarted with its stored anchor takes it at once, with
/// no first rotation's listen, beats to it at once and once more within a
/// heartbeat interval, checks it at once by a burst, and keeps it once it
/// hears its heartbeat. Switched on by a person, its boot's burst serves
/// the check, and that burst's last heartbeat, on its anchor's channel, is
/// the beat at once; rebooted of its own, the beat goes first and the
/// check's own burst, whose last is a beat too, within a burst's time on
/// a clear band (spec "Relay choice", "Beats").
#[test]
fn a_sleepy_node_resumes_its_stored_anchor() {
    for restarted in [false, true] {
        let (r, s) = (0, 1);
        let mut h = Harness::powered(vec![node(0.0, true, 8), node(50.0, false, 9)]);
        h.link(r, s);
        h.run_until(at(1000), |_| false);
        let anchor = h.nodes[s].core.anchor().expect("anchored");
        let stored = h.nodes[s].stored.expect("kept");
        let held = stored.anchor.map(|a| bark_proto::node::AnchorView {
            id: a.id,
            position: Some(a.position),
        });
        assert_eq!(held, Some(anchor));
        let back = h.now;
        h.reboot(
            s,
            Node::new(
                Config {
                    node: NodeFacts {
                        node_id: h.nodes[s].core.id(),
                        stored: Some(stored),
                        own_reboot: restarted,
                        ..config(50.0).node
                    },
                    ..config(50.0)
                },
                90,
            ),
        );
        h.run_until(back + secs(1), |_| false);
        assert_eq!(h.nodes[s].core.anchor(), Some(anchor));
        assert!(!h.nodes[s].core.booting());
        let home = h.nodes[r].core.home().index();
        let interval = Config::default().numbers.heartbeat_max;
        h.run_until(back + interval + secs(1), |_| false);
        let beats: Vec<_> = heartbeats_of(&h, s, back);
        let on_home: Vec<_> = beats.iter().filter(|b| b.2 == home).collect();
        let want = 2;
        assert_eq!(on_home.len(), want, "restarted {restarted}: {beats:?}");
        assert!(on_home.iter().all(|b| b.1 == SLEEPY));
        assert_eq!(
            on_home[0].4, !restarted,
            "the burst's last is the first beat"
        );
        assert!(on_home[0].0 < back + Duration::from_millis(300));
        let pings = beats.iter().filter(|b| b.4).count();
        // A reboot of its own begins no burst.
        assert_eq!(pings, if restarted { 0 } else { CHANNELS as usize });
        h.run_until(
            back + Config::default().numbers.boot_listen + secs(10),
            |_| false,
        );
        assert_eq!(h.nodes[s].core.anchor(), Some(anchor));
    }
}
