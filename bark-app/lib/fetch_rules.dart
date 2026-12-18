// When the app fetches its mail by itself, away from its home (spec
// "Mailbox", When the app fetches): every rule in one place, told what
// happens and asked what is due, with no timer, link or screen of its
// own, so that it is tested on a clock the test moves.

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
  final DateTime Function() now;

  FetchRules(this.now) : _homeAt = now();

  /// How long where the mail should go differs from where the latest
  /// fetch named before the app fetches; the least time out of reach
  /// that calls for one; how old the latest fetch is at a start that
  /// calls for one; and how long a place stays missing: each the delivery
  /// TTL, a choice the spec explains.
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

  /// Since when where the mail should go has differed from [_to].
  DateTime? _differs;

  /// Since when the phone has been out of reach, the part of it with no
  /// node in use, and the node it was on when last in reach.
  DateTime? _outFrom;
  Duration _outNone = Duration.zero;
  DateTime? _noneFrom;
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
  final Map<int, DateTime> _known = {};
  final Set<int> _missingDone = {};
  bool _usedDone = false;

  /// When anything last came from the home, and when the app last
  /// fetched, or ignored the quiet's call.
  DateTime _homeAt;
  DateTime? _quietFrom;

  /// The latest fetch, when its node took it, the fetches since a reply
  /// to the latest one, and when the first of them was taken.
  int? _latest;
  DateTime? _takenAt;
  int _run = 0;
  DateTime? _runAt;

  /// The live round, which the app keeps beside its latest fetch's.
  int? get live => _live;

  /// The app starts: its latest fetch's `sent`, the address that fetch
  /// named, if it can be read, whether a reply of it came and whether its
  /// node took it. The app knows nothing of the time it did not run.
  void start({
    int? latest,
    Address? to,
    bool answered = true,
    bool taken = true,
  }) {
    final t = now();
    _latest = latest;
    _to = to;
    if (latest == null) return;
    final at = timeOfSent(latest);
    _quietFrom = at;
    _started = t.difference(at) >= settle;
    if (answered) return;
    // When it was taken is not kept: its wait runs from now.
    _run = 1;
    if (taken) _takenAt = _runAt = t;
  }

  static bool _reach(NodeSeen? n) => n != null && n.position != null && n.heard;

  /// Where the mail should go while the phone uses `n`.
  static Address? _where(NodeSeen? n) {
    final p = n?.position;
    return p == null ? null : Address(p, n!.id);
  }

  /// Whether `a`, of the node `n` in use, differs from where the latest
  /// fetch named (spec "Mailbox", When the app fetches).
  bool _differsFrom(Address a, NodeSeen n) {
    final to = _to;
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
    final t = now();
    final was = _node;
    final reach = _reach(n);
    _node = n;
    // At the home, mail comes from it all the while.
    if (was != null && was.home) _homeAt = t;
    if (n != null && n.home) {
      _homeAt = t;
      if (n.paired) _homeLinked();
    } else if (_where(n) case final a?) {
      if (!_differsFrom(a, n!)) {
        _differs = null;
      } else {
        _differs ??= t;
      }
    }
    _reachChanged(was, n, reach, t);
  }

  /// A paired link to the home ends its round (spec "Mailbox", What
  /// came): mail comes through Inbox, nothing of the round is awaited, and
  /// any address after it differs.
  void _homeLinked() {
    _to = null;
    _differs = null;
    _run = 0;
    _takenAt = _runAt = null;
    _live = null;
    _liveAfresh();
    _back = _started = false;
  }

  void _reachChanged(NodeSeen? was, NodeSeen? n, bool reach, DateTime t) {
    final before = _inReach;
    _inReach = reach;
    if (reach) {
      final from = _outFrom;
      if (from != null) {
        final none = _outNone + _noneSince(t);
        // A node linked again after time apart may have stayed in the mesh
        // meanwhile, keeping what was sent on: that time counts none.
        final same = _lastIn != null && hex(_lastIn!) == hex(n!.id);
        if (t.difference(from) - (same ? none : Duration.zero) >= settle) {
          _back = true;
        }
      }
      _outFrom = _noneFrom = null;
      _outNone = Duration.zero;
      _lastIn = n!.id;
      return;
    }
    // The first word after the start says nothing of the time before.
    if (before == null) return;
    if (before) {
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

  Duration _noneSince(DateTime t) {
    final f = _noneFrom;
    return f == null ? Duration.zero : t.difference(f);
  }

  /// A fetch to the home, of `round`, named `to`, for any reason.
  void fetched(int round, Address to) {
    final t = now();
    _consume();
    _to = to;
    _latest = round;
    _quietFrom = t;
    _takenAt = null;
    _run++;
    _differs = null;
    final n = _node, a = _where(_node);
    if (n != null && a != null && !n.home && _differsFrom(a, n)) _differs = t;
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
    final t = now();
    switch (why) {
      case FetchWhy.moved:
        _differs = t;
      case FetchWhy.back || FetchWhy.started:
        _back = _started = false;
      case FetchWhy.missing:
        _missingDone.addAll(_known.keys);
      case FetchWhy.used:
        _usedDone = true;
      case FetchWhy.quiet:
        _quietFrom = t;
      case FetchWhy.retry:
        _takenAt = t;
    }
  }

  /// The node took the fetch of `round`.
  void taken(int round) {
    if (round != _latest) return;
    final t = now();
    _takenAt = t;
    _runAt ??= t;
  }

  /// A reply of `round` came: its summary, which counts `items`, or the
  /// item at `place`, `fresh` if it was new to the app.
  void reply(int round, {int? place, int? items, bool fresh = false}) {
    final t = now();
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

  /// When the place missing longest, and not yet answered for, calls for
  /// a fetch.
  DateTime? get _missingAt {
    DateTime? first;
    for (final MapEntry(key: p, value: at) in _known.entries) {
      if (_missingDone.contains(p)) continue;
      final due = at.add(settle);
      if (first == null || due.isBefore(first)) first = due;
    }
    return first;
  }

  DateTime get _quietAt {
    final f = _quietFrom;
    final from = f != null && f.isAfter(_homeAt) ? f : _homeAt;
    return from.add(quiet);
  }

  DateTime? get _retryAt {
    final at = _takenAt;
    return _run < 1 || at == null ? null : at.add(retryWait(_run));
  }

  /// Why the app fetches now, or null: nothing while linked to the home
  /// or out of reach.
  FetchWhy? due() {
    final n = _node;
    if (n == null || n.home || _inReach != true) return null;
    final t = now();
    bool past(DateTime? at) => at != null && !at.isAfter(t);
    if (past(_differs?.add(settle))) return FetchWhy.moved;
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
    return _run >= 1 && at != null && !now().isBefore(at.add(silentAfter));
  }

  /// The next time [due] or [silent] may change by the clock alone; null
  /// if none is ahead.
  DateTime? get nextAt {
    final t = now();
    DateTime? first;
    for (final at in [
      _differs?.add(settle),
      _missingAt,
      _quietAt,
      _retryAt,
      _runAt?.add(silentAfter),
    ]) {
      if (at == null || !at.isAfter(t)) continue;
      if (first == null || at.isBefore(first)) first = at;
    }
    return first;
  }
}
