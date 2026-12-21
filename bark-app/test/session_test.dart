// The app's side of the link against the fake node: the queue, the
// inbox, given back and a node of a newer link version used; and what is sealed and
// opened on top of them: texts, reactions, first messages and
// the mailbox's replies; and the node paired with, and whether the person
// stopped looking for it, kept across a restart.

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:bark_app/app_layer.dart';
import 'package:bark_app/card.dart';
import 'package:bark_app/contacts.dart';
import 'package:bark_app/conversations.dart';
import 'package:bark_app/emojis.dart';
import 'package:bark_app/l10n.dart';

import 'fake_ble.dart' show OtherNode;
import 'fake_node.dart';

import 'package:bark_app/link.dart';
import 'package:bark_app/me.dart';
import 'package:bark_app/messenger.dart';
import 'package:bark_app/node_admin.dart';
import 'package:bark_app/node_link.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/received.dart';
import 'package:bark_app/receiving.dart';
import 'package:bark_app/sending.dart';
import 'package:bark_app/session.dart';
import 'package:bark_app/ui/connection_line.dart';
import 'package:bark_app/ui/time_words.dart';
import 'package:bark_app/store.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';

/// A node whose Node says it serves this app though Recipient's check
/// finds it does not.
class LateRefusal extends FakeNode {
  LateRefusal({required super.now, required super.sodium, required super.app});
  @override
  Future<NodeInfo> readNode() async => NodeInfo(FakeNode.id, 1, room: 7);
}

/// A store whose writes wait while [gate] is set, throw while [fail] is,
/// and are shown to [onWrite] first.
class GateStore extends MemoryStore {
  Completer<void>? gate;
  bool fail = false;
  void Function(String)? onWrite;

  Future<void> _wait(String t) async {
    onWrite?.call(t);
    if (fail) throw const FileSystemException('full');
    final g = gate;
    if (g != null) await g.future;
  }

  @override
  Future<void> write(String t) async {
    await _wait(t);
    await super.write(t);
  }

  @override
  Future<void> append(String t) async {
    await _wait(t);
    await super.append(t);
  }
}

/// One phone: its person, contacts, session and messenger, with stores
/// that outlive it for the restart tests.
class Phone {
  final MemoryStore meStore, contactStore, sessionStore;
  late final Me me;
  late final Contacts contacts;
  late final Session session;
  late final Messenger messenger;

  Phone(
    Sodium s,
    DateTime Function() now, {
    MemoryStore? meStore,
    MemoryStore? contactStore,
    MemoryStore? sessionStore,
  }) : meStore = meStore ?? MemoryStore(),
       contactStore = contactStore ?? MemoryStore(),
       sessionStore = sessionStore ?? MemoryStore() {
    me = Me(this.meStore, s, now);
    contacts = Contacts(this.contactStore);
    session = Session(store: this.sessionStore, now: now);
    messenger = Messenger(s, me, contacts, session, now);
    me.load();
    contacts.load();
    session.load();
  }

  Phone again(Sodium s, DateTime Function() now) => Phone(
    s,
    now,
    meStore: meStore,
    contactStore: contactStore,
    sessionStore: sessionStore,
  );
}

void main() {
  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());
  final start = DateTime.utc(2026, 11, 5);
  final elsewhere = Address(Position.fromDegrees(50.0, 30.0), [
    1,
    2,
    3,
    4,
    5,
    6,
  ]);

  void run(
    void Function(FakeAsync, Phone, FakeNode) body, {
    MemoryStore? meStore,
    MemoryStore? contactStore,
  }) {
    fakeAsync((async) {
      DateTime now() => start.add(async.elapsed);
      final p = Phone(
        sodium,
        now,
        meStore: meStore,
        contactStore: contactStore,
      );
      async.flushMicrotasks();
      final node = FakeNode(now: now, sodium: sodium, app: p.me.identity);
      p.session.attach(node.connect());
      async.flushMicrotasks();
      // As the app model does: the card carries the node's address.
      p.me.setNodeAddress(p.session.address!);
      async.flushMicrotasks();
      body(async, p, node);
      node.dispose();
      p.session.dispose();
    });
  }

  Contact friendOf(Phone p, FakeNode node) =>
      p.contacts.byKey(hex(node.friend.identity))!;

  /// The box key between the phone and the fake friend.
  SivKeys friendPair(Phone p, FakeNode node) =>
      SivKeys.pair(sodium, p.me.identity, node.friend.pair.secretKey);

  /// A boxed message from the fake friend to the phone.
  Uint8List fromFriend(
    FakeNode node,
    Phone p,
    int sent,
    List<Record> rs, [
    Address? from,
  ]) => sealBox(
    friendPair(p, node),
    0,
    writePlain(
      Header(greater(node.friend.identity, p.me.identity), sent, address: from),
      rs,
    ),
  );

  test('the node\'s health in words: starting up, then the nodes it hears', () {
    run((async, p, node) {
      expect(health(p.session), startsWith('Starting up, '));
      async.elapse(FakeNode.firstRotation);
      expect(health(p.session), 'Hears ${FakeNode.relaysHeard} nodes');
    });
  });

  test('a node that hears none says texts wait on the phone only while '
      'it takes none', () {
    run((async, p, node) {
      async.elapse(FakeNode.firstRotation);
      node.anchorSilent();
      async.flushMicrotasks();
      expect(p.session.status!.ready, isTrue);
      expect(health(p.session), 'Hears no other node right now');
      node.loseNeighbours();
      async.flushMicrotasks();
      expect(p.session.status!.ready, isFalse);
      expect(health(p.session), 'Hears no other node: texts wait on the phone');
    });
  });

  test('a node in anchorless mode says no relay is in reach, and that '
      'texts wait on the phone only while it takes none', () {
    run((async, p, node) {
      async.elapse(FakeNode.firstRotation);
      node
        ..sleepy = true
        ..anchorless = true
        ..changed();
      async.flushMicrotasks();
      expect(health(p.session), 'No relay in reach');
      node.loseNeighbours();
      async.flushMicrotasks();
      expect(health(p.session), 'No relay in reach: texts wait on the phone');
      node
        ..anchorless = false
        ..hearNeighbour();
      async.flushMicrotasks();
      expect(health(p.session), 'Hears 1 node');
    });
  });

  test('a node with no place and no anchor says it needs one to send; '
      'not one that takes messages', () {
    const noPlace =
        'No place yet: this node needs a GPS fix or a map point before it '
        'can send.';
    run((async, p, node) {
      async.elapse(FakeNode.firstRotation);
      // A relay with no place.
      node
        ..fixed = false
        ..changed();
      async.flushMicrotasks();
      expect(p.session.status!.ready, isFalse);
      expect(p.session.status!.address, isNull);
      expect(health(p.session), noPlace);
      // A sleepy node in anchorless mode with no place.
      node
        ..sleepy = true
        ..anchorless = true
        ..changed();
      async.flushMicrotasks();
      expect(health(p.session), noPlace);
      // Sleepy with an anchor, not yet told where it is: no address, but
      // it takes messages.
      node
        ..anchorless = false
        ..anchorKnown = false
        ..changed();
      async.flushMicrotasks();
      expect(p.session.status!.address, isNull);
      expect(p.session.status!.ready, isTrue);
      expect(health(p.session), isNot(noPlace));
      // Told: its anchor's position is its address.
      node
        ..anchorKnown = true
        ..changed();
      async.flushMicrotasks();
      expect(p.session.status!.address, isNotNull);
      expect(health(p.session), isNot(noPlace));
    });
  });

  test('attach drains the inbox: two first messages from the fake friend', () {
    run((async, p, node) {
      final s = p.session;
      expect(s.connected, isTrue);
      expect(s.status!.ready, isTrue);
      expect(s.status!.booting, isTrue);
      expect(s.status!.inbox, 0);
      expect(s.file.received.map((r) => r.text), [
        'Hello from the fake node.',
        'A second message, waiting in the inbox.',
      ]);
      final f = friendOf(p, node);
      expect(f.name, 'Fake friend');
      expect(f.verified, isFalse);
      expect(f.cameByMessage, isTrue);
      expect(f.unverified, isTrue);
      expect(s.file.received.map((r) => r.from), [f.key, f.key]);
      final kept = Session(store: p.sessionStore, now: () => start)..load();
      async.flushMicrotasks();
      expect(kept.file.received.map((r) => r.from), [f.key, f.key]);
      expect(s.address.toString(), '${Address(FakeNode.gps, FakeNode.id)}');
    });
  });

  test('attach gives the node the phone\'s clock', () {
    run((async, p, node) {
      final t = p.session.admin.nodeTime!;
      expect(t.source, TimeSource.phone);
      expect(t.utcS, start.millisecondsSinceEpoch ~/ 1000);
      expect(t.offsetMin, start.timeZoneOffset.inMinutes);
      expect(describeTime(t), startsWith('2026-11-05T00:00:00.000Z'));
    });
  });

  test('the first rotation counts down here', () {
    run((async, p, node) {
      final s = p.session;
      expect(s.bootLeftS, 195);
      async.elapse(const Duration(seconds: 100));
      expect(s.bootLeftS, inInclusiveRange(95, 96));
      async.elapse(const Duration(seconds: 100));
      expect(s.status!.booting, isFalse);
      expect(s.status!.relays, FakeNode.relaysHeard);
    });
  });

  test('the queue: taken, given back, not ready, offered again', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      for (final t in ['a', 'b', 'c', 'd']) {
        p.messenger.sendText(f, t);
        async.flushMicrotasks();
      }
      async.elapse(const Duration(seconds: 1));
      final [a, b, c, d] = s.file.outbox;
      expect(a.state, OutState.taken);
      expect(b.state, OutState.taken);
      expect(c.state, OutState.givenBack);
      expect(s.sending.waitLeftS(c), 26);
      expect(d.state, OutState.queued);
      expect(s.status!.ready, isFalse);

      // Its wait over, the app sends it again by itself.
      async.elapse(const Duration(seconds: 26));
      expect(
        s.log.map((l) => l.text),
        contains('Send ${msgIdHex(c.id)}: its wait is over, sent again'),
      );
      expect(c.state, isNot(OutState.givenBack));

      // Given back again or not, every text arrives in the end.
      async.elapse(const Duration(minutes: 3));
      expect(
        s.file.received
            .map((r) => r.text)
            .where((t) => t.startsWith('Echo'))
            .toSet(),
        {'Echo: a', 'Echo: b', 'Echo: c', 'Echo: d'},
      );
      // Its echo was boxed: only the fake friend could make it.
      expect(friendOf(p, node).verified, isTrue);
    });
  });

  test('a Send not taken in time stays queued, is written again and '
      'taken, and nothing is shown refused', () {
    run((async, p, node) {
      final s = p.session;
      node
        ..busyEvery = 0
        ..lateSends = 2;
      p.messenger.sendText(friendOf(p, node), 'a');
      async.elapse(const Duration(seconds: 1));
      final a = s.file.outbox.single;
      expect(node.lateSends, 0);
      expect(a.state, OutState.taken);
      expect(a.error, isNull);
      expect(node.writesOf[a.id], greaterThanOrEqualTo(3));
      expect(s.notice, isNull);
      async.elapse(FakeNode.echoAfter * 2);
      expect(s.file.received.map((r) => r.text), contains('Echo: a'));
    });
  });

  test('a text to someone who has written is boxed from the first', () {
    run((async, p, node) {
      // The fake friend's first messages show they hold the person's card.
      final f = friendOf(p, node);
      expect(f.verified, isFalse);
      expect(f.hasMine, isTrue);
      p.messenger.sendText(f, 'first');
      async.elapse(FakeNode.echoAfter + const Duration(seconds: 1));
      p.messenger.sendText(friendOf(p, node), 'second');
      async.flushMicrotasks();
      final [first, second] = p.session.file.outbox;
      expect(formOf(first.payload), Form.boxed);
      expect(formOf(second.payload), Form.boxed);
      expect(second.sent, greaterThan(first.sent));
      // The first names the node the person writes from; the echo answered
      // it, so the second does not.
      final (h1, _) = readPlain(openBox(friendPair(p, node), first.payload));
      expect(h1.address.toString(), p.me.nodeAddress.toString());
      final (h2, _) = readPlain(openBox(friendPair(p, node), second.payload));
      expect(h2.address, isNull);
      expect(h2.greater, greater(p.me.identity, node.friend.identity));
    });
  });

  test('the header names the node written from, not the home on the card', () {
    run((async, p, node) {
      p.messenger.sendText(friendOf(p, node), 'first');
      async.elapse(FakeNode.echoAfter + const Duration(seconds: 1));
      final home = Address(Position.fromDegrees(50.5, 30.5), List.filled(6, 9));
      p.me.setHome(home);
      p.me.setNodeAddress(elsewhere);
      async.flushMicrotasks();
      expect(p.me.card.home.toString(), home.toString());
      p.messenger.sendText(friendOf(p, node), 'moved');
      async.flushMicrotasks();
      final (h, _) = readPlain(
        openBox(friendPair(p, node), p.session.file.outbox.last.payload),
      );
      expect(h.address.toString(), elsewhere.toString());
      // Until it is answered, it is named again.
      p.messenger.sendText(friendOf(p, node), 'again');
      async.flushMicrotasks();
      final (h2, _) = readPlain(
        openBox(friendPair(p, node), p.session.file.outbox.last.payload),
      );
      expect(h2.address.toString(), elsewhere.toString());
    });
  });

  test(
    'a contact\'s two addresses are kept apart, the newest message wins',
    () {
      run((async, p, node) {
        final card = friendOf(p, node).card.home.toString();
        final there = Address(Position.fromDegrees(50.3, 30.4), [
          7,
          7,
          7,
          7,
          7,
          7,
        ]);
        final s0 = sentOf(start.add(async.elapsed)) + 10;
        void from(int sent, Address? a) {
          p.messenger.receive(
            InboxMessage(
              sent,
              fromFriend(node, p, sent, [const TextRecord('x')], a),
            ),
          );
          async.flushMicrotasks();
        }

        from(s0, there);
        var f = friendOf(p, node);
        expect(f.card.home.toString(), card);
        expect(f.place.toString(), there.toString());
        expect(f.heardSent, s0);
        // Without an address: unchanged, and heard later.
        from(s0 + 5, null);
        f = friendOf(p, node);
        expect(f.place.toString(), there.toString());
        expect(f.heardSent, s0 + 5);
        // An older message, as out of a mailbox, changes nothing.
        from(s0 + 1, elsewhere);
        f = friendOf(p, node);
        expect(f.place.toString(), there.toString());
        expect(f.heardSent, s0 + 5);
        expect(f.card.home.toString(), card);
      });
    },
  );

  test('the fake friend: a reply goes where they were, then to their home', () {
    run((async, p, node) {
      var f = friendOf(p, node);
      expect(f.card.home.toString(), FakeNode.friendHome.toString());
      final first = f.place.toString();
      expect(first, isNot(FakeNode.friendHome.toString()));
      expect(f.toward(start.add(async.elapsed)), Toward.there);

      p.messenger.sendText(f, 'hi');
      async.flushMicrotasks();
      final o = p.session.file.outbox.last as OutText;
      expect(o.toward, Toward.there);
      expect(o.dst.toString(), first);
      // The echo comes from a node that has moved on.
      async.elapse(FakeNode.echoAfter + const Duration(seconds: 1));
      f = friendOf(p, node);
      expect(f.place.toString(), isNot(first));
      expect(f.place.toString(), node.friendAway.toString());

      async.elapse(Contact.fresh);
      f = friendOf(p, node);
      expect(f.toward(start.add(async.elapsed)), Toward.home);
      p.messenger.sendText(f, 'home');
      async.flushMicrotasks();
      expect(
        p.session.file.outbox.last.dst.toString(),
        FakeNode.friendHome.toString(),
      );
    });
  });

  test('a contact is heard at its sent, or on arrival if that is ahead', () {
    run((async, p, node) {
      async.elapse(const Duration(hours: 1));
      final now = start.add(async.elapsed);
      // Written ten minutes ago, fetched only now.
      final past = sentOf(now) - 600;
      p.messenger.receive(
        InboxMessage(1, fromFriend(node, p, past, [const TextRecord('a')])),
      );
      async.flushMicrotasks();
      expect(friendOf(p, node).heardAt, timeOfSent(past));
      // Their clock is a minute ahead of this phone's.
      p.messenger.receive(
        InboxMessage(
          2,
          fromFriend(node, p, sentOf(now) + 60, [const TextRecord('b')]),
        ),
      );
      async.flushMicrotasks();
      expect(friendOf(p, node).heardAt, now);
    });
  });

  test('a reaction shows on the text it names, and one is sent', () {
    run((async, p, node) {
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'a');
      async.elapse(const Duration(seconds: 6));
      final a = p.session.file.outbox.single as OutText;
      expect(a.reaction, isNull);
      final heart = fromFriend(node, p, 99, [ReactionRecord(a.sent, '❤️')]);
      p.messenger.receive(InboxMessage(1, heart));
      async.flushMicrotasks();
      expect(a.reaction, '❤️');
      // An older one coming late does not replace it; a newer one does.
      final older = fromFriend(node, p, 98, [ReactionRecord(a.sent, '😂')]);
      p.messenger.receive(InboxMessage(2, older));
      async.flushMicrotasks();
      expect(a.reaction, '❤️');
      final newer = fromFriend(node, p, 100, [ReactionRecord(a.sent, '🦔')]);
      p.messenger.receive(InboxMessage(3, newer));
      async.flushMicrotasks();
      expect(a.reaction, '🦔');

      final echo = p.session.file.received.last;
      p.messenger.react(echo, '😮');
      async.elapse(const Duration(seconds: 1));
      expect(echo.reaction, '😮');
      final sent = p.session.file.outbox.last;
      expect(sent, isA<OutReaction>());
      expect(formOf(sent.payload), Form.boxed);
      // A second press replaces it, and goes again.
      p.messenger.react(echo, '🇺🇦');
      async.elapse(const Duration(seconds: 1));
      expect(echo.reaction, '🇺🇦');
      expect(p.session.file.outbox.whereType<OutReaction>().length, 2);
      // More than one character is refused, and nothing changes.
      expect(p.messenger.react(echo, '👍👍'), throwsA(isA<BadPayload>()));
      async.elapse(const Duration(seconds: 1));
      expect(echo.reaction, '🇺🇦');
      expect(p.session.file.reactionsUsed, {'😮': 1, '🇺🇦': 1});
    });
  });

  test('a fetch\'s wait counts from when the node took it, and ends by '
      'the clock, which the session tells', () {
    fakeAsync((async) {
      DateTime now() => start.add(async.elapsed);
      final p = Phone(sodium, now);
      async.flushMicrotasks();
      final s = p.session;
      final f = OutFetch(elsewhere, Uint8List(8), at: now(), sent: 1);
      s.sending.queue(f);
      async.flushMicrotasks();
      // No node yet: it waits to go, with no wait for an answer counting.
      async.elapse(Sending.fetchAnswerWait * 2);
      expect(s.sending.fetchWaiting, f);
      expect(s.sending.fetchWaitLeftS(f), isNull);
      final node = FakeNode(now: now, sodium: sodium, app: p.me.identity);
      s.attach(node.connect());
      async.elapse(const Duration(seconds: 1));
      expect(f.state, OutState.taken);
      expect(s.sending.fetchWaiting, f);
      var told = 0;
      s.addListener(() => told++);
      async.elapse(Sending.fetchAnswerWait - const Duration(seconds: 2));
      expect(s.sending.fetchWaiting, f);
      async.elapse(const Duration(seconds: 2));
      expect(told, greaterThan(0));
      expect(s.sending.fetchWaiting, isNull);
      node.dispose();
      s.dispose();
    });
  });

  test('a reaction to a contact with no address now is refused, said why', () {
    fakeAsync((async) {
      DateTime now() => start.add(async.elapsed);
      final p = Phone(sodium, now);
      async.flushMicrotasks();
      final bo = Contact(PersonCard(List.filled(32, 5), null, 0, 'Bo'), 'Bo');
      p.contacts.put(bo);
      async.flushMicrotasks();
      final r = Received(1, [1], now(), from: bo.key, sent: 5, body: 'hi');
      Object? e;
      p.messenger.react(r, '👍').catchError((Object x) => e = x);
      async.flushMicrotasks();
      expect(e, isA<BadPayload>());
      expect((e! as BadPayload).words(english), english.sendNoAddress('Bo'));
      expect(p.session.file.outbox, isEmpty);
    });
  });

  test('me.json without the rounds\' home reads, as it is written only '
      'once there is one; one without places does not', () {
    final j = MeState(Uint8List(32), rounds: const [7]).toJson();
    expect(j.containsKey('roundsAt'), isFalse);
    expect(MeState.fromJson(j).places, [0]);
    expect(
      () => MeState.fromJson(j..remove('places')),
      throwsA(isA<TypeError>()),
    );
  });

  test('a me.json of another version is set aside, and a new identity '
      'made', () async {
    final store = MemoryStore('me.json');
    final first = Me(store, sodium, () => start);
    await first.load();
    final j = store.state!..['version'] = Me.version + 1;
    final old = jsonEncode(j);
    store.text = old;
    final again = Me(store, sodium, () => start);
    await again.load();
    expect(store.aside, {'me.json.old-${Me.version + 1}': old});
    expect(again.key, isNot(first.key));
  });

  test('the screens\' second ticks only while shown and in front', () {
    fakeAsync((async) {
      var ticks = 0;
      void tick() => ticks++;
      async.elapse(const Duration(seconds: 3));
      expect(async.periodicTimerCount, 0);
      Seconds.instance.addListener(tick);
      async.elapse(const Duration(seconds: 3));
      expect(ticks, 3);
      Seconds.instance.front = false;
      async.elapse(const Duration(seconds: 3));
      expect(ticks, 3);
      Seconds.instance.front = true;
      async.elapse(const Duration(seconds: 1));
      expect(ticks, 4);
      Seconds.instance.removeListener(tick);
      expect(async.periodicTimerCount, 0);
    });
  });

  test('a log line tells the log\'s listeners alone, and the oldest go', () {
    final s = Session(store: MemoryStore(), now: () => start);
    var session = 0, log = 0;
    s.addListener(() => session++);
    s.log.addListener(() => log++);
    for (var i = 0; i <= EventLog.lines; i++) {
      s.note('line $i');
    }
    expect(session, 0);
    expect(log, EventLog.lines + 1);
    expect(s.log.length, EventLog.lines);
    expect(s.log.first.text, 'line 1');
    expect(s.log.last.text, 'line ${EventLog.lines}');
    s.dispose();
  });

  test('a stored reaction is its emoji', () {
    final out = OutText(
      Address(const Position(0, 0), Uint8List(6)),
      Uint8List(1),
      at: DateTime.utc(2026),
      sent: 1,
      to: 'ab',
      toward: Toward.there,
      body: 'a',
      reaction: '🦔',
    ).toJson();
    expect((Outgoing.fromJson(out) as OutText).reaction, '🦔');
    final r = Received(
      1,
      [],
      DateTime.utc(2026),
      sent: 1,
      body: 'b',
      reaction: '👍',
    ).toJson();
    expect(Received.fromJson(r).reaction, '👍');
  });

  test('the first row of reactions: most used first, the newest of a tie '
      'first, the quick six after; it survives a restart', () async {
    final store = MemoryStore();
    final s = Session(store: store, now: () => DateTime.utc(2026));
    expect(frequentReactions(s.file.reactionsUsed), quickReactions);
    for (final e in ['🦔', '🙏', '🦔', '🇺🇦']) {
      s.file.usedReaction(e);
    }
    expect(frequentReactions(s.file.reactionsUsed), [
      '🦔',
      '🇺🇦',
      '🙏',
      '👍',
      '❤️',
      '😂',
    ]);
    await s.file.save(state: true);
    final again = Session(store: store, now: () => DateTime.utc(2026));
    await again.load();
    expect(
      frequentReactions(again.file.reactionsUsed),
      frequentReactions(s.file.reactionsUsed),
    );
    again.file.usedReaction('🙏');
    expect(frequentReactions(again.file.reactionsUsed).take(3), [
      '🙏',
      '🦔',
      '🇺🇦',
    ]);
  });

  group('long texts', () {
    /// The records of a payload from the phone to the fake friend.
    (Header, List<Record>) opened(Phone p, FakeNode node, Uint8List payload) =>
        readPlain(switch (formOf(payload)) {
          Form.introduction => openIntro(sodium, node.friend, payload),
          _ => openBox(friendPair(p, node), payload),
        });

    test('go as parts of consecutive sent, queued in order', () {
      run((async, p, node) {
        final f = friendOf(p, node);
        final text = List.filled(60, 'word').join(' ');
        final parts = p.messenger.partsOf(f, text);
        expect(parts.length, greaterThan(1));
        p.messenger.sendText(f, text);
        async.flushMicrotasks();
        final out = p.session.file.outbox.cast<OutText>();
        expect(out.length, parts.length);
        final n = parts.length;
        for (final (i, o) in out.indexed) {
          expect((o.part, o.of, o.sent), (i + 1, n, out.first.sent + i));
          final (h, rs) = opened(p, node, o.payload);
          expect(h.sent, o.sent);
          final t = rs.whereType<TextRecord>().single;
          expect((t.text, t.part, t.of), (parts[i], i + 1, n));
          expect(o.payload.length, lessThanOrEqualTo(maxAppPayload));
        }
        expect(out.map((o) => o.body).join(), text);
        // The next message's sent is past the last part's.
        p.messenger.sendText(f, 'after');
        async.flushMicrotasks();
        expect(p.session.file.outbox.last.sent, out[n - 1].sent + 1);
      });
    });

    test('over 16 parts is refused, and nothing is queued', () {
      run((async, p, node) {
        final f = friendOf(p, node);
        Object? error;
        p.messenger.sendText(f, 'x' * 3000).catchError((e) => error = e);
        async.flushMicrotasks();
        expect(error, isA<BadPayload>());
        expect('$error', contains('16 at most'));
        expect(p.session.file.outbox, isEmpty);
      });
    });

    test('come together in any order; a reaction names the text', () {
      run((async, p, node) {
        void part(int id, int sent, String t, int n) => p.messenger.receive(
          InboxMessage(id, fromFriend(node, p, sent, [TextRecord(t, n, 3)])),
        );
        part(11, 5002, 'three', 3);
        part(12, 5000, 'one ', 1);
        async.flushMicrotasks();
        final s = p.session;
        final last = s.file.received.last;
        expect(s.receiving.partsOf(last).map((r) => r?.body), [
          'one ',
          null,
          'three',
        ]);
        Entry entry() => thread(
          hex(node.friend.identity),
          p.contacts.list,
          s.file.outbox,
          s.file.received,
        ).entries.last;
        expect(entry().text, 'one \npart 2 of 3 not yet here\nthree');
        expect(entry().pieces.map((x) => x.missing), [false, true, false]);

        // One reaction, naming the text by its first part's sent, which
        // has not come.
        p.messenger.react(last, '😂');
        async.flushMicrotasks();
        final sent = s.file.outbox.last;
        expect(sent, isA<OutReaction>());
        final r = opened(p, node, sent.payload).$2.single as ReactionRecord;
        expect((r.sent, r.emoji), (5000, '😂'));
        expect(entry().arrived.map((r) => r.reaction), ['😂', '😂']);

        // The part that comes later shows in the text the reaction is on.
        part(13, 5001, 'two ', 2);
        async.flushMicrotasks();
        expect(entry().text, 'one two three');
        // Its copy, read again, is not kept twice.
        part(14, 5001, 'two ', 2);
        async.flushMicrotasks();
        expect(s.file.received.where((r) => r.sent == 5001).length, 1);
      });
    });

    test('a reaction naming the first part is on the whole text', () {
      run((async, p, node) {
        final f = friendOf(p, node);
        p.messenger.sendText(f, List.filled(60, 'word').join(' '));
        async.flushMicrotasks();
        final out = [...p.session.file.outbox.cast<OutText>()];
        expect(out.length, greaterThan(1));
        void react(int id, int sent, int names, String e) =>
            p.messenger.receive(
              InboxMessage(
                id,
                fromFriend(node, p, sent, [ReactionRecord(names, e)]),
              ),
            );
        // A later part's `sent` names no text.
        react(21, 9000, out.last.sent, '👍');
        async.flushMicrotasks();
        expect(out.map((o) => o.reaction), out.map((_) => null));
        react(22, 9001, out.first.sent, '👍');
        async.flushMicrotasks();
        expect(out.map((o) => o.reaction), out.map((_) => '👍'));
      });
    });
  });

  test('a message of one\'s own sent back does not open as the other\'s', () {
    run((async, p, node) {
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'x');
      async.elapse(const Duration(seconds: 6));
      p.messenger.sendText(friendOf(p, node), 'mine');
      async.flushMicrotasks();
      final mine = p.session.file.outbox.last.payload;
      final before = p.session.file.received.length;
      p.messenger.receive(InboxMessage(2, mine));
      async.flushMicrotasks();
      // It opens, and a rule drops it: not kept, even as one that does
      // not open.
      expect(p.session.file.received.length, before);
    });
  });

  test('a first message naming a verified contact is marked as one', () {
    run((async, p, node) {
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'x');
      async.elapse(const Duration(seconds: 6));
      expect(friendOf(p, node).verified, isTrue);
      final forged = sealIntro(
        sodium,
        p.me.identity,
        0,
        writePlain(Header(greater(node.friend.identity, p.me.identity), 500), [
          CardRecord(node.friendCard.encode()),
          const TextRecord('I am your friend, honest'),
        ]),
      );
      p.messenger.receive(InboxMessage(3, forged));
      async.flushMicrotasks();
      final r = p.session.file.received.last;
      expect(r.body, 'I am your friend, honest');
      expect(r.intro, isTrue);
      expect(friendOf(p, node).verified, isTrue);
    });
  });

  test('the mailbox: a backlog of 70 comes in batches, newest first', () {
    run((async, p, node) {
      final home = Address(Position.fromDegrees(50.5, 30.5), [
        9,
        9,
        9,
        9,
        9,
        9,
      ]);
      p.me.setHome(home);
      // The home's ring holds items 1 to 70, none sent; it answers as
      // its mailbox does, and the replies come in any order: here each
      // round's summary after its items.
      var lastSent = 0;
      var came = Came.none;
      for (final (top, bottom) in [(70, 39), (38, 7), (6, 1)]) {
        p.messenger.fetch(elsewhere);
        async.flushMicrotasks();
        final o = p.session.file.outbox.last as OutFetch;
        expect(o.dst.toString(), home.toString());
        final f = Fetch.open(sodium, p.me.keys.mailbox, home.id, o.payload);
        expect(f.address.toString(), elsewhere.toString());
        // Each a later round, so that the home takes it.
        expect(f.sent, greaterThan(lastSent));
        // It confirms every place of the round before.
        expect(f.came, came);
        lastSent = f.sent;
        came = Came(f.sent, (1 << (top - bottom + 1)) - 1);
        for (var n = bottom; n <= top; n++) {
          final inner = fromFriend(node, p, 1000 + n, [TextRecord('t$n')]);
          final reply = sealItem(
            sodium,
            p.me.keys.mailbox,
            f.recipient,
            f.sent,
            top - n + 1,
            inner,
          );
          p.messenger.receive(InboxMessage(n, reply));
          async.flushMicrotasks();
        }
        expect(o.answered, isTrue);
        final summary = sealSummary(
          sodium,
          p.me.keys.mailbox,
          f.recipient,
          f.sent,
          RoundSummary(top - bottom + 1, bottom - 1),
        );
        p.messenger.receive(InboxMessage(500 + top, summary));
        async.flushMicrotasks();
        expect(o.answered, isTrue);
        expect(p.me.remaining, bottom - 1);
      }
      final got = p.session.file.received.where((r) => r.mailbox).toList();
      expect(got.length, 70);
      // The same item again, read at home after its reply, is not kept
      // twice.
      p.messenger.receive(
        InboxMessage(300, fromFriend(node, p, 1006, [TextRecord('t6')])),
      );
      async.flushMicrotasks();
      expect(p.session.file.received.where((r) => r.body == 't6').length, 1);
      // A reply under another key holds under no round: dropped, as its
      // item comes again.
      final before = p.session.file.received.length;
      final other = Keys.fromSeed(sodium, List.filled(16, 7));
      final stray = sealItem(
        sodium,
        other.mailbox,
        0,
        lastSent,
        4,
        fromFriend(node, p, 2000, [TextRecord('stray')]),
      );
      p.messenger.receive(InboxMessage(200, stray));
      async.flushMicrotasks();
      expect(p.session.file.received.length, before);
    });
  });

  test('the mailbox: what came is confirmed, a payload that does not open '
      'too; an item that comes again is taken once; one kept unopened opens '
      'when its sender\'s card comes', () {
    run((async, p, node) {
      final home = Address(Position.fromDegrees(50.5, 30.5), [
        9,
        9,
        9,
        9,
        9,
        9,
      ]);
      p.me.setHome(home);
      async.flushMicrotasks();
      final stranger = Keys.fromSeed(sodium, List.filled(16, 5));
      final fromStranger = sealBox(
        SivKeys.pair(sodium, p.me.identity, stranger.pair.secretKey),
        0,
        writePlain(Header(greater(stranger.identity, p.me.identity), 77), [
          const TextRecord('hello'),
        ]),
      );
      final known = fromFriend(node, p, 1001, [const TextRecord('t1')]);
      Fetch fetch() {
        p.messenger.fetch(elsewhere);
        async.flushMicrotasks();
        final o = p.session.file.outbox.last as OutFetch;
        return Fetch.open(sodium, p.me.keys.mailbox, home.id, o.payload);
      }

      void reply(Fetch f, int place, Uint8List item, int id) {
        p.messenger.receive(
          InboxMessage(
            id,
            sealItem(
              sodium,
              p.me.keys.mailbox,
              f.recipient,
              f.sent,
              place,
              item,
            ),
          ),
        );
        async.flushMicrotasks();
      }

      List<Received> unopened() =>
          p.session.file.received.where((r) => r.from == null).toList();
      int t1() => p.session.file.received.where((r) => r.body == 't1').length;

      final f1 = fetch();
      expect(f1.came, Came.none);
      reply(f1, 1, fromStranger, 1);
      reply(f1, 2, known, 2);
      expect(t1(), 1);
      expect(unopened().single.mailbox, isTrue);
      // The next fetch confirms both. It is lost, and the one after names
      // the same round, whose items come again: each taken once.
      final f2 = fetch();
      expect(f2.came, Came(f1.sent, 3));
      final f3 = fetch();
      expect(f3.came, Came(f1.sent, 3));
      reply(f3, 1, fromStranger, 3);
      reply(f3, 2, known, 4);
      expect((t1(), unopened().length), (1, 1));
      // Dropped as taken already, they are confirmed again.
      expect(fetch().came, Came(f3.sent, 3));
      // The sender's card comes: the payload kept opens, in its place.
      p.contacts.add(
        PersonCard(stranger.identity, null, 0, 'Stranger'),
        arrived: p.session.now(),
      );
      async.flushMicrotasks();
      expect(unopened(), isEmpty);
      final hello = p.session.file.received.singleWhere(
        (r) => r.body == 'hello',
      );
      expect((hello.from, hello.mailbox), (hex(stranger.identity), true));
      // So it stays when read again.
      final again = p.again(sodium, () => start);
      async.flushMicrotasks();
      expect(again.session.file.received.where((r) => r.from == null), isEmpty);
      expect(again.session.file.taken, p.session.file.taken);
      again.session.dispose();
    });
  });

  /// A first message from someone new, with their card and `text`.
  Uint8List fromStranger(Phone p, String text) {
    final k = Keys.fromSeed(sodium, List.filled(16, 6));
    return sealIntro(
      sodium,
      p.me.identity,
      0,
      writePlain(Header(greater(k.identity, p.me.identity), 77), [
        CardRecord(PersonCard(k.identity, null, 0, 'Stranger').encode()),
        TextRecord(text),
      ]),
    );
  }

  bool hasText(Phone p, String text) =>
      p.session.file.received.any((r) => r.body == text);

  test('a payload whose keeping fails is not taken: its next copy is kept', () {
    final contacts = GateStore()..fail = true;
    run((async, p, node) {
      final intro = fromStranger(p, 'hi');
      final h = takenHash(sodium, intro);
      Object? failed;
      p.messenger
          .receive(InboxMessage(1, intro))
          .catchError((Object e) => failed = e);
      async.flushMicrotasks();
      expect(failed, isA<FileSystemException>());
      expect(p.session.file.taken, isNot(contains(h)));
      expect(p.sessionStore.text, isNot(contains(h)));
      contacts.fail = false;
      p.messenger.receive(InboxMessage(2, intro));
      async.flushMicrotasks();
      expect(hasText(p, 'hi'), isTrue);
      expect(p.sessionStore.text, contains(h));
    }, contactStore: contacts);
  });

  test('a payload\'s hash reaches the disk after it, not with a save made '
      'while it is kept: killed then, its next copy is kept', () {
    final contacts = GateStore()..gate = Completer();
    run((async, p, node) {
      final intro = fromStranger(p, 'hi');
      final h = takenHash(sodium, intro);
      unawaited(p.messenger.receive(InboxMessage(1, intro)));
      async.flushMicrotasks();
      // Its contact waits on the disk; another change is saved meanwhile.
      unawaited(p.session.file.save(state: true));
      async.flushMicrotasks();
      expect(hasText(p, 'hi'), isFalse);
      expect(p.sessionStore.text, isNot(contains(h)));
      // Killed here: the restarted app keeps the copy that comes again.
      final again = Phone(
        sodium,
        () => start,
        meStore: p.meStore,
        sessionStore: p.sessionStore,
      );
      async.flushMicrotasks();
      again.messenger.receive(InboxMessage(1, intro));
      async.flushMicrotasks();
      expect(hasText(again, 'hi'), isTrue);
      again.session.dispose();
      contacts.gate!.complete();
      async.flushMicrotasks();
    }, contactStore: contacts);
  });

  test('an item\'s place is kept after the item and its hash are on disk', () {
    final meStore = GateStore();
    final seen = <String?>[];
    late MemoryStore sessionStore;
    meStore.onWrite = (t) {
      final j = jsonDecode(t) as Map<String, dynamic>;
      final places = (j['places'] as List? ?? const []).cast<int>();
      if (places.any((x) => x != 0)) seen.add(sessionStore.text);
    };
    run((async, p, node) {
      sessionStore = p.sessionStore;
      final home = Address(Position.fromDegrees(50.5, 30.5), [
        9,
        9,
        9,
        9,
        9,
        9,
      ]);
      p.me.setHome(home);
      async.flushMicrotasks();
      p.messenger.fetch(elsewhere);
      async.flushMicrotasks();
      final o = p.session.file.outbox.last as OutFetch;
      final f = Fetch.open(sodium, p.me.keys.mailbox, home.id, o.payload);
      final item = fromFriend(node, p, 1009, [const TextRecord('t9')]);
      p.messenger.receive(
        InboxMessage(
          9,
          sealItem(sodium, p.me.keys.mailbox, f.recipient, f.sent, 1, item),
        ),
      );
      async.flushMicrotasks();
      expect(hasText(p, 't9'), isTrue);
      expect(seen, isNotEmpty);
      expect(seen.first, contains('t9'));
      expect(seen.first, contains(takenHash(sodium, item)));
    }, meStore: meStore);
  });

  // "A receiver shows a text or part once: a later one ... whatever its
  // attempt, is taken and neither shown nor told of, and is not new to
  // the app (Mailbox, When the app fetches)."
  test('a mailbox item repeating a text shown already is not new to the '
      'fetch rules', () {
    run((async, p, node) {
      p.me.setHome(
        Address(Position.fromDegrees(50.5, 30.5), [9, 9, 9, 9, 9, 9]),
      );
      async.flushMicrotasks();
      p.messenger.fetch(elsewhere);
      async.flushMicrotasks();
      final o = p.session.file.outbox.last as OutFetch;
      final f = Fetch.open(sodium, p.me.keys.mailbox, p.me.home!.id, o.payload);
      // What the mailbox's fetch rules are told of each item.
      final fresh = <bool>[];
      p.messenger.itemCame = (_, _, isNew) => fresh.add(isNew);
      Uint8List text(int sent, int attempt, String words) => sealBox(
        friendPair(p, node),
        0,
        writePlain(
          Header(
            greater(node.friend.identity, p.me.identity),
            sent,
            attempt: attempt,
          ),
          [TextRecord(words)],
        ),
      );
      Uint8List item(int place, Uint8List box) =>
          sealItem(sodium, p.me.keys.mailbox, f.recipient, f.sent, place, box);
      p.messenger.receive(InboxMessage(8, text(1010, 0, 'once')));
      async.flushMicrotasks();
      p.messenger.receive(InboxMessage(9, item(1, text(1010, 1, 'once'))));
      async.flushMicrotasks();
      p.messenger.receive(InboxMessage(10, item(2, text(1011, 0, 'new'))));
      async.flushMicrotasks();
      expect(fresh, [false, true]);
      expect(
        p.session.file.received.where((r) => r.body == 'once'),
        hasLength(1),
      );
    });
  });

  test('what does not open is kept, the newest 1 024', () {
    run((async, p, node) {
      final first = p.session.file.received.length;
      for (var i = 0; i <= Receiving.unopenedKept; i++) {
        p.session.receiving.keepUnopened(
          Received(i, [0x20, 0, i & 255, i >> 8], start),
        );
        async.flushMicrotasks();
      }
      List<int> ids(Iterable<Received> rs) => [
        for (final r in rs)
          if (r.from == null) r.id,
      ];
      expect(ids(p.session.file.received), [
        for (var i = 1; i <= Receiving.unopenedKept; i++) i,
      ]);
      expect(p.session.file.received.length - first, Receiving.unopenedKept);
      final again = p.again(sodium, () => start);
      async.flushMicrotasks();
      expect(ids(again.session.file.received), ids(p.session.file.received));
      again.session.dispose();
    });
  });

  test('given back while away is read at the next connect', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      for (final t in ['a', 'b', 'c']) {
        p.messenger.sendText(f, t);
        async.flushMicrotasks();
      }
      async.elapse(const Duration(milliseconds: 400));
      expect(s.file.outbox[2].state, OutState.taken);
      s.disconnect();
      async.elapse(const Duration(seconds: 10));
      expect(s.connected, isFalse);
      s.attach(node.connect());
      async.flushMicrotasks();
      expect(s.file.outbox[2].state, OutState.givenBack);
      expect(s.sending.waitLeftS(s.file.outbox[2]), 16);
    });
  });

  test('the log and the last given back', () {
    run((async, p, node) {
      final s = p.session;
      final f = friendOf(p, node);
      for (final t in ['a', 'b', 'c']) {
        p.messenger.sendText(f, t);
        async.flushMicrotasks();
      }
      async.elapse(const Duration(seconds: 1));
      final c = s.file.outbox[2];
      expect(s.sending.givenBack!.msgId, c.id);
      final lines = s.log.map((l) => l.text).toList();
      expect(lines.first, startsWith('Node: bark-fa4e00000001'));
      expect(lines, contains('Send ${msgIdHex(c.id)}: taken'));
      expect(lines, contains(startsWith('Given back: ${msgIdHex(c.id)}')));
      expect(lines, contains(startsWith('Inbox: confirmed')));
    });
  });

  test('another phone\'s pairing, home and removal reach the list while '
      'linked; a status that changes no phone reads none', () {
    run((async, p, node) {
      final s = p.session;
      var reads = 0;
      node.onPhonesRead = () => reads++;
      List<int> numbers() => [for (final r in s.admin.phones!) r.number];
      expect(numbers(), [1]);
      expect(s.node!.room, maxPhones - 1);

      node.others.add(const PhoneRecord(number: 2, paired: true, name: 'Bo'));
      node.changed();
      async.flushMicrotasks();
      expect(numbers(), [1, 2]);
      expect(s.admin.phones![1].name, 'Bo');
      expect(s.node!.room, maxPhones - 2);
      expect(s.admin.nodeHome!.set, isFalse);

      node.others[0] = const PhoneRecord(
        number: 2,
        paired: true,
        home: true,
        name: 'Bo',
      );
      node.changed();
      async.flushMicrotasks();
      expect(s.admin.phones![1].home, isTrue);
      expect(s.admin.nodeHome!.set, isTrue);

      node.others.clear();
      node.changed();
      async.flushMicrotasks();
      expect(numbers(), [1]);
      expect(s.node!.room, maxPhones - 1);

      reads = 0;
      node.walkTo(Position.fromDegrees(50.46, 30.52));
      async.flushMicrotasks();
      expect(reads, 0);
    });
  });

  test('a change between two pages of the list is read again whole', () {
    run((async, p, node) {
      final s = p.session;
      String name(int n) => String.fromCharCodes(List.filled(nameMax, 64 + n));
      node.others.addAll([
        for (var n = 2; n <= maxPhones; n++)
          PhoneRecord(number: n, paired: true, name: name(n)),
      ]);
      node.changed();
      async.flushMicrotasks();
      List<int> numbers(List<PhoneRecord> rs) => [for (final r in rs) r.number];
      expect(numbers(s.admin.phones!), [1, 2, 3, 4, 5, 6, 7, 8]);

      // Seen by the app: every list it shows.
      final shown = <List<int>>[];
      List<PhoneRecord>? last = s.admin.phones;
      s.addListener(() {
        final rs = s.admin.phones;
        if (rs != null && !identical(rs, last)) shown.add(numbers(rs));
        last = rs;
      });
      // Another phone removes 2 as the app reads the first page, after a
      // change the app is told of: the second page is of the new list.
      var pages = 0;
      node.onPhonesRead = () {
        if (++pages != 1) return;
        node.others.removeAt(0);
        node.changed();
      };
      node.others[6] = PhoneRecord(number: 8, paired: true, name: name(9));
      node.changed();
      async.flushMicrotasks();
      expect(shown, [
        [1, 3, 4, 5, 6, 7, 8],
      ]);
      expect(s.admin.phones!.last.name, name(9));
      expect(pages, greaterThan(2));
    });
  });

  /// Attaches `node`, its link a paired phone's or a `guest`'s; whether the
  /// session took it.
  bool? attached(
    FakeAsync async,
    Session s,
    FakeNode node, {
    bool guest = false,
  }) {
    bool? ok;
    s
        .attach(guest ? node.connectGuest() : node.connect(), guest: guest)
        .then((v) => ok = v);
    async.flushMicrotasks();
    return ok;
  }

  FakeNode fake(int version, {int oldest = linkVersion}) =>
      FakeNode(now: () => start, sodium: sodium, app: List.filled(32, 1))
        ..version = version
        ..oldest = oldest;

  Session session() => Session(store: MemoryStore(), now: () => start)
    ..recipient = ((n) => 7)
    ..name = (() => 'Ann');

  test('a newer node that still serves this app is used, as a paired phone and '
      'as a guest, with no notice', () {
    fakeAsync((async) {
      final s = session();
      final node = fake(linkVersion + 1, oldest: linkVersion);
      expect(attached(async, s, node), isTrue);
      expect(s.connected && !s.guest, isTrue);
      expect(s.nodeNewer, isTrue);
      expect(s.notice, isNull);
      expect(node.pairedName, 'Ann');
      // The owner's values of this app's version are read as on any node.
      expect(s.admin.nodePublic, isTrue);
      expect(s.admin.nodeHome, isNotNull);
      s.disconnect();
      async.flushMicrotasks();
      expect(attached(async, s, node, guest: true), isTrue);
      expect(s.connected && s.guest, isTrue);
      expect(s.notice, isNull);
      expect(s.receiving.guestRead, isTrue);
      node.dispose();
      s.dispose();
    });
  });

  test('a newer node that no longer serves this app: closed, update the '
      'app', () {
    fakeAsync((async) {
      final s = session();
      final node = fake(linkVersion + 2, oldest: linkVersion + 1);
      expect(attached(async, s, node), isFalse);
      expect(s.connected, isFalse);
      expect(s.notice?.text, contains('Update the app'));
      node.dispose();
      s.dispose();
    });
  });

  test('a node of link version 1, from before a guest read its inbox by '
      'ID: closed, update the node', () {
    fakeAsync((async) {
      final s = session();
      final node = fake(1, oldest: 1);
      expect(attached(async, s, node), isFalse);
      expect(attached(async, s, node, guest: true), isFalse);
      expect(s.connected, isFalse);
      expect(
        s.notice?.text,
        'ID FA4E00000001 needs newer firmware. Update the node.',
      );
      expect(s.file.nodes[nodeName(node.nodeId)]!.unserved, isTrue);
      node.dispose();
      s.dispose();
    });
  });

  test('a node the app does not serve, as its version says, refuses the '
      'Recipient write: closed, and told', () {
    fakeAsync((async) {
      final s = session();
      // A node whose Node says it serves this app, but which finds
      // Recipient's versions do not fit, as one of a later rule would.
      final node = LateRefusal(
        now: () => start,
        sodium: sodium,
        app: List.filled(32, 1),
      )..oldest = linkVersion + 1;
      expect(attached(async, s, node), isFalse);
      expect(s.connected, isFalse);
      expect(s.notice?.text, contains('Update'));
      // Passed over by the search, as for a refusal by Node.
      expect(s.file.nodes[nodeName(node.nodeId)]!.unserved, isTrue);
      node.dispose();
      s.dispose();
    });
  });

  test('a node the app does not serve is named in a notice that stays on '
      'another node, until dismissed or that node is linked; its record '
      'says so meanwhile', () {
    fakeAsync((async) {
      final s = session();
      final home = fake(linkVersion);
      final other =
          OtherNode(now: () => start, sodium: sodium, app: List.filled(32, 1))
            ..version = linkVersion + 2
            ..oldest = linkVersion + 1;
      const said = 'ID 0CE400000002 needs a newer app. Update the app.';
      final name = nodeName(OtherNode.otherId);
      expect(attached(async, s, other), isFalse);
      expect(s.notice?.text, said);
      expect(s.file.nodes[name]!.unserved, isTrue);
      // Held for this run alone: an updated app tries afresh.
      s.file.nodes[name]!.paired = true;
      expect(s.file.nodes.toJson().singleWhere((j) => j['name'] == name), {
        'name': name,
        'paired': true,
        'lost': false,
      });
      s.file.nodes[name]!.paired = false;
      // The search takes the phone back to its home.
      expect(attached(async, s, home), isTrue);
      expect(s.notice?.text, said);
      s.dismissNotice();
      expect(s.notice, isNull);
      s.disconnect();
      async.flushMicrotasks();
      expect(attached(async, s, other), isFalse);
      expect(s.notice?.text, said);
      // Updated, the node is linked, and what was said of it goes.
      other
        ..version = linkVersion
        ..oldest = linkVersion;
      expect(attached(async, s, other), isTrue);
      expect(s.notice, isNull);
      expect(s.file.nodes[name]!.unserved, isFalse);
      home.dispose();
      other.dispose();
      s.dispose();
    });
  });

  test('a node older than this app serves: closed, update the node', () {
    fakeAsync((async) {
      final s = session();
      final node = fake(oldestNode - 1);
      expect(attached(async, s, node), isFalse);
      expect(s.connected, isFalse);
      expect(s.notice?.text, contains('Update the node'));
      node.dispose();
      s.dispose();
    });
  });

  test('the identity, contacts, queue and texts survive a restart', () {
    run((async, p, node) {
      p.messenger.sendText(friendOf(p, node), 'kept');
      async.flushMicrotasks();
      final again = p.again(sodium, () => start);
      async.flushMicrotasks();
      expect(again.me.key, p.me.key);
      expect(again.me.lastSent, p.me.lastSent);
      expect(again.contacts.list.single.key, hex(node.friend.identity));
      expect(again.session.file.received.length, 2);
      expect(again.session.file.received.first.from, hex(node.friend.identity));
      expect(again.session.file.outbox.single.text, 'kept');
      expect(
        again.session.file.outbox.single.id,
        p.session.file.outbox.single.id,
      );
    });
  });

  test('pairing with a node keeps the others, each lost apart; all '
      'survive a restart', () {
    run((async, p, node) {
      const a = 'bark-fa4e00000001', b = 'bark-0ce400000002';
      p.session.admin.setPaired(a);
      p.session.admin.setPaired(b);
      p.session.admin.setPaired(a, lost: true);
      async.flushMicrotasks();
      final again = p.again(sodium, () => start);
      async.flushMicrotasks();
      // The one connected last, last.
      expect(again.session.file.nodes.paired.toList(), [b, a]);
      expect(again.session.file.nodes.lost, {a});
    });
  });

  test('the node paired with, its loss and a stop survive a restart', () {
    run((async, p, node) {
      p.session.admin.setPaired('bark-fa4e00000001');
      async.flushMicrotasks();
      var again = p.again(sodium, () => start);
      async.flushMicrotasks();
      expect(again.session.file.nodes.paired, {'bark-fa4e00000001'});
      expect(again.session.file.nodes.lost, isEmpty);
      again.session.admin.setPaired('bark-fa4e00000001', lost: true);
      async.flushMicrotasks();
      again = again.again(sodium, () => start);
      async.flushMicrotasks();
      expect(again.session.file.nodes.lost, contains(nodeName(FakeNode.id)));
      expect(again.session.file.stopped, isFalse);
      again.session.file.setStopped(true);
      async.flushMicrotasks();
      again = again.again(sodium, () => start);
      async.flushMicrotasks();
      expect(again.session.file.stopped, isTrue);
    });
  });

  test('a fetch in flight is still waited for after a restart', () {
    run((async, p, node) {
      p.me.setHome(
        Address(Position.fromDegrees(50.5, 30.5), [9, 9, 9, 9, 9, 9]),
      );
      p.messenger.fetch(elsewhere);
      async.flushMicrotasks();
      final o = p.session.sending.fetchWaiting!;
      final again = p.again(sodium, () => start.add(async.elapsed));
      async.flushMicrotasks();
      expect(again.session.sending.fetchWaiting?.id, o.id);
      // Its answer, nothing new, ends the wait there too.
      again.messenger.receive(
        InboxMessage(
          1,
          sealSummary(
            sodium,
            again.me.keys.mailbox,
            0,
            o.sent,
            const RoundSummary(0, 0),
          ),
        ),
      );
      async.flushMicrotasks();
      expect(again.session.sending.fetchWaiting, isNull);
    });
  });

  test('the fake home answers a fetch with its item, then nothing new', () {
    fakeAsync((async) {
      DateTime now() => start.add(async.elapsed);
      final p = Phone(sodium, now);
      async.flushMicrotasks();
      final node = FakeNode(
        now: now,
        sodium: sodium,
        app: p.me.identity,
        mailbox: p.me.keys.mailbox,
      );
      p.session.attach(node.connect());
      async.flushMicrotasks();
      p.me.setHome(
        Address(Position.fromDegrees(50.5, 30.5), [9, 9, 9, 9, 9, 9]),
      );
      // From this node, so that the replies carry the person's tag here.
      final here = Address(elsewhere.pos, FakeNode.id);
      for (var i = 0; i < 2; i++) {
        p.messenger.fetch(here);
        async.elapse(FakeNode.fetchAnswerAfter + FakeNode.handOver);
        expect(p.session.sending.fetchWaiting, isNull);
        expect(p.me.remaining, 0);
      }
      expect(
        p.session.file.received
            .where((r) => r.mailbox || r.body != null)
            .map((r) => r.body),
        contains('Left at your home node while you were away.'),
      );
      node.dispose();
      p.session.dispose();
    });
  });

  test('sent numbers rise even when the clock goes back', () {
    fakeAsync((async) {
      var t = start;
      final me = Me(MemoryStore(), sodium, () => t);
      me.load();
      async.flushMicrotasks();
      late int a, b;
      me.nextSent().then((v) => a = v);
      async.flushMicrotasks();
      t = t.subtract(const Duration(hours: 1));
      me.nextSent().then((v) => b = v);
      async.flushMicrotasks();
      expect(a, sentOf(start));
      expect(b, a + 1);
    });
  });

  test('the fake answers a short Send with invalid length', () {
    fakeAsync((async) {
      final node = FakeNode(
        now: () => start,
        sodium: sodium,
        app: List.filled(32, 1),
      );
      Object? err;
      node.connect().send(elsewhere.encode().sublist(0, 12)).catchError((e) {
        err = e;
      });
      async.flushMicrotasks();
      expect((err as AttException).code, AttError.invalidLength);
      node.dispose();
    });
  });

  test('a card read from its text, and what is not one', () {
    final k = Keys.fromSeed(sodium, List.filled(16, 1));
    for (final (name, home) in [
      ('', elsewhere),
      ('Olena', null),
      ('Олена Ш.', elsewhere),
      ('🐕 bark', null),
    ]) {
      final c = PersonCard(k.identity, home, 7, name);
      final back = PersonCard.parse(c.toText());
      expect(back.name, name);
      expect(back.key, c.key);
      expect(back.home?.toString(), home?.toString());
      expect(back.time, 7);
    }
    // A home flag without room for the address.
    final short = PersonCard(k.identity, null, 7, 'abc').encode()..[1] = 1;
    expect(() => PersonCard.decode(short), throwsA(isA<BadCard>()));
    // A card of an older version, which only old builds made; one of a
    // newer; an unknown flag; a newest payload version of 15, reserved.
    final b = PersonCard(k.identity, elsewhere, 7, '').encode();
    for (final (at, v, why) in [
      (0, 1, 'Not a card'),
      (0, PersonCard.version + 1, 'from a newer bark'),
      (1, 4, 'Not a card'),
      (1, 15 << 4 | b[1] & 0x0f, 'Not a card'),
    ]) {
      final bad = Uint8List.fromList(b)..[at] = v;
      expect(
        () => PersonCard.decode(bad),
        throwsA(predicate((e) => e is BadCard && '$e'.contains(why))),
      );
    }
    for (final t in ['', 'BARK:', 'hello', 'BARK:A1', elsewhere.toString()]) {
      expect(() => PersonCard.parse(t), throwsA(isA<BadCard>()), reason: t);
    }
    expect(
      () => PersonCard(k.identity, null, 0, 'x' * 33).encode(),
      throwsA(isA<BadCard>()),
    );
  });
}
