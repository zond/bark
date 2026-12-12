# A sleepy node asks each anchor it takes where it is

*2026-12-12. Step 1 of "Changing the protocol" (`AGENTS.md`): the change as a list,
what is and what will be, with the plan. Step 2, the specification, is done on the
same branch, and reviewed twice (step 3, below). Nothing in the code is built. The
owner chose the change; what is left to him is under "To decide".*

## What goes wrong

A heartbeat carries a node's position in 4 bytes, the low 16 bits of its latitude and
of its longitude count (spec "Positions on the wire"). A hearer rebuilds the full
position as the one candidate within half a period of a position it reads near, on
each axis. The period is 65 536 counts: 39.1 km north-south, 24.9 km east-west at
Kyiv's 50.45° N. A node with no position of its own therefore cannot read any
position it hears; the code reads them near latitude 0, longitude 0
(`Config::node.position`'s default) and reads them again at its first place
(`Node::first_place` in `relay/motion.rs`, `Neighbours::rebuild`).

A carried node has no place after a reboot. Its record holds where it stood when it
was last fixed (`Node::to_keep` in `bark-proto/src/node/relay.rs`), but the boot
does not take it: `Motion::at_boot` (`relay/motion.rs`) gives a node stored as
carried, on a board built without a place, `Motion::Unplaced`, as roadmap D133 and
spec "Position" ("A carried node stores none") require. The reason is the bench fault
of 2026-11-06 (`docs/gps-bench-2026-11-06.md`): a carried node that booted at its
stored place, 1250 km off on one board, heartbeated that place, read every neighbour
near it, and dropped every true fix as beyond them all.

So after every reboot, the restarts of an update over the mesh among them, a carried
sleepy node:

- takes an anchor ("Relay choice", First choice) but reads the anchor's position near
  0, 0, so it has no address (`Node::address`), and its phone shows none (phone link
  "Status", bit 5);
- sends no beat: `Node::heartbeats` (`relay/heartbeat.rs`) returns false while
  `Motion::placed` is false;
- is out of everyone's reach until a fix that passes the checks: it searches 60 s at
  boot and, that failing, once every 9 h (`gps::BACKOFF`; `relay/gps.rs`,
  `searches_anchored`, `sleepy_at`). Indoors that is hours, often days.

A throwaway test of the core: no beat in 10 h with no fix; a beat and a delivery at
the moment of a fix. After an update over the mesh every carried sleepy node in the
mesh is in this state at once. A fixed node is not: it keeps its place.

A second fault, of a node with a place: a sleepy node reads its anchor's short
position near its own place. One carried farther than half a period while it hears no
relay reads its next anchor a period off, and the neighbour check then drops the fix
that would correct it (open item O19). The first draft of this change, which asked
only while the node knew no position, kept that fault: a node that learnt anchor A's
position, was carried 40 km while A was silent, took a fix (making it fixed there)
and then took relay R, read R near A, a period off, and never asked or searched again.

Neither the simulator nor the bench can show the first fault. The simulator boots a
restarted node from its own last configuration, `NodeFacts::placed` true and its
position the one it had (`Sim::boot_stored` in `bark-sim/src/sim.rs`, `swapped` in
`bark-sim/src/install.rs`), and `Node::start` (`relay/boot.rs`) then makes a node
stored as carried carried at that position; its `[places] none` share is 0.0 in every
city scenario. Bench images are built with `BARK_LAT`/`BARK_LON`, and
`bark_fw_logic::store::as_built` then puts the built place in the record and clears
the carried flag.

## The change

The owner's words: "The sleeper without position can send a status request to its
anchor for the full position." Made general after review: every sleepy node asks
every anchor it takes.

The answer to a status ask carries the position of the answering node's address. A
sleepy node asks each anchor it takes, from none or at a switch, after its first beat
to it and after each later beat until the answer comes; the `address` of an answer
from its anchor then, agreeing with the short position of the anchor's heartbeats on
both axes, is the anchor's position. Until then it rebuilds the anchor's short
position as every hearer does, near a position it knows, if any. Its beats copy that
short position, so it beats with no place. Nothing is stored for it, nothing comes
from the phone.

| # | thing | is | will be |
|---|---|---|---|
| 1 | the neighbour status answer | 32 bytes; 24.64 ms, 258.88 ms with the long preamble | 39 bytes: `address(7)` appended, the position of the answering node's address in the 7-byte form; 28.48 ms, 262.72 ms with the long preamble, by "Physical layer"'s formula: 8 × 39 + 16 = 328 bits, 17 blocks of five symbols |
| 2 | a node's own address | said in passing ("Addresses", "Sleepy nodes alone", "Plugged in", the term "anchor" in "Nodes") and unconditionally | defined once in "Addresses": a relay, its own position; a sleepy node with an anchor, the anchor's once it knows it; a sleepy node without one, its own when it has a place; otherwise none. "Nodes", "Plugged in" and "Sleepy nodes alone" point there; "Plugged in" says that a sleepy node with no place plugged in is a relay with no place and no address until a fix or a map point |
| 3 | the answer's flags, bit 0 | "placed": it has a place | "it has an address"; `address` is its address's position, zero when the bit is clear. For a relay the bit means what "placed" meant |
| 4 | who asks | "only when its app asks" ("Neighbour status") | also "a sleepy node asks each anchor it takes" ("Beats", the rule's one home) |
| 5 | when the node asks | does not | after its first beat to the anchor, which goes at once on taking it, and after each later beat until the answer comes: the second beat 5 to 15 s after the first, later ones 150 to 300 s apart ("Beats", the table). No timer of its own: an ask the bucket refuses, or one lost, or one whose answer is lost, waits for the next beat |
| 6 | who answers | a live neighbour | a live neighbour, or a sleepy node in the answering node's heard table ("Neighbour status"). The heard table holds the node's home channel and takes every newcomer (`HeardTable::heard`, `tables/heard.rs`: an expired entry's place, else the one heard longest ago), so a full neighbour table, where a sleepy node "replaces no entry", cannot leave the node unanswered |
| 7 | what the asker takes | the answer goes to its app | the answer goes to its app, as every answer does; the `address` of an answer whose sender is its anchor then and whose short position is that of the anchor's heartbeats on both axes is the anchor's position |
| 8 | the point short positions are rebuilt near | "within half a period of its own on each axis, a sleepy node's anchor's while it has one" ("Positions on the wire") | "a sleepy node's anchor's, once the anchor has answered; else its own place; else its anchor's, rebuilt near the anchor it left. When that position changes the node rebuilds near the new one every position it holds; a node with none keeps the short positions it hears until it has one." One home, "Positions on the wire". The code reads near `Node::address`, the anchor's rebuilt position, and rebuilds only at a first place (`first_place`, near the fix); it will read near this order and rebuild at each change |
| 9 | "Beats", the paragraph headed "GPS" | holds the anchor's position, its reading, and the GPS | splits: "The anchor's position" holds the ask rule and the beats' short position; "GPS" the searches |
| 10 | who heartbeats | "Every node heartbeats" ("Heartbeat"); a node with no place "sends no heartbeat before it has a place", and "once placed ... a relay heartbeats from then, as at boot" ("Position") | "A node heartbeats, but for one that has no position to send"; a node with no place sends none, "which carries a short position it lacks", unless it is a sleepy node with an anchor, whose beats carry the anchor's. The "once placed" bullet goes: once placed the node is under the general rules, and a relay's burst at its first heartbeat is in the burst's table |
| 11 | the carried flag of a node with no place | not said; the code says not carried (`Motion::Unplaced`) | "is not carried, as it has measured nothing, and its heartbeats say so" ("Position") |
| 12 | a burst by a node with no place | four conditions in the burst's table: at boot "if it has a place", the button "none if the node has no place", the app refused "when it has no place", a sleepy node's own message "unless ... no place" | one sentence under the table: "A node that sends no heartbeat begins no burst, and refuses the app's." Each of the four is that case: at boot a sleepy node has no anchor, or a stored one with a place; the button makes a relay; a sleepy node with an anchor and no place beats, so it may burst |
| 13 | answers and channel moves of a relay with no place | "A relay with no place, which has sent no heartbeat, sends none" ("Channel moves"); "A relay with no place, which sends no heartbeat, gives an answer up when it falls due" ("Heartbeat", slots) | the first goes, as "Position" says it for every heartbeat; the second reads "A node that sends no heartbeat gives up a heartbeat that answers another (answers, below) when it falls due" |
| 14 | the silent anchor of a node with no place | a listen that hears no relay that holds mail keeps the anchor, "with a watch as wide as its last ordinary one, and it counts no miss until it has decoded a frame, of any node, or gained a place" ("Relay choice", After a reboot) | kept, simplest, at the end of "Relay choice": the node keeps the anchor unless it was last heard carried or sleepy; the anchor stays not heard (D275), the node counts its misses from none by the timing it has, and beats to it. It ends when a widened watch's miss or a listen takes another relay that holds mail, or when the node has a place. Why kept: in anchorless mode a node receives duty-cycled and hears relays only through their long-preamble answers to its beats; with no place it sends none. The rule states its cost and delay (below) |
| 15 | a node with no place whose anchor turns carried or sleepy | a sentence of its own ("Relay choice", An anchor that turns carried or sleepy) | removed: row 14's exception and the listen's rule, which keeps no anchor last heard carried or sleepy, say it. Such a node is in anchorless mode with no place |
| 16 | the application's message at a sleepy node with no anchor and no place | not said; the code routes it by positions it cannot read | "Receiving DATA" (the conditions for taking one): it takes one only with a place; "Sleepy nodes alone" points there. Phone link "Sending": the app tells the person why from Status, bits 2 and 6 or 7 set and bit 5 clear. Paths to that state: two rotations after boot with no fixed relay heard; an anchor turned carried or sleepy with no other relay; a relay with no place that turns sleepy |
| 17 | the GPS of a node with no place | "searches until it has one, anchor or not" ("Beats"); the code: at boot, then 9 h after each search that found nothing, anchor or not (`sleepy_at`, `allowed_at`) | "A sleepy node with an anchor takes no fix and runs no search unless it has no place and its anchor is not heard"; "A node with no place searches whenever it has no anchor or its anchor is not heard, but not within the pause after a search that found nothing"; "A search ends at the first fix ..., after 60 s, or when the node has an anchor it hears." The table's row "with an anchor: no search" goes into "between searches, and with none to make". Why: the answer gives an anchored node what its search was for, and a first fix would make a carried node fixed and store it so, the bench fault of 2026-11-06 |
| 18 | open item O19 | a sleepy node carried farther than half a period while it hears no relay reads its next anchor a period off | closed for the anchor's position, which the answer gives. What remains: a node's own place gone stale, in anchorless mode after such a trip, until an anchor answers; and a node with no place that takes a fix while its anchor is not heard, fixed there and stored so, its place stale after a reboot elsewhere (To decide 1) |
| 19 | phone link Status, bit 5 and `address` | "placed: it has a place, and `address` holds a position"; `address` "its own, or a sleepy node's anchor's" | bit 5 "it has an address" ("Addresses"); `address` its address's position, zero when bit 5 is clear |
| 20 | phone link Ask's value and error | id(6) status(18), 24 bytes; 0x80 "such as having no place" | id(6) status(25), 31 bytes; at the default MTU its notification lacks what the neighbour gathers and the address. "Each answer the node is given, to the app's ask or its own, is Ask's value from then on". 0x80 "such as sending no heartbeat" |
| 21 | phone link Neighbours, a neighbour's position | "its position" | zero while the node knows no position to rebuild it near |
| 22 | "What the protocol omits", No authentication | no forged answer | a forger in reach may answer in an anchor's name a node that asked it, with an address whole periods off on either axis: the node takes it, and its address and every position it rebuilds are off by those periods until it takes another anchor. Row 7's check bounds it to that |
| 23 | the link's version | 2 | stays 2: "The link's version", below |
| 24 | the air's format | 1 | stays 1 (D208): before the first deployment every board is updated together |
| 25 | the stored record and page layouts | record version 1 (`bark-node/src/store.rs`), page layout 3 (`bark-fw/logic/src/store.rs`) | unchanged: nothing new is kept. The anchor's position is not stored; a carried sleepy node keeps no anchor and asks again after the next reboot, a fixed one keeps its anchor and asks it at boot as one it takes |
| 26 | node.md, the carried flag in the stored state | "kept; still since the boot" | "decides whether the stored place is taken at boot: a node stored as carried boots with no place, and one built with a place boots fixed there; the flag itself is not in force after a boot", as the code does: `Motion::at_boot` never gives a carried node, `as_built` clears the flag on a build with a place, and only the simulator boots it carried (`relay/boot.rs`) |
| 27 | roadmap | D83, D91, D157, D274 | D276 added; D83, D91, D157 and D274 marked revised by it |
| 28 | `docs/status.md` | the cure first drafted; the silent watch's drift "a rule to decide"; the search's wording and the carried flag "with the cure" | this note's path and cure; those rows marked mended by D276 in the documents |
| 29 | the simulator | every restart boots placed at the position the node had | a restart boots from the record as a board does: plan, step 6 |
| 30 | the bench builds | built with `BARK_LAT`/`BARK_LON` | unchanged for daily work; this change's checks use images built as a release is, with no built-in place (plan, step 6) |

The specification's rules for a node with no place, in `docs/protocol.md` unless named:

| | where | the rule | now |
|---|---|---|---|
| a | "Channel moves" | a relay with no place sends no move's heartbeats | removed (row 13) |
| b | "Position", A node's place | its first accepted fix is its place, fixed, checked against no neighbour | stays (To decide 1) |
| c | "Position", A node's place | it sends no heartbeat | unless it is a sleepy node with an anchor (row 10) |
| c2 | "Position", A node's place | — | it is not carried (row 11) |
| d | "Position", A node's place | once placed, it rebuilds near its place, and a relay heartbeats | removed: the rebuild is "Positions on the wire"'s (row 8), the heartbeat the general rule's (row 10) |
| e | "Heartbeat", slots | a relay with no place gives an answer up | a node that sends no heartbeat (row 13) |
| f–i | "Heartbeat", the burst's table | boot, button, app, own message | one sentence (row 12) |
| j | "Relay choice" | the silent anchor | kept, simpler (row 14) |
| k | "Relay choice", An anchor that turns carried or sleepy | a node with no place leaves such an anchor | removed (row 15) |
| l | "Beats", GPS | it searches, anchor or not | only while it hears no anchor (row 17) |
| m | "Sleepy nodes alone" | its address is its own position | none with no place; no message from its application (rows 2, 16) |
| n | "Positions on the wire" | read near its own or its anchor's | row 8 |
| o, p | "Neighbour status"; phone link "Status" | bit 0 and bit 5 "placed" | "it has an address" (rows 3, 19) |
| q | "Open items", O19 | the trip read a period off | rewritten (row 18) |

**Cost of the asks.** Per anchor taken: the ask, 14 bytes with the ordinary
preamble to a relay, 15.68 ms of the node's airtime; the answer, with the long
preamble to a sleepy node, 262.72 ms of the anchor's. How often: sleepy nodes took an
anchor 0.36 to 0.41 times an hour each in S4 on 2026-10-19
(`docs/mailbox-anchor-load-2026-10-19.md`), under the rules then; no later count
exists. At that rate a domain's 20 000 sleepy nodes over its 270 relays (spec
"Capacity and sizing") cost each relay about 27 answers, 7.0 s of airtime, an hour,
2 % of its bucket's 360 s, and every channel 4.3 % of its time, against the beats'
9.8 %. Each long preamble also costs every node receiving duty-cycled on that
channel a check. The count is measured again in step 6, and the long preamble to an
asker in its window is To decide 3. After an update over the mesh the relays and
their sleepy nodes restart together: a relay that anchors 20 pays 5.3 s if each asks
once; how many asks each needs in that herd is measured, not assumed (step 6).

**Cost of the silent anchor** (row 14), from the specification's figures: in each
round of 2 014 s, nine widened watches, 255 s wider in all, and a listen of 195 s at
5.8 mA give 1.32 mA; duty-cycled receive the rest of the time, 0.129 mA, 0.10 mA;
the windows after its beats, 3.39 s every 225 s, 0.09 mA; its beats and asks under
0.01 mA. About 1.5 mA for the radio, against 0.56 mA with an anchor it hears and at
most 0.61 mA in anchorless mode; with its GPS's searches and the rest, about 20 days
of the 767 mAh cell against 54, without end while the anchor is silent and no other
relay is heard. An anchor that comes back is found within one round, about 34
minutes.

**Neighbours heard before the answer.** The code keeps each heard position rebuilt
near some point, whose low 16 bits on each axis are the short position, and
`Neighbours::rebuild` reads them all again near a new point; so the order of row 8
can be built on what is there. The phone link shows a neighbour's position as zero
until the node knows a position to rebuild it near (row 21).

**The link's version.** Phone link "Versions" says that a later version may append
fields to the values the node writes, Ask's among them, and that "a change to what a
field means takes a new service UUID". Rows 19 and 21 change what bit 5 and a
neighbour's position mean. `AGENTS.md`, "Versions before the first deployment"
(roadmap D208), has every board and phone updated together until the first
deployment, and counts the link's version only with a change to its attribute table,
of which a bonded phone keeps a copy; this change adds, removes and moves no
characteristic. So the version stays 2 and the UUID stays. After the first
deployment the same change would need a new service UUID.

## What is not changed

- The heartbeat's 13 bytes, the short position and its period; DATA's `dst_pos`.
- The ask's 14 bytes; the answer's other fields; the app's asks.
- A node's place: built, stored as a fixed node, or a map point; a carried node
  stores none (D133); a first fix with no place is its place, fixed (D83).
- A relay needs its own place, by GPS or a map point.
- The checks on a fix; the searches of a node with a place; a relay's GPS.
- The relay choice but for row 14: first choice, watch, misses, listen, switching,
  and a carried node keeping no anchor across a reboot.
- What is stored, and its layouts.

## To decide

1. **Is a node stored as carried carried at its first fix?** Today its first fix
   makes it fixed there (D83; `Motion::at_boot` gives `Unplaced`, and `place_at`
   makes it `Motion::fixed`), and stored so; a carried node that took that fix
   indoors and then rebooted elsewhere has a stale place (row 18). The rule would be:
   a node stored as carried is carried at its first fix and stores no place; four
   hours still make it fixed, as for any carried node. It adds one clause to rule b
   and removes none, but it makes the stored carried flag mean what it says (node.md's
   row then reads "kept") and closes O19's second path. D83's reason, a fresh board
   whose first fix became carried 72 s later, does not reach it: a carried node is
   carried from that fix, not measured into it. Recommended: yes.
2. **Does a node that knows no position and has no anchor take its application's
   message?** A relay with no place hands its application's message on
   (`accepts_send` in `relay/forward.rs` has no such check; `docs/status.md`), with
   no position to route it by. "A node that knows no position and has no anchor
   takes no message from its application" would be the one rule, replacing the
   clause of row 16 for sleepy nodes and covering such a relay. "Has no anchor" is
   needed: a sleepy node with an anchor and no place knows no position for 5 to 15 s
   after taking it, and hands its message to the anchor, which routes it.
   Recommended: yes.
3. **Does the answer to an asker in its window go with the ordinary preamble?** The
   asker has just beaten and listens 3.39 s; the anchor knows it from its heard table,
   as it does for a delivery, the one case the long preamble's rule excepts today.
   The answer would be 28.48 ms, and the asks' load on every channel 0.7 % in place of
   4.3 % at the rate above. Recommended: measure the asks' load in step 6, and take
   the exception if it is near that figure.

Found apart from this change: a node with no place stores nothing at all
(`Node::keep` returns early), so a board never placed loses its home channel, its
role and its battery's scale and drains at each reboot, which the firmware writes
only beside the core's part (`bark-fw/src/store.rs`, `keep_battery`). A carried node
keeps its old record, which holds them.

## Considered and not taken

A reference for reading positions, from the node's fix, its phone or its last kept
position, was the first cure drafted. Its weak spot was a wrong address for a node
carried about 16 km while off, read near where it last stood, and it sent the phone's
position off the phone, which the app has promised never to do. Asking only while
the node knew no position was the second; it left the trip of O19, as "What goes
wrong" tells.

## The plan

Each step is written down in this note as it is done.

2. **The specification** (done): `protocol.md` "Nodes" (the term anchor),
   "Channel moves", "Position" (A node's place), "Heartbeat" (the opening, slots, the
   burst's table), "Neighbour status", "Addresses", "Receiving DATA", "Sleepy nodes"
   (Plugged in), "Relay choice" (A node with no place; An anchor that turns carried
   or sleepy), "Beats" (the anchor's position; GPS), "Sleepy nodes alone", "What the
   protocol omits", "Packet formats" (STATUS), "Positions on the wire", "Open items"
   (O19); `phone-link.md` "The service", "Status", "Sending", "The neighbour map"
   (Neighbours, Ask); node.md "Implementation notes"; roadmap D276 with D83, D91,
   D157, D274 marked; `docs/status.md`.
3. **Reviews.** Two rounds done, each two reviewers apart, one to break the change
   and one to edit it; the second round's findings led to asking every anchor. A
   third round on this text.
4. **The code's plan.** Its shape, read from: `bark-proto` `wire.rs` (STATUS 39 bytes,
   `STATUS_LEN` 25, the address), `status.rs` (`placed` becomes the address flag, with
   the position), `relay/status.rs` (the answer's address; answering a node in the
   heard table; the node's ask after each beat until its anchor answers; taking only
   its anchor's answer that agrees with the anchor's short position),
   `relay/heartbeat.rs` (`heartbeats`, and the burst's gates `begin_burst`,
   `burst_due_at`, `boot_burst_sleepy` and the scan's `NoPlace`, all on whether the
   node sends heartbeats), `relay/motion.rs` (`first_place`'s rebuild made the one
   rebuild at each change of the point of row 8), `relay/anchor.rs`
   (`Follow::Unheard`, `Listened::Unheard`, `Left` and `unheard_ends` give way to the
   kept, not-heard anchor; the ask at each anchor taken), `relay/gps.rs`
   (`searches_anchored` on whether the anchor is heard), `node/relay.rs` (`address`,
   `replane`, the point of row 8), `tables/neighbours.rs` (`rebuild`, `status_due`),
   `tables/heard.rs`, `relay/forward.rs` (`accepts_send`, row 16 and To decide 2);
   `docs/core-interface.md` (its lines that a node with no place "sends no heartbeat"
   and begins no burst); `bark-link` (Ask's value, 31 bytes; Status bit 5's name; a
   neighbour's position zero); `bark-fw/src/ble.rs` (Ask's length, Neighbours);
   `bark-screen` (its `placed`; `RELAY NO PLACE` stays a relay's); `bark-app`
   (`link.dart` `NeighbourStatus` and `Status.placed`, `session.dart`,
   `settings_screen.dart`, `map_screen.dart`'s burst gate, `debug_screen.dart`
   "Placed" to "Address"; copy that becomes false: `factPlace` "No text can reach a
   node with no place yet", `mapNoPlaceNoBurst`, in en, sv and uk; a line that tells
   why a sleepy node with no anchor and no place takes no message, row 16);
   `bark-app/README.md` ("Placed: yes"); the manual, `site/manual.html` with
   `site/sv/` and `site/uk/` ("A node must know where it stands", "A node carried
   about first needs its GPS"); `bark-sim` (`boot_stored` and `install.rs` `swapped`
   boot from the record as a board does, the counts below).
5. **The build.** Agents, each in its own checkout: the core and its tests; the link,
   the firmware, the screen and the app; the simulator. Reviewed, then reviewed
   adversarially by other agents. Tests of the core:
   - a sleepy node with no place, stored as carried, with no fix, takes an anchor,
     beats at once, asks after that beat, takes the answer's position as its
     address, reads its neighbours right (at 50.45° N, not near 0, 0), and takes a
     text sent to its address;
   - an ask refused by the bucket, or its answer lost, is asked again after the next
     beat and not before;
   - at a switch the node asks the new anchor, and the answer replaces the position
     it rebuilt, every held position rebuilt near it;
   - a node carried more than half a period with a fix while its anchor is not heard,
     then taking a new relay, has the right address once that relay answers;
   - an answer from a node not its anchor, or from its anchor with an address whose
     short position differs, is not taken and still goes to the app; a forged answer
     whole periods off is taken and shifts every position by those periods until the
     next anchor;
   - an anchor whose neighbour table is full answers from its heard table;
   - a relay with no place answers with bit 0 clear and the address zero, an
     anchorless node with a place its own;
   - a node with no place and no anchor sends no heartbeat and no burst, and takes
     no message from its application;
   - a listen by a node with no place that hears no relay that holds mail keeps the
     anchor, still counted not heard, and its watch widens as any; one whose anchor
     turned carried or sleepy is in anchorless mode;
   - a node with no place whose anchor is heard runs no search, and searches once its
     anchor is missed.
   Of the wire: STATUS round-trips at 39 bytes and is rejected at 32; its airtime
   28.48 ms. Of the link and the app: Ask's value at 31 bytes and at the 20 a default
   MTU notifies; a neighbour's position zero.
6. **Simulations, then boards and a phone.** `district`, `s4-capacity` and
   `dense-movers`, a few seeds each, on `main` and on the branch, restarts booting
   from the record as a board does:
   - the asks per sleepy node-hour and the anchors' airtime for them in the city
     scenario (To decide 3), with the delivered share otherwise unchanged;
   - an update over the mesh that restarts every node: for each carried sleepy node
     the time from its restart to its first beat and to its address, and the texts
     sent to such nodes and delivered;
   - the herd: 20 carried sleepy nodes rebooted together under one relay, their
     beats, asks and long-preamble answers in the same seconds: asks per node,
     collisions, time to an address, the relay's bucket. If the figures show the herd
     costs asks or time, the ask goes at a random time within the beat's window; no
     rule is added before;
   - a carried node with no place whose anchor goes silent: the time to its next
     anchor and its current, `main` against the branch.
   On the boards, images built as a release is, with no `BARK_LAT`/`BARK_LON`: a
   relay placed by a map point from the Pixel, and a sleepy node on battery carried
   outdoors until its Status says carried; then, indoors out of the sky, restarted by
   its reset button and by an update over the mesh. On `main` it shows no address and
   the relay never lists it; on the branch it beats within seconds of taking the
   relay, its log shows an ask and an answer, its Status shows its anchor's position
   within a beat, and a text from the Pixel to the card it shows reaches it. The app
   on the Pixel: the card and the settings' place line for that node, the map's
   neighbours, the relay's details with its address, the debug screen's Address row,
   and the line that tells why a node takes no message.
