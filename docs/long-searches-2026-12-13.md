# Why a few searches cost most of the airtime, 2026-12-13

`docs/capacity-2026-12-13.md` found that in the city cut
`scenarios/review-s4-small.toml` a text's airtime has a median of 0.72 s
and a mean of 6.9 s, and that the 1 % of texts that cost most carry about
two thirds of all text airtime. The owner asked whether that is mainly weak
links. This note measures and explains; it proposes nothing and changes no
rule.

**The answer.** Yes, in the simulator, but through a multiplier. A text
gets long when its message is copied: a hand-over whose ACKs are all lost
looks failed to its sender, which keeps its copy and searches on while the
receiver's copy goes on too (spec "Why the search finds a path", a split).
A copy whose message has already arrived cannot learn so and searches the
mesh until the wrong-hop cap ends it; each of those copies splits again.
Weak links do both halves of the damage: they lose the ACKs that make the
copies (86 % of the first copies of the costliest 1 %), and they take most
of every copy's frames (54 % of that 1 %'s airtime is DATA lost on links
below the receiver's sensitivity). With the same city's noise made even
across nodes the tail is gone (section 7).

## 1. What was measured

Runs at `main` `ecff275b`, the scenarios as they are: `review-s4-small`
seeds 1 to 3 (4 km², settled hour 2 700 to 6 300 s) and `district` seeds 1
and 2 (2.8 km², 900 s settled). A scratch branch, not for `main`, adds two
logs beside the margin log (`bark-sim --margin`), after the settle time:

- every DATA and ACK of a text, a fetch or a fetch's reply: sender,
  receiver, counts, preamble, airtime; whether the receiver got it; the
  power it arrived with and the link's mean power both ways; the receiver's
  noise; and, if lost, what it met;
- every core trace that names a message (forwarded with its attempts,
  failed, returned, seen, copy, refused, deferred, queued, delivered,
  dropped and why, given back), each text's writing, and nodes going dark.

The scratch build gives the same summary as `main` to the byte on seed 1.

**Terms.** A link's *margin* is its mean power at the receiver less the
receiver's sensitivity, −117 dBm raised by the receiver's noise. A *copy*
is counted when a sender's hand-over failed although its receiver had sent
an ACK that took the message: the receiver holds one copy and the sender
another. The *wrong-hop cap* is 64 (spec "Hop count").

## 2. The tail, reproduced

| run | texts | median | mean | p99 | top 1 % | top 5 % | hops median / mean / p99 |
|---|---:|---:|---:|---:|---:|---:|---|
| `review-s4-small` 1 | 2 612 | 0.72 s | 6.87 s | 191 s | 63 % | 83 % | 3 / 7.9 / 197 |
| 2 | 2 638 | 0.70 s | 6.52 s | 151 s | 61 % | 82 % | 3 / 7.2 / 184 |
| 3 | 2 576 | 0.74 s | 7.20 s | 194 s | 57 % | 82 % | 3 / 7.6 / 117 |
| `district` 1 | 481 | 1.29 s | 4.31 s | 42 s | 41 % | 59 % | 5 / 8.1 / 90 |
| 2 | 506 | 1.27 s | 7.52 s | 203 s | 45 % | 76 % | 4 / 9.6 / 143 |

"Top 1 %" is the share of all text airtime carried by the 1 % of texts
that cost most. The capacity note's figures hold on every seed of the city
cut; the district's tail is a little lighter.

## 3. Why a search runs long

Every text in the top 1 % of all five runs made copies: 20 to 25 a text at
the median in the city cut, up to 58; the 95 % of texts that cost least
made 0.1 to 0.3 a text. In the city cut (three seeds pooled, 78 texts in the top 1 %,
7 826 in all):

| what happened to the text | top 1 % | all texts |
|---|---:|---:|
| delivered, with copies: before the delivery | 9 % | 14 % |
| delivered, with copies: after the delivery | 64 % | 51 % |
| never delivered: its address node was tried and never reached | 25 % | 17 % |
| never delivered, other (still in flight at the end, given back) | 1 % | 3 % |
| delivered, no copy | 0 % | 15 % |

The district: 67 % of its top 1 % and 52 % of all its text airtime came
after the delivery; never reached, 9 % and 7 %.

**After the delivery.** Two thirds of the costliest texts' airtime was
spent after their message had arrived. A copy learns that its message
arrived only at a relay whose record says so: the owner, or the relay that
handed the message to the addressed node (spec "Message records", arrived;
spec "Receiving DATA", case 1). The relays the first copy passed answer a
later copy seen, and it goes round them (spec "The ACK", seen), which
leads it away from the path the first copy took, the one path that ends
there. So it searches what is left until it ends otherwise: of the copies
of the city cut's top 5 %, 706 ended at the wrong-hop cap, 453 in a return
whose hand-over failed (spec "Return to parent"), 43 back at their origin,
19 otherwise. A copy that ends at the cap has made about 200
hand-overs.

Text #247 of seed 1, read whole: delivered 17 s after it was written,
over five hops. A tenth of a second earlier relay 97 had handed it to
relay 73, whose three ACKs did not reach 97: the link is 2.3 dB under 73's
sensitivity one way and 8.7 dB under 97's the other, 97 sitting in more
noise. 97 kept its copy, and copies of it searched for 960 s more: 40 copies,
7 899 frames, 677 s of airtime, 15 copies ended at the cap and 10 in failed
returns.

**Never reached.** The address of most texts, 94 %, is a home node: a relay
indoors on USB, with 13 to 15 dB of noise over the floor at the four homes
that cost most in seed 1. The relays round such a home hear its heartbeats,
but most cannot reach it: in seed 1's settled hour 253 DATA were sent to
home 702, and 33 arrived; most senders' links to it were 11 to 16 dB under
its sensitivity. One relay reaches it with 6 dB; for text #342 that relay
had already handed the message elsewhere, and answered every later copy
seen. Every copy then searched to the cap: 50 copies, 11 954 frames,
1 161 s of airtime, nothing delivered.

**What made the first copy.** The first copy of a text, by the link that
lost the ACKs, at the original sender:

| the ACKs' link | city, top 1 % | city, all | district, all |
|---|---:|---:|---:|
| below the sender's sensitivity | 72 % | 59 % | 67 % |
| 0 to 6 dB over it | 14 % | 21 % | 21 % |
| lost to another frame | 13 % | 17 % | 11 % |
| 6 dB or more over it, lost to noise | 1 % | 3 % | 1 % |

The links are the same both ways on average; what differs is the noise at
each end. A sender in more noise than its receiver gets a DATA through and
cannot hear the answer.

## 4. What the frames were

The same texts' airtime by what each frame was, city cut pooled:

| frame | top 1 % | all texts |
|---|---:|---:|
| DATA lost, link below the receiver's sensitivity, long preamble to a sleepy node | 32.1 % | 29.7 % |
| DATA lost, link below the receiver's sensitivity, a hand-over to a relay | 21.9 % | 20.3 % |
| DATA lost, link 0 to 6 dB over sensitivity | 4.9 % | 5.3 % |
| DATA lost to another frame | 4.2 % | 3.8 % |
| DATA lost otherwise: link 6 dB or more, a walker, the receiver deaf or on another channel | 10.3 % | 10.8 % |
| DATA received, ordinary preamble | 15.8 % | 18.7 % |
| DATA received, long preamble to a sleepy node | 6.8 % | 6.8 % |
| ACKs | 4.0 % | 4.6 % |

The district has fewer sleepy last resorts (a quarter of its people's
nodes relay) and more relay hand-overs lost: 41.5 % of its top 1 % below
sensitivity on relay hand-overs, 7.6 % on long frames.

**Why so many frames below sensitivity.** A copy that every neighbour
answers seen, or a search for a home nobody reaches, tries every candidate
at every relay it visits (spec "Next hop"): neighbours without margin
after those with, then the last resorts, the sleepy neighbours, with the
long preamble, 308.8 ms a frame. A neighbour that does not answer costs
three hand-overs of three attempts, nine frames, before it is demoted
(spec "Bans", "Bounds"): of 32 000 (text, sender, neighbour) failures in
the city cut's top 5 %, 60 % were exactly three hand-overs. A sleepy node
that takes such a message forwards it as a relay does, to its own sleepy
neighbours, which is why the largest share of the lost frames below
sensitivity, 48 %, went from one sleepy node to another; 17 % went from a
home to a home, 17 % from a home to a sleepy node.

The sender's view of such a neighbour, its RSSI over the sender's own
noise estimate, had a median of 3.5 dB (10th to 90th percentile 1 to 8
dB): links near the limit as the sender hears them, below it as the
receiver does, its noise 12.4 dB over the floor at the median against
9.3 dB for all receivers. 41 % of the relay hand-overs lost below
sensitivity went to a neighbour the sender counted as having margin.

**Attempts by margin.** Ordinary-preamble DATA of texts, city cut, by the
link's margin at the receiver:

| margin | frames, top 1 % | received | frames, all | received |
|---|---:|---:|---:|---:|
| below −6 dB | 63 294 | 1.6 % | 92 214 | 1.6 % |
| −6 to 0 dB | 54 812 | 16.0 % | 88 812 | 15.9 % |
| 0 to 3 dB | 21 162 | 40.1 % | 37 347 | 40.6 % |
| 3 to 6 dB | 15 824 | 58.1 % | 28 742 | 59.5 % |
| 6 to 10 dB | 15 571 | 69.9 % | 30 185 | 72.0 % |
| 10 dB or more | 36 955 | 82.1 % | 79 613 | 81.6 % |

## 5. The classes asked about

Shares of the city cut's text airtime, the top 1 % and all:

| class | top 1 % | all | measured as |
|---|---:|---:|---|
| weak links: DATA lost on a link below the receiver's sensitivity | 54 % | 50 % | section 4 |
| weak links: DATA lost on a link 0 to 6 dB over it | 5 % | 5 % | section 4 |
| copies searching after their message arrived | 64 % | 51 % | section 3; made by weak links 86 % and 80 % |
| an address node no relay on the search reaches | 25 % | 17 % | section 3; a home in more noise than the relays that hear it |
| the destination not where the address says | 0 % | ~0 % | no top-5 % text went to a stale address; 2 of 78 to a person walking |
| a geographic hole: a search that went round without a copy | 0 % | 15 % at most | texts with no copy, all their airtime, 1.25 s a text |
| congestion: refusals | 0.001 % | 0.002 % | refusing ACKs; the duty cycle deferred 6 920 to 29 272 hand-overs a run, which costs time, not airtime |
| the last hop to a sleepy node | 0.01 % | 0.3 % | DATA with the long preamble to the addressed node |

The first two rows are what the frames were; the next two why the search
did not end, so they overlap. The weak links are the cause in both: they
make the copies and the unreached homes, and they are where most of the
frames go.

## 6. What the airtime bought

City cut pooled:

| | texts | delivered | airtime before the delivery | after it | never delivered | their frames |
|---|---:|---:|---:|---:|---:|---:|
| top 1 % | 78 | 58 | 9 % | 64 % | 26 % (18 at the cap, 2 returns failed) | 101 226 of 334 550 |
| top 5 % | 392 | 345 | 17 % | 60 % | 23 % | 119 892 of 441 031 |
| all | 7 826 | 7 544 | 29 % | 51 % | 20 % (227 still in flight) | 123 367 of 584 365 |

The district: 52 % of its text airtime after the delivery, 12 % on texts
never delivered. Most of the costliest texts are delivered, and quickly:
the median top-1 % text arrived 95 s after it was written in seed 1, 32 s
in seed 2. What the tail buys is a delivery that had happened already, or
none: in the city cut 71 % of all text airtime and 90 % of the top 1 %'s
bought no delivery.

## 7. A test: the same city with even noise

The scenario's noise has two parts the simulator chose: a mean by place
(roof 2, street 3, indoors 10 dB) and a spread over nodes (6 dB) and
channels (2 dB). Links are the same both ways on average, so the noise
alone makes one end hear what the other cannot. The same runs with the
noise changed, `review-s4-small`, seeds 1 and 2:

| noise | text airtime | mean | p99 | top 1 % | copies per 100 texts | delivered a TTL before the end | fetches, replies |
|---|---:|---:|---:|---:|---:|---:|---:|
| as the scenario | 17 950, 17 194 s | 6.87, 6.52 s | 191, 151 s | 63, 61 % | 51, 47 | 98.2, 97.3 % | 22 388, 19 045 s |
| no spread over nodes or channels | 9 688, 13 222 s | 3.69, 4.94 s | 80, 147 s | 58, 56 % | 37, 45 | 98.1, 98.4 % | 9 507, 12 752 s |
| 10 dB everywhere, no spread | 4 872, 7 609 s | 1.83, 2.82 s | 12, 52 s | 44, 49 % | 17, 23 | 98.7, 98.6 % | 6 644, 10 508 s |
| 2 dB everywhere, no spread | 2 331, 2 357 s | 0.87, 0.87 s | 5, 5 s | 11, 12 % | 10, 11 | 99.6, 99.5 % | 2 174, 2 397 s |

(Fetches and replies are over the whole run.) The protocol is the same in
every row. With the noise even and low, copies are still made, one text in
eleven, but end within a few hops, and the top 1 % carries 11 % of the
airtime, no more than a short tail. With the noise even and high, weak
links remain, symmetric ones, and so does part of the tail. Taking the
spread away alone halves the airtime on one seed and takes a quarter off
the other.

## 8. Mailbox fetches and their replies

The same counts per fetch and per reply, settled hour, city cut seeds 1 to
3: 2 679 fetches cost 14 654 s and 3 615 replies 23 631 s, against 53 688 s
of texts. Their tail is the same: the top 1 % of fetches carries 49 to
79 % of fetch airtime, of replies 53 to 66 %; every one of those has copies;
88 to 95 % of all fetch and reply airtime is in messages with a copy; and
their frames are the same kinds, 51 to 61 % DATA lost below the receiver's
sensitivity, most of it long frames to sleepy last resorts. A reply's
copies end mostly at the wrong-hop cap (772 of the top 5 %'s ends) and in
failed returns (411).

## 9. Thirty traces read

The ten costliest texts of each city seed, each followed from its writing
through its first copy, its delivery and its copies' ends, and #247, #342
and #2172 frame by frame:

- 21 delivered, 9 never: 7 at the cap, 2 in failed returns.
- All 30 made copies, 10 to 58 each.
- The first copy came from ACKs lost on a link below the sender's
  sensitivity in 22 texts, 0 to 3 dB over it in 6, and to collisions in 2.
- In 28 the address node, a home in 27 of them, was offered the message
  many times (up to 99 frames) over links mostly 8 to 30 dB under its
  sensitivity, and reached at most eight times, often never.
- In #2172 (seed 2), 100 s after its delivery, eight or more copies of it
  searched at once in different parts of the cut, hops 19 to 94, each
  trying neighbours below sensitivity in turn; relays carrying them were
  held back by their duty cycle.
- None turned on a stale address, a moving destination, a refusal, or a
  missed window at the last hop.

## 10. What the simulator cannot show here

- **Addresses.** A person begins a text only to a home or a fixed relay,
  and replies within ten minutes to the address the text carried
  (`docs/simulator-realism-2026-12-09.md`, piece 2): by construction few
  texts go to an address no longer right, and none did in the top 5 %. A
  stale address would add searches like the unreached homes of section 3,
  ending at the cap.
- **Noise.** The scenario's noise indoors is probably 11 dB too low
  (`docs/radio-model-gaps-2026-12-13.md`), and the spread over nodes and
  channels is a choice, not a measurement. Section 7 shows the tail rests on
  the differences in noise between the ends of a link more than on its
  level. Indoors 11 dB louder, with roofs and streets as they are, widens
  those differences and would make the tail heavier; if roofs and streets
  rise too, as the board's own floor suggests, the differences stay. Which
  holds is for the measurements that note lists.
- **Links.** Mean links are the same both ways; real boards differ in
  power out and antenna, which adds one-way links the simulator does not
  have.
- **Edges.** The city cut is 4 km² and the district 2.8 km². A copy that
  searches to the cap stops after 64 wrong hops wherever it is, so its
  cost may change little, but a return near an edge fails or comes back
  sooner, and how a cascade of copies grows in a city without edges is not
  measured here; S4 at 28 km² was not run.
- **The count of copies.** A copy is counted from a failed hand-over whose
  receiver had sent a taking ACK; a copy made otherwise, by a lost record
  (spec "Why the search finds a path"), is not counted.

## Reproducing

Scratch branch: commit `d9e15b74` on this note's branch, "scratch:
per-frame and per-message search logs", which writes `RUN.margin` and
`RUN.ev` with `--margin RUN.margin`. Scripts in the session's scratch
directory, `long/`: `tail.py` (section 2), `texts.py` (per text: frames,
copies, delivery), `roots.py` and `cross.py` (sections 3 to 5), `ends.py`,
`oneway.py`, `story.py` and `one.py` (sections 4 and 9), `mail.py`
(section 8). The noise variants of section 7 are `review-s4-small.toml`
with `[noise]` `sigma_db` and `channel_sigma_db` 0, and the three means set
to 10 or to 2 dB.
