extern crate std;

use super::*;
use bark_proto::Duration;
use proptest::prelude::*;

fn pos() -> impl Strategy<Value = Position> {
    (-(1i32 << 24)..(1 << 24), -(1i32 << 25)..(1 << 25))
        .prop_map(|(lat, lon)| Position { lat, lon })
}

fn id() -> impl Strategy<Value = NodeId> {
    any::<[u8; 6]>().prop_map(NodeId)
}

fn payload() -> impl Strategy<Value = std::vec::Vec<u8>> {
    proptest::collection::vec(any::<u8>(), 0..=MAX_PAYLOAD)
}

proptest! {
    #[test]
    fn node_round_trips(version: u8, oldest: u8, id in id(), image: u32, room: u8, flash_fails: bool) {
        let n = Node { version, oldest, id, image, room, faults: Faults { flash_fails } };
        let b = n.encode();
        prop_assert_eq!(b[Node::LEN - 1], u8::from(flash_fails));
        prop_assert_eq!(Node::decode(&b), Ok(n));
    }

    #[test]
    fn status_round_trips(flags: u8, address in pos(), battery_mv: u16, relays: u8, heard: u8, boot_left_s: u16, installing: u16, inbox: u8, phones: u8, gps_cn0: u8, gps_age: u8) {
        let bit = |b: u8| flags & (1 << b) != 0;
        let s = Status {
            ready: bit(0), external_power: bit(1), sleepy: bit(2), carried: bit(3),
            map_point: bit(4), booting: bit(6), anchorless: bit(7),
            address: bit(5).then_some(address),
            battery_mv, relays, heard, boot_left_s, installing, inbox, phones, gps_cn0,
            gps_age: bark_proto::status::ReadingAge(gps_age),
        };
        let b = s.encode();
        prop_assert_eq!(b[0], flags);
        prop_assert_eq!(Status::decode(&b), Ok(s));
    }

    #[test]
    fn send_round_trips(notify: bool, dst_pos in pos(), dst_id in id(), payload in payload()) {
        let s = Send { notify, dst_pos, dst_id, payload: &payload };
        let mut b = [0; Send::MAX_LEN];
        let n = s.encode(&mut b);
        prop_assert_eq!(n, Send::HEADER + payload.len());
        prop_assert_eq!(Send::decode(&b[..n]), Ok(s));
        // The notify bit is not the message's: its ID is the same either way.
        prop_assert_eq!(Send { notify: !notify, ..s }.msg_id(), s.msg_id());
    }

    #[test]
    fn notices_round_trip(told in proptest::collection::vec((any::<u32>(), 0usize..3), 0..=Notices::MAX)) {
        let mut n = Notices::EMPTY;
        let told: std::vec::Vec<_> = told
            .into_iter()
            .map(|(id, kind)| Notice {
                msg_id: WireId(id),
                kind: [Kind::NoWay, Kind::Arrived, Kind::NotThere][kind],
            })
            .collect();
        for t in &told {
            n.told(*t);
        }
        let b = n.encode(value_room(ATT_MTU));
        prop_assert_eq!(b.len(), told.len() * Notice::LEN);
        let read = Notices::decode(b).unwrap();
        prop_assert_eq!(read, n);
        // Newest first.
        prop_assert!(read.iter().eq(told.iter().rev().copied()));
    }

    #[test]
    fn message_round_trips(id: u32, payload in payload()) {
        let m = Message { msg_id: WireId(id), payload: &payload };
        let mut b = [0; Message::MAX_LEN];
        let n = m.encode(&mut b);
        prop_assert_eq!(Message::decode(&b[..n]), Ok(Some(m)));
    }

    #[test]
    fn confirm_and_given_back_round_trip(id: u32, wait_s: u16, why in 0u8..2) {
        let c = Confirm(WireId(id));
        prop_assert_eq!(Confirm::decode(&c.encode()), Ok(c));
        let why = [Why::Busy, Why::NoNeighbour][why as usize];
        let g = GivenBack { msg_id: WireId(id), wait_s, why };
        prop_assert_eq!(GivenBack::decode(&g.encode()), Ok(Some(g)));
    }

    #[test]
    fn clock_round_trips(utc_s: u32, offset_min in OFFSETS_MIN, source in 0u8..3) {
        let c = Clock { utc_s, offset_min };
        prop_assert_eq!(Clock::decode(&c.encode()), Ok(c));
        let source = [TimeSource::None, TimeSource::Gps, TimeSource::Phone][source as usize];
        let t = NodeTime { utc_s: if source == TimeSource::None { 0 } else { utc_s }, offset_min, source };
        prop_assert_eq!(NodeTime::decode(&t.encode()), Ok(t));
    }

    #[test]
    fn neighbours_round_trip(
        floor_dbm: i8, next: u8, own in pos(), formats: u8,
        page in proptest::collection::vec((id(), pos(), any::<i16>(), any::<u16>(), any::<u8>(), any::<u8>()), 0..=neighbours::PER_PAGE),
    ) {
        let h = neighbours::Header { floor_dbm, next, own, formats };
        let page: std::vec::Vec<_> = page
            .into_iter()
            .map(|(id, position, rssi_ddbm, age_s, f, formats)| {
                let bit = |b: u8| f & (1 << b) != 0;
                neighbours::Neighbour {
                    id, position, rssi_ddbm, age_s,
                    sleepy: bit(0), map_point: bit(1), demoted: bit(2), banned: bit(3),
                    anchor: bit(4), carried: bit(5), anchorless: bit(6), proven: bit(7),
                    formats,
                }
            })
            .collect();
        let mut b = [0; neighbours::MAX_LEN];
        let n = neighbours::encode(&h, &page, &mut b);
        prop_assert_eq!(n, neighbours::HEADER + page.len() * neighbours::ENTRY);
        let (got, read) = neighbours::decode(&b[..n]).unwrap();
        prop_assert_eq!(got, h);
        prop_assert_eq!(read.collect::<std::vec::Vec<_>>(), page);
    }

    #[test]
    fn map_point_round_trips(p in pos()) {
        let mut b = [0; MapPoint::MAX_LEN];
        for m in [MapPoint::Clear, MapPoint::Set(p)] {
            let n = m.encode(&mut b);
            prop_assert_eq!(MapPoint::decode(&b[..n]), Ok(m));
        }
    }
}

/// The bytes an app writes and reads, spelled out, for an app written in
/// another language to test against.
#[test]
fn vectors() {
    let kyiv = Position::from_degrees(50.45, 30.52);
    assert_eq!(kyiv.encode(), [0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80]);
    let to = NodeId([1, 2, 3, 4, 5, 6]);
    let send = Send {
        notify: true,
        dst_pos: kyiv,
        dst_id: to,
        payload: b"hello",
    };
    let mut b = [0; Send::MAX_LEN];
    let n = send.encode(&mut b);
    assert_eq!(
        &b[..n],
        [
            1, 0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80, 1, 2, 3, 4, 5, 6, b'h', b'e', b'l', b'l',
            b'o'
        ]
    );
    let plain = Send {
        notify: false,
        ..send
    };
    assert_eq!(plain.encode(&mut b), n);
    assert_eq!(b[0], 0);
    assert_eq!(send.msg_id(), MsgId::of(kyiv, to, b"hello").wire());
    assert_eq!(send.msg_id(), WireId(0x357b_6010));

    let status = Status {
        ready: true,
        external_power: true,
        booting: true,
        relays: 3,
        boot_left_s: 100,
        address: Some(kyiv),
        inbox: 2,
        heard: 5,
        installing: 0x0118,
        phones: 7,
        gps_cn0: 31,
        gps_age: bark_proto::status::ReadingAge(37),
        ..Status::default()
    };
    assert_eq!(
        status.encode(),
        [
            0x63, 0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80, 0, 0, 3, 5, 0, 100, 0x01, 0x18, 2, 7,
            31, 37
        ]
    );

    let given = GivenBack {
        msg_id: WireId(0x357b_6010),
        wait_s: 200,
        why: Why::Busy,
    };
    assert_eq!(given.encode(), [0x35, 0x7b, 0x60, 0x10, 0, 200, 0]);

    // The message above arrived, after an older one was not there and one
    // older still found no way.
    let mut notices = Notices::EMPTY;
    assert_eq!(notices.encode(value_room(ATT_MTU)), []);
    notices.told(Notice {
        msg_id: WireId(0x0a0b_0c0d),
        kind: Kind::NoWay,
    });
    notices.told(Notice {
        msg_id: WireId(0x0102_0304),
        kind: Kind::NotThere,
    });
    notices.told(Notice {
        msg_id: WireId(0x357b_6010),
        kind: Kind::Arrived,
    });
    assert_eq!(
        notices.encode(value_room(ATT_MTU)),
        [0x35, 0x7b, 0x60, 0x10, 13, 1, 2, 3, 4, 14, 0x0a, 0x0b, 0x0c, 0x0d, 0]
    );
    let given = GivenBack {
        msg_id: WireId(0x357b_6010),
        wait_s: 0,
        why: Why::NoNeighbour,
    };
    assert_eq!(given.encode(), [0x35, 0x7b, 0x60, 0x10, 0, 0, 1]);
    // Why 2, no way before, is no why of Given back's: Notices tells it.
    assert_eq!(
        GivenBack::decode(&[0x35, 0x7b, 0x60, 0x10, 0, 0, 2]),
        Err(Malformed::Value)
    );

    // The guests' bits: tag 0x25 alone, then the Service Data that carries
    // them, after its length and AD type, 0x19 0x21.
    let bits = GuestBits::of(0x25);
    assert_eq!(bits.encode(), [0, 0, 0, 0, 0x20, 0, 0, 0]);
    assert_eq!(
        bits.service_data(),
        [
            0x44, 0x76, 0x9d, 0x55, 0xe3, 0x2e, 0x37, 0x95, 0x93, 0x48, 0xb8, 0xa1, 0x01, 0x10,
            0xbc, 0x28, 0, 0, 0, 0, 0x20, 0, 0, 0
        ]
    );

    let node = Node {
        version: VERSION,
        oldest: OLDEST,
        id: to,
        image: 7,
        room: 3,
        faults: Faults { flash_fails: true },
    };
    assert_eq!(node.encode(), [5, 5, 1, 2, 3, 4, 5, 6, 0, 0, 0, 7, 3, 1]);
    // The faults' other bits are for later faults, and ignored.
    let mut later = node.encode();
    later[Node::LEN - 1] = 0xfe;
    assert!(!Node::decode(&later).unwrap().faults.flash_fails);

    // 2026-11-05 12:35:19 UTC, at UTC+01:00 and UTC−03:30.
    let clock = Clock {
        utc_s: 1_793_882_119,
        offset_min: 60,
    };
    assert_eq!(clock.encode(), [0x6a, 0xec, 0x78, 0x07, 0, 60]);
    let west = Clock {
        offset_min: -210,
        ..clock
    };
    assert_eq!(west.encode(), [0x6a, 0xec, 0x78, 0x07, 0xff, 0x2e]);
    let time = NodeTime {
        utc_s: 1_793_882_119,
        offset_min: 60,
        source: TimeSource::Gps,
    };
    assert_eq!(time.encode(), [0x6a, 0xec, 0x78, 0x07, 0, 60, 1]);
    let none = NodeTime {
        source: TimeSource::None,
        ..time
    };
    assert_eq!(none.encode(), [0, 0, 0, 0, 0, 60, 0]);
    assert_eq!(&name(to), b"bark-010203040506");

    // The app's vector: a sleepy node without an anchor, with an address,
    // Kyiv's, at 57 %,
    // hearing 5, 3 strong, 2 proven, its GPS's satellites at 23 dB-Hz
    // 24 minutes ago, running version 0x01020304, gathering version 14 of 31 blocks,
    // holding 14 and 40 pieces of the next.
    assert_eq!(Ask::Neighbour(to).encode(), [1, 2, 3, 4, 5, 6]);
    assert_eq!(Ask::Scan.encode(), []);
    let answer = Answer {
        from: to,
        addressed: true,
        status: bark_proto::status::Status {
            address: Some(kyiv),
            sleepy: true,
            anchored: false,
            carried: false,
            battery: bark_proto::status::Battery::Percent(57),
            neighbours: bark_proto::NeighbourCounts {
                heard: 5,
                strong: 3,
                both_ways: 2,
            },
            gps_cn0: 23,
            gps_age: bark_proto::status::ReadingAge(20),
            version: 0x0102_0304,
            gathering: bark_proto::status::Gathering {
                version: 14,
                blocks: 31,
                complete: 14,
                have: 40,
            },
        },
    };
    assert_eq!(
        answer.encode(),
        [
            1, 2, 3, 4, 5, 6, 0x03, 57, 5, 3, 2, 23, 20, 1, 2, 3, 4, 0, 0, 0, 14, 31, 14, 40, 0x47,
            0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80
        ]
    );
    assert_eq!(Answer::decode(&answer.encode()), Ok(Some(answer)));
    // A notification's 20 bytes at the default MTU, and the least it may
    // carry: gathering none, and no address, but that it has one.
    let gathers_none = Answer {
        status: bark_proto::status::Status {
            gathering: Default::default(),
            address: None,
            ..answer.status
        },
        ..answer
    };
    for cut in [17, 20] {
        assert_eq!(
            Answer::decode(&answer.encode()[..cut]),
            Ok(Some(gathers_none))
        );
    }
}

#[test]
fn uuids_are_one_base_counted() {
    let all = [
        uuid::SERVICE,
        uuid::NODE,
        uuid::STATUS,
        uuid::SEND,
        uuid::INBOX,
        uuid::GIVEN_BACK,
        uuid::MAP_POINT,
        uuid::CLOCK,
        uuid::HOME,
        uuid::NEIGHBOURS,
        uuid::UPDATE,
        uuid::IMAGE,
        uuid::RECIPIENT,
        uuid::PUBLIC,
        uuid::ASK,
        uuid::PHONES,
        uuid::NOTICES,
    ];
    // In the table's order, `000f` unused: the characteristic it was is
    // gone (roadmap D257).
    let counted = (0x0001..=0x0012).filter(|&n| n != 0x000f);
    assert_eq!(all.len(), counted.clone().count());
    for (u, n) in all.into_iter().zip(counted) {
        assert_eq!(u & !(0xffff << 96), uuid::SERVICE & !(0xffff << 96));
        assert_eq!((u >> 96) & 0xffff, n);
    }
    // Version 4, the RFC 4122 variant.
    assert_eq!((uuid::SERVICE >> 76) & 0xf, 4);
    assert_eq!((uuid::SERVICE >> 62) & 0b11, 0b10);
    assert_eq!(le_bytes(uuid::SERVICE)[15], 0x28);
    assert_eq!(le_bytes(uuid::SERVICE)[0], 0x44);
}

#[test]
fn writes_are_taken_only_whole() {
    assert_eq!(Send::decode(&[0; 13]), Err(Malformed::Length));
    assert!(Send::decode(&[0; 14]).is_ok());
    assert!(Send::decode(&[1; 14]).is_ok_and(|s| s.notify));
    let mut asks_two = [0; 14];
    asks_two[0] = 2;
    assert_eq!(Send::decode(&asks_two), Err(Malformed::Value));
    assert!(Send::decode(&[0; Send::MAX_LEN]).is_ok());
    assert_eq!(
        Send::decode(&[0; Send::MAX_LEN + 1]),
        Err(Malformed::Length)
    );
    assert_eq!(Confirm::decode(&[0; 5]), Err(Malformed::Length));
    assert_eq!(MapPoint::decode(&[]), Err(Malformed::Length));
    assert_eq!(MapPoint::decode(&[0, 0]), Err(Malformed::Length));
    assert_eq!(MapPoint::decode(&[1; 7]), Err(Malformed::Length));
    assert_eq!(MapPoint::decode(&[2]), Err(Malformed::Value));
    assert_eq!(Clock::decode(&[0; 5]), Err(Malformed::Length));
    assert_eq!(Clock::decode(&[0; 7]), Err(Malformed::Length));
    assert_eq!(
        Clock::decode(&[0, 0, 0, 0, 0x03, 0x49]),
        Err(Malformed::Value)
    );
    assert_eq!(
        Clock::decode(&[0, 0, 0, 0, 0x03, 0x48]).map(|c| c.offset_min),
        Ok(840)
    );
    assert_eq!(
        Clock::decode(&[0, 0, 0, 0, 0xfd, 0x30]).map(|c| c.offset_min),
        Ok(-720)
    );
    assert_eq!(
        Clock::decode(&[0, 0, 0, 0, 0xfd, 0x2f]),
        Err(Malformed::Value)
    );
    assert_eq!(Ask::decode(&[]), Ok(Ask::Scan));
    assert_eq!(
        Ask::decode(&[1, 2, 3, 4, 5, 6]),
        Ok(Ask::Neighbour(NodeId([1, 2, 3, 4, 5, 6])))
    );
    assert_eq!(Ask::decode(&[0; 5]), Err(Malformed::Length));
    assert_eq!(Ask::decode(&[0; 7]), Err(Malformed::Length));
    assert_eq!(Malformed::Length.att_error(), 0x0D);
    assert_eq!(Malformed::Value.att_error(), 0x13);
}

#[test]
fn reads_ignore_what_a_later_version_appends() {
    let s = Status {
        relays: 9,
        ..Status::default()
    };
    let mut longer = [0xAA; Status::LEN + 3];
    longer[..Status::LEN].copy_from_slice(&s.encode());
    assert_eq!(Status::decode(&longer), Ok(s));
    assert_eq!(
        Status::decode(&longer[..Status::LEN - 1]),
        Err(Malformed::Length)
    );
    let n = Node {
        version: VERSION,
        oldest: OLDEST,
        id: NodeId([4; 6]),
        image: 9,
        room: 2,
        faults: Faults::default(),
    };
    let mut longer = [0xAA; Node::LEN + 1];
    longer[..Node::LEN].copy_from_slice(&n.encode());
    assert_eq!(Node::decode(&longer), Ok(n));
    // A node of link version 3 or older has no faults byte: what it says is
    // read, its version among it.
    assert_eq!(Node::decode(&longer[..Node::LEN - 1]), Ok(n));
    assert_eq!(
        Node::decode(&longer[..Node::LEN - 2]),
        Err(Malformed::Length)
    );
    let g = GivenBack {
        msg_id: WireId(1),
        wait_s: 2,
        why: Why::NoNeighbour,
    };
    let mut longer = [0xAA; GivenBack::LEN + 1];
    longer[..GivenBack::LEN].copy_from_slice(&g.encode());
    assert_eq!(GivenBack::decode(&longer), Ok(Some(g)));
    assert_eq!(GivenBack::decode(&[]), Ok(None));
    // The six bytes before why are no value: nothing ever sent them.
    assert_eq!(
        GivenBack::decode(&longer[..GivenBack::LEN - 1]),
        Err(Malformed::Length)
    );
    let mut unknown = g.encode();
    unknown[GivenBack::LEN - 1] = 3;
    assert_eq!(GivenBack::decode(&unknown), Err(Malformed::Value));
    assert_eq!(Message::decode(&[]), Ok(None));
    assert_eq!(Message::decode(&[1, 2, 3]), Err(Malformed::Length));
    let t = NodeTime {
        utc_s: 5,
        offset_min: -60,
        source: TimeSource::Phone,
    };
    let mut longer = [0xAA; NodeTime::LEN + 2];
    longer[..NodeTime::LEN].copy_from_slice(&t.encode());
    assert_eq!(NodeTime::decode(&longer), Ok(t));
    assert_eq!(NodeTime::decode(&longer[..6]), Err(Malformed::Length));
    let a = Answer {
        from: NodeId([3; 6]),
        addressed: false,
        status: bark_proto::status::Status::default(),
    };
    let mut longer = [0xAA; Answer::LEN + 2];
    longer[..Answer::LEN].copy_from_slice(&a.encode());
    assert_eq!(Answer::decode(&longer), Ok(Some(a)));
    assert_eq!(Answer::decode(&[]), Ok(None));
    assert_eq!(Answer::decode(&longer[..14]), Err(Malformed::Length));
}

#[test]
fn seconds_round_up_and_saturate() {
    let t = Instant::from_micros(10_000_000);
    assert_eq!(seconds_left(t, t), 0);
    assert_eq!(seconds_left(t, Instant::from_micros(5)), 0);
    assert_eq!(seconds_left(t, t + Duration::from_micros(1)), 1);
    assert_eq!(seconds_left(t, t + Duration::from_secs(1)), 1);
    assert_eq!(seconds_left(t, t + Duration::from_millis(1580)), 2);
    assert_eq!(seconds_left(t, Instant::MAX), u16::MAX);
}

/// Each side's version at least the other's oldest; the newer side's
/// declaration decides.
#[test]
fn versions_serve_each_other_when_each_meets_the_other_s_oldest() {
    assert!(compatible(VERSION, OLDEST));
    assert!(
        !compatible(OLDEST - 1, 0),
        "an app older than the node serves"
    );
    assert!(
        !compatible(VERSION + 1, VERSION + 1),
        "an app that serves only newer nodes"
    );
    assert!(
        compatible(VERSION + 5, VERSION),
        "a newer app that still serves this node"
    );
}

/// Notices keeps the newest 48, and a notification carries the newest
/// whole entries that fit: 4 in the 20 bytes of the default MTU, 48 in
/// the 244 of the node's (spec "Sending", Notices).
#[test]
fn notices_keep_the_newest_and_a_notification_the_newest_that_fit() {
    let notice = |i: u32| Notice {
        msg_id: WireId(i),
        kind: Kind::Arrived,
    };
    let mut n = Notices::default();
    assert!(n.is_empty());
    assert_eq!(Notices::decode(&[]), Ok(n));
    for i in 0..60 {
        n.told(notice(i));
    }
    let ids = |n: &Notices| n.iter().map(|e| e.msg_id.0).collect::<std::vec::Vec<_>>();
    assert_eq!(ids(&n), (12..60).rev().collect::<std::vec::Vec<_>>());
    let all = n.encode(value_room(ATT_MTU));
    assert_eq!(all.len(), 240);
    let few = n.encode(value_room(DEFAULT_ATT_MTU));
    assert_eq!(few.len(), 20);
    assert_eq!(ids(&Notices::decode(few).unwrap()), [59, 58, 57, 56]);
    // Not whole entries, too many, or a kind there is not.
    assert_eq!(Notices::decode(&all[..21]), Err(Malformed::Length));
    assert_eq!(Notices::decode(&[0; 245]), Err(Malformed::Length));
    let mut b = [0, 0, 0, 1, 13];
    assert!(Notices::decode(&b).is_ok());
    b[4] = 0;
    assert!(Notices::decode(&b).is_ok());
    for kind in [1, 2, 12, 15] {
        b[4] = kind;
        assert_eq!(Notices::decode(&b), Err(Malformed::Value));
    }
}

/// The guests' bits: a tag's bit is the tag modulo 64, bit b mod 8 of
/// byte b / 8; the Service Data is the public node's UUID, least
/// significant byte first, then the bits, and another UUID's carries none
/// (spec "Public nodes", The guests' bits).
#[test]
fn the_guests_bits() {
    for tag in 0..=u8::MAX {
        let b = usize::from(tag % 64);
        let bytes = GuestBits::of(tag).encode();
        for (i, &byte) in bytes.iter().enumerate() {
            let want = if i == b / 8 { 1 << (b % 8) } else { 0 };
            assert_eq!(byte, want, "tag {tag}");
        }
        assert!(GuestBits::of(tag).has(tag));
        assert!(GuestBits::of(tag).has(tag.wrapping_add(64)));
        assert!(!GuestBits::of(tag).has(tag.wrapping_add(1)));
    }
    let bits = GuestBits(GuestBits::of(3).0 | GuestBits::of(200).0);
    assert_eq!(GuestBits::decode(bits.encode()), bits);
    let data = bits.service_data();
    assert_eq!(&data[..16], &le_bytes(uuid::PUBLIC_NODE));
    assert_eq!(GuestBits::of_service_data(&data), Some(bits));
    let mut longer = [0xAA; GuestBits::SERVICE_DATA_LEN + 1];
    longer[..GuestBits::SERVICE_DATA_LEN].copy_from_slice(&data);
    assert_eq!(GuestBits::of_service_data(&longer), Some(bits));
    assert_eq!(GuestBits::of_service_data(&data[..23]), None);
    let mut other = data;
    other[..16].copy_from_slice(&le_bytes(uuid::SERVICE));
    assert_eq!(GuestBits::of_service_data(&other), None);
}

#[test]
fn every_value_fits_its_pdu() {
    assert_eq!(value_room(ATT_MTU), 244);
    assert_eq!(value_room(DEFAULT_ATT_MTU), 20);
    assert_eq!(Status::LEN, 20);
    assert_eq!(Answer::LEN, 31);
    assert_eq!(Node::LEN, 14);
    assert_eq!(home::Home::LEN, 8);
}

#[test]
fn the_empty_status_is_the_default() {
    assert_eq!(Status::EMPTY, Status::default());
}

#[test]
fn public_writes() {
    assert_eq!(
        PublicWrite::decode(&[0]),
        Ok(PublicWrite::Set(Public(false)))
    );
    assert_eq!(
        PublicWrite::decode(&[1]),
        Ok(PublicWrite::Set(Public(true)))
    );
    assert_eq!(PublicWrite::decode(&[2]), Ok(PublicWrite::Unpair));
    assert_eq!(PublicWrite::Unpair.encode(), [2]);
    assert_eq!(PublicWrite::decode(&[3]), Err(Malformed::Value));
    assert_eq!(PublicWrite::decode(&[2, 0]), Err(Malformed::Length));
    // The read stays a setting.
    assert_eq!(Public::decode(&[2]), Err(Malformed::Value));
}

#[test]
fn recipient_and_public_are_taken_whole() {
    // The tag, the versions and the person's name; a guest's, no name.
    let named = Recipient {
        tag: 0xab,
        version: 5,
        oldest: 5,
        name: phones::Name::new("Åsa".as_bytes()).unwrap(),
    };
    assert!(named.compatible());
    let mut b = [0; Recipient::MAX_LEN];
    let n = named.encode(&mut b);
    assert_eq!(&b[..n], &[0xab, 5, 5, 0xc3, 0x85, b's', b'a']);
    assert_eq!(Recipient::decode(&b[..n]), Ok(named));
    assert_eq!(
        Recipient::decode(&b[..3]).map(|r| r.name),
        Ok(phones::Name::EMPTY)
    );
    assert_eq!(Recipient::decode(&[]), Err(Malformed::Length));
    assert_eq!(Recipient::decode(&[0xab]), Err(Malformed::Length));
    assert_eq!(Recipient::decode(&[1, 1]), Err(Malformed::Length));
    assert_eq!(Recipient::decode(&[1; 36]), Err(Malformed::Length));
    // Not UTF-8: 0xFF never is, so a name never reads as erased flash.
    assert_eq!(Recipient::decode(&[1, 1, 1, 0xff]), Err(Malformed::Value));
    assert_eq!(Public::decode(&Public(true).encode()), Ok(Public(true)));
    assert_eq!(Public::decode(&[0]), Ok(Public(false)));
    assert_eq!(Public::decode(&[2]), Err(Malformed::Value));
    assert_eq!(Public::decode(&[1, 1]), Err(Malformed::Length));
}
