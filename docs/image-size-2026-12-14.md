# The node image's size (2026-12-14)

**Status:** measured on the node image of `e6101269`; two changes made
(What was done), then six more on `dc3556b5` (The second part); what
remains is listed with its estimates (How much more there is).

## The question

The node image was 601 256 B, 40 blocks over the mesh: exactly the
budget `bark-fw/scripts/image.py` holds CI to (`BUDGET_BLOCKS`), under
the 48 the update carries. A block is 15 808 B and the packed image
carries a 256-byte header, so the image fits in 39 blocks up to
600 448 B and in 38 up to 584 640 B. A clock-chip driver of 3 to 4 KB
and more after it need room. Where do the bytes go, and what can be
saved without losing behaviour or clarity?

## How it was measured

As `docs/flash-2026-11-06.md` did: the firmware's release build as CI
runs it (`cargo build --release` in `bark-fw`, stable Rust 1.100.0),
the image's size read back with `scripts/image.py size`, the accounting
by `cargo bloat` and `llvm-nm -S --size-sort` on the same ELF. An option
was measured by building with it. Debug info is not in the image. A few
tens of bytes are noise: any change moves code and constants around.

The profile is `opt-level = "z"`, fat LTO, one codegen unit, and the
target's `panic = "abort"`; source paths are cut to the crate's
directory (`scripts/rustc-remap.sh`). Panic locations, `Debug` and the
panic machinery are stripped only by nightly flags
(`docs/flash-2026-11-06.md`, The options, measured); stable 1.100 has
none of them.

## Where the bytes go

Sections: `.text` 523 020 B, `.rodata` 69 672 B, `.data` 8 304 B,
vector table 256 B.

By crate, `.text` only (`cargo bloat --crates`):

| Crate | KiB | What |
|---|---|---|
| bark-proto | 97.1 | the core; `Node::handle` alone 22.3 |
| bark-fw | 85.1 | the GATT service's writes 11.0 and serving 8.0, the node's task 12.5, the update over the mesh 10.2 |
| embassy-executor | 58.9 | our tasks' bodies, inlined into each task's poll: main 10.9, radio 9.8, phone 7.3, screen 6.4, GPS 5.8, the BLE serving 5.3, USB 4.1 |
| trouble-host | 51.4 | the BLE host; its receive runner 11.0, pairing 5.7 |
| bark-driver | 48.5 | the driver 10.4 in its largest step, the SX1262's start 5.2 |
| unnamed | 32.0 | the controller's and the MPSL's internal functions |
| std | 30.3 | `core::fmt`, panics, `memcpy`, integer division, soft `f64` |
| nrf-sdc-sys, nrf-mpsl-sys | 31.9 | the BLE controller and the MPSL |
| bark-parts | 9.5 | |
| bark-image | 8.9 | the signature's check 5.2 |
| ed25519-compact | 8.3 | |
| others | 36 | bark-app-layer 4.9, bark-link 4.5, libm 3.5, p256 3.4, embassy-nrf 3.4, bark-screen 3.2, embassy-usb 2.9, blake2 2.2, sha2 2.1, bark-node 2.1 |

Across crates:

- **Log lines.** 280 call sites; every line together costs 57 504 B
  (the image built with `log`'s `max_level_off`), the info lines alone
  36 376 B (`max_level_warn`). By file, each file's lines left out:
  `ble.rs` 10 704, `node.rs` 9 048, `bark-driver/src/lib.rs` 6 808 (of
  it the trace line, `{:?}` of every trace event, 5 056),
  `update/mesh.rs` 6 312, `parts/src/update.rs` 2 712,
  `parts/src/start.rs` 2 344, `mailbox.rs` 2 272, `update/phone.rs`
  2 208, `sx1262.rs` 1 344, `gps.rs` 1 064, `tables.rs` 1 048,
  `main.rs` 1 016, `carry.rs` 864, `store.rs` 640, `update.rs` 600, the
  rest under 600 each. Of a line's cost, about 40 B was the file, line
  and module `log` builds into every call, which the log never prints:
  10 488 B in all (taken for `bark-fw`, What was done). The log is plain
  `core::fmt`, not `defmt`.
- **Panics.** 1 806 source locations of 16 B each in `.rodata`,
  28.9 KB, named by 159 file paths (4.7 KB of the strings). Of the call
  sites: 368 "`async fn` resumed after completion", one for every
  `async fn` and block, 145 formatted panics, 57 index and 53 slice
  checks, 42 `RefCell` borrows, 30 `unwrap` and `expect`. trouble-host
  holds 367 of the locations, `ble.rs` 188. trouble-host's `unwrap!`
  writes the expression it unwraps into its message: 24 messages,
  1.5 KB.
- **Formatting.** 121 `Debug` implementations take 11.0 KB of code,
  52 `Display` 8.2 KB; their names are much of the 27.9 KB of strings in
  `.rodata`. The largest is the trace event's `Debug`, 3.5 KB. `Debug`
  of the ASN.1 errors (`der`, `const_oid`, `sec1`) reaches the image
  through the BLE pairing's P-256, about 2 KB with its names. No float
  is formatted; `u64` and `i64` `Display` are 0.3 KB each.
- **`.data`**, 8 304 B of initial values, which flash holds: the
  update's store (`update/mesh.rs`, `STORE`) 4 192 B, the phones'
  records (`phones.rs`) 1 036 B, the running image's table
  (`update/mesh.rs`, `RUNNING`) 1 024 B, the phone link's state
  (`ble.rs`, `LINK`) 824 B. Each is there because some byte of its
  empty value is not zero, a `None`'s niche or a count that starts
  at 1.
- **Floating point**, about 8 KB: `LocalPlane::new` 3.5 KB of soft
  `f64`, `libm` 3.5 KB (`powf` 1.3 KB, `sin` and `cos`), the compiler's
  `f64` add, multiply and conversion 2 KB.
- **Tables of constants**: the update code's GF(256) tables
  (`bark-image/src/code.rs`) 1.5 KB, the Ed25519 base points 1 KB,
  BLAKE2's schedule 0.8 KB.
- **Duplicates.** No generic is instantiated twice for more than
  1.5 KB: the core, the driver and each task exist once. The 18 task
  polls are different code. The largest repeated generic was the
  quicksort of the held messages' IDs, 2.7 KB in one instance (What
  was done).
- **Bench and console.** The bench's commands are left out of the node
  image (`bench.rs` behind its feature) and the console is its own
  program. What a bench loader's reset recorded is still read and
  logged at boot (`parts/src/update.rs`, `bark_image::boot::cut`),
  about 0.6 KB.

## The options

Change in the image, in bytes, measured where a number is given without
"about".

**(a) Build settings and dependencies, no change to the source**

| Option | Δ | Cost | Take now? |
|---|---|---|---|
| `log` through `bark-fw/log`: its macros without file, line and module | −9 792 | none seen: the lines read as before; one small crate | taken |
| the same for `bark-parts` and `bark-driver` | about −1 900 | a dependency from the host workspace's driver into the firmware's, or a crate of its own | `bark-parts` since; the driver in the second part |
| lld `--icf=all` | −2 520 | folds identical read-only data, so two constants can share an address; the executor tells its own wakers by their vtable's address | no, as in `docs/flash-2026-11-06.md` |
| LLVM's machine outliner always | −264 | an internal LLVM flag | no |
| nightly `-Zlocation-detail=none`, `-Zfmt-debug=none`, `immediate-abort` | about −28 000, −16 000, −53 000 (2026-11-06) | a dated nightly, and a panic from the field names no place | no |

**(b) Mechanical changes to the source, no change in behaviour**

| Change | Δ | Cost | Take now? |
|---|---|---|---|
| the held IDs kept in order as they are gathered, not sorted (`record_place`) | −2 736 | up to about 5 000 moves of an ID when the queue is full, against a sort's few hundred comparisons | taken |
| `STORE`, `RUNNING` and `LINK` built at boot into zeroed statics, out of `.data` | about −6 000 | a `StaticCell` or `Option` and its init in `update/mesh.rs` and `ble.rs` | in the second part |
| `PHONES` the same | about −1 000 | an `Option` or a once-cell, and a panic if read before `init` | in the second part |
| the GF(256) tables computed at boot | about −1 500 | 1.5 KB of RAM | no: RAM is the scarcer |
| `ble.rs`'s `HostError` and `AttLine`, and the BLE host's `Debug` they reach, as codes | about −1 000 to −2 000 | the log reads numbers for names | no: `ble.rs` is being changed |

**(c) Changes in behaviour or removals; listed, not taken**

| Change | Δ | Cost |
|---|---|---|
| the info lines out of the release image (`max_level_warn`) | about −30 000 | the release node's log says only what went wrong; the bench reads info lines |
| the info lines of one file shortened or left out | `ble.rs` about −8 400, `node.rs` about −7 700, `update/mesh.rs` about −4 800, the rest under 2 000 each | what the file's lines tell; the bench's scenarios match some |
| the trace line written in a short form of its own | up to −5 056 | the bench's `line` patterns match its `Debug` form (`bark-fw/bench/a2-line.toml`) |
| trouble-host's `unwrap!` without the expression | −1 344 | the panic names its file and line, not the expression; a change to the vendored copy; taken in the second part |
| `powf(x, 3.0)` as `x * x * x`, `LocalPlane::new` in `f32` | about −1 500 to −4 000 | numbers that differ in the last bits |
| the bench loader's cut report out of the node image | about −600 | the bench reads it after a swap |

## What was done

On branch `size-pass`, each its own commit:

| Commit | Image | Δ |
|---|---|---|
| `e6101269`, before | 601 256 B, 40 blocks | |
| `log` through `bark-fw/log` | 591 464 B, 39 blocks | −9 792 |
| the held IDs kept in order, not sorted | 588 728 B, 39 blocks | −2 736 |

Static RAM stays 214 720 B and the stack 46 400 B, above its floor of
24 576 B. The image has 11 720 B before a 40th block and needs 4 088 B
less for 38.

## The second part

On branch `size-pass-2` from `dc3556b5`, whose image was 599 896 B, 39
blocks (the clock chip's code and the confirmed fetch had come since),
static RAM 215 688 B and the stack 45 432 B. Each its own commit:

| Change | Image | Δ |
|---|---|---|
| the update's store (`STORE`) starts as zero bytes; `Store::clear` empties it at boot | 595 800 B | −4 096 |
| the running image's table (`RUNNING`) built into a `StaticCell` once, as the mailbox's is | 594 808 B | −992 |
| the phones' records (`PHONES`) start as zero bytes; `phones::init` sets them | 593 768 B | −1 040 |
| trouble-host's `unwrap!` without the expression's text | 592 528 B | −1 240 |
| the phone links' state (`LINK`) starts as zero bytes; `ble::init` sets it | 591 992 B | −536 |
| the lean `log` crate moved to the top as `bark-log` | 592 008 B | +16 |
| `bark-driver` on `bark-log` | 591 136 B | −872 |

In all −8 760 B: 591 136 B, 39 blocks, 9 312 B before a 40th and 6 496 B
over 38. Static RAM is 215 696 B, the stack 45 424 B; `.data` is down
from 8 336 B to 1 256 B.

A static whose first value has a byte that is not zero is kept whole in
flash and copied to RAM at boot. Built at run time from a constant, as
a once-cell's `get_or_init` would, the same value goes to `.rodata`
instead: measured, `STORE` so grew by 160 B. So the statics start as
zero bytes, which rustc checks are a valid value of their type when it
builds a static, and `start_node` sets them before any task runs, the
code writing only the bytes that are not zero. `RUNNING` is filled once
a boot from what the flash holds, so it takes a cell as the mailbox
does. `LINK`'s setting saves 536 B of its 824 (the code that sets it is 288 B).

`bark-driver` is a member of the host workspace, so a path from it into
`bark-fw/log` made the host's `cargo fmt --all` walk into the firmware's
workspace and check its vendored crates, which fails. The crate moved to
the top beside `bark-proto`; the firmware's format check leaves it to
the host's, and `scripts/release-changed.sh` counts it as the
firmware's.

Tried and dropped: nothing else of the candidates is both large and
free of a change in what the node says or computes. No generic is
instantiated twice for more than 1.6 KB, as before. The clock chip's
code is about 4 KB, its task's poll 1.5 KB, the edge 1.2 KB and the bus
1.4 KB, with three log lines; the mailbox's task 1.9 KB and its opening
1.0 KB: nothing in them is repeated. `u64` division (0.9 KB) and `i64`
`Display` (0.3 KB) have many callers. The panics' `expect` texts are
about 1 KB, each naming the invariant it checks. The 368 "`async fn`
resumed after completion" panics and the path of `core`'s compiled
`fmt` code have no stable remedy. The statics still in `.data` are each
under 300 B: `REQUEST`, `SERVE` and `FORGET` (`turn::Ask`, a `None` in a
niche) together 372 B.

## How much more there is

Without changing what the node says or computes, little: the small
statics above, about 0.5 KB with a representation of `ask::Held` whose
empty value is zero. 38 blocks need 6 496 B more, which only the options
of (c) reach: the info lines of one file, the trace line in a short
form (which the bench's patterns match), `LocalPlane::new` in `f32` and
`powf(x, 3.0)` as a product (about 1.5 to 4 KB, the last bits of the
numbers), or `ble.rs`'s `HostError` and `AttLine` as codes (1 to 2 KB,
the log reading numbers for names).
