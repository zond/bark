# The formats a node speaks, in the heartbeat's byte (2026-12-14)

Roadmap D295, cleared 2026-12-14 in this form; built 2026-12-14 on
branch `d295-code`, not yet on boards or a phone.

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
| 5 | "live": not defined, read as not expired | "Neighbour table", Live: not expired and sharing a format, for next hop, owner, relay choice, a node's own message, asks and answers to anchorless beats. A neighbour that shares none stays in the table, its heartbeats read and timed; where a rule asks only "not expired", updates over the mesh and Neighbours, it counts |
| 5a | "share": not defined | once, "Packet formats": each speaks it |
| 6 | "Relay choice", "Sleepy nodes alone": any fixed relay heard | only relays the sleepy node shares a format with; an anchor heard with formats it shares none of is left, as one turned carried or sleepy; at a boot, a stored anchor whose kept entry shares none is not taken, the node listens as at its first choice |
| 7 | "Answers": an anchorless beat from anyone answered | only from a node it shares a format with; a ping from anyone, as now |
| 8 | what every format keeps: a heartbeat's first 13 bytes, section and timing | also the second byte as the format in every frame, the first byte's kind bits, each role and flag, the timing's unit, the piece, the channel plan and the channel's three bits; a later format appends only after the last of these a heartbeat carries. A relay behind gathers by its neighbours; a sleepy node behind takes no part, its beats unanswered and its table empty, and catches up as a relay or from a phone; a burst's pings are answered, so the app shows the neighbours and the line |
| 8a | D208's test build | a bench build that tests the rule sends 0x22, formats 2 and 1, so that it still shares format 1; not 0x02 |
| 9 | "Updates over the mesh": silent on formats | the section and the piece are read in every format; the image's own form is not covered, and a node that missed the first release of a change to it catches up from a phone or over USB |
| 10 | phone link Neighbours: the live neighbours, 18 bytes each, 13 a read | every unexpired entry, 19 bytes each with its byte of formats, 12 a read; the read's header carries the node's own byte; the link's version one past main's, 3 |
| 11 | the app: nothing on formats | a neighbour that shares no format is marked on the map, asked no status, left out of the count of neighbours, and a line says which side needs an update: en "The node needs an update." (the paired one) / "This neighbour needs an update."; sv "Noden behöver uppdateras." / "Den här grannen behöver uppdateras."; uk "Вузол потребує оновлення." / "Цей сусід потребує оновлення." Both newest 0 cannot show at this link version |
| 12 | — | not handled, stated once ("Neighbour table", Live): a message whose next hop, owner, parent or addressed node shares no format with the relay holding it, or whose formats it does not know, may wait and go stale, untold; open item O28, before any release stops speaking a format |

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
- **What O28 covers**, the cases the reviews found, none possible while
  every node speaks format 1: an owner by position wrongly claimed (A
  speaking {1}, B speaking {2} nearer within 50 m, S speaking {1, 2}
  anchored at B: A owns S's mail and cannot hand it to S's anchor); a
  return to a parent that rebooted into other formats; a delivery to a
  sleepy node known only from the heard table, which keeps no formats; an
  entry that shares no format, never preferred for eviction, holding a
  place a sharing newcomer could use; and, the other way, a newcomer that
  holds mail and shares no format evicting an entry that shares one on a
  sleepy hearer, by the table's sleepy and far steps (`GaveWay::Sleepy`,
  `GaveWay::Far`), which ask only that it holds mail.

## Versions

The air format stays 1. No stored layout changes: the neighbour table,
kept across a reboot, holds the byte as heard in place of the newest,
and every byte ever stored, 1, reads the same either way. Neighbours
changes, so the link's version counts one past main's, 3 (phone-link
"Versions").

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
3. [x] Reviewed 2026-12-14. Changed: "live" split by name from "not
   expired" wherever the text says it; the second byte and the kind bits
   added to what every format keeps; O28 widened to every holder's case;
   the bench build's 0x22; a sleepy node behind, what it sees and how it
   catches up; "share" defined once; the boot with a stored anchor that
   shares none; the app's copy and its count; an anchorless beat's
   answer qualified in "Sleepy nodes alone".
4. [x] The code's plan:
   - **`live`, by name.** On `main` `Neighbours::live()` means "not
     expired", and the update code (`relay/update.rs`: counts,
     `holder_of`, `served`, need per channel, `streams_to`), `boot.rs`,
     `heartbeat.rs` (`burst_over`, `reach_channels`), `forward.rs`
     `waited` and the firmware's Neighbours page use it. Putting the
     format test into it would silently break the update promise. So
     today's test is renamed, "not expired", and `live` is "not expired
     and shares a format"; each call site is decided by name: updates,
     the Neighbours page and `waited` stay on "not expired"; next hop,
     owner, relay choice, the node's own message, asks and the long
     answers to an anchorless neighbour take `live`.
   - `bark-proto` `wire.rs` (the byte's two fields, the piece read in any
     format), the neighbour entry's byte, the ask's and status's format,
     relay choice and the boot's stored anchor, answers; `bark-link` and
     the firmware's Neighbours; the app's map, its line and translations,
     its count of neighbours; `core-interface.md`, "The wire formats",
     which names `Neighbour::format`; `bark-app/README.md`,
     `site/manual.html` with `site/sv/` and `site/uk/`.
   - **The app's copy that would be false** for a node whose neighbours
     all share no format: `sentNoNeighbour`, the status line "the node
     hears no other", the updater's `hearsNoOne`: when Neighbours shows
     only neighbours that share no format, the app says the update line
     instead.
   - **Tests.** The node's own formats stay the constant 1; tests vary
     the neighbours' bytes. The decode of all 256 values; the shared
     format for 0x01/0x01, 0x22/0x01, 0x02/0x01 and newest 0; a heartbeat
     or piece with any byte read, a DATA, ACK, ask or status with any
     byte but 1 rejected; a neighbour sending 0x02: no next hop, not
     blocking ownership, not taken as anchor at first choice, at
     switching or as the strongest relay, left at once when the anchor's
     heartbeat says 0x02, no answer to its anchorless beat, its ping
     answered, still counted for updates and streamed to (a relay
     sending 0x02 has its offer counted), left out of `heard`; the link
     codec at 12 entries; the app's line, no ask, the count.
   - **The shape** (read 2026-12-14 against `main` at `dc3556b5`):
     - `wire.rs`: a type `Formats`, the byte as heard, with its newest,
       its oldest and `shares`; `Formats::OURS`, format 1 alone, the
       node's own. `Heartbeat::formats` in place of `format`. A piece is
       sent with `OURS` and decoded whatever its second byte; DATA, ACK,
       ask and status keep `format()`, which rejects any byte but 1. The
       DATA, the ask and the status are encoded in format 1, the newest
       shared with any neighbour this node shares one with, as it speaks
       no other.
     - `tables/neighbours.rs`: `Neighbour::formats`, kept in its byte
       as before; `Neighbour::shares`. `Neighbours::live` renamed
       `unexpired`; a new `live` is `unexpired` and `shares`;
       `ways_on` and `candidates` build on the new `live`;
       `last_way_expiry` counts only entries that share; `answer_due`
       only entries that share; `status_due` and `next_status` ask and
       answer only a live entry.
     - Call sites on `unexpired`: `relay/update.rs` throughout and the
       simulator's `update.rs`; `forward.rs` `waited`; `boot.rs`
       `relays_known`, the relays Status and the boot event count
       ("the relays it knows"); the firmware's Neighbours page.
     - Call sites on `live`: `ways_on` (next hop, owner and its
       addressed node, `accepts_send`, `send_ready_at`, `bans_end`,
       `waits_alone`, `Load`), `first_hop` (the node's own message),
       `last_way_expiry` (the own message given back), `strongest_relay`,
       `burst_over`, `reach_channels` (long beats to an anchorless
       neighbour), `neighbour_counts` (Status's `heard`),
       `highest_count_for`, `answer_due`, `status_due`; and
       `accepts_send`'s first-rotation test, a live relay among the live
       neighbours (spec "Receiving DATA"), mended after the code's review:
       it had counted `relays_known`.
     - Relay choice: `Neighbour::may_anchor`, holds mail and shares a
       format, in place of `holds_mail` wherever `anchor.rs` chooses,
       keeps or leaves (`heard_since`, `anchor_holds_mail`,
       `reconsider_anchor`, `strongest_relay`, `listen_ended`); the
       first fixed relay that ends a sleepy node's first rotation
       (`heartbeat.rs` `heard`) is one that shares; `power.rs` takes a
       stored anchor only if its kept entry, if any, shares, and else
       unpins it and boots as at a first choice.
     - `bark-link` Neighbours: `Header::formats`, `Neighbour::formats`,
       the raw byte; `HEADER` 11, `ENTRY` 19, `PER_PAGE` 12, `MAX_LEN`
       239; `VERSION` 3. The firmware fills both bytes; the CLI prints
       them and which side needs an update; its fake node sends them.
     - The app: `linkVersion` 3; `Formats` as in `wire.rs`; the page's
       and each neighbour's byte; `shares(table, n)`; the map marks
       a neighbour that shares none, its sheet says the update line and
       asks nothing, the map's banner says each line that holds once;
       `askNeighbours` skips them; the count of neighbours leaves them
       out; with neighbours heard and none sharing, `sentNoNeighbour`'s
       help, the status line and `hearsNoOne` say the update line.
5. [>] Agents build, each in its own checkout; reviews. Built 2026-12-14
   on `d295-code`, reviews to come. Every node sends 0x01, so the
   simulator's output on `review-s4-small` seeds 1 to 3 is the same, byte
   for byte, as main's, but for the wall time. The node image grows by
   712 bytes, to 591 760, still 39 blocks over the mesh.
6. [ ] Simulations, then the boards and a phone.
