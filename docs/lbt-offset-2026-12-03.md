# The listen-before-talk reading takes no offset (2026-12-03)

## What went wrong

In a 22-hour run of six boards on one desk, each taking two updates over
the mesh, one board reset its radio once. It had restarted into its new
image 138 s before. From that boot on, nearly every listen-before-talk
read its channel busy, at −82 to −77 dBm, while its once-a-second scan of
the same channels read −92 to −87 dBm. After a heartbeat was skipped on
every channel, 39 busy checks in a row, the radio was reset as roadmap
D192 has it, and the checks read the floor again.

The driver's self-check at boot takes five pairs of readings on the home
channel, one inside a CAD and one while listening. It kept the median
difference as an offset and took it off every later reading inside a CAD.
At this boot the differences were −19, −15, −11, −2 and +11 dB: another
board was sending on the channel during the check. The median, −11 dB,
passed the 12 dB limit, and from then on every reading was raised by
11 dB.

The five pairs take about 20 ms together, and a frame is on the air for
22 ms or more, so one frame reaches most of the pairs: the median does
not set it aside.

## What the offset is on a quiet channel

The same run logged the self-check 26 times on six boards, at boots and
after the reset:

| Median difference | Checks |
|---|---|
| −1 dB | 4 |
| 0 dB | 14 |
| +1 dB | 6 |
| +2 dB | 1 |
| −11 dB, the one above | 1 |

The chip's readings step by half a dB and the floor moves by more than
that between two readings, so the −1 to +2 dB is the channel, not the
chip.

## What changes

The self-check still decides where a listen-before-talk reads from: inside
the CAD, or after it when a pair has no reading inside or the median
difference is beyond 12 dB. The difference is no longer taken off the
readings. A check that a frame disturbs then either passes and changes
nothing, or fails and puts the reading after the CAD, 1.1 ms later, which
is a true reading too.

The differences are still logged at boot, so a chip whose reading inside
a CAD really stood off would show.
