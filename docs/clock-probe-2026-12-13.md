# The clock chip's probe (2026-12-13)

Roadmap D294 has a node measure how long it was away across an
install's reboot with the board's clock chip, a PCF8563 (U5 on the
T-Echo's schematic; SDA P0.26, SCL P0.27, INT P0.16, CLKOUT not wired;
its supply RTC3V3 through a diode from the nRF52840's VDD). Before the
node's driver was built, the bench had to show four things on real
boards (below). This probe is what the bench ran for them. It is part
of the measurement console (`bark-fw/console/src/clock_chip.rs`,
`bark-fw/README.md`, "Console"), and now drives the chip over the
node's own bus (`bark-fw/parts/src/clock_chip.rs`).

## What it is

- **The bus.** Driven in software on the two pins, open drain, at about
  100 kHz: 5 µs low and 5 µs high, above the standard mode's 4.7 µs and
  4.0 µs (I2C-bus specification, UM10204, Table 10), and SCL waited for
  until it reads high, so a slow rise lengthens a bit rather than
  breaking it. The waits count the CPU's cycles at three a loop, the
  least a loop of `cortex_m::asm::delay` takes on the Cortex-M4; the
  first build counted one, and its bits were three times as long
  (Results). No fact in the repository says whether the board has
  pull-ups of its own on SDA and SCL, so the pins' own are enabled,
  13 kΩ typical (nRF52840 Product Specification, GPIO). At boot the bus
  is freed with nine clocks and a stop, in case a reset cut a read
  short with the chip holding SDA low. A stop releases both lines even
  when SCL cannot rise. INT is not used.
- **The rail.** The bus works only with the switched rail up,
  `PWR_EN AND (PWR_ON OR VBUS)` (`docs/external-flash-2026-11-06.md`,
  "The supply"): on the cell alone, the rail down, both lines read low
  at boot (Results). So the console raises the rail, both pins high, and
  waits its 10 ms settling (`bark_image::ext_flash::RAIL_SETTLE_US`)
  before the first read; the radio's start then takes the pins and
  holds them as before. A boot whose first read finds the bus busy waits
  the settling again, frees the bus and tries once more. Where the
  board's pull-ups sit, on the rail or on the chip's side, no note in
  the repository says; `clock pins` tells. The rail costs nothing more
  than today: the node and the console hold it up from the radio's start
  for as long as they run, on USB and on the cell; what it draws with
  its loads asleep is not measured in the repository (its regulator,
  an AP2112K, about 55 µA typical by its datasheet). The node's driver
  must read the chip only with the rail up and settled: at the taking
  it is, and after the boot only once the radio has raised it.
- **The reads.** Control_status_1 to Years, nine registers from address
  0x00, in one transfer, so that the seven time registers agree: the
  chip holds its counters still while it is read (PCF8563 datasheet,
  Rev. 11.1, §8.5). The time is decoded from BCD, VL apart, to seconds
  since 2000, `c` (`bark_fw_logic::clock_chip`, tested on the host).
- **The clocks.** The node's clock, `node_us`, is the one the node
  image's core reads (`bark-fw/src/clock.rs`, `core_now`): the embassy
  clock on RTC1, which counts the 32.768 kHz clock, to 30.5 µs. The
  console starts that clock on the crystal as the node does, falling
  back to the RC oscillator (`bark_image::lfclk`), and logs which at
  boot (`lfclk: crystal, started in N ms`); RTC1 stands still while the
  crystal starts. Beside it, `fine_us`, the console's stopwatch, TIMER1
  at 1 MHz on the high-frequency clock, which `clock edge` first puts
  on the 32 MHz crystal. Each line that times something says the
  sources then running, `lfclk=crystal|rc hfclk=crystal|rc`.
- **An edge.** The seconds register, VL_seconds, read alone (one byte
  after the register's address), polled until it changes. `window_us`,
  on the stopwatch, runs from the start of the last read that saw the
  old second to the start of the first that saw the new: the edge lies
  in it, as a step due during a read waits for its end (§8.5). It is
  the precision, about one read's length.
- **The mark.** An edge's count `c1`, the node's clock at it `e1`, the
  µs from it to the old boot's last instant `left`, a tag and a check,
  in the last 20 bytes of the panic message's region (`bark_image::layout`,
  PANIC_DUMP). That RAM lies below every other use of it, and a reset
  through the board's bootloader and the loader leaves it as it was, as
  the panic messages of earlier boots show. A panic message long enough
  to reach the mark spoils it, which the check says. Not GPREGRET or
  GPREGRET2: a byte each, the first the bootloader's own.
- **At boot.** Before anything else, after the 32.768 kHz clock's
  start: if a mark is kept, it is cleared, the next edge (`c2`, `e2` on
  the node's clock) is found with the processor held, and the log says

  ```
  clock: away <ms> ms (chip c1→c2, node e1=… left=… e2=… window_us=… lfclk=… hfclk=…)
  ```

  the time from the old boot's last instant to the new node clock's
  start, as the node would read it: (c2 − c1) s − left − e2, `e1`,
  `left` and `e2` on the node's clock. It holds the crystal's start,
  during which that clock stands still. `VL set: not a measurement` follows if
  VL was set at the edge. A boot with no mark says `clock: no mark`.

## The commands

| | |
|---|---|
| `clock` | the nine registers in hex, `vl`, `stop`, the time and `c`, the node's clock and the stopwatch at the read (`node_us`, `fine_us`) and the read's length, the bus as the boot found it (`idle`, `sda-low`, ...), the supply (`mainreg`, `regout0`, `vout`), the clocks' sources and this boot's `reset`; then what the boot found of a mark, as a boot on the cell alone logs to no host |
| `clock pins` | SDA and SCL read with the pins' pull-ups, pull-downs or neither, nothing driven: with the rail as it is, then cut for 100 ms, then up again; then the radio reset, as the rail's cut took its supply. A line high with a pull-down has a live pull-up of its own; one low with a pull-up is pulled low from outside |
| `clock set` | VL cleared and the count started at 2000-01-01 00:00:00, the clock running and the alarm and timer off; then as `clock` |
| `clock edge [n]` | the 32 MHz crystal started if it does not run; n edges, default 10, each polled for after a sleep to 100 ms before it; each with `c`, `vl`, `node_us`, `frac_us` (node_us mod 1 s), `off_us` (node_us less the first edge's, less the chip's seconds between), `fine_us` and `fine_off_us` (the same on the stopwatch), `window_us` and `read_us`; then `span_us` (the chip's), `off_us`, `node_vs_chip_ppm`, `fine_off_us`, `fine_vs_chip_ppm` and the sources |
| `clock mark` | an edge kept as the mark, `left` 0 |
| `clock mark reset` | the same, then a soft reset once the log has reached the host, `left` the time to it |
| `clock mark watchdog` | the same, then the processor held until the watchdog resets the chip, 300 s to 600 s on (`bark_parts::update`, the trial's 600 s fed every 300 s) |

`clock mark reset` and `clock mark watchdog` are refused, as `reboot` is,
on a low battery with a swap committed.

**The supply line.** `mainreg` is the nRF52840's regulator mode
(POWER, MAINREGSTATUS). In `high (VDDH)` mode VDD, which the pins and
the bus run at, is REG0's output, set by UICR REGOUT0 (`vout`; erased,
`0xffffffff`, is 1.8 V). In `normal (VDD)` mode VDD comes from outside
the chip and REGOUT0 does not apply.

## Running it

From `bark-fw/`, a bench-only console with the loader, and a second one
to swap in (`bark-fw/README.md`, "Updates"):

```
(cd ../bark-loader && cargo build --release)
for v in 2 3; do
  BARK_BENCH_ONLY=1 BARK_IMAGE_VERSION=$v cargo build --release -p bark-console
  scripts/image.py pack target/thumbv7em-none-eabihf/release/bark-console target/clock-probe/console-v$v.img
  scripts/image.py sign target/clock-probe/console-v$v.img keys/bench.pem --key-id 255
done
BARK_BENCH_ONLY=1 BARK_IMAGE_VERSION=1 cargo build --release -p bark-console
scripts/uf2.py --loader ../bark-loader/target/thumbv7em-none-eabihf/release/bark-loader \
    target/thumbv7em-none-eabihf/release/bark-console target/clock-probe/console-v1.uf2
scripts/bench.py on ID target/clock-probe/console-v1.uf2
```

`bench/clock-probe.sh ID set`, with `scripts/bench.py capture DIR`
logging, runs `clock set`, `clock`, `clock edge 10`, `clock mark reset`
and `clock` after the boot. It is not a scenario: `scripts/bench.py run`
builds the node.

## The four checks

**(a) The chip answers at the pins' voltage.** On every board `clock`
prints the registers, not `NoAnswer`, and `clock set` then `clock` read
VL 0 and the time counting. Its line gives the regulator's mode and
REGOUT0; a meter on RTC3V3 (C36) gives the chip's supply, which its bus
needs at 1.8 V or more (Table 29). A board that answers only after the
console's radio has started (any command, against the boot's line)
would have pull-ups on the switched rail.

**(b) It counts through every reset.** After `clock set`, with the host
logging:

- soft: `clock mark reset`;
- watchdog: `clock mark watchdog`;
- pin: `clock mark`, then the reset button;
- the bootloader's swap: `scripts/image.py stage target/clock-probe/console-v2.img PORT`
  without `--reboot`, then `clock mark reset`; the loader swaps version
  2 in, which logs `update: version 2 confirmed`; `console-v3.img` the
  same way for a second swap.

Each boot logs `clock: away`, VL clear, `c2` past `c1`, and `reset=`
the cause expected. Against the host: `clock edge 1` before and after,
their `c` apart by the host's time between the two lines to the log's
latency, tens of ms.

**(c) The same on the cell alone.** BAT1 fitted or not, by eye. On USB,
`clock mark` or `clock mark watchdog`; unplug USB; for the mark alone,
press the reset button on the cell. Plug in again: `clock` gives the
boot's reset, its `clock: away` line, VL 0, and `c` against the host's
time since the mark.

**(d) The edge's precision and the time away.** `clock edge 60`: the
spread of `off_us`, as each edge is placed within its `window_us`;
`node_vs_chip_ppm`, the node's 32.768 kHz crystal against the chip's
(±5 ppm on average, datasheet §14.1; the node's within its 20 ppm):
the node's time less the chip's over the chip's, so a chip that runs
fast reads negative; and `fine_vs_chip_ppm`, the 32 MHz crystal against
it. The two agreeing on a large figure would put the
error in the chip's crystal. The time away of ten soft resets: their
spread, against the precision; their value is the reset's path through
the bootloader, the loader and the console's start, alike each time.
One board has no reference for the time away itself beyond the host's
clock; the two-board check of D294's note is that reference, for the
node's driver.

## What a failure means

What the probe assumes, and so what each failure would point at:

| failure | points at |
|---|---|
| `rail=down` in `clock`, or a line low in `clock pins` with the rail up | the bus's pull-ups not on the rail, or the rail not up |
| `NoAnswer` on every board | the chip's address 0x51 (A2h, A3h) or the pins P0.26 and P0.27 wrong, or RTC3V3 below the bus's 1.8 V |
| `ClockHeld` or `Busy`, or `bus_at_boot` not `idle` after a cold power-up | a pull-up missing or too weak on that line, or another part holding it |
| answers after the radio's start but not at boot | the board's own pull-ups on the switched rail, which is down at boot |
| `window_us` far above `read_us` | the poll interrupted; a one-byte read of about 0.45 ms is the bus at 100 kHz |
| `hfclk=rc` in a `clock edge` summary | the 32 MHz crystal did not hold for the run; `fine_vs_chip_ppm` then means nothing |
| VL set after a reset of the MCU | RTC3V3 falls with the reset: not on VDD as the schematic reads |
| `clock: no mark` after a reset | the RAM below 0x20000400 not kept through that reset (the watchdog's, or the swap's) |
| `clock: the mark is spoiled` | a panic message reached it, or the RAM was kept only in part |
| `NoEdge` | STOP set, or the chip's crystal not running |

## Results

| board | mainreg, vout | RTC3V3, V | BAT1 | (a) answers | (b) soft | (b) watchdog | (b) pin | (b) swap | (c) cell | (d) window, µs | (d) chip against the node's crystals and the host, ppm | (d) away, soft, ms |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 3112 | high, 3.3 V (REGOUT0 0xfffffffd) | | | yes, VL clear, counting since the factory | VL clear | yes: mark kept, away 566 482.721 ms, `reset=watchdog`, VL clear | | | | 1 336 (first build); 515 (mended) | 3 178 fast end to end over 20 minutes, 3 182.8 by least squares; the edges within 12.4 ms of the line | 505.5 |
| a89b | | | | yes | VL clear | | yes on USB: `reset=pin`, mark kept, away 43 002.472 ms (`left=0`, e2 997 528), VL clear | yes, to v2: away 46 006.836 ms (chip 998→1045, e2 862 976), `update: version 2 confirmed`, VL clear | counted (c 1 509 after, VL clear), but the boot's read failed: below | | 3 202 fast (`node_vs_chip_ppm` −3 192), residual ±1 ms over 60 edges | 507.2 |

**3112, the first build (2026-12-13).** The bus at boot idle; the nine
registers read in 3 706 µs and the edge poll's one byte in 1 332 µs,
three times the design's, from the wait counted at one cycle a loop.
`clock edge 10` gave −1 393 ppm on the stopwatch alone, which ran on
the internal oscillator: withdrawn. The second build ran the stopwatch
on the 32 MHz crystal and timed the node's clock beside it.

**a89b, the second build (2026-12-13).** `clock edge 60`:
`node_vs_chip_ppm` −3 192, the chip 3 202 ppm fast against both of the
node's crystals, 32.768 kHz and 32 MHz, and against the host: the error
is the chip's crystal, beyond its ±5 ppm average (datasheet §14.1), not
the node's. Over the longest swap, 66 s, that is 211 ms, beyond the
slots' allowance of 125 ms each side; so the node measures the chip's
rate against its own crystal over the whole time its image ran, not the
chip's nominal second (`docs/node.md`, "The board's clock chip"). The
times away above are counted in the chip's fast seconds, so read long
by the same 0.32 %: the swap's 46 s by 147 ms.

**3112, the mended probe (2026-12-13).** `clock edge 1200`, the node's
clock on its crystal: 1 196 edges over 20 minutes, `node_vs_chip_ppm`
−3 168 end to end, the chip 3 178 ppm fast, and 3 182.8 by least
squares. The edges spread 12.4 ms about the run's straight line and
13.1 ms about the line through its second half; one second differs from
the mean by −1.9 to +1.7 ms. The two boards agree within 25 ppm. The
edges are kept in `bark-fw/logic/tests/data/clock-3112-edges.txt`, over
which the node's arithmetic is tested.

**a89b on the cell alone.** `clock mark` on USB (c1 1 434), USB
unplugged, the reset button pressed once on the cell, USB back about
10 s later. The boot logged `clock: away not measured: Busy (chip
c1=1434)`; at 28.758 s `clock` answered `clock: Busy bus_at_boot=both-low`;
at 51.905 s it read the chip, VL clear, c 1 509: it had counted
throughout. A boot on USB found the bus idle. Read from the repository:

- At a pin reset the rail's pins float, and on the cell, with no VBUS,
  the rail is down until the radio's start raises it (the switched
  rail's logic, above; `bark-fw/parts/src/radio.rs`, `boot`). Both
  lines read low with the pins' pull-ups on: they are pulled low from
  outside, as by pull-ups to a rail that is down, its loads drawing it
  to ground. On USB, VBUS turns the rail's switch on and a floating
  `PWR_EN` leaves the rail half up (`bark-board`, `Power`), enough for
  the lines to read high. So the bus's pull-ups are on the rail, or
  something on the rail holds the lines: `clock pins` on the cell tells
  which.
- The read 28 s on failed with the rail long up because of the probe
  itself: at boot its stop, finding SCL held low, returned before
  releasing SDA, which it left driven low; the next transfer found the
  bus busy, freed it, and the one after read. Mended: a stop releases
  both lines whatever SCL does, and the rail is raised before the first
  read.

## Correction, 2026-12-15: the chip is fast only while it is polled

Board 9654, at room temperature, on USB and for 89 minutes of it on its
cell. From 21:08:06 to 00:48:14 the chip counted 13 208 s, the host
13 208 s and the node's clock 13 209.47 s. Polled without pause for the
next 20 minutes (`clock edge 1200`), it counted 1 199 s in 1 190.60 s of
the node's clock, 7 050 ppm fast. Read once and then left for half an
hour, it counted 1 797 s in 1 797.88 s: level, within the reads' one
second.

So the 3 178 and 3 202 ppm above, and 6 361 to 8 200 ppm on 9654, are
the rate of a chip being read some two thousand times a second, not of
its crystal; "the error is the chip's crystal" above is withdrawn, and
the times away in the table were not long by 0.32 %. The cause was not
looked for. What follows for the node is in `docs/node.md`, "The board's
clock chip".

**Later the same day: it is the reads, not the time.** `clock edge n`
sleeps 900 ms after each edge and polls only the last 93 ms or so, about
180 reads, for its 7 ms a second: about 39 µs a read on 9654, a little
over one cycle of 32.768 kHz, and about 17 µs on 3112 and a89b. A single
`clock edge 1` first polls without pause until an edge, up to a second.
Forty of them, some 2.7 s apart, put the chip 1 665 ms ahead of the
node's clock over 111 s: 43 ms a search on the mean, 9 to 72 ms, as
7.5 % of a search of 0 to 1 s would. The node's own search polls without
pause in the same way (`bark-fw/parts/src/clock_chip.rs`, `poll`).

## Correction, 2026-12-15: the node's crystal is not within 20 ppm

Test (d) above took the node's crystal to be within its 20 ppm. The
bench's clock check (`bark-fw/scripts/checks.py`, `rates`) found every
board's 32.768 kHz clock fast of an NTP-kept host at room temperature,
2026-12-13 to 15: a89b, b41e, f308 and c367 by 109 to 135 ppm over 1.5 to
6 h a run, 9654 by 75 and 84 ppm over 3 minutes a run. Over the 3.7 h in
the correction above, 9654's node clock counted 1.47 s more than its
chip and the host, which agreed to whole seconds. What the node assumes of both crystals is in
`docs/node.md`, "The board's clock chip".
