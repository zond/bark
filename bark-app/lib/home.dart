// The person's home (spec "Mailbox"; "Phone link", Home): making a node
// the home, by hand, by a home given or by one the person names, and
// removing it, the home before being left (`old_home.dart`); the offer of
// a guest's node as the home (roadmap D165); and what the node linked
// says of the person's key.

import 'package:flutter/foundation.dart';

import 'app_layer.dart';
import 'ble_link.dart';
import 'contacts.dart';
import 'l10n.dart';
import 'link.dart';
import 'mailbox.dart';
import 'me.dart';
import 'messenger.dart';
import 'node_admin.dart';
import 'nodes.dart';
import 'old_home.dart';
import 'outgoing.dart';
import 'owner.dart';
import 'session.dart';

class Home extends ChangeNotifier {
  final Session session;
  final Me me;
  final Contacts contacts;
  final Messenger messenger;
  final Mailbox mailbox;
  final Owner owner;
  final OldHome oldHome;

  /// The public node the phone uses as a guest, once an errand has read
  /// it (`Links.guestHere`).
  final NodeRecord? Function() guestHere;

  /// Connects to a node as the person's tap does, pairing with it
  /// (`Links.connect`).
  final Future<void> Function(FoundNode) connect;

  Home({
    required this.session,
    required this.me,
    required this.contacts,
    required this.messenger,
    required this.mailbox,
    required this.owner,
    required this.oldHome,
    required this.guestHere,
    required this.connect,
  });

  /// The connected node holds a mailbox key the phone can clear, is not
  /// the person's home and is not one the app is leaving by itself
  /// ([OldHome]): the app does not know why it holds it, so the person
  /// says whether it forgets them.
  bool get holdsOtherKey {
    final h = session.admin.nodeHome, n = session.node;
    final leaving =
        n != null && hex(me.leaving?.home.id ?? const []) == hex(n.id);
    return !mailbox.atHome && h != null && h.mine && !leaving;
  }

  /// The connected node, not the person's home, is someone else's. Only
  /// its keeper, or a removal by the code on its screen, takes that key.
  bool get othersHome {
    final h = session.admin.nodeHome;
    return !mailbox.atHome && h != null && !h.mine && h.set;
  }

  /// The person's home does not hold their mailbox key now: a phone
  /// paired with it may have removed it ([NodeAdmin.homeRemoved]).
  bool get homeKeyGone =>
      mailbox.atHome &&
      session.admin.nodeHome?.mine == false &&
      session.admin.homeRemoved;

  /// Makes the connected node, at `a`, the person's home: it is given the
  /// mailbox key and is the home only if it then says it holds one. The
  /// home before is left ([OldHome.leave]). The new card goes to every
  /// contact if its address changed. Returns what to tell the person.
  Future<String> makeHome(Address a) async {
    final n = session.node;
    if (n == null) return tr.mailboxNotConnected;
    final h = await session.admin.writeHome(me.keys.mailbox.extractBytes());
    if (!h.mine) return tr.mailboxRefused;
    final left = !mailbox.atHome && await oldHome.leave();
    if (await me.setHome(a)) await messenger.sendCardToAll();
    owner.seen();
    return left ? tr.mailboxIsHomeLeft : tr.mailboxIsHome;
  }

  /// Removes the home. Connected to the home, it forgets the mailbox key;
  /// elsewhere the home is left ([OldHome.leave]).
  Future<String> noHome() async {
    if (me.home == null) return tr.mailboxNoHome;
    final at = mailbox.atHome;
    final h = at ? await session.admin.writeHome(null) : null;
    if (h != null && h.mine) return tr.mailboxRefusedStillHome;
    final left = !at && await oldHome.leave();
    if (await me.setHome(null)) await messenger.sendCardToAll();
    return left ? tr.mailboxHomeRemovedLeft : tr.mailboxHomeRemoved;
  }

  /// Makes the home that `c`, its owner, gave the person theirs, with the
  /// key they were given; the home before is left ([OldHome.leave]). A
  /// fetch from the node the phone is on, or the next one, shows the home
  /// holds the key. Nothing goes back to `c`.
  Future<String> useGift(Contact was) async {
    final c = contacts.byKey(was.key) ?? was;
    final g = c.gift;
    if (g == null) return tr.mailboxNoGift;
    final left =
        me.home != null &&
        hex(me.home!.id) != hex(g.home.id) &&
        await oldHome.leave();
    if (await me.setHome(g.home, key: g.key)) await messenger.sendCardToAll();
    await contacts.put(c.copyWith(gift: null));
    await mailbox.fetchHereOrNext();
    final home = nodeLabel(g.home.id);
    return left ? tr.mailboxNodeIsHomeLeft(home) : tr.mailboxNodeIsHome(home);
  }

  /// The person declines the home `c` gave them.
  Future<void> declineGift(Contact c) => contacts.put(c.copyWith(gift: null));

  /// The person's home is `a`, they say, as after their identity came
  /// back from its words: a fetch to it with the key their identity makes,
  /// from the node the phone is on or the next, makes it the home once its
  /// summary comes ([answered]); without one nothing changes.
  Future<String> tryHome(Address a) async {
    if (me.home != null) return tr.mailboxHasHome;
    final node = nodeLabel(a.id);
    return mailbox.ask(
      a,
      sent: tr.mailboxAsking(node),
      waits: tr.homeAskWaits(node),
    );
  }

  /// The home the person named last ([tryHome]) while it has not
  /// answered: whether it waits for a node to be asked from, whether its
  /// wait is over, as it did not answer, and whether that is for the
  /// network finding no way there.
  ({Address home, bool waits, bool over, bool noWay})? get tried {
    if (me.home != null) return null;
    if (mailbox.namedWaits case final a?) {
      return (home: a, waits: true, over: false, noWay: false);
    }
    final o = session.file.outbox.whereType<OutFetch>().lastOrNull;
    final l = me.leaving?.home;
    if (o == null || o.answered || o.command != null) return null;
    if (l != null && hex(l.id) == hex(o.dst.id)) return null;
    return (
      home: o.dst,
      waits: false,
      over: session.sending.fetchWaiting != o,
      noWay: o.noWay,
    );
  }

  /// A summary of the fetch of `round` came, other than the home being
  /// left's: of a home the person named, which is theirs now, or of a
  /// command, which is the owner's ([Owner.obeyed]).
  Future<void> answered(int round, RoundSummary s) async {
    final o = session.file.outbox
        .whereType<OutFetch>()
        .where((o) => o.sent == round)
        .firstOrNull;
    if (o == null) return;
    if (s.outcome == Outcome.removed) return _homeRemoved(o);
    if (me.home == null && o.command == null) {
      if (await me.setHome(o.dst)) await messenger.sendCardToAll();
      // Its summary is now the home's: what it keeps, its owner, what it
      // reads.
      await me.gotSummary(round, s);
      session.note('Home: ${nodeName(o.dst.id)} answered, now the home');
      mailbox.news = tr.mailboxNodeIsHome(nodeLabel(o.dst.id));
      notifyListeners();
      return;
    }
    await owner.obeyed(o, s);
  }

  /// The node the fetch `o` went to says it no longer keeps the person's
  /// mail (spec "Mailbox", The answer). If it is the home, the person has
  /// none now, and the card without it goes to the contacts, as for No
  /// home node; a home they named ([tryHome]) changes nothing.
  Future<void> _homeRemoved(OutFetch o) async {
    final h = me.home;
    session.note('Home: ${nodeName(o.dst.id)} says the home was removed');
    if (h == null || hex(h.id) != hex(o.dst.id)) {
      session.tellIn((w) => w.mailboxKeepsNot(nodeLabel(o.dst.id)));
      return;
    }
    if (await me.setHome(null)) await messenger.sendCardToAll();
    session.tellIn((w) => w.mailboxHomeGone);
  }

  /// Takes the mailbox key from a connected node that is not the home,
  /// on the person's word ([holdsOtherKey]).
  Future<String> clearKey() async {
    final h = await session.admin.writeHome(null);
    return h.mine ? tr.mailboxRefusedStillKeeps : tr.mailboxForgotYou;
  }

  /// Whether the first screen offers the public node the phone uses as a
  /// guest ([guestHere]) as the home, while none is set, once it has a
  /// place and if it can be a home and takes a pairing. Not again in the
  /// app's run once the person said not now.
  bool get offerHome {
    if (_homeNotNow || me.home != null) return false;
    final g = guestHere()?.asGuest;
    return g != null && g.address != null && g.homeable && g.room != 0;
  }

  /// The person declined the offer of the home in this run of the app.
  bool _homeNotNow = false;

  /// The person declines the offer of the home.
  void notHome() {
    _homeNotNow = true;
    notifyListeners();
  }

  /// Makes the node the phone is on the person's home ([makeHome]). A
  /// public node it uses as a guest is paired with first, by the code its
  /// screen shows ([connect]), as only the paired phone may give a node
  /// the mailbox key (spec "Phone link", Pairing); a pairing that fails
  /// throws, and the phone goes on using the node as a guest. Returns what
  /// to tell the person.
  Future<String> homeHere() async {
    final g = guestHere();
    if (g != null && g.asGuest!.room == 0) return tr.fullNode;
    if (g != null) await connect(g.heard!);
    final s = session;
    final a = s.address;
    if (!s.connected || s.guest || a == null) return tr.mailboxNotPaired;
    if (!canBeHome(s.status, s.node)) {
      return s.node?.flashFails ?? false
          ? tr.homeNeedsFlash
          : tr.mailboxNeedsPower;
    }
    return makeHome(a);
  }
}
