# The external flash believed only while it answers, 2026-12-15

Roadmap D308. The change: the driver reads only from a chip it finds
powered from before the read to after it, asks the chip's ID after a
program or an erase, and reads back what it programs; the loader starts no
image a swap or a swap back put in place before it hashes to its
header; and a bench loader drops the chip's rail in a swap to prove it
on a board.

## What goes wrong

The board drives the ZD25WQ16B by software on six pins
(`external-flash-2026-11-06.md`). Its DO has a pull-down: a chip that
stops answering, its supply dipped or a joint open, drives nothing, and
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

A supply dip is short. A page's read takes about 32 ms; a dip of a few
milliseconds inside it resets the chip, which then drives nothing for
the rest of the read, or for a stretch of it, and answers again by its
end. An ID asked after the read is answered, and the read would pass
with bytes that are not the chip's.

## What the datasheet says

The ZD25WQ16B datasheet as LCSC serves it (read 2026-12-15; its table
of program and erase times is numbered 4-4 there, where the driver's
comments say 4-3):

- **"Status Register", WEL bit:** the write enable latch, bit 1, read
  only; set, the chip takes program, erase and status writes.
- **"Write Disable (WRDI)":** the latch is cleared at power-up, by Write
  Disable, and at the end of a status write, a program, an erase, a
  security register's program or erase, and a reset. Nothing else is
  listed: not a read, a status read, deep power-down or its release.
- **"Write Enable (WREN)", `06h`:** sets the latch.
- **"Power Up/Down and Voltage Drop"** (4.5, "Operation Conditions"):
  the chip's power-up is ensured only when its supply falls below
  VPWD, 1 V, for at least tPWD, 300 µs; after it the chip is in standby,
  not deep power-down ("Deep Power-down (DP)").
- **4.5, "At Device Power-Up and Power-Down":** CS# should follow the
  supply as it rises, so that the chip is not selected.

So a latch set before a read and found set after it shows that the chip
met no power-up between. A chip that does not answer at all gives the
status DO's pull leaves: `00h`, the latch clear, or `FFh`, a write in
progress; either fails. The ID after a read is then not needed, and is
dropped: a chip back by then would answer it anyway.

What the datasheet does not say: what a sag that stays above 1 V, or
below it for less than 300 µs, does. Such a sag may garble a read
without clearing the latch.

## The change

In `bark-image/src/ext_flash.rs`:

| | before | now |
|---|---|---|
| a read | `03h`, the bytes, sleep | `06h`, `03h` and the bytes, `05h` and the status, `04h`, sleep; a status without the latch set, or with a write in progress, fails the read with `Error::Unpowered` |
| the end of a program or an erase | the status's busy bit clear | the same, then `9Fh`, by the operation's owner only (`Chip::finish`) |
| a write, `NorFlash::write` | page programs, each waited out | the same, then the bytes read back: each as sent, else `Error::NotWritten` |
| a program in steps, `Chip::programmed` | none | the bytes read back: each bit the program cleared read clear, else `Error::NotWritten` |

The write compares exactly because embassy-boot writes only erased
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
  made again whole at the next boot, and no progress word follows a
  write the chip did not take. The loader resets on any flash error, as
  before.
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
  since, and polls again a second later, as for any flash error. The
  store stays where it was, its block's further writes and its done
  mark waiting, and goes on once the bytes read back right; it gives
  nothing up and has no limit, as no other flash error of the store's
  has. A full slot's image costs some 13 s of reads back over its
  programs and as much over its erases, against the hours its gathering
  takes, and a block's decode 1 017 steps more, 137 599 for one from
  none of its data pieces.

A read's checks take four bytes on the bus, as many as the ID would
have, 32 µs at the bus's 8 µs a byte; the ID after an end takes as many.
A read of `CHUNK`, 16 bytes, takes 219 µs, a
program's read back as much, within the firmware's stretch of 250 µs
without an await. A swap moves three pages over the bus for each of
the slot's 227, where it moved two: 255.7 ms a page instead of 223.0 ms
(`bark_image::boot::time`). Its cost with the slot's check, below, is
given there.

## The slot checked before it starts

The latch shows only a power-up. A sag that stays above 1 V, or falls
below it for less than 300 µs, may garble a read with the chip answering
throughout and its latch kept, and no check of the driver's sees it.
The record holds what is needed to see it after the copy: the staged
image's header, with its length and SHA-256, and the header of the
image that ran when it was staged (`bark-image/src/record.rs`,
`RUNNING_AT`).

So the loader hashes the running slot's first `length` bytes, in
internal flash, before it starts an image a swap or a swap back put in
place (`bark_image::boot`, `whole`):

| the boot | the header | if it does not match |
|---|---|---|
| a swap just whole, `Boot::Trial` | the staged one | the previous image swapped back at once, `Boot::BadCopy` |
| a swap back just whole, and every boot after it until the image back starts (`State::Revert`, `back`) | the one kept for the image that ran | the new image kept, if whole in the slot or on the chip, `Boot::KeptNew`; else nothing started and the loader resets, `Boot::BackNotWhole` |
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
new image, as the slot held it, and of the previous image only its last
page. An image back that does not match has no whole copy anywhere, and
starting it would run code that is not the image's. But the new image is
whole on the chip, as it was whole in the slot after its swap, which
hashed it: on the host, after every page of a swap back copied wrongly,
the chip held it whole. So the loader hashes the chip's first `length`
bytes against the staged header, still at the record's first place, and
if they match asks the swap again as the firmware asks one: embassy-boot's
`mark_updated`, which clears the progress, erases the state page and
writes the swap's magic, so that `prepare_boot` runs a swap from its
first copy. The record is not touched: its check word stays, so the
swap is not checked again, and the header kept for the image back stays
too, though it no longer matches anything whole. After the swap the
loader hashes the slot against the staged header, and if it matches
marks the image booted (`mark_booted`), kept, not on trial: the swap
put the previous image on the chip as the swap back left it, so a swap
back after a trial that failed would bring the same wrong copy back,
and a trial could only fail into the same swap back and swap again,
every ten minutes or so for a node that hears no other. That cycle,
about 12.5 minutes a round, would erase each page of the slot twice a
round, 230 times a day, and so reach the internal flash's 10 000 erases
(nRF52840 Product Specification, NVMC) in about 43 days, and the chip's
100 000 (ZD25WQ16B datasheet, Features) in about 435. Kept, the image
costs one swap more, once: each page of the slot and each sector of the
staged slot erased once more, and the state page twice. The image's
first start sees no swap and keeps it as a running image; nothing gives
its version up. The loader counts that swap for the firmware (**The
time away**, below).

The same check also finds the new image whole in the slot itself. A cut
in the marking of an image as booted, by the firmware as it keeps its
image or by the loader here, after `set_magic` cleared the progress and
before it erased the state page, leaves the swap's magic with a cleared
progress, which embassy-boot reads as a swap done: the next boot swaps
back without copying a page, and the slot still holds the new image.
Its kept header does not match, and before this the loader would have
reset for ever; with no header kept it started the new image as the
image back and gave its own version up. Now it marks it booted, as it
was being.

A boot without the chip cannot reach the copy, and resets until the
chip answers. Where neither copy is whole, as when a swap copied the
new image wrongly (`Boot::BadCopy`) and the swap back then copied the
previous image wrongly too, or the swap again copied wrongly, the loader
starts nothing and resets at every boot, each a hash of the slot and
none an erase, until a person loads an image through the board's
bootloader, which runs first at every reset and still takes a double
press of the reset button. A reset is chosen over a halt so that a
check misled once, by a fault that passes, is made again. With no
header kept for the image back, as after a board flashed without one
(`bark-fw/scripts/uf2.py` without `--header`) and only until its first
update, there is nothing to check against, and it starts unless the
slot holds the new image whole.

A power cut in the swap again: before the state page's erase, the next
boot finds the swap back's state and does it all again; in the erase,
or in the write of the swap's magic after it, see What is not covered;
in the swap, the next boot goes on with it as with any swap, and starts
the image on trial, as it cannot tell this swap from another, so a
trial that fails swaps back and the loader swaps again; in the marking
as booted, the slot is kept as above.

**The time away.** A swap and a swap back in one boot keep the node off
the air for two swaps, and the image back finds the mark its own image
left before the reboot, which the new image never took. A bound from
that mark would count one swap. So after a swap back, as the state page
read before the image's start shows, the firmware does not use the
mark. A reset of the loader's, its answer to a flash fault in a swap or
a swap back, and the swap again add a bootloader and copies that the
firmware cannot see: it would find a soft reset and one swap, or none.
So the loader counts them in a word of the RAM that a soft reset keeps,
beside the mark and sealed as it is (`bark_image::kept`), and the
firmware's next boot reads and clears it: with a count the time away is
not known. In both cases a reading of the clock chip still measures it
(spec "Updates over the mesh", the install). RAM rather than the
record: the count lives exactly as long as the soft resets it counts, a
power cut, which loses it, is itself a cause that bounds nothing, and
the firmware clears it without an erase. Before the first deployment
every board is flashed together; an older firmware would read the new
word's place as the end of its panic message's region.

**The cost.** The loader runs the hash from the internal flash with the
instruction cache off. Its compression of a 64-byte block runs 3 151
instructions, 1 053 of them loads, 80 of those from the flash, counted
by running the loader's release build in an emulator; taken each at a
cycle and the flash's 2 wait states at most (nRF52840 Product
Specification, CPU, WFLASH), each load a cycle more, and the block's 16
words read from the slot, that is at most 10 746 cycles, 168 µs a block
at 64 MHz: 1.6 s for an image of 600 000 bytes, 2.4 s for one that fills
the slot (`bark_image::boot::time::hash_us`). Not yet timed on a board.
An install pays it three times, in order: the staged image read over
the bus, the running image in the slot, counted at the slot's longest,
both before the swap, and the new image after it. A full slot's swap is
then 73.8 s by the datasheets' typical times, where it was 59.0 s before
this change, and the bound on the time away after an install 81.4 s at
the slot's longest, where it was 66.7 s (spec "Updates over the mesh",
the install). A swap back pays its copies and the hash of the image
back. The loader grows from 9 376 B to 12 476 B of its 16 384; the
firmware is 598 352 B, 39 blocks over the mesh as before.

## Proof

On the host (`cargo test -p bark-image`):

- `ext_flash::tests`: a chip that stops answering, DO low or high,
  fails every operation; a read and a program's check with the supply
  dipped inside and back before their end fail; a program the chip lost
  and a write over an erase it did not finish are `NotWritten`; a mark
  over written bytes is programmed.
- `boot::tests::silent`: the fake chip's supply cut at the start of
  every operation of a swap and of a swap back on the staged slot, or
  half way through its bytes, DO low or high, the chip back 64 bytes
  later in the same command, at the next boot, or after two boots
  without it. No boot runs an image that is not whole, or another than
  the one it names, and the phase ends with each image whole where it
  belongs once the chip is back. With the ID asked after a read in place
  of the latch, the dips fail: a swap back reverted with the wrong image
  in place, and a good image refused by its hash.
- `boot::tests::sag`: one bit of a page coming wrong in the read that
  copies it into the slot, the chip answering throughout, for every
  page of a swap and of a swap back of images that fill the slot. A
  swap never starts the image, swaps back at once and leaves the
  previous image whole and running; a swap back never starts the image
  back, and swaps the new image in again and keeps it, for every page.
  A swap back found by a later boot is checked again, and one found not
  whole by a boot without the chip waits for one with it; a swap whole
  but never checked does not start without the chip. With the new image
  garbled in the slot before the swap back, as a swap's bad copy leaves
  it, the dead end: nothing starts, with the chip or without. And the
  power cut at every operation of the internal flash in the boot that
  swaps back wrongly and swaps again, sampled, and at every one of the
  state page, then boots until one ends: each starts the image it names,
  whole, but for four cuts, the erase of the state page and the write of
  its magic, in the swap back and in the swap again (What is not
  covered). Those of a swap and of the image back fail with the slot's
  check removed; those that keep the new image, without the keeping.
- `boot::tests::kept`: the header kept for the image back over a
  board's histories: flashed with its header, then a trial that fails;
  an image confirmed, then a second whose trial fails; two swaps back in
  turn; a hand flash during a swap back; and a header kept for other
  bytes, which the loader strikes before the swap, so that the swap back
  starts the image back. Without the strike that last one ends
  `BackNotWhole` on a healthy board. A cut in the keeping of a new image
  that leaves its progress cleared: the new image is kept, with a header
  kept or without; it ended `BackNotWhole`, or started as the image back
  and gave its own version up, before. The swap back is known from the
  state page until the image back starts.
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
  60 swaps and 60 swaps back, falling in reads among others; it fails
  the same way with the ID in place of the latch.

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
no try of five cleared it at any time from 300 µs to 10 s, with the
chip's pins low or left as a dip leaves them: the chip's supply does
not fall when the rail's enables do, on a board with its cell. So on
the boards the rail bench does not starve the chip: it soaks real
swaps and swaps back through the new driver, and the host's tests carry
the proof for a chip that loses its supply.

## What is not covered

- **A chip gone for good part way through a swap.** The running slot
  then holds part of each image, and the loader resets until the chip
  answers (roadmap D303). A person must bring the board back over USB.
- **Two copies gone wrong in one install**, through a sag that garbles
  a read without the chip's power-up, or an erase cut short whose page
  the following write happens to match: a swap's and then its swap
  back's, or a swap back's and then the swap again's. The slot's check
  keeps either image from starting, but nothing whole is left: a person
  must bring the board back over USB. One such fault in a swap costs
  only the new image, which is given up; one in a swap back costs the
  previous image, and the new one is kept.
- **A cut between the erase of the state page and the write of its
  magic.** embassy-boot ends a swap back by erasing the state page and
  then writing the swap back's magic; the loader's swap again erases it
  and writes the swap's. A power cut in the erase, or in the magic's
  write, leaves a page that reads as no swap asked for, so the loader
  starts the slot unchecked. After a swap back that copied right, the
  image back starts whole, but its start does not give the new image's
  version up, so the node gathers it once more. After a swap back that
  copied wrongly, the previous image starts as the copy left it. The
  window is the page's erase, 85 ms at most (nRF52840 Product
  Specification, NVMC, tERASEPAGE), and one word's write, once in a
  swap back and once in the rarer swap again; closing it needs a word
  the loader writes before the erase and clears after, in a page a
  person's UF2 also resets.
- **A program into the store's head or staged slot that clears a bit
  it sets**, as a program whose bytes or address a sag garbled on the
  bus might. Only an erase mends it, and the sector holds the decoded
  blocks beside it, whose pieces are gone and whose done marks the head
  cannot unset. The store reads the bytes again at every step and stops
  there, reporting a flash error each time; a reset decodes the block
  onto the same bytes again. The gather ends only with a newer image,
  whose start clears the store, never with a verdict on this one. A
  program garbled to another address is not seen at all.
