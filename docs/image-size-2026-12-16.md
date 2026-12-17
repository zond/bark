# The image's size, 2026-12-16

What was taken out of the node image on 2026-12-16 (roadmap D312 to D314), and
what is left to take when the bytes are needed. Earlier work and the options
refused then are in `docs/image-size-2026-12-14.md`. Sizes are of the packed
image at version 54; a block is 15 808 B of it, and an update sends one more,
the table.

## Taken

| Change | Image after | Less |
|---|---|---|
| before, `main` at 8a522ec6 | 600 912 | |
| the cosine of a latitude as a short series, not the library's for any angle | 596 136 | 4 776 |
| a panic a trap where it happens, kept by its address | 530 488 | 65 648 |
| the radio's commands encoded in `parts/src/radio.rs`, without `lora-phy` | 517 576 | 12 912 |
| the Bluetooth host without what a node never uses | 509 592 | 7 984 |
| the log without lines nothing reads, its large `Debug` lines in the bench build only | 497 264 | 12 328 |

Our own code is about 7 bytes a line, so a block is some 2 000 lines: dead
weight in libraries and text gave more than shorter code would.

## Kept for later

- **Log lines as short codes: 10 to 12 KB at most.** A line sends a number that
  names its text, and its values; the text stays in the build's ELF, and the log's
  reader puts it back. Measured on 11 lines: 52 B less for a line without values,
  40 B with integers, 44 B with IDs, and 136 B of fixed code. 207 lines remain, with
  8 757 B of text. Lines with a value of a type of its own need an encoding each,
  so the whole sum is the most it can give. Whoever reads a log needs the repository
  and the build, as for a crash's address; the scenarios' patterns then match the
  text the reader puts back. Nothing on the air or on the phone link changes, so any
  release can do it.
- **The image compressed for the air.** LZMA with a 16 KB window and a filter for
  Thumb branches brought the image of 509 592 B to 335 081 B, 22 blocks for 33;
  deflate with 8 KB, to 385 462 B, 25 blocks. The unpacker's own size is not
  counted. It saves time on the air, a third of it, and room in the external
  flash, not in the processor's. It changes the update's form. Left out of the first
  deployment by the owner, 2026-12-17: 33 blocks are under the budget of 40. Wanted
  after it, it takes two releases, one that reads the new form and one that sends it.
- **The difference from the version a node runs.** Today's image with v53's at hand
  compressed to 104 546 B, 7 blocks. It serves only nodes of that version, so the
  whole image is sent too.

Not worth taking: the time arithmetic shared in functions of its own, 392 B.
