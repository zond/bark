# Three rules removed: the own message's hold, the drain before an install, the flush at a first far fix (2026-12-13)

Steps 1 and 2 of a protocol change (`AGENTS.md`, "Changing the
protocol"). `five-special-cases-2026-12-13.md` measured eight rules with
and without; the owner approved removing three of them. For each this
note says what is and what will be, what changes on the air, the phone
link and the stored layouts, what could go wrong and how it will be
shown, and holds the plan. Rules 1 and 3 (roadmap D285, D287) are
specified and built; rule 2 (D286), the drain, was measured in five
forms, the owner chose one, and its plan is its own. The note also
reports on a fourth rule,
the watch of a sleepy node that knows no timing for its anchor, which
stays.

The image version moves with the next release as it always does; what
else counts up is said under each rule (`AGENTS.md`, "Versions before the
first deployment").

## 1. The own message's doubling hold (D285)

| | is | will be |
|---|---|---|
| a node's own application's message, refused, another candidate left | routed round the refuser at once (D115) | the same |
| the same, no other candidate left | waits the k-th ban after silence after its k-th refusal in a row, 1.58 s doubled k − 1 times up to 61 s, or the told wait if longer (spec "Bans", its paragraph on the own message) | waits for the refuser's ban, the wait the refusal told, as a forward does (spec "Next hop", Refusers) |
| the origin's count of refusals in a row | kept, gone round or not, reset when the message is taken or dropped | gone |
| "Choosing what to send", step 2 | a packet that waited for a ban or "a wait of its own (the node's own message, refused)" | a packet that waited for a ban |
| a sleepy node's own message, refused | back to its application with the told wait | the same; "Bans" says so in place of the sentence that the own message "does the same" |

**On the air, the link, the store.** Nothing changes; nothing counts up.

**What could go wrong.** A relay origin alone with a refuser offers again
each time the told wait ends. The told wait for want of room counts the
refused frame, its ACK and every queued frame as many times as its
hand-over may send it (D262), so it is a ban only when the refuser's
bucket lacks no more than one frame; an origin then offers once a ban,
the 9 % of the refuser's channel the hold was kept against (round eight
of `pushback-2026-11-03.md`). That is what any forward refused by the
same node already does, and the refuser chose the wait. Measured: refusals
0 to 5 % more on the corridor, the air per delivered text unchanged.

With several refusers left the origin offers to each once its own told
wait has passed: k refusers, k offers a wait, where the old count of
refusals ran across them on purpose. A forward does the same, and each
refuser chose its wait. Under the old rule the hold acted only where the
refuser was the one way left, so with two refusers both forms offer
alike.

A refuser that has no place in the neighbour table, evicted between the
offer and its ACK, gets no ban, and the message is routed again at once,
perhaps to it. A forward already could be; nothing is added for it.

**How it will be shown.** Tests: an origin alone with its refuser,
refused three times in a row with a one-ban wait, offers one ban after
each refusal; one refused by two neighbours offers to each at its own
ban's end. Simulations: the corridor with its end relays writing to each
other at 1 s and 0.25 s (the measurement's scratch scenarios, kept out of
the repository), seeds 1 to 3, expecting the measured gain; S4 and the
district, where the hold never acts, unchanged to the message.

## 2. The drain before an install (D286)

### What is

A node that has staged an image gathered over the mesh **drains** (spec
"Updates over the mesh", the install, before this change; D170, D181,
D182):

- it refuses every DATA that would give it work, as for want of anything
  else, with a place in the room's line;
- it takes no message from its application;
- its heartbeats carry the leaving flag, and Status's `installing` names
  the version;
- it reboots once its send queue, delivery queue and inbox are empty, no
  ACK that takes a DATA is owed, its mailbox writes nothing and no
  exchange with a phone is half done; or once it has drained for the
  delivery TTL, 600 s; then it waits at most 72 ms for the mailbox and
  30 s for a phone;
- what it holds then is written to its external flash and put back after
  the reboot (D170, D201), its application's message offered again as the
  application's; its neighbour table and records are kept (D180).

`five-special-cases-2026-12-13.md` removed the refusal alone and found
every seed of `district-x64-install` delivering 8 to 13 % more. The first
text of this change then proposed to set the flag for a rotation of the
node's own and reboot whatever it held. Two reviews found faults in it;
this section measures five ways and picks one.

### What the reviews found

Each was checked in the code; all hold.

| found | checked |
|---|---|
| A reset with a hand-over of the node's own under way, or just after it took a DATA whose ACK was lost, makes two copies; the half-done list lacked "a hand-over of its own with a frame out" (at most 3.15 s, spec "Bounds") | `relay/drain.rs` `drained` asks for empty queues and no ACK owed, not for a hand-over in flight. A lost ACK the node cannot know of: its sender tries again, meets silence and routes its copy on |
| Returns coming back during the swap, 51.6 to 59.0 s, fail; a return whose parent is demoted is dropped | spec "Return to parent" |
| A phone's text taken while the node is about to reboot and carried has no sender, so a later "no way" reaches no phone: a false state | phone-link "Given back", before this change: the sender of a kept message is not kept |
| A sleepy node has no slots, so "a rotation of its own" is a relay's | spec "Heartbeat" |
| At the design rate an idle relay reboots within seconds today; the first text flagged every install for 3 to 7.5 minutes | measured below: today's median from staging to reboot is 0 s at the design rate |
| 13 × T is not quite a slot on every channel; "each neighbour hears" overstated | a slot heartbeat may be skipped on a busy channel or lost |
| "Answers: a relay, neither carried nor leaving" stops an installing relay answering bursts | `may_answer` asks `!leaving_air()`. Moot with the chosen way, which sets no flag |
| "Nodes", the forced role: "a relay still leaving" should say "leaving to turn sleepy" | changed |
| The carry's 167 places can be 168 with the application's message kept from an earlier reboot | `bark-node/src/carry.rs` `slots()` chains the own message before the 167 held and takes 167, so one held message is silently not written. The application's message is still carried, so the code step mends it |

### The five ways measured

Scratch switches in the simulator (`BARK_SCRATCH_INSTALL`, a commit marked
scratch, never to be merged):

- **A**, today's drain.
- **A′**, no refusal; its application's message not taken; the flag set;
  a reboot at empty queues or 600 s, as measured before.
- **B**, no refusal, no flag; a reboot at the first look at which no
  hand-over of its own has a frame out and no ACK is owed, then the
  mailbox and a phone as today. It was meant to begin no hand-over from
  the staging; its switch did not hold that (traced below). It still
  took its application's messages.
- **C**, the first text: the flag for 13 × T, then a reboot as for B.
- **D**, taking as at any time; then a stop in taking, as for want of
  room and with the flag, for one hand-over's bound, 4.15 s; then a
  reboot as for B.
- **E**, measured after the choice: B, but from the staging it takes no
  message from its application.
- **S**, measured after the second review: from the staging it begins no
  hand-over and takes no message from its application, and reboots once
  no attempt of its own is on the air or awaiting its ACK and it owes no
  ACK (below); the simulator has no phone or mailbox to wait for.

Scenarios: `district-x64-install` (the district at 64 times the design
rate, every node installing within the hour), seeds 1 to 3;
`district-install`, the district at the design rate with every node
installing within the hour, seeds 1 to 3 (written for this); the ring
with every node installing within 40 minutes, seeds 1 to 10. Sums over
the seeds:

| | A | A′ | B | C | D |
|---|---|---|---|---|---|
| **64 ×, delivered per text sent** | 46.2 % | 49.0 % | 52.3 % | 50.9 % | 51.7 % |
| lost in the network | 1 565 | 1 328 | 1 368 | 1 438 | 1 347 |
| of them returns that failed | 1 333 | 1 062 | 1 075 | 1 147 | 1 080 |
| given back busy / no neighbour / no way | 178 790 / 1 343 / 379 | 113 283 / 1 365 / 396 | 106 731 / 1 431 / 402 | 118 375 / 1 387 / 402 | 115 185 / 1 362 / 374 |
| duplicate deliveries | 418 | 457 | 345 | 407 | 380 |
| returns dropped as their parent rebooted | 27 | 30 | 14 | 15 | 26 |
| hand-overs failed to a node swapping or back < 60 s | 42 805 | 40 584 | 66 250 | 42 470 | 65 316 |
| demotions of such a node | 9 823 | 9 605 | 16 796 | 10 035 | 16 412 |
| wrong hops per delivered text | 5.04 | 4.92 | 4.16 | 4.65 | 4.32 |
| carried across a reboot | 13 390 | 18 917 | 41 432 | 39 212 | 40 486 |
| of them delivered / dropped / in flight at the end | 4 584 / 298 / 8 307 | 8 045 / 403 / 10 249 | 24 181 / 609 / 16 359 | 22 154 / 675 / 16 073 | 23 901 / 625 / 15 619 |
| "seen" answers to a carried message, per message carried | 1.7 | 2.9 | 3.3 | 3.8 | 3.6 |
| the application's carried messages back for no way | 1 | 2 | 8 | 9 | 8 |
| staging to reboot, relays, median / most | 521 / 611 s | 586 / 639 s | 0 / 11 s | 128 / 196 s | 5 / 17 s |
| **design rate, delivered per text sent** | 93.4 % | 93.5 % | 93.5 % | 93.4 % | 93.5 % |
| lost in the network | 64 | 73 | 67 | 72 | 74 |
| duplicate deliveries | 6 | 5 | 3 | 2 | 2 |
| hand-overs failed to a node swapping or back < 60 s | 15 643 | 15 080 | 15 292 | 9 121 | 14 580 |
| demotions of such a node | 4 516 | 4 363 | 4 454 | 2 502 | 4 244 |
| staging to reboot, relays, median / most | 0 / 602 s | 0 / 602 s | 0 / 7 s | 128 / 194 s | 5 / 12 s |
| **ring, delivered per text sent** | 97.0 % | 97.1 % | 96.7 % | 96.7 % | 97.1 % |
| lost in the network | 38 | 17 | 18 | 33 | 28 |
| hand-overs failed to a node swapping or back < 60 s | 1 068 | 943 | 978 | 980 | 983 |
| staging to reboot, relays, median / most | 42 / 600 s | 23 / 276 s | 0 / 2 s | 125 / 179 s | 5 / 14 s |

In the ring the seeds spread from 94.8 to 98.3 % in every way, the
difference being texts still in flight at the run's end; at the design
rate and in the ring the five ways deliver alike.

**Carried messages not delivered.** Under A′, 58 % of the messages carried
in a run were not delivered, yet only 391 to 470 texts a run were lost in
the network. The rest were in flight at the run's end: at 64 times the
design rate 40 % of every text sent is still on its way when the run
ends (p50 latency 15 minutes), and a message carried across a reboot was
taken late, in the hour of installs. Of the carried texts 2 % were
dropped, mostly as returns that failed, the network's commonest loss
under that load.

**Splits.** A lost ACK just before the reset leaves two copies, and a
carried message meets "seen" where its search has been. Duplicate
deliveries, the split that reaches a person, are fewest under B.
"Seen" answers to carried messages rise with the number carried, 3.3 a
message under B against 2.9 under A′; each costs a frame and its answer.

### The choice: B

*The owner chose B on 2026-12-13.* B delivers as much as any way at
every load; it loses no more in the network, has the fewest duplicates
and wrong hops, and reboots within seconds. Over D its edge in
deliveries, 52.3 against 51.7 %, is within the spread between seeds; B
is chosen over D for being the least rule: no refusal, no flag, no
timer, and what it holds is carried.

**What it costs.** Its neighbours are not told. One that hands it a
message during the swap meets silence: two bans and three hand-overs,
14.2 s, then demotes it for up to 390 s or until it answers again (spec
"Bounds"). C's warning avoids 36 to 40 % of those failures and
demotions, about 2 000 failed hand-overs a run at the design rate in the
district of 718 relays, each up to three frames, without a delivery
more, at the cost of holding every install two to three minutes and
passing the node over for that time. D buys nothing over B: its pause in
taking is too short to warn anyone.

### B traced, and S

Two reviews of B's specification found the rule written was not the
rule measured; the second found it had no bound. Traced with the
scratch switch on `main` with rules 1 and 3:

- **B's close held nothing.** It held a new hand-over only while none was
  in flight, but the node puts its next queued message in flight whenever
  its radio is idle (`relay.rs` `schedule`, `relay/forward.rs`
  `prepare`), so its hand-overs went on, one after another, until a look
  found none with a frame out. The relays' longest waits, 12 to 15 s
  under E and 36 s under B, were such runs. The 36 s, at one relay, was
  mostly a busy channel: at most looks it was checking the channel or
  waiting for it to clear. The others were attempts, ACK waits and retry
  waits. None was the bucket.
- **The sleepy nodes' 279 s**, and their 56 and 80 s, were the power:
  each was staged on a battery that did not allow a swap, and rebooted at
  once when it did. The figure "staging to reboot" above counts that
  time; below, the time is counted from the moment a swap may start.
- B took its application's messages after the staging; E does not.

**S**, the rule the owner cleared on 2026-12-13, as a third review put
it in order. From the staging, while its power allows a swap, the node
is about to reboot: it takes no message from its application. It goes
on as any node, hand-overs and all, while an exchange with a phone is
half done, the notification of `installing` among them; that wait is
counted once, from the moment the node is about to reboot, and never
begun again: at most 30 s. Then it is closing: it sends nothing but its
ACKs and the attempt under way, begins no hand-over and no further
attempt of one, places nothing more in its mailbox, and reboots once no
attempt of its own is on the air or awaiting its ACK, it owes no ACK,
and the mailbox's write under way is done, at most 72 ms from the close
(the build's review: a write done and not yet confirmed would place its
message twice after the reboot). A hand-over not finished stays
queued, is carried, and begins again after the reboot with all its
attempts. Everything it holds is carried, its application's message
included, as today. Until it reboots it answers DATA as at any time.

The first text of S had the radio's step first and the waits after; in
the code each DATA received began the waits again, so a phone writing
without pause at a relay receiving steady DATA held the reboot for ever,
with the node taking DATA and handing nothing on. In this order the node
is closed only for the radio's wait.

**The radio's wait** is the attempt in progress: the retune to the
neighbour's channel, 0.39 ms, the channel check, 3.1 ms, the longest
frame, 372.8 ms with the long preamble, with its 2 ms of turns, the
retune home, 0.39 ms, and the ACK timeout, 100 ms; then an ACK owed,
17.0 ms with its 2 ms of turns and two retunes: at most 498.5 ms,
whatever the channel or the bucket. That it begins no attempt is what
makes it a bound: one begun in that time would extend it. From about to
reboot to the reset: at most 30 s + 498.5 ms, each time the power
allows the swap. A copy it offers again
after the reboot to the same neighbour, whose ACK of the last attempt
was lost, is answered as a retransmission ("Receiving DATA", case 3), so
no second copy arises unless the message is routed elsewhere; the
duplicates below count what remains.

S beside E, on `main` with rules 1 and 3, `district-x64-install` and
`district-install` seeds 1 to 3, `ring-install` seed 1, summed:

| | E | S |
|---|---|---|
| **64 ×, delivered per text sent** | 53.1 % | 53.6 % |
| lost in the network | 1 275 | 1 225 |
| duplicate deliveries | 364 | 374 |
| hand-overs failed to a node swapping or back < 60 s | 66 031 | 66 082 |
| returns dropped as their parent rebooted | 20 | 15 |
| may swap to reboot, relays / sleepy nodes, most | 14.8 / 9.6 s | 0.39 / 0.18 s |
| **design rate, delivered per text sent** | 93.3 % | 93.7 % |
| lost in the network | 67 | 68 |
| duplicate deliveries | 3 | 3 |
| hand-overs failed to a node swapping or back < 60 s | 14 914 | 15 803 |
| returns dropped as their parent rebooted | 2 | 9 |
| may swap to reboot, relays / sleepy nodes, most | 4.8 / 2.6 s | 0.34 / 0.40 s |
| **ring, delivered per text sent** | 95.9 % | the same, every figure |

S delivers as E within the spread between seeds, and its reboots stay
within the bound: at most 0.40 s from the moment a swap may start. The
returns dropped at the design rate, 8 of the 9 in one seed, are within
the spread such small counts have; the drop itself is today's (below).

**Mixed images.** While this change spreads, an old node still drains
and sets the leaving flag before its install; a new node reads the flag
as today, so it treats an old draining neighbour as today's nodes do.
A new node sets no flag for an install, and an old node meets its swap
as silence, as it meets any neighbour gone quiet.

**The limit that remains** is today's: phone-link "Given back" says "No
phone is told of a message given back to a guest whose link has ended,
nor of one the node kept across a reboot into a new image, whose sender
it does not keep: that one the node offers again itself, unless it came
back for no way." So a carried application's message that comes back for
no way after the reboot finds no sender, and its phone is not told.
Unchanged here.

**Returns held for a sleepy parent** are dropped at every install (spec
"Return to parent": "one the relay holds when it reboots into a new
image; nobody is told"), so the sleepy origin is told nothing of its
message: a false state, today's. Under S one can be taken and then
dropped only within the radio's wait, 498.5 ms; one held from
before the staging is dropped as today. Not changed here; see "To
decide" in the plan.

### What changes

| | is | will be |
|---|---|---|
| DATA while an image is staged | refused, as for want of anything else | answered as at any time |
| hand-overs while an image is staged | as at any time, through the drain | as at any time through the wait for a phone; then none begun, the attempt in progress ends the wait, a hand-over not finished is carried |
| its application's message | none taken from the staging | the same |
| leaving flag | set from the staging until the reboot | not set |
| `installing` | from the staging until the reboot | the same, now under a second but for the wait for a phone; the reboot waits for its notification |
| it reboots | at empty queues and nothing half done, or at 600 s | after the wait for a phone, counted once, then once no attempt of its own is on the air or awaiting its ACK, it owes no ACK and the mailbox's write under way is done: at most 30 s + 498.5 ms each time the power allows the swap |
| what it holds at the reboot | carried, the application's message among it | the same |

Spec: "Bans" loses "or at a node about to reboot"; "Send queue" loses
"Before a reboot", and Choosing what to send chooses nothing while the
node is closing; "Hand-over", step 6, makes no further attempt then;
"Receiving DATA" says "is not about to reboot into a new image", the
install's term; "Updates over the mesh", the install, is rewritten in
two steps with the radio's wait and the worst case, and loses the
phone's update, which replaces a staged image rather than holding its
reboot back; "Packet formats", bit 4, says the sender is about to turn sleepy;
"Nodes" says so of the relay that sets it; "Delivery queue", its
paragraph on a neighbour that sets the flag, is headed "A neighbour about
to turn sleepy". phone-link: `installing` is "the image version it is
about to install". What the flag's readers do is unchanged.

**On the air.** No format change; bit 4 is no longer set for an install.
**The link.** No characteristic changes, so its version stays. **The
store.** Unchanged, so nothing counts up.

### What could go wrong

- **Silence met.** Measured above: 56 to 73 % more failed hand-overs
  at a node swapping or just back than with C's warning, and no fewer
  deliveries.
- **Returns during the swap** fail at the parent as for any silent
  parent; measured, returns that failed are no more than under A′.
- **More carried.** About 13 800 messages a run at 64 times the design
  rate; at most 167 pages a reboot.
- **A split** only where the message is routed elsewhere after the
  reboot; the same neighbour answers the copy as a retransmission.
  Duplicates measured are as E's.
- **The phone not told.** With no drain, the first step after the
  staging may find nothing in progress and reboot before Status's
  `installing` has been notified, and the app would call the node out of
  reach (D182). The notification not yet sent is an exchange half done,
  so the reboot waits for it; the code must make it so (the plan, step 3).
- **A phone exchange begun while the node closes** is cut by the reset,
  as by any link lost, within 498.5 ms of the close.

### How it will be shown

Tests (`bark-proto`): a node with a staged image answers a DATA it would
have refused, sets no leaving flag, and goes on handing over until it
closes; closing, it begins no hand-over and may reboot at once with its
queues full; not while a DATA of its own is on the air or awaits its
ACK, nor while an ACK is owed; a hand-over it had not finished, and its
application's message, are carried, and the copy offered again to the
same neighbour is answered as a retransmission. `bark-node/src/install.rs`:
the waits counted once. No reboot in the step that first publishes
`installing`: `closed()` is false until the core has taken the close
that step asks for (`bark-proto`). Simulations: the three scenarios above, with S's figures as
the expectation and its bound from the moment a swap may start.

## 3. The flush at a first far fix (D287)

| | is | will be |
|---|---|---|
| a relay that holds mail, at its first far fix | sends each message in its delivery queue once with the long preamble, one attempt, and marks it flushed (spec "Position", "Delivery") | nothing |
| a relay carried on external power, flagged so after 72 s of far fixes | its unmarked messages flushed the same way (`motion.rs` `far` is true while carried) | nothing |
| a relay that turns sleepy | flushes the messages not marked, then hands on what is left | the same: a message is flushed at most once while it is held, so a leave flushes what no earlier leave flushed |
| a leave ended without the turn, by the button or by external power | the marks stay, so a later leave skips those messages | the same |
| the carried slot's flushed mark (D201) | kept across a reboot into a new image | the same |

The mark stays where a leave ends without the turn. Cleared, every leave
of a relay whose power flaps, or under repeated holds of the button,
would flush the whole queue again, up to 15.3 s of long frames bounded
only by the bucket. Kept, nothing waits on it: a flushed message still
goes at its node's beats, or to its node heard as a relay, and is handed
on at the turn.

**What the general rules do with mail held by a relay that moves away.**

- *On battery*, as most relays a person picks up are: after 72 s of far
  fixes it is carried, and a relay on battery that turns carried turns
  sleepy at once (D152). It takes no more mail, owns nothing by position,
  flushes every message it holds that no earlier leave flushed, once,
  listening until each has had its attempt or for a delivery TTL, and
  hands on what is left as forwards from here toward their addresses
  (spec "Sleepy nodes", Turning sleepy). The only change is that the
  flush comes 72 s later, and covers what the far fix's flush would have
  marked.
- *On external power*, in a car or on a power bank: after 72 s it is a
  carried relay. It keeps the mail it holds and takes no new mail, owns
  nothing by position (spec "Nodes", "Sleepy nodes"), and its sleepy nodes
  leave it as they hear its carried heartbeat (spec "Relay choice", An
  anchor that turns carried or sleepy). What it holds goes at a beat of
  its node that it hears, in the window or with the long preamble, or at
  once to its node heard as a relay (spec "Delivery"). Stale after a
  delivery TTL, a message stays, as a carried relay takes no newer one to
  need its place. It is handed on when the relay is unplugged and turns
  sleepy, and is held as any relay holds mail once the relay is fixed
  again, after four hours still. A reset loses it, as a reset loses
  anything held in RAM.
- *A stray far fix*, as from GPS wander indoors (O16), at a fixed relay:
  today a flush of its whole queue, up to 15.3 s of air, with every
  message marked so that a later leave skips it; now nothing.

**On the air.** Fewer frames with the long preamble. **The link, the
store.** Nothing changes; nothing counts up.

**What could go wrong.** Nothing new: with the flush, too, a relay
carried on external power kept its sleepy nodes' mail beyond their reach,
as no flush frame delivered anything in the measured runs (in the
district on power banks, lost in the network 22.0 with the flush and 26.5
without, the seeds' ranges 10 to 34 and 13 to 40).

**A fault that exists today, not made by this change.** A relay carried
on external power, or fixed again at a new place after four hours still,
keeps the mail it held for its old sleepy nodes until it is unplugged, or
until a reset loses it. Its sleepy nodes have anchored elsewhere and beat
on another channel, and nobody owns their old address by that relay's
position any more. A hand-on at the turn to carried, as at a turn to
sleepy, would mend it. It is not proposed now: the measured runs show no
loss that asks for it, and it is a change to the protocol of its own.

**How it will be shown.** Tests: a far fix, and the turn to carried on
external power, send nothing; a relay carried on battery flushes once, at
its leave, and hands on the rest; a leave ended by the button and begun
again does not flush again what the first flushed. Simulations: the
district and the district whose walking relays stay on a power bank (the
measurement's scratch scenario, kept out of the repository), expecting
no difference beyond noise; S4 unchanged where no relay walks.

## The watch of a sleepy node that knows no timing for its anchor

Examined at the owner's question; the specification does not change.

**The rule** (spec "Relay choice", Asleep): a sleepy node that has heard
no heartbeat of its anchor that times its slots counts a miss each
worst-case rotation, 195 s, from when it took the anchor or last listened,
and at the second listens for the anchor a rotation.

**The owner's point**: every relay heartbeat carries its timing or is on
time, so a sleepy node should never be without its anchor's timing. That
is true of what a heartbeat carries, with one exception: a burst's
heartbeats, with the ping flag, carry none (spec "Heartbeat", slots). But
a node learns the timing only by hearing such a heartbeat, and a sleepy
node asleep hears its anchor only in its watches, which need the timing.
In the code (`relay/anchor.rs`) the state is `Expect::Rotation`, set by
`expect_from_entry` whenever the anchor has no neighbour entry or its
entry is not `slotted`. It arises so:

1. **An anchor taken from an entry with no timing, without a listen.**
   A sleepy node's entry for a relay made by a heartbeat of the relay's
   burst, as at its power-on or its button, is not slotted
   (`Neighbours::heard`; a sleepy node does not clear a timing it has on a
   ping). Three ways take a relay with no listen after: a widened watch
   that misses takes the strongest relay heard since the misses began
   (`missed_again`); an anchor that turns carried or sleepy is left for the
   strongest other live relay (`anchor_left`); a relay that turns sleepy
   takes the strongest it knows (`anchor_turned_sleepy`).
2. **A stored anchor after a reboot.** The node has no entry for it and
   listens a rotation at once. A heartbeat that times the slots ends the
   listen with the timing; if it hears only other frames of the anchor, a
   DATA, an ACK or a burst's heartbeat, it keeps the anchor with no entry
   that times it.
3. **A first choice or a listen that took a relay heard only by its
   burst** in a rotation awake, its slot heartbeat on the node's channel
   lost or skipped.
4. **A node with no place keeps a silent anchor unheard** (D276): this uses
   the same count and listen on purpose and stays whatever is decided here.

**How long it lasts.** Until the node hears a heartbeat of the anchor that
is not a burst's (`anchor_timed` then sets a watch). Asleep it hears one
only in the 3.39 s window after its beat, once in about 38 beats at a
130 s rotation, so in practice in the listen the rule begins at the second
rotation: at most 390 s and then the rest of a rotation, 585 s, and less
if a window catches one. Where the anchor is gone, that listen is what
finds it out, and its end takes another relay or leaves the node in
anchorless mode.

**Verdict: keep.** Without the rule the state still arises in each way
above, and it ends only by chance: about 2.4 hours on average with the
anchor there, and never with the anchor gone, the case the measurement did
not meet (none of its scenarios lost an anchor in the node's first minutes
with it). Taking as an anchor only a relay whose slots are known would
remove ways 1 and 3 but not 2 and 4, which need the same count and listen,
so it would add a condition and remove no rule. If the owner wants the
measurement to decide, a trace of the way each such anchor was taken would
say which of 1 to 3 gives S4's 72 to 77 listens a run.

One sentence near the rule is loose: "A node that hears its anchor's
other frames and never the heartbeats that time its slots so keeps it,
and listens a rotation in each 34 minutes" holds for a node with an old
timing, whose watch widens to a listen at the ninth miss; with no timing
at all it listens one rotation in three, as the rule says. To be made
exact in the next polish.

## The plan for rules 1 and 3

3. **Review** of this change to `protocol.md` and the roadmap: done
   2026-12-13 by two agents apart; their corrections are in (the
   sentence in "Bans", the flush's wording, the flushed mark, D71
   marked revised); the code's review then kept the flushed mark as it
   was (rule 3, above).
4. **The code's shape**, as built.
   - Rule 1: `relay/forward.rs` `refused`: the `GoesRound` arm loses the
     own message's branch; `OwnMessage::refusals`, `set_own` and
     `goes_elsewhere`, which only that branch used, go;
     `tables/budget.rs` `hold` stays, now said to be the ban after
     silence (`tables/neighbours.rs`).
   - Rule 3: `relay/delivery.rs` `feed_direct` flushes only while
     `leaving()`; `relay/motion.rs` `far` keeps its use in `relay/gps.rs`;
     the flushed mark and the carry are as they were.
   - Nothing in `core-interface.md`, `bark-fw/README.md` or the app spoke
     of either rule; the simulator's comments on the far fix's flush are
     corrected.
5. **Build**, done 2026-12-13 in one checkout, no version bumped. Tests:
   `routing.rs` `a_relay_origin_holds_its_message_for_a_banned_neighbour`,
   which encoded the doubling, becomes
   `a_relay_origin_alone_with_its_refuser_offers_once_a_told_wait`, each
   offer within a second after the wait told, and fails on the old code;
   `relay/tests.rs` `the_application_s_refused_message_alone_waits_for_the_refuser`
   refuses three times in a row and fails on the old code too;
   `the_application_s_message_refused_by_two_waits_for_each_ban_alone` is
   new. `carried.rs` `the_first_far_fix_flushes_the_delivery_queue_once`
   becomes `a_far_fix_and_the_turn_to_carried_on_external_power_flush_nothing`;
   `power.rs` gains `a_second_leave_does_not_flush_again`, and
   `a_relay_unplugged_that_turns_carried_turns_sleepy_at_once` asserts
   exactly one flush, the leave's. The firmware image is 336 bytes smaller,
   596 384 bytes; its static RAM is unchanged. Still to do: review, then
   an adversarial review.
6. **Measured**, `main` against the build, the same seeds:

   | | before | after |
   |---|---|---|
   | `review-s4-small`, seeds 1 / 2: delivered | 2 527 / 2 526 | the same, every figure |
   | district, seeds 1–4: delivered | 444 / 470 / 448 / 450 | 441 / 468 / 452 / 447 |
   | district: lost in the network | 2 / 2 / 4 / 1 | 2 / 0 / 5 / 0 |
   | corridor, ends every 1 s, seeds 1–3: delivered | 2 231 / 2 211 / 2 235 | 2 273 / 2 295 / 2 268 |
   | the same: p50, s | 5.4 / 6.7 / 5.9 | 5.0 / 4.8 / 5.3 |
   | corridor, ends every 0.25 s: delivered | 2 133 / 2 181 / 2 214 | 2 162 / 2 189 / 2 224 |
   | district on power banks, seeds 1–12: delivered | 16 215 | 16 226 |
   | the same: lost in the network, mean [range] | 22.2 [10..34] | 23.8 [13..47] |

   The build with the flushed mark kept gives the same figures in every
   run. The corridor reproduces the measurement of rule 1 to the text. The
   power-bank losses rose in seeds 1 to 4 and fell in four of seeds 5 to
   12: noise, with deliveries the same. No flush delivered a message held
   at a first far fix in any run, before or after. The corridor
   scenarios stay out of the repository: the routing test above now
   holds what they showed. Then, when a car is to hand, a relay on a
   power bank driven away from its sleepy nodes.

## The plan for rule 2

1. **Chosen.** The owner chose B on 2026-12-13, and cleared S, the
   simpler form of it with a stated bound, the same day. **To decide**,
   each apart from this change and with a measurement first:
   - **Returns held for a sleepy parent across the reboot.** The reboot
     drops them, as today, and the sleepy origin is told nothing (counts
     above). Under S a return can be taken and then dropped only within
     the radio's wait, 498.5 ms; one held from before the
     staging is dropped as today. Carrying them would take, in
     `bark-node/src/carry.rs`, a bit of the AT byte, free in bits 5 to 7,
     marking a delivery slot as a return, with its parent's ID in the
     slot's NODE field, which a delivery not waiting for a neighbour
     leaves unused; `relay/reboot.rs` `held` would stop filtering
     `returns()`, and `put_back` would queue it for its parent. It shares
     the 167 places, and the carry's stored layout counts up.
   - **The leaving flag for the turn to sleepy alone** (D181, D186):
     whether passing over a relay about to turn sleepy, and the wait for
     one where a message may end, earn their rules now that installs never
     set the flag.
   - **A leaving relay as an anchor** (D284): whether a sleepy node should
     still take a relay about to turn sleepy as its anchor, now that no
     hearer mistakes an install for it.
   - **Power at the threshold.** `BatteryLevels::swap_allowed` has no
     hysteresis: on battery a reading that wanders across the low level
     clears and sets `installing` and begins the wait for a phone again
     at each crossing, while the role's turn to sleepy has its 20 to 30 %
     gap. How often it happens, and whether the swap should take the
     role's gap, to be measured on a board on battery first.
2. **Review** of this change to `protocol.md`, `phone-link.md` and the
   roadmap by agents apart, set to break it.
3. **The code's shape**, as built.
   - `bark-proto`:
     - `event.rs`: `UpdateStore::Drain(bool)` becomes
       `UpdateStore::Reboot(Reboot)`, the step the driver has reached:
       `Off`, `Soon` (about to reboot, waiting for the mailbox and a
       phone) or `Closing`; `Refused::Draining` goes.
     - `relay/forward.rs`: `verdict` refuses nothing for an install;
       `accepts_send` and `send_ready_at` take nothing from the
       application from `Soon` on; `Forwarding.drain_from` becomes the
       step told. `relay.rs` `job_held`: closing, no hand-over goes but
       the attempt on the radio or awaiting its ACK; the entry in flight
       keeps its state, so power that opens the node again resumes it.
     - `relay/drain.rs` becomes `relay/reboot.rs`: `reboot()` and
       `closed()`, closing with no attempt of its own on the radio or
       awaiting its ACK (`attempting()`) and no ACK owed
       (`Replies::pending`); `drain`, `draining`, `drained` and
       `drain_from` go, and with them `Replies::taking`.
     - `relay/heartbeat.rs`: `may_answer` and the heartbeat's flag read
       `leaving()`; `leaving_air` goes.
     - Tests: `tests/drain.rs` becomes `tests/reboot.rs`: a relay under
       load hands over while about to reboot, takes nothing from its
       application, closes within the radio's wait with its queues full,
       and loses nothing; a message for a dark node is put back; no
       neighbour hears an installing relay leaving; a hand-over left off
       whose ACK was lost is answered as a retransmission after the
       reboot, one copy; power that stops allowing the swap resumes the
       retry; the hand-over left off has its full attempts after the
       reboot. `relay/tests.rs`: each state of the entry in flight, and
       an owed ACK, against `closed()`; the heartbeat's flag and the
       answer to a ping at each step.
   - `bark-node/src/install.rs`: `Seen` holds the links, the mailbox's
     writes, the power and `closed()`; `Install::plan` counts the waits
     once from the first step the power allows the swap, latches the
     close, and reboots once the core has closed; power that stops
     allowing the swap opens the node and the next time counts afresh.
     `phone_update` goes: a phone's update is refused while an image
     gathered is staged (`update/phone.rs`, `begin`). `installing` is a
     function of the staging and the power alone. Its tests: the waits
     counted once under a phone that keeps an exchange half done and an
     ACK owed at each step, the close latched, the power.
   - `bark-node/src/carry.rs`: `slots()` takes 167 held messages besides
     the application's own, `SLOTS` 168; the carried region's 11 sectors
     hold 176, so no stored layout changes.
   - `bark-fw`: `node.rs` `publish` publishes the status first, with
     `installing` from the staging and the power, so that its
     notification is under way, `Links::MidWay` (`ble::doing`, `NOTIFY`),
     when `seen()` looks at the links: the notification first needs no
     state of its own. `update/mesh.rs` `ask_reboot` and its three log
     lines; `update.rs` no longer exports `holds_slot`.
   - `bark-link/src/lib.rs`, `bark-fw/logic/src/link.rs`, `ble.rs`: the
     words.
   - `bark-sim`: `install.rs` drives `bark_node::install` as the firmware
     does, with no phone and no mailbox write to wait for; its report
     gives the most from a close to the reboot against the radio's wait,
     498.5 ms (`RADIO_WAIT`), and drops the bound and the refusals for
     draining; `metrics.rs` `refused.draining` goes;
     `tests/scenarios.rs` asserts each reboot within the radio's wait of
     its close, and `district-install.toml` and `ring-install.toml` are
     their baselines with the installs. A test checks that the
     application's message carried and given back for no way is still
     counted.
   - `bark-app`: `installs.dart` `draining` becomes `aboutToInstall`; the
     help says the node restarts shortly, for about a minute, in
     English, Swedish and Ukrainian; tests and `README.md`.
   - `bark-fw/bench/d286-install-phone.toml`: A gathers C's image and
     reboots while it carries texts between B and C, which do not hear
     each other, with a phone linked to A; written, not yet run.
4. **Build**, done 2026-12-13 in one checkout, no version bumped and no
   stored layout changed. The firmware image is 112 bytes smaller than
   `main`'s, 596 232 bytes; its static RAM is unchanged. Still to do:
   review, then an adversarial review.
5. **Measured**, `main` against the build, the same seeds; sums over
   seeds 1 to 3, the ring seed 1. `review-s4-small` seed 1, which
   installs nothing, gives the same figures to the line.

   | | `main` | the build |
   |---|---|---|
   | district at the design rate: originated, delivered | 7 143, 6 653 (93.1 %) | 7 146, 6 655 (93.1 %) |
   | the same: lost in the network, duplicates | 98, 3 | 87, 2 |
   | the same: staging to reboot, most, relays / sleepy nodes | 601.8 s / 645.9 s | 0.2 s / 278.8 s |
   | the same: messages kept across a reboot | 273 | 460 |
   | district-x64: originated, delivered | 152 868, 70 950 (46.4 %) | 165 409, 84 305 (51.0 %) |
   | the same: lost in the network, duplicates | 1 823, 430 | 1 549, 400 |
   | the same: staging to reboot, most, relays / sleepy nodes | 625.5 s / 657.0 s | 0.3 s / 278.8 s |
   | the same: messages kept across a reboot, of them dropped later | 13 550, 284 | 52 743, 768 |
   | ring: originated, delivered | 7 060, 6 898 | 7 642, 7 325 |
   | the same: lost in the network, given back | 3, 2 556 | 3, 2 480 |
   | the same: staging to reboot, most, relays | 216.0 s | 0.0 s |

   "Lost in the network" is the summary's sum by cause, as in the tables
   above; "given back" counts every give-back to the application, busy
   among them. The most from a close to the reboot was 338.8 ms, within the radio's
   wait. A sleepy node's longer time from its staging is its power: the
   swap waits for a battery above the low level, and the waits count
   from when it allows one. A node no longer refuses its application for
   minutes, so more messages enter, and more are delivered at every
   rate. Kept messages dropped later were dropped for the network's own
   causes, as any message is: failed returns, the wrong-hop cap, stale
   in a delivery queue, no route; none at the reboot itself but a
   return held for a sleepy parent, as before. The simulator has
   no phone and no mailbox, so the waits for them, and the
   `installing` notification, are shown by `bark-node`'s tests and are
   for the bench: `bark-fw/bench/d286-install-phone.toml`, with the
   roadmap's row "An install with phones linked".
