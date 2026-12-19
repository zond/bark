// The phone link's values (spec "Phone link"), in the encodings the
// node's `bark-link` crate uses, and the radio's encodings of positions,
// node IDs and message IDs (spec "Packet formats"). Every integer is
// big-endian.

import 'dart:convert';
import 'dart:typed_data';

import 'l10n.dart';

/// The link version this app speaks.
const int linkVersion = 5;

/// The oldest node link version this app still serves (spec "Phone link",
/// Versions): its own, as no node of another is kept (roadmap D188).
const int oldestNode = linkVersion;

/// Whether this app and the node `n` serve each other: each side's version
/// at least the other's oldest (spec "Phone link", Versions).
bool servesEachOther(NodeInfo n) =>
    linkVersion >= n.oldest && n.version >= oldestNode;

/// What the person reads of a node that, by [servesEachOther], this app
/// and it do not serve: the node, as the phone may be on another by then,
/// and the side to update; in `words`, by default the language spoken.
String notServedLine(NodeInfo n, [AppLocalizations? words]) {
  final w = words ?? tr;
  final node = nodeLabel(n.id);
  return n.version < oldestNode
      ? w.linkNeedsFirmware(node)
      : w.linkNeedsApp(node);
}

/// The ATT MTU the node offers and the app asks for (spec "The service").
const int attMtu = 247;

/// The ATT MTU every connection starts with (Bluetooth Core
/// Specification 5.0, Vol 3 Part F §3.2.8).
const int defaultAttMtu = 23;

/// The longest payload a DATA frame holds (spec "Packet formats").
const int maxPayload = 224;

/// One random UUID, its second 16 bits counting the service and its
/// characteristics in the order of the spec's table, `000f` unused.
class Uuids {
  static const service = '28bc0001-a1b8-4893-9537-2ee3559d7644';
  static const node = '28bc0002-a1b8-4893-9537-2ee3559d7644';
  static const status = '28bc0003-a1b8-4893-9537-2ee3559d7644';
  static const send = '28bc0004-a1b8-4893-9537-2ee3559d7644';
  static const inbox = '28bc0005-a1b8-4893-9537-2ee3559d7644';
  static const givenBack = '28bc0006-a1b8-4893-9537-2ee3559d7644';
  static const mapPoint = '28bc0007-a1b8-4893-9537-2ee3559d7644';
  static const clock = '28bc0008-a1b8-4893-9537-2ee3559d7644';

  /// The mailbox's (spec "Mailbox").
  static const home = '28bc0009-a1b8-4893-9537-2ee3559d7644';
  static const neighbours = '28bc000a-a1b8-4893-9537-2ee3559d7644';
  static const update = '28bc000b-a1b8-4893-9537-2ee3559d7644';
  static const image = '28bc000c-a1b8-4893-9537-2ee3559d7644';
  static const recipient = '28bc000d-a1b8-4893-9537-2ee3559d7644';
  static const public = '28bc000e-a1b8-4893-9537-2ee3559d7644';

  /// The paired phone's alone.
  static const ask = '28bc0010-a1b8-4893-9537-2ee3559d7644';
  static const phones = '28bc0011-a1b8-4893-9537-2ee3559d7644';

  /// Any phone's, as Given back.
  static const notices = '28bc0012-a1b8-4893-9537-2ee3559d7644';

  /// What a public node advertises in place of [service], which no
  /// attribute has (spec "Phone link", Public).
  static const publicNode = '28bc1001-a1b8-4893-9537-2ee3559d7644';
}

/// ATT error codes the node answers a write with; the standard ones are
/// Bluetooth Core Specification 5.0, Vol 3 Part F §3.4.1.1.
class AttError {
  /// A characteristic that needs the bond, on a link without it.
  static const insufficientAuthentication = 0x05;

  /// A characteristic that needs encryption, on a link without it.
  static const insufficientEncryption = 0x0F;
  static const invalidLength = 0x0D;

  /// A write the node did not take in time, whatever the write: no state
  /// of the node, and the app may write it again (spec "Phone link", The
  /// service).
  static const unlikelyError = 0x0E;
  static const valueNotAllowed = 0x13;

  /// The node takes no message now, and the app waits for ready; to the
  /// empty Ask, it begins no burst now for a reason other than airtime;
  /// to a home set, it has no mailbox this boot.
  static const notReady = 0x80;

  /// The node refused an update's begin, commit or reboot; Update says
  /// why.
  static const refused = 0x81;

  /// The app and the node do not serve each other: one side's version is
  /// below the other's oldest (spec "Phone link", Versions).
  static const incompatible = 0x82;

  /// No airtime for it now: the node's bucket cannot pay for what the
  /// write asks, the empty Ask's burst (spec "Phone link", Ask).
  static const noAirtime = 0x83;
}

/// A value too short, or of a length it never has; `what` names the
/// value as the spec does, for the log alone: the person can do nothing
/// with it.
class Malformed implements Exception, Spoken {
  final String what;
  const Malformed(this.what);
  @override
  String words(AppLocalizations w) => w.linkMalformed;
  @override
  String toString() => 'malformed $what';
}

/// Why a firmware file is not one the app sends.
enum BadImage { tooShort, notOne, format, length, hash }

/// A file that is not a firmware image the app sends, which the person
/// reads as the reason there is none. Its English, the log's, names the
/// fault as [Malformed] does.
class MalformedImage extends Malformed {
  final BadImage why;
  const MalformedImage(this.why) : super('image');
  @override
  String words(AppLocalizations w) => switch (why) {
    BadImage.tooShort => w.linkImageTooShort,
    BadImage.notOne => w.linkImageNotOne,
    BadImage.format => w.linkImageFormat,
    BadImage.length => w.linkImageLength,
    BadImage.hash => w.linkImageHash,
  };
}

String hex(List<int> bytes) =>
    bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();

/// Hex digits to bytes, ignoring spaces, colons and dashes a person may
/// paste with them; null if anything else is in it.
Uint8List? parseHex(String s) {
  final digits = s.replaceAll(RegExp(r'[\s:\-]'), '');
  if (digits.length.isOdd || !RegExp(r'^[0-9a-fA-F]*$').hasMatch(digits)) {
    return null;
  }
  return Uint8List.fromList([
    for (var i = 0; i < digits.length; i += 2)
      int.parse(digits.substring(i, i + 2), radix: 16),
  ]);
}

const int _latBits = 25;
const int _lonBits = 26;

/// A WGS-84 position in counts of 180° / 2²⁵, as on the radio
/// (spec "Positions on the wire").
class Position {
  static const wireLen = 7;
  static const double unitDeg = 180.0 / (1 << 25);

  final int lat;
  final int lon;
  const Position(this.lat, this.lon);

  /// Rounded to the nearest count, half away from zero, and clamped, as
  /// the node does.
  factory Position.fromDegrees(double latDeg, double lonDeg) {
    int round(double x) => x >= 0 ? (x + 0.5).toInt() : (x - 0.5).toInt();
    final latMax = (1 << (_latBits - 1)) - 1;
    final lonMax = (1 << (_lonBits - 1)) - 1;
    return Position(
      round(latDeg / unitDeg).clamp(-latMax - 1, latMax),
      round(lonDeg / unitDeg).clamp(-lonMax - 1, lonMax),
    );
  }

  double get latDeg => lat * unitDeg;
  double get lonDeg => lon * unitDeg;

  /// 56 bits: latitude in the top 25, longitude in the next 26, five
  /// spare bits zero.
  Uint8List encode() {
    final la = lat & ((1 << _latBits) - 1);
    final lo = lon & ((1 << _lonBits) - 1);
    final v = (la << (_lonBits + 5)) | (lo << 5);
    return Uint8List.fromList([
      for (var i = wireLen - 1; i >= 0; i--) (v >> (8 * i)) & 0xff,
    ]);
  }

  static Position decode(List<int> b) {
    var v = 0;
    for (var i = 0; i < wireLen; i++) {
      v = (v << 8) | b[i];
    }
    int signed(int x, int bits) =>
        x & (1 << (bits - 1)) != 0 ? x - (1 << bits) : x;
    return Position(
      signed((v >> (_lonBits + 5)) & ((1 << _latBits) - 1), _latBits),
      signed((v >> 5) & ((1 << _lonBits) - 1), _lonBits),
    );
  }

  @override
  bool operator ==(Object other) =>
      other is Position && other.lat == lat && other.lon == lon;
  @override
  int get hashCode => Object.hash(lat, lon);
  @override
  String toString() =>
      '${latDeg.toStringAsFixed(6)}, ${lonDeg.toStringAsFixed(6)}';
}

/// Bytes in a node ID (spec "Node identity").
const int nodeIdLen = 6;

/// A destination address: a position and a node ID, 13 bytes, which a
/// person gives others as 26 hex digits (spec "Addresses").
class Address {
  static const len = Position.wireLen + nodeIdLen;
  final Position pos;
  final Uint8List id;
  Address(this.pos, List<int> id) : id = Uint8List.fromList(id) {
    if (id.length != nodeIdLen) throw const Malformed('node ID');
  }

  Uint8List encode() => Uint8List.fromList([...pos.encode(), ...id]);

  static Address? parse(String s) {
    final b = parseHex(s);
    if (b == null || b.length != len) return null;
    return Address(Position.decode(b), b.sublist(Position.wireLen));
  }

  @override
  String toString() => hex(encode());
}

/// The 32-bit FNV-1a of `dst_pos || dst_id || payload`, by which every
/// node names a message (spec "Packet formats").
int msgId(Address dst, List<int> payload) {
  var h = 0x811c9dc5;
  for (final b in [...dst.encode(), ...payload]) {
    h = ((h ^ b) * 0x01000193) & 0xffffffff;
  }
  return h;
}

String msgIdHex(int id) => id.toRadixString(16).padLeft(8, '0');

int _u16(List<int> b, int at) => (b[at] << 8) | b[at + 1];
int _u32(List<int> b, int at) =>
    (b[at] << 24) | (b[at + 1] << 16) | (b[at + 2] << 8) | b[at + 3];
List<int> _be16(int v) => [(v >> 8) & 0xff, v & 0xff];
List<int> _be32(int v) => [
  (v >> 24) & 0xff,
  (v >> 16) & 0xff,
  (v >> 8) & 0xff,
  v & 0xff,
];

/// The advertised name: `bark-` and the ID's twelve hex digits.
String nodeName(List<int> id) => 'bark-${hex(id)}';

/// The ID a node's advertised name holds; null for a name not a node's.
Uint8List? nodeIdOf(String name) {
  final m = RegExp(r'^bark-([0-9a-f]{12})$').firstMatch(name);
  return m == null ? null : parseHex(m[1]!);
}

/// The guests' bits a public node sends after its UUID in the Service Data
/// of its second advertisement, with only the bit of recipient tag `tag`
/// set: bit b mod 8, from the least significant, of byte b / 8, b the tag
/// mod 64 (spec "Phone link", Public nodes, The guests' bits). The phone's
/// filter takes this as both the data and its mask.
Uint8List guestBit(int tag) {
  final b = tag % 64;
  return Uint8List(8)..[b ~/ 8] = 1 << (b % 8);
}

/// A node's name as a person sees it: its ID in capitals, as the node's
/// own screen shows it, `ID FA4E00000001`; a name not a node's as it is.
String shownName(String name) {
  final m = RegExp(r'^bark-([0-9a-f]{12})$').firstMatch(name);
  // The node's own screen says "ID", in every language.
  return m == null ? name : 'ID ${m[1]!.toUpperCase()}';
}

/// The node of `id` as a person sees it ([shownName]).
String nodeLabel(List<int> id) => shownName(nodeName(id));

/// Node, read. Decoders of values the node writes ignore what a later
/// version appends.
class NodeInfo {
  static const len = 1 + 1 + nodeIdLen + 4 + 1 + 1;

  /// The fields every link version's Node has, up to the faults.
  static const lenBeforeFaults = len - 1;
  final int version;

  /// The oldest link version whose apps the node serves
  /// ([servesEachOther]).
  final int oldest;
  final Uint8List id;
  final int image;

  /// How many more phones may pair with the node, 0 when it would refuse
  /// a pairing (spec "Phone link", Node).
  final int room;

  /// Faults bit 0: the node's external flash does not work, as it did not
  /// answer at boot or failed to write an item of the mailbox since, so
  /// the node has no mailbox until it boots with one (spec "Phone link",
  /// Node).
  final bool flashFails;
  NodeInfo(
    List<int> id,
    this.image, {
    this.version = linkVersion,
    this.oldest = linkVersion,
    this.room = 0,
    this.flashFails = false,
  }) : id = Uint8List.fromList(id);

  Uint8List encode() => Uint8List.fromList([
    version,
    oldest,
    ...id,
    ..._be32(image),
    room,
    flashFails ? 1 : 0,
  ]);

  /// An older node's value ends before the fields added since: it is read
  /// without them, so that the person is told which side to update
  /// ([notServedLine]).
  static NodeInfo decode(List<int> b) {
    if (b.length < lenBeforeFaults) throw const Malformed('Node');
    return NodeInfo(
      b.sublist(2, 2 + nodeIdLen),
      _u32(b, 2 + nodeIdLen),
      version: b[0],
      oldest: b[1],
      room: b[2 + nodeIdLen + 4],
      // The other bits are for later faults.
      flashFails: b.length >= len && b[lenBeforeFaults] & 1 != 0,
    );
  }
}

/// The mean C/N0, dB-Hz, under which a node drops its GPS's fix (spec
/// "Position", roadmap D234); the firmware's `CN0_FLOOR`.
const int gpsFixFloorDbHz = 22;

/// A GPS reading's age byte for no reading since the node started (spec
/// "Neighbour status").
const int gpsAgeNone = 255;

/// The minutes a GPS reading's age byte `code` tells, the least of the ages
/// it stands for; null for [gpsAgeNone] (spec "Neighbour status"; the
/// core's `status::ReadingAge`).
int? gpsAgeMinutes(int code) =>
    code == gpsAgeNone ? null : ((16 + (code & 15)) << (code >> 4)) - 16;

/// Status, read and notify.
class Status {
  static const len = 1 + Position.wireLen + 2 + 1 + 1 + 2 + 2 + 1 + 1 + 1 + 1;
  final bool ready;
  final bool externalPower;
  final bool sleepy;
  final bool carried;
  final bool mapPoint;
  final bool booting;
  final bool anchorless;

  /// The position of the node's address, flags bit 5; null while it has
  /// none, as a sleepy node with an anchor has until the anchor tells it
  /// where it is (spec "Addresses").
  final Position? address;
  final int batteryMv;
  final int relays;

  /// Its live neighbours, sleepy ones too.
  final int heard;
  final int bootLeftS;

  /// The low 16 bits of the firmware version the node is about to install,
  /// 0 when none (spec "Updates over the mesh", the install).
  final int installing;

  /// The phone's messages in the node's ring not yet confirmed.
  final int inbox;

  /// Moves, wrapping, whenever what a Phones read lists changes, so the app
  /// reads Phones again; 0 on a guest's link (spec "Phone link", Status).
  final int phones;

  /// The GPS's signal: the mean C/N0, dB-Hz, of the satellites its latest
  /// reading used; 0 when it used none, or there was none (spec "Neighbour
  /// status").
  final int gpsCn0;

  /// How long ago that reading was, as a code ([gpsAgeMinutes]).
  final int gpsAge;

  const Status({
    this.ready = false,
    this.externalPower = false,
    this.sleepy = false,
    this.carried = false,
    this.mapPoint = false,
    this.booting = false,
    this.anchorless = false,
    this.relays = 0,
    this.bootLeftS = 0,
    this.address,
    this.batteryMv = 0,
    this.inbox = 0,
    this.heard = 0,
    this.installing = 0,
    this.phones = 0,
    this.gpsCn0 = 0,
    this.gpsAge = gpsAgeNone,
  });

  /// It has a position to send, without which it begins no burst (spec
  /// "Position"): an address, or as a sleepy node an anchor, whose short
  /// position it sends before it knows the anchor's whole. Past its first
  /// rotation a sleepy node has an anchor unless it is in anchorless mode.
  bool get sendsPosition =>
      address != null || (sleepy && !anchorless && !booting);

  /// It takes no message for want of a place and an anchor: a relay, or a
  /// sleepy node in anchorless mode, with no address (spec "Phone link",
  /// Sending). One that still knows its last anchor's position takes
  /// messages, and says ready.
  bool get noPlaceNoAnchor =>
      !ready && address == null && (!sleepy || anchorless);

  Status copyWith({
    bool? ready,
    bool? externalPower,
    bool? sleepy,
    bool? carried,
    bool? mapPoint,
    bool? booting,
    bool? anchorless,
    int? relays,
    int? bootLeftS,
    int? batteryMv,
    int? inbox,
    int? heard,
    int? installing,
    int? phones,
    int? gpsCn0,
    int? gpsAge,
  }) => Status(
    ready: ready ?? this.ready,
    externalPower: externalPower ?? this.externalPower,
    sleepy: sleepy ?? this.sleepy,
    carried: carried ?? this.carried,
    mapPoint: mapPoint ?? this.mapPoint,
    booting: booting ?? this.booting,
    anchorless: anchorless ?? this.anchorless,
    relays: relays ?? this.relays,
    bootLeftS: bootLeftS ?? this.bootLeftS,
    address: address,
    batteryMv: batteryMv ?? this.batteryMv,
    inbox: inbox ?? this.inbox,
    heard: heard ?? this.heard,
    installing: installing ?? this.installing,
    phones: phones ?? this.phones,
    gpsCn0: gpsCn0 ?? this.gpsCn0,
    gpsAge: gpsAge ?? this.gpsAge,
  );

  int get _flags => [
    ready,
    externalPower,
    sleepy,
    carried,
    mapPoint,
    address != null,
    booting,
    anchorless,
  ].indexed.fold(0, (f, e) => f | ((e.$2 ? 1 : 0) << e.$1));

  Uint8List encode() => Uint8List.fromList([
    _flags,
    ...(address?.encode() ?? List.filled(Position.wireLen, 0)),
    ..._be16(batteryMv),
    relays,
    heard,
    ..._be16(bootLeftS),
    ..._be16(installing),
    inbox,
    phones,
    gpsCn0,
    gpsAge,
  ]);

  static Status decode(List<int> b) {
    if (b.length < len) throw const Malformed('Status');
    const at = 1 + Position.wireLen;
    bool flag(int bit) => b[0] & (1 << bit) != 0;
    return Status(
      ready: flag(0),
      externalPower: flag(1),
      sleepy: flag(2),
      carried: flag(3),
      mapPoint: flag(4),
      booting: flag(6),
      anchorless: flag(7),
      address: flag(5) ? Position.decode(b.sublist(1, at)) : null,
      batteryMv: _u16(b, at),
      relays: b[at + 2],
      heard: b[at + 3],
      bootLeftS: _u16(b, at + 4),
      installing: _u16(b, at + 6),
      inbox: b[at + 8],
      phones: b[at + 9],
      gpsCn0: b[at + 10],
      gpsAge: b[at + 11],
    );
  }
}

/// Send, write: with `notify`, the message's notify bit is set, and its
/// sender is told what became of it (spec "Phone link", Sending, Notices).
Uint8List encodeSend(Address dst, List<int> payload, {required bool notify}) {
  if (payload.length > maxPayload) throw const Malformed('payload');
  return Uint8List.fromList([
    if (notify) 1 else 0,
    ...dst.encode(),
    ...payload,
  ]);
}

/// Inbox, read: the oldest message, or null when the inbox is empty. The
/// whole value past the ID is the payload.
class InboxMessage {
  static const header = 4;
  final int msgId;
  final Uint8List payload;
  InboxMessage(this.msgId, List<int> payload)
    : payload = Uint8List.fromList(payload);

  Uint8List encode() => Uint8List.fromList([..._be32(msgId), ...payload]);

  static InboxMessage? decode(List<int> b) {
    if (b.isEmpty) return null;
    if (b.length < header || b.length > header + maxPayload) {
      throw const Malformed('Inbox');
    }
    return InboxMessage(_u32(b, 0), b.sublist(header));
  }
}

/// Inbox, write: the app has this message and those before it, which the
/// node may forget; on a guest's link, where the guest reads on from
/// (spec "Phone link", Receiving).
Uint8List encodeConfirm(int msgId) => Uint8List.fromList(_be32(msgId));

/// Why the node gave a message back, by its number on the link: the two
/// reasons that say it did not leave and may go again as it is (spec
/// "Phone link", Given back). The third, no way, comes in Notices
/// ([NoticeKind.noWay]).
enum Why {
  /// Refused for now; the wait says until when.
  busy,

  /// The node has no live neighbour left.
  noNeighbour,
}

/// Given back, read and notify: null when empty.
class GivenBack {
  static const len = 4 + 2 + 1;
  final int msgId;
  final int waitS;
  final Why why;
  const GivenBack(this.msgId, this.waitS, this.why);

  Uint8List encode() =>
      Uint8List.fromList([..._be32(msgId), ..._be16(waitS), why.index]);

  static GivenBack? decode(List<int> b) {
    if (b.isEmpty) return null;
    if (b.length < len || b[6] >= Why.values.length) {
      throw const Malformed('Given back');
    }
    return GivenBack(_u32(b, 0), _u16(b, 4), Why.values[b[6]]);
  }
}

/// What an entry of Notices tells of a message: the kind of a notice on
/// the air (spec "Notices"), or 0, which none has, for no way (spec
/// "Phone link", Sending, Notices).
enum NoticeKind {
  /// The node it is addressed to took it.
  arrived(13),

  /// The relay that held it for its node dropped it after the delivery
  /// TTL, ten minutes, in which the node did not take it.
  notThere(14),

  /// Its search came back with nowhere left to go, and the node gave it
  /// back to its application (spec "Addresses").
  noWay(0);

  final int code;
  const NoticeKind(this.code);
}

/// One entry of Notices: a message of this phone's, and what became of
/// it.
class Notice {
  static const len = 4 + 1;
  final int msgId;
  final NoticeKind kind;
  const Notice(this.msgId, this.kind);

  /// The most entries Notices holds: those a notification carries at the
  /// MTU of 247, less the 3 bytes of its header.
  static const most = (attMtu - 3) ~/ len;

  /// Notices, read and notify: the entries, newest first, none when
  /// empty.
  static List<Notice> decode(List<int> b) {
    if (b.length % len != 0 || b.length > most * len) {
      throw const Malformed('Notices');
    }
    return [
      for (var at = 0; at < b.length; at += len)
        Notice(
          _u32(b, at),
          NoticeKind.values.where((k) => k.code == b[at + 4]).firstOrNull ??
              (throw const Malformed('Notices')),
        ),
    ];
  }

  static Uint8List encode(List<Notice> ns) => Uint8List.fromList([
    for (final n in ns) ...[..._be32(n.msgId), n.kind.code],
  ]);
}

/// The UTC offsets in use, minutes: UTC−12:00 to UTC+14:00.
const int minOffsetMin = -12 * 60;
const int maxOffsetMin = 14 * 60;

/// Clock, write: the phone's UTC seconds since 1970 and its UTC offset
/// in minutes.
Uint8List encodeClock(int utcS, int offsetMin) {
  if (offsetMin < minOffsetMin || offsetMin > maxOffsetMin) {
    throw const Malformed('offset');
  }
  return Uint8List.fromList([..._be32(utcS), ..._be16(offsetMin & 0xffff)]);
}

/// Where the node's time came from.
enum TimeSource { none, gps, phone }

/// Clock, read: the node's time, the offset it keeps and the source.
class NodeTime {
  static const len = 4 + 2 + 1;
  final int utcS;
  final int offsetMin;
  final TimeSource source;
  const NodeTime(this.utcS, this.offsetMin, this.source);

  Uint8List encode() => Uint8List.fromList([
    ..._be32(source == TimeSource.none ? 0 : utcS),
    ..._be16(offsetMin & 0xffff),
    source.index,
  ]);

  static NodeTime decode(List<int> b) {
    if (b.length < len || b[6] >= TimeSource.values.length) {
      throw const Malformed('Clock');
    }
    final o = _u16(b, 4);
    return NodeTime(
      _u32(b, 0),
      o >= 0x8000 ? o - 0x10000 : o,
      TimeSource.values[b[6]],
    );
  }
}

/// Map point, write: 0 clears it, 1 and a position sets it.
Uint8List encodeMapPoint(Position? p) => p == null
    ? Uint8List.fromList([0])
    : Uint8List.fromList([1, ...p.encode()]);

/// Bytes of the mailbox key.
const int mailboxKeyLen = 32;

/// A Home write's key and `sent`.
typedef HomeSet = ({List<int> key, int sent});

/// Home, write: 0, the node is nobody's home; 1, the mailbox key and the
/// phone's `sent`, later than any it gave before, the person's: the node
/// takes no fetch of the key that is not later (spec "Phone link",
/// Settings).
Uint8List encodeHome(HomeSet? set) {
  if (set == null) return Uint8List.fromList([0]);
  if (set.key.length != mailboxKeyLen) throw const Malformed('mailbox key');
  return Uint8List.fromList([1, ...set.key, ..._be32(set.sent)]);
}

/// Home, read: whether the node holds a mailbox key, anyone's, whether
/// the key is this phone's person's, and the numbers of the oldest and
/// newest items its ring holds, 0 when none.
class NodeHome {
  static const len = 1 + 1 + 3 + 3;
  final bool set;

  /// The node is the reading phone's person's home.
  final bool mine;
  final int oldest;
  final int newest;
  const NodeHome(this.set, this.oldest, this.newest, {this.mine = false});

  Uint8List encode() => Uint8List.fromList([
    set ? 1 : 0,
    mine ? 1 : 0,
    ..._be32(oldest).sublist(1),
    ..._be32(newest).sublist(1),
  ]);

  static NodeHome decode(List<int> b) {
    if (b.length < len || b[0] > 1 || b[1] > 1) throw const Malformed('Home');
    int n(int at) => (b[at] << 16) | (b[at + 1] << 8) | b[at + 2];
    return NodeHome(b[0] == 1, n(2), n(5), mine: b[1] == 1);
  }

  @override
  String toString() {
    final whose = mine ? ', yours' : ', not yours';
    return !set
        ? 'not a home'
        : oldest == 0
        ? 'a home$whose, its mailbox empty'
        : 'a home$whose, items $oldest to $newest';
  }
}

/// Neighbours, write: read the table from this slot on.
Uint8List encodeNeighboursFrom(int slot) => Uint8List.fromList([slot & 0xff]);

/// How well a link carries a full-length frame (spec "Phone link",
/// Neighbours).
enum Quality { fragile, fair, good }

/// The margins over the noise floor, dB, from which a link is fair and
/// good: a full frame through a fade of one and of two standard
/// deviations, as `bark-link` `neighbours` derives them.
const double fairAboveFloorDb = 4.08;
const double goodAboveFloorDb = 6.92;

/// The packet formats a node speaks, as its heartbeat's second byte says
/// them (spec "Packet formats"): the newest of formats 1 to 31 in the low
/// five bits, 0 for none of them, and in the high three how many formats
/// just below it it speaks too, never below format 1.
class Formats {
  final int byte;
  const Formats(this.byte);

  /// The newest format spoken; 0 for none.
  int get newest => byte & 0x1f;

  /// The oldest format spoken.
  int get oldest => (newest - (byte >> 5)).clamp(1, 31);

  /// Whether the two share a format: each speaks it.
  bool shares(Formats other) {
    final top = newest < other.newest ? newest : other.newest;
    final low = oldest > other.oldest ? oldest : other.oldest;
    return top != 0 && top >= low;
  }

  /// Of two that share none, whether this one needs an update: its newest
  /// is the lower, a newest of 0 above any (spec "The neighbour map").
  bool behind(Formats other) =>
      ((newest - 1) & 0xff) < ((other.newest - 1) & 0xff);

  @override
  bool operator ==(Object other) => other is Formats && other.byte == byte;

  @override
  int get hashCode => byte;
}

/// One neighbour of the node, as Neighbours gives it.
class Neighbour {
  static const len = nodeIdLen + Position.wireLen + 2 + 2 + 1 + 1;
  final Uint8List id;

  /// Zero while the node knows no position to read it near (spec
  /// "Positions on the wire").
  final Position position;

  /// The averaged RSSI of its link, tenths of a dBm.
  final int rssiDdbm;

  /// Seconds since it was last heard.
  final int ageS;
  final bool sleepy;
  final bool mapPoint;
  final bool demoted;
  final bool banned;

  /// This sleepy node's anchor, the relay it sends and receives through.
  final bool anchor;
  final bool carried;
  final bool anchorless;

  /// It has taken a message from this node, so it hears this node too.
  final bool proven;

  /// The formats it speaks, from its last heartbeat.
  final Formats formats;

  Neighbour(
    List<int> id,
    this.position, {
    required this.rssiDdbm,
    required this.ageS,
    this.sleepy = false,
    this.mapPoint = false,
    this.demoted = false,
    this.banned = false,
    this.anchor = false,
    this.carried = false,
    this.anchorless = false,
    this.proven = false,
    this.formats = const Formats(1),
  }) : id = Uint8List.fromList(id);

  double get rssiDbm => rssiDdbm / 10;

  /// As read `ageS` after it was last heard, at `at` if given.
  Neighbour withAge(int ageS, {Position? at}) => Neighbour(
    id,
    at ?? position,
    rssiDdbm: rssiDdbm,
    ageS: ageS,
    sleepy: sleepy,
    mapPoint: mapPoint,
    demoted: demoted,
    banned: banned,
    anchor: anchor,
    carried: carried,
    anchorless: anchorless,
    proven: proven,
    formats: formats,
  );

  int get _flags => [
    sleepy,
    mapPoint,
    demoted,
    banned,
    anchor,
    carried,
    anchorless,
    proven,
  ].indexed.fold(0, (f, e) => f | ((e.$2 ? 1 : 0) << e.$1));

  List<int> encode() => [
    ...id,
    ...position.encode(),
    ..._be16(rssiDdbm & 0xffff),
    ..._be16(ageS),
    _flags,
    formats.byte,
  ];

  static Neighbour decode(List<int> b) {
    bool flag(int bit) => b[nodeIdLen + Position.wireLen + 4] & (1 << bit) != 0;
    final r = _u16(b, nodeIdLen + Position.wireLen);
    return Neighbour(
      b.sublist(0, nodeIdLen),
      Position.decode(b.sublist(nodeIdLen)),
      rssiDdbm: r >= 0x8000 ? r - 0x10000 : r,
      ageS: _u16(b, nodeIdLen + Position.wireLen + 2),
      sleepy: flag(0),
      mapPoint: flag(1),
      demoted: flag(2),
      banned: flag(3),
      anchor: flag(4),
      carried: flag(5),
      anchorless: flag(6),
      proven: flag(7),
      formats: Formats(b[nodeIdLen + Position.wireLen + 5]),
    );
  }

  /// The link's quality at a node whose noise floor is `floorDbm`.
  Quality quality(int floorDbm) {
    final margin = rssiDbm - floorDbm;
    if (margin >= goodAboveFloorDb) return Quality.good;
    if (margin >= fairAboveFloorDb) return Quality.fair;
    return Quality.fragile;
  }
}

/// Neighbours, read: one page of the table.
class NeighbourPage {
  static const header = 1 + 1 + Position.wireLen + 1 + 1;

  /// Neighbours in a full page, as many as fit one PDU at [attMtu].
  static const perPage = (attMtu - 3 - header) ~/ Neighbour.len;

  /// The node's noise floor, dBm.
  final int floorDbm;

  /// The slot to write for the next page; 0 at the table's end.
  final int next;

  /// The node's own position; zero while it has none.
  final Position own;

  /// The formats the node speaks.
  final Formats formats;
  final List<Neighbour> neighbours;

  const NeighbourPage(
    this.floorDbm,
    this.next,
    this.own,
    this.neighbours, {
    this.formats = const Formats(1),
  });

  Uint8List encode() {
    if (neighbours.length > perPage) throw const Malformed('Neighbours');
    return Uint8List.fromList([
      next,
      floorDbm & 0xff,
      ...own.encode(),
      formats.byte,
      Neighbour.len,
      for (final n in neighbours) ...n.encode(),
    ]);
  }

  /// Each neighbour is as long as the value says, so that the fields a
  /// later version appends are skipped.
  static NeighbourPage decode(List<int> b) {
    if (b.length < header) throw const Malformed('Neighbours');
    final each = b[header - 1];
    if (each < Neighbour.len || (b.length - header) % each != 0) {
      throw const Malformed('Neighbours');
    }
    return NeighbourPage(
      b[1] >= 0x80 ? b[1] - 0x100 : b[1],
      b[0],
      Position.decode(b.sublist(2)),
      [
        for (var at = header; at < b.length; at += each)
          Neighbour.decode(b.sublist(at, at + each)),
      ],
      formats: Formats(b[header - 2]),
    );
  }
}

/// A firmware image as `bark-fw/scripts/image.py pack` writes it: a
/// header of 256 bytes, then the image (`bark-fw/README.md`, "Updates").
class FirmwareImage {
  static const headerLen = 256;
  static const hashLen = 32;
  static final _magic = 'bark'.codeUnits;
  static const _format = 2;

  final Uint8List header;
  final Uint8List bytes;
  final int version;
  final Uint8List hash;

  FirmwareImage._(this.header, this.bytes, this.version, this.hash);

  int get length => bytes.length;

  /// The image in `file`, if it is one: its header's magic and format,
  /// and a length that is the file's. `sha256` hashes the image's
  /// bytes, which must be the header's hash.
  static FirmwareImage parse(
    List<int> file,
    List<int> Function(List<int>) sha256,
  ) {
    if (file.length <= headerLen) {
      throw const MalformedImage(BadImage.tooShort);
    }
    for (var i = 0; i < _magic.length; i++) {
      if (file[i] != _magic[i]) throw const MalformedImage(BadImage.notOne);
    }
    if (file[4] != _format) throw const MalformedImage(BadImage.format);
    int le32(int at) =>
        file[at] |
        (file[at + 1] << 8) |
        (file[at + 2] << 16) |
        (file[at + 3] << 24);
    final version = le32(8);
    final length = le32(12);
    if (length != file.length - headerLen) {
      throw const MalformedImage(BadImage.length);
    }
    final bytes = Uint8List.fromList(file.sublist(headerLen));
    final hash = Uint8List.fromList(file.sublist(16, 16 + hashLen));
    if (hex(sha256(bytes)) != hex(hash)) {
      throw const MalformedImage(BadImage.hash);
    }
    return FirmwareImage._(
      Uint8List.fromList(file.sublist(0, headerLen)),
      bytes,
      version,
      hash,
    );
  }
}

/// Update, write: begin with the image's header.
Uint8List encodeBegin(List<int> header) {
  if (header.length != FirmwareImage.headerLen) {
    throw const Malformed('header');
  }
  return Uint8List.fromList([0, ...header]);
}

/// Update, write: commit the image held.
Uint8List encodeCommit() => Uint8List.fromList([1]);

/// Update, write: reboot, to let the loader swap.
Uint8List encodeReboot() => Uint8List.fromList([2]);

/// Bytes before the image's in a piece.
const int pieceHeader = 4;

/// The image's bytes one write carries at `mtu`: a write spends 3 bytes
/// on its opcode and handle, and a piece 4 on its offset; 240 at the
/// node's MTU of 247.
int pieceBytes(int mtu) => mtu - 3 - pieceHeader;

/// Image, write: the image's bytes from `offset`.
Uint8List encodePiece(int offset, List<int> bytes) {
  if (bytes.isEmpty || bytes.length > pieceBytes(attMtu)) {
    throw const Malformed('piece');
  }
  return Uint8List.fromList([..._be32(offset), ...bytes]);
}

/// Where the node's update stands.
enum UpdateState { idle, receiving, staged, committed }

/// Why the node refused a begin, a commit or a reboot.
enum Refusal {
  header,
  version,
  busy,
  incomplete,
  hash,
  battery,
  flash,
  signature;

  /// Why, in `words`, by default the language spoken.
  String why([AppLocalizations? words]) {
    final w = words ?? tr;
    return switch (this) {
      Refusal.header => w.linkRefusedHeader,
      Refusal.version => w.linkRefusedVersion,
      Refusal.busy => w.linkRefusedBusy,
      Refusal.incomplete => w.linkRefusedIncomplete,
      Refusal.hash => w.linkRefusedHash,
      Refusal.battery => w.linkRefusedBattery,
      Refusal.flash => w.linkRefusedFlash,
      Refusal.signature => w.linkRefusedSignature,
    };
  }
}

/// Update, read.
class UpdateProgress {
  static const len = 1 + 1 + 4 + 4 + FirmwareImage.hashLen;
  final UpdateState state;
  final Refusal? refused;

  /// The image's bytes the node holds, in order: the next piece starts
  /// here.
  final int held;
  final int version;
  final Uint8List hash;

  UpdateProgress(
    this.state, {
    this.refused,
    this.held = 0,
    this.version = 0,
    List<int>? hash,
  }) : hash = Uint8List.fromList(hash ?? List.filled(FirmwareImage.hashLen, 0));

  /// Whether the node is staging, or has staged, `image`.
  bool holds(FirmwareImage image) =>
      state != UpdateState.idle && hex(hash) == hex(image.hash);

  Uint8List encode() => Uint8List.fromList([
    state.index,
    refused == null ? 0 : refused!.index + 1,
    ..._be32(held),
    ..._be32(version),
    ...hash,
  ]);

  static UpdateProgress decode(List<int> b) {
    if (b.length < len ||
        b[0] >= UpdateState.values.length ||
        b[1] > Refusal.values.length) {
      throw const Malformed('Update');
    }
    return UpdateProgress(
      UpdateState.values[b[0]],
      refused: b[1] == 0 ? null : Refusal.values[b[1] - 1],
      held: _u32(b, 2),
      version: _u32(b, 6),
      hash: b.sublist(10, len),
    );
  }
}

/// Bytes of the person's name a node keeps (spec "Phone link", Pairing).
const int nameMax = 32;

/// Recipient, write: the phone's recipient tag at this node, this app's
/// link version and [oldestNode], and the person's name as their card has
/// it, empty for a guest, cut to [nameMax] bytes of UTF-8 at a
/// character's end.
Uint8List encodeRecipient(int tag, String name) {
  if (tag < 0 || tag > 0xff) throw const Malformed('recipient tag');
  return Uint8List.fromList([tag, linkVersion, oldestNode, ...nameBytes(name)]);
}

/// `name` in UTF-8, cut to [nameMax] bytes without splitting a character.
List<int> nameBytes(String name) {
  final out = <int>[];
  for (final r in name.runes) {
    final b = utf8.encode(String.fromCharCode(r));
    if (out.length + b.length > nameMax) break;
    out.addAll(b);
  }
  return out;
}

/// Recipient, written, as the node reads it.
({int tag, int version, int oldest, String name}) decodeRecipient(
  List<int> b,
) => switch (b) {
  [final tag, final version, final oldest, ...final name]
      when name.length <= nameMax =>
    (tag: tag, version: version, oldest: oldest, name: utf8.decode(name)),
  _ => throw const Malformed('Recipient'),
};

/// Public, write: whether the node serves phones that have not paired.
Uint8List encodePublic(bool public) => Uint8List.fromList([public ? 1 : 0]);

/// Public, write: the node is to forget its bond (spec "Phone link",
/// Public).
Uint8List encodeUnpair() => Uint8List.fromList([2]);

/// Public, read.
bool decodePublic(List<int> b) {
  if (b.length != 1 || b[0] > 1) throw const Malformed('Public');
  return b[0] == 1;
}

/// Ask, write: the neighbour, by its node ID, that the node asks for its
/// status.
Uint8List encodeAsk(List<int> id) {
  if (id.length != nodeIdLen) throw const Malformed('node ID');
  return Uint8List.fromList(id);
}

/// Ask, write, empty: the node begins a burst, which the relays in reach
/// answer (spec "Heartbeat", the burst).
Uint8List encodePing() => Uint8List(0);

/// What a neighbour's own screen shows, as it answers an ask (spec
/// "Phone link", Ask).
class NeighbourStatus {
  static const len =
      1 + 1 + 1 + 1 + 1 + 1 + 1 + 4 + 4 + 1 + 1 + 1 + Position.wireLen;

  /// Its bytes before the image gathered and the address, which a
  /// notification at the default MTU carries whole.
  static const ungatheredLen = 1 + 1 + 1 + 1 + 1 + 1 + 1 + 4;

  /// The battery byte at or below the level at which a fixed relay turns
  /// sleepy.
  static const batteryLow = 0;

  /// The highest battery byte that is a percentage.
  static const batteryFull = 100;

  /// The battery byte while the level has not been read, and on USB.
  static const batteryNotRead = 255;

  /// It has an address, flags bit 0: for a relay, a place (spec
  /// "Addresses").
  final bool addressed;
  final bool sleepy;

  /// Sleepy, with a relay that holds its mail.
  final bool anchored;
  final bool carried;
  final bool usb;

  /// The battery byte as sent; any byte from 101 to 254 means not read.
  final int battery;

  /// Neighbours whose heartbeats it hears now.
  final int heard;

  /// Of them, those heard loudly enough that a full frame reaches it
  /// through a fade.
  final int strong;

  /// Of them, those that have taken a message from it.
  final int proven;

  /// Its GPS's signal, as [Status.gpsCn0], and that reading's age, as
  /// [Status.gpsAge].
  final int gpsCn0;
  final int gpsAge;

  /// The firmware image's version it runs; 0 when unknown.
  final int version;

  /// The image it gathers over the mesh, 0 when none: its version, its
  /// blocks, the blocks it holds from the first and the pieces it holds
  /// of the next.
  final int gathers;
  final int blocks;
  final int complete;
  final int have;

  /// The position of its address; null while it has none, and in an
  /// answer cut short ([decode]).
  final Position? address;

  const NeighbourStatus({
    this.addressed = false,
    this.sleepy = false,
    this.anchored = false,
    this.carried = false,
    this.usb = false,
    this.battery = batteryNotRead,
    this.heard = 0,
    this.strong = 0,
    this.proven = 0,
    this.gpsCn0 = 0,
    this.gpsAge = gpsAgeNone,
    this.version = 0,
    this.gathers = 0,
    this.blocks = 0,
    this.complete = 0,
    this.have = 0,
    this.address,
  });

  /// The percentage left; null while low, not read or on USB, as the
  /// reading on USB is the charger's.
  int? get percent =>
      !usb && battery > batteryLow && battery <= batteryFull ? battery : null;

  int get _flags => [
    addressed,
    sleepy,
    anchored,
    carried,
    usb,
  ].indexed.fold(0, (f, e) => f | ((e.$2 ? 1 : 0) << e.$1));

  Uint8List encode() => Uint8List.fromList([
    _flags,
    battery,
    heard,
    strong,
    proven,
    gpsCn0,
    gpsAge,
    ..._be32(version),
    ..._be32(gathers),
    blocks,
    complete,
    have,
    ...(address?.encode() ?? List.filled(Position.wireLen, 0)),
  ]);

  /// The flags' spare bits, for a later version, are ignored; cut short
  /// of the image gathered and the address, as a notification at the
  /// default MTU is, it gathers none and has no address.
  static NeighbourStatus decode(List<int> b) {
    if (b.length < ungatheredLen) throw const Malformed('neighbour status');
    bool flag(int bit) => b[0] & (1 << bit) != 0;
    final whole = b.length >= len;
    return NeighbourStatus(
      addressed: flag(0),
      sleepy: flag(1),
      anchored: flag(2),
      carried: flag(3),
      usb: flag(4),
      battery: b[1],
      heard: b[2],
      strong: b[3],
      proven: b[4],
      gpsCn0: b[5],
      gpsAge: b[6],
      version: _u32(b, 7),
      gathers: whole ? _u32(b, 11) : 0,
      blocks: whole ? b[15] : 0,
      complete: whole ? b[16] : 0,
      have: whole ? b[17] : 0,
      address: whole && flag(0) ? Position.decode(b.sublist(18, len)) : null,
    );
  }

  /// What it is, in the words of its screen's first line; a relay's
  /// address is its place.
  String get role => sleepy
      ? (anchored ? 'SLEEPY ANCHORED' : 'SLEEPY NO ANCHOR')
      : !addressed
      ? 'RELAY NO PLACE'
      : carried
      ? 'CARRIED RELAY'
      : 'FIXED RELAY';

  /// Its power, as its screen says it.
  String get power {
    if (usb) return 'POWER USB';
    if (battery == batteryLow) return 'BATTERY LOW';
    final p = percent;
    return p == null ? 'BATTERY NOT READ' : 'BATTERY $p%';
  }

  /// The neighbours it knows, as its screen says them.
  String get known => 'KNOWN $heard/$strong/$proven';

  /// The image it gathers, as its screen says it.
  String get getting => 'GET V$gathers $complete/$blocks';

  /// The lines of its screen that an answer carries; the version only
  /// when known, and the image gathered only when there is one.
  List<String> get lines => [
    role,
    power,
    known,
    if (version != 0) 'V$version',
    if (gathers != 0) getting,
  ];
}

/// Ask, read and notify: the latest answer, a neighbour's ID and status;
/// null before the first since the node booted.
class Answer {
  static const len = nodeIdLen + NeighbourStatus.len;
  final Uint8List id;
  final NeighbourStatus status;
  Answer(List<int> id, this.status) : id = Uint8List.fromList(id);

  Uint8List encode() => Uint8List.fromList([...id, ...status.encode()]);

  static Answer? decode(List<int> b) {
    if (b.isEmpty) return null;
    if (b.length < nodeIdLen + NeighbourStatus.ungatheredLen) {
      throw const Malformed('Ask');
    }
    return Answer(
      b.sublist(0, nodeIdLen),
      NeighbourStatus.decode(b.sublist(nodeIdLen)),
    );
  }
}

/// The phones a node keeps at most (spec "Phone link", Pairing).
const int maxPhones = 8;

/// The day a node counts its phones' last links from: day 1 is
/// 2026-01-01 UTC, the first day of `sent`; 0 is a link when the node had
/// no time.
DateTime? dayOf(int day) =>
    day == 0 ? null : DateTime.utc(2026).add(Duration(days: day - 1));

/// A record of Phones, read, or of the owner's list in a summary: a
/// phone paired with the node, a home, or both (spec "Phone link",
/// Phones).
class PhoneRecord {
  /// Bytes before the name.
  static const header = 2 + 1 + 2 + 1 + 1;
  final int number;

  /// It holds a bond: its phone is paired.
  final bool paired;

  /// It holds a mailbox key: the node is its person's home.
  final bool home;

  /// Its phone is linked now.
  final bool linked;

  /// It is the reading phone's own, or in a list the sender's.
  final bool mine;

  /// Its key is the owner's (spec "Phone link", The node's owner).
  final bool owner;

  /// Its person's recipient tag at the node, once known.
  final int? tag;

  /// The day its person was last seen ([dayOf]).
  final int day;

  /// Its person's name, empty when none was given.
  final String name;

  const PhoneRecord({
    required this.number,
    this.paired = false,
    this.home = false,
    this.linked = false,
    this.mine = false,
    this.owner = false,
    this.tag,
    this.day = 0,
    this.name = '',
  });

  PhoneRecord copyWith({bool? paired, bool? home, bool? owner}) => PhoneRecord(
    number: number,
    paired: paired ?? this.paired,
    home: home ?? this.home,
    linked: linked,
    mine: mine,
    owner: owner ?? this.owner,
    tag: tag,
    day: day,
    name: name,
  );

  Uint8List encode() {
    final n = nameBytes(name);
    int flag(bool set, int bit) => set ? bit : 0;
    return Uint8List.fromList([
      ..._be16(number),
      flag(paired, 0x01) |
          flag(home, 0x02) |
          flag(linked, 0x04) |
          flag(mine, 0x08) |
          flag(tag != null, 0x10) |
          flag(owner, 0x20),
      ..._be16(day),
      tag ?? 0,
      n.length,
      ...n,
    ]);
  }
}

/// The records `b` holds whole, as Phones and the owner's list give them.
List<PhoneRecord> decodeRecords(List<int> b) {
  final records = <PhoneRecord>[];
  var at = 0;
  while (at < b.length) {
    if (at + PhoneRecord.header > b.length) throw const Malformed('records');
    final nameLen = b[at + 6];
    final end = at + PhoneRecord.header + nameLen;
    if (nameLen > nameMax || end > b.length || records.length == maxPhones) {
      throw const Malformed('records');
    }
    final flags = b[at + 2];
    final String name;
    try {
      name = utf8.decode(b.sublist(at + PhoneRecord.header, end));
    } on FormatException {
      throw const Malformed('records');
    }
    records.add(
      PhoneRecord(
        number: _u16(b, at),
        paired: flags & 0x01 != 0,
        home: flags & 0x02 != 0,
        linked: flags & 0x04 != 0,
        mine: flags & 0x08 != 0,
        owner: flags & 0x20 != 0,
        tag: flags & 0x10 != 0 ? b[at + 5] : null,
        day: _u16(b, at + 3),
        name: name,
      ),
    );
    at = end;
  }
  return records;
}

/// Phones, read: the records from the place written, and the place to
/// write next, 0 once the read reached the last.
class PhonesPage {
  final int next;
  final List<PhoneRecord> records;
  const PhonesPage(this.next, this.records);

  Uint8List encode() =>
      Uint8List.fromList([next, for (final r in records) ...r.encode()]);

  static PhonesPage decode(List<int> b) {
    if (b.isEmpty) throw const Malformed('Phones');
    try {
      return PhonesPage(b[0], decodeRecords(b.sublist(1)));
    } on Malformed {
      throw const Malformed('Phones');
    }
  }
}

/// Phones, write: the next read lists the records from place `slot` on.
Uint8List encodePhonesFrom(int slot) {
  if (slot < 0 || slot >= maxPhones) throw const Malformed('Phones slot');
  return Uint8List.fromList([0, slot]);
}

/// Phones, write: the node draws a fresh code on its screen, which a
/// change by code takes.
Uint8List encodeCodeAsk() => Uint8List.fromList([1]);

/// The numbers a code takes: six digits.
const int codes = 1000000;

/// How long a node takes a code after drawing it: the time a pairing
/// gives its person to type a code, the Security Manager's timeout
/// (Bluetooth Core Specification 5.0, Vol 3 Part H §3.4).
const Duration codeTime = Duration(seconds: 30);

/// What a change by code does to a record (spec "Phone link", Phones),
/// by its `what`: remove its bond, its home or both, or make its key the
/// owner's.
enum RecordChange {
  bond(1),
  home(2),
  both(3),
  owner(4);

  final int what;
  const RecordChange(this.what);

  /// The removal of all that `r` holds.
  static RecordChange removal(PhoneRecord r) => r.paired && r.home
      ? both
      : r.paired
      ? bond
      : home;

  bool get removesBond => this == both || this == bond;
  bool get removesHome => this == both || this == home;
}

/// Phones, write: `change` to record `number`, with the code the node's
/// screen shows.
Uint8List encodeByCode(int number, RecordChange change, int code) {
  if (code < 0 || code >= codes) throw const Malformed('code');
  return Uint8List.fromList([
    2,
    ..._be16(number),
    change.what,
    ..._be32(code).sublist(1),
  ]);
}
