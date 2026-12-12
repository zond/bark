# The bench scenarios in the simulator

2026-12-12. Each scenario the firmware runs on boards on a desk
(`bark-fw/bench/*.toml`) has a twin the simulator runs
(`scenarios/bench/*.toml`), with the same boards, roles and actions at the
same times. This note gives, for every condition a bench scenario checks,
what the simulator gives, the boards' figure where one is written down, and
each difference with its likelier cause. The user asked for it on
2026-12-10 (`docs/status.md`): no protocol work rests on the simulator until
it is realistic where it counts.

## The desk in the simulator

Every twin has the same radio, from what was measured on the desk:

| | twin | from |
|---|---|---|
| link between two boards | −27 dBm at 10 dBm out, 1 dB of fading over ten minutes | −24.8 to −26.9 dBm at 1.5 to 2.5 m, within 2 dB over an hour (`bench-fading-2026-11-04.md`) |
| noise | 27.5 dB over the radio's thermal floor of −116.5 dBm, 3 dB across boards, 2 dB across channels | −84 to −94 dBm read on the desk (`bench-noise-2026-11-20.md`, `two-way-neighbours-2026-12-10.md`) |
| sensitivity, next channel, the one after | −117 dBm, 18 dB, 30 dB, with locks to the next channel's frames | the boards at strong levels (`simulator-realism-2026-12-09.md`, piece 5) |
| boot | each board within the first minute, as a reboot of its own: no burst | the runner flashes each board's UF2, whose copy reboots it |
| places | the ones built in, metres east of the desk; all at the desk where the board takes GPS | the scenario files |
| image | 592 608 bytes, 39 blocks, served from the holder's boot | the image of 2026-12-04 (`mesh-update-2026-12-04.md`) |

The city scenarios read their noise as a rise over a board's own floor of
−100 dBm (`roof-relays-2026-12-10.md`). The twins take the readings as they
are, against the thermal floor: at −27 dBm on every link, the noise changes
no reception, only the readings the busy estimate takes, which the twins
then match.

Each twin was run on seeds 1 to 5. The simulator's trace (`bark-sim
--trace`) carries the lines the conditions read on a board: the core's
traces (`Forwarded`, `Delivered`, `Burst`, `Answer`, `Role`), the
application's events and what a core stores. The simulation of each twin
takes under two seconds.

## What was added to the simulator

Small and general, each documented in `simulator-design.md`:

- a node switched off by `remove` and on again by `start` boots from what
  it stored; a restart, or such a start, may be a reboot of the node's
  own; a scripted boot may offer no text;
- `loud`: every RSSI reading of a channel reads a level, as the bench
  command;
- an event may name a sleepy node's anchor, `anchor:S`, resolved when the
  first such event runs;
- `[update] above`: a node that runs a version above every release and
  takes none;
- an image given to a node while it is off is in its flash at its boot.
  Before, the forger's image at time 0 was lost while the forger was still
  off.

## What the simulator cannot express

| scenario | what | so |
|---|---|---|
| `a10-swap-back` | an image built to hear nothing after its swap, the loader's swap back | no twin |
| `a11-upload-left` | an upload from a phone over the phone link, left part way | no twin |
| `d253-hang` | the watchdog, the fault handler, reset causes | no twin |
| `a7-phone` | the phone and the app | only the relays' condition |
| `s3-reboots` | the mailbox kept in flash | that condition unchecked |
| all | the firmware's boot time, its logs, USB, the standing checks (`scripts/checks.py`) | not compared |
| `d254-sleepy-boot` | a build that reports battery whatever USB says | S is wiped at 90 s in place of being told USB and rebooted |
| `d276-no-place` | a build with no place | S is a sleepy node placed indoors with `[places] none = 1.0`, the one way to give a node no place; indoors changes no link of the table |
| `a9-many-update` | a sixth board switched on with the newer image | the holder E is given it, and does not install it |
| `s2-silenced` | a bench command that waits while the node holds a text of its own | the simulator's application skips a text due then: S's third text is never written |

## Results

Seeds 1 to 5 unless said. "Pass" means every seed passes the condition.

| scenario | twin | conditions in the simulator | boards | difference, likely cause |
|---|---|---|---|---|
| a1-boot | `bench/a1-boot.toml` | pass: three neighbours each, 54 to 169 s after each board's boot (first neighbour 0.5 to 75 s); a home stored at boot; none carried | passed 2026-11-13, 12-04, 12-09, 12-10; no times | none known |
| a2-line | `bench/a2-line.toml` | pass: each way A to B acknowledged, on from B and at the far end 0.1 s after the send, 2 DATA frames; the bound is 6.3 s | passed, same dates; no times | none known |
| a3-sleepy-mail | `bench/a3-sleepy-mail.toml` | pass: S's anchor R; the text at S 0.4 s after the send, delivered by R; S's text at A 0.1 s after; S stays sleepy | passed, same dates; no times | none known |
| a4-relay-update | `bench/a4-relay-update.toml` | pass: sought, proven, gathered, installed; installs 3.0 to 4.1 h after the start, the first of the two 3.0 to 3.3 h | 3.6 h and 4.3 h (4.2 h in `firmware-2026-12-03.md`), 2026-12-04 | agree; the simulator's first install is 10 to 15 % sooner, the floor is 2.8 h |
| a5-sleepy-update | `bench/a5-sleepy-update.toml` | pass: installed 11.4 to 11.7 h after the start, sleepy after | 11 h 17 min, 2026-11-19 (16 h 15 min on 2026-11-16, before a block needed fewer pieces) | agree within 4 %; S is sleepy by its battery, not flipped |
| a7-phone | `bench/a7-phone.toml` | pass: each relay holds the other, 2 to 118 s after its boot | passed 2026-11-20 to 12-10; no times | phone not twinned |
| a8-forged-update | `bench/a8-forged-update.toml` | pass: A and B seek the forged table, store its two pieces, refuse it; 5 to 6 seeks each in 1 800 s, none proven or gathered. The forger's first piece 195 s after its boot, the second 4.3 s later | passed 2026-11-20; the scenario's estimate is 210 s to the first piece and 28 s for block 0 | the first piece agrees; 28 s is an estimate from the pace of 2026-11-17, not a measurement |
| a9-many-update | `bench/a9-many-update.toml` | pass for A to D: the first image 3.1 to 3.7 h for two of them and 5.9 to 6.7 h for the other two; the second 3.1 to 6.6 h after it came | first 3.6, 4.3, 6.8, 7.7 h; second 4.1 to 10.6 h (2026-11-25); up to 6.7 h for 40 blocks (2026-12-08) | the same two tiers, the boards 10 to 20 % slower in the first round and slower still in the second: the twin has four gatherers in the second round where the bench has five and a holder that must boot, and the boards lose some pieces the simulator does not (below) |
| d244-give-back | `bench/d244-give-back.toml` | pass: given back for no way 0.1 s after the send (bound 30 s); for no neighbour 7.1 to 7.6 s (bound 100 s); the text to B back at B 0.1 s after (bound 30 s) | passed 2026-11-23, 12-10; no times | the simulator's application offers the text given back for no neighbour again until B is back, at 476 s; the bench's console does not |
| d246-wake | `bench/d246-wake.toml` | pass: returned in S's window and given back for no way 70 to 280 s after the send (bound 330 s); relay at once on the flip; 13 burst heartbeats within 0.2 s; A answers 0.9 to 2.8 s after | passed 2026-11-23, 11-28, 12-10; no times | none known |
| d254-sleepy-boot | `bench/d254-sleepy-boot.toml` | pass: 13 burst heartbeats at the boot, within 0.2 s; A answers 0.8 to 2.9 s after; S's first rotation ends with one relay and A stored as anchor 4.0 s after the boot; the scan's burst within 0.2 s, answered 0.9 to 3.0 s after; the relay's burst, which S does not answer | failed 2026-11-30 on a stored home of channel 0 (mended by D260); passed 11-28, 12-10. A press of the reset button on 11-30: the burst 3.8 s after the boot, the answer 0.2 s after it | the burst starts at the boot in the simulator and 3.8 s after it on the board: the firmware's own start, outside the core. The answer's time is drawn within 2.85 s, so 0.2 s is one draw |
| d276-no-place | `bench/d276-no-place.toml` | pass on seeds 1 to 8: S, with no place and nothing stored, takes A 1 to 108 s after each of its two boots, asks after its first beat and is told 0.3 s after, with A's position as its address; each text at S 0.3 s after the send, by the long preamble; S stores nothing; its GPS's boot search ends at the anchor or its 60 s, and S searches again only after a missed watch (seed 5, 262 s after it was told) | not yet run: it waits for a way to drop a board's stored record | |
| d267-move | `bench/d267-move.toml` | pass: A moves 690 to 907 s after its home turns loud; a heartbeat on each of the 13 channels within 2.1 to 7.7 s of the move | 775 s, a heartbeat on each channel, 2026-12-02 (commit message only) | agree |
| s2-silenced | `bench/s2-silenced.toml` | every text arrives or is given back; S's anchor (A in four seeds, C in one) handed to 0, 61, 182 and 422 s after S's first text (seed 5), another anchor taken 308, 495, 579 and 585 s after the silence, and 714 s in seed 1, after the old anchor came back: 4 of 5 within 590 s; A installs 3.7 to 4.5 h, C 4.1 to 5.0 h; nothing gathered again | 2026-12-04 with D273: handed to at 1, 61 and 182 s, another anchor at 323.5 s; before D273 at 1, 61, 182, 423 s and 431 s. No install figures; the scenario estimates 14 700 s | the board's run predates the anchor rules of 2026-12-10 (a watch that widens), which the simulator runs: the hand-overs at 60, 120 and 240 s match the board's; the anchor taken later is the new rule's, not the simulator's. S's third text is skipped (above) |
| s3-reboots | `bench/s3-reboots.toml` | pass: the home kept at every reboot that stores it; the gather goes on after each of 11 reboots, sought and begun once; A installs 3.9 to 4.2 h, B 4.1 to 4.9 h; 49 texts, all delivered | passed 2026-11-20 or 11-21; no figures | the mailbox is not twinned |
| a10-swap-back | none | | passed 2026-12-08: swapped back 4 h after the start | not expressible |
| a11-upload-left | none | | passed 2026-12-08: dropped at 734 s, gathering 319 s later | not expressible |
| d253-hang | none | | not yet run | not expressible |

## Differences and their causes

1. **Updates on the boards are 10 to 20 % slower than in the simulator**
   (A4, A9). The boards lose pieces the simulator delivers: a link at
   −25 dBm missed 0.2 to 0.34 % of frames over a night
   (`bench-fading-2026-11-04.md`), and on 2026-12-10 three frames in four
   failed to decode between two boards a hand apart
   (`anchor-watch-2026-12-10.md`). The simulator loses no frame at −27 dBm
   and has no model of a receiver overloaded at close range: a simulator
   gap, small at the desk's spacing, to measure before it is modelled. The
   firmware's own time per piece (writes to external flash, polling) is the
   other candidate.
2. **A sleepy node's burst starts at its boot in the simulator, 3.8 s
   after it on a board** (d254). The firmware's start before the core
   runs; outside the core.
3. **S2's later anchor** is the code: the board ran before the anchor rules
   of 2026-12-10. S2 should be run on the boards again.
4. **Twins that differ from their scenario**: A9's second image, S2's
   third text, d254's wipe in place of USB, A5's sleepy node by battery,
   d244's text offered again. None changes a condition's verdict.

No difference was found that the simulator's model of the desk explains
better than the twin or the firmware. The conditions of the bench say
little that is quantitative: most bound a time far above what either
gives.

## What a board run should record

So that the comparison can be made, the next runs should write down:

| scenario | figures |
|---|---|
| a1-boot | per board, the seconds from its boot to its first neighbour and to `boot relays=3`; whether a home moved at the first rotation's end |
| a2-line | from each `say` to `Forwarded` at the sender, at B, and to `message` at the far end; the DATA frames each hop sent |
| a3-sleepy-mail | when S took its anchor; from the send to `Delivered` and by what (window or long preamble), and to `message` at S; S's text to A's `message` |
| a7-phone | each relay's seconds to `boot relays=1` |
| a8-forged-update | the forger's first piece and the refusal at each gatherer, from the start; the seeks and refusals in the run |
| a4, a5, a9 | per gatherer, the times of seek, proof, gather, install; the pieces heard and lost |
| d244-give-back | from each `say` to the line given back or `message` |
| d246-wake | from the send to the give-back; from the flip to the last `Burst` and to A's `Answer` |
| d254-sleepy-boot | from the boot to the first and last `Burst`, to A's `Answer`, to the anchor stored; the same for the scan |
| d276-no-place | per boot, from the boot to `boot relays=1`, to `AnchorAsked`, to `AnchorTold`, and to the status with A's place; the asks before the answer; the GPS's searches and missed watches; from each send to `message` at S |
| d267-move | from `loud` to the move; the busy estimates once a minute (`bench: busy`) |
| s2-silenced | each hand-over to the silenced anchor and the new anchor's time; each text's fate and time; A's and C's install times |
| s3-reboots | A's and B's install times; the blocks held at each reboot |

## Found on the way

- A relay back from a reboot of its own takes a text in its first seconds,
  knowing no neighbour but the sender, and returns it for no way, though a
  way through it opens within its first rotation (S2, B back at 600 and
  4 200 s, seed 1; spec "Return to parent"). The bench passes it, as the
  text is given back.
- In S2, A tried S, a sleepy neighbour, as a last resort for a text to C
  while B was silent, with the long preamble, and S did not answer, twice.
  Not looked into.
- A node booted as a relay and unplugged a millisecond later bursts but
  does not end its first rotation after the burst: it takes no anchor
  until 195 s (an earlier form of the d254 twin, seed 1). Not looked into.
