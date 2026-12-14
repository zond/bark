//! Firmware images spreading over the mesh (spec "Updates over the mesh"),
//! driven through real frames on the test medium, with a driver side that
//! keeps no bytes.

mod common;

use bark_proto::node::{NodeFacts, Numbers, Switches};
use bark_proto::update::{sweep_pieces, Image, FASTEST, GAP, PACE, SERVED_CHANNELS};
use bark_proto::wire::{Packet, Update};
use bark_proto::{AppCommand, Config, Instant, Node, Position, Trace, UpdateStore};
use common::{at, secs, Harness, Updates};

fn pos(east: f64) -> Position {
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(
        50.45,
        30.52 + east / (m_per_deg * 50.45f64.to_radians().cos()),
    )
}

fn relay(east: f64, seed: u64) -> Node {
    Node::new(
        Config {
            node: NodeFacts {
                position: pos(east),
                ..NodeFacts::DEFAULT
            },
            ..Config::default()
        },
        seed,
    )
}

/// A relay whose home channel is set.
fn relay_on(east: f64, seed: u64, home: u8) -> Node {
    Node::new(
        Config {
            node: NodeFacts {
                position: pos(east),
                ..NodeFacts::DEFAULT
            },
            switches: Switches {
                home_override: bark_proto::Channel::new(home),
                ..Switches::DEFAULT
            },
            ..Config::default()
        },
        seed,
    )
}

/// An image of three blocks: the table, a whole block and a short one.
const IMAGE: Image = Image {
    version: 2,
    blocks: 3,
    last: 7,
    key: 0,
};
const NEEDS: [usize; 3] = [1, 64, 7];

/// `n` relays that all hear each other, every one with the update's
/// driver side, node 0 told it holds [`IMAGE`] once the first rotations
/// are over.
fn mesh(n: usize) -> Harness<Node> {
    let mut h = Harness::new(
        (0..n)
            .map(|i| relay(100.0 * i as f64, i as u64 + 1))
            .collect(),
    );
    for a in 0..n {
        for b in a + 1..n {
            h.link(a, b);
        }
        h.nodes[a].updates = Some(Updates {
            needs: NEEDS.to_vec(),
            ..Updates::default()
        });
    }
    h.run_until(at(400), |_| false);
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    h.nodes[0].updates.as_mut().unwrap().holds_at = Some(h.now);
    h
}

fn update_frames(h: &Harness<Node>, i: usize) -> Vec<(Instant, bark_proto::Channel, u8)> {
    h.nodes[i]
        .sent
        .iter()
        .filter_map(|(t, f)| match Packet::decode(f.payload()) {
            Ok(Packet::Update(u)) => Some((
                *t,
                f.channel,
                match u {
                    Update::Piece { block, .. } => block,
                },
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn every_relay_comes_to_hold_the_image() {
    let mut h = mesh(4);
    let start = h.now;
    let done = h.run_until(start + secs(6 * 3600), |h| {
        h.nodes
            .iter()
            .all(|n| n.updates.as_ref().unwrap().holds_at.is_some())
    });
    assert!(done, "not every relay holds the image within six hours");
    for n in &h.nodes[1..4] {
        assert_eq!(n.core.image(), Some(IMAGE));
        let u = n.updates.as_ref().unwrap();
        assert_eq!(u.offered.first().map(|o| o.1), Some(IMAGE));
        // Never a piece twice, and only of the block gathered.
        let mut seen = std::collections::HashSet::new();
        for (_, p) in &u.pieces {
            assert!(seen.insert((p.block, p.index)), "piece handed twice");
        }
    }
    // The 72 pieces at most one a gap apart.
    let took = h.now.since(start);
    assert!(took >= GAP.mul(71), "faster than the gap: {took:?}");
    // Each learned of the image from a heartbeat's section.
    for n in &h.nodes[1..4] {
        assert!(n.sent.iter().any(|(_, f)| f.len > 13));
    }
}

/// A holder sends pieces on at most two channels in a pace
/// (spec "Updates over the mesh").
#[test]
fn update_frames_go_on_at_most_two_channels_in_a_pace() {
    let mut h = mesh(5);
    let start = h.now;
    h.run_until(start + secs(3 * 3600), |_| false);
    for i in 0..5 {
        let frames = update_frames(&h, i);
        for (k, &(t, c, _)) in frames.iter().enumerate() {
            let mut channels = std::collections::HashSet::new();
            channels.insert(c);
            for &(u, d, _) in &frames[k + 1..] {
                if u.since(t) >= PACE {
                    break;
                }
                channels.insert(d);
            }
            assert!(
                channels.len() <= SERVED_CHANNELS,
                "node {i}: update frames on {} channels within a pace",
                channels.len()
            );
        }
    }
}

#[test]
fn a_node_that_holds_the_image_is_offered_nothing_and_two_holders_share_the_pace() {
    let mut h = mesh(3);
    // Node 1 holds the same image already: it is offered nothing.
    h.deliver_app(1, UpdateStore::Holds(IMAGE));
    let start = h.now;
    h.run_until(start + secs(2 * 3600), |_| false);
    assert!(h.nodes[1].updates.as_ref().unwrap().offered.is_empty());
    // Node 2 gathers it from both.
    assert!(h.nodes[2].updates.as_ref().unwrap().holds_at.is_some());
    // On node 2's channel, home to all three, a holder that hears the
    // other's piece falls back to the pace: together they send at most
    // what one sends alone a gap apart, and a little over.
    let home = h.nodes[2].core.home();
    let done = h.nodes[2].updates.as_ref().unwrap().holds_at.unwrap();
    let frames: Vec<_> = (0..2).map(|i| update_frames(&h, i)).collect();
    let on = |i: usize| {
        frames[i]
            .iter()
            .filter(|f| f.1 == home && f.0 < done)
            .count() as u64
    };
    let fastest = done.since(start).as_micros() / GAP.as_micros();
    assert!(
        on(0) + on(1) <= fastest + fastest / 4 + 2,
        "{} + {} in {fastest} refills",
        on(0),
        on(1)
    );
}

/// Today's image: the table of two pieces and 27 blocks, the last of 40
/// pieces, and the pieces each block is made of.
fn todays_image() -> (Image, Vec<usize>) {
    let image = Image {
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

/// Today's image crosses one hop without loss far faster than a sweep at
/// the pace, the holders idle; and to the other nodes too within twelve
/// hours.
#[test]
fn todays_image_crosses_a_hop_in_about_one_sweep() {
    let (image, needs) = todays_image();
    let pieces: u64 = needs.iter().map(|&k| k as u64).sum();
    let sweep: u64 = needs
        .iter()
        .map(|&k| u64::from(sweep_pieces(k as u8)))
        .sum();
    let n = 4;
    let mut h = Harness::new(
        (0..n)
            .map(|i| relay(100.0 * i as f64, i as u64 + 1))
            .collect(),
    );
    for a in 0..n {
        for b in a + 1..n {
            h.link(a, b);
        }
        h.nodes[a].updates = Some(Updates {
            needs: needs.clone(),
            ..Updates::default()
        });
    }
    h.run_until(at(400), |_| false);
    h.deliver_app(0, UpdateStore::Holds(image));
    let start = h.now;
    let done = h.run_until(start + secs(12 * 3600), |h| {
        h.nodes[1..]
            .iter()
            .all(|n| n.updates.as_ref().unwrap().holds_at.is_some())
    });
    assert!(done, "not every relay holds the image within twelve hours");
    let first = h.nodes[1..]
        .iter()
        .filter_map(|n| n.updates.as_ref().unwrap().holds_at)
        .min()
        .unwrap();
    // Idle, the holders send as fast as their buckets refill, a full
    // frame's airtime at the cap, sharing them among the channels they
    // serve: no faster than the pieces at that rate, and far faster than
    // a sweep at the pace.
    let took = first.since(start).as_micros();
    assert!(
        took >= FASTEST.mul(pieces).as_micros() * 9 / 10,
        "{took} µs"
    );
    assert!(took < PACE.mul(sweep).as_micros() / 2, "{took} µs");
}

/// An idle holder alone on its home channel sends its pieces about a gap
/// apart, not a pace (spec "Updates over the mesh").
#[test]
fn an_idle_holder_alone_sends_a_gap_apart() {
    let mut h = mesh(2);
    let start = h.now;
    h.run_until(start + secs(1800), |_| false);
    let home = h.nodes[0].core.home();
    let times: Vec<Instant> = update_frames(&h, 0)
        .into_iter()
        .filter(|f| f.1 == home)
        .map(|f| f.0)
        .collect();
    assert!(times.len() > 20, "{}", times.len());
    let mut gaps: Vec<u64> = times
        .windows(2)
        .map(|w| w[1].since(w[0]).as_micros())
        .collect();
    gaps.sort_unstable();
    let median = gaps[gaps.len() / 2];
    assert!(
        median >= GAP.as_micros() && median < PACE.as_micros() / 2,
        "{median} µs"
    );
}

/// A line of three relays, each at home on its own channel, the last out
/// of the first's reach: the middle one serves the blocks it has decoded
/// before it holds the whole image, so the last gathers block by block
/// behind it (spec "Updates over the mesh").
#[test]
fn a_relay_serves_the_blocks_it_holds_before_the_whole_image() {
    let mut h = Harness::new(
        (0..3)
            .map(|i| relay_on(300.0 * i as f64, i as u64 + 7, 3 + i as u8))
            .collect(),
    );
    h.link(0, 1);
    h.link(1, 2);
    let (image, needs) = todays_image();
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: needs.clone(),
            ..Updates::default()
        });
    }
    h.run_until(at(400), |_| false);
    h.deliver_app(0, UpdateStore::Holds(image));
    let start = h.now;
    let done = h.run_until(start + secs(24 * 3600), |h| {
        h.nodes[2].updates.as_ref().unwrap().holds_at.is_some()
    });
    assert!(done, "the last relay does not hold the image within a day");
    let middle = h.nodes[1].updates.as_ref().unwrap().holds_at.unwrap();
    let last = h.nodes[2].updates.as_ref().unwrap();
    let first_piece = last.pieces.first().unwrap().0;
    assert!(
        first_piece < middle,
        "the last relay took its first piece only once the middle held the whole image"
    );
    // The middle's heartbeats said what it held as it grew.
    let complete: Vec<u8> = h.nodes[1]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
        .filter_map(|(_, f)| section(f))
        .map(|s| s.complete)
        .collect();
    assert!(complete.windows(2).all(|w| w[0] <= w[1]), "{complete:?}");
    assert!(complete.iter().any(|&c| c > 0 && c < 28), "{complete:?}");
}

/// A block that fails its hash is gathered again, and a node serves and
/// counts only the blocks that passed.
#[test]
fn a_block_that_fails_its_hash_is_gathered_again_and_not_served() {
    let mut h = Harness::new(
        (0..3)
            .map(|i| relay_on(300.0 * i as f64, i as u64 + 11, 3 + i as u8))
            .collect(),
    );
    h.link(0, 1);
    h.link(1, 2);
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: NEEDS.to_vec(),
            ..Updates::default()
        });
    }
    h.nodes[1].updates.as_mut().unwrap().fail_once = Some(1);
    h.run_until(at(400), |_| false);
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let start = h.now;
    let done = h.run_until(start + secs(10 * 3600), |h| {
        h.nodes[1..]
            .iter()
            .all(|n| n.updates.as_ref().unwrap().holds_at.is_some())
    });
    assert!(done, "not every relay holds the image");
    // Block 1 was handed twice over at the middle: 64 pieces, then 64 more.
    let ones = h.nodes[1]
        .updates
        .as_ref()
        .unwrap()
        .pieces
        .iter()
        .filter(|(_, p)| p.block == 1)
        .count();
    assert_eq!(ones, 128);
    // Nothing of block 1 went from the middle before it passed.
    let passed = h.nodes[1].updates.as_ref().unwrap().passed[1].unwrap();
    assert!(h.nodes[1].sent.iter().all(|(t, f)| {
        !matches!(
            Packet::decode(f.payload()),
            Ok(Packet::Update(Update::Piece { block: 1, .. }))
        ) || *t > passed
    }));
}

/// A sleepy node gathers from its anchor: its beats say what it lacks, the
/// anchor sends after its slot heartbeat on its home channel, and the node
/// listens for that frame (spec "Updates over the mesh").
#[test]
fn a_sleepy_node_gathers_after_its_anchor_s_slot_heartbeats() {
    let boot = Config::default().numbers.boot_listen;
    let anchor = Node::new(
        Config {
            node: NodeFacts {
                position: pos(0.0),
                ..NodeFacts::DEFAULT
            },
            numbers: Numbers {
                boot_listen: secs(5),
                ..Numbers::DEFAULT
            },
            ..Config::default()
        },
        21,
    );
    let sleepy = Node::new(
        Config {
            node: NodeFacts {
                position: pos(50.0),
                ..NodeFacts::DEFAULT
            },
            numbers: Numbers {
                boot_listen: boot,
                ..Numbers::DEFAULT
            },
            ..Config::default()
        },
        22,
    );
    let mut h = Harness::powered(vec![(anchor, true), (sleepy, false)]);
    h.link(0, 1);
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: NEEDS.to_vec(),
            ..Updates::default()
        });
    }
    h.run_until(at(1200), |_| false);
    assert!(
        h.nodes[1].core.anchor().is_some(),
        "the sleepy node has an anchor"
    );
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let start = h.now;
    let done = h.run_until(start + secs(12 * 3600), |h| {
        h.nodes[1].updates.as_ref().unwrap().holds_at.is_some()
    });
    assert!(
        done,
        "the sleepy node does not hold the image within twelve hours"
    );
    // A run a rotation of the anchor, the pieces the pace gives its home
    // channel in one, 9 in the shortest of 130 s: the image's 72 pieces
    // and the loss margin within 12 of the longest rotations, 195 s
    // (spec "Heartbeat").
    let took = h.nodes[1]
        .updates
        .as_ref()
        .unwrap()
        .holds_at
        .unwrap()
        .since(start);
    assert!(took.as_micros() <= 12 * 195_000_000, "{took:?}");
    // Its beats carried its section, and every piece it took came in a
    // run after one of its anchor's heartbeats on its channel: 14 pieces
    // at most, of 138.6 ms and a check each.
    assert!(h.nodes[1].sent.iter().any(|(_, f)| {
        matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))) && section(f).is_some()
    }));
    let home = h.nodes[0].core.home();
    let beats: Vec<Instant> = h.nodes[0]
        .sent
        .iter()
        .filter(|(_, f)| f.channel == home)
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
        .map(|(t, _)| *t)
        .collect();
    let after_slot = h.nodes[1]
        .updates
        .as_ref()
        .unwrap()
        .pieces
        .iter()
        .filter(|(t, _)| beats.iter().any(|b| *t > *b && t.since(*b) < secs(3)))
        .count();
    assert_eq!(after_slot, NEEDS.iter().sum::<usize>());
    // It traced each listen for a piece, just after one of those
    // heartbeats.
    let listens: Vec<Instant> = h.nodes[1]
        .traces
        .iter()
        .filter(|(_, t)| *t == Trace::PieceListen)
        .map(|(t, _)| *t)
        .collect();
    assert!(!listens.is_empty(), "no listen traced");
    assert!(listens
        .iter()
        .all(|l| beats.iter().any(|b| *l > *b && l.since(*b) < secs(1))));
}

/// A sleepy node wakes for its anchor's slot heartbeats only, so a second
/// holder on the same home channel sends it nothing: the node's address,
/// its anchor's position, says whose it is (spec "Updates over the mesh").
#[test]
fn only_its_anchor_streams_to_a_sleepy_node() {
    let holder = |east, seed| {
        Node::new(
            Config {
                node: NodeFacts {
                    position: pos(east),
                    ..NodeFacts::DEFAULT
                },
                numbers: Numbers {
                    boot_listen: secs(5),
                    ..Numbers::DEFAULT
                },
                switches: Switches {
                    home_override: bark_proto::Channel::new(4),
                    ..Switches::DEFAULT
                },
            },
            seed,
        )
    };
    let sleepy = Node::new(
        Config {
            node: NodeFacts {
                position: pos(50.0),
                ..NodeFacts::DEFAULT
            },
            ..Config::default()
        },
        23,
    );
    let mut h = Harness::powered(vec![
        (holder(0.0, 21), true),
        (holder(100.0, 22), true),
        (sleepy, false),
    ]);
    h.link(0, 1);
    h.link(0, 2);
    h.link(1, 2);
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: NEEDS.to_vec(),
            ..Updates::default()
        });
    }
    h.run_until(at(1200), |_| false);
    let anchor = h.nodes[2]
        .core
        .anchor()
        .expect("the sleepy node has an anchor");
    let other = (0..2)
        .find(|&i| h.nodes[i].core.address() != anchor.position)
        .unwrap();
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    h.deliver_app(1, UpdateStore::Holds(IMAGE));
    let done = h.run_until(h.now + secs(12 * 3600), |h| {
        h.nodes[2].updates.as_ref().unwrap().holds_at.is_some()
    });
    assert!(done, "the sleepy node does not hold the image");
    assert!(!update_frames(&h, 1 - other).is_empty());
    assert_eq!(update_frames(&h, other), vec![]);
}

/// With nothing changing, a node's heartbeats carry its section for one
/// rotation an hour (spec "Updates over the mesh").
#[test]
fn a_section_rides_one_rotation_an_hour_when_nothing_changes() {
    let mut h = mesh(2);
    h.deliver_app(1, UpdateStore::Holds(IMAGE));
    let start = h.now;
    h.run_until(start + secs(5 * 3600 / 2), |_| false);
    let beats = |with: bool| {
        h.nodes[0]
            .sent
            .iter()
            .filter(|(t, _)| *t >= start)
            .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
            .filter(|(_, f)| section(f).is_some() == with)
            .count()
    };
    // A rotation in each of the three hours begun, 13 heartbeats each.
    assert_eq!(beats(true), 39);
    assert!(beats(false) > 600, "{}", beats(false));
}

/// A quota that falls short by lost pieces is made up: the holder goes on
/// with fresh pieces of the block until the gatherer's section shows it
/// complete, and is never silent while it lacks a block the holder has
/// (spec "Updates over the mesh").
#[test]
fn a_quota_short_by_lost_pieces_is_made_up() {
    let mut h = mesh(2);
    // Lose the first 30 pieces of block 1 on their way to node 1.
    let mut lost = 0;
    h.lose = Some(Box::new(move |_, from, to, bytes| {
        let piece = matches!(
            Packet::decode(bytes),
            Ok(Packet::Update(Update::Piece { block: 1, .. }))
        );
        if from == 0 && to == 1 && piece && lost < 30 {
            lost += 1;
            return true;
        }
        false
    }));
    let start = h.now;
    let done = h.run_until(start + secs(3600), |h| {
        h.nodes[1].updates.as_ref().unwrap().holds_at.is_some()
    });
    assert!(done, "the gatherer does not hold the image within an hour");
    let frames = update_frames(&h, 0);
    let longest = frames
        .windows(2)
        .map(|w| w[1].0.since(w[0].0))
        .max()
        .unwrap();
    assert!(longest <= PACE.mul(2), "silent for {longest:?}");
    // Block 1's quota, 80, and its tail at the pace until it decoded.
    let ones: Vec<Instant> = frames.iter().filter(|f| f.2 == 1).map(|f| f.0).collect();
    let quota = usize::from(sweep_pieces(64));
    assert!(ones.len() > quota, "{} of block 1", ones.len());
    assert!(ones[quota..].windows(2).all(|w| w[1].since(w[0]) >= PACE));
}

/// A relay that runs version `version` and holds no image.
fn relay_running(east: f64, seed: u64, home: u8, version: u32) -> Node {
    Node::new(
        Config {
            node: NodeFacts {
                position: pos(east),
                version,
                ..NodeFacts::DEFAULT
            },
            switches: Switches {
                home_override: bark_proto::Channel::new(home),
                ..Switches::DEFAULT
            },
            ..Config::default()
        },
        seed,
    )
}

/// The heartbeats node `i` sent that carried a section, and their channels.
fn sectioned(h: &Harness<Node>, i: usize) -> Vec<(Instant, bark_proto::Channel)> {
    h.nodes[i]
        .sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
        .filter(|(_, f)| section(f).is_some())
        .map(|(t, f)| (*t, f.channel))
        .collect()
}

/// The longest rotation of heartbeats, 13 of the longest interval, and
/// the most a heartbeat waits behind its slot (spec "Heartbeat").
fn longest_rotation() -> bark_proto::Duration {
    let c = Config::default();
    c.numbers.heartbeat_max.mul(13) + bark_proto::node::heartbeat_lag(&c)
}

/// Boot is a change: a node that knows the version it runs and holds no
/// image tells it in every heartbeat of its first rotation, on every
/// channel, and then not again within the hour
/// (spec "Updates over the mesh").
#[test]
fn boot_carries_the_section_for_a_rotation() {
    let mut h = Harness::new(vec![
        relay_running(0.0, 31, 3, 13),
        relay_running(100.0, 32, 5, 0),
    ]);
    h.link(0, 1);
    h.run_until(at(3000), |_| false);
    let told = sectioned(&h, 0);
    let channels: std::collections::HashSet<_> = told.iter().map(|t| t.1).collect();
    assert_eq!(told.len(), 13, "{told:?}");
    assert_eq!(channels.len(), 13);
    assert!(told.iter().all(|t| t.0 < at(200)), "{told:?}");
    let s = h.nodes[0]
        .sent
        .iter()
        .find_map(|(_, f)| section(f))
        .unwrap();
    assert_eq!((s.runs, s.image), (13, None));
    // A node that knows nothing to tell tells nothing.
    assert!(sectioned(&h, 1).is_empty());
}

/// A gatherer says what it lacks every rotation on its helper's home
/// channel, and on the other channels only when it changes or hourly
/// (spec "Updates over the mesh").
#[test]
fn a_gatherer_s_section_rides_on_its_helper_s_channel_each_rotation() {
    let (image, needs) = todays_image();
    let mut h = Harness::new(vec![relay_on(0.0, 41, 3), relay_on(100.0, 42, 5)]);
    h.link(0, 1);
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: needs.clone(),
            ..Updates::default()
        });
    }
    h.run_until(at(400), |_| false);
    h.deliver_app(0, UpdateStore::Holds(image));
    let start = h.now;
    let done = h.run_until(start + secs(12 * 3600), |h| {
        h.nodes[1].updates.as_ref().unwrap().holds_at.is_some()
    });
    assert!(
        done,
        "the gatherer does not hold the image within twelve hours"
    );
    let u = h.nodes[1].updates.as_ref().unwrap();
    let (first, held) = (u.pieces.first().unwrap().0, u.holds_at.unwrap());
    let told = sectioned(&h, 1);
    let on = |c: u8| {
        told.iter()
            .filter(|t| t.1 == common::ch(c) && t.0 > first && t.0 < held)
            .map(|t| t.0)
            .collect::<Vec<_>>()
    };
    let helper = on(3);
    let gaps = helper.windows(2).map(|w| w[1].since(w[0]));
    assert!(
        gaps.clone().all(|g| g <= longest_rotation()),
        "{:?}",
        gaps.max()
    );
    // Elsewhere, a rotation for each block completed and hourly.
    let hours = held.since(first).as_micros().div_ceil(3_600_000_000) as usize;
    let elsewhere = on(7).len();
    assert!(
        elsewhere <= usize::from(image.blocks) + hours && elsewhere < helper.len(),
        "{elsewhere} against {} blocks, {hours} h and {} on the helper's",
        image.blocks,
        helper.len()
    );
}

/// A holder that hears sections naming nothing as new as its image
/// answers with a rotation of its own, once a rotation however many lag
/// (spec "Updates over the mesh").
#[test]
fn a_holder_answers_a_lagging_neighbour_once_a_rotation() {
    let mut h = Harness::new(vec![
        relay_on(0.0, 51, 3),
        relay_running(100.0, 52, 5, 1),
        relay_running(200.0, 53, 6, 1),
        relay_running(300.0, 54, 7, 1),
        relay_running(400.0, 55, 8, 1),
    ]);
    for a in 0..5 {
        for b in a + 1..5 {
            h.link(a, b);
        }
    }
    // Three switched on together, one later, none taking images.
    for (i, s) in [(1, 1000), (2, 1005), (3, 1010), (4, 2000)] {
        h.start_at(i, at(s));
    }
    h.run_until(at(400), |_| false);
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    h.run_until(at(3000), |_| false);
    let told = sectioned(&h, 0);
    let between = |a: u64, b: u64| told.iter().filter(|t| t.0 >= at(a) && t.0 < at(b)).count();
    assert_eq!(between(400, 1000), 13, "the rotation after Holds");
    assert_eq!(between(1000, 2000), 13, "one answer to the three");
    assert_eq!(between(2000, 3000), 13, "one answer to the fourth");
}

/// A gatherer at home on channel 5 that hears only a holder at home on 3,
/// which hears another holder at home on 5 out of the gatherer's reach:
/// the holder on 3 streams to it on 5, and does so as well
/// where the gatherer hears the holder on 5 too, since no relay leaves a
/// gatherer to another (spec "Updates over the mesh").
#[test]
fn a_gatherer_that_hears_only_a_holder_elsewhere_is_served() {
    for hears_home in [false, true] {
        let mut h = Harness::new(vec![
            relay_on(0.0, 61, 5),
            relay_on(300.0, 62, 3),
            relay_on(600.0, 63, 5),
        ]);
        h.link(0, 1);
        h.link(1, 2);
        if hears_home {
            h.link(0, 2);
        }
        for n in &mut h.nodes {
            n.updates = Some(Updates {
                needs: NEEDS.to_vec(),
                ..Updates::default()
            });
        }
        h.run_until(at(400), |_| false);
        h.deliver_app(1, UpdateStore::Holds(IMAGE));
        h.deliver_app(2, UpdateStore::Holds(IMAGE));
        let start = h.now;
        let done = h.run_until(start + secs(2 * 3600), |h| {
            h.nodes[0].updates.as_ref().unwrap().holds_at.is_some()
        });
        assert!(done, "hears the holder at home {hears_home}: not served");
        let on_5 = update_frames(&h, 1)
            .iter()
            .filter(|f| f.1 == common::ch(5))
            .count();
        assert!(on_5 > 0, "hears the holder at home {hears_home}: none on 5");
    }
}

/// A holder streams today's image to one gatherer, pieces on the
/// gatherer's home channel. They are the gatherer's own traffic and would
/// follow it to any channel, so it does not count them as busy and stays
/// (spec "Busy estimate"). The pieces take about 1 % of the air there, so
/// counted they would hold the home's share near it. A home reading that
/// catches a heartbeat of the holder counts, as it should: the share peaks
/// at most at those readings' weights and fades.
#[test]
fn a_gatherer_does_not_flee_the_pieces_sent_to_it() {
    use bark_proto::tables::busy::{percent, ONE};
    use bark_proto::Trace;
    let (image, needs) = todays_image();
    let mut h = Harness::new(vec![relay(0.0, 1), relay(100.0, 2)]);
    h.link(0, 1);
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: needs.clone(),
            ..Updates::default()
        });
    }
    h.run_until(at(400), |_| false);
    h.deliver_app(0, UpdateStore::Holds(image));
    let start = h.now;
    let mut most = 0;
    let mut t = start;
    let mut done = false;
    while !done && t < start + secs(12 * 3600) {
        t += secs(60);
        done = h.run_until(t, |h| {
            h.nodes[1].updates.as_ref().unwrap().holds_at.is_some()
        });
        let r = &h.nodes[1].core;
        most = most.max(r.busy().fraction(r.home()));
    }
    assert!(done, "the image did not arrive within twelve hours");
    let moves = h.nodes[1]
        .traces
        .iter()
        .filter(|(t, tr)| *t >= start && matches!(tr, Trace::HomeChannelMoved { .. }))
        .count();
    println!(
        "home busy at most {:.2} %, {moves} moves",
        most as f64 * 100.0 / ONE as f64
    );
    assert_eq!(moves, 0, "the gatherer moved");
    let home = h.nodes[1].core.home();
    let reads: Vec<Instant> = h.nodes[1]
        .checks
        .iter()
        .filter(|(_, _, a, _)| *a == bark_proto::Action::Rssi(home))
        .map(|(_, end, _, _)| *end)
        .collect();
    // The home readings that caught a frame of the holder other than a
    // piece: its heartbeats, which are not the gatherer's own traffic.
    let caught: Vec<(Instant, bool)> = h.nodes[0]
        .sent
        .iter()
        .filter(|(_, f)| f.channel == home)
        .filter_map(|(t, f)| {
            let air = bark_proto::radio::time_on_air(f.len, f.preamble_symbols);
            let read = reads.iter().find(|&&r| r >= *t && r < *t + air)?;
            let packet = Packet::decode(f.payload());
            let piece = matches!(packet, Ok(Packet::Update(Update::Piece { .. })));
            let heartbeat = matches!(packet, Ok(Packet::Heartbeat(_)));
            (!piece).then_some((*read, heartbeat))
        })
        .collect();
    assert!(
        caught.iter().all(|&(_, heartbeat)| heartbeat),
        "a busy reading other than the holder's heartbeat: {caught:?}"
    );
    // Each one's weight in the running mean is one over the readings so
    // far, and the pieces add nothing to it.
    let weights: u32 = caught
        .iter()
        .map(|&(read, _)| ONE / reads.iter().filter(|&&r| r <= read).count() as u32 + 1)
        .sum();
    assert!(most <= weights, "at most {most}, the heartbeats' {weights}");
    let r = &h.nodes[1].core;
    let last = r.busy().fraction(r.home());
    assert!(last < percent(1) / 2, "the gatherer counts its own pieces");
}

/// A version far above any release, as a forged or mis-built section
/// names it.
const FORGED: u32 = 0x7fff_ffff;

/// A line: node 0 holds [`IMAGE`] once told, node 1 hears it and node 2,
/// node 2 hears only node 1. Each relay has the update's driver side.
fn line() -> Harness<Node> {
    let mut h = Harness::new(vec![
        relay_on(0.0, 1, 3),
        relay_on(100.0, 2, 5),
        relay_on(200.0, 3, 7),
    ]);
    h.link(0, 1);
    h.link(1, 2);
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: NEEDS.to_vec(),
            ..Updates::default()
        });
    }
    h.run_until(at(400), |_| false);
    h
}

/// A section naming [`FORGED`] and the blocks `complete`.
fn forged(complete: u8) -> bark_proto::update::Section {
    bark_proto::update::Section {
        runs: 1,
        image: Some(Image {
            version: FORGED,
            ..IMAGE
        }),
        complete,
        have: 0,
    }
}

/// The update's section of the heartbeat `f`, if it is one with a
/// section.
fn section(f: &bark_proto::event::Frame) -> Option<bark_proto::update::Section> {
    match Packet::decode(f.payload()) {
        Ok(Packet::Heartbeat(hb)) => hb.section,
        _ => None,
    }
}

/// Node `i`'s last heartbeat with `section` in place of its own, put on
/// the air on node 1's home channel until node 1 has heard it once.
fn forge(h: &mut Harness<Node>, i: usize, section: bark_proto::update::Section) {
    let (_, sent) = h.nodes[i]
        .sent
        .iter()
        .rev()
        .find(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
        .expect("a heartbeat");
    let mut f = *sent;
    let Ok(Packet::Heartbeat(hb)) = Packet::decode(sent.payload()) else {
        unreachable!()
    };
    let home = h.nodes[1].core.home();
    let forged = Packet::Heartbeat(bark_proto::wire::Heartbeat {
        section: Some(section),
        sent: bark_proto::wire::sent_bits(home),
        ..hb
    });
    f.len = forged.encode(&mut f.bytes).expect("a heartbeat encodes") as u8;
    f.channel = home;
    let before = h.nodes[1].received.len();
    let heard = |h: &Harness<Node>| {
        h.nodes[1].received[before..]
            .iter()
            .any(|r| r.1 == f.payload())
    };
    for _ in 0..100 {
        h.inject(i, f);
        h.run_for(secs(1));
        if heard(h) {
            return;
        }
    }
    panic!("node 1 never heard the forged heartbeat");
}

fn offered_forged(h: &Harness<Node>, i: usize) -> bool {
    let u = h.nodes[i].updates.as_ref().unwrap();
    u.offered.iter().any(|o| o.1.version == FORGED)
}

/// Every relay but the first holder came to hold the release within six
/// hours of node 0's, and gathers nothing.
fn release_everywhere(h: &mut Harness<Node>) {
    let done = h.run_until(h.now + secs(6 * 3600), |h| {
        h.nodes[1..]
            .iter()
            .all(|n| n.updates.as_ref().unwrap().holds_at.is_some())
    });
    assert!(done, "the release did not reach every relay");
    for (i, n) in h.nodes.iter().enumerate() {
        assert_eq!(n.core.image(), Some(IMAGE), "node {i}");
        assert_eq!(n.core.gathering(), None, "node {i} gathers");
    }
}

/// A section naming a version far above the release, from a node that
/// holds none of its blocks, offers nothing
/// (spec "Updates over the mesh").
#[test]
fn a_section_of_a_node_that_holds_no_block_offers_nothing() {
    let mut h = line();
    forge(&mut h, 2, forged(0));
    h.run_for(secs(60));
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    release_everywhere(&mut h);
    assert!(!offered_forged(&h, 1), "offered the forged version");
}

/// A forged section that claims the table of a version far above the
/// release is offered, but holds nothing back: the release that follows
/// still reaches every relay, and no relay passes the forged version on
/// (spec "Updates over the mesh").
#[test]
fn a_forged_holder_does_not_hold_the_release_back() {
    let mut h = line();
    forge(&mut h, 2, forged(1));
    h.run_for(secs(60));
    assert!(offered_forged(&h, 1));
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    release_everywhere(&mut h);
    // Node 0 hears only node 1, which never held a block of it.
    assert!(!offered_forged(&h, 0), "the forged version spread");
}

/// The lease of a relay in this harness, at most two worst-case rotations
/// and a heartbeat's lateness.
fn longest_lease() -> bark_proto::Duration {
    longest_rotation().mul(2)
}

/// An image nobody holds, claimed once and kept in the table, is sought a
/// lease at a time, its table never coming, and never gathered: nothing
/// begins the store (spec "Updates over the mesh").
#[test]
fn an_image_nobody_holds_is_sought_a_lease_at_a_time() {
    let mut h = line();
    forge(&mut h, 2, forged(1));
    let start = h.now;
    let mut stretch: Option<Instant> = None;
    let mut longest = bark_proto::Duration::ZERO;
    while h.now < start + secs(3 * 3600) {
        h.run_for(secs(10));
        let seeking = h.nodes[1].core.seeking().map(|i| i.version);
        match (seeking, stretch) {
            (Some(FORGED), None) => stretch = Some(h.now),
            (Some(FORGED), Some(_)) => {}
            (_, Some(t)) => {
                longest = longest.max(h.now.since(t));
                stretch = None;
            }
            (_, None) => {}
        }
        assert_eq!(h.nodes[1].core.gathering(), None);
    }
    let u = h.nodes[1].updates.as_ref().unwrap();
    let seeks = u.sought.iter().filter(|s| s.1.version == FORGED).count();
    assert!(seeks >= 3, "sought {seeks} times in three hours");
    assert!(longest <= longest_lease() + secs(10), "{longest:?}");
    assert!(u.pieces.is_empty(), "a piece of it went to the driver");
}

/// A gather that is fed holds its place: a claimant naming ever newer
/// versions begins no seek, resets none of its progress, and the image
/// comes whole (spec "Updates over the mesh").
#[test]
fn a_fed_gather_is_not_left_for_a_claim() {
    let mut h = line();
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let gathers = |h: &Harness<Node>| h.nodes[1].core.gathering().is_some_and(|g| g.1 >= 2);
    assert!(h.run_until(h.now + secs(3600), gathers));
    for k in 1..=5 {
        let mut claim = forged(1);
        claim.image = Some(Image {
            version: FORGED - 10 + k,
            ..IMAGE
        });
        forge(&mut h, 2, claim);
        h.run_for(secs(30));
    }
    assert!(h.run_until(h.now + secs(3600), |h| {
        h.nodes[1].updates.as_ref().unwrap().holds_at.is_some()
    }));
    let u = h.nodes[1].updates.as_ref().unwrap();
    let whole = u.holds_at.unwrap();
    assert!(
        u.sought.iter().all(|s| s.1 == IMAGE || s.0 >= whole),
        "a claim sought while it gathered: {:?}",
        u.sought
    );
    assert_eq!(u.sought.iter().filter(|s| s.1 == IMAGE).count(), 1);
}

/// An image that fails as it is staged ends its gather and counts no
/// more: its holders' offers begin no seek of it again (spec "Updates over
/// the mesh").
#[test]
fn an_image_that_fails_as_it_is_staged_counts_no_more() {
    let mut h = line();
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let gathers = |h: &Harness<Node>| h.nodes[1].core.gathering().is_some();
    assert!(h.run_until(h.now + secs(3600), gathers));
    h.deliver_app(1, UpdateStore::Rejected(IMAGE.version));
    assert_eq!(h.nodes[1].core.gathering(), None);
    h.run_for(secs(2 * 3600));
    let u = h.nodes[1].updates.as_ref().unwrap();
    assert_eq!(u.sought.iter().filter(|s| s.1 == IMAGE).count(), 1);
    assert_eq!(h.nodes[1].core.seeking(), None);
    assert_eq!(h.nodes[1].core.gathering(), None);
}

/// A gather goes unfed an hour, a lease and a heartbeat's lateness before
/// a seek may begin beside it: 3 990.9 s at the design's timing (spec
/// "Updates over the mesh").
#[test]
fn a_gather_is_fed_within_an_hour_and_a_lease() {
    let c = Config::default();
    let s = |d: bark_proto::Duration| d.as_micros() / 1_000_000;
    assert_eq!(s(bark_proto::update::fed_within(&c)), 3_990);
}

/// An anchor whose slot heartbeat on its home channel falls while its
/// burst runs begins no run of pieces after it; a rotation later it does
/// (spec "Heartbeat", "Updates over the mesh").
#[test]
fn a_burst_begins_no_run_of_pieces() {
    let anchor = Node::new(
        Config {
            node: NodeFacts {
                position: pos(0.0),
                ..NodeFacts::DEFAULT
            },
            numbers: Numbers {
                boot_listen: secs(5),
                ..Numbers::DEFAULT
            },
            ..Config::default()
        },
        21,
    );
    let sleepy = Node::new(
        Config {
            node: NodeFacts {
                position: pos(50.0),
                ..NodeFacts::DEFAULT
            },
            ..Config::default()
        },
        22,
    );
    let mut h = Harness::powered(vec![(anchor, true), (sleepy, false)]);
    h.link(0, 1);
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: NEEDS.to_vec(),
            ..Updates::default()
        });
    }
    h.run_until(at(1200), |_| false);
    assert!(h.nodes[1].core.anchor().is_some());
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let some = |h: &Harness<Node>| !h.nodes[1].updates.as_ref().unwrap().pieces.is_empty();
    assert!(h.run_until(h.now + secs(600), some));
    let home = h.nodes[0].core.home();
    let pieces_on_home = |h: &Harness<Node>, from: Instant, to: Instant| {
        h.nodes[0]
            .sent
            .iter()
            .filter(|(t, f)| *t >= from && *t < to && f.channel == home)
            .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Update(_))))
            .count()
    };
    let slot_on_home = |h: &Harness<Node>, after: Instant| {
        h.nodes[0]
            .sent
            .iter()
            .filter(|(t, f)| *t > after && f.channel == home)
            .find(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(hb)) if hb.on_time_slot()))
            .map(|(t, _)| *t)
    };
    // Its last slot on its home: the next comes a rotation of its slots
    // later, as late as its lateness.
    let last = h.nodes[0]
        .sent
        .iter()
        .filter(|(_, f)| f.channel == home)
        .rfind(
            |(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(hb)) if hb.on_time_slot()),
        )
        .map(|(t, _)| *t)
        .expect("a slot on its home");
    let interval = bark_proto::node::heartbeat_interval(h.nodes[0].core.id(), &Config::default());
    let rotation = interval.mul(bark_proto::CHANNELS as u64);
    let mut next = last + rotation;
    while next < h.now + secs(2) {
        next += rotation;
    }
    h.run_until(next - secs(1), |_| false);
    assert!(
        h.nodes[1].updates.as_ref().unwrap().holds_at.is_none(),
        "still gathering"
    );
    h.command(0, AppCommand::Scan);
    h.run_until(next + secs(6), |_| false);
    let slot = slot_on_home(&h, next - secs(1)).expect("its slot goes on");
    assert!(slot < next + secs(1), "{slot:?} against {next:?}");
    assert_eq!(
        pieces_on_home(&h, slot, slot + secs(4)),
        0,
        "no run in the burst"
    );
    let after = next + interval.mul(bark_proto::CHANNELS as u64);
    h.run_until(after + secs(6), |_| false);
    let slot = slot_on_home(&h, after - secs(1)).expect("the next rotation's slot");
    assert!(
        pieces_on_home(&h, slot, slot + secs(4)) > 0,
        "a run after it"
    );
}

/// A relay whose driver finds that no table of [`IMAGE`] proves, as a
/// forged one would not: each failed check ends its seek, so that one
/// seek costs one check, the image is sought again a lease at a time, and
/// nothing begins its store; no piece of another block goes to its driver
/// (spec "Updates over the mesh").
#[test]
fn a_table_that_fails_its_proof_ends_its_seek() {
    let mut h = line();
    h.nodes[1].updates.as_mut().unwrap().forged = Some(IMAGE.version);
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let start = h.now;
    let mut stretch: Option<Instant> = None;
    let mut longest = bark_proto::Duration::ZERO;
    while h.now < start + secs(3 * 3600) {
        h.run_for(secs(10));
        match (h.nodes[1].core.seeking(), stretch) {
            (Some(_), None) => stretch = Some(h.now),
            (None, Some(t)) => {
                longest = longest.max(h.now.since(t));
                stretch = None;
            }
            _ => {}
        }
        assert_eq!(h.nodes[1].core.gathering(), None);
        // A seek ends at its failed check, not at its lease: the one image
        // is sought again only after a lease's rest.
        let u = h.nodes[1].updates.as_ref().unwrap();
        if u.proofs.last().is_some_and(|p| h.now.since(p.0) < secs(10)) {
            assert_eq!(h.nodes[1].core.seeking(), None, "at {:?}", h.now);
        }
    }
    let u = h.nodes[1].updates.as_ref().unwrap();
    let seeks = u.sought.iter().filter(|s| s.1 == IMAGE).count();
    let failed = u.proofs.iter().filter(|p| p.1 == IMAGE && !p.2).count();
    assert!(seeks >= 3, "sought {seeks} times in three hours");
    assert!(
        failed >= seeks - 1,
        "{failed} checks failed in {seeks} seeks"
    );
    // At most one check between a seek and the next.
    let seek_times: Vec<Instant> = u.sought.iter().map(|s| s.0).collect();
    for w in seek_times.windows(2) {
        let checks = u
            .proofs
            .iter()
            .filter(|p| p.0 >= w[0] && p.0 < w[1])
            .count();
        assert!(checks <= 1, "{checks} checks in the seek from {:?}", w[0]);
    }

    assert!(longest <= longest_lease() + secs(10), "{longest:?}");
    assert!(u.begun.is_empty(), "the store began {:?}", u.begun);
    assert!(u.pieces.iter().all(|p| p.1.block == 0));
    // Node 2 hears only node 1, which never offered the image.
    assert!(h.nodes[2].updates.as_ref().unwrap().offered.is_empty());
}

/// A sleepy node that seeks listens after its anchor's slot heartbeat,
/// where the anchor's pieces come, and every beat it sends while it seeks
/// carries its section: here a table that never proves, so that each seek
/// lasts its lease (spec "Updates over the mesh").
#[test]
fn a_sleepy_node_that_seeks_listens_after_its_anchor_s_heartbeat() {
    let anchor = Node::new(
        Config {
            node: NodeFacts {
                position: pos(0.0),
                ..NodeFacts::DEFAULT
            },
            numbers: Numbers {
                boot_listen: secs(5),
                ..Numbers::DEFAULT
            },
            ..Config::default()
        },
        21,
    );
    let sleepy = Node::new(
        Config {
            node: NodeFacts {
                position: pos(50.0),
                ..NodeFacts::DEFAULT
            },
            ..Config::default()
        },
        22,
    );
    let mut h = Harness::powered(vec![(anchor, true), (sleepy, false)]);
    h.link(0, 1);
    for n in &mut h.nodes {
        n.updates = Some(Updates {
            needs: NEEDS.to_vec(),
            ..Updates::default()
        });
    }
    h.nodes[1].updates.as_mut().unwrap().forged = Some(IMAGE.version);
    h.run_until(at(1200), |_| false);
    assert!(h.nodes[1].core.anchor().is_some());
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let start = h.now;
    // Each stretch of seeking, sampled.
    let mut seeking: Vec<(Instant, Instant)> = Vec::new();
    while h.now < start + secs(4 * 3600) {
        h.run_for(secs(1));
        if h.nodes[1].core.seeking().is_some() {
            match seeking.last_mut() {
                Some(s) if s.1 + secs(1) >= h.now => s.1 = h.now,
                _ => seeking.push((h.now, h.now)),
            }
        }
    }
    assert!(seeking.len() >= 2, "{seeking:?}");
    let u = h.nodes[1].updates.as_ref().unwrap();
    assert!(u.proofs.len() >= 2, "{:?}", u.proofs);
    assert!(u.begun.is_empty());
    // Every piece it took came right after its anchor's heartbeat on its
    // home channel, in the run that follows it.
    let home = h.nodes[0].core.home();
    let beats: Vec<Instant> = h.nodes[0]
        .sent
        .iter()
        .filter(|(_, f)| f.channel == home)
        .filter(
            |(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(hb)) if hb.on_time_slot()),
        )
        .map(|(t, _)| *t)
        .collect();
    assert!(!u.pieces.is_empty());
    for (t, p) in &u.pieces {
        assert_eq!(p.block, 0);
        assert!(
            beats.iter().any(|b| t > b && t.since(*b) < secs(3)),
            "a piece at {t:?} not after a heartbeat"
        );
    }
    // Every beat within a stretch of seeking told the seek.
    let mut told = 0;
    for (t, f) in &h.nodes[1].sent {
        if !matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))) {
            continue;
        }
        if !seeking.iter().any(|s| *t > s.0 && *t < s.1) {
            continue;
        }
        let section = section(f);
        assert_eq!(
            section.map(|s| (s.image, s.complete)),
            Some((Some(IMAGE), 0)),
            "a beat at {t:?} while it seeks"
        );
        told += 1;
    }
    assert!(told >= 2, "{told} beats while it sought");
}

/// A holder facing a node that seeks sends it block 0 alone, and once
/// the seeker's section tells every piece of it, no more than the tail
/// a stream may outlast a seek by; never a piece of another block (spec
/// "Updates over the mesh").
#[test]
fn a_holder_sends_a_seeker_its_table_and_nothing_more() {
    let mut h = line();
    h.nodes[1].updates.as_mut().unwrap().hold_proofs = Some(Vec::new());
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let checked = |h: &Harness<Node>| !h.nodes[1].updates.as_ref().unwrap().proofs.is_empty();
    assert!(h.run_until(h.now + secs(3600), checked));
    let whole = h.now;
    h.run_for(longest_lease() + secs(60));
    assert_eq!(
        h.nodes[1].core.seeking(),
        Some(IMAGE),
        "waits for the check"
    );
    let pieces = |from: Instant| -> Vec<u8> {
        h.nodes[0]
            .sent
            .iter()
            .filter(|(t, _)| *t >= from)
            .filter_map(|(_, f)| match Packet::decode(f.payload()) {
                Ok(Packet::Update(Update::Piece { block, .. })) => Some(block),
                _ => None,
            })
            .collect()
    };
    assert!(
        pieces(Instant::ZERO).iter().all(|&b| b == 0),
        "only the table"
    );
    let after = pieces(whole).len();
    assert!(after <= 28, "{after} pieces after the whole table was told");
}

/// A seek waits at its lease for the check of a table whose pieces are
/// all handed, and a proof that comes late still begins the gather; the
/// same answer again changes nothing (spec "Updates over the mesh").
#[test]
fn a_late_proof_still_begins_the_gather() {
    let mut h = line();
    h.nodes[1].updates.as_mut().unwrap().hold_proofs = Some(Vec::new());
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let checked = |h: &Harness<Node>| !h.nodes[1].updates.as_ref().unwrap().proofs.is_empty();
    assert!(h.run_until(h.now + secs(3600), checked));
    h.run_for(longest_lease() + secs(60));
    assert_eq!(
        h.nodes[1].core.seeking(),
        Some(IMAGE),
        "waits for the check"
    );
    let held = h.nodes[1]
        .updates
        .as_mut()
        .unwrap()
        .hold_proofs
        .take()
        .unwrap();
    assert_eq!(
        held,
        [UpdateStore::Proof {
            image: IMAGE,
            ok: true
        }]
    );
    h.deliver_app(1, held[0]);
    h.deliver_app(1, held[0]);
    let u = h.nodes[1].updates.as_ref().unwrap();
    assert_eq!(u.begun.len(), 1);
    assert_eq!(h.nodes[1].core.gathering(), Some((IMAGE, 1)));
    assert_eq!(h.nodes[1].core.seeking(), None);
}

/// A store that cannot take an image, as while a swap is asked or an image
/// is on trial, does not answer the gather asked: the node seeks on to its
/// lease, takes no piece of another block, and asks again at its next seek
/// of the image without seeking the table again; once the store can, the
/// image comes whole (spec "Updates over the mesh").
#[test]
fn a_gather_not_answered_is_asked_again() {
    let mut h = line();
    h.nodes[1].updates.as_mut().unwrap().refuses = true;
    h.deliver_app(0, UpdateStore::Holds(IMAGE));
    let asked = |h: &Harness<Node>| h.nodes[1].updates.as_ref().unwrap().asked.len();
    assert!(h.run_until(h.now + secs(3 * 3600), |h| asked(h) >= 3));
    let u = h.nodes[1].updates.as_ref().unwrap();
    assert_eq!(h.nodes[1].core.gathering(), None);
    assert!(u.begun.is_empty());
    assert_eq!(u.sought.len(), 1, "the table sought once: {:?}", u.sought);
    assert_eq!(u.proofs.len(), 1);
    assert!(u.pieces.iter().all(|p| p.1.block == 0));
    // Each ask a seek of its own, which ends at its lease.
    let times: Vec<Instant> = u.asked.iter().map(|a| a.0).collect();
    assert!(
        times.windows(2).all(|w| w[1].since(w[0]) >= secs(60)),
        "{times:?}"
    );
    h.nodes[1].updates.as_mut().unwrap().refuses = false;
    assert!(h.run_until(h.now + secs(3 * 3600), |h| {
        h.nodes[1].updates.as_ref().unwrap().holds_at.is_some()
    }));
}

/// An anchor whose slot heartbeat on its home channel goes late, behind a
/// frame on the channel, carries its lateness and begins no run of
/// pieces after it, and its sleepy node, which hears it, does not listen
/// for one; on time, a rotation later, the run follows and the node
/// listens (spec "Heartbeat", "Updates over the mesh").
#[test]
fn a_late_slot_heartbeat_begins_no_run_of_pieces() {
    use bark_proto::{Duration, Frame, Trace, MAX_FRAME};
    let mut lates = 0;
    for seed in [21, 23, 25, 27] {
        let anchor = Node::new(
            Config {
                node: NodeFacts {
                    position: pos(0.0),
                    ..NodeFacts::DEFAULT
                },
                numbers: Numbers {
                    boot_listen: secs(5),
                    ..Numbers::DEFAULT
                },
                ..Config::default()
            },
            seed,
        );
        let sleepy = Node::new(
            Config {
                node: NodeFacts {
                    position: pos(50.0),
                    ..NodeFacts::DEFAULT
                },
                ..Config::default()
            },
            seed + 1,
        );
        let other = Node::new(
            Config {
                node: NodeFacts {
                    position: pos(-300.0),
                    ..NodeFacts::DEFAULT
                },
                ..Config::default()
            },
            seed + 2,
        );
        let mut h = Harness::powered(vec![(anchor, true), (sleepy, false), (other, true)]);
        h.link(0, 1);
        h.link(0, 2);
        h.start_at(2, at(100_000));
        for n in &mut h.nodes[..2] {
            n.updates = Some(Updates {
                needs: NEEDS.to_vec(),
                ..Updates::default()
            });
        }
        h.run_until(at(1200), |_| false);
        assert!(h.nodes[1].core.anchor().is_some());
        h.deliver_app(0, UpdateStore::Holds(IMAGE));
        let some = |h: &Harness<Node>| !h.nodes[1].updates.as_ref().unwrap().pieces.is_empty();
        assert!(h.run_until(h.now + secs(600), some));
        let home = h.nodes[0].core.home();
        // The anchor's slot heartbeats on its home: when handed to the
        // radio, and their timing.
        let slots_on_home = |h: &Harness<Node>, after: Instant| {
            h.nodes[0]
                .traces
                .iter()
                .filter_map(|(t, x)| match x {
                    Trace::SlotHeartbeat {
                        channel,
                        slot,
                        timing,
                        ..
                    } if *channel == home && *t > after => Some((*t, *slot, *timing)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let pieces_on_home = |h: &Harness<Node>, from: Instant, to: Instant| {
            h.nodes[0]
                .sent
                .iter()
                .filter(|(t, f)| *t >= from && *t < to && f.channel == home)
                .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Update(_))))
                .count()
        };
        // How long the sleepy node listened after hearing the heartbeat
        // handed to the radio at `t`: until it next received duty-cycled.
        let listened = |h: &Harness<Node>, t: Instant| {
            let heard = h.nodes[1]
                .received
                .iter()
                .find(|(at, _)| *at > t)
                .map(|(at, _)| *at)
                .expect("heard");
            let sniff = h.nodes[1]
                .sniffed
                .iter()
                .find(|(from, _)| *from >= heard)
                .map(|(from, _)| *from)
                .expect("sleeps again");
            sniff.since(heard)
        };
        let last = *slots_on_home(&h, Instant::ZERO)
            .last()
            .expect("a slot on its home");
        let interval =
            bark_proto::node::heartbeat_interval(h.nodes[0].core.id(), &Config::default());
        let rotation = interval.mul(bark_proto::CHANNELS as u64);
        let mut next = last.1 + rotation;
        while next < h.now + secs(2) {
            next += rotation;
        }
        h.run_until(next - Duration::from_millis(2), |_| false);
        assert!(
            h.nodes[1].updates.as_ref().unwrap().holds_at.is_none(),
            "still gathering"
        );
        let mut frame = Frame {
            channel: home,
            preamble_symbols: bark_proto::radio::MIN_PREAMBLE_SYMBOLS,
            len: 30,
            bytes: [0; MAX_FRAME],
        };
        frame.bytes[0] = 0xff;
        h.inject(2, frame);
        let t0 = h.now;
        h.run_until(next + secs(6), |_| false);
        let (t, slot, timing) = slots_on_home(&h, t0)[0];
        assert_eq!(slot, next);
        if timing.is_none() {
            continue;
        }
        lates += 1;
        assert_eq!(pieces_on_home(&h, t, t + secs(4)), 0, "seed {seed}: no run");
        let slot_listen = Duration::from_micros(163_600);
        assert!(
            listened(&h, t) < slot_listen,
            "seed {seed}: {:?}",
            listened(&h, t)
        );
        let after = next + rotation;
        h.run_until(after + secs(6), |_| false);
        let (t, slot, timing) = slots_on_home(&h, after - secs(1))[0];
        assert_eq!((slot, timing), (after, None));
        assert!(
            pieces_on_home(&h, t, t + secs(4)) > 0,
            "seed {seed}: a run after it"
        );
        assert!(
            listened(&h, t) >= slot_listen,
            "seed {seed}: {:?}",
            listened(&h, t)
        );
    }
    assert!(lates >= 2, "{lates}");
}
