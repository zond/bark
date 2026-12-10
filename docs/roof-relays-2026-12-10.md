# How many roof relays a town needs

2026-12-10. The simulator's city scenarios had 1.9 relays per km² on roofs, the
density that covers people outdoors. This note finds the density at which 90 %, and
if it can be had 95 %, of the texts arrive when indoor nodes hear noise, and sets
the scenarios' baseline from it.

## What was assumed

| | figure | from |
|---|---|---|
| sensitivity | −117 dBm | measured on the boards, 2 dB short of the datasheet |
| a frame on the next channel, and the one after | 18 dB and 30 dB down | measured on the boards |
| a roof's link to a node outdoors | 10 dB less loss | a roof node was heard 1.5 km away on an open shore; the model without it gives 750 m |
| noise on a roof and in the street | 2 dB and 3 dB over thermal | man-made noise as given for a town in this band |
| noise indoors | none, 4, 10 or 16 dB over a board's own floor | measured in one house on 2026-10-31, below |
| spread of the noise over nodes, and over a node's channels | 6 dB and 2 dB | assumed |

The noise a board reads, as the median of its readings on a channel, in one house on
2026-10-31:

| place | reading |
|---|---|
| shut in a metal jar, on its cell: the board's own floor | −100 dBm |
| the far end of the house from the desk | −95 to −96 dBm |
| 1.5 m from a laptop | −95 dBm |
| half a metre from the desk, on its cell | −100 dBm |
| on a desk of electronics | −77 to −90 dBm |

So a node put away from electronics hears 4 to 5 dB of noise, and one on a desk
beside a computer 10 to 23 dB.

The house stands in a suburb. Man-made noise in a city centre is given as about 4 dB
above a residential area's, so a flat in a city is taken to hear 10 dB: the 5 dB
measured, the 4 dB, and something for the neighbours' electronics, which is not
measured.

A fixed relay, on a roof or a household's node indoors, stands where it reaches the
mesh with 6 dB to spare (`docs/simulator-design.md`, "Siting"): its owner tries
another place when it does not, ten at the most. People's own nodes, which relay
while they are on USB power, stand where their people are.

## What was run

Each scenario with 1.9, 4, 8, 16 and 32 roof relays per km² and each indoor noise;
the other relays and the people as they were. The figure is the share delivered of
the texts written at least a delivery TTL, one hour, before the run's end.

A 4 km² cut of the city (`review-s4-small.toml`), six seeds, about 2 700 texts a run:

| indoor noise | 1.9 | 4 | 8 | 16 | 32 |
|---|---|---|---|---|---|
| none | 99.2 | 99.3 | 99.4 | 99.5 | 99.4 |
| 4 dB | 95.2 | 96.3 | 96.8 | 98.3 | 98.5 |
| 10 dB | 91.8 | 94.3 | 95.4 | 97.4 | 97.1 |
| 16 dB | 85.7 | 88.6 | 91.9 | 94.2 | 93.5 |

The district (`district.toml`), six seeds, about 475 texts a run:

| indoor noise | 1.9 | 4 | 8 | 16 | 32 |
|---|---|---|---|---|---|
| none | 97.7 | 97.8 | 97.5 | 98.2 | 98.1 |
| 4 dB | 96.5 | 95.6 | 96.3 | 96.8 | 96.7 |
| 10 dB | 91.7 | 92.1 | 93.7 | 94.4 | 94.4 |
| 16 dB | 78.4 | 78.0 | 82.4 | 86.0 | 88.8 |

The full-size scenarios at 16 per km², one seed:

| scenario | texts | 10 dB | 16 dB |
|---|---|---|---|
| `strip.toml` | 60 000 | 95.8 | 92.1 |
| `s4-capacity.toml` | 18 000 | 96.1 | 92.1 |
| `dark-groups.toml` | 3 200 | 93.8 | 85.5 |
| `dense.toml` | 19 000 | 91.2 | 73.7 |

## What it says

- The indoor noise decides more than the roofs do. With none, 1.9 roof relays per
  km² deliver 99 %.
- 90 % is met from 1.9 per km² with up to 10 dB of indoor noise, and from 8 per km²
  with 16 dB. 95 % needs 8 per km² with 10 dB and is just missed with 16 dB.
- Beyond 16 per km², one roof relay in a square of 250 m, nothing is gained.
- With too few roofs, households find no place that reaches the mesh: at 1.9 per
  km², 0.2 % of the fixed relays with 10 dB of noise and 2 % with 16 dB.
- Noise costs time and airtime where it does not cost texts. In the 4 km² at 16 per
  km², 90 % of the texts arrive within a minute with no noise, 82 % with 10 dB and
  75 % with 16 dB, on 3 and 6 times the airtime.
- The district and the dense scenario stay lower for a cause no roof mends. A
  person's node on USB power relays and gives out an address where its person
  happens to be, and in a noisy room it may not reach the mesh: 7 to 18 % of the
  district's texts with 10 and 16 dB involve such a node. Whether such a node
  should relay is a question for the protocol.

## The baseline

The city scenarios have 16 roof relays per km², 10 dB of indoor noise with a spread
of 6 dB over the nodes, the measured radio figures and fixed relays sited with 6 dB
to spare. `s4-sparse.toml` keeps 1.9 per km² and no noise, as the sparse case. The
noise indoors rests on one house in a suburb; a flat in a city is to be measured.
