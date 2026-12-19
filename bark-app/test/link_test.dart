// The byte vectors of bark-link/src/tests.rs, test `vectors` and its
// neighbours, so that the app reads and writes what the node does; and
// how a bonded phone tells that the node no longer holds its bond.

import 'package:bark_app/ble_link.dart';
import 'package:bark_app/link.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:universal_ble/universal_ble.dart';

void main() {
  final kyiv = Position.fromDegrees(50.45, 30.52);
  final to = [1, 2, 3, 4, 5, 6];
  final hello = 'hello'.codeUnits;

  test('position encodes as the radio does', () {
    expect(kyiv.encode(), [0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80]);
    expect(Position.decode(kyiv.encode()), kyiv);
  });

  test('position round-trips at the ends of its range', () {
    for (final (lat, lon) in [
      (0.0, 0.0),
      (-89.9, 179.9),
      (89.9, -179.9),
      (-90.0, -180.0),
    ]) {
      final p = Position.fromDegrees(lat, lon);
      expect(Position.decode(p.encode()), p);
      expect((p.latDeg - lat).abs() <= Position.unitDeg, isTrue);
      expect((p.lonDeg - lon).abs() <= Position.unitDeg, isTrue);
    }
    // Clamped, as the node clamps.
    final top = Position.fromDegrees(90.0, 180.0);
    expect(top.lat, (1 << 24) - 1);
    expect(top.lon, (1 << 25) - 1);
  });

  test('send and its message ID', () {
    final dst = Address(kyiv, to);
    // "notify(1) dst_pos(7) dst_id(6) payload(0–224)": the notify bit
    // first, 1 set, 0 not (spec "Phone link", The service).
    expect(encodeSend(dst, hello, notify: true), [
      1, 0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80, 1, 2, 3, 4, 5, 6, //
      ...hello,
    ]);
    expect(encodeSend(dst, hello, notify: false)[0], 0);
    // The ask is not hashed: the message ID is the same either way.
    expect(msgId(dst, hello), 0x357b6010);
    expect(
      () => encodeSend(dst, List.filled(maxPayload + 1, 0), notify: true),
      throwsA(isA<Malformed>()),
    );
    expect(
      encodeSend(dst, List.filled(maxPayload, 0), notify: false).length,
      238,
    );
  });

  // "msg_id(4) kind(1) for each of up to 48, newest first, kind 13
  // arrived, 14 not there, 0 no way; empty when none" (spec "Phone link",
  // The service).
  test('Notices: entries of five bytes, newest first, at most 48', () {
    expect(Notice.decode([]), isEmpty);
    final three = Notice.decode([
      0x35, 0x7b, 0x60, 0x10, 13, //
      0, 0, 0, 7, 14,
      0, 0, 0, 9, 0,
    ]);
    expect(three.map((n) => (n.msgId, n.kind)), [
      (0x357b6010, NoticeKind.arrived),
      (7, NoticeKind.notThere),
      (9, NoticeKind.noWay),
    ]);
    expect(Notice.encode(three), [
      0x35, 0x7b, 0x60, 0x10, 13, 0, 0, 0, 7, 14, 0, 0, 0, 9, 0, //
    ]);
    expect(Notice.most, 48);
    // 4 at the default MTU: 20 bytes.
    expect((defaultAttMtu - 3) ~/ Notice.len, 4);
    final full = List.generate(48, (i) => Notice(i, NoticeKind.arrived));
    expect(Notice.decode(Notice.encode(full)).length, 48);
    for (final bad in [
      [0, 0, 0, 1],
      [0, 0, 0, 1, 1],
      [0, 0, 0, 1, 12],
      [0, 0, 0, 1, 15],
      Notice.encode([...full, const Notice(1, NoticeKind.arrived)]),
    ]) {
      expect(() => Notice.decode(bad), throwsA(isA<Malformed>()));
    }
  });

  // "A notice put first between them moves the value by whole entries,
  // so a torn read decodes, but the entry across the tear may join one
  // message's ID to another's kind" (spec "Phone link", Sending, Notices).
  test('Notices torn by notices put first between the parts of a read '
      'decodes, one entry garbled', () {
    Notice entry(int i) => Notice(
      (0x9e3779b1 * (i + 1)) & 0xffffffff,
      i.isEven ? NoticeKind.arrived : NoticeKind.notThere,
    );
    for (final mtu in [23, 50, 100, 185]) {
      final part = mtu - 1;
      for (var n = 1; n <= Notice.most; n++) {
        for (final more in [1, 2, 3]) {
          // Newest first: entry n + more - 1 is the newest after.
          final before = [for (var i = n - 1; i >= 0; i--) entry(i)];
          final after = [for (var i = n + more - 1; i >= 0; i--) entry(i)]
              .take(Notice.most)
              .toList();
          final old = Notice.encode(before), now = Notice.encode(after);
          final real = {for (final e in after) (e.msgId, e.kind)};
          for (var at = part; at < old.length; at += part) {
            final torn = [...old.take(at), ...now.skip(at)];
            final read = Notice.decode(torn);
            final garbled = read
                .where((e) => !real.contains((e.msgId, e.kind)))
                .toList();
            expect(garbled.length, lessThanOrEqualTo(1));
          }
        }
      }
    }
  });

  test('FNV-1a as published', () {
    int fnv(List<int> b) =>
        b.fold(0x811c9dc5, (h, x) => ((h ^ x) * 0x01000193) & 0xffffffff);
    expect(fnv([]), 0x811c9dc5);
    expect(fnv('a'.codeUnits), 0xe40c292c);
    expect(fnv('foobar'.codeUnits), 0xbf9cf968);
    final dst = Address(kyiv, to);
    expect(msgId(dst, hello), fnv([...dst.encode(), ...hello]));
  });

  test('status', () {
    final s = Status(
      ready: true,
      externalPower: true,
      booting: true,
      relays: 3,
      bootLeftS: 100,
      address: kyiv,
      inbox: 2,
      heard: 5,
      installing: 0x0118,
      phones: 7,
      gpsCn0: 31,
      gpsAge: 37,
    );
    final bytes = [
      0x63, 0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80, 0, 0, 3, 5, 0, 100, //
      0x01, 0x18, 2, 7, 31, 37,
    ];
    expect(s.encode(), bytes);
    final d = Status.decode(bytes);
    expect(d.ready && d.externalPower && d.booting, isTrue);
    expect(d.sleepy || d.carried || d.mapPoint || d.anchorless, isFalse);
    expect(
      [
        d.relays,
        d.bootLeftS,
        d.batteryMv,
        d.inbox,
        d.heard,
        d.installing,
        d.phones,
        d.gpsCn0,
        d.gpsAge,
      ],
      [3, 100, 0, 2, 5, 0x0118, 7, 31, 37],
    );
    expect(d.address, kyiv);
    // Each flag is its own bit.
    for (var bit = 0; bit < 8; bit++) {
      final one = Status.decode([1 << bit, ...List.filled(Status.len - 1, 0)]);
      expect(one.encode()[0], 1 << bit);
    }
  });

  test('Status bit 5 says the node has an address, and the address field '
      'is read only with it (spec "Phone link", Status)', () {
    final with5 = Status.decode(Status(sleepy: true, address: kyiv).encode());
    expect(with5.encode()[0], 1 << 5 | 1 << 2);
    expect(with5.address, kyiv);
    // Bit 5 clear: no address, whatever the field holds.
    final bytes = Status(address: kyiv).encode()..[0] = 0;
    expect(Status.decode(bytes).address, isNull);
    expect(const Status().encode().sublist(1, 1 + Position.wireLen), [
      for (var i = 0; i < Position.wireLen; i++) 0,
    ]);
  });

  test('a sleepy node with an anchor sends a position with no address; '
      'a relay or a node in anchorless mode only with one', () {
    // Sleepy, past its first rotation, not in anchorless mode: an anchor.
    expect(const Status(sleepy: true).sendsPosition, isTrue);
    expect(const Status(sleepy: true, booting: true).sendsPosition, isFalse);
    expect(const Status(sleepy: true, anchorless: true).sendsPosition, isFalse);
    expect(const Status().sendsPosition, isFalse);
    expect(Status(address: kyiv).sendsPosition, isTrue);
    expect(
      Status(sleepy: true, anchorless: true, address: kyiv).sendsPosition,
      isTrue,
    );
  });

  test('a node takes no message for want of a place and an anchor only '
      'while not ready, with no address, a relay or in anchorless mode', () {
    expect(const Status().noPlaceNoAnchor, isTrue);
    expect(
      const Status(sleepy: true, anchorless: true).noPlaceNoAnchor,
      isTrue,
    );
    // Ready: it takes messages, knowing its last anchor's position.
    expect(const Status(ready: true).noPlaceNoAnchor, isFalse);
    // An address.
    expect(Status(address: kyiv).noPlaceNoAnchor, isFalse);
    // Sleepy with an anchor not yet answered, or in its first rotation:
    // not ready for another reason.
    expect(const Status(sleepy: true).noPlaceNoAnchor, isFalse);
    expect(const Status(sleepy: true, booting: true).noPlaceNoAnchor, isFalse);
  });

  test('a GPS reading age code', () {
    // The core's codes (`bark-proto` `status::ReadingAge`).
    expect(gpsAgeMinutes(0), 0);
    expect(gpsAgeMinutes(15), 15);
    expect(gpsAgeMinutes(16), 16);
    expect(gpsAgeMinutes(20), 24);
    expect(gpsAgeMinutes(37), 68);
    expect(gpsAgeMinutes(254), 983024);
    expect(gpsAgeMinutes(gpsAgeNone), isNull);
  });

  test('status ignores what a later version appends', () {
    final s = Status(relays: 9, heard: 11).encode();
    expect(Status.decode([...s, 0xaa, 0xaa, 0xaa]).heard, 11);
    expect(
      () => Status.decode(s.sublist(0, Status.len - 1)),
      throwsA(isA<Malformed>()),
    );
  });

  // "with b = t mod 64, the bit of tag t is bit b mod 8, counted from the
  // least significant, of byte b / 8 ... Tag 0x25 alone:
  // `00 00 00 00 20 00 00 00`" (spec "Phone link", Public nodes, The
  // guests' bits).
  test('the guests\' bits: one bit for each tag modulo 64', () {
    expect(guestBit(0x25), [0, 0, 0, 0, 0x20, 0, 0, 0]);
    expect(guestBit(0x25 + 64), guestBit(0x25));
    expect(guestBit(0), [1, 0, 0, 0, 0, 0, 0, 0]);
    expect(guestBit(255), [0, 0, 0, 0, 0, 0, 0, 0x80]);
    expect(nodeIdOf('bark-fa4e00000001'), [0xfa, 0x4e, 0, 0, 0, 1]);
    expect(nodeIdOf('aa:bb:cc:dd:ee:ff'), isNull);
  });

  test('given back: an ID, a wait and why', () {
    expect(const GivenBack(0x357b6010, 200, Why.busy).encode(), [
      0x35, 0x7b, 0x60, 0x10, 0, 200, 0, //
    ]);
    final g = GivenBack.decode([0x35, 0x7b, 0x60, 0x10, 0, 200, 0])!;
    expect([g.msgId, g.waitS, g.why], [0x357b6010, 200, Why.busy]);
    expect(GivenBack.decode([0, 0, 0, 1, 0, 0, 1])!.why, Why.noNeighbour);
    // No way is told in Notices: why 2 is malformed.
    expect(
      () => GivenBack.decode([0, 0, 0, 1, 0, 0, 2]),
      throwsA(isA<Malformed>()),
    );
    expect(GivenBack.decode([]), isNull);
    // The 6 bytes it was before the node said why are not whole.
    expect(
      () => GivenBack.decode([0x35, 0x7b, 0x60, 0x10, 0, 200]),
      throwsA(isA<Malformed>()),
    );
    expect(() => GivenBack.decode([1, 2, 3]), throwsA(isA<Malformed>()));
    // What a later version appends is not read.
    final later = GivenBack.decode([0x35, 0x7b, 0x60, 0x10, 0, 200, 1, 0xaa])!;
    expect(
      [later.msgId, later.waitS, later.why],
      [0x357b6010, 200, Why.noNeighbour],
    );
    expect(
      () => GivenBack.decode([0x35, 0x7b, 0x60, 0x10, 0, 0, 3]),
      throwsA(isA<Malformed>()),
    );
  });

  test('public and the unpairing', () {
    expect(encodePublic(false), [0]);
    expect(encodePublic(true), [1]);
    expect(encodeUnpair(), [2]);
  });

  test('node', () {
    final n = NodeInfo(to, 7, room: 3, flashFails: true);
    expect(n.encode(), [
      linkVersion, linkVersion, 1, 2, 3, 4, 5, 6, 0, 0, 0, 7, 3, 1, //
    ]);
    expect(NodeInfo.decode(n.encode()).flashFails, isTrue);
    // The faults' other bits, and what a later version appends after
    // them, are ignored.
    final d = NodeInfo.decode([
      2, 1, 1, 2, 3, 4, 5, 6, 0, 0, 0, 7, 0, 0xfe, 0xaa, //
    ]);
    expect([d.version, d.oldest, d.image, d.room], [2, 1, 7, 0]);
    expect(d.flashFails, isFalse);
    expect(d.id, to);
    expect(nodeName(to), 'bark-010203040506');
    expect(shownName(nodeName(to)), 'ID 010203040506');
    expect(shownName('a phone'), 'a phone');
  });

  test('inbox and confirm', () {
    expect(InboxMessage.decode([]), isNull);
    expect(() => InboxMessage.decode([1, 2, 3]), throwsA(isA<Malformed>()));
    final m = InboxMessage.decode([0x35, 0x7b, 0x60, 0x10, ...hello])!;
    expect(m.msgId, 0x357b6010);
    expect(m.payload, hello);
    expect(InboxMessage.decode([0, 0, 0, 1])!.payload, isEmpty);
    expect(encodeConfirm(0x357b6010), [0x35, 0x7b, 0x60, 0x10]);
  });

  test('clock', () {
    // 2026-11-05 12:35:19 UTC, at UTC+01:00 and UTC−03:30.
    expect(encodeClock(1793882119, 60), [0x6a, 0xec, 0x78, 0x07, 0, 60]);
    expect(encodeClock(1793882119, -210), [0x6a, 0xec, 0x78, 0x07, 0xff, 0x2e]);
    expect(() => encodeClock(0, 841), throwsA(isA<Malformed>()));
    expect(encodeClock(0, -720), [0, 0, 0, 0, 0xfd, 0x30]);
    const t = NodeTime(1793882119, 60, TimeSource.gps);
    expect(t.encode(), [0x6a, 0xec, 0x78, 0x07, 0, 60, 1]);
    expect(const NodeTime(1793882119, 60, TimeSource.none).encode(), [
      0, 0, 0, 0, 0, 60, 0, //
    ]);
    final d = NodeTime.decode([0x6a, 0xec, 0x78, 0x07, 0xff, 0x2e, 2, 0xaa]);
    expect(
      [d.utcS, d.offsetMin, d.source],
      [1793882119, -210, TimeSource.phone],
    );
    expect(
      () => NodeTime.decode([0, 0, 0, 0, 0, 0]),
      throwsA(isA<Malformed>()),
    );
    expect(
      () => NodeTime.decode([0, 0, 0, 0, 0, 0, 3]),
      throwsA(isA<Malformed>()),
    );
  });

  test('map point', () {
    expect(encodeMapPoint(null), [0]);
    expect(encodeMapPoint(kyiv), [1, 0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80]);
  });

  test('address as hex', () {
    final a = Address(kyiv, to);
    expect(a.toString(), '47c0490ad9ff80010203040506');
    final p = Address.parse('47c0490a d9ff80:01-02-03-04-05-06')!;
    expect(p.pos, kyiv);
    expect(p.id, to);
    expect(Address.parse('47c0490ad9ff8001020304050'), isNull);
    expect(Address.parse('zz'), isNull);
  });

  // bark-link/src/home.rs, test `vectors`.
  test('home', () {
    expect(encodeHome(null), [0]);
    final k = List.generate(mailboxKeyLen, (i) => i);
    expect(encodeHome((key: k, sent: 0x01020304)), [1, ...k, 1, 2, 3, 4]);
    expect(encodeHome((key: k, sent: 0)).length, 37);
    expect(() => encodeHome((key: [1, 2], sent: 1)), throwsA(isA<Malformed>()));
    final h = NodeHome.decode([1, 0, 0, 0, 17, 1, 2, 3, 9]);
    expect((h.set, h.mine, h.oldest, h.newest), (true, false, 17, 0x010203));
    expect(h.encode(), [1, 0, 0, 0, 17, 1, 2, 3]);
    expect(NodeHome.decode([1, 1, 0, 0, 0, 0, 0, 0]).mine, isTrue);
    expect(
      () => NodeHome.decode([1, 2, 0, 0, 0, 0, 0, 0]),
      throwsA(isA<Malformed>()),
    );
    expect(
      () => NodeHome.decode([2, 0, 0, 0, 0, 0, 0, 0]),
      throwsA(isA<Malformed>()),
    );
    expect(
      () => NodeHome.decode([1, 0, 0, 0, 0, 0, 0]),
      throwsA(isA<Malformed>()),
    );
    expect(() => NodeHome.decode([1]), throwsA(isA<Malformed>()));
  });

  // bark-link/src/lib.rs, `Recipient::encode`, `decode`, `compatible`.
  test('recipient and the versions each side serves', () {
    expect(encodeRecipient(0x2a, ''), [0x2a, linkVersion, oldestNode]);
    expect(encodeRecipient(0x2a, 'Ann'), [
      0x2a, linkVersion, oldestNode, 0x41, 0x6e, 0x6e, //
    ]);
    // Cut to 32 bytes at a character's end: an ö is two.
    final cut = encodeRecipient(1, 'ö' * 20);
    expect(cut.length, 3 + 32);
    expect(decodeRecipient(cut).name, 'ö' * 16);
    expect(nameBytes('a${'ö' * 16}').length, 31);
    expect(() => encodeRecipient(256, ''), throwsA(isA<Malformed>()));
    expect(() => decodeRecipient([7]), throwsA(isA<Malformed>()));
    expect(() => decodeRecipient([1, 2]), throwsA(isA<Malformed>()));

    NodeInfo node(int version, int oldest) =>
        NodeInfo(to, 1, version: version, oldest: oldest, room: 1);
    expect(servesEachOther(node(linkVersion, oldestNode)), isTrue);
    expect(servesEachOther(node(linkVersion + 1, linkVersion)), isTrue);
    expect(servesEachOther(node(linkVersion + 2, linkVersion + 1)), isFalse);
    expect(
      notServedLine(node(linkVersion + 2, linkVersion + 1)),
      '${nodeLabel(to)} needs a newer app. Update the app.',
    );
    expect(servesEachOther(node(oldestNode - 1, 0)), isFalse);
    expect(
      notServedLine(node(oldestNode - 1, 0)),
      '${nodeLabel(to)} needs newer firmware. Update the node.',
    );
    // As a node of link version 1 writes it, before the faults byte.
    final short = node(1, 1).encode().sublist(0, NodeInfo.lenBeforeFaults);
    final old = NodeInfo.decode(short);
    expect(old.id, to);
    expect(old.flashFails, isFalse);
    expect(servesEachOther(old), isFalse);
    expect(() => NodeInfo.decode(short.sublist(1)), throwsA(isA<Malformed>()));
  });

  // bark-link/src/phones.rs, `PhonesWrite::encode`, `Phones::page`,
  // `decode_page`.
  test('phones', () {
    expect(encodePhonesFrom(4), [0, 4]);
    expect(() => encodePhonesFrom(8), throwsA(isA<Malformed>()));
    expect(encodeCodeAsk(), [1]);
    expect(encodeByCode(0x0102, RecordChange.bond, 123456), [
      2, 1, 2, 1, 0x01, 0xe2, 0x40, //
    ]);
    expect(encodeByCode(3, RecordChange.both, 0), [2, 0, 3, 3, 0, 0, 0]);
    // `phones_writes_are_taken_whole`: the home of 0x0102 with 999 999,
    // and what 4, the owner's mark.
    expect(encodeByCode(0x0102, RecordChange.home, 999999), [
      2, 1, 2, 2, 0x0f, 0x42, 0x3f, //
    ]);
    expect(encodeByCode(1, RecordChange.owner, 9), [2, 0, 1, 4, 0, 0, 9]);
    expect(
      () => encodeByCode(3, RecordChange.bond, codes),
      throwsA(isA<Malformed>()),
    );
    final page = PhonesPage.decode([
      5,
      0, 7, 0x1b, 0x01, 0x3a, 0x2a, 3, 0x41, 0x6e, 0x6e, //
      0, 9, 0x22, 0, 0, 0, 0, //
    ]);
    expect(page.next, 5);
    final [a, b] = page.records;
    expect(
      (a.number, a.paired, a.home, a.linked, a.mine, a.tag, a.day, a.name),
      (7, true, true, false, true, 0x2a, 0x013a, 'Ann'),
    );
    expect(
      (b.number, b.paired, b.home, b.owner, b.tag, b.name),
      (9, false, true, true, null, ''),
    );
    expect(a.owner, isFalse);
    expect(PhonesPage.decode(page.encode()).encode(), page.encode());
    expect(PhonesPage.decode([0]).records, isEmpty);
    expect(() => PhonesPage.decode([]), throwsA(isA<Malformed>()));
    expect(
      () => PhonesPage.decode([0, 0, 1, 1, 0, 0, 0, 4, 0x41]),
      throwsA(isA<Malformed>()),
    );
    expect(dayOf(0), isNull);
    expect(dayOf(1), DateTime.utc(2026));
    expect(dayOf(314), DateTime.utc(2026, 11, 10));
  });

  // bark-link/src/neighbours.rs, tests `vectors`, `a_page_fills_one_pdu`,
  // `reads_ignore_what_a_later_version_appends`, `quality_follows_the_margin`.
  test('neighbours', () {
    expect(NeighbourPage.perPage, 12);
    expect(NeighbourPage.header + 12 * Neighbour.len, 239);
    expect(encodeNeighboursFrom(7), [7]);
    final n = Neighbour(
      to,
      kyiv,
      rssiDdbm: -1105,
      ageS: 300,
      sleepy: true,
      anchor: true,
      proven: true,
      formats: const Formats(0x22),
    );
    final b = NeighbourPage(-118, 20, kyiv, [n]).encode();
    expect(b, [
      20, 0x8a, 0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80, 0x01, 19, //
      1, 2, 3, 4, 5, 6, 0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80, //
      0xfb, 0xaf, 0x01, 0x2c, 0x91, 0x22,
    ]);
    final p = NeighbourPage.decode(b);
    expect((p.floorDbm, p.next, p.own), (-118, 20, kyiv));
    expect(p.formats, const Formats(1));
    final d = p.neighbours.single;
    expect(d.id, to);
    expect((d.position, d.rssiDdbm, d.ageS), (kyiv, -1105, 300));
    expect((d.sleepy, d.anchor, d.proven, d.banned), (true, true, true, false));
    expect(d.formats, const Formats(0x22));
    // A later version's neighbour, three bytes longer, read the same.
    final longer = [
      ...b.sublist(0, 10),
      22,
      ...b.sublist(11),
      0xaa,
      0xaa,
      0xaa,
    ];
    expect(NeighbourPage.decode(longer).neighbours.single.rssiDdbm, -1105);
    expect(
      () => NeighbourPage.decode(b.sublist(0, 29)),
      throwsA(isA<Malformed>()),
    );
    expect(
      () => NeighbourPage.decode(b.sublist(0, 10)),
      throwsA(isA<Malformed>()),
    );
    // A full page is one read.
    final full = NeighbourPage(-118, 12, kyiv, [
      for (var i = 0; i < 12; i++) n,
    ]).encode();
    expect(full.length, 239);
    expect(NeighbourPage.decode(full).neighbours.length, 12);
    Quality q(int r) => Neighbour(to, kyiv, rssiDdbm: r, ageS: 0).quality(-118);
    expect(q(-1140), Quality.fragile);
    expect(q(-1139), Quality.fair);
    expect(q(-1112), Quality.fair);
    expect(q(-1110), Quality.good);
  });

  // bark-proto/src/wire.rs, tests `every_formats_byte_reads_as_the_rule_says`
  // and `the_format_shared_is_the_newest_both_speak`.
  test('formats', () {
    const f = Formats.new;
    for (final (a, b, shares) in [
      (0x01, 0x01, true),
      (0x22, 0x01, true),
      (0x02, 0x01, false),
      (0x02, 0x22, true),
      (0x00, 0x01, false),
      (0xe0, 0xe0, false),
      (0x45, 0x23, true),
      (0x45, 0x02, false),
    ]) {
      expect(f(a).shares(f(b)), shares, reason: '$a $b');
      expect(f(b).shares(f(a)), shares, reason: '$b $a');
    }
    expect((f(0xe3).newest, f(0xe3).oldest), (3, 1));
    expect((f(0xff).newest, f(0xff).oldest), (31, 24));
    // Which side needs an update: the lower newest, 0 above any.
    expect(f(1).behind(f(2)), isTrue);
    expect(f(2).behind(f(1)), isFalse);
    expect(f(1).behind(f(0)), isTrue);
    expect(f(0).behind(f(1)), isFalse);
  });

  test('ask and its answer', () {
    expect(encodeAsk(to), to);
    expect(() => encodeAsk([1, 2, 3]), throwsA(isA<Malformed>()));
    final s = NeighbourStatus(
      addressed: true,
      address: kyiv,
      sleepy: true,
      battery: 57,
      heard: 5,
      strong: 3,
      proven: 2,
      gpsCn0: 23,
      gpsAge: 20,
      version: 0x01020304,
      gathers: 14,
      blocks: 31,
      complete: 14,
      have: 40,
    );
    final b = Answer(to, s).encode();
    expect(b, [
      1, 2, 3, 4, 5, 6, 0x03, 57, 5, 3, 2, 23, 20, 1, 2, 3, 4, //
      0, 0, 0, 14, 31, 14, 40, 0x47, 0xc0, 0x49, 0x0a, 0xd9, 0xff, 0x80,
    ]);
    // The link crate's vector (`bark-link` `vectors`).
    expect(Answer.len, 31);
    final d = Answer.decode(b)!;
    expect(d.id, to);
    expect(d.status.encode(), s.encode());
    expect(d.status.gpsCn0, 23);
    expect(d.status.address, kyiv);
    expect(d.status.lines, [
      'SLEEPY NO ANCHOR',
      'BATTERY 57%',
      'KNOWN 5/3/2',
      'V16909060',
      'GET V14 14/31',
    ]);
    // A notification's 20 bytes at the default MTU, and the least it may
    // carry: gathering none and no address, the GPS's signal and its age
    // still there, and the flag that it has an address.
    for (final cut in [17, 20, 30]) {
      final c = Answer.decode(b.sublist(0, cut))!.status;
      expect([c.gathers, c.blocks, c.complete, c.have], [0, 0, 0, 0]);
      expect(c.address, isNull);
      expect(c.addressed, isTrue);
      expect(Answer.decode(b.sublist(0, cut))!.status.gpsCn0, 23);
      expect(Answer.decode(b.sublist(0, cut))!.status.gpsAge, 20);
      expect(Answer.decode(b.sublist(0, cut))!.status.lines, [
        'SLEEPY NO ANCHOR',
        'BATTERY 57%',
        'KNOWN 5/3/2',
        'V16909060',
      ]);
    }
    // Empty before the first answer; short is malformed; the flags'
    // spare bits and what a later version appends are ignored.
    expect(Answer.decode([]), isNull);
    expect(() => Answer.decode(b.sublist(0, 16)), throwsA(isA<Malformed>()));
    final later = [...b.sublist(0, 6), 0xe3, ...b.sublist(7), 0xaa];
    expect(Answer.decode(later)!.status.encode(), s.encode());
    // Bit 0 clear: no address, whatever the field holds.
    final none = [...b]..[6] &= ~1;
    expect(Answer.decode(none)!.status.address, isNull);
    expect(Answer.decode(none)!.status.addressed, isFalse);
    // Each flag is its own bit.
    for (var bit = 0; bit < 5; bit++) {
      final one = NeighbourStatus.decode([
        1 << bit,
        ...List.filled(NeighbourStatus.ungatheredLen - 1, 0),
      ]);
      expect(one.encode()[0], 1 << bit);
    }
  });

  test('a neighbour\'s status in its screen\'s words', () {
    String role(bool addressed, bool sleepy, bool anchored, bool carried) =>
        NeighbourStatus(
          addressed: addressed,
          sleepy: sleepy,
          anchored: anchored,
          carried: carried,
        ).role;
    expect(role(true, true, true, false), 'SLEEPY ANCHORED');
    expect(role(false, true, false, true), 'SLEEPY NO ANCHOR');
    expect(role(false, false, false, true), 'RELAY NO PLACE');
    expect(role(true, false, false, true), 'CARRIED RELAY');
    expect(role(true, false, false, false), 'FIXED RELAY');
    String power(int battery, {bool usb = false}) =>
        NeighbourStatus(battery: battery, usb: usb).power;
    expect(power(0), 'BATTERY LOW');
    expect(power(1), 'BATTERY 1%');
    expect(power(100), 'BATTERY 100%');
    expect(power(101), 'BATTERY NOT READ');
    expect(power(254), 'BATTERY NOT READ');
    expect(power(255), 'BATTERY NOT READ');
    // On USB the reading is the charger's, whatever byte comes.
    expect(power(255, usb: true), 'POWER USB');
    expect(power(40, usb: true), 'POWER USB');
    expect(NeighbourStatus(battery: 40, usb: true).percent, isNull);
    // An unknown version is not shown.
    expect(const NeighbourStatus().lines, [
      'RELAY NO PLACE',
      'BATTERY NOT READ',
      'KNOWN 0/0/0',
    ]);
  });

  test('recipient and public', () {
    expect(encodeRecipient(0xcf, ''), [0xcf, linkVersion, oldestNode]);
    expect(() => encodeRecipient(256, ''), throwsA(isA<Malformed>()));
    expect(encodePublic(true), [1]);
    expect(encodePublic(false), [0]);
    expect(decodePublic([1]), isTrue);
    expect(decodePublic([0]), isFalse);
    for (final b in [
      <int>[],
      [2],
      [1, 0],
    ]) {
      expect(() => decodePublic(b), throwsA(isA<Malformed>()));
    }
  });

  test('a bonded phone\'s read the node refuses for want of its bond', () {
    UniversalBleException read(int status) => UniversalBleException(
      code: UniversalBleErrorCode.failed,
      message: 'Failed to read',
      details: '$status',
    );
    // Insufficient authentication, insufficient encryption, Android's
    // authentication failure.
    for (final status in [0x05, 0x0F, 0x89]) {
      expect(bondRefused(read(status)), isTrue);
    }
    // A link ended for authentication failure, a key missing, or
    // Android's authentication failure.
    for (final end in [0x05, 0x06, 0x89]) {
      expect(bondRefused(read(0x85), end: end), isTrue);
    }
    // Any other failure is not the bond's, nor a link that ended for
    // another reason: a supervision timeout, the node's or the phone's end,
    // Android's catch-all.
    expect(bondRefused(read(0x85)), isFalse);
    expect(bondRefused(StateError('timeout')), isFalse);
    for (final end in [0x08, 0x13, 0x16, 0x85]) {
      expect(bondRefused(StateError('timeout'), end: end), isFalse);
    }
  });
}
