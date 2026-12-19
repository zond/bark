// What the phone knows of each node, one record a node, by its name: the
// only place it is kept. Whether the phone is paired with the node, and
// the last message it kept from the node as a guest, outlive the app's
// run; the rest is learnt again from scans and links.

import 'ble_link.dart';
import 'link.dart';

/// What a guest's errand at a public node read of it, kept between
/// errands, as the link is down meanwhile: its address once it has a
/// place, whether it can be a home ([canBeHome]) and whether its flash
/// fails ([NodeInfo.flashFails]), and how many more phones may pair with
/// it, `room`, 0 on a node that would refuse a pairing (spec "Phone
/// link", Pairing).
typedef GuestReading = ({
  Address? address,
  bool homeable,
  bool flashFails,
  int? room,
});

/// Whether a node, by its status and what it is, can be a home: one that
/// stays on power at a fixed place, so that its address stays, and has
/// a working flash to hold its mailbox (spec "Mailbox"; "Phone link", Home).
bool canBeHome(Status? s, NodeInfo? n) =>
    s != null && !s.sleepy && !s.carried && !(n?.flashFails ?? false);

/// What an identity file carries of a node ([NodeRecord]).
typedef MovedNode = ({String name, bool paired, int? lastKept});

class NodeRecord {
  final String name;
  NodeRecord(this.name);

  /// The phone is paired with the node. The app's list of paired nodes
  /// is the only word on pairing: a bond Android holds with a node not
  /// on it the app removes (roadmap D203).
  bool paired = false;

  /// Paired, but the node no longer holds the phone's bond: a phone
  /// paired with it removed this one, or it lost its memory (spec "Phone
  /// link", The removed phone). The person decides, with Pair again or
  /// Forget.
  bool lost = false;

  /// Taken from an identity file as paired, and not heard since. Restored
  /// on the phone it was saved on, Android holds its bond still, and the
  /// first scan that hears the node asks ([NodeStore.moveIn]).
  bool moved = false;

  /// The ID of the last message kept from it as a guest, saved as it is
  /// kept: the node keeps a guest's place for one link alone, and the
  /// guest's next link begins there (spec "Phone link", Public nodes).
  int? lastKept;

  /// The ID of the message in its Given back for this phone when last
  /// read, until it takes another message from the phone: the node keeps
  /// the value, so the app reads the same one at every connect and acts
  /// on each once (spec "Phone link", Given back).
  int? givenBackSeen;

  /// The node as a scan last heard it, by its device and signal, and
  /// when. Android names a bond by the device, which the app learns only
  /// by hearing the node.
  FoundNode? heard;
  DateTime? heardAt;

  /// Android kept its bond with the node when asked to remove it, the
  /// node not being the phone's: every link to it would be encrypted with
  /// that bond, which the node ends, so it is not used until the person
  /// forgets it in the phone's Bluetooth settings ([BondKept]).
  bool bondKept = false;

  /// The node refused the phone over the link version, or the app refused
  /// it (spec "Phone link", Versions): the search passes it over, as it
  /// would refuse every round, until the phone links to it or the person
  /// taps it. Not kept past the app's run, so that an updated app tries
  /// afresh.
  bool unserved = false;

  /// Android forgot, with the bond it removed, what kind of address the
  /// node has, and connects to it only once a scan has heard it again
  /// ([seen]).
  bool unseen = false;

  /// When a guest's errand last read its ring through, and what the last
  /// errand there read of it.
  DateTime? ringReadAt;

  /// When a guest's link last read its ring through, on the boot clock,
  /// for its signal ([Links.signalled]).
  Duration? ringReadBoot;
  GuestReading? asGuest;

  /// Paired, and the node still holds the phone's bond: the phone is
  /// paired with it now.
  bool get own => paired && !lost;

  /// Its own, and the search may use it: not [unserved].
  bool get usable => own && !unserved;

  /// What of it outlives the app's run.
  bool get _kept => paired || lastKept != null;

  Map<String, dynamic> toJson() => {
    'name': name,
    'paired': paired,
    'lost': lost,
    if (moved) 'moved': true,
    'lastKept': ?lastKept,
    'givenBackSeen': ?givenBackSeen,
  };

  static NodeRecord fromJson(Map<String, dynamic> j) =>
      NodeRecord(j['name'] as String)
        ..paired = j['paired'] as bool
        ..lost = j['lost'] as bool
        // These three are written only when set.
        ..moved = j['moved'] as bool? ?? false
        ..lastKept = j['lastKept'] as int?
        ..givenBackSeen = j['givenBackSeen'] as int?;
}

/// The records, by name, a paired node's moved to the end each time the
/// phone links to it as a paired phone, so that the one linked to last is
/// last.
class NodeStore {
  final Map<String, NodeRecord> _all = {};

  /// The record of `name`, made empty if there is none.
  NodeRecord of(String name) => _all.putIfAbsent(name, () => NodeRecord(name));

  NodeRecord? operator [](String name) => _all[name];

  Iterable<NodeRecord> get records => _all.values;

  /// The nodes the phone is paired with, the one linked to last last.
  Set<String> get paired => {
    for (final r in _all.values)
      if (r.paired) r.name,
  };

  /// The paired nodes that no longer hold the phone's bond.
  Set<String> get lost => {
    for (final r in _all.values)
      if (r.paired && r.lost) r.name,
  };

  /// The paired nodes that still hold it: the phone is paired with them now.
  Set<String> get own => {
    for (final r in _all.values)
      if (r.own) r.name,
  };

  /// The paired nodes the search may use ([NodeRecord.usable]).
  Set<String> get usable => {
    for (final r in _all.values)
      if (r.usable) r.name,
  };

  /// The public node the phone uses as a guest between the search's
  /// errands, while no round has found none and the phone has not reached
  /// a node of its own since.
  String? guest;

  /// Takes `n` as heard now; a node heard before its name came is known by
  /// its device alone, and is not recorded.
  void heard(FoundNode n, DateTime at) {
    if (n.name == n.deviceId) return;
    final r = of(n.name);
    r.heard = n;
    r.heardAt = at;
    r.unseen = false;
  }

  /// The node `name` holds the phone's bond, or no longer does: moved to
  /// the end of the paired. Whether anything changed.
  bool setPaired(String name, {bool lost = false}) {
    final same = paired.lastOrNull == name && _all[name]!.lost == lost;
    final r = _all.remove(name) ?? NodeRecord(name);
    _all[name] = r
      ..paired = true
      ..lost = lost
      ..moved = false;
    return !same;
  }

  /// The phone is paired with `name` no more. Whether it was.
  bool unpaired(String name) {
    final r = _all[name];
    if (r == null || !r.paired) return false;
    r
      ..paired = false
      ..lost = false
      ..moved = false;
    return true;
  }

  /// Forgets what the phone read as a guest, which was the identity's
  /// replaced: another identity's tag may be the same at a node, and its
  /// messages there would be passed over after an ID of the old one's.
  void forgetGuestReads() {
    for (final r in _all.values) {
      r
        ..lastKept = null
        ..ringReadAt = null;
    }
  }

  /// Takes the nodes of an identity file. One the old phone was paired
  /// with does not hold this phone's bond, as a bond stays in the phone it
  /// was made on, so it is paired and lost, unless this phone is paired
  /// with it already, or turns out to be that phone ([NodeRecord.moved]);
  /// and the last message the old phone kept from each node as a guest is
  /// this one's. Of what this phone knew, only its own nodes stay paired,
  /// as Android holds their bonds; the messages it kept as a guest were
  /// another identity's.
  void moveIn(Iterable<MovedNode> ns) {
    forgetGuestReads();
    for (final r in _all.values) {
      if (!r.own) {
        r
          ..paired = false
          ..lost = false
          ..moved = false;
      }
    }
    for (final n in ns) {
      final r = of(n.name)..lastKept = n.lastKept;
      if (n.paired && !r.own) {
        r
          ..paired = true
          ..lost = true
          ..moved = true;
      }
    }
    guest = null;
  }

  List<Map<String, dynamic>> toJson() => [
    for (final r in _all.values)
      if (r._kept) r.toJson(),
  ];

  /// Takes the records read from the file, in their order.
  void load(Iterable<NodeRecord> rs) {
    for (final r in rs) {
      _all[r.name] = r;
    }
  }
}
