// What the connected node knows of the nodes around it, for the map: its
// neighbour table, what each neighbour answers when asked (spec "Phone
// link", Ask; "Neighbour status"), the burst that has the relays in reach
// answer, and its GPS's signal.

import 'dart:async';

import 'asks.dart';
import 'l10n.dart';
import 'link.dart';
import 'node_link.dart';
import 'on_link.dart';

/// The node's neighbour table: its noise floor, its own position, zero
/// while it has none, the formats it speaks, its neighbours, and when it
/// was read.
typedef NeighbourTable = ({
  int floorDbm,
  Position own,
  Formats formats,
  List<Neighbour> list,
  DateTime at,
});

/// Whether `n` shares a packet format with the node of `t`: one that
/// shares none is no live neighbour, asked nothing and not counted (spec
/// "The neighbour map").
bool shares(NeighbourTable t, Neighbour n) => t.formats.shares(n.formats);

/// Which side needs an update for `n`, which shares no format with the
/// node of `t`: the node if true, else the neighbour.
bool nodeBehind(NeighbourTable t, Neighbour n) => t.formats.behind(n.formats);

/// The neighbours of `t` that share a format with its node.
Iterable<Neighbour> sharing(NeighbourTable t) =>
    t.list.where((n) => shares(t, n));

/// The line that says which side needs an update, for a neighbour of `t`
/// that shares no format with its node.
String updateLine(NeighbourTable t, Neighbour n) =>
    nodeBehind(t, n) ? tr.nodeNeedsUpdate : tr.neighbourNeedsUpdate;

class LookingAround {
  final OnLink session;

  LookingAround(this.session);

  /// The node's neighbour table as last read.
  NeighbourTable? neighbours;
  Future<NeighbourTable>? _readingNeighbours;

  /// The read that follows the one running, if one was asked for.
  Future<NeighbourTable>? _neighboursAgain;

  /// What each neighbour answered when last asked, by its ID in hex.
  final Map<String, NeighbourStatus> answers = {};

  /// Whom to ask, and when.
  final Asks _asks = Asks();

  /// Wakes [_askDue] when a node's wait for its answer is over.
  Timer? _askTimer;

  /// The asks being written, one after another.
  Future<void> _asking = Future.value();

  /// The relays Status counted when the table was last read for a Status
  /// that counted no neighbour heard; null while one is heard.
  int? _readAtRelays;

  /// The neighbours heard, as Status last counted them.
  int _heard = 0;

  /// Where the node hears no neighbour it shares a format with, and the
  /// table read last on this link holds some it shares none with: whether
  /// the node is behind any of them, so that it needs the update, else
  /// they do; null otherwise. Its count of neighbours is then 0, and
  /// "hears no other" would be false (spec "The neighbour map").
  bool? get _nodeBehind {
    final t = neighbours;
    if (_heard > 0 || t == null || t.list.isEmpty) return null;
    if (sharing(t).isNotEmpty) return null;
    return t.list.any((n) => nodeBehind(t, n));
  }

  /// In place of "hears no other" ([_nodeBehind]): which side needs an
  /// update, as a sentence.
  String? get updateInstead => switch (_nodeBehind) {
    null => null,
    true => tr.nodeNeedsUpdate,
    false => tr.neighboursNeedUpdate,
  };

  /// In place of [AppLocalizations.sentNoNeighbour] ([_nodeBehind]): which
  /// side needs an update, as a sent text's state.
  String? get sentInstead => switch (_nodeBehind) {
    null => null,
    true => tr.sentNodeNeedsUpdate,
    false => tr.sentNeighboursNeedUpdate,
  };

  /// Status said what the node hears: while it counts no neighbour heard,
  /// the table is read at its first such Status and again whenever its
  /// count of relays moves, to tell whether the node hears only
  /// neighbours that share no format with it ([updateInstead]).
  void statusChanged(Status s) {
    _heard = s.heard;
    if (s.heard > 0) {
      _readAtRelays = null;
      return;
    }
    if (s.relays == _readAtRelays) return;
    if (session.guest || session.link == null) return;
    _readAtRelays = s.relays;
    readNeighbours().catchError((Object e) {
      session.note('Neighbours: $e');
      return neighbours!;
    }, test: (_) => neighbours != null).ignore();
  }

  /// Reads the node's neighbour table, page by page (spec "Phone link",
  /// Neighbours). A read asked for while one runs gets one more read after
  /// it, which every ask meanwhile shares: the pages already fetched may
  /// predate the change that prompted the ask.
  Future<NeighbourTable> readNeighbours() {
    final running = _readingNeighbours;
    if (running == null) {
      return _readingNeighbours = _readNeighbours().whenComplete(
        () => _readingNeighbours = null,
      );
    }
    return _neighboursAgain ??= running
        .then<void>((_) {}, onError: (Object _) {})
        .then((_) {
          _neighboursAgain = null;
          return readNeighbours();
        });
  }

  Future<NeighbourTable> _readNeighbours() async {
    final link = session.owned('Neighbours');
    final list = <Neighbour>[];
    var slot = 0;
    NeighbourPage page;
    do {
      await link.setNeighboursFrom(slot);
      page = await link.readNeighbours();
      list.addAll(page.neighbours);
      // 0 ends the table. Slots only grow, so a node that named one
      // already read would otherwise loop.
      if (page.next <= slot) break;
      slot = page.next;
    } while (true);
    final t = (
      floorDbm: page.floorDbm,
      own: page.own,
      formats: page.formats,
      list: list,
      at: session.now(),
    );
    if (session.link == link) {
      neighbours = t;
      _asks.keep({for (final n in list) hex(n.id)});
      _askLater();
    }
    session.note('Neighbours: ${list.length}, noise floor ${t.floorDbm} dBm');
    session.changed();
    return t;
  }

  /// Reads Status again for its GPS's signal and its age, whose moves the
  /// node does not notify (spec "Phone link", Status); the rest is as notified.
  Future<void> readGps() async {
    final link = session.owned('Status');
    final s = await link.readStatus();
    if (session.link != link) return;
    session.status =
        session.status?.copyWith(gpsCn0: s.gpsCn0, gpsAge: s.gpsAge) ?? s;
    session.changed();
  }

  /// Subscribes to Ask with the others, at every connection: an answer
  /// comes within a second of its ask, and a subscription first made by
  /// the map would be one more write before the first ask. The node
  /// notifies only answers to asks, so it costs nothing while the map is
  /// shut.
  Future<void> subscribe(NodeLink link) async {
    try {
      await link.subscribeAsk();
    } catch (e) {
      session.note('Ask: $e');
    }
  }

  /// Where `id`'s asks stand (spec "Neighbour status").
  AskState askState(List<int> id) => _asks.state(hex(id));

  /// Asks for its status each of `list` whose asks are not under way and
  /// which has not answered within [Asks.fresh], and asks again each that
  /// has not answered within [Asks.wait] of its ask, up to [Asks.rounds]
  /// asks ([Asks]). An ask and its answer are single frames on a shared
  /// channel and are lost under load, so the one who looks asks again,
  /// not the node. An older answer stays until a new one replaces it.
  /// One that shares no format is not asked: it could not read the ask.
  Future<void> askNeighbours(Iterable<Neighbour> list) {
    final link = session.owned('Ask');
    final t = neighbours;
    final asked = t == null ? list : list.where((n) => shares(t, n));
    final ids = _asks.look(asked.map((n) => hex(n.id)), session.now());
    session.changed();
    return _send(link, ids);
  }

  /// Writes the asks of `ids` in turn, after those being written, each
  /// one's wait starting as it is written.
  Future<void> _send(NodeLink link, List<String> ids) {
    if (ids.isEmpty) return _asking;
    session.note('Ask: ${ids.length} neighbours');
    return _asking = _asking.then((_) async {
      for (final id in ids) {
        if (session.link != link) return;
        // Its series ended while earlier asks were written: the map shut.
        if (_asks.state(id) != AskState.asking) continue;
        try {
          await link.ask(parseHex(id)!);
        } catch (e) {
          session.note('Ask: ${nodeName(parseHex(id)!)}: $e');
        }
        if (session.link != link) return;
        _asks.sent(id, session.now());
      }
      session.changed();
      _askLater();
    });
  }

  void _askLater() {
    _askTimer?.cancel();
    final at = _asks.next;
    if (at == null) return;
    final wait = at.difference(session.now());
    _askTimer = Timer(wait.isNegative ? Duration.zero : wait, _askDue);
  }

  void _askDue() {
    final link = session.link;
    if (link == null) return;
    final (:again, :gaveUp) = _asks.due(session.now());
    for (final id in gaveUp) {
      session.note('Ask: ${nodeName(parseHex(id)!)} did not answer');
    }
    session.changed();
    unawaited(_send(link, again));
    if (again.isEmpty) _askLater();
  }

  /// Takes a neighbour's answer the node notified, to the app's ask or the
  /// node's own (spec "Phone link", Ask): either is what it says now.
  void answered(Answer? a) {
    if (a == null) return;
    final key = hex(a.id);
    answers[key] = a.status;
    _asks.answered(key, session.now());
    session.note('Ask: ${nodeName(a.id)} answers ${a.status.lines.join(', ')}');
    session.changed();
  }

  /// Ends every series of asks: the person stopped looking.
  void stopAsking() {
    _asks.stop();
    _askTimer?.cancel();
    _askTimer = null;
  }

  /// How long a burst runs on a clear band: its 13 heartbeats, 273 ms for a
  /// relay's, which tell its timing, and less for a sleepy node's, and the
  /// 3 767.9 ms after the last within which the relays in reach answer
  /// (spec "Heartbeat", the burst). On a busy band it runs longer.
  static const burstRuns = Duration(microseconds: 273000 + 3767880);

  /// A relay answers one burst a heartbeat interval at most, and the
  /// shortest interval is 5 s (spec "Heartbeat"): a burst sooner after
  /// the last would bring no answer from the relays that gave one.
  static const pingEvery = Duration(seconds: 5);

  /// The node took a burst's ask within [pingEvery].
  bool get pinging => _pingOver != null;
  Timer? _pingOver;

  /// The empty Ask is being written.
  bool _pingWriting = false;

  /// Has the node begin a burst (spec "Phone link", Ask), which it begins
  /// only if it has a position to send ([Status.sendsPosition]); none while one is written or within
  /// [pingEvery] of the last the node took. Whether the node took it; a
  /// failed write throws and leaves no burst counted, as does the node's
  /// refusal when it begins none ([AttError.noAirtime],
  /// [AttError.notReady]).
  Future<bool> ping() async {
    final link = session.owned('Ask');
    if (pinging || _pingWriting) return false;
    _pingWriting = true;
    try {
      // Writes queue behind any pending, so the time counts from the
      // node's answer.
      await link.ping();
    } finally {
      _pingWriting = false;
    }
    if (session.link != link) return false;
    session.note('Ask: a burst');
    _pingOver = Timer(pingEvery, () {
      _pingOver = null;
      session.changed();
    });
    session.changed();
    return true;
  }

  void _stopPing() {
    _pingOver?.cancel();
    _pingOver = null;
  }

  /// The link ended: what was known of the node's neighbours was its.
  void detached() {
    neighbours = null;
    _readAtRelays = null;
    _heard = 0;
    answers.clear();
    stopAsking();
    _asks.clear();
    _stopPing();
  }

  void dispose() => _stopPing();
}
