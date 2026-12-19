# bark protocol: Civilian 433 MHz Mesh

**Status:** live specification. It states rules, wire formats and numbers,
each number with its source. It gives no reasons: decisions and their
reasons are in `roadmap.md` by D-number; the text with its reasons as it
stood before 2026-11-21 is `spec-reasons-2026-11-21.md`, and what an
earlier cut removed is `spec-reasons-2026-11-11.md`.
[Open items](#open-items) lists what is undecided or unmeasured. Where
code and this text disagree, one is wrong and the fix is a commit to both.

This file is the radio: what two nodes must agree on. What a node and a phone
must agree on, the payload and the mailbox are `phone-link.md`; what a host
sees on a node's USB port is `usb.md`; what a node does that no other device
depends on is `node.md`.

A mesh of radio nodes, licence-free in the EU and Ukraine, that carries
messages between phone apps across a city without other infrastructure.
Not designed against deliberate jamming.

## Summary

| Item | Decision |
|---|---|
| Hardware | LILYGO T-Echo, 433 MHz build; one firmware for every node ([hardware](#hardware)) |
| Band | 433.050–434.790 MHz, 10 mW ERP, ≤10 % duty cycle per node ([regulatory limits](#regulatory-limits)) |
| Modulation | LoRa SF5, 125 kHz, coding rate 4/5, fixed network-wide ([physical layer](#physical-layer)) |
| Channels | 13 × 125 kHz; each node chooses its **home channel**, the one it listens on, by measuring how busy each is; no fixed plan, no time sync ([home channel selection](#home-channel-selection)) |
| Medium access | Listen on the home channel except to transmit; ACKs go at once on the sender's home channel; everything else listens before talking; no shared time slots |
| Heartbeat | A broadcast of ID, position and home channel in 13 bytes or a few more, on each channel in turn ([heartbeat](#heartbeat)) |
| Neighbour discovery | A node hears every relay in range on its own home channel once a rotation of their heartbeats, and within 4 s when it asks by a burst of heartbeats, which they answer ([heartbeat](#heartbeat)) |
| Routing | To the neighbour closest to the destination position, around gaps by depth-first search, every hop acknowledged; overload makes messages wait and never drops them ([forwarding](#forwarding)) |
| Addressing | A position and a 6-byte node ID; no registration, no network-wide tables ([addresses](#addresses)) |
| Nodes | One kind, with two measured flags, sleepy and carried ([nodes](#nodes)) |
| Phones | Bluetooth LE GATT link to a node; the app encrypts end to end ([phone link](phone-link.md#phone-link)) |
| Position | GPS unless a fix fails the checks or a map point is set; WGS-84 in 7 bytes ([position](#position)) |
| Time | No network time; every timer is local ([position](#position)) |
| Updates | Firmware images spread relay to relay as coded pieces, at a pace that leaves the channels to texts ([updates over the mesh](#updates-over-the-mesh)) |

## Hardware

**LILYGO T-Echo, 433 MHz build.** nRF52840, SX1262, Quectel L76K GNSS,
1.54" e-ink, BLE 5.0, a Li-ion cell labelled 850 mAh, USB-C charging, UF2
bootloader.

Rooftop relays, same chipset and firmware: **RAK WisBlock** RAK4631 EU433
(PN 111000) + RAK19003/19007 base + RAK12500 GPS in a solar enclosure, or
the **RAK WisMesh Repeater Mini V2** if a 433 MHz build exists (O12).

## Nodes

One protocol and firmware for every node. A node's role follows two flags
it measures of itself, independently, and publishes in its heartbeat
([packet formats](#packet-formats); roadmap D70–D72).

- **Sleepy**: on battery, unless it is a fixed relay whose battery is not
  low ([sleepy nodes](#sleepy-nodes)). On external power: not sleepy.
- **Carried**: its GPS says it moves ([position](#position)). A carried
  relay is otherwise as any relay.

A node with neither flag **holds mail**: only such a node holds messages
for sleepy nodes, owns a destination by its position ([owner](#owner)),
or is an anchor ([relay choice](#relay-choice)). A relay about to turn
sleepy, whose heartbeats tell it leaving ([packet formats](#packet-formats)),
still holds mail to its neighbours, though it takes no more
([sleepy nodes](#sleepy-nodes); roadmap D284). A node that holds no mail
owns only what is addressed to its ID.

**A forced role.** Holding the button
([screen and buttons](node.md#screen-and-buttons)) flips the role: a relay turns
sleepy, leaving as at its low battery ([sleepy nodes](#sleepy-nodes)); a
sleepy node turns relay at once, and so does a relay still leaving to turn
sleepy, whatever began its leave; each hold flips again. The forced role
overrides the carried flag and the battery's high level until
external power next changes; then the rules above decide again, at once.

A leaving node the button turns relay keeps what it has not handed on and
relays it on; its heartbeats tell it a relay from then (roadmap
D252). One still in its first rotation is then a relay in its first
rotation, which ends a rotation after its boot (roadmap D246).
A forced relay on battery turns sleepy at its low battery level, which
ends the force; on battery at that level a flip to relay is not taken. A
reboot forgets the force. The heartbeat tells the role as it is
(roadmap D160).

Terms. Each names a state, not a kind of node.

| term | meaning |
|---|---|
| **relay** | a node that is not sleepy, carried or not: listens all the time, heartbeats on every channel, forwards |
| **fixed** | not carried |
| **anchor** | the fixed relay a sleepy node chooses ([relay choice](#relay-choice)); its position, once the sleepy node knows it, the sleepy node's address ([addresses](#addresses)), its home channel the sleepy node's |
| **anchorless** | a heartbeat's role: its sender is a sleepy node with no anchor ([packet formats](#packet-formats)) |
| **anchorless mode** | how a sleepy node works once it has found no fixed relay ([sleepy nodes alone](#sleepy-nodes-alone)) |
| **burst** | 13 heartbeats in a quarter second, one on each channel, which the relays in reach answer within 4 s ([heartbeat](#heartbeat)) |
| **beat** | a sleepy node's heartbeat ([beats](#beats)) |
| **window** | the seconds after a beat, or after a message a sleepy node takes, in which it listens ([delivery](#delivery)) |
| **holder** | a relay that holds a message for a sleepy node and hears its beat; most often its anchor |
| **long preamble** | a preamble that reaches a node receiving duty-cycled at any time ([duty-cycled receive and the long preamble](#duty-cycled-receive-and-the-long-preamble)) |
| **dark** | a sleepy node out of reach for minutes |
| **delivery TTL** | 600 s: the longest an owner keeps a message it queued for a node ([delivery queue](#delivery-queue)), and how long a relay keeps a sleepy node it has stopped hearing ([heard table](#heard-table)) |

## Regulatory limits

| | EU (ERC/REC 70-03, Annex 1, band g1; "f1" in editions before 2026) | Ukraine (NCEC decision 81 of 12.02.2025, row РІ 50-3-1, as amended by decision 212 of 06.05.2026) |
|---|---|---|
| Frequency | 433.050–434.790 MHz | 433.04–434.79 MHz |
| Power | 10 mW ERP | 10 mW ERP |
| Duty cycle | ≤10% | <10% |
| Channel spacing | no requirement | no requirement |
| Listen-before-talk | not required | not required |
| Modulation | any | any |

Kept by:

- an airtime token bucket per node that holds every hour within 10%
  ([duty cycle cap](#duty-cycle-cap));
- +10 dBm at the connector; with the stock antenna (≈0 dBd) at most
  +10 dBm ERP.

## Physical layer

RSSI: the received power the radio reports. CAD (channel activity
detection): the radio's check for a LoRa preamble; it works below the
noise floor.

| Parameter | Value | Source |
|---|---|---|
| Modulation | LoRa | SX1262 |
| Spreading factor | 5, network-wide, a compile-time constant | SX126x only |
| Bandwidth | 125 kHz | |
| Coding rate | 4/5 | |
| Raw bit rate | 15.6 kbps | |
| Symbol time | 0.256 ms | 2⁵ / 125 kHz |
| Preamble | 12 symbols (3.1 ms) + 6.25 symbols of sync; long, 927 symbols (237.3 ms), only to and from a node that receives duty-cycled | 12: SX1262 minimum at SF5 (datasheet §6.1.4); long: below |
| Airtime | an n-byte packet: its preamble, 14.25 symbols of sync and header, and 5 symbols for each 20 bits, or part of 20, of 8n + 16 | datasheet §6.1.4; `time_on_air` in `radio.rs` |
| 255-byte packet | 138.6 ms | |
| Sensitivity | ≈−120 dBm | |
| Noise floor (125 kHz, noise figure ≈5 dB) | ≈−118 dBm | RSSI cannot see a signal below it; CAD can |
| Sync word | 0x12 (private), written 0x1424 to the SX126x; a test build that must not join nodes in range uses another (the bench build: 0x21) | |
| CRC | on (LoRa hardware CRC) | |
| Maximum packet | 255 bytes | SX126x |
| Range, relay↔handheld, street | ≈750 m | |
| Range, relay↔handheld, indoors | ≈300 m | |
| Range, rooftop↔rooftop | several km; **hearing radius** ≈3 km | [capacity and sizing](#capacity-and-sizing) |

### Duty-cycled receive and the long preamble

Every frame has the shortest preamble except those for a node that may be
receiving duty-cycled: a sleepy node outside its windows
([sleepy nodes](#sleepy-nodes)), and in anchorless mode at any time
([sleepy nodes alone](#sleepy-nodes-alone)). The long preamble goes only
on:

- DATA, notices ([notices](#notices)) and status frames ([neighbour status](#neighbour-status)) to a
  sleepy neighbour, with an anchor or in anchorless mode, but a delivery
  to a node in its window ([delivery](#delivery));
- the beats of a node in anchorless mode, but a burst's, and a relay's
  answers to them;
- a sleepy node's beats to its neighbours in anchorless mode;
- a return that a node in anchorless mode sends to a parent no longer in
  its table ([return to parent](#return-to-parent)).

The SX1262 receives duty-cycled itself (datasheet §13.1.7,
SetRxDutyCycle): receive for `rx`, about 1 ms to save and restore state,
sleep for `sleep`, start the TCXO, receive again; cycle
`C = rx + sleep + wake`. The TCXO start delay is probed at boot (roadmap
D88); the cycle is derived for `wake` = 1.5 ms: the 1 ms and the least
delay the probe lands on, 0.5 ms (roadmap D92). Every node keeps the same
**gap** between windows, `sleep + wake`: a node whose delay exceeds 0.5 ms
takes the excess off its sleep and adds half of it to its window
(`bark-proto/src/sniff.rs`, `periods`).

| Quantity | Value | Derivation |
|---|---|---|
| lock time `D` | 4 symbols, ≈1 ms | preamble a window must hold for the modem to lock; to be measured (roadmap Phase 2, bring-up step 1) |
| Window `rx` | 3.75 ms (240 steps of 15.625 µs) | `rx ≥ (wake + 2D + header) / 2` plus half a symbol, header = 14.25 symbols, from datasheet §13.1.7: Tpreamble + Theader ≤ 2 × rxPeriod + sleepPeriod |
| Sleep | 233.6 ms (14 952 steps) | cycle of least current, below |
| Gap | 235.1 ms | sleep + wake |
| Cycle `C` | 238.9 ms | |
| Long preamble | 927 symbols, 237.3 ms | ≥ gap + 2D |
| Mean current receiving duty-cycled | 0.129 mA | sleep at 1.2 µA (datasheet Table 3-5) |
| Heartbeat with the long preamble | 248.6 ms | |
| 255-byte frame with the long preamble | 372.8 ms | |

Cycle: `C = √(I_rx (rx + wake) P / I_tx)` with `I_rx` = 5.8 mA, `I_tx` =
32 mA (datasheet Table 3-6, 434 MHz) and beat period `P` = 60 s gives
238.9 ms. No node beats every 60 s: a node with an anchor beats every 150 to
300 s ([beats](#beats)), and one in anchorless mode every 23.1 to 46.2 s,
34.6 s in the mean ([sleepy nodes alone](#sleepy-nodes-alone)), at which this
cycle costs 4 % more than the least (open item O26).

## Channel plan

Thirteen channels of 125 kHz, 57.5 kHz of guard at each band edge:

```
f_k = 433.170 MHz + k × 0.125 MHz,   k = 0..12
      433.170, 433.295, 433.420, 433.545, 433.670, 433.795, 433.920,
      434.045, 434.170, 434.295, 434.420, 434.545, 434.670 MHz
```

Whether 125 kHz spacing is enough: open item O5.

## Home channel selection

Every node has one **home channel**: it listens there whenever it is not
transmitting, and all traffic to it is sent there.

### Busy estimate

Per channel a node keeps `busy[c]`, an exponential moving average of a 0/1
busy reading. Foreign transmitters count as peers.

| | |
|---|---|
| reading | 1 if RSSI > the floor of all channels + 6 dB, else 0; 0 while the node has no reading of any channel (roadmap D260) |
| a reading of another channel | taken four symbol periods, 1.02 ms, after the receiver starts on it |
| a reading of the home channel | taken four symbol periods after the receiver last started there and kept until asked for, for one reading and at most 13 s; with none, the receiver is started again for it (roadmap D225) |
| sweep | one channel a second, channels in turn: each channel every 13 s |
| window | α = 1/138 per sample: 30 minutes at one sample per channel every 13 s |
| a channel's noise floor | the median of that channel's readings in 1 dB bins, each reading's weight halved every noise half-life; with no readings, the floor of all channels; −118 dBm before the first reading (O11) |
| noise half-life | 900 s, three beat periods ([beats](#beats)), the same for every node |
| the floor of all channels | the 10th percentile of every channel's readings together, weighted the same way |
| the node's noise floor | where no channel is named: its home channel's |
| listen-before-talk | busy if RSSI > the checked channel's floor + 6 dB (roadmap D216); on a channel with no reading of its own, busy only if the detection saw a preamble ([heartbeat](#heartbeat); roadmap D260) |
| noise floor of a node that does not sweep | its home channel's; each of its heartbeats' checks that saw no preamble gives a reading of the channel checked (roadmap D212) |
| a channel no longer read | empty within 16 half-lives (two-byte bins); then the floor of all channels, and a check of it is again one of a channel with no reading of its own |

A reading of another channel takes 1.9 ms off the home channel (roadmap
D88): retune 0.39 ms, four symbol periods 1.02 ms, read 0.05 ms, retune
home 0.39 ms.

A reading is taken only when the modem reports no preamble detected and no
packet in progress. A home reading is judged by when it is given, the
radio receiving meanwhile (`core-interface.md`, Radio, rules 7 and 8): it
is set aside if DATA addressed to the node, the ACK of one of its own
hand-overs, a piece of the image it gathers or seeks
([updates over the mesh](#updates-over-the-mesh)), or its own
transmission was on the air then. Every other counts as on any channel, a
packet for the node that fails its CRC among them (roadmap D24, D55).

### Channel at boot

A node takes part from switch-on; back from a reboot it closed for
([updates over the mesh](#updates-over-the-mesh), the install), on a
board whose clock chip measures the time away, from that chip's reading,
about a second and a half after its tables are read and at most 3.03 s
([implementation notes](node.md#implementation-notes)). Its **first rotation** is a worst-case
rotation of heartbeats ([heartbeat](#heartbeat)), 195 s; a sleepy node's
is two, 390 s (roadmap D51, D73).

| | |
|---|---|
| home at boot | the stored one ([implementation notes](node.md#implementation-notes)), else a random channel; a config override fixes it for bench work |
| from boot | it sweeps, takes and forwards traffic, and a relay heartbeats ([heartbeat](#heartbeat)) |
| end of the first rotation, without a stored home | move to `argmin busy[c]` unless home is within 0.01 of it; channels within 0.01 of the lowest tie, and the choice among them is random |
| a sleepy node | listens: its first rotation ends when it takes an anchor ([relay choice](#relay-choice)); with none by the end of two rotations it is in anchorless mode ([sleepy nodes alone](#sleepy-nodes-alone)) |

### Channel moves

Past its first rotation ([channel at boot](#channel-at-boot)), a relay
moves only when `busy[home] − min_c busy[c] > 0.05` continuously for 10
minutes; then it waits a random 0–5 minutes, checks again, and moves to
the quietest channel, ties broken as at boot.

Having retuned, the relay sends a heartbeat on every channel: one on each
in turn from the old one, ordinary preamble, without an update's section,
each by the heartbeat's procedure ([heartbeat](#heartbeat)) as soon as the
one before has gone or been skipped and the bucket keeps the reply reserve
after it ([duty cycle cap](#duty-cycle-cap)); 13 deaf times with their
timing, 273 ms, on a
clear band; on a busy one up to 5.5 s, 13 times two backoffs, three
checks and the heartbeat, and 2.1 s more where the bucket must fill for
them. Until the last has gone no hand-over and no piece of an image goes
([updates over the mesh](#updates-over-the-mesh)); a heartbeat whose slot
comes, and a burst's, go before the rest. A sleepy node whose window
passes meanwhile gets what is held for it after its next beat, as with a
burst.

A neighbour that misses them sends to the old channel until it next hears
the relay ([neighbour table](#neighbour-table)), as a rule at the relay's
next slot on that neighbour's channel, within a rotation (roadmap D267).

Its sleepy nodes follow:

- One in a window ([delivery](#delivery)) hears the heartbeat on the old
  channel and follows
  at once; the moving relay takes the sleepy nodes its heard table has on
  the old channel to listen on the new one ([heard table](#heard-table)).
- One asleep and anchored to it follows at the next heartbeat it wakes for
  ([relay choice](#relay-choice)) and beats on the new channel soon after
  ([beats](#beats), roadmap D53).

## Position

A node's position is its GPS fix, unless the app sets a map point, which
wins.

**A node's place.** A node has a place when it was built with one, has one
stored as a fixed node ([implementation notes](node.md#implementation-notes)), or
has a map point. A carried node stores none (roadmap D133). A node with no
place:

- takes its first accepted fix as its place at once, without the carried
  rule below: fixed there, or carried there if it is stored as carried,
  and then it stores no place until it is fixed again (below); its driver
  checks that fix against no neighbour;
- has **no position to send**, and sends no heartbeat, which carries a
  short position ([positions on the wire](#positions-on-the-wire)),
  unless it is a sleepy node with an anchor, whose heartbeats, a burst's
  too, carry the anchor's short position ([beats](#beats));
- is not carried, as it has measured nothing, and its heartbeats say so.

A node **knows no position** while it has no place and knows the position
of no anchor, its own or one it had: neither read near a position it knew
nor told by the anchor ([beats](#beats)). It then reads none of the short
positions it hears ([positions on the wire](#positions-on-the-wire)).

**The map point.** The app sets and clears it ([settings](phone-link.md#settings)).
The node stands a little off the point it is given: by an offset of up
to 8 counts on each axis ([positions on the wire](#positions-on-the-wire)),
drawn uniformly from its ID, so its own and the same at every setting.
Two nodes given one point, as by one phone in one spot, would otherwise
hold one position and each own whatever is addressed to it
([owner](#owner)), mail for a sleepy node that hears only one of them
among it; with the offset they share one with probability
1/17² ≈ 0.35 %. 8 counts is the most within what a point is worth at
best, a phone's location under an open sky, within 4.9 m 95 % of the
time ([sources](#sources)): the node stands at most 4.8 m north or south
of the point and 4.8 m × cos(latitude) east or west, inside the point's
own error. That place is its position, which it sends, stores and tells
the phone. A fix is not moved: two fixes differ by their own noise
(roadmap D317).

While set: the node takes no fix, a relay's GPS
rests ([a relay's GPS](node.md#a-relays-gps)), a sleepy node starts no search ([beats](#beats)); a
search under way when it is set runs on, and the fix it finds is not
taken. Cleared:
the node stays where it is, and its next accepted fix is its place
(roadmap D84). A relay that sets one heartbeats at once, and a sleepy
node does if that changes its carried flag
([heartbeat](#heartbeat), A heartbeat at a change); otherwise its neighbours learn that the
map point is set or cleared with its next heartbeat they hear: on a clear
band a relay's within a worst-case rotation, 195 s, and a sleepy node's
within a beat period, 300 s ([beats](#beats)), later where a busy channel
or the bucket holds a heartbeat back (roadmap D282).

**Checks.** A fix is dropped when:

- it is farther than the hearing radius, 3 km
  ([physical layer](#physical-layer)), from every relay that holds mail
  ([nodes](#nodes)) in the node's neighbour table and not expired
  ([neighbour table](#neighbour-table)); a node that knows none takes it;
- the mean carrier-to-noise density (C/N0) of the satellites used in it is
  under 22 dB-Hz (provisional: O18, roadmap D234).

With no fix the node keeps its position. No bound applies to the distance
from the last fix (roadmap D63, D74).

**Allowance and carried radius.** Allowance: 50 m, how near a destination
a relay must stand to own it ([owner](#owner)), and the unit of the
carried radius and of the time to turn carried (below). It is no bound on
a still node's fixes: a still board's lay up to 218 m apart. Carried
radius: 250 m, the fewest whole allowances beyond that, five (roadmap
D136).

**Fixed and carried.** Every node measures from its fixes whether it moves,
except a sleepy node with an anchor ([beats](#beats)). A node keeps its
place until an accepted fix lies beyond the carried radius of it (roadmap
D219). Which fixes become its position:

| node | takes |
|---|---|
| carried | each fix |
| sleepy, fixed, no anchor | each far fix; stands at its place again at a fix that is not far |
| relay, fixed | none: it keeps its place (roadmap D63) |
| sleepy with an anchor | none; with no place and its anchor not heard, its first, its place ([position](#position), A node's place). Its position is its anchor's, and it measures no motion: its carried flag stays as it was when it took the anchor or, stored as carried, as that first fix made it ([beats](#beats)) |

| | |
|---|---|
| the place it stands | its first accepted fix, unless it was stored as carried ([position](#position), A node's place), the place its map point gives it (the map point), or the place it took when last made fixed |
| far fix | an accepted fix more than the carried radius from that place |
| carried | after 72 s of far fixes with none near between, less the time without fixes (below) (72 s: 2 × 50 m at 1.4 m/s). A sleepy node without an anchor, which fixes once a delivery TTL ([beats](#beats)): two far fixes at least 72 s apart |
| time without fixes | when the running GPS stops giving fixes that pass the checks, the driver says so, and the time from the last fix to the next does not count towards the 72 s. Everything else counts straight through: the time between searches, a sleepy node's and a resting relay's, and the four hours below |
| fixed again | after four hours of fixes within the carried radius of one place: it takes the place it stood as a fixed node if its fix then lies within the carried radius of it, else that fix. That place is kept in RAM only: a node booted carried has none (roadmap D70) |
| map point | fixed at once; cleared, the next accepted fix is the place |
| turning relay | at each turn from sleepy to relay, plugged in, its battery high again or by the button ([sleepy nodes](#sleepy-nodes)): a carried node is a carried relay until it has stayed four hours (roadmap D72); a fixed one stands at its position, and takes its first accepted fix within a search's limit, 60 s ([beats](#beats)), as its place if that fix is far (roadmap D85, D219) |

When a relay's GPS runs and when it rests: [a relay's GPS](node.md#a-relays-gps).

**Time.** No network time: every timer is local and monotonic. A node
keeps the time of day for its display and the phone: UTC from a fix the
checks above did not drop, whether or not the fix becomes its position,
since a fix not trusted for where the node is is not trusted for when;
or from the phone while it has none ([settings](phone-link.md#settings)).
It carries the time on by its own clock while its error can be under a
minute: up to a second as the time is read, a fix's counted from when
its sentences arrived however much later the fix passes the checks, plus
the clock's drift since: 59 s at ±250 ppm, 2.7 days, on the 32.768 kHz
crystal; 59 s at ±500 ppm, 1.4 days, on the calibrated RC oscillator a
board runs on when its crystal does not start. It keeps the phone's UTC
offset too (roadmap D129, D130, D301). Past that it shows no time.

## Heartbeat

A node heartbeats, but for one that has no position to send
([position](#position)). This section is a relay's where it does not say
otherwise; a sleepy node's heartbeats are rarer ([beats](#beats),
[sleepy nodes alone](#sleepy-nodes-alone)).

A heartbeat ([packet formats](#packet-formats)): the packet's kind, the
node's role and home channel, the formats it speaks, its flags with
the low three bits of the channel it is sent on, its ID
([node identity](#node-identity)), its short position
([positions on the wire](#positions-on-the-wire)). 13 bytes, 14.4 ms;
with an update's section 26 bytes, 22.08 ms
([updates over the mesh](#updates-over-the-mesh)). A relay's heartbeat
may end in two bytes of timing (slots, below): 1.28 ms more on 13 bytes,
one more block of five symbols, and nothing on 26
([physical layer](#physical-layer)).

| | |
|---|---|
| interval | fixed per node, from the last byte b of its ID: T = 5 s + 10 s × b / 256, mean 10 s (roadmap D47, D230) |
| first slot | set before the node sends: at boot, a random time within T after it (roadmap D73), or its first position to send if that comes later ([position](#position)); for a relay back from a reboot it closed for, with the time away measured within the slots' allowance, its next slot on the schedule it had, never early ([updates over the mesh](#updates-over-the-mesh), the install); at a turn to relay, the next of the slots it has told since its boot, as its hearers keep them, or with none a random time within T after it |
| channel | `k ← (k + 1) mod 13` every slot, whether the heartbeat went or not, from a random start, or, with its slots kept, the channel its old rotation reaches at that slot |
| **rotation** | 13 heartbeats: ≈130 s, at most 13 × 15 s = 195 s |
| lateness | none early; at most 872.8 ms after it is due: the longest three checks of the procedure below take, two backoffs of 200 ms, after an attempt of the node's own under way at the slot, a full frame with the long preamble, 372.8 ms, and the ACK timeout, 100 ms. A check held for a reception in progress waits at most that frame. Hearers wait this long for a slot heartbeat, which checks on until it could no longer start within it (slots, below) |
| deaf time | 19.5 ms per heartbeat, 21 ms with its timing: the listen-before-talk and the transmission below, rounded up to the half millisecond |
| clocks | each node's within ±100 ppm of a rate all share: two part by up to 200 ppm (roadmap D230) |

**Procedure.** Retune to channel k; listen-before-talk, and after a busy
check check again a random 0–200 ms later: up to three checks, but a
relay's slot heartbeat checks on until it could no longer start within
the lateness (slots, below); if the last check is busy, skip; else send;
retune home.

| | |
|---|---|
| listen-before-talk | one channel activity detection with the channel's RSSI read four symbol periods into it ([busy estimate](#busy-estimate)): busy if the detection saw a preamble or the reading was above the channel's threshold. 3.1 ms from listening to listening, 2.18 ms of it the detection's 8 symbols and half a symbol of processing. The driver checks at boot that the reading taken during detection agrees, within 12 dB, with one taken in receive on the home channel, and reads after the detection if they do not agree; either reading is used as read (roadmap D88, D270) |
| transmission | its airtime and 2 ms, from listening to listening: the turn to transmit, 1.6 ms, and the return to listening, 0.4 ms (roadmap D88) |

**Slots.** A relay's slots fall every T from its first, the channel moving
on at each (the table above); a slot on channel c at time t puts one on c
at every t + n × 13 × T, n any whole number, before the first as after.
Each slot has at most one heartbeat, its **slot heartbeat**, sent by the
procedure above from the slot's time. It is skipped, and not sent later,
once it cannot start within the lateness after its slot: for a busy
channel, a reception its last check waited out, the bucket, another
heartbeat, a burst's among them, whose own busy checks can hold it past
the lateness, or the relay's own sends. Another heartbeat due goes
between its checks; when its next check and a burst's heartbeat are due
together, the check goes first (roadmap D291).

Every heartbeat of a relay tells where its slots are, by its
**timing** ([packet formats](#packet-formats)):

| | |
|---|---|
| the timing | the time from the sender's latest slot on the heartbeat's channel to the heartbeat's start, in units of 12 ms, rounded down; a time from 0 to 13 × T. Its two bytes reach 65 535 units, 786 s, past the longest rotation, 195 s; a hearer takes any value, as a slot puts one on its channel every rotation before it |
| the unit | 12 ms: longer than a slot heartbeat on a clear channel takes to start (below), so that one on time carries none |
| the start | when the frame would have begun with an ordinary preamble: its end less the airtime it has with one, so that a hearer need not know its preamble |
| a slot heartbeat **on time** | one that starts less than 12 ms after its slot: it carries no timing, and no other heartbeat of a relay goes without. On a clear channel it starts 4.7 ms after its slot by these figures: the listen-before-talk, 3.1 ms, and the turn to transmit, 1.6 ms (roadmap D88) |
| a slot heartbeat late | carries its lateness |
| another heartbeat (an answer, one at a change or at a channel move, one of its burst) | carries its timing, 0 written out. One with the ordinary preamble, not a burst's, that starts on a channel from that channel's slot to the lateness after it, before the slot heartbeat has gone or been skipped, is the slot heartbeat, the only one of that slot: it carries what the slot heartbeat would, and is the answer too |

A sleepy node has no slots, and its heartbeats carry no timing, its
burst's among them. A heartbeat of a relay before its first slot goes when
it is due, its timing reckoned back from that slot: the first slot is at
most T after the relay could first send, so the slot a timing names has a
next on its channel at or after the first, which is kept. A node
with no position to send
([position](#position)) gives up a heartbeat that answers another
(answers, below) when it falls due.

A neighbour times a relay's slots by the last of its heartbeats heard
that tell it a relay or leaving: started at time t on channel c with timing d, or
with none, d = 0, its slot on c was at t − d × 12 ms or up to a unit
before; the next is on c + j, j × T later, and on c again 13 × T later.

A radio may decode a frame sent on a channel nearby as if sent on its
own, weaker by its filter's rejection. Every
heartbeat, a sleepy node's beat among them, carries the low three bits of
the channel it is sent on, and one heard on a channel whose low three
bits differ was not sent for this channel and is rejected whole
([packet formats](#packet-formats); roadmap D298). Channels one to seven apart differ in those bits. Eight apart they
do not, channels 0 to 4 against 8 to 12, and there the filter is the
only guard. A DATA or an ACK
carries no channel and is not so told apart: one taken from a channel
nearby counts as heard, its reading low by the rejection ([neighbour
table](#neighbour-table)).

**A radio that reads every channel busy.** A slot heartbeat (above) skipped for a
busy channel on every channel, with no check found clear and followed by
its transmission between: the driver resets the radio, measures its
oscillator's start and checks the reading above again, and logs it. A receiver
that reads every channel busy is so reset 13 slots after its fault,
13 × T and the lateness, at most 195.9 s, where each of them is skipped
for a busy channel. A skip for any other cause does not count, nor ends
the run: a slot heartbeat held past its lateness by an answer, a change
or the relay's own sends puts the reset off until its channel comes
round again, 13 slots later, and the reset still comes. Not applied to a sleepy node
(roadmap D192, D291).

**A heartbeat due and not heard.** A relay expects each neighbour's
heartbeat on its own channel once a rotation, in a window: from the slot,
less the unit and the clocks' drift since the heartbeat that timed it, to
the slot plus the lateness, that drift and the airtime of a
heartbeat with an update's section; about 1 s: 12 ms, 872.8 ms, 22.08 ms
and twice the drift, 39 ms at most over a rotation. When the window closes
without the heartbeat, the relay enters a reading at its noise floor
([busy estimate](#busy-estimate)) into the neighbour's average
([neighbour table](#neighbour-table)), weighted by the share of the window
its radio listened on the channel. The slot passes to the next rotation
either way. A sleepy node counts nothing (roadmap D103, D105).

**The burst.** 13 heartbeats with the **ping** flag
([packet formats](#packet-formats)), ordinary preamble, without an
update's section ([updates over the mesh](#updates-over-the-mesh)): one on
each other channel in turn from the one after home, then one on the home
channel, each by the procedure above as soon as the one before has gone or
been skipped, 13 deaf times, on a clear band 273 ms with their timing, a
relay's, and 253.5 ms without, a sleepy node's. Until the last has
gone the node sends nothing else but ACKs, answers to asks
([neighbour status](#neighbour-status)) and a heartbeat whose slot comes, and between the checks of one
that waits it listens on its home channel. A slot may come while a burst
goes, and its heartbeat goes then.

**Answers.** A relay, neither carried nor leaving
([packet formats](#packet-formats)), answers a heartbeat with one of its
own, without an update's section unless it is the slot heartbeat too
(slots, above), on the channel that heartbeat names:

| heartbeat heard | answer |
|---|---|
| with the ping flag | ordinary preamble, at a random time from 273 ms, a relay's burst on a clear band, to 2 873 ms, 13 backoffs of 200 ms more, after it, and only if the bucket keeps the reply reserve after it ([duty cycle cap](#duty-cycle-cap)). A relay owes one such answer at a time, the one due first of the pings it has heard: a heartbeat, it answers every node that hears it, and a ping heard while it goes gets none |
| of the role anchorless and without ping, from a node it shares a format with ([neighbour table](#neighbour-table)) | once the relay is past its first rotation ([channel at boot](#channel-at-boot)): long preamble, at a random time within 200 ms of it and again 60 s later, for two of the node's beat periods ([sleepy nodes alone](#sleepy-nodes-alone)) |

A burst **runs** from its first heartbeat to 3 767.9 ms after its last:
2 873 ms, an answer's lateness 872.8 ms and its airtime where it is a
slot heartbeat with an update's section, 22.08 ms. While it
runs the node, sleepy or not, listens on its home channel and begins no
hand-over ([hand-over](#hand-over)), run of pieces
([updates over the mesh](#updates-over-the-mesh)), ask
([neighbour status](#neighbour-status)) or channel move
([channel moves](#channel-moves)); its slots go on. A sleepy node whose
window ([delivery](#delivery)) passes while its holder's burst runs gets
what is held for it after its next beat.

| a burst is begun by | |
|---|---|
| a node's boot by power-on or by its reset button, not a reboot of its own (into a new image, or after a fault or the watchdog) | a relay's at its first slot, after that slot's heartbeat, the kept slot where the reset button ended a reboot it closed for and its slots were kept; a sleepy node's at boot ([relay choice](#relay-choice)) |
| the button turning a node relay ([nodes](#nodes)) | at once, ending one that runs |
| the app ([the neighbour map](phone-link.md#the-neighbour-map)) | at once, unless one runs; the node refuses the app when its bucket cannot pay for a burst (below) or it flushes to turn sleepy |
| a sleepy node whose application gives it a message ([receiving DATA](#receiving-data)) while it has no anchor, has missed its anchor's last heartbeat, listened for it in vain, or listens for it ([relay choice](#relay-choice)) | at once, unless one runs; the bucket is asked only as its first heartbeat would go (below) |

A node with no position to send ([position](#position)) begins no
burst, and refuses the app's.

Each burst is begun by a person; a node's own doubt of its anchor is met
by listening ([relay choice](#relay-choice)).

A burst begins only if the bucket keeps the reply reserve after its 13
heartbeats ([duty cycle cap](#duty-cycle-cap)): this is asked when its
first heartbeat would go, and a burst the bucket cannot pay for then is
given up, with no word to anyone. The app's ask alone is also asked it
at once: the node refuses the app if the bucket cannot pay then, so
that the app can say so, and a burst it took is still given up if the
bucket has paid for other sends by its first heartbeat, a moment later.
From the time a burst is due
until it begins or is given up, the node begins no hand-over either. A
node that begins its flush to turn sleepy ([sleepy nodes](#sleepy-nodes))
ends its burst, and refuses the app's while it flushes.

**A heartbeat at a change.** A node, sleepy or not, heartbeats once when
it turns sleepy, or from sleepy to relay, or its carried flag changes; a relay also when its position
changes, to a map point set or to a fix it takes as its place
([position](#position); roadmap D71, D72, D282). That heartbeat:

- goes on its home channel, ordinary preamble (long in anchorless mode), with
  listen-before-talk;
- from a node that turns sleepy, goes on the channel it was at home on,
  unless its first beat goes there anyway ([sleepy nodes](#sleepy-nodes));
- is one heartbeat for any number of changes before it goes.

When the button turns a sleepy node relay, this heartbeat is its burst's
last.

A position that changes with each fix is not announced: a carried relay's
slots carry it (roadmap D71).

## Neighbours

### Node identity

A 6-byte **node ID**: the low 48 bits of the chip's factory device ID
(nRF52840 FICR: DEVICEID[0] and the low 16 bits of DEVICEID[1]). It names
the node wherever a packet names one: DATA `dst_hop`, `src_hop`, `dst_id`;
ACK `from`, `to` ([packet formats](#packet-formats)).

An ID must be unique only among nodes one relay hears together (roadmap
D59, D75). This section and the heartbeat interval take the low bits to
spread as random bits (open item O27).

The ID is the node's identity. A node whose position changes keeps its ID
([position](#position)); its address changes
([addresses](#addresses)), and that of every sleepy node anchored to it.
Two nodes at one position are two nodes.

### Neighbour table

Per node, up to 64 entries, by node ID:

| Field | Content |
|---|---|
| id | from its heartbeat; the key |
| position | from its heartbeat, rebuilt from the short position ([positions on the wire](#positions-on-the-wire)), and its local form for distances |
| role, flags | its role, and the carried and map point flags, from its last heartbeat ([packet formats](#packet-formats)), held until the next; the rest is not kept |
| formats | the formats it speaks, from its heartbeat ([packet formats](#packet-formats)) |
| channel | where to transmit to it: from its heartbeat or from `aux` of a DATA it sent ([packet sender](#packet-sender)), whichever came last |
| last_heard | local monotonic time |
| rssi_ema | averaged RSSI, each new reading counting half: every frame heard from it, and each heartbeat due on this channel and not heard, as a reading at the floor weighted by the share of its window the radio listened ([heartbeat](#heartbeat)) |
| fail_count | failed hand-overs to it in a row with no answer between (demotion, below) |
| banned_until | when its ban ends ([bans](#bans)) |
| service, last take, told | service time, below |
| line end | when the line of senders refused for want of it as the way on ends ([bans](#bans)) |
| update | the section of its last heartbeat that carried one, and when heard ([updates over the mesh](#updates-over-the-mesh)) |
| last_beat | one of its slots and that slot's channel: from its last heartbeat heard that tells it a relay or leaving, or its last slot on this channel that passed unheard ([heartbeat](#heartbeat)); of a sleepy node, its last beat so heard, a burst's heartbeat not counted, as it keeps no rotation of beats ([sleepy nodes alone](#sleepy-nodes-alone)), and that beat's channel |

**Live.** An entry is **live** while it has not expired (below) and its
node shares a format with this one ([packet formats](#packet-formats)).
Where a rule says live, as next hop, owner, relay choice, a node's own
message, asks and answers to anchorless beats do, a node that shares none
is left out: nothing is handed to it, nor asked of it, and it is no
anchor. Its heartbeats are read and timed as any other's, and where a
rule asks only that an entry has not expired, as updates over the mesh
and the phone link's Neighbours do, it counts (roadmap D295).

Not handled, and not possible while every node speaks one format: a
message that must pass a node sharing no format with the relay that holds
it, and an eviction (below) that weighs no formats (open item O28).

**Expiry.** After a time without a heartbeat or an answer (demotion,
below):

| | |
|---|---|
| a relay | 3 rotations, 390 s |
| a sleepy node with an anchor | two beat periods, 600 s ([beats](#beats)) |
| a node in anchorless mode ([sleepy nodes alone](#sleepy-nodes-alone)) | 26 anchorless beat periods, 1200 s, and 872.8 ms (roadmap D47, D51) |
| a sleeping node's anchor | never; evicted for no newcomer ([relay choice](#relay-choice)) |

**Margin.** A neighbour has margin when `rssi_ema` is at least 4.1 dB
above the noise floor ([busy estimate](#busy-estimate)). Derivation: a
541-symbol full frame needs 0.43 dB more than the datasheet's 157-symbol
reference; sensitivity is 2.5 dB below the noise at SF5 (datasheet
Table 6-1); a fade of 4 dB: −2.07 + 4 = 1.93 dB above the floor; packet
RSSI is signal plus noise (datasheet §13.5.3): 10 log10(1 + 10^0.193) =
4.1 dB (roadmap D38). A neighbour without margin stays in the table and is
a next hop only when no other is left ([next hop](#next-hop)).

**Demotion.** A neighbour with `fail_count ≥ 3` is demoted until it
answers this relay or three rotations (390 s) pass; demoted, it ranks
behind every other neighbour with margin ([next hop](#next-hop)). An
**answer** is an ACK to this relay's hand-over to the neighbour, taking,
refusing or seen ([the ACK](#the-ack)), or a DATA the neighbour addresses
to this relay; it resets `fail_count`. Heartbeats and frames to other
nodes do not (roadmap D102, D106).

**Service time.** Per entry: a running average, each take counting one
part in 39, of the time from when a message began to wait for the
neighbour here, or from the neighbour's last take if later, to the ACK
that takes it. A message begins to wait when it is queued, or when routing
sends it to a different neighbour than before ([next hop](#next-hop)).
Included: unanswered attempts and their bans, this relay's bucket, its
turn behind other hand-overs. Excluded: time with nothing waiting, and the
waits the neighbour's refusals told. Before the first take: one ban.
Never more than 89 min ([bans](#bans)). Kept in 32 bits, in 1/1024 of a
ban.

**Eviction.** Table full and a node not in it heard: a sleepy node's own
anchor, whose entry it keeps whatever its age
([relay choice](#relay-choice)), takes the place of the least recently
heard entry, as after a reboot that kept no table. Any other newcomer
takes the place of the least recently heard entry of the first of these
that has one, this node's own anchor never among them:

1. a demoted entry;
2. an entry that has missed a worst-case rotation;
3. at a sleepy node, if the newcomer is a relay that holds mail: a sleepy
   node with an anchor (roadmap D277);
4. if the newcomer is a relay that holds mail, within 50 m, the
   owner radius ([owner](#owner)): an entry beyond 50 m (roadmap D68, D70).

Failing all four it is not added (roadmap D12, D69). A relay keeps a
sleepy node with an anchor until it falls silent (roadmap D69, D277). A
sleepy node with an anchor takes no place: it is added only into a free
one. A node that knows no position reads no distance, and takes no
step 4 ([positions on the wire](#positions-on-the-wire)).

A beat fills the neighbour table as any heartbeat, the entry marked
sleepy. A sleepy node's heartbeat with the ping flag adds no entry; it
refreshes one that is there. A node is taken to be in anchorless mode
([sleepy nodes alone](#sleepy-nodes-alone)) only once its anchorless beat
has been heard, a burst's heartbeat not counted. At a node that is not
sleepy a beat fills the heard table too, the carried flag set or not; an
anchorless beat does not ([heard table](#heard-table)).

### Neighbour status

A node asks a neighbour for its status when its app asks
([the neighbour map](phone-link.md#the-neighbour-map)), and a sleepy node
that knows no position asks the anchor it takes ([beats](#beats)). The
**ask** names the node asked and the node asking. The **answer**
([packet formats](#packet-formats)):

| field | bytes | content |
|---|---|---|
| flags | 1 | bit 0 it has an address ([addresses](#addresses)); bit 1 sleepy, bit 3 carried ([nodes](#nodes)); bit 2 anchored: sleepy with an anchor ([relay choice](#relay-choice)); bit 4 on external power; bits 5–7 zero, ignored |
| battery | 1 | 0 at or below the low level, about 20 % ([sleepy nodes](#sleepy-nodes)); 1–100 about that share of charge left, from its last reading by the cell's curve ([the battery](node.md#the-battery)); 255 not read, and on USB; 101 to 254 are read as not read |
| heard | 1 | its live neighbours, at most 64 ([neighbour table](#neighbour-table)), less a sleepy node's anchor that it missed at its last heartbeat, listens for, or listened for in vain, and has not heard since: kept, not heard ([relay choice](#relay-choice); roadmap D275) |
| strong | 1 | of them, those with margin |
| proven | 1 | of them, those that have taken a message from it |
| gps | 1 | the mean C/N0, dB-Hz, of the satellites its GPS used in its latest reading, the fix kept or not ([position](#position)), its GPS running or at rest since; 0 when that reading used none, or there was none (roadmap D237, D251) |
| gps age | 1 | how long ago that reading was, by the node's own clock from when its GPS gave it: 255 for no reading since the node started; below it, a code `c` of `e = c >> 4` and `m = c & 15` for `(16 + m) · 2^e − 16` minutes, the longest code not older than the age, 254 for any age from 983 024 minutes, 682.7 days (below) |
| version | 4 | the firmware image version it runs, 0 if not known ([updates over the mesh](#updates-over-the-mesh)) |
| gathers | 4 | the version of the image it gathers over the mesh, 0 if none |
| blocks | 1 | that image's blocks, the table's among them; 0 if none |
| complete | 1 | the blocks of it it holds from the first |
| have | 1 | the pieces it holds of the block after them |
| address | 7 | its address's position; zero when bit 0 is clear |

The age's code tells 0 to 15 minutes exactly, then in steps that double
every 16 codes; a step is under a sixteenth of the age plus 16 minutes.

Each is one frame, one hop, neither answered nor sent again. A node:

- asks only a live neighbour;
- answers an ask addressed to it from a live neighbour, or from a sleepy
  node in its heard table ([heard table](#heard-table)), once; one from a
  node it does not hear it leaves unanswered;
- sends each on the other node's home channel, long preamble to a sleepy
  one, after a listen-before-talk as a heartbeat's, given up after its
  three checks, paid from the bucket with the reply reserve kept, waiting
  until the bucket holds it ([duty cycle cap](#duty-cycle-cap)); after
  the hand-overs, an answer before an ask;
- hands every answer addressed to it to its app.

Ask: 14 bytes, 15.68 ms. Answer: 39 bytes, 28.48 ms. With the long
preamble: 249.92 and 262.72 ms.

## Forwarding

### Addresses

A destination address is a position and a node ID, the recipient's
([node identity](#node-identity), [nodes](#nodes)). A node's address has
the position of:

- a relay: its own;
- a sleepy node with an anchor: the anchor's, once it knows it
  ([beats](#beats));
- a sleepy node without an anchor: its own, when it has a place
  ([position](#position)).

A node with none of these has no address. A sender learns an
address from an earlier message, a person's card
([the payload](phone-link.md#the-payload)), or a directory; the network has no lookup.
Sending to an area: open item O7.


The app hands a node a message only when the node says it will take one
([receiving DATA](#receiving-data)). Afterwards it hears of the message
only if the node gives it back, with why ([sending](phone-link.md#sending), Given
back; roadmap D244), or, for a message that asks, once it has reached the
node it is addressed to or the owner that queued it for that node has dropped it ([notices](#notices);
roadmap D316).
The network acknowledges each hop. It gives a message back:

| why | |
|---|---|
| busy | refused, with the wait the refusal asks: a sleepy node's, refused by its anchor ([a sleepy node's own message](#a-sleepy-nodes-own-message)), or a relay's, refused by its own gate (roadmap D29, D54) |
| no neighbour | it never left the node: no live neighbour is left, or none took it ([receiving DATA](#receiving-data), [return to parent](#return-to-parent)) |
| no way | its search came back to the node with nowhere left to go ([return to parent](#return-to-parent)), or it is for this node, whose application takes no messages ([receiving DATA](#receiving-data); roadmap D307) |

A message that ends anywhere else ([overload waits](#overload-waits)) is
not given back, nor one whose origin's record was replaced while its search
was out ([message records](#message-records)).

### Duty cycle cap

**Token bucket.** A transmission may start only if the node's bucket holds
its airtime, which it takes out.

| | |
|---|---|
| depth | 6 s |
| fill | (360 s − 6 s) per hour, 9.83% of the time |
| empty bucket | a full frame waits 1.4 s |
| longest wait | 6 s / 9.83% = 61 s (roadmap D26) |

Any interval L carries at most 6 s + 9.83% × L on air: any hour at most
360 s, the 10% of ERC/REC 70-03 band g1 (proof in `tables/budget.rs`).
The bound holds across a reset that keeps the RAM, the node's own among
them: the node keeps the bucket's level there with a check, and after
such a reset takes it back, filled for no time.
A level that fails its check, or lies beyond the depth, is taken as a
full bucket. A power-on or a brown-out keeps no RAM, and the bucket starts
full: each may add up to 6 s to that hour.

**Out of budget.** A hand-over the bucket cannot fit waits; it is not
dropped. Two reserves stay in the bucket:

- Replies that take on no work, refusals and seen answers among them,
  leave the airtime of one heartbeat with its timing and without a
  section, 15.68 ms; a slot heartbeat with a section is paid for as any
  other frame.
- Forwarding, and the ACK that takes on work, leave the **reply reserve**,
  864 ms: a heartbeat and 50 refusals. Derivation: over the longest ban,
  61.0 s, the bucket refills 6 s; 13 heartbeats with their timing take
  204 ms; one DATA per
  155.5 ms gives 391 refusals, 6631 ms; the excess 835 ms is
  ⌈835 / 17.0⌉ = 50 refusals, 848 ms; plus 15.68 ms.

A relay below the reserve sends only heartbeats and replies. Without
budget for a reply it stays silent (roadmap D27, D29, D42, D106).

### Hand-over

A **hand-over** sends one DATA packet to one neighbour until that neighbour
answers or the relay gives up. One hand-over at a time; others wait in the
[send queue](#send-queue). The answer is an ACK that takes, refuses or has
seen the packet ([the ACK](#the-ack)).

1. Retune to the next hop's home channel, read before each attempt from
   its latest heartbeat or DATA `aux` ([neighbour table](#neighbour-table)).
2. Listen-before-talk: one check ([heartbeat](#heartbeat)); if busy, a
   random backoff of 0–50 ms and check again. Once one attempt's checks
   have found the channel busy for 500 ms, the hand-over gives the radio
   up for a retry wait ([retry wait](#retry-wait)) and listens again for
   the same neighbour, keeping the count of transmissions made, with a
   fresh 500 ms; nothing is counted against the neighbour. For a delivery
   to a sleepy node ([delivery](#delivery)), a give-up counts as an
   attempt.
3. Transmit, the sender's home channel in `aux` and the message's ask
   as the node received it ([notices](#notices)), in the format below,
   shortest preamble, or long to a sleepy neighbour
   ([duty-cycled receive and the long preamble](#duty-cycled-receive-and-the-long-preamble)).
4. Retune home at once.
5. Wait for the ACK on the home channel, timeout 100 ms. An ACK that takes
   the packet ends the hand-over: the neighbour has the message and is
   tried ([message records](#message-records)). An ACK that has seen it
   ends it without a take ([the ACK](#the-ack)).
6. On timeout: wait ([retry wait](#retry-wait)) and retry, up to 3
   attempts; an ACK that comes before the retry still answers. Then the
   hand-over has failed: count a failure against the neighbour and ban it
   ([bans](#bans)). The message keeps its place, untried at that
   neighbour, and is routed again with three fresh attempts
   ([next hop](#next-hop)). A return: [return to parent](#return-to-parent).
   The delivery queue keeps a delivery whatever its hand-over does
   ([delivery queue](#delivery-queue)). A node closing for a reboot
   ([updates over the mesh](#updates-over-the-mesh), the install) begins
   no further check: a check under way that finds the channel clear still
   sends its frame, and an attempt awaits its ACK to the end; then the
   hand-over stays queued, and a late ACK is not heard. Should the node open again before the reset, its
   retry goes on with the attempts it has made. (Roadmap D34, D36, D89,
   D102, D106, D286.)

**An attempt is a transmission.** A busy channel never moves a message to
another neighbour, nor ends a return: it holds the message until it
clears, and the duty cycle cap does not bound that wait (roadmap D89, D96,
D111).

**Format.** A DATA goes in the newest format both speak: to a neighbour in
the table, the newest the two share by its last heartbeat
([neighbour table](#neighbour-table)); to one known only from a DATA it
sent ([packet sender](#packet-sender)), that DATA's. The ACK answers in
the format of the DATA ([packet formats](#packet-formats)).

#### Retry wait

The wait before the retry after the k-th unanswered transmission is
uniform in [0, 2^k × 155.5 ms]: 0–311 ms, then 0–622 ms. The unit is a
full frame (138.6 ms) and its ACK (17.0 ms); for a frame with the long
preamble, 389.8 ms. A hand-over whose listen-before-talk gave up (step 2)
waits the window of the transmissions it has made, one unit before any,
and listens again (roadmap D22).

#### The ACK

The receiver retunes to the sender's channel, sends the ACK at once
without listening first, and retunes home. The ACK is 18 bytes, 17.0 ms
([packet formats](#packet-formats)). Its first byte: wait 0 takes
the packet; a refusal carries the wait it asks ([bans](#bans)); the seen
flag with wait 0 says the receiver has seen the message and takes nothing.
ACKs arrive on the sender's home channel; a sleepy node's is its anchor's.
A node is deaf 20 ms per ACK it sends.

The sender matches the message ID and both node IDs against its
outstanding hand-over and ignores an ACK that does not match (roadmap
D32). The ID is enough without the long ID
([packet formats](#packet-formats)), as a node has one hand-over
outstanding. A matching ACK, taking, refusing or seen, resets the neighbour's
failure count and refreshes its last-heard time
([neighbour table](#neighbour-table)).

**Seen** answers a copy of a message the receiver has a record of, holds
no copy of, and did not hand to the sender
([receiving DATA](#receiving-data) case 6). The receiver changes nothing
but its record. The sender acts as if the receiver had returned the
message at once: the receiver is tried, the count it recorded is spent
([hop count](#hop-count)), and the message chooses its next hop at once.
Nothing is banned, no failure is counted. A seen ACK is paid as a reply
that takes on no work ([duty cycle cap](#duty-cycle-cap); roadmap D89,
D90).

**A take is final when the ACK has gone out.** The receiver decides on
reception whether it takes or refuses, but acts on a packet it takes, into
its send queue, delivery queue or inbox and record, only once the ACK has
left the antenna. An ACK that cannot go out, for want of budget or a radio
fault, leaves the packet untaken. The decision holds no place meanwhile
but the one it takes in the regular room of the send queue
([send queue](#send-queue)) or in the delivery queue
([delivery queue](#delivery-queue)), which nothing else takes until the
ACK has gone or been given up. Once the ACK has gone the packet is kept unless no place is left for it,
in the record table, the send queue, the delivery queue or the inbox: a
bucket spent or a next hop banned meanwhile makes it
wait, as it does any queued message (roadmap D265). A packet that gives no work
([receiving DATA](#receiving-data) cases 1, 3, 4 and 6) is noted on
reception (roadmap D93).

A node ACKs a packet as soon as it has received it, even while waiting for
an ACK of its own. It owes at most one reply at a time: a DATA that
arrives while it owes one is neither taken nor refused; a copy of the
packet the owed reply answers is answered by that reply (roadmap D29).

#### Bans

A neighbour that refuses a packet or fails a hand-over is **banned**: no
forward or return goes to it until the ban ends ([next hop](#next-hop)).

**A refusal bans for the wait it asks.** An ACK that refuses, answering
the outstanding hand-over: no failure is counted, the neighbour is not
tried, and its ban becomes the wait asked, in place of any ban it had. The
message keeps its place in the send queue and is routed again with three
fresh attempts, round the refuser ([next hop](#next-hop), Refusers;
roadmap D110). A sleepy node's own message goes back to its application
instead ([a sleepy node's own message](#a-sleepy-nodes-own-message)). A
refused return goes on as a forward. A refused delivery waits the told
wait and keeps the unanswered transmissions it made before the refused
one, which was answered.

**The told wait.** Unit: a **ban**, 1.58 s = 155.5 ms / 9.83 %, the time
the bucket takes to refill a full frame and its ACK
([duty cycle cap](#duty-cycle-cap); roadmap D29). No ban is shorter.

A refusal tells its wait as one of 63 codes (0 means taken;
[packet formats](#packet-formats)): codes 1 to 8 are 1 to 8 bans; each
code above is an eighth longer than the one below, rounded down to whole
bans and at least a ban longer. Codes 1 to 16 are one ban apart; code 63
is 3384 bans, 89 min. A longer wait is told as 89 min (roadmap D54, D109).

The senders a relay refuses stand in a **line**: each is told its own
place, rounded up to a code, places at least a ban apart. The wait told:

- *For want of room*, the bucket: the time until the bucket holds, with
  the reply reserve left, the refused frame and its ACK and every queued
  frame as many times as its hand-over may still send it, three for a
  forward not yet tried ([hand-over](#hand-over)); past the bucket's
  depth, the refill of what it lacks of that. A sender so refused takes
  the later of that time and a ban after the place before; a place in the
  past counts as now. Above code 16 places a ban apart may be told the
  same wait (roadmap D262).
- *For want of the way on*, at the gate ([send queue](#send-queue)), or
  for a message entering the network while its next hop is banned
  ([receiving DATA](#receiving-data)): a place in that next hop's own
  line, one service time after the last place given and at least a ban,
  or after the messages queued here for it if they take longer to go. The
  line's end is kept in the neighbour's entry; an end in the past counts
  as now. The sender is told its place less a hop's budget. The service
  time is the neighbour's ([neighbour table](#neighbour-table)), or, if
  longer, how long the longest-waiting message queued for it has waited
  since the neighbour last took one, its refusals' waits aside.
- *For want of anything else*, a place for the message's record, in the
  delivery queue or in the inbox, or an application that takes no messages
  ([receiving DATA](#receiving-data)): one ban, in the room's line.
- In every case, never less than the rest of the ban on the packet's next
  hop, rounded down and without a place in line.

**Silence doubles the ban from 1.58 s to 61 s.** The ban after the k-th
failed hand-over in a row is 1.58 s doubled k − 1 times, up to 61 s; a
longer ban the neighbour already has stands. An answer from the neighbour
resets its failure count ([neighbour table](#neighbour-table); roadmap
D42, D106).

### Routing

A message travels as a DATA packet ([packet formats](#packet-formats))
from relay to relay, each hand-over acknowledged
([hand-over](#hand-over)). A relay hands it to its neighbour closest to
the destination position. Around a gap the relays search depth-first: a
relay with no neighbour left to try returns the message to the relay it
first got it from, which tries its next neighbour.

Each relay keeps a record per message ([message records](#message-records));
the packet carries its sender and a hop count. The search never searches
for an ID, but hands a message to the node it is addressed to where that
is a neighbour. A sleepy node that is a next hop ([next hop](#next-hop))
forwards as a relay does.

The **origin** of a message is the node whose application sent it, sleepy
or not. The search starts there and, finding nothing, ends there: the
message goes back to the application (roadmap D11, D16, D17, D244).

#### Packet sender

A node acts on a DATA packet whose `dst_hop` is its own ID
([node identity](#node-identity)); of any other it notes only the sender's
channel and signal ([neighbour table](#neighbour-table)) and that a sleepy
sender is in reach ([heard table](#heard-table)). To send something back:
`dst_hop` = the packet's `src_hop`, on the channel in its `aux`
([packet formats](#packet-formats)); no neighbour-table entry is needed;
if there is one, `aux` becomes its channel.

#### Message records

A relay keeps a **record** for every message it has received or
originated:

| Field | Content |
|---|---|
| long ID | the message's long ID ([packet formats](#packet-formats)) |
| parent | `src_hop` and `aux` of the packet that created the record. The channel is used only if that node is in neither the neighbour table nor the heard table ([return to parent](#return-to-parent)). None at the origin, whose record keeps which of its phones sent the message ([sending](phone-link.md#sending), Given back) |
| handed | one bit per neighbour-table slot: the neighbours that took a hand-over of it, forward or return, by ACKing it ([hand-over](#hand-over)), those that answered seen, and those whose copy this relay answered seen ([the ACK](#the-ack)) |
| last packet | `src_hop` and `hops` of the last DATA of the message received, and whether it was answered seen: the same pair again is a retransmission, answered as the first was ([receiving DATA](#receiving-data)) |
| highest counts | the largest `hops` and the largest `wrong` ([hop count](#hop-count)) received for the message, or sent in a hand-over of it that was taken or answered seen |
| done | this node is finished with the message: it owns the destination ([owner](#owner)), handed it to the node it is addressed to, or gave it back for no way ([return to parent](#return-to-parent)); a later copy is only ACKed ([receiving DATA](#receiving-data), case 1) |
| notice | none, not there or arrived: the last notice of the message that began here, was passed on from here or ended here ([notices](#notices)) |
| last active | when it last received or sent the message |

The **tried set** for a message: the parent and the neighbours in
`handed`. Every other neighbour
stays a candidate, whether passed over, demoted, expired, absent from the
table at the time, refused or never answered, but for the one-way link,
kept with the queued message ([next hop](#next-hop)). When a
neighbour-table slot changes hands, its
bit is cleared in every record and queued message.

**Eviction.** A record has no lifetime. A new record replaces the least
recently active one whose message the relay does not hold. A relay holds a
message while it is in its send queue ([send queue](#send-queue)), the
hand-over included, or set aside ([receiving DATA](#receiving-data)). The table
holds 649 records ([bounds](#bounds); roadmap D31).

A message waiting in the delivery queue for a refuser about to turn
sleepy ([delivery queue](#delivery-queue)) is not held: its record may go
once 546 newer records have come during the wait, the most a full send
queue's drain carries ([bounds](#bounds), Records). Released, it then
starts with a record made afresh, with no parent and no tried set, and is
dropped here, unknown to its origin, if its search runs out. A wait
lasts the refuser's flush, at most a delivery TTL, 600 s, and until a
heartbeat of it or the end of its entry, 390 s later, tells the waiter:
990 s at most, so the record goes only where new records come faster
than 546 / 990 s = 0.55 a second (roadmap D300).

#### Owner

A node **owns** a message's destination when:

- `dst_id` is its own ID; or
- its own position is `dst_pos`; or
- it is within 50 m of `dst_pos`, the allowance ([position](#position)),
  and no live, non-demoted neighbour is closer to it than itself.

Exceptions:

- A node is not the owner by position while the addressed node is a live
  neighbour it has not tried, other than a sleepy one with an anchor: it
  hands the message to that node as the next hop.
- A sleepy or carried node owns only what is addressed to its ID
  ([nodes](#nodes)); a sleepy or carried neighbour closer to `dst_pos`
  does not keep a node from owning it.
- A node in its first rotation owns no position but its own
  ([channel at boot](#channel-at-boot)).
- A node about to turn sleepy owns no position, and its place has no
  owner while it flushes ([sleepy nodes](#sleepy-nodes), Turning sleepy).

A message whose destination is the sending node's own address is delivered
there without entering the search (roadmap D21), or set aside or given
back ([receiving DATA](#receiving-data)).

The addressed node delivers the message to its application. Any other
owner queues it for the addressed node ([delivery queue](#delivery-queue))
and sends it when the node listens ([delivery](#delivery)), whether or not
it hears the node now; a later copy of a delivered message is only ACKed
([receiving DATA](#receiving-data), case 1). A message already queued here
to send on, whose destination this node comes to own, is queued or
delivered the same way, and is dropped if the delivery queue, or for its
own application the inbox, is full: it is too late to refuse it. It may
take a place a message set aside waits for ([delivery queue](#delivery-queue)).

#### Next hop

One function chooses where a queued message goes, from the state when it
is asked: the neighbour table, the bans, the message's record, and two
marks its send-queue entry keeps, the neighbours that refused it and those
it held for until they were demoted (below). It is asked for each DATA
that arrives ([receiving DATA](#receiving-data)), for queued messages in
turn whenever a hand-over may start, until one may go, and again for the
one chosen as its hand-over starts ([send queue](#send-queue)). The
**candidates** are the live neighbour-table entries
([neighbour table](#neighbour-table)) not in the tried set
([message records](#message-records)).

**Order:**

1. the addressed node itself, if a candidate;
2. neighbours with margin before those without (roadmap D38);
3. within each, not demoted before demoted (roadmap D25, D36, D42);
4. within each, distance to the destination position in the local plane
   ([positions on the wire](#positions-on-the-wire)), nearest first; a
   node that knows no position ([position](#position)) counts every
   distance as equal;
5. equal distances by ID.

The relay sends to the first candidate once its ban has ended; with no
candidate it returns the message to its parent. A banned first candidate
is waited for, and the message is routed again when the ban ends
([overload waits](#overload-waits); roadmap D106). The next hop need not
be closer than the relay.

**Refusers.** The queued message keeps a bit per neighbour-table slot for
the neighbours that refused it ([bans](#bans)), cleared when the ban ends.
While a refuser is banned it is no candidate for that message, unless that
leaves none, or only a last resort the refuser was not; then the message
waits for the ban. A failed hand-over sets no bit
([hand-over](#hand-over) step 6).

**Leaving.** A neighbour whose last heartbeat told it leaving
([packet formats](#packet-formats)) is passed over for every message but
one that may end there (addressed to it or, if it holds mail, to a
position within the owner radius of it; [owner](#owner)): it is no
candidate while another is left that is no worse a last resort, and the
next hop where none is. No ban or demotion is counted. A message that may
end there and is refused by it waits for it in the delivery queue
([delivery queue](#delivery-queue)).

**Last resorts.** Tried only when the search would otherwise end here
([return to parent](#return-to-parent)):

- a sleepy neighbour with an anchor (its last heartbeat told it sleepy;
  [packet formats](#packet-formats)), sent to with the long
  preamble (roadmap D58);
- a carried relay ([nodes](#nodes)) from which nothing has been heard for
  its own heartbeat interval ([heartbeat](#heartbeat); roadmap D103,
  D105). Its ACK makes it fresh ([the ACK](#the-ack)).

For a message addressed to it, a stale carried relay is first, not a last
resort (roadmap D116a). A sleepy neighbour with an anchor is first for a
message addressed to it, sent at once with the long preamble, while the
relay **spares the long frame**:

- its bucket holds a full DATA frame with the long preamble, 372.8 ms,
  beyond its send queue, the messages of its delivery queue at the
  ordinary preamble, and the reply reserve
  ([duty cycle cap](#duty-cycle-cap));
- no such hand-over to the node has gone unanswered since it was last
  heard.

Otherwise it is a last resort, and the message goes on toward its address
([delivery](#delivery)). A hand-over to it unanswered in all its attempts
counts as any failed hand-over, and its message is routed again at once
(roadmap D116a, D134). A neighbour in anchorless mode is a candidate like
any other, sent to with the long preamble. A sleepy node's own message:
[a sleepy node's own message](#a-sleepy-nodes-own-message).

**The one-way link.** A message whose hand-over to a neighbour fails and
leaves it demoted, by this failure or an earlier one, counts that
neighbour as tried while it is queued here: it goes to the next candidate,
back to its parent, or, at the origin, back to the application
([return to parent](#return-to-parent)). The neighbour stays a
candidate, last, for every message that has not tried it. The mark is kept
with the queued message, not the record; a copy the neighbour offers later
is no return ([receiving DATA](#receiving-data)).

#### Send queue

A regular room of 39 places and one hop place for each count from 1 to
254; the packet being handed over keeps its place. 39 = ⌈6 s / 155.5 ms⌉
([duty cycle cap](#duty-cycle-cap)).

A packet to send on enters the regular room only if the room has a place
and the bucket holds, as it stands, the reply reserve
([duty cycle cap](#duty-cycle-cap)) on top of the new frame, its ACK and
everything queued.

A packet received with count h that the regular room refuses takes the
highest free hop place numbered min(h, 254) or lower, and keeps it until
it leaves the queue. A hop place holds its packet whatever the bucket
holds; the bucket decides when it is sent. At most 64 hop places are held
at once: a place is free when its number is unheld and fewer than 64 are
held; with 64 held the relay refuses the packet ([bans](#bans); roadmap
D155).

A message entering the network, a sleepy node's own with count 0 or a
node's own app's, takes no hop place ([addresses](#addresses)).

A packet that finds the regular room full and no hop place it may take,
a delivery ([delivery queue](#delivery-queue)) or a notice among them,
takes the place of the oldest notice waiting in the regular room to be
passed on, not a delivery of one held for a sleepy parent and not one
whose hand-over is under way, the bucket judged as if that notice's
frame were not queued; the notice is lost as the packet is taken, before
the packet's ACK goes ([the ACK](#the-ack)), so that nothing starts it
meanwhile ([notices](#notices), Giving its place).

**The gate.** Before either, a relay takes a message to send on only if
its wait here would be within a hop's **budget**, 30 s, or its count is
higher than every one of theirs ([receiving DATA](#receiving-data)). Its
wait is counted over the messages queued here, deliveries aside, that go
to the same next hop: for the one that has waited longest for it, that
next hop's service time as its line takes it ([bans](#bans)), which holds
a wait all of them shared and so counts once; for each other, that next
hop's own service time ([neighbour table](#neighbour-table); roadmap
D264). A queued message's count is the one it holds here, one less than
the count it is sent with. Each queued message is counted
where it was last routed ([next hop](#next-hop)): when queued, and again
whenever it is routed to be chosen or handed over; one being handed over
counts where it goes; one that ended here counts nowhere. A route kept to
a neighbour whose table slot a newcomer takes is forgotten. The gate
routes nothing itself (roadmap D231). It refuses the rest, each with a
place in that neighbour's line ([bans](#bans); roadmap D106).

**Choosing what to send.** Whenever no hand-over is under way and the
radio is free, the relay considers the queued messages in this order:

1. a delivery ([delivery](#delivery));
2. a packet that has waited since it was queued: for a ban of its next
   hop or parent, where its search began with no neighbour to take it
   ([sleepy nodes](#sleepy-nodes), Turning sleepy), or for an anchor that did
   not answer ([a sleepy node's own message](#a-sleepy-nodes-own-message)):
   the most travelled first, of equals the one that arrived first. It goes
   so for as long as it is queued, after its offer too and whatever next
   hop it is routed to later (roadmap D114);
3. the rest in the order they arrived.

It routes each message as it comes to it ([next hop](#next-hop)) and hands
over the first that may go: one whose next hop, or parent, is banned may
not go until the ban ends, and has then waited. A message whose next hop
as last routed is banned, and not gone round ([bans](#bans)), is routed
then too, though the relay may not come to it, and has waited if its way
is still banned. Each is routed so once a ban (roadmap D231). A node
closing for a reboot ([updates over the mesh](#updates-over-the-mesh),
the install) chooses none.

#### Receiving DATA

A relay answers a DATA packet addressed to it
([packet sender](#packet-sender)) with an ACK that takes or refuses it
([the ACK](#the-ack)). Whether it takes the packet
depends on what the packet gives it to do:

- **Something to send on.** It routes the packet as the record it would
  have routes it ([next hop](#next-hop)) and takes it only if it passes
  the gate and the send queue has a place for it, in the regular room or
  a hop place ([send queue](#send-queue); roadmap D34).
- **Fresh work**, a message entering the network here: a sleepy node's own
  (count 0, [hop count](#hop-count)) or the node's own application's. As
  above but without a hop place; it also needs a live neighbour that is
  not banned, demoted or not, and is refused while the neighbour it would
  go to, were none banned, is banned (roadmap D34, D54). A relay whose
  only live neighbour is the sleepy node that offers it takes it, and the
  search ends as in [return to parent](#return-to-parent).
  - From its own application a node takes one message at a time, until its
    first hop takes it, it takes its place here, or it goes to wait in the delivery
    queue for a refuser about to turn sleepy
    ([delivery queue](#delivery-queue)); its phones take turns ([sending](phone-link.md#sending)). It
    takes one while it holds none, is not about to reboot into a new
    image ([updates over the mesh](#updates-over-the-mesh), the install), has a live neighbour,
    in its first rotation a relay among them
    ([channel at boot](#channel-at-boot)), has been in anchorless mode a delivery
    TTL if it is ([sleepy nodes alone](#sleepy-nodes-alone)), knows a
    position or has an anchor ([position](#position)), has room in its
    send queue and
    bucket for a full frame on top of what they hold, and not every
    neighbour is banned; for a sleepy node with a
    live anchor, not the anchor
    ([a sleepy node's own message](#a-sleepy-nodes-own-message)). The
    message then passes the gate at count 0 and its next hop must not be
    banned; failing either it goes back to the application, busy, with the
    wait a refusal would tell, at least a ban.
  - One it still holds when its last live neighbour is gone goes back to
    the application, no neighbour, unless a frame of its hand-over has
    gone out; then the hand-over's own end decides (roadmap D244).
  - One from its own application that ends here and finds no place in
    the delivery queue by its rule ([delivery queue](#delivery-queue)), or
    for this node the inbox full, is **set aside**: the node holds it,
    needing no neighbour, until it takes the first place that comes there.
- **Something to deliver.** Taken only if the bucket holds the reply
  reserve and an ACK and there is room beyond any place a message set
  aside waits for: in the delivery queue for another node, in the inbox
  for its own application
  ([delivery queue](#delivery-queue), [receiving](phone-link.md#receiving)).
- **No work**, cases 1, 3, 4 and 6 below: answered, taken or seen, even
  when it would refuse work.

Otherwise it refuses: an ACK that refuses, on the channel in `aux`,
nothing changed ([bans](#bans)).

The packet is one of the following, tested in this order:

1. **Done:** the relay has delivered the message or holds it in its
   delivery queue, or its record says done
   ([message records](#message-records)). ACK only.
2. **New:** no record. It creates one, the sender as parent. If it owns
   the destination ([owner](#owner)) it delivers;
   otherwise it chooses a next hop and sends.
3. **A retransmission:** the sender and the count are those of the last
   packet of the message received. ACK only, the answer the first got:
   taken, or seen (case 6).
4. **A copy while the relay holds one:** the message waits in its send
   queue or is set aside (above). ACK only; the relay's copy goes on. A
   hand-over whose frame has gone out does not count as holding one.
5. **A return, and the relay holds none:** the packet comes from a
   neighbour in the record's `handed` set, or from the neighbour the relay
   is still handing the message to, which also ends that hand-over. The
   relay takes it and goes on from its record: to its next candidate, back
   to its parent, or, at the origin, back to its application
   ([return to parent](#return-to-parent)). A copy from anywhere for a
   destination the relay owns now is taken the same way and delivered.
6. **A copy from elsewhere, and the relay holds none:** seen. The relay
   answers with the seen flag ([the ACK](#the-ack)), takes nothing and
   changes nothing but its record.

In every case the relay records the packet's sender and count as the last
packet, with whether it was answered seen, raises its highest counts, and those of a message it
holds in the delivery queue, where the packet's are higher, and updates its last-active time (roadmap D35,
D90).

**An application that takes no messages.** The driver may say that its
application takes no messages, as on a board whose mailbox cannot write
to its flash, and may say otherwise later
(`core-interface.md`). Meanwhile the node refuses every
DATA whose `dst_id` is its own as something to deliver, from the first,
fetches and the owner's commands among them
([mailbox](phone-link.md#mailbox)), and gives back at once, no way, its
application's own message for itself, and one set aside for the inbox
when the application stopped ([addresses](#addresses)). It relays, holds
mail for others and answers status asks, pings and an update's pieces as
before. What its inbox holds stays there, delivered, until the
application confirms it; a reset loses it, but for an install's reboot
([updates over the mesh](#updates-over-the-mesh), the install).

Its senders treat the refusal as any ([bans](#bans)): a message for it
is offered again about once a ban, 3600 s / 1.582 s, at most 2 277 times
an hour, which with the long preamble a sleepy node needs can take most
of a holder's duty budget. For a sleepy node the owner offers it for the
delivery TTL and then drops it, with a not-there notice if it asks
([delivery queue](#delivery-queue), [notices](#notices)). For a relay no
rule bounds this; one is made when such a node has been measured in the field
(roadmap D307; `docs/inbox-keeps-2026-12-15.md`, "The cost of a node
that takes no messages").

#### Return to parent

When [next hop](#next-hop) finds no candidate, the relay sends the message
back to its parent: DATA with `dst_hop` the parent's ID from the record,
on the parent's home channel as the neighbour table has it at the moment
of sending ([channel moves](#channel-moves)); a parent no longer in
the table, on the home channel the heard table has for it
([heard table](#heard-table)), and one in neither on the channel in the
record; a parent not in the table with the long preamble if the relay is
in anchorless mode ([sleepy nodes alone](#sleepy-nodes-alone)).
The return is routed
like any message, the parent its only candidate: it waits while the parent
is banned, and a neighbour that arrives meanwhile, untried, takes it
forward instead. The parent takes it as a return
([receiving DATA](#receiving-data), case 5) and continues with its next
neighbour. A parent that answers seen: the relay drops the message
([the ACK](#the-ack)).

**A sleepy parent.** A return to a sleepy node with an anchor that the
relay hears beat, its own message come back, waits in the delivery queue
as a message for that node does and goes in the node's window
([delivery](#delivery)), with the long preamble only in the flush of a
relay that turns sleepy ([sleepy nodes](#sleepy-nodes)): one attempt, as
for any message it holds, and what that does not deliver is dropped, not
handed on. A return takes a free place in the queue, or that of a notice
held there ([notices](#notices), Giving its place), and gives its own up
to a message for a node that arrives when the queue is full
([delivery queue](#delivery-queue)); it keeps no newer message of its
node waiting outside the window ([delivery](#delivery)). With no place it
is dropped, as is one whose node the relay does not hear or holds no mail
for, being carried or sleepy, and one held whose node leaves the heard
table ([delivery queue](#delivery-queue)); nobody is told (roadmap D244). One the
relay holds when it reboots into a new image is kept, with the rest of
what it holds ([updates over the mesh](#updates-over-the-mesh), the
install).

**The origin** has no parent: with no candidate left it gives the message
back to its application ([addresses](#addresses); [sending](phone-link.md#sending),
Given back; roadmap D244): no neighbour if no node ever took it or
answered it seen, else no way. After a no way it keeps the record, and
answers any copy that comes later as one it is done with
([receiving DATA](#receiving-data), case 1); a message of its application
that it has a record of, or has delivered, it gives back at once, no
way. Given back
busy or for no neighbour, a message leaves no record, and offered again
is new. A sleepy node with an anchor
gives its own message back, no way, when it is returned to it, whatever
other neighbours it hears.

A return whose hand-over fails is routed again as any message, and is
dropped once the failure leaves its parent demoted or out of the table.

#### Hop count

The DATA header carries `hops`, the hand-overs so far, and `wrong`, the
search's wrong hops.

`hops`:

- A sleepy node with an anchor sends its own message with 0
  ([a sleepy node's own message](#a-sleepy-nodes-own-message)): fresh work
  for the taker ([receiving DATA](#receiving-data)), whose record has the
  sleepy node as parent.
- A relay sending for its own application sends 1.
- A relay sends its highest `hops` plus one, forwarding, returning or
  delivering.

A message's **highest counts** are its record's
([message records](#message-records)), or, while it waits in the delivery
queue, the queue's, which outlive the record
([delivery queue](#delivery-queue)). They never go back: a relay that
kept its record from an earlier pass takes the same sender and count
again for a retransmission and keeps nothing
([receiving DATA](#receiving-data), case 3; roadmap D266).

The count is set when a hand-over's first frame goes out; its retries
repeat it ([hand-over](#hand-over)). A frame that waited in the send
queue, or goes to another neighbour after a failed hand-over, carries the
count as it stands when it goes.

A relay that would have to send a count above 2 097 151, the most its
bytes hold ([packet formats](#packet-formats)), drops the message.

`wrong`: the sender of a hand-over adds one to its highest
`wrong` when the receiver's position, as the sender's neighbour table has
it, is not strictly nearer to `dst_pos` than the sender's place
([position](#position), A node's place), or the sender does not know it
(a return to a parent no longer in its table). A sender with no place
measures from the position it reads near
([positions on the wire](#positions-on-the-wire)), and one that knows no
position counts every hop wrong. Both distances are measured in the plane centred on `dst_pos`
([positions on the wire](#positions-on-the-wire)). A return is judged by
the same rule. Two hand-overs add nothing: the own message of a sleepy
node with an anchor, sent with `wrong` 0, and any hand-over to the node
the message is addressed to, an owner's delivery among them
([delivery](#delivery)).

`wrong` is set and repeated with `hops`, and only grows. A relay that
would have to send a `wrong` above its cap drops the message, but for an
owner's delivery to its node, which the cap does not bind (roadmap D256).

The cap is a node's setting, 32 by default; the byte holds 255 (roadmap
D220, D290). 32 is measured, not derived. Nodes with different caps
work together: a relay drops a message by its own cap, so a search ends
at the first relay whose cap it would pass.

#### Overload waits

Overload makes a message wait and never ends it: while its next hop is
banned it keeps its place in the send queue, its airtime still counted
([next hop](#next-hop), [send queue](#send-queue)). A message ends only:

- delivered ([owner](#owner), [delivery](#delivery));
- given back to its application at its origin
  ([return to parent](#return-to-parent), [receiving DATA](#receiving-data));
- as a return ([return to parent](#return-to-parent));
- in the delivery queue, after a delivery TTL there or for want of a
  place ([delivery queue](#delivery-queue), [owner](#owner));
- at a cap ([hop count](#hop-count));
- taken, when no place is left for it once the ACK has gone out
  ([the ACK](#the-ack));
- handed on by a node that turns sleepy, with no candidate left
  ([sleepy nodes](#sleepy-nodes));
- when a node holding it dies (roadmap D31, D44, D106).

Never by age on its way; at its owner the delivery queue keeps it by its
own rule ([delivery queue](#delivery-queue); roadmap D29, D155).

### Why the search finds a path

If, while a message is routed, the links do not change, every hand-over to
a neighbour that answers succeeds within its attempts, and no record is
replaced, the message makes a depth-first traversal of the relays
reachable from the origin through neighbours that answer, nearest to the
destination first: it finds an owner if a path to one exists and the
traversal takes no more wrong hops than the cap of
[hop count](#hop-count), and otherwise returns to the origin.

Outside those conditions:

- **A lost record.** A message returning to a relay whose record has been
  replaced is new there; the search ends early, or wanders until the
  wrong-hop cap ends it.
- **A split.** A hand-over whose ACKs were all lost looks failed, so two
  copies search at once, each answered seen where the other has been. A
  copy ends where it meets the other held at a relay (case 4), where the
  message is done (case 1), at the origin, at a cap, or as a return to
  a parent that gave the child up and answers seen (case 6). Only the last
  can end the last copy.
- **Links that change** during the search, a parent's change of home
  channel among them: parts of the graph go unsearched.

### Bounds

| | |
|---|---|
| hand-overs per message | at most 2 097 152 that succeed ([hop count](#hop-count)); with no node moving, at most (c + 1)(R − 1) + c for a wrong-hop cap c and R relays reachable |
| a hand-over | at most 3.15 s: three attempts of 738.6 ms (500 ms of listen-before-talk, a 138.6 ms frame, the 100 ms ACK timeout) and the retry waits, 311 + 622 ms ([hand-over](#hand-over)); a channel that stays busy adds wait but no airtime |
| a neighbour that does not answer | at most 11 failed hand-overs, 33 frames, at a relay: until it leaves the table 390 s after its last heartbeat or answer, with bans of 1.58, 3.16, 6.3, 12.7, 25.3 and 50.6 s, 100 s in all, then of 61 s |
| a message held on one neighbour that does not answer | at most 14.2 s: two bans, 1.58 and 3.16 s, and three hand-overs; then the neighbour is demoted. One that answers this relay between failures holds it while its bans last ([bans](#bans)) |
| life | no bound by time on its way ([overload waits](#overload-waits)); then in its owner's delivery queue until its node takes it, for the delivery TTL at most ([delivery queue](#delivery-queue)), or in its node's inbox until the application confirms it, a reset losing it but for an install's reboot ([delivery queue](#delivery-queue), [receiving DATA](#receiving-data)) |
| cost of a search | each link between two relays at most two hand-overs that succeed from each end, a send and a return, or one frame and its seen answer; a split adds a round trip; the wrong-hop cap ends a search after 32 hand-overs away from its destination, by default (roadmap D36, D220, D290) |
| message records | at most 649 per relay, below |
| state per relay | the RAM budget of [implementation notes](node.md#implementation-notes) |

*Records.* A full send queue of 103 places (39 regular, 64 hop places),
each waiting one ban of 1.58 s, drains in 162.9 s. That time carries at
most 6 s + 9.83% × 162.9 s = 22.0 s of airtime
([duty cycle cap](#duty-cycle-cap)); a message costs at least an ACK
(18 bytes, 17.0 ms) and an empty DATA (29 bytes, 23.4 ms), 40.3 ms: at
most 546 messages. With the 103 held, whose records are never evicted:
649 (roadmap D42). A message waiting for a refuser is not among the held
([message records](#message-records)).

## Sleepy nodes

A sleepy node ([nodes](#nodes), roadmap D71) beats on its anchor's channel
([beats](#beats)), takes what its holder has for it in the window after
([delivery](#delivery)), and between its windows receives duty-cycled
([duty-cycled receive and the long preamble](#duty-cycled-receive-and-the-long-preamble)).

A sleepy node holds mail for nobody ([heard table](#heard-table),
[delivery queue](#delivery-queue)). It keeps the neighbour table and the
send queue, and forwards what it is given at once, long preamble to a
sleepy neighbour, short to any other. A carried relay keeps the mail it
holds and takes no new mail.

**Plugged in and unplugged.** At boot a node is sleepy or not by its power
(roadmap D71). A sleepy node plugged in is a relay at once:

- it leaves its anchor;
- its address has its own position ([addresses](#addresses)), or its
  first fix within a search's limit if that is far
  ([position](#position)); with no place it is a relay with no place and
  no address until a fix or a map point;
- it heartbeats as a relay once it has a place, on its home channel,
  which is its anchor's until it moves: the one at the change, telling
  its timing, at once or after a burst that goes, and its slots from its
  first ([heartbeat](#heartbeat)); with no place, a burst it began sleepy
  ends, and its first heartbeat is its first slot's, at its first place.

| | |
|---|---|
| a carried relay, or one with no place, unplugged, or a relay on battery that turns carried | sleepy at once (roadmap D152, D276) |
| a relay on battery whose battery is low | turns sleepy |
| a node its battery turned sleepy | relays again when its battery is high while it is fixed, after a reboot too (roadmap D261) |
| any node on external power | relays |
| a fixed relay that reboots on battery | a relay ([implementation notes](node.md#implementation-notes)) |

| | |
|---|---|
| battery low | a calibrated reading at or below 3.504 V, the cell's curve at 20 %, until one at or above the high level, or external power; from its boot at a node its battery had turned sleepy ([implementation notes](node.md#implementation-notes)) |
| battery high | a calibrated reading at or above 3.611 V, the curve at 30 % |
| reading | the cell's voltage, read on battery once a minute while the radio does not transmit |

How a reading is calibrated and the cell's curve: [the battery](node.md#the-battery).

**Turning sleepy.** A node about to turn sleepy takes no more mail, owns
nothing by position, and flushes every message in its delivery queue it
has not flushed before ([delivery](#delivery)), listening all the time
until each has had its attempt, or for a delivery TTL at most: a message
is flushed at most once while it is held. A hold of the button
([nodes](#nodes)) or external power ends the flush: the node relays
again, and what it flushed stays queued, delivered at its node's beats.
Then it is sleepy, carried or fixed as it was. It takes the strongest
relay it knows that holds mail as its anchor
([relay choice](#relay-choice)), or is in anchorless mode with none.

**Its place during the flush** has no owner. The node owns nothing by
position, and its neighbours, whether or not a heartbeat has told them it
is leaving, still count it as a relay that holds mail and is nearer the
place than they are, so none of them owns it either ([owner](#owner)). A
message addressed there is taken as any message to send on and its search
goes on: to the addressed node if it is a neighbour (a sleepy one with an
anchor with the long preamble, while the node spares the long frame;
[next hop](#next-hop)), else to the neighbour nearest the place, which
sends it on in turn, or back to the node, its parent, when it has no other
candidate. The search ends as any search does: at an owner, which the
place has again once a relay within the allowance hears the node sleepy,
dropped at the wrong-hop cap ([hop count](#hop-count)), or back at its
origin as no way ([return to parent](#return-to-parent); roadmap D300).

What the flush did not deliver it **hands on**: each message goes into its
send queue, oldest first, as a forward from here toward its address
received with its queued counts ([delivery queue](#delivery-queue)),
admitted ([send queue](#send-queue)) and routed ([next hop](#next-hop))
as any other, but that the node's anchor, while the node would hand its
own message there, is its one candidate
([a sleepy node's own message](#a-sleepy-nodes-own-message)); one that
finds no room waits in the delivery queue until a hand-over ends. Its
search starts here, with no parent: with no neighbour at all it waits for
one, routed again every 60 s, and with no candidate left, as when the
anchor returns it, it is dropped
([overload waits](#overload-waits); roadmap D31). A message from its own
application set aside for a full delivery queue
([receiving DATA](#receiving-data)) goes back into its send queue in the
place it kept, and is searched for from here as a sleepy node's own
([a sleepy node's own message](#a-sleepy-nodes-own-message)); one set
aside for the inbox stays so, as it ends here still.

### Relay choice

Every relay this section speaks of, heard, taken or kept, is one the
sleepy node shares a format with ([neighbour table](#neighbour-table)); a
heartbeat of its anchor with formats it shares none of is one that
leaves it (below; roadmap D295).

**First choice.** A sleepy node without an anchor takes the first fixed
relay it hears as its anchor, at once ([nodes](#nodes)); one whose boot
begins a burst ([heartbeat](#heartbeat)) takes none from its boot until
the burst has run, and then the strongest fixed relay it has heard. It
then stays awake a worst-case rotation and takes the strongest relay it
heard, without the margin below (roadmap D49, D254).

**Asleep.** A sleepy node keeps its anchor's neighbour entry whatever its
age, and wakes for the anchor's next heartbeat on its channel, at the time
the anchor's slots give ([heartbeat](#heartbeat)). Its **watch** for that
heartbeat is from as early as it can come to as late, and the node sleeps
again as soon as it hears it:

- The time expected is the anchor's slot on the node's home channel, by
  the last heartbeat of the anchor that timed its slots, heard in the
  watch or out of it.
- As early: the time expected less the unit and three times the clocks'
  drift since that heartbeat, 3 × 39 = 117 ms at most over a rotation
  (roadmap D52, D230). As late: the drift, the heartbeat's greatest
  lateness and the airtime of one with an update's section more.

A watch that ends without a heartbeat of the anchor that times its slots
is a **miss**. A heartbeat of the anchor that times its slots, heard in a
watch or out of it, ends the count of misses in a row. A **frame of the
anchor**, below, is any frame the node decodes whose sender is the anchor.

**A watch that widens.** After a miss the node's next watch is 1 s wider
than the watch above, half before it and half after, and after each
further miss in a row twice as much wider again: 1, 2, 4 s and so on. A
watch is never widened by a rotation of the anchor's or more: at the miss
where the next would be, the node listens for the anchor instead
(below). With the longest rotation, 195 s, the widest watch is 128 s
wider and the listen begins at the ninth miss.

When a widened watch closes as a miss, the node takes the strongest
relay that holds mail of those it has heard since the first of these
missed watches opened, without the margin below, unless it has heard a
frame of its anchor since then: an anchor whose slots moved, as at its restart, is
there, and the watch widens until it hears where they are.

With no relay heard and no frame of the anchor (roadmap D274), the node
begins to listen for the anchor 9 × 195 + 64 = 1 819 s after the last
heartbeat that timed the anchor's slots, and is in anchorless mode a
worst-case rotation later, 2 014 s, 34 minutes, each at most but for the
watches' late sides, a second or two. A node whose person
sends meanwhile asks by a burst ([heartbeat](#heartbeat)), and within 4 s
hands the message to a relay that answers
([a sleepy node's own message](#a-sleepy-nodes-own-message)). A burst
changes the anchor of no node that has one: with no frame of the anchor
heard, the relay that answered is taken when the next watch misses,
unless that miss begins a listen, as the second miss after a reboot
does (below), and a listen for the anchor goes on through a burst.

**A listen for the anchor.** The node listens a worst-case rotation, as at
its first choice, and keeps no watch meanwhile. A heartbeat of the anchor
that times its slots ends the listen at once. At its end the node keeps
the anchor if it heard any frame of it, and counts its misses from none,
by the timing it has; else it takes the strongest relay it heard that
holds mail; with none, it is in anchorless mode
([sleepy nodes alone](#sleepy-nodes-alone)). A node that hears its
anchor's other frames and not the heartbeats that time its slots so
keeps it, and listens a rotation in each 34 minutes.

**After a reboot.** A sleepy node that boots with a stored anchor
([implementation notes](node.md#implementation-notes)) takes it at once,
with no first rotation, and beats to it at once and once more within a
heartbeat interval. Then one of two things:

- Back from a reboot it closed for, with the time away measured within
  the slots' allowance and its anchor's slots timed in the kept table
  ([updates over the mesh](#updates-over-the-mesh), the install), it
  keeps its watches by that timing and begins no listen. Its first watch
  is widened as after a miss, half a second on each side (above), for
  the error of the time away.

  When that watch misses, the first miss since the boot, the rule of a
  widened watch that misses holds as at a second miss in a row. The boot
  stands for the first missed watch's opening, here and in each rule
  that reckons from it. So the node takes the strongest relay heard
  since the boot, unless it heard a frame of its anchor since then, and
  its next watch is wider still. The second miss since the boot ends the
  watches in the listen below, which then decides in place of that
  rule.

  Where the anchor is gone at the boot, a message of the node's own
  written then waits for it at most about 430 s, as no burst asks for
  another relay before a watch misses
  ([a sleepy node's own message](#a-sleepy-nodes-own-message); roadmap
  D297).
- After any other reboot it listens for the anchor at once, with no
  watch: a power-on, a brown-out, the watchdog's, a fault's, one it
  closed for whose time away is bounded only or errs beyond the
  allowance, and the reset button's. The reset button's keeps the
  watches only when pressed between the keeping of the tables and the
  boot, as they are then kept and the time away measured; pressed at any
  other time it keeps no table.

A stored anchor whose kept entry shares no format with the node is not
taken: the node listens as at its first choice. One with no kept entry is
taken, and the listen above decides by its heartbeats (roadmap D295).

A heartbeat of the anchor that times its slots ends the listen and keeps
the anchor; at a boot by a person the anchor's answer to the burst is
one.

The listen lasts 390 s, two worst-case rotations: an anchor's first slot
comes within T of its boot and its slot on the node's channel within 12 ×
T more, so its heartbeat there comes within 13 × 15 s and the lateness,
195.9 s, of its boot, and the listen hears it from an anchor that
restarts up to 194 s after the node, as in an update over the mesh. A
DATA the anchor addresses to this node in the listen shows the anchor
there and handing it mail: the listen then lasts at least a worst-case
rotation after it, so it ends at the later of 390 s and 195 s after the
last such DATA. The anchor's other frames, the ACKs of the node's own
hand-overs among them, keep nothing.

At the listen's end the node takes the strongest other relay that holds
mail of those it heard in the listen by a heartbeat that times its
slots, without the margin below; with none, it is in anchorless mode.

**Switching.** Whenever a node with an anchor hears a heartbeat of another
relay that holds mail, in its first choice's listen, in a listen for the
anchor, in a watch, a window or a burst, it moves to that relay only when
the relay has been heard over at least two heartbeats and its averaged
RSSI is at least 8 dB above the anchor's: 2σ of the difference at
σ = 4 dB. The ends above that take the strongest relay heard, of the
first choice's listen, of a widened watch that misses and of a listen for
the anchor, do so without this margin. An anchor with no neighbour entry,
as after any reboot but one the node closed for with the time away
known, which keeps the table
([updates over the mesh](#updates-over-the-mesh), the install), has no level to
compare: the node moves from it only as a listen decides.

**An anchor that turns carried or sleepy.** A node that hears its anchor's
heartbeat with the carried flag, a sleepy role (roadmap D71) or formats
it shares none of leaves it: at
once for the strongest other relay that is live in its table and holds
mail; with none there, it listens for the anchor at once,
and that listen keeps no anchor last heard so, whose own
heartbeats do not end it. A node already in its first choice's listen or
a listen for the anchor goes on, and that listen's end decides so. The
node's address changes as at any switch.

**A node with no place.** A listen for the anchor by a sleepy node with
no place that hears no relay that holds mail leaves it its anchor, unless
the anchor was last heard carried, sleepy or sharing no format: in
anchorless mode a node
hears relays only through their answers to its beats, and with no place
it sends none. The anchor stays not heard
([neighbour status](#neighbour-status)), and the node keeps no watch for
it: it sleeps two worst-case rotations from the listen's end and then
listens for the anchor again, and it goes on beating to it. This ends when a listen hears a heartbeat of the anchor
that times its slots or takes another relay that holds mail, or when the
node has a place. Meanwhile the node finds an anchor that comes back
within 585 s, about 10 minutes, and receives 195 s of each 585
([the battery](node.md#the-battery)). A node with no place whose anchor
turns carried or sleepy while it has heard no other relay that holds
mail is in anchorless mode with no place: it sends nothing and hears
almost nothing until a fix, one search in 9 h ([beats](#beats)).

### Beats

A sleepy node with an anchor heartbeats on its home channel, the anchor's:
a **beat**, with a sleepy role ([packet formats](#packet-formats)). Every
heartbeat it sends there is a beat, a burst's among them
([heartbeat](#heartbeat)).

Each beat comes a random half to one **beat period** after the last,
P = 300 s, half the delivery TTL: mean 225 s, 16 beats an hour, 230 ms of
airtime. A beat or a burst due while the node watches for its anchor's
heartbeat ([relay choice](#relay-choice)) goes when the watch has closed,
but a burst in a widened watch, which goes at once: its person waits.

| | |
|---|---|
| after choosing or changing its anchor | a beat at once and one more within a heartbeat interval, 5–15 s |
| after following its anchor to a new home channel ([channel moves](#channel-moves)) | one beat there at a random time within 0–15 s (roadmap D57) |

**To neighbours in anchorless mode.** A sleepy node whose neighbour table
holds any ([sleepy nodes alone](#sleepy-nodes-alone)) sends
each beat also on each channel they listen on, with the long preamble and
the role sleepy: a long heartbeat, 249 ms
([duty-cycled receive and the long preamble](#duty-cycled-receive-and-the-long-preamble)),
4.0 s an hour per channel (roadmap D58). It does so for a neighbour only
once it has heard that neighbour's anchorless beat, a burst's heartbeat
not counted, in two consecutive rotations of its beats: at least 300 s apart (half a rotation: 13 beats,
each at least half an anchorless beat period after the last) and at most
601 s (a rotation and a heartbeat's lag). It stops when the entry expires
([neighbour table](#neighbour-table)) or the neighbour is heard with the
role sleepy.

**The anchor's position.** A sleepy node that takes an anchor while it
knows no position ([position](#position)) asks the anchor for its status
([neighbour status](#neighbour-status)) after each beat it sends it, until
it takes an answer: the first after an ask whose sender is its anchor
then, whose flags' bit 0 is set and whose `address` agrees on both axes
with the short position it holds for the anchor. That `address` is the
anchor's position, and the node asks no more. Its first beat to the
anchor goes at once, the second 5 to 15 s later, the rest 150 to 300 s
apart (the table above), so an ask unanswered, or an answer lost or not
taken, is asked again within 300 s. An answer from an anchor whose place
changed since the heartbeat the node holds is taken after the anchor's
next heartbeat on the node's channel and the node's next beat, within
195 + 300 s. Its beats copy the short position of the anchor's
heartbeats, so it beats before it knows the full one.

**GPS.** A sleepy node with an anchor works by the anchor's position, once
it knows it: its address, the centre of its flat plane and the point it
rebuilds short positions near
([positions on the wire](#positions-on-the-wire); a node carried farther
while it hears no relay: open item O19). Until then its own messages go
to its anchor, or to a relay that answered its burst, which route them
([a sleepy node's own message](#a-sleepy-nodes-own-message)). It takes no
fix and runs no search unless it has no place and its anchor is not heard
([neighbour status](#neighbour-status)): a fix that comes while it hears
the anchor, of a search its heartbeat ends, is dropped. It measures
nothing of its motion and keeps the carried flag it had when it took the
anchor, or that its first fix gave it, until it is in anchorless mode or
a relay again ([position](#position); roadmap D80, D91). Its own position, the last by its own fixes, is where it stands
when plugged in ([sleepy nodes](#sleepy-nodes)).

Without an anchor a sleepy node searches when it enters anchorless mode
and once a delivery TTL while it stays so
([sleepy nodes alone](#sleepy-nodes-alone); roadmap D80). A node with no
place searches whenever it has no anchor or its anchor is not heard, but
not within the pause after a search that found nothing (below). A search
ends at the first fix that passes the checks ([position](#position)),
after 60 s, or when the node has an anchor it hears. A relay's GPS:
[a relay's GPS](node.md#a-relays-gps).

| | |
|---|---|
| search limit | 60 s: two of the 30 s frames that carry the satellites' orbits (IS-GPS-200) |
| after a search that found nothing | none for 9 h: 60 s at 29 mA is 0.48 mAh; once in 8.6 h keeps it within a tenth of the radio's 0.56 mA ([delivery](#delivery)), rounded up to the hour |
| between searches, and with none to make | standby, 20 µA (L76K hardware design, Table 2) |

A sleepy node with an anchor does not sweep the channels
([busy estimate](#busy-estimate)) or move its home channel by the busy
estimate.

### Heard table

A node that is not sleepy keeps the sleepy nodes with an anchor it hears
beat in its **heard table**:

| | |
|---|---|
| size | 256 entries, by ID: the sleepy nodes whose beats a relay on a roof can decode at the design density ([capacity and sizing](#capacity-and-sizing)). A roof's 2 dB of noise leaves 127 dB of the budget; a beat sent indoors loses a wall, 14.4 dB, and 25.2 dB in its first metre, and the 87.4 dB left reach 10^(87.4 / 36) = 268 m. The spread of 7.2 dB widens the mean area by e^(2 (7.2 ln 10 / 36)²) = 1.53, to 1.53 × π × 0.268² = 0.35 km², where 714 users a km² have 246 nodes. 256 holds them all even when every one beats on the relay's own channel (roadmap D300). The delivery queue is sized from it ([delivery queue](#delivery-queue)) |
| each entry | the node's home channel; until when it listens ([delivery](#delivery)); whether a delivery to it went unanswered since its last beat |
| kept | two beat periods, the delivery TTL, after the last frame heard from the node: a beat, its own DATA, whose `aux` also names its home channel ([packet sender](#packet-sender)), or its ACK of a delivery (roadmap D53) |
| when full | a newcomer takes the place of an expired entry, else of the one heard longest ago (roadmap D61). That node's messages then wait for its next beat, at most a beat period, 300 s, which takes a place again: a delay, no loss |

### Delivery queue

Kept by nodes that are not sleepy, up to 41 messages per node; a node that
turns sleepy keeps what it held only until it hands it on
([sleepy nodes](#sleepy-nodes)). 41 = ⌈256 × 23 / 144⌉: the heard table's
nodes, 23 texts a day each, 144 TTLs a day. 23 a day was the load it was
sized at, above the 13 to 16 the city carries with homes, so it holds
([capacity and sizing](#capacity-and-sizing)).

| | |
|---|---|
| age | counted from arrival in the queue |
| counts | its record's highest counts as it enters the queue ([message records](#message-records)), raised by every later copy ([receiving DATA](#receiving-data)); they outlive the record ([hop count](#hop-count)) |
| dropped | a message for a node: undelivered once it has waited the delivery TTL, or when its hand-over under way then ends. Of one that asks, the owner that queued it sends a not-there notice ([notices](#notices)); of any other, nobody is told. A return or a notice held for a sleepy parent is dropped by no age, but, nobody told, when its node leaves the heard table ([heard table](#heard-table)) or gives its place (below) |
| a message arriving at a full queue | a message for a node takes the place of the oldest return or notice held for a sleepy parent; a return or a notice for a sleepy parent, that of the oldest notice held there ([notices](#notices), Giving its place); never one whose hand-over is under way. With none, a message for another node is refused ([receiving DATA](#receiving-data)), a return dropped ([return to parent](#return-to-parent)) |
| **inbox** | every node, sleepy or not, keeps the messages for its own application, 23 of them, each until the application confirms it ([receiving](phone-link.md#receiving)). None makes way, whatever its age: a message for a full inbox is refused ([receiving DATA](#receiving-data)); how soon a board's mailbox frees a place: `bark-fw/README.md`, Mailbox |
| a message set aside ([receiving DATA](#receiving-data)) | takes the first place that comes: in the delivery queue one freed; in the inbox one a confirmation frees. A DATA from the air is taken only for a place beyond it, so none is ACKed for a place the set-aside message then fills |

**The cost of the age.** The drop loses only messages their node would
have taken later; the notices add no loss, as a drop that sends none
loses as many. In the simulator (`docs/arrival-confirmation-2026-12-18.md`),
in the district of 4 km² at 23 texts a user a day, 8 seeds, texts not
delivered rose from 510 to 636; the share of texts delivered fell by
0.35 points a seed (standard deviation 0.24). Without the drop, 114
delivered texts, 0.32 %, had waited longer than the delivery TTL, a
median of 885 to 2 014 s by run. At twice and three times that load, 2
seeds each, they were 0.35 and 0.30 %; in the city of 28 km² with 20 000
people, at the rate "Capacity and sizing" gives and three times it, one
run each, 0.61 and 0.55 %. No run dropped or refused a message for a
full delivery queue; in the district the mean held fell from 0.52 to
0.28.

The case the age gives up: a person without a home whose node is out of
reach for more than ten minutes gets none of the texts sent meanwhile;
each sender that asked is told ([notices](#notices)) and may send again.
A home keeps messages for a person who is away
([mailbox](phone-link.md#mailbox)); a text to a contact with a home goes
there once their address is a minute old
([mailbox](phone-link.md#mailbox), Where a text goes). In the simulator,
with a fifth of the sleepy nodes without a home away 1 to 3 hours and
back at the same place, 69 and 82 % of the texts sent to them meanwhile
were delivered on their return without the drop, 4 % with it, and the
senders of 74 and 84 % of those lost were told (the district at 23 texts
a user a day, 2 seeds of 16 500 s).

A queued message goes to the send queue one per node at a time, oldest
first: when it arrives, when the node beats, when the node takes the one
before, and whenever a hand-over ends and leaves room in the send queue
([delivery](#delivery)). In the node's window it needs
a place in the regular room ([send queue](#send-queue)) and, in the
bucket, its own frame and the reply reserve, not the airtime of everything
queued (roadmap D55). One the bucket cannot fit yet goes the moment the
bucket will. One whose node has stopped listening by the time its
hand-over would start waits for the next beat. A failed delivery counts no
failure against anyone.

**A neighbour about to turn sleepy.** A message refused by a neighbour
whose last heartbeat told it leaving, where the message may end
(addressed to it or to a position it may own; [next hop](#next-hop)),
waits in the queue for that neighbour. It takes a place as any queued
message but is not dropped by age: its wait ends with the neighbour's
next heartbeat or its entry. Once its
heartbeat tells another role, or its entry is gone, the message goes
into the send queue as a forward received with its queued counts, and is routed as
any. Where the queue has no place, at a sleepy node, and at a node about
to turn sleepy, which takes no more mail ([sleepy nodes](#sleepy-nodes)),
it goes round as any refused message (roadmap D186).

**Delivered messages.** The owner remembers the long IDs of 41 delivered
messages ([packet formats](#packet-formats)) and ACKs a repeat without delivering
it twice. When it needs the place, it forgets the one delivered or last
repeated longest ago; time alone forgets nothing.

### Delivery

A message that reaches the owner of its position ([owner](#owner)) and is
for another node waits in the owner's delivery queue
([delivery queue](#delivery-queue)); while the owner hears that node beat,
it is the node's **holder**. The last hop is not fresh work
([receiving DATA](#receiving-data)).

An owner's delivery has the node's ID in `dst_hop` and `dst_id`; a
return held for a sleepy parent ([return to parent](#return-to-parent))
has it in `dst_hop` and keeps its message's `dst_id`. Either goes as DATA
on the node's home channel from the heard table, ordinary preamble in the node's
window; the node answers with an ordinary ACK ([the ACK](#the-ack)). A
delivery goes through the send queue as any hand-over
([hand-over](#hand-over)), first ([send queue](#send-queue)). A hand-over waiting between
its attempts, for the channel, a retry or the bucket, steps aside for it,
keeps its place, and is routed again when its turn comes, with fresh
attempts.

**The window.**

| | |
|---|---|
| after each beat the holder hears | the node listens 3.39 s: an attempt the holder may have under way, 238.6 ms (a full frame and the ACK timeout), and one hand-over with all its attempts and retry waits, 3.15 s ([retry wait](#retry-wait); roadmap D50) |
| after each DATA or notice ([notices](#notices)) the node takes | it listens one hand-over more, 3.15 s; the holder sends the next message for it then |
| end | a hand-over's time with no DATA for it: back to duty-cycled receive |
| the holder's bucket | once it would keep the next message past the hand-over, the node leaves its window and the rest wait for its next beat ([duty cycle cap](#duty-cycle-cap)) |
| a delivery unanswered | marks the node out of its window; its messages wait for its next beat |

**Outside the window, with the long preamble.** A message for a node the
holder hears, outside the node's window, goes at once as DATA with the
long preamble
([duty-cycled receive and the long preamble](#duty-cycled-receive-and-the-long-preamble)),
the node's oldest first and one at a time, while the holder spares the
long frame ([next hop](#next-hop)). Once the node has taken one, it
listens a hand-over more, and what follows goes with the ordinary
preamble. One that goes unanswered marks the node out of reach, and its
messages wait for its next beat (roadmap D112).

**Power.** A sleepy node with an anchor listens 3.39 s after each beat,
3.15 s after each message it takes, and about a second a rotation for its
anchor's heartbeat; its radio draws 0.56 mA at 23 texts a user a day in
the simulator, and without an anchor at most 0.61 mA. The microcontroller is
not counted (roadmap D47, D48, D50, D58, D92). How long a cell lasts:
[the battery](node.md#the-battery).

**Outside the windows.** After the deliveries above, one at a time:

- **The flush.** Once it is to turn sleepy
  ([sleepy nodes](#sleepy-nodes), roadmap D71), a relay sends each message
  in its delivery queue it has not flushed before once, as DATA with the
  long preamble on the channel its node listens on, from the heard table,
  else the neighbour table, else its own home channel: one attempt,
  through the bucket as any send. A message whose ACK comes is done; the
  rest go at their nodes' beats until the relay turns sleepy and hands
  them on, or stay queued if the leave ends without the turn
  ([sleepy nodes](#sleepy-nodes), Turning sleepy). A full queue is 41 × 372.8 ms =
  15.3 s of airtime.
- **A node heard as a relay.** A holder that hears a heartbeat that tells
  a relay from a node it holds messages for, carried or not, sends them at once, one after the other, ordinary preamble, on the
  home channel the heartbeat names (roadmap D66). Each is done on its ACK;
  unanswered ones wait for the node's next heartbeat or beat heard.

### A sleepy node's own message

A sleepy node with an anchor hands its own message to the anchor while the
anchor is live, with count 0 ([hop count](#hop-count)), and otherwise to
its next hop as any node does ([next hop](#next-hop)). To a node that
has missed its anchor's last heartbeat, listened for it in vain, or
listens for it ([relay choice](#relay-choice)), and has heard no frame of
it since the first missed watch opened, the listen in vain ended or the
listen began, the anchor is a last resort: a relay that answered its
burst takes the message. A node without
an anchor sends as a relay does ([sleepy nodes alone](#sleepy-nodes-alone);
roadmap D46). The anchor takes it only as fresh work
([receiving DATA](#receiving-data); roadmap D31, D34), and the node takes
a message from its application only while the anchor is not banned.

| | |
|---|---|
| refused | back to the application with the wait the refusal asks ([bans](#bans)); the node takes no message of the application's until that wait is over ([addresses](#addresses)) |
| unanswered | tried again until taken: after 60 s, doubled for each unanswered hand-over to that anchor in a row up to the delivery TTL, 600 s, or when the anchor's ban ends if later. The wait is for the anchor that did not answer: taking another anchor, or leaving it for none ([relay choice](#relay-choice)), ends it (roadmap D54, D273) |
| no live neighbour left | back to the application, no neighbour ([receiving DATA](#receiving-data)) |
| returned by the anchor | its search found no way: back to the application, no way ([return to parent](#return-to-parent)) |

### Sleepy nodes alone

A sleepy node that hears no fixed relay it shares a format with
([neighbour table](#neighbour-table)) in its first rotation
([channel at boot](#channel-at-boot)), or that gives its anchor up for
none ([relay choice](#relay-choice)), is in **anchorless mode**:

- it forwards at once what it is given;
- its address is its own position, which it owns; with no place it has
  none ([addresses](#addresses), [receiving DATA](#receiving-data));
- a DATA for it does not wait for a beat.

It receives duty-cycled and has no window: every frame to it carries the
long preamble. It keeps the home channel it has, its last anchor's or the
one it chose at boot; it does not sweep or move.

It beats with the role anchorless and the long preamble, each
beat a random half to one **anchorless beat period** after the last, on
the next channel of the rotation each time ([heartbeat](#heartbeat)),
naming its home channel in its first byte. The period is the delivery TTL
over the 13 channels, 600 / 13 = 46.2 s; mean interval 34.6 s, 26 s of
airtime an hour.

For the delivery TTL, 600 s, after it enters anchorless mode a node takes no
message from its application ([receiving DATA](#receiving-data)): the 13
beats in which every neighbour in anchorless mode beats once on the node's
home channel (roadmap D244).

A node in anchorless mode is a next hop like any other
([next hop](#next-hop)), and a relay that hears an anchorless beat answers
it if the two share a format ([heartbeat](#heartbeat)). At the first relay it may take
([relay choice](#relay-choice)) the node anchors
as any sleepy node does and leaves anchorless mode.

## Notices

A message may ask that its origin be told what became of it: the **ask**,
a bit of its DATA's first byte ([packet formats](#packet-formats)), set
by the origin's application. A node never sets or clears it itself:
every DATA of the message it sends, forward, return or delivery, carries
the ask as the node received it. The message's ID does not hash the ask, so a
node keeps it with each copy it holds: in the send queue, in the
delivery queue, and across an install's reboot
([updates over the mesh](#updates-over-the-mesh), the install). The
origin is told by a **notice**, a frame
([packet formats](#packet-formats)) of one of two kinds (roadmap D316):

- an **arrived notice**: the node the message is addressed to took it, a
  person's node, or their home, which keeps it for them
  ([mailbox](phone-link.md#mailbox)). It does not say that a person has
  read it.
- a **not-there notice**: the owner that queued this copy for its node
  ([delivery queue](#delivery-queue)) dropped it, after a delivery TTL in
  which the node did not take it, or for want of a place. It does not say
  the message failed: the node may have taken it unheard or refused it
  ([receiving DATA](#receiving-data)), and another copy may have arrived
  or yet arrive.

A missing notice says nothing.

**Where one begins.** For a message that asks, a node begins an arrived
notice as the ACK comes by which the node the message is addressed to,
its `dst_id`, takes a hand-over of it from this node, forward, return or
delivery ([delivery](#delivery); [the ACK](#the-ack)). A refusal or a
seen answer begins none. It begins a not-there notice as it drops
undelivered a message for another node that it holds, or would hold, in
its delivery queue ([delivery queue](#delivery-queue), [owner](#owner)),
in a flush as at any other time ([sleepy nodes](#sleepy-nodes), Turning
sleepy). A node whose record of the message has gone, or holds neither a
parent nor a sender ([message records](#message-records)), begins none.
A notice that begins at the origin ends there, its application told.
Elsewhere a node begins one only where it has the place a notice it
passes on would take (Taking one); a node about to turn sleepy, which
takes no more mail, has none for a sleepy parent.

**The record.** A record's **notice** ([message records](#message-records))
is none, not there or arrived. It only moves forward, from none to either
kind and from not there to arrived; a node begins, passes on or ends a
notice only if it moves its record so, and moves it as it does. An
arrived notice may follow a not-there one, as another copy may have
arrived; never the reverse. So a node sends at most one notice of each
kind for a message. An arrived notice that comes to a node where the
not-there notice of its message waits ends that one, unless its
hand-over is under way, and takes its place in a full queue. A notice
changes nothing else in a record.

**The ID.** A notice's own ID is its message's long ID with the
notice's kind, 13 for arrived and 14 for not there
([packet formats](#packet-formats)), XORed into the lowest byte of the
32-bit message ID; its ACK ([the ACK](#the-ack)) carries that 32-bit ID.
So a message and its two notices have three IDs: an ACK carries only the
ID, and a notice and a return of the same message may be owed an ACK by
the same neighbour at once.

**The way back.** A notice is routed as a return
([return to parent](#return-to-parent)), the parent its only candidate;
an untried neighbour never takes it forward, and refused, it waits the
told wait and goes to the parent again. It waits in the regular room of
the send queue ([send queue](#send-queue)), or, for a sleepy parent, in
the delivery queue, under every rule of a return held for a sleepy parent
but that of its place (below). In choosing what to send it counts as
having travelled no hop, and at the gate as one queued for its parent
([send queue](#send-queue)).

**Giving its place.** A notice waits only while nothing else needs its place.
One in the regular room gives it up to a packet that finds the room full
and no hop place it may take ([send queue](#send-queue)); one held for a
sleepy parent, to a message for a node, a return or another notice that
finds the delivery queue full ([delivery queue](#delivery-queue)). Of
those that may, the oldest gives it up, the first this node took or
began, never one whose hand-over is under way. In the regular room a
packet offered takes the place as the node decides to take it: the
notice gives it up then, not once the ACK has gone
([the ACK](#the-ack)), and is lost even if the ACK never goes. The notice given up is lost, nobody told; its record's notice
stays where it moved, so no other notice of that kind goes from here. An
arrived notice that ends the not-there notice of its message (The record)
takes that one's place before any other, ending it as it is taken. So a node lacks a place for a packet, or for a notice
it would begin or pass on, only where no notice waits there or the bucket
is short, and two nodes whose rooms are full of notices for each other
take each other's rather than refuse them while both stand.

**Taking one.** A node acts on a notice whose `dst_hop` is its own; of any
other it notes what it notes of a DATA, `home` standing for `aux`
([packet sender](#packet-sender)). It answers as it answers a DATA
([the ACK](#the-ack)). One it would pass on, its record holding a parent
and the notice moving the record forward, it takes only for a place: in
the regular room, with the bucket holding the reply reserve, the frame,
its ACK and everything queued, as for a packet to send on
([send queue](#send-queue)), never a hop place and not by the gate; for a
sleepy parent, a place in the delivery queue that a return held there
would take; in either, the place a notice waiting there gives (Giving its
place). Without one it refuses for want of room ([bans](#bans)). Any
other notice it takes, and the notice goes no further:

- at the origin, whose record names which of its application's senders
  sent the message ([message records](#message-records));
- where it ends, nobody told: no record of the message is left, the
  notice would not move the record forward, its parent is a sleepy node
  this node does not hear beat or holds no mail for
  ([return to parent](#return-to-parent), A sleepy parent), or the record
  has neither a parent nor a sender, as for a message handed on after a
  flush ([sleepy nodes](#sleepy-nodes), Turning sleepy) or released from a
  wait for a refuser ([message records](#message-records)).

Once its ACK has gone the node moves its record and passes the notice on,
or, at the origin, tells its application the message's long ID, the
notice's kind and the message's sender ([sending](phone-link.md#sending),
Notices). A sleepy node takes one in its window as it takes a DATA
([delivery](#delivery)).

**Losses and figures.** A notice is lost where a return is: a hop
unanswered and its parent demoted or gone, a sleepy parent its relay does
not hear beat, no place in a delivery queue, a record replaced, any reset
but an install's reboot ([updates over the mesh](#updates-over-the-mesh),
the install); and where it gives its place (Giving its place). Nobody is told. A message lost before any delivery queue
held it, as at the wrong-hop cap ([hop count](#hop-count)), or that its
node refuses while it is a relay, has no notice at all. In the simulator,
at 23 texts a user a day with every message asking, as measured on
2026-12-18 (`docs/arrival-confirmation-2026-12-18.md`):

| | a district of 4 km², 762 relays, 2 857 people; 3 runs | 16 km², people walking between stops; 1 run |
|---|---|---|
| delivered texts whose arrived notice reached the sender's node | 0.86 | 0.77 |
| arrived notices for texts that had not arrived | 0 | 0 |
| from the text's arrival to its arrived notice at the sender's node: median, 9 in 10, 99 in 100 | 122 s, 295 s, 1 142 s | 129 s, 393 s, 1 217 s |
| texts not delivered, not told, that no delivery queue held | | 362 of 416, most dropped at the wrong-hop cap |

Most senders are sleepy nodes, so a notice waits at the anchor for the
sender's next beat, up to a beat period, 300 s ([beats](#beats)). In the
district at 23 texts a user a day, 8 seeds, the senders of 184 of the 636
texts not delivered got a not-there notice, a median of 714 to 933 s
after sending by run ([delivery queue](#delivery-queue), The cost of the
age). In the runs of that paragraph without nodes away, 107 of 961
not-there notices, 11 %, named texts that were delivered: the node took
the text and no ACK of it was heard, or another copy arrived and its
arrived notice was lost; none came of a full inbox. Of the delivered
texts whose arrived notice never came, about 40 % were lost to a parent
that did not answer, 40 % at a sender's first relay that heard its burst
but not its beats
([a sleepy node's own message](#a-sleepy-nodes-own-message)), and 15 %
were still on their way at the end of the run.

## Capacity and sizing

The figures the sizes above derive from, for a city the size of Kyiv:
≈840 km², ≈400 km² built-up, ≈3 M people, 300 000 of them users, each
with a sleepy node. Orders of magnitude.

**How far a frame takes the channel.** A frame takes a listener's channel
where its power there exceeds the listener's noise by 4.7 dB, the power
that lifts a reading by the busy estimate's 6 dB
([busy estimate](#busy-estimate)); the **busy share** of a channel is the
time it is so taken. A listen-before-talk also defers to a preamble
detected down to sensitivity ([heartbeat](#heartbeat)), about 5 dB
lower. The figures:

| | | source |
|---|---|---|
| transmit power | +10 dBm ERP | [regulatory limits](#regulatory-limits) |
| path loss | 25.2 dB at 1 m, free space at 434 MHz, and 36 dB a decade of distance | the exponent that makes 750 m in the street the reach of the 129 dB budget, +10 dBm to −119 dBm ([physical layer](#physical-layer)) |
| a wall | 14.4 dB at each end indoors | what leaves 300 m indoors in the same budget |
| roofs | 21.4 dB less between two roofs, 10 dB less between a roof and the street | 21.4 dB makes the hearing radius 3 km; 10 dB from one roof heard on a shore 1.5 km away (`scenarios/s4-capacity.toml`) |
| spread about the mean | log-normal, 7.2 dB: shadowing 6 dB and fading 4 dB | the simulator's choice; to be measured |
| noise | −116.5 dBm, the thermal noise of 125 kHz, −123 dBm, and the noise figure the datasheet's sensitivity implies, 6.5 dB; above it the place's own: 2 dB on a roof, 3 dB in the street, 10 dB indoors, each node spread by 6 dB | the place's noise is the simulator's choice; to be measured |
| the next channel | 18 dB down, the one after 30 dB | boards on a desk, at strong levels (`docs/simulator-realism-2026-12-09.md`, piece 5); to be measured at field levels |

These give a frame's **heard area**: the area around a listener over which
a sender's frames take its channel, the spread and the two channels on
each side counted, in km²:

| sender ↓ listener → | on a roof | in the street | indoors |
|---|---|---|---|
| on a roof | 11.7 | 2.6 | 0.07 |
| in the street | 2.7 | 0.72 | 0.07 |
| indoors | 0.12 | 0.11 | 0.011 |

A frame from a node indoors takes the channel over a few hundred metres;
one from a roof over 2 km. A listener's **heard load** G is the sum, over
the senders around it, of their density, their share of time on air and
their heard area, over the 13 channels; the busy share is 1 − e^−G, as
frames overlap at random. A channel stays usable while its busy share is
under ≈35 % (G ≈ 0.43), with listen-before-talk.

**The city.** Per km² of the built-up city, as the simulator's city
(`scenarios/s4-capacity.toml`) has it:

| | per km² | on air |
|---|---|---|
| relays on roofs, one in a square of 250 m | 16 | heartbeats, 14.4 ms every 10 s ([heartbeat](#heartbeat)), and the texts' long hops |
| relays in the street or on a windowsill | 7.7 | heartbeats |
| homes ([mailbox](phone-link.md#mailbox)), fixed relays indoors, one for three users, 70 % of users homed | 167 | heartbeats |
| users' sleepy nodes, indoors | 714 | beats, 16 an hour of 14.4 ms and a section an hour, 238 ms an hour ([beats](#beats)) |

**What every channel carries before any text.** The heard load of
heartbeats and beats:

| listener | relays on roofs | in the street | homes | sleepy nodes' beats | in all |
|---|---|---|---|---|---|
| on a roof | 2.07 % | 0.23 % | 0.22 % | 0.04 % | **2.6 %** |
| in the street | 0.46 % | 0.06 % | 0.21 % | 0.04 % | 0.8 % |
| indoors | 0.01 % | 0.01 % | 0.02 % | 0.00 % | 0.04 % |

A relay on a roof hears the most and binds first.

Mailbox fetches come not with each text but when people stop somewhere
([mailbox](phone-link.md#mailbox), When the app fetches): for each
homed user 12 a day in the simulator's district, where one person in
five walks 1 km and stays an hour, and 15 over the whole city model in a
trial of the rules before the code; 20 on 4 km² and 24 on 16 km² on a day
when everyone walks every three hours. They are counted with the mail,
below.

**What a text costs.** A hop between roof relays, a 129-byte DATA
(74.6 ms) and its ACK (17.0 ms), takes 1.07 s·km² of a roof's channel; a
hop sent indoors, 0.011 s·km². A text's cost at a roof is the sum over
its frames: 16 s·km² in the mean, as the simulator measures over 28 km²
with a wrong-hop cap of 64 (`docs/capacity-2026-12-13.md`; roadmap
D290).

**The capacity.** The rate of texting the city carries is a result of the
figures above, not a requirement. A roof's channel reaches 35 % busy when
the texts take G = 0.43 − 0.026 for heartbeats and beats = 0.404 of it:
13 × 0.404 / 16 s·km² = 0.328 texts a second for each km². Over the
city's 714 users a km², above, that is 0.328 × 86 400 / 714 = 39.7 texts
a user a day. Each text a user sends a day so adds
714 / 86 400 × 16 / 13 = 0.0102 to a roof's heard load. A text in a
100-byte payload holds 39 to 52 bytes: the app's encryption and header
take 48 to 61 ([the payload](phone-link.md#the-payload)).

**The mail.** A text to a person's home goes to the home, and on from it
to wherever its person last fetched from ([mailbox](phone-link.md#mailbox)).
A text read through a home cost, besides its way to the home, 1.39
fetches, 1.38 summaries and 1.55 sendings of the item, as one sent on to an
address its person has left goes again in a later round, in 16 km² of the
simulator's city on a day when everyone walks half an hour every three
hours. Measured as
heard load at a roof, with 70 % of users homed and 23 texts a user a day,
the mail took m times what the texts took
(`docs/mail-by-itself-2026-12-17.md`):

| world | texts | fetches | replies | m | in all, with 0.026 for heartbeats and beats |
|---|---|---|---|---|---|
| a district of 4 km², one person in five walking 1 km and staying an hour; 3 runs | 0.081 | 0.019 | 0.106 | 1.54 | 0.232 |
| a district of 4 km², everyone walking every three hours; 3 runs | 0.095 | 0.044 | 0.161 | 2.16 | 0.326 |
| 16 km² of the city, everyone walking every three hours; 1 run | 0.179 | 0.086 | 0.274 | 2.01 | 0.565 |

A smaller world counts fewer of the senders a roof hears, which is why
its texts take less than the full city's 23 × 0.0102 = 0.234. As the mail
follows the texts, each text a user sends a day takes
0.0102 × (1 + m) of a roof, and the channel stays usable to
39.7 / (1 + m) = 13 to 16 texts a user a day:

| | texts a second for each km² | for 28 km², the area within the hearing radius | the built-up city, ≈400 km² | a user a day |
|---|---|---|---|---|
| texts alone | 0.33 | 9.2 | 131 | **≈40** |
| with homes, the mail as in the first district (m = 1.54) | 0.13 | 3.6 | 52 | **≈16** |
| with homes, the mail as in 16 km² (m = 2.01) | 0.11 | 3.1 | 44 | **≈13** |
| with homes, the mail as in the second district (m = 2.16) | 0.10 | 2.9 | 42 | **≈13** |

So the dense city carries about 40 texts a user a day sent straight to
where people are, and 13 to 16 with 70 % of users homed and people
moving. The 16 km² run at 23 a day, 0.565, is over 0.43 as measured.
In a trial of the rules before the code, fetching only when a person
asks gave 0.26 on that day, the standing load included, only because it
read a quarter of the mail. How the rate
carried with homes can be raised is open ([open items](#open-items),
O29). The simulator's scenarios text at 23 a user a day, a load the
figures in this specification were first sized at.

**Notices.** A text asks for notices ([notices](#notices)); an arrived
notice costs on each hop back a 21-byte frame, 19.52 ms, and its ACK,
17.0 ms. The rates above count no notices. In the simulator at 23 texts
a user a day, in the district of 4 km² (3 runs) and in 16 km² with people
walking between stops (1 run), with every message asking, fetches and the
mailbox's replies too, arrived notices took 2.20 % and 2.13 % of all
airtime, 6.6 % and 5.1 % of what the texts' own frames took
(`docs/arrival-confirmation-2026-12-18.md`). Asked for texts alone, as
the app does, they would take about 1.65 % of all airtime, 4 to 5 % of
the texts' own (estimated from a trial that limited a smaller frame to
texts). Not-there notices took 0.007 to 0.046 % of all
airtime in the runs of "Delivery queue", The cost of the age, one figure
a run, and 0.19 % in its two runs with nodes away for hours.

**Loads that come with events**, counted in no figure above, each with
its cost:

| event | airtime |
|---|---|
| a burst ([heartbeat](#heartbeat)), begun by a person | 13 heartbeats over the 13 channels, a relay's with their timing, 15.68 ms each, 204 ms, a sleepy node's 14.4 ms each, 187 ms; and a 15.68 ms answer from each relay that hears it, on the node's home channel |
| a status ask and its answer ([neighbour status](#neighbour-status)): the app's, and a sleepy node's that knows no position, after each beat until answered | 15.68 + 28.48 ms; the frame to a sleepy node with the long preamble, 249.92 or 262.72 ms |
| a node in anchorless mode ([sleepy nodes alone](#sleepy-nodes-alone)) | 26 s an hour of beats over the 13 channels, and 4.0 s an hour on its channel from each sleepy neighbour that hears it ([beats](#beats)): with 9 such neighbours about 60 s an hour, about 250 times an anchored node's beats. It anchors at the first relay it hears, so it is a node out of the relays' reach, heard by few; how many there are the specification does not set |
| phones back in reach after an outage of 10 minutes or more ([mailbox](phone-link.md#mailbox), When the app fetches) | each homed person's app fetches at once: about 2 000 fetches in the 4 km² district above, 500 a km², each answered by a summary and up to 32 items. Nothing spreads them; the harm is bounded where every message is: a node takes its phone's message only when ready ([sending](phone-link.md#sending)) and its bucket allows ([duty cycle cap](#duty-cycle-cap)), a relay with no room refuses with a time to wait ([receiving DATA](#receiving-data), [bans](#bans)), and the message waits at its origin ([overload waits](#overload-waits)); a home sends its replies one at a time through its send slot |
| an update spreading ([updates over the mesh](#updates-over-the-mesh)) | pieces of 138.6 ms: on a channel, from the relays at home there together about one a pace, 13.86 s, or one a gap, 4.16 s, from one alone, and one a pace from each relay that streams there from elsewhere; while a sleepy node gathers, a section of 7.68 ms in every beat |

## Updates over the mesh

A node given a new firmware image, by a phone or over USB, passes it to
the relays around it, a piece at a time. The protocol carries the pieces;
making them, storing them and checking signatures are the node's firmware
(`core-interface.md`, Application). A node's firmware chooses whose images
it takes.

The section and the piece are read in every format
([packet formats](#packet-formats)): a node that shares no format with
any neighbour gathers as any other, a sleepy one once it is a relay, as it
takes no anchor then ([relay choice](#relay-choice)). Gathering also needs
the image's own form, which no packet format covers: the header, the
block table and its hash, the blocks, the signature's scheme and a key
the node holds (below). A change to any of these spreads over two
releases (`docs/compatibility-2026-11-22.md`); a node that missed the
first takes the second only from a phone or over USB (roadmap D295).

**The image.** A version names one image, and the mesh names an image by
its version. What travels is the image as packed, its 256-byte header and
then its bytes, in **blocks** (`bark-image`, `pieces.rs`). The header's
first 80 bytes are what its signatures cover (`bark-image`, `lib.rs`,
`sign.rs`):

| Bytes | Holds |
|---|---|
| 0–3 | `bark` |
| 4 | format, 2 |
| 5–7 | zero |
| 8–11 | version, little-endian, raised with every image |
| 12–15 | the image's length in bytes, little-endian |
| 16–47 | SHA-256 of the image (FIPS 180-4) |
| 48–79 | SHA-256 of the entries of its block table over the mesh (below; `bark-image/src/pieces.rs`, `table_hash`) |
| 80–209 | two slots of 65 bytes: a byte naming the key, 1 to 255, then an Ed25519 signature (RFC 8032) of bytes 0–79; a slot whose first byte is 0 is empty |
| 210–255 | zero |

A reader does not check that bytes 5–7 and 210–255 are zero; over the mesh
the header in block 1 must match the proof's whole (below).

The blocks:

| block | content |
|---|---|
| 0, the block table | the header's bytes 0–79, then one signature of them, 64 bytes, that of the key the section names (below), then the **entry** of each other block, the first 8 bytes of its SHA-256: 144 + 8 × (blocks − 1) bytes, one piece up to 13 blocks, two up to 44, three up to 48; its last piece is padded with zeros |
| 1 and on | the packed image in blocks of 64 pieces of 247 bytes, the last block shorter and its last piece padded; block 1 begins with the header, and its entry hashes it from the header's end |

Each block is sent as up to 255 coded pieces; any 64 distinct ones of a
block, or as many as it has, give it back (Reed-Solomon over GF(2⁸),
`code.rs`). Blocks decode and fail alone. An image has at most 48 blocks,
the table's among them: 47 blocks of packed image, 743 KB, which
`bark-fw/scripts/image.py pack` enforces.

Over the mesh an image carries one signature, that of the key its
holder's section names: of the keys the holder's firmware holds, the first
under which a signature of the image verifies. The header in block 1 is
the image's with that signature alone: bytes 0–79, the key's byte and the
signature in the first slot, then zeros. Every byte of block 0 and of that
header is then checked, and a node passes on the bytes it took. A hearer
that holds only an image's other key takes that image from a phone or over
USB.

**The proof.** Block 0 proves the image by itself: the signature covers
the SHA-256 of the table's entries, which is why block 1's entry leaves
the header out. When a block 0 has decoded, the node's firmware checks
(`bark-image`, `pieces.rs`, `check_proof`) that:

- the header's 80 bytes are of the version sought, or the one its store gathers, and above the one the node runs;
- their length gives that image's blocks;
- the signature verifies under the key the image is named with, which the node holds;
- their table hash is that of the entries;
- the padding is zero.

A block 0 that passes is the image's **proof**. Every other block is
checked against its entry, and the header in block 1 against the proof's:
its 80 bytes, its key and its signature, as above. A relay offers only
an image it has proven (below), so a block fails by a piece that is not
the image's. A block from 1 that fails is taken again from its first
piece. A block 0 that fails ends its seek (rule 1), its pieces dropped. A node
whose blocks fail their check twice logs that two builds may carry one
number. The firmware checks the table hash of an image staged from a
phone or over USB as it checks the image's hash, and that of the image it
runs before it serves it.

A node **holds** a block once it has decoded and passed its check. It
serves the blocks it holds of an image whose proof it holds, whether or
not it holds the whole image. A block that failed is never served.

**Seeking and gathering.** A node **gathers** at most one image, always
one whose proof it holds: its store keeps the image's blocks, block 0
among them. Beside it a node **seeks** at most one image: it takes only
that image's block 0, whose pieces its firmware keeps in memory, three of
247 bytes at most, until it seeks another image or they fail the proof.
A seek uses no store. When and what a node seeks is rule 1 below.

**What a node tells.** A heartbeat may carry a **section** after its first
13 bytes ([packet formats](#packet-formats)), 7.68 ms more: the version
the node runs, one image, and how much of that image the node holds, as
it stands when sent. The image is the one it seeks, else the one it
gathers, else the one it holds whole. A seek's section tells no block
held, `complete` 0, which no gather's does, and the pieces of block 0 the
node has. A node that knows
neither the version it runs nor an image tells no section.

A relay's heartbeats carry the section in a **rotation of sections**: once
on each channel, at its next slot heartbeat that goes there. A rotation of
sections starts:

- at boot;
- when the version it runs, the version of the image its section names
  or its blocks held changes;
- an hour after the last;
- in answer to a neighbour that **lags**, one whose section names neither
  an image nor a version run as new as the image the relay streams: at the
  relay's next slot heartbeat, unless a rotation of sections began within its
  own last rotation of heartbeats.

While a relay seeks, every slot heartbeat it sends carries the
section. While it gathers, every
slot heartbeat it sends on the home channel of its **helper** carries
it too (roadmap D158). The helper is the relay it last took a piece from; before
its first piece, or once that relay has left its neighbour table, the best
holder it hears. A piece does not name its
sender: the node takes for it a relay it hears that holds that block, one
at home on its own channel, else the one that holds the most blocks from
the first, then the lowest ID. A sleepy node's beats, but a burst's,
carry the section for one beat after a change, in every beat while it
seeks or gathers, and in one an hour.

A node keeps each neighbour's last section in its neighbour table
([neighbour table](#neighbour-table)), and the images the sections name,
at most four. A fifth takes the place of one that no section names any
more, else of the lowest version if the fifth is newer, and the sections
that named that one name none; one no newer than the four is kept as
naming none.

**Who sends what.**

1. A section **offers** the image it names only if its sender is a relay
   that holds the image's proof, and to a sleepy node only if the sender
   is its anchor. An offer **counts** for a node while its version is
   above those of the image it runs, the one it holds whole and the one it
   gathers, the image has a shape the node takes, 2 to 48 blocks and a
   last block of 1 to 64 pieces (the image, above), and its firmware,
   asked once for that image, takes it by its policy.

   | | |
   |---|---|
   | a seek begins | while an offer counts and the node has no gather **fed**, one proven or that took a piece, within **3 990.9 s**: the hour between a holder's rotations of sections, and the longest lease, 390.9 s (rule 3; `bark-proto`, `update.rs`, `fed_within`) |
   | for which image | the newest that counts; after a seek that ended without its store beginning the image, the next that counts below that one, images of one version in the order of their key, blocks and last block. After the oldest the node seeks none for one lease of its own, so that its neighbours hear what it gathers or holds, and then the newest again |
   | a seek ends | when its block 0 passes and its store begins the image, or fails the proof, or once the node holds or gathers that version or a newer one, or its policy takes it no more; else one lease of the node's own (rule 3) after it began, once a block 0 being checked is checked |
   | when block 0 passes | the node gathers the image from block 1 as soon as its store can take it, in place of any gather it had; until then the seek goes on to its lease |
   | a gather ends | when its image is installed, or fails its check as it is staged, after which the node's policy takes that version no more, or when an image from a phone or over USB takes its place in the store, after which the version may be sought again |
   | at a reboot | a seek is forgotten; a gather is proven again from the block 0 its store kept |

   A seek is a gather of block 0 alone to the rules below. A holder
   whose stream outlasts the seek sends block 0's tail to a node that
   takes none, until it hears the node's next section: a rotation, or
   its lease if that one is lost, at most 28 pieces.

2. A node hands its firmware every piece it has not handed before of the
   block 0 it seeks and of every block it lacks of its gather, and no
   other. When the firmware says a block of its gather failed its check,
   it takes that block's pieces again and does not count it held; when
   block 0 fails, the seek ends (rule 1).
3. A relay **helps** a channel where a neighbour's section says it gathers
   the image the relay holds or gathers and lacks a block the relay
   holds: it **streams** there, at the gap or the pace (below), from the
   blocks it holds, to each gatherer from the first block it lacks.
   - To a gatherer only on a **lease**: while it heard the gatherer's
     section within the gatherer's last two rotations and a heartbeat's
     lateness ([heartbeat](#heartbeat)), 2 × 13 × T + 872.8 ms, 391 s at
     the longest; for a sleepy gatherer two beat periods and the lateness,
     601 s ([beats](#beats)).
   - To a sleepy gatherer only as its anchor (roadmap D215), which the
     relay knows by the position in the gatherer's heartbeat, its anchor's
     ([beats](#beats)): a relay at exactly the same position streams to it
     too.
   - To another gatherer on another channel only if it is the best holder
     it hears for it: no relay it hears that is not at home there, holds
     more than the gatherer and is no farther from it has more blocks from
     the first, or as many and a lower ID. A relay elsewhere does not
     stand back for one at home there (roadmap D196, D200), nor for any
     while the gatherer's section has told the same image, blocks held and
     pieces for longer than the gatherer's lease, 391 s at the longest; it
     stands back again once the section tells more (roadmap D247). No
     relay stands back for block 0, three pieces at most, since a seek
     ends before its section has told the same for a lease.
   - On at most two channels: its home, then those with the most
     neighbours lacking. It stops on a channel when no neighbour there
     lacks a block it streams there.
4. A stream **sweeps** the blocks in order. Of the block at hand it sends
   fresh pieces, each block's index climbing from a random start and
   wrapping at 255, until it has sent what the neighbour there furthest
   behind on that block lacks, by its section, over 1 − 20 %
   (`mesh-update-2026-11-07.md`). If that block is the lowest a neighbour
   there lacks, it goes on with fresh pieces of it, at the pace, until the
   neighbour's section shows it complete or its lease ends: the block's
   **tail**. Then it moves to the next block that a neighbour there lacks,
   and after the last starts the sweep again while any lacks something.
5. On its home channel a node that heard k pieces from other nodes since
   its last there sends its next there k + 1 paces after its last; having
   heard none, and on another channel, at the gap or the pace (below).

**Pace and priority.**

| | |
|---|---|
| **gap** | 4.16 s, 30 full frames of 138.6 ms: a node's next piece on a channel comes a gap after its last there if its send queue is empty, it has heard no other node's piece on that channel since its own last (rule 5) and it streams no block's tail there (rule 4) |
| **pace** | otherwise: at most one piece on a channel in 13.86 s, 100 full frames (roadmap D156) |
| channels | pieces on at most two channels in any one pace |
| behind the send queue | pieces wait behind the frames of the send queue ([send queue](#send-queue)) and go after the sweep's readings, but at most 9 frames of the send queue go before a piece that is due |
| paying | each piece is paid from the bucket as a forward is, leaving the reply reserve ([duty cycle cap](#duty-cycle-cap)); a piece due that the bucket cannot pay waits until the bucket can, and the jitter |
| listen-before-talk | as a heartbeat's ([heartbeat](#heartbeat)): up to three checks; if every one is busy the piece waits its pace |
| jitter | each pace, and a wait for the bucket, ends a random time within two frames, 277 ms, later |

**Sleepy nodes.** A sleepy node serves nothing, and only its anchor
offers it an image (rule 1): one without an anchor begins no seek, though
a seek under way runs to its lease and what it gathers goes on. Its beats
carry its section, and it takes the pieces it hears in its windows
([delivery](#delivery)) and after its anchor's slot heartbeats on time
([heartbeat](#heartbeat)).

While one of its sleepy nodes lacks a block the anchor holds, the anchor's
slot heartbeat on its home channel ([relay choice](#relay-choice)) carries
its section every rotation, naming the image it streams them and not one
it seeks, which the relays at home there then do not hear of; a
**run** of pieces follows that heartbeat at once when it is on time
([heartbeat](#heartbeat); roadmap D213):

- the run is the pieces of its stream on that channel that the pace gives
  it in one rotation (9 in 130 s, 14 in 195 s), less the pieces it heard
  others send there since its last slot heartbeat, of which it remembers
  8, and one at least;
- while a sleepy node needs the stream there, its pieces go on that
  channel only in runs;
- each piece of a run pays from the bucket and listens before it talks; a
  busy check, or a bucket that cannot pay, ends the run until the next
  slot;
- a run goes before the send queue.

The node listens after its anchor's slot heartbeat on time while it
seeks or gathers and
the section in that heartbeat, or the last it heard, says the anchor holds
a block it lacks: 163.6 ms, a full frame and 25 ms of turnaround, and
again after each piece that ends within that time (roadmap D214).

**The install.** A node that holds a gathered image whole checks it and
stages it as the phone's update does
([updates from the phone](phone-link.md#updates-from-the-phone)), noting that it came
over the mesh. From then, while it has the power a swap needs
([implementation notes](node.md#implementation-notes)), it is **about to
reboot** into it: it takes no message from its application
([receiving DATA](#receiving-data)), and Status's `installing` tells its
phones the version ([the service](phone-link.md#the-service)); without
that power it is not, and `installing` is cleared. It reboots in two
steps:

1. It goes on as any node while an exchange with a phone is half done:
   a write not yet answered, a notification not yet sent, the one that
   tells `installing` among them, or a pairing. This is waited for once,
   from the moment the node is about to reboot, and not begun again.
2. Then it is **closing**: it sends nothing but the ACKs it owes and the
   attempt under way, begins no hand-over and no further attempt of one
   ([hand-over](#hand-over), step 6), and places no more messages in its
   mailbox. It reboots once no attempt of its own is checking its
   channel, on the air or awaiting its ACK, it owes no ACK, and its mailbox's write under way
   has ended and its message is confirmed to the core, or the wait for
   it is over (below). A message whose
   write the reset cuts stays in the inbox and is placed again after the
   reboot; one written and not yet confirmed would be placed twice. A
   phone exchange begun meanwhile is cut by the reset, as by any link
   lost. It ends a standing link before it resets.

A reboot that a phone asks for
([updates from the phone](phone-link.md#updates-from-the-phone)), into an image the
phone committed or, with none, into one gathered and staged, as any reset
swaps that in, or else into the image the node runs, goes from step 2:
the phone's own exchange is the one that asked. One into the image the
node runs makes no swap, needs no power for one, and installs nothing;
one into a swap that the power no longer allows before the reset is
dropped, and the node opens again. The power is last read before the
node writes what it keeps: a fall to the low level during those writes
does not stop the swap, as the loader reads no power, and a swap a power
cut stops is finished at the next start.

Until it reboots it answers DATA as at any time. A hand-over not finished
is kept across the reboot with the rest of what it holds and begun again
after it, with all its attempts. Offered again to the same neighbour, the
copy is answered as a retransmission ([receiving DATA](#receiving-data),
case 3), so no second copy arises unless it is routed elsewhere. During
the swap, about a minute, the node is silent (roadmap D182, D286).

| | |
|---|---|
| the wait for a phone, step 1 | at most 30 s (Bluetooth Core Vol 3 Part F §3.3.3, Part H §3.4) |
| the wait for the mailbox, step 2 | at most 72 ms from the close, within the radio's wait: six writes at a 12 ms erase (ZD25WQ16B datasheet, tSE) |
| the radio's wait, step 2 | at most 498.5 ms: an attempt whose channel check has begun, the retune 0.39 ms, the check 3.1 ms, the longest frame, 372.8 ms with the long preamble, and its 2 ms of turns, the retune home 0.39 ms and the ACK timeout 100 ms ([heartbeat](#heartbeat), [hand-over](#hand-over)); then an ACK owed, 17.0 ms, its 2 ms of turns and two retunes, 0.78 ms ([the ACK](#the-ack)) |
| from about to reboot to the reset | at most 30 s + 498.5 ms, and, where the board's clock chip has shown no edge by the taking, at most 2 021.3 ms more, its search's longest attempt ([implementation notes](node.md#implementation-notes)), each time the power allows the swap |
| what it holds at the reboot | written to flash, each message's ID logged, and put back after the reboot: a message to send on into the send queue with its count and parent ([return to parent](#return-to-parent)); one in the delivery queue there, with its counts, its age and the time away (roadmap D201), one in the inbox there, with its age and the time away, which the node takes as when it delivered the message among its delivered messages ([delivery queue](#delivery-queue)), a return held for a sleepy parent with that parent; a notice queued or held for a sleepy parent, with its parent ([notices](#notices)). Its application's own message that it still holds ([receiving DATA](#receiving-data)) is offered again as the application's, ahead of its phone's and its mailbox's, and its phone is told if it comes back for no way ([sending](phone-link.md#sending), Given back) |
| kept across the reboot | the neighbour table, and the records, each with its long ID, its sender's tag and its flags, done and notice among them, of the messages active within the delivery TTL except that of its application's own message, and of those whose notice it holds whatever their age ([neighbour table](#neighbour-table), [message records](#message-records); roadmap D180); for each paired phone, its tag and what it was given back and has not read ([sending](phone-link.md#sending), Given back); a relay's slots, its next slot and that slot's channel, used only where the time away is measured within the slots' allowance (below). Every time in the tables is aged by the time away; a busy wait given back is aged by it too where it was measured, and else runs on from the boot. The bucket's level is kept as across any reset ([duty cycle cap](#duty-cycle-cap)) |
| the time away | from the moment the node took what it keeps to its clock's start after the reboot. Where the board's clock chip, which counts through the reset and the swap, gave a reading, the time away is measured, `m`, with an error `e` the node computes for each reading ([implementation notes](node.md#implementation-notes)): the truth lies within `m − e` and `m + e`. Each use takes the end that errs safe: every age `m + e`, whatever `e`, so that nothing kept looks fresher than it is; a busy wait given back `m − e`, so that a phone waits at least what it was told; and, with `e` within the slots' allowance (below), a relay's next slot `m − e`, so that no heartbeat is early. The bucket is filled for no time ([duty cycle cap](#duty-cycle-cap)) |
| the time away bounded | without a reading of the chip, after the reboot the node asked for or after a swap, but for the boots below. The time away is then bounded: below by none, so a busy wait given back runs on from the boot; above by its longest, which every age takes: the time to the reset, which the node leaves in the RAM with a mark just before it resets ([implementation notes](node.md#implementation-notes)); the board's bootloader's longest, 1 s, its half-second wait for a second press of the reset button and as much again for its start, provisional until the bench measures it; and the swap with every flash time at its datasheet's maximum, the loader's hashes of the images, the running one at the slot's longest, and the clock's longest start, 68.2 s to 80.4 s by the image's length, rounded up, or with no swap the clock's start alone, 1 s. After a swap without the mark the bound is the time since the tables' write plus 1 362.8 s: two watchdog periods of 600 s and two swaps at the slot's longest with the bootloader, 81.4 s each. That outlasts the delivery TTL, so the node keeps the messages it sends on, with no record, drops the messages for nodes in its delivery queue ([delivery queue](#delivery-queue)), and keeps only the neighbours whose expiry is longer still. A relay draws its slots afresh |
| the slots' allowance | the error at most 125 ms, which an install's, about 17 ms, or about 37 ms when the clock started on its RC oscillator, keeps with room; a time away of more than about 19 minutes after a long run, or 16 after a ten-minute one, passes it, as the rate may have changed meanwhile ([implementation notes](node.md#implementation-notes)). A relay's first slot falls late by at most twice the error, and a sleepy node back from its own reboot expects it up to twice the error early; its first watch after the install reaches half a second further on each side ([relay choice](#relay-choice), After a reboot), which holds both. A neighbour whose window is not so widened may count that one heartbeat missed, as any heartbeat lost ([heartbeat](#heartbeat), a heartbeat due and not heard). With a greater error, or bounds only, a relay draws its slots afresh |
| the time away not known | neither measured nor bounded: at a power-on or a brown-out, chip or not, as the power's fall may have cut the swap, which the loader then finishes, or the reboot, and may have slowed the chip before it reset the node ([implementation notes](node.md#implementation-notes)); after the reset button without a reading, as its second press holds the board's bootloader for as long as it is left; after a swap back without a reading, mark or not, as the loader may have swapped the new image in and back in one boot, its copy found wrong (below), before the new image could take the mark; after the loader reset, as it does on a fault of either flash in a swap or a swap back, or waited for the watchdog between its tries (below), without a reading, as each adds a bootloader and copies or waits that nothing counts: the loader leaves a count of these in the RAM, which the next boot reads and clears; or without a reading, a swap or the mark. In each, the tables are erased unused, and its messages are put back aged by the delivery TTL, never fresher than they are, so that its delivery queue's messages for nodes are dropped. Its own message goes as one of no phone's, as the phones' tags were not kept |

At the reboot the loader swaps the image in and starts a watchdog of
600 s, which the image feeds only once it has confirmed itself; a reset
before then swaps the previous image back (roadmap D79). It believes a
copy only from an external flash that answers for it, so that a chip
silent part way, whose silence reads as zeros, never leaves a slot that
is not whole (roadmap D308). A chip that fails before the swap has
touched the running image cancels the swap, and the running image
boots; after any refusal of the loader's the node keeps the image
gathered, serves it, and stages it again only 21.3 h later, the
loader's longest spacing, so that a chip that keeps failing does not
wear the internal flash out with a staging and a reboot a minute. One
that fails part way makes the loader reset and go on from
that copy, its tries ever further apart, up to a day. Nor does the
loader start an image a swap or a swap back put in place before the
image hashes to its header, as a read can still come back wrong from a
chip that answers. A new image that does not is swapped back at once,
never started, and given up as one that failed its trial. Before the
swap the loader strikes out the header kept for the running image unless
the slot hashes to it, so an image back is checked only against a header
it matched. One that does not is never started: the loader resets and
hashes it again, so that a misread passes, and an image back truly
copied wrongly leaves the node to a person, who loads an image through
the board's bootloader.

| | |
|---|---|
| an image a person staged, from the phone or over USB | confirms itself once its core is set up and its radio is up |
| an image gathered over the mesh | confirms itself once the node has heard a frame from any node that decodes: a heartbeat, a DATA, an ACK, a piece or a status |
| none heard within 3 × 195 s + 872.8 ms = 585.9 s of its start | it resets itself, and the loader swaps the previous image back |
| the image back | keeps the failed image's version in a page of flash that no copy over USB erases, as it does that of an image that failed its check as it was staged, and its policy takes no image of a version kept there. The page holds 1 024 versions; when full it is erased and starts again with the newest |

**What a node keeps** for an update: 2 024 bytes beside the tables, and
18 bytes in each neighbour's entry (`core-interface.md`, Memory).

## What the protocol omits

| Omitted | Instead |
|---|---|
| Neighbour lists in heartbeats, a network-wide node table | a 13-byte heartbeat; routing uses only direct neighbours |
| Addressing by ID with a lookup, or registration with a home relay | position + node ID; the owner resolves the ID locally ([owner](#owner)) |
| Time slots on a shared schedule | always listen, transmit once listen-before-talk clears |
| A fixed channel grid, heartbeats on all channels | a measured home channel and a rotating heartbeat ([home channel selection](#home-channel-selection)) |
| Frequency hopping | measured home channels |

**No authentication.** Nothing on the air is authenticated. Any node in
radio range can forge any frame, within its duty cycle:

- refuse in a relay's name and ban it for up to 89 min ([bans](#bans));
- take a message in a relay's name, and the message is lost;
- send a notice of a message it heard, and the sender's app shows the
  message arrived, or its recipient not found ([notices](#notices));
- send a heartbeat in an anchor's name and send its sleepy nodes elsewhere
  ([relay choice](#relay-choice));
- claim the position of a destination and own it ([owner](#owner));
- answer in an anchor's name a sleepy node that knows no position and
  asked it, first after its ask, with an address a whole number of periods
  from the anchor's on either axis
  ([positions on the wire](#positions-on-the-wire)): the node takes it,
  and its address and every position it rebuilds are off by those periods
  until it has a place or knows no position again, as after a reboot
  ([beats](#beats));
- name in its section an image nobody holds, which its hearers seek, a
  lease in each round of their seeks, and their sections name it
  meanwhile and not what they hold: with four such images, four leases
  in five. Four such images from four forged nodes hide every release
  below them for as long as they are told: it is none of the four images
  a hearer keeps of its neighbours' sections, and the hearer never seeks
  it. A gather that starves beside such an image is named for one lease
  in each round, too short for a relay that stands back to stop ([updates over the mesh](#updates-over-the-mesh));
- name in its section an image its hearers hold, as one it seeks: each
  holder in range streams block 0 to it for its lease, up to 32 pieces
  for one forged heartbeat;
- send junk pieces of an image a node seeks or gathers: pieces are not
  checked one by one, so one among those a block decodes from spoils it.
  A block of a gather is taken again: about a frame each time it is
  gathered keeps it from ever completing, and keeps the gather fed, so
  that the node seeks no newer image. One among a table's pieces ends
  that seek after at most one signature's check: a frame a seek keeps the table
  from ever proving. Nothing bounds it
  ([updates over the mesh](#updates-over-the-mesh)).

The app's end-to-end encryption keeps payloads private and authentic
([the payload](phone-link.md#the-payload)); it does nothing for routing.
A notice carries its message's long ID, a hash of bytes every DATA of
the message carries in the clear ([notices](#notices)): a listener that
heard the DATA near its receiver and hears the notice's last hop, which
names the sender's node, learns that the message arrived, or not, besides
what matching the DATA heard at both ends tells already. The nodes it
passes learn nothing the message did not tell them. A listener
near a home node can tie it, by timing, to the addresses its mail goes on
to. The home itself opens each fetch, and so learns each address its
person stops at; a home may be another person's node
([mailbox](phone-link.md#mailbox), The owner's commands).

**No location privacy.** Anyone in radio range learns every node's ID and
position from its heartbeats.

## Packet formats

Every packet begins with two bytes: its kind with that kind's small
fields, then the format version.

| first byte | packet | the low bits |
|---|---|---|
| `10rr cccc` | heartbeat | `rr` the sender's role (below); `cccc` its home channel, 0 to 12 |
| `00ak kkkk` | DATA | `a`, the ask ([notices](#notices)); `kkkkk`, called `aux`: 0 to 12, a message, and the sender's home channel; 13 to 31, a frame from node to node of kind `aux`, with `a` 0 |
| `s1aa aaaa` | ACK | `aux`, 0 if the offer is taken or seen, else the code of the wait the refuser asks, 1 to 63 ([bans](#bans)); `s` the seen flag ([the ACK](#the-ack)), with `aux` 0 (roadmap D76) |

The second byte is the **format version**. This specification is format 2.

| packet | the second byte |
|---|---|
| heartbeat, piece | the formats its sender speaks, of formats 1 to 31: the low five bits its newest, 0 if it speaks none of them, which then speaks none whatever the count; the high three how many formats just below that one it speaks too, 0 to 7, a count that reaches below format 1 read as reaching down to 1 |
| DATA, ACK, ask, status, notice | the format of this frame |

A node speaks its newest format and the older ones its byte counts. Two
nodes **share** a format when each speaks it; the one they use is the
newest both speak. A format after 31 is told in a field appended to the
heartbeat by the format that brings it. A node of this specification
speaks format 2 alone, so the byte it sends is 2; a bench build that
tests the rule (roadmap D208) sends 0x23, formats 3 and 2, not 0x03, so
that it still shares format 2 with every node. Which format a DATA and
its ACK take: [hand-over](#hand-over); an ask: the newest shared, and a
status its ask's. Any change to what a field of DATA, the ACK, the ask or
the status means, not only to where it is, takes a new format.

**What every format keeps.** A node reads every heartbeat and piece
whatever its second byte says, ignores what follows that it does not
know, and keeps the sender's formats in its neighbour table
([neighbour table](#neighbour-table)). So every format lays out, and
means, as this one does: the second byte, the format, in every frame;
the first byte's kind bits, so that no later frame reads as a heartbeat
or a piece; a heartbeat's first 13 bytes, each role and flag
among them, its section and its timing, in units of 12 ms; the piece; and
the channel plan ([channel plan](#channel-plan)) with the three bits of
the channel a heartbeat is sent on. A later format appends to a heartbeat
only after the last of these it carries. So a relay behind its
neighbours still gathers an update by them, as far as the image's own
form allows; a sleepy node behind them takes no anchor and no part, and
catches up once it is a relay again or from a phone
([updates over the mesh](#updates-over-the-mesh); roadmap D295). Such a
sleepy node's beats go unanswered, so its table empties; a burst's pings
are answered, so a phone then shows its neighbours and which side needs
an update ([the neighbour map](phone-link.md#the-neighbour-map)).

A heartbeat's **role**, the two bits `rr` of its first byte, says what
its sender is:

| `rr` | role | meaning |
|---|---|---|
| 00 | relay | not sleepy ([nodes](#nodes)) |
| 01 | leaving | a relay about to turn sleepy, while it flushes what it holds ([sleepy nodes](#sleepy-nodes)); what a sender does of it: [next hop](#next-hop) (roadmap D181) |
| 10 | sleepy | a sleepy node with an anchor: reachable in its window after its beat, or at any time with the long preamble ([nodes](#nodes)) |
| 11 | anchorless | a sleepy node that knows no node that holds mail, in anchorless mode ([sleepy nodes alone](#sleepy-nodes-alone)) or not; reachable as a sleepy one |

A heartbeat's third byte is its **flags**, from the top bit down:

| bit | flag | meaning |
|---|---|---|
| 7 | section | an update's section follows the 13 bytes (below) |
| 6 | timing | the heartbeat's timing follows its 13 bytes and its section ([heartbeat](#heartbeat)) |
| 5 | ping | a burst's heartbeat ([heartbeat](#heartbeat)) |
| 4 | map point | its position is a map point a person set in the app, not a GPS fix ([position](#position)); set while that is so, kept across a reboot. Shown to a person ([the neighbour map](phone-link.md#the-neighbour-map)); the check of GPS fixes is to use it, trusting such a neighbour's position as no receiver's, and no rule reads it yet (roadmap D74, D282) |
| 3 | carried | the sender moves and holds mail for nobody ([nodes](#nodes)) |
| 2–0 | | the low three bits of the channel the frame is sent on, set on every heartbeat ([heartbeat](#heartbeat)) |

Every bit has its meaning; none is held back for a later format, which
appends after the timing instead.

**Frames from node to node.** A DATA whose `aux` is 13 to 31 is not a
message: one hop, never routed, unencrypted, and unanswered unless its
kind says otherwise:

| `aux` | kind |
|---|---|
| 13 | an arrived notice, answered by an ACK ([notices](#notices)) |
| 14 | a not-there notice, answered by an ACK |
| 15 | an update's piece ([updates over the mesh](#updates-over-the-mesh)) |
| 16 | a neighbour's status asked ([neighbour status](#neighbour-status)) |
| 17 | a neighbour's status told, the answer to 16 |
| 18 to 31 | reserved |

Such a frame keeps the first two bytes and lays out the rest for its kind.
It does not carry the sender's home channel in `aux`: a kind that expects
an answer finds it in the neighbour table or carries it in a byte of its
own.

**The heartbeat's section and timing.** A heartbeat is 13
bytes; then, with the section flag, an update's section, 13 more
([updates over the mesh](#updates-over-the-mesh)); then, with the timing
flag, its timing, two bytes, 0 to 65 535 ([heartbeat](#heartbeat)). A
later format that appends more puts it after these.

**Rejected:** a heartbeat whose home channel is 13 to 15, or whose
channel bits differ from those of the channel it is heard on
([heartbeat](#heartbeat)); an ACK with
the seen flag and a wait, or not of its 18 bytes; a DATA whose
`aux` is a reserved kind; a frame from node to node whose ask is set; a
notice not of its 21 bytes, or whose
`home` is not a channel, 0 to 12; a DATA, ACK or frame from node to node in a
format the node does not speak, a piece excepted; a DATA count in more bytes than it needs,
its first group 0, or with a third byte whose top bit is set; a
heartbeat shorter than 13 bytes or than its flags say; one with the timing flag and a
sleepy role, or with the ping flag, a relay's role and no timing. A heartbeat
byte with channel 15 starts the bench frames of the firmware's measurement
console (`bark-fw/README.md`).

A position is 7 bytes, the heartbeat's short position 4
([positions on the wire](#positions-on-the-wire)), a node ID 6
([node identity](#node-identity)). Multi-byte numbers are big-endian. The
LoRa hardware CRC covers everything.

```
HEARTBEAT first(1) format(1) flags(1) id(6) short_pos(4)                    = 13
          optional section, after the first 13, with the section flag:
          runs(4) version(4) key(1) blocks(1) last(1) complete(1)
          have(1)                                                           = 26
          runs = the version the node runs, 0 for none told;
          version = the image it seeks, gathers or holds, 0 for none;
          key = the key whose signature its block table carries; blocks = its blocks, 2 to 48;
          last = the pieces of its last block, 1 to 64; complete = the
          blocks the node holds from the first, 1 or more when it offers
          the image; have = the pieces it holds of block `complete`
          optional timing, after these, with the timing flag:
          timing(2)                                                         = 15, 28
          timing = the units of 12 ms from the sender's latest slot on
          this channel to this heartbeat's start, 0 to 65 535
ACK       first(1) format(1) id(4) from(6) to(6)                            = 18
          the answer to a DATA, taken, refused or seen; sent on the channel
          in the answered packet's aux
          id = the message ID; from, to = the IDs of the answering and the
          answered node
DATA      first(1) format(1) dst_hop(6) src_hop(6) dst_pos(7) dst_id(6)
          wrong(1) hops(1 to 3) payload                                     = 29 + payload,
                                                                              30 from 128 hops,
                                                                              31 from 16 384
          dst_hop, src_hop = IDs of the receiving and the sending node;
          aux = sender's home channel, where the ACK goes; a = the ask;
          wrong, hops = the counts of [hop count](#hop-count); hops is the
          count in groups of 7 bits, the most significant first, one a
          byte, each byte's top bit set if another follows: one byte below
          128, two below 16 384, three up to 2 097 151
PIECE     first(1) format(1) version(4) block(1) index(1) piece(247)        = 255
          aux = 15; version = the image's; index = which coded piece of
          the block, 0 to 254
NOTICE    first(1) format(1) dst_hop(6) src_hop(6) home(1) id(6)            = 21
          aux = 13, an arrived notice, or 14, a not-there notice; dst_hop, src_hop = the IDs of the receiving and the
          sending node; home = the sender's home channel, where the ACK
          goes; id = the long ID of the message it tells of: its 32-bit
          message ID, as the ACK's `id`, then its top 16 bits
ASK       first(1) format(1) to(6) from(6)                                  = 14
          aux = 16; to, from = the IDs of the node asked and the node asking
STATUS    first(1) format(1) to(6) from(6) flags(1) battery(1) heard(1)
          strong(1) proven(1) gps(1) gps_age(1) version(4) gathers(4)
          blocks(1) complete(1) have(1) address(7)                          = 39
          aux = 17; to, from = the IDs of the node that asked and the node
          answering; the rest as [neighbour status](#neighbour-status) says
```

The **message ID** is a 32-bit FNV-1a hash of
`dst_pos || dst_id || payload`, the bytes as the DATA carries them,
computed by every node that handles the message. DATA does not carry it;
the ACK does. The app must keep payloads unique ([the payload](phone-link.md#the-payload)).

A node knows a message by its **long ID**: the
message ID and the top 16 bits of the 64-bit FNV-1a hash of the same
bytes (offset basis 0xcbf29ce484222325, prime 2⁴⁰ + 0x1b3), 48 bits, kept
in its own tables and sent only in a notice ([notices](#notices)). A DATA whose ID a node knows under
another long ID is another message. Only an ACK is matched by the ID
alone ([the ACK](#the-ack)); a message, its record, its copies and its
hand-over are known by the long ID, also by a DATA that ends a hand-over
([receiving DATA](#receiving-data); roadmap D263).

The payload is at most 255 − 31 = 224 bytes.

### Positions on the wire

A position is WGS-84 latitude and longitude in fixed point, 7 bytes
big-endian: the latitude in the top 25 bits, the longitude in the next 26,
each a two's-complement count, and the low 5 bits zero, ignored by a
reader. One count is 180° / 2²⁵ ≈ 0.6 m.

**Local plane.** Each node converts every position it handles into metres
on a flat plane centred on itself: `Δy = Δlat · R`,
`Δx = Δlon · R · cos(lat_self)`. Error at 50° N: 0.1 % at 5 km, 0.4 % at
20 km.

**Short position.** The heartbeat carries a node's position in 4 bytes:
the low 16 bits of its latitude count, then the low 16 bits of its
longitude count, big-endian. A receiver rebuilds each short position as
it hears it, as the one candidate within half a period on each axis of
the position it reads near, each axis wrapping as its field does: a
sleepy node's anchor's while it has one and knows it ([beats](#beats)),
so a new anchor's is read near the anchor left; else its own place;
else, for a node with no place, the last anchor's it knew, as a relay
too. A node with none of these knows no position
([position](#position)): it keeps what it hears and rebuilds it near the
first position it comes to know. At its first place a node rebuilds near
it every position it holds. The period is 65 536
counts: 39 km of latitude, 39 km × cos(latitude) of longitude (25 km at
50° N). DATA `dst_pos` is the full 7 bytes (roadmap D14).

## Open items

Resolved items keep their numbers and are in `roadmap.md`. The steps are
those of the bring-up order, `roadmap.md` Phase 2.

| # | Item | Owner/when |
|---|---|---|
| O3 | Exact thresholds: busy threshold margin (6 dB), move hysteresis (0.05 / 10 min), demote count, ACK timeout | tune in steps 3–4 |
| O5 | Adjacent-channel rejection of the SX1262 at 125 kHz spacing, with a neighbour at full power; if inadequate, 11 channels at 150 kHz spacing, the same end centres, 433.170–434.670 MHz ([channel plan](#channel-plan)) | step 1 |
| O7 | Sending to an area (address = position + radius, node ID = broadcast) | later |
| O11 | Relay-side RSSI noise-floor calibration method and drift | step 3 |
| O12 | Confirm RAK WisMesh Repeater 433 availability for rooftop solar units | procurement |
| O16 | GPS wander of a still relay indoors: how far a still node's fixes lie from one of its own for 72 s ([position](#position)); the bench so far is in `docs/gps-bench-2026-11-06.md` | step 2 bench, roadmap D70, D136 |
| O18 | The lowest mean C/N0 of a fix that is taken, 22 dB-Hz by reasoning and by fixes indoors ([position](#position), `docs/gps-bench-2026-11-20.md`); what the L76K reads under an open sky, and what a spoofer's satellites show, are not yet measured | a node under an open sky, roadmap D74, D234 |
| O19 | A sleepy node carried farther than half a short position's period, 19.5 km north-south and less east-west, while it hears no relay: it rebuilds its next anchor's position a period off, and the neighbour check drops the fix that would correct it ([beats](#beats), [position](#position)). The cure to measure: every sleepy node asks each anchor it takes, as one that knows no position does, with the answer's preamble | later, roadmap D91, D276 |
| O24 | The cell's curve in the cold: a discharge bench run at 0 °C or below, and one at a relay's current, against the curve at room temperature ([the battery](node.md#the-battery)); one cell, one run so far | bench, roadmap D210 |
| O26 | The duty-cycled receive's cycle is derived for a beat every 60 s, which no node has ([duty-cycled receive and the long preamble](#duty-cycled-receive-and-the-long-preamble)): the cycle of least current for the beats nodes send, and what a longer long preamble costs the senders | a protocol change, to be measured |
| O27 | Whether node IDs' low bits spread as random bits, which [node identity](#node-identity) and the heartbeat interval take them to | `roadmap.md` Phase 2 |
| O28 | A message whose next hop, owner, parent or addressed node shares no format with the relay that holds it, or whose formats it does not know, the heard table keeping none; and the neighbour table's eviction, which weighs no formats ([neighbour table](#neighbour-table), Live; `docs/format-byte-2026-12-14.md`): to be settled, with the constraints then real, before any release stops speaking a format (`docs/compatibility-2026-11-22.md`, "What a change is, by cost", 3) | before a format is dropped |
| O29 | How the rate of texting the city carries with homes, 13 to 16 a user a day against about 40 without, can be raised ([capacity and sizing](#capacity-and-sizing)) | simulator, roadmap D315 |
| O30 | Why nearly a third of the mailbox's fetches get no answer, in the simulator's runs with people who move (`docs/mail-by-itself-2026-12-17.md`, "An ordinary day, and two yardsticks") | simulator, roadmap D315 |

## Sources

- ERC/REC 70-03, Annex 1 (non-specific SRDs), band g1 433.050–434.790 MHz
  (edition of June 2026; earlier editions label it f1).
- NCEC (Ukraine) decision 81 of 12.02.2025 "generalised conditions", row
  РІ 50-3-1, as amended by decision 212 of 06.05.2026. Consultation
  (Aug–Sep 2026) on 865–868 MHz does not affect 433 MHz.
- EN 300 220-2 for polite-access (listen-before-talk) shapes (not required
  in this band).
- Semtech SX1261/2 datasheet: LoRa sensitivity table, CAD, RSSI, SF5/SF6.
- Bluetooth Core Specification 5.0 (Bluetooth SIG, 2016): the timeouts of
  an ATT transaction and of pairing (Vol 3 Part F, Part H), which bound
  the wait before an install.
- FIPS 180-4, Secure Hash Standard: SHA-256, an image's hash and name.
- GPS.gov, "GPS Accuracy": smartphones within 4.9 m
  under an open sky, after F. van Diggelen and P. Enge, "The World's
  first GPS MOOC and Worldwide Laboratory using Smartphones", ION GNSS+
  2015; the map point's offset.
- RFC 8032, "Edwards-Curve Digital Signature Algorithm (EdDSA)":
  Ed25519, an image's signature.
- Nordic nRF52840 Product Specification: the radio's transmit and
  receive currents.
- NDK NX2012SE 32.768 kHz crystal datasheet (MU01260): tolerance at
  25 °C, turnover temperature and parabolic coefficient.
