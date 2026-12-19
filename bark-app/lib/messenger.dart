// Texts, reactions, cards and fetches, sealed for the network and
// opened from it (spec "Phone link", "Mailbox"): what the person sends
// and receives, on top of the session's queue and inbox.

import 'dart:typed_data';

import 'package:characters/characters.dart';

import 'package:sodium/sodium.dart';

import 'app_layer.dart';
import 'card.dart';
import 'contacts.dart';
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
    session.sending.notFound = _notFound;
    contacts.added = (_) => _tries = _tries
        .then((_) => _tryUnopened())
        .catchError((Object e) => session.note('Unopened: $e'));
  }

  /// Whether the thread with the contact of this identity, in hex, is on
  /// the screen now.
  bool Function(String key) onScreen = (_) => false;

  /// A message given back for no way: nothing sends it again by itself,
  /// as a search of every relay in reach costs each airtime (roadmap
  /// D244), so the person is told, once. A text waits in its thread,
  /// which may not be the last of its conversation, so the notice says it
  /// unless that thread is on the screen; a reaction or the card the
  /// person sends again by choosing it again; a fetch is the mailbox's
  /// ([fetchNoWay]).
  void _noWay(Outgoing o) {
    final name = switch (o) {
      ToContact(:final to) => contacts.byKey(to)?.name,
      OutFetch() => null,
    };
    switch (o) {
      case OutText(:final to) when name != null && !onScreen(to):
        session.tellIn((w) => w.sendTextNoPath(name));
      case OutText():
        return;
      case OutFetch():
        fetchNoWay?.call(o);
      case OutReaction(:final emoji) when name != null:
        session.tellIn((w) => w.sendReactionNoPath(emoji, name));
      case OutCard() when name != null:
        session.tellIn((w) => w.sendCardNoPath(name));
      case OutHome() when name != null:
        session.tellIn((w) => w.sendHomeNoPath(name));
      case OutReaction() || OutCard() || OutHome():
        return;
    }
  }

  /// A text a not-there notice left not found: told as one that found no
  /// way is, and for the same reason, as nothing sends it again by itself.
  void _notFound(OutText o) {
    final name = contacts.byKey(o.to)?.name;
    if (name != null && !onScreen(o.to)) {
      session.tellIn((w) => w.sendTextNotFound(name));
    }
  }

  /// Told of a fetch given back for no way.
  void Function(OutFetch)? fetchNoWay;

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
  ///
  /// A text sent again, `attempt` above 0, keeps its `sent`, so a receiver
  /// takes no address from it ([Contact.heard]): it carries the address
  /// where it has the room, and never counts as having told it. Its words
  /// were measured against the card as it was, which may since have
  /// grown, as by a home set: a first message sent again whose card no
  /// longer fits whole carries no address in its header and leaves out
  /// the node the card names where the card has a home, so that it keeps
  /// an address, then the name's last characters, as far as it must; the
  /// whole name only where nothing else fits, which a receiver holding
  /// the card never takes ([_intro]). It fails for size only in the
  /// corner the spec names ("Phone link", The payload, Sent again).
  Future<(Uint8List, int)> _seal(
    Contact c,
    Address dst,
    List<Record> records, {
    int? sent,
    int attempt = 0,
  }) async {
    _writable(c);
    final card = me.card;
    final here = me.nodeAddress;
    if (!c.hasMine && card.home == null && here == null) {
      throw BadPayload.said((w) => w.sendNoReturnAddress);
    }
    sent ??= await me.nextSent();
    Header header(bool withAddress) => Header(
      greater(me.identity, c.card.identity),
      sent!,
      address: withAddress ? here : null,
      attempt: attempt,
    );
    final overhead = c.hasMine ? boxOverhead : introOverhead;
    List<Record> withCard(PersonCard k) => [
      if (!c.hasMine) CardRecord(k.encode()),
      ...records,
    ];
    bool fits(Header h, List<Record> rs) =>
        overhead + writePlain(h, rs).length <= maxAppPayload;
    final base = card.home == null
        ? card
        : PersonCard(
            card.identity,
            card.home,
            card.time,
            card.name,
            reads: card.reads,
          );
    PersonCard named(String n) => PersonCard(
      base.identity,
      base.home,
      base.time,
      n,
      now: base.now,
      nowAt: base.nowAt,
      reads: base.reads,
    );
    final name = card.name.characters.toList();
    final cards = [
      card,
      if (attempt > 0) ...[
        if (base != card) base,
        for (var n = name.length - 1; n >= 0; n--) named(name.take(n).join()),
      ],
    ];
    final told = cards.firstWhere(
      (k) => fits(header(false), withCard(k)),
      orElse: () => cards.last,
    );
    final all = withCard(told);
    final withAddress =
        _withAddress(c) &&
        (attempt == 0 || (told == card && fits(header(true), all)));
    if (withAddress && attempt == 0) {
      await contacts.put(c.copyWith(sentMine: here.toString()));
    }
    final to = recipientTag(sodium, c.card.identity, dst.id);
    final plain = writePlain(header(withAddress), all);
    if (!c.hasMine) {
      return (sealIntro(sodium, c.card.identity, to, plain), sent);
    }
    return (sealBox(_pair(c.card.identity), to, plain), sent);
  }

  /// Throws [BadPayload] for a contact whose card says their app reads
  /// only older payload versions than this app writes (spec "Phone link",
  /// The payload, Forms).
  void _writable(Contact c) {
    if (!c.readsOurs) throw BadPayload.said((w) => w.sendTheirAppOld);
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

  /// Sends a text to `c`, where a text to them goes now ([Contact.toward]);
  /// split into parts, queued in order, if one message does not hold it.
  Future<void> sendText(Contact c, String text) async {
    final t = c.toward(now());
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
  /// `sent`, in a row.
  Future<List<OutText>> _text(
    Contact c,
    String text,
    Toward toward,
    List<String> parts,
  ) async {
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
        ),
    ];
  }

  /// Sends the text whose parts are `outs` again, on the person's word,
  /// after a part's search found no way or it did not find them, to `c`
  /// where a new text goes now: the parts not known to have arrived, each
  /// with its `sent` and words and one attempt above the text's highest,
  /// so the network sees new messages, as the relays that searched keep
  /// their records of the old IDs; a receiver that had one shows it once
  /// (spec "Phone link", The payload, Sent again). The parts keep their
  /// place in the thread and their reaction.
  Future<void> sendAgain(Contact c, List<OutText> outs) async {
    final toward = c.toward(now());
    if (toward == null) throw BadPayload.said((w) => w.sendNoAddress(c.name));
    _writable(c);
    final attempt = highestAttempt(outs) + 1;
    final dst = c.addressOf(toward);
    final again = await session.sending.sendAgain(outs, (old) async {
      return [
        for (final o in old)
          OutText(
            dst,
            (await _seal(
              c,
              dst,
              [TextRecord(o.body, o.part, o.of)],
              sent: o.sent,
              attempt: attempt,
            )).$1,
            at: o.at,
            to: c.key,
            sent: o.sent,
            body: o.body,
            toward: toward,
            part: o.part,
            of: o.of,
            reaction: o.reaction,
            reactionSent: o.reactionSent,
            attempt: attempt,
            earlier: o.attempts,
          ),
      ];
    });
    if (again.isNotEmpty) {
      session.note(
        'Send ${again.map((o) => msgIdHex(o.id)).join(', ')}: sent again, '
        'attempt $attempt',
      );
    }
  }

  /// Sends the person's reaction, one emoji, to the text of `r`, naming
  /// it by its first part's `sent`; one replaces the one before, and goes
  /// again even if the same, as the person asked. Throws [BadPayload] if
  /// `emoji` is not one character, or the contact has no address now.
  Future<void> react(Received r, String emoji) async {
    final c = contacts.byKey(r.from);
    final first = r.first;
    // A thread offers reactions only on a contact's texts.
    if (c == null || first == null) return;
    final t = c.toward(now());
    if (t == null) throw BadPayload.said((w) => w.sendNoAddress(c.name));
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
      c.toward(now()) != null &&
      c.readsOurs &&
      (c.hasMine || me.card.home != null || me.nodeAddress != null);

  /// Sends the person's card to `c`.
  Future<void> sendCard(Contact c) async {
    final t = c.toward(now());
    if (t == null) return;
    final dst = c.addressOf(t);
    final (p, sent) = await _seal(c, dst, [CardRecord(me.card.encode())]);
    await session.sending.queue(
      OutCard(dst, p, at: now(), to: c.key, sent: sent, toward: t),
    );
  }

  /// Gives `c` the person's home `h`, with the key made for them there.
  Future<void> sendHome(Contact c, SharedHome h) async {
    final t = c.toward(now());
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
  /// sent, and those written after, to be sent to `here`, with `command`
  /// if one is given, which may be about the contact `about`. A home being
  /// tried, `to`, as one the person names before it is theirs, takes the
  /// place of theirs. The `live` round, which the fetch rules own, is
  /// kept beside it ([Me.fetched]). Returns the fetch's round. The
  /// fetches whose rounds are no longer kept leave the queue.
  Future<int?> fetch(
    Address here, {
    Command? command,
    String? about,
    Address? to,
    int? live,
  }) async {
    final home = to ?? me.home;
    if (home == null) return null;
    final sent = await fetchFrom(
      home,
      me.mailboxKey,
      here,
      command: command,
      about: about,
    );
    await me.fetched(sent, home, live: live);
    final l = me.leaving;
    final kept = {...me.rounds, ?l?.round, ?l?.leaveRound};
    await session.sending.dropFetches((o) => kept.contains(o.sent));
    return sent;
  }

  /// The newest round kept under which a reply has come: the live round
  /// as the app starts, before the fetch rules learn of it.
  int? get answeredRound {
    final answered = {
      for (final o in session.file.outbox.whereType<OutFetch>())
        if (o.answered) o.sent,
    };
    return me.rounds.where(answered.contains).firstOrNull;
  }

  /// The address the fetch `o` to the home named, read from it with the
  /// mailbox key; null if it does not open.
  Address? fetchedTo(OutFetch o) {
    try {
      return Fetch.open(sodium, me.mailboxKey, o.dst.id, o.payload).address;
    } on BadPayload {
      return null;
    }
  }

  /// Fetches from `home`, whose key is `key`, to `here`; the fetch's
  /// `sent`, which names its round. The fetch carries the person's tag at
  /// the home, and inside what came of a round before there ([Me.cameAt])
  /// and, for the replies, their tag at `here`.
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
      came: me.cameAt(home),
      command: command,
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

  /// Told of each item that opens, with its round and place, and whether
  /// it was new to the app.
  void Function(int round, int place, bool fresh)? itemCame;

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

  /// Reads one message from the node's inbox and keeps what it says. A
  /// summary or an item reply of no round the app keeps is dropped, as is
  /// a fetch or a payload of no form the app reads: none opens later.
  Future<void> receive(InboxMessage m) async {
    final p = m.payload;
    final String? dropped;
    switch (formOf(p)) {
      case Form.boxed || Form.introduction:
        await _take(m, p, mailbox: false);
        dropped = null;
      case Form.summary:
        dropped = await _summary(p) ? null : 'of no round';
      case Form.boxedItem || Form.introductionItem:
        dropped = await _item(m, p) ? null : 'of no round';
      case Form.fetch:
        dropped = 'a fetch';
      case null:
        dropped = 'of no form the app reads';
    }
    if (dropped != null) {
      session.note('Inbox ${msgIdHex(m.msgId)}: $dropped, dropped');
    }
  }

  /// Takes a boxed payload or an introduction, once: one taken already is
  /// dropped; one that opens for nobody here is kept to try again when a
  /// card comes ([_tryUnopened]). Its hash is kept only once what it
  /// changed is saved ([MessageFile.take]). Whether it was new: neither
  /// taken already nor a text shown already ([_records]).
  Future<bool> _take(
    InboxMessage m,
    List<int> p, {
    required bool mailbox,
  }) async {
    final file = session.file;
    final h = takenHash(sodium, p);
    if (file.taken.contains(h)) return false;
    final fresh = await _open(m, p, mailbox: mailbox);
    if (fresh == null) {
      await session.receiving.keepUnopened(
        Received(m.msgId, p, now(), mailbox: mailbox),
      );
    }
    await file.take(h);
    return fresh ?? true;
  }

  /// Opens a boxed payload or an introduction and keeps what it says,
  /// unless a rule of the payload drops it; null if it opens for nobody
  /// here, else whether it was new ([_records]).
  Future<bool?> _open(
    InboxMessage m,
    List<int> p, {
    required bool mailbox,
  }) async {
    switch (formOf(p)) {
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
        return null;
      case Form.introduction:
        final Uint8List plain;
        try {
          plain = openIntro(sodium, me.keys, p);
        } on BadPayload {
          return null;
        }
        return _intro(m, plain, mailbox);
      case _:
        return null;
    }
  }

  /// The passes of [_tryUnopened], one at a time.
  Future<void> _tries = Future.value();

  /// Tries again each payload kept unopened, once a card new to the app
  /// has come: one that opens takes its place, without the test of one
  /// taken already, as it was taken, and confirmed, when it came.
  Future<void> _tryUnopened() async {
    final file = session.file;
    for (final u in [...file.received.where((r) => r.from == null)]) {
      final opened = await _open(
        InboxMessage(u.id, u.payload),
        u.payload,
        mailbox: u.mailbox,
      );
      if (opened == null) continue;
      file.received.remove(u);
      session.changed();
      await file.save(forgotten: [u]);
    }
  }

  /// A round's summary, taken once as any payload is ([_take]), as one
  /// read again after its confirmation was lost would act again, such as
  /// sending a contact a home a second time: the fetch is answered.
  Future<bool> _summary(List<int> p) async {
    final file = session.file;
    final h = takenHash(sodium, p);
    if (file.taken.contains(h)) return true;
    for (final (round, key) in [..._rounds]) {
      final o = openSummary(sodium, key, round, p);
      if (o == null) continue;
      await session.sending.fetchAnswered(round);
      await me.gotSummary(round, o);
      await summarised?.call(round, o);
      await file.take(h);
      return true;
    }
    return false;
  }

  /// An item from the mailbox: its round is the one its check holds
  /// under, which answers that round's fetch too, should its summary be
  /// lost. The item is taken, and then its place kept, which the next
  /// fetch confirms (spec "Mailbox", The answer, What came). One of no
  /// round kept is dropped; it comes again.
  Future<bool> _item(InboxMessage m, List<int> p) async {
    for (final (round, key) in [..._rounds]) {
      final item = openItem(sodium, key, round, p);
      if (item == null) continue;
      final fresh = await _take(m, item, mailbox: true);
      final place = placeOf(p)!;
      await me.took(round, place);
      await session.sending.fetchAnswered(round);
      itemCame?.call(round, place, fresh);
      return true;
    }
    return false;
  }

  /// A boxed payload opened, from `c`, or from the person if null: what
  /// it says is kept, unless it is malformed or the person's own come
  /// back. Whether it was new ([_records]).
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
      return true;
    }
    // A message of the person's own, sent back to them.
    if (h.greater != greater(them, me.identity)) return true;
    if (c != null) {
      await contacts.put(
        c
            .copyWith(verified: true, knowsMine: c.sentMine)
            .heard(h.sent, h.address, now()),
      );
    }
    return _records(m, hex(them), h, rs, mailbox);
  }

  /// An introduction opened: what it says is kept, unless it is malformed
  /// or the person's own come back. Whether it was new ([_records]).
  Future<bool> _intro(InboxMessage m, Uint8List plain, bool mailbox) async {
    final Header h;
    final List<Record> rs;
    final PersonCard card;
    try {
      (h, rs) = readPlain(plain);
      card = PersonCard.decode((rs.first as CardRecord).card);
    } catch (_) {
      return true;
    }
    if (h.greater != greater(card.identity, me.identity)) return true;
    final known = contacts.byKey(card.key);
    if (known != null && known.verified) {
      // A first message of theirs that a box overtook on the way, or
      // anyone's who holds both cards: its text is kept, marked, but it
      // changes nothing a box has proven, so a forger can only add
      // marked texts.
      return _records(
        m,
        card.key,
        h,
        rs.whereType<TextRecord>(),
        mailbox,
        intro: true,
      );
    }
    // A card sent again may hold its name shortened to fit ([_seal]): it
    // never shortens the name held.
    final shortened =
        known != null &&
        h.attempt > 0 &&
        card.name.characters.length < known.card.name.characters.length;
    final kept = shortened
        ? PersonCard(
            card.identity,
            card.home,
            card.time,
            known.card.name,
            now: card.now,
            nowAt: card.nowAt,
            reads: card.reads,
          )
        : card;
    await contacts.put(
      (known ?? Contact(kept, '', cameByMessage: true))
          .withCard(kept, now())
          .heard(h.sent, h.address, now()),
    );
    return _records(m, card.key, h, rs.skip(1), mailbox, intro: true);
  }

  /// Keeps what the records `rs` from `from` say. A text or part shown
  /// already, of the same `sent`, part and words, is a copy sent again
  /// ([Header.attempt]): taken, neither shown nor told of (spec "Phone
  /// link", The payload). Whether the message was new: false for such a
  /// copy alone.
  Future<bool> _records(
    InboxMessage m,
    String from,
    Header h,
    Iterable<Record> rs,
    bool mailbox, {
    bool intro = false,
  }) async {
    var fresh = true;
    for (final r in rs) {
      switch (r) {
        case TextRecord() when _shown(from, h.sent, r):
          session.note(
            'Inbox ${msgIdHex(m.msgId)}: a text shown already, attempt '
            '${h.attempt}',
          );
          fresh = false;
        case TextRecord(:final text, :final part, :final of):
          // A new text brings an archived conversation back before it is
          // told, so the person finds it where the notification leads.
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
    return fresh;
  }

  /// Whether the text record `r`, sent by `from` at `sent`, is shown
  /// already: a part of the same number and count, with the same words.
  bool _shown(String from, int sent, TextRecord r) => session.file.received.any(
    (x) =>
        x.from == from &&
        x.sent == sent &&
        x.part == r.part &&
        x.of == r.of &&
        x.body == r.text,
  );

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
        await contacts.put(Contact(card, '').withCard(card, now()));
      }
    } else if (card.time >= c.card.time) {
      // Of the same time, it may name the node they use now.
      await contacts.put(c.withCard(card, now()));
    }
  }
}
