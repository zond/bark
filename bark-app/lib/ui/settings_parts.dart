// What Settings' sections share: a section's heading, a try that says
// why it failed, and a connection the person asks for, with what it says
// when it ends without one.

import 'package:flutter/material.dart';

import '../app.dart';
import '../ble_link.dart';
import '../l10n.dart';
import '../link.dart';
import '../node_link.dart';
import 'bluetooth_lines.dart';
import 'common.dart';
import 'help_sheet.dart';

/// A section's heading, with an info button where `help` says more.
class SettingsHeading extends StatelessWidget {
  final String title;
  final String? help;
  const SettingsHeading(this.title, {this.help, super.key});

  @override
  Widget build(BuildContext context) => Padding(
    padding: EdgeInsets.only(top: 24, bottom: help == null ? 8 : 0),
    child: Row(
      children: [
        Text(title, style: Theme.of(context).textTheme.titleLarge),
        if (help case final h?) HelpButton(title, h),
      ],
    ),
  );
}

/// Runs `f`, and if it fails says so in the sentence `failed` makes of
/// the error.
Future<void> trySay(
  BuildContext context,
  Future<void> Function() f,
  String Function(String error) failed,
) async {
  try {
    await f();
  } catch (e) {
    if (context.mounted) say(context, failed(said(e)));
  }
}

/// A connection the person asks for in Settings, whichever section asks.
class ConnectAsk {
  final AppModel app;
  ConnectAsk(this.app);

  /// A connection asked for has not ended: a second tap meanwhile is
  /// only answered, as it would close the link the first is making.
  bool _asked = false;

  /// Connects by `f`, at the first connection after asking to notify;
  /// `pairs` when `f` pairs, whose failure a dialog tells, as the person
  /// looks at the node's screen for the code then, not at a passing line;
  /// `asGuest` for a node the phone uses as a guest, which it goes on
  /// doing if `f` fails.
  Future<void> call(
    BuildContext context,
    Future<void> Function() f, {
    bool pairs = false,
    bool asGuest = false,
  }) async {
    if (_asked) {
      say(context, tr.settingsStillBusy);
      return;
    }
    _asked = true;
    try {
      await _once(context, f, pairs: pairs, asGuest: asGuest);
    } finally {
      _asked = false;
    }
  }

  Future<void> _once(
    BuildContext context,
    Future<void> Function() f, {
    bool pairs = false,
    bool asGuest = false,
  }) async {
    await app.askToNotify(
      () async =>
          await showDialog<bool>(
            context: context,
            builder: (context) => AlertDialog(
              title: Text(tr.settingsNotifications),
              content: Text(tr.settingsNotificationsWhy),
              actions: [
                TextButton(
                  onPressed: () => Navigator.pop(context, false),
                  child: Text(tr.notNow),
                ),
                FilledButton(
                  onPressed: () => Navigator.pop(context, true),
                  child: Text(tr.commonContinue),
                ),
              ],
            ),
          ) ??
          false,
    );
    try {
      await f();
    } on NotOurs catch (e) {
      if (context.mounted) await _notOurs(context, e);
    } on BondKept catch (e) {
      if (context.mounted) await askToForget(context, app, said(e));
    } catch (e) {
      if (!context.mounted) return;
      final why = asGuest
          ? notPairedLine(e)
          : e is NotPaired || e is LinkEnded || e is NotSeen
          ? '${said(e)}.'
          : pairs
          ? tr.settingsPairingFailed(said(e))
          : tr.settingsConnectingFailed(said(e));
      if (pairs) {
        await _notPaired(context, why);
      } else {
        say(context, why);
      }
    }
  }

  /// Tells why a pairing ended without one.
  Future<void> _notPaired(BuildContext context, String why) => showDialog<void>(
    context: context,
    builder: (context) => AlertDialog(
      title: Text(tr.settingsNotPaired),
      content: Text(why),
      actions: [
        FilledButton(
          onPressed: () => Navigator.pop(context),
          child: Text(tr.ok),
        ),
      ],
    ),
  );

  /// The node no longer holds this phone's bond: pair again, by the code
  /// on its screen, or leave it.
  Future<void> _notOurs(BuildContext context, NotOurs e) async {
    final again = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(tr.settingsNotOurs),
        content: Text(tr.settingsNotOursHow(shownName(e.node))),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(tr.notNow),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(tr.pairAgain),
          ),
        ],
      ),
    );
    final pair = app.links.pairAgain;
    if (again != true || pair == null || !context.mounted) return;
    await _once(context, pair, pairs: true);
  }
}
