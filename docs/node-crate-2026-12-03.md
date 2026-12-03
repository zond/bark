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

