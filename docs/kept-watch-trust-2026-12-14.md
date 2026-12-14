# A sleepy node that keeps its watches across a reboot trusts its anchor until a miss (2026-12-14)

Roadmap D297, cleared by the owner on 2026-12-14. It narrows how D294 keeps a sleepy
node's watches across a reboot it closed for (spec "Relay choice", After a reboot).

## What goes wrong

A sleepy node back from such a reboot counts its misses from one, so that its first
watch is widened as after a miss. The count also says that the anchor was missed. So
from the boot until a frame of the anchor is heard, up to a rotation of 195 s, the node:

- begins a burst with each message of its own, as a node in doubt of its anchor does
  (spec "Heartbeat");
- hands its own message to its anchor only as a last resort (spec "A sleepy node's own
  message");
- leaves its anchor out of the heard count in its status (spec "Neighbour status");
- tells its GPS and its motion that its anchor is unheard.

The anchor was not missed. The watch is widened because the clocks may be off by the
error of the time away, not because a heartbeat failed to come.

Measured in `district-install`, with the time away measured, before this change. Own
messages of sleepy nodes written within 195 s of the node's install:

| seed | messages | began a burst | anchor a last resort | delivered |
|---|---|---|---|---|
| 1 | 52 | 18 | 16 | 52 |
| 2 | 44 | 15 | 13 | 42 |
| 3 | 44 | 14 | 11 | 44 |

"Began a burst" and "a last resort" are the node's state as the message is written.

## The change

| | is | will be |
|---|---|---|
| the misses after a reboot that kept the watches | counted from one | counted from none |
| the first watch after it | widened as after a miss, 1 s | the same |
| the anchor until that watch misses | missed: in doubt, a last resort for the node's own message, not counted heard | heard, as before the reboot |
| the first watch that misses | the second miss in a row: the strongest relay heard since the boot is taken, unless a frame of the anchor was; the next watch 2 s wider | the same, counted as the second for these rules; the anchor is in doubt from then |
| the second watch that misses | the listen for the anchor | the same |
| the time from which relays and the anchor's frames are reckoned | the boot | the same |
| the air, the link, the stored tables | | unchanged |

## The plan

1. This note and the roadmap row.
2. The specification: "Relay choice", After a reboot. The rules for doubt, the last
   resort and the heard count already speak of an anchor that was missed, and so hold
   unchanged.
3. The core: `relay/back.rs` `watches_back` leaves the count at none and marks the
   reboot; `relay/anchor.rs` counts the mark as one miss in the watch's width, in the
   count that takes a relay and begins the listen, and keeps the reckoning from the
   boot at the first miss. Tests: no burst for an own message before a miss, the anchor
   counted heard in the status, the widths as before, a relay taken at the first miss,
   the listen at the second.
4. CI, `district-install` seeds 1 to 3 with the counts above, the image's size, and a
   row in `docs/status.md`.

## Measured

Built 2026-12-14. `district-install` with the time away measured, before (`main` at
dc3556b5) and after, seeds 1 to 3. Own messages of sleepy nodes written within 195 s
of the node's install, as messages / began a burst / anchor a last resort / delivered:

| seed | before | after |
|---|---|---|
| 1 | 52 / 18 / 16 / 52 | 48 / 5 / 4 / 48 |
| 2 | 44 / 15 / 13 / 42 | 43 / 1 / 1 / 40 |
| 3 | 44 / 14 / 11 / 44 | 43 / 2 / 2 / 43 |

The bursts left after the change follow a watch that missed. Over the whole run:

| | before | after |
|---|---|---|
| delivered, % | 93.5 / 93.9 / 93.5 | 94.0 / 92.8 / 93.2 |
| listens after a reboot | 72 / 71 / 80 | 74 / 73 / 80 |
| anchor changes per 1 000 sleepy node-hours | 882 / 837 / 789 | 895 / 836 / 825 |
| sleepy nodes' radio, mA | 0.343 / 0.348 / 0.356 | 0.346 / 0.350 / 0.355 |
| first slots kept, none early, late or off channel | 1 059 / 1 052 / 1 059 | the same |

The delivered share moves within the spread between seeds. The listen after two misses
still comes as often.
