// What became of a sent text, by the node's Notices (spec "Phone link",
// Sending, Notices): read at every link and by notification; an arrived
// notice marks the attempt it names, earlier ones included, for good; a
// not-there notice for the newest attempt of a part not arrived marks it
// not found, with Send again; Send again keeps `sent` and words, raises
// the attempt, carries the address where it has room and never counts as
// telling it (spec "The payload", Sent again); and a receiver shows a text
// sent again once.

import 'package:bark_app/app_layer.dart';
import 'package:bark_app/card.dart';
import 'package:bark_app/contacts.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/session.dart';
import 'package:bark_app/ui/common.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';

import 'fake_node.dart';
import 'session_test.dart' show Phone;

void main() {
  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());
  final start = DateTime.utc(2026, 12, 19);
  final elsewhere = Address(Position.fromDegrees(50.0, 30.0), [
    1,
    2,
    3,
    4,
    5,
    6,
  ]);

  /// A phone on the fake node past its first rotation, which gives
  /// nothing back busy unless a test says so.
  void run(void Function(FakeAsync, Phone, FakeNode) b) {
    fakeAsync((async) {
      DateTime now() => start.add(async.elapsed);
      final p = Phone(sodium, now);
      async.flushMicrotasks();
      final node = FakeNode(now: now, sodium: sodium, app: p.me.identity)
        ..busyEvery = 0;
      p.session.attach(node.connect());
      async.flushMicrotasks();
      p.me.setNodeAddress(p.session.address!);
      async.elapse(FakeNode.firstRotation);
      b(async, p, node);
      node.dispose();
      p.session.dispose();
    });
  }

  Contact friendOf(Phone p, FakeNode node) =>
      p.contacts.byKey(hex(node.friend.identity))!;

  List<OutText> texts(Session s) => s.file.outbox.whereType<OutText>().toList();

  const settle = Duration(seconds: 30);

  /// The plaintext header of `o`, as the fake friend opens it.
  Header headerOf(Phone p, FakeNode node, Outgoing o) => readPlain(
    openBox(
      SivKeys.pair(sodium, p.me.identity, node.friend.pair.secretKey),
      o.payload,
    ),
  ).$1;

  void reconnect(FakeAsync async, Session s, FakeNode node) {
    s.disconnect();
    async.flushMicrotasks();
    s.attach(node.connect());
    async.flushMicrotasks();
  }

  // "It writes Send's ask 1 ... for every text and text part a person
  // writes to a contact, and 0 for any other message: a fetch, a
  // reaction, a card or a home's setting."
  test('a text sets the notify bit; a reaction and a card do not', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'hello');
      async.elapse(settle);
      p.messenger.sendCard(f);
      async.elapse(settle);
      final r = s.file.received.firstWhere((r) => r.from == f.key);
      p.messenger.react(r, '👍');
      async.elapse(settle);
      final [text, card, reaction] = s.file.outbox;
      expect(node.notifies[text.id], isTrue);
      expect(node.notifies[card.id], isFalse);
      expect(node.notifies[reaction.id], isFalse);
    });
  });

  // "The app reads Notices at every link ... Reading a value twice
  // changes nothing."
  test('read by notification and at the link; a value read twice changes '
      'nothing', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'one');
      async.elapse(settle);
      final one = texts(s).single;
      expect(sentMarkOf(one), SentMark.taken);
      node.notice(one.id, NoticeKind.arrived);
      async.flushMicrotasks();
      expect(one.arrived, isTrue);
      // Past the minute since they wrote, a text goes to their home.
      expect(one.toward, Toward.home);
      expect(stateLabel(s, one), 'arrived at their home');
      expect(sentMarkOf(one), SentMark.arrivedHome);

      p.messenger.sendText(f, 'two');
      async.elapse(settle);
      final two = texts(s).last;
      s.disconnect();
      async.flushMicrotasks();
      node.notice(two.id, NoticeKind.arrived);
      final notes = s.log.where((l) => l.text.startsWith('Notice:')).length;
      s.attach(node.connect());
      async.flushMicrotasks();
      expect(two.arrived, isTrue);
      expect(
        s.log.where((l) => l.text.startsWith('Notice:')).length,
        notes + 1,
      );
      // Read again at the next link: nothing new.
      reconnect(async, s, node);
      expect(
        s.log.where((l) => l.text.startsWith('Notice:')).length,
        notes + 1,
      );
      // Kept across a restart.
      final again = p.again(sodium, () => start.add(async.elapsed));
      async.flushMicrotasks();
      expect(
        again.session.file.outbox.whereType<OutText>().map((o) => o.arrived),
        [true, true],
      );
      again.session.dispose();
    });
  });

  test('a text to where they were: arrived at their node', () {
    run((async, p, node) {
      final s = p.session;
      p.messenger.sendText(friendOf(p, node), 'hi');
      async.elapse(settle);
      final o = texts(s).single;
      final there = OutText(
        o.dst,
        o.payload,
        at: o.at,
        sent: o.sent,
        to: o.to,
        toward: Toward.there,
        body: o.body,
      );
      there.attempts.last.arrived = true;
      expect(stateLabel(s, there), 'arrived at their node');
      expect(sentMarkOf(there), SentMark.arrived);
    });
  });

  // "A not-there notice for the newest attempt of a part not arrived
  // marks it 'Recipient not found' with Send again; for an attempt
  // already sent again it changes nothing shown." "An arrived notice ... earlier
  // attempts included, even one ... named by a not-there notice; that
  // mark stays."
  test('not there: not found, Send again; a late notice of an earlier '
      'attempt; arrived wins and stays', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'away');
      async.elapse(settle);
      final first = texts(s).single;
      expect(mayResend([first]), isFalse);
      node.notice(first.id, NoticeKind.notThere);
      async.flushMicrotasks();
      expect(first.notFound, isTrue);
      expect(stateLabel(s, first), 'recipient not found');
      expect(s.notice!.text, 'Your text did not find Fake friend.');
      expect(sentMarkOf(first), SentMark.notFound);
      expect(mayResend([first]), isTrue);

      p.messenger.sendAgain(f, [first]);
      async.elapse(settle);
      final again = texts(s).single;
      expect((again.attempt, again.sent, again.body), (1, first.sent, 'away'));
      expect(again.state, OutState.taken);
      expect(again.notFound, isFalse);
      expect(headerOf(p, node, again).attempt, 1);

      // A not-there notice for the attempt sent again shows nothing.
      node.notice(first.id, NoticeKind.notThere);
      async.flushMicrotasks();
      expect(sentMarkOf(again), SentMark.taken);
      // An arrived notice for it marks the text arrived, and stays.
      node.notice(first.id, NoticeKind.arrived);
      async.flushMicrotasks();
      expect(sentMarkOf(again), SentMark.arrivedHome);
      node.notice(again.id, NoticeKind.notThere);
      async.flushMicrotasks();
      expect(again.arrived, isTrue);
      expect(sentMarkOf(again), SentMark.arrivedHome);
      expect(mayResend([again]), isFalse);
    });
  });

  // "The app offers it while the highest attempt among the parts is
  // below 7."
  test('Send again is offered up to attempt 7, not after', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'away');
      async.elapse(settle);
      for (var i = 1; i <= maxAttempt; i++) {
        node.notice(texts(s).single.id, NoticeKind.notThere);
        async.flushMicrotasks();
        expect(mayResend(texts(s)), isTrue);
        p.messenger.sendAgain(f, texts(s));
        async.elapse(settle);
        expect(texts(s).single.attempt, i);
      }
      final last = texts(s).single;
      node.notice(last.id, NoticeKind.notThere);
      async.flushMicrotasks();
      expect(last.notFound, isTrue);
      expect(mayResend([last]), isFalse);
      p.messenger.sendAgain(f, [last]);
      async.elapse(settle);
      expect(texts(s).single, same(last));
      expect(last.attempts.map((a) => a.number), [0, 1, 2, 3, 4, 5, 6, 7]);
    });
  });

  // "A text in parts ... two checks once every part has an arrived
  // notice; '2 of 3 arrived' while only some have; 'Recipient not found' when a
  // not-there notice names the newest attempt of a part and not every
  // part has arrived."
  test('a text in parts: how many arrived, not found, and arrived once '
      'every part has', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      p.messenger.sendText(f, List.filled(90, 'word').join(' '));
      async.elapse(settle);
      final parts = texts(s);
      expect(parts, hasLength(3));
      node.notice(parts[0].id, NoticeKind.arrived);
      async.flushMicrotasks();
      expect(textLabel(s, parts), '1 of 3 arrived');
      node.notice(parts[2].id, NoticeKind.notThere);
      async.flushMicrotasks();
      expect(
        textLabel(s, parts),
        '1 of 3 arrived, part 3: recipient not found',
      );
      expect(mayResend(parts), isTrue);
      p.messenger.sendAgain(f, parts);
      async.elapse(settle);
      final now = texts(s);
      // Parts 2 and 3, not arrived, go again together at attempt 1.
      expect(now[0], same(parts[0]));
      expect(now.map((o) => o.attempt), [0, 1, 1]);
      for (final o in now) {
        node.notice(o.id, NoticeKind.arrived);
      }
      async.flushMicrotasks();
      expect(partsAgree(now), isTrue);
      expect(textLabel(s, now), 'arrived at their home');
    });
  });

  // "A part sent again carries the address by the rule above where its
  // words leave the 13 bytes free ... It never counts as having told the
  // address, as its `sent` is old."
  test('a text sent again carries the address where it fits, and never '
      'counts as telling it', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'away');
      async.elapse(settle);
      final first = texts(s).single;
      final told = friendOf(p, node).sentMine;
      p.me.setNodeAddress(elsewhere);
      async.flushMicrotasks();
      node.notice(first.id, NoticeKind.notThere);
      async.flushMicrotasks();
      p.messenger.sendAgain(f, [first]);
      async.elapse(settle);
      final again = texts(s).single;
      expect(headerOf(p, node, again).address.toString(), elsewhere.toString());
      expect(friendOf(p, node).sentMine, told);
    });
  });

  test('a full part sent again carries no address', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      // Told already, so the parts carry no address and fill the room.
      p.contacts.put(f.copyWith(knowsMine: p.me.nodeAddress.toString()));
      async.flushMicrotasks();
      p.messenger.sendText(
        friendOf(p, node),
        List.filled(90, 'x' * 9).join(' '),
      );
      async.elapse(settle);
      final full = texts(s)[0];
      expect(headerOf(p, node, full).address, isNull);
      p.me.setNodeAddress(elsewhere);
      async.flushMicrotasks();
      node.notice(full.id, NoticeKind.notThere);
      async.flushMicrotasks();
      final parts = texts(s);
      p.messenger.sendAgain(f, parts);
      async.elapse(settle);
      final again = texts(s)[0];
      expect(again.attempt, 1);
      expect(headerOf(p, node, again).address, isNull);
      // The last part, shorter, has the room.
      expect(
        headerOf(p, node, texts(s).last).address.toString(),
        elsewhere.toString(),
      );
    });
  });

  // "A first message sent again whose card as it is now does not fit
  // carries no address in its header and its card less the node it names,
  // only where the card has a home, ... then with its name shortened ..."
  test('a first message sent again fits though the card has grown', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      // Not heard from yet: a message to them carries the card.
      p.contacts.put(Contact(f.card, '', place: f.place, placeAt: f.placeAt));
      async.flushMicrotasks();
      final stranger = friendOf(p, node);
      expect(stranger.hasMine, isFalse);
      p.messenger.sendText(stranger, List.filled(90, 'x' * 9).join(' '));
      async.elapse(settle);
      final full = texts(s)[0];
      // The card grows by a home and a longer name.
      p.me.setHome(elsewhere);
      p.me.setName('N' * PersonCard.maxName);
      async.flushMicrotasks();
      final grown =
          introOverhead +
          writePlain(Header(true, full.sent, attempt: 1), [
            CardRecord(p.me.card.encode()),
            TextRecord(full.body, 1, full.of),
          ]).length;
      expect(grown, greaterThan(maxAppPayload));
      node.notice(full.id, NoticeKind.notThere);
      async.flushMicrotasks();
      p.messenger.sendAgain(stranger, texts(s));
      async.elapse(settle);
      final again = texts(s)[0];
      expect((again.attempt, again.body), (1, full.body));
      final (h, rs) = readPlain(openIntro(sodium, node.friend, again.payload));
      expect((h.attempt, h.address), (1, null));
      final card = PersonCard.decode((rs.first as CardRecord).card);
      expect(card.home.toString(), elsewhere.toString());
      expect(card.now, isNull);
      expect(card.name, isNotEmpty);
      expect('N' * PersonCard.maxName, startsWith(card.name));
    });
  });

  // "... less the node it names, only where the card has a home, so that
  // the card always holds an address, then with its name shortened, in
  // whole characters, as far as it must ..."
  test('a first message sent again keeps the only address on the card, '
      'its name shortened', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      p.contacts.put(Contact(f.card, '', place: f.place, placeAt: f.placeAt));
      p.me.setName('Ann');
      async.flushMicrotasks();
      final stranger = friendOf(p, node);
      expect(p.me.card.home, isNull);
      expect(p.me.card.now, isNotNull);
      p.messenger.sendText(stranger, List.filled(90, 'x' * 9).join(' '));
      async.elapse(settle);
      final full = texts(s)[0];
      // The card grows by a longer name.
      p.me.setName('N' * PersonCard.maxName);
      async.flushMicrotasks();
      node.notice(full.id, NoticeKind.notThere);
      async.flushMicrotasks();
      p.messenger.sendAgain(stranger, texts(s));
      async.elapse(settle);
      final again = texts(s)[0];
      expect((again.attempt, again.body), (1, full.body));
      final (h, rs) = readPlain(openIntro(sodium, node.friend, again.payload));
      expect(h.address, isNull);
      final card = PersonCard.decode((rs.first as CardRecord).card);
      expect(card.now.toString(), p.me.card.now.toString());
      expect(card.name, isNotEmpty);
      expect(card.name.length, lessThan(PersonCard.maxName));
      expect('N' * PersonCard.maxName, startsWith(card.name));
    });
  });

  // "A receiver never lets the card of a first message sent again replace
  // the name it holds with a shorter one."
  test('a card sent again never shortens the name held', () {
    run((async, p, node) {
      final them = Keys.fromSeed(sodium, List.generate(seedLen, (i) => 7 + i));
      InboxMessage intro(int id, int attempt, String name) => InboxMessage(
        id,
        sealIntro(
          sodium,
          p.me.identity,
          0,
          writePlain(
            Header(
              greater(them.identity, p.me.identity),
              7000,
              attempt: attempt,
            ),
            [
              CardRecord(
                PersonCard(them.identity, elsewhere, 0, name).encode(),
              ),
              TextRecord('hello $attempt'),
            ],
          ),
        ),
      );
      p.messenger.receive(intro(911, 0, 'Their full name'));
      async.flushMicrotasks();
      final key = hex(them.identity);
      expect(p.contacts.byKey(key)!.card.name, 'Their full name');
      p.messenger.receive(intro(912, 1, 'The'));
      async.flushMicrotasks();
      expect(p.contacts.byKey(key)!.card.name, 'Their full name');
      p.messenger.receive(intro(913, 1, ''));
      async.flushMicrotasks();
      expect(p.contacts.byKey(key)!.card.name, 'Their full name');
    });
  });

  // "A receiver shows a text or part once: a later one with the same
  // sender, `sent` and record ... whatever its attempt, is taken and
  // neither shown nor told of."
  test('a text sent again is shown once', () {
    run((async, p, node) {
      final s = p.session;
      final pair = SivKeys.pair(
        sodium,
        p.me.identity,
        node.friend.pair.secretKey,
      );
      InboxMessage boxed(int id, int attempt, String words) => InboxMessage(
        id,
        sealBox(
          pair,
          0,
          writePlain(
            Header(
              greater(node.friend.identity, p.me.identity),
              5000,
              attempt: attempt,
            ),
            [TextRecord(words)],
          ),
        ),
      );
      final before = s.file.received.length;
      p.messenger.receive(boxed(901, 0, 'are you there?'));
      async.flushMicrotasks();
      expect(s.file.received.length, before + 1);
      p.messenger.receive(boxed(902, 1, 'are you there?'));
      async.flushMicrotasks();
      expect(s.file.received.length, before + 1);
      expect(
        s.log.any((l) => l.text.contains('a text shown already, attempt 1')),
        isTrue,
      );
      // Other words at the same `sent` are another text.
      p.messenger.receive(boxed(903, 1, 'hello?'));
      async.flushMicrotasks();
      expect(s.file.received.length, before + 2);
    });
  });

  // "The app does not write to a contact whose card says an older version,
  // and says so in the conversation, until a card of theirs says 3 or
  // newer."
  test('a contact whose card reads an older payload version is not written '
      'to', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      p.contacts.put(f.copyWith(card: f.card.reading(formatVersion - 1)));
      async.flushMicrotasks();
      final old = friendOf(p, node);
      expect(old.readsOurs, isFalse);
      expect(p.messenger.canSendCard(old), isFalse);
      final before = s.file.outbox.length;
      Object? said;
      p.messenger.sendText(old, 'hi').catchError((Object e) => said = e);
      async.flushMicrotasks();
      expect(said, isA<BadPayload>());
      expect('$said', contains('their app is too old to read it'));
      expect(s.file.outbox.length, before);
      // A card of theirs that says 3 lets the app write again.
      p.contacts.put(old.copyWith(card: old.card.reading(formatVersion)));
      async.flushMicrotasks();
      p.messenger.sendText(friendOf(p, node), 'hi');
      async.flushMicrotasks();
      expect(s.file.outbox.length, before + 1);
    });
  });
}
