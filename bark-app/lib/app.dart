// What every screen shares, made of objects each with one job, which
// take what they use by their constructors: the person (`me.dart`), their
// contacts, the session with the node, the messages sealed and opened
// (`messenger.dart`), how the phone reaches a node over Bluetooth
// (`links.dart`) and its search (`search.dart`), the fetches from the
// home (`mailbox.dart`), the home (`home.dart`), the leave of the one
// before (`old_home.dart`) and its owner (`owner.dart`), moving to a new
// phone (`moving.dart`), a node's install (`installs.dart`), and the
// updates of the node and the app. The model composes them, and says
// what the link's notification and the first screen say of them.

import 'dart:async';

import 'package:clock/clock.dart';

import 'package:flutter/foundation.dart';
import 'package:sodium/sodium.dart';

import 'alerts.dart';
import 'app_layer.dart' show recipientTag;
import 'app_update.dart';
import 'boot_clock.dart';
import 'contacts.dart';
import 'identity_file.dart';
import 'installs.dart';
import 'l10n.dart';
import 'links.dart';
import 'link.dart';
import 'home.dart';
import 'mailbox.dart';
import 'me.dart';
import 'messenger.dart';
import 'moving.dart';
import 'old_home.dart';
import 'owner.dart';
import 'phone_notifier.dart';
import 'phone_place.dart';
import 'releases.dart';
import 'session.dart';
import 'store.dart';
import 'updater.dart';

class AppModel {
  final Sodium sodium;

  final Me me;
  final Session session;
  final Contacts contacts;
  late final Messenger messenger;
  final DateTime Function() now;

  /// A monotonic clock, which a wall clock set back or on does not move:
  /// on the phone time since boot, sleep included ([bootClock]); by
  /// default a stopwatch, which the tests' fake time moves.
  final Duration Function() mono;
  static Duration Function() _since(Stopwatch w) =>
      () => w.elapsed;
  final Notifier notifier;

  /// The identity file and the 12 words: moving to another phone.
  late final Moving moving;

  /// The fetches from the person's home.
  late final Mailbox mailbox;

  /// The person's home, the one they leave, and its owner.
  late final Home home;
  late final OldHome oldHome;
  late final Owner owner;

  /// A node's install, which the search waits for.
  late final Installs installs = Installs(
    session: session,
    clock: now,
    situation: () => links.situation(),
  );

  /// How the phone reaches a node over Bluetooth.
  late final Links links;
  late final Alerts alerts;

  /// The latest release, against this app and the connected node.
  final Releases releases;

  /// The download and install of a newer app.
  late final AppUpdate appUpdate = AppUpdate(apks, notifier.installApk)
    ..noted = session.note;

  /// Where a newer app's APK is kept.
  final Apks apks;

  /// Where the phone is, asked only on the person's tap.
  final PhonePlace place;

  AppModel({
    required this.sodium,
    required this.me,
    required this.session,
    required this.contacts,
    required this.now,
    Duration Function()? mono,
    this.notifier = const NoNotifier(),
    Releases? releases,
    this.apks = const NoApks(),
    PasswordKey passwordKey = argon2id,
    PhonePlace? place,
    Future<bool> Function()? bluetoothAllowed,
    Future<void> Function()? requestBluetooth,
  }) : mono = mono ?? _since(clock.stopwatch()..start()),
       releases = releases ?? Releases(MemoryStore('release'), now: now),
       place = place ?? AndroidPlace(noted: session.note) {
    this.releases.noted = session.note;
    moving = Moving(
      sodium: sodium,
      passwordKey: passwordKey,
      me: me,
      contacts: contacts,
      session: session,
    );
    messenger = Messenger(sodium, me, contacts, session, now);
    // First of the session's listeners, so that the card's node is kept
    // before anything else hears of the link.
    session.addListener(_nodeAddress);
    // The parts of the home in this order, each the session's listener as
    // it is made: the fetches see the link first, the owner what Phones
    // says, and the leave of an old home last.
    mailbox = Mailbox(
      session: session,
      me: me,
      messenger: messenger,
      now: now,
      mono: this.mono,
      wakeIn: (after) => unawaited(notifier.wakeIn(after)),
      guestHere: () => links.guestHere,
      roundNow: () => links.search.roundNow(),
      lookAt: () => links.lookAt(),
    );
    owner = Owner(
      sodium: sodium,
      session: session,
      me: me,
      contacts: contacts,
      messenger: messenger,
      mailbox: mailbox,
    );
    oldHome = OldHome(
      sodium: sodium,
      session: session,
      me: me,
      messenger: messenger,
      now: now,
    );
    home = Home(
      session: session,
      me: me,
      contacts: contacts,
      messenger: messenger,
      mailbox: mailbox,
      owner: owner,
      oldHome: oldHome,
      guestHere: () => links.guestHere,
      connect: (n) => links.connect(n),
    );
    // What a fetch brings: the rounds of an old home are its leave's; of
    // the rest, the rules and Check now hear first, then the home, which
    // hands a command's answer to the owner.
    messenger
      ..summarised = (round, s) async {
        if (oldHome.answered(round, s) case final left?) return left;
        mailbox.answered(round, s);
        await home.answered(round, s);
      }
      ..itemCame = (round, place, fresh) {
        if (!oldHome.itemCame(round)) mailbox.itemCame(round, place, fresh);
      };
    notifier.onWake(mailbox.woken);
    // Made before the links, so that the node's reboot is waited for
    // before the search hears its link ended.
    updater.away = installs.rebooted;
    links = Links(
      session: session,
      me: me,
      installs: installs,
      now: now,
      mono: this.mono,
      updating: () => updater.underWay,
      sendFetch: mailbox.sendFetch,
      fetchDue: () => mailbox.fetchDue,
      bluetoothAllowed: bluetoothAllowed,
      requestBluetooth: requestBluetooth,
    );
    notifier.onSignal(links.signalled);
    // Between a guest's errands the node in use is the search's to say.
    links.addListener(mailbox.fetchWhenDue);
    alerts = Alerts(notifier, contacts);
    messenger.onScreen = alerts.showing;
    session.receiving.kept = (r) =>
        alerts.kept(r, session.receiving.partsOf(r)).catchError(_unnotified);
    // The link's notification says what each of them says of the link.
    for (final n in [session, me, installs, links]) {
      n.addListener(_link);
    }
  }

  static Future<AppModel> onPhone(Sodium s) async {
    return AppModel(
      sodium: s,
      me: Me(FileStore('me.json'), s, DateTime.now),
      session: Session(store: FileStore('bark.json'), now: DateTime.now)
        // debugPrint, unlike dart:developer's log, reaches the Android log
        // in release builds too, under the tag flutter.
        ..noted = (l) => debugPrint('bark ${logTime(l.at)} ${l.text}'),
      contacts: Contacts(FileStore('contacts.json')),
      now: DateTime.now,
      mono: bootClock(),
      notifier: await PhoneNotifier.start(),
      releases: Releases(
        FileStore('release.json'),
        now: DateTime.now,
        fetch: fetchLatest,
        app: appVersion,
      ),
      apks: ApkDir(),
    );
  }

  /// Keeps the node's address for the card, and the home's: none while
  /// the node's Status says it has none (spec "Phone link", The payload).
  void _nodeAddress() {
    if (!session.connected) {
      // The link ended: the card says when it was last up.
      if (me.linked) unawaited(me.unlinked());
      return;
    }
    if (session.status == null) return;
    final a = session.address;
    if (a == null) {
      if (!me.linked || me.nodeAddress != null) {
        unawaited(me.setNodeAddress(null));
      }
      return;
    }
    if (!me.linked || a.toString() != me.nodeAddress?.toString()) {
      unawaited(me.setNodeAddress(a));
    }
    // The home is the node, not the spot: a fixed, awake node's address is
    // its stored place, which moves only at boot or when it turns fixed,
    // and the card and texts to the old one would miss it. A carried
    // node's address is its live fix, which moves every second, and would
    // change the card as often; a sleepy node's is its anchor's, which
    // changes as it picks anchors. The changed card waits for the person to
    // send it.
    final s = session.status, n = session.node;
    if (s == null || s.carried || s.sleepy) return;
    final atHome = n != null && messenger.isHome(n.id);
    if (atHome && a.toString() != me.home.toString()) unawaited(me.setHome(a));
  }

  /// The check for a release, due a day after the last.
  Timer? _releaseCheck;

  void _checkWhenDue() {
    _releaseCheck?.cancel();
    final at = releases.dueAt;
    if (at == null) return;
    final wait = at.difference(now());
    _releaseCheck = Timer(wait.isNegative ? Duration.zero : wait, () async {
      await releases.check();
      _checkWhenDue();
    });
  }

  /// The firmware update of the connected node.
  late final Updater updater = Updater(
    session,
    () => links.mtu ?? defaultAttMtu,
    release: () => releases.latest,
  );

  /// Everything a screen redraws on.
  Listenable get changes => Listenable.merge([
    links,
    mailbox,
    home,
    owner,
    installs,
    session,
    contacts,
    me,
    updater,
    releases,
    appUpdate,
  ]);

  /// Loads what the app keeps. A part of the app that does not search
  /// for nodes starts with this alone.
  Future<void> load() async {
    await _load();
    _settle();
  }

  /// Loads, starts the search and learns whether Bluetooth is allowed:
  /// how the app starts on a phone.
  Future<void> start() async {
    await _load();
    links.startSearch();
    await links.checkBluetooth();
    _settle();
  }

  /// Whether the app knows what it is kept running for. Until it has
  /// loaded and checked Bluetooth it knows of nothing, and saying so
  /// would stop the service Android started it under, after the phone
  /// started or the app was killed: without the service the app does not
  /// run, and Android 12 and later refuse to start it again from the
  /// background.
  bool _settled = false;

  void _settle() {
    _settled = true;
    _link();
  }

  Future<void> _load() async {
    // The identity first: the others tell their listeners as they load,
    // and those read it.
    await me.load();
    await Future.wait([session.load(), contacts.load(), releases.load()]);
    for (final s in [
      me.store,
      session.file.store,
      contacts.store,
      releases.store,
    ]) {
      if (s.fault != null) session.note(s.fault!);
    }
    _checkWhenDue();
    mailbox.started();
  }

  /// Keeps the app running while a node is connected by Bluetooth, so
  /// that it reads the inbox with the screen off, and while it searches
  /// for the paired node, so that the texts waiting go out as soon as it
  /// is in reach.
  ///
  /// The app also starts with the phone and looks for its paired nodes,
  /// unless none is still this phone's or the person stopped looking: a
  /// phone that held a link when it was switched off takes it up again
  /// without anyone opening the app.
  void _link() {
    if (!_settled) return;
    unawaited(alerts.hold(held).catchError(_unnotified));
    final w = links.watched;
    final watching = w == null ? null : '${w.name} ${w.device} ${me.key}';
    if (watching != _watching) {
      _watching = watching;
      unawaited(notifier.watch(watched).catchError(_unnotified));
    }
    final p = links.firstPaired;
    final boot = p == null || session.file.stopped
        ? null
        : _looking(shownName(p), bluetooth: true);
    unawaited(alerts.atBoot(boot).catchError(_unnotified));
  }

  /// What the phone has its Bluetooth chip watch for: the public node the
  /// search keeps as the guest's, and the bit of the person's recipient
  /// tag there (spec "Phone link", Public nodes, The guests' bits).
  Watched? get watched {
    final w = links.watched;
    final id = w == null ? null : nodeIdOf(w.name);
    if (w == null || id == null) return null;
    return (
      device: w.device,
      uuid: Uuids.publicNode,
      bit: guestBit(recipientTag(sodium, me.identity, id)),
    );
  }

  /// The node, device and identity of the watch last asked of the phone.
  String? _watching;

  /// What the link's notification says: the node connected, or the
  /// search, only once Bluetooth is allowed, so that an app not yet given
  /// it shows nothing. Between rounds, while Bluetooth is off and while
  /// connecting it stays: Android 12 and later refuse to start the service
  /// again from the background.
  Held? get held {
    final on = nodeLine;
    if (on != null) {
      return (
        title: on,
        body: session.connected ? tr.notifyTextsArrive : tr.notifyChecks,
      );
    }
    if (!links.searchOn || !links.bluetoothAllowed) return null;
    return _looking(sought, bluetooth: links.bluetoothOn);
  }

  static Held _looking(String node, {required bool bluetooth}) => (
    title: searchLine(node, bluetooth: bluetooth),
    body: bluetooth ? tr.notifyOutInReach : tr.notifyOutBluetooth,
  );

  /// The line while the phone is on no node and looks for `node`, by
  /// Bluetooth or not.
  static String searchLine(String node, {required bool bluetooth}) =>
      bluetooth ? tr.statusLooking(node) : tr.statusBluetoothOff(node);

  /// The line while the phone is on no node and does not look: the person
  /// stopped the search, or it waits for Bluetooth to be allowed.
  static String get notLookingLine => tr.statusNotLooking;

  /// The node the search looks for, as a person reads it: the first of
  /// the paired nodes ([firstPaired]), else a public node.
  String get sought {
    final f = links.searchFor;
    return f == null ? tr.statusPublicNode : shownName(f);
  }

  void _unnotified(Object e) => session.note('Notifying failed: $e');

  /// Sets the person's name, which their card carries and the node they
  /// are paired with lists for its other phones.
  Future<void> setName(String n) async {
    await me.setName(n);
    await session.nameChanged();
  }

  /// The card changed and has not gone to the contacts. Without contacts
  /// there is no one to send it to.
  bool get cardUnsent => me.cardUnsent && contacts.list.isNotEmpty;

  /// Why the card changed, for the line that offers to send it.
  String get cardChange =>
      me.home == null ? tr.commonCardNoHome : tr.commonCardNewHome;

  /// Asks, once, to notify; `why` shows the person why first and says
  /// whether to go on.
  Future<void> askToNotify(Future<bool> Function() why) async {
    if (me.askedToNotify) return;
    await me.setAskedToNotify();
    if (await notifier.allowed()) return;
    if (await why()) await notifier.ask();
  }

  /// The steps to a first text, each done or not, for the first screen's
  /// card until all are done: a name for the card, a node, by the search
  /// or paired, and a contact.
  ({bool name, bool node, bool contact}) get gettingStarted => (
    name: me.name.isNotEmpty,
    node:
        session.connected ||
        session.file.nodes.paired.isNotEmpty ||
        me.nodeAddress != null,
    contact: contacts.list.isNotEmpty,
  );

  /// Which node the phone is on, as the first screen, Settings and the
  /// link's notification say it; null while it is on none. A public node
  /// is on between errands too. Why it is on that node is the help's to
  /// say, not the line's.
  String? get nodeLine {
    final n = session.connected ? session.node : null;
    final g = n != null && session.guest ? nodeName(n.id) : links.guestNode;
    final h = links.homeName;
    // The home is a sentence of its own after the line.
    final home = h == null ? '' : '. ${tr.statusHomeAt(shownName(h))}';
    final i = installs.note;
    // One whole message for each state of the node's install.
    String line(
      String node,
      String Function(String) plain,
      String Function(String, int) installing,
      String Function(String, int) updated,
    ) => switch (i) {
      null => plain(node),
      (now: InstallNow.installing, :final version) => installing(node, version),
      (now: InstallNow.updated, :final version) => updated(node, version),
    };
    if (g != null && links.tappedGuest) {
      final l = line(
        shownName(g),
        tr.statusGuestFor30s,
        tr.statusGuestFor30sInstalling,
        tr.statusGuestFor30sUpdated,
      );
      return '$l$home';
    }
    if (g != null && (n == null || session.guest)) {
      final l = line(
        shownName(g),
        tr.statusGuest,
        tr.statusGuestInstalling,
        tr.statusGuestUpdated,
      );
      return '$l$home';
    }
    if (n == null) return null;
    if (mailbox.atHome) {
      return line(
        nodeLabel(n.id),
        tr.statusAtHome,
        tr.statusAtHomeInstalling,
        tr.statusAtHomeUpdated,
      );
    }
    final l = line(
      nodeLabel(n.id),
      tr.statusPaired,
      tr.statusPairedInstalling,
      tr.statusPairedUpdated,
    );
    return '$l$home';
  }

  void dispose() {
    _releaseCheck?.cancel();
    session.removeListener(_nodeAddress);
    for (final n in [session, me, installs, links]) {
      n.removeListener(_link);
    }
    links.removeListener(mailbox.fetchWhenDue);
    links.dispose();
    home.dispose();
    oldHome.dispose();
    owner.dispose();
    mailbox.dispose();
    installs.dispose();
    updater.dispose();
    releases.dispose();
    appUpdate.dispose();
    session.dispose();
    contacts.dispose();
    me.dispose();
  }
}
