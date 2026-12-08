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
from a node's sweep. Planned apart, with the bench.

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
placed by a fix); listen 578 s an hour, radio 1.04 mA, as nodes with no
place search and listen without an anchor; airtime 44 778 s; 3 min 53 s.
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
s an hour, radio 1.04 mA; airtime 122 476 s; 12 min 48 s, 2.32 GB. The
stale addresses are real, not a rounding of positions: in S4 every
anchor's address matches a placed relay's position exactly, and a stale
text's address is another relay's. A stale text's search spends the
network's airtime: what was lost to the oracle is a load the specification's
addresses put on the city. Where those texts wait at the end, and what
the searches for them cost, is the next thing to look into.
