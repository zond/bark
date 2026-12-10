# A heartbeat tells its timing, and a burst replaces the anchor's check (2026-12-08)

A change to the protocol, cleared by the user on 2026-12-08, made in the
order of `AGENTS.md`, "Changing the protocol". This note holds the
reasons, the list, the plan, and a log of each step as it is done.

## What goes wrong

A sleepy node wakes for its anchor's heartbeat on the anchor's home
channel once a rotation, and times the wake from when it last heard one.
Measured in the simulator on `main` (branch `measure-watch-misses`, never
merged; eight scenarios, the same seeds for every variant):

1. **A late heartbeat spoils the timing.** A heartbeat may start up to
   872.8 ms after its slot and does not say so. A node that timed its
   watch from a late one expects the next late; when that comes on time
   it has started before the watch opens. This is 1 to 7 % of all missed
   watches, 15 % in the most crowded scenario.
2. **The check after two missed watches is half a sleepy node's
   current.** The node listens up to a rotation, 195 s. That listen is
   45 to 50 % of a sleepy node's mean current in the busy scenarios.
3. **The check is the wrong tool.** Of the nodes that miss twice, about
   two thirds are out of reach of every relay and hear nothing in the
   listen, and for about a quarter another relay is the answer. A burst
   finds either out in 4 s.

## What was measured

Listening is seconds per sleepy node and hour; the scenario is the strip,
64 829 sleepy nodes and 807 relays, one seed. The other scenarios agree.

| | listening | mean current | delivered | watches missed for a late heartbeat |
|---|---|---|---|---|
| `main` | 249 s | 0.53 mA | 76 102 | 16 927 |
| timing in heartbeats, the check kept | 244 s | 0.52 mA | 76 001 | 1 |
| timing, and a burst for the check | 93 s | 0.28 mA | 76 512 | 2 |

- The burst costs a sleepy node 0.19 s of airtime, about once an hour,
  and a relay 2.1 s of answers an hour in the strip, 0.6 % of its bucket,
  with the limit of one answer a heartbeat interval kept. The busiest
  relay's airtime is unchanged.
- The timing costs a relay 0.03 to 0.14 s of airtime an hour. A slot's
  heartbeat was late, and so carried one byte, 2 % of the time in the
  dense scenario, 19 % in the strip and 33 % in the most crowded.
- With the regular flag gone and a run of pieces sent only after a home
  heartbeat on time, no sleepy node listened for a piece that did not
  come; 1.5 % (dense) to 26 % (most crowded) of home heartbeats were late
  and sent no run. An update's spread in a scenario made for the test was
  slower by less than the seeds differ.

Tried and not taken:

- a ping on the anchor's home channel alone before the listen: 7 % of
  rounds ended with the anchor's answer, and listening fell by 4 %;
- taking an anchor from ping answers alone, with no rotation's listen
  anywhere: 21 % fewer messages delivered in the strip, and worse anchors;
- opening the watch one drift early instead of three: the misses for a
  heartbeat already begun came back;
- lifting the limit of one answer a heartbeat interval: 0.5 % more
  delivered in the strip for 1.6 % of the worst relay's bucket. Left as
  it is; a change of its own if wanted.

## The change

| | as it is | as it will be |
|---|---|---|
| a heartbeat's flags | bit 6 **regular**: the heartbeat is in its sender's slot; bit 7 spare | bit 6 **timing**: the timing follows; bit 7 spare. No regular flag |
| a heartbeat's bytes | 13, or 26 with an update's section | the same, and the timing after them when the flag says so: one or two bytes |
| the timing | none | the time from the sender's latest slot on this heartbeat's channel to the heartbeat's start, in units of 12 ms, rounded down; written as a DATA's hop count is |
| the unit | – | 12 ms: the smallest with which two bytes reach the longest rotation, 195 s |
| the start | – | when the frame would have begun with an ordinary preamble, so that a hearer need not know its preamble |
| who sends it | – | a relay, in every heartbeat but a burst's and a slot heartbeat on time. A sleepy node's heartbeats carry none |
| a slot heartbeat on time | has the regular flag | carries no timing: it starts less than 12 ms after its slot |
| a slot heartbeat late | has the regular flag | carries its lateness: one byte |
| a heartbeat that is no slot's (an answer, one at a change or a channel move) | has no regular flag | carries its timing, 0 written out; one with the ordinary preamble that starts on a channel within the lateness after that channel's slot, the slot heartbeat neither gone nor skipped, is the slot heartbeat |
| a relay before its first slot is set | answers pings | sends only its burst's heartbeats |
| a neighbour's slots | timed from the last regular heartbeat heard | timed from any heartbeat with neither the ping nor the sleepy flag |
| a sleepy node's time expected | kept from the earliest regular heartbeat, moved later only by drift; another heartbeat of the anchor moves nothing | set by every heartbeat of the anchor that times its slots |
| the watch's early side | three drifts | the unit and three drifts |
| the first choice | a burst where the node has a place, then a rotation's listen | as it is: anchors taken from a burst's answers alone lost a fifth of the strip's deliveries |
| two misses in a row (a watch without the anchor's heartbeat; a rotation with no timing for the anchor) | listens a rotation | a check: a burst, begun at a random time within 247 ms, decided when it has run. A frame of the anchor heard, it stays; a relay that holds mail heard in this check and the last, and not the anchor, the node takes it; else the anchor stays and the node checks again at its second miss |
| a check without the anchor, the anchor unheard for the delivery TTL, 600 s | – | a rotation's listen: the anchor heard, it stays; else the strongest relay heard; with none, anchorless mode. 845 to 1 100 s after the anchor was last heard |
| a node out of reach of every relay | keeps its anchor for good; after a listen with nothing heard it listens again only once it has heard a frame | anchorless mode, as above |
| a reboot with a stored anchor; a relay that turns sleepy | listens a rotation | a check at once |
| an anchor the node has no timing for | times it while it chooses, else listens a rotation | counts a miss each worst-case rotation, and so checks as any node does; an answer times its sender |
| an anchor turned carried or sleepy, no other relay known | listens a rotation; none heard, anchorless mode | a check at once, which takes the strongest relay heard; none, a rotation's listen; none, anchorless mode |
| no airtime for a check's burst | – | the burst waits for it |
| a node with no place, which sends nothing | listens a rotation; keeps its anchor | as it is: its check is the listen, and it never enters anchorless mode for a lost anchor, where it could not be found |
| a burst runs | 3 734.2 ms after its last heartbeat | 3 741.9 ms: an answer may be a slot heartbeat with a section |
| an update's run of pieces to sleepy nodes | follows the anchor's regular heartbeat on its home channel | follows its slot heartbeat there only when that is on time |
| a sleepy node's listen for a piece | after its anchor's regular heartbeat | after its anchor's slot heartbeat on time |
| the relay's window for a neighbour's heartbeat due | the slot less the lateness and the drift, to the slot plus them and an airtime; 1.84 s | the slot less the unit and the drift, to the same end; about 1 s |
| the reply reserve | 845 ms, with heartbeats of 14.4 ms | 864 ms, with heartbeats of 15.68 ms |
| a heartbeat rejected | – | one with the timing flag and the ping or the sleepy flag, or whose timing is missing or written in more bytes than it needs |
| ping answers | one a heartbeat interval at most | as they are |

## Open inside the change

- **The unit on the boards.** The specification derives 12 ms, rounded
  down, where the runs above used 16 ms rounded to the nearest: a slot
  heartbeat is on time if it starts less than 12 ms after its slot, the
  channel's check included. The simulator's starts 3.9 ms after. To be
  measured on the boards with a bench-only log line, and the core's
  interface (`core-interface.md`) is to bound both ends: how soon after
  the core asks a transmission starts, and how exactly a reception's end
  is told.
- **A burst is not sure.** A relay answers one ping a heartbeat interval,
  and pings collide, so a burst may hear nothing of an anchor in reach.
  The rules rest no costly decision on a burst's silence: the node keeps
  its anchor and asks again, and listens a rotation before it gives the
  anchor up and where it still lacks the timing (the user, 2026-12-08).
  How often an anchor in reach does not answer is to be counted for each
  burst.
- **To simulate before it lands**, beside the usual scenarios: an anchor
  that reboots, so that its slots move, in a crowded and in a quiet
  network; a group that walks out of coverage and back, which must reach
  each other in anchorless mode and anchor again; many sleepy nodes that
  reboot at once.
- **When the check's burst begins.** The nodes of one anchor miss the
  same two watches and would begin their bursts within the clocks' drift
  of each other, about 40 ms, and collide on every channel. The
  specification has them begin at a random time within 247 ms, a burst's
  length: far enough apart for the channel's check to see another's
  heartbeat, near enough for one answer on their shared home channel to
  reach all of them while their bursts run. To be measured against no
  delay and against a heartbeat interval, with an anchor that reboots.
- **A heartbeat held behind another.** The core sends one heartbeat at a
  time, so a slot heartbeat that comes due while an answer waits in its
  backoffs starts later than the lateness allows, past the watch's late
  side. So it is on `main` since the burst's answers (D254); not part of
  this change, to be measured with it.
- **Figures to measure again as built:** the sleepy node's mean current
  and days (spec "Delivery", power; "Beats"; `node.md`), with the unit
  of 12 ms and the reserve of 864 ms.
- **The watch of a node with no place whose listen heard no relay** widens
  by three times the drift with no bound: 24 h out of reach it is awake
  36 % of each rotation, the whole rotation after about 2.7 days (test
  `an_unheard_node_s_watch_does_not_grow_without_bound`, ignored). For
  the user.

## Plan

1. This list. *Done 2026-12-08.*
2. The specification: heartbeat, neighbour table, relay choice, updates
   over the mesh, packet formats; `core-interface.md` and `node.md` where
   they reach it; the roadmap's decision.
3. Two agents review the specification's change apart from each other,
   one to break it, one to edit it hard.
4. The code's plan: `bark-proto` (`heartbeat.rs`, `relay/anchor.rs`,
   `relay/update.rs`, the packet's coding), the simulator's counts, the
   firmware's use of the regular flag if any.
5. Agents build, each in its own checkout; reviewed, then reviewed
   adversarially.
6. The simulations against `main` on the same seeds; the boards (a sleepy
   node and its anchor, a missed anchor, an update to a sleepy node); the
   phone.

## The code's plan

Step 4, drafted by an agent from the specification and the code and read
against both. Its section 6 lists where the specification left the code a
choice, and the choice taken.

Paths are from the repository's root.

### 1. The shape after the change

#### Wire format (`bark-proto/src/wire.rs`)

- **`Heartbeat`**
  - Loses `regular`.
  - Gains `section: Option<Section>` and `timing: Option<u16>` (whole 12 ms units). The timing flag is `timing.is_some()`; there is no separate bool.
  - `Packet::encode` writes the 13 bytes, then the section, then the timing.
  - `decode_section` (pub) is deleted. `encode_section` becomes private.
  - Callers switch to `hb.section`: `relay.rs received()`, `heartbeat_frame_at`, `bark-sim/src/update.rs` (two places), `bark-driver/examples/stream_time.rs`.
- **Flags.** `const REGULAR: u8 = 0x40` becomes `const TIMING: u8 = 0x40`.
- **Decoding** (`Packet::decode`):
  - The section is present iff `len >= HEARTBEAT_LEN + SECTION_LEN + (timing flag as 1)`.
  - The timing is read at byte 13 or 26. Anything after it is ignored, as a later format's.
  - A new `DecodeError::Timing` covers:
    - the timing flag with ping or sleepy;
    - the timing missing;
    - a first group of 0 with another after it;
    - a second byte with its top bit set.
- **7-bit groups.** Generalise `hops_len`, `put_hops` and `get_hops` to `groups_len(v, longest)`, `put_groups(b, v, longest)` and `get_groups(b, longest) -> Result<(u32, usize), ()>`. DATA calls them with 3 and maps the error to `Hops`; the timing calls them with 2 and maps it to `Timing`.
- **New constants:**
  - `TIMING_LONG = 2`
  - `MAX_TIMING = 16_383`
  - `TIMING_UNIT = 12 ms`
  - `HEARTBEAT_MAX` becomes 28 (13 + 13 + 2); its airtime is still 22.08 ms.
  - Const asserts: 13 + 1 timing byte costs one block (15.68 ms), 15 bytes the same, 28 the same as 26.
- **Encoding out of range.** `EncodeError::Timing` for a value above `MAX_TIMING`; the core saturates (see §6, item 6).

#### Slots: one value type in `node/relay/heartbeat.rs`

- `struct Slots { next: Instant, channel: Channel, interval: Duration }`, taken from the `Beacon`'s `next_at` and `rotation`.
- `Node::slots(&self) -> Option<Slots>` is `None` when sleepy, when `!heartbeats()`, or when `ping.burst.slots_wait()`. In that last case `next_at` holds an old time and must never be read.
- `Slots::since_latest(&self, c, t) -> Duration` is the time since the latest slot on `c` at or before `t`:
  - computed as `(t − (next + ((c − channel) mod 13)·T))` with `rem_euclid` over 13·T, in signed µs;
  - so "before the first slot" works with no `Instant` below zero.
- `Slots::due_on(&self, c) -> Option<Instant>` is `Some(next)` iff `c == channel` (the pending slot, neither gone nor skipped).

#### Sender: the decision at the clear check

- `start_heartbeat` keeps its budget check before the channel check, using the longest frame the current beat can become (`heartbeat_bound()`):
  - 13 bytes and the timing's longest form, 15.68 ms, for a `Slot`, and for a `Tell`, `Change` or `PingAnswer` on the pending slot's channel (it may become the slot heartbeat); 22.08 ms when the slot's section is due then. The reply reserve keeps 15.68 ms, so a bound of 22.08 ms always would defer slot heartbeats;
  - 15.68 ms otherwise;
  - a burst's 14.4 ms.
- `tell_paid_at` uses 15.68 ms (13 bytes plus the timing).
- `heartbeat_check(busy=false)`:
  - `start = now + radio::TX_START`, plus `(LONG − MIN) × SYMBOL_TIME` when the frame carries the long preamble (the start it would have had with the ordinary preamble).
  - Then `let plan = self.heartbeat_plan(beat, channel, start)`:
    - **Burst, or any sleepy heartbeat:** no timing, no slot.
    - **`Slot`:** `late = start − slots.next`. It is on time iff `late < TIMING_UNIT`, and then has no timing; else `timing = floor(late / UNIT)`.
    - **`Tell`, `Change`, `PingAnswer`** with the ordinary preamble, where `slots.due_on(channel) = Some(s)` and `s ≤ start ≤ s + heartbeat_lag`: **promoted**. It becomes the slot heartbeat, with the slot's section and the slot's timing rule.
    - **Otherwise:** `timing = Some(floor(since_latest(channel, start) / UNIT))`, 0 written out. `Answer(_)` (long preamble) is never promoted.
  - `heartbeat_frame(plan)` builds the whole `Heartbeat`, section and timing included. It replaces both `heartbeat_frame` and `heartbeat_frame_at`.
  - `section_sent` is called when `hb.section.is_some()`, no longer when `len > 13`.
  - The `Beacon` gains `sending: Option<SlotSent { on_time: bool }>`.
  - Before `radio.send` it emits the new `Trace::SlotHeartbeat { channel, slot, start, timing, promoted }`.
- `heartbeat_done(now, sent)`:
  - If `sending` is `Some`, or the beat is `Slot`, the slot passes: the existing advance of `next_at` and `rotation` moves into `fn slot_passes(&mut self, now)`.
  - Only when sent, on home, on time and no burst runs: `slot_heartbeat(now, on_time)`.
  - A promoted heartbeat also completes its own role (answer, tell or change), as today.
- `heartbeat_candidates`: for a relay with `slots_wait()`, `tell`, `change`, `alone` and `ping_answer` are filtered out. They stay owed and go once its slots are known.
- **Deleted:** the `regular:` line in the frame, and `Trace::HeartbeatSkipped { regular }`, which becomes `{ channel, slot: bool }` (true for a `Slot` beat of a non-sleepy node).

#### Receiver: `heard()` in `heartbeat.rs`

- `started = now − time_on_air(len, MIN_PREAMBLE_SYMBOLS)` for every heartbeat with neither ping nor sleepy. The long-preamble `heartbeat_airtime` is kept only for sleepy anchorless beats, which time answers (`beat_heard`).
- If `!hb.ping && !hb.sleepy`:
  - `slot_c = started − timing.unwrap_or(0) × UNIT`;
  - `neighbours.slot_heard(id, self.home, slot_c, started, interval)`.
- `Neighbours::slot_heard` (`tables/neighbours.rs`) stores the latest slot on **any** channel at or before `started`:
  - `m = floor((started − slot_c) / T)`, `beat_at = slot_c + m·T`, `beat_on = home + m`, `slotted = true`;
  - it adds a rotation if `slot_c` would fall below the clock's zero.
  - So the drift base is within T of the heartbeat (see §6, item 5).
- `beat_heard` (sleepy) and `burst_heard` are unchanged.
- Anchor: if `!ping && !sleepy && anchor == hb.id`, then the `AnchorWatch` trace as today (offset against `watch.at`), then `anchor_timed()`.
- Run of pieces: if additionally `hb.timing.is_none()` (an on-time slot heartbeat, the only relay heartbeat without timing), then `spread.slot_heard()` for the sleepy node's listen for a piece.

#### The relay's window: `slot_window` in `heartbeat.rs`

- `(at − TIMING_UNIT − drift, at + heartbeat_lag + drift + airtime(HEARTBEAT_MAX))`, where `drift = drift(at.since(n.beat_at))`.

#### The watch: `anchor.rs`

- `watch()`: early side `at − TIMING_UNIT − 3·drift`; late side unchanged.
- `anchor_heard(now)` becomes `anchor_timed()`. Every heartbeat of the anchor that times its slots sets `Watch { at: next_beat(n, interval, home), base: n.beat_at, misses: 0 }` from the neighbour entry, inside the watch or out of it. It ends a `Listen` if the anchor holds mail.
- **Deleted:** the "earliest kept, moved later only by drift" `min()`, and `rewatch()`. After following the anchor to a new home, `set_watch(None)` rebuilds the watch from the entry, whose `beat_on` is the old channel.

#### Runs of pieces: `relay/update.rs`

- `Spread::slot_heartbeat(&mut self, v, now, on_time)` always sets `slot_at = now` (pieces heard since the last slot heartbeat).
- `slot_at` moves at every home slot heartbeat sent; `run_left` and `slot_open` are set only when it is on time.
- `Node::slot_heartbeat(now, on_time)`.
- The comments that say "regular" are renamed.

#### The check becomes a burst

- `anchor.rs`: `enum Follow { Watch(Option<Watch>), Listen { ends }, Check }`.
- `listen_for_anchor(now)`, the old `check_anchor` body with `Follow::Listen`, is used for:
  - the end of the first choice or taking an anchor without timing (`watch_anchor` and `anchor_watch_at`, the `!n.slotted` branch);
  - `resume_anchor` (`boot.rs`);
  - `reconsider_anchor`'s "anchor holds mail no more, none live";
  - the fallback.
- `check_anchor(now)`, called only from `watch_anchor` after two misses:
  - If no burst is owed or running: when `!placed`, or the bucket would not keep `REPLY_RESERVE + burst_airtime()`, call `listen_for_anchor` and emit `Trace::AnchorCheck { burst: false }`.
  - Else `burst = Owed { from: now + rng.duration(0, BURST_CLEAR) }`.
  - If a burst is already owed or runs, attach to it.
  - Then `Follow::Check` and `Trace::AnchorCheck { burst: true }`.
- `heartbeat.rs`: `Burst::Going` and `Burst::Running` gain `began: Instant`, set when `Owed` turns `Going`.
  - `burst_over`: a sleepy node in `Stage::Running` with `Follow::Check` calls `anchor_checked(began, now)`, else `reconsider_anchor` as today.
  - `end_burst`: if `Follow::Check`, `listen_for_anchor(now)` (the bucket failed at the first heartbeat).
- `anchor_checked(since, now)` is the one decision for both the listen's end and the check:
  1. A frame of the anchor heard since `since`, and the anchor holds mail: keep.
  2. Else the strongest relay heard since `since` that holds mail: take it.
  3. Else, an anchor last heard carried or sleepy: `leave_anchor`.
  4. Else keep. If no frame at all was heard since `since`, set `dark`.
  - It emits `Trace::AnchorDecided { by_burst, outcome: Kept | Took | Left | Dark }`.
  - `Sleep` gains `heard_at: Instant` (last frame decoded), set in `relay.rs received()` beside `in_reach()`.
- `relay.rs`: `Timer::AnchorCheck` becomes `Timer::AnchorListen`. `check_ends` becomes `listen_ends` (only `Follow::Listen`). `checking()` means `Listen | Check`.
- Deleted: "check = listen a rotation" as the reaction to two misses.

#### Removing the regular flag everywhere

- `event.rs`:
  - `HeartbeatSkipped { slot }`;
  - `SlotPiece` docs;
  - new `SlotHeartbeat`, `AnchorCheck { burst }`, `AnchorListen { why: Reboot | Untimed | AnchorGone }`, `AnchorDecided`.
- `bark-driver/src/lib.rs`: lines 423–430 (`BusyRun` docs) and 1049 (the `slot: true` match).
- `bark-sim/src/trace.rs:81`: print the timing.
- `bark-sim/src/update.rs`: `home_beat` and `after_home_beat` keyed on a decoded heartbeat with `timing.is_none() && !ping && !sleepy`; "missed the regular heartbeat" becomes "missed the slot heartbeat"; the section via `hb.section`.
- `remember.rs:130`, `handle_time.rs:130`, `neighbours.rs:1212` and every test literal.
- `bark-fw` and `bark-node` have no uses.

### 2. What the core needs from its driver

The core has neither of these today:

- **(a) When a transmission starts.** It must know the start relative to the `now` at which it emits `Transmit`.
- **(b) How exactly `now` at `Received` marks the frame's end.** Today the core only assumes this (`relay.rs` `received_from`).

The core needs nothing about a received frame's preamble: the start is defined with the ordinary preamble, and the sender adds the preamble difference for itself.

New constant: `radio::TX_START = 708 µs`. Derivation: the shortest transmit preparation measured, 547 µs for 9 bytes, plus 161 µs to the first symbol (`docs/lean-driver-2026-10-30.md`, table at lines 101–129). Heartbeats are 13 to 28 bytes.

**Sentences for `core-interface.md`, §3, as a new rule after rule 4:**

> "A `Transmit` emitted at `now` begins on air, its first preamble symbol, `radio::TX_START` (0.71 ms) after `now`, never earlier and at most 1 ms later. A heartbeat's timing is reckoned from it (spec "Heartbeat"). A transmission that follows a clear `LbtDone` is begun in the same step, before any other work of the driver."

> "`now` at `Event::Received` is the frame's end, the last symbol, never earlier and at most 1 ms later. The core takes the frame's start as that end less its airtime with the shortest preamble, and needs no preamble length."

> "The two bounds together stay below the 3.9 ms an on-time slot heartbeat takes from its slot to its start, which the watch's early side assumes (spec "Relay choice"). To be measured on the boards."

Also:
- §2: "the core reckons slots up to a rotation, 195 s, before `now`; an instant before the clock's zero is not needed".
- §5 table: rows "Transmit start" and "Reception end" for the simulator and the firmware.
- §6: new sizes (Beacon `sending`, Burst `began`, Sleep `heard_at`). Rerun the `sizes` test and update the 100 680 B, 83 056 B and 56 B figures.

**How each driver meets it:**

- **Simulator.**
  - The first transmit phase is `rx_to_tx_us` = 765 (`bark-sim/src/phy.rs` `tx_phases`): 57 µs over `TX_START`, inside the bound.
  - Add a check in `RadioParams` (debug or scenario validation) that `rx_to_tx_us + synth_hop_us` lies in `[TX_START, TX_START + 1 ms]`.
  - `Received` is delivered at the frame's end on the node's own clock (`sim.rs` around 2117, `clock.local`). It already meets the rule.
  - The test harness (`bark-proto/tests/common/mod.rs:35`) uses `bark_proto::radio::TX_START` instead of its own 765.
- **Firmware** (`bark-driver/src/lib.rs`):
  - Today, after `deliver(LbtDone)`, `step()` returns. `bark-fw/src/node.rs` then runs `publish`, `carry.tidy().await` (flash) and the report before the next `step` performs `Transmit`, which is unbounded.
  - Change `step()`'s excursion branch: when the event delivered was `LbtDone` and the core left `Transmit`, perform it at once in the same step.
  - Stamp `Received`: pass the instant read right after `select3` resolved (`let start = self.clock.now()`, already there) through `service` into `deliver_at(event, start)`, and have `tell` take that `now`. It is monotonic, because it is read after the previous step.
  - `Radio::transmit` returns `TxTiming` (`sx1262.rs:1111` already computes `prepare` and `tx`) for the bench line in §7.

### 3. Constants

| Constant | Value | Derivation | Where |
|---|---|---|---|
| `TIMING_UNIT` | 12 ms | ⌈13 × 15 s / 16 383⌉ in whole ms (11.90 → 12) | `wire.rs` |
| Unit asserts | | `13 × Config::DEFAULT.heartbeat_max ≤ MAX_TIMING × UNIT`; `127 × UNIT = 1 524 ms > heartbeat_lag`, so one byte holds any late slot heartbeat | `node.rs` |
| `MAX_TIMING` | 16 383 | 2¹⁴ − 1, two 7-bit groups | `wire.rs` |
| `TIMING_LONG` | 2 | the longest form | `wire.rs` |
| `HEARTBEAT_MAX` | 28 bytes (was 26), 22.08 ms | 13 + 13 + 2 | `wire.rs` |
| `HEARTBEAT_RESERVE` | 15.68 ms | `time_on_air(HEARTBEAT_LEN + TIMING_LONG)`; assert at `budget.rs:343` | `tables/budget.rs` |
| `REPLIES` | 49 → 50 | unchanged formula: 13 beats × 15.68 = 203.84 ms, 391 refusals, short by 835.2 ms → ⌈835.2 / 16.96⌉ | `tables/budget.rs` |
| `REPLY_RESERVE` | 863 680 µs ("864 ms") | 50 × 16.96 + 15.68; asserts at lines 117 and 391. `send_queue.rs` `fit` stays 33 | `tables/budget.rs` |
| `burst_tail` | 3 741 880 µs | 2 847 + 872.8 + 22.08 ms, with airtime `time_on_air(HEARTBEAT_MAX)`; assert at line 204 | `node.rs` |
| Check's random start | 247 ms | the existing `BURST_CLEAR` | `node.rs` |
| Relay window | 12 + 872.8 + 22.08 ms + 2 × drift (≤ 39 ms) ≈ 0.95 s | | `slot_window` |
| Watch early side | `UNIT + 3 × drift` | | `anchor.rs watch()` |
| `radio::TX_START` | 708 µs | see §2 | `radio.rs` |

- `HEARTBEAT_DEAF`, `BURST_CLEAR` and `ANSWER_WINDOW` are unchanged: a burst's heartbeats carry no timing.
- The spec's 20.6 ms and 268 ms need no code constant; only `tell_paid_at`'s airtime changes.
- `spec_refs.rs` checks only that cited headings exist. New comments must cite existing headings ("Heartbeat", "Relay choice", "Packet formats", "Updates over the mesh", "Duty cycle cap"); "Slots" is not a heading.

### 4. Order of work, and the split

Each commit builds and passes tests.

**Piece A (agent 1, first)**
- **A1, constants.** `TIMING_LONG`, `HEARTBEAT_MAX` = 28, `HEARTBEAT_RESERVE`, `REPLY_RESERVE`, `burst_tail`, `tell_paid_at`; tests updated.
- **A2, wire refactor with no behaviour change.**
  - 7-bit groups generalised.
  - `Heartbeat.section` added; `decode_section` deleted.
  - Callers: `heartbeat_frame_at`, `relay.rs received`, `bark-sim/src/update.rs`, `stream_time.rs`.
- **A3, driver contract.**
  - `radio::TX_START`, harness and sim parameter tied to it.
  - `Radio::transmit` returns `TxTiming`.
  - Firmware performs `Transmit` in the same step; `Received` stamped at the wake.
  - Bench tx line; `core-interface.md` §2, §3, §5 text.
- **A4, the flag swap, behaviour preserved.**
  - Bit 6 means timing; `timing: Option<u16>`; the rejection rules; `regular` removed everywhere; `HeartbeatSkipped { slot }`.
  - Stand-in in the core so behaviour is exactly today's:
    - the sender writes `None` for a relay's `Slot` and for sleepy or burst heartbeats, `Some(0)` for every other relay heartbeat;
    - the receiver treats `!ping && !sleepy && timing.is_none()` as today's regular.
  - Tests change mechanically.

**Piece B (agent 2, on A)**
- **B1, one commit, the real timing.** Splitting it would have receivers misread the stand-in.
  - Functions: `Slots`, `heartbeat_plan`, `heartbeat_check`, `heartbeat_done` / `slot_passes`, `heartbeat_bound`, `heartbeat_candidates` gating, `Trace::SlotHeartbeat`, `heard()`, `Neighbours::slot_heard`, `slot_window`, `watch()`, `anchor_timed`.
  - Deleted: `rewatch` and the earliest-keeping.
  - Runs only after an on-time home slot heartbeat; `spread.slot_heard` only on untimed heartbeats; sim `home_beat`.
  - Tests.
- **B2.** Sim counters for the timing, and the bench pairing line (§7).

**Piece C (agent 3, in parallel from the base)**
- **C1, the check as a burst.**
  - Functions: `Follow`, `listen_for_anchor`, `check_anchor`, `anchor_checked`, `Burst.began`, `burst_over`, `end_burst` fallback, `Sleep.heard_at`, `Timer::AnchorListen`.
  - Traces: `AnchorCheck { burst }`, `AnchorListen`, `AnchorDecided`.
  - Tests.
- **C2.** Sim counters for checks.

**Last:** the `core-interface.md` §6 sizes, and the note's "Done" log.

**Overlap between B and C** is textual only:
- `anchor.rs reconsider_anchor`: B deletes the `rewatch` call; C renames the `check_anchor` call.
- `watch_anchor`: C changes the call on two misses and the `!slotted` branch; B touches only `watch()`.
- `heartbeat.rs`: B does not touch `Burst`, `burst_sent`, `burst_over` or `end_burst`; C touches nothing else.
- `event.rs`: different variants.
- `bark-sim/src/counts.rs`: adjacent match arms.
- `tests/sleepy.rs`: B rewrites the watch tests and C the check tests (different functions).

Merge order: A, then B, then C rebased.

### 5. Tests

**Go or are rewritten**
- `tests/sleepy.rs`:
  - `heartbeats_out_of_slot_do_not_move_the_watch` → *a long-preamble answer with timing keeps the watch on the slot*.
  - `a_sleeping_node_s_watch_ignores_its_anchor_s_answers` → *answers time the watch; no miss and no check*.
  - `checking_the_anchor` → the burst outcomes below.
  - `a_sleeping_node_keeps_its_anchor_through_its_bursts`, `a_node_whose_anchor_is_gone_chooses_again`, `a_node_out_of_reach_keeps_its_anchor`, `a_sleepy_node_whose_anchor_is_silent_tries_again`: expect a burst, not a listen of a rotation.
- `tests/burst.rs`: `Sent.regular` becomes "slot heartbeat by `Trace::SlotHeartbeat`" plus `timing`. Affects `check_burst`, `check_slots_after`, `a_slot_due_in_a_burst_goes_on_time`, `a_relay_forgets_a_neighbour_s_slots_at_its_burst`, and lines 910 and 931 (`HeartbeatSkipped { slot }`).
- `tests/update.rs`: `regular_on_home` (1089) and 1260 become "untimed heartbeat"; plus a late case (below).
- `tests/mac.rs` (176, 212, 351), `first_fix.rs:91`, `routing.rs:1620`.
- `node/relay/tests.rs`: 45 sites. `a_burst_or_a_change_waits_for_the_watch`, `a_move_counts_no_slot_it_did_not_listen_to`, `a_slot_during_a_move_is_on_time_with_a_hand_over_queued` check their assertions.
- `wire.rs` proptests: round-trip with section and timing; the "every flag" test.
- `budget.rs` asserts.

**New**

*Wire*
- Timing 0 is written out as one byte.
- 127 → one byte, 128 → two bytes, 16 383 → two bytes.
- Section plus timing at 27 and 28 bytes; timing flag with 16 to 26 bytes reads the timing at byte 13 and no section.
- Rejected:
  - flag with ping; flag with sleepy;
  - flag and no byte; flag at 26 bytes with no byte after the section;
  - `0x80 0x05` (first group 0 with another);
  - second byte with its top bit set;
  - bit 7 ignored.

*The slots table, one test per row (`relay/tests.rs`, using `before_a_slot`)*
- On time on a clear channel: no timing; start − slot ≈ LBT + `TX_START` < 12 ms.
- Late after a busy check: one byte, equal to ⌊lateness / 12 ms⌋.
- Answer, change and channel-move heartbeats: timing equal to ⌊since the latest slot on that channel / 12 ms⌋, 0 written out.
- A burst's heartbeats and a sleepy node's carry none.

*Promotion*
- A ping answer taken before the slot whose clear check falls after it on the slot's channel: it is the slot heartbeat. It carries the section, no timing if on time, the slot is not sent again, and the answer counts as given.
- The same with a long-preamble `Answer`: not promoted; the slot heartbeat follows.
- The same past `heartbeat_lag`: not promoted.

*Receiving*
- A neighbour timed from an answer (any d): `beat_at` and `beat_on` equal the true slot grid within one unit; the window opens at most one unit before the next.
- The watch timed from a late heartbeat: the next on-time one falls inside the watch. This is the bug this change fixes.
- An anchor's heartbeat out of the watch resets it.

*Relay before its first slot (boot burst owed)*
- A ping heard gets no answer until the burst's last heartbeat; a change waits.
- Without a burst (own reboot), an answer before the first slot carries a timing reckoned backwards.

*The check*
- Two misses → `Trace::AnchorCheck { burst: true }`; the first burst heartbeat comes within [0, 247 ms] of the second watch's close.
- The decision comes at `burst_ends`:
  - (a) the anchor answers → kept;
  - (b) only another relay answers → taken;
  - (c) frames heard but no relay → kept;
  - (d) nothing heard → kept and `dark`; no new check until a frame, then two misses.
- A burst already running at the check (app scan) → decided at its end, with `since` = its start.
- Bucket short at the check, and no place → `AnchorCheck { burst: false }` and a listen of a rotation.
- Bucket short only at the first heartbeat → falls back to the listen.
- Anchor last heard carried, none other heard → anchorless. Do this both for a check and for a listen.
- Reboot with a stored anchor → listen; an anchor without timing at the end of the first choice → listen.

*Updates*
- A run follows only an on-time home slot heartbeat.
- A late one (busy first check) → no run, and the sleepy node does not listen.
- `slot_at` still moves on a late one.

*Driver* (`bark-driver` fake chip)
- A clear `LbtDone` followed by `Transmit` is performed within the same `step`.
- `Received` carries the wake instant.

### 6. Where the specification is hard to build as written, or leaves a choice

1. **The start is not known to the core.** Adopt `radio::TX_START` and the §2 contract.
   - Choice: the shortest measured lead, "never earlier, at most 1 ms later", so the watch's late side never shrinks.
   - The spec's 3.9 ms (3.1 + 0.8) matches the simulator: 3.12 + 0.765.
2. **The firmware cannot meet any bound today.** Work runs between the step that delivers `LbtDone` and the step that transmits (`carry.tidy()` writes flash, and a page erase held the processor 85 ms per D193). Choice: perform the `Transmit` in the same step.
3. **The reception's end.** The firmware reads the clock after the interrupt status and buffer reads, inside `tell`. Choice: stamp at the wake. The residual latency is measured with the bench line, not designed away.
4. **Slots before the first, before time zero.**
   - Sender: signed `rem_euclid`, so no `Instant` goes negative.
   - Receiver: store the latest slot of any channel at or before the start, adding a rotation if that would fall below zero. That case only arises when the receiver's clock is under T; the firmware's `EPOCH` is 1 260 s, so only the simulator's first seconds.
5. **"The drift since that heartbeat."** A slot up to a rotation before the heartbeat would overstate the drift by up to 39 ms. Storing the latest slot on any channel brings the base within T, an overstatement of at most 3 ms. Choice: that.
   - `slot_passed` still re-bases onto an unheard slot (unchanged behaviour); worth a sentence in the spec's "Neighbour table".
6. **Configurations whose rotation exceeds what two bytes reach.** Several tests set `heartbeat_max` to an hour (`relay/tests.rs:542, 631, 722`). Choice: the core saturates at `MAX_TIMING`, and the simulator's scenario rejects `heartbeat_max_ms` above 15 122 ms (13 × 15 122 ms fits in 16 383 units).
7. **What a promoted heartbeat carries.** The spec says a move's heartbeats and answers go "without an update's section", and also that a promoted one "carries what the slot heartbeat would". Choice: the slot's content wins (as `burst_tail`'s 22.08 ms assumes), and the promoted heartbeat completes its own role too. The test for promotion is on the start, not on when it fell due, as the spec says.
8. **The frame's length is not known until the clear check.** The budget check before the channel check uses an upper bound (22.08 or 15.68 ms). The bucket only fills meanwhile, so the bound is safe; it may defer a heartbeat by a few ms in rare cases.
9. **A slot heartbeat held past the lateness** (open item). It still goes, with its real lateness, two bytes if over 1 524 ms. The spec's "one byte" holds within the lateness only.
10. **An answer due before the relay's first slot "waits".** Choice: it stays owed and is judged when its time comes after the slots are known, under the one-answer-per-interval rule. It may arrive after the asker's burst has run, and is then a timed heartbeat like any other.
11. **The check's burst, owed and not yet begun.** "Decides … by what it heard since the burst began": `since` is the first heartbeat's start (`Burst.began`). The bucket is asked twice, at the check and at the first heartbeat; failing either falls back to the listen.
12. **"Heard nothing at all" versus "heard no relay".** Today's code sets `dark` when no relay was heard. The spec separates the two. Choice: the spec's, via `heard_at`.
13. **A listen ends at once on the anchor's timing heartbeat; the check's burst does not.** The spec says nothing of ending the burst early. Choice: decide only when the burst has run.
14. **The `AnchorWatch` offset changes meaning.** It is now measured against a slot estimate that runs up to one unit late, so an on-time heartbeat shows about +3.9 ms. The simulator's `watch_early` then means "earlier than the estimate", not "earlier than the slot".
15. **Before a relay's first slot, `Beacon.next_at` "holds an old time".** Every new read of it goes through `slots()`, which is `None` then.

### 7. Counting and the bench line

**The simulator already gives these on `main`**, to compare on the same seeds: delivered; `listen_s_per_h`; `current_ma` and its parts; `watches[heard, missed]`; `watch_listen_us`; `watch_early`; `anchor_checks`; `boot_airtime` (burst and answer); `heartbeats_skipped`; slot-piece fates and opens.

**Additions**
- **Checks.** `anchor_checks[burst, fallback]`; listens by cause `[reboot, untimed, anchor gone]`; their sum is `main`'s `anchor_checks`. `decided[check|listen][kept, took, left, dark]`. Sleepy-node burst airtime spent on checks.
- **Timing.** Relay heartbeats by `[slot on time, slot late, promoted, other]` × timing length `[none, 1, 2]`. Airtime the timing adds, per relay per hour. Slot-heartbeat lateness as a histogram at 1 ms, from `Trace::SlotHeartbeat`.
- **Runs.** Home slot heartbeats late, so no run; pieces a sleepy node listened for that did not come.
- **Missed watches by cause**, from the simulator's knowledge of when the anchor sent on that channel:
  - the heartbeat started before the watch opened;
  - it started after the watch closed (late);
  - it went inside the watch and was lost;
  - none was sent (skipped or held).
  - This needs each relay's last heartbeat starts per channel in the simulator, and `AnchorWatch` to carry `opened` and `closed` instants. The fourth note column, "watches missed for a late heartbeat", comes from this; it cannot be produced on `main`, so compare it with the note's figures.

**Bench line** (bark-driver, behind a build flag like `BENCH_DEAF_TO`)
- The core emits `Trace::SlotHeartbeat { channel, slot, start, timing, promoted }` in the same `tell` as the `Transmit`; it is already logged as `{:?}`.
- In `perform(Transmit)`, the driver logs `tx: asked_us=<core now> settx_us=<t0 + prepare> done_us=<settx + tx> air_us=<airtime>`, all on the core's clock.
- Actual start = `done − air`, or `settx + 0.16 ms`. Against `slot` it gives the slot heartbeat's start relative to its slot; against `start` it gives the error of `TX_START`.
- On the hearing board, `AnchorWatch { offset_us }` over hours gives the transmit and receive errors combined: the spread of on-time offsets around +3.9 ms. This settles the open item on the unit.

## Done

- 2026-12-08: the measurements above; the list; the user's yes, with the
  answer limit kept and the unit to be settled on the boards.
- 2026-12-08: the specification's draft (step 2): `protocol.md` and the
  roadmap's D274; `phone-link.md`, `node.md` and the manual say nothing
  the change makes untrue. Two reviews (step 3), one to break it and one
  to edit it, apart. Taken from them: a heartbeat becomes the slot's by
  when it starts, not by when it falls due, and is then the slot
  heartbeat in every respect; a heartbeat that is no slot's writes a
  timing of 0 out, so that only a slot heartbeat on time goes without;
  the long preamble's answers never become a slot's; the sleepy flag
  excluded where slots are timed; a node with no place listens a
  rotation; one definition of the listen for the anchor; the reserve and
  the channel move's figures with the timing; the flag named timing; the
  term slot heartbeat. The list above is as the specification now reads.
- 2026-12-08: a second review, to break the corrected text. Taken: the
  check's burst begins at a random time within 247 ms; a node with no
  timing for an anchor it takes listens for it, whenever it takes it; a
  listen or a check never keeps an anchor last heard carried or sleepy;
  a section is read by the heartbeat's length; the reserve is 864 ms; a
  burst ended sets the first slot as one gone. Not taken: dropping the
  rule that makes an answer on the slot's channel the slot heartbeat
  (the user asked for it); skipping a slot heartbeat held past the
  lateness (left with the open item above, to be measured).
- 2026-12-08: the anchor's rules settled with the user, who pointed out
  that a node out of reach that keeps a silent anchor is of no use to
  anyone, that frames without a relay are no reason to stay anchored, and
  that a burst is not sure. The specification's "Relay choice" rewritten
  to them: a check of the anchor, a listen for the anchor, an anchor
  unheard; the state of a node that heard nothing is gone. The plan's
  phase 6a (`docs/good-order-2026-11-29.md`). The code's plan below was
  written before this: its piece C is to be planned again from the
  specification as it now reads.
- 2026-12-08: a review to break the anchor's rules. Taken, and the rules
  made one path for every loss, as the review proposed: a miss is a watch
  without the anchor or, with no timing, a rotation; every second miss
  is a check; no route to anchorless mode but the one past 600 s; a node
  with no place keeps its anchor; every check begins at a random time; no
  check while a listen runs. A check takes another relay only when it
  heard one, and not the anchor, in the check before as well: one burst
  with the anchor's answer lost and another relay's heard would else move
  every node of that anchor at once, and a node at an edge would change
  back and forth; to be measured against taking it at the first.
  Found false and removed: that after the delivery TTL the anchor holds
  nothing for the node. To measure, not yet in any figure above: a node
  out of reach in anchorless mode sends 26 s an hour where it sent 0.2 s,
  and no longer widens its watch without bound; the figures of D274 were
  taken with such nodes still anchored. Left for the measurement: a node
  at the edge of coverage that goes between anchored and anchorless, and
  the beats of many nodes that take one relay at once. The next reader
  of these rules is the agent that plans piece C from them.
- 2026-12-08: piece B built (branch `bt-b`, three commits): the timing
  itself, the corrections from piece A's review, and the simulator's
  counters. As built, where the plan above differs: the driver begins
  any transmission as soon as the core has handled the event that asked
  for it, not only one after a clear check, and `TX_START` is an
  estimate to be measured (`docs/core-interface.md`, rule 11, replaces
  the two quotations in section 2 above); a receiver keeps a slot before
  its clock's zero as the first after it; missed watches by cause are
  not counted. Against piece A's stand-in on seeds 1 and 2: missed
  watches 0.4 to 5 % fewer, checks of the anchor 4 to 6 % fewer, a
  sleepy node's listening 1 to 2 % less in the strip and at capacity,
  deliveries and the 90th percentile of latency within what seeds vary.
  It costs a relay 9 to 88 ms of airtime an hour. Slot heartbeats late:
  1.6 to 1.9 % in the dense network and the district, 5 to 6 % in the
  dark groups, 11 % at capacity, 17 to 18 % in the strip; each carried
  one byte. In a district with an update, 3.8 % of home slot heartbeats
  were late and began no run, and sleepy nodes stored 2 % fewer pieces.
  No other heartbeat became a slot's after the networks settled: that
  rule is covered by unit tests only. The image is 606 168 bytes, 40 of
  40 blocks. Under adversarial review.

## Piece C, planned again (2026-12-08)

Planned from the specification's "Relay choice" as it reads after the
anchor's rules were made one path. It replaces piece C in "The code's plan"
above. The code today still has the old rules: the check is a rotation's
listen, a node that heard nothing is a flag, and a stored anchor with no
entry in the table is never counted as missed.

### What the reading found in the specification

Each is closed by the smallest wording; those that change a rule wait for
the user.

1. "or since its boot if that is longer ago" reads the wrong way round.
   Meant: 600 s from the anchor's last frame, counted from the boot if
   none was heard since.
2. A node with no place whose anchor turns carried or sleepy: one rule
   keeps its anchor, the other never keeps such an anchor. Proposed: it
   keeps it, as without a place it cannot be found in anchorless mode
   either.
3. "Switching" allows a move only while the node listens a rotation; the
   code, on `main` too, moves with the margin on any heartbeat it hears
   while it chooses, in a window or at a burst's end. Proposed: the
   specification says what the code does; walkers depend on it.
4. "and so too in its last check": any relay that holds mail, not the same
   one; a frame of the anchor heard between the two checks, or a change of
   anchor, clears it; a listen is not a check.
5. What a check decides by, when its burst waits: what it heard since the
   check began, or since the burst began if that is earlier (a burst that
   already ran). It counts no miss while a check is owed or runs.
6. "Heartbeat" says a burst begins only if the bucket keeps the reserve,
   which the code reads as dropped; a check's waits. To be said there.
7. The anchor turning carried or sleepy during a check or a listen takes
   effect at its end.
8. A check with a burst already owed, as the boot's after a power-on
   reboot, joins it; the boot's burst keeps its start at boot.
9. A node with no place "has heard a frame": any frame decoded; the place
   held at the listen's end decides; a place gained ends the wait.
10. "A frame of the anchor": any frame decoded whose sender is the anchor.
11. "845 to 1 100 s" should be about 800 to 1 100 s: the listen begins at
    the first check at or past 600 s. The first row of the check's table
    that holds decides.
12. A miss: a heartbeat of the anchor that does not time its slots does
    not prevent one; an anchor with no timing counts rotations from when
    it was taken, the boot, or the last decision.
13. "First choice" and "Switching" disagree on the margin at the first
    choice: the margin applies during the listen, none at its end, among
    the relays heard in it.
14. An anchor with no entry has no level to hold a margin against: no
    switch during that listen; its end decides.
15. "Checks it at once" means the check begins now and its burst within
    247 ms.

### The types

```rust
struct Anchored { anchor: Anchor, heard_at: Instant, follow: Follow }

enum Follow {
    Choose  { since: Instant },                              // the first choice's listen
    Asleep  { expect: Expect, missed: bool, others: bool },  // others: the last check heard a relay that holds mail, not the anchor
    Unheard { expect: Expect },                              // no place, and its listen found no relay
    Check   { began: Instant, others: bool },                // its burst owed, going or running
    Listen  { since: Instant },                              // the listen for the anchor
}
enum Expect { Watch { at: Instant, base: Instant }, Rotation { ends: Instant } }
```

`heard_at` is the anchor's last frame heard: the entry's when taken, the
boot after a reboot. Gone: the flag of a node that heard nothing, the
choosing mark, the count of misses, and the watch that fell due at once.
The burst's states gain when it began, and its marks whether it waits for
the bucket. `Follow::Check` holds only while a burst is owed, goes or
runs, asserted beside the due times. The node's size outside its tables
changes by 0 to 16 bytes; the `sizes` test and `docs/core-interface.md`,
"Memory", get the real figures.

### The functions

- `expect_for(entry, now)`: a watch from a slotted entry, else a rotation.
- `take_anchor`, `begin_check(why)` (a node with no place listens
  instead), `check_delay()`, `check_decided(since)` (the table),
  `listen_for_anchor(why)`, `listen_ended`, `count_miss`,
  `anchor_timed`, `frame_heard(sender)` (from every frame received),
  `anchor_left` (it turned carried or sleepy), `leave_anchor(why)`.
- `reconsider_anchor` split by purpose: `first_anchor`, `choice_made`,
  `switch_while_listening`, `follow_anchor`.
- `burst_due_at()`: the one time a burst is due, later by the bucket when
  it waits; used by the candidates, by `take_heartbeat` and by the radio's
  due time, which today ignores such a wait.
- A reboot with a stored anchor, turning sleepy, and the anchor gone with
  no other relay: `begin_check` at once.

### Due times

| | enters at |
|---|---|
| a miss: a watch's close or a rotation's end | `Timer::AnchorWatch`, from `expect`; never none while asleep |
| a listen's end | `Timer::AnchorListen` |
| the first choice's end | `Timer::AnchorChoice` |
| a check | none of its own: its burst by the heartbeat job, its decision at the burst's end |

### Traces

`AnchorCheck { why }`, `AnchorChecked { anchor, outcome }`,
`AnchorListen { why }`, `AnchorListened { outcome }`, `Anchorless { why }`.
`bark-fw/scripts/checks.py` matches the first by its start.

### The simulator

Switches: the check's start (at once, within 247 ms, within the anchor's
heartbeat interval) and taking another relay at the first check. Counters:
checks by cause and outcome, bursts that waited for the bucket and how
long, listens by cause and outcome, anchorless by cause, and for each
check's burst whether the anchor was heard, not heard though in reach, or
out of reach; the time from losing every relay to anchorless mode and
back. Scenarios: an anchor's restart needs only files; a group that walks
out and back needs members that hear each other while out of reach of the
rest; many sleepy nodes rebooting at once needs a restart of the nodes
nearest a point.

### Commits

1. The types, with no change of behaviour.
2. The burst: when it began, one due time, the wait for the bucket.
3. Misses of an anchor with no timing, by rotations.
4. A listen ends as specified; the out-of-reach test rewritten.
5. The check as a burst: its table, the 600 s row, the traces.
6. Checks at once: reboot, turning sleepy, the anchor gone; no place.
7. The switches. 8. The counters. 9. The scenarios. 10. Documents.

No change to the firmware's own code or to stored layouts. The image is
expected to stay within 40 blocks: about 2 to 4 KB added, up to 1 KB
removed, 10 KB of room.

### Settled with the user (2026-12-08)

Of the fifteen: 2, an anchor that says it is carried or sleepy is kept by
no node, with a place or without, as only a fixed relay holds mail; a
node with no place is then without an anchor until it hears a relay.
3, the specification says what the code does. 4, 5 and 11 as proposed.
The rest are wording. All are in the specification.


### Measured on the boards (2026-12-08)

Four relays on a desk for 25 minutes, 814 slot heartbeats, from the
core's `SlotHeartbeat` trace and the driver's `tx:` line:

- A slot heartbeat on a clear channel is on air 6.1 to 7.5 ms after its
  slot, the median 7.1 ms. The simulator has 3.9 ms. The unit of 12 ms
  keeps 4.5 ms over it; a unit of 8 ms would keep under 1 ms.
- 103 of the 814 were late, 12 ms or more, up to 436 ms; each carried its
  timing, and none without a timing was late.
- The first symbol is on air 2.17 ms after the core asks (1.74 to 2.55),
  where `TX_START` says 0.71 ms: each timing is about 1.5 ms off. The chip
  is told to send 1.92 ms after the core asks, where the frame's
  preparation takes 0.55 ms: the rest is thought to be the trace lines
  written to the log before the transmission. The driver is changed to
  write them after it (branch `bt-d`); then measured again, and the
  constant set from that.
- Measured again with the driver writing a step's log lines after its
  transmission (branch `bt-d`), 489 heartbeats: the first symbol is on
  air 1.59 ms after the core asks (1.39 to 1.94), of which the core's
  handling 0.46 ms, the frame's preparation 0.85 ms and the chip 0.28 ms;
  a slot heartbeat on a clear channel is on air 5.6 to 7 ms after its
  slot, the median 6.6 ms. `TX_START` becomes 1.59 ms. The heartbeat's
  deaf time, 19 ms, assumed a lead of at most 1.1 ms: it and the figures
  derived from it, the burst on a clear band among them, move by half a
  millisecond a heartbeat, for the user to clear.


### Review of piece C (2026-12-08)

An adversarial review left failing tests; each finding and its fix:

- An anchor turned carried or sleepy during a listen, or a check whose
  burst was owed, was left at once for a relay live in the table: the
  check or listen now goes on and its end decides.
- The same in the first choice took the live relay at once, or, with
  none, waited without saying so: the choice goes on and its end leaves
  the anchor as any node does; the specification says so in four words.
- A check's burst that waited for the bucket outlived a turn to relay
  and went as a relay's: the burst owed only for the check ends with
  the sleepy mode.
- A listen ended at once by the anchor's heartbeat, and a move to a much
  stronger relay in a check or a listen, were not traced: a check ends
  only through `check_over` and a listen through `listen_over`, which
  trace it.
- A turn to sleepy with no relay was not traced as anchorless: giving
  the anchor up traces why, `TurnedSleepy` among the causes.
- A check whose burst ended without running would have stayed a check
  for ever, held only by a debug assertion: each step ends such a check
  as kept.
- The simulator timed a check served by a burst under way as if it began
  its own, and counted an anchor heard carried or sleepy as missed in
  reach: `AnchorCheck` says whether a burst serves it, and both are
  counted apart.
- Texts still gave the burst on a clear band as 247 ms, and D274 845 s:
  corrected, the code naming `BURST_CLEAR`.
- Not fixed: the widening watch of a node with no place (open, above).
