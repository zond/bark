// Where the phone is, from Android's location service: to give a node its
// place, which the node then holds and sends as any place set by hand, or
// to draw the phone and the node carried with it on the map, where it is
// not kept. The permission is asked for only when the person asks.

import 'package:geolocator_platform_interface/geolocator_platform_interface.dart'
    show GeolocatorPlatform, LocationPermission, LocationSettings;

import 'l10n.dart';
import 'link.dart';

/// The longest wait for the phone's position: the limit the node gives
/// its own receiver's search for a fix (spec "Beats"), enough for a
/// satellite receiver's start without help.
const placeWait = Duration(seconds: 60);

/// No position: why, in a few words, which a screen says; `settings`
/// when only the phone's settings can allow it.
class NoPlace implements Exception, Spoken {
  final String Function(AppLocalizations) _why;
  final bool settings;
  const NoPlace(this._why, {this.settings = false});
  @override
  String words(AppLocalizations w) => _why(w);
  @override
  String toString() => words(english);
}

abstract class PhonePlace {
  /// The phone's position now, after asking for the location permission
  /// if it is not granted; throws [NoPlace] without one within
  /// [placeWait].
  Future<Position> here();

  /// Whether the person has allowed it, so that [here] asks them nothing.
  Future<bool> allowed();

  /// Opens the app's page in the phone's settings, where the location
  /// can be allowed; whether it opened.
  Future<bool> openSettings();
}

/// The geolocator plugin's, which the app has for the node's place
/// already: the foreground location Android grants while the app is in
/// use.
class AndroidPlace implements PhonePlace {
  /// Where the plugin's reason for a failure goes, for whoever reads the
  /// log; the person sees the app's own words.
  final void Function(String) noted;
  const AndroidPlace({required this.noted});

  @override
  Future<Position> here() async {
    final g = GeolocatorPlatform.instance;
    try {
      var p = await g.checkPermission();
      if (p == LocationPermission.denied) p = await g.requestPermission();
      if (p == LocationPermission.deniedForever) {
        throw NoPlace((w) => w.placeDeniedForever, settings: true);
      }
      if (p == LocationPermission.denied) {
        throw NoPlace((w) => w.placeDenied);
      }
      final here = await g.getCurrentPosition(
        locationSettings: const LocationSettings(timeLimit: placeWait),
      );
      return Position.fromDegrees(here.latitude, here.longitude);
    } on NoPlace {
      rethrow;
    } catch (e) {
      noted('Phone location: $e');
      throw NoPlace((w) => w.placeNone);
    }
  }

  @override
  Future<bool> allowed() async =>
      switch (await GeolocatorPlatform.instance.checkPermission()) {
        LocationPermission.whileInUse || LocationPermission.always => true,
        _ => false,
      };

  @override
  Future<bool> openSettings() => GeolocatorPlatform.instance.openAppSettings();
}
