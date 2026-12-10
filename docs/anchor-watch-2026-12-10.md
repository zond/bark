# The sleepy node's anchor: a watch that widens, and bursts only for a person

2026-12-10. This replaces the burst that checked the anchor, planned and built on the
branch `bt-c` (`docs/beat-timing-2026-12-08.md`, roadmap D274) and never merged. The
heartbeat's timing of that note stays as it is there. Cleared by the user on
2026-12-10 as a direction; this list is what is built once it has the user's yes.

## What goes wrong

On `main` a sleepy node that misses its anchor's heartbeat twice listens a whole
rotation, 195 s: about half its mean current. The branch replaced the listen by a
burst, which costs airtime where many nodes miss together, rests on answers that are
limited and so not sure, and cannot be used by a node with no place, which then
needs the listen all the same.

## What was measured

The city's 4 km² and the district on the baseline of
`docs/roof-relays-2026-12-10.md`, eight seeds; the district's figure in brackets.

| | delivered of the texts with an hour | sleepy node's radio, mA | band heard busy | spells without an anchor |
|---|---|---|---|---|
| `main` | 97.1 % (94.5) | 0.62 (0.59) | 0.93 % (1.44) | 105 (4) |
| the timing alone | 96.9 % (94.9) | 0.61 (0.59) | | 103 (4) |
| the burst, as built | 97.4 % (94.7) | 0.43 (0.31) | 1.25 % (1.54) | 766 (53) |
| the burst, every ping answered | 97.4 % (94.3) | 0.43 (0.30) | 1.35 % (1.63) | 728 (51) |
| no burst, a rotation's listen once the anchor is silent 600 s | 97.2 % (93.7) | 0.45 (0.34) | 1.20 % (1.45) | 1 108 (106) |
| a watch that doubles | 97.2 % (94.6) | 0.40 (0.33) | 1.11 % (1.44) | 432 (47) |
| a watch that grows threefold | 97.1 % (94.4) | 0.45 (0.36) | 1.20 % (1.45) | 726 (73) |
| a watch that grows fourfold | 97.4 % (94.4) | 0.47 (0.37) | | 891 (85) |

- The burst gains nothing over the watch that doubles, and loads the band more.
- The airtime the rules add, 41 500 s to 54 900 s in the city, is that of nodes
  without an anchor: their beats and the long preambles of texts to and from them.
  3 % of it is sent out of every node's reach. Senders waited 5 s in all for a
  clear channel, against 3 s.
- With 400 nodes switched on at once (`sleepy-mass-reboot.toml`, six seeds), a
  relay that answers every ping gives 25 % less airtime, 110 refusals where there
  were 1 300 and 18 % less listening, with as many texts delivered: the limit of
  one answer a heartbeat interval made the nodes ask again.

## Measured again as built

The variants above ran on the branch `bt-c`, where a node in a rotation's listen for
its anchor received duty-cycled, as asleep, and so heard next to nothing in it: every
variant gave anchors up that it need not have. With the listen mended, on the same
scenarios and seeds:

| | delivered of the texts with an hour | sleepy node's radio, mA | band heard busy | spells without an anchor |
|---|---|---|---|---|
| `main` | 97.1 % (94.5) | 0.62 (0.59) | 0.93 % | 105 (4) |
| the watch that doubles, as built | 97.1 % (94.0) | 0.42 (0.32) | 1.10 % (1.46) | 306 (18) |
| the burst, every ping answered | 97.2 % (94.2) | 0.44 (0.34) | 1.27 % (1.59) | 480 (31) |

The median delivery in the city is 1.4 s where it was 1.1 s, with the watch and with
the burst.

Four scenarios of rare events, six seeds each, the watch as built against the burst:

| | delivered | airtime, s | spells without an anchor |
|---|---|---|---|
| an anchor restarts among many nodes | 95.0 % both | 7 800 against 9 500 | 108 against 177 |
| an anchor restarts with six nodes | 100 % both | equal | none |
| a group walks out of coverage and back | 95.9 % against 96.8, within the seeds' spread | 1 500 against 1 800 | 22 against 24 |
| 400 nodes switched on at once | 90.4 % against 90.2 | 10 500 against 14 300 | 126 against 173 |

After an anchor's restart its nodes listen more until they hear its new slots: with
six nodes 165 s in the hour against the burst's 81, once for each restart.

## Reviewed

Three agents, apart: one to break the specification, one to edit it, one on the
code. Mended after them:

- A relay heard in a widened watch was not taken when a frame of the anchor had been
  heard in the half rotation before the misses began.
- A node with no place that keeps a silent anchor reckoned its clock's drift for
  good, and after three days its radio never slept.
- A burst waited for a watch to close, minutes when widened.
- A burst's end moved a node to another relay whenever the anchor was not heard in
  it, a scan with a sound anchor too: a burst now changes no anchor, as the table
  says.
- A widened watch that misses takes a relay heard since the misses began, not only
  one heard in that watch.
- The specification's order, terms and figures, and what the documents still said of
  the check.

Measured after these changes, against the build before them, the same scenarios and
seeds:

| | before | after |
|---|---|---|
| city, delivered of the texts with an hour | 97.1 % | 97.7 %, +0.64 ± 0.13 |
| district, the same | 94.0 % | 94.4 %, within the seeds' spread |
| a sleepy node's radio, band heard busy, spells without an anchor | | unchanged within the spread, city and district |
| 400 nodes switched on at once, delivered | 90.4 % | 92.7 %, +2.3 ± 0.7 |
| an anchor restarts among many nodes, delivered | 95.0 % | 95.1 %; the slowest tenth of texts 42 s sooner |
| the same, airtime | 7 800 s | 9 400 s, the 1 000 s more heard by no node |
| an anchor restarts with six nodes, the slowest tenth of texts | 0.6 s | 4.4 s: a text given in doubt waits out its burst |

The airtime that grew is airtime no node hears, bursts and texts of nodes whose
anchor is away, and the band heard busy did not grow with it.

## The change

| | on `main` | as it will be |
|---|---|---|
| a heartbeat's timing | none; a regular flag | as in `docs/beat-timing-2026-12-08.md`: the timing, one or two bytes, and no regular flag |
| the watch for the anchor's heartbeat | from three drifts before it is expected to the lateness after | the same until one is missed. After a miss it is 1 s wider, half before and half after, and twice as much wider after each further miss in a row; a heartbeat of the anchor that times its slots ends the count |
| two misses in a row | a rotation's listen | nothing of its own: the watch widens |
| a relay that holds mail heard in a widened watch, the anchor not | – | taken as the anchor when the watch closes, the strongest if several, unless a frame of the anchor was heard since the misses began: an anchor that restarted is there, and the watch widens until it hears its heartbeat |
| the widened watch would be a rotation or more | – | a rotation's listen, which ends as below |
| a rotation's listen ends | the anchor is kept whatever was heard | the anchor heard, it stays; else the strongest relay that holds mail heard is taken; with none, anchorless mode. A node with no place, which could not be found there, keeps a silent anchor |
| an anchor that says it is carried or sleepy | may be kept | kept by no node: another relay known is taken at once, else a rotation's listen |
| a reboot with a stored anchor | a rotation's listen | as it is |
| a relay that turns sleepy | a rotation's listen | takes the strongest relay it knows that holds mail |
| a burst | at a boot by a person, and at the person's scan | those, and when a person sends a text and the node has no anchor, missed its anchor's last heartbeat or listens for it. At no other time. A burst changes no anchor: while nothing of the anchor is heard the text goes to a relay that answered, and that relay is taken when the next watch misses (the user, 2026-12-10, after the reviews: a switch sends back the mail at the old address, so a burst alone decides none) |
| a ping's answers | one a heartbeat interval | no limit by the interval; a relay still owes one answer at a time, that of the ping whose answer is due first |
| the check of the anchor of `docs/beat-timing-2026-12-08.md` | – | not built: no check state, no burst for it, none of its switches |

What follows from the table and is to be derived in the specification: the longest a
node whose anchor is gone goes without one, nine misses and a listen, about half an
hour; and the widened watches' share of a sleepy node's current.

## Looked at and left

- **A text to a node with no anchor sent after its beat, with the ordinary
  preamble,** as one to a node with an anchor is. The long preamble is 237 ms a
  frame; taking it from every such frame would save about a quarter of the airtime,
  for up to 46 s more a hop between such nodes and a window after each of their
  beats. A change of its own, after this one: built as a switch and measured, then
  the user's yes.
- **A burst when a node has moved from its anchor.** A node on the move misses its
  anchor's heartbeat, and then bursts when its person sends: the row above. Nothing
  more is needed.
- **A person's node on USB that does not reach the mesh.** In the district 7 to 18 %
  of the texts involve one. A node left at home is placed with care by some and put
  on a charger by the bed by others, so the simulator keeps them where they fall.
  What a person on such an island sees is to be checked: how soon a text is given
  back, and that the app says why.

## Plan

1. The user's yes to the table.
2. The specification: "Heartbeat", "Relay choice", "Sleepy nodes alone" and what
   cites them, read and changed; reviewed by two agents apart.
3. The code, from `main` with the timing's commits of `beat-timing`: the anchor's
   follow with the widening watch in place of the check. Reviewed.
4. The scenarios of an
   anchor's restart, a group out of coverage and a mass reboot, and the baseline, on
   many seeds.
5. A board on the roof unit's version takes the new version over the air, on the
   desk, before the gateway is touched.
6. The boards and a phone. Merge.
7. After it: what a person on an island sees, and the text sent after a beat.

## On the boards

2026-12-10, four boards and a phone, the branch's build: the bench scenarios of a
boot, a line, a sleepy node's mail, a sleepy node's boot, its wake by the button and
a text given back pass, and the phone test passes: found, paired, a text sent and
one received, the node updated from the phone.

A board with the code of version 52, the roof unit's, beside one with this build at
a later version began to gather its image within a minute. On the desk three frames
in four fail to decode, between boards a hand apart, so the gathering is slow; it is
left to run to the install before the gateway is given the build.
