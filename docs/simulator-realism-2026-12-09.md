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
  its place from its first fix under the sky. Set to 0 in the city scenarios until
  the core fault the review found is mended (below).

**Piece 2: contacts, replies and the addresses they teach.**

- Each person has 10 contacts, drawn once from the run's seed: 7 among the people
  placed within 1 km, 3 anywhere; being a contact is mutual.
- A text a person has is answered with probability one half, 20 to 120 s later, to
  its sender. A person's turns come at the scenario's rate, and each begins a text
  unless a draw falls under the share of replies among the run's texts so far, so
  that texts begun and replies keep the rate whatever share is answered (after the
  review; it was halved before, as if every text were answered).
- Every text carries its sender's address then, as the payload does
  (phone-link.md, "The payload"): the address of the node the sender writes from.
- People behave rationally about addresses (the user, 2026-12-08; `begin =
  "stable"`). A person begins a text only to a contact's stable address as their
  card gives it: their home (piece 3), or their node if the card says it is a fixed
  relay, a relay not carried when the card was made. A contact drawn without one is
  counted and another drawn; a person with none begins nothing then. A reply goes to
  the address its text carried, for `fresh_s` = 600 s after its person had it.
  `begin = "any"` keeps the first rule for comparison: the home, else the latest
  text's address, else the card's.
- People swap cards at an ordinary time (after the review): a person's card carries
  their address once their node has kept one anchor, or relayed, for `card_after_s`
  = 400 s without a break, and no earlier than the settle time; until both of a pair
  have made theirs, neither can begin to the other by it.
- The summary counts the texts sent to an address that was no longer the
  destination's, by how old it was, and what became of them.

**Piece 3: homes.**

- Two thirds of the people want a home (phone-link.md, "Mailbox"): the nearest fixed
  relay within 300 m that still has a free record of its eight, a node placed as a
  relay or a person's node that relays all the time, as a second node left at home;
  a person with none in reach has no home.
- A text to a person with a home goes to the home's address and is kept in its ring.
- The person fetches, as on their act, at the times of a Poisson process of ten a
  day (mean 8 640 s; the user, 2026-12-08), and not on coming back into reach.
  The fetch carries the address of their node then, and the home answers there,
  by the node's real code.
- A text to a person with a home counts in two legs. The first, to the home: it
  is delivered when the home's ring keeps it, and the headline's delivered share
  and latency count it so, from when the sender wrote it. The second, the fetch,
  has lines of its own: fetches sent and answered, items carried, the time from a
  fetch to its last item, items lost on the way back, and the airtime of fetches
  and replies. In an hour's steady state most homed people do not fetch at all.
- The summary gives the texts kept at homes, read through a fetch, and not read
  by the end.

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

**Before any change**, `district`, seeds 1 and 2: delivered 96.9 and
96.8%; of the texts a delivery TTL before the end 98.6 and 98.0%, within
60 / 300 / 600 s 93.1 / 96.6 / 98.0 and 91.1 / 94.4 / 96.9% (from the
per-message table); sleepy nodes listen 1210.5 and 1186.6 s an hour,
radio 2.06 and 2.02 mA; airtime 4988 and 4660 s; 25.8 and 24.8 s of wall
time, 247 MB.

**Piece 1**, 2026-12-08. The headline gives the cohort a delivery TTL
before the end, its shares within 60, 300 and 600 s, and the skipped
texts; a person out of reach writes; the sleepy radio is counted over
each node's time on and sleepy (`NodeMetrics::sleepy_us`); `[places]
none` builds that share of the sleepy nodes indoors unplaced, 0.1 in
`s4-capacity`, `strip`, `dense`, `district`, `dark-groups`. Two things
had to follow. A search under way now looks at the sky again when a
walker starts or ends a walk, else a search begun indoors never ends in
a fix. And a node with no place tells its phone no address (phone-link.md,
"Status"), so the old address oracle now gives none for it: before that,
83 of the 85 texts lost in seed 1 went to such a node's anchor, which
does not hear it, as it does not beat, and wandered to the wrong-hop cap.
`district` seeds 1 and 2: delivered 94.6 and 96.2%, cohort 97.0 and
97.5%, within 60 / 300 / 600 s 89.9 / 94.4 / 96.0 and 88.0 / 93.2 /
96.0%; 88 and 64 texts not sent for want of an address (165 and 145
nodes with no place, 1 and 2 placed by a fix by the end); sleepy nodes
listen 613 and 583 s an hour of being sleepy and on, radio 1.10 and 1.05
mA: the people's nodes relaying on USB had doubled the old figure;
airtime 4613 and 4274 s; 24.4 and 21.7 s, 240 MB.

**Piece 2**, 2026-12-08. `kind = "contacts"` (`bark-sim/src/contacts.rs`):
each person's contacts, drawn once and mutual, and per person and
contact the address they hold and from when; a card at the first anchor
(at the switch-on of a person's relay), and each delivered text's
address, update it; nothing else does. Texts are boxed payloads in
layout and length, with the sender's address at the moment its node
takes the text, not encrypted; the four bytes of the simulator's tag sit
in `siv`. The old oracle stays for periodic flows, scripted boots' texts
and Poisson traffic. The five city scenarios use it at the same rate.
Assumptions beyond the plan: the mutual draw fills a person up to ten
(98% have ten); a person whose node has no place shows a card without an
address, and so is never written to until placed; a text with no
address for its sender teaches nothing, and is still answered only if
the receiver already holds an address. `district` seeds 1 and 2:
delivered 89.4 and 90.0%, cohort 91.2 and 92.5%, within 60 / 300 / 600
s 83.9 / 88.1 / 90.4 and 86.1 / 89.1 / 91.9%; 848 and 831 texts (874 and
886 before), 19 and 13 not sent for want of an address. To an address no
longer the destination's: 310 (36.6%) and 258 (31.0%), by the address's
age up to 1 min / 10 min / 1 h: 14 / 106 / 190 and 14 / 87 / 157, of
which delivered 10 / 88 / 128 and 13 / 70 / 103, lost 2 / 0 / 3 and
1 / 0 / 3, the rest still held at the end (79 and 68); where they wait is
not yet looked into.
Sleepy nodes listen 621 and 579 s an hour, radio 1.11 and 1.04 mA;
airtime 4788 and 4900 s; 23.8 and 26.1 s, 241 MB.

**Piece 3**, 2026-12-08, with the user's change above: fetches ten a day,
none on coming back into reach, and a text to a homed person delivered
when the home keeps it. `[homes_of_people] share = 0.33, within_m = 300,
fetch_every_s = 8640` in the five city scenarios (`bark-sim/src/homes.rs`).
Each homed person is a record of the home's real mailbox, with a key of
their own and their recipient tag there, as the owner's add makes one;
the fetch is the app's `Fetch::seal` with their node's address then,
sent through the node's application slot behind a text, and answered by
the home's own mailbox; their node opens the summary and items under its
latest four rounds and reads the boxed text. Assumptions beyond the
plan: a home is a node placed as a relay and not a person's, as a home
must be fixed (spec "Mailbox"); a person's card carries the home, so a
sender writes there from the card on; a fetch given back busy or for no
neighbour waits again, as a text does; the text's box is laid out, not
sealed. Measured, the real sealing is cheap: a person's keys, one X25519
multiplication, 22 µs, and a box, a fetch or an item about 1 µs, so
sealing the texts for real would add some 13 s of pairs' keys at 65 000
people with ten contacts; it is not done, as no node opens a box.
`district` seeds 1 and 2: delivered 89.6 and 90.4%, cohort 91.4 and
93.6%, within 60 / 300 / 600 s 85.8 / 89.0 / 90.8 and 86.4 / 90.2 /
93.2%; to an address no longer the destination's 286 (36.4%) and 243
(31.7%), delivered 208 and 178, lost 4 and 4. Homes: 216 people at 27
homes in both, every record taken, 412 and 422 wanting one with none
free in reach: the district has 27 relays placed as relays, the rest
being people's. Texts kept at a home 83 and 77, read through a fetch 7
and 10, not read 76 and 67; fetches 27 and 42, all answered, 3 and 0 not
made for want of an address; items 7 and 10, none lost on the way back;
fetch to last item p50 0 and 1 s, p90 8 and 217 s; airtime of fetches
6.1 and 5.1 s, of replies 4.6 and 10.5 s. Sleepy nodes listen 617 and
582 s an hour, radio 1.10 and 1.05 mA; airtime 4642 and 4678 s; 22.8 and
26.3 s, 243 MB.

**`s4-capacity`, seed 1, at each step.** Before: delivered 94.7%,
cohort 95.9%, within 60 / 300 / 600 s 77.3 / 87.6 / 92.4%; sleepy nodes
listen 249 s an hour, radio 0.53 mA; airtime 46 643 s; 4 min 51 s,
2.29 GB. After piece 1: 93.8%, cohort 95.4%, 71.6 / 83.7 / 90.1%; 4 223
texts not sent for want of an address, 2 008 nodes with no place (49
placed by a fix); listen 578 s an hour, radio 1.04 mA; airtime 44 778 s;
3 min 53 s. (Corrected after the review: nodes with no place do take
anchors and do not search; the rise in listening is a fault of the core,
under the review's findings below.)
After piece 2: 57.9%, cohort 60.2%, 35.8 / 48.6 / 54.8%; 8 754 texts
(46.0%) to an address no longer the destination's, of which 2 137
delivered, 1 093 lost and 5 524 held at the end; 15 815 texts given back
busy, 1 344 of them past their patience; airtime 122 547 s, the busiest
node at 9.8% after the settle time; 9 min 44 s. After piece 3: 59.7%,
cohort 61.7%, 37.6 / 50.9 / 56.4%; 7 867 stale (42.7%); 2 152 people at
269 homes, every record taken, 4 405 wanting one with none free in reach;
1 617 texts kept at a home, 341 read through a fetch, 1 276 not read;
1 373 fetches, 1 116 answered, 170 not made for want of an address; 352
items said, 341 came, 12 lost on the way back; fetch to last item p50
2 s, p90 288 s; airtime of fetches 685 s, of replies 4 144 s; listen 575
s an hour, radio 1.04 mA; airtime 122 476 s; 12 min 48 s, 2.32 GB.

Corrected after the review: the stale addresses were not other relays'
positions, as written here before. A card was made at a node's first
event, while its core was still a relay booting, and carried the node's
own position, which no relay has: 97.5% of S4's stale texts went to such
a card's address. Most of the fall to 57.9% was this fault of the model,
not a cost of the specification's addresses.

**The review of 2026-12-08**, an agent set to break pieces 1 to 3
(branch `sim-realism-review`; its quick S4 on 4 km² is now
`scenarios/review-s4-small.toml`). Its findings, and what became of
them:

1. The card was made at a node's first event, while its core was still
   a relay booting, with the node's own position: 97.5% of S4's stale
   texts used such a card. Mended: cards wait for the node's power, and
   for the next point.
2. Even at the first anchor the address is provisional (27.5% stale).
   People now swap cards once a node has kept one anchor, or relayed,
   for 400 s without a break, and no earlier than the settle time.
3. Replies follow only texts a person has, a homed person's only those
   read through a fetch, while the rate begun was halved as if every text
   were answered: S4 ran at about 63% of its rate. Now a person's turns
   come at the whole rate, each beginning a text unless a draw falls
   under the run's share of replies so far, counted as texts are written
   in event order, so the run stays a function of its seed.
4. The address in a text is now the sender's as they wrote it.
5. A fault of the core, not of the simulator: a sleepy node with no
   place that has an anchor never receives duty-cycled. Its beat stays
   due in the past, so the sniff is never asked. The reviewer measured
   3 550 s an hour listening against 324 for the placed; the rise of
   S4's mean sleepy listening from 249 to 578 s an hour after piece 1 is
   this. Nodes with no place do take anchors and do not search, against
   what was written above. The test `review_unplaced_sleepy_node_with_an_anchor_sleeps`
   is kept, ignored, for the protocol work; until it is mended the city
   scenarios set `[places] none = 0.0`, and the summary counts people
   with no place apart.
6. The headline gives the delivered share with a home's texts counted
   at the home and only once read.
7. The anchor changes split by cause, the figure the address question
   turns on, are now in the summary.

**Rational senders**, 2026-12-08, the user's rule as above: `begin =
"stable"` the default, `"any"` beside it; homes may be a person's node
that relays all the time, never walked, driven or unplugged, and two
thirds of the people want one. "Fixed" is what a card could say: the
node's status, at the card, was neither sleepy nor carried.

Measured with every mending above, seeds 1 and 2, `"stable"` then
`"any"`:

- `district` (its texts begin only after the settle time, 900 s, as no
  card exists before; the cohort a TTL before the end is 150 to 180
  texts): delivered 96.9 / 95.4% and 95.5 / 95.5%; counting a home's text
  only once read, 36.4 / 34.4% and 36.4 / 38.9%; cohort 96.6 / 96.1% and
  96.6 / 98.1%, within 60 s 89.3 / 91.4% and 88.6 / 89.6%. Texts begun
  to a stale address 0.2 / 0.7% and 1.2 / 1.4%, replies 1.2 / 2.3% and
  0.0 / 1.2%. Homes: 1 330 / 1 314 people at 339 / 333 homes, none
  without one in reach; 363 / 369 people no contact can begin to. Texts a
  person an hour after the settle time 0.97 / 1.03 and 0.97 / 1.01,
  against the scenario's 0.958. Anchor changes per 1 000 sleepy node-hours
  715 to 859, about half walking, then after missed heartbeats (156 to
  295) and after dark (127 to 156). Sleepy nodes listen 242 to 259 s an
  hour, radio 0.51 to 0.54 mA; airtime 3 908 to 3 939 s; 22 s, 266 MB.
- `s4-capacity`: delivered 97.5 / 97.4% and 90.9 / 90.8%; counting a
  home's text only once read, 27.2 / 25.1% and 83.6 / 83.7%; cohort 98.8 /
  99.0% and 92.8 / 92.7%, within 60 / 300 / 600 s 84.7 / 92.7 / 96.2 and
  84.9 / 93.1 / 96.3% against 75.8 / 84.9 / 89.0 and 75.1 / 84.6 /
  89.1%. Texts begun to a stale address 0 and 0 against 1 109 (9.3%) and
  1 129 (9.2%), most still held at the end. S4 has no people's relays,
  so its homes are its 269 relays' 2 152 records, all taken, and 17 848
  of the 20 000 people have no stable address: with `"stable"` only some
  13 100 can begin a text at all, and the people write 0.66 texts an hour
  against the scenario's 0.958 (1.00 and 1.01 of those who can begin);
  with `"any"` 0.99 and 1.03. Fetches 1 606 / 1 536, items lost on the
  way back 20 / 91, airtime of replies 6 413 / 6 200 s against 33 237 /
  33 424 s in all; with `"any"` 41 198 / 42 170 s in all. Anchor changes
  per 1 000 sleepy node-hours 324 to 332: walker stopped 133 to 135,
  after missed heartbeats 69 to 75, walking 60 to 69, after dark 56 to
  57, margin switch 2 to 3. Sleepy nodes listen 229 / 231 and 250 / 253 s
  an hour, radio 0.49 / 0.50 and 0.53 / 0.53 mA; 3 min 22 s to 3 min 50
  s, 2.31 GB.

So with the model's faults mended, stale addresses cost S4 about 7
points of delivery and a quarter more airtime when people write to
anyone at what they last learnt. That they cost nothing when people
begin only to homes and fixed relays is true by construction, as those
addresses do not go stale, and says nothing of the specification; and
then a city of sleepy nodes with homes only
on its placed relays leaves most people unreachable except in a
conversation they begin, and most texts to a home wait there unread for
the next fetch, ten a day.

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
(difference paired by seed, mean ± standard error; `~` marks a difference not
told from noise by Student's t at 95 % on two degrees of freedom, 4.30 standard
errors, or a zero difference with no spread; corrected after the second review,
which found the marks of two standard errors too lenient on three seeds):

| | district | s4-capacity |
|---|---|---|
| delivered % | 96.82 → −0.04 ± 0.29 ~ | 94.85 → −0.21 ± 0.10 ~ |
| latency p50, s | 1.63 → +0.62 ± 0.31 ~ | 1.40 → +0.10 ± 0.00 |
| latency p90, s | 21.1 → +1.3 ± 1.1 ~ | 217 → −0.7 ± 2.6 ~ |
| airtime, s | 4603 → +80 ± 25 ~ | 49 092 → +1769 ± 302 |
| heartbeats received % | 91.82 → −0.40 ± 0.02 | 94.29 → −0.46 ± 0.09 |
| refusals | 1 → +0 ~ | 161 → +32 ± 11 ~ |
| locks next door | 167 k | 747 k |
| wanted frames lost to them | 13.0 k | 29.1 k |
| wall time, s | 20.4 → −0.1 | 200 → −17 ± 2 |

Of the district's locks (seed 1), 89 % failed at the header, 9 % ran to the end
corrupted, 0.5 % reached a core, and 13 k frames on the channel were lost to them.
The mesh absorbs it: delivered texts barely move and the cost shows as retries,
3.6 % more airtime in the city; the fifth more refusals is not told from noise on
three seeds. Much does not rest on the
13 channels being independent, at these figures; a field measurement that found
more locks, or decodes that a core acts on, would change that. (The shorter wall
time in s4 with the model on is the load of the machine, not the model.)

**The second review, 2026-12-08** (branch `sim-realism-review2`), and the
user's assumption on homes; what was built:

- `begin = "app"`, the app's rule as `bark-app` `contacts.dart` `towards`
  and `unasked` code it and roadmap D162 decides it, read from both: a
  contact has one place they were last known at, from the card's node and
  link time or their latest text, timed from when it was written (or when
  it came, if earlier); with no place, the text goes to the home, or
  nowhere; with no home, to the place whatever its age; to the place
  while it is under a minute old; past that, the app asks the person
  between the place and the home, and takes the home for anything not
  asked, as the model does. Under every rule a place under a minute old
  may be used. "stable" and "any" stay beside it.
- Under "stable" a reply goes to the address its text carried only while
  the text is under `fresh_s` old from when it was written, as the app
  knows from its `sent`; a text read late through a fetch is answered at
  the stable address, or not at all, counted.
- A person whose home is their own node reads its texts at once.
- `hold_rate = "able"` (the default) holds the rate for each person who
  can begin a text, so a scenario where few can be begun to carries less
  than its rate; `"all"` passes the turn of a person who can begin to
  nobody to another, drawn at random, who can, so that the whole
  scenario's rate is met. A capacity run should use `"all"`: its variable
  is the load offered, and with `"able"` the load falls with the share of
  people who can begin, mixing two causes. With 70 % homed nearly
  everyone has a homed contact and the two differ little; on `s4-sparse`
  they differ by a third.
- The headline says "reached the home or the person" beside "reached the
  person"; under it, the cohort by where each text was sent, the cohort's
  texts not delivered by where they are held, and the realised rate over
  all people. An item lost on its way back from a home is never sent
  again: the home clears its mark as it hands the reply to its core
  (`bark-app-layer` `mailbox.rs`, `next_of`; spec "Mailbox", The answer).
- The seven scenarios still on the address oracle are on contacts traffic
  at their load, the two installs included, so no scenario with movers or
  power switching gives people's texts the oracle's address.
- `scripts/simrun.py` reuses a run only under the same key of its inputs
  and marks noise by Student's t.

On S4's homes (the reviewer's point): by the specification's own sizing a
relay serves about 74 people (20 000 people, 269 relays) and keeps eight
records, so at most about a tenth of the people can have a home at a
relay placed as such. Under "stable" the rest cannot be begun to. The
user's assumption (2026-12-08) is that most people who want to receive
texts have a home: 70 %. The city scenarios therefore place home nodes
among the people, a household's fixed relay indoors, one for every three
homed people less the people's relays that stay fixed (`[homes_of_people]
people_per_node = 3`): S4 has 4 936 relays where it had 269, the strip
15 934 where it had 807, `district` 678 where it had 538, `dense` none
added. That changes the radio picture of every one of them; `s4-sparse`
keeps S4 as it was, with a tenth homed.

Homes reached: in every city scenario everyone who wanted a home got
one, 69.8 % of the people (`dense`, `dense-movers`, `dense-power`, S4 and
its variants 13 951 of 20 000 or 14 952; `district` 1 391 of 2 000), at a
median 26 to 31 m from their home, 59 to 67 m at the 90th percentile and
172 m at most. `s4-sparse` homes 1 737, and 410 who wanted one find no
free record within 300 m, at a median of 146 m.

Measured with `scripts/simrun.py`, the mean over the seeds, in the order
"stable" / "app" (for S4 `"any"` was not run: on every seed of
`district` and `review-s4-small` it gave the same output as `"app"`
byte for byte, as a card always carries the home with the place and
neither rule sends to an old place when there is a home). Delivered is
"reached the home or the person"; the split is of the texts a delivery
TTL before the end, as delivered and within 60 / 300 / 600 s:

- `district`, seeds 1 to 6: delivered 95.3 / 94.5 %, reached the person
  48.6 / 49.7 %, cohort 97.4 / 96.9 %; texts a person an hour 0.949 /
  0.958 of 0.958; to a home 97 / 90 texts, kept 98.5 / 98.9 %, read
  28.0 / 27.4 % (within 600 s 26.9 / 26.1 %); to a fixed node 35 / 28,
  98.1 / 98.8 %; to a sleepy node at its address 28 / 42, 93.0 / 92.3 %;
  to an out-of-date address 0 / 1. 22 s a run, 298 MB.
- `review-s4-small`, seeds 1 to 6: delivered 98.4 / 94.3 %, reached the
  person 20.7 / 41.8 %, cohort 99.3 / 95.4 %; 0.954 / 0.978 texts a
  person an hour; to a home 2 077 / 1 446, kept 99.8 / 99.8 %, read 17.6
  / 17.9 % (within 60 s 0.6 / 0.4 %); to a sleepy node at its address
  173 / 815, 95.2 / 92.8 %; to an out-of-date address 2 / 47, 0 / 7.3 %.
  50 s a run, 462 MB.
- `s4-capacity`, seeds 1 and 2: delivered 98.2 / 94.4 %, reached the
  person 21.4 / 42.0 %, cohort 99.2 / 95.6 %; 0.952 / 0.974 texts a
  person an hour; to a home 14 459 / 10 121, kept 99.6 / 99.7 %, read
  18.8 / 18.7 % (within 600 s 5.8 / 5.6 %); to a sleepy node at its
  address 1 195 / 5 616, 94.6 / 93.4 %; to an out-of-date address 13 /
  346, 12.4 / 10.5 %; items lost on the way back 60 / 38 of some 10 000
  fetches. 11.5 min a run, 3.3 GB.
- `s4-sparse`, seeds 1 and 2, "stable" / "app" / "any": delivered 97.9 /
  91.0 / 91.0 %, reached the person 25.1 / 85.7 / 85.7 %; texts a person
  an hour 0.547 / 1.010 / 1.010, as under "stable" only 11 816 people can
  begin; to a home 7 792 / 1 084, read 17.5 / 19.0 %; to a sleepy node at
  its address 1 284 / 14 911, 98.3 / 97.6 %; to an out-of-date address 14
  / 958, 10.8 / 11.7 %. 2.5 min a run, 2.3 GB.

What the split shows: the network carries texts to homes and to current
addresses alike, 93 to 100 %; a text to an out-of-date address is
mostly lost, about one in ten delivered; and a text kept at a home
reaches its person only at their next fetch, ten a day, so that within
an hour or two under a fifth are read. With 70 % of the people homed,
"stable" sends nearly every text to a home, and its headline counts the
home's keeping: by the person, it reaches a fifth to a half as many as
"app", which sends more texts to where people are while that is under a
minute old. The headline of one begin rule is therefore not comparable
with another's without the split.
