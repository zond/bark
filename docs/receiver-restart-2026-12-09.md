# A receiver that goes deaf, and the restart that cures it (2026-12-09)

## What goes wrong

An SX1262 left in one long receive loses about 16 dB of sensitivity after a strong
frame one to three channels away, and keeps the loss until a strong frame arrives on
or next to its own channel, or until its receiver is started again. The chip's users
report the same: the receiver's gain stays low after a strong signal. Its maker has
published no correction.

A relay listens on its resting channel in one receive and started its receiver again
only after an excursion, about every 15 s when idle. A failed reception did not start
it again.

## Measured

Three boards on a desk ran the measurement console and listened on channel 5 to a
fourth board in a tin, which sent about 1.6 frames a second that arrived 7 dB above
the noise. A gateway on the same desk sent its heartbeats on every channel in turn,
40 to 55 dB stronger. Each board listened for 380 s at a time in one of five ways;
the tin sent about 598 frames in each.

| The receiver is started again | Frames received of 598, each run |
|---|---|
| never | 249, 206, 521, 502 |
| after a failed header | 512, 266, 365 |
| after a failed payload | 511 |
| after a frame begun and not ended within the longest frame | 479 |
| after each of the three | 545, 577, 525 |

With all three the receiver was started again 26 to 32 times in a run.

With a board sending 255-byte frames a tenth of the time at +10 dBm one or two
channels away, 100 s a run and about 157 frames sent, a board that never started its
receiver again received 17 in one run and 121 to 131 in three; with the three restarts
114 to 136 in four runs, and 200 to 270 restarts a run. What is still lost there
arrives while the strong frame is on the air.

The logs are the bench's `f1` to `f4`; the console command is `rxr`
(`bark-fw/README.md`).

## The change

The driver starts the receiver again on the resting channel after a packet whose
header or payload fails its check, and after one that began and has not ended within
the airtime of the longest frame (`docs/core-interface.md`, "Radio", rule 11). A
duty-cycled receive did so already. The core is told nothing and the protocol does
not change.

## Not yet known

- How strong the frame on the other channel must be. Here it was 40 dB or more above
  the wanted one.
- Whether the receiver's other gain setting behaves the same.

## On node builds

The bench's smoke scenarios, `a1-boot`, `a2-line` and `a3-sleepy-mail`, pass on four
boards with the change. One relay of `a2-line` started its receiver again 40 times in
seven minutes, with no radio error.
