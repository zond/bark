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
([neighbour table](protocol.md#neighbour-table)), but of one sent on
another channel, which the filter weakens ([heartbeat](protocol.md#heartbeat)), and searches when the sum passes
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
for and before it is sent ([duty cycle cap](protocol.md#duty-cycle-cap)), and, written last before
a reset the node asks for, a mark and the time since it took what it
keeps, which the next boot reads and clears. A word that fails its check
is taken as not there.

A reboot the node asks for, into a new image gathered over the mesh or
staged by a phone, or into the image it runs at a phone's ask, keeps
more, in the external flash: what the node holds, a page for each
message, and its tables, with each paired phone's tag and its give-back
not yet read, behind a header of layout 2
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
