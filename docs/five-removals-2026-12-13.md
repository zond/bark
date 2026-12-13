# Five removals, 2026-12-13

**Status:** steps 1 and 2 of a protocol change (`AGENTS.md`, "Changing the
protocol"), on `main` at `d66a75b3`. The owner approved starting the process to
remove five rules found by the whole read of the specification
(`docs/needless-rules-2026-12-13.md`, items 10, 16, 4, 6 and 19). Each was read
against every section it reaches, the roadmap rows behind it and the code.
Three go entirely, one goes in part, and one goes from the air but stays where
a rule reads it. Two points are the owner's to decide (below).

## The change

### 1. A node built only to be sleepy (read's item 10): removed

| | is | will be |
|---|---|---|
| spec "Nodes", a forced role | "A node built only to be sleepy takes none." | the sentence goes |
| code | `SleepyNode = Node<0, 0>`, used only in `bark-proto`'s tests; `can_relay()` (`relay/power.rs`) keeps such a node sleepy whatever its power, refuses it the forced relay and ignores the stored battery flag; `Node` takes the sizes of its heard table and delivery queue as const parameters only for it | `SleepyNode`, `can_relay()` and its three branches go; `Node` has its tables at their sizes, with no const parameters |
| `docs/core-interface.md` | describes `SleepyNode` (sections 1 and "Memory") | the paragraphs go with the code |

Neither the firmware nor the simulator builds such a node. "Nodes" says one
firmware for every node, and node.md's RAM budget says every board holds a
relay's tables. No other sentence of `protocol.md`, `phone-link.md`, `node.md`
or `usb.md` speaks of such a build.

- **Air, link, store:** nothing changes; nothing counts up.
- **What could go wrong:** nothing a node does. Dropping the const parameters
  touches every `impl` of `Node` (29 places), a mechanical diff that the
  compiler checks.
- **Shown by:** the build and every test, less the four that build a
  `SleepyNode` (`forced.rs` `a_sleepy_node_without_room_is_not_forced`, the
  second half of `battery.rs`'s stored-flag test,
  `relay/tests.rs` `a_sleepy_node_without_the_po_box_is_a_sleepy_relay` and the
  sleepy half of the size test). The size test keeps its bound on the relay.

### 2. "A holder does not forward mail to a node's new anchor" (item 16): removed

| | is | will be |
|---|---|---|
| spec "Delivery queue" | its last line says it | the line goes |

No rule moves held mail, and the code has no such path. "Delivery queue"
already says what happens: held mail stays, stale or not, and goes at its
node's next beat; its place is taken only when needed. Mail held for a node
that moved to another anchor stays at the old holder. The owner decided on
2026-11-04 that the mesh does not handle that mail (`docs/holder-2026-11-04.md`),
and the removal does not change that decision. D279 records the removal.

- **Air, link, store, code:** nothing changes.
- **What could go wrong:** a reader could expect the mail to follow the node.
  Nothing in the specification says that it does.
- **Shown by:** reading. No behaviour changes.

### 3. The hand-overs that add nothing to `wrong` (item 4): removed in part

| | is | will be |
|---|---|---|
| spec "Hop count" | "Three hand-overs add nothing: one to the node the message is addressed to; an owner's delivery to its node; a sleepy node's own message to its anchor, sent with `wrong` 0." The cap's exception for a delivery (D256) is not stated | "Two hand-overs add nothing: the own message of a sleepy node with an anchor, sent with `wrong` 0, and any hand-over to the node the message is addressed to, an owner's delivery among them." The cap does not bind an owner's delivery to its node, stated in one clause |
| code | `wrong_hop` returns false for a hand-over to `dst_id`; `count` gives an owner's delivery to `dst_id` its counts without the cap, and the own message of a sleepy node with an anchor `(0, 0)`, whoever takes it (`anchored_sleepy()`) | the same. `count`'s delivery branch stays: folded into the general branch, it would drop a delivery whose received `wrong` is above this node's cap |

The read said the three matter only to a message already at the cap, "which
without them is dropped one hop earlier; in every other case nothing changes".
Reading the rule shows otherwise:

- A sleepy node with an anchor beats the anchor's short position, so it sits
  in its anchor's table at the anchor's own position, which is the message's
  `dst_pos`. The anchor's delivery to it is therefore never strictly nearer:
  without the exception, almost every delivery is a wrong hop.
- A sleepy node measures from its place, or reads near its anchor if it has
  none. Its first hand-over, most often to its anchor, is not strictly
  nearer either: to its anchor always without a place, and often with one.
- So without the exceptions, nearly every text from a phone to a phone gains
  one or two wrong hops that no search made. The cap falls from 64 to 62 or 63
  for nearly every text. A text whose search used 63 or 64 wrong hops is then
  dropped near its end, at its destination's door at the latest, after its
  whole search has been paid for.

Measured on `main` (`review-s4-small`, release build, `--messages`,
`dst_wrong` of delivered texts):

| seed | delivered | wrong hops p50 / p90 / p99 / max | more than 32 | 48 or more | 63 or more | dropped at the cap now |
|---|---:|---|---:|---:|---:|---:|
| 1 | 2 527 | 0 / 3 / 18 / 64 | 11 | 6 | 1 | 7 |
| 2 | 2 526 | 0 / 2 / 13 / 60 | 4 | 2 | 0 | 12 |
| 3 | 2 491 | 0 / 3 / 17 / 63 | 8 | 4 | 2 | 5 |
| 4 | 2 551 | 0 / 3 / 19 / 63 | 9 | 1 | 1 | 3 |

So 32 of 10 095 delivered texts (0.32 %) used more than 32 wrong hops, as the
earlier measurement found, and at most 4 (0.04 %) used 63 or more. Those 4
would be lost without the exceptions. Each would cost the most air a text can
cost before it was dropped. D256 kept "the wrong-hop cap does not bind a
delivery" for this reason; the specification did not say so, and now does in
one clause.

Two exceptions stay. The third, an owner's delivery, was a case of the second,
since an owner's delivery goes to the node addressed (`dst_id`), and it goes as
a separate rule.

- **Air, link, store, code behaviour:** nothing changes.
- **What could go wrong:** nothing; the text now states two exceptions where
  it stated three.
- **Shown by:** the tests stay as they are
  (`a_message_past_the_wrong_hop_cap_is_still_delivered`,
  `a_sleepy_node_s_own_message_starts_with_no_wrong_hop`). The simulator gives
  the same output.

### 4. The map-point flag (item 6): removed from the air, kept where a rule reads it

Where it lives, and what reads it:

| place | what | read by |
|---|---|---|
| heartbeat flags, bit 3 (spec "Packet formats") | the sender's position is a map point | the hearer's neighbour table |
| neighbour table's flags (spec "Neighbour table") | each neighbour's, from its last heartbeat | the phone link's Neighbours, bit 1, and nothing else |
| Neighbours, flags bit 1 (phone-link "The neighbour map") | each neighbour's | the app's neighbour sheet: its Place row says "place, set by a person" or "place, from GPS" (`map_screen.dart` `_position`) |
| Status, flags bit 4 (phone-link "Status") | this node's own | the app: the node's own Place row, and Settings, which offers "Clear" only while a map point is set (`settings_screen.dart`) |
| the stored record's `map_point` (node.md, "Implementation notes"; `store.rs`) | this node's own, across a reboot | the core: while it is set the node takes no fix, a relay's GPS rests and a sleepy node starts no search (spec "Position") |
| "A heartbeat at a change": "or its map point is cleared" | a heartbeat sent only to update the flag; clearing moves nothing | — |
| the neighbour status answer (spec "Neighbour status") | not carried | — |
| the node's screen (`bark-screen`) | not shown | — |

The specification is right that no protocol rule reads a neighbour's flag. But
it is not unused. A person sees it on the neighbour sheet, which is a use. The
node's own map point is read by rules and stays, in the store and in Status.
The read's "a stored bit" removed with it is wrong.

On 2026-11-29 the user kept the flag: "the plan is to judge a GPS fix by
neighbours whose place a person set" (`docs/spec-size-2026-11-29.md`,
candidate 12). No rule does so yet (the fix checks of D74 and D234 read no
such flag). Under "Design", a flag kept for a plan is not needed until the plan
is a rule, and the rule would bring its own flag. Adding it back then is a
flag bit that a receiver ignores until it knows it ("Packet formats").

| | is | will be |
|---|---|---|
| spec "Packet formats", heartbeat flag bit 3 | map point, "no rule uses it" | zero; a later format may define it |
| spec "Neighbour table", flags | sleepy, anchorless, carried, leaving, map point; "map point is used by no rule" | sleepy, anchorless, carried, leaving |
| spec "Heartbeat", A heartbeat at a change | "... or its map point is cleared" | the clause goes; a relay still heartbeats when a map point is set, as its place moves |
| spec "Position", the map point | "Cleared: the node stays where it is, says so at once" | "Cleared: the node stays where it is" |
| phone-link "Status", bits 2–4 | sleepy, carried, map point, "as its heartbeat says them" | bits 2 and 3 as its heartbeat says them; bit 4, its position is a map point, from the node's own state |
| phone-link "The neighbour map", Neighbours bit 1 | map point | zero |
| node.md, stored state | whether its place is a map point | the same |
| the app | a neighbour's Place row: "set by a person" or "from GPS" | a neighbour's Place row says "place" and the position, with no source; the node's own row and Settings as before |

The bits are left as holes, not renumbered. On the air this is required.
During an update over the mesh, images of both kinds run side by side for days.
An older node reads bit 3 of a new node as "no map point", and a new node
ignores bit 3 from an older one. Renumbering bits 4 to 6 would make an older
node read a timing heartbeat as a ping. On the link, renumbering would gain
nothing and would let a mismatched app misread every flag after bit 1.

- **Air:** a heartbeat's bit 3 is always zero, and a cleared map point sends no
  heartbeat. The format stays 1: no field moves, and a receiver of either image
  reads the other correctly.
- **Link:** the version stays 2. The table of characteristics does not change:
  no characteristic is added, removed or resized, and Neighbours bit 1 falls
  silent.
- **Store:** unchanged; no layout counts up.
- **What could go wrong:**
  1. While images are mixed, an older node's app shows "from GPS" for a new
     neighbour that stands on a map point, until that node is updated. This is
     bench-only before the first deployment.
  2. A person reading a neighbour's sheet can no longer tell a hand-set place
     from a GPS one. The node's own sheet still tells it.
  3. A sleepy node or relay whose map point is cleared no longer tells its
     neighbours. Nothing they keep has changed, so there is nothing to tell.
- **Shown by:** a core test that clearing a map point sends no heartbeat and
  that setting one on a relay does; a wire test that bit 3 is written zero and
  ignored when read; a link test that Neighbours bit 1 is zero; an app test of
  the neighbour sheet's Place row. No scenario sets a map point (D84), so the
  simulator's output must not change. On the bench: set and clear a map point
  on a relay from the Pixel, and read the neighbour sheet on another node.

### 5. "No transmission longer than 1 s" (item 19): removed

| | is | will be |
|---|---|---|
| spec "Regulatory limits", Kept by | the bucket; "no transmission longer than 1 s: an SF5 packet is at most 139 ms, 373 ms with the long preamble"; the power | the bucket; the power |
| code | `tables/budget.rs` `MAX_TRANSMISSION` = 1 s: the bucket refuses a longer frame, and asserts that the 1 s fits its depth; `sniff.rs`'s test asserts that the longest frame is under "the second the regulations allow" | `MAX_TRANSMISSION` and its checks go; a compile-time assertion that the longest frame, 255 bytes with the long preamble, 372.8 ms, with the largest reserve, the reply reserve of 864 ms, fits the bucket's depth of 6 s (`Budget::allowed_at` gives no time for a need past the depth); the property tests draw airtimes up to that frame, not up to 1 s |

Neither row of the table sets a limit on a transmission's length. ERC/REC 70-03
band g1 sets 10 mW e.r.p. and a 10 % duty cycle. The Ukrainian row РІ 50-3-1
sets 10 mW and under 10 % (`docs/implementation-research-2026-10-14.md`,
"Regulatory"). The second first appears, with no source, in the first draft of
the design (commit `1b754d7a`). Nothing else reads it:

- The longest frame is fixed by the 255-byte packet and the long preamble:
  372.8 ms ("Physical layer").
- The bucket's check never binds.
- Listen-before-talk's 500 ms, the ACK timeout, the reserves and the long
  preamble are not derived from it.

What the bucket does need is that every frame with its reserve fits its depth:
`allowed_at` gives no time for a need past the depth, and the frame would wait
for ever. The longest frame with the reply reserve is 1 236.8 ms against 6 s.
That is what the code will assert.

- **Air, link, store:** nothing changes.
- **What could go wrong:** a later change that lengthens frames. If the receive
  cycle is retuned for the real beat period (open item O26), a long preamble
  of about 0.53 s gives a 255-byte frame of about 0.67 s. That frame is legal,
  and with the reply reserve it fits the bucket; a frame and reserve past the
  depth would fail the assertion at build time.
- **Shown by:** the build, the budget's property tests and the simulator's
  output, which must not change.

## To decide

1. **The map-point flag on the air (item 4).** Recommended: remove it as above.
   The cost is that a neighbour's sheet no longer says whether a person set its
   place. The plan of 2026-11-29 would bring a flag back with the rule that
   reads it. The alternative is to keep the flag for the neighbour sheet, take
   out "no rule uses it" twice, say that the app shows it, and drop only the
   heartbeat at clearing. The flag then lags by up to one rotation, 195 s,
   which the specification would state.
2. **The wrong-hop exceptions (item 3).** Recommended: keep two, and drop the
   redundant third, as above. The alternative
   is to remove all three. That saves about three lines of code and one of
   text, but the cap falls to 62 or 63 for nearly every text, and the tail
   (0.04 % of delivered texts in `review-s4-small`) is dropped at the door.

## Where the read was wrong

- **Item 4** said that without the exceptions nothing changes but for a
  message at the cap. In fact nearly every text between phones gains one or two
  wrong hops (above).
- **Item 6** listed the stored bit among what goes. The node's own map point
  is read by "Position" and must stay. It also did not mention that the app's
  neighbour sheet shows the flag, or that the user kept the flag on 2026-11-29.
- **Item 19** found no rule behind the second. The code does enforce it, in the
  bucket (`MAX_TRANSMISSION`); it never binds.

## Step 2: the specification

Changed, so that it reads as if written so from the start:

- `protocol.md`: "Nodes" (item 1); "Regulatory limits" (item 5); "Hop count"
  (item 3); "Delivery queue" (item 2); "Position", "Heartbeat" (A heartbeat at
  a change), "Neighbour table" and "Packet formats" (item 4).
- `phone-link.md`: "Status" and "The neighbour map" (item 4).
- `roadmap.md`: D278 (item 1), D279 (item 2), D280 (item 3, revising D220),
  D281 (item 5), D282 (item 4, revising D77 and D84).
- `node.md` and `usb.md`: no change. node.md's stored state keeps the map
  point, and its RAM budget already holds a relay's tables for every board.
- `core-interface.md` describes the code, and changes with it in step 5:
  `SleepyNode` (section 1 and "Memory") and `Neighbour::map_point`.

Item 4 is its own commit, so that it can be dropped if the owner keeps the
flag.

## The plan

3. **Review of the specification.** Two agents, apart from each other, set to
   break it. One takes items 3 and 4: is a hand-over to the addressed node ever
   not the last? Is any hearer's state left false by the missing heartbeat at
   clearing? What does a node of each image read from the other? The other
   reads every changed section whole, with the roadmap rows, for sense, stale
   citations and anything that still assumes what went. Weigh, correct, and
   review again after a large correction.
4. **The code's shape,** from the tables above:
   - `bark-proto`: `Node` without const parameters, `SleepyNode` and
     `can_relay` gone (item 1); `MAX_TRANSMISSION` gone, and the assertion that
     the longest frame with the reply reserve fits the depth (item 5); `Heartbeat::map_point`,
     `MAP_POINT` and `Neighbour::map_point` gone, with bit 3 written zero and
     not read, and the change heartbeat no longer sent at clearing; the stored
     `map_point` and `on_map_point()` stay (item 4).
   - `bark-link`, `bark-fw`: Neighbours bit 1 is not written (item 4).
   - `bark-app`: `Neighbour.mapPoint` gone, and the neighbour's Place row
     without a source in English, Swedish and Ukrainian; `Status.mapPoint`
     stays (item 4).
   - `bark-sim`: the trace no longer prints a heartbeat's map point (item 4).
   - Docs: `core-interface.md`.
   - Do not bump any version: the air format stays 1, the link version 2, and
     the stored layouts are unchanged.
5. **Build.** One agent in its own checkout for items 1 and 5, both in
   `bark-proto`; item 3 changes no code. One agent for item 4, after the
   owner's answer, across core, link, firmware and app. Review their work, then
   have other agents review it adversarially. Run what CI runs.
6. **Run.** Simulations before `main`: `review-s4-small` seeds 1 to 4 and
   `district`, each before and after. The output should be the same byte for
   byte, since no change alters what a node does in any scenario. Then the
   boards: the bench suite, plus a map point set and cleared on a relay from
   the Pixel, with a second node's neighbour sheet read.
