// A public node (spec "Phone link", Public), against the fake: the paired
// phone writes its recipient tag and sets Public; a guest's link takes nothing
// that needs the bond, and the app's guest touches nothing of it; the
// paired phone's messages go to its inbox and the rest to the ring, which a
// guest reads by its tag on from the last message it kept from the node,
// across links and restarts, reading taking nothing; one guest's link at a time,
// ended after 30 s; and the paired phone and a guest take turns at the one
// message it holds, the turn being Ready, which goes only to a phone
// that asks.

import 'dart:async';
import 'dart:typed_data';

import 'package:bark_app/app_layer.dart';

import 'fake_ble.dart' show OtherNode;
import 'fake_node.dart';

import 'package:bark_app/link.dart';
import 'package:bark_app/node_link.dart';
import 'package:bark_app/receiving.dart' show confirmTries;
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
      expect(paired.session.admin.nodePublic, isTrue);
      paired.session.admin.writePublic(false);
      async.flushMicrotasks();
      expect((node.public, paired.session.admin.nodePublic), (false, false));
      paired.session.admin.writePublic(true);
      async.flushMicrotasks();
      expect((node.public, paired.session.admin.nodePublic), (true, true));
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
      async.flushMicrotasks();
    });
  });

  test('a guest\'s confirmation moves only its place: the item stays in the '
      'ring, and an ID not among its messages is refused', () {
    run((async, paired, guest, node) {
      final g = node.connectGuest();
      g.setRecipient(tagOf(guest), '');
      node.deliver(payloadFor(tagOf(guest), 1));
      async.flushMicrotasks();
      final item = node.ring.last;
      expect(g.confirm(item.message.msgId), completes);
      async.flushMicrotasks();
      expect(node.ring.last, item);
      expect(g.readInbox(), completion(isNull));
      // The paired phone's intro is in the ring, but not the guest's.
      expect(
        g.confirm(node.ring.first.message.msgId),
        refused(AttError.valueNotAllowed),
      );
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
      expect(
        (s.admin.nodeTime, s.admin.nodeHome, s.admin.nodePublic),
        (null, null, null),
      );
      expect(s.log.where((l) => l.text.contains('0x5')), isEmpty);
      Object? failed;
      s.admin
          .writePublic(true)
          .then<void>((_) {}, onError: (Object e) => failed = e);
      async.flushMicrotasks();
      expect(failed, isA<StateError>());
      expect(node.public, isTrue);
      // The fake friend's first messages are the paired phone's alone.
      expect(s.file.received, isEmpty);
      expect(paired.session.file.received, hasLength(2));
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

  List<int> got(Phone p) => [
    for (final r in p.session.file.received) r.payload[2],
  ];

  /// The ID of the item `n` the test delivered for the tag `tag`.
  int idOf(FakeNode node, int tag, int n) => node.ring
      .lastWhere(
        (i) =>
            i.message.payload.length > 2 &&
            i.message.payload[1] == tag &&
            i.message.payload[2] == n,
      )
      .message
      .msgId;

  List<String> logOf(Phone p) => [for (final l in p.session.log) l.text];

  test('every message goes to the ring; the paired phone reads its tag\'s, a '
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
      // A payload too short to carry a tag is no one's.
      node.deliver(Uint8List.fromList([formatByte(Form.boxed)]));
      async.flushMicrotasks();
      expect(paired.session.file.received, hasLength(3));
      expect(paired.session.file.received.last.payload[2], 2);
      expect(node.ring, hasLength(7));
      final key = nodeName(FakeNode.id);
      expect(guest.session.file.nodes.of(key).lastKept, isNull);

      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(got(guest), [1, 4]);
      expect(guest.session.receiving.guestRead, isTrue);
      final kept = idOf(node, tagOf(guest), 4);
      expect(guest.session.file.nodes.of(key).lastKept, kept);
      expect(node.ring, hasLength(7));
      expect(logOf(guest).where((l) => l.contains('on from')), isEmpty);
      guest.session.disconnect();
      async.flushMicrotasks();

      // Away, a new one comes; the restarted app writes the ID it kept and
      // reads only the new one.
      node.deliver(payloadFor(tagOf(guest), 5));
      final again = guest.again(sodium, () => start.add(async.elapsed));
      async.flushMicrotasks();
      expect(again.session.file.nodes.of(key).lastKept, kept);
      again.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(logOf(again), contains('Inbox: on from ${msgIdHex(kept)}'));
      expect(readOf(again, node), [5]);
      expect(got(again), [1, 4, 5]);
      expect(again.session.receiving.guestRead, isTrue);
      expect(
        again.session.file.nodes.of(key).lastKept,
        idOf(node, tagOf(guest), 5),
      );
      again.session.disconnect();
      async.flushMicrotasks();
      again.session.dispose();
    });
  });

  test('an ID found that is not the newest: the guest reads on from it', () {
    run((async, paired, guest, node) {
      for (var n = 1; n <= 4; n++) {
        node.deliver(payloadFor(tagOf(guest), n));
      }
      final key = nodeName(FakeNode.id);
      guest.session.file.nodes.of(key).lastKept = idOf(node, tagOf(guest), 2);
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(readOf(guest, node), [3, 4]);
      expect(got(guest), [3, 4]);
      expect(guest.session.receiving.guestRead, isTrue);
    });
  });

  test('a second phone of the paired person, as a guest, reads the same '
      'items the paired phone read: the ring keeps them, whatever their '
      'marks', () {
    run((async, paired, guest, node) {
      final second = Phone(sodium, () => start.add(async.elapsed));
      async.flushMicrotasks();
      second.me.restore(Uint8List.fromList(List.filled(seedLen, 1)));
      async.flushMicrotasks();
      node.deliver(payloadFor(tagOf(paired), 7));
      async.flushMicrotasks();
      expect(paired.session.file.received, hasLength(3));
      second.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(
        [for (final r in second.session.file.received) r.id],
        [for (final r in paired.session.file.received) r.id],
      );
      expect(second.session.receiving.guestRead, isTrue);
      second.session.dispose();
    });
  });

  test('a phone that unpairs reads its tag\'s items as a guest, from the '
      'oldest, and keeps none twice', () {
    run((async, paired, guest, node) {
      final ids = [for (final r in paired.session.file.received) r.id];
      expect(ids, hasLength(2));
      paired.session.admin.unpair();
      async.flushMicrotasks();
      expect(paired.session.connected, isFalse);
      final before = paired.session.log.length;
      paired.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      final read = [
        for (final l in paired.session.log.skip(before))
          for (final id in ids)
            if (l.text.startsWith('Inbox: ${msgIdHex(id)}, ')) id,
      ];
      expect(read, ids);
      expect([for (final r in paired.session.file.received) r.id], ids);
      expect(paired.session.receiving.guestRead, isTrue);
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
      final first = guest.session.file.nodes.of(key).lastKept!;

      node.restartRing();
      node.deliver(payloadFor(tagOf(guest), 1));
      node.deliver(payloadFor(tagOf(guest), 2));
      node.deliver(payloadFor(tagOf(guest), 3));
      guest.session.file.nodes.of(key).lastKept = 0x0badf00d;
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(
        logOf(guest),
        contains('Inbox: 0badf00d not found, from the oldest'),
      );
      expect(readOf(guest, node), [1, 1, 2, 3]);
      expect(got(guest), [1, 2, 3]);
      expect(guest.session.file.received.first.id, first);
      expect(guest.session.notice, isNull);
      expect(guest.session.receiving.guestRead, isTrue);
      expect(
        guest.session.file.nodes.of(key).lastKept,
        idOf(node, tagOf(guest), 3),
      );
    });
  });

  test('a first write that fails with anything but 0x13: logged, the inbox '
      'not read, nothing told', () {
    run((async, paired, guest, node) {
      final key = nodeName(FakeNode.id);
      node.deliver(payloadFor(tagOf(guest), 1));
      guest.session.file.nodes.of(key).lastKept = idOf(node, tagOf(guest), 1);
      node.deliver(payloadFor(tagOf(guest), 2));
      node.nextConfirmFault = const AttException(AttError.invalidLength);
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(guest.session.connected, isTrue);
      expect(
        logOf(guest).where((l) => l.startsWith('Inbox: on from ')),
        hasLength(1),
      );
      expect(logOf(guest).where((l) => l.contains('not found')), isEmpty);
      expect(readOf(guest, node), isEmpty);
      expect(guest.session.file.received, isEmpty);
      expect(guest.session.receiving.guestRead, isFalse);
      expect(guest.session.notice, isNull);
    });
  });

  test('a guest whose Recipient write failed has no tag at the node: it '
      'writes nothing to Inbox and reads nothing', () {
    run((async, paired, guest, node) {
      final key = nodeName(FakeNode.id);
      node.deliver(payloadFor(tagOf(guest), 1));
      guest.session.file.nodes.of(key).lastKept = 0x0badf00d;
      node.guestRecipientFault = StateError('the write failed');
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(guest.session.connected, isTrue);
      final log = logOf(guest);
      expect(log, contains('Inbox: not read, no tag written'));
      expect(
        log.where((l) => l.startsWith('Inbox: ') && l.contains('0badf00d')),
        isEmpty,
      );
      expect(guest.session.file.received, isEmpty);
      expect(guest.session.receiving.guestRead, isFalse);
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
      expect(guest.session.receiving.guestRead, isFalse);
      expect(guest.session.connected, isFalse);
      expect(guest.session.notice, isNull);
      expect(
        guest.session.file.nodes.of(key).lastKept,
        idOf(node, tagOf(guest), 1),
      );

      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(readOf(guest, node), [1, 2, 3]);
      expect(got(guest), [1, 2, 3]);
      expect(guest.session.receiving.guestRead, isTrue);
    });
  });

  test('a kill between a message\'s save and its ID\'s: the message is read '
      'again and kept once', () {
    run((async, paired, guest, node) {
      final key = nodeName(FakeNode.id);
      node.deliver(payloadFor(tagOf(guest), 1));
      node.deliver(payloadFor(tagOf(guest), 2));
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      guest.session.disconnect();
      async.flushMicrotasks();
      // The kill takes the last line, the ID of 2, with it.
      final lines = guest.sessionStore.text!.split('\n')..removeLast();
      expect(lines.last, contains('"lastKept":${idOf(node, tagOf(guest), 2)}'));
      lines.removeLast();
      guest.sessionStore.text = '${lines.join('\n')}\n';
      final again = guest.again(sodium, () => start.add(async.elapsed));
      async.flushMicrotasks();
      expect(
        again.session.file.nodes.of(key).lastKept,
        idOf(node, tagOf(guest), 1),
      );
      expect(got(again), [1, 2]);
      again.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(readOf(again, node), [2]);
      expect(got(again), [1, 2]);
      expect(again.session.receiving.guestRead, isTrue);
      again.session.dispose();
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
      expect(guest.session.receiving.guestRead, isFalse);
      expect(guest.session.notice, isNull);
      final kept = idOf(node, tagOf(guest), 2);
      expect(guest.session.file.nodes.of(key).lastKept, kept);

      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(logOf(guest), contains('Inbox: on from ${msgIdHex(kept)}'));
      expect(readOf(guest, node), [1, 2, 3, 4]);
      expect(got(guest), [1, 2, 3, 4]);
      expect(guest.session.receiving.guestRead, isTrue);
      expect(guest.session.notice, isNull);
    });
  });

  test('a guest is told nothing of a fault reading its inbox, the link '
      'staying up after it: a read that fails, a keep that fails, the same '
      'message read again after its confirmation was answered 0x13; the '
      'paired phone is told', () {
    run((async, paired, guest, node) {
      node.deliver(payloadFor(tagOf(guest), 1));
      node.deliver(payloadFor(tagOf(guest), 2));
      node.guestReadFault = const AttException(AttError.invalidLength);
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(guest.session.connected, isTrue);
      expect(guest.session.file.received, isEmpty);
      expect(guest.session.receiving.guestRead, isFalse);
      expect(guest.session.notice, isNull);
      expect(logOf(guest), contains(startsWith('Reading the inbox failed')));
      guest.session.disconnect();
      async.flushMicrotasks();

      final read = guest.session.receiving.reader!;
      guest.session.receiving.reader = (m) async => throw StateError('no room');
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(guest.session.file.received, isEmpty);
      expect(guest.session.receiving.guestRead, isFalse);
      expect(guest.session.notice, isNull);
      guest.session.receiving.reader = read;
      guest.session.disconnect();
      async.flushMicrotasks();

      node.nextConfirmFault = const AttException(AttError.valueNotAllowed);
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(got(guest), [1]);
      expect(guest.session.receiving.guestRead, isFalse);
      expect(guest.session.notice, isNull);
      expect(
        logOf(guest),
        contains('Your mail could not be marked as read on the node.'),
      );

      node.nextConfirmFault = const AttException(AttError.valueNotAllowed);
      node.deliver(payloadFor(tagOf(paired), 3));
      async.flushMicrotasks();
      expect(
        paired.session.notice?.text,
        'Your mail could not be marked as read on the node.',
      );
    });
  });

  test('a 0x13 to a later confirmation, as when another phone of the '
      'person confirmed the message first: read on, the rest read in the '
      'same drain, nothing told', () {
    run((async, paired, guest, node) {
      for (var n = 1; n <= 3; n++) {
        node.deliver(payloadFor(tagOf(guest), n));
      }
      node.confirmedFirst = true;
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(readOf(guest, node), [1, 2, 3]);
      expect(got(guest), [1, 2, 3]);
      expect(guest.session.receiving.guestRead, isTrue);
      expect(guest.session.notice, isNull);

      final before = paired.session.file.received.length;
      node.deliver(payloadFor(tagOf(paired), 4));
      node.deliver(payloadFor(tagOf(paired), 5));
      node.confirmedFirst = true;
      node.deliver(payloadFor(tagOf(paired), 6));
      async.flushMicrotasks();
      expect(
        paired.session.file.received.skip(before).map((r) => r.payload[2]),
        [4, 5, 6],
      );
      expect(paired.session.inFlight, isFalse);
      expect(paired.session.notice, isNull);
    });
  });

  test('a confirmation answered 0x0E once or twice: read and confirmed '
      'again, the rest read in the same drain, nothing shown twice, '
      'nothing told', () {
    run((async, paired, guest, node) {
      for (final times in [1, 2]) {
        final before = paired.session.file.received.length;
        node.slowConfirms = times;
        node.deliver(payloadFor(tagOf(paired), 10 + times));
        node.deliver(payloadFor(tagOf(paired), 20 + times));
        async.flushMicrotasks();
        expect(
          paired.session.file.received.skip(before).map((r) => r.payload[2]),
          [10 + times, 20 + times],
        );
        expect(paired.session.notice, isNull);
      }
      expect(paired.session.status?.inbox, 0);
      for (var n = 1; n <= 2; n++) {
        node.deliver(payloadFor(tagOf(guest), n));
      }
      node.slowConfirms = 2;
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(readOf(guest, node), [1, 1, 1, 2]);
      expect(got(guest), [1, 2]);
      expect(guest.session.receiving.guestRead, isTrue);
      expect(guest.session.notice, isNull);
    });
  });

  test('a confirmation answered 0x0E every time: the drain stops after '
      '$confirmTries tries; the paired phone is told the node did not '
      'confirm in time, a guest is told nothing', () {
    run((async, paired, guest, node) {
      node.alwaysSlow = true;
      node.deliver(payloadFor(tagOf(guest), 1));
      guest.session.attach(node.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(readOf(guest, node), List.filled(confirmTries, 1));
      expect(got(guest), [1]);
      expect(guest.session.receiving.guestRead, isFalse);
      expect(guest.session.notice, isNull);
      expect(
        logOf(guest),
        contains('Your mail could not be marked as read on the node.'),
      );

      node.deliver(payloadFor(tagOf(paired), 2));
      async.flushMicrotasks();
      expect(paired.session.file.received.last.payload[2], 2);
      expect(
        paired.session.notice?.text,
        'Your mail could not be marked as read on the node.',
      );
    });
  });

  test('a guest\'s read is not held up by a read still under way on an '
      'earlier link', () {
    run((async, paired, guest, node) {
      final gate = Completer<void>();
      final read = paired.session.receiving.reader!;
      paired.session.receiving.reader = (m) async {
        await gate.future;
        await read(m);
      };
      node.deliver(payloadFor(tagOf(paired), 8));
      async.flushMicrotasks();
      expect(paired.session.inFlight, isTrue);
      paired.session.disconnect();
      async.flushMicrotasks();
      expect(paired.session.inFlight, isFalse);
      // At a stranger's public node, an item for the person's tag there.
      final other = OtherNode(
        now: () => start.add(async.elapsed),
        sodium: sodium,
        app: guest.me.identity,
      )..ring.clear();
      final tag = recipientTag(sodium, paired.me.identity, OtherNode.otherId);
      other.deliver(payloadFor(tag, 9));
      paired.session.receiving.reader = read;
      paired.session.attach(other.connectGuest(), guest: true);
      async.flushMicrotasks();
      expect(
        paired.session.file.received.map((r) => r.payload[2]),
        contains(9),
      );
      expect(paired.session.receiving.guestRead, isTrue);
      gate.complete();
      async.flushMicrotasks();
      other.dispose();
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
