// The person: their identity, made at first start from a seed they can
// back up as 12 words, their name, their home node, the numbers their
// texts take, and what their mailbox has sent them.

import 'dart:collection';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:sodium/sodium.dart';

import 'app_layer.dart';
import 'card.dart';
import 'identity_file.dart';
import 'link.dart';
import 'store.dart';

/// What `me.json` keeps of the person, read whole before any of it is
/// taken, so that a file that does not read leaves nothing half loaded.
class MeState {
  /// The seed the identity's keys are made of.
  Uint8List seed;

  /// The name on the person's card.
  String name;

  /// The node the person set as home, whose address their card carries;
  /// without one the card carries no address.
  Address? home;

  /// The address of the node the phone is connected to, as last read.
  Address? nodeAddress;

  /// When the phone was last linked to [nodeAddress], as `sent`, set as
  /// the link begins and ends.
  int nodeAt;

  /// When the home was set or cleared, as `sent`.
  int cardTime;

  /// The `cardTime` of the card last sent to every contact.
  int cardSentTime;

  /// The last `sent` this phone gave a message.
  int lastSent;

  /// The person has seen their backup words.
  bool backedUp;

  /// The app has asked the person to let it notify.
  bool askedToNotify;

  /// The app has asked the person to let it use Bluetooth.
  bool askedBluetooth;

  /// A fetch the person asked for while no node was linked: it goes out
  /// from the next node the phone links to.
  bool fetchQueued;

  /// The mailbox: the items its home last said it has not sent, and the
  /// rounds of its latest fetches, newest first, to the home of
  /// [roundsAt].
  int remaining;
  final List<int> rounds;

  /// For each of [rounds], the places of the items whose check held under
  /// it and which the app has taken, place p in bit p − 1: what the next
  /// fetch to that home confirms (spec "Mailbox", What came).
  final List<int> places;

  /// The node ID, in hex, of the home [rounds] went to; a fetch to
  /// another starts them afresh, as a round is named only to its home.
  String? roundsAt;

  /// The mailbox key the home holds when it is someone else's, who gave
  /// it to the person with the home; null for the person's own, made of
  /// their identity.
  Uint8List? givenKey;

  /// The home says the person's key is its owner's, as last told: by a
  /// summary, or by Phones at the home (spec "Phone link", The node's
  /// owner).
  bool owner;

  /// The newest payload version the home reads, as its last summary said;
  /// null before one. There is one version, so nothing is chosen by it
  /// yet (spec "Phone link", The payload, Forms).
  int? homeReads;

  /// The home the person is leaving, until its mail is fetched and it is
  /// told to forget them.
  Leaving? leaving;

  /// The homes left whose leave was not answered, each with the key it
  /// may still hold: the leave is taken up again when the phone is next
  /// on one that says it holds the key.
  List<LeftHome> left;

  MeState(
    this.seed, {
    this.name = '',
    this.home,
    this.nodeAddress,
    this.nodeAt = 0,
    this.cardTime = 0,
    this.cardSentTime = 0,
    this.lastSent = 0,
    this.backedUp = false,
    this.askedToNotify = false,
    this.askedBluetooth = false,
    this.fetchQueued = false,
    this.remaining = 0,
    List<int> rounds = const [],
    List<int> places = const [],
    this.roundsAt,
    this.givenKey,
    this.owner = false,
    this.homeReads,
    this.leaving,
    List<LeftHome> left = const [],
  }) : rounds = [...rounds],
       places = [
         for (var i = 0; i < rounds.length; i++) places.elementAtOrNull(i) ?? 0,
       ],
       left = [...left];

  /// The home's key, what the home reads, a home being left, the homes
  /// left and where the rounds went are written only when there are any.
  static MeState fromJson(Map<String, dynamic> j) => MeState(
    parseHex(j['seed'] as String)!,
    name: j['name'] as String,
    home: _address(j['home']),
    places: (j['places'] as List).cast<int>(),
    roundsAt: j['roundsAt'] as String?,
    nodeAddress: _address(j['nodeAddress']),
    nodeAt: j['nodeAt'] as int,
    cardTime: j['cardTime'] as int,
    cardSentTime: j['cardSentTime'] as int,
    lastSent: j['lastSent'] as int,
    backedUp: j['backedUp'] as bool,
    askedToNotify: j['askedToNotify'] as bool,
    askedBluetooth: j['askedBluetooth'] as bool,
    fetchQueued: j['fetchQueued'] as bool,
    remaining: j['remaining'] as int,
    rounds: (j['rounds'] as List).cast<int>(),
    givenKey: switch (j['homeKey']) {
      null => null,
      final k => parseHex(k as String)!,
    },
    owner: j['owner'] as bool,
    homeReads: j['homeReads'] as int?,
    leaving: switch (j['leaving']) {
      null => null,
      final l => Leaving.fromJson(l as Map<String, dynamic>),
    },
    left: [
      for (final l in j['left'] as List? ?? const [])
        LeftHome.fromJson(l as Map<String, dynamic>),
    ],
  );

  static Address? _address(Object? s) =>
      s == null ? null : Address.parse(s as String);

  Map<String, dynamic> toJson() => {
    'seed': hex(seed),
    'name': name,
    'home': home?.toString(),
    'nodeAddress': nodeAddress?.toString(),
    'nodeAt': nodeAt,
    'cardTime': cardTime,
    'cardSentTime': cardSentTime,
    'lastSent': lastSent,
    'backedUp': backedUp,
    'askedToNotify': askedToNotify,
    'askedBluetooth': askedBluetooth,
    'fetchQueued': fetchQueued,
    'remaining': remaining,
    'rounds': rounds,
    'places': places,
    'roundsAt': ?roundsAt,
    if (givenKey case final k?) 'homeKey': hex(k),
    'owner': owner,
    'homeReads': ?homeReads,
    if (leaving case final l?) 'leaving': l.toJson(),
    if (left.isNotEmpty) 'left': [for (final l in left) l.toJson()],
  };
}

class Me extends ChangeNotifier {
  final Store store;
  final Sodium sodium;
  final DateTime Function() now;
  Me(this.store, this.sodium, this.now);

  late Keys keys;
  late MeState _s;

  // The stored fields, as [MeState] says what each is; changed only here.
  String get name => _s.name;
  Address? get home => _s.home;
  Address? get nodeAddress => _s.nodeAddress;
  int get nodeAt => _s.nodeAt;
  int get cardTime => _s.cardTime;
  int get cardSentTime => _s.cardSentTime;
  int get lastSent => _s.lastSent;
  bool get backedUp => _s.backedUp;
  bool get askedToNotify => _s.askedToNotify;
  bool get askedBluetooth => _s.askedBluetooth;
  bool get fetchQueued => _s.fetchQueued;
  int get remaining => _s.remaining;
  List<int> get rounds => UnmodifiableListView(_s.rounds);
  Uint8List? get givenKey => _s.givenKey;
  bool get owner => _s.owner;
  int? get homeReads => _s.homeReads;
  Leaving? get leaving => _s.leaving;

  /// The phone is linked to [nodeAddress] now.
  bool linked = false;

  /// The card changed since it was last sent to every contact.
  bool get cardUnsent => cardTime > cardSentTime;

  SecureKey? _given;

  /// The key the home holds, which seals the person's fetches to it.
  SecureKey get mailboxKey {
    final g = givenKey;
    if (g == null) return keys.mailbox;
    return _given ??= SecureKey.fromList(sodium, g);
  }

  /// The rounds whose replies are still opened: the latest fetch's, and
  /// the live round or the one before ([fetched]).
  static const keptRounds = 2;

  Uint8List get identity => keys.identity;
  String get key => hex(identity);
  List<String> get phrase => phraseOf(keys.seed);

  /// The card, with the node the phone is linked to, or was last.
  PersonCard get card {
    final n = nodeAddress;
    final atHome = n != null && n.toString() == home?.toString();
    return PersonCard(
      identity,
      home,
      cardTime,
      name,
      now: atHome ? null : n,
      // While linked, now, to the minute, the span within which a sender
      // takes a place as fresh (`Contact.fresh`), so that the code shown
      // does not change every second.
      nowAt: linked ? sentOf(now()) ~/ 60 * 60 : nodeAt,
    );
  }

  /// The card to show or share: none until the person has a name, as a
  /// contact made from a nameless card is one its holder cannot tell
  /// apart.
  PersonCard? get shownCard => name.isEmpty ? null : card;

  /// The version of `me.json`'s format: 2 since a round's places and a
  /// leave's quiet rounds are kept. A file of another version is set aside.
  static const version = 2;

  Future<void> load() async {
    final read = await store.load(version, (j) {
      final s = MeState.fromJson(j);
      return (s, Keys.fromSeed(sodium, s.seed));
    });
    if (read == null) {
      final seed = sodium.randombytes.buf(seedLen);
      _take(MeState(seed), Keys.fromSeed(sodium, seed));
      await _save();
    } else {
      _take(read.$1, read.$2);
    }
    notifyListeners();
  }

  /// Takes `s` and its keys `k` in place of what was.
  void _take(MeState s, Keys k) {
    _given?.dispose();
    _given = null;
    _s = s;
    keys = k;
  }

  Future<void> _save() => store.save(version, _s.toJson());

  Future<void> _changed() async {
    notifyListeners();
    await _save();
  }

  /// The next `sent`: the clock, or one past the last if the clock is
  /// behind it.
  Future<int> nextSent() => nextSents(1);

  /// The first of `n` consecutive `sent`, taken at once, as a split
  /// text's parts are named by them.
  Future<int> nextSents(int n) async {
    final first = max(sentOf(now()), lastSent + 1);
    _s.lastSent = first + n - 1;
    await _save();
    return first;
  }

  Future<void> setName(String n) async {
    _s.name = PersonCard.fitName(n.trim());
    await _changed();
  }

  Future<void> setBackedUp() async {
    _s.backedUp = true;
    await _changed();
  }

  Future<void> setAskedToNotify() async {
    _s.askedToNotify = true;
    await _changed();
  }

  Future<void> setAskedBluetooth() async {
    _s.askedBluetooth = true;
    await _changed();
  }

  Future<void> setFetchQueued(bool v) async {
    if (fetchQueued == v) return;
    _s.fetchQueued = v;
    await _changed();
  }

  /// Replaces the identity by the one of `seed`, from its 12 words. The
  /// home, its key and a leave under way were the identity replaced's.
  Future<void> restore(Uint8List seed) async {
    final s = _s;
    _take(
      MeState(
        seed,
        name: s.name,
        nodeAddress: s.nodeAddress,
        nodeAt: s.nodeAt,
        cardTime: s.cardTime,
        cardSentTime: s.cardSentTime,
        lastSent: s.lastSent,
        backedUp: true,
        askedToNotify: s.askedToNotify,
        askedBluetooth: s.askedBluetooth,
      ),
      Keys.fromSeed(sodium, seed),
    );
    await _changed();
  }

  /// Takes the identity and what goes with it from an identity file; what
  /// this phone has asked of Android stays its own. The home's owner and
  /// what it reads the next summary says again. Applied at once, saved
  /// after.
  Future<void> moveIn(IdentityFile f) {
    final k = Keys.fromSeed(sodium, f.seed);
    final given = f.home?.key;
    _take(
      MeState(
        f.seed,
        // Cut as a name typed here is, as the file comes from outside.
        name: PersonCard.fitName(f.name),
        home: f.home?.address,
        givenKey: given == null || hex(given) == hex(k.mailbox.extractBytes())
            ? null
            : given,
        nodeAddress: f.nodeAddress,
        nodeAt: f.nodeAt,
        cardTime: f.cardTime,
        cardSentTime: f.cardSentTime,
        lastSent: f.lastSent,
        backedUp: f.backedUp,
        askedToNotify: askedToNotify,
        askedBluetooth: askedBluetooth,
        remaining: f.remaining,
        // Without their places: the file keeps none, as it may not keep
        // the messages they would confirm, and the next fetch names none.
        rounds: f.rounds,
        roundsAt: switch (f.home?.address) {
          null => null,
          final h => hex(h.id),
        },
      ),
      k,
    );
    linked = false;
    notifyListeners();
    return _save();
  }

  /// Sets or clears the home node, with the `key` its owner gave the
  /// person if it is someone else's, none for their own: the same node at
  /// a new place keeps its key and owner. True if the card changed.
  Future<bool> setHome(Address? a, {Uint8List? key}) async {
    final changed = a?.toString() != home?.toString();
    if (a == null || home == null || hex(a.id) != hex(home!.id)) {
      _given?.dispose();
      _given = null;
      _s
        ..givenKey = key
        ..owner = false
        ..homeReads = null;
    }
    _s.home = a;
    // One past the last, so that a second change within a second is still
    // a newer card.
    if (changed) _s.cardTime = max(sentOf(now()), cardTime + 1);
    await _changed();
    return changed;
  }

  /// The card of time `t` went to every contact.
  Future<void> setCardSent(int t) async {
    _s.cardSentTime = max(cardSentTime, t);
    await _changed();
  }

  /// The connected node's address: where the person writes from; null
  /// while it has none.
  Future<void> setNodeAddress(Address? a) async {
    _s
      ..nodeAddress = a
      ..nodeAt = sentOf(now());
    linked = true;
    await _changed();
  }

  /// The link to the node ended now.
  Future<void> unlinked() async {
    linked = false;
    _s.nodeAt = sentOf(now());
    await _changed();
  }

  /// A fetch of round `round` was sent to `home`: the rounds to another
  /// home before it are forgotten. Beside it the app keeps the `live`
  /// round, the newest under which a reply came, which the home may still
  /// be sending on while a later fetch is lost; while that is the round
  /// before, or there is none, the round before (spec "Mailbox", When the
  /// app fetches).
  Future<void> fetched(int round, Address home, {int? live}) async {
    final at = hex(home.id);
    if (_s.roundsAt != at) {
      _s
        ..rounds.clear()
        ..places.clear()
        ..roundsAt = at;
    }
    final i = live == null ? -1 : _s.rounds.indexOf(live);
    final keep = i >= 0 ? i : (_s.rounds.isEmpty ? -1 : 0);
    final kept = keep < 0 ? null : (_s.rounds[keep], _s.places[keep]);
    _s.rounds
      ..clear()
      ..addAll([round, ?kept?.$1]);
    _s.places
      ..clear()
      ..addAll([0, ?kept?.$2]);
    assert(_s.rounds.length <= keptRounds);
    await _changed();
  }

  /// What a fetch to `home` says came: the newest of the rounds kept at
  /// that home, the leave's among them, under which an item was taken,
  /// with the places taken; none if there is none (spec "Mailbox", What
  /// came).
  Came cameAt(Address home) {
    final at = hex(home.id);
    final kept = [
      if (_s.roundsAt == at)
        for (final (i, r) in _s.rounds.indexed) (r, _s.places[i]),
      if (leaving case final l? when hex(l.home.id) == at && l.round != null)
        (l.round!, l.places),
    ].where((r) => r.$2 != 0).toList()..sort((a, b) => b.$1.compareTo(a.$1));
    final newest = kept.firstOrNull;
    return newest == null ? Came.none : Came(newest.$1, newest.$2);
  }

  /// The item at `place` of round `round` was taken: stored, kept
  /// unopened or dropped by a rule. Saved after what took it, so that a
  /// place is never confirmed for an item the phone does not hold.
  Future<void> took(int round, int place) async {
    final bit = 1 << (place - 1);
    final i = _s.rounds.indexOf(round);
    final l = leaving;
    if (i >= 0) {
      _s.places[i] |= bit;
    } else if (l != null && l.round == round) {
      l.places |= bit;
    } else {
      return;
    }
    await _changed();
  }

  /// The summary of the fetch of `round` has come: if it is the latest
  /// fetch's, its count of the items the home has not sent, and whether
  /// the person is its owner, are current.
  Future<void> gotSummary(int round, RoundSummary o) async {
    if (rounds.isEmpty || round != rounds.first) return;
    _s
      ..remaining = o.remaining
      ..owner = o.owner
      ..homeReads = o.newest;
    await _changed();
  }

  /// Whether the home holds the person's key as its owner's, as the home
  /// said at the node or the app learnt otherwise.
  Future<void> setOwner(bool o) async {
    if (owner == o) return;
    _s.owner = o;
    await _changed();
  }

  /// Starts leaving `l`, or ends it with null.
  Future<void> setLeaving(Leaving? l) async {
    _s.leaving = l;
    await _changed();
  }

  /// The leaving's state changed.
  Future<void> leavingChanged() => _changed();

  List<LeftHome> get left => List.unmodifiable(_s.left);

  /// Whether the node `id` is a home left whose leave was not answered.
  LeftHome? leftAt(List<int> id) =>
      _s.left.where((l) => hex(l.home.id) == hex(id)).firstOrNull;

  /// Notes `l` as left without an answer, in place of what was noted of
  /// its node.
  Future<void> addLeft(LeftHome l) async {
    _s.left
      ..removeWhere((o) => hex(o.home.id) == hex(l.home.id))
      ..add(l);
    await _changed();
  }

  /// Forgets what was noted of the node `id` as left.
  Future<void> dropLeft(List<int> id) async {
    _s.left.removeWhere((l) => hex(l.home.id) == hex(id));
    await _changed();
  }
}

/// A home left whose leave was not answered, and the key it may still
/// hold.
class LeftHome {
  final Address home;
  final Uint8List key;
  LeftHome(this.home, List<int> key) : key = Uint8List.fromList(key);

  Map<String, dynamic> toJson() => {'home': home.toString(), 'key': hex(key)};

  static LeftHome fromJson(Map<String, dynamic> j) => LeftHome(
    Address.parse(j['home'] as String)!,
    parseHex(j['key'] as String)!,
  );
}

/// A home the person is leaving: its address and the key it holds. The
/// app fetches the mail it keeps, then tells it to forget the person
/// (spec "Mailbox", The owner's commands), as a home left behind would
/// keep their mail where nobody fetches it.
class Leaving {
  final Address home;
  final Uint8List key;

  /// The latest fetch from it, as `sent`, and when it was queued; null
  /// before the first.
  int? round;
  DateTime? at;

  /// What that fetch's summary said, once it came: the items it carries
  /// and those still kept after them.
  int? items;
  int remaining = 0;

  /// The places of that fetch's items taken, which the next fetch to the
  /// home confirms ([Me.cameAt]).
  int places = 0;

  /// The items of that fetch taken so far.
  int get got => _bits(places);

  static int _bits(int x) {
    var n = 0;
    for (; x != 0; x &= x - 1) {
      n++;
    }
    return n;
  }

  /// The rounds in a row, each waited out, that confirmed nothing: the
  /// second ends the fetches, as one round lost whole on the air would
  /// give up what a second fetch brings (spec "Mailbox", What came).
  int quiet = 0;

  /// The leave once sent, as `sent`, and when it was queued.
  int? leaveRound;
  DateTime? leaveAt;

  Leaving(this.home, List<int> key) : key = Uint8List.fromList(key);

  Map<String, dynamic> toJson() => {
    'home': home.toString(),
    'key': hex(key),
    'round': round,
    'at': at?.toIso8601String(),
    'items': items,
    'remaining': remaining,
    'places': places,
    'quiet': quiet,
    'leaveRound': leaveRound,
    'leaveAt': leaveAt?.toIso8601String(),
  };

  static Leaving fromJson(Map<String, dynamic> j) {
    DateTime? time(Object? t) => t == null ? null : DateTime.parse(t as String);
    return Leaving(
        Address.parse(j['home'] as String)!,
        parseHex(j['key'] as String)!,
      )
      ..round = j['round'] as int?
      ..at = time(j['at'])
      ..items = j['items'] as int?
      ..remaining = j['remaining'] as int
      ..places = j['places'] as int
      ..quiet = j['quiet'] as int
      ..leaveRound = j['leaveRound'] as int?
      ..leaveAt = time(j['leaveAt']);
  }
}
