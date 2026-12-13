# What ends the copies made by lost ACKs, 2026-12-13

`docs/long-searches-2026-12-13.md` found that on weak, lopsided links all
the ACKs of a hand-over can be lost: the sender keeps its copy and tries
another neighbour while the receiver forwards its own, and a copy of a
message already delivered is answered seen round the first copy's path and
searches on to the wrong-hop cap. In the city cut 71 % of text airtime
bought no delivery. This note measures, in the simulator, changes that
might end or shorten those copies. It changes no rule and proposes no
change to the specification; the switches are scratch code on its branch.

**The answer.** Choosing next hops by how hand-overs to them have gone
does not shorten the copies: a copy that every neighbour answers seen
tries every candidate whatever their order, and moving a message away from
a neighbour sooner after one unanswered hand-over makes more copies, not
fewer. What shortens them is a shorter wrong-hop budget. Halving the
budget of the copy kept after each unanswered hand-over cuts text airtime
by about 70 % but costs 2 % of the city's deliveries and 7 % of the
district's: only 7 % of unanswered hand-overs leave a copy behind, so the
leash falls mostly on searches that are no copies. Two milder forms keep
deliveries within the seed-to-seed noise and save a third of the city's
text airtime: a wrong-hop cap of 32 for every message, and a cap of 64
with the copy kept after an unanswered hand-over left at most 32 wrong
hops. With indoor noise 11 dB higher only the cap of 32 was run, at one
seed: it lost no deliveries and saved 16 % of the text air (section 6).

## 1. What today's rules do to a neighbour that does not answer

From the specification ("Hand-over", "Bans", "Neighbour table", "Next
hop", "Return to parent", "Hop count") and `forward.rs`,
`tables/neighbours.rs`:

- **A hand-over** sends the DATA up to three times, each waiting 100 ms for
  the ACK, with retry waits of 0 to 311 and 0 to 622 ms. If no ACK comes it
  has failed: the neighbour's `fail_count` rises by one and it is banned,
  1.58 s after the first failure in a row, doubling to 61 s.
- **The message stays** with the sender, the neighbour untried for it, and
  is routed again with three fresh attempts. If the neighbour still ranks
  first, the message waits out the ban and tries it again. A second try at
  a neighbour that did take the message is a retransmission there, with the
  same sender and count, and is answered with the same taking ACK
  ("Receiving DATA" case 3): if that ACK is heard, the two copies are one
  again.
- **Demotion.** After three failed hand-overs in a row, to any messages,
  the neighbour is demoted: it ranks behind every other neighbour of its
  margin class (a demoted neighbour with margin still ranks before any
  without), does not stop this node from owning a destination within 50 m,
  and is the first entry evicted. Demotion ends when the neighbour answers
  (an ACK that takes, refuses or says seen, or a DATA it addresses to this
  node) or after three rotations, 390 s; the next failure after that
  starts the count again at one. Heartbeats do not end it.
- **The one-way mark.** The message whose failed hand-over left the
  neighbour demoted counts it as tried while it is queued here and goes to
  its next candidate, to its parent, or back to its application. Other
  messages still try the neighbour, last in its class. A return whose
  failure leaves its parent demoted is dropped.
- **What is kept.** Only `fail_count`, failures in a row since the last
  answer, and when the neighbour was demoted. One answer wipes the count, so
  a neighbour that answers one hand-over in two is never demoted and ranks
  by distance as if it always answered. Margin is judged by this node's
  averaged RSSI of the neighbour over this node's own noise floor: the
  direction of the ACKs, not of the DATA.
- **Cost bound.** A neighbour that does not answer costs a message at most
  three hand-overs, nine frames, 14.2 s, before demotion ("Bounds"). In
  the long-search study 60 % of (text, sender, neighbour) failures in the
  top 5 % of texts were exactly three hand-overs.
- **Nothing touches `wrong`.** A failed hand-over does not change the
  message's wrong-hop count, and a copy has the same budget as the message
  it was copied from.

So today's rules already order neighbours by margin and demote those that
stop answering; the experiments below change what is new to that: ordering
by a neighbour's record before it is demoted (E1), and the budget of a
copy that may be one of two (E2).

## 2. The experiments

Each is a switch in the core, off by default, set for every node of a run.
With every switch off the scratch build gives the same summary as `main`
to the byte (city seed 1).

**E1a, unanswered last (order 1).** A neighbour with a hand-over unanswered
since its last answer (`fail_count` above zero, and any demotion not
lapsed) ranks after every candidate without one, though it be nearer the
destination, margin or not; the addressed node stays first. This needs no
new state. A message moves to its next candidate after one unanswered
hand-over instead of three.

**E1a with its own retries (order 3).** As E1a, but a message whose own
hand-over to the neighbour went unanswered keeps it ranked as today, so its
retransmission can still be answered; other messages put it last. The
record keeps one bit per neighbour slot for this (scratch).

**E1b, expected progress (orders 2, 4, 5).** Each neighbour keeps a running
share of its hand-overs answered (an ACK of any kind counts 1, a failed
hand-over 0, each counting a quarter; one byte). Before its first
hand-over the share starts at 0.8 if it is heard with margin and 0.4 if
not. Candidates are ranked by expected progress per hand-over, the share
times how much nearer the destination the neighbour is than this node;
those that bring it no nearer come after, by their distance divided by the
share. Order 2 puts this in place of the margin and demotion keys; order 4
also keeps a message's own failed neighbour first, as order 3; order 5 is
order 4 with the margin class kept first, as today.

**E1c, the margin as the neighbour hears this node.** No frame carries it.
The heartbeat carries no reading of other nodes, the ACK carries none, and
the status answer ("Neighbour status") counts how many neighbours a node
hears with margin but not at what level it hears whom. Without a new field
there is nothing to use; not measured.

**E2, a doubtful copy gets a shorter leash (leash 2, 4).** When a hand-over
to a neighbour goes unanswered, the first time for that message and
neighbour at this node, the sender raises the message's highest `wrong` in
its record to cap − ⌊left / k⌋, where left is the cap less the count, for
k = 2 or 4. The next hand-over carries the raised count, so every later
hop and every later split sees it. This needs no new field: `wrong` only
grows and is read only against the cap; hop places, the gate and the test
for a retransmission read `hops`. But `wrong` would then no longer count
wrong hops; it would be the budget spent, and the specification would have
to say so. The copy the receiver holds is not shortened: a node that took a
DATA cannot know its ACK was lost, so the receiving twin does nothing. Two
milder forms (leash 132, 116) leave the doubtful copy at most 32 or 16
wrong hops, cap − min(left, 32), so that repeated doubts along a search do
not compound.

**Fixed caps (cap 32, 16).** Every message gets a wrong-hop cap of 32 or 16
in place of 64, the baseline to beat. `docs/two-way-neighbours-2026-12-10.md`
measured that 0.3 % of delivered texts arrived after more than 32 wrong
hops.

**E3, seen after doubt as evidence.** Counted only: a sender whose
hand-over of a text to a neighbour went unanswered and that later gets
seen for the same text from any node.

## 3. What was measured

Scratch commits on this note's branch, on `main` `4db709a4`: the long-search
study's logs (`d9e15b74`, cherry-picked) and one commit per switch, read
from the environment by the simulator. Runs: `review-s4-small` seeds 1 to 3
(the city cut, 4 km², settled hour 2 700 to 6 300 s) and `district` seeds 1
and 2 (2.8 km², 900 s settled), and the best forms again with the city's
indoor noise 21 dB in place of 10 dB (`docs/radio-model-gaps-2026-12-13.md`;
section 6, in part).

Terms, all for texts written after the settle time:

- *delivered*: reached the home or the person by the end;
- *in TTL*: of the texts written a delivery TTL (600 s) before the end,
  the share delivered;
- *lost*: ended in the network (wrong-hop cap, failed return, return
  unheard, return seen);
- *air*: text airtime, every DATA and ACK of the text; *per delivered*: air
  divided by texts delivered;
- *no delivery*: the share of air spent after the text's delivery or on a
  text never delivered (texts still in flight at the end count as never);
- *copies*: failed hand-overs whose receiver had sent an ACK that took the
  message, a mean per text and a mean over the 1 % of texts that cost most;
- *top 1 %*: the share of all text air carried by that 1 %.

Each cell gives the seeds in order; an arrow marks a change from the
baseline that every seed makes the same way.

## 4. The city cut

| | delivered | in TTL % | lost | air s | s per delivered | no delivery % |
|---|---:|---:|---:|---:|---:|---:|
| today | 2 527 / 2 526 / 2 491 | 98.2 / 97.3 / 97.8 | 14 / 22 / 11 | 17 950 / 17 194 / 18 548 | 7.10 / 6.81 / 7.45 | 73.5 / 73.8 / 66.0 |
| E1a unanswered last | 2 481 / 2 519 / 2 499 | 98.0 / 98.0 / 97.5 | 23 / 11 / 13 | 35 183 / 23 046 / 33 837 ↑ | 14.2 / 9.15 / 13.5 ↑ | 88.2 / 78.8 / 85.7 ↑ |
| E1a, own retries kept | 2 485 / 2 528 / 2 491 | 98.0 / 98.1 / 97.7 | 22 / 13 / 12 | 23 346 / 17 328 / 19 237 ↑ | 9.39 / 6.85 / 7.72 ↑ | 80.7 / 73.1 / 73.8 |
| E1b expected progress | 2 535 / 2 554 / 2 507 ↑ | 98.1 / 98.0 / 98.0 | 16 / 8 / 8 | 31 593 / 29 823 / 29 843 ↑ | 12.5 / 11.7 / 11.9 ↑ | 84.2 / 78.4 / 78.2 ↑ |
| E1b, own retries kept | 2 511 / 2 523 / 2 494 | 98.5 / 97.8 / 97.3 | 13 / 12 / 11 | 31 817 / 27 626 / 35 706 ↑ | 12.7 / 10.9 / 14.3 ↑ | 72.4 / 80.1 / 74.1 |
| E1b, in the margin class | 2 506 / 2 532 / 2 469 | 98.0 / 98.2 / 97.0 | 23 / 8 / 22 | 19 865 / 15 252 / 23 896 | 7.93 / 6.02 / 9.68 | 80.5 / 65.9 / 71.4 |
| E2 leash ½ | 2 477 / 2 498 / 2 426 ↓ | 95.4 / 95.7 / 95.1 ↓ | 85 / 72 / 84 ↑ | 4 689 / 5 067 / 5 505 ↓ | 1.89 / 2.03 / 2.27 ↓ | 32.7 / 35.1 / 38.2 ↓ |
| E2 leash ¼ | 2 406 / 2 419 / 2 363 ↓ | 93.4 / 93.6 / 91.3 ↓ | 139 / 127 / 162 ↑ | 3 992 / 4 356 / 4 748 ↓ | 1.66 / 1.80 / 2.01 ↓ | 31.8 / 33.5 / 41.1 ↓ |
| E2 doubtful ≤ 32 left | 2 527 / 2 518 / 2 503 | 98.0 / 97.3 / 97.6 | 25 / 19 / 17 | 7 726 / 10 867 / 15 030 ↓ | 3.06 / 4.32 / 6.00 ↓ | 54.4 / 54.5 / 62.8 ↓ |
| E2 doubtful ≤ 16 left | 2 507 / 2 540 / 2 490 | 97.9 / 97.8 / 97.6 | 26 / 21 / 18 | 6 360 / 7 192 / 10 474 ↓ | 2.54 / 2.83 / 4.21 ↓ | 41.2 / 35.1 / 51.4 ↓ |
| cap 32 | 2 535 / 2 532 / 2 486 | 98.4 / 97.8 / 97.1 | 15 / 22 / 31 | 10 024 / 10 531 / 15 288 ↓ | 3.95 / 4.16 / 6.15 ↓ | 60.6 / 57.1 / 59.1 ↓ |
| cap 16 | 2 486 / 2 543 / 2 508 | 97.0 / 98.0 / 97.6 | 44 / 21 / 27 | 6 483 / 6 944 / 10 131 ↓ | 2.61 / 2.73 / 4.04 ↓ | 40.6 / 41.4 / 51.5 ↓ |


| | after delivery % | never delivered % | copies | copies, top 1 % | top 1 % of air |
|---|---:|---:|---:|---:|---:|
| today | 52.6 / 45.4 / 54.9 | 20.9 / 28.4 / 11.1 | 0.96 / 0.89 / 0.89 | 49.3 / 42.7 / 38.8 | 62.7 / 61.2 / 57.0 |
| E1a unanswered last | 61.9 / 70.2 / 70.1 ↑ | 26.3 / 8.60 / 15.6 | 1.77 / 0.99 / 1.41 ↑ | 88.3 / 61.0 / 67.5 ↑ | 61.7 / 68.9 / 58.1 |
| E1a, own retries kept | 46.9 / 53.2 / 45.2 | 33.8 / 19.9 / 28.6 | 1.13 / 0.90 / 0.92 ↑ | 59.7 / 49.0 / 41.8 ↑ | 62.4 / 64.0 / 60.2 |
| E1b expected progress | 69.6 / 65.8 / 63.9 ↑ | 14.6 / 12.6 / 14.4 | 1.92 / 1.71 / 1.64 ↑ | 91.6 / 86.2 / 73.4 ↑ | 64.1 / 70.1 / 67.6 ↑ |
| E1b, own retries kept | 60.8 / 65.3 / 64.2 ↑ | 11.6 / 14.8 / 9.90 ↓ | 1.85 / 1.59 / 1.88 ↑ | 85.8 / 72.5 / 83.1 ↑ | 68.6 / 67.9 / 67.0 ↑ |
| E1b, in the margin class | 54.7 / 51.8 / 46.7 | 25.8 / 14.1 / 24.8 | 1.05 / 0.75 / 1.01 | 57.5 / 39.5 / 42.8 | 67.3 / 67.3 / 57.8 ↑ |
| E2 leash ½ | 14.2 / 17.4 / 16.1 ↓ | 18.5 / 17.6 / 22.1 | 0.37 / 0.38 / 0.42 ↓ | 2.40 / 3.30 / 3.50 ↓ | 11.8 / 15.9 / 17.1 ↓ |
| E2 leash ¼ | 11.5 / 11.5 / 11.9 ↓ | 20.3 / 22.0 / 29.2 | 0.31 / 0.32 / 0.34 ↓ | 2.40 / 2.60 / 2.10 ↓ | 10.9 / 13.3 / 14.0 ↓ |
| E2 doubtful ≤ 32 left | 33.2 / 39.1 / 49.7 ↓ | 21.1 / 15.5 / 13.1 | 0.53 / 0.64 / 0.73 ↓ | 17.6 / 23.8 / 21.6 ↓ | 35.9 / 46.6 / 47.6 ↓ |
| E2 doubtful ≤ 16 left | 25.7 / 28.0 / 38.5 ↓ | 15.5 / 7.00 / 12.9 | 0.48 / 0.42 / 0.48 ↓ | 13.1 / 8.40 / 10.0 ↓ | 27.3 / 30.1 / 45.8 ↓ |
| cap 32 | 50.0 / 44.5 / 39.8 ↓ | 10.6 / 12.7 / 19.3 | 0.70 / 0.57 / 0.68 ↓ | 25.5 / 17.9 / 20.6 ↓ | 43.9 / 42.1 / 47.8 ↓ |
| cap 16 | 22.5 / 31.4 / 37.5 ↓ | 18.1 / 10.0 / 14.0 | 0.48 / 0.44 / 0.56 ↓ | 11.2 / 6.20 / 13.0 ↓ | 23.5 / 27.9 / 42.4 ↓ |


| | latency p50 s | p95 s | hops | fetch air s | reply air s | fetches answered |
|---|---:|---:|---:|---:|---:|---:|
| today | 2.60 / 2.80 / 2.60 | 322.2 / 427.8 / 427.8 | 7.44 / 5.92 / 7.09 | 4 804 / 4 480 / 10 648 | 17 584 / 14 565 / 16 918 | 1 211 / 1 181 / 1 084 |
| E1a unanswered last | 2.00 / 1.70 / 2.20 ↓ | 289.6 / 429.4 / 432.2 | 9.29 / 7.61 / 9.58 ↑ | 9 268 / 10 297 / 11 990 ↑ | 21 626 / 25 682 / 25 912 ↑ | 1 205 / 1 175 / 1 074 ↓ |
| E1a, own retries kept | 2.60 / 2.00 / 2.20 | 301.7 / 385.0 / 434.8 | 7.61 / 6.60 / 6.93 | 5 598 / 6 035 / 10 882 ↑ | 14 663 / 17 727 / 16 407 | 1 205 / 1 173 / 1 092 |
| E1b expected progress | 3.30 / 3.40 / 3.40 ↑ | 367.6 / 388.3 / 430.9 | 7.56 / 6.84 / 6.97 | 5 858 / 8 644 / 8 138 | 31 882 / 31 692 / 30 517 ↑ | 1 205 / 1 205 / 1 104 |
| E1b, own retries kept | 4.30 / 3.90 / 4.50 ↑ | 356.5 / 427.7 / 434.5 | 7.48 / 6.73 / 7.87 ↑ | 4 696 / 10 243 / 8 485 | 21 598 / 24 086 / 28 044 ↑ | 1 226 / 1 182 / 1 104 ↑ |
| E1b, in the margin class | 1.60 / 1.50 / 1.90 ↓ | 337.6 / 423.7 / 435.8 | 6.75 / 5.88 / 7.56 | 4 070 / 5 641 / 10 154 | 17 379 / 16 636 / 15 544 | 1 219 / 1 178 / 1 095 |
| E2 leash ½ | 1.10 / 1.10 / 1.20 ↓ | 252.6 / 350.5 / 423.9 ↓ | 4.34 / 4.25 / 4.39 ↓ | 1 085 / 1 551 / 1 710 ↓ | 1 210 / 1 219 / 1 025 ↓ | 1 193 / 1 157 / 1 060 ↓ |
| E2 leash ¼ | 1.00 / 1.00 / 0.90 ↓ | 270.2 / 349.8 / 423.6 ↓ | 3.94 / 3.94 / 3.99 ↓ | 862 / 1 225 / 1 257 ↓ | 1 036 / 948 / 841 ↓ | 1 175 / 1 149 / 1 054 ↓ |
| E2 doubtful ≤ 32 left | 1.40 / 1.70 / 1.40 ↓ | 232.1 / 421.1 / 427.9 | 5.21 / 5.61 / 6.37 ↓ | 2 423 / 4 405 / 6 979 ↓ | 7 284 / 6 609 / 4 821 ↓ | 1 209 / 1 173 / 1 081 ↓ |
| E2 doubtful ≤ 16 left | 1.40 / 1.40 / 1.40 ↓ | 279.4 / 412.8 / 427.7 ↓ | 4.83 / 4.86 / 5.27 ↓ | 1 657 / 2 598 / 4 320 ↓ | 2 528 / 2 732 / 2 943 ↓ | 1 211 / 1 154 / 1 086 |
| cap 32 | 1.50 / 1.70 / 1.40 ↓ | 331.4 / 324.9 / 429.3 | 5.79 / 5.64 / 5.99 ↓ | 1 905 / 3 841 / 6 446 ↓ | 4 309 / 4 646 / 4 513 ↓ | 1 204 / 1 165 / 1 098 |
| cap 16 | 1.20 / 1.30 / 1.30 ↓ | 299.2 / 427.7 / 425.0 ↓ | 5.08 / 4.77 / 5.20 ↓ | 1 508 / 2 971 / 4 549 ↓ | 1 895 / 2 312 / 1 885 ↓ | 1 205 / 1 172 / 1 069 ↓ |

Lost, by cause, seeds in order:

- today: cap 7, failed return 4, return unheard 3; cap 12, failed return 8, return unheard 2; cap 5, failed return 4, return unheard 2
- E1a unanswered last: cap 11, failed return 12; cap 2, failed return 6, return unheard 3; cap 7, failed return 5, return unheard 1
- E1a, own retries kept: cap 10, failed return 9, return seen 1, return unheard 2; cap 4, failed return 7, return unheard 2; cap 4, failed return 7, return seen 1
- E1b expected progress: cap 7, failed return 4, return unheard 5; cap 4, failed return 3, return unheard 1; cap 3, failed return 3, return seen 1, return unheard 1
- E1b, own retries kept: cap 6, failed return 5, return unheard 2; cap 6, failed return 3, return unheard 3; cap 1, failed return 8, return unheard 2
- E1b, in the margin class: cap 7, failed return 14, return unheard 2; cap 3, failed return 3, return unheard 2; cap 12, failed return 9, return unheard 1
- E2 leash ½: cap 82, failed return 2, return unheard 1; cap 70, failed return 1, return unheard 1; cap 82, failed return 1, return unheard 1
- E2 leash ¼: cap 135, return unheard 4; cap 121, return unheard 6; cap 159, return unheard 3
- E2 doubtful ≤ 32 left: cap 19, failed return 5, return unheard 1; cap 11, failed return 5, return unheard 3; cap 10, failed return 5, return unheard 2
- E2 doubtful ≤ 16 left: cap 19, failed return 4, return unheard 3; cap 14, failed return 3, return unheard 4; cap 12, failed return 2, return unheard 4
- cap 32: cap 9, failed return 2, return unheard 4; cap 15, failed return 4, return unheard 3; cap 17, failed return 10, return unheard 4
- cap 16: cap 36, failed return 6, return seen 1, return unheard 1; cap 14, failed return 3, return unheard 4; cap 16, failed return 9, return unheard 2

**Seed-to-seed spread.** The baseline's three seeds deliver 2 491 to
2 527 texts and spend 17 194 to 18 548 s of text air. A change to the rules
sends each seed's search another way, so the same seed under two rules is
not paired closely: order 3, which changes little else, moved seed 1's
deliveries by −42 and seeds 2 and 3 by +2 and 0. A difference of 20
deliveries a seed, about 1 %, is within that noise; one every seed makes
the same way, larger than that, is not.

## 5. The district

| | delivered | in TTL % | lost | air s | s per delivered | no delivery % |
|---|---:|---:|---:|---:|---:|---:|
| today | 444 / 470 | 95.3 / 94.9 | 2 / 2 | 2 075 / 3 805 | 4.67 / 8.10 | 54.3 / 69.1 |
| E1a unanswered last | 448 / 469 | 94.0 / 96.1 | 1 / 4 | 6 418 / 9 182 ↑ | 14.3 / 19.6 ↑ | 83.0 / 85.7 ↑ |
| E1a, own retries kept | 437 / 460 ↓ | 93.5 / 94.4 ↓ | 2 / 3 | 2 571 / 4 029 ↑ | 5.88 / 8.76 ↑ | 64.9 / 78.7 ↑ |
| E1b expected progress | 439 / 460 ↓ | 93.5 / 94.9 | 0 / 2 | 5 421 / 4 507 ↑ | 12.3 / 9.80 ↑ | 82.0 / 74.5 ↑ |
| E1b, own retries kept | 445 / 455 | 93.7 / 94.8 ↓ | 0 / 2 | 3 258 / 4 453 ↑ | 7.32 / 9.79 ↑ | 70.2 / 75.2 ↑ |
| E1b, in the margin class | 442 / 462 ↓ | 94.6 / 93.7 ↓ | 0 / 2 | 1 940 / 4 275 | 4.39 / 9.25 | 53.8 / 74.3 |
| E2 leash ½ | 413 / 439 ↓ | 87.0 / 86.7 ↓ | 27 / 30 ↑ | 1 060 / 1 012 ↓ | 2.57 / 2.31 ↓ | 37.9 / 39.5 ↓ |
| E2 leash ¼ | 395 / 414 ↓ | 82.7 / 83.2 ↓ | 42 / 51 ↑ | 911 / 882 ↓ | 2.31 / 2.13 ↓ | 36.1 / 41.5 ↓ |
| E2 doubtful ≤ 32 left | 446 / 464 | 94.7 / 95.5 | 1 / 3 | 1 859 / 2 351 ↓ | 4.17 / 5.07 ↓ | 48.0 / 48.9 ↓ |
| E2 doubtful ≤ 16 left | 438 / 466 ↓ | 93.5 / 93.7 ↓ | 2 / 6 | 1 604 / 1 846 ↓ | 3.66 / 3.96 ↓ | 49.5 / 51.6 ↓ |
| cap 32 | 435 / 471 | 93.5 / 95.5 | 0 / 2 | 2 071 / 2 337 ↓ | 4.76 / 4.96 | 58.1 / 54.2 |
| cap 16 | 432 / 460 ↓ | 92.9 / 92.1 ↓ | 2 / 7 | 1 675 / 1 916 ↓ | 3.88 / 4.16 ↓ | 46.8 / 58.4 ↓ |


| | after delivery % | never delivered % | copies | copies, top 1 % | top 1 % of air |
|---|---:|---:|---:|---:|---:|
| today | 39.8 / 58.3 | 14.5 / 10.8 | 1.05 / 1.72 | 30.8 / 63.8 | 41.2 / 45.0 |
| E1a unanswered last | 72.7 / 65.6 ↑ | 10.3 / 20.1 | 2.20 / 2.98 ↑ | 93.2 / 124.0 ↑ | 50.9 / 48.6 ↑ |
| E1a, own retries kept | 49.5 / 52.1 | 15.4 / 26.6 ↑ | 1.13 / 1.50 | 32.8 / 46.4 | 44.1 / 45.9 ↑ |
| E1b expected progress | 80.0 / 57.6 | 2.00 / 16.9 | 2.69 / 2.35 ↑ | 80.6 / 70.0 ↑ | 50.1 / 48.1 ↑ |
| E1b, own retries kept | 66.4 / 56.2 | 3.70 / 19.0 | 2.41 / 2.31 ↑ | 47.4 / 52.4 | 32.2 / 39.0 ↓ |
| E1b, in the margin class | 36.7 / 59.8 | 17.1 / 14.6 ↑ | 1.06 / 1.54 | 19.4 / 61.6 ↓ | 26.4 / 53.6 |
| E2 leash ½ | 16.4 / 18.2 ↓ | 21.6 / 21.4 ↑ | 0.66 / 0.65 ↓ | 8.60 / 10.0 ↓ | 8.40 / 7.80 ↓ |
| E2 leash ¼ | 14.7 / 15.7 ↓ | 21.5 / 25.8 ↑ | 0.58 / 0.57 ↓ | 5.40 / 4.80 ↓ | 7.10 / 6.10 ↓ |
| E2 doubtful ≤ 32 left | 38.0 / 34.0 ↓ | 10.0 / 14.9 | 1.01 / 1.06 ↓ | 22.6 / 33.8 ↓ | 24.1 / 32.8 ↓ |
| E2 doubtful ≤ 16 left | 41.7 / 41.1 | 7.80 / 10.6 ↓ | 0.96 / 1.08 ↓ | 17.4 / 22.0 ↓ | 18.4 / 17.1 ↓ |
| cap 32 | 53.9 / 42.6 | 4.20 / 11.6 | 1.17 / 1.19 | 27.4 / 40.6 ↓ | 28.7 / 35.5 ↓ |
| cap 16 | 39.1 / 36.1 ↓ | 7.70 / 22.3 | 1.04 / 1.12 ↓ | 25.4 / 27.0 ↓ | 19.2 / 27.5 ↓ |


| | latency p50 s | p95 s | hops | fetch air s | reply air s | fetches answered |
|---|---:|---:|---:|---:|---:|---:|
| today | 8.30 / 8.10 | 93.8 / 79.4 | 7.89 / 9.14 | 776 / 149 | 1 434 / 769 | 216 / 226 |
| E1a unanswered last | 3.00 / 2.50 ↓ | 64.1 / 85.6 | 13.2 / 13.5 ↑ | 284 / 741 | 4 142 / 1 524 ↑ | 225 / 231 ↑ |
| E1a, own retries kept | 8.40 / 7.80 | 92.4 / 76.2 ↓ | 8.43 / 8.91 | 459 / 368 | 1 365 / 1 116 | 222 / 226 |
| E1b expected progress | 7.70 / 6.00 ↓ | 69.3 / 90.6 | 8.48 / 7.14 | 103 / 864 | 3 833 / 1 347 ↑ | 223 / 229 ↑ |
| E1b, own retries kept | 9.20 / 8.60 ↑ | 85.9 / 121.0 | 6.65 / 6.88 ↓ | 106 / 411 | 859 / 465 ↓ | 224 / 229 ↑ |
| E1b, in the margin class | 8.30 / 8.00 | 87.7 / 76.7 ↓ | 8.14 / 9.37 ↑ | 126 / 263 | 1 264 / 780 | 222 / 225 |
| E2 leash ½ | 8.10 / 8.00 ↓ | 57.5 / 45.2 ↓ | 5.31 / 4.90 ↓ | 108 / 83 ↓ | 127 / 137 ↓ | 210 / 223 ↓ |
| E2 leash ¼ | 8.00 / 7.80 ↓ | 62.7 / 34.6 ↓ | 5.09 / 4.59 ↓ | 91 / 69 ↓ | 105 / 99 ↓ | 208 / 219 ↓ |
| E2 doubtful ≤ 32 left | 8.50 / 8.10 | 99.5 / 83.5 ↑ | 7.78 / 7.70 ↓ | 170 / 152 | 532 / 342 ↓ | 219 / 226 |
| E2 doubtful ≤ 16 left | 8.10 / 8.10 | 91.6 / 78.0 ↓ | 7.17 / 7.18 ↓ | 162 / 110 ↓ | 250 / 182 ↓ | 217 / 227 ↑ |
| cap 32 | 8.40 / 8.00 | 91.4 / 84.2 | 8.43 / 7.45 | 140 / 146 ↓ | 520 / 293 ↓ | 220 / 226 |
| cap 16 | 8.30 / 8.10 | 119.9 / 73.6 | 6.96 / 6.22 ↓ | 125 / 140 ↓ | 233 / 165 ↓ | 217 / 226 |

Lost, by cause, seeds in order:

- today: cap 1, failed return 1; failed return 2
- E1a unanswered last: cap 1; cap 3, failed return 1
- E1a, own retries kept: cap 1, failed return 1; cap 2, failed return 1
- E1b expected progress: none; failed return 2
- E1b, own retries kept: none; return seen 2
- E1b, in the margin class: none; cap 1, failed return 1
- E2 leash ½: cap 26, failed return 1; cap 30
- E2 leash ¼: cap 42; cap 51
- E2 doubtful ≤ 32 left: cap 1; cap 3
- E2 doubtful ≤ 16 left: cap 2; cap 6
- cap 32: none; cap 2
- cap 16: cap 2; cap 7

## 6. With indoor noise 11 dB higher

The city cut with `indoor_mean_db` 21 in place of 10, roofs and streets as
they are. Today's rules at seeds 1 and 2, a cap of 32 at seed 1 only: the
other runs planned here (cap 32 at seed 2, the leash at 32 at both seeds,
and cap 32 with a doubtful copy left 16 in the city and the district) were
held back by the disk, which other work took below the 40 GB this study
was to leave free, and were not run.

| | delivered | in TTL % | lost | air s | s per delivered | no delivery % |
|---|---:|---:|---:|---:|---:|---:|
| today | 1 841 / 1 925 | 91.1 / 93.2 | 79 / 56 | 23 719 / 22 099 | 12.9 / 11.5 | 72.5 / 71.1 |
| cap 32 | 1 843 | 91.1 | 76 | 19 878 | 10.8 | 68.1 |


| | after delivery % | never delivered % | copies | copies, top 1 % | top 1 % of air |
|---|---:|---:|---:|---:|---:|
| today | 39.5 / 51.0 | 33.0 / 20.1 | 1.34 / 1.20 | 46.3 / 42.7 | 40.7 / 46.9 |
| cap 32 | 44.4 | 23.7 | 1.10 | 27.5 | 31.4 |


| | latency p50 s | p95 s | hops | fetch air s | reply air s | fetches answered |
|---|---:|---:|---:|---:|---:|---:|
| today | 8.70 / 8.20 | 549.5 / 500.3 | 6.80 / 6.86 | 14 746 / 20 889 | 51 255 / 54 360 | 833 / 796 |
| cap 32 | 8.00 | 531.2 | 6.26 | 13 267 | 27 059 | 842 |

Lost, by cause, seeds in order:

- today: cap 10, failed return 35, return seen 1, return unheard 33; cap 6, failed return 21, return seen 4, return unheard 25
- cap 32: cap 19, failed return 27, return seen 1, return unheard 29

At seed 1 the cap of 32 delivers 1 843 texts against 1 841, loses 76
against 79, and cuts text air by 16 % and reply air by half; its costliest
1 % carries 31 % of the air against 41 %. With the louder homes most
texts lost end in failed and unheard returns, 69 of today's 79, against 10
at the cap; the cap of 32 moves some of them to the cap (19) and leaves
the deliveries as they were. The saving is half that in the scenario's
noise, and one seed is not enough to say more.

## 7. Seen after doubt (E3)

Today's rules, (text, node) pairs where a hand-over of the text went
unanswered and the node later got seen for it, classed by what was true at
the first such seen:

| run | pairs | delivered already | not yet, no copy made at this node, delivered later | not yet, no copy made here, never delivered | not yet, a copy made here |
|---|---:|---:|---:|---:|---:|
| city 1 | 2 215 | 1 378 (62 %) | 293, 97 texts | 501, 9 texts | 43, 19 texts |
| city 2 | 1 973 | 935 (47 %) | 192, 87 texts | 793, 23 texts | 53, 23 texts |
| city 3 | 1 945 | 1 271 (65 %) | 348, 106 texts | 292, 10 texts | 34, 17 texts |
| district 1 | 282 | 151 (54 %) | 65, 19 texts | 58, 5 texts | 8, 5 texts |
| district 2 | 581 | 392 (67 %) | 110, 24 texts | 70, 5 texts | 9, 5 texts |

Seen after a doubt is no proof that the message arrived: at the first such
seen the text had been delivered in 47 to 67 % of the pairs. In most of the
rest the doubtful hand-over had made no copy at all (its DATA was lost, not
its ACK), and the seen came from a node the same copy had passed. In
the city 87 to 106 texts a seed were delivered later, after such a seen at
a node whose copy may have been the one that delivered them; ending the
copy there would risk those. Only 7 % of all unanswered hand-overs
(city 6.9 to 7.1 %, district 7.6 to 8.5 %) left a copy behind.

## 8. What the figures say

Pooled over the seeds, against today's rules (city: 7 544 delivered,
53 692 s of text air, 7.12 s a delivered text, 71 % of it buying no
delivery, 47 lost; district: 914, 5 880 s, 6.43 s, 64 %, 4):

| | city delivered | air | s per delivered | no delivery | lost | district delivered | air | lost |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| E1a unanswered last | −45 | +71 % | 12.28 | 85 % | +0 | +3 | +165 % | +1 |
| E1a, own retries kept | −40 | +12 % | 7.98 | 76 % | +0 | −17 | +12 % | +1 |
| E1b expected progress | +52 | +70 % | 12.01 | 80 % | −15 | −15 | +69 % | −2 |
| E1b, own retries kept | −16 | +77 % | 12.64 | 75 % | −11 | −14 | +31 % | −2 |
| E1b, in the margin class | −37 | +10 % | 7.86 | 73 % | +6 | −10 | +6 % | −2 |
| E2 leash ½ | −143 | −72 % | 2.06 | 35 % | +194 | −62 | −65 % | +53 |
| E2 leash ¼ | −356 | −76 % | 1.82 | 36 % | +381 | −105 | −70 % | +89 |
| E2 doubtful ≤ 32 left | +4 | −37 % | 4.45 | 58 % | +14 | −4 | −28 % | +0 |
| E2 doubtful ≤ 16 left | −7 | −55 % | 3.19 | 44 % | +18 | −10 | −41 % | +4 |
| cap 32 | +9 | −33 % | 4.75 | 59 % | +21 | −8 | −25 % | −2 |
| cap 16 | −7 | −56 % | 3.13 | 46 % | +45 | −22 | −39 % | +5 |

**Ordering does not shorten a copy.** Every form of E1 costs more airtime
or the same, and none delivers more beyond the noise. A copy whose message
has arrived is answered seen by the nodes the first copy passed and tries
every candidate at every relay it reaches; the order in which it tries them
does not change how many it tries, and only the cap ends it
(`docs/two-way-neighbours-2026-12-10.md` found the same for ranking by
noise). Two forms do harm, each every seed the same way:

- *Moving on after one unanswered hand-over* (E1a) makes copies: 1.77,
  0.99 and 1.41 a text against 0.96, 0.89 and 0.89, and 61 to 88 in the
  costliest 1 % against 39 to 49. Today the second and third hand-overs to
  the same neighbour are what join two copies again: if the neighbour did
  take the message, a retry is a retransmission there and is answered with
  the same taking ACK, which may get through. A message that goes to its
  next candidate instead leaves the first copy standing and makes a second.
  Keeping a message's own retries (order 3) takes most of that harm away,
  and what is left is no gain.
- *Leaving the margin class* (E1b, orders 2 and 4) sends messages to
  neighbours heard without margin whenever their distance outweighs the
  lower share, and nearly doubles the copies. Kept within the margin class
  (order 5) it changes little: it only reorders neighbours that today rank
  by distance among those with margin.

**A leash on doubt alone is too blunt.** Only 7 % of unanswered hand-overs
leave a copy; the other 93 % lost their DATA, and the message kept is the
only one. Halving its budget at every new neighbour that does not answer
falls on every search across weak links, legitimate or not, and compounds
along the search: the texts lost at the cap go from 24 to 234 in the city.
The airtime it saves, three quarters, is bought with 143 of 7 544 deliveries
in the city and 62 of 914 in the district, which the first rule forbids.

**A bounded budget is what works.** Capping what a doubtful copy keeps at
32 wrong hops, or capping every message at 32, cuts the city's text air by
a third and the district's by a quarter, takes the costliest 1 % from about
60 % of all text air to about 45 %, and halves the copies in that 1 %. The
deliveries move +4 and +9 in the city and −4 and −8 in the district, inside
the seed-to-seed noise, and the share delivered within the TTL moves by
less than a point either way.
What the cap costs is texts ended at it rather than still searching at
the end of the run: 14 and 21 more lost in the city, where today 227
texts are still in flight at the end and with these 220 and 214. People
write a few more texts when more are delivered, so the counts are not of
the same texts: of those written, today delivers 96.40 % in the city and
both forms 96.31 %, a difference of seven texts in 7 840. The two tend to
differ in where the saving falls, though not on every seed: the cap on
every message also shortens the searches for a home nobody reaches (the
"never delivered" share), the leash mostly the searches after a delivery.
Going to 16 takes the saving to 55 % in the city and begins to cost deliveries in the
district (−10 with the leash, −22 with the cap) and texts lost at the cap
in the city (+45 with the cap).

Fetches and replies follow the texts: with a cap of 32 the city's reply
air falls from 14 565–17 584 s a seed to 4 309–4 646 s, with the
leash at 32 to 4 821–7 284 s, and the
fetches answered are within a few of today's.

**Seen after doubt (E3) cannot end a copy**: section 7.

## 9. What was not measured

- **Addresses.** Senders get their destination's address by an oracle: few
  texts go to a stale address. A stale address makes a search for a place
  nobody reaches, which the cap ends; a shorter cap ends it sooner, so
  stale addresses would favour the cap and the leash more than here.
- **Links.** Mean links are the same both ways; only the noise at each end
  differs. Real boards differ in power out and antenna, which adds one-way
  links that the simulator lacks and that make more copies.
- **Fading.** The simulator's lopsided links stay lopsided for the whole
  run; a real link fades and recovers, so a retry later is worth more in
  the field than here, and a doubt less telling.
- **Map edges.** The cuts are 4 and 2.8 km². A copy that searches to the
  cap stops after a number of wrong hops wherever it is, but near an edge a
  search runs out of relays sooner; how many deliveries a shorter cap costs
  in a city without edges, where a genuine search may need more wrong hops
  round a large gap, is not measured. S4 at 28 km² was not run.
- **Traffic.** One rate, the scenario's. A cap that saves airtime matters
  more at higher traffic; that it delivers as much there is not measured.
- **E1c** needs a field no frame has and was not measured.
- **The count of copies** comes from the long-search study's logs and
  misses copies made otherwise, by a lost record.

## Reproducing

Branch of this note: the scratch commits after `69ada55e`, with switches
from the environment: `BARK_ORDER` (1 unanswered last, 2 expected progress,
3 as 1 with own retries, 4 as 2 with own retries, 5 as 4 in the margin
class), `BARK_LEASH` (2 or 4 divide what is left; from 100, at most
leash − 100 left), `BARK_CAP` (the wrong-hop cap). Scripts in the session's
scratch directory, `cures/`: `run.sh` and `job6.sh` run one case with the
long-search logs, `texts.py` (from `long/`) makes the per-text table,
`summ.py`, `agg.py` and `md.py` the figures, `e3.py` section 7.
