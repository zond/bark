// What the phone keeps of its traffic with the nodes, in `bark.json`:
// the queue, what was received, the reactions the person used most, the
// nodes, and whether the person stopped looking. Its one owner; the
// session's other parts change it through here and save what they
// changed.

import 'nodes.dart';
import 'outgoing.dart';
import 'received.dart';
import 'store.dart';

/// The messages: the queue, what was received, and the reactions the
/// person used most.
typedef Messages = ({
  List<Outgoing> outbox,
  List<Received> received,
  Map<String, int> reactionsUsed,
});

/// What the file keeps besides the messages: the nodes, and whether the
/// person stopped looking ([MessageFile.stopped]).
typedef _State = ({List<NodeRecord> nodes, bool stopped});

class MessageFile {
  final Store store;

  /// Tells the session's listeners of a change.
  final void Function() changed;

  MessageFile(this.store, {required this.changed});

  final List<Outgoing> outbox = [];
  final List<Received> received = [];

  /// The payloads taken, each by its hash ([takenHash]), kept for good: a
  /// mailbox item may come again at any later fetch (spec "Phone link",
  /// The payload, Records).
  final Set<String> taken = {};

  /// Hashes added to [taken] since the file last saved: the next save
  /// carries them, with the change their payload made if it makes one.
  final List<String> _takenUnsaved = [];

  /// Takes the payload of hash `h` ([takenHash]): false if it was taken
  /// already. Saved with the next change.
  bool take(String h) {
    if (!taken.add(h)) return false;
    _takenUnsaved.add(h);
    return true;
  }

  /// How many times the person has reacted with each emoji, the one used
  /// last at the end, for the picker's first row (`emojis.dart`).
  final Map<String, int> reactionsUsed = {};

  /// What the phone knows of each node; kept with the queue, as whether
  /// the phone is paired with a node and the last message it kept from a
  /// node as a guest outlive the app's run.
  final NodeStore nodes = NodeStore();

  /// The person closed the link or stopped looking for the paired node:
  /// the app does not look for it until they connect. Kept, so that the
  /// app started with the phone does not look either.
  bool stopped = false;

  /// The version of `bark.json`'s layout: since 4 a log ([Store.loadLog])
  /// of the changes below, so that a change costs what changed; 3 held
  /// the whole state as one object, rewritten at every change, which
  /// [load] still reads.
  ///
  /// Each line is a list of changes, kept whole or not at all:
  /// `{"out": k, "o": {…}}` a sent message `k`, new or changed, and
  /// `{"out": k}` one dropped; `{"in": k, "r": {…}}` a received one,
  /// new or changed, and `{"in": k}` one dropped; `{"taken": […]}` hashes
  /// of payloads taken ([taken]); `{"state": {…}}` the nodes, [stopped]
  /// and [reactionsUsed]. The messages' own forms are [Outgoing.toJson]
  /// and [Received.toJson], which an identity file carries too
  /// ([Messages]).
  ///
  /// A node's record keeps since 5 the ID of the last message kept from
  /// it as a guest; 4 kept an item number in the node's ring, which [load]
  /// reads as no ID ([NodeRecord.lastKept]). Since 6 a received message
  /// may be dropped and the payloads taken are kept; a file of 5 has
  /// neither, and [load] reads it as having taken none.
  static const version = 6;

  /// The versions whose messages are in this app's forms: a file of 3
  /// differs only in how it is laid out, one of 4 in a node's record, one
  /// of 5 in what a log may say.
  static const messagesRead = {3, 4, 5, version};

  /// Each message's number in the file.
  final _keys = Expando<int>();
  int _lastKey = 0;
  int _key(Object m) => _keys[m] ??= ++_lastKey;

  /// The changes in the file, since it was last written whole.
  int _inFile = 0;

  /// The file is written whole at the next change: there is none of this
  /// version yet, or an append failed and may have left half a line.
  bool _rewriteNext = true;

  /// The changes that rewriting the file would write: one a message, the
  /// payloads taken if any, and the state.
  int get _live => outbox.length + received.length + (taken.isEmpty ? 1 : 2);

  /// Reads the file; whether there was one to read. [compact] then
  /// writes it whole, if it is due.
  Future<bool> load() async {
    final r = await store.loadLog(
      version,
      _replay,
      older: {3: (j) => (messages: messagesOf(j), state: _stateOf(j))},
      olderLogs: {4, 5},
    );
    if (r == null) return false;
    final (:messages, :state) = r.value;
    outbox.addAll(messages.outbox);
    received.addAll(messages.received);
    taken.addAll(_takenRead);
    _takenRead.clear();
    reactionsUsed.addAll(messages.reactionsUsed);
    nodes.load(state.nodes);
    stopped = state.stopped;
    _rewriteNext = r.afresh;
    return true;
  }

  /// Writes the file whole if it is due: it is of an older version, or
  /// its changes outnumber twice what it holds.
  Future<void> compact() async {
    if (_rewriteNext || _inFile > 2 * _live) await rewrite();
  }

  /// The hashes [_replay] read, which [load] takes once the file is read
  /// whole.
  final Set<String> _takenRead = {};

  /// The messages and the state the changes of a log make, in order;
  /// throws for a change it cannot read.
  ({Messages messages, _State state}) _replay(List<Object?> lines) {
    final out = <int, Outgoing>{};
    final ins = <int, Received>{};
    _takenRead.clear();
    Map<String, dynamic>? state;
    var n = 0;
    for (final line in lines) {
      for (final c in line as List) {
        n++;
        switch (c) {
          case {'out': final int k, 'o': final Map<String, dynamic> o}:
            out[k] = Outgoing.fromJson(o);
          case {'out': final int k}:
            out.remove(k);
          case {'in': final int k, 'r': final Map<String, dynamic> r}:
            ins[k] = Received.fromJson(r);
          case {'in': final int k}:
            ins.remove(k);
          case {'taken': final List<dynamic> t}:
            _takenRead.addAll(t.cast<String>());
          case {'state': final Map<String, dynamic> s}:
            state = s;
          default:
            throw FormatException('a change $c');
        }
      }
    }
    final kept = state;
    for (final MapEntry(:key, :value) in [...out.entries, ...ins.entries]) {
      _keys[value] = key;
      if (key > _lastKey) _lastKey = key;
    }
    _inFile = n;
    return (
      messages: (
        outbox: [...out.values],
        received: [...ins.values],
        reactionsUsed: kept == null ? {} : _reactionsOf(kept),
      ),
      state: kept == null ? (nodes: [], stopped: false) : _stateOf(kept),
    );
  }

  static _State _stateOf(Map<String, dynamic> j) => (
    nodes: [
      for (final e in j['nodes'] as List)
        NodeRecord.fromJson(e as Map<String, dynamic>),
    ],
    stopped: j['stopped'] as bool,
  );

  static Map<String, int> _reactionsOf(Map<String, dynamic> j) => {
    for (final e in (j['reactionsUsed'] as Map<String, dynamic>).entries)
      e.key: e.value as int,
  };

  /// The messages of `j`, a file of a version of [messagesRead] or an
  /// identity file's messages.
  static Messages messagesOf(Map<String, dynamic> j) => (
    outbox: [
      for (final e in j['outbox'] as List)
        Outgoing.fromJson(e as Map<String, dynamic>),
    ],
    received: [
      for (final e in j['received'] as List)
        Received.fromJson(e as Map<String, dynamic>),
    ],
    reactionsUsed: _reactionsOf(j),
  );

  /// `m` as [messagesOf] reads it, with this version.
  static Map<String, dynamic> messagesJson(Messages m) => {
    'version': version,
    'outbox': [for (final o in m.outbox) o.toJson()],
    'received': [for (final r in m.received) r.toJson()],
    'reactionsUsed': m.reactionsUsed,
  };

  Map<String, dynamic> _outChange(Outgoing o) => {
    'out': _key(o),
    'o': o.toJson(),
  };
  Map<String, dynamic> _inChange(Received r) => {
    'in': _key(r),
    'r': r.toJson(),
  };
  Map<String, dynamic> _stateChange() => {
    'state': {
      'nodes': nodes.toJson(),
      'stopped': stopped,
      'reactionsUsed': reactionsUsed,
    },
  };

  /// Saves what changed: the sent messages `dropped` from the queue, the
  /// received ones `forgotten`, the messages `out` and `received`, each in
  /// the queue or kept, the hashes [take] added since the last save, and
  /// with `state` the nodes, [stopped] and [reactionsUsed]. One line of the
  /// file, which a kill at any moment keeps whole or loses whole.
  Future<void> save({
    Iterable<Outgoing> dropped = const [],
    Iterable<Received> forgotten = const [],
    Iterable<Outgoing> out = const [],
    Iterable<Received> received = const [],
    bool state = false,
  }) async {
    final changes = [
      for (final o in dropped) {'out': _key(o)},
      for (final r in forgotten) {'in': _key(r)},
      for (final o in out) _outChange(o),
      for (final r in received) _inChange(r),
      if (_takenUnsaved.isNotEmpty)
        {
          'taken': [..._takenUnsaved],
        },
      if (state) _stateChange(),
    ];
    if (changes.isEmpty) return;
    _takenUnsaved.clear();
    _inFile += changes.length;
    // Written whole once the changes in the file outnumber those that
    // rewriting it would write, so that it stays within about twice its
    // contents and each change costs, over time, about two.
    if (_rewriteNext || _inFile > 2 * _live) return rewrite();
    try {
      await store.append(Store.logLine(changes));
    } catch (_) {
      _rewriteNext = true;
      rethrow;
    }
  }

  /// Writes the file whole, in place of the old one at once.
  Future<void> rewrite() async {
    _takenUnsaved.clear();
    final text = Store.logText(version, [
      for (final o in outbox) [_outChange(o)],
      for (final r in received) [_inChange(r)],
      if (taken.isNotEmpty)
        [
          {
            'taken': [...taken],
          },
        ],
      [_stateChange()],
    ]);
    _inFile = _live;
    _rewriteNext = false;
    try {
      await store.write(text);
    } catch (_) {
      _rewriteNext = true;
      rethrow;
    }
  }

  /// Takes the nodes and the messages of an identity file, or no
  /// messages: those of another identity are no one's here now. Applied
  /// at once; [rewrite] saves them.
  void moveIn(
    Iterable<MovedNode> ns, {
    List<Outgoing> outbox = const [],
    List<Received> received = const [],
    Map<String, int> reactionsUsed = const {},
  }) {
    this.outbox
      ..clear()
      ..addAll(outbox);
    this.received
      ..clear()
      ..addAll(received);
    this.reactionsUsed
      ..clear()
      ..addAll(reactionsUsed);
    nodes.moveIn(ns);
  }

  /// The person's identity was replaced from its words: what was read as
  /// a guest was the old one's ([NodeStore.forgetGuestReads]).
  Future<void> identityReplaced() async {
    nodes.forgetGuestReads();
    await save(state: true);
  }

  /// The person stopped looking for the paired node, or connected.
  Future<void> setStopped(bool s) async {
    if (stopped == s) return;
    stopped = s;
    changed();
    await save(state: true);
  }

  /// Counts a reaction the person sent; saved with the message that
  /// carries it, as the state.
  void usedReaction(String emoji) {
    final n = reactionsUsed.remove(emoji) ?? 0;
    reactionsUsed[emoji] = n + 1;
  }
}
