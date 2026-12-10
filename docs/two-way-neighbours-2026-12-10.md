# A neighbour is a node that hears us too

*2026-12-10. A protocol change in the making (contributor guide, "Changing
the protocol"). Step 1, the list of changes, is below, cleared by the user;
step 2, the specification's text, is next. Nothing is built outside a
scratch checkout.*

## What goes wrong

A node takes another as a neighbour when it hears its heartbeat, and judges
the link by its own noise floor. Noise differs from node to node: on a desk
we measured −84 to −94 dBm where the radio's own floor is −118 dBm
(2026-12-09; `bench-noise-2026-11-20.md` for an earlier reading), and the simulator gives an indoor node
10 ± 6 dB over a roof's 2 dB. A quiet node therefore hears a noisy one that
cannot hear it, and hands messages to it.

Measured in the city scenario (`review-s4-small`, 762 relays and 2 857
sleepy nodes on 4 km², 105 minutes), seed 1:

| noise | airtime | DATA frames | delivered |
|---|---|---|---|
| the scenario's: each node its own | 47 400 s | 220 000 | 96.9 % |
| the same at every node, 6 dB | 17 300 s | 45 500 | 97.9 % |
| none | 14 100 s | 30 600 | 98.8 % |

With the scenario's noise:

- One DATA frame in three is received.
- 22 % of the hand-overs get no frame through, each tried up to nine times.
  They take 64 % of the DATA airtime. In 85 % of them the link's strength
  is under what the receiver needs with its noise.
- 1 % of the messages take 64 % of the messages' airtime. A sender that
  does not hear the ACK of a DATA that was taken hands the message to
  another relay as well. The second copy searches for a destination that
  has the message already and that few relays reach: the heaviest message
  was delivered after 8 s and then cost 8 459 frames sent by 376 nodes.

## The change

For each thing, how it is and how it will be.

| | is | will be |
|---|---|---|
| heartbeat | does not say how well its sender hears | carries its sender's noise floor on its home channel, one byte, in every heartbeat: a relay's, a burst's and a sleepy node's beat |
| a link's strength the other way | not known | taken as the strength heard: the path loses the same both ways and every node transmits at the same power, which the specification will state |
| the limit | the margin, 4.1 dB over the hearer's noise floor | the margin over the higher of the two nodes' noise floors |
| a heartbeat under the limit from a node not in the table | makes a neighbour without margin | makes none |
| a neighbour whose averaged strength falls | stays, without margin, a next hop when no other is left | is removed 6 dB under the limit; between the two it stays and is a neighbour as any other |
| "without margin" | a rank in the next hop's order and a count in the heartbeat's status | gone |
| a sleeping node's anchor | its entry is never removed | the same |
| a sleepy node and the relays it hears; a relay and the sleepy nodes that beat to it | judged by the hearer's noise floor; first anchor chosen without the margin | the same |
| what only listens: an update's pieces, the position check, the busy estimate | read any heartbeat or frame heard | the same |

The second copies get no rule of their own: they fall with the one-way
links (the heaviest message, 943 s of airtime, becomes 135 s).

## Measured

In a scratch checkout the simulator gave each node the others' noise floors
as their heartbeats would. Four seeds of the city, means:

| | airtime | texts begun | delivered | sleepy nodes never anchored | listens for the anchor |
|---|---|---|---|---|---|
| today | 59 500 s | 2 612 | 2 520 | 50 | 307 |
| senders rank by the limit, and use every neighbour | 70 400 s | 2 592 | 2 493 | 52 | 302 |
| each heartbeat tested alone | 34 600 s | 2 442 | 2 309 | 199 | 770 |
| averaged; removed at the limit | 32 200 s | 2 446 | 2 294 | 208 | 258 |
| averaged; removed 3 dB under | 35 800 s | 2 449 | 2 331 | 203 | 255 |
| **averaged; removed 6 dB under** | 36 000 s | 2 463 | 2 361 | 199 | 258 |
| the same, between relays only | 46 600 s | 2 587 | 2 479 | 88 | 261 |
| limit 2 dB lower; removed 4 dB under that | 40 000 s | 2 546 | 2 441 | 114 | 275 |

- Ranking is not enough: a search tries every neighbour in the end.
- A heartbeat tested alone fails in a fade, and a sleepy node then counts
  its anchor's heartbeat missed.
- Removing at the limit forgets a relay whose message is held, and the
  return to it fails: 46 messages dropped so in seed 1, against 7.
- "Between relays only" leaves a sleepy node and the relays it hears, and a
  relay and the sleepy nodes it hears, as today.

## Decided

*The user, 2026-12-10.* The rule holds between relays, and between a relay
and a node in anchorless mode. A sleepy node and the relays it hears, and a
relay and the sleepy nodes that beat to it, stay as they are: deliveries
come before airtime. The thresholds are checked on boards where that can be
done.

Eight seeds of that form, a lone sleepy node hearing relays as today,
against today's, the difference with its standard error:

| | today | with the rule | difference |
|---|---|---|---|
| airtime | 56 700 s | 43 400 s | −13 300 ± 1 600 s |
| texts begun | 2 626 | 2 597 | −29 ± 10 |
| texts delivered | 2 525 | 2 488 | −37 ± 9 |
| dropped | 15.8 | 21.6 | +5.9 ± 2.9 |
| latency, 90th percentile | 106 s | 85 s | −21 ± 7 s |
| sleepy nodes never anchored | 50 | 77 | +26 ± 3 |
| a sleepy node's radio | 0.432 mA | 0.423 mA | −0.010 ± 0.006 |

The texts not delivered are mostly texts not begun, by people whose node
got no anchor. In the experiment a relay ignores the burst of a sleepy node
without an anchor when it is under the limit, and so does not answer it;
the specification's text will have a relay answer every ping as now, and
this is measured again as built.

## On the boards

What the simulator cannot settle, to be measured before the change lands:

1. **The same strength both ways.** Two boards at the same power, the link
   weakened in steps: the strength each reads of the other's frames, which
   the rule takes as equal.
2. **The limit.** One board in more noise than the other, as beside a power
   supply on the desk: at each step, each board's noise floor as it would
   send it, and the share of full-length DATA received each way. The limit
   is right if frames get through where the strength clears 4.1 dB over the
   noisier board's floor and fail under it.
3. **The floor a node tells.** The floor a board measures against the noise
   put on it, and how fast it follows a change.
4. **The 6 dB.** The averaged strength of a steady link over hours, as of
   the roof's relay at the desk: how far it wanders says how far under the
   limit a neighbour may fall before it is no neighbour.

## To decide

1. **The byte's place in the heartbeat** and its unit, settled with the
   specification's text.
2. **The 6 dB** between taking a neighbour and removing it: measured at 0,
   3 and 6 in the simulator; the boards' fourth measurement decides.
