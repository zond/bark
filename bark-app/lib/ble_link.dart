// The phone link over Bluetooth LE.

import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show listEquals;
import 'package:universal_ble/universal_ble.dart';

import 'l10n.dart';
import 'link.dart';
import 'node_link.dart';

/// A node seen in a scan; [public] unless it advertised the service's
/// UUID, as a node whose paired phones made it private does: a node is public,
/// serving phones that have not paired with it, unless its paired phones say
/// otherwise (spec "Phone link", Public).
class FoundNode {
  final String deviceId;
  final String name;
  final int? rssi;
  final bool public;
  const FoundNode(this.deviceId, this.name, this.rssi, {this.public = true});

  /// A scan result, named by its device where Android gives no name yet:
  /// the name is in the scan response, which may come after the
  /// advertisement.
  factory FoundNode.of(BleDevice d) {
    final name = d.name ?? '';
    return FoundNode(
      d.deviceId,
      name.isEmpty ? d.deviceId : name,
      d.rssi,
      public: !d.services.any((u) => u.toLowerCase() == Uuids.service),
    );
  }

  /// This node and `n`, the same device heard again: its name once one
  /// came, the stronger RSSI, as a fade takes some advertisements down
  /// and none up, and private once any of them said so, as a scan
  /// response says nothing either way.
  FoundNode heardAgain(FoundNode n) => FoundNode(
    deviceId,
    name == deviceId ? n.name : name,
    switch ((rssi, n.rssi)) {
      (final a?, final b?) => a > b ? a : b,
      (final a, final b) => a ?? b,
    },
    public: public && n.public,
  );

  /// Whether it was heard at a signal a link holds at: not below
  /// [weakDbm]. One heard without an RSSI ranks as the weakest.
  bool get usable => (rssi ?? noRssi) >= weakDbm;
}

/// Ranks a node heard without an RSSI below every RSSI a controller
/// reports, −127 dBm and up (Bluetooth Core Specification 5.0, Vol 4
/// Part E §7.7.65.2).
const int noRssi = -128;

/// Strength, in dBm, at or above which a node's advertisement reads as
/// strong. A choice: these are the advertisement's strength as the phone
/// hears it before any link, so the node's noise floor, by which a link's
/// quality is judged, does not apply.
const int strongDbm = -70;

/// Strength, in dBm, below which a node's advertisement reads as weak,
/// and the search passes a node over for one heard above it; a choice,
/// as [strongDbm].
const int weakDbm = -85;

/// The ATT transaction timeout (Bluetooth Core Specification 5.0, Vol 3
/// Part F §3.3.3). The node answers Send only once it has the message,
/// so a write may wait longer than the plugin's default.
const Duration attTimeout = Duration(seconds: 30);

/// Scans for nodes by the service UUID and the public node's; each result
/// goes to `found`.
Future<void> startScan(void Function(FoundNode) found) async {
  UniversalBle.onScanResult = (d) => found(FoundNode.of(d));
  await _scanForNodes();
}

Future<void> _scanForNodes({AndroidScanMode? mode}) => UniversalBle.startScan(
  scanFilter: ScanFilter(withServices: [Uuids.service, Uuids.publicNode]),
  // The node advertises with legacy advertising PDUs (spec "Phone link").
  platformConfig: PlatformConfig(
    android: AndroidOptions(legacy: true, scanMode: mode),
  ),
);

/// How long a scan looks for one node: ten of its advertising intervals
/// of 1022.5 ms (spec "Phone link", Finding the node), so that a phone
/// that misses some of its advertisements still sees it.
const Duration seenWait = Duration(milliseconds: 10 * 1022 + 5);

/// Scans until the node `deviceId` is seen, at most `wait`; whether it
/// was.
///
/// Android connects to an address as public unless a scan result or a
/// bond has told it the address is random, and the node's is random
/// static (spec "Phone link"; roadmap D135): with neither, Android looks
/// for the wrong address and its connect times out after 30 s (bench,
/// 2026-11-06, Pair again). The Bluetooth plugin has no connect that
/// takes the address's type, so a node is seen in a scan before a
/// connect that has no bond to go by.
Future<bool> seen(String deviceId, {Duration wait = seenWait}) async {
  final id = deviceId.toUpperCase();
  return await _scanUntil((d) => d.deviceId.toUpperCase() == id, wait) != null;
}

/// How long a round of the search scans: four of a node's advertising
/// intervals of 1022.5 ms (spec "Phone link", Finding the node). The scan
/// listens without a break ([AndroidScanMode.lowLatency]), so with the
/// screen on it hears nearly every advertisement in reach; the extra
/// intervals cover a scan's start and an advertisement lost. With the
/// screen off Android listens less, and a later round makes up for a
/// miss. Short of the paired node, a round listens all of it, so that it
/// weighs each public node by the best of its four advertisements.
const Duration lookScan = Duration(microseconds: 4 * 1022500);

/// How often a round of the search starts. Android refuses an app's
/// sixth scan started within 30 s, silently (its Bluetooth service,
/// since Android 7); a round every 15 s takes two of the five and leaves
/// three for the person's own Scan and Pair again.
const Duration lookRound = Duration(seconds: 15);

/// Scans for [lookScan], or until a node heard is one `until` stops at or
/// `stop` completes: the nodes heard, by device, each at the best RSSI it
/// was heard with.
Future<Map<String, FoundNode>> listen({
  bool Function(FoundNode)? until,
  Future<void>? stop,
}) async {
  final heard = <String, FoundNode>{};
  await _scanUntil(
    (d) {
      final n = FoundNode.of(d);
      final best = heard.update(
        d.deviceId,
        (was) => was.heardAgain(n),
        ifAbsent: () => n,
      );
      return until != null && until(best);
    },
    lookScan,
    mode: AndroidScanMode.lowLatency,
    stop: stop,
  );
  return heard;
}

/// Scans until a device `match`es, at most `wait` or until `stop`
/// completes; the device, or null.
Future<BleDevice?> _scanUntil(
  bool Function(BleDevice) match,
  Duration wait, {
  AndroidScanMode? mode,
  Future<void>? stop,
}) async {
  final found = Completer<BleDevice?>();
  void end(BleDevice? d) {
    if (!found.isCompleted) found.complete(d);
  }

  final sub = UniversalBle.scanStream.listen((d) {
    if (match(d)) end(d);
  });
  final timer = Timer(wait, () => end(null));
  stop?.then((_) => end(null));
  try {
    await _scanForNodes(mode: mode);
    return await found.future;
  } finally {
    timer.cancel();
    unawaited(sub.cancel());
    await UniversalBle.stopScan();
  }
}

/// How long the app waits for a pairing to end. The plugin's commands
/// time out after 10 s by default, and a person typing the code takes
/// longer (17 and 20 s on the bench, 2026-11-06), so the pairing gets its
/// own bound. Its true ends are Android's: the bond made, or none when
/// the person cancels or the pairing fails, at the latest when the
/// Security Manager's 30 s timer between its messages runs out (Bluetooth
/// Core Specification 5.0, Vol 3 Part H §3.4), so the bond state comes
/// within some 30 s of the code being shown. Four times that only keeps
/// the app from waiting for ever on a report that never comes.
const Duration pairWait = Duration(seconds: 4 * 30);

/// The node `node` was not seen in a scan.
class NotSeen implements Exception, Spoken {
  final String node;
  const NotSeen(this.node);
  @override
  String words(AppLocalizations w) => w.linkNotSeen(node);
  @override
  String toString() => words(english);
}

Future<void> stopBleScan() async {
  UniversalBle.onScanResult = null;
  await UniversalBle.stopScan();
}

/// The ATT error in a failed write or read, as Android reports it.
int? _attCode(Object e) =>
    e is UniversalBleException ? int.tryParse('${e.details}') : null;

/// Android's own status 0x89, `GATT_AUTH_FAIL` in its Bluetooth stack
/// (`gatt_api.h`): it failed to encrypt the link with the bond's key. No
/// node sends it.
const androidAuthFail = 0x89;

/// How a bonded phone's read fails when the node holds no bond for it.
const _notBonded = {
  AttError.insufficientAuthentication,
  AttError.insufficientEncryption,
  androidAuthFail,
};

/// The reasons, as Android reports a link's end, that say the node would
/// not take the phone's key: authentication failure and key missing
/// (Bluetooth Core Specification 5.3, Vol 1 Part F §2), and
/// [androidAuthFail]. A node that holds no bond for the phone ends its link
/// with the first (spec "Phone link", The removed phone). These are HCI
/// reasons, not ATT errors: 8 here is a supervision timeout.
const _keyRefused = {0x05, 0x06, androidAuthFail};

/// Whether a bonded phone's failure, `e`, on a link that ended with the
/// reason `end`, if it ended, says the node no longer holds its bond: a
/// read refused with an error of [_notBonded], or a link ended for a
/// reason of [_keyRefused]. A timeout, a link lost or ended for any other
/// reason, or Android's catch-all 133 says nothing of the bond: a node that
/// hangs or goes out of reach keeps its pairing.
bool bondRefused(Object e, {int? end}) {
  final code = _attCode(e);
  return (code != null && _notBonded.contains(code)) ||
      (end != null && _keyRefused.contains(end));
}

/// How long a failed set-up or first read waits for Android to report the
/// link's end, with its reason. An end fails the operation under way and
/// is reported just after it, both of one event in Android's stack; the
/// wait only bounds a link still up after its operation failed, as one
/// to a node that hangs. A choice, short beside a connect.
const Duration _endWait = Duration(seconds: 1);

class BleLink implements NodeLink {
  final String deviceId;
  final _closed = Completer<void>();

  /// The reason Android gave for the link's end, if it ended and gave one.
  int? _endReason;
  StreamSubscription<BleConnectionChange>? _connection;
  StreamSubscription<AvailabilityState>? _adapter;

  BleLink._(this.deviceId);

  /// Connects, asks for the MTU of [attMtu], and pairs if the phone has
  /// no bond with the node, telling `pairing` first, as Android then asks
  /// the person for the code on the node's screen, and `paired` once the
  /// bond is made; returns the MTU agreed.
  ///
  /// As a `guest` of a public node it neither pairs nor reads: Android
  /// may start a pairing by itself on a read the node refuses for want of
  /// a bond, and the node is not the person's. The phone holds no bond
  /// with a node it joins as a guest (`links.dart`).
  ///
  /// Throws [NotOurs] for a node, `name`, that no longer holds the
  /// phone's bond, and only where Android says so ([bondRefused]): one
  /// that refuses the key of a bond the phone holds for it as the link is
  /// set up ([setUpRefused]) or at its first read ([_probe]); or one whose
  /// bond the phone no longer has though it `hadBond`, as Android may drop
  /// a bond whose key the node refused. Throws [NotPaired] for a pairing
  /// that did not complete, and [LinkEnded] for a link that ended as it
  /// was set up, for no reason of the bond's: the pairing stays, and the
  /// next connect tries again.
  static Future<(BleLink, int)> connect(
    String deviceId, {
    required String name,
    bool guest = false,
    bool hadBond = false,
    void Function()? pairing,
    void Function()? paired,
  }) async {
    final link = BleLink._(deviceId);
    await UniversalBle.connect(
      deviceId,
      // The node takes one connection; one left open by a killed app
      // would keep the paired phone out until the supervision timeout.
      platformConfig: ConnectionPlatformConfig(
        android: AndroidConnectionOptions(closeGattOnDetach: true),
      ),
    );
    link._connection = UniversalBle.connectionChangeStream(deviceId)
        .listen((c) {
          if (c.isConnected || link._closed.isCompleted) return;
          link._endReason = c.nativeErrorCode;
          link._closed.complete();
        });
    // Android reports no end of the link when its Bluetooth is switched
    // off: the link stayed up for the app, whose writes then failed with
    // characteristicNotFound until it was restarted (bench, 2026-11-07).
    // The adapter's going off ends it here, as a drop, and the close lets
    // Android forget the dead connection, so that the next connect makes
    // a new one.
    link._adapter = UniversalBle.availabilityStream.listen((a) {
      if (a != AvailabilityState.poweredOn) unawaited(link._adapterOff());
    });
    final int mtu;
    try {
      await UniversalBle.discoverServices(deviceId);
      mtu = await UniversalBle.requestMtu(deviceId, attMtu);
    } catch (e) {
      final ended = await link._ended();
      final end = link._endReason;
      await link.close();
      if (!guest && await setUpRefused(deviceId, e, end, hadBond: hadBond)) {
        throw NotOurs(name);
      }
      if (ended) throw LinkEnded(name);
      rethrow;
    }
    try {
      if (guest) return (link, mtu);
      if (await UniversalBle.isPaired(deviceId) ?? false) {
        await link._probe(name);
      } else if (hadBond) {
        throw NotOurs(name);
      } else {
        pairing?.call();
        await UniversalBle.pair(deviceId, timeout: pairWait);
        paired?.call();
      }
    } on PairingException {
      await link.close();
      throw const NotPaired();
    } catch (_) {
      await link.close();
      rethrow;
    }
    return (link, mtu);
  }

  /// Forgets the phone's bond with the node, so that the next connect
  /// pairs anew. Android removes a bond a moment after it is asked to;
  /// this waits for that, by [_forgetStep], at most [_forgetWait]. With
  /// the bond goes what Android knew of the address's type: the node is
  /// to be [seen] again before the connect.
  ///
  /// Returns whether the bond is gone. Android removes a bond only by a
  /// method it hides from apps, which the Bluetooth plugin calls by
  /// reflection and whose failure it does not report, so the bond state
  /// is the only answer; a phone that keeps the bond leaves the person to
  /// forget the node in its Bluetooth settings.
  static Future<bool> forget(String deviceId) async {
    try {
      await UniversalBle.unpair(deviceId);
    } catch (_) {
      // The bond state below says whether it went.
    }
    for (var waited = Duration.zero; await bonded(deviceId);) {
      if (waited >= _forgetWait) return false;
      await Future<void>.delayed(_forgetStep);
      waited += _forgetStep;
    }
    return true;
  }

  /// Whether Android lists a bond with the node; false where it cannot
  /// say.
  static Future<bool> bonded(String deviceId) async =>
      await _bondState(deviceId) ?? false;

  /// Far longer than the bond's removal takes, and short beside the
  /// person's wait for the pairing dialog.
  static const _forgetWait = Duration(seconds: 2);
  static const _forgetStep = Duration(milliseconds: 100);

  /// Whether a link that came up and failed, by `e`, before the app read
  /// the node, and ended with the reason `end` if it ended, failed for the
  /// phone's bond. A bonded Android phone encrypts the link with its key as
  /// soon as it connects; a node that holds no bond for it ends the link at
  /// once, authentication failure, which Android reports as the
  /// connection's status 5 and fails the MTU request or the discovery
  /// under way with 133, its catch-all GATT error (bench, 2026-11-06). So
  /// it is the bond's where the phone holds one, by Android's word or
  /// `hadBond`, and [bondRefused] says so of the failure; or where the
  /// phone `hadBond` and Android lists none now, as it may drop a bond
  /// whose key the node refused. A failure with neither, as a timeout or
  /// a link lost, is a plain failure to connect, and so is a link that
  /// never came up, which fails in [UniversalBle.connect] instead.
  static Future<bool> setUpRefused(
    String deviceId,
    Object e,
    int? end, {
    required bool hadBond,
  }) async {
    final bond = await _bondState(deviceId);
    if (hadBond && bond == false) return true;
    return (hadBond || bond == true) && bondRefused(e, end: end);
  }

  /// Whether Android lists a bond with the node, or null where it cannot
  /// say.
  static Future<bool?> _bondState(String deviceId) async {
    try {
      return await UniversalBle.isPaired(deviceId);
    } catch (_) {
      return null;
    }
  }

  /// A bonded phone's first read, which shows whether the node still
  /// holds its bond: [NotOurs] if not, by [bondRefused], and [LinkEnded]
  /// for a link that ended under it for another reason.
  Future<void> _probe(String name) async {
    try {
      await _read(Uuids.node);
    } catch (e) {
      final ended = await _ended();
      if (bondRefused(e, end: _endReason)) throw NotOurs(name);
      if (ended) throw LinkEnded(name);
      rethrow;
    }
  }

  /// Whether the link has ended, waiting at most [_endWait] for Android to
  /// report an end after an operation failed.
  Future<bool> _ended() async {
    await _closed.future.timeout(_endWait, onTimeout: () {});
    return _closed.isCompleted;
  }

  Future<Uint8List> _read(String c) =>
      UniversalBle.read(deviceId, Uuids.service, c, timeout: attTimeout);

  Future<void> _write(String c, Uint8List v) async {
    try {
      await UniversalBle.write(
        deviceId,
        Uuids.service,
        c,
        v,
        timeout: attTimeout,
      );
    } catch (e) {
      final code = _attCode(e);
      if (code != null) throw AttException(code);
      rethrow;
    }
  }

  Stream<Uint8List> _notified(String c) =>
      UniversalBle.characteristicValueStream(deviceId, c);

  @override
  Future<NodeInfo> readNode() async => NodeInfo.decode(await _read(Uuids.node));

  @override
  Future<void> subscribe() async {
    await UniversalBle.subscribeNotifications(
      deviceId,
      Uuids.service,
      Uuids.status,
    );
    await UniversalBle.subscribeNotifications(
      deviceId,
      Uuids.service,
      Uuids.givenBack,
    );
    await UniversalBle.subscribeNotifications(
      deviceId,
      Uuids.service,
      Uuids.notices,
    );
  }

  @override
  Future<Status> readStatus() async => Status.decode(await _read(Uuids.status));

  @override
  Future<GivenBack?> readGivenBack() async =>
      GivenBack.decode(await _read(Uuids.givenBack));

  /// Read until two reads agree, at most three times: below an MTU of 247
  /// the value comes in several parts, and a notice put first between
  /// them moves it by whole entries, so a torn read decodes but may join
  /// one message's ID to another's kind (spec "Phone link", Sending,
  /// Notices).
  @override
  Future<List<Notice>> readNotices() async {
    var last = await _read(Uuids.notices);
    for (var i = 0; i < 2; i++) {
      final again = await _read(Uuids.notices);
      if (listEquals(again, last)) return Notice.decode(again);
      last = again;
    }
    throw const Malformed('Notices');
  }

  @override
  Future<InboxMessage?> readInbox() async =>
      InboxMessage.decode(await _read(Uuids.inbox));

  @override
  Future<void> confirm(int id) => _write(Uuids.inbox, encodeConfirm(id));

  @override
  Future<void> send(Uint8List value) => _write(Uuids.send, value);

  @override
  Future<void> setMapPoint(Position? p) =>
      _write(Uuids.mapPoint, encodeMapPoint(p));

  @override
  Future<void> setClock(int utcS, int offsetMin) =>
      _write(Uuids.clock, encodeClock(utcS, offsetMin));

  @override
  Future<NodeTime> readClock() async =>
      NodeTime.decode(await _read(Uuids.clock));

  @override
  Future<void> setHome(HomeSet? set) => _write(Uuids.home, encodeHome(set));

  @override
  Future<NodeHome> readHome() async => NodeHome.decode(await _read(Uuids.home));

  @override
  Future<void> setNeighboursFrom(int slot) =>
      _write(Uuids.neighbours, encodeNeighboursFrom(slot));

  @override
  Future<NeighbourPage> readNeighbours() async =>
      NeighbourPage.decode(await _read(Uuids.neighbours));

  @override
  Future<void> setRecipient(int tag, String name) =>
      _write(Uuids.recipient, encodeRecipient(tag, name));

  @override
  Future<void> setPhonesFrom(int slot) =>
      _write(Uuids.phones, encodePhonesFrom(slot));

  @override
  Future<PhonesPage> readPhones() async =>
      PhonesPage.decode(await _read(Uuids.phones));

  @override
  Future<void> askCode() => _write(Uuids.phones, encodeCodeAsk());

  @override
  Future<void> byCode(int number, RecordChange change, int code) =>
      _write(Uuids.phones, encodeByCode(number, change, code));

  @override
  Future<bool> readPublic() async => decodePublic(await _read(Uuids.public));

  @override
  Future<void> setPublic(bool public) =>
      _write(Uuids.public, encodePublic(public));

  @override
  Future<void> unpair() => _write(Uuids.public, encodeUnpair());

  @override
  Future<void> subscribeAsk() =>
      UniversalBle.subscribeNotifications(deviceId, Uuids.service, Uuids.ask);

  @override
  Future<void> ask(List<int> id) => _write(Uuids.ask, encodeAsk(id));

  @override
  Future<void> ping() => _write(Uuids.ask, encodePing());

  @override
  Future<UpdateProgress> readUpdate() async =>
      UpdateProgress.decode(await _read(Uuids.update));

  /// A begin is longer than one write at the node's MTU, and Android
  /// writes it as a long write (spec "Phone link", MTU).
  @override
  Future<void> writeUpdate(Uint8List value) => _write(Uuids.update, value);

  @override
  Future<void> writePiece(Uint8List value) => UniversalBle.write(
    deviceId,
    Uuids.service,
    Uuids.image,
    value,
    withoutResponse: true,
    timeout: attTimeout,
  );

  /// Android's high priority, an interval of 11.25 to 15 ms (spec
  /// "Phone link", Updates); other platforms choose their own.
  @override
  Future<void> hurry() async {
    try {
      await UniversalBle.requestConnectionPriority(
        deviceId,
        BleConnectionPriority.highPerformance,
      );
    } on UniversalBleException {
      // Not supported here: the transfer takes longer.
    }
  }

  @override
  Stream<Status> get statusNotified =>
      _notified(Uuids.status).map(Status.decode);

  @override
  Stream<GivenBack?> get givenBackNotified =>
      _notified(Uuids.givenBack).map(GivenBack.decode);

  @override
  Stream<List<Notice>> get noticesNotified =>
      _notified(Uuids.notices).map(Notice.decode);

  @override
  Stream<Answer?> get answerNotified => _notified(Uuids.ask).map(Answer.decode);

  @override
  Future<void> get closed => _closed.future;

  Future<void> _adapterOff() async {
    try {
      await close();
    } catch (_) {
      // The link is closed for the app whatever Android answers.
    }
  }

  @override
  Future<void> close() async {
    unawaited(_connection?.cancel());
    unawaited(_adapter?.cancel());
    try {
      await UniversalBle.disconnect(deviceId);
    } finally {
      if (!_closed.isCompleted) _closed.complete();
    }
  }
}
