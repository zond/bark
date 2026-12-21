// The Bluetooth link's set-up against a platform that plays the node:
// a node that ends the link before the app has read it is no longer
// this phone's when the phone holds a bond for it, and a plain failure
// when it does not; a node Android can reach only once a scan has seen
// it; and the app's search for its paired node, which connects when it
// sees the node, at start, after a drop and after Bluetooth was off, an
// update going on from what the node holds, but not after the person
// disconnected, not to a node no longer theirs as a paired phone, and gives
// way to the person's tap on another node; and with no paired node, or
// while it is not heard, the strongest public node, joined as a guest,
// once Android's bond with any node the app does not count as its own
// is removed as it is heard, but not one whose bond Android keeps until
// the bond is forgotten, nor any other node while a paired node is away
// for its install or its reboot into the phone's image, nor a node that refused the phone over its link
// version, until a tap tries it or a link to it is made; and
// the paired phone's unpairing, after which Android forgets its bond too; and
// Pair, which removes a bond Android holds first and tries nothing where
// Android keeps it, Pair again on a lost node heard lately, a link the
// node ends said so, and a Pair during the search's connect that waits.

import 'dart:async';
import 'dart:typed_data';

import 'package:bark_app/app_layer.dart' show Form, formatByte, recipientTag;
import 'package:bark_app/app.dart';
import 'package:bark_app/links.dart' show Linking;
import 'package:bark_app/installs.dart' show updatedShown;
import 'package:bark_app/ble_link.dart';
import 'package:bark_app/contacts.dart';
import 'package:bark_app/decision.dart';
import 'package:bark_app/l10n.dart';

import 'alerts_test.dart' show FakeNotifier;
import 'fake_ble.dart';
import 'fake_node.dart';

import 'package:bark_app/link.dart';
import 'package:bark_app/me.dart';
import 'package:bark_app/node_admin.dart';
import 'package:bark_app/node_link.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/session.dart' hide Notice;
import 'package:bark_app/store.dart';
import 'package:bark_app/ui/bluetooth_lines.dart';
import 'package:bark_app/ui/connection_line.dart';
import 'package:bark_app/ui/node_section.dart' show pairedState;
import 'package:bark_app/updater.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';
import 'package:universal_ble/universal_ble.dart';

import 'update_test.dart' show imageFile;

/// Connects, then fails the MTU request with 133 and drops the link with
/// the reason `end`, by default authentication failure, as a bonded
/// Android phone saw it from a node that held another bond; with `end`
/// null the link stays up and the request times out, as at a node that
/// hangs.
class RefusingNode extends UniversalBlePlatform {
  /// Whether Android lists a bond with the node.
  final bool bonded;
  final int? end;
  RefusingNode({required this.bonded, this.end = 0x05});

  @override
  Future<void> connect(
    String deviceId, {
    Duration? connectionTimeout,
    bool autoConnect = false,
    ConnectionPlatformConfig? platformConfig,
  }) async => updateConnection(deviceId, true);

  @override
  Future<void> disconnect(String deviceId) async =>
      updateConnection(deviceId, false);

  @override
  Future<BleConnectionState> getConnectionState(String deviceId) async =>
      BleConnectionState.disconnected;

  @override
  Future<List<BleService>> discoverServices(
    String deviceId,
    bool withDescriptors, {
    DiscoverServicesPlatformConfig? platformConfig,
  }) async => [];

  @override
  Future<int> requestMtu(String deviceId, int expectedMtu) async {
    final end = this.end;
    if (end == null) {
      throw TimeoutException('requestMtu', const Duration(seconds: 10));
    }
    updateConnection(deviceId, false, 'status $end', null, end);
    throw UniversalBleException(
      code: UniversalBleErrorCode.failed,
      message: 'Failed to change MTU',
      details: '133',
    );
  }

  @override
  Future<bool> isPaired(String deviceId) async => bonded;

  @override
  Future<Uint8List> readValue(
    String deviceId,
    String service,
    String characteristic, {
    Duration? timeout,
  }) => throw UnimplementedError();

  @override
  dynamic noSuchMethod(Invocation invocation) =>
      throw UnimplementedError('${invocation.memberName}');
}

/// The node's table as discovered: the Generic Attribute service with
/// Service Changed, and no other.
final _withServiceChanged = [
  BleService('1801', [BleCharacteristic('2a05', [], [])]),
];

/// A node Android connects to only once a scan has seen it, as with a
/// random static address and no bond; `advertises` false for one out of
/// range.
class HiddenNode extends UniversalBlePlatform {
  final String id;
  final bool advertises;

  /// Each discovery's options, in order.
  final List<DiscoverServicesPlatformConfig?> discoveries = [];

  /// How long the person takes to type the code.
  final Duration typing;
  bool scanned = false;

  /// The values Notices gives, one a read.
  final List<Uint8List> notices = [];
  HiddenNode(this.id, {this.advertises = true, this.typing = Duration.zero});

  @override
  Future<Uint8List> readValue(
    String deviceId,
    String service,
    String characteristic, {
    Duration? timeout,
  }) async => notices.removeAt(0);

  @override
  Future<void> startScan({
    ScanFilter? scanFilter,
    PlatformConfig? platformConfig,
  }) async {
    if (!advertises) return;
    Timer(const Duration(milliseconds: 10), () {
      scanned = true;
      updateScanResult(BleDevice(deviceId: id, name: 'bark-7572482fc367'));
    });
  }

  @override
  Future<void> stopScan() async {}

  @override
  Future<void> connect(
    String deviceId, {
    Duration? connectionTimeout,
    bool autoConnect = false,
    ConnectionPlatformConfig? platformConfig,
  }) async {
    if (!scanned) throw ConnectionException('timed out after 30 seconds');
    updateConnection(deviceId, true);
  }

  @override
  Future<void> disconnect(String deviceId) async =>
      updateConnection(deviceId, false);

  @override
  Future<BleConnectionState> getConnectionState(String deviceId) async =>
      BleConnectionState.connected;

  @override
  Future<List<BleService>> discoverServices(
    String deviceId,
    bool withDescriptors, {
    DiscoverServicesPlatformConfig? platformConfig,
  }) async {
    discoveries.add(platformConfig);
    return _withServiceChanged;
  }

  @override
  Future<int> requestMtu(String deviceId, int expectedMtu) async => expectedMtu;

  @override
  Future<bool> isPaired(String deviceId) async => false;

  @override
  Future<bool> pair(String deviceId) => Future.delayed(typing, () => true);

  @override
  dynamic noSuchMethod(Invocation invocation) =>
      throw UnimplementedError('${invocation.memberName}');
}

void main() {
  const device = '00:11:22:33:44:55';

  test('a node is public unless it advertises the service, as a private '
      'one does', () {
    FoundNode of(List<String> services) => FoundNode.of(
      BleDevice(deviceId: 'd', name: 'bark-x', services: services),
    );
    expect(of([Uuids.publicNode]).public, isTrue);
    expect(of([]).public, isTrue);
    expect(of([Uuids.service]).public, isFalse);
    // A scan response says nothing either way.
    expect(of([Uuids.service]).heardAgain(of([])).public, isFalse);
    expect(of([]).heardAgain(of([Uuids.publicNode])).public, isTrue);
  });

  test('a bonded phone the node drops at once: no longer ours', () async {
    UniversalBle.setInstance(RefusingNode(bonded: true));
    await expectLater(
      BleLink.connect(device, name: 'bark-7572482fc367'),
      throwsA(
        isA<NotOurs>().having((e) => e.node, 'node', 'bark-7572482fc367'),
      ),
    );
  });

  test('the same drop on a phone without a bond: the link ended, said '
      'so', () async {
    UniversalBle.setInstance(RefusingNode(bonded: false));
    await expectLater(
      BleLink.connect(device, name: 'bark-7572482fc367'),
      throwsA(
        isA<LinkEnded>().having(
          (e) => '$e',
          'words',
          startsWith('The link to ID 7572482FC367 ended.'),
        ),
      ),
    );
  });

  test('a bond the phone lost but the app had: no longer ours', () async {
    UniversalBle.setInstance(RefusingNode(bonded: false));
    await expectLater(
      BleLink.connect(device, name: 'bark-7572482fc367', hadBond: true),
      throwsA(isA<NotOurs>()),
    );
  });

  test('a bonded phone whose key the node refuses as missing: no longer '
      'ours', () async {
    UniversalBle.setInstance(RefusingNode(bonded: true, end: 0x06));
    await expectLater(
      BleLink.connect(device, name: 'bark-7572482fc367', hadBond: true),
      throwsA(isA<NotOurs>()),
    );
  });

  test('a bonded phone\'s link lost, ended or timed out as it is set up '
      'says nothing of the bond: a plain failure', () async {
    // Supervision timeout, the node's end, the phone's own end, and
    // Android's catch-all.
    for (final end in [0x08, 0x13, 0x16, 0x85]) {
      UniversalBle.setInstance(RefusingNode(bonded: true, end: end));
      await expectLater(
        BleLink.connect(device, name: 'bark-7572482fc367', hadBond: true),
        throwsA(isA<LinkEnded>()),
        reason: 'end $end',
      );
    }
  });

  test('a bonded phone\'s link to a node that hangs: the request times out, '
      'and that is all', () {
    fakeAsync((async) {
      UniversalBle.setInstance(RefusingNode(bonded: true, end: null));
      Object? failed;
      BleLink.connect(
        device,
        name: 'bark-7572482fc367',
        hadBond: true,
      ).then<void>((_) {}, onError: (Object e) => failed = e);
      async.elapse(const Duration(seconds: 2));
      expect(failed, isA<TimeoutException>());
    });
  });

  test('without a scan the connect fails; once seen, it pairs', () async {
    final node = HiddenNode(device);
    UniversalBle.setInstance(node);
    await expectLater(
      BleLink.connect(device, name: 'bark-7572482fc367'),
      throwsA(isA<ConnectionException>()),
    );
    expect(await seen(device.toLowerCase()), isTrue);
    final (link, mtu) = await BleLink.connect(
      device,
      name: 'bark-7572482fc367',
    );
    expect(mtu, attMtu);
    await link.close();
  });

  test('the table is discovered once', () async {
    final node = HiddenNode(device)..scanned = true;
    UniversalBle.setInstance(node);
    final (link, _) = await BleLink.connect(device, name: 'bark-7572482fc367');
    expect(node.discoveries, hasLength(1));
    await link.close();
  });

  // "A read that a notice put first tears still decodes, but may join one
  // message's ID to another's kind: the app reads the value until two
  // reads agree, at most three times, and else reports the read failed."
  test('Notices torn by a notice between the parts of a read is read until '
      'two reads agree', () async {
    final node = HiddenNode(device)..scanned = true;
    UniversalBle.setInstance(node);
    final (link, _) = await BleLink.connect(device, name: 'bark-7572482fc367');
    const e0 = Notice(0x22222222, NoticeKind.arrived);
    const e1 = Notice(0x11111111, NoticeKind.notThere);
    const e2 = Notice(0x33333333, NoticeKind.arrived);
    final old = Notice.encode([e1, e0]), now = Notice.encode([e2, e1, e0]);
    // Torn at e0's kind: e0's ID with e1's kind.
    final torn = Uint8List.fromList([...old.take(9), ...now.skip(9)]);
    expect(Notice.decode(torn).map((n) => (n.msgId, n.kind)), [
      (e1.msgId, e1.kind),
      (e0.msgId, NoticeKind.notThere),
      (e0.msgId, e0.kind),
    ]);
    node.notices.addAll([torn, now, now]);
    expect(
      (await link.readNotices()).map((n) => (n.msgId, n.kind)),
      [e2, e1, e0].map((n) => (n.msgId, n.kind)),
    );
    expect(node.notices, isEmpty);
    node.notices.addAll([old, torn, now]);
    await expectLater(link.readNotices(), throwsA(isA<Malformed>()));
    await link.close();
  });

  test('a node not seen within the wait', () async {
    UniversalBle.setInstance(HiddenNode(device, advertises: false));
    expect(await seen(device, wait: const Duration(milliseconds: 50)), isFalse);
  });

  test('a pairing longer than the plugin\'s 10 s is waited for', () {
    fakeAsync((async) {
      final node = HiddenNode(device, typing: const Duration(seconds: 25))
        ..scanned = true;
      UniversalBle.setInstance(node);
      int? mtu;
      Object? failed;
      BleLink.connect(
        device,
        name: 'bark-7572482fc367',
      ).then<void>((r) => mtu = r.$2, onError: (Object e) => failed = e);
      async.elapse(const Duration(seconds: 26));
      expect(failed, isNull);
      expect(mtu, attMtu);
    });
  });

  group('the search for the paired node', () {
    late Sodium sodium;
    setUpAll(() async => sodium = await SodiumInit.init());
    const paired = 'aa:bb:cc:dd:ee:01', other = 'aa:bb:cc:dd:ee:02';
    final start = DateTime.utc(2026, 11, 6);

    /// An app paired with the fake node at `paired`, in reach or not,
    /// with `other` in reach, started as on the phone.
    void run(
      void Function(FakeAsync, AppModel, FakeNodes) body, {
      bool pairedInReach = true,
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
        final id = app.me.identity;
        final ble = FakeNodes(
          {
            paired: FakeNode(now: now, sodium: sodium, app: id),
            other: OtherNode(now: now, sodium: sodium, app: id)..public = false,
          },
          bonds: {paired},
        );
        if (!pairedInReach) ble.inReach.remove(paired);
        UniversalBle.setInstance(ble);
        app.session.admin.setPaired(nodeName(FakeNode.id));
        async.flushMicrotasks();
        app.links.startSearch();
        body(async, app, ble);
        app.dispose();
        ble.dispose();
        async.flushMicrotasks();
      });
    }

    test('started by Android with no window, the app says nothing of what '
        'it is kept running for until it has loaded and checked Bluetooth, '
        'and then holds the service for its paired node', () {
      run(pairedInReach: false, (async, app, ble) {
        final n = FakeNotifier();
        final allowed = Completer<bool>();
        final again = AppModel(
          sodium: sodium,
          me: Me(MemoryStore(), sodium, app.now),
          session: Session(store: app.session.file.store, now: app.now),
          contacts: Contacts(MemoryStore()),
          now: app.now,
          notifier: n,
          bluetoothAllowed: () => allowed.future,
        );
        again.start();
        async.elapse(const Duration(seconds: 10));
        expect(n.log, isEmpty);
        expect(n.boot, isEmpty);
        allowed.complete(true);
        async.flushMicrotasks();
        const looking =
            'Not connected. Looking for ID FA4E00000001; texts wait on the '
            'phone';
        // The fake tells of Bluetooth's state once, to the first app.
        expect(n.log, [
          'hold Not connected. Bluetooth is off: turn it on to reach ID '
              'FA4E00000001',
        ]);
        expect(n.boot, [looking]);
        again.dispose();
      });
    });

    test('at start it connects once the node is seen', () {
      run(pairedInReach: false, (async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        expect(app.links.lookingFor, 'bark-fa4e00000001');
        expect(
          lookingLine(app),
          'Not connected. Looking for ID FA4E00000001; texts wait on the phone',
        );
        async.elapse(const Duration(minutes: 1));
        expect(app.session.connected, isFalse);
        // A round every 15 s.
        expect(ble.scans, 5);
        ble.inReach.add(paired);
        async.elapse(lookRound);
        expect(app.session.connected, isTrue);
        expect(app.links.linkDevice, paired);
        expect(app.links.lookingFor, isNull);
        final scans = ble.scans;
        async.elapse(const Duration(minutes: 1));
        expect(ble.scans, scans);
      });
    });

    test('after a drop it connects again', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        expect(app.session.connected, isTrue);
        ble.drop(paired);
        async.elapse(const Duration(seconds: 1));
        expect(app.session.connected, isTrue);
        expect(ble.connects, [paired, paired]);
      });
    });

    test('Bluetooth off ends the link; on again, it connects', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        expect(app.session.connected, isTrue);
        ble.power(false);
        async.elapse(const Duration(seconds: 1));
        expect(app.session.connected, isFalse);
        expect(app.links.lookingFor, isNull);
        expect(
          lookingLine(app),
          'Not connected. Bluetooth is off: turn it on to reach ID FA4E00000001',
        );
        // Not looking, the phone cannot tell whether the node is in reach.
        final name = nodeName(FakeNode.id);
        expect(pairedState(app, name, home: false, on: false), '');
        async.elapse(const Duration(minutes: 1));
        expect(ble.connects, [paired]);
        ble.power(true);
        async.elapse(const Duration(seconds: 1));
        expect(app.session.connected, isTrue);
        expect(ble.connects, [paired, paired]);
      });
    });

    test('an update cut by Bluetooth off goes on from what the node '
        'holds', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        final image = parseImage(imageFile(2, 20001));
        final pieces = (image.length / pieceBytes(attMtu)).ceil();
        app.updater.choose(image, 'file');
        ble.offAfterPieces = 40;
        app.updater.send();
        async.elapse(const Duration(seconds: 1));
        expect(app.updater.phase, Phase.paused);
        expect(app.updater.held, greaterThan(0));
        expect(app.session.connected, isFalse);
        ble.power(true);
        async.elapse(const Duration(seconds: 1));
        expect(app.updater.phase, Phase.committed, reason: app.updater.message);
        expect(ble.nodes[paired]!.piecesWritten, lessThan(pieces + window));
      });
    });

    test('after the person disconnects it does not', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        app.links.disconnect();
        async.elapse(const Duration(seconds: 1));
        final scans = ble.scans;
        async.elapse(const Duration(minutes: 5));
        expect(app.session.connected, isFalse);
        expect(app.links.lookingFor, isNull);
        expect(ble.scans, scans);
      });
    });

    test('a paired node that hangs or is lost as the link is set up keeps '
        'its pairing, and the search tries it again', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        expect(app.session.connected, isTrue);
        final name = nodeName(FakeNode.id);
        for (final fail in [ble.hangs, ble.losesLinks]) {
          fail.add(paired);
          ble.drop(paired);
          async.elapse(lookRound * 3);
          expect(app.session.connected, isFalse);
          expect(app.session.file.nodes.lost, isEmpty);
          expect(app.session.file.nodes[name]!.own, isTrue);
          expect(app.links.pairAgain, isNull);
          expect(ble.bonds, {paired});
          final tries = ble.connects.length;
          fail.clear();
          async.elapse(lookRound);
          expect(app.session.connected, isTrue);
          expect(ble.connects.length, greaterThan(tries));
        }
        expect(ble.pairings, 0);
      });
    });

    test('a paired node the person forgot in Bluetooth settings, as when it '
        'will not connect: no longer theirs, with Pair again', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        ble
          ..bonds.clear()
          ..drop(paired);
        async.elapse(lookRound);
        expect(app.session.file.nodes.lost, contains(nodeName(FakeNode.id)));
        expect(app.links.pairAgain, isNotNull);
      });
    });

    test('a node no longer this phone\'s is not tried again as a paired phone: '
        'its bond goes as it is heard, and it is a public node like any '
        'other', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        ble.nodes[paired]!.pairElsewhere();
        ble.drop(paired);
        async.elapse(const Duration(seconds: 1));
        expect(app.session.file.nodes.lost, contains(nodeName(FakeNode.id)));
        expect(app.links.pairAgain, isNotNull);
        expect(app.links.lookingFor, isNull);
        async.elapse(const Duration(minutes: 5));
        expect(ble.bonds, isEmpty);
        expect(ble.pairings, 0);
        expect(app.session.file.nodes.lost, contains(nodeName(FakeNode.id)));
        expect(connectionLine(app), 'Using ID FA4E00000001 as a guest');
      });
    });

    test('Forget on a node no longer this phone\'s, heard in this run: '
        'gone from the paired nodes, and Android\'s bond removed', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 1));
        ble.nodes[paired]!.pairElsewhere();
        ble.drop(paired);
        async.elapse(const Duration(seconds: 1));
        final name = nodeName(FakeNode.id);
        expect(app.session.file.nodes.lost, contains(name));
        bool? gone;
        app.links.forget(name).then((v) => gone = v);
        async.elapse(const Duration(seconds: 1));
        expect(gone, isTrue);
        expect(app.session.file.nodes.paired, isEmpty);
        expect(app.session.file.nodes.lost, isEmpty);
        expect(ble.bonds, isEmpty);
      });
    });

    test('Forget on a node not heard in this run: gone from the paired '
        'nodes; the bond is left for the person, and the home stays', () {
      run(pairedInReach: false, (async, app, ble) {
        final name = nodeName(FakeNode.id);
        final home = Address(Position.fromDegrees(50, 30), FakeNode.id);
        app.me.setHome(home);
        app.session.admin.setPaired(name, lost: true);
        async.elapse(const Duration(seconds: 1));
        bool? gone = false;
        app.links.forget(name).then((v) => gone = v);
        async.elapse(const Duration(seconds: 1));
        expect(gone, isNull);
        expect(app.session.file.nodes.paired, isEmpty);
        expect(ble.bonds, {paired});
        expect(app.me.home.toString(), home.toString());
        // Heard later, the app removes the bond then.
        ble.nodes[paired]!.pairElsewhere();
        ble.inReach.add(paired);
        async.elapse(lookRound + seenWait);
        expect(ble.bonds, isEmpty);
        expect(app.session.file.nodes.paired, isEmpty);
      });
    });

    test('a tap on another node ends the search', () {
      run(pairedInReach: false, (async, app, ble) {
        // A round's scan is under way.
        async.elapse(const Duration(seconds: 1));
        expect(app.links.lookingFor, 'bark-fa4e00000001');
        app.links.connect(FoundNode(other, nodeName(OtherNode.otherId), -60));
        async.elapse(const Duration(seconds: 1));
        expect(app.session.connected, isTrue);
        expect(app.links.linkDevice, other);
        expect(app.session.file.nodes.paired, contains('bark-0ce400000002'));
        ble.inReach.add(paired);
        async.elapse(const Duration(minutes: 1));
        expect(app.links.linkDevice, other);
        expect(ble.connects, [other]);
      });
    });
  });

  group('the search for a public node', () {
    late Sodium sodium;
    setUpAll(() async => sodium = await SodiumInit.init());
    const paired = 'aa:bb:cc:dd:ee:01';
    const weak = 'aa:bb:cc:dd:ee:03', strong = 'aa:bb:cc:dd:ee:04';
    const shut = 'aa:bb:cc:dd:ee:05';
    final weakId = [0x0c, 0xe4, 0, 0, 0, 3],
        strongId = [0x0c, 0xe4, 0, 0, 0, 4];
    final start = DateTime.utc(2026, 11, 8);

    /// Two public nodes, at −70 and −50 dBm, and a stronger one that is
    /// not public; with `withPaired`, the paired node, in reach or not.
    void run(
      void Function(FakeAsync, AppModel, FakeNodes) body, {
      bool withPaired = false,
      bool pairedInReach = false,
      bool allowed = true,
      Set<String> bonds = const {},
      bool stored = true,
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
        final id = app.me.identity;
        // A stranger's node: its ring holds nothing for the phone but what
        // a test delivers.
        OtherNode other(List<int> nid) =>
            OtherNode(now: now, sodium: sodium, app: id, id: nid)..ring.clear();
        final ble = FakeNodes(
          {
            if (withPaired) paired: FakeNode(now: now, sodium: sodium, app: id),
            weak: other(weakId),
            strong: other(strongId),
            shut: other([0x0c, 0xe4, 0, 0, 0, 5])..public = false,
          },
          bonds: {if (withPaired) paired, ...bonds},
        );
        ble.rssi.addAll({weak: -70, strong: -50, shut: -40, paired: -80});
        ble.allowed = allowed;
        if (withPaired && !pairedInReach) ble.inReach.remove(paired);
        UniversalBle.setInstance(ble);
        if (withPaired && stored) {
          app.session.admin.setPaired(nodeName(FakeNode.id));
        }
        async.flushMicrotasks();
        app.links.startSearch();
        body(async, app, ble);
        app.dispose();
        ble.dispose();
        async.flushMicrotasks();
      });
    }

    /// A round's scan and an errand.
    const round = Duration(seconds: 5);

    /// A payload for this phone at `node`, which opens for nobody.
    Uint8List mail(AppModel app, List<int> node, int n) => Uint8List.fromList([
      formatByte(Form.boxed),
      recipientTag(sodium, app.me.identity, node),
      n,
      ...List.filled(40, 0),
    ]);

    test('without a paired node: an errand at the strongest, its tag '
        'written, its mail read, and gone; again a minute later', () {
      run((async, app, ble) {
        final node = ble.nodes[strong]!;
        node.deliver(mail(app, strongId, 1));
        node.deliver(mail(app, strongId, 2));
        async.elapse(const Duration(seconds: 1));
        expect(
          lookingLine(app),
          'Not connected. Looking for a public node; texts wait on the phone',
        );
        async.elapse(round);
        final s = app.session;
        expect(ble.connects, [strong]);
        expect(s.connected, isFalse);
        expect([for (final r in s.file.received) r.payload[2]], [1, 2]);
        expect(
          s.file.nodes[nodeName(strongId)]!.lastKept,
          node.ring.last.message.msgId,
        );
        // Connect, tag, read, leave; no pairing, and nothing the guest may
        // not touch.
        final log = [for (final l in s.log) l.text];
        int at(String t) => log.indexWhere((l) => l.startsWith(t));
        expect(at('Recipient: tag') < at('Inbox: confirmed'), isTrue);
        expect(at('Inbox: confirmed') < at('Disconnected'), isTrue);
        expect(ble.bonds, isEmpty);
        expect(s.file.nodes.paired, isEmpty);
        expect(log.where((l) => l.contains('0x5')), isEmpty);
        // Nothing to send: not before a minute is up, four rounds.
        async.elapse(const Duration(seconds: 45));
        expect(ble.connects, [strong]);
        node.deliver(mail(app, strongId, 3));
        async.elapse(const Duration(seconds: 15));
        expect(ble.connects, [strong, strong]);
        expect([for (final r in s.file.received) r.payload[2]], [1, 2, 3]);
      });
    });

    test('something to send: an errand at the next round, which sends it '
        'and leaves', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(ble.connects, [strong]);
        final s = app.session;
        final dst = Address(Position.fromDegrees(50, 30), [9, 9, 9, 9, 9, 9]);
        final o = OutText(
          dst,
          mail(app, [9, 9, 9, 9, 9, 9], 7),
          at: start,
          sent: 1,
          to: 'ab',
          toward: Toward.there,
          body: 'hi',
        );
        s.sending.queue(o);
        async.elapse(lookRound);
        expect(ble.connects, [strong, strong]);
        expect(o.state, OutState.taken);
        expect(s.connected, isFalse);
      });
    });

    test('closed at once for another guest: busy, the next round tries '
        'again', () {
      run((async, app, ble) {
        final node = ble.nodes[strong]!;
        final other = node.connectGuest();
        node.deliver(mail(app, strongId, 1));
        async.elapse(round);
        expect(ble.connects, [strong]);
        expect(app.session.connected, isFalse);
        expect(app.session.file.received, isEmpty);
        other.close();
        async.elapse(lookRound);
        expect(ble.connects, [strong, strong]);
        expect([for (final r in app.session.file.received) r.payload[2]], [1]);
      });
    });

    test('the paired node not heard in two rounds: out of reach, errands '
        'at a public node; heard again, back on it at once', () {
      run(withPaired: true, (async, app, ble) {
        // One round's miss is no proof.
        async.elapse(round);
        expect(ble.connects, isEmpty);
        expect(app.links.ownAway, isFalse);
        expect(
          connectionLine(app),
          'Not connected. Looking for ID FA4E00000001; texts wait on the phone',
        );
        // The second, 30 s at a round every 15 s.
        async.elapse(lookRound);
        expect(app.links.ownAway, isTrue);
        expect(ble.connects, [strong]);
        expect(app.session.connected, isFalse);
        const using = 'Using ID 0CE400000004 as a guest';
        expect(connectionLine(app), using);
        expect(app.held?.title, using);
        // The card's node is the one in use.
        expect(app.me.nodeAddress!.id, strongId);
        expect(app.session.file.nodes.paired, contains(nodeName(FakeNode.id)));
        // Still a round every 15 s, for the paired node: two scans in
        // 30 s, within Android's five.
        final scans = ble.scans;
        async.elapse(const Duration(seconds: 30));
        expect(ble.scans - scans, 2);
        expect(connectionLine(app), using);
        ble.inReach.add(paired);
        async.elapse(lookRound);
        expect((app.session.guest, app.links.linkDevice), (false, paired));
        expect(app.session.connected, isTrue);
        expect(ble.connects, [strong, paired]);
        expect(app.links.ownAway, isFalse);
        expect(app.links.guestNode, isNull);
        expect(connectionLine(app), 'Connected to ID FA4E00000001, paired');
        expect(app.me.nodeAddress!.id, FakeNode.id);
        expect(app.held?.title, 'Connected to ID FA4E00000001, paired');
        // On its paired node the search stops.
        final after = ble.scans;
        async.elapse(const Duration(minutes: 1));
        expect(ble.scans, after);
      });
    });

    test('the paired node heard weak: an errand at a fair public node at '
        'once, and back on the paired node once it is heard usable', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        ble.rssi[paired] = weakDbm - 1;
        async.elapse(round);
        expect(ble.connects, [strong]);
        expect(app.session.connected, isFalse);
        expect(connectionHelp(app), contains('too weakly'));
        final name = nodeName(FakeNode.id);
        expect(pairedState(app, name, home: false, on: false), 'Too weak here');
        ble.rssi[paired] = weakDbm;
        async.elapse(lookRound);
        expect(ble.connects, [strong, paired]);
        expect((app.session.guest, app.links.linkDevice), (false, paired));
      });
    });

    test('at the edge of the paired node\'s reach, heard every other round, '
        'the phone stays with it; gone for good, it uses a public node', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        expect(ble.connects, [paired]);
        for (var i = 0; i < 4; i++) {
          // The link drops, and the next round misses the node.
          ble.inReach.remove(paired);
          ble.drop(paired);
          async.elapse(lookRound);
          ble.inReach.add(paired);
          async.elapse(lookRound);
          expect(app.links.linkDevice, paired);
        }
        expect(ble.connects.where((d) => d != paired), isEmpty);
        expect(app.links.ownAway, isFalse);
        ble.inReach.remove(paired);
        ble.drop(paired);
        async.elapse(lookRound * 2);
        expect(app.links.ownAway, isTrue);
        expect(ble.connects.last, strong);
      });
    });

    test('the only paired node does not serve this app: refused once, then '
        'errands at a public node from the next round, and it is not tried '
        'again', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        ble.nodes[paired]!
          ..version = oldestNode - 1
          ..oldest = oldestNode - 1;
        async.elapse(round);
        expect(ble.connects, [paired]);
        expect(
          app.session.notice?.text,
          'ID FA4E00000001 needs newer firmware. Update the node.',
        );
        async.elapse(lookRound);
        expect(ble.connects, [paired, strong]);
        expect(app.links.guestNode, nodeName(strongId));
        expect(connectionHelp(app), contains('cannot be used yet'));
        app.session.dismissNotice();
        async.elapse(const Duration(minutes: 3));
        expect(ble.connects.where((d) => d == paired), hasLength(1));
        expect(ble.connects.last, strong);
        expect(app.session.notice, isNull);
      });
    });

    test('a public node too old for this app is passed over with nothing '
        'said: it is not the person\'s to update', () {
      run((async, app, ble) {
        ble.nodes[strong]!
          ..version = oldestNode - 1
          ..oldest = 0;
        async.elapse(round);
        expect(ble.connects, [strong]);
        expect(app.session.notice, isNull);
        expect(app.session.file.nodes[nodeName(strongId)]!.unserved, isTrue);
        async.elapse(lookRound);
        expect(ble.connects, [strong, weak]);
      });
    });

    test('the strongest public node does not serve this app: refused once, '
        'then errands at the weaker one', () {
      run((async, app, ble) {
        ble.nodes[strong]!
          ..version = linkVersion + 2
          ..oldest = linkVersion + 1;
        async.elapse(round);
        expect(ble.connects, [strong]);
        expect(app.session.notice?.text, contains('ID 0CE400000004'));
        async.elapse(lookRound);
        expect(ble.connects, [strong, weak]);
        async.elapse(const Duration(minutes: 2));
        expect(ble.connects.where((d) => d == strong), hasLength(1));
        expect(ble.connects.last, weak);
        // A tap tries it again.
        app.links.connectGuest(FoundNode(strong, nodeName(strongId), -50));
        async.elapse(const Duration(seconds: 1));
        expect(ble.connects.where((d) => d == strong), hasLength(2));
        expect(app.session.file.nodes[nodeName(strongId)]!.unserved, isTrue);
      });
    });

    test('a paired node back from its install on a version that does not '
        'serve this app: the wait ends at once, and a public node is used', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        final node = ble.nodes[paired]!;
        node.gathered(24);
        async.flushMicrotasks();
        ble.inReach.remove(paired);
        node.install();
        ble.drop(paired);
        node
          ..version = linkVersion + 2
          ..oldest = linkVersion + 1;
        async.elapse(swapAway);
        ble.inReach.add(paired);
        async.elapse(lookRound);
        expect(ble.connects, [paired, paired]);
        expect(app.installs.installingLine, isNull);
        expect([
          for (final l in app.session.log) l.text,
        ], contains(contains('back from its install, but')));
        async.elapse(lookRound);
        expect(ble.connects, [paired, paired, strong]);
        async.elapse(const Duration(minutes: 2));
        expect(ble.connects.where((d) => d == paired), hasLength(2));
      });
    });

    test('a paired node that said it installs: the line says so, the app '
        'waits through its swap, and it comes back updated', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        expect(app.links.linkDevice, paired);
        final node = ble.nodes[paired]!;
        node.gathered(24);
        async.flushMicrotasks();
        expect(
          connectionLine(app),
          'Connected to ID FA4E00000001, paired, installing version 24',
        );
        expect(connectionHelp(app), contains('restarts shortly'));
        expect(connectionHelp(app), contains('for about a minute'));
        // It has closed: it reboots, and ends the link.
        ble.inReach.remove(paired);
        node.install();
        ble.drop(paired);
        async.flushMicrotasks();
        const away =
            'ID FA4E00000001 is installing version 24, back in about '
            'a minute';
        expect(connectionLine(app), away);
        expect(connectionHelp(app), contains('reconnects by itself'));
        // Past the two rounds that call a node out of reach, it waits on.
        async.elapse(lookRound * 3);
        expect(app.links.ownAway, isFalse);
        expect(ble.connects, [paired]);
        expect(connectionLine(app), away);
        // Back after its swap, on the new version.
        async.elapse(swapAway - lookRound * 3);
        ble.inReach.add(paired);
        async.elapse(lookRound);
        expect(app.links.linkDevice, paired);
        expect(app.session.connected, isTrue);
        expect(node.image, 24);
        expect(
          connectionLine(app),
          'Connected to ID FA4E00000001, paired, updated to version 24',
        );
        async.elapse(updatedShown);
        expect(connectionLine(app), 'Connected to ID FA4E00000001, paired');
      });
    });

    test('a paired node that does not come back from its install is out of '
        'reach two rounds after its swap\'s time', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        final node = ble.nodes[paired]!;
        node.gathered(24);
        async.flushMicrotasks();
        ble.inReach.remove(paired);
        node.install();
        ble.drop(paired);
        async.elapse(swapAway);
        expect(app.links.ownAway, isFalse);
        async.elapse(lookRound * 2);
        expect(app.links.ownAway, isTrue);
        expect(ble.connects.last, strong);
        expect(connectionLine(app), 'Using ID 0CE400000004 as a guest');
      });
    });

    /// The paired node, linked, says it installs version 24, reboots and
    /// is out of reach; the bond the phone holds with the strong public
    /// node, which the app does not count as paired, it refuses, as on
    /// the bench, 2026-11-10.
    FakeNode installs(FakeAsync async, AppModel app, FakeNodes ble) {
      ble.nodes[strong]!.paired = false;
      async.elapse(round);
      expect(app.links.linkDevice, paired);
      final node = ble.nodes[paired]!;
      node.gathered(24);
      async.flushMicrotasks();
      ble.inReach.remove(paired);
      node.install();
      ble.drop(paired);
      async.flushMicrotasks();
      return node;
    }

    test('while the paired node installs the search looks for it alone: no '
        'node Android holds a bond with, no errand, until it is back', () {
      run(withPaired: true, pairedInReach: true, bonds: {strong}, (
        async,
        app,
        ble,
      ) {
        final node = installs(async, app, ble);
        // A text written meanwhile waits on the phone.
        final dst = Address(Position.fromDegrees(50, 30), [9, 9, 9, 9, 9, 9]);
        final o = OutText(
          dst,
          mail(app, [9, 9, 9, 9, 9, 9], 7),
          at: start,
          sent: 1,
          to: 'ab',
          toward: Toward.there,
          body: 'hi',
        );
        app.session.sending.queue(o);
        async.elapse(swapAway);
        expect(ble.connects, [paired]);
        // The bond goes as the node is heard, with no link made.
        expect(ble.bonds, {paired});
        expect(o.state, isNot(OutState.taken));
        expect(
          connectionLine(app),
          'ID FA4E00000001 is installing version 24, back in about a minute',
        );
        ble.inReach.add(paired);
        async.elapse(lookRound);
        expect(ble.connects, [paired, paired]);
        expect((app.session.connected, app.session.guest), (true, false));
        expect(node.image, 24);
        expect(
          connectionLine(app),
          'Connected to ID FA4E00000001, paired, updated to version 24',
        );
      });
    });

    test('a paired node that never comes back from its install: after the '
        'wait and two rounds the search goes on as before', () {
      run(withPaired: true, pairedInReach: true, bonds: {strong}, (
        async,
        app,
        ble,
      ) {
        installs(async, app, ble);
        async.elapse(swapAway + lookRound);
        expect(ble.connects, [paired]);
        expect(app.links.ownAway, isFalse);
        async.elapse(lookRound * 2 + seenWait);
        expect(app.links.ownAway, isTrue);
        expect(ble.bonds, isNot(contains(strong)));
        expect(app.links.guestNode, nodeName(strongId));
      });
    });

    test('a tap during the wait for an installing node connects at once', () {
      run(withPaired: true, pairedInReach: true, bonds: {strong}, (
        async,
        app,
        ble,
      ) {
        installs(async, app, ble);
        async.elapse(lookRound);
        app.links.connectGuest(FoundNode(weak, nodeName(weakId), -70));
        async.elapse(const Duration(seconds: 1));
        expect(ble.connects, [paired, weak]);
        expect((app.session.connected, app.session.guest), (true, true));
        // The node ends a guest's link after 30 s; the wait goes on.
        async.elapse(const Duration(seconds: 30));
        expect(ble.connects, [paired, weak]);
        // The node back from its swap, which began a round, a second and
        // the guest's 30 s ago.
        async.elapse(swapAway - lookRound - const Duration(seconds: 31));
        ble.inReach.add(paired);
        async.elapse(lookRound);
        expect(ble.connects, [paired, weak, paired]);
        expect(app.session.connected, isTrue);
      });
    });

    /// The paired node, linked, is sent version 2 and reboots into it, out
    /// of reach meanwhile.
    FakeNode rebooted(FakeAsync async, AppModel app, FakeNodes ble) {
      async.elapse(round);
      expect(app.links.linkDevice, paired);
      final u = app.updater;
      u.choose(parseImage(imageFile(2, 5000)), 'bark-fw-2.img');
      u.send();
      async.elapse(const Duration(seconds: 1));
      expect(u.phase, Phase.committed, reason: u.message);
      ble.inReach.remove(paired);
      u.reboot();
      async.flushMicrotasks();
      expect(u.phase, Phase.rebooting, reason: u.message);
      expect(app.session.connected, isFalse);
      return ble.nodes[paired]!;
    }

    test('while the paired node reboots into an image the phone sent, the '
        'search looks for it alone, and the update is judged when it is '
        'back', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        final node = rebooted(async, app, ble);
        expect(app.installs.install?.sent, isTrue);
        expect(
          connectionLine(app),
          'ID FA4E00000001 is installing version 2, back in about a minute',
        );
        expect(connectionHelp(app), contains('which this phone sent it'));
        // Past the swap and the two rounds that call a node out of reach.
        async.elapse(swapAway + lookRound * 3);
        expect(ble.connects, [paired]);
        expect(app.links.ownAway, isFalse);
        expect(
          connectionLine(app),
          'ID FA4E00000001 is installing version 2, not back yet',
        );
        ble.inReach.add(paired);
        async.elapse(lookRound);
        expect(ble.connects, [paired, paired]);
        expect(node.image, 2);
        expect(app.updater.phase, Phase.done, reason: app.updater.message);
        expect(
          connectionLine(app),
          'Connected to ID FA4E00000001, paired, updated to version 2',
        );
      });
    });

    test('a paired node that never comes back from the phone\'s update: '
        'after the time its firmware may take and two rounds, the search '
        'goes on as before', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        rebooted(async, app, ble);
        async.elapse(backWithin);
        expect(ble.connects, [paired]);
        expect(app.links.ownAway, isFalse);
        expect(
          app.updater.message,
          'The node is not back; it may be out of reach',
        );
        async.elapse(lookRound * 2 + seenWait);
        expect(app.links.ownAway, isTrue);
        expect(ble.connects.last, strong);
        expect(app.installs.installingLine, isNull);
        // Another node is not judged; the update still waits for its own.
        expect(app.updater.phase, Phase.rebooting);
      });
    });

    test('a node the person taps during the wait for the phone\'s update '
        'connects at once, and is not judged', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        rebooted(async, app, ble);
        async.elapse(lookRound);
        app.links.connectGuest(FoundNode(weak, nodeName(weakId), -70));
        async.elapse(const Duration(seconds: 1));
        expect(ble.connects, [paired, weak]);
        expect(app.session.guest, isTrue);
        expect(app.updater.phase, Phase.rebooting);
      });
    });

    test('a node Android holds a bond with that the app does not count as '
        'its own, while the paired node was missed in one round only: the '
        'bond removed as it is heard, and no link until the second', () {
      run(withPaired: true, bonds: {strong}, (async, app, ble) {
        ble.nodes[strong]!.paired = false;
        async.elapse(round);
        expect(ble.connects, isEmpty);
        expect(ble.bonds, {paired});
        async.elapse(lookRound + seenWait);
        expect(app.links.ownAway, isTrue);
        expect(ble.connects, [strong]);
        expect(app.links.guestNode, nodeName(strongId));
      });
    });

    test('a node whose power stopped allowing the swap is not waited for: '
        'out of reach after the ordinary two rounds', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        final node = ble.nodes[paired]!;
        node.gathered(24);
        async.flushMicrotasks();
        // A low battery: it is no longer about to install.
        node.installing = null;
        node.changed();
        async.flushMicrotasks();
        expect(connectionLine(app), 'Connected to ID FA4E00000001, paired');
        ble.inReach.remove(paired);
        ble.drop(paired);
        async.elapse(lookRound * 2);
        expect(app.links.ownAway, isTrue);
      });
    });

    test('something to send while the paired node is out of reach goes by '
        'the public node, as a guest\'s', () {
      run(withPaired: true, (async, app, ble) {
        async.elapse(round + lookRound);
        expect(ble.connects, [strong]);
        final dst = Address(Position.fromDegrees(50, 30), [9, 9, 9, 9, 9, 9]);
        final o = OutText(
          dst,
          mail(app, [9, 9, 9, 9, 9, 9], 7),
          at: start,
          sent: 1,
          to: 'ab',
          toward: Toward.there,
          body: 'hi',
        );
        app.session.sending.queue(o);
        async.elapse(lookRound);
        expect(ble.connects, [strong, strong]);
        expect(o.state, OutState.taken);
        expect(ble.bonds, {paired});
      });
    });

    test('a public node Android holds a bond with: the bond removed as it is '
        'heard, then an errand as a guest, never over the bond', () {
      run(bonds: {strong}, (async, app, ble) {
        ble.nodes[strong]!.paired = false;
        async.elapse(round + seenWait);
        // One link, a guest's.
        expect(ble.connects, [strong]);
        expect(ble.bonds, isEmpty);
        expect(ble.pairings, 0);
        expect(app.links.bondKept, isNull);
        expect(app.links.guestNode, nodeName(strongId));
        expect(app.session.file.nodes.paired, isEmpty);
      });
    });

    test('a public node whose bond Android keeps: told once, with the way '
        'out, and passed over until it is forgotten', () {
      run(bonds: {strong}, (async, app, ble) {
        ble.nodes[strong]!.paired = false;
        ble.keepsBonds = true;
        async.elapse(round + const Duration(seconds: 3));
        expect(ble.connects, isNot(contains(strong)));
        expect(app.links.bondKept, nodeName(strongId));
        expect(
          bondKeptLine(app.links.bondKept!),
          'The phone kept its old pairing with ID 0CE400000004, so it cannot '
          'use the node. Forget it in Bluetooth settings.',
        );
        // The next public node instead.
        expect(ble.connects.last, weak);
        async.elapse(lookRound * 2);
        expect(ble.connects, isNot(contains(strong)));
        final log = [for (final l in app.session.log) l.text];
        expect(log.where((l) => l.contains('kept its bond')), hasLength(1));
        // The person forgets it in the phone's settings; the phone keeps to
        // the weaker node until it leaves its reach.
        ble.bonds.remove(strong);
        async.elapse(lookRound * 4);
        expect(app.links.bondKept, isNull);
        expect(ble.connects.last, weak);
        ble.inReach.remove(weak);
        async.elapse(lookRound * 2);
        expect(app.links.bondKept, isNull);
        expect(ble.connects.last, strong);
        expect(ble.bonds, isEmpty);
      });
    });

    test('a node Android holds a bond with that the app does not count as '
        'paired, though it still holds the phone\'s, as after the app\'s data '
        'was cleared: the bond removed, and the node a public one', () {
      run(withPaired: true, pairedInReach: true, stored: false, (
        async,
        app,
        ble,
      ) {
        ble.inReach.removeAll({weak, strong});
        async.elapse(round + seenWait);
        expect(ble.bonds, isEmpty);
        expect(ble.pairings, 0);
        expect((app.session.connected, app.session.guest), (false, false));
        expect(app.session.file.nodes.paired, isEmpty);
        expect(app.links.guestNode, nodeName(FakeNode.id));
        // Made the home, it is paired by the code on its screen.
        expect(app.home.offerHome, isTrue);
      });
    });

    test('the paired phone unpairs: the node forgets the phone, then the phone its '
        'bond, and the node serves it as a guest after', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        expect((app.session.guest, app.links.linkDevice), (false, paired));
        ble.inReach.removeAll({weak, strong});
        bool? forgotten;
        app.links.unpair().then((v) => forgotten = v);
        async.elapse(const Duration(seconds: 1));
        expect(forgotten, isTrue);
        expect(ble.nodes[paired]!.paired, isFalse);
        expect(ble.bonds, isEmpty);
        expect(app.session.file.nodes.paired, isEmpty);
        expect(app.links.bondKept, isNull);
        async.elapse(lookRound * 5);
        expect(ble.connects.last, paired);
        expect(app.links.guestNode, nodeName(FakeNode.id));
        expect(app.links.bondKept, isNull);
      });
    });

    test('the paired phone unpairs and the link ends under the write: done all '
        'the same, the phone forgets its bond, and the node serves it as a '
        'guest', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        ble
          ..inReach.removeAll({weak, strong})
          ..dropsOnUnpair = true;
        Object? failed;
        bool? forgotten;
        app.links.unpair().then(
          (v) => forgotten = v,
          onError: (Object e) {
            failed = e;
          },
        );
        async.elapse(const Duration(seconds: 1));
        expect(failed, isNull);
        expect(forgotten, isTrue);
        expect(ble.nodes[paired]!.paired, isFalse);
        expect(ble.bonds, isEmpty);
        expect(app.session.file.nodes.paired, isEmpty);
        async.elapse(lookRound * 3);
        expect(ble.connects.last, paired);
        expect(app.links.guestNode, nodeName(FakeNode.id));
      });
    });

    test('the node refuses the unpairing: an error, and nothing forgotten', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        ble.refusesUnpair = true;
        Object? failed;
        app.links.unpair().then<void>(
          (_) {},
          onError: (Object e) => failed = e,
        );
        // Not before the link could have ended.
        async.elapse(unpairEnd - const Duration(seconds: 1));
        expect(failed, isNull);
        async.elapse(const Duration(seconds: 2));
        expect(failed, isA<AttException>());
        expect(ble.nodes[paired]!.paired, isTrue);
        expect(ble.bonds, {paired});
        expect(app.session.file.nodes.paired, contains(nodeName(FakeNode.id)));
        expect(app.session.connected, isTrue);
      });
    });

    test(
      'the paired phone unpairs on a phone that keeps its bond: the person is '
      'told to forget the node, which is passed over until then',
      () {
        run(withPaired: true, pairedInReach: true, (async, app, ble) {
          async.elapse(round);
          ble
            ..inReach.removeAll({weak, strong})
            ..keepsBonds = true;
          bool? forgotten;
          app.links.unpair().then((v) => forgotten = v);
          async.elapse(const Duration(seconds: 3));
          expect(forgotten, isFalse);
          expect(ble.bonds, {paired});
          expect(app.links.bondKept, nodeName(FakeNode.id));
          final connects = ble.connects.length;
          async.elapse(lookRound * 4);
          expect(ble.connects, hasLength(connects));
          ble.bonds.remove(paired);
          async.elapse(lookRound * 2);
          expect(app.links.bondKept, isNull);
          expect(ble.connects.last, paired);
          expect(app.links.guestNode, nodeName(FakeNode.id));
        });
      },
    );

    test('a node no longer this phone\'s: its bond removed as it is heard, '
        'and used as a guest like any public node', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        ble.inReach.removeAll({weak, strong});
        ble.nodes[paired]!.paired = false;
        app.session.admin.setPaired(nodeName(FakeNode.id), lost: true);
        async.elapse(lookRound * 2);
        expect(ble.connects, [paired]);
        expect(app.links.guestNode, nodeName(FakeNode.id));
        expect(ble.bonds, isEmpty);
        // Still listed as no longer the phone's, for the person to decide.
        expect(app.session.file.nodes.lost, {nodeName(FakeNode.id)});
      });
    });

    test('the paired node before a stronger public node', () {
      run(withPaired: true, pairedInReach: true, (async, app, ble) {
        async.elapse(round);
        expect((app.session.guest, app.links.linkDevice), (false, paired));
        expect(ble.connects, [paired]);
        final node = ble.nodes[paired]!;
        expect(
          node.pairedTag,
          recipientTag(sodium, app.me.identity, FakeNode.id),
        );
      });
    });

    test('the person\'s stop ends it', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(ble.connects, [strong]);
        app.links.stopLooking();
        async.elapse(const Duration(seconds: 1));
        final scans = ble.scans;
        async.elapse(const Duration(minutes: 2));
        expect(app.session.connected, isFalse);
        expect(ble.scans, scans);
        expect(ble.connects, [strong]);
        expect(lookingLine(app), isNull);
      });
    });

    test('before Bluetooth is allowed nothing runs and nothing shows; the '
        'person\'s Scan asks, and the search runs from then', () {
      run(allowed: false, (async, app, ble) {
        async.elapse(const Duration(minutes: 1));
        expect(ble.scans, 0);
        expect(app.links.lookingNow, isFalse);
        expect(app.held, isNull);
        expect(lookingLine(app), isNull);
        app.links.scan();
        async.elapse(const Duration(seconds: 1));
        expect(ble.asked, 1);
        expect(app.links.bluetoothAllowed, isTrue);
        expect(
          app.held?.title,
          'Not connected. Looking for a public node; texts wait on the phone',
        );
        app.links.stopScan();
        async.elapse(round);
        expect(ble.connects, [strong]);
        expect(app.held?.title, 'Using ID 0CE400000004 as a guest');
      });
    });

    test('at start the app asks for Bluetooth at once, after saying why, '
        'and only once', () {
      run(allowed: false, (async, app, ble) {
        var whys = 0;
        Future<bool> why() async {
          whys++;
          return true;
        }

        app.links.askForBluetooth(why);
        async.elapse(const Duration(seconds: 1));
        expect((whys, ble.asked), (1, 1));
        expect(app.links.bluetoothAllowed, isTrue);
        expect(app.me.askedBluetooth, isTrue);
        async.elapse(round);
        expect(ble.connects, [strong]);
        app.links.askForBluetooth(why);
        async.flushMicrotasks();
        expect((whys, ble.asked), (1, 1));
      });
    });

    test('a public node the search would join: joined as a guest, without '
        'a pairing', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(ble.connects, [strong]);
        expect(ble.pairings, 0);
        expect(app.session.file.nodes.paired, isEmpty);
        async.elapse(const Duration(minutes: 1));
        expect(ble.connects, [strong, strong]);
        expect(ble.pairings, 0);
      });
    });

    test('the lines name the home where one is set, and the help says why '
        'the phone is where it is', () {
      run(withPaired: true, (async, app, ble) {
        // The home is elsewhere, a node this phone is not paired with.
        app.me.setHome(
          Address(Position.fromDegrees(50, 30), [9, 9, 9, 9, 9, 9]),
        );
        async.elapse(round);
        expect(
          connectionLine(app),
          'Not connected. Looking for ID FA4E00000001; texts wait on the phone',
        );
        expect(connectionHelp(app), startsWith('The phone looks every 15'));
        async.elapse(lookRound);
        const line =
            'Using ID 0CE400000004 as a guest. Home at ID 090909090909';
        expect(connectionLine(app), line);
        expect(app.held?.title, line);
        expect(connectionHelp(app), startsWith('None of your paired nodes'));
        ble.inReach.add(paired);
        async.elapse(lookRound);
        expect(
          connectionLine(app),
          'Connected to ID FA4E00000001, paired. Home at ID 090909090909',
        );
      });
    });

    test('a phone paired with none says why it uses a public node', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(connectionLine(app), 'Using ID 0CE400000004 as a guest');
        expect(connectionHelp(app), startsWith('No node of yours is near'));
      });
    });

    test('with Bluetooth off, no public node is in use: the line says '
        'Bluetooth is off, and no home is offered', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(app.links.guestNode, isNotNull);
        ble.power(false);
        async.elapse(const Duration(seconds: 1));
        expect(app.links.guestNode, isNull);
        expect(app.home.offerHome, isFalse);
        expect(
          connectionLine(app),
          'Not connected. Bluetooth is off: turn it on to reach a public node',
        );
        expect(connectionHelp(app), startsWith('Bluetooth is off.'));
      });
    });

    test('a guest makes the node its home: the phone pairs by the code on '
        'its screen, then gives it the mailbox key', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(app.session.connected, isFalse);
        expect(app.links.guestHere?.name, nodeName(strongId));
        expect(app.home.offerHome, isTrue);
        String? told;
        app.home.homeHere().then((r) => told = r);
        async.elapse(round);
        expect(told, 'This node is your home');
        expect(ble.pairings, 1);
        expect(ble.bonds, {strong});
        expect((app.session.connected, app.session.guest), (true, false));
        expect(app.links.pairedNodes, contains(nodeName(strongId)));
        expect(ble.nodes[strong]!.homeKey, app.me.keys.mailbox.extractBytes());
        expect(app.me.home?.id, strongId);
        expect(app.home.offerHome, isFalse);
      });
    });

    test('a tap on a paired node in Settings, the search stopped: heard '
        'by a scan of its own, and connected as a paired phone', () {
      run(
        (async, app, ble) {
          async.elapse(round);
          expect(app.session.connected && !app.session.guest, isTrue);
          app.links.disconnect();
          async.elapse(lookRound * 3);
          expect(
            (app.session.connected, app.session.file.stopped),
            (false, true),
          );
          app.links.connectPaired(nodeName(FakeNode.id));
          async.elapse(round);
          expect(app.session.connected && !app.session.guest, isTrue);
          expect(nodeName(app.session.node!.id), nodeName(FakeNode.id));
          expect(app.session.file.stopped, isFalse);
          // Out of reach and not heard for the span the search takes to
          // call it so, it says it was not seen.
          app.links.disconnect();
          ble.inReach.remove(paired);
          async.elapse(lookRound * ownGone);
          Object? failed;
          app.links
              .connectPaired(nodeName(FakeNode.id))
              .then<void>((_) {}, onError: (Object e) => failed = e);
          async.elapse(lookRound * 3);
          expect(failed, isA<NotSeen>());
        },
        withPaired: true,
        pairedInReach: true,
      );
    });

    test('a full node: no home offered, and no pairing tried, as it would '
        'refuse it', () {
      run((async, app, ble) {
        ble.nodes[strong]!
          ..paired = false
          ..others.addAll([
            for (var n = 1; n <= maxPhones; n++)
              PhoneRecord(number: n, paired: true),
          ]);
        async.elapse(round);
        expect(app.links.guestHere?.asGuest?.room, 0);
        expect(app.home.offerHome, isFalse);
        String? told;
        app.home.homeHere().then((r) => told = r);
        async.elapse(round);
        expect(told, english.fullNode);
        expect(ble.pairings, 0);
        // Pairing anyway, from a scan's tap, the node refuses it.
        Object? failed;
        app.links
            .connect(FoundNode(strong, nodeName(strongId), -50))
            .then<void>((_) {}, onError: (Object e) => failed = e);
        async.elapse(round);
        expect(failed, isA<NotPaired>());
        expect(ble.bonds, isEmpty);
      });
    });

    test('a wrong code: not paired, no home, and the node still used as a '
        'guest', () {
      run((async, app, ble) {
        async.elapse(round);
        ble.wrongCode = true;
        Object? failed;
        app.home.homeHere().then<void>(
          (_) {},
          onError: (Object e) => failed = e,
        );
        async.elapse(round);
        expect(failed, isA<NotPaired>());
        expect(
          notPairedLine(failed!),
          'Not paired: cancelled, a wrong code, or the node is full (its '
          'screen says PHONES FULL). Still a guest here.',
        );
        expect(ble.bonds, isEmpty);
        expect(app.session.file.nodes.paired, isEmpty);
        expect(app.me.home, isNull);
        expect(ble.nodes[strong]!.homeKey, isNull);
        final connects = ble.connects.length;
        async.elapse(guestCheck + round);
        expect(ble.connects.length, greaterThan(connects));
        expect(ble.connects.last, strong);
        expect(app.links.guestNode, nodeName(strongId));
        expect(app.home.offerHome, isTrue);
      });
    });

    test('a guest\'s node that cannot be a home, or has no place, is not '
        'offered', () {
      run((async, app, ble) {
        ble.nodes[strong]!.sleepy = true;
        ble.nodes[weak]!.fixed = false;
        async.elapse(round);
        expect(app.links.guestHere?.asGuest?.homeable, isFalse);
        expect(app.home.offerHome, isFalse);
        ble.inReach.remove(strong);
        async.elapse(guestCheck + round);
        expect(app.links.guestHere?.name, nodeName(weakId));
        expect(app.links.guestHere?.asGuest?.address, isNull);
        expect(app.home.offerHome, isFalse);
      });
    });

    test('Not now holds for the app\'s run', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(app.home.offerHome, isTrue);
        app.home.notHome();
        expect(app.home.offerHome, isFalse);
        async.elapse(guestCheck * 3);
        expect(app.links.guestNode, nodeName(strongId));
        expect(app.home.offerHome, isFalse);
      });
    });

    test('a keeper pairs with a public node it uses as a guest without '
        'making it the home', () {
      run((async, app, ble) {
        async.elapse(round);
        app.links.connect(app.links.guestHere!.heard!);
        async.elapse(round);
        expect(ble.pairings, 1);
        expect((app.session.connected, app.session.guest), (true, false));
        expect(app.links.pairedNodes, contains(nodeName(strongId)));
        expect(app.me.home, isNull);
        expect(ble.nodes[strong]!.homeKey, isNull);
        expect(app.links.guestHere, isNull);
      });
    });

    test('Pair on a node that still holds the phone\'s bond: the bond goes '
        'first, and the new pairing takes its place', () {
      run(bonds: {strong}, (async, app, ble) {
        app.links.stopLooking();
        async.flushMicrotasks();
        app.links.connect(
          FoundNode(strong, nodeName(strongId), -50, public: true),
        );
        async.elapse(round + seenWait);
        expect(ble.connects, [strong]);
        expect(ble.pairings, 1);
        expect((app.session.connected, app.session.guest), (true, false));
        expect(app.links.pairedNodes, contains(nodeName(strongId)));
        expect(ble.bonds, {strong});
      });
    });

    test('Pair on a node no longer this phone\'s, Android holding the old '
        'bond, as on the bench: the bond removed, then one link that pairs '
        'by the code', () {
      run(bonds: {strong}, (async, app, ble) {
        ble.nodes[strong]!.paired = false;
        app.session.admin.setPaired(nodeName(strongId), lost: true);
        app.links.stopLooking();
        async.flushMicrotasks();
        app.links.connect(
          FoundNode(strong, nodeName(strongId), -50, public: true),
        );
        async.elapse(round + seenWait);
        // No link over the old bond, which the node would end.
        expect(ble.connects, [strong]);
        expect(ble.pairings, 1);
        expect((app.session.connected, app.session.guest), (true, false));
        expect(app.links.pairedNodes, contains(nodeName(strongId)));
        expect(app.session.file.nodes.lost, isEmpty);
        expect(app.links.bondKept, isNull);
      });
    });

    test('Pair where Android keeps the old bond: said plainly, and no '
        'pairing tried', () {
      run(bonds: {strong}, (async, app, ble) {
        ble
          ..keepsBonds = true
          ..nodes[strong]!.paired = false;
        app.session.admin.setPaired(nodeName(strongId), lost: true);
        app.links.stopLooking();
        async.flushMicrotasks();
        Object? failed;
        app.links
            .connect(FoundNode(strong, nodeName(strongId), -50, public: true))
            .then<void>((_) {}, onError: (Object e) => failed = e);
        async.elapse(round);
        expect(failed, isA<BondKept>());
        expect(
          '$failed',
          'The phone kept its old pairing with ID 0CE400000004, so it cannot '
              'use the node. Forget it in Bluetooth settings.',
        );
        expect(ble.connects, isEmpty);
        expect(ble.pairings, 0);
        expect(app.links.connecting, isFalse);
      });
    });

    test('Pair again on the row of a paired node that no longer knows this '
        'phone, heard by the search: the bond removed, and paired anew', () {
      run(bonds: {strong}, (async, app, ble) {
        final name = nodeName(strongId);
        ble.nodes[strong]!.paired = false;
        app.session.admin.setPaired(name, lost: true);
        expect(app.links.lostInReach(name), isFalse);
        async.elapse(round);
        expect(app.links.lostInReach(name), isTrue);
        app.links.pairLost(name);
        async.elapse(round + seenWait);
        expect(ble.pairings, 1);
        expect(ble.bonds, {strong});
        expect(app.links.linkDevice, strong);
        expect((app.session.connected, app.session.guest), (true, false));
        expect(app.session.file.nodes.lost, isEmpty);
        // Out of reach for the span the search takes to call it so, the
        // row offers it no more.
        app.session.admin.setPaired(name, lost: true);
        app.links.disconnect();
        ble.inReach.remove(strong);
        async.elapse(lookRound * (ownGone + 1));
        expect(app.links.lostInReach(name), isFalse);
      });
    });

    test('a pairing whose link the node ends: its reason, and nothing '
        'counted paired', () {
      run((async, app, ble) {
        app.links.stopLooking();
        async.flushMicrotasks();
        ble.endsLinks.add(strong);
        Object? failed;
        app.links
            .connect(FoundNode(strong, nodeName(strongId), -50, public: true))
            .then<void>((_) {}, onError: (Object e) => failed = e);
        async.elapse(round);
        expect(failed, isA<LinkEnded>());
        expect(ble.pairings, 0);
        expect(app.session.file.nodes.paired, isEmpty);
        // Ended right after the first read, once paired: said too, and not
        // taken as the node holding the bond.
        ble
          ..endsLinks.clear()
          ..endsAfterNode.add(strong);
        failed = null;
        app.links
            .connect(FoundNode(strong, nodeName(strongId), -50, public: true))
            .then<void>((_) {}, onError: (Object e) => failed = e);
        async.elapse(round);
        expect(failed, isA<LinkEnded>());
        expect(app.session.connected, isFalse);
        expect(app.session.file.nodes.paired, isEmpty);
        expect(app.links.connecting, isFalse);
      });
    });

    test('Pair while the search connects: the pairing waits for it, then '
        'runs, rather than doing nothing', () {
      run((async, app, ble) {
        // The round's errand at the strongest is being set up.
        ble.setUp = const Duration(seconds: 1);
        async.elapse(lookScan + const Duration(milliseconds: 500));
        expect(app.links.linking, isNot(Linking.none));
        app.links.connect(
          FoundNode(strong, nodeName(strongId), -50, public: true),
        );
        async.elapse(round);
        expect(ble.pairings, 1);
        expect((app.session.connected, app.session.guest), (true, false));
      });
    });

    test('a fetch while no node is linked waits, and goes from the next '
        'node the phone links to', () {
      run((async, app, ble) {
        final home = Address(Position.fromDegrees(50, 30), [9, 9, 9, 9, 9, 9]);
        app.links.stopLooking();
        async.flushMicrotasks();
        app.me.setHome(home);
        String? told;
        app.mailbox.checkNow().then((t) => told = t);
        async.flushMicrotasks();
        expect(told, startsWith('Waiting for a node to ask your home'));
        expect(app.me.fetchQueued, isTrue);
        expect(app.session.file.outbox, isEmpty);
        app.session.file.setStopped(false);
        async.elapse(round);
        expect(ble.connects, [strong]);
        final f = app.session.file.outbox.single;
        expect(f, isA<OutFetch>());
        expect(f.dst.toString(), home.toString());
        expect(f.state, OutState.taken);
        expect(app.me.fetchQueued, isFalse);
      });
    });

    test('a home named or a command while no node is linked waits, and '
        'goes on the next errand, which waits until the node took it', () {
      run((async, app, ble) {
        final home = Address(Position.fromDegrees(50, 30), [9, 9, 9, 9, 9, 9]);
        app.links.stopLooking();
        async.flushMicrotasks();
        String? told;
        app.home.tryHome(home).then((t) => told = t);
        async.flushMicrotasks();
        expect(
          told,
          'Waiting for a node to ask ${nodeLabel(home.id)} for your mail',
        );
        expect(app.session.file.outbox, isEmpty);
        app.session.file.setStopped(false);
        async.elapse(round);
        expect(ble.connects, [strong]);
        final f = app.session.file.outbox.single as OutFetch;
        expect(f.dst.toString(), home.toString());
        expect(f.command, isNull);
        expect(f.state, OutState.taken);
        expect(app.session.connected, isFalse);
        expect(app.home.tried!.waits, isFalse);

        // A command to the home, likewise.
        app.me.setHome(home);
        async.flushMicrotasks();
        app.owner.askList().then((t) => told = t);
        async.flushMicrotasks();
        expect(told, 'Your request waits for a node, then goes to your home');
        expect(app.mailbox.commandWaits, isTrue);
        // The ring's next read, as nothing waits in the queue meanwhile.
        async.elapse(const Duration(minutes: 1));
        expect(ble.connects, [strong, strong]);
        final c = app.session.file.outbox.whereType<OutFetch>().last;
        expect(c.command, isNotNull);
        expect(c.state, OutState.taken);
        expect(app.mailbox.commandWaits, isFalse);
        expect(app.session.connected, isFalse);
      });
    });
  });

  group('the search with several paired nodes', () {
    late Sodium sodium;
    setUpAll(() async => sodium = await SodiumInit.init());
    const home = 'aa:bb:cc:dd:ee:01', near = 'aa:bb:cc:dd:ee:06';
    const strong = 'aa:bb:cc:dd:ee:04';
    final nearId = [0x0c, 0xe4, 0, 0, 0, 6],
        strongId = [0x0c, 0xe4, 0, 0, 0, 4];
    final start = DateTime.utc(2026, 11, 10);

    /// The phone paired with the fake node at `home`, at −80 dBm, fair,
    /// made its home unless not `withHome`, then with another node at
    /// `near`, at −60 dBm, as the user's round of 2026-11-10 had it; and a
    /// public node nobody owns at −50 dBm.
    void run(
      void Function(FakeAsync, AppModel, FakeNodes) body, {
      bool withHome = true,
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
        final id = app.me.identity;
        // A stranger's node: its ring holds nothing for the phone but what
        // a test delivers.
        OtherNode other(List<int> nid) =>
            OtherNode(now: now, sodium: sodium, app: id, id: nid)..ring.clear();
        final ble = FakeNodes(
          {
            home: FakeNode(now: now, sodium: sodium, app: id),
            near: other(nearId)..public = false,
            strong: other(strongId),
          },
          bonds: {home, near},
        );
        ble.rssi.addAll({home: -80, near: -60, strong: -50});
        UniversalBle.setInstance(ble);
        if (withHome) {
          app.me.setHome(Address(Position.fromDegrees(50, 30), FakeNode.id));
        }
        app.session.admin.setPaired(nodeName(FakeNode.id));
        app.session.admin.setPaired(nodeName(nearId));
        async.flushMicrotasks();
        app.links.startSearch();
        body(async, app, ble);
        app.dispose();
        ble.dispose();
        async.flushMicrotasks();
      });
    }

    const round = Duration(seconds: 5);

    test('the home before another paired node, though weaker', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(ble.connects, [home]);
        expect((app.session.connected, app.session.guest), (true, false));
        expect(connectionLine(app), 'Connected to your home, ID FA4E00000001');
        expect(app.held?.title, 'Connected to your home, ID FA4E00000001');
        expect(connectionHelp(app), startsWith('Your home.'));
        // Both stay paired.
        expect(app.links.pairedNodes, {
          nodeName(FakeNode.id),
          nodeName(nearId),
        });
      });
    });

    test('the home out of reach: the other paired node, as a paired phone, '
        'before a stronger public node and without waiting', () {
      run((async, app, ble) {
        ble.inReach.remove(home);
        async.elapse(round);
        expect(ble.connects, [near]);
        expect((app.session.connected, app.session.guest), (true, false));
        expect(
          connectionLine(app),
          'Connected to ID 0CE400000006, paired. Home at ID FA4E00000001',
        );
        expect(app.links.ownAway, isFalse);
      });
    });

    test('without a home, the strongest paired node', () {
      run(withHome: false, (async, app, ble) {
        async.elapse(round);
        expect(ble.connects, [near]);
        expect(connectionLine(app), 'Connected to ID 0CE400000006, paired');
      });
    });

    test('none in reach: the search looks for the home first, then uses a '
        'public node after two rounds', () {
      run((async, app, ble) {
        ble.inReach.removeAll({home, near});
        async.elapse(const Duration(seconds: 1));
        // The home, though the other was paired with last.
        expect(app.links.lookingFor, nodeName(FakeNode.id));
        expect(
          connectionLine(app),
          'Not connected. Looking for ID FA4E00000001; texts wait on the phone',
        );
        async.elapse(round);
        expect(ble.connects, isEmpty);
        async.elapse(lookRound);
        expect(app.links.ownAway, isTrue);
        expect(ble.connects, [strong]);
        expect(
          connectionLine(app),
          'Using ID 0CE400000004 as a guest. Home at ID FA4E00000001',
        );
        // The other paired node back in reach: on it at once.
        ble.inReach.add(near);
        async.elapse(lookRound);
        expect((app.links.linkDevice, app.session.guest), (near, false));
      });
    });

    test('a weak home is passed over for the other paired node; heard '
        'usable while the phone is there, it is moved to within a minute', () {
      run((async, app, ble) {
        ble.rssi[home] = weakDbm - 5;
        async.elapse(round);
        expect(ble.connects, [near]);
        expect(connectionHelp(app), contains('moves to it within a minute'));
        // Still weak: the look-around a minute on hears it and stays.
        final scans = ble.scans;
        async.elapse(lookAround);
        expect(ble.scans, scans + 1);
        expect(app.links.linkDevice, near);
        // Usable: the next look-around moves the phone to it.
        ble.rssi[home] = weakDbm;
        async.elapse(lookAround);
        expect(ble.connects, [near, home]);
        expect((app.links.linkDevice, app.session.guest), (home, false));
        expect(connectionLine(app), 'Connected to your home, ID FA4E00000001');
        // On the home nothing is higher: no more scans.
        final after = ble.scans;
        async.elapse(const Duration(minutes: 5));
        expect(ble.scans, after);
      });
    });

    test('a home that does not serve this app: refused once, then passed '
        'over for the other paired node, with no scan for it; a tap tries '
        'again, and once it serves, it is used again', () {
      run((async, app, ble) {
        final h = ble.nodes[home]!
          ..version = linkVersion + 2
          ..oldest = linkVersion + 1;
        final name = nodeName(FakeNode.id);
        const said = 'ID FA4E00000001 needs a newer app. Update the app.';
        async.elapse(round);
        expect(ble.connects, [home]);
        expect(app.session.notice?.text, said);
        expect(app.session.file.nodes[name]!.unserved, isTrue);
        // The next round takes the other paired node, as a paired phone.
        async.elapse(lookRound);
        expect(ble.connects, [home, near]);
        expect((app.links.linkDevice, app.session.guest), (near, false));
        expect(app.session.notice?.text, said);
        expect(app.links.movesHome, isFalse);
        // No look-around for a home it would not move to, and no retry.
        app.session.dismissNotice();
        final scans = ble.scans;
        async.elapse(const Duration(minutes: 5));
        expect(ble.scans, scans);
        expect(ble.connects, [home, near]);
        expect(app.session.notice, isNull);
        // The person's tap tries it, and is refused again.
        app.links.connectPaired(name);
        async.elapse(const Duration(seconds: 1));
        expect(app.session.notice?.text, said);
        expect(app.session.file.nodes[name]!.unserved, isTrue);
        // The tap closed the link to the other node; the search goes back
        // to it at once, not to the home.
        expect(ble.connects, [home, near, home, near]);
        expect(app.links.linkDevice, near);
        // Updated, a tap links to it, and the search uses it again.
        h
          ..version = linkVersion
          ..oldest = linkVersion;
        app.links.connectPaired(name);
        async.elapse(const Duration(seconds: 1));
        expect((app.links.linkDevice, app.session.guest), (home, false));
        expect(app.session.file.nodes[name]!.unserved, isFalse);
        expect(app.session.notice?.text, isNot(said));
        ble.drop(home);
        async.elapse(round);
        expect(ble.connects.last, home);
        expect(app.links.linkDevice, home);
      });
    });

    test('a home that does not serve this app, the other paired node out '
        'of reach: a public node after the ordinary two rounds', () {
      run((async, app, ble) {
        ble.nodes[home]!
          ..version = linkVersion + 2
          ..oldest = linkVersion + 1;
        ble.inReach.remove(near);
        async.elapse(round);
        expect(ble.connects, [home]);
        expect(
          connectionLine(app),
          'Not connected. Looking for ID 0CE400000006; texts wait on the phone',
        );
        async.elapse(lookRound);
        expect(app.links.ownAway, isTrue);
        expect(ble.connects, [home, strong]);
        expect(app.links.guestNode, nodeName(strongId));
        expect(connectionHelp(app), contains('cannot be used yet'));
      });
    });

    test('a weak home is taken when it is the only node heard', () {
      run((async, app, ble) {
        ble.rssi[home] = weakDbm - 10;
        ble.inReach.removeAll({near, strong});
        async.elapse(round);
        expect(ble.connects, [home]);
        expect(app.links.linkDevice, home);
      });
    });

    test('a scan while linked: no more often than a minute, and only for '
        'the home', () {
      run((async, app, ble) {
        ble.inReach.remove(home);
        async.elapse(round);
        expect(app.links.linkDevice, near);
        final scans = ble.scans;
        async.elapse(const Duration(minutes: 5));
        expect(ble.scans - scans, 5);
        expect(ble.connects, [near]);
      });
    });

    test('a move to the home from a paired node about to install is no '
        'reboot: nothing is waited for', () {
      run((async, app, ble) {
        ble.inReach.remove(home);
        async.elapse(round);
        expect(app.links.linkDevice, near);
        ble.nodes[near]!.gathered(24);
        async.flushMicrotasks();
        expect(app.installs.install, isNotNull);
        ble.inReach.add(home);
        async.elapse(lookAround);
        expect(app.links.linkDevice, home);
        expect(app.installs.install, isNull);
        final log = [for (final l in app.session.log) l.text];
        expect(log.where((l) => l.contains('reboots')), isEmpty);
      });
    });

    test('the person\'s link to another paired node ends the wait for the '
        'home that reboots into the phone\'s image; the home is judged once '
        'the phone is back on it', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(app.links.linkDevice, home);
        final u = app.updater;
        u.choose(parseImage(imageFile(2, 5000)), 'bark-fw-2.img');
        u.send();
        async.elapse(const Duration(seconds: 1));
        expect(u.phase, Phase.committed, reason: u.message);
        ble.inReach.remove(home);
        u.reboot();
        async.flushMicrotasks();
        expect(app.installs.install?.sent, isTrue);
        app.links.connectPaired(nodeName(nearId));
        async.elapse(round);
        expect(app.links.linkDevice, near);
        expect(app.installs.install, isNull);
        expect(u.phase, Phase.rebooting);
        // The tapped link is the person's until it drops; then the phone
        // takes its home, back, and the update is judged.
        async.elapse(swapAway);
        ble.inReach.add(home);
        ble.inReach.remove(near);
        ble.drop(near);
        async.elapse(round);
        expect(app.links.linkDevice, home);
        expect(u.phase, Phase.done, reason: u.message);
      });
    });

    test('without a home, never from one paired node to another, however '
        'strong; no scan while linked', () {
      run(withHome: false, (async, app, ble) {
        ble.inReach.remove(home);
        async.elapse(round);
        expect(app.links.linkDevice, near);
        ble.inReach.add(home);
        ble.rssi[home] = -30;
        final scans = ble.scans;
        async.elapse(const Duration(minutes: 5));
        expect(ble.scans, scans);
        expect(ble.connects, [near]);
      });
    });

    test('a fetch awaiting its answer does not keep the phone from its '
        'home; one not taken is dropped there, not sent', () {
      run((async, app, ble) {
        ble.inReach.remove(home);
        async.elapse(round);
        expect(app.links.linkDevice, near);
        final s = app.session;
        OutFetch fetch(int sent) => OutFetch(
          Address(Position.fromDegrees(50, 30), FakeNode.id),
          Uint8List(40),
          at: s.now(),
          sent: sent,
        );
        final taken = fetch(1);
        s.sending.queue(taken);
        async.elapse(const Duration(seconds: 1));
        expect(taken.state, OutState.taken);
        expect(s.sending.fetchWaiting, taken);
        expect(app.links.settled, isTrue);
        ble.inReach.add(home);
        async.elapse(lookAround);
        expect(ble.connects, [near, home]);
        expect(app.links.linkDevice, home);

        // Away from both, a fetch waits for a node; the home's link drops
        // it, as the mail comes through Inbox there.
        ble.inReach.removeAll({home, near, strong});
        ble.drop(home);
        async.elapse(const Duration(seconds: 6));
        final untaken = fetch(2);
        s.sending.queue(untaken);
        async.flushMicrotasks();
        expect(s.sending.fetchUntaken, untaken);
        ble.inReach.add(home);
        async.elapse(lookRound);
        expect(app.links.linkDevice, home);
        expect(s.file.outbox, isNot(contains(untaken)));
        expect(
          s.log.map((l) => l.text),
          contains(contains('dropped, a needless fetch')),
        );
      });
    });

    test('a link the person made by a tap is not moved from', () {
      run((async, app, ble) {
        ble.inReach.remove(home);
        async.elapse(round);
        app.links.disconnect();
        async.elapse(const Duration(seconds: 1));
        app.links.connect(
          FoundNode(near, nodeName(nearId), -60, public: false),
        );
        async.elapse(const Duration(seconds: 1));
        expect(app.links.linkDevice, near);
        ble.inReach.add(home);
        async.elapse(const Duration(minutes: 3));
        expect(app.links.linkDevice, near);
        // Dropped, the search takes it from there: the home, as heard.
        ble.drop(near);
        async.elapse(const Duration(seconds: 6));
        expect(app.links.linkDevice, home);
      });
    });
    test('a tap on a public node from the home holds: the next link is '
        'the public node\'s, as a guest, with no round between, and it '
        'lasts until the node ends it', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(app.links.linkDevice, home);
        final scans = ble.scans;
        app.links.connectGuest(
          FoundNode(strong, nodeName(strongId), -50, public: true),
        );
        async.elapse(const Duration(seconds: 1));
        expect(ble.connects, [home, strong]);
        expect(ble.scans, scans);
        expect((app.session.connected, app.session.guest), (true, true));
        expect(
          connectionLine(app),
          'Connected to ID 0CE400000004 as a guest for 30 s. Home at ID '
          'FA4E00000001',
        );
        // No errand's end, no round, no move home while the node keeps it.
        async.elapse(const Duration(seconds: 25));
        expect(ble.connects, [home, strong]);
        expect(ble.scans, scans);
        expect(app.links.linkDevice, strong);
        // The node ends it after its 30 s; the search takes the home.
        async.elapse(const Duration(seconds: 10));
        expect(ble.connects, [home, strong, home]);
        expect((app.session.connected, app.session.guest), (true, false));
      });
    });
    test('Pair on a public node from the home: paired by its code at once, '
        'with no errand first and no round between', () {
      run((async, app, ble) {
        async.elapse(round);
        expect(app.links.linkDevice, home);
        final scans = ble.scans;
        app.links.connect(
          FoundNode(strong, nodeName(strongId), -50, public: true),
        );
        async.elapse(const Duration(seconds: 1));
        expect(ble.connects, [home, strong]);
        expect(ble.scans, scans);
        expect(ble.pairings, 1);
        expect((app.session.connected, app.session.guest), (true, false));
        expect(app.links.pairedNodes, contains(nodeName(strongId)));
        expect(app.me.home?.id, FakeNode.id);
      });
    });
  });

  group('a node Android holds a bond with that the app does not count as '
      'paired', () {
    late Sodium sodium;
    setUpAll(() async => sodium = await SodiumInit.init());
    const mine = 'aa:bb:cc:dd:ee:01', bonded = 'aa:bb:cc:dd:ee:04';
    final bondedId = [0x0c, 0xe4, 0, 0, 0, 4];
    final start = DateTime.utc(2026, 11, 10);

    /// The phone paired with the fake node at `mine`, out of reach, and
    /// holding a bond the app does not know of with a public node in
    /// reach that still holds the phone's, as after the app's data was
    /// cleared.
    void run(void Function(FakeAsync, AppModel, FakeNodes) body) {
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
        final id = app.me.identity;
        final ble = FakeNodes(
          {
            mine: FakeNode(now: now, sodium: sodium, app: id),
            bonded: OtherNode(now: now, sodium: sodium, app: id, id: bondedId),
          },
          bonds: {mine, bonded},
        );
        ble.inReach.remove(mine);
        ble.rssi.addAll({bonded: -50});
        UniversalBle.setInstance(ble);
        app.session.admin.setPaired(nodeName(FakeNode.id));
        async.flushMicrotasks();
        app.links.startSearch();
        body(async, app, ble);
        app.dispose();
        ble.dispose();
        async.flushMicrotasks();
      });
    }

    test('the search removes the bond as it hears the node, and uses it as '
        'a guest only once the paired node is out of reach', () {
      run((async, app, ble) {
        async.elapse(const Duration(seconds: 5));
        expect(ble.bonds, {mine});
        expect(ble.connects, isEmpty);
        async.elapse(lookRound + seenWait);
        expect(ble.connects, [bonded]);
        expect(app.links.guestNode, nodeName(bondedId));
        expect(app.links.pairedNodes, {nodeName(FakeNode.id)});
        expect(ble.pairings, 0);
      });
    });

    test('a tap on it as a public node: the bond goes first, then a '
        'guest\'s link', () {
      run((async, app, ble) {
        app.links.stopLooking();
        async.flushMicrotasks();
        app.links.connectGuest(FoundNode(bonded, nodeName(bondedId), -50));
        async.elapse(seenWait);
        expect(ble.connects, [bonded]);
        expect((app.session.connected, app.session.guest), (true, true));
        expect(ble.bonds, {mine});
        expect(app.links.pairedNodes, {nodeName(FakeNode.id)});
      });
    });
  });
}
