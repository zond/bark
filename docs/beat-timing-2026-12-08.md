# A heartbeat tells its timing, and a burst replaces the anchor's check (2026-12-08)

A change to the protocol, cleared by the user on 2026-12-08, made in the
order of `AGENTS.md`, "Changing the protocol". This note holds the
reasons, the list, the plan, and a log of each step as it is done.

## What goes wrong

A sleepy node wakes for its anchor's heartbeat on the anchor's home
channel once a rotation, and times the wake from when it last heard one.
Measured in the simulator on `main` (branch `measure-watch-misses`, never
merged; eight scenarios, the same seeds for every variant):

1. **A late heartbeat spoils the timing.** A heartbeat may start up to
   872.8 ms after its slot and does not say so. A node that timed its
   watch from a late one expects the next late; when that comes on time
   it has started before the watch opens. This is 1 to 7 % of all missed
   watches, 15 % in the most crowded scenario.
2. **The check after two missed watches is half a sleepy node's
   current.** The node listens up to a rotation, 195 s. That listen is
   45 to 50 % of a sleepy node's mean current in the busy scenarios.
3. **The check is the wrong tool.** Of the nodes that miss twice, about
   two thirds are out of reach of every relay and hear nothing in the
   listen, and for about a quarter another relay is the answer. A burst
   finds either out in 4 s.

## What was measured

Listening is seconds per sleepy node and hour; the scenario is the strip,
64 829 sleepy nodes and 807 relays, one seed. The other scenarios agree.

| | listening | mean current | delivered | watches missed for a late heartbeat |
|---|---|---|---|---|
| `main` | 249 s | 0.53 mA | 76 102 | 16 927 |
| timing in heartbeats, the check kept | 244 s | 0.52 mA | 76 001 | 1 |
| timing, and a burst for the check | 93 s | 0.28 mA | 76 512 | 2 |

- The burst costs a sleepy node 0.19 s of airtime, about once an hour,
  and a relay 2.1 s of answers an hour in the strip, 0.6 % of its bucket,
  with the limit of one answer a heartbeat interval kept. The busiest
  relay's airtime is unchanged.
- The timing costs a relay 0.03 to 0.14 s of airtime an hour. A slot's
  heartbeat was late, and so carried one byte, 2 % of the time in the
  dense scenario, 19 % in the strip and 33 % in the most crowded.
- With the regular flag gone and a run of pieces sent only after a home
  heartbeat on time, no sleepy node listened for a piece that did not
  come; 1.5 % (dense) to 26 % (most crowded) of home heartbeats were late
  and sent no run. An update's spread in a scenario made for the test was
  slower by less than the seeds differ.

Tried and not taken:

- a ping on the anchor's home channel alone before the listen: 7 % of
  rounds ended with the anchor's answer, and listening fell by 4 %;
- taking an anchor from ping answers alone, with no rotation's listen
  anywhere: 21 % fewer messages delivered in the strip, and worse anchors;
- opening the watch one drift early instead of three: the misses for a
  heartbeat already begun came back;
- lifting the limit of one answer a heartbeat interval: 0.5 % more
  delivered in the strip for 1.6 % of the worst relay's bucket. Left as
  it is; a change of its own if wanted.

## The change

| | as it is | as it will be |
|---|---|---|
| a heartbeat's flags | bit 6 **regular**: the heartbeat is in its sender's slot; bit 7 spare | bit 6 **timing**: the timing follows; bit 7 spare. No regular flag |
| a heartbeat's bytes | 13, or 26 with an update's section | the same, and the timing after them when the flag says so: one or two bytes |
| the timing | none | the time from the sender's latest slot on this heartbeat's channel to the heartbeat's start, in units of 12 ms, rounded down; written as a DATA's hop count is |
| the unit | – | 12 ms: the smallest with which two bytes reach the longest rotation, 195 s |
| the start | – | when the frame would have begun with an ordinary preamble, so that a hearer need not know its preamble |
| who sends it | – | a relay, in every heartbeat but a burst's and a slot heartbeat on time. A sleepy node's heartbeats carry none |
| a slot heartbeat on time | has the regular flag | carries no timing: it starts less than 12 ms after its slot |
| a slot heartbeat late | has the regular flag | carries its lateness: one byte |
| a heartbeat that is no slot's (an answer, one at a change or a channel move) | has no regular flag | carries its timing, 0 written out; one with the ordinary preamble that starts on a channel within the lateness after that channel's slot, the slot heartbeat neither gone nor skipped, is the slot heartbeat |
| a relay before its first slot is set | answers pings | sends only its burst's heartbeats |
| a neighbour's slots | timed from the last regular heartbeat heard | timed from any heartbeat with neither the ping nor the sleepy flag |
| a sleepy node's time expected | kept from the earliest regular heartbeat, moved later only by drift; another heartbeat of the anchor moves nothing | set by every heartbeat of the anchor that times its slots |
| the watch's early side | three drifts | the unit and three drifts |
| a sleepy node that has no timing for its anchor | times it while it chooses, else listens a rotation | listens a rotation when its first choice ends or whenever it takes such an anchor; rare, since an answer times its sender |
| checking the anchor, after two watches without its heartbeat | listens a rotation | begins a burst, at a random time within 247 ms, and decides when it has run as at the end of the listen: a frame of the anchor heard, or no relay, the anchor stays; else the strongest relay heard |
| checking the anchor, nothing heard at all | watches as before, checks again once it has heard a frame | the same |
| checking the anchor, no burst possible (the bucket, no place) | – | listens a rotation, as it is |
| the other listens of a rotation (first choice, after a reboot, an anchor turned carried or sleepy, an anchor with no timing) | – | as they are |
| a burst runs | 3 734.2 ms after its last heartbeat | 3 741.9 ms: an answer may be a slot heartbeat with a section |
| an update's run of pieces to sleepy nodes | follows the anchor's regular heartbeat on its home channel | follows its slot heartbeat there only when that is on time |
| a sleepy node's listen for a piece | after its anchor's regular heartbeat | after its anchor's slot heartbeat on time |
| the relay's window for a neighbour's heartbeat due | the slot less the lateness and the drift, to the slot plus them and an airtime; 1.84 s | the slot less the unit and the drift, to the same end; about 1 s |
| the reply reserve | 845 ms, with heartbeats of 14.4 ms | 864 ms, with heartbeats of 15.68 ms |
| a heartbeat rejected | – | one with the timing flag and the ping or the sleepy flag, or whose timing is missing or written in more bytes than it needs |
| ping answers | one a heartbeat interval at most | as they are |

## Open inside the change

- **The unit on the boards.** The specification derives 12 ms, rounded
  down, where the runs above used 16 ms rounded to the nearest: a slot
  heartbeat is on time if it starts less than 12 ms after its slot, the
  channel's check included. The simulator's starts 3.9 ms after. To be
  measured on the boards with a bench-only log line, and the core's
  interface (`core-interface.md`) is to bound both ends: how soon after
  the core asks a transmission starts, and how exactly a reception's end
  is told.
- **A node whose burst hears nothing.** It keeps its anchor and checks
  again only once it has heard a frame, as after today's listen. A burst
  hears 4 s where the listen heard a rotation, so "nothing heard" is
  weaker evidence that the node is out of reach: its ping may have
  collided at the anchor. If the anchor's slots have moved meanwhile, by
  a reboot, and the channel is quiet, the node hears no frame in its
  watches and never checks again. Put to the user 2026-12-08.
- **When the check's burst begins.** The nodes of one anchor miss the
  same two watches and would begin their bursts within the clocks' drift
  of each other, about 40 ms, and collide on every channel. The
  specification has them begin at a random time within 247 ms, a burst's
  length: far enough apart for the channel's check to see another's
  heartbeat, near enough for one answer on their shared home channel to
  reach all of them while their bursts run. To be measured against no
  delay and against a heartbeat interval, with an anchor that reboots.
- **A heartbeat held behind another.** The core sends one heartbeat at a
  time, so a slot heartbeat that comes due while an answer waits in its
  backoffs starts later than the lateness allows, past the watch's late
  side. So it is on `main` since the burst's answers (D254); not part of
  this change, to be measured with it.
- **Figures to measure again as built:** the sleepy node's mean current
  and days (spec "Delivery", power; "Beats"; `node.md`), with the unit
  of 12 ms and the reserve of 864 ms.

## Plan

1. This list. *Done 2026-12-08.*
2. The specification: heartbeat, neighbour table, relay choice, updates
   over the mesh, packet formats; `core-interface.md` and `node.md` where
   they reach it; the roadmap's decision.
3. Two agents review the specification's change apart from each other,
   one to break it, one to edit it hard.
4. The code's plan: `bark-proto` (`heartbeat.rs`, `relay/anchor.rs`,
   `relay/update.rs`, the packet's coding), the simulator's counts, the
   firmware's use of the regular flag if any.
5. Agents build, each in its own checkout; reviewed, then reviewed
   adversarially.
6. The simulations against `main` on the same seeds; the boards (a sleepy
   node and its anchor, a missed anchor, an update to a sleepy node); the
   phone.

## Done

- 2026-12-08: the measurements above; the list; the user's yes, with the
  answer limit kept and the unit to be settled on the boards.
- 2026-12-08: the specification's draft (step 2): `protocol.md` and the
  roadmap's D274; `phone-link.md`, `node.md` and the manual say nothing
  the change makes untrue. Two reviews (step 3), one to break it and one
  to edit it, apart. Taken from them: a heartbeat becomes the slot's by
  when it starts, not by when it falls due, and is then the slot
  heartbeat in every respect; a heartbeat that is no slot's writes a
  timing of 0 out, so that only a slot heartbeat on time goes without;
  the long preamble's answers never become a slot's; the sleepy flag
  excluded where slots are timed; a node with no place listens a
  rotation; one definition of the listen for the anchor; the reserve and
  the channel move's figures with the timing; the flag named timing; the
  term slot heartbeat. The list above is as the specification now reads.
- 2026-12-08: a second review, to break the corrected text. Taken: the
  check's burst begins at a random time within 247 ms; a node with no
  timing for an anchor it takes listens for it, whenever it takes it; a
  listen or a check never keeps an anchor last heard carried or sleepy;
  a section is read by the heartbeat's length; the reserve is 864 ms; a
  burst ended sets the first slot as one gone. Not taken: dropping the
  rule that makes an answer on the slot's channel the slot heartbeat
  (the user asked for it); skipping a slot heartbeat held past the
  lateness (left with the open item above, to be measured).
