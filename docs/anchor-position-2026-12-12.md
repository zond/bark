# A sleepy node with no place asks its anchor where it is

*2026-12-12. Step 1 of "Changing the protocol" (`AGENTS.md`): the change as a list,
what is and what will be, with the plan. Step 2, the specification, is done on the
same branch and reviewed once (step 3's first round, below). Nothing in the code is
built. The owner chose the change; the one choice left to him is under "To decide".*

## What goes wrong

A heartbeat carries a node's position in 4 bytes, the low 16 bits of its latitude and
of its longitude count (spec "Positions on the wire"). A hearer rebuilds the full
position as the one candidate within half a period of a position it knows on each
axis. The period is 65 536 counts: 39.1 km north-south, 24.9 km east-west at Kyiv's
50.45° N. A node with no position of its own therefore cannot read any position it
hears; the code reads them near latitude 0, longitude 0 (`Config::node.position`'s
default) and reads them again at its first place (`Node::first_place`,
`Neighbours::rebuild`).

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
  `Motion::placed` is false ("sends no heartbeat before it has a place");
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
with no place that hears no relay that holds mail keeps its silent anchor, with a
watch held as wide as its last ordinary one, as in anchorless mode it "could not be
found". That held width misses an anchor that comes back after the clocks drifted
(`docs/status.md`).

## The change

The owner's words: "The sleeper without position can send a status request to its
anchor for the full position."

The answer to a status ask carries the position of the answering node's address. A
sleepy node with an anchor beats with its anchor's short position, which it copies
from the anchor's heartbeats and so has whatever it knows. Knowing no position, it
asks the anchor for its status after its first beat to it and after each later beat
until the answer comes; the answer's address is the anchor's position, the node's own
address and the point it rebuilds every other short position near. A later anchor is
within hearing of the node, so within 6 km of the earlier one, and is read near it.
Nothing is stored for it, nothing comes from the phone.

| # | thing | is | will be |
|---|---|---|---|
| 1 | the neighbour status answer | 32 bytes; 24.64 ms, 258.88 ms with the long preamble | 39 bytes: `address(7)` appended, the position of the answering node's address in the 7-byte form; 28.48 ms, 262.72 ms with the long preamble, by "Physical layer"'s formula: 8 × 39 + 16 = 328 bits, 17 blocks of five symbols |
| 2 | a node's own address | said in passing: "a relay's own position, or a sleepy node's anchor's" ("Addresses"), "its own position" in anchorless mode ("Sleepy nodes alone") | defined once in "Addresses": a relay's position; a sleepy node's anchor's once it knows it; in anchorless mode or before its first anchor, its own when it has a place; none when it knows no such position. "Neighbour status" and phone link "Status" point there |
| 3 | the answer's flags, bit 0 | "placed": it has a place | "it has an address"; `address` is its address's position, zero when the bit is clear. For a relay the bit means what "placed" meant |
| 4 | why a node asks | "only when its app asks" ("Neighbour status") | when its app asks, and a sleepy node asks its anchor while it does not know the anchor's position ("Beats", the rule's one home) |
| 5 | when that node asks | does not | after its first beat to the anchor, which goes at once on taking it, and after each later beat until the answer comes: the second beat 5 to 15 s after the first, later ones 150 to 300 s apart ("Beats", the table). No timer of its own: an ask the bucket refuses, or one lost, or one whose answer is lost, waits for the next beat. A switch before the answer asks the new anchor, after its own first beat |
| 6 | who answers | a live neighbour only | a live neighbour, or a sleepy node in the answering node's heard table ("Neighbour status"). The heard table holds the node's home channel and takes every newcomer ("Heard table": an expired entry's place, else the one heard longest ago), so a full neighbour table, where a sleepy node "replaces no entry", cannot leave the node unanswered |
| 7 | what the asker takes | the answer goes to its app | the answer goes to its app, as every answer does; the node knows its anchor's position from an answer whose sender is its anchor at that moment and whose `address` has the short position of that anchor's heartbeats on both axes, and rebuilds near it every short position it holds |
| 8 | how a node learns its anchor's full position | "a sleepy node's anchor's while it has one" ("Positions on the wire"), read near its own | by reading the short position near the position it knew before, its own or at a switch the anchor it leaves; with neither, by asking (rows 5, 7). The "Beats" paragraph that was headed "GPS" splits into "The anchor's position" and "GPS" |
| 9 | where short positions are read | "within half a period of its own on each axis, a sleepy node's anchor's while it has one" | within half a period of a position it knows, a sleepy node's anchor's once it knows it, else its own; a node that knows neither keeps the short positions it hears and rebuilds them when it knows one ("Positions on the wire", the rule's one home). Today's rebuild at a first fix (`first_place`) is the same rule |
| 10 | who heartbeats | "Every node heartbeats" ("Heartbeat"); a node with no place "sends no heartbeat before it has a place" ("Position") | "Every node with a position to send heartbeats"; a node with no place sends none, unless it is a sleepy node with an anchor, whose beats copy the anchor's short position, true whatever it knows |
| 11 | the carried flag of a node with no place | not said; the code says not carried (`Motion::Unplaced`) | said ("Position"): not carried, as it has measured nothing, and its heartbeats say so |
| 12 | a burst by a node with no place | four conditions: at boot "if it has a place"; the button "none if the node has no place"; the app refused "when it has no place"; a sleepy node's own message "unless ... the node has no place" | one sentence under the burst's table: "A node that sends no heartbeat begins no burst, and refuses the app's." Each of the four is that case: at boot a sleepy node has no anchor, or a stored one with a place; the button makes a relay; a sleepy node with an anchor and no place now beats, so it may burst |
| 13 | answers and channel moves of a relay with no place | "A relay with no place, which has sent no heartbeat, sends none" ("Channel moves"); "A relay with no place, which sends no heartbeat, gives an answer up when it falls due" ("Heartbeat", slots) | the first goes, as "Position" says it for every heartbeat; the second reads "A node that sends no heartbeat gives an answer up when it falls due" |
| 14 | the silent anchor of a node with no place | its listen that hears no relay that holds mail keeps the anchor, "with a watch as wide as its last ordinary one, and it counts no miss until it has decoded a frame, of any node, or gained a place" ("Relay choice", After a reboot) | kept, simplest: such a listen "ends as one that heard a frame of the anchor, unless the anchor was last heard carried or sleepy: the node keeps it and beats to it" ("Relay choice", A node with no place). It then widens its watch and listens as any node does, which finds an anchor whose slots drifted. Why kept: in anchorless mode a node receives duty-cycled and hears relays only through their long-preamble answers to its beats; with no place it sends none, its burst is refused, and its own message would route by positions it cannot read. Its cost while the anchor stays silent: watches widened to 128 s and a listen of a rotation in each 34 minutes, 255 s and 195 s of receiving at 5.8 mA, about 1.3 mA against an anchored node's 0.56 mA |
| 15 | a node with no place whose anchor turns carried or sleepy | a sentence of its own ("Relay choice", An anchor that turns carried or sleepy) | removed: it follows from row 14's exception and the listen's rule that keeps no anchor last heard carried or sleepy. Such a node is in anchorless mode with no place |
| 16 | anchorless mode with no place | "its address is its own position, and it owns it" ("Sleepy nodes alone") | "with no place it has no address and sends no beat, and takes no message from its application". Paths to that state remain: two rotations after boot with no fixed relay heard; an anchor turned carried or sleepy with no other relay; a relay with no place that turns sleepy and knows no relay that holds mail |
| 17 | the GPS of a node with no place | "A node with no place searches until it has one, anchor or not" ("Beats"); the code: at boot, then 9 h after each search that found nothing, anchor or not | it searches from its boot while it has no anchor or its anchor is not heard (missed at its last heartbeat or listened for in vain, and not heard since, the state "Relay choice" and roadmap D275 define), and again each time the 9 h pause ends, until it has a place. An anchored node whose anchor it hears runs no search, so D91 holds; a search ends also when the node hears its anchor again. Why: the answer gives it what the search was for, and a first fix would make a carried node fixed and store it so, the bench fault of 2026-11-06. "GPS" names that one exception |
| 18 | phone link Status, bit 5 and `address` | "placed: it has a place, and `address` holds a position; else `address` is zero"; `address` "its own, or a sleepy node's anchor's" | bit 5 "it has an address" ("Addresses"); `address` its address's position, zero when bit 5 is clear |
| 19 | phone link Ask's value | id(6) status(18), 24 bytes; at the default MTU its notification lacks what the neighbour gathers | id(6) status(25), 31 bytes; at the default MTU it lacks that and the address. "Each answer the node is given, to the app's ask or its own, is Ask's value from then on" |
| 20 | phone link Ask's error | 0x80 "such as having no place" | "such as sending no heartbeat" |
| 21 | phone link Neighbours, a neighbour's position | "its position" | zero while the node knows no position to rebuild it near |
| 22 | "What the protocol omits", No authentication | no forged answer | a forger in reach may answer in an anchor's name a node that does not know the anchor's position, with an address whole periods off on either axis: the node takes it, and its address and every position it rebuilds are off by those periods until it next asks, after its next reboot or a return from anchorless mode. The check of row 7 bounds it to that |
| 23 | the link's version | 2 | stays 2: see "The link's version", below |
| 24 | the air's format | 1 | stays 1 (D208): before the first deployment every board is updated together |
| 25 | the stored record and page layouts | record version 1 (`bark-node/src/store.rs`), page layout 3 (`bark-fw/logic/src/store.rs`) | unchanged: nothing new is kept. The anchor's position a node learned is not stored; a carried sleepy node keeps no anchor (node.md "Implementation notes") and asks again after the next reboot |
| 26 | node.md, the carried flag in the stored state | "kept; still since the boot" | "stored, not in force: a node stored as carried boots with no place, and one built with a place boots fixed there", as the code does: `Motion::at_boot` never gives a carried node; `as_built` clears the flag on a build with a place; only the simulator, which builds every node placed, boots it carried (`relay/boot.rs`) |
| 27 | roadmap | D83, D91, D157, D274 | D276 added; D83, D91, D157 and D274 marked revised by it |
| 28 | `docs/status.md` | the cure first drafted, the silent watch's drift "a rule to decide", the search's wording and the carried flag "with the cure" | this note's path and cure; those rows marked mended by D276 in the documents |
| 29 | the simulator | every restart boots placed at the position the node had | a restart boots from the record as a board does: plan, step 6 |
| 30 | the bench builds | built with `BARK_LAT`/`BARK_LON` | unchanged for daily work; this change's checks use images built as a release is, with no built-in place (plan, step 6) |

The specification's rules for a node with no place, in `docs/protocol.md` unless named:

| | where | the rule | now |
|---|---|---|---|
| a | "Channel moves" | "A relay with no place, which has sent no heartbeat, sends none." | removed: "Position" says it (row 13) |
| b | "Position", A node's place | "takes its first accepted fix as its place, fixed, at once ...; its driver checks that fix against no neighbour" | stays |
| c | "Position", A node's place | "sends no heartbeat before it has a place" | changed: unless it is a sleepy node with an anchor (row 10) |
| c2 | "Position", A node's place | — | added: not carried (row 11) |
| d | "Position", A node's place | "once placed, rebuilds the positions it heard near its place, and a relay heartbeats from then" | the rebuild moved to "Positions on the wire" (row 9); "if a relay, heartbeats from its first place on, as at boot" stays |
| e | "Heartbeat", Slots | a relay with no place gives an answer up | changed: a node that sends no heartbeat (row 13) |
| f, g, h, i | "Heartbeat", the burst's table | boot, button, app, own message | one sentence (row 12) |
| j | "Relay choice" | the silent anchor | kept, simpler (row 14) |
| k | "Relay choice", An anchor that turns carried or sleepy | a node with no place leaves such an anchor | removed (row 15) |
| l | "Beats", GPS | "searches until it has one, anchor or not" | changed (row 17) |
| m | "Sleepy nodes alone" | "its address is its own position" | changed (row 16) |
| n | "Positions on the wire" | read near its own, or its anchor's | changed (row 9) |
| o | "Neighbour status" | bit 0 placed | changed (row 3) |
| p | phone link "Status" | bit 5 placed | changed (row 18) |
| q | "Open items", O19 | a sleepy node carried farther than half a period while it hears no relay | stays (To decide) |

The rules for a node with no place that stand after the change: b, its first fix
is its place, checked against no neighbour; c, it sends no heartbeat unless it is a
sleepy node with an anchor; c2, it is not carried; d, a relay heartbeats from its
first place; j, it keeps a silent anchor; l, it searches while it hears no anchor; m,
in anchorless mode it has no address, sends no beat and takes no message from its
application; and, through "sends no heartbeat", the burst and the answers of e and
f to i.

**Cost.** For a node, an ask, 14 bytes with the ordinary preamble to a relay:
15.68 ms of its airtime. For its anchor, the answer, with the long preamble to a
sleepy node ("Duty-cycled receive and the long preamble"): 262.72 ms. The existing
rule excepts only a delivery from the long preamble, and no exception is added,
though the asker listens in its window (a window's answer would be 28.48 ms). A node
whose answers arrive asks once; one whose ask or answer is lost asks again at its
next beat. After an update over the mesh, a relay that anchors 20 carried sleepy
nodes pays 5.3 s once, 1.5 % of the 360 s its bucket gives in an hour, if each asks
once; with those nodes rebooted together their beats, asks and answers fall in the
same seconds, and how many asks each needs is measured (step 6), not assumed. Every
answer to an app's ask grows by 3.84 ms either way.

The anchor can answer: the node's beat puts it in the anchor's neighbour table, or
at least its heard table (row 6). The node hears the answer: it is on the anchor's
channel, its home, and a long preamble reaches it in its window or out of it. The ask
waits, as any, for a burst that runs, and is paid from the bucket with the reply
reserve kept; refused, it waits for the next beat.

**Neighbours heard before the answer.** The code keeps each heard position rebuilt
near 0, 0, whose low 16 bits on each axis are the short position, and
`Neighbours::rebuild` reads them all again near a new point; the anchor's own entry in
`Sleep::anchor` likewise. At the answer the node does what `first_place` does at a
first fix, near the anchor's position; until then the phone link gives each
neighbour's position as zero (row 21), and nothing reads one (the node's own message
goes to its anchor, "A sleepy node's own message").

**The link's version.** Phone link "Versions" says that a later version may append
fields to the values the node writes, Ask's among them, and that "a change to what a
field means takes a new service UUID". Row 18 changes what bit 5 means for a sleepy
node with no place, and row 21 what a neighbour's position is while the node knows
none. `AGENTS.md`, "Versions before the first deployment" (roadmap D208), has every
board and phone updated together until the first deployment, and counts the link's
version only with a change to its attribute table, of which a bonded phone keeps a
copy; this change adds, removes and moves no characteristic. So the version stays 2
and the UUID stays. After the first deployment the same change would need a new
service UUID.

## What is not changed

- The heartbeat's 13 bytes, the short position and its period; DATA's `dst_pos`.
- The ask's 14 bytes; the answer's other fields; who asks for the app.
- A node's place: built, stored as a fixed node, or a map point; a carried node
  stores none (D133); a first fix with no place is its place, fixed (D83), checked
  against no neighbour.
- A relay with no place sends no heartbeat; a relay needs its own place, by GPS or a
  map point. A sleepy node plugged in with no place is such a relay until its first
  fix.
- The checks on a fix; the searches of a node with a place; a relay's GPS.
- The relay choice but for row 14: first choice, watch, misses, listen, switching,
  and a carried node keeping no anchor across a reboot.
- What is stored, and its layouts.

## To decide

1. **Does every sleepy node ask each anchor it takes from none, placed or not?** That
   would read the anchor exactly after a trip while hearing no relay, and close open
   item O19 for the anchor's position. It costs 262.72 ms of the anchor's airtime at
   each return from anchorless mode, and the rule then needs two conditions, from
   none and while it knows no position. Recommended: not in this change; O19 stays
   open, and the ask is the cure to measure for it.

Found apart from this change, not mended by it: a node with no place stores nothing
at all (`Node::keep` returns early), so a board never placed loses its home channel,
its role and its battery's scale and drains at each reboot, which the firmware writes
only beside the core's part (`bark-fw/src/store.rs`, `keep_battery`). A carried node
keeps its old record, which holds them. And a relay with no place hands its
application's message on (`docs/status.md`) though it knows no position to route it
by; row 16's rule covers anchorless mode only.

## Considered and not taken

A reference for reading positions, from the node's fix, its phone or its last kept
position, was the first cure drafted. Its weak spot was a wrong address for a node
carried about 16 km while off, read near where it last stood, and it sent the phone's
position off the phone, which the app has promised never to do.

## The plan

Each step is written down in this note as it is done.

2. **The specification** (done): `protocol.md` "Channel moves", "Position" (A node's
   place), "Heartbeat" (the opening, slots, the burst's table), "Neighbour status",
   "Addresses", "Relay choice" (A node with no place; An anchor that turns carried or
   sleepy), "Beats" (the anchor's position; GPS), "Sleepy nodes alone", "What the
   protocol omits", "Packet formats" (STATUS), "Positions on the wire";
   `phone-link.md` "The service", "Status", "The neighbour map" (Neighbours, Ask);
   node.md "Implementation notes"; roadmap D276 with D83, D91, D157, D274 marked;
   `docs/status.md`.
3. **Reviews.** First round done: two reviewers, one to break the change and one to
   edit it; their findings taken as rows 2, 5, 6, 7, 11 to 17, 20 to 23 and 26 to 28
   show. A second round on the corrected text, apart from each other.
4. **The code's plan.** Its shape, read from: `bark-proto` `wire.rs` (STATUS 39 bytes,
   `STATUS_LEN` 25, the address), `status.rs` (`placed` becomes the address flag, with
   the position), `relay/status.rs` (the answer's address; answering a node in the
   heard table; the node's own ask after each beat while it knows no position; taking
   only its anchor's answer that agrees with the anchor's short position),
   `relay/heartbeat.rs` (`heartbeats`, and the burst's gates `begin_burst`,
   `burst_due_at`, `boot_burst_sleepy` and the scan's `NoPlace`, all on whether the
   node sends heartbeats), `relay/motion.rs` (`first_place`'s rebuild made one routine
   for a first place and for the answer), `relay/anchor.rs` (`Follow::Unheard`,
   `Listened::Unheard`, `Left` and `unheard_ends` give way to the listen ending as one
   that heard a frame), `relay/gps.rs` (`searches_anchored` on whether the anchor is
   heard), `node/relay.rs` (`address`, `replane`), `tables/neighbours.rs`
   (`rebuild`, `status_due`), `tables/heard.rs`, `relay/forward.rs`
   (`accepts_send` in anchorless mode with no place); `docs/core-interface.md` (its
   lines that a node with no place "sends no heartbeat" and begins no burst);
   `bark-link` (Ask's value, 31 bytes; Status bit 5's name; a neighbour's position
   zero); `bark-fw/src/ble.rs` (Ask's length, Neighbours); `bark-screen` (its
   "placed", and `RELAY NO PLACE`, which stays a relay's); `bark-app` (`link.dart`
   `NeighbourStatus` and `Status.placed`, `session.dart`, `settings_screen.dart`,
   `map_screen.dart`'s burst gate, `debug_screen.dart` "Placed" to "Address", and
   copy that becomes false: `factPlace` "No text can reach a node with no place yet",
   `mapNoPlaceNoBurst`, in en, sv and uk); `bark-app/README.md` ("Placed: yes");
   the manual, `site/manual.html` with `site/sv/` and `site/uk/` ("A node must know
   where it stands", "A node carried about first needs its GPS"); `bark-sim`
   (`boot_stored` and `install.rs` `swapped` boot from the record as a board does,
   the counts below).
5. **The build.** Agents, each in its own checkout: the core and its tests; the link,
   the firmware, the screen and the app; the simulator. Reviewed, then reviewed
   adversarially by other agents. Tests of the core: a sleepy node with no place,
   stored as carried, with no fix, takes an anchor, beats at once, asks after that
   beat, takes the answer's position as its address, reads its neighbours right (at
   50.45° N, not near 0, 0), and takes a text sent to its address; an ask refused by
   the bucket, or its answer lost, is asked again after the next beat and not before;
   a switch before the answer asks the new anchor, one after it reads the new anchor
   near the old and asks nothing; an answer from a node not its anchor, or from its
   anchor with an address whose short position differs, is not taken and still goes
   to the app; a forged answer whole periods off is taken and shifts every position
   by those periods; an anchor whose neighbour table is full answers from its heard
   table; a relay with no place answers with bit 0 clear and the address zero, an
   anchorless node with a place its own; a node with no place and no anchor sends no
   heartbeat and no burst; a listen by a node with no place that hears no relay that
   holds mail keeps the anchor, and its watch widens as any; one whose anchor turned
   carried or sleepy is in anchorless mode and takes no message from its
   application; a node with no place whose anchor is heard runs no search, and
   searches once its anchor is missed. Of the wire: STATUS round-trips at 39 bytes
   and is rejected at 32; its airtime 28.48 ms. Of the link and the app: Ask's value
   at 31 bytes and at the 20 a default MTU notifies.
6. **Simulations, then boards and a phone.** `district`, `s4-capacity` and
   `dense-movers`, a few seeds each, on `main` and on the branch, with an update over
   the mesh that restarts every node, restarts booting from the record as a board
   does: for each carried sleepy node, the time from its restart to its first beat
   and to its address; the asks it needs; the texts sent to such nodes and delivered;
   the delivered share otherwise unchanged. The herd: 20 carried sleepy nodes
   rebooted together under one relay, their beats, asks and long-preamble answers in
   the same seconds: asks per node, collisions, time to an address, the relay's
   bucket. If the figures show the herd costs asks or time, the ask goes at a random
   time within the beat's window; no rule is added before. A carried node with no
   place whose anchor goes silent: the time to its next anchor and its current,
   `main` against the branch. On the boards, images built as a release is, with no
   `BARK_LAT`/`BARK_LON`: a relay placed by a map point from the Pixel, and a sleepy
   node on battery carried outdoors until its Status says carried; then, indoors out
   of the sky, restarted by its reset button and by an update over the mesh. On
   `main` it shows no address and the relay never lists it; on the branch it beats
   within seconds of taking the relay, its log shows an ask and an answer, its Status
   shows its anchor's position within a beat, and a text from the Pixel to the card it
   shows reaches it. The app on the Pixel: the card and the settings' place line for
   that node, the map's neighbours, the relay's details with its address, and the
   debug screen's Address row.
