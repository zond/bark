// The sheet a tap on a message opens: its marks now, what may be done
// with it, its details, and what each mark means.

import 'package:flutter/material.dart';

import '../l10n.dart';

/// What the sheet of a message shows, from its top: the marks it bears
/// now, each with what it means; what a person may do with it; its
/// details that its bubble does not show, as label and value; and what
/// each mark means, behind one line when its own marks come first.
typedef MessageSheet = ({
  List<(IconData, String, String)> now,
  List<(IconData, String, VoidCallback)> actions,
  List<(String, String)> details,
  List<(IconData, String, String)> marks,
});

/// Opens the sheet `sheet` makes, made anew as `live` changes, so that it
/// never shows a state the message has left. An action closes the sheet
/// before it runs.
Future<void> explainMessage(
  BuildContext context,
  MessageSheet Function() sheet, {
  Listenable? live,
}) => showModalBottomSheet<void>(
  context: context,
  showDragHandle: true,
  isScrollControlled: true,
  builder: (context) {
    Widget body(BuildContext context) {
      final text = Theme.of(context).textTheme;
      final (:now, :actions, :details, :marks) = sheet();
      final meanings = [
        for (final (icon, title, words) in marks)
          ListTile(
            leading: Icon(icon),
            title: Text(title),
            subtitle: Text(words),
          ),
      ];
      return SafeArea(
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (final (icon, title, words) in now)
                ListTile(
                  leading: Icon(icon),
                  title: Text(title, style: text.titleMedium),
                  subtitle: Text(words),
                ),
              for (final (icon, title, act) in actions)
                ListTile(
                  leading: Icon(icon),
                  title: Text(title),
                  onTap: () {
                    Navigator.pop(context);
                    act();
                  },
                ),
              if (now.isNotEmpty || actions.isNotEmpty) const Divider(),
              if (details.isNotEmpty) ...[
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 0, 16, 4),
                  child: Text(tr.commonThisMessage, style: text.titleMedium),
                ),
                for (final (label, value) in details)
                  Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 16,
                      vertical: 4,
                    ),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(label),
                        const SizedBox(width: 16),
                        Expanded(
                          child: SelectableText(
                            value,
                            textAlign: TextAlign.end,
                          ),
                        ),
                      ],
                    ),
                  ),
                const Divider(),
              ],
              if (now.isEmpty)
                ...meanings
              else
                ExpansionTile(
                  key: const ValueKey('marks'),
                  title: Text(tr.threadWhatMarksMean),
                  children: meanings,
                ),
            ],
          ),
        ),
      );
    }

    return live == null
        ? body(context)
        : ListenableBuilder(listenable: live, builder: (c, _) => body(c));
  },
);
