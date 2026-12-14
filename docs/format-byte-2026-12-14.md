# The formats a node speaks, in the heartbeat's byte (2026-12-14)

Roadmap D295, cleared 2026-12-14 in this form. The change is to the
specification only; nothing is built yet.

## What goes wrong today

Spec "Packet formats": a heartbeat's second byte is the newest format its
sender speaks, and a node speaks every format from 1 to its newest. No
format can ever be dropped, and every node carries every format's rules
for good (`docs/compatibility-2026-11-22.md`, "The radio has no floor").

## The list

| | how it is | how it will be |
|---|---|---|
| 1 | a heartbeat's second byte: the newest format its sender speaks | the low five bits its newest of formats 1 to 31, 0 if none of them; the high three how many formats just below it it also speaks, 0 to 7, a count reaching below 1 read as down to 1; a piece's byte the same. Today's byte, 1, reads newest 1 and none older, so no byte on the air changes |
| 2 | a node speaks 1 to its newest | its newest and the older ones its byte counts; a format after 31 is told in a field appended by the format that brings it |
| 3 | a byte that names a format not spoken: not considered | never a cause to reject a heartbeat or a piece; a DATA, ACK, ask or status in a format not spoken is rejected, as now |
| 4 | the format used: the lower of the two newest | the newest both speak; an ask the newest shared, a status its ask's |
| 5 | "live": not defined, read as not expired | "Neighbour table", Live: not expired and sharing a format. A neighbour that shares none stays in the table, its heartbeats count, but it is no next hop and no anchor and is asked nothing |
| 6 | "Relay choice", "Sleepy nodes alone": any fixed relay heard | only relays the sleepy node shares a format with; an anchor heard with formats it shares none of is left, as one turned carried or sleepy |
| 7 | "Answers": an anchorless beat from anyone answered | only from a node it shares a format with; a ping from anyone, as now |
| 8 | what every format keeps: a heartbeat's first 13 bytes, section and timing | also each role and flag, the timing's unit, the piece, the channel plan and the channel's three bits; a later format appends only after the last of these a heartbeat carries |
| 9 | "Updates over the mesh": silent on formats | the section and the piece are read in every format; the image's own form is not covered, and a node that missed the first release of a change to it catches up from a phone or over USB |
| 10 | phone link Neighbours: the live neighbours, 18 bytes each, 13 a read | every unexpired entry, 19 bytes each with its byte of formats, 12 a read; the read's header carries the node's own byte; the link's version one past main's, 3 |
| 11 | the app: nothing on formats | a neighbour that shares no format is marked on the map, asked no status, and a line says which side needs an update: en "This node needs an update." / "That node needs an update." / "Different software." (both newest 0); sv "Den här noden behöver uppdateras." / "Den noden behöver uppdateras." / "Olika programvara."; uk "Цей вузол потребує оновлення." / "Той вузол потребує оновлення." / "Різне програмне забезпечення." |
| 12 | — | not handled, stated once ("Neighbour table", Live): a message for a node that shares no format with the relay holding or owning it may wait and go stale, untold; open item O28, before any release stops speaking a format |

## Reasons

- **The byte had room.** Newest 1 with none older is the byte every node
  sends now; the air format stays 1 (`AGENTS.md`, D208). A count rather
  than the oldest itself, a window of up to eight formats.
- **No heartbeat or piece is rejected by its byte**: a node behind its
  neighbours relies on reading them to gather an update. So every value
  means something.
- **Not live, nothing more.** A neighbour that shares no format can read
  no DATA, ask or status of this node's, so it is no next hop and no
  anchor; that is the one definition every rule on live neighbours
  already reads.
- **The full form was set aside.** A form that also settled what becomes
  of a message for a node that shares no format (an owner's exception, a
  release from the delivery queue, a mark on the record, a byte for the
  parent's format, a mark in the heard table) was reviewed three times
  (branch `floor-and-fetch`, `docs/floor-and-fetch-2026-12-14.md` there),
  and each review broke the mixed-format case again. That case cannot
  arise while every node speaks format 1; its rules are better designed
  when a second format exists and its constraints are known, so it is an
  open item (O28), not a rule.

## Versions

The air format stays 1. No stored layout changes: the neighbour table,
kept across a reboot, holds the byte as heard in place of the newest,
and every byte ever stored, 1, reads the same either way. Neighbours changes, so the link's version counts one past main's,
3 (phone-link "Versions").

## Plan

1. [x] The list (above).
2. [x] The specification: `protocol.md` "Heartbeat" (Answers),
   "Neighbour table" (Live), "Hand-over" (Format), "Relay choice",
   "Sleepy nodes alone", "Updates over the mesh", "Packet formats",
   "Open items" (O28); phone-link "The service", "The neighbour map",
   "Versions"; the compatibility note's dated line; roadmap D295.
   Checked against D289, D291, D294 and D296 as landed: "After a reboot"
   takes a stored anchor, kept only if it shares a format (the section's
   first paragraph); no other text of theirs meets this one.
3. [ ] Reviews of the specification's change.
4. [ ] The code's plan: `bark-proto` `wire.rs` (the byte's two fields,
   the piece read in any format), the neighbour entry's formats and one
   test of being live, the ask's and status's format, relay choice,
   answers; `bark-link` and the firmware's Neighbours; the app's map, its
   line and translations, `bark-app/README.md`, `site/manual.html` with
   `site/sv/` and `site/uk/`; `core-interface.md` §7, which names
   `Neighbour::format`. Tests: a core built with a configurable newest
   and count tests the decode and each exclusion.
5. [ ] Agents build, each in its own checkout; reviews.
6. [ ] Simulations, then the boards and a phone.
