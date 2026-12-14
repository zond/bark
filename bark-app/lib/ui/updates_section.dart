// Settings' Updates section: the check the person asks for, the app's
// version and the way to a newer one, the node's image and the way to
// send it a newer one (`README.md`, "Newer releases").

import 'package:flutter/material.dart';

import '../app.dart';
import '../app_update.dart';
import '../l10n.dart';
import '../releases.dart';
import 'settings_parts.dart';
import 'update_screen.dart';

class UpdatesSection extends StatefulWidget {
  final AppModel app;
  const UpdatesSection(this.app, {super.key});

  @override
  State<UpdatesSection> createState() => _UpdatesSectionState();
}

class _UpdatesSectionState extends State<UpdatesSection> {
  /// The outcome of the last check the person asked for: null before
  /// one, else whether the release list was reached.
  bool? _reached;

  AppModel get app => widget.app;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: _updates(),
  );

  Future<void> _check() async {
    final ok = await app.releases.check(now: true);
    if (context.mounted) setState(() => _reached = ok);
  }

  /// Updates: the check the person asks for, with its outcome; the app's
  /// version and the way to a newer one; the node's image and the way to
  /// send it a newer one. A firmware file for the bench is picked in
  /// Debug.
  List<Widget> _updates() {
    final r = app.releases;
    final s = app.session;
    final n = s.node;
    final appOut = r.appOut;
    final imageOut = s.guest ? null : r.imageOut(n);
    final reached = _reached;
    final get = appOut == null ? AppGet.idle : app.appUpdate.state(appOut.app);
    final percent = app.appUpdate.percent;
    final appLine = r.app == 0
        ? tr.updatesDevBuild
        : appOut == null
        ? tr.version(r.app)
        : switch (get) {
            AppGet.idle => tr.updatesAppOut(r.app, appOut.app),
            AppGet.downloading =>
              percent == null
                  ? tr.updatesAppDownloading(r.app, appOut.app)
                  : tr.updatesAppDownloadingPercent(r.app, appOut.app, percent),
            AppGet.ready => tr.updatesAppReady(r.app, appOut.app),
            AppGet.failed => tr.updatesAppFailed(r.app, appOut.app),
            AppGet.notStarted => tr.updatesAppNotStarted(r.app, appOut.app),
          };
    return [
      SettingsHeading(tr.updatesHeading),
      Row(
        children: [
          OutlinedButton(
            onPressed: r.checking || r.fetch == null ? null : _check,
            child: Text(tr.updatesCheck),
          ),
          const SizedBox(width: 16),
          if (r.checking)
            const SizedBox.square(
              dimension: 20,
              child: CircularProgressIndicator(strokeWidth: 2),
            ),
        ],
      ),
      if (reached != null && !r.checking)
        Padding(
          padding: const EdgeInsets.only(top: 8),
          child: Text(
            reached ? updatesLine(r, n, guest: s.guest) : tr.updatesUnreached,
          ),
        ),
      ListTile(
        contentPadding: EdgeInsets.zero,
        title: Text(tr.updatesApp),
        // A sentence of its own after the app's line.
        subtitle: Text(
          s.nodeNewer ? '$appLine. ${tr.updatesNodeNewer}' : appLine,
        ),
        trailing: appOut != null && get != AppGet.downloading
            ? FilledButton(
                onPressed: () => app.appUpdate.get(appOut),
                child: Text(
                  get == AppGet.failed || get == AppGet.notStarted
                      ? tr.updateTryAgain
                      : tr.updatesInstall,
                ),
              )
            : null,
      ),
      ListTile(
        contentPadding: EdgeInsets.zero,
        title: Text(tr.updatesNodeFirmware),
        subtitle: Text(
          n == null
              ? tr.nodeNotConnected
              : s.guest
              ? tr.updatesGuest
              : imageOut != null
              ? tr.updatesFirmwareOut(n.image, imageOut.firmware)
              : n.image == 0
              ? tr.updatesDevBuild
              : tr.version(n.image),
        ),
        trailing: imageOut != null
            ? FilledButton(
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute(
                    builder: (_) => UpdateScreen(app, release: imageOut),
                  ),
                ),
                child: Text(tr.sendToNode),
              )
            : null,
      ),
    ];
  }
}
