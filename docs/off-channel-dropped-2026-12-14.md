# A heartbeat from another channel is rejected whole (D298)

2026-12-14. Revises D292. Cleared by the owner 2026-12-14.

## Why

A radio decodes a frame sent on a channel nearby as if sent on its own, weaker by
the filter's rejection: 18, 30 and 45 dB one, two and three channels away on the
desk. D292 put the low three bits of the channel a heartbeat is sent on into the
heartbeat, and a hearer whose channel's bits differ used it for everything but the
timing: it started an entry for an unknown sender with a level 18 to 45 dB too low,
refreshed an entry's time heard, and needed a flag, `here`, carried through the
anchor's listen after a reboot, its watches and the update's run, to keep such a
heartbeat out of each.

Measured with a probe on the simulator's next-channel model (`neighbour_lock`) on,
three seeds each:

| | `district` | `district-install` |
|---|---|---|
| entries started off channel a run | 121 to 130 | 286 to 356 |
| of them still below the level of their first own-channel reading | the first such reading 15.8 to 17.0 dB above, 24 to 42 s after the entry began | 14.8 to 15.2 dB above, 29 to 44 s after |
| switch checks a run that a corrected level would decide otherwise, of 57 000 to 111 000 | 5 to 57 | 8 to 57 |
| delivered, today | 93.2, 92.8, 91.3 % | 93.9, 93.4, 93.0 % |
| delivered, no entry from another channel | 93.8, 92.6, 91.4 % | 93.7, 93.3, 93.4 % |

A level so started halves its error with each proper reading: 18 dB down is 9, 4.5,
2.3 dB down after one, two, three. Only a strong neighbour leaks onto the next
channel, and it is heard on its own channel anyway, so rejecting the heartbeat loses
nothing true but up to a rotation's earliness.

## The change

| | is (D292) | will be |
|---|---|---|
| a heartbeat whose channel bits differ from those of the channel it is heard on | times no slot or beat, its reading not averaged in, else used as any heartbeat: starts an entry with its reading, refreshes the time heard, its role, home and position, a ping answered, its section read, the anchor's time heard (`heard_at`), the update's note of a beat (`spread.beat_heard`), the first frame since boot told the application (`AppEvent::Heard`) | rejected whole, as a frame not sent for this channel; the core traces it (`Trace::OffChannel`) and uses nothing of it, none of these |
| `Neighbours::heard` | takes `here`, starts an entry from another channel, averages only `here` | no `here`: every heartbeat it is given was sent on the channel heard |
| the anchor's heartbeat in a watch or a reboot's listen | ends the listen and times the watch only `here` | as any heartbeat heard |
| the update's run after the anchor's slot heartbeat | followed only `here` | as any heartbeat heard |
| a relay's surprise at a fixed neighbour's level | only `here` | as any heartbeat heard |
| the specification | "Heartbeat" said what such a heartbeat does not do | "Heartbeat" says it is rejected, and what the bits cannot tell: a channel eight away, and a DATA or an ACK, which carry no channel; "Rejected" lists it; the `rssi_ema` and `last_beat` rows and "Updates over the mesh" lose their qualifications |
| the simulator | notes a heard heartbeat's beat and section from any channel, and counts one from a sender a full table does not hold as turned away | notes only what the core uses; counts the rejected in `heartbeats_rejected`, in the text summary with the locks to the next channel, and never as turned away |

The air's format does not change: the same bits, read more strictly. No version
moves.

## Deleted

The `here` parameter of `Neighbours::heard` and its two branches, the six places in
`Node::heard` that asked it, and the tests that existed only for the distinction:
one that a relay heard again from another channel keeps no mark in the listen, one
that the update's run follows only a heartbeat sent here. In their place one test
that such a heartbeat changes nothing, through the core's front door: only its
trace, no entry, the sender's entry as it was, no section, no run. The tests whose
point survives, that such a heartbeat is no surprise, no beat and times nothing,
and that it neither ends a reboot's listen nor is taken at its end, now go through
the front door too.

## Plan

1. This note and roadmap D298.
2. The specification: "Heartbeat", "Neighbour table", "Updates over the mesh",
   "Packet formats" (Rejected).
3. The code: the rejection where the core decodes a frame, the deletions above.
4. The simulator: `district` and `district-install` with the next-channel model on,
   three seeds, main against the branch; `review-s4-small` seeds 1 to 3 with it off,
   which should not move.
5. Everything CI runs; the image's size; `docs/status.md`.

## Measured

Main against the branch, the next channel's model on; each difference the mean of
the seeds' paired differences ± its standard error. `district` on ten seeds, by the
review; `district-install` on three:

| | `district`, ten seeds | `district-install`, three seeds |
|---|---|---|
| heartbeats rejected a run | 591 | 1 652, 1 511, 1 720 |
| delivered | −0.31 ± 0.32, not told apart | 93.44 → 93.56 %, +0.12 ± 0.18 |
| delivered in the cohort | +0.10 ± 0.55, not told apart | |
| anchor changes a 1 000 h | +18.5 ± 11.8, not told apart | 847 → 837, −10 ± 12 |

`review-s4-small`, seeds 1 to 3, the model off: every event count the same as main's,
and none rejected. The firmware's image on main 8648fbe1 against the branch: flash 591 768 → 592 304 B, 39 blocks as before; static memory 215 696 → 216 528 B, the stack 44 592 B over its floor of 24 576. The rejection saves some 80 B; the rest is the driver's mend below, one more command at each way out of a receive and the counters.

## Review

The review found nothing blocking, and these, mended:

- The driver could report a frame on the wrong channel, which the rejection then
  dropped. A frame the receiver had ended and nobody had read was cleared when the
  receive was left for another channel, but not when it was left for a duty-cycled
  receive (a sleepy node whose anchor moved) nor when a duty-cycled receive was left;
  read after the move, it was reported as heard on the new channel. A DATA or an
  ACK so reported was used as any, as neither carries a channel; a heartbeat lost
  its timing before this change and was rejected after it. Now every way out of a
  receive, from a continuous one or a duty cycle, goes through one place
  (`leave_receive`), which reads and clears the receiver's flags in the standby; a
  frame found done there is lost, as one ended at a check or a transmission always
  was, and counted in the `driver` line by why the receive was left (`lost_move`,
  `lost_check`, `lost_tx`, `lost_sniff`). The radio names the channel it was tuned to
  as it read a frame (`Heard::Frame::channel`), which the loop passes to the core in
  place of the channel it took the radio to be listening on: the chip's own setting
  at the read, not the loop's account of it. Keeping such a frame, timed by its true
  end, is not built: the counter says how often it would matter. A first attempt
  kept the frame and told it at the next step, but `Received`'s time is taken as the
  frame's end (core interface, "Radio", rule 11), and one told after a check or a
  transmission would time a slot falsely where the loss is honest.
- `a_long_preamble_answer_keeps_the_watch_on_the_slot` injected answers with the
  wrong bits, so they were rejected and it tested nothing; it now sends them with the
  right bits and checks each is taken. With the rejection made to panic, every test
  passes but those that send such heartbeats on purpose: the core's six about them,
  and the simulator's three that turn the next channel's model on (two scenarios and
  `a_burst_heard_from_channels_nearby_sets_no_false_slots`).
- The simulator counted a rejected heartbeat from a sender a full table does not
  hold as turned away.
- The counter's name `off_channel` was taken by a sleepy node's count of its anchor
  on another channel; now `heartbeats_rejected`.
