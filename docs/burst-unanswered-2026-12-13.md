# A burst that no relay answers: how often a relay was in reach after all

2026-12-13. A measurement. It proposes nothing and changes no specification.

## The question

A sleepy node whose person writes a text while it has no anchor, has missed its
anchor's last heartbeat or listens for it, sends a burst (specification
"Heartbeat", "A sleepy node's own message"). Relays that hear it answer, and the text
goes to one that answered; if none does, the text waits. In the island measurement of
2026-12-12 (`docs/status.md`) a node that had walked out of reach gave its person's
text back only after 12 to 34 minutes. The idea on the table: give the text back, "no
neighbour", about 4 s after a burst that no node answered. The worry: a burst can come
back empty with a relay in reach, and a text would then be given back that would have
got through.

## How it was counted

Scratch counters in the simulator, in the commit before this note (marked SCRATCH; not
to merge). They change no draw and no decision: the summaries of runs with and without
them agree line for line.

- **A send in doubt.** As the application hands a sleepy node's core a send, the core
  is asked whether it is in doubt of its anchor (the condition that begins a burst)
  and whether a burst already runs. A text is a send of the traffic model; the
  mailbox's fetches also send and also burst, and are counted among the bursts but not
  among the texts.
- **A burst.** Its first heartbeat on the air opens a record: the node, its home
  channel, whether the node is in reach of the network at all (the scenario's
  availability process and dark groups: a person out of coverage), and every node
  that is a relay holding mail (not sleepy, carried or leaving) within 6 dB of reach
  either way, with the link's levels.
- **In reach.** A relay is in reach if the node could decode the relay's heartbeat at
  the link's base level: the stored path loss and shadowing, no fade, at or above the
  node's sensitivity on its home channel with that channel's noise. This is the
  criterion the simulator's heartbeat counts use for a receiver that hears
  (`radio.rs`, "only where it arrives above sensitivity on average"); for a walker the
  level is worked out where it is at that moment (`walk.rs`). "Both ways" adds that the
  relay decodes the node at base level on its own home channel.
- **The ping.** For each relay in reach, the burst's heartbeat on that relay's home
  channel: received, or lost and why (the reception model's outcome: below
  sensitivity at that moment, a collision, the relay deaf or off its channel), or not
  sent because the node's busy checks gave it up.
- **The answer owed.** A scratch trace in the core: the relay owes the answer, keeps
  one owed to another asker due first, gives way to such a one, sends it, or gives it
  up after its busy checks, for the bucket, or because it no longer answers.
- **The way back.** Every relay heartbeat, answer or not, that starts on the node's
  home channel between its first ping and 4 s after its last (the burst runs 3.75 s
  after its last heartbeat), and its fate at the node.
- **Answered** means the node received at least one heartbeat of a relay that holds
  mail while the burst ran: the burst then has somewhere to send the text.
- **The text's fate** is the simulator's own: delivered (to the person or to their
  home's mailbox) and how long after it was written, given back, dropped, or not
  settled when the run ended.

Runs, after each scenario's settle time; seeds as given:

| scenario | seeds | what it is |
|---|---|---|
| `review-s4-small` | 1, 2 | the city's 4 km², 105 min |
| `district` | 1, 2 | the district, only 15 min after its settle time |
| `dark-groups` with 400 nodes near the centre dark from 1 800 s for 20 min (the group the file's comment gives) | 1 | a building out of coverage |
| `group-walks-out` | 1, 2 | 20 nodes walk out of coverage together for 30 min |
| `island2` (the scratch island of 2026-12-12, its texts from 1 500 s) | 1 | one node that walked out of reach |

## What was counted

### The bursts

| | city | district | building dark | group out | all |
|---|---|---|---|---|---|
| texts handed to a sleepy node | 5 327 | 493 | 3 443 | 793 | 10 060 |
| of them in doubt, with a burst | 849 | 63 | 599 | 95 | 1 607 (16 %) |
| bursts for a send (texts and fetches) | 1 191 | 85 | 830 | 95 | 2 202 |
| answered | 492 | 44 | 304 | 16 | 856 |
| unanswered | 699 | 41 | 526 | 79 | 1 346 |
| of these: the node out of coverage | 404 | 37 | 352 | 64 | 858 |
| a relay hears the node, the node hears none | 240 | 3 | 141 | 0 | 384 |
| no relay in reach, one within 6 dB under it | 9 | 0 | 7 | 5 | 21 |
| no relay within 6 dB | 23 | 0 | 13 | 10 | 46 |
| **a relay in reach** | **23** | **1** | **13** | **0** | **37** |

Six texts in doubt sent no burst: the bucket could not pay for one. An answered burst
was heard from one relay in 258 cases, from five or more in 287.

Of the 1 346 unanswered bursts, 37 (2.7 %) had a relay in reach. In 31 of those 37
there was exactly one such relay; in 26 it heard the node too.

Two classes besides them are large, and neither is a relay in reach:

- **Out of coverage** (858): the scenario's availability process takes a person's node
  out of everyone's reach for 300 s on average, and the dark groups do so for their
  members. Truly alone at that moment.
- **A relay hears the node, the node hears no relay** (384): in 374 of them relays
  heard the pings and sent answers, about five each, and 1 965 of the 1 982 answers
  were lost below the node's sensitivity. The links are lopsided because the
  simulator gives a node indoors 10 dB of noise on average (6 dB spread) and a relay
  on a roof 2 dB (`[noise]` of the scenarios). The best relay's base level at such a
  node is 6 dB under its sensitivity at the median (2 to 13 dB, tenth to ninetieth).
  31 of the 384 had a relay above sensitivity at that moment, by the fade.

### Why a burst with a relay in reach went unanswered

The furthest any relay in reach got, per burst:

| | bursts |
|---|---|
| the answer was sent and lost at the node, below sensitivity at that moment | 13 |
| the answer was sent and lost at the node to a collision, or the node was sending | 2 |
| the ping was lost at every relay in reach, below sensitivity at that moment | 10 |
| the ping was lost to a collision | 8 |
| the ping was lost, the relay deaf (sending, or held by a broken frame) | 3 |
| the relay heard the ping and owed an answer to another node, due first | 1 |
| the relay's bucket, or its busy checks, gave the answer up | 0 |

23 of the 37 are a fade at that moment, on a link close to sensitivity; 13 are a
collision or a deaf receiver; one is the one-answer-at-a-time rule.

### What became of the texts of unanswered bursts

| burst | delivered | of them within 10 s / 1 min / 10 min / 34 min / later | given back or dropped | not settled at the end |
|---|---|---|---|---|
| a relay in reach | 25 | 12 / 9 / 2 / 2 / 0 | 1 | 0 |
| a relay hears the node | 234 | 74 / 84 / 57 / 19 / 0 | 8 | 6 |
| a relay within 6 dB | 13 | 1 / 2 / 8 / 2 / 0 | 1 | 3 |
| no relay within 6 dB | 30 | 1 / 6 / 21 / 2 / 0 | 2 | 0 |
| out of coverage | 485 | 25 / 24 / 310 / 122 / 4 | 42 | 100 |
| all | 787 | 113 / 125 / 398 / 147 / 4 | 54 | 109 |

Texts of unanswered bursts that were given back or dropped took a median of 536 s to
be so (out of coverage), up to 3 570 s.

The texts of an unanswered burst with a relay in reach were nearly all delivered, half
within 13 s: the burst's tail is followed by the hand-over to the anchor, the last
resort, or to a relay heard a little later. Those of a node out of coverage were
delivered once it came back, at a median of 7 minutes. In the group that walked out
together, 23 texts were delivered within 10 s inside the group, by nodes in anchorless
mode that are no relay and do not answer a burst.

### The rule, had it applied

Give a text back about 4 s after a burst that no relay answered, against what happens
today, as a share of the 10 060 texts handed to sleepy nodes:

| | texts | share |
|---|---|---|
| delivered today, given back by the rule | 787 | 7.8 % |
| of them delivered today within 10 s | 113 | 1.1 % |
| within 10 to 60 s | 125 | 1.2 % |
| within 1 to 10 min | 398 | 4.0 % |
| within 10 to 34 min | 147 | 1.5 % |
| not delivered today (given back or dropped later), told at once by the rule | 54 | 0.5 % |
| not settled at the end of the run | 109 | 1.1 % |

Per scenario the first row is 8.0 % (city), 2.8 % (district), 8.4 % (building dark),
7.1 % (group out), and the second 0.2 %, 0, 0.6 %, 2.8 %. The district's short run
leaves 2.6 % of its texts unsettled.

Of the 787, only 25 are texts of a burst with a relay in reach, the case the worry was
about. The rest are of nodes that no relay reached at that moment, whose texts went
through all the same, later: when the person came back into coverage, through the
anchor on a lopsided link, or inside a group out of coverage.

The island case is different in kind. A text written in the minutes after the node
walked out, before it has missed its anchor's heartbeat, is not in doubt and sends no
burst: in the island scenario the text written 5 s after the walk waited 17 minutes
(1 035 s) and was then given back, and no rule on a burst would have changed that.
The text written at 1 500 s, in doubt, burst, was not answered, and was given back
after 740 s.

### One repeat

Estimate from the causes. The fade's correlation time in these scenarios is 60 s, so a
link below sensitivity 4 s ago is most likely still so: the 23 fades among the 37 are
not independent of the next try; the 13 collisions and deaf receivers are. Of the
others, the out-of-coverage class lasts minutes and the lopsided class is a property
of the place. So a repeat should answer roughly a third to a half of the 37 and almost
none of the rest.

Measured with a scratch switch (`[protocol] burst_repeat = true`): a burst for a
person's text that no relay that holds mail answered goes once more when it has run.
The same scenarios and seeds:

| first burst unanswered | repeated | the repeat answered |
|---|---|---|
| a relay in reach | 41 | 21 (51 %) |
| a relay hears the node | 339 | 32 (9 %) |
| a relay within 6 dB | 23 | 1 |
| no relay within 6 dB | 39 | 0 |
| out of coverage | 852 | 9 (1 %) |
| all | 1 294 | 63 (4.9 %) |

With the repeat, the rule "give back after two unanswered bursts" would give back 732
texts that are delivered (7.3 %) and tell 33 (0.3 %) at once, against 779 and 35 by
one burst in the same runs. A repeat costs every unanswered burst 13 heartbeats more:
1 347 repeats in these runs, against 2 157 first bursts.

## What the figures say

For the rule:

- When a burst comes back empty the node is in most cases really cut off: a relay was
  in reach for 37 of 1 346 unanswered bursts, 0.4 % of the texts. Answers given up by a
  relay's bucket or busy checks were never the cause.
- Texts that today go back late would be told at once: 54, 0.5 % of texts, which today
  wait a median of 9 minutes (those of nodes out of coverage).

Against it:

- An empty burst says that the node hears no relay now, not that the text cannot go.
  787 texts, 7.8 % of all texts on sleepy nodes, were delivered today after an empty
  burst, 15 for every one told sooner; 238 of them within a minute.
- Most of those are people out of coverage for a few minutes, who would get their text
  back and must send again on their return; the rest are nodes on lopsided links whose
  texts reach the anchor although its answers do not reach them, and groups out of
  coverage that deliver among themselves.
- One repeat 4 s later mends half of the few true misses and little else.
- The case that started it, a text written soon after walking out of reach, sends no
  burst and is not covered by the rule.

## What the simulator cannot show

- **Out of coverage** is the availability process of the scenarios, mean 300 s dark
  in 3 600 s: how long real people stay out of coverage sets the largest class, and
  how many of its texts would get through later.
- **Lopsided links** come from the noise the scenarios give indoors and on roofs,
  10 dB and 2 dB above a board's floor, partly measured (`docs/roof-relays-2026-12-10.md`):
  the 384 bursts of that class rest on it, and on the boards it has not been measured
  how often a sleepy node hears no relay that hears it.
- The fade's correlation time, 60 s, sets how often a repeat helps; it is not measured
  for a person indoors.
- Senders learn some addresses from an oracle, and the link model has no loss at close
  range; neither touches a burst, but both touch whether a text was delivered later.
- A rebooted node boots from its stored record; reboots here are few.
- "Delivered" includes texts that reached the person's home's mailbox.
- Runs end with 1.1 % of the texts not settled, most of them of nodes out of coverage.
