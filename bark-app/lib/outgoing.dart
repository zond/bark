// A message the phone sends, one type a kind: a text, a reaction, the
// person's card or home given to a contact, and a fetch from their
// mailbox. All share how the node takes them (spec "Phone link",
// Sending, Given back); each holds only what its kind carries.

import 'dart:typed_data';

import 'app_layer.dart' show maxAttempt;
import 'link.dart';

enum OutState {
  /// Waiting in the app for the node to be ready.
  queued,

  /// Written; the node has not answered yet.
  writing,

  /// The node has it.
  taken,

  /// The node gave it back, for [Outgoing.why]: offered again by itself
  /// once the node can take it, busy or with no neighbour, and for no way
  /// only on the person's word (spec "Phone link", Given back).
  givenBack,

  /// The node will never take it as written: it answered the write with
  /// an error other than not ready.
  refused,
}

/// Which of a contact's addresses a message went to.
enum Toward {
  /// The node they were last known at, from their messages or their
  /// card (roadmap D162).
  there,

  /// Their home's mailbox, the address on their card.
  home,
}

sealed class Outgoing {
  final Address dst;
  final Uint8List payload;
  final int id;

  /// When the person queued it, for ordering a conversation.
  final DateTime at;

  /// Its `sent`, by which the other side names it.
  final int sent;

  OutState state;

  /// Why the node gave it back, while [state] is [OutState.givenBack].
  Why? why;
  DateTime? retryAt;
  String? error;

  Outgoing(
    this.dst,
    this.payload, {
    required this.at,
    required this.sent,
    this.state = OutState.queued,
    this.why,
  }) : id = msgId(dst, payload);

  /// Its kind's name, as stored and as the debug screen shows it.
  String get kind;

  /// What it carries, in words for the debug screen; a text's own words.
  String get text;

  /// Given back because its search found no way: it waits for the person.
  bool get noWay => state == OutState.givenBack && why == Why.noWay;

  /// Whether it asks for notices of what became of it: a text a person
  /// writes does; a fetch, a reaction, a card or a home does not (spec
  /// "Phone link", Sending, Notices).
  bool get asks => false;

  /// Leaves the given-back state to be offered to the node again.
  void requeue() {
    state = OutState.queued;
    why = null;
    retryAt = null;
  }

  /// One form for every kind, each field at its place and a kind's
  /// absent one at the value it always had, as `bark.json` and the
  /// identity file keep it.
  Map<String, dynamic> toJson() {
    final t = this is OutText ? this as OutText : null;
    final f = this is OutFetch ? this as OutFetch : null;
    return {
      'dst': dst.toString(),
      'payload': hex(payload),
      'at': at.toIso8601String(),
      'kind': kind,
      'to': switch (this) {
        ToContact(:final to) => to,
        OutFetch(:final about) => about,
      },
      if (f?.command case final c?) 'command': hex(c),
      'sent': sent,
      'body': switch (this) {
        OutText(:final body) => body,
        OutReaction(:final emoji) => emoji,
        _ => null,
      },
      'toward': switch (this) {
        ToContact(:final toward) => toward.name,
        OutFetch() => null,
      },
      'part': t?.part ?? 1,
      'of': t?.of ?? 1,
      'answered': f?.answered ?? false,
      'reaction': t?.reaction,
      'reactionSent': t?.reactionSent ?? 0,
      // An answer the app did not hear may have been a take; offered
      // again, the same message has the same ID and is one message to
      // every node.
      'state': (state == OutState.writing ? OutState.queued : state).name,
      if (why case final w?) 'why': w.name,
      'retryAt': retryAt?.toIso8601String(),
      'error': error,
      if (t != null) 'attempts': [for (final a in t.attempts) a.toJson()],
    };
  }

  static Outgoing fromJson(Map<String, dynamic> j) {
    final dst = Address.parse(j['dst'] as String)!;
    final payload = parseHex(j['payload'] as String)!;
    final at = DateTime.parse(j['at'] as String);
    final sent = j['sent'] as int;
    final state = OutState.values.byName(j['state'] as String);
    final why = state != OutState.givenBack
        ? null
        : Why.values.byName(j['why'] as String);
    final to = j['to'] as String?;
    // Where a message to a contact went; a fetch has none.
    Toward toward() => Toward.values.byName(j['toward'] as String);
    final Outgoing o = switch (j['kind']) {
      'text' => OutText(
        dst,
        payload,
        at: at,
        sent: sent,
        to: to!,
        toward: toward(),
        body: j['body'] as String,
        part: j['part'] as int,
        of: j['of'] as int,
        reaction: j['reaction'] as String?,
        reactionSent: j['reactionSent'] as int,
        attempts: [
          for (final a in j['attempts'] as List)
            Attempt.fromJson(a as Map<String, dynamic>),
        ],
        state: state,
        why: why,
      ),
      'reaction' => OutReaction(
        dst,
        payload,
        at: at,
        sent: sent,
        to: to!,
        toward: toward(),
        emoji: j['body'] as String,
        state: state,
        why: why,
      ),
      'card' => OutCard(
        dst,
        payload,
        at: at,
        sent: sent,
        to: to!,
        toward: toward(),
        state: state,
        why: why,
      ),
      'home' => OutHome(
        dst,
        payload,
        at: at,
        sent: sent,
        to: to!,
        toward: toward(),
        state: state,
        why: why,
      ),
      'fetch' => OutFetch(
        dst,
        payload,
        at: at,
        sent: sent,
        about: to,
        // Absent from a fetch without one.
        command: switch (j['command']) {
          null => null,
          final c => parseHex(c as String)!,
        },
        answered: j['answered'] as bool,
        state: state,
        why: why,
      ),
      final k => throw FormatException('a sent message of kind $k'),
    };
    return o
      ..retryAt = j['retryAt'] == null
          ? null
          : DateTime.parse(j['retryAt'] as String)
      ..error = j['error'] as String?;
  }
}

/// A message to a contact.
sealed class ToContact extends Outgoing {
  /// The contact's identity in hex.
  final String to;

  /// Which of the contact's addresses it went to.
  final Toward toward;

  ToContact(
    super.dst,
    super.payload, {
    required super.at,
    required super.sent,
    required this.to,
    required this.toward,
    super.state,
    super.why,
  });
}

/// A text, or one part of a text split in several.
class OutText extends ToContact {
  /// Its words.
  final String body;

  /// Its number and the count of parts, for a part of a split text; 1 of
  /// 1 otherwise.
  final int part;
  final int of;

  /// The other side's reaction, one emoji, and the `sent` of the message
  /// that carried it, so that an older one coming late does not replace
  /// it.
  String? reaction;
  int reactionSent;

  /// Each time this part was sent, the first first; the last is this
  /// message, its payload and ID. A part sent again keeps its `sent` and
  /// words, so its earlier attempts may yet be told of (spec "Phone
  /// link", The payload, Sent again).
  final List<Attempt> attempts;

  /// `earlier` are the attempts before this one, which is `attempt`; or
  /// with `attempts`, as stored, all of them, the last this message's.
  OutText(
    super.dst,
    super.payload, {
    required super.at,
    required super.sent,
    required super.to,
    required super.toward,
    required this.body,
    this.part = 1,
    this.of = 1,
    this.reaction,
    this.reactionSent = 0,
    int attempt = 0,
    List<Attempt> earlier = const [],
    List<Attempt>? attempts,
    super.state,
    super.why,
  }) : attempts = attempts ?? [...earlier] {
    if (attempts == null) {
      this.attempts.add(Attempt(attempt, id, toward));
    } else if (attempts.isEmpty || attempts.last.id != id) {
      throw const FormatException('a text whose last attempt is not its own');
    }
  }

  @override
  bool get asks => true;

  @override
  String get kind => 'text';

  @override
  String get text => body;

  /// The `sent` of its text's first part, which names the text.
  int get first => sent - part + 1;

  /// The attempt of this message, the newest.
  int get attempt => attempts.last.number;

  /// An arrived notice named one of its attempts: it reached the node it
  /// was addressed to. The mark stays, whatever comes after.
  Attempt? get arrivedAt => attempts.where((a) => a.arrived).firstOrNull;
  bool get arrived => arrivedAt != null;

  /// A not-there notice named its newest attempt and none has arrived:
  /// their node did not take it.
  bool get notFound => attempts.last.notThere && !arrived;
}

/// One time a part of a text was sent: its attempt, its message ID, where
/// it went, and what notices told of it.
class Attempt {
  /// 0 when first sent, up to `maxAttempt`.
  final int number;
  final int id;
  final Toward toward;

  /// An arrived notice named it.
  bool arrived;

  /// A not-there notice named it.
  bool notThere;

  Attempt(
    this.number,
    this.id,
    this.toward, {
    this.arrived = false,
    this.notThere = false,
  });

  Map<String, dynamic> toJson() => {
    'attempt': number,
    'id': id,
    'toward': toward.name,
    'arrived': arrived,
    'notThere': notThere,
  };

  static Attempt fromJson(Map<String, dynamic> j) => Attempt(
    j['attempt'] as int,
    j['id'] as int,
    Toward.values.byName(j['toward'] as String),
    arrived: j['arrived'] as bool,
    notThere: j['notThere'] as bool,
  );
}

/// The person's reaction to a received text.
class OutReaction extends ToContact {
  /// One emoji.
  final String emoji;

  OutReaction(
    super.dst,
    super.payload, {
    required super.at,
    required super.sent,
    required super.to,
    required super.toward,
    required this.emoji,
    super.state,
    super.why,
  });

  @override
  String get kind => 'reaction';

  @override
  String get text => 'Reaction $emoji';
}

/// The person's card.
class OutCard extends ToContact {
  OutCard(
    super.dst,
    super.payload, {
    required super.at,
    required super.sent,
    required super.to,
    required super.toward,
    super.state,
    super.why,
  });

  @override
  String get kind => 'card';

  @override
  String get text => 'Your card';
}

/// The person's home, given to a contact.
class OutHome extends ToContact {
  OutHome(
    super.dst,
    super.payload, {
    required super.at,
    required super.sent,
    required super.to,
    required super.toward,
    super.state,
    super.why,
  });

  @override
  String get kind => 'home';

  @override
  String get text => 'A home at your node';
}

/// A fetch from the person's mailbox, sent to their home node.
class OutFetch extends Outgoing {
  /// The contact a command on it is about, in hex, if any.
  final String? about;

  /// Its command (spec "Mailbox", The owner's commands), by which its
  /// summary's outcome is read.
  final Uint8List? command;

  /// A reply of its round came from the home node.
  bool answered;

  OutFetch(
    super.dst,
    super.payload, {
    required super.at,
    required super.sent,
    this.about,
    this.command,
    this.answered = false,
    super.state,
    super.why,
  });

  @override
  String get kind => 'fetch';

  @override
  String get text => 'Fetch from your mailbox';
}

/// The highest attempt among a text's `parts`.
int highestAttempt(List<OutText> parts) =>
    parts.map((o) => o.attempt).reduce((a, b) => a > b ? a : b);

/// Whether every part of the text of `parts` has arrived (spec "Phone
/// link", Sending, Notices): a part cancelled has not.
bool allArrived(List<OutText> parts) =>
    parts.length == parts.first.of && parts.every((o) => o.arrived);

/// Whether the text of `parts` waits for the person: a part not arrived
/// was given back for no way or not found, and none is being handed
/// over.
bool waitsForPerson(List<OutText> parts) =>
    parts.any((o) => !o.arrived && (o.noWay || o.notFound)) &&
    !parts.any((o) => o.state == OutState.writing);

/// Whether Send again is offered for the text of `parts`: it waits for the
/// person, and its highest attempt is below the highest the payload holds
/// (spec "Phone link", The payload, Sent again).
bool mayResend(List<OutText> parts) =>
    waitsForPerson(parts) && !sentMost(parts);

/// Whether the text of `parts` was sent as many times as the payload
/// counts, so that it cannot be sent again.
bool sentMost(List<OutText> parts) => highestAttempt(parts) >= maxAttempt;
