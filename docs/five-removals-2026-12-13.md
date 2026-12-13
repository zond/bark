# Five removals, 2026-12-13

**Status:** steps 1 to 5 of a protocol change (`AGENTS.md`, "Changing the
protocol"). The owner approved starting the process to remove five rules found
by the whole read of the specification (`docs/needless-rules-2026-12-13.md`,
items 10, 16, 4, 6 and 19). Each was read against every section it reaches,
the roadmap rows behind it and the code; the specification's change was
reviewed, and the owner decided what was open (below). Three go entirely, one
goes in part, and the map-point flag stays, told and explained. Two
corrections the reading found are built with them: a held return's count, and
what "holds mail" means for a relay leaving the air.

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

### 4. The map-point flag (item 6): kept, explained, and no heartbeat at clearing

Where it lives, and what reads it:

| place | what | read by |
|---|---|---|
| heartbeat flags, bit 3 (spec "Packet formats") | the sender's position is a map point a person set | the hearer's neighbour table |
| neighbour table's flags (spec "Neighbour table") | each neighbour's, from its last heartbeat | the phone link's Neighbours, bit 1 |
| Neighbours, flags bit 1 (phone-link "The neighbour map") | each neighbour's | the app's neighbour sheet: its Place row says "place, set by a person" or "place, from GPS" (`map_screen.dart` `_position`) |
| Status, flags bit 4 (phone-link "Status") | this node's own | the app: the node's own Place row, and Settings, which offers "Clear" only while a map point is set |
| the stored record's `map_point` (node.md; `store.rs`) | this node's own, across a reboot | the core: while it is set the node takes no fix, a relay's GPS rests and a sleepy node starts no search (spec "Position") |
| "A heartbeat at a change": "or its map point is cleared" | a heartbeat sent only for the flag; clearing moves nothing | — |

The specification said twice that no rule uses the flag. That is true of the
protocol's rules, but a person reads it on a neighbour's sheet, and the owner
kept it on 2026-11-29 and again on 2026-12-13 for the check of GPS fixes to
come: a node checking its own fix against its neighbours' positions can trust
a neighbour's map point as no GPS receiver's, which a spoofed signal cannot
move (roadmap D74's checks).

| | was | is |
|---|---|---|
| spec "Packet formats", bit 3 | "no rule uses it" | what it says, that it is shown to a person, and that the check of GPS fixes is to use it, no rule reading it yet |
| spec "Neighbour table", flags | "map point is used by no rule" | the clause goes |
| spec "Heartbeat", A heartbeat at a change | "... or its map point is cleared; a relay also when a map point is set or its place moves" | "...; a relay also when its position changes, to a map point set or to a fix it takes as its place" |
| spec "Position", the map point | "Cleared: the node stays where it is, says so at once" | "Cleared: the node stays where it is"; a relay that sets one heartbeats at once, as its position moves; otherwise neighbours learn the flag's change with the next heartbeat they hear, on a clear band a relay's within a worst-case rotation, 195 s, a sleepy node's within a beat period, 300 s, later where a busy channel or the bucket holds one back |
| code | `clear_map_point` asked for a heartbeat | it does not; the flag's comments in `wire.rs` and `tables/neighbours.rs` say what it is for |

A sleepy node that sets a map point sends a heartbeat only if its carried flag
changes, as before; its position (its anchor's, or its own in anchorless mode)
goes with its next beat, which the lag above covers.

- **Air:** no layout changes; a cleared map point sends no heartbeat.
- **Link, store:** unchanged; nothing counts up.
- **What could go wrong:** a neighbour's sheet says "set by a person" for up to
  195 s, or 300 s from a sleepy node, after the map point was cleared, and
  longer where a busy channel or the bucket holds a heartbeat back. Stated.
- **Shown by:** `a_map_point_fixes_any_node` (`tests/carried_sleepy.rs`): after
  the clear no change heartbeat goes, and the neighbour's entry says no map
  point within 195 s from a relay and 300 s from a sleepy node.

### 5. "No transmission longer than 1 s" (item 19): removed

| | is | will be |
|---|---|---|
| spec "Regulatory limits", Kept by | the bucket; "no transmission longer than 1 s: an SF5 packet is at most 139 ms, 373 ms with the long preamble"; the power | the bucket; the power |
| code | `tables/budget.rs` `MAX_TRANSMISSION` = 1 s: the bucket refuses a longer frame, and asserts that the 1 s fits its depth; `sniff.rs`'s test asserts that the longest frame is under "the second the regulations allow" | `MAX_TRANSMISSION` and its checks go; a compile-time assertion that the longest frame, 255 bytes with the long preamble, 372.8 ms, with the reply reserve of 864 ms after it, fits the bucket's depth of 6 s (`Budget::allowed_at` gives no time for a need past the depth); the property tests draw airtimes up to that frame, not up to 1 s |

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

What the bucket does need is that a frame with the reserve it leaves fits its
depth: `allowed_at` gives no time for a need past the depth, and the frame
would wait for ever. Every send leaves the reply reserve or less, and the
longest frame with it is 1 236.8 ms against 6 s; that is what the code
asserts. A sleepy node's hand-on leaves its send queue's airtime as well, can
pass the depth, and already waits, given no time, while it does.

- **Air, link, store:** nothing changes.
- **What could go wrong:** a later change that lengthens frames. If the receive
  cycle is retuned for the real beat period (open item O26), a long preamble
  of about 0.53 s gives a 255-byte frame of about 0.67 s. That frame is legal,
  and with the reply reserve it fits the bucket; a frame and reserve past the
  depth would fail the assertion at build time.
- **Shown by:** the build, the budget's property tests and the simulator's
  output, which must not change.

### 6. A return held for a sleepy parent, without its record: counted as any return

Found by the review of item 3. A return held for a sleepy parent waits in the
delivery queue; only the send queue's messages keep their records, so its
record may be replaced meanwhile. `count` then took the queue's counts with no
wrong hop, no wrong-hop cap, and `hops` stopped at its largest instead of
dropping. "Return to parent" and "Hop count" judge a return like any hand-over,
and D256 drops at the hop count's cap. The code now follows them: from the
record's counts or, without it, the queue's, a hop count at its largest drops
the message; an owner's delivery to its node adds no wrong hop and meets no
wrong-hop cap (D256); anything else, a held return among them, adds a wrong
hop unless the receiver is strictly nearer and meets the cap. "Delivery" now
says the node's ID is in `dst_id` for an owner's delivery only; a held return
keeps its message's. Roadmap D283.

- **Air, link, store:** the count such a return carries; nothing else.
- **What could go wrong:** such a return at the cap is dropped where it went
  before. It is a return the search was ending anyway, and at the wrong-hop cap.
  An owner's delivery without its record at the largest hop count is now
  dropped too, as it was with its record; before, it went with the largest
  count again.
- **How often:** never in the runs below. A build that counted it found no
  held return without its record in `review-s4-small` seeds 1 and 2 nor in
  `district` seed 1: it needs the record table full while a return waits for
  a sleepy parent's beat.
- **Shown by:** `a_held_return_without_its_record_is_counted_as_any_return`
  (`relay/tests.rs`), which fails on the code before: it goes with one wrong
  hop more, and at the cap it is dropped. And
  `a_held_message_without_its_record_is_dropped_at_the_hop_cap`: an owner's
  delivery and a held return, each at the largest hop count, are dropped; it
  fails if the check is taken from the branch without a record.

### 7. A relay leaving the air holds mail: the mend withdrawn, the specification made true

A relay's heartbeat carries the leaving flag while it drains before a reboot
into a new image and while it flushes what it holds to turn sleepy. A mend on
another branch (`docs/leaving-holds-no-mail-2026-12-13.md` there) made such a
relay hold no mail: refused as an anchor and given no table place by eviction
steps 3 and 4. Review withdrew it:

- A hearer cannot tell a drain from a turn to sleepy, and drains are nearly
  all of them: in `district-x64-install.toml` 1 169 relays drained in a run,
  against at most 7 turning sleepy at once.
- A draining relay comes back after its reboot with its mail, kept across it.
- Refusing it as an anchor leaves its sleepy nodes without one for 10 to 20
  minutes during an update.

So the code stays: `Neighbour::holds_mail` is neither sleepy nor carried. The
specification now says so: "holds mail" is defined once, in "Nodes", as
neither flag, a relay leaving the air included, and the uses agree with it
("Neighbour table" step 4 and "An anchor that turns carried or sleepy" no
longer repeat "fixed" or "not carried"). A relay that answers a burst is still
never carried or leaving ("Heartbeat", Answers), which is what D277's reason
meant. Nothing was taken from that branch's code: its comment changes followed
its rename and are not true without it. Roadmap D284; D277 marked amended.

- **Air, link, store, code behaviour:** nothing changes.
- **Shown by:** `a_sleepy_node_takes_a_relay_leaving_the_air_as_its_anchor`
  (`relay/tests/watch.rs`), in a first rotation and in anchorless mode.

## Decided

The owner decided on 2026-12-13: items 1, 2, 3 (two exceptions kept) and 5
go as reviewed; the map-point flag stays, with the heartbeat at clearing gone
and the lag stated; a held return is counted as any return; the leaving mend
is withdrawn and the specification made true.

## Where the read was wrong

- **Item 4** said that without the exceptions nothing changes but for a
  message at the cap. In fact nearly every text between phones gains one or two
  wrong hops (above).
- **Item 6** listed the stored bit among what goes. The node's own map point
  is read by "Position" and must stay. It also did not mention that the app's
  neighbour sheet shows the flag, or that the user kept the flag on 2026-11-29.
- **Item 19** found no rule behind the second. The code does enforce it, in the
  bucket (`MAX_TRANSMISSION`); it never binds.

## The specification

- `protocol.md`: "Nodes" (items 1 and 7); "Regulatory limits" (5); "Position"
  and "Heartbeat", A heartbeat at a change (4); "Neighbour table" (4, 7);
  "Hop count" (3); "Delivery queue" (2); "Delivery" (6); "Relay choice" (7);
  "Packet formats" (4).
- `roadmap.md`: D278 (1), D279 (2), D280 (3, revising D220), D281 (5), D282
  (4, revising D77 and D84), D283 (6), D284 (7, amending D277).
- `core-interface.md`: `SleepyNode` gone from section 1 and "Memory".
- `phone-link.md`, `node.md`, `usb.md`: no change. node.md does not describe
  the flag; its stored state keeps the map point.

## The code

- `bark-proto`: `Node` has no size parameters, its heard table and delivery
  queue at `HEARD` and `DELIVERY_QUEUE`. `Relay`, a second name for it, goes
  too: the drivers, the simulator and the firmware name `Node`. `SleepyNode`,
  `can_relay` go, with the two tests that built one; the battery test
  keeps its half about a node without battery levels, and the size test its
  bound on the relay (item 1). `MAX_TRANSMISSION` goes;
  `LONGEST_FRAME` and a compile-time assertion that it fits the bucket with the
  reply reserve; two budget tests check a need past the depth instead of the
  second (item 5). `clear_map_point` asks for no heartbeat (item 4). `count`
  takes the record's or the queue's counts and judges both alike (item 6).
- No other crate changed: the flag stays, so `bark-link`, `bark-fw`,
  `bark-app` and `bark-sim` are as they were. No version counts up.

## Measured

Release builds before (`main` with the specification only) and after, same
seeds: `review-s4-small` seeds 1 and 2, `district` seed 1. The message tables
(`--messages`) and the JSON reports are the same byte for byte; only the wall
time differs. No scenario sets a map point, builds a sleepy-only node or sends
a frame near a second. A counting build found no return held
without its record in any of them (item 6), so none changed.

## Not done

- Boards and phones: the bench suite, and a map point cleared on a relay with
  a second node's neighbour sheet read, wait for the bench.
- Adversarial review of the code by other agents (step 5's second half).
