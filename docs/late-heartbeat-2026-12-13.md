# A slot heartbeat checks until its lateness (2026-12-13)

Roadmap D291. The owner cleared in principle on 2026-12-13 that a relay whose
channel is busy at its slot sends the slot heartbeat late, telling its timing,
instead of giving it up ("To decide", item 1, in `docs/reboot-anchor-2026-12-13.md`,
which holds the measurement and the traced seed this answers). This note holds the
change (steps 1 and 2 of "Changing the protocol"), the review's corrections, the
bounds compared, and the plan for the code.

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

The lateness is the bound. A heartbeat held past it reaches no watch, so hearers
would need a second bound; other heartbeats waiting behind it for up to 15 s would
break the burst's and the channel move's bounds; and the listen after a reboot, the
radio's reset and the promotion of an answer to the slot heartbeat would each need
their argument restated. Measured (below), the lateness removes nearly every
give-up the longer bound removes.

## The change

Each item: how it is, and how it will be.

1. **One deadline, whatever the cause.** Is: a slot heartbeat makes up to three
   checks a random 0–200 ms apart and is skipped if every one is busy; but held by
   the bucket it waits without bound, and is still sent as the slot's heartbeat
   however late (`heartbeat_plan` takes a `Beat::Slot` as its slot's at any start
   after it): in `review-s4-small`, one a run went past the lateness. Will be: a
   relay's slot heartbeat that cannot start within the lateness after its slot,
   for a busy channel, the bucket or the relay's own sends, is skipped and not
   sent later; until then it checks again a random 0–200 ms after each busy check.
   A check that clears too late to start in time skips it too. Sent late, its
   timing, one byte up to 1 524 ms, tells how late, as now.
2. **The lateness.** Its figure and derivation are unchanged: an attempt of the
   node's own under way at the slot, a full long-preamble frame, 372.8 ms, and the
   ACK timeout, 100 ms, and two backoffs of 200 ms between three checks; a check
   held for a reception waits at most that frame. Hearers wait this long for a
   slot heartbeat, which now checks on through it.
3. **Other heartbeats meanwhile.** Is: the beacon serves one heartbeat at a time,
   so an answer, a tell or a heartbeat at a change waits behind the slot heartbeat
   until it goes or is skipped. Will be: another heartbeat due goes between the
   slot heartbeat's checks, and the slot heartbeat checks again after it. One that
   goes on the slot's channel within the lateness is the slot heartbeat, as now
   (item 5). Ping answers sent past the lateness after they were due: 0 in every
   run, before and after, so none fell past the burst's run.
4. **Hand-overs meanwhile.** Unchanged: between checks the relay may begin a
   hand-over, whose frame and ACK hold its radio up to 472.8 ms; if that leaves
   the slot heartbeat no time to start within the lateness, it is skipped
   (item 1). The review asked that no hand-over begin from the slot until the slot
   heartbeat goes or is skipped. Measured (below), no slot heartbeat was skipped
   for the relay's own sends in any run, with the hold or without it; the
   messages' median latency was the same with and without, 2.36 and 2.37 s in
   `review-s4-small`; and the overloaded district delivered 1.95 points less with
   the hold, within its four seeds' spread of 1.26. The hold buys nothing measured
   and is not taken.
5. **Another heartbeat that becomes the slot heartbeat.** Unchanged: one that
   starts on the slot's channel within the lateness after the slot, before the
   slot heartbeat has gone or been skipped. It keeps three checks: it is an
   answer or a tell first, whose own bounds are reckoned from three.
6. **A relay's other heartbeats, a sleepy node's beats, a status ask and an
   image's pieces** keep three checks: none is waited for at a slot, and the
   bounds of the burst, the move and the pieces are reckoned from three.
7. **Hearers.** Unchanged: a relay's window for a neighbour's heartbeat and a
   sleepy node's watch end the lateness, the drift and an airtime after the slot,
   and a slot heartbeat now goes within them more often.
8. **The listen after a reboot** (D289) and **a run of update pieces after the
   slot heartbeat.** Unchanged: the listen's argument already counts the
   lateness; a run follows a slot heartbeat on time only, and one sent late
   carries its section and no run follows, as now.
9. **The radio's reset.** Is: a slot heartbeat skipped on every channel with no
   clear check between, 39 busy checks in a row (D192). Will be: a slot heartbeat
   skipped for a busy channel on every channel with no clear check between; a
   skip for the bucket or the relay's own sends does not count. A receiver that
   reads every channel busy is reset 13 slots after its fault, 13 × T and the
   lateness, at most 195.9 s, as before. D192's reckoning, restated: a skip for a
   busy channel follows every check its slot had time for, at most 203.1 ms
   apart within 868 ms: five or more, and at least three where a reception held
   the first for its frame, 372.8 ms. Thirteen such skips are 39 busy checks or
   more, which a working radio reads by chance, at the 35 % a channel carries at
   most, at most 0.35³⁹ of the time, about 2 × 10⁻¹⁸, the figure D192 gave. Only
   where an attempt of the relay's own also held the first check, at most 472.8
   ms, may a slot have one check, and 13 slots each so held are not a chance
   reading. D291 does not revise D192: its reckoning holds with these figures.
10. **Bucket and airtime.** None added: one heartbeat a slot as before. One sent
    late is 14 bytes, 15.68 ms, against 14.4 ms on time, paid as any slot
    heartbeat; the reply reserve already counts a heartbeat with its timing.
11. **Collisions.** Slot heartbeats waiting on one channel bunch at the end of a
    frame there. Each checks a random 0–200 ms after its last busy check, so a
    later check of each falls at a random point of a renewal process with gaps of
    0–200 ms and the check's 3.1 ms; two collide when the second checks within
    3.7 to 4.7 ms of the first, the check and the turn to transmit. By that model,
    two waiting collide 4.9 to 6.1 % of the time, five 15 to 19 %, ten 30 to 36 %:
    the same as any sends that wait for one frame, and the backoff is the jitter.
    A late heartbeat can also hit the ACK of the hand-over whose frame held the
    channel. Counted (below): neither the relay heartbeats lost to collision nor
    the ACKs lost to a heartbeat moved beyond the seeds' spread.

## The specification's change

"Heartbeat": the lateness row (item 2), the slots (items 1 and 3), and a radio
that reads every channel busy (item 9). The procedure is as before D291. Nothing in
"Relay choice", "Channel moves" or "Updates over the mesh" changes. Roadmap D291.

## Measured in scratch builds

Not committed. Scratch builds on the branch before D288's second review: "now";
"rule", items 1 and 3 as above; "rule and hold", with the hand-overs held as item 4
weighed; "held", checking on until the next slot, with no deadline. Eight seeds of
`review-s4-small` and of "relay with", the traced scenario; four of `district-x64`
and of the other three mass reboots of D289's note. Each cell: now / rule / rule and
hold / held.

| scenario | delivered % | given up, home % | given up, other channels % | sent past the lateness | anchor watches missed |
|---|---|---|---|---|---|
| own reboot | 93.91 / 93.60 / 93.58 / 93.83 | 0.108 / 0 / 0.053 / 0 | 0.499 / 0.007 / 0.009 / 0 | 0 / 0 / 0 / 1 | 9 159 / 9 003 / 9 128 / 9 061 |
| person's reboot | 93.70 / 93.53 / 93.56 / 93.77 | 0.082 / 0 / 0 / 0 | 0.492 / 0.002 / 0.009 / 0 | 0 / 0 / 0 / 0 | 9 137 / 8 992 / 9 058 / 9 012 |
| relay with | 93.29 / 93.39 / 93.56 / 93.52 | 0.155 / 0.027 / 0.026 / 0 | 0.669 / 0.007 / 0.006 / 0 | 0 / 0 / 0 / 2 | 9 912 / 9 713 / 9 734 / 9 662 |
| relay after | 93.41 / 93.35 / 93.20 / 93.72 | 0.189 / 0 / 0 / 0 | 0.524 / 0.009 / 0.002 / 0 | 0 / 0 / 0 / 0 | 9 983 / 9 844 / 10 100 / 9 536 |
| `review-s4-small` | 96.06 / 96.11 / 96.16 / 96.15 | 0.068 / 0.003 / 0.001 / 0 | 0.218 / 0.005 / 0.004 / 0 | 1 / 0 / 0 / 9 | 15 472 / 15 311 / 15 331 / 15 236 |
| `district-x64` | 52.57 / 51.87 / 49.92 / 50.72 | 1.284 / 0.431 / 0.369 / 0.001 | 1.798 / 0.457 / 0.381 / 0.003 | 1 / 0 / 0 / 2 652 | 8 556 / 7 374 / 7 304 / 7 269 |

| scenario | refusals | relay heartbeats lost to collision | relay ACKs lost to a heartbeat | listens after a reboot ended anchorless |
|---|---|---|---|---|
| own reboot | 15 / 16 / 29 / 10 | 1 067 / 920 / 1 081 / 1 088 | 20 / 21 / 20 / 20 | 7 / 8 / 8 / 8 |
| person's reboot | 14 / 18 / 14 / 16 | 2 720 / 2 482 / 2 568 / 2 692 | 20 / 23 / 20 / 20 | 9 / 8 / 8 / 8 |
| relay with | 78 / 16 / 15 / 17 | 2 881 / 1 144 / 1 120 / 1 134 | 22 / 23 / 24 / 21 | 15 / 8 / 8 / 8 |
| relay after | 15 / 17 / 19 / 11 | 1 011 / 858 / 1 158 / 995 | 20 / 22 / 16 / 20 | 8 / 7 / 8 / 7 |
| `review-s4-small` | 100 / 61 / 88 / 84 | 31 821 / 33 345 / 31 404 / 31 681 | 451 / 455 / 454 / 428 | — |
| `district-x64` | 146 066 / 138 110 / 145 258 / 137 574 | 208 756 / 213 154 / 215 576 / 219 311 | 1 199 / 1 202 / 1 212 / 1 243 | — |

What the table shows:

- **The deadline.** Today one slot heartbeat a run in `review-s4-small` and
  `district-x64` went past the lateness, held by the bucket; with the rule none
  did, and with no deadline 9 and 2 652 did, which no watch hears.
- **Given up.** The rule leaves 0 to 0.03 % given up where now gives up 0.07 to
  0.7 %, and 0.43 to 0.46 % in the overloaded district against 1.3 to 1.8 %. A
  skip whose last check was busy fell from 623 to 13 a run in `review-s4-small`.
  None was skipped for the relay's own sends or the bucket.
- **Watches.** Anchor watches missed fell 1 to 2 % in the mass reboots and
  `review-s4-small`, and 14 % in the overloaded district.
- **Delivery and refusals** moved within the seeds' spread everywhere but the
  overloaded district, where the rule delivered 0.70 points less, ±0.68, and the
  hold 2.66 less. The rise in refusals the first two seeds showed in
  `review-s4-small` is gone on eight: 100 now, 61 with the rule. One cause tested
  for the rest of the district's fall: fewer bursts. Its sleepy nodes burst 1.1 to
  1.5 times a node-hour with the rule against 1.6 to 2.0 now, as they miss fewer
  watches, and its relays sent 28 % fewer answers; delivery there is half of what
  is offered, and the four seeds do not settle a fall of 0.7 points.
- **Collisions.** Relay heartbeats lost to collision and relay ACKs lost to a
  heartbeat stayed within the seeds' spread in every scenario.
- **Answers.** No ping answer went past the lateness after it was due in any
  scenario but the district, one a run in each build; none past the burst's run.

## D289 and the traced seed

D289's table had seeds 3 and 8 of "relay with" collapse with D289 alone, 281 and
301 of 400 listens after a reboot ended anchorless, and not on the branch with
D288's mends. Rerun with the spread of reboot groups and D288's mends, eight seeds,
the listens that ended anchorless: now 7, 5, 7, 9, 62, 10, 11 and 8; with the rule
8, 5, 7, 9, 4, 9, 12 and 8. Seed 5 now fails, if less, with the same sign as seed 3
did: it gave up 0.72 points more of its home channels' slot heartbeats than with the
rule. With the rule it is as the others. In the other three reboots of the table,
eight seeds with the mends and the spread, D289 takes the listens that end
anchorless from 18 to 8 or 9 a run, as before the mends.

No single mend was found to have cured seed 3. The likeliest, the hearer's first slot
kept as still to come when its clock has run less than T, was taken out of a build of
the branch: its eight seeds ran the same to the byte. The collapse is chance: a loaded
channel that every node of an anchor shares at the moment the anchor's slot
heartbeats fall there, and any change to the order of random draws moves it from
seed to seed, as the second review of D288 did again: on the branch now, seed 5 has
8 anchorless listens, and none of the eight collapses. D289 holds in most seeds
without D291, and needs it to hold in every seed: without it one seed in eight
collapsed in two of the three builds measured.

## The plan

Step 3 is the review of this change; step 4, the code's plan:

- `mac::check_again` takes a deadline: the slot plus the lateness, less the turn to
  transmit and a check. A backoff whose check would start after it gives none, and
  the heartbeat is skipped at once rather than after a wait that cannot end in time.
  Other callers pass three checks' bound as now.
- `heartbeat_plan` takes a `Beat::Slot` as its slot's only up to the deadline, as it
  takes a promoted one; past it the heartbeat is skipped. A deferral by the bucket
  resets `busy_checks`, so that the checks counted are those of one try.
- The beacon: while the slot heartbeat waits for its next check it is not
  `current`, and another due heartbeat may be taken; the slot heartbeat's candidate
  time is its next check, and it is taken after the others due then.
- A promoted heartbeat keeps three checks.
- The trace of a skip says whether its last check was busy; the driver's `BusyRun`
  counts only those, and its doc comment gives item 9's reckoning. Nothing else in
  the driver changes.
- Tests that assume three checks for a slot heartbeat: `bark-proto/tests/mac.rs`,
  `relay/tests/timing.rs`, and the channel move's test in `relay/tests.rs` that
  times a slot heartbeat's checks. New: a slot heartbeat whose channel is busy for
  0.3 to 0.6 s after its slot goes late with its timing; one busy for more than
  0.9 s is skipped and not sent later; one deferred by the bucket past the
  lateness is skipped; a check that clears too late skips; an answer due goes
  between the checks.
- The simulator counts slot heartbeats sent after a third check and how late, and
  skips by cause, as the scratch builds did.
- A bench scenario: a scripted `Carrier { channel, seconds }` on a relay's next
  slot channel, begun about 100 ms before the slot, for 0.3 to 0.6 s and for more
  than 0.9 s; the relay's trace shows the heartbeat sent late with its timing in
  the first, skipped in the second, and a sleepy node's watch hears the first.

## Built

Steps 4 and 5 are in the commit that names D291, as planned, with these the plan did
not name: the deadline is checked again when the slot heartbeat begins, so that one
the bucket or the relay's own sends held past it is skipped there, its skip not busy;
a slot heartbeat waiting for its next check is ordered last among the heartbeats due,
and its `retry` time is cleared when its slot passes or new slots begin. Tests in
`relay/tests/timing.rs`: `a_slot_heartbeat_checks_until_its_lateness`,
`a_slot_heartbeat_the_bucket_holds_past_its_lateness_is_skipped`,
`a_check_that_clears_too_late_skips_the_slot_heartbeat` and
`an_answer_goes_between_the_slot_heartbeat_s_checks`; two that assumed three checks
were changed. The simulator counts skips by cause, the slot heartbeats sent late, those
past the lateness, and the latest. The bench scenario `bark-fw/bench/d291-late.toml`
is written and not run: the console's carrier lasts whole seconds and cannot be timed
to a slot, so the carriers run back to back at random, 1 s long and then 2 s, and the
conditions look for a slot heartbeat late by more than three checks reach, none past
the lateness, and one skipped for a busy channel.

The firmware's image grew by 840 B of flash, 39 blocks over the mesh as before.

## Measured

Release builds of the simulator, D291 against the code before it on the same line
(D288 and D292), `review-s4-small` on 16 seeds, `district-x64` on 4 and the four mass
reboots on 4:

| scenario | delivered % | slot skips for a busy channel | relays that gave any up | sent past the lateness, latest | anchor watches missed |
|---|---|---|---|---|---|
| `review-s4-small` | 96.31 → 96.11, −0.20 ± 0.09 | 316 → 2 | 157 → 3 | 0 → 0, 722 → 832 ms | 15 187 → 15 084 |
| `district-x64` | 51.88 → 52.28, +0.40 ± 1.68 | 10 245 → 2 584 | 864 → 182 | 1 → 0, 3 508 → 872.5 ms | 8 559 → 7 342 |
| own reboot | 90.80 → 91.07 | 71 → 2 | 31 → 2 | 0 → 0 | 9 268 → 8 981 |
| person's reboot | 88.25 → 89.87 | 122 → 1 | 31 → 1 | 0 → 0 | 9 290 → 9 090 |
| relay after | 90.63 → 90.54 | 71 → 3 | 30 → 2 | 0 → 0 | 9 878 → 10 185 |
| relay with | 90.34 → 90.27 | 67 → 3 | 30 → 3 | 0 → 0 | 9 376 → 9 302 |

The skips fell as the scratch builds showed, no slot heartbeat started past the
lateness, and the person's reboot lost the seed whose sleepy nodes drew 0.47 mA
before. In `district-x64` 72 a run were skipped for another cause, the bucket or the
relay's own sends.

One cost the scratch builds did not show: in `review-s4-small` delivery fell 0.20
points, ± 0.09 on 16 seeds, and 0.3 points within 300 and 600 s; the relays sent 7 %
more DATA and lost 877 more ACKs a run, almost all below sensitivity, on weak links.
Delivery within 60 s moved −0.93 on the first eight seeds and +0.15 on the next eight.
Not yet traced. One account fits: a slot heartbeat given up was counted by each
hearer as one due and not heard, a reading at the floor, which lowered the averaged
reading of the links it was given up to; with nearly none given up, weak links keep
higher averages and carry more hand-overs that fail. If so, the floor readings were
a false state that happened to keep traffic off weak links, and the margin is what
should.

