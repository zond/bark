//! Sleepy nodes (spec "Sleepy nodes"): their home and beat, delivery to
//! them on the beat, their place in routing where nothing else is, and sleepy
//! nodes on their own.

mod common;

use bark_proto::node::{NodeFacts, Numbers, Switches};
use bark_proto::radio::MIN_PREAMBLE_SYMBOLS;
use bark_proto::sniff::{anchorless_beat_period, LONG_PREAMBLE_SYMBOLS};
use bark_proto::tables::heard::{beat_period, HeardParams};
use bark_proto::wire::HeartbeatRole;
use bark_proto::wire::{Data, Packet};
use bark_proto::{
    AppCommand, AppEvent, Config, DropReason, Duration, Instant, MsgId, Node, NodeId, Position,
    Trace, UpdateStore, Why,
};
use common::{secs, Harness};

/// A position `east`, `north` metres from a point in Kyiv.
fn pos(east: f64, north: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(
        lat + north / m_per_deg,
        lon + east / (m_per_deg * lat.to_radians().cos()),
    )
}

/// A node at `east`, sleepy, on battery, or not, and whether it is on
/// external power. The first rotation is a full rotation in the design
/// (spec "Channel at boot"); a short one keeps the tests quick, except for
/// a sleepy node, which chooses its anchor at its end.
fn node(east: f64, sleepy: bool, seed: u64) -> (Node, bool) {
    node_with(east, sleepy, seed, Config::default())
}

fn node_with(east: f64, sleepy: bool, seed: u64, config: Config) -> (Node, bool) {
    let boot_listen = if sleepy {
        config.numbers.boot_listen
    } else {
        secs(5)
    };
    let config = Config {
        node: NodeFacts {
            position: pos(east, 0.0),
            ..config.node
        },
        numbers: Numbers {
            boot_listen,
            ..config.numbers
        },
        ..config
    };
    (Node::new(config, seed), !sleepy)
}

fn at(s: u64) -> Instant {
    Instant::ZERO + secs(s)
}

/// The heartbeats node `i` sent: when, and the frame's channel.
fn beats(h: &Harness<Node>, i: usize) -> Vec<(Instant, bark_proto::Channel, bool)> {
    h.nodes[i]
        .sent
        .iter()
        .filter_map(|(t, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Heartbeat(hb)) => Some((*t, f.channel, hb.sleepy())),
            _ => None,
        })
        .collect()
}

fn delivered_at(h: &Harness<Node>, i: usize, id: MsgId) -> Option<Instant> {
    h.nodes[i].app.iter().find_map(|(t, e)| match e {
        AppEvent::Message { msg_id, .. } if *msg_id == id => Some(*t),
        _ => None,
    })
}

/// Node `from`'s application sends `text` to node `to` at the address `to`
/// has now (spec "Addresses").
fn send(h: &mut Harness<Node>, from: usize, to: usize, text: &[u8]) -> MsgId {
    let dst_id = h.nodes[to].core.id();
    let dst_pos = h.nodes[to].core.address().expect("an address");
    h.command(
        from,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id,
            payload: text,
            tag: 0,
        },
    );
    MsgId::of(dst_pos, dst_id, text)
}

/// A sleepy node takes the strongest node that is not sleepy as its
/// anchor, listens on its home and beats there only, with the sleepy
/// type: twice close together after it chooses, then at a random time in
/// the second half of each beat period. Its address is its anchor's
/// position.
#[test]
fn a_sleepy_node_beats_on_its_anchor_s_channel_slowly() {
    let (strong, weak, s) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, false, 1),
        node(300.0, false, 2),
        node(50.0, true, 3),
    ]);
    h.link(strong, s);
    h.link(weak, s);
    h.set_rssi(strong, s, -85);
    h.set_rssi(weak, s, -100);
    // The sleepy node boots once the others have chosen their homes.
    h.start_at(s, at(10));
    h.run_until(at(2000), |_| false);
    let sleepy = &h.nodes[s].core;
    let anchor = sleepy.anchor().expect("an anchor");
    assert_eq!(anchor.id, h.nodes[strong].core.id());
    assert_eq!(
        sleepy.address(),
        Some(h.nodes[strong].core.config().node.position)
    );
    let home = h.nodes[strong].core.home();
    assert_eq!(h.resting(s), Some(home));
    // From its last choice on, which it says with a beat at once and one
    // within a heartbeat interval: before it, it beats where it boots and
    // to its first anchor.
    let all = beats(&h, s);
    let quick = Config::default().numbers.heartbeat_max + secs(1);
    let chose = (0..all.len() - 1)
        .rev()
        .find(|&k| all[k + 1].0.since(all[k].0) <= quick)
        .map(|k| all[k].0)
        .unwrap();
    let b: Vec<_> = all.into_iter().filter(|b| b.0 >= chose).collect();
    assert!(b.len() >= 6, "{} beats", b.len());
    assert!(b.iter().all(|&(_, c, sleepy)| c == home && sleepy));
    let c = Config::default();
    let gap = |k: usize| b[k + 1].0.since(b[k].0);
    assert!(gap(0) >= c.numbers.heartbeat_min && gap(0) <= c.numbers.heartbeat_max + secs(1));
    let period = beat_period(c.numbers.delivery_ttl);
    for k in 1..b.len() - 1 {
        assert!(
            gap(k) >= period.div(2) && gap(k) <= period + secs(1),
            "beat {k}: {:?}",
            gap(k)
        );
    }
}

/// A sleepy node takes the first relay it hears as its anchor, at once,
/// and a rotation later the strongest it heard, a little stronger being
/// enough; after that a little stronger is not (spec "Relay choice").
#[test]
fn a_sleepy_node_anchors_at_the_first_relay_and_then_takes_the_strongest() {
    for late in [false, true] {
        let (weak, strong, s) = (0, 1, 2);
        let mut h = Harness::powered(vec![
            node(0.0, false, 4),
            node(300.0, false, 5),
            node(50.0, true, 6),
        ]);
        h.link(weak, s);
        h.set_rssi(weak, s, -100);
        h.set_rssi(strong, s, -97);
        h.start_at(s, at(10));
        let anchored = |h: &Harness<Node>| h.nodes[s].core.anchor().is_some();
        // The weak relay's heartbeat visits the node's channel within a
        // rotation of the node's start.
        let rotation = Config::default()
            .numbers
            .heartbeat_max
            .mul(bark_proto::radio::CHANNELS.into());
        assert!(h.run_until(at(10) + rotation + secs(1), anchored));
        let first = h.now;
        let id_of = |h: &Harness<Node>, i: usize| h.nodes[i].core.id();
        assert_eq!(
            h.nodes[s].core.anchor().map(|a| a.id),
            Some(id_of(&h, weak))
        );
        if late {
            h.run_until(first + rotation + secs(10), |_| false);
        }
        h.link(strong, s);
        h.run_until(first + rotation.mul(3), |_| false);
        let expected = if late { weak } else { strong };
        assert_eq!(
            h.nodes[s].core.anchor().map(|a| a.id),
            Some(id_of(&h, expected)),
            "strong linked late: {late}"
        );
    }
}

/// A message for a sleepy node waits at its holder, the owner of its
/// address, and goes to it at once with the long preamble while the
/// holder's bucket has room beyond what it has to send; it would otherwise
/// wait for the node's beat (`relay/delivery.rs`). With `sleepy_listens`
/// the node listens all the time and the holder sends it at once with the
/// short preamble. The wait is the delivery queue's and does not count
/// against the message's time left: the DATA carries the time it arrived
/// with.
#[test]
fn a_message_for_a_sleepy_node_goes_at_once_with_the_long_preamble() {
    for listens in [false, true] {
        let (r, s) = (0, 1);
        let config = Config {
            switches: Switches {
                sleepy_listens: listens,
                ..Switches::DEFAULT
            },
            ..Config::default()
        };
        let mut h = Harness::powered(vec![
            node_with(0.0, false, 11, config),
            node_with(50.0, true, 12, config),
        ]);
        h.link(r, s);
        h.start_at(s, at(10));
        h.run_until(at(1000), |_| false);
        assert!(h.nodes[s].core.anchor().is_some());
        // Past the window of the sleepy node's last beat.
        let last = beats(&h, s).last().unwrap().0;
        let window = HeardParams::from_config(&Config::default()).awake;
        let quiet = last + window + secs(1);
        if quiet > h.now {
            h.run_until(quiet, |_| false);
        }
        let sent_at = h.now;
        let id = send(&mut h, r, s, b"wake up");
        assert!(h.run_until(sent_at + secs(400), |h| delivered_at(h, s, id).is_some()));
        let got = delivered_at(&h, s, id).unwrap();
        assert!(got.since(sent_at) < secs(1), "{:?}", got.since(sent_at));
        let sid = h.nodes[s].core.id();
        let preambles: Vec<_> = h.nodes[r]
            .sent
            .iter()
            .filter(|(_, f)| {
                matches!(Packet::decode(f.payload()), Ok(Packet::Data(d)) if d.dst_hop == sid)
            })
            .map(|(_, f)| f.preamble_symbols)
            .collect();
        let want = if listens {
            bark_proto::radio::MIN_PREAMBLE_SYMBOLS
        } else {
            LONG_PREAMBLE_SYMBOLS
        };
        assert_eq!(preambles, [want]);
        h.run_for(secs(1));
        assert!(h.nodes[r].traces.iter().any(|(_, t)| matches!(
            *t,
            Trace::Delivered { msg_id, node, .. } if msg_id == id && node == h.nodes[s].core.id()
        )));
    }
}

/// A sleepy node with an anchor is a next hop only as a last resort: O
/// hands a message for D to A, though S is nearer D, and once A has gone
/// from its table it hands the next to S, with the long preamble, and S
/// forwards it at once to D with the short one. S's beats put it in O's
/// neighbour table, marked sleepy, and in O's heard table
/// (spec "Neighbour table", "Next hop"). All share one channel, so O hears
/// S's beats.
///
/// ```text
///   O ---- A ---- D
///    \          /
///     ---- S ---
/// ```
#[test]
fn a_sleepy_node_is_a_last_resort() {
    let (o, a, s, d) = (0, 1, 2, 3);
    let one = Config {
        switches: Switches {
            home_override: bark_proto::Channel::new(4),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::powered(vec![
        node_with(0.0, false, 21, one),
        node_with(400.0, false, 22, one),
        node(500.0, true, 23),
        node_with(800.0, false, 24, one),
    ]);
    for (x, y) in [(o, a), (a, d), (o, s), (s, d)] {
        h.link(x, y);
    }
    h.run_until(at(700), |_| false);
    assert!(h.nodes[s].core.anchor().is_some());
    let sid = h.nodes[s].core.id();
    let entry = h.nodes[o].core.neighbours().find(|n| n.id == sid).copied();
    assert!(
        entry.is_some_and(|n| n.sleepy() && n.last_resort()),
        "{entry:?}"
    );
    assert!(h.nodes[o].core.heard_nodes().get(sid).is_some());
    let forwarded = |h: &Harness<Node>, id: MsgId| {
        h.nodes[o].traces.iter().find_map(|(_, t)| match t {
            Trace::Forwarded { msg_id, to, .. } if *msg_id == id => Some(*to),
            _ => None,
        })
    };
    let id = send(&mut h, o, d, b"via A");
    assert!(h.run_until(h.now + secs(10), |h| delivered_at(h, d, id).is_some()));
    assert_eq!(forwarded(&h, id), Some(h.nodes[a].core.id()));
    h.kill(a);
    // Once A has expired at O (spec "Neighbour table": 390 s), and while S
    // is still in O's table from its last beat.
    h.run_for(secs(400));
    let id = send(&mut h, o, d, b"via S");
    assert!(h.run_until(h.now + secs(10), |h| delivered_at(h, d, id).is_some()));
    assert_eq!(forwarded(&h, id), Some(sid));
    let data = |i: usize, to: NodeId| {
        h.nodes[i]
            .sent
            .iter()
            .filter(move |(_, f)| {
                matches!(Packet::decode(f.payload()), Ok(Packet::Data(x)) if x.dst_hop == to)
            })
            .map(|(_, f)| f.preamble_symbols)
            .collect::<Vec<_>>()
    };
    assert_eq!(data(o, sid), [LONG_PREAMBLE_SYMBOLS]);
    let did = h.nodes[d].core.id();
    assert_eq!(data(s, did), [bark_proto::radio::MIN_PREAMBLE_SYMBOLS]);
}

/// Sleepy nodes that hear no other kind route among themselves: S1
/// reaches S3 through S2. Without an anchor each beats with the
/// role anchorless and the long preamble, at most a beat period and a half
/// apart and on the next channel each time, and receives duty-cycled in
/// between; every DATA to one has the long preamble
/// (spec "Sleepy nodes alone").
#[test]
fn sleepy_nodes_alone_meet_and_route() {
    let mut h = Harness::powered(vec![
        node(0.0, true, 31),
        node(400.0, true, 32),
        node(800.0, true, 33),
    ]);
    h.link(0, 1);
    h.link(1, 2);
    // Two rotations of their beats, by when each has heard the other's.
    let rotation = anchorless_beat_period(Config::default().numbers.delivery_ttl)
        .mul(bark_proto::radio::CHANNELS as u64);
    h.run_until(at(195) + rotation.mul(2), |_| false);
    assert_eq!(
        h.nodes[2].core.address(),
        Some(pos(800.0, 0.0)),
        "its own position"
    );
    assert!(h.nodes[1].core.anchor().is_none());
    assert!(h.nodes[1].core.in_anchorless_mode());
    let b: Vec<_> = beats(&h, 1)
        .into_iter()
        .filter(|b| b.0 >= at(400))
        .collect();
    assert!(b.iter().all(|&(_, _, sleepy)| sleepy));
    let long = |f: &bark_proto::Frame| f.preamble_symbols == LONG_PREAMBLE_SYMBOLS;
    let anchorless = h.nodes[1]
        .sent
        .iter()
        .all(|(_, f)| match Packet::decode(f.payload()) {
            // Its burst at boot, which nobody answered, with no anchor and
            // the ordinary preamble.
            Ok(Packet::Heartbeat(hb)) if hb.ping => hb.anchorless() && !long(f),
            Ok(Packet::Heartbeat(hb)) => hb.anchorless() && long(f),
            _ => true,
        });
    assert!(anchorless);
    // Each has the others in its neighbour table, sleepy and anchorless,
    // and keeps no heard table.
    let n = h.nodes[1]
        .core
        .neighbours()
        .filter(|n| n.anchorless())
        .count();
    assert_eq!(n, 2);
    assert!(h.nodes[1].core.heard_nodes().is_empty());
    let longest = anchorless_beat_period(Config::default().numbers.delivery_ttl)
        .mul(3)
        .div(2)
        + secs(1);
    assert!(b.windows(2).all(|w| w[1].0.since(w[0].0) <= longest));
    assert!(b.windows(2).all(|w| w[1].1 == w[0].1.next()));
    // Its radio receives duty-cycled nearly all the time.
    let span = h.now.since(at(400));
    let sniffed: u64 = h.nodes[1]
        .sniffed
        .iter()
        .map(|&(a, z)| z.min(h.now).since(a.max(at(400))).as_micros())
        .sum();
    assert!(
        sniffed * 100 > span.as_micros() * 98,
        "{sniffed} of {span:?}"
    );
    let id = send(&mut h, 0, 2, b"among ourselves");
    assert!(h.run_until(h.now + secs(10), |h| delivered_at(h, 2, id).is_some()));
    for (i, n) in h.nodes[..2].iter().enumerate() {
        let data = n
            .sent
            .iter()
            .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))));
        assert!(data.clone().count() > 0);
        assert!(data.clone().all(|(_, f)| long(f)), "node {i}");
    }
}

/// An anchorless node is no anchor: S1 hears only S2, which is awake and
/// acts as a relay until it finds R, and S1 never takes it, since S2 would
/// sleep as soon as it had an anchor of its own (spec "Relay choice").
#[test]
fn an_anchorless_node_is_no_anchor() {
    let (s1, s2, r) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, true, 34),
        node(400.0, true, 35),
        node(800.0, false, 36),
    ]);
    h.link(s1, s2);
    h.link(s2, r);
    h.start_at(r, at(600));
    h.run_until(at(1500), |h| h.nodes[s1].core.anchor().is_some());
    assert_eq!(h.nodes[s1].core.anchor(), None);
    let anchor = h.nodes[s2].core.anchor().map(|a| a.id);
    assert_eq!(anchor, Some(h.nodes[r].core.id()));
}

/// A relay that comes into reach of a sleepy node without an anchor hears
/// its beat when the beat comes to the relay's channel and answers it on
/// the node's channel with the long preamble, at once and a fade later; the
/// node, receiving duty-cycled, hears the answer and takes the relay as its
/// anchor (spec "Sleepy nodes alone").
#[test]
fn a_relay_answers_an_anchorless_beat_and_brings_the_node_in() {
    let (s, r) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, true, 37), node(400.0, false, 38)]);
    h.link(s, r);
    h.start_at(r, at(600));
    let rotation = anchorless_beat_period(Config::default().numbers.delivery_ttl)
        .mul(bark_proto::radio::CHANNELS as u64);
    let limit = at(600) + rotation.mul(2);
    assert!(h.run_until(limit, |h| h.nodes[s].core.anchor().is_some()));
    let anchored = h.now;
    assert_eq!(
        h.nodes[s].core.anchor().map(|a| a.id),
        Some(h.nodes[r].core.id())
    );
    // What took it was an answer: a heartbeat of R's on S's channel with
    // the long preamble, after a beat of S's.
    let answers: Vec<_> = h.nodes[r]
        .sent
        .iter()
        .filter(|(_, f)| {
            f.preamble_symbols == LONG_PREAMBLE_SYMBOLS
                && matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_)))
        })
        .map(|(t, f)| (*t, f.channel))
        .collect();
    assert!(!answers.is_empty());
    let (first, ch) = answers[0];
    assert!(
        anchored.since(first) < secs(1),
        "{:?}",
        anchored.since(first)
    );
    let s_beats = beats(&h, s);
    let beat = s_beats.iter().rev().find(|b| b.0 < first).expect("a beat");
    assert!(first.since(beat.0) < secs(2));
    let home = h.nodes[s]
        .sent
        .iter()
        .find_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Heartbeat(hb)) => Some(hb.home),
            _ => None,
        });
    assert_eq!(Some(ch), home, "on the channel its beat names");
    // Once anchored the node beats with the role sleepy, and R answers no more.
    h.run_for(secs(300));
    let after = h.nodes[r]
        .sent
        .iter()
        .filter(|(t, f)| *t > anchored && f.preamble_symbols == LONG_PREAMBLE_SYMBOLS)
        .count();
    assert_eq!(after, 0);
}

/// A sleepy node with no live neighbour takes no message from its
/// application (spec "Receiving DATA").
#[test]
fn a_sleepy_node_alone_takes_no_message() {
    let mut h = Harness::powered(vec![node(0.0, true, 41)]);
    h.run_until(at(400), |_| false);
    assert!(!h.accepts(0));
    h.run_until(at(1400), |_| false);
    assert!(h.nodes[0].core.in_anchorless_mode());
    assert!(!h.accepts(0), "anchorless and alone");
}

/// What node `i`'s application was given back of message `id`: when,
/// why, and the tag it was sent with.
fn given_back(h: &Harness<Node>, i: usize, id: MsgId) -> Vec<(Instant, Why, u8)> {
    h.nodes[i]
        .app
        .iter()
        .filter_map(|(t, e)| match *e {
            AppEvent::GivenBack {
                msg_id, why, tag, ..
            } if msg_id == id => Some((*t, why, tag)),
            _ => None,
        })
        .collect()
}

/// Node `from`'s application sends `text` with `tag` to a node nobody
/// knows, far away: there is no way to it.
fn send_nowhere(h: &mut Harness<Node>, from: usize, text: &[u8], tag: u8) -> MsgId {
    let (dst_pos, dst_id) = (pos(20_000.0, 0.0), NodeId([9; 6]));
    h.command(
        from,
        AppCommand::Send {
            notify: false,
            dst_pos,
            dst_id,
            payload: text,
            tag,
        },
    );
    MsgId::of(dst_pos, dst_id, text)
}

/// A sleepy node S hands its own message to its anchor R, which has no
/// other neighbour: R takes it, the search finding no candidate, and
/// returns it to S, its parent (spec "Receiving DATA", "Message records").
/// The return waits in R's delivery queue and, R's bucket sparing it,
/// goes at once as a message for S does: with the long preamble, or the
/// ordinary one while S still listens after taking the one before;
/// addressed as the message is; S, its origin with nothing left, gives it
/// back to its application, no way, with the tag it was sent with. Two
/// messages with two tags each come back with their own (spec "Return to
/// parent", "Delivery", "Sending").
#[test]
fn a_sleepy_node_s_message_with_no_way_comes_back_to_it_at_once() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 91), node(50.0, true, 92)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let (nr, ns) = (h.nodes[r].core.id(), h.nodes[s].core.id());
    assert_eq!(h.nodes[s].core.anchor().map(|a| a.id), Some(nr));
    for (text, tag) in [(&b"nowhere to go"[..], 7), (&b"nor this one"[..], 200)] {
        assert!(h.run_until(h.now + secs(60), |h| h.accepts(s)));
        let id = send_nowhere(&mut h, s, text, tag);
        let back = |h: &Harness<Node>| !given_back(h, s, id).is_empty();
        assert!(
            h.run_until(h.now + secs(700), back),
            "{:?}",
            h.nodes[r].traces
        );
        let given = given_back(&h, s, id);
        assert_eq!(given.len(), 1);
        let (t, why, got) = given[0];
        assert_eq!((why, got), (Why::NoWay, tag));
        // The return R sent S: addressed to S, the message's own
        // destination kept, as soon as R took it.
        let returns: Vec<_> = h.nodes[r]
            .sent
            .iter()
            .filter_map(|(at, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) if d.msg_id() == id => Some((*at, d.dst_hop, d.dst_id, f)),
                _ => None,
            })
            .collect();
        assert_eq!(returns.len(), 1, "one return, taken at once");
        let (sent, to, dst, frame) = returns[0];
        assert_eq!((to, dst), (ns, NodeId([9; 6])));
        // The second goes while S still listens after taking the first
        // (spec "Delivery", the window).
        let preamble = match tag {
            7 => LONG_PREAMBLE_SYMBOLS,
            _ => MIN_PREAMBLE_SYMBOLS,
        };
        assert_eq!(frame.preamble_symbols, preamble);
        let own =
            h.nodes[s]
                .sent
                .iter()
                .rev()
                .find_map(|(at, f)| match Packet::decode(f.payload()) {
                    Ok(Packet::Data(d)) if d.msg_id() == id => Some(*at),
                    _ => None,
                });
        assert!(
            own.is_some_and(|o| o < sent && sent < o + secs(1)),
            "at once"
        );
        assert!(t >= sent);
        assert!(h.nodes[r].traces.iter().any(|(_, x)| matches!(
            x,
            Trace::ReturnedToParent { msg_id, to, sleepy: true, .. } if *msg_id == id && *to == ns
        )));
        assert!(
            !h.nodes[r]
                .traces
                .iter()
                .any(|(_, x)| matches!(x, Trace::Dropped { msg_id, .. } if *msg_id == id)),
            "the anchor drops nothing"
        );
        assert!(h.nodes[r].core.holding().next().is_none());
        // Kept, so that a copy still out ends there
        // (spec "Return to parent").
        assert!(h.nodes[s].core.knows(id));
    }
}

/// A sleepy node whose anchor is silent keeps its own message while the
/// anchor stays live, as it does whatever its age: it offers it again
/// after 60 s, then 120 s, and gives nothing back
/// (spec "A sleepy node's own message", unanswered).
#[test]
fn a_sleepy_node_whose_anchor_is_silent_tries_again() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 93), node(50.0, true, 94)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    h.kill(r);
    let id = send_nowhere(&mut h, s, b"anyone?", 3);
    let start = h.now;
    // Before the listen that the anchor's silence begins has ended.
    h.run_until(start + secs(250), |_| false);
    assert!(given_back(&h, s, id).is_empty());
    assert!(h.nodes[s].core.holding().any(|m| m == id));
    let firsts: Vec<Instant> = h.nodes[s]
        .sent
        .iter()
        .filter(
            |(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(d)) if d.msg_id() == id),
        )
        .map(|(t, _)| *t)
        .collect();
    let attempts = Config::default().numbers.hop_attempts as usize;
    assert!(firsts.len() >= 3 * attempts, "{} frames", firsts.len());
    let gap = firsts[attempts].since(firsts[attempts - 1]);
    assert!(gap >= secs(60), "offered again after {gap:?}");
}

/// A sleepy node keeps its anchor against a node a little stronger and
/// moves to one 8 dB stronger once it has heard it twice
/// (spec "Relay choice"), beating at once on the new channel. It listens
/// here (`sleepy_listens`): asleep it would hear the other's heartbeats
/// only in its windows.
#[test]
fn a_sleepy_node_moves_only_to_a_much_stronger_node() {
    let (first, second, s) = (0, 1, 2);
    let quiet = |home: u8| Config {
        switches: Switches {
            home_override: bark_proto::Channel::new(home),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::powered(vec![
        node_with(0.0, false, 51, quiet(3)),
        node_with(300.0, false, 52, quiet(7)),
        node_with(
            50.0,
            true,
            53,
            Config {
                switches: Switches {
                    sleepy_listens: true,
                    ..Switches::DEFAULT
                },
                ..Config::default()
            },
        ),
    ]);
    h.link(first, s);
    h.set_rssi(first, s, -95);
    h.start_at(s, at(10));
    // A first rotation, a rotation to first hear the relay, and another.
    h.run_until(at(700), |_| false);
    let id_of = |h: &Harness<Node>, i: usize| h.nodes[i].core.id();
    assert_eq!(
        h.nodes[s].core.anchor().map(|a| a.id),
        Some(id_of(&h, first))
    );
    h.link(second, s);
    h.set_rssi(second, s, -90);
    h.run_for(secs(600));
    assert_eq!(
        h.nodes[s].core.anchor().map(|a| a.id),
        Some(id_of(&h, first)),
        "5 dB is not enough"
    );
    h.set_rssi(second, s, -80);
    let moved =
        |h: &Harness<Node>| h.nodes[s].core.anchor().map(|a| a.id) == Some(id_of(h, second));
    assert!(h.run_until(h.now + secs(600), moved));
    let moved_at = h.now;
    assert_eq!(h.resting(s), bark_proto::Channel::new(7));
    h.run_for(Duration::from_millis(500));
    let b = beats(&h, s);
    assert!(
        b.iter()
            .any(|&(t, c, _)| t >= moved_at && Some(c) == bark_proto::Channel::new(7)),
        "a beat at once on the new channel"
    );
}

/// Time node `i`'s radio received duty-cycled between `from` and `to`.
fn sniffed(h: &Harness<Node>, i: usize, from: Instant, to: Instant) -> Duration {
    h.nodes[i]
        .sniffed
        .iter()
        .map(|&(a, b)| (a.max(from), b.min(to)))
        .filter(|(a, b)| b > a)
        .fold(Duration::ZERO, |sum, (a, b)| sum + b.since(a))
}

/// A sleepy node with an anchor lets its radio receive duty-cycled
/// (`Action::Sniff`, `docs/core-interface.md`, "Radio", rule 10) except while
/// it beats and through the window after each beat (spec "Delivery"), and a
/// message for it still reaches it there.
#[test]
fn a_sleepy_node_receives_duty_cycled_between_its_windows() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 61), node(50.0, true, 62)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    assert!(h.nodes[s].core.anchor().is_some());
    let id = send(&mut h, r, s, b"in the window");
    h.run_until(at(3000), |_| false);
    assert!(delivered_at(&h, s, id).is_some());
    let window = HeardParams::from_config(&Config::default()).awake;
    let b: Vec<_> = beats(&h, s)
        .into_iter()
        .map(|(t, _, _)| t)
        .filter(|&t| t >= at(1000))
        .collect();
    assert!(b.len() >= 5, "{} beats", b.len());
    // Awake from each beat through its window, and a hand-over after each
    // message it answers.
    let linger = HeardParams::from_config(&Config::default()).linger;
    let answered: Vec<Instant> = h.nodes[s]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Ack(_))))
        .map(|(t, _)| *t)
        .collect();
    for &t in &b {
        // An answer in the window starts the hand-over after it instead.
        let end = answered
            .iter()
            .find(|&&a| a >= t && a < t + window)
            .map_or(t + window, |&a| a + linger);
        assert_eq!(sniffed(&h, s, t, end), Duration::ZERO, "beat at {t:?}");
    }
    for &a in &answered {
        assert_eq!(
            sniffed(&h, s, a, a + linger),
            Duration::ZERO,
            "answer at {a:?}"
        );
    }
    let (from, to) = (at(1000), at(3000));
    let awake = to.since(from) - sniffed(&h, s, from, to);
    // The windows, the delivery's, and once a rotation of its anchor's
    // heartbeat a watch for it, from 420 ms before to 431 ms after the
    // time its interval gives (spec "Relay choice").
    let c = Config::default();
    let anchor = h.nodes[s].core.anchor().unwrap().id;
    let rotation = bark_proto::node::heartbeat_interval(anchor, &c).mul(13);
    let watches = to.since(from).as_micros() / rotation.as_micros() + 1;
    let watch = Duration::from_millis(860);
    let most =
        window.mul(b.len() as u64 + 2) + linger.mul(answered.len() as u64) + watch.mul(watches);
    assert!(awake <= most, "awake {awake:?} of {:?}", to.since(from));
}

/// A sleeping node wakes to hand its own message to its anchor and stays
/// awake for the ACK, so one transmission is enough.
#[test]
fn a_sleeping_node_hears_the_ack_to_its_own_message() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 71), node(50.0, true, 72)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    // Receiving duty-cycled when the application sends.
    let sniffing = |h: &Harness<Node>| {
        h.nodes[s]
            .sniffed
            .last()
            .is_some_and(|&(a, b)| a <= h.now && b > h.now + secs(1))
    };
    assert!(h.run_until(h.now + secs(400), sniffing));
    let id = send(&mut h, s, r, b"to my anchor");
    assert!(h.run_until(h.now + secs(5), |h| delivered_at(h, r, id).is_some()));
    h.run_for(secs(1));
    let data = h.nodes[s]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
        .count();
    assert_eq!(data, 1, "answered at the first transmission");
    assert!(h.nodes[s].core.holding().next().is_none());
}

/// A sleepy node whose anchor's channel is busy keeps its own message
/// for the anchor, its only candidate, and hands it over once the
/// channel clears (spec "Hand-over" step 2): a busy channel ends no search.
#[test]
fn a_sleepy_node_waits_for_its_anchor_s_channel() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 73), node(50.0, true, 74)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let anchor = h.nodes[s].core.home();
    assert_eq!(anchor, h.nodes[r].core.home());
    h.jam(s, anchor);
    let id = send(&mut h, s, r, b"through the noise");
    h.run_for(secs(10));
    let dropped = |h: &Harness<Node>| {
        h.nodes[s]
            .traces
            .iter()
            .any(|(_, t)| matches!(t, Trace::Dropped { msg_id, .. } if *msg_id == id))
    };
    assert!(!dropped(&h), "{:?}", h.nodes[s].traces);
    let busy = h.nodes[s]
        .traces
        .iter()
        .filter(|(_, t)| matches!(t, Trace::ChannelBusy { msg_id, .. } if *msg_id == id))
        .count();
    assert!(busy >= 10, "{busy} give-ups");
    assert!(h.nodes[s].core.holding().any(|m| m == id));
    h.unjam(s, anchor);
    assert!(h.run_until(h.now + secs(5), |h| delivered_at(h, r, id).is_some()));
    assert!(!dropped(&h));
}

/// A sleepy node's own message that its anchor refuses goes back to the
/// application with the wait the refusal asked for, and the node takes no
/// message until that wait is over (spec "A sleepy node's own message").
#[test]
fn a_refused_message_goes_back_to_the_application_with_its_wait() {
    use bark_proto::radio::{time_on_air, MIN_PREAMBLE_SYMBOLS};
    use bark_proto::tables::budget::told;
    use bark_proto::wire::{Ack, Outcome};
    use bark_proto::{Frame, MAX_FRAME};
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 75), node(50.0, true, 76)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    assert!(h.accepts(s));
    // The anchor does not hear the DATA; the test answers for it.
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        from == s && to == r && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let id = send(&mut h, s, r, b"refused");
    let data = |h: &Harness<Node>| {
        h.nodes[s]
            .sent
            .iter()
            .find(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
            .map(|(t, f)| *t + time_on_air(f.len, f.preamble_symbols))
    };
    assert!(h.run_until(h.now + secs(5), |h| data(h).is_some()));
    let end = data(&h).unwrap();
    h.run_until(end + Duration::from_millis(5), |_| false);
    let bans = 4;
    let refusal = Ack {
        msg_id: id.wire(),
        from: h.nodes[r].core.id(),
        to: h.nodes[s].core.id(),
        outcome: Outcome::Refused(bans),
    };
    let mut frame = Frame {
        channel: h.resting(s).unwrap(),
        preamble_symbols: MIN_PREAMBLE_SYMBOLS,
        len: 0,
        bytes: [0; MAX_FRAME],
    };
    frame.len = Packet::Ack(refusal).encode(&mut frame.bytes).unwrap() as u8;
    let sent = h.now;
    h.inject(r, frame);
    let given = |h: &Harness<Node>| {
        h.nodes[s].app.iter().find_map(|(t, e)| match *e {
            AppEvent::GivenBack {
                msg_id,
                retry_at,
                why: Why::Busy,
                ..
            } if msg_id == id => Some((*t, retry_at)),
            _ => None,
        })
    };
    assert!(h.run_until(h.now + secs(1), |h| given(h).is_some()));
    let (t, retry_at) = given(&h).unwrap();
    let heard = sent + time_on_air(frame.len, frame.preamble_symbols);
    assert!(t >= heard && t < heard + Duration::from_millis(5), "{t:?}");
    assert_eq!(retry_at, t + told(bans));
    assert_eq!(retry_at, h.nodes[s].core.retry_at());
    assert!(h.nodes[s].traces.iter().any(|(_, x)| *x
        == Trace::Dropped {
            msg_id: id,
            reason: DropReason::GivenBack
        }));
    assert!(h.nodes[s].core.holding().next().is_none());
    h.run_until(retry_at - Duration::from_millis(1), |h| h.accepts(s));
    assert!(!h.accepts(s), "took a message before the wait was over");
    assert!(h.run_until(retry_at + secs(1), |h| h.accepts(s)));
}

/// A sleepy node's own message that its anchor refuses goes back to the
/// application though another relay is in reach: the anchor is its one
/// candidate (spec "A sleepy node's own message"); going round the
/// refuser serves a relay's own message alone.
#[test]
fn a_refused_message_goes_back_though_another_relay_is_in_reach() {
    use bark_proto::radio::{time_on_air, MIN_PREAMBLE_SYMBOLS};
    use bark_proto::tables::budget::told;
    use bark_proto::wire::{Ack, Outcome};
    use bark_proto::{Frame, MAX_FRAME};
    let s = 2;
    let mut h = Harness::powered(vec![
        node(0.0, false, 75),
        node(100.0, false, 77),
        node(50.0, true, 76),
    ]);
    h.link(0, s);
    h.link(1, s);
    h.link(0, 1);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    assert!(h.accepts(s));
    let a = h.nodes[s].core.anchor().expect("an anchor").id;
    let (r, other) = if h.nodes[0].core.id() == a {
        (0, 1)
    } else {
        (1, 0)
    };
    // The anchor does not hear the DATA; the test answers for it.
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        from == s && to == r && matches!(Packet::decode(bytes), Ok(Packet::Data(_)))
    }));
    let id = send(&mut h, s, other, b"refused");
    let data = |h: &Harness<Node>| {
        h.nodes[s]
            .sent
            .iter()
            .filter_map(|(t, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) => {
                    Some((*t + time_on_air(f.len, f.preamble_symbols), d.dst_hop))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(h.run_until(h.now + secs(5), |h| !data(h).is_empty()));
    let (end, to) = data(&h)[0];
    assert_eq!(to, a, "to the anchor");
    h.run_until(end + Duration::from_millis(5), |_| false);
    let bans = 4;
    let refusal = Ack {
        msg_id: id.wire(),
        from: a,
        to: h.nodes[s].core.id(),
        outcome: Outcome::Refused(bans),
    };
    let mut frame = Frame {
        channel: h.resting(s).unwrap(),
        preamble_symbols: MIN_PREAMBLE_SYMBOLS,
        len: 0,
        bytes: [0; MAX_FRAME],
    };
    frame.len = Packet::Ack(refusal).encode(&mut frame.bytes).unwrap() as u8;
    h.inject(r, frame);
    let given = |h: &Harness<Node>| {
        h.nodes[s].app.iter().find_map(|(t, e)| match *e {
            AppEvent::GivenBack {
                msg_id,
                retry_at,
                why: Why::Busy,
                ..
            } if msg_id == id => Some((*t, retry_at)),
            _ => None,
        })
    };
    assert!(h.run_until(h.now + secs(1), |h| given(h).is_some()));
    let (t, retry_at) = given(&h).unwrap();
    assert_eq!(retry_at, t + told(bans));
    h.run_until(retry_at, |_| false);
    assert_eq!(data(&h).len(), 1, "nothing sent before the wait was over");
}

/// Messages waiting for a sleepy node go one after the other in the
/// window after its beat: the node listens one hand-over after each it
/// answers, and receives duty-cycled again once a hand-over has passed
/// after the last (spec "Delivery"). The first DATA, with the long
/// preamble before the beat, is lost, so the holder waits for the beat.
#[test]
fn a_burst_goes_on_one_beat_and_the_node_sniffs_a_hand_over_after_the_last() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 81), node(50.0, true, 82)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let attempts = Config::default().numbers.hop_attempts as usize;
    let mut lost = 0;
    h.lose = Some(Box::new(move |_, _, to, bytes| {
        let data = to == s && matches!(Packet::decode(bytes), Ok(Packet::Data(_)));
        let lose = data && lost < attempts;
        lost += usize::from(lose);
        lose
    }));
    let sniffing = |h: &Harness<Node>| {
        h.nodes[s]
            .sniffed
            .last()
            .is_some_and(|&(a, b)| a <= h.now && b > h.now + secs(1))
    };
    assert!(h.run_until(h.now + secs(400), sniffing));
    let ids: Vec<MsgId> = [b"one", b"two", b"six"]
        .iter()
        .map(|t| send(&mut h, r, s, *t))
        .collect();
    let all = |h: &Harness<Node>| ids.iter().all(|&id| delivered_at(h, s, id).is_some());
    assert!(h.run_until(h.now + secs(310), all));
    let got: Vec<Instant> = ids
        .iter()
        .map(|&id| delivered_at(&h, s, id).unwrap())
        .collect();
    let beat = beats(&h, s)
        .into_iter()
        .map(|(t, _, _)| t)
        .rfind(|&t| t <= got[0])
        .unwrap();
    let p = HeardParams::from_config(&Config::default());
    assert!(got[2].since(beat) < p.awake + p.linger.mul(2), "one beat");
    h.run_for(p.linger + secs(1));
    let last_ack = h.nodes[s]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Ack(_))))
        .map(|(t, _)| *t)
        .next_back()
        .unwrap();
    let sniffs_at = h.nodes[s].sniffed.last().unwrap().0;
    assert_eq!(
        sniffed(&h, s, last_ack, last_ack + p.linger),
        Duration::ZERO
    );
    assert!(
        sniffs_at.since(last_ack) < p.linger + Duration::from_millis(50),
        "duty-cycled {:?} after its last answer",
        sniffs_at.since(last_ack)
    );
}

/// A node that sleeps wakes for its anchor's heartbeat each time the
/// anchor's rotation brings it to its channel, and hears it
/// (spec "Relay choice").
#[test]
fn a_sleeping_node_hears_its_anchor_every_rotation() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 111), node(50.0, true, 112)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(3000), |_| false);
    let home = h.resting(s).unwrap();
    let to_s: Vec<Instant> = h.nodes[r]
        .sent
        .iter()
        .filter(|(t, f)| *t >= at(1000) && f.channel == home)
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
        .map(|(t, _)| *t)
        .collect();
    let heard = to_s
        .iter()
        .filter(|&&t| {
            h.nodes[s]
                .received
                .iter()
                .any(|(at, _)| *at > t && at.since(t) < secs(1))
        })
        .count();
    assert!(to_s.len() >= 10, "{} heartbeats on its channel", to_s.len());
    assert_eq!(heard, to_s.len(), "heard every one");
}

/// The latest slot of relay `r` on channel `c` at or before `t`, by the
/// slot heartbeats it sent (spec "Heartbeat", slots).
fn latest_slot(h: &Harness<Node>, r: usize, c: bark_proto::Channel, t: Instant) -> Instant {
    let (slot, on) = h.nodes[r]
        .traces
        .iter()
        .rev()
        .find_map(|(_, x)| match x {
            Trace::SlotHeartbeat { slot, channel, .. } => Some((*slot, *channel)),
            _ => None,
        })
        .expect("a slot heartbeat");
    let core = &h.nodes[r].core;
    let interval = bark_proto::node::heartbeat_interval(core.id(), core.config());
    let rotation = interval.mul(bark_proto::CHANNELS as u64);
    let steps = (c.index() + bark_proto::CHANNELS - on.index()) % bark_proto::CHANNELS;
    let mut at = slot + interval.mul(steps as u64);
    while at > t {
        at = at - rotation;
    }
    while at + rotation <= t {
        at += rotation;
    }
    at
}

/// A heartbeat of its anchor out of its slots that a sleeping node hears,
/// as it hears an answer with the long preamble to a node in anchorless
/// mode on its channel, says by its timing where the slots are: the time
/// it expects the next stays on the slot, the node checks its anchor no
/// more for answers once a minute, and hears every slot heartbeat
/// (spec "Relay choice", "Heartbeat").
#[test]
fn a_long_preamble_answer_keeps_the_watch_on_the_slot() {
    use bark_proto::wire::{sent_bits, Heartbeat};
    use bark_proto::{Frame, MAX_FRAME};
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 131), node(50.0, true, 132)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let home = h.resting(s).unwrap();
    let relay = &h.nodes[r].core;
    let rid = relay.id();
    let hb = Heartbeat {
        sent: sent_bits(home),
        role: HeartbeatRole::Relay,
        carried: false,
        home: relay.home(),
        formats: bark_proto::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: relay.id(),
        short: relay.config().node.position.short(),
        section: None,
    };
    // Its start, as a hearer takes it: as with the ordinary preamble.
    let len = bark_proto::wire::HEARTBEAT_LEN as u8;
    let long = bark_proto::radio::time_on_air(len, LONG_PREAMBLE_SYMBOLS)
        - bark_proto::radio::time_on_air(len, bark_proto::radio::MIN_PREAMBLE_SYMBOLS);
    // Answers as a relay sends them to a node without an anchor that
    // does not hear them: at once and a fade later, each time the node's
    // beat comes to the relay's channel, about every 450 s, for an hour.
    // Each is heard and taken: the relay was last heard by it.
    let mut taken = 0;
    for k in 0..8 {
        for fade in [0, 60] {
            h.run_until(at(1000 + 450 * k + fade), |_| false);
            let sent_at = h.now;
            let start = h.now + long;
            let since = start.since(latest_slot(&h, r, home, start));
            let unit = bark_proto::wire::TIMING_UNIT.as_micros();
            let timing = Some((since.as_micros() / unit) as u16);
            let mut answer = Frame {
                channel: home,
                preamble_symbols: LONG_PREAMBLE_SYMBOLS,
                len: 0,
                bytes: [0; MAX_FRAME],
            };
            let hb = Heartbeat { timing, ..hb };
            answer.len = Packet::Heartbeat(hb).encode(&mut answer.bytes).unwrap() as u8;
            h.inject(r, answer);
            h.run_for(bark_proto::radio::time_on_air(
                answer.len,
                LONG_PREAMBLE_SYMBOLS,
            ));
            let heard = h.nodes[s].received.iter().rev().find(|(t, b)| {
                *t >= sent_at
                    && matches!(Packet::decode(b),
                        Ok(Packet::Heartbeat(x)) if x.id == rid && x.timing == timing)
            });
            if let Some(&(t, _)) = heard {
                let entry = h.nodes[s].core.neighbours().find(|n| n.id == rid);
                assert_eq!(entry.map(|n| n.last_heard), Some(t), "answer {k} {fade}");
                taken += 1;
            }
        }
    }
    assert_eq!(taken, 16, "answers taken");
    h.run_until(at(4800), |_| false);
    let listens = h.nodes[s]
        .traces
        .iter()
        .filter(|(t, x)| *t >= at(1000) && matches!(x, Trace::AnchorListen { .. }))
        .count();
    assert_eq!(listens, 0, "listened for its anchor");
    let missed = h.nodes[s]
        .traces
        .iter()
        .filter(|(t, x)| *t >= at(1000) && matches!(x, Trace::AnchorWatch { heard: false, .. }))
        .count();
    assert_eq!(missed, 0, "missed a watch");
    // Each slot heartbeat comes where the last heartbeat heard, answer or
    // not, said: within the unit the timing is known to.
    let w = watches(&h, s, at(1000));
    let unit = bark_proto::wire::TIMING_UNIT.as_micros() as i32;
    assert!(
        w.len() >= 20 && w.iter().all(|&(_, o)| o.abs() < unit),
        "{w:?}"
    );
}

/// A sleeping node that times its watch from its anchor's slot heartbeat
/// sent late, behind a frame on the channel, expects the next where the
/// slot is, not as late: the next, on time, falls in its watch, and it
/// misses none (spec "Relay choice", "Heartbeat").
#[test]
fn a_late_slot_heartbeat_keeps_the_watch_on_the_slot() {
    use bark_proto::{Frame, MAX_FRAME};
    let mut lates = 0;
    for seed in [161, 163, 165, 167] {
        let (r, s, x) = (0, 1, 2);
        let mut h = Harness::powered(vec![
            node(0.0, false, seed),
            node(50.0, true, seed + 1),
            node(-300.0, false, seed + 2),
        ]);
        h.link(r, s);
        h.link(r, x);
        h.start_at(s, at(10));
        h.start_at(x, at(3000));
        h.run_until(at(1000), |_| false);
        let home = h.resting(s).unwrap();
        let interval = {
            let core = &h.nodes[r].core;
            bark_proto::node::heartbeat_interval(core.id(), core.config())
        };
        let rotation = interval.mul(bark_proto::CHANNELS as u64);
        let next = latest_slot(&h, r, home, h.now) + rotation;
        // A short frame on the channel as the slot comes: the anchor's
        // check finds it busy and backs off.
        h.run_until(next - Duration::from_millis(2), |_| false);
        let mut other = Frame {
            channel: home,
            preamble_symbols: bark_proto::radio::MIN_PREAMBLE_SYMBOLS,
            len: 30,
            bytes: [0; MAX_FRAME],
        };
        other.bytes[0] = 0xff;
        other.len = 30;
        h.inject(x, other);
        let t0 = h.now;
        h.run_until(next + rotation.mul(4), |_| false);
        let late = h.nodes[r].traces.iter().any(|(t, x)| {
            *t >= t0
                && *t < next + secs(1)
                && matches!(x, Trace::SlotHeartbeat { channel, timing: Some(_), .. } if *channel == home)
        });
        lates += usize::from(late);
        let w = watches(&h, s, t0);
        let unit = bark_proto::wire::TIMING_UNIT.as_micros() as i32;
        assert!(w.len() >= 4, "seed {seed}: {w:?}");
        assert!(
            w.iter().all(|&(heard, _)| heard),
            "seed {seed}: missed a watch: {w:?}"
        );
        // Each heard where the last said its slot was, the late one apart.
        let off = w.iter().filter(|&&(_, o)| o.abs() >= unit).count();
        assert!(off <= 1, "seed {seed}: {w:?}");
        assert_eq!(listens_of(&h, s, t0), 0, "seed {seed}");
    }
    assert!(lates >= 2, "{lates} late");
}

/// A node whose anchor is gone notices when two of the anchor's rotations
/// pass without its heartbeat, listens a rotation, and takes the other node
/// it hears (spec "Relay choice").
#[test]
fn a_node_whose_anchor_is_gone_chooses_again() {
    let (first, second, s) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, false, 101),
        node(300.0, false, 102),
        node(50.0, true, 103),
    ]);
    h.link(first, s);
    h.link(second, s);
    h.set_rssi(first, s, -80);
    h.set_rssi(second, s, -100);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let id_of = |h: &Harness<Node>, i: usize| h.nodes[i].core.id();
    assert_eq!(
        h.nodes[s].core.anchor().map(|a| a.id),
        Some(id_of(&h, first))
    );
    h.kill(first);
    let gone = h.now;
    let moved =
        |h: &Harness<Node>| h.nodes[s].core.anchor().map(|a| a.id) == Some(id_of(h, second));
    // In a widened watch that hears the other relay, or at the latest in
    // the listen after the widest: nine rotations at the longest interval,
    // half the widest watch and the listen.
    let c = Config::default();
    let rotation = c
        .numbers
        .heartbeat_max
        .mul(bark_proto::radio::CHANNELS.into());
    let most = rotation.mul(10) + secs(64 + 10);
    assert!(h.run_until(gone + most, moved), "{:?}", h.now.since(gone));
    assert_eq!(pings_of(&h, s, gone), 0, "it asks nothing");
}

/// The heartbeats with the ping flag node `i` sent from `from` on.
fn pings_of(h: &Harness<Node>, i: usize, from: Instant) -> usize {
    h.nodes[i]
        .sent
        .iter()
        .filter(|(t, f)| {
            *t >= from
                && matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(hb)) if hb.ping)
        })
        .count()
}

/// A node that sleeps follows its anchor to a new home channel: it hears
/// the anchor's next heartbeat on its old channel, which names the new
/// home, and knows from the anchor's interval when it comes to the new. It
/// beats there soon after, so its holder knows where it listens.
#[test]
fn a_sleeping_node_follows_its_anchor_to_a_new_channel() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 121), node(50.0, true, 122)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let old = h.resting(r).unwrap();
    assert_eq!(h.resting(s), Some(old));
    // A carrier on the anchor's home a third of the time: it moves after
    // the dwell and wait of spec "Channel moves", and its heartbeats still
    // get through on the old channel. One there all the time would keep
    // them off it, and the node would lose its anchor
    // (`a_node_whose_anchor_is_gone`). Its period shares no factor with the
    // sweep's (as in the move test of `tests/mac.rs`).
    h.jam_part(
        r,
        old,
        Duration::from_millis(32),
        Duration::from_millis(107),
    );
    let moved = |h: &Harness<Node>| h.resting(r) != Some(old);
    assert!(h.run_until(h.now + secs(1500), moved));
    let at_move = h.now;
    let new = h.resting(r).unwrap();
    let follows = |h: &Harness<Node>| h.resting(s) == Some(new);
    assert!(h.run_until(at_move + secs(600), follows));
    let c = Config::default();
    assert!(
        h.now.since(at_move)
            <= c.numbers
                .heartbeat_max
                .mul(bark_proto::radio::CHANNELS.into())
                + secs(1),
        "{:?}",
        h.now.since(at_move)
    );
    assert_eq!(
        h.nodes[s].core.anchor().map(|a| a.id),
        Some(h.nodes[r].core.id())
    );
    // It beats on the new channel within a heartbeat interval, give or take
    // the listen-before-talk, and its holder learns where it listens.
    let followed = h.now;
    let id = h.nodes[s].core.id();
    let known =
        |h: &Harness<Node>| h.nodes[r].core.heard_nodes().get(id).map(|n| n.home) == Some(new);
    assert!(h.run_until(followed + c.numbers.heartbeat_max + secs(1), known));
    assert!(beats(&h, s)
        .iter()
        .any(|&(t, on, sleepy)| t >= followed && on == new && sleepy));
    // The heartbeat that named the move times the anchor's slots by its
    // timing, and the node expects the next slot heartbeat on its new
    // channel by them; it listens for its anchor never. The first watch there
    // comes a few slots on, the rest a rotation apart, and all are heard
    // (spec "Relay choice", asleep).
    h.unjam(r, old);
    h.run_until(followed + c.numbers.boot_listen.mul(4), |_| false);
    let watches: Vec<bool> = h.nodes[s]
        .traces
        .iter()
        .filter(|(t, _)| *t > followed)
        .filter_map(|(_, x)| match x {
            Trace::AnchorWatch { heard, .. } => Some(*heard),
            _ => None,
        })
        .collect();
    assert!(
        watches.len() >= 3 && watches.iter().all(|&w| w),
        "{watches:?}"
    );
    assert!(!h.nodes[s]
        .traces
        .iter()
        .any(|(t, x)| *t >= followed && matches!(x, Trace::AnchorListen { .. })));
}

/// A holder that moves its home takes along the sleepy nodes that listen
/// now: they hear the heartbeat it sends on the old channel and follow at
/// once, so it sends to them on the new channel without waiting for their
/// next beat (spec "Channel moves"). Here the node listens all the time
/// (`sleepy_listens`).
#[test]
fn a_holder_that_moves_sends_on_its_new_channel_to_who_listens() {
    let (r, s) = (0, 1);
    let config = Config {
        switches: Switches {
            sleepy_listens: true,
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::powered(vec![
        node_with(0.0, false, 121, config),
        node_with(50.0, true, 122, config),
    ]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let old = h.resting(r).unwrap();
    assert_eq!(h.resting(s), Some(old));
    // As in the follow test above.
    h.jam_part(
        r,
        old,
        Duration::from_millis(32),
        Duration::from_millis(107),
    );
    let moved = |h: &Harness<Node>| h.resting(r) != Some(old);
    assert!(h.run_until(h.now + secs(1500), moved));
    let new = h.resting(r).unwrap();
    let id = h.nodes[s].core.id();
    assert_eq!(
        h.nodes[r].core.heard_nodes().get(id).map(|n| n.home),
        Some(new)
    );
    let follows = |h: &Harness<Node>| h.resting(s) == Some(new);
    assert!(h.run_until(h.now + secs(1), follows));
    let sent_at = h.now;
    let msg = send(&mut h, r, s, b"after the move");
    assert!(h.run_until(sent_at + secs(1), |h| delivered_at(h, s, msg).is_some()));
}

/// A node out of reach of everything, in a basement, widens its watch
/// with each miss, then listens for its anchor a worst-case rotation,
/// hears no relay, and is in anchorless mode; back in reach, the relay answers its beat and it
/// anchors there again (spec "Relay choice", "Sleepy nodes alone").
#[test]
fn a_node_out_of_reach_turns_anchorless_and_anchors_again() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 131), node(50.0, true, 132)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let anchor = h.nodes[s].core.anchor();
    assert!(anchor.is_some());
    h.unlink(r, s);
    h.run_for(secs(2100));
    let listens = h.nodes[s]
        .traces
        .iter()
        .filter(|(_, t)| matches!(t, Trace::AnchorListen { .. }))
        .count();
    assert_eq!(listens, 1);
    assert!(h.nodes[s].core.in_anchorless_mode());
    h.link(r, s);
    let back = h.now;
    assert!(h.run_until(back + secs(600), |h| h.nodes[s].core.anchor() == anchor));
}

/// A delivery whose every attempt goes unanswered marks the node asleep:
/// the holder says the message waits for the next beat
/// (`Trace::DeliveryWaits`), and it goes then (spec "Delivery").
#[test]
fn an_unanswered_delivery_waits_for_the_next_beat() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 141), node(50.0, true, 142)]);
    h.link(r, s);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    let id = send(&mut h, r, s, b"lost thrice");
    let attempts = Config::default().numbers.hop_attempts as usize;
    let mut lost = 0;
    h.lose = Some(Box::new(move |_, _, to, bytes| {
        let data = to == s && matches!(Packet::decode(bytes), Ok(Packet::Data(_)));
        let lose = data && lost < attempts;
        lost += usize::from(lose);
        lose
    }));
    let waits = |h: &Harness<Node>| {
        h.nodes[r].traces.iter().find_map(|(t, e)| match e {
            Trace::DeliveryWaits { msg_id, tried, .. } if *msg_id == id => Some((*t, *tried)),
            _ => None,
        })
    };
    assert!(h.run_until(h.now + secs(400), |h| waits(h).is_some()));
    let (waited, tried) = waits(&h).unwrap();
    assert!(tried, "its hand-over was tried");
    assert!(h.run_until(h.now + secs(400), |h| delivered_at(h, s, id).is_some()));
    let got = delivered_at(&h, s, id).unwrap();
    let beat = beats(&h, s)
        .into_iter()
        .map(|(t, _, _)| t)
        .rfind(|&t| t <= got)
        .unwrap();
    assert!(beat > waited, "delivered on a later beat");
}

/// The way out of a pocket: A, a sleepy node without an anchor, hears no
/// relay, and S, a sleepy node anchored to R, is its only neighbour. S
/// hears one of A's long beats when it comes to S's channel, and from then
/// on beats once a period on A's channel too, with the long preamble and
/// the role sleepy; A keeps it as a last resort, and its message for
/// R goes through S, with the long preamble to S and the short one from S
/// to R (spec "Beats", "Next hop").
///
/// ```text
///   A ---- S ---- R
/// ```
#[test]
fn a_pocket_learns_its_way_out_from_long_beats() {
    let (r, s, a) = (0, 1, 2);
    let on = |c: u8| Config {
        switches: Switches {
            home_override: bark_proto::Channel::new(c),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::powered(vec![
        node_with(0.0, false, 151, on(3)),
        node(400.0, true, 152),
        node_with(800.0, true, 153, on(9)),
    ]);
    h.link(r, s);
    h.link(s, a);
    let rotation = anchorless_beat_period(Config::default().numbers.delivery_ttl)
        .mul(bark_proto::radio::CHANNELS as u64);
    let sid = h.nodes[s].core.id();
    let knows_s = |h: &Harness<Node>| {
        h.nodes[a]
            .core
            .neighbours()
            .any(|n| n.id == sid && n.last_resort())
    };
    let limit = at(400) + rotation.mul(2) + beat_period(Config::default().numbers.delivery_ttl);
    assert!(h.run_until(limit, knows_s));
    assert!(h.nodes[a].core.in_anchorless_mode());
    let anchor = h.nodes[s].core.anchor().map(|x| x.id);
    assert_eq!(anchor, Some(h.nodes[r].core.id()));
    let n = *h.nodes[a].core.neighbours().find(|n| n.id == sid).unwrap();
    assert_eq!(Some(n.home), bark_proto::Channel::new(3));
    let reach = h.nodes[s].sent.iter().any(|(_, f)| {
        let beat = matches!(Packet::decode(f.payload()),
            Ok(Packet::Heartbeat(hb)) if hb.sleepy() && !hb.anchorless());
        beat && f.preamble_symbols == LONG_PREAMBLE_SYMBOLS
            && Some(f.channel) == bark_proto::Channel::new(9)
    });
    assert!(reach, "a long beat on A's channel");
    // Only once S has heard A anchorless in two rotations of A's beats, at
    // least half a rotation apart: one heard once may be switching on.
    let aid = h.nodes[a].core.id();
    let heard_a: Vec<Instant> = h.nodes[s]
        .received
        .iter()
        .filter(|(_, b)| matches!(Packet::decode(b), Ok(Packet::Heartbeat(hb)) if hb.id == aid))
        .map(|(t, _)| *t)
        .collect();
    let first_long = h.nodes[s]
        .sent
        .iter()
        .find(|(_, f)| f.preamble_symbols == LONG_PREAMBLE_SYMBOLS)
        .map(|(t, _)| *t)
        .unwrap();
    let before: Vec<_> = heard_a.iter().filter(|&&t| t < first_long).collect();
    assert!(
        before.len() >= 2 && before[before.len() - 1].since(*before[0]) >= rotation.div(2),
        "{heard_a:?} {first_long:?}"
    );
    // A takes its text once it has been anchorless a delivery TTL
    // (spec "Sleepy nodes alone").
    assert!(
        h.run_until(h.now + Config::default().numbers.delivery_ttl, |h| h
            .accepts(a))
    );
    let id = send(&mut h, a, r, b"out of the pocket");
    assert!(h.run_until(h.now + secs(20), |h| delivered_at(h, r, id).is_some()));
    let data = |i: usize| {
        h.nodes[i]
            .sent
            .iter()
            .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Data(_))))
            .map(|(_, f)| f.preamble_symbols)
            .collect::<Vec<_>>()
    };
    // A retry, if S's own beat cut the first attempt, has the long
    // preamble as well.
    assert!(!data(a).is_empty());
    assert!(data(a).iter().all(|&p| p == LONG_PREAMBLE_SYMBOLS));
    assert!(!data(s).is_empty());
    assert!(data(s)
        .iter()
        .all(|&p| p == bark_proto::radio::MIN_PREAMBLE_SYMBOLS));
    // Each of S's beats goes on A's channel too, just before it.
    let from = h.now;
    h.run_for(beat_period(Config::default().numbers.delivery_ttl).mul(6));
    let sent: Vec<_> = beats(&h, s)
        .into_iter()
        .filter(|b| b.0 >= from)
        .map(|b| b.1)
        .collect();
    let on = |c: u8| {
        sent.iter()
            .filter(|&&x| Some(x) == bark_proto::Channel::new(c))
            .count()
    };
    assert!(on(3) >= 6, "{sent:?}");
    assert!(on(9).abs_diff(on(3)) <= 1, "{sent:?}");
}

/// A message for a sleepy node, offered to its owner `r` by `q` with
/// `hops` and the largest `wrong`: the nodes, the owner, the sleepy node,
/// and the message's ID.
fn offered_at_its_owner(
    hops: bark_proto::wire::Hops,
) -> (Harness<bark_proto::Node>, usize, usize, MsgId) {
    use bark_proto::radio::MIN_PREAMBLE_SYMBOLS;
    use bark_proto::{Frame, MAX_FRAME};
    let (r, q, s) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, false, 161),
        node(-300.0, false, 162),
        node(50.0, true, 163),
    ]);
    h.link(r, s);
    h.link(q, r);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    assert!(h.nodes[s].core.anchor().is_some());
    let text = b"the long way round";
    let dst_id = h.nodes[s].core.id();
    let dst_pos = h.nodes[s].core.address().expect("an address");
    let data = Data {
        notify: false,
        wrong: u8::MAX,
        sender_home: h.resting(q).unwrap(),
        dst_hop: h.nodes[r].core.id(),
        src_hop: h.nodes[q].core.id(),
        dst_pos,
        dst_id,
        hops,
        payload: text,
    };
    let mut frame = Frame {
        channel: h.resting(r).unwrap(),
        preamble_symbols: MIN_PREAMBLE_SYMBOLS,
        len: 0,
        bytes: [0; MAX_FRAME],
    };
    frame.len = Packet::Data(data).encode(&mut frame.bytes).unwrap() as u8;
    // Clear of R's sweep, which reads another channel on the whole second.
    h.run_for(Duration::from_millis(300));
    h.inject(q, frame);
    let id = MsgId::of(dst_pos, dst_id, text);
    (h, r, s, id)
}

/// A message that reaches its owner past the wrong-hop cap has found its
/// way: the owner delivers it to its node, adding no wrong hop
/// (spec "Hop count").
#[test]
fn a_message_past_the_wrong_hop_cap_is_still_delivered() {
    let hops = bark_proto::wire::MAX_HOPS - 1;
    let (mut h, r, s, id) = offered_at_its_owner(hops);
    let dst_id = h.nodes[s].core.id();
    assert!(h.run_until(h.now + secs(700), |h| delivered_at(h, s, id).is_some()));
    let dropped = h.nodes[r]
        .traces
        .iter()
        .filter(|(_, t)| matches!(t, Trace::Dropped { msg_id, .. } if msg_id == &id))
        .count();
    assert_eq!(dropped, 0);
    let counts: Vec<_> = h.nodes[r]
        .sent
        .iter()
        .filter_map(|(_, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Data(d)) if d.dst_hop == dst_id => Some((d.hops, d.wrong)),
            _ => None,
        })
        .collect();
    assert!(!counts.is_empty());
    assert!(
        counts.iter().all(|&c| c == (hops + 1, u8::MAX)),
        "the delivery adds its hop and no wrong hop: {counts:?}"
    );
}

/// At the largest hop count the owner drops the message as any relay
/// would, once, and does not find it in its delivery queue again
/// (spec "Hop count").
#[test]
fn a_message_at_the_hop_cap_ends_at_its_owner() {
    let (mut h, r, s, id) = offered_at_its_owner(bark_proto::wire::MAX_HOPS);
    assert!(!h.run_until(h.now + secs(700), |h| delivered_at(h, s, id).is_some()));
    let dropped: Vec<_> = h.nodes[r]
        .traces
        .iter()
        .filter_map(|(_, t)| match t {
            Trace::Dropped { msg_id, reason } if msg_id == &id => Some(*reason),
            _ => None,
        })
        .collect();
    assert_eq!(dropped, [bark_proto::DropReason::HopCap]);
}

/// A sleepy node's own message goes to its anchor at counts 0 and 0, even
/// where the anchor is farther from the destination than the sleepy node:
/// the search starts at the anchor (spec "Hop count"). The anchor's
/// hand-over on, toward the destination, is no wrong hop.
#[test]
fn a_sleepy_node_s_own_message_starts_with_no_wrong_hop() {
    let (r, s, u) = (0, 1, 2);
    let mut h = Harness::powered(vec![
        node(0.0, false, 81),
        node(50.0, true, 82),
        node(300.0, false, 83),
    ]);
    h.link(r, s);
    h.link(r, u);
    h.start_at(s, at(10));
    h.run_until(at(1000), |_| false);
    assert_eq!(
        h.nodes[s].core.anchor().map(|a| a.id),
        Some(h.nodes[r].core.id())
    );
    let id = send(&mut h, s, u, b"away from my anchor");
    assert!(h.run_until(h.now + secs(30), |h| delivered_at(h, u, id).is_some()));
    let counts = |i: usize| -> Vec<(u32, u8)> {
        h.nodes[i]
            .sent
            .iter()
            .filter_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) if d.msg_id() == id => Some((d.hops, d.wrong)),
                _ => None,
            })
            .collect()
    };
    let (own, on) = (counts(s), counts(r));
    assert!(
        !own.is_empty() && own.iter().all(|&c| c == (0, 0)),
        "{own:?}"
    );
    assert!(!on.is_empty() && on.iter().all(|&c| c == (1, 0)), "{on:?}");
}

/// The status frames node `i` sent: when, and whether each is an answer.
fn status_sent(h: &Harness<Node>, i: usize) -> Vec<(Instant, bool)> {
    use bark_proto::wire::StatusFrame;
    h.nodes[i]
        .sent
        .iter()
        .filter_map(|(t, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Status(s)) => Some((*t, matches!(s, StatusFrame::Tell { .. }))),
            _ => None,
        })
        .collect()
}

/// Whether node `i`'s application was handed an answer from `from` in
/// `[since, until)`.
fn told(h: &Harness<Node>, i: usize, from: NodeId, since: Instant, until: Instant) -> bool {
    h.nodes[i].app.iter().any(|(t, e)| {
        matches!(e, AppEvent::Status { from: f, .. } if *f == from) && *t >= since && *t < until
    })
}

/// Whether node `i` was off its channel or on the air at some time in
/// `[from, to)`: a frame that came then may have gone unheard.
fn away(h: &Harness<Node>, i: usize, from: Instant, to: Instant) -> bool {
    let n = &h.nodes[i];
    let sent = n
        .airtime
        .iter()
        .map(|&(t, a)| (t, t + a + common::TX_START));
    let checks = n.checks.iter().filter(|c| c.3).map(|c| (c.0, c.1));
    sent.chain(checks).any(|(a, b)| a < to && b > from)
}

/// The app's wait for an answer before it asks again (`bark-app`,
/// `lib/asks.dart`, `Asks.wait`).
const APP_WAIT: Duration = Duration::from_secs(2);

/// Node `s`'s application asks `anchor` for its status `asks` times, as
/// the app's neighbour map does, at moments spread over its beat period:
/// every ask goes unless the anchor was on the air through its three
/// checks of the channel, as in a run of pieces after its slot heartbeat,
/// and each is answered within the app's wait unless the anchor was off
/// its channel or on the air while the ask was.
fn asks_answered(h: &mut Harness<Node>, s: usize, anchor: usize, asks: u64) {
    let id = h.nodes[anchor].core.id();
    let before = status_sent(h, s).len();
    let mut missed = Vec::new();
    for k in 0..asks {
        h.run_for(secs(37) + Duration::from_millis(113 * k));
        let asked = h.now;
        h.command(s, AppCommand::Ask { neighbour: id });
        h.run_for(APP_WAIT);
        if !told(h, s, id, asked, h.now) {
            missed.push(asked);
        }
    }
    let sent = status_sent(h, s);
    assert!(sent.iter().all(|&(_, tell)| !tell));
    // An ask is given up after three busy checks, up to two backoffs of
    // 200 ms apart (spec "Heartbeat").
    let checks = Duration::from_millis(500);
    let gone = sent.len() - before;
    let held = missed
        .iter()
        .filter(|&&m| !sent.iter().any(|&(t, _)| t >= m && t < m + APP_WAIT))
        .inspect(|&&m| {
            assert!(
                away(h, anchor, m, m + checks),
                "the ask at {m:?} did not go though the channel was free"
            )
        })
        .count();
    assert_eq!(
        gone + held,
        asks as usize,
        "every ask goes or finds the channel busy"
    );
    for m in missed {
        // The ask is on the air from its check on, a few milliseconds.
        let ask = Duration::from_millis(20);
        assert!(
            away(h, anchor, m, m + ask),
            "the ask at {m:?} found the anchor listening and went unanswered"
        );
    }
}

/// A sleepy node's application asks its anchor for its status: the ask
/// goes at once with the short preamble on the anchor's channel, and the
/// answer, with the long preamble, reaches the node receiving duty-cycled
/// (spec "Neighbour status",
/// "Duty-cycled receive and the long preamble").
#[test]
fn a_sleepy_node_s_ask_of_its_anchor_is_answered() {
    let (relay, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 1), node(3.0, true, 2)]);
    h.link(relay, s);
    h.start_at(s, at(10));
    h.run_until(at(1200), |_| false);
    let anchor = h.nodes[s].core.anchor().expect("an anchor").id;
    assert_eq!(anchor, h.nodes[relay].core.id());
    let sniffs = h.nodes[s].sniffed.len();
    asks_answered(&mut h, s, relay, 20);
    assert!(h.nodes[s].sniffed.len() > sniffs, "it receives duty-cycled");
    let home = h.nodes[relay].core.home();
    for (_, f) in &h.nodes[s].sent {
        if let Ok(Packet::Status(_)) = Packet::decode(f.payload()) {
            assert_eq!(
                (f.channel, f.preamble_symbols),
                (home, MIN_PREAMBLE_SYMBOLS)
            );
        }
    }
    for (_, f) in &h.nodes[relay].sent {
        if let Ok(Packet::Status(_)) = Packet::decode(f.payload()) {
            assert_eq!(
                (f.channel, f.preamble_symbols),
                (home, LONG_PREAMBLE_SYMBOLS)
            );
        }
    }
}

/// Today's image: 28 blocks, the table's two pieces, 26 whole blocks and
/// a short one.
fn todays_image() -> (bark_proto::update::Image, Vec<usize>) {
    let image = bark_proto::update::Image {
        version: 3,
        blocks: 28,
        last: 40,
        key: 0,
    };
    let mut needs = vec![2];
    needs.extend(std::iter::repeat_n(64, 26));
    needs.push(40);
    (image, needs)
}

/// As above while the anchor streams an update to three relays, on other
/// channels or on its own, and to the sleepy node too or not: the bench's
/// relay and its sleepy node on 2026-11-12.
#[test]
fn a_sleepy_node_s_ask_is_answered_while_its_anchor_streams_an_update() {
    use common::Updates;
    let (image, needs) = todays_image();
    let (relay, s) = (0, 1);
    let at_home = |east: f64, seed: u64, home: u8| {
        let config = Config {
            node: NodeFacts {
                position: pos(east, 0.0),
                ..NodeFacts::DEFAULT
            },
            numbers: Numbers {
                boot_listen: secs(5),
                ..Numbers::DEFAULT
            },
            switches: Switches {
                home_override: bark_proto::Channel::new(home),
                ..Switches::DEFAULT
            },
        };
        (Node::new(config, seed), true)
    };
    for gathers in [false, true] {
        for homes in [[1, 4, 6], [9, 9, 9]] {
            let mut h = Harness::powered(vec![
                at_home(0.0, 1, 9),
                node(3.0, true, 2),
                at_home(100.0, 3, homes[0]),
                at_home(200.0, 4, homes[1]),
                at_home(300.0, 5, homes[2]),
            ]);
            for g in 1..5 {
                h.link(relay, g);
            }
            h.start_at(s, at(10));
            for (i, n) in h.nodes.iter_mut().enumerate() {
                if i != s || gathers {
                    n.updates = Some(Updates {
                        needs: needs.clone(),
                        ..Updates::default()
                    });
                }
            }
            h.run_until(at(1200), |_| false);
            let anchor = h.nodes[s].core.anchor().expect("an anchor").id;
            assert_eq!(anchor, h.nodes[relay].core.id());
            h.deliver_app(relay, UpdateStore::Holds(image));
            h.run_for(secs(600));
            let pieces = |h: &Harness<Node>| {
                h.nodes[relay]
                    .sent
                    .iter()
                    .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Update(_))))
                    .count()
            };
            let streamed = pieces(&h);
            asks_answered(&mut h, s, relay, 40);
            assert!(
                pieces(&h) - streamed > 100,
                "the anchor streamed throughout"
            );
        }
    }
}

/// A sleepy node's surroundings turn noisier than the floor its boot sweep
/// found: its own channel checks move the floor, and its beats go on
/// (spec "Busy estimate").
#[test]
fn a_sleepy_node_s_floor_follows_its_own_channel_checks() {
    let (anchor, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 1), node(50.0, true, 3)]);
    h.link(anchor, s);
    h.start_at(s, at(600));
    h.run_until(at(3600), |_| false);
    assert!(h.nodes[s].core.anchor().is_some());
    let before = beats(&h, s).len();
    assert!(before > 0);
    // 8 dB up: over the 6 dB that count as busy above the old floor.
    h.noise.insert(s, common::NOISE_DBM + 8);
    h.run_until(at(3600 + 4 * 3600), |_| false);
    let period = bark_proto::Config::default()
        .numbers
        .delivery_ttl
        .as_micros()
        / 2;
    let due = (4 * 3600 * 1_000_000 / period) as usize;
    let sent = beats(&h, s).len() - before;
    // The first checks are busy against the old floor, then it has moved.
    assert!(sent + 6 >= due, "{sent} of {due} beats went");
}

/// The bench of roadmap D233: the noise falls 8 dB, more than the 6 that
/// count as busy, for three hours and comes back. The sleepy node's
/// floor follows it down and up again
/// within a half-life, so in the hour after the noise is back its beats
/// go as before (spec "Busy estimate").
#[test]
fn a_sleepy_node_s_floor_comes_back_up_after_a_quiet_spell() {
    let (anchor, s) = (0, 1);
    let mut h = Harness::powered(vec![node(0.0, false, 1), node(50.0, true, 3)]);
    h.link(anchor, s);
    h.start_at(s, at(600));
    h.run_until(at(3600), |_| false);
    assert!(h.nodes[s].core.anchor().is_some());
    h.noise.insert(s, common::NOISE_DBM - 8);
    h.run_until(at(3600 + 3 * 3600), |_| false);
    h.noise.remove(&s);
    let before = beats(&h, s).len();
    h.run_until(at(3600 + 3 * 3600 + 3600), |_| false);
    // Beats a random half to one period apart: 16 an hour on average.
    let period = bark_proto::Config::default()
        .numbers
        .delivery_ttl
        .as_micros()
        / 2;
    let due = (3600 * 1_000_000 * 4 / (3 * period)) as usize;
    let sent = beats(&h, s).len() - before;
    assert!(sent + 3 >= due, "{sent} of {due} beats went");
}

/// The bench of 2026-11-12: one channel reads 8 dB louder than the others
/// at both boards, interference near them. A relay pinned there and its
/// sleepy node beat on it as on any other: each check is judged against
/// that channel's own floor (spec "Busy estimate").
#[test]
fn a_relay_and_its_sleepy_node_beat_on_a_channel_louder_than_the_others() {
    let (relay, s) = (0, 1);
    let loud = bark_proto::Channel::new(9).unwrap();
    let pinned = Config {
        switches: Switches {
            home_override: Some(loud),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let run = |spur: bool| {
        let mut h = Harness::powered(vec![node_with(0.0, false, 1, pinned), node(50.0, true, 3)]);
        h.link(relay, s);
        if spur {
            for i in [relay, s] {
                h.channel_noise.insert((i, loud), common::NOISE_DBM + 8);
            }
        }
        h.start_at(s, at(600));
        h.run_until(at(4 * 3600), |_| false);
        assert_eq!(
            h.nodes[s].core.anchor().map(|a| a.id),
            Some(h.nodes[relay].core.id())
        );
        let on_loud = |i: usize| beats(&h, i).iter().filter(|b| b.1 == loud).count();
        (on_loud(relay), on_loud(s))
    };
    let (quiet, louder) = (run(false), run(true));
    assert!(quiet.0 > 0 && quiet.1 > 0, "{quiet:?}");
    assert!(
        louder.0 + 2 >= quiet.0,
        "the relay's beats: {louder:?} against {quiet:?}"
    );
    assert!(
        louder.1 + 2 >= quiet.1,
        "the sleepy node's: {louder:?} against {quiet:?}"
    );
}

/// Node `i`'s watches for its anchor from `from` on: heard or not, and
/// when the heartbeat started against the time expected
/// (spec "Relay choice").
fn watches(h: &Harness<Node>, i: usize, from: Instant) -> Vec<(bool, i32)> {
    h.nodes[i]
        .traces
        .iter()
        .filter(|(t, _)| *t >= from)
        .filter_map(|(_, x)| match x {
            Trace::AnchorWatch {
                heard, offset_us, ..
            } => Some((*heard, *offset_us)),
            _ => None,
        })
        .collect()
}

/// The listens for its anchor node `i` began from `from` on.
fn listens_of(h: &Harness<Node>, i: usize, from: Instant) -> usize {
    h.nodes[i]
        .traces
        .iter()
        .filter(|(t, x)| *t >= from && matches!(x, Trace::AnchorListen { .. }))
        .count()
}

/// The answers to pings that `i` heard from `from` on: heartbeats of the
/// node `of` that are neither a burst's nor a slot heartbeat.
fn answers_heard(h: &Harness<Node>, i: usize, of: NodeId, from: Instant) -> usize {
    h.nodes[i]
        .received
        .iter()
        .filter(|(t, b)| {
            *t >= from
                && matches!(Packet::decode(b),
                    Ok(Packet::Heartbeat(hb)) if hb.id == of && !hb.on_time_slot() && !hb.ping)
        })
        .count()
}

/// A sleeping node's watch while its anchor answers other nodes' bursts on
/// the anchor's home, the node's channel too, inside the watch and between:
/// each answer it hears times the anchor's slots by its timing, so the
/// node misses no watch, checks its anchor never, and each heartbeat it
/// hears in a watch comes within the lateness of the time expected
/// (spec "Relay choice", "Heartbeat").
#[test]
fn answers_time_the_watch() {
    let (r, s, x) = (0, 1, 2);
    let home = bark_proto::Channel::new(4).unwrap();
    let pinned = Config {
        switches: Switches {
            home_override: Some(home),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut h = Harness::powered(vec![
        node_with(0.0, false, 141, pinned),
        node_with(50.0, true, 142, Config::default()),
        node_with(-300.0, false, 143, pinned),
    ]);
    h.link(r, s);
    h.link(r, x);
    h.run_until(at(1000), |_| false);
    let rid = h.nodes[r].core.id();
    assert_eq!(h.nodes[s].core.anchor().map(|a| a.id), Some(rid));
    let t0 = h.now;
    // X asks every 5 s, as the app does while its map of who is in reach
    // is open; R answers one a heartbeat interval, on X's home, which is
    // R's and S's. S, asleep but in its watches and windows, hears few of
    // them: X asks on until S has heard three, an hour at least.
    let mut t = t0;
    while t < t0 + secs(3600) || answers_heard(&h, s, h.nodes[r].core.id(), t0) < 3 {
        assert!(t < t0 + secs(6 * 3600), "S heard too few answers");
        t += secs(5);
        h.run_until(t, |_| false);
        h.command(x, AppCommand::Scan);
    }
    h.run_until(t + secs(100), |_| false);
    let answered = h.nodes[r]
        .traces
        .iter()
        .filter(|(at, tr)| *at >= t0 && *tr == Trace::Answer)
        .count();
    assert!(answered > 200, "{answered}");
    let heard = answers_heard(&h, s, rid, t0);
    assert!(heard >= 3, "S heard {heard} answers");
    let w = watches(&h, s, t0);
    assert!(w.len() >= 20, "{w:?}");
    assert!(w.iter().all(|&(heard, _)| heard), "missed a watch: {w:?}");
    let lag = bark_proto::node::heartbeat_lag(&Config::default()).as_micros() as i32;
    assert!(w.iter().all(|&(_, o)| o.abs() <= lag), "{w:?}");
    assert_eq!(listens_of(&h, s, t0), 0);
}

/// A sleeping node whose anchor bursts from the app misses no watch: the
/// anchor's slots go on through its burst (spec "Heartbeat"). Its anchor
/// switched on again bursts and begins new slots: the node misses the old
/// ones, checks its anchor, hears its slot heartbeat and keeps it
/// (spec "Relay choice").
#[test]
fn a_sleeping_node_keeps_its_anchor_through_its_bursts() {
    let (r, s) = (0, 1);
    let mut h = Harness::powered(vec![
        node_with(0.0, false, 151, Config::default()),
        node_with(50.0, true, 152, Config::default()),
    ]);
    h.link(r, s);
    h.run_until(at(1000), |_| false);
    let rid = h.nodes[r].core.id();
    assert_eq!(h.nodes[s].core.anchor().map(|a| a.id), Some(rid));
    let t0 = h.now;
    for k in 0..10 {
        h.run_until(t0 + secs(97 * k), |_| false);
        h.command(r, AppCommand::Scan);
    }
    h.run_until(t0 + secs(1200), |_| false);
    let w = watches(&h, s, t0);
    assert!(w.len() >= 5 && w.iter().all(|&(heard, _)| heard), "{w:?}");
    assert_eq!(listens_of(&h, s, t0), 0);
    // Switched on again, with what it kept.
    let stored = h.nodes[r].stored;
    let config = Config {
        node: NodeFacts {
            position: pos(0.0, 0.0),
            stored,
            ..NodeFacts::DEFAULT
        },
        numbers: Numbers {
            boot_listen: secs(5),
            ..Numbers::DEFAULT
        },
        ..Config::default()
    };
    let t1 = h.now;
    h.reboot(r, Node::new(config, 151));
    assert_eq!(h.nodes[r].core.id(), rid);
    // Its slots moved: the watch widens until it hears where they are, or
    // the listen after the widest does.
    h.run_until(t1 + Config::default().numbers.boot_listen.mul(13), |_| {
        false
    });
    assert!(listens_of(&h, s, t1) <= 1);
    assert_eq!(h.nodes[s].core.anchor().map(|a| a.id), Some(rid), "kept");
    let late = watches(&h, s, t1 + Config::default().numbers.boot_listen.mul(12));
    assert!(
        !late.is_empty() && late.iter().all(|&(heard, _)| heard),
        "{late:?}"
    );
}

/// A sleeping node's beat that falls due while it watches for its anchor's
/// heartbeat goes when the watch has closed, never inside it: over hours of
/// beats and watches, on seeds where some fell due in one, no beat starts
/// in a watch (spec "Beats", "Relay choice").
#[test]
fn a_beat_waits_for_the_watch() {
    for seed in [151, 153, 155, 157] {
        let (r, s) = (0, 1);
        let mut h = Harness::powered(vec![node(0.0, false, seed), node(50.0, true, seed + 1)]);
        h.link(r, s);
        h.run_until(at(1000), |_| false);
        assert!(h.nodes[s].core.anchor().is_some(), "seed {seed}");
        h.run_until(at(1000 + 8 * 3600), |_| false);
        // Each watch from when it opened to when it heard the heartbeat or
        // closed without.
        let watched: Vec<(Instant, Instant)> = h.nodes[s]
            .traces
            .iter()
            .filter_map(|(t, x)| match x {
                Trace::AnchorWatch { listened, .. } => Some((*t - *listened, *t)),
                _ => None,
            })
            .collect();
        assert!(watched.len() > 100, "seed {seed}");
        let sent = beats(&h, s);
        for (from, to) in &watched {
            let inside: Vec<_> = sent.iter().filter(|b| b.0 >= *from && b.0 < *to).collect();
            assert!(
                inside.is_empty(),
                "seed {seed}: {inside:?} in {from:?}..{to:?}"
            );
        }
    }
}

/// Its anchor's frames lost to it for three rotations, a node widens its
/// watch and keeps the anchor, which it hears again. With every frame of
/// the anchor lost for good, another relay heard in a widened watch, or
/// in the listen after the widest, is taken (spec "Relay choice").
#[test]
fn an_anchor_s_heartbeats_lost() {
    for silent in [false, true] {
        let (r, q, s) = (0, 1, 2);
        let mut h = Harness::powered(vec![
            node(0.0, false, 161),
            node(300.0, false, 162),
            node(50.0, true, 163),
        ]);
        h.link(r, s);
        h.link(q, s);
        h.set_rssi(r, s, -80);
        h.set_rssi(q, s, -100);
        h.run_until(at(1000), |_| false);
        let (rid, qid) = (h.nodes[r].core.id(), h.nodes[q].core.id());
        assert_eq!(h.nodes[s].core.anchor().map(|a| a.id), Some(rid));
        h.lose = Some(Box::new(move |_, from, to, _| from == r && to == s));
        let t0 = h.now;
        if !silent {
            // Three rotations with no other relay to hear, and the anchor
            // is heard again.
            h.unlink(q, s);
            h.run_until(t0 + secs(3 * 195), |_| false);
            h.lose = None;
        }
        h.run_until(t0 + secs(2300), |_| false);
        assert_eq!(pings_of(&h, s, t0), 0);
        let then = if silent { qid } else { rid };
        assert_eq!(
            h.nodes[s].core.anchor().map(|a| a.id),
            Some(then),
            "silent {silent}"
        );
    }
}
