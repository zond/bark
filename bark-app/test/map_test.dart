// The map against the fake node: its neighbours read in one page, a
// table longer than a page read whole across pages, and the screen: in
// the menu, a marker and a line for each, the legend, a tapped marker's
// details, and the blank background said when no street map can be had.
// Then Ask: each neighbour asked as the map opens, one that does not
// answer asked again every 2 s up to three asks, a refresh asking only
// those without an answer in the last 10 s, and the answers drawn in the
// words of the neighbours' screens. A node's sheet asks it alone, by the
// same rule, and says while it has no answer that it is asked or did
// not answer. The table is read at every status, and a read asked for
// during one brings another after it; a neighbour's age runs on from the
// read. A refresh has the node send a burst, on a relay and on a sleepy
// node alike: the table is read as each answer moves the node's status,
// and the asks wait until the burst has run; a node with no place, or a
// write that fails, is read and asked at once, with no spinner, and a
// disconnect or a shut map during a burst leaves nothing running. Last, nodes a finger cannot tell apart: one marker with
// their count, which lists them.

import 'dart:convert';
import 'dart:typed_data';

import 'dart:io';

import 'package:bark_app/app_layer.dart' show sentOf;
import 'package:bark_app/app.dart';
import 'package:bark_app/asks.dart';
import 'package:bark_app/card.dart';
import 'package:bark_app/contacts.dart';

import 'fake_ble.dart';
import 'fake_node.dart';
import 'fake_place.dart';

import 'package:bark_app/link.dart';
import 'package:bark_app/looking_around.dart';
import 'package:bark_app/main.dart';
import 'package:bark_app/me.dart';
import 'package:bark_app/node_link.dart';
import 'package:bark_app/phone_place.dart';
import 'package:bark_app/session.dart';
import 'package:bark_app/store.dart';
import 'package:bark_app/ui/fact_help.dart';
import 'package:bark_app/ui/map_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart' show LatLng;
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';

void main() {
  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());
  final start = DateTime.utc(2026, 11, 7);

  /// A sheet's line while its node is asked and has not answered.
  const asking = 'Asking it for power, neighbours and version\u2026';

  /// An app connected to the fake node, or to the node `make` gives.
  void run(
    void Function(FakeAsync, AppModel) body, {
    FakeNode Function(DateTime Function(), List<int>)? make,
  }) {
    fakeAsync((async) {
      DateTime now() => start.add(async.elapsed);
      final app = AppModel(
        sodium: sodium,
        me: Me(MemoryStore(), sodium, now),
        session: Session(store: MemoryStore(), now: now),
        contacts: Contacts(MemoryStore()),
        now: now,
      );
      app.load();
      async.flushMicrotasks();
      if (make != null) app.fakeNode = make(now, app.me.identity);
      app.connectFake();
      async.flushMicrotasks();
      body(async, app);
      app.disposeWithNode();
    });
  }

  NeighbourTable? read(FakeAsync async, AppModel app) {
    NeighbourTable? r;
    app.session.around.readNeighbours().then((v) => r = v);
    async.flushMicrotasks();
    return r;
  }

  String name(Neighbour n) => nodeName(n.id);

  test('the fake\'s neighbours, one of each quality, in one page', () {
    run((async, app) {
      final t = read(async, app)!;
      expect(t.floorDbm, FakeNode.floorDbm);
      expect(t.own, FakeNode.gps);
      expect(t.list.map(name), [
        for (final n in app.fakeNode!.neighbours.values) name(n),
      ]);
      expect(
        t.list.map((n) => n.quality(t.floorDbm)).toSet(),
        Quality.values.toSet(),
      );
      expect(app.session.around.neighbours, same(t));
    });
  });

  test('a table longer than a page is read whole', () {
    run((async, app) {
      final fake = app.fakeNode!;
      for (var slot = 30; slot < 50; slot++) {
        fake.neighbours[slot] = Neighbour(
          [0xfa, 0x4e, 0, 0, 2, slot],
          FakeNode.gps,
          rssiDdbm: -1000,
          ageS: 0,
        );
      }
      final t = read(async, app)!;
      expect(t.list.length, 25);
      final slots = fake.neighbours.keys.toList()..sort();
      expect(t.list.map(name), [
        for (final s in slots) name(fake.neighbours[s]!),
      ]);
    });
  });

  test('a neighbour that shares no format is asked nothing, left out of '
      'the count, and says which side needs an update', () {
    run((async, app) {
      final fake = app.fakeNode!..loseEvery = 0;
      final s = app.session;
      Neighbour speaking(int n, int byte) => Neighbour(
        [0xfa, 0x4e, 0, 0, 3, n],
        FakeNode.gps,
        rssiDdbm: -900,
        ageS: 0,
        formats: Formats(byte),
      );
      fake.neighbours[40] = speaking(1, 0x02);
      fake.neighbours[41] = speaking(2, 0x00);
      final t = read(async, app)!;
      expect(t.formats, const Formats(1));
      final newer = t.list.singleWhere((n) => n.formats.byte == 0x02);
      final none = t.list.singleWhere((n) => n.formats.byte == 0x00);
      expect(shares(t, newer) || shares(t, none), isFalse);
      // A node of format 1 is always the one behind: a newest of 0 is a
      // format after 31.
      expect(updateLine(t, newer), 'The node needs an update.');
      expect(updateLine(t, none), 'The node needs an update.');
      final older = (
        floorDbm: t.floorDbm,
        own: t.own,
        formats: const Formats(2),
        list: t.list,
        at: t.at,
      );
      final one = t.list.firstWhere((n) => n.formats.byte == 0x01);
      expect(updateLine(older, one), 'This neighbour needs an update.');
      expect(sharing(t).length, t.list.length - 2);
      expect(
        knownOf(t).value,
        knownOf((
          floorDbm: t.floorDbm,
          own: t.own,
          formats: t.formats,
          list: sharing(t).toList(),
          at: t.at,
        )).value,
      );
      // Some share a format: the node hears them.
      expect(s.around.updateInstead, isNull);
      s.around.askNeighbours(t.list);
      async.flushMicrotasks();
      expect(fake.asked, [
        for (final n in t.list)
          if (shares(t, n)) hex(n.id),
      ]);
      // Only those that share none: the update line, the node's first.
      fake.neighbours
        ..clear()
        ..[0] = none;
      read(async, app);
      expect(s.around.updateInstead, 'The node needs an update.');
      fake.neighbours[1] = speaking(3, 0x01);
      read(async, app);
      expect(s.around.updateInstead, isNull);
    });
  });

  test('while the node counts none heard, the table is read again as its '
      'relays move, and the update line comes and goes with them', () {
    run((async, app) {
      final fake = app.fakeNode!;
      final around = app.session.around;
      Neighbour relay(int n, int byte) => Neighbour(
        [0xfa, 0x4e, 0, 0, 4, n],
        FakeNode.gps,
        rssiDdbm: -900,
        ageS: 0,
        formats: Formats(byte),
      );
      void status(int relays, {int heard = 0}) {
        around.statusChanged(Status(relays: relays, heard: heard));
        async.flushMicrotasks();
      }

      // The node heard some, then none.
      status(3, heard: 3);
      fake.neighbours.clear();
      status(0);
      expect(around.neighbours!.list, isEmpty);
      expect(around.updateInstead, isNull);
      // A relay of a newer format heard: Status's relays move, and the
      // table is read again.
      fake.neighbours[0] = relay(1, 0x02);
      status(0);
      expect(around.neighbours!.list, isEmpty, reason: 'no move, no read');
      status(1);
      expect(around.updateInstead, 'The node needs an update.');
      expect(
        around.sentInstead,
        'the node needs an update, sending when it can',
      );
      // The node newer than its neighbours.
      fake.formats = const Formats(2);
      fake.neighbours
        ..clear()
        ..[1] = relay(2, 0x01);
      status(2);
      expect(around.updateInstead, 'Its neighbours need an update.');
      expect(
        around.sentInstead,
        'its neighbours need an update, sending when they can',
      );
      // One it shares a format with heard: no line, whatever the table.
      status(3, heard: 1);
      expect(around.updateInstead, isNull);
      expect(around.sentInstead, isNull);
      // None heard again: read again.
      status(2);
      expect(around.updateInstead, 'Its neighbours need an update.');
      // They expire: the relays move again, and the line goes.
      fake.neighbours.clear();
      status(0);
      expect(around.neighbours!.list, isEmpty);
      expect(around.updateInstead, isNull);
    });
  });

  test('each neighbour asked, the silent one again every 2 s, three times '
      'at most', () {
    run((async, app) {
      final fake = app.fakeNode!..loseEvery = 0;
      final s = app.session;
      final t = read(async, app)!;
      final silent = t.list.singleWhere(
        (n) => !fake.statuses.containsKey(hex(n.id)),
      );
      s.around.askNeighbours(t.list);
      async.flushMicrotasks();
      expect(fake.asked, [for (final n in t.list) hex(n.id)]);
      expect(s.around.answers, isEmpty);
      async.elapse(FakeNode.answerAfter);
      // Every neighbour but the one whose answer never comes.
      expect(s.around.answers.keys.toSet(), fake.statuses.keys.toSet());
      expect(s.around.answers.length, t.list.length - 1);
      final usb = s.around.answers[hex(t.list.first.id)]!;
      expect(usb.lines, [
        'FIXED RELAY',
        'POWER USB',
        'KNOWN 6/4/3',
        'V9',
        'GET V10 14/31',
      ]);
      // Not asked again before its round's wait is over, then asked
      // again at each, and no more after three asks.
      async.elapse(Asks.wait - FakeNode.answerAfter * 2);
      expect(fake.asked.length, t.list.length);
      async.elapse(FakeNode.answerAfter);
      expect(fake.asked.length, t.list.length + 1);
      expect(fake.asked.last, hex(silent.id));
      async.elapse(Asks.wait);
      expect(fake.asked.length, t.list.length + 2);
      async.elapse(Asks.wait * 5);
      expect(fake.asked.length, t.list.length + 2);
      expect(fake.asked.where((k) => k == hex(silent.id)).length, 3);
    });
  });

  test('once the map shuts, no neighbour is asked again', () {
    run((async, app) {
      final fake = app.fakeNode!..loseEvery = 0;
      final s = app.session;
      final t = read(async, app)!;
      // Shut before an ask was written: none is.
      s.around.askNeighbours(t.list);
      s.around.stopAsking();
      async.elapse(Asks.wait * 5);
      expect(fake.asked, isEmpty);
      // Shut after the first round: the silent one not asked again.
      s.around.askNeighbours(t.list);
      async.elapse(FakeNode.answerAfter);
      s.around.stopAsking();
      async.elapse(Asks.wait * 5);
      expect(fake.asked, [for (final n in t.list) hex(n.id)]);
    });
  });

  test('a lost ask is asked again and answered', () {
    run((async, app) {
      final fake = app.fakeNode!..loseEvery = 2;
      final s = app.session;
      final t = read(async, app)!;
      s.around.askNeighbours(t.list);
      async.flushMicrotasks();
      async.elapse(FakeNode.answerAfter);
      // Of the four that answer, the second and fourth asks are lost.
      expect(s.around.answers.length, 2);
      async.elapse(Asks.wait * 3);
      expect(s.around.answers.keys.toSet(), fake.statuses.keys.toSet());
      // Five, then the two lost and the silent one, then the one lost
      // again and the silent one.
      expect(fake.asked.length, 5 + 3 + 2);
    });
  });

  test('a refresh asks only those without an answer in the last 10 s', () {
    run((async, app) {
      final fake = app.fakeNode!..loseEvery = 0;
      final s = app.session;
      final t = read(async, app)!;
      final silent = hex(
        t.list.singleWhere((n) => !fake.statuses.containsKey(hex(n.id))).id,
      );
      s.around.askNeighbours(t.list);
      async.elapse(Asks.wait * 3);
      final first = fake.asked.length;
      fake.asked.clear();
      fake.statuses.remove(hex(t.list.first.id));
      s.around.askNeighbours(t.list);
      async.flushMicrotasks();
      // The answers kept, the silent one asked anew.
      expect(fake.asked, [silent]);
      expect(s.around.answers.length, t.list.length - 1);
      async.elapse(Asks.wait * 3);
      fake.asked.clear();
      // Past 10 s since they answered, every one is asked, and the old
      // answers stay until new ones come; the first's, which no longer
      // comes, stays.
      async.elapse(Asks.fresh);
      final old = s.around.answers[hex(t.list.first.id)];
      s.around.askNeighbours(t.list);
      async.flushMicrotasks();
      expect(fake.asked, [for (final n in t.list) hex(n.id)]);
      expect(s.around.answers.length, t.list.length - 1);
      async.elapse(Asks.wait * 3);
      expect(s.around.answers.length, t.list.length - 1);
      expect(s.around.answers[hex(t.list.first.id)], same(old));
      expect(first, t.list.length + 2);
    });
  });

  test('a read asked for while one runs brings one more after it, which '
      'sees what changed meanwhile', () {
    run((async, app) {
      final fake = app.fakeNode!..pageAfter = const Duration(milliseconds: 200);
      final s = app.session;
      final reads = fake.tableReads;
      NeighbourTable? first, second, third;
      s.around.readNeighbours().then((t) => first = t);
      async.flushMicrotasks();
      // Heard as the first read's page is on its way.
      fake.neighbours[40] = Neighbour(
        [0xfa, 0x4e, 0, 0, 2, 9],
        FakeNode.gps,
        rssiDdbm: -900,
        ageS: 0,
      );
      s.around.readNeighbours().then((t) => second = t);
      s.around.readNeighbours().then((t) => third = t);
      async.elapse(const Duration(seconds: 1));
      bool has(NeighbourTable t) =>
          t.list.any((n) => hex(n.id) == hex(fake.neighbours[40]!.id));
      expect(has(first!), isFalse);
      expect(has(second!), isTrue);
      expect(third, same(second));
      expect(has(s.around.neighbours!), isTrue);
      // The two asked for during the first share one read.
      expect(fake.tableReads, reads + 2);
    });
  });

  test('an ask of anything but a node ID is refused', () {
    run((async, app) {
      Object? error;
      app.fakeNode!.ask([1, 2, 3]).catchError((Object e) => error = e);
      async.flushMicrotasks();
      expect(error, isA<AttException>());
      expect((error as AttException).code, AttError.invalidLength);
    });
  });

  /// An app connected to the fake node, or to the node `make` gives, its
  /// map open on tiles from a server that answers nothing, as with no
  /// internet and nothing kept on the phone.
  Future<AppModel> openMap(
    WidgetTester t, {
    FakeNode Function(DateTime Function(), List<int>)? make,
    int loseEvery = 0,
    PhonePlace place = const NoPhonePlace(),
    TileProvider Function()? tiles,
  }) async {
    // The test's clock, which its timers follow.
    DateTime now() => t.binding.clock.now();
    final app = AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, now),
      session: Session(store: MemoryStore(), now: now),
      contacts: Contacts(MemoryStore()),
      now: now,
      place: place,
    );
    await t.runAsync(app.load);
    if (make != null) app.fakeNode = make(now, app.me.identity);
    app.connectFake();
    app.fakeNode!.loseEvery = loseEvery;
    await t.pump();
    await t.pump();
    await t.pumpWidget(
      MaterialApp(
        home: MapScreen(
          app,
          tiles:
              tiles ??
              () => NetworkTileProvider(
                cachingProvider: const DisabledMapCachingProvider(),
              ),
        ),
      ),
    );
    await t.pump();
    return app;
  }

  Future<void> shut(WidgetTester t, AppModel app) async {
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  }

  testWidgets('the map asks as it opens, again while one is silent, and '
      'when refreshed, and says the answers in the screens\' words', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(t);
    final fake = app.fakeNode!;
    final list = fake.neighbours.values.toList();
    await t.pump(FakeNode.answerAfter);
    // Each asked once, though every status reads the table again.
    expect(fake.asked.length, list.length);
    expect(fake.asked.toSet().length, list.length);
    expect(find.text('FIXED RELAY'), findsNWidgets(2));
    expect(find.text('CARRIED RELAY'), findsOneWidget);
    expect(find.text('SLEEPY ANCHORED'), findsOneWidget);

    // The sleepy one's details: whose node it is, a contact's home, over
    // its ID, then a row a fact in plain words, an icon named for screen
    // readers, a label and the value, in a fixed order; none of its
    // screen's words.
    Finder icon(String label) =>
        find.byWidgetPredicate((w) => w is Icon && w.semanticLabel == label);
    final sleepy = list.singleWhere((n) => n.sleepy);
    await t.runAsync(
      () => app.contacts.put(
        Contact(
          PersonCard(
            List.filled(32, 7),
            Address(sleepy.position, sleepy.id),
            0,
            'Olena',
          ),
          '',
        ),
      ),
    );
    await t.tap(icon(nodeLabel(sleepy.id)));
    await t.pumpAndSettle();
    final sheet = find.byType(BottomSheet);
    Finder line(String text) =>
        find.descendant(of: sheet, matching: find.text(text));
    Finder named(String label) =>
        find.descendant(of: sheet, matching: icon(label));
    // Named by its ID, the people at it under it.
    expect(
      t.getTopLeft(line(nodeLabel(sleepy.id))).dy,
      lessThan(t.getTopLeft(line('Home: Olena')).dy),
    );
    expect(line('SLEEPY ANCHORED'), findsNothing);
    final rows = [
      ('Role', named('role, sleepy')),
      ('Moving', named('moving')),
      ('Anchor', named('anchor')),
      // Its beats carry its anchor's position, its address.
      ('Place', named('place, its anchor\'s')),
      ('Power', named('battery')),
      ('Link', named('link strength, good')),
      ('Last heard', named('last heard')),
      ('Distance', named('distance')),
      ('Neighbours', named('neighbours')),
      ('GPS signal', named('GPS signal')),
      ('Version', named('firmware version')),
    ];
    final ys = <double>[];
    for (final (label, row) in rows) {
      expect(row, findsOneWidget);
      // Its plain label beside its icon, on the same line.
      expect(line(label), findsOneWidget);
      expect(t.getCenter(line(label)).dy, closeTo(t.getCenter(row).dy, 1));
      ys.add(t.getTopLeft(row).dy);
    }
    for (var i = 1; i < ys.length; i++) {
      expect(ys[i], greaterThan(ys[i - 1]));
    }
    expect(
      line('sleepy: wakes in windows, speaks through its anchor'),
      findsOneWidget,
    );
    expect(line('stays put'), findsOneWidget);
    expect(named('moving').evaluate().single.widget, isA<Icon>());
    expect(
      (named('moving').evaluate().single.widget as Icon).icon,
      Icons.house,
    );
    expect(line('anchored'), findsOneWidget);
    expect(
      find.descendant(
        of: sheet,
        matching: find.textContaining('its anchor\'s\n'),
      ),
      findsOneWidget,
    );
    expect(line('57%'), findsOneWidget);
    expect(line('hears 4'), findsOneWidget);
    expect(line('V9'), findsOneWidget);
    // An anchored sleepy node's GPS rests: none since it started.
    expect(line('no reading'), findsOneWidget);
    expect(line('40 s ago'), findsOneWidget);
    expect(named('heard both ways'), findsNothing);
    await closeSheet(t);
    await t.pumpAndSettle();

    // One whose answer says carried, though its heartbeats did not.
    final carried = list.singleWhere(
      (n) => fake.statuses[hex(n.id)]?.carried ?? false,
    );
    await t.tap(icon(nodeLabel(carried.id)));
    await t.pumpAndSettle();
    expect(line('carried'), findsOneWidget);
    // Under the floor at which a fix is dropped, and a while ago.
    expect(line('18 dB-Hz · too weak for a fix, 24 min ago'), findsOneWidget);
    expect(
      (named('moving').evaluate().single.widget as Icon).icon,
      Icons.directions_walk,
    );
    await closeSheet(t);
    await t.pumpAndSettle();

    // The one that never answers keeps the app's flags: banned, it is
    // skipped for now, as a demoted one is.
    final silent = list.singleWhere(
      (n) => !fake.statuses.containsKey(hex(n.id)),
    );
    await t.tap(icon(nodeLabel(silent.id)));
    await t.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byType(BottomSheet),
        matching: find.text('tried again later'),
      ),
      findsOneWidget,
    );
    // Still being asked, as its sheet says.
    expect(line(asking), findsOneWidget);
    // A relay: no Anchor row, and no contact's name.
    expect(named('role, relay'), findsOneWidget);
    expect(line("relay: passes on others' texts"), findsOneWidget);
    expect(named('anchor'), findsNothing);
    expect(line('Olena'), findsNothing);
    // Its rows from its heartbeats; none its answer would give.
    expect(
      find.descendant(
        of: find.byType(BottomSheet),
        matching: icon('neighbours'),
      ),
      findsNothing,
    );
    await closeSheet(t);
    await t.pumpAndSettle();

    // The silent one asked twice more, its sheet's opening adding none,
    // then, refreshed once the answers are 10 s old, each is asked again,
    // the old answers shown until the new replace them.
    await t.pump(Asks.fresh);
    expect(fake.asked.length, list.length + 2);
    fake.statuses.updateAll((_, s) => const NeighbourStatus());
    await t.tap(find.byTooltip('Look for nearby nodes'));
    await t.pump();
    expect(find.text('FIXED RELAY'), findsNWidgets(2));
    // Asked once the refresh's burst has run.
    await t.pump(LookingAround.burstRuns);
    await t.pump(FakeNode.answerAfter);
    expect(fake.asked.length, 2 * list.length + 2);
    expect(find.text('RELAY NO PLACE'), findsNWidgets(4));
    await shut(t, app);
    debugPrint = print;
  });

  /// A relay `n` that was not in the fake's table, `north` metres from it.
  Neighbour newRelay(int n, double north) => Neighbour(
    [0xfa, 0x4e, 0, 0, 2, n],
    Position.fromDegrees(
      FakeNode.gps.latDeg + north / 111195,
      FakeNode.gps.lonDeg,
    ),
    rssiDdbm: -900,
    ageS: 0,
  );

  Finder marker(Neighbour n) => find.byWidgetPredicate(
    (w) => w is Icon && w.semanticLabel == nodeLabel(n.id),
  );

  for (final sleepy in [false, true]) {
    testWidgets('a refresh on a ${sleepy ? 'sleepy node' : 'relay'}: a '
        'burst, the table read as the relays answer and once it has run, '
        'then the asks; no second burst within 5 s', (t) async {
      final print = debugPrint;
      debugPrint = (_, {wrapWidth}) {};
      final app = await openMap(
        t,
        make: (now, me) =>
            FakeNode(now: now, sodium: sodium, app: me)..sleepy = sleepy,
      );
      final fake = app.fakeNode!;
      final near = newRelay(1, 200);
      final far = newRelay(2, -400);
      for (final n in [near, far]) {
        fake.statuses[hex(n.id)] = NeighbourStatus(
          addressed: true,
          address: n.position,
        );
      }
      fake.answersToPing.addAll([
        (const Duration(seconds: 1), near),
        (const Duration(milliseconds: 2500), far),
      ]);
      await t.pump(FakeNode.answerAfter);
      final before = fake.asked.length;
      // Asked since, but the one that never answers, whose series goes on.
      List<String> askedSince() => [
        for (final id in fake.asked.sublist(before))
          if (fake.statuses.containsKey(id)) id,
      ];

      await t.tap(find.byTooltip('Look for nearby nodes'));
      await t.pump();
      expect(fake.pings, 1);
      // The control says the refresh is under way, and takes no tap.
      expect(find.byTooltip('Look for nearby nodes'), findsNothing);
      expect(find.byTooltip('Looking for nearby nodes\u2026'), findsOneWidget);
      await t.tap(find.byTooltip('Looking for nearby nodes\u2026'));
      await t.pump();
      expect(fake.pings, 1);
      // Nor does the app ask for another within 5 s of its own accord.
      expect(await app.session.around.ping(), isFalse);
      expect(fake.pings, 1);

      // Each answer moves the node's counts, and the map reads the table.
      await t.pump(const Duration(seconds: 1));
      await t.pump();
      expect(marker(near), findsOneWidget);
      expect(marker(far), findsNothing);
      await t.pump(const Duration(milliseconds: 1500));
      await t.pump();
      expect(marker(far), findsOneWidget);
      // None asked while the burst runs, as the node begins no ask then.
      expect(askedSince(), isEmpty);

      // Once it has run, the new ones are asked; those that answered
      // within 10 s are not.
      await t.pump(
        LookingAround.burstRuns - const Duration(milliseconds: 2500),
      );
      await t.pump();
      expect(askedSince(), [hex(near.id), hex(far.id)]);

      // A refresh again once 5 s have passed is a second burst.
      await t.pump(LookingAround.pingEvery - LookingAround.burstRuns);
      await t.pump();
      expect(find.byTooltip('Looking for nearby nodes\u2026'), findsNothing);
      await t.tap(find.byTooltip('Look for nearby nodes'));
      await t.pump();
      expect(fake.pings, 2);
      await t.pump(LookingAround.pingEvery);
      await shut(t, app);
      debugPrint = print;
    });
  }

  testWidgets('a refresh on a node with no place: no burst asked for, no '
      'spinner, it says why, the table read and the neighbours asked at '
      'once', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(
      t,
      make: (now, me) =>
          FakeNode(now: now, sodium: sodium, app: me)..fixed = false,
    );
    final fake = app.fakeNode!;
    await t.pump(FakeNode.answerAfter);
    await t.pump(Asks.fresh);
    final before = fake.asked.length;
    final reads = fake.tableReads;
    await t.tap(find.byTooltip('Look for nearby nodes'));
    await t.pump();
    expect(fake.pingWrites, 0);
    expect(find.byTooltip('Looking for nearby nodes\u2026'), findsNothing);
    expect(fake.tableReads, reads + 1);
    expect(
      find.text(
        'The node has no place yet, so it asks only the nodes it already '
        'hears.',
      ),
      findsOneWidget,
    );
    // The neighbours shown asked again, their answers now old.
    expect(fake.asked.length, greaterThan(before));
    expect(find.textContaining('failed'), findsNothing);
    await t.pump(Asks.wait * Asks.rounds);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a refresh on a sleepy node with an anchor and no place yet: '
      'it looks around, as it has a position to send', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(
      t,
      make: (now, me) => FakeNode(now: now, sodium: sodium, app: me)
        ..sleepy = true
        ..fixed = false
        ..anchorKnown = false,
    );
    final fake = app.fakeNode!;
    await t.pump(FakeNode.firstRotation);
    fake.changed();
    await t.pump();
    expect(app.session.status!.address, isNull);
    await t.tap(find.byTooltip('Look for nearby nodes'));
    await t.pump();
    expect(fake.pings, 1);
    expect(find.textContaining('no place yet, so it asks only'), findsNothing);
    await t.pump(LookingAround.burstRuns);
    await t.pump(Asks.wait * Asks.rounds);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a node that knows no position lists its neighbours, draws '
      'none at 0, 0, and shows where one is once it answers', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(
      t,
      make: (now, me) =>
          FakeNode(now: now, sodium: sodium, app: me)..fixed = false,
    );
    final fake = app.fakeNode!;
    await t.pump(FakeNode.answerAfter);
    await t.pumpAndSettle();
    final list = fake.neighbours.values.toList();
    expect(
      app.session.around.neighbours!.list.every(
        (n) => n.position.lat == 0 && n.position.lon == 0,
      ),
      isTrue,
    );
    expect(find.byType(FlutterMap), findsNothing);
    expect(
      find.text(
        'This node doesn\'t know where it is yet, so its neighbours are '
        'listed here, not drawn.',
      ),
      findsOneWidget,
    );
    for (final n in list) {
      expect(find.textContaining(nodeLabel(n.id)), findsOneWidget);
    }
    final sheet = find.byType(BottomSheet);
    Finder line(String text) =>
        find.descendant(of: sheet, matching: find.text(text));
    // One that answered with its address: where it is, from its answer.
    final told = list.first;
    await t.tap(find.textContaining(nodeLabel(told.id)));
    await t.pumpAndSettle();
    String where(Position p) =>
        '${p.latDeg.toStringAsFixed(5)}, ${p.lonDeg.toStringAsFixed(5)}';
    expect(line('from GPS\n${where(told.position)}'), findsOneWidget);
    await closeSheet(t);
    // One that never answers: not known yet.
    final silent = list.last;
    expect(fake.statuses[hex(silent.id)], isNull);
    await t.tap(find.textContaining(nodeLabel(silent.id)));
    await t.pumpAndSettle();
    expect(line('not known yet'), findsOneWidget);
    await closeSheet(t);
    await t.pump(Asks.wait * Asks.rounds);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('an answer to the node\'s own ask, for a neighbour the app did '
      'not ask, fills that neighbour\'s sheet and asks nothing', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(t);
    final fake = app.fakeNode!;
    await t.pump(FakeNode.answerAfter);
    await t.pump(Asks.wait * Asks.rounds);
    await t.pumpAndSettle();
    // The one that never answers the app.
    final anchor = fake.neighbours.values.last;
    final key = hex(anchor.id);
    expect(app.session.around.answers[key], isNull);
    fake.answerOwnAsk(
      anchor.id,
      NeighbourStatus(
        addressed: true,
        address: anchor.position,
        usb: true,
        heard: 7,
        strong: 5,
      ),
    );
    await t.pump();
    expect(app.session.around.answers[key]!.heard, 7);
    fake.asked.clear();
    await t.tap(
      find.byWidgetPredicate(
        (w) => w is Icon && w.semanticLabel == nodeLabel(anchor.id),
      ),
    );
    await t.pumpAndSettle();
    // Answered just now: not asked again.
    expect(fake.asked, isEmpty);
    expect(
      find.descendant(
        of: find.byType(BottomSheet),
        matching: find.text('hears 7'),
      ),
      findsOneWidget,
    );
    await closeSheet(t);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a refresh whose write fails: no spinner, the table read and '
      'the neighbours asked at once', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(t);
    final fake = app.fakeNode!
      ..pingFails = const AttException(AttError.invalidLength);
    await t.pump(FakeNode.answerAfter);
    await t.pump(Asks.fresh);
    final before = fake.asked.length;
    final reads = fake.tableReads;
    await t.tap(find.byTooltip('Look for nearby nodes'));
    await t.pump();
    expect(app.session.around.pinging, isFalse);
    expect(find.byTooltip('Looking for nearby nodes\u2026'), findsNothing);
    expect(fake.tableReads, reads + 1);
    expect(fake.asked.length, greaterThan(before));
    // Another tap may try again at once.
    fake.pingFails = null;
    await t.tap(find.byTooltip('Look for nearby nodes'));
    await t.pump();
    expect(fake.pings, 1);
    await t.pump(LookingAround.pingEvery);
    await shut(t, app);
    debugPrint = print;
  });

  // What the node answers the empty Ask, where it is: a sleepy node on
  // battery out of airtime, a relay on USB that flushes to turn sleepy,
  // and a write its loop did not take in time.
  for (final (code, sleepy, line) in [
    (
      AttError.noAirtime,
      true,
      'The node must wait before sending. Try again soon.',
    ),
    (AttError.notReady, false, "The node can't look now. Try again later."),
    (
      AttError.unlikelyError,
      false,
      "The node can't look now. Try again later.",
    ),
  ]) {
    testWidgets('a refresh answered 0x${code.toRadixString(16)}: no '
        'spinner, the line the node\'s answer says, the table read', (t) async {
      final print = debugPrint;
      debugPrint = (_, {wrapWidth}) {};
      final app = await openMap(
        t,
        make: (now, me) => FakeNode(now: now, sodium: sodium, app: me)
          ..sleepy = sleepy
          ..externalPower = !sleepy,
      );
      final fake = app.fakeNode!..pingFails = AttException(code);
      await t.pump(FakeNode.answerAfter);
      final reads = fake.tableReads;
      await t.tap(find.byTooltip('Look for nearby nodes'));
      await t.pump();
      expect(app.session.around.pinging, isFalse);
      expect(find.byTooltip('Looking for nearby nodes\u2026'), findsNothing);
      expect(find.text(line), findsOneWidget);
      expect(fake.tableReads, reads + 1);
      await t.pump(const Duration(seconds: 5));
      await t.pump(Asks.wait * Asks.rounds);
      await shut(t, app);
      debugPrint = print;
    });
  }

  testWidgets('a disconnect during a burst ends it; a map shut during one '
      'leaves nothing running', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(t);
    await t.pump(FakeNode.answerAfter);
    await t.tap(find.byTooltip('Look for nearby nodes'));
    await t.pump();
    expect(app.session.around.pinging, isTrue);
    await app.session.disconnect();
    await t.pump();
    expect(app.session.around.pinging, isFalse);
    expect(find.byTooltip('Looking for nearby nodes\u2026'), findsNothing);
    // The burst's end finds no link, and reads nothing.
    await t.pump(LookingAround.burstRuns);
    expect(find.textContaining('failed'), findsNothing);

    app.connectFake();
    await t.pump();
    await t.pump();
    await t.tap(find.byTooltip('Look for nearby nodes'));
    await t.pump();
    expect(app.session.around.pinging, isTrue);
    await t.pumpWidget(const SizedBox());
    await t.pump(LookingAround.pingEvery);
    expect(app.session.around.pinging, isFalse);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('the map reads the table again at every status', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(t);
    final fake = app.fakeNode!;
    await t.pump(FakeNode.answerAfter);
    final reads = fake.tableReads;
    fake.changed();
    await t.pump();
    expect(fake.tableReads, greaterThan(reads));
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a neighbour\'s age runs on from the read: true whenever its '
      'sheet is opened', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    // A tall screen, so that no marker is under the legend.
    t.view.physicalSize = const Size(1200, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    final app = await openMap(t);
    // Past the fake's first rotation, and every ask's series over, the
    // node notifies nothing more and the table is not read again.
    await t.pump(FakeNode.firstRotation);
    await t.pump(Asks.wait * Asks.rounds);
    final table = app.session.around.neighbours!;
    final n = table.list.first;
    final reads = app.fakeNode!.tableReads;
    await t.pump(const Duration(seconds: 30));
    expect(app.fakeNode!.tableReads, reads);
    final since = t.binding.clock.now().difference(table.at).inSeconds;
    expect(since, greaterThanOrEqualTo(30));
    await t.tap(marker(n));
    await t.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byType(BottomSheet),
        matching: find.text(secondsAgo(n.ageS + since)),
      ),
      findsOneWidget,
    );
    await closeSheet(t);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a neighbour\'s sheet asks it alone while it has no answer, '
      'and says how its asks stand', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    t.view.physicalSize = const Size(1200, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    final app = await openMap(t);
    final fake = app.fakeNode!;
    final list = fake.neighbours.values.toList();
    final silent = list.singleWhere(
      (n) => !fake.statuses.containsKey(hex(n.id)),
    );
    final key = hex(silent.id);
    int asksOf(String k) => fake.asked.where((a) => a == k).length;
    Finder icon(String label) =>
        find.byWidgetPredicate((w) => w is Icon && w.semanticLabel == label);
    final sheet = find.byType(BottomSheet);
    Finder line(String text) =>
        find.descendant(of: sheet, matching: find.text(text));
    Finder named(String label) =>
        find.descendant(of: sheet, matching: icon(label));

    // Opened during the opening round, which serves: nothing more sent.
    await t.pump(FakeNode.answerAfter);
    await t.tap(icon(nodeLabel(silent.id)));
    await t.pumpAndSettle();
    expect(fake.asked.length, list.length);
    expect(line(asking), findsOneWidget);
    expect(find.text('Ask again'), findsNothing);

    // Its three asks run out, and the open sheet says so.
    await t.pump(Asks.wait * 3);
    expect(asksOf(key), 3);
    expect(fake.asked.length, list.length + 2);
    expect(line(asking), findsNothing);
    expect(line('It did not answer.'), findsOneWidget);
    expect(find.text('Ask again'), findsOneWidget);
    await closeSheet(t);

    // Opened again, it alone is asked; it answers the second ask, and
    // its rows appear in the open sheet.
    fake.statuses[key] = const NeighbourStatus(
      addressed: true,
      heard: 5,
      strong: 3,
      version: 9,
    );
    fake.silentFor[key] = 1;
    fake.asked.clear();
    await t.tap(icon(nodeLabel(silent.id)));
    await t.pumpAndSettle();
    expect(fake.asked, [key]);
    expect(line(asking), findsOneWidget);
    expect(named('neighbours known'), findsNothing);
    await t.pump(Asks.wait + FakeNode.answerAfter);
    expect(fake.asked, [key, key]);
    expect(line(asking), findsNothing);
    expect(line('hears 5'), findsOneWidget);
    expect(named('firmware version'), findsOneWidget);
    expect(named('power'), findsNothing);
    expect(named('battery'), findsOneWidget);
    await closeSheet(t);

    // One that answered 5 s ago is not asked by its sheet, nor is this
    // node.
    fake.asked.clear();
    await t.pump(const Duration(seconds: 4));
    await t.tap(icon(nodeLabel(silent.id)));
    await t.pumpAndSettle();
    await closeSheet(t);
    await t.tap(icon('this node'));
    await t.pumpAndSettle();
    await closeSheet(t);
    expect(fake.asked, isEmpty);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('taps in quick succession add no asks to a series', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    t.view.physicalSize = const Size(1200, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    final app = await openMap(t);
    final fake = app.fakeNode!;
    final silent = fake.neighbours.values.singleWhere(
      (n) => !fake.statuses.containsKey(hex(n.id)),
    );
    final key = hex(silent.id);
    final marker = find.byWidgetPredicate(
      (w) => w is Icon && w.semanticLabel == nodeLabel(silent.id),
    );
    await t.tap(marker);
    await t.pumpAndSettle();
    await t.pump(Asks.wait * 3);
    fake.asked.clear();
    // Ask again, tapped thrice, then the sheet shut and opened twice.
    final again = t.getCenter(find.text('Ask again'));
    for (var i = 0; i < 3; i++) {
      await t.tapAt(again);
      await t.pump(const Duration(milliseconds: 100));
    }
    await closeSheet(t);
    for (var i = 0; i < 2; i++) {
      await t.tap(marker);
      await t.pumpAndSettle();
      await closeSheet(t);
    }
    await t.tap(marker);
    await t.pumpAndSettle();
    await t.pump(Asks.wait * 5);
    expect(fake.asked, [key, key, key]);
    expect(find.text('It did not answer.'), findsOneWidget);
    await closeSheet(t);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a sleepy node that does not answer: its sheet says why', (
    t,
  ) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    t.view.physicalSize = const Size(1200, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    late Neighbour sleepy;
    final app = await openMap(
      t,
      make: (now, me) {
        final f = FakeNode(now: now, sodium: sodium, app: me);
        sleepy = f.neighbours.values.singleWhere((n) => n.sleepy);
        f.silentFor[hex(sleepy.id)] = Asks.rounds;
        return f;
      },
    );
    // Opened while the map asks it, then its asks run out.
    await t.pump(FakeNode.answerAfter);
    await t.tap(
      find.byWidgetPredicate(
        (w) => w is Icon && w.semanticLabel == nodeLabel(sleepy.id),
      ),
    );
    await t.pumpAndSettle();
    await t.pump(Asks.wait * 3);
    expect(
      app.fakeNode!.asked.where((k) => k == hex(sleepy.id)).length,
      Asks.rounds,
    );
    expect(
      find.text('It did not answer: it sleeps between its windows.'),
      findsOneWidget,
    );
    expect(find.text('Ask again'), findsOneWidget);
    await closeSheet(t);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a neighbour the node no longer keeps: its open sheet says so, '
      'its asks stop, and it reads as before once it is back', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    t.view.physicalSize = const Size(1200, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    final app = await openMap(t);
    final fake = app.fakeNode!;
    final MapEntry(key: slot, value: silent) = fake.neighbours.entries
        .singleWhere((e) => !fake.statuses.containsKey(hex(e.value.id)));
    final key = hex(silent.id);
    const gone = 'No longer among this node\'s neighbours.';
    await t.pump(FakeNode.answerAfter);
    await t.tap(marker(silent));
    await t.pumpAndSettle();
    final sheet = find.byType(BottomSheet);
    Finder line(String text) =>
        find.descendant(of: sheet, matching: find.text(text));
    expect(line(asking), findsOneWidget);
    // It expires, or gives its place to another, and the table is read
    // again at the node's next status.
    fake.neighbours.remove(slot);
    fake.changed();
    await t.pump();
    await t.pump();
    expect(line(gone), findsOneWidget);
    expect(line(asking), findsNothing);
    // Its series ends: no ask goes out for it, and the sheet still says why.
    final asked = fake.asked.where((a) => a == key).length;
    await t.pump(Asks.wait * Asks.rounds);
    expect(fake.asked.where((a) => a == key).length, asked);
    expect(line(gone), findsOneWidget);
    expect(line('It did not answer.'), findsNothing);
    expect(find.text('Ask again'), findsNothing);
    // It is kept again: the line clears and the sheet reads as for any
    // neighbour not yet asked.
    fake.neighbours[slot] = silent;
    fake.changed();
    await t.pump();
    await t.pump();
    expect(line(gone), findsNothing);
    expect(line(asking), findsNothing);
    expect(line('It did not answer.'), findsNothing);
    expect(app.session.around.askState(silent.id), AskState.never);
    await closeSheet(t);
    await shut(t, app);
    debugPrint = print;
  });

  test('every fact has its help, two to four sentences', () {
    for (final k in FactKind.values) {
      final sentences = RegExp(r'[.!?](\s|$)').allMatches(factHelp(k)).length;
      expect(sentences, inInclusiveRange(2, 4), reason: k.name);
    }
  });

  test('the GPS floor is the firmware\'s, and its help says it', () {
    final gnss = File('../bark-driver/src/gnss.rs').readAsStringSync();
    final floor = RegExp(r'pub const CN0_FLOOR: u8 = (\d+);')
        .firstMatch(gnss)
        ?.group(1);
    expect(floor, '$gpsFixFloorDbHz');
    expect(factHelp(FactKind.gpsSignal), contains('Under $gpsFixFloorDbHz '));
  });

  testWidgets('every row of a sheet opens its help', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    // A tall screen, so that no marker is under the legend.
    t.view.physicalSize = const Size(1200, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    final app = await openMap(t);
    final fake = app.fakeNode!;
    await t.pump(FakeNode.answerAfter);
    final seen = <FactKind>{};
    Future<void> each(Finder marker) async {
      await t.tap(marker);
      await t.pumpAndSettle();
      final sheet = find.byType(BottomSheet);
      final rows = find.descendant(of: sheet, matching: find.byType(InkWell));
      for (var i = 0; i < rows.evaluate().length; i++) {
        final row = rows.at(i);
        final label = FactKind.values
            .where(
              (k) => find
                  .descendant(of: row, matching: find.text(factLabel(k)))
                  .evaluate()
                  .isNotEmpty,
            )
            .singleOrNull;
        // Not a fact's row: the Ask again button.
        if (label == null) continue;
        await t.ensureVisible(row);
        await t.tap(row);
        await t.pumpAndSettle();
        expect(find.byType(BottomSheet), findsNWidgets(2));
        expect(find.text(factHelp(label)), findsOneWidget);
        seen.add(label);
        Navigator.pop(t.element(find.byType(BottomSheet).last));
        await t.pumpAndSettle();
      }
      await closeSheet(t);
    }

    Finder icon(String label) =>
        find.byWidgetPredicate((w) => w is Icon && w.semanticLabel == label);
    for (final n in fake.neighbours.values) {
      await each(icon(nodeLabel(n.id)));
    }
    await each(icon('this node'));
    // All but the anchor's own note, as the fake's node is a relay.
    expect(seen, containsAll(FactKind.values.toSet()..remove(FactKind.anchor)));
    expect(seen, contains(FactKind.anchor));
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('the no-street-map line goes once a tile loads', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final tiles = _SwitchedTiles();
    final app = await openMap(t, tiles: () => tiles);
    // A tile decodes on the real clock: pumped until the line shows as
    // wanted, however long a loaded machine takes, within a bound.
    final line = find.textContaining('No street map');
    Future<void> settle(bool shown) async {
      for (var i = 0; i < 200; i++) {
        await t.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
        await t.pump(const Duration(milliseconds: 300));
        if (line.evaluate().isNotEmpty == shown) return;
      }
    }

    await settle(true);
    expect(line, findsOneWidget);
    tiles.ok = true;
    await t.drag(find.byType(FlutterMap), const Offset(-400, -300));
    await settle(false);
    expect(line, findsNothing);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('this node\'s sheet follows its status, and closes as the '
      'link ends', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(t);
    final fake = app.fakeNode!;
    await openThisNode(t);
    expect(find.byType(BottomSheet), findsOneWidget);
    final usb = find.textContaining('USB');
    final onUsb = usb.evaluate().isNotEmpty;
    fake.externalPower = !onUsb;
    fake.changed();
    await t.pump(FakeNode.answerAfter);
    expect(usb.evaluate().isNotEmpty, !onUsb);
    await app.session.disconnect();
    await t.pump(const Duration(seconds: 1));
    await t.pumpAndSettle();
    expect(t.takeException(), isNull);
    expect(find.byType(BottomSheet), findsNothing);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a sleepy node\'s own sheet names its anchor', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(t);
    final fake = app.fakeNode!;
    final a = fake.neighbours[0]!;
    fake.neighbours[0] = Neighbour(
      a.id,
      a.position,
      rssiDdbm: a.rssiDdbm,
      ageS: a.ageS,
      anchor: true,
    );
    fake.sleepy = true;
    fake.changed();
    await t.pump(FakeNode.answerAfter);
    // With no place of its own, it is drawn at its address, where others
    // reach it.
    await openThisNode(t);
    await t.pumpAndSettle();
    expect(find.text('anchored to ${nodeLabel(a.id)}'), findsOneWidget);
    expect(find.textContaining('its anchor\'s\n'), findsOneWidget);
    expect(
      find.text('sleepy: wakes in windows, speaks through its anchor'),
      findsOneWidget,
    );
    await closeSheet(t);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a neighbour\'s distance runs from this node\'s own place: none '
      'from a sleepy node with no fix of its own', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    t.view.physicalSize = const Size(1200, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    final app = await openMap(t);
    final fake = app.fakeNode!;
    final other = fake.neighbours[3]!;
    final distance = find.descendant(
      of: find.byType(BottomSheet),
      matching: find.text('Distance'),
    );
    Future<void> open() async {
      await t.tap(
        find.byWidgetPredicate(
          (w) => w is Icon && w.semanticLabel == nodeLabel(other.id),
        ),
      );
      await t.pumpAndSettle();
    }

    await t.pump(FakeNode.answerAfter);
    await open();
    expect(distance, findsOneWidget);
    await closeSheet(t);
    fake.sleepy = true;
    fake.changed();
    await t.pump(FakeNode.answerAfter);
    await t.pumpAndSettle();
    expect(app.session.status!.address, isNotNull);
    await open();
    expect(distance, findsNothing);
    await closeSheet(t);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('a neighbour with no place is drawn with this node, without a '
      'line, and the map stays where the placed nodes are', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final app = await openMap(t);
    final fake = app.fakeNode!;
    final a = fake.neighbours[0]!;
    final lines = t
        .widgetList<PolylineLayer>(find.byType(PolylineLayer))
        .first
        .polylines
        .length;
    fake.neighbours[0] = Neighbour(
      a.id,
      Position(0, 0),
      rssiDdbm: a.rssiDdbm,
      ageS: a.ageS,
    );
    fake.changed();
    await t.pump(FakeNode.answerAfter);
    await t.pumpAndSettle();
    expect(
      find.text(
        '1 neighbour is drawn at this node until it knows where it is itself',
      ),
      findsOneWidget,
    );
    final drawn = t
        .widgetList<PolylineLayer>(find.byType(PolylineLayer))
        .first
        .polylines;
    expect(drawn, hasLength(lines - 1));
    // No line and no marker out where a zero position would be.
    for (final l in drawn) {
      for (final p in l.points) {
        expect(p.latitude.abs() + p.longitude.abs(), greaterThan(1));
      }
    }
    for (final m in t.widgetList<MarkerLayer>(find.byType(MarkerLayer))) {
      for (final k in m.markers) {
        expect(
          k.point.latitude.abs() + k.point.longitude.abs(),
          greaterThan(1),
        );
      }
    }
    await shut(t, app);
    debugPrint = print;
  });

  test('places: markers whose tap targets overlap share one', () {
    const s = 48.0;
    for (final (at, want) in [
      // Identical: a sleepy node on its anchor.
      (
        const [Offset(100, 100), Offset(100, 100)],
        [
          [0, 1],
        ],
      ),
      // Overlapping, apart along one axis only, and apart.
      (
        const [Offset(100, 100), Offset(140, 130)],
        [
          [0, 1],
        ],
      ),
      (
        const [Offset(100, 100), Offset(148, 100)],
        [
          [0],
          [1],
        ],
      ),
      (
        const [Offset(100, 100), Offset(100, 300)],
        [
          [0],
          [1],
        ],
      ),
      // Three in a chain: the ends apart, each near the middle one.
      (
        const [Offset(100, 100), Offset(180, 100), Offset(140, 100)],
        [
          [0, 1, 2],
        ],
      ),
      // Two places, each in the order given.
      (
        const [Offset(0, 0), Offset(300, 0), Offset(10, 10), Offset(310, 0)],
        [
          [0, 2],
          [1, 3],
        ],
      ),
      (const <Offset>[], <List<int>>[]),
    ]) {
      expect(places(at, s), want, reason: '$at');
    }
  });

  testWidgets('a sleepy node on its anchor: one marker with a count, a list '
      'of both, and each one\'s sheet from it', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    final semantics = t.ensureSemantics();
    // A tall screen, so that no marker is under the legend.
    t.view.physicalSize = const Size(1200, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    final app = await openMap(t);
    final fake = app.fakeNode!;
    final anchor = fake.neighbours[0]!;
    final s = fake.neighbours[12]!;
    // Its address, its anchor's position, is what its heartbeats carry.
    fake.neighbours[12] = Neighbour(
      s.id,
      anchor.position,
      rssiDdbm: s.rssiDdbm,
      ageS: s.ageS,
      sleepy: true,
    );
    await t.runAsync(
      () => app.contacts.put(
        Contact(
          PersonCard(
            List.filled(32, 7),
            Address(anchor.position, s.id),
            0,
            'Olena',
          ),
          '',
        ),
      ),
    );
    fake.changed();
    await t.pump(FakeNode.answerAfter);
    Finder icon(String label) =>
        find.byWidgetPredicate((w) => w is Icon && w.semanticLabel == label);
    // One marker, the relay's, with a count; the sleepy one's is not drawn.
    expect(icon(nodeLabel(s.id)), findsNothing);
    final badge = find.descendant(
      of: find.byType(MarkerLayer),
      matching: find.byType(Badge),
    );
    expect(badge, findsOneWidget);
    expect(
      find.descendant(of: badge, matching: icon(nodeLabel(anchor.id))),
      findsOneWidget,
    );
    expect(
      find.descendant(of: badge, matching: find.text('2')),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel(
        '2 nodes here: ${nodeLabel(anchor.id)}, ${nodeLabel(s.id)}',
      ),
      findsOneWidget,
    );

    // A tap lists both, the relay first, each a labelled button named by
    // its ID and kind, the people at it under it.
    await t.tap(badge);
    await t.pumpAndSettle();
    expect(find.text('2 nodes here'), findsOneWidget);
    final relay = find.widgetWithText(
      ListTile,
      '${nodeLabel(anchor.id)} · relay',
    );
    final sleepy = find.widgetWithText(ListTile, '${nodeLabel(s.id)} · sleepy');
    expect(relay, findsOneWidget);
    expect(find.descendant(of: relay, matching: find.byType(Text)), findsOne);
    expect(
      find.descendant(of: sleepy, matching: find.text('Home: Olena')),
      findsOneWidget,
    );
    expect(t.getTopLeft(relay).dy, lessThan(t.getTopLeft(sleepy).dy));
    expect(
      t.getSemantics(sleepy),
      isSemantics(
        label: '${nodeLabel(s.id)} · sleepy\nHome: Olena',
        isButton: true,
        hasTapAction: true,
      ),
    );

    // Back closes the list.
    Navigator.pop(t.element(find.byType(BottomSheet)));
    await t.pumpAndSettle();
    expect(find.text('2 nodes here'), findsNothing);

    // A tap on the sleepy one's row: the list goes, its sheet comes.
    await t.tap(badge);
    await t.pumpAndSettle();
    await t.tap(sleepy);
    await t.pumpAndSettle();
    expect(find.text('2 nodes here'), findsNothing);
    expect(find.byType(BottomSheet), findsOneWidget);
    expect(find.text(nodeLabel(s.id)), findsOneWidget);
    expect(
      find.text('sleepy: wakes in windows, speaks through its anchor'),
      findsOneWidget,
    );
    await closeSheet(t);

    // A node alone at its place opens its sheet with no list: the
    // person's home, "You" under Home, and a contact last seen there,
    // with when.
    final alone = fake.neighbours[3]!;
    final at = Address(alone.position, alone.id);
    await t.runAsync(() async {
      await app.me.setHome(at);
      await app.contacts.put(
        Contact(
          PersonCard(List.filled(32, 8), null, 0, 'Bo'),
          '',
        ).heard(sentOf(app.now()) - 330, at, app.now()),
      );
    });
    await t.pump();
    await t.tap(icon(nodeLabel(alone.id)));
    await t.pumpAndSettle();
    expect(find.textContaining('nodes here'), findsNothing);
    expect(find.text(nodeLabel(alone.id)), findsOneWidget);
    expect(find.text('Home: You'), findsOneWidget);
    expect(find.text('Last seen: Bo 5 min ago'), findsOneWidget);
    // The sheet moves with the clock while it is open.
    await t.pump(const Duration(minutes: 1));
    expect(find.text('Last seen: Bo 6 min ago'), findsOneWidget);
    await closeSheet(t);
    semantics.dispose();
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets(
    'Show where I am: asked only on its tap, a dot there, and a '
    'sleepy node drawn at it, not where it last stood, its links from there',
    (t) async {
      final print = debugPrint;
      debugPrint = (_, {wrapWidth}) {};
      final here = Position.fromDegrees(50.4502, 30.5231);
      final place = FakePlace(here);
      final app = await openMap(
        t,
        place: place,
        make: (now, me) =>
            FakeNode(now: now, sodium: sodium, app: me)..sleepy = true,
      );
      await t.pumpAndSettle();
      final fake = app.fakeNode!;
      // A neighbour marked as this sleepy node's anchor.
      final a = fake.neighbours[0]!;
      fake.neighbours[0] = Neighbour(
        a.id,
        a.position,
        rssiDdbm: a.rssiDdbm,
        ageS: a.ageS,
        anchor: true,
      );
      fake.changed();
      await t.pumpAndSettle();
      final youDot = find.byWidgetPredicate(
        (w) => w is Semantics && w.properties.label == 'You',
      );
      expect(place.asked, 0);
      expect(youDot, findsNothing);
      expect(find.textContaining('Tap the pin above'), findsOneWidget);
      PolylineLayer lines() =>
          t.widgetList<PolylineLayer>(find.byType(PolylineLayer)).single;

      await t.tap(find.byTooltip('Show where I am'));
      await t.pumpAndSettle();
      expect(place.asked, 1);
      expect(youDot, findsOneWidget);
      expect(find.textContaining('drawn where your phone is'), findsOneWidget);
      // The legend, opened, says what the dot is.
      expect(find.textContaining('never sent or kept'), findsNothing);
      await t.tap(find.byKey(const ValueKey('legend')));
      await t.pumpAndSettle();
      expect(find.textContaining('never sent or kept'), findsOneWidget);
      await t.tap(find.byKey(const ValueKey('legend')));
      await t.pumpAndSettle();
      // Its links run from there.
      expect(lines().polylines, isNotEmpty);
      for (final line in lines().polylines) {
        expect(line.points.first, _latLng(here));
      }
      // Its details say where others reach it: its anchor's place.
      await openThisNode(t);
      await t.pumpAndSettle();
      expect(find.textContaining('its anchor\'s\n'), findsOneWidget);
      await closeSheet(t);
      // The phone moves on, and the node with it.
      final there = Position.fromDegrees(50.4512, 30.5243);
      place.at = there;
      await t.pump(const Duration(seconds: 15));
      await t.pumpAndSettle();
      expect(place.asked, 2);
      expect(lines().polylines.first.points.first, _latLng(there));
      // Awake as a relay, it stands at its own place.
      fake.sleepy = false;
      fake.changed();
      await t.pumpAndSettle();
      expect(lines().polylines.first.points.first, _latLng(FakeNode.gps));

      // Without the permission, nothing changes but a line saying so.
      final none = FakePlace(null);
      await shut(t, app);
      final app2 = await openMap(t, place: none);
      await t.pumpAndSettle();
      await t.tap(find.byTooltip('Show where I am'));
      await t.pump();
      expect(find.text('Location permission denied'), findsOneWidget);
      expect(find.text('Settings'), findsNothing);
      expect(youDot, findsNothing);
      await t.pumpAndSettle();
      await t.pump(const Duration(seconds: 5));
      await t.pumpAndSettle();
      // Refused for good: the way to the phone's settings, where only the
      // person can allow it.
      none.forever = true;
      await t.tap(find.byTooltip('Show where I am'));
      await t.pump();
      expect(
        find.text(
          "bark may not use the location. Allow it in the phone's settings.",
        ),
        findsOneWidget,
      );
      // Once it has slid in.
      await t.pump(const Duration(seconds: 1));
      await t.tap(find.text('Settings'));
      await t.pump();
      expect(none.settingsOpened, 1);
      await t.pumpAndSettle();
      await t.pump(const Duration(seconds: 5));
      await t.pumpAndSettle();
      await shut(t, app2);
      debugPrint = print;
    },
  );

  testWidgets('a phone allowed before: the map shows it and the sleepy node '
      'there as it opens, widened to them, with nothing asked', (t) async {
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    // A kilometre from the node's neighbours.
    final here = Position.fromDegrees(50.4602, 30.5331);
    final place = FakePlace(here)..before = true;
    final app = await openMap(
      t,
      place: place,
      make: (now, me) =>
          FakeNode(now: now, sodium: sodium, app: me)..sleepy = true,
    );
    await t.pumpAndSettle();
    expect(place.asked, 1);
    expect(find.textContaining('drawn where your phone is'), findsOneWidget);
    final map = t.widget<FlutterMap>(find.byType(FlutterMap)).mapController!;
    expect(map.camera.visibleBounds.contains(_latLng(here)), isTrue);
    await shut(t, app);
    debugPrint = print;
  });

  testWidgets('the map: markers, lines, legend, details, no tiles', (t) async {
    final app = AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, DateTime.now),
      session: Session(store: MemoryStore(), now: DateTime.now),
      contacts: Contacts(MemoryStore()),
      now: DateTime.now,
      place: const NoPhonePlace(),
    );
    await t.runAsync(app.load);
    await t.pumpWidget(BarkApp(app));
    await t.tap(find.byType(PopupMenuButton<Widget Function()>));
    await t.pumpAndSettle();
    expect(find.text('Nearby nodes'), findsOneWidget);
    expect(find.text('Debug'), findsNothing);
    await t.tapAt(Offset.zero);
    await t.pumpAndSettle();
    app.connectFake();
    await t.pump();
    await t.pump();
    expect(app.session.connected, isTrue);

    // Tiles from a server that answers nothing, as with no internet and
    // nothing kept on the phone; the map's line for each kept out of the
    // test's output.
    final print = debugPrint;
    debugPrint = (_, {wrapWidth}) {};
    await t.pumpWidget(
      MaterialApp(
        home: MapScreen(
          app,
          tiles: () => NetworkTileProvider(
            cachingProvider: const DisabledMapCachingProvider(),
          ),
        ),
      ),
    );
    await t.pump();
    await t.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 300)),
    );
    await t.pump();
    final fake = app.fakeNode!.neighbours.values.toList();
    expect(find.textContaining('${fake.length} neighbours'), findsOneWidget);
    expect(find.text('© OpenStreetMap contributors'), findsOneWidget);
    final lines = t.widget<PolylineLayer>(find.byType(PolylineLayer)).polylines;
    expect(lines.length, fake.length);
    expect(
      lines.map((l) => l.color).toSet(),
      Quality.values.map(qualityColor).toSet(),
    );
    Finder icon(String label) =>
        find.byWidgetPredicate((w) => w is Icon && w.semanticLabel == label);
    expect(icon('this node'), findsOneWidget);
    for (final n in fake) {
      expect(icon(nodeLabel(n.id)), findsOneWidget);
    }
    // A sleepy node is the moon its facts show, on its marker and in the
    // legend; a battery means power.
    final sleepy = fake.firstWhere((n) => n.sleepy && !n.carried);
    expect(t.widget<Icon>(icon(nodeLabel(sleepy.id))).icon, Icons.bedtime);
    expect(find.byIcon(Icons.battery_std), findsNothing);
    expect(find.textContaining('No street map'), findsOneWidget);

    // The legend: closed as the map opens, the count of neighbours read
    // on its line; a tap opens the link's colours in plain words, with
    // no figures, and closes it again.
    final legend = find.byKey(const ValueKey('legend'));
    expect(find.text('Legend'), findsOneWidget);
    expect(find.text('good link'), findsNothing);
    await t.tap(legend);
    await t.pumpAndSettle();
    for (final w in [
      'good link',
      'fair link',
      'weak link',
      'skipped for now',
      'a relay',
    ]) {
      expect(find.text(w), findsOneWidget);
    }
    expect(
      find.descendant(of: legend, matching: find.textContaining('dB')),
      findsNothing,
    );
    await t.tap(legend);
    await t.pumpAndSettle();
    expect(find.text('good link'), findsNothing);
    expect(find.textContaining('${fake.length} neighbours'), findsOneWidget);

    // The demoted one, weak: its details.
    final demoted = fake.singleWhere((n) => n.demoted);
    await t.tap(icon(nodeLabel(demoted.id)));
    await t.pumpAndSettle();
    expect(find.text('ID FA4E00000103'), findsOneWidget);
    expect(icon('link strength, weak'), findsOneWidget);
    // The row says the word; its help gives the numbers.
    expect(find.text('weak'), findsOneWidget);
    expect(find.textContaining('dBm'), findsNothing);
    await t.tap(find.text('Link'));
    await t.pumpAndSettle();
    expect(
      find.text('This link: \u2212115 dBm, +3 dB over the noise floor.'),
      findsOneWidget,
    );
    Navigator.pop(t.element(find.byType(BottomSheet).last));
    await t.pumpAndSettle();
    // Demoted and banned are one state to a person, with one help.
    expect(find.text('Skipped for now'), findsOneWidget);
    expect(find.text('tried again later'), findsOneWidget);
    await t.tap(find.text('Skipped for now'));
    await t.pumpAndSettle();
    expect(
      find.text(
        'It did not answer this node lately, or asked it to wait. Texts go '
        'another way where they can, and it is tried again later.',
      ),
      findsOneWidget,
    );
    Navigator.pop(t.element(find.byType(BottomSheet).last));
    await t.pumpAndSettle();
    expect(icon('distance'), findsOneWidget);
    await closeSheet(t);
    await t.pumpAndSettle();

    // This node's own: the KNOWN row from the table read, no relays line.
    await t.tap(icon('this node'));
    await t.pumpAndSettle();
    expect(find.text('Relays known: 3'), findsNothing);
    expect(icon('neighbours'), findsOneWidget);
    expect(icon('paired'), findsOneWidget);
    expect(icon('moving'), findsOneWidget);

    await t.pumpWidget(const SizedBox());
    debugPrint = print;
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });
}

/// Closes the open bottom sheet, which may cover the whole screen.
Future<void> closeSheet(WidgetTester t) async {
  Navigator.pop(t.element(find.byType(BottomSheet)));
  await t.pumpAndSettle();
}

LatLng _latLng(Position p) => LatLng(p.latDeg, p.lonDeg);

/// Opens this node's sheet by its marker's tap, which a banner over the
/// map's top may cover on the test's small screen.
Future<void> openThisNode(WidgetTester t) async {
  final icon = find.byWidgetPredicate(
    (w) => w is Icon && w.semanticLabel == 'this node',
  );
  final tap = find.ancestor(of: icon, matching: find.byType(GestureDetector));
  t.widget<GestureDetector>(tap.first).onTap!();
  await t.pumpAndSettle();
}

/// Tiles that fail until `ok`, then load: a phone back on the internet.
class _SwitchedTiles extends TileProvider {
  bool ok = false;

  /// A transparent PNG of one pixel.
  static final _png = base64Decode(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=',
  );

  @override
  ImageProvider getImage(TileCoordinates coordinates, TileLayer options) =>
      MemoryImage(ok ? _png : Uint8List(0));
}
