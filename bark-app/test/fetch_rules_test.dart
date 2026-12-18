// The rules of when the app fetches by itself (spec "Mailbox", When the
// app fetches), on a clock the test moves: each row of the table fires
// when it should and not before, the retries wait 10, 20, 40, then 60
// minutes, home and a guest's errands, and the rounds the app keeps.

import 'dart:typed_data';

import 'package:bark_app/app_layer.dart';
import 'package:bark_app/fetch_rules.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/me.dart';
import 'package:bark_app/store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sodium/sodium.dart';

void main() {
  // The wall clock and the monotonic one, which move together unless a
  // test sets the wall clock.
  late DateTime t;
  late Duration m;
  late FetchRules r;
  setUp(() {
    t = DateTime.utc(2026, 12, 18, 12);
    m = const Duration(hours: 100);
    r = FetchRules(wall: () => t, mono: () => m);
  });
  void pass(Duration d) {
    t = t.add(d);
    m += d;
  }

  const minute = Duration(minutes: 1);
  const second = Duration(seconds: 1);

  // 0.001° of latitude is about 111 m.
  NodeSeen node(
    int id, {
    double lat = 50,
    bool sleepy = false,
    bool heard = true,
    bool place = true,
    bool home = false,
    bool paired = true,
  }) => (
    id: Uint8List.fromList([0xfa, 0x4e, 0, 0, 0, id]),
    position: place ? Position.fromDegrees(lat, 30) : null,
    sleepy: sleepy,
    heard: heard,
    home: home,
    paired: paired,
  );
  Address at(NodeSeen n) => Address(n.position!, n.id);
  final a = node(1), b = node(2), c = node(3), home = node(9, home: true);

  /// A fetch from `n`, its round `round`, taken by the node.
  void fetch(int round, NodeSeen n) {
    r.fetched(round, at(n));
    r.taken(round);
  }

  /// Fetched from `a`, answered, and so quiet for a while.
  void settled() {
    r.uses(a);
    fetch(1, a);
    r.reply(1, items: 0);
  }

  group('where the mail should go', () {
    test('with no fetch sent, after 10 minutes in reach, not before', () {
      r.uses(a);
      pass(const Duration(minutes: 9, seconds: 59));
      expect(r.due(), isNull);
      expect(r.nextAt, m + second);
      pass(second);
      expect(r.due(), FetchWhy.moved);
    });

    test(
      'flipping between the fetch\'s address and another fetches nothing',
      () {
        settled();
        for (var i = 0; i < 8; i++) {
          r.uses(i.isEven ? b : a);
          pass(const Duration(minutes: 5));
          expect(r.due(), isNull);
        }
      },
    );

    test('flipping between two others fetches nothing until a rest of 10 '
        'minutes at one', () {
      settled();
      for (var i = 0; i < 8; i++) {
        r.uses(i.isEven ? b : c);
        pass(const Duration(minutes: 3));
        expect(r.due(), isNull);
      }
      pass(const Duration(minutes: 7));
      expect(r.due(), FetchWhy.moved);
      fetch(2, c);
      r.reply(2, items: 0);
      pass(const Duration(minutes: 20));
      expect(r.due(), isNull);
    });

    test('a rest of 10 minutes at another after a fetch fetches once; back '
        'before them, nothing', () {
      settled();
      r.uses(b);
      pass(const Duration(minutes: 9));
      expect(r.due(), isNull);
      r.uses(a);
      pass(const Duration(minutes: 30));
      expect(r.due(), isNull);
      r.uses(b);
      pass(const Duration(minutes: 10));
      expect(r.due(), FetchWhy.moved);
      fetch(2, b);
      r.reply(2, items: 0);
      pass(const Duration(minutes: 30));
      expect(r.due(), isNull);
    });

    test('moving through a new relay every 4 minutes for 6 hours fetches '
        'nothing by the address, then once 10 minutes after the stop', () {
      settled();
      var i = 0;
      for (; i < 90; i++) {
        r.uses(node(10 + i, lat: 50 + i * 0.01));
        // Mail from the home now and then keeps the six hours away.
        if (i % 30 == 0) r.reply(1, place: 1 + i ~/ 30);
        for (var k = 0; k < 4; k++) {
          pass(minute);
          expect(r.due(), isNull);
        }
      }
      pass(const Duration(minutes: 6));
      expect(r.due(), FetchWhy.moved);
    });

    test('a relay\'s drift counts from where the rest began', () {
      settled();
      // 135 m, then 270 m from the fetch's address: each step under
      // 200 m, the second over it from the rest's start.
      r.uses(node(1, lat: 50.00135));
      pass(const Duration(minutes: 5));
      r.uses(node(1, lat: 50.0027));
      pass(const Duration(minutes: 9));
      expect(r.due(), isNull);
      pass(minute);
      expect(r.due(), FetchWhy.moved);
    });

    test('a sleepy node\'s new anchor is another address', () {
      final s = node(4, sleepy: true);
      r.uses(s);
      fetch(1, s);
      r.reply(1, items: 0);
      // Its anchor's position, 10 m away.
      r.uses(node(4, sleepy: true, lat: 50.0001));
      pass(const Duration(minutes: 10));
      expect(r.due(), FetchWhy.moved);
    });

    test('a relay moved under 200 m is the same address, over it another', () {
      settled();
      r.uses(node(1, lat: 50.00135));
      pass(const Duration(minutes: 30));
      expect(r.due(), isNull);
      r.uses(node(1, lat: 50.00225));
      pass(const Duration(minutes: 10));
      expect(r.due(), FetchWhy.moved);
    });

    test('a node with no address leaves the count as it was', () {
      settled();
      r.uses(b);
      pass(const Duration(minutes: 5));
      r.uses(node(2, place: false));
      pass(const Duration(minutes: 5));
      // Out of reach now.
      expect(r.due(), isNull);
      r.uses(b);
      expect(r.due(), FetchWhy.moved);
    });
  });

  group('home', () {
    test('linked to the home: nothing, and 10 minutes after leaving it', () {
      settled();
      r.fetched(2, at(a));
      r.taken(2);
      r.uses(home);
      pass(const Duration(hours: 8));
      expect(r.due(), isNull);
      expect(r.silent, isFalse);
      // Back where the last fetch named: every address differs.
      r.uses(a);
      pass(const Duration(minutes: 9));
      expect(r.due(), isNull);
      pass(minute);
      expect(r.due(), FetchWhy.moved);
    });

    test('a guest at the home fetches nothing and ends no round', () {
      settled();
      r.uses(node(9, home: true, paired: false));
      pass(const Duration(hours: 1));
      expect(r.due(), isNull);
      r.uses(a);
      pass(const Duration(minutes: 30));
      expect(r.due(), isNull);
    });

    test('a guest on a public node fetches as on a paired one', () {
      final g = node(5, paired: false);
      settled();
      r.uses(g);
      pass(const Duration(minutes: 10));
      expect(r.due(), FetchWhy.moved);
    });
  });

  group('back in reach', () {
    test('after 10 minutes without a neighbour, not 9', () {
      settled();
      r.uses(node(1, heard: false));
      pass(const Duration(minutes: 9));
      r.uses(a);
      expect(r.due(), isNull);
      r.uses(node(1, heard: false));
      pass(const Duration(minutes: 10));
      expect(r.due(), isNull);
      r.uses(a);
      expect(r.due(), FetchWhy.back);
    });

    test('time apart from the node counts only when it is another', () {
      settled();
      r.uses(null);
      pass(const Duration(minutes: 20));
      r.uses(a);
      expect(r.due(), isNull);
      r.uses(null);
      pass(const Duration(minutes: 20));
      r.uses(b);
      expect(r.due(), FetchWhy.back);
    });

    test('time known out of reach counts, time apart does not', () {
      settled();
      r.uses(node(1, place: false));
      pass(const Duration(minutes: 5));
      r.uses(null);
      pass(const Duration(minutes: 20));
      r.uses(a);
      expect(r.due(), isNull);
      r.uses(node(1, place: false));
      pass(const Duration(minutes: 6));
      r.uses(null);
      pass(const Duration(minutes: 20));
      r.uses(node(1, place: false));
      pass(const Duration(minutes: 4));
      r.uses(a);
      expect(r.due(), FetchWhy.back);
    });
  });

  group('a start', () {
    test('with the latest fetch 5 minutes old, nothing', () {
      r.start(
        latest: sentOf(t.subtract(const Duration(minutes: 5))),
        to: at(a),
      );
      r.uses(a);
      expect(r.due(), isNull);
      pass(const Duration(minutes: 30));
      expect(r.due(), isNull);
    });

    test('with the latest fetch 15 minutes old, a fetch once in reach', () {
      r.start(
        latest: sentOf(t.subtract(const Duration(minutes: 15))),
        to: at(a),
      );
      r.uses(node(1, heard: false));
      expect(r.due(), isNull);
      r.uses(a);
      expect(r.due(), FetchWhy.started);
      fetch(sentOf(t), a);
      expect(r.due(), isNull);
    });

    test('an unanswered latest fetch is retried from the start', () {
      r.start(
        latest: sentOf(t.subtract(const Duration(minutes: 5))),
        to: at(a),
        answered: false,
      );
      r.uses(a);
      pass(const Duration(minutes: 10));
      expect(r.due(), FetchWhy.retry);
    });
  });

  group('the live round', () {
    test('a place missing 10 minutes after a summary that counts it', () {
      settled();
      fetch(2, a);
      r.reply(2, items: 3);
      r.reply(2, place: 1, fresh: true);
      r.reply(2, place: 3, fresh: true);
      pass(const Duration(minutes: 9, seconds: 59));
      expect(r.due(), isNull);
      pass(second);
      expect(r.due(), FetchWhy.missing);
      fetch(3, a);
      expect(r.due(), isNull);
    });

    test('a place missing 10 minutes after a higher one came', () {
      settled();
      fetch(2, a);
      r.reply(2, items: 0);
      pass(minute);
      // Sent on after the summary.
      r.reply(2, place: 2, fresh: true);
      pass(const Duration(minutes: 9));
      expect(r.due(), isNull);
      pass(minute);
      expect(r.due(), FetchWhy.missing);
      // It came late: nothing is missing.
      r.reply(2, place: 1, fresh: true);
      expect(r.due(), isNull);
    });

    test('24 places call for a fetch once an item was new', () {
      settled();
      fetch(2, a);
      r.reply(2, items: 24);
      for (var p = 1; p <= 23; p++) {
        r.reply(2, place: p, fresh: p == 5);
      }
      expect(r.due(), isNull);
      r.reply(2, place: 24);
      expect(r.due(), FetchWhy.used);
    });

    test('a round of only repeats calls for nothing', () {
      settled();
      fetch(2, a);
      r.reply(2, items: 32);
      for (var p = 1; p <= 32; p++) {
        r.reply(2, place: p);
      }
      expect(r.due(), isNull);
    });

    test('after a lost fetch the live round is still watched', () {
      settled();
      fetch(2, a);
      r.reply(2, items: 1);
      r.reply(2, place: 1, fresh: true);
      // Lost on its way: the home sends on in round 2.
      fetch(3, a);
      expect(r.live, 2);
      r.reply(2, place: 3, fresh: true);
      pass(const Duration(minutes: 10));
      expect(r.due(), FetchWhy.missing);
      expect(r.live, 2);
      r.reply(3, items: 0);
      expect(r.live, 3);
    });
  });

  group('a start out of reach', () {
    test('with no node, 2 hours, then a node in reach: back in reach', () {
      r.start(
        latest: sentOf(t.subtract(const Duration(minutes: 5))),
        to: at(a),
      );
      r.uses(null);
      pass(const Duration(hours: 2));
      r.uses(b);
      expect(r.due(), FetchWhy.back);
    });

    test('on a node with no neighbour, 2 hours, then in reach: back in '
        'reach', () {
      r.start(
        latest: sentOf(t.subtract(const Duration(minutes: 5))),
        to: at(a),
      );
      r.uses(node(1, heard: false));
      pass(const Duration(hours: 2));
      r.uses(a);
      expect(r.due(), FetchWhy.back);
    });

    test('with no node for 5 minutes: nothing', () {
      r.start(
        latest: sentOf(t.subtract(const Duration(minutes: 5))),
        to: at(a),
      );
      r.uses(null);
      pass(const Duration(minutes: 5));
      r.uses(a);
      expect(r.due(), isNull);
    });
  });

  group('the wall clock', () {
    test('set back a day or on a day mid-run, it moves no wait', () {
      r.uses(a);
      fetch(1, a);
      t = t.subtract(const Duration(days: 1));
      pass(const Duration(minutes: 9, seconds: 59));
      expect(r.due(), isNull);
      pass(second);
      expect(r.due(), FetchWhy.retry);
      fetch(2, a);
      t = t.add(const Duration(days: 1));
      pass(const Duration(minutes: 19, seconds: 59));
      expect(r.due(), isNull);
      expect(r.silent, isFalse);
      pass(second);
      expect(r.due(), FetchWhy.retry);
    });

    test('a latest fetch sent ahead of the clock at a start counts as '
        'now', () {
      r.start(latest: sentOf(t.add(const Duration(days: 1))), to: at(a));
      r.uses(a);
      expect(r.due(), isNull);
      pass(const Duration(minutes: 30));
      expect(r.due(), isNull);
    });
  });

  test('a link to the home ends the live round', () {
    settled();
    fetch(2, a);
    r.reply(2, items: 1);
    expect(r.live, 2);
    r.uses(home);
    expect(r.live, isNull);
  });

  test('a fetch the app makes does not restart the 6 hours', () {
    settled();
    pass(const Duration(hours: 3));
    r.uses(b);
    pass(const Duration(minutes: 10));
    expect(r.due(), FetchWhy.moved);
    fetch(2, b);
    r.reply(1, place: 1);
    // The reply of round 1 came from the home: the 6 hours count from it.
    pass(const Duration(hours: 5, minutes: 59));
    expect(r.due(), FetchWhy.retry);
    fetch(3, b);
    pass(minute);
    expect(r.due(), FetchWhy.quiet);
    fetch(4, b);
    expect(r.due(), isNull, reason: 'answered by the fetch');
  });

  test('6 hours with nothing from the home', () {
    settled();
    pass(const Duration(hours: 5, minutes: 59));
    expect(r.due(), isNull);
    r.reply(1, place: 1, fresh: true);
    pass(const Duration(hours: 5, minutes: 59));
    expect(r.due(), isNull);
    pass(minute);
    expect(r.due(), FetchWhy.quiet);
  });

  group('a fetch with no reply', () {
    test('a home that never answers: a fetch an hour at most once the run '
        'is long, and the line on', () {
      r.uses(a);
      var round = 1;
      fetch(round, a);
      final at = <int>[0];
      for (var minutes = 1; minutes <= 24 * 60; minutes++) {
        pass(minute);
        if (r.due() != null) {
          fetch(++round, a);
          at.add(minutes);
        }
      }
      expect(r.silent, isTrue);
      expect(at.take(4), [0, 10, 30, 70]);
      for (var i = 4; i < at.length; i++) {
        expect(at[i] - at[i - 1], lessThanOrEqualTo(60));
        expect(at[i] - at[i - 1], greaterThanOrEqualTo(10));
      }
      expect(at.length, lessThanOrEqualTo(28));
    });

    test('again after 10, 20, 40, 60 and 60 minutes', () {
      r.uses(a);
      var round = 1;
      fetch(round, a);
      for (final m in [10, 20, 40, 60, 60]) {
        pass(Duration(minutes: m) - second);
        expect(r.due(), isNull, reason: 'before $m');
        pass(second);
        expect(r.due(), FetchWhy.retry, reason: 'at $m');
        fetch(++round, a);
      }
    });

    test('started again only by a reply to the latest fetch', () {
      r.uses(a);
      fetch(1, a);
      pass(const Duration(minutes: 10));
      fetch(2, a);
      // A reply of the round before does not answer the latest.
      r.reply(1, items: 0);
      pass(const Duration(minutes: 20));
      expect(r.due(), FetchWhy.retry);
      // A fetch for another reason does not start the count again.
      fetch(3, a);
      pass(const Duration(minutes: 39));
      expect(r.due(), isNull);
      pass(minute);
      expect(r.due(), FetchWhy.retry);
      fetch(4, a);
      r.reply(4, items: 0);
      pass(const Duration(hours: 5));
      expect(r.due(), isNull);
    });

    test('waits while out of reach', () {
      r.uses(a);
      fetch(1, a);
      r.uses(null);
      pass(const Duration(minutes: 30));
      expect(r.due(), isNull);
      r.uses(a);
      expect(r.due(), FetchWhy.retry);
    });

    test('counts its wait from the node\'s take', () {
      r.uses(a);
      r.fetched(1, at(a));
      pass(const Duration(minutes: 30));
      expect(r.due(), isNull);
      r.taken(1);
      pass(const Duration(minutes: 10));
      expect(r.due(), FetchWhy.retry);
    });

    test('the person is told 32 minutes after the first', () {
      r.uses(a);
      fetch(1, a);
      pass(const Duration(minutes: 10));
      fetch(2, a);
      pass(const Duration(minutes: 21));
      expect(r.silent, isFalse);
      expect(r.nextAt, isNotNull);
      pass(const Duration(minutes: 2));
      expect(r.silent, isTrue);
      r.reply(2, items: 0);
      expect(r.silent, isFalse);
    });
  });

  test('a reason while a fetch waits for its node is ignored', () {
    settled();
    r.uses(b);
    pass(const Duration(minutes: 10));
    expect(r.due(), FetchWhy.moved);
    r.ignore(FetchWhy.moved);
    expect(r.due(), isNull);
    pass(const Duration(minutes: 10));
    expect(r.due(), FetchWhy.moved);
  });

  test('the app keeps the latest round and the live one', () async {
    final sodium = await SodiumInit.init();
    final me = Me(MemoryStore(), sodium, () => t);
    await me.load();
    final h = at(home);
    await me.fetched(1, h);
    await me.took(1, 1);
    await me.fetched(2, h, live: 1);
    expect(me.rounds, [2, 1]);
    // Round 2 lost: round 1 is still live.
    await me.fetched(3, h, live: 1);
    expect(me.rounds, [3, 1]);
    expect(me.cameAt(h), const Came(1, 1));
    // Round 3 answered: the round before is kept beside it.
    await me.fetched(4, h, live: 3);
    expect(me.rounds, [4, 3]);
    await me.fetched(5, h, live: 4);
    expect(me.rounds, [5, 4]);
  });
}
