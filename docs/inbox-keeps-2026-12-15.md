# The inbox never gives a place away (2026-12-15)

Roadmap D307, revising D122; cleared by the owner 2026-12-15 and
2026-12-16.

## What goes wrong

**The inbox drops what it ACKed.** A node keeps the messages for its own
application in its inbox, 23 of them, until the application confirms
each. On a board the application is the mailbox, which confirms a message
once it is written to the external flash. The inbox followed the delivery
queue's rule: at a full queue the oldest message, queued the delivery TTL,
600 s, ago or longer, gave its place to the one arriving. A message in the
inbox has been ACKed as delivered; when it made way nobody was told. It
happened whenever the mailbox took nothing for 600 s while messages came:
without limit on a node whose external flash did not answer (D303), from
its 24th message on. Found by reading, 2026-12-15, with the core's own
test (`the_inbox_keeps_messages_by_the_delivery_queue_s_rule`).

**A node without its mailbox.** Refusing at a full inbox is true, but on
such a node the inbox fills and stays full: the node ACKs 23 messages it
will never hand on, then refuses the rest for as long as it runs. Its own
application's message to itself waits set aside for a place that never
comes, and meanwhile the node takes nothing more from its application.

**The set-aside message and an ACKed DATA** (before D307 too). A message
of the application's own that ends here at a full delivery queue or
inbox is set aside. When a place came free, a DATA from the air before
the node's next wakeup was ACKed; the set-aside message then took the
place, and the DATA was dropped. The review's scratch tests show both
(`review_own_to_self_held_blocks_sending_forever`,
`review_confirm_then_data_before_wakeup`, in
`target/claude/review-scratch/bark-proto/src/node/relay/tests.rs`).

**Shapes tried and dropped.** Three: rules for each symptom of a refusal
(a refused delivery waits for its node's beat, the own message at a full
inbox given back busy), which left the refusals of a relay or an
anchorless node without end; a return of what the node cannot take,
which its parent, having marked the message arrived when the node took
it, answers taken and drops, the search then having no owner and ending
at the wrong-hop cap; and holding a message refused by its addressee for
that node's next heartbeat or beat, which two reviews broke: it stranded
messages at relays that do not own them, starved others behind a
refuser's place in line, and dropped an ACKed message through the
one-way mark. Refusals stay as they are.

## The change

The left column is `main`.

| | how it is | how it will be |
|---|---|---|
| a DATA for the node's application at a full inbox | takes the place of the oldest, if stale; else refused | refused, one ban |
| a message in the inbox | may be dropped once stale | stays until the application confirms it; a reset loses it, but for an install's reboot, which keeps it and its age, as before; the age now only places it among the delivered messages |
| a node whose application takes no messages | the core does not know it; the inbox fills, then drops by staleness | the driver says so (`AppCommand::TakesMessages(false)`); the core refuses every DATA whose `dst_id` is its own, from the first, one ban |
| the application's own message for its own node, the application taking none | set aside until a place comes, which never does | given back at once, no way; one set aside when the application stops is given back so too |
| give-back reason 2, no way | its search came back with nowhere left to go | also: for this node, whose application takes no messages |
| what the inbox holds when the application stops taking messages | | stays; `inbox()`, `inbox_len()`, `confirm` work as ever; lost at a reset but an install |
| "Owner": a message already queued here that comes to end here, with no place | dropped at a full delivery queue or inbox | the same; it may take a place a set-aside message waits for |
| a message set aside, for the delivery queue or the inbox | released into a place once one comes, after a DATA may have been ACKed for it | takes the first place that comes; a DATA from the air is taken only for a place beyond it |
| a set-aside message at a node turning sleepy | one for the delivery queue goes back into the send queue | the same; one for the inbox stays set aside, as it ends here still |
| a confirmation | needs no `handle` | needs none; one that frees a set-aside message's place makes `next_wakeup()` now, and the driver asks again after each |
| "The ACK" | a taken packet is kept unless the record table, send queue or delivery queue has no place | the inbox named too; the decision holds no place until the ACK |
| the firmware | places a message whose write failed again | at the first failed item write, and without the chip at boot, says the application takes no messages for the boot, places nothing more, and is nobody's home |
| packets, the phone link's table, stored layouts, versions | | unchanged |

## Decisions

- **`dst_id`, not "addressed to it".** In "Receiving DATA" a packet
  addressed to a node is one whose `dst_hop` is its; the rule is for the
  messages whose destination is the node, which relays hand it as next
  hop, owners deliver, and its own application sends.
- **One ban.** "Bans" tells one ban for want of anything else, a place in
  the inbox among it. A longer wait would be as true, but it bans the node
  as a next hop for every message at every neighbour, and such a node
  still relays.
- **No way for the application's own message to itself.** Busy would have
  the app offer it again each wait for ever, and no neighbour is false. No
  way says it cannot get there. The reason's meaning widens; the owner
  has cleared it; no new code.
- **The reservation binds only DATA from the air.** "Owner"'s message
  already queued here, which comes to end here, has been taken and cannot
  be refused; it takes a free place before the set-aside message, which
  waits on, rather than be dropped.
- **A decided take holds no place.** The code acts on a take only after
  its ACK (`arrive`), and holds nothing between; "The ACK" said so for the
  record table and the queues, and now names the inbox too. An
  `AppCommand::Send` to self in the 20 ms between a take's decision and
  its ACK can take the last place, and the DATA is then dropped (the
  breaker's finding 8): left as it is, a known, narrow loss.
- **The firmware's first failed item write** ends taking for the boot,
  as the owner set it; a write that would have taken on a second try is
  lost to receiving until the next boot.
- **The inbox's messages after the first failed write are the one loss
  left.** Up to 23 messages the node ACKed and holds in its inbox are
  never placed in the mailbox that boot, as the mailbox takes no more,
  and a reset other than an install's loses them (owner, 2026-12-16).
- **The cost is accepted.** Senders treat this node's refusals as any.
  No rule bounds the cost until such a node is seen in the field and
  measured (owner, 2026-12-16).

## The cost of a node that takes no messages

Checked against the specification and the code. A ban is 155.52 ms /
9.83 % = 1.582 s. A 5-byte text is a 34-byte DATA: 8 × 34 + 16 = 288
bits, 15 blocks of 5 symbols, with 12 symbols of preamble and 14.25 of
sync and header 101.25 symbols of 0.256 ms, 25.92 ms; with the long
preamble 927 + 14.25 + 75 symbols, 260.16 ms. An ACK, 17.0 ms. A relay's
bucket fills 354 s an hour.

- **A relay so, from a neighbour.** A refused forward goes round the
  refuser (`refusal()`, `Refusal::GoesRound`; "Next hop", Refusers). The
  node is not tried, so no relay owns its position while it is a live
  neighbour ("Owner"), and the search finds no owner: it passes the
  wrong-hop cap and is dropped, nobody told, or comes back to a relay
  where the node is the one candidate left, and there waits each ban
  and is offered again ("unless that leaves none"; `next_hop`). It never
  ends while the node is in that relay's table, and never reaches its
  origin as no way. The node tells its refusals places in one line a ban
  apart ("Bans", for want of anything else), so it is offered
  3600 s / 1.582 s, at most 2 277 times an hour, whoever offers: 59.0 s
  of offers, 16.7 % of one sender's budget, and 38.7 s of refusals, 10.9 % of its
  own. A full frame, 138.6 ms, would take 316 s, nearly a whole budget.
- **A sleepy node so, from its holder.** A refused delivery waits the
  told wait and goes again, outside the window with the long preamble
  while the holder spares the long frame. Measured in the core
  (`review_holder_reoffers_a_refused_delivery`): 803 long and 28 short
  frames an hour, 209.6 s, 5.8 % of the time, 59 % of the holder's
  budget. The sleepy node receives and refuses each: 831 ACKs, 14.1 s at
  32 mA, and 209 s of reception at 5.8 mA, together about 0.52 mA more on
  its 0.56 mA, 0.58 mA with the ACK listens. The message stays until stale and its place is needed.
- **A node in anchorless mode so.** As for a relay, each offer with the
  long preamble: 2 277 × 260.16 ms = 592 s is more than a bucket fills,
  so the offers take whatever the sender's bucket spares.
- **A sleepy node anchored on such a relay, its phone sending to it.** Its
  own message is refused by its anchor and given back busy with a ban's
  wait ("A sleepy node's own message"); the app offers it again by itself
  after each ("Sending"): up to 2 277 short frames an hour, 59 s at
  32 mA, about 0.53 mA more, until the person cancels it.
- **A relay's own message, whose only neighbour is such a node,** stays
  held for ever: the node takes nothing more from its application.

All of it lasts until the node goes, from its neighbours' tables or
replaced, or the message is dropped at the cap, or, at a holder, is stale
and its place needed.

## Known and left

- **A chip that fails while running is not shown to the phone.** Node's
  `faults` bit 0 says the external flash did not answer at boot (D309).
  The least change, proposed and not written: bit 0 means "the memory
  chip does not work", set at boot as now and at the first failed write
  too; Node is read once a connection, so a phone linked at the failure
  learns it at its next connection.
- **A stopped mailbox reads to the person's phones as a home removed.**
  The node reads as nobody's home once its mailbox stops (spec "Phone
  link", Home), while its records still hold the person's key. The app
  (`bark-app/lib/node_admin.dart`, `keepHome` and `_phonesLoop`) does
  this, unchanged:
  - *One phone per person.* At its next link Home reads not theirs, and
    no other record of the person's holds a home, so the app tells the
    person their home no longer keeps their mail and to set it again;
    Settings then offers to set it, and the write is refused, not ready,
    which Settings shows as a failed setting.
  - *A phone linked as the mailbox stops.* Nothing tells it; it reads
    Home again only when the node's records change during the link,
    and then says the home was removed as above, or at its next link,
    as above or below.
  - *Another phone of the person holding the home.* Another record of
    the person's holds the key, so the app writes the key again, silently;
    the write is refused, which it notes in its log only, and the person
    is told nothing.
  After the next boot, with the chip working, Home reads theirs again.
- The Swedish and Ukrainian manual's three new sentences want a native
  reading.

## The code

Built 2026-12-16 (Work, 7):

- **The inbox**: `tables/delivery.rs` `Inbox`, which has no TTL and no
  way to make room; `Inbox::free`.
- **Takes no messages.** `AppCommand::TakesMessages` sets
  `OwnMessage::takes` (in what the struct's alignment left free: the
  node's size is unchanged). `Node::room` refuses an offered DATA whose
  `dst_id` is this node's while it is clear, `Refused::TakesNoMessages`,
  told one ban by `refusal_wait`'s "anything else"; a take decided
  before is not asked again (`Taking::Taken`), and `arrive` places it as
  "The ACK" says. `originate` gives the application's own message for
  this node back `Why::NoWay` and makes no record, so that offered again
  once the application takes messages it is delivered.
  `Node::takes_messages` gives back, no way, a message set aside for the
  inbox when the flag turns clear, and forgets its record for the same
  reason. `route` needs nothing: an own message
  for this node never enters the search.
- **The set-aside place.** `DeliveryQueue::places` counts the places a
  run of arrivals finds, as `make_room` would make them; `Node::room`
  asks an offered DATA for more places than the one a message set aside
  for the same table waits for (`set_aside_for`, `places_for`). A
  message already queued here (`route`, `arrive`), or a take already
  ACKed, does not count it. `release_held` places the set-aside message
  in the first place at the next `schedule`; `feed_wakeup` makes
  `next_wakeup()` now once a confirmation frees an inbox place, as it
  did. `turn_sleepy` keeps one set aside for the inbox set aside.
- **The drivers.** The simulator reads a node's next wakeup after the
  event's actions, among them its application's confirmations
  (`bark-sim/src/sim.rs`); `bark-driver` reads it at every step, and the
  tests' harness after every event. `Request::TakesMessages` carries the
  firmware's word to the core; `bark-driver`'s first step serves the
  application's requests after the boot's wakeup, so that a node with no
  mailbox says so before its kept own message is offered or a DATA heard.
- **The firmware.** The mailbox stops (`Mailbox::stop`, `takes`) at the
  first item the node placed that it does not hold once its writes are
  done (`bark_node::app::App::placed`, `Parts::not_written`), which an
  item's failed write and an erase that failed under it both leave; with
  no mailbox at boot it takes none from the start. `App::takes_none`
  then owes the core `TakesMessages(false)`, told once from the node's
  loop (`LinkApp::request`), and `App::place` places nothing more. A
  stopped mailbox is nobody's home: Home reads so, and a write of 1 is
  answered 0x80 (`ble/writes.rs`, `ble/values.rs`).
- **Tests.** `bark-proto`: `a_full_inbox_refuses_and_keeps_every_message`
  (also the wakeup after a confirmation),
  `a_set_aside_message_takes_the_first_place_before_a_data_from_the_air`,
  `a_node_that_takes_no_messages_refuses_them_from_the_first_and_relays`,
  `a_set_aside_message_goes_back_when_the_application_stops_taking`,
  `a_message_set_aside_for_the_inbox_stays_so_as_the_node_turns_sleepy`,
  `a_queued_message_that_comes_to_end_here_may_take_the_set_aside_place`,
  `a_take_decided_before_the_application_stops_taking_is_placed`,
  `a_data_for_the_delivery_queue_is_taken_only_beyond_the_set_aside_place`,
  `the_places_a_full_queue_makes_are_its_stale_oldest_and_its_returns`;
  `bark-node`: `at_the_first_failed_write_nothing_more_is_placed_and_the_core_is_told`,
  `without_the_mailbox_the_core_is_told_at_boot_and_nothing_is_placed`;
  `bark-app-layer`: `a_stopped_mailbox_takes_none_and_is_nobodys_home`;
  `bark-driver`: `a_status_goes_between_the_core_and_the_application`
  carries the new request,
  `the_application_s_first_word_reaches_the_core_before_any_work`.
  Each of the code review's three mutations fails a test: the
  reservation kept for the inbox alone, and a delivery queue's places
  counted as one, fail the delivery-queue test; the flag asked of a take
  already decided fails the decided-take test. Dropping the record's
  forgetting fails `a_set_aside_message_goes_back_when_the_application_stops_taking`;
  the driver's first step without the requests fails its test.

## Work

1. The inbox's rule and its specification, 2026-12-15.
2. Its build, 2026-12-15: `Inbox`, which has no TTL and no way to make
   room. Tests: `a_full_inbox_refuses_and_keeps_every_message`,
   `a_full_inbox_refuses_whatever_the_age_of_its_messages`. Its
   adversarial review found the faults above.
3. The simulator's tests, 2026-12-15: all pass; `district-x64-install`
   seed 2 runs to its end, after the fix of a separate fault it found, a
   node closing for a reboot that left its feed's wakeup due.
4. The symptom rules specified and dropped, 2026-12-15; the return worked
   out and dropped, 2026-12-16; the wait for a refuser's heartbeat or
   beat specified, reviewed twice and dropped, 2026-12-16.
5. This package, steps 1 and 2 of the protocol change, 2026-12-16: this
   note, the specification ("Addresses", "Owner", "The ACK", "Bans",
   "Receiving DATA", "Message records", "Bounds", "Sleepy nodes",
   "Delivery queue", "Updates over the mesh"), phone-link "Receiving",
   `core-interface.md`, `bark-fw/README.md`, the manual in three
   languages, roadmap D307. The code on the branch has the inbox's rule
   only. Next: the specification's review.
6. The specification's review, 2026-12-16, corrected: the flag decides
   only what is refused on reception; "takes its place here"; what a
   reset loses said once; when a message is set aside for the delivery
   queue; the install's own message; Home for a stopped mailbox; the
   figures' wording.
7. The build, 2026-12-16 (The code, above). The simulator's results do
   not move: the JSON summaries of `district`, `district-x64-install`,
   `relay-origin`, `ring`, `ring-install`, `sleepy-only` and
   `mesh-spread`, each against the branch before the build, are byte for
   byte the same, as its application confirms each message at once and
   no inbox fills. The node image 600 336 bytes, 288 more, 39 blocks.
   Next: the build's adversarial review, then the boards and a phone.
