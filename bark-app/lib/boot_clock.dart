// The clock the fetch rules count their waits on: time since the phone
// booted, sleep included, which a wall clock set back or on does not
// move. A Dart Stopwatch reads CLOCK_MONOTONIC, which stops while the
// phone sleeps, so ten minutes in a pocket could read as seconds.

import 'dart:ffi';
import 'dart:io';

import 'package:clock/clock.dart';
import 'package:ffi/ffi.dart';

/// `struct timespec`: two C `long`s on Android and Linux, 64-bit on
/// arm64-v8a and x86_64, 32-bit on armeabi-v7a, which Bionic's 32-bit
/// `time_t` matches; [Long] takes the ABI's width.
final class _Timespec extends Struct {
  @Long()
  external int sec;
  @Long()
  external int nsec;
}

typedef _GetTimeC = Int Function(Int clock, Pointer<_Timespec> ts);
typedef _GetTime = int Function(int clock, Pointer<_Timespec> ts);

/// CLOCK_BOOTTIME's ID in Linux's `time.h`.
const _clockBoottime = 7;

/// Time since boot, sleep included: CLOCK_BOOTTIME through libc on
/// Android and Linux. Elsewhere, as on a desktop the tests do not use,
/// or if libc lacks the call, a Stopwatch, which stops while the machine
/// sleeps.
Duration Function() bootClock() {
  if (Platform.isAndroid || Platform.isLinux) {
    try {
      final get = DynamicLibrary.process().lookupFunction<_GetTimeC, _GetTime>(
        'clock_gettime',
      );
      final ts = calloc<_Timespec>();
      if (get(_clockBoottime, ts) == 0) {
        // Kept for the app's life, as the clock is.
        return () {
          get(_clockBoottime, ts);
          return Duration(
            microseconds: ts.ref.sec * 1000000 + ts.ref.nsec ~/ 1000,
          );
        };
      }
      calloc.free(ts);
    } on ArgumentError {
      // No such symbol: the fallback below.
    }
  }
  final w = clock.stopwatch()..start();
  return () => w.elapsed;
}
