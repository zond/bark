// The screens against the fake node: they build; a text goes to the fake
// friend and its echo comes back into the same thread, sealed both ways;
// the person reacts to the echo by a long press, from the first row, the
// full list or a search, the first row following their picks, and the
// friend's reaction shows on the sent text's corner;
// the card, and without a name a prompt in its place, the backup words,
// adding a contact from a pasted card or from a scanned one without a
// name, its thread opened at once, and the debug screen; the fetch button, on the first screen and
// in a thread, and why it sends nothing; the home
// buttons, the home known by its node ID wherever it is, and its card
// sent after a move only by "Send my card"; and a node that another
// phone has paired with since, and pairing with it again; and a long
// text, counted in parts as it is written, sent in one bubble and
// received as far as it has come; and a first message marked in a
// verified thread; and the owner's Public switch, and a guest's view;
// and the line for a node that refuses the phone's old bond, with the
// way to Bluetooth settings; and a guest offered its node as the home on
// the first screen, which pairs, and in Settings, beside pairing alone;
// Pair again on the row of a node no longer yours, with its help; a
// pairing that ends without one, told in a dialog; and the home dialog
// on a home that lost its key while the changed card waits.

import 'dart:async';

import 'package:bark_app/app.dart';
import 'package:bark_app/links.dart' show Linking;
import 'package:bark_app/card.dart';
import 'package:bark_app/contacts.dart';
import 'package:bark_app/conversations.dart' show thread;
import 'package:bark_app/emojis.dart';

import 'fake_ble.dart';
import 'fake_node.dart';
import 'fake_place.dart';

import 'package:bark_app/link.dart';
import 'package:bark_app/main.dart';
import 'package:bark_app/me.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/received.dart';
import 'package:bark_app/session.dart';
import 'package:bark_app/store.dart';
import 'package:bark_app/app_layer.dart';
import 'package:bark_app/ble_link.dart' show FoundNode, strongDbm, weakDbm;
import 'package:bark_app/node_link.dart' show AttException;
import 'package:universal_ble/universal_ble.dart' show UniversalBle;
import 'package:bark_app/ui/common.dart' show OneAtATime, Secret, askText;
import 'package:bark_app/ui/connection_line.dart' show lookingLine, signalWord;
import 'package:bark_app/ui/sent_marks.dart' show receivedMarks;
import 'package:bark_app/ui/card_screen.dart';
import 'package:bark_app/ui/contacts_screen.dart';
import 'package:bark_app/ui/debug_screen.dart';
import 'package:bark_app/ui/conversations_screen.dart';
import 'package:bark_app/ui/settings_parts.dart' show ConnectAsk;
import 'package:bark_app/ui/settings_screen.dart';
import 'package:bark_app/ui/thread_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:qr_flutter/qr_flutter.dart';
import 'package:sodium/sodium.dart';

import 'alerts_test.dart' show FakeNotifier;

/// The one check's words: no news from the network past it.
const sentTip = 'Sent into the network';

void main() {
  test('a found node\'s signal in a word, at the thresholds chosen', () {
    expect(signalWord(-50), 'strong signal');
    expect(signalWord(strongDbm), 'strong signal');
    expect(signalWord(strongDbm - 1), 'fair signal');
    expect(signalWord(weakDbm), 'fair signal');
    expect(signalWord(weakDbm - 1), 'weak signal');
    expect(signalWord(null), 'signal unknown');
  });

  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());

  Future<AppModel> model(WidgetTester t) async {
    final app = AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, DateTime.now),
      session: Session(store: MemoryStore(), now: DateTime.now),
      contacts: Contacts(MemoryStore()),
      now: DateTime.now,
    );
    await t.runAsync(app.load);
    return app;
  }

  testWidgets('a button\'s action runs once at a time: off until its work '
      'ends, a second tap meanwhile doing nothing', (t) async {
    var runs = 0;
    var work = Completer<void>();
    await t.pumpWidget(
      MaterialApp(
        home: OneAtATime(
          (context, once, _) => FilledButton(
            onPressed: once(() {
              runs++;
              return work.future;
            }),
            child: const Text('Go'),
          ),
        ),
      ),
    );
    final go = find.widgetWithText(FilledButton, 'Go');
    await t.tap(go);
    await t.tap(go);
    await t.pump();
    expect(runs, 1);
    expect(t.widget<FilledButton>(go).onPressed, isNull);
    work.complete();
    await t.pump();
    expect(t.widget<FilledButton>(go).onPressed, isNotNull);
    work = Completer<void>()..complete();
    await t.tap(go);
    await t.pump();
    expect(runs, 2);
  });

  testWidgets('a line asked for: its answer, trimmed', (t) async {
    String? got;
    await t.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => TextButton(
            onPressed: () async => got = await askText(context, 'Name', 'Ann'),
            child: const Text('Ask'),
          ),
        ),
      ),
    );
    await t.tap(find.text('Ask'));
    await t.pumpAndSettle();
    await t.enterText(find.byType(TextField), ' Bo ');
    await t.tap(find.text('Save'));
    await t.pumpAndSettle();
    expect(got, 'Bo');
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('a second connection asked for before the first ends is '
      'answered, not made', (t) async {
    final app = await model(t);
    await t.runAsync(app.me.setAskedToNotify);
    final ask = ConnectAsk(app);
    final first = Completer<void>();
    var runs = 0;
    await t.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Builder(
            builder: (context) => TextButton(
              onPressed: () => ask(context, () {
                runs++;
                return first.future;
              }),
              child: const Text('Connect'),
            ),
          ),
        ),
      ),
    );
    await t.tap(find.text('Connect'));
    await t.pump();
    await t.tap(find.text('Connect'));
    await t.pump();
    expect(runs, 1);
    expect(find.text('Still busy with the last tap. Wait a moment.'), findsOne);
    first.complete();
    await t.pumpAndSettle();
    await t.pumpWidget(const SizedBox());
    app.dispose();
  });

  testWidgets('conversations, a thread, settings, card and debug', (t) async {
    final app = await model(t);
    app.fakeNode = FakeNode(now: app.now, sodium: sodium, app: app.me.identity);
    await app.session.admin.setPaired(nodeName(FakeNode.id));
    await t.pumpWidget(BarkApp(app));
    expect(find.textContaining('No conversations yet'), findsOneWidget);
    // No contact yet, so nobody to lose: no backup banner.
    expect(find.textContaining('these words'), findsNothing);

    // Settings: a tap on the paired node connects to it, and the backup
    // words.
    await t.tap(find.textContaining('Not connected'));
    await t.pumpAndSettle();
    await t.tap(find.text('ID FA4E00000001'));
    await t.pumpAndSettle();
    expect(find.text('Connected to ID FA4E00000001, paired'), findsOneWidget);
    await t.scrollUntilVisible(
      find.text('Show my words'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.ensureVisible(find.text('Show my words'));
    await t.pumpAndSettle();
    await t.tap(find.text('Show my words'));
    await t.pumpAndSettle();
    expect(find.text('My 12 words'), findsOneWidget);
    expect(find.text(app.me.phrase.join(' ')), findsOneWidget);
    // Dismissed, they are not counted as written down.
    await t.tapAt(const Offset(5, 5));
    await t.pumpAndSettle();
    expect(find.text('My 12 words'), findsNothing);
    expect(app.me.backedUp, isFalse);
    await t.tap(find.text('Show my words'));
    await t.pumpAndSettle();
    await t.tap(find.text('I wrote them down'));
    await t.pumpAndSettle();
    expect(app.me.backedUp, isTrue);
    // The sections in the order a person looks for things.
    final ys = [
      for (final h in [
        'Node',
        'Home node',
        'This node',
        'Updates',
        'My name',
        'Backup',
        'My identity',
        'Debug',
      ])
        t.getTopLeft(find.text(h, skipOffstage: false)).dy,
    ];
    expect(ys, [...ys]..sort());
    await t.pageBack();
    await t.pumpAndSettle();

    // The fake friend's two first messages, in one conversation.
    expect(find.text('Fake friend'), findsOneWidget);
    expect(find.textContaining('A second message'), findsOneWidget);
    expect(find.textContaining('12 backup words'), findsNothing);

    // A text to the fake friend, and its echo in the same thread.
    await t.tap(find.text('Fake friend'));
    await t.pumpAndSettle();
    expect(find.textContaining('Not verified yet'), findsOneWidget);
    await t.enterText(find.byType(TextField), 'hello');
    await t.pump();
    await t.tap(find.byTooltip('Send'));
    await t.pump();
    await t.pump();
    expect(find.text('hello'), findsOneWidget);
    expect(find.byTooltip(sentTip), findsOneWidget);
    await t.pump(FakeNode.echoAfter + const Duration(seconds: 1));
    expect(find.text('Echo: hello'), findsOneWidget);
    expect(find.textContaining('Not verified yet'), findsNothing);

    // React to the echo: a long press opens the reactions, with a line on
    // what one does; the heart goes, and shows on the echo's corner. The
    // friend's heart for "hello" shows on its corner when it comes.
    // Nothing is pressed for the person, and no mark waits for one.
    Finder inBubble(String text, Finder f) => find.descendant(
      of: find.ancestor(of: find.text(text), matching: find.byType(Card)),
      matching: f,
    );
    List<String> firstRow() => [
      for (final b in t.widgetList<IconButton>(
        find.descendant(
          of: find.byKey(const ValueKey('frequent')),
          matching: find.byType(IconButton),
        ),
      ))
        (b.icon as Text).data!,
    ];
    Future<void> hold() async {
      await t.longPress(find.text('Echo: hello'));
      await t.pumpAndSettle();
    }

    final taken = find.byTooltip(sentTip);
    expect(inBubble('hello', taken), findsOneWidget);
    expect(find.textContaining('Got it'), findsNothing);
    expect(find.byType(ActionChip), findsNothing);
    await hold();
    expect(
      find.textContaining('sees your reaction on their text once it arrives'),
      findsOneWidget,
    );
    expect(find.text('Copy text'), findsOneWidget);
    expect(firstRow(), quickReactions);
    expect(
      t.getSize(find.widgetWithText(IconButton, '❤️').first).height,
      greaterThanOrEqualTo(48),
    );
    await t.tap(find.byTooltip('red heart').first);
    await t.pumpAndSettle();
    expect(find.byTooltip('You reacted: red heart'), findsOneWidget);
    final reacted = app.session.file.outbox.last;
    expect(reacted, isA<OutReaction>());
    expect((reacted as OutReaction).emoji, '❤️');
    // The chip sits half over the bubble's lower edge, on the corner
    // toward the middle: the right of a received text, with room below.
    Rect chipOf(String text) => t.getRect(
      find.descendant(
        of: find.ancestor(of: find.text(text), matching: find.byType(Stack)),
        matching: find.byKey(const ValueKey('reaction')),
      ),
    );
    Rect cardOf(String text) => t.getRect(
      find.ancestor(of: find.text(text), matching: find.byType(Card)),
    );
    Rect stackOf(String text) => t.getRect(
      find.ancestor(of: find.text(text), matching: find.byType(Stack)).first,
    );
    void onEdge(String text, {required bool right}) {
      final chip = chipOf(text);
      // Material's card margin: the visible edge is 4 inside the box.
      final edge = cardOf(text).deflate(4);
      expect(chip.top, lessThan(edge.bottom));
      expect(chip.bottom, greaterThan(edge.bottom));
      expect((chip.center.dy - edge.bottom).abs(), lessThan(1));
      expect(chip.center.dx > edge.center.dx, right);
      expect(chip.left, greaterThanOrEqualTo(edge.left));
      expect(chip.right, lessThanOrEqualTo(edge.right));
      // The bubble's box holds the chip, so the next bubble starts below.
      expect(chip.bottom, lessThanOrEqualTo(stackOf(text).bottom));
    }

    onEdge('Echo: hello', right: true);

    // A second press replaces it, and goes again; the heart now leads the
    // first row. A pick from the full list, and one found by its name.
    await hold();
    expect(firstRow().first, '❤️');
    expect(find.text('Smileys & emotion'), findsOneWidget);
    await t.tap(find.byTooltip('grinning face').last);
    await t.pumpAndSettle();
    expect(find.byTooltip('You reacted: red heart'), findsNothing);
    expect(find.byTooltip('You reacted: grinning face'), findsOneWidget);
    expect((app.session.file.outbox.last as OutReaction).emoji, '😀');
    await hold();
    final search = find.byKey(const ValueKey('emoji search'));
    await t.enterText(search, 'hedge');
    await t.pumpAndSettle();
    expect(find.byTooltip('hedgehog'), findsOneWidget);
    // Found, not in the groups.
    expect(find.text('Smileys & emotion'), findsNothing);
    await t.enterText(search, 'zzzq');
    await t.pumpAndSettle();
    expect(find.text('No emoji by that name.'), findsOneWidget);
    await t.enterText(search, 'hedgehog');
    await t.pumpAndSettle();
    await t.tap(find.byTooltip('hedgehog'));
    await t.pumpAndSettle();
    expect(find.byTooltip('You reacted: hedgehog'), findsOneWidget);
    expect((app.session.file.outbox.last as OutReaction).emoji, '🦔');
    expect(app.session.file.outbox.whereType<OutReaction>().length, 3);
    await hold();
    expect(firstRow().take(3), ['🦔', '😀', '❤️']);
    Navigator.pop(t.element(find.byType(BottomSheet)));
    await t.pumpAndSettle();

    final hello = app.session.file.outbox.whereType<OutText>().firstWhere(
      (o) => o.body == 'hello',
    );
    final f = app.fakeNode!.friend;
    final heart = writePlain(
      Header(greater(f.identity, app.me.identity), hello.sent + 60),
      [ReactionRecord(hello.sent, '❤️')],
    );
    final pair = SivKeys.pair(sodium, app.me.identity, f.pair.secretKey);
    await t.runAsync(
      () => app.messenger.receive(InboxMessage(4242, sealBox(pair, 0, heart))),
    );
    await t.pump();
    expect(find.byTooltip('They reacted: red heart'), findsOneWidget);
    // On a sent text, the left corner.
    onEdge('hello', right: false);
    expect(inBubble('hello', taken), findsOneWidget);
    // A tap on a state explains it and the reaction, the marks it bears;
    // the others' meanings wait behind a line.
    await t.tap(inBubble('hello', taken));
    await t.pumpAndSettle();
    expect(find.text('Their reaction'), findsOneWidget);
    expect(find.text('Confirmed by the recipient'), findsNothing);
    expect(
      find.textContaining('It comes back if no path is found.'),
      findsOneWidget,
    );
    expect(find.text('What the marks mean'), findsOneWidget);
    expect(find.text('Waiting for a node'), findsNothing);
    // Under them, what the bubble does not say: the node it went to;
    // its position and message ID are on the Debug screen.
    expect(find.text('This message'), findsOneWidget);
    expect(find.text('To node'), findsOneWidget);
    expect(find.textContaining('Message ID'), findsNothing);
    expect(find.text('Sealed'), findsOneWidget);
    Navigator.pop(t.element(find.byType(BottomSheet)));
    await t.pumpAndSettle();
    // A tap anywhere on a bubble, its text too, opens the same help:
    // a sent one's, then a received one's.
    await t.tap(find.text('hello').first);
    await t.pumpAndSettle();
    expect(find.text('To node'), findsOneWidget);
    Navigator.pop(t.element(find.byType(BottomSheet)));
    await t.pumpAndSettle();
    await t.tap(find.text('Echo: hello').first);
    await t.pumpAndSettle();
    expect(find.text('This message'), findsOneWidget);
    expect(find.text('Written'), findsOneWidget);
    expect(find.text('Sealed'), findsOneWidget);
    for (final (_, title, words) in receivedMarks) {
      expect(
        find.descendant(
          of: find.byType(BottomSheet),
          matching: find.text(title, skipOffstage: false),
        ),
        findsOneWidget,
      );
      expect(words, isNotEmpty);
    }
    // The sheet's React opens what a long press does.
    await t.tap(find.widgetWithText(ListTile, 'React'));
    await t.pumpAndSettle();
    expect(find.byKey(const ValueKey('frequent')), findsOneWidget);
    expect(find.text('Copy text'), findsOneWidget);
    Navigator.pop(t.element(find.byType(BottomSheet)));
    await t.pumpAndSettle();
    await t.pageBack();
    await t.pumpAndSettle();

    await t.runAsync(() => app.me.setName('Ana'));
    await t.tap(find.byTooltip('My card'));
    await t.pumpAndSettle();
    expect(find.byType(QrImageView), findsOneWidget);
    // No home: a temporary card, marked so on the code.
    expect(find.byType(TemporaryFrame), findsOneWidget);
    expect(find.text('TEMPORARY'), findsOneWidget);
    // The code first, then Share and the rest; the hex in Details.
    expect(t.getTopLeft(find.byType(QrImageView)).dy, lessThan(120));
    await t.scrollUntilVisible(
      find.text('Share'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.textContaining('Temporary card:'), findsOneWidget);
    expect(find.textContaining(PersonCard.prefix), findsNothing);
    await t.scrollUntilVisible(
      find.text('Details'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.tap(find.text('Details'));
    await t.pumpAndSettle();
    // The card's text as the screen shows it: while linked the card
    // carries the minute by the wall clock, so it is read, not remade.
    final shown = find.descendant(
      of: find.widgetWithText(ListTile, 'Card'),
      matching: find.byType(SelectableText),
    );
    await t.scrollUntilVisible(
      shown,
      100,
      scrollable: find.byType(Scrollable).first,
    );
    final text = t.widget<SelectableText>(shown).data!;
    final mine = PersonCard.parse(text);
    expect(mine.key, app.me.key);
    expect(mine.home, isNull);
    expect(find.text(app.me.key), findsOneWidget);
    // What Share hands the share sheet: a PNG of the code.
    final png = (await t.runAsync(() => qrPng(text)))!;
    expect(png.sublist(0, 4), [0x89, 0x50, 0x4e, 0x47]);
    await t.pageBack();
    await t.pumpAndSettle();

    // Debug is at the bottom of Settings.
    await t.tap(find.byType(PopupMenuButton<Widget Function()>));
    await t.pumpAndSettle();
    await t.tap(find.text('Settings'));
    await t.pumpAndSettle();
    await t.scrollUntilVisible(
      find.text('Debug'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.ensureVisible(find.text('Debug'));
    await t.pumpAndSettle();
    await t.tap(find.text('Debug'));
    await t.pumpAndSettle();
    expect(find.byType(DebugScreen), findsOneWidget);
    expect(find.text('fa4e00000001'), findsOneWidget);
    expect(find.text('Identity'), findsOneWidget);
    // The home once: what the card carries is the home.
    Finder inDebug(String s) => find.descendant(
      of: find.byType(DebugScreen),
      matching: find.text(s, skipOffstage: false),
    );
    expect(inDebug('Home node'), findsOneWidget);
    expect(inDebug('Card address'), findsNothing);
    await t.scrollUntilVisible(
      find.text('Clock'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.scrollUntilVisible(
      find.text('Relays known'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('Relays known'), findsOneWidget);
    // The bench's firmware file is picked here, not in Settings.
    await t.scrollUntilVisible(
      find.text('Pick a firmware file'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('Bench'), findsOneWidget);
    // A sent text's message ID, with the node and position it went to,
    // which its sheet leaves out.
    final sent = app.session.file.outbox.whereType<OutText>().first;
    final record = find.text(
      '${msgIdHex(sent.id)} to ${nodeName(sent.dst.id)} at ${sent.dst.pos}',
    );
    await t.scrollUntilVisible(
      record,
      100,
      scrollable: find.byType(Scrollable).first,
    );
    expect(record, findsOneWidget);

    // The log, copied oldest line first.
    String? copied;
    t.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied = (call.arguments as Map)['text'] as String;
        }
        return null;
      },
    );
    await t.scrollUntilVisible(
      find.text('Copy the log'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.tap(find.text('Copy the log'));
    await t.pump();
    expect(find.text('Log copied'), findsOneWidget);
    final log = app.session.log.toList();
    expect(copied!.split('\n'), hasLength(log.length));
    expect(copied!.split('\n').first, endsWith(log.first.text));
    t.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      null,
    );

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('a contact from a pasted card', (t) async {
    final app = await model(t);
    final where = Address(Position.fromDegrees(50, 30), [1, 2, 3, 4, 5, 6]);
    final card = PersonCard(List.filled(32, 5), where, 1, 'Olena');
    await t.pumpWidget(BarkApp(app));
    await t.tap(find.byTooltip('New conversation'));
    await t.pumpAndSettle();
    await t.tap(find.text('Add contact'));
    await t.pumpAndSettle();
    await t.enterText(find.byType(TextField).first, 'not a card');
    await t.pump();
    expect(find.textContaining('Not a card'), findsOneWidget);
    await t.enterText(find.byType(TextField).first, where.toString());
    await t.pump();
    expect(find.textContaining('Not a card'), findsOneWidget);
    await t.enterText(find.byType(TextField).first, card.toText());
    await t.pump();
    // The home by the name its node shows, not its address's digits.
    expect(find.text('ID 010203040506'), findsOneWidget);
    expect(find.text(where.toString()), findsNothing);
    await t.tap(find.text('Save'));
    await t.pumpAndSettle();
    // The new contact's thread, empty, ready to write in.
    expect(find.text('Olena'), findsOneWidget);
    expect(find.byIcon(Icons.send), findsOneWidget);
    expect(app.contacts.list.single.key, card.key);
    expect(app.contacts.list.single.verified, isFalse);

    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('without a name, My card asks for one in place of the card', (
    t,
  ) async {
    final app = await model(t);
    await t.pumpWidget(BarkApp(app));
    await t.tap(find.byTooltip('My card'));
    await t.pumpAndSettle();
    expect(find.textContaining('Set your name first'), findsOneWidget);
    expect(find.byType(QrImageView), findsNothing);
    expect(find.text('Card'), findsNothing);
    expect(find.text('Scan their card'), findsOneWidget);
    await t.tap(find.text('Set my name'));
    await t.pumpAndSettle();
    await t.enterText(find.byType(TextField), 'Ana');
    await t.tap(find.text('Save'));
    await t.pumpAndSettle();
    expect(app.me.name, 'Ana');
    expect(find.textContaining('Set your name first'), findsNothing);
    expect(find.byType(QrImageView), findsOneWidget);

    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a temporary card says which node it names: none yet, the one '
      'used now, or the one used last', (t) async {
    // Tall enough for the whole card screen.
    t.view.physicalSize = const Size(800, 2400);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    final app = await model(t);
    await t.runAsync(() => app.me.setName('Ana'));
    await t.pumpWidget(BarkApp(app));
    await t.tap(find.byTooltip('My card'));
    await t.pumpAndSettle();
    expect(find.textContaining('no node used yet, it names none'), findsOne);
    await app.connectFake();
    await t.pump();
    await t.pump();
    expect(app.me.linked, isTrue);
    expect(find.textContaining('it names the node you use now'), findsOne);
    await app.session.disconnect();
    await t.pump();
    await t.pump();
    expect(app.me.linked, isFalse);
    expect(find.textContaining('it names the node you used last'), findsOne);
    await t.tap(find.text('Details'));
    await t.pumpAndSettle();
    expect(find.text('The node I used last'), findsOneWidget);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('the card names the node only while its Status says it has '
      'an address', (t) async {
    final app = await model(t);
    await app.connectFake();
    await t.pump();
    await t.pump();
    final at = app.session.address!;
    expect(app.me.card.now.toString(), at.toString());
    final fake = app.fakeNode!
      ..fixed = false
      ..changed();
    await t.pump();
    await t.pump();
    expect(app.session.status!.address, isNull);
    expect(app.me.card.now, isNull);
    fake
      ..fixed = true
      ..changed();
    await t.pump();
    await t.pump();
    expect(app.me.card.now.toString(), at.toString());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('where a text is written, a node with no place and no anchor '
      'says why it takes none, and no other node does', (t) async {
    final app = await model(t);
    final olena = Contact(
      PersonCard(
        List.filled(32, 5),
        Address(Position.fromDegrees(50, 30), [1, 2, 3, 4, 5, 6]),
        1,
        'Olena',
      ),
      'Olena',
    );
    await t.runAsync(() => app.contacts.put(olena));
    await app.connectFake();
    await t.pump();
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));
    await t.pump();
    final line = find.text(
      'No place yet: this node needs a GPS fix or a map point before it '
      'can send.',
    );
    expect(line, findsNothing);
    final fake = app.fakeNode!;
    Future<void> say() async {
      fake.changed();
      await t.pump();
      await t.pump();
    }

    // A relay with no place.
    fake.fixed = false;
    await say();
    expect(line, findsOneWidget);
    // A sleepy node in anchorless mode with no place.
    fake
      ..sleepy = true
      ..anchorless = true;
    await say();
    expect(line, findsOneWidget);
    // A sleepy node with an anchor and no place yet takes messages.
    fake.anchorless = false;
    await say();
    expect(line, findsNothing);
    // A relay with a place.
    fake
      ..sleepy = false
      ..fixed = true;
    await say();
    expect(line, findsNothing);
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('a scanned card without a name opens its thread, Unnamed', (
    t,
  ) async {
    final app = await model(t);
    final where = Address(Position.fromDegrees(50, 30), [1, 2, 3, 4, 5, 6]);
    final card = PersonCard(List.filled(32, 5), where, 1, '');
    await t.runAsync(() => app.me.setName('Ana'));
    await t.pumpWidget(BarkApp(app));
    await t.tap(find.byTooltip('My card'));
    await t.pumpAndSettle();
    // What My card and Add contact do once the camera has read a card.
    await openScanned(t.element(find.byType(CardScreen)), app, card);
    await t.pumpAndSettle();
    const unnamed = 'Unnamed (05050505…)';
    expect(find.byType(ThreadScreen), findsOneWidget);
    expect(find.text(unnamed), findsOneWidget);
    expect(find.byIcon(Icons.send), findsOneWidget);
    expect(app.contacts.list.single.key, card.key);

    // Back leads to the conversations; the contact is in Contacts, a
    // button of its own and no longer in the menu.
    await t.pageBack();
    await t.pumpAndSettle();
    expect(find.byType(ConversationsScreen), findsOneWidget);
    await t.tap(find.byType(PopupMenuButton<Widget Function()>));
    await t.pumpAndSettle();
    expect(find.text('Contacts'), findsNothing);
    expect(find.text('Nearby nodes'), findsOneWidget);
    await t.tapAt(Offset.zero);
    await t.pumpAndSettle();
    await t.tap(find.byTooltip('Contacts'));
    await t.pumpAndSettle();
    expect(find.byType(ContactsScreen), findsOneWidget);
    expect(find.text(unnamed), findsOneWidget);

    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('Get started: three steps ticked as they are done, then gone', (
    t,
  ) async {
    final app = await model(t);
    await t.pumpWidget(BarkApp(app));
    await t.pump();
    expect(find.text('Get started'), findsOneWidget);
    expect(find.byIcon(Icons.check_circle), findsNothing);
    // Help for the card and for each step still to do, on a tap.
    await t.tap(find.byTooltip('About A node'));
    await t.pumpAndSettle();
    expect(find.textContaining('uses a public node nearby'), findsOneWidget);
    await t.tapAt(const Offset(10, 10));
    await t.pumpAndSettle();
    await t.tap(find.byTooltip('About Get started'));
    await t.pumpAndSettle();
    expect(find.textContaining('The manual, in the menu'), findsOneWidget);
    await t.tapAt(const Offset(10, 10));
    await t.pumpAndSettle();
    expect(find.byTooltip('About Your name'), findsOneWidget);
    await t.runAsync(() => app.me.setName('Ana'));
    await t.pump();
    expect(find.byIcon(Icons.check_circle), findsOneWidget);
    expect(find.byTooltip('About Your name'), findsNothing);
    await t.runAsync(
      () => app.contacts.add(
        PersonCard(List.filled(32, 5), null, 1, 'Olena'),
        arrived: app.now(),
      ),
    );
    await t.pump();
    expect(find.byIcon(Icons.check_circle), findsNWidgets(2));
    expect(find.text('Get started'), findsOneWidget);
    await app.connectFake();
    await t.pump();
    expect(find.text('Get started'), findsNothing);
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('the home: a node without a place offers the phone\'s '
      'location; a sleepy one cannot be made home', (t) async {
    final app = await model(t);
    await app.connectFake();
    final fake = app.fakeNode!
      ..fixed = false
      ..changed();
    await t.pump();
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    const noPlace = 'This node has no place yet, so it cannot be a home.';
    await t.scrollUntilVisible(
      find.textContaining(noPlace),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    // The home points to the one place to set it, under This node.
    expect(find.textContaining('Set it under This node'), findsOne);
    expect(find.text('Use this phone\'s location'), findsOneWidget);
    expect(find.text('Phone location'), findsNothing);
    expect(find.text('Set home'), findsNothing);

    fake
      ..fixed = true
      ..sleepy = true
      ..changed();
    await t.pump();
    expect(find.textContaining(noPlace), findsNothing);
    final make = find.widgetWithText(FilledButton, 'Set home');
    expect(t.widget<FilledButton>(make).enabled, isFalse);
    expect(
      find.text('A home must stay on power in one place.'),
      findsOneWidget,
    );
    fake
      ..sleepy = false
      ..changed();
    await t.pump();
    expect(t.widget<FilledButton>(make).enabled, isTrue);
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('a node whose memory chip did not answer says so, and '
      'cannot be made home', (t) async {
    const line = 'Memory chip not working. No mailbox or updates on this node.';
    const home = 'A home needs a working memory chip.';
    final make = find.widgetWithText(FilledButton, 'Set home');
    for (final flashFails in [true, false]) {
      final app = await model(t);
      app.fakeNode = FakeNode(
        now: app.now,
        sodium: sodium,
        app: app.me.identity,
        mailbox: app.me.keys.mailbox,
      )..flashFails = flashFails;
      await app.connectFake();
      app.fakeNode!.changed();
      await t.pump();
      await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
      await t.scrollUntilVisible(
        make,
        100,
        scrollable: find.byType(Scrollable).first,
      );
      await t.pump();
      expect(find.text(line), flashFails ? findsOneWidget : findsNothing);
      expect(find.text(home), flashFails ? findsOneWidget : findsNothing);
      expect(
        find.text('A home must stay on power in one place.'),
        findsNothing,
      );
      expect(t.widget<FilledButton>(make).enabled, !flashFails);
      await t.pumpWidget(const SizedBox());
      await app.session.disconnect();
      await t.pump();
      app.disposeWithNode();
    }
  });

  testWidgets('the person\'s home whose memory chip fails says so, and is '
      'not called removed', (t) async {
    const line = 'Memory chip not working. No mailbox or updates on this node.';
    const home = 'A home needs a working memory chip.';
    final app = await model(t);
    await app.connectFake();
    final f = app.fakeNode!;
    await t.runAsync(() => app.home.makeHome(app.session.address!));
    await app.session.disconnect();
    f.flashFails = true;
    await app.connectFake();
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    await t.scrollUntilVisible(
      find.text(home),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.pump();
    expect(find.text(line), findsOneWidget);
    expect(find.text(home), findsOneWidget);
    expect(find.widgetWithText(FilledButton, 'Set home'), findsNothing);
    expect(find.textContaining('no longer keeps your mail'), findsNothing);
    expect(app.session.notice, isNull);
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('this node\'s place says where it comes from, a sleepy '
      'node\'s its anchor\'s; Clear only with a place set by hand', (t) async {
    var clock = DateTime.utc(2026, 12, 12);
    final app = AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, () => clock),
      session: Session(store: MemoryStore(), now: () => clock),
      contacts: Contacts(MemoryStore()),
      now: () => clock,
    );
    await t.runAsync(app.load);
    await app.connectFake();
    // Past its first rotation.
    clock = clock.add(FakeNode.firstRotation);
    final fake = app.fakeNode!..changed();
    await t.pump();
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    final gps = find.textContaining('From its GPS: ');
    await t.scrollUntilVisible(
      gps,
      100,
      scrollable: find.byType(Scrollable).first,
    );
    final clear = find.widgetWithText(OutlinedButton, 'Clear');
    expect(clear, findsNothing);

    fake
      ..sleepy = true
      ..changed();
    await t.pump();
    expect(gps, findsNothing);
    expect(find.textContaining('Its anchor\'s place: '), findsOneWidget);
    fake
      ..anchorless = true
      ..changed();
    await t.pump();
    expect(gps, findsOneWidget);

    fake
      ..sleepy = false
      ..anchorless = false;
    await app.session.admin.setMapPoint(Position.fromDegrees(50, 30));
    await t.pump();
    expect(find.textContaining('Set by a person: '), findsOneWidget);
    expect(clear, findsOneWidget);
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('the phone\'s location for the node\'s place: a progress mark '
      'and the button off while it is found', (t) async {
    final gate = Completer<void>();
    final place = FakePlace(Position.fromDegrees(50.45, 30.52))
      ..gate = gate.future;
    final app = AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, DateTime.now),
      session: Session(store: MemoryStore(), now: DateTime.now),
      contacts: Contacts(MemoryStore()),
      now: DateTime.now,
      place: place,
    );
    await t.runAsync(app.load);
    await app.connectFake();
    await t.pump();
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    final here = find.text("Use this phone's location");
    await t.scrollUntilVisible(
      here,
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.tap(here);
    await t.pump();
    final button = find.ancestor(
      of: here,
      matching: find.byWidgetPredicate((w) => w is ButtonStyleButton),
    );
    expect(t.widget<ButtonStyleButton>(button).enabled, isFalse);
    expect(
      find.descendant(
        of: button,
        matching: find.byType(CircularProgressIndicator),
      ),
      findsOneWidget,
    );
    await t.tap(here);
    expect(place.asked, 1);
    gate.complete();
    await t.pump();
    await t.pump();
    expect(t.widget<ButtonStyleButton>(button).enabled, isTrue);
    expect(app.session.status?.mapPoint, isTrue);
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('the backup banner shows once there is a contact, and lands '
      'on the backup, tinted for a moment', (t) async {
    final app = await model(t);
    await t.pumpWidget(BarkApp(app));
    const banner = 'Write down your 12 backup words';
    expect(find.text(banner), findsNothing);
    await t.runAsync(
      () => app.contacts.add(
        PersonCard(List.filled(32, 5), null, 1, 'Olena'),
        arrived: app.now(),
      ),
    );
    await t.pump();
    expect(find.text(banner), findsOneWidget);
    expect(find.textContaining('bring your identity back'), findsOneWidget);
    await t.tap(find.text(banner));
    await t.pump();
    await t.pump(const Duration(milliseconds: 100));
    expect(find.byType(SettingsScreen), findsOneWidget);
    final words = find.text('Show my words');
    Color? tint() {
      final c = find.ancestor(
        of: words,
        matching: find.byType(AnimatedContainer),
      );
      final box = t.renderObject<RenderDecoratedBox>(
        find.descendant(of: c.first, matching: find.byType(DecoratedBox)).first,
      );
      return (box.decoration as BoxDecoration).color;
    }

    // Tinted at first, the tint gone after the fade, and in view.
    expect(tint()!.a, greaterThan(0));
    await t.pumpAndSettle();
    expect(tint()!.a, 0);
    final view = t.view.physicalSize / t.view.devicePixelRatio;
    final at = t.getRect(words);
    expect(at.top, greaterThanOrEqualTo(0));
    expect(at.bottom, lessThanOrEqualTo(view.height));
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a chat\'s Send is off while the field is empty, and Send my '
      'card shows only with an address, and says it is queued', (t) async {
    final app = await model(t);
    final where = Address(Position.fromDegrees(50, 30), [1, 2, 3, 4, 5, 6]);
    final olena = Contact(
      PersonCard(List.filled(32, 5), where, 1, 'Olena'),
      'Olena',
    );
    final nowhere = Contact(
      PersonCard(List.filled(32, 6), null, 1, 'Ivan'),
      'Ivan',
    );
    await t.runAsync(() async {
      await app.contacts.put(olena);
      await app.contacts.put(nowhere);
    });
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));
    IconButton send() =>
        t.widget<IconButton>(find.widgetWithIcon(IconButton, Icons.send));
    expect(send().onPressed, isNull);
    await t.enterText(find.byType(TextField), 'Hi');
    await t.pump();
    expect(send().onPressed, isNotNull);

    // No node used yet and no home: no address of the person's to answer
    // to, so the card cannot go.
    final menu = find.byType(PopupMenuButton<void Function()>);
    Future<void> openMenu() async {
      await t.tap(menu);
      await t.pumpAndSettle();
      expect(find.text('Rename'), findsOneWidget);
    }

    await openMenu();
    expect(find.text('Send my card'), findsNothing);
    await t.tapAt(const Offset(5, 5));
    await t.pumpAndSettle();

    await app.connectFake();
    await t.pump();
    await openMenu();
    await t.tap(find.text('Send my card'));
    await t.runAsync(() => Future<void>.delayed(Duration.zero));
    await t.pumpAndSettle();
    expect(find.text('Your card is queued'), findsOneWidget);
    expect(app.session.file.outbox.whereType<OutCard>(), isNotEmpty);

    // A contact with no address cannot be sent it.
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, nowhere.key)));
    await openMenu();
    expect(find.text('Send my card'), findsNothing);
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('Remove contact and Restore from words ask first', (t) async {
    final app = await model(t);
    final olena = Contact(
      PersonCard(List.filled(32, 5), null, 1, 'Olena'),
      'Olena',
    );
    await t.runAsync(() => app.contacts.put(olena));
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));
    Future<void> remove(String choice) async {
      await t.tap(find.byType(PopupMenuButton<void Function()>));
      await t.pumpAndSettle();
      await t.tap(find.text('Remove contact'));
      await t.pumpAndSettle();
      expect(find.text('Remove Olena?'), findsOneWidget);
      await t.tap(find.text(choice));
      await t.runAsync(() => Future<void>.delayed(Duration.zero));
      await t.pumpAndSettle();
    }

    await remove('Cancel');
    expect(app.contacts.byKey(olena.key), isNotNull);
    await remove('Remove');
    expect(app.contacts.byKey(olena.key), isNull);

    final key = app.me.key;
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.scrollUntilVisible(
      find.text('Restore from words'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.ensureVisible(find.text('Restore from words'));
    await t.pumpAndSettle();
    await t.tap(find.text('Restore from words'));
    await t.pumpAndSettle();
    expect(
      find.textContaining('Contacts reach it only once they have its card'),
      findsOneWidget,
    );
    await t.tap(find.text('Cancel'));
    await t.pumpAndSettle();
    expect(find.text('Your 12 words'), findsNothing);
    expect(app.me.key, key);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('the words and the identity file\'s password are kept out of '
      'screenshots and the keyboard\'s memory while shown', (t) async {
    final secure = <bool>[];
    final m = t.binding.defaultBinaryMessenger;
    m.setMockMethodCallHandler(Secret.channel, (c) async {
      if (c.method == 'secure') secure.add(c.arguments as bool);
      return null;
    });
    addTearDown(() => m.setMockMethodCallHandler(Secret.channel, null));
    final app = await model(t);
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    Future<void> tap(String text) async {
      await t.scrollUntilVisible(
        find.text(text),
        100,
        scrollable: find.byType(Scrollable).first,
      );
      await t.ensureVisible(find.text(text));
      await t.pumpAndSettle();
      await t.tap(find.text(text));
      await t.pumpAndSettle();
    }

    // Each field shown takes a secret, and the keyboard keeps none of it.
    void keepsNoWords(int fields) {
      final fs = t.widgetList<TextField>(find.byType(TextField));
      expect(fs, hasLength(fields));
      for (final f in fs) {
        expect(f.enableSuggestions, isFalse);
        expect(f.autocorrect, isFalse);
        expect(f.enableIMEPersonalizedLearning, isFalse);
      }
    }

    await tap('Show my words');
    expect(secure, [true]);
    await t.tap(find.text('I wrote them down'));
    await t.pumpAndSettle();
    expect(secure, [true, false]);

    await tap('Restore from words');
    expect(secure, [true, false]);
    await t.tap(find.text('Restore'));
    await t.pumpAndSettle();
    expect(find.text('Your 12 words'), findsOneWidget);
    expect(secure, [true, false, true]);
    keepsNoWords(1);
    await t.tap(find.text('Cancel'));
    await t.pumpAndSettle();
    expect(secure, [true, false, true, false]);

    await tap('Save to a file');
    expect(secure, [true, false, true, false, true]);
    keepsNoWords(2);
    await t.tap(find.text('Cancel'));
    await t.pumpAndSettle();
    expect(secure, [true, false, true, false, true, false]);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a temporary contact: marked with its age until a card with a '
      'home; written to at its node, fresh or old, without asking', (t) async {
    final app = await model(t);
    final home = Address(Position.fromDegrees(50, 30), [1, 2, 3, 4, 5, 6]);
    final node = Address(Position.fromDegrees(50.1, 30.1), [6, 5, 4, 3, 2, 1]);
    final id = List.filled(32, 5);
    PersonCard card(Address? h, int time, Duration linked) => PersonCard(
      id,
      h,
      time,
      'Olena',
      now: node,
      nowAt: sentOf(DateTime.now().subtract(linked)),
    );
    await t.runAsync(
      () => app.contacts.add(
        card(null, 1, const Duration(minutes: 20)),
        arrived: app.now(),
      ),
    );
    await t.pumpWidget(MaterialApp(home: ContactsScreen(app)));
    expect(
      find.text('temporary: at the node they used 20 min ago'),
      findsOneWidget,
    );
    expect(find.byIcon(Icons.hourglass_empty), findsOneWidget);

    // Old: there, as nothing else is, without asking.
    await t.runAsync(() => app.me.setNodeAddress(home));
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, hex(id))));
    await t.enterText(find.byType(TextField), 'hi');
    await t.pump();
    await t.tap(find.byTooltip('Send'));
    await t.pumpAndSettle();
    expect(find.byType(Dialog), findsNothing);
    final out = app.session.file.outbox.single as OutText;
    expect(out.dst.toString(), node.toString());
    expect(out.toward, Toward.there);

    // Fresh: there without asking.
    await t.runAsync(
      () => app.contacts.add(
        card(null, 1, const Duration(seconds: 10)),
        arrived: app.now(),
      ),
    );
    await t.pump();
    await t.enterText(find.byType(TextField), 'again');
    await t.pump();
    await t.tap(find.byTooltip('Send'));
    await t.pumpAndSettle();
    expect(find.text('Send to'), findsNothing);
    expect(app.session.file.outbox.last.text, 'again');
    expect(app.session.file.outbox.last.dst.toString(), node.toString());

    await t.runAsync(
      () => app.contacts.add(
        card(home, 2, const Duration(seconds: 10)),
        arrived: app.now(),
      ),
    );
    await t.pumpWidget(MaterialApp(home: ContactsScreen(app)));
    expect(find.text('Has a home node'), findsOneWidget);
    expect(find.byIcon(Icons.hourglass_empty), findsNothing);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a stale address and a home: a text goes to the home, '
      'without asking', (t) async {
    final app = await model(t);
    final home = Address(Position.fromDegrees(50, 30), [1, 2, 3, 4, 5, 6]);
    final there = Address(Position.fromDegrees(50.1, 30.1), [6, 5, 4, 3, 2, 1]);
    final an = DateTime.now().subtract(const Duration(hours: 1));
    final olena = Contact(
      PersonCard(List.filled(32, 5), home, 1, 'Olena'),
      'Olena',
      verified: true,
    ).heard(sentOf(an), there, an);
    await t.runAsync(() => app.contacts.put(olena));
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));
    expect(find.text('Last wrote 1 h ago, away from home'), findsOneWidget);
    await t.enterText(find.byType(TextField), 'to the mailbox');
    await t.pump();
    await t.tap(find.byTooltip('Send'));
    await t.pumpAndSettle();
    expect(find.byType(Dialog), findsNothing);
    final o = app.session.file.outbox.last as OutText;
    expect(o.body, 'to the mailbox');
    expect(o.dst.toString(), home.toString());
    expect(o.toward, Toward.home);
    expect(find.byTooltip('To their home'), findsOneWidget);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a first message in a verified thread is marked', (t) async {
    final app = await model(t);
    final olena = Contact(
      PersonCard(List.filled(32, 5), null, 1, 'Olena'),
      'Olena',
      verified: true,
    );
    await t.runAsync(() async {
      await app.contacts.put(olena);
      for (final (sent, intro) in [(1, true), (2, false)]) {
        await app.session.receiving.addReceived(
          Received(
            sent,
            [sent],
            DateTime.now(),
            from: olena.key,
            sent: sent,
            body: 'text $sent',
            intro: intro,
          ),
        );
      }
    });
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));
    expect(find.byTooltip(unverifiedText), findsOneWidget);
    expect(find.textContaining('Not verified yet'), findsNothing);

    // Unverified and made from a first message, the line above the
    // thread says it of every text.
    await t.runAsync(
      () => app.contacts.put(
        olena.copyWith(verified: false, cameByMessage: true),
      ),
    );
    await t.pump();
    expect(find.byTooltip(unverifiedText), findsNothing);
    expect(find.textContaining('Not verified yet'), findsOneWidget);

    // Unverified but from a card the person scanned: no line, as the card
    // came from its holder's hand; a first message is still marked.
    await t.runAsync(
      () => app.contacts.put(
        olena.copyWith(verified: false, cameByMessage: false),
      ),
    );
    await t.pump();
    expect(find.textContaining('Not verified yet'), findsNothing);
    expect(find.byTooltip(unverifiedText), findsOneWidget);

    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a long text: its parts counted, one bubble, states summed', (
    t,
  ) async {
    final app = await model(t);
    final there = Address(Position.fromDegrees(50.1, 30.1), [6, 5, 4, 3, 2, 1]);
    final now = DateTime.now();
    final olena = Contact(
      PersonCard(List.filled(32, 5), null, 1, 'Olena'),
      'Olena',
      verified: true,
    ).heard(sentOf(now), there, now);
    await t.runAsync(() => app.contacts.put(olena));
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));

    // A box without an address holds the room less its header and the
    // record's type of text, a part a byte less.
    const whole = maxAppPayload - boxOverhead - 5 - 1;
    const part = whole - 1;
    await t.enterText(find.byType(TextField), 'a' * whole);
    await t.pump();
    expect(find.textContaining('parts'), findsNothing);
    await t.enterText(find.byType(TextField), 'a' * (whole + 1));
    await t.pump();
    expect(find.text('2 parts'), findsOneWidget);
    final long = List.filled(part ~/ 5 + 10, 'word').join(' ');
    await t.enterText(find.byType(TextField), long);
    await t.pump();
    expect(find.text('2 parts'), findsOneWidget);
    // Cyrillic counts one byte a letter.
    await t.enterText(find.byType(TextField), 'ї' * (part + 10));
    await t.pump();
    expect(find.text('2 parts'), findsOneWidget);
    await t.enterText(find.byType(TextField), 'x' * (part * (maxParts + 4)));
    await t.pump();
    expect(
      find.text('${maxParts + 4} parts, $maxParts at most'),
      findsOneWidget,
    );

    // Sent: one bubble with the whole text; the parts agree, so the
    // usual mark.
    await t.enterText(find.byType(TextField), long);
    await t.pump();
    await t.tap(find.byTooltip('Send'));
    await t.pumpAndSettle();
    final out = app.session.file.outbox.cast<OutText>();
    expect(out.map((o) => o.part), [1, 2]);
    expect(find.text(long), findsOneWidget);
    expect(find.byTooltip('Waiting for a node'), findsOneWidget);

    Future<void> redraw() async {
      app.session.dismissNotice();
      await t.pump();
    }

    // They differ: in words.
    out[0].state = OutState.taken;
    await redraw();
    expect(find.text('1 of 2 sent'), findsOneWidget);
    expect(find.byTooltip('Waiting for a node'), findsNothing);
    out[1].state = OutState.taken;
    await redraw();
    expect(find.byTooltip(sentTip), findsOneWidget);
    expect(find.textContaining('of 2'), findsNothing);

    // Received: the parts that came, a line where one has not, and the
    // person's reaction under them, which a part that comes later keeps.
    Future<void> receive(int sent, int part, String body) =>
        app.session.receiving.addReceived(
          Received(
            sent,
            [sent],
            DateTime.now(),
            from: olena.key,
            sent: sent,
            body: body,
            part: part,
            of: 3,
          ),
        );
    await t.runAsync(() => receive(7002, 3, 'three'));
    await t.runAsync(() => receive(7000, 1, 'one '));
    await t.pump();
    expect(find.textContaining('part 2 of 3 not yet here'), findsOneWidget);
    for (final r in app.session.file.received) {
      r.reaction = '🙏';
    }
    await redraw();
    expect(find.byTooltip('You reacted: folded hands'), findsOneWidget);
    await t.runAsync(() => receive(7001, 2, 'two '));
    await t.pump();
    expect(find.textContaining('not yet here'), findsNothing);
    expect(find.text('one two three'), findsOneWidget);
    expect(find.byTooltip('You reacted: folded hands'), findsOneWidget);

    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a text given back: its mark and words for each reason, the '
      'sheet\'s help, and Send again for no way alone', (t) async {
    final app = await model(t);
    final there = Address(Position.fromDegrees(50.1, 30.1), [6, 5, 4, 3, 2, 1]);
    final now = DateTime.now();
    final olena = Contact(
      PersonCard(List.filled(32, 5), null, 1, 'Olena'),
      'Olena',
      verified: true,
    ).heard(sentOf(now), there, now);
    await t.runAsync(() => app.contacts.put(olena));
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));
    await t.enterText(find.byType(TextField), 'hello');
    await t.pump();
    await t.tap(find.byTooltip('Send'));
    await t.pumpAndSettle();
    final o = app.session.file.outbox.single as OutText;

    Future<void> givenBack(Why why) async {
      o
        ..state = OutState.givenBack
        ..why = why
        ..attempts.last.noWay = false;
      app.session.dismissNotice();
      await t.pump();
    }

    // Taken, then named by a no way (spec "Phone link", Sending, Notices).
    Future<void> foundNoWay(OutText o) async {
      o
        ..state = OutState.taken
        ..why = null
        ..attempts.last.noWay = true;
      app.session.dismissNotice();
      await t.pump();
    }

    const lonely = 'The node hears no other, sending when it does';
    const noWay = 'No path found';
    await givenBack(Why.noNeighbour);
    expect(find.byTooltip(lonely), findsOneWidget);
    expect(find.text(lonely), findsOneWidget);
    // It goes again by itself, so no buttons under it: the sheet a tap
    // opens cancels it.
    expect(find.text('Cancel'), findsNothing);
    expect(find.text('Send again'), findsNothing);
    await t.tap(find.text('hello'));
    await t.pumpAndSettle();
    expect(find.text('Cancel sending'), findsOneWidget);
    await t.tapAt(const Offset(10, 10));
    await t.pumpAndSettle();
    await foundNoWay(o);
    expect(find.byTooltip(noWay), findsOneWidget);
    expect(find.text(noWay), findsOneWidget);
    expect(find.text('Cancel'), findsOneWidget);
    expect(find.text('Send again'), findsOneWidget);

    // The conversation's last line says it too.
    await t.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ConversationRow(
            app,
            thread(
              olena.key,
              app.contacts.list,
              app.session.file.outbox,
              app.session.file.received,
            ),
          ),
        ),
      ),
    );
    expect(find.text('You: hello, no path found'), findsOneWidget);

    // The sheet shows the state the text is in, with what it means, and
    // what may be done now; the other marks' meanings behind one line.
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));
    await t.tap(find.text('hello'));
    await t.pumpAndSettle();
    final sheet = find.byType(BottomSheet);
    Finder inSheet(Finder f) => find.descendant(of: sheet, matching: f);
    const noWayHelp =
        'The network found no path to their node. Routes change. Send '
        'again tries once more; they will not see it twice.';
    const lonelyHelp =
        'The node hears no other node now. The app sends it again by '
        'itself once it does.';
    expect(inSheet(find.text(noWay)), findsOneWidget);
    expect(inSheet(find.text(noWayHelp)), findsOneWidget);
    expect(inSheet(find.text('Send again')), findsOneWidget);
    expect(inSheet(find.text('Cancel sending')), findsOneWidget);
    expect(inSheet(find.text('To node')), findsOneWidget);
    expect(inSheet(find.text('At')), findsNothing);
    expect(inSheet(find.textContaining('Message ID')), findsNothing);
    expect(inSheet(find.text(lonely)), findsNothing);
    expect(inSheet(find.text(lonelyHelp)), findsNothing);
    await t.tap(inSheet(find.text('What the marks mean')));
    await t.pumpAndSettle();
    expect(inSheet(find.text(lonely)), findsOneWidget);
    expect(inSheet(find.text(lonelyHelp)), findsOneWidget);
    expect(inSheet(find.text('Their reaction')), findsOneWidget);
    // The state it is in, once.
    expect(inSheet(find.text(noWayHelp)), findsOneWidget);
    // The sheet follows the text: given back for no neighbour, its
    // Send again goes.
    await givenBack(Why.noNeighbour);
    await t.pumpAndSettle();
    expect(inSheet(find.text(lonelyHelp)), findsOneWidget);
    expect(inSheet(find.text('Send again')), findsNothing);
    expect(inSheet(find.text(noWayHelp)), findsOneWidget);
    await foundNoWay(o);
    await t.tapAt(const Offset(10, 10));
    await t.pumpAndSettle();

    // Send again: a new message in its place, to where a text goes now.
    await t.tap(find.text('Send again'));
    await t.pumpAndSettle();
    final again = app.session.file.outbox.single;
    expect(again.id, isNot(o.id));
    expect(again.text, 'hello');
    expect(find.text('Send again'), findsNothing);
    expect(find.byTooltip('Waiting for a node'), findsOneWidget);

    // Cancel removes one that found no way.
    await foundNoWay(again as OutText);
    await t.tap(find.text('Cancel'));
    await t.pumpAndSettle();
    expect(app.session.file.outbox, isEmpty);

    // The sheet's Cancel removes one that waits for a node; one the
    // network has taken has none.
    await t.enterText(find.byType(TextField), 'later');
    await t.pump();
    await t.tap(find.byTooltip('Send'));
    await t.pumpAndSettle();
    final later = app.session.file.outbox.single..state = OutState.taken;
    await t.tap(find.text('later'));
    await t.pumpAndSettle();
    expect(find.text('Cancel sending'), findsNothing);
    await t.tapAt(const Offset(10, 10));
    await t.pumpAndSettle();
    later.state = OutState.queued;
    await t.tap(find.text('later'));
    await t.pumpAndSettle();
    await t.tap(find.text('Cancel sending'));
    await t.runAsync(() => Future<void>.delayed(Duration.zero));
    await t.pumpAndSettle();
    expect(app.session.file.outbox, isEmpty);
    expect(find.byType(BottomSheet), findsNothing);

    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  // The marks a notice brings (spec "Phone link", Sending, Notices): two
  // checks once their node took it; "Recipient not found" with Send
  // again, and no Cancel, as the node has it; each explained in the
  // sheet; at the most attempts a line in place of Send again.
  testWidgets('a sent text\'s notices: two checks, or recipient not found '
      'with Send again; their help in the sheet', (t) async {
    final app = await model(t);
    final there = Address(Position.fromDegrees(50.1, 30.1), [6, 5, 4, 3, 2, 1]);
    final now = DateTime.now();
    final olena = Contact(
      PersonCard(List.filled(32, 5), null, 1, 'Olena'),
      'Olena',
      verified: true,
    ).heard(sentOf(now), there, now);
    await t.runAsync(() => app.contacts.put(olena));
    await t.pumpWidget(MaterialApp(home: ThreadScreen(app, olena.key)));
    await t.enterText(find.byType(TextField), 'hello');
    await t.pump();
    await t.tap(find.byTooltip('Send'));
    await t.pumpAndSettle();
    final o = app.session.file.outbox.single as OutText..state = OutState.taken;

    Future<void> redraw() async {
      app.session.dismissNotice();
      await t.pump();
    }

    const notFound = 'Recipient not found';
    const notFoundHelp =
        'Their node did not take it: it may be off or away. Now and then it '
        'reached them another way. Try again later with Send again; they '
        'will not see it twice.';
    o.attempts.last.notThere = true;
    await redraw();
    expect(find.byTooltip(notFound), findsOneWidget);
    expect(find.text(notFound), findsOneWidget);
    expect(find.text('Send again'), findsOneWidget);
    expect(find.text('Cancel'), findsNothing);
    await t.tap(find.text('hello'));
    await t.pumpAndSettle();
    final sheet = find.byType(BottomSheet);
    Finder inSheet(Finder f) => find.descendant(of: sheet, matching: f);
    expect(inSheet(find.text(notFoundHelp)), findsOneWidget);
    expect(inSheet(find.text('Send again')), findsOneWidget);
    expect(inSheet(find.text('Cancel sending')), findsNothing);
    await t.tapAt(const Offset(10, 10));
    await t.pumpAndSettle();

    // Sent the most times: a line in place of Send again, and help that
    // does not offer it.
    const most = 'Sent as many times as it can be';
    final first = o.attempts.single;
    o.attempts
      ..clear()
      ..add(Attempt(maxAttempt, first.id, first.toward, notThere: true));
    await redraw();
    expect(find.text('Send again'), findsNothing);
    expect(find.text(most), findsOneWidget);
    await t.tap(find.text('hello'));
    await t.pumpAndSettle();
    expect(
      inSheet(
        find.text(
          'Their node did not take it: it may be off or away. Now and then '
          'it reached them another way. $most.',
        ),
      ),
      findsOneWidget,
    );
    expect(inSheet(find.text('Send again')), findsNothing);
    await t.tapAt(const Offset(10, 10));
    await t.pumpAndSettle();
    o.attempts
      ..clear()
      ..add(first);

    // An arrived notice after it wins: two checks, nothing offered.
    o.attempts.last.arrived = true;
    await redraw();
    expect(find.byIcon(Icons.done_all), findsOneWidget);
    expect(find.byTooltip('Arrived at their node'), findsOneWidget);
    expect(find.text(notFound), findsNothing);
    expect(find.text('Send again'), findsNothing);
    await t.tap(find.text('hello'));
    await t.pumpAndSettle();
    expect(
      inSheet(
        find.text('Their node took it; their phone gets it when it connects.'),
      ),
      findsOneWidget,
    );
    await t.tap(inSheet(find.text('What the marks mean')));
    await t.pumpAndSettle();
    expect(inSheet(find.text('Arrived at their home')), findsOneWidget);
    expect(inSheet(find.text('Received by home')), findsOneWidget);
    expect(inSheet(find.text(notFoundHelp)), findsOneWidget);
    expect(
      inSheet(
        find.text(
          'The node has it and passes it on. Two checks show it reached '
          'their node. One check does not mean it is lost: that news does '
          'not always come back. It comes back if no path is found.',
        ),
      ),
      findsOneWidget,
    );

    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('no fetch button on the first screen or in a thread; Check '
      'now in Settings away from the home, and its answers', (t) async {
    final app = await model(t);
    await t.pumpWidget(BarkApp(app));
    final check = find.text('Check now');

    Future<void> settings() async {
      await t.tap(find.byType(PopupMenuButton<Widget Function()>));
      await t.pumpAndSettle();
      await t.tap(find.text('Settings'));
      await t.pumpAndSettle();
    }

    Future<void> shown(Finder f) async {
      await t.scrollUntilVisible(
        f,
        100,
        scrollable: find.byType(Scrollable).first,
      );
      await t.pumpAndSettle();
    }

    /// A line said, once those before it have gone and within a busy
    /// give-back's wait; then in, past its four seconds, and out.
    Future<void> told(String line) async {
      for (var i = 0; i < 60 && find.text(line).evaluate().isEmpty; i++) {
        await t.pump(const Duration(seconds: 1));
      }
      expect(find.text(line), findsWidgets);
      await t.pumpAndSettle();
      await t.pump(const Duration(seconds: 5));
      await t.pumpAndSettle();
    }

    // No home: nothing to check.
    await settings();
    await shown(find.text('Home node'));
    expect(check, findsNothing);
    await t.pageBack();
    await t.pumpAndSettle();

    // A home elsewhere, and no node: the check waits for one.
    final away = Address(Position.fromDegrees(50.5, 30.5), [9, 9, 9, 9, 9, 9]);
    await app.me.setHome(away);
    await t.pump();
    expect(find.byIcon(Icons.move_to_inbox), findsNothing);
    await settings();
    await shown(check);
    await t.tap(check);
    await t.pump();
    await t.pump();
    await told('Waiting for a node to ask your home');
    expect(app.session.file.outbox, isEmpty);
    // Said under it while so, and not offered twice.
    expect(find.text('Waiting for a node to ask your home'), findsOneWidget);
    expect(
      t
          .widget<OutlinedButton>(
            find.widgetWithText(OutlinedButton, 'Check now'),
          )
          .onPressed,
      isNull,
    );
    await t.pageBack();
    await t.pumpAndSettle();

    // A node: it goes from it, and its answer brings the one item there.
    // Nothing is given back busy here (the next test's).
    await app.connectFake();
    app.fakeNode!.busyEvery = 0;
    await t.pump();
    await t.pump();
    expect(app.me.fetchQueued, isFalse);
    final f = app.session.file.outbox.whereType<OutFetch>();
    expect(f.single.dst.toString(), away.toString());
    await t.pumpAndSettle();
    await t.pump(FakeNode.fetchAnswerAfter);
    await t.pumpAndSettle();
    expect(f.single.answered, isTrue);
    expect(find.textContaining('Left at your home node'), findsOneWidget);
    expect(find.byIcon(Icons.move_to_inbox), findsNothing);

    // Checked again, nothing is new, and Settings says so.
    await settings();
    await shown(check);
    await t.tap(check);
    await t.pump();
    expect(find.text('Asking your home for your mail'), findsOneWidget);
    await told('No new mail');
    expect(app.mailbox.news, isNull);

    // An answer that comes once Settings is closed is said on the screen
    // in front.
    await t.tap(check);
    await t.pump();
    await t.pageBack();
    await t.pumpAndSettle();
    await told('No new mail');
    expect(find.text('Check now'), findsNothing);

    // A thread's bar has no fetch button either.
    await t.tap(find.text('Fake friend'));
    await t.pumpAndSettle();
    expect(find.byIcon(Icons.move_to_inbox), findsNothing);
    await t.pageBack();
    await t.pumpAndSettle();

    // At the home its mail comes through its inbox: nothing to check.
    await app.me.setHome(null);
    await app.home.makeHome(app.session.address!);
    await t.pump();
    expect(app.mailbox.atHome, isTrue);
    await settings();
    await shown(find.text('Home node'));
    expect(check, findsNothing);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('the home dialog sends the new card; a move waits for a tap', (
    t,
  ) async {
    final app = await model(t);
    await t.pumpWidget(BarkApp(app));
    await app.connectFake();
    await t.pump();
    await t.tap(find.textContaining('Connected to'));
    await t.pumpAndSettle();

    Future<void> press(String button, String told) async {
      await t.scrollUntilVisible(
        find.text(button),
        100,
        scrollable: find.byType(Scrollable).first,
      );
      // Built below the screen's edge already, it is found, not shown.
      await t.ensureVisible(find.text(button));
      await t.pumpAndSettle();
      await t.tap(find.text(button));
      await t.pumpAndSettle();
      expect(find.textContaining(told), findsOneWidget);
      await t.tap(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.byType(FilledButton),
        ),
      );
      await t.pumpAndSettle();
    }

    // Setting and clearing the home both change the card.
    await press('Set home', 'goes to your contact.');
    expect(app.mailbox.atHome, isTrue);
    // The home at a new place is still the home: no button to make it one.
    await app.session.admin.setMapPoint(Position.fromDegrees(50.46, 30.53));
    await t.pumpAndSettle();
    expect(app.me.home.toString(), app.session.address.toString());
    expect(find.text('Remove home'), findsOneWidget);
    expect(find.text('Set home'), findsNothing);
    // The changed card waits for the person.
    final sent = app.session.file.outbox.length;
    expect(find.textContaining('new home address'), findsOneWidget);
    await t.pageBack();
    await t.pumpAndSettle();
    expect(find.textContaining('new home address'), findsOneWidget);
    expect(app.session.file.outbox.length, sent);
    await t.tap(find.text('Send my card'));
    await t.pumpAndSettle();
    expect(app.session.file.outbox.length, sent + app.contacts.list.length);
    expect(find.text('Send my card'), findsNothing);
    await t.tap(find.textContaining('Connected to'));
    await t.pumpAndSettle();
    await t.scrollUntilVisible(
      find.text('Remove home'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('Send my card'), findsNothing);
    // With the home elsewhere, the connected node is another node.
    final home = app.me.home!;
    await app.me.setHome(Address(home.pos, [1, 2, 3, 4, 5, 6]));
    await t.pumpAndSettle();
    expect(app.mailbox.atHome, isFalse);
    expect(find.text('At ID 010203040506.'), findsOneWidget);
    expect(find.text('Set home'), findsOneWidget);
    await app.me.setHome(home);
    await t.pumpAndSettle();
    // A move, then the dialog: the dialog sends the card, and the line goes.
    await app.session.admin.setMapPoint(Position.fromDegrees(50.47, 30.54));
    await t.pumpAndSettle();
    await t.scrollUntilVisible(
      find.text('Send my card'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    final before = app.session.file.outbox.length;
    await press('Remove home', 'goes to your contact.');
    expect(app.me.home, isNull);
    expect(app.session.file.outbox.length, before + app.contacts.list.length);
    expect(find.text('Send my card'), findsNothing);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('the home dialog on a home that lost the key, the card changed '
      'and not sent: it says the card still waits, as the line under it '
      'does', (t) async {
    final app = await model(t);
    await t.runAsync(
      () => app.contacts.add(
        PersonCard(List.filled(32, 5), null, 1, 'Olena'),
        arrived: app.now(),
      ),
    );
    await app.connectFake();
    final f = app.fakeNode!;
    await t.runAsync(() => app.home.makeHome(app.session.address!));
    expect(app.cardUnsent, isFalse);
    // The node takes a new place, and forgets what it stored.
    await app.session.admin.setMapPoint(Position.fromDegrees(50.46, 30.53));
    await t.pump();
    expect(app.cardUnsent, isTrue);
    await app.session.disconnect();
    f.homeKey = null;
    await app.connectFake();
    expect(app.home.homeKeyGone, isTrue);
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    const make = 'Set home';
    await t.scrollUntilVisible(
      find.text(make),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.ensureVisible(find.text(make));
    await t.pumpAndSettle();
    expect(find.textContaining('new home address'), findsOneWidget);
    await t.tap(find.text(make));
    await t.pumpAndSettle();
    expect(
      find.text(
        'Your card stays; its last change still waits for Send my card.',
      ),
      findsOneWidget,
    );
    expect(find.text('Your card stays the same.'), findsNothing);
    final sent = app.session.file.outbox.length;
    await t.tap(
      find.descendant(of: find.byType(AlertDialog), matching: find.text('Set')),
    );
    await t.runAsync(() => Future<void>.delayed(Duration.zero));
    await t.pumpAndSettle();
    expect(app.home.homeKeyGone, isFalse);
    expect(app.session.file.outbox.length, sent);
    expect(find.textContaining('new home address'), findsOneWidget);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('Scan is off while a connection is being made', (t) async {
    final app = await model(t);
    app.links.linking = Linking.connecting;
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    final scan = find.widgetWithText(FilledButton, 'Scan');
    expect(t.widget<FilledButton>(scan).enabled, isFalse);
    expect(find.text('Connecting…'), findsOneWidget);
    app.links.linking = Linking.none;
    await t.pumpWidget(const SizedBox());
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    expect(t.widget<FilledButton>(scan).enabled, isTrue);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a connect to the node connected, or during one, does nothing', (
    t,
  ) async {
    final app = await model(t);
    await Future.wait([app.connectFake(), app.connectFake()]);
    await app.connectFake();
    expect(app.session.connected, isTrue);
    expect(app.links.linking, Linking.none);
    expect(
      app.session.log.where((l) => l.text.startsWith('Connected, MTU')),
      hasLength(1),
    );
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('another phone paired: no longer yours, then paired again', (
    t,
  ) async {
    final app = await model(t);
    app.fakeNode = FakeNode(now: app.now, sodium: sodium, app: app.me.identity);
    await app.session.admin.setPaired(nodeName(FakeNode.id));
    await t.pumpWidget(BarkApp(app));
    expect(find.text('Not connected. Texts wait on the phone'), findsOneWidget);
    await t.tap(find.textContaining('Not connected'));
    await t.pumpAndSettle();
    final row = find.text('ID FA4E00000001');
    await t.tap(row);
    await t.pumpAndSettle();
    expect(find.text('Connected to ID FA4E00000001, paired'), findsOneWidget);
    await app.session.disconnect();
    await t.pump();
    expect(find.text('Not connected. Texts wait on the phone'), findsOneWidget);

    // The node takes another phone's pairing; this one learns at its next
    // connection, and may leave it so.
    app.fakeNode!.pairElsewhere();
    await t.tap(row);
    await t.pumpAndSettle();
    expect(find.text('This node is no longer yours'), findsOneWidget);
    await t.tap(find.text('Not now'));
    await t.pumpAndSettle();
    expect(app.session.connected, isFalse);
    // Settings lists it among the paired nodes, lost.
    expect(row, findsOneWidget);
    expect(find.text('Does not know this phone'), findsOneWidget);

    // Its row offers to pair again, beside Forget, and a tap on it says
    // what happened and what each does.
    final again = find.widgetWithText(TextButton, 'Pair again');
    expect(again, findsOneWidget);
    expect(find.widgetWithText(TextButton, 'Forget'), findsOneWidget);
    await t.tap(row);
    await t.pumpAndSettle();
    expect(
      find.text('ID FA4E00000001 does not know this phone'),
      findsOneWidget,
    );
    expect(find.textContaining('Pair again pairs anew'), findsOne);
    expect(find.textContaining('Forget stops listing'), findsOne);
    await t.tapAt(const Offset(10, 10));
    await t.pumpAndSettle();

    // Pair again from its row, in one press.
    await t.tap(again);
    await t.pumpAndSettle();
    expect(app.session.connected, isTrue);
    expect(app.session.file.nodes.lost, isEmpty);
    expect(again, findsNothing);

    // Lost once more, and paired again from the dialog, at the node.
    app.fakeNode!.pairElsewhere();
    await app.session.disconnect();
    await t.pump();
    await t.tap(row);
    await t.pumpAndSettle();
    await t.tap(find.widgetWithText(FilledButton, 'Pair again'));
    await t.pumpAndSettle();
    expect(app.session.connected, isTrue);
    expect(app.session.file.nodes.lost, isEmpty);
    expect(find.text('Connected to ID FA4E00000001, paired'), findsOneWidget);
    // The node's health in words, not the link's MTU: the fake is in its
    // first rotation.
    expect(find.textContaining('Starting up, '), findsOneWidget);
    expect(find.textContaining('MTU'), findsNothing);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('a paired node whose link is lost as it is set up: said, and '
      'still yours; the next tap connects without pairing', (t) async {
    final app = await model(t);
    app.fakeNode = FakeNode(now: app.now, sodium: sodium, app: app.me.identity);
    await app.session.admin.setPaired(nodeName(FakeNode.id));
    await app.links.stopLooking();
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    final ble = app.fakeBle!..losesLinks.add(fakeDevice);
    final row = find.text('ID FA4E00000001');
    await t.tap(row);
    await t.pumpAndSettle();
    expect(
      find.textContaining('The link to ID FA4E00000001 ended.'),
      findsOneWidget,
    );
    expect(find.text('This node is no longer yours'), findsNothing);
    expect(find.text('Does not know this phone'), findsNothing);
    expect(app.session.file.nodes.lost, isEmpty);
    expect(ble.bonds, {fakeDevice});

    ble.losesLinks.clear();
    await t.tap(row);
    await t.pumpAndSettle();
    expect(app.session.connected, isTrue);
    expect(ble.pairings, 0);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('Settings lists the paired nodes, the home first, each with '
      'how it stands, and Unpair on the one connected; the line\'s help '
      'says why', (t) async {
    final app = await model(t);
    await app.connectFake();
    await app.me.setHome(Address(Position.fromDegrees(50, 30), FakeNode.id));
    // Paired with another since, which another phone has paired with.
    await app.session.admin.setPaired('bark-0ce400000002', lost: true);
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    expect(
      find.text('Connected to your home, ID FA4E00000001'),
      findsOneWidget,
    );
    expect(find.text('Paired with'), findsOneWidget);
    final home = find.text('ID FA4E00000001');
    final other = find.text('ID 0CE400000002');
    expect(t.getTopLeft(home).dy, lessThan(t.getTopLeft(other).dy));
    expect(find.text('Your home, connected'), findsOneWidget);
    expect(find.text('Does not know this phone'), findsOneWidget);
    expect(find.widgetWithText(TextButton, 'Unpair'), findsOneWidget);
    await t.tap(find.byTooltip('Why this node'));
    await t.pumpAndSettle();
    expect(
      find.textContaining('Your home. The phone stays linked'),
      findsOneWidget,
    );

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('Forget on a node no longer yours: the dialog says what '
      'follows; not heard, the phone\'s pairing is left to Bluetooth '
      'settings; the home stays', (t) async {
    final app = await model(t);
    const lost = 'bark-0ce400000002';
    final home = Address(Position.fromDegrees(50, 30), [
      0x0c,
      0xe4,
      0,
      0,
      0,
      2,
    ]);
    await app.me.setHome(home);
    await app.session.admin.setPaired(lost, lost: true);
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    final forget = find.widgetWithText(TextButton, 'Forget');
    await t.ensureVisible(forget);
    await t.tap(forget);
    await t.pumpAndSettle();
    expect(find.text('Forget ID 0CE400000002?'), findsOneWidget);
    expect(find.textContaining('It stays your home.'), findsOneWidget);
    await t.tap(find.widgetWithText(FilledButton, 'Forget'));
    await t.pumpAndSettle();
    expect(app.session.file.nodes.paired, isEmpty);
    expect(app.me.home.toString(), home.toString());
    expect(
      find.textContaining('or forget it in Bluetooth settings now'),
      findsOneWidget,
    );
    expect(
      find.widgetWithText(FilledButton, 'Bluetooth settings'),
      findsOneWidget,
    );
    await t.tap(find.text('Not now'));
    await t.pumpAndSettle();
    expect(find.text('Paired with'), findsNothing);

    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('the node\'s phones in two lists; another\'s removed by the '
      'code on the node\'s screen, a wrong code offering a new one', (t) async {
    final app = await model(t);
    await app.me.setName('Ann');
    final f = app.fakeNode = FakeNode(
      now: DateTime.now,
      sodium: sodium,
      app: app.me.identity,
    );
    final today = DateTime.now().toUtc().difference(DateTime.utc(2026)).inDays;
    f.others.addAll([
      PhoneRecord(number: 2, paired: true, home: true, day: today, name: 'Bo'),
      PhoneRecord(number: 3, paired: true, day: today - 2),
      const PhoneRecord(number: 4, home: true, name: 'Cy'),
    ]);
    await app.connectFake();
    await app.session.admin.setPaired(nodeName(FakeNode.id));
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    // The name from the card went to the node.
    expect(f.pairedName, 'Ann');
    expect(find.text('Phones paired with this node'), findsOneWidget);
    expect(find.text('Phones with a home here'), findsOneWidget);
    // On the node's list and under My name.
    expect(find.text('Ann'), findsNWidgets(2));
    expect(find.text('This phone, linked now'), findsOneWidget);
    expect(find.text('Has a home here too, seen yesterday'), findsOneWidget);
    expect(find.text('Paired too, seen yesterday'), findsOneWidget);
    expect(find.text('A phone with no name'), findsOneWidget);
    expect(find.text('Seen 3 days ago'), findsOneWidget);
    expect(find.text('Never seen'), findsOneWidget);
    // A paired phone's row has Remove; a home's has Make owner too.
    expect(find.widgetWithText(TextButton, 'Remove'), findsNWidgets(2));
    final choices = find.byTooltip('Choices');
    expect(choices, findsNWidgets(2));
    expect(find.widgetWithText(TextButton, 'Unpair'), findsOneWidget);
    // Not the person's home, so no seat to take here.
    expect(find.text('This node has no owner'), findsOneWidget);
    expect(find.text('Become owner'), findsNothing);

    // Cy made the owner, by the code on the node's screen.
    await t.ensureVisible(choices.last);
    await t.tap(choices.last);
    await t.pumpAndSettle();
    await t.tap(find.text('Make owner'));
    await t.pumpAndSettle();
    expect(find.text('Make Cy the owner?'), findsOneWidget);
    expect(find.textContaining('chooses who has a home here'), findsOneWidget);
    await t.tap(find.text('Show the code'));
    await t.pumpAndSettle();
    expect(find.textContaining('under CONFIRM'), findsOneWidget);
    await t.enterText(
      find.byKey(const Key('node code')),
      f.shownCode!.toString().padLeft(6, '0'),
    );
    await t.pump();
    await t.tap(find.widgetWithText(FilledButton, 'Make owner'));
    await t.pumpAndSettle();
    expect(find.text('Cy is the owner'), findsOneWidget);
    expect(f.others.singleWhere((r) => r.number == 4).owner, isTrue);
    expect(find.text('Owner, never seen'), findsOneWidget);
    expect(find.text('This node has no owner'), findsNothing);
    await t.pump(const Duration(seconds: 5));
    await t.pumpAndSettle();

    // A wrong code: not removed, and a new code asked for.
    final remove = find.widgetWithText(TextButton, 'Remove').at(1);
    await t.ensureVisible(remove);
    await t.tap(remove);
    await t.pumpAndSettle();
    expect(find.text('Remove the phone with no name?'), findsOneWidget);
    expect(find.textContaining('can no longer use the node'), findsOneWidget);
    expect(find.textContaining('code the node then shows'), findsOneWidget);
    await t.tap(find.text('Show the code'));
    await t.pumpAndSettle();
    final first = f.shownCode!;
    final wrong = (first + 1) % codes;
    await t.enterText(
      find.byKey(const Key('node code')),
      wrong.toString().padLeft(6, '0'),
    );
    await t.pump();
    await t.tap(find.widgetWithText(FilledButton, 'Remove'));
    await t.pumpAndSettle();
    expect(find.text('Not removed'), findsOneWidget);
    expect(f.others.length, 3);
    await t.tap(find.text('New code'));
    await t.pumpAndSettle();
    expect(f.shownCode, isNotNull);
    await t.enterText(
      find.byKey(const Key('node code')),
      f.shownCode!.toString().padLeft(6, '0'),
    );
    await t.pump();
    await t.tap(find.widgetWithText(FilledButton, 'Remove'));
    await t.pumpAndSettle();
    expect(find.text('Removed'), findsOneWidget);
    expect(f.others.map((r) => r.number), [2, 4]);
    expect(find.text('A phone with no name'), findsNothing);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('another phone pairs while Settings is open and shows; a '
      'removal\'s dialog for a phone removed meanwhile closes, saying so', (
    t,
  ) async {
    final app = await model(t);
    final f = app.fakeNode = FakeNode(
      now: DateTime.now,
      sodium: sodium,
      app: app.me.identity,
    );
    await app.connectFake();
    await app.session.admin.setPaired(nodeName(FakeNode.id));
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    expect(find.widgetWithText(TextButton, 'Remove'), findsNothing);

    f.others.add(const PhoneRecord(number: 2, paired: true, name: 'Bo'));
    f.changed();
    await t.pumpAndSettle();
    expect(find.text('Bo'), findsOneWidget);
    final remove = find.widgetWithText(TextButton, 'Remove');
    expect(remove, findsOneWidget);

    // Removed by someone else while the first dialog is open.
    await t.ensureVisible(remove);
    await t.tap(remove);
    await t.pumpAndSettle();
    expect(find.text('Remove Bo\'s phone?'), findsOneWidget);
    f.others.clear();
    f.changed();
    await t.pumpAndSettle();
    expect(find.text('Remove Bo\'s phone?'), findsNothing);
    expect(find.text('Already gone.'), findsOneWidget);
    expect(find.text('Bo'), findsNothing);

    // And while the code is being typed.
    f.others.add(const PhoneRecord(number: 3, paired: true, name: 'Cy'));
    f.changed();
    await t.pumpAndSettle();
    await t.tap(find.widgetWithText(TextButton, 'Remove'));
    await t.pumpAndSettle();
    await t.tap(find.text('Show the code'));
    await t.pumpAndSettle();
    expect(find.text('The code on the node'), findsOneWidget);
    f.others.clear();
    f.changed();
    await t.pumpAndSettle();
    expect(find.text('The code on the node'), findsNothing);
    expect(find.text('Already gone.'), findsOneWidget);
    for (var i = 0; i < 3; i++) {
      await t.pump(const Duration(seconds: 5));
      await t.pumpAndSettle();
    }
    expect(find.text('Already gone.'), findsNothing);

    // A change the node did not finish in time is not one gone.
    f.others.add(const PhoneRecord(number: 4, paired: true, name: 'Di'));
    f.changed();
    await t.pumpAndSettle();
    await t.tap(find.widgetWithText(TextButton, 'Remove'));
    await t.pumpAndSettle();
    await t.tap(find.text('Show the code'));
    await t.pumpAndSettle();
    await t.enterText(
      find.byKey(const Key('node code')),
      f.shownCode!.toString().padLeft(6, '0'),
    );
    await t.pump();
    f.nextByCodeFault = const AttException(AttError.unlikelyError);
    await t.tap(find.widgetWithText(FilledButton, 'Remove'));
    await t.pumpAndSettle();
    expect(find.text('Already gone.'), findsNothing);
    expect(find.textContaining('It failed: '), findsOneWidget);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('a full node: Settings says it takes no more pairings', (
    t,
  ) async {
    final app = await model(t);
    final f = app.fakeNode = FakeNode(
      now: DateTime.now,
      sodium: sodium,
      app: app.me.identity,
    );
    f.others.addAll([
      for (var n = 2; n <= maxPhones; n++) PhoneRecord(number: n, paired: true),
    ]);
    await app.connectFake();
    expect(app.session.node!.room, 0);
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    expect(
      find.textContaining('Full: remove one before another can pair'),
      findsOneWidget,
    );
    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  testWidgets('the paired list: stopped, a row says so and a tap connects; '
      'Disconnect below it; a newer node said quietly', (t) async {
    final app = await model(t);
    app.fakeNode = FakeNode(
      now: DateTime.now,
      sodium: sodium,
      app: app.me.identity,
    )..version = linkVersion + 1;
    await app.connectFake();
    await app.session.admin.setPaired('bark-0ce400000002');
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    expect(app.session.notice, isNull);
    final disconnect = find.widgetWithText(OutlinedButton, 'Disconnect');
    expect(
      t.getTopLeft(disconnect).dy,
      greaterThan(t.getTopLeft(find.text('ID 0CE400000002')).dy),
    );
    await t.scrollUntilVisible(
      find.textContaining('Update the app for the node\'s new features'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.scrollUntilVisible(
      disconnect,
      -100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.tap(disconnect);
    await t.pumpAndSettle();
    expect(app.session.file.stopped, isTrue);
    expect(find.text('Not looking. Tap to connect'), findsNWidgets(2));
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('a node passed over for its version: its rows in Settings say '
      'it cannot be used yet, and stay tappable', (t) async {
    final app = await model(t);
    app.fakeNode = FakeNode(
      now: DateTime.now,
      sodium: sodium,
      app: app.me.identity,
    )..oldest = linkVersion + 1;
    await app.connectFake();
    expect(app.session.connected, isFalse);
    expect(app.session.file.nodes[nodeName(FakeNode.id)]!.unserved, isTrue);
    const other = 'bark-0ce400000002';
    app.session.file.nodes.of(other).unserved = true;
    app.links.found['0c:e4'] = FoundNode('0c:e4', other, -60);
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    expect(
      find.text('ID FA4E00000001 needs a newer app. Update the app.'),
      findsOneWidget,
    );
    final row = find.widgetWithText(
      ListTile,
      'Cannot be used yet. Tap to try again',
    );
    expect(row, findsOneWidget);
    expect(t.widget<ListTile>(row).onTap, isNotNull);
    final found = find.widgetWithText(ListTile, 'ID 0CE400000002');
    expect(
      find.descendant(
        of: found,
        matching: find.textContaining('public, cannot be used yet'),
      ),
      findsOneWidget,
    );
    expect(t.widget<ListTile>(found).onTap, isNotNull);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('the owner unpairs, after the dialog says what follows', (
    t,
  ) async {
    final app = await model(t);
    await app.connectFake();
    await app.session.admin.setPaired(nodeName(FakeNode.id));
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    final unpair = find.widgetWithText(TextButton, 'Unpair');
    await t.ensureVisible(unpair);
    await t.tap(unpair);
    await t.pumpAndSettle();
    expect(find.text('Unpair ID FA4E00000001?'), findsOneWidget);
    expect(find.textContaining('forget each other'), findsOneWidget);
    expect(find.textContaining('texts and contacts stay'), findsOneWidget);
    // The last phone paired: the node turns public once it has gone.
    expect(find.textContaining('it turns public'), findsOneWidget);
    // Cancel changes nothing.
    await t.tap(find.text('Cancel'));
    await t.pumpAndSettle();
    expect(app.fakeNode!.paired, isTrue);
    await t.tap(unpair);
    await t.pumpAndSettle();
    await t.tap(find.widgetWithText(FilledButton, 'Unpair'));
    await t.runAsync(() => Future<void>.delayed(Duration.zero));
    await t.pumpAndSettle();
    // The node forgot the bond and ended the link; the app forgot it.
    expect(app.fakeNode!.paired, isFalse);
    expect(app.fakeNode!.public, isTrue);
    expect(app.session.connected, isFalse);
    expect(app.session.file.nodes.paired, isEmpty);
    expect(app.links.pairedNodes, isEmpty);
    expect(unpair, findsNothing);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets(
    'the menu\'s Manual and Telegram channel open their pages outside the app',
    (t) async {
      final notifier = FakeNotifier();
      final app = AppModel(
        sodium: sodium,
        me: Me(MemoryStore(), sodium, DateTime.now),
        session: Session(store: MemoryStore(), now: DateTime.now),
        contacts: Contacts(MemoryStore()),
        now: DateTime.now,
        notifier: notifier,
      );
      await t.runAsync(app.load);
      await t.pumpWidget(BarkApp(app));
      await t.pumpAndSettle();
      await t.tap(find.byType(PopupMenuButton<Widget Function()>));
      await t.pumpAndSettle();
      await t.tap(find.text('Manual'));
      await t.pumpAndSettle();
      expect(notifier.log, contains('page $manualPage'));
      expect(find.byType(ConversationsScreen), findsOneWidget);
      await t.tap(find.byType(PopupMenuButton<Widget Function()>));
      await t.pumpAndSettle();
      await t.tap(find.text('Telegram channel'));
      await t.pumpAndSettle();
      expect(notifier.log, contains('page $usersChannel'));
      app.disposeWithNode();
    },
  );

  testWidgets('a node that refuses the phone\'s old bond: one line on the '
      'first screen and in Settings, with the way to Bluetooth settings', (
    t,
  ) async {
    final notifier = FakeNotifier();
    final app = AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, DateTime.now),
      session: Session(store: MemoryStore(), now: DateTime.now),
      contacts: Contacts(MemoryStore()),
      now: DateTime.now,
      notifier: notifier,
    );
    await t.runAsync(app.load);
    const line =
        'The phone kept its old pairing with ID 0CE400000004, so it cannot '
        'use the node. Forget it in Bluetooth settings.';
    await t.pumpWidget(BarkApp(app));
    expect(find.text(line), findsNothing);
    app.session.file.nodes.of('bark-0ce400000004').bondKept = true;
    app.links.notifyListeners();
    await t.pump();
    expect(find.text(line), findsOneWidget);
    await t.tap(find.text('Bluetooth settings'));
    await t.pump();
    expect(notifier.log, contains('Bluetooth settings'));
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    expect(find.text(line), findsOneWidget);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('the paired phone\'s Public switch; a guest\'s line, without the '
      'paired phone\'s settings', (t) async {
    final app = await model(t);
    await app.connectFake();
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    const public = 'Public';
    expect(find.text(public), findsOneWidget);
    // The home node second, right under the node.
    final ys = [
      for (final h in ['Node', 'Home node', 'Updates'])
        t.getTopLeft(find.text(h, skipOffstage: false)).dy,
    ];
    expect(ys, [...ys]..sort());
    // On by default; the owner turns it off.
    final toggle = find.widgetWithText(SwitchListTile, public);
    expect(t.widget<SwitchListTile>(toggle).value, isTrue);
    await t.ensureVisible(toggle);
    await t.pumpAndSettle();
    await t.tap(find.text(public));
    await t.runAsync(() => Future<void>.delayed(Duration.zero));
    await t.pump();
    expect(app.fakeNode!.public, isFalse);
    expect(app.session.admin.nodePublic, isFalse);

    // A phone not paired with it, on the node public again: connected as
    // a guest, by a tap.
    app.fakeNode!.public = true;
    app.fakeBle!.bonds.clear();
    await app.session.disconnect();
    await app.links.connectGuest(
      FoundNode(fakeDevice, nodeName(FakeNode.id), -60, public: true),
    );
    await t.pump();
    expect(app.session.guest, isTrue);
    expect(find.text(public), findsNothing);
    const guestLine = 'Connected to ID FA4E00000001 as a guest for 30 s';
    expect(find.text(guestLine), findsOneWidget);
    expect(find.text('Send to the node'), findsNothing);
    expect(find.text('Pick a firmware file'), findsNothing);
    expect(find.text('This node'), findsNothing);
    await t.pumpWidget(BarkApp(app));
    await t.pump();
    expect(find.text(guestLine), findsOneWidget);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });

  /// The app used as a guest at a public node nobody has paired with:
  /// the search started, so the errand's node is the one the phone uses,
  /// but Bluetooth not reported on, so no round runs of itself.
  Future<(AppModel, FakeNodes)> guestOnce(WidgetTester t) async {
    final app = await model(t);
    const device = 'aa:bb:cc:dd:ee:04';
    final ble = FakeNodes({
      device: OtherNode(
        now: DateTime.now,
        sodium: sodium,
        app: app.me.identity,
        id: [0x0c, 0xe4, 0, 0, 0, 4],
      ),
    }, bonds: {});
    UniversalBle.setInstance(ble);
    app.links.startSearch();
    await t.pump();
    app.links.connectGuest(
      FoundNode(device, 'bark-0ce400000004', -50, public: true),
    );
    for (var i = 0; i < 10; i++) {
      await t.pump(const Duration(milliseconds: 100));
    }
    return (app, ble);
  }

  Future<void> done(WidgetTester t, AppModel app, FakeNodes ble) async {
    await t.pumpWidget(const SizedBox());
    await app.links.stopLooking();
    app.session.disconnect();
    await t.pump(const Duration(seconds: 1));
    app.disposeWithNode();
    for (final n in ble.nodes.values) {
      n.dispose();
    }
    await t.pump(const Duration(minutes: 1));
  }

  testWidgets('one button stops the phone using a node: Disconnect while a '
      'link is up, Stop looking while it only looks, none once stopped', (
    t,
  ) async {
    final (app, ble) = await guestOnce(t);
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    final stop = find.byKey(const ValueKey('stop'));
    expect(find.widgetWithText(OutlinedButton, 'Disconnect'), findsOneWidget);
    expect(find.text('Stop looking'), findsNothing);
    // The link ends from the node's side; the search goes on.
    await app.session.disconnect();
    await t.pump();
    expect(lookingLine(app), isNotNull);
    expect(find.widgetWithText(OutlinedButton, 'Stop looking'), findsOneWidget);
    expect(find.text('Disconnect'), findsNothing);
    await t.ensureVisible(stop);
    await t.tap(stop);
    await t.pump();
    expect(app.session.file.stopped, isTrue);
    expect(stop, findsNothing);
    await done(t, app, ble);
  });

  testWidgets('a guest with no home: the first screen offers the node as '
      'the home, which pairs and then makes it the home', (t) async {
    final (app, ble) = await guestOnce(t);
    expect(app.links.guestNode, 'bark-0ce400000004');
    await t.pumpWidget(BarkApp(app));
    await t.pump();
    expect(find.text('No home yet: make this node your home?'), findsOneWidget);
    // Why, behind its help.
    await t.tap(find.byTooltip('About Home node'));
    await t.pumpAndSettle();
    expect(find.textContaining('A home keeps texts to you'), findsOneWidget);
    Navigator.pop(t.element(find.byType(BottomSheet)));
    await t.pumpAndSettle();
    await t.tap(find.text('Set home'));
    for (var i = 0; i < 10; i++) {
      await t.pump(const Duration(milliseconds: 100));
    }
    expect(ble.pairings, 1);
    expect((app.session.connected, app.session.guest), (true, false));
    expect(app.me.home?.id, [0x0c, 0xe4, 0, 0, 0, 4]);
    expect(find.text('This node is your home'), findsOneWidget);
    expect(find.textContaining('no home node set'), findsNothing);
    await done(t, app, ble);
  });

  testWidgets('a guest\'s Not now hides the offer for the app\'s run', (
    t,
  ) async {
    final (app, ble) = await guestOnce(t);
    await t.pumpWidget(BarkApp(app));
    await t.pump();
    await t.tap(find.text('Not now'));
    await t.pump();
    expect(find.textContaining('no home node set'), findsNothing);
    expect(app.links.guestNode, 'bark-0ce400000004');
    expect(ble.pairings, 0);
    await done(t, app, ble);
  });

  testWidgets('a guest\'s Settings: Set home, saying it pairs '
      'first; Pair on the node\'s row in the scan pairs at once', (t) async {
    final (app, ble) = await guestOnce(t);
    const device = 'aa:bb:cc:dd:ee:04';
    app.links.found[device] = FoundNode(
      device,
      'bark-0ce400000004',
      -50,
      public: true,
    );
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    const home = 'Set home';
    expect(find.text(home, skipOffstage: false), findsOneWidget);
    expect(find.text('Pair with this node', skipOffstage: false), findsNothing);
    // Neither the owner's switch nor its unpairing for a guest.
    expect(find.text('Public'), findsNothing);
    expect(find.widgetWithText(TextButton, 'Unpair'), findsNothing);
    await t.ensureVisible(find.text(home));
    await t.tap(find.text(home));
    await t.pumpAndSettle();
    Finder said(String s) => find.descendant(
      of: find.byType(AlertDialog),
      matching: find.textContaining(s),
    );
    expect(
      said('First you pair: type the code on its screen.'),
      findsOneWidget,
    );
    await t.tap(find.text('Cancel'));
    await t.pumpAndSettle();
    expect(ble.pairings, 0);
    // Pair where the node is listed: what it gives, and that the home is
    // set apart; then the code, with no errand first.
    final pair = find.widgetWithText(TextButton, 'Pair');
    await t.ensureVisible(pair);
    await t.tap(pair);
    await t.pumpAndSettle();
    expect(said('change its settings and update it'), findsOneWidget);
    await t.tap(find.widgetWithText(FilledButton, 'Pair'));
    for (var i = 0; i < 10; i++) {
      await t.pump(const Duration(milliseconds: 100));
    }
    expect(ble.pairings, 1);
    expect((app.session.connected, app.session.guest), (true, false));
    expect(app.links.pairedNodes, contains('bark-0ce400000004'));
    expect(app.me.home, isNull);
    await done(t, app, ble);
  });

  testWidgets('Pair that ends without a pairing says why in a dialog: the '
      'node ended the link; Android kept the old bond', (t) async {
    final (app, ble) = await guestOnce(t);
    const device = 'aa:bb:cc:dd:ee:04';
    app.links.found[device] = FoundNode(
      device,
      'bark-0ce400000004',
      -50,
      public: true,
    );
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    Future<void> pair() async {
      final pair = find.widgetWithText(TextButton, 'Pair');
      await t.ensureVisible(pair);
      await t.tap(pair);
      await t.pumpAndSettle();
      await t.tap(find.widgetWithText(FilledButton, 'Pair'));
      // Past the wait for Android to remove a bond.
      for (var i = 0; i < 30; i++) {
        await t.pump(const Duration(milliseconds: 100));
      }
    }

    ble.endsLinks.add(device);
    await pair();
    expect(find.text('Not paired'), findsOneWidget);
    expect(
      find.textContaining('The link to ID 0CE400000004 ended.'),
      findsOneWidget,
    );
    expect(ble.pairings, 0);
    await t.tap(find.text('OK'));
    await t.pumpAndSettle();

    // Android holds a bond with it, which the node no longer knows, and
    // will not let it go.
    await app.links.stopLooking();
    ble
      ..endsLinks.clear()
      ..bonds.add(device)
      ..keepsBonds = true
      ..nodes[device]!.paired = false;
    await pair();
    const kept = 'The phone kept its old pairing with ID 0CE400000004';
    expect(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.textContaining(kept),
      ),
      findsOneWidget,
    );
    expect(
      find.widgetWithText(FilledButton, 'Bluetooth settings'),
      findsOneWidget,
    );
    expect(ble.pairings, 0);
    await t.tap(find.text('Not now'));
    await t.pumpAndSettle();
    // Settings goes on saying so until the person forgets the node.
    expect(find.textContaining(kept), findsOneWidget);
    await done(t, app, ble);
  });

  testWidgets('Check now held off by a fetch to another node says what it '
      'waits for', (t) async {
    final app = await model(t);
    await app.me.setHome(
      Address(Position.fromDegrees(50.5, 30.5), [9, 9, 9, 9, 9, 9]),
    );
    // A home being tried, not yet taken by a node.
    final tried = Address(Position.fromDegrees(50.6, 30.6), [8, 8, 8, 8, 8, 8]);
    app.session.file.outbox.add(
      OutFetch(tried, Uint8List(40), at: app.now(), sent: 1),
    );
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    final check = find.widgetWithText(OutlinedButton, 'Check now');
    await t.scrollUntilVisible(
      check,
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.pumpAndSettle();
    expect(t.widget<OutlinedButton>(check).onPressed, isNull);
    expect(find.text('Waiting to ask ID 080808080808'), findsOneWidget);
    await t.pumpWidget(const SizedBox());
    app.disposeWithNode();
  });

  testWidgets('Check now: off while a fetch waits for its node, with the '
      'wait for the answer, and a fetch given back for no way told', (t) async {
    var clock = DateTime.utc(2026, 11, 6);
    final app = AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, () => clock),
      session: Session(store: MemoryStore(), now: () => clock),
      contacts: Contacts(MemoryStore()),
      now: () => clock,
    );
    await t.runAsync(app.load);
    // A home whose answers never come back: the fake holds no key.
    app.fakeNode = FakeNode(now: app.now, sodium: sodium, app: app.me.identity);
    await app.me.setHome(
      Address(Position.fromDegrees(50.5, 30.5), [9, 9, 9, 9, 9, 9]),
    );
    await app.connectFake();
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.pump();
    final check = find.widgetWithText(OutlinedButton, 'Check now');
    await t.scrollUntilVisible(
      check,
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.pumpAndSettle();
    bool offered() => t.widget<OutlinedButton>(check).onPressed != null;
    final waiting = find.textContaining(
      RegExp('^Waiting for your home node to answer'),
    );

    // Taken: the wait for its answer, at most its bound.
    await t.tap(check);
    await t.pump();
    await t.pump(const Duration(seconds: 1));
    expect(find.textContaining(RegExp(r'31:5\d at most$')), findsOneWidget);
    // A taken fetch holds no second back: the person may check again.
    expect(offered(), isTrue);

    // The fake gives every third message it takes back busy: it goes
    // again by itself, and until its node takes it nothing more is
    // offered.
    await t.tap(check);
    await t.pump(const Duration(seconds: 1));
    await t.tap(check);
    await t.pump();
    await t.pump(FakeNode.handOver);
    await t.pump();
    final fetches = app.session.file.outbox.whereType<OutFetch>();
    expect(fetches.last.state, OutState.givenBack);
    expect(fetches.last.why, Why.busy);
    expect(find.text('Waiting to ask your home'), findsOneWidget);
    expect(offered(), isFalse);
    for (var i = 0; i < 60 && fetches.last.state != OutState.taken; i++) {
      clock = clock.add(const Duration(seconds: 1));
      await t.pump(const Duration(seconds: 1));
    }
    expect(fetches.last.state, OutState.taken);
    expect(waiting, findsOneWidget);
    expect(offered(), isTrue);

    // Given back for no way: the person who asked is told.
    app.fakeNode!.noWayFor = (dst, _) => hex(dst.id) == hex(app.me.home!.id);
    await t.tap(check);
    final news = find.text('No path found to your home');
    // Within the turn waits of the writes the fake answers not ready.
    for (var i = 0; i < 60 && !fetches.last.noWay; i++) {
      await t.pump(const Duration(seconds: 1));
    }
    expect(fetches.last.noWay, isTrue);
    for (var i = 0; i < 40 && news.evaluate().isEmpty; i++) {
      await t.pump(const Duration(seconds: 1));
    }
    expect(news, findsOneWidget);
    expect(offered(), isTrue);

    await t.pumpWidget(const SizedBox());
    await app.session.disconnect();
    await t.pump();
    app.disposeWithNode();
  });
}
