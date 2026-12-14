// A firmware update of the connected node over the phone link (spec
// "Phone link", Updates): the image from the latest release or a file,
// sent in pieces, resumed from what the node holds after a lost link,
// committed, and the reboot into it, until the node is back; then
// whether the node hears anyone on its new image.

import 'dart:async';
import 'dart:io' show IOException;
import 'dart:math';

import 'package:crypto/crypto.dart' show sha256;
import 'package:flutter/foundation.dart';

import 'l10n.dart';
import 'link.dart';
import 'node_link.dart';
import 'on_link.dart';
import 'releases.dart';
import 'session.dart';

/// Pieces written between two reads of Update: the node's host queues 8
/// ATT PDUs for a link and drops one more, so seven pieces and the read
/// fit (spec "Phone link", Updates).
const int window = 7;

/// Windows in a row that move the bytes held not at all before the app
/// gives up: a node that takes no piece of 7 × 20.
const int stalledWindows = 20;

/// How long the app waits for the link's end after a reboot whose write
/// failed: the longest supervision timeout, 32 s (Bluetooth Core
/// Specification 5.0, Vol 6 Part B §4.5.2), by which a node that reset
/// without ending the link has lost it anyway.
const Duration rebootEnd = Duration(seconds: 32);

/// How long a node the app updated may hear no neighbour, sleepy ones
/// counted, before the app says it hears no one: as long as an image
/// gathered over the mesh listens before it gives itself up, three
/// worst-case rotations of heartbeats, 13 × 15 s each, and a heartbeat's
/// lateness, 872.8 ms (spec "Updates over the mesh", the install).
const Duration hearsNoOneAfter = Duration(
  microseconds: 3 * 13 * 15000000 + 872800,
);

/// The loader's watchdog period, `bark_image::TRIAL_SECONDS`: it resets an
/// image that hangs before it confirms itself (`bark-fw/README.md`,
/// "Updates").
const Duration trialWatchdog = Duration(seconds: 600);

/// The longest a node is away after a reboot into a new image, by what
/// its firmware does: the swap ([swapAway]), an image that hangs until
/// [trialWatchdog] resets it, and the swap back, no longer than the swap
/// (`bark-fw/README.md`, "Updates"). A node away longer is out of the
/// phone's reach, or does not boot.
final Duration backWithin = swapAway + trialWatchdog + swapAway;

/// An image in `file`, its hash checked.
FirmwareImage parseImage(List<int> file) =>
    FirmwareImage.parse(file, (b) => sha256.convert(b).bytes);

/// What the app does next with `image`, by what the node holds.
enum Step { begin, send, commit, reboot }

/// The next step for `image` on a node whose update reads `p`: from the
/// bytes it holds if they are the image's, else from the start.
Step next(UpdateProgress p, FirmwareImage image) {
  if (!p.holds(image)) return Step.begin;
  return switch (p.state) {
    UpdateState.idle => Step.begin,
    UpdateState.receiving => Step.send,
    UpdateState.staged => Step.commit,
    UpdateState.committed => Step.reboot,
  };
}

/// The node took none of the pieces of [stalledWindows] windows.
class Stalled implements Exception, Spoken {
  const Stalled();
  @override
  String words(AppLocalizations w) => w.updateStalled;
  @override
  String toString() => words(english);
}

/// Where the update stands, as the person sees it.
enum Phase {
  /// No image chosen, or one chosen and not yet sent.
  idle,

  /// Sending the image.
  sending,

  /// The link was lost while sending: it goes on when the node is back.
  paused,

  /// The node holds every byte; it checks them at the commit.
  staged,

  /// The node checks the image.
  committing,

  /// The node took it: the reboot swaps it in.
  committed,

  /// The node reboots and swaps; the app waits for it.
  rebooting,

  /// The node is back on the new image.
  done,

  /// The node refused, or the link failed in a way that does not resume.
  failed,
}

/// A finished update: the node `id` went from version `from` to `to` at
/// `at`.
typedef Updated = ({List<int> id, int from, int to, DateTime at});

/// The update of the connected node.
class Updater extends ChangeNotifier {
  final Session session;

  /// The MTU agreed for the link.
  final int Function() mtu;

  /// The latest release the app knows of (`releases.dart`).
  final Release? Function() release;

  Updater(this.session, this.mtu, {Release? Function()? release})
    : release = release ?? (() => null) {
    session.addListener(_onSession);
  }

  FirmwareImage? image;

  /// Where the image came from, for the person: its file's name, null
  /// for a file with none.
  String? from;

  Phase phase = Phase.idle;

  /// The image's bytes the node holds, as last read.
  int held = 0;

  /// The last thing the node said, or what went wrong, in the words
  /// given: made when shown, so it follows a change of language.
  String Function(AppLocalizations)? _message;

  /// [_message] in the language spoken.
  String? get message => _message?.call(tr);

  /// The node the image goes to, from the send that began it: what the
  /// app does next, and the update's outcome, are that node's alone.
  List<int>? _target;

  /// The version the node ran before the reboot.
  int? _before;

  Updated? _updated;

  /// The node updated last has heard a neighbour since it came back.
  bool _heard = false;

  /// Shows [hearsNoOne] when its time comes.
  Timer? _listening;

  /// Says the node is not back once [backWithin] is over.
  Timer? _away;

  /// The last update finished, while the connected node is the one it
  /// updated and still runs its version.
  Updated? get updated {
    final u = _updated;
    final n = session.node;
    if (u == null || n == null) return null;
    return listEquals(n.id, u.id) && n.image == u.to ? u : null;
  }

  /// The node updated last has heard no neighbour, sleepy or not, for
  /// [hearsNoOneAfter] since it came back on its new image, and is
  /// connected: the image may have broken its radio. A node updated from
  /// the phone keeps its image whatever it hears, as it may stand alone,
  /// so the person is told (spec "Phone link", Updates).
  bool get hearsNoOne {
    final u = updated;
    if (u == null || _heard || (session.status?.heard ?? 0) > 0) {
      return false;
    }
    return session.now().difference(u.at) >= hearsNoOneAfter;
  }

  /// Where the node, past its update, hears only nodes it shares no
  /// packet format with, the line that says which side needs an update,
  /// in place of [hearsNoOne]'s title and warning: its radio works.
  String? get sharesNone => session.around.updateInstead;

  /// The person has read [hearsNoOne]'s warning: it goes until the next
  /// update.
  void dismissHearsNoOne() {
    _heard = true;
    notifyListeners();
  }

  /// What [hearsNoOne] tells the person.
  String hearsNoOneWarning(Updated u) => tr.updateHearsNoOneWarning(u.to);

  /// The way back, behind the warning's help: the node stages no image
  /// below its own version, so the one it ran before goes on by USB.
  String hearsNoOneHelp(Updated u) =>
      tr.updateHearsNoOneHelp('bark-fw-${u.from}.uf2');

  /// The app is in an exchange with the node that runs without the
  /// person: sending the image, or waiting for its check. Closing the link
  /// then cuts it. Not while the node reboots: its link has ended, and
  /// closing another cuts nothing.
  bool get underWay => phase == Phase.sending || phase == Phase.committing;

  /// The link is to the node the update goes to, or to any node before
  /// the update has one: what the next step needs.
  bool get atNode {
    final n = session.connected ? session.node : null;
    final t = _target;
    return n != null && (t == null || listEquals(n.id, t));
  }

  /// Whether the chosen image, its progress and its actions are shown:
  /// not once the node runs it, when they say nothing more.
  bool get showsImage => image != null && phase != Phase.done;

  /// The chosen image is newer than the node runs, so the node would take
  /// it.
  bool get newer {
    final n = session.node;
    return n == null || (image?.version ?? 0) > n.image;
  }

  /// The latest release, if it carries an image newer than the node
  /// runs: what "Latest release" chooses.
  Release? get latest {
    final r = release();
    final n = session.node;
    if (r == null || r.image == null || n == null) return null;
    return r.firmware > n.image ? r : null;
  }

  /// Why there is no [latest], for the person; null when there is one,
  /// or no node to compare with.
  String? get noLatest {
    final r = release();
    final n = session.node;
    if (n == null || latest != null) return null;
    if (r == null) return tr.updateNoRelease;
    if (r.image == null) return tr.updateReleaseNoFirmware(r.n);
    if (r.firmware == n.image) return tr.updateRunsLatest(r.firmware);
    return tr.updateRunsNewer(r.firmware);
  }

  /// The link has closed since the reboot was asked for.
  bool _down = false;

  /// Told once the node is away for its reboot, with its ID and the
  /// version it reboots into, so that the search waits for it.
  void Function(List<int> id, int version)? away;

  /// [away] was told of this reboot.
  bool _awayTold = false;

  void _tellAway() {
    if (phase != Phase.rebooting || !_down || _awayTold) return;
    _awayTold = true;
    away?.call(_target!, image!.version);
  }

  bool _running = false;

  void _set(Phase p, [String Function(AppLocalizations)? m]) {
    if (p != Phase.rebooting) _away?.cancel();
    phase = p;
    _message = m;
    notifyListeners();
  }

  /// Chooses `i`, from `source`, for the next send; a file with no name
  /// has no `source`.
  void choose(FirmwareImage i, String? source) {
    image = i;
    from = source;
    held = 0;
    _target = null;
    _set(Phase.idle);
  }

  NodeLink _link() {
    final l = session.link;
    final n = session.node;
    if (l == null || n == null) throw NotOwned((w) => w.notConnected);
    final t = _target;
    if (t != null && !listEquals(n.id, t)) {
      throw NotOwned((w) => w.updateOtherNode(nodeLabel(t)));
    }
    if (session.guest) throw NotOwned((w) => w.updatePairedOnly);
    return l;
  }

  /// Sends the image from what the node holds, then commits it.
  Future<void> send() async {
    if (_running || image == null) return;
    _running = true;
    // A new send, not one that goes on, is to the node connected now.
    if (phase == Phase.idle || phase == Phase.failed) {
      _target = session.node?.id;
    }
    try {
      await _send(image!);
    } on AttException catch (e) {
      await _refused(e, Phase.staged);
    } on Stalled catch (e) {
      _set(Phase.failed, e.words);
    } catch (e) {
      session.note('Update: paused at $held B, $e');
      _set(Phase.paused, (w) => w.updatePaused);
    } finally {
      _running = false;
    }
  }

  Future<void> _send(FirmwareImage img) async {
    final link = _link();
    _set(Phase.sending);
    var p = await link.readUpdate();
    if (next(p, img) == Step.begin) {
      await link.writeUpdate(encodeBegin(img.header));
      session.note('Update: began version ${img.version}, ${img.length} B');
      p = await link.readUpdate();
    } else {
      session.note('Update: goes on from ${p.held} of ${img.length} B');
    }
    await link.hurry();
    final n = pieceBytes(min(mtu(), attMtu));
    var stalled = 0;
    while (next(p, img) == Step.send) {
      final from = p.held;
      held = from;
      notifyListeners();
      for (var k = 0, at = from; k < window && at < img.length; k++) {
        final end = min(at + n, img.length);
        await link.writePiece(encodePiece(at, img.bytes.sublist(at, end)));
        at = end;
      }
      p = await link.readUpdate();
      stalled = p.held > from ? 0 : stalled + 1;
      if (stalled >= stalledWindows) throw const Stalled();
    }
    held = p.held;
    switch (next(p, img)) {
      case Step.commit:
        await _commit(link, img);
      case Step.reboot:
        _set(Phase.committed, (w) => w.updateHolds(img.version));
      case Step.begin || Step.send:
        // The node no longer holds the image: the flash failed under a
        // piece, or another phone began an image in its place. The app
        // does not begin again, so that two phones do not take the node
        // from each other in turn (spec "Phone link", Updates).
        final flash = p.refused == Refusal.flash;
        _set(
          Phase.failed,
          (w) =>
              flash ? w.updateStopped(Refusal.flash.why(w)) : w.updateDisplaced,
        );
    }
  }

  Future<void> _commit(NodeLink link, FirmwareImage img) async {
    _set(Phase.committing);
    await link.writeUpdate(encodeCommit());
    session.note('Update: version ${img.version} committed');
    _set(Phase.committed, (w) => w.updateChecked(img.version));
  }

  /// Commits the image the node holds, again after a refusal for its
  /// battery.
  Future<void> commit() async {
    final img = image;
    if (_running || img == null) return;
    _running = true;
    try {
      await _commit(_link(), img);
    } on AttException catch (e) {
      await _refused(e, Phase.staged);
    } catch (e) {
      _set(Phase.failed, (w) => w.updateCommitFailed(said(e, w)));
    } finally {
      _running = false;
    }
  }

  /// The node refused: why, from Update. On a low battery the node keeps
  /// what it had, and the update stays at `kept`, to go on once it is
  /// on USB or charged.
  Future<void> _refused(AttException e, Phase kept) async {
    if (e.code != AttError.refused) {
      _set(Phase.failed, (w) => w.updateStopped(said(e, w)));
      return;
    }
    Refusal? why;
    try {
      why = (await session.link?.readUpdate())?.refused;
    } catch (_) {}
    session.note('Update: refused, ${why?.name ?? '?'}');
    final r = why;
    _set(
      r == Refusal.battery ? kept : Phase.failed,
      (w) => r == null ? w.updateRefusedNoReason : w.updateRefused(r.why(w)),
    );
  }

  /// Asks the node to reboot into the image; the app connects again once
  /// it is back.
  Future<void> reboot() async {
    if (_running) return;
    _running = true;
    try {
      final link = _link();
      _before = session.node?.image;
      _down = false;
      _awayTold = false;
      try {
        await link.writeUpdate(encodeReboot());
      } catch (e) {
        if (e is AttException && e.code == AttError.refused) rethrow;
        if (!await _ends(link)) rethrow;
        session.note('Update: the reboot\'s answer was lost to its end, $e');
      }
      session.note('Update: reboot asked');
      _set(Phase.rebooting, (w) => w.updateRestarts);
      _away?.cancel();
      _away = Timer(backWithin, () {
        if (phase == Phase.rebooting) {
          _set(Phase.rebooting, (w) => w.updateNotBack);
        }
      });
      _tellAway();
    } on AttException catch (e) {
      await _refused(e, Phase.committed);
    } catch (e) {
      _set(Phase.failed, (w) => w.updateRebootFailed(said(e, w)));
    } finally {
      _running = false;
    }
  }

  /// Whether `link` ends within [rebootEnd]. The node answers a reboot
  /// and then ends the link, and Android may report the write failed as
  /// that end overtakes the answer, with its catch-all GATT error 133
  /// (bench, 2026-11-07): a write that failed so is the reboot taken.
  Future<bool> _ends(NodeLink link) =>
      link.closed.then((_) => true).timeout(rebootEnd, onTimeout: () => false);

  void _onSession() {
    final n = session.node;
    if (n == null) {
      _down = true;
      _tellAway();
      return;
    }
    if (updated != null && (session.status?.heard ?? 0) > 0) _heard = true;
    // Another node, as the search may take while this one is away, is
    // neither sent this image nor judged by its version.
    if (!atNode) return;
    if (phase == Phase.paused && !_running) {
      unawaited(send());
    } else if (phase == Phase.rebooting && _down) {
      final want = image!.version;
      if (n.image == want) {
        _updated = (
          id: n.id,
          from: _before ?? 0,
          to: n.image,
          at: session.now(),
        );
        _heard = false;
        _listening?.cancel();
        _listening = Timer(hearsNoOneAfter, notifyListeners);
        _set(Phase.done);
        // After the phase moved: the note notifies this listener again.
        session.note('Update: version ${n.image} runs');
        return;
      }
      // Once: the node is back.
      _down = false;
      unawaited(_backOn(want, n.image));
    }
  }

  /// The node is back on `running`, not `want`: it dropped the reboot, as
  /// its battery fell to the low level before the swap, and still holds
  /// the image, which the person reboots into once it is charged or on
  /// USB; else the new image did not start.
  Future<void> _backOn(int want, int running) async {
    UpdateProgress? p;
    try {
      p = await session.link?.readUpdate();
    } catch (_) {}
    if (p?.state == UpdateState.committed && p?.refused == Refusal.battery) {
      session.note('Update: the reboot dropped, on a low battery');
      _set(Phase.committed, (w) => w.updateRefused(Refusal.battery.why(w)));
      return;
    }
    _set(Phase.failed, (w) => w.updateDidNotStart(want, running));
  }

  @override
  void dispose() {
    _listening?.cancel();
    _away?.cancel();
    session.removeListener(_onSession);
    super.dispose();
  }
}

/// The name a picked image is shown by: `name`, as the file picker gives
/// it, with the `.img` that images carry (`bark-fw/scripts/image.py`;
/// a release's `bark-fw-<N>.img`). Android's picker gives a copy of the
/// file, named with the extension of its type, `.bin` for one whose type
/// Android does not know, as an image's; null for a file with no name,
/// which the screen names in the language spoken.
String? pickedName(String name) {
  final dot = name.lastIndexOf('.');
  final base = dot > 0 ? name.substring(0, dot) : name;
  return base.isEmpty ? null : '$base.img';
}

/// The firmware could not be downloaded; the network's own words went to
/// the log, as they are no help to the person.
class DownloadFailed implements Exception, Spoken {
  const DownloadFailed();
  @override
  String words(AppLocalizations w) => w.updateDownloadFailed;
  @override
  String toString() => words(english);
}

/// The image of `r`, downloaded by `get` and checked, with its file name;
/// a network failure is told to `note` and thrown as [DownloadFailed].
Future<(FirmwareImage, String)> downloadImage(
  Release r,
  void Function(String) note, [
  Future<List<int>> Function(String url) get = httpGet,
]) async {
  final url = r.image;
  if (url == null) throw StateError('release ${r.n} has no ${r.imageName}');
  final List<int> file;
  try {
    file = await get(url);
  } on IOException catch (e) {
    note('Update: downloading ${r.imageName} failed: $e');
    throw const DownloadFailed();
  }
  return (parseImage(Uint8List.fromList(file)), r.imageName);
}
