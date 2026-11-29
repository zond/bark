# bark: the node's own business

What a node does that no other device depends on: a node that did these differently
would still talk to every node and phone. The specification is `protocol.md`, the
radio, and `phone-link.md`, the phone; this file builds on both. It states what the
firmware does, with each number's source; the reasons are in `roadmap.md` by
D-number.

## Screen and buttons

A node has a 200 × 200 e-paper screen, a user button and a reset button
(`bark-fw/src/board.rs`; drawing: `bark-fw/README.md`, Display). The
protocol needs this of them:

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
| carried flag | kept; still since the boot |
| how long a relay has stood still | in whole hours, up to 48, past which its GPS changes no more; it counts on from there ([position](protocol.md#position)) |
| a fixed sleepy node's anchor, ID and position | taken at once ([relay choice](protocol.md#relay-choice)) |
| whether it is a relay | a fixed relay that boots on battery relays on, its grace counted from the boot ([sleepy nodes](protocol.md#sleepy-nodes)) |
| its battery readings' scale | from its last calibration ([sleepy nodes](protocol.md#sleepy-nodes)) |
| the drains it learned on battery | a relay's and a sleepy node's, each in steps of 2.2 % of its first, up to 16 times it either way ([sleepy nodes](protocol.md#sleepy-nodes)); one write a sample at most |
| record | 32 bytes with a checksum, appended to one of two 4 KiB pages of flash of 128 slots (`bark-fw/logic/src/store.rs`) |

Not kept: any other timer; a carried node's place; a carried sleepy node's
anchor; the noise floor.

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
