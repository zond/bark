# The simulator made realistic where it counts: the plan, 2026-12-09

The user's question of 2026-12-09, what an out-of-reach node gains by keeping its
anchor, showed that the simulator hands every sender the destination's address as of
the instant of sending. A decision on the anchor's rules had been proposed on a loss
that came from it. The whole simulator was then read for what it knows that a node
could not, what it leaves out, and what its figures hide. This note holds what was
found and the plan to mend it. Nothing here changes the protocol.

## What was found

**It knows what a node could not.**

1. Addresses (`sim.rs`, `address_of`). A sender gets a sleepy node's anchor as of the
   instant of sending, and the node's own position the instant it turns anchorless,
   even out of reach. By the specification a sender learns an address from an earlier
   message, a card or a directory.
2. Positions. Every core is built with its true position, so no scenario holds a node
   without a place.

**It leaves out.**

3. Every text goes to a stranger drawn uniformly, and nobody replies: no address
   could have been learnt.
4. A node out of reach originates nothing, and the text is not counted.
5. Links are the same both ways, the noise is thermal everywhere, and the large
   scenarios have no foreign transmitter.
6. Listen-before-talk never misses; the next channel is rejected by 60 dB, a figure
   not measured at our spacing; the capture margin is SF7's.
7. The steady state seen is an hour at most.

**Its figures hide.**

8. Delivered % counts a text still under way at the end as lost, and a text skipped
   because its sender's application still held the last one leaves the count.
9. Latency percentiles are over delivered texts only.
10. "Sleepy nodes listen" counts a person's node while it relays on USB.
11. Two variants on one seed share placement, links and traffic times, not the draws
    of each reception.

## The plan

Each piece is the simulator's alone and is checked by its own tests; the scenarios'
figures change with pieces 1 to 3, and are recorded before and after.

**Piece 1: counting, senders out of reach, places.**

- Beside the headline: delivery over the texts originated at least a delivery TTL
  before the end; the share of all those texts delivered within 60 s, 300 s and
  600 s; skipped texts counted in the summary's first line.
- Listening and radio current of sleepy nodes counted only while a node is sleepy and
  on.
- A person out of reach writes as any other: the text waits in the application's one
  place and is counted.
- `[places] none = 0.1`: that share of the sleepy nodes placed indoors boots with no
  place, as a board whose person set no point on the map. A walker among them gets
  its place from its first fix under the sky.

**Piece 2: contacts, replies and the addresses they teach.**

- Each person has 10 contacts, drawn once from the run's seed: 7 among the people
  placed within 1 km, 3 anywhere; being a contact is mutual.
- Half of a person's texts are replies: a text delivered to a person is answered with
  probability one half, 20 to 120 s later, to its sender. The Poisson rate of the
  texts a person begins is halved, so that the load stays the scenario's.
- Every text carries its sender's address then, as the payload does
  (phone-link.md, "The payload"): the address of the node the sender writes from.
- A sender uses for a contact, in this order: the contact's home address, if they
  have a home (piece 3); else the address in the latest text of that contact
  delivered to the sender; else the address on the contact's card, which both hold
  from the moment the later of the two was first anchored. A sender with none of
  these for a contact writes to another.
- The summary counts the texts sent to an address that was no longer the
  destination's, by how old it was, and what became of them.

**Piece 3: homes.**

- A third of the people have a home (phone-link.md, "Mailbox"): the nearest node
  placed as a relay within 300 m that still has a free record of its eight; a person
  with none in reach has no home.
- A text to a person with a home goes to the home's address and is kept in its ring.
- The person fetches, as on their act: at times drawn from an exponential of mean
  15 min, and 30 s after their node comes back into reach. The fetch carries the
  address of their node then, and the home answers there, by the node's real code.
- A text is delivered when the person's application has it: straight, or as a
  reply's item. Latency counts from when the sender wrote it.
- The summary gives the texts kept at homes, fetched, and still unfetched at the end,
  and the fetches' and replies' airtime.

**Piece 4: more certainty a minute.**

- Each reception's draw is a function of the run's seed, the frame (its sender and
  the sender's count of frames) and the receiver, in place of a stream per receiver:
  two variants then share the draw wherever they send the same frame.
- `scripts/simrun.py`: runs a list of scenarios on a list of seeds for two or more
  builds, within a limit of processes and memory, and prints each figure with its
  mean and spread over the seeds, and each difference between builds paired by seed.
- A profile of `district`, `s4-capacity` and `strip`, by function and by event kind,
  written here, before anything is made faster.

**Piece 5: the radio's figures, on the boards.** Rejection of the next channel at
125 kHz, how often a listen-before-talk misses a frame and sees one that is not
there, the capture margin at SF5, and a week of the band's noise and foreign traffic
from a node's sweep. Planned apart, with the bench. The simulator takes them as they
come: `cad_miss_probability` and `cad_false_busy_probability` in `[radio]`, and in
`[noise]` each node's rise over the thermal floor, drawn once per node from a normal
by its site (`mean_db`, `sigma_db`, `indoor_mean_db`, `outdoor_mean_db`,
`rooftop_mean_db`) and per channel (`channel_sigma_db`), which its reception,
sensitivity, readings and busy threshold use (`docs/simulator-design.md`, "Noise").
All are 0 until measured.

The boards' first measurements of the next channel, 2026-12-09, at strong levels
on a desk: a 255-byte frame reads 17 to 18 dB down on the next channel, 30 dB two
channels away, 45 dB three away; a receiver one channel off a sender at −27 dBm and
10 % duty started 200 to 260 receptions in 45 s, with 24 to 36 header errors, 7 to 16
CRC errors and one frame whole; frames of nodes on the next channel were received
25 to 28 dB below their level on their own channel, SNR 0 to 1, a third with bit
errors; a wanted 8-byte frame at −36 dBm lost a fifth to a third of the frames a
255-byte one at −34 dBm on the next channel overlapped, by false locks, and almost
none two channels away. The simulator's research model of it, `neighbour_lock`
with `neighbour_header_fail` and `neighbour_decode`, is off by default
(`docs/simulator-design.md`, "Locks to a neighbouring channel"). These are figures
at strong levels; they are to be repeated at the levels of the field before any
scenario takes them.

**Piece 6: the engine, by what the profile shows.** A change of the engine alone
leaves every run's output the same byte for byte.

**Afterwards.** Each bench scenario is also run in the simulator and its timings
compared with the boards', as a test (`docs/simulator-design.md`, "Validation of the
simulator itself").

## Done

(each step is written here as it is done)

**Piece 4, 2026-12-08.**

*Shared luck.* A reception's loss budget is a function of the run's seed, the sender,
the sender's count of frames sent before it and the receiver; a CAD's draw of the
seed, the node and its count of checks (`rng::uniform_at`). Two tests run a variant
that changes one node's frames half-way and check, frame by frame, that every other
reception and check draws as before; both fail on the per-receiver streams. No
scenario test's exact figure changed. On `district`, seeds 1 to 6, with
`hop_attempts` 4 against 3, the standard deviation of the difference paired by seed:

| figure | per-receiver streams | shared luck |
|---|---|---|
| delivered % | 0.49 | 0.31 |
| delivered %, settled | 0.77 | 0.72 |
| latency p90, s | 3.1 | 1.7 |
| airtime, s | 87 | 102 |

The gain is real but small: each node's core draws from its own stream, and once
the change moves a node's timers its frames are no longer the same n-th frames, so
the runs part anyway; six seeds give a standard deviation to about ±40 %.

*`scripts/simrun.py`* runs builds (binaries or revisions) over scenarios and seeds,
with changes of scenario keys or environment per build, resumes, schedules by each
scenario's measured peak memory, and prints each figure's mean and spread per build
and each pair's difference by seed with its standard error. The table above is its
output.

*Noise per node* (`[noise]`) and `cad_false_busy_probability`: piece 5, above. With
everything 0 every output file of `s2-block` and `district`, seed 1, is the same byte
for byte.

*Profile*, release build with symbols, `perf` by symbol (inlining hides callers,
so the radio's helpers were marked not to inline in a measuring branch,
`sim-luck-profile`, not to be merged), counters per event kind and per arrival:

| | district, seed 1 | s4-capacity, seed 1 |
|---|---|---|
| nodes, links | 2027, 191 k | 20 269, 2.29 M |
| simulated, wall | 1800 s, 25.6 s | 6300 s, 293 s |
| peak memory | 240 MB | 2.28 GB |
| events: heap, core wakeups, core calls | 4.7 M, 2.8 M, 6.1 M | 11.2 M, 5.2 M, 18.8 M |
| largest kinds | excursion end 2.2 M, RSSI read 1.9 M, air start and end 0.25 M each | excursion end 4.7 M, RSSI read 3.3 M, air start and end 1.43 M each |
| frame arrivals | 45.2 M | 762 M |
| at a receiver on a channel 3 or more away | 63 % | 52 % |
| on a channel 1 or 2 away | 26 % | 22 % |
| dark | 3.5 % | 17 % |
| receiving duty-cycled | 2.8 % | 8.2 % |
| listening on the channel (locked) | 4.3 % (0.3 %) | 1.3 % (0.05 %) |
| deaf | 0.2 % | 0.01 % |
| time: the core | 48 % (missed heartbeats 16 %, timers 8.5 %) | 13 % |
| time: a frame's power at each link, fading | 8 % | 15 % |
| time: walkers' links | 7.5 % | 18 % |
| time: `arrive` | 7.5 % | 17 % |
| time: `remove_arrival`, `settle`, `rate_changed`, curve | 9 % | 14 % |
| time: `air_start`, `air_end` | 4.6 % | 8 % |
| time: queue, delivery, bookkeeping, libc | 12.5 % | 13 % |
| memory: cores (100.7 kB each) | 204 MB | 2.04 GB |
| memory: links (12 B a link, 156 B a pair) | 17 MB | 205 MB |

In the city the time goes to handing every frame to every stored link: its faded
power is worked out and an arrival placed and removed at each receiver, though only
1 to 4 % of them listen on its channel; three quarters are on another channel or
dark. Placing arrivals only at receivers on the channel or the two beside it, and
finding the frames on the air on a channel when a node starts to read it (an RSSI
reading, a listen-before-talk, a retune), would cut `arrive`, `remove_arrival` and
most of the power and fading work for those receivers: about 40 % of s4's time and
20 % of district's. The walkers' links, worked out afresh for each frame, are the
next 18 % in s4; kept per walker between the 10 s rebuilds of their grids, perhaps
10 %. In the district the core leads: every call scans its 256 neighbour places for
heartbeats missed and works out every timer, 25 % of the time; an index of the next
slot's edge would cut most of it, but that is a change of the core the firmware runs
too. Memory is the cores' fixed tables, the same for a sleepy node as for a relay:
90 % of s4's; only a core of smaller tables for sleepy nodes would change it.

**Piece 6, the engine, 2026-12-09.** A frame's power is worked out only at the
receivers that hear its channel: those resting or reading within two channels of
it, and observers. The others are told it is there without its power, which is
worked out from its link and the fading step it reached the air at if they come
to hear the channel while it is on. They keep it among their signals, because the
order the signals are summed in is part of the result: dropping it would reorder
the others' sums by the last bit. Every output file of `s2-block`, `s3-interferer`,
`district` seeds 1 and 2, `district-x64` (walkers, power switching, 64 times the
traffic) and `s4-capacity` seed 1 is the same byte for byte; so is every counter.

| | before | after |
|---|---|---|
| district, seed 1 | 24.0 s, 241 MB | 23.9 s, 241 MB |
| s4-capacity, seed 1 | 270 s, 2.28 GB | 241 s, 2.28 GB |

(Both binaries side by side under the same load.) The gain is a tenth in s4 and
nothing in the district, far from the estimate above. A frame still visits every
receiver of its stored links: the receivers one or two channels away read its
power for their interference (a fifth of all arrivals), and each of the others is
still settled and given its place, which costs a read of its state, scattered in
memory. Skipping those receivers outright is what would give the estimated gain,
and it changes the last bits of sums.

A walker's links: while it walks, its place changes with every frame, so nothing
of its links' power can be kept without changing a value; the grids that find them
are already kept for 10 s. At a stop, the links to the nodes that stay and from the
relays are kept already. The one more that could be kept exactly, from a sender at
rest (a sleepy node, or a walker at a stop) to a walker at a stop, was built and
measured: in a table by sender it made s4 12 s slower and 280 MB larger, so it
was left out.

The core, for a later step: `count_missed_heartbeats` reads all 256 neighbour places
at every event, and the timers are all worked out again after every event. An index
of the next slot's edge, skipping the scan before it, would save most of its 16 % of
the district's time (2 % of s4's); working out again only the timers whose inputs
an event changed, perhaps half of their 8.5 % (2 %).

**Locks to a neighbouring channel, 2026-12-09** (piece 5's research model, desk
figures at strong levels). `district` seeds 1 to 3 and `s4-capacity` seeds 1 to 3
with `acr1_db = 18`, `acr2_db = 30`, `neighbour_lock = true`, against the default
(difference paired by seed, mean ± standard error):

| | district | s4-capacity |
|---|---|---|
| delivered % | 96.82 → −0.04 ± 0.29 | 94.85 → −0.21 ± 0.10 |
| latency p50, s | 1.63 → +0.62 ± 0.31 | 1.40 → +0.10 ± 0.00 |
| latency p90, s | 21.1 → +1.3 ± 1.1 | 217 → −0.7 ± 2.6 |
| airtime, s | 4603 → +80 ± 25 | 49 092 → +1769 ± 302 |
| heartbeats received % | 91.82 → −0.40 ± 0.02 | 94.29 → −0.46 ± 0.09 |
| refusals | 1 → +0 | 161 → +32 ± 11 |
| locks next door | 167 k | 747 k |
| wanted frames lost to them | 13.0 k | 29.1 k |
| wall time, s | 20.4 → −0.1 | 200 → −17 ± 2 |

Of the district's locks (seed 1), 89 % failed at the header, 9 % ran to the end
corrupted, 0.5 % reached a core, and 13 k frames on the channel were lost to them.
The mesh absorbs it: delivered texts barely move and the cost shows as retries,
3.6 % more airtime and a fifth more refusals in the city. Much does not rest on the
13 channels being independent, at these figures; a field measurement that found
more locks, or decodes that a core acts on, would change that. (The shorter wall
time in s4 with the model on is the load of the machine, not the model.)

