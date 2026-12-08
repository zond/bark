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
2. **The check after two missed watches is most of a sleepy node's
   battery.** The node listens up to a rotation, 195 s. That listen is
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
| a heartbeat's flags | bit 6 **regular**: the heartbeat is in its sender's slot; bit 7 spare | bit 6 **timed**: the timing follows; bit 7 spare. No regular flag |
| a heartbeat's bytes | 13, or 26 with an update's section | the same, and the timing after them when the flag says so: 1 to 3 bytes |
| the timing | none | the time from the sender's latest slot on this heartbeat's channel to this heartbeat, in units of 16 ms, rounded to the nearest; counted in groups of 7 bits as a DATA's hop count is |
| who sends it | – | a relay, in every heartbeat without the ping flag, unless the timing is 0. A sleepy node's heartbeats and a burst's carry none |
| a slot's heartbeat on time | has the regular flag | carries no timing: it starts within half a unit, 8 ms, of its slot |
| a slot's heartbeat late | has the regular flag | carries its lateness: one byte |
| a heartbeat that is no slot's (an answer, one at a change) | has no regular flag | carries its timing; one that falls due on a channel within the lateness after that channel's slot, the slot's own not yet sent, goes as the slot's |
| a neighbour's slots | timed from the last regular heartbeat heard | timed from any heartbeat of a relay without the ping flag |
| a sleepy node's time expected | kept from the earliest regular heartbeat, moved later only by drift; another heartbeat of the anchor moves nothing | set by every heartbeat of the anchor that times it |
| a sleepy node that has no timing for its anchor | times it while it chooses, else checks the anchor | the same; rare, since an answer times its sender |
| checking the anchor, after two rotations without its heartbeat | listens a rotation | begins a burst, and decides when the burst has run: the anchor heard, it stays; else the strongest relay heard; nothing heard, the anchor stays and the node watches as before |
| checking the anchor, the burst not paid for | – | listens a rotation, as it is |
| the other listens of a rotation (first choice, after a reboot, an anchor turned carried or sleepy, an anchor with no timing) | – | as they are |
| an update's run of pieces to sleepy nodes | follows the anchor's regular heartbeat on its home channel | follows it only when that heartbeat is on time |
| a sleepy node's listen for a piece | after its anchor's regular heartbeat | after its anchor's heartbeat on time |
| the relay's window for a neighbour's heartbeat due | the slot less the lateness and the drift, to the slot plus them and an airtime | the slot less the drift, to the same end |
| ping answers | one a heartbeat interval at most | as they are |

## Open inside the change

- **The unit.** 16 ms in the runs. Smaller is more exact and asks more of
  the firmware: a slot's heartbeat counts as on time only if it starts
  within half a unit of its slot, the channel's check included. The
  simulator's starts 3.88 ms after its slot on a clear channel. To be
  measured on the boards with a bench-only log line before the unit is
  fixed.
- **A relay whose slots are not yet set** (from boot to the end of its
  boot's burst). The specification's change must leave it no heartbeat
  that reads as a slot's on time.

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
