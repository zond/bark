// The fetches from the person's home (spec "Mailbox", When the app
// fetches): by themselves, as the rules say (`fetch_rules.dart`), with
// their timer and Android's wake; on the person's word, Check now; and
// what the person asks of a home, a home named or the owner's command,
// sent from the node the phone is on or the next. The home itself is
// `home.dart`'s, the owner's commands `owner.dart`'s.

import 'dart:async';

import 'package:flutter/foundation.dart';

import 'app_layer.dart';
import 'fetch_rules.dart';
import 'l10n.dart';
import 'link.dart';
import 'me.dart';
import 'messenger.dart';
import 'nodes.dart';
import 'outgoing.dart';
import 'session.dart';

/// A fetch the person wants: what they asked of a home, or Check now.
/// With neither, the rules say whether one is due.
sealed class _Want {
  const _Want();
}

/// What the person asked of `home`: `command` to their home, or none for
/// a home they named; made by the identity `identity`. It fetches the
/// mail too.
final class _Ask extends _Want {
  final String identity;
  final Address home;
  final Command? command;
  final String? about;
  const _Ask(this.identity, this.home, this.command, this.about);
}

/// Check now: `queued` to go as soon as a node may take it, kept across
/// starts ([Me.fetchQueued]); else pressed with one linked.
final class _Check extends _Want {
  final bool queued;
  const _Check({required this.queued});
}

class Mailbox extends ChangeNotifier {
  final Session session;
  final Me me;
  final Messenger messenger;
  final DateTime Function() now;

  /// A monotonic clock, on which the fetch rules count their waits.
  final Duration Function() mono;

  /// Asks Android to wake the phone this long from now, or not at all for
  /// null: with the screen off no timer of the app's runs ([woken]).
  final void Function(Duration? after) wakeIn;

  /// The public node the phone uses as a guest, once an errand has read
  /// it (`Links.guestHere`).
  final NodeRecord? Function() guestHere;

  /// Runs a round of the search now and waits for its errand
  /// (`Search.roundNow`).
  final Future<void> Function() roundNow;

  /// When Android should wake the phone for a round of the search, on
  /// [mono], or null (`Links.lookAt`).
  final Duration? Function() lookAt;

  Mailbox({
    required this.session,
    required this.me,
    required this.messenger,
    required this.now,
    required this.mono,
    this.wakeIn = _noWake,
    required this.guestHere,
    required this.roundNow,
    required this.lookAt,
  }) {
    messenger.fetchNoWay = _fetchNoWay;
    session.sending
      ..fetchTaken = _fetchTaken
      ..fetchNeedless = _fetchNeedless;
    session.addListener(fetchWhenDue);
  }

  @override
  void dispose() {
    session.removeListener(fetchWhenDue);
    _rulesTimer?.cancel();
    super.dispose();
  }

  /// What to tell the person once, on the screen in front: the answer to
  /// Check now or to a command. A fetch the app makes by itself says
  /// nothing; the mail it brings notifies as any text.
  String? news;

  /// The round of the person's latest Check now, whose answer is told.
  int? _checked;

  /// When the app fetches by itself, for the home [_rulesHome]; made
  /// afresh for another home.
  FetchRules? _rules;
  String? _rulesHome;
  Timer? _rulesTimer;

  /// The app has loaded what it keeps: the rules may start; and they
  /// have, so that a home set later is not taken for a start.
  bool _loaded = false;
  bool _begun = false;

  /// The node the phone uses, as its last Status said, which a guest
  /// keeps between its errands.
  NodeSeen? _seen;

  /// The home has not answered the fetches of a run for their bound.
  bool _silent = false;

  /// The app has loaded what it keeps: the rules start from its latest
  /// fetch.
  void started() {
    _loaded = true;
    fetchWhenDue();
  }

  /// The rules for the home as it is now, started from the latest fetch
  /// to it: at the app's start as the spec says of a start, and for a
  /// home changed while the app runs as the fetch it is.
  FetchRules? _rulesNow() {
    final h = me.home;
    final at = h == null ? null : hex(h.id);
    if (at == _rulesHome && _rules != null) return _rules;
    final start = !_begun;
    _begun = true;
    _rulesHome = at;
    final r = _rules = h == null ? null : FetchRules(wall: now, mono: mono);
    if (r == null || h == null) return r;
    final latest = me.rounds.firstOrNull;
    final o = latest == null
        ? null
        : session.file.outbox
              .whereType<OutFetch>()
              .where((o) => o.sent == latest && hex(o.dst.id) == at)
              .lastOrNull;
    if (o == null) return r;
    final to = messenger.fetchedTo(o);
    final taken = session.sending.fetchUntaken != o;
    if (start) {
      r.start(
        latest: o.sent,
        to: to,
        answered: o.answered,
        taken: taken,
        live: messenger.answeredRound,
      );
    } else if (to != null) {
      r.fetched(o.sent, to);
      if (taken) r.taken(o.sent);
      if (o.answered) r.reply(o.sent);
    }
    return r;
  }

  /// The node the phone uses: the one linked, once its Status is read;
  /// between a guest's errands the errand's node, while the search keeps
  /// it in use ([guestHere]); else none.
  NodeSeen? get _inUse {
    if (session.connected) {
      final n = session.node, s = session.status;
      if (n == null || s == null) return _seen = null;
      return _seen = (
        id: n.id,
        position: s.address,
        sleepy: s.sleepy,
        heard: s.heard > 0,
        home: messenger.isHome(n.id),
        paired: !session.guest,
      );
    }
    final s = _seen, g = guestHere();
    if (s != null && !s.paired && g != null && g.name == nodeName(s.id)) {
      return s;
    }
    return null;
  }

  /// Tells the rules what the phone uses now, fetches if they call for it,
  /// and wakes again when they may next.
  void fetchWhenDue() {
    if (!_loaded) return;
    final r = _rulesNow();
    _rulesTimer?.cancel();
    r?.uses(_inUse);
    _setSilent(r?.silent ?? false);
    unawaited(sendFetch());
    final at = r?.nextAt;
    if (at != null) _rulesTimer = Timer(at - mono(), fetchWhenDue);
    // Android wakes the phone at the same time, while there is anything
    // to wake for: a home, away from it; or sooner, for a look round.
    var wake = at != null && !atHome && !guestAtHome ? at : null;
    final look = lookAt();
    if (look != null && (wake == null || look < wake)) wake = look;
    if (wake != _wakeAt) {
      _wakeAt = wake;
      wakeIn(wake == null ? null : wake - mono());
    }
  }

  static void _noWake(Duration? after) {}

  /// When Android is asked to wake the phone, on [mono].
  Duration? _wakeAt;

  /// Android woke the phone for the rules or a look round: the rules are
  /// asked, which arms the next wake; with no link a round of the search
  /// runs; and the phone is kept awake until a fetch they call for has
  /// been written to the node, or there is none.
  Future<void> woken() async {
    // This wake is spent.
    _wakeAt = null;
    fetchWhenDue();
    // With no link, a round and its errand read the node's inbox and send
    // a fetch due: the search's timers did not run while the phone slept.
    if (!session.connected) await roundNow();
    await (_sending ?? Future<void>.value());
    bool writing() {
      final s = session.sending.fetchUntaken?.state;
      return session.connected &&
          (s == OutState.queued || s == OutState.writing);
    }

    while (writing()) {
      final c = Completer<void>();
      void done() {
        if (!c.isCompleted) c.complete();
      }

      session.addListener(done);
      await c.future;
      session.removeListener(done);
    }
  }

  void _setSilent(bool s) {
    if (_silent == s) return;
    _silent = s;
    notifyListeners();
  }

  /// A fetch to the home was taken by its node.
  void _fetchTaken(OutFetch o) {
    if (!messenger.isHome(o.dst.id)) return;
    _rules?.taken(o.sent);
    fetchWhenDue();
  }

  /// A fetch the node has not taken as the phone links to its home is
  /// needless: there its mail comes through Inbox, and the link ends the
  /// round (spec "Mailbox", What came).
  bool _fetchNeedless(OutFetch o) =>
      messenger.isHome(o.dst.id) && o.command == null && atHome;

  /// A fetch a no way named: told when the person asked for it.
  void _fetchNoWay(OutFetch o) {
    if (!messenger.isHome(o.dst.id)) return;
    if (o.sent != _checked && o.command == null) return;
    news = tr.mailboxFetchNoPath;
    notifyListeners();
  }

  /// The connected node is the person's home.
  bool get atHome {
    final n = session.node;
    return n != null && messenger.isHome(n.id);
  }

  /// Check now: fetches to the node's address at once, as the person
  /// asks, beside the fetches the app makes by itself; returns what to
  /// tell the person. With no node linked it goes from the next.
  Future<String> checkNow() async {
    if (me.home == null) return tr.mailboxNoHomeNode;
    if (!session.connected) {
      await me.setFetchQueued(true);
      return tr.mailboxFetchQueued;
    }
    if (atHome || guestAtHome) return tr.mailboxAtHome;
    if (session.sending.fetchUntaken != null) return tr.mailboxStillWaiting;
    if (session.address == null) return tr.mailboxNoPlace;
    // A send under way read what was wanted before the press: the fetch it
    // makes, the app's own, brings the mail, and its answer is told, as
    // the app holds at most one.
    for (var s = _sending; s != null; s = _sending) {
      await s;
    }
    if (session.sending.fetchUntaken case final o?) {
      _checked = o.sent;
    } else {
      await _sendOne(pressed: true);
    }
    return tr.mailboxFetching;
  }

  /// Fetches from the home as a queued Check now does: from the node the
  /// phone is on once it has taken any fetch before, or from the next
  /// node with none linked (`Home.useGift`).
  Future<void> fetchHereOrNext() async {
    // A send under way read what was wanted before.
    for (var s = _sending; s != null; s = _sending) {
      await s;
    }
    await me.setFetchQueued(true);
    await _sendOne();
  }

  /// Fetches from the home, or `to`, to `here`, `checked` on the person's
  /// word; the news of the fetch before is old then. The rules learn of a
  /// fetch to the home.
  Future<void> _fetch(
    Address here, {
    Address? to,
    Command? command,
    String? about,
    bool checked = false,
  }) async {
    news = null;
    final round = await messenger.fetch(
      here,
      to: to,
      command: command,
      about: about,
      live: to == null ? _rulesNow()?.live : null,
    );
    if (round == null || to != null) return;
    if (checked) _checked = round;
    final r = _rulesNow();
    r?.fetched(round, here);
    // Its node may have taken it already, as it was queued.
    if (session.sending.fetchUntaken?.sent != round) r?.taken(round);
  }

  /// A fetch waits for a node to send it from: the person's Check now,
  /// or a command to the home ([commandWaits]), which fetches the mail
  /// too.
  bool get fetchQueued => me.fetchQueued || commandWaits;

  /// The rules call for a fetch, which with no link up waits for the
  /// search's next errand.
  bool get fetchDue => _loaded && _rulesNow()?.due() != null;

  /// What the person asked of a home ([ask]) while it waits to be sent
  /// ([sendFetch]): for a node, or for its node to take the fetch before,
  /// as the app holds at most one it has not taken (spec "Mailbox", When
  /// the app fetches). Kept only in this run of the app; one at a time, as
  /// no second is offered while it waits.
  _Ask? _ask;

  /// [_ask] while it still means what the person asked: the identity is
  /// the one that asked, and a home named waits while there is none, a
  /// command while the home is the one it was for.
  _Ask? get _asked {
    final a = _ask, h = me.home;
    if (a == null || a.identity != me.key) return null;
    if (a.command == null) return h == null ? a : null;
    return h != null && hex(h.id) == hex(a.home.id) ? a : null;
  }

  /// A command to the home waits to be sent ([_ask]); no other is offered
  /// meanwhile.
  bool get commandWaits => _asked?.command != null;

  /// The home the person named (`Home.tryHome`) while its fetch waits to
  /// be sent ([_ask]).
  Address? get namedWaits {
    final a = _asked;
    return a != null && a.command == null ? a.home : null;
  }

  /// Asks `home` for the mail, with `command` (`Owner`) or none (a home
  /// named, `Home.tryHome`), from the node the phone is on, by the one
  /// sender ([_sendOne]); the ask waits ([_ask]) for a node with none
  /// linked, or for the node to take a fetch it has not yet. Says `sent`
  /// or `waits`.
  Future<String> ask(
    Address home, {
    Command? command,
    String? about,
    required String sent,
    required String waits,
  }) async {
    final a = _Ask(me.key, home, command, about);
    if (session.connected) {
      if (session.address == null) return tr.mailboxNoPlace;
      // A send under way read what was wanted before the ask.
      for (var s = _sending; s != null; s = _sending) {
        await s;
      }
    }
    _ask = a;
    notifyListeners();
    await _sendOne();
    return identical(_ask, a) ? waits : sent;
  }

  /// A command goes to the home as it is now, which may have moved.
  Future<void> _fetchAsked(_Ask a, Address here, {bool checked = false}) =>
      _fetch(
        here,
        to: a.command == null ? a.home : null,
        command: a.command,
        about: a.about,
        checked: checked,
      );

  /// What the person wants fetched, the first first: what they asked of a
  /// home ([_asked]), which fetches the mail too; else Check now, queued
  /// while no node was linked or `pressed` with one; else none, and the
  /// rules say.
  _Want? _wanted({required bool pressed}) =>
      _asked ??
      (me.fetchQueued
          ? const _Check(queued: true)
          : pressed
          ? const _Check(queued: false)
          : null);

  /// Sends what waits for a node once one is linked and has an address,
  /// from it: what the person wants ([_wanted]), or else a fetch the rules
  /// call for. An ask that no longer means what was asked goes; at the
  /// home Check now goes too, as the mail is in its inbox there. A guest's
  /// errand calls this before it leaves.
  Future<void> sendFetch() => _sendOne();

  /// The one place that sends what is wanted, one send at a time: a call
  /// while one is under way waits for it. Check now `pressed` starts one
  /// only when none is under way ([checkNow]).
  Future<void> _sendOne({bool pressed = false}) =>
      _sending ??= _send(pressed).whenComplete(() => _sending = null);

  /// The send under way, which a guest's errand and a wake wait for.
  Future<void>? _sending;

  Future<void> _send(bool pressed) async {
    if (!session.connected) return;
    if (_ask != null && _asked == null) {
      _ask = null;
      session.note('Fetch: an ask dropped, as the home or identity changed');
      notifyListeners();
    }
    final here = session.address;
    switch (_wanted(pressed: pressed)) {
      case final _Ask a:
        if (here == null || session.sending.fetchUntaken != null) return;
        _ask = null;
        await me.setFetchQueued(false);
        await _fetchAsked(a, here, checked: pressed);
        session.note('Fetch: sent what the person asked of a home');
        notifyListeners();
      case _Check(:final queued):
        if (atHome || guestAtHome || me.home == null) {
          await me.setFetchQueued(false);
          return;
        }
        if (here == null || session.sending.fetchUntaken != null) return;
        await me.setFetchQueued(false);
        await _fetch(here, checked: true);
        session.note(
          queued
              ? 'Fetch: sent, queued while no node was linked'
              : 'Fetch: Check now',
        );
      case null:
        if (here == null || me.home == null) return;
        await _byItself(here);
    }
  }

  /// Fetches to `here` if the rules call for it; a reason that comes while
  /// a fetch waits for its node is ignored (spec "Mailbox", When the app
  /// fetches).
  Future<void> _byItself(Address here) async {
    final r = _rulesNow();
    if (r == null) return;
    r.uses(_inUse);
    for (var why = r.due(); why != null; why = r.due()) {
      if (session.sending.fetchUntaken == null) {
        session.note('Fetch: by itself, ${why.name}');
        await _fetch(here);
        return;
      }
      session.note('Fetch: ${why.name} ignored, a fetch waits for its node');
      r.ignore(why);
    }
  }

  /// The home has not answered for 32 minutes since the first fetch of an
  /// unanswered run ([FetchRules.silent]): it is off or out of reach, or
  /// has forgotten the person, and Settings says so.
  bool get homeSilent => _rules?.silent ?? false;

  /// A summary of the fetch of `round` came, other than the home being
  /// left's (`OldHome.answered`): one of the home's tells the rules, and
  /// the answer to Check now that brought nothing new is told.
  void answered(int round, RoundSummary s) {
    if (me.home == null || !me.rounds.contains(round)) return;
    _rulesNow()?.reply(round, items: s.items);
    if (round == _checked && s.nothingNew && s.outcome == null) {
      news = tr.sessionNoNewMail;
      notifyListeners();
    }
    fetchWhenDue();
  }

  /// An item of the fetch of `round` was taken at `place`, `fresh` if it
  /// was new to the app, its place kept ([Me.took]), other than the home
  /// being left's (`OldHome.itemCame`): one more of the home's.
  void itemCame(int round, int place, bool fresh) {
    if (me.home == null || !me.rounds.contains(round)) return;
    _rulesNow()?.reply(round, place: place, fresh: fresh);
    fetchWhenDue();
  }

  /// The node the phone uses as a guest is the person's home, as after
  /// they unpaired from their home: the node keeps the mailbox key.
  bool get guestAtHome {
    final a = guestHere()?.asGuest?.address;
    return a != null && messenger.isHome(a.id);
  }
}
