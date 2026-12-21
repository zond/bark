// Small pieces the screens share: a snack bar, the session's notice, the
// window kept out of screenshots, a rebuild on every change, a button
// that runs once at a time, the phone's position on a tap, a capital
// letter, and dialogs that ask for a line of text or a yes.

import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../app.dart';
import '../card.dart';
import '../l10n.dart';
import '../link.dart';
import '../phone_place.dart';

/// Keeps the app's window out of screenshots, screen recordings and the
/// recents thumbnail while it shows `child`, which holds the person's
/// seed or a password that seals it (`FLAG_SECURE`, MainActivity.kt).
class Secret extends StatefulWidget {
  final Widget child;
  const Secret({required this.child, super.key});

  static const channel = MethodChannel('org.bark.bark_app/window');

  /// How many are shown: a dialog over another clears the flag only once
  /// both are gone.
  static int _shown = 0;

  static Future<void> _secure(bool on) async {
    try {
      await channel.invokeMethod<void>('secure', on);
    } on MissingPluginException {
      // No window to protect: the tests, without a phone.
    }
  }

  @override
  State<Secret> createState() => _SecretState();
}

class _SecretState extends State<Secret> {
  @override
  void initState() {
    super.initState();
    if (Secret._shown++ == 0) unawaited(Secret._secure(true));
  }

  @override
  void dispose() {
    if (--Secret._shown == 0) unawaited(Secret._secure(false));
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

void say(BuildContext context, String s) =>
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(s)));

/// The phone's position, asked as the person tapped for it; null, with
/// the person told why, and the way to the phone's settings where only
/// they can allow it, without one.
Future<Position?> phonePosition(BuildContext context, AppModel app) async {
  try {
    return await app.place.here();
  } on NoPlace catch (e) {
    if (!context.mounted) return null;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(said(e)),
        action: e.settings
            ? SnackBarAction(
                label: tr.placeOpenSettings,
                onPressed: app.place.openSettings,
              )
            : null,
      ),
    );
    return null;
  }
}

/// `s` with its first letter a capital.
String capital(String s) =>
    s.isEmpty ? s : '${s[0].toUpperCase()}${s.substring(1)}';

/// Rebuilds on every change of the model, the session and the contacts.
class Watch extends StatelessWidget {
  final AppModel app;
  final WidgetBuilder builder;
  const Watch(this.app, this.builder, {super.key});

  @override
  Widget build(BuildContext context) =>
      ListenableBuilder(listenable: app.changes, builder: (c, _) => builder(c));
}

/// The session's last notice, dismissible.
class NoticeCard extends StatelessWidget {
  final AppModel app;
  const NoticeCard(this.app, {super.key});

  @override
  Widget build(BuildContext context) {
    final n = app.session.notice;
    if (n == null) return const SizedBox.shrink();
    return Card(
      color: Theme.of(context).colorScheme.errorContainer,
      child: ListTile(
        title: Text(n.text),
        trailing: IconButton(
          icon: const Icon(Icons.close),
          onPressed: app.session.dismissNotice,
        ),
      ),
    );
  }
}

/// Asks for the person's name and sets it, as Settings and My card do.
Future<void> askMyName(BuildContext context, AppModel app) async {
  final n = await askText(
    context,
    tr.commonMyName,
    app.me.name,
    maxBytes: PersonCard.maxName,
  );
  if (n != null) await app.setName(n);
}

/// Asks for one line of text; null if the person cancels. A `secret` one,
/// the 12 words, is kept out of screenshots ([Secret]).
Future<String?> askText(
  BuildContext context,
  String label,
  String initial, {
  bool secret = false,
  int? maxBytes,
}) => showDialog<String>(
  context: context,
  builder: (_) => _TextAsk(label, initial, secret: secret, maxBytes: maxBytes),
);

/// [askText]'s dialog, which owns its field's controller.
class _TextAsk extends StatefulWidget {
  final String label;
  final String initial;
  final bool secret;
  final int? maxBytes;
  const _TextAsk(
    this.label,
    this.initial, {
    required this.secret,
    required this.maxBytes,
  });

  @override
  State<_TextAsk> createState() => _TextAskState();
}

class _TextAskState extends State<_TextAsk> {
  late final _c = TextEditingController(text: widget.initial);

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final secret = widget.secret;
    final maxBytes = widget.maxBytes;
    final ask = AlertDialog(
      // Its field stays in reach above the keyboard on a phone held sideways.
      scrollable: true,
      title: Text(widget.label),
      content: TextField(
        controller: _c,
        autofocus: true,
        textCapitalization: TextCapitalization.words,
        // The keyboard keeps no word of a secret.
        enableSuggestions: !secret,
        autocorrect: !secret,
        enableIMEPersonalizedLearning: !secret,
        // What would not fit is not typed, so the person sees the limit.
        inputFormatters: [
          if (maxBytes != null)
            TextInputFormatter.withFunction(
              (was, now) =>
                  utf8.encode(now.text).length <= maxBytes ? now : was,
            ),
        ],
        onSubmitted: (v) => Navigator.pop(context, v.trim()),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: Text(tr.cancel),
        ),
        FilledButton(
          onPressed: () => Navigator.pop(context, _c.text.trim()),
          child: Text(tr.save),
        ),
      ],
    );
    return secret ? Secret(child: ask) : ask;
  }
}

/// A button whose action runs one at a time: `once` gives the button its
/// action, or null, the button off, from the tap until that work ends,
/// so that a second tap meanwhile does not do it twice; `busy` while it
/// runs, for a progress mark.
class OneAtATime extends StatefulWidget {
  final Widget Function(
    BuildContext context,
    VoidCallback? Function(Future<void> Function() f) once,
    bool busy,
  )
  builder;
  const OneAtATime(this.builder, {super.key});

  @override
  State<OneAtATime> createState() => _OneAtATimeState();
}

class _OneAtATimeState extends State<OneAtATime> {
  bool _busy = false;

  VoidCallback? _once(Future<void> Function() f) => _busy
      ? null
      : () async {
          // A second tap before the button is built again.
          if (_busy) return;
          setState(() => _busy = true);
          try {
            await f();
          } finally {
            if (mounted) setState(() => _busy = false);
          }
        };

  @override
  Widget build(BuildContext context) => widget.builder(context, _once, _busy);
}

/// Asks the person to confirm `action`, which `body` explains; whether
/// they did.
Future<bool> confirm(
  BuildContext context,
  String title,
  String body,
  String action,
) async =>
    await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(title),
        content: Text(body),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(tr.cancel),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(action),
          ),
        ],
      ),
    ) ??
    false;
