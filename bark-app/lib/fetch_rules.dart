// When the app fetches its mail by itself, away from its home (spec
// "Mailbox", When the app fetches): every rule in one place, told what
// happens and asked what is due, with no timer, link or screen of its
// own, so that it is tested on a clock the test moves. Its waits run on
// a monotonic clock, so that a wall clock set back or on moves none; the
// wall clock only dates the latest fetch's `sent` at a start.

import 'dart:typed_data';

import 'package:latlong2/latlong.dart';

import 'app_layer.dart';
import 'link.dart';
import 'sending.dart';

/// The node the phone uses, as its last Status said: its ID, the position
/// of its address or none (Status bit 5), whether it is sleepy, whether it
/// hears a live neighbour (`heard` above 0), whether it is the person's
/// home, and whether the link is a paired phone's rather than a guest's.
typedef NodeSeen = ({
  Uint8List id,
  Position? position,
  bool sleepy,
  bool heard,
  bool home,
  bool paired,
});

/// Why the app fetches, a row each of the spec's table, and the retry.
enum FetchWhy { moved, back, started, missing, used, quiet, retry }

class FetchRules {
  /// The wall clock, and a monotonic one: time since any fixed moment.
  final DateTime Function() wall;
  final Duration Function() mono;

  FetchRules({required this.wall, required this.mono}) : _homeAt = mono();

  /// The least time out of reach that calls for a fetch: the delivery
  /// TTL, 600 s, the least time the network keeps what it holds for a
  /// node. The same 10 minutes, as choices the spec's table explains: how
  /// long where the mail should go differs from where the latest fetch
  /// named, how old the latest fetch is at a start, and how long a place
  /// stays missing, before a fetch.
  static const settle = Duration(minutes: 10);

  /// The live round's places that, come, call for the next fetch.
  static const used = 24;

  /// The longest the app goes without a word from the home.
  static const quiet = Duration(hours: 6);

  /// How far a relay moves before its address counts as another: the
  /// carried radius less the allowance (spec "Position").
  static const movedM = 200.0;

  /// How long after the first fetch of an unanswered run the person is
  /// told: the bound on the way there and back.
  static const silentAfter = Sending.fetchAnswerWait;

  /// The wait after the latest fetch's take before the next, the `n`th
  /// fetch of an unanswered run having been the latest.
  static Duration retryWait(int n) => switch (n) {
    <= 1 => const Duration(minutes: 10),
    2 => const Duration(minutes: 20),
    3 => const Duration(minutes: 40),
    _ => const Duration(hours: 1),
  };

  /// The node in use, and whether the phone was in reach at the last
  /// word of it; null before the first.
  NodeSeen? _node;
  bool? _inReach;

  /// The address the latest fetch named; null when every address
  /// differs: no fetch sent, or a paired link to the home since.
  Address? _to;

  /// Where the mail should go at the start of the current rest, and since
  /// when it has not changed: each change starts the rest anew.
  Address? _rest;
  Duration? _restAt;

  /// Since when the phone has been out of reach, the part of it with no
  /// node in use, and the node it was on when last in reach.
  Duration? _outFrom;
  Duration _outNone = Duration.zero;
  Duration? _noneFrom;
  Uint8List? _lastIn;

  /// Back in reach after long enough out of it; started with an old
  /// latest fetch.
  bool _back = false;
  bool _started = false;

  /// The live round: the newest under which a reply came; the places of
  /// it that came; whether any of its items was new to the app; when each
  /// place not come was known to be used; the places a fetch has already
  /// answered for; and whether its places' count has called for a fetch.
  int? _live;
  int _came = 0;
  bool _fresh = false;
  final Map<int, Duration> _known = {};
  final Set<int> _missingDone = {};
  bool _usedDone = false;

  /// When anything last came from the home: the six hours count from it
  /// alone. When the app last fetched, or ignored the six hours' call:
  /// one at or after their end answers it, or it would call again at
  /// once, the home having said nothing since.
  Duration _homeAt;
  Duration? _quietBy;

  /// The latest fetch, when its node took it, the fetches since a reply
  /// to the latest one, and when the first of them was taken. The app
  /// keeps the latest fetch's round (`Me.rounds`), which is the truth
  /// across starts; this copy, set from it at the start and by each
  /// [fetched], is what replies and takes are compared with. `Sending`
  /// keeps the take's time too, for the wait shown for one fetch; this
  /// one is on the monotonic clock.
  int? _latest;
  Duration? _takenAt;
  int _run = 0;
  Duration? _runAt;

  /// The live round, whose places the app keeps beside its latest
  /// fetch's; none after a link to the home ends the round.
  int? get live => _live;

  /// The app starts: its latest fetch's `sent`, the address that fetch
  /// named, if it can be read, whether a reply of it came, whether its
  /// node took it, and the live round kept. The app knows nothing of the
  /// time it did not run: an unanswered fetch's run, and its waits, begin
  /// now.
  void start({
    int? latest,
    Address? to,
    bool answered = true,
    bool taken = true,
    int? live,
  }) {
    final t = mono();
    _latest = latest;
    _to = to;
    _live = live;
    if (latest == null) return;
    // A `sent` ahead of the wall clock, set back since, counts as now.
    final age = wall().difference(timeOfSent(latest));
    _started = age >= settle;
    if (answered) return;
    _run = 1;
    if (taken) _takenAt = _runAt = t;
  }

  static bool _reach(NodeSeen? n) => n != null && n.position != null && n.heard;

  /// Where the mail should go while the phone uses `n`.
  static Address? _where(NodeSeen? n) {
    final p = n?.position;
    return p == null ? null : Address(p, n!.id);
  }

  /// Whether `a`, of the node `n` in use, differs from `to` (spec
  /// "Mailbox", When the app fetches): the address rule's test, all of it
  /// here. A null `to`, as with no fetch sent, differs from any.
  static bool _differs(Address? to, Address a, NodeSeen n) {
    if (to == null || hex(to.id) != hex(a.id)) return true;
    if (n.sleepy) return to.pos != a.pos;
    return const Distance().as(
          LengthUnit.Meter,
          LatLng(to.pos.latDeg, to.pos.lonDeg),
          LatLng(a.pos.latDeg, a.pos.lonDeg),
        ) >
        movedM;
  }

  /// The phone uses `n` now, or none.
  void uses(NodeSeen? n) {
    final t = mono();
    final was = _node;
    final reach = _reach(n);
    _node = n;
    // At the home, mail comes from it all the while.
    if (was != null && was.home) _homeAt = t;
    if (n != null && n.home) {
      _homeAt = t;
      if (n.paired) _homeLinked();
    } else if (_where(n) case final a?) {
      // A relay's drift is measured from where the rest began.
      if (_restAt == null || _differs(_rest, a, n!)) {
        _rest = a;
        _restAt = t;
      }
    }
    _reachChanged(was, n, reach, t);
  }

  /// A paired link to the home ends its round (spec "Mailbox", What
  /// came): mail comes through Inbox, nothing of the round is awaited, and
  /// any address after it differs.
  void _homeLinked() {
    _to = null;
    _rest = _restAt = null;
    _run = 0;
    _takenAt = _runAt = null;
    _live = null;
    _liveAfresh();
    _back = _started = false;
  }

  void _reachChanged(NodeSeen? was, NodeSeen? n, bool reach, Duration t) {
    final before = _inReach;
    _inReach = reach;
    if (reach) {
      final from = _outFrom;
      if (from != null) {
        final none = _outNone + _noneSince(t);
        // A node linked again after time apart may have stayed in the mesh
        // meanwhile, keeping what was sent on: that time counts none.
        final same = _lastIn != null && hex(_lastIn!) == hex(n!.id);
        if (t - from - (same ? none : Duration.zero) >= settle) {
          _back = true;
        }
      }
      _outFrom = _noneFrom = null;
      _outNone = Duration.zero;
      _lastIn = n!.id;
      return;
    }
    // Out of reach at the first word after the start: the time counts
    // from then, as the app knows nothing of the time before.
    if (before ?? true) {
      _outFrom = t;
      _outNone = Duration.zero;
      _noneFrom = n == null ? t : null;
      return;
    }
    if (was == null && n != null) {
      _outNone += _noneSince(t);
      _noneFrom = null;
    } else if (was != null && n == null) {
      _noneFrom = t;
    }
  }

  Duration _noneSince(Duration t) {
    final f = _noneFrom;
    return f == null ? Duration.zero : t - f;
  }

  /// A fetch to the home, of `round`, named `to`, for any reason.
  void fetched(int round, Address to) {
    final t = mono();
    _consume();
    _to = to;
    _latest = round;
    _quietBy = t;
    _takenAt = null;
    _run++;
  }

  /// What a fetch answers for: the reasons that called for it, and the
  /// places it will bring again.
  void _consume() {
    _back = _started = false;
    _missingDone.addAll(_known.keys);
    _usedDone = true;
  }

  /// The reason `why` came while a fetch waits for its node: it is
  /// ignored, and comes again only as it would after a fetch.
  void ignore(FetchWhy why) {
    final t = mono();
    switch (why) {
      case FetchWhy.moved:
        if (_restAt != null) _restAt = t;
      case FetchWhy.back || FetchWhy.started:
        _back = _started = false;
      case FetchWhy.missing:
        _missingDone.addAll(_known.keys);
      case FetchWhy.used:
        _usedDone = true;
      case FetchWhy.quiet:
        _quietBy = t;
      case FetchWhy.retry:
        _takenAt = t;
    }
  }

  /// The node took the fetch of `round`.
  void taken(int round) {
    if (round != _latest) return;
    final t = mono();
    _takenAt = t;
    _runAt ??= t;
  }

  /// A reply of `round` came: its summary, which counts `items`, or the
  /// item at `place`, `fresh` if it was new to the app.
  void reply(int round, {int? place, int? items, bool fresh = false}) {
    final t = mono();
    _homeAt = t;
    if (round == _latest) {
      _run = 0;
      _takenAt = _runAt = null;
    }
    final live = _live;
    if (live != null && round < live) return;
    if (live != round) {
      _live = round;
      _liveAfresh();
    }
    if (items != null) {
      for (var p = 1; p <= items; p++) {
        if (!_has(p)) _known.putIfAbsent(p, () => t);
      }
    }
    if (place != null && place >= 1) {
      _came |= 1 << (place - 1);
      _known.remove(place);
      if (fresh) _fresh = true;
      for (var p = 1; p < place; p++) {
        if (!_has(p)) _known.putIfAbsent(p, () => t);
      }
    }
  }

  bool _has(int place) => _came & (1 << (place - 1)) != 0;

  void _liveAfresh() {
    _came = 0;
    _fresh = false;
    _known.clear();
    _missingDone.clear();
    _usedDone = false;
  }

  static int _count(int x) {
    var n = 0;
    for (; x != 0; x &= x - 1) {
      n++;
    }
    return n;
  }

  /// When where the mail should go will have rested 10 minutes, if it
  /// differs from where the latest fetch named.
  Duration? get _movedAt {
    final at = _restAt, rest = _rest, n = _node;
    if (at == null || rest == null || n == null) return null;
    return _differs(_to, rest, n) ? at + settle : null;
  }

  /// When the place missing longest, and not yet answered for, calls for
  /// a fetch.
  Duration? get _missingAt {
    Duration? first;
    for (final MapEntry(key: p, value: at) in _known.entries) {
      if (_missingDone.contains(p)) continue;
      final due = at + settle;
      if (first == null || due < first) first = due;
    }
    return first;
  }

  /// When six hours of nothing from the home end, unless a fetch, or an
  /// ignore of their call, came since.
  Duration? get _quietAt {
    final at = _homeAt + quiet;
    final by = _quietBy;
    return by != null && by >= at ? null : at;
  }

  Duration? get _retryAt {
    final at = _takenAt;
    return _run < 1 || at == null ? null : at + retryWait(_run);
  }

  /// Why the app fetches now, or null: nothing while linked to the home
  /// or out of reach.
  FetchWhy? due() {
    final n = _node;
    if (n == null || n.home || _inReach != true) return null;
    final t = mono();
    bool past(Duration? at) => at != null && at <= t;
    if (past(_movedAt)) return FetchWhy.moved;
    if (_back) return FetchWhy.back;
    if (_started) return FetchWhy.started;
    if (past(_missingAt)) return FetchWhy.missing;
    if (!_usedDone && _fresh && _count(_came) >= used) return FetchWhy.used;
    if (past(_quietAt)) return FetchWhy.quiet;
    if (past(_retryAt)) return FetchWhy.retry;
    return null;
  }

  /// The home has not answered for [silentAfter] since the first fetch of
  /// an unanswered run.
  bool get silent {
    final at = _runAt;
    return _run >= 1 && at != null && mono() >= at + silentAfter;
  }

  /// The next time, on the monotonic clock, [due] or [silent] may change
  /// by the clock alone; null if none is ahead.
  Duration? get nextAt {
    final t = mono();
    final run = _runAt;
    Duration? first;
    for (final at in [
      _movedAt,
      _missingAt,
      _quietAt,
      _retryAt,
      run == null ? null : run + silentAfter,
    ]) {
      if (at == null || at <= t) continue;
      if (first == null || at < first) first = at;
    }
    return first;
  }
}
