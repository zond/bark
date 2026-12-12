// A message the phone kept from its node's inbox (spec "Phone link",
// Receiving).

import 'dart:typed_data';

import 'link.dart';

/// A received text, or a payload that did not open: kept for the debug
/// screen, in no conversation.
class Received {
  final int id;
  final Uint8List payload;
  final DateTime at;

  /// The sender's identity in hex; null if the payload did not open.
  final String? from;

  /// Its `sent`, by which a reaction names it.
  final int? sent;

  /// The text.
  final String? body;

  /// It came out of the person's mailbox.
  final bool mailbox;

  /// Its number and the count of parts, for a part of a split text; 1 of
  /// 1 otherwise.
  final int part;
  final int of;

  /// It came as a first message, which anyone holding the person's card
  /// and its sender's could have made.
  final bool intro;

  /// The person's reaction to it, one emoji.
  String? reaction;

  Received(
    this.id,
    List<int> payload,
    this.at, {
    this.from,
    this.sent,
    this.body,
    this.mailbox = false,
    this.part = 1,
    this.of = 1,
    this.intro = false,
    this.reaction,
  }) : payload = Uint8List.fromList(payload);

  String get text => body ?? '(did not open) ${hex(payload)}';

  /// The `sent` of its text's first part, which names the text.
  int? get first => switch (sent) {
    final s? => s - part + 1,
    null => null,
  };

  /// Whether `o` is a part of the same text from the same sender.
  bool sameText(Received o) =>
      from != null && o.from == from && o.first == first && o.of == of;

  Map<String, dynamic> toJson() => {
    'id': id,
    'payload': hex(payload),
    'at': at.toIso8601String(),
    'from': from,
    'sent': sent,
    'body': body,
    'mailbox': mailbox,
    'part': part,
    'of': of,
    'intro': intro,
    'reaction': reaction,
  };

  static Received fromJson(Map<String, dynamic> j) => Received(
    j['id'] as int,
    parseHex(j['payload'] as String)!,
    DateTime.parse(j['at'] as String),
    from: j['from'] as String?,
    sent: j['sent'] as int?,
    body: j['body'] as String?,
    mailbox: j['mailbox'] as bool,
    part: j['part'] as int,
    of: j['of'] as int,
    intro: j['intro'] as bool,
    reaction: j['reaction'] as String?,
  );
}
