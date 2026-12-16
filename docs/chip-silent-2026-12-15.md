# The external flash believed only while it answers, 2026-12-15

Roadmap D308. The change: the driver asks the chip's ID after every
read, program and erase, and reads back what it programs; the loader
cancels a swap whose chip fails before the swap has touched the running
slot, starts no image a swap or a swap back put in place before it
hashes to its header, and spaces its tries when a flash keeps failing;
and a bench loader drops the chip's rail in a swap to prove it on a
board. Revised 2026-12-16 after a second review: the write enable latch
and the loader's swap of the new image again are gone.

## What goes wrong

The board drives the ZD25WQ16B by software on six pins
(`external-flash-2026-11-06.md`). Its DO has a pull-down: a chip that
stops answering, a joint open or the part dead, drives nothing, and
every byte reads `00h`. The driver believed it:

- a read returned zeros as the chip's data;
- a status of zero says "not busy", so a program or an erase seemed to
  end at once;
- a write returned `Ok` with nothing written.

At an install the loader swaps the running slot in internal flash with
the staged slot on the chip, a page at a time, and writes a progress
word in its state page after each copy (`bark-fw/README.md`, Updates).
On the host, with the fake chip silent for a moment in a swap, the
loader copied zeros into the running slot, wrote its progress and
booted it: a trial on an image that was not whole. Silent in a swap
back, it left the wrong image running as the reverted one. Silent while
the loader hashed the staged slot before the swap, it refused a good
image. On a board each is a node that a person must fetch.

## What the datasheet says

The ZD25WQ16B datasheet as LCSC serves it (read 2026-12-15; its table
of program and erase times is numbered 4-4 there, where the driver's
comments say 4-3):

- **"Power Up/Down and Voltage Drop"** (4.5, "Operation Conditions"):
  the chip's power-up is ensured only when its supply falls below
  VPWD, 1 V, for at least tPWD, 300 µs.
- **"Write Disable (WRDI)":** the write enable latch, the status
  register's bit 1, is cleared at power-up, by Write Disable, and at the
  end of a program or an erase; nothing a read does clears it. A program
  or an erase is taken only with it set ("Write Enable (WREN)").

A first version of this change set the latch before every read and
failed a read that did not find it still set after, as a chip that met
a power-up in between would show. It was dropped. With the latch set,
a read whose command byte the chip mishears as a Page Program, `03h`
against `02h`, one bit, could program zeros at the read's address: in
the firmware, over a carried message or a mailbox slot. And the dip it
caught is not one these boards show: the console's `railfall` (below)
found the chip's supply up through every drop of its rail. The fault to
expect is a chip gone silent, which the ID after a read catches; a read
garbled by a chip that answers again by its end passes the driver, and
is caught end to end by the hashes (The slot checked before it starts).
The console still uses the latch to measure: `Chip::latch` and
`Chip::latched`, which nothing else calls.

## The change

In `bark-image/src/ext_flash.rs`:

| | before | now |
|---|---|---|
| a read | `03h`, the bytes, sleep | the same, then `9Fh`, the ID, before the sleep; another answer than `BA 60 15` fails the read with `Error::Absent` |
| the end of a program or an erase | the status's busy bit clear | the same, then Write Disable and `9Fh`, by the operation's owner only (`Chip::finish`) |
| a write, `NorFlash::write` | page programs, each waited out | the same, then the bytes read back: each as sent, else `Error::NotWritten` |
| a program in steps, `Chip::programmed` | none | the bytes read back: each bit the program cleared read clear, else `Error::NotWritten` |
| a read back that fails | | Write Disable |

An operation that ends clears the chip's write enable latch; one whose
command the chip never took leaves it set, for a later command it
mishears to act on, so Write Disable follows where the driver learns of
either. The write compares exactly because embassy-boot writes only erased
bytes; so it also fails an erase the chip did not finish. The stepped
check compares only the bits a program can clear, because the mailbox
programs a slot's mark over bytes already written, which keeps their
AND.

`Chip::done`, which says only whether the chip is still busy, stays
without a verdict: the firmware's tasks call it to learn whether the bus
is free, so the owner of an operation asks `finish` once.

Each user of the driver:

- **The loader** goes through `NorFlash::read`, `write` and `erase`.
  embassy-boot 0.7.0, `boot_loader.rs`, copies a page in
  `copy_page_once_to_active` (lines 340–360: the erase at 350, the read
  from the chip and the write at 352–355, `update_progress` at 357) and
  `copy_page_once_to_dfu` (362–382: the erase at 372, the write to the
  chip at 374–377, `update_progress` at 379). Every error returns with
  `?` before `update_progress`, and the page a copy reads from is not
  written until the next copy's progress word is. So a failed copy is
  made again whole at a later boot, and no progress word follows a
  write the chip did not take. What the loader does on an error is in
  The swap's failures, below.

- **The firmware's stepped path** (`bark-fw/src/ext_flash.rs`): an erase
  ends with `finish`, a program's every chunk with `programmed`. The
  mailbox and the carried messages already read back what they wrote;
  they now also learn of a chip gone silent.
- **The store of coded pieces** (`bark-image/src/pieces.rs`) claims the
  end of its own program or erase with `finish`, in a poll of its own
  so that no step moves more than a chunk over the bus. A lane's slot
  needs nothing more: its CRC-32 and its block's hash catch a lost
  write as the slot is read. What it writes into the head and into the
  staged slot nothing checks after, but the image's hash at its staging,
  which counts as a verdict on the image: a lost write there would give
  a good version up for good. So it reads back, `CHUNK` bytes a step,
  each sector of the head and of the staged slot it erases, as erased,
  and each program into them, byte for byte, as each writes onto erased
  bytes, before the step after it. A sector not erased is erased again.
  A program that reads back with bits still set that it clears, as one
  cut short leaves them, is programmed again; with a bit clear that it
  sets, which a program cannot mend, it is read again. Each failed read
  back is the step's error, `NotWritten`: the firmware logs `update: the
  store's flash failed`, at most once a minute with a count of those
  since, and steps the store again after a second, then twice as long
  after each failed step until one comes to an outcome, up to 21.3 h,
  the loader's longest spacing (Tries spaced, below), as for any flash
  error (`bark_fw_logic::mesh::store_again_s`). Each failed step costs
  at most one erase or program, so a sector that will not erase is
  erased some 17 times in its first day and some 430 times a year, where
  a step every second erased it 86 400 times a day, the chip's 100 000
  cycles in a day. The store stays where it was, its block's further
  writes and its done mark waiting, and goes on once the bytes read back
  right; it gives nothing up and has no limit, as no other flash error
  of the store's has. A full slot's image costs some 13 s of reads back over its
  programs and as much over its erases, against the hours its gathering
  takes, and a block's decode 1 017 steps more, 137 599 for one from
  none of its data pieces.

A read's ID takes four bytes on the bus, 32 µs at the bus's 8 µs a
byte, as the latch's three commands did; the ID after an end takes as
many. A read of `CHUNK`, 16 bytes, takes 219 µs, a program's read back
as much, within the firmware's stretch of 250 µs without an await. A
swap moves three pages over the bus for each of the slot's 227, where
it moved two: 255.7 ms a page instead of 223.0 ms
(`bark_image::boot::time`). Its cost with the slot's check, below, is
given there.

## The slot checked before it starts

A read can come back wrong from a chip that answers: one silent for
part of the read and back by its end, or one whose supply sags without
a power-up. No check of the driver's sees it. The record holds what is
needed to see it after the copy: the staged image's header, with its
length and SHA-256, and the header of the image that ran when it was
staged (`bark-image/src/record.rs`, `RUNNING_AT`).

So the loader hashes the running slot's first `length` bytes, in
internal flash, before it starts an image a swap or a swap back put in
place (`bark_image::boot`, `whole`):

| the boot | the header | if it does not match |
|---|---|---|
| a swap just whole, `Boot::Trial` | the staged one | the previous image swapped back at once, `Boot::BadCopy` |
| a swap back just whole, and every boot after it until the image back starts (`State::Revert`, `back`) | the one kept for the image that ran | the new image kept if the slot holds it whole, `Boot::KeptNew`; else nothing started, and the loader resets and hashes again at its next try, `Boot::BackNotWhole` |
| a swap whole, found by a boot without the chip (`without_chip`) | the staged one | nothing started; the loader resets until the chip answers |

A swap whole whose image never started, its check cut short by a reset,
is swapped back by the next boot that finds the chip, as embassy-boot
takes a swap found whole for a trial that failed. No other boot starts
an image a swap moved: a swap refused or cancelled leaves the running
slot untouched.

**After a swap.** The staged image cannot be copied again: the swap
overwrites each page of it on the chip with the previous image's, one
page up. So the loader swaps back at once, as the next boot would. The
image back gives the new one up, as for an image that failed its trial,
and logs `update: the new image did not confirm itself, or the swap did
not copy it whole`: the record holds no word that tells the two apart,
and a new word would change its layout. A node that so gives up an
image waits for a newer one.

**The header kept for the image back.** A `BackNotWhole` on a healthy
board would stop it for good, a worse fault than the one it guards
against, so the header at `RUNNING_AT` must describe the slot's bytes
before the swap. It comes from two places. A UF2 writes the record
afresh, with the state page: erased, or with `--header`, as the release
UF2s are made, the header of the image it carries, which `uf2.py`
checks against the firmware's bytes, length, hash and table. A staging
(`Stager::finish`) copies the header of the running version from either
of the record's two places into `RUNNING_AT`, by its version alone. A
swap put the image whose header is at the first place in the slot, and
the loader now checks it there; a swap back put the image whose header
is at the second; versions only rise along a node's history, as no
staging takes an image at or below the running version, so the two
places never hold the running version twice. So a correct firmware
keeps the right header. A firmware at fault, or an image an earlier
loader copied wrongly without checking, could still leave a header for
other bytes, and the loader cannot be updated to mend a mistake later.
So at the boot that first checks a staged image, before it notes the
check and before any copy, the loader hashes the running slot against
the header kept for it, if any, and strikes out its magic, as it
strikes a staged one, if the slot does not match (`check`). A power cut
after the strike makes the next boot check again and find nothing kept.
A swap back then finds either nothing to check against or a header the
slot matched before the swap, so a mismatch can only be the swap back's
copy.

**After a swap back.** embassy-boot 0.7.0's `revert` copies the slot's
page k to the chip's page k, then the chip's page k + 1, which holds the
previous image's page k since the swap, to the slot's page k; the next
step overwrites the chip's page k + 1. At its end the chip holds the
new image, and of the previous image only its last page. So an image
back that does not match has no whole copy anywhere, and starting it
would run code that is not the image's. The loader starts nothing and
resets, and its next try hashes the slot again: a misread passes, and
the image back starts. **After a trial that failed, a swap back that
truly copied wrongly leaves the node to a person**, who loads an image
through the board's bootloader, which runs first at every reset and
still takes a double press of the reset button.

One case is kept. A cut in the marking of an image as booted, by the
firmware as it keeps its image, after `set_magic` cleared the progress
and before it erased the state page, leaves the swap's magic with a
cleared progress, which embassy-boot reads as a swap done: the next
boot swaps back without copying a page, and the slot still holds the
new image. Its kept header does not match, but the staged header, still
at the record's first place, does: the loader marks the image booted,
as it was being (`keep`), and the firmware starts it as its running
image. A slot cannot hash to that header by chance, so one hash
suffices to keep it. With no header kept for the image back, as after a
board flashed without one (`bark-fw/scripts/uf2.py` without `--header`)
and only until its first update, there is nothing to check the image
back against, and it starts unless the slot holds the new image whole.

## The swap's failures

**Before the first copy is marked done.** The swap's first copy is the
slot's last page out to the chip's page beyond the staged image; its
progress word, word 0, is written once that copy is whole, and only the
second copy, after it, erases a page of the slot (embassy-boot's
`swap`). Until word 0 is written the running image is whole, so any
failure of the chip there cancels the swap as a missing chip does: in
the check's hash of the staged slot, a read that fails; in the first
copy, its erase or its write and the write's read back. The loader
cancels the swap as it cancels a refused one,
`Boot::Refused(Refusal::Chip)`, after striking the staged header if it
had checked it and the magic is still whole, as a word takes two writes
(nRF52840 Product Specification, NVMC, nWRITE) and a cut may have struck
it already; the running image boots, and the version is not given up
(`bark_image::boot`, `chip_failed`). A refusal so cut after its strike
leaves a record checked with no header: the check refuses it for its
header, as it refuses an unchecked one, rather than swap towards an
image no header vouches for, unless the swap has begun. Before this a
chip that answered its ID and then failed its reads made every boot
reset with the running image whole.

**After it.** An error of the chip in a copy is taken as the chip absent
from there (`without_chip`): before the swap back's first copy is
marked done, the new image, whole in the slot, boots again on trial; in
between, where neither image is whole, the loader resets, and the copy
goes on from where it stopped at a later boot. A bench's cut stands for
a power cut, not a chip, and only resets.

**Tries spaced.** embassy-boot erases the slot's page before it reads
the chip's: a chip whose reads keep failing mid-swap cost one erase of
that page and one of a chip sector at every reset, a second or two
apart, so the page's 10 000 cycles (nRF52840 Product Specification,
NVMC) in hours. So the loader counts in RAM each of its passes that ends
in a reset, and tries only at the first pass and after 1, 2, 4, ..., 128
passes, then after every 128 (`bark_image::kept::acts`). At the passes
between it counts the pass and does nothing more: no flash is touched,
the rail stays down as the reset left its enables, and the processor
sleeps until the watchdog resets it, about 3 µA for the processor
(nRF52840 Product Specification, System ON with RAM kept and the
32.768 kHz clock running), with the board's other draws not measured.

- The watchdog runs at every pass that waits: the loader starts it, or
  takes up one running, at every boot with a swap to do or a swap back
  whose image has not started, before it reads the count, and waits
  only on those boots. A watchdog the firmware started runs on through
  the loader's soft resets; the watchdog's own reset stops it, and the
  next pass starts it again.
- A wait ends within 600 s (`bark_image::TRIAL_SECONDS`), so tries come
  after waits that double up to 128 × 600 s, 21.3 h: a chip that
  answers again, or one a person mends, is taken up within that.
- The board's bootloader runs first at every reset, so a double press
  of the reset button still reaches it.
- The count is a sealed word, as the mark is (`bark_image::kept`): RAM
  as a power-up leaves it fails the check, so the pass tries, and the
  count starts from 1. The count stops at the most a word holds, 2^32 − 1 passes,
  some 82 000 years of waits; there the loader would wait for ever, and
  a double press would still reach the bootloader.
- Every image clears the count as it boots, the firmware and the
  console alike, so that a later swap starts at once. The loader also
  counts a pass that refuses the staged image, starts the new one again
  without the chip (`NotBack`), or keeps it after a swap back
  (`KeptNew`): each spends hashes, or a copy, that the firmware's mark
  does not bound (The time away and the cost), and the image's start
  clears the count, so the spacing of tries does not change.
- Before every jump the loader feeds the watchdog, if it runs: a
  `NotBack` pass writes no internal flash and so never feeds it, and the
  next trial got only what the last left of its 600 s. An image that
  does not start on trial feeds a watchdog it finds running at its start
  anyway (roadmap D253), so the feed only moves that earlier; a register
  written with the watchdog stopped does nothing.
- A panic or a fault in the loader resets, counted, as an error does,
  so that it too is spaced and the firmware sees a count.

In the worst case, a chip that answers its ID and fails every read from
a swap's middle on, a year holds some 52 560 waits and 418 tries, each
at most one erase of the slot's page and one of a sector
(`kept::tests::the_loader_tries_ever_further_apart`,
`fails::a_swap_under_way_with_reads_failing_erases_a_page_a_boot`): the
page's 10 000 cycles in 24 years, the chip's 100 000 (ZD25WQ16B
datasheet, Features) in 239. A swap back that does not hash, the other
state that resets, erases nothing.

**The firmware after a refusal.** The firmware learns of every refusal
at its start (`bark_image::boot::start`, `Started::Refused`) from the
loader's count (Tries spaced), which a boot with no swap asked for
finds only after a refusal or a panic or fault of the loader's: a record unchecked with its magic whole is
one the loader refused, unless there is no count, when a reset kept it
from the loader (`Started::Unoffered`); a record checked with its magic
struck is one refused after its check, for the chip. Each logs its
reason (`bark-fw/README.md`, Updates). A new word in the record or a
distinct struck value would say as much and cost a write the count does
not; a panic of the loader at a later boot reads as a refusal, and
costs one more wait. Before this the firmware took a refusal after the
check for a plain boot, and the store, which resumes its image whole at
every boot, staged it again at once: with a chip that fails each swap
before its first copy, a staging and a reboot every 20 to 60 s for ever,
one erase of the record page and two of the state page each, its 10 000
cycles in days. A refusal for the header or the hash did the same: the
staging's own check had passed, so only the flash can have changed
between. So at a boot the loader refused, for any reason, the store
stages the image again only after 21.3 h, the loader's own longest
spacing (`bark_fw_logic::mesh::refused_wait_s`), 822 erases of the state
page a year, 12 years; every refused boot starts that wait anew.
Meanwhile the node runs as any node does, its store whole, and serves
the image to neighbours that ask; the node sees nothing that would end
the wait sooner, and the loader would refuse a chip that still fails.

## The time away and the cost

**The time away.** A swap and a swap back in one boot keep the node off
the air for two swaps, and the image back finds the mark its own image
left before the reboot, which the new image never took. A bound from
that mark would count one swap. So after a swap back, as the state page
read before the image's start shows, the firmware does not use the
mark. The loader's passes that end in a reset, its own or the
watchdog's it waited for, and one that refuses, starts the new image
again without the chip or keeps it after a swap back, add a bootloader,
copies, waits or hashes that the firmware cannot see: it would find a soft reset and one swap, or none. The count above
tells it: with a count the time away is not known. In both cases a
reading of the clock chip still measures it (spec "Updates over the
mesh", the install). RAM rather than the record: the count lives exactly
as long as the resets it counts, a power cut, which loses it, is itself
a cause that bounds nothing, and an image clears it without an erase.
Before the first deployment every board is flashed together; an older
firmware would read the word's place as the end of its panic message's
region.

**The cost.** The loader runs the hash from the internal flash with the
instruction cache off. Its compression of a 64-byte block runs 3 151
instructions, 1 053 of them loads, 80 of those from the flash, counted
by running the loader's release build in an emulator; taken each at a
cycle and the flash's 2 wait states at most (nRF52840 Product
Specification, CPU, WFLASH), each load a cycle more, and the block's 16
words read from the slot, that is at most 10 746 cycles, 168 µs a block
at 64 MHz: 1.6 s for an image of 600 000 bytes, 2.4 s for one that fills
the slot (`bark_image::boot::time::hash_us`), not timed alone on a board.
An install pays it three times, in order: the staged image read over
the bus, the running image in the slot, counted at the slot's longest,
both before the swap, and the new image after it. A full slot's swap is
then 73.8 s by the datasheets' typical times, where it was 59.0 s before
this change, and the bound on the time away after an install 81.4 s at
the slot's longest, where it was 66.7 s (spec "Updates over the mesh",
the install); a board's install measures the whole against them (On the
boards, below). Not counted, some
0.5 s: the rail's settling and the chip's ID, 10 ms, 24 ms more for a
chip that does not answer at once, and embassy-boot's search for its
progress before each copy, which reads the state page's progress words
from the first, about 10^5 word reads in a swap, 0.5 s at 300 cycles
each, an estimate. A swap back pays its copies and the hash of the image
back, and a second hash where that fails. The loader grows from 9 376 B
to 12 340 B of its 16 384; the firmware is 599 712 B, 39 blocks over the
mesh as before.

## The states at a boot

What the loader without a bench does at each boot, against
`bark_image::boot::prepare` and the loader's `main`. "Checked" is the
record's check word; the progress is embassy-boot's in the state page;
"fails" is a chip that answers its ID and then fails an operation;
"old" and "new" mean the slot hashes to the header kept for the running
image or to the staged one. Every row but the first two is a try
(Tries spaced); an error and `BackNotWhole` reset, counted, and
`Refused`, `NotBack` and `KeptNew` are counted as they boot.

| state page | checked | progress | chip | slot | the loader | `Boot` |
|---|---|---|---|---|---|---|
| any | | | | | a swap to do or a swap back unstarted, at a pass that is not a try: counts it, touches nothing, sleeps until the watchdog | none, reset |
| Boot, DfuDetach (which nothing here writes), or a magic torn or erased | | | not powered | as it is | nothing | `Normal` |
| Revert | | whole back | not used | old, or no header kept | starts it; its start gives the new version up | `Normal` |
| Revert | | whole back | not used | new | marks it booted, counts the pass | `KeptNew` |
| Revert | | whole back | not used | neither | starts nothing, resets | `BackNotWhole` |
| Swap | no | none | silent, or fails in the check | old | cancels | `Refused(Chip)` |
| Swap | no | none | answers | old; no header staged, or the staged slot does not hash | cancels | `Refused(Header)`, `Refused(Hash)` |
| Swap | no | none | answers | old | strikes the kept header unless the slot hashes to it, notes the check, then as the next rows | |
| Swap | yes | none | silent, or fails before word 0 | old | strikes the staged header if whole, cancels | `Refused(Chip)` |
| Swap | yes, the header struck | none, cleared or not | answers | old | cancels | `Refused(Header)` |
| Swap | yes | none, or part of the swap | answers | | swaps; the new image hashes | `Trial` |
| Swap | yes | none, or part of the swap | answers | | swaps; it does not: swaps back in the same boot, then old or no header kept | `BadCopy` |
| Swap | yes | none, or part of the swap | answers | | as above, the image back neither | `BackNotWhole` |
| Swap | yes | part of the swap | silent or fails | neither | resets | error |
| Swap | yes | whole swap, back not begun | silent, or fails before the back's first word | new | starts it again on trial | `NotBack` |
| Swap | yes | whole swap, back not begun | silent or fails | not new | resets | error |
| Swap | yes | whole swap, or part of the back | answers | | swaps back, then as the Revert rows at this boot | `Reverted`, `KeptNew`, `BackNotWhole` |
| Swap | yes | part of the back | silent or fails | neither | resets | error |
| Swap | yes | whole swap, cleared (word 1 written) | silent or fails | new | resets until the chip answers | error |
| Swap | yes | whole swap, cleared (word 1 written) | answers | new | swaps back without a copy, keeps it | `KeptNew` |
| Swap | either | none, cleared (word 1 written) | silent, or fails in the check | old | cancels | `Refused(Chip)` |
| Swap | no | none, cleared (word 1 written) | answers | old | checks; refuses as the first time, or swaps back without a copy | `Refused(_)`, `Reverted` |

The last four rows, and the one with the header struck, follow a cut in
a confirmation and in the loader's own refusal (After a swap back; What
is not covered). The firmware's start then ends each state: after
`Trial` and `NotBack` it keeps the image or waits for a node, after
`Reverted`, `BadCopy` and a `Normal` boot in Revert it gives the new
version up, after `Refused` it strikes an unchecked header and holds
the image back for 21.3 h (The firmware after a refusal).

## Proof

On the host (`cargo test -p bark-image`):

- `ext_flash::tests`: a chip that stops answering, DO low or high,
  fails every operation; a read it is silent through the end of fails,
  and one it answers again before its end passes with the bytes it
  lost; no read sends Write Enable; a latch set for an operation never
  begun is cleared at its end and at a read back that fails; a program the chip lost and a write
  over an erase it did not finish are `NotWritten`; a mark over written
  bytes is programmed.
- `boot::tests::fails`: a chip that fails at each of the operations
  before word 0, the check's reads, the first copy's erase and its
  write, for good or once: the swap is cancelled, the slot unchanged,
  and the next boot swaps nothing; the firmware's start tells the
  refusal, once. A refusal cut after its strike: the next boot, the chip
  whole, refuses the header and touches no page of the slot. A chip that fails as the swap back
  begins: the new image boots again on trial, and the swap back runs
  once the chip is whole; one that fails it at every boot starts the
  new image on trial at each, writing no internal flash. A chip whose reads fail for good mid-swap:
  every boot fails, erasing at most a page of each flash. One bit
  misread as the image back is hashed: that boot starts nothing, the
  next starts it and gives the new version up.
- `boot::tests::silent`: the fake chip's supply cut at the start of
  every operation of a swap and of a swap back on the staged slot, or
  half way through its bytes, DO low or high, the chip back 64 bytes
  later in the same command, at the next boot, or after two boots
  without it. No boot runs an image that is not whole, or another than
  the one it names. Once the chip is back the phase ends with each
  image whole where it belongs, or the swap cancelled; but a dip inside
  a read, which the ID after it does not see, refuses the image at its
  check or gives it up after its swap, and in a swap back leaves a slot
  that hashes to no image, at that boot and the next.
- `boot::tests::sag`: one bit of a page coming wrong in the read that
  copies it into the slot, the chip answering throughout, for every
  page of a swap and of a swap back of images that fill the slot. A
  swap never starts the image, swaps back at once and leaves the
  previous image whole and running; a swap back never starts the image
  back, at that boot or after, with the chip or without. A swap back
  found by a later boot is checked again, and a misread there passes
  at the next; a swap whole but never checked does not start without
  the chip.
- `boot::tests::kept`: the header kept for the image back over a
  board's histories: flashed with its header, then a trial that fails;
  an image confirmed, then a second whose trial fails; two swaps back in
  turn; a hand flash during a swap back; and a header kept for other
  bytes, which the loader strikes before the swap, so that the swap back
  starts the image back. Without the strike that last one ends
  `BackNotWhole` on a healthy board. A cut in the keeping of a new image
  that leaves its progress cleared: the new image is kept, with a header
  kept or without. The swap back is known from the state page until the
  image back starts.
- `kept::tests`: the loader's count from no word, and its tries at the
  first pass and after 1, 2, 4, ..., 128 passes, then every 128.
- `bark-fw-logic`, `mesh::tests`: a boot the loader refused waits
  76 800 s before staging again, any other none; a failing store's
  steps double from a second to 76 800 s, some 420 in a year.
- `pieces::tests`: the fake chip's supply dipped as the store programs
  into the staged slot, the first time and the fortieth, and as it
  erases there over an image staged before, the first and the third
  time, the chip answering its ID after: one step fails `NotWritten`,
  the store programs or erases again, and the staged slot holds the
  image whole. Without the reads back the slot differs. A program that
  cleared a bit it sets is read again at every step and nothing more is
  programmed.
- `a_dropped_rail_never_lets_a_wrong_image_boot`: the bench loader's
  rail, below, on the fake chip, at moments drawn as it draws them, in
  60 swaps and 60 swaps back, falling in reads among others; a drop
  for a while inside a read may end as a dip does above.

On a board, a bench loader built with `BARK_LOADER_BENCH=rail`
(`bark_image::boot::cut`, `Railed`) drops the chip's rail once in each
swap and each swap back, at a moment drawn evenly over the phase as it
counts it, between two bytes of whatever command it falls in, every pin
to the chip low with it, and goes on. The draw also says for how long,
each alike likely: until the reset, or 1, 3, 10, 30 or 100 ms, the
driver held meanwhile as a dip would hold it, then the rail back and CS#
as it was. The rail's fall is not known, so the lengths span from three
times tPWD to ten times the rise the driver allows the rail; a drop too
short to take the chip below 1 V shows only that nothing went wrong.

The first run on board 9654, 2026-12-15, hung in its second round. The
bench then had two faults, found on the host. It drew its moment over
the bus's time at the datasheet's typical program and erase times while
it counted the chip's real waits, which a faster chip shortens: in round
one a moment at 26.8 s of 29.6 s was never reached. And for a while it
raised CS# with the rail, ending the command under way, and answered
the rest of it with zeros: a chip whose supply held up through the drop
kept its latch, so a read passed with zeros the bench, not the chip,
had put in it. On the host, with the fake chip's supply holding up, a
swap back so reverted to an image with a stretch of zeros; on the board
such an image would hang with no watchdog to end it. Now the count does
not hang on the chip's speed, and the bench holds the driver through
the drop and gives the chip back the bus as it was. `bark-fw/scripts/swapbench.py --rail ID 200`
runs the rounds of "Resets in a swap" with it and counts the drops by
length and by what they fell in (roadmap, Phase 2, "The rail dropped in
a swap").

The flash of board 9654, read after the hang, showed the second fault:
the state page in a swap back, both bench words a drop "for a while" of
10 ms in an external read (the swap's in page 130, the swap back's in
page 39), and the running slot matching neither image.

The console's `railfall` (`bark-fw/README.md`, Console) measures how
long the rail must be down for the chip to meet a power-up: its latch
set, the rail dropped, the latch read again. On board 3112, 2026-12-15,
no try of five cleared it at any time from 300 µs to 10 s, nor a
later run at any time up to 60 s, with the
chip's pins low or left as a dip leaves them: the chip's supply does
not fall when the rail's enables do, on a board with its cell. So on
the boards the rail bench does not starve the chip: it soaks real
swaps and swaps back through the new driver, and the host's tests carry
the proof for a chip that loses its supply.

## On the boards

The first run went through the night of 2026-12-15, the others on
2026-12-16:

| what | board, loader | result |
|---|---|---|
| `swapbench.py --rail`, 200 rounds, a console image of about 193 KB | 9654, the bench loader of an earlier build (`chip-silent` 9d60e99e) | 200 of 200 ok, 300 drops fired; up rounds 62.2 / 62.8 / 64.6 s from `reboot` to the port back (min / median / max), panic rounds 123.5 / 124.3 / 127.1 s |
| the same | 3112, the bench loader of this change as frozen | 200 of 200 ok, none cancelled, 300 drops fired; up 62.1 / 62.6 / 64.7 s, panic 123.0 / 123.8 / 126.1 s |
| a node image of 599 888 B, bench-signed, staged over USB with `image.py stage --reboot`, three times | 9654, the plain loader of this change, the console image running | from `reboot` to the port back 65.11, 65.10, 65.08 s |
| `railfall` | 3112 | the chip's supply did not fall at any time off up to 60 s (above) |

The model (`bark_image::boot::time`) gives a swap of 599 888 bytes,
with its three hashes and the clock's start, 69.4 s at the datasheets'
typical times and 76.0 s at their maxima. The board took 65.1 s for
that and more: the board's bootloader, the console's drain before the
reset, and the firmware's start to the port. So the board is at least
4.3 s faster than the typical figure, outside the model's range. Before
the reads back and the hashes the same model gave 55.4 s for an image
of 471 064 bytes, where the bench measured 55 s (roadmap D180): the
excess lies in what this change added, 7.4 s of reads back and 5.6 s
of hashes by the model for this image, where the board shows about
8.7 s for both. The hash is taken at its most cycles, every
instruction fetched alone; it has not been timed alone, so which of the
two the model overstates is not known. The model is left as it is: it
bounds the time away from above (spec "Updates over the mesh", the
install), and the app waits that bound, 82 s (`bark-app/lib/node_link.dart`,
`swapAway`).

Not shown on a board: no board has met a real fault of its chip, so the
swap cancelled for the chip, the firmware's day before it stages again,
the tries spaced and the store's slower retries are tested on the host
only. The rail soak on 3112 cancelled no round, as the chip's supply
held through every drop.

## What is not covered

- **A chip gone for good part way through a swap.** The running slot
  then holds part of each image, and the loader tries again, ever
  further apart, until the chip answers (roadmap D303). A person must
  bring the board back over USB.
- **A copy gone wrong in a swap back**, through a read garbled by a
  chip that answers by its end or a sag, or an erase cut short whose
  page the following write happens to match. The slot's check keeps the
  image back from starting, but nothing whole is left: a person must
  bring the board back over USB. In a swap, the same fault costs only
  the new image, which is given up; in the check, a refusal, and the
  image is gathered again.
- **A dead chip where an image is whole and the rest needs none.** In
  three states the loader resets for want of the chip although an image
  is whole in the slot and what is left could end without it: the swap
  back's first copy marked done, which only wrote the slot's page out to
  the chip, the new image still whole; the swap back whole and its end,
  word 1, the erase and the Revert magic, not yet written, the previous
  image whole; and a swap whole whose progress a cut in its confirmation
  cleared, the new image whole. Each needs a cut, or a chip that dies,
  in a window of one copy or one erase, and then a chip that stays dead:
  the node is off the air, trying ever further apart, until a person
  brings it back over USB. Booting there would need more states of the
  loader's own to tell them apart; it is not built.
- **A chip that dies after the swap, the new image never confirmed.**
  The loader starts the new image again on trial at every boot
  (`NotBack`), the watchdog resets it within 600 s, and the swap back
  fails again before it touches the slot: no internal flash is written.
  If the image hears a node it confirms and the cycle ends. Alone, or
  with an image that hears none, the node runs the new image for good,
  rebooting every 600 s or less, off the air some seconds each time; it
  serves its phone and relays as any node between, but keeps nothing on
  the dead chip: no carried messages, no mailbox, no update gathered.
- **A cut in the loader's refusal.** The refusal marks the image booted
  as the firmware does: it clears the progress, then erases the state
  page. A cut between leaves the swap's magic with the progress cleared;
  the next boot that finds the chip checks the staged image, and
  embassy-boot swaps back without a copy: the running image starts, but
  its start gives up the staged version, which never ran. The window is
  the page's erase, 85 ms at most.
- **A cut between the erase of the state page and the write of its
  magic** at a swap back's end. A power cut in the erase, or in the
  magic's write, leaves a page that reads as no swap asked for, so the
  loader starts the slot unchecked. After a swap back that copied
  right, the image back starts whole, but its start does not give the
  new image's version up, so the node gathers it once more. After a
  swap back that copied wrongly, the previous image starts as the copy
  left it. The window is the page's erase, 85 ms at most (nRF52840
  Product Specification, NVMC, tERASEPAGE), and one word's write, once
  in a swap back; closing it needs a word the loader writes before the
  erase and clears after, in a page a person's UF2 also resets.
- **A cut erase as it really is.** The host's tests cut an erase half
  way, its first half erased; a real cut leaves every cell of the page
  undetermined. Run on the state page as two partial erases leave it,
  the swap's magic kept, word 1 erased and the progress words from word
  k on erased, the loader does this:

  | the erase cut | k | the boot after |
  |---|---|---|
  | the confirmation's, after a swap | 1, 100, 300 | `KeptNew`, the new image |
  | the confirmation's, after a swap | 453 | `Trial`, the new image again |
  | the swap back's end | 0, 1, 300 | `Trial`, the new image again |
  | the swap back's end | 453, 454, 455, 600, 681 | `BackNotWhole` at every boot, neither image |
  | the swap back's end | 906 | `Reverted`, the previous image |

  Every boot that starts an image starts one whole, but a cut in the
  swap back's end with the progress so read leaves the node to a person.
  The windows are each one page's erase, 85 ms at most, on boards that
  run on a cell and reset only on an error or the watchdog.
- **A program into the store's head or staged slot that clears a bit
  it sets**, as a program whose bytes or address a sag garbled on the
  bus might. Only an erase mends it, and the sector holds the decoded
  blocks beside it, whose pieces are gone and whose done marks the head
  cannot unset. The store reads the bytes again at every step and stops
  there, reporting a flash error each time; a reset decodes the block
  onto the same bytes again. The gather ends only with a newer image,
  whose start clears the store, never with a verdict on this one. A
  program garbled to another address is not seen at all.
