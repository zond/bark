// The search's loop: it asks `decision.dart` what to do in the phone's
// situation, carries it out through the links (`links.dart`), and keeps
// what its rounds leave behind: the rounds in a row that missed the
// paired nodes or the public node in use, what the last round heard, when
// it last scanned and when a link dropped. Also a round asked for at
// once, by a wake of the phone or a public node's signal, and when
// Android should wake the phone for one.

import 'dart:async';

import 'ble_link.dart';
import 'decision.dart';
import 'fetch_rules.dart';
import 'installs.dart';
import 'nodes.dart';
import 'session.dart';

class Search {
  final Session session;
  final Installs installs;
  final DateTime Function() now;

  /// Time since the phone booted, sleep included ([AppModel.mono]).
  final Duration Function() mono;

  /// The phone's situation, with what a scan just `heard`
  /// (`Links.situation`).
  final Situation Function({List<FoundNode>? heard}) situation;

  /// The link the phone has, if any (`Links._linkNow`).
  final LinkNow? Function() link;

  /// Connects to the paired node found, by the person's path
  /// (`Links._connectFound`).
  final Future<void> Function(FoundNode) connectFound;

  /// A guest's errand at the public node found; whether the node served it
  /// (`Links._connectPublic`).
  final Future<bool> Function(FoundNode) connectPublic;

  /// Android's bonds with the nodes a round `heard`, before anything is
  /// done with them (`Links._roundBonds`).
  final Future<void> Function(Iterable<FoundNode> heard) bonds;

  /// Tells the screens that what the search says has changed
  /// (`Links.notifyListeners`).
  final void Function() changed;

  Search({
    required this.session,
    required this.installs,
    required this.now,
    required this.mono,
    required this.situation,
    required this.link,
    required this.connectFound,
    required this.connectPublic,
    required this.bonds,
    required this.changed,
  });

  /// What the phone knows of each node.
  NodeStore get nodes => session.file.nodes;

  /// Whether the search has started, which only the app on a phone does:
  /// a test starts it to drive it.
  bool get started => _started;
  bool _started = false;

  void start() => _started = true;

  /// Ends the search: no round starts, and a scan or wait under way ends.
  void stop() {
    _started = false;
    if (!_wake.isCompleted) _wake.complete();
  }

  /// The search's loop runs.
  bool _searching = false;

  /// The scan under way, which ends once it has stopped.
  Future<void>? _round;

  /// Completed to end the search's scan or wait at once.
  Completer<void> _wake = Completer<void>();

  /// What the search did when last asked ([modeOf]); a change wakes it.
  Mode _mode = Mode.idle;

  /// The search's rounds in a row that have reached none of the paired
  /// nodes, and that have missed the public node in use ([missesGuest]).
  int get missed => _missed;
  int _missed = 0;
  int get guestMissed => _guestMissed;
  int _guestMissed = 0;

  /// The public node last given up as the guest's ([Situation.left]).
  String? get left => _guestLeft;
  String? _guestLeft;

  /// When the search last started a scan, a round's or a look-around's.
  DateTime? get scannedAt => _scanned;
  DateTime? _scanned;

  /// The link the search last saw, and when the phone last lost one it
  /// held between rounds ([Situation.droppedAt]).
  LinkNow? _had;
  DateTime? get droppedAt => _dropped;
  DateTime? _dropped;

  /// What the last whole round heard.
  List<FoundNode> get lastRound => _lastRound;
  List<FoundNode> _lastRound = const [];

  /// The last failure the search noted, so that a failure every round
  /// is told once.
  String? _searchFailed;

  /// The paired nodes are out of reach: [ownGone] rounds in a row have
  /// reached none the search may use, and the phone uses public nodes as a
  /// guest meanwhile.
  bool get ownAway => nodes.usable.isNotEmpty && _missed >= ownGone;

  /// Runs the search when it should, and ends a scan or wait under way
  /// when what it does changes: a link that drops starts a round, and one
  /// that comes up ends the round's wait. Each change of what the search
  /// decides on calls this.
  void check() {
    if (!_started) return;
    final l = link();
    final had = _had;
    // An errand's link is the round's own, and its end no news.
    if (l == null && had != null && (!had.guest || had.byTap)) {
      _dropped = now();
    }
    _had = l;
    final m = modeOf(situation());
    if (m != _mode) {
      _mode = m;
      if (!_wake.isCompleted) _wake.complete();
    }
    if (m == Mode.idle || _searching) return;
    _searching = true;
    unawaited(_run());
  }

  /// The search: decides, carries the decision out, and decides again on
  /// what came of it, until there is nothing to do.
  Future<void> _run() async {
    try {
      List<FoundNode>? heard;
      while (_started) {
        if (_wake.isCompleted) _wake = Completer<void>();
        // The node of an errand this round that it did not serve.
        String? unserved;
        var s = situation(heard: heard);
        var d = decide(s);
        if (d case GiveUp(:final node)) {
          installs.giveUp(node);
          s = situation(heard: heard);
          d = decide(s);
        }
        heard = null;
        switch (d) {
          case Idle():
            // A scan cut short by a change heard too little to judge: the
            // next round comes as soon as the search runs again.
            if (s.heard != null) _scanned = null;
            return;
          case Wait(:final wait):
            _roundOver();
            await _sleep(wait);
          case Listen(:final until):
            _roundOver();
            _roundAnswers = _roundAsked;
            _roundAsked = null;
            heard = await _listenRound(until);
          case Connect(:final node):
            await connectFound(node);
          case Errand(:final node):
            final bySignal = s.signalled == node.name;
            if (bySignal) _signalErrand = (node: node.name, at: mono());
            // A signal's errand the node turns away, as it does while
            // another guest's link is up, says nothing of whether the
            // node is still of use: only an errand owed anyway counts.
            final counts = !bySignal || errandOwed(s, node.name);
            if (!await connectPublic(node) && counts) unserved = node.name;
          case MoveHome(:final node):
            session.note(
              'Heard ${node.name}, ${node.rssi ?? '?'} dBm: moving to it',
            );
            await connectFound(node);
          case GiveUp():
            throw StateError('decided to give up twice');
        }
        if (!_started) return;
        if (s.heard case final round?) _roundDone(round, s, unserved);
      }
    } finally {
      _searching = false;
      _roundOver();
      _roundAsked?.complete();
      _roundAsked = null;
    }
  }

  /// The rounds asked for ([roundNow]): those the next round to start
  /// answers, and those the round under way answers once it, and the
  /// errand or connection it went on, is done.
  Completer<void>? _roundAsked;
  Completer<void>? _roundAnswers;

  void _roundOver() {
    _roundAnswers?.complete();
    _roundAnswers = null;
  }

  /// A round as soon as the search may scan, for a wake of the phone, in
  /// which the search's timers did not run (`Mailbox.woken`); completes
  /// once it, and the errand it went on, is done, and at once when the
  /// search runs no rounds.
  Future<void> roundNow() {
    if (!_started || modeOf(situation()) != Mode.rounds) {
      return Future.value();
    }
    final c = _roundAsked ??= Completer<void>();
    // A scan under way is cut short by nothing; a wait is.
    if (_round == null && !_wake.isCompleted) _wake.complete();
    check();
    return c.future;
  }

  /// Waits `d`, or until [_wake] completes.
  Future<void> _sleep(Duration d) async {
    final t = Timer(d, () {
      if (!_wake.isCompleted) _wake.complete();
    });
    await _wake.future;
    t.cancel();
  }

  /// A scan of one round, ended early once `until` is heard well; then
  /// Android's bonds with the nodes heard ([bonds]), before anything is
  /// done with them.
  Future<List<FoundNode>> _listenRound(String? until) async {
    _scanned = now();
    final round = _listen(
      until == null ? null : (n) => n.name == until && n.usable,
    );
    _round = round;
    final heard = await round;
    _round = null;
    await bonds(heard.values);
    return heard.values.toList();
  }

  /// What the round that heard `heard`, decided on in `s`, leaves behind:
  /// a miss of the paired nodes where it left the phone on none of them
  /// ([countsMiss]), and a miss of the public node in use, which [ownGone]
  /// in a row give up: not heard so that it could be chosen
  /// ([missesGuest]), or its errand, `unserved` there, not served, as by a
  /// node that advertises and never takes the link, or has another guest;
  /// an errand only a signal started is not counted ([_run]).
  void _roundDone(List<FoundNode> heard, Situation s, String? unserved) {
    _lastRound = heard;
    final missed = missesGuest(s) || (unserved != null && unserved == s.guest);
    // An errand of this round may have taken another node already.
    if (nodes.guest != s.guest || !missed) {
      _guestMissed = 0;
    } else if (++_guestMissed >= ownGone) {
      session.note('Not reached ${s.guest} in $ownGone rounds: out of reach');
      _guestLeft = s.guest;
      nodes.guest = null;
      _guestMissed = 0;
    }
    if (!countsMiss(s) || (session.connected && !session.guest)) return;
    _missed++;
    if (_missed == ownGone) {
      session.note(
        'Not reached ${s.own.join(', ')} in $ownGone rounds: out of reach, '
        'using public nodes as a guest',
      );
    }
    changed();
  }

  Future<Map<String, FoundNode>> _listen(
    bool Function(FoundNode)? until,
  ) async {
    try {
      final heard = await listen(until: until, stop: _wake.future);
      for (final n in heard.values) {
        nodes.heard(n, now());
      }
      _searchFailed = null;
      // Which nodes are in reach moved (`Links.heardLately`).
      changed();
      return heard;
    } catch (e) {
      final f = 'Looking for nodes failed: $e';
      if (f != _searchFailed) session.note(f);
      _searchFailed = f;
      return const {};
    }
  }

  /// The phone reached a node of its own, or gave one up: the rounds
  /// that missed the paired nodes, and the public node used meanwhile,
  /// bear on what comes next no more.
  void afresh() {
    if (ownAway) session.note('Back on a paired node');
    _missed = 0;
    _guestMissed = 0;
    _guestLeft = null;
    nodes.guest = null;
  }

  /// An errand made its node the one used as a guest: the node given up
  /// before bears on what comes next no more.
  void errandLinked() => _guestLeft = null;

  /// Ends the search's scan and waits until it has stopped, so that a
  /// scan or connect of the person's does not meet it.
  Future<void> endScan() async {
    if (!_wake.isCompleted) _wake.complete();
    await _round;
  }

  /// How long after an errand a signal started a public node's signal
  /// is passed over, whatever came of the errand: the 30 s a guest's link
  /// lasts (spec "Phone link", Public nodes, The guests' bits). A bit
  /// stays up 60 s after what raised it, and Android reports it about
  /// once a second: without the pause the phone would link again at once
  /// for what it has just read, or again and again to a node that turns
  /// it away.
  static const signalQuiet = Duration(seconds: 30);

  /// The node signalled while its errand is due for it.
  String? get signalled => _signalled;
  String? _signalled;

  /// The node of the last errand a signal started, and when it began, on
  /// the boot clock.
  ({String node, Duration at})? _signalErrand;

  /// `node`, the public node the phone uses as a guest, signalled that
  /// something came for the person, with no link up or being made
  /// (`Links.signalled`): an errand there at once, unless one a signal
  /// started there began within [signalQuiet]. Completes once the errand
  /// is done, which the caller holds the phone awake for.
  Future<void> signal(String node) async {
    if (_signalled != null) return;
    final last = _signalErrand;
    if (last != null && last.node == node && mono() - last.at < signalQuiet) {
      return;
    }
    session.note('Signal from $node');
    _signalled = node;
    try {
      await roundNow();
    } finally {
      _signalled = null;
    }
  }

  /// Since when the phone has looked without a wake, and the step of the
  /// wait reached while no node is in use.
  ({Duration from, int step})? _look;

  /// When Android should wake the phone for a round of the search
  /// (`Mailbox.woken`), on [mono], while it `scans` with no link up: with
  /// no standing link no node tells the phone of its mail, and with the
  /// screen off the search's timers do not run. Every [FetchRules.settle],
  /// the fetch rules' own step, while a public node is in use between
  /// errands (`inUse`, `Links.guestHere`), so that its inbox is read and a
  /// fetch due goes within it; Android in Doze delivers an app's inexact
  /// alarm at most once in each of its maintenance windows, minutes apart
  /// (`bark-app/README.md`, "Notifications and the background link").
  /// With none in use, by the steps of [FetchRules.retryWait], each wake
  /// that finds none taking the next, as a phone out of reach would scan
  /// for nothing.
  Duration? lookAt({required bool scans, required bool inUse}) {
    if (!scans) {
      _look = null;
      return null;
    }
    final t = mono();
    Duration wait(int step) =>
        inUse ? FetchRules.settle : FetchRules.retryWait(step);
    var l = _look ??= (from: t, step: 1);
    if (l.from + wait(l.step) <= t) {
      l = _look = (from: t, step: inUse ? 1 : l.step + 1);
    }
    return l.from + wait(l.step);
  }
}
