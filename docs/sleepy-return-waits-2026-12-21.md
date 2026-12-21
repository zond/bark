# A return to a sleepy parent not yet heard waits (2026-12-21)

A change to the protocol, made in the order of `AGENTS.md`, "Changing
the protocol". This note holds the plan and is written on as each step
is done. The owner asked for it on 2026-12-21; the specification's text
goes to the owner before any code is written.

## What goes wrong

A relay that takes a sleepy node's own message and finds no way on
returns it to that node in the node's window, which it knows from the
node's beat (spec "Return to parent", a sleepy parent). A relay that
has not heard the node beat has no entry for it in its heard table, and
drops the return at once; nobody is told. The node's person never
learns that the message found no way.

Seen on the bench, 2026-12-21, `bench/d246-wake.toml`, boards a89b
(relay A) and f308 (sleepy S). S booted with a stored anchor that was
switched off. It listened for that anchor in vain, burst, and handed its
text, addressed to a place where nobody stands, to A, the relay that
answered the burst (spec "A sleepy node's own message", the anchor as a
last resort):

| time on A's clock | |
|---|---|
| 313.309 s | A takes the text, has no other neighbour, and drops it: `Dropped { reason: ReturnUnheard }` |
| 397.977 s | A's heard table has S: its first beat heard, 84.7 s later |

The text was lost and S's application was told nothing. Had A kept the
return for 85 s it would have gone in S's window, and S would have
given it back to its application, no way.

How often: the case needs a sleepy node that sends its own message to
a relay before that relay has heard it beat, and a message with no way
on from there. A message that has a way on is not touched by this. The
city simulation's count of `ReturnUnheard` is taken in step 6, before
and after.

## The change

One rule changes: what puts a sleepy node in a relay's heard table.

| | how it is | how it will be |
|---|---|---|
| entering the heard table | a beat heard | a beat heard, or the node's own message taken: a DATA addressed to this node with count 0, which only a sleepy node sends |
| an entry made by an own message | none is made; the DATA only renews an entry there already | the node's home channel from the DATA's `aux`; not listening, until its next beat; kept two beat periods after the last frame, as any entry |
| a return to a sleepy parent the relay has not heard beat | dropped at once, nobody told | held in the delivery queue as any return to a sleepy parent, and sent in the window after the node's next beat |
| if no beat comes | | dropped when the node leaves the heard table, 600 s after its DATA, nobody told: the rule a held return has today |
| a notice for such a node's own message | ends there, as the return does | held likewise |

A second change, asked for by the owner on 2026-12-21 and decided by
the measurement of step 6:

| | how it is | how it will be |
|---|---|---|
| a return or a notice held for a sleepy parent, outside the node's window | waits for the node's next beat; the long preamble only in the flush of a relay turning sleepy | goes at once with the long preamble while the relay spares the long frame, as a message for that node does (roadmap D112), the node's oldest first; else in the window |

Why: a return held "as a message for that node" was then kept from the
one way such a message goes between beats, with no measurement behind
the exception. The person's app shows the message as sent until the
return comes, up to a beat period, 300 s. The long frame goes only on
airtime the relay has spare. What it costs, the relays' airtime and a
sleepy node's current, is measured before and after; if it is not
small, the exception stays and this row is struck.

Nothing on the air changes: no packet, field or timer is added, and no
version is raised. The air format stays 2.

Why this way: the relay already keeps a return for a sleepy parent, by
the heard table; what it lacked was the entry, and the node's own DATA
says all an entry needs but when the node listens, which the next beat
gives. So the special case, a parent heard by its DATA but not its
beat, goes away, and no new state or wait is added.

What it does not mend: a node that goes on to beat where this relay
does not hear it. The return is then dropped after 600 s as now. The
loss is bounded and no worse than today.

## What else an entry does, to be checked in step 2 and step 4

An entry made earlier than today must do no harm where the table is
read:

- **Delivery.** The relay becomes the node's holder at the node's own
  message, not at its next beat. A message for the node that waits
  here then goes as any does for a node heard outside its window: at
  once with the long preamble, while the relay spares the long frame
  (spec "Delivery"). Before, it waited for the beat. The node is in
  duty-cycled receive on the channel its DATA named, so the frame can
  reach it; one unanswered marks it out of reach until it beats, as
  now. With the second change a return and a notice go the same way.
- **The table when full.** A newcomer takes the oldest entry's place.
  An own message taken makes a newcomer where a beat did before; the
  node's next beat would have taken the place anyway, at most a beat
  period later, when it beats on this relay's channel. A node that
  sent through a relay it does not beat to, one that answered its
  burst, holds a place there for 600 s that a heard node may lose,
  with a return or notice held for it: rare, and the table is sized
  for every node in reach. Only a DATA addressed to this node with count 0 makes
  an entry, so the DATA of relays overheard fills nothing.
- **Status and asks.** The count of heard nodes shown to a phone
  rises by the node 85 s sooner. The answer to a sleepy node's ask
  reads the entry's home channel, which the DATA gives.
- **The long preamble to a heard node** (`forward.rs`, the flush of a
  relay turning sleepy) reads whether a delivery was missed; a new
  entry has missed none.

## The specification's sections the change reaches

"Heard table" (entering, each entry); "Return to parent", a sleepy
parent; "Delivery queue" (the dropped row, by reference); "Delivery"
(until when a node listens); "A sleepy node's own message" (the last
resort); "Notices" (a notice held for a sleepy parent); "Packet
sender" (`aux` of a DATA). Each is read whole before the text changes.

## Steps

1. This list. Done 2026-12-21.
2. The specification's text, read by the owner before step 4. Written
   2026-12-21 on the branch `sleepy-return-waits`: "Heard table"
   (entering, each entry), "Return to parent" (a sleepy parent),
   "Delivery" (the holder), "Notices" (two mentions), and roadmap D322.
3. Two reviewers on the text, apart: one to break it, one to edit it.
   Done 2026-12-21. Neither found a message lost, sent twice or held
   for ever. Corrected from them: the text no longer says the return
   waits for the first beat, which the second change made false; a
   carried relay has a heard table; the holder is whoever holds
   anything for a node in its heard table; a window is also opened by
   a message taken; a return whose node is not in the table is dropped
   as before; "Hop count" says who sends 1. Found for the measurement:
   the second change moves notices more than returns, since every text
   a person writes asks for one and its arrived notice is held at the
   sender's relay: 255 ms with the long preamble against 22 ms in the
   window, and 3.15 s of listening at the node for each. Step 6 counts
   returns and notices apart, and may keep one and not the other.
   Found for step 4: the entry is made where the DATA is taken, not
   where any DATA heard renews one, and not listening. Found in the
   code as it stands, apart from this change: a return held across an
   install's reboot has no entry in the heard table, which the reboot
   empties, and nothing drops it until some node beats; and the room
   for the long frame is checked for the frame's own length where the
   specification says a full one.
4. The code. Done 2026-12-21, in three commits so that each could be
   measured apart: the entry (`Heard::own_taken`, made in `act_on`
   where a DATA with count 0 is taken as work), returns outside the
   window, notices outside the window (`delivery.rs`, `try_deliver`).
5. Read by me; its tests in `relay/tests/sleepy_return.rs` and
   `relay/tests/notices.rs`.
6. The city simulation, `s4-capacity`, seeds 1 and 2, before and with
   all three: the figures are in the roadmap's row D322. Both changes
   stay. Left: the two boards (`bench/d246-wake.toml`) and a phone, in
   the release's bench round; and to trace why some 100 returns a run
   are still dropped for a node not in the table.
