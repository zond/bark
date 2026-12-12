# At a sleepy node, relays before sleepy nodes in a full neighbour table

*2026-12-12. Steps 1 and 2 of "Changing the protocol" (`AGENTS.md`): the change as a
list, what is and what will be, with the plan. The owner approved the change on
2026-12-12: "we already have a priority system for which nodes go onto the routing
table if they are too many, right? Let relays stay before sleepers, that makes
sense." A review the same day found the step wrong at a relay and right at a sleepy
node, and it was narrowed to sleepy nodes. Step 2, the specification, is done on the
same branch: `protocol.md` "Neighbour table" and roadmap D277, with D12 and D68
marked. Steps 4 to 6 are written down under "Built" and "Measured", in the simulator
only.*

## What goes wrong

A node keeps up to 64 neighbours (specification, "Neighbour table"). When the table is
full, a newcomer takes the place of the least recently heard demoted entry, else of the
least recently heard entry that has missed a worst-case rotation, 195 s, else, for a
fixed relay within 50 m, of an entry beyond 50 m; else it is turned away. A sleepy node
with an anchor takes no place: it enters only a free one.

Measured in `scenarios/herd-after-update.toml`, seed 1: 100 sleepy nodes that know no
position, within 30 m of one relay, reboot together at 1800 s. Each that takes its
anchor beats at once and again 5 to 15 s later (specification, "Beats", "Relay
choice"). One of them, leaf 19, listens for a relay through its boot, sleepy from the
start: a node on battery is sleepy at boot ("Sleepy nodes", Plugged in and unplugged),
and the code runs the first rotation with the node sleepy (`relay/heartbeat.rs`
`heard`, `relay/boot.rs` `finish_boot`). It hears the others' beats first, and they
fill its 64 places. When the relay's heartbeat comes, at −71 dBm, no entry is demoted,
none has been silent for 195 s, since all beat within the rotation, and the
owner-radius step finds nothing: the node knows no position, and every entry is within
30 m anyway. The relay is turned away. Leaf 19 ends its boot knowing no relay and is in
anchorless mode; with no place it sends nothing and hears almost nothing ("Sleepy
nodes alone", "Relay choice", A node with no place), unreachable until a GPS fix, one
search in 9 h.

The run's summary: `boots Own sleepy: 100; ... anchor 99/100`, and one spell without an
anchor open at the end.

A node with a place recovers from the same squeeze only because it beats on its own in
anchorless mode, a relay answers, and by then the sleepy entries have aged past 195 s.
The cause is general for a sleepy node: a table full of sleepy nodes with an anchor
turns a relay away until one of them has been silent for a rotation, and a decision
taken in that time, as the first choice of an anchor, is taken without the relay.

## The change

At a sleepy node, a sleepy neighbour with an anchor gives way to a relay that holds
mail. A relay's table is as today.

| | is | will be |
|---|---|---|
| a newcomer that may take a place | a relay, or a sleepy node not anchored (the specification said "a relay"; the code also lets a sleepy node in anchorless mode through steps 1 and 2) | the same, said as it is: any node but a sleepy node with an anchor, and no burst's heartbeat of a sleepy node |
| step 1 | the least recently heard demoted entry | the same |
| step 2 | the least recently heard entry, if it has missed a worst-case rotation | the same |
| step 3 | for a fixed relay that holds mail, within 50 m: the least recently heard entry beyond 50 m | at a sleepy node, for a relay that holds mail: the least recently heard sleepy node with an anchor |
| step 4 | none | step 3 as it was |
| the entry never taken | "a sleeping node's anchor" | "this node's own anchor", the one the code pins |
| a relay's table | | no change |
| a sleepy node with an anchor as newcomer | takes no place | the same |
| packets on the air, stored layouts, the phone link | | no change |

The order as it will read, each step with its reason:

1. **A demoted entry**: it does not answer.
2. **An entry silent for a worst-case rotation**: it has fallen silent.
3. **At a sleepy node, for a relay that holds mail, a sleepy node with an anchor**: a
   sleepy node takes its anchor among such relays and hands its own messages to them;
   a sleepy neighbour with an anchor serves it only as a last resort. A relay turned
   away at boot leaves it with no anchor, and with no place of its own out of reach.
4. **For a fixed relay that holds mail within 50 m, an entry beyond 50 m**: a relay
   turned away would have its messages claimed by this node (D68).

Each takes the least recently heard entry it allows; this node's own anchor is never
one.

### Which newcomers count

A relay that holds mail: neither sleepy nor carried ("Nodes"). It is the narrowest
that serves both of a sleepy node's uses of a relay:

- **Its anchor.** A sleepy node takes as its anchor only a relay that holds mail
  ("Relay choice": the first choice a fixed relay, switching and the listens a relay
  that holds mail; `relay/anchor.rs` `strongest_relay` filters on `holds_mail`). A
  carried relay is never its anchor.
- **Its own message.** It goes to its anchor or, its anchor silent, to a relay that
  answered its burst ("A sleepy node's own message"). Only a relay neither carried nor
  leaving answers a burst ("Heartbeat", answers). Otherwise it goes to its next hop as
  any node's does, where a carried relay is a candidate like the rest; keeping carried
  relays for that alone would buy little, as a carried relay moves on.

So a carried relay heard at a full table is treated as today: steps 1, 2 and 4 only.

### Why only at a sleepy node

**At a relay** the sleepy nodes with an anchor in the table are mostly its own: a node
hears beats only on its own home channel, its sleepy nodes' channel. The relay learns
from their entries which update each gathers (`Neighbours::section_heard`; the
spread's `served`, `gatherer`, `needs` and `deficit` read `neighbours.live`), so
displacing them would stop the update stream to them while relays kept the places. And
the measure of 2026-10-21 kept them: against a table that put sleepy nodes with an
anchor last, at three times S4's rate, seeds 1 / 2, keeping them until stale delivered
69.00 / 62.37 % against 67.47 / 61.32 %, at 2.87 / 3.42 s of airtime per delivered text
against 3.01 / 3.47 s (`docs/neighbour-table-2026-10-21.md`, "sleepy kept"). A relay's
table is left as it is.

**At a sleepy node** the entry of a sleepy neighbour with an anchor serves:

| use | at a sleepy node | once displaced |
|---|---|---|
| next hop for messages it forwards | a last resort only ("Next hop") | another way on, or its parent; no loss |
| a message addressed to that neighbour | sent straight to it with the long preamble while the node spares the long frame; the node's own message goes by its anchor anyway | goes on toward the neighbour's address, where its holder delivers it: a bounded delay, at most to the window after its next beat, 300 s |
| the update stream | none: a sleepy node streams to no one | none |
| an answer owed to its status ask | from the entry; a sleepy node keeps no heard table | lost, as a status frame lost on the air: the asker's app is told nothing and asks again by its own retries (`bark-app/README.md`) |
| this node's app asking it | from the entry | the neighbour leaves the Neighbours list the app reads at each Status notification; an ask written for it meanwhile is taken and nothing comes (phone-link.md "The neighbour map", Ask). The plan makes that visible |
| a hand-over in flight to it | | goes on by the node's ID, and the ACK names it ("The ACK"); its sender counts one wrong hop, as for any receiver no longer in its table (`forward.rs` `wrong_hop`; "Hop count") |
| bans, service time, fail count | | learned again |
| the map's count | shown | one fewer |

A sleepy node in anchorless mode is covered by the same step: it relays for other
anchorless nodes, which are its ways on, and an anchored sleepy neighbour serves it only
as a last resort. Its anchorless neighbours do not give way in step 3; each is heard on
its channel once a rotation of its beats, 300 to 600 s, so a table full of them yields
to step 2 within minutes.

### What it does for each sleepy node whose table fills

- **At boot or in a listen for its anchor** (the fault): it keeps every relay that
  holds mail it hears, so its choice is among all of them. The herd's node 19 is
  sleepy through its boot, so the step applies and it takes the relay.
- **With an anchor**: a relay that holds mail heard is kept, so switching ("Relay
  choice", which needs two heartbeats in the entry) and the move when its anchor turns
  carried or sleepy see every such relay.
- **In anchorless mode**: the relay that answers its beats finds a place and it
  anchors at once, where today it waits for a silent entry.

## What is not changed

- Steps 1, 2 and the owner-radius step, now 4; a relay's table entirely.
- A sleepy node with an anchor takes no place as a newcomer; a sleepy node's burst adds
  no entry.
- This node's own anchor is pinned; the expiry times, the heard table and its own rule
  when full (D61); the table's size, 64.
- No rule becomes unneeded: nothing else protected relays at a sleepy node.
- Packets, stored layouts, the phone link, the manual and the site.

## To decide

Nothing. The narrowing and the newcomers that count are settled above from the
specification, the code and the 2026-10-21 measure. A sleepy node in anchorless mode
heard as a newcomer may still take a demoted or silent relay's place by steps 1 and 2,
as today: such a relay gives nothing now, so no relay that works gives way to a sleepy
node.

## The plan

Each step is written down in this note as it is done.

2. **The specification** (done): `protocol.md` "Neighbour table" (Eviction: the
   newcomer said as it is, step 3 new, the owner-radius step 4, this node's own anchor,
   why a relay keeps its sleepy nodes); no other section restates the order. Roadmap
   D277; D12 and D68 marked. `cargo test -p bark-proto --test spec_refs` passes. A
   first draft took the step at every node; the review found it wrong at a relay (the
   update stream, the 2026-10-21 measure), and it was narrowed.
3. **Reviews.** Two agents apart, one set to break the change and one to edit the text
   hard, on the narrowed text; again after a large correction.
4. **The code's plan.** `bark-proto/src/tables/neighbours.rs`: one function for the
   whole order, taking the newcomer and whether this node is sleepy, which walks the
   four steps as one list and returns the least recently heard entry of the first that
   has one, the pinned ID excluded once for all; it replaces `victim` and
   `near_victim`, whose comments name the steps. The table learns whether its node is
   sleepy as it learns whether it reads positions (`reads`). `Heard::Replaced` carries
   the step, for the simulator. The app: a neighbour asked for whose entry is gone is
   shown as no longer heard in its details, not left waiting; check first what it shows
   today for an expired neighbour, the same case. Tests of the core:
   - at a sleepy node, a full table of sleepy nodes with an anchor: a relay that holds
     mail takes the place of the one heard longest ago; a carried relay is turned away;
     a sleepy node with an anchor, or in anchorless mode, is turned away while none is
     demoted or silent;
   - at a relay, the same table: a relay is turned away, as today;
   - a demoted entry and a silent one go before a sleepy node with an anchor;
   - this node's own anchor is never taken;
   - a node that knows no position takes step 3;
   - a hand-over in flight to the entry replaced ends by its own ACK or failure, with
     one wrong hop counted, and its message is routed again;
   - the herd in a core test: a sleepy node at boot whose table filled with 64 beats
     takes the relay heard after them as its anchor.
5. **The build.** One agent in its own checkout for the core and its tests, one for the
   simulator's counts: at every node, not only relays (`bark-sim/src/radio.rs` counts
   today only at relays, without kind or step), heartbeats turned away by a full table,
   from relays that hold mail and from others apart, and places given by step.
   Reviewed, then reviewed adversarially by other agents.
6. **Simulations, then boards and a phone.** On `main` and on the branch, at most 8
   runs at once and about 5 GB each:
   - `herd-after-update`, seeds 1 to 5: 100 of 100 anchored after the reboot is the
     cure; no spell without an anchor open at the end;
   - `review-s4-small` and `district`, seeds 1 and 2, and S4 at three times the rate
     on one seed, for no harm: places given by step 3 at sleepy nodes, texts from and
     to sleepy nodes delivered, anchors taken at boot.

   An update scenario is not needed: relays' tables, where the update stream is read,
   are untouched, and a sleepy node streams to no one.

   As background only: relays' tables do fill. On `main`, seed 1, at 704 of
   `district`'s 718 relays a heartbeat from a node not in the table found no place,
   77 263 times in 1800 s, and 107 relays gave a place 8 625 times; at 761 of
   `review-s4-small`'s 762, 239 178 times in 6300 s, and 94 gave a place 29 713 times.
   They are left alone for the reasons under "Why only at a sleepy node".

   Boards: the bench has too few boards to fill a table of 64, so the cure is shown in
   the simulator and the core's test; the boards run the usual bench scenarios on the
   branch to show no harm, a sleepy board taking its anchor after a reset, and the
   Pixel's neighbour map listing the relays and the sleepy boards.

## Built

Steps 4 and 5, one agent in one checkout, 2026-12-12; reviewed adversarially
2026-12-13, and the findings below mended.

- **The core.** `Neighbours::victim` walks the four steps as one list and returns the
  least recently heard entry of the first that has one, this node's own anchor
  excluded once for all; `near_victim` is gone. Whether the hearing node is sleepy and
  reads positions is an argument of `Neighbours::heard` (`Hearer`), not a setting the
  table keeps. `Heard::Replaced` carries the step (`GaveWay`), and the node traces each
  place given (`Trace::GaveWay`), which the simulator counts. The firmware image grows
  by 200 bytes, 39 blocks of the budget's 40 as before.
- **Entry flags a beat behind.** An entry says what the neighbour's last heartbeat
  said. A sleepy node that lost its anchor is listed with an anchor until its next
  beat, and may be taken by step 3 meanwhile; one that bursts before it beats is
  listed without an anchor and with no beat counted, and keeps its place. Either ends
  within a rotation of its beats, by step 2 if not before, and no delivery is lost:
  an entry taken is only the way to a node, as for one that expired.
- **Tests of the core**, each as the plan lists it, in `tables/neighbours.rs` and
  `node/relay/tests/gave_way.rs`. The hand-over in flight: X's channel busy, the relay
  takes X's place; the attempts to X then go by its ID with one wrong hop, X no longer
  in the table, and once they fail the message goes to the relay with none.
- **The simulator** counts at every node, from the trace and from each heartbeat at a
  full table, places by step and newcomers turned away, by the newcomer's kind and by
  whether the hearing node is sleepy after it handled the heartbeat. The summary's
  text shows them only where a sleepy node's table filled; elsewhere it reads as
  before. In the JSON summary and the series file, each node's `core` counts lose
  `evictions` and `rejections`, which nothing read, and gain `full_table` (places
  given, newcomers turned away), and the summary gains `full_tables` where a sleepy
  node's table filled; nothing else differs.
- **The app.** A neighbour's open sheet asked on for a neighbour gone from the table and
  ended with "It did not answer." and an Ask again that could bring nothing. Once the
  table read at a status no longer holds it, the sheet now says "No longer among this
  node's neighbours." with no button, as one that gave its place may still be heard,
  and its asks stop, which the node would drop; back in the table it reads as any
  neighbour not yet asked (English, Swedish, Ukrainian; `test/map_test.dart`).

## Measured

Step 6 in the simulator, 2026-12-13: `main` (`0f0176d1`) against the branch, the same
seeds. Delivered is of the texts sent in the settled window; in these scenarios every
text is written by a person on a sleepy node, so it is also the share of texts from
sleepy nodes delivered. "Step 3" counts the places it gave at sleepy nodes.

**`herd-after-update`, seeds 1 to 5.** The fault came in seeds 1 and 5; seeds 2 to 4
filled no sleepy node's table with a relay to come, and their text summaries read the
same to the byte but for the new count lines.

| seed | anchored after the reboot | spells without an anchor open at the end | addressed by an answer, mean / most | step 3 |
|---|---|---|---|---|
| 1 | 99 → 100 of 100 | 1 → 0 | 99 → 100 nodes, 127 / 411 s → 128 / 411 s | 1 |
| 2, 3, 4 | 100 → 100 | 0 → 0 | the same | 0 |
| 5 | 99 → 100 | 1 → 0 | 99 → 100 nodes, 126 / 336 s → 126 / 336 s | 1 |

The node cured in seed 1 takes its anchor 173 s after the reboot, in seed 5 114 s:
after its boot, by its anchorless beat, in place of never.

**`review-s4-small` and `district`**, before → after; seeds 1 and 2 as asked, and
`review-s4-small` 3 and 4 to see the spread.

| | delivered | dropped | airtime per delivered text | to sleepy nodes delivered | step 3 |
|---|---|---|---|---|---|
| review-s4-small 1 | 96.9 → 96.7 % | 12 → 14 | 18.8 → 22.2 s | 93.3 → 92.6 % | 134 |
| review-s4-small 2 | 96.5 → 95.8 % | 16 → 22 | 23.5 → 21.1 s | 90.9 → 84.5 % | 132 |
| review-s4-small 3 | 96.2 → 96.7 % | 16 → 11 | 25.5 → 26.5 s | 93.5 → 92.6 % | 169 |
| review-s4-small 4 | 96.3 → 96.8 % | 23 → 12 | 23.7 → 21.4 s | 90.9 → 95.4 % | 179 |
| district 1 | 91.9 → 92.3 % | 2 → 2 | 18.1 → 18.4 s | 86.2 → 89.7 % | 83 |
| district 2 | 93.0 → 92.9 % | 3 → 2 | 18.1 → 18.2 s | 100 → 100 % | 82 |

Over the four seeds of `review-s4-small` delivered is 96.48 → 96.50 % and airtime per
delivered text 22.9 → 22.8 s; seed to seed each moves by more than the change. Texts to
sleepy nodes, 116 to 154 a run, pooled over the four seeds: 516 of 560 → 505 of 551
delivered (92.1 → 91.7 %); at three times S4's rate 87.5 → 88.1 % (below). That is noise;
a small effect either way is not excluded. Sleepy nodes that took an anchor at boot are
within eight of before in every run.

**S4 at three times the rate** (`per_person_per_hour` 2.875), seed 1, 3.6 GB and 58 min
a run: delivered 93.3 → 93.4 % (50 804 of 54 453, 50 826 of 54 415), dropped 516 →
481, airtime per delivered text 16.29 → 16.15 s, texts to sleepy nodes 87.5 → 88.1 %;
step 3 gave 1273 places at sleepy nodes, against 1209 by step 1, 5167 by step 2 and
204 by step 4.

No harm is seen, and the herd's fault is gone. Still to do: the boards and a phone.
