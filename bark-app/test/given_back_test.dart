// What the node gives back, and why (spec "Phone link", Given back): busy
// and no neighbour, which go again by themselves; and a value the node
// keeps is acted on once, however often it is read. No way comes in
// Notices (`no_way_test.dart`).

import 'dart:typed_data';

import 'package:bark_app/contacts.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/sending.dart';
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
  final start = DateTime.utc(2026, 11, 23);
  final theirHome = Address(Position.fromDegrees(50.47, 30.5), [
    8,
    8,
    8,
    8,
    8,
    8,
  ]);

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

  int takes(Session s, int id) =>
      s.log.where((l) => l.text == 'Send ${msgIdHex(id)}: taken').length;

  test('decoding: 7 bytes; 6 are malformed, 8 read as 7, why 0 busy and '
      '1 no neighbour, any other malformed', () {
    final g = GivenBack.decode([0x35, 0x7b, 0x60, 0x10, 0, 200, 0, 0xaa])!;
    expect([g.msgId, g.waitS, g.why], [0x357b6010, 200, Why.busy]);
    expect(GivenBack.decode([0, 0, 0, 1, 0, 0, 1])!.why, Why.noNeighbour);
    // No way is told in Notices now.
    expect(
      () => GivenBack.decode([0, 0, 0, 1, 0, 0, 2]),
      throwsA(isA<Malformed>()),
    );
    expect(
      () => GivenBack.decode([0x35, 0x7b, 0x60, 0x10, 0, 200]),
      throwsA(isA<Malformed>()),
    );
    expect(
      () => GivenBack.decode([0, 0, 0, 1, 0, 0, 3]),
      throwsA(isA<Malformed>()),
    );
  });

  test('busy: counts down its wait and goes again by itself', () {
    run((async, p, node, now) {
      final s = p.session;
      p.messenger.sendText(friendOf(p, node), 'a');
      async.elapse(const Duration(seconds: 1));
      final a = texts(s).single;
      node.giveBack(a.id, Why.busy);
      async.flushMicrotasks();
      expect((a.state, a.why), (OutState.givenBack, Why.busy));
      expect(stateLabel(s, a), 'the network is busy, sending again in 0:26');
      async.elapse(FakeNode.givenBackWait + const Duration(seconds: 2));
      expect(takes(s, a.id), 2);
    });
  });

  test('no neighbour: sent again by itself once the node hears one, '
      'not before', () {
    run((async, p, node, now) {
      final s = p.session;
      p.messenger.sendText(friendOf(p, node), 'a');
      async.flushMicrotasks();
      // Held by the node, which loses its last neighbour before its first
      // hop takes it.
      async.elapse(const Duration(milliseconds: 50));
      final a = texts(s).single;
      expect(a.state, OutState.taken);
      node.loseNeighbours(held: a.id);
      async.flushMicrotasks();
      expect((a.state, a.why), (OutState.givenBack, Why.noNeighbour));
      expect(a.retryAt, isNull);
      expect(
        textLabel(s, [a]),
        'the node hears no other, sending when it does',
      );
      async.elapse(const Duration(minutes: 10));
      expect(a.state, OutState.givenBack);
      expect(node.writesOf[a.id], 1);
      node.hearNeighbour();
      async.elapse(const Duration(seconds: 1));
      expect(takes(s, a.id), 2);
      async.elapse(FakeNode.echoAfter * 2);
      expect(echoes(s), ['Echo: a']);
    });
  });

  test('no neighbour while it still hears some, none of which took it: '
      'written no more often than the node allows, and once when ready', () {
    run((async, p, node, now) {
      final s = p.session;
      p.messenger.sendText(friendOf(p, node), 'a');
      async.elapse(const Duration(milliseconds: 50));
      final a = texts(s).single;
      // Past its hand-over, after which the fake would take messages.
      async.elapse(const Duration(seconds: 1));
      const wait = Duration(seconds: 30);
      node.noneTookIt(a.id, wait);
      async.elapse(wait - const Duration(milliseconds: 100));
      // It counts neighbours heard, so the app asks for the turn, and asks
      // again only after a turn's wait (spec "Phone link", Sending).
      final asked = node.writesOf[a.id]! - 1;
      expect(asked, lessThanOrEqualTo(wait.inMilliseconds ~/ 12640 + 1));
      expect(takes(s, a.id), 1);
      async.elapse(Sending.turnWait);
      expect(takes(s, a.id), 2);
      expect(node.writesOf[a.id], asked + 2);
    });
  });

  test('a give-back for the same ID after the take that emptied it is '
      'acted on', () {
    run((async, p, node, now) {
      final s = p.session;
      p.messenger.sendText(friendOf(p, node), 'a');
      async.elapse(const Duration(seconds: 1));
      final a = texts(s).single;
      node.giveBack(a.id, Why.busy);
      async.elapse(FakeNode.givenBackWait + const Duration(seconds: 2));
      expect(takes(s, a.id), 2);
      node.giveBack(a.id, Why.busy);
      async.flushMicrotasks();
      expect((a.state, a.why), (OutState.givenBack, Why.busy));
    });
  });

  test('given back while away: read before anything is written, so the '
      'text written meanwhile goes and the one given back is marked', () {
    run((async, p, node, now) {
      final s = p.session;
      final f = friendOf(p, node);
      p.messenger.sendText(f, 'x');
      async.elapse(const Duration(seconds: 1));
      final x = texts(s).single;
      s.disconnect();
      async.flushMicrotasks();
      node.giveBack(x.id, Why.busy);
      p.messenger.sendText(f, 'z');
      async.flushMicrotasks();
      s.attach(node.connect());
      async.elapse(const Duration(seconds: 5));
      final z = texts(s).last;
      expect((x.state, x.why), (OutState.givenBack, Why.busy));
      expect(z.state, OutState.taken);
    });
  });

  test('an answer lost with the link: the give-back for the queued text '
      'marks it, and it is not written again', () {
    run((async, p, node, now) {
      final s = p.session;
      node.loseNextAnswer = true;
      p.messenger.sendText(friendOf(p, node), 'y');
      async.elapse(const Duration(seconds: 1));
      final y = texts(s).single;
      expect(s.connected, isFalse);
      expect(y.state, OutState.queued);
      node.giveBack(y.id, Why.busy);
      s.attach(node.connect());
      async.elapse(const Duration(seconds: 5));
      expect((y.state, y.why), (OutState.givenBack, Why.busy));
      expect(node.writesOf[y.id], 1);
    });
  });

  test('a guest is given back its message', () {
    run((async, p, node, now) {
      final guest = Phone(sodium, now);
      async.flushMicrotasks();
      final g = node.connectGuest();
      guest.session.attach(g, guest: true);
      async.flushMicrotasks();
      final o = OutText(
        theirHome,
        Uint8List.fromList([0x20, 1, 2, 3]),
        at: now(),
        sent: 1,
        to: 'ab',
        toward: Toward.there,
        body: 'hi',
      );
      guest.session.sending.queue(o);
      // Within the 30 s a guest's link lasts.
      async.elapse(const Duration(seconds: 5));
      expect(o.state, OutState.taken);
      node.giveBackTo(g, o.id, Why.busy);
      async.flushMicrotasks();
      expect((o.state, o.why), (OutState.givenBack, Why.busy));
      g.close();
      guest.session.dispose();
    });
  });

  test('a guest\'s message given back after its link ended is read at its '
      'next link', () {
    run((async, p, node, now) {
      final guest = Phone(sodium, now);
      async.flushMicrotasks();
      final first = node.connectGuest();
      guest.session.attach(first, guest: true);
      async.flushMicrotasks();
      final o = OutText(
        theirHome,
        Uint8List.fromList([0x20, 1, 2, 3]),
        at: now(),
        sent: 1,
        to: 'ab',
        toward: Toward.there,
        body: 'hi',
      );
      guest.session.sending.queue(o);
      async.elapse(const Duration(seconds: 5));
      expect(o.state, OutState.taken);
      first.close();
      async.flushMicrotasks();
      node.giveBackTo(first, o.id, Why.busy);
      async.flushMicrotasks();
      expect(o.state, OutState.taken);
      guest.session.attach(node.connectGuest(), guest: true);
      async.elapse(const Duration(seconds: 1));
      expect((o.state, o.why), (OutState.givenBack, Why.busy));
      guest.session.dispose();
    });
  });

  test('a give-back notified before its write\'s answer is acted on once '
      'the answer comes', () {
    run((async, p, node, now) {
      final s = p.session;
      node.giveBackBeforeAnswer = Why.busy;
      p.messenger.sendText(friendOf(p, node), 'early');
      async.elapse(const Duration(seconds: 1));
      final o = texts(s).single;
      expect((o.state, o.why), (OutState.givenBack, Why.busy));
      expect(node.writesOf[o.id], 1);
    });
  });

  test('a message not in the queue given back, cancelled or never sent '
      'here, is only logged: nothing false is said', () {
    run((async, p, node, now) {
      final s = p.session;
      p.messenger.sendText(friendOf(p, node), 'a');
      async.elapse(const Duration(seconds: 1));
      final a = texts(s).single;
      expect(a.state, OutState.taken);
      s.sending.drop(a);
      async.flushMicrotasks();
      node.giveBack(a.id, Why.busy);
      async.flushMicrotasks();
      node.giveBack(0x12345678, Why.busy);
      async.flushMicrotasks();
      expect(s.notice, isNull);
      expect(
        s.log.map((l) => l.text),
        contains('Given back: ${msgIdHex(a.id)} is not in the queue'),
      );
    });
  });

  test('the stored outbox keeps why, which a message given back cannot '
      'lack, and a text\'s attempts', () {
    final o = OutText(
      theirHome,
      Uint8List.fromList([0x20, 1, 2, 3]),
      at: start,
      sent: 7,
      to: 'ab',
      toward: Toward.there,
      body: 'x',
      state: OutState.givenBack,
      why: Why.noNeighbour,
      attempt: 1,
      earlier: [Attempt(0, 5, Toward.home, arrived: true)],
    );
    final j = o.toJson();
    expect(j['why'], 'noNeighbour');
    final back = Outgoing.fromJson(j) as OutText;
    expect([back.state, back.why], [OutState.givenBack, Why.noNeighbour]);
    expect(back.attempts.map((a) => (a.number, a.id, a.toward, a.arrived)), [
      (0, 5, Toward.home, true),
      (1, o.id, Toward.there, false),
    ]);
    final noWhy = Map<String, dynamic>.of(j)..remove('why');
    expect(() => Outgoing.fromJson(noWhy), throwsA(isA<TypeError>()));
    expect(Outgoing.fromJson({...noWhy, 'state': 'taken'}).why, isNull);
  });

  test('why, and what the node gave back, are kept across a restart', () {
    run((async, p, node, now) {
      final s = p.session;
      s.admin.setPaired(nodeName(FakeNode.id));
      p.messenger.sendText(friendOf(p, node), 'a');
      async.elapse(const Duration(seconds: 1));
      node.loseNeighbours(held: s.file.outbox.single.id);
      async.flushMicrotasks();
      final again = p.again(sodium, now);
      async.flushMicrotasks();
      expect(again.session.file.outbox.single.why, Why.noNeighbour);
      expect(
        again.session.file.nodes[nodeName(FakeNode.id)]!.givenBackSeen,
        s.file.outbox.single.id,
      );
      again.session.dispose();
    });
  });
}
