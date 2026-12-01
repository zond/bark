# A held message goes on from its highest count, 2026-12-01

This note holds the change, what was measured before it and what was done
(`AGENTS.md`, "Changing the protocol"). The user agreed to it on 2026-12-01,
in place of the time limit below.

## What went wrong

A relay takes a packet with the sender and the count of the last one it
received of that message as a retransmission: it answers as it answered the
first and keeps nothing (spec "Receiving DATA", case 3). That is right while
no node sends the same count for a message twice, apart from retrying.

A node did. Message #24348 of a `district-x64` run waited in a leaf's delivery
queue, arrived there with count 22. A later copy came with count 60 and was
only ACKed. When the node turned sleepy it handed the message on from the
count the queue had kept, 22, and its record, which held 60, was replaced by a
new one. The message then made its first trip again with the same counts.
Four relays on the way had lost their records and took it as new; the fifth
still had its record, saw the sender and count of the first trip, answered
taken and kept nothing. The message was lost.

The same can happen without the turn: a message whose record has made way is
delivered from the queue with the queue's count, as before the later copy.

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
| a delivery whose record is gone | the queue's count plus one | the same; the queue's count is now the highest |

No packet changes, and no timer or rule is added.

## Steps

1. The list above.
2. Specification: "Delivery queue" (a row for the counts), "Hop count" (a
   message from the delivery queue), "Sleepy nodes" (the hand-on refers to
   the queue's counts).
3. Code: `relay/forward.rs` `act_on` (a later copy raises the queue's counts)
   and `arrive` (the record's counts); `tables/delivery.rs` (the field's
   meaning).
4. Reviews of the specification and the code, apart from each other.
5. Simulations against `main`, the same seeds, every scenario.
