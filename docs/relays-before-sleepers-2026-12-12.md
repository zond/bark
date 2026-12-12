# In a full neighbour table, relays before sleepy nodes

*2026-12-12. Steps 1 and 2 of "Changing the protocol" (`AGENTS.md`): the change as a
list, what is and what will be, with the plan. The owner approved the change on
2026-12-12: "we already have a priority system for which nodes go onto the routing
table if they are too many, right? Let relays stay before sleepers, that makes
sense." Step 2, the specification, is done on the same branch: `protocol.md`
"Neighbour table" and roadmap D277, with D12 and D68 marked. Nothing in the code is
built.*

## What goes wrong

A node keeps up to 64 neighbours (specification, "Neighbour table"). When the table is
full, a newcomer takes the place of the least recently heard demoted entry, else of the
least recently heard entry that has missed a worst-case rotation, 195 s, else, for a
fixed relay within 50 m, of an entry beyond 50 m; else it is turned away. A sleepy node
with an anchor takes no place: it enters only a free one.

Measured in `scenarios/herd-after-update.toml`, seed 1: 100 sleepy nodes that know no
position, within 30 m of one relay, reboot together at 1800 s. Each that takes its
anchor beats at once and again 5 to 15 s later (specification, "Beats", "Relay
choice"). One of them, leaf 19, listens for a relay through its boot. It hears the
others' beats first, and they fill its 64 places. When the relay's heartbeat comes, at
−71 dBm, no entry is demoted, none has been silent for 195 s, since all beat within the
rotation, and the owner-radius step finds nothing: the node knows no position, and
every entry is within 30 m anyway. The relay is turned away. Leaf 19 ends its boot
knowing no relay and is in anchorless
mode; with no place it sends nothing and hears almost nothing ("Sleepy nodes alone",
"Relay choice", A node with no place), unreachable until a GPS fix, one search in 9 h.

The run's summary: `boots Own sleepy: 100; ... anchor 99/100`, and one spell without an
anchor open at the end.

A node with a place recovers from the same squeeze only because it beats on its own in
anchorless mode, a relay answers, and by then the sleepy entries have aged past 195 s.
The cause is general: a table full of sleepy nodes with an anchor turns a relay away,
for any node in a crowd, until one of them has been silent for a rotation. A decision
taken in that time, as the first choice of an anchor, is taken without the relay.

## The change

In the order of who gives way, a sleepy node with an anchor gives way to a relay.

| | is | will be |
|---|---|---|
| a newcomer that may take a place | a relay, or a sleepy node not anchored (the specification said "a relay"; the code also lets a sleepy node in anchorless mode through steps 1 and 2) | the same, said as it is: any node but a sleepy node with an anchor, and no burst's heartbeat of a sleepy node |
| step 1 | the least recently heard demoted entry | the same |
| step 2 | the least recently heard entry, if it has missed a worst-case rotation | the same |
| step 3 | for a fixed relay that holds mail, within 50 m: the least recently heard entry beyond 50 m | for a relay, carried or not: the least recently heard sleepy node with an anchor |
| step 4 | none | step 3 as it was: for a fixed relay that holds mail, within 50 m, the least recently heard entry beyond 50 m |
| a sleeping node's anchor | never a victim | the same, in every step |
| a sleepy node with an anchor as newcomer | takes no place | the same |
| a node that knows no position | takes no step 3 | takes no step 4 (the owner radius); step 3 reads no distance and applies |
| packets on the air, stored layouts, the phone link | | no change |

The order as it will read, one rule, each step with its reason:

1. **A demoted entry**: it has failed three hand-overs in a row and does not answer.
2. **An entry silent for a worst-case rotation**: it has fallen silent, or is heard
   too seldom here to route by.
3. **For a relay newcomer, a sleepy node with an anchor**: it is reached through its
   anchor, is a next hop only as a last resort ("Next hop"), and its holder delivers to
   it from the heard table ("Heard table"); a relay turned away may be the anchor this
   node needs, or its way on.
4. **For a fixed relay that holds mail within 50 m, an entry beyond 50 m**: a relay
   turned away would have its messages claimed by this node (D68).

Each takes the least recently heard entry it allows. Step 4 now finds no sleepy node
with an anchor, as step 3 has taken them; its victims are relays and sleepy nodes in
anchorless mode beyond 50 m, as before.

### Which sleepy entries give way, and what that costs

Every use of a sleepy neighbour's entry, from the specification and the code
(`tables/neighbours.rs`, `relay/forward.rs`, `relay/delivery.rs`, `relay/status.rs`,
`relay/heartbeat.rs`):

| use | a sleepy node with an anchor | one in anchorless mode |
|---|---|---|
| delivery to it | by its holder, from the heard table: channel, window, and the long preamble outside the window (`try_deliver`) | from the entry: it owns its own address, and is sent to as a next hop with the long preamble |
| next hop for others' messages | a last resort only | like any other |
| a message addressed to it, at a node that is not its holder | sent straight to it with the long preamble while the node spares the long frame | sent to it |
| answers to its beats ("Heartbeat", answers) | none | from the entry, `answer_due` |
| long beats from sleepy neighbours (D58) | none | from the entry |
| an answer to its status ask | from the entry, or at a relay from the heard table | from the entry |
| bans, service time, line end, fail count | learned again | learned again |
| the neighbour map, the status counts | shown while in the table | the same |

So only a sleepy node with an anchor gives way in step 3:

- **Displaced, it costs a relay nothing it needs.** Its holder delivers from the heard
  table, which holds its home channel, its window and whether a delivery went
  unanswered, 256 entries kept two beat periods ("Heard table"). A message for it that
  another node would have sent straight to it goes on toward its address instead,
  where the holder sends it at once with the long preamble, or in the window after the
  next beat, within a beat period, 300 s: a bounded delay, no loss. The message's
  marks for that place in the records and the send queue are cleared and it is routed
  again (`slot_reoccupied`), as at any eviction today. A status answer owed to it goes
  from the heard table, where a relay answers it anyway ("Neighbour status"); the code
  must carry the mark over (the plan). The map shows fewer sleepy nodes at a crowded
  node, as it already does at a node whose table filled first.
- **A sleepy node in anchorless mode is kept.** At a relay it owns its address and is
  delivered to from its entry; turned out, a message for it could be claimed by the
  relay as owner and wait for a beat the heard table never records, a loss. It also
  needs no new step: it beats on the next channel each time, so a node hears it on its
  own channel once a rotation of its beats, 13 × 23.1 to 46.2 s, 300 to 600 s, and
  such an entry is past 195 s for a third of that time or more: a table full of them
  yields to step 2 within minutes, for a relay as for anyone.
- **Entries with something in flight.** Today nothing protects an entry with a
  hand-over in flight, a status answer pending, or one that has taken messages from this
  node, but the order: such an entry is rarely demoted or silent. Step 3 takes a live
  entry, so it can take one with a hand-over in flight. That hand-over is to a last
  resort or of a message addressed to the node; its frames go to the node's ID and the
  ACK names it ("The ACK"), and with no entry its failure counts against nobody; the
  message is routed again toward its address. The plan's tests check it.
- **The node's own anchor** is pinned, a relay, and excluded from every step: confirmed
  in the code (`victim`, `near_victim` skip the pinned ID) and in the specification
  ("Neighbour table", Expiry).

### What a relay is here

A relay is a node whose last heartbeat had no sleepy flag ("Nodes", terms: carried or
not). A carried relay counts: it listens all the time and forwards, a way on, though no
anchor. A leaving relay counts too: until its heartbeat says sleepy it is a relay, and
then its entry is a sleepy node's. No flag is added; the entry keeps the heartbeat's.

### What it does for each node whose table fills

- **A sleepy node at boot or in a listen for its anchor** (the fault): it keeps every
  relay it hears, so its choice is among all of them. The herd's node takes the relay.
- **A sleepy node with an anchor**: a relay it hears is kept, so switching ("Relay
  choice", which needs two heartbeats in the entry) and the move when its anchor turns
  carried or sleepy see every relay. It still takes no place itself as a newcomer.
- **A sleepy node in anchorless mode**: as at boot, the relay that answers its beats
  finds a place and it anchors at once, where today it waits for a silent entry.
- **A relay among many sleepy nodes**: today a relay heard by it while its table is full
  of sleepy nodes with an anchor is turned away until one of them has been silent for
  195 s. In steady state one of 64 usually has: a beat comes 150 to 300 s after the
  last, so an entry is older than 195 s about 16 % of the time. After a mass reboot or
  a burst of beats none is, for a rotation or more, and the relay's neighbours that are
  relays are turned away meanwhile: routes through them wait. So the fault is wider
  than the anchor, as a delay at relays; with the change no relay is turned away for a
  sleepy node.

## What is not changed

- Steps 1, 2 and the owner-radius step, now 4, and their order between themselves.
- A sleepy node with an anchor takes no place as a newcomer; a sleepy node's burst adds
  no entry.
- The pinned anchor, the expiry times, the heard table and its own rule when full (D61).
- The table's size, 64.
- No rule becomes unneeded. The owner-radius step still serves a table full of relays,
  where step 3 finds nothing (D68's measure). Nothing else protected relays.
- Packets, stored layouts, the phone link, the app, the manual and the site: nothing a
  person sees changes but which sleepy nodes a crowded node's map lists.

## To decide

1. **A sleepy newcomer and a relay's place.** The owner's words, "relays before
   sleepers", could be read as "a sleepy newcomer never takes a relay's place". Today a
   sleepy node in anchorless mode heard as a newcomer may take a demoted or silent
   relay's place by steps 1 and 2. *Recommended: keep it.* Such a relay gives nothing
   now, and the node in anchorless mode is a way on and owns its address. The change
   then reads: no relay that works gives way to a sleepy node.
2. **Sleepy nodes in anchorless mode stay out of step 3.** *Recommended: keep them out*,
   for the reasons above: at a relay they are delivered to from their entry, and a full
   table of them yields to step 2 already.

## The plan

Each step is written down in this note as it is done.

2. **The specification** (done): `protocol.md` "Neighbour table" (Eviction: the
   newcomer said as it is, step 3 new, the owner radius step 4); no other section
   restates the order. Roadmap D277; D12 and D68 marked. `cargo test -p bark-proto
   --test spec_refs` passes.
3. **Reviews.** Two agents apart, one set to break the change and one to edit the text
   hard; a second round after a large correction.
4. **The code's plan.** `bark-proto/src/tables/neighbours.rs`: one function for the
   whole order, taking the newcomer, which walks the four steps as one list of
   (which entries, whether the newcomer may take them) and returns the least recently
   heard entry of the first that has one, the pinned ID excluded once for all; it
   replaces `victim` and `near_victim`, whose comments name the steps; `heard` calls it
   for every newcomer but `last_resort()`. `Heard::Replaced` carries the step, for the
   simulator. `relay/heartbeat.rs` `heard`: when the entry replaced owed a status
   answer (`tell`) and its node is in the heard table, the mark goes to the heard table
   (`heard.tell_due`). Tests of the core:
   - a full table of sleepy nodes with an anchor: a relay takes the place of the one
     heard longest ago; a carried relay too; a sleepy node with an anchor is turned
     away; a sleepy node in anchorless mode is turned away while none is demoted or
     silent;
   - a demoted relay and a silent entry go before a sleepy node with an anchor;
   - a full table of relays and sleepy nodes in anchorless mode, none demoted or silent:
     a relay is turned away but for the owner radius, as today;
   - a sleepy node with an anchor beyond 50 m goes before a relay beyond 50 m for a
     fixed relay within 50 m;
   - the pinned anchor, last heard sleepy, is never taken;
   - a node that knows no position takes step 3;
   - a hand-over in flight to the entry replaced ends by its own ACK or failure,
     counts against no one, and its message is routed again; a status answer owed to a
     replaced node in the heard table still goes;
   - the herd in a core test: a sleepy node at boot whose table filled with 64 beats
     takes the relay heard after them as its anchor.
5. **The build.** One agent in its own checkout for the core and its tests, one for the
   simulator's counts: every node, not only relays, counts heartbeats turned away by a
   full table, from relays and from sleepy nodes apart, and evictions by step
   (`bark-sim/src/radio.rs` counts today only at relays, without the kind or the step).
   Reviewed, then reviewed adversarially by other agents.
6. **Simulations, then boards and a phone.** On `main` and on the branch, at most 8
   runs at once and about 5 GB each:
   - `herd-after-update`, seeds 1 to 5: anchors after the reboot 100/100, no spell
     without an anchor open at the end, the time to an address;
   - `sleepy-mass-reboot`, `sleepy-mass-own-reboot`, `s4-mass-boot`,
     `anchor-restart-crowded`, `dark-groups`: anchors taken, the time to them,
     delivered;
   - `district` and `review-s4-small`, seeds 1 and 2: delivered, latency, airtime,
     relays turned away and evictions by step. Their tables do fill: on `main`, seed 1,
     at 704 of `district`'s 718 relays a heartbeat from a node not in the table found no
     place, 77 263 times in 1800 s, and 107 relays gave a place 8 625 times; at 761 of
     `review-s4-small`'s 762, 239 178 times in 6300 s, and 94 gave a place 29 713 times.
     Today's counts do not say how many of those newcomers were relays; the new ones
     will.

   Boards: the bench has too few boards to fill a table of 64, so the cure is shown in
   the simulator and the core's test; the boards run the usual bench scenarios on the
   branch to show no harm, a sleepy board taking its anchor after a reset, and the
   Pixel's neighbour map listing the relays and the sleepy boards.
