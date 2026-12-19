// Small pieces the screens share.

import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../app.dart';
import '../ble_link.dart' show strongDbm, weakDbm;
import '../card.dart';
import '../l10n.dart';
import '../link.dart';
import '../node_link.dart';
import '../phone_place.dart';
import '../outgoing.dart';
import '../session.dart';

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

/// The second's tick of what a screen shows that moves with the clock
/// alone, such as "sending again in 0:42" or "20 min ago". It runs only
/// while a [Ticking] is shown and the app is in front, so it wakes nothing
/// else: what changes the model's state at a set time has its own timer.
class Seconds extends ChangeNotifier {
  Seconds._();
  static final Seconds instance = Seconds._();

  Timer? _timer;
  bool _front = true;

  /// The app's window is in front; set by the app as that changes.
  set front(bool f) {
    _front = f;
    _run();
  }

  @override
  void addListener(VoidCallback listener) {
    super.addListener(listener);
    _run();
  }

  @override
  void removeListener(VoidCallback listener) {
    super.removeListener(listener);
    _run();
  }

  void _run() {
    if (hasListeners && _front) {
      _timer ??= Timer.periodic(
        const Duration(seconds: 1),
        (_) => notifyListeners(),
      );
    } else {
      _timer?.cancel();
      _timer = null;
    }
  }
}

/// Builds `builder` again every second ([Seconds]) while `when` holds as
/// it is built, else once.
class Ticking extends StatelessWidget {
  final bool when;
  final WidgetBuilder builder;
  const Ticking(this.builder, {this.when = true, super.key});

  @override
  Widget build(BuildContext context) => when
      ? ListenableBuilder(
          listenable: Seconds.instance,
          builder: (c, _) => builder(c),
        )
      : builder(context);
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

String clock(int s) => '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}';

/// Hours and minutes, or the date too when not today.
String when(DateTime t) {
  final l = t.toLocal();
  final n = DateTime.now();
  String two(int v) => v.toString().padLeft(2, '0');
  final hm = '${two(l.hour)}:${two(l.minute)}';
  if (l.year == n.year && l.month == n.month && l.day == n.day) return hm;
  return '${l.year}-${two(l.month)}-${two(l.day)} $hm';
}

/// How long ago, in a few words.
String ago(Duration d) {
  if (d.inMinutes < 1) return tr.timeJustNow;
  if (d.inHours < 1) return tr.timeMinutesAgo(d.inMinutes);
  if (d.inDays < 2) return tr.timeHoursAgo(d.inHours);
  return tr.timeDaysAgo(d.inDays);
}

/// A GPS reading, as `reading` says it, and how long ago it was by its age
/// code `age`; a reading this minute stands alone (spec "Neighbour
/// status").
String gpsReading(String reading, int age) => switch (gpsAgeMinutes(age)) {
  null => tr.noReading,
  0 => reading,
  final m => tr.factGpsAgo(reading, ago(Duration(minutes: m))),
};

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

/// The day a record's person was last seen, as a node counts it
/// ([dayOf]), in words against `now`: "today", "yesterday", "N days ago",
/// or "never" when the node had no time at any of its links.
String lastSeen(int day, DateTime now) {
  final d = dayOf(day);
  if (d == null) return tr.timeNever;
  final t = now.toUtc();
  final ago = DateTime.utc(t.year, t.month, t.day).difference(d).inDays;
  return switch (ago) {
    <= 0 => tr.timeToday,
    1 => tr.timeYesterday,
    _ => tr.timeDaysAgo(ago),
  };
}

/// `s` with its first letter a capital.
String capital(String s) =>
    s.isEmpty ? s : '${s[0].toUpperCase()}${s.substring(1)}';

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

/// While Android keeps a bond the app asked it to remove
/// ([AppModel.bondKept]): the line that says so, with the way to the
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
                        onPressed: () => app.mailbox.declineGift(c),
                        child: Text(tr.notNow),
                      ),
                      OneAtATime(
                        (context, once, _) => TextButton(
                          onPressed: once(() async {
                            try {
                              final r = await app.mailbox.useGift(c);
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
/// can be one (`Mailbox.offerHome`): makes it the home in one tap,
/// pairing first; why is behind its help.
class HomeOfferLine extends StatelessWidget {
  final AppModel app;
  const HomeOfferLine(this.app, {super.key});

  @override
  Widget build(BuildContext context) {
    if (!app.mailbox.offerHome) return const SizedBox.shrink();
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
                TextButton(
                  onPressed: app.mailbox.notHome,
                  child: Text(tr.notNow),
                ),
                TextButton(
                  onPressed: app.links.connecting
                      ? null
                      : () async {
                          try {
                            final r = await app.mailbox.homeHere();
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
