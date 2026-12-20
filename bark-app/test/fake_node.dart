// A node in Dart that answers as the spec's "Phone link" says, for the
// app's tests, behind a fake Bluetooth (`fake_ble.dart`). Its network is
// invented:
// it hears relays, gives some messages back, and behind it is one
// person, the fake friend, who writes first and echoes every text sent
// to them, sealed as a real phone would. The fake friend has a home and
// writes from a node away from it, which moves between their messages.
// Somewhere away is the person's home node, whose mailbox answers a
// fetch as the spec's "Mailbox" says. Around it stand a few neighbours,
// one of each link quality and of each kind a map draws apart, all but
// one answering an ask with a status of their own, though a share of
// asks is lost as on a loaded channel; the relays a test names answer its
// burst, if it has a place. It takes
// a firmware update as the node does, and comes back from its reboot
// running the new version, which hears no one unless a test says so, so
// that the app's warning of a node that hears no one can be seen. Public
// unless its paired phone makes it private, it also takes guests' links, as the
// spec's "Phone link", Public, says.

import 'dart:async';
import 'dart:math';
import 'dart:typed_data';

import 'package:bark_app/app_layer.dart';
import 'package:bark_app/card.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/node_link.dart';
import 'package:crypto/crypto.dart' show sha256;
import 'package:sodium/sodium.dart';

/// An item of a public node's ring: its number, which orders the ring and
/// is the node's alone, and the message.
typedef RingItem = ({int number, InboxMessage message});

class FakeNode implements NodeLink {
  final DateTime Function() now;
  final Sodium sodium;

  /// The identity of the app it serves, whom the fake friend writes to.
  final Uint8List app;

  /// The mailbox key of the person's home away, if they have one.
  final SecureKey? mailbox;

  /// The numbers of the home's items a fetch confirmed came, and those of
  /// the last fetch's round, by place, as the mailbox keeps them until
  /// the next fetch says what came (spec "Mailbox", What came). Its ring
  /// erases nothing, so the round's items stay where they were.
  final Set<int> _homeCame = {};
  List<int> _homeRound = [];

  /// What the home away holds, item n at n − 1: one message the fake
  /// friend left there.

  late final List<Uint8List> homeRing = [
    _intro('Left at your home node while you were away.').payload,
  ];

  /// How long after taking a fetch its answer arrives.
  static const fetchAnswerAfter = Duration(seconds: 5);

  /// The fake friend's keys, the same at every start.
  late final Keys friend = Keys.fromSeed(
    sodium,
    List.generate(seedLen, (i) => 0xa0 + i),
  );

  /// The fake friend's card, with their home.
  late final PersonCard friendCard = PersonCard(
    friend.identity,
    friendHome,
    0,
    'Fake friend',
  );

  /// The fake friend's home node, `bark-fa4e00000002`.
  static final friendHome = Address(Position.fromDegrees(50.47, 30.50), [
    0xfa, 0x4e, 0, 0, 0, 2, //
  ]);

  /// The node the fake friend carries, `bark-fa4e00000003`, a block
  /// further north, about 110 m, at each of their messages.
  Address get friendAway => Address(
    Position.fromDegrees(50.40 + 0.001 * _friendWrote, 30.60),
    [0xfa, 0x4e, 0, 0, 0, 3],
  );

  /// `bark-fa4e00000001`.
  static final id = Uint8List.fromList([0xfa, 0x4e, 0, 0, 0, 1]);

  /// Its ID: [id], unless a test's other node has its own.
  Uint8List get nodeId => id;

  /// The fake's GPS fix.
  static final gps = Position.fromDegrees(50.45, 30.52);

  /// A relay's first rotation (spec "Channel at boot").
  static const firstRotation = Duration(seconds: 195);

  /// Relays the fake hears, spread over its first rotation.
  static const relaysHeard = 3;

  /// The fake's noise floor, the spec's figure (spec "Physical layer").
  static const floorDbm = -118;

  /// The packet formats the fake speaks, as its Neighbours page says
  /// them; a test may change them.
  Formats formats = const Formats(1);

  /// The neighbour table by slot, as the node keeps it, each with its
  /// age at the fake's start; a test may add more. The slots leave gaps,
  /// as a table does once some have left.
  final Map<int, Neighbour> neighbours = {
    0: _neighbour(1, 300, 0, -700, 4, proven: true),
    3: _neighbour(2, -150, 400, -1125, 9),
    7: _neighbour(3, -500, -250, -1150, 2, demoted: true),
    12: _neighbour(4, 80, -120, -950, 40, sleepy: true, mapPoint: true),
    21: _neighbour(5, -60, 650, -1080, 6, banned: true),
  };

  /// Neighbour `n`, `bark-fa4e000001nn`, `north` and `east` metres from
  /// the fake's GPS fix.
  static Neighbour _neighbour(
    int n,
    double north,
    double east,
    int rssiDdbm,
    int ageS, {
    bool proven = false,
    bool demoted = false,
    bool sleepy = false,
    bool mapPoint = false,
    bool banned = false,
  }) {
    // Metres per degree on the WGS-84 sphere of the mean radius, 6371 km.
    const perDeg = 6371000 * pi / 180;
    final lat = gps.latDeg + north / perDeg;
    final lon = gps.lonDeg + east / (perDeg * cos(gps.latDeg * pi / 180));
    return Neighbour(
      [0xfa, 0x4e, 0, 0, 1, n],
      Position.fromDegrees(lat, lon),
      rssiDdbm: rssiDdbm,
      ageS: ageS,
      proven: proven,
      demoted: demoted,
      sleepy: sleepy,
      mapPoint: mapPoint,
      banned: banned,
    );
  }

  int _neighboursFrom = 0;

  /// What each neighbour answers an ask with, by its ID in hex: one of
  /// each kind its screen names apart. The one left out never answers,
  /// as a neighbour whose question or answer is lost; a test may change
  /// them. Each has the address its heartbeats carry, a sleepy node's
  /// its anchor's (spec "Addresses").
  late final Map<String, NeighbourStatus> statuses = {
    _neighbourHex(1): NeighbourStatus(
      addressed: true,
      address: neighbours[0]!.position,
      usb: true,
      heard: 6,
      gpsCn0: 38,
      gpsAge: 0,
      strong: 4,
      proven: 3,
      version: 9,
      gathers: 10,
      blocks: 31,
      complete: 14,
      have: 40,
    ),
    _neighbourHex(2): NeighbourStatus(
      addressed: true,
      address: neighbours[3]!.position,
      heard: 3,
      strong: 1,
    ),
    _neighbourHex(3): NeighbourStatus(
      addressed: true,
      address: neighbours[7]!.position,
      carried: true,
      battery: 82,
      heard: 2,
      gpsCn0: 18,
      gpsAge: 20,
      version: 8,
    ),
    _neighbourHex(4): NeighbourStatus(
      addressed: true,
      address: neighbours[12]!.position,
      sleepy: true,
      anchored: true,
      battery: 57,
      heard: 4,
      strong: 2,
      proven: 1,
      version: 9,
    ),
  };

  static String _neighbourHex(int n) => hex([0xfa, 0x4e, 0, 0, 1, n]);

  /// The IDs, in hex, of the neighbours asked, in order.
  final List<String> asked = [];

  /// How long after an ask the answer arrives: half the second within
  /// which an answer comes (spec "Phone link", Ask).
  static const answerAfter = Duration(milliseconds: 500);

  /// One ask in this many is lost, the ask or its answer, as on a loaded
  /// channel, where the bench saw 4 answers to 12 asks (2026-11-09); 0
  /// loses none. Counted over the asks a neighbour answers, so a test
  /// knows which; a test may change it.
  int loseEvery = 3;
  int _answerable = 0;

  /// How many asks each neighbour, by its ID in hex, leaves unanswered
  /// before it answers again, as a sleepy node asleep through them; a
  /// test may set it.
  final Map<String, int> silentFor = {};

  /// The shortest wait a refusal tells, one ban (spec "Bans").
  static const ban = Duration(milliseconds: 1580);

  /// A frame and the ACK that takes it, the longest hand-over (spec
  /// "Bans"); the fake holds a message this long before its first hop
  /// takes it.
  static const handOver = Duration(microseconds: 155500);

  /// The wait it gives a message back with: 16 bans, told wait code 16
  /// (spec "Bans").
  static const givenBackWait = Duration(milliseconds: 16 * 1580);

  /// Every third message it takes is given back busy, and every fourth
  /// write finds it not ready, so both paths show; a test may set
  /// [busyEvery] to 0 for none.
  int busyEvery = 3;
  static const notReadyEvery = 4;

  /// Whether a message the app writes to `dst`, a text to the fake friend
  /// if `text` is not null, is taken and its search comes back with no
  /// way, a hand-over later, instead of arriving, told in Notices; a test
  /// may set it.
  bool Function(Address dst, TextRecord? text) noWayFor = (_, _) => false;

  /// How long after taking a message the echo arrives.
  static const echoAfter = Duration(seconds: 5);

  late DateTime _boot;
  Position? _mapPoint;

  /// A carried node's address is its live fix, which wanders; a sleepy
  /// node's is not its stored place either.
  bool carried = false;
  bool sleepy = false;
  bool externalPower = true;

  /// Whether it is sleepy with no relay in reach to anchor to; a test
  /// may set it.
  bool anchorless = false;

  /// Whether its GPS has a fix; without one and no map point it has no
  /// place. A test may change it.
  bool fixed = true;

  /// Whether, sleepy with an anchor, it knows the anchor's position, as
  /// once the anchor answered its ask (spec "Beats"); a test may clear
  /// it. Its address is then where its GPS puts it, as near the anchor.
  bool anchorKnown = true;

  /// It has a place: a fix or a map point.
  bool get _placed => fixed || _mapPoint != null;

  /// Sleepy, with an anchor: not in anchorless mode.
  bool get _anchored => sleepy && !anchorless;

  /// It takes a message from its app only with a place or an anchor
  /// (spec "Receiving DATA").
  bool get _takes => _placed || _anchored;

  /// The position of its address, if it has one (spec "Addresses").
  Position? get _address => _anchored
      ? (anchorKnown ? _mapPoint ?? _fix : null)
      : _placed
      ? _mapPoint ?? _fix
      : null;

  /// Its GPS's signal while it has a fix and is awake, in dB-Hz: an
  /// open sky's, about 40 (spec "Position").
  int gpsCn0 = 40;

  /// That reading's age code (spec "Neighbour status"); 0 is this minute.
  int gpsAge = 0;
  Position _fix = gps;

  /// A new GPS fix, notified as the node does.
  void walkTo(Position p) {
    _fix = p;
    _notify();
  }

  /// The time the phone gave, against the fake's own clock, and the
  /// offset; the fake has no GPS time.
  (int, DateTime)? _time;
  int _offsetMin = 0;

  /// The mailbox key it was given, kept across connections as in flash.
  Uint8List? homeKey;

  /// How often a write changed the key; the same key again changes
  /// nothing, as on the node.
  int homeKeyChanges = 0;
  int _relays = 0;

  /// Its live neighbours as Status counts them, sleepy ones too.
  int _heard = 0;
  bool _ready = true;

  /// It has no live neighbour left ([loseNeighbours]): it takes no message
  /// from its app until it hears one.
  bool _alone = false;

  /// The paired phone's place in the ring, the number of the item it last
  /// confirmed, kept in its record (spec "Phone link", Receiving).
  int _pairedAfter = 0;

  /// The paired phone's messages, oldest first: those with its record's
  /// tag after its place; none while no tag is written.
  Iterable<RingItem> get _pairedItems =>
      pairedTag == null ? const [] : _itemsFor(pairedTag, _pairedAfter);

  /// The fake friend's last `sent`, and how many messages they wrote.
  int _friendSent = 0;
  int _friendWrote = 0;
  int _writes = 0;
  int _taken = 0;

  /// The paired phone's link, which this fake is.
  final _Phone _pairedPhone = _Phone();
  var _closed = Completer<void>();
  final List<Timer> _timers = [];

  FakeNode({
    required this.now,
    required this.sodium,
    required List<int> app,
    this.mailbox,
  }) : app = Uint8List.fromList(app) {
    _boot = now();
    _hearNeighbours(Duration.zero);
    _place(_intro('Hello from the fake node.'));
    _place(_intro('A second message, waiting in the inbox.'));
  }

  /// The app's recipient tag at this node, which the fake friend's
  /// messages carry.
  late final int _appTag = recipientTag(sodium, app, nodeId);

  Address get _own => Address(_mapPoint ?? _fix, nodeId);

  late final SivKeys _pair = SivKeys.pair(sodium, app, friend.pair.secretKey);

  /// A header of the fake friend's next message: their clock, as a phone's
  /// `sent`, and the node they write from, which has moved since the
  /// last, so it is always named.
  Header _header() {
    _friendSent = max(sentOf(now()), _friendSent + 1);
    _friendWrote++;
    return Header(
      greater(friend.identity, app),
      _friendSent,
      address: friendAway,
    );
  }

  InboxMessage _message(Uint8List p) => InboxMessage(msgId(_own, p), p);

  /// The fake friend's first message, with their card.
  InboxMessage _intro(String text) => _message(
    sealIntro(
      sodium,
      app,
      _appTag,
      writePlain(_header(), [
        CardRecord(friendCard.encode()),
        TextRecord(text),
      ]),
    ),
  );

  /// The text of a message from the app to the fake friend, if it is one,
  /// with its `sent`.
  (int, TextRecord)? _textTo(Uint8List payload) {
    try {
      final plain = switch (formOf(payload)) {
        Form.boxed => openBox(_pair, payload),
        Form.introduction => openIntro(sodium, friend, payload),
        _ => null,
      };
      if (plain == null) return null;
      final (h, rs) = readPlain(plain);
      final t = rs.whereType<TextRecord>().firstOrNull;
      return t == null ? null : (h.sent, t);
    } on BadPayload {
      return null;
    }
  }

  /// The parts of the app's split texts the fake friend has, by the first
  /// part's `sent`.
  final Map<int, List<String?>> _partsIn = {};

  /// The whole text once the fake friend has every part of it.
  String? _whole(int sent, TextRecord t) {
    if (t.of == 1) return t.text;
    final parts = _partsIn[sent - t.part + 1] ??= List.filled(t.of, null);
    parts[t.part - 1] = t.text;
    if (parts.contains(null)) return null;
    _partsIn.remove(sent - t.part + 1);
    return parts.join();
  }

  /// The fake friend's echo of `text`, in parts if it needs them, as the
  /// app splits: the last part first and the rest an [echoAfter] later,
  /// so that a missing part shows.
  void _echo(String text) => _after(echoAfter, () {
    final room = maxAppPayload - boxOverhead - 5 - Address.len - 1;
    final parts = splitText(text, room);
    final n = parts.length;
    if (n > maxParts) return;
    final first = max(sentOf(now()), _friendSent + 1);
    _friendSent = first + n - 1;
    _friendWrote++;
    final sealed = [
      for (final (i, p) in parts.indexed)
        _message(
          sealBox(
            _pair,
            _appTag,
            writePlain(
              Header(
                greater(friend.identity, app),
                first + i,
                address: friendAway,
              ),
              [TextRecord(p, i + 1, n)],
            ),
          ),
        ),
    ];
    _place(sealed.last);
    if (n > 1) {
      _after(echoAfter, () => sealed.sublist(0, n - 1).forEach(_place));
    }
  });

  /// The home away's answer to a fetch, as its mailbox gives it: what
  /// came of the round before confirmed, the summary, how many come and
  /// how many stay marked, then the newest batch of the marked items,
  /// newest first. `home` is the
  /// node it was sent to.
  void _answerFetch(List<int> home, Uint8List payload) {
    if (!homeAnswers || formOf(payload) != Form.fetch) return;
    FakeHomeRecord? from;
    Fetch? f;
    for (final r in [...homeRecords, ...removedRecords]) {
      final k = SecureKey.fromList(sodium, r.key);
      try {
        f = Fetch.open(sodium, k, home, payload);
        from = r;
        break;
      } on BadPayload {
        continue;
      } finally {
        k.dispose();
      }
    }
    if (from == null || f == null || f.sent <= from.lastFetch) return;
    if (f.came.round != 0 && f.came.round == from.lastFetch) {
      for (final (i, n) in _homeRound.indexed) {
        if (f.came.places & (1 << i) != 0) _homeCame.add(n);
      }
    }
    from.lastFetch = f.sent;
    final key = SecureKey.fromList(sodium, from.key);
    final c = f.command;
    final removed = removedRecords.contains(from);
    final (outcome, list) = removed
        ? (Outcome.removed, null)
        : c == null
        ? (null, null)
        : _obey(from, c, f.sent);
    // Only the person's own record has items here; a command that takes
    // the sender's own key is answered by its summary alone.
    final own = from == homeRecords.firstOrNull && homeRecords.contains(from);
    final marked = [
      if (own)
        for (var n = homeRing.length; n >= 1; n--)
          if (!_homeCame.contains(n)) n,
    ];
    final batch = marked.take(maxReplies).toList();
    _homeRound = batch;
    final replies = [
      sealSummary(
        sodium,
        key,
        f.recipient,
        f.sent,
        RoundSummary(
          batch.length,
          marked.length - batch.length,
          owner: from.owner && homeRecords.contains(from),
          outcome: outcome,
          list: list,
        ),
      ),
      for (final (i, n) in batch.indexed)
        sealItem(sodium, key, f.recipient, f.sent, i + 1, homeRing[n - 1]),
    ];
    key.dispose();
    commands.add((c, outcome));
    if (losesAnswer(c)) return;
    _after(fetchAnswerAfter, () {
      for (final r in replies) {
        _place(_message(r));
      }
    });
  }

  /// The records of the home away, as its node keeps them: the person's
  /// own first, by [mailbox], its owner, then those a test or the owner's
  /// commands add (spec "Mailbox", The owner's commands).
  late final List<FakeHomeRecord> homeRecords = [
    if (mailbox != null)
      FakeHomeRecord(1, mailbox!.extractBytes(), name: 'Me', owner: true),
  ];

  /// The records of the home away whose home was removed: each keeps its
  /// key, a fetch under which is told so, until the key is added again
  /// or its place is needed (spec "Phone link", Pairing).
  final List<FakeHomeRecord> removedRecords = [];

  /// Whether the home away hears fetches; false for one out of reach.
  bool homeAnswers = true;

  /// Whether the answer to a fetch with this command, taken, is lost on
  /// its way.
  bool Function(Command? c) losesAnswer = (_) => false;

  /// Each command the home away took, with what it did.
  final List<(Command?, Outcome?)> commands = [];

  /// Runs `c` from `from` as the home's node does: what it did, and for a
  /// list the records.
  (Outcome, List<PhoneRecord>?) _obey(
    FakeHomeRecord from,
    Command c,
    int sent,
  ) {
    if (c is! LeaveCommand && !from.owner) return (Outcome.notAllowed, null);
    FakeHomeRecord? numbered(int n) =>
        homeRecords.where((r) => r.number == n).firstOrNull;
    switch (c) {
      case AddCommand(:final key, :final tag, :final name):
        if (homeRecords.any((r) => hex(r.key) == hex(key))) {
          return (Outcome.already, null);
        }
        final was = removedRecords
            .where((r) => hex(r.key) == hex(key))
            .firstOrNull;
        if (was == null && homeRecords.length == maxPhones) {
          return (Outcome.full, null);
        }
        if (was != null) {
          removedRecords.remove(was);
        } else if (homeRecords.length + removedRecords.length == maxPhones) {
          removedRecords.removeAt(0);
        }
        final n =
            was?.number ??
            [
                  ...homeRecords,
                  ...removedRecords,
                ].map((r) => r.number).fold(0, max) +
                1;
        homeRecords.add(
          FakeHomeRecord(n, key, tag: tag, name: name)
            ..lastFetch = max(was?.lastFetch ?? 0, sent),
        );
        return (Outcome.ok, null);
      case RemoveCommand(:final number):
        final r = numbered(number);
        if (r == null) return (Outcome.noSuchHome, null);
        homeRecords.remove(r);
        removedRecords.add(r..owner = false);
        return (Outcome.ok, null);
      case HandOverCommand(:final number):
        final r = numbered(number);
        if (r == null) return (Outcome.noSuchHome, null);
        for (final o in homeRecords) {
          o.owner = o == r;
        }
        return (Outcome.ok, null);
      case ListCommand():
        return (
          Outcome.ok,
          [
            for (final r in homeRecords)
              PhoneRecord(
                number: r.number,
                home: true,
                mine: r == from,
                owner: r.owner,
                tag: r.tag,
                day: 330,
                name: r.name,
              ),
          ],
        );
      case LeaveCommand():
        homeRecords.remove(from);
        // The home away is this node's mailbox: it holds the key no more.
        if (homeKey case final k? when hex(k) == hex(from.key)) homeKey = null;
        return (Outcome.ok, null);
    }
  }

  /// Learns [relaysHeard] neighbours over the first rotation of a boot
  /// `at` from now: relays, or sleepy nodes alone if `sleepy`.
  void _hearNeighbours(Duration at, {bool sleepy = false}) {
    final step = firstRotation ~/ (relaysHeard + 1);
    final from = _timers.length;
    for (var i = 1; i <= relaysHeard; i++) {
      _after(at + step * i, () {
        _heard++;
        if (!sleepy) _relays++;
      });
    }
    _after(at + firstRotation, () {});
    _learning = _timers.sublist(from);
  }

  /// The timers of the relays being learnt, which a reboot stops.
  List<Timer> _learning = [];

  /// Runs `f` after `d`, then notifies the status.
  void _after(Duration d, void Function() f) {
    _timers.add(
      Timer(d, () {
        f();
        _notify();
      }),
    );
  }

  /// Notifies the status after a test changed what it says.
  void changed() => _notify();

  void _notify() {
    if (_pairedPhone.connected) _pairedPhone.status.add(_now());
    for (final g in guests) {
      g._phone.status.add(_statusOf(g));
    }
  }

  Status _now() => _statusOf(this);

  /// Status as the phone `p` reads it: on a public node ready for the
  /// phone whose turn it is alone, and a guest's inbox count 0 (spec
  /// "Phone link", Status).
  Status _statusOf(Object p) {
    final left = firstRotation - now().difference(_boot);
    final g = p is FakeGuest ? p : null;
    return Status(
      ready: _ready && !_alone && _takes && (!public || _turn == p),
      externalPower: externalPower,
      sleepy: sleepy,
      carried: carried,
      mapPoint: _mapPoint != null,
      booting: left > Duration.zero,
      anchorless: anchorless,
      relays: _relays,
      heard: _heard,
      bootLeftS: _ceilS(left),
      address: _address,
      inbox: g == null ? min(_pairedItems.length, 255) : 0,
      installing: (installing ?? 0) & 0xffff,
      phones: g == null ? _phonesNow : 0,
      gpsCn0: fixed && !sleepy ? gpsCn0 : 0,
      gpsAge: fixed && !sleepy ? gpsAge : gpsAgeNone,
    );
  }

  /// Status's `phones`, which moves whenever what Phones lists changes.
  int _phones = 0;
  String? _listed;

  int get _phonesNow {
    final l = records.map((r) => hex(r.encode())).join();
    if (_listed != null && l != _listed) _phones = (_phones + 1) & 0xff;
    _listed = l;
    return _phones;
  }

  static int _ceilS(Duration d) => d <= Duration.zero
      ? 0
      : (d.inMicroseconds + Duration.microsecondsPerSecond - 1) ~/
            Duration.microsecondsPerSecond;

  /// What was last given back with each sender tag, until a message with
  /// that tag is taken (spec "Phone link", Sending, Given back): the paired
  /// phone's, and the guests' by their recipient tags' bits, kept whatever
  /// links come and go.
  (int, DateTime, Why)? _pairedGiven;
  final _guestsGiven = <int, (int, DateTime, Why)>{};

  /// The bit of the guests' 64 that `g`'s messages go with, none until
  /// it writes Recipient.
  static int? _bitOf(FakeGuest g) => g.tag == null ? null : g.tag! % 64;

  /// The value of the sender tag of `p`, this fake for the paired phone
  /// or a guest.
  (int, DateTime, Why)? _givenOf(Object p) =>
      p is FakeGuest ? _guestsGiven[_bitOf(p)] : _pairedGiven;

  void _setGiven(Object p, (int, DateTime, Why)? v) {
    if (p is! FakeGuest) {
      _pairedGiven = v;
    } else if (_bitOf(p) case final bit?) {
      v == null ? _guestsGiven.remove(bit) : _guestsGiven[bit] = v;
    }
  }

  GivenBack? _givenBackNow([Object? p]) {
    final g = _givenOf(p ?? this);
    if (g == null) return null;
    final (id, until, why) = g;
    final wait = why == Why.busy ? _ceilS(until.difference(now())) : 0;
    return GivenBack(id, wait, why);
  }

  Future<T> _answer<T>(T Function() f) async {
    if (!_pairedPhone.connected) throw StateError('not connected');
    return f();
  }

  @override
  Future<NodeInfo> readNode() => _answer(() => _info);

  @override
  Future<void> subscribe() => _answer(() {});

  @override
  Future<Status> readStatus() => _answer(_now);

  @override
  Future<GivenBack?> readGivenBack() => _answer(_givenBackNow);

  @override
  Future<List<Notice>> readNotices() =>
      _answer(() => [..._pairedPhone.notices]);

  /// Tells the paired phone, by Notices, what became of its message `id`
  /// (spec "Phone link", Sending, Notices).
  void notice(int id, NoticeKind kind) => _notice(_pairedPhone, id, kind);

  /// Tells the guests, by their one list, what became of a guest's
  /// message `id`, whether or not its link is up.
  void noticeToGuests(int id, NoticeKind kind) => _notice(null, id, kind);

  /// The guests' one list, newest first, kept in RAM whatever links come
  /// and go; any guest's link reads it whole.
  final List<Notice> guestNotices = [];

  /// Puts an entry first in the list of `phone`, the paired one's, or for
  /// null the guests', and notifies the links that read it.
  void _notice(_Phone? phone, int id, NoticeKind kind) {
    final list = phone?.notices ?? guestNotices;
    list.insert(0, Notice(id, kind));
    if (list.length > Notice.most) list.removeLast();
    for (final p
        in phone == null ? [for (final g in guests) g._phone] : [phone]) {
      if (p.connected) p.told.add([...list]);
    }
  }

  /// The paired phone's message `id`, whenever it was taken, found no
  /// way, as a search that comes back minutes later does.
  void noWay(int id) => _noWay(_pairedPhone, id);

  void _noWay(_Phone? phone, int id) {
    _searched.add(id);
    _notice(phone, id, NoticeKind.noWay);
  }

  /// Each message ID taken, and its notify bit, as its Send's first byte
  /// said.
  final Map<int, bool> notifies = {};

  @override
  Future<InboxMessage?> readInbox() =>
      _answer(() => _pairedItems.firstOrNull?.message);

  /// Confirms `id` and every message before it, looked for from the
  /// oldest on (spec "Phone link", Receiving).
  @override
  Future<void> confirm(int id) => _answer(() {
    _confirm(_pairedItems, id, (n) => _pairedAfter = n);
    _notify();
    _loseConfirmAnswer(close);
  });

  /// The next confirmation a phone writes, the paired one's or a guest's,
  /// is taken, and the link ends before the phone hears so; a test may
  /// set it.
  bool loseNextConfirmAnswer = false;

  /// What the next confirmation a phone writes fails with, as a 0x13 from
  /// a node that no longer holds the message just read; a test may set it.
  Object? nextConfirmFault;

  /// How many of the next confirmations are answered 0x0E, not finished
  /// in time, the place not moved, or with [alwaysSlow] every one; a test
  /// may set them (spec "Phone link", Receiving).
  int slowConfirms = 0;
  bool alwaysSlow = false;

  /// The next confirmation's message was confirmed first by another phone
  /// of the person: the place is past it already, and it is answered
  /// 0x13; a test may set it.
  bool confirmedFirst = false;

  /// Answers a confirmation of `id` among a phone's `items`, moving its
  /// place with `move`.
  void _confirm(Iterable<RingItem> items, int id, void Function(int) move) {
    final e = nextConfirmFault;
    nextConfirmFault = null;
    if (e != null) throw e;
    if (alwaysSlow || slowConfirms > 0) {
      if (slowConfirms > 0) slowConfirms--;
      throw const AttException(AttError.unlikelyError);
    }
    final i = items.where((i) => i.message.msgId == id).firstOrNull;
    if (i == null) throw const AttException(AttError.valueNotAllowed);
    move(i.number);
    if (confirmedFirst) {
      confirmedFirst = false;
      throw const AttException(AttError.valueNotAllowed);
    }
  }

  void _loseConfirmAnswer(Future<void> Function() close) {
    if (!loseNextConfirmAnswer) return;
    loseNextConfirmAnswer = false;
    close();
    throw StateError('the link ended before the answer');
  }

  @override
  Future<void> send(Uint8List value) async {
    final id = await _answer(() {
      final id = _send(this, value);
      if (!loseNextAnswer) return id;
      // Taken, and the link ends before its answer reaches the phone.
      loseNextAnswer = false;
      close();
      throw StateError('the link ended before the answer');
    });
    final why = giveBackBeforeAnswer;
    final noWayFirst = noWayBeforeAnswer;
    if (why == null && !noWayFirst) return;
    // Given back or told, and notified, before the write's answer reaches
    // the phone, as Bluetooth may order them.
    giveBackBeforeAnswer = null;
    noWayBeforeAnswer = false;
    if (why != null) giveBack(id, why);
    if (noWayFirst) noWay(id);
    await Future<void>.delayed(const Duration(milliseconds: 10));
  }

  /// The next message the paired phone writes is taken and given back for
  /// this, the notification coming before the write's answer; a test may
  /// set it.
  Why? giveBackBeforeAnswer;

  /// The next message the paired phone writes is taken and its no way
  /// told, the notification coming before the write's answer; a test may
  /// set it.
  bool noWayBeforeAnswer = false;

  /// The next message the paired phone writes is taken, and the link ends
  /// before the phone hears so; a test may set it.
  bool loseNextAnswer = false;

  /// How many times each message ID was written, taken or not.
  final Map<int, int> writesOf = {};

  /// The IDs whose search came back with no way: the relays that searched
  /// keep their records, so the same ID again is taken and goes nowhere,
  /// and nothing comes back of it.
  final Set<int> _searched = {};

  /// How many of the next Sends are answered 0x0E, not taken in time and
  /// never taken later; a test may set it (spec "Phone link", The
  /// service).
  int lateSends = 0;

  /// A Send from the phone `p`, this fake for the paired phone or a guest;
  /// the ID of the message taken.
  int _send(Object p, Uint8List value) {
    if (value.length < 1 + Address.len ||
        value.length > 1 + Address.len + maxPayload) {
      throw const AttException(AttError.invalidLength);
    }
    if (value[0] > 1) throw const AttException(AttError.valueNotAllowed);
    final notify = value[0] == 1;
    value = value.sublist(1);
    // On a public node the turn is Ready: a Send out of turn asks for it,
    // and is answered not ready, as when the node takes none, unless the
    // turn passes to it at once.
    if (public) {
      _ask(p);
      if (_turn != p) {
        _notify();
        throw const AttException(AttError.notReady);
      }
    }
    final phone = _phoneOf(p);
    final dst = Address(
      Position.decode(value),
      value.sublist(Position.wireLen, Address.len),
    );
    final payload = value.sublist(Address.len);
    final id = msgId(dst, payload);
    writesOf[id] = (writesOf[id] ?? 0) + 1;
    notifies[id] = notify;
    if (lateSends > 0) {
      lateSends--;
      throw const AttException(AttError.unlikelyError);
    }
    _writes++;
    if (_alone || !_ready || !_takes || _writes % notReadyEvery == 0) {
      // As when the bucket empties between the status the app read and
      // its write: not ready for one ban.
      if (_ready && !_alone && _takes) {
        _ready = false;
        _since = null;
        _notify();
        _freeAfter(ban);
      }
      throw const AttException(AttError.notReady);
    }
    _taken++;
    _ready = false;
    _since = null;
    // Emptied without a notification, as the firmware does.
    _setGiven(p, null);
    _passTurn();
    _notify();
    if (_searched.contains(id)) {
      _freeAfter(handOver);
    } else if (noWayFor(dst, p == this ? _textTo(payload)?.$2 : null)) {
      _freeAfter(handOver);
      final list = p == this ? phone : null;
      _after(handOver, () => _noWay(list, id));
    } else if (busyEvery > 0 && _taken % busyEvery == 0) {
      _after(handOver, () => _giveBack(p, id, givenBackWait, Why.busy));
      _freeAfter(handOver + givenBackWait);
    } else {
      _freeAfter(handOver);
      if (p != this) return id;
      _answerFetch(dst.id, payload);
      // Once its first hop has it, unless it was given back meanwhile
      // ([loseNeighbours]).
      _after(handOver, () {
        if (_pairedGiven?.$1 == id) return;
        final got = _textTo(payload);
        final text = got == null ? null : _whole(got.$1, got.$2);
        if (text != null) _echo('Echo: $text');
      });
    }
    return id;
  }

  _Phone _phoneOf(Object p) => p is FakeGuest ? p._phone : _pairedPhone;

  /// Gives back the message `id` of `p`, this fake for the paired phone
  /// or a guest, and notifies each link of its sender tag: a guest's,
  /// that of any guest whose recipient tag has the bit.
  void _giveBack(Object p, int id, Duration wait, Why why) {
    _setGiven(p, (id, now().add(wait), why));
    final links = p is FakeGuest
        ? [
            for (final g in guests)
              if (_bitOf(g) != null && _bitOf(g) == _bitOf(p)) g,
          ]
        : [this];
    for (final l in links) {
      final phone = _phoneOf(l);
      if (phone.connected) phone.given.add(_givenBackNow(l));
    }
  }

  /// Gives the paired phone's message `id` back for `why`, whenever it
  /// was taken, as a search that comes back minutes later does; busy with
  /// [givenBackWait]. The value stays until the next message is taken.
  void giveBack(int id, Why why) =>
      _giveBack(this, id, why == Why.busy ? givenBackWait : Duration.zero, why);

  /// Its last live neighbour is gone: it gives back the message `held`,
  /// if one, for no neighbour, and takes none until [hearNeighbour].
  void loseNeighbours({int? held}) {
    _alone = true;
    _heard = 0;
    _relays = 0;
    _notify();
    if (held != null) giveBack(held, Why.noNeighbour);
  }

  /// Gives the guest `g` its message `id` back for `why`, whether or not
  /// its link is up.
  void giveBackTo(FakeGuest g, int id, Why why) =>
      _giveBack(g, id, why == Why.busy ? givenBackWait : Duration.zero, why);

  /// It gives back the message `held` for no neighbour though it still
  /// hears some, none of which took it, and takes nothing for `wait`.
  void noneTookIt(int held, Duration wait) {
    giveBack(held, Why.noNeighbour);
    _ready = false;
    _since = null;
    _notify();
    _freeAfter(wait);
  }

  /// Its anchor missed its last heartbeat: it counts no neighbour heard,
  /// but keeps the anchor and takes messages still.
  void anchorSilent() {
    _heard = 0;
    _notify();
  }

  /// It hears a neighbour again, and takes messages.
  void hearNeighbour() {
    _alone = false;
    _heard = 1;
    _relays = 1;
    _notify();
  }

  /// The phones connected, in the order of their links: the paired phone's,
  /// this fake, and the guests'.
  final List<Object> _links = [];

  /// The phone whose turn it is on a public node, for which alone Ready is
  /// set; null with no phone connected (spec "Phone link", Sending).
  Object? _turn;

  /// Since when the phone whose turn it is has had Ready.
  DateTime? _since;

  /// The phones that asked for the turn, by a Send out of turn, and have
  /// not had it since.
  final Set<Object> _asked = {};

  /// Counts the turn's changes, so that a check a ban later sees whether
  /// it still stands.
  int _turnGen = 0;

  bool _wants(Object p) => _asked.contains(p);

  /// The phone the turn goes to from the one that has it, or that stood at
  /// `at` in [_links]: the next that wants it, coming round to the holder
  /// last, else the holder, else the next connected.
  Object? _nextTurn([int? at]) {
    final from = at ?? (_turn == null ? -1 : _links.indexOf(_turn!));
    final order = [
      for (var i = 1; i <= _links.length; i++)
        _links[(from + i) % _links.length],
    ];
    return order.where(_wants).firstOrNull ??
        (_links.contains(_turn) ? _turn : order.firstOrNull);
  }

  bool get _othersWant => _links.any((p) => p != _turn && _wants(p));

  /// Gives the turn to `p`, which wants it no more.
  void _give(Object? p) {
    if (p != null) _asked.remove(p);
    _turn = p;
    _since = _ready && p != null ? now() : null;
    _turnGen++;
    _idleCheck();
  }

  void _passTurn() => _give(_nextTurn());

  /// A phone that has had Ready for a ban while another wants the turn
  /// passes it on; with nobody else wanting it, it keeps it.
  void _idleCheck() {
    final since = _since;
    if (!public || !_ready || since == null || !_othersWant) return;
    final left = since.add(ban).difference(now());
    if (left <= Duration.zero) {
      _passTurn();
      return;
    }
    final gen = _turnGen;
    _after(left, () {
      if (_turnGen == gen) _idleCheck();
    });
  }

  void _joined(Object p) {
    _links.add(p);
    if (_turn == null) _give(p);
  }

  void _gone(Object p) {
    final at = _links.indexOf(p);
    _links.remove(p);
    _asked.remove(p);
    if (_turn != p) {
      _idleCheck();
      return;
    }
    _turn = null;
    _give(_nextTurn(at - 1));
  }

  /// A Send from `p`: out of turn, it asks for it, which may pass to it
  /// now.
  void _ask(Object p) {
    if (_turn == p) return;
    _asked.add(p);
    _idleCheck();
  }

  /// Takes messages again after `d`; Ready comes back for the phone
  /// whose turn it is.
  void _freeAfter(Duration d) {
    _after(d, () {
      _ready = true;
      _since = _turn == null ? null : now();
      _turnGen++;
      _idleCheck();
    });
  }

  @override
  Future<void> setMapPoint(Position? p) => _answer(() {
    _mapPoint = p;
    _notify();
  });

  @override
  Future<void> setClock(int utcS, int offsetMin) => _answer(() {
    encodeClock(utcS, offsetMin);
    _time = (utcS, now());
    _offsetMin = offsetMin;
  });

  @override
  Future<NodeTime> readClock() => _answer(() {
    final t = _time;
    if (t == null) return NodeTime(0, _offsetMin, TimeSource.none);
    return NodeTime(
      t.$1 + now().difference(t.$2).inSeconds,
      _offsetMin,
      TimeSource.phone,
    );
  });

  /// Home as the node serves it; the fake has no ring, so its numbers
  /// are 0. A node whose flash fails is nobody's home, and refuses a key,
  /// while its records keep theirs.
  @override
  Future<void> setHome(HomeSet? set) => _answer(() {
    final key = set?.key;
    if (key != null && key.length != mailboxKeyLen) {
      throw const AttException(AttError.invalidLength);
    }
    if (key != null && flashFails) {
      throw const AttException(AttError.notReady);
    }
    if (set != null) _start(set);
    String? held(List<int>? k) => k == null ? null : hex(k);
    if (held(key) != held(homeKey)) {
      homeKey = key == null ? null : Uint8List.fromList(key);
      homeKeyChanges++;
      _notify();
    }
    // A key set takes the empty seat; a home removed takes its mark.
    final seat = !others.any((r) => r.owner);
    final owner = key != null && (mineOwner || seat);
    if (owner != mineOwner) {
      mineOwner = owner;
      _notify();
    }
  });

  /// A key set starts its record's last fetch at the write's `sent`, never
  /// lowering it, so that no fetch from before is taken (spec "Phone
  /// link", Settings): the fake's home away is the node's mailbox, and a
  /// key it no longer holds comes back as a record of its own.
  void _start(HomeSet set) {
    final r = homeRecords.where((r) => hex(r.key) == hex(set.key)).firstOrNull;
    if (r != null) {
      r.lastFetch = max(r.lastFetch, set.sent);
      return;
    }
    final n = homeRecords.map((r) => r.number).fold(0, max) + 1;
    homeRecords.insert(
      0,
      FakeHomeRecord(n, set.key, owner: !homeRecords.any((r) => r.owner))
        ..lastFetch = set.sent,
    );
  }

  /// This phone's record holds the owner's mark (spec "Phone link", The
  /// node's owner).
  bool mineOwner = false;

  @override
  Future<NodeHome> readHome() => _answer(
    () => NodeHome(
      !flashFails && (homeKey != null || others.any((r) => r.home)),
      0,
      0,
      mine: !flashFails && homeKey != null,
    ),
  );

  /// How many times the table was read from its first slot.
  int tableReads = 0;

  @override
  Future<void> setNeighboursFrom(int slot) => _answer(() {
    _neighboursFrom = slot & 0xff;
    if (_neighboursFrom == 0) tableReads++;
  });

  /// How long after a read of Neighbours its page arrives, built as the
  /// read reached the node, as over a slow link; a test may set it.
  Duration pageAfter = Duration.zero;

  /// A page as the node builds it; ages run on from those in the table
  /// and start again every heartbeat interval, 10 s.
  @override
  Future<NeighbourPage> readNeighbours() async {
    final page = await _page();
    if (pageAfter > Duration.zero) await Future<void>.delayed(pageAfter);
    return page;
  }

  Future<NeighbourPage> _page() => _answer(() {
    final slots = neighbours.keys.where((k) => k >= _neighboursFrom).toList()
      ..sort();
    final next = slots.length > NeighbourPage.perPage
        ? slots[NeighbourPage.perPage]
        : 0;
    final up = now().difference(_boot).inSeconds % 10;
    // Zero while it knows no position to read them near (spec "Positions
    // on the wire").
    final knows = _placed || _address != null;
    return NeighbourPage(
      floorDbm,
      next,
      // A sleepy node's too, which is where it last stood.
      _mapPoint ?? (fixed ? _fix : const Position(0, 0)),
      [
        for (final s in slots.take(NeighbourPage.perPage))
          neighbours[s]!.withAge(
            neighbours[s]!.ageS + up,
            at: knows ? null : const Position(0, 0),
          ),
      ],
      formats: formats,
    );
  });

  /// The firmware image's version it runs.
  int image = 1;

  /// The link version it speaks: this app's, unless a test gives it a
  /// later one, which only adds to what this app reads.
  int version = linkVersion;

  /// On battery at or below the low level: a commit, and a reboot into a
  /// swap, are refused (spec "Phone link", Updates).
  bool lowBattery = false;

  /// For a test: every this many pieces written, one is lost, as the
  /// node's host drops a PDU its full queue has no room for.
  int? dropEvery;
  int _pieces = 0;

  /// For a test: the link is lost once this many pieces are written.
  int? closeAfterPieces;

  /// For a test: once this many pieces are written, another phone begins
  /// an image of this header, which the node takes in place of the one
  /// sent or refuses as it would this phone's begin.
  int? otherBeginsAfterPieces;
  Uint8List? otherHeader;

  /// What the node answered the other phone's begin: why it was refused,
  /// or null if it was taken.
  Refusal? otherRefused;

  /// For a test: the flash fails under the piece of this count, and the
  /// node forgets the image, refused for the flash.
  int? flashFailsAtPiece;

  /// For a test: the link's end at a reboot overtakes the answer, and
  /// the write fails with Android's catch-all GATT error 133, as on the
  /// bench.
  bool rebootAnswerLost = false;

  /// For a test: the battery falls to the low level after the reboot's
  /// answer, before the swap: the node drops the reboot, ends the link,
  /// and still holds the image committed, refused for the battery.
  bool rebootDropped = false;

  /// Pieces the app has written, those lost among them.
  int get piecesWritten => _pieces;

  /// How long it is away at a reboot into a new image, as a node is.
  static const swapTime = swapAway;

  /// Whether the image an update brings hears the relays around it. Not
  /// in the demo, so that the person sees what the app says of a node
  /// that hears no one after an update (spec "Phone link", Updates).
  bool hearsAfterUpdate = false;

  /// With [hearsAfterUpdate], the nodes it hears are sleepy alone: it
  /// knows no relay, yet its radio works.
  bool onlySleepyAfterUpdate = false;

  /// The update: the header taken, the bytes held, and whether committed.
  Uint8List? _staging;

  /// The image header the node has staged, if any.
  Uint8List? get staged => _staging;

  /// How many begins the node was written, from any phone, refused ones
  /// among them.
  int begins = 0;
  final List<int> _held = [];
  bool _committed = false;
  Refusal? _refused;
  DateTime? _backAt;

  static int _le32(List<int> b, int at) =>
      b[at] | (b[at + 1] << 8) | (b[at + 2] << 16) | (b[at + 3] << 24);

  int get _length => _le32(_staging!, 12);

  @override
  Future<UpdateProgress> readUpdate() => _answer(() {
    final h = _staging;
    if (h == null) return UpdateProgress(UpdateState.idle, refused: _refused);
    return UpdateProgress(
      _committed
          ? UpdateState.committed
          : _held.length == _length
          ? UpdateState.staged
          : UpdateState.receiving,
      refused: _refused,
      held: _held.length,
      version: _le32(h, 8),
      hash: h.sublist(16, 48),
    );
  });

  Never _refuse(Refusal r) {
    _refused = r;
    throw const AttException(AttError.refused);
  }

  @override
  Future<void> writeUpdate(Uint8List value) => _answer(() {
    if (value.isEmpty) throw const AttException(AttError.invalidLength);
    switch (value[0]) {
      case 0 when value.length == 1 + FirmwareImage.headerLen:
        _begin(value.sublist(1));
      case 1 when value.length == 1:
        if (_staging == null || _committed) _refuse(Refusal.incomplete);
        if (_held.length != _length) _refuse(Refusal.incomplete);
        if (lowBattery) _refuse(Refusal.battery);
        if (hex(sha256.convert(_held).bytes) !=
            hex(_staging!.sublist(16, 48))) {
          _staging = null;
          _held.clear();
          _refuse(Refusal.hash);
        }
        _committed = true;
        _refused = null;
      case 2 when value.length == 1:
        if (_committed && lowBattery) _refuse(Refusal.battery);
        if (rebootDropped) {
          _refused = Refusal.battery;
          scheduleMicrotask(close);
          return;
        }
        _reboot();
        if (rebootAnswerLost) throw const AttException(0x85);
      case 0 || 1 || 2:
        throw const AttException(AttError.invalidLength);
      default:
        throw const AttException(AttError.valueNotAllowed);
    }
  });

  /// A begin of the image header `h`: checked first, so that one refused
  /// leaves an image staged before as it was, and only then the image
  /// staged before forgotten.
  void _begin(Uint8List h) {
    begins++;
    if (_committed) _refuse(Refusal.busy);
    if (String.fromCharCodes(h.sublist(0, 4)) != 'bark' || h[4] != 2) {
      _refuse(Refusal.header);
    }
    if (_le32(h, 8) <= image) _refuse(Refusal.version);
    // A node verifies each slot's Ed25519 signature; the fake takes a
    // header with any slot naming a key as signed.
    if (![for (var s = 0; s < 2; s++) h[80 + 65 * s]].any((k) => k != 0)) {
      _refuse(Refusal.signature);
    }
    _staging = h;
    _held.clear();
    _refused = null;
  }

  @override
  Future<void> writePiece(Uint8List value) => _answer(() {
    if (value.length <= pieceHeader) {
      throw const AttException(AttError.invalidLength);
    }
    _pieces++;
    if (_pieces == closeAfterPieces) scheduleMicrotask(close);
    final drop = dropEvery;
    if (drop != null && _pieces % drop == 0) return;
    if (_pieces == otherBeginsAfterPieces) {
      // The other phone's begin, on its own link, comes before this piece.
      try {
        _begin(otherHeader!);
        otherRefused = null;
      } on AttException {
        otherRefused = _refused;
      }
    }
    if (_pieces == flashFailsAtPiece) {
      _staging = null;
      _held.clear();
      _refused = Refusal.flash;
      return;
    }
    final at = (value[0] << 24) | (value[1] << 16) | (value[2] << 8) | value[3];
    final bytes = value.sublist(pieceHeader);
    if (_staging == null ||
        _committed ||
        at != _held.length ||
        at + bytes.length > _length) {
      return;
    }
    _held.addAll(bytes);
  });

  @override
  Future<void> hurry() => _answer(() {});

  /// The version of an image it gathered over the mesh and is about to
  /// install, as a node says until the reboot (spec "Updates over the
  /// mesh", the install).
  int? installing;

  /// For a test: it has gathered `version` over the mesh and is about to
  /// install it, and tells its phones.
  void gathered(int version) {
    installing = version;
    _notify();
  }

  /// For a test: it has closed and reboots into the image it gathered,
  /// ending its links as a node does.
  void install() {
    final version = installing!;
    installing = null;
    _reboot(gathered: version);
  }

  /// Ends the link and resets; a committed image, or one `gathered` over
  /// the mesh, runs once the swap is over, until then the fake takes no
  /// connection.
  void _reboot({int? gathered}) {
    final swaps = _committed || gathered != null;
    final version = gathered ?? (_committed ? _le32(_staging!, 8) : image);
    _staging = null;
    _held.clear();
    _committed = false;
    _refused = null;
    _backAt = now().add(swaps ? swapTime : Duration.zero);
    image = version;
    if (swaps) {
      // A boot: its first rotation again, and the relays learnt anew.
      _boot = _backAt!;
      _relays = 0;
      _heard = 0;
      for (final t in _learning) {
        t.cancel();
      }
      if (hearsAfterUpdate) {
        _hearNeighbours(swapTime, sleepy: onlySleepyAfterUpdate);
      }
    }
    scheduleMicrotask(close);
  }

  @override
  Future<void> setRecipient(int tag, String name) => _answer(() {
    final r = _takeRecipient(encodeRecipient(tag, name), this);
    pairedTag = r.tag;
    pairedName = r.name;
  });

  /// Recipient as the node takes it from `phone`: one that, by the
  /// versions it writes, it and the node do not serve each other is
  /// answered 0x82 and its link ended (spec "Phone link", Versions).
  ({int tag, int version, int oldest, String name}) _takeRecipient(
    Uint8List v,
    NodeLink phone,
  ) {
    final r = decodeRecipient(v);
    if (r.version < oldest || version < r.oldest) {
      scheduleMicrotask(phone.close);
      throw const AttException(AttError.incompatible);
    }
    _notify();
    return r;
  }

  /// The oldest link version whose apps it serves.
  int oldest = linkVersion;

  /// Whether its external flash fails, Node's faults bit 0: at boot, set
  /// before the phone links, or as its mailbox stops while linked.
  bool flashFails = false;

  /// Node as a phone reads it.
  NodeInfo get _info => NodeInfo(
    nodeId,
    image,
    version: version,
    oldest: oldest,
    room: room,
    flashFails: flashFails,
  );

  /// The records of the node's other phones, each another person's phone,
  /// a home one left behind, or both, which a test sets (spec "Phone
  /// link", Pairing, Phones). This phone's own is made of [paired],
  /// [homeKey], [pairedTag] and [pairedName], numbered [ownNumber].
  final List<PhoneRecord> others = [];

  /// The number of this phone's record.
  int ownNumber = 1;

  /// The name this phone's person wrote to Recipient.
  String pairedName = '';

  /// Today as a record counts it ([dayOf]).
  int get _today => now().toUtc().difference(DateTime.utc(2026)).inDays + 1;

  /// The records as Phones lists them, this phone's first while it holds
  /// a bond or a home.
  List<PhoneRecord> get records => [
    if (paired || homeKey != null)
      PhoneRecord(
        number: ownNumber,
        paired: paired,
        home: homeKey != null,
        linked: _pairedPhone.connected,
        mine: true,
        owner: mineOwner,
        tag: pairedTag,
        day: _today,
        name: pairedName,
      ),
    ...others,
  ];

  /// How many more phones may pair: the records free, and 1 on a node
  /// nobody is paired with whose every record holds a home left behind.
  int get room {
    final rs = records;
    final free = maxPhones - rs.length;
    return free == 0 && !rs.any((r) => r.paired) ? 1 : free;
  }

  /// Whether a pairing from this phone is taken: its record holds its
  /// bond, or there is room.
  bool get takesPairing => paired || room > 0;

  int _phonesFrom = 0;

  /// The code on the screen, and when it was drawn.
  int? shownCode;
  DateTime? _codeAt;
  final Random _codes = Random(168);

  /// The bytes one value holds at the MTU the node offers.
  static const _valueRoom = attMtu - 3;

  @override
  Future<void> setPhonesFrom(int slot) => _answer(() {
    encodePhonesFrom(slot);
    _phonesFrom = slot;
  });

  /// As many whole records from the place written as fit one value, as
  /// the node reads them.
  /// For a test: runs after each read of Phones is answered, as another
  /// phone may change the records between two reads.
  void Function()? onPhonesRead;

  @override
  Future<PhonesPage> readPhones() => _answer(() {
    final rs = records;
    final out = <PhoneRecord>[];
    var len = 1;
    var next = 0;
    for (var i = _phonesFrom; i < rs.length; i++) {
      final need = rs[i].encode().length;
      if (len + need > _valueRoom) {
        next = i;
        break;
      }
      out.add(rs[i]);
      len += need;
    }
    onPhonesRead?.call();
    return PhonesPage(next, out);
  });

  @override
  Future<void> askCode() => _answer(() {
    shownCode = _codes.nextInt(codes);
    _codeAt = now();
  });

  /// Takes a change by code as the node does: a record or a part it does
  /// not hold, or a record without a home to make the owner's, is 0x13 and
  /// leaves the code untried; another code, or one past its 30 s, is 0x81;
  /// either way a code is tried once.
  /// What the next change by code fails with; a test may set it.
  Object? nextByCodeFault;

  @override
  Future<void> byCode(int number, RecordChange change, int code) => _answer(() {
    final fault = nextByCodeFault;
    nextByCodeFault = null;
    if (fault != null) throw fault;
    encodeByCode(number, change, code);
    final bond = change.removesBond, home = change.removesHome;
    final r = records.where((r) => r.number == number).firstOrNull;
    if (r == null ||
        (bond && !r.paired) ||
        (home && !r.home) ||
        (change == RecordChange.owner && !r.home)) {
      throw const AttException(AttError.valueNotAllowed);
    }
    final at = _codeAt;
    final taken =
        shownCode == code && at != null && now().difference(at) <= codeTime;
    shownCode = null;
    _codeAt = null;
    if (!taken) throw const AttException(AttError.refused);
    // The others are told once the records are written.
    scheduleMicrotask(_notify);
    if (change == RecordChange.owner) {
      mineOwner = r.mine;
      for (final (i, o) in others.indexed) {
        others[i] = o.copyWith(owner: identical(o, r));
      }
      return;
    }
    if (r.mine) {
      if (home) {
        homeKey = null;
        mineOwner = false;
      }
      if (bond) {
        paired = false;
        pairedTag = null;
        scheduleMicrotask(close);
      }
      return;
    }
    final i = others.indexOf(r);
    final left = r.copyWith(
      paired: r.paired && !bond,
      home: r.home && !home,
      owner: r.owner && !home,
    );
    if (left.paired || left.home) {
      others[i] = left;
    } else {
      others.removeAt(i);
    }
  });

  @override
  Future<bool> readPublic() => _answer(() => public);

  @override
  Future<void> setPublic(bool v) => _answer(() => public = v);

  /// Forgets this phone's bond, as the node does: public again, its
  /// paired phone's tag gone, and this phone's next link refused, as the phone
  /// still holds its half of the bond; the link ends after the answer.
  @override
  Future<void> unpair() => _answer(() {
    public = true;
    pairedTag = null;
    paired = false;
    scheduleMicrotask(close);
  });

  @override
  Future<void> subscribeAsk() => _answer(() {});

  /// Sends the question only to a neighbour in its table, as the node
  /// does; the answer is the paired phone's, notified if its link is still up.
  @override
  Future<void> ask(List<int> id) => _answer(() {
    if (id.length != nodeIdLen) {
      throw const AttException(AttError.invalidLength);
    }
    final key = hex(id);
    asked.add(key);
    if (!neighbours.values.any((n) => hex(n.id) == key)) return;
    final s = statuses[key];
    if (s == null) return;
    final silent = silentFor[key] ?? 0;
    if (silent > 0) {
      silentFor[key] = silent - 1;
      return;
    }
    _answerable++;
    if (loseEvery > 0 && _answerable % loseEvery == 0) return;
    _timers.add(
      Timer(answerAfter, () {
        if (_pairedPhone.connected) _pairedPhone.answer.add(Answer(id, s));
      }),
    );
  });

  /// Notifies `s` as neighbour `id`'s answer to an ask the node made
  /// itself, as a sleepy node that knows no position asks its anchor
  /// (spec "Beats"): Ask's value too (spec "Phone link", Ask).
  void answerOwnAsk(List<int> id, NeighbourStatus s) {
    if (_pairedPhone.connected) _pairedPhone.answer.add(Answer(id, s));
  }

  /// How many bursts the node began at the app's ask.
  int pings = 0;

  /// How many empty Asks the app wrote, refused ones among them.
  int pingWrites = 0;

  /// The relays that answer a burst, each with how long after the app's
  /// ask its answer is heard, within the burst's run of about 4 s; a test
  /// may set it. Each joins the table, and Status's counts, as it is heard.
  final List<(Duration, Neighbour)> answersToPing = [];

  /// The error the empty Ask's write fails with, if a test sets one.
  Object? pingFails;

  /// Begins a burst only with a position to send, a place or an anchor,
  /// and refuses the write without one, as the node does (spec "Phone
  /// link", Ask).
  @override
  Future<void> ping() => _answer(() {
    pingWrites++;
    if (pingFails case final e?) throw e;
    if (!_placed && !_anchored) {
      throw const AttException(AttError.notReady);
    }
    pings++;
    for (final (after, n) in answersToPing) {
      _after(after, () => _hear(n));
    }
  });

  /// Takes `n` into the table, in the first free slot, and counts it.
  void _hear(Neighbour n) {
    if (neighbours.values.any((m) => hex(m.id) == hex(n.id))) return;
    var slot = 0;
    while (neighbours.containsKey(slot)) {
      slot++;
    }
    neighbours[slot] = n;
    _heard++;
    _relays++;
  }

  @override
  Stream<Status> get statusNotified => _pairedPhone.status.stream;

  @override
  Stream<GivenBack?> get givenBackNotified => _pairedPhone.given.stream;

  @override
  Stream<List<Notice>> get noticesNotified => _pairedPhone.told.stream;

  @override
  Stream<Answer?> get answerNotified => _pairedPhone.answer.stream;

  /// Whether it serves phones that have not paired, as a node does
  /// unless its paired phone makes it private; kept across connections and
  /// pairings as with the bond.
  bool get public => _public;
  bool _public = true;
  set public(bool v) {
    _public = v;
    // Made private, it closes the guest's link.
    if (!v) {
      for (final g in [...guests]) {
        g.close();
      }
    }
    _turnGen++;
    _idleCheck();
    _notify();
  }

  /// The paired phone's recipient tag, kept with the bond; null until it
  /// writes one. Its place goes with the bond's record.
  int? get pairedTag => _pairedTag;
  set pairedTag(int? t) {
    if (t == null) _pairedAfter = 0;
    _pairedTag = t;
  }

  int? _pairedTag;

  /// The guests' links up now: one, and for a moment a second, which
  /// the node closes once it writes Recipient.
  final List<FakeGuest> guests = [];

  /// The guests it serves at once beside its paired phone (spec "Phone link",
  /// Public).
  static const maxGuests = 1;

  /// What a guest's next Recipient write fails with; a test may set it.
  Object? guestRecipientFault;

  /// What a guest's next Inbox read fails with, the link staying up; a
  /// test may set it, and end the link later.
  Object? guestReadFault;

  /// How many more of a guest's Inbox reads it answers before it ends the
  /// link under the next, as its [guestLinkTime] ends one in the middle of
  /// a long read; a test may set it.
  int? guestReadsLeft;

  /// How long it keeps a guest's link: the ATT transaction's timeout,
  /// 30 s (spec "Phone link", Public).
  static const guestLinkTime = Duration(seconds: 30);

  /// Every message for its phones, oldest first, as the node keeps them
  /// in flash; each phone reads those with its tag.
  final List<RingItem> ring = [];

  /// The items its ring holds, as a home's (spec "Mailbox", The ring);
  /// the oldest leaves for a new one.
  static const ringItems = 1024;

  /// The last number an item took.
  int _number = 0;

  /// A message the network delivered for its phones, as a test makes one.
  void deliver(Uint8List payload) {
    _place(_message(payload));
    _notify();
  }

  /// Keeps every message in the ring, by number, with the tag of its
  /// payload's second byte; each phone reads those with its tag (spec
  /// "Phone link", Receiving, Public nodes).
  void _place(InboxMessage m) {
    _number++;
    ring.add((number: _number, message: m));
    if (ring.length > ringItems) ring.removeAt(0);
  }

  /// The items of the ring with the tag `tag` after the place `after`,
  /// oldest first; a payload too short to hold a tag has none.
  Iterable<RingItem> _itemsFor(int? tag, int after) => ring.where(
    (i) =>
        i.number > after &&
        i.message.payload.length > 1 &&
        i.message.payload[1] == tag,
  );

  /// Its ring starts again from nothing, numbers from 1, as a node's
  /// erased flash does.
  void restartRing() {
    ring.clear();
    _number = 0;
  }

  /// A phone that has not paired connects; on a node that is not public
  /// every value it touches is refused for want of the bond. Its link
  /// ends after [guestLinkTime].
  FakeGuest connectGuest() {
    final g = FakeGuest._(this);
    guests.add(g);
    _joined(g);
    _timers.add(Timer(guestLinkTime, g.close));
    return g;
  }

  /// A guest's link ended: its turn passes.
  void _left(FakeGuest g) {
    guests.remove(g);
    _gone(g);
  }

  /// The phone the app runs on holds the fake's bond; false once
  /// [pairElsewhere] has it pair with another (spec "Phone link").
  bool paired = true;

  /// Another phone removes this one's bond, and the fake then refuses this
  /// one; the tag kept with the old bond goes with it.
  void pairElsewhere() {
    paired = false;
    pairedTag = null;
  }

  /// This phone pairs again, by the code on the fake's screen.
  void pair() => paired = true;

  /// The fake runs on while the app is away, as a node does, so a
  /// message can be given back or arrive while it is.
  NodeLink connect() {
    if (!paired) throw NotOurs(nodeName(nodeId));
    final back = _backAt;
    if (back != null && now().isBefore(back)) {
      throw StateError('${nodeName(nodeId)} is swapping in its new image');
    }
    if (!_pairedPhone.connected) _joined(this);
    _pairedPhone.connected = true;
    _closed = Completer<void>();
    return this;
  }

  @override
  Future<void> get closed => _closed.future;

  @override
  Future<void> close() async {
    if (_pairedPhone.connected) _gone(this);
    _pairedPhone.connected = false;
    if (!_closed.isCompleted) _closed.complete();
  }

  /// Switches the fake off.
  void dispose() {
    close();
    for (final g in [...guests]) {
      g.close();
    }
    for (final t in _timers) {
      t.cancel();
    }
  }
}

/// A record of the fake's home away: a home with no bond, its key, the
/// person's tag there and name, the owner's mark, and its last fetch.
class FakeHomeRecord {
  final int number;
  final Uint8List key;
  final int? tag;
  final String name;
  bool owner;
  int lastFetch = 0;
  FakeHomeRecord(
    this.number,
    List<int> key, {
    this.tag,
    this.name = '',
    this.owner = false,
  }) : key = Uint8List.fromList(key);
}

/// One phone's side of a link: what the node notifies it and has given
/// back to it.
class _Phone {
  bool connected = false;
  final status = StreamController<Status>.broadcast();
  final given = StreamController<GivenBack?>.broadcast();
  final answer = StreamController<Answer?>.broadcast();

  /// Notices, newest first, in RAM across a pairing's links; a guest's
  /// link reads the guests' one list ([FakeNode.guestNotices]).
  final List<Notice> notices = [];
  final told = StreamController<List<Notice>>.broadcast();
}

/// A guest's link to a public [FakeNode]: Node, Status, Send, Inbox, Given
/// back and Recipient; every other value is answered insufficient
/// authentication, 0x05, as on a link without the bond.
class FakeGuest implements NodeLink {
  final FakeNode node;
  final _Phone _phone = _Phone()..connected = true;
  final _closed = Completer<void>();

  /// Its place in the ring, the number of the item it last confirmed: at
  /// first before the oldest the ring holds, and kept for this link alone
  /// (spec "Phone link", Public nodes).
  int _after = 0;

  /// The tag it wrote to Recipient.
  int? tag;

  FakeGuest._(this.node);

  Future<T> _open<T>(T Function() f) async {
    if (!_phone.connected) throw StateError('not connected');
    if (!node.public) _shut();
    return f();
  }

  Never _shut() =>
      throw const AttException(AttError.insufficientAuthentication);

  Future<T> _bonded<T>() async {
    if (!_phone.connected) throw StateError('not connected');
    _shut();
  }

  @override
  Future<NodeInfo> readNode() => _open(() => node._info);

  @override
  Future<void> subscribe() => _open(() {});

  @override
  Future<Status> readStatus() => _open(() => node._statusOf(this));

  @override
  Future<GivenBack?> readGivenBack() => _open(() => node._givenBackNow(this));

  @override
  Future<List<Notice>> readNotices() => _open(() => [...node.guestNotices]);

  @override
  Future<InboxMessage?> readInbox() => _open(() {
    if (node.guestReadsLeft case final n?) {
      if (n == 0) {
        node.guestReadsLeft = null;
        close();
        throw StateError('the link ended under the read');
      }
      node.guestReadsLeft = n - 1;
    }
    if (node.guestReadFault case final e?) {
      node.guestReadFault = null;
      throw e;
    }
    return node._itemsFor(tag, _after).firstOrNull?.message;
  });

  /// Moves its place to `id`, looked for from the oldest on; the items
  /// stay in the ring.
  @override
  Future<void> confirm(int id) => _open(() {
    node._confirm(node._itemsFor(tag, _after), id, (n) => _after = n);
    node._loseConfirmAnswer(close);
  });

  @override
  Future<void> send(Uint8List value) => _open(() => node._send(this, value));

  /// A second guest that writes Recipient while another's link is up is
  /// closed at once: the other link is the owner's to take.
  @override
  Future<void> setRecipient(int tag, String name) => _open(() {
    if (node.guestRecipientFault case final e?) {
      node.guestRecipientFault = null;
      throw e;
    }
    node._takeRecipient(encodeRecipient(tag, name), this);
    if (node.guests.length > FakeNode.maxGuests) {
      close();
      throw StateError('closed: another guest has the link');
    }
    this.tag = tag;
  });

  @override
  Future<void> setMapPoint(Position? p) => _bonded();
  @override
  Future<void> setClock(int utcS, int offsetMin) => _bonded();
  @override
  Future<NodeTime> readClock() => _bonded();
  @override
  Future<void> setHome(HomeSet? set) => _bonded();
  @override
  Future<NodeHome> readHome() => _bonded();
  @override
  Future<void> setNeighboursFrom(int slot) => _bonded();
  @override
  Future<NeighbourPage> readNeighbours() => _bonded();
  @override
  Future<UpdateProgress> readUpdate() => _bonded();
  @override
  Future<void> writeUpdate(Uint8List value) => _bonded();
  @override
  Future<void> writePiece(Uint8List value) => _bonded();
  @override
  Future<bool> readPublic() => _bonded();
  @override
  Future<void> setPublic(bool public) => _bonded();
  @override
  Future<void> unpair() => _bonded();
  @override
  Future<void> subscribeAsk() => _bonded();
  @override
  Future<void> ask(List<int> id) => _bonded();
  @override
  Future<void> ping() => _bonded();
  @override
  Future<void> setPhonesFrom(int slot) => _bonded();
  @override
  Future<PhonesPage> readPhones() => _bonded();
  @override
  Future<void> askCode() => _bonded();
  @override
  Future<void> byCode(int number, RecordChange change, int code) => _bonded();

  @override
  Future<void> hurry() => _open(() {});

  @override
  Stream<Status> get statusNotified => _phone.status.stream;

  @override
  Stream<GivenBack?> get givenBackNotified => _phone.given.stream;

  @override
  Stream<List<Notice>> get noticesNotified => _phone.told.stream;

  @override
  Stream<Answer?> get answerNotified => _phone.answer.stream;

  @override
  Future<void> get closed => _closed.future;

  @override
  Future<void> close() async {
    if (!_phone.connected) return;
    _phone.connected = false;
    node._left(this);
    if (!_closed.isCompleted) _closed.complete();
  }
}
