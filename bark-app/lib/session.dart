// The app's side of the phone link (spec "Phone link"): the link to one
// node at a time, taken through its checklist as it comes up and let go
// when it ends, and the parts that work over it, each with its own state:
// the message file (`message_file.dart`), sending (`sending.dart`),
// receiving (`receiving.dart`), the node's administration
// (`node_admin.dart`) and looking around (`looking_around.dart`). The
// session holds what they share of the link (`on_link.dart`), the log and
// the notice, and hands each Status the node gives to the parts that act
// on it.

import 'dart:async';
import 'dart:collection';

import 'package:flutter/foundation.dart';

import 'l10n.dart';
import 'link.dart';
import 'looking_around.dart';
import 'message_file.dart';
import 'node_link.dart';
import 'node_admin.dart';
import 'nodes.dart';
import 'on_link.dart';
import 'receiving.dart';
import 'sending.dart';
import 'store.dart';

/// Something worth telling the person; `about` names the node it is
/// about, when it says that node cannot be used, as the phone may then
/// be on another: it stays until dismissed or a link to that node is
/// attached. Any other goes at the next link attached.
typedef Notice = ({String text, String? about});

/// A line of the link's event log.
typedef LogLine = ({DateTime at, String text});

/// The link's events since the app started, newest last; the oldest go
/// once there are [lines], more than a bench session scrolls back through.
class EventLog extends ChangeNotifier with IterableMixin<LogLine> {
  static const lines = 500;
  final _all = ListQueue<LogLine>();

  @override
  Iterator<LogLine> get iterator => _all.iterator;

  void add(LogLine l) {
    _all.add(l);
    if (_all.length > lines) _all.removeFirst();
    notifyListeners();
  }
}

/// A log line's local time of day, to the millisecond.
String logTime(DateTime at) => at.toLocal().toIso8601String().substring(11, 23);

class Session extends ChangeNotifier implements OnLink {
  @override
  final DateTime Function() now;

  /// What the phone keeps, in `store`.
  late final MessageFile file;

  /// The queue, offered to the node.
  late final Sending sending = Sending(this, file);

  /// The node's inbox, read.
  late final Receiving receiving = Receiving(this, file);

  /// What the person tends on the node itself.
  late final NodeAdmin admin = NodeAdmin(this, file);

  /// What the node knows of the nodes around it.
  late final LookingAround around = LookingAround(this);

  Session({required Store store, required this.now}) {
    file = MessageFile(store, changed: notifyListeners);
  }

  @override
  void changed() => notifyListeners();

  /// The person's recipient tag at a node, which the app writes to it as
  /// it connects (spec "Phone link", Public).
  int Function(NodeInfo)? recipient;

  /// The person's name as their card has it, which the app writes to
  /// Recipient beside the tag, so that the node's other phones see who is
  /// paired (spec "Phone link", Pairing).
  String Function()? name;

  /// The link's events since the app started ([EventLog]).
  final EventLog log = EventLog();

  /// Told of each log line as it is added.
  void Function(LogLine)? noted;

  NodeLink? _link;
  @override
  NodeInfo? node;
  @override
  Status? status;

  /// The link is a guest's, on a public node that is not the person's:
  /// only Node, Status, Send, Inbox, Given back and Recipient may be
  /// touched, as Android may start a pairing by itself on a read or write
  /// the node refuses for want of the bond (spec "Phone link", Public).
  @override
  bool guest = false;

  final _statusSeen = StreamController<Status>.broadcast();

  /// Each status the node gives, read or notified: when what it knows
  /// may have changed.
  Stream<Status> get statusSeen => _statusSeen.stream;
  DateTime? _statusAt;

  /// The last thing worth telling the person.
  Notice? notice;

  final List<StreamSubscription<dynamic>> _subs = [];

  bool get connected => _link != null;

  /// The link while connected, for the firmware update (`updater.dart`).
  @override
  NodeLink? get link => _link;

  /// The node's address as a person gives it to others: the position of
  /// its address and its ID, once it has one (spec "Addresses").
  Address? get address {
    final p = status?.address;
    final n = node;
    if (p == null || n == null) return null;
    return Address(p, n.id);
  }

  /// Seconds left of the first rotation, counted down here: the node
  /// does not notify the countdown.
  int get bootLeftS {
    final s = status;
    if (s == null || _statusAt == null) return 0;
    final left = s.bootLeftS - now().difference(_statusAt!).inSeconds;
    return left < 0 ? 0 : left;
  }

  /// Reads the message file, and sets the queue's waits going.
  Future<void> load() async {
    if (!await file.load()) return;
    sending.queueRead();
    notifyListeners();
    await file.compact();
  }

  /// Takes the nodes and the messages of an identity file, or no
  /// messages: those of another identity are no one's here now. Applied at
  /// once, saved after.
  Future<void> moveIn(Iterable<MovedNode> ns, Messages? messages) {
    file.moveIn(ns, messages);
    sending.queueRead();
    notifyListeners();
    return file.rewrite();
  }

  void _badValue(Object e) => tellIn((w) => w.sessionBadValue(said(e, w)));

  /// Tells the person `s` in the notice, and logs it, or `log` in its
  /// place: the log stays English, as a fault report carries it.
  void tell(String s, {String? about, String? log}) {
    notice = (text: s, about: about);
    note(log ?? s);
    notifyListeners();
  }

  /// Tells the person `words` in the language spoken, and logs them in
  /// English.
  @override
  void tellIn(String Function(AppLocalizations) words) =>
      tell(words(tr), log: words(english));

  void dismissNotice() {
    notice = null;
    notifyListeners();
  }

  /// Adds a line to the log, which tells its own listeners alone: a line
  /// changes nothing the others show.
  @override
  void note(String s) {
    final l = (at: now(), text: s);
    log.add(l);
    noted?.call(l);
  }

  /// Takes a connected link through the checklist of the phone link's
  /// note: Node first; the recipient tag, so that the node hands the inbox
  /// over; then the subscriptions, Status and Given back, the inbox, the
  /// queue. A `guest` link stops there. A node of a later link version is
  /// used as one of this app's ([nodeNewer]). Whether the link is
  /// attached.
  Future<bool> attach(NodeLink link, {bool guest = false}) async {
    final NodeInfo n;
    try {
      n = await link.readNode();
    } catch (_) {
      await link.close();
      rethrow;
    }
    if (!servesEachOther(n)) {
      note(
        'Node: ${nodeName(n.id)}, link version ${n.version}, oldest '
        '${n.oldest}; this app $linkVersion, oldest $oldestNode',
      );
      await _notServed(link, n, guest: guest);
      return false;
    }
    node = n;
    _link = link;
    this.guest = guest;
    receiving.attached();
    final about = notice?.about;
    if (about == null || about == nodeName(n.id)) notice = null;
    file.nodes.of(nodeName(n.id)).unserved = false;
    note(
      'Node: ${nodeName(n.id)}, link version ${n.version}, image ${n.image}'
      '${nodeNewer ? ', newer than this app\'s $linkVersion' : ''}'
      '${guest ? ', as a guest' : ''}',
    );
    notifyListeners();
    _subs
      ..add(link.statusNotified.listen(statusRead, onError: _badValue))
      ..add(
        link.givenBackNotified.listen(
          sending.givenBackCame,
          onError: _badValue,
        ),
      )
      ..add(
        link.noticesNotified.listen(sending.noticesCame, onError: _badValue),
      )
      ..add(link.answerNotified.listen(around.answered, onError: _badValue));
    unawaited(link.closed.then((_) => _detach(link)));
    final tagged = await _setRecipient(link, n);
    if (tagged == null) return false;
    try {
      await sending.attached(link);
      await link.subscribe();
      statusRead(await link.readStatus());
      // Changed before the subscription, it was not notified.
      sending.givenBackCame(await link.readGivenBack());
      sending.noticesCame(await link.readNotices());
    } catch (e) {
      tellIn((w) => w.sessionReadFailed(said(e, w)));
    }
    if (guest) {
      await receiving.readAsGuest(link, n, tagged);
      return true;
    }
    await admin.attached(link, n, recipient?.call(n));
    await around.subscribe(link);
    return true;
  }

  /// The node speaks a later link version than this app and still serves
  /// it, as its oldest says ([servesEachOther]): the app uses what it
  /// knows, and the person may update the app for the rest (spec "Phone
  /// link", Versions).
  bool get nodeNewer => (node?.version ?? 0) > linkVersion;

  /// Something on the link would be cut were it closed now: a Send
  /// written and not yet answered, or an inbox message read and not yet
  /// confirmed. A fetch awaiting its answer is not: the node it named
  /// keeps the replies in its ring, and a link to the home ends the round
  /// and brings the mail through Inbox.
  bool get inFlight => sending.writing || receiving.reading;

  /// Writes the person's recipient tag at the node: a public node hands a
  /// phone only the messages that carry its tag, and keeps the paired
  /// phone's to place its messages while it is away. It writes this app's
  /// versions with it, and a paired phone the person's name; a guest's
  /// name is left empty, as the node keeps nothing of a guest's. False
  /// when the node finds that it and the app do not serve each other,
  /// which [servesEachOther] tells before the write; the node then ends
  /// the link. Else whether the tag was written.
  Future<bool?> _setRecipient(NodeLink link, NodeInfo n) async {
    final tag = recipient?.call(n);
    if (tag == null) return false;
    final who = guest ? '' : name?.call() ?? '';
    try {
      await link.setRecipient(tag, who);
      note('Recipient: tag $tag${who.isNotEmpty ? ', a name' : ''}');
      return true;
    } on AttException catch (e) {
      if (e.code != AttError.incompatible) {
        note('Recipient: $e');
        return false;
      }
      await _notServed(link, n, guest: guest);
      return null;
    } catch (e) {
      note('Recipient: $e');
      return false;
    }
  }

  /// The person's name changed: a paired phone's link writes Recipient
  /// again, so that the node's other phones see the new one now and not
  /// at this phone's next link.
  Future<void> nameChanged() async {
    final link = _link, n = node;
    if (link == null || n == null || guest) return;
    await _setRecipient(link, n);
  }

  /// Closes `link` to `n`, which and this app do not serve each other,
  /// and marks the node passed over ([NodeRecord.unserved]). It says so
  /// unless the link was a `guest`'s and the node is the older side: that
  /// node is somebody else's to update, and the app goes on to the next.
  Future<void> _notServed(
    NodeLink link,
    NodeInfo n, {
    required bool guest,
  }) async {
    await link.close();
    final name = nodeName(n.id);
    file.nodes.of(name).unserved = true;
    if (guest && n.version < oldestNode) {
      note(notServedLine(n, english));
    } else {
      tell(notServedLine(n), about: name, log: notServedLine(n, english));
    }
  }

  /// Closes the link, which is detached once this returns: a link's own
  /// report of its end may come later, as Bluetooth's does.
  Future<void> disconnect() async {
    final link = _link;
    if (link == null) return;
    await link.close();
    _detach(link);
  }

  void _detach(NodeLink link) {
    if (_link != link) return;
    for (final s in _subs) {
      s.cancel();
    }
    _subs.clear();
    _link = null;
    status = null;
    node = null;
    sending.detached();
    admin.detached();
    guest = false;
    around.detached();
    note('Disconnected');
    notifyListeners();
  }

  @override
  void statusRead(Status s) {
    note(
      'Status: ready ${s.ready}, inbox ${s.inbox}, relays ${s.relays}, '
      'heard ${s.heard}, boot left ${s.bootLeftS} s',
    );
    status = s;
    _statusAt = now();
    _statusSeen.add(s);
    notifyListeners();
    // A guest's count is 0, and its link is read once its first write is
    // answered ([attach]).
    if (s.inbox > 0 && !guest) receiving.drain();
    admin.statusChanged(s);
    sending.statusChanged(s);
    around.statusChanged(s);
  }

  @override
  void dispose() {
    sending.dispose();
    around.dispose();
    for (final s in _subs) {
      s.cancel();
    }
    _statusSeen.close();
    super.dispose();
  }
}
