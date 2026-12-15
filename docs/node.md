# bark: the node's own business

What a node does that no other device depends on: a node that did these differently
would still talk to every node and phone. The specification is `protocol.md`, the
radio, and `phone-link.md`, the phone; this file builds on both. It states what the
firmware does, with each number's source; the reasons are in `roadmap.md` by
D-number.

## Screen and buttons

A node has a 200 × 200 e-paper screen, a user button and a reset button
(`bark-fw/board`; drawing: `bark-fw/README.md`, Display). They show
and do this:

| | |
|---|---|
| by default | a QR code of the project's page, `zond.github.io/bark`, and the node's ID under it |
| beside each button | what it does: `REBOOT` at the reset button; at the user button `INFO` on the code and, on the node's state, the role a hold would give, `SLEEP (3s)` or `WAKE (3s)`; a relay flushing to turn sleepy shows as sleepy, as a hold turns it relay; nothing where a hold would not be taken ([nodes](protocol.md#nodes)) |
| while a phone pairs | `PAIR CODE` and the passkey, drawn as soon as the pairing asks for it ([pairing](phone-link.md#pairing)), until the pairing ends or is abandoned |
| while a change to the phones waits | `CONFIRM` and its code ([phones](phone-link.md#phones)), at most 30 s |
| after a pairing refused for want of room | `PHONES FULL`, 30 s |
| user button held 3 s | flips the role ([nodes](protocol.md#nodes)) the moment the 3 s have passed, while still held; the screen says nothing of a forced role |
| a shorter press | flips the picture between the code and the node's state |
| reset button | resets the chip; the node boots the image it ran |

## The battery

A node is sleepy or a relay by its battery's low and high level, which says too
when it reads its cell ([sleepy nodes](protocol.md#sleepy-nodes)). The levels are
points on the cell's curve, read from a calibrated reading:

| | |
|---|---|
| calibration | after 3 h on external power, the first reading an hour into battery is a full cell's, 4.128 V, the curve at 100 %, and every reading after it is scaled to match; a scale beyond ±3 % (the SAADC's gain error at gain 1/6, nRF52840 Product Specification) is not taken; the scale is kept across a reboot; before the first one readings are taken as read |
| the cell's curve | the charge left at a calibrated reading: 5 % + 60 %/V × u + 66 %/V² × u², u the volts above 3.300 V, rounded to the whole percent, within 0 and 100 %; a level's voltage is the curve's inverse, rounded to the millivolt (`docs/discharge-2026-11-11.md`; roadmap D210) |

The curve has no term for temperature (open item O24).

**How long the battery lasts.** A node on battery shows how long it can go
on as it runs now ([screen and buttons](#screen-and-buttons); roadmap D169,
D189). It keeps two drains, in percent of the cell an hour: as a relay
with its GPS at rest, and as a sleepy node. Each starts at the figure
below and is moved by samples:

- A sample runs from a reading to the first one at least 13 h later while
  the node runs one of the two ways. It starts an hour after any change of
  that, of the power or of the calibration; a change, or a relay's GPS
  tracking, ends it unused.
- Its drop in percent over its hours moves that way's drain as a moving
  average over 83.7 h.
- Time left, a relay: until the low level at its drain. A sleepy node:
  until the cell is flat; above the low level the whole of what is left at
  its drain; at or below it the low level's share less the time since the
  first low reading.
- The drains are kept across a reboot
  ([implementation notes](#implementation-notes)).

| | |
|---|---|
| a relay's first drain | 0.836 % an hour: 6.41 mA of 767 mAh; radio 6.38 mA (5.8 mA listening, 32 mA for its airtime, `docs/battery-role-2026-10-25.md`), divider 12 µA, GPS in standby 20 µA |
| a sleepy node's | 0.0772 % an hour: 0.59 mA; radio 0.56 mA ([delivery](protocol.md#delivery)), divider, GPS in standby |
| a sample | at least 13 h: a 1 % drop at a sleepy node's drain, 13.0 h, rounded up to the hour |
| the average | over 83.7 h: a relay from full to 30 % at its first drain |
| the cell | 767 mAh, the charge the curve's run gave |

A full relay on battery shows 3 days and then sleeps about 11 more; a full
sleepy node shows 54 days.

A sleepy node with no place whose anchor is not heard listens a rotation
in three ([relay choice](protocol.md#relay-choice), A node with no
place): its radio draws about 2.1 mA, 195 s of each 585 at 5.8 mA, and a
full cell lasts it about 14 days.

## A relay's GPS

A relay's GPS runs all the time on external power, and for the first
hour it relays on battery: from the loss of power, a boot on battery, or
a turn to relay on battery by its battery's high level or the button.
That holds until the relay has stood **still** a day; then it rests in
standby and searches every half hour, and every hour once it has stood
still two days (roadmap D250).
After that hour, and whenever the position is a map point, it rests and
searches at no set time (roadmap D81, D82). A relay's still time counts
while it is a relay with a place, fixed, its position not a map point
and not waiting for the fix that is its place; it waits while the node
is sleepy, and starts again from none when the node is carried, its map
point is set, or it takes a new place from a fix. It is kept across a
reboot in whole hours ([implementation notes](#implementation-notes)).

A resting relay, but at a map point, also searches as a sleepy node does ([beats](protocol.md#beats)),
with no back-off, at boot, when it turns relay, and when the radio says
it may have moved: over each worst-case rotation it sums the squared
**surprises** of the heartbeats of its fixed relay neighbours, each
heartbeat's RSSI less that neighbour's averaged RSSI before it
([neighbour table](protocol.md#neighbour-table)), and searches when the sum passes
the point below. A search that finds a far fix keeps the GPS running
until the node is carried or a fix is near again.

| | |
|---|---|
| first on battery | an hour: the GPS's 29 mA on battery (L76K Hardware Design, Table 2), the current the cell's 767 mAh are measured in ([the battery](#the-battery)), is 4 % of the cell in an hour, and a relay unplugged for a moment keeps its fix |
| still | a day, 24 h, the owner's choice: running, the GPS draws 38 mA of a node's 54 mA on USB (`docs/solar-test-2026-11-24.md`) |
| searches while still | every 30 min in the second still day, every hour after it, the owner's choices: a search to its limit of 60 s at 38 mA adds at most 1.3 and 0.6 mA |
| fading | σ = 4 dB ([relay choice](protocol.md#relay-choice), roadmap D38) |
| a surprise's variance | 4σ²/3, 21.3 dB² |
| the sum | the squared surprises of a rotation, 195 s, each over 4σ²/3 |
| the point | two standard deviations above the mean of a chi-square with k degrees, k the heartbeats, by Wilson–Hilferty: k (1 − 2/(9k) + 2 √(2/(9k)))³ |

## Implementation notes

**Rust stack:** `embassy-nrf` (nRF52840); the SX1262 driven by
`bark-driver`'s sequencer, its commands encoded by a vendored copy of
`lora-phy` (roadmap D4, D88); TrouBLE with the Nordic controller for BLE
(D5); the stock UF2 bootloader for flashing (D6), and a loader of our own
behind it that swaps in a new image and back if it does not confirm itself
(D79). The protocol core does no I/O of its own and owns its routing and
tables (D1, D3; `core-interface.md`). Crate layout: D7.

**Updates.** A node on battery whose last reading is at or below the low
level ([sleepy nodes](protocol.md#sleepy-nodes)) starts no swap to a new image; on
external power nothing limits it (roadmap D143). A node stages only an
image above its own version and signed by a key it was built with, the
project's and, on a bench build, the bench key (roadmap D144, D154).

**RAM (256 KiB):** every board holds a relay's tables, the heard table and
the delivery queue included (roadmap D71); sizes: `core-interface.md`,
Memory; `bark-image/src/layout.rs`.

**Stored state.** A node keeps in flash, written only when it changes, and
comes back with ([channel at boot](protocol.md#channel-at-boot)):

| | |
|---|---|
| home channel | a relay keeps it and makes no choice at the end of its first rotation; a carried sleepy node keeps the one it had when last fixed |
| the place a fixed node stands | its position after the reboot, and whether it is a map point ([position](protocol.md#position)) |
| carried flag | a node stored as carried boots with no place, and its first fix makes it carried there, not fixed, so it stores no place until it is fixed again; one built with a place boots fixed there ([position](protocol.md#position)) |
| how long a relay has stood still | in whole hours, up to 48, past which its GPS changes no more; it counts on from there ([a relay's GPS](#a-relays-gps)) |
| a fixed sleepy node's anchor, ID and position | taken at once ([relay choice](protocol.md#relay-choice)) |
| whether it is a relay | a fixed relay that boots on battery relays on ([sleepy nodes](protocol.md#sleepy-nodes)) |
| whether its battery turned it sleepy | its battery is low from the boot ([sleepy nodes](protocol.md#sleepy-nodes)) |
| its battery readings' scale | from its last calibration ([the battery](#the-battery)) |
| the drains it learned on battery | a relay's and a sleepy node's, each in steps of 2.2 % of its first, up to 16 times it either way ([the battery](#the-battery)); one write a sample at most |
| record | 32 bytes with a checksum, appended to one of two 4 KiB pages of flash of 128 slots (`bark-fw/logic/src/store.rs`) |

Not kept: any other timer; a carried node's place; a carried sleepy node's
anchor; the noise floor; that a node its battery turned sleepy has read
high since, while carried.

**Across a reset.** A reset other than a power-on or a brown-out keeps
the RAM (nRF52840 Product Specification, POWER, Reset behaviour), and a
few words in it below what the images use, beside the fault record:
the duty bucket's level with its check, written as each frame is paid
for and before it is sent ([duty cycle cap](protocol.md#duty-cycle-cap)); written last before
a reset the node asks for, a mark and the time since it took what it
keeps, which the next boot reads and clears. A word that fails its check
is taken as not there.

**The board's clock chip**, a PCF8563 on the I2C bus, counts seconds on
its own crystal. Its supply comes through a diode from the nRF52840's
regulated supply (the board's schematic), so it counts through every
reset of the MCU but a loss of power (measured 2026-12-13,
`docs/carry-all-2026-12-13.md`, "Clocks across the reset"). The node
reads it only to measure the time away across a reboot it closed for
([updates over the mesh](protocol.md#updates-over-the-mesh), the
install); its time of day means nothing to the node.

*Reading the chip moves it.* Each byte on the chip's bus puts its count
ahead: by 8 to 10 µs on board 9654, a read of the seconds, four bytes
with its addresses, by 39 µs, and by about 17 µs on boards 3112 and
a89b, measured 2026-12-15 (`docs/clock-reads-2026-12-15.md`). Left
alone, a chip kept the second of its node's crystal within 0.1 % over
hours. So the node reads the chip as seldom as placing an edge allows,
counts every byte it clocks, read or written, and the freeing of a held
bus as one, and adds 20 µs for each, twice the most measured, to its
error: `a` below, for the bytes between two edges, the read that saw
each edge counted on both its sides. Provisional until more boards are
measured.

*An edge.* The node reads the seconds register once every step, 23 ms,
until the seconds change; reads nothing until 2 ms before the earliest
the next edge can come; and then reads back to back, a read 0.52 ms,
until the seconds change again. That edge lies between the start of the
last read of the old second and the end of the first of the new, about
0.52 ms apart; the chip holds an increment due during a read until the
read ends (PCF8563 datasheet §8.5). The edge is placed at the window's
middle, with half the window, `h`, as its error. The step is the one
with the fewest reads: a search makes about 1 s / step of the seldom
reads and step / 0.52 ms of the close ones, least at
√(1 s × 0.52 ms) = 22.8 ms, rounded up; 54 reads on the mean.

From one edge to the next is a second of the chip, within both crystals'
tolerance, 2 × 20 ppm, and `D` (below), 0.14 ms, and within `W` (below):
995.86 ms to 1 004.14 ms on the node's clock. The seldom reads so end
after at most 45, the first and one a step until one starts past the
longest second. The close reads begin 2 ms, room for a late wake, before
the shortest second after the start of the seldom part's last read of
the old second, sooner by 20 µs for each byte since; and end after at
most 33.9 ms, 68 reads: the step and a read, the 8.28 ms between the
shortest and the longest second, a read's advance, and the 2 ms.

The node then reads Control_status_1 to Years in one access, twice, and
takes the edge only if the new second is the old one's next, the two
reads are alike, their seconds are the new second, and the voltage-low
flag is clear. An edge refused, or close reads that began after their
edge or saw none, get one more try at the following edge, again after
reading nothing until it is due; then there is no reading. A chip whose
seconds never change, as with its STOP bit set, gives none after the
seldom reads. A read or a wake that other tasks delay widens the window,
and with it `h`, or costs the try; it does not misplace the edge.

*The rate.* `k` is the node's seconds per second of the chip. At every
boot the node finds an edge `c0`, at its clock's `t0`; as it closes for
a reboot, the edge `c1` that a search begun at the close finds, at `t1`,
most often before it takes what it keeps. `k = (t1 − t0) / (c1 − c0)`
and `δk = (W + a + h0 + h1) / (c1 − c0)`, rounded up, `a` for the
bytes from `c0` to `c1`. There is no rate without `c0`, with `c1` the
same second, or with `k` more than 2 % from a second, a check that the
edges were read right. No rate is assumed.

*The time away.* The tables' header ([updates over the
mesh](protocol.md#updates-over-the-mesh), the install) keeps `c1`, `e1`,
the time from the taking to `c1`, negative where `c1` came first, `h1`,
`k` and `δk`. At the next boot the node first programs `c1`'s used mark
in the header, then finds the edge `c2`, at its new clock's `e2`, which
is also this boot's `c0`. With `H = c2 − c1`, the time away, from the
taking to the new clock's start, lies within `m ± e`:

`m = k × H + e1 − e2`, `e = W + a + h1 + h2 + (δk + D) × H`,

the shorter end rounded down, the longer up, to the microsecond; `a` for
the bytes from `c1` to `c2`: the 28 that end `c1`'s search, the read
that saw it and the registers read twice, after which the node reads
nothing more before its reset, and all at the new boot up to the read
that saw `c2`.

| | |
|---|---|
| `W` | 4 ms: twice the widest spread of the chip's edges about one straight line once the bytes' advance is taken out, 1.86 ms over the second half of 600 searches in 20 minutes on board 9654 (2026-12-15, room temperature); provisional until boards are measured cold and warm |
| `D` | 100 ppm, how far the rate over the time away may differ from that over the run: both crystals are 32.768 kHz tuning forks, slowing by at most 0.04 ppm/°C² from a turnover of 20 to 30 °C (NX2012SE datasheet, MU01260; the boards' own parts are not named), so from 30 °C to −20 °C one slows by up to 0.04 × 50² = 100 ppm while the other may not. Provisional, as `W` |
| the RC oscillator | after a reboot under the running watchdog, the node's clock runs on its RC oscillator until the crystal has started, about 0.25 s and at most 1 s, at up to ±2 % (nRF52840 Product Specification, LFRC, fTOL,LFRC), so `e2` errs by up to 2 % of that time, 5 ms typically and 20 ms at most, which is added to `e` |

An install, away about a minute after an image that ran ten minutes,
has `e` about 17 ms, at most about 37 ms with the RC oscillator: `W`,
4 ms; `a` for some 261 bytes, 5.2 ms; the half-windows, 1 ms; and
`(δk + D) × H`, 7 ms. Of the slots' allowance, 125 ms ([updates over the
mesh](protocol.md#updates-over-the-mesh), the install), these first
three take about 10.2 ms, leaving 115 ms for `(δk + D) × H`: the slots
stop being kept after about 19 minutes away after a long run, `δk` near
0, and 16 after a ten-minute run, `δk` 9.9 ms over 600 s, 17 ppm; with
the RC oscillator's 20 ms, after 15 and 13 minutes.

*No reading.* There is none, and the time away is bounded or not known
as if there were no chip ([updates over the
mesh](protocol.md#updates-over-the-mesh), the install), when:

- the boot follows a power-on or a brown-out: the chip's supply, the
  nRF52840's less a diode's drop, may have fallen below the 1.0 V its
  oscillator needs (PCF8563 datasheet, Table 29) without setting its
  voltage-low flag, which trips between 0.9 V and 1.0 V;
- the chip does not answer, shows no edge within the wait, has its
  voltage-low flag set (PCF8563 datasheet §8.4.1.1) at a read of its
  registers, or fails the edge's checks at both tries;
- a register holds what is not a time, a digit over 9 once the bits the
  datasheet leaves unused are masked, or a year past 2099;
- the header holds no rate, `c1` is marked used already, or `c2` is
  before `c1`;
- the node's clock ran on its RC oscillator on either side.

Otherwise it is a reading, whatever the reset between, the reset
button's included, and whatever its error.

*Where it runs.* The polls run in a task of their own. A boot whose
tables' header holds an unused `c1`, and whose reset kept the chip's
supply, waits for the reading before the core's first event: about a
second and a half on average, once the tables are read; at most the
bus's recovery, 0.1 ms, a read of the registers, 1.6 ms, CLKOUT's write,
0.4 ms, and the search: a try's whole, 2 020.8 ms, which is 44 steps, a
read, the longest second, two reads and the registers read twice,
3.1 ms; and for a second try the longest second and two reads more:
3.03 s, and what other tasks hold between the bus's bytes. A chip whose time had to be written, the
voltage-low flag or STOP set, gives no reading, and the boot does not
wait for its edge. The kept state, the tables, the messages and a
relay's slots, then goes back once, with the time away measured to one
instant. Every other boot finds `c0` beside
the radio's work. The search for `c1` begins at the close, by a phone's
ask or an install's, beside it. One search runs at a time: a close asked
again while one runs takes its edge; a close after the node opened again
searches afresh, and the bytes from `c0` then count both. The reset
waits for a running search at most a try's whole, 2 020.8 ms, after the
taking; past it the node keeps no reading.

*What it costs.* The bus is driven in software, and a read yields
between bytes (roadmap D218); between reads the search sleeps. A search
reads for some 30 ms in all, at 3 to 6 mA, at each boot and each close:
under 0.1 µAh each. Freeing a held clock takes nine clocks, yielding
after each, which holds the processor at most 50 µs at a time; every
other step of the bus at most a byte, about 90 µs.

*The chip's own state.* A boot that finds the voltage-low flag or the
STOP bit set writes, in one access from Control_status_1, both control
registers cleared and the time 2000-01-01 00:00:00, which clears both and
starts the count (PCF8563 datasheet §8.4.1.1), and takes `c0` after the
write; every boot writes CLKOUT_control off. The bus's pull-ups are on
the board's switched supply, so the chip is read only after that supply
has been up 10 ms; the node raises it at boot before its first poll. A
driver starting its bus first clocks SCL nine times and sends a stop,
which releases both lines whatever SCL does.

A reboot the node asks for, into a new image gathered over the mesh or
staged by a phone, or into the image it runs at a phone's ask, keeps
more, in the external flash: what the node holds, a page for each
message, and its tables, with each paired phone's tag and its give-back
not yet read, a relay's slots, and the clock chip's reading as it took
them with its rate, behind a header of layout 3
([updates over the mesh](protocol.md#updates-over-the-mesh), the install). Any
other reset, by the watchdog, a fault, the reset button or the power,
comes unannounced and keeps only the store above, the mailbox and the
words in the RAM.

The same pages keep the phone link's state, in entries of one record or
four of their own: each phone's record ([pairing](phone-link.md#pairing)), the last
message its phone confirmed and the last fetch it took
([mailbox](phone-link.md#mailbox)), the public setting ([public nodes](phone-link.md#public-nodes))
and the UTC offset ([settings](phone-link.md#settings)). The last whole entry of each
kind holds; an entry spans its slots, whole or not.

Pages: a page's first slot is its head, the layout (3) and a 16-bit
generation, and is written last; a page whose head is whole and of
layout 3 is valid. At
boot the valid page of the later generation holds, compared modulo 2^16.
On a full page: erase the other page, write the latest entry of each
kind into it from its second slot, then its head, generation + 1; the
full page stays until the next such turn. No valid page: nothing is
kept, and the first write turns to the first page (roadmap D188, D241).

The bring-up order and the test rig: `roadmap.md`, Phase 2.
