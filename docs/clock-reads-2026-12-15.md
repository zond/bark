# The clock chip's edge found with few reads, 2026-12-15

Roadmap D306. Cleared by the owner 2026-12-15 ("Please do"), who proposed
its form: read seldom, then closely only where the edge is due.

## What goes wrong

A node measures the time away across a reboot it closed for on the
board's clock chip, and states the error of that measure, `e`
(`node.md`, "The board's clock chip"). To place an edge of the chip's
seconds it read the seconds register back to back, one read 0.52 ms,
until they changed: up to a second, some 1 950 reads.

Each read puts the chip's count ahead. Measured 2026-12-15 with the
console's probe (`clock search n step_ms`; `clock-probe-2026-12-13.md`,
the correction at its end):

| board | search | reads a search | ahead a search | a read |
|---|---|---|---|---|
| 9654 | back to back, 60 searches | 844 on the mean | 31.8 ms on the mean | 38.8 µs |
| 9654 | 20 ms steps, 60 | 47, at most 89 | 1.6 ms | 37.0 µs |
| 9654 | 100 ms steps, 60 | 97 | 3.4 ms | 38.3 µs |
| 3112 | back to back, 60 | 855 | 14.1 ms | 16.5 µs |

So the search at the boot after an install put the count up to about
76 ms ahead on 9654, and the time away read long by as much, while the
node stated about 35 ms. With the reads' advance taken out, the edges of
9654 lay within 0.85 ms of one straight line: the spread of 13.1 ms
that `W` stood for was the reads' too.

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
the second half lay within 1.86 ms of one straight line.

## The change, as a list

| | how it is | how it will be |
|---|---|---|
| a search for an edge | the seconds read back to back until they change, at most 1 005 ms | the seconds read once every step, 23 ms, until they change; no read until 2 ms before the earliest the next edge can come; then read back to back until they change, at most 33.9 ms |
| the step | none | 23 ms: with a read of 0.52 ms the reads of a search are about 1 s / step + step / 0.52 ms, least at √(1 s × 0.52 ms) = 22.8 ms |
| reads of a search | up to about 1 950 | 54 on the mean; at most 45 seldom and 68 close, and 68 more in a second try |
| the bytes' advance, `a` | not known of | 20 µs for each byte the node clocked between the two edges, counted: twice the most measured, 9.9 µs; provisional until more boards are measured |
| `W`, the edges' spread | 26 ms, twice 13.1 ms | 4 ms, twice 1.86 ms; provisional |
| `δk` | `(W + h0 + h1) / (c1 − c0)` | `(W + a + h0 + h1) / (c1 − c0)` |
| `e` | `W + h1 + h2 + (δk + D) × H` | `W + a + h1 + h2 + (δk + D) × H` |
| the error after an install | stated about 35 ms, in truth up to about 110 ms | about 17 ms, and true |
| the slots kept | until about 16 minutes away after a long run, 11 after ten minutes | about 19 and 16 |
| from the boot to the reading | half a second on the mean, at most 2.02 s | a second and a half on the mean, at most 3.03 s |
| the reset, where the chip has shown no edge by the taking | waits at most 1 005 ms more | waits at most a try's whole, 2 020.8 ms |
| the tables' header | `c1`, `e1`, `h1`, `k`, `δk` | the same: no stored layout changes |
| the format on the air, the phone link | | no change |

The delay is bounded and stated: a second more at a boot that awaits
the reading, and at most a second more before a reset whose close came
within two seconds of its taking.

The bytes are counted, not bounded by the search's most, so that the
error is true whatever read the chip: a close, an open and a second
close search twice between `c0` and `c1`, and the count holds both.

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
  tested on the host: the step, the margin, the limits of the seldom and
  the close part, the most reads, `W_US`, and a small state
  machine or pure functions that say, from what was read and when, what
  to do next (read at, sleep until, found, refused, none). The driver in
  `bark-fw/parts` only reads and sleeps as told.
- `bark_parts::clock_chip::ClockChip::edge` becomes that search; `poll`
  as it stands is the close part with its own limit. The console's probe
  uses the same search (`clock search` then needs no copy of it).
- The bus counts its bytes; `Rate::measured` and the time away take the
  count between their edges.
- `bark-fw/src/clock_chip.rs`: the wait at the taking is a try's whole.
- `bark-sim/src/install.rs`: the reading comes a second later; its test
  pins the firmware's figures as today.
- Tests: the search's decisions over edges at every phase of the step,
  a second that strays by the stated most, an edge refused once and
  twice, a chip that never ticks, reads and wakes that come late.

## Work

1. This note and the specification (done by the coach).
2. Two reviews of the specification's change, apart.
3. The build, in its own checkout; the coach reads it; an adversarial
   review.
4. The simulator's install scenarios again.
5. Boards: the probe's long runs for `W`; an install on boards with the
   time away compared with the host's; the kept slots.
