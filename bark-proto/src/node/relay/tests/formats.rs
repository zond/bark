//! A neighbour that shares no format with this node, here one sending
//! 0x03, format 3 alone, against this node's format 2: not live, so no
//! next hop, no owner's rival, no anchor, asked nothing and its anchorless
//! beats unanswered; its pings answered and its heartbeats read as any
//! (spec "Neighbour table", Live; "Packet formats"; roadmap D295).

use super::watch::{
    anchored_by_its_burst, hear_speaking, hear_untimed, listening, listens, listens_ended_at,
    missed, run, secs, stored, watching,
};
use super::*;
use crate::event::Listened;
use crate::wire::Formats;

/// Format 3 alone: shares nothing with a node of format 2.
const THREE: Formats = Formats(0x03);

/// Formats 3 and 2, as a bench build that tests the rule sends.
const THREE_AND_TWO: Formats = Formats(0x23);

/// A relay past its first rotation, at home on channel 3, its heartbeats
/// an hour apart, so that it sends nothing a test does not ask for.
pub(super) fn quiet_relay() -> (Node, Instant) {
    relay_booting_for(Duration::from_secs(1))
}

/// A quiet relay whose first rotation lasts `boot_listen`, 2 s into it.
fn relay_booting_for(boot_listen: Duration) -> (Node, Instant) {
    let hour = Duration::from_secs(3600);
    let config = Config {
        numbers: Numbers {
            boot_listen,
            sweep_interval: hour,
            heartbeat_min: hour,
            heartbeat_max: hour,
            ..Numbers::DEFAULT
        },
        switches: Switches {
            home_override: Channel::new(3),
            ..Switches::DEFAULT
        },
        ..Config::default()
    };
    let mut r = Node::new(config, 1);
    let mut now = Instant::ZERO;
    drive(&mut r, &mut now, Instant::ZERO + Duration::from_secs(2));
    (r, now)
}

/// `lat` north of `r`.
fn north(r: &Node, lat: i32) -> Position {
    let me = r.config.node.position;
    Position {
        lat: me.lat + lat,
        ..me
    }
}

/// `r` hears the heartbeat of a node in `role` at `lat` north of it,
/// speaking `formats`, a ping if `ping`; its ID.
fn hear_at(
    r: &mut Node,
    now: &mut Instant,
    lat: i32,
    role: HeartbeatRole,
    formats: Formats,
    ping: bool,
) -> (NodeId, Vec<(Instant, Frame)>) {
    let at = north(r, lat);
    let hb = Heartbeat {
        sent: 0,
        role,
        carried: false,
        home: Channel::new(5).unwrap(),
        formats,
        map_point: false,
        ping,
        timing: (ping && !role.sleepy()).then_some(0),
        id: id_of(at),
        short: at.short(),
        section: None,
    };
    let sent = hear(r, now, &Packet::Heartbeat(hb));
    (hb.id, sent)
}

/// A relay that hears a relay nearer the destination that shares no
/// format, and one farther that does, hands its application's message to
/// the farther; with only the one that shares none it has no way on, and
/// the application may not send (spec "Next hop"; "Receiving DATA").
#[test]
fn a_neighbour_that_shares_no_format_is_no_next_hop() {
    let (mut r, mut now) = quiet_relay();
    let relay = HeartbeatRole::Relay;
    hear_at(&mut r, &mut now, 10_000, relay, THREE, false);
    assert!(!r.accepts_send(now), "no live way on");
    assert_eq!(r.neighbour_counts(now).heard, 0, "Status's heard");
    assert_eq!(r.load(now).candidates, 0);
    let (b, _) = hear_at(&mut r, &mut now, 5_000, relay, THREE_AND_TWO, false);
    assert!(r.accepts_send(now));
    assert_eq!(r.neighbour_counts(now).heard, 1, "Status's heard");
    assert_eq!(r.relays_known(now), 2, "the boot counts every relay heard");
    let send = AppCommand::Send {
        notify: false,
        dst_pos: north(&r, 100_000),
        dst_id: NOBODY,
        payload: b"far",
        tag: 0,
    };
    let mut pending = Vec::new();
    r.handle(Event::App(send), now, &mut |a| pending.push(a));
    let sent = until_sent(&mut r, &mut now, pending);
    assert_eq!(data_to(&sent), [(b, 1)]);
    assert_eq!(r.highest_count_for(id_of(north(&r, 10_000)), now), None);
}

/// In its first rotation a node takes its application's message only with
/// a live relay among its live neighbours: a relay that shares no format
/// is none, though the boot's count of relays heard counts it (spec
/// "Receiving DATA"; "Channel at boot").
#[test]
fn a_relay_that_shares_no_format_lets_no_message_in_in_the_first_rotation() {
    let (mut r, mut now) = relay_booting_for(Duration::from_secs(3600));
    assert!(r.booting(), "its first rotation runs");
    hear_at(
        &mut r,
        &mut now,
        5_000,
        HeartbeatRole::Anchorless,
        Formats::OURS,
        false,
    );
    hear_at(&mut r, &mut now, 10_000, HeartbeatRole::Relay, THREE, false);
    assert!(r.neighbours.ways_on(now).next().is_some(), "a live way on");
    assert_eq!(r.relays_known(now), 1);
    assert!(!r.accepts_send(now), "no live relay");
    hear_at(
        &mut r,
        &mut now,
        20_000,
        HeartbeatRole::Relay,
        THREE_AND_TWO,
        false,
    );
    assert!(r.booting());
    assert!(r.accepts_send(now));
}

/// A relay owns a destination within 50 m with a relay nearer it that
/// shares no format: that one keeps it from owning only if it shares
/// one (spec "Owner").
#[test]
fn a_neighbour_that_shares_no_format_does_not_keep_a_relay_from_owning() {
    use crate::tables::records::Record;
    use crate::tables::send_queue::{Kind, Outgoing};
    use crate::wire::Data;
    for (formats, owns) in [(Formats::OURS, false), (THREE, true)] {
        let (mut r, mut now) = quiet_relay();
        // The destination about 6 m north; the other relay nearer it.
        let (c, _) = hear_at(&mut r, &mut now, 12, HeartbeatRole::Relay, formats, false);
        let data = Data {
            notify: false,
            wrong: 0,
            sender_home: r.home,
            dst_hop: name(0),
            src_hop: r.id(),
            dst_pos: north(&r, 10),
            dst_id: NOBODY,
            hops: 2,
            payload: b"here",
        };
        let id = data.msg_id();
        let parent = Some((name(7), Channel::new(6).unwrap()));
        let place = r.record_place().unwrap();
        r.records.put(place, Record::new(id, parent, (1, 0), now));
        let out = Outgoing::of(&data, r.home, MIN_PREAMBLE_SYMBOLS, Kind::Forward);
        r.queue.push(out).unwrap();
        let mut seen = Vec::new();
        let mut woken = Vec::new();
        r.handle(Event::Wakeup, now, &mut |a| woken.push(a));
        let until = now + Duration::from_secs(2);
        drive_all(&mut r, &mut now, until, woken, &mut |_, a| seen.push(a));
        let to = seen.iter().find_map(|a| match a {
            Action::Transmit(f) => match Packet::decode(f.payload()) {
                Ok(Packet::Data(d)) => Some(d.dst_hop),
                _ => None,
            },
            _ => None,
        });
        let queued = r.delivery_queue().any(|(m, _)| m == id);
        assert_eq!(queued, owns, "{formats:?}");
        assert_eq!(to, (!owns).then_some(c), "{formats:?}");
    }
}

/// A node in anchorless mode that shares no format is not answered; its
/// burst's ping is, by the heartbeat every node reads (spec "Heartbeat",
/// answers).
#[test]
fn a_node_that_shares_no_format_has_its_ping_answered_and_not_its_beat() {
    let alone = HeartbeatRole::Anchorless;
    for (formats, answered) in [(Formats::OURS, true), (THREE, false)] {
        let (mut r, mut now) = quiet_relay();
        let (id, _) = hear_at(&mut r, &mut now, 5_000, alone, formats, false);
        assert!(r.neighbours.get(id).unwrap().in_anchorless_mode());
        assert_eq!(r.answer_due().map(|a| a.0), answered.then_some(id));
        assert!(
            !r.neighbours.status_due(id, false, now) || answered,
            "asked"
        );
    }
    let (mut r, mut now) = quiet_relay();
    let (_, mut sent) = hear_at(&mut r, &mut now, 5_000, alone, THREE, true);
    let until = now + Duration::from_secs(4);
    sent.extend(drive(&mut r, &mut now, until));
    let answers = sent
        .iter()
        .filter(|(_, f)| matches!(Packet::decode(f.payload()), Ok(Packet::Heartbeat(_))))
        .count();
    assert_eq!(answers, 1, "its ping answered");
}

/// A sleepy node takes no relay it shares no format with: not at its
/// first choice, which it makes only once one that shares is heard
/// (spec "Relay choice").
#[test]
fn a_relay_that_shares_no_format_is_no_first_choice() {
    let mut r = Node::new(Config::default(), 3);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    run(&mut r, &mut now, Instant::ZERO + secs(1000), pending);
    assert!(r.in_anchorless_mode());
    hear_speaking(&mut r, &mut now, name(81), true, false, None, THREE);
    assert!(r.anchor().is_none() && r.in_anchorless_mode());
    hear_speaking(&mut r, &mut now, name(82), true, false, None, THREE_AND_TWO);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(82)));
}

/// A sleepy node in its first rotation, its boot's burst run, ends that
/// rotation at a relay it shares a format with, not at one it shares none
/// with (spec "Channel at boot", "Sleepy nodes alone").
#[test]
fn a_relay_that_shares_no_format_does_not_end_a_sleepy_boot() {
    let mut r = Node::new(Config::default(), 5);
    let pending = on_battery(&mut r);
    let mut now = Instant::ZERO;
    run(&mut r, &mut now, Instant::ZERO + secs(10), pending);
    assert!(r.sleepy() && r.booting());
    hear_speaking(&mut r, &mut now, name(81), false, false, None, THREE);
    assert!(r.booting() && r.anchor().is_none());
    hear_speaking(
        &mut r,
        &mut now,
        name(82),
        false,
        false,
        None,
        Formats::OURS,
    );
    assert!(!r.booting());
    assert_eq!(r.anchor().map(|a| a.id), Some(name(82)));
}

/// A node in its first choice's listen moves to a stronger relay at its
/// end only if it shares a format with it (spec "Relay choice").
#[test]
fn a_stronger_relay_that_shares_no_format_is_not_switched_to() {
    for (formats, to) in [(Formats::OURS, 81), (THREE, 80)] {
        let (mut r, taken) = anchored_by_its_burst(true, 7);
        let mut now = taken + secs(10);
        let t = now;
        run(&mut r, &mut now, t, Vec::new());
        let hb = Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: r.home,
            formats,
            map_point: false,
            ping: false,
            timing: None,
            id: name(81),
            short: r.config.node.position.short(),
            section: None,
        };
        let f = mac::frame(&Packet::Heartbeat(hb), r.home, MIN_PREAMBLE_SYMBOLS).unwrap();
        let strong = Event::Received {
            channel: r.home,
            rssi_dbm: -40,
            snr_db: 10,
            bytes: &f.bytes[..f.len as usize],
        };
        let mut pending = Vec::new();
        r.handle(strong, now, &mut |a| pending.push(a));
        let rotation = r.config.numbers.boot_listen;
        run(&mut r, &mut now, taken + rotation + secs(5), pending);
        assert_eq!(r.anchor().map(|a| a.id), Some(name(to)), "{formats:?}");
    }
}

/// A relay that turns sleepy takes the strongest relay it shares a
/// format with as its anchor, and with none of them is in anchorless mode
/// (spec "Sleepy nodes", "Relay choice").
#[test]
fn a_node_that_turns_sleepy_takes_only_a_relay_it_shares_a_format_with() {
    for (also, anchor) in [(false, None), (true, Some(82))] {
        let mut r = Node::new(Config::default(), 87);
        let mut now = Instant::ZERO;
        let mut pending = Vec::new();
        r.handle(Event::Wakeup, now, &mut |a| pending.push(a));
        let power = Event::Platform(Platform::Power { external: true });
        r.handle(power, now, &mut |a| pending.push(a));
        run(&mut r, &mut now, Instant::ZERO + secs(300), pending);
        hear_speaking(&mut r, &mut now, name(81), false, false, None, THREE);
        if also {
            hear_speaking(
                &mut r,
                &mut now,
                name(82),
                false,
                false,
                None,
                Formats::OURS,
            );
        }
        r.handle(Event::Platform(Platform::ForceRole), now, &mut |_| {});
        assert!(r.sleepy());
        assert_eq!(r.anchor().map(|a| a.id), anchor.map(name), "also {also}");
    }
}

/// An anchor heard with formats the node shares none of is left at once:
/// with no other relay, the node listens, and that anchor's heartbeats do
/// not end the listen or keep it (spec "Relay choice", An anchor that
/// turns carried or sleepy).
#[test]
fn an_anchor_that_shares_no_format_is_left_at_once() {
    let (mut r, heard) = watching(91);
    let mut now = heard + secs(30);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    hear_speaking(&mut r, &mut now, name(80), false, false, None, THREE);
    let since = r.listen_since().expect("listens at once");
    now += secs(30);
    hear_speaking(&mut r, &mut now, name(80), false, false, None, THREE);
    assert_eq!(
        r.listen_since(),
        Some(since),
        "its heartbeat ends no listen"
    );
    let rotation = r.config.numbers.boot_listen;
    let seen = run(&mut r, &mut now, since + rotation + secs(1), Vec::new());
    assert_eq!(listens(&seen).1, [Listened::Anchorless]);
    assert!(r.anchor().is_none() && r.in_anchorless_mode());
    // Another relay that shares a format is taken at once instead.
    let (mut r, heard) = watching(91);
    let mut now = heard + secs(30);
    let t = now;
    run(&mut r, &mut now, t, Vec::new());
    hear_speaking(
        &mut r,
        &mut now,
        name(81),
        false,
        false,
        None,
        Formats::OURS,
    );
    hear_speaking(&mut r, &mut now, name(80), false, false, None, THREE);
    assert_eq!(r.anchor().map(|a| a.id), Some(name(81)));
    assert!(r.listen_since().is_none());
}

/// A stored anchor whose kept entry shares no format is not taken at a
/// boot: the node chooses as at its first choice, and keeps no entry of
/// it whatever its age; one whose entry shares a format is taken (spec
/// "Relay choice", After a reboot).
#[test]
fn a_stored_anchor_that_shares_no_format_is_not_taken_at_a_boot() {
    let away = secs(60);
    for (formats, taken) in [(Formats::OURS, true), (THREE, false)] {
        let (mut r, heard) = watching(109);
        let mut now = heard + secs(1);
        hear_speaking(&mut r, &mut now, name(80), false, false, None, formats);
        let kept: Vec<_> = r.remembered(now).collect();
        let t0 = now + away;
        let mut b = stored(true, 109);
        let given = crate::Away {
            shorter: away,
            longer: Some(away + Duration::from_millis(250)),
        };
        b.rebooted(given, None, t0);
        for k in &kept {
            b.remember(k, t0);
        }
        assert_eq!(b.neighbours.get(name(80)).unwrap().formats, formats);
        let mut pending = Vec::new();
        b.handle(Event::Wakeup, t0, &mut |a| pending.push(a));
        let power = Platform::Power { external: false };
        b.handle(Event::Platform(power), t0, &mut |a| pending.push(a));
        assert!(b.sleepy());
        assert_eq!(b.anchor().is_some(), taken, "{formats:?}");
        assert_eq!(b.booting(), !taken, "{formats:?}: a first rotation");
        let far = t0 + b.neighbours.params().expire_after.mul(2);
        assert_eq!(
            b.neighbours
                .get(name(80))
                .is_some_and(|n| !b.neighbours.is_expired(n, far)),
            taken,
            "{formats:?}: kept whatever its age only as the anchor"
        );
    }
}

/// At the second miss of a silent anchor, the strongest relay heard since
/// the first miss's watch opened is taken at once, if it shares a format
/// (spec "Relay choice").
#[test]
fn a_relay_that_shares_no_format_is_not_taken_at_a_second_miss() {
    for (formats, takes) in [(Formats::OURS, true), (THREE, false)] {
        let (mut r, heard) = watching(111);
        let mut now = heard;
        let mut seen = Vec::new();
        while missed(&seen).is_empty() {
            assert!(now < heard + secs(3600), "no miss");
            let t = now + secs(1);
            seen.extend(run(&mut r, &mut now, t, Vec::new()));
        }
        hear_speaking(&mut r, &mut now, name(81), false, false, None, formats);
        while missed(&seen).len() < 2 {
            assert!(now < heard + secs(7200), "no second miss");
            let t = now + secs(1);
            seen.extend(run(&mut r, &mut now, t, Vec::new()));
        }
        let anchor = r.anchor().map(|a| a.id);
        assert_eq!(anchor == Some(name(81)), takes, "{formats:?}: {anchor:?}");
    }
}

/// A listen for a silent anchor takes the strongest relay heard in it
/// only if it shares a format; else a placed node is in anchorless mode
/// (spec "Relay choice").
#[test]
fn a_listen_takes_no_relay_that_shares_no_format() {
    for (formats, outcome) in [
        (Formats::OURS, Listened::Took),
        (THREE, Listened::Anchorless),
    ] {
        let (mut r, since) = listening(75);
        let rotation = r.config.numbers.boot_listen;
        let mut now = since + secs(60);
        let t = now;
        run(&mut r, &mut now, t, Vec::new());
        hear_speaking(&mut r, &mut now, name(81), true, false, None, formats);
        let seen = run(&mut r, &mut now, since + rotation + secs(1), Vec::new());
        assert_eq!(listens(&seen).1, [outcome], "{formats:?}");
    }
}

/// A reboot's listen hears the anchor only by its frames to others and a
/// relay's heartbeat: at its end it takes the relay only if it shares a
/// format (spec "Relay choice", after a reboot).
#[test]
fn a_reboot_s_listen_takes_no_relay_that_shares_no_format() {
    for (formats, outcome) in [
        (Formats::OURS, Listened::Took),
        (THREE, Listened::Anchorless),
    ] {
        let mut r = stored(true, 123);
        let pending = on_battery(&mut r);
        let mut now = Instant::ZERO;
        let mut seen = run(&mut r, &mut now, Instant::ZERO + secs(60), pending);
        hear_untimed(&mut r, &mut now, 80);
        hear_speaking(&mut r, &mut now, name(81), true, false, None, formats);
        seen.extend(run(&mut r, &mut now, Instant::ZERO + secs(400), Vec::new()));
        assert_eq!(listens(&seen).1, [outcome], "{formats:?}");
        assert_eq!(
            listens_ended_at(&seen),
            [Instant::ZERO + r.config.numbers.boot_listen.mul(2)]
        );
    }
}
