// The message file, `bark.json`: its log of changes, kept whole or lost
// whole, written whole once it has grown, and the older layouts it reads.

import 'dart:convert';
import 'dart:typed_data';

import 'package:bark_app/link.dart';
import 'package:bark_app/message_file.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/received.dart';
import 'package:bark_app/store.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final at = DateTime(2026, 11, 6, 8);

  /// The file in `store` read, as the session reads it at the start.
  Future<MessageFile> opened(MemoryStore store) async {
    final f = MessageFile(store, changed: () {});
    if (await f.load()) await f.compact();
    return f;
  }

  /// Queues `o` and saves it, as sending does.
  Future<void> queue(MessageFile f, Outgoing o) async {
    f.outbox.add(o);
    await f.save(out: [o]);
  }

  OutText text(int sent, String body) => OutText(
    Address.parse('47c0490ad9ff80fa4e00000001')!,
    Uint8List.fromList([...parseHex('4024e7d17894f3bfc974f62668')!, sent]),
    at: at,
    sent: sent,
    to: 'ab',
    toward: null,
    body: body,
  );

  /// The lines of a log, its first naming the version.
  List<String> lines(MemoryStore s) => s.text!.split('\n');

  test('a current bark.json round-trips', () async {
    final store = MemoryStore('bark.json');
    final s = await opened(store);
    await queue(s, text(7, 'hello'));
    final r = Received(1, [1, 2, 3], at, from: 'cd', sent: 5);
    s.received.add(r);
    await s.save(received: [r]);
    await s.setStopped(true);
    final saved = store.text!;
    expect(lines(store).first, '{"version":${MessageFile.version}}');
    final again = await opened(store);
    expect(store.fault, isNull);
    expect(store.text, saved);
    expect(again.outbox.single.text, 'hello');
    expect(again.received.single.from, 'cd');
    expect(again.stopped, isTrue);
  });

  test('a change adds a line, and the file is written whole once the '
      'changes in it outnumber twice what it holds', () async {
    final store = MemoryStore('bark.json');
    final s = await opened(store);
    final o = text(7, 'hello');
    await queue(s, o);
    // The header, the message, the state, and the end of the last line.
    expect(lines(store), hasLength(4));
    final before = store.text!;
    o.state = OutState.taken;
    await s.save(out: [o]);
    expect(store.text, startsWith(before));
    expect(lines(store), hasLength(5));
    expect(lines(store)[3], contains('"state":"taken"'));
    for (var i = 0; i < 20; i++) {
      await s.save(out: [o]);
      // Two held, the message and the state: never more than four changes.
      expect(lines(store).length, lessThanOrEqualTo(1 + 4 + 1));
    }
    final again = await opened(store);
    expect(again.outbox.single.state, OutState.taken);
  });

  test('a message dropped stays dropped', () async {
    final store = MemoryStore('bark.json');
    final s = await opened(store);
    final a = text(7, 'a'), b = text(8, 'b');
    await queue(s, a);
    await queue(s, b);
    s.outbox.remove(a);
    await s.save(dropped: [a]);
    final again = await opened(store);
    expect(again.outbox.map((o) => o.text), ['b']);
    await queue(again, text(9, 'c'));
    final third = await opened(store);
    expect(third.outbox.map((o) => o.text), ['b', 'c']);
  });

  test('a write cut off loses that change alone, and the file is written '
      'whole again', () async {
    final store = MemoryStore('bark.json');
    final s = await opened(store);
    await queue(s, text(7, 'kept'));
    await queue(s, text(8, 'cut'));
    final t = store.text!;
    // A kill halfway through the last line.
    store.text = t.substring(0, t.length - 20);
    final again = await opened(store);
    expect(store.fault, isNull);
    expect(again.outbox.map((o) => o.text), ['kept']);
    expect(store.text, endsWith('\n'));
    expect(store.text, isNot(contains('cut')));
    // What follows lands after whole lines.
    await queue(again, text(9, 'after'));
    final third = await opened(store);
    expect(third.outbox.map((o) => o.text), ['kept', 'after']);
  });

  test('a bark.json of version 3, the whole state as one object, reads '
      'and is written afresh as a log', () async {
    final old = jsonEncode({
      'version': 3,
      'outbox': [text(7, 'hello').toJson()],
      'received': [
        Received(
          1,
          [1, 2, 3],
          at,
          from: 'cd',
          sent: 5,
          reaction: '👍',
        ).toJson(),
      ],
      'nodes': [
        {
          'name': 'bark-fa4e00000001',
          'paired': true,
          'lost': false,
          'ringAfter': 0,
        },
      ],
      'stopped': true,
      'reactionsUsed': {'👍': 2},
    });
    final store = MemoryStore('bark.json')..text = old;
    final s = await opened(store);
    expect(store.fault, isNull);
    expect(store.aside, isEmpty);
    expect(s.outbox.single.text, 'hello');
    expect(s.received.single.reaction, '👍');
    expect(s.nodes.paired, {'bark-fa4e00000001'});
    expect(s.stopped, isTrue);
    expect(s.reactionsUsed, {'👍': 2});
    expect(lines(store).first, '{"version":${MessageFile.version}}');
    final again = await opened(store);
    expect(again.outbox.single.text, 'hello');
    expect(again.nodes.paired, {'bark-fa4e00000001'});
    expect(again.reactionsUsed, {'👍': 2});
  });

  test(
    'a bark.json of version 4, whose nodes held an item number in the '
    'ring, keeps its nodes with no message ID, and is written afresh',
    () async {
      final old = [
        jsonEncode({'version': 4}),
        jsonEncode([
          {'out': 1, 'o': text(7, 'hello').toJson()},
        ]),
        jsonEncode([
          {
            'state': {
              'nodes': [
                {
                  'name': 'bark-fa4e00000001',
                  'paired': true,
                  'lost': false,
                  'ringAfter': 0,
                },
                {
                  'name': 'bark-fa4e00000002',
                  'paired': false,
                  'lost': false,
                  'ringAfter': 12,
                },
              ],
              'stopped': false,
              'reactionsUsed': <String, int>{},
            },
          },
        ]),
        '',
      ].join('\n');
      final store = MemoryStore('bark.json')..text = old;
      final s = await opened(store);
      expect(store.fault, isNull);
      expect(store.aside, isEmpty);
      expect(s.outbox.single.text, 'hello');
      expect(s.nodes.paired, {'bark-fa4e00000001'});
      expect(s.nodes['bark-fa4e00000002']!.lastKept, isNull);
      expect(lines(store).first, '{"version":${MessageFile.version}}');
      expect(store.text, isNot(contains('ringAfter')));
      // The guest's node, with no ID, is not kept.
      expect(store.text, isNot(contains('bark-fa4e00000002')));
      s.nodes.of('bark-fa4e00000002').lastKept = 0x01020304;
      await s.save(state: true);
      final again = await opened(store);
      expect(again.nodes['bark-fa4e00000002']!.lastKept, 0x01020304);
    },
  );

  test('a file of a future version is set aside', () async {
    final future = '{"version":${MessageFile.version + 1}}\n';
    final store = MemoryStore('bark.json')..text = future;
    final s = await opened(store);
    expect(store.aside, {'bark.json.old-${MessageFile.version + 1}': future});
    expect(store.fault, contains('version ${MessageFile.version + 1}'));
    // The next change writes the current version afresh.
    await s.setStopped(true);
    expect(lines(store).first, '{"version":${MessageFile.version}}');
  });

  test('a line that does not read in the middle sets the file aside', () async {
    final store = MemoryStore('bark.json');
    final s = await opened(store);
    await queue(s, text(7, 'a'));
    final bad = store.text!.replaceFirst('\n', '\n[{"out":"x"}]\n');
    store.text = bad;
    await opened(store);
    expect(store.aside, {'bark.json.old-bad': bad});
  });

  test('a message sent again leaves the queue in the line that brings its '
      'new parts, so a kill keeps the old text or the new one', () async {
    final store = MemoryStore('bark.json');
    final s = await opened(store);
    final old = text(7, 'lost');
    await queue(s, old);
    final before = lines(store).length;
    final again = text(8, 'lost');
    s.outbox
      ..remove(old)
      ..add(again);
    await s.save(dropped: [old], out: [again]);
    expect(lines(store), hasLength(before + 1));
    final read = await opened(store);
    expect(read.outbox.map((o) => o.sent), [8]);
  });
}
