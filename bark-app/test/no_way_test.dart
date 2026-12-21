// What becomes of a message whose search found no way, told by the node in
// Notices, kind 0 (spec "Phone link", Sending, Notices): a text shows "No
// path found" and waits for the person, who may send it again, its parts
// not arrived with the same `sent` and the attempt raised (spec "The
// payload", Sent again), or cancel it; a reaction, a card or a home is
// told and not sent again; a fetch ends its wait. An entry acts once
// however often the list is read, waits for its Send's answer, and gives
// way to a later arrived; and a guest's texts get their marks from the
// guests' list at a later link.

import 'dart:typed_data';

import 'package:bark_app/card.dart';
import 'package:bark_app/contacts.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/session.dart';
import 'package:bark_app/ui/sent_marks.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';

import 'fake_node.dart';
import 'session_test.dart' show Phone;

void main() {
  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());
  final start = DateTime.utc(2026, 12, 19);
  final theirHome = Address(Position.fromDegrees(50.47, 30.5), [
    8,
    8,
    8,
    8,
    8,
    8,
  ]);
  final long = List.filled(90, 'word').join(' ');

  /// A phone on the fake node past its first rotation, which gives
  /// nothing back busy unless a test says so.
  void run(void Function(FakeAsync, Phone, FakeNode, DateTime Function()) b) {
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
      b(async, p, node, now);
      node.dispose();
      p.session.dispose();
    });
  }

  Contact friendOf(Phone p, FakeNode node) =>
      p.contacts.byKey(hex(node.friend.identity))!;

  /// The texts the fake friend echoed, each whole.
  List<String> echoes(Session s) => [
    for (final r in s.file.received)
      if (r.part == 1 && r.text.startsWith('Echo'))
        s.receiving.partsOf(r).map((x) => x?.text ?? '').join(),
  ];

  /// The queue, every message in it a text.
  List<OutText> texts(Session s) => s.file.outbox.cast<OutText>();

  /// Long enough for every queued message to go, through the waits of
  /// writes the fake answers not ready.
  const settle = Duration(seconds: 30);

  void reconnect(FakeAsync async, Session s, FakeNode node) {
    s.disconnect();
    async.flushMicrotasks();
    s.attach(node.connect());
    async.flushMicrotasks();
  }

  /// A text of a guest's, as its queue holds it.
  OutText guestText(DateTime at, int n) => OutText(
    theirHome,
    Uint8List.fromList([0x20, n, 2, 3]),
    at: at,
    sent: n,
    to: 'ab',
    toward: Toward.there,
    body: 'hi $n',
  );

  test('no way: marked, never sent again by itself; Send again keeps its '
      '`sent` and words, raises the attempt, and arrives', () {
    run((async, p, node, now) {
      final s = p.session;
      final f = friendOf(p, node);
      node.noWayFor = (_, t) => t?.text == 'lost';
      p.messenger.sendText(f, 'lost');
      async.elapse(const Duration(seconds: 1));
      final o = texts(s).single;
      expect(o.noWay, isTrue);
      expect(textLabel(s, [o]), 'no path found');
      expect(s.notice!.text, 'Your text to Fake friend found no path.');
      async.elapse(const Duration(hours: 1));
      expect(o.noWay, isTrue);
      expect(node.writesOf[o.id], 1);
      expect(echoes(s), isEmpty);

      node.noWayFor = (_, _) => false;
      p.messenger.sendAgain(f, [o]);
      async.elapse(settle);
      final again = texts(s).single;
      expect(again.id, isNot(o.id));
      expect((again.sent, again.at, again.attempt), (o.sent, o.at, 1));
      expect(again.body, 'lost');
      expect(again.state, OutState.taken);
      expect(again.attempts.map((a) => a.id), [o.id, again.id]);
      expect(node.notifies[again.id], isTrue);
      async.elapse(FakeNode.echoAfter * 2);
      expect(echoes(s), ['Echo: lost']);
    });
  });

  test('the same bytes again after a no way go nowhere', () {
    run((async, p, node, now) {
      final s = p.session;
      node.noWayFor = (_, _) => true;
      p.messenger.sendText(friendOf(p, node), 'lost');
      async.elapse(const Duration(seconds: 1));
      final o = texts(s).single;
      expect(o.noWay, isTrue);
      node.noWayFor = (_, _) => false;
      o.requeue();
      node.changed();
      async.elapse(settle);
      expect(o.state, OutState.taken);
      async.elapse(FakeNode.echoAfter * 2);
      expect(echoes(s), isEmpty);
    });
  });

  test('sent again twice: three attempts, each with its own ID, the last '
      'to the home past the minute', () {
    run((async, p, node, now) {
      final s = p.session;
      var f = friendOf(p, node);
      f = f.withCard(
        PersonCard(f.card.identity, theirHome, f.card.time + 1, f.card.name),
        now(),
      );
      p.contacts.put(f);
      async.flushMicrotasks();
      node.noWayFor = (_, _) => true;
      p.messenger.sendText(f, 'lost');
      async.elapse(settle);
      final ids = <int>[texts(s).single.id];
      async.elapse(Contact.fresh);
      for (var i = 0; i < 2; i++) {
        p.messenger.sendAgain(f, [...texts(s)]);
        async.elapse(settle);
        expect(texts(s).single.noWay, isTrue);
        ids.add(texts(s).single.id);
      }
      expect(ids.toSet(), hasLength(3));
      expect(texts(s).single.attempts.map((a) => (a.number, a.id)), [
        (0, ids[0]),
        (1, ids[1]),
        (2, ids[2]),
      ]);
      expect(texts(s).single.dst.toString(), theirHome.toString());
      expect(texts(s).single.toward, Toward.home);
    });
  });

  test('a long text with one part that found no way: marked; Send again '
      'sends the parts not arrived, each with its `sent`, at one attempt '
      'above the highest, in their places, and nothing of the old ones', () {
    run((async, p, node, now) {
      final s = p.session;
      final f = friendOf(p, node);
      node.noWayFor = (_, t) => t != null && t.part == 2;
      p.messenger.sendText(f, long);
      async.elapse(settle);
      final old = [...texts(s)];
      expect(old.map((o) => o.part), [1, 2, 3]);
      expect(old[1].noWay, isTrue);
      expect(textLabel(s, old), '3 of 3 sent, part 2: no path found');
      // Part 1 reached their node; part 3 as when its answer was lost: back
      // in the queue.
      node.notice(old[0].id, NoticeKind.arrived);
      async.flushMicrotasks();
      expect(textLabel(s, old), '1 of 3 arrived, part 2: no path found');
      old[2].state = OutState.queued;
      final writes = {for (final o in old) o.id: node.writesOf[o.id]};
      node.noWayFor = (_, _) => false;
      p.messenger.sendAgain(f, old);
      expect(texts(s).where(old.contains), [old[0]]);
      async.elapse(settle);
      for (final o in old) {
        expect(node.writesOf[o.id], writes[o.id], reason: 'part ${o.part}');
      }
      final now3 = texts(s);
      expect(now3.map((o) => o.part), [1, 2, 3]);
      expect(now3.map((o) => o.sent), old.map((o) => o.sent));
      expect(now3.map((o) => o.attempt), [0, 1, 1]);
      expect(now3[1].attempts.map((a) => a.id), [old[1].id, now3[1].id]);
      expect(now3.every((o) => o.state == OutState.taken), isTrue);
      async.elapse(FakeNode.echoAfter * 3);
      expect(echoes(s), ['Echo: $long']);
      // A late no way for an attempt sent again changes nothing.
      node.noWay(old[1].id);
      async.flushMicrotasks();
      expect(now3.every((o) => o.state == OutState.taken), isTrue);
      expect(now3.any((o) => o.noWay), isFalse);
      expect(now3[1].attempts.first.noWay, isTrue);
    });
  });

  test('two quick taps on Send again send once', () {
    run((async, p, node, now) {
      final s = p.session;
      final f = friendOf(p, node);
      node.noWayFor = (_, _) => true;
      p.messenger.sendText(f, 'lost');
      async.elapse(const Duration(seconds: 1));
      final o = texts(s).single;
      node.noWayFor = (_, _) => false;
      p.messenger.sendAgain(f, [o]);
      p.messenger.sendAgain(f, [o]);
      async.elapse(settle);
      expect(s.file.outbox, hasLength(1));
      async.elapse(FakeNode.echoAfter * 2);
      expect(echoes(s), ['Echo: lost']);
    });
  });

  test('Cancel on a long text with a part taken: its parts in words, not '
      'a check', () {
    run((async, p, node, now) {
      final s = p.session;
      node.noWayFor = (_, t) => t != null && t.part == 2;
      p.messenger.sendText(friendOf(p, node), long);
      async.elapse(settle);
      s.sending.drop(texts(s)[1]);
      async.flushMicrotasks();
      expect(partsAgree(texts(s)), isFalse);
      expect(textLabel(s, texts(s)), '2 of 3 sent');
    });
  });

  test('the parts agree only for one reason', () {
    OutText part(int n, {Why? why}) {
      final o = OutText(
        theirHome,
        Uint8List.fromList([0x20, n]),
        at: start,
        sent: n,
        to: 'ab',
        toward: Toward.there,
        body: 'x',
        part: n,
        of: 2,
        state: why == null ? OutState.taken : OutState.givenBack,
        why: why,
      );
      if (why == null) o.named(o.id, NoticeKind.noWay);
      return o;
    }

    expect(partsAgree([part(1), part(2)]), isTrue);
    expect(partsAgree([part(1), part(2, why: Why.busy)]), isFalse);
  });

  test('Cancel removes a text that found no way; the list read again at a '
      'reconnect and after a restart changes nothing', () {
    run((async, p, node, now) {
      final s = p.session;
      s.admin.setPaired(nodeName(FakeNode.id));
      node.noWayFor = (_, _) => true;
      p.messenger.sendText(friendOf(p, node), 'lost');
      async.elapse(const Duration(seconds: 1));
      final o = texts(s).single;
      expect(o.noWay, isTrue);
      s.dismissNotice();
      s.sending.drop(o);
      async.flushMicrotasks();
      expect(s.file.outbox, isEmpty);

      reconnect(async, s, node);
      expect(s.notice, isNull);
      expect(s.file.outbox, isEmpty);

      s.disconnect();
      final again = p.again(sodium, now);
      async.flushMicrotasks();
      again.session.attach(node.connect());
      async.flushMicrotasks();
      expect(again.session.notice, isNull);
      expect(again.session.file.outbox, isEmpty);
      again.session.dispose();
    });
  });

  test('a late no way for an earlier text marks it, not the latest; read '
      'again after a reconnect and a restart it is told once', () {
    run((async, p, node, now) {
      final s = p.session;
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'a');
      async.elapse(const Duration(seconds: 1));
      p.messenger.sendText(f, 'b');
      async.elapse(const Duration(minutes: 5));
      final [a, b] = s.file.outbox;
      expect(echoes(s), ['Echo: a', 'Echo: b']);
      node.noWay(a.id);
      async.flushMicrotasks();
      expect(a.noWay, isTrue);
      expect(b.noWay, isFalse);
      expect(s.notice!.text, 'Your text to Fake friend found no path.');
      s.dismissNotice();
      reconnect(async, s, node);
      expect(s.notice, isNull);
      expect((a.noWay, b.noWay, b.state), (true, false, OutState.taken));
      s.disconnect();
      final again = p.again(sodium, now);
      async.flushMicrotasks();
      again.session.attach(node.connect());
      async.flushMicrotasks();
      expect(again.session.notice, isNull);
      expect(again.session.file.outbox.first.noWay, isTrue);
      again.session.dispose();
    });
  });

  test('a card, a reaction and a home that found no way are told, and not '
      'sent again', () {
    run((async, p, node, now) {
      final s = p.session;
      final f = friendOf(p, node);
      node.noWayFor = (_, _) => true;
      p.messenger.sendCard(f);
      async.elapse(const Duration(seconds: 1));
      expect(s.file.outbox.last.noWay, isTrue);
      expect(s.notice!.text, 'Your card found no path to Fake friend.');
      p.messenger.react(s.file.received.first, '👍');
      async.elapse(settle);
      expect(s.notice!.text, 'Your reaction 👍 found no path to Fake friend.');
      p.messenger.sendHome(f, (
        home: theirHome,
        key: Uint8List.fromList(List.filled(32, 3)),
      ));
      async.elapse(settle);
      expect(
        s.notice!.text,
        'The home you gave Fake friend found no path to them.',
      );
      async.elapse(const Duration(hours: 1));
      expect(s.file.outbox.every((o) => o.noWay), isTrue);
      expect(s.file.outbox.every((o) => node.writesOf[o.id] == 1), isTrue);
    });
  });

  test('no way while away: read at the next link', () {
    run((async, p, node, now) {
      final s = p.session;
      p.messenger.sendText(friendOf(p, node), 'x');
      async.elapse(const Duration(seconds: 1));
      final x = texts(s).single;
      s.disconnect();
      async.flushMicrotasks();
      node.noWay(x.id);
      s.attach(node.connect());
      async.flushMicrotasks();
      expect(x.noWay, isTrue);
      expect(s.notice!.text, 'Your text to Fake friend found no path.');
    });
  });

  test('a no way notified before its write\'s answer is acted on once the '
      'answer comes', () {
    run((async, p, node, now) {
      final s = p.session;
      node.noWayBeforeAnswer = true;
      p.messenger.sendText(friendOf(p, node), 'early');
      async.elapse(const Duration(seconds: 1));
      final o = texts(s).single;
      expect(
        s.log.map((l) => l.text),
        contains(
          'Notice: ${msgIdHex(o.id)} noWay held until its write is answered',
        ),
      );
      expect((o.state, o.noWay), (OutState.taken, true));
      expect(s.notice!.text, 'Your text to Fake friend found no path.');
      expect(node.writesOf[o.id], 1);
    });
  });

  test('an answer lost with the link: a no way for the queued text marks it '
      'taken, and it is not written again', () {
    run((async, p, node, now) {
      final s = p.session;
      node.loseNextAnswer = true;
      p.messenger.sendText(friendOf(p, node), 'y');
      async.elapse(const Duration(seconds: 1));
      final y = texts(s).single;
      expect(s.connected, isFalse);
      expect(y.state, OutState.queued);
      node.noWay(y.id);
      s.attach(node.connect());
      async.elapse(settle);
      expect((y.state, y.noWay), (OutState.taken, true));
      expect(node.writesOf[y.id], 1);
    });
  });

  test('a later arrived overrides a no way', () {
    run((async, p, node, now) {
      final s = p.session;
      node.noWayFor = (_, _) => true;
      p.messenger.sendText(friendOf(p, node), 'both');
      async.elapse(const Duration(seconds: 1));
      final o = texts(s).single;
      expect(sentMarkOf(o), SentMark.noPath);
      node.notice(o.id, NoticeKind.arrived);
      async.flushMicrotasks();
      expect((o.noWay, o.arrived), (false, true));
      expect(sentMarkOf(o), SentMark.arrivedHome);
      expect(waitsForPerson([o]), isFalse);
      reconnect(async, s, node);
      expect(sentMarkOf(o), SentMark.arrivedHome);
    });
  });

  test('a fetch that found no way waits no more, and is not sent again', () {
    run((async, p, node, now) {
      final s = p.session;
      node.noWayFor = (_, _) => true;
      final o = OutFetch(
        theirHome,
        Uint8List.fromList([0x30, 1, 2, 3]),
        at: now(),
        sent: 1,
      );
      s.sending.queue(o);
      async.flushMicrotasks();
      expect(s.sending.fetchWaiting, o);
      async.elapse(const Duration(seconds: 1));
      expect((o.state, o.noWay), (OutState.taken, true));
      expect(s.sending.fetchWaiting, isNull);
      expect(s.sending.fetchUntaken, isNull);
      async.elapse(const Duration(hours: 1));
      expect(node.writesOf[o.id], 1);
    });
  });

  test('kept across a restart: a text\'s no way by attempt, a card\'s by '
      'itself', () {
    final t = OutText(
      theirHome,
      Uint8List.fromList([0x20, 1, 2, 3]),
      at: start,
      sent: 7,
      to: 'ab',
      toward: Toward.there,
      body: 'x',
      attempt: 1,
      earlier: [Attempt(0, 5, Toward.home, noWay: true)],
    );
    t.named(t.id, NoticeKind.noWay);
    final back = Outgoing.fromJson(t.toJson()) as OutText;
    expect(back.attempts.map((a) => (a.number, a.noWay)), [
      (0, true),
      (1, true),
    ]);
    expect(back.noWay, isTrue);
    final c = OutCard(
      theirHome,
      Uint8List.fromList([0x20, 1]),
      at: start,
      sent: 8,
      to: 'ab',
      toward: Toward.there,
    );
    expect(c.toJson().containsKey('noWay'), isFalse);
    expect(Outgoing.fromJson(c.toJson()).noWay, isFalse);
    expect(c.named(c.id, NoticeKind.noWay), isTrue);
    expect(c.named(c.id, NoticeKind.noWay), isFalse);
    expect(c.named(c.id, NoticeKind.arrived), isFalse);
    expect(Outgoing.fromJson(c.toJson()).noWay, isTrue);
  });

  test('a guest\'s texts get their marks at a later link from the guests\' '
      'list, other guests\' entries naming nothing', () {
    run((async, p, node, now) {
      final guest = Phone(sodium, now);
      async.flushMicrotasks();
      final s = guest.session;
      var g = node.connectGuest();
      s.attach(g, guest: true);
      async.flushMicrotasks();
      final a = guestText(now(), 1), b = guestText(now(), 2);
      s.sending.queue(a);
      s.sending.queue(b);
      async.elapse(const Duration(seconds: 5));
      expect((a.state, b.state), (OutState.taken, OutState.taken));
      g.close();
      async.flushMicrotasks();
      expect(s.connected, isFalse);

      // Minutes later, the link long gone.
      async.elapse(const Duration(minutes: 2));
      node.noticeToGuests(a.id, NoticeKind.arrived);
      node.noticeToGuests(b.id, NoticeKind.noWay);
      node.noticeToGuests(0x12345678, NoticeKind.notThere);
      g = node.connectGuest();
      s.attach(g, guest: true);
      async.flushMicrotasks();
      expect(sentMarkOf(a), SentMark.arrived);
      expect(sentMarkOf(b), SentMark.noPath);
      expect(s.file.outbox, hasLength(2));
      g.close();
      guest.session.dispose();
    });
  });

  test('a guest\'s text that finds no way while linked is marked at once', () {
    run((async, p, node, now) {
      final guest = Phone(sodium, now);
      async.flushMicrotasks();
      final s = guest.session;
      final g = node.connectGuest();
      s.attach(g, guest: true);
      async.flushMicrotasks();
      node.noWayFor = (_, _) => true;
      final o = guestText(now(), 1);
      s.sending.queue(o);
      async.elapse(const Duration(seconds: 5));
      expect((o.state, o.noWay), (OutState.taken, true));
      expect(node.guestNotices.single.kind, NoticeKind.noWay);
      g.close();
      guest.session.dispose();
    });
  });
}
