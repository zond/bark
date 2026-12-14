# Bench measurements, bring-up steps 1 to 3 and 5

Written 2026-10-14, step 5 2026-10-20, before any board has run this
firmware. Command
syntax and output fields are in `console/src/console.rs` and `README.md`.
A quoted name after "spec" is a heading of `docs/protocol.md`.

The table at the end has one row per field of `RadioParams` in
`bark-sim/src/phy.rs`. Fill in the "measured" column and copy the
values into a scenario's `[radio]` table (see the end).

## Setup

- Two boards, A and B, flashed with the same console UF2 (built with
  `cargo build --release -p bark-console`), both on USB to one
  laptop (or B on a battery with its own laptop for range tests).
- Log each session to a file: `picocom --logfile A-<date>.log /dev/ttyACM0`.
  Lines starting with `>` are the commands typed; every result is one
  log line of `key=value` fields.
- On boot each board prints `radio up in N us` and `console ready`. If
  it prints `radio init failed: Busy`, the chip never released BUSY:
  power, reset or wiring (README, Unverified).
- Record on each board: `status` (battery, counters). `status reset`
  zeroes the counters before a run.
- Antennas: stock antennas, boards about 2 m apart, unless a step says
  otherwise. For C1 and sensitivity, SMA attenuators in a cable between
  the boards are better than distance if the antenna connector allows.

Repeat every timing measurement at least 10 times and record median and
range; the stopwatch resolves 1 µs.

## Step 1: transmit, receive, CAD, RSSI, retune (roadmap Phase 2, step 1)

### 1.1 Transmit and receive

```
A> ch 3
B> tx 3 9
B> tx 3 64
B> tx 3 255
```

A prints one `rx ch=3 ... crc=ok` line per frame. B prints
`tx ... tx_us=… airtime_us=… excess_us=… rest_us=…`.

- `airtime_us` is the datasheet formula (`bark_proto::radio::time_on_air`);
  `tx_us` is SetTx to TxDone handled. `excess_us = tx_us − airtime_us` is
  the switch to TX, PA ramp and SPI overhead: the start of a transmission.
- `rest_us` is the time from TX done back to listening.
- Check `excess_us` is the same for all three lengths; if it grows with
  length, the airtime formula is wrong.

Expected: `excess_us` of a few hundred µs at most. The radio idles in
STDBY_XOSC with the TCXO running, so SetTx waits for no TCXO start and
the chip reaches TX in 105 µs (DS Table 8-2); the bench measured 356 µs
on the bus driven blocking. An `excess_us` the probed delay (`tcxo`)
larger means the chip started the oscillator: it was in STDBY_RC.

### 1.2 Retune

```
A> ch 3      (repeat: same channel, no synthesiser hop)
A> ch 4      (one channel)
A> ch 12
A> ch 0      (twelve channels, 1.5 MHz)
```

`retune_us` with and without a hop. The radio retunes through
STDBY_XOSC, so no TCXO start is expected: three commands, standby, the
frequency and receive, 388 µs on the bench, the simulator's default
(spec "Busy estimate"); the chip's part is about 62 µs (STDBY_XOSC→RX,
DS Table 8-2) plus the unlisted RX→STDBY_XOSC step. The probed delay
on top means a TCXO start (see 1.1).

### 1.3 RSSI settle time and noise floor

On a quiet channel (check with `noise` first):

```
A> ch 0
A> noise 5 1000 1000      (1000 readings over about 1 s)
A> rssi 5 0
A> rssi 5 50
A> rssi 5 100
A> rssi 5 200
A> rssi 5 300
A> rssi 5 500
A> rssi 5 1000
```

Repeat each `rssi` 10 times. `rssi` retunes from home to 5, waits
`dwell_us`, reads once, retunes home. The settle time is the smallest
dwell whose readings fall in the `noise` min..max range of the same
channel; readings far below it (or 0) mean the receiver was not yet up.
`read_us` is the cost of one GetRssiInst.

Noise floor: `noise k 1000 1000` on each of the 13 channels, at a few
times of day. The median is the floor; p10 is the low percentile the
noise-floor calibration of spec "Busy estimate" uses. Channel 6 (433.92 MHz) is
expected to be the busiest.

### 1.4 Sweep

```
A> sweep
```

13 readings, `total_us`. Spec "Busy estimate" assumes about 5 ms for all 13.

### 1.5 CAD and listen-before-talk

```
A> cad 5     (×20 with nothing on air: count busy=true, the false alarms)
A> lbt 5     (×10: the phases and the reading)
B> beacon 5 1390 255
A> cad 5     (×50 while B beacons)
A> lbt 5     (×10)
B> stop
A> tcxo
```

`cad` is the CAD alone, nothing read inside it: `prepare_us` (standby,
the frequency, the CAD's parameters, SetCAD), `cad_us` (SetCAD to its
result read and cleared: 8 symbols at SF5 ≈ 2.2 ms), `rest_us` (back to
listening at home, the oscillator restarted with the short delay since a
CAD ends in STDBY_RC, DS Table 13-73). Under the beacon its `busy` count
is the CAD flag's alone and should match the beacon's duty. `lbt` reads
inside the CAD and adds `dbm`, the reading the verdict uses, and
`inside_dbm`, the one read inside the CAD, `read_us`, `after_us` (a reading after the CAD, only
if the self-check at boot chose that) and `total_us`; `tcxo` shows the
delay in use, the last probe and `lbt_read`, the self-check's choice.
B's frames are on air 10 % of the time, so about 5 of the 50 CADs land on
one; if far fewer report busy, CAD misses frames or detects only the
preamble. Under the beacon `dbm` should read the frame's level within a
few dB of a `rssi 5 1024` taken the same way (`docs/bench-2026-10-30.md`
saw 3 to 7 dB high before the offset).

### 1.6 Ping and the per-hop ACK budget (spec "Hand-over")

```
B> ch 5
A> ch 2
A> ping 5    (×20)
```

A prints `ping … rtt_us=… within=…`; B prints `pong … cad_us=…
tx_us=… rx_to_tx_done_us=…`. `rtt_us` runs from A's TxDone to the pong
received, which is what the 100 ms ACK timeout of spec "Hand-over" must cover: B's
reception handling, CAD on A's channel, its transmit start and the 18-byte
pong (17.0 ms on air). If `within=false`, the ACK timeout or the
receiver's path needs changing; note which part of B's line dominates.

### 1.7 Sensitivity

With attenuators (or distance), B sends `beacon 3 120 8` (8 bytes every
120 ms, 10 % duty) and A listens on 3. Raise the attenuation in steps
until A receives less than 90 % of the beacons. Per step: `status reset`
on A, wait 60 s (500 beacons), `status` on A: `rx_ok` against 500. The
RSSI A reports for the last frames received at the 90 % step is the
sensitivity. CRC failures (`rx_crc_error`) and header failures appear
before frames stop entirely.

### C1: adjacent-channel rejection (spec "Channel plan", O5)

The question is whether 125 kHz spacing (1.0 × bandwidth) separates
channels. The datasheet gives 60 dB only at 1.5 × bandwidth.

Two boards, two measurements:

1. **Rejection as RSSI sees it.** B beacons long frames at full power:
   `power 10`, `beacon 5 1390 255`. Set attenuation or distance so A
   reads about −50 dBm on channel 5 (strong, but far from overload).
   ```
   A> ch 0
   A> noise 5 1000 2000     (2 s, catches at least one frame: max is its RSSI)
   A> noise 6 1000 2000
   A> noise 7 1000 2000
   A> noise 4 1000 2000
   ```
   Rejection at ±1 channel = max on 5 − max on 6 (and on 4); at ±2 =
   max on 5 − max on 7. If the max on 6 equals that channel's noise
   floor, the result is only a lower bound: reduce the attenuation and
   repeat.
2. **Decoding across channels.** Keep B beaconing on 5. On A: `ch 6`,
   `status reset`, wait 60 s, `status`. Any `rx_ok` means a frame on 5
   decodes on 6 at this level; note the RSSI A reported. Repeat with
   less attenuation until frames decode or the boards are side by side.

With a third board C (we have four), measure rejection the way it
matters: B sends the wanted signal on 5 at about sensitivity + 3 dB at A
(`beacon 5 120 8`); C interferes on 6 with long frames
(`beacon 6 1390 255`), and its level at A is read with
`noise 6 1000 2000` on A. Each C frame overlaps about one B frame. Raise
C's level until A loses the B frames that overlap C's (lost sequence
numbers about every 1.39 s). Rejection = C's level − B's level at that
point. This is what the simulator's `acr1_db` models; measurement 1 is
the fallback when only two boards are at hand.

If rejection at ±1 channel is well below the 60 dB the simulator
assumes, run the simulator with the measured value; if the network
suffers, the fallback is 11 channels at 150 kHz (spec "Channel plan").

## Step 2: listen-before-talk, heartbeat, neighbour table (roadmap Phase 2, step 2)

The heartbeat and neighbour table need the protocol core, which the
default build runs and the console does not (README). What the console
measures for step 2:

- The cost of listen-before-talk: `cad` (1.5) plus `rssi` on the target
  channel (1.3).
- That all three pairs of boards hear each other: `ping` each way
  between each pair, on different home channels.

## Step 3: busy estimate and home channel (roadmap Phase 2, step 3)

Also needs the core. What the console measures for step 3:

- Noise floor per channel and its spread (1.3), which sets the busy
  threshold (floor + 6 dB, spec "Busy estimate"; O3, O11).
- The cost of the sweep (1.4).
- An interferer: a fourth board running `beacon k 1390 255` occupies
  channel k 10 % of the time. A continuous-wave interferer (roadmap Phase 2, step 3)
  is not in this console.

## Step 5: a sleepy node, duty-cycled receive and current (roadmap Phase 2, step 5)

Board S runs the node built to report battery on the bench's USB
(`BARK_BENCH_ONLY=1 BARK_ON_BATTERY=1 cargo build --release`), so that it is sleepy and logs;
board A the console. With no node of the protocol near it, S hears no
relay and stays without an anchor (spec "Sleepy nodes alone"): after its
boot listen it receives duty-cycled at all times but its own beats. S's
log gives what the step needs:

- `node id=[..] at ... usb=false` at start, and `HomeChannelMoved { from, to }`
  when the boot listen ends: `to` is the channel S receives on, h below.
- The `driver` line, at the first event 10 s or more after the last:
  `frames` counts every frame with a good CRC, the console's bench frames
  included (the core discards them), and `sniffs` the starts of
  duty-cycled receive, one at each `Sniff` and one after each packet.
- A rising `sniffs` with no frames on air shows the image receives
  duty-cycled at all.

S logs only when it booted on USB power (README, The current on
battery); 5.1 and 5.2 run with S on USB, 5.3 on its battery. A board
built without `BARK_ON_BATTERY` is a relay on USB, and after the cable
goes relays on until its battery is low (spec "Sleepy nodes").

### 5.1 Every long preamble is caught

On the three-board desk the run is part of `docs/bringup-2026-11-06.md`,
and `scripts/bench.py catch` counts it from the logs.

On A, a bench frame of a DATA's length (36 bytes: the 29-byte DATA header
before roadmap D113, 28 bytes since, and a short text) with the long preamble, 100 times, 5 s apart: 261.4 ms
on air, 5.2 % of the period, under the console's 10 % cap. 5 s is not a
multiple of S's 238.875 ms cycle, so the frames start at offsets spread
over it (5000 mod 238.875 = 222.5 ms a step).

```
A> preamble long
A> ch h
A> beacon h 5000 36     (500 s; then:)
A> stop
```

Note S's `frames` before and after: it should rise by 100. A frame that
overlaps one of S's own beats (S sends one every 34.6 s on average, a
249 ms frame A also prints as `rx`) cannot be caught, about 1 in 100;
count those apart. What the window catches depends on the preamble alone,
not on what follows it, so the bench frame stands for a DATA (the
roadmap's bench row).

The control, which shows the radio really sleeps: the same with
`preamble short`. A 12-symbol frame is caught only when it starts in or
just before a window, 2.0 % of the time (`bark_proto::sniff`, the test
`a_short_preamble_is_caught_only_in_a_window`): about 2 of 100. Nearly all
caught means S listens continuously and `Sniff` did not take.

### 5.2 How much preamble the cycle needs

The long preamble is `sleep + wake + 2D` rounded up to whole 256 µs
symbols, with `wake` = 1.5 ms (the probed TCXO delay, 0.5 ms on the
bench's board, and about 1 ms to restore the chip's state) and `D` = 4
symbols, the time to lock
(spec "Duty-cycled receive and the long preamble"). Check `tcxo` on S
first: at a delay above 0.5 ms S sleeps that much less
(`bark_proto::sniff::periods`) and the sum below is the same. Repeat 5.1
with `preamble 880`, `preamble 900`, `preamble 915` and so on: the
shortest preamble `L` that is caught 100 times in 100 gives

```
wake + 2D = L × 256 µs − 233 625 µs
```

which checks the two assumptions together; with `D` = 4 it is 927
symbols, with the wake 1 ms shorter 923. 5.3 measures the wake alone.

### 5.3 Current

S on its battery, USB unplugged (VBUS powers the rail and the charger), a
meter in series with the battery that resolves the 6 ms windows: a power
profiler sampling at 10 kHz or more, or a scope across a 10 Ω shunt.
Record each state for at least a minute:

| State | When | Expected, radio alone (README) |
|---|---|---|
| Boot listen | from power-on to the end of the boot listen | listening, 6.1 mA (4.6 mA receive, DS Table 3-5, and the TCXO's nominal 1.5 mA, DS §4.1.4) |
| Duty-cycled receive | after the boot listen, between beats | a pulse every 238.875 ms, 0.11 to 0.14 mA on average; between pulses 1.2 µA (DS Table 3-5) |
| A beat | every 34.6 s on average | 249 ms at the transmit current, under 32 mA at +10 dBm (DS Table 3-6) |
| Catching a frame | during 5.1, on USB: shape only | the pulse lasts the frame's airtime, then the cycle starts again |

From the trace of duty-cycled receive:

- The pulse period: 238.875 ms if the chip takes the periods as given, at a probed delay of 0.5 ms (`tcxo`); less by the delay's excess over that.
- The pulse width and its two parts: the TCXO start and state restore
  (`wake`, 1.5 ms at a 0.5 ms delay) at a lower level, then the 3.75 ms
  window at the receive current. This replaces `SNIFF_RESTORE` and
  `RX_CURRENT_UA` in `bark_proto::sniff`, and with them the cycle and the
  long preamble.
- The level between pulses: everything on the board but the radio. The
  GPS is powered and dominates it (README); the rest is the MCU asleep,
  the battery divider's 12 µA, the external flash in deep power-down
  (0.5 µA typical, `parts/src/ext_flash.rs`) and the parts not driven.
- The external flash's part: the same level from an image whose
  `node_radio` skips `ext_flash::init`, same board, same battery.
  About 11.5 µA higher if the command works (12 µA standby against
  0.5 µA, ZD25WQ16B datasheet Table 4-2); the same level means the chip
  did not take it, or its rail is not what the schematic shows. A level well
  above their sum points at a clock kept running, the 32 MHz crystal or
  a TIMER (README); a 1 Hz square wave, the LED.
- The average over whole cycles, between beats, against the README's
  0.11 to 0.14 mA plus that level.

## Not measured here

- The preamble length the modem needs to lock (`D` in spec "Busy estimate",
  assumed 4 symbols) on its own: 5.2 gives it only together
  with the wake, which 5.3 measures; a direct measurement needs a
  receiver that leaves the channel for a controlled gap at random times
  and counts the frames lost.
- Same-channel capture when both frames start within one preamble
  (`capture_db`, which also weighs on the error curve a frame less than
  `harmless_below_db` weaker that is on the air at lock or arrives in
  the preamble): needs the two senders started within a few symbols of
  each other. A later frame past the preamble is measured
  (`harmless_below_db`, docs/bench-capture-2026-11-03.md).

## Table: simulator radio parameters

Defaults from `RadioParams::default()`; DS is the SX1261/2 datasheet.

| `RadioParams` field | default | measured by | how | measured |
|---|---|---|---|---|
| `noise_figure_db` | 6.5 (DS) | 1.3 `noise` | median floor − (−123.0 dBm, kTB at 125 kHz) | |
| `sensitivity_dbm` | none: −119.0 derived | 1.7 | RSSI at 90 % reception | |
| `capture_db` | 5 (DS, CW, SF7) | not here | two senders started within a preamble, see above | |
| `harmless_below_db` | 3 (bench) | docs/bench-capture-2026-11-03.md | three boards, a short frame and then a 200-byte one stepped against a 255-byte one; a frame at least this much weaker costs nothing over a whole overlap; levels near the floor not measured | 3 |
| `acr1_db` | 60 (DS, at 1.5 × BW) | C1 | three-board result, else measurement 1 at ±1 | |
| `acr2_db` | 60 | C1 | measurement 1 at ±2 | |
| `cad_symbols` | 8 | fixed | the driver hard-codes 8 | 8 |
| `cad_miss_probability` | 0 | 1.5 | 1 − busy count / expected count (rough) | |
| `rssi_dwell_us` | 1024 (bench) | 1.3 | the settle dwell | |
| `rssi_read_us` | 51 (bench) | 1.3 | `read_us` | |
| `rx_to_fs_us` | 194 (bench) | 1.2 | with `fs_to_rx_us`: `ch` to another channel, halved | |
| `fs_to_rx_us` | 194 (bench) | 1.2 | see above | |
| `synth_hop_us` | 0 (bench) | 1.2 | `ch` to another channel − `ch` to the same | |
| `rx_to_tx_us` | 765 (bench) | 1.1 | `prepare_us` + `excess_us` for 64 bytes | |
| `stby_to_rx_us` | 369 (bench) | 1.1 | `rest_us` after `tx` | |
| `lbt_prepare_us` | 430 (bench, the CAD's parameters sent before each CAD) | 1.5 | `prepare_us` of `lbt` | |
| `lbt_return_us` | 510 (bench) | 1.5 | `rest_us` after `lbt` | |
| `interference_margin_db` | 10 | not measured | a modelling cut-off | 10 |

The CAD phase in the simulator is its sampling time, computed from
`cad_symbols` (2.2 ms at 8 symbols); `cad_us` in 1.5 should match it
within the interrupt's latency, and `prepare_us` and `rest_us` of `lbt`
go to `lbt_prepare_us` and `lbt_return_us` (roadmap D88).

Into a scenario file:

```toml
[radio]
noise_figure_db = 0.0
sensitivity_dbm = 0.0
acr1_db = 0.0
acr2_db = 0.0
rssi_dwell_us = 0
rx_to_fs_us = 0
fs_to_rx_us = 0
synth_hop_us = 0
rx_to_tx_us = 0
stby_to_rx_us = 0
```
