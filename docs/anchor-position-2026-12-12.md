# A sleepy node with no place asks its anchor where it is

*2026-12-12. Step 1 of "Changing the protocol" (`AGENTS.md`): the change as a list,
what is and what will be, with the plan. Step 2, the specification, is done on the
same branch. Nothing in the code is built. The owner chose the change; the choices
left to him are under "To decide".*

## What goes wrong

A heartbeat carries a node's position in 4 bytes, the low 16 bits of its latitude and
of its longitude count (spec "Positions on the wire"). A hearer rebuilds the full
position as "the one candidate within half a period of its own on each axis, a sleepy
node's anchor's while it has one". The period is 65 536 counts: 39.1 km north-south,
24.9 km east-west at Kyiv's 50.45° N. A node with no position of its own therefore
cannot read any position it hears; the code reads them near latitude 0, longitude 0
(`Config::node.position`'s default) and reads them again at its first place
(`Node::first_place`, `Neighbours::rebuild`).

A carried node has no place after a reboot. Its record holds where it stood when it
was last fixed (`Node::to_keep` in `bark-proto/src/node/relay.rs`), but the boot
does not take it: `Motion::at_boot` (`relay/motion.rs`) gives a node stored as
carried, on a board built without a place, `Motion::Unplaced`, as roadmap D133 and
spec "Position" ("A carried node stores none") require. The reason is the bench fault
of 2026-11-06 (`docs/gps-bench-2026-11-06.md`): a carried node that booted at its
stored place, 1250 km off on one board, heartbeated that place, read every neighbour
near it, and dropped every true fix as beyond them all.

So after every reboot, an update over the mesh included, a carried sleepy node:

- takes an anchor ("Relay choice", First choice) but reads the anchor's position near
  0, 0, so it has no address (`Node::address`), and its phone shows none (phone link
  "Status", bit 5);
- sends no beat: `Node::heartbeats` (`relay/heartbeat.rs`) returns false while
  `Motion::placed` is false, as spec "Position" says ("sends no heartbeat before it
  has a place");
- is out of everyone's reach until a fix that passes the checks: it searches 60 s at
  boot and, that failing, once every 9 h (`gps::BACKOFF`; `relay/gps.rs`,
  `searches_anchored`). Indoors that is hours, often days.

A throwaway test of the core: no beat in 10 h with no fix; a beat and a delivery at
the moment of a fix. After an update over the mesh every carried sleepy node in the
mesh is in this state at once. A fixed node is not: it keeps its place.

Neither the simulator nor the bench can show it. The simulator boots a restarted node
from its own last configuration, `NodeFacts::placed` true and its position the one it
had (`Sim::boot_stored` in `bark-sim/src/sim.rs`, `swapped` in `bark-sim/src/install.rs`),
and `Node::start` (`relay/boot.rs`) then makes a node stored as carried carried at
that position; its `[places] none` share, which builds some sleepy nodes with no place
at the start only, is 0.0 in every city scenario. Bench images are built with
`BARK_LAT`/`BARK_LON`, and `bark_fw_logic::store::as_built` then puts the built place
in the record and clears the carried flag.

One rule in "Relay choice" exists because such a node cannot beat: a listen by a node
with no place that hears no relay that holds mail keeps its silent anchor, as in
anchorless mode it "could not be found". It had two faults found and mended in the
core today, and a third open (`docs/status.md`: the watch it keeps leaves out the
drift of the silence).

## The change

The owner's words: "The sleeper without position can send a status request to its
anchor for the full position."

The anchor's answer to a status ask carries its full position. A sleepy node with an
anchor beats with its anchor's short position, which it copies from the anchor's
heartbeat and so has whatever its own place. With no place, it asks the anchor for
its status after its first beat to it, and again after each beat until the answer
comes; the answer's position is the anchor's, which is the node's address and the
point it reads every other short position near. A later anchor is within hearing of
the node, so within 6 km of the earlier one, and is read near it: one ask a boot in
practice. Nothing is stored for it, nothing comes from the phone.

| # | thing | is | will be |
|---|---|---|---|
| 1 | the neighbour status answer | 32 bytes: to, from, flags, battery, heard, strong, proven, gps, gps age, version, gathers, blocks, complete, have; 24.64 ms, 258.88 ms with the long preamble | 39 bytes: `address(7)` appended, the position of the answering node's address in the 7-byte form ("Positions on the wire"); 28.48 ms, 262.72 ms with the long preamble, by "Physical layer"'s formula: 8 × 39 + 16 = 328 bits, 17 blocks of five symbols |
| 2 | the answer's flags, bit 0 | "placed": it has a place | "has an address": `address` holds the position of its address, a relay's own, a sleepy node's anchor's while it has one, in anchorless mode its own ("Addresses", "Sleepy nodes alone"); else the bit is clear and `address` is zero. For a relay the bit means what "placed" meant; a sleepy node with an anchor has an address once it can read its anchor's position, place or not. One meaning, set whenever it holds |
| 3 | why a node asks | "only when its app asks" ("Neighbour status") | when its app asks, and when a sleepy node with no place has an anchor whose position it cannot read ("Beats") |
| 4 | when that node asks | does not | after its first beat to the anchor, which goes at once on taking it ("Beats", the table), and after each later beat until the anchor's answer comes. The beat is what puts the node in the anchor's neighbour table, which the anchor needs to answer ("Neighbour status": it answers "from a live neighbour"); a beat follows every anchor taken or changed, so a switch before the answer asks the new anchor. No timer of its own: an ask the bucket refuses, or one lost, or one whose answer is lost, waits for the next beat, 150 to 300 s ("Beats") |
| 5 | what the answer does at the asker | handed to its app | handed to its app, as every answer is; the anchor's answer, while the node cannot read its anchor's position, gives that position: the node rebuilds near it every short position it holds, the anchor's among them, and has its address from then |
| 6 | who heartbeats | "A node with no place sends no heartbeat before it has a place" ("Position"); `Node::heartbeats` | a node with a place, and a sleepy node with an anchor, place or not: its beats carry the anchor's short position, true whether or not it can read the full one ("Beats" already says its beats carry the anchor's position). A node with neither sends none |
| 7 | where short positions are read | "within half a period of its own on each axis, a sleepy node's anchor's while it has one"; with no place the code reads near 0, 0 | near the position the node works by: its own, a sleepy node's anchor's while it has one. A node with neither, no place and no anchor's position it can read, keeps each short position it hears and rebuilds them all once it has one ("Positions on the wire"). Today's rebuild at a first fix (`first_place`) is the same rule |
| 8 | the burst for the app and for a sleepy node's own message | refused or not begun when the node "has no place" ("Heartbeat", the burst's table); phone link Ask "such as having no place" | when the node sends no heartbeat (row 6). A sleepy node with an anchor and no place may burst: its burst's heartbeats carry its anchor's short position |
| 9 | the silent anchor of a node with no place | "A listen by such a node that hears no relay that holds mail leaves it its anchor ... Whether it has a place when the listen ends decides which rule it follows" ("Relay choice", After a reboot); `Follow::Unheard`, `Listened::Unheard`, `Listened::Left` in `relay/anchor.rs` | goes. Such a node now beats while it has an anchor, so the rule's reason, that it could not be found, is the same for it as for any node that hears no relay: it is in anchorless mode, takes the first relay that holds mail it hears as any node does, and asks it. In anchorless mode with no place it has no address and sends no beat ("Sleepy nodes alone"), as today. The open fault of the silent watch's drift goes with it |
| 10 | a node with no place whose anchor turns carried or sleepy | a sentence of its own ("Relay choice", An anchor that turns carried or sleepy) | goes: the rule before it says the same for every node once row 9's rule is gone |
| 11 | phone link Status, bit 5 | "placed: it has a place, and `address` holds a position; else `address` is zero" | "has an address": `address` holds its position; else zero. The app reads it for the person's card and the settings' place line (`bark-app/lib/session.dart`, `settings_screen.dart`), which then show the anchor's position for a node with no place, as they do for one with a place |
| 12 | phone link Ask's value | id(6) status(18), 24 bytes; at the default MTU its notification lacks what the neighbour gathers | id(6) status(25), 31 bytes; at the default MTU it lacks that and the address. The node hands its app every answer addressed to it, its own asks' among them: one rule, and the anchor's status is true news for a map that is open |
| 13 | the link's version | 2 | stays 2. Roadmap D208 and `AGENTS.md` count the link's version only for a change to its attribute table, of which a bonded phone keeps a copy; no characteristic, property or handle changes. Ask's value grows at its end, which "Versions" allows a later value to do, and bit 5 keeps its place |
| 14 | the air's format | 1 | stays 1 (D208): before the first deployment every board is updated together |
| 15 | the stored record and page layouts | record version 1 (`bark-node/src/store.rs`), page layout 3 (`bark-fw/logic/src/store.rs`) | unchanged: nothing new is kept. The anchor's position a node learned is not stored; a carried sleepy node keeps no anchor (node.md "Implementation notes"), and asks again after the next reboot |
| 16 | node.md, the carried flag kept | "kept; still since the boot" | a found fault, mended with this change in the documents only: no board boots carried. A node stored as carried has no place at boot unless it was built with one, which `as_built` makes fixed; only the simulator boots it carried (`relay/boot.rs`). The row says the flag is kept so that the stored position is not taken for a place |
| 17 | "A node with no place searches until it has one, anchor or not" ("Beats") | reads as a search without pause; the code searches at boot and then once 9 h after each search that found nothing (`docs/status.md` names the fault) | worded as the code does it. Whether a node with an anchor still searches: To decide 1 |
| 18 | the simulator | every restart boots placed at the position the node had; `[places] none` = 0.0 in the city scenarios | a restart boots from the record as a board does: a node stored as carried boots with no place. The counts and scenarios in "The plan", step 6 |
| 19 | the bench builds | built with `BARK_LAT`/`BARK_LON`, which `as_built` puts over the stored place, clearing the carried flag | unchanged for daily work; this change's checks use images built as a release is, with no built-in place (step 6) |

The specification's rules for a node with no place, in `docs/protocol.md` unless named:

| | where | the rule | will be |
|---|---|---|---|
| a | "Channel moves" | "A relay with no place, which has sent no heartbeat, sends none." | stays |
| b | "Position", A node's place | "takes its first accepted fix as its place, fixed, at once, without the carried rule below; its driver checks that fix against no neighbour" | stays |
| c | "Position", A node's place | "sends no heartbeat before it has a place" | changes: unless it is a sleepy node with an anchor (row 6) |
| d | "Position", A node's place | "once placed, rebuilds the positions it heard near its place, and a relay heartbeats from then" | the rebuild moves to "Positions on the wire", stated once for a first place and for the anchor's answer (row 7); the relay's heartbeat stays |
| e | "Heartbeat", Slots | "A relay with no place, which sends no heartbeat, gives an answer up when it falls due." | stays |
| f | "Heartbeat", the burst's table, the boot | "a sleepy node's at boot, if it has a place" | stays: at boot it has no anchor, so nothing to send |
| g | "Heartbeat", the burst's table, the button | "none if the node has no place" | stays: the button turns it relay |
| h | "Heartbeat", the burst's table, the app | "the node refuses the app when it has no place" | changes: when it sends no heartbeat (row 8); phone link Ask with it |
| i | "Heartbeat", the burst's table, a sleepy node's own message | "unless one runs or the node has no place" | changes as h |
| j | "Relay choice", After a reboot | the silent anchor of a node with no place | goes (row 9) |
| k | "Relay choice", An anchor that turns carried or sleepy | "A node with no place leaves such an anchor as any node does ..." | goes (row 10) |
| l | "Beats", GPS | "A node with no place searches until it has one, anchor or not." | worded as the code does it (row 17); To decide 1 |
| m | "Sleepy nodes alone" | "its address is its own position, and it owns it" | gains: with no place it has neither |
| n | "Positions on the wire" | "within half a period of its own on each axis, a sleepy node's anchor's while it has one" | changes (row 7) |
| o | "Neighbour status" | "bit 0 placed" | changes (row 2) |
| p | phone link "Status" | bit 5 "placed" | changes (row 11) |
| q | "Open items", O19 | a sleepy node carried farther than half a period while it hears no relay | stays (To decide 3) |

Besides the specification: `docs/core-interface.md` ("`NodeFacts::placed`": "it sends no
heartbeat"), changed with the code, which it describes.

**Cost.** Per boot of a carried sleepy node: its ask, 14 bytes with the ordinary
preamble to a relay, 15.68 ms of its airtime; the anchor's answer, with the long
preamble to a sleepy node ("Duty-cycled receive and the long preamble"), 262.72 ms of
the anchor's. Its beats it would send anyway once placed. After an update over the
mesh, a relay that anchors 20 carried sleepy nodes pays 5.3 s once, 1.5 % of the
360 s its bucket gives in an hour. An ask unanswered costs the node 15.68 ms again at
each beat. Every answer to an app's ask grows by 3.84 ms either way. The answer goes
with the long preamble though the asker has just beaten and listens in its window: the
existing rule excepts only a delivery from the long preamble, and no exception is
added (the window's answer would be 28.48 ms).

The anchor can answer: the node's beat puts it in the anchor's neighbour table ("A
beat fills the neighbour table as any heartbeat") and keeps it live for 600 s, two
beat periods. It cannot when that table is full: "A sleepy node with an anchor
replaces no entry" (To decide 2). The node hears the answer: it is on the anchor's
channel, its home, and a long preamble reaches it in its window or out of it. The ask
waits, as any, for a burst that runs, and is paid from the bucket with the reply
reserve kept; refused, it waits for the next beat. A node with no anchor and no place
sends no burst, so the scan's refusal and the burst's table need no case of their own
beyond row 8.

**Neighbours heard before the answer.** The code keeps each heard position rebuilt
near 0, 0, whose low 16 bits on each axis are the short position, and
`Neighbours::rebuild` reads them all again near a new point; the anchor's own entry in
`Sleep::anchor` likewise. At the answer the node does what `first_place` does at a
first fix, near the anchor's position: so the table is right from the answer on, and
until then nothing reads a position (the node's own message goes to its anchor, "A
sleepy node's own message").

## What is not changed

- The heartbeat's 13 bytes, the short position and its period; DATA's `dst_pos`.
- The ask's 14 bytes; who answers and how ("Neighbour status"); the answer's other
  fields.
- What an address is ("Addresses"); a relay's is its own position, a sleepy node's
  its anchor's, in anchorless mode its own.
- A node's place: built, stored as a fixed node, or a map point; a carried node
  stores none (D133); a first fix with no place is its place, fixed (D83), checked
  against no neighbour.
- A relay with no place sends no heartbeat; a relay needs its own place, by GPS or a
  map point. A sleepy node plugged in with no place is such a relay until its first
  fix.
- The checks on a fix; the GPS's searches (To decide 1 apart); a relay's GPS.
- The relay choice: first choice, watch, misses, listen, switching, and a carried
  node keeping no anchor across a reboot.
- What is stored, and its layouts.
- The phone link's characteristics and version; the neighbour map's other values.

## To decide

1. **Does a sleepy node with an anchor and no place still search?** Today it does,
   60 s at boot and then once 9 h after each search that found nothing, because
   without a fix it could not read its anchor's position (`searches_anchored`'s
   comment). The answer now gives that position, so the search buys only a place of
   its own, which an anchored node does not use: it works by the anchor's (D91), and
   plugged in or in anchorless mode it searches anyway. Each search costs 0.48 mAh,
   0.053 mA over 9 h, a tenth of its radio's 0.56 mA ("Beats"). The specification is
   written with the rule as it is, as the change does not force it. Recommended:
   narrow it to a node with no place and no anchor, so that D91 holds for every
   anchored node; a search under way ends when the node takes an anchor, as for any
   node, and `searches_anchored` goes.
2. **Does an anchor whose neighbour table is full answer?** A relay answers only a
   live neighbour, and a beat adds no entry to a full table. Its heard table, 256
   entries, holds the node and its channel all the same, so "a sleepy node in its
   heard table" could be answered too, one clause. How often a relay's 64 entries are
   full is not measured. Recommended: count in the simulator the asks left unanswered
   for want of an entry (step 6), and add the clause only if any are.
3. **Does every sleepy node ask each anchor it takes from none, placed or not?** That
   would read the anchor exactly after a trip while hearing no relay, and close open
   item O19 for the anchor's position; it costs an answer, 262.72 ms of the anchor's
   airtime, at each return from anchorless mode, and the rule needs both conditions,
   from none and while it cannot read. Recommended: not in this change; O19 stays
   open, and the ask is the cure to measure for it.

Settled from the documents' own rules, and so in the table above: the bits' meaning
(row 2, row 11: a flag means one thing and is set whenever it holds); the link's
version (row 13, D208); the app seeing an answer it did not ask for (row 12:
"hands every answer addressed to it to its app"); beat before ask (row 4, the fewest
rules: nothing new lets an anchor answer a node it does not hear); the asks' moments
(row 4: an existing moment, the beat).

Found faults: node.md's carried flag (row 16), mended with this change in the
documents. A node with no place stores nothing at all (`Node::keep` returns early), so
a board never placed loses its home channel, its role and its battery's scale and
drains at each reboot, which the firmware writes only beside the core's part
(`bark-fw/src/store.rs`, `keep_battery`): apart from this change, which neither
needs nor touches it. A carried node keeps its old record, which holds them.

## Considered and not taken

A reference for reading positions, from the node's fix, its phone or its last kept
position, was the first cure drafted. Its weak spot was a wrong address for a node
carried about 16 km while off, read near where it last stood, and it sent the phone's
position off the phone, which the app has promised never to do.

## The plan

Each step is written down in this note as it is done.

2. **The specification** (done on this branch): `protocol.md` "Position" (A node's
   place), "Heartbeat" (the burst's table), "Neighbour status", "Relay choice" (After
   a reboot; An anchor that turns carried or sleepy), "Beats" (the anchor's position;
   GPS), "Sleepy nodes alone", "Packet formats" (STATUS), "Positions on the wire";
   `phone-link.md` "The service" (the table, the notified sizes), "Status", "The
   neighbour map" (Ask); node.md "Implementation notes" (the carried flag); roadmap
   D276, and D83, D157, D274 marked revised.
3. **Reviews.** Two agents, apart, set to break the specification's change and to edit
   it hard: whether an anchored node with no place is found and answered in every
   order of beat, ask, switch and burst; whether any rule still reads a position a
   node cannot read; whether removing the silent anchor loses a node anything. Weighed,
   corrected, reviewed again after a large correction.
4. **The code's plan.** Its shape, read from: `bark-proto` `wire.rs` (STATUS 39 bytes,
   `STATUS_LEN` 25, the address), `status.rs` (`placed` becomes the address flag, with
   the position), `relay/status.rs` (the answer's address; the node's own ask after a
   beat; taking its anchor's answer), `relay/heartbeat.rs` (`heartbeats`, the burst's
   gates `begin_burst`, `burst_due_at`, `boot_burst_sleepy`, the scan's `NoPlace`, all
   on whether the node sends heartbeats), `relay/motion.rs` (`first_place`'s rebuild
   made one routine for a first place and for the answer), `relay/anchor.rs`
   (`Follow::Unheard`, `Listened::Unheard` and `Left`, `unheard_ends` go),
   `node/relay.rs` (`address`, `replane`), `tables/neighbours.rs` (`rebuild`,
   `status_due`), `relay/gps.rs` only by To decide 1; `core-interface.md`;
   `bark-link` (Ask's value, 31 bytes; Status bit 5's name); `bark-fw/src/ble.rs`
   (Ask's length); `bark-app` (`link.dart` `NeighbourStatus` and `Status.placed`,
   `session.dart`, `settings_screen.dart`, `map_screen.dart`'s burst gate,
   `debug_screen.dart` "Placed" to "Address", l10n); `bark-sim` (`boot_stored` and
   `install.rs` `swapped` boot from the record as a board does, the counts below).
   The manual and the site: no copy changes that I can find (`RELAY NO PLACE` is a
   relay's), to check against the app's lines once built.
5. **The build.** Agents, each in its own checkout: the core and its tests; the link,
   the firmware and the app; the simulator. Reviewed, then reviewed adversarially by
   other agents. Tests of the core: a sleepy node with no place, stored as carried,
   with no fix, takes an anchor, beats at once, asks after that beat, takes the
   answer's position as its address, reads its neighbours right (at 50.45° N, not
   near 0, 0), and takes a text sent to its address; an ask refused by the bucket, or
   its answer lost, is asked again after the next beat and not before; a switch before
   the answer asks the new anchor, one after it reads the new anchor near the old and
   asks nothing; a relay with no place answers with bit 0 clear and the address zero,
   an anchorless node with a place its own; a node with no place and no anchor sends
   no heartbeat and no burst; a listen that hears no relay that holds mail puts a node
   with no place in anchorless mode. Of the wire: STATUS round-trips at 39 bytes and
   is rejected at 32; its airtime 28.48 ms. Of the link and the app: Ask's value at 31
   bytes and at the 20 a default MTU notifies.
6. **Simulations, then boards and a phone.** `district`, `s4-capacity` and
   `dense-movers`, a few seeds each, on `main` and on the branch, with an update over
   the mesh that restarts every node, restarts booting from the record as a board
   does: for each carried sleepy node, the time from its restart to its first beat
   and to its address; the texts sent to such nodes and delivered; the asks, answers
   and their airtime; the asks left unanswered for want of a neighbour entry (To
   decide 2); the delivered share otherwise unchanged. On the boards, images built as
   a release is, with no `BARK_LAT`/`BARK_LON`: a relay placed by a map point from the
   Pixel, and a sleepy node on battery carried outdoors until its Status says
   carried; then, indoors out of the sky, restarted by its reset button and by an
   update over the mesh. On `main` it shows no address and the relay never lists it;
   on the branch it beats within seconds of taking the relay, its log shows one ask
   and one answer, its Status shows its anchor's position within a beat, and a text
   from the Pixel to the card it shows reaches it. The app on the Pixel: the card and
   the settings' place line for that node, the neighbour details of the relay with
   its address, and the debug screen's Address row.
