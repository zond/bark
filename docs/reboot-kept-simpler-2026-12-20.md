# What a node keeps across a reboot, kept more simply (2026-12-20)

Cleared by the owner 2026-12-20, all three parts ("Yeah do it all
please"). It
changes nothing on the air. It changes the specification's text on the
install, `node.md`, `core-interface.md`, one stored layout, and the
code behind them, so it follows "Changing the protocol" in `AGENTS.md`.

## What is kept, and why it stays

A node that reboots into a new image keeps, each for a measured loss
without it:

| kept | decided | what was measured without it |
|---|---|---|
| the messages it holds | D170, D286 | emptying the node first delivered 46.2 % against 52.3 % at 64 times the design rate (`three-removals-2026-12-13.md`) |
| the neighbour table and the message records | D180 | 30 of 77 extra losses were kept messages that ended at once as "no route"; failed returns rose from 19 to 34 |
| each message where it was, with its count and parent | D201 | a search that ran out ended at the node instead of going back; counts started again |
| returns for a sleepy parent, the senders' tags, what each phone was given back | D293 | messages lost with their phone showing them taken |
| a relay's slot and a sleepy node's watches, with the time away measured on the clock chip | D294, D306 | 1 982 anchor changes per 1 000 sleepy node-hours against 911, a sleepy node's radio 0.46 mA against 0.35 mA, in an hour in which every node installs |

None of this is removed. The proposal is about how three parts of it
are done.

## What goes wrong

The lines are those of each file without its tests.

1. **The clock chip is read with more care than its use needs.** The
   use: the time away, about a minute, known within the slots'
   allowance, 125 ms. The code measures the chip's rate against the
   node's clock over the whole run of the image, with an edge found at
   every boot, and finds each edge in two parts and up to two attempts,
   to state an error of about 17 ms. `bark-fw/logic/src/clock_chip.rs`
   is 879 lines, with 458 in `bark-fw/parts/src/clock_chip.rs` and 172
   in `bark-fw/src/clock_chip.rs`; `node.md`'s section on the chip runs
   to some 190 lines.
2. **The application's own message is kept another way than every
   other message.** A message the node holds for others goes back into
   the core at the boot. The application's own, not yet taken by a
   first hop, stays in its flash slot and is offered to the core again
   by the driver. For that one message there are: the rules for what
   the flash region holds after a boot (`bark-node/src/carry.rs`,
   `Tidy`, `after`, an extra slot), three fields and five functions of
   `App` and three of its `Parts` (`bark-node/src/app.rs`), a sender
   that is nobody (`Sender::Unknown`), a tag held back from the phones
   (`given_backs_hold`), the record left out of the kept tables, and a
   message that may pass through several reboots in its slot.
3. **The time away is known in three ways.** Measured on the chip;
   else bounded, from a mark the node leaves in RAM and the loader's
   and the flash's longest times; else not known. The bounded form was
   decided hours before the chip (D293, then D294) and now serves only
   a board whose chip gives no reading. It costs
   `bark-image/src/boot/time.rs` (153 lines), half of
   `bark-fw/logic/src/kept.rs`, the mark, and two long rows of the
   specification's table that say when the bound holds and when not.

## The change

### A. The clock chip: no rate, one plain search

| | how it is | how it will be |
|---|---|---|
| the chip's rate against the node's clock | measured from an edge `c0` at every boot to the edge `c1` at the close, `k` and `δk`, kept in the tables' header | not measured. A second of the chip is taken as a second of the node's clock, give or take 600 ppm: each crystal's 250 ppm and `D`, 100 ppm, as `node.md` already derives them for the search |
| reads at a boot | a search for `c0` at every boot | the registers read once, to set a chip found unset; a search only at a boot that has a kept reading to complete |
| a search for an edge | the seconds read once every 23 ms until they change; then nothing until 2 ms before the next edge is due; then back to back until they change; a second attempt at the edge after | the seconds read once every step until they change. The edge lies between the start of the last read that showed the old second and the end of the first that showed the new. One attempt |
| the step | 23 ms, the fewest reads for the two parts | 10 ms: the edge's half-window, 5.3 ms, and the reads' advance, at most 101 reads of 4 bytes at `B`, 8.1 ms, are about equal there |
| the checks of an edge | the new second the old one's next; the registers read twice alike; their seconds the new second; the voltage-low flag clear; the reads ended before the next edge | the same |
| the error `e` | `W + a + h1 + h2 + (δk + D) × H`, about 17 ms after an install | `W + a + h1 + h2 + 600 ppm × H`: 4 + 8.7 + 10.5 ms and 0.6 ms for each second from `c1` to `c2`; after an install of 64 s about 62 ms, about 82 ms where the clock started on its RC oscillator |
| the longest time away measured within the allowance | about 19 minutes | about 170 s. A longer one is measured still, for the ages, and keeps no slot |
| the tables' header | 18 bytes of the chip: `c1`, its offset from the taking, its half-window, `k`, `δk` | 10 bytes: the first three |
| the reset's wait for a search running at the taking | at most 2 021.3 ms | at most one search: the longest second, a step and the registers' reads, about 1 020 ms |

What goes: `Rate`, `c0` and its static, `Search`'s parts and second
attempt with `Seen`, `MARGIN_US`, `close_us`, `close_most`,
`RATE_SANE_NS`, the rate's bytes in the header, and their text in
`node.md`.

What a relay's first slot and a sleepy node's first watch do with `e`
is unchanged: they take `e` as the driver states it.

### B. The application's own message goes back into the core

| | how it is | how it will be |
|---|---|---|
| at the boot | the slot is kept; the driver offers the message to the core as the application's when the core next takes one, before the phone's and the mailbox's | the core puts it back as it does the others: in its send queue, as its application's own, with its record and its sender's tag |
| its record | left out of the kept tables, so that the message is taken as new | kept with the others; it holds the tag already |
| given back busy or for no neighbour | the driver offers it again itself | given back to its sender, as any message of that sender's: a phone's to the phone, kept for it if it is away; the mailbox's reply to the mailbox, which sends it again |
| given back for no way | the sender told, if its tag was kept | the same |
| the tags not kept (the tables' write torn, or the time away not known) | offered as nobody's; a give-back is dropped | put back as a message whose search began here and has no sender: it goes on as a forward does, and ends, traced, where a forward with no parent ends |
| the flash region after the boot | holds the own message alone until the core has taken it, then nothing | erased once the messages are back |
| a reboot before the core took it | the slot is written again, first | nothing special: the core holds it, so it is kept as held |

What goes: `Tidy` and `after`'s three-way rule, the extra slot,
`App`'s `own`, `offered`, `sender_kept`, `keep`, `own`, `reboot`,
`kept_waits` and `kept_id`, `Parts::kept`, `kept_offered` and
`kept_given_back` and the slot type `App` is generic over,
`Sender::Unknown`, `given_backs_hold`, `HeldAt::Own`'s separate path in
the driver, and the exception for the own message in
`Node::remembered`.

What a person sees differently: a message their phone handed to the
node just before an install, and which the node cannot send on after
it, comes back to the phone as "busy" or "no neighbour" as it would at
any other time, where today the node keeps trying by itself.

### C. The time away is measured or not known

A and B do not depend on it.

| | how it is | how it will be |
|---|---|---|
| a boot with no reading of the chip, after the reboot the node asked for or a swap | the time away bounded above by the mark and the loader's longest; the tables kept and aged by the bound; no slot kept | not known: the tables are dropped and the messages put back aged by the delivery TTL, as after any reboot whose length nothing tells |
| the mark in RAM | written last before the reset, read and cleared at the boot | gone |

What goes: `bark_image::boot::time`'s bounds, `away_us`, the mark's
word, and the specification's row "the time away bounded" with most of
the row "the time away not known", which lists the boots the bound
does not hold for.

What it costs: a board whose chip gives no reading at an install (its
clock on the RC oscillator, the chip's voltage-low flag set, an edge
refused) comes back with empty tables, and D180's losses return for
that node for a rotation. How often a chip gives no reading is not
measured: the bench's logs are to be counted for it before the choice.

## What is not changed

- What is kept (the table at the top), the six places a message may be
  put back to, the kept slot and watches and their rules.
- The page a held message is written to, so the carry's layout stays 2.
- The loader, and the flash regions.
- The phone link and the format on the air.

## Versions

The tables' stored layout rises from 6 to 7 with A (the header loses
eight bytes). Nothing else is renumbered.

## What must be shown before it lands

1. **Simulator.** `district-install`, seeds 1 to 3, with the error set
   to what A states (62 ms where it was 17 ms): anchor changes per
   1 000 sleepy node-hours, a sleepy node's radio current, deliveries,
   and first slots kept and how late, beside D294's figures. With B:
   `district-x64-install`, seeds 1 to 3, and `ring-install`:
   deliveries, losses, duplicates, and the own messages given back
   after a reboot, beside `three-removals-2026-12-13.md`'s column B.
2. **Boards.** The plain search at the 10 ms step, 600 searches on two
   boards with the console's probe: the reads a search, the advance a
   search, edges refused. Then installs on three boards: the time away
   as each states it against the host's clock, and `e`.
3. **A phone.** A text handed to a node that then installs: taken, or
   back on the phone with its reason.

## Open points

- A states `e` near half the allowance where it was a seventh. If the
  boards cold or warm show `W` or `B` larger than now taken, the room
  is smaller. The 600 ppm are bounds from datasheets; measured, the
  boards' crystals differ by some 100 ppm.
- Whether a kept `Forward` ever finds its place taken at the boot
  (`Node::put_back` then asks admission again): the queue is empty
  then, so the path may be dead. To settle with a test in step 4.
- The console's probe (`bark-fw/console/src/clock_chip.rs`, 774
  lines) measured what D294 and D306 needed. What of it the bench
  still uses is a question of its own.

## Plan

1. This list, cleared by the owner: A, B, and C or not.
2. Read "Updates over the mesh" (the install), "Heartbeat", "Relay
   choice" (After a reboot), "Channel at boot", "Sending" of the phone
   link (Given back), `node.md` ("Across a reset", "The board's clock
   chip", the implementation notes) and `core-interface.md`
   ("Application", the reboot); rewrite them as if written with the
   change.
3. Two reviews of the specification's change, apart: one to break it,
   one to edit it.
4. Read the code it reaches and plan its shape: `bark-proto`
   (`relay/reboot.rs`, `relay/remember.rs`, `relay/forward.rs`'s
   `originate`), `bark-node` (`app.rs`, `carry.rs`, `tables.rs`,
   `sender.rs`), `bark-fw` (`clock_chip.rs`, `carry.rs`, `tables.rs`,
   `node.rs`, `ble/`), `bark-fw/logic`, `bark-fw/parts`, `bark-sim`
   (`install.rs`, `app.rs`).
5. Build, A and B apart, each in its own checkout; review; adversarial
   review.
6. The simulations, then the boards and a phone, as above.

## Done

- Step 1, 2026-12-20: cleared, A, B and C.
- Step 2, 2026-12-20: the specification rewritten on the branch
  `kept-simpler`: `protocol.md` ("Channel at boot", "Relay choice",
  "Notices", "Updates over the mesh"), `phone-link.md` ("Sending",
  Given back), `node.md` ("Across a reset", "The board's clock chip",
  the pages), `core-interface.md`. Figures to confirm against the
  code's constants in step 5: the search's longest, 1 013.7 ms; 102
  reads; `e` 62 ms.
- B, settled while writing: the pairing's tag is no longer held back
  from other pairings after the boot; the message is then any message
  of that pairing's. Where the tags were not kept the driver gives the
  own message to the core as one to send on with no parent.

## The code's shape (step 4)

Two pieces of work, apart: the time away (A and C), and the own
message (B). They meet in `bark-fw/src/tables.rs` (`Back::give`) and
`bark-sim/src/install.rs`.

**The time away.**

- `bark-fw/logic/src/clock_chip.rs`. `Search` is one part: a read once
  a step on a schedule from the first read, until the seconds change or
  a read starts past the longest second; then the registers twice.
  `Next` is `Read`, `Registers`, `Found`, `Failed`. Gone: `Seen`,
  `Part::Close`, the second attempt, `MARGIN_US`, `close_us`,
  `close_most`, `Rate`, `RATE_SANE_NS`, `at_boot`'s `c0`. `STEP_US` is
  10 ms with its reason; `reads_most`, `SEARCH_US` and `SECOND_MOST_US`
  are derived and asserted. `Taken` is `c1`, `e1_us`, `h1_us`, ten
  bytes, and `Taken::away` is `m = H + e1 − e2`,
  `e = W + a + h1 + h2 + R × H`. `Edge::found` keeps its checks, the
  one that the registers' reads ended before the next edge could come
  among them: without it a task held for whole minutes between the
  reads would misplace the count.
- `bark-fw/parts/src/clock_chip.rs`: `edge` drives that search;
  `Found` counts its reads.
- `bark-fw/src/clock_chip.rs`: no `C0`. The boot reads the registers,
  sets a chip found unset, writes CLKOUT off, and searches only where
  the boot awaits a reading. `taken` encodes `c1` alone.
- `bark-fw/logic/src/kept.rs`: `away_us` and `away_ends` become one
  function, the reading or none. `bark_image::boot::time` loses what
  only the bound read; `bark_image::kept::Word::Mark` keeps its place
  in the words, unused, so that the loader's word does not move. The
  loader's binary stays byte for byte.
- `bark-node/src/tables.rs`: the header loses `written_us` and eight
  bytes of the chip; layout 7.
- `bark-fw/src/tables.rs`: `Back` holds the header and the reset's
  cause; the mark is neither written before the reset nor read.
- `bark-fw/console`: the probe follows the one search; commands whose
  subject is gone go.
- `bark-sim`: `AwayForm` is `Measured` or `Unknown`; the error's
  default is 62 ms; the reading arrives with the chip's first edge
  after the boot, not a second after it.

**The own message.**

- `bark-proto`: `Node::put_back` takes `HeldAt::Own { tag }` through
  the part of `originate` after its gates: the record as the
  application's own with its tag, the send-queue place, `own.id` set.
  `Node::remembered` keeps the own message's record.
- `bark-node`: `carry::put_back(core, slot, tags_kept, now)` gives an
  own message as a forward with no parent where the tags were not
  kept; `Back` is `Core`, `NoRoom`, `Torn`; `slots` and `SLOTS` lose
  the extra slot; `Tidy` and `after`'s leave-alone case go. `App`
  loses its type parameter and everything of the kept message;
  `Parts` loses `kept`, `kept_offered`, `kept_given_back`;
  `Sender::Unknown` goes.
- `bark-fw`: `Carry::put_back` erases the region once the messages are
  back; `given_backs_hold` and `GivenBacks::hold` go (the next tag to
  draw is kept with the tags already).
- `bark-sim`: the application's parts and the install's counters
  follow; a kept own message given back is a text or a reply given
  back as any other.

## The reviews (step 3)

Two reviews of the specification's change, apart, 2026-12-20.

**The editing review** was taken nearly whole: the install's long table
cells became paragraphs ("What it keeps", "The time away", "The slots'
allowance") above a table of figures; `e1`, `e2` are `t1`, `t2`;
repeated reasons were left in `node.md` alone.

**The breaking review**, what it found and what was done:

| found | done |
|---|---|
| With the tables erased, the own message put back with no parent has no neighbour and was said to be dropped at once | It goes back as mail handed on at a turn to sleepy does, which waits for a neighbour (`Routed::WaitsUntil`); the text cites that rule |
| C empties a phone's Given back value, and loses the tags, at every boot without a reading: a phone keeps showing a message as taken | The phones' tags and give-backs need no time: they are kept whenever the tables were written whole, a busy wait starting again at the boot. The own message then has its sender in every case but tables torn or of another layout |
| C also drops the delivery queue's mail for sleepy nodes and queued notices at such a boot, which the plan did not say | True, and C's cost: said in the text. How often a chip gives no reading is to be counted on the bench (below) |
| The own message's record may be older than the delivery TTL and not kept | `put_back` makes it afresh from the page, which holds the tag, as it does a forward's |
| A no-neighbour give-back after the boot may follow a frame that went out before it | Weighed and left: the phone offers the same message again under the same ID, which the network knows, as the driver did by itself before |
| A guest's message given back after the boot reaches no one, the link having ended | Left, as at any time a guest's link has ended; put back, the message meets no gate, so only a lost way on, a sleepy node's first hop or no way gives it back |
| The step's reason, 1.13 s, 23.5 ms | Corrected: the windows and the advance are equal near 9 ms; 1.12 s; 23.6 ms |
| No figure showed the longest install within the allowance | Added: 84 s and 74 ms with every flash time at its maximum; 116 s and 93 ms for a phone's reboot that waits for another link |
| `R` stated as firm; its temperature reason not true of two crystals on one board | `R` is provisional with `B` and `W`; the 100 ppm are called a margin |
| `Away` with an optional longer end is left from the bounded case | `rebooted` takes an optional `Away` of two ends |

The check that the registers' reads ended before the next edge could
come stays in the text and the code.

Changes to the plan from these: `bark_image::boot::time` keeps
`swap_max_us`, which `node.md` cites; the firmware gives the phones'
bytes back whenever the header is whole; the boards' check measures the
chip's rate against the node's clock, for `R`; the bench's logs are
counted for boots with no reading.

## A rule cleared while building

Cleared by the owner 2026-12-20 ("Sure"). A message whose search starts
at a node with neither a parent nor a sender, and which finds no
neighbour at all, waits for one, routed again every 60 s, on any node.
Before, only a sleepy node waited, and a relay dropped it at once. It
reaches mail handed on at a turn to sleepy, a message released from a
wait for a refuser, and a node's own put back after a reboot that kept
no tables, which a relay would else have dropped at its first look
(`waits_alone`, spec "Return to parent").

## Built (step 5)

2026-12-20, two builders, each in a checkout of its own, merged on
`kept-simpler`. The time away: `bark-fw/logic/src/clock_chip.rs` 879
lines to 585 without its tests; 789 lines in and 1 559 out over 31
files; the loader's binary byte for byte the same. The own message:
878 lines in and 1 021 out over 29 files, the image 3.4 kB smaller.
Confirmed against the constants: 102 reads, the longest search
1 013.64 ms, `e` 61.96 ms at 64 s, the allowance reached at 169 s.
`Sender::Unknown` stays for a link that wrote no Recipient. The path
by which a forward put back asked admission again was shown dead and
removed.

## The code's reviews (step 5)

Two reviewers, apart, each set to break one half of the merged code.

| found | done |
|---|---|
| an own message set aside to be delivered here was put back queued, and with no neighbour was given back for none, which it does not need | put back set aside, as its done record says; a test |
| `originate`, sharing the put-back's queueing, had the send queue fed at once, which it never did: a change outside reboots | the shared part queues without the feed |
| the tables were erased before the messages were put back: a reset between them left messages with no senders' tags | the tables are erased after |
| the mark that a reading is used was written only by a boot that waits for one; after a reset before the erase, a later boot could take a reading across a boot that had set or read the chip | written by every boot that finds a whole header |
| two bench scenarios waited for a log line's old ending, and two checks could no longer fail | corrected, removed |
| the console's fit of the searches' edges took the read's start for the edge and left the reads' advance in, some 1 000 ppm | the fit is the host's, from each search's line, its bytes and window |

Left as they were, none new with this change: a message of the node's
own that its first hop took and that came back to be searched on is
held as a forward, and where the records are erased and the tags kept
its sender is not told if its search runs out; a mailbox's reply given
back after a reboot is not sent again, the rounds ending at a reboot
(`floor-and-fetch-2026-12-14.md`), though the log line says it is; an
image with a smaller send queue than the one before it would not take
back all that was kept.

## The simulations (step 6)

2026-12-20, the code before the change against the code after it, the
same scenarios and seeds.

`district`, seed 1, no installs: the same output line for line, so
nothing moved outside a reboot.

Every node installing, the error of the time away 62 ms where it was
17 ms:

| scenario, seed | delivered, before / after | a sleepy node's radio, mA | anchor changes per 1 000 sleepy node-hours | first slots early or late |
|---|---|---|---|---|
| `district-install` 1 | 92.4 / 93.0 % | 0.354 / 0.354 | 884 / 889 | 0 / 0 |
| 2 | 92.2 / 91.6 % | 0.358 / 0.353 | 828 / 874 | 0 / 0 |
| 3 | 91.9 / 92.4 % | 0.359 / 0.364 | 830 / 833 | 0 / 0 |
| `district-x64-install` 1 | 51.2 / 50.0 % | 0.543 / 0.543 | 1 112 / 1 115 | 0 / 0 |
| 2 | 49.2 / 50.6 % | 0.553 / 0.548 | 1 037 / 1 037 | 0 / 0 |
| 3 | 51.0 / 54.5 % | 0.588 / 0.539 | 1 053 / 1 019 | 0 / 0 |

`ring-install`, six seeds summed: of the texts sent a delivery TTL
before the end, 25 786 of 26 347 delivered before, 97.9 %, and 26 253
of 26 837 after, 97.8 %; no message lost at a reboot or unaccounted in
either. Of all texts 96.4 % before and 95.5 % after: the difference is
texts still under way at the end, 498 and 739, a count that runs from
26 to 177 between seeds of one code.

## The boards and a phone (step 6)

2026-12-20, bench builds of the merged code.

The search, 600 on each of boards 3112 and f4f5, a read every 10 ms,
each begun at another phase of the second: every one found its edge;
51.6 reads and 230 bytes a search on average, 101 and 428 at most; the
windows 9.98 to 10.07 ms; the edges at most 6.5 ms from their line, a
window's half and what `W` allows. Four searches five minutes apart on
f4f5, 1 028 bytes in all: its clock 190 ppm from its chip's, give or
take 12, of the 600 `R` allows. With that rate the 600 searches' bytes
advanced the chip 4.6 µs each, of the 20 `B` allows.

Installs, each a newer image sent over the phone link from a computer:

| board | measured, s | by the host's clock, s | the middle less the host's |
|---|---|---|---|
| 3112 | 65.037 to 65.155 | 65.101 | −5 ms |
| | 66.703 to 66.828 | 66.765 | 0 ms |
| | 66.313 to 66.438 | 66.371 | +4 ms |
| | 66.194 to 66.318 | 66.254 | +2 ms |
| | 66.533 to 66.658 | 66.588 | +7 ms |
| | 66.653 to 66.778 | 66.716 | −1 ms |
| f4f5 | 65.906 to 66.026 | 65.969 | −3 ms |
| | 66.834 to 66.957 | 66.889 | +7 ms |
| | 66.654 to 66.777 | 66.713 | +2 ms |
| | 66.414 to 66.537 | 66.470 | +5 ms |

The host's figure is from its stamps on the log's lines within 40 s of
the reset, good to a few ms. Every boot had a reading, and every
neighbour entry kept came back.

The slots: 3112's first slot heartbeat after each of seven installs
fell 53 to 63 ms after its old schedule, and f4f5's after one 61 ms,
by the host's clock: late by the error, as a kept slot is placed, and
within the 125 ms allowed.

A text held at the install: 3112's one live neighbour silenced, a text
typed on its console 3 s before the reboot. Kept, put back, its
hand-over to the silent neighbour failed, and it was given back to its
sender 4.4 s after the boot. The same from a phone, a guest at 3112:
taken with the guest's tag 2.7 s before the reboot, kept with its record,
put back, and given back for no neighbour under that tag 11.2 s after
the boot.

The guest's phone was not told. Its visit after the boot had ended a
second before the give-back, and a guest's give-back goes to no one
once its link has ended ([sending](phone-link.md#sending), Given back);
the app goes on showing the text as sent. That is so of any guest's
text given back after its visit, with or without a reboot.

Not run: the scenarios `d293-kept` and `d306-held`, five hours each,
whose installs are over the mesh.
