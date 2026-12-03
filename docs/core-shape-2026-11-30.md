# The core's shape: the plan, 2026-11-30

Phase 3 of `docs/good-order-2026-11-29.md`: the protocol core tidied without a change
of behaviour. This note plans the shape the code should have; it is filled in part
by part as each is read again and planned. No part is built before phase 2 is on
`main`. Every step is checked by the simulator giving the same output byte for byte
on the kept seeds, every scenario, and by the core's tests.

## 1. What is due, and when to wake

### How it is

The core is driven by `handle(event, now)`, after which the driver asks
`next_wakeup()`. Two functions in `bark-proto/src/node/relay.rs` must agree, and are
written apart:

| `fire(now)`: does what is due | `due_at()`: says when to wake |
|---|---|
| `burst_over_due(now)` → `burst_over` | `burst_ends()` |
| `free && boot.due(now)` → `finish_boot` | `choice(boot.next_wakeup())` |
| `listen.check_due(now).filter(free)` → `anchor_checked` | `choice(listen.choice_at())` |
| `free && listen.choice_due(now)` → `reconsider_anchor` | the same entry |
| `watch_anchor(now)`, every time | `listen.window_ends()` |
| `free && sweep.move_at() <= now` → the move | `choice(sweep.move_at())` |
| `power_timers(now)`: levels read every time, and two times | `power_wakeup()`: the two times |
| `gps.fire(situation, now)` | `gps.next_wakeup(situation)` |
| nothing | `still_wakeup()` |
| `forward_timers(now)`: the ACK wait | under the hand-over job, `flight_wake()` |
| `own_alone(now)`, every time | nothing: a neighbour's expiry wakes it elsewhere |
| `delivery_timers(now)`: expiries, every time | `delivery_wakeup()` |
| `expire_update(now)` | `spread.expires_at()` |
| nothing | `own.app_ready_at`, `next_slot_edge()` |

`free` is `chooses(now)`, and `choice(t)` is `choice_after(t)`: the same condition
said twice, once as a test and once as a time. The jobs that need the radio have
the same split: `start_job(job, now)` tests `burst_holds`, `awaiting_ack` and each
job's own `…_due(now)`, and `ready_at(job)` gives a time under the same conditions,
written again. The heartbeat, the status frame and the update each repeat it inside
(`beacon_due` against `heartbeat_ready_at`, `start_status` against
`status_ready_at`, `Spread::due_at` against `Spread::ready_at`).

A line missing on one side is a node that never wakes for something due, or one
that wakes for nothing, without end: the field hang of 2026-11-28 was the first.
The tests that no wakeup is left due after a `handle` catch the second kind, case
by case.

### How it will be

One list of timers, as the jobs already are one list (`JOBS`):

```rust
enum Timer { BurstEnd, BootEnd, AnchorCheck, AnchorChoice, AnchorWatch, Move, Role,
             Gps, Still, Delivery, UpdateExpiry, SlotEdge, AppReady }

/// When `t` is due; `None` while it is not set or may not go.
fn at(&self, t: Timer) -> Option<Instant>;
/// What `t` does once due. After it, `at(t)` is later than `now` or `None`.
fn run(&mut self, t: Timer, now: Instant, emit: &mut dyn FnMut(Action));
```

`fire(now)` runs each timer whose `at` is at or before `now`, in the list's order,
and `due_at()` is the least `at` of the list and the jobs. There is nothing else to
keep in step: a timer that may not go while a burst runs says so once, in its `at`.
What `fire` does every time without a time of its own is given one: a level that
holds now is due now, and a level that cannot change before an event has no timer
and is done where the event is handled.

A job is the same pair: `ready_at(job)` and `start(job)`, with `start_job` no more
than "ready by now, then start". Each job's own conditions move into its
`ready_at`.

One debug assertion in `handle` states the contract the tests check case by case:
after `fire`, no timer is due at `now`.

### Order of work

1. The timers with a time on both sides today, one at a time: burst end, boot end,
   anchor check and choice, the move, the update's expiry.
2. The role (`power_timers`): its two times as timers, its levels handled where a
   battery reading, a fix or a change of power arrives.
3. The watch for the anchor, the delivery's expiries, the application's message
   with no way on: each given its time, or moved to its event.
4. The jobs: heartbeat, status, update, sweep, hand-over, reply.
5. The assertion, and the case-by-case tests it replaces.

Each step lands alone, with the same simulator output before and after.

Steps 1 to 3 are done (2026-12-02): `fire` runs the timers of the list and nothing
else, and the table above shows how it was. Two of them changed what a node does,
by a few milliseconds: a node that turns sleepy begins the watch for its anchor in
the same event, so its first beat waits for the watch to close (spec "Beats"), and
a leaving relay turns sleepy in the event that ends its flush. Against `main` on
the same seeds, 15 runs of seven scenarios were the same to the byte; ratio
delivered in `dense-power` −0.04 ± 0.03 points (10 seeds), in `district-x64`
−0.15 ± 0.14 (16), in `district-x64-install` +0.34 ± 0.12 (3); nothing
unaccounted.

Steps 4 and 5 are done (2026-12-02): a job starts when its `ready_at` says so, and
one assertion at the end of `handle` states that nothing is left due. The
simulator's output is the same to the byte as before on every scenario. Three
things are not as planned above:

- The update job keeps a start condition of its own. It looks for a piece whenever
  the radio is free, and a look that finds none holds the next piece off a pace, so
  how fast an image spreads hangs on how often the node is woken. Saying its
  conditions once changes that speed; it waits for the update's rethink
  (`docs/good-order-2026-11-29.md`).
- The sniff's window, the send queue's feed and the time the application may send
  again stay beside the lists in `due_at`: each has its place among an event's
  steps, which `fire` would not keep. Only the slot's edge became a timer.
- With the research switch `sleepy_listens`, a message that entered an empty
  delivery queue left a wakeup due at once; the assertion found it, and the first
  retry now comes a retry after the oldest message.

## 2. States as types

### How it is

The node's state outside its tables is held to 1 KiB, which the test `sizes`
checks, and stands at 1 024 bytes: a change that grows it follows one that
shrinks it. These states are kept as fields that must agree:

| state | fields | what can be written and means nothing |
|---|---|---|
| a sleepy node's follow of its anchor (`Listen`, `Sleep`) | the watch's two times, the check's end, the misses, apart from the mode and the anchor | a watch during a check, which a timer then drops; a watch with no anchor; all of it on a relay |
| the place (`Motion`) | eleven fields | a carried node with a map point, or with a run of far fixes; the still mark of a node that is not carried |
| the GPS's role (`gps::Role`) | a copy of the mode's tag | a sleepy role on a relay; kept apart by a call beside every change of mode |
| the boot (`Stage`, `Boot`) | the stage, and the end of the first rotation as an option | an end outside the boot |
| a time in whole seconds | 0 for none in the GPS and the place, `u32::MAX` in the drain and for the node alone | |
| a message in the delivery queue (`Queued`) | the neighbour it waits for, `NONE` for none, beside what holds only when it waits for none | the flush's mark on a message that waits for a neighbour |
| the heartbeat's reach | a count as an option, and what is left of it apart | what is left of no count |

### How it will be

Each as a type that can hold only what is meaningful, the accessors other parts
use kept:

- `Stage::Booting { from, ends }`.
- `Mark`, a whole second that is never 0, and `Option<Mark>` for none.
- `Motion` as `Unplaced`, `Fixed { at, by }` or `Carried { at, since, stood }`, with
  what a fixed node keeps of its fixes under `by`. 24 bytes less.
- The follow inside the sleepy mode: the anchor with `Watch` or `Check`, so that
  there is none without an anchor and none on a relay.
- The GPS's searches inside the sleepy mode and its watch inside the relay's.
- `Queued` holds a message `Here { flushed, relay_home }` or `For(neighbour)`;
  what is kept over a reboot keeps its bytes.
- The reach as one option of both.

Left as they are: a neighbour's entry, whose flags are the heartbeat's as heard,
and the burst, already a type. The update's phases wait for its rethink. The
status job's frame, the heartbeat's and the update's, and the hand-over's phase
are the polite sender's, part 3.

### Order of work

1. The size test prints its margin.
2. The boot's stage.
3. The whole-second marks.
4. The place.
5. The follow of the anchor.
6. The GPS's role.
7. The delivery queue's message.
8. The heartbeat's reach.

Each lands alone, with the same simulator output before and after.

All eight are done (2026-12-03). The simulator's output is the same to the byte
after each step on 21 scenarios, and after all of them on the city-size ones. The
node's state outside its tables is 992 bytes, 32 under its bound; the firmware
grew by 1.1 kB. What is kept over a reboot keeps its bytes. One thing differs
that no run reached: a node that turns sleepy starts with nothing kept of an
earlier time as a sleepy node, where the duty-cycled receive's end was kept
before.

## 3. One polite sender

### How it is

A heartbeat, a status frame and a piece of an update are each sent the same way
(spec "Heartbeat"): the bucket is asked, the channel is checked, a busy check
is followed by a random backoff, and the third busy check gives the frame up.
The count, the backoff and the giving up are written out in each of the three.

### How it will be

`mac::check_again` says the rule: from the busy checks so far, when to check
again, or that the frame is given up. Each job keeps what is its own: what it
sends next, the reserve it leaves in the bucket, and what giving up means for
it. The hand-over is not one of them: it gives up by time, not by count, with a
shorter backoff (spec "Hand-over"), and has its own type (`node/transfer.rs`).

The frame under way stays with each job. A common type for it would add a
field to the status job, whose three fit in 16 bytes, and would say nothing the
rule does not.

Done (2026-12-03): the simulator's output is the same to the byte on 21
scenarios.

## 4. Constants once

### How it is

`Config` has 34 fields of three kinds, not told apart: what the board or the
driver knows of this node (its position, identity, transmit power, stored
state, battery levels, image version, the kind of reboot), the protocol's
numbers, and switches for research (`sleepy_listens`, `home_override`). Most of
the protocol's numbers exist twice, as a constant and as the field that
`Config::DEFAULT` fills from it, and the code reads some from the one and some
from the other. The simulator's scenario can override 25 of them; no scenario
file does, and its tests set five.

Who sets each of the protocol's numbers to another value than the design's:

| set by | fields |
|---|---|
| nobody | `hop_backoff_max`, `demote_after_failures`, `neighbour_expiry_rotations`, `demotion_rotations`, `fade_retry`, `delivery_retry`, `busy_ema_inverse`, `busy_threshold_db`, `move_threshold_percent`, `lbt_attempts`, `lbt_backoff_max` |
| tests only, to shorten a wait or reach a case | `heartbeat_min`, `heartbeat_max`, `sweep_interval`, `boot_listen`, `move_dwell`, `move_wait_max`, `ack_timeout`, `retry_backoff`, `hop_attempts`, `delivery_ttl`, `fixed_after`, `gps_after_power`, `wrong_hop_cap` |

### How it will be

- A number nobody sets is a constant, beside the rule it belongs to, read from
  there alone.
- `Config` is three parts, each named for what it is: the node's own facts, the
  times and counts a test may change, and the research switches.
- The scenario's overrides are those that remain.

The firmware reads the design's values as constants and so needs no room for
them.

### Order of work

1. The numbers nobody sets, a few at a time by the rule they belong to.
2. The split of `Config` in three.
3. The scenario's overrides.

Each lands with the same simulator output before and after.

Step 1 is done (2026-12-03): the eleven numbers nobody set are constants, and
the scenario's overrides of them are gone. The simulator's output is the same
to the byte on 21 scenarios.

Steps 2 and 3 are done (2026-12-03): `Config` is `NodeFacts`, `Numbers` and
`Switches`, and the scenario overrides only what is left in them. The
simulator's output is the same to the byte on 21 scenarios.

## 5. One as one, named offsets, types by what they are

Findings 10 to 12 of `docs/good-order-2026-11-29.md`.

| | how it was | how it is |
|---|---|---|
| the reply owed | a queue of `REPLIES`, 1, with loops over it | an option |
| the hand-over in flight | counted against `IN_FLIGHT`, 1 | there is one or none |
| the neighbours' and the records' kept bytes | offsets as numbers, twice each | each field's place named, derived from the one before; the same bytes |
| the core's inputs | `AppCommand` for a person's commands, the board's readings and the update store's answers | `AppCommand`, `Platform`, `UpdateStore`, an event each |
| why a message ended, why a DATA was refused | `DropReason` for both | `DropReason` and `Refused`; an end for a place gone after the ACK names the refusal |

Done (2026-12-03), each with the same simulator output on 21 scenarios. Left
for later phases: the driver's `Request`, which repeats the three inputs as
one list (the node crate); the simulator's counters, which keep one set of
names for ends and refusals (the simulator); the header of the tables kept
over a swap, numbered by hand in `bark-app-layer` (the node crate).
