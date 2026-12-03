# One node for the simulator and the firmware: the plan, 2026-12-03

Phase 4 of `docs/good-order-2026-11-29.md`, its findings 13 to 15. Nothing here
changes what goes on the air, so nothing needs the specification changed. Each
step lands alone, with the simulator's output the same before and after, and the
bench suite run on boards where the firmware's behaviour could change.

## How it is

The simulator and the firmware run the same protocol core. What a node does
above the core, they each wrote:

| what | in the firmware | in the simulator |
|---|---|---|
| who sent a message, by its tag | `bark-fw/logic` `given_back::Sender`, tags 0 to 255 | three constants in `sim.rs` |
| a message given back: who gets it, whether it goes again | `node.rs` `given_back`, `given_back::goes_again` | `sim.rs` `reply_given_back`, `text_given_back`, `install.rs` `kept_given_back` |
| the inbox's oldest message into the mailbox, confirmed once written | `node.rs` `place`, `placed` | `sim.rs` `mailbox_takes` |
| the mailbox's replies offered while the core takes one | `node.rs` `ready`, `take` | `sim.rs` `mailbox_offer` |
| the install: drain, the quiet moment, the reboot | `bark-fw/logic` `install`, `node.rs` | `bark-sim` `install.rs` |
| what the core holds, kept across the swap and put back | `bark-fw` `carry.rs` | `bark-sim` `install.rs` |

The rules both share already are in crates named for something else:
`bark_image::policy` says when a node drains and when the moment is quiet;
`bark-app-layer` holds `carry` and `tables`, the formats of what the core keeps
across a swap, beside what an app puts in a payload.

The core crate holds what one node decides alone, which no other node depends
on: the battery's calibration, the cell's curve and the estimate of its drain,
in floating point (`drain.rs`, `relay/battery.rs`); when a relay runs its GPS
and how it reads its radio for a sign that it moved (`gps.rs`, `relay/gps.rs`);
the role by power and battery (`relay/power.rs`); whether the node is fixed or
carried (`relay/motion.rs`); the board's and the receiver's figures.

The driver's `Request` lists the core's three kinds of input again as one, and
its `App` trait is the application, the board and the update's store in one.

## How it will be

A crate `bark-node`, `no_std`, between the core and its drivers:

```
bark-proto   what two nodes must agree on
bark-node    what one node does with it: the same on a board and in the simulator
bark-driver  the loop against a radio and a clock
bark-fw, bark-sim   the board, and the world
```

`bark-node` holds:

- **The senders.** `Sender` and its tags, which the simulator's traffic and
  mailboxes use too.
- **The application's step.** One type that owns the mailbox and what is being
  placed: it takes what the core delivers, offers the replies, and says of a
  give-back who gets it and whether it goes again. The firmware gives it its
  ring on the flash and its phones; the simulator a ring in RAM and its
  counters.
- **The install.** The drain, the quiet moment (`policy`, moved here) and the
  order of the reboot: keep what the core holds and its tables, swap, put them
  back. `carry` and `tables` move here from `bark-app-layer`.
- **The node's own rules.** The battery, the GPS's schedule, the role by power
  and whether the node is carried, moved out of the core. The core is told the
  result through a narrow input: its role, its place and whether it is carried,
  that its battery is low. `Platform` then carries those, and the readings they
  are made from stop at `bark-node`.

The core crate keeps the protocol and has no floating point left but the
radio's and the plane's.

## Order of work

1. The crate, with what moves whole: `Sender`, the install's state and plan,
   `policy`, `carry`, `tables`. The simulator uses `Sender` for its tags.
2. The application's step, used by the firmware and the simulator; their own
   copies go.
3. The install's order as one function over a small trait for the flash and the
   reboot; the simulator's and the firmware's copies go.
4. The node's own rules out of the core, one at a time, each with the same
   simulator output: the battery's figures and estimate; the GPS's schedule;
   carried or fixed; the role. Each is planned here when reached, with the
   input the core keeps.
5. The driver passes the core's own three inputs through, and its `App` trait
   is three.

Steps 1 to 3 do not touch the core. Step 4 changes the contract in
`docs/core-interface.md`, which is rewritten with each part.

## What is not known yet

- Whether the role can leave the core whole. A relay that leaves flushes what
  it holds first, and the flush's end is the core's to know. The likely cut:
  the node crate says "relay" or "sleepy", and the core does the leaving.
- How much of step 4 the 1 KiB of the node's state outside its tables gains.
- The firmware's image: the same code in another crate should cost nothing; it
  is measured at each step.

## Step 4, first part: the battery

| what | how it is | how it will be |
|---|---|---|
| a reading | the core is told the raw millivolts (`Platform::Battery`); it calibrates them, follows the charge and the rest after it, holds the low level's hysteresis and learns the drain | `bark_node::battery::Battery` does all of it; the core is told the result, `Platform::Battery { level, low }`: the charge left as its status tells it, and whether the battery is low |
| external power | `Platform::Power`, which also starts and ends the battery's charge | the same event to the core, for its role; the node's battery is told beside it |
| on external power | the core clears the low mark, and its status says USB | the same: what the battery read before the charger is void, so the level is not read until the next reading. Until now the status gave the last reading before the charge for up to a minute after the unplugging |
| the role a person forced | kept in the core's battery state, as a change of power ends it | in the core's role state |
| the calibration and the drains, stored | fields of the core's `Stored` | the node crate's, stored beside the core's record in the same bytes as now |
| time left, the drains, a calibrated reading, whether a swap may start | read from the core | read from the node's battery, which asks the core only how it runs: sleepy, a relay, leaving, its GPS tracking |
| a step of the learned drain | a trace through the core's actions | what a reading returns; the firmware logs it and the simulator counts it as before |
| the cell's curve, its levels, the drain's figures | constants of the core, in floating point | the node crate's |
| whether the node reads a battery | `Config.node.battery`, its levels or none | one bit for the core, which must not boot sleepy by a battery it will never read high; the levels are the node crate's |

The simulator's output is to be the same but for the status after an
unplugging.

## Step 4, the rest: what should stay in the core

Read again before the move, the three other rules are not the battery's kind.

- **The role**, by power, battery and a person's hold, and **carried or
  fixed**, from the fixes: the specification defines both ("Nodes", "Sleepy
  nodes", "Position"), and other nodes read their result in every heartbeat.
  They are the protocol's, and stay in the core. The plan was wrong to
  call them the node's own.
- **A relay's GPS schedule** is the node's own by the documents (node.md,
  "A relay's GPS"), but it is not decided alone: it reads every fixed
  neighbour's heartbeat against the place it expects, the node's anchor
  and its stage, and it sets the core's next wakeup. Outside the core it
  would need a feed of what each heartbeat was heard at and a timer of its
  own beside the core's. That is more contract than it removes; it stays,
  unless the user wants it out.

So step 4 ends with the battery, the one rule that reads nothing of the
network. The core keeps its floating point for the radio, the plane and
the GPS watch's test.

## Done

**Step 1, 2026-12-03.** `bark-node` holds `sender` (`Sender`, and whether a
node's own message goes again), `install` (the moment, the drain, the quiet
moment, the loop's state and the plan for a step), `carry` and `tables`.
Left where they were: whether a node gathers an offered image
(`bark_image::policy::takes`), which is about the keys an image is signed
with; and what each phone was given back (`bark-fw/logic` `given_back`),
which is the phone link's. The simulator's traffic is its node's first
record's, its mailbox's replies and kept messages are `Sender::Mailbox` and
`Sender::Carried`. The node image is 120 B smaller.

**Step 2, 2026-12-03.** `bark_node::app::App` is the application's step: the
send slot's order (the node's own kept message, a person's, the mailbox's
reply), where a give-back goes, and the inbox's oldest message placed in the
mailbox and confirmed once written. A board and the simulator each give it
their `Parts`. `Outgoing` is the node crate's, and the driver uses it. The
mailbox stays where it is: the firmware's is shared with its phone link's
tasks. The node image is 0.6 KiB smaller.

One fault found and mended with it, in the firmware alone: a node that
rebooted into an image a second time while its own message, kept at the
first reboot, still waited to be offered. If its core held anything, the
region was erased and that message lost; if not, the region was left, and the
boot put every message of the first reboot back a second time. The node's
own untaken message is now kept again, as the simulator did.

**Step 3, 2026-12-03.** What is kept across the swap and put back is the
node crate's: `carry::slots`, the slots a node writes, its own untaken
message first; `carry::put_back`, what becomes of each at the boot;
`tables::Writing`, `whole` and `give_back`, the tables written, checked and
given to the new core. Not one function over a trait, as planned: a board's
writes to its flash wait and the simulator's do not, so each keeps its own
loop over the same rules, and no trait is needed. The simulator now checks
its kept tables as a board does.

**Step 4, the battery, 2026-12-03.** As planned above. `bark_node::battery`
holds the readings' calibration, the cell's curve and levels and the
drain (`drain`); `bark_node::store` the record a node keeps, the core's
part and the battery's, in the bytes it had. The core is told
`Platform::Battery { level, low }`, and `NodeFacts::reads_battery` in place
of the levels. The driver hands a reading to its core through
`bark_driver::Board`, which the firmware's core in static memory implements
with its battery beside it; the simulator's nodes each have one. The tests
of the calibration, the levels and the drain are the node crate's; the
core's are of the role it takes from what it is told. The node outside
its tables is smaller by the drain's state.

**Step 5, 2026-12-03.** The driver's host is three parts and one wait:
`App` (requests, the message to send, what the core tells), `Board` (power,
the battery's reading, the GPS's reports and the button's, the store, the
GPS's orders) and `Updates` (what the update's store tells and is told),
under `Host`, whose `ready` waits for all three. What the update's store
tells is the core's own `UpdateStore`, passed through. The application's
requests and the board's reports stay the driver's own lists, each
shorter: passed through as the core's `AppCommand` and `Platform` they
would let an application send a message, the power or the battery around
the driver's handling of them, and a fix around its check. In one step the
driver now takes the board's reports first, then the update's store, then
the application; before, the update's store came between the button and
the GPS.

