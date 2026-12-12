// What the session's parts share of the link to the node, which the
// session (`session.dart`) holds: the link, what the node said of itself,
// and the session's log, notice and listeners.

import 'l10n.dart';
import 'link.dart';
import 'node_link.dart';

abstract interface class OnLink {
  /// The link while connected.
  NodeLink? get link;

  /// The node's Node as last read; a part that reads it again sets it.
  abstract NodeInfo? node;

  /// The node's Status as last read or notified; a part that learns a
  /// field of it apart from the rest sets it ([statusRead] for the whole).
  abstract Status? status;

  /// The link is a guest's, on a public node that is not the person's.
  bool get guest;

  DateTime Function() get now;

  /// Adds a line to the log.
  void note(String s);

  /// Tells the person `words` in the language spoken, and logs them in
  /// English.
  void tellIn(String Function(AppLocalizations) words);

  /// Tells the session's listeners of a change.
  void changed();

  /// Takes a Status a part read as one the node notified, which the other
  /// parts act on.
  void statusRead(Status s);
}

extension Owned on OnLink {
  /// The link, if the paired phone's.
  NodeLink owned(String what) {
    final l = link;
    if (l == null || node == null) {
      throw NotOwned((w) => w.notConnected);
    }
    if (guest) throw NotOwned((w) => w.sessionPairedOnly(what));
    return l;
  }
}

/// Why the node was not asked for something only its paired phone may
/// ask: said to the person as it is, after what failed.
class NotOwned extends StateError implements Spoken {
  final String Function(AppLocalizations) _why;
  NotOwned(String Function(AppLocalizations) why)
    : _why = why,
      super(why(english));

  @override
  String words(AppLocalizations w) => _why(w);
  @override
  String toString() => message;
}
