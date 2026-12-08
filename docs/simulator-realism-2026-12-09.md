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

**Piece 6: the engine, by what the profile shows.** A change of the engine alone
leaves every run's output the same byte for byte.

**Afterwards.** Each bench scenario is also run in the simulator and its timings
compared with the boards', as a test (`docs/simulator-design.md`, "Validation of the
simulator itself").

## Done

(each step is written here as it is done)
