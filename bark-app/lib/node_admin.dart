// What the person tends on the node itself, which only its paired phone
// may (spec "Phone link", Pairing, Settings, Phones): its clock, the
// person's home and mailbox key on it, its records of phones, whether it
// is public, its map point, and the pairing with it.

import 'dart:async';

import 'package:flutter/foundation.dart';

import 'l10n.dart';
import 'link.dart';
import 'message_file.dart';
import 'node_link.dart';
import 'on_link.dart';

/// How long the app waits for the link to end after an unpairing write
/// failed: the longest supervision timeout, 32 s (Bluetooth Core
/// Specification 5.0, Vol 6 Part B §4.5.2), by which a link the node
/// ended is over for the phone too.
const Duration unpairEnd = Duration(seconds: 32);

class NodeAdmin {
  final OnLink session;

  /// Where whether the phone is paired with a node is kept.
  final MessageFile file;

  NodeAdmin(this.session, this.file);

  /// The mailbox key a node should hold, if it is the person's home.
  Uint8List? Function(NodeInfo)? homeKey;

  /// The next `sent` of the person's, later than any given before.
  Future<int> Function()? nextSent;

  /// The node's time as last read, after the app wrote its own.
  NodeTime? nodeTime;

  /// The node's Home as last read.
  NodeHome? nodeHome;

  /// The node's records of phones as last read; the paired phones' alone
  /// to read (spec "Phone link", Phones).
  List<PhoneRecord>? phones;

  /// Status's `phones` as the last read of [phones] began; null before the
  /// first on this link.
  int? _phonesAt;

  /// The read of [phones] under way, on [_phonesLink], and whether it is
  /// to read them again.
  Future<void>? _readingPhones;
  NodeLink? _phonesLink;
  bool _phonesAgain = false;

  /// Whether the node serves phones that have not paired, as last read;
  /// the paired phone's alone to read.
  bool? nodePublic;

  /// At this link the person's home said a phone paired with it removed
  /// their home there, as the link came up ([keepHome]) or during it
  /// ([readPhonesOn]).
  bool homeRemoved = false;

  /// Reads, on a paired phone's link as it comes up, what the screens
  /// show of the node, after giving it the phone's clock and the person's
  /// home its key; `tag` is the person's recipient tag there.
  Future<void> attached(NodeLink link, NodeInfo n, int? tag) async {
    await _setClock(link);
    await readPhonesOn(link);
    await keepHome(link, n, tag);
    await _readPublic(link);
  }

  /// The node `name` holds this phone's bond, or no longer does; the
  /// other nodes paired with stay.
  Future<void> setPaired(String name, {bool lost = false}) async {
    if (!file.nodes.setPaired(name, lost: lost)) return;
    session.note(lost ? 'Pairing: $name is no longer ours' : 'Pairing: $name');
    session.changed();
    await file.save(state: true);
  }

  Future<void> _readPublic(NodeLink link) async {
    try {
      nodePublic = await link.readPublic();
      session.note('Public: ${nodePublic! ? 'yes' : 'no'}');
    } catch (e) {
      session.note('Public: $e');
    }
    session.changed();
  }

  /// Makes the node public, or the person's alone, and reads it back.
  Future<bool> writePublic(bool public) async {
    final link = session.owned('Public');
    await link.setPublic(public);
    nodePublic = await link.readPublic();
    session.note(
      'Public: wrote ${public ? 'yes' : 'no'}, reads ${nodePublic!}',
    );
    session.changed();
    return nodePublic!;
  }

  /// Has the connected node forget this phone's bond, and forgets the
  /// node here, the others paired with staying: the app no longer looks
  /// for it (spec "Phone link", Public). Throws only when the write failed
  /// and the link stayed up: the node then keeps the phone.
  Future<void> unpair() async {
    final link = session.owned('Unpairing');
    final name = nodeName(session.node!.id);
    try {
      await link.unpair();
    } catch (e) {
      // The node answers the write, then ends the link, and Android may
      // report the write failed as that end overtakes the answer, with its
      // catch-all GATT error 133, as at a reboot (`updater.dart`): a link
      // that ends is the node having forgotten the phone.
      if (!await _ends(link)) rethrow;
      session.note(
        'Unpairing: the link ended under the write ($e), taken as done',
      );
    }
    file.nodes.unpaired(name);
    session.note('Pairing: unpaired from $name');
    session.changed();
    await file.save(state: true);
    await link.close();
  }

  /// Forgets the node `name`, no longer this phone's, the others paired
  /// with staying: the person lets it go (roadmap D173).
  Future<void> forget(String name) async {
    if (!file.nodes.unpaired(name)) return;
    session.note('Pairing: forgot $name');
    session.changed();
    await file.save(state: true);
  }

  /// Whether `link` ends within [unpairEnd].
  static Future<bool> _ends(NodeLink link) =>
      link.closed.then((_) => true).timeout(unpairEnd, onTimeout: () => false);

  /// Reads Home, and on the person's home that does not say it is this
  /// phone's person's, gives it their key again, silently, where a
  /// record with the person's `tag` holds a home: one their phone left by
  /// unpairing, which the write joins to this phone's, or another phone of
  /// theirs. With none, a phone paired with the node removed the home
  /// (spec "Phone link", Phones), and the person is told rather than
  /// overruled. While the records are unknown, their read having failed,
  /// nothing is written or said; nor on a node whose flash fails, which
  /// is nobody's home while its records keep the key (spec "Phone link",
  /// Home).
  Future<void> keepHome(NodeLink link, NodeInfo n, int? tag) async {
    try {
      var key = n.flashFails ? null : homeKey?.call(n);
      final rs = phones;
      if (key != null) {
        final h = await link.readHome();
        // The flash may have failed since Node was read.
        final fails = !h.mine && (await _readNode(link)).flashFails;
        final kept =
            rs != null &&
            rs.any((r) => r.home && !r.mine && r.tag != null && r.tag == tag);
        if (h.mine || !kept || fails) key = null;
        if (!h.mine && rs != null && !kept && !fails) _homeTaken();
      }
      if (key != null) await link.setHome(await _homeSet(key));
      nodeHome = await link.readHome();
      session.note(
        key != null
            ? 'Home: the key written to the person\'s home; $nodeHome'
            : 'Home: $nodeHome',
      );
    } catch (e) {
      session.note('Home: $e');
    }
    session.changed();
  }

  /// Reads Node again, and keeps it while `link` is the session's.
  Future<NodeInfo> _readNode(NodeLink link) async {
    final n = await link.readNode();
    if (session.link == link && listEquals(n.id, session.node?.id)) {
      session.node = n;
    }
    return n;
  }

  void _homeTaken() {
    homeRemoved = true;
    session.tellIn((w) => w.sessionHomeTaken);
  }

  /// Reads the node's records, page by page, once the read under way, if
  /// any, is done: a read asked for while one runs makes it read again,
  /// so the list ends as the node's newest.
  Future<void> readPhonesOn(NodeLink link) {
    _phonesAgain = true;
    final running = _readingPhones;
    if (running != null && _phonesLink == link) return running;
    if (session.link != link) return Future.value();
    _phonesLink = link;
    return _readingPhones = _phonesLoop(link);
  }

  /// Reads the records until a read finds Status's `phones` where it was
  /// as the read began, so that no list is made of the pages of two. Once
  /// the screen shows the node, its Node and Home are read again too, as
  /// a node's room and whether it is anyone's home follow its records.
  Future<void> _phonesLoop(NodeLink link) async {
    try {
      while (_phonesAgain && session.link == link) {
        _phonesAgain = false;
        _phonesAt = session.status?.phones;
        final all = <PhoneRecord>[];
        var from = 0;
        do {
          await link.setPhonesFrom(from);
          final page = await link.readPhones();
          all.addAll(page.records);
          // A next place at or before the last guards against a loop.
          from = page.next > from ? page.next : 0;
        } while (from != 0);
        // A change since the read began moves `phones`, and
        // [statusChanged] asks for another read.
        session.statusRead(await link.readStatus());
        if (_phonesAgain || session.link != link) continue;
        phones = all;
        session.note(
          'Phones: ${all.length} records, '
          '${all.where((r) => r.paired).length} paired, '
          '${all.where((r) => r.home).length} homes',
        );
        if (nodeHome != null) {
          // Home before Node: a flash that fails reads as no home, and
          // Node, read after, then says why.
          final h = await link.readHome();
          final n = await _readNode(link);
          if (session.link == link) {
            // A phone paired with the node removed the home while this
            // one was linked.
            final taken =
                nodeHome!.mine &&
                !h.mine &&
                !n.flashFails &&
                homeKey?.call(n) != null;
            nodeHome = h;
            if (taken) _homeTaken();
          }
        }
        session.changed();
      }
    } catch (e) {
      session.note('Phones: $e');
      session.changed();
    } finally {
      if (_phonesLink == link) _readingPhones = null;
    }
  }

  /// Status `s` came: a paired phone's link reads the records again when
  /// its `phones` moved, as another phone paired, left or changed there.
  void statusChanged(Status s) {
    final link = session.link;
    final at = _phonesAt;
    if (!session.guest && link != null && at != null && s.phones != at) {
      unawaited(readPhonesOn(link));
    }
  }

  /// Reads the node's records again.
  Future<void> readPhones() => readPhonesOn(session.owned('Phones'));

  /// Has the node draw a fresh code on its screen.
  Future<void> askCode() async {
    await session.owned('Phones').askCode();
    session.note('Phones: a code asked for');
  }

  /// Makes `change` to record `r` with the `code` the node's screen
  /// shows, then reads the records and Home again. Throws [AttException]
  /// 0x81 for a code not taken, wrong or late, and 0x13 for a record or
  /// part the node no longer holds.
  Future<void> byCode(PhoneRecord r, RecordChange change, int code) async {
    final link = session.owned('Phones');
    try {
      await link.byCode(r.number, change, code);
      session.note('Phones: record ${r.number}: ${change.name} by code');
    } finally {
      await readPhonesOn(link);
      try {
        nodeHome = await link.readHome();
      } catch (e) {
        session.note('Home: $e');
      }
      session.changed();
    }
  }

  /// `key` with a fresh `sent`, so that every later fetch is later than
  /// it: the node takes none that is not (spec "Phone link", Settings).
  Future<HomeSet> _homeSet(List<int> key) async {
    final next = nextSent;
    if (next == null) throw StateError('no sent to write Home with');
    return (key: key, sent: await next());
  }

  /// Reads Home again, as the node may have forgotten a key since the
  /// connection began; null when no node is linked or it gave none.
  Future<NodeHome?> readHomeAgain() async {
    final link = session.link;
    if (link == null || nodeHome == null) return null;
    final h = await link.readHome();
    if (session.link != link) return null;
    final changed = h.mine != nodeHome!.mine || h.set != nodeHome!.set;
    nodeHome = h;
    if (changed) session.changed();
    return h;
  }

  /// Writes Home, the mailbox key or none, with a fresh `sent`, and reads
  /// it back.
  Future<NodeHome> writeHome(List<int>? key) async {
    final link = session.owned('Home');
    await link.setHome(key == null ? null : await _homeSet(key));
    nodeHome = await link.readHome();
    if (nodeHome!.mine) homeRemoved = false;
    await readPhonesOn(link);
    session.note(
      'Home: wrote ${key == null ? 'no key' : 'the key'}, reads $nodeHome',
    );
    session.changed();
    return nodeHome!;
  }

  /// Gives the node the phone's time and UTC offset, silently: a node
  /// without them only shows no time.
  Future<void> _setClock(NodeLink link) async {
    final t = session.now();
    try {
      await link.setClock(
        t.millisecondsSinceEpoch ~/ 1000,
        t.timeZoneOffset.inMinutes,
      );
      nodeTime = await link.readClock();
      session.note('Clock: ${describeTime(nodeTime!, english)}');
    } catch (e) {
      session.note('Clock: $e');
    }
    session.changed();
  }

  /// Sets the node's map point, or clears it with null; Status then says
  /// the place. Throws, [NotOwned] off the paired phone's link.
  Future<void> setMapPoint(Position? p) async {
    await session.owned('Map point').setMapPoint(p);
    session.note('Map point: ${p ?? 'cleared'}');
  }

  /// The link ended: what was read of the node was its.
  void detached() {
    nodeTime = null;
    nodeHome = null;
    homeRemoved = false;
    phones = null;
    _phonesAt = null;
    _phonesAgain = false;
    nodePublic = null;
  }
}

/// The node's time as a person reads it: UTC, the source, the offset; in
/// `words`, by default the language spoken.
String describeTime(NodeTime t, [AppLocalizations? words]) {
  final w = words ?? tr;
  final o = t.offsetMin;
  final sign = o < 0 ? '-' : '+';
  final offset =
      'UTC$sign${(o.abs() ~/ 60).toString().padLeft(2, '0')}:'
      '${(o.abs() % 60).toString().padLeft(2, '0')}';
  final utc = DateTime.fromMillisecondsSinceEpoch(
    t.utcS * 1000,
    isUtc: true,
  ).toIso8601String();
  return switch (t.source) {
    TimeSource.none => w.sessionClockNone(offset),
    TimeSource.gps => w.sessionClockGps(utc, offset),
    TimeSource.phone => w.sessionClockPhone(utc, offset),
  };
}
