// The owner of the person's home (spec "Mailbox", The owner's commands;
// "Phone link", The node's owner): whether the person is it, the seat
// taken at the home, and the commands sent to it on a fetch from anywhere,
// with what the home did with them.

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:sodium/sodium.dart';

import 'app_layer.dart';
import 'contacts.dart';
import 'l10n.dart';
import 'link.dart';
import 'mailbox.dart';
import 'me.dart';
import 'messenger.dart';
import 'outgoing.dart';
import 'session.dart';

class Owner extends ChangeNotifier {
  final Sodium sodium;
  final Session session;
  final Me me;
  final Contacts contacts;
  final Messenger messenger;
  final Mailbox mailbox;

  Owner({
    required this.sodium,
    required this.session,
    required this.me,
    required this.contacts,
    required this.messenger,
    required this.mailbox,
  }) {
    session.addListener(seen);
  }

  @override
  void dispose() {
    session.removeListener(seen);
    super.dispose();
  }

  /// The person's record at their home, as Phones lists it while the
  /// phone is paired there; null elsewhere.
  PhoneRecord? get _ownRecord {
    if (!mailbox.atHome || session.guest) return null;
    return session.admin.phones?.where((r) => r.mine).firstOrNull;
  }

  /// The home holds the person's key as its owner's: as Phones says it at
  /// the home, else as its last summary said.
  bool get isOwner => _ownRecord?.owner ?? me.owner;

  /// Keeps what Phones says at the home, so that it holds away from it.
  void seen() {
    final r = _ownRecord;
    if (r != null) unawaited(me.setOwner(r.owner));
  }

  /// The home's records as the owner's list last gave them, for the
  /// person away from it; at a node, Phones gives its records. Kept only
  /// in this run of the app, as a list is asked for when wanted.
  List<PhoneRecord>? get listed {
    final l = _listed, h = me.home;
    return l != null && h != null && l.home == hex(h.id) ? l.records : null;
  }

  ({String home, List<PhoneRecord> records})? _listed;

  void _list(Outgoing o, List<PhoneRecord> records) =>
      _listed = (home: hex(o.dst.id), records: records);

  /// Sends `c` to the home on a fetch, from the node the phone is on or
  /// the next, its answer coming with the mail; what to tell the person.
  Future<String> _command(Command c, {String? about}) async {
    final h = me.home;
    if (h == null) return tr.mailboxNoHomeNode;
    return mailbox.ask(
      h,
      command: c,
      about: about,
      sent: tr.mailboxSentHome,
      waits: tr.homeCommandWaits,
    );
  }

  /// At the home, with no owner, takes the seat: the key written to Home
  /// again takes an empty one (spec "Phone link", Settings).
  Future<String> becomeOwner() async {
    if (!mailbox.atHome) return tr.mailboxNotAtHome;
    await session.admin.writeHome(me.mailboxKey.extractBytes());
    return isOwner ? tr.mailboxYouOwner : tr.mailboxNotTaken;
  }

  /// Asks the home for the people whose home it is.
  Future<String> askList() => _command(const ListCommand());

  /// Asks the home to stop keeping the mail of `r`'s person.
  Future<String> removeHome(PhoneRecord r) => _command(RemoveCommand(r.number));

  /// Asks the home to make `r`'s person its owner.
  Future<String> handOver(PhoneRecord r) => _command(HandOverCommand(r.number));

  /// Gives `c` a home at the person's: a key made for them, their tag
  /// there and their card's name go to the home, and once it has them `c`
  /// is sent the home and the key ([obeyed]). The key is kept for that
  /// home, so that asking again after a lost answer adds no second record.
  Future<String> shareHome(Contact was) async {
    final c = contacts.byKey(was.key) ?? was;
    final h = me.home;
    if (h == null) return tr.mailboxNoHomeNode;
    if (!isOwner) return tr.mailboxOnlyOwner;
    var share = c.share;
    if (share == null || hex(share.home.id) != hex(h.id)) {
      share = (home: h, key: sodium.randombytes.buf(keyLen));
      await contacts.put(c.copyWith(share: share));
    }
    final add = AddCommand(
      share.key,
      recipientTag(sodium, c.card.identity, h.id),
      c.card.name,
    );
    return _command(add, about: c.key);
  }

  /// What the home did with the command of the fetch `o`, which `s`
  /// answers; told to the person once.
  Future<void> obeyed(OutFetch o, RoundSummary s) async {
    final bytes = o.command;
    final outcome = s.outcome;
    if (bytes == null || outcome == null) return;
    final Command c;
    try {
      c = Command.decode(bytes);
    } on BadPayload {
      return;
    }
    String? name(int number) {
      final r = listed?.where((r) => r.number == number).firstOrNull;
      return r == null || r.name.isEmpty ? null : r.name;
    }

    final String? news;
    switch ((c, outcome)) {
      case (_, Outcome.notAllowed):
        news = tr.mailboxNotOwner;
      case (AddCommand(), Outcome.ok || Outcome.already):
        final to = contacts.byKey(o.about);
        final share = to?.share;
        if (to == null || share == null) {
          news = null;
        } else {
          await messenger.sendHome(to, share);
          news = tr.mailboxShared(to.name);
        }
      case (AddCommand(), Outcome.full):
        news = tr.mailboxHomeFull;
      case (ListCommand(), Outcome.ok):
        _list(o, s.list ?? const []);
        news = null;
      case (RemoveCommand(:final number), Outcome.ok):
        news = tr.mailboxRemoved;
        if (listed case final l?) {
          _list(o, [...l.where((r) => r.number != number)]);
        }
      case (HandOverCommand(:final number), Outcome.ok):
        news = switch (name(number)) {
          null => tr.mailboxNewOwner,
          final n => tr.mailboxIsOwner(n),
        };
        if (listed case final l?) {
          _list(o, [for (final r in l) r.copyWith(owner: r.number == number)]);
        }
      case (RemoveCommand() || HandOverCommand(), Outcome.noSuchHome):
        news = tr.mailboxGone;
      default:
        news = null;
    }
    session.note('Command ${c.runtimeType}: ${outcome.name}');
    if (news != null) mailbox.news = news;
    notifyListeners();
  }
}
