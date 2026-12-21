// Leaving the person's home before (spec "Mailbox", What came, The
// owner's commands): the app fetches the mail it keeps, then tells it to
// forget the person, by itself; and takes up again a leave that was not
// answered when the phone is next on that node.

import 'dart:async';

import 'package:sodium/sodium.dart';

import 'app_layer.dart';
import 'link.dart';
import 'me.dart';
import 'messenger.dart';
import 'sending.dart';
import 'session.dart';

class OldHome {
  final Sodium sodium;
  final Session session;
  final Me me;
  final Messenger messenger;
  final DateTime Function() now;

  OldHome({
    required this.sodium,
    required this.session,
    required this.me,
    required this.messenger,
    required this.now,
  }) {
    session.addListener(_sessionChanged);
  }

  void _sessionChanged() {
    _leftHere();
    // Leaving a home waits for a node with a place for the answers.
    _leaveNow();
  }

  void dispose() {
    session.removeListener(_sessionChanged);
    _leaveTimer?.cancel();
  }

  /// Leaves the person's home, which is about to change: the app fetches
  /// the mail it keeps and then tells it to forget the person, by itself
  /// ([_leaveStep]). Whether there was one.
  Future<bool> leave() async {
    final h = me.home;
    if (h == null) return false;
    final was = me.leaving;
    if (was != null) {
      session.note('Leaving: ${nodeName(was.home.id)} given up for another');
      await me.addLeft(LeftHome(was.home, was.key));
    }
    await me.setLeaving(Leaving(h, me.mailboxKey.extractBytes()));
    session.note('Leaving: ${nodeName(h.id)}');
    unawaited(_leaveStep());
    return true;
  }

  /// The step of leaving under way, one at a time.
  Future<void>? _leaving;

  /// Rounds in a row, each waited out, that took nothing, after which the
  /// app gives up fetching from the home it leaves (spec "Mailbox", What
  /// came; roadmap D296).
  static const leaveAfterQuiet = 2;

  /// Takes the next step of leaving the old home, once the phone is on a
  /// node with a place for the answers: a fetch, again while the home
  /// keeps more than a batch once every item of the last has come, or
  /// once the last's wait is over, until [leaveAfterQuiet] rounds in a row
  /// took nothing; then the leave. The leave's answer may be lost, and a
  /// leave asked again is not answered, as the home no longer holds the
  /// key, so it is sent once and the old home forgotten when its answer
  /// comes or its wait is over.
  Future<void> _leaveStep() => _leaving ??= _stepLeaving().whenComplete(() {
    _leaving = null;
    _leftHere();
    _leaveLater();
  });

  /// On a home left whose leave was not answered, takes the leave up
  /// again if the node, read afresh, still holds the key, once no other
  /// leave is under way: the home was off or out of reach when the person
  /// left. A node that no longer holds the key, or is the home again, is
  /// forgotten as left; one whose flash fails is not, as it reads as no
  /// home while it keeps the key (spec "Phone link", Home). Once a
  /// connection: a node that holds the key and does not answer a leave on
  /// its own link is not asked over and over.
  void _leftHere() {
    final n = session.node;
    if (n == null || !session.connected) {
      _takenUp = false;
      return;
    }
    if (_readingLeft || _takenUp) return;
    final l = me.leftAt(n.id);
    if (l == null || me.leaving != null) return;
    _readingLeft = true;
    unawaited(
      _takeUp(l)
          .whenComplete(() => _readingLeft = false)
          .catchError((Object e) {
            session.note('Leaving: $e');
          }),
    );
  }

  /// The node linked is being read for a home left ([_takeUp]); a leave
  /// was taken up on it in this connection.
  bool _readingLeft = false;
  bool _takenUp = false;

  Future<void> _takeUp(LeftHome l) async {
    final link = session.link;
    final h = await session.admin.readHomeAgain();
    if (h == null || link == null || me.leaving != null) return;
    if (!h.mine && (await session.admin.readNode(link)).flashFails) return;
    final holds = h.mine && !messenger.isHome(l.home.id);
    await me.dropLeft(l.home.id);
    if (!holds) return;
    _takenUp = true;
    session.note('Leaving: ${nodeName(l.home.id)} still holds the key');
    await me.setLeaving(Leaving(l.home, l.key));
    unawaited(_leaveStep());
  }

  /// Wakes the leave once the wait of its fetch or of the leave is over.
  Timer? _leaveTimer;

  /// Takes the next step of leaving, if there is one to take now.
  void _leaveNow() {
    if (me.leaving != null) unawaited(_leaveStep());
  }

  /// Takes the next step once the wait of the step under way is over; a
  /// wait already over waits for the phone to be on a node instead.
  void _leaveLater() {
    _leaveTimer?.cancel();
    final l = me.leaving;
    final at = l?.leaveAt ?? l?.at;
    if (at == null) return;
    final wait = at.add(Sending.fetchAnswerWait).difference(now());
    if (wait > Duration.zero) _leaveTimer = Timer(wait, _leaveNow);
  }

  Future<void> _stepLeaving() async {
    final l = me.leaving;
    if (l == null) return;
    final t = now();
    bool over(DateTime? at) =>
        at != null && t.difference(at) >= Sending.fetchAnswerWait;
    if (l.leaveRound != null) {
      if (!over(l.leaveAt)) return;
      session.note('Leaving: ${nodeName(l.home.id)} did not answer the leave');
      // On the node itself it is not taken up again in this connection.
      final n = session.node;
      if (n != null && hex(n.id) == hex(l.home.id)) _takenUp = true;
      await me.addLeft(LeftHome(l.home, l.key));
      await me.setLeaving(null);
      return;
    }
    final here = session.connected ? session.address : null;
    if (here == null) return;
    final got = l.items != null && l.got >= l.items!;
    if (!got && l.round != null && !over(l.at)) return;
    // A round waited out that took nothing is quiet; the second in a row
    // ends the fetches, as the first may have been lost whole on the air.
    final quiet = !got && l.round != null && l.places == 0 ? l.quiet + 1 : 0;
    final fetch =
        l.round == null || (got ? l.remaining > 0 : quiet < leaveAfterQuiet);
    final key = SecureKey.fromList(sodium, l.key);
    try {
      if (fetch) {
        l.round = await messenger.fetchFrom(l.home, key, here);
        l.at = t;
        l.items = null;
        l.places = 0;
        l.quiet = quiet;
      } else {
        l.leaveRound = await messenger.fetchFrom(
          l.home,
          key,
          here,
          command: const LeaveCommand(),
        );
        l.leaveAt = t;
      }
    } finally {
      key.dispose();
    }
    session.note(
      'Leaving: ${fetch ? 'a fetch' : 'the leave'} to ${nodeName(l.home.id)}',
    );
    await me.leavingChanged();
  }

  /// A summary of the fetch of `round` came: if it is of the home being
  /// left, what is done with it; null for any other round.
  Future<void>? answered(int round, RoundSummary s) {
    final l = me.leaving;
    if (l == null || (round != l.round && round != l.leaveRound)) return null;
    return _leavingAnswered(l, round, s);
  }

  Future<void> _leavingAnswered(Leaving l, int round, RoundSummary s) async {
    // A home that says it was removed has forgotten the person already.
    if (round == l.leaveRound || s.outcome == Outcome.removed) {
      session.note('Leaving: ${nodeName(l.home.id)} forgot the person');
      await me.setLeaving(null);
      return;
    }
    l.items = s.items;
    l.remaining = s.remaining;
    await me.leavingChanged();
    unawaited(_leaveStep());
  }

  /// An item of the fetch of `round` was taken: if it is one more of the
  /// home being left, the next step may be due. Whether it was.
  bool itemCame(int round) {
    final l = me.leaving;
    if (l == null || round != l.round) return false;
    unawaited(_leaveStep());
    return true;
  }
}
