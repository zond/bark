// The app's fetches by itself through its mailbox, against the fake node:
// Check now beside a fetch of the app's own, what the person wants made
// with no node linked, a reason that comes while a fetch waits for its
// node, a restart with an unanswered fetch, a home
// changed during a run, the fetches kept in the queue, Android's wakes,
// and a guest of public nodes away from its home.

import 'dart:async';
import 'dart:typed_data';

import 'package:bark_app/alerts.dart';
import 'package:bark_app/app.dart';
import 'package:bark_app/app_layer.dart' show recipientTag;
import 'package:bark_app/ble_link.dart' show lookRound;
import 'package:bark_app/decision.dart' show guestCheck, ownGone;
import 'package:bark_app/contacts.dart';
import 'package:bark_app/fetch_rules.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/me.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/search.dart';
import 'package:bark_app/session.dart';
import 'package:bark_app/store.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';
import 'package:universal_ble/universal_ble.dart';

import 'fake_ble.dart';
import 'fake_node.dart';
import 'verify_test.dart' show Person;

void main() {
  late Sodium sodium;
  setUpAll(() async => sodium = await SodiumInit.init());
  final start = DateTime.utc(2026, 11, 21);
  final away = Address(Position.fromDegrees(50.5, 30.5), [9, 9, 9, 9, 9, 9]);
  final other = Address(Position.fromDegrees(50.6, 30.6), [8, 8, 8, 8, 8, 8]);

  /// What the app keeps, across a restart.
  late MemoryStore meStore, queueStore, contactStore;
  setUp(() {
    meStore = MemoryStore();
    queueStore = MemoryStore();
    contactStore = MemoryStore();
  });

  /// An app on the kept stores, connected to a fake node made by `node`.
  AppModel open(
    FakeAsync async,
    FakeNode Function(AppModel) node, {
    Notifier notifier = const NoNotifier(),
    Duration Function()? mono,
  }) {
    DateTime now() => start.add(async.elapsed);
    final app = AppModel(
      sodium: sodium,
      me: Me(meStore, sodium, now),
      session: Session(store: queueStore, now: now),
      contacts: Contacts(contactStore),
      now: now,
      mono: mono,
      notifier: notifier,
    );
    app.load();
    async.flushMicrotasks();
    app.fakeNode = node(app);
    app.connectFake();
    async.flushMicrotasks();
    return app;
  }

  FakeNode fake(AppModel app) => FakeNode(
    now: app.now,
    sodium: sodium,
    app: app.me.identity,
    mailbox: app.me.keys.mailbox,
  );

  Iterable<OutFetch> fetches(AppModel app) =>
      app.session.file.outbox.whereType<OutFetch>();

  List<String> log(AppModel app) => [for (final l in app.session.log) l.text];

  test('Check now while the app\'s own fetch is under way: one fetch, whose '
      'answer is told', () {
    fakeAsync((async) {
      final app = open(async, fake);
      app.fakeNode!.busyEvery = 0;
      app.me.setHome(away);
      async.flushMicrotasks();
      async.elapse(const Duration(minutes: 9, seconds: 59, milliseconds: 999));
      expect(fetches(app), isEmpty);
      String? told;
      app.mailbox.checkNow().then((t) => told = t);
      // The rules' timer fires while the press is sent.
      async.elapse(const Duration(milliseconds: 2));
      expect(told, 'Asking your home for your mail');
      expect(fetches(app).length, 1);
      async.elapse(const Duration(minutes: 1));
      expect(fetches(app).length, 1);
      expect(log(app), contains('Fetch: Check now'));
      expect(log(app).where((l) => l.startsWith('Fetch: by itself')), isEmpty);
      app.disposeWithNode();
    });
  });

  test('a reason that comes while a fetch waits for its node is ignored: '
      'no second fetch', () {
    fakeAsync((async) {
      final app = open(async, fake);
      // Every write given back busy: the fetch is never taken.
      app.fakeNode!.busyEvery = 1;
      app.me.setHome(away);
      async.flushMicrotasks();
      async.elapse(const Duration(minutes: 11));
      expect(fetches(app).length, 1);
      expect(app.session.sending.fetchUntaken, fetches(app).single);
      // Six hours with nothing from the home.
      async.elapse(const Duration(hours: 6));
      expect(fetches(app).length, 1);
      expect(
        log(app),
        contains(
          'Fetch: quiet ignored, a fetch waits for '
          'its node',
        ),
      );
      // Check now is not offered a second.
      String? told;
      app.mailbox.checkNow().then((t) => told = t);
      async.flushMicrotasks();
      expect(told, 'Still waiting for an answer');
      expect(fetches(app).length, 1);
      app.disposeWithNode();
    });
  });

  /// The app's link ended, as the person is out of reach of every node.
  void unlink(FakeAsync async, AppModel app) {
    app.session.disconnect();
    async.flushMicrotasks();
    expect(app.session.connected, isFalse);
  }

  /// The app links to its fake node again.
  void relink(FakeAsync async, AppModel app) {
    app.connectFake();
    async.elapse(const Duration(seconds: 1));
    expect(app.session.connected, isTrue);
  }

  test('Check now and a command, both made with no node linked: one fetch '
      'from the next node carries both, and nothing stays queued', () {
    fakeAsync((async) {
      final app = open(async, fake);
      app.fakeNode!.busyEvery = 0;
      app.me.setHome(away);
      async.flushMicrotasks();
      unlink(async, app);
      String? told;
      app.mailbox.checkNow().then((t) => told = t);
      async.flushMicrotasks();
      expect(told, 'Waiting for a node to ask your home');
      app.owner.askList();
      async.flushMicrotasks();
      expect(app.me.fetchQueued, isTrue);
      expect(app.mailbox.commandWaits, isTrue);
      relink(async, app);
      expect(fetches(app).single.command, isNotNull);
      expect(app.me.fetchQueued, isFalse);
      expect(app.mailbox.commandWaits, isFalse);
      expect(log(app), contains('Fetch: sent, asked while no node was linked'));
      expect(
        log(app),
        isNot(contains('Fetch: sent, queued while no node was linked')),
      );
      app.disposeWithNode();
    });
  });

  test('a command made with no node linked, its home changed since: it is '
      'dropped, and Check now queued beside it goes to the new home', () {
    fakeAsync((async) {
      final app = open(async, fake);
      app.fakeNode!.busyEvery = 0;
      app.me.setHome(away);
      async.flushMicrotasks();
      unlink(async, app);
      app.owner.askList();
      app.mailbox.checkNow();
      async.flushMicrotasks();
      app.me.setHome(other);
      async.flushMicrotasks();
      expect(app.mailbox.commandWaits, isFalse);
      relink(async, app);
      final f = fetches(app).single;
      expect(f.command, isNull);
      expect(f.dst.toString(), other.toString());
      expect(app.me.fetchQueued, isFalse);
      expect(
        log(app),
        contains('Fetch: an ask dropped, as the home or identity changed'),
      );
      expect(
        log(app),
        contains('Fetch: sent, queued while no node was linked'),
      );
      app.disposeWithNode();
    });
  });

  test('Check now queued away from the home, the next node the home: no '
      'fetch, as the mail is in its inbox there, and nothing stays queued', () {
    fakeAsync((async) {
      final app = open(async, fake);
      app.fakeNode!.busyEvery = 0;
      app.home.makeHome(app.session.address!);
      async.flushMicrotasks();
      expect(app.mailbox.atHome, isTrue);
      unlink(async, app);
      app.mailbox.checkNow();
      async.flushMicrotasks();
      expect(app.me.fetchQueued, isTrue);
      relink(async, app);
      expect(app.mailbox.atHome, isTrue);
      expect(fetches(app), isEmpty);
      expect(app.me.fetchQueued, isFalse);
      app.disposeWithNode();
    });
  });

  test('a restart with an unanswered fetch: its retry and the line in '
      'Settings count from the restart', () {
    fakeAsync((async) {
      FakeNode silent(AppModel app) => fake(app)..homeAnswers = false;
      final first = open(async, silent);
      first.fakeNode!.busyEvery = 0;
      first.me.setHome(away);
      async.flushMicrotasks();
      async.elapse(const Duration(minutes: 11));
      expect(fetches(first).single.state, OutState.taken);
      first.session.disconnect();
      async.flushMicrotasks();
      first.disposeWithNode();
      async.elapse(const Duration(minutes: 5));

      final app = open(async, silent);
      app.fakeNode!.busyEvery = 0;
      expect(fetches(app).length, 1);
      async.elapse(const Duration(minutes: 9, seconds: 50));
      expect(fetches(app).length, 1);
      async.elapse(const Duration(seconds: 20));
      expect(fetches(app).length, 2);
      expect(log(app), contains('Fetch: by itself, retry'));
      expect(app.mailbox.homeSilent, isFalse);
      async.elapse(const Duration(minutes: 22));
      expect(app.mailbox.homeSilent, isTrue);
      app.disposeWithNode();
    });
  });

  test('a home changed during an unanswered run: the run ends, and the new '
      'home is fetched from after a rest', () {
    fakeAsync((async) {
      final app = open(async, (app) => fake(app)..homeAnswers = false);
      app.fakeNode!.busyEvery = 0;
      app.me.setHome(away);
      async.flushMicrotasks();
      async.elapse(const Duration(minutes: 45));
      expect(app.mailbox.homeSilent, isTrue);
      app.me.setHome(other);
      async.flushMicrotasks();
      app.mailbox.fetchWhenDue();
      async.flushMicrotasks();
      expect(app.mailbox.homeSilent, isFalse);
      async.elapse(const Duration(minutes: 9));
      expect(fetches(app).where((o) => o.dst.id[0] == 8), isEmpty);
      async.elapse(const Duration(minutes: 2));
      final now = fetches(app).where((o) => o.dst.id[0] == 8);
      expect(now.single.dst.toString(), other.toString());
      app.disposeWithNode();
    });
  });

  test('the fetches dropped from the queue are taken ones: one not yet '
      'taken stays', () {
    fakeAsync((async) {
      final app = open(async, fake);
      final s = app.session.sending;
      OutFetch fetch(int sent, OutState state) =>
          OutFetch(away, Uint8List(40), at: app.now(), sent: sent)
            ..state = state;
      final taken = fetch(1, OutState.taken);
      final back = fetch(2, OutState.givenBack);
      app.session.file.outbox.addAll([taken, back]);
      s.dropFetches((_) => false);
      async.flushMicrotasks();
      expect(fetches(app), [back]);
      app.disposeWithNode();
    });
  });

  test('Android is asked to wake the phone when the rules next may act, '
      'again as that moves, and not at all with no home; a wake with '
      'nothing due fetches nothing and asks again', () {
    fakeAsync((async) {
      final n = WakeNotifier();
      final app = open(async, fake, notifier: n);
      app.fakeNode!.busyEvery = 0;
      // No home: nothing to wake for.
      expect(n.wakes.whereType<Duration>(), isEmpty);
      app.me.setHome(away);
      async.flushMicrotasks();
      app.mailbox.fetchWhenDue();
      // The rest at the node's address: 10 minutes.
      expect(n.wakes.last, const Duration(minutes: 10));
      async.elapse(const Duration(minutes: 11));
      expect(fetches(app).single.answered, isTrue);
      // Answered: six hours with nothing more from the home.
      expect(
        n.wakes.last,
        allOf(
          greaterThan(const Duration(hours: 5, minutes: 59)),
          lessThanOrEqualTo(const Duration(hours: 6)),
        ),
      );
      // A wake with nothing due: no fetch, and the same time asked again.
      async.elapse(const Duration(hours: 1));
      final asked = n.wakes.length;
      var done = false;
      n.woken!().then((_) => done = true);
      async.flushMicrotasks();
      expect(done, isTrue);
      expect(fetches(app).length, 1);
      expect(n.wakes.length, asked + 1);
      expect(
        n.wakes.last,
        allOf(
          greaterThan(const Duration(hours: 4, minutes: 59)),
          lessThanOrEqualTo(const Duration(hours: 5)),
        ),
      );
      // No home, no wake.
      app.me.setHome(null);
      async.flushMicrotasks();
      app.mailbox.fetchWhenDue();
      expect(n.wakes.last, isNull);
      app.disposeWithNode();
    });
  });

  test('a wake with a fetch due fetches, and lasts until the node has '
      'taken it', () {
    fakeAsync((async) {
      final n = WakeNotifier();
      // The phone sleeps through the rest: its time since boot moves on,
      // and no timer runs.
      var slept = Duration.zero;
      final app = open(
        async,
        fake,
        notifier: n,
        mono: () => async.elapsed + slept,
      );
      app.fakeNode!.busyEvery = 0;
      app.me.setHome(away);
      async.flushMicrotasks();
      app.mailbox.fetchWhenDue();
      // Its neighbours heard: in reach.
      async.elapse(const Duration(minutes: 1));
      slept = const Duration(minutes: 30);
      expect(fetches(app), isEmpty);
      var done = false;
      n.woken!().then((_) => done = true);
      async.flushMicrotasks();
      expect(fetches(app).length, 1);
      while (!done) {
        expect(fetches(app).single.state, isNot(OutState.taken));
        async.elapse(const Duration(milliseconds: 10));
      }
      expect(fetches(app).single.state, OutState.taken);
      app.disposeWithNode();
    });
  });

  test('at the home, no wake', () {
    fakeAsync((async) {
      final n = WakeNotifier();
      final app = open(async, fake, notifier: n);
      app.home.makeHome(app.session.address!);
      async.flushMicrotasks();
      async.elapse(const Duration(minutes: 20));
      expect(app.mailbox.atHome, isTrue);
      expect(n.wakes.whereType<Duration>(), isEmpty);
      app.disposeWithNode();
    });
  });

  group('a guest of public nodes, away from its home', () {
    const a = 'aa:bb:cc:dd:ee:0a', b = 'aa:bb:cc:dd:ee:0b';
    final aId = [0x0c, 0xe4, 0, 0, 0, 0x0a];

    /// An app with its home away, or `withHome` a paired home out of
    /// reach, or with `noHome` none, and two public nodes in reach, its
    /// search started. `sleep` moves its clocks on as a phone asleep does,
    /// with no timer run.
    void run(
      void Function(
        FakeAsync async,
        AppModel app,
        FakeNodes ble,
        WakeNotifier n,
        void Function(Duration) sleep,
      )
      body, {
      bool withHome = false,
      bool noHome = false,
    }) {
      fakeAsync((async) {
        var slept = Duration.zero;
        DateTime now() => start.add(async.elapsed + slept);
        final n = WakeNotifier();
        final app = AppModel(
          sodium: sodium,
          me: Me(meStore, sodium, now),
          session: Session(store: queueStore, now: now),
          contacts: Contacts(contactStore),
          now: now,
          mono: () => async.elapsed + slept,
          notifier: n,
        );
        app.load();
        async.flushMicrotasks();
        OtherNode other(int last) => OtherNode(
          now: now,
          sodium: sodium,
          app: app.me.identity,
          id: [0x0c, 0xe4, 0, 0, 0, last],
        )..ring.clear();
        final ble = FakeNodes(
          {
            a: other(0x0a),
            b: other(0x0b),
            if (withHome)
              fakeDevice: FakeNode(
                now: now,
                sodium: sodium,
                app: app.me.identity,
                mailbox: app.me.keys.mailbox,
              ),
          },
          bonds: {if (withHome) fakeDevice},
        );
        ble.rssi.addAll({a: -47, b: -50});
        ble.inReach.remove(fakeDevice);
        UniversalBle.setInstance(ble);
        if (withHome) {
          app.session.admin.setPaired(nodeName(FakeNode.id));
          app.me.setHome(Address(FakeNode.gps, FakeNode.id));
        } else if (!noHome) {
          app.me.setHome(away);
        }
        async.flushMicrotasks();
        app.links.startSearch();
        body(async, app, ble, n, (d) => slept += d);
        app.dispose();
        ble.dispose();
        async.flushMicrotasks();
      });
    }

    test('two public nodes heard by turns as the stronger, an errand a '
        'minute, the first missed by one round: the phone keeps to the '
        'first, and fetches once, there', () {
      run((async, app, ble, n, sleep) {
        var errands = 0;
        int? missedAt;
        for (var s = 0; s < 12 * 60; s++) {
          async.elapse(const Duration(seconds: 1));
          // Out of hearing for one round's 15 s after the third errand.
          if (missedAt != null && s == missedAt + lookRound.inSeconds) {
            ble.inReach.add(a);
          }
          if (ble.connects.length == errands) continue;
          if (errands == 2) {
            missedAt = s;
            ble.inReach.remove(a);
          }
          errands = ble.connects.length;
          // After each errand the other is the stronger.
          final was = ble.rssi[a]!;
          ble.rssi[a] = ble.rssi[b]!;
          ble.rssi[b] = was;
        }
        expect(errands, greaterThanOrEqualTo(9));
        expect(ble.connects.toSet(), {a});
        expect(log(app).where((l) => l.startsWith('Not reached')), isEmpty);
        expect(log(app).where((l) => l.startsWith('Fetch: by itself')), [
          'Fetch: by itself, moved',
        ]);
        expect(app.messenger.fetchedTo(fetches(app).single)?.id, aId);
      });
    });

    test('a wake with a fetch due and no link: a round at once, and the '
        'wake lasts until the errand has the fetch taken', () {
      run((async, app, ble, n, sleep) {
        // In reach once the node hears its neighbours, after a minute;
        // asleep between two rounds.
        async.elapse(const Duration(minutes: 2, seconds: 5));
        expect(app.session.connected, isFalse);
        expect(app.links.guestNode, nodeName(aId));
        expect(fetches(app), isEmpty);
        sleep(const Duration(minutes: 30));
        final scans = ble.scans;
        var done = false;
        n.woken!().then((_) => done = true);
        async.flushMicrotasks();
        expect(ble.scans, scans + 1);
        while (!done) {
          async.elapse(const Duration(milliseconds: 10));
        }
        expect(fetches(app).single.state, OutState.taken);
        expect(log(app), contains('Fetch: by itself, moved'));
      });
    });

    test('a wake whose round hears no node: the next wake a retry\'s step '
        'later, not at the rules\' next time; a node heard then, the fetch '
        'goes once', () {
      run((async, app, ble, n, sleep) {
        void wake() {
          var done = false;
          n.woken!().then((_) => done = true);
          while (!done) {
            async.elapse(const Duration(milliseconds: 10));
          }
        }

        async.elapse(const Duration(minutes: 2, seconds: 5));
        ble.inReach.clear();
        sleep(const Duration(minutes: 30));
        wake();
        expect(fetches(app), isEmpty);
        expect(n.wakes.last, FetchRules.retryWait(1));
        ble.inReach.add(a);
        sleep(FetchRules.retryWait(1));
        wake();
        expect(fetches(app).single.state, OutState.taken);
        expect(
          log(app).where((l) => l.startsWith('Fetch: by itself')),
          hasLength(1),
        );
      });
    });

    /// Waits out a wake Android delivers, as the phone does while it holds
    /// the wake lock.
    void wake(FakeAsync async, WakeNotifier n) {
      var done = false;
      n.woken!().then((_) => done = true);
      while (!done) {
        async.elapse(const Duration(milliseconds: 10));
      }
    }

    test(
      'the screen off, mail left in the public node\'s inbox is read and '
      'notified at a wake within 10 minutes, and the wake is armed again',
      () {
        run(noHome: true, (async, app, ble, n, sleep) {
          // Just after the second errand, in reach since the first.
          while (ble.connects.length < 2 || app.session.connected) {
            async.elapse(const Duration(milliseconds: 100));
          }
          expect(app.links.guestNode, nodeName(aId));
          // A text from Bob, who writes there, as the person's card says
          // they were there under a minute ago.
          final bob = Person(sodium, app.now);
          async.flushMicrotasks();
          bob.settle('Bob', other);
          bob.contacts.put(
            Contact(app.me.card, 'Ann').withCard(app.me.card, app.now()),
          );
          app.contacts.put(Contact(bob.me.card, 'Bob'));
          bob.messenger.sendText(bob.contacts.byKey(app.me.key)!, 'hi');
          async.flushMicrotasks();
          final text = bob.session.file.outbox.last;
          expect(text.dst.id, aId);
          ble.nodes[a]!.deliver(text.payload);
          final armed = n.wakes.last!;
          expect(armed, lessThanOrEqualTo(FetchRules.settle));
          sleep(armed);
          wake(async, n);
          expect([for (final r in app.session.file.received) r.body], ['hi']);
          expect(n.told, ['Bob']);
          expect(n.wakes.last, FetchRules.settle);
        });
      },
    );

    test('the watch: the guest\'s node and the bit of the person\'s tag '
        'there, while the search keeps it; none once on the home', () {
      run(withHome: true, (async, app, ble, n, sleep) {
        expect(n.watches, isEmpty);
        async.elapse(const Duration(minutes: 2, seconds: 5));
        expect(app.links.guestNode, nodeName(aId));
        final w = n.watches.last!;
        expect(w.device, a);
        expect(w.uuid, Uuids.publicNode);
        expect(w.bit, guestBit(recipientTag(sodium, app.me.identity, aId)));
        expect(w.bit.where((b) => b != 0), hasLength(1));
        // Asked once, however often the app changes meanwhile.
        expect(n.watches, hasLength(1));
        ble.inReach.add(fakeDevice);
        async.elapse(lookRound + const Duration(seconds: 5));
        expect(app.mailbox.atHome, isTrue);
        expect(n.watches.last, isNull);
      });
    });

    test('a signal from the guest\'s node: an errand at once, and none '
        'for 30 s after it began, however often the signal comes; another '
        'device\'s, or one while a signal\'s errand runs, does nothing', () {
      run((async, app, ble, n, sleep) {
        final name = nodeName(aId);
        while (ble.connects.isEmpty || app.session.connected) {
          async.elapse(const Duration(milliseconds: 100));
        }
        expect(app.links.guestNode, name);
        final errands = ble.connects.length;
        bool signal(String device) {
          var done = false;
          n.signalled!(device).then((_) => done = true);
          async.flushMicrotasks();
          return done;
        }

        expect(signal(b), isTrue);
        final began = async.elapsed;
        var done = false;
        n.signalled!(a).then((_) => done = true);
        async.flushMicrotasks();
        expect(signal(a), isTrue);
        while (!done) {
          async.elapse(const Duration(milliseconds: 10));
        }
        expect(ble.connects, hasLength(errands + 1));
        expect(app.session.file.nodes[name]!.ringReadAt, isNotNull);
        // Android's reports, about one a second while the bit is up.
        while (async.elapsed + const Duration(seconds: 1) <
            began + Search.signalQuiet) {
          async.elapse(const Duration(seconds: 1));
          expect(signal(a), isTrue);
        }
        expect(ble.connects, hasLength(errands + 1));
        expect(log(app).where((l) => l.startsWith('Signal from')), [
          'Signal from $name',
        ]);
      });
    });

    test('a signal every second for a minute from the guest\'s node, whose '
        'links another guest holds: at most two errands, and the node '
        'kept', () {
      run((async, app, ble, n, sleep) {
        final name = nodeName(aId);
        while (ble.connects.isEmpty || app.session.connected) {
          async.elapse(const Duration(milliseconds: 100));
        }
        expect(app.links.guestNode, name);
        final errands = ble.connects.length;
        final node = ble.nodes[a]!;
        for (var t = 0; t < 60; t++) {
          if (node.guests.isEmpty) node.connectGuest();
          unawaited(n.signalled!(a));
          async.elapse(const Duration(seconds: 1));
        }
        final made = ble.connects.length - errands;
        expect(made, inInclusiveRange(1, 2));
        expect(app.links.guestNode, name);
        expect(log(app).where((l) => l.startsWith('Not reached')), isEmpty);
      });
    });

    test('a link to the home stops the wakes for rounds', () {
      run(withHome: true, (async, app, ble, n, sleep) {
        async.elapse(const Duration(minutes: 2, seconds: 5));
        expect(app.links.guestNode, nodeName(aId));
        expect(n.wakes.last, lessThanOrEqualTo(FetchRules.settle));
        ble.inReach.add(fakeDevice);
        async.elapse(lookRound + const Duration(seconds: 5));
        expect(app.mailbox.atHome, isTrue);
        expect(n.wakes.last, isNull);
      });
    });

    /// Runs until the phone, a guest of "a", has ended its second errand
    /// there; then `fault`, and `each` every second after, make "a" of no
    /// use to a guest, and within [ownGone] rounds and an errand the phone
    /// is a guest of "b", though "a" is heard the stronger.
    void givesUp(
      void Function(AppModel, FakeNodes) fault, {
      void Function(FakeNodes)? each,
    }) {
      run((async, app, ble, n, sleep) {
        while (ble.connects.length < 2 || app.session.connected) {
          async.elapse(const Duration(milliseconds: 100));
        }
        expect(app.links.guestNode, nodeName(aId));
        fault(app, ble);
        final wait = guestCheck + lookRound * (ownGone + 2);
        for (var t = Duration.zero; t < wait; t += const Duration(seconds: 1)) {
          each?.call(ble);
          async.elapse(const Duration(seconds: 1));
        }
        expect(ble.connects.last, b);
        expect(app.links.guestNode, nodeName([0x0c, 0xe4, 0, 0, 0, 0x0b]));
        // And stays there.
        ble.noLink.remove(a);
        async.elapse(guestCheck * 2);
        expect(ble.connects.last, b);
      });
    }

    test('the guest\'s node made private, still heard: given up', () {
      givesUp((app, ble) => ble.nodes[a]!.public = false);
    });

    test('the guest\'s node made private during an errand: given up', () {
      givesUp((app, ble) {
        void private() {
          if (!app.session.connected) return;
          app.session.removeListener(private);
          ble.nodes[a]!.public = false;
        }

        app.session.addListener(private);
      });
    });

    test('the guest\'s node with another guest on its link: given up', () {
      givesUp(
        (app, ble) {},
        each: (ble) {
          final node = ble.nodes[a]!;
          if (node.guests.isEmpty) node.connectGuest();
        },
      );
    });

    test('the guest\'s node heard but never linked: given up', () {
      givesUp((app, ble) => ble.noLink.add(a));
    });

    test('no node heard: the wakes back off by the retry\'s steps', () {
      run((async, app, ble, n, sleep) {
        ble.inReach.clear();
        async.elapse(const Duration(minutes: 1));
        final waits = [n.wakes.last];
        for (var i = 0; i < 4; i++) {
          sleep(waits.last!);
          wake(async, n);
          waits.add(n.wakes.last);
        }
        expect(waits, [
          for (final step in [1, 2, 3, 4, 5]) FetchRules.retryWait(step),
        ]);
        expect(app.session.file.received, isEmpty);
      });
    });
  });
}

/// Records the wakes asked of Android, and holds what a wake runs.
class WakeNotifier extends NoNotifier {
  final List<Duration?> wakes = [];
  Future<void> Function()? woken;
  @override
  Future<void> wakeIn(Duration? after) async => wakes.add(after);
  @override
  void onWake(Future<void> Function() woken) => this.woken = woken;

  /// The watches asked of the phone, and what a report runs.
  final List<Watched?> watches = [];
  Future<void> Function(String device)? signalled;
  @override
  Future<void> watch(Watched? w) async => watches.add(w);
  @override
  void onSignal(Future<void> Function(String device) signalled) =>
      this.signalled = signalled;

  /// The names whose texts were notified, in order.
  final List<String> told = [];
  @override
  Future<void> texts(
    String key,
    String name,
    List<Unread> texts, {
    bool quiet = false,
  }) async => told.add(name);
}
