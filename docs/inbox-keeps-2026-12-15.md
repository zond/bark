# The inbox never gives a place away (2026-12-15)

Roadmap D307, cleared by the owner 2026-12-15 (the inbox's rule) and
2026-12-16 (the package below).

## What goes wrong

**The inbox drops what it ACKed.** A node keeps the messages for its own
application in its inbox, 23 of them, until the application confirms
each. On a board the application is the mailbox, which confirms a message
once it is written to the external flash. The inbox followed the delivery
queue's rule: at a full queue the oldest message, queued the delivery TTL,
600 s, ago or longer, gave its place to the one arriving. A message in the
inbox has been ACKed as delivered; when it made way nobody was told. It
happened whenever the mailbox took nothing for 600 s while messages came:
without limit on a node whose external flash did not answer (roadmap
D303), from its 24th message on. Found by reading, 2026-12-15, with the
core's own test (`the_inbox_keeps_messages_by_the_delivery_queue_s_rule`).

**Refusing instead shows three more faults.** The rule "a full inbox
refuses" was built first. Its adversarial review (scratch tests `review_*`
in `target/claude/review-scratch/bark-proto/src/node/relay/tests.rs`)
found that an inbox that stays full for hours, as on a node without its
mailbox, turns a refusal into a cost without end:

1. A delivery its node refuses waited the told wait, one ban, 1.58 s, and
   outside the node's window then went again with the long preamble: for
   one 5-byte text, 803 long frames and 28 short an hour, 209.6 s, 5.8 % of
   the holder's time. A forward refused by the relay it is addressed to
   goes round it, and where that relay is the last candidate waits a ban
   and is offered again: about 2 200 short frames an hour, 57 s; to a node
   in anchorless mode, long frames of 260 ms each ban, more than the
   bucket's 9.83 %, so the sender's whole spare budget.
2. The application's own message to its own node, the inbox full, is set
   aside until a confirmation frees a place, which on such a node never
   comes; meanwhile the node takes nothing more from its application.
3. A DATA arriving after a place freed, before the node's next wakeup, is
   ACKed; the message set aside then takes the place, and the DATA is
   dropped. This predates D307, and holds for the delivery queue too.

**Two shapes dropped.** First, three rules for the symptoms: a refused
delivery waits for its node's next beat, the own message at a full inbox
given back busy, the set-aside message's place reserved. They left the
refusals by a relay or an anchorless addressee without end. Then the
cause, a node without its mailbox returning what ends at it as a search
with no way: the parent marks a message arrived once its addressed node
takes it and answers the return "taken" and drops it, and an accepted
return would leave the destination with no owner, so its search ends at
the wrong-hop cap with nobody told. The package keeps the refusal and
bounds its cost.

## The change

| | how it is | how it will be |
|---|---|---|
| a DATA for the node's application at a full inbox | takes the place of the oldest, if stale; else refused | refused, one ban |
| a message in the inbox | may be dropped once stale | stays until the application confirms it, or the node resets |
| a message refused by the node it is addressed to, relay or sleepy, a delivery among them | a delivery waits the told wait and goes again, outside the window with the long preamble; a forward goes round the refuser, or waits a ban and goes again where it is the last candidate | waits in the delivery queue for that node; every message held for it goes at its next heartbeat or beat heard: a sleepy node's in its window, a relay's at once on its heartbeat, an anchorless node's at once on its anchorless beat with the long preamble |
| where such a message cannot wait (no place, a sleepy node, a node about to turn sleepy) | goes round | the addressee counts as tried while it is queued there, as across a one-way link |
| the heard table's mark | a delivery unanswered since the node's last beat | unanswered or refused |
| the flush before a relay turns sleepy | a message whose ACK comes is done | one whose ACK takes it is done; each has its attempt whatever the others' answers |
| a node whose application takes no messages | the inbox fills, then (D307) refuses | refuses every DATA addressed to it from the first, told one ban; relays, holds mail, answers asks, pings and update pieces as before |
| the application's own message to its own node, the application taking none | set aside, for ever | given back at once, no way |
| what the inbox holds when the application stops taking messages | | kept until the next reset, then lost: at most 23, ACKed |
| the driver's say | | `AppCommand::TakesMessages(bool)`, true from the start; the firmware sends false when the external flash did not answer at boot, and at the first failed write of a mailbox item |
| a message set aside, for the delivery queue or the inbox | released into a place once one comes, after a DATA may have been ACKed for it | has the first place that comes; a DATA is taken only for a place beyond it |
| a confirmation | needs no `handle` | needs none, but the driver asks `next_wakeup()` again after it |
| packets, the phone link's table, stored layouts, versions | | unchanged |

## Decisions

- **The heartbeat or beat decides, not the told wait.** A message refused
  by its addressee goes again at that node's next heartbeat or beat heard.
  The told wait still bans the node as a next hop for forwards and
  returns ("Bans"), so it keeps its meaning; it decides nothing about
  when the waiting message goes. One rule each, and the cost is bounded
  by the hearing alone: a heartbeat heard before the wait is over costs
  at most one refused frame.
- **The whole node waits.** The refusals an addressee gives (no place in
  its inbox or for the record, its bucket, an application that takes no
  messages) hold for any message for it, so every message held for it
  waits, and it is offered one each time it is heard.
- **The delivery queue holds it, as for a leaving neighbour** (D186): the
  same place, age and staleness, and a message refused by a relay goes to
  it as to a node heard as a relay. Unlike a leaving neighbour's, it is
  not let go when the node's entries expire: only the addressee can take
  it, and a message for a node gone dark stays until its place is needed.
- **Where it cannot wait, the addressee counts as tried** for it, as
  across a one-way link: the search goes on to its next candidate or back
  to its parent, a relay that can hold it. Going round would wait a ban
  and offer again without end where the addressee is the last candidate.
- **One ban for an application that takes no messages.** "Bans" tells one
  ban for want of anything else, a place in the inbox among it. A longer
  wait would be as true, but it bans the node as a next hop for every
  message at every neighbour, and such a node still relays.
- **No way for the application's own message to its own node.** Busy
  would have the app offer it again each wait for ever, and no neighbour
  is false. No way says the message cannot get there, which is what holds;
  its definition widens from "its search came back" to cover it. This
  widens give-back reason 2 and is flagged for the owner; no new code.
- **The first failed item write stops the mailbox's taking for the boot,**
  as the owner set it. A write that would have taken on a second try is
  then lost to receiving until the next boot.
- **The set-aside place covers the inbox too.** With a mailbox, the own
  message at a momentarily full inbox is set aside as before; the fault
  of the ACKed and dropped DATA was found on the inbox.

## Figures

From "Physical layer": a DATA with a 5-byte text is 34 bytes, 8 × 34 + 16 =
288 bits, 15 blocks of 5 symbols; with 12 symbols of preamble and 14.25
of sync and header, 101.25 symbols of 0.256 ms, 25.92 ms; with the long
preamble 927 + 14.25 + 75 symbols, 260.16 ms.

| a node that refuses for ever | heard | offers an hour | the holder's airtime an hour | before |
|---|---|---|---|---|
| sleepy, with an anchor | each beat, 150 to 300 s | 12 to 24, short | 0.31 to 0.62 s | 831 frames, 209.6 s |
| a relay | its heartbeat on the holder's channel, once a rotation, 65 to 195 s | 18 to 55, short | 0.47 to 1.43 s | about 2 200, 57 s |
| in anchorless mode | its anchorless beat on the holder's channel, once in 13 beats, 300 to 601 s | 6 to 12, long | 1.56 to 3.12 s | up to the bucket, 354 s |

The refusing node answers each with an ACK, 17.0 ms.

A full inbox with a working mailbox, from `bark-fw/README.md`, Mailbox:
an item costs at most 7.2 ms (2.05 ms over the bus, a 3 ms program, a
2.1 ms read back); an erase 12 ms and its check 33 ms, at most twice in 23
slots; a confirmation waits behind at most 1 024 marks of 3.067 ms,
3.14 s. A place comes within about 3.2 s, the inbox empties within
3.4 s; a message refused meanwhile waits one heartbeat or beat.

## The code

The build is a later step; the parts reached:

- **The inbox** (built): `tables/delivery.rs` `Inbox`, `has_room_for`.
- **Refused where it ends.** `forward.rs`: `refusal()` gains a case for a
  refusal by `out.message.dst_id()`, a forward or a delivery; the forward
  leaves by `wait_for` as a `Holds::Here` entry for that node with no
  `relay_home`, a delivery stays queued; both mark the node
  (`heard.missed`, `direct_failed`). `delivery.rs`: `heard_as_relay`
  serves a relay addressee as now; a new hearing of an anchorless beat
  (`heartbeat.rs`, where an anchorless beat is taken) sends the node's
  oldest at once with the long preamble, through `feed_direct`. Where it
  cannot wait, the refuser's slot joins `passed`, the one-way mark. The
  `Refusal::Waits` arm and its kept transmissions go. The flush's feed
  ignores the mark, so each flushed message has its attempt.
- **Takes no messages.** `AppCommand::TakesMessages` sets a flag on the
  node; the verdict on a DATA (`has_room_for` for this node) refuses while
  it is clear, told one ban; `originate` gives back `Why::NoWay` for
  this node. `bark-fw`: `src/node.rs` sends it at boot without the chip
  and on the first failed item in `Mailbox::op_done`.
- **The set-aside place.** The verdict counts the held message:
  `DeliveryQueue::room_at` and the inbox's `is_full` ask for one place
  more while a message is set aside for them; `release_held` takes the
  place first. `feed_wakeup` keeps its note on confirmations.
- **Tests:** the three `review_*` turned into tests of the new rules, and
  a relay and an anchorless addressee that refuse for an hour.

## Work

1. The inbox's rule and its specification, 2026-12-15.
2. Its build, 2026-12-15: `Inbox`, which has no TTL and no way to make
   room. Tests: `a_full_inbox_refuses_and_keeps_every_message`,
   `a_full_inbox_refuses_whatever_the_age_of_its_messages`. Its
   adversarial review found the faults above.
3. The simulator's tests, 2026-12-15: all pass; `district-x64-install`
   seed 2 runs to its end, after the fix of a separate fault it found, a
   node closing for a reboot that left its feed's wakeup due.
4. The three symptom rules specified, 2026-12-15, then dropped.
5. The return, worked out and dropped, 2026-12-16.
6. This package, steps 1 and 2 of the protocol change, 2026-12-16: this
   note and the specification ("Addresses", "Owner", "Next hop", "Bans",
   "Receiving DATA", "Bounds", "Heard table", "Delivery queue",
   "Delivery", "Message records", "Sleepy nodes"), phone-link "Mailbox",
   `core-interface.md`, `bark-fw/README.md`, roadmap D307. The code on
   the branch has the inbox's rule only. Next: the specification's review.
