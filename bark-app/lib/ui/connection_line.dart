// The line on the node the phone is on, why it is on it, and how the
// node fares.

import 'package:flutter/material.dart';

import '../app.dart';
import '../ble_link.dart' show strongDbm, weakDbm;
import '../l10n.dart';
import '../link.dart';
import '../session.dart';
import 'help_sheet.dart';
import 'time_words.dart';

/// The search's line while the phone is on no node and looks for its
/// home, a paired node or a public node, or waits for Bluetooth; null
/// when it does not look, while a connection is being made and while the
/// person scans.
String? lookingLine(AppModel app) {
  final l = app.links;
  if (!l.searchOn || !l.bluetoothAllowed || l.connecting) return null;
  if (!app.links.bluetoothOn) {
    return AppModel.searchLine(app.sought, bluetooth: false);
  }
  return app.links.scanning
      ? null
      : AppModel.searchLine(app.sought, bluetooth: true);
}

/// The line on the phone's node, one of four: on its home, on another
/// node it is paired with, on a public node as a guest, or on none, as
/// when a paired node is away to install a new version. Why is
/// [connectionHelp]'s to say.
String connectionLine(AppModel app) =>
    app.nodeLine ??
    app.installs.installingLine ??
    lookingLine(app) ??
    AppModel.notLookingLine;

/// Why the phone is on the node [connectionLine] names, or on none, in
/// a few plain sentences for the person who asks (`bark-app/README.md`,
/// "Screens"; roadmap D163, D171).
String connectionHelp(AppModel app) {
  final s = app.session;
  final lost = [for (final n in app.session.file.nodes.lost) shownName(n)];
  final lostLine = switch (lost) {
    [] => '',
    [final n] => '\n\n${tr.connectionLostOne(n)}',
    _ => '\n\n${tr.connectionLostMany(lost.join(', '))}',
  };
  final unserved = [
    for (final r in app.session.file.nodes.records)
      if (r.unserved) shownName(r.name),
  ];
  final unservedLine = switch (unserved) {
    [] => '',
    [final n] => '\n\n${tr.connectionUnservedOne(n)}',
    _ => '\n\n${tr.connectionUnservedMany(unserved.join(', '))}',
  };
  final others = '$lostLine$unservedLine';
  final install = app.installs.installHelp;
  if (install != null) return install;
  if (s.connected && !s.guest) {
    if (app.mailbox.atHome) return tr.connectionAtHome;
    final home = app.links.homeName == null
        ? tr.connectionPairedNoHome
        : app.links.movesHome
        ? '${tr.connectionPairedHome} ${tr.connectionMovesHome}'
        : tr.connectionPairedHome;
    return '${tr.connectionPaired} $home';
  }
  if (app.links.tappedGuest) return '${tr.connectionTappedGuest}$others';
  if (app.nodeLine != null) {
    final why = app.links.ownWeak
        ? tr.connectionGuestWeak
        : app.links.ownAway
        ? tr.connectionGuestAway
        : tr.connectionGuestNoneNear;
    return '$why ${tr.connectionGuestVisits}$others';
  }
  if (lookingLine(app) != null) {
    if (!app.links.bluetoothOn) return '${tr.connectionBluetoothOff}$others';
    if (app.links.searchFor == null) return '${tr.connectionLookPublic}$others';
    return '${tr.connectionLookPaired}$others';
  }
  return '${tr.connectionNotLooking}$others';
}

/// The button by [connectionLine] that opens [connectionHelp].
class ConnectionHelpButton extends StatelessWidget {
  final AppModel app;
  const ConnectionHelpButton(this.app, {super.key});

  @override
  Widget build(BuildContext context) => IconButton(
    tooltip: tr.commonWhyThisNode,
    icon: const Icon(Icons.info_outline),
    onPressed: () =>
        showHelp(context, connectionLine(app), connectionHelp(app)),
  );
}

/// How the connected node fares, in words: still in its first rotation,
/// with no place to send from, with no relay in reach, or how many other
/// nodes it hears; with none, whether texts wait on the phone, as they do
/// while the node does not say ready (spec "Phone link", Status, Sending).
String health(Session s) {
  final left = s.bootLeftS;
  if (left > 0) return tr.statusStarting(clock(left));
  final st = s.status;
  if (st?.noPlaceNoAnchor ?? false) return tr.statusNoPlace;
  final takes = st?.ready ?? false;
  if (st?.anchorless ?? false) {
    return takes ? tr.statusNoRelayNow : tr.statusNoRelay;
  }
  final n = st?.heard ?? 0;
  if (n > 0) return tr.statusHears(n);
  final update = s.around.updateInstead;
  if (update != null) return update;
  return takes ? tr.statusHearsNoneNow : tr.statusHearsNone;
}

/// A found node's signal in a word: strong, fair or weak.
String signalWord(int? rssi) => rssi == null
    ? tr.signalUnknown
    : rssi >= strongDbm
    ? tr.signalStrong
    : rssi < weakDbm
    ? tr.signalWeak
    : tr.signalFair;
