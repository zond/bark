// What the app needs of a connected node: the service's reads, writes
// and notifications (spec "Phone link"). The Bluetooth link implements
// it, and so does the tests' node.

import 'dart:typed_data';

import 'l10n.dart';
import 'link.dart';

/// The longest a node is away at its reboot into a new image: the
/// board's bootloader and the loader's checks and swap for an image that
/// fills the slot, at the flash's maxima, 81.4 s, rounded up
/// (`bark_image::boot::time::reset_to_clock_max_us`; spec "Updates over
/// the mesh", the install). A node image of 599 888 bytes took 65.1 s from
/// the reboot to the node back on the bench, 2026-12-16
/// (`docs/chip-silent-2026-12-15.md`, On the boards). The loader's tests
/// check this against its bound.
const Duration swapAway = Duration(seconds: 82);

/// The node answered a write with this ATT error, whose code goes to the
/// log alone: the person can do nothing with it.
class AttException implements Exception, Spoken {
  final int code;
  const AttException(this.code);
  @override
  String words(AppLocalizations w) => w.linkAttError;
  @override
  String toString() => 'ATT error 0x${code.toRadixString(16)}';
}

/// The phone's bond no longer opens the node `node`: a phone paired with
/// it removed this one (spec "Phone link", The removed phone).
class NotOurs implements Exception, Spoken {
  final String node;
  const NotOurs(this.node);
  @override
  String words(AppLocalizations w) => w.linkNotOurs(shownName(node));
  @override
  String toString() => words(english);
}

/// Android kept its bond with the node `node`, which the app does not
/// count as the phone's, when asked to remove it. Android encrypts every
/// link to the node with it, which the node takes as a paired phone's or ends,
/// and pairs with its old keys while the node runs a new pairing (bench,
/// 2026-11-10), so the phone cannot use the node until the person
/// forgets it in the phone's Bluetooth settings (spec "Phone link",
/// Pairing, Public).
class BondKept implements Exception, Spoken {
  final String node;
  const BondKept(this.node);
  @override
  String words(AppLocalizations w) => bondKeptLine(node, w);
  @override
  String toString() => words(english);
}

/// What the person reads of a [BondKept] at `node`: what happened and the
/// way out; in `words`, by default the language spoken.
String bondKeptLine(String node, [AppLocalizations? words]) =>
    (words ?? tr).linkBondKept(shownName(node));

/// The link to the node `node` ended before the app had read it: the
/// node ended it, or went out of reach.
class LinkEnded implements Exception, Spoken {
  final String node;
  const LinkEnded(this.node);
  @override
  String words(AppLocalizations w) => w.linkEnded(shownName(node));
  @override
  String toString() => words(english);
}

/// The pairing did not complete: it was cancelled, the code typed was
/// not the one on the node's screen, or the node keeps as many phones as
/// it can and refused it (spec "Phone link", Pairing).
class NotPaired implements Exception, Spoken {
  const NotPaired();
  @override
  String words(AppLocalizations w) => w.linkNotPaired('PHONES FULL');
  @override
  String toString() => words(english);
}

abstract class NodeLink {
  Future<NodeInfo> readNode();

  /// Subscribes to Status, Given back and Notices. The subscriptions are
  /// not kept across connections, so this follows every connect.
  Future<void> subscribe();
  Future<Status> readStatus();
  Future<GivenBack?> readGivenBack();

  /// Notices: what became of the phone's messages lately told of, newest
  /// first.
  Future<List<Notice>> readNotices();
  Future<InboxMessage?> readInbox();

  /// Confirms the message `id` and the phone's before it; on a guest's
  /// link, moves its place there. Throws [AttException] 0x13 if `id` is
  /// not among the phone's messages after the last it confirmed (spec
  /// "Phone link", Receiving).
  Future<void> confirm(int id);

  /// Returns once the node has the message; throws [AttException] 0x80
  /// when it takes none now, and 0x0E when it did not take it in time.
  Future<void> send(Uint8List value);
  Future<void> setMapPoint(Position? p);

  Future<void> setClock(int utcS, int offsetMin);
  Future<NodeTime> readClock();

  /// The mailbox key, or none.
  Future<void> setHome(HomeSet? set);
  Future<NodeHome> readHome();

  /// The next read of Neighbours starts at `slot`.
  Future<void> setNeighboursFrom(int slot);
  Future<NeighbourPage> readNeighbours();

  /// Where an update stands.
  Future<UpdateProgress> readUpdate();

  /// Begins, commits or reboots ([encodeBegin], [encodeCommit],
  /// [encodeReboot]); throws [AttException] 0x81 when the node refuses,
  /// and [readUpdate] says why.
  Future<void> writeUpdate(Uint8List value);

  /// A piece of the image ([encodePiece]), without a response: the node
  /// takes it only where the bytes it holds end.
  Future<void> writePiece(Uint8List value);

  /// The phone's recipient tag at this node, by which a public node hands
  /// it its messages, with the app's versions and the person's `name`,
  /// which a paired phone's record keeps ([encodeRecipient]). Throws
  /// [AttException] 0x82 when the node and the app do not serve each
  /// other, and the node ends the link.
  Future<void> setRecipient(int tag, String name);

  /// The paired phone's alone: whether the node serves phones that have
  /// not paired.
  Future<bool> readPublic();
  Future<void> setPublic(bool public);

  /// The paired phone's alone: the node forgets its bond and ends the
  /// link.
  Future<void> unpair();

  /// The paired phone's alone: subscribes to Ask, whose answers
  /// [answerNotified] gives.
  Future<void> subscribeAsk();

  /// Asks the neighbour `id` for its status. The node answers the write
  /// at once; the neighbour's answer, if one comes, is notified.
  Future<void> ask(List<int> id);

  /// Has the node begin a burst, if it has a place: the relays in reach
  /// answer within about 4 s, and the node's neighbours and Status's
  /// counts change as it hears them (spec "Heartbeat", the burst). The
  /// node answers the write at once.
  Future<void> ping();

  /// The paired phones' alone: the next read of Phones lists the records
  /// from place `slot` on.
  Future<void> setPhonesFrom(int slot);
  Future<PhonesPage> readPhones();

  /// The node draws a fresh code on its screen.
  Future<void> askCode();

  /// Makes `change` to record `number`, with the `code` the node's screen
  /// shows; throws [AttException] 0x81 for another code or one past
  /// [codeTime], which the node then forgets, and 0x13 for a record or
  /// part the node does not hold, or a record without a home to make the
  /// owner's.
  Future<void> byCode(int number, RecordChange change, int code);

  /// Asks for the shortest connection interval, for a transfer; where
  /// the platform chooses the interval itself, nothing.
  Future<void> hurry();

  Stream<Status> get statusNotified;
  Stream<GivenBack?> get givenBackNotified;
  Stream<List<Notice>> get noticesNotified;
  Stream<Answer?> get answerNotified;

  /// Completes when the connection ends, from either side.
  Future<void> get closed;
  Future<void> close();
}
