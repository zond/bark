// What a sent text's state means to the person: its label in words, the
// marks it bears, and what each mark, sent or received, means.

import 'package:flutter/material.dart';

import '../l10n.dart';
import '../link.dart';
import '../outgoing.dart';
import '../session.dart';
import 'common.dart';
import 'time_words.dart';

/// What a sent text's state means to the person, in words that claim no
/// more than the app knows: once the node has taken a message the network
/// says nothing more unless it gives it back (spec "Addresses") or a
/// notice comes (spec "Phone link", Sending, Notices).
/// Lower case, as it follows other words; [capital] for a line of its own.
String stateLabel(Session s, Outgoing o) => switch (o) {
  OutText(arrivedAt: final a?) => arrivedLabel(a.toward),
  OutText(notFound: true) => tr.sentNotFound,
  _ when o.noWay => tr.sentNoPath,
  _ => _stateLabel(s, o),
};

/// Arrived at their node, or at their home for an attempt that went
/// there.
String arrivedLabel(Toward t) => switch (t) {
  Toward.there => tr.sentArrived,
  Toward.home => tr.sentArrivedHome,
};

String _stateLabel(Session s, Outgoing o) => switch (o.state) {
  OutState.queued => tr.sentQueued,
  OutState.writing => tr.sentWriting,
  OutState.taken => tr.sentTaken,
  // Given back, it always has a why.
  OutState.givenBack => switch (o.why!) {
    Why.noNeighbour => noNeighbourLabel(s),
    Why.busy => switch (s.sending.waitLeftS(o)) {
      0 => tr.sentBusyNow,
      final w => tr.sentBusyIn(clock(w)),
    },
  },
  OutState.refused => tr.sentRefused,
};

/// What a text given back for want of a neighbour says: that the node
/// hears no other, or, where it hears only nodes it shares no packet
/// format with, which side needs an update (spec "The neighbour map").
String noNeighbourLabel(Session s) =>
    s.around.sentInstead ?? tr.sentNoNeighbour;

/// The marks of a sent text: its states, in the order it moves through
/// them, and the reaction it may get.
enum SentMark {
  queued,
  writing,
  taken,
  arrived,
  arrivedHome,
  busy,
  noNeighbour,
  noPath,
  notFound,
  refused,
  reaction,
}

/// A mark's icon, its title and what it means, for the sheet a tap on the
/// text opens; with `again` false, for a text that cannot be sent again,
/// what it means does not offer Send again.
(IconData, String, String) sentMarkHelp(
  SentMark m, {
  bool again = true,
}) => switch (m) {
  SentMark.queued => (
    Icons.schedule,
    capital(tr.sentQueued),
    tr.sentQueuedHelp,
  ),
  SentMark.writing => (Icons.sync, capital(tr.sentWriting), tr.sentWritingHelp),
  SentMark.taken => (Icons.check, capital(tr.sentTaken), tr.sentTakenHelp),
  SentMark.arrived => (
    Icons.done_all,
    capital(tr.sentArrived),
    tr.sentArrivedHelp,
  ),
  SentMark.arrivedHome => (
    Icons.done_all,
    capital(tr.sentArrivedHome),
    tr.sentArrivedHomeHelp,
  ),
  SentMark.busy => (Icons.hourglass_bottom, tr.sentBusy, tr.sentBusyHelp),
  SentMark.noNeighbour => (
    Icons.wifi_tethering_off,
    capital(tr.sentNoNeighbour),
    tr.sentNoNeighbourHelp,
  ),
  SentMark.noPath => (
    Icons.wrong_location,
    capital(tr.sentNoPath),
    '${tr.sentNoPathHelp} ${again ? tr.sentNoPathAgainHelp : '${tr.sentAgainNoMore}.'}',
  ),
  SentMark.notFound => (
    Icons.person_off_outlined,
    capital(tr.sentNotFound),
    '${tr.sentNotFoundHelp} ${again ? tr.sentNotFoundAgainHelp : '${tr.sentAgainNoMore}.'}',
  ),
  SentMark.refused => (
    Icons.block,
    capital(tr.sentRefused),
    tr.sentRefusedHelp,
  ),
  SentMark.reaction => (
    Icons.add_reaction_outlined,
    tr.sentReaction,
    tr.sentReactionHelp,
  ),
};

/// The state mark of one part of a sent text: arrived, by an arrived
/// notice of any attempt, wins over every other.
SentMark sentMarkOf(Outgoing o) => switch (o) {
  OutText(arrivedAt: Attempt(toward: Toward.there)) => SentMark.arrived,
  OutText(arrivedAt: Attempt(toward: Toward.home)) => SentMark.arrivedHome,
  OutText(notFound: true) => SentMark.notFound,
  _ when o.noWay => SentMark.noPath,
  _ => _stateMarkOf(o),
};

SentMark _stateMarkOf(Outgoing o) => switch (o.state) {
  OutState.queued => SentMark.queued,
  OutState.writing => SentMark.writing,
  OutState.taken => SentMark.taken,
  // Given back, it always has a why.
  OutState.givenBack => switch (o.why!) {
    Why.noNeighbour => SentMark.noNeighbour,
    Why.busy => SentMark.busy,
  },
  OutState.refused => SentMark.refused,
};

/// The marks a sent text bears now, in [SentMark]'s order: its parts'
/// states, one each, and its reaction if it has one.
List<SentMark> sentMarksNow(List<OutText> outs) => [
  for (final m in SentMark.values)
    if (m == SentMark.reaction
        ? outs.first.reaction != null
        : outs.any((o) => sentMarkOf(o) == m))
      m,
];

/// What each mark on a received text means, for the sheet a tap on its
/// marks opens; checked against the spec's "Payload" and "Mailbox"
/// sections and the parts of a long text (roadmap D137).
List<(IconData, String, String)> get receivedMarks => [
  (
    Icons.add_reaction_outlined,
    tr.receivedYourReaction,
    tr.receivedYourReactionHelp,
  ),
  (Icons.gpp_maybe, tr.receivedFirst, tr.receivedFirstHelp),
  (Icons.markunread_mailbox, tr.receivedMailbox, tr.receivedMailboxHelp),
  (Icons.more_horiz, tr.receivedParts, tr.receivedPartsHelp),
  (Icons.schedule, tr.receivedTime, tr.receivedTimeHelp),
];

/// Whether a sent text's parts are all here and all bear one mark, so
/// that one part's marks stand for them all: a text whose other parts
/// were cancelled is not sent whole. Arrived at their node and at their
/// home agree: the text has arrived.
bool partsAgree(List<OutText> outs) {
  SentMark mark(OutText o) => switch (sentMarkOf(o)) {
    SentMark.arrivedHome => SentMark.arrived,
    final m => m,
  };
  return outs.length == outs.first.of &&
      outs.every((o) => mark(o) == mark(outs.first));
}

/// A sent text's parts' states in words when they differ: how many of its
/// parts have arrived, once one has, else how many the node has taken;
/// and the first problem of a part not arrived.
String partsLabel(Session s, List<OutText> outs) {
  final arrived = outs.where((o) => o.arrived).length;
  final taken = outs.where((o) => o.state == OutState.taken).length;
  final problem = outs
      .where(
        (o) =>
            !o.arrived &&
            (o.notFound ||
                o.noWay ||
                o.state == OutState.givenBack ||
                o.state == OutState.refused),
      )
      .firstOrNull;
  return [
    if (arrived > 0)
      tr.sentPartsArrived(arrived, outs.first.of)
    else
      tr.sentPartsSent(taken, outs.first.of),
    if (problem != null)
      tr.sentPartProblem(problem.part, stateLabel(s, problem)),
  ].join(', ');
}

/// A sent text's state in words, one part's or the parts'.
String textLabel(Session s, List<OutText> outs) =>
    partsAgree(outs) ? stateLabel(s, outs.first) : partsLabel(s, outs);
