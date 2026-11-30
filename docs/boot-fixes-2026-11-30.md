# Two faults at boot

Found on the bench and in the code on 2026-11-30, while the grace-hour cut
(`cuts-2026-11-30.md`) was tested; the user agreed to both changes the same day.
This note holds each change as a list, its plan and what was done
(`AGENTS.md`, "Changing the protocol").

## 1. A channel's first reading (roadmap D260)

**What goes wrong.** Listen-before-talk reads a channel busy above its noise floor
+ 6 dB. A channel the node has not read takes the floor of all channels, and with
no reading of any channel −118 dBm, the threshold −112 dBm. A node that boots
sweeps one channel a second from channel 0, holds a reading of its home channel
one sweep interval before it counts, and holds the sweep while a burst runs. So a
boot burst, which starts 1.8 s after the boot and checks 13 channels, is judged
by at most the one or two readings taken before it: none where the home channel is
0, then −112 dBm for every check; else channel 0's reading for every channel. A
booting node's checks give no readings, so nothing mends it while the burst runs.

Measured: bench scenario `d254-sleepy-boot`, boards b41e and f308 at a desk with
noise of −90 to −94 dBm, `main` `552cc947`: 13 of 13 burst heartbeats skipped,
every run, with the stored home channel 0. It passed on 2026-11-28 with the stored
home channel 2. Channels on one desk have differed by 8 dB
(roadmap D216), more than the 6 dB.

The sweep's busy reading has the same fault once: the first reading a node takes
is judged against −112 dBm and reads busy wherever the noise is above it, which
leaves that channel's busy estimate at 1/n after n readings, 0.067 at the end of a
relay's first rotation, above the 0.01 by which a channel is chosen.

| | as it is | as it will be |
|---|---|---|
| a check of a channel the node has no reading of | judged against the floor of all channels, or −118 dBm, + 6 dB | busy only if the detection saw a preamble |
| a check of a channel it has read | unchanged | unchanged |
| a node's first sweep reading of any channel | busy above −112 dBm | not busy |
| a check that saw a preamble, at a node that does not sweep | its reading counts for the floor | it gives no reading, as the specification says of every reading |
| the specification's row for a node that does not sweep | readings of the home channel | of each channel checked, as the code does |

What it costs: a check of a channel with no reading, under a foreign signal
the modem does not detect, reads clear, until the channel has a reading: a
relay's sweep gives one within 13 s of the burst, 25 s for the home channel; a
sleepy node's heartbeat gives one with its first check of the channel. The
simulator cannot show the bench's fault, its noise being under −112 dBm; in it
such a check read clear where `main` read busy once or twice a run, of 20 000
to 800 000.

## 2. A node its battery turned sleepy, after a reboot (roadmap D261)

**What goes wrong.** The specification says a node its battery turned sleepy
relays again when its battery is high while it is fixed. The node keeps why it is
sleepy in RAM alone, and a boot builds a node that is sleepy by its power or by its build, never by
its battery.
So after any reboot, an update's among them, it stays sleepy on battery however
full its cell: a solar unit that once ran low would relay again only when a
person holds its button or plugs it in.

| | as it is | as it will be |
|---|---|---|
| stored state | whether it is a relay | and whether its battery turned it sleepy |
| a boot with that kept | sleepy on battery, for good | its battery low from the boot, until a reading at or above the high level or external power; then a relay again while fixed |
| a build with no battery levels, or built only to be sleepy | | does not take it: the first would never read high, the second has no room to relay |
| the record | flags `0x01`–`0x20` | flag `0x40` more; the layout stays, as older records leave it zero |
| writes | at each change of role | the same: the flag changes only with the role; a build that does not take it writes once, to clear it |

One state is not kept: a node its battery turned sleepy that has read high since
while carried comes back with its battery low, and relays again at its next
reading at or above the high level, not at once when it is fixed.

A gap: older records have the flag zero, so a board its battery turned sleepy
before this change needs a hold of the button or external power once.

## Steps

1. The lists above.
2. The specification: "Busy estimate" (1); "Sleepy nodes", node.md "Implementation
   notes" and `core-interface.md` (2).
3. Two agents reviewed the specification's change, one to break it, one to edit
   it. The first found the condition of (1) too narrow, a node with one reading
   judging every other channel by it, and the sweep's first reading; both lists
   and the rows are as corrected.
4. The code: the check's rule is the busy table's (`BusyEstimator::check`); the
   record keeps the role, `Role::Relay` or `Role::Sleepy { by_battery }`; a boot
   takes the flag by `low_at_boot`, and every sleepy mode by power is built by
   `sleepy_by_power`, from the record while the node boots.
5. An agent built both (`1768b68e`, `9b08256f`). The stored record keeps the role
   as relay, sleepy, or sleepy by its battery, in the byte the relay flag had: a
   flag beside it grew the node past its 1 KiB. Reviewed adversarially; mended:
   the determinism test, whose cores the first build had silenced, now runs on
   the cores' own traffic alone (`14d0b1e7`); tests rebooted nodes with another
   node's ID (`54488ed5`); a boot took why it was sleepy from the order of its
   first reading and its power report, and now from its record, with tests of
   both orders (`c09d6d29`); wording here and in the specification.
6. Every scenario against `main` on the same seeds. As first built, a check of a
   channel with no reading also gave it its first reading, at a node that sweeps
   too. Twelve scenarios gave the same output as `main`; in the other twelve,
   over 94 pairs of seeds 1 to 8, the delivery ratio was lower in 56 and higher
   in 36, −0.024 ± 0.031 points, `s4-capacity` lower on all six seeds by 0.11:
   a single reading as a channel's floor moved the floors. With no reading
   taken there, the readings come from where they do on `main`, and over the
   60 pairs of seeds 1 to 5 the ratio is lower in 22, higher in 21 and the output
   byte-identical in 17, +0.009 ± 0.028 points; `s4-mass-boot` and `dark-groups`
   lean lower by two standard errors, −0.06 and −0.11 points, `district-x64` is
   higher on all five seeds, +0.35. The rule is so. Then `d254-sleepy-boot` on the
   boards with the stored home channel 0, and a reboot of a board its battery
   turned sleepy.
