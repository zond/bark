// A public node (spec "Phone link", Public), against the fake: the paired
// phone writes its recipient tag and sets Public; a guest's link takes nothing
// that needs the bond, and the app's guest touches nothing of it; the
// paired phone's messages go to its inbox and the rest to the ring, which a
// guest reads by its tag on from the last message it kept from the node,
// across links and restarts, reading taking nothing; one guest's link at a time,
// ended after 30 s; and the paired phone and a guest take turns at the one
// message it holds, the turn being Ready, which goes only to a phone
// that asks.

import 'dart:typed_data';

import 'package:bark_app/app_layer.dart';

import 'fake_node.dart';

import 'package:bark_app/link.dart';
import 'package:bark_app/node_link.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';

import 'session_test.dart' show Phone;

void main() {
  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());
  final start = DateTime.utc(2026, 11, 8);
  final there = Address(Position.fromDegrees(50.0, 30.0), [1, 2, 3, 4, 5, 6]);

  /// The paired phone's phone attached to the fake, and a guest's phone, each of
  /// a fixed identity.
  void run(void Function(FakeAsync, Phone, Phone, FakeNode) body) {
    fakeAsync((async) {
      DateTime now() => start.add(async.elapsed);
      final paired = Phone(sodium, now), guest = Phone(sodium, now);
      async.flushMicrotasks();
      paired.me.restore(Uint8List.fromList(List.filled(seedLen, 1)));
      guest.me.restore(Uint8List.fromList(List.filled(seedLen, 2)));
      async.flushMicrotasks();
      final node = FakeNode(now: now, sodium: sodium, app: paired.me.identity);
      paired.session.attach(node.connect());
      async.flushMicrotasks();
      body(async, paired, guest, node);
      node.dispose();
      paired.session.dispose();
      guest.session.dispose();
    });
  }

  int tagOf(Phone p) => recipientTag(sodium, p.me.identity, FakeNode.id);

  /// A payload of the current format for the tag `tag`, which opens for
  /// nobody.
  Uint8List payloadFor(int tag, int n) => Uint8List.fromList([
    formatByte(Form.boxed),
    tag,
    n,
    ...List.filled(40, 0),
  ]);

  Matcher refused(int code) =>
      throwsA(isA<AttException>().having((e) => e.code, 'code', code));

  test('the paired phone writes its tag, reads Public, on by default, and sets '
      'it', () {
    run((async, paired, guest, node) {
      expect(node.pairedTag, tagOf(paired));
      expect(paired.session.nodePublic, isTrue);
      paired.session.writePublic(false);
      async.flushMicrotasks();
      expect((node.public, paired.session.nodePublic), (false, false));
      paired.session.writePublic(true);
      async.flushMicrotasks();
      expect((node.public, paired.session.nodePublic), (true, true));
    });
  });

  test('a guest\'s link: refused everything on a node not public, and on '
      'a public one what needs the bond', () {
    run((async, paired, guest, node) {
      node.public = false;
      final g = node.connectGuest();
      expect(g.readNode(), refused(AttError.insufficientAuthentication));
      node.public = true;
      expect(g.readNode(), completes);
      for (final closed in <Future<void> Function()>[
        g.readClock,
        g.readHome,
        g.readNeighbours,
        g.readUpdate,
        g.readPublic,
        () => g.setPublic(true),
        () => g.setMapPoint(null),
        () => g.setHome(null),
      ]) {
        expect(closed(), refused(AttError.insufficientAuthentication));
      }
      // A guest's items stay in the ring: no confirming.
      expect(g.confirm(1), refused(AttError.valueNotAllowed));
      async.flushMicrotasks();
    });
  });

  test('a guest attaches: its tag written, nothing that needs the bond '
      'touched, and the paired phone\'s settings not its', () {
    run((async, paired, guest, node) {
      node.public = true;
      final g = node.connectGuest();
      guest.session.attach(g, guest: true);
      async.flushMicrotasks();
      final s = guest.session;
      expect((s.connected, s.guest), (true, true));
      expect(g.tag, tagOf(guest));
      expect(tagOf(guest), isNot(tagOf(paired)));
      expect((s.nodeTime, s.nodeHome, s.nodePublic), (null, null, null));
      expect(s.log.where((l) => l.text.contains('0x5')), isEmpty);
      Object? failed;
      s.writePublic(true).then<void>((_) {}, onError: (Object e) => failed = e);
      async.flushMicrotasks();
      expect(failed, isA<StateError>());
      expect(node.public, isTrue);
      // The fake friend's first messages are the paired phone's alone.
      expect(s.received, isEmpty);
      expect(paired.session.received, hasLength(2));
    });
  });

  /// The messages `p` has read from Inbox, by their numbers, in the order
  /// of its log.
  List<int> readOf(Phone p, FakeNode node) => [
    for (final l in p.session.log)
      for (final i in node.ring)
        if (l.text.startsWith('Inbox: ${msgIdHex(i.message.msgId)}, '))
          i.message.payload[2],
  ];

  List<int> got(Phone p) => [for (final r in p.session.received) r.payload[2]];

  test('the paired phone\'s messages go to its inbox, the rest to the ring; a '
      'guest with no ID kept reads its tag\'s from the oldest and keeps the '
      'last one\'s ID, which outlives the app\'s restart and which its next '
      'link writes first and reads on from; reading takes nothing', () {
    run((async, paired, guest, node) {
      final nobody = {for (var t = 0; t < 256; t++) t}
          .difference({tagOf(paired), tagOf(guest)})
          .first;
      node.deliver(payloadFor(tagOf(guest), 1));
      node.deliver(payloadFor(tagOf(paired), 2));
      node.deliver(payloadFor(nobody, 3));
      node.deliver(payloadFor(tagOf(guest), 4));
      async.flushMicrotasks();
      expect(paired.session.received.last.payload[2], 2);
      expect(node.ring.map((i) => i.message.payload[2]), [1, 3, 4]);
      final key = nodeName(FakeNode.id);
      expect(guest.session.nodes.of(key).lastKept, isNull);

      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(got(guest), [1, 4]);
      expect(guest.session.guestRead, isTrue);
      expect(
        guest.session.nodes.of(key).lastKept,
        node.ring.last.message.msgId,
      );
      expect(node.ring, hasLength(3));
      expect(
        guest.session.log.where((l) => l.text.contains('on from')),
        isEmpty,
      );
      guest.session.disconnect();
      async.flushMicrotasks();

      // Away, a new one comes; the restarted app writes the ID it kept and
      // reads only the new one.
      node.deliver(payloadFor(tagOf(guest), 5));
      final again = guest.again(sodium, () => start.add(async.elapsed));
      async.flushMicrotasks();
      final kept = node.ring[2].message.msgId;
      expect(again.session.nodes.of(key).lastKept, kept);
      again.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      final log = [for (final l in again.session.log) l.text];
      expect(log, contains('Inbox: on from ${msgIdHex(kept)}'));
      expect(readOf(again, node), [5]);
      expect(got(again), [1, 4, 5]);
      expect(again.session.guestRead, isTrue);
      expect(
        again.session.nodes.of(key).lastKept,
        node.ring.last.message.msgId,
      );
      again.session.disconnect();
      async.flushMicrotasks();
      again.session.dispose();
    });
  });

  test('an ID the node does not find, as after its ring began again: the '
      'guest reads from the oldest, keeps nothing twice, and is told '
      'nothing', () {
    run((async, paired, guest, node) {
      final key = nodeName(FakeNode.id);
      node.deliver(payloadFor(tagOf(guest), 1));
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      guest.session.disconnect();
      async.flushMicrotasks();
      final first = guest.session.nodes.of(key).lastKept!;

      node.restartRing();
      node.deliver(payloadFor(tagOf(guest), 1));
      node.deliver(payloadFor(tagOf(guest), 2));
      node.deliver(payloadFor(tagOf(guest), 3));
      guest.session.nodes.of(key).lastKept = 0x0badf00d;
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      final log = [for (final l in guest.session.log) l.text];
      expect(log, contains('Inbox: 0badf00d not found, from the oldest'));
      expect(readOf(guest, node), [1, 1, 2, 3]);
      expect(got(guest), [1, 2, 3]);
      expect(guest.session.received.first.id, first);
      expect(guest.session.notice, isNull);
      expect(guest.session.guestRead, isTrue);
      expect(
        guest.session.nodes.of(key).lastKept,
        node.ring.last.message.msgId,
      );
    });
  });

  test('a guest\'s link lost between keeping a message and the answer to '
      'its confirmation: the next link reads on, losing nothing and keeping '
      'nothing twice', () {
    run((async, paired, guest, node) {
      final key = nodeName(FakeNode.id);
      for (var n = 1; n <= 3; n++) {
        node.deliver(payloadFor(tagOf(guest), n));
      }
      node.loseNextConfirmAnswer = true;
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(got(guest), [1]);
      expect(guest.session.guestRead, isFalse);
      expect(guest.session.connected, isFalse);
      expect(guest.session.nodes.of(key).lastKept, node.ring[0].message.msgId);

      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(readOf(guest, node), [1, 2, 3]);
      expect(got(guest), [1, 2, 3]);
      expect(guest.session.guestRead, isTrue);
    });
  });

  test('a guest\'s link the node ends in the middle of a read: nothing '
      'told, the last kept ID kept, and the next link reads on from it', () {
    run((async, paired, guest, node) {
      final key = nodeName(FakeNode.id);
      for (var n = 1; n <= 4; n++) {
        node.deliver(payloadFor(tagOf(guest), n));
      }
      node.guestReadsLeft = 2;
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(got(guest), [1, 2]);
      expect(guest.session.connected, isFalse);
      expect(guest.session.guestRead, isFalse);
      expect(guest.session.notice, isNull);
      final kept = node.ring[1].message.msgId;
      expect(guest.session.nodes.of(key).lastKept, kept);

      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      final log = [for (final l in guest.session.log) l.text];
      expect(log, contains('Inbox: on from ${msgIdHex(kept)}'));
      expect(readOf(guest, node), [1, 2, 3, 4]);
      expect(got(guest), [1, 2, 3, 4]);
      expect(guest.session.guestRead, isTrue);
      expect(guest.session.notice, isNull);
    });
  });

  test('a 0x13 to a confirmation after the first write is a fault, for a '
      'guest as for the paired phone: told, and the reading stops', () {
    run((async, paired, guest, node) {
      node.deliver(payloadFor(tagOf(guest), 1));
      node.deliver(payloadFor(tagOf(guest), 2));
      node.refuseNextConfirm = true;
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(got(guest), [1]);
      expect(guest.session.guestRead, isFalse);
      expect(guest.session.notice?.text, contains('refused the inbox'));

      node.refuseNextConfirm = true;
      node.deliver(payloadFor(tagOf(paired), 3));
      async.flushMicrotasks();
      expect(paired.session.notice?.text, contains('refused the inbox'));
    });
  });

  test('one guest\'s link at a time: a second is closed at its Recipient; '
      'a guest\'s link ends after 30 s', () {
    run((async, paired, guest, node) {
      final first = node.connectGuest();
      guest.session.attach(first, guest: true);
      async.flushMicrotasks();
      final other = Phone(sodium, () => start.add(async.elapsed));
      async.flushMicrotasks();
      final second = node.connectGuest();
      var closed = false;
      second.closed.then((_) => closed = true);
      other.session.attach(second, guest: true);
      async.flushMicrotasks();
      expect(closed, isTrue);
      expect(other.session.connected, isFalse);
      expect(guest.session.connected, isTrue);
      expect(node.guests, [first]);
      async.elapse(FakeNode.guestLinkTime);
      expect(guest.session.connected, isFalse);
      expect(node.guests, isEmpty);
      other.session.dispose();
    });
  });

  /// Ready as each of `links` reads it.
  List<bool?> readyOf(FakeAsync async, List<NodeLink> links) {
    final r = List<bool?>.filled(links.length, null);
    for (final (i, l) in links.indexed) {
      l.readStatus().then((s) => r[i] = s.ready);
    }
    async.flushMicrotasks();
    return r;
  }

  const notReady = AttError.notReady;

  /// Writes Send to `l`; null when taken, else the ATT error's code.
  int? sendOn(FakeAsync async, NodeLink l, Uint8List value) {
    int? code = -1;
    l
        .send(value)
        .then<void>(
          (_) => code = null,
          onError: (Object e) => code = (e as AttException).code,
        );
    async.flushMicrotasks();
    return code;
  }

  test('the turn is Ready and goes only to a phone that asks: idle phones '
      'see no flips; the holder keeps it past its message; an ask out of '
      'turn is answered not ready and has the turn after the holder\'s ban '
      'unused; two asking take turns; a link that ends passes it', () {
    run((async, paired, guest, node) {
      final g = node.connectGuest();
      g.setRecipient(tagOf(guest), '');
      async.flushMicrotasks();
      final links = <NodeLink>[node, g];
      ready() => readyOf(async, links);
      var told = 0;
      final sub = g.statusNotified.listen((_) => told++);
      Uint8List send(int n) => encodeSend(there, payloadFor(tagOf(paired), n));
      // The paired phone's link came first: its turn.
      expect(ready(), [true, false]);
      // Both idle: the turn stays, and nobody is told anything.
      async.elapse(FakeNode.ban * 5);
      expect(ready(), [true, false]);
      expect(told, 0);
      // The paired phone's message taken: nobody else asked, so the turn stays.
      expect(sendOn(async, node, send(1)), isNull);
      async.elapse(FakeNode.handOver);
      expect(ready(), [true, false]);
      // The guest asks while the paired phone has just had Ready back: not ready,
      // and the turn after the paired phone's ban unused.
      expect(sendOn(async, g, send(2)), notReady);
      async.elapse(FakeNode.ban - const Duration(milliseconds: 1));
      expect(ready(), [true, false]);
      async.elapse(const Duration(milliseconds: 1));
      expect(ready(), [false, true]);
      // Two asking take turns: each one's message taken, the turn goes to
      // the other.
      expect(sendOn(async, node, send(3)), notReady);
      expect(sendOn(async, g, send(4)), isNull);
      async.elapse(FakeNode.handOver);
      expect(ready(), [true, false]);
      expect(sendOn(async, g, send(5)), notReady);
      async.elapse(FakeNode.ban);
      expect(ready(), [false, true]);
      // The guest's link ends: back to the paired phone.
      g.close();
      links.removeLast();
      async.flushMicrotasks();
      expect(ready(), [true]);
      sub.cancel();
    });
  });
}
