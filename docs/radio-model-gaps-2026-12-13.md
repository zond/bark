# Two gaps in the simulator's radio model, measured from the bench logs

2026-12-13. Two things stand between the simulator and the boards: frames
lost between boards a hand apart (`docs/status.md`), and how far a node
indoors hears, which rests on the noise it hears. This note measures both
from logs already on the machine: every bench run's logs, the console
captures of 2026-12-09 and 12-10 behind `docs/receiver-restart-2026-12-09.md`
(in the session's scratch directory), and the roof unit's log of asks. No
board was touched for it.

## Gap 1: frames lost between boards a hand apart

### The question

The bench twins (`docs/bench-twins-2026-12-12.md`) found the boards'
updates over the mesh 10 to 20 % slower than the simulator's and put it
down to frames the boards lose at strong levels, which the simulator,
losing frames only near sensitivity and in collisions, does not. Two
figures were cited: a link at −25 dBm missing 0.2 to 0.34 % of frames
over a night (`docs/bench-fading-2026-11-04.md`), and three frames in four
failing to decode between boards a hand apart
(`docs/anchor-watch-2026-12-10.md`).

### The data

The node builds log every frame they send (`tx ch=N airtime_us=N`, after
the frame), their home channel about every 13 s (`bench: home ch=N`),
each reading of the sweep (`rssi ch=N`, once a second), and every 10 s the
driver's counters since boot: `frames` whose CRC passed, `failed` begun
and not ended in a frame, and, since 2026-12-02, `pieces_taken`, the
update pieces new to a block the node lacks (`bark-fw/README.md`). They do
not log a frame received, nor one failed, one by one.

Runs read: the runs with two to six boards on the desk under
`bark-fw/target/bench/runs/` and the anchor-watch checkout's, 2026-11-13
to 2026-12-13. Each board's boot is put on the host's clock by the lower
envelope of host time less uptime (the USB only delays a line), fitted as
a line through the lowest point of each two minutes; a boot whose points
scatter more than 5 ms about the line is left out, as are boots from
before a run's setup. Of the 64 runs left, 40 ran builds before the
receiver's restart after a failed reception (commit of 2026-12-09 07:58)
and 24 after; the 24 later ones are 8 receiver-hours, too short to say
anything apart, so the figures below are the 40 earlier runs, 312
receiver-hours, most of them the update runs A4, A5, A9 and S3.

### Method

*Frames counted against frames sent.* For each relay listening on a home
channel, its counter's rise over a minute is set against the frames the
other boards of the run sent that ended in that minute, sorted by the
channel's distance from its home and, for frames on its home, by what
else was on the air: the receiver itself sending or listening before it
sent while the frame's preamble arrived (`busy`), within 40 ms after its
own frame (`after own`), a third board on the same channel at the same
time (`same channel`), a third board one or two channels away at the
same time (`next channel`, `two away`), a sweep reading on another
channel within 20 ms before to 8 ms after the frame's start (`sweep`),
or none of these (`clean`). The rise is fitted as a sum of each class's
count times its share received, plus a rate per run for frames nobody in
the run sent (the gateway and the roof unit, which heartbeat on every
channel, and noise), by least squares with each share between 0 and 1.5;
the 95 % ranges are from 200 draws of whole runs.

*Pieces offered against pieces taken.* Two update runs count
`pieces_taken` (A9 of 2026-12-02 and S3 of 2026-12-04: five gatherers,
seven gathers of 40 blocks). Each piece a holder serves is logged with its
block (`update: serving block=B piece=I`) and matched to its frame; it is
offered to a gatherer if it went out on the gatherer's home channel while
the gatherer lacked that block (before the gatherer's line that it
decodes the block, in the same gather). A piece of a block and index
offered before counts apart. The rise of `pieces_taken` over a minute is
fitted as above, with no rate for others: nobody else sends pieces of
these images. The ranges are from 300 draws of runs of 20 minutes.

*The quiet minutes.* For heartbeats alone the fit is weak, as other
boards' frames are in every minute; it is repeated on the 3 036 minutes in
which a receiver had only clean heartbeats on its home channel and nothing
on the channels beside it.

### What the boards lose

| on the receiver's home channel | frames | received, boards | 95 % | simulator's twins |
|---|---:|---:|---|---:|
| clean, update pieces (255 B), by `pieces_taken` | 27 520 | 99.8 % | 99.3 to 100 % | 99.3 to 99.5 %, sweep included |
| clean, heartbeats (13 and 26 B), quiet minutes | 759 | 100 % | 95 to 100 % | 99.6 % |
| clean, by the counter: heartbeats; pieces | 38 179; 72 837 | 96 %; 97 % | 93 to 100 %; 96 to 98 % | |
| sweep reading at the preamble, pieces | 655 | 83 % | 70 to 92 % | in `clean` |
| receiver busy at the preamble | 59 to 631 | 11 to 55 % | 0 to 71 % | 0 % |
| after own frame | 945 | 99 % | 90 to 100 % | |
| same channel at the same time | 120 | 32 % | 13 to 36 % | 0 % |
| a frame on the next channel at the same time | 125 | 75 % | 65 to 83 % | 92 to 100 % (52) |
| a frame two channels away at the same time | 114 | 92 % | 56 to 100 % | 100 % (30) |

The simulator's column is the A4 and A9 twins (`scenarios/bench/`, seeds 1
to 3 and 1 to 2), classed in the same way from their traces. "Busy" on the
boards is not zero because the clock fit is good to a few milliseconds,
not better: the 59 pieces with the tightest test received 11 %.

Frames from other channels, per frame sent there, fitted as above on all
40 runs:

| sent | whole frames counted | failed receptions counted |
|---|---:|---:|
| next channel, heartbeats and ACKs | 10 % (7 to 15) | 0.5 (0.37 to 0.59) |
| next channel, pieces | 4 % (0.5 to 11); 1.0 % (0.4 to 1.6) by `pieces_taken` | 1.9 (1.6 to 2.2) |
| two away, heartbeats | 6 % (0 to 8) | 0 (0 to 0.23) |
| two away, pieces | 0 % (0 to 1); 0.25 % (0 to 1) by `pieces_taken` | 0.18 (0 to 0.21) |
| three or more away | 0 | 0.01 |
| nobody in the run | | 5 a minute (0 to 46 by run) |

The simulator's twins with `neighbour_lock`: one lock for each frame one
or two channels away (55 937 for about 57 000 such frames in A9 seed 1),
of which 90 % fail at the header, 9.5 % corrupt and 0.5 % whole, for
heartbeats and pieces alike.

### What it says

- **On a clean channel the boards lose no frame the simulator keeps.**
  Of the pieces offered on a gatherer's channel, 99.8 % were taken, 0.7 %
  lost at most; the night of 2026-11-04, counting sequence numbers, saw
  0.2 to 0.34 % on short frames with its window joins in the count. The
  counter's fit gives 96 to 97 % on the same kind of minutes, 2 to 3
  points lower on the same two runs: it must share each minute's count
  between the run's frames, the next channels' and the outside boards',
  and the two direct counts are the better measure. The loss on a clean
  channel is under 1 %, and 3 % at the very most; at the desk the
  simulator loses 0.5 to 0.7 % of such frames to the sweep and its
  neighbours, so there is nothing to add to the model.
- **"Three frames in four fail to decode" counts the next channel's
  frames, not lost frames.** `failed` rises by about two for each piece
  sent one channel away and by one for two heartbeats there, and by about
  five a minute for frames from boards outside the run; it hardly moves
  for frames on the receiver's own channel. On the desk the failures
  outnumber the frames for that reason (`docs/crc-failures-2026-11-10.md`
  found the same with a console capture).
- **The updates are not slower for lost pieces.** The boards' A4 of
  2026-12-02 gathered an image of 618 920 bytes, 41 blocks; the twin's is
  592 608 bytes, 39 blocks. Run with the board's image, the twin installs
  on its two gatherers 3.17 to 3.45 h and 3.48 to 4.25 h after the start
  (seeds 1 to 5), the boards 3.56 and 3.57 h; per block the boards took
  311 s, the twin 284 to 320 s, and once 384 s. A9 of 2026-12-02 against its twin with the
  same image (seeds 1 to 4): the boards' first image 3.88, 3.88, 4.08 and
  5.66 h, the twin's 3.2 to 3.8 h for its two fast gatherers and 6.4 to
  6.9 h for its slow ones, the boards' slowest falling between; the tiers
  are which gatherer shares a channel with the holder, and differ by
  seed. The rest of the 10 to 20 % in the twins note is the larger image
  and the November runs, whose firmware took 296 to 381 s a block. The
  pieces offered per block agree: 62 to 73 on the boards, 65 to 70 in the
  twin.
- **What the simulator does have wrong is the next channel, and the
  sweep.** A wanted frame overlapped by a frame one channel away is lost
  a quarter of the time on the boards (17 to 35 %) and about one time in
  twenty in the twins; a frame two channels away takes the receiver's lock
  for one frame in five to one in sixteen on the boards and for every
  frame in the twins; whole frames
  from the next channel are 10 % of its heartbeats on the boards and 0.5 %
  in the twins; and a piece one channel away holds the receiver about
  twice, which the twins count once. A preamble that meets a sweep
  reading is lost 17 % of the time within a 28 ms window, an effective
  deafness of about 5 ms (2.3 to 8.4 ms) a reading, against the
  simulator's 1.5 ms (`RadioParams::rssi_dwell_us`, `rx_to_fs_us`,
  `fs_to_rx_us`, `rssi_read_us`). At the desk's spacing these cost a few
  tenths of a per cent of the frames: 0.1 % of the home channel's frames
  are overlapped by the next channel's, and the sweep loses 0.4 % against
  the twins' 0.1 %.
- **The receiver going deaf after a strong frame elsewhere**
  (`docs/receiver-restart-2026-12-09.md`) does not show here. It costs
  about 16 dB, and on the desk every wanted frame is 60 dB above the
  noise; the update runs, all from before the restart was built, lost no
  piece to it. Its cost is at the edge of range, which the desk cannot
  show.

### What the logs cannot tell

- No frame is logged received or failed by itself, so a loss is known
  only as a share over many frames, never which frame or why.
- The level of each link is not logged by the node builds; the desk's
  links read −20 to −37 dBm in the console captures
  (`docs/crc-failures-2026-11-10.md`, `docs/bench-fading-2026-11-04.md`),
  so nothing here can be split by RSSI.
- The gateway and the roof unit sent throughout and are not in any run:
  their frames are the unexplained counts, and their overlaps with the
  runs' frames are classed as clean. That makes the clean shares low, if
  anything.
- After the receiver's restart (2026-12-09) only 8 receiver-hours of short
  runs exist and no update run, so the figures are of the earlier builds.

### Model

None for frames on the receiver's own channel: the measurement gives
nothing to add. For the next channel, the research model `neighbour_lock`
(`docs/simulator-design.md`, "Locks to a neighbouring channel") is the
place, and the figures above are what it should reproduce at the desk's
levels: wanted frames overlapped one channel away 75 % received, two away
over 90 %; a lock two away for one frame in five to sixteen; whole frames from
the next channel about 10 % of short ones and 1 to 4 % of pieces; about
two failed receptions for each piece one channel away. These are levels
of −20 to −60 dBm with the next channel 18 dB down; how they scale to the
field is not known, so the model is not changed here. The sweep's deaf
time can be set from the 5 ms above once it is measured on its own.

## Gap 2: indoor hearing

### What the simulator assumes

| | figure | from |
|---|---|---|
| noise floor | −116.5 dBm: kTB over 125 kHz with a noise figure of 6.5 dB | the datasheet's SF7 sensitivity (`bark-sim/src/phy.rs`, `datasheet_noise_figure_db`) |
| sensitivity | −117 dBm, 0.5 dB below that floor; rises with the node's noise | `roof-relays-2026-12-10.md`; the tin captures of 2026-12-10 put the 99 % point of a 64-byte frame at an SNR of −0.4 dB, so this is right against the noise |
| noise over that floor, city scenarios | roof 2 dB, street 3 dB, indoors 10 dB, spread 6 dB over nodes | indoors: 5 dB measured in a house, as a rise over a board's own reading in a jar, and 4 dB for a city (`roof-relays-2026-12-10.md`) |
| wall | 14.4 dB at each indoor end | a fit to the spec's 300 m to a handheld indoors (`capacity-research-2026-10-15.md`), not a measurement |
| bench twins | 27.5 dB over the floor | the desk's readings |

### What the boards measured

| place | noise read | over −116.5 dBm |
|---|---:|---:|
| a board in a metal jar, on its cell (2026-10-31) | −100 dBm | 16.5 dB |
| far end of a house, away from electronics | −95 to −96 dBm | 20 to 21 dB |
| 1.5 m from a laptop | −95 dBm | 21 dB |
| 0.5 m from the desk, on its cell (2026-11-20) | −100 dBm | 16.5 dB |
| on the desk, by its readings (2026-11-20, 12-09, 12-10) | −84 to −94 dBm | 22 to 32 dB |
| on the desk, by the SNR of weak frames (2026-12-10) | −90.5 dBm | 26 dB |

The last row is the check that a reading is the noise the demodulator
hears: for frames received at an SNR of 4 dB or less, the packet's RSSI
less its signal share gives the noise, −90.5 dBm (−91.5 to −89.5) on two
boards, the same as their floor read at the time. Over every run of the
node builds, of 2.18 million readings of idle channels the lowest was
−113 dBm, once, and one in nine hundred was below −100 dBm: the
register reads below −100 dBm, and no board has ever read a floor near
−116.5 dBm. The desk's link of −25 to −27 dBm at 1.5 to 2.5 m is 4 to 6 dB
below free space with no antenna gain, so the readings are not far off
in absolute terms either.

The roof unit's log of asks through the gateway (2026-11-26 to 12-13)
gives answers, not levels: 2 014 answered, 565 not, 82 to 91 % a day on
the days the unit ran its image. The console capture of 2026-12-09 heard
frames naming the roof unit at −25 dBm on the desk, but the gateway's ID
is in the same frames and the log does not say which of the two sent them.
So the logs give no level for the roof link, and no measurement of a wall
exists.

### The difference

The city scenarios read the house's 5 dB as a rise over the thermal floor;
it was a rise over the board's own −100 dBm. In absolute terms:

| | simulator, city | measured | short by |
|---|---:|---:|---:|
| indoors, away from electronics | −106.5 dBm | −95.5 dBm | 11 dB |
| a board alone, anywhere (jar) | −114.5 dBm on a roof, −113.5 in the street | −100 dBm | 13.5 to 14.5 dB |

What it does to hearing in the model, with its path loss of 25.2 dB at
1 m and 36 dB a decade (`scenarios/s4-capacity.toml`), 10 dBm out, and
the 14.4 dB wall: each 10 dB of noise takes the range to 0.53 of itself.

| link | city noise | range | measured noise | range |
|---|---|---:|---|---:|
| relay outdoors or on a sill to a node indoors | 10 dB | 141 m | 21 dB, a quiet room | 70 m |
| the same | | | 26 dB, a desk | 51 m |
| relay to a handheld in the street | 3 dB | 555 m | 16.5 dB, the board's own | 234 m |

Run in the model, the 4 km² city cut (`review-s4-small.toml`, 16 roof
relays a km², seeds 1 and 2):

| noise | texts counted | delivered | within 60 s |
|---|---:|---:|---:|
| as the scenario: indoors 10, street 3, roof 2 dB | 2 179, 2 186 | 98.2, 97.3 % | 83.8, 83.2 % |
| indoors 21 dB | 1 723, 1 726 | 91.1, 93.2 % | 68.1, 71.3 % |
| indoors 21, street and roof 16.5 dB | 1 680, 1 639 | 90.4, 89.9 % | 64.4, 65.9 % |

The texts counted are those written a delivery TTL before the end; with
more noise fewer are written, as fewer people have a stable address for
their contacts, so the shares delivered flatter the noisier rows.

### Model

No new mechanism: `[noise]` already has a floor per site
(`indoor_mean_db`, `outdoor_mean_db`, `rooftop_mean_db`). What is to
change is its figures, and the reference they are read against: a rise
measured on a board is over −116.5 dBm, not over the board's −100 dBm.
Whether a node anywhere hears at least the −100 dBm a board reads alone
(its own electronics, a floor for every site) or the jar was not quiet
enough decides whether the street and roof figures rise by 14 dB as well;
the indoor figure rises by about 11 dB either way. The city scenarios are
left as they are until the two measurements below are made.

## What only a person can measure

1. **A board's own floor, with the build of today.** The jar's −100 dBm
   was read on 2026-10-31 with a processor that never slept; it sleeps
   since 2026-11-26. In the jar, on its cell, the survey build, an hour;
   then the same with the screen off. Then a weak frame into it: a board
   sending through the jar's gap or at a distance, the level stepped down
   (`bark-fw/scripts/measure.md` step 1.7) until half the 64-byte frames
   are lost, with their SNR. The level of the half point less −0.4 dB
   (the 99 % SNR) is the floor the demodulator hears. An afternoon.
2. **A flat in a city**, already a step in `docs/status.md`: the survey
   build on its cell at three places in a flat away from electronics, an
   hour each, and the same at a window and in the street outside.
3. **A wall**: one board sending heartbeats at 10 dBm in the street, one
   indoors behind one wall at the same distance, then in the open, ten
   minutes each, reading packet RSSI. The difference is the wall. An
   hour, at two or three houses.
4. **The roof link's level**: the gateway's console capture of the roof
   unit's heartbeats, with packet RSSI and SNR, over a day, and the roof
   unit's own reading of its floor.
5. **The next channel at field levels**: the console's `rxr` on a
   receiver 20 to 100 m from a sender on its channel and another on the
   next, to scale the lock figures above from the desk's strong levels.
6. **The sweep's deaf time**: one board beaconing short frames every
   120 ms on a relay's home channel while the relay sweeps; the share lost
   against the sweep's timing.

## The scripts

In the session's scratch directory, `radiogaps/`: `parse.py` puts every
board's log on one clock, `windows.py` and `fit.py` give the counter fit,
`pieces.py` and `fitp.py` the pieces, `compare.py` the time per block on
boards and in twins, `simcats.py` the twins' classes from a trace.

## Measured again, 2026-12-13: a board's own floor is near the thermal one

A board with the quiet survey build of this day (it sends nothing, holds its
GPS in standby, stops its 32 MHz crystal off USB and reads as a node's busy
estimate does: `bark-fw/README.md`, Survey build) logged the median of 100
readings on each of the 13 channels once a minute. The figure below is the
median over the channels; the minutes in one place agree within 1 dB.

| place | power | median | 10th percentile | over −116.5 dBm |
|---|---|---|---|---|
| on the desk beside the computer | USB from the computer | −92 to −95 dBm | −94 to −97 | 22 to 24 dB |
| shut in a metal jar, 20 min | its cell | −114 dBm | −115 | 2.5 dB |
| a living room, beside a window, 20 min | its cell | −111 to −112 dBm | −112 to −113 | 5 dB |
| on the desk beside the computer, 17 min | its cell | −103 to −105 dBm | −104 to −106 | 12 to 13 dB |

What follows:

- A board's own floor is −114 dBm, 2.5 dB over the thermal floor, not the
  −100 dBm read in the jar on 2026-10-31. That reading was taken with the
  survey build of its day, which left the GPS's wake line floating and ran
  the crystal and a fast timer all the time; which of them made the 14 dB is
  not told apart.
- The city scenarios' noise is not 11 dB too quiet, as this note said above:
  a quiet room reads 5 dB over the thermal floor, where the scenarios give
  indoors 10 dB. The scenarios stay as they are; a flat in a city is still
  to measure.
- Electronics near the board cost 8 dB (the desk, on its cell), and the
  computer's USB another 9 to 10 dB. A relay is a node on USB power, so this
  bears on every relay: what a relay reads on a charger or a power bank,
  away from a computer, is the next measurement.

## Measured the same evening: a charger and a power bank cost little

The same board and build, in the next room, one metre from a USB wall
charger that fed it, 18:11 to 19:54; then on a power bank, 19:54 to 20:38.
The floor is each minute's tenth percentile, the median over the 13
channels, averaged over five minutes.

| where | floor, dBm | median, dBm | over the thermal floor of −114 |
|---|---|---|---|
| on a wall charger, 1 m from it | −109 to −110 | −107 to −108 | 4 to 5 dB |
| on a power bank | −111 | −110 | 3 dB |
| back on the computer's USB | −89 | −88 | 25 dB |

- A relay on a charger or a power bank reads within 2 dB of a node on its
  cell in a quiet room (−111 to −112 dBm). The 9 to 10 dB the computer's
  USB cost is the computer's, not USB power's.
- The computer's USB read −89 dBm this time, against −92 to −95 in the
  afternoon: it varies by a few dB with what the computer does.
- Still to measure: a wall between two boards, and a flat in a city.
