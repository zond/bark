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

## 3. One polite sender, 4. constants once

To be planned here as each is reached (`docs/good-order-2026-11-29.md`, findings 7
to 12).
