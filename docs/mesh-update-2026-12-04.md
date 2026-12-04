# The update over the mesh: two causes, two changes proposed

2026-12-04. A proposal for the user's decision; nothing here is built, and
the specification is unchanged. It is the first step of the good-order
plan's work on the update (`good-order-2026-11-29.md`): what goes wrong,
with figures, and then the fewest rules that mend it.

## How it runs today

The rules are spec "Updates over the mesh". Measured on `main` of today:

**The simulator.** `scenarios/mesh-spread.toml`, 25 relays and 25 sleepy
nodes in 2.5 km square, with `[update]` and today's node image, 592 608
bytes: 39 blocks, 2 403 pieces. Seeds 1 to 12, four days each
(`bark-sim sp<seed>.toml --duration-s 345600 --update ..`).

| | least | most |
|---|---|---|
| every node holds the image | 12 of 12 seeds | |
| the median node holds it after | 12.2 h | 18.3 h |
| the last relay | 10.1 h | 29.8 h |
| the last sleepy node | 24.1 h | 31.1 h |
| pieces sent | 125 345 | 144 716 |
| pieces sent to relays that lacked them, lost | 9.3 % | 19.8 % |
| pieces sent to sleepy nodes after their anchor's heartbeat, lost | 0.2 % | 3.1 % |
| pieces from a relay not at home on the channel, sent within a pace of another such relay's | 34.4 % | 51.9 % |

**The boards.** One hop, three boards on a desk (bench scenario
`a4-relay-update`, 2026-12-04): 3.6 h and 4.3 h. The floor, every piece a
gap of 4.16 s after the last, is 2.8 h. Six boards (`a9-many-update`,
2026-12-03): every board within the run's 22 h.

## What goes wrong

### 1. The holders guess who serves a gatherer

A piece names no sender, and a gatherer's section names no helper. So:

- each relay that holds a block the gatherer lacks works out, from the
  sections it hears itself, whether it is the best holder for it (rule 3:
  not at home there, holds more, no farther, more blocks from the first,
  lower ID);
- the gatherer works out, by the same order over what it hears, which
  relay its pieces probably came from, and sends its section on that
  relay's channel.

The two answers differ whenever the two hear different relays, and
neither side can tell. The figures above show the cost: where relays
guess, a third to a half of their pieces go out beside another relay's
for the same gatherer, and 9 to 20 % of the pieces a relay needs are
lost. Where the sender is known, a sleepy node's anchor, 0.2 to 3 % are.

It has been mended four times, each a rule on top:

| | |
|---|---|
| D146 | one holder a channel: before it the pieces took 7 % of each channel's time |
| D196 | a bit in the section, "I hear a relay at home that holds my block", since a relay elsewhere stood back for one the gatherer did not hear: no piece in twelve simulated hours |
| D200 | D196 withdrawn with the standing back it served |
| D247 | a holder stops standing back once the gatherer's section has told the same for a lease, with 2 bytes more in every neighbour's entry: at seed 10 a relay sat at block 1 for the rest of the run |

### 2. A node gives its store to an image before it knows the image is real

A section is not signed. A node that hears an offer begins to gather, and
its one store holds that image from then on. Only blocks 0 and 1, 66
pieces, prove the image: the header's signature is in block 1. Until
then the gather is "unproven", and most of rule 1 is about that state:

| rule today | why it is there |
|---|---|
| an unproven gather is fed only by a block that passes its check (D249) | a forger's junk pieces kept a forged gather alive for good |
| an unproven gather unfed for 3 990.9 s gives way to an older image, and is held off | a forged version hid every real image below it |
| held off only while the older gather is fed (D245) | so that the hold ends when the older image starves too |
| an unproven gather unfed for 104 866 s is given up | so that it ends at all |
| a relay that holds one image and gathers another unproven names the one it holds, except on its helper's channel (D248) | a forged name hid the release the relay held, for up to 29.1 h |
| at a reboot an unproven gather is forgotten, a proven one proven again | the store kept an image nobody had checked |

Three timers, two kinds of feeding and two names in one section, all for
a state that exists only because the proof comes with the image and not
before it.

### 3. The firmware's store

Not protocol, and listed so that it is not lost: the store of pieces is
1 067 lines in the firmware and 2 203 in the core, with the unproven
state in both. Until this week a phone's update made the store forget
behind the task that gathers, which went on with a stale image; that is
mended on the firmware's branch. What the core is told when the store is
taken from it is part of change B below.

## The changes

### A. A gatherer names the relay it asks

| | how it is | how it will be |
|---|---|---|
| the section of a node that gathers | 13 bytes | 19: the ID of the relay it asks follows. A heartbeat with it is 32 bytes, 24.64 ms, against 22.08 ms |
| whom a gatherer asks | nobody; it guesses whose pieces it hears | the first relay it hears whose section says it holds a block the gatherer lacks: one at home on its own channel, else most blocks from the first, then lowest ID, as the guess is ordered today |
| when it asks another | when its guess changes | when no piece has fed it for a lease, 391 s at the longest: the next in that order, and round again |
| where its section goes | every heartbeat on the guessed helper's home channel | every heartbeat on the asked relay's home channel |
| whom a relay streams to | each gatherer it is the best holder for, by rule 3's third item, and not while standing back, unless the gatherer's section has stalled | each gatherer that names it, on a lease as today |
| a sleepy gatherer | its anchor streams, known by the address in its beat (D215) | it names its anchor, as any gatherer names a relay: one rule |
| the neighbour's entry | 2 bytes for how long its section has told the same | not kept |

Rule 3's third item goes whole, and D247 with it. The lease, the two
channels, the sweep, the tail, the gap and the pace stay as they are. A
gatherer still takes every piece it hears.

### B. The table carries the header, so the table is the proof

| | how it is | how it will be |
|---|---|---|
| block 0 | the image's name, 8 bytes of each block's hash, 8 of their own: 2 pieces for today's image | the header's first 210 bytes, which hold the signatures, in place of the name, then the same: 3 pieces for today's image, and for the largest |
| the proof | blocks 0 and 1, 66 pieces, in the store | block 0, at most 3 pieces, 741 bytes, held in memory |
| a node offered a newer version | begins to gather it | asks for its table. It gathers the image, and its store begins it, once the table proves it |
| what an offer can displace | an unproven gather at once, a proven one unfed for 3 990.9 s | a gather unfed for 3 990.9 s. Every gather is proven |
| a table that does not come or does not prove within a lease | — | the node asks the next relay that offers a version above its own, each in turn |
| unproven gathers: their feeding, their giving way, the hold-off, 104 866 s, the reboot rule | six rows of rule 1 | none of them |
| a relay that holds one image and asks for another | names the held one, and the gathered one on its helper's channel | the same, said once: a section offers what the node holds, and the one that carries an ask names what it asks for |

A forged offer then costs a node a lease of asking, 391 s at the longest,
and never a block of its store. The order in which a node tries offers
is the part I am least sure of; the forger scenarios the simulator has
decide it.

### What neither changes

The pieces, the code, the pace and the gap, the runs to sleepy nodes,
the install and everything after it.

## What it costs

- **On the air.** A: 2.56 ms more in a gatherer's heartbeats on one
  channel, about one a rotation. B: one piece more of block 0.
- **Versions.** The heartbeat's section and the table's layout change.
  Every board is updated together before the first deployment, so the
  air format stays 1 (`AGENTS.md`). A gather under way at the update is
  forgotten.
- **Work.** A is the smaller: the core's `update.rs`, the neighbour
  table, the wire. B reaches `bark-image`, the core, the firmware's store
  and the simulator's forger.

## How they are judged

Each alone against `main` on the same seeds, and they land only if
nothing is worse:

- the twelve seeds above: every node holds the image; the last relay's
  and the last sleepy node's time; pieces sent; pieces lost; pieces
  beside another relay's;
- the three update scenarios of `bark-sim/tests/scenarios.rs` on their
  seeds, the forger's among them, and for B the hours a forged name
  hides a release;
- the district with texts, as `mesh-update-2026-11-07.md` ran it:
  delivery and latency unchanged;
- then the boards: `a4`, `a5`, `a9`.

A is expected to bring the relays' loss towards the sleepy nodes' and to
cut the pieces sent; by how much is what the run is for. If it does not,
it is not built.

## Decided

2026-12-04, by the user:

- **A is not built.** Nodes tell their state and their neighbours act on
  it alone; a gatherer naming a relay is a request to one node. Several
  senders are also less of a fault than section 1 above makes them: any
  64 distinct pieces give a block back, and 1.9 to 4.1 % of the pieces a
  gathering relay heard were ones it had. What they cost is airtime on
  the gatherer's channel and some collisions, as relays at home
  elsewhere do not hear each other's pieces there.
- **B is built**, by the steps of `AGENTS.md`, "Changing the protocol",
  once the firmware's work is on `main`.

## B, step 1: the list

Written 2026-12-04, before the specification is touched. Three things
differ from the table under "The changes" above; the user agreed to them
the same day:

- **Versions take turns, not relays.** A piece names no sender and a
  section no helper, and A, which would have named one, is not built. So
  a node cannot ask one relay. It names a version, and whoever holds it
  and hears streams its table.
- **A lease without an ask in every round.** A relay's section on one
  channel names what it asks for and not what it holds. Were a forged
  version asked for without a pause, the relays at home on that channel
  would never hear the release the relay holds.
- **The table has no entry of its own.** The header's signature covers
  the hash of the table's entries, so the proof checks every byte of
  block 0 that is used.

| | how it is | how it will be |
|---|---|---|
| block 0 | the name, 32 bytes; 8 bytes of the hash of each block from 1; 8 of the hash of all that. 32 + 8 × blocks bytes: one piece up to 26 blocks, two up to 48 | the header's bytes 0 to 209, its signed part and both signatures; then 8 bytes of the hash of each block from 1. 202 + 8 × blocks bytes: two pieces up to 36 blocks, three up to 48 |
| the image's name | the SHA-256 of the header's signed 80 bytes, carried by block 0 | not used on the air: the signed bytes themselves are in block 0 |
| block 1 | begins with the header, checked against the name | begins with the header, checked against block 0's copy: the same 210 bytes, then zeros |
| the header, and the image as packed | | unchanged; the format stays 2 |
| the proof | blocks 0 and 1 in the store: the header's version, shape and signature, and its table hash against block 0 | block 0 alone, the same four checks, on its pieces held in memory, 741 bytes at most |
| a block 0 that decodes and fails | its own entry fails: gathered again. Its proof fails: the image is forgotten and held off for 104 866 s | its proof fails: its pieces are taken again, as any block's, while the ask lasts |
| a section offers its image | when it holds blocks 0 and 1: `complete` 2 or more | when it holds block 0: `complete` 1 or more |
| a node that hears an offer above what it runs, holds and gathers, and its policy takes | gathers it: its store begins the image | **asks** for it: it takes the pieces of block 0 only, in memory. Once they prove the image it gathers it, from block 1, and its store begins it then |
| how many at once | one gather | one gather, and one ask beside it |
| when it asks | at once without a gather; with an unproven gather at once for a newer image, after 3 990.9 s unfed for an older; with a proven gather after 3 990.9 s unfed, for a newer | while it has no gather fed within 3 990.9 s |
| how long an ask lasts | 104 866 s unfed, then given up and held off for as long | its own lease: two of its rotations and a heartbeat's lateness, 391 s at the longest; a sleepy node's two beat periods and the lateness, 601 s |
| an ask that ends unproven | | the next begins: for the newest version offered below the one just asked for. After the oldest the node asks for none for a lease, and then begins again with the newest |
| a gather | proven or not | proven. It ends when the image is installed or rejected, or when a newer image's ask proves |
| what a gatherer's section names | its gather; while that is unproven and it holds another image whole, the held one, except on its helper's home channel (D248) | on the home channel of its ask's helper, the image asked for, with `complete` 0. Elsewhere, and while it asks for none, what it would without the ask: its gather, else the image it holds |
| where the ask's section goes | every regular heartbeat on the helper's home channel; a sleepy node's every beat | the same. The helper is, as today, the best holder it hears of that version |
| an anchor's heartbeat that its sleepy nodes gather from | names what it streams them, not an unproven gather | names what it streams them, not its ask |
| whom a relay streams to, the lease, the two channels, the sweep, the tail, the gap, the pace, the runs | | unchanged. An asker's section says it lacks block 0, and block 0 is what a stream begins with |
| pieces of blocks from 1 heard while asking | kept in the store | not taken: the store has not begun |
| fed | a proven gather by every piece; an unproven one by a block that passes (D249) | a gather by every piece it takes |
| unproven gathers giving way, the hold-off and its four versions, 104 866 s | rule 1's table | gone |
| at a reboot | an unproven gather forgotten, a proven one proven again | a gather is proven again from the table its store kept; an ask is not kept |
| a version rejected: staging failed, or its policy refuses | held off for 104 866 s | policy: asked of the firmware once, as today. Staging: the image is forgotten and may be asked for again in its turn |
| what the core tells the driver | `Offered`, `StorePiece`, `Unproven` | `Offered`, `StorePiece` for a table's piece and for a gather's; `Unproven` goes |
| what a forged offer costs | the store, for up to 3 990.9 s while a real offer waits; a release hidden on the forger's channel for up to 29.1 h (D248) | no store. An ask's lease in each round: with the four images a node keeps of its neighbours' sections all forged, four leases in five, 26 minutes of every 33 on the forger's home channel |
| what junk pieces of block 0 cost | the block fails and is gathered again, without bound, as for any block | the same, and the proof is checked once for every table decoded |

Not changed, and a forger's lever today as after B: a node keeps at most
four images of its neighbours' sections, and a fifth takes the place of
the lowest version. Four forged versions above a release, from four
forged nodes, leave its holders kept as naming none.

## B, steps 2 and 3: the specification, reviewed

The text is on the branch `update-table-proof`. Three agents read it,
one to break it, one to edit it hard, and a third after the corrections.
What they found and what was done, where it changes the list above:

| found | done |
|---|---|
| "ask" is the neighbour status's word | the step is a **seek** |
| a forged relay taken for the helper heard the seek alone, as its section went on that relay's channel only | while a node seeks, every regular heartbeat carries its section, naming the image sought. The lease without a seek stays, now for every channel |
| a heartbeat lost left a channel's holders without the seek | the same: every heartbeat, not one a channel |
| an image that fails as it is staged, or was swapped back, counted again each round | its version is kept in the page of versions given up, and the policy takes none kept there |
| a sleepy node listened after its anchor's heartbeat only while it gathered | while it seeks or gathers |
| a relay standing back for a better holder (rule 3, D247) stops only once the section has told the same for a lease, and a seek ends first | no relay stands back for block 0 |
| a proof checked as the lease ended was thrown away | the seek ends once a block 0 being checked is checked |
| block 0's pieces were dropped at each seek's end | kept until another image is sought |
| a section naming a real version with other blocks made its proof fail | the round is over images, not versions; the node already keeps them so |
| what a forger can still do was understated | "What the protocol omits" tells three things: four forged images from four nodes hide every release below them; a starved gather beside a forged image is named a lease a round, too short for a relay that stands back to stop; a forged seek draws up to 32 pieces from each holder |

Left for the code's step: the bytes a node keeps for an update, 1 960
today, and the other documents the change reaches
(`core-interface.md`, `bark-fw/README.md`).

## B, step 4: the code's shape

Read: `bark-image/src/pieces.rs`, the core's `node/relay/update.rs` and
`update.rs`, the driver's `Updates`, the simulator's `update.rs`, the
firmware's `update/mesh.rs`.

| | how it is | how it will be |
|---|---|---|
| the core's state, `Spread` | one `gather`, proven or not; four versions held off; the last version offered | a `gather`, always proven; a `seek` beside it, the image, the pieces of block 0 handed on and when it began; the place in the round; for each of the four images kept, whether the policy was asked and took it |
| `Gather::proven`, `PROOF_BLOCKS` 2, `streamed`, `Hold`, `hold_off`, `held_off`, `expire`, `unproven_within`, `Action::Unproven`, `Updates::unproven` | | gone |
| the policy's answer | `UpdateStore::Gather` in answer to `Action::Offered` | `UpdateStore::Takes(image)`: the offer counts |
| a seek to the driver | | `Action::Seek(image)` as it begins; block 0's pieces by `Action::StorePiece`, which are the seek's alone, as a gather holds block 0 |
| the driver's answers to a seek | | `UpdateStore::Gather { image, from: 1 }` once block 0 proves, and its store begins then; `UpdateStore::Block { index: 0, ok: false }` for a block 0 that fails, whose pieces are taken again |
| `UpdateStore::Rejected(version)` | proof or staging failed; held off | staging failed: the gather ends and the image counts no more; the driver keeps the version in the page of versions given up |
| the section | `section`, `streamed`, `restates_on` | one function of the seek, the gather and the held image; a seek's on every regular heartbeat |
| standing back, `streams_to` | for any block | not for a section with `complete` 0 |
| `Image::pieces(0)` | 32 + 8 × blocks | 210 + 8 × (blocks − 1) |
| `bark-image`: `Table`, `Tabling`, `check_proof`, `name` | the name, the entries, the table's own entry; the proof of a header and a table | the header's 210 bytes and the entries; the proof of a table alone; `name` goes |
| `bark-image`: the table sought | | a type of its own in memory: three pieces at most, decoded as any block is, proven, then handed to the store |
| `bark-image`: `Store` | begins on an offer; proves at block 1 | begins with a proven table, which it writes to its head; checks block 1's header against it; after a reset proves it again |
| the simulator's store | counts pieces; a forged image never decodes | the same with a seek: a forged image's block 0 never passes |
| the firmware's task | offer, gather, proof at block 1, `unproven` | offer, seek in memory, proof, begin the store, gather |

Built in two parts, each by an agent in its own checkout: the image
crate, the core, the driver and the simulator first, judged by the
simulations below; then the firmware.

## B, step 5, first part: the image crate, the core, the simulator

Built on `update-table-proof` by an agent, 2026-12-04. Where the code
differs from the shape above: one `Table` type serves a holder and a
seek, decoding in place; the store's lanes are the blocks from 1, 47 of
them. What the specification left open and the build chose: images of
one version take their turn in falling order of key, blocks and last
block; the policy's answer is kept while the neighbour table keeps the
image; a gather's pieces are still taken, and feed it, while a seek
runs. A node keeps 2 032 bytes for the update, 72 more.

## B, step 6: the simulations

`scenarios/mesh-spread.toml` with today's image, seeds 1 to 12, four
days, `main` against the branch:

| | `main` | branch |
|---|---|---|
| every node holds the image | 12 of 12 | 12 of 12 |
| the median node, mean of the seeds | 13.8 h | 13.4 h |
| the last relay, mean | 19.8 h | 18.8 h |
| the last sleepy node, mean | 27.8 h | 28.5 h |
| pieces sent, mean | 135 002 | 133 639 |
| pieces lost to sleepy nodes, mean | 1.27 % | 1.45 % |

Seed by seed the two swing both ways: the last relay at seed 5 went
from 21.3 h to 34.0 h, at seed 12 from 22.7 h to 9.9 h. Seeds 13 to 24:
the last relay 14.8 h to 14.4 h in the mean, the slowest 25.9 h to
17.4 h. The sleepy nodes' loss is block 0's tail after a seek has ended.

The forger's scenario, release at 8 h: on `main` each forged gather held
a store for 104 866 s. On the branch no store; at seed 1 551 seeks, the
longest 600.9 s, a sleepy node's lease.

**Worse, and accepted by the user, 2026-12-04:** a release that follows
another within hours reaches the last node later, at seed 5 after
21 464 s against 15 524 s. A node that gathers seeks nothing newer until
its image is installed. `main` has the rule too, for a proven gather,
which took 66 pieces; a proof now takes three, so nearly every node is
gathering the first release when the second appears. The other way, a
gatherer that also seeks, would let a forged image take half of every
gatherer's sections.

## B, step 5: the first part's review, and one signature in the table

An agent set to break the first part's code found one fault in the
format and four in the code.

**The format.** The table carried the header's bytes 0–209, two
signature slots among them, and the proof asked only that one slot
verify. A copy of a real table with the other slot changed therefore
passed. The node then held block 1's header against the changed one,
failed block 1 for good, a reboot included, and passed the changed
table on. No key was needed.

| | was | is, agreed by the user 2026-12-04 |
|---|---|---|
| the table's first part | the header's bytes 0–209 | its bytes 0–79, then the one signature of the key the section names: 144 bytes |
| the table | 210 + 8 × (blocks − 1) bytes, three pieces from 37 blocks | 144 + 8 × (blocks − 1) bytes, two pieces up to 44 blocks, three up to 48 |
| the proof | a signature verifies under a held key | the signature verifies under the key named, which the node holds; the padding is zero |
| block 1's header | the table's 210 bytes, then zeros | the 80 bytes, the key and its signature in the first slot, then zeros |
| an image with two signatures | travelled whole | keeps the named one over the mesh; whole from a phone or over USB |

A key is still changed as before: a release signed with the old key
holds both, and the next is signed with the new one. A node that missed
the first of the two takes the second from a phone or over USB.

**The code**, mended with it:

- a seek went on when its image no longer counted, and a gather could
  begin for an image not above what the node holds;
- a seek waited for its driver's answer without a bound;
- the driver's answers did not name their image and could reach the
  next seek;
- a store begun before it was opened could wipe a gather it would have
  taken up again.

A second review, of the mended code, found the proof sound, every byte
of the table checked, and six faults around it, mended in turn:

- a gather taken up again with blocks stored past its first gap stuck
  on the first of them, a fault `main` has too: the store now tells the
  core every block it holds;
- a holder whose header named one key in both slots could send the slot
  that does not verify;
- the store could not say that it cannot take an image now, as during a
  new image's trial: the core now gathers only when the store answers,
  and the seek goes on to its lease until then;
- a gather kept from before a reboot could cross one just asked for;
- a forged heartbeat could end a seek: a seek now ends early only when
  the node itself holds or gathers that version or a newer one, or its
  policy takes it no more.

Left as they are: the core waits without a bound for the driver's check
of a table, which the driver's contract answers at once; and a release
signed with two keys is named differently by holders whose key lists
differ, so that their first two blocks spoil each other's. A release
signed with one key, as a key change needs, has no such case.

Over seeds 1 to 24, `main` against the branch: every node holds the
image in all 24 on both; the median node 13.7 h and 13.5 h, the last
relay 17.3 h and 17.8 h, the last sleepy node 27.5 h and 28.0 h, pieces
sent 135 100 and 134 600, pieces lost to sleepy nodes 1.3 % and 1.5 %.

## B, step 5: the firmware's part and its review

The firmware follows the change in one task: a table sought in memory,
its proof, the store begun when the core asks. A review set to break it
found four faults that change no rule, mended: an update from a phone
made the store forget a gather the core went on believing in; an offer
waiting in a queue of 8 could be lost for good, and a forger could fill
it; the store's answer to a gather could come after the seek had ended;
and a staged image was claimed and not served until the reboot.

Two findings change a rule, agreed by the user 2026-12-04:

| | was | is |
|---|---|---|
| a table that fails its proof | taken again from its first piece, within the seek | ends the seek |
| a version given up | whenever its staging fails | when the image fails its check as it is staged; after a flash error the image is kept and staged again |

The first bounds the signature check, 45 ms, at one a seek: a table of
one piece otherwise costs a check for every forged frame, about 30 % of
the processor. A real table spoiled by a bad piece waits for the next
seek, a lease at most in the round of one image.

A last review before the boards, of the whole branch, found more, all
mended: a node with no working store sought for ever, since the policy
is now answered without the store's task; holders sent blocks from 1 to
a node that only seeks; a staging cut short by the flash was tried
again every minute, each try an erase of a page, and now waits twice as
long each time; an answer to a gather could be set aside as stale,
leaving the core and the store on different images, so the core now
takes every such answer as what the store gathers; an update begun from
a phone could start in the staged slot while a gather began there; and
an image staged over USB left the store's gather behind it, to fail
later and be given up.

The store's decoded blocks lie in the staged slot, which a phone's
image is written into, so a gather cannot outlast a phone's update: the
store drops it, the core is told, and the version may be sought again.
The spec's line for when a gather ends says so; agreed by the user,
2026-12-04.

Over seeds 1 to 24 after these: every node holds the image in all 24;
the median node 13.6 h, the last relay 18.0 h, the last sleepy node
27.9 h, pieces lost to sleepy nodes 1.4 %. Seeds 18 and 24 changed,
holders no longer streaming to seekers; the others are as before.

Then read whole by the author of this note: the core's part, the table
and the store, the firmware's task and the phone's begin. One fault
more: a store whose head could not be read at boot still told the core
of the gather a reset left. The decision is D271.

## The record kept, and an upload left

Two faults of the node's own, found in that read and agreed with the
user, 2026-12-04; neither changes a packet. Both are built on the
branch; the decision is D272.

| | was | is |
|---|---|---|
| the record page | erased as a staging began, so a staging that failed its check or was left, and an image swapped back, left a node that no longer offered the image it ran | erased only once the staged image has passed every check, then written with the staged image's header and beside it the running image's; an image finds its own header by its version |
| a record the loader refused | erased at the next boot | its magic cleared, a second write to the word, which the chip allows between erases; nothing erased |
| an upload a phone began and did not commit | held the staged slot until the node reset, so the mesh gathered nothing | kept while a paired phone is linked and for the delivery TTL, 600 s, after the last one's link ended; then dropped |

The loader and the image's format are as they were: the header holds
the image's own hash and signature, so an image cannot carry it.

Reviewed adversarially: no way found for the loader to take bytes it
has not checked. One older fault found and mended: a commit refused
for the image's hash, its table or the flash dropped the upload and
left the slot marked as held. Recorded and left: the tests model a cut
during the erase more simply than the flash behaves; traced by hand,
the real case leaves a page the loader refuses.

Still to do: the boards, scenarios a4, a5, a8, a9 and s3, an image
swapped back that serves itself again, an upload left and dropped, and
a phone.
