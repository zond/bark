# A neighbour is trusted once it has answered

*2026-12-10, rewritten 2026-12-11, closed 2026-12-12. A protocol change
considered (contributor guide, "Changing the protocol"), measured in a
scratch checkout, and not taken: the user decided on 2026-12-12 to keep
today's rule, which keeps trying. The specification's text for it is on the
branch `trusted-neighbours`, unmerged.*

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

## The change considered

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

## Measured

In a scratch checkout, the city at its own traffic, four times and eight
times that; eight seeds each; the difference from today's with its standard
error. "Last" is the change as the table states it. "Banned" adds that a
demoted neighbour that never answered is not chosen at all, unless it is
the message's destination or a sleeping node's anchor.

| traffic | today's airtime | last: airtime | delivered | dropped | banned: airtime | delivered | dropped |
|---|---|---|---|---|---|---|---|
| ×1 | 57 000 s | −13 % | 2 524, 0 ± 6 | 15, +2 ± 2 | −31 % | −2 ± 4 | +9 ± 1 |
| ×4 | 84 600 s | −6 % | 9 882, −30 ± 23 | 44, +21 ± 5 | −30 % | −19 ± 23 | +48 ± 8 |
| ×8 | 123 100 s | −13 % | 18 534, +269 ± 54 | 93, +4 ± 7 | −34 % | +482 ± 68 | +59 ± 15 |

- Banned, the 90th percentile of latency falls 25 to 57 s and a sleepy
  node's radio draws 11 to 20 % less; last, both move little.
- The tries at demoted neighbours when no other is left therefore take
  about a fifth of the airtime, and save some tens of texts in a run.
- Banning every demoted neighbour, answered or not, saves a little more
  airtime and drops more still (+15, +72, +141).
- The sleepy nodes without an anchor do not differ.
- An earlier, larger figure for "last" (9 to 21 %) came of an experiment
  that also lengthened the first ban.

## Where the DATA airtime goes

Today's code, the city, three runs (two at its own traffic, one at four
times it), every DATA frame put to its hand-over and the hand-over to its
end, as shares of the DATA airtime:

| the hand-over | share | frames each |
|---|---|---|
| taken | 14 to 21 % | 1.3 to 1.5 |
| answered seen | 10 to 13 % | 1.4 to 1.7 |
| received, no ACK heard | 8 % | 6.0 to 6.6 |
| not received: a neighbour with no failure counted | 38 to 46 % | 7.9 to 8.1 |
| not received: a neighbour that failed before | 11 to 15 % | 5.5 to 6.2 |
| not received: a demoted neighbour | 7 to 10 % | 3.0 |

- Three fifths of the airtime goes to neighbours that receive nothing,
  most of it in the first tries at one.
- The heaviest 1 % of the messages take 64 to 68 % of the frames, each
  sent by about 200 nodes; their frames divide as all frames do, with a
  little more answered seen.
- Of the texts delivered, 99 % had made 14 wrong hops or fewer; 0.3 %
  arrived after more than 32 (the cap is 64).

## Decided

Today's rule stays. A dropped text is a fault and airtime is a cost; the
ban doubles the drops at the scenario's traffic, and "last" saves little.
The simulator's one-way links stay one-way for a whole run, where a real
link fades and recovers, so trying again is worth more in the field than
these runs show. The second copies after an unheard ACK and the searches for a place
nobody reaches are bounded by the records and the wrong-hop cap, and are
accepted (the user, 2026-12-12). To look at again with figures from a
deployment: the fifth of the airtime that goes to last tries, and the
wrong-hop cap.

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
