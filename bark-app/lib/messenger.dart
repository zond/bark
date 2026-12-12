// Texts, reactions, cards and fetches, sealed for the network and
// opened from it (spec "Phone link", "Mailbox"): what the person sends
// and receives, on top of the session's queue and inbox.

import 'dart:typed_data';

import 'package:sodium/sodium.dart';

import 'app_layer.dart';
import 'card.dart';
import 'contacts.dart';
import 'l10n.dart';
import 'link.dart';
import 'me.dart';
import 'outgoing.dart';
import 'received.dart';
import 'session.dart';

class Messenger {
  final Sodium sodium;
  final Me me;
  final Contacts contacts;
  final Session session;
  final DateTime Function() now;

  Messenger(this.sodium, this.me, this.contacts, this.session, this.now) {
    session.receiving.reader = receive;
    session.admin.homeKey = (n) =>
        isHome(n.id) ? me.mailboxKey.extractBytes() : null;
    session.recipient = (n) => recipientTag(sodium, me.identity, n.id);
    session.name = () => me.name;
    session.admin.nextSent = me.nextSent;
    session.sending.foundNoWay = _noWay;
  }

  /// Whether the thread with the contact of this identity, in hex, is on
  /// the screen now.
  bool Function(String key) onScreen = (_) => false;

  /// A message given back for no way: nothing sends it again by itself,
  /// as a search of every relay in reach costs each airtime (roadmap
  /// D244), so the person is told, once. A text waits in its thread,
  /// which may not be the last of its conversation, so the notice says it
  /// unless that thread is on the screen; a reaction or the card the
  /// person sends again by choosing it again; a fetch by fetching.
  void _noWay(Outgoing o) {
    final name = switch (o) {
      ToContact(:final to) => contacts.byKey(to)?.name,
      OutFetch() => null,
    };
    switch (o) {
      case OutText(:final to) when name != null && !onScreen(to):
        session.tellIn((w) => w.sendTextNoWay(name));
      case OutText():
        return;
      case OutFetch():
        if (isHome(o.dst.id)) session.sending.fetchNews = tr.mailboxFetchNoWay;
      case OutReaction(:final emoji) when name != null:
        session.tellIn((w) => w.sendReactionNoWay(emoji, name));
      case OutCard() when name != null:
        session.tellIn((w) => w.sendCardNoWay(name));
      case OutHome() when name != null:
        session.tellIn((w) => w.sendHomeNoWay(name));
      case OutReaction() || OutCard() || OutHome():
        return;
    }
  }

  /// Whether the node of `id` is the person's home: a home is known by its
  /// node ID, as its position may be corrected.
  bool isHome(List<int> id) {
    final h = me.home;
    return h != null && hex(h.id) == hex(id);
  }

  /// `crypto_box_beforenm` of each contact, made once; keyed by both
  /// identities, so a restored identity makes its own.
  final Map<String, SivKeys> _pairs = {};

  SivKeys _pair(List<int> them) => _pairs.putIfAbsent(
    '${me.key}/${hex(them)}',
    () =>
        SivKeys.pair(sodium, Uint8List.fromList(them), me.keys.pair.secretKey),
  );

  /// Seals `records` to `c` at `dst`: boxed once `c` holds the person's
  /// card, else a first message with it. Being verified cannot choose:
  /// only a box verifies, so two people waiting for it would never send
  /// one. The header names the node the person writes from, the one
  /// connected or the last, until `c` has answered a message that named
  /// it. Returns the payload and its `sent`.
  Future<(Uint8List, int)> _seal(
    Contact c,
    Address dst,
    List<Record> records, {
    int? sent,
  }) async {
    final card = me.card;
    final here = me.nodeAddress;
    if (!c.hasMine && card.home == null && here == null) {
      throw BadPayload.said((w) => w.sendNoReturnAddress);
    }
    sent ??= await me.nextSent();
    final withAddress = _withAddress(c);
    final header = Header(
      greater(me.identity, c.card.identity),
      sent,
      withAddress ? here : null,
    );
    if (withAddress) {
      await contacts.put(c.copyWith(sentMine: here.toString()));
    }
    final to = recipientTag(sodium, c.card.identity, dst.id);
    if (!c.hasMine) {
      final plain = writePlain(header, [CardRecord(card.encode()), ...records]);
      return (sealIntro(sodium, c.card.identity, to, plain), sent);
    }
    return (
      sealBox(_pair(c.card.identity), to, writePlain(header, records)),
      sent,
    );
  }

  /// Whether the header names the node the person writes from: until `c`
  /// has answered a message that named it.
  bool _withAddress(Contact c) {
    final here = me.nodeAddress;
    return here != null && c.knowsMine != here.toString();
  }

  /// The plaintext's room for records in a message to `c` now: a first
  /// message also carries the person's card.
  int _recordRoom(Contact c) =>
      maxAppPayload -
      (c.hasMine ? boxOverhead : introOverhead + 2 + me.card.encode().length) -
      5 -
      (_withAddress(c) ? Address.len : 0);

  /// `text` as the parts a message to `c` holds now, one if it fits.
  List<String> partsOf(Contact c, String text) =>
      splitText(text, _recordRoom(c) - 1);

  /// Sends a text to `c`, to the address `toward` names, by default the
  /// one the person need not choose; split into parts, queued in order,
  /// if one message does not hold it.
  Future<void> sendText(Contact c, String text, {Toward? toward}) async {
    final t = toward ?? c.unasked(now());
    if (t == null) throw BadPayload.said((w) => w.sendNoAddress(c.name));
    for (final o in await _text(c, text, t, _checked(c, text))) {
      await session.sending.queue(o);
    }
  }

  /// The parts `text` takes to `c` now, or throws [BadPayload] for a text
  /// that cannot go, before anything is sealed.
  List<String> _checked(Contact c, String text) {
    if (!c.hasMine && me.card.home == null && me.nodeAddress == null) {
      throw BadPayload.said((w) => w.sendNoReturnAddress);
    }
    final parts = partsOf(c, text);
    final n = parts.length;
    if (n > maxParts) throw BadPayload.said((w) => w.sendTooLong(n, maxParts));
    return parts;
  }

  /// `parts` of a text sealed to `c` at `toward`, each with its own
  /// `sent`, in a row; the first names the IDs it is sent again in place
  /// of, `replaced`, and the reaction `was` the old text's.
  Future<List<OutText>> _text(
    Contact c,
    String text,
    Toward toward,
    List<String> parts, {
    List<int> replaced = const [],
    OutText? was,
  }) async {
    final n = parts.length;
    final first = await me.nextSents(n);
    final dst = c.addressOf(toward);
    return [
      for (final (i, part) in parts.indexed)
        OutText(
          dst,
          (await _seal(c, dst, [
            TextRecord(part, i + 1, n),
          ], sent: first + i)).$1,
          at: now(),
          to: c.key,
          sent: first + i,
          body: part,
          toward: toward,
          part: i + 1,
          of: n,
          replaced: i == 0 ? replaced : const [],
          reaction: was?.reaction,
          reactionSent: was?.reactionSent ?? 0,
        ),
    ];
  }

  /// Sends the text whose parts are `outs` again, on the person's word,
  /// after its search found no way, to `c` at the address `toward` names:
  /// whole, as a new text with new `sent`, at the end of the thread, as
  /// the relays that searched keep their records of each part's ID (spec
  /// "Phone link", Given back). A receiver that had it shows both. The
  /// reaction on it stays; one they give the old text later names a
  /// `sent` the phone no longer has, and is dropped.
  Future<void> sendAgain(Contact c, List<OutText> outs, Toward toward) async {
    final text = outs.map((o) => o.body).join();
    final parts = _checked(c, text);
    final again = await session.sending.sendAgain(
      outs,
      (replaced) =>
          _text(c, text, toward, parts, replaced: replaced, was: outs.first),
    );
    if (again) {
      session.note(
        'Send ${outs.map((o) => msgIdHex(o.id)).join(', ')}: sent again as '
        'a new text',
      );
    }
  }

  /// Sends the person's reaction, one emoji, to the text of `r`, naming
  /// it by its first part's `sent`; one replaces the one before, and goes
  /// again even if the same, as the person asked. Throws [BadPayload] if
  /// `emoji` is not one character.
  Future<void> react(Received r, String emoji) async {
    final c = contacts.byKey(r.from);
    final t = c?.unasked(now());
    final first = r.first;
    if (c == null || t == null || first == null) return;
    final dst = c.addressOf(t);
    final (p, sent) = await _seal(c, dst, [ReactionRecord(first, emoji)]);
    final parts = session.receiving.partsOf(r).nonNulls.toList();
    for (final x in parts) {
      x.reaction = emoji;
    }
    session.file.usedReaction(emoji);
    await session.sending.queue(
      OutReaction(
        dst,
        p,
        at: now(),
        to: c.key,
        sent: sent,
        emoji: emoji,
        toward: t,
      ),
      received: parts,
      state: true,
    );
  }

  /// Whether [sendCard] can send to `c` now: `c` has an address, and the
  /// person one to answer to, unless `c` holds their card ([_seal]).
  bool canSendCard(Contact c) =>
      c.unasked(now()) != null &&
      (c.hasMine || me.card.home != null || me.nodeAddress != null);

  /// Sends the person's card to `c`.
  Future<void> sendCard(Contact c) async {
    final t = c.unasked(now());
    if (t == null) return;
    final dst = c.addressOf(t);
    final (p, sent) = await _seal(c, dst, [CardRecord(me.card.encode())]);
    await session.sending.queue(
      OutCard(dst, p, at: now(), to: c.key, sent: sent, toward: t),
    );
  }

  /// Gives `c` the person's home `h`, with the key made for them there.
  Future<void> sendHome(Contact c, SharedHome h) async {
    final t = c.unasked(now());
    if (t == null) throw BadPayload.said((w) => w.sendNoAddress(c.name));
    final dst = c.addressOf(t);
    final (p, sent) = await _seal(c, dst, [HomeRecord(h.home, h.key)]);
    await session.sending.queue(
      OutHome(dst, p, at: now(), to: c.key, sent: sent, toward: t),
    );
  }

  /// Sends the person's card to every contact. Only the person's word
  /// sends it, as a card to every contact on each change of the home's
  /// position flooded the mesh (roadmap D126).
  Future<void> sendCardToAll() async {
    final t = me.cardTime;
    for (final c in [...contacts.list]) {
      await sendCard(c);
    }
    await me.setCardSent(t);
  }

  /// Asks the home node for the newest batch of the items it has not
  /// sent, to be sent to `here`, with `command` if one is given, which may
  /// be about the contact `about`. A home being tried, `to`, as one the
  /// person names before it is theirs, takes the place of theirs.
  Future<void> fetch(
    Address here, {
    Command? command,
    String? about,
    Address? to,
  }) async {
    final home = to ?? me.home;
    if (home == null) return;
    final sent = await fetchFrom(
      home,
      me.mailboxKey,
      here,
      command: command,
      about: about,
    );
    await me.fetched(sent);
  }

  /// Fetches from `home`, whose key is `key`, to `here`; the fetch's
  /// `sent`, which names its round. The fetch carries the person's tag at
  /// the home, and inside, for the replies, their tag at `here`.
  Future<int> fetchFrom(
    Address home,
    SecureKey key,
    Address here, {
    Command? command,
    String? about,
  }) async {
    final sent = await me.nextSent();
    final f = Fetch(
      sent,
      here,
      recipientTag(sodium, me.identity, here.id),
      command,
    );
    final p = f.seal(
      sodium,
      key,
      home.id,
      recipientTag(sodium, me.identity, home.id),
    );
    await session.sending.queue(
      OutFetch(
        home,
        p,
        at: now(),
        sent: sent,
        about: about,
        command: command?.encode(),
      ),
    );
    return sent;
  }

  /// Told of each summary that opens, with its round, after the fetch is
  /// marked answered.
  Future<void> Function(int round, RoundSummary s)? summarised;

  /// Told of each item that opens, with its round.
  void Function(int round)? itemCame;

  /// The rounds whose replies still open, each with its key: the person's
  /// latest fetches, and those of the home they are leaving.
  Iterable<(int, SecureKey)> get _rounds sync* {
    for (final r in me.rounds) {
      yield (r, me.mailboxKey);
    }
    final l = me.leaving;
    if (l == null) return;
    final key = _leavingKey(l);
    for (final r in [l.round, l.leaveRound]) {
      if (r != null) yield (r, key);
    }
  }

  /// The key of the home being left, made once.
  SecureKey _leavingKey(Leaving l) {
    final k = _left;
    if (k != null && k.$1 == l) return k.$2;
    _left?.$2.dispose();
    return (_left = (l, SecureKey.fromList(sodium, l.key))).$2;
  }

  (Leaving, SecureKey)? _left;

  /// Reads one message from the node's inbox and keeps what it says.
  Future<void> receive(InboxMessage m) async {
    if (!await _open(m, m.payload, mailbox: false)) {
      if (session.file.received.any((r) => r.id == m.msgId && r.from == null)) {
        return;
      }
      await session.receiving.addReceived(Received(m.msgId, m.payload, now()));
    }
  }

  /// Opens a payload; false if it opens for nobody here.
  Future<bool> _open(
    InboxMessage m,
    List<int> p, {
    required bool mailbox,
  }) async {
    switch (formOf(p)) {
      case Form.summary:
        return _summary(p);
      case Form.boxedItem || Form.introductionItem:
        return _item(m, p);
      case Form.boxed:
        for (final c in [...contacts.list, null]) {
          final them = c?.card.identity ?? me.identity;
          final Uint8List plain;
          try {
            plain = openBox(_pair(them), p);
          } on BadPayload {
            continue;
          }
          return _boxed(m, them, c, plain, mailbox);
        }
        return false;
      case Form.introduction:
        try {
          return await _intro(m, openIntro(sodium, me.keys, p), mailbox);
        } on BadPayload {
          return false;
        }
      case Form.fetch || null:
        return false;
    }
  }

  /// A round's summary: the fetch is answered, and the latest round's
  /// count of what stays at home is what the inbox button shows.
  Future<bool> _summary(List<int> p) async {
    for (final (round, key) in [..._rounds]) {
      final o = openSummary(sodium, key, round, p);
      if (o == null) continue;
      final latest = me.rounds.isNotEmpty && round == me.rounds.first;
      await session.sending.fetchAnswered(
        round,
        nothingNew: o.nothingNew && o.outcome == null,
        remaining: latest ? o.remaining : 0,
      );
      await me.gotSummary(round, o);
      await summarised?.call(round, o);
      return true;
    }
    return false;
  }

  /// An item from the mailbox: it carries no proof of its round, so each
  /// round's stream is tried until the item opens, which answers that
  /// round's fetch too, should its summary be lost. One that opens under
  /// no round is kept as any payload that opens for nobody.
  Future<bool> _item(InboxMessage m, List<int> p) async {
    for (final (round, key) in [..._rounds]) {
      final item = openItem(sodium, key, round, p);
      if (item == null) return false;
      if (!await _open(m, item, mailbox: true)) continue;
      await session.sending.fetchAnswered(round, nothingNew: false);
      itemCame?.call(round);
      return true;
    }
    return false;
  }

  Future<bool> _boxed(
    InboxMessage m,
    Uint8List them,
    Contact? c,
    Uint8List plain,
    bool mailbox,
  ) async {
    final Header h;
    final List<Record> rs;
    try {
      (h, rs) = readPlain(plain);
    } on BadPayload {
      return false;
    }
    // A message of the person's own, sent back to them.
    if (h.greater != greater(them, me.identity)) return false;
    if (c != null) {
      await contacts.put(
        c
            .copyWith(verified: true, knowsMine: c.sentMine)
            .heard(h.sent, h.address, now()),
      );
    }
    await _records(m, hex(them), h, rs, mailbox);
    return true;
  }

  Future<bool> _intro(InboxMessage m, Uint8List plain, bool mailbox) async {
    final Header h;
    final List<Record> rs;
    final PersonCard card;
    try {
      (h, rs) = readPlain(plain);
      card = PersonCard.decode((rs.first as CardRecord).card);
    } catch (_) {
      return false;
    }
    if (h.greater != greater(card.identity, me.identity)) return false;
    final known = contacts.byKey(card.key);
    if (known != null && known.verified) {
      // A first message of theirs that a box overtook on the way, or
      // anyone's who holds both cards: its text is kept, marked, but it
      // changes nothing a box has proven, so a forger can only add
      // marked texts.
      await _records(
        m,
        card.key,
        h,
        rs.whereType<TextRecord>(),
        mailbox,
        intro: true,
      );
      return true;
    }
    await contacts.put(
      (known ?? Contact(card, '', cameByMessage: true))
          .withCard(card)
          .heard(h.sent, h.address, now()),
    );
    await _records(m, card.key, h, rs.skip(1), mailbox, intro: true);
    return true;
  }

  Future<void> _records(
    InboxMessage m,
    String from,
    Header h,
    Iterable<Record> rs,
    bool mailbox, {
    bool intro = false,
  }) async {
    for (final r in rs) {
      switch (r) {
        case TextRecord(:final text, :final part, :final of):
          final dup = session.file.received.any(
            (x) => x.from == from && x.sent == h.sent,
          );
          if (!dup) {
            // A new text brings an archived conversation back before it
            // is told, so the person finds it where the notification
            // leads.
            await contacts.unarchive(from);
            await session.receiving.addReceived(
              Received(
                m.msgId,
                m.payload,
                now(),
                from: from,
                sent: h.sent,
                body: text,
                mailbox: mailbox,
                part: part,
                of: of,
                intro: intro,
              ),
            );
          }
        case ReactionRecord(:final sent, :final emoji):
          final parts = [
            for (final o in session.file.outbox)
              if (o is OutText && o.to == from && o.first == sent) o,
          ];
          if (parts.isEmpty || h.sent <= parts.first.reactionSent) break;
          for (final o in parts) {
            o.reaction = emoji;
            o.reactionSent = h.sent;
          }
          await session.file.save(out: parts);
        case CardRecord(:final card):
          await _card(from, card);
        case HomeRecord(:final home, :final key):
          final c = contacts.byKey(from);
          if (c != null) {
            await contacts.put(c.copyWith(gift: (home: home, key: key)));
          }
      }
    }
  }

  /// A card in a message: the sender's own replaces their card unless it
  /// is older; another's is a new contact, unless it is known.
  Future<void> _card(String from, Uint8List bytes) async {
    final PersonCard card;
    try {
      card = PersonCard.decode(bytes);
    } on BadCard {
      return;
    }
    final c = contacts.byKey(card.key);
    if (c == null) {
      if (card.key != me.key) {
        await contacts.put(Contact(card, '').withCard(card));
      }
    } else if (card.time >= c.card.time) {
      // Of the same time, it may name the node they use now.
      await contacts.put(c.withCard(card));
    }
  }
}
