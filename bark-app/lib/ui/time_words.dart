// Time on the screen: a second's tick for what moves with the clock,
// and times, ages and waits in words.

import 'dart:async';

import 'package:flutter/material.dart';

import '../l10n.dart';
import '../link.dart';

/// The second's tick of what a screen shows that moves with the clock
/// alone, such as "sending again in 0:42" or "20 min ago". It runs only
/// while a [Ticking] is shown and the app is in front, so it wakes nothing
/// else: what changes the model's state at a set time has its own timer.
class Seconds extends ChangeNotifier {
  Seconds._();
  static final Seconds instance = Seconds._();

  Timer? _timer;
  bool _front = true;

  /// The app's window is in front; set by the app as that changes.
  set front(bool f) {
    _front = f;
    _run();
  }

  @override
  void addListener(VoidCallback listener) {
    super.addListener(listener);
    _run();
  }

  @override
  void removeListener(VoidCallback listener) {
    super.removeListener(listener);
    _run();
  }

  void _run() {
    if (hasListeners && _front) {
      _timer ??= Timer.periodic(
        const Duration(seconds: 1),
        (_) => notifyListeners(),
      );
    } else {
      _timer?.cancel();
      _timer = null;
    }
  }
}

/// Builds `builder` again every second ([Seconds]) while `when` holds as
/// it is built, else once.
class Ticking extends StatelessWidget {
  final bool when;
  final WidgetBuilder builder;
  const Ticking(this.builder, {this.when = true, super.key});

  @override
  Widget build(BuildContext context) => when
      ? ListenableBuilder(
          listenable: Seconds.instance,
          builder: (c, _) => builder(c),
        )
      : builder(context);
}

String clock(int s) => '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}';

/// Hours and minutes, or the date too when not today.
String when(DateTime t) {
  final l = t.toLocal();
  final n = DateTime.now();
  String two(int v) => v.toString().padLeft(2, '0');
  final hm = '${two(l.hour)}:${two(l.minute)}';
  if (l.year == n.year && l.month == n.month && l.day == n.day) return hm;
  return '${l.year}-${two(l.month)}-${two(l.day)} $hm';
}

/// How long ago, in a few words.
String ago(Duration d) {
  if (d.inMinutes < 1) return tr.timeJustNow;
  if (d.inHours < 1) return tr.timeMinutesAgo(d.inMinutes);
  if (d.inDays < 2) return tr.timeHoursAgo(d.inHours);
  return tr.timeDaysAgo(d.inDays);
}

/// A GPS reading, as `reading` says it, and how long ago it was by its age
/// code `age`; a reading this minute stands alone (spec "Neighbour
/// status").
String gpsReading(String reading, int age) => switch (gpsAgeMinutes(age)) {
  null => tr.noReading,
  0 => reading,
  final m => tr.factGpsAgo(reading, ago(Duration(minutes: m))),
};

/// The day a record's person was last seen, as a node counts it
/// ([dayOf]), in words against `now`: "today", "yesterday", "N days ago",
/// or "never" when the node had no time at any of its links.
String lastSeen(int day, DateTime now) {
  final d = dayOf(day);
  if (d == null) return tr.timeNever;
  final t = now.toUtc();
  final ago = DateTime.utc(t.year, t.month, t.day).difference(d).inDays;
  return switch (ago) {
    <= 0 => tr.timeToday,
    1 => tr.timeYesterday,
    _ => tr.timeDaysAgo(ago),
  };
}
