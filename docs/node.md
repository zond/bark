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
`bark-driver`'s sequencer, its commands encoded in `bark-fw/parts`
from the datasheet (roadmap D88); TrouBLE with the Nordic controller for BLE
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
Memory; `bark-image/src/layout.rs`. Every board also holds the mailbox
([mailbox](phone-link.md#mailbox)): an index of its ring's 1 024 slots, and for each of
its eight records' rounds the number of the item at each of 32 places,
8 × 32 × 3 bytes = 768 bytes (`bark-app-layer/src/mailbox.rs`,
`PLACES_RAM`); the Notices list of each paired record and of the
guests ([sending](phone-link.md#sending), Notices), 240 bytes each:
2 176 bytes for the lists, 241 for the value as served and 160 for its
attributes (`bark-fw/logic/src/notices.rs`, `bark-fw/src/ble/`); the
guests' bits, each bit's end in 8 bytes, 512 bytes
([public nodes](phone-link.md#public-nodes), The guests' bits;
`bark-fw/logic/src/guest_bits.rs`); and the BLE controller's memory for
nine links and the two advertising sets, 23 148 bytes by the formulas of
its `sdc.h`, 574 of them the second set's (`bark-fw/src/ble/controller.rs`;
release build, `llvm-nm`, 2026-12-19).

**Stored state.** A node keeps in flash, written only when it changes, and
comes back with ([channel at boot](protocol.md#channel-at-boot)):

| | |
|---|---|
| home channel | a relay keeps it and makes no choice at the end of its first rotation; a carried sleepy node keeps the one it had when last fixed |
| the place a fixed node stands | its position after the reboot, and whether it is a map point; a map point's place is stored with the node's offset from the point, and not moved again ([position](protocol.md#position), the map point) |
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
keeps, which the next boot reads and clears; and, written by the loader,
a count of its passes that ended in a reset, its own or the watchdog's
it waited for, or in a refusal or another pass whose work the mark does
not bound, which spaces its tries and which the next boot reads and
clears too: the time away is then not known but from the clock chip, and
a refusal is known as one. A word that
fails its check is taken as not there.

**The board's clock chip**, a PCF8563 on the I2C bus, counts seconds on
its own crystal. Its supply comes through a diode from the nRF52840's
regulated supply (the board's schematic), so it counts through every
reset of the MCU but a loss of power (measured 2026-12-13,
`docs/carry-all-2026-12-13.md`, "Clocks across the reset"). The node
reads it only to measure the time away across a reboot it closed for
([updates over the mesh](protocol.md#updates-over-the-mesh), the
install); its time of day means nothing to the node.

*An edge.* The chip's seconds register changes once a second, at an
edge. Two reads of the seconds, one right after the other, that show an
old second and then the next place an edge: it lies between the start of
the first and the end of the second, as the chip holds an increment due
during a read until the read ends (PCF8563 datasheet §8.5). A read takes
0.52 ms, so this window is about 1.04 ms. The edge is placed at its
middle, with half the window, `h`, as its error.

*Reading the chip moves it.* Each byte clocked on the chip's bus puts
its count ahead, its advance: 8 to 10 µs a byte on board 9654, so 39 µs
for a read of the seconds, which is four bytes with the addresses
(`docs/clock-reads-2026-12-15.md`); about 17 µs a read on boards 3112
and a89b (`docs/clock-probe-2026-12-13.md`). So the node reads the chip
as little as placing an edge allows, and counts every byte it clocks,
read or written, and the freeing of the bus as one.

| | |
|---|---|
| `B` | 20 µs, the most a byte's advance is taken to be: twice the most measured, 9.9 µs |
| `W` | 4 ms, the most two edges are taken to stray from one straight line between them: twice 1.86 ms, how far the edges of board 9654 lay from the line through them, the bytes' advance taken out, over the second half of 600 searches in 20 minutes (2026-12-15, room temperature) |
| `D` | 100 ppm, how far the chip's rate against the node's clock may change between two stretches of time: both crystals are 32.768 kHz tuning forks, slowing by at most 0.04 ppm/°C² from a turnover of 20 to 30 °C (NX2012SE datasheet, MU01260; the boards' own parts are not named), so from 30 °C to −20 °C one slows by up to 0.04 × 50² = 100 ppm while the other may not |

All three are provisional until boards are measured cold and warm.

*The search.* On the node's clock one edge follows another after
995.4 ms to 1 004.6 ms, the shortest and the longest second: a second,
give or take 600 ppm, and `W`. The 600 ppm are each crystal's 250 ppm
and `D`. The node's is the most the nRF52840 Product Specification lets
the crystal of a BLE stack be (fTOL,LFXO,BLE), as no note on the board
names the part; measured, the boards' crystals ran 75 to 135 ppm fast of
true time at room temperature (2026-12-13 to 15). The chip's datasheet
states no tolerance for its frequency, which is the crystal's and the
load's on it, with ±5 ppm on average between chips (PCF8563 datasheet
§14.1), so the chip's crystal is taken to the node's bound; measured,
board 9654's chip, left alone for 3.7 h, counted 13 208 s as an NTP-kept
host did, to whole seconds, some 100 ppm. On the RC oscillator the
node's clock may stray further, but no edge found on it is kept (*No
reading*, below). A search has two parts. In the first the node reads
the seconds once every step, 23 ms, until they change: at most 45 reads,
the first and one a step until one starts more than the longest second
after it. The edge then lies within a step and a read. In the second
part the node reads nothing until 2 ms before the earliest the next edge
can come, the shortest second after the start of the last read that
showed the old second, less `B` for each byte clocked since; the 2 ms
are room for a wake that comes late. From there it reads back to back
until the seconds change, or a read starts after the latest the edge can
come, the longest second after the end of the first read that showed the
new: with its reads on time, 34.8 ms and 70 reads at most. The step is
the one with the fewest reads: at most about 1 s / step in the first
part and step / 0.52 ms in the second, least at √(1 s × 0.52 ms) =
22.8 ms, rounded up. The boards' searches made 47 to 49 reads on the
mean.

The node then reads Control_status_1 to Years in one transfer, twice,
and takes the edge only if the new second is the old one's next, the two
reads are alike, their seconds are the new second, the voltage-low flag
is clear, and they ended before the next edge could come, as the second
part's start is reckoned. If the edge is refused, or the second part saw no
change, or its first read already showed the new second, the node makes
one more attempt at the next edge, again reading nothing until it is
due. If that fails too, there is no reading. A chip whose seconds never
change, as with its STOP bit set, gives none after the first part. A
read or a wake that other tasks delay widens a window, and with it `h`,
or costs the attempt; it does not misplace the edge.

*The rate.* `k` is the node's seconds per second of the chip. At every
boot the node finds an edge `c0`, at its clock's `t0`. As it closes for
a reboot it starts a search; the edge that search finds is `c1`, at
`t1`, most often before the taking, the moment the node takes what it
keeps. `k = (t1 − t0) / (c1 − c0)` and
`δk = (W + a + h0 + h1) / (c1 − c0)`, rounded up, where `a` is `B` for
each byte clocked from `c0` to `c1`. The count runs from the read that
showed `c0`'s new second to the end of the read that showed `c1`'s: the
read before an edge may straddle it, and its bytes after the edge are
not told from those before, so the read after each edge, as long, is
counted at both its ends. There is no rate without `c0`, with `c1` the
same second, or with `k` more than 2 % from a second, a check that the
edges were read right: left alone, a chip kept its node's second within
0.1 % over hours (`docs/clock-probe-2026-12-13.md`, the correction at
its end). No rate is assumed.

*The time away.* The tables' header ([updates over the
mesh](protocol.md#updates-over-the-mesh), the install) keeps `c1`, `e1`,
the time from the taking to `c1`, negative where `c1` came first, `h1`,
`k` and `δk`. At the next boot the node first programs `c1`'s used mark
in the header, then finds the edge `c2`, at its new clock's `e2`, which
is also this boot's `c0`. With `H = c2 − c1`, the time away, from the
taking to the new clock's start, lies within `m ± e`:

`m = k × H + e1 − e2`, `e = W + a + h1 + h2 + (δk + D) × H`,

the shorter end rounded down, the longer up, to the microsecond. Here
`a` is `B` for each byte from `c1` to `c2`: the 28 that end `c1`'s
search, the read that showed `c1`, 4 bytes, and the registers read
twice, 12 bytes each; none from then to the reset; and every byte of the
new boot up to the end of the read that showed `c2`. What the bus's
lines do as the board's switched supply falls and rises around the reset
is not counted, and not measured.

After a reboot under the running watchdog, the node's clock runs on its
RC oscillator until the crystal has started, about 0.25 s and at most
1 s, at up to ±2 % (nRF52840 Product Specification, LFRC, fTOL,LFRC), so
`e2` errs by up to 2 % of that time, 5 ms typically and 20 ms at most,
which is added to `e`.

An install, away about a minute after an image that ran ten minutes,
has `e` about 17 ms, at most about 37 ms with the RC oscillator: `W`,
4 ms; `a` for some 240 bytes, 4.8 ms; the half-windows, 1 ms; and
`(δk + D) × H`, 7 ms. Of the slots' allowance, 125 ms ([updates over the
mesh](protocol.md#updates-over-the-mesh), the install), the first three
take about 10 ms, leaving 115 ms for `(δk + D) × H`: the slots stop
being kept after about 19 minutes away after a long run, `δk` near 0,
and 16 after a ten-minute run, `δk` 9.5 ms over 600 s, 16 ppm; with the
RC oscillator's 20 ms, after 15 and 13 minutes.

*No reading.* There is none, and the time away is bounded or not known
as if there were no chip ([updates over the
mesh](protocol.md#updates-over-the-mesh), the install), when:

- the boot follows a power-on or a brown-out: the chip's supply, the
  nRF52840's less a diode's drop, may have fallen below the 1.0 V its
  oscillator needs (PCF8563 datasheet, Table 29) without setting its
  voltage-low flag, which trips between 0.9 V and 1.0 V;
- the chip does not answer, shows no edge where a search looks, has its
  voltage-low flag set (PCF8563 datasheet §8.4.1.1) at a read of its
  registers, or fails the edge's checks at both attempts;
- a register holds what is not a time, a digit over 9 once the bits the
  datasheet leaves unused are masked, or a year past 2099;
- the header holds no rate, `c1` is marked used already, or `c2` is
  before `c1`;
- the node's clock ran on its RC oscillator on either side.

Otherwise it is a reading, whatever the reset between, the reset
button's included, and whatever its error.

*Where it runs.* The searches run in a task of their own. A boot whose
tables' header holds an unused `c1`, and whose reset kept the chip's
supply, waits for the reading before the core's first event: about a
second and a half on average from the tables' read, and at most 3.03 s
and what other tasks hold between the bus's bytes:

| | |
|---|---|
| the bus freed, the registers read, CLKOUT written | 0.1 ms, 1.6 ms, 0.4 ms |
| the first attempt, the longest attempt | 2 021.3 ms: 44 steps and a read; the longest second; two reads; the registers read twice, 3.1 ms |
| the second attempt | 1 008.8 ms: the longest second; two reads; the registers read twice |

A relay that kept its slots sends no heartbeat in a slot that falls
within the wait; its next is a whole interval on ([updates over the
mesh](protocol.md#updates-over-the-mesh), the install). A chip whose
time had to be written, the voltage-low flag or STOP set, gives no
reading, and the boot does not wait for its edge. The kept state, the
tables, the messages and a relay's slots, then goes back once, with the
time away measured to one instant. Every other boot finds `c0` beside
the radio's work. The search for `c1` begins at the close, by a phone's
ask or an install's, beside it. One search runs at a time: a close asked
again while one runs takes its edge; a node that closes, opens again and
closes again searches twice, and the bytes from `c0` count both. The
reset waits for a running search at most the longest attempt after the
taking; past it the node keeps no reading.

*What it costs.* The bus is driven in software, and a read yields
between bytes (roadmap D218); between reads the search sleeps. A search
reads for some 30 ms in all, at 3 to 6 mA, at each boot and each close:
under 0.1 µAh each. Freeing the bus takes nine clocks, yielding
after each, which holds the processor at most 50 µs at a time; every
other step of the bus at most a byte, about 90 µs.

*The chip's own state.* A boot that finds the voltage-low flag or the
STOP bit set writes, in one transfer from Control_status_1, both control
registers cleared and the time 2000-01-01 00:00:00, which clears both and
starts the count (PCF8563 datasheet §8.4.1.1), and takes `c0` after the
write; every boot writes CLKOUT_control off. The bus's pull-ups are on
the board's switched supply, so the chip is read only after that supply
has been up 10 ms; the node raises it at boot before its first read. A
driver starting its bus first frees it: it clocks SCL nine times and
sends a stop, which releases both lines whatever SCL does.

A reboot the node asks for, into a new image gathered over the mesh or
staged by a phone, or into the image it runs at a phone's ask, keeps
more, in the external flash: what the node holds, a page for each
message or notice, pages of layout 2, as a page marks its message's
notify bit, or its notice's kind,
and its tables, the records' notices among
them, with each paired phone's tag and its give-back not yet read,
a relay's slots, and the clock chip's reading
as it took them with its rate, behind a header of layout 6, as a
pairing's tag now lies from 3 to 191 and a give-back's why is busy or
no neighbour ([sending](phone-link.md#sending), Given back)
([updates over the mesh](protocol.md#updates-over-the-mesh), the install). Any
other reset, by the watchdog, a fault, the reset button or the power,
comes unannounced and keeps only the store above, the mailbox and the
words in the RAM; and, if it comes after such a reboot and before the
node has seen its core take the application's own message offered
again, that message, which its page holds alone from the boot on. The
pages are erased once nothing is left to put back, so no reset puts
back what was sent or placed since.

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
