# A slot heartbeat checks until its lateness (2026-12-13)

Roadmap D291. The owner cleared in principle on 2026-12-13 that a relay whose
channel is busy at its slot sends the slot heartbeat late, telling its timing,
instead of giving it up ("To decide", item 1, in `docs/reboot-anchor-2026-12-13.md`,
which holds the measurement and the traced seed this answers). This note holds the
change (steps 1 and 2 of "Changing the protocol"), the two bounds compared, and the
plan for the rest.

## Why

A relay gives up 0.1 to 2 % of its slot heartbeats to listen-before-talk, in runs
of one or two slots a rotation apart, up to 9 to 12 in an overloaded district
(the table in the note above). Every hearer then waits a rotation more for the
relay: a sleepy node misses its watch, a neighbour's entry ages towards its end,
and a node that listens for its anchor after a reboot may end its listen
anchorless. In the traced seed, 281 of 400 listens did, as the anchor's
heartbeats on the one channel all its nodes share were given up.

## How late at most

Two bounds were open, each derived from something already there:

- **the lateness**, 872.8 ms after the slot: how long every hearer waits for a
  slot heartbeat, a relay's window and a sleepy node's watch ("Heartbeat", "A
  heartbeat due and not heard"; "Relay choice"). Three checks a random 0–200 ms
  apart already fall within it, but use only part of it: a channel busy at three
  instants is often clear in the gaps between them.
- **the next slot**, T after this one, 5 to 15 s: each slot has at most one
  heartbeat, and the next is on the next channel.

Measured in a scratch build (below), checking on until the lateness removes nearly
every give-up the longer bound removes: 0.00 to 0.01 % of slot heartbeats are
still given up, against 0.1 to 0.6 % now. Only `district-x64`, overloaded and
delivering half its messages, keeps 0.43 % at home where the longer bound keeps
none, against 1.45 % now. The longer bound then buys little and costs much: a heartbeat held past the lateness reaches no watch, so
hearers would need a second bound; other heartbeats waiting behind it for up to
15 s would break the burst's and the channel move's bounds unless they went
first; and the listen after a reboot, the radio's reset and the promotion of an
answer to the slot heartbeat would each need their argument restated. The
lateness is the bound.

## The change

Each item: how it is, and how it will be.

1. **A slot heartbeat whose checks are busy.** Is: up to three checks a random
   0–200 ms apart; if every one is busy, the heartbeat is skipped and not sent
   later. Will be: a relay's slot heartbeat checks again a random 0–200 ms after
   each busy check until one is clear, and is skipped only once it could no
   longer start within the lateness after its slot. Its timing, one byte up to
   1 524 ms, tells how late it is, as a late slot heartbeat's does now. A
   relay's other heartbeats (an answer, one at a change, a burst's, a channel
   move's), a sleepy node's beats, a status ask and an image's pieces keep three
   checks: none is waited for at a slot, and the bounds of the burst, the move
   and the pieces are reckoned from three.
2. **How late at most.** Unchanged: the lateness, 872.8 ms, and its derivation (a
   full long-preamble frame, the ACK timeout and two backoffs; a check held for
   a reception waits at most that frame). A check held past it skips the
   heartbeat.
3. **Meanwhile.** Unchanged: between checks the relay's hand-overs, replies and
   pieces may go, and its other heartbeats wait for the slot heartbeat to go or
   be skipped, at most the lateness, as now.
4. **Another heartbeat that becomes the slot heartbeat.** Unchanged: one that
   starts on the slot's channel within the lateness after the slot, before the
   slot heartbeat has gone or been skipped.
5. **Hearers.** Unchanged: a relay's window for a neighbour's heartbeat and a
   sleepy node's watch end the lateness, the drift and an airtime after the slot,
   and a slot heartbeat now goes within them more often.
6. **The listen after a reboot** (D289). Unchanged: its argument already counts
   the lateness.
7. **A run of update pieces after the slot heartbeat.** Unchanged: it follows a
   slot heartbeat on time only, and a sleepy gatherer listens after one on time
   only. A slot heartbeat sent late carries its section and no run follows, as
   now; the slot it was skipped in had none.
8. **The delivery queue.** Unchanged: its sends are timed to a sleepy node's
   beats, which have no slots.
9. **A heartbeat skipped.** One that could not start within the lateness is
   skipped and counted as now. The driver resets a radio that skips a slot
   heartbeat on every channel with no clear check between: is "39 busy checks in
   a row", will be 13 slot heartbeats skipped in a row, as a slot heartbeat may
   now make more than three checks.
10. **Bucket and airtime.** None added: one heartbeat a slot as before. One sent
    late is 14 bytes, 15.68 ms, against 14.4 ms on time, paid as any slot
    heartbeat; the reply reserve already counts a heartbeat with its timing. In
    `district-x64`, the worst measured, the heartbeats now given up would cost
    168 s of 277 526 s of air, 0.06 %.
11. **Collisions.** Slot heartbeats waiting on one channel bunch at the end of a
    frame there. Each checks a random 0–200 ms after its last busy check, so
    their checks after the frame spread over 200 ms; two collide only if one
    checks within 4.7 ms (the check and the turn to transmit) of the other's
    start, about 2 × 4.7 / 200 = 5 % for two, as for any two sends that wait for
    the same frame. The backoff is the jitter; nothing is added.

## The specification's change

"Heartbeat": the procedure (item 1) and a radio that reads every channel busy
(item 9). Nothing else in it, in "Relay choice", "Channel moves" or "Updates over
the mesh" changes. Roadmap D291, and a pointer from D289's note.

## The plan

Step 3 on: the owner has the specification's change reviewed before any code.
The code it reaches, for the plan of step 4: `relay/heartbeat.rs`
(`heartbeat_check`: a relay's slot heartbeat checks again until the lateness
after its slot, and a check that clears too late skips it), `mac::check_again`,
the driver's `BusyRun` in `bark-driver/src/lib.rs` (count skips, not checks), and
the simulator, which should also count slot heartbeats sent after a fourth check
or later and how late they went.

## Measured in a scratch build

Not committed. Two scratch builds on the D288 mends: "held" checks a relay's slot
heartbeat on until its next slot; "to the lateness" until the lateness after its
slot, without the skip of a check that clears too late. Four seeds of each mass
reboot, two of `review-s4-small` and `district`, one of `district-x64`; "now" is
the branch. Each cell: now / held / to the lateness.

| scenario | delivered % | slot heartbeats given up, home / other % | watches missed after a give-up | anchor watches missed | listens after a reboot ended anchorless | sleepy radio mA |
|---|---|---|---|---|---|---|
| own reboot | 93.91 / 93.83 / 93.67 | 0.11, 0.50 / 0, 0 / 0, 0.002 | 167 / 0 / 0 | 9 159 / 9 061 / 9 028 | 7 / 8 / 8 | 0.361 / 0.357 / 0.356 |
| person's reboot | 93.70 / 93.77 / 93.78 | 0.08, 0.49 / 0, 0 / 0, 0.013 | 54 / 0 / 0 | 9 137 / 9 012 / 9 009 | 9 / 8 / 8 | 0.357 / 0.353 / 0.356 |
| relay with | 93.25 / 93.44 / 93.35 | 0.08, 0.56 / 0, 0 / 0, 0.007 | 66 / 0 / 0 | 9 261 / 9 266 / 9 264 | 7 / 8 / 7 | 0.361 / 0.356 / 0.356 |
| relay after | 93.41 / 93.72 / 93.55 | 0.19, 0.52 / 0, 0 / 0, 0.002 | 284 / 0 / 0 | 9 983 / 9 536 / 9 649 | 8 / 7 / 7 | 0.361 / 0.355 / 0.355 |
| `review-s4-small` | 96.21 / 96.23 / 96.43 | 0.07, 0.24 / 0, 0 / 0.004, 0.002 | 229 / 0 / 18 | 15 032 / 14 792 / 14 778 | — | 0.404 / 0.404 / 0.402 |
| `district` | 93.35 / 93.19 / 93.19 | 0.02, 0.06 / 0, 0 / 0, 0 | 8 / 0 / 0 | 1 202 / 1 210 / 1 210 | — | 0.306 / 0.307 / 0.307 |
| `district-x64` | 49.49 / 50.38 / 48.71 | 1.45, 1.78 / 0, 0.004 / 0.43, 0.46 | 2 526 / 0 / 938 | 8 860 / 7 226 / 7 405 | — | 0.536 / 0.502 / 0.518 |

The mass reboots are those of D289's note, "To decide", 3; "relay with" is the
traced seed's scenario, whose seed 3 no longer collapses on the branch (7
anchorless listens on average). Given up on a channel is now near zero with
either bound but in `district-x64`, where the lateness leaves a third of it and
its watches missed fall 16 % against 18 % with the longer bound. Elsewhere watches missed fall by 1 to 5 %, the share that followed a
give-up. Delivery moves within the seeds' spread. In `review-s4-small` refusals
rose with both builds, 44 to 107 and 149, with a spread across seeds of ±19 to
±115, and the 90th percentile of latency from 80 to 100 s; two seeds do not
settle it, and step 6 runs more.
