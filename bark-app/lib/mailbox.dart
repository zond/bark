// The person's home and its owner (spec "Mailbox"; "Phone link", The
// node's owner): the home's mailbox key, the fetches from it, by
// themselves (`fetch_rules.dart`) and on the person's word, the leave of
// the home before, the offer of a guest's node as the home (roadmap
// D165), and the owner's commands on a fetch from anywhere.

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:sodium/sodium.dart';

import 'app_layer.dart';
import 'ble_link.dart';
import 'contacts.dart';
import 'fetch_rules.dart';
import 'l10n.dart';
import 'link.dart';
import 'me.dart';
import 'messenger.dart';
import 'node_admin.dart';
import 'nodes.dart';
import 'outgoing.dart';
import 'sending.dart';
import 'session.dart';

/// A fetch the person asked for with no node linked to send it from: to
/// `home`, with `command` or none, made by the identity `identity`.
typedef _Ask = ({
  String identity,
  Address home,
  Command? command,
  String? about,
});

class Mailbox extends ChangeNotifier {
  final Sodium sodium;
  final Session session;
  final Me me;
  final Contacts contacts;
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

  /// Connects to a node as the person's tap does, pairing with it
  /// (`Links.connect`).
  final Future<void> Function(FoundNode) connect;

  /// Runs a round of the search now and waits for its errand
  /// (`Links.roundNow`).
  final Future<void> Function() roundNow;

  /// The search runs with no link up (`Links.lookingNow`).
  final bool Function() looking;

  Mailbox({
    required this.sodium,
    required this.session,
    required this.me,
    required this.contacts,
    required this.messenger,
    required this.now,
    required this.mono,
    this.wakeIn = _noWake,
    required this.guestHere,
    required this.connect,
    required this.roundNow,
    required this.looking,
  }) {
    messenger
      ..summarised = _answered
      ..itemCame = _itemCame
      ..fetchNoWay = _fetchNoWay;
    session.sending
      ..fetchTaken = _fetchTaken
      ..fetchNeedless = _fetchNeedless;
    session.addListener(_sessionChanged);
  }

  void _sessionChanged() {
    _nodeAddress();
    fetchWhenDue();
    _ownerSeen();
    _leftHere();
    // Leaving a home waits for a node with a place for the answers.
    _leaveNow();
  }

  @override
  void dispose() {
    session.removeListener(_sessionChanged);
    _leaveTimer?.cancel();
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
    final look = _lookAt();
    if (look != null && (wake == null || look < wake)) wake = look;
    if (wake != _wakeAt) {
      _wakeAt = wake;
      wakeIn(wake == null ? null : wake - mono());
    }
  }

  static void _noWake(Duration? after) {}

  /// Since when the phone has looked without a wake, and the step of the
  /// wait reached while no node is in use.
  ({Duration from, int step})? _look;

  /// When Android wakes the phone for a round of the search ([woken]),
  /// while the search runs with no link up ([looking]): with no standing
  /// link no node tells the phone of its mail, and with the screen off the
  /// search's timers do not run. Every [FetchRules.settle], the rules' own
  /// step, while a public node is in use between errands, so that its
  /// inbox is read and a fetch due goes within it; Android in Doze
  /// delivers an app's inexact alarm at most once in each of its
  /// maintenance windows, minutes apart (`bark-app/README.md`,
  /// "Notifications and the background link"). With none in use, by the
  /// steps of [FetchRules.retryWait], each wake that finds none taking the
  /// next, as a phone out of reach would scan for nothing.
  Duration? _lookAt() {
    if (!looking()) {
      _look = null;
      return null;
    }
    final t = mono();
    final inUse = guestHere() != null;
    Duration wait(int step) =>
        inUse ? FetchRules.settle : FetchRules.retryWait(step);
    var l = _look ??= (from: t, step: 1);
    if (l.from + wait(l.step) <= t) {
      l = _look = (from: t, step: inUse ? 1 : l.step + 1);
    }
    return l.from + wait(l.step);
  }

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
    await (_fetchSend ?? Future<void>.value());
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

  /// A fetch given back for no way: told when the person asked for it.
  void _fetchNoWay(OutFetch o) {
    if (!messenger.isHome(o.dst.id)) return;
    if (o.sent != _checked && o.command == null) return;
    news = tr.mailboxFetchNoPath;
    notifyListeners();
  }

  /// Keeps the node's address for the card, and the home's: none while
  /// the node's Status says it has none (spec "Phone link", The payload).
  void _nodeAddress() {
    if (!session.connected) {
      // The link ended: the card says when it was last up.
      if (me.linked) unawaited(me.unlinked());
      return;
    }
    if (session.status == null) return;
    final a = session.address;
    if (a == null) {
      if (!me.linked || me.nodeAddress != null) {
        unawaited(me.setNodeAddress(null));
      }
      return;
    }
    if (!me.linked || a.toString() != me.nodeAddress?.toString()) {
      unawaited(me.setNodeAddress(a));
    }
    // The home is the node, not the spot: a fixed, awake node's address is
    // its stored place, which moves only at boot or when it turns fixed,
    // and the card and texts to the old one would miss it. A carried
    // node's address is its live fix, which moves every second, and would
    // change the card as often; a sleepy node's is its anchor's, which
    // changes as it picks anchors. The changed card waits for the person to
    // send it.
    final s = session.status;
    if (s == null || s.carried || s.sleepy) return;
    if (atHome && a.toString() != me.home.toString()) unawaited(me.setHome(a));
  }

  /// The connected node is the person's home.
  bool get atHome {
    final n = session.node;
    return n != null && messenger.isHome(n.id);
  }

  /// The connected node holds a mailbox key the phone can clear, is not
  /// the person's home and is not one the app is leaving by itself
  /// ([_leftHere]): the app does not know why it holds it, so the person
  /// says whether it forgets them.
  bool get holdsOtherKey {
    final h = session.admin.nodeHome, n = session.node;
    final leaving =
        n != null && hex(me.leaving?.home.id ?? const []) == hex(n.id);
    return !atHome && h != null && h.mine && !leaving;
  }

  /// The connected node, not the person's home, is someone else's. Only
  /// its keeper, or a removal by the code on its screen, takes that key.
  bool get othersHome {
    final h = session.admin.nodeHome;
    return !atHome && h != null && !h.mine && h.set;
  }

  /// The person's home does not hold their mailbox key now: a phone
  /// paired with it may have removed it ([NodeAdmin.homeRemoved]).
  bool get homeKeyGone =>
      atHome &&
      session.admin.nodeHome?.mine == false &&
      session.admin.homeRemoved;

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
    // Through the one path that fetches, so that no second fetch is
    // made while one waits for its node.
    _checkAsked = true;
    await sendFetch();
    if (_checkAsked) {
      // A send under way, the app's own, came first: its fetch brings
      // the mail, and its answer is told.
      final o = session.sending.fetchUntaken;
      if (o != null) {
        _checkAsked = false;
        _checked = o.sent;
      } else {
        await sendFetch();
      }
    }
    _checkAsked = false;
    return tr.mailboxFetching;
  }

  /// Check now was pressed with a node linked, and waits for [sendFetch].
  bool _checkAsked = false;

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

  /// What the person asked of a home while no node was linked ([tryHome],
  /// [_command]), sent from the next ([sendFetch]). Kept only in
  /// this run of the app; one at a time, as no second is offered while it
  /// waits.
  _Ask? _ask;

  /// [_ask] while it still means what the person asked: the identity is
  /// the one that asked, and a home named waits while there is none, a
  /// command while the home is the one it was for.
  _Ask? get _waiting {
    final a = _ask, h = me.home;
    if (a == null || a.identity != me.key) return null;
    if (a.command == null) return h == null ? a : null;
    return h != null && hex(h.id) == hex(a.home.id) ? a : null;
  }

  /// A command to the home waits for a node; no other is offered
  /// meanwhile.
  bool get commandWaits => _waiting?.command != null;

  /// Sends `a` from the node the phone is on, or, with none linked, keeps
  /// it for the next ([sendFetch]); says `sent` or `waits`.
  Future<String> _askHome(
    _Ask a, {
    required String sent,
    required String waits,
  }) async {
    if (!session.connected) {
      _ask = a;
      notifyListeners();
      return waits;
    }
    final here = session.address;
    if (here == null) return tr.mailboxNoPlace;
    await _send(a, here);
    return sent;
  }

  /// A command goes to the home as it is now, which may have moved.
  Future<void> _send(_Ask a, Address here) => _fetch(
    here,
    to: a.command == null ? a.home : null,
    command: a.command,
    about: a.about,
  );

  /// Sends what waits for a node once one is linked and has an address,
  /// from it: what the person asked ([_ask]), which fetches the mail too,
  /// or else the queued Check now, or else a fetch the rules call for. An
  /// ask that no longer means what was asked goes; at the home a queued
  /// Check now goes too, as the mail is in its inbox here. A guest's
  /// errand calls this before it leaves.
  Future<void> sendFetch() =>
      _fetchSend ??= _sendFetch().whenComplete(() => _fetchSend = null);

  Future<void> _sendFetch() async {
    if (!session.connected) return;
    final a = _waiting;
    if (a == null && _ask != null) {
      _ask = null;
      session.note('Fetch: an ask dropped, as the home or identity changed');
      notifyListeners();
    }
    final here = session.address;
    if (a != null) {
      if (here == null) return;
      _ask = null;
      await me.setFetchQueued(false);
      await _send(a, here);
      session.note('Fetch: sent, asked while no node was linked');
      notifyListeners();
      return;
    }
    final asked = me.fetchQueued || _checkAsked;
    if (asked && (atHome || guestAtHome || me.home == null)) {
      _checkAsked = false;
      await me.setFetchQueued(false);
      return;
    }
    if (here == null || me.home == null) return;
    if (asked) {
      if (session.sending.fetchUntaken != null) return;
      final queued = me.fetchQueued;
      _checkAsked = false;
      await me.setFetchQueued(false);
      await _fetch(here, checked: true);
      session.note(
        queued
            ? 'Fetch: sent, queued while no node was linked'
            : 'Fetch: Check now',
      );
      return;
    }
    await _byItself(here);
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

  /// The fetch being sent, which a guest's errand waits for.
  Future<void>? _fetchSend;

  /// Makes the connected node, at `a`, the person's home: it is given the
  /// mailbox key and is the home only if it then says it holds one. The
  /// home before is left ([_leave]). The new card goes to every contact
  /// if its address changed. Returns what to tell the person.
  Future<String> makeHome(Address a) async {
    final n = session.node;
    if (n == null) return tr.mailboxNotConnected;
    final h = await session.admin.writeHome(me.keys.mailbox.extractBytes());
    if (!h.mine) return tr.mailboxRefused;
    final left = !atHome && await _leave();
    if (await me.setHome(a)) await messenger.sendCardToAll();
    _ownerSeen();
    return left ? tr.mailboxIsHomeLeft : tr.mailboxIsHome;
  }

  /// Removes the home. Connected to the home, it forgets the mailbox key;
  /// elsewhere the home is left ([_leave]).
  Future<String> noHome() async {
    if (me.home == null) return tr.mailboxNoHome;
    final at = atHome;
    final h = at ? await session.admin.writeHome(null) : null;
    if (h != null && h.mine) return tr.mailboxRefusedStillHome;
    final left = !at && await _leave();
    if (await me.setHome(null)) await messenger.sendCardToAll();
    return left ? tr.mailboxHomeRemovedLeft : tr.mailboxHomeRemoved;
  }

  /// Makes the home that `c`, its owner, gave the person theirs, with the
  /// key they were given; the home before is left ([_leave]). A fetch
  /// from the node the phone is on, or the next one, shows the home holds
  /// the key. Nothing goes back to `c`.
  Future<String> useGift(Contact was) async {
    final c = contacts.byKey(was.key) ?? was;
    final g = c.gift;
    if (g == null) return tr.mailboxNoGift;
    final left =
        me.home != null && hex(me.home!.id) != hex(g.home.id) && await _leave();
    if (await me.setHome(g.home, key: g.key)) await messenger.sendCardToAll();
    await contacts.put(c.copyWith(gift: null));
    final here = session.connected ? session.address : null;
    if (here == null) {
      await me.setFetchQueued(true);
    } else {
      await _fetch(here);
    }
    final home = nodeLabel(g.home.id);
    return left ? tr.mailboxNodeIsHomeLeft(home) : tr.mailboxNodeIsHome(home);
  }

  /// The person declines the home `c` gave them.
  Future<void> declineGift(Contact c) => contacts.put(c.copyWith(gift: null));

  /// The person's home is `a`, they say, as after their identity came
  /// back from its words: a fetch to it with the key their identity makes,
  /// from the node the phone is on or the next, makes it the home once its
  /// summary comes ([_answered]); without one nothing changes.
  Future<String> tryHome(Address a) async {
    if (me.home != null) return tr.mailboxHasHome;
    final node = nodeLabel(a.id);
    return _askHome(
      (identity: me.key, home: a, command: null, about: null),
      sent: tr.mailboxAsking(node),
      waits: tr.homeAskWaits(node),
    );
  }

  /// The home the person named last ([tryHome]) while it has not
  /// answered: whether it waits for a node to be asked from, whether its
  /// wait is over, as it did not answer, and whether that is for the
  /// network finding no way there.
  ({Address home, bool waits, bool over, bool noWay})? get tried {
    if (me.home != null) return null;
    if (_waiting case final a?) {
      return (home: a.home, waits: true, over: false, noWay: false);
    }
    final o = session.file.outbox.whereType<OutFetch>().lastOrNull;
    final l = me.leaving?.home;
    if (o == null || o.answered || o.command != null) return null;
    if (l != null && hex(l.id) == hex(o.dst.id)) return null;
    return (
      home: o.dst,
      waits: false,
      over: session.sending.fetchWaiting != o,
      noWay: o.noWay,
    );
  }

  /// A summary of the fetch of `round` came: from the home being left, of
  /// a home the person named, or of a command.
  Future<void> _answered(int round, RoundSummary s) async {
    final l = me.leaving;
    if (l != null && (round == l.round || round == l.leaveRound)) {
      return _leavingAnswered(l, round, s);
    }
    if (me.home != null && me.rounds.contains(round)) {
      _rulesNow()?.reply(round, items: s.items);
      if (round == _checked && s.nothingNew && s.outcome == null) {
        news = tr.sessionNoNewMail;
        notifyListeners();
      }
      fetchWhenDue();
    }
    final o = session.file.outbox
        .whereType<OutFetch>()
        .where((o) => o.sent == round)
        .firstOrNull;
    if (o == null) return;
    if (s.outcome == Outcome.removed) return _homeRemoved(o);
    if (me.home == null && o.command == null) {
      if (await me.setHome(o.dst)) await messenger.sendCardToAll();
      // Its summary is now the home's: what it keeps, its owner, what it
      // reads.
      await me.gotSummary(round, s);
      session.note('Home: ${nodeName(o.dst.id)} answered, now the home');
      news = tr.mailboxNodeIsHome(nodeLabel(o.dst.id));
      notifyListeners();
      return;
    }
    await _obeyed(o, s);
  }

  /// The node the fetch `o` went to says it no longer keeps the person's
  /// mail (spec "Mailbox", The answer). If it is the home, the person has
  /// none now, and the card without it goes to the contacts, as for No
  /// home node; a home they named ([tryHome]) changes nothing.
  Future<void> _homeRemoved(OutFetch o) async {
    final h = me.home;
    session.note('Home: ${nodeName(o.dst.id)} says the home was removed');
    if (h == null || hex(h.id) != hex(o.dst.id)) {
      session.tellIn((w) => w.mailboxKeepsNot(nodeLabel(o.dst.id)));
      return;
    }
    if (await me.setHome(null)) await messenger.sendCardToAll();
    session.tellIn((w) => w.mailboxHomeGone);
  }

  /// The home has not answered for 32 minutes since the first fetch of an
  /// unanswered run ([FetchRules.silent]): it is off or out of reach, or
  /// has forgotten the person, and Settings says so.
  bool get homeSilent => _rules?.silent ?? false;

  /// Leaves the person's home, which is about to change: the app fetches
  /// the mail it keeps and then tells it to forget the person, by itself
  /// ([_leaveStep]). Whether there was one.
  Future<bool> _leave() async {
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
  /// home while it keeps the key (spec "Phone link", Home). Once a connection: a node that holds the key and
  /// does not answer a leave on its own link is not asked over and over.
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

  /// An item of the fetch of `round` was taken at `place`, `fresh` if it
  /// was new to the app, its place kept ([Me.took]): one more of the old
  /// home's, or of the home's.
  void _itemCame(int round, int place, bool fresh) {
    final l = me.leaving;
    if (l != null && round == l.round) {
      unawaited(_leaveStep());
      return;
    }
    if (me.home == null || !me.rounds.contains(round)) return;
    _rulesNow()?.reply(round, place: place, fresh: fresh);
    fetchWhenDue();
  }

  /// Takes the mailbox key from a connected node that is not the home,
  /// on the person's word ([holdsOtherKey]).
  Future<String> clearKey() async {
    final h = await session.admin.writeHome(null);
    return h.mine ? tr.mailboxRefusedStillKeeps : tr.mailboxForgotYou;
  }

  /// The node the phone uses as a guest is the person's home, as after
  /// they unpaired from their home: the node keeps the mailbox key.
  bool get guestAtHome {
    final a = guestHere()?.asGuest?.address;
    return a != null && messenger.isHome(a.id);
  }

  /// Whether the first screen offers the public node the phone uses as a
  /// guest ([guestHere]) as the home, while none is set, once it has a
  /// place and if it can be a home and takes a pairing. Not again in the
  /// app's run once the person said not now.
  bool get offerHome {
    if (_homeNotNow || me.home != null) return false;
    final g = guestHere()?.asGuest;
    return g != null && g.address != null && g.homeable && g.room != 0;
  }

  /// The person declined the offer of the home in this run of the app.
  bool _homeNotNow = false;

  /// The person declines the offer of the home.
  void notHome() {
    _homeNotNow = true;
    notifyListeners();
  }

  /// Makes the node the phone is on the person's home ([makeHome]). A
  /// public node it uses as a guest is paired with first, by the code its
  /// screen shows ([connect]), as only the paired phone may give a node
  /// the mailbox key (spec "Phone link", Pairing); a pairing that fails
  /// throws, and the phone goes on using the node as a guest. Returns what
  /// to tell the person.
  Future<String> homeHere() async {
    final g = guestHere();
    if (g != null && g.asGuest!.room == 0) return tr.fullNode;
    if (g != null) await connect(g.heard!);
    final s = session;
    final a = s.address;
    if (!s.connected || s.guest || a == null) return tr.mailboxNotPaired;
    if (!canBeHome(s.status, s.node)) {
      return s.node?.flashFails ?? false
          ? tr.homeNeedsFlash
          : tr.mailboxNeedsPower;
    }
    return makeHome(a);
  }

  // The owner.

  /// The person's record at their home, as Phones lists it while the
  /// phone is paired there; null elsewhere.
  PhoneRecord? get _ownRecord {
    if (!atHome || session.guest) return null;
    return session.admin.phones?.where((r) => r.mine).firstOrNull;
  }

  /// The home holds the person's key as its owner's: as Phones says it at
  /// the home, else as its last summary said.
  bool get isOwner => _ownRecord?.owner ?? me.owner;

  /// Keeps what Phones says at the home, so that it holds away from it.
  void _ownerSeen() {
    final r = _ownRecord;
    if (r != null) unawaited(me.setOwner(r.owner));
  }

  /// The home's records as the owner's list last gave them, for the
  /// person away from it; at a node, Phones gives its records. Kept only
  /// in this run of the app, as a list is asked for when wanted.
  List<PhoneRecord>? get listed {
    final l = _listed, h = me.home;
    return l != null && h != null && l.home == hex(h.id) ? l.records : null;
  }

  ({String home, List<PhoneRecord> records})? _listed;

  void _list(Outgoing o, List<PhoneRecord> records) =>
      _listed = (home: hex(o.dst.id), records: records);

  /// Sends `c` to the home on a fetch, from the node the phone is on or
  /// the next, its answer coming with the mail; what to tell the person.
  Future<String> _command(Command c, {String? about}) async {
    final h = me.home;
    if (h == null) return tr.mailboxNoHomeNode;
    return _askHome(
      (identity: me.key, home: h, command: c, about: about),
      sent: tr.mailboxSentHome,
      waits: tr.homeCommandWaits,
    );
  }

  /// At the home, with no owner, takes the seat: the key written to Home
  /// again takes an empty one (spec "Phone link", Settings).
  Future<String> becomeOwner() async {
    if (!atHome) return tr.mailboxNotAtHome;
    await session.admin.writeHome(me.mailboxKey.extractBytes());
    return isOwner ? tr.mailboxYouOwner : tr.mailboxNotTaken;
  }

  /// Asks the home for the people whose home it is.
  Future<String> askList() => _command(const ListCommand());

  /// Asks the home to stop keeping the mail of `r`'s person.
  Future<String> removeHome(PhoneRecord r) => _command(RemoveCommand(r.number));

  /// Asks the home to make `r`'s person its owner.
  Future<String> handOver(PhoneRecord r) => _command(HandOverCommand(r.number));

  /// Gives `c` a home at the person's: a key made for them, their tag
  /// there and their card's name go to the home, and once it has them `c`
  /// is sent the home and the key ([_obeyed]). The key is kept for that
  /// home, so that asking again after a lost answer adds no second record.
  Future<String> shareHome(Contact was) async {
    final c = contacts.byKey(was.key) ?? was;
    final h = me.home;
    if (h == null) return tr.mailboxNoHomeNode;
    if (!isOwner) return tr.mailboxOnlyOwner;
    var share = c.share;
    if (share == null || hex(share.home.id) != hex(h.id)) {
      share = (home: h, key: sodium.randombytes.buf(keyLen));
      await contacts.put(c.copyWith(share: share));
    }
    final add = AddCommand(
      share.key,
      recipientTag(sodium, c.card.identity, h.id),
      c.card.name,
    );
    return _command(add, about: c.key);
  }

  /// What the home did with the command of the fetch `o`, which `s`
  /// answers; told to the person once.
  Future<void> _obeyed(OutFetch o, RoundSummary s) async {
    final bytes = o.command;
    final outcome = s.outcome;
    if (bytes == null || outcome == null) return;
    final Command c;
    try {
      c = Command.decode(bytes);
    } on BadPayload {
      return;
    }
    String? name(int number) {
      final r = listed?.where((r) => r.number == number).firstOrNull;
      return r == null || r.name.isEmpty ? null : r.name;
    }

    final String? news;
    switch ((c, outcome)) {
      case (_, Outcome.notAllowed):
        news = tr.mailboxNotOwner;
      case (AddCommand(), Outcome.ok || Outcome.already):
        final to = contacts.byKey(o.about);
        final share = to?.share;
        if (to == null || share == null) {
          news = null;
        } else {
          await messenger.sendHome(to, share);
          news = tr.mailboxShared(to.name);
        }
      case (AddCommand(), Outcome.full):
        news = tr.mailboxHomeFull;
      case (ListCommand(), Outcome.ok):
        _list(o, s.list ?? const []);
        news = null;
      case (RemoveCommand(:final number), Outcome.ok):
        news = tr.mailboxRemoved;
        if (listed case final l?) {
          _list(o, [...l.where((r) => r.number != number)]);
        }
      case (HandOverCommand(:final number), Outcome.ok):
        news = switch (name(number)) {
          null => tr.mailboxNewOwner,
          final n => tr.mailboxIsOwner(n),
        };
        if (listed case final l?) {
          _list(o, [for (final r in l) r.copyWith(owner: r.number == number)]);
        }
      case (RemoveCommand() || HandOverCommand(), Outcome.noSuchHome):
        news = tr.mailboxGone;
      default:
        news = null;
    }
    session.note('Command ${c.runtimeType}: ${outcome.name}');
    if (news != null) this.news = news;
    notifyListeners();
  }
}
