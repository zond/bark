//! The burst and its answers (roadmap D254, D288; spec "Heartbeat"): 13
//! heartbeats with the ping flag, one on each channel from the one after
//! home round to home, one after another, a relay's each with its timing;
//! the relays in reach answer each at a random time in 273 ms to 2 873 ms
//! after it, one ping a heartbeat interval at most; while it runs its
//! sender listens on its home channel.

mod common;

use bark_proto::node::{burst_tail, heartbeat_interval, heartbeat_lag, ANSWER_WINDOW, BURST_CLEAR};
use bark_proto::node::{NodeFacts, Numbers, Switches};
use bark_proto::radio::{Channel, MIN_PREAMBLE_SYMBOLS};
use bark_proto::wire::{Packet, HEARTBEAT_LEN, TIMING_LEN};
use bark_proto::{
    Action, AppCommand, Config, Core, Duration, Frame, Instant, Node, NodeId, Platform, Position,
    Trace, CHANNELS,
};
use common::{at, ch, secs, Harness};

/// A position `east` metres from a point in Kyiv.
fn pos(east: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(lat, lon + east / (m_per_deg * lat.to_radians().cos()))
}

fn config(east: f64, home: Option<u8>) -> Config {
    Config {
        node: NodeFacts {
            position: pos(east),
            ..NodeFacts::DEFAULT
        },
        switches: Switches {
            home_override: home.map(ch),
            ..Switches::DEFAULT
        },
        ..Config::default()
    }
}

/// From a burst's first heartbeat on a clear band to its last answer: the
/// burst and the time it runs after its last heartbeat (spec "Heartbeat").
fn bound() -> Duration {
    BURST_CLEAR + burst_tail(&Config::default())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Power,
    Button,
}

fn turn(h: &mut Harness<Node>, i: usize, by: By) {
    match by {
        By::Power => h.command(i, Platform::Power { external: true }),
        By::Button => h.command(i, Platform::ForceRole),
    }
    assert!(!h.nodes[i].core.sleepy());
}

/// A heartbeat a node sent: when, on which channel, its flags, its
/// preamble and its length.
#[derive(Clone, Copy, Debug)]
struct Sent {
    at: Instant,
    channel: Channel,
    ping: bool,
    /// A slot heartbeat (`Trace::SlotHeartbeat`), and whether another
    /// heartbeat, an answer or a move's, became it.
    slot: bool,
    promoted: bool,
    timing: Option<u16>,
    anchorless: bool,
    sleepy: bool,
    carried: bool,
    preamble: u16,
    len: usize,
}

fn heartbeats(h: &Harness<Node>, i: usize, from: Instant) -> Vec<Sent> {
    // The trace comes with the transmission, at the same instant.
    let slot = |at: Instant| {
        h.nodes[i].traces.iter().find_map(|(t, x)| match x {
            Trace::SlotHeartbeat { promoted, .. } if *t == at => Some(*promoted),
            _ => None,
        })
    };
    h.nodes[i]
        .sent
        .iter()
        .filter(|(t, _)| *t >= from)
        .filter_map(
            |(t, f): &(Instant, Frame)| match Packet::decode(f.payload()) {
                Ok(Packet::Heartbeat(hb)) => Some(Sent {
                    at: *t,
                    channel: f.channel,
                    ping: hb.ping,
                    slot: slot(*t).is_some(),
                    promoted: slot(*t) == Some(true),
                    timing: hb.timing,
                    anchorless: hb.anchorless(),
                    sleepy: hb.sleepy(),
                    carried: hb.carried,
                    preamble: f.preamble_symbols,
                    len: f.payload().len(),
                }),
                _ => None,
            },
        )
        .collect()
}

fn traced(h: &Harness<Node>, i: usize, from: Instant, want: Trace) -> usize {
    h.nodes[i]
        .traces
        .iter()
        .filter(|(t, x)| *t >= from && *x == want)
        .count()
}

fn knows(h: &Harness<Node>, i: usize, id: NodeId) -> bool {
    h.nodes[i].core.neighbours().any(|n| n.id == id)
}

/// The burst in `hbs`: 13 heartbeats with the ping flag, ordinary
/// preamble, no section, one on each channel from the one after `home`
/// round to `home`, none a slot heartbeat, a relay's each with its timing
/// and a sleepy node's with none. Its other flags are the sender's, alike
/// on each.
/// On a clear band they go one after another, within [`BURST_CLEAR`].
fn check_burst(hbs: &[Sent], home: Channel, clear: bool) -> Vec<Sent> {
    let burst: Vec<Sent> = hbs.iter().filter(|b| b.ping).copied().collect();
    assert_eq!(burst.len(), CHANNELS as usize, "{hbs:?}");
    let mut on = home;
    for b in &burst {
        on = on.next();
        assert_eq!(b.channel, on, "{burst:?}");
        assert!(!b.slot, "{b:?}");
        assert_eq!(
            (b.sleepy, b.anchorless, b.carried),
            (burst[0].sleepy, burst[0].anchorless, burst[0].carried)
        );
        assert_eq!(b.preamble, MIN_PREAMBLE_SYMBOLS);
        let timing = match b.sleepy {
            true => {
                assert_eq!(b.timing, None, "{b:?}");
                0
            }
            false => {
                assert!(b.timing.is_some(), "{b:?}");
                TIMING_LEN
            }
        };
        assert_eq!(b.len, HEARTBEAT_LEN + timing, "no section");
    }
    if clear {
        let span = burst[CHANNELS as usize - 1].at.since(burst[0].at);
        assert!(span < BURST_CLEAR, "{span:?}");
    }
    burst
}

/// Relays A, B and C on channels 2, 5 and 9, a sleepy node S anchored
/// to A that heard B and C last long enough ago to have forgotten them,
/// and `extra` nodes in reach of all of them.
fn anchored_with(seed: u64, extra: Vec<(Node, bool)>) -> Harness<Node> {
    let (a, b, c, s) = (0, 1, 2, 3);
    let mut cores = vec![
        (Node::new(config(0.0, Some(2)), seed), true),
        (Node::new(config(400.0, Some(5)), seed + 1), true),
        (Node::new(config(-400.0, Some(9)), seed + 2), true),
        (Node::new(config(20.0, None), seed + 3), false),
    ];
    let n = cores.len() + extra.len();
    cores.extend(extra);
    let mut h = Harness::powered(cores);
    for (x, y) in [(a, b), (a, c), (b, c), (s, a)] {
        h.link(x, y);
    }
    for e in 4..n {
        for o in 0..e {
            h.link(e, o);
        }
    }
    h.set_rssi(a, s, -70);
    h.run_until(at(2000), |_| false);
    let aid = h.nodes[a].core.id();
    assert_eq!(h.nodes[s].core.anchor().map(|x| x.id), Some(aid));
    h.link(s, b);
    h.link(s, c);
    h
}

fn anchored(seed: u64) -> Harness<Node> {
    anchored_with(seed, Vec::new())
}

/// Walk node `r` off until it is carried.
fn carry(h: &mut Harness<Node>, r: usize) {
    let mut east = 100.0;
    while !h.nodes[r].core.carried() {
        h.command(
            r,
            Platform::Fix {
                position: pos(east),
            },
        );
        east += 10.0;
        h.run_for(secs(10));
    }
}

/// A sleepy node the button turns relay sends its burst at once, each
/// heartbeat telling its timing, its last on its home channel the one that
/// says the change; its first slot comes within an interval; and every
/// relay in reach answers it once on that channel, so that it knows them
/// all when the burst has run (spec "Heartbeat").
#[test]
fn the_button_turns_a_sleepy_node_relay_with_a_burst() {
    for seed in [1, 11, 21] {
        let (a, b, c, s) = (0, 1, 2, 3);
        let mut h = anchored(seed);
        let ids: Vec<NodeId> = [a, b, c].map(|i| h.nodes[i].core.id()).into();
        assert!(!knows(&h, s, ids[1]) && !knows(&h, s, ids[2]));
        let home = h.nodes[s].core.home();
        let t0 = h.now;
        turn(&mut h, s, By::Button);
        let all = |h: &Harness<Node>| ids.iter().all(|&id| knows(h, s, id));
        assert!(h.run_until(t0 + bound(), all), "seed {seed}");
        assert_eq!(h.nodes[s].core.relays_known(h.now), 3);
        h.run_until(t0 + secs(60), |_| false);
        let hbs = heartbeats(&h, s, t0);
        assert!(hbs[0].ping && hbs[0].at < t0 + secs(1), "at once: {hbs:?}");
        let burst = check_burst(&hbs, home, true);
        assert!(burst.iter().all(|b| !b.sleepy), "the change in each");
        assert_eq!(traced(&h, s, t0, Trace::BurstBegins), 1, "one burst begun");
        assert_eq!(traced(&h, s, t0, Trace::Burst), burst.len());
        let besides = hbs.iter().filter(|b| !b.ping && !b.slot).count();
        assert_eq!(besides, 0, "no heartbeat at the change: {hbs:?}");
        let sid = h.nodes[s].core.id();
        let first = hbs.iter().find(|b| b.slot).expect("its first slot");
        let t = heartbeat_interval(sid, &Config::default());
        assert!(
            first.at < t0 + t + heartbeat_lag(&Config::default()),
            "{hbs:?}"
        );
        for r in [a, b, c] {
            assert_eq!(traced(&h, r, t0, Trace::Answer), 1, "relay {r}");
            let on_home: Vec<_> = heartbeats(&h, r, t0)
                .into_iter()
                .filter(|x| x.at < t0 + bound() && x.channel == home && (!x.slot || x.promoted))
                .collect();
            assert_eq!(on_home.len(), 1, "relay {r} answers on its home");
            let answer = on_home[0];
            assert!(!answer.ping && answer.preamble == MIN_PREAMBLE_SYMBOLS);
            if !answer.promoted {
                assert_eq!(
                    answer.len,
                    HEARTBEAT_LEN + TIMING_LEN,
                    "no section, a timing"
                );
                assert!(answer.timing.is_some());
            }
        }
    }
}

/// Plugged in, a sleepy node is a relay at once with no burst: no ping
/// goes and nobody answers.
#[test]
fn plugging_in_sends_no_burst() {
    let s = 3;
    let mut h = anchored(5);
    let t0 = h.now;
    turn(&mut h, s, By::Power);
    h.run_until(t0 + secs(120), |_| false);
    let hbs = heartbeats(&h, s, t0);
    assert!(hbs.len() >= 2 && hbs.iter().all(|x| !x.ping && !x.sleepy));
    for r in 0..4 {
        assert_eq!(traced(&h, r, t0, Trace::Answer), 0, "node {r}");
        assert_eq!(traced(&h, r, t0, Trace::Burst), 0, "node {r}");
        assert_eq!(traced(&h, r, t0, Trace::BurstBegins), 0, "node {r}");
    }
}

/// Switched on by a reboot of its own on battery, so with no burst, and
/// turned relay by the button while it still listens for a relay, a node
/// is a relay in its first rotation and sends one whole burst, whenever
/// the button comes; its first rotation ends a rotation after its boot,
/// as a relay's.
#[test]
fn the_button_bursts_in_the_first_rotation() {
    let rotation = Config::default().numbers.boot_listen;
    for after in [3, 30, 200] {
        let (a, b, s) = (0, 1, 2);
        let restarted = Config {
            node: NodeFacts {
                own_reboot: true,
                ..config(20.0, None).node
            },
            ..config(20.0, None)
        };
        let mut h = Harness::powered(vec![
            (Node::new(config(0.0, Some(2)), 71), true),
            (Node::new(config(400.0, Some(5)), 72), true),
            (Node::new(restarted, 73), false),
        ]);
        h.link(a, b);
        h.start_at(s, at(1000));
        h.run_until(at(1000 + after), |_| false);
        assert!(
            h.nodes[s].core.sleepy() && h.nodes[s].core.booting(),
            "{after} s"
        );
        h.link(s, a);
        h.link(s, b);
        let t0 = h.now;
        turn(&mut h, s, By::Button);
        let ids = [a, b].map(|i| h.nodes[i].core.id());
        let all = |h: &Harness<Node>| ids.iter().all(|&id| knows(h, s, id));
        assert!(h.run_until(t0 + bound(), all), "{after} s");
        h.run_until(at(1000) + rotation + secs(60), |_| false);
        assert!(!h.nodes[s].core.booting(), "{after} s: a relay's rotation");
        let home = h.nodes[s].core.home();
        let hbs = heartbeats(&h, s, at(0));
        check_burst(&hbs, home, true);
    }
}

/// A sleepy node's beat under way when the button turns it, held by a
/// busy channel, goes as a heartbeat out of any slot, with its timing;
/// then the burst whole after it.
#[test]
fn a_beat_under_way_goes_out_of_the_slots() {
    let s = 3;
    let mut h = anchored(81);
    let home = h.nodes[s].core.home();
    h.jam(s, home);
    let checks = h.nodes[s].checks.len();
    assert!(h.run_until(h.now + secs(1200), |h| h.nodes[s].checks.len() > checks));
    let t0 = h.now;
    turn(&mut h, s, By::Button);
    h.unjam(s, home);
    h.run_until(t0 + secs(60), |_| false);
    let hbs = heartbeats(&h, s, t0);
    let burst = check_burst(&hbs, home, false);
    let under_way = hbs[0];
    assert!(
        !under_way.slot && !under_way.ping && under_way.timing.is_some(),
        "{hbs:?}"
    );
    assert_eq!(hbs[1].at, burst[0].at, "{hbs:?}");
}

/// A node that turns sleepy again in its burst ends it: no ping of it
/// after the heartbeat under way when it begins to leave. Sleepy, it begins
/// none of its own (spec "Sleepy nodes").
#[test]
fn turning_sleepy_ends_the_burst() {
    let s = 3;
    let mut h = anchored(41);
    let t0 = h.now;
    turn(&mut h, s, By::Button);
    h.run_until(t0 + Duration::from_millis(60), |_| false);
    h.command(s, Platform::ForceRole);
    let left = h.now;
    assert!(h.run_until(h.now + secs(60), |h| h.nodes[s].core.sleepy()));
    h.run_until(t0 + secs(120), |_| false);
    let hbs = heartbeats(&h, s, t0);
    let burst = hbs.iter().filter(|x| x.ping && !x.sleepy).count();
    assert!((1..CHANNELS as usize).contains(&burst), "{hbs:?}");
    let after = hbs
        .iter()
        .filter(|x| x.at > left && x.ping && !x.sleepy)
        .count();
    assert!(after <= 1, "the one under way: {hbs:?}");
    let asked = hbs.iter().filter(|x| x.ping && x.sleepy).count();
    assert_eq!(asked, 0, "{hbs:?}");
}

/// A carried relay answers no burst; a carried sleepy node the button
/// turns relay bursts as any other, its heartbeats with the carried flag.
#[test]
fn a_carried_relay_bursts_and_answers_none() {
    let (s, d, x) = (3, 4, 5);
    let mut h = anchored_with(
        51,
        vec![
            (Node::new(config(100.0, Some(11)), 55), true),
            (Node::new(config(-100.0, None), 56), true),
        ],
    );
    carry(&mut h, d);
    carry(&mut h, x);
    h.command(x, Platform::Power { external: false });
    assert!(h.nodes[x].core.sleepy(), "carried on battery");
    h.run_for(secs(600));
    assert!(!h.nodes[d].core.sleepy() && h.nodes[d].core.carried());
    let t0 = h.now;
    turn(&mut h, s, By::Button);
    h.run_until(t0 + secs(60), |_| false);
    assert_eq!(traced(&h, d, t0, Trace::Answer), 0, "carried");
    let home = h.nodes[s].core.home();
    check_burst(&heartbeats(&h, s, t0), home, true);
    let t1 = h.now;
    turn(&mut h, x, By::Button);
    assert!(h.nodes[x].core.carried());
    h.run_until(t1 + secs(60), |_| false);
    let home = h.nodes[x].core.home();
    let burst = check_burst(&heartbeats(&h, x, t1), home, true);
    assert!(burst.iter().all(|b| b.carried));
    assert_eq!(traced(&h, d, t1, Trace::Answer), 0);
}

/// A node in anchorless mode the button turns relay bursts with the
/// ordinary preamble, though its beats had the long one, and is answered.
#[test]
fn an_anchorless_node_turned_relay_bursts_with_the_ordinary_preamble() {
    let (a, s) = (0, 1);
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(4)), 61), true),
        (Node::new(config(20.0, None), 62), false),
    ]);
    h.run_until(at(1000), |_| false);
    assert!(h.nodes[s].core.in_anchorless_mode());
    let beats: Vec<_> = heartbeats(&h, s, Instant::ZERO)
        .into_iter()
        .filter(|b| !b.ping)
        .collect();
    assert!(!beats.is_empty() && beats.iter().all(|b| b.preamble > MIN_PREAMBLE_SYMBOLS));
    h.link(a, s);
    let t0 = h.now;
    turn(&mut h, s, By::Button);
    let aid = h.nodes[a].core.id();
    assert!(h.run_until(t0 + bound(), |h| knows(h, s, aid)));
    h.run_until(t0 + secs(60), |_| false);
    let hbs = heartbeats(&h, s, t0);
    let home = h.nodes[s].core.home();
    check_burst(&hbs, home, true);
    assert!(hbs.iter().all(|b| b.preamble == MIN_PREAMBLE_SYMBOLS));
    assert_eq!(traced(&h, a, t0, Trace::Answer), 1);
}

/// Relays switched on together with a first rotation shorter than the
/// time to their first heartbeat answer each other's bursts once each: an
/// answer has no ping flag, which would be answered in turn.
#[test]
fn an_answer_is_answered_by_no_one() {
    let short = Config {
        numbers: Numbers {
            boot_listen: secs(1),
            heartbeat_min: secs(5),
            ..config(0.0, Some(3)).numbers
        },
        ..config(0.0, Some(3))
    };
    let mut h = Harness::new(vec![
        Node::new(short, 91),
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(300.0),
                    ..short.node
                },
                ..short
            },
            92,
        ),
    ]);
    h.link(0, 1);
    h.run_until(at(120), |_| false);
    for i in [0, 1] {
        assert!(traced(&h, i, Instant::ZERO, Trace::Answer) <= 1, "node {i}");
        let pings = heartbeats(&h, i, Instant::ZERO)
            .into_iter()
            .filter(|x| x.ping);
        assert_eq!(pings.count(), CHANNELS as usize, "node {i}");
    }
}

/// On a band busy on some channels the burst still ends: the heartbeats
/// whose every check was busy are skipped, its last is on the home
/// channel, and between the checks of one that waits the sender listens on
/// its home channel, where an answer then comes (spec "Heartbeat").
#[test]
fn a_burst_on_a_busy_band_ends_with_its_home() {
    let (a, s) = (0, 1);
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(4)), 31), true),
        (Node::new(config(30.0, Some(7)), 32), true),
    ]);
    h.link(a, s);
    h.run_until(at(400), |_| false);
    let home = ch(7);
    // Busy where the burst begins, and part of the time on the home.
    for c in [8, 9, 10] {
        h.jam(s, ch(c));
    }
    h.jam_part(
        s,
        home,
        Duration::from_millis(30),
        Duration::from_millis(90),
    );
    let t0 = h.now;
    h.command(s, AppCommand::Scan);
    let aid = h.nodes[a].core.id();
    h.run_until(t0 + secs(30), |_| false);
    let hbs = heartbeats(&h, s, t0);
    let pings: Vec<_> = hbs.iter().filter(|b| b.ping).collect();
    assert!(pings.len() < CHANNELS as usize, "{pings:?}");
    assert!(pings
        .iter()
        .all(|b| ![8, 9, 10].contains(&b.channel.index())));
    assert_eq!(pings.last().unwrap().channel, home, "home last");
    assert!(knows(&h, s, aid));
    assert_eq!(traced(&h, a, t0, Trace::Answer), 1);
    // Every check of the burst was on its channel and came back home: no
    // other excursion between them.
    let last = pings.last().unwrap().at;
    let first = h.nodes[s]
        .checks
        .iter()
        .find(|(from, _, a, _)| *from >= t0 && matches!(a, Action::Lbt(_)))
        .unwrap()
        .0;
    let between: Vec<_> = h.nodes[s]
        .checks
        .iter()
        .filter(|(from, _, _, _)| *from >= first && *from <= last)
        .collect();
    assert!(
        between
            .iter()
            .all(|(_, _, a, _)| matches!(a, Action::Lbt(_))),
        "{between:?}"
    );
    assert!(h.nodes[s].core.next_wakeup().is_none_or(|t| t > h.now));
}

/// A relay's slot that comes due while its burst goes goes first, on time,
/// and the burst goes on after it (spec "Heartbeat": its slots go on).
#[test]
fn a_slot_due_in_a_burst_goes_on_time() {
    let s = 0;
    let mut h = Harness::powered(vec![(Node::new(config(0.0, Some(3)), 33), true)]);
    h.run_until(at(400), |_| false);
    let id = h.nodes[s].core.id();
    let t = heartbeat_interval(id, &Config::default());
    let last = heartbeats(&h, s, at(300))
        .into_iter()
        .rfind(|b| b.slot)
        .unwrap()
        .at;
    let slot = last + t;
    // A tenth of the 273 ms the burst takes before the slot.
    h.run_until(slot - Duration::from_millis(25), |_| false);
    let t0 = h.now;
    h.command(s, AppCommand::Scan);
    h.run_until(t0 + secs(20), |_| false);
    let hbs = heartbeats(&h, s, t0);
    let beat = hbs.iter().find(|b| b.slot).unwrap();
    // Behind the heartbeat of the burst under way at most: its check and
    // its air.
    let late = beat.at.since(slot);
    let one = bark_proto::radio::LBT_TIME
        + bark_proto::radio::TX_START
        + bark_proto::radio::time_on_air((HEARTBEAT_LEN + TIMING_LEN) as u8, MIN_PREAMBLE_SYMBOLS);
    assert!(beat.at >= slot && late < one, "{late:?} {one:?}");
    let pings_after = hbs.iter().filter(|b| b.ping && b.at > beat.at).count();
    assert!(pings_after > 0, "the burst goes on: {hbs:?}");
    check_burst(&hbs, ch(3), false);
}

/// While its burst runs a node begins no hand-over and no ask: a text and
/// a status asked for once its first heartbeat has gone go when the burst
/// has run; while its heartbeats go no sweep reading takes it off its home
/// (spec "Heartbeat").
#[test]
fn a_burst_holds_hand_overs_asks_and_sweeps() {
    let (a, s) = (0, 1);
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(4)), 35), true),
        (Node::new(config(300.0, Some(7)), 36), true),
    ]);
    h.link(a, s);
    h.run_until(at(400), |_| false);
    let t0 = h.now;
    h.command(s, AppCommand::Scan);
    let pinged = |h: &Harness<Node>| !heartbeats(h, s, t0).is_empty();
    assert!(h.run_until(t0 + secs(1), pinged));
    let dst_pos = h.nodes[a].core.config().node.position;
    let dst_id = h.nodes[a].core.id();
    h.command(
        s,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id,
            payload: b"after the burst",
            tag: 0,
        },
    );
    h.command(s, AppCommand::Ask { neighbour: dst_id });
    h.run_until(t0 + secs(20), |_| false);
    let hbs = heartbeats(&h, s, t0);
    let first = hbs[0].at;
    let last = hbs.iter().rfind(|b| b.ping).unwrap().at;
    let ends = last + burst_tail(&Config::default());
    let others: Vec<(Instant, Frame)> = h.nodes[s]
        .sent
        .iter()
        .filter(|(t, f)| {
            *t >= t0 && !matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_)))
        })
        .copied()
        .collect();
    let data = others
        .iter()
        .find(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .expect("the text goes");
    let ask = others
        .iter()
        .find(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Status(_))))
        .expect("the ask goes");
    assert!(
        data.0 >= ends && ask.0 >= ends,
        "{others:?} before {ends:?}"
    );
    let reads = h.nodes[s]
        .checks
        .iter()
        .filter(|(from, _, a, off)| {
            *from >= first && *from <= last && matches!(a, Action::Rssi(_)) && *off
        })
        .count();
    assert_eq!(reads, 0, "no sweep off its home");
}

/// A hand-over begun before a burst goes on through it: the burst begins
/// none, and holds an attempt back only while its heartbeats go
/// (spec "Heartbeat").
#[test]
fn a_hand_over_under_way_goes_on_through_a_burst() {
    let (a, s) = (0, 1);
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(4)), 37), true),
        (Node::new(config(300.0, Some(7)), 38), true),
    ]);
    h.link(a, s);
    h.run_until(at(400), |_| false);
    // Its first attempts are lost, so that it waits to retry as the burst
    // begins.
    let lost = std::rc::Rc::new(std::cell::Cell::new(0));
    let l = lost.clone();
    h.lose = Some(Box::new(move |_, from, _, b| {
        let data = from == 1 && matches!(Packet::decode(b), Ok(Packet::Data(_)));
        if data && l.get() < 1 {
            l.set(l.get() + 1);
            return true;
        }
        false
    }));
    let t0 = h.now;
    let dst_pos = h.nodes[a].core.config().node.position;
    let dst_id = h.nodes[a].core.id();
    h.command(
        s,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id,
            payload: b"through the burst",
            tag: 0,
        },
    );
    let sent_data = |h: &Harness<Node>| {
        h.nodes[s]
            .sent
            .iter()
            .filter(|(t, f)| *t >= t0 && matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
            .count()
    };
    assert!(h.run_until(t0 + secs(1), |h| sent_data(h) == 1));
    h.command(s, AppCommand::Scan);
    h.run_until(t0 + secs(20), |_| false);
    assert_eq!(lost.get(), 1);
    let hbs = heartbeats(&h, s, t0);
    let last = hbs.iter().rfind(|b| b.ping).unwrap().at;
    let ends = last + burst_tail(&Config::default());
    let retry = h.nodes[s]
        .sent
        .iter()
        .filter(|(t, f)| *t >= t0 && matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .nth(1)
        .expect("retried")
        .0;
    assert!(
        retry > last && retry < ends,
        "{retry:?}, last ping {last:?}"
    );
}

/// The app asks: a relay bursts at once and keeps its slots, and the
/// relays in reach answer, its sleepy node not; a sleepy node bursts in its
/// role, told sleepy, and listens until the answers are in; one
/// whose burst goes or runs does not burst again; a relay with no place
/// does not (spec "Heartbeat", "The neighbour map").
#[test]
fn the_app_begins_a_burst() {
    let (a, b, c, s) = (0, 1, 2, 3);
    let mut h = anchored(61);
    let id = h.nodes[a].core.id();
    let t = heartbeat_interval(id, &Config::default());
    let t0 = h.now;
    h.command(a, AppCommand::Scan);
    h.command(a, AppCommand::Scan);
    h.run_until(t0 + Duration::from_millis(100), |_| false);
    h.command(a, AppCommand::Scan);
    h.run_until(t0 + secs(2), |_| false);
    h.command(a, AppCommand::Scan);
    h.run_until(t0 + secs(60), |_| false);
    assert_eq!(
        traced(&h, s, t0, Trace::Answer),
        0,
        "a sleepy node answers none"
    );
    let hbs = heartbeats(&h, a, t0);
    check_burst(&hbs, ch(2), true);
    let slots: Vec<_> = heartbeats(&h, a, t0 - t.mul(2))
        .into_iter()
        .filter(|b| b.slot)
        .collect();
    for w in slots.windows(2) {
        let d = w[1].at.since(w[0].at);
        assert!(d + Duration::from_millis(5) >= t && d <= t + heartbeat_lag(&Config::default()));
    }
    for r in [b, c] {
        assert_eq!(traced(&h, r, t0, Trace::Answer), 1, "relay {r}");
    }
    // The sleepy node.
    let t1 = h.now;
    h.command(s, AppCommand::Scan);
    h.run_until(t1 + secs(10), |_| false);
    let home = h.nodes[s].core.home();
    let hbs = heartbeats(&h, s, t1);
    let burst = check_burst(&hbs, home, true);
    assert!(burst.iter().all(|x| x.sleepy && !x.anchorless));
    let last = burst[CHANNELS as usize - 1].at;
    let sniffed = h.nodes[s]
        .sniffed
        .iter()
        .any(|&(from, until)| until > t1 && from < last + burst_tail(&Config::default()));
    assert!(!sniffed, "it listens while the burst runs");
    for r in [a, b, c] {
        assert_eq!(traced(&h, r, t1, Trace::Answer), 1, "relay {r}");
    }
    // No place.
    let mut lost = Harness::powered(vec![(
        Node::new(
            Config {
                node: NodeFacts {
                    placed: false,
                    own_reboot: true,
                    ..config(0.0, None).node
                },
                ..config(0.0, None)
            },
            62,
        ),
        true,
    )]);
    lost.run_until(at(300), |_| false);
    lost.command(0, AppCommand::Scan);
    lost.run_until(at(400), |_| false);
    assert!(heartbeats(&lost, 0, Instant::ZERO).is_empty());
}

/// The app asks on a node in anchorless mode: its burst has the ordinary
/// preamble and the role anchorless, its beats before and after the long
/// preamble and the flag (spec "Heartbeat", "Packet formats").
#[test]
fn the_app_bursts_on_an_anchorless_node() {
    let s = 0;
    let mut h = Harness::powered(vec![(Node::new(config(0.0, None), 63), false)]);
    h.run_until(at(1000), |_| false);
    assert!(h.nodes[s].core.in_anchorless_mode());
    let t0 = h.now;
    h.command(s, AppCommand::Scan);
    h.run_until(t0 + secs(300), |_| false);
    let home = h.nodes[s].core.home();
    let burst = check_burst(&heartbeats(&h, s, t0), home, true);
    assert!(burst.iter().all(|b| b.sleepy && b.anchorless));
    let hbs = heartbeats(&h, s, Instant::ZERO);
    let beats: Vec<_> = hbs.iter().filter(|b| !b.ping).collect();
    assert!(beats.iter().any(|b| b.at > t0), "{hbs:?}");
    assert!(
        beats
            .iter()
            .all(|b| b.anchorless && b.preamble > MIN_PREAMBLE_SYMBOLS),
        "{beats:?}"
    );
}

/// The button while a burst runs ends it and begins another, whole, at
/// once; the heartbeat under way at the turn goes and counts for neither
/// (spec "Heartbeat": begun by the button, at once, ending one that runs).
#[test]
fn the_button_in_a_burst_ends_it_and_begins_another() {
    let s = 3;
    let mut h = anchored(43);
    let home = h.nodes[s].core.home();
    let t0 = h.now;
    h.command(s, AppCommand::Scan);
    h.run_until(t0 + Duration::from_millis(60), |_| false);
    let before = heartbeats(&h, s, t0).iter().filter(|b| b.ping).count();
    assert!(before > 0 && before < CHANNELS as usize, "{before}");
    let turned = h.now;
    turn(&mut h, s, By::Button);
    h.run_until(turned + secs(30), |_| false);
    let after: Vec<Sent> = heartbeats(&h, s, turned)
        .into_iter()
        .filter(|b| b.ping)
        .collect();
    let whole_or_one_more = CHANNELS as usize..=CHANNELS as usize + 1;
    assert!(whole_or_one_more.contains(&after.len()), "{after:?}");
    let whole = &after[after.len() - CHANNELS as usize..];
    check_burst(whole, home, true);
    assert!(whole.iter().all(|b| !b.sleepy));
}

/// A relay that hears a neighbour's burst keeps its slots, which each of
/// the burst's heartbeats tells, and the neighbour's next slot heartbeat
/// comes when they say (spec "Heartbeat").
#[test]
fn a_relay_keeps_a_neighbour_s_slots_through_its_burst() {
    let (a, b) = (0, 1);
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(4)), 65), true),
        (Node::new(config(100.0, Some(4)), 66), true),
    ]);
    h.link(a, b);
    h.run_until(at(400), |_| false);
    let bid = h.nodes[b].core.id();
    let entry = |h: &Harness<Node>| *h.nodes[a].core.neighbours().find(|n| n.id == bid).unwrap();
    assert!(entry(&h).slotted());
    let t0 = h.now;
    h.command(b, AppCommand::Scan);
    let pinged = |h: &Harness<Node>| {
        h.nodes[a].received.iter().any(|(t, f)| {
            *t > t0 && matches!(Packet::decode(f), Ok(Packet::Heartbeat(hb)) if hb.ping)
        })
    };
    assert!(h.run_until(t0 + secs(1), pinged));
    let told = entry(&h);
    assert!(told.slotted());
    let slot_heard = |h: &Harness<Node>| {
        h.nodes[a]
            .received
            .iter()
            .find_map(|(t, f)| match Packet::decode(f) {
                Ok(Packet::Heartbeat(hb)) if *t > t0 && hb.on_time_slot() => Some(*t),
                _ => None,
            })
    };
    // Its next slot heartbeat on this channel comes within a rotation, as
    // the burst told.
    let rotation = Config::default().numbers.boot_listen;
    assert!(h.run_until(t0 + rotation + secs(1), |h| slot_heard(h).is_some()));
    let heard = entry(&h);
    assert!(heard.slotted());
    // The slot heard is one of those told: whole intervals on, a channel
    // an interval, within the timing's unit and the slot's start.
    let every = heartbeat_interval(bid, &Config::default()).as_micros();
    let d = heard.beat_at.since(told.beat_at).as_micros();
    let k = (d + every / 2) / every;
    assert!(d.abs_diff(k * every) < 25_000, "{d} us, {k} intervals");
    let on = (u64::from(told.beat_on.index()) + k) % u64::from(CHANNELS);
    assert_eq!(u64::from(heard.beat_on.index()), on);
}

/// A relay answers one ping a heartbeat interval at most: five relays in
/// its reach ask together, and it answers one; asked again an interval
/// later, it answers again (spec "Heartbeat", answers).
#[test]
fn a_relay_answers_one_ping_an_interval() {
    let r = 0;
    let mut cores = vec![(Node::new(config(0.0, Some(0)), 41), true)];
    for k in 1..6u64 {
        cores.push((
            Node::new(config(100.0 * k as f64, Some(k as u8)), 41 + k),
            true,
        ));
    }
    let mut h = Harness::powered(cores);
    for k in 1..6 {
        h.link(r, k);
    }
    h.run_until(at(400), |_| false);
    let t0 = h.now;
    for k in 1..6 {
        h.command(k, AppCommand::Scan);
    }
    h.run_until(t0 + secs(4), |_| false);
    assert_eq!(traced(&h, r, t0, Trace::Answer), 1);
    let answered = (1..6)
        .filter(|&k| knows(&h, k, h.nodes[r].core.id()))
        .count();
    assert!(answered >= 1);
    let t = heartbeat_interval(h.nodes[r].core.id(), &Config::default());
    h.run_until(t0 + t + secs(1), |_| false);
    let t1 = h.now;
    h.command(1, AppCommand::Scan);
    h.run_until(t1 + secs(4), |_| false);
    assert_eq!(traced(&h, r, t1, Trace::Answer), 1);
}

/// A relay with 64 relays in reach, a full neighbour table, bursts: their
/// answers, 922 ms of airtime in the 2 600 ms of the window, mostly reach
/// it, and every one is in by the burst's end (spec "Heartbeat").
#[test]
fn sixty_four_relays_answer_a_burst() {
    let n = 64;
    let mut cores = vec![(Node::new(config(0.0, Some(6)), 1000), true)];
    for k in 0..n {
        let east = 50.0 + 10.0 * k as f64;
        cores.push((
            Node::new(config(east, Some((k % 13) as u8)), 1001 + k),
            true,
        ));
    }
    let mut h = Harness::powered(cores);
    for k in 1..=n as usize {
        h.link(0, k);
        for o in 1..k {
            h.link(o, k);
        }
    }
    h.run_until(at(400), |_| false);
    let t0 = h.now;
    // As it sees them now, its table is full: those it hears anew are the
    // answers.
    let before = h.nodes[0].core.neighbours().count();
    h.command(0, AppCommand::Scan);
    let (_, to) = ANSWER_WINDOW;
    let all_in = t0 + bound();
    h.run_until(all_in + secs(5), |_| false);
    let answers: usize = (1..=n as usize)
        .map(|k| traced(&h, k, t0, Trace::Answer))
        .sum();
    let heard = h.nodes[0]
        .received
        .iter()
        .filter(|(t, b)| {
            *t > t0
                && matches!(Packet::decode(b), Ok(Packet::Heartbeat(hb)) if !hb.on_time_slot() && !hb.ping)
        })
        .count();
    // A relay off its home, on a sweep's reading or its own heartbeat,
    // misses the ping.
    let pinged = (1..=n as usize)
        .filter(|&k| {
            h.nodes[k].received.iter().any(|(t, b)| {
                *t > t0 && matches!(Packet::decode(b), Ok(Packet::Heartbeat(hb)) if hb.ping)
            })
        })
        .count();
    // An answer whose every check found the channel busy is skipped, as any
    // heartbeat.
    let home = h.nodes[0].core.home();
    let skipped: usize = (1..=n as usize)
        .map(|k| {
            h.nodes[k]
                .traces
                .iter()
                .filter(|(t, x)| {
                    *t > t0 && matches!(x, Trace::HeartbeatSkipped { channel, slot: false, .. } if *channel == home)
                })
                .count()
        })
        .sum();
    println!(
        "64 relays: {before} in the table before, {pinged} heard the ping, {answers} \
         answered, {skipped} skipped for a busy channel, {heard} answers heard within {to:?}"
    );
    assert_eq!(answers + skipped, pinged);
    assert!(pinged >= 56, "{pinged}");
    assert!(heard * 2 >= answers, "{heard} of {answers}");
    let late = (1..=n as usize)
        .flat_map(|k| heartbeats(&h, k, t0))
        .filter(|b| !b.slot && b.at > all_in)
        .count();
    assert_eq!(late, 0);
}

/// A sleepy node's burst adds it to no relay's neighbour table or heard
/// table: the relays in reach that did not know it answer and keep nothing
/// of it, so none becomes its holder; its anchor, which knows it, has its
/// entries refreshed, the heard table's by the last heartbeat, on the
/// node's home, a beat (spec "Neighbour table", "Beats").
#[test]
fn a_sleepy_node_s_burst_adds_it_nowhere() {
    let (a, b, c, s) = (0, 1, 2, 3);
    let mut h = anchored(67);
    let sid = h.nodes[s].core.id();
    let heard_at =
        |h: &Harness<Node>, r: usize| h.nodes[r].core.heard_nodes().get(sid).map(|n| n.last_heard);
    let before = heard_at(&h, a).expect("its holder hears it beat");
    let t0 = h.now;
    h.command(s, AppCommand::Scan);
    h.run_until(t0 + bound(), |_| false);
    let ids = [a, b, c].map(|r| h.nodes[r].core.id());
    assert!(ids.iter().all(|&id| knows(&h, s, id)), "all answered");
    for r in [b, c] {
        assert_eq!(traced(&h, r, t0, Trace::Answer), 1, "relay {r}");
        assert!(!knows(&h, r, sid), "relay {r}");
        assert!(heard_at(&h, r).is_none(), "relay {r}");
    }
    let entry = h.nodes[a].core.neighbours().find(|n| n.id == sid).unwrap();
    assert!(entry.last_heard > t0);
    assert!(heard_at(&h, a).unwrap() > before.max(t0));
}

/// When node `i` moved its home from `from` on, if it did.
fn moved_at(h: &Harness<Node>, i: usize, from: Instant) -> Option<Instant> {
    h.nodes[i]
        .traces
        .iter()
        .find(|(t, x)| *t >= from && matches!(x, Trace::HomeChannelMoved { .. }))
        .map(|(t, _)| *t)
}

/// When the burst node `i` began at `from` or after has run.
fn burst_ends(h: &Harness<Node>, i: usize, from: Instant) -> Instant {
    let last = heartbeats(h, i, from)
        .into_iter()
        .rfind(|b| b.ping)
        .expect("a burst")
        .at;
    last + burst_tail(&Config::default())
}

/// A relay whose home is busy at the end of its first rotation chooses a
/// quieter one, but not while its burst runs: the move waits until the
/// burst has run, and its answers came to the home it named
/// (spec "Heartbeat", "Channel at boot").
#[test]
fn the_first_rotation_moves_no_home_while_a_burst_runs() {
    let (a, b) = (0, 1);
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(4)), 101), true),
        (Node::new(config(300.0, None), 102), true),
    ]);
    h.link(a, b);
    h.run_until(at(1), |_| false);
    let home = h.nodes[b].core.home();
    h.jam(b, home);
    let ends = Instant::ZERO + Config::default().numbers.boot_listen;
    h.run_until(ends - Duration::from_millis(500), |_| false);
    assert_eq!(moved_at(&h, b, Instant::ZERO), None);
    let t0 = h.now;
    h.command(b, AppCommand::Scan);
    h.run_until(ends + secs(10), |_| false);
    let ran = burst_ends(&h, b, t0);
    let moved = moved_at(&h, b, t0).expect("it moves");
    assert!(
        moved >= ran && moved < ran + secs(1),
        "{moved:?}, ran {ran:?}"
    );
    assert_eq!(traced(&h, a, t0, Trace::Answer), 1);
    let aid = h.nodes[a].core.id();
    assert!(knows(&h, b, aid));
}

/// A relay on a busy home whose move falls due while its burst runs moves
/// when the burst has run (spec "Heartbeat", "Channel moves"); a sleepy
/// node of it that hears the move told while its own burst runs
/// follows once that has run.
#[test]
fn a_move_waits_for_the_burst() {
    let (a, s) = (0, 1);
    let setup = || {
        let mut h = Harness::powered(vec![
            (Node::new(config(0.0, None), 111), true),
            (Node::new(config(20.0, None), 112), false),
        ]);
        h.link(a, s);
        h.run_until(at(1000), |_| false);
        let aid = h.nodes[a].core.id();
        assert_eq!(h.nodes[s].core.anchor().map(|x| x.id), Some(aid));
        let home = h.nodes[a].core.home();
        h.jam_part(
            a,
            home,
            Duration::from_millis(32),
            Duration::from_millis(107),
        );
        h
    };
    let c = Config::default();
    let limit =
        |h: &Harness<Node>| h.now + c.numbers.move_dwell + c.numbers.move_wait_max + secs(300);
    // Unhindered, the relay moves at `t`.
    let mut first = setup();
    let t0 = first.now;
    let to = limit(&first);
    assert!(first.run_until(to, |h| moved_at(h, a, t0).is_some()));
    let t = moved_at(&first, a, t0).unwrap();
    // The relay bursts just before.
    let mut h = setup();
    h.run_until(t - Duration::from_millis(100), |_| false);
    assert_eq!(moved_at(&h, a, t0), None);
    let t1 = h.now;
    h.command(a, AppCommand::Scan);
    h.run_until(t + secs(10), |_| false);
    let ran = burst_ends(&h, a, t1);
    let moved = moved_at(&h, a, t1).expect("it moves");
    assert!(
        moved >= ran && moved < ran + secs(1),
        "{moved:?}, ran {ran:?}"
    );
    // The sleepy node bursts just before the move, which it hears
    // told as its burst runs.
    let mut h = setup();
    h.run_until(t - secs(1), |_| false);
    let t2 = h.now;
    h.command(s, AppCommand::Scan);
    h.run_until(t + secs(30), |_| false);
    assert!(moved_at(&h, a, t2).is_some_and(|m| m < t + secs(1)));
    let ran = burst_ends(&h, s, t2);
    let followed = moved_at(&h, s, t2).expect("it follows");
    assert!(followed >= ran, "{followed:?}, ran {ran:?}");
    assert_eq!(h.nodes[s].core.home(), h.nodes[a].core.home());
    let aid = h.nodes[a].core.id();
    assert_eq!(h.nodes[s].core.anchor().map(|x| x.id), Some(aid));
}

/// While its burst's heartbeats go, held up on a busy band, a node answers
/// a neighbour's ask for its status at once, as it sends ACKs: only those
/// go besides the burst (spec "Heartbeat", "Neighbour status").
#[test]
fn an_ask_is_answered_while_the_burst_goes() {
    let (a, s) = (0, 1);
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(4)), 39), true),
        (Node::new(config(30.0, Some(7)), 40), true),
    ]);
    h.link(a, s);
    h.run_until(at(400), |_| false);
    // Busy where the burst begins: each of those heartbeats waits its
    // checks out, and the burst goes for seconds.
    for c in [8, 9, 10, 11, 12] {
        h.jam(s, ch(c));
    }
    let t0 = h.now;
    h.command(s, AppCommand::Scan);
    h.run_until(t0 + Duration::from_millis(300), |_| false);
    let sid = h.nodes[s].core.id();
    h.command(a, AppCommand::Ask { neighbour: sid });
    h.run_until(t0 + secs(20), |_| false);
    let last = heartbeats(&h, s, t0)
        .into_iter()
        .rfind(|b| b.ping)
        .expect("a burst")
        .at;
    let told = h.nodes[s]
        .sent
        .iter()
        .find(|(t, f)| *t >= t0 && matches!(Packet::decode(f.payload()), Ok(Packet::Status(_))))
        .expect("it answers")
        .0;
    assert!(told < last, "told {told:?}, last ping {last:?}");
    let asked = h.nodes[a].app.iter().any(|(t, e)| {
        *t >= t0 && matches!(e, bark_proto::AppEvent::Status { from, .. } if *from == sid)
    });
    assert!(asked);
}

/// The button turns a sleepy node with no place relay: one that beat to
/// its anchor with the anchor's short position, it has no position to send
/// as a relay, and begins no burst, then or once it has a place, which its
/// first heartbeat follows, a slot (spec "Heartbeat", "Position").
#[test]
fn the_button_on_a_node_with_no_place_begins_no_burst() {
    let (a, s) = (0, 1);
    let lost = Config {
        node: NodeFacts {
            placed: false,
            own_reboot: true,
            ..config(20.0, None).node
        },
        ..config(20.0, None)
    };
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(2)), 121), true),
        (Node::new(lost, 122), false),
    ]);
    h.link(a, s);
    h.run_until(at(600), |_| false);
    assert!(h.nodes[s].core.sleepy());
    assert!(!heartbeats(&h, s, Instant::ZERO).is_empty(), "beats");
    turn(&mut h, s, By::Button);
    let turned = h.now;
    h.run_until(at(700), |_| false);
    assert!(heartbeats(&h, s, turned).is_empty(), "no place");
    h.command(
        s,
        AppCommand::SetPosition {
            position: pos(20.0),
        },
    );
    h.run_until(at(800), |_| false);
    let hbs = heartbeats(&h, s, at(700));
    assert!(!hbs.is_empty() && hbs.iter().all(|b| !b.ping), "{hbs:?}");
    assert!(hbs.iter().any(|b| b.slot));
    assert_eq!(traced(&h, a, at(600), Trace::Answer), 0);
}

/// A sleepy node with no place, which bursts with its anchor's short
/// position, plugged in while a heartbeat of its burst checks its channel
/// is a relay with no position to send: the burst ends at the turn, the
/// heartbeat under way is given up, and nothing goes until it has a place;
/// every frame it hands the radio is whole (spec "Heartbeat", "Position").
#[test]
fn plugged_in_in_a_burst_with_no_place_sends_nothing() {
    let (a, s) = (0, 1);
    let lost = Config {
        node: NodeFacts {
            placed: false,
            own_reboot: true,
            ..config(20.0, None).node
        },
        ..config(20.0, None)
    };
    let mut h = Harness::powered(vec![
        (Node::new(config(0.0, Some(2)), 121), true),
        (Node::new(lost, 122), false),
    ]);
    h.link(a, s);
    h.run_until(at(600), |_| false);
    assert!(h.nodes[s].core.anchor().is_some());
    let t0 = h.now;
    h.command(s, AppCommand::Scan);
    let pinged = |h: &Harness<Node>| heartbeats(h, s, t0).iter().any(|b| b.ping);
    assert!(h.run_until(t0 + secs(5), pinged), "its burst");
    // The next heartbeat of the burst checks its channel.
    let checking = |h: &Harness<Node>| {
        h.nodes[s]
            .checks
            .last()
            .is_some_and(|(_, end, a, _)| matches!(a, bark_proto::Action::Lbt(_)) && *end > h.now)
    };
    assert!(h.run_until(h.now + secs(1), checking), "a check under way");
    turn(&mut h, s, By::Power);
    let turned = h.now;
    h.run_until(turned + secs(60), |_| false);
    assert!(
        h.nodes[s].sent.iter().all(|(_, f)| f.len > 0),
        "an empty frame"
    );
    let after = heartbeats(&h, s, turned);
    assert!(after.is_empty(), "no place: {after:?}");
    assert!(!h.nodes[s].core.burst_runs(h.now), "the burst ended");
}
