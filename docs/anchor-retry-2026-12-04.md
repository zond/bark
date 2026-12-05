# A waiting message goes to the new anchor at once

2026-12-04. A change to what a sleepy node does with its own message
when it changes its anchor; no packet changes. Cleared by the user the
same day. The plan and its record, in the order of `AGENTS.md`,
"Changing the protocol".

## What goes wrong

A sleepy node's own message that its anchor does not answer waits 60 s,
doubled for each unanswered hand-over in a row, up to 600 s
(spec "A sleepy node's own message"). The wait keeps the node from
spending battery and airtime on an anchor that does not answer. The
wait already begun is kept when the node takes another anchor, though
its reason is gone.

Measured on the boards, scenario `s2-silenced`, 2026-12-04: the anchor
switched off 10 s before the message.

| seconds after the message was taken | |
|---|---|
| 1, 61, 182, 423 | handed to the silent anchor, unanswered: waits of 60, 120, 240, 480 s |
| 431 | the node takes another relay as its anchor |
| 904 | the 480 s over: handed to the anchor, taken, delivered |

The message waited 473 s with an anchor that answered.

## 1. The list

| | is | will be |
|---|---|---|
| the wait of a sleepy node's own message after an unanswered hand-over | runs out whatever the node's anchor becomes | ends when the node's anchor becomes another relay or none: the message then goes as the section's first paragraph says, to the new anchor or, with none, as a relay sends |
| the doubling | counts the unanswered hand-overs to the anchor in a row, kept with the relay's entry among the neighbours | the same: an anchor not tried before waits 60 s after its first; one the node comes back to, its entry still held, goes on from its count |
| the new anchor's ban | holds the message | the same |

## 2 and 3. The specification, reviewed

One row of "A sleepy node's own message" changed. Two reviews, apart,
one to break the rule and one to edit it:

- "Sent at once" promised more than the rule gives: the new anchor's
  ban, the send queue and the beat that goes first still apply. The row
  now says only that the wait ends.
- The row no longer said that the tries go on until one is taken.
  Restored.
- The count is the relay's, not the message's: "to that anchor".
- A node whose anchors both fall silent in turn sends more than before.
  An anchor changes at a check, which comes after two rotations without
  the anchor's heartbeat and a listen of a rotation, so at most about
  once in 325 s; each change now gives a hand-over at once and those
  60 s and 180 s after it, about 33 an hour against 6 at the full
  wait. It needs two relays that are heard and do not answer, and each
  hand-over is 3 frames of 36 ms: 3.6 s of airtime an hour at the
  worst. Accepted.
- A hand-over of the node's own message to a next hop that is not its
  anchor takes the same wait in the code, which the row gives only to
  the anchor. Not this change's; looked at while the code is open.

## 4. The code's shape

The wait is the message's `not_before` in the send queue
(`relay/forward.rs`, `handover_failed`, `Failure::OwnAtAnchor`). The
anchor changes in one place, `relay/anchor.rs` `set_anchor`, which
also runs when the same anchor moved. There, when the anchor's ID is
another or none, the node's own message waiting after an unanswered
hand-over has its wait ended, and the queue is looked at again; the
routing then applies the new anchor's ban as for any send. The wait
after a refusal or for a ban is another wait and is kept, so the
message's wait has to be told apart by its cause where the two can
meet.

## 5. Built and reviewed

An agent built it in the core, in its own checkout, with seven tests
(`relay/tests/anchor_wait.rs`). The wait keeps its cause: a queued
message's wait is marked as the anchor's where the anchor's silence
sets it, and every other wait clears the mark, since a relay's own
message refused and told to wait stays queued when the node turns
sleepy and takes its first anchor. A node that turns relay has no
anchor, and the wait ends there too.

The adversarial review found one fault: a hand-over's failure was
taken as the anchor's whatever its receiver, with the wait alone left
out when the receiver was not the anchor, so a message handed to
another hop could be offered again at once. A failure is now the
anchor's only at the anchor the node has; any other fails as a forward
does. It can be reached only with the anchor's entry expired, which
the ordinary build does not let happen. Recorded and left: no test
shows that the queue is looked at again within a burst, and the test
of a node turned relay does not follow the message to its send.

The firmware builds with it: 39 blocks, as `main`.

## 6. Simulated

Against `main` on the same seeds, 57 runs of 25 scenarios, the two
crowded districts over 16 and 12 seeds.

- 13 runs are identical.
- The dense scenarios deliver the same or a little more, and their
  slowest deliveries are faster: the 95th percentile of latency goes
  from 241 to 224 s in `dense-power`, 226 to 214 s in `dense`, 577 to
  554 s in `grid-down`.
- `district-x64` and `district-x64-install`, which are overloaded:
  185 ± 349 and 643 ± 463 more messages delivered, of some 90 000 and
  79 000. Sleepy nodes take their next message sooner, so more is
  sent and more is in flight when the run ends, 353 ± 152 and
  484 ± 319; the share delivered of what was sent moves by
  −0.21 ± 0.15 and −0.22 ± 0.15 points.

Nothing is established as worse. The decision is D273.

## 6, continued. On the boards

Scenario `s2-silenced` on the change, 2026-12-04, 5 h. The sleepy
node's anchor was switched off 10 s before its message.

| seconds after the message was taken | |
|---|---|
| 1, 61, 182 | handed to the silent anchor, unanswered |
| 323.5 | the node takes another relay as its anchor |
| 324.0 | handed to the new anchor, taken; the node's next two messages follow within a second |

The message was for the relay switched off, and came back 14 s later
with no way, as it should. Every check of the scenario passes over the
run's logs; the run itself is marked failed for a serial port held for
a moment by the runner's own reset of a board, before the boards were
flashed.

The scenario was wrong in three places, all mended with this change:
the node's three messages came 10 s apart, though a node holds one of
its own at a time; the line it expected of a message given back was
one the bench build no longer writes; and it ended before 41 blocks
could arrive.
