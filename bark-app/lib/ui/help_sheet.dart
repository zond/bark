// The help: a button that opens a sheet of plain words under a title.

import 'package:flutter/material.dart';

import '../l10n.dart';

/// An info button that opens `body` under `title`, for whoever asks.
class HelpButton extends StatelessWidget {
  final String title;
  final String body;
  const HelpButton(this.title, this.body, {super.key});

  @override
  Widget build(BuildContext context) => IconButton(
    tooltip: tr.commonAbout(title),
    icon: const Icon(Icons.info_outline),
    onPressed: () => showHelp(context, title, body),
  );
}

/// A sheet of `body` under `title`.
Future<void> showHelp(BuildContext context, String title, String body) =>
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      builder: (context) => SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(16),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(title, style: Theme.of(context).textTheme.titleLarge),
              const SizedBox(height: 8),
              Text(body),
            ],
          ),
        ),
      ),
    );
