# A sleepy node that knows no position asks its anchor where it is

*2026-12-12. Step 1 of "Changing the protocol" (`AGENTS.md`): the change as a list,
what is and what will be, with the plan. It replaces
`docs/position-reference-2026-12-12.md`, the first cure drafted. Step 2, the
specification, is done on the same branch and reviewed four times (step 3, below).
Nothing in the code is built. The owner chose the change; what is left to him is
under "To decide".*

## What goes wrong

A heartbeat carries a node's position in 4 bytes, the low 16 bits of its latitude and
of its longitude count (spec "Positions on the wire"). A hearer rebuilds the full
position as the one candidate within half a period of a position it knows, on each
axis. The period is 65 536 counts: 39.1 km north-south, 24.9 km east-west at Kyiv's
50.45° N. The code rebuilds each short position as it is heard, near `Node::address`:
a sleepy node's anchor's position if it has an anchor, else `Config::node.position`,
the node's place (`hb.position(self.address())` in `relay/heartbeat.rs`). A new
anchor's position is its neighbour entry's, so read near the anchor the node had
when it heard it: the reference is chained. At a first place `Node::first_place`
(`relay/motion.rs`) rebuilds every neighbour and the anchor near the fix
(`Neighbours::rebuild`). A node with no place and no anchor reads near
`Config::node.position`'s default, latitude 0, longitude 0.

A carried node has no place after a reboot. `Node::to_keep` (`node/relay.rs`) keeps,
for a carried node, the place it had when last fixed and **no anchor**
(`anchor: self.anchor().filter(|_| !carried)`), and `Motion::at_boot`
(`relay/motion.rs`) gives a node stored as carried, on a board built without a place,
`Motion::Unplaced`, as roadmap D133 and spec "Position" ("A carried node stores none")
require. The reason is the bench fault of 2026-11-06 (`docs/gps-bench-2026-11-06.md`):
a carried node that booted at its stored place, 1250 km off on one board, heartbeated
that place, read every neighbour near it, and dropped every true fix as beyond them
all.

So after every reboot, the restarts of an update over the mesh among them, a carried
sleepy node:

- takes an anchor ("Relay choice", First choice) but reads the anchor's position near
  0, 0, so its address is false (`Node::address`), and its phone shows none (phone
  link "Status", bit 5);
- sends no beat: `Node::heartbeats` (`relay/heartbeat.rs`) returns false while
  `Motion::placed` is false;
- is out of everyone's reach until a fix that passes the checks: it searches 60 s at
  boot and, that failing, once every 9 h (`gps::BACKOFF`; `relay/gps.rs`,
  `searches_anchored`, `sleepy_at`). Indoors that is hours, often days.

A throwaway test of the core: no beat in 10 h with no fix; a beat and a delivery at
the moment of a fix. After an update over the mesh every carried sleepy node in the
mesh is in this state at once.

**Which nodes boot knowing no position.** Read from the code, not assumed:

- A fixed sleepy node keeps its place and its anchor, ID and position (node.md
  "Implementation notes"; `to_keep`), boots fixed there (`at_boot`) and takes the
  anchor back at its first power report (`resume_anchor` in `relay/boot.rs`, called
  from `relay/power.rs`). It knows a position at once, and asks nothing.
- A carried node's record holds no anchor: when it turns carried, `keep` writes the
  record again with the carried flag and `anchor: None`. So a stored anchor and no
  place never meet, and the stored anchor cures none of the reboots this change is
  for. The confirmed fault is exactly that record: carried, an old place not taken,
  no anchor.
- A board built without a place and never placed stores nothing (`Node::keep` returns
  early).
- A carried node that reboots on USB, as at an update over the mesh while it charges,
  is a relay with no place: no heartbeat, no address, until a fix or a map point (its
  GPS runs on USB; indoors it may get none), or until it is unplugged. Today, unplugged,
  it stays a relay on battery, silent, for days: `power` calls `relay_on(Battery)`, and
  `power_calls` turns a relay on battery sleepy only when low or carried, and
  `Motion::Unplaced` is not carried. This change makes it turn sleepy at once (row
  26c); the time on USB is the one item under To decide.

So the nodes that ask are the carried sleepy nodes and the boards never placed, at
each boot, and those unplugged with no place, and nobody else. Storing a carried
node's anchor would not cure it: the node may have been carried far while off, and reading near that anchor is the
rejected reference from a last kept position ("Considered and not taken").

A second fault, of a node with a place: a sleepy node carried farther than half a
period while it hears no relay reads its next anchor a period off, near the place or
anchor it knew, and the neighbour check then drops the fix that would correct it
(open item O19). This change leaves it as it is; asking every anchor would cure it,
at a cost measured below.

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
anchor for the full position."

The answer to a status ask carries the position of the answering node's address. A
sleepy node that takes an anchor while it knows no position asks the anchor after
each beat it sends it, until it takes an answer: the first after an ask whose sender
is its anchor then and whose `address` agrees on both axes with the short position it
holds for the anchor, with bit 0 set. That `address` is the anchor's position; it asks
no more.
Before it the node has no address, not a guess. Its beats copy the anchor's short
position, so it beats with no place. Short positions it hears meanwhile are kept and
rebuilt near the first position it knows. Everything else reads positions as the
code does today. Nothing is stored for it, nothing comes from the phone.

| # | thing | is | will be |
|---|---|---|---|
| 1 | the neighbour status answer | 32 bytes; 24.64 ms, 258.88 ms with the long preamble | 39 bytes: `address(7)` appended, the position of the answering node's address in the 7-byte form; 28.48 ms, 262.72 ms with the long preamble, by "Physical layer"'s formula: 8 × 39 + 16 = 328 bits, 17 blocks of five symbols |
| 2 | a node's own address | said in passing ("Addresses", "Sleepy nodes alone", "Plugged in", the term "anchor" in "Nodes") and unconditionally | defined once in "Addresses": a relay, its own position; a sleepy node with an anchor, the anchor's once it knows it; a sleepy node without one, its own when it has a place; otherwise none. "Nodes", "Plugged in" and "Sleepy nodes alone" point there; "Plugged in" says that a sleepy node with no place plugged in is a relay with no place and no address until a fix or a map point, and heartbeats once it has a place |
| 3 | the answer's flags, bit 0 | "placed": it has a place | "it has an address"; `address` is its address's position, zero when the bit is clear. For a relay the bit means what "placed" meant |
| 4 | who asks | "only when its app asks" ("Neighbour status") | also "a sleepy node that knows no position asks the anchor it takes" ("Beats", the rule's one home) |
| 5 | when the node asks | does not | after each beat it sends its anchor until it takes an answer: the first beat goes at once on taking the anchor, the second 5 to 15 s after, the rest 150 to 300 s apart ("Beats", the table). No timer of its own: an ask the anchor does not answer, an answer lost, or one not taken, waits for the next beat. The ask can go at the first beat: the node took the anchor on hearing it, so the anchor has a neighbour entry, and a sleepy node keeps its anchor's entry whatever its age ("Relay choice", Asleep; `Neighbours::is_expired` spares the pinned entry), so "asks only a live neighbour" (`status_due`) holds. A node that boots with a stored anchor has a place and asks nothing |
| 6 | who answers | a live neighbour | a live neighbour, or a sleepy node in the answering node's heard table ("Neighbour status"). The heard table holds the node's home channel and takes every newcomer (`HeardTable::heard`, `tables/heard.rs`: an expired entry's place, else the one heard longest ago), so a full neighbour table, where a sleepy node "replaces no entry", cannot leave the node unanswered |
| 7 | an answer the bucket cannot pay | the code waits (`start_status`: `allowed_at` with the reply reserve), the spec says only "paid from the bucket with the reply reserve kept" | "waiting until the bucket holds it" ("Neighbour status"), as the code does |
| 8 | what the asker takes | the answer goes to its app | the answer goes to its app, as every answer does; the `address` of the first answer after an ask whose sender is its anchor then, whose bit 0 is set and whose `address` agrees with the anchor's short position it holds is the anchor's position |
| 9 | an anchor whose place changes between its heartbeat and its answer | — | the answer does not agree and is not taken; the node takes one after the anchor's next heartbeat on its channel, within a rotation, 195 s, and its next beat, within 300 s: within 495 s, stated in "Beats" |
| 10 | the point short positions are rebuilt near | "within half a period of its own on each axis, a sleepy node's anchor's while it has one" ("Positions on the wire") | as the code does: each as it is heard, near a sleepy node's anchor's while it has one and knows it, so a new anchor is read near the one left; else its own place; a node's first place rebuilds near it every position it holds. Changed only where the node has no place: it reads near the last anchor's it knew, as a relay too (plugged in with no place), not near 0, 0; with none it knows no position, keeps what it hears and rebuilds it near the first position it comes to know. One home, "Positions on the wire" |
| 10a | "knows no position", "no position to send" | — | defined once in "Position", before "Neighbour status", "Next hop" and "Beats" use them: a node with no place has no position to send, unless it is a sleepy node with an anchor; a node knows no position while it has no place and knows the position of no anchor, its own or one it had. "Beats" asks only of a sleepy node, so a relay that knows the last anchor's position asks nothing, and one that knows none asks nothing either |
| 11 | "Beats", the paragraph headed "GPS" | holds the anchor's position, its reading, and the GPS | splits: "The anchor's position" holds the ask rule and the beats' short position; "GPS" keeps "works by the anchor's position: its address, the centre of its flat plane and the point it rebuilds short positions near", with "once it knows it", and says that until then its own messages go as "A sleepy node's own message" says, to its anchor or a relay that answered its burst |
| 12 | who heartbeats | "Every node heartbeats" ("Heartbeat"); a node with no place "sends no heartbeat before it has a place", and "once placed ... a relay heartbeats from then, as at boot" ("Position") | "A node heartbeats, but for one that has no position to send"; a node with no place has none to send and sends no heartbeat, unless it is a sleepy node with an anchor, "whose heartbeats, a burst's too, carry the anchor's short position". The "once placed" bullet goes: the rebuild is row 10's, a relay's heartbeat from its place is "Plugged in"'s and the general rule's |
| 13 | the carried flag of a node with no place | not said; the code says not carried (`Motion::Unplaced`) | "is not carried, as it has measured nothing, and its heartbeats say so" ("Position") |
| 14 | a burst by a node with no place | four conditions in the burst's table | one sentence under the table: "A node with no position to send begins no burst, and refuses the app's." It covers a sleepy node in its first rotation with no place, which sends only its burst. A sleepy node with an anchor and no place beats, so it may burst |
| 15 | answers and channel moves of a relay with no place | "A relay with no place, which has sent no heartbeat, sends none" ("Channel moves"); "A relay with no place, which sends no heartbeat, gives an answer up when it falls due" ("Heartbeat", slots) | the first goes, as "Position" says it for every heartbeat; the second reads "A node with no position to send gives up a heartbeat that answers another when it falls due" |
| 16 | the silent anchor of a node with no place | a listen that hears no relay that holds mail keeps the anchor, "with a watch as wide as its last ordinary one, and it counts no miss until it has decoded a frame, of any node, or gained a place" ("Relay choice", After a reboot). The code widens that watch by the drift since the anchor's last heartbeat that timed it (`watch_of`, `relay/anchor.rs`: 200 ppm × the silence, three times early and once late), so after about 2.8 days of silence (195 s / 800 ppm) the watch is a rotation wide and the radio is on all the time, 5.8 mA | kept, at the end of "Relay choice", with no watch: the node keeps the anchor unless it was last heard carried or sleepy; the anchor stays not heard (D275); it keeps no watch for it, and as a node with no timing for its anchor ("Relay choice", Asleep) counts a miss each worst-case rotation from the listen and listens again at the second; it beats to it. It ends when a listen hears a heartbeat of the anchor that times its slots or takes another relay that holds mail, or when the node has a place. Why kept: in anchorless mode a node receives duty-cycled and hears relays only through their long-preamble answers to its beats; with no place it sends none. Its cost and delay are stated there (below), with the stall that remains |
| 17 | a node with no place whose anchor turns carried or sleepy | a sentence of its own ("Relay choice") | removed: row 16's exception and the listen's rule, which keeps no anchor last heard carried or sleepy, say it |
| 18 | the application's message at a node that knows no position and has no anchor | not said; the code routes it by positions it cannot read, a relay with no place among them (`accepts_send` in `relay/forward.rs` has no such check) | one rule in "Receiving DATA" (the conditions for taking one): it "knows a position or has an anchor". It covers a sleepy node in anchorless mode with no place and a relay with no place, which have no position to route by. "Has an anchor" is there because a sleepy node with an anchor not yet answered hands its message to the anchor, or to a relay that answered its burst, which routes it. "Sleepy nodes alone" points there. Phone link "Sending": row 25. The owner's yes, 2026-12-12 |
| 18a | the first fix of a node stored as carried | fixed there (D83; `Motion::at_boot` gives `Unplaced`, and `place_at` makes it `Motion::fixed`), and stored so: a node with no place takes a fix only while its anchor is not heard (row 19), and so fixed it measures no motion while anchored again, so a reboot elsewhere leaves it a stale place | "Position", A node's place: carried there, and it stores no place until it is fixed again; four hours still make it fixed, as any carried node. "Fixed and carried": the place it stands is not that fix. node.md: the stored carried flag is in force, the node being carried at its first fix as it was when it stopped. D83's reason, a fresh board measured into carried 72 s after its first fix, does not reach a node carried when it stopped. The owner's yes, 2026-12-12 |
| 19 | the GPS of a node with no place | "searches until it has one, anchor or not" ("Beats"); the code: at boot, then 9 h after each search that found nothing, anchor or not | searches "whenever it has no anchor or its anchor is not heard, but not within the pause after a search that found nothing"; with an anchor it hears it runs none; a search ends "when the node has an anchor it hears". The table's "with an anchor: no search" joins "between searches, and with none to make". Why: the answer gives an anchored node what its search was for, and a first fix would make a carried node fixed and store it so, the bench fault of 2026-11-06 |
| 20 | the heard table's fill ("Neighbour table") | "if the sleepy bit is alone", which leaves out a carried sleepy node; the code takes every beat but an anchorless one (`beat = !hb.anchorless && …`, `relay/heartbeat.rs`), carried or not | "a beat fills the heard table too, carried or not; an anchorless beat does not", as the code does. A carried node with no place must be answered, so the spec follows the code |
| 21 | open item O19 | a sleepy node carried farther than half a period while it hears no relay reads its next anchor a period off | as it is, with the cure to measure: asking every anchor it takes, as a node that knows no position does. The other path to a stale place, a first fix taken while the anchor was silent and stored as fixed, is closed by row 18a |
| 22 | phone link Status, bit 5 and `address` | "placed: it has a place, and `address` holds a position"; `address` "its own, or a sleepy node's anchor's" | bit 5 "it has an address" ("Addresses"); `address` its address's position, zero when bit 5 is clear |
| 23 | phone link Ask's value and error | id(6) status(18), 24 bytes; 0x80 "such as having no place" | id(6) status(25), 31 bytes; at the default MTU its notification lacks what the neighbour gathers and the address. "Each answer the node is given, to the app's ask or its own, is Ask's value from then on". 0x80 "such as sending no heartbeat" |
| 24 | phone link Neighbours, a neighbour's position | "its position" | zero while the node knows no position to rebuild it near |
| 25 | phone link "Sending", why the node takes no message | not said | the app tells the person why from Status: bit 5 clear with bit 2 clear (a relay) or bit 7 set (a sleepy node in anchorless mode) is a node with no place and no anchor, which takes no message while it knows no position, until it has a place or, sleepy, an anchor. A node in its first rotation, bit 6, is not ready for want of a relay; an anchored node not yet answered has neither bit 6 nor bit 7 (a sleepy node's first rotation ends at the first fixed relay it hears, `finish_boot`) and is ready. A relay or anchorless node with no place that still knows its last anchor's position takes messages and is ready, so the line shows only with ready clear. No new bit. The copy: "No place yet: this node needs a GPS fix or a map point before it can send." |
| 26 | "What the protocol omits", No authentication | no forged answer | a forger in reach may answer in an anchor's name a node that knows no position and asked it, first after its ask, with an address whole periods off on either axis: the node's address and every position it rebuilds are off by those periods until it has a place or knows no position again, as after a reboot. Row 8's check bounds it to that |
| 26a | "Fixed and carried", the table's row for a sleepy node with an anchor | "none" | "none, but its first, with no place" (row 19) |
| 26b | "Next hop", the order's step 4 | distance to the destination, nearest first | the same; "a node that knows no position counts every distance as equal". It matters for a sleepy node's own message given to a relay that answered its burst while its anchor is silent, and for a sleepy node with an anchor not yet answered; a node that knows no position and has no anchor takes no message of its own to route (row 18) |
| 26c | "Sleepy nodes", Plugged in and unplugged | a carried relay unplugged turns sleepy at once; a relay with no place unplugged stays a relay on battery, silent, for days (rows above "Which nodes boot knowing no position") | "a carried relay, or one with no place, unplugged ... sleepy at once" (D152 marked). Plugged in: "on its home channel, which is its anchor's until it moves" |
| 26d | phone link "The payload", the card's node address | the node the phone is linked to, or was last | the same, "none while that node's Status has bit 5 clear, as it has no address" |
| 27 | the link's version | 2 | stays 2: "The link's version", below |
| 28 | the air's format | 1 | stays 1 (D208): before the first deployment every board is updated together |
| 29 | the stored record and page layouts | record version 1 (`bark-node/src/store.rs`), page layout 3 (`bark-fw/logic/src/store.rs`) | unchanged: nothing new is kept; the anchor's position is not stored for a carried node |
| 30 | node.md, the carried flag in the stored state | "kept; still since the boot" | "a node stored as carried boots with no place, and its first fix makes it carried there, not fixed, so it stores no place until it is fixed again; one built with a place boots fixed there". `as_built` clears the flag on a build with a place, and only the simulator boots a node carried at a stored place (`relay/boot.rs`) |
| 31 | roadmap | D83, D91, D157, D274 | D276 added; D83, D91, D152, D157 and D274 marked revised by it |
| 32 | `docs/status.md` | the cure first drafted; the silent watch's drift "a rule to decide"; the search's wording and the carried flag "with the cure" | this note's path and cure; those rows marked mended by D276 in the documents |
| 33 | the simulator | every restart boots placed at the position the node had | a restart boots from the record as a board does: plan, step 6 |
| 34 | the bench builds | built with `BARK_LAT`/`BARK_LON` | unchanged for daily work; this change's checks use images built as a release is, with no built-in place (plan, step 6) |

The specification's rules for a node with no place, in `docs/protocol.md` unless named:

| | where | the rule | now |
|---|---|---|---|
| a | "Channel moves" | a relay with no place sends no move's heartbeats | removed (row 15) |
| b | "Position", A node's place | its first accepted fix is its place, fixed, checked against no neighbour | fixed there, or carried there if it is stored as carried, then storing no place until fixed again (row 18a) |
| c | "Position", A node's place | it sends no heartbeat | unless it is a sleepy node with an anchor (row 12) |
| c2 | "Position", A node's place | — | it is not carried (row 13) |
| d | "Position", A node's place | once placed, it rebuilds near its place, and a relay heartbeats | removed (row 12) |
| e | "Heartbeat", slots | a relay with no place gives an answer up | a node that sends no heartbeat (row 15) |
| f–i | "Heartbeat", the burst's table | boot, button, app, own message | one sentence (row 14) |
| j | "Relay choice" | the silent anchor | kept, simpler (row 16) |
| k | "Relay choice", An anchor that turns carried or sleepy | a node with no place leaves such an anchor | removed (row 17) |
| l | "Beats", GPS | it searches, anchor or not | only while it hears no anchor (row 19) |
| m | "Sleepy nodes alone" | its address is its own position | none with no place (rows 2, 18) |
| n | "Positions on the wire" | read near its own or its anchor's | row 10 |
| o, p | "Neighbour status"; phone link "Status" | bit 0 and bit 5 "placed" | "it has an address" (rows 3, 22) |
| q | "Receiving DATA" | — | a node that knows no position and has no anchor takes no message from its application, a relay with no place among them (row 18) |
| r | "Sleepy nodes", Plugged in | — | a relay with no place, heartbeats once it has one (row 2) |
| s | "Sleepy nodes", the unplug table | — | a relay with no place unplugged turns sleepy at once (row 26c) |
| t | "Next hop" | — | a node that knows no position counts every distance as equal (row 26b) |
| u | "Fixed and carried" | — | a sleepy node with an anchor takes its first fix with no place (row 26a) |

**Cost of the asks.** One ask and one answer per boot of a node that knows no
position, rows 5 and 9 apart: the ask, 14 bytes with the ordinary preamble to a relay,
15.68 ms of the node's airtime; the answer, with the long preamble to a sleepy node,
262.72 ms of the anchor's. A node that changes anchor while it knows a position asks
nothing.

**The herd.** After an update over the mesh every node restarts, and every carried
sleepy node under one relay asks it in the same quarter minute: after its first beat,
at once, and its second, 5 to 15 s later. The anchor holds one answer owed to each
("Neighbour status": each neighbour entry, or heard-table node, is marked once) and
pays them from its bucket with the reply reserve kept ("Duty cycle cap"): a full
bucket of 6 s less the 864 ms reserve pays 5.136 / 0.26272 = 19 answers at once; then
the bucket refills 9.83 % of the time, one answer each 0.26272 / 0.0983 = 2.7 s. So N
such nodes under one relay all have an address within about 15 s + 2.7 s × (N − 19)
of their restart: 15 s for 19 or fewer; 15 + 2.7 × (74 − 19) = 163 s, about 2.7
minutes, for 74, the mean of sleepy nodes per relay in "Capacity and sizing" (20 000
over 270), were every one carried.
Other frames of the relay take from the same bucket, so this is the least; an answer
given up after three busy checks is asked again after the node's next beat, 150 to
300 s later. The delay is bounded and stated; step 6 measures it.

**Cost of the silent anchor** (row 16), from the specification's figures. With no
watch, the node misses a worst-case rotation twice and listens the third: a round of
3 × 195 = 585 s holds a listen of 195 s at 5.8 mA, 1.93 mA; duty-cycled receive the
other 390 s at 0.129 mA, 0.09 mA; the windows after its beats, 3.39 s every 225 s at
5.8 mA, 0.09 mA; its beats and asks under 0.01 mA: about 2.1 mA for the radio,
against 0.56 mA with an anchor it hears and at most 0.61 mA in anchorless mode. The
rest of a sleepy node draws about 0.03 mA (0.59 mA in all against 0.56 for the radio,
node.md "The battery"), and its searches while the anchor is not heard, 0.48 mAh in
9 h, 0.05 mA: about 2.2 mA, 767 / 2.2 / 24 = 14.5 days of the cell, about 14, against
54. An anchor that comes back is
found within one round, 585 s. It lasts only while the anchor is silent and no other
relay that holds mail is heard. With a watch it would be cheaper at first, nine misses
before the listen, 2 014 s a round (eight of the nine watches widened), but the watch
widens with the drift since the anchor last timed it and is a rotation wide after about
2.8 days, the radio then on all the time.

**The stall that remains.** A node with no place whose anchor turns carried or sleepy
while it has heard no other relay that holds mail is in anchorless mode with no place:
it sends nothing, receives duty-cycled and so hears almost nothing, until a fix, one
search in 9 h. Keeping such an anchor would keep a node that holds no mail; a relay
that comes into reach answers no beat the node does not send. It is stated in "Relay
choice" and left as it is.

**Asking every anchor, as the cure for O19.** Every sleepy node would ask each anchor
it takes. Sleepy nodes took an anchor 0.36 times an hour each in S4 on 2026-10-19,
0.41 at three times the traffic (`docs/mailbox-anchor-load-2026-10-19.md`), under the
rules then; no later count exists. At that rate a domain's 20 000 sleepy nodes over
13 channels cost every channel 20 000 × 0.36 × 0.2784 s / (13 × 3600) = 4.3 % of its
time with the long preamble, about 5.8 % with the asks and answers lost and repeated,
and 0.7 % if the answer to an asker in its window went with the ordinary preamble, as
a delivery to a node in its window does. That is why it is not taken now (below);
O19 keeps it as the cure to measure, with the preamble.

**A finding apart.** "Capacity and sizing" leaves out the beats: its capacity line
takes only the relays' heartbeats, 3 %, from the usable 35 %, while sleepy nodes'
beats cost 9.85 % of each channel's time. It is for that section's next review, not
for this change.

**The link's version.** Phone link "Versions" says that a later version may append
fields to the values the node writes, Ask's among them, and that "a change to what a
field means takes a new service UUID". Rows 22 and 24 change what bit 5 and a
neighbour's position mean. `AGENTS.md`, "Versions before the first deployment"
(roadmap D208), has every board and phone updated together until the first
deployment, and counts the link's version only with a change to its attribute table,
of which a bonded phone keeps a copy; this change adds, removes and moves no
characteristic. So the version stays 2 and the UUID stays. After the first
deployment the same change would need a new service UUID.

## What is not changed

- The heartbeat's 13 bytes, the short position and its period; DATA's `dst_pos`.
- The ask's 14 bytes; the answer's other fields; the app's asks.
- How a node that knows a position reads short positions, the chain through its
  anchors included.
- A node's place: built, stored as a fixed node, or a map point; a carried node
  stores none and no anchor (D133); a first fix with no place is its place, fixed
  (D83).
- A relay needs its own place, by GPS or a map point.
- The checks on a fix; the searches of a node with a place; a relay's GPS.
- The relay choice but for row 16: first choice, watch, misses, listen, switching,
  and a fixed sleepy node's stored anchor.
- What is stored, and its layouts.

## To decide

**A carried node that reboots on USB.** It is a relay with no place: no heartbeat, no
address, until a fix or a map point, or until it is unplugged (it then turns sleepy at
once, row 26c). Its GPS runs on USB; indoors it may get no fix. The options:

- leave it, as the specification says today: a relay needs a place, and the person
  can set a map point from the app, which the app offers while Status has bit 5 and
  bit 2 clear (row 25);
- a node with no place on USB works as a sleepy node does until it has a place: takes
  an anchor, asks it, is reachable. Its role then no longer follows its power alone,
  and its sleepy flag, which says "on battery" (D71, D72: every heartbeat flag a
  measured property), would be false on USB.

Recommended: leave it. D71 makes the role follow the power and D72 makes each flag a
measured property; a node on USB that says sleepy bends the flag to get a behaviour,
which `AGENTS.md` rules out. The case is a person's own node on their charger, whose
phone is at hand to set a map point.

Rows 18 and 18a were here; the owner said yes to both on 2026-12-12. Nothing from rows
5 and 25 is the owner's: the stored anchor and the Status bits settle them as the code
stands.

Found apart from this change: a node with no place stores nothing at all
(`Node::keep` returns early), so a board never placed loses its home channel, its
role and its battery's scale and drains at each reboot, which the firmware writes
only beside the core's part (`bark-fw/src/store.rs`, `keep_battery`). A carried node
keeps its old record, which holds them.

## Considered and not taken

- **A reference for reading positions**, from the node's fix, its phone or its last
  kept position (`docs/position-reference-2026-12-12.md`), the first cure drafted. A
  node carried about 16 km while off read its address near where it last stood, a
  period off; and it sent the phone's position off the phone, which the app has
  promised never to do. Storing a carried node's anchor is the same reference.
- **Asking every anchor**, which would close O19 for the anchor's position: 4.3 % of
  every channel with the long preamble at the anchor changes measured in 2026-10, 5.8
  % with losses, 0.7 % only with the ordinary preamble in the window, which is an
  exception of its own ("Asking every anchor, as the cure for O19", above). "Capacity
  and sizing" has no room for it as it stands.

## The plan

Each step is written down in this note as it is done.

2. **The specification** (done): `protocol.md` "Nodes" (the term anchor),
   "Channel moves", "Position" (A node's place, the two terms; Fixed and carried),
   "Heartbeat" (the opening, slots, the burst's table), "Neighbour table" (the heard
   table's fill), "Neighbour status", "Addresses", "Next hop", "Receiving DATA",
   "Sleepy nodes" (Plugged in and unplugged), "Relay choice" (A node
   with no place; An anchor that turns carried or sleepy), "Beats" (the anchor's
   position; GPS), "Sleepy nodes alone", "What the protocol omits", "Packet formats"
   (STATUS), "Positions on the wire", "Open items" (O19); `phone-link.md` "The
   service", "Status", "Sending", "The neighbour map" (Neighbours, Ask), "The
   payload" (the card); node.md
   "Implementation notes"; roadmap D276 with D83, D91, D152, D157, D274 marked;
   `docs/status.md`.
3. **Reviews.** Four rounds done, each two reviewers apart, one to break the change
   and one to edit it. The second round's findings led to asking every anchor, the
   third's back to this, the owner's rule; the fourth's to the silent anchor with no
   watch, the two terms defined in "Position", the unplug rule and the next hop. A
   fifth round on this text.
4. **The code's plan.** Its shape, read from: `bark-proto` `wire.rs` (STATUS 39 bytes,
   `STATUS_LEN` 25, the address), `status.rs` (`placed` becomes the address flag, with
   the position), `relay/status.rs` (the answer's address; answering a node in the
   heard table; the node's ask after each beat until its anchor answers; taking only
   the first answer after an ask from its anchor that agrees with the anchor's short
   position), `relay/heartbeat.rs` (`heartbeats`, a sleepy node with an anchor beating
   with no place; the burst's gates `begin_burst`, `burst_due_at`,
   `boot_burst_sleepy` and the scan's `NoPlace`, all on whether the node sends
   heartbeats; a heard position kept unread while the node knows none),
   `relay/motion.rs` (`first_place`; `place_at`, which makes the node `Motion::fixed`
   at its first fix, makes one stored as carried `Motion::carried_at` there, the stored
   record read from `config.node.stored`; `to_keep` then keeps the old record's place
   and the carried flag, as for any carried node), `relay/anchor.rs` (`Follow::Unheard`,
   `Listened::Unheard`, `Left` and `unheard_ends` give way to the kept, not-heard
   anchor; an anchor taken with no position known holds none until the answer;
   leaving it with no place keeps its position to read near), `relay/gps.rs`
   (`searches_anchored` on whether the anchor is heard), `node/relay.rs` (`address`
   none before the answer, `replane`), `tables/neighbours.rs` (`rebuild`,
   `status_due`), `tables/heard.rs`, `relay/forward.rs` (`accepts_send`: rule q, no
   message from the application while the node knows no position and has no anchor;
   for a node that knows no position, row 26b: `choose` drops the distance
   from its order, `owns` owns nothing, `ends_at` ends only at the addressed node,
   `wrong_hop` judges nothing by position, and `self.plane` and each neighbour's
   `local` are not read), `relay/update.rs` (its choices by `local` distance, the same),
   `relay/power.rs` (`power_calls`: a relay on battery with no place turns sleepy at
   once, row 26c), `bark-fw/src/node.rs` (the driver's first fix with no place, and the
   power report), `bark-fw/src/display.rs` (the screen of a sleepy node with an anchor
   and no address); `docs/core-interface.md` (its lines that a node with no place "sends no
   heartbeat" and begins no burst); `bark-link` (Ask's value, 31 bytes; Status bit 5's
   name; a neighbour's position zero); `bark-fw/src/ble.rs` (Ask's length,
   Neighbours); `bark-screen` (its `placed`; `RELAY NO PLACE` stays a relay's);
   `bark-app` (`link.dart` `NeighbourStatus` and `Status.placed`, `session.dart`,
   `settings_screen.dart`, `map_screen.dart`'s burst gate, `debug_screen.dart`
   "Placed" to "Address"; copy that becomes false: `factPlace` "No text can reach a
   node with no place yet", `mapNoPlaceNoBurst`, in en, sv and uk; one line, shown
   while ready is clear for Status bit 5 clear with bit 2 clear or bit 7 set, that the
   node needs a GPS fix or a map
   point before it can send, row 25); `bark-app/README.md` ("Placed: yes"); the
   manual, `site/manual.html` with `site/sv/` and `site/uk/` ("A node must know where
   it stands", "A node carried about first needs its GPS"); `bark-sim` (`boot_stored`
   and `install.rs` `swapped` boot from the record as a board does, the counts below).
5. **The build.** Agents, each in its own checkout: the core and its tests; the link,
   the firmware, the screen and the app; the simulator. Reviewed, then reviewed
   adversarially by other agents. Tests of the core:
   - a sleepy node with no place, stored as carried and with no anchor stored, with
     no fix, takes an anchor, beats at once, asks after that beat, takes the answer's
     position as its address, reads its neighbours right (at 50.45° N, not near 0, 0),
     and takes a text sent to its address;
   - before the answer it has no address, Status bit 5 clear, and the positions it
     heard are rebuilt at the answer;
   - an ask unanswered, or its answer lost, is asked again after the next beat and not
     before; an anchor with an empty bucket answers when it refills;
   - an answer from a node not its anchor, or from its anchor with an address whose
     short position differs, or one not after an ask, is not taken and still goes to
     the app; an anchor that moved between its heartbeat and its answer is taken
     after its next heartbeat; a forged answer whole periods off is taken and shifts
     every position by those periods until a place or a reboot;
   - a node that knows a position and switches anchor asks nothing, and reads the new
     anchor near the old;
   - a node with no place whose anchor answered, then leaving it for none, reads near
     that anchor's position;
   - a fixed sleepy node with a stored anchor asks nothing at boot;
   - an anchor whose neighbour table is full answers from its heard table, a carried
     asker included;
   - a relay with no place answers with bit 0 clear and the address zero, an
     anchorless node with a place its own;
   - a node with no place and no anchor sends no heartbeat and no burst, and takes
     no message from its application; a relay with no place takes none either, and
     one that knows its last anchor's position takes one;
   - a node stored as carried is carried at its first fix, stores no place, boots
     again with none, and is fixed after four hours still; a board built without a
     place and never placed is fixed at its first fix;
   - a listen by a node with no place that hears no relay that holds mail keeps the
     anchor, still counted not heard, and its watch widens as any; one whose anchor
     turned carried or sleepy is in anchorless mode;
   - a node with no place whose anchor is heard runs no search, and searches once its
     anchor is missed;
   - a silent anchor kept for days: no watch, a listen a rotation in each three, the
     radio's mean current bounded near 2.1 mA after a week as after an hour;
   - plugged in with no place: a relay, no heartbeat, no address; unplugged: sleepy at
     once, beats to an anchor and asks it;
   - a node that knows no position, its anchor silent, hands its own message to a
     relay that answered its burst, every distance counted equal.
   Of the wire: STATUS round-trips at 39 bytes and is rejected at 32; its airtime
   28.48 ms. Of the link and the app: Ask's value at 31 bytes and at the 20 a default
   MTU notifies; a neighbour's position zero; the card ("The payload") carries the
   node's address only while Status bit 5 is set.
6. **Simulations, then boards and a phone.** `district`, `s4-capacity` and
   `dense-movers`, a few seeds each, on `main` and on the branch, restarts booting
   from the record as a board does:
   - an update over the mesh that restarts every node: for each carried sleepy node
     the time from its restart to its first beat and to its address, against "The
     herd" above, and the texts sent to such nodes and delivered;
   - the herd under one relay, 20 and 74 carried sleepy nodes rebooted together:
     asks per node, collisions, time to an address, the relay's bucket. If the
     figures show the herd costs asks or time beyond "The herd", the ask goes at a
     random time within the beat's window; no rule is added before;
   - a carried node with no place whose anchor goes silent: the time to its next
     anchor and its current, `main` against the branch;
   - for O19: the anchor changes per sleepy node-hour under today's rules, and the
     channel time that asking every anchor would take, with each preamble.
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

### Code plan

Step 4, read from the code on this branch. The shape, by module:

- **What a node knows of positions**, one home, `node/relay.rs`: `reads_near()`
  gives the position it rebuilds short positions near, or none: its anchor's
  while it has one and knows it, else its place, else the last anchor's
  position it knew (a field of the node, `last_anchor`, set whenever it knows
  its anchor's); `knows_position()` is `reads_near().is_some()`;
  `address()` becomes `Option<Position>` ("Addresses"); `short_to_send()`
  gives the short position its heartbeats carry, or none: a sleepy node's
  anchor's, known or not, else its place's. Every `placed()` check that
  stands for one of these goes through them: the heartbeat's short
  position, `heartbeats()`, the burst's gates (`begin_burst`,
  `burst_due_at`, `boot_burst_sleepy`, `burst_at_once`, `scan`, whose
  refusal is renamed `NoScan::NoPosition`), a move's heartbeats
  (`moved_from`), the plane's centre (`replane`: `reads_near`, origin while
  none), the owner rule (`owns`: only with an address).
- **The anchor**, `relay/anchor.rs`: `Anchored` keeps `known`, whether the
  node knows the anchor's position (set at a take when the node knows a
  position, the entry having been read near it; at a stored anchor; at a
  first place; at the answer), and `asked`, an ask to it gone and not yet
  answered. `set_anchor` sets `last_anchor` when known. The silent anchor
  of a node with no place: `Follow::Unheard` and its watch go; `Anchored`
  keeps `unheard`, and the follow is `Asleep` with a worst-case rotation
  (no watch), so the misses, the listen at the second, `anchor_silent`
  and `anchor_unheard` follow the rules already there; a heartbeat that
  times the anchor's slots outside a listen sets no watch while unheard;
  `Listen::drifted` and `Expect::drifted_at_most` go; a decoded frame no
  longer ends it (`received`); a place does (`first_place`).
- **The ask and the answer**, `relay/status.rs`: one function, called where a
  beat on the anchor's channel has gone (a beat, a change, a burst's last),
  marks the anchor to be asked while `known` is false; `status_check` sets
  `asked` when an ask to the anchor goes; `status_heard` gives every answer
  to the app and takes the first from the anchor after an ask when bit 0 is
  set and its address's short position is the anchor's, then rebuilds every
  neighbour near it and replanes. An ask from a sleepy node in the heard
  table is answered: the heard table marks it (`HeardNode` packs `missed`
  and the new mark in one byte, staying 24 bytes), `next_status` serves a
  neighbour's answer, then a heard node's, then an ask; the frame goes on
  the heard table's home channel with the long preamble.
- **The wire and the status**, `wire.rs`, `status.rs`: `Status::placed`
  becomes `address: Option<Position>`; STATUS appends `address(7)`, zero
  when bit 0 is clear; `STATUS_LEN` 25, the frame 39. `bark-link`'s Status
  takes `address: Option<Position>` for bit 5 and its field; Ask's value is
  31 bytes; a neighbour's position is zero while the node knows none.
- **Heartbeats heard**, `relay/heartbeat.rs`: read near `reads_near()`, near
  the origin while it knows none: the short position is kept, as
  `Position::from_short` keeps the low bits, and rebuilt by
  `Neighbours::rebuild` when it comes to know one.
- **The place**, `relay/motion.rs`, `relay/boot.rs`: `Motion::at_boot` gives a
  node stored as carried no place whatever it was built with (the driver's
  `as_built` clears the flag on a build with a place), so the branch in
  `start` that made it carried at its position goes; `place_at` makes a
  node stored as carried (`self.stored`) `Motion::carried_at` its first fix;
  `to_keep` then keeps the old record's place with the carried flag, as for
  any carried node; `first_place` rebuilds near the place, knows the
  anchor's position, ends the unheard follow.
- **GPS**, `relay/gps.rs`: `searches_anchored` gives way to whether a node
  with no place has no anchor or one not heard (`anchor_unheard`); a search
  ends when it has an anchor it hears (`gps_anchored` always, and
  `gps_fire` ends one under way when the anchor is heard again).
- **Power**, `relay/power.rs`: `power_calls` turns a relay on battery with no
  place sleepy at once, as a carried one.
- **Forwarding**, `relay/forward.rs`: `accepts_send` asks `knows_position()
  || anchor().is_some()`; for a node that knows no position `choose` counts
  every distance equal, `ends_at` ends only at the addressed node,
  `wrong_hop` counts the hop wrong (it does not know the receiver's
  position, spec "Hop count"); `owns` needs an address. `relay/update.rs`:
  the view carries the address and whether the node knows a position, and
  counts every distance equal without one.
- **Drivers**: `bark-fw` (Status from `status.address`, the neighbours'
  positions zero while the node knows none, Ask's length), `bark-screen`
  (`placed` stays the place, for `RELAY NO PLACE`), `bark-cli` (the answer
  and Status), `bark-sim` (address an `Option`; a restart boots from the
  record as a board does, by `Motion::at_boot`; a scenario for the herd);
  `docs/core-interface.md`.
