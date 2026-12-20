// The phone's queue, offered to the node one message at a time while it
// is ready or the write asks for the turn (spec "Phone link", Sending),
// what the node gives back and what Notices tells matched to the message
// each names (spec "Phone link", Given back, Notices); and a fetch's wait
// for its home's answer.

import 'dart:async';

import 'l10n.dart';
import 'link.dart';
import 'message_file.dart';
import 'node_link.dart';
import 'nodes.dart';
import 'on_link.dart';
import 'outgoing.dart';
import 'received.dart';

class Sending {
  final OnLink session;

  /// Where the queue is kept, and the Given back last read from each node.
  final MessageFile file;

  Sending(this.session, this.file);

  /// Told of each message a no way names, once, before the listeners: a
  /// text waits in its thread for the person, and what else finds no way
  /// is said where the person looks for it. A text only when the no way
  /// names its newest attempt and it has not arrived.
  void Function(Outgoing)? foundNoWay;

  /// Told of each text a not-there notice leaves not found, once: it
  /// waits in its thread for the person, as one that found no way does.
  void Function(OutText)? notFound;

  /// Told of each fetch as the node takes it.
  void Function(OutFetch)? fetchTaken;

  /// Whether a fetch about to be written is needless on this link, and
  /// is dropped instead.
  bool Function(OutFetch)? fetchNeedless;

  /// The last value of Given back read or notified.
  GivenBack? givenBack;

  /// Given back and Notices were read on this link; nothing is written
  /// before.
  bool _backRead = false;

  /// A Send is written and not yet answered.
  bool get writing => _writing;
  bool _writing = false;

  /// Messages wait to be offered to the node, or one is being written.
  bool get toSend => file.outbox.any(
    (o) => o.state == OutState.queued || o.state == OutState.writing,
  );

  /// Seconds left of the wait the node asked for before `o` goes again.
  int waitLeftS(Outgoing o) {
    final at = o.retryAt;
    if (at == null) return 0;
    final left = at.difference(session.now());
    return left.isNegative ? 0 : (left.inMilliseconds + 999) ~/ 1000;
  }

  /// The queue was read from the file or moved in: its waits run again,
  /// a taken fetch's from now, as when the node took it is not kept: a
  /// restart may so lengthen its wait, by at most [fetchAnswerWait].
  void queueRead() {
    final t = session.now();
    for (final o in file.outbox.whereType<OutFetch>()) {
      if (o.state == OutState.taken && !o.answered) _takenAt[o] ??= t;
    }
    _retryWhenDue();
    _fetchOverWhenDue();
  }

  /// Reads Given back and Notices as `link` comes up, before anything is
  /// written: the node empties Given back when it takes the next message,
  /// and a queued message, whose write's answer was lost, may be the one
  /// either names.
  Future<void> attached(NodeLink link) async {
    try {
      givenBackCame(await link.readGivenBack());
      noticesCame(await link.readNotices());
    } finally {
      if (session.link == link) _backRead = true;
    }
  }

  /// Takes the node's Given back. The value stays until the node takes
  /// another message from this phone and is read again at every connect,
  /// so the last one handled from each node is kept ([NodeRecord]) and a
  /// value is new only when it differs.
  void givenBackCame(GivenBack? g) {
    givenBack = g;
    session.note(
      g == null
          ? 'Given back: empty'
          : 'Given back: ${msgIdHex(g.msgId)}, ${g.why.name}, '
                'wait ${g.waitS} s',
    );
    final n = session.node;
    final r = n == null ? null : file.nodes.of(nodeName(n.id));
    final seen = r?.givenBackSeen;
    r?.givenBackSeen = g?.msgId;
    if (g != null && seen == g.msgId) {
      session.note('Given back: ${msgIdHex(g.msgId)} read before');
    }
    final o = g == null || seen == g.msgId ? null : _givenBack(g);
    session.changed();
    if (seen != g?.msgId || o != null) {
      unawaited(file.save(out: [?o], state: seen != g?.msgId));
    }
  }

  /// Acts on `g`, read for the first time: the message it names, if the
  /// node had it, given back. Queued counts as had: a write whose answer
  /// was lost was put back in the queue, and the give-back proves the
  /// node took it.
  Outgoing? _givenBack(GivenBack g) {
    final id = msgIdHex(g.msgId);
    final o = file.outbox.where((o) => o.id == g.msgId).firstOrNull;
    if (o == null) {
      // Sent again as a new text, cancelled, or never this phone's: in no
      // case is anything left for the person to do.
      session.note('Given back: $id is not in the queue');
      return null;
    }
    if (o.state == OutState.writing) {
      // Notified before the write's answer: acted on once it comes.
      _heldBack = g;
      session.note('Given back: $id held until its write is answered');
      return null;
    }
    if (o.state != OutState.taken && o.state != OutState.queued) {
      session.note('Given back: $id is ${o.state.name} here');
      return null;
    }
    o.state = OutState.givenBack;
    o.why = g.why;
    switch (g.why) {
      case Why.busy:
        o.retryAt = session.now().add(Duration(seconds: g.waitS));
        _retryWhenDue();
      case Why.noNeighbour:
        // Status may have said so before this came.
        if (session.status case final s?) _neighbourBack(s);
    }
    return o;
  }

  /// A give-back for the message being written, notified before the
  /// write's answer, which [_pump] acts on once the answer comes.
  GivenBack? _heldBack;

  /// Status `s` came: a message given back for no neighbour may go again,
  /// and Ready may be this phone's turn.
  void statusChanged(Status s) {
    _neighbourBack(s);
    _pump();
  }

  /// Offers again each message given back for no neighbour once the node
  /// is ready, or hears a neighbour: ready is the turn, which may be
  /// another phone's until this one asks for it by a write (spec "Phone
  /// link", Sending). A write answered not ready then waits for ready as
  /// any message does.
  void _neighbourBack(Status s) {
    if (!s.ready && s.heard == 0) return;
    final again = [
      for (final o in file.outbox)
        if (o.state == OutState.givenBack && o.why == Why.noNeighbour) o,
    ];
    if (again.isEmpty) return;
    for (final o in again) {
      o.requeue();
      session.note(
        'Send ${msgIdHex(o.id)}: the node hears a neighbour, sent again',
      );
    }
    session.changed();
    unawaited(file.save(out: again));
    _pump();
  }

  /// Sends again, by itself, each message given back once the wait the
  /// node asked for is over: the node takes no other before then, and
  /// the wait is the network's word on when it can (spec "Phone link",
  /// Given back).
  Timer? _retry;

  void _retryWhenDue() {
    _retry?.cancel();
    final due = [
      for (final o in file.outbox)
        if (o.state == OutState.givenBack && o.why == Why.busy) ?o.retryAt,
    ];
    if (due.isEmpty) return;
    final first = due.reduce((a, b) => a.isBefore(b) ? a : b);
    final wait = first.difference(session.now());
    _retry = Timer(wait.isNegative ? Duration.zero : wait, () {
      final t = session.now();
      final again = <Outgoing>[];
      for (final o in file.outbox) {
        final at = o.retryAt;
        if (o.state == OutState.givenBack &&
            o.why == Why.busy &&
            at != null &&
            !at.isAfter(t)) {
          o.requeue();
          again.add(o);
          session.note('Send ${msgIdHex(o.id)}: its wait is over, sent again');
        }
      }
      session.changed();
      unawaited(file.save(out: again));
      _pump();
      _retryWhenDue();
    });
  }

  /// Queues a message, saved with the `received` it changed and, with
  /// `state`, the state; the node takes it when ready.
  Future<void> queue(
    Outgoing o, {
    Iterable<Received> received = const [],
    bool state = false,
  }) async {
    file.outbox.add(o);
    if (o is OutFetch) _fetchOverWhenDue();
    session.changed();
    await file.save(out: [o], received: received, state: state);
    _pump();
  }

  /// The longest a fetch waits for its home node's first reply, by the
  /// spec's bounds on a free channel: each way at most 256 hand-overs
  /// that succeed ("Hop count", "Bounds"), each at most 3.15 s with its
  /// attempts and retry waits ("Retry wait", "Delivery"), and at a sleepy
  /// requester's end its holder waits for its beat, at most the beat
  /// period of 300 s ("Beats", "Delivery"): 2 × 256 × 3.15 s + 300 s =
  /// 1912.8 s. Past it the fetch or its answer is taken as lost.
  static const fetchAnswerWait = Duration(
    milliseconds: 2 * 256 * 3150 + 300000,
  );

  /// When the node took each fetch in this run of the app ([queueRead]).
  final _takenAt = Expando<DateTime>();

  /// When the wait for `o`'s answer ends: [fetchAnswerWait] after the
  /// node took it; null while it has not.
  DateTime? fetchWaitEnd(OutFetch o) =>
      o.state == OutState.taken ? _takenAt[o]?.add(fetchAnswerWait) : null;

  /// The wait for `o`'s answer is over with none.
  bool fetchWaitOver(OutFetch o) {
    final end = fetchWaitEnd(o);
    return !o.answered && end != null && !session.now().isBefore(end);
  }

  /// The newest fetch while it waits for its answer: the node has not
  /// refused it nor a no way named it, no reply of its round has
  /// come, and it is yet to go, given back busy or with no neighbour or
  /// waiting for a node, or [fetchAnswerWait] has not passed since the
  /// node took it. Stored with the queue, so it is still waited for after
  /// a restart.
  OutFetch? get fetchWaiting {
    final o = file.outbox.whereType<OutFetch>().lastOrNull;
    if (o == null || o.answered) return null;
    if (o.noWay || o.state == OutState.refused) return null;
    return fetchWaitOver(o) ? null : o;
  }

  /// Wakes the listeners as a fetch's wait for its answer ends, when it is
  /// no longer [fetchWaiting].
  Timer? _fetchOver;

  void _fetchOverWhenDue() {
    _fetchOver?.cancel();
    final t = session.now();
    DateTime? first;
    for (final o in file.outbox.whereType<OutFetch>()) {
      if (o.answered) continue;
      final end = fetchWaitEnd(o);
      if (end == null) continue;
      if (end.isAfter(t) && (first == null || end.isBefore(first))) {
        first = end;
      }
    }
    if (first == null) return;
    _fetchOver = Timer(first.difference(t), () {
      session.changed();
      _fetchOverWhenDue();
    });
  }

  /// The newest fetch the node has not taken: queued, being written, or
  /// given back to go again by itself. The app holds at most one (spec
  /// "Mailbox", When the app fetches).
  OutFetch? get fetchUntaken =>
      file.outbox.whereType<OutFetch>().where(_untaken).lastOrNull;

  static bool _untaken(OutFetch o) =>
      o.state == OutState.queued ||
      o.state == OutState.writing ||
      o.state == OutState.givenBack;

  /// Drops the fetches that `keep` does not keep, as none of their
  /// replies opens any more; one the node has not taken stays.
  Future<void> dropFetches(bool Function(OutFetch) keep) async {
    final old = [
      for (final o in file.outbox.whereType<OutFetch>())
        if (!keep(o) && !_untaken(o)) o,
    ];
    if (old.isEmpty) return;
    file.outbox.removeWhere(old.contains);
    session.changed();
    await file.save(dropped: old);
  }

  /// Seconds left of the wait for [fetchWaiting]'s answer; null while
  /// the node has not taken it.
  int? fetchWaitLeftS(OutFetch o) {
    final end = fetchWaitEnd(o);
    if (end == null) return null;
    final left = end.difference(session.now());
    return left.isNegative ? 0 : (left.inMilliseconds + 999) ~/ 1000;
  }

  /// A reply of the fetch of `round` came: the fetch is answered.
  Future<void> fetchAnswered(int round) async {
    final o = file.outbox
        .whereType<OutFetch>()
        .where((o) => o.sent == round)
        .firstOrNull;
    if (o == null) {
      session.note('Fetch $round: answered, a round not in the queue');
      return;
    }
    if (o.answered) {
      session.changed();
      return;
    }
    o.answered = true;
    session.changed();
    await file.save(out: [o]);
  }

  Future<void> drop(Outgoing o) async {
    if (o.state == OutState.writing) return;
    file.outbox.remove(o);
    session.changed();
    await file.save(dropped: [o]);
  }

  /// Sends the text whose parts are `parts` again, when it waits for the
  /// person and may be sent again ([mayResend]): the parts not arrived,
  /// each replaced by the one `make` seals for it, in its place in the
  /// queue. The old parts leave the queue at once, before anything waits,
  /// so none of them is offered to the node again and a second ask finds
  /// nothing; they come back if `make` fails. The parts sent, none if it
  /// was not sent again.
  Future<List<OutText>> sendAgain(
    List<OutText> parts,
    Future<List<OutText>> Function(List<OutText> old) make,
  ) async {
    if (!mayResend(parts) || !parts.every(file.outbox.contains)) return [];
    final old = [
      for (final o in file.outbox)
        if (o is OutText && parts.contains(o) && !o.arrived) o,
    ];
    final places = [for (final o in old) file.outbox.indexOf(o)];
    file.outbox.removeWhere(old.contains);
    session.changed();
    final List<OutText> again;
    try {
      again = await make(old);
    } catch (_) {
      for (final (i, at) in places.indexed) {
        file.outbox.insert(at, old[i]);
      }
      session.changed();
      rethrow;
    }
    for (final (i, at) in places.indexed) {
      file.outbox.insert(at, again[i]);
    }
    session.changed();
    await file.save(dropped: old, out: again);
    _pump();
    return again;
  }

  /// Takes the node's Notices: each message it names is marked as the
  /// entry says, a text's attempt by attempt, an arrived one for good.
  /// The list is read whole at every link and notified, so an entry acts
  /// only the first time its kind names that ID; on a guest's link it
  /// holds every guest's, and those of other phones name nothing here.
  /// An entry for the message being written waits for the write's answer
  /// (spec "Phone link", Sending, Notices).
  void noticesCame(List<Notice> ns) {
    final told = <Outgoing>{};
    final lost = <OutText>{};
    final noWay = <Outgoing>{};
    for (final n in ns.reversed) {
      for (final o in file.outbox) {
        final own = o.id == n.msgId;
        if (own && o.state == OutState.writing) {
          _heldNotices.add(n);
          session.note(
            'Notice: ${msgIdHex(n.msgId)} ${n.kind.name} held until its '
            'write is answered',
          );
          continue;
        }
        if (!o.named(n.msgId, n.kind)) continue;
        // A write whose answer was lost was put back in the queue, and the
        // entry proves the node took it.
        if (own && o.state == OutState.queued) o.state = OutState.taken;
        switch (n.kind) {
          case NoticeKind.arrived:
            break;
          case NoticeKind.notThere:
            if (o case final OutText t) lost.add(t);
          case NoticeKind.noWay:
            noWay.add(o);
        }
        told.add(o);
        session.note('Notice: ${msgIdHex(n.msgId)} ${n.kind.name}');
      }
    }
    if (told.isEmpty) return;
    lost.where((o) => o.notFound).forEach((o) => notFound?.call(o));
    noWay.where((o) => o.noWay).forEach((o) => foundNoWay?.call(o));
    session.changed();
    unawaited(file.save(out: told));
  }

  /// Entries of Notices for the message being written, notified before
  /// the write's answer, which [_pump] takes once the answer comes.
  final List<Notice> _heldNotices = [];

  /// How long the app waits for Ready after asking for the turn before it
  /// asks again (spec "Phone link", Sending): a ban, 1.58 s, for each
  /// other of the node's [maxPhones] + 1 links, the longest the turn takes
  /// to reach it while the node takes messages.
  static const turnWait = Duration(milliseconds: maxPhones * 1580);

  /// When the app last asked for the turn on this link, by a write
  /// answered not ready.
  DateTime? _askedAt;
  Timer? _askAgain;

  Future<void> _pump() async {
    final link = session.link;
    final n = session.node;
    if (_writing || link == null || n == null || !_backRead) return;
    final o = file.outbox.where((o) => o.state == OutState.queued).firstOrNull;
    if (o == null) return;
    if (o is OutFetch && (fetchNeedless?.call(o) ?? false)) {
      file.outbox.remove(o);
      session.note('Send ${msgIdHex(o.id)}: dropped, a needless fetch');
      session.changed();
      await file.save(dropped: [o]);
      return _pump();
    }
    // Out of turn, the write asks for it, unless it asked lately.
    final ready = session.status?.ready ?? false;
    if (!ready) {
      final asked = _askedAt;
      if (asked != null && session.now().difference(asked) < turnWait) return;
    }
    _writing = true;
    o.state = OutState.writing;
    session.changed();
    var again = true;
    var seenCleared = false;
    try {
      await link.send(encodeSend(o.dst, o.payload, notify: o.notify));
      _askedAt = null;
      o.state = OutState.taken;
      if (o is OutFetch) {
        _takenAt[o] = session.now();
        _fetchOverWhenDue();
        fetchTaken?.call(o);
      }
      session.note('Send ${msgIdHex(o.id)}: taken');
      // The node's Given back for this phone is empty from this take on.
      final r = file.nodes.of(nodeName(n.id));
      seenCleared = r.givenBackSeen != null;
      r.givenBackSeen = null;
    } on AttException catch (e) {
      session.note('Send ${msgIdHex(o.id)}: $e');
      if (e.code == AttError.notReady) {
        // Not this phone's turn, which the write asked for, or Ready
        // turned false between the status read and the write; wait for
        // the node to say ready again, and read it in case that
        // notification came before this answer.
        o.state = OutState.queued;
        session.status = session.status?.copyWith(ready: false);
        again = false;
        _askedAt = session.now();
        _askAgain?.cancel();
        _askAgain = Timer(turnWait, _pump);
        unawaited(
          link.readStatus().then((s) {
            if (session.link == link) session.statusRead(s);
          }, onError: (_) {}),
        );
      } else if (e.code == AttError.unlikelyError) {
        // Not taken in time, and not taken later: no state of the node,
        // so it is written again (spec "Phone link", The service).
        o.state = OutState.queued;
      } else {
        o.state = OutState.refused;
        o.error = '$e';
      }
    } catch (e) {
      o.state = OutState.queued;
      again = false;
      // A link that ended under the write is no fault to tell of: the
      // message goes at the next.
      if (session.link == link) {
        session.tellIn((w) => w.sendFailed(said(e, w)));
      } else {
        session.note('Send ${msgIdHex(o.id)}: the link ended, $e');
      }
    } finally {
      _writing = false;
    }
    final held = _heldBack;
    _heldBack = null;
    if (held != null) {
      file.nodes.of(nodeName(n.id)).givenBackSeen = held.msgId;
      _givenBack(held);
    }
    final heldNotices = [..._heldNotices];
    _heldNotices.clear();
    session.changed();
    await file.save(out: [o], state: seenCleared || held != null);
    // Newest first, as Notices gives them.
    if (heldNotices.isNotEmpty) noticesCame(heldNotices.reversed.toList());
    if (again) _pump();
  }

  /// The link ended: what was read of its Given back and its turn was its.
  void detached() {
    givenBack = null;
    _backRead = false;
    _askedAt = null;
    _askAgain?.cancel();
  }

  void dispose() {
    _retry?.cancel();
    _fetchOver?.cancel();
    _askAgain?.cancel();
  }
}
