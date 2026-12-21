// The lines about the home and the card on the first screen and in
// Settings: a home given, a public node offered as the home, what the
// home answered, and a card not yet sent.

import 'package:flutter/material.dart';

import '../app.dart';
import '../l10n.dart';
import '../link.dart';
import 'bluetooth_lines.dart';
import 'common.dart';
import 'help_sheet.dart';

/// The homes contacts gave the person, or only `of`'s, each with **Use
/// it** and **Not now** (`README.md`, "A home given").
class GiftLines extends StatelessWidget {
  final AppModel app;
  final String? of;
  const GiftLines(this.app, {this.of, super.key});

  @override
  Widget build(BuildContext context) => Column(
    children: [
      for (final c in app.contacts.list)
        if (c.gift case final g? when of == null || of == c.key)
          Card(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 12, 8, 4),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(tr.commonGift(c.name, nodeLabel(g.home.id))),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.end,
                    children: [
                      HelpButton(tr.commonGiftTitle, tr.commonGiftHelp),
                      TextButton(
                        onPressed: () => app.home.declineGift(c),
                        child: Text(tr.notNow),
                      ),
                      OneAtATime(
                        (context, once, _) => TextButton(
                          onPressed: once(() async {
                            try {
                              final r = await app.home.useGift(c);
                              if (context.mounted) say(context, r);
                            } catch (e) {
                              if (context.mounted) {
                                say(context, tr.failed(said(e)));
                              }
                            }
                          }),
                          child: Text(tr.commonUseGift),
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
    ],
  );
}

/// While no home is set and the phone uses a public node as a guest that
/// can be one (`Home.offerHome`): makes it the home in one tap,
/// pairing first; why is behind its help.
class HomeOfferLine extends StatelessWidget {
  final AppModel app;
  const HomeOfferLine(this.app, {super.key});

  @override
  Widget build(BuildContext context) {
    if (!app.home.offerHome) return const SizedBox.shrink();
    return Card(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 8, 4),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(tr.commonHomeOffer),
            Row(
              mainAxisAlignment: MainAxisAlignment.end,
              children: [
                HelpButton(tr.homeNode, tr.commonHomeOfferHelp),
                TextButton(onPressed: app.home.notHome, child: Text(tr.notNow)),
                TextButton(
                  onPressed: app.links.connecting
                      ? null
                      : () async {
                          try {
                            final r = await app.home.homeHere();
                            if (context.mounted) say(context, r);
                          } catch (e) {
                            if (context.mounted) say(context, notPairedLine(e));
                          }
                        },
                  child: Text(tr.setHome),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// Tells what the home answered the person, once, on the screen in front
/// (`Mailbox.news`): Check now's "No new mail", or a command's outcome.
/// Shows nothing itself.
class MailNews extends StatefulWidget {
  final AppModel app;
  const MailNews(this.app, {super.key});

  @override
  State<MailNews> createState() => _MailNewsState();
}

class _MailNewsState extends State<MailNews> {
  AppModel get app => widget.app;
  Listenable? _changes;
  bool _current = true;

  @override
  void initState() {
    super.initState();
    _changes = app.changes..addListener(_tell);
  }

  @override
  void didUpdateWidget(MailNews old) {
    super.didUpdateWidget(old);
    if (old.app == app) return;
    _changes?.removeListener(_tell);
    _changes = app.changes..addListener(_tell);
  }

  // Told again as the screen above this one closes.
  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _current = ModalRoute.of(context)?.isCurrent != false;
    _tell();
  }

  @override
  void dispose() {
    _changes?.removeListener(_tell);
    super.dispose();
  }

  /// Says the news once, after the frame: another screen's teller would
  /// take it unseen.
  void _tell() {
    if (!_current || app.mailbox.news == null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final news = app.mailbox.news;
      if (!mounted || !_current || news == null) return;
      app.mailbox.news = null;
      say(context, news);
    });
  }

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}

/// While the card has changed and not gone to the contacts, says why, with
/// **Send my card**: the app sends no card by itself (roadmap D126).
class SendCardLine extends StatelessWidget {
  final AppModel app;
  final EdgeInsetsGeometry? padding;
  const SendCardLine(this.app, {this.padding, super.key});

  @override
  Widget build(BuildContext context) {
    if (!app.cardUnsent) return const SizedBox.shrink();
    final n = app.contacts.list.length;
    return ListTile(
      contentPadding: padding,
      leading: const Icon(Icons.badge_outlined),
      title: Text(app.cardChange),
      subtitle: Text(tr.commonCardOld(n)),
      trailing: OneAtATime(
        (context, once, _) => FilledButton(
          onPressed: once(() async {
            try {
              await app.messenger.sendCardToAll();
              if (context.mounted) say(context, tr.commonCardQueued);
            } catch (e) {
              if (context.mounted) say(context, tr.commonCardFailed(said(e)));
            }
          }),
          child: Text(tr.commonSendCard),
        ),
      ),
    );
  }
}
