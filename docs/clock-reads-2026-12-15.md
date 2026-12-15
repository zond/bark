# The clock chip's edge found with few reads, 2026-12-15

Roadmap D306. Cleared by the owner 2026-12-15 ("Please do"), who proposed
its form: read seldom, then closely only where the edge is due.

## What goes wrong

Across a reboot it closed for, a node measures the time away on the
board's clock chip, and states the error of that measure, `e`
(`node.md`, "The board's clock chip"). To place an edge of the chip's
seconds it read the seconds register back to back, one read 0.52 ms,
until they changed: up to a second, some 1 950 reads.

Each read puts the chip's count ahead. Measured 2026-12-15 with the
console's probe (`clock search n step_ms`; `clock-probe-2026-12-13.md`,
the correction at its end):

| board | search | reads a search | ahead a search | a read, fitted over the run |
|---|---|---|---|---|
| 9654 | back to back, 60 searches | 844 on the mean | 31.8 ms on the mean | 38.8 µs |
| 9654 | 20 ms steps, 60 | 47, at most 89 | 1.6 ms | 37.0 µs |
| 9654 | 100 ms steps, 60 | 97 | 3.4 ms | 38.3 µs |
| 3112 | back to back, 60 | 855 | 14.1 ms | 16.5 µs |

So the search at the boot after an install put the count up to about
76 ms ahead on 9654, and the time away read long by as much, while the
node stated about 35 ms. The old `W`, 13.1 ms on board 3112, came from
the same reads: with their advance taken out, the edges of 9654's 60
searches of two minutes lay within 0.85 ms of one straight line.

The advance goes with the bytes of a transfer. Board 9654, the probe's
`clock poke n what`, n transfers back to back between two edges found by
the node's search:

| transfer | bytes, addresses included | n | ahead a transfer | a byte |
|---|---|---|---|---|
| a read of the seconds | 4 | 3 000 | 39.4 µs | 9.9 µs |
| a read of the seconds | 4 | 1 000 | 38.4 µs | 9.6 µs |
| a read of the nine registers | 12 | 3 000 | 99.2 µs | 8.3 µs |
| a read of the nine registers | 12 | 1 000 | 97.2 µs | 8.1 µs |
| CLKOUT's write | 3 | 1 000 | 27.0 µs | 9.0 µs |

The search with 23 ms steps, 600 times over 20 minutes on 9654: no
search failed, at most 87 reads a search, 47 on the mean, the count
1.75 ms ahead a search; with the reads' advance taken out, the edges of
the second half lay within 1.86 ms of one straight line, wider than over
two minutes as the rate between the two crystals wanders.

## The change, as a list

| | how it is | how it will be |
|---|---|---|
| a search for an edge | the seconds read back to back until they change, at most 1 005 ms | the seconds read once every step, 23 ms, until they change; no read until 2 ms before the earliest the next edge can come; then read back to back until they change, at most 33.9 ms |
| the step | none | 23 ms: with a read of 0.52 ms the reads of a search are about 1 s / step + step / 0.52 ms, least at √(1 s × 0.52 ms) = 22.8 ms |
| reads of a search | up to about 1 950 | 47 to 49 on the mean on the boards; at most 45 in the first part, and in the second as many as its window holds, 68 with its reads on time |
| the bytes' advance, `a` | not known of | 20 µs for each byte the node clocked between the two edges, counted, the freeing of the bus as one: twice the most measured, 9.9 µs; provisional |
| `W`, the edges' spread | 26 ms, twice 13.1 ms | 4 ms, twice 1.86 ms; provisional |
| `δk` | `(W + h0 + h1) / (c1 − c0)` | `(W + a + h0 + h1) / (c1 − c0)` |
| `e` | `W + h1 + h2 + (δk + D) × H` | `W + a + h1 + h2 + (δk + D) × H` |
| the error after an install | stated about 35 ms, in truth up to about 110 ms | about 17 ms, and true |
| the slots kept | until about 16 minutes away after a long run, 11 after ten minutes | about 19 and 16 |
| from the boot to the reading | half a second on the mean, at most 2.02 s | a second and a half on the mean, at most 3.03 s |
| the reset, where the chip has shown no edge by the taking | waits at most 1 005 ms more | waits at most the longest attempt, 2 020.8 ms |
| a relay that kept its slots | skips a slot within half a second of its boot on the mean | skips one within a second and a half |
| a search's cost | reads for up to a second, under 2 µAh | reads for some 30 ms and sleeps between, under 0.1 µAh |
| the tables' header | `c1`, `e1`, `h1`, `k`, `δk` | the same: no stored layout changes |
| the format on the air, the phone link | | no change |

The delay is bounded and stated: a second more at a boot that awaits
the reading, and at most a second more before a reset whose close came
within two seconds of its taking.

The bytes are counted, not bounded by the search's most, so that the
error holds for all the node clocked: a node may close, open again and
close again, so searching twice between `c0` and `c1`, and the count
holds both searches. What the bus's lines do as the switched supply
falls and rises around a reset is not counted; the install on boards
(Work, step 5) is the check of the whole.

## The specification

`node.md`, "The board's clock chip": an edge, the reads' advance, the
rate, the time away, the table, the figures after an install, where it
runs. `protocol.md`: "Channel at boot" (the reading's time), "Updates
over the mesh", the install's table (the reset's wait, the error, the
slots' allowance). `core-interface.md`: the wait for the reading.
`roadmap.md`: D306, and D294's figures marked as revised by it.
`status.md`: the open fault closed when the boards show it.

## The code's shape

- `bark-fw/logic/src/clock_chip.rs` holds every figure and decision,
  tested on the host: the step, the margin, the shortest and longest
  second, and `Search`, which says from what was read and when what to
  do next: read at, read the registers, found, failed. It is tested
  against a modelled chip: an edge at every phase, the shortest and
  longest second, an edge refused once and twice, a chip that never
  ticks, reads and wakes that come late, reads that come wrong.
- `bark-fw/parts/src/clock_chip.rs` reads and sleeps as told, and its
  bus counts every byte it clocks. The console's probe uses the same
  search (`clock search`), and pokes the chip between two edges
  (`clock poke`).
- `Rate::measured` and `Taken::away` take the bytes between their edges.
- `bark-fw/src/clock_chip.rs`: the wait at the taking is the longest
  attempt.
- `bark-sim/src/install.rs`: the reading comes a second after the chip's
  first edge; a test pins the firmware's figure.

## Work

1. This note and the specification, 2026-12-15.
2. The build, first with the most accesses assumed in the error; then,
   the same day, with the bytes counted: an adversarial read found that
   a second search after an open escaped the assumed most, and the
   probe's pokes that the advance goes with the bytes.
3. Two reviews of the specification, apart, and an adversarial review of
   the code, 2026-12-15; their findings mended: a second part cut by a
   fixed count of reads after one late read, guards without a test, the
   reason for counting an edge's read at both ends.
4. The simulator's install scenarios before and after, 2026-12-15:
   `district-install` and `ring-install` at ten seeds each,
   `district-x64-install` at six. A kept first slot's latest lateness
   went from 70 ms to 34 ms, the error at its worst; deliveries (92.89
   to 92.84 % in the district), anchor changes, the sleepy radio's
   current and the heartbeats late moved by less than the seeds differ.
   Nothing kept was lost at a reboot in either. One seed of the largest
   stopped on a node woken without rest by its send queue's feed, in the
   core, which this change does not touch: looked into apart.
5. Boards, 2026-12-15. The probe's long runs for `W`: 600 searches a
   board at the 23 ms step, none failed; the edges' second half within
   1.86 ms of a line on 9654 and 1.18 ms on 3112, 47 to 49 reads a
   search on the mean, 87 at most. Two installs from a computer over
   the phone link on 9654, the host stamping each line of its log:

   | install | the node's time away | the host's, between the same two log lines |
   |---|---|---|
   | version 1 to 2 | 51 429 to 51 461 ms | 51 441 ms |
   | version 2 to 3 | 51 867 to 51 898 ms | 51 881 ms |

   The host's figure is good to a few ms: the log's lines carry whole
   ms and cross USB. The boot's search clocked 140 and 108 bytes and
   read its edge 2.2 s after the boot. Owed: an install with slots
   kept, and boards cold and warm.
6. The shortest and longest second, later the same day. They took each
   crystal to 20 ppm, a crystal of the board's size at 25 °C, but every
   board's own crystal ran 75 to 135 ppm fast of an NTP-kept host, and
   the chip's datasheet states no tolerance for its frequency. Each
   crystal is now taken to the node's bound, 250 ppm, the most a BLE
   stack's crystal may be (nRF52840 Product Specification), with `D`:
   a second give or take 600 ppm, not 140 (`node.md`, "The board's clock
   chip"). The shortest and longest second 995.86 → 995.4 ms and
   1 004.14 → 1 004.6 ms; the second part 33.9 → 34.8 ms, 68 → 70 reads;
   the longest attempt, and the reset's wait, 2 020.8 → 2 021.3 ms; the
   second attempt 1 008.3 → 1 008.8 ms; the boot's wait still at most
   3.03 s.
