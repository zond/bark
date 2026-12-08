//! Every relay heartbeat's timing against its sender's slots, in a busy
//! network: six relays in reach of each other that burst in turn, with
//! channels partly jammed and relays turned sleepy and back (spec
//! "Heartbeat", slots). A sender's slots are taken from its slot
//! heartbeats (`Trace::SlotHeartbeat`), each a slot and its channel.

mod common;

use bark_proto::node::{heartbeat_interval, NodeFacts};
use bark_proto::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS, TX_START};
use bark_proto::sniff::LONG_PREAMBLE_SYMBOLS;
use bark_proto::tables::neighbours::Neighbours;
use bark_proto::wire::{Packet, TIMING_UNIT};
use bark_proto::{
    AppCommand, Config, Duration, Frame, Instant, Platform, Position, Relay, Trace, CHANNELS,
    MAX_FRAME,
};
use common::{at, Harness};

const RELAYS: usize = 6;

fn pos(east: f64) -> Position {
    let (lat, lon) = (50.45, 30.52);
    let m_per_deg = 6_371_000.0 * core::f64::consts::PI / 180.0;
    Position::from_degrees(lat, lon + east / (m_per_deg * lat.to_radians().cos()))
}

fn relay(east: f64, seed: u64) -> (Relay, bool) {
    let config = Config {
        node: NodeFacts {
            position: pos(east),
            ..NodeFacts::DEFAULT
        },
        ..Config::default()
    };
    (Relay::new(config, seed), true)
}

/// A slot heartbeat a relay handed to the radio: when, its slot and its
/// channel, and whether another heartbeat became it.
#[derive(Clone, Copy, Debug)]
struct Slot {
    sent: Instant,
    slot: Instant,
    channel: Channel,
    promoted: bool,
}

/// The slots of relay `i` that its slot heartbeats show.
fn slots(h: &Harness<Relay>, i: usize) -> Vec<Slot> {
    h.nodes[i]
        .traces
        .iter()
        .filter_map(|(t, x)| match *x {
            Trace::SlotHeartbeat {
                slot,
                channel,
                promoted,
                ..
            } => Some(Slot {
                sent: *t,
                slot,
                channel,
                promoted,
            }),
            _ => None,
        })
        .collect()
}

/// The latest slot on `c` at or before `t` of a sender whose slots fall
/// every `interval`, the channel moving on at each, through the slot of
/// `known`: walked slot by slot from it (spec "Heartbeat", slots). In
/// microseconds, as it may lie before the clock's zero.
fn latest(known: Slot, interval: Duration, c: Channel, t: Instant) -> i64 {
    let step = interval.as_micros() as i64;
    let rotation = 2 * i64::from(CHANNELS);
    let from = known.slot.as_micros() as i64;
    let to = t.as_micros() as i64;
    // Far enough back and ahead to hold a rotation either side of `t`.
    let reach = (to - from).abs() / step + rotation;
    (-reach..=reach)
        .map(|k| (k, from + k * step))
        .filter(|&(k, s)| {
            let on = (i64::from(known.channel.index()) + k).rem_euclid(i64::from(CHANNELS));
            on == i64::from(c.index()) && s <= to
        })
        .map(|(_, s)| s)
        .max()
        .expect("a slot before")
}

/// What one run found: heartbeats with a timing and without, those that
/// became a slot's, and faults.
#[derive(Default)]
struct Found {
    timed: usize,
    untimed: usize,
    promoted: usize,
    faults: Vec<String>,
}

fn audit(seed: u64, jam: bool, toggle: bool) -> Found {
    let n = RELAYS;
    let cores = (0..n).map(|i| relay(i as f64 * 40.0, seed * 100 + i as u64));
    let mut h = Harness::powered(cores.collect());
    for a in 0..n {
        for b in a + 1..n {
            h.link(a, b);
        }
    }
    if jam {
        for i in 0..n {
            for c in (0..CHANNELS).filter(|&c| (c as usize + i).is_multiple_of(3)) {
                let period = Duration::from_millis(37 + u64::from(c));
                h.jam_part(
                    i,
                    Channel::new(c).unwrap(),
                    Duration::from_millis(7),
                    period,
                );
            }
        }
    }
    // A burst every 37 s, each relay's in turn: its answers land on the
    // asker's home, now and then within the lateness after the answering
    // relay's slot there, which they then are.
    let mut t = 60;
    while t < 2400 {
        h.run_until(at(t), |_| false);
        h.command((t as usize / 60) % n, AppCommand::Scan);
        if toggle && t % 3 == 0 {
            let external = (t / 3) % 2 == 0;
            h.command(n - 1, Platform::Power { external });
        }
        if toggle && t % 5 == 0 {
            h.command(n - 2, Platform::ForceRole);
        }
        t += 37;
    }
    h.run_until(at(2400), |_| false);
    // Answers timed onto a slot: relay `a`'s next slot on the home of
    // `p`, which bursts 1.5 s before it, while a long frame on `a`'s own
    // home holds the check of an answer due in the 370 ms before the slot
    // until after it (`docs/core-interface.md`, "Radio", rule 8). Such an
    // answer is the slot heartbeat.
    for k in 0..2 * n {
        let (a, p, x) = (k % n, (k + 1) % n, (k + 2) % n);
        let interval = heartbeat_interval(h.nodes[a].core.id(), h.nodes[a].core.config());
        let Some(&known) = slots(&h, a).last() else {
            continue;
        };
        let home = h.nodes[p].core.home();
        let ahead = h.now + Duration::from_secs(20);
        let slot = latest(known, interval, home, ahead)
            + interval.as_micros() as i64 * i64::from(CHANNELS);
        let slot = Instant::from_micros(slot as u64);
        h.run_until(slot - Duration::from_millis(1500), |_| false);
        h.command(p, AppCommand::Scan);
        h.run_until(slot - Duration::from_millis(370), |_| false);
        let mut long = Frame {
            channel: h.nodes[a].core.home(),
            preamble_symbols: LONG_PREAMBLE_SYMBOLS,
            len: MAX_FRAME as u8,
            bytes: [0; MAX_FRAME],
        };
        long.bytes[0] = 0xff;
        h.inject(x, long);
        h.run_until(slot + Duration::from_secs(20), |_| false);
    }
    let mut found = Found::default();
    let unit = TIMING_UNIT;
    for i in 0..n {
        let core = &h.nodes[i].core;
        let interval = heartbeat_interval(core.id(), core.config());
        let shown = slots(&h, i);
        // The slots in force at `t`: those of the next slot heartbeat, or
        // of the last, as turning sleepy and back sets them anew.
        let near = |t: Instant| *shown.iter().find(|s| s.sent >= t).or(shown.last()).unwrap();
        for (t, f) in &h.nodes[i].sent {
            let Ok(Packet::Heartbeat(hb)) = Packet::decode(f.payload()) else {
                continue;
            };
            if hb.ping || hb.sleepy {
                continue;
            }
            let long =
                time_on_air(f.len, f.preamble_symbols) - time_on_air(f.len, MIN_PREAMBLE_SYMBOLS);
            let start = *t + TX_START + long;
            let slot = shown.iter().find(|s| s.sent == *t);
            found.promoted += usize::from(slot.is_some_and(|s| s.promoted));
            match hb.timing {
                None => {
                    found.untimed += 1;
                    let on_time = slot.is_some_and(|s| {
                        s.channel == f.channel && start >= s.slot && start.since(s.slot) < unit
                    });
                    if !on_time {
                        found.faults.push(format!(
                            "relay {i}: no timing at {t:?} on {:?}, slot {slot:?}",
                            f.channel
                        ));
                    }
                }
                Some(d) => {
                    found.timed += 1;
                    // The slot it names, against the one the sender's slot
                    // heartbeats show: a late slot heartbeat's own, any
                    // other's the latest on its channel.
                    let us = |t: Instant| t.as_micros() as i64;
                    let named = us(start) - us(Instant::ZERO + unit.mul(u64::from(d)));
                    let truth = match slot {
                        Some(s) => us(s.slot),
                        None => latest(near(*t), interval, f.channel, start),
                    };
                    let off = named - truth;
                    if off < 0 || off >= us(Instant::ZERO + unit) {
                        found.faults.push(format!(
                            "relay {i}: timing {d} at {t:?} on {:?} names {named} us, the slot {truth} us",
                            f.channel
                        ));
                    }
                }
            }
        }
        // What each hearer reckons of this relay's next slot on its own
        // home channel: the true one, or up to a unit later.
        for j in (0..n).filter(|&j| j != i) {
            let hearer = &h.nodes[j].core;
            let Some(nb) = hearer.neighbours().find(|x| x.id == core.id()) else {
                continue;
            };
            if !nb.slotted {
                continue;
            }
            let home = hearer.home();
            let next = Neighbours::next_beat(nb, interval, home);
            let truth = latest(near(next), interval, home, next);
            let off = next.as_micros() as i64 - truth;
            if !(0..unit.as_micros() as i64).contains(&off) {
                found.faults.push(format!(
                    "hearer {j} of relay {i}: next slot {next:?}, the slot {truth} us"
                ));
            }
        }
    }
    found
}

/// Every relay heartbeat without a timing is a slot heartbeat that starts
/// less than a unit after its slot; every timing names the slot within a
/// unit; every hearer that holds a relay's slots expects the next where it
/// is, within a unit; and some answers became their slot's heartbeat.
#[test]
fn every_timing_names_its_sender_s_slots() {
    let (mut timed, mut untimed, mut promoted) = (0, 0, 0);
    let mut faults = Vec::new();
    for seed in 1..=4 {
        for (jam, toggle) in [(false, false), (true, false), (true, true), (false, true)] {
            let f = audit(seed, jam, toggle);
            timed += f.timed;
            untimed += f.untimed;
            promoted += f.promoted;
            faults.extend(
                f.faults
                    .into_iter()
                    .map(|x| format!("seed {seed} {jam} {toggle}: {x}")),
            );
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
    assert!(timed > 100 && untimed > 1000, "{timed} {untimed}");
    assert!(promoted > 0, "no answer became a slot heartbeat");
}
