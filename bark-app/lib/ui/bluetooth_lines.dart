// What the screens say of Bluetooth and Android's bonds: why bark wants
// Bluetooth, a bond Android kept, a pairing that failed, and the way to
// the phone's Bluetooth settings.

import 'package:flutter/material.dart';

import '../app.dart';
import '../l10n.dart';
import '../node_link.dart';
import 'common.dart';

/// While Android keeps a bond the app asked it to remove
/// (`Links.bondKept`): the line that says so, with the way to the
/// phone's Bluetooth settings.
class BondKeptLine extends StatelessWidget {
  final AppModel app;
  const BondKeptLine(this.app, {super.key});

  @override
  Widget build(BuildContext context) {
    final n = app.links.bondKept;
    if (n == null) return const SizedBox.shrink();
    return Card(
      color: Theme.of(context).colorScheme.errorContainer,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 8, 4),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(bondKeptLine(n)),
            Align(
              alignment: Alignment.centerRight,
              child: BluetoothSettingsButton(app),
            ),
          ],
        ),
      ),
    );
  }
}

/// What the person reads when pairing with a node the phone uses as a
/// guest failed for `e`: why, and that the phone goes on as before.
String notPairedLine(Object e) => e is NotPaired
    ? tr.commonNotPaired(said(e))
    : tr.commonPairingFailed(said(e));

/// Opens the phone's Bluetooth settings, where the person forgets a node.
class BluetoothSettingsButton extends StatelessWidget {
  final AppModel app;
  const BluetoothSettingsButton(this.app, {super.key});

  @override
  Widget build(BuildContext context) => TextButton(
    onPressed: () => openBluetoothSettings(context, app),
    child: Text(tr.commonBluetoothSettings),
  );
}

Future<void> openBluetoothSettings(BuildContext context, AppModel app) async {
  try {
    await app.notifier.openBluetoothSettings();
  } catch (e) {
    if (context.mounted) {
      say(context, tr.commonBluetoothSettingsFailed(said(e)));
    }
  }
}

/// Tells the person `text`, which asks them to forget a node in the
/// phone's Bluetooth settings, with the way there.
Future<void> askToForget(BuildContext context, AppModel app, String text) =>
    showDialog<void>(
      context: context,
      builder: (dialog) => AlertDialog(
        content: Text(text),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(dialog),
            child: Text(tr.notNow),
          ),
          FilledButton(
            onPressed: () {
              Navigator.pop(dialog);
              openBluetoothSettings(context, app);
            },
            child: Text(tr.commonBluetoothSettings),
          ),
        ],
      ),
    );

/// Says why bark wants Bluetooth before Android asks; whether to go on.
Future<bool> whyBluetooth(BuildContext context) async =>
    await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Bluetooth'),
        content: Text(tr.commonWhyBluetooth),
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
    false;
