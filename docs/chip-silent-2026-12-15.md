# The external flash believed only while it answers, 2026-12-15

Roadmap D308. The change as the owner cleared it: the driver asks the
chip's ID after every read and before it believes an end, and reads back
what it programs; a bench loader drops the chip's rail in a swap to
prove it on a board.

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

## The change

In `bark-image/src/ext_flash.rs`:

| | before | now |
|---|---|---|
| a read | `03h`, the bytes, sleep | the same, then `9Fh`; an answer other than `BA 60 15` fails the read with `Error::Absent` |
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
  so that no step moves more than a chunk over the bus. It reads nothing
  back: a slot's CRC-32, a block's hash and the staged image's hash
  already catch a lost write.

The ID costs four bytes on the bus after each read and each end, 32 µs
at the bus's 8 µs a byte; a read of `CHUNK`, 16 bytes, takes 219 µs, a
program's read back as much, within the firmware's stretch of 250 µs
without an await. A swap moves three pages over the bus for each of
the slot's 227, where it moved two: 255.7 ms a page instead of 223.0 ms,
a full slot's swap 66.4 s instead of 59.0 s by the datasheets
(`bark_image::boot::time`). The bound on the time away after an install
grows with it, 74.1 s at the slot's longest instead of 66.7 s (spec
"Updates over the mesh", the install). The loader grows from 9 376 B to
9 856 B of its 16 384; the firmware from 596 824 B to 597 728 B, 39
blocks over the mesh as before.

## Proof

On the host (`cargo test -p bark-image`):

- `ext_flash::tests`: a chip that stops answering, DO low or high,
  fails every operation; a program the chip lost and a write over an
  erase it did not finish are `NotWritten`; a mark over written bytes is
  programmed.
- `boot::tests::silent`: the fake chip's supply cut at the start of
  every operation of a swap and of a swap back on the staged slot, or
  half way through its bytes, DO low or high, the chip back at the next
  boot or after two boots without it. No boot runs an image that is not
  whole, or another than the one it names, and the phase ends with each
  image whole where it belongs once the chip is back. With the ID and
  the read back removed, the same tests fail.
- `a_dropped_rail_never_lets_a_wrong_image_boot`: the bench loader's
  rail, below, on the fake chip, at moments drawn as it draws them, in
  40 swaps and 40 swaps back.

On a board, a bench loader built with `BARK_LOADER_BENCH=rail`
(`bark_image::boot::cut`, `Railed`) drops the chip's rail once in each
swap and each swap back, at a moment drawn evenly over the time the
chip's bus is busy in the phase, and goes on. The draw also says for how
long: until the reset, wherever the moment falls; or 100 ms, from the
end of the command the moment falls in, so that the chip comes back
between two commands. `bark-fw/scripts/swapbench.py --rail ID 200`
runs the rounds of "Resets in a swap" with it (roadmap, Phase 2, "The
rail dropped in a swap"). Not yet run.

## What is not covered

- **A chip gone for good part way through a swap.** The running slot
  then holds part of each image, and the loader resets until the chip
  answers (roadmap D303). A person must bring the board back over USB.
- **A chip that answers its ID after a read whose data it garbled**, as
  when its supply dips within the read and recovers before the ID; and
  an erase cut short whose page the following write happens to match.
  The ID proves that the chip answered after the read, not throughout.

A clean way to close the second, not built: the staged image's hash is
in the record, and the record keeps the header, with its hash, of the
image that ran when it was staged. Once a swap is whole, before it
starts the image, the loader could hash the running slot's first
`length` bytes, internal flash, about 0.15 s; a mismatch would reset
without starting it, and the loader's next boot would swap the previous
image back, as for an image that did not confirm. A swap back would be
checked the same way against the kept header's hash. The figure is an
estimate: SHA-256 on the nRF52840 at about 15 cycles a byte, 597 728
bytes, 64 MHz. A swap back whose result fails its hash has nothing left
to fall back to, and would still need a person.
