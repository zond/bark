// Where a text to a contact goes (spec "Mailbox", Where a text goes): the
// one place they were last known at, from their messages or their card,
// the newer winning, while that is under a minute old; older, their home;
// without one, that place however old. Reactions, cards and a home given
// go by the same rule; a card's link time counts no later than its
// arrival.

import 'dart:convert';

import 'package:bark_app/app_layer.dart';
import 'package:bark_app/card.dart';
import 'package:bark_app/contacts.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/outgoing.dart';
import 'package:bark_app/store.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final now = DateTime.utc(2026, 11, 6, 12);
  final home = Address(Position.fromDegrees(50.45, 30.52), List.filled(6, 1));
  final there = Address(Position.fromDegrees(50.40, 30.60), List.filled(6, 2));

  final node = Address(Position.fromDegrees(50.44, 30.50), List.filled(6, 3));

  /// Olena's contact from her card, which names `at` as linked `linked`
  /// ago.
  Contact contact(Address? home, {Address? at, Duration? linked}) {
    final c = PersonCard(
      List.filled(32, 5),
      home,
      0,
      'Olena',
      now: at,
      nowAt: sentOf(now.subtract(linked ?? const Duration(hours: 1))),
    );
    return Contact(c, 'Olena').withCard(c, now);
  }

  /// Heard from at `there`, `age` ago.
  Contact wrote(Contact c, Duration age) {
    final at = now.subtract(age);
    return c.heard(sentOf(at), there, at);
  }

  test('nothing written from: the home, else the node on the card', () {
    expect(contact(home).toward(now), Toward.home);
    expect(contact(home).addressOf(Toward.home).toString(), home.toString());
    final temporary = contact(null, at: node);
    expect(temporary.toward(now), Toward.there);
    expect(temporary.addressOf(Toward.there).toString(), node.toString());
    // A card made before its phone used a node names none.
    expect(contact(null).toward(now), isNull);
  });

  test('one last known place: the newer of a message and a card wins', () {
    // A message newer than the card's link time moves the place.
    var c = wrote(contact(null, at: node), const Duration(minutes: 30));
    expect(c.place.toString(), there.toString());
    expect(c.placeAt, now.subtract(const Duration(minutes: 30)));
    // An older card does not move it back; a newer one does.
    final card = c.card;
    PersonCard linked(Duration ago) => PersonCard(
      card.identity,
      null,
      0,
      'Olena',
      now: node,
      nowAt: sentOf(now.subtract(ago)),
    );
    c = c.withCard(linked(const Duration(hours: 2)), now);
    expect(c.place.toString(), there.toString());
    c = c.withCard(linked(const Duration(minutes: 5)), now);
    expect(c.place.toString(), node.toString());
    expect(c.placeAt, now.subtract(const Duration(minutes: 5)));
    // A message older than the card's link time does not move it.
    c = wrote(c, const Duration(minutes: 10));
    expect(c.place.toString(), node.toString());
    // A newer message without an address: still there, known later.
    final later = now.subtract(const Duration(minutes: 1));
    c = c.heard(sentOf(later), null, later);
    expect(c.place.toString(), node.toString());
    expect(c.placeAt, later);
  });

  test('a card with a home over a fresh place: there while fresh', () {
    final c = contact(home, at: node, linked: const Duration(seconds: 30));
    expect(c.toward(now), Toward.there);
    expect(
      contact(home, at: node, linked: const Duration(hours: 1)).toward(now),
      Toward.home,
    );
  });

  test('at 59 seconds where they wrote from, at 61 their home', () {
    final c = wrote(contact(home), const Duration(seconds: 59));
    expect(c.toward(now), Toward.there);
    expect(c.addressOf(Toward.there).toString(), there.toString());
    expect(c.toward(now.add(const Duration(seconds: 2))), Toward.home);
    // A minute exactly is no longer under a minute.
    expect(c.toward(now.add(const Duration(seconds: 1))), Toward.home);
  });

  test('without a home, where they wrote from however old', () {
    final c = wrote(contact(null), const Duration(seconds: 59));
    expect(c.toward(now), Toward.there);
    expect(c.toward(now.add(const Duration(seconds: 2))), Toward.there);
    expect(c.toward(now.add(const Duration(days: 30))), Toward.there);
  });

  test('a message without an address keeps the place and renews it', () {
    var c = wrote(contact(home), const Duration(minutes: 5));
    expect(c.toward(now), Toward.home);
    final at = now.subtract(const Duration(seconds: 30));
    c = c.heard(sentOf(at), null, at);
    expect(c.toward(now), Toward.there);
    expect(c.addressOf(Toward.there).toString(), there.toString());
  });

  test('mail fetched late counts from when it was written', () {
    // Written ten minutes ago, arrived now.
    final written = now.subtract(const Duration(minutes: 10));
    final c = contact(home).heard(sentOf(written), there, now);
    expect(c.placeAt, written);
    expect(c.toward(now), Toward.home);
    // A `sent` ahead of the phone's clock counts from the arrival.
    final ahead = contact(home)
        .heard(sentOf(now.add(const Duration(minutes: 10))), there, now);
    expect(ahead.placeAt, now);
    expect(ahead.toward(now.add(const Duration(seconds: 59))), Toward.there);
    expect(ahead.toward(now.add(const Duration(seconds: 61))), Toward.home);
  });

  test('written from their home: the home', () {
    final at = now.subtract(const Duration(seconds: 10));
    final c = contact(home).heard(sentOf(at), home, at);
    expect(c.toward(now), Toward.home);
  });

  test('a card linked ahead of this phone\'s clock counts from its '
      'arrival', () {
    final c = contact(null, at: node, linked: const Duration(hours: -2));
    expect(c.placeAt, now);
    expect(c.toward(now.add(const Duration(seconds: 61))), Toward.there);
    final h = contact(home, at: node, linked: const Duration(hours: -2));
    expect(h.toward(now.add(const Duration(seconds: 59))), Toward.there);
    expect(h.toward(now.add(const Duration(seconds: 61))), Toward.home);
  });

  // "contacts.json 3 ... the migration marks every stored card as reading
  // payload version 3" (spec "Phone link", Versions).
  test('contacts.json 2 is read with every card reading version 3', () async {
    final old = contact(home).copyWith(
      card: PersonCard(List.filled(32, 5), home, 0, 'Olena', reads: 2),
    );
    final j = {
      'version': 2,
      'contacts': [old.toJson()],
      'archived': <String>[],
    };
    final store = MemoryStore('contacts.json')..text = jsonEncode(j);
    final c = Contacts(store);
    await c.load();
    expect(store.fault, isNull);
    expect(c.list.single.card.reads, formatVersion);
    expect(c.list.single.card.reads, 3);
    // Saved, it is version 3, and a version 3 file keeps what it says.
    await c.put(c.list.single.copyWith(name: 'O'));
    expect(store.state!['version'], 3);
    final kept = {
      ...store.state!,
      'contacts': [old.toJson()],
    };
    store.text = jsonEncode(kept);
    final again = Contacts(store);
    await again.load();
    expect(again.list.single.card.reads, 2);
  });
}
