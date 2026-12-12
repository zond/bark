// The stored form of each kind of sent message, byte for byte: `bark.json`
// and the identity file carry it, and a phone reads only the forms it
// writes, so a change here sets every phone's queue aside.

import 'dart:convert';
import 'dart:typed_data';

import 'package:bark_app/link.dart';
import 'package:bark_app/session.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final at = DateTime.utc(2026, 12, 12, 10);
  final dst = Address.parse('47c0490ad9ff80fa4e00000001')!;
  final payload = Uint8List.fromList([1, 2, 3]);

  /// What the file keeps of `o`, and that it reads back to the same.
  String stored(Outgoing o) {
    final text = jsonEncode(o.toJson());
    expect(
      jsonEncode(Outgoing.fromJson(jsonDecode(text) as Map<String, dynamic>)),
      text,
    );
    return text;
  }

  const head =
      '"dst":"47c0490ad9ff80fa4e00000001","payload":"010203",'
      '"at":"2026-12-12T10:00:00.000Z"';
  const tail = '"retryAt":null,"error":null';

  test('a text part, with its reaction and the IDs it replaced', () {
    final o = Outgoing(
      dst,
      payload,
      at: at,
      kind: OutKind.text,
      to: 'ab',
      sent: 9,
      body: 'hello',
      toward: Toward.home,
      part: 2,
      of: 3,
      reaction: '👍',
      reactionSent: 4,
      replaced: [5, 6],
    );
    expect(
      stored(o),
      '{$head,"kind":"text","to":"ab","sent":9,"body":"hello",'
      '"toward":"home","part":2,"of":3,"answered":false,"reaction":"👍",'
      '"reactionSent":4,"state":"queued",$tail,"replaced":[5,6]}',
    );
  });

  test('a text given back, kept with why and its wait', () {
    final o = Outgoing(
      dst,
      payload,
      at: at,
      kind: OutKind.text,
      to: 'ab',
      sent: 9,
      body: 'hi',
      toward: Toward.there,
      state: OutState.givenBack,
      why: Why.busy,
    )..retryAt = at.add(const Duration(seconds: 30));
    expect(
      stored(o),
      '{$head,"kind":"text","to":"ab","sent":9,"body":"hi",'
      '"toward":"there","part":1,"of":1,"answered":false,"reaction":null,'
      '"reactionSent":0,"state":"givenBack","why":"busy",'
      '"retryAt":"2026-12-12T10:00:30.000Z","error":null}',
    );
  });

  test('a text being written is kept as queued', () {
    final o = Outgoing(
      dst,
      payload,
      at: at,
      kind: OutKind.text,
      to: 'ab',
      sent: 9,
      body: 'hi',
      toward: Toward.there,
      state: OutState.writing,
    );
    expect(stored(o), contains('"state":"queued"'));
  });

  test('a reaction', () {
    final o = Outgoing(
      dst,
      payload,
      at: at,
      kind: OutKind.reaction,
      to: 'ab',
      sent: 9,
      body: '❤',
      toward: Toward.there,
    );
    expect(
      stored(o),
      '{$head,"kind":"reaction","to":"ab","sent":9,"body":"❤",'
      '"toward":"there","part":1,"of":1,"answered":false,"reaction":null,'
      '"reactionSent":0,"state":"queued",$tail}',
    );
  });

  test('a card, refused', () {
    final o = Outgoing(
      dst,
      payload,
      at: at,
      kind: OutKind.card,
      to: 'ab',
      sent: 9,
      toward: Toward.home,
      state: OutState.refused,
    )..error = 'no';
    expect(
      stored(o),
      '{$head,"kind":"card","to":"ab","sent":9,"body":null,'
      '"toward":"home","part":1,"of":1,"answered":false,"reaction":null,'
      '"reactionSent":0,"state":"refused","retryAt":null,"error":"no"}',
    );
  });

  test('a home given', () {
    final o = Outgoing(
      dst,
      payload,
      at: at,
      kind: OutKind.home,
      to: 'ab',
      sent: 9,
      toward: Toward.there,
    );
    expect(
      stored(o),
      '{$head,"kind":"home","to":"ab","sent":9,"body":null,'
      '"toward":"there","part":1,"of":1,"answered":false,"reaction":null,'
      '"reactionSent":0,"state":"queued",$tail}',
    );
  });

  test('a fetch with a command about a contact, answered', () {
    final o = Outgoing(
      dst,
      payload,
      at: at,
      kind: OutKind.fetch,
      sent: 9,
      to: 'cd',
      command: Uint8List.fromList([7, 8]),
      answered: true,
    );
    expect(
      stored(o),
      '{$head,"kind":"fetch","to":"cd","command":"0708","sent":9,'
      '"body":null,"toward":null,"part":1,"of":1,"answered":true,'
      '"reaction":null,"reactionSent":0,"state":"queued",$tail}',
    );
  });

  test('a plain fetch', () {
    final o = Outgoing(dst, payload, at: at, kind: OutKind.fetch, sent: 9);
    expect(
      stored(o),
      '{$head,"kind":"fetch","to":null,"sent":9,"body":null,"toward":null,'
      '"part":1,"of":1,"answered":false,"reaction":null,"reactionSent":0,'
      '"state":"queued",$tail}',
    );
  });

  test('one given back before the node said why reads as busy', () {
    final j = jsonDecode(
      '{$head,"kind":"card","to":"ab","sent":9,"body":null,'
      '"toward":"home","part":1,"of":1,"answered":false,"reaction":null,'
      '"reactionSent":0,"state":"givenBack",$tail}',
    ) as Map<String, dynamic>;
    final o = Outgoing.fromJson(j);
    expect(o.state, OutState.givenBack);
    expect(o.why, Why.busy);
  });

  test('a text kept before it said where it went reads without', () {
    final j = jsonDecode(
      '{$head,"kind":"text","to":"ab","sent":9,"body":"hi",'
      '"part":1,"of":1,"answered":false,"reaction":null,'
      '"reactionSent":0,"state":"taken",$tail}',
    ) as Map<String, dynamic>;
    expect(Outgoing.fromJson(j).toward, isNull);
  });
}
