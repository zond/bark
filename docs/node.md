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
its own crystal. Its supply, as read from the board's schematic, comes
through a diode from the nRF52840's regulated supply, with a place for a
backup cell beside it, so that it counts through every reset of the
MCU but a loss of power; two boards measured 2026-12-13 counted through
a soft reset, the watchdog's, the reset button's on USB and on the cell
alone, and a swap, and had counted since the factory
(`docs/carry-all-2026-12-13.md`, "Clocks across the reset"). The node
reads it to measure the time away across a reboot it closed for
([updates over the mesh](protocol.md#updates-over-the-mesh), the install);
its time of day means nothing to the node.

*An edge.* The node finds an edge of the chip's seconds by polling the
seconds register: the edge lies between the start of the last poll that
read the old second and the end of the first that read the new, a window
of about 0.52 ms on the bench. The chip holds an increment due during a
read until the read ends (PCF8563 datasheet §8.5), so a pause inside a
read moves no edge out of the window. The bus yields after each byte
(roadmap D218), so whatever runs meanwhile widens a poll's window; the
node places the edge at the window's middle and counts half the window
as its error. Then it reads the seven time registers in one access,
twice, and takes the edge only if the poll's new second is the old one's
next, the two reads are alike, and their seconds are the ones the poll
saw arrive: a pause between the poll and the read would put the edge's
second one off, and a bit read wrong in the minutes or the hours the time
away by a minute or more, so it takes the next edge, and with none no
reading. The wait for an edge
is the chip's longest plausible second and a poll, 1 005 ms: 1 s at the
nominal rate, slower by both crystals' tolerance and their temperature
(below), and longer by the most one second strays, doubled as `W` is; a
chip that shows no edge within it, as with its STOP bit set, gives no
reading.

*The rate.* The chip's crystal may run far from nominal, 3 178 and 3 202
ppm fast on the two boards measured, so the node measures its rate, `k`,
its own seconds per second of the chip, over as long a span as it has.
At every boot it finds an edge `c0`, at its clock's `t0`; when it closes
for a reboot, the first edge `c1` after it becomes about to reboot, at
`t1`, most often before it takes what it keeps. Then
`k = (t1 − t0) / (c1 − c0)`, over the whole time the image ran, with
the error `δk = (W + h0 + h1) / (c1 − c0)`, `h0` and `h1` the
half-windows. Without `c0`, or with `c1` the same second, there is no
reading; nor where `k` is more than 2 % from a second, a check that the
edges were read right, not a bound of the parts: the boards' chips ran
0.32 % fast, six times less. A short span gives a large error, which the
slots' allowance then refuses; no rate is assumed.

*The time away.* The tables' header ([updates over the
mesh](protocol.md#updates-over-the-mesh), the install) keeps `c1`, `e1`,
the time from the taking to `c1`, negative where `c1` came first, `h1`,
`k` and `δk`. At the next boot the node first programs `c1`'s used mark
in the header, then finds the edge `c2`, at its new clock's `e2`, which
is also this boot's `c0`. With `H = c2 − c1`, the time away, from the
taking to the new clock's start, is `m = k × H + e1 − e2`, and its error

`e = W + h1 + h2 + (δk + D) × H`.

`W` is the widest spread of the chip's edges about one straight line
through them: 12.4 ms over 1 196 edges in 20 minutes on board 3112, and
13.1 ms over the run's second half alone (measured 2026-12-13, room
temperature), taken twice, 26 ms, until more boards are measured cold
and warm. It already holds the poll's windows on the bench, so adding
`h1` and `h2` errs safe. `D` is how far the rate over the time away may
differ from the rate over the run, as both crystals, the node's and the
chip's, are 32.768 kHz tuning forks whose rate falls with the square of
their distance from a turnover: at most −0.04 ppm/°C², a turnover of 20
to 30 °C (NX2012SE datasheet, MU01260; the boards' own parts are not
named). From the turnover's far end to −20 °C, a roof in winter, one
crystal slows by up to 0.04 × 50² = 100 ppm while the other may not, so
`D` is 100 ppm, provisional until measured cold and warm. The truth lies
within `m ± e`. A reboot asked for by a phone, away about half a second,
gives about 27 ms; an install, away about a minute after an image that
ran ten minutes, about 35 ms. Rounded so as to err safe: the shorter end
down, the longer end and `e` up, to the microsecond.

`e` has one term more after a reboot under the running watchdog, which
holds the node's 32.768 kHz clock on its RC oscillator through the reset:
the clock runs on it until the crystal has started, about 0.25 s and at
most 1 s, at up to ±2 % (nRF52840 Product Specification, LFRC,
fTOL,LFRC), so `e2` errs by up to 2 % of that time, 5 ms typically and
20 ms at most, which is added to `e`. An install's `e` is then at most
about 55 ms, still within the slots' allowance of 125 ms.

The slots' allowance ends the slots kept after a long time away on its
own, as `D` and `δk` grow with `H`: `W` and the half-windows take about
26.5 ms of the 125, which leaves 98.5 ms for `(δk + D) × H`. After a
long run `δk` is near 0, so the slots stop being kept after about 16
minutes away; after a ten-minute run `δk` is 26.5 ms over 600 s, 44 ppm,
and they stop after about 11 minutes; with the RC term at its most, 20 ms
less, after 13 and 9 minutes.

*No reading.* There is none, and the time away is bounded or not known
as if there were no chip ([updates over the mesh](protocol.md#updates-over-the-mesh),
the install), when:

- the boot follows a power-on or a brown-out. The chip's supply is the
  nRF52840's, less a diode's drop, so a sag deep enough to slow the
  chip's oscillator, below its 1.0 V (PCF8563 datasheet, Table 29),
  takes the nRF52840 below its brown-out level first; and its
  voltage-low flag, which trips between 0.9 V and 1.0 V, need not tell
  of it;
- the chip does not answer, shows no edge within the wait, has its
  voltage-low flag set (PCF8563 datasheet §8.4.1.1) at any of its reads,
  or fails the edge's checks above at both tries;
- a register holds what is not a time, a digit over 9 once the bits the
  datasheet leaves unused are masked, or a year past 2099, which a chip
  the node set to 2000 does not reach in the life of a board;
- the header holds no rate, `c1` is marked used already, as when a boot
  was reset during its poll and the chip may have lost a second to its
  bus's watchdog (PCF8563 datasheet §9.6), or `c2` is before `c1`;
- the node's clock ran on its RC oscillator on either side.

Otherwise it is a reading whatever the reset that came between, the
reset button's included, and whatever its error: every age takes
`m + e`. Only the slots and the watches ask that `e` be within the
slots' allowance.

*Where it runs.* The polls run in a task of their own. A boot whose
tables' header holds an unused `c1`, and whose reset kept the chip's
supply, waits for the reading before the core's first event: about half
a second on average from the poll's start, once the tables are read. At
most it is the bus's recovery, 0.1 ms, a read of the registers, 1.6 ms,
CLKOUT's write, 0.4 ms, and two tries, each the wait, 1 005 ms, the poll
that overran it, 0.5 ms, and the two reads after the edge, 3.2 ms: 2.02
s, and whatever other tasks hold between the bus's bytes. A chip whose
time had to be written, with VL or STOP set, gives no reading, and the
boot does not wait for its edge. The kept
state, the tables, the messages and a relay's slots, then goes back once,
with the time away measured to one instant, and the node starts its radio
work; a relay sends nothing in that second anyway, its first slot a
random time within its interval at any other boot
([heartbeat](protocol.md#heartbeat), first slot). Every other boot finds
`c0` beside the radio's work, which does not wait for it. The poll for
`c1` begins as the node closes for a reboot, by a phone's ask or an
install's, beside the close, so that the radio is not held. One poll runs
at a time: a close asked again while one runs takes its edge, which is
after this run's `c0` and so a true `c1`; a close after the node opened
again polls afresh, as an older `c1` would lengthen `H`, and `e` with it
by some 9 ms a minute after a ten-minute run. The reset waits for a
running poll, so that it never cuts a transfer, which may cost the chip
up to a second (PCF8563 datasheet §9.6): at most the wait after the
taking. A poll begun at the close finds its edge within the wait and
reads it in about 4 ms more, so its first try has ended by then unless
the node took what it keeps within about 4 ms of the close; a second
try, after reads that failed the checks, has what is left of the wait.
Past it the node keeps no reading.

*What it costs.* The bus is driven in software, and a poll yields to
other tasks between bytes but never sleeps, so the processor stays awake
through it: 3 to 6 mA for up to a second, at each boot and each close for
a reboot, under 2 µAh each, what a sleepy node's radio spends in
about 20 s. A
clock the bus finds held is freed by nine clocks, yielding after each,
which holds the processor at most 50 µs at a time; every other step of
the bus at most a byte, about 90 µs.

*The chip's own state.* A boot that finds the voltage-low flag or the
STOP bit set writes, in one access from Control_status_1, that register
and Control_status_2 cleared and the time, any value, which clears both
and starts the count (PCF8563 datasheet §8.4.1.1), and takes `c0` after
the write; every boot writes CLKOUT_control off. The bus's pull-ups are
on the board's switched supply, so the chip is read only with that
supply up and settled, 10 ms: the node raises it at boot before its
first poll. A driver starting its bus first clocks SCL nine times and
sends a stop, which releases both lines whatever SCL does, so that a
read a reset cut leaves the bus free.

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
full page stays until the next such turn. No valid page, and the second
page of layout 2 (the same entries on that page alone): its entries are
read, and the first write turns to the first page. Otherwise, no valid
page: nothing is kept, and the first write turns to the first page
(roadmap D188, D241).

The bring-up order and the test rig: `roadmap.md`, Phase 2.
