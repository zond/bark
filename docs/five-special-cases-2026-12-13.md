# Eight special rules: do they earn their place? (2026-12-13)

Research only: no specification changes here. Each rule below was turned
off by a scratch switch in the core (`bark-proto/src/scratch.rs`, set by
`BARK_SCRATCH_OFF=n,...` in the simulator, one commit per switch on the
branch `worktree-agent-ad03638daa0e5da9b`, never to be merged) and run
with and without on the same seeds. A counter in the core says how often
each rule fires in a run; a rule that does not fire leaves the run
identical, and was checked to do so.

Base: main `ee8aebb`, release build. Runs: `review-s4-small` (S4 cut to
4 km², 3 619 nodes, one settled hour) seeds 1–3; `district` (30 min, 0.5
texts per person and hour, about 480 texts a run) seeds 1–6; and for each
rule a scenario that makes it matter, named in its section. "deliv %" is
the share of originated texts delivered; "TTL %" the share of those sent
a delivery TTL before the end that were delivered; "air/d" seconds of air
per delivered text; "sleepy mA" the sleepy nodes' mean radio current.
Figures are mean [lowest..highest] over the seeds; a difference is
called beyond noise only where every seed moves the same way and the
ranges do not overlap, or where the effect dwarfs the spread.

Simulator blind spots that bear (see the simulator's own list): senders
are given destination addresses by an oracle, so no rule here is tested
against stale addresses; there is no close-range loss; batteries are
modelled by radio time, so a current is a radio current; clocks drift at
a constant rate per node.

## Summary

| # | rule | fires per run | with → without | verdict |
|---|---|---|---|---|
| 1 | own message's doubling hold (spec "Bans") | 0 in S4 and district; 315–624 on the corridor with end relays as origins, longer than the told wait 5–24 times | corridor at 1 s: 2 226 → 2 279 delivered, p50 6.0 → 5.0 s, same air per text | remove |
| 2 | a draining node refuses DATA (D170; not D186) | 0 at the design rate; 78 965–87 838 refusals a run in the district at 64 times with every node installing | delivered 22 578 / 22 556 / 23 904 → 25 116 / 25 554 / 25 765, lost in the network 479–561 → 391–470 | remove |
| 3 | long beats to anchorless neighbours (D58) | S4 10 246–15 406 long beats; district 9–61; pocket 26–57 | S4 TTL 97.8 → 96.7 %, lost in the network 16 → 39 a run, but air 58 516 → 46 474 s, sleepy 0.437 → 0.389 mA; pocket 60 → 40 of 61 delivered | keep |
| 4 | flush at a first far fix (spec "Position", D152) | district 4–8, power-bank district 4–7 flush frames | none of them delivered anything; no change in any figure | remove |
| 5 | no-timing miss count and its listen ("Relay choice", Asleep) | S4 150–160 misses, 72–77 listens; district 32–42 listens | S4 delivered 96.4 → 96.0 % within noise, listens and anchorless spells unchanged | cannot tell, leaning remove |
| 6 | no application message for 600 s after turning anchorless | 1–16 texts written in the hold a run (S4, group walks out) | texts written in the hold: 43 of 48 delivered, none lost, at p50 ≈ 390 s → 43 of 54 delivered at p50 5–340 s, 9 lost or given back | keep, by deliveries |
| 7 | a sleepy node's first rotation is two | every first boot of a sleepy node without an anchor | anchorless spells S4 +38, +64, +44; district +2, +1, +1, +8 | keep |
| 8 | anchor watch opens three drifts early | every watch | one drift: missed watches −1 to −3 %, watch listening −4 to −8 %, in all 7 runs | remove |

The sections follow in the order of the rules.

## 1. The own message's doubling hold

**Rule.** Where no other candidate is left, a node's own application's
message refused for the k-th time in a row waits the k-th ban after
silence (1.58 s doubled k − 1 times, up to 61 s), or the told wait if
longer (spec "Bans", the paragraph that begins *A node's own message doubles its wait too*). The
decision that kept it is not D115, which made the own message go round a
refuser, but round eight of `docs/pushback-2026-11-03.md` (the hold kept,
user 2026-11-05).

**Reason given.** Offered every 1.58 s the origin would put a full frame
on the refuser's channel that often, 9 % of it, hiding its ACKs and
spending the refuser's bucket. Round eight measured it on the corridor
with its end relays writing, where no hold was worse in five runs of six.
**Without it** the message waits the told wait, as a forward does.

**Fires.** Never in S4 or the district (counter 0 in all runs; runs
identical). On the corridor with the end relays A and E writing to each
other (`scenarios/corridor-ends-1s.toml`, `corridor-ends-025s.toml`,
scratch), the branch is reached 315–376 times a run at 1 s and 520–624
at 0.25 s, but the hold is longer than the told wait only 6–7 and 15–24
times: since D262 counts every queued frame and rounds the wait up, the
told wait is nearly always the longer. In `district-x64-install` (rule
2's runs) it is reached 259–280 times a run and longer than the told
wait 75–114 times; there it was not switched off on its own.

| corridor, seeds 1 / 2 / 3 | with | without |
|---|---|---|
| every 1 s: delivered | 2 231 / 2 211 / 2 235 | 2 273 / 2 295 / 2 268 |
| every 1 s: p50, s | 5.4 / 6.7 / 5.9 | 5.0 / 4.8 / 5.3 |
| every 1 s: refused for room | 630 / 621 / 652 | 663 / 617 / 684 |
| every 1 s: air per delivered, s | 0.33 / 0.33 / 0.33 | 0.33 / 0.32 / 0.33 |
| every 0.25 s: delivered | 2 133 / 2 181 / 2 214 | 2 162 / 2 189 / 2 224 |
| every 0.25 s: p50, s | 9.7 / 7.2 / 7.8 | 8.5 / 7.4 / 7.5 |
| every 0.25 s: refused for room | 844 / 930 / 838 | 889 / 937 / 864 |

**Verdict: remove.** Without the hold every seed delivers more, at 1 s
beyond the seeds' spread (+40 to +84 texts, 2 %), at 0.25 s +8 to +29
within it; refusals rise 0 to 5 %, the air per text does not. Round
eight's result is reversed: the told wait now does the hold's work. The
general rule, wait as told, serves.

## 2. A draining node refuses DATA

**Rule.** A node about to reboot into an image gathered over the mesh
refuses every DATA that would give it work, as for want of anything
else, until it holds nothing a reset would lose or has drained for the
delivery TTL, 600 s (spec "Send queue", Before a reboot; roadmap D170).
The rule named "D186" in the brief is not this: D186 makes the
neighbours wait for a leaving refuser. A relay leaving to turn sleepy
does not refuse DATA in the code; it only holds no mail and owns no
position. The refusal measured here is the drain's, the only refusal
for leaving there is.

**Reason given.** A reset loses what a node holds in RAM, and under load
its queues are never empty; refused, a message waits at its sender and
goes round the node, so the queues empty and nothing is dropped (D170,
D186 "Why it refuses"). **Without it** the node takes DATA while it
drains, reboots at the 600 s bound with full queues, and carries what it
holds across the reboot on its external flash (D170), putting each
message back where it was, with its counts, its parent and its place
(D201).

**Fires.** Never in S4 or the district at the design rate, where no
node installs. In `district-x64-install` (64 times the rate, every node
installing once within the hour, 90 min, seeds 1–3; 0.4 GB, 8 min a run)
the nodes refuse 78 965–87 838 DATA for draining a run.

| x64-install, seeds 1 / 2 / 3 | with | without |
|---|---|---|
| delivered | 22 578 / 22 556 / 23 904 | 25 116 / 25 554 / 25 765 |
| TTL % | 47.3 / 49.7 / 52.5 | 51.9 / 53.4 / 54.4 |
| lost in the network | 479 / 525 / 561 | 391 / 470 / 467 |
| given back busy | 64 424 / 56 625 / 57 741 | 38 200 / 35 703 / 39 380 |
| air per delivered, s | 12.1 / 10.8 / 10.1 | 10.3 / 9.5 / 10.2 |
| sleepy mA | 0.685 / 0.633 / 0.663 | 0.642 / 0.617 / 0.652 |
| relay staging to reboot, median, s | 459 / 539 / 521 | 586 / 600 / 573 |
| messages carried across reboots | 4 056 / 4 797 / 4 537 | 6 307 / 6 693 / 5 917 |
| of them delivered | 1 263 / 1 619 / 1 702 | 2 607 / 2 685 / 2 753 |
| returns lost to a reboot | 0 / 3 / 6 | 4 / 1 / 6 |

**Verdict: remove.** Without the refusal every seed delivers 8 to 13 %
more texts, loses fewer in the network and gives a third fewer back
busy, beyond the spread. Under load the drain never empties the queues
anyway (relays reach the 600 s bound or near it), so the refusal only
turns traffic away for ten minutes per install; carrying what is held
across the reboot (D170) is the general rule that serves. Costs to weigh:
relays install about a minute later, and each writes more held messages
to its external flash (at most the 167 places D170 sized). Not measured:
what a phone link or a mailbox half done does at the reset, which the
drain's other conditions, not the refusal, cover.

## 3. Long beats to anchorless neighbours

**Rule.** A sleepy node with an anchor that has heard a neighbour in
anchorless mode in two consecutive rotations of its beats beats once a
period on that neighbour's channel with the long preamble, so that the
anchorless node learns of a last resort (spec "Beats"; roadmap D58).

**Reason given.** A pocket of anchorless nodes behind a node that
anchored keeps its way out (D58, D57 item 1). **Without it** an
anchorless node hears only short frames it cannot catch while it
receives duty-cycled, so it never learns of the anchored node.

**Fires.** S4 10 246 / 11 723 / 15 406 long beats a run; district 9–61;
the pocket (`scenarios/pocket.toml`, four anchorless nodes behind one
sleepy node M) 26–57.

| | S4 with | S4 without | pocket with | pocket without |
|---|---|---|---|---|
| deliv % | 96.4 [95.8..96.7] | 95.3 [95.1..95.5] | 98.1 [96.7..98.4] | 65.6 (every seed) |
| TTL % | 97.8 [97.3..98.2] | 96.7 [96.5..97.2] | 99.6 | 65.5 |
| lost in the network | 15.7 [11..22] | 38.7 [37..40] | 0 | 0 |
| given back | 2.7 | 4.3 | 0.2 | 20 (no way) |
| air, s | 58 516 [53 382..66 088] | 46 474 [44 097..51 172] | 325 | 309 |
| air/d, s | 23.3 | 18.7 | 5.4 | 7.7 |
| sleepy mA | 0.437 [0.392..0.502] | 0.389 [0.359..0.428] | 0.480 | 0.461 |

In S4 the extra losses are mostly returns to a sleepy parent unheard
(2–3 → 18–23 a run). District seeds 1–4: within noise (92.4 → 92.0 %).

**Verdict: keep.** The benefit is beyond noise in every seed: a point of
S4's texts and a third of the pocket's. Its cost is large and should be
weighed by the owner: a fifth of all of S4's airtime (about 12 000 s an
hour) and 0.05 mA, 11 % of the sleepy nodes' current. A cheaper way to
tell the pocket of a last resort would have to keep the point.

## 4. The flush at a first far fix

**Rule.** At its first far fix a relay that holds mail flushes its
delivery queue, sending each message once with the long preamble, before
it has turned carried (spec "Position"; with D152's turn to sleepy at
once).

**Reason given.** D152 names it only as what the relay's later leave
need not repeat; the purpose is to hand on the mail of a relay that is
being carried away. **Without it** the relay flushes only when it leaves
to turn sleepy (a carried relay on battery leaves at once, D152), and
otherwise delivers in its sleepy nodes' windows as before.

**Fires.** District 4–8 flush frames a run (relays taken along on
battery, in the 72 s before they turn carried); a district whose walking
relays stay on USB (`scenarios/district-powerbank.toml`, scratch, 1 h,
seeds 1–4) 4–7. The simulator's own count of messages held at a first
far fix: by the flush 0 in every run, with or without; 1–6 a run "not
by the holder".

| | district with | without | power bank with | without |
|---|---|---|---|---|
| deliv % | 92.4 [91.8..93.0] | 92.0 [90.3..92.7] | 93.9 [92.2..94.8] | 93.8 [92.4..94.7] |
| TTL % | 95.4 | 95.1 | 95.2 | 95.1 |
| lost in the network | 2.8 | 2.8 | 22.0 [10..34] | 26.5 [13..40] |
| air/d, s | 18.45 | 18.94 | 23.07 | 23.82 |

**Verdict: remove.** No flush frame delivered a message in any run: at
its first far fix the relay is already 250 m from where it stood, beyond
the sleepy nodes it held for. The general rules (delivery in a window,
the flush when it leaves) serve. A board test with a relay in a car
would confirm, but nothing here suggests it.

## 5. The watch with no timing known

**Rule.** A sleepy node that has heard no heartbeat of its anchor that
times its slots counts a miss each worst-case rotation (195 s) from when
it took the anchor or last listened, and at the second listens for the
anchor a rotation (spec "Relay choice", Asleep; roadmap D274).

**Reason given.** None of its own in the roadmap; it carries the watch's
miss count over to a node that has no watch, so that a node whose anchor
is gone finds out. **Without it** (switch: no miss counted with no
timing) such a node keeps its anchor until a heartbeat that times its
slots arrives, or a failed hand-over or a burst decides.

**Fires.** S4 150–161 misses and 72–77 listens a run; district 65–86
misses and 32–42 listens; `herd-after-update`, `anchor-restart-quiet`
none (after a reboot the node listens at once and learns the timing).

| | S4 with | S4 without | district with | without |
|---|---|---|---|---|
| deliv % | 96.4 [95.8..96.7] | 96.0 [95.3..96.6] | 92.4 [91.8..93.0] | 91.7 [90.8..93.0] |
| TTL % | 97.8 | 97.5 | 95.4 | 95.0 |
| listens for the anchor | 261 / 301 / 333 | 247 / 301 / 314 | | |
| anchorless spells ended / open | 147+81 / 210+100 / 211+153 | 133+70 / 208+94 / 217+141 | | |
| sleepy mA | 0.437 | 0.434 | 0.314 | 0.308 |

**Verdict: cannot tell, leaning remove.** Every figure is within the
seeds' spread; the listens it starts are replaced by others nearly one
for one. The case it exists for, an anchor that dies before the node has
ever heard its timing, was not met by any scenario here: it needs a
sleepy node whose anchor goes off within its first minutes with it, or
a board whose anchor's timed heartbeats it never decodes.

## 6. No application message for 600 s after turning anchorless

**Rule.** For the delivery TTL, 600 s, after it enters anchorless mode a
node takes no message from its application (spec "Sleepy nodes alone";
roadmap D244 is cited there). **Reason given:** the 13 beats in which
every neighbour in anchorless mode beats once on the node's home
channel, so the node knows its neighbours before it routes. **Without
it** the node takes its person's message at once and routes it by the
neighbours it knows.

**Measured** with every text tagged that was written while its node was
within 600 s of entering anchorless mode, with the hold or without,
followed to its end. `group-walks-out` (20 people walk out of coverage
for half an hour), S4 and the district, seeds 1–3 (district 1–4);
`anchor-restart-quiet` wrote none.

| texts written in the hold | with | without |
|---|---|---|
| group walks out, seeds 1–3: written | 8 / 5 / 1 | 16 / 7 / 2 |
| delivered | 8 / 5 / 1 | 11 / 6 / 2 |
| lost | 0 | 4 at the wrong-hop cap, 2 given back "no way" |
| delivered, p50 | 493 / 407 / 229 s | 4 / 5 / 198 s |
| texts the app skipped while one waited | 8 / 10 / 0 | 0 / 8 / 0 |
| S4, seeds 1–3: written | 9 / 16 / 9 | 8 / 9 / 12 |
| delivered | 8 / 14 / 7, the rest in flight | 7 / 8 / 9 |
| lost | 0 | 2 returns failed, 1 given back "no way" |
| delivered, p50 | 388 / 366 / 388 s | 158 / 90 / 338 s |
| district: written | 0–1 a run | the same; runs identical |

All texts, group walks out: with 444 / 445 / 453 delivered (96.5 / 95.3
/ 94.2 %), without 446 / 441 / 445 (95.3 / 94.0 / 92.5 %); S4 96.4 →
96.3 %, within noise.

**Verdict: keep, by deliveries; the delay is the cost.** With the hold
none of the 48 texts written in it was lost (43 delivered, 5 still in
flight at the end), at a median wait of about 6½ minutes; without it 9
of 54 were lost or given back (43 delivered, 2 in flight), the losses the
reason names (routes taken before the node knows its neighbours), though
those delivered came in seconds. Without the hold the wait is often
long anyway (S4 p50 90–340 s), as an anchorless node has no live
neighbour. The samples are small, 14 to 33 texts a scenario; the case
deserves its own scenario with more people out of reach. A rule that
held only the routing, not the person, by taking the message and
sending it once the neighbours are known, would keep the deliveries;
that is a protocol change and is not measured here. The app also skips
texts while one waits (8–10 a run here), which the counts above leave
out.

## 7. A sleepy node's first rotation is two

**Rule.** A sleepy node's first rotation is two worst-case rotations,
390 s, a relay's one (spec "Channel at boot"; roadmap D73, D51).
**Reason given:** a listening receiver misses one heartbeat in ten.
**Without it** the first rotation of a sleepy node ends after 195 s, and
one that has taken no anchor by then is in anchorless mode.

**Fires.** At every boot of a sleepy node without a stored anchor. A
reboot of its own with a stored anchor (`herd-after-update`) takes the
anchor at once and has no first rotation: those runs are identical.
A person's boot near a relay (`bench/d254-sleepy-boot`) takes the relay
that answers its burst within seconds: identical too.

| | S4 with | S4 without | district with | without |
|---|---|---|---|---|
| anchorless spells ended | 147 / 210 / 211 | 185 / 274 / 255 | 9 / 8 / 12 / 13 | 11 / 9 / 13 / 21 |
| never anchored | 36 / 40 / 85 | 33 / 44 / 95 | 236 / 231 / 254 / 215 | 236 / 232 / 255 / 216 |
| first anchor p90, s | 14 / 39 / 46 | 13 / 42 / 44 | 6 | 6 |
| deliv % | 96.4 [95.8..96.7] | 96.7 [96.5..96.8] | 92.4 [92.0..92.9] | 91.4 [89.8..92.4] |
| sleepy mA | 0.437 | 0.440 | 0.312 | 0.314 |

**Verdict: keep.** With one rotation every seed has more spells in
anchorless mode, 18 to 30 % more in S4, each of which holds its person's
texts for 600 s (rule 6); delivered texts are within noise, the current
unchanged. The second rotation costs a booting node at most 195 s of
listening, once.

## 8. The anchor watch opens three drifts early

**Rule.** The watch for the anchor's heartbeat opens the unit and three
times the clocks' drift since the last timed heartbeat before the time
expected, closes one drift after (spec "Relay choice", Asleep; roadmap
D52, D230). **Reason given (D52):** the time expected could be a drift
late after a heartbeat sent late. Since D274 a late heartbeat carries
its timing. **Without it** the watch opens one drift early.

**Fires.** In every watch: 84 000 watches a run in S4, 8 100 in the
district.

| | with | without |
|---|---|---|
| S4 missed watches per sleepy node-hour | 5.14 / 5.29 / 5.53 | 5.09 / 5.22 / 5.38 |
| S4 watch listening, s per node-hour | 36.7 / 41.6 / 42.6 | 34.2 / 38.2 / 40.3 |
| S4 anchors left after missed heartbeats | 11 / 6 / 17 | 8 / 15 / 8 |
| S4 sleepy mA | 0.392 / 0.418 / 0.502 | 0.386 / 0.433 / 0.497 |
| S4 deliv % | 96.4 [95.8..96.7] | 96.3 [95.9..96.7] |
| district missed watches per node-hour | 4.50 / 4.53 / 4.48 / 5.16 | 4.42 / 4.40 / 4.48 / 5.10 |
| district watch listening, s per node-hour | 29.5 / 27.7 / 30.7 / 31.8 | 27.7 / 25.7 / 28.8 / 30.5 |
| district sleepy mA | 0.313 / 0.308 / 0.313 / 0.316 | 0.309 / 0.302 / 0.312 / 0.308 |

**Verdict: remove, to be checked on boards.** One drift misses no more
watches in any of the seven runs, and listens 4 to 8 % less; the anchor
losses and the delivered texts are within noise. The simulator's clocks
drift at a constant rate, which is the blind spot that bears: a board's
crystal moves with temperature, so the margin should be checked on
boards before it is cut (as for every threshold chosen in the
simulator). `s4-capacity` was not run: S4 at full size needs about 5 GB a
run, above the 4 GB allowed.

## Runs

Outputs were kept under the session's scratch directory and the large
ones deleted. Scenarios added on the branch, all marked scratch:
`scenarios/corridor-ends-1s.toml`, `corridor-ends-025s.toml`,
`district-powerbank.toml`.
