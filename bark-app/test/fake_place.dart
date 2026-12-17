// The phone's position for the tests: a fixed one, or none, counting the
// times it was asked.

import 'package:bark_app/link.dart';
import 'package:bark_app/phone_place.dart';

class FakePlace implements PhonePlace {
  /// Where the phone is; null for no permission.
  Position? at;
  FakePlace(this.at);

  int asked = 0;

  /// Whether the person allowed it before.
  bool before = false;

  @override
  Future<bool> allowed() async => before;

  @override
  Future<Position> here() async {
    asked++;
    final g = gate;
    if (g != null) await g;
    return at ??
        (throw forever
            ? NoPlace((w) => w.placeDeniedForever, settings: true)
            : NoPlace((w) => w.placeDenied));
  }

  /// The answer waits for it, when set.
  Future<void>? gate;

  /// A refusal only the phone's settings can lift.
  bool forever = false;

  int settingsOpened = 0;

  @override
  Future<bool> openSettings() async {
    settingsOpened++;
    return true;
  }
}

/// A phone whose position is never asked for in the test.
class NoPhonePlace implements PhonePlace {
  const NoPhonePlace();
  @override
  Future<bool> allowed() async => false;
  @override
  Future<Position> here() => throw StateError('the position was asked for');
  @override
  Future<bool> openSettings() => throw StateError('settings opened');
}
