// The phone's clock for the fetch rules' waits, read for real on Linux,
// where the tests run: it never goes back, and moves with a real wait.

import 'dart:io';

import 'package:bark_app/boot_clock.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('time since boot never goes back and moves with a real wait', () {
    final c = bootClock();
    var last = c();
    // Since boot: more than the stopwatch fallback would read.
    expect(last, greaterThan(const Duration(seconds: 1)));
    for (var i = 0; i < 1000; i++) {
      final t = c();
      expect(t, greaterThanOrEqualTo(last));
      last = t;
    }
    final before = c();
    sleep(const Duration(milliseconds: 20));
    expect(
      c() - before,
      greaterThanOrEqualTo(const Duration(milliseconds: 20)),
    );
  }, skip: !Platform.isLinux);
}
