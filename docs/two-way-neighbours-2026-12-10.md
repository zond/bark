# A neighbour is trusted once it has answered

*2026-12-10, rewritten 2026-12-11. A protocol change in the making
(contributor guide, "Changing the protocol"). Step 1, the list of changes,
is below, cleared by the user in outline 2026-12-11; step 2, the
specification's text, is next. Nothing is built outside a scratch checkout.*

## What goes wrong

A node takes another as a neighbour when it hears its heartbeat, and judges
the link by its own noise floor. Noise differs from node to node: on a desk
we measured −84 to −94 dBm where the radio's own floor is −118 dBm
(2026-12-09; `bench-noise-2026-11-20.md` for an earlier reading), and the
simulator gives an indoor node 10 ± 6 dB over a roof's 2 dB. A quiet node
therefore hears a noisy one that cannot hear it, and hands messages to it.

Measured in the city scenario (`review-s4-small`, 762 relays and 2 857
sleepy nodes on 4 km², 105 minutes), seed 1:

| noise | airtime | DATA frames | delivered |
|---|---|---|---|
| the scenario's: each node its own | 47 400 s | 220 000 | 96.9 % |
| the same at every node, 6 dB | 17 300 s | 45 500 | 97.9 % |
| none | 14 100 s | 30 600 | 98.8 % |

With the scenario's noise:

- One DATA frame in three is received.
- 22 % of the hand-overs get no frame through. A neighbour is given three
  hand-overs of three attempts before it is demoted, so each is tried up to
  nine times. They take 64 % of the DATA airtime. In 85 % of them the
  link's strength is under what the receiver needs with its noise.
- 1 % of the messages take 64 % of the messages' airtime. A sender that
  does not hear the ACK of a DATA that was taken hands the message to
  another relay as well. The second copy searches for a destination that
  has the message already and that few relays reach: the heaviest message
  was delivered after 8 s and then cost 8 459 frames sent by 376 nodes.

## The change

A node already knows which neighbours hear it: those that have answered
(specification, "Neighbour table": an ACK to its hand-over, or a DATA the
neighbour addresses to it). One that has not answered gets one hand-over
before it is demoted, where it now gets three.

For each thing, how it is and how it will be.

| | is | will be |
|---|---|---|
| a neighbour's entry | does not keep whether the neighbour has answered | keeps it: set by the first answer, held while the entry lives |
| demotion of a neighbour that has answered | after three failed hand-overs in a row | the same |
| demotion of a neighbour that has not answered | after three failed hand-overs in a row | after the first |
| a hand-over | three attempts | the same |
| a demoted neighbour | ranks behind the others; demoted until it answers or 390 s pass; evicted first | the same: one that never answered gets one more hand-over every 390 s |
| a sleeping node's anchor | demoted after three failed hand-overs | the same, answered or not |
| packets on the air | | no change |

A return goes to a relay that handed the message here, which has therefore
answered: returns are as today.

## Measured

In a scratch checkout, the city at its own traffic, four times and eight
times that; four seeds each; the difference from today's with its standard
error:

| traffic | airtime | texts delivered | dropped | sleepy nodes never anchored | latency, 90th percentile |
|---|---|---|---|---|---|
| ×1 | 59 500 → 51 400 s | 2 520, −24 ± 8 | +4 ± 3 | 50, +4 ± 2 | 104 → 88 s |
| ×4 | 86 800 → 79 000 s | 9 870, −28 ± 45 | +10 ± 3 | 52, +3 ± 1 | 158 → 127 s |
| ×8 | 128 500 → 101 900 s | 18 420, +438 ± 142 | −12 ± 10 | 55, −2 ± 2 | 221 → 182 s |

- At the scenario's own traffic 22 ± 7 fewer texts are begun, and of those
  begun the same share is delivered. Why four more sleepy nodes get no
  anchor is not yet known.
- At eight times the traffic fewer texts are refused at their origin, and
  2.4 % more are delivered.
- A sleepy node's radio draws 0.03 to 0.07 mA less.

## Measured and not taken

**The noise floor in the heartbeat.** One byte in every heartbeat; a node
whose heartbeat is weaker than the margin over the higher of the two noise
floors is no neighbour. Between relays it saved 19 to 28 % of the airtime,
delivered no more at any traffic (−30 ± 13, −137 ± 65, +162 ± 275),
dropped more (+6, +33, +69) and left 20 more sleepy nodes without an
anchor. For every node it saved 40 % and delivered 6 % less. It also needs
every node to transmit at the same power.

**One attempt for a neighbour that has not answered.** Airtime 19 to 27 %
less, but a good neighbour whose first ACK is lost is passed over: the
90th percentile of latency rose 31 s at the scenario's traffic.

**Ranking by the neighbour's noise floor**, all neighbours still used: no
gain, as a search tries every neighbour in the end.

## On the boards

The change adds no threshold. To be seen on the desk before it lands: two
boards, one in so much noise that it does not hear the other; the frames
the quiet one sends it for one message, nine as it is and three with the
change; and that the first answer, once the noise is taken away, gives the
neighbour its three hand-overs.

## To decide

1. **Whether "has answered" is kept over a restart** with the stored
   neighbour table, or begins unset. Settled with the specification's text.
2. **The four sleepy nodes** that get no anchor at the scenario's traffic:
   looked into before the code is planned.
