# Two faults at boot

Found on the bench and in the code on 2026-11-30, while the grace-hour cut
(`cuts-2026-11-30.md`) was tested; the user agreed to both changes the same day.
This note holds each change as a list, its plan and what was done
(`AGENTS.md`, "Changing the protocol").

## 1. A check before the first reading of any channel

**What goes wrong.** Listen-before-talk reads a channel busy above its noise floor
+ 6 dB. A node that has no reading of any channel takes the floor as −118 dBm, the
threshold −112 dBm. The sweep keeps its reading of the home channel for up to one
sweep interval, so a node whose home channel is channel 0, the first swept, has no
reading when its boot burst starts 1.8 s after the boot. Wherever the noise is
above −112 dBm every heartbeat of the burst then reads busy and is skipped.

Measured: bench scenario `d254-sleepy-boot`, boards b41e and f308 at a desk with
noise of −90 to −94 dBm, `main` `552cc947`: 13 of 13 burst heartbeats skipped,
every run, with the stored home channel 0. It passed on 2026-11-28 with the stored
home channel 2.

| | as it is | as it will be |
|---|---|---|
| a check on a node with no reading of any channel | judged against −118 dBm + 6 dB | its reading is the first of its channel's noise floor; the check is busy only by a preamble or a packet in progress |
| every other check | unchanged | unchanged |
| the readings a sweeping node's checks give | none to the floor | none but that first |

What it costs: a first check taken under a foreign signal the modem does not
detect reads clear, and that one reading stays in its channel's median until
others outweigh it: the next sweep's reading for a relay, 13 s; the next beat's
for a sleepy node.

## 2. A node its battery turned sleepy, after a reboot

**What goes wrong.** The specification says a node its battery turned sleepy
relays again when its battery is high while it is fixed. The node keeps why it is
sleepy in RAM alone, and both paths at boot build it as sleepy for another reason.
So after any reboot, an update's among them, it stays sleepy on battery however
full its cell: a solar unit that once ran low would relay again only when a
person holds its button or plugs it in.

| | as it is | as it will be |
|---|---|---|
| stored state | whether it is a relay | and whether its battery turned it sleepy |
| a boot on battery with that kept | sleepy, for good | sleepy, its battery low until a reading at or above the high level; then a relay again while fixed |
| the record | flags `0x01`–`0x20` | flag `0x40` more; the layout stays, as older records leave it zero |
| writes | at each change of role | the same: the flag changes only with the role |

One state is not kept: a node its battery turned sleepy that has read high since
while carried comes back with its battery low, and relays again at its next
reading at or above the high level, not at once when it is fixed.

## Steps

1. The lists above.
2. The specification: "Busy estimate" (1); "Sleepy nodes" and node.md "Implementation
   notes" (2).
3. Two agents review the specification's change, one to break it, one to edit it.
4. The code's plan: below, once written.
5. An agent builds each in its own checkout; reviewed, then reviewed adversarially.
6. Every scenario against `main` on the same seeds; then `d254-sleepy-boot` on the
   boards with the stored home channel 0, and a reboot of a board its battery
   turned sleepy.
