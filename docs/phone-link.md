# bark protocol: the phone link

**Status:** live specification, the part a node and a phone must agree on, and two
phones with each other: the Bluetooth link, the payload the app puts in a message,
and the mailbox. The radio between nodes is `protocol.md`, which this file builds
on. It states rules, formats and numbers, and gives no reasons: those are in
`roadmap.md` by D-number.

## Phone link

A person's app talks to their node over Bluetooth LE, through one GATT
service on the nRF52840 (roadmap D5). The app owns identity and end-to-end
encryption; the node sees opaque payloads. A node serves the phones paired
with it, its **paired phones**, and on a public node any other phone too,
as a **guest**. Section numbers below are of the Bluetooth Core
Specification 5.0 ([the phone link's sources](#the-phone-links-sources)). How the app chooses a node and
where it sends a text: `bark-app/README.md`.

### Finding the node

The node advertises, connectable, every 1022.5 ms ([the phone link's sources](#the-phone-links-sources)),
while it has a link free ([pairing](#pairing); roadmap D120):

| | |
|---|---|
| advertisement | flags, and the service's UUID; on a public node another UUID in its place ([public nodes](#public-nodes)) |
| scan response | its name: `bark-` and the twelve hex digits of its ID |
| second advertisement | on a public node, while something has just come for a guest: the guests' bits ([public nodes](#public-nodes), The guests' bits) |

### Pairing

A node has up to eight paired phones (roadmap D135, D168). Every
characteristic of the service needs a link encrypted with an authenticated
key, except, on a public node, those a guest needs
([public nodes](#public-nodes)); a read, write or subscription on any
other link is answered with the ATT error 0x05, insufficient
authentication (Vol 3 Part F §3.4.1.1). The node's name and appearance
stay open.

The pairing is LE Secure Connections with passkey entry (Vol 3 Part H
§2.3.5.6.3): the node shows a six-digit passkey on its screen as soon as
the pairing asks for it ([screen and buttons](node.md#screen-and-buttons)) and
the person types it into the phone. The node also writes it to its USB
log (roadmap D268). Every paired phone may do all that any paired
phone does. The app pairs only once the phone holds no bond for the node:
it has the phone remove any first, and where the phone keeps the bond it
tells the person and does not pair (roadmap D194).

**Records.** The node keeps a record for each person paired with it, at
most eight, in flash, each at most 128 bytes:

| | |
|---|---|
| bond | the phone's identity address, identity resolving key (Vol 6 Part B §1.3.2.2) and long-term key |
| tag, name | the person's recipient tag at the node and their name as their card has it, written to Recipient ([the service](#the-service)) |
| mailbox key | once they make the node their home ([settings](#settings)); may be marked removed (below) |
| confirmed | the number of the last of their messages the phone confirmed ([receiving](#receiving)) |
| day | when the person was last seen: their phone linked, a fetch of theirs taken ([mailbox](#mailbox)), or the record made |
| owner | whether their key is the owner's ([the node's owner](#the-nodes-owner)) |
| number | one more than the last the node gave |
| ring mark | the number of the newest item in the ring when the record was made ([mailbox](#mailbox), The ring) |

A record holds a bond, a home or both ([public nodes](#public-nodes),
[the node's owner](#the-nodes-owner)) and is freed when it holds neither.
Two phones of one person are two records with the same key and tag: an
item with their tag sets both records' bits; a fetch opens under the first
record whose key fits, a home before a removed key, and clears only that
record's bit; no rule merges them.

**A removed home.** A home removed, through Phones ([phones](#phones)) or
by the owner's command ([mailbox](#mailbox), The owner's commands), leaves
its key in the record, marked **removed**, with the record's last fetch
([mailbox](#mailbox), The answer). A removed key is no home: a fetch under
it carries no item and runs no command, it is never the owner's, and Home
and the owner's list count it as none. A record with a bond and a removed
key lists as paired only; one with only a removed key is not listed
([phones](#phones)). The mark goes when the same key is set again, by a
Home write ([settings](#settings)) or the owner's add; a leave forgets the
key with the rest of its person's records.

**Taking a record.** A pairing takes, in this order:

1. from a phone whose identity address a record's bond names: that record,
   replacing the bond and keeping the rest;
2. a free record;
3. the record that holds only a removed key whose person was seen longest
   ago, forgetting that key (the owner's add does the same);
4. on a node no phone is paired with: the home whose person was seen
   longest ago, the owner's last, forgetting that home;
5. else the node refuses: it answers the Pairing Request with Pairing
   Failed, unspecified reason (Vol 3 Part H §3.5.5), shows no code, and
   its screen says `PHONES FULL` for 30 s. Node's `room` tells an app
   before it pairs.

A pairing that is not authenticated (Just Works), or that does not bond,
changes nothing, and the node closes its link.

**Links.** Each paired phone keeps its link while in reach. The node takes
a link for each paired phone and one more: nine at most (roadmap D150,
D168; their memory: `bark-fw/README.md`, "Tasks and the stack").

Any other link the node ends in its time, on a public node and a private
one alike (roadmap D305):

- *A link neither paired nor pairing*, not encrypted with a bond the node
  holds and with no pairing under way, ends 30 s after it began, the ATT
  transaction's timeout (Vol 3 Part F §3.3.3).
- *A link pairing*, from its code shown, ends if it has not paired 60 s
  after: 30 s for the person to type the code, the Security Manager's
  timeout (Vol 3 Part H §3.4), and as long again for the exchange after.
  That timeout starts again at each message of the pairing, so it bounds
  a pause, not a pairing.
- A pairing that fails leaves its link neither paired nor pairing, so the
  link ends once its 30 s have passed.

**The removed phone.** A phone whose bond the node no longer holds
([phones](#phones)) encrypts the link with its old key as it connects, and
the node ends the link with authentication failure (error code 0x05, Vol 1
Part F). A link that a phone holding a bond for the node loses before its
first read for that reason, or for a key missing, tells the app that the
node is no longer the person's; the app says so and offers to pair again.
A link lost or ended for any other reason, or a request that times out,
is a failed connect: the phone keeps its bond and tries again.

### The service

The node offers an ATT MTU of 247: the 251-byte link-layer payload (Vol 6
Part B §2.4) less the L2CAP header's 4 (Vol 3 Part A §3.1). The app asks
for 247 by an MTU exchange (Vol 3 Part F §3.4.2) as soon as it connects.
The node also takes long writes and serves long reads (Vol 3 Part F
§3.4.6, §3.4.4.5). A notified value fits the 20 bytes a notification
carries at the default MTU of 23 (Vol 3 Part F §3.4.7.1; roadmap D119),
except Ask's, 31: at that MTU its notification lacks what the neighbour
gathers and its address, which the app shows as nothing gathered and no
address (roadmap D158, D276); and Notices', whose notification carries
the newest whole entries that fit, 4 at that MTU.

The service has one random UUID, its second 16 bits counting the service
and its characteristics in the order of this table, `000f` unused:

| | UUID | properties | value | bytes |
|---|---|---|---|---|
| service | `28bc0001-a1b8-4893-9537-2ee3559d7644` | | | |
| Node | `28bc0002-…` | read | version(1) oldest(1) id(6) image(4) room(1) faults(1) | 14 |
| Status | `28bc0003-…` | read, notify | flags(1) address(7) battery(2) relays(1) heard(1) boot_left(2) installing(2) inbox(1) phones(1) gps(1) gps_age(1) | 20 |
| Send | `28bc0004-…` | write | notify(1) dst_pos(7) dst_id(6) payload(0–224) | 14–238 |
| Inbox | `28bc0005-…` | read | msg_id(4) payload(0–224), empty when none | 0, 4–228 |
| | | write | msg_id(4) | 4 |
| Given back | `28bc0006-…` | read, notify | msg_id(4) wait(2) why(1), why 0 busy, 1 no neighbour; empty when none | 0, 7 |
| Map point | `28bc0007-…` | write | 0 to clear; 1 then position(7) to set | 1, 8 |
| Clock | `28bc0008-…` | read | utc(4) offset(2) source(1) | 7 |
| | | write | utc(4) offset(2) | 6 |
| Home | `28bc0009-…` | read | set(1) mine(1) oldest(3) newest(3) | 8 |
| | | write | 0 to clear; 1 then key(32) sent(4) to set | 1, 37 |
| Neighbours | `28bc000a-…` | read | next(1) floor(1) own(7) formats(1) entry_len(1), then per neighbour id(6) position(7) rssi(2) age(2) flags(1) formats(1) | 11–239 |
| | | write | slot(1) | 1 |
| Update | `28bc000b-…` | read | state(1) refused(1) held(4) version(4) hash(32) | 42 |
| | | write | 0 then header(256) to begin; 1 to commit; 2 to reboot | 257, 1 |
| Image | `28bc000c-…` | write, write without response | offset(4) bytes(1–240) | 5–244 |
| Recipient | `28bc000d-…` | write | tag(1) version(1) oldest(1) name(0–32) | 3–35 |
| Public | `28bc000e-…` | read | public(1) | 1 |
| | | write | 0 private, 1 public, 2 unpair | 1 |
| Ask | `28bc0010-…` | write | id(6) to ask that neighbour; empty to begin a burst | 0, 6 |
| | | read, notify | id(6) status(25), empty when none | 0, 31 |
| Phones | `28bc0011-…` | write | 0 then slot(1) to read from; 1 for a code; 2 then number(2) what(1) code(3) to remove | 2, 1, 7 |
| | | read | next(1), then per record number(2) flags(1) day(2) tag(1) name_len(1) name(0–32) | 1–244 |
| Notices | `28bc0012-…` | read, notify | msg_id(4) kind(1) for each of up to 48, newest first, kind 13 arrived, 14 not there, 0 no way; empty when none | 0, 5–240 |

Positions and IDs are in the radio's encodings
([positions on the wire](protocol.md#positions-on-the-wire),
[node identity](protocol.md#node-identity)); a message ID is the 32-bit hash of
[packet formats](protocol.md#packet-formats); every integer is big-endian. The codecs
are `bark-link`. A write is a write request, except Image's, which may be
a write without response. A write that is not whole is answered with the
ATT error 0x0D, invalid length; one with a field the node does not take
with 0x13, value not allowed; a long write that begins past the value's
start, or any long write of Image, with 0x07, invalid offset (Vol 3 Part
F §3.4.1.1). A write the node cannot take in time, 15 s, half the 30 s
of an ATT transaction so that the phone has the answer before it gives
up (Vol 3 Part F §3.3.3), is answered 0x0E, unlikely error: the node
does not take it later, the answer says nothing of the request or of
the node's state, and the app may write it again. The node answers the
application's errors, from 0x80, only where this specification names
them.

**Node.** The link version and `oldest`, the oldest link version whose
apps the node serves ([versions](#versions)); the node's ID; the version
of its firmware image; `room`, how many more phones may pair: the records
a pairing takes, free or holding only a removed key, or 1 on a node
nobody is paired with that has none of these; 0 when it would refuse a
pairing ([pairing](#pairing), Taking a record); `faults`, what is wrong
with the node, each fault holding once found until the node boots
again. They are here and not in Status, as Status's notification has no
byte to spare within the default MTU's 20, and Node is not notified: a
phone linked as a fault is found learns of it when the app reads Node
again, as it does when what Phones lists changes ([phones](#phones)), and
at the latest at its next link. Bit 0: its external flash does not work.
The flash did not answer at boot, or an item of the mailbox's ring was
not written since ([receiving](#receiving)); either way the node has no
mailbox until it boots with one that works ([settings](#settings),
Home). One whose flash did not answer at boot also takes no update from
the phone ([updates from the phone](#updates-from-the-phone)) or over the
mesh, and at its next reset loses the messages it holds and what else it
would keep ([updates over the mesh](protocol.md#updates-over-the-mesh),
the install); on one whose ring failed since, an update is the likely
end too, as a write that fails refuses its stage. The other bits are 0,
for later faults; a reader ignores those it does not know (roadmap D309,
D311).

**Recipient.** The app writes it as it connects, after reading Node: the
person's recipient tag at this node ([the payload](#the-payload)); the
app's link version and the oldest node version it serves
([versions](#versions)); on a paired phone's link the person's name as
their card has it ([pairing](#pairing)). A guest writes no name, and the
node keeps a guest's recipient tag only for its link
([public nodes](#public-nodes)).

**Status.** Notified at every change except the countdown of
`boot_left`, the moves of `gps` and `gps_age`, and a move of `battery` of
less than 8 mV from the value last notified: 1 % of the cell's charge on
average between the low level and full, 3 504 to 4 128 mV
([the battery](node.md#the-battery)). One value is one notification and
one read at a connection:

| | |
|---|---|
| flags bit 0 | ready: the node takes a message from this phone now ([sending](#sending)) |
| bit 1 | on external power, USB |
| bits 2, 3, 4 | sleepy, carried, map point, as its heartbeat says them ([packet formats](protocol.md#packet-formats)) |
| bit 5 | it has an address ([addresses](protocol.md#addresses)) |
| bit 6 | its first rotation runs ([channel at boot](protocol.md#channel-at-boot)) |
| bit 7 | in anchorless mode ([sleepy nodes alone](protocol.md#sleepy-nodes-alone)) |
| address | its address's position; zero when bit 5 is clear |
| battery | millivolts as last read, uncalibrated; 0 on external power and before the first reading |
| relays | the relays it knows |
| heard | its live neighbours, sleepy or not, as a status asked counts them: an anchor it missed is not heard ([neighbour status](protocol.md#neighbour-status); roadmap D159, D275) |
| boot_left | seconds left of its first rotation, rounded up; 0 once it is over |
| installing | the low 16 bits of the image version it is about to install ([updates over the mesh](protocol.md#updates-over-the-mesh), the install); 0 when none. The node ends its phones' links for a swap, and the app waits for it (roadmap D182) |
| inbox | the phone's messages not yet confirmed ([receiving](#receiving)), at most 255; 0 on a guest's link |
| phones | a count, wrapping, that moves at each change to what Phones lists for this phone ([phones](#phones)): a phone paired, removed or unpaired, a home set or cleared, a person added or gone, the owner's mark moved, a name or tag written, a phone's link up or down, a day; 0 on a guest's link. The node tells its linked paired phones once the records are written; at a change, the app reads Phones again |
| gps | the GPS's signal, as a status asked tells it ([neighbour status](protocol.md#neighbour-status)); not notified, the app reads it |
| gps_age | that reading's age, as a status asked tells it; not notified |

### Sending

The app writes Send while ready is set. The node answers once it has taken
the message, or with the ATT error 0x80, not ready, when it takes none
now; the app then waits for ready ([addresses](protocol.md#addresses),
[receiving DATA](protocol.md#receiving-data)). While ready is clear the
app tells the person why from Status. Bit 5 clear with bit 2 clear, a
relay, or with bit 7 set, a sleepy node in anchorless mode, is a node
with no place and no anchor: it takes no message while it knows no
position ([receiving DATA](protocol.md#receiving-data)), until it has a
place or, sleepy, an anchor.

**Turns.** The node's phones, paired and guests, take turns, and the turn
is ready: the node sets it, while it takes a message, for one phone at a
time, and only for a phone that wants it (roadmap D184).

- A phone asks for the turn by writing Send while ready is not set for it,
  and wants it until it has it.
- The phone that has the turn keeps it until the node takes its message,
  its link ends, or it has had ready for a ban (1.58 s; [bans](protocol.md#bans))
  while another phone wants it.
- The turn then goes to the next phone that wants it, in the order of the
  links, and stays where it is if none does; with no phone holding it, it
  goes to the next that wants it, else the next linked.
- A Send out of turn is answered 0x80, unless the turn passes to the phone
  at that write; then it is taken.
- An app with a message waits for ready after asking, and asks again if
  ready has not come within 12.64 s: a ban for each of the eight other
  links.

**Given back.** The node gives the app's message back
([addresses](protocol.md#addresses)) for one of three reasons. Two of
them say that the message did not leave and may go again as it is: the
node sets Given back to the message's ID, the seconds left of a wait,
rounded up, and why, and notifies it:

| why | | wait |
|---|---|---|
| 0 | busy | what the refusal asked, counting down to 0; the node takes no message from any phone until it is over |
| 1 | no neighbour | 0; ready is set again once the node has a live neighbour |

The third, no way, says what became of the message, and is told with the
notices (Notices, below).

*Whose it is.* The node's record of a message keeps a sender tag, which
names its sender ([message records](protocol.md#message-records)):

- Each pairing has a sender tag of its own, drawn from 3 to 191, which
  lasts until its record changes hands. A message whose pairing has ended
  since it was taken is given back to no one.
- A guest's message has one of the 64 sender tags from 192: 192 and the
  bit of the guest's recipient tag ([public nodes](#public-nodes), The
  guests' bits), as the link last wrote it to Recipient. The node knows
  a guest only by this tag, so every guest whose recipient tag has that
  bit shares the tag and its value.
- A message from a link that is no paired phone's and has written no
  Recipient is told to no one.

*The value.* The node keeps one value for each pairing's sender tag and
each of the guests' 64: the last message of that tag given back busy or
for no neighbour. It stays until the node takes another message with
that tag. A link reads the value of its sender tag, a guest's link once
it has written Recipient, and each link of that tag is notified as the
value is set. A phone not linked then reads it at its next link; a
guest's phone is brought back by its bit, which the value raises
([public nodes](#public-nodes), The guests' bits).

A message stays, to its app, taken, when its app never reads its value,
and when another replaces the value unread: a later message of the same
phone, or, between guests that share a tag, a message of another's that
is given back or that the node takes. A guest ignores a value whose ID
is none of its messages'. A value no phone comes back for stays until
the node takes a message with its tag, or reboots.

*Across a reboot.* A reboot the node closes for keeps the pairings'
sender tags and their values with its tables
([updates over the mesh](protocol.md#updates-over-the-mesh), the
install); any other reboot empties both. The guests' values are in RAM
([implementation notes](node.md#implementation-notes), RAM), and any
reboot empties them. A busy wait is kept as its
whole seconds left, rounded up. Where the node measured the time away,
the wait runs on by its shorter end, so that the phone waits at least
what it was told and at most 1 s and twice the error more, about 1.12 s
after an install; where it did not, the wait starts again at the boot.

A message from the phone that the node has not yet handed on when it
reboots stays the phone's: given back after the reboot, it comes here as
at any time. Where the tables were not kept, no tag is, and it is told
to no one.

The app finds the message by its ID among those it sent, computing each
one's as the node does, tells the person why, and offers the message again by itself, asking for the turn as for any
message (Turns, above): after busy once the wait is over, after no
neighbour once Status says ready or counts a neighbour heard. The person
may give up a message given back.

**Notices.** Notices tells a phone what became of its messages. The
node puts a message's ID and a kind first in it, and notifies it:

| kind | | when |
|---|---|---|
| 13 | arrived | an arrived notice names the message ([notices](protocol.md#notices)); the kind is the notice's on the air |
| 14 | not there | a not-there notice names it; the same |
| 0, which no notice on the air has | no way | the message is given back to the application, no way ([addresses](protocol.md#addresses)), whether or not its notify bit is set |

Each pairing has a list of its own, by a message's sender tag
(Given back, above), and the guests have one between them, for
the messages with a guest's tag. What became of any other message, an
ended pairing's or one with no sender kept, is told to no one. A link reads its pairing's list; a link that is no paired
phone's reads the guests', whole, and its app knows its own messages by
their IDs and ignores the rest. A guest's link lasts 30 s
([public nodes](#public-nodes)) and most notices come later: an entry
put in the guests' list raises the bit its message's tag says, as an
item for the guest does, and the guest reads it at the link that
follows.

A list keeps as many entries as one notification carries at an MTU of
247: the MTU less 3 (Vol 3 Part F §3.4.7.1), 244 bytes, so 48 of 5
bytes, 240 bytes; a notification carries the newest whole entries that
fit ([the service](#the-service)). The lists are in RAM
([implementation notes](node.md#implementation-notes), RAM): any reboot
empties them, an install's too, which keeps the pairings' Given back
values (above), and a
phone away while more than 48 entries come to its list misses the older
ones. A message whose entry is lost stays, to its app, sent.

The app reads Notices at every link, as it reads Given back. Reading a
value twice changes nothing. Below an MTU of 247 a read takes several
parts, and a notice put first between them moves the value by whole
entries: the read still decodes, but the entry across the tear may join
one message's ID to another's kind. So the app reads the value until two
reads agree, at most three times, and else reports the read failed. It
writes Send's `notify` 1, which sets the message's notify bit
([notices](protocol.md#notices)), for every text and text part a
person writes to a contact, and 0 for any other message: a fetch, a
reaction, a card or a home's setting. A `notify` byte other than 0 or 1
is answered 0x13, a field the node does not take
([the service](#the-service)).

- **Arrived.** It marks as arrived each message whose ID comes with an
  arrived notice, earlier attempts of a text sent again included, even one
  named before by a no way or a not-there notice; that mark stays,
  whatever comes after.
- **A text's mark.** It shows a sent text arrived, at their node, or at
  their home for a text that went to a home, once every part has arrived,
  and how many parts have while only some have. It shows "Recipient not
  found" when a not-there notice names the newest attempt of a part and
  not every part has arrived, and "No path found" when a no way does. For
  either it offers Send again on the person's word: the text goes again
  as a message with another ID, as the relays that searched keep the old
  one ([message records](protocol.md#message-records);
  [the payload](#the-payload), Sent again; roadmap D244). An entry for an
  attempt already sent again changes nothing shown. Otherwise it shows the text as
  sent, never as lost: notices are sometimes lost
  ([notices](protocol.md#notices), Losses), and a text without a mark
  has most often arrived (roadmap D316).
- **No way for what is no text.** A reaction, a card or a home's setting
  named by a no way is not sent again, and the app tells the person; a
  fetch's goes to the fetch's own rules ([mailbox](#mailbox), When the
  app fetches).
- **Once.** A list is read whole at every link, so the app acts on an
  entry only the first time it sees that kind for that ID, and keeps one
  that names a message whose Send the node has not yet answered until it
  has.
- **What it keeps.** For each part of a text: its attempt, the message ID
  of each attempt sent, and which kinds have named each (`bark.json`,
  version 8).

### Receiving

The node keeps every message for its application in its ring
([mailbox](#mailbox), The ring), in flash, with the recipient tag from the
payload's second byte ([the payload](#the-payload)), and confirms it to
the core once its slot is written ([receiving DATA](protocol.md#receiving-data));
only then does it show it to a phone. A node whose external flash did not
answer at boot, or failed to write an item of the ring since, takes no more:
its application takes no messages until it boots with a ring that works,
and the core refuses what is sent to the node
([receiving DATA](protocol.md#receiving-data), An application that takes
no messages). A paired phone's messages are those
with its record's tag ([pairing](#pairing)); a record with no tag written
has none.

Inbox reads the oldest of the phone's messages after the last it
confirmed, with the message ID it arrived with, as stored. The app writes
the ID of one of those messages, and the node, which looks for it among
them from the oldest on, confirms it and every one of the phone's before
it. An ID not among them is answered 0x13 and changes nothing. A
confirmation answered 0x0E ([the service](#the-service)) leaves the
phone's place where it was: the phone reads and confirms again
([mailbox](#mailbox); roadmap D168).

The node keeps a paired phone's place, the last message it confirmed, in
its record ([pairing](#pairing)), and a guest's for its link only
([public nodes](#public-nodes)).

### Settings

**Map point.** A write of 1 and a position sets the node's map point; 0
clears it ([position](protocol.md#position)).

**Clock.** The app writes the phone's time, UTC seconds since 1970, and
its UTC offset in minutes, −720 to +840, at every connection; another
offset is answered 0x13. The node keeps the offset across a reboot and
takes the time only while it has none from its GPS
([position](protocol.md#position)). A read gives the node's time (0 with none), the
offset it keeps, and the time's source: 0 none, 1 GPS, 2 the phone
(roadmap D130).

**Home.** A write of 1, the mailbox key and the phone's `sent`
([the payload](#the-payload)), later than any it gave before, makes the
node the home of the phone's person, the key kept in the phone's record;
0 forgets that key ([mailbox](#mailbox)).

- The node takes no fetch of the key whose `sent` is not later than the
  write's ([mailbox](#mailbox), The fetch; roadmap D224, D236).
- Written for a key the phone's record holds already, a home or removed
  ([pairing](#pairing)), or joining a record that holds it (next), the
  record keeps the later of its last fetch and the write's `sent`.
- A record that holds the same key and no bond then takes this phone's
  bond, name and tag, and the phone's own record is freed; the ring's
  marks stay that record's ([mailbox](#mailbox), The ring).
- Another person's key is removed only through Phones
  ([phones](#phones)) or by the owner's command ([mailbox](#mailbox), The
  owner's commands).
- A key set takes the owner's seat if it is empty
  ([the node's owner](#the-nodes-owner)).

A read says whether the node is anyone's home, whether it is this phone's
person's, and the numbers of the oldest and the newest item its ring
holds, 0 when none.

A node whose external flash does not work, as Node's `faults` says
([the service](#the-service)), has no mailbox until it boots with one: a
flash that did not answer at boot holds no ring, and a ring that failed
to write an item takes no more ([receiving](#receiving)). The node is
nobody's home, as a read says, while its records keep their keys; a
write of 1 is answered 0x80, not ready. So the app, which reads Node,
tells such a node from a home removed ([phones](#phones)): it writes no
key to it and does not tell the person their home was removed.

### The neighbour map

**Neighbours.** The node's neighbour table
([neighbour table](protocol.md#neighbour-table)), paged. The app writes a slot of the
table, 0 first; a read gives the neighbours whose entries have not
expired, live or not ([neighbour table](protocol.md#neighbour-table)), in
that slot and after it, as many as fit, 12, and the slot to write next, 0
at the table's end.
The slot read from is 0 at each connection. A neighbour keeps its slot
while it stays in the table. A read starts with the slot to write next,
the node's noise floor in dBm, signed ([busy estimate](protocol.md#busy-estimate)),
the node's own position, zero while it has none (for a sleepy node not its
address; [position](protocol.md#position)), the formats it speaks, as its heartbeat's
second byte ([packet formats](protocol.md#packet-formats)), and the bytes of each neighbour, 19, by
which the app steps. Each neighbour: its ID, its position, zero while the
node knows no position to rebuild it near
([positions on the wire](protocol.md#positions-on-the-wire)), `rssi_ema` in
tenths of a dBm, signed, the whole seconds since it was last heard, at
most 65 535, its flags, and the formats it speaks, from its last
heartbeat:

| | |
|---|---|
| bit 0 | sleepy |
| bit 1 | map point |
| bit 2 | demoted |
| bit 3 | banned ([bans](protocol.md#bans)) |
| bit 4 | this sleepy node's anchor ([relay choice](protocol.md#relay-choice)) |
| bit 5 | carried |
| bit 6 | its last heartbeat told it anchorless |
| bit 7 | it has taken a message from this node |

A neighbour that shares no format with the node the app marks on the
map, asks no status of (Ask, below), leaves out of its count of the
node's neighbours, as Status's `heard` does, and says which of the two
needs an update, the one whose newest format is lower, a newest of 0
above any: "The node needs an update." or "This neighbour needs an
update." The line is in that neighbour's details, and on the map while
any neighbour shares no format: each of the two lines that holds for
one of them, once (roadmap D295).

While the map is open the app reads Neighbours again at each notification
of Status.

A link's **quality** is the margin of its averaged RSSI over the noise
floor ([neighbour table](protocol.md#neighbour-table)): fragile below 4.1 dB; good
from 6.9 dB, a full frame through a fade of 2σ, 8 dB; fair between.

**Ask.** A write of a neighbour's ID asks that neighbour for its status
([neighbour status](protocol.md#neighbour-status)); the node responds
once it has taken it, whether or not the neighbour is live. An empty
write begins a burst ([heartbeat](protocol.md#heartbeat)); the node
responds once it has taken it. When it begins none it answers with an
ATT error: 0x83, no airtime, when its bucket cannot pay for a burst now
([duty cycle cap](protocol.md#duty-cycle-cap)), which refills within a
minute; 0x80, not ready, for any other reason, such as having no
position to send ([position](protocol.md#position)) or flushing to turn
sleepy. A burst taken is still given up if the bucket cannot pay by its
first heartbeat, a moment later. The app writes an empty one when the
person refreshes the map, and at each of these errors, and at 0x0E
([the service](#the-service)), says the node cannot look now, on 0x83
that its airtime is used up; it asks the
neighbours it shows when the person opens or refreshes the map, and one
neighbour when the person opens its details; never at other times
(retries: `bark-app/README.md`). Each answer the node
is given, to the app's ask or its own
([neighbour status](protocol.md#neighbour-status)), is Ask's value from
then on: the neighbour's ID and its status as the radio carries it,
notified to the paired phones; empty before the first since boot.

### Updates from the phone

The app stages a new firmware image on the node, which the node's loader
swaps in at its next boot (roadmap D79; `bark-fw/README.md`, "Updates").
The image is a header of 256 bytes, holding its version, length and
SHA-256, then its bytes.

1. The app writes 0 and the header to Update to begin: the node takes the
   header if it has its external flash this boot, the header's version
   is above the node's own, a signature in it verifies under a key the
   node holds (roadmap D144), and no swap is asked for already, and only
   then forgets any image staged before. A
   begin it refuses changes nothing but refused; an image staged before
   stays until it is committed, a begin is taken in its place, or it is
   left (below).
2. The app writes the image to Image in pieces, each its offset in the
   image and as many bytes as one write carries, 240 at the MTU of 247,
   without a response; the node writes each into its external flash, and
   takes a piece only at the offset where the bytes it holds end. The app
   reads Update before the first piece, and begins (step 1) unless Update
   holds its image, by its hash, and after every seven pieces (the node's
   host queues 8 ATT PDUs for a link), and goes on from the bytes held.
   Found idle or with another hash after a piece, Update tells of a
   flash that failed (below) or of another phone's begin taken in its
   place: the app stops and tells the person, and does not begin again.
3. With every byte held, the app writes 1 to commit: the node checks the
   image against the header's hashes, and every other check its console's
   commit makes, and asks the loader for the swap.
4. The app writes 2 to reboot, into the image committed; with none, into
   an image gathered over the mesh and staged, whose version Status's
   `installing` tells, as any reset swaps it in; else into the image the
   node runs, which needs no power for a swap. The
   node answers and ends the link, which ends at once or within its
   supervision timeout, at most 32 s (Bluetooth Core Vol 6 Part B
   §4.5.2), and takes no link from then until it resets. Then it closes as for an
   image gathered over the mesh, within 498.5 ms, writes what it keeps,
   ends any other phone's link within the same timeout, and resets
   ([updates over the mesh](protocol.md#updates-over-the-mesh), the install). If
   the battery falls to the low level after the answer and before the
   reset, a reboot into a swap is dropped: the node opens again, the
   image stays committed, and Update reads refused, battery, until the
   next begin, commit or reboot, as for a reboot refused at once: refused
   names the last ask's answer, not the present power.

Update's read: the state (0 idle, 1 receiving, 2 staged, 3 committed); why
the last begin, commit or reboot was refused, or 7, flash, when the flash
failed under a piece since, which forgets the image, 0 if neither; the
bytes held; the header's version and hash, zero while idle. A begin,
commit or reboot the node refuses is answered with the ATT error 0x81,
refused:

| refused | |
|---|---|
| 1, header | not a header the node reads |
| 2, version | not above the version the node runs |
| 3, busy | a swap is asked for already, or an image gathered over the mesh is being staged: reboot first |
| 4, incomplete | not every byte is held |
| 5, hash | the bytes do not hash to the header's hashes, of the image and of its block table, and are forgotten |
| 6, battery | on battery at or below the low level ([implementation notes](node.md#implementation-notes)); the image stays staged, or committed |
| 7, flash | the flash failed, and the image is forgotten; or, at a begin, the node has no external flash this boot |
| 8, signature | no signature in the header verifies under a key the node holds |

An image begun and not committed lasts across connections, so that a phone
that loses its link goes on from the bytes held (roadmap D145), while a
paired phone, which may go on with it, is linked, and for the delivery
TTL, 600 s ([nodes](protocol.md#nodes)), after the last one's link
ended. Then the node forgets it and Update reads idle. A phone that comes
back later begins again. A committed image lasts until the node resets.
An image from the phone keeps itself once the node has started
([updates over the mesh](protocol.md#updates-over-the-mesh), the install); the app
tells the person when the node still hears none 585.9 s after it came back
(roadmap D159, D164; `bark-app/README.md`, "Updating a node").

### Versions

Node's `version` and Recipient's say the link version each side speaks,
and their `oldest` the oldest version of the other side it still serves.
An app and a node serve each other when each side's version is at least
the other's oldest. When they do not, the node answers Recipient's write
with the ATT error 0x82, incompatible, and ends the link, and the app
tells the person which side to update (roadmap D177). This specification
is link version 5, and each side's oldest is its own version (roadmap
D188, D316).

A later version may add characteristics and append fields to the values
the node writes: Node, Status, Given back, Clock, Home, Update, Ask, and
each neighbour of Neighbours; an app reads the fields it knows and ignores
the rest. An older node's Node ends before the fields appended since: the app
reads its versions all the same, and tells the person to update the node. The values the app writes change only with the version. A change
an older side cannot follow raises the newer side's `oldest`. A change to
what a field means takes a new service UUID.

**Changes to the table.** Besides the service, the node's attribute table
holds the GAP service, with the node's name and appearance, and the GATT
service, with Service Changed, indicate only (Vol 3 Part G §7.1), and the
database hash, readable on any link (Bluetooth Core Specification 5.1,
Vol 3 Part G §7.3). Every change to the table comes with a new link
version. The node keeps in each record the link version whose table its
phone last saw, and whether the phone has subscribed to Service Changed
(Vol 3 Part G §3.3.3.3). On a link encrypted with a bond, while the phone
is subscribed and the version it saw is not the node's, the node indicates
Service Changed over every handle, 0x0001 to 0xFFFF, and once the phone
confirms, keeps the node's version as seen. A pairing keeps the node's
version; a link without a bond is told nothing (roadmap D142).

### Public nodes

A node is public, serving guests as well as its paired phones, unless made
private. Any paired phone writes 0 to Public to make the node private and
1 to make it public; a read gives 1 for public. The setting is the node's,
kept across reboots and pairings; a node nobody has paired with is public
(roadmap D150).

A paired phone writes 2 to **unpair**: the node forgets that phone's bond,
in flash too, and keeps its record's home, if any ([pairing](#pairing)).
The node answers the write, then ends the link. No code is asked. With the
last bond gone the node is one nobody has paired with. The app removes the
phone's own copy of the bond once the node has answered; where the phone
does not let it, the person does. A link the phone encrypts with that copy
the node ends, as for a removed phone ([pairing](#pairing)).

On a public node:

- *The advertisement* holds, in place of the service's UUID, the public
  node's, `28bc1001-a1b8-4893-9537-2ee3559d7644`, which no attribute has.
  The scan response is the same.
- *Node, Status, Send, Inbox, Given back, Notices and Recipient* take
  any link, encrypted or not, and so do the subscriptions to Status, Given
  back and Notices. Map point, Clock, Home, Neighbours, Update, Image, Public, Ask and
  Phones stay the paired phones'.
- *Its one link more is a guest's* ([pairing](#pairing)); the node keeps
  nothing of a guest beyond its link but the guests' Given back values
  and their list of notices ([sending](#sending), Given back, Notices). A guest connects, writes its
  recipient tag at the node to Recipient, sends what it has, reads what
  waits for it, and leaves. Its link ends 30 s after it began, as any
  link not paired ([pairing](#pairing), Links); a phone that is not
  paired and writes Recipient while another guest's link is up is closed
  at once. Made private, the node closes the guest's link.
- *A guest's messages* are those in the ring with its tag, whatever their
  marks say ([mailbox](#mailbox), The ring), a record's tag or not. It
  reads and confirms them as a paired phone does
  ([receiving](#receiving)), but its confirmation moves only its place on
  its link: it clears no bit and changes no record. As its link begins,
  its place is before the oldest message the ring holds. Its app keeps,
  for each node, the ID of the last message it kept from it, as soon as it
  keeps it, and writes that ID first: found, the guest reads on from
  there; answered 0x13, it reads from the oldest.

**The guests' bits.** A guest's phone is seldom linked, and learns that
something came for it from the node's second advertisement. A public
node keeps 64 bits, one for each recipient tag modulo 64. A bit goes
up when:

- the ring has written an item with a tag of that bit
  ([receiving](#receiving)), whoever's the tag is;
- the guests' list takes an entry for a message a guest of that bit sent
  ([sending](#sending), Notices);
- a message a guest of that bit sent is given back, busy or for no
  neighbour ([sending](#sending), Given back).

It comes down 60 s after the last of these; nothing else lowers it, and
a reboot clears all. While a bit
is up and the node, public, advertises
([finding the node](#finding-the-node)), it sends, at the same interval
and from the same address, a second advertisement, a legacy one, not
connectable and not scannable (ADV_NONCONN_IND, Vol 6 Part B §2.3.1.3):

| | |
|---|---|
| Service Data, 128-bit UUID (AD type 0x21) | the public node's UUID, least significant byte first as in the UUID list, then the 64 bits in 8 bytes: with b = t mod 64, the bit of tag t is bit b mod 8, counted from the least significant, of byte b / 8, counted from 0 after the UUID. Tag 0x25 alone: `00 00 00 00 20 00 00 00` |

With no bit up it is not sent, and a phone that does not know it finds
and uses the node as before. A guest's app has its phone report that
advertisement from the node it uses as a guest, with the bit of its tag
there set, and then links to the node and reads what waits, its mail,
Given back and Notices, unless it began a link there for a report within the last
30 s, whatever came of that link; the phone matches the bit
itself, so that the app runs only for its own bit. Two guests in 64
share a bit, and a guest shares one with a paired person whose tag falls
on it: such a guest links for what came for the other and finds nothing
of its own.
60 s is a choice, to be longer than a sleeping phone's longest gap
between two scans, as measured (`docs/guest-signal-2026-12-19.md`); a
phone that misses the bit reads what waits at its next link, which its
app makes at least every ten minutes (`bark-app/README.md`). The bits tell anyone
listening that something came just now for one of the tags that share a
bit, and nothing of what or from whom (roadmap D318).

### Phones

Any paired phone reads the node's records ([pairing](#pairing)) and
removes one without that record's phone. The app writes 0 and a slot, 0
first; a read gives the records in that slot and after it, as many whole
ones as fit, and the slot to write next, 0 after the last. The slot read
from is 0 at each connection. The app reads Status after the last page,
and reads every page again if `phones` moved since before the first. Each
record: its number, its flags, the day its person was last seen
([pairing](#pairing)), counted from 1 on 2026-01-01 UTC
([the payload](#the-payload)), 0 when the node had no time on any of those
days, the person's recipient tag at the node, and their name, by its
length byte. The node writes a record again when its day changes, at most
once a day.

| flags | |
|---|---|
| bit 0 | paired: it holds a bond |
| bit 1 | home: it holds a mailbox key, not removed ([pairing](#pairing)) |
| bit 2 | its phone is linked now |
| bit 3 | it is the reading phone's |
| bit 4 | its tag is known; else the tag is 0 |
| bit 5 | its key is the owner's ([the node's owner](#the-nodes-owner)) |

**Removing, and making an owner.** The app writes 1, and the node draws a
fresh six-digit code on its screen at once
([screen and buttons](node.md#screen-and-buttons)). Then the app writes 2, the
record's number, what (1 the bond, 2 the home, 3 both, 4 make the record's
key the owner's; [the node's owner](#the-nodes-owner)), and the code, as a
number.

| | |
|---|---|
| taken | within 30 s of drawing the code (the Security Manager's timeout, Vol 3 Part H §3.4) and with that code: the node forgets the bond, in flash too, ending its link if it has one, or marks the home removed ([pairing](#pairing)), or both, and frees the record if it then holds neither; or it moves the owner's mark |
| another code, or after the 30 s | ATT error 0x81, refused; the code is forgotten |
| a number no record has, or a part the record does not hold (a home to make the owner's among them) | 0x13; the code stays |

A removed bond's phone learns of it as the removed phone does
([pairing](#pairing)); a removed home's person at their phone's next link
to the node, from Home, or at their next fetch from elsewhere
([mailbox](#mailbox), The answer). The last bond removed leaves the node
one nobody has paired with ([public nodes](#public-nodes)).

### The node's owner

One person at a node may be its **owner**, who keeps the list of the
people whose home it is by commands on their fetches
([mailbox](#mailbox), The owner's commands). The node knows the owner by
their mailbox key: every record that holds that key is the owner's, and no
other is ([pairing](#pairing)).

- The seat is empty while no record holds the mark. A Home write of a key
  then takes it ([settings](#settings)), also from a phone whose record
  held that key already.
- At the node, a paired phone moves the mark to another record's key by
  the code the screen shows ([phones](#phones)); that record must hold a
  home. The owner before stays homed, without the mark.
- A record freed, or its home removed, in any way, takes the mark with it
  when no other record holds the key as a home.

The mark is a flag in the record, in flash. If it is found on two keys,
the node keeps it on the key of the first record, by place, that has it.

### The payload

The app owns it; this is its layout (roadmap D123 to D127, D150;
`docs/app-layer-2026-11-05.md`). The codec and the test vectors are
`bark-app-layer`.

*Keys.* A person's **identity** is an X25519 public key. Every key comes
from a 128-bit random seed, backed up as 12 words: the seed and the first
4 bits of its SHA-256, 11 bits a word, from a fixed list of 2048
(`bark-app-layer/src/words.txt`). All cryptography is libsodium's:

| | |
|---|---|
| master key | `crypto_generichash(seed, 32)` |
| identity key pair | `crypto_box_seed_keypair` of `crypto_kdf_derive_from_key(master, 1, "bark-key")` |
| mailbox key | `crypto_kdf_derive_from_key(master, 2, "bark-mbx")` |

No signatures; keys do not change.

*Forms.* A payload's first byte is its format: the version, 3, in the high
four bits, the form in the low four. Its second is the recipient tag
(below), in every version. A receiver drops a payload of a version or form
it does not know. A sender writes each payload in a version its receiver
is known to read: to a contact, at most the newest their card says (*the
card*, below); to the home, at most the newest its summaries say
([mailbox](#mailbox), The answer); before either is known, the oldest
version it writes. Version 3 is the only one, which the app and the home's
mailbox write and read. The app does not write to a contact whose card
says an older version, and says so in the conversation, until a card of
theirs says 3 or newer. It fetches from its home whatever version the last summary
said, and drops a summary it cannot read as any payload it cannot read
(roadmap D238, D316).

Version 15 and form 15 are reserved to say that the number follows in a
byte of its own; nothing writes them, and a receiver drops them as
unknown. The same holds for a card's or a summary's newest version of 15.

| form | to | after the format byte and the recipient tag | over the plaintext |
|---|---|---|---|
| 0, boxed | a contact | `siv` (16), ciphertext, under the pair's keys (below) | 18 |
| 1, introduction | someone who may not know the sender | `crypto_box_seal` output (ephemeral key 32, tag 16, ciphertext) | 50 |
| 2, fetch | the person's home node | `siv` (16), ciphertext, under the mailbox key's keys, bound to the home node's ID (below) | 18 |
| 3, summary | the person's current address, from their home node | `crypto_secretbox_easy` output under the reply key ([mailbox](#mailbox)) of the round's items (1), the record's other items still marked (2), flags (1) and what a command did (0 to 202); the nonce is not sent | 22 to 224 in all |
| 4, boxed item | the same | the place (1), the check (4), then a kept boxed payload after its format byte and recipient tag, under the reply key's stream | 5 over the item |
| 5, introduction item | the same | the same, for a kept introduction | 5 over the item |

Forms 2 to 5 are the [mailbox](#mailbox)'s. The app writes at most
224 − 5 = 219 bytes.

*One value as nonce and proof.* Forms 0 and 2 carry one 16-byte value,
`siv`, in place of a random nonce and a tag (roadmap D221, D224).

| | |
|---|---|
| shared key | boxed: `crypto_box_beforenm` of the two identities; fetch: the mailbox key |
| MAC key | `crypto_kdf_derive_from_key(shared, 1, "bark-mac")` |
| encryption key | `crypto_kdf_derive_from_key(shared, 2, "bark-enc")` |
| `siv` | `crypto_generichash` to 16 bytes, keyed with the MAC key, of the format byte, for a fetch the home node's ID (6), and the plaintext |
| ciphertext | `crypto_secretbox_detached` of the plaintext under the encryption key with `siv` and 8 zero bytes as the nonce, its tag dropped: the plaintext XORed with XSalsa20's keystream from its 33rd byte |

The receiver runs the same call over the ciphertext, computes `siv` again
over the same bytes, a fetch's with its own node ID, compares the two in
constant time, and neither keeps nor acts on the plaintext unless they
match. The recipient tag is not hashed. The home's ID is not sent.

*Recipient tag.* The first byte of `crypto_generichash` of the
destination's node ID to 16 bytes, keyed with the recipient's identity; in
the clear. A boxed payload or an introduction carries its recipient's tag
at the node it is sent to, a fetch the requester's at its home node, and a
reply the one the fetch asks for. A node keeps a payload in its ring for
the phone whose tag it carries ([receiving](#receiving),
[public nodes](#public-nodes)); every app ignores it. A phone keeps a
payload handed to it that it cannot open, the newest 1 024, as many items
as a home's ring holds, and tries each again when it takes a card new to
it; one that then opens is not a new arrival, and the test of a payload
taken already (below) is not made of it.

A boxed payload names no sender: the receiver tries the keys of each
contact until one opens it. An introduction carries the sender's card; its
sender is shown as unverified until a boxed payload from that identity
opens. A sender uses introductions until a payload from the receiver, of
either form, has opened at the sender. An introduction naming an identity
the receiver has verified adds only its texts, shown as an introduction's:
its card and its address change nothing. Payloads are not padded.

*Plaintext.* Forms 0 and 1 hold a header, then records:

| field | bytes | |
|---|---|---|
| flags | 1 | bit 0: an address follows; bit 1: the sender's identity is the greater of the two, byte by byte; bits 2 to 4: the attempt, `(flags >> 2) & 7`, 0 to 7, 0 when first sent; the others zero |
| sent | 4 | the sender's clock, seconds since 2026-01-01 00:00 UTC, on each phone later than any it sent before, but for a text sent again (below) |
| address | 0 or 13 | the address of the node the sender writes from |

| record | bytes | |
|---|---|---|
| text | 1 + rest | type 1, UTF-8, or 2, windows-1251 when that page holds the whole text; runs to the end, so it comes last |
| text part | 1 + 1 + rest | type 5, UTF-8, or 6, windows-1251 when that page holds the whole part; then the part's number less one in the high four bits and the count of parts less one in the low four, the count 2 to 16; runs to the end, so it comes last |
| reaction | 1 + 4 + rest | type 3, the `sent` of the text it answers, then one emoji in UTF-8: one extended grapheme cluster of at most 35 bytes, the longest in Unicode 17.0's emoji list; runs to the end, so it comes last |
| card | 1 + 1 + 38 to 100 | type 4, the card's length, then the card |
| home | 1 + 13 + 32 | type 7, a home node's address, then the mailbox key its owner had it take for the receiver ([mailbox](#mailbox), The owner's commands), with which the receiver may make it their home |

- A receiver drops a message whose bit 1 is not what the two identities
  say, and one it has taken already: a mailbox item may come twice
  ([mailbox](#mailbox), What came). It knows a payload by its first 8
  bytes of `crypto_generichash` over what follows its format byte and
  recipient tag, which a reply carries as is, and keeps these 8 bytes of
  every payload it takes, for good (roadmap D296). Two phones of one
  identity that send the same content in the same second make the same
  bytes, and one copy is dropped, which loses nothing.
- A receiver shows a text or part once: a later one with the same sender,
  `sent`, part's number and count and words as a text it holds, whatever
  its attempt, is taken and neither shown nor told of, and is not new to
  the app ([mailbox](#mailbox), When the app fetches).
- The address is that of the node the sender's phone is connected to or
  was last; included until the contact has answered a message that carried
  it and whenever it changes. A receiver takes an address only from a
  message whose `sent` is newer than any it has heard from that sender.
- The app makes no message by itself but its fetches
  ([mailbox](#mailbox), When the app fetches): a reaction is sent by the person's
  choice, and a text the node's first hop took is sent again only when the
  person says so (roadmap D126). One given back busy or for no neighbour
  never left the node, and the app offers it again ([sending](#sending)).
- **Sent again.** A text given back for no way, or marked "Recipient not
  found", is sent again on the person's word ([sending](#sending),
  Given back, Notices). The app offers it while the highest attempt
  among the parts is below 7. Send again sends texts alone.
  - *What goes.* Those of its parts not known to have reached the node
    they are addressed to, each with the same words and `sent`, and
    one attempt above the highest among the text's parts, so that the
    parts of one resend share it. They are sealed in the form the contact
    takes now, and go to where a new text would go.
  - *The address.* A part sent again carries the address by the rule
    above where its words leave the 13 bytes free, as all but a full part
    of a long text do. It never counts as having told the address, as
    its `sent` is old; the next message carries it.
  - *A first message* carries the card as it is now, which may have
    grown since the words were measured against it: by the node it
    names, whenever a person with a home wrote at home and sends again
    away from it, or by a name or a home changed. One that no longer
    holds its words and the card carries no address, and its card less
    the node it names, only where the card has a home, so that the card
    always holds an address. One that still does not fit is not sent
    again: the app says that the card has changed and that the text no
    longer fits with it. The words are never cut, as a receiver knows a
    text sent again by them (roadmap D319).
- A reaction names the text by its first part's `sent`; the newest by its
  message's `sent` stands. A reader drops a message whose reaction is no
  character, more than one, or longer than the bound (roadmap D185, D187).

*Long texts.* A text longer than one message holds is split into parts,
each a message with its own `sent`. The parts take consecutive `sent`: a
part's `sent` less its number and one is the first part's, which names the
text. A part holds 219 − 18 − 5 − 2 = 194 bytes of text in a box without
an address; 16 parts hold 3 104 bytes (roadmap D137, D221, D222, D296).

*The card*, shown as a QR code, 38 to 100 bytes:

| field | bytes | |
|---|---|---|
| version | 1 | 3 |
| flags | 1 | bit 0: a home address follows; bit 1: the node's address follows; bits 2, 3 zero; high four bits: the newest payload version the person's app reads |
| identity | 32 | |
| home time | 4 | when the home was set or cleared, as `sent` |
| home address | 0 or 13 | |
| node address, time | 0 or 13 + 4 | the node the phone is linked to, or was last, when the card is made or shown, unless it is the home; then when the phone was last linked to it, as `sent`: now, to the minute, while linked, else when the link ended; none while that node's Status has bit 5 clear, as it has no address ([the service](#the-service), Status) |
| name | 0 to 32 | display name, UTF-8 |

As text: `BARK:` and the bytes in base32 (RFC 4648) without padding. A
card with a later time, or the same time, replaces a contact's card; the
person sends their card to their contacts when it changes. Without a home,
the node on the card keeps the person's mail in its ring, by their
recipient tag; the card says that node is **temporary** (roadmap D162).

A message has no ID field: the network identifies it by a hash of its
destination and payload ([packet formats](protocol.md#packet-formats)). The app must
make every payload unique ([message records](protocol.md#message-records)): `sent`
and a text's attempt, which `siv` hashes, the introduction's ephemeral
key, and a reply's round and place do that.

## Mailbox

A person may set a node as their **home**, from the app over the phone
link; the app then puts its address on the person's card. Each person
paired with a node may make it their home, each with their own key
([pairing](#pairing), [settings](#settings)), and its owner adds people
with no phone at it (The owner's commands, below). It must be a fixed
relay ([nodes](protocol.md#nodes)). The app gives it the mailbox key and nothing
else, by Home ([settings](#settings); `bark-link` `home`; roadmap D128;
`docs/app-layer-2026-11-05.md`, "The mailbox"). The mailbox is an
application on the node, using only the core's application interface
(`core-interface.md`, Application).

**The ring.** A node, a home or not, keeps every payload delivered to its
node ID, except a fetch, in a ring of slots in flash, numbered from 1, and
erases the oldest page when the ring is full; an item leaves the ring only
so ([receiving](#receiving)). The board's ring holds 1024 items (roadmap
D139). A slot's mark is a byte, a bit for each of the node's eight records
([pairing](#pairing)): a bit set says the item is that record's and not
yet known to have reached it.

| | |
|---|---|
| an item a reply can carry: a boxed payload or an introduction of at most 219 bytes ([the payload](#the-payload)) | written with the bits of the records whose tag it carries set, the rest clear |
| any other item | every bit clear: read at the node through Inbox; no fetch counts or sends it |
| a bit is cleared, without an erase | when a fetch confirms the item's reply (What came, below), and when the record's phone confirms it, or a later one of its messages, through Inbox |
| a record's bit in the marks of the items up to the newest when the record was made | counts for nothing; its phone still reads those with its tag ([receiving](#receiving)) |

**The fetch** is a form 2 payload to the home address whose plaintext is
`sent` (4), the requester's current address (13), its recipient tag at
that address's node (1) and what came of an earlier round (8, What came,
below), and may end in a command (The owner's commands, below): 26 to 92
bytes, a payload of 44 to 110. The node takes it only if it opens under one of
its records' mailbox keys and its own node ID, and its `sent` is later
than the last fetch's that record took, which the node keeps for each; the
record's items are those with its tag. The node has that `sent` on flash
before it hands the round's first reply to the core (roadmap D224).

**The answer.** The node answers a fetch with a **round** of replies to
the fetch's address, one at a time through its send slot: first a
summary; then one reply for each of the newest 32 of the record's items
whose bit is set, newest first; then, until the round ends or its 32
places are used, one for each item written with the record's bit set, as
it is written. An item's **place** is its rank in the round, 1 to 32.
With each record's round the node keeps, in RAM, the number of the item
at each place. New mail so reaches the person within seconds, where
their last fetch said they are (roadmap D315).

- The summary: how many items the round carries, and how
  many more of the record's items have their bit set, both as the fetch
  was taken; an item sent on later is in neither. Its
  flags: bit 0, the record's key is the owner's
  ([the node's owner](#the-nodes-owner)) once any command of the fetch has
  run; high four bits, the newest payload version the home reads
  ([the payload](#the-payload)); the others zero. A command's outcome
  follows them.
- A fetch taken counts as its person seen ([pairing](#pairing)).
- A record has one round at a time, which a later fetch of its own ends;
  the rounds of several records run at once, their replies handed to the
  send slot in turn. An item written while its record has no round, or
  once its round's places are used, waits for the next fetch.
- A reply given back to the mailbox as busy or for no neighbour goes
  again; one given back for no way does not.
- A reply that the node owning the person's address
  ([owner](protocol.md#owner)) drops after the delivery TTL
  ([delivery queue](protocol.md#delivery-queue)) comes again in a later
  round: after the app's 10 minutes for a place not come, or at worst
  after 6 hours when it was the round's last (When the app fetches,
  below).

A fetch taken under a removed key ([pairing](#pairing)) is answered by its
summary alone: no item, none remaining, the owner's bit clear, outcome 5,
removed (The owner's commands, below); a command in it does not run, and
nothing is sent on in its round. Its `sent` is kept as any fetch's.

Every reply carries the fetch's recipient tag and is under the record's
**reply key**, `crypto_kdf_derive_from_key(mailbox key, 3, "bark-rpl")`,
with the nonce: the fetch's `sent` (4), the reply's place (1), 19 zero
bytes (roadmap D222).

| | |
|---|---|
| summary | form 3, place 0, sealed with its tag |
| item | place: its rank in the round, 1 to 32, in the clear. Form 4 for a boxed payload, 5 for an introduction; then the place; then the reply's **check**, the first 4 bytes of the tag `crypto_secretbox_detached` makes; then the item without its format byte and recipient tag, encrypted by that call ([the payload](#the-payload)) under the reply key and the reply's nonce |

The requester takes as the reply's round the one of its latest rounds
under which the check holds; a reply whose check holds under none it
keeps is dropped, not kept as a payload that does not open, and its item
comes again in a later round (What came, below). It rebuilds the item, its format byte from
the reply's form and the reply's recipient tag, and opens it as any
boxed payload or introduction, which keeps its own check. The item's
number is not sent.

A batch of 32 and its summary are the 33 full frames a full bucket sends
with the reply reserve left ([send queue](protocol.md#send-queue)).

**What came.** A fetch names one round of its record's, by that round's
`sent` (4), and the places of it whose replies came, place p in bit p − 1
(4); `sent` 0 names none. When the node takes a fetch that names the
last fetch its record took, while that round is not forgotten (below),
it clears the bits of the items whose numbers it keeps at the places the
fetch names (The answer, above). Then it runs the
fetch's command (below) and counts the new round. An item whose reply
did not come, given back for no way or lost on its way, keeps its bit
and goes in a later round; one given back for no way every time goes in
every round until the ring erases it (roadmap D296). The node writes the
cleared bits to flash after the index, as its writer has room beside an
arrival's; a confirmation through Inbox ([receiving](#receiving)) waits
behind them, at most one program of a byte for each slot of the ring,
1 024 × 3 ms = 3.1 s (ZD25WQ16B datasheet, page program), within the
30 s of an ATT transaction (Bluetooth Core Vol 3 Part F §3.3.3).

A round also ends, and is **forgotten**, its numbers dropped so that
nothing of it is confirmed or sent on and what it carried goes again: at
a reboot, an install of an update over the mesh among them
([updates over the mesh](protocol.md#updates-over-the-mesh)); when a
phone links to the node whose record holds the record's key, as the
person is then there and reads their mail through Inbox
([receiving](#receiving)); at a change to the record's key, its removal
among them ([pairing](#pairing)), to its tag, or to its last fetch but
by a fetch. A round forgotten before its summary was first sealed still
sends it, under the key the fetch opened under: no item, and as remaining every item
the round would have carried and the others counted, as the fetch was
taken. The ring's erasing of its oldest
page forgets nothing: a place whose item it erased confirms nothing, and
an item it erased before its reply went leaves its place empty. Two
phones of one person fetch under one record ([pairing](#pairing)), with
the cost When the app fetches (below) states.

The requester's next fetch to a home names the newest of its rounds at
that home under which a reply's check held, with the places of the items
whose check held under it and which it has taken: stored, kept unopened
([the payload](#the-payload), Recipient tag), or dropped by a rule of
the payload, as one taken already. With none it names `sent`
0 and no place: at its first fetch, and once it has lost what it kept,
as a phone restored from an identity file has. An item may so come
twice, and the app takes a payload once ([the payload](#the-payload)).

**When the app fetches.** Linked to its home, the app fetches nothing:
it reads the mail there through Inbox ([receiving](#receiving)).
Elsewhere it fetches by itself, and the person may also fetch at once
(Check now). The phone uses the node it is linked to or, as a guest, the
public node it last linked to as a guest ([public nodes](#public-nodes)), and is
**in reach** while that node has an address and a live neighbour, as
Status shows: bit 5, and `heard` above 0 ([the service](#the-service)).

Where the phone's mail should go is the address of the node it uses
([addresses](protocol.md#addresses)). It **differs** from another address
when its node ID does; for a sleepy node, also when its position does,
which is its anchor's or its own at a far fix; for a relay, when its
position has moved more than 200 m, the carried radius less the
allowance. A message to the old position still reaches a relay within
that: the relay that owns the position stands within the 50 m allowance
of it and hands the message to the addressed node, a live neighbour
([owner](protocol.md#owner)), at most 200 + 50 = 250 m away, 50 m within
the 300 m at which a relay hears a node indoors
([physical layer](protocol.md#physical-layer); [position](protocol.md#position),
Allowance and carried radius).

The **live round** is the newest under which a reply has come; the app
keeps it and its latest fetch's round. The app fetches when any of these
holds:

| | the app fetches when |
|---|---|
| settled | where its mail should go has not changed for 10 minutes and differs from the address its latest fetch named, the phone in reach; with no fetch sent, or after a link to its home, which ends the home's round, every address differs |
| back | the phone is in reach again after 10 minutes or more in which the node it used had no address or no live neighbour, or it used no node and found none to use |
| started | the app starts, the phone in reach, and its latest fetch is 10 minutes old or more, by its `sent` |
| a missing place | a place of the live round has not yet come, 10 minutes after a higher place came or after a summary whose count includes it |
| a round nearly used | 24 of the live round's places have come, once any of its items was new to the app |
| silence | nothing has come from the home for 6 hours |

- *Settled.* The person has stopped somewhere: the mail at home comes
  there, and what arrives next follows. While the person moves, from relay to relay, the app fetches nothing:
  a fetch would name an address about to be left. A node that keeps
  changing between relays without resting 10 minutes at one fetches by
  this rule only when it does rest. 10 minutes is a choice: fetching
  after 1 minute read one point more of the mail for 4 more fetches a
  day (`docs/mail-by-itself-2026-12-17.md`).
- *Back.* What was sent on meanwhile may have waited longer than the
  delivery TTL, 600 s, the longest the network keeps a message it holds
  for a node ([delivery queue](protocol.md#delivery-queue)). Time apart
  from a node that stayed in the mesh does not count, as that node kept
  what was sent on. The app sees Status only while linked: linking again
  after time apart, it cannot tell whether the node was out of reach
  meanwhile, and counts none.
- *Started.* The app knows nothing of the time it did not run.
- *A missing place.* Its reply is most likely lost, as a round's replies
  go one after another; the home sends it again only in a later round.
  10 minutes is a choice: a reply may take longer (below), and one that
  comes later still opens under the round kept.
- *A round nearly used.* The app learns that a place is used only when
  its reply comes, so a count below 32 lets any of the last eight call
  for the next fetch, where waiting for the 32nd would hang on one lost
  reply. 24 is a choice; its cost is that the items still on their way
  are sent again in the next round. A round that only repeats what the
  app has calls for no fetch.
- *Silence.* What no other rule sees: a home that rebooted, as at every
  install of an update over the mesh, which ends its rounds, so that
  mail for people away waits for their next fetch; and a lost item that
  nothing followed. A choice, costing at most 4 fetches a day.

A fetch with no reply 10 minutes after its node took it, the phone in
reach, is followed by a new fetch, with a new `sent`; each later one 20,
40, then 60 minutes after the one before, and every hour from then on.
Only a reply to the latest fetch starts this count again; a fetch made
for another reason does not. The first wait is what was measured, and a
choice: the way there and back may take up to
2 × 256 × 3.15 s + 300 s = 1 913 s, 32 minutes, by the hop count's bound,
each hand-over's attempts and a sleepy requester's beat
([hop count](protocol.md#hop-count), [bounds](protocol.md#bounds),
[retry wait](protocol.md#retry-wait), [beats](protocol.md#beats)), so a
retry may overtake an answer on its way; it then costs a new round,
which carries the items not yet confirmed again. The app tells the person
that their home did not answer once 32 minutes have passed since the
first fetch of an unanswered run.

The app holds at most one fetch its node has not taken; a reason to
fetch meanwhile is ignored. These rules run only while the app's
process runs: where the phone has stopped the app, the mail waits at the
home until the app next runs.

A person who reads at their home as a guest, as after a restore or an
unpairing, holds no record's link there, so their round does not end:
what is sent on meanwhile goes to the address they left and comes again
in a later round. Two phones of one person fetch under one record
([pairing](#pairing)): while both are away, each fetch ends the other's
round and names a round that is not the record's last, so nothing is
confirmed and each round carries the same items again. A round that only
repeats what a phone has calls for no fetch, so each phone may fetch as
often as once in 10 minutes, by a missing place, while both are away.
The manual asks that an identity be used on one phone at a time.

**Where a text goes.** The app sends a text, as a reaction, a card and
everything else a person sends a contact, to the address its contact
was last known at while that is under a minute old: the address of their
newest message or card that carries one, aged from the newest of their
messages and cards, so that a message without an address keeps the
address and renews it. A message counts from its `sent`, or from its
arrival if that is earlier, so that mail fetched late does not pass for
fresh; a card from the time it gives for its node; both on the receiving
phone's clock. Older, the text goes to the home the contact's card
names; with no home, to that address however old; with neither, the
contact cannot be written to until they write. In a minute a person on foot, at a
brisk 1.5 m/s, moves about 90 m, within the ≈750 m a relay hears a
handheld in the street ([physical layer](protocol.md#physical-layer)).
Later the home is the surer way: it sends the text on to where its
person last fetched from within seconds, at the cost of the text's way
to the home, then its way from it, and the fetches that told the home
where to send it ([capacity and sizing](protocol.md#capacity-and-sizing);
roadmap D132, D315).

**The owner's commands.** A fetch's plaintext may end in one command, its
first byte saying which. A fetch whose command the node does not read
opens as no fetch.

| command | after its first byte | |
|---|---|---|
| 1, add | key (32), tag (1), name (0–32) | a record for a person with no phone at the node: a mailbox key, their recipient tag at the node, which the owner makes from their card, and their name as the card has it; a home, and no bond. Its last fetch is this fetch's `sent`. A record that holds the key removed is a home again instead, with this tag and name, keeping the later of its last fetch and this `sent` |
| 2, remove | number (2) | the home of the record of that number is removed ([pairing](#pairing)); a bond it holds stays |
| 3, list | | every record |
| 4, hand over | number (2) | the key of the record of that number, which holds a home, is the owner's; the owner before stays homed |
| 5, leave | | the node forgets the sender's key, in every record that holds it, freeing those with no bond |

All but leave are the owner's alone. The node runs the command as it takes
the fetch, has the records on flash before it hands the summary over, and
says in the summary, after its flags, what the command did, in a byte:

| outcome | |
|---|---|
| 0, ok | done; for a list, the records follow |
| 1, not allowed | the sender's key is not the owner's; nothing changed |
| 2, full | an add, and no record is free ([pairing](#pairing)) |
| 3, already there | an add of a key a record holds as a home; nothing changed |
| 4, no such home | no record of that number holds a home |
| 5, removed | the sender's home here was removed; nothing else was done (The answer, above) |

A list gives each record as a Phones read does ([phones](#phones)), its
flags' bit 3 marking the sender's own, in 224 − 22 − 1 = 201 bytes: when
the names do not all fit, each is cut, at a character's end, to the most
bytes at which all do.

- The app gives each person it adds a new random key, which reaches them
  from the owner (the home record, [the payload](#the-payload)).
- A record added takes no fetch of its key whose `sent` is not later than
  the add's ([settings](#settings)). Its day is the day it is made, and
  its tag gives it the items with that tag (The ring, above). If the
  person later pairs at the node and sets Home with their key, that record
  takes their phone's bond ([settings](#settings)).
- The rest of the round is an ordinary fetch's.
- A command that takes the sender's own key, a leave or the owner's
  removal of the home of their own record, forgets its round before the
  summary goes, which then goes alone (What came, above), its owner's bit
  clear.

## The phone link's sources

- Bluetooth Core Specification 5.0 (Bluetooth SIG, 2016): the ATT MTU,
  writes, reads and errors (Vol 3 Part F), the L2CAP header (Vol 3
  Part A), UUIDs (Vol 3 Part B), advertising, the link-layer packet and
  its timing (Vol 6 Part B), attribute caching and Service Changed
  (Vol 3 Part G).
- Android API reference, `BluetoothGatt.requestConnectionPriority`: the
  connection interval of `CONNECTION_PRIORITY_HIGH`, 11.25 to 15 ms, and
  of `CONNECTION_PRIORITY_BALANCED`, 30 to 50 ms.
- Nordic SoftDevice Controller, `sdc_hci_vs.h`: a connection event of
  7.5 ms by default.
- Bluetooth Core Specification 5.1 (Bluetooth SIG, 2019): the database
  hash (Vol 3 Part G §7.3).
- libsodium documentation: "Public-key authenticated encryption"
  (`crypto_box`, `crypto_box_beforenm`), "Sealed boxes", "Secret-key
  authenticated encryption" (`crypto_secretbox`, its detached mode),
  "Key derivation" (`crypto_kdf`) and "Generic hashing"
  (`crypto_generichash`).
- RFC 4648, "The Base16, Base32, and Base64 Data Encodings": base32.
- Apple, Accessory Design Guidelines for Apple Devices, "Advertising
  Interval", and Technical Q&A QA1931: the advertising intervals an
  iPhone finds quickly.
- FIPS 180-4, Secure Hash Standard: SHA-256, the backup's checksum.
