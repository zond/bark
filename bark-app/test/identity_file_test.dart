// The identity file: sealed under a password by Argon2id and opened again,
// refused for a wrong password, a changed byte, another file and another
// layout; and a person moved from one phone to another, with their
// messages and without, their home's key and the nodes to pair again.

import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:bark_app/app.dart';
import 'package:bark_app/app_layer.dart' show Came, Keys, seedLen;
import 'package:bark_app/contacts.dart';
import 'package:bark_app/identity_file.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/me.dart';
import 'package:bark_app/message_file.dart';
import 'package:bark_app/received.dart';
import 'package:bark_app/session.dart';
import 'package:bark_app/alerts.dart';
import 'package:bark_app/store.dart';
import 'package:bark_app/ui/settings_screen.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';

import 'fake_ble.dart';
import 'fake_node.dart';

/// The phone's file dialogs: what was saved, and the file to open.
class FileNotifier extends NoNotifier {
  final List<(String, Uint8List)> saved = [];
  Uint8List? toOpen;
  @override
  Future<bool> saveFile(String name, Uint8List bytes) async {
    saved.add((name, bytes));
    return true;
  }

  @override
  Future<Uint8List?> openFile() async => toOpen;
}

void main() {
  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());
  final start = DateTime.utc(2026, 11, 21);

  /// A key of the password and salt made at once, for the tests that run
  /// in fake time, where another isolate's answer never comes; Argon2id
  /// itself is tried apart.
  Future<Uint8List> quickKey(String password, Uint8List salt) async =>
      sodium.crypto.genericHash(
        message: Uint8List.fromList([...utf8.encode(password), ...salt]),
        outLen: 32,
      );

  IdentityFile small({Uint8List? key}) {
    final seed = Uint8List.fromList(List.generate(seedLen, (i) => i));
    final home = Address.parse('01020304050607fa4e00000001')!;
    return IdentityFile(
      seed: seed,
      name: 'Ann',
      home: (
        address: home,
        key: key ?? Keys.fromSeed(sodium, seed).mailbox.extractBytes(),
      ),
      nodeAddress: home,
      nodeAt: 100,
      cardTime: 5,
      cardSentTime: 4,
      lastSent: 1234,
      backedUp: true,
      remaining: 2,
      rounds: [1200, 1100],
      contacts: const [],
      archived: const {},
      nodes: const [(name: 'bark-fa4e00000001', paired: true, lastKept: 7)],
      messages: null,
    );
  }

  group('the file', () {
    test('its key is Argon2id of 3 passes over 64 MiB', () async {
      // Checked against another implementation of Argon2id, 2026-11-21.
      final k = await argon2id(
        'pw',
        Uint8List.fromList(List.generate(saltLen, (i) => i)),
      );
      expect(
        hex(k),
        '62a65cfabb64dad458d4ae255b15e2a90e938a1f5e81b171ad928a6848af870c',
      );
    });

    test('opens under its password by Argon2id', () async {
      final f = await small().seal(sodium, argon2id, 'correct horse');
      expect(f.sublist(0, magic.length), magic);
      expect(f[magic.length], identityFileVersion);
      final o = await IdentityFile.open(sodium, argon2id, 'correct horse', f);
      expect(jsonEncode(o.toJson()), jsonEncode(small().toJson()));
      await expectLater(
        IdentityFile.open(sodium, argon2id, 'wrong horse', f),
        throwsA(isA<WrongPassword>()),
      );
    });

    test('two saves of one person differ, by their salt and nonce', () async {
      final a = await small().seal(sodium, quickKey, 'pw');
      final b = await small().seal(sodium, quickKey, 'pw');
      expect(a, isNot(b));
    });

    test('a changed byte anywhere, header or contents, fails', () async {
      final f = await small().seal(sodium, quickKey, 'pw');
      for (final i in [
        magic.length + 1,
        headerLen - 1,
        headerLen,
        f.length - 1,
      ]) {
        final d = Uint8List.fromList(f)..[i] ^= 1;
        await expectLater(
          IdentityFile.open(sodium, quickKey, 'pw', d),
          throwsA(isA<WrongPassword>()),
          reason: 'byte $i',
        );
      }
      await expectLater(
        IdentityFile.open(sodium, quickKey, 'pw', f.sublist(0, headerLen + 3)),
        throwsA(isA<WrongPassword>()),
      );
    });

    test('another file is not one', () async {
      for (final other in [
        Uint8List(0),
        Uint8List.fromList(magic),
        Uint8List.fromList(utf8.encode('{"version":1}')),
      ]) {
        await expectLater(
          IdentityFile.open(sodium, quickKey, 'pw', other),
          throwsA(isA<NotAnIdentityFile>()),
        );
      }
    });

    test('a file of another layout version is refused as such', () async {
      final f = await small().seal(sodium, quickKey, 'pw');
      final later = Uint8List.fromList(f)
        ..[magic.length] = identityFileVersion + 1;
      await expectLater(
        IdentityFile.open(sodium, quickKey, 'pw', later),
        throwsA(isA<OtherLayout>()),
      );
      expect('${const OtherLayout()}', contains('another version'));
    });

    test('a file of version 1, whose nodes held an item number in the '
        'ring, opens with its nodes and no message ID kept', () async {
      final j = small().toJson();
      j['nodes'] = [
        {'name': 'bark-fa4e00000001', 'paired': true, 'ringAfter': 7},
        {'name': 'bark-fa4e00000002', 'paired': false, 'ringAfter': 9},
      ];
      final salt = sodium.randombytes.buf(saltLen);
      final nonce = sodium.randombytes.buf(fileNonceLen);
      final header = Uint8List.fromList([...magic, 1, ...salt, ...nonce]);
      final k = SecureKey.fromList(sodium, await quickKey('pw', salt));
      final file = Uint8List.fromList([
        ...header,
        ...sodium.crypto.aeadXChaCha20Poly1305IETF.encrypt(
          message: utf8.encode(jsonEncode(j)),
          additionalData: header,
          nonce: nonce,
          key: k,
        ),
      ]);
      k.dispose();
      final o = await IdentityFile.open(sodium, quickKey, 'pw', file);
      expect(o.nodes, [
        (name: 'bark-fa4e00000001', paired: true, lastKept: null),
        (name: 'bark-fa4e00000002', paired: false, lastKept: null),
      ]);
    });

    test('messages saved while bark.json was of version 4 read, of a file '
        'of layout 2 with none taken; those of a version this app does not '
        'know are refused', () {
      final f = small();
      final j = IdentityFile(
        seed: f.seed,
        name: f.name,
        home: f.home,
        nodeAddress: f.nodeAddress,
        nodeAt: f.nodeAt,
        cardTime: f.cardTime,
        cardSentTime: f.cardSentTime,
        lastSent: f.lastSent,
        backedUp: f.backedUp,
        remaining: f.remaining,
        rounds: f.rounds,
        contacts: f.contacts,
        archived: f.archived,
        nodes: f.nodes,
        messages: (
          outbox: const [],
          received: [
            Received(1, [1, 2], start, from: 'ab', sent: 3, body: 'hi'),
          ],
          reactionsUsed: const {'👍': 1},
          taken: const {'00ff'},
        ),
      ).toJson();
      final m = j['messages'] as Map<String, dynamic>;
      expect(m['version'], MessageFile.version);
      final now = IdentityFile.fromJson(
        jsonDecode(jsonEncode(j)) as Map<String, dynamic>,
      );
      expect(now.messages!.taken, {'00ff'});
      m['version'] = 4;
      m.remove('taken');
      final old = IdentityFile.fromJson(
        jsonDecode(jsonEncode(j)) as Map<String, dynamic>,
        version: 2,
      );
      expect(old.messages!.received.single.body, 'hi');
      expect(old.messages!.reactionsUsed, {'👍': 1});
      expect(old.messages!.taken, isEmpty);
      m['version'] = 3;
      expect(() => IdentityFile.fromJson(j), throwsA(isA<OtherLayout>()));
      m['version'] = MessageFile.version + 1;
      expect(() => IdentityFile.fromJson(j), throwsA(isA<OtherLayout>()));
    });

    test('a home with a key the identity does not make, a given one, opens '
        'with that key; one of another length does not', () async {
      final given = Uint8List.fromList(List.filled(32, 7));
      final f = await small(key: given).seal(sodium, quickKey, 'pw');
      final o = await IdentityFile.open(sodium, quickKey, 'pw', f);
      expect(o.home!.key, given);
      final short = await small(key: Uint8List(31))
          .seal(sodium, quickKey, 'pw');
      await expectLater(
        IdentityFile.open(sodium, quickKey, 'pw', short),
        throwsA(isA<OtherLayout>()),
      );
    });
  });

  group('moving to a new phone', () {
    AppModel phone(DateTime Function() now) => AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, now),
      session: Session(store: MemoryStore(), now: now),
      contacts: Contacts(MemoryStore()),
      now: now,
      passwordKey: quickKey,
    );

    /// The old phone, with a name, its home at the fake node and the fake
    /// friend's two first messages; and a new phone, of another identity.
    void run(void Function(FakeAsync, AppModel old, AppModel fresh) body) {
      fakeAsync((async) {
        DateTime now() => start.add(async.elapsed);
        final old = phone(now);
        final fresh = phone(now);
        old.load();
        fresh.load();
        async.flushMicrotasks();
        old.me.setName('Ann');
        old.connectFake();
        async.flushMicrotasks();
        old.mailbox.makeHome(old.session.address!);
        async.elapse(const Duration(seconds: 2));
        expect(old.contacts.list, hasLength(1));
        expect(old.session.file.received, isNotEmpty);
        body(async, old, fresh);
        old.disposeWithNode();
        fresh.dispose();
      });
    }

    T done<T>(FakeAsync async, Future<T> f) {
      T? r;
      Object? e;
      f.then(
        (v) {
          r = v;
        },
        onError: (Object x) {
          e = x;
        },
      );
      async.flushMicrotasks();
      if (e != null) throw e!;
      return r as T;
    }

    test('with the messages: the same person, contacts and texts; no place '
        'the old phone took', () {
      run((async, old, fresh) {
        final home = old.me.home!;
        done(async, old.me.fetched(old.me.lastSent + 1, home));
        done(async, old.me.took(old.me.lastSent + 1, 1));
        expect(old.me.cameAt(home), Came(old.me.lastSent + 1, 1));
        final file = done(async, old.moving.identityFile('pw', messages: true));
        done(async, fresh.moving.restoreFile(file, 'pw'));
        // Its first fetch names no round: a place would confirm what the
        // file may not hold.
        expect(fresh.me.rounds, old.me.rounds);
        expect(fresh.me.cameAt(home), Came.none);
        expect(fresh.me.key, old.me.key);
        expect(fresh.me.name, 'Ann');
        expect(fresh.me.lastSent, old.me.lastSent);
        expect(fresh.me.card.toText(), old.me.card.toText());
        expect(
          jsonEncode([for (final c in fresh.contacts.list) c.toJson()]),
          jsonEncode([for (final c in old.contacts.list) c.toJson()]),
        );
        expect(
          jsonEncode([for (final r in fresh.session.file.received) r.toJson()]),
          jsonEncode([for (final r in old.session.file.received) r.toJson()]),
        );
        expect(
          fresh.session.file.outbox,
          hasLength(old.session.file.outbox.length),
        );
        // Kept in the new phone's own files.
        expect((fresh.me.store as MemoryStore).state!['name'], 'Ann');
      });
    });

    test('with the messages, the payloads taken: one that comes again is '
        'not shown twice', () {
      run((async, old, fresh) {
        final taken = {...old.session.file.taken};
        expect(taken, isNotEmpty);
        final file = done(async, old.moving.identityFile('pw', messages: true));
        done(async, fresh.moving.restoreFile(file, 'pw'));
        expect(fresh.session.file.taken, taken);
        final before = fresh.session.file.received.length;
        // The home sends again what the old phone took and did not confirm.
        for (final r in [
          ...old.session.file.received.where((r) => !r.mailbox),
        ]) {
          done(async, fresh.messenger.receive(InboxMessage(r.id, r.payload)));
        }
        expect(fresh.session.file.received, hasLength(before));
        // Kept in the new phone's file.
        final again = Session(store: fresh.session.file.store, now: fresh.now);
        again.load();
        async.flushMicrotasks();
        expect(again.file.taken, taken);
        again.dispose();
      });
    });

    test('a home someone gave keeps the key given, kept on the new phone', () {
      run((async, old, fresh) {
        final given = Uint8List.fromList(List.filled(32, 7));
        final home = Address.parse('01020304050607fa4e00000009')!;
        done(async, old.me.setHome(home, key: given));
        final file = done(
          async,
          old.moving.identityFile('pw', messages: false),
        );
        done(async, fresh.moving.restoreFile(file, 'pw'));
        expect(fresh.me.home.toString(), home.toString());
        expect(fresh.me.givenKey, given);
        expect(fresh.me.mailboxKey.extractBytes(), given);
        expect((fresh.me.store as MemoryStore).state!['homeKey'], hex(given));
      });
    });

    test('without the messages: none, the contacts still there', () {
      run((async, old, fresh) {
        final file = done(
          async,
          old.moving.identityFile('pw', messages: false),
        );
        done(async, fresh.moving.restoreFile(file, 'pw'));
        expect(fresh.me.key, old.me.key);
        expect(fresh.contacts.list, hasLength(1));
        expect(fresh.session.file.received, isEmpty);
        expect(fresh.session.file.outbox, isEmpty);
      });
    });

    test('the home and its key survive, its node to pair again', () {
      run((async, old, fresh) {
        final file = done(
          async,
          old.moving.identityFile('pw', messages: false),
        );
        done(async, fresh.moving.restoreFile(file, 'pw'));
        final home = nodeName(FakeNode.id);
        expect(fresh.me.home.toString(), old.me.home.toString());
        expect(fresh.links.homeName, home);
        expect(fresh.me.keys.mailbox.extractBytes(), old.fakeNode!.homeKey);
        // The identity's own key is not kept as a given one.
        expect(fresh.me.givenKey, isNull);
        final r = fresh.session.file.nodes[home]!;
        expect((r.paired, r.lost), (true, true));
        expect(fresh.session.file.nodes.own, isEmpty);
        expect(fresh.session.file.nodes.lost, {home});
        // Kept as such across a restart.
        final again = Session(store: fresh.session.file.store, now: fresh.now);
        again.load();
        async.flushMicrotasks();
        expect(again.file.nodes[home]!.lost, isTrue);
        again.dispose();
        // Pairing anew makes it the phone's own again.
        done(async, fresh.session.admin.setPaired(home));
        expect(fresh.session.file.nodes[home]!.lost, isFalse);
        expect(fresh.session.file.nodes.own, {home});
      });
    });

    test('restored on the phone the pairing was made on, the node is its '
        'own once heard', () {
      run((async, old, fresh) {
        final file = done(
          async,
          old.moving.identityFile('pw', messages: false),
        );
        done(async, old.session.disconnect());
        done(async, fresh.moving.restoreFile(file, 'pw'));
        final home = nodeName(FakeNode.id);
        expect(fresh.session.file.nodes[home]!.moved, isTrue);
        // Android holds the bond, as the fake Bluetooth does.
        expect(old.fakeBle!.bonds, {fakeDevice});
        fresh.links.scan();
        async.elapse(const Duration(seconds: 1));
        expect(fresh.session.file.nodes.own, {home});
        expect(fresh.session.file.nodes[home]!.moved, isFalse);
        expect(old.fakeBle!.bonds, {fakeDevice});
        done(async, fresh.links.stopScan());
      });
    });

    test('restored on another phone, the node heard stays to pair again', () {
      run((async, old, fresh) {
        final file = done(
          async,
          old.moving.identityFile('pw', messages: false),
        );
        done(async, old.session.disconnect());
        done(async, fresh.moving.restoreFile(file, 'pw'));
        final home = nodeName(FakeNode.id);
        old.fakeBle!.bonds.clear();
        fresh.links.scan();
        async.elapse(const Duration(seconds: 1));
        expect(fresh.session.file.nodes.lost, {home});
        expect(fresh.session.file.nodes[home]!.moved, isFalse);
        done(async, fresh.links.stopScan());
      });
    });

    test('restoring from words ends the link and drops the home, which were '
        'the identity replaced\'s', () {
      run((async, old, fresh) {
        expect(old.me.home, isNotNull);
        expect(old.session.connected, isTrue);
        final seed = Uint8List.fromList(List.generate(seedLen, (i) => 9 + i));
        done(async, old.moving.restoreWords(seed));
        expect(old.session.connected, isFalse);
        expect(old.me.key, hex(Keys.fromSeed(sodium, seed).identity));
        expect(old.me.home, isNull);
        expect(old.me.givenKey, isNull);
        expect(old.me.owner, isFalse);
        expect(old.me.leaving, isNull);
      });
    });

    test('restoring from words forgets what the identity replaced read as a '
        'guest, and saves it so', () {
      run((async, old, fresh) {
        const name = 'bark-0ce400000002';
        old.session.file.nodes.of(name)
          ..lastKept = 0x1234
          ..ringReadAt = start;
        done(async, old.session.file.save(state: true));
        String stored() => (old.session.file.store as MemoryStore).text!;
        expect(stored(), contains('"lastKept":4660'));
        final seed = Uint8List.fromList(List.generate(seedLen, (i) => 9 + i));
        done(async, old.moving.restoreWords(seed));
        expect(old.session.file.nodes[name]!.lastKept, isNull);
        expect(old.session.file.nodes[name]!.ringReadAt, isNull);
        final lastState = stored()
            .split('\n')
            .lastWhere((l) => l.contains('"state"'));
        expect(lastState, isNot(contains('lastKept')));
      });
    });

    test('a wrong password changes nothing', () {
      run((async, old, fresh) {
        final file = done(async, old.moving.identityFile('pw', messages: true));
        final before = fresh.me.key;
        expect(
          () => done(async, fresh.moving.restoreFile(file, 'not it')),
          throwsA(isA<WrongPassword>()),
        );
        expect(fresh.me.key, before);
        expect(fresh.contacts.list, isEmpty);
        expect(fresh.session.file.nodes.paired, isEmpty);
      });
    });

    test('a damaged file changes nothing', () {
      run((async, old, fresh) {
        final file = done(async, old.moving.identityFile('pw', messages: true));
        file[file.length ~/ 2] ^= 0x80;
        final before = fresh.me.key;
        expect(
          () => done(async, fresh.moving.restoreFile(file, 'pw')),
          throwsA(isA<WrongPassword>()),
        );
        expect(fresh.me.key, before);
        expect(fresh.contacts.list, isEmpty);
      });
    });

    test(
      'restoring ends the link, which belonged to the identity replaced',
      () {
        run((async, old, fresh) {
          final file = done(
            async,
            fresh.moving.identityFile('pw', messages: false),
          );
          expect(old.session.connected, isTrue);
          done(async, old.moving.restoreFile(file, 'pw'));
          expect(old.session.connected, isFalse);
          expect(old.me.key, fresh.me.key);
          expect(old.contacts.list, isEmpty);
          expect(old.session.file.received, isEmpty);
          // This phone's own pairing stays: Android holds its bond.
          expect(old.session.file.nodes.own, {nodeName(FakeNode.id)});
        });
      },
    );
  });

  testWidgets('the password dialog is not dismissed while it runs', (t) async {
    final gate = Completer<void>();
    Future<Uint8List> slowKey(String password, Uint8List salt) async {
      await gate.future;
      return quickKey(password, salt);
    }

    final files = FileNotifier();
    final app = AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, DateTime.now),
      session: Session(store: MemoryStore(), now: DateTime.now),
      contacts: Contacts(MemoryStore()),
      now: DateTime.now,
      notifier: files,
      passwordKey: slowKey,
    );
    await t.runAsync(app.load);
    await t.pumpWidget(MaterialApp(home: SettingsScreen(app)));
    await t.scrollUntilVisible(
      find.text('Save to a file'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.pumpAndSettle();
    await t.tap(find.text('Save to a file'));
    await t.pumpAndSettle();
    await t.enterText(find.byKey(const Key('password')), 'pw');
    await t.enterText(find.byKey(const Key('password again')), 'pw');
    await t.pump();
    await t.tap(find.widgetWithText(FilledButton, 'Save'));
    await t.pump();
    // A tap beside it, and Back, while it runs.
    await t.tapAt(const Offset(5, 5));
    await t.pump();
    await t.binding.handlePopRoute();
    await t.pump();
    expect(find.byType(AlertDialog), findsOneWidget);
    gate.complete();
    await t.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    expect(files.saved, hasLength(1));
    await t.pumpWidget(const SizedBox());
    app.dispose();
  });

  testWidgets('Settings: save to a file, then restore it on another phone', (
    t,
  ) async {
    AppModel phone(FileNotifier n) => AppModel(
      sodium: sodium,
      me: Me(MemoryStore(), sodium, DateTime.now),
      session: Session(store: MemoryStore(), now: DateTime.now),
      contacts: Contacts(MemoryStore()),
      now: DateTime.now,
      notifier: n,
      passwordKey: quickKey,
    );
    final files = FileNotifier();
    final old = phone(files);
    final fresh = phone(files);
    await t.runAsync(() async {
      await old.load();
      await fresh.load();
      await old.me.setName('Ann');
      await old.session.admin.setPaired(nodeName(FakeNode.id));
    });

    Future<void> to(String text) async {
      await t.scrollUntilVisible(
        find.text(text),
        100,
        scrollable: find.byType(Scrollable).first,
      );
      await t.pumpAndSettle();
    }

    await t.pumpWidget(MaterialApp(home: SettingsScreen(old)));
    await to('Save to a file');
    expect(find.text('My identity'), findsOneWidget);
    expect(
      find.text('Save it to a file to move to a new phone.'),
      findsOneWidget,
    );
    await t.tap(find.text('Save to a file'));
    await t.pumpAndSettle();
    expect(find.text('Use it on one phone at a time.'), findsOneWidget);
    final save = find.widgetWithText(FilledButton, 'Save');
    await t.enterText(find.byKey(const Key('password')), 'pw');
    await t.enterText(find.byKey(const Key('password again')), 'px');
    await t.pump();
    expect(find.text('Not the same'), findsOneWidget);
    expect(t.widget<FilledButton>(save).enabled, isFalse);
    await t.enterText(find.byKey(const Key('password again')), 'pw');
    await t.tap(find.text('Add my messages'));
    await t.pump();
    await t.tap(save);
    await t.pumpAndSettle();
    expect(find.text('Saved'), findsOneWidget);
    expect(files.saved, hasLength(1));
    expect(
      files.saved.single.$1,
      matches(RegExp(r'^bark-identity-\d{4}-\d\d-\d\d\.bark$')),
    );

    // The line goes before the next one shows.
    await t.pump(const Duration(seconds: 5));
    await t.pumpAndSettle();

    files.toOpen = files.saved.single.$2;
    await t.pumpWidget(MaterialApp(home: SettingsScreen(fresh)));
    await to('Restore from a file');
    await t.tap(find.text('Restore from a file'));
    await t.pumpAndSettle();
    expect(
      find.text(
        'This replaces the identity, contacts and messages on this phone.',
      ),
      findsOneWidget,
    );
    await t.tap(find.text('Choose file'));
    await t.pumpAndSettle();
    await t.enterText(find.byKey(const Key('password')), 'not it');
    await t.pump();
    await t.tap(find.widgetWithText(FilledButton, 'Restore'));
    await t.pumpAndSettle();
    expect(
      find.text('Wrong password, or the file is damaged. Nothing changed.'),
      findsOneWidget,
    );
    expect(fresh.me.key, isNot(old.me.key));
    await t.enterText(find.byKey(const Key('password')), 'pw');
    await t.pump();
    await t.tap(find.widgetWithText(FilledButton, 'Restore'));
    await t.pumpAndSettle();
    expect(
      find.text('Identity restored. Pair again with your nodes.'),
      findsOneWidget,
    );
    expect(fresh.me.key, old.me.key);
    expect(fresh.me.name, 'Ann');
    await t.scrollUntilVisible(
      find.text('Does not know this phone'),
      -100,
      scrollable: find.byType(Scrollable).first,
    );
    await t.tap(find.text('Does not know this phone'));
    await t.pumpAndSettle();
    expect(
      find.text('ID FA4E00000001 does not know this phone'),
      findsOneWidget,
    );
    expect(
      find.textContaining('or you moved here from another phone'),
      findsOneWidget,
    );
    await t.pumpWidget(const SizedBox());
    old.dispose();
    fresh.dispose();
  });
}
