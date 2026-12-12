// The session's parts against the little they share of the link
// (`on_link.dart`), with no session around them: what only a paired
// phone may ask is refused otherwise, and a part that reads Status for
// one field changes that field alone.

import 'package:bark_app/l10n.dart';
import 'package:bark_app/link.dart';
import 'package:bark_app/looking_around.dart';
import 'package:bark_app/node_link.dart';
import 'package:bark_app/on_link.dart';
import 'package:flutter_test/flutter_test.dart';

/// A link whose Status reads as `read`; nothing else is asked of it.
class StatusLink implements NodeLink {
  final Status read;
  StatusLink(this.read);

  @override
  Future<Status> readStatus() async => read;

  @override
  dynamic noSuchMethod(Invocation i) => super.noSuchMethod(i);
}

class Linked implements OnLink {
  @override
  NodeLink? link;
  @override
  NodeInfo? node;
  @override
  Status? status;
  @override
  bool guest = false;
  @override
  DateTime Function() now = () => DateTime.utc(2026, 12, 12);

  final notes = <String>[];
  var changes = 0;
  final statuses = <Status>[];

  @override
  void note(String s) => notes.add(s);
  @override
  void tellIn(String Function(AppLocalizations) words) =>
      notes.add(words(english));
  @override
  void changed() => changes++;
  @override
  void statusRead(Status s) => statuses.add(s);
}

void main() {
  final id = [0xfa, 0x4e, 0, 0, 0, 1];

  test('what only a paired phone may ask is refused with no link, and on '
      'a guest\'s', () {
    final on = Linked();
    expect(
      () => on.owned('Public'),
      throwsA(
        isA<NotOwned>().having(
          (e) => e.words(english),
          'words',
          english.notConnected,
        ),
      ),
    );
    on
      ..link = StatusLink(const Status())
      ..node = NodeInfo(id, 1)
      ..guest = true;
    expect(
      () => on.owned('Public'),
      throwsA(
        isA<NotOwned>().having(
          (e) => e.words(english),
          'words',
          english.sessionPairedOnly('Public'),
        ),
      ),
    );
    on.guest = false;
    expect(on.owned('Public'), same(on.link));
  });

  test('a GPS reading changes Status\'s GPS fields alone, and is not taken '
      'as a status the node gave', () async {
    final on = Linked()
      ..link = StatusLink(
        const Status(ready: true, inbox: 3, gpsCn0: 31, gpsAge: 2),
      )
      ..node = NodeInfo(id, 1)
      ..status = const Status(relays: 2, phones: 5);
    await LookingAround(on).readGps();
    final s = on.status!;
    expect((s.gpsCn0, s.gpsAge), (31, 2));
    expect((s.ready, s.inbox, s.relays, s.phones), (false, 0, 2, 5));
    expect(on.statuses, isEmpty);
    expect(on.changes, 1);
  });
}
