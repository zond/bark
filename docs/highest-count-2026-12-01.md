# A held message goes on from its highest count, 2026-12-01

This note holds the change, what was measured before it and what was done
(`AGENTS.md`, "Changing the protocol"). The user agreed to it on 2026-12-01,
in place of a time limit (below).

## What went wrong

A relay takes a packet with the sender and the count of the last one it
received of that message as a retransmission: it answers as it answered the
first and keeps nothing (spec "Receiving DATA", case 3). That is right while
no node sends the same count for a message twice, apart from retrying.

A node did. Message #24348 of a `district-x64` run waited in a leaf's delivery
queue, arrived there with count 22. A later copy came with count 60 and was
only ACKed; the queue kept 22. When the node turned sleepy it handed the
message on from the queue's count, under a new record, whatever the old one
held. The message then made its first trip again with the same counts.
Four relays on the way had lost their records and took it as new; the fifth
still had its record, saw the sender and count of the first trip, answered
taken and kept nothing. The message was lost.

A message sent on after a neighbour that was leaving the air goes on from the
queue's count in the same way when its record has made way meanwhile.

## Tried first: a time limit

A packet would be a retransmission only if the record was active less than a
time W ago. Measured against `main` on the same seeds, every scenario
(branch `repeat-measure`, not merged):

| W | effect |
|---|---|
| 3.15 s, one hand-over on a clear channel | 12.8 % of the districts' retransmissions come later. Ratio delivered −1.17 ± 0.17 points in `district-x64` and −1.03 ± 0.07 in `district-x64-install` (four seeds each); 30 to 45 % more seen ACKs |
| 30 s | 0.2 % come later; nothing differs beyond noise |
| 300 s | 0.01 % come later; nothing differs beyond noise |

Honest retransmissions are not bounded: a sleepy node's own message, whose
anchor missed its retries, came again 1086 s after the first; a hand-over that
failed on lost ACKs and then waited behind a refused message, 82 s. A time
limit answers these seen, and their sender starts a second search for a
message already on its way. Not adopted.

## The change

| | was | is |
|---|---|---|
| a message in the delivery queue | keeps the counts it arrived with; a later copy changes nothing | keeps the highest `hops` and `wrong` it has arrived with: a later copy raises them |
| a message that enters the delivery queue while its record holds higher counts | queued with the packet's counts | queued with the record's |
| a message handed on at the turn to sleepy, or sent on after a leaving neighbour | goes on from the queue's counts, which may be lower than the node has sent or received | goes on from the queue's counts, the highest |
| a delivery whose record is gone | the queue's count plus one | the same, the count as it stands when the frame goes; no message was lost here, the row follows from what the count now means |

No packet changes, and no timer or rule is added.

The queue keeps counts of its own, and does not hold the record in the table
instead, because a queued message is kept over a reboot and a record only if
it was active within the delivery TTL (spec "Updates over the mesh").

## Steps

1. The list above.
2. Specification: "Delivery queue" (a row for the counts; "A neighbour
   leaving the air"), "Hop count" (what the highest counts are, and why they
   never go back), "Receiving DATA" (a copy raises the queue's counts),
   "Sleepy nodes" (the hand-on), "Updates over the mesh" (kept over a reboot).
3. Code: `relay/forward.rs` `act_on` (a later copy raises the queue's counts),
   `arrive` (the record's counts) and `count` (a delivery without a record
   takes the queue's count as it stands); `tables/delivery.rs` (the field's
   meaning).
4. Two reviews apart from each other, one set to break the change and one to
   edit the text. Taken from them: the specification says the reason once, in
   "Hop count", and names the record's counts, not only those received; the
   delivery's count is read when its frame goes; two tests,
   `a_held_message_is_handed_on_from_its_highest_count` and
   `a_held_message_without_its_record_is_delivered_from_its_highest_count`,
   which fail on `main`. Found beside it and not part of this change: a return
   held for a sleepy parent and answered seen stays in the delivery queue.
5. Simulations against `main`, the same seeds, every scenario: below.

## Measured

Against `main` on the same seeds, 38 runs of every scenario and four more of
`district-x64`. 29 runs are the same to the byte: the case is rare. The
others, mean ± standard error of the paired difference:

| | runs | delivered | ratio delivered, points |
|---|---|---|---|
| `dense-power` | 2 of 3 differ | +16.5 ± 0.5 | +0.06 |
| `district-x64` | 8 | −253 ± 340 of 89 688 | +0.05 ± 0.20 |
| `district-x64-install` | 3 | +216 ± 398 of 77 133 | +0.47 ± 0.18 |

Nothing unaccounted in any run.
