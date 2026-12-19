// Notifying on Android. With the screen off the link to the node runs in
// this Dart session, as in the foreground: the app's own foreground
// service (LinkService.kt) keeps the process running under its
// notification, and the engine outlives the window (Engine.kt), so
// closing the app's window leaves the session running too. A service that
// read the inbox itself would be a second implementation of the link.

import 'dart:async';

import 'package:file_selector/file_selector.dart' as file_selector;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';

import 'alerts.dart';
import 'l10n.dart';

class PhoneNotifier implements Notifier {
  final _plugin = AndroidFlutterLocalNotificationsPlugin();

  // Single-subscription, so that a tap that launched the app waits for the
  // screens to listen.
  final _taps = StreamController<String>();

  /// The battery exemption, which no plugin used here offers
  /// (MainActivity.kt).
  static const _power = MethodChannel('org.bark.bark_app/power');

  /// Android's installer, for a newer app (MainActivity.kt).
  static const _installer = MethodChannel('org.bark.bark_app/installer');

  /// The share sheet, which no plugin used here offers (MainActivity.kt).
  static const _share = MethodChannel('org.bark.bark_app/share');

  /// The phone's Bluetooth settings (MainActivity.kt).
  static const _bluetooth = MethodChannel('org.bark.bark_app/bluetooth');

  /// A page in the phone's browser (MainActivity.kt).
  static const _web = MethodChannel('org.bark.bark_app/web');

  /// Android's dialog to save a file, which the file picker used here
  /// does not offer there (MainActivity.kt).
  static const _files = MethodChannel('org.bark.bark_app/files');

  /// The link's foreground service and its notification (LinkService.kt).
  static const _link = MethodChannel('org.bark.bark_app/link');

  /// The texts' notification ID; the link's, 1, is LinkService.kt's. Each
  /// contact's texts are told apart by a tag, their identity.
  static const _textsId = 2;

  static const _icon = 'ic_notification';

  /// A window of the app was closed: the next one may have been opened by a
  /// tap on a notification, which Android tells only as how it was opened.
  bool _newWindow = false;

  PhoneNotifier._();

  static Future<PhoneNotifier> start() async {
    final n = PhoneNotifier._();
    await n._plugin.initialize(
      settings: const AndroidInitializationSettings(_icon),
      onDidReceiveNotificationResponse: (r) => n._tap(r.payload),
    );
    AppLifecycleListener(
      onDetach: () => n._newWindow = true,
      onResume: () {
        if (!n._newWindow) return;
        n._newWindow = false;
        n._launched();
      },
    );
    // Started with the phone, or with a window not yet in front, the app
    // reads how the window was opened once it is.
    if (WidgetsBinding.instance.lifecycleState == AppLifecycleState.resumed) {
      await n._launched();
    } else {
      n._newWindow = true;
    }
    return n;
  }

  Future<void> _launched() async {
    final d = await _plugin.getNotificationAppLaunchDetails();
    if (d != null && d.didNotificationLaunchApp) {
      _tap(d.notificationResponse?.payload);
    }
  }

  void _tap(String? key) {
    // The link's notification carries no contact; it only opens the app.
    if (key != null && key.isNotEmpty) _taps.add(key);
  }

  @override
  Stream<String> get tapped => _taps.stream;

  @override
  Future<bool> allowed() async =>
      await _plugin.areNotificationsEnabled() ?? false;

  @override
  Future<bool> ask() async =>
      await _plugin.requestNotificationsPermission() ?? false;

  @override
  Future<void> hold(Held held) => _link.invokeMethod<void>('hold', _args(held));

  @override
  Future<void> letGo() => _link.invokeMethod<void>('letGo');

  @override
  Future<void> wakeIn(Duration? after) =>
      _link.invokeMethod<void>('wakeIn', after?.inMilliseconds);

  /// The alarm's receiver (WakeReceiver.kt) calls `wake`, and the watch's
  /// (SignalReceiver.kt) `signal` with the device, each holding the phone
  /// awake until the answer.
  @override
  void onWake(Future<void> Function() woken) {
    _woken = woken;
    _answer();
  }

  @override
  void onSignal(Future<void> Function(String device) signalled) {
    _signalled = signalled;
    _answer();
  }

  Future<void> Function()? _woken;
  Future<void> Function(String device)? _signalled;

  void _answer() => _link.setMethodCallHandler((call) async {
    switch (call.method) {
      case 'wake':
        await _woken?.call();
      case 'signal':
        await _signalled?.call(call.arguments as String);
    }
  });

  @override
  Future<void> watch(Watched? w) => _link.invokeMethod<void>(
    'watch',
    w == null ? null : {'device': w.device, 'uuid': w.uuid, 'bit': w.bit},
  );

  @override
  Future<void> atBoot(Held? held) =>
      _link.invokeMethod<void>('atBoot', held == null ? null : _args(held));

  // The channel's words go with the notification's, as Android shows
  // them in its settings and the service makes the channel at boot too.
  static Map<String, String> _args(Held h) => {
    'title': h.title,
    'body': h.body,
    'channel': tr.notifyLinkChannel,
    'channelAbout': tr.notifyLinkChannelAbout,
  };

  @override
  Future<void> texts(
    String key,
    String name,
    List<Unread> texts, {
    bool quiet = false,
  }) {
    final last = texts.last;
    return _plugin.show(
      id: _textsId,
      title: name,
      body: last.text,
      payload: key,
      notificationDetails: AndroidNotificationDetails(
        'texts',
        tr.notifyChannel,
        channelDescription: tr.notifyChannelAbout,
        importance: Importance.high,
        priority: Priority.high,
        category: AndroidNotificationCategory.message,
        icon: _icon,
        tag: key,
        number: texts.length,
        when: last.at.millisecondsSinceEpoch,
        onlyAlertOnce: quiet,
        styleInformation: MessagingStyleInformation(
          Person(name: tr.you),
          messages: [
            for (final t in texts)
              Message(t.text, t.at, Person(name: name, key: key)),
          ],
        ),
      ),
    );
  }

  @override
  Future<void> clear(String key) => _plugin.cancel(id: _textsId, tag: key);

  @override
  Future<bool> showing(String key) async {
    try {
      final shown = await _plugin.getActiveNotifications();
      return shown.any((n) => n.id == _textsId && n.tag == key);
    } catch (_) {
      return true;
    }
  }

  @override
  Future<bool?> batteryExempt() => _power.invokeMethod<bool>('exempt');

  @override
  Future<void> askBatteryExempt() => _power.invokeMethod<void>('askExempt');

  @override
  Future<void> installApk(String path) =>
      _installer.invokeMethod<void>('install', path);

  @override
  Future<void> openBluetoothSettings() =>
      _bluetooth.invokeMethod<void>('settings');

  @override
  Future<void> openPage(String url) => _web.invokeMethod<void>('open', url);

  @override
  Future<void> share(String text, Uint8List png) =>
      _share.invokeMethod<void>('share', {'text': text, 'png': png});

  @override
  Future<bool> saveFile(String name, Uint8List bytes) async =>
      await _files.invokeMethod<bool>('save', {'name': name, 'bytes': bytes}) ??
      false;

  @override
  Future<Uint8List?> openFile() async =>
      (await file_selector.openFile())?.readAsBytes();
}
