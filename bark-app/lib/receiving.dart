// The node's inbox, read to its end: each message kept before it is
// confirmed, so that one lost with the link is read again and kept once
// (spec "Phone link", Receiving), and a guest's read resumed where its
// last errand at that node left off (spec "Phone link", Public nodes).

import 'dart:math';

import 'package:flutter/foundation.dart';

import 'l10n.dart';
import 'link.dart';
import 'message_file.dart';
import 'node_link.dart';
import 'on_link.dart';
import 'received.dart';

/// How many times in a row the app confirms one message the node answers
/// 0x0E, not finished in time, before it leaves the rest for the next
/// read: a choice, as each try costs the node a search through its ring.
const int confirmTries = 3;

class Receiving {
  final OnLink session;

  /// Where what is received is kept, and from which node a guest last
  /// kept a message.
  final MessageFile file;

  Receiving(this.session, this.file);

  /// Reads a message from the inbox and keeps what it says; without one
  /// the payload is kept as it came.
  Future<void> Function(InboxMessage)? reader;

  /// Told of each message kept, once.
  void Function(Received)? kept;

  /// Whether the guest link read every item that waits for the person at
  /// its node.
  bool guestRead = false;

  /// The link whose inbox is being read, until that read ends: a read
  /// left over from a link gone does not hold up the next link's.
  NodeLink? _draining;

  /// An inbox message is read and not yet confirmed on the link.
  bool get reading => _draining != null && _draining == session.link;

  /// A link came up; a guest's has yet to read its mail.
  void attached() => guestRead = false;

  /// Reads a guest's mail at its node, `tagged` when the person's tag
  /// there was written.
  Future<void> readAsGuest(NodeLink link, NodeInfo n, bool tagged) async {
    // Without its tag at the node the guest has no messages there.
    if (!tagged) session.note('Inbox: not read, no tag written');
    guestRead = tagged && await _resume(link, n) && await drain();
  }

  /// A guest's link begins before the oldest message in the node's ring:
  /// the guest writes the ID of the last it kept from the node, so that it
  /// reads on from there. Not found, as when the ring has wrapped past it
  /// or begun again, it reads from the oldest, and those it kept already
  /// are passed over by their IDs ([_keep]); nothing is amiss (spec "Phone
  /// link", Public nodes). A write that fails otherwise leaves the guest's
  /// place unknown, and the inbox is not read: the next errand tries
  /// again. Whether the inbox is to be read.
  Future<bool> _resume(NodeLink link, NodeInfo n) async {
    final id = file.nodes.of(nodeName(n.id)).lastKept;
    if (id == null) return true;
    try {
      await link.confirm(id);
      session.note('Inbox: on from ${msgIdHex(id)}');
    } on AttException catch (e) {
      if (e.code != AttError.valueNotAllowed) {
        session.note('Inbox: on from ${msgIdHex(id)}: $e');
        return false;
      }
      session.note('Inbox: ${msgIdHex(id)} not found, from the oldest');
    } catch (e) {
      session.note('Inbox: on from ${msgIdHex(id)}: $e');
      return false;
    }
    return true;
  }

  /// Reads the inbox until it reads empty, keeping each message before
  /// confirming it, so that one lost with the link is read again and kept
  /// once (spec "Phone link", Receiving). A guest saves the ID of each it
  /// keeps, where its next link reads on from ([_resume]). A confirmation
  /// answered 0x13 is read past, one answered 0x0E tried again up to
  /// [confirmTries] times. Whether it read the inbox to its end.
  ///
  /// A guest is told nothing of a fault here, only logs it: its errand
  /// runs unasked at a node not the person's, which ends the link 30 s
  /// after it began, reading or not, and the next errand reads on from the
  /// ID kept (spec "Phone link", Public nodes).
  Future<bool> drain() async {
    final link = session.link, n = session.node;
    if (_draining == link || link == null || n == null) return false;
    _draining = link;
    final asGuest = session.guest ? file.nodes.of(nodeName(n.id)) : null;
    void fault(String Function(AppLocalizations) words) =>
        asGuest != null ? session.note(words(english)) : session.tellIn(words);
    // The confirmation answered 0x13 just before, and the ID whose
    // confirmations were answered 0x0E in a row, with how many.
    ({int id, AttException e})? refused;
    int? slow;
    var slowTries = 0;
    try {
      while (session.link == link) {
        final m = await link.readInbox();
        if (m == null) return true;
        session.note('Inbox: ${msgIdHex(m.msgId)}, ${m.payload.length} bytes');
        // A 0x13 changes nothing, so the node that gives the same message
        // again is at fault; stop rather than read it in a loop.
        if (refused case (:final id, :final e) when id == m.msgId) {
          fault((w) => w.sessionConfirmRefused(said(e, w)));
          return false;
        }
        refused = null;
        if (m.msgId != slow) slowTries = 0;
        await _keep(m);
        if (asGuest != null) {
          asGuest.lastKept = m.msgId;
          await file.save(state: true);
        }
        try {
          await link.confirm(m.msgId);
          session.note('Inbox: confirmed ${msgIdHex(m.msgId)}');
        } on AttException catch (e) {
          session.note('Inbox: ${msgIdHex(m.msgId)} not confirmed: $e');
          if (e.code == AttError.valueNotAllowed) {
            // Not among the phone's messages any more: the ring wrapped
            // past it, or another phone of the person confirmed it first.
            // It is kept; read on.
            refused = (id: m.msgId, e: e);
          } else if (e.code == AttError.unlikelyError &&
              ++slowTries < confirmTries) {
            // Not finished in time, the place not moved: read and
            // confirm again (spec "Phone link", Receiving).
            slow = m.msgId;
          } else {
            fault(
              (w) => e.code == AttError.unlikelyError
                  ? w.sessionConfirmLate(said(e, w))
                  : w.sessionConfirmRefused(said(e, w)),
            );
            return false;
          }
        }
      }
    } catch (e) {
      fault((w) => w.sessionInboxFailed(said(e, w)));
    } finally {
      if (_draining == link) _draining = null;
      session.changed();
    }
    return false;
  }

  /// Keeps a message before it is confirmed. One read again, after a
  /// confirmation that was lost, is not kept twice.
  Future<void> _keep(InboxMessage m) async {
    final read = reader;
    if (read != null) return read(m);
    final dup = file.received.any(
      (r) => r.id == m.msgId && listEquals(r.payload, m.payload),
    );
    if (dup) return;
    await addReceived(Received(m.msgId, m.payload, session.now()));
  }

  /// Keeps a received message.
  Future<void> addReceived(Received r) async {
    file.received.add(r);
    session.changed();
    kept?.call(r);
    await file.save(received: [r]);
  }

  /// Payloads that open for nobody here kept at most, the newest: as many
  /// items as a home's ring holds (spec "Phone link", The payload,
  /// Recipient tag).
  static const unopenedKept = 1024;

  /// Keeps a payload that opens for nobody here, to try again when a card
  /// comes; the oldest such is dropped beyond [unopenedKept].
  Future<void> keepUnopened(Received r) async {
    final kept = file.received.where((x) => x.from == null).toList();
    final drop = kept.take(max(0, kept.length + 1 - unopenedKept)).toList();
    for (final d in drop) {
      file.received.remove(d);
    }
    file.received.add(r);
    session.changed();
    await file.save(forgotten: drop, received: [r]);
  }

  /// The parts of `r`'s text that have come, by number from 1, null
  /// where one has not.
  List<Received?> partsOf(Received r) {
    final parts = List<Received?>.filled(r.of, null);
    for (final x in file.received) {
      if (x.body != null && (identical(x, r) || x.sameText(r))) {
        parts[x.part - 1] = x;
      }
    }
    return parts;
  }
}
