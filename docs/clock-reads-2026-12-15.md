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

## The change, as a list

| | how it is | how it will be |
|---|---|---|
| a search for an edge | the seconds read back to back until they change, at most 1 005 ms | the seconds read once every step, 23 ms, until they change; no read until 2 ms before the next edge can come; then read back to back until they change, at most 28 ms |
| the step | none | 23 ms: with a read of 0.52 ms the reads of a search are about 1 s / step + step / 0.52 ms, least at √(1 s × 0.52 ms) = 22.8 ms |
| reads before the edge, a search | up to about 1 950 | at most 100: 44 seldom, 54 close, the boot's read of the registers and CLKOUT's write; 154 with a second try after an edge refused |
| the reads' advance, `A` | not known of | 154 accesses × 78 µs = 12.0 ms: 78 µs twice the most measured a read, 39 µs on 9654; provisional until more boards are measured |
| `W`, the edges' spread | 26 ms, twice 13.1 ms | twice the widest measured with the seldom search, over 20 minutes on two boards; provisional |
| `δk` | `(W + h0 + h1) / (c1 − c0)` | `(W + A + h0 + h1) / (c1 − c0)` |
| `e` | `W + h1 + h2 + (δk + D) × H` | `W + A + h1 + h2 + (δk + D) × H` |
| the error after an install | stated about 35 ms, in truth up to about 110 ms | about 21 ms, and true |
| the slots kept | until about 16 minutes away after a long run, 11 after ten minutes | about 18 and 15 |
| from the boot to the reading | half a second on the mean, at most 2.02 s | a second and a half on the mean, at most about 3.02 s |
| the reset, where the chip has shown no edge by the taking | waits at most 1 005 ms more | waits at most a try's whole, about 2 008 ms |
| the tables' header | `c1`, `e1`, `h1`, `k`, `δk` | the same: no stored layout changes |
| the format on the air, the phone link | | no change |

The delay is bounded and stated: a second more at a boot that awaits
the reading, and at most a second more before a reset whose close came
within two seconds of its taking.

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
  the close part, the most reads, `A_US`, `W_US`, and a small state
  machine or pure functions that say, from what was read and when, what
  to do next (read at, sleep until, found, refused, none). The driver in
  `bark-fw/parts` only reads and sleeps as told.
- `bark_parts::clock_chip::ClockChip::edge` becomes that search; `poll`
  as it stands is the close part with its own limit. The console's probe
  uses the same search (`clock search` then needs no copy of it).
- `Rate::measured` and the time away add `A_US` where the list says.
- `bark-fw/src/clock_chip.rs`: the wait at the taking is a try's whole.
- `bark-sim/src/install.rs`: the reading comes a second later; its test
  pins the firmware's figures as today.
- Tests: the search's decisions over edges at every phase of the step,
  a second that strays by the stated most, an edge refused once and
  twice, a chip that never ticks; the bound of 154 accesses holds in all.

## Work

1. This note and the specification (done by the coach).
2. Two reviews of the specification's change, apart.
3. The build, in its own checkout; the coach reads it; an adversarial
   review.
4. The simulator's install scenarios again.
5. Boards: the probe's long runs for `W`; an install on boards with the
   time away compared with the host's; the kept slots.
