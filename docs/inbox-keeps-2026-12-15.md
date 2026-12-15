# The inbox never gives a place away (2026-12-15)

Roadmap D307: the rule and three changes that make it safe, one package,
cleared by the owner 2026-12-15.

## What goes wrong

**The rule's own fault.** A node keeps the messages for its own
application in its inbox, 23 of them, until the application confirms
each. The application here is the firmware's mailbox, which confirms a
message once it is written to the external flash. The inbox followed the
delivery queue's rule: at a full queue the oldest message, if it was
queued the delivery TTL, 600 s, ago or longer, gives its place to the one
arriving.

A message in the inbox has been ACKed as delivered. When it made way
nobody was told: the sender's app shows it delivered, and no phone ever
gets it.

It happens whenever the mailbox takes nothing for 600 s while messages
arrive. A node whose external flash did not answer at boot has no
mailbox (roadmap D303): from its 24th message on, each one more than
600 s after the oldest held, every arrival is ACKed and one is dropped,
without limit. `bark-fw/README.md` said that the core then refuses.
Found by reading, 2026-12-15, with the core's own test of the rule
(`the_inbox_keeps_messages_by_the_delivery_queue_s_rule`).

The rule alone, a full inbox refuses, was built first. Its adversarial
review found it unsafe alone, for a full inbox now stays full for hours on
a node with no mailbox. Its scratch tests, `review_*` in
`target/claude/review-scratch/bark-proto/src/node/relay/tests.rs`, show
three faults:

1. **A refused delivery is offered again without end.** A refused delivery
   waited the told wait, one ban, 1.58 s, for want of a place; outside the
   node's window it then went again with the long preamble. A refusal is
   no failure and counts no attempt (`refusal()` in
   `bark-proto/src/node/relay/forward.rs`, `Refusal::Waits`, and
   `early()`). For one 5-byte text to a sleepy node beating every 225 s:
   an offer every 4.5 s, 803 long frames and 28 short an hour, 209.6 s of
   airtime, 5.8 % of the holder's time, for as long as the inbox stays
   full (`review_holder_reoffers_a_refused_delivery`).
2. **The application's own message to its own node blocks the
   application.** A phone's text to another phone of the same node, the
   inbox full, was set aside inside the node (`Way::SetAside`) until a
   place came. Only a confirmation frees a place in the inbox, so it may
   never come, and meanwhile the node takes no message from its
   application: `accepts_send` stays false, with no time told
   (`review_own_to_self_held_blocks_sending_forever`).
3. **A DATA is ACKed and dropped** (before D307 too). When a place comes
   free, a DATA from the air before the node's next wakeup is ACKed as
   taken; the same `handle` first releases the message set aside into that
   place (`release_held`), and the DATA then finds none and is dropped
   (`review_confirm_then_data_before_wakeup`).

## The change

| | how it is | how it will be |
|---|---|---|
| a message for the node's application arriving at a full inbox | takes the place of the oldest, if that is stale; else refused | refused, told one ban |
| a message in the inbox | may be dropped once stale | stays until the application confirms it, or the node resets without keeping it |
| a message already queued here whose destination this node comes to own, the inbox full | dropped: too late to refuse | the same |
| a refused delivery (in the window, outside it, a flush's, to a node heard as a relay) | waits the told wait in the send queue, keeping its unanswered transmissions, then goes again, outside the window with the long preamble | ends its hand-over, as an unanswered one; its node is marked out of its window, so every message for it waits for its next beat, or heartbeat as a relay, the first heard once the told wait is over; then a fresh hand-over |
| the heard table's entry | whether a delivery to the node went unanswered since its last beat | whether one went unanswered or was refused since then, and until when the last refusal's told wait lasts |
| the application's own message for its own ID, the inbox full | set aside until a place comes | given back busy, with one ban's wait |
| the application's own message that ends here for another node, the delivery queue full | set aside until a place comes | the same: within a delivery TTL the oldest turns stale and gives its place up |
| a DATA arriving while a message is set aside | takes a place that has come free, or a stale message's, before the one set aside is released into it; ACKed and dropped if that leaves it none | needs a place beyond the one set aside, which goes in first; else refused, told one ban |
| packets, the phone link's table, stored layouts, versions | | unchanged |

### Decisions inside the change

- **The told wait still holds.** Every refusal is honoured for the wait
  it tells ("Bans"); a refused delivery waits besides for a beat, as the
  node listens only then. So the holder offers again at the first beat
  heard once the told wait is over. For want of a place in the inbox the
  wait is one ban, and a beat after a refusal in the window is at least
  150 s away, so the told wait decides only where a beat falls within a
  ban of a refusal outside the window, about 1.58 / 225 = 0.7 % of them.
  It decides more for a return held for a sleepy parent that its gate
  refuses with a place in its line.
- **The whole node waits, not the one message.** A refusal for want of a
  place, in the inbox or in the bucket, holds for every message for the
  node; the window's one offer a beat is the bound sought. A return
  refused at the sleepy parent's gate makes the node's messages for its
  inbox wait a beat too: a delay of at most a beat period, 300 s.
- **Fresh attempts.** The refused hand-over ends; the next beat opens a
  window sized for one hand-over with all its attempts, 3.39 s, so the
  rule that kept the transmissions across a refusal goes.
- **The flush is not held back.** A relay about to turn sleepy sends each
  message once with the long preamble, 41 frames at most; a refusal there
  holds back none of the others, which keeps the flush's end as it is.
- **One ban for the application's own message.** It is what a refusal for
  want of a place tells ("Bans", for want of anything else): the node
  cannot foretell a confirmation. The app offers the message again by
  itself after each wait (phone-link "Sending"); nothing goes on the air.
- **Setting aside stays only for the delivery queue.** `Way::SetAside`
  arises where the application's own message ends here and
  `has_room_for` its node is false: for its own ID the inbox, for any
  other node the delivery queue. Only the second remains, and there time
  makes the place.

### Cost afterwards

From the airtime table ("Physical layer"): a DATA with a 5-byte text is
34 bytes; 8 × 34 + 16 = 288 bits, 15 blocks of 5 symbols, 75 symbols, with
12 of preamble and 14.25 of sync and header 101.25 symbols of 0.256 ms,
25.92 ms; with the long preamble, 927 + 14.25 + 75 symbols, 260.16 ms.
The measured hour checks: 803 × 260.16 ms + 28 × 25.92 ms = 209.6 s, 5.8 %.

| the node | offers an hour | the holder's airtime an hour |
|---|---|---|
| sleepy, with an anchor, beats 150 to 300 s apart ("Beats") | 12 to 24 short frames, 16 at the mean of 225 s | 0.31 to 0.62 s, 0.41 s at the mean: 0.011 % of the time, 1/500 of before |
| heard as a relay, its heartbeat on the holder's channel once a rotation, 65 to 195 s ("Heartbeat") | 18 to 55, about 28 at the mean rotation of 130 s | 0.47 to 1.43 s, 0.72 s at the mean; before, one short frame each ban, about 2 200 an hour, 57 s |
| any, the longest frame, 138.6 ms | as above | at most 55 × 138.6 ms = 7.6 s, 0.21 % |

The refusing node answers each with an ACK, 17.0 ms: 0.27 s an hour at
16 beats, more than its 16 beats take, 230 ms.

## The code

The build is a later step (step 4 plans it in full); the parts reached:

- **Refused delivery.** `forward.rs`: `refusal()` and the `Refusal::Waits`
  arm take the path of `Failure::Deliver` and `Failure::Direct` (the
  hand-over leaves the send queue, the node is marked, `direct_failed`);
  `tables/heard.rs`: the `MISSED` mark covers a refusal, the entry keeps
  the told wait's end, `heard()` and `awake()` honour it; `early()` and
  `try_deliver` need no change beyond the mark.
- **Own message to its own node.** `originate` or `route`'s `way()`:
  `Way::SetAside` only where `dst_id` is not this node; for this node a
  full inbox gives back `Why::Busy` with `retry_at` one ban on, as the gate
  does. `room_for` loses its inbox arm for the held message;
  `feed_wakeup`'s note on confirmations goes.
- **The set-aside place.** The verdict on a DATA (`has_room_for` for
  another node) counts the held message as queued: `DeliveryQueue::room_at`
  and `has_room` ask for one place more while a message is set aside, and
  `release_held` takes the place first.
- Tests: the three `review_*` tests turned into tests of the new rules.

## Work

1. This note and the specification of the rule, 2026-12-15.
2. The build of the rule, 2026-12-15: the inbox is a queue of its own
   kind, `tables/delivery.rs` `Inbox`, which has no TTL and no way to make
   room; `has_room_for` asks whether it is full. Tests:
   `a_full_inbox_refuses_and_keeps_every_message`,
   `a_full_inbox_refuses_whatever_the_age_of_its_messages`. Its
   adversarial review found the three faults above.
3. The simulator's tests, 2026-12-15: all pass; `district-x64-install`
   seed 2 runs to its end, after the fix of a separate fault it had
   found, a node closing for a reboot that left its feed's wakeup due.
4. The package, steps 1 and 2 of the protocol change, 2026-12-15: this
   note's list and the specification ("Addresses", "Bans", "Owner",
   "Receiving DATA", "Bounds", "Sleepy nodes", "Heard table", "Delivery
   queue", "Delivery", the flush included), phone-link "Sending", `core-interface.md`,
   `bark-fw/README.md`, roadmap D307. The code on the branch still has the
   old behaviour of the three. Next: the specification's review, step 3.
