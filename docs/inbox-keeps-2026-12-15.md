# The inbox never gives a place away (2026-12-15)

Roadmap D307, cleared by the owner 2026-12-15.

## What goes wrong

A node keeps the messages for its own application in its inbox, 23 of
them, until the application confirms each. The application here is the
firmware's mailbox, which confirms a message once it is written to the
external flash. The inbox followed the delivery queue's rule: at a full
queue the oldest message, if it was queued the delivery TTL, 600 s, ago
or longer, gives its place to the one arriving.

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

## The change

| | how it is | how it will be |
|---|---|---|
| a message for the node's application arriving at a full inbox | takes the place of the oldest, if that is stale; else refused | refused |
| a message in the inbox | may be dropped once stale | stays until the application confirms it, or the node resets without keeping it |
| a message already queued here whose destination this node comes to own, the inbox full | dropped: too late to refuse | the same |
| packets, the phone link, stored layouts | | unchanged |

A refusal is the one the delivery queue gives for another node's
message: the sender keeps the message and tries elsewhere or later, and
in the end the origin's app says that it was not delivered.

## The code

- `bark-proto`: the inbox is a queue of its own kind or the delivery
  queue without staleness, whichever reads plainer; `has_room_for` and
  the arrival no longer make room in it; the feed's wake-up no longer
  waits for an inbox place by time.
- The test of the rule shows a full inbox refusing after the TTL, and
  every message held still there.
- Documents: the specification's "Delivery queue", `core-interface.md`,
  `bark-fw/README.md` (now true as written).

## Work

1. This note and the specification, 2026-12-15.
2. The build, 2026-12-15: the inbox is a queue of its own kind,
   `tables/delivery.rs` `Inbox`, which has no TTL and no way to make
   room; `has_room_for` asks whether it is full. The feed's wake-up for
   the application's message set aside, `room_for`, is at once while a
   place is free and none while the inbox is full: a place there comes
   free only by a confirmation, after which the driver asks for its
   wake-up again. Tests: `a_full_inbox_refuses_and_keeps_every_message`,
   `a_full_inbox_refuses_whatever_the_age_of_its_messages`. Its review:
   open.
3. The simulator's tests, 2026-12-15: all pass; `district-x64-install`
   seed 2 runs to its end, after the fix of a separate fault it had
   found, a node closing for a reboot that left its feed's wakeup due.
