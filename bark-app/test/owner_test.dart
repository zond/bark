// The home's owner against the fake node, whose home away answers the
// owner's commands as a home does: a contact given a home and told, the
// same key used again after a lost answer; the people listed, one
// removed, the mark handed on and then refused; a home given used, with
// its key; the person's home named after a restore from the words, and
// one that does not answer changing nothing; a home that says it was
// removed, fetched from or named, and one that stays silent; and the
// seat taken at the home by writing Home again.

import 'dart:typed_data';

import 'package:bark_app/app.dart';
import 'package:bark_app/app_layer.dart';
import 'package:bark_app/contacts.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/me.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/sending.dart';
import 'package:bark_app/session.dart';
import 'package:bark_app/store.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';

import 'fake_ble.dart';
import 'fake_node.dart';

void main() {
  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());
  final start = DateTime.utc(2026, 11, 21);

  /// The person's home away from the fake node, with their own key.
  final away = Address(Position.fromDegrees(50.5, 30.5), [9, 9, 9, 9, 9, 9]);

  /// An app connected to the fake node.
  void run(void Function(FakeAsync, AppModel) body) {
    fakeAsync((async) {
      DateTime now() => start.add(async.elapsed);
      final app = AppModel(
        sodium: sodium,
        me: Me(MemoryStore(), sodium, now),
        session: Session(store: MemoryStore(), now: now),
        contacts: Contacts(MemoryStore()),
        now: now,
      );
      app.load();
      async.flushMicrotasks();
      app.connectFake();
      async.flushMicrotasks();
      body(async, app);
      app.disposeWithNode();
    });
  }

  String? said(FakeAsync async, Future<String> f) {
    String? r;
    f.then((v) => r = v);
    async.flushMicrotasks();
    return r;
  }

  /// Long enough for a fetch to go, given back or not, and its answer.
  const answered = Duration(minutes: 1);

  /// The news the home's answer brought, taken.
  String? news(AppModel app) {
    final n = app.mailbox.news;
    app.mailbox.news = null;
    return n;
  }

  List<Outcome?> outcomes(FakeNode f) => [
    for (final (c, o) in f.commands)
      if (c != null) o,
  ];

  test('the owner shares their home: the home takes a key made for the '
      'contact, then the contact is sent it; asked again, the same key', () {
    run((async, app) {
      final f = app.fakeNode!;
      said(async, app.home.makeHome(app.session.address!));
      final home = app.me.home!;
      expect(app.owner.isOwner, isTrue);
      final friend = app.contacts.list.single;
      expect(
        said(async, app.owner.shareHome(friend)),
        'Sent to your home; its answer comes with your mail',
      );
      final share = app.contacts.byKey(friend.key)!.share!;
      expect(share.home.toString(), home.toString());
      async.elapse(answered);
      expect(outcomes(f), [Outcome.ok]);
      final added = f.homeRecords.last;
      expect(hex(added.key), hex(share.key));
      expect(added.tag, recipientTag(sodium, friend.card.identity, home.id));
      expect(added.name, 'Fake friend');
      expect(news(app), 'Fake friend has a home at yours now. They are told');
      final gifts = app.session.file.outbox.whereType<OutHome>();
      final pair = SivKeys.pair(
        sodium,
        app.me.identity,
        f.friend.pair.secretKey,
      );
      final (_, rs) = readPlain(openBox(pair, gifts.single.payload));
      final g = rs.single as HomeRecord;
      expect(
        (g.home.toString(), hex(g.key)),
        (home.toString(), hex(share.key)),
      );

      // A lost answer: asked again, the same key, which the home holds.
      said(async, app.owner.shareHome(friend));
      async.elapse(answered);
      expect(outcomes(f), [Outcome.ok, Outcome.already]);
      expect(hex(app.contacts.byKey(friend.key)!.share!.key), hex(share.key));
      expect(f.homeRecords.length, 2);
      expect(gifts.length, 2);
    });
  });

  test('a summary read again after its confirmation was lost is taken once: '
      'the contact is sent the home once', () {
    run((async, app) {
      final f = app.fakeNode!;
      said(async, app.home.makeHome(app.session.address!));
      final friend = app.contacts.list.single;
      said(async, app.owner.shareHome(friend));
      // The summary is kept, and the link fails before its confirmation.
      f.nextConfirmFault = StateError('the link ended');
      async.elapse(answered);
      final gifts = app.session.file.outbox.whereType<OutHome>();
      expect(gifts.length, 1);
      expect(news(app), 'Fake friend has a home at yours now. They are told');
      app.session.disconnect();
      async.flushMicrotasks();
      app.connectFake();
      async.elapse(answered);
      expect(gifts.length, 1);
      expect(news(app), isNull);
    });
  });

  test('away, the owner lists the people, removes one, hands the mark on, '
      'and is then refused', () {
    run((async, app) {
      final f = app.fakeNode!;
      app.me.setHome(away);
      async.flushMicrotasks();
      expect(app.owner.isOwner, isFalse);
      // The summary says so.
      said(async, app.mailbox.checkNow());
      async.elapse(answered);
      expect(app.owner.isOwner, isTrue);
      f.homeRecords.addAll([
        FakeHomeRecord(2, List.filled(32, 2), tag: 5, name: 'Bo'),
        FakeHomeRecord(3, List.filled(32, 3), tag: 6, name: 'Cy'),
      ]);
      said(async, app.owner.askList());
      async.elapse(answered);
      expect(app.owner.listed!.map((r) => (r.name, r.mine, r.owner)), [
        ('Me', true, true),
        ('Bo', false, false),
        ('Cy', false, false),
      ]);
      final [_, bo, cy] = app.owner.listed!;

      said(async, app.owner.removeHome(cy));
      async.elapse(answered);
      expect(news(app), 'Removed from your home');
      expect(app.owner.listed!.map((r) => r.name), ['Me', 'Bo']);
      expect(f.homeRecords.map((r) => r.name), ['Me', 'Bo']);

      said(async, app.owner.handOver(bo));
      async.elapse(answered);
      expect(news(app), 'Bo is your home\'s owner now');
      expect(app.owner.isOwner, isFalse);
      expect(f.homeRecords.map((r) => r.owner), [false, true]);

      // A command now is refused: the mark has gone.
      said(async, app.owner.removeHome(bo));
      async.elapse(answered);
      expect(news(app), 'Your home says you are not its owner');
      expect(f.homeRecords.length, 2);
    });
  });

  test('a home given is used with its key: the card changes, a fetch with '
      'that key goes, and the home before is left', () {
    run((async, app) {
      final f = app.fakeNode!;
      said(async, app.home.makeHome(app.session.address!));
      final before = app.me.home!;
      final friend = app.contacts.list.single;
      final given = Address(Position.fromDegrees(50.6, 30.6), [
        7,
        7,
        7,
        7,
        7,
        7,
      ]);
      final key = Uint8List.fromList(List.filled(32, 0x42));
      final pair = SivKeys.pair(
        sodium,
        app.me.identity,
        f.friend.pair.secretKey,
      );
      f.deliver(
        sealBox(
          pair,
          recipientTag(sodium, app.me.identity, f.nodeId),
          writePlain(
            Header(greater(f.friend.identity, app.me.identity), 999999),
            [HomeRecord(given, key)],
          ),
        ),
      );
      async.flushMicrotasks();
      final g = app.contacts.byKey(friend.key)!.gift!;
      expect((g.home.toString(), hex(g.key)), (given.toString(), hex(key)));

      f.homeRecords.add(FakeHomeRecord(5, key, name: 'Me too'));
      final cards = app.session.file.outbox.whereType<OutCard>();
      final sent = cards.length;
      expect(
        said(async, app.home.useGift(app.contacts.byKey(friend.key)!)),
        '${nodeLabel(given.id)} is your home. Your old home sends you its '
        'mail, then forgets you.',
      );
      expect(app.me.home.toString(), given.toString());
      expect(hex(app.me.givenKey!), hex(key));
      expect(hex(app.me.mailboxKey.extractBytes()), hex(key));
      expect(app.contacts.byKey(friend.key)!.gift, isNull);
      expect(cards.length, sent + 1);
      expect(app.me.leaving!.home.toString(), before.toString());
      // The fetch from the home given goes once the node has taken the
      // fetch to the home before: the app holds at most one it has not.
      async.elapse(const Duration(seconds: 5));
      final toGiven = app.session.file.outbox.whereType<OutFetch>().where(
        (o) => o.dst.toString() == given.toString(),
      );
      final k = SecureKey.fromList(sodium, key);
      expect(
        Fetch.open(sodium, k, given.id, toGiven.single.payload).sent,
        isPositive,
      );
      k.dispose();
      async.elapse(const Duration(minutes: 3));
      expect(toGiven.single.answered, isTrue);
      expect(app.owner.isOwner, isFalse);
      expect(app.me.leaving, isNull);
      // Kept with the person, for the next start.
      expect((app.me.store as MemoryStore).state!['homeKey'], hex(key));
    });
  });

  test('use my existing home: a fetch with the identity\'s key, its summary '
      'makes it the home; no answer changes nothing', () {
    run((async, app) {
      final f = app.fakeNode!;
      f.homeAnswers = false;
      expect(
        said(async, app.home.tryHome(away)),
        'Asking ${nodeLabel(away.id)} for your mail',
      );
      expect(app.home.tried!.over, isFalse);
      async.elapse(Sending.fetchAnswerWait);
      async.elapse(const Duration(seconds: 1));
      expect(app.home.tried!.over, isTrue);
      expect(app.me.home, isNull);

      f.homeAnswers = true;
      said(async, app.home.tryHome(away));
      async.elapse(answered);
      expect(app.me.home.toString(), away.toString());
      expect(app.me.givenKey, isNull);
      expect(app.owner.isOwner, isTrue);
      expect(app.home.tried, isNull);
      expect(news(app), '${nodeLabel(away.id)} is your home');
    });
  });

  test('use my existing home with no node linked: it waits, said so, and '
      'goes from the next node, whose answer makes it the home', () {
    run((async, app) {
      app.session.disconnect();
      async.flushMicrotasks();
      final fetches = app.session.file.outbox.whereType<OutFetch>();
      final waits =
          'Waiting for a node to ask ${nodeLabel(away.id)} for your '
          'mail';
      expect(said(async, app.home.tryHome(away)), waits);
      expect(fetches, isEmpty);
      final t = app.home.tried!;
      expect(
        (t.home.toString(), t.waits, t.over),
        (away.toString(), true, false),
      );
      app.connectFake();
      async.flushMicrotasks();
      expect(fetches.single.dst.toString(), away.toString());
      expect(app.home.tried!.waits, isFalse);
      async.elapse(answered);
      expect(app.me.home.toString(), away.toString());
      expect(app.home.tried, isNull);
      expect(news(app), '${nodeLabel(away.id)} is your home');
    });
  });

  test('a command with no node linked waits and goes from the next node, '
      'fetching the mail too', () {
    run((async, app) {
      final f = app.fakeNode!;
      app.me.setHome(away);
      async.flushMicrotasks();
      said(async, app.mailbox.checkNow());
      async.elapse(answered);
      expect(app.owner.isOwner, isTrue);
      f.homeRecords.add(
        FakeHomeRecord(2, List.filled(32, 2), tag: 5, name: 'Bo'),
      );
      app.session.disconnect();
      async.flushMicrotasks();
      final fetches = app.session.file.outbox.whereType<OutFetch>();
      final before = fetches.length;
      expect(
        said(async, app.owner.askList()),
        'Your request waits for a node, then goes to your home',
      );
      // Check now too waits, in the same fetch.
      said(async, app.mailbox.checkNow());
      expect((app.mailbox.commandWaits, app.mailbox.fetchQueued), (true, true));
      expect(fetches.length, before);
      app.connectFake();
      async.flushMicrotasks();
      expect(fetches.length, before + 1);
      expect(fetches.last.command, isNotNull);
      expect(
        (app.mailbox.commandWaits, app.mailbox.fetchQueued, app.me.fetchQueued),
        (false, false, false),
      );
      async.elapse(answered);
      expect(app.owner.listed!.map((r) => r.name), ['Me', 'Bo']);
      expect(fetches.length, before + 1);
    });
  });

  test('a command while a fetch waits for its node to take it waits too, '
      'said so, and goes once the node has taken the fetch before', () {
    run((async, app) {
      final f = app.fakeNode!;
      app.me.setHome(away);
      async.flushMicrotasks();
      said(async, app.mailbox.checkNow());
      async.elapse(answered);
      expect(app.owner.isOwner, isTrue);
      f.homeRecords.add(
        FakeHomeRecord(2, List.filled(32, 2), tag: 5, name: 'Bo'),
      );
      final fetches = app.session.file.outbox.whereType<OutFetch>();
      // The node takes nothing while it hears no neighbour: Check now's
      // fetch is not taken.
      f.loseNeighbours();
      async.flushMicrotasks();
      said(async, app.mailbox.checkNow());
      async.elapse(const Duration(seconds: 5));
      final untaken = app.session.sending.fetchUntaken;
      expect(untaken, isNotNull);
      final before = fetches.length;
      expect(
        said(async, app.owner.askList()),
        'Your request waits for a node, then goes to your home',
      );
      async.elapse(const Duration(seconds: 5));
      // The app holds at most one fetch its node has not taken.
      expect(fetches.length, before);
      expect(fetches.where((o) => o.command != null), isEmpty);
      expect(app.mailbox.commandWaits, isTrue);
      f.hearNeighbour();
      async.elapse(answered);
      expect(untaken!.state, OutState.taken);
      expect(fetches.where((o) => o.command != null), hasLength(1));
      expect(app.mailbox.commandWaits, isFalse);
      expect(app.owner.listed!.map((r) => r.name), ['Me', 'Bo']);
    });
  });

  test('a home given while a fetch waits for its node to take it: the '
      'fetch from the new home waits, and goes once the node has taken '
      'the fetch before', () {
    run((async, app) {
      final f = app.fakeNode!;
      final given = Address(Position.fromDegrees(50.6, 30.6), [
        7,
        7,
        7,
        7,
        7,
        7,
      ]);
      final key = Uint8List.fromList(List.filled(32, 0x42));
      final friend = app.contacts.list.single;
      app.contacts.put(friend.copyWith(gift: (home: given, key: key)));
      async.flushMicrotasks();
      final fetches = app.session.file.outbox.whereType<OutFetch>();
      Iterable<OutFetch> toGiven() =>
          fetches.where((o) => o.dst.toString() == given.toString());
      // A home named, whose fetch the node does not take while it hears no
      // neighbour.
      f.loseNeighbours();
      async.flushMicrotasks();
      said(async, app.home.tryHome(away));
      async.elapse(const Duration(seconds: 5));
      final untaken = app.session.sending.fetchUntaken;
      expect(untaken?.dst.toString(), away.toString());
      said(async, app.home.useGift(app.contacts.byKey(friend.key)!));
      async.elapse(const Duration(seconds: 5));
      // The app holds at most one fetch its node has not taken.
      expect(toGiven(), isEmpty);
      expect(app.me.fetchQueued, isTrue);
      f.hearNeighbour();
      async.elapse(answered);
      expect(untaken!.state, OutState.taken);
      expect(toGiven(), hasLength(1));
      expect(app.me.fetchQueued, isFalse);
    });
  });

  test('an ask that waits goes once it no longer means what was asked: a '
      'home set, the home changed, the identity replaced', () {
    run((async, app) {
      final other = Address(Position.fromDegrees(50.7, 30.7), [
        8,
        8,
        8,
        8,
        8,
        8,
      ]);
      final fetches = app.session.file.outbox.whereType<OutFetch>();
      void unlinked() {
        app.session.disconnect();
        async.flushMicrotasks();
      }

      // A home named, then one set another way.
      unlinked();
      said(async, app.home.tryHome(away));
      expect(app.home.tried!.waits, isTrue);
      app.me.setHome(other);
      async.flushMicrotasks();
      expect(app.home.tried, isNull);
      expect(app.mailbox.commandWaits, isFalse);
      app.connectFake();
      async.flushMicrotasks();
      expect(fetches, isEmpty);
      expect(
        app.session.log.map((l) => l.text),
        contains('Fetch: an ask dropped, as the home or identity changed'),
      );

      // A command for a home the person no longer has.
      unlinked();
      said(async, app.owner.askList());
      expect(app.mailbox.commandWaits, isTrue);
      app.me.setHome(away);
      async.flushMicrotasks();
      expect(
        (app.mailbox.commandWaits, app.mailbox.fetchQueued),
        (false, false),
      );
      app.connectFake();
      async.flushMicrotasks();
      expect(fetches, isEmpty);

      // A home named by the identity replaced.
      unlinked();
      app.me.setHome(null);
      async.flushMicrotasks();
      said(async, app.home.tryHome(away));
      expect(app.home.tried!.waits, isTrue);
      app.me.restore(Uint8List.fromList(List.filled(16, 3)));
      async.flushMicrotasks();
      expect(app.home.tried, isNull);
      app.connectFake();
      async.flushMicrotasks();
      expect(fetches, isEmpty);
    });
  });

  test('a home that says it was removed: no home, the person told, and the '
      'card without it goes to the contacts', () {
    run((async, app) {
      final f = app.fakeNode!;
      app.me.setHome(away);
      async.flushMicrotasks();
      f.removedRecords.add(f.homeRecords.removeAt(0));
      final cards = app.session.file.outbox.whereType<OutCard>();
      final sent = cards.length;
      said(async, app.mailbox.checkNow());
      async.elapse(answered);
      expect(f.commands.single, (null, Outcome.removed));
      expect(app.me.home, isNull);
      expect(app.session.notice?.text, contains('no longer keeps your mail'));
      expect(app.session.sending.fetchWaiting, isNull);
      expect(cards.length, sent + 1);
    });
  });

  test('use my existing home, removed there: told so, and nothing changes', () {
    run((async, app) {
      final f = app.fakeNode!;
      f.removedRecords.add(f.homeRecords.removeAt(0));
      said(async, app.home.tryHome(away));
      async.elapse(answered);
      expect(app.me.home, isNull);
      expect(app.home.tried, isNull);
      expect(
        app.session.notice?.text,
        '${nodeLabel(away.id)} does not keep your mail. Nothing changed.',
      );
    });
  });

  test('a home that did not answer the last fetch is said so in Settings, '
      'until one is answered', () {
    run((async, app) {
      final f = app.fakeNode!;
      app.me.setHome(away);
      async.flushMicrotasks();
      f.homeAnswers = false;
      said(async, app.mailbox.checkNow());
      async.elapse(Sending.fetchAnswerWait - const Duration(seconds: 1));
      expect(app.mailbox.homeSilent, isFalse);
      expect(news(app), isNull);
      async.elapse(const Duration(seconds: 2));
      expect(app.mailbox.homeSilent, isTrue);
      // Said in Settings alone: the app fetched by itself meanwhile.
      expect(news(app), isNull);
      expect(app.me.home.toString(), away.toString(), reason: 'no change');
      f.homeAnswers = true;
      said(async, app.mailbox.checkNow());
      async.elapse(answered);
      expect(app.mailbox.homeSilent, isFalse);
    });
  });

  test('away, the app fetches by itself ten minutes after the person '
      'stops, and not again while nothing changes', () {
    run((async, app) {
      app.me.setHome(away);
      async.flushMicrotasks();
      final fetches = app.session.file.outbox.whereType<OutFetch>();
      async.elapse(const Duration(minutes: 9, seconds: 50));
      expect(fetches, isEmpty);
      async.elapse(const Duration(seconds: 70));
      expect(fetches.single.dst.toString(), away.toString());
      async.elapse(answered);
      expect(fetches.single.answered, isTrue);
      expect(news(app), isNull, reason: 'told only after Check now');
      async.elapse(const Duration(hours: 1));
      expect(fetches.length, 1);
    });
  });

  test('at the home with no owner, Become owner writes Home again and takes '
      'the seat', () {
    run((async, app) {
      final f = app.fakeNode!;
      said(async, app.home.makeHome(app.session.address!));
      f.mineOwner = false;
      f.changed();
      async.flushMicrotasks();
      expect(app.owner.isOwner, isFalse);
      expect(said(async, app.owner.becomeOwner()), 'You are its owner');
      expect(f.mineOwner, isTrue);
      expect(app.owner.isOwner, isTrue);
      expect(app.me.owner, isTrue);
    });
  });
}
