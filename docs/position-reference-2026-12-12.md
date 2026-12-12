# Reading positions without a place: the reference

*2026-12-12. Step 1 of "Changing the protocol" (`AGENTS.md`): the change as a list,
what is and what will be, with the plan. Nothing here is built. The owner chose the
change in substance; the choices it forces are under "To decide", for his answer.*

## What goes wrong

A heartbeat carries a node's position in 4 bytes, the low 16 bits of its latitude and
of its longitude count (spec "Positions on the wire"). A hearer rebuilds the full
position as "the one candidate within half a period of its own on each axis, a sleepy
node's anchor's while it has one". The period is 65 536 counts: 39.1 km north-south,
24.9 km east-west at Kyiv's 50.45° N. A node with no position of its own therefore
cannot read any position it hears; the code reads them near latitude 0, longitude 0
(`Config::node.position`'s default) and reads them again at its first place
(`Neighbours::rebuild`).

A carried node has no place after a reboot. Its record does hold a position, where it
stood when it was last fixed (`Node::to_keep` in `bark-proto/src/node/relay.rs`), but
the boot throws it away: `Motion::at_boot` (`relay/motion.rs`) gives a node stored as
carried, on a board built without a place, `Motion::Unplaced`, as roadmap D133 and spec
"Position" ("A carried node stores none") require. The reason is the bench fault of
2026-11-06 (`docs/gps-bench-2026-11-06.md`): a carried node that booted at its stored
place, 1250 km off on one board, heartbeated that place, read every neighbour near it,
and dropped every true fix as beyond them all; its neighbours, reading its heartbeat,
dropped their own fixes too.

So after every reboot, an update over the mesh included, a carried sleepy node:

- takes an anchor ("Relay choice", First choice) but reads the anchor's position near
  0, 0, so it has no address (`Node::address`), and its phone shows none (phone link
  "Status", bit 5);
- sends no beat: `Node::heartbeats` (`relay/heartbeat.rs`) returns false while
  `Motion::placed` is false, as spec "Position" says ("sends no heartbeat before it
  has a place");
- is out of everyone's reach until a fix that passes the checks: it searches 60 s at
  boot and, that failing, once every 9 h (`gps::BACKOFF`, spec "Beats": "A node with
  no place searches until it has one, anchor or not"). Indoors that is hours, often
  days.

A throwaway test of the core today: no beat in 10 h with no fix; a beat and a delivery
at the moment of a fix. After an update over the mesh every carried sleepy node in
the mesh is in this state at once. A fixed node is not: it keeps its place.

Neither the simulator nor the bench can show it. The simulator boots a restarted node
from its own last configuration, `NodeFacts::placed` true and its position the one it
had (`Sim::boot_stored` in `bark-sim/src/sim.rs`, `swapped` in `bark-sim/src/install.rs`);
its `[places] none` share, which builds some sleepy nodes with no place at the start
only, is 0.0 in every city scenario. Bench images are built with `BARK_LAT`/`BARK_LON`,
and `bark_fw_logic::store::as_built` then puts the built place in the record and
clears the carried flag.

The specification has twelve rules for "a node with no place" (listed under "The
change", below row 24). One of them, in "Relay choice", keeps a silent anchor for such a node
because it could not be found in anchorless mode ("A listen by such a node that hears
no relay that holds mail leaves it its anchor, with a watch as wide as its last
ordinary one, and it counts no miss until ..."); that rule had two faults found today.

## The change

The owner's words, in substance: a sleepy node with an anchor takes the position of
its anchor; a node in a pocket uses its own GPS when it can, the phone's GPS when that
does not work, and its last position when that does not work.

So the short position stays on the air, and every node reads short positions near a
**reference**: its address when it has one, else the last position it knew, from its
phone or kept across a reboot. The reference is for reading positions only. It is not
the node's place, not its address, and never sent on the air. A sleepy node with an
anchor then works by its anchor's position, as spec "Beats" (GPS) already says, and
the special rules for a node with no place mostly go. The only node left with no
reference is one never placed, never paired with a phone that gave its position, and
never fixed.

| # | thing | is | will be |
|---|---|---|---|
| 1 | where short positions are read | "within half a period of its own on each axis, a sleepy node's anchor's while it has one" ("Positions on the wire"); the local plane is centred on the node's address (`Node::replane`); a node with no place reads near 0, 0 | near the node's reference, the plane centred on it. A node with an address (its place, or a sleepy node's anchor's position) reads near that, as now. One without reads near the last position it knew: the phone's latest (row 4), else the one kept across a reboot (row 5) |
| 2 | the reference's sources and order | none: a place or nothing | 1. its own accepted fix, which for a node with no place is its place (row 8); 2. its phone's position; 3. the position kept across a reboot. A higher source replaces a lower one; a later phone position replaces an earlier one; a fix replaces both. Each time the reference changes for one from a fix or the phone, the node reads again near it every position it holds, its anchor's included, as `Node::first_place` does at a first fix today. A reference is never dropped, only replaced |
| 3 | a sleepy node with an anchor | works by its anchor's position only once it has a place: "its address, the position its beats carry, the centre of its flat plane and the point it rebuilds short positions near" ("Beats", GPS) | the same whatever its own place: its anchor's position, read near its reference when it takes the anchor and near the old anchor's at each switch, is its address and its reference |
| 4 | the phone's position | no such thing: the only position the app writes is a map point, which pins the node (phone link "Settings", Map point; spec "Position", The map point) | a new write from a paired phone: the phone's position, 7 bytes in the radio's encoding. The node takes it as its reference while it has no place, and keeps it (row 5); with a place it ignores it (To decide 4). It never becomes the node's place or address. Details: To decide 9 to 11 |
| 5 | what a node keeps across a reboot | a fixed node: its place (node.md "Implementation notes", "Stored state"); a carried node: where it stood when last fixed, which the boot discards; a node with no place: nothing at all (`Node::keep` returns early), so not its home channel, its role, nor the battery's scale and drains, which the firmware writes only beside the core's part (`bark-fw/src/store.rs`, `keep_battery`) | every node with a place or a reference keeps its record. Its position field holds a fixed node's place, as now; else the node's reference, written when the reference lies beyond the carried radius, 250 m, of the one kept (To decide 6). A carried sleepy node still keeps no anchor |
| 6 | the stored record's layout | 32 bytes, record version 1 (`bark-node/src/store.rs`, `VERSION`), flags 0x01 to 0x40 used; page layout 3 (`bark-fw/logic/src/store.rs`, `LAYOUT`) | flag 0x80, "no place": the position field is a reference only. A carried record's position is a reference too, as its flag says now. The fields and their offsets stay; whether either version counts up: To decide 7 |
| 7 | the carried flag across a reboot | node.md says "carried flag: kept; still since the boot". On a board it never is: `Motion::at_boot` makes a carried node built without a place `Unplaced`, whose first fix makes it fixed, and `as_built` clears the flag on a build with a place. Only the simulator keeps it | kept: a node stored as carried boots carried, with no place and its kept position as its reference (To decide 3) |
| 8 | a node's place | "built with one, has one stored as a fixed node, or has a map point"; a node with no place "takes its first accepted fix as its place, fixed, at once" ("Position", A node's place) | unchanged, but for a node that boots carried (To decide 3). A reference does not make a place |
| 9 | who heartbeats | "sends no heartbeat before it has a place" ("Position"); `Node::heartbeats` | a node with a place, as now, and a sleepy node with an anchor, place or not: its beats carry its anchor's short position, copied from the anchor's heartbeat, so they are true whatever its reference (To decide 1). A node with neither sends none |
| 10 | a relay with a reference and no place | does not exist; a relay with no place sends no heartbeat, gives up its answers ("Heartbeat", "Channel moves") and its GPS runs by the relay's rules (node.md "A relay's GPS") | the same: its own heartbeat carries its own position, which it lacks. It reads its neighbours near its reference, so its neighbour map and the routing of its own application's messages are right where the reference is (To decide 5) |
| 11 | a sleepy node plugged in with no place | "its address becomes its own position, or its first fix within a search's limit if that is far" ("Sleepy nodes", Plugged in and unplugged); with none, `Motion::plugged_in` does nothing and it relays with no heartbeat | the same: a relay with no place (row 10) until its first fix, which its relay GPS, running on USB, looks for |
| 12 | a sleepy node with an anchor and no place: address and Status | no address; Status bit 5 clear and `address` zero | its anchor's position, read near its reference; with no reference, none (row 17) |
| 13 | its beats and bursts | none: no beat; the app's burst and its own message's are refused or not begun ("Heartbeat", the burst's table) | as any sleepy node with an anchor ("Beats"). The burst at boot stays a placed node's only: at boot it has no anchor yet, so no position to send |
| 14 | its GPS searches | "A node with no place searches until it has one, anchor or not" ("Beats"): 60 s at boot, then once in 9 h after each search that found nothing (`relay/gps.rs`, `searches_anchored`) | the same (To decide 2): a fix is what gives it a place and corrects a wrong reference (row 16) |
| 15 | anchorless mode with no place | "its address is its own position, and it owns it" ("Sleepy nodes alone"); the node cannot beat, so "Relay choice" keeps it a silent anchor instead (`Follow::Unheard`, `Listened::Unheard` and `Listened::Left` in `relay/anchor.rs`) | it enters anchorless mode as any sleepy node does. With no place it has no address and sends no beat; it forwards what it is given, takes the first relay that holds mail it hears, and searches as "Beats" says. The silent anchor and its rules go (the list below, j and k) |
| 16 | the checks on a fix | the 3 km check compares a fix with the known relays' positions, read near the node's own; a node with no place "checks that fix against no neighbour" ("Position", A node's place) | unchanged, and this is what keeps the reference from locking itself in. A node that has only a reference has no place, so its first fix is checked against no neighbour, becomes its place, and every position is read again near it. A wrong reference is corrected by that fix or by the phone's position; nothing the node reads near a wrong reference can drop the fix that corrects it. A placed node's fixes are checked as now (open item O19 stays for it) |
| 17 | phone link Status | bit 5: "placed: it has a place, and `address` holds a position; else `address` is zero"; the app shows the person's card only with it set (`bark-app/lib/session.dart`, `address`) | bit 5 says that `address` holds the position of the node's address: its place, or its anchor's read near a reference. A node whose anchor it read with no reference has none to give (To decide 8) |
| 18 | neighbour status, bit 0 "placed" | "bit 0 placed" ("Neighbour status") | unchanged: it has a place |
| 19 | phone link Neighbours, `own` | "the node's own position, zero while it has none" | unchanged: never the reference |
| 20 | the link's table and version | link version 2, each side's `oldest` its own (phone link "Versions"); Map point `28bc0007` is the only position a phone writes | a new characteristic for the phone's position (To decide 9), so the table changes and the link's version counts up to 3, `oldest` 3 on both sides (`AGENTS.md`, "Versions before the first deployment") |
| 21 | the app | asks for the phone's position only when the person asks, to set a map point or to see themselves on the map; "The position is used where it is asked for and never sent or kept" (`bark-app/lib/phone_place.dart`) | also writes it to its paired node as row 4 says, with the person's leave (To decide 10); the manual (`site/manual.html` and its translations) says so where it tells of `RELAY NO PLACE` and of location |
| 22 | the specification's rules for a node with no place | see the list below the table | each stays, goes or changes as that list says |
| 23 | the simulator | every restart boots placed at the position the node had; `[places] none` = 0.0 in the city scenarios; senders learn an address only from a node with a place (`Sim::own_address`, `address_of` in `bark-sim/src/traffic.rs`) | its nodes are built as a release image is, with no place; a fixed node's place comes from its stored record, written at setup, and a restart boots from the record alone, so a carried node restarts with no place as a board does. `[places] none` goes back above 0 in the city scenarios. A phone that connects gives its node its position on a share of the connections. Counted: each node's time with no address, the time from a restart to its first beat, and the texts to nodes restarted while carried |
| 24 | the bench builds | built with `BARK_LAT`/`BARK_LON`, which `as_built` puts over the stored place, and clears the carried flag with | unchanged for daily work; the checks of this change use images built as a release is, with no built-in place, the relays placed by a map point from a phone (plan, step 6) |

The specification's rules for a node with no place, in `docs/protocol.md` unless named:

| | where | the rule today | will be |
|---|---|---|---|
| a | "Channel moves" | "A relay with no place, which has sent no heartbeat, sends none." | stays |
| b | "Position", A node's place | "takes its first accepted fix as its place, fixed, at once, without the carried rule below; its driver checks that fix against no neighbour" | stays, but a node booted carried takes that fix as its position, carried (To decide 3) |
| c | "Position", A node's place | "sends no heartbeat before it has a place" | changes: before it has a place, unless it is a sleepy node with an anchor (row 9) |
| d | "Position", A node's place | "once placed, rebuilds the positions it heard near its place, and a relay heartbeats from then, as at boot" | stays, stated once with the reference: whenever the reference changes for a fix or the phone's position, every position held is read again near it |
| e | "Heartbeat", Slots | "A relay with no place, which sends no heartbeat, gives an answer up when it falls due." | stays |
| f | "Heartbeat", the burst's table, the boot | "a sleepy node's at boot, if it has a place" | stays (row 13) |
| g | "Heartbeat", the burst's table, the button | "none if the node has no place" | stays: the button turns the node relay |
| h | "Heartbeat", the burst's table, the app | "the node refuses the app when it has no place" | changes: when it sends no heartbeat (row 9); phone link "The neighbour map", Ask, "such as having no place", with it |
| i | "Heartbeat", the burst's table, a sleepy node's own message | "unless one runs or the node has no place" | changes as h; a node with an anchor in doubt of it always has one |
| j | "Relay choice", After a reboot | "A node with no place sends no heartbeat ..., so in anchorless mode it could not be found. A listen by such a node that hears no relay that holds mail leaves it its anchor, ... Whether it has a place when the listen ends decides which rule it follows." | goes (row 15) |
| k | "Relay choice", An anchor that turns carried or sleepy | "A node with no place leaves such an anchor as any node does, as a carried or a sleepy node holds no mail: with no other relay heard it has no anchor, sends nothing, and takes the first relay that holds mail it hears." | goes: the rule before it and "Sleepy nodes alone" say the same for every node |
| l | "Beats", GPS | "A node with no place searches until it has one, anchor or not." | stays (To decide 2) |
| m | "Sleepy nodes alone" | "its address is its own position, and it owns it" | gains: with no place it has none, and sends no beat (row 15) |
| n | "Positions on the wire" | "within half a period of its own on each axis, a sleepy node's anchor's while it has one" | changes: of its reference, as "Position" defines it (row 1) |
| o | "Neighbour status" | "bit 0 placed" | stays |
| p | phone link "Status" | bit 5 "placed" | changes (row 17, To decide 8) |
| q | "Open items", O19 | a sleepy node carried farther than half a period while it hears no relay | gains the trip made while off (below, "The weak spot") |

Besides the specification: node.md "Implementation notes" (the stored state's rows,
"Not kept"), `docs/core-interface.md` (`NodeFacts::placed`, which "stores nothing";
the stored state; a new `AppCommand` for the phone's position), and a roadmap row
for the decision.

**The weak spot.** A node carried while it is off, which boots with no fix and no
phone, reads near its kept position. Its anchor lies within the hearing radius, 3 km,
of it, so it reads its anchor right while it lies within half a period less 3 km of
its kept position: 16.5 km north-south, 9.4 km east-west at 50.45° N. Farther, it
reads its anchor a whole period off: its address is wrong by 39.1 or 24.9 km, so
texts to it, sent to that address, end at the wrong owner or come back as no way. It
still beats right, since its beats copy the anchor's low bits; its own texts reach its
anchor; and nothing it sends carries a position read near the wrong reference, so its
neighbours are not misled, as they were by the bench fault of 2026-11-06. Its next
anchor it reads near the wrong one, so the error stays until a fix (row 16) or its
phone's position (row 2) corrects it. This is the trip of open item O19, made while
off instead of while hearing no relay.

## What is not changed

- The packet formats on the air and the format version, 1; the heartbeat's 13 bytes.
- The short position, 4 bytes, and its period; DATA's `dst_pos`, 7 bytes.
- What an address is: a position and a node ID ("Addresses"); a relay's is its own
  position, a sleepy node's its anchor's.
- The checks on a fix: the 3 km check, the C/N0 check, and no check against
  neighbours for a node with no place.
- A relay keeps its first accepted fix (roadmap D63); the carried and fixed rules and
  their numbers; the map point's rules (roadmap D84).
- A sleepy node with an anchor takes no fix and runs no search once it has a place
  (roadmap D91).
- A carried sleepy node keeps no anchor across a reboot; a fixed one keeps its
  anchor; the home channel kept as node.md says.
- The burst at boot, the first rotation, the relay choice's watch, listen and
  switching but for the rules of rows j and k.
- A relay's GPS (node.md "A relay's GPS").
- The neighbour status frame, and phone link Neighbours.
- What a fixed node keeps, and every board built with a place.

## To decide

1. **Does a sleepy node with an anchor beat when it has no reference at all?** The
   owner's words tie beats to knowing where the node is; but a beat copies the
   anchor's low bits and so is true either way. Recommended: yes, every sleepy node
   with an anchor beats; the rule then needs no condition, and a wrong or missing
   reference can never make a beat false. Such a node still has no address to give
   (row 17), so it gains only for texts to an address someone already holds.
2. **Does a sleepy node with an anchor and no place still search?** The two readings
   differ: "uses its own GPS when it can" says yes; roadmap D91 says an anchored node
   runs no search. Recommended: yes, as today, until it has a place: 60 s at boot,
   then once in 9 h, 0.054 mA at most, a tenth of its current (`gps::BACKOFF`). Without
   it a wrong reference (the weak spot) is corrected only by a phone.
3. **Does a node stored as carried boot carried?** node.md says the flag is kept,
   while D83 and D133 make the first fix of a node with no place a fixed place.
   Recommended: it boots carried, and its first fix is its position, carried, as any
   carried node's; four hours still make it fixed. A node in a pocket that reboots is
   still in a pocket, and a fixed place there would let it hold mail and own
   positions it is about to leave.
4. **Does the phone's position serve a node that has a place?** The owner's order puts
   a fix first, but a placed node's last fix may be hours old and far (open item
   O19). Recommended: no; the phone's position serves only a node with no place. A
   placed node's place is checked and measured by its own rules, and a phone's
   position that moved it would be a second, unchecked source of position. O19 stays
   open.
5. **Does a relay with a reference and no place heartbeat?** Recommended: no, as now;
   its heartbeat would carry a position it does not have, and its neighbours would
   route by it. It relays from its first fix.
6. **When is the kept position written?** Recommended: when the reference lies beyond
   the carried radius, 250 m, of the one kept: an error of 250 m beside a tolerance of
   9.4 km. A car at 130 km/h writes 520 records an hour; the store's 92 slots a turn
   and 20 000 turns are 1.84 million records, 3 500 hours of such driving. A
   coarser step, such as the hearing radius, 3 km, writes twelve times less and
   costs 3 km of the tolerance.
7. **Does the stored record's version count up?** The record's own rule keeps the
   version for "a field added in bytes older records leave zero, behind its own
   flag", which flag 0x80 is, and an older carried record's position is a true last
   position. `AGENTS.md` says the stored layouts keep counting. Recommended: keep
   record version 1 and page layout 3, by the record's rule; counting to 2 would make
   every board forget its home channel, anchor and battery calibration once.
8. **What does Status bit 5 say?** Its byte has no free bit, and a value notified must
   fit 20 bytes, which Status fills. Recommended: bit 5 says that `address` holds the
   position of the node's address, which is what the app reads it for (the card);
   "placed" stays in the neighbour status and on the screen. The app's debug screen's
   "Placed" row becomes "Address".
9. **How does the phone give its position?** Recommended: a new characteristic,
   `28bc0012-…`, write, position(7), paired phones only as Map point is ("Public
   nodes"). A third value of Map point would make one characteristic mean two things.
   Either changes the table, so the link's version counts up to 3.
10. **When does the app send it, and with whose leave?** The app now promises the
    position is "never sent or kept". Recommended: at every connection of a paired
    phone, as it writes Clock, when the person has allowed the app the phone's
    location; the app asks once, with one line of why ("Your node uses your phone's
    location when it has no GPS fix"), and a setting turns it off. The node keeps it
    and sends it nowhere: not in Status, Neighbours or any frame.
11. **Which phone positions does the app send?** Android may give a position from the
    mobile network, off by a kilometre or more. Recommended: any whose stated accuracy
    is within the hearing radius, 3 km, which the reading tolerates; no older than the
    connection.
12. **Does a node with no reference keep its record?** Today a node with no place
    keeps nothing, not its home channel, role or battery calibration. Recommended:
    no, as now. The flags byte has no bit left to say "no position", and a zero
    position would read as a reference at 0, 0; the loss of its home channel and
    calibration is a fault of its own, outside this change, to be noted for later.

## The plan

The steps that remain, each written down in this note as it is done.

2. **The specification.** Rewritten as if written so from the start: `protocol.md`
   "Position" (a node's place and its reference, stated once), "Positions on the
   wire", "Heartbeat" (the burst's table), "Relay choice" (After a reboot; An anchor
   that turns carried or sleepy), "Beats" (GPS), "Sleepy nodes" (Plugged in and
   unplugged), "Sleepy nodes alone", "Neighbour table" (position), "Open items" (O19);
   `phone-link.md` "The service", "Status", "Settings", "The neighbour map" (Ask),
   "Versions", "Public nodes"; node.md "Implementation notes"; `core-interface.md`;
   a roadmap row; `site/manual.html` with `site/sv/` and `site/uk/`.
3. **Reviews.** Two agents, apart, set to break the specification's change and to
   edit it hard; weighed, corrected, reviewed again after a large correction.
4. **The code's plan.** Its shape, read from: `bark-proto` `relay/motion.rs` (the
   motion holds a reference; carried with no place), `relay.rs` (`address`, `replane`,
   `to_keep`, `keep`), `relay/heartbeat.rs` (`heartbeats`, the burst's gates),
   `relay/anchor.rs` (`Follow::Unheard`, `Listened::Unheard` and `Left` go),
   `relay/gps.rs`, `relay/boot.rs`, `tables/neighbours.rs` (`rebuild`), `store.rs`,
   `node.rs` (`NodeFacts`), `event.rs` (the phone's position), `status.rs`, `wire.rs`;
   `bark-node/src/store.rs` (flag 0x80); `bark-fw/logic/src/store.rs` (`as_built`);
   `bark-fw/src/node.rs` and `ble.rs`; `bark-link` (the characteristic's codec);
   `bark-app` (`link.dart`, `session.dart`, `phone_place.dart`, the settings, the
   permission's line, l10n); `bark-sim` (`sim.rs` setup and `boot_stored`,
   `install.rs` `swapped`, `traffic.rs` addresses, the counts, the scenarios).
5. **The build.** Agents, each in its own checkout: the core and its tests; the
   firmware and the store; the link and the app; the simulator. Reviewed, then
   reviewed adversarially by other agents. Tests: a node stored as carried, with no
   fix, beats within a rotation of its reboot and takes a text to its address (the
   inverse of today's throwaway test); one whose kept position is a period off gives
   a wrong address, and a fix, checked against no neighbour, and the phone's position
   each correct it; a node with no reference beats and gives no address; a relay with
   a reference and no place sends no heartbeat; the record round-trips flag 0x80 and
   reads an older record as before; anchorless mode with no place sends no beat.
6. **Simulations, then boards and a phone.** `district`, `s4-capacity` and
   `dense-movers` with `[places] none` above 0 and an update over the mesh that
   restarts every node, on `main` and on the branch, a few seeds each: the time each
   node has no address, the time from a restart to the first beat, and the texts to
   nodes restarted while carried, with the delivered share otherwise unchanged. On the
   boards, with images built as a release is, with no `BARK_LAT`/`BARK_LON`: a relay
   placed by a map point from the Pixel, and a sleepy node on battery carried outdoors
   until its Status says carried. Indoors, out of the sky, it is restarted by an
   update over the mesh and by its reset button. On `main` it shows no address and
   the relay never lists it; on the branch it shows its anchor's address within a
   rotation, and a text from the Pixel reaches it. Then the phone: a board with an
   erased store and no fix shows no address until a paired Pixel connects, and a
   position written 40 km off by `bark-cli` as a paired phone shows the weak spot, which a
   fix under the sky or the Pixel's true position then corrects.
