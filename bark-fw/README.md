# bark-fw

Firmware for the LILYGO T-Echo (nRF52840 + SX1262, 433 MHz build). Its own
Cargo workspace, cross-compiled for `thumbv7em-none-eabihf` (roadmap D7).

Current state (2026-11-09). It runs on four boards on the bench and is
released as `bark-fw-<F>`, F the firmware's version in a release, which
stays when only the app changed (`DEVELOPING.md`, "Releases";
Verified and unverified, below). It starts behind a loader of its own,
which swaps in a staged image, from the phone, the mesh or the console,
and swaps it back if it does not confirm itself (Updates, below). The
firmware blinks the green LED at 1 Hz while on USB, logs over USB CDC-ACM (a banner with the firmware version
and constants from `bark-proto`, the causes of the last reset, the
previous boot's fault or panic if there was one, an uptime line every 10 s while on USB), shows the
board's node ID on the e-paper (Display, below), powers up the
SX1262 at bark's modulation (SF5, 125 kHz, CR 4/5, CRC on, private sync
word, the receiver set for the 927-symbol long preamble) and then does
one of two things, chosen when it is built:

| Build | Runs |
|---|---|
| `cargo build --release` | the protocol core: a relay on USB, and on battery what its motion and its battery make it |
| `cargo build --release -p bark-console` | the measurement console (below), `target/thumbv7em-none-eabihf/release/bark-console` |
| `BARK_SURVEY=<k> cargo build --release -p bark-console` | the console as a survey on channel k, for a board left away from the host (Survey build, below) |
| `BARK_SURVEY=<k> BARK_SURVEY_QUIET=1 cargo build --release -p bark-console` | the survey reading the noise only, sending nothing (Survey build, below) |

Every board runs the same node. Its role is not a setting: the firmware
reads whether USB power is present from the nRF52840's VBUS detection
(Product Specification, POWER, USB supply: `USBREGSTATUS.VBUSDETECT`,
and the `USBDETECTED` and `USBREMOVED` events) and reports it to the core
at boot and at every change (`Platform::Power`, `src/power.rs`). On
battery it reads the cell once a minute between radio operations
(`Platform::Battery`, `parts/src/battery.rs`). The core is a relay on USB; on
battery a carried one turns sleepy at once and a fixed one when its
battery is low (spec "Sleepy nodes"; roadmap D152). A person at the
board may force the other role by holding the user button 3 s, until
USB is next plugged in or pulled (`Platform::ForceRole`; Display,
below). For bench work,
`BARK_ON_BATTERY=1` at build time, in a bench-only image (below),
reports battery whatever USB says, hands the core its stored record as
a sleepy node's and leaves the battery levels off, since the readings
are the charger's, so that a board on the bench's USB boots sleepy,
stays so and still logs (`scripts/measure.md` step 5). Any other value
fails the build.

`BARK_IGNORE=<id>` at build time, twelve hex digits as the banner prints a
node ID, makes a bench build deaf to that node: the driver drops each of
its frames, heartbeat, DATA or ACK, as if the radio had not heard it
(`bark_driver::BENCH_DEAF_TO`). Boards on one desk all hear each other;
two built deaf to each other, with a third between, are a line for the
routing tests (`docs/bringup-2026-11-06.md`). The radio still receives
those frames, so they still keep it busy and still make its
listen-before-talk wait, which a line's ends would not. The node logs
`bench build: deaf to ..` after its `node id=` line. Neither flag is for
a board that leaves the bench; off, each costs nothing (`size`).

`BARK_BENCH_ONLY=1` at build time makes an image for the bench alone:
it takes images signed by the bench key as well as the project's
(Updates, below), writes the codes its screen shows for a pairing or a
removal to its log (Phone link, below), and is the one build that takes
`BARK_ON_BATTERY` (above), `BARK_DISCHARGE_BENCH`, `BARK_PERSON_BOOT` and
`BARK_NO_EXT_FLASH` (below), a bench loader
(Updates, below) and the console's `cut`. Without it none of these is there, so that no image
leaves the bench with them by mistake; any other value fails the
build. `scripts/bench.py` sets it, and the
released console is built with it.

`BARK_DISCHARGE_BENCH=1` at build time, in a bench build (Bench build,
below), makes a board that empties its cell in about a day, to learn the
curve's shape (Discharge log, below; roadmap D190). The build fails
without `BARK_BENCH_ONLY=1`, without `--features bench`, beside
`BARK_ON_BATTERY`, or for any other value. The node logs `bench build: DISCHARGE BENCH ..`
after its `node id=` line, and its screen says `DISCHARGE BENCH` in
place of the image's line and of the ID under the code, so that the
board is not taken for a node.

`BARK_PERSON_BOOT=1` at build time, in a bench-only node image, takes
every boot for one by power-on or the reset button, which bursts (Hangs
and faults, "The reset's cause", below). The bench starts its boards
by soft resets alone, the 1200-baud touch and the UF2's copy, which are
the node's own, and has no hand on the button or the power. The build
fails without `BARK_BENCH_ONLY=1`, with the console, or for any other
value; the node logs `bench build: boot taken for a person's
(BARK_PERSON_BOOT)` after its `stored` line.

`BARK_NO_FIX=1` at build time, in a bench build (Bench build, below),
keeps the board from having a fix: the receiver searches as the node
asks and logs each fix (`gps: fix at ..`), but hands the node none, so a
board on a desk where the receiver finds the sky stays with no place
(bench scenario `d276-no-place`) and takes no time from the GPS. The build fails without
`BARK_BENCH_ONLY=1`, without `--features bench`, or for any other value;
the node logs `bench build: no fix handed to the node (BARK_NO_FIX)`
after `bench build: commands on the serial port`.

`BARK_NO_EXT_FLASH=1` at build time, in a bench build (Bench build,
below), takes the external flash as absent at boot without asking it, so
that a board whose chip answers runs the node's path without it (Flash
layout, "Without the external flash", below; bench scenario
`d307-no-chip`). Only the firmware's look at boot changes: the loader,
which asks the chip only for a swap, is the same, and with no store the
node stages none. The build fails without `BARK_BENCH_ONLY=1`, without
`--features bench`, or for any other value; the node logs `bench build:
the external flash taken as absent (BARK_NO_EXT_FLASH)` after `bench
build: commands on the serial port`, and `ext flash: absent, as the
bench build asks` where a board logs what its chip answered.

`BARK_ADV_INTERVAL_MS=<ms>` at build time sets the phone link's
advertising interval, a multiple of 5 ms from 20 to 10 240, in place of
its 1 022.5 ms (`src/ble/`), to see on the bench whether how often
the node advertises changes how often a phone connects.

The core runs in the loop of `bark-driver` (`src/node.rs`), the same loop
its host tests run against a fake radio; `docs/firmware-adapter-2026-10-15.md`
describes it. A node's place can be set when it is built, from `BARK_LAT`
and `BARK_LON` in degrees:

```
BARK_LAT=50.4501 BARK_LON=30.5234 cargo build --release
```

`build.rs` converts them to the position's counts with the core's
conversion, so the image parses no numbers; one set without the other,
or a value that is not a number, fails the build. Without them the node
has no place until the phone sets a map point (roadmap D83). A built
place wins over the place the board stored (`src/store.rs`) at every
boot, and the board boots fixed there, whatever it stored: a board
rebuilt with another place stands at the new one, and boards built in a
line stay a line.

A built place is not a map point: the GPS runs with one as without, and
only a map point the phone sets keeps it at rest (spec "Position"; the
`boot:` line says `gps=` and `map_point=`). But a fix is taken only
within 3 km of a relay the node knows (spec "Position"), and a board
built with a place it does not stand at, beside others built the same,
knows only relays at that place: its every true fix is dropped
(`gps: fix … beyond every known relay; dropped`, once), and with them
their time. To bench the GPS, build without a place or
with the place the board stands at. Every protocol event (`Trace`, in
the bench build only, below), every message for the node, and
a message given back, with why and the time left to wait
(`given back ... why=busy retry_in_ms=`; `mailbox:` and `carry:` lines
for the node's own), and a notice of a phone's message
(`notice id=... kind=arrived tag=...` or `kind=not-there`) is a log line, and at
the first event 10 s or more after the last a `driver` line gives the
loop's counters (`sniffs` counts the starts of duty-cycled receive) and
its longest times and `stack_used`, the call stack's high-water mark;
on battery it ends in `battery_left_min=`, how long the node can go on
as it runs now, a relay until its low level and a sleepy node until the
cell is flat,
and `drain_relay=` and `drain_sleepy=`, the drains the core has learned
as a relay and as a sleepy node, in ten-thousandths of a percent of the
cell an hour, as each closed sample's `Drain` trace gives them (node.md
"The battery", How long the battery lasts).
Its application is the phone link over BLE (`src/ble/`;
spec "Phone link"), whose bench procedure in nRF Connect is in
`docs/phone-link-2026-11-05.md`, "On the bench"; since roadmap D135 the
link needs a pairing first, with the code the screen shows (Phone
link, below). Its GPS runs as the
core says, in its own task (`src/gps.rs`; `docs/gps-time-2026-11-05.md`;
node.md "A relay's GPS"). Once an accepted fix or the phone has given the time, the 10 s line ends
in `utc_s=`, `offset_min=` and its source.

## Verified and unverified

On the boards, four T-Echo 433 on one desk; each measurement, what was
expected and what was seen, is in the bench list of `docs/roadmap.md`,
Phase 2:

- The radio at bark's modulation: transmit, receive, channel activity
  detection and RSSI, and their timings on the lean driver
  (`docs/bench-2026-10-30.md`, `docs/lean-driver-2026-10-30.md`);
  capture of one frame over another and a still link's fading
  (`docs/bench-capture-2026-11-03.md`, `docs/bench-fading-2026-11-04.md`).
- USB logging, the bootloader from the serial port's 1200-baud touch,
  the external flash's ID and its bus at about 1 Mbit/s, and GPS fixes
  indoors at a window (`docs/gps-bench-2026-11-06.md`).
- The loader and the swap: images staged from the console swap in and
  confirm; one that panics is swapped back and its panic logged
  at the next boot; a reset at a random moment in each of 75 swaps, and
  at each of 19 chosen moments, always left one whole image running, the
  one expected (roadmap D143).
- Pairing and the phone link with the app, and an update from the phone
  across a lost link, under the loader of roadmap D148, the image then
  on the 32.768 kHz crystal (2026-11-07).
- An update over the mesh from one board to another, the gatherer once
  left unattended; version 11 of 471 544 bytes was whole an hour after
  it began and swapped in at a quiet moment (2026-11-09).
- The external flash takes a byte programmed again over a written one,
  keeping the AND of the two, as each record's bit of a slot's mark is:
  boards 3112 and c367 logged a mark read back right and none wrong,
  by a check each mark's program had until 2026-11-22 (Mailbox, below;
  logs of 2026-11-10 and 2026-11-13).
- On the bench since 2026-11-09, with what each is to show in the bench
  list: the neighbour status and its retries (roadmap D157, D158,
  D161), the code on the screen and the button (D160, D206),
  an image gathered over the mesh that hears no one (D159), and whole
  log lines.

Verified on the host:

- `cargo build --release` and `cargo clippy -- -D warnings` pass with
  each build, plain, the console (`-p bark-console`) and with `BARK_BENCH_ONLY=1`.
- The ELF's first loadable byte (the vector table) is at `0x06000`, the
  initial stack pointer is `0x20040000`. The bench-only node image is
  530 784 B of flash (`.vector_table`, `.text`, `.rodata` and `.data`)
  of the 929 792 B slot, and uses 196 120 B of RAM before the stack
  (`.data` and `.bss`), which leaves the stack 64 976 B (2026-11-11,
  `size -A`, `scripts/uf2.py --stack`). The relay,
  102 176 B, is in `.bss`: its static holds zero bytes, which the
  startup code writes, and `src/node.rs` sets it up in place. The
  stack's depth is in "Tasks and the stack", below.
- The driver loop, against a fake radio (`cargo test -p bark-driver` in
  the host workspace), duty-cycled receive included: it starts at the
  core's `Sniff`, starts again after each frame, ends at the sniff's end or
  at the core's next use of the radio, waits for a packet under way, and
  starts again after a packet that never ends (2026-10-20).
- The radio's command sequences, against a chip that records them
  (`bark-driver/src/sx1262.rs`, the same `cargo test`): what is sent once,
  what each operation sends, the whole configuration again after a reset,
  a sleep or an error, the oscillator's delay short after a CAD and probed
  after a sleep, the search for the delay at boot, the step up on a start
  error and the probe below as the die warms, and the self-check of the
  reading inside a CAD (2026-10-30, roadmap D88).
- The firmware's own decisions, functions of plain values in `logic/`
  (`bark-fw-logic`): what a phone
  link may ask of the attribute table, when the node takes another link,
  which link is a guest's, and what the links are doing for the reboot
  (`cargo test -p bark-fw-logic --target x86_64-unknown-linux-gnu`
  here, 2026-11-11).
- `scripts/uf2.py` produces UF2s that its own `--check` accepts: correct
  magic numbers, family `0xADA52840`, 256-byte payloads in ascending
  order inside `0x01000..0xEA000`; the loader's at `0x01000`, the rest
  of the old SoftDevice's pages erased, the firmware's at `0x06000`, the
  erased state page and record.
- The loader builds to 12 340 B at `0x01000` (2026-12-16), and
  `cargo clippy --release -- -D warnings` passes in `../bark-loader`.
- The swap, on a flash in RAM with the board's layout
  (`cargo test -p bark-image` in the host workspace): a staged image is
  swapped in and kept once confirmed, swapped back when it does not
  confirm, refused when a bit of it is lost or its record is missing; and
  with the power cut at every flash operation of a staging, a swap, a
  swap back and a confirmation, one image is always whole afterwards,
  the new one after a swap and the old one after a swap back (2026-10-25).
  Through the external flash's driver on a fake chip whose supply is cut
  at the start of every operation on the staged slot of a swap and of a
  swap back, or half way through its bytes, DO then read low or high,
  and back 64 bytes later in the same command, at the next boot or two
  boots later: no boot runs an image
  that is not whole or not the one it names, and the phase then ends
  with each image whole where it belongs; the same under the bench
  loader's dropped rail in 60 swaps and 60 swaps back (roadmap D308,
  2026-12-15).
- `scripts/image.py stage` sends an image whole, in order, through a
  fake console on a pseudo-terminal (2026-10-25).
- The stored state on two pages of flash in RAM
  (`cargo test -p bark-fw-logic`, `store`): with the power cut at every
  word written and every erase of 400 changes, 5 838 operations with six
  turns among them, a cut word half written or not at all and a cut page
  with its head left or not, the next boot reads back everything kept
  before the change the cut fell in, that change whole or not at all, and
  the changes written after that boot all hold at the boot after; a page
  of another layout is read as holding nothing (roadmap D241,
  2026-11-22).
- The phones' records (`cargo test -p bark-link`, `phones`): each entry
  kept whole or, cut at any word, not at all; the last of each kind
  holding; a pairing
  added, taken again by the same phone, refused on a full node and given
  the oldest home on a node nobody is paired with; a home joining the one
  its person's earlier phone left; a removal of what a record holds; eight
  records in two reads of Phones; a removal code taken once, within 30 s
  (2026-11-10, roadmap D168); `listed` moving at each write that changes
  what Phones lists and at no other (2026-11-11, roadmap D207).
- The ring for eight records (`cargo test -p bark-app-layer`,
  `mailbox`, `flash_ring`): a bit of the mark for each record, one
  person's reading and fetching clearing their own; each record's inbox by
  its tag; two people's fetch rounds taking turns; a record made anew
  claiming no older item; a slot written before the bits read as the
  first record's (2026-11-10).

Unverified, in the order they will fail if wrong:

- The bootloader writes a UF2 block of `0xFF` bytes as an erased page,
  so that a copy clears a swap asked for before it (Build and package).
- The loader's write protection: after the jump, an erase of its pages
  or the bootloader's by the firmware raises a bus fault (nRF52840
  Product Specification, ACL).
- The watchdog: started by the loader for a trial, it resets a firmware
  that never confirms, or hangs, after 600 s.
- The watchdog of a boot without a trial, and the fault handler: a
  board told `spin`, or `stall`, is reset by the watchdog within 600 s
  and its `boot:` line says `reset=watchdog`; told `fault`, it resets at once and logs `previous
  boot faulted: ...` (Hangs and faults, below; `bench/d253-hang.toml`).
  That a loader takes the firmware's running watchdog as its own, so
  that an update's swap starts without a wait.
- The reset's cause as the boot reads it (Hangs and faults, "The reset's
  cause"): `power-on` after the cell or USB comes, `pin` after the reset
  button, so that neither the board's bootloader nor the loader clears
  the register or resets the chip on the way; and `software` after a
  UF2's copy, a reboot into a new image and the loader's swap. Then that
  a relay booted by the button bursts, 13 `Burst` lines within a second,
  and one rebooted into a new image does not. Accepted: a press of the
  reset button that leaves the bootloader after a 1200-baud touch reads
  `pin+software` and does not burst.
- Whether a weak supply that browns out under a boot burst's 13
  heartbeats back to back boots, bursts and browns out again in a loop:
  a brown-out leaves no cause, as a power-on does, so each boot bursts.
- The board's bootloader's longest from a reset to the loader, taken
  at 1 s (`bark-image`, `boot::time`): a reset by `reboot` and by the
  watchdog, timed from the last log line to the loader's first, so that
  a time away taken at its longest is not shorter than true.
- That the board's bootloader, waiting for a UF2, feeds a running
  watchdog, as its source does, so that a board kept there stays there.
- That a clock the watchdog holds on the RC oscillator moves to the
  crystal when started on it, as it moves the other way at the
  bootloader's start, and that with a crystal that does not start the
  watchdog keeps counting and the clock goes back to the RC oscillator
  (Updates, "The clock under the watchdog"; roadmap D229).
- An image gathered over the mesh that hears no node resets itself
  585.9 s after its start, and the image back gives it up (roadmap D159;
  the revert in Updates, below); on the host only so far.
- Whether USB enumerates when the cable comes after a boot on battery,
  the 32 MHz crystal then asked of the MPSL (`src/main.rs`,
  `src/ble/`).
- That the controller's resolving list holds the eight records' phones,
  and that a phone whose record holds its bond, and that pairs again on a
  full node, is known by its address and taken (Phone link, below;
  roadmap D168).
- What a sleepy node's current pays for a paired phone's standing link.
- The second advertising set as built (Phone link, below): that the
  controller's own count of its memory, the boot line's
  `controller_memory=`, fits the 23 148 B its formulas give with no
  central link, that the data changes while the first set runs, and that
  the second stops as a phone connects. A trial build, which left the
  controller its default of one central link, counted 24 536 B and sent
  both sets
  (`docs/guest-signal-2026-12-19.md`).
- VBUS detection: `USBREGSTATUS.VBUSDETECT` reads the cable, and the
  POWER interrupt comes at each change with the USB driver's handler
  bound beside the node's, so that the core is told within an event's
  time and the node turns a relay on the cable at once.
- The green LED is active low; its pin, P1.01 (the board's label,
  2026-10-30), is confirmed by its blink on every board.
- The stored state: the NVMC, through the MPSL's flash timeslots, writes each record the core asks to keep into
  the next slot of the `STORE` page in use, and the next boot of a bench
  build logs `stored Some(..)`, and every node comes back on the same home channel
  (`src/store.rs`, roadmap D73). Not yet run on a board: the turn to the
  other page and the boot that chooses between them (roadmap D241).
- The external flash drops from standby to deep power-down, 12 µA to
  0.5 µA typical (`parts/src/ext_flash.rs`,
  `docs/external-flash-2026-11-06.md`); `scripts/measure.md` step 5 sees
  it or not.
- The chip's behaviour beyond what the datasheet says, beyond what
  `docs/bench-2026-10-30.md` saw: CRC-failed frames
  can be read back after the error, continuous receive keeps running after
  a header or CRC error, `GetRssiInst` answers during a CAD as the bench
  saw (the boot self-check guards it, Radio driver below), the
  configuration sent once holds across every operation but a sleep, and
  the oscillator restarted within a millisecond of a CAD's end needs far
  less than a cold start, which the board probes (roadmap D88, D193).
- Duty-cycled receive (`Radio::sniff`, below), in the order it would fail:
  the chip accepts SetRxDutyCycle(240, 14 952) and cycles; it catches a
  frame with the long preamble wherever it starts (`sniff::detects`);
  after the frame it raises RxDone and stops in standby, and the driver
  starts it again; a preamble without a header ends in a timeout or in the
  cycle, and either way the cycle goes on; a falling NSS edge wakes the
  chip from its sleep, and a second try after a BUSY timeout covers an
  edge lost as it goes to sleep; set for 927 symbols the receiver still
  takes the 12-symbol preamble in continuous receive. `scripts/measure.md`
  step 5 tests each.
- Transmit power: the chip's 10 dBm setting gives about 10 dBm at the
  antenna port, and the stock antenna has no gain over a dipole, so the
  console's 10 dBm cap meets the 10 mW ERP limit.
- Battery voltage reads correctly (P0.04, 2:1 divider; unreliable on USB).
- The GPS's hot start after standby (`src/gps.rs`,
  `docs/gps-time-2026-11-05.md`, "On the bench").
- The display (Display, below): BUSY falls after the reset, the software
  reset and the refresh, the picture comes out black on white the right
  way up (`ROTATION` in `bark-screen` turns it if not), and the
  controller's deep sleep keeps it on the glass.

## Toolchain

`rustup` fetches the stable Rust the firmware and the loader name, to its
last number, with the target and the library's source
(`rust-toolchain.toml`). Every build of the node and the console needs one
variable set, which lets that compiler make a panic a trap (Hangs and
faults, below); the commands in this document leave it out:

```
export RUSTC_BOOTSTRAP=1
```

The tests that run on the host (`cargo test -p bark-fw-logic`) are built
without it, as Cargo would otherwise build the library again for the host.

Python 3.9 or later for the scripts, with the standard library alone but
for signing an image, which takes the `cryptography` package
(`apt install python3-cryptography`; Updates, below). No probe, objcopy or
cargo-binutils is needed.

## Flash layout

The T-Echo ships with a UF2 bootloader and keeps it (roadmap D6). With
the SoftDevice it came with erased, it jumps to `0x01000`, the MBR's end
(roadmap D129, `docs/softdevice-2026-11-05.md`). There sits a loader of our own, `../bark-loader`,
which starts the firmware from the slot above it and can swap in a
staged image (Updates, below; roadmap D79). One table,
`bark-image/src/layout.rs`, gives every region; the build scripts of the
firmware (`parts/build.rs`) and of the loader write each one's `memory.x` from it, with a
symbol for each internal region, which `scripts/uf2.py` reads from the
ELF. Pages are 4 KiB, the erase unit (nRF52840 Product Specification,
NVMC).
The bootloader's drive writes a UF2 into `0x1000..0xEA000` and, after a
double tap, serves every byte of that range as `CURRENT.UF2`
(`docs/softdevice-2026-11-05.md`, "How the drive places a UF2"): anyone
holding the board can copy it off. So the secrets, the mailbox's state
and the stored state, lie in `0xEA000..0xF4000`, which no UF2 writes or
reads.

What is large and not secret, the staged image, the update's coded
pieces and the mailbox's ring, lies on the board's 2 MiB external flash
(`docs/external-flash-2026-11-06.md`), and what runs, boots or is secret
stays inside (roadmap D139, `docs/flash-plan-2026-11-06.md`, section 1).
Inside:

| Region | Start | Size | Why |
|---|---|---|---|
| MBR | `0x00000` | 4 KiB | the chip's first code; the bootloader's linker script |
| loader | `0x01000` | 16 KiB, 4 pages | where the bootloader jumps with no SoftDevice; 12.1 KiB as built, the fourth page room to grow, since the layout cannot move once boards are in the field; a UF2 with the loader erases what is left of the SoftDevice up to `0x26000` |
| loader state | `0x05000` | 4 KiB | the swap's request, progress and confirmation (embassy-boot's state page: 2 + 4 words a slot page, 910 of its 1024); a UF2 writes it erased |
| firmware, running | `0x06000` | 908 KiB, 227 pages | the CPU runs from internal flash; everything up to the record |
| staged image's record | `0xE9000` | 4 KiB | its header, the loader's word that it matched it, and the header of the image that ran when it was staged, which a swap back finds again (`bark_image::record`); inside, since it holds the hash the firmware checked before it staged, and the last page the bootloader's drive writes, so every UF2 writes it: erased, or with `uf2.py --header` holding the header of the image the UF2 carries, checked |
| given up | `0xEA000` | 4 KiB | the versions of the images the node swapped back or that failed as they were staged from the mesh, 1 024, which it never gathers again (Updates, below); outside every UF2, so a copy over USB keeps them |
| spare | `0xEB000` | 28 KiB, 7 pages | unused, outside every UF2: for secrets to come; its pages hold what earlier layouts left, so a use erases them first |
| stored state | `0xF2000` | 8 KiB, 2 pages | the node's stored state (`src/store.rs`, roadmap D73, D241): the core's, the phone's UTC offset and the phones' records, their bonds' keys and mailbox keys among them; two pages that take turns, so a power cut leaves one whole; the first was the spare's last before D241; secret, so above `0xEA000` |
| bootloader | `0xF4000` | 38 KiB | the bootloader's linker script |
| bootloader config | `0xFD800` | 2 KiB | |
| MBR parameters | `0xFE000` | 4 KiB | |
| bootloader settings | `0xFF000` | 4 KiB | |

On the external flash, in sectors of 4 KiB:

| Region | Start | Size | Why |
|---|---|---|---|
| firmware, staged | `0x000000` | 912 KiB, 228 sectors | one sector larger than the running slot, which embassy-boot's swap needs; after a swap it holds the previous image |
| coded pieces | `0x0E4000` | 756 KiB, 189 sectors | a head of what has been gathered and a lane of four sectors, 64 pieces of 256 bytes, for each of an image's blocks but its table, 47 at most, for the update over the mesh (`bark-image` `pieces.rs`, roadmap D151); the table waits in RAM until it proves the image |
| spare | `0x1A1000` | 16 KiB, 4 sectors | unused, a lane's room, so that the mailbox and the regions after it stay where nodes have written them |
| mailbox ring | `0x1A5000` | 256 KiB, 64 sectors | 1024 items, 44 days at 23 a day (`docs/app-layer-2026-11-05.md`, section 5; Mailbox, below); sealed to the phone, so not secret |
| carried | `0x1E5000` | 44 KiB, 11 sectors | what the node still holds when it reboots into an image gathered over the mesh, 168 messages at most, the core's 167 and the application's own, a page each, put back where it was after the reboot (Updates, below; roadmap D201) |
| discharge log | `0x1F0000` | 32 KiB, 8 sectors | a bench build's samples of the battery, 2048 at most, a sample an hour on battery (Discharge log, below) |
| tables | `0x1F8000` | 32 KiB, 8 sectors | the neighbour table and message records the node keeps across a reboot into an image gathered over the mesh, 25 248 bytes at most, given back to the core after it, aged by the swap's length, then erased (Updates, below; roadmap D180) |

**Without the external flash.** A chip that does not answer its ID at
boot, asked three times as the loader asks it (Updates, below), is not
used until the next boot, which logs `ext flash: absent`. The node runs
on: it relays, sends and pairs as any node, and refuses honestly what
needs the chip.

| What | Without the chip |
|---|---|
| an image over the mesh | none taken, `no store this boot` (Updates, below) |
| an image from a phone | a begin refused, 7, flash (spec "Updates from the phone") |
| the mailbox | none: no phone makes the node its home, a write of one answered 0x80, not ready. The core is told that the application takes no messages (`docs/core-interface.md`, the inbox), so it refuses every DATA whose `dst_id` is the node's, and a phone's message to the node itself comes back no way (spec "Receiving DATA", An application that takes no messages). A message for the node is offered to it again about once a ban by its holder, or by a relay that has no other candidate, until it is dropped there as any message may be, at its owner after the delivery TTL or at the wrong-hop cap |
| carried and tables | at a reboot what the core holds and its tables are lost, each message logged by its ID |
| the discharge log | no samples kept |
| the phone | told by Node's `faults`, bit 0 (spec "Phone link", The service), which a mailbox that stopped at an item not written sets too |

A bench build with `BARK_NO_EXT_FLASH=1` (above) runs this path on a
board whose chip answers.

RAM, 256 KiB: `0x20000000..0x20000008` is left to the MBR;
`0x20000008..0x200003C0` is spare but for a mark of the console's,
`0x200003C0..0x200003D8` holds the words kept across a reset, and
`0x200003D8..0x20000400` a fault's record (Hangs and faults, below), below the RAM of the loader and the bootloader; the
firmware and the loader each use the rest.

## Build and package

From `bark-fw/`, the firmware alone, for a board that already has the
loader:

```
cargo build --release && scripts/uf2.py target/thumbv7em-none-eabihf/release/bark-fw target/bark-fw.uf2
```

The loader and the firmware in one UF2, for a board without the loader
(every board at bring-up) or to replace the loader:

```
(cd ../bark-loader && cargo build --release)
cargo build --release && scripts/uf2.py --loader ../bark-loader/target/thumbv7em-none-eabihf/release/bark-loader target/thumbv7em-none-eabihf/release/bark-fw target/bark.uf2
```

Both also write the loader state page and the record as erased, so a copy
always boots the copied firmware, even over a swap asked for and not yet
made. The firmware alone on a board without the loader does not start:
the bootloader jumps to `0x01000`, which then holds an old loader, the SoftDevice or nothing. `scripts/uf2.py
--check target/bark.uf2` validates a UF2 and prints its block count and
address ranges.

The release profile optimises for size, `opt-level = "z"`, with fat LTO
and one codegen unit, which keeps the bench-only node image under three
fifths of its slot (Verified and unverified, above;
`docs/flash-2026-11-06.md` measures the options). The core's slowest
step shows on the board as `longest_handle_us` in the 10 s line.

`scripts/image.py size` prints the image's flash, the blocks the update
over the mesh sends it in, the table's among them, and its static RAM,
and fails past a budget of 40 blocks, under the 48 the update carries
(`BUDGET_BLOCKS` in the script says why and what to do when it is
reached); CI runs it on the release build. On 2026-12-19 the node image
is 532 732 B of flash, 35 blocks, with 219 448 B of static RAM, which
leaves the stack 41 672 B. The guests' bits and their second
advertising set (roadmap D318) added 23 084 B of flash, 19 564 B of it
the multirole controller library's, and 2 144 B of static RAM: a second
set's controller memory, the bits, and each link slot's advertising
state (`llvm-nm`).

The same line counts what the radio heard since boot: `frames` passed
their CRC, and `failed` began and gave no frame, split into
`failed_header` (the header's CRC failed), `failed_crc` (the header
passed, the payload's CRC failed) and `failed_timeout`. On a desk, most
failures are neighbours' packets on the channels next to the one
listened to (`docs/crc-failures-2026-11-10.md`).

The image carries no absolute path. Source paths can end up in it, and
would make its size depend on the checkout's: a build from a path
18 characters longer once took 168 B more flash. So Cargo runs rustc
through `scripts/rustc-remap.sh` (`build.rustc-wrapper` in
`.cargo/config.toml`, the loader's too), which cuts each path to the
crate's directory and the file in it: `bark-proto/src/wire.rs` for the
checkout, `aes-0.8.4/src/soft/fixslice32.rs` for Cargo's registry,
`core/src/slice/index.rs` for the standard library, and `src/main.rs`
for the firmware's own. The compiler still orders the code by the
checkout's path, so two checkouts give images some tens of bytes apart,
and a release is built again only at the release's path (Hangs and
faults, below).
The build commands above need nothing more, here and in the workflows. A wrapper changed after a
build does not rebuild by itself: `cargo clean` first.

## Flash

1. Connect the T-Echo over USB-C. A USB-C-to-USB-C cable may not power it;
   use a USB-A-to-C cable if nothing happens.
2. Double-tap the top-left button, within about half a second (the
   bootloader waits 500 ms after a pin reset for the second one). The
   bootloader stays resident and a USB drive named `TECHOBOOT` appears. `INFO_UF2.TXT` on it reports the
   bootloader and SoftDevice versions: bootloader 0.6.1, and
   `SoftDevice: not found` once the board has had the loader at `0x01000`
   (S140 6.1.1 before that).
   A board running this firmware takes the same step from the serial
   port, without the button: `stty -F /dev/ttyACM0 1200` (its port by
   ID is `/dev/serial/by-id/*bark*`) resets it into the bootloader with
   its drive (`parts/src/touch.rs`). Any other rate, the log's included, does
   nothing.
3. Copy the UF2 to it:
   ```
   cp target/bark.uf2 /media/$USER/TECHOBOOT/   # or /run/media/$USER/TECHOBOOT
   ```
   The drive disconnects when the copy completes and the board restarts into
   the application. (Some file managers report an error on that disconnect;
   it is harmless.)
4. Expected: the green LED blinks, 500 ms on and 500 ms off. A serial port
   appears on the host, and once it is opened the log shows a banner
   with the image, its version and the board's node ID (`id=`), then
   `radio up in N us`, then `node id=... at ... usb=true`, and 10 s
   after the start the `boot:` line with `protection=` (Read-out
   protection, below); a console build logs its `protection=` line after
   the banner, then `console ready: id=...`.

If the LED does not blink, double-tap reset again: the bootloader is intact
and will accept another image.

A board of the layout before 2026-11-06, with its loader at `0x26000` above
the SoftDevice, takes `bark.uf2`, the UF2 built with `--loader`, once:
enter its drive by a double tap or by the 1200-baud touch, which its
firmware has as well, and copy it. The copy puts the loader at `0x01000`
and erases the rest of the SoftDevice, and from then on the bootloader
starts the loader there and reports `SoftDevice: not found`. `bark-fw.uf2`
alone is not for such a board: it leaves the SoftDevice's magic number
in place, so the bootloader still jumps to `0x26000`, where the new
firmware's bytes now lie, and the board does not start; a double tap
and `bark.uf2` put it right.

A board with the loader of the layout before roadmap D139, whose staged
image lay inside, takes `bark.uf2` once too: an old loader with a new
firmware would swap the wrong regions. The mailbox's state, key
included, stays where it was; its ring starts empty on the external
flash, and the items of the old one, inside, are gone.

## Read-out protection

A probe on the SWD pads reads the whole internal flash, keys and all,
unless the chip's access port protection is on
(`docs/approtect-2026-11-06.md` has the facts and their sources). The
firmware leaves it as it finds it, in every build: it writes neither
UICR.APPROTECT nor the `APPROTECT` registers, and it starts the HAL with
`Debug::NotConfigured`, as the HAL's default would open the port on build
code F (roadmap D226). The protection would not keep the keys from
someone holding the board in any case: they can copy an image of their
own to the board's drive, and it runs with every key in reach.

So a board is as its factory and its earlier images made it. From the
factory, a chip of build code D or earlier is open, and one of build code
F (revision 3) or later is closed after every reset, unless UICR.APPROTECT
holds `HwDisabled` and something that runs before the firmware writes
`SwDisable` to `APPROTECT.DISABLE`.

The images from 2026-11-06 to 2026-11-16 set it (roadmap D138, now
withdrawn). One built without `BARK_OPEN=1`, that build's name for
bench-only, wrote UICR.APPROTECT `Enabled`: a flash write only clears
bits, so a board one of them ran on stays closed under any image, and only
a probe's erase of the whole chip opens it, which also erases the board's
bootloader and every key (`docs/approtect-2026-11-06.md`,
"Recovery: a closed board back to open").
Such a board takes UF2s as before, since the board's bootloader runs on
the chip and writes its flash through the NVMC, which the protection does
not touch; it loses only the pads, which the bench has no probe for. One
built with `BARK_OPEN=1` wrote `HwDisabled` on build code F, which opens
nothing by itself now.

The `boot:` line, and a console build's line after the banner, say
`protection=on` or `off`, the build code and what UICR.APPROTECT holds.
On build code F, `off` means UICR holds `HwDisabled` and `APPROTECT.DISABLE`
reads `SwDisable` with `APPROTECT.FORCEPROTECT` unset (`parts/src/protect.rs`).

## Updates

A new image is staged on the external flash by the running firmware,
swapped in by the loader at the next boot, and kept only if it confirms
itself (roadmap D79, D139, `docs/mesh-update-2026-10-25.md`). The firmware's side is
`parts/src/update.rs`, and the node's own `src/update.rs`; both sides of the swap are in `bark-image/src/boot.rs`,
where the host tests run them.

**The image.** A 256-byte header, laid out in spec "Updates over the mesh",
The image, then the bytes of the firmware's slot as `scripts/uf2.py` lays
them.

Two slots, one to sign with and one to bring in the next key, since a
third does not fit beside 80 signed bytes; a firmware holds up to three
keys, the project's two and in a bench-only build the bench key.

The firmware's version is `BARK_IMAGE_VERSION` at build time,
kept under its own symbol, from which `scripts/image.py`
writes the header's; an image is staged only above the running one's
version. Without the variable the version is 0: a bench build, flashed
by UF2, which any staged image replaces and which can itself never be
staged over another, since `scripts/image.py` packs only a version
above 0. The hash is computed with the `sha2` crate (0.10.9), the
firmware's over what it wrote to flash, the loader's again before the
swap. The table hash is checked as the hash is, at the commit, so that a
node never runs an image whose blocks every node gathering it would
refuse.

**Signatures.** The running firmware stages an image only if one of
the header's signatures verifies under one of the up to three public
keys it was built with, the one its byte names (roadmap D144;
`bark-image/src/sign.rs`, checked with the `ed25519-compact` crate,
2.6.0). The loader checks none (D79): no key sits in the one part
that is never updated. A signature covers bytes 0–79, the hashes
standing for the image: the firmware hashes the staged bytes anyway, so
it checks a signature over 80 bytes, not the whole image, and checks
it as the staging starts, before a byte of the image has come; the
hashes once the last byte has. A header is refused with the reason:
`Signature(Unsigned)`, `Signature(UnknownKey)` when no signature is by a
key the firmware holds, or `Signature(Bad)`.

The version and the signature together stop a captured image from
being staged again: it is signed, but at or below the running version.
A bench build, version 0, takes any signed version.

**The loader**, at every boot:

1. With no swap asked for, and none swapped back whose image has not
   started, it changes nothing, and leaves the external flash unpowered.
2. Otherwise it starts the clock and the watchdog (step 6), and reads
   the count of its own passes since an image last ran, which it keeps
   in RAM (`bark_image::kept`). It goes on only at the first pass and
   after 1, 2, 4, ..., 128 passes, then after every 128; at the others
   it counts the pass, touches no flash, leaves the rail down and sleeps
   until the watchdog resets it within its 600 s. So a flash that keeps
   failing is tried after waits that double, up to 21.3 h, each try
   erasing at most one page of the slot and one sector of the external
   flash: some 420 tries a year (`bark_image::kept::acts`). A double
   press of the reset button still reaches the board's bootloader.
   Then it raises the switched rail, waits 10 ms for it
   and 70 µs for the chip (tVSL), and reads the chip's ID
   (`bark-image/src/ext_flash.rs`), three times at most, 12 ms apart: a
   chip whose supply stayed up through a reset may be finishing an erase,
   up to 12 ms (ZD25WQ16B datasheet, Table 4-3, tSE), during which it
   gives no ID, and the third try keeps one misread on the bus, which has
   no check, from passing for a dead chip (`ext_flash::TRIES`). A chip
   that does not answer `BA 60 15` swaps nothing, and the image the
   internal flash holds whole boots: the running one, the swap cancelled,
   while the copy has not yet reached the running slot, its record's
   magic cleared if the loader had checked it; the new one, again on
   trial, once the swap is whole and before the swap back has reached
   the slot, which waits for a boot that finds the chip. A swap stopped
   between, whose slot holds part of each image, waits for a boot that
   finds the chip, resetting until then: there is no image to run
   (`bark_image::boot`, `without_chip`). A chip that answers its ID and
   then fails, in the check or in a copy, is taken the same way from
   there.
3. It checks the staged slot's first `length` bytes against the record's
   SHA-256. If they differ, if the record holds no header, or if the
   chip fails the reads, it cancels the swap and the running firmware
   boots, and learns of the refusal from the loader's count (step 2):
   it logs `update: the loader refused the staged image: its header or
   hash was wrong, or the external flash failed as it was checked` and
   clears the header's magic, keeping the running image's header beside
   it. A record a reset kept from the loader, with no count, logs
   `update: a reset kept the staged image from the loader` instead. A
   record checked whose header is now struck, as a refusal a power cut
   stopped leaves it, is refused as having no header, unless the swap
   has begun. If they
   match, it hashes the running slot against the header the record keeps
   for the running image, if one, and strikes out that header's magic if
   the slot does not hash to it, so that a swap back later checks against
   it only what it was (step 5); then it notes the check in the record,
   so that a swap a power cut stopped half way, whose slot no longer
   matches anything, goes on without the check.
4. It runs embassy-boot's `prepare_boot`, which swaps the slots, goes on
   with a swap that was stopped, or swaps them back if the new image did
   not mark itself booted. It copies a page at a time into a page or
   sector whose content is held in another, and writes a progress word in
   the state page once each copy is whole, so a power cut anywhere is
   taken up from the copy it stopped (embassy-boot's documentation of
   `prepare_boot`, "SWAPPING" and "REVERTING", read at version 0.7.0).
   A copy is whole only as the external flash's driver says: it asks
   the chip its ID after each read and erase and reads back each write,
   so that a chip gone silent, whose silence reads as zeros, fails the
   copy before its progress word, and the loader resets and goes on from
   that copy at its next try (roadmap D308). A chip that fails before
   the swap's first copy is marked done cancels the swap, its header
   struck, and the running firmware logs `update: the loader refused the
   staged image: flash failed before the swap`.
   The previous image ends on the external flash, ready for the swap
   back. Each of the 227 pages costs an internal erase of 85 ms and 1024
   word writes of 41 µs (nRF52840 Product Specification, NVMC), an
   external erase of 10 ms and 16 page programs of 1.3 ms (ZD25WQ16B
   datasheet, Table 4-3), and 12 KiB over the external flash's bus, a
   page each way and the page written to it read back, 98 ms at the
   1 Mbit/s measured (roadmap, Phase 2, "The external flash's bus"):
   255.7 ms a page, 58.0 s, and the hash reads the image
   over the bus, 7.4 s for one that fills the slot; a swap back as long
   without the hashes (`bark_image::boot::time`). A node image of
   599 888 B took 65.1 s from the reboot to the port back on a board,
   2026-12-16, its hashes (step 5) and the boot with it, where the
   figures give 69.4 s for the swap alone
   (`docs/chip-silent-2026-12-15.md`, On the boards). Then the rail
   falls again.
5. Before it starts an image a swap or a swap back put in place, it
   hashes the running slot's first `length` bytes against the header
   the record holds for it: the staged one after a swap, the one kept
   for the image that ran before it after a swap back. A read can come
   back wrong from a chip that answers, which no check of the driver's
   sees (`docs/chip-silent-2026-12-15.md`). A new image that does not match
   is never started: the loader swaps the previous image back at once,
   as the next boot would, and that image logs `update: the new image
   did not confirm itself, or the swap did not copy it whole` and gives
   the version up, as for an image that failed its trial. An image back
   that does not match is never started either: the slot hashed to the
   header before the swap (step 3), so the swap back copied it wrongly,
   or the hash misread it. The loader resets and hashes it again at its
   next try, so that a misread passes; an image back truly copied
   wrongly has no copy left whole, as the swap back overwrites each page
   of it on the external flash a step after copying it in, and leaves
   the node to a person, who loads an image through the board's
   bootloader. A slot that holds the new image whole after a swap back,
   as when a cut in its marking as booted made embassy-boot swap back
   without copying, is marked booted, kept. With no header kept for the image
   back, as after a board flashed without one, there is nothing to check
   it against, and it starts unless the slot holds the new image whole. A swap
   made whole by a boot that ended before its check, found by a boot
   without the chip, starts again on trial only if it matches. The hash
   runs from the internal flash with the instruction cache off: at most
   168 µs a 64-byte block, 1.6 s for an image of 600 000 bytes, 2.4 s
   for one that fills the slot, worked out from the instructions it runs
   and not timed alone on a board (`bark_image::boot::time::hash_us`);
   an install pays it three times: for the staged image and the running
   one in step 3, and the new one here.
6. On the boots of step 2 it first starts the 32.768 kHz clock as the firmware
   does, on the crystal if it starts within 1 s (`bark_image::lfclk`),
   since the watchdog holds the clock running until a reset (roadmap
   D148, D229; "The clock under the watchdog", below); then the watchdog, with a period of
   600 s, `bark_image::TRIAL_SECONDS` (Product Specification, WDT: the
   timeout is (CRV + 1) / 32 768 s), counting while the CPU sleeps, and
   feeds it at every flash operation of the swap. A watchdog already
   running, as one from the firmware through a soft reset, it takes as
   its own if its settings are, else waits for it to run out.
7. It write-protects `0x00000..0x05000` (the MBR and itself) and `0xF4000..0x100000` (the bootloader, its settings and the
   MBR's parameters) through two ACL regions, until the next reset
   (Product Specification, ACL).
8. It counts the pass if it refused the staged image, started the new
   one again with no chip to swap back with, or kept the new image
   after a swap back: each spent hashes or copies the firmware cannot
   see. It feeds the watchdog if it runs, so that a trial gets its whole
   600 s even after a pass that wrote no flash, and jumps to the
   firmware at `0x06000`. A panic or a fault in the loader resets,
   counted, as an error of a swap does.

**The firmware** at its start, once its core is set up and its radio is
up (`update::started`, `bark_image::boot::start`), reads in the record
how the image came (spec "Updates over the mesh", the install; roadmap
D159). An image a person staged, from the phone or over USB, confirms
itself at once. An image gathered over the mesh, whose record has the
word `FROM_MESH` after the bench loader's, logs `update: version N on
trial: it confirms once it hears a node, within 585 s`, and confirms
only at the core's `AppEvent::Heard`, the first frame from another node
that decodes, through the MPSL's flash timeslots (`update::trial`),
logging `update: version N confirmed, a node heard at S s`, S
seconds after its start; with none 585.9 s after its start
(`bark_proto::update::heard_within`) it logs `heard no node within 585
s` and resets itself. From the confirmation on it feeds the watchdog
twice a period, since a started watchdog cannot be stopped before a
reset (Product Specification, WDT); not before, so the loader's 600 s
still ends a trial. An image that hangs before then is reset by the
watchdog; one that panics or
faults resets itself through its fault handler (Hangs and faults, below), and the
watchdog runs on through that soft reset (Product Specification, POWER,
reset behaviour); either way the loader swaps the previous image back,
which logs `update: the new image did not confirm itself` and, before
it confirms itself, gives the failed image up: it writes its version, from
the header the swap back left in the record, into the given-up page and
logs `update: version N given up: never gathered again`
(`bark_image::given_up`). The mesh then never gathers an image of that
version, and so never serves it; a later release has a higher one.

**The clock under the watchdog.** The watchdog runs from the trial on,
or from the first boot that starts its own (Hangs and faults, below),
through every soft reset, until a reset of another kind: a power cut, the
reset button or the watchdog's own (Product Specification, POWER, reset
behaviour). While it runs, the 32.768 kHz clock cannot be stopped. The
board's bootloader, which runs before every boot, starts the clock on the
RC oscillator; on a held clock that moves it there, and on every board
that had had a trial it stayed there until a power cut (roadmap D229).
So the firmware's probe moves a held clock back to the crystal the same
way, and falls back to the RC oscillator if the crystal does not start
within 1 s. The first report's `boot:` line says where the clock runs
and how it got there:

| Field | Meaning |
|---|---|
| `lfclk=crystal in N ms` | no watchdog runs; the crystal started |
| `lfclk=crystal in N ms held=rc` | the watchdog runs; the clock was moved to the crystal from the RC oscillator the watchdog held |
| `lfclk=crystal held=crystal` | the watchdog runs and the clock was already on the crystal: the boot of a trial, the loader having started it |
| `lfclk=rc` | no watchdog runs, and the crystal did not start: the RC oscillator, calibrated |
| `lfclk=rc held=...` | the watchdog runs, and the crystal did not start |

The crystal
starts in 39 to 110 ms on the four bench boards; a move logged at 0 ms
would mean the start event did not wait for the crystal, and the clock
check of a long run (`docs/bench-suite-2026-11-13.md`) tells which
oscillator runs.

Each update erases each page of the running slot once, twice if it is
swapped back, and the state page twice: the internal flash's 10 000
erase cycles (Product Specification, NVMC) last 5 000 updates. Each
sector of the staged slot is erased twice, in staging and in the swap,
three times with a swap back: the external flash's 100 000 (datasheet,
"Features") last 33 000.

**Staging** takes three paths, the same steps on each
(`bark_image::boot::Stager`): the phone link and the mesh, in the node
build, and the serial port, in a console build. Each begins with the
checks of `update::stage`, the version and the header's signature
against the keys the image holds, commits through `update::commit`,
which checks that every byte came, the battery (below), the hash,
then records the header and asks for the swap, and reboots through
`update::reboot`, so that a check added there applies to all. The
record's page is erased only once every check has passed, and the
running image's header, the one of its version, is written back beside
the new one before it; a staging refused or left changes nothing there.
A power cut between that erase and the write, some 90 ms, leaves the
node serving no image until it records another. `scripts/image.py pack` makes the image
either takes and `scripts/image.py sign` signs it; a release carries it,
signed, as `bark-fw-<F>.img`, and writes its header into the record of
both its UF2s (`uf2.py --header`, Over the mesh, below), so that a node
flashed with a release holds it and serves it. F is the release's
number N when the firmware changed since the previous release, and the
previous release's F, its files carried on unchanged, when it did not
(`DEVELOPING.md`, "Releases"), so nodes gather a new image only for a new
firmware.

From the phone (spec "Phone link", Updates from the phone; roadmap
D145): the app writes the header to Update, the image to Image in pieces
of 240 bytes without a response, reads Update after every seven and goes
on from the bytes the node holds, then commits and reboots (`bark-app/README.md`,
"Updating a node"). The node stages through the MPSL's flash timeslots
for the record and the state page, as the store writes, and through the
external flash's driver with the executor free while the chip erases or
programs, as the mailbox writes; the commit's hash reads 16 bytes at a
time and lets the executor run between, about 6 s for the whole image
(Work beside the radio, below).
What is begun stays across connections while a paired phone is linked
and for the delivery TTL, 600 s, after the last one's link ended; then
the task `abandoned` in `src/ble/` drops it, so that the slot is the
mesh's again, and Update reads idle (`bark_fw_logic::abandoned`; spec
"Updates from the phone"). A committed image stays until the node
resets. The log has a line for each change, none for a piece:

```
update: receiving version=8 length=394112 from the phone
update: link closed with 120960 bytes of version 8 held
update: version 8 dropped with 120960 of 394112 bytes held: no paired phone linked for 600 s
update: staged version=8, all 394112 bytes held; commit next
update: committed version=8 length=394112; swapped in at the next boot
update: reboot into version 8 asked by the phone
update: closing for the reboot: ACKs only
ble: disconnected 0x16
reboot
```

The reboot then goes as one into an image gathered over the mesh from
its close: what the node holds and its tables are kept (Updates over
the mesh, below). The node takes no link from the answer to the reset.
A reboot with no image committed goes the same way into the image the
node runs, on any power. If the battery falls to the low level after
the answer to a reboot into a swap, the node drops it, `update: the
phone's reboot dropped: battery low`, and opens again; Update reads refused, battery.

and a refusal as `update: begin refused=Version { running: 8, staged: 8 }`,
`update: begin refused=Signature(Unsigned)`,
`update: commit refused=BatteryLow usb=false battery_mv=3702`, or the
like.

From a console build, over its serial port: `stage <header hex>`,
`chunk <offset> <hex>` for up to 256 bytes at a time, in order,
`commit` and `reboot`. `scripts/image.py` packs, signs and sends it;
a bench-only build holds the bench key as well, below:

```
BARK_BENCH_ONLY=1 BARK_IMAGE_VERSION=2 cargo build --release -p bark-console
scripts/image.py pack target/thumbv7em-none-eabihf/release/bark-console target/v2.img
scripts/image.py sign target/v2.img keys/bench.pem --key-id 255
BARK_BENCH_ONLY=1 BARK_IMAGE_VERSION=1 cargo build --release -p bark-console
scripts/uf2.py --loader ../bark-loader/target/thumbv7em-none-eabihf/release/bark-loader target/thumbv7em-none-eabihf/release/bark-console target/bark.uf2
# copy target/bark.uf2 to the board, then:
scripts/image.py stage target/v2.img /dev/ttyACM0 --reboot
```

The log then shows `image version 2` and `update: version 2 confirmed`.
`scripts/image.py check target/v2.img ELF` says whether the firmware
built as ELF would stage the image, and `stage --running ELF` asks it
first; `scripts/uf2.py` prints the keys a firmware holds.
`BARK_UPDATE_BENCH` at build time makes the images that must be swapped
back: `unconfirmed` runs and never confirms, `panic` panics where it
would confirm, `hang` spins there with everything else stopped; and
`erase-loader` tries to erase the loader's first page, which the write
protection must stop with a bus fault (should it get through, the board's
bootloader finds nothing to start and waits for a UF2, so the test costs
at most a copy). `deaf` drops every frame it receives on the boot that
swapped it in, and on no other: gathered over the mesh it hears no node
and resets itself 585.9 s after its start, to be swapped back and given
up; staged from the phone it confirms and stays deaf until a reset, for
the app's warning; flashed by UF2 it hears, so a board holds and serves
it. Every image logs the two protected regions as the ACL
reads them back, `update: acl 0 start=0x0 len=0x5000 write=Disable`
and `update: acl 1 start=0xf4000 len=0xc000 write=Disable`.

On battery at or below the low level of spec "Sleepy nodes" a commit,
and a reboot with a swap asked for, are refused
(node.md "Implementation notes"): the console says `commit refused=BatteryLow battery_mv=...
low_mv=3504`, and over its USB cable it is never on battery; the phone
link answers refused, battery, and the node keeps the image staged, to
commit once it is on USB or charged. The node reads its battery as the
core does, calibrated; the console, without a core, uncalibrated.

**Over the mesh** (spec "Updates over the mesh"; roadmap D151, D153):
`src/update/mesh.rs`, a task of its own, which starts once the image has
confirmed itself.

- *What it holds.* The record keeps the header of the image swapped in,
  and beside it the header of the image that ran when that one was
  staged; the node takes the one of its own version, the first after a
  swap, the second after a swap back. If there is one, a signature in it verifies
  under a key the node holds and the active slot hashes to it, the node
  holds the image: it makes block 0, the table, from the header's signed
  bytes, the signature of the first such key and the slot, tells the core
  (`Holds`), naming the image with that key, and serves its pieces, block
  1 with the header carrying that one signature (spec "Updates over the
  mesh"). A UF2 made without `scripts/uf2.py --header` (below) leaves no
  header, nor does a swap back onto such an image, so such a node serves
  nothing until it takes an image over the mesh or the phone; nor does
  one whose header no key it holds verifies, `update: the running image's
  header unproven (...)`, but in the bench build, which serves
  it as a forger would (Bench build, below).
- *What it seeks.* When the core offers a neighbour's image, the node's
  policy takes it if the version is above its own, the key the heartbeat
  names is one it holds, and the version is not among those it gave up
  (`bark_image::policy::takes`): `update: offered version=N blocks=B
  key=K: taken`. It is asked in the radio's task, after the step that
  heard the offer: the page of versions given up is read in 256-byte
  parts of the memory-mapped flash, some 80 µs for a full page. The core may then seek the image's table, block 0,
  `update: seeking version=N blocks=B key=K`, and the node keeps the
  table's pieces in RAM, three at most, until another image is sought.
  Once they are in it decodes them, 16 bytes of each piece between two
  awaits, and checks the proof, `pieces::check_proof`: the signed bytes
  are of the version sought, above its own, their length gives the
  blocks offered, the signature verifies under the key the image is
  named with, which it holds, the entries hash to the header's table
  hash, and the padding is zero. It tells the core at once, `update:
  table of version N proven`, or `update: table of version N not proven
  (...); its seek ends`: the table is dropped with its pieces, and the
  next seek of the image starts from none. A seek uses no flash and
  checks one signature at most, so an image nobody can prove costs the
  node a seek and a signature's check a seek.
- *What it gathers.* When the core asks to gather an image whose table
  proved, the store on the external flash (`bark_image::pieces`) begins
  it with that table, in place of any image it gathered, `update:
  gathering version=N blocks=B (Started)`, and tells the core at once
  the blocks it holds, block 0 among them; asked again for the image it
  gathers, it tells them again. Pieces that come while the store clears
  its regions are refused, as lost on the air; then the pieces of blocks
  1 on go into the store, a step at a time of at most 16 bytes
  over the bus, the executor free between and the chip's erases and
  programs waited out with a timer (Work beside the radio, below); block
  1's header is checked against the table's. The store begins no image
  while a gathered image is being staged or is staged, the phone's
  update holds the slot or a swap is asked for, `update: table of
  version N proven; not gathered now: ...`, and the core asks again at
  its next seek. A reset keeps what was gathered, the table among it,
  and the node goes on with it if it is still newer than the running
  image, not given up and its table proves it again, `update: going on
  gathering version=N blocks=B, its table proven again`, and tells the
  core before it takes any ask; else it is forgotten, `update: version N
  gathered before is not wanted (...); forgotten`. A seek is not kept.
- *What it serves.* A piece of the running image is coded from the
  slot's bytes, memory-mapped in the internal flash; one of a block it
  gathered and decoded, from the external flash, 16 bytes at a time. A
  piece not filled
  within 372.8 ms, the longest a check of the channel may be held
  (`docs/core-interface.md` §3 rule 8), is not sent: it would go on an
  older check than the core allows for. The task fills pieces between
  the store's steps, so one asked for while a whole image is checked and
  staged, about 6 s, is not sent. The 10 s line counts them,
  `unserved=`.
- *A piece built ahead.* A coded piece takes about 40 ms to build on the
  board, a data piece a few: longer than the 25 ms a sleepy node listens
  after a piece of its anchor's run, so coded pieces built only when
  asked for broke runs off after their first piece (2026-11-18). The
  core sends a block's pieces in the order of their index, so while a
  piece is on the air, about 138 ms, the task builds the next of the same
  block and keeps it (`bark_fw_logic::ahead`). It serves the piece kept
  only when the core asks for exactly that image, block and index, and
  the store has neither begun nor forgotten an image since it was built;
  any other ask drops it and the piece is built then, as before. A piece
  asked for while one is built ahead stops that build. Relays streaming
  to relays go the same way. The line `update: serving ... built=ahead`
  or `built=now` says which way a piece went, and the 10 s line on the
  node that gathers counts the pieces it took since boot, each new for a
  block it lacks, `pieces_taken=`.
- *The swap.* Once every block is decoded, the header's version and
  signature are checked as `update::stage` does, the slot is hashed
  against the header, the record written and the swap asked for
  (`Stager::written`, `update::commit`), on the one reading of the power
  that let the staging start. Until
  the power allows a swap the whole image waits as a gather does, `update:
  version N whole; waiting for the power a swap needs`, and the power is
  read again each minute. An image staged stays in the store until the
  reboot, and the core is told the node holds it (`Holds`), so that it
  serves it meanwhile; the boot into it forgets it as no longer newer.
  An image that fails its check as it is staged, its header, version,
  signature, hash or table wrong, or one that does not fit the slot, is
  given up: its version goes in the page of versions given up, `update:
  version N given up: never gathered again (Image)`, which the policy
  takes no more, and the core is told (`UpdateStore::Rejected`). The
  store reads back what it erases and programs in the staged slot and
  its head, so a write the chip lost there is a flash error as it
  happens, `update: the store's flash failed: NotWritten`, done again,
  ever further apart (below), until it reads back right, and never fails the image's hash
  (`docs/chip-silent-2026-12-15.md`). A
  staging that the flash or the node's state cut short is no verdict on
  the image: it stays whole in the store, `update: version N not staged
  (Flash); staged again in 60 s`, and the core is told nothing. Nor is a
  refusal by the loader, at the boot after the staging: the store
  resumes the image whole, keeps it, serves it and goes on as any node,
  but stages it again only 21.3 h later, `update: version N is not
  staged again for 76800 s, as the loader refused it`, the loader's own
  longest spacing of its tries (`bark_fw_logic::mesh::refused_wait_s`):
  a chip that fails every swap would otherwise bring a staging and a
  reboot every minute or so, three erases of the internal flash each,
  the state page's 10 000 cycles in days; spaced, 12 years. A store
  whose flash keeps failing is stepped again after a second, then
  twice as long after each failed step, up to the same 21.3 h, until a
  step comes to an outcome, `update: the store's flash failed: E (N more
  since the last line); stepped again in S s`: a sector that will not
  erase is erased some 430 times a year, not once a second
  (`bark_fw_logic::mesh::store_again_s`). Once
  staged, and while its power allows a swap, the node is about to reboot
  (spec "Updates over the mesh", the install; roadmap D286;
  `bark_node::install`). Its core takes no message from its application,
  `update: about to reboot: the node takes no message from its
  application`, and goes on as any node; Status's `installing` tells
  its phones the version, published before the links are looked at, so
  that its notification is waited for (`node.rs`; roadmap D182). It
  waits, counted once from then, for an exchange with a phone half done
  at most 30 s (`install::EXCHANGE_WAIT_MS`; `ble::doing`: a write not
  yet answered or its reply not yet sent, a notification not yet sent,
  a pairing). Then it closes, `update: closing for the reboot: ACKs
  only`: it sends nothing but its ACKs and the attempt under way, places nothing
  more in the mailbox, and reboots once the core has closed
  (`Node::closed`: no attempt of its own on the air or awaiting its ACK,
  and no ACK owed) and the mailbox's write under way is done and
  confirmed, at most 72 ms from the close (`install::WRITE_WAIT_MS`: one
  confirmed late would be placed twice), at most 498.5 ms in all; an exchange a phone begins
  meanwhile is cut by the reset. Power that stops allowing the swap
  opens it again, `update: no swap on this power; open`. What the core still holds then goes into the carried region of
  the external flash, `carry: id=... kept across the reboot` for each,
  and after the reboot, once the tables are back, into the core where it
  was, with its count, its parent and its age, `carry: N messages put
  back`; the application's own message, if the node held one, is offered
  again ahead of the phone's message and the mailbox's replies, `carry:
  id=... offered again`. The region then holds that message alone until
  the core takes it, `carry: id=... kept alone until the core takes it`,
  and is erased once it has, or at once with no such message, so that a later reset puts back that
  message at most (`src/carry.rs`, roadmap D201). Its neighbour table
  and its message records go last
  into the tables region, `tables: N neighbours, M records kept`, and at the first boot of the new image back to the
  core, aged by the time away, `tables: N of N neighbours and M of M
  records back, T ms away at most`, then the region is erased
  (`src/tables.rs`, roadmap D180). The tables' header also keeps each
  paired phone's tag and what it was given back and has not read
  (roadmap D293). The board has no driver for its real-time clock, so
  the time away is taken at its longest (`bark_image::boot::time`): the
  time from the taking to the reset, which the node leaves in RAM with a
  mark as it resets (`bark_fw_logic::kept`), else, `tables: no mark of
  the reset`, the watchdog's 600 s; the swap at the external flash's
  maxima for the image's length; and the board's bootloader; with the
  boot, which the clock measures. After a swap back the mark bounds
  nothing, as the loader may have swapped the new image in and back in
  one boot, its copy found wrong (Updates, the loader), and the node
  does not use it. Nor does anything bound it after the loader reset, as
  it does on a flash fault in a swap or a swap back, waited for the
  watchdog between its tries, or kept the new image after a swap back:
  each adds a bootloader, copies, waits or hashes, and the loader counts
  them in the same RAM, `boot: the loader passed N more times`. A boot by power-on or brown-out, which may have cut
  the swap, knows no time away: the tables are erased
  unused, `tables: kept, but the time away is not known`, and the
  messages come back aged by the delivery TTL. The core's clock counts
  from 1 200.9 s before the boot, the longest a kept entry counts for, so
  that every entry still alive has an instant on it (`src/clock.rs`).
  The duty bucket's level is kept in the same RAM across every reset
  that keeps it, written before each frame is sent, `radio: the duty
  bucket holds N ms, as kept`; a power-on or a brown-out starts it full. A phone that stays linked does not hold the reboot
  back: the node ends every link first, `ble: disconnected 0x16 slot N`
  for each, and waits for them to end, at most the longest supervision
  timeout, 32 s; the app looks for its node and connects again once it
  is back (`bark-app/README.md`, "Screens"), and says meanwhile that the
  node installs the version. The loader's
  trial follows as from
  the phone, but the image confirms itself only once it hears a node,
  and is swapped back and given up if it hears none within 585.9 s
  (The firmware, above). An offer of an image given up is logged
  `not taken, given up`.
- *With the phone's update.* The phone's image is staged into the slot
  the store writes its decoded blocks to, so a phone's begin whose header
  passes its checks gives up an image the node gathers and tells the
  core, `update: version N gathered no more: the staged slot is taken`
  (`UpdateStore::Dropped`); the version is not given up, and the node may
  seek it again. A begin refused costs the gather nothing, and leaves an
  image a phone staged before as it was.
  The slot is the phone's from that forget until its staging has begun
  or failed. A begin is refused, Busy, while a gathered image is being
  staged or is staged; the store begins no image over the mesh while the
  phone's is staged or committed. The console, which runs no store,
  erases the store's head before it stages an image over USB, so that
  the node finds no gather at its next boot.
- *Without a store.* A node with no external flash, or whose store's head
  cannot be read at boot, takes no image offered, `update: offered
  version=N: not taken, no store this boot`, so that it seeks none
  (Flash layout, "Without the external flash").
- *A staging cut short.* It is tried again after a minute, then after
  twice as long each time (`bark_fw_logic::mesh::staging_again_s`): each
  try hashes the image, and one cut short after the hash may have erased
  the record's page.

The 10 s line ends in `update=`: `idle`, `holds:8 serving:B:N` (the last
block served and its pieces so far), `gathering:8 blocks:K/B`,
`installing:8` or `staged:8`, then, while it keeps the table of an image
sought, `sought:9`, or `sought:9 proven` once the table proved it.

A bench of two boards: A holds version 8, B runs version 7, or 0, a UF2
bench build, which takes any. A holds an image only with its header in
the record, as a swap into it leaves it: from the phone, the console's
`stage`, or, without staging, `scripts/uf2.py --header`, which writes
the header of the packed, signed image into the record of the UF2 that
carries the same build, with the word that says the loader checked it,
and refuses an image of another version or hash. It combines with
`--loader`, and the release's UF2s are made this way:

```
BARK_BENCH_ONLY=1 BARK_IMAGE_VERSION=8 cargo build --release
scripts/image.py pack target/thumbv7em-none-eabihf/release/bark-fw target/v8.img
scripts/image.py sign target/v8.img keys/bench.pem --key-id 255
scripts/uf2.py --header target/v8.img target/thumbv7em-none-eabihf/release/bark-fw target/v8.uf2
```

A board given `v8.uf2` boots with no swap asked for and logs `update:
holds version=8`; a UF2 without `--header` leaves the record erased, and
the board serves nothing. Both hold the key image 8 is signed with: the project's, ids
1 and 2, or, in bench-only builds, the bench key, id 255 (roadmap D154). Image
8 of 471 064 bytes travels in 31 blocks, the last of 53 pieces:

```
A: update: holds version=8 blocks=31 key=255 hash=[..]
B: update: offered version=8 blocks=31 key=255: taken
B: update: seeking version=8 blocks=31 key=255
A: update: serving block=0 piece=113 (1 of this block) built=now
B: update: table of version 8 proven
B: update: gathering version=8 blocks=31 (Started)
B: update: block 1 of version 8 decoded and written, 2 of 31
B: update: block 7 failed its check; gathered again
B: update: version=8 length=471064 whole and checked; swapped in at the next boot
B: update: about to reboot: the node takes no message from its application
B: update: closing for the reboot: ACKs only
B: update: rebooting into version 8: the core has closed
B: reboot
B: update: version 8 confirmed
B: update: holds version=8 blocks=31 key=255 hash=[..]
```

A full block takes at least a holder's 80 pieces, its 64 and the loss
margin, at one a gap of 4.16 s on an idle channel: 5.5 minutes, 18.5 at
the pace of 13.86 s (spec "Updates over the mesh"). The 31 blocks take
about 2 390 pieces, 2.8 hours at the gap and 9.2 at the pace, and each
block's decode about 8.6 s of reads more. A line `update: piece ... not
filled; not sent` or a rising `unserved=` says the holder could not fill
a piece in time; `block N failed its check` more than now and then, that
pieces arrive wrong. The second failure of one image's blocks logs
`update: blocks of version N keep failing their check: two builds under
one number?`: the mesh names an image by its version, so pieces of two
builds flashed under one version mix. The `hash=` of a `holds` line,
the first bytes of the image's SHA-256, tells such builds apart.

The revert, on the same two boards: A holds version 9 built deaf, and B,
running version 8, gathers it (roadmap Phase 2, "An image that hears no
one"):

```
BARK_BENCH_ONLY=1 BARK_IMAGE_VERSION=9 BARK_UPDATE_BENCH=deaf cargo build --release
scripts/image.py pack target/thumbv7em-none-eabihf/release/bark-fw target/v9.img
scripts/image.py sign target/v9.img keys/bench.pem --key-id 255
scripts/uf2.py --header target/v9.img target/thumbv7em-none-eabihf/release/bark-fw target/v9.uf2
```

A, given `v9.uf2`, boots with no swap and hears as any node. B gathers
version 9 and reboots into it:

```
B: update: version 9 on trial, 585 s to hear a node
B: bench image: deaf to every frame until the next reset
B: update: version 9 heard no node within 585 s; resetting
B: reboot
B: update: the new image did not confirm itself, or the swap did not copy it whole; version 8 is back
B: update: version 9 given up: never gathered again
B: update: offered version=9 blocks=31 key=255: not taken, given up
```

The last line comes again after a reset, and after a UF2 of version 8
copied over USB, which leaves the given-up page. A build of version 10
is taken as usual.

**A bench loader**, built with `BARK_LOADER_BENCH=reset`, resets the
chip once in each swap and once in each swap back, at a moment drawn
from the RNG evenly over the time the two flashes spend erasing and
writing (`bark-image/src/boot/cut.rs`, roadmap D143). The operation the
moment falls in is done only in part, as a power cut would leave it, the
loader notes the moment and where it fell in the record and resets, and
the next boot ends the swap. The firmware logs them at its start, as
`update: bench reset in the swap at 20117355 us: internal erase of page
117, 43.5 % through`. The build fails without `BARK_BENCH_ONLY=1`, and
`scripts/uf2.py` packs such a loader only with a bench-only firmware.
`scripts/swapbench.py ID 200` builds one, copies it with a console image
of version 1 to the board through its bootloader, and runs 200 rounds:
in turn a console image one version up, to confirm, and a `panic` image
one version up, to be swapped back (roadmap Phase 2, "Resets in a
swap").

**A bench loader that drops the rail**, built with
`BARK_LOADER_BENCH=rail`, takes the external flash's supply away
instead, once in each swap and once in each swap back, at a moment
drawn from the RNG evenly over the phase's time as it counts it: every
byte on the bus but a status read's, and each program and erase at its
typical time whatever the chip takes, so that every moment falls in the
phase (`bark_image::boot::cut::RAIL_PHASE_US`), and goes on with the
swap (roadmap D308). The rail drops between two bytes of whatever
command the moment falls in, a read, a page's program, its read back or
an erase, and every pin to the chip goes low with it: WP#, HOLD#, CS#,
CLK and DI, so that none feeds the chip. The draw also says for how
long, each alike likely: until the reset, the driver going on with
nothing clocked and each byte reading as DO's pull-down leaves it; or
1, 3, 10, 30 or 100 ms (`RAIL_OFF_MS`), as no source gives the rail's
fall, the driver held as a dip would hold it, then the rail back with
CS# as it was, so that a chip whose supply fell ignores the rest of the
command and one whose supply held up goes on with it. The driver must
fail what the chip did not do; the loader then resets, as on any flash
error, and the next boot goes on. The
firmware logs where it fell, as `update: bench rail off until the reset
in the swap at 12345678 us: external read of page 40`, or `update:
bench rail off for a while in the swap at 12345678 us: external write
of page 40, down 3 ms`; swapbench counts the drops by length and by
what they fell in. The build and the packing
are guarded as for the reset. `scripts/swapbench.py --rail ID 200` runs
swapbench's rounds with it: each image one version up must confirm,
each `panic` image must leave the previous version back (roadmap Phase
2, "The rail dropped in a swap").

The same loader stops a phase at a chosen moment instead, when the
record names one: the console's `cut swap N` or `cut back N`, after
`commit` and before `reboot`, writes it, and `none` stops nothing, where
the loader would otherwise draw. N is the index of an operation in the
phase's erases and writes on both flashes at the boot that starts the
phase, each page of an erase one: the swap's 1 363, the record's word
that notes the image checked and then six a page, a copy out to the
external flash and a copy in, each an erase, a write and a progress word
in the state page; the swap back's 1 365, six a page, then the state
page's word that marks the progress invalid, its erase and its word
(`bark_image::boot::cut::operations`). The host test that cuts the power
at every operation counts the same way, and its test
`a_chosen_moment_falls_in_the_operation_the_power_cut_of_its_index_takes`
checks, for every N of both phases, that the loader stops the operation
that test's cut N takes. The loader does that operation half way, as the
host test's cut does, and logs it as `update: bench reset in the swap at
operation 4: internal erase of page 232, 50.0 % through`; where it fell,
written before the reset, keeps the next boot from stopping it again.
`scripts/cutbench.py ID` copies the bench loader and version 1 as
`swapbench.py` does, then walks 19 moments once each
(`scripts/cutbench.py --list` prints them): around each progress word of
each phase's first and last pair of copies, the operation before it and
the one after, and the operations outside the copies. A moment in the
swap takes a console image one version up, which must confirm; one in
the swap back a `panic` image, which must leave the previous version
back. A round also fails unless the log names the operation expected,
its flash, erase or write, and page, and the other phase's moment as not
reached (roadmap Phase 2, "Resets at chosen moments of a swap").

**Keys.** A firmware holds up to three public keys, each under an id,
a byte from 1 to 255 that names the key in a signature, and each 32
bytes (`parts/build.rs`); they are kept under their own symbol, from which
the scripts read them. Every build holds the project's keys,
`keys/project.pub`, one `id:hex` a line, so that a node takes the
project's releases whichever build it runs (roadmap D154). A
bench-only build holds the bench key, `keys/bench.pub`, id 255, as
well: its private key is beside it in `keys/bench.pem` for every bench
to sign with, and any other build fails if given it. A fork that signs its
own images gives its public keys at build time in `BARK_SIGNING_KEYS`,
`id:hex` comma-separated, in place of the project's.

The release key is made once with `scripts/image.py keygen`, which
writes the private key, PEM, readable by its owner alone, and prints
the public key. The private key is kept outside the repository, in the
same folder as the app's release key and backed up the same way
(DEVELOPING.md, "Releases"): a node can take an image only from a key it
holds, so with the key lost, every node is updated by hand at its next
visit. Its public key goes in `keys/project.pub`, and the release
workflow signs with it from the secret `BARK_SIGNING_KEY`:

```
scripts/image.py keygen bark-signing-1.pem   # in the folder of the app's key
gh secret set BARK_SIGNING_KEY < bark-signing-1.pem
echo 1:<the public key it printed> >> keys/project.pub
```

The workflow signs under the id the built firmware gives the key and
fails if it holds no such key, so no release leaves the nodes unable to
take the next one. To replace a key: make key 2, release once holding
both in `keys/project.pub`, still signed with key 1, which the nodes
hold; then set the secret to key 2 and remove key 1 from the file. Once every
node runs a release holding key 2, key 1 signs nothing they take. A
stolen key is replaced the same way, at once: until the nodes run a
release without it, its holder can sign for them. A lost key cannot
sign the release that brings in the next; a second key held from the
start, kept apart, can.

## Display

The 1.54" e-paper (200 × 200, SSD1681 controller, `parts/src/display.rs`)
says what a person needs to tell boards apart and to see how a node is
doing without a phone. The text comes from a 5 × 7 bitmap font of the
digits, the capital letters and a few signs, scaled by whole pixels.

The console and survey images draw one picture at boot: the node ID as
twelve hex digits, then the image's name, `CONSOLE`, `SURVEY` or
`QUIET SURVEY`, and its
version as `V` and `BARK_IMAGE_VERSION`, a survey's with its channel as
`CH`.

The node image shows a QR code of the project's page,
`zond.github.io/bark` (`site/`, published by
`.github/workflows/pages.yml`), with a small orb web in its centre and
the web's threads in the margin, and under it the node's ID, or the
pairing code while a phone pairs (node.md "Screen and buttons", roadmap
D160). `bark-screen/src/qr.rs` draws it from the modules
`bark-screen/scripts/qr.py generate` wrote, which a host test checks
against the address encoded again; another host test decodes the drawn
picture, and `qr.py check` decodes it with two more decoders and writes
it as `target/bark-screen/code.png`. The code is version 3, 29 × 29
modules, at error correction level H, the smallest version that holds
the address's 19 bytes at H (24 bytes; version 2 holds 14), drawn 5
pixels a module, 145 pixels, centred across, with 2 modules clear above
and below, where the standard asks 4 and phones' readers take 2, and
more at the sides: the reset button's label is a row above that clear
zone and the user button's a row under the line. Level H restores about 30 % of
the codewords (ISO/IEC 18004), so the web over the centre, 61 of the 841
modules and none of the finder, timing, alignment or format patterns,
leaves it readable:

```
python3 -m venv .venv
.venv/bin/pip install qrcodegen zxing-cpp opencv-python-headless pillow
.venv/bin/python bark-screen/scripts/qr.py check
```

A brief press of the user button (P1.10, `src/button.rs`) shows the node's
state for 30 s, or until the next press, then the code again; a pairing code
shows the lines by itself for as long as it shows
(node.md "Screen and buttons"). The state is built
from what its core says after each step (`src/node.rs`, `screen`) by
`bark-screen`, which is tested on the host. Sixteen characters to a
line, every line from the left margin. A header says what the node is, as a word or two at the left,
and a gap sets it apart; every line below it is a label at the left and
its value flush right. Top to bottom:

| line | says | from |
|---|---|---|
| role | `FIXED RELAY`, `CARRIED RELAY`, `RELAY NO PLACE` (before its first place), `SLEEPY ANCHORED` or `SLEEPY NO ANCHOR` | the core's sleepy, anchorless, placed and carried flags |
| `STARTING` | while the first rotation runs, under the role in the header | booting |
| `ID BAE6E6CBF4F5` | twelve hex digits, as in the log's `id=` and the USB serial number | the chip |
| image | `NODE V12` | `BARK_IMAGE_VERSION` |
| `GET V14 14/31` | while it gathers an image over the mesh: its version, the blocks held from the first of all its blocks; no line otherwise | the core's `Status::gathering` (spec "Neighbour status") |
| phone | `PHONE UNPAIRED` before anyone has paired (the node is public all the same), then with one phone paired `PHONE PUBLIC` or, once its paired phones have made it theirs alone, `PHONE PRIVATE`, with more `3 PHONES  PUBLIC` or `3 PHONES PRIVATE`; while a phone pairs, `PAIR CODE 012345`; while a removal or a new owner waits, `CONFIRM   012345`; for 30 s after a pairing refused for want of room, `PHONES      FULL`, which the code's line shows too | the phone link (Phone link, below) |
| `KNOWN 5/4/2` | neighbours: those whose heartbeats it hears now; of them, those heard loudly enough that a full frame reaches it through a fade; of them, those that have taken a message from it | the neighbour table's live entries; their averaged RSSI against the margin the core routes by (spec "Next hop"); their `taken_at` |
| battery | `POWER` `USB`, or `BATTERY` with `73%`, `LOW` or `NOT READ`, and after the level how long the node can go on as it runs now, a relay until it turns sleepy at its low level, `73%/9D`, `LOW/45M`: minutes below an hour, hours below two days, then days | the reading as the core calibrates it; the time left from the drain the core learns (node.md "The battery", How long the battery lasts) |
| `UP 12 MIN` | time since boot, in minutes, then hours, then days | the clock |
| `TIME` `14:35 +02` | the time of day when it was drawn: local with the phone's offset (`+0530` for one with minutes), or `12:35 UTC` without one; no line while the time is not known | `src/utc.rs` (`docs/gps-time-2026-11-05.md`) |

*Why a sleepy node's place is not shown.* A sleepy node is reached
through its anchor: its address is its anchor's position, and while it
has one it takes no fix of its own (spec "Sleepy nodes"). So its place
matters little to a reader, and the line has no room for it beside
`SLEEPY NO ANCHOR`.

*Why three neighbour counts.* A heartbeat is one way: a node that hears
a neighbour does not know the neighbour hears it. Only an answer to its
own frame proves that, and the table keeps one sign of it, when the
neighbour last took a hand-over of this node's: the third count. The
second is a good guess, shown apart from the third for that reason:
links on one channel are mostly symmetric, and a neighbour heard with
margin will likely hear a frame at the same power. A refusal or an ACK that has seen the packet also prove the
neighbour hears this node; the table keeps neither per neighbour. A
bit for "answered" would cost no RAM, since it fits the padding of the
128-byte entry (`docs/core-interface.md` §6), and would count those two as well; it is
left out while the display is its only reader, since on a quiet network
neither comes before a take does.

*Why the percentage is "about".* The node reads the charge off its
cell's voltage by the curve measured on a T-Echo's own cell
(`bark_proto::node::battery_percent`; node.md "The battery"), within about
3 % on that cell at room temperature; another cell, another load or the
cold move it. At or below 20 % it says `LOW`, where a fixed relay turns
sleepy.

*Why the uptime.* A picture stays on the glass when the node stops.
The lines are drawn at the press that asks for them, so their uptime is
of that moment; a press that brings no lines within a few seconds means
the node is not running.

*When it redraws.* At boot, the code, once the node's loop has run (at
most 5 s). After that, a change of picture, a press or the 30 s ending,
and a new pairing code are drawn at once, since a person stands at the
node for each (spec "Phone link", Pairing); a pairing code turns the
screen to the lines, and the pairing's end back to the code unless a
press's 30 s still run. On the code nothing else changes. While the
lines show, a change a person acts on is drawn one refresh after it,
2 s (the board's label): the header (the role, or `STARTING`
ending), the rest of the phone's line, and the power, USB or battery.
Changes within those 2 s, such as the power and the role of a sleepy
node when the cable goes in, are drawn in one picture, and a change
undone within them is not drawn. The neighbour counts and the battery's
level wait for the next press. Nothing else is drawn. Each picture is
drawn to its end before the next is considered, so none starts while a
refresh runs. `bark_screen::schedule` decides, tested on the host.

*The buttons.* Held 3 s, the user button
flips the role (spec "Nodes"; node.md "Screen and buttons") at the moment the
3 s have passed, while still held; once the core has taken it, within
milliseconds, the lines are drawn at once with the new role. The
release does nothing. A shorter press, let go before the 3 s, flips the
picture, debounced 40 ms. A press of the reset button resets
the chip into the image it ran; a double tap within half a second
enters the bootloader instead (Flash, above), which the screen does not
say. Both pictures label both at their left edge, in 1-pixel text on
the margin nearer each, after an arrow pointing at the button: `REBOOT`
at the top, and at the bottom what the user button does there: on the
code `INFO`, the press that shows the lines, and on the lines the role
a hold would give, `SLEEP (3s)` or `WAKE (3s)`; a relay that flushes
what it holds before it turns sleepy shows as sleepy, with `WAKE (3s)`,
as a hold then turns it relay again (roadmap D252); and nothing where a
hold would not be taken, on battery at the low level. The core says
which (`Node::hold`), as it decides what a hold does, so that the label
and the hold cannot disagree. A hold flips the role
from the code too, which the code does not say. The screen says nothing
of a forced role. The board's touch pad is
not used: it read differently from board to board, and on one not at
all (roadmap D206). The ten lines
start 10 px down to make room.

The cost on battery: a full refresh holds BUSY high for 2 s (the
board's label). The panel's current during a refresh is not in the
repository's notes, nor its datasheet; taking 10 mA, an assumption to
be replaced by a measurement with `scripts/measure.md`, a refresh is
20 mAs, 5.6 µAh, of the 767 mAh cell (node.md "The battery") one part in
137 000. The screen draws when a person acts, two pictures a press, and
for a pairing; twenty presses a day cost 40 × 5.6 µAh = 224 µAh a day,
0.009 mA on average, 1.5 % of a sleepy node's 0.59 mA
(`docs/battery-role-2026-10-25.md`). A node whose button nobody presses draws its
code once at boot and then nothing. On USB the energy is the charger's.
Between refreshes the controller is in deep sleep, holding the picture
and drawing nothing measurable; each refresh wakes it with a hardware
reset.

*Beside the radio.* The panel has its own SPI (SPIM1, 4 MHz; not
SPIM3, whose transmitted data can be corrupted while the CPU or another
EasyDMA master uses its buffer's RAM block, nRF52840 Errata anomaly
198) and shares no pin with the radio. Its refreshes run as a task of
their own beside the radio's loop, with the picture in a static, so
that no other task's frame holds them ("Tasks and the stack", below).
In its task the picture is drawn a line at a time,
tens of microseconds each, the executor given back between lines; the
5000-byte RAM writes are DMA; and every wait on the controller's BUSY
line is on an interrupt, bounded at 6 s, three times the 2 s refresh.
So a refresh during a hand-over holds the radio's loop for no more than
one line's drawing, far inside the 3.6 ms the loop must be back by
(D37); the bench checks it in `longest_away_us` across a refresh. The
switched rail, which the panel shares with the radio, is raised by the
radio first thing and held for as long as the firmware runs; the
panel's pins stay driven between refreshes, RES# high, since a
disconnected RES# could wake the controller.

A controller that does not answer logs `display: busy past 6 s at
<step>; no picture`; one that never raises BUSY within 100 ms of being
asked to refresh did not take the commands and logs `display: the
refresh never started; no picture`; the node goes on either way. The
sequence is the controller's: hardware reset, software reset, the
driver output, data entry, RAM window, border and temperature
settings, the picture into both RAM planes, one full refresh, then deep
sleep mode 1. The front light (P1.11) stays off.

## Phone link

The link (`src/ble/`, spec "Phone link") is the paired phones', up
to eight, all alike (roadmap D135, D168), and on a public node, as
every node is unless its paired phones make it private, also its guests'
(below). Every characteristic of the service needs a link encrypted
with an authenticated key; any other connection's read, write or
subscription gets ATT's insufficient authentication, and an Android
phone then pairs: it shows a dialog for a code, and the node draws a
random six-digit one on its screen at once, as `PAIR CODE`. The host,
TrouBLE (a copy, `vendor/README.md`), runs LE Secure Connections with
the node displaying and the phone typing.

The node keeps a record for each phone paired (`src/phones.rs`,
`bark_link::phones`): the bond, its identity address, identity
resolving key and long-term key; the person's tag and name as the phone
writes them to Recipient; their mailbox key once they make the node
their home; the last of their items the phone confirmed and the last
fetch taken; the day the person was last seen, their phone linked or
their fetch taken; whether their key is the owner's; the record's number; and
the ring's newest item when the record was made, so that bits of the
marks left by a record freed before count for nothing (Mailbox, below).
The store keeps them in the stored state beside the core's state
(`src/store.rs`, `bark_fw_logic::store`): a record as an entry of four slots, written when the
bond, the tag, the name, the home, the owner's mark or the day changes; what each read or
fetch moves, the last confirmed and the last fetch, as an entry of one
slot; and the node's settings, private or not and the next record's
number, one slot. The last entry of each kind is the one that holds. The
store writes into one of two pages; when it is full, it erases the other,
writes every kind's latest there, and last that page's head, which names
the layout, 3, and a generation one above the full page's. A page is
valid once its head is whole, and at boot the valid page of the later
generation holds, so a power cut at any moment leaves every pairing and
home kept before it (roadmap D241). With no valid page, the node
holds nothing, logs `store: no page of this layout; what the pages held
is discarded`, and is paired again (roadmap D188).

A pairing that completes, is authenticated and bonds takes a free
record, or replaces the bond of the record whose bond names the same
phone; on a node nobody is paired with whose eight records all hold
homes without a phone it takes the one whose person was seen longest
ago, the owner's last. With every
record in use and a phone paired, the node refuses: each link's
`set_refuses_pairing` (`vendor/README.md`) answers the phone's Pairing
Request with Pairing Failed and the node shows no code, its screen
saying `PHONES FULL` for 30 s, unless the phone's address resolves to a
record's bond. A pairing that is not authenticated or does not bond
changes no record and its link is closed. After each pairing the host
holds the records' bonds and no other (`hold_records`). Each paired
phone has a link of its own, and the node takes one more for a phone
that pairs or a guest: nine at most, advertising while one is free.
The controller is built with LE privacy, as the host puts each bonded
phone in its resolving list; the node checks the list's size at boot,
as the controller's documentation does not give it, and logs an error
if it holds fewer keys than the 8 records need.

The log says `ble: pairing, the code shown: 123456`, so that a host on
the node's cable pairs without its screen being read; then `ble: paired,
Added(2), phone ..`, `Again(..)` or `Took(..)`, `ble: pairing refused,
phones full` (the screen says `PHONES FULL`) or `ble: pairing
failed ..`, and at boot `phones: 2 paired, 3 kept, room 5, public true`
and `ble: record 0 number 1 table seen at version 1, ..` for each
record with a bond; each names its phone by its identity address, kind
and an IRK fingerprint, and each connection says which record's bond
the peer is (`record=Some(0)`). A disconnect's reason, and a host error
that carries an HCI or ATT error, is logged as that code in hex
(Bluetooth Core, Vol 1, Part F, and Vol 3, Part F, 3.4.1.1): `ble:
disconnected 0x13` when the phone ends the link, `0x16` when the node
does; other host errors by name. A phone whose bond the node removed
asks to encrypt with its old key as soon as it connects; the node has no
such key, and the host ends the link, authentication failure (bench,
2026-11-06: `ble: disconnected 0x16`, terminated by the node, half a
second after `ble: connected`); the app says the node is no longer the
person's.

Pairing costs 55.8 KB of flash, about 52 KB of it the host's pairing
with its P-256 and AES in software and 4 KB the node's own code, the
host's central pairing, which the node never uses, left out of the
copy; and 1.8 KB of static RAM, which leaves the stack 35 KB. How much
of it the P-256 arithmetic takes in the phone link's task is for the
bench's `stack_used` to show (`docs/pairing-2026-11-06.md`).

Neighbours gives the phone the neighbour table a page
at a time. The node's task copies the live entries into a static by
slot after each step (`src/node.rs`, `publish_neighbours`), and the BLE
task builds the page the phone reads from that copy, each age counted
from when the entry was last heard, so it reads nothing of the core.
The copy starts zeroed, apart from `LINK`, so that it lies in `.bss`
and not in flash. It costs 2.5 KB of flash and 2.9 KB of static RAM,
taken from the stack (2026-11-07, `llvm-size`).

The node builds the GAP and GATT services itself (`src/ble/`,
`server`), as the host's builder leaves the GATT service empty: Service
Changed and the database hash, which the host computes once the table is
whole (spec "Phone link", Changes to the table). Each record keeps the
link version its phone last saw and its subscription to Service
Changed. At boot the log says `ble: record 0 number 1 table seen at
version 1, service changed true, ..` or the like; on the phone's
encrypted link, while it is subscribed and saw another version, `ble:
service changed: the phone of record 0 saw version 1, this is 2` and,
once the phone confirms,
`ble: service changed confirmed`. It costs 4 KB of flash and 0.4 KB of
static RAM (2026-11-07, `llvm-size`).

Update and Image stage a new image from the phone
(Updates, above). The BLE task serves them itself and keeps the staging
across connections, until it is left (`src/update/phone.rs`, `abandoned`); it awaits each piece's
writes before it takes the next request, so the pieces wait in the
host's queue of 8 meanwhile, which the app's window of seven and its
read fill. The pieces and the reads of Update are not logged as ATT
requests, as the rest are, and a piece reads none of the values the
node publishes. A reboot asked for answers, ends the link, waits for it
to close, at most the 32 s of the longest supervision timeout, and
resets. They cost 14.8 KB of flash and 1.4 KB of static RAM, the
SHA-256 among it, which the node build did not have before
(2026-11-07, `llvm-size`, a bench-only build).

Recipient and Public serve guests on a public node (spec "Phone link",
Public nodes; roadmap D150). A node is public unless a paired phone writes 0
to Public, private, a setting of the node's, kept in the settings
entry, so a node never paired is public; with the last bond gone it is
public again. Each paired phone writes its person's tag at every
connection, the app's link version, the oldest node version it serves
and the person's name after it, which its record keeps. Node says the
oldest app version the node serves, its own (`bark_link::OLDEST`). An
app and the node that do not serve each other, one's version below the
other's oldest, get the ATT error 0x82 for Recipient's write and the
link ends, the log saying `ble: app in slot 1 link 3 oldest 3, node link 2
oldest 2: closed` (spec "Phone link", Versions;
roadmap D177). Each link is
served by a task of its own (`slot`), so that its future lies in static
storage and the stack holds one poll at a time; one slot advertises at a
time. A link neither paired nor pairing, a guest's or a stranger's on a
private node, ends 30 s after it began, one pairing 60 s after its code
was shown (`bark_fw_logic::link::ends_at`), and a second guest's as soon
as it writes Recipient while one is up. Node, Status, Send, Inbox,
Given back, Notices and Recipient have no permission in the attribute
table, as the host cannot tell a public node from another, and
`allowed` refuses them on a link that is no record's while the node is
not public, as the host refused them before. The node's loop puts every
message for its application into the ring (`bark_node::app`, `App::place`)
and confirms it to the core once it is written. Every phone reads and
confirms its own from it the same way, by its recipient tag, from its
place: a paired phone's the last its record says it confirmed, a guest's
kept for its link alone, before the oldest item as the link begins
(`Reader` in `src/ble/`). A read gives the oldest of the phone's items
after its place, read whole in the same step that finds it, and kept as
that link's own value (`INBOXES`); a write of an ID is looked for among
them, oldest first, and found confirms it and those before it. A paired
phone's bits of them are cleared, and once those marks are on the
external flash its record's last confirmed moves, through the node's
loop, which publishes its count before the write is answered, so that a
power cut never leaves the record moved and a bit set; a confirmation
holds the person's record number from its search, and is refused if
another person has taken the record meanwhile. A guest's place moves,
and nothing else. An ID not found is answered 0x13, which changes
nothing. A confirmation the node's loop does not take in time is
answered 0x0E, as every such write is (`bark_fw_logic::link::in_time`;
spec "The service"): the place did not move, though bits may be
cleared, which is true, as the phone has those items; the phone reads
Inbox again, finds the item still at its head and confirms it again,
which clears nothing new. The looks go a step at a
time in the link's task (`src/mailbox.rs`, `find`, `clear`; Work beside
the radio, below), and the log says `ble: confirm id=...
record=Some(0) item=Some(12)`, the item confirmed or `None`. Whose turn
it is at the one message the node holds, and so whose Ready is set, is `bark_link::turn::Turn`, which `src/ble/` tells
of each link and each Send out of turn, an ask (spec "Phone link",
Sending). Each message the node hands the core carries a tag naming its
sender, a record's phone, a guests' bit, the mailbox, the message
carried across a reboot or the bench (`bark_fw_logic::given_back`), and
a message given back busy or with no neighbour goes by its tag: kept
with its phone's record, in RAM until a reboot, a guest's on a guest's
link of its bit and dropped with it. What became of a message, a notice
or a no way, goes by the same tag, first into its phone's Notices, the
newest 48 for each record and 48 for the guests together, in RAM alone
(`bark_fw_logic::notices`): 2.2 KB of static RAM, and 0.4 KB more for
the characteristic's value and attributes. Its notification carries the
newest whole entries that fit the link's MTU. The
mailbox's reply and the carried message go again unless given back for
no way.

A public node raises a guests' bit, recipient tag modulo 64, for 60 s
once its ring has written an item with that tag, and once the guests'
list takes an entry for a guest of that bit
(`bark_fw_logic::guest_bits`, 512 B of static RAM, `src/ble/state.rs`;
spec "Phone link", The guests' bits). While one is up the slot that
advertises sends a second advertising set beside the first, legacy and
not connectable, with the bits as Service Data: it begins the
advertising anew as the first bit goes up and as the last comes down,
changes the second set's data alone for any other change, and stops the
second set once a phone connects to the first (`src/ble/advertising.rs`).
Two sets take the host's extended advertising commands, which only
Nordic's multirole controller library has (`Cargo.toml`); the controller
is told it has no central link, whose memory it would otherwise keep
(`src/ble/controller.rs`). The log says `ble: advertising, public true
bits 0000002000000000` as it begins, and `ble: advertising bits ..` at
each change of the data. The console's
`status` has `public=true` or `public=false`, read from the phones in
the stored state, and then `drain_relay=` and `drain_sleepy=`, the
drains the node image kept there, or the first ones while it has learned
none.

A paired phone unpairs by writing 2 to Public: the
node answers, removes its bond from its record and from the host,
keeping the record's home, and closes the link; the record is freed if
it holds no home.

Home sets or clears the writing phone's person's key alone, in its
record, from the phone's `sent` it carries, before which the record
takes no fetch of the key (spec "Settings", Home); a record that holds the same key and no bond, the home the
person's earlier phone left, takes this phone's bond, name and tag, and
the phone's own record is freed, so that the bits the person's unfetched
mail has in the ring's marks stay theirs. A key set takes the owner's
seat if no record holds the owner's mark (`bark_link::phones`
`keep_mark`). Home's read says whether the node is the reading phone's
person's home.

Phones lists the records and removes one's bond, home
or both, or makes its key the owner's (spec "Phone link", Phones, The
node's owner): a write of 1 draws a fresh code on the screen, `CONFIRM`
and six digits, for 30 s, logged as a pairing's is; a write of 2 with a record's number, what to do and that code does
it, within the 30 s and on one try (`bark_link::phones::Code`), a
removed bond's phone's link closed and the bond gone from the host. Node's `room` says how many more phones may pair.
Each change to what Phones lists, made by any writer of the records
through `phones::with` or by a paired phone's link coming or going, moves
Status's `phones` and notifies Status to every linked phone still paired,
once the records are written (`phones_moved` in `src/ble/`), so a
phone's list follows another's pairing, removal, home and name without
connecting again.

The log says `ble: link 3 in slot 1` as a link comes, `ble: recipient
5a slot 1 record Some(1) name 5 bytes` as a phone writes its tag, `ble:
public false`, `ble: record 1 unpaired by its phone; its home stays`,
`ble: home of record 1 set`, `ble: removal, the code shown`, `ble:
record 2 number 7 removed: bond true, home false`, `ring: id=...
tag=Some(5a) kept` for each message kept, `ble: a second guest in slot
1, closed`, and `ble: the link in slot 1 ended after its time, not
paired` or `still pairing`.

Ask asks a neighbour for
its status (spec "Neighbour status", "The neighbour map", Ask; roadmap
D157, D158). The phone's write of an ID goes to the core as
`bark_driver::Request::Ask`; the core sends the ask, and the answer
comes back as `AppEvent::Status`, which the node keeps as Ask's value
and notifies to every paired phone (`told_status` in `src/ble/`). The
log says `ble: ask [..]` for the write and, in the bench build,
`status of [..]: Status { .. }` for each answer. An empty write asks who is in reach: it goes to
the core as `bark_driver::Request::Scan`, and the node bursts unless a
burst runs, it has no place or it flushes to turn sleepy (spec
"Heartbeat"; roadmap D254); the log says `ble: scan`.

A link costs 5.9 KB of static RAM, taken from the stack: the
controller's 2 434 B, the host's 1 200 B and its slot's task, about
2.3 KB (2026-11-10, `nm`); the nine links leave the stack the figure
in Verified and unverified, above (Tasks and the stack, below).

## Mailbox

Every node keeps every message for its application in a ring on the
external flash, 64 sectors of 16 slots of 256 bytes, the oldest sector
erased when the ring is full (spec "Mailbox", "Phone link",
Receiving; `bark-image/src/layout.rs`; `bark_app_layer::mailbox`,
`flash_ring`, `src/mailbox.rs`). Each phone's Inbox reads its own from
the ring, by its tag, after its place (Phone link, above). A
slot's mark is a byte, a bit for each of the eight records, written set
for the records whose tag the item carries when a reply can carry it; a
fetch that opens under one record's mailbox key is answered with a
summary and a batch of that record's items whose bit is set, encrypted
again, through the core's one application send
slot, the phone's own message first (`src/node.rs`, `LinkApp::take`),
the rounds of several records in turn; then each item written for the
record goes on at once, until the round's 32 places are used. A record's
phone that links to the node ends the rounds under its key
(`src/ble/node_side.rs`, `phones_moved`). An item whose reply the next
fetch says came, or confirmed by its phone, has that record's bit cleared, a program of
one byte without an erase; it stays in the ring. A phone that confirms
an item past others of its own has their bits cleared too, a mark at a
time. Every mark, a fetch's confirmation's as well, is queued only while more than an
arrival's erase and write are free, and an item arrives only once the one
before is written (`bark_app_layer::mailbox::ARRIVAL_OPS`,
`flash_ring::OPS`), so that no op is ever dropped. While a long
confirmation keeps marks queued, the next message the core delivers is
confirmed to the core only once the queue is empty, a delay of a
program's time, 1.3 to 3 ms, for each mark, so some seconds for a
confirmation past the whole ring; the core keeps the message meanwhile.
The core's inbox, 23 messages, so fills only while the writes fall
behind. With the chip's datasheet times, an item costs at most 7.2 ms:
256 bytes over the bus at 8 µs a byte, 2.05 ms, a page program of at
most 3 ms (ZD25WQ16B) and its read back, 2.1 ms; a sector erase before a
sector's first slot at most 12 ms (tSE) and its check 33 ms, at most
twice in 23 slots. With one confirmation past the whole ring queued
ahead, 1 024 marks of 3 ms and a 67 µs read back each, 3.14 s, a place
comes again within 3.14 s + 45 ms + 7.2 ms, about 3.2 s, and a full
inbox empties within 3.14 s + 2 × 45 ms + 23 × 7.2 ms, about 3.4 s. More
confirmations queued at once, or a chip slower than its datasheet, make
it longer (spec "Delivery queue").
A record claims
nothing from before it was made. The keys and what each record has read
and fetched are kept with the records (Phone link, above). A fetch's
command, the owner's, runs on the records as the fetch is taken, the
records' lock inside the mailbox's, and its outcome goes in the summary,
which waits, as every first reply does, for the records to be on flash
(`src/phones.rs` `fetched`, `bark_app_layer::command`; spec "Mailbox",
The owner's commands).

The mailbox reads a slot when asked, 2.1 ms on the external flash's
bus, and never waits on a write: its writes and erases
are queued and done by a task of their own, on the external flash with
the executor free while the chip erases (10 ms) or programs a slot, in
16 parts of 16 bytes (Work beside the radio, below). A read that meets
an erase under way waits for it, up to
12 ms; the mailbox's users all run in thread mode, so that wait masks
no interrupt. At boot the mailbox opens once the radio has raised the
rail and before the node's loop and the phone link start: it reads all
1024 slots, 256 KiB, in one stretch of about 2.1 s (2 088 ms measured on
two boards, `bark_image::ext_flash::BYTE_US`), then each item's number
again, 83 µs each, up to 85 ms more, and logs how long that took,
`mailbox: ... 1024 slots read in N ms`. From them it builds an index in
RAM of each slot, 2.4 KB: whether it holds the whole item of its place
in the ring's current lap, and of one with a recipient tag the tag and
the mark; and which slots hold neither an item nor erased bytes, as a
cut write or a ring of another size leaves them, which are passed over
until their sector is erased (`bark_app_layer::mailbox`, `Index`). The
index changes as each op is queued, as reads see through the queue.

The task that writes reads back each op it did (`flash_ring::took`): an
item's slot exactly as written, an erased sector all erased, a mark's bits
cleared; it costs the bus a slot's 2.1 ms an item, a sector's 33 ms an
erase, 67 µs a mark, in parts with the executor free. An op the flash
did not take, or refused, leaves the index true to the flash again
(`Mailbox::op_done`): an item's slot that failed holds no item, its
number is passed over, and the node's loop does not confirm the message
to the core. At that first failed item the mailbox stops: the node tells
the core that its application takes no messages, until the next boot,
places nothing more, and is nobody's home (spec "Phone link", Home); the
messages the core's inbox holds stay there, unconfirmed, as below
(`docs/core-interface.md`, the inbox; spec "Receiving DATA"); a
sector whose erase failed is read again from the flash, a slot a step, about 34 ms
of the bus in 16 steps, while no item arrives and the counts last
published stand, and the item to begin it is not written over what the
erase left, which stops the mailbox as a failed item does; a mark that failed is read again, and a confirmation under
way looks through its items again. A message the core delivered is
confirmed to the core only once its slot is written and read back, so
that until then the core keeps it: a reboot into a new image keeps it
with what the core holds and the node places it after the boot (Updates,
below); any other reset loses it, as it loses all the core holds. The host tests cut every write of a run at every
eighth byte and every erase at every 1 024th, and check every answer of
the index against reading every item (`bark-app-layer`, `flash_ring`
tests), and a property test checks the running index against one built
afresh from the same flash after every random step, with ops the flash
fails at (`bark-app-layer`, `drift.rs`).
The index answers what the node's loop asks at every step and what a
fetch's round counts: each record's count of unread items, kept as items
come, go with an erased sector and are confirmed, and counted again from
the index when the record changes, one record a step, the counts last
published standing until all are counted; which items a round sends, in
one walk of the index; the oldest. A record's bit counts only on an item
with the record's tag, so that a record whose tag changed claims none of
its old tag's. The flash is read only for an ID a phone's confirmation
looks for and for an item handed on whole (Work beside the radio,
below).

A mark takes up to eight programs of its byte between erases, one for
each record's bit: the chip takes a byte programmed again over a written
one and keeps the AND of the two (Verified and unverified, above).

## Tasks and the stack

In the node image every long-lived part of the firmware is an embassy
task of its own, spawned by the main task, which sets up the chip, the
board, USB and the log, spawns, and ends: the USB device, the log, the
bootloader touch, the LED and crystal, the MPSL, the
phone link, the radio and the core on it, whose loop feeds the watchdog, the store, the mailbox's
flash writes, the update over the mesh, the GPS, the screen and the user button. A task's future lies in its own static storage, and the
executor polls one task at a time, so the stack needs only the deepest
task's poll and the interrupts above it, not the sum of everything
joined into one future. Futures stay what a task waits on for a while,
a read raced against a timer. The console keeps its one-shot structure,
its radio, LED and picture joined in the main task, which holds no
relay; its USB device, log and touch are tasks as in the node, and its
watchdog is fed by a task of its own (Hangs and faults, below).

The relay, 102 176 B, is built in place in its static
(`Node::reset`, `docs/core-interface.md` §6), so that no task's frame
holds it. So are the phone link's host and attribute table: the host
writes its nine connections' storage, 10 KB, where it lies, and the
attribute server is built in its static (`vendor/README.md`). What the
link's start-up still puts on the stack, the host's state and the
clients' tables, passes through functions called once and returned from
(`ble::start`, `ble::host`, `ble::gatt::server`), not through the frame of the
host's loop, which each of its polls holds for as long as the node runs.

The deepest call paths the disassembly shows (`llvm-objdump`; calls
through pointers are not followed, and each path is the sum of the
largest frames it can reach, an upper bound), 2026-11-11:

| task | deepest path | bytes |
|---|---|---|
| radio and core | `handle`, `schedule`, the update's `section` | 14 468 |
| update over the mesh | `sign::verify` | 8 884 |
| a phone link's slot | an image's check, `sign::verify` | 8 652 |
| phone link | pairing's P-256 multiplication | 7 648 |
| phone link, start-up | the host's key pair | 7 472 |
| main | spawning the screen's task | 5 604 |

Every other task's is under 1.2 KB. The largest frames, measured again
2026-12-18 from the prologues' pushes and stack adjustments:
`mailbox::open` 12 544 B, which builds the mailbox on the
stack before it moves it to its static, the main task's 5 656,
`node::run` 4 592, `handle` 4 192, `sign::verify` 4 192,
`ble::gatt::server` 2 840, `ble::host` 1 864. The main task opens the
mailbox at boot, 18.2 KB together, under the floor below.

**The floor.** The stack is the RAM static memory leaves, and nothing
else bounds it: an image whose statics grow past it faults at boot. The
most a node image has used is what the boards painted (`stack_used`)
over a day, 2026-11-08: 16 564 B, against a deepest poll of 9.5 KiB by
the disassembly, which does not count the interrupts. So the stack
keeps at least 24 KiB: the measured 16.2 KiB and 6 KiB for what an
image since may add, 22.2 KiB, rounded up. `scripts/uf2.py` refuses to
pack an image that leaves less, from its `__sheap` and `_stack_start`,
and `uf2.py --stack` only checks, which CI runs on the release build. A
measurement above it raises the floor.

The phone link keeps no copy of what the node holds: a read of
Neighbours asks the node, which writes the page into one buffer as the
phone reads it (`ble::state::NEIGHBOURS`); each link keeps the Inbox its phone
last read, as each reads the ring in steps of its own, 229 B a link
(`ble::state::INBOXES`); the host keeps no room for L2CAP's connection-oriented
channels, which the node never opens; the update's header is kept once,
not in every link's task; the mailbox keeps its index of the ring,
2.4 KB (Mailbox, above); and it queues 6 flash ops, an arrival's two and
four marks.

| release, open | data + bss | stack |
|---|---|---|
| node image | 196 072 B | 65 024 B |
| console | 18 080 B | 243 024 B |

(2026-11-11, `size -A`, `uf2.py --stack`.)

## Work beside the radio

Every task runs on one executor, so a task that does not await holds up
all the others, the radio's among them. Two moments of the radio's task
cannot wait long (Radio driver, below): the reading inside a
listen-before-talk's CAD is due 1 024 µs into it and must be made before
its sampling ends at 2 048 µs, or the check counts as busy and a
heartbeat is skipped; and the receive after a CAD must start within
1 ms of it for the oscillator to restart warm, or it is a cold start.
The measurements behind the rules below are in
`docs/work-beside-the-radio-2026-11-22.md`.

- **The bound.** No other task runs longer between two awaits than a
  quarter of the restart's window, `radio::STRETCH`, 250 µs: the radio's
  wake can wait out four such stretches and still be in time.
- **The reading inside a CAD waits for no task.** From `SetCAD` to the
  reading the radio's task keeps the processor, waiting for BUSY and for
  the reading's time without an await (`sx1262::Chip::hold`,
  `bark_driver::Clock::hold`): about 1.1 ms a check, more by the
  oscillator's delay when the CAD starts it. Only an interrupt can make
  the reading late.
- **The external flash.** Its software bus moves a byte in 8 µs, so
  every asynchronous user moves at most 16 bytes between two awaits,
  `bark_image::ext_flash::CHUNK`: a read of them, with the check that
  the chip stayed powered, takes 219 µs, a program's start 184 µs and its read back
  219 µs, which the build checks against `STRETCH`. A page is
  programmed in parts of 16 bytes, each waited out with a timer, looked
  at every 50 µs and read back. Before each part the user waits with a
  timer for any program or erase on the chip, whoever started it. The
  update's store, the serving of a piece, the hash of a staged image,
  the mailbox's writes and the phone's staging all go so.
- **The update's steps.** A read of the store's and the sums it goes
  into are a step each; the code's points are weighed 4 rows a step; a
  piece served from the running image is summed 64 bytes at a time; a
  hash takes one block of SHA-256 a step. The update's task awaits after
  each part of its pass.
- **The GPS** parses 64 bytes between awaits (`gps::PARSED_AT_ONCE`).
- **A log line** goes in a poll of its own: its formatting runs in the
  caller, about 0.17 ms with one value and 30 µs more for each further
  one. A long line is formatted in parts with an await between and
  logged whole (`bark_driver::gnss::FixLine`).
- **The instruction cache** is on from the first line of `main` in every
  build (roadmap D227). Writes to the internal flash need nothing for
  it: while the NVMC writes or erases the cache is invalidated (Product
  Specification, NVMC, `CONFIG`).

The parts cost time: a block decoded from none of its data pieces reads
for about 12 s instead of 8, a slot is written in 16 programs, and the
hash of a staged image takes about 6 s instead of 3.

This bounds what the update does, not every task. Known stretches over
the bound, left as they are (2026-11-15; measured where it says so, else
worked out from the bus and the datasheets):

| Where | How long | Why it stays |
|---|---|---|
| `sign::verify`, a header's Ed25519 signature, with the table's hash beside it at a proof: once a boot for the running image, and for a gather the store kept; at the proof of each table sought once its pieces are in, a refused one too; and at each image staged | 45.6 ms at boot, measured; 41.7 ms at a proof refused (2026-12-02) | one call into the library; once a boot, once a seek at most, as a table that fails ends its seek, and once an image staged |
| the phone link's start, its host's key pair | 286 ms, measured, 1.4 s after boot, the radio up | once a boot |
| the phone link's host while a phone is linked | 1.4 to 1.75 ms a poll, measured | not yet known what |
| a phone link's slot while a phone is linked | up to 9 ms a poll, measured | not yet known what |
| the screen's pictures at boot | 0.9 and 3.3 ms, measured | the first two of a boot; no other was drawn in 2 h |
| the end of the running image's hash at boot (`update/mesh.rs`, `finish`): the last block, the entries' hash, the firmware's hash | some ten blocks of SHA-256, up to 2.7 ms, worked out | once a boot |
| the GPS's line on a first fix whose satellites give no C/N0 | about 0.3 ms, worked out | once a search, only on a sky that gives none |
| the MPSL's interrupt (RTC0) | 10.6 ms, measured, once as a board finished its image | most likely an erase part of the internal flash (below) |
| the mailbox's opening at boot (`mailbox.rs`, `open`), in the main task | every slot read, about 2.1 s, measured, and each item's number, up to 85 ms more, worked out | before the node's loop and the phone link start; it builds the index the rest reads instead |
| a page read again after its erase failed (`Mailbox::relearn`), in the task that writes | 2.1 ms a step, a slot read whole | a step a slot, 16 steps; only after a failed erase |
| an item read whole from the ring (`bark_app_layer::mailbox`, `message`): by a phone link's task for the item its phone reads or confirms; by the node's loop for each reply a fetch's round seals | 2.1 ms, `bark_image::ext_flash::read_us(256)`, worked out; a read during an erase or a write waits it out, up to 12 ms | one read of what is handed on; reading it in parts is a larger change. In the node's loop it delays its next step, not its reading inside a CAD |
| a phone link's look for its phone's next item, or for an ID it confirms (`mailbox.rs`, `find`), and a confirmation's marks (`clear`) | a step: a look through the index in RAM, 256 slots at most, some 50 µs worked out, and of an ID the four bytes, 123 µs (`read_us(4)`): within the bound; the item found is then read whole, above | each step awaits; a guest's first write looks through the whole ring once a link, a step for each item with its tag |
| the node's loop: a record's count of unread items counted again from the index when its record changes (`Mailbox::counts`), and a fetch's round choosing its items (`take`, one walk) | a look through the index of up to 1 024 slots, a test of a bit and a byte each, some 10 cycles: about 0.16 ms at 64 MHz, worked out from the code, to be timed on a board | in RAM, no read of the flash; one record a step, and once a fetch |
| the MPSL's flash timeslots for the internal flash (`store.rs`) | 41 µs a word written, 328 µs a record; an erase in nine parts of 10 ms, a length fixed in `nrf_mpsl::Flash` | the processor stops while the internal flash writes, inside the MPSL's interrupt: no task can shorten it, and it can make a reading inside a CAD late |
| the phone link's pairing, P-256 in software | tens of ms | once a pairing |
| the core's `handle` on a relay whose send queue and neighbour table are full and every neighbour banned: every queued message routed over every live neighbour, at each event while no hand-over is under way and nothing may go | 48 µs on the host with 39 + 64 queued and 64 neighbours, so some 24 ms here, where a call takes about 500 times as long; 6 µs, some 3 ms, with 3 neighbours. A received DATA takes at most 2.9 µs, some 1.5 ms, and the choice when one may go 1.5 µs, some 0.75 ms (2026-11-17, roadmap D231, `bark-proto/src/node/relay/handle_time.rs`) | to know that none may go, the choice routes every message; nothing kept yet says it without routing |

The bench build times every task's polls and every interrupt, once a
minute and over each check without a reading (Bench build, below).

## Hangs and faults

A node that stops comes back by itself, with no one to press its reset
button: a watchdog resets it once its loop has stopped, and a fault
resets it at once. Each boot logs why the last one ended (roadmap D253,
D304).

**The watchdog** runs in every boot. The loader starts it for a trial
(Updates, above); a boot that finds none running starts its own, with
the loader's settings, once the 32.768 kHz clock has its source, which a
running watchdog holds (Updates, "The clock under the watchdog"). Only a
reset other than a soft one stops it (Product Specification, WDT;
POWER, reset behaviour), so it runs on through every soft reset, and a
loader that finds it running takes it as its own: embassy-boot's
`WatchdogFlash` would wait for a watchdog of other settings to run out.

| | |
|---|---|
| timeout | 600 s, `bark_image::TRIAL_SECONDS`, which a trial needs: an image gathered over the mesh waits up to 585.9 s to hear a node (Updates), and the loader's watchdog is what ends a trial whose image hangs. Every boot after an update runs with it in any case, as nothing changes a running watchdog |
| counting | on while the processor sleeps, so that the timeout is real time; paused while a debugger halts the processor |
| fed | by the node's loop after each step of the driver (`node::run`), so that the feed says the loop runs. A step waits at most a minute for something to do, `bark_driver::MAX_WAIT`, so two feeds are at most that and the loop's longest stretch apart, its reboot into a new image: what the core holds and its tables written at the external flash's maximum times, 9.3 s and 5.5 s, and the phones' links ended within their 32 s supervision timeout, 46.7 s (`bark_fw_logic::watchdog::reboot_us`). The wait for the clock chip's search before the tables' write ends 2.02 s after the stretch began, within what the links alone may take, and the core's close before the stretch, at most 498.5 ms, runs in steps each followed by a feed. 107 s in all is within half the timeout, so a gap as long again still holds; `node.rs` checks it at build time. A wait of up to 253 s would hold too: the minute is the period at which the driver reads the battery |
| from | at once, if this boot started it; else once the image is kept, as before, so that a trial still ends 600 s after the loader's last feed |
| cost | on battery the driver reads the cell every minute (`bark_driver::BATTERY_EVERY`), so the minute's wait wakes it no more often; on USB it adds a step a minute, paid by USB. Were it paid on battery, a step that finds nothing to do, under a millisecond at the 6.3 mA the processor draws running from flash on the LDO (Product Specification, CPU, I<sub>CPU1</sub>), is 6.3 µC a minute, 0.1 µA, a 5 600th of a sleepy node's 0.59 mA (spec "Sleepy nodes"). The feed is a register written within the step. The watchdog counts the 32.768 kHz clock the embassy clock runs on anyway; the Product Specification gives it no current of its own |

A boot whose radio does not start has no loop (`node_radio`), so it never
feeds the watchdog: it resets the node 600 s after the boot started it,
or after the loader's last feed, and the next boot tries the radio again.
Between, USB and the log run, so the error can be read, and the phone
link comes up.

It catches the node's loop stopped: a step or the loop's own work that
waits for ever, a task whose poll never returns, as one that loops for
ever, and an interrupt that never returns or comes again without end,
since the loop then starves with the other tasks. It does not catch
another task that waits for ever while the loop runs, as the phone
link's, the store's or the screen's, or tasks that wake each other
without end while each poll returns and the loop still gets its turns.

Nothing legitimate keeps the loop from its next step anywhere near the
193 s left beyond its 107 s. The longest stretch without an await is the
phone link's key pair, 286 ms, once a boot (Work beside the radio,
above), and at boot the mailbox's read of its ring, about 2 s, before
the loop's first step. The waits that keep the processor on purpose are
milliseconds: `Clock::hold` and the wait for the radio's BUSY under
`Chip::hold`, which `radio::BUSY_TIMEOUT` bounds; the internal flash's
erases through the MPSL, in parts of 10 ms; a page erase through the
NVMC at boot, 85 ms (Product Specification, NVMC). The e-paper's refresh
is awaited. The 32.768 kHz clock's probe, up to 1 s, comes before the
watchdog starts, or within a trial. The console, which runs no node's
loop, feeds the watchdog from a task of its own every 300 s, half the
timeout; its `commit` hashes a staged image in one call, 7.4 s over the
external flash's bus at the 1 Mbit/s measured
(`bark_image::boot::time::bus_us`) and the SHA-256 beside it, the bus's
part of which `parts/src/update.rs` checks against the timeout. In the
swap the loader feeds the watchdog at each flash operation; its longest
stretch without one is the image's hash, 7.4 s.

The board's bootloader feeds a running watchdog while it waits for a
UF2 (its `bootloader.c`, read in its source of 2026-11, not checked
against the boards' 0.6.1), so a board the bench keeps there stays there.

**Faults.** The fault handler (`parts/src/fault.rs`) writes a record of ten
words to `0x200003D8..0x20000400` (`bark_image::layout::FAULT`), RAM
that a reset and the bootloader leave as it is, and resets the chip: the
exception's number, the PC, LR and xPSR the processor stacked as it took
it, and the fault status registers, CFSR, HFSR, MMFAR and BFAR
(Armv7-M Architecture Reference Manual, B3.2.15 to B3.2.18). MemManage,
BusFault and UsageFault are not enabled and so come as a HardFault;
every other exception and any interrupt without a handler come to the
default handler, which records its number and resets the same way. The
handlers allocate nothing and need of the stack only the frame the
processor stacked and some tens of bytes of their own: a fault while
stacking the frame, on a stack pointer gone
wrong, locks the processor up, and the chip resets itself and records a
lockup. The next boot logs the record once and clears it:

```
previous boot faulted: HardFault pc=0x00012345 lr=0x00010001 xpsr=0x61000000 cfsr=0x00008200 PRECISERR BFARVALID hfsr=0x40000000 FORCED bfar=0x20040000
```

the CFSR's and HFSR's bits by their names in the manual, MMFAR and BFAR
only when the CFSR says they hold an address. The PC names the
instruction in the ELF of the build that faulted
(`addr2line -Cfipe target/thumbv7em-none-eabihf/release/bark-fw 0x12345`).

**Panics.** A panic is compiled to an undefined instruction at the place
that panics (`.cargo/config.toml`), so it is a fault like any other, with
`UNDEFINSTR` in its record, and its PC names the line. Its message and the
values in it are not in the image: they and the code to write them cost
65 KB, 11 % of it (2026-12-16). A few places, about one in thirty, have no line
of their own, and their PC names the function alone.

`scripts/crash.sh v54 0x12345`, from the repository's root, builds a release
again and names the lines of an address in it. That works because a build is
the same to the byte when the compiler, its components and the checkout's path are: v53 built again
on a desk was the image GitHub had built and published (2026-12-16).

**The reset's cause.** Every boot reads the chip's record of what reset
it (Product Specification, POWER, RESETREAS), logs it as `reset:
<causes>` beside the banner and as `reset=<causes>` in the first
report's `boot:` line, and clears it, as the register keeps every cause
until it is cleared: `pin` for the reset button, `watchdog`, `software`
for a reboot, a panic or a fault, `lockup`, `debug`, an `off-` wake, or
`power-on` for none, joined with `+` when more than one is set.

From it the node tells a reboot of its own from a person's boot, as the
core asks (`NodeFacts::own_reboot`): a boot by power-on or the reset
button sends a burst, a reboot of its own does not (spec "Heartbeat").
Its own is any boot whose causes hold `software`, `watchdog` or
`lockup` (`bark_fw_logic::reset::Cause::own`). A soft reset is how the
firmware reboots into a new image or into its bootloader and resets
after a panic or a fault, and how the board's bootloader starts an
image after a UF2 copy and the loader after a swap that failed; after
a swap the loader jumps to the image, so an update's bit is the
firmware's. Every boot clears the causes first, so a reset loop begun
at the button reads `pin` at its first boot and its own bit after;
`pin` beside a soft reset means the bootloader or the loader reset the
chip after the pin and before the firmware ran, as after a UF2 copied
following a double tap, or a press of the button to leave the
bootloader after a 1200-baud touch: taken for a reboot of its own. `power-on`, `pin`, `debug` and the
`off-` wakes are a person's: the firmware never enters System OFF, so
only a person or the power wakes a board from it. The node logs `booted
by a reboot of its own` or `booted by power-on or the reset button`
after its `stored` line.

## Radio power

At boot the firmware holds NRESET low, drives P0.13 (`PWR_EN`) and P0.12
(`PWR_ON`) high, and waits 10 ms for the switched rail. No source gives the
rail's ramp time; 10 ms is an assumption with a wide margin. Only then does
it drive NSS and the SPI lines, because a pin driven high into an unpowered
chip feeds it through its protection diodes. The driver's init then pulses
NRESET (200 µs, twice the datasheet's typical 100 µs, DS §8.1) and waits
for BUSY low, which the chip raises from reset until it is ready (DS §9.1;
3.5 ms cold start, DS Table 8-2), before the first SPI command.

`PWR_ON` is needed on battery: the rail is up when
`PWR_EN AND (PWR_ON OR VBUS)`. The rail also feeds the GPS, which is
therefore powered whenever the radio is; its WAKEUP line (P1.02) keeps it
in standby when the core does not want it (`src/gps.rs`), and always in
the console.

## Console

Built with `-p bark-console`, a program of its own (`console/`). The serial port carries the log and takes
commands. Type a command and
Enter; the firmware echoes it as a line starting with `>`, and every result
is a log line of `key=value` fields, so a saved transcript separates
commands from everything else by the first character. A leading `>` on
input is accepted, so transcript lines can be pasted back.

`k` is a channel, 0 to 12 (`bark_proto::radio::Channel`, 433.170 MHz +
k × 125 kHz). Durations are µs from TIMER1 at 1 MHz on the 32 MHz crystal;
the embassy clock ticks at 30.5 µs from the 32.768 kHz clock, started on
its crystal as the node's is (`lfclk:` at boot), too coarse for retune
times.

| Command | Does | Prints |
|---|---|---|
| `ch <k>` | set the home channel, where the radio listens between commands | `retune_us` |
| `tx <k> <hex\|len>` | send one frame on k: hex bytes (`0a0b…`, or `0x…` to force hex), or a bench frame of len bytes (1 to 3 decimal digits) | `prepare_us`, `tx_us` (SetTx to TxDone), `airtime_us` (datasheet formula), `excess_us`, `rest_us` (back to listening) |
| `rx <k> [ms]` | listen on k for ms (default 10 000), reporting every frame; what is typed meanwhile runs after | per frame: `len`, `rssi_dbm`, `snr_db`, `crc=ok\|error`, `bytes`, or for a survey frame its sender's `survey_power_dbm` and `seq` in place of the bytes; for a heartbeat also its sender's `id`, the newest `format` it speaks, `map_point` and its `home`; at the end the count of `frames` and `crc_errors` |
| `rxr <k> [ms] [on] [every_ms]` | listen as `rx` does, starting the receiver again: after a failed header (`on` bit 1), after a failed payload (2), after a frame begun and not ended within the longest frame (4), and every `every_ms` if not zero | as `rx`; at the end also `header_errors`, `started` and the restarts by cause |
| `cad <k>` | one CAD on k alone (8 symbols, the driver's fixed setting), nothing read inside it: the CAD flag by itself, against `lbt` | `busy`, `prepare_us`, `cad_us` (SetCAD to its result read and cleared), `rest_us` |
| `lbt <k>` | one listen-before-talk on k: the CAD with the RSSI read inside it, then home (roadmap D88) | `busy`, `dbm` (the reading the verdict uses), `inside_dbm` (the one read inside the CAD), `prepare_us`, `read_us`, `cad_us`, `after_us` (a reading after the CAD, if the self-check chose that), `rest_us`, `total_us` |
| `tcxo` | the oscillator's two delays and how they got there (roadmap D193) | a line with `delay_us` (cold), `restart_us`, `cold_starts`, `restarts`, `last_start` and its `last_gap_us` (how long the oscillator had been off), `lbt_read`; then a `cold` and a `restart` line, each with `delay_us`, `step_us`, `probes`, `errors` (starts in use that failed), `settled_qc` (die quarter degrees when the delay settled), `due_from_s` (uptime from which a 3 °C move makes a probe due), `due_by_s` (uptime at which one is due anyway), and the last probe's `last_probe_us`, `last_ok`, `last_at_s`, `last_temp_qc`, `last_gap_us` |
| `probe` | probe both delays now, two steps below those in use, as the schedule does | `took_us`, then the `tcxo` lines |
| `recover` | reset the radio and measure again what the boot measured, as the node does after a radio error or a heartbeat skipped on every channel (roadmap D192) | `took_us`, then the `tcxo` lines |
| `rssi <k> [dwell_us]` | retune to k, wait, read RSSI once, retune home | `dbm`, `retune_us`, `dwell_us`, `read_us` |
| `sweep` | one RSSI reading on each of the 13 channels | 13 values, `total_us` |
| `noise <k> <n> [gap_us]` | n readings (up to 1000) on k | `min`, `p10`, `median`, `max`, `total_us` |
| `power <dbm>` | transmit power, clamped to −9..10 dBm | the power in effect |
| `preamble <short\|long\|n>` | preamble of `tx` and `beacon` frames: 12 symbols, the 927 of a frame to a sleepy node, or n between | `symbols`, the airtime of a heartbeat, 13 bytes, and of a 255-byte frame |
| `beacon <k> <ms> [len]` | send a bench frame (default 18 bytes, an ACK's length) on k every ms; refused below a 10 % duty cycle | one line per beacon |
| `stop` | stop the beacon | |
| `ping <k>` | send an 18-byte ping on k, wait 1 s at home for the pong | `rtt_us` from TxDone to the pong, against the 100 ms ACK timeout (spec "Hand-over") |
| `status [reset]` | node ID, uptime, battery mV, channel, power, counters, the radio's `resets`, `configured` (times the whole configuration was sent), `cold_starts` and `tcxo_us`, whether the node is public, from the bond, and the battery drains the node image kept; `reset` zeroes the counters | |
| `survey [n]` | a survey build's noise log, the newest n minutes (default all), oldest first | the survey's channel, whether it is `quiet` and its progress, then per minute `t_s`, `p10`, `median` and `min`, 13 values each |
| `discharge [erase]` | a bench build's discharge log (Discharge log, below), oldest first; `erase` erases it | a header with `slots`, `every_s`, `bench_every_s` and the calibration `scale` the node keeps, then per sample `seq`, `utc_s`, `uptime_s`, `mv`, `external`, `sleepy`, `gps`, `bench`, `why` and `crc`, the CRC-16 of the line's text before it, then `discharge end samples=N` |
| `stage <header hex>` | start staging an image (Updates) | `version`, `length`, `sha256`, or why it is refused |
| `chunk <offset> <hex>` | write up to 256 bytes of it, at the offset the last chunk ended | `next` |
| `commit` | check it, record it for the loader and ask for the swap | `version`, `length`, or why it is refused |
| `reboot` | reset, after the log has reached the host | |
| `cut <swap\|back> <op\|none>` | a bench-only build's alone: where a bench loader stops the swap just committed, or its swap back, an operation's index or none (Updates) | the command, or why it is refused |
| `clock` | read the board's clock chip, a PCF8563 on P0.26 and P0.27, its registers in one transfer (`docs/clock-probe-2026-12-13.md`) | `regs` (Control_status_1 to Years, hex), `vl`, `stop`, `time`, `c` (seconds since 2000), `node_us` (the node's clock, the embassy clock on the 32.768 kHz clock), `fine_us` and `read_us` on TIMER1, `bus_at_boot`, `rail` with `pwr_en`, `pwr_on` and `vbus`, `mainreg`, `regout0`, `vout`, `lfclk` and `hfclk` (each `crystal` or `rc`), this boot's `reset` |
| `clock set` | clear VL and start the chip's count from 2000-01-01 00:00:00 | as `clock` |
| `clock pins` | read SDA and SCL with the pins' pull-ups, pull-downs or neither, the switched rail as it is, then cut for 100 ms, then up again; then reset the radio, as `recover` | three lines, each the `rail` (`pwr_en`, `pwr_on`, `vbus`) and `pull_up`, `pull_down`, `no_pull`, each `sda=h\|l,scl=h\|l` |
| `clock edge [n]` | with the 32 MHz crystal started, time n of the chip's seconds edges (default 10), each polled for after a sleep to just before it | per edge `c`, `vl`, `node_us`, `frac_us`, `off_us` (against the first edge and the chip's seconds), `fine_us` and `fine_off_us` (the same on TIMER1), `window_us` (how precisely it is placed), `read_us`; then `span_us`, `off_us`, `node_vs_chip_ppm`, `fine_off_us`, `fine_vs_chip_ppm`, `lfclk`, `hfclk` |
| `clock search <n> <step_ms>` | with the 32 MHz crystal started, find n edges, each search begun at another phase of the second: with the node's own search, a read every step_ms and then reads close to the edge (`bark_fw_logic::clock_chip::Search`), or with step_ms 0 by reads back to back alone | per edge `c`, `vl`, `node_us`, `off_us`, `fine_us`, `fine_off_us`, `window_us`, `coarse_reads`, `fine_reads`, `bytes` (on the bus during the search); then `reads`, `span_us`, `off_us`, `node_vs_chip_ppm`, `fine_off_us`, `fine_vs_chip_ppm`, `lfclk`, `hfclk` |
| `clock poke <n> <seconds\|registers\|write>` | find an edge with the node's search, make n accesses of one kind back to back (the seconds' read, the registers' read, or CLKOUT's write), and find the next edge: how far each access puts the chip's count ahead | `what`, `n`, `c0`, `node0_us`, `fine0_us`, `c1`, `node1_us`, `fine1_us`, `bytes` (on the bus from the first edge's new read to the second's), `took_us` |
| `clock mark [reset\|watchdog]` | keep an edge for the next boot; then a soft reset, or a hang until the watchdog resets the chip, each after the log has reached the host; refused as `reboot` is | `c1`, `e1`, `vl`, `window_us`, `read_us`; the next boot logs `clock: away <ms> ms (chip c1→c2, node e1 left e2 window_us lfclk hfclk)`, on the node's clock |
| `railfall [t_us ...]` | how long the switched rail must be down for the external flash to meet a power-up (datasheet, "Power Up/Down and Voltage Drop": below 1 V for 300 µs): for each time (default 300 µs, 1, 3, 10, 30, 100, 300 ms, 1, 3, 10 s; up to 12, each up to 60 s), five times with the chip's pins low and five with CS#, WP# and HOLD# high as a dip on a running board leaves them, set the write enable latch, drive `PWR_EN` and `PWR_ON` low for the time, which takes the rail down on USB too, raise it, wait 10 ms, and read the latch, which only a power-up clears; the pins into the radio, the screen and the GPS are let go during each drop, and the radio is reset at the end, as `recover`; the GPS and the screen's controller lose their state, the picture stays (`console/src/rail_fall.rs`) | first the `rail` as it stands; per try `t_us`, `pins` (`low` or `idle`), `k`, `before` and `after` (the status register), `id`, `id_ok`, `power_up` (the latch cleared); per time and pins `power_ups=n/5`; then `railfall done`, or `railfall done: stopped, <why>` if the chip is absent or the latch did not set |

Between commands the radio listens on the home channel and prints every
frame it hears, CRC failures included. A board that receives a ping on its
home channel answers it like an ACK (spec "The ACK"): listen-before-talk
on the sender's home channel (named in the ping), then an 18-byte pong,
then back home; it prints the time of each part.

Bench frames start with a heartbeat's first byte on channel 15, which no
node sends and every node rejects (spec "Packet formats"): byte 0 is
`0x8F`, byte 1 the format version as in every packet, byte 2 the kind
(0 test or beacon, 1 ping, 2 pong, 3 survey), byte 3 the kind's
argument, the sender's home channel or for a survey frame its transmit
power in dBm as a signed byte, bytes 4 to 7 a big-endian sequence
number, then `byte[i] = i`. RSSI, packet RSSI and SNR are whole dB (the
chip's half and quarter steps rounded down).

### Survey build

A console built with `BARK_SURVEY=<k>`, k a channel, surveys a place
from the moment it boots, on battery and with no host: a board left on
a windowsill, in another room or across the street, read back when it
is plugged in again. It needs no command. The near board, on the host,
listens with `rx <k> <ms>` for as long as the host logs.

- **Beacons** on channel k, forever: a frame of 8, 64 and then 255
  bytes, and for each length every transmit power from −9 to 10 dBm in
  1 dB steps, 60 frames a cycle, each a survey bench frame saying its
  power. After each frame the board is silent for the rest of the
  period the 10 % duty cycle allows that frame, as `beacon` enforces
  (spec "Regulatory limits"): 38 s a cycle, most of it the 255-byte
  frames' 1.39 s periods, so each power and length is sent some 94
  times an hour. The near board's `rx` lines
  give, per power and length, the frames heard and their RSSI and SNR,
  from which the loss curve and the RSSI calibration follow; the
  frames it did not hear are the cycle's missing sequence numbers.
- **Noise**, once a minute: on each of the 13 channels, 100 RSSI
  readings, each taken as a node takes one for its busy estimate: the
  receiver started afresh on the channel, the processor asleep through
  a wait of four symbol periods for the reading to settle
  (`docs/bench-2026-10-30.md`, RSSI against dwell; roadmap D225), then
  one reading. They are kept as the 10th percentile, the median and the
  lowest, in whole dBm. A reading is never taken while a beacon is
  sent: both run in turn on one task, and a beacon has ended before a
  reading starts. The minute's line is logged, and kept in a ring in
  RAM of the last 48 hours (124 KiB, only in this build), which
  `survey` prints when the board is back on the host: one line a
  minute, paced so the log buffer never drops one, under 20 s for two
  days.

Built with `BARK_SURVEY_QUIET=1` as well, the survey reads the noise and
sends no beacons, so that nothing of its own is on the air: for a board's
own floor, in a closed metal jar or a quiet room, with no second board
needed. Its display and log say `quiet survey`.

On its cell with no host a survey board sleeps as a node on battery
does (The current on battery, below): the processor sleeps in `wfe`
between beacons and readings; the 32 MHz crystal runs only on USB, so
the high-frequency clock is otherwise the internal oscillator, started
only while something needs it; the console's 1 µs stopwatch is not
started, and its times are the embassy clock's, to 30.5 µs; the LED is
dark; the GPS rests in standby, its WAKEUP line low (every console
build does this); the external flash is in deep power-down and the
e-paper's controller in deep sleep after the boot picture. What a node
does and a survey does not: the phone link's 2.4 GHz radio and the
crystal it starts for each of its events, the GPS's searches and the
screen's refreshes, none of them timed to a node's readings, which they
may fall on or not; and between operations the radio's duty-cycled
receive, where a survey listens on k; in both the receiver is started
afresh for each reading.

The log never waits for a host: lines logged with no port open fill
the 4 KiB buffer and newer ones are dropped (Log, below), so a survey
board runs the same with and without one. Its home channel is k, so
`ping k` from the near board is answered. The display says `SURVEY`, or
`QUIET SURVEY`, and `CH<k>` (Display, above).

`scripts/measure.md` is the measurement plan for bring-up steps 1 to 3 and 5
and bench item C1, with a table that maps the results onto the simulator's
radio parameters. `scripts/bench.py` builds, flashes and logs the boards of
steps 4 and 5 from the host and reads their logs
(`docs/bringup-2026-11-06.md`).

## Bench build

Built with `--features bench`, which no release sets: the node image,
which also takes commands on the serial port, for the acceptance and
stress tests on the bench (`docs/bench-suite-2026-11-13.md`). It logs
`bench build: commands on the serial port` as the node starts. It also
logs the lines whose `Debug` form the scenarios read and a release
leaves out, as each costs kilobytes of flash: every protocol event
(`Forwarded { .. }`, `Role { .. }`, ...), each record the core keeps
(`store Stored { .. }`), the record it boots with (`stored Some(..)`)
and each neighbour's status (`status of [..]: Status { .. }`). Its
radio uses its own sync word, 0x21 (0x2414), so bench boards and nodes
running a release in range of each other drop each other's frames: each
is noise to the other, and neither takes the other as a neighbour, relays
through it or gathers its image (roadmap D223). Each
command is echoed as `bench> <line>`, and what it does is logged in
`bench:` lines.

| Command | Does |
|---|---|
| `text <id> <lat> <lon> <words>` | send the words to node `id`, twelve hex digits, at the position in degrees, as the node's `node id=… at <lat> <lon>` line gives it, as a phone's text, its notify bit set: held, logged `bench: message held until the core takes it`, and offered to the core after any message of the node's own; logged `bench: send id=<message ID> len=<bytes> taken` at the end of the step in which the core took it and kept it, as a phone's is (`ble: send …`). One is held at a time: another is refused, `bench: message refused: the one before is still held`. One held at a reset is lost with the RAM, and has no further line. The message ID is the address's and the words', so the same words to the same node twice are one message: while the core keeps a record of the first, it gives the second back at once, `bench: message id=<message ID> given back why=no-way`, with no `taken` line. A notice of it that comes back to the node is logged `bench: notice id=<message ID> kind=arrived` or `kind=not-there` (spec "Notices") |
| `payload <address> <hex>` | send the bytes, two hex digits each, up to a whole payload, to the address, 26 hex digits as the app writes one (spec "Addresses"); otherwise as `text`, but asking for no notices, and one of either waits at a time. The phone test's board sends the app's sealed message so |
| `power <usb\|battery\|real>` | the power the core is told it is on from now on, `real` what USB detection says; the node then turns sleepy or relay by its own rules. The LED, the crystal, the update's battery check and the phone's status still follow the real supply |
| `flip` | the role flipped, as a long press of the button flips it: a relay on the bench's USB turns sleepy, and stays so until its power changes or it reboots |
| `scan` | ask who is in reach, as a phone's empty write to Ask does, logged `bench: asking who is in reach`: the node bursts, each heartbeat after a `Burst` line, and the relays in reach answer within 4 s, each answer after an `Answer` line at its sender (spec "Heartbeat"). Unless a burst runs, the node has no place or it flushes to turn sleepy |
| `ask <id>` | ask the neighbour `id`, twelve hex digits, for its status, as a phone's write of its ID to Ask does, logged `bench: asking [..] for its status`; its answer is logged `status of [..]: Status { .. }`, the ID's bytes in hex, and none comes from a node that is not a live neighbour (spec "Neighbour status") |
| `txpower <dbm>` | the transmit power, clamped to −9..10 dBm, from the next frame |
| `tcxo <us>` | a floor under the oscillator's cold delay (Radio driver, below), clamped to the 250..4 000 µs the boot's search probes, logged `bench: tcxo floor <us> us`: whenever the search or a probe below has set the delay lower, it is raised to the floor at the next step, logged `bench: cold starts take <floor> us, the floor, not <us>`. An error still steps it up. `tcxo 250` lifts the floor |
| `carrier <k> <seconds>` | transmit on k for up to 1 800 s, twice the longest a relay's move takes (spec "Channel moves"): two-byte frames, a bench frame's first two bytes (Console, above), each behind the longest preamble that ends in time, back to back. The node does nothing else meanwhile. A bench-only transmission: it keeps to no duty cycle (spec "Regulatory limits") |
| `loud <k> <dbm>`, `loud off` | every reading of channel k the core is given, the busy sweep's and the home channel's alike, is the level asked for, −127..0 dBm, instead of what the radio measured, until `loud off` or a reboot; logged `bench: loud ch=<k> dbm=<n>` or `bench: loud off`. So one board's busy estimate (spec "Busy estimate") sees k busy and the other channels as they are, as a carrier from another board does not at desk distances, where it reads busy on every channel. Listen-before-talk on k reads as measured, so frames are still sent there |
| `reboot` | reset, once the log has reached the host |
| `status` | `reset`, the causes of the reset that started this boot, as the boot read them (Hangs and faults, above); the `power` told; `tx_dbm`; `tcxo_floor_us`; `loud`, the channel and level, or `None`; `stack_used` of the stack's size |
| `spin` | keep the processor in a loop, so that no task runs, as a task that never yields does, once `bench: spinning, every task stopped, until the watchdog resets the node` has reached the host; the watchdog resets the node within 600 s (Hangs and faults, above) |
| `stall` | stop the node's loop at its next step, every other task running on, as a step that waits for what never comes; it logs `bench: the node's loop stalled, the other tasks running, until the watchdog resets the node`, and the watchdog, no longer fed, resets the node within 600 s (Hangs and faults, above) |
| `fault` | log `bench: faulting`, then read past the end of RAM, a bus fault, and should that read pass, run an undefined instruction; the fault handler records the fault and resets the node at once |
| `forget` | drop what the node keeps of images other than its own, the image it gathers over the mesh and the versions it gave up (Updates), so that a bench run can use the versions an earlier run used; logged `bench: forgot the image gathered and the versions given up`, then a reboot, after which neither the core nor the store names the image. It waits for the update over the mesh to open its store after a boot. Refused, `bench: forget refused: <why>`, while an image gathered over the mesh is being staged or is staged, a swap is asked for, or the phone's update holds the staged slot |
| `forget store` | erase the store's two pages, then reboot: the node boots with nothing stored, no record, no UTC offset and no phones, as a board never run. Logged `bench: forgot the store: the record, the offset and the phones`, or `bench: forget store refused: the store was not erased`. A board built with no place otherwise boots fixed at the place an earlier run stored; the scenario runner says it in its setup to a board with `fresh = true` (`scripts/scenario.py`). A write of the store's between the erase and the reboot lands on a page with no head, read as nothing; only a turn at a full page would write one. It waits, as `forget` does, for the update over the mesh to open its store |

The rest the bench's checks read is in the node's own lines: the radio's
errors in the 10 s line, and a message dropped and a heartbeat skipped
as busy in the core's traces (`Dropped`, `HeartbeatSkipped`).

It serves a running image whose header no key it holds verifies, as a
forger would: block 0 made of the signed bytes and the first slot's
signature, named with that slot's key, logged `bench: the running
image's header proves nothing here; served as a forger serves it,
key=<k>` (bench scenario `a8-forged-update`). A node of any build refuses
its table at the proof.

It also logs each transmission as it ends, `tx ch=<k> airtime_us=<n>`,
so that the bench can tell which board sent when another found a channel
busy. After that line, once the radio listens again, comes `tx:
asked_us=<n> began_us=<n> settx_us=<n> done_us=<n> air_us=<n>`, on the
core's clock: when the core asked for the frame, when the driver, done
with the core's step, began to send it, when the chip was told to send
it, when the driver read it done, and its airtime. The frame began at
`done_us` less `air_us`, about 0.16 ms after `settx_us`; against
`asked_us` that measures how soon after the core asks a transmission
starts (`docs/core-interface.md`, "Radio", rule 11), `began_us` parting
the core's step from the radio's preparation. The trace lines of the
step that asked for the frame come after these two lines.

Each listen-before-talk is logged `lbt ch=<k> preamble=<bool> dbm=<n>`,
after the frame it let through or at the next one, so that the line
delays no frame. Each reading of the busy sweep is logged `rssi ch=<k>
dbm=<n>`. A reading of the home channel, the one taken a dwell after the
receiver last started there (spec "Busy estimate"), is followed by
`bench: home ch=<k> kept_dbm=<n> kept_age_ms=<n> running_dbm=<n>
running_ms=<n|->`: the reading given to the core and how long ago it was
taken, then a read of the receiver as it runs now, as measured even under
`loud`, and how long it has
run since that start, `-` where the driver does not know. A receiver
that has run a while can read one fixed level, about −77 dBm, whatever
the channel's (roadmap D225): the line shows how often and after how
long the running read does so, and that the kept one does not.

The bench build times the work beside the radio (`src/bench/timing.rs`, Work
beside the radio, above) in the processor's cycles: each task's polls,
less the interrupts that came during them, and each interrupt bound in
`main.rs`, from its first handler to its last, one that comes inside
another counted in the other's. GPIOTE's and the clock's interrupts,
which embassy-nrf binds itself, count as the time of the task they come
in. A task's place is what it last said it was doing (`crate::at`): a
step of the update's store (`slot`, `erase`, `find`, `weigh`, `sum`,
`write`, `scan`, `open`, `clear`, `wait` for the chip, …), `fill` for a
piece served, `verify`, `hash` and `finish` for the running image at
boot, `verify` for a proof too, `table` for a part of the decode of a
table sought, `give up`, `stage`,
`commit`, `read`, `program`, `log` for a log line, or `-`; a poll's
place is the one it spent longest at.

A check that got no reading inside its CAD, and so `dbm=0`, is followed
by `bench: no reading ch=<k> wake_us=<n> late=<bool>
start=<running|restart|cold> off_us=<n> delay_us=<n> cad_us=<n>
entered_us=<n> read_us=<n> tasks_us=<n> task=<task>:<place>:<us>
irq_us=<n> irq=<interrupt>:<us>`. `wake_us` is when the wait for the
read ended, from the CAD's start; `late=true`, past the CAD's 2 048 µs of
sampling, means no read was made, and `late=false` that the chip
answered with no reading. `start` is the oscillator's start for the CAD,
`running` from receive, with how long it had been off and the delay
programmed, `-` where none; `entered_us` is from `SetCAD` to the CAD's
start as the driver saw it, `read_us` the read's own time, and `cad_us`
from the CAD's start to its result read. The rest is what ran from the
check's start to its end: the tasks' time, the longest of their polls,
the interrupts' time and the longest of them.

Once a minute `bench: busy home=<k> tenths=[…] floor_dbm=[…]` gives each
channel's busy estimate in tenths of a percent and its noise floor (spec
"Busy estimate"), followed by `bench: longest poll task=<task> us=<n>
at=<place> polls=<n> busy_us=<n>` for each task but the radio's, its
longest poll since the last line less the interrupts in it, how many
times it was polled since and those polls' time less the interrupts, and
`bench: interrupts us=<n>
longest=<interrupt>:<us>`, the time in interrupts since the last line and
the longest. The tasks are `update`, `phone` (the phone link's host),
`link` (its links' slots), `gps`, `screen`, `store`, `mailbox`, `log`,
`usb`, `mpsl`, `trial`, `led`, `button`, `touch` and `watchdog`. A poll
under 250 µs holds the radio up by no more than its bound. Many polls
with a short mean, `busy_us` over `polls`, are a task woken without end,
which keeps the processor awake; many with a longer one are work done a
step a poll, such as a block decoded from none of its data pieces, some
137 600 steps. The update's task logs `update: block <n> decoding` as a
block's decode starts, so that the polls up to `block <n> decoded and
written` can be counted.

`txpower`, `tcxo` and `carrier` run in the node's loop between two of the
driver's steps; `text`, `payload`, `power` and `scan` reach the core at
its next step.

The home channel cannot be pinned at run time: the core takes
`Switches::home_override` only as it starts, and pinning it later needs a
command in the core or a setting kept across a reboot outside the store.

## Radio driver

The radio is driven in two layers (roadmap D88). `bark-driver/src/sx1262.rs`,
in the host workspace and tested there, keeps what the chip holds and sends
an operation only what it changes: the settings that never change go once,
a retune is standby, frequency and receive, a listen-before-talk is the
CAD's preparation and sampling with the RSSI read inside it, and the whole
configuration goes again after a reset, a sleep or an error, when the chip
may not hold it. After a reset the radio is brought back as at boot
(roadmap D192, `docs/radio-recovery-2026-11-10.md`): the error word is read
and logged first, the chip is calibrated at the longest oscillator delay,
4 ms, since the calibrations run on a frequency that settles after the
oscillator starts, and before it next listens the boot's measurements
below, both oscillator delays and the reading inside a CAD, are taken
again. `parts/src/radio.rs` is the chip on this board, one command at a
time: power-up, the pins, the SPI bus, and the bytes of each command, as
the datasheet gives them.

The bus is driven blocking inside the asynchronous device: a command is a
few bytes at 8 MHz, and the interrupt and executor wake of a DMA transfer
cost 35 µs more on each, a third of every command on the bench. BUSY may
take up to 600 ns to rise after a command (DS §8.3.1), so a poll at once
can see the previous low and send the next command too early. The driver
waits out the rise first, waits for BUSY low before every command but the
wake too, since the chip takes no command while BUSY is high, as it is
while it handles an interrupt of its own (DS §8.3.1), bounds every BUSY wait (15 ms, twice a
calibration plus the longest oscillator delay the search allows) and
bounds the wait for DIO1 in every operation, so a radio that does not
answer gives an error, after which the chip is reset and configured again,
instead of a hung console.

Between operations the radio waits in STDBY_XOSC, with its oscillator
running, and transmit and receive end there (SetRxTxFallbackMode). The
SX1262 powers the T-Echo's TCXO from DIO3 in every mode but sleep and
STDBY_RC, and on each start it waits out a programmed delay in full, with
no ready signal; a delay too short sets XOSC_START_ERR, or the PLL
cannot lock and sets PLL_LOCK_ERR, and the chip may fall back to STDBY_RC
instead of entering the mode it was sent to, and a delay of zero hangs it
(DS §13.3.6, Table 13-84; `docs/bench-2026-10-30.md`,
`docs/radio-recovery-2026-11-10.md`). From STDBY_XOSC no start is needed: the chip
reaches RX in 62 µs and TX in 105 µs (DS Table 8-2). A CAD ends in
STDBY_RC whatever the driver asks (DS Table 13-73), so every
listen-before-talk restarts the oscillator. Restarted within a
millisecond of stopping it is still running, or nearly, and needs far
less than a cold start. So the board probes two delays for itself
(`bark_driver::tcxo`, roadmap D193), the same way:

- The cold delay, for a start after a millisecond or more off: at boot a
  binary search over 0.25 to 4 ms in 0.25 ms steps, each probe a standby
  with the oscillator off for 2 ms, the delay programmed, the errors
  cleared, a receive and the error word read.
- The restart's delay, for a start sooner: at boot, after the cold one,
  a binary search from 50 µs up to the cold delay in 50 µs steps, the
  least restart the bench saw pass, each probe the sequence in use: a CAD
  on the next channel from listening, then home, the delay programmed and
  a receive, and the error word read. A probe whose gap came to a
  millisecond was a cold start and is made again.

Each search ends with four more probes at the step found, since the flag
flickers at the edge, and one step of margin; on the bench's board that
is 500 µs and 100 µs. The time since the stop is measured: a CAD's end is
taken as the earliest it can be, its eight symbols after the command,
since its interrupt may reach the driver late while another task runs; a
start found a millisecond or more after the stop takes the cold delay,
and the time is taken again after the delay is programmed, since other
tasks may run while that command waits for the chip, so that a restart
whose millisecond passed meanwhile is made cold.

In use the error word is read after every start, and a start that set
the oscillator's or the PLL's error steps its own delay up at once, with a
log line giving the delay and how long the oscillator had been off. A
receive whose start failed, by the error word or by the chip's mode in the
status byte read with it (DS §13.5.1), is stopped and started again cold,
with the delay stepped up, rather than left in STDBY_RC; if that cold
start fails too, the chip is reset before its next operation. Each delay comes back down by a probe two steps below it, which
lowers it a step if it passes: due an hour at the earliest after the delay
settled, when the processor's die temperature has moved 3 °C since, or
after a day without an error whatever the temperature did. The console's
`tcxo` and `probe` show both; the node's 10 s `driver` line carries
`tcxo_us`, `tcxo_errors`, `restarts`, `restart_us` and
`restart_errors`.

A listen-before-talk reads the channel's RSSI four symbol periods into the
CAD, where the bench found the reading settled; the datasheet documents
`GetRssiInst` for receive only, so at boot the radio takes five pairs of
readings on its home channel, one inside a CAD and one while listening.
If a pair has no reading inside, or the median difference is beyond 12 dB,
twice the largest the bench saw under a signal, the reading is taken after
the CAD instead, with the receiver started on the channel and settled,
1.1 ms more. The difference is not taken off the readings: on a quiet
channel it is within 2 dB, and a larger one is a frame on the air during
the check (roadmap D270). The choice and the differences are logged at
boot (`radio up`, `lbt reading`).

A heartbeat skipped on every channel with no check found clear in between
is taken to mean the radio reads wrong, not that the air is full (spec
"Heartbeat"): the radio is reset and brought back as after an error, with
a line giving the busy checks, those with a preamble seen and the range of
the readings, and the 10 s line counts it in `recoveries`. The console's
`recover` does the same by hand.

Waiting in STDBY_XOSC costs 0.8 mA against 0.6 mA in STDBY_RC (DS Table
3-5), plus the TCXO's own current, nominally 1.5 mA (DS §4.1.4), which it
also draws in RX (4.6 mA, DS Table 3-5). The radio listens whenever it is
not transmitting or checking a channel, so it spends only the moments
between operations in standby and the extra current does not matter.

A sleepy node's radio receives duty-cycled whenever its core allows it
(`Action::Sniff`, `docs/core-interface.md` §3 rule 10): SetRxDutyCycle
(DS §13.1.7) with a 3.75 ms window (240 steps of 15.625 µs) and a
233.625 ms sleep (14 952 steps), `bark_proto::sniff`; a board whose probed
delay is above the 0.5 ms the cycle is derived for takes the excess off
its sleep and half of it onto its window (`sniff::periods`), so that the
gap between its windows, and so the preamble that reaches it, is the same
as every other node's. The command is sent in
STDBY_RC, where the datasheet starts the cycle, with the probed oscillator
delay, since each wake is a cold start, and the receive timer stops at a
header rather than at a preamble, so that after a preamble the chip waits
`2 × rx + sleep` for the header and no longer (DS §13.1.6, §13.1.7;
`vendor/README.md`). In each sleep the chip keeps its configuration and
its 64 kHz clock and powers the TCXO down: DIO3 supplies it only in
STDBY_XOSC, FS, TX and RX (DS §13.3.6). Each wake costs about 1 ms to
restore its state and the TCXO start (DS Figures 13-2 and 13-3), 1.5 ms
at the delay the cycle is derived for (`bark_proto::sniff::SNIFF_WAKE`,
roadmap D92). The receiver gain register is kept on
the chip's retention list, with the transmit modulation errata bit, so
that the cycle's own wakes restore them.

However the cycle ends, the driver takes the chip out of it the same way
before anything else: a falling NSS edge, which wakes a sleeping chip
(DS §8.2.2), a SetStandby to STDBY_RC, which ends the cycle (DS §13.1.7),
and the error word read with the status byte, which must show STDBY_RC,
else the chip is reset. The core's next action ends a sniff so, and so
does a packet, received or failed: its frame is read first, at once, as a
chip back asleep has cleared its buffer (DS §7.4). The datasheet says a
packet ends the cycle in STDBY_RC (§13.1.7); on the bench of 2026-11-12 a
driver that trusted it configured a chip that was not there, and every
frame was followed by `Chip(Busy)` and a reset
(`docs/sleepy-receive-2026-11-12.md`, roadmap D211). The cycle starts
again with the whole configuration, since the chip slept. The error word
after a cycle holds XOSC_START_ERR, which a wake from sleep raises with a
TCXO (DS §13.3.6), on the bench at every delay up to 4 ms: it is cleared
and steps no delay up; a PLL_LOCK_ERR does.

The radio's expected current in the cycle, from the datasheet: the window
in receive at 4.6 mA (DS Table 3-5, DC-DC, LoRa 125 kHz, power-saving
gain) and the TCXO at its nominal 1.5 mA (DS §4.1.4), 6.1 mA; the 1.5 ms
of each wake, for which the datasheet gives no figure, between STDBY_RC's
0.6 mA with the TCXO, 2.1 mA, and the full 6.1 mA; the sleep at 1.2 µA
(DS Table 3-5, configuration kept and the 64 kHz clock on). Over the
238.875 ms cycle:

```
upper: (5.25 × 6.1 + 233.625 × 0.0012) / 238.875 = 0.135 mA
lower: (3.75 × 6.1 + 1.5 × 2.1 + 233.625 × 0.0012) / 238.875 = 0.110 mA
```

against 6.1 mA listening, 45 to 55 times less. The core's own figure,
`sniff::SNIFF_CURRENT_NA`, is 0.129 mA, from 5.8 mA for receive and wake.
`scripts/measure.md` step 5 measures it.

The probed delay is paid at power-up, after a calibration, at each of the
cycle's wakes, and after a CAD only if more than a millisecond passed
before the next command; the short one after every other CAD, inside the
return to listening (the console's `lbt`, `rest_us`).

## The current on battery

On battery the node is sleepy, and its current is what matters.
Between the core's wakeups and the radio's interrupts nothing runs: the
driver's loop waits on one embassy timer (the core's next wakeup, the end
of a sniff or of a hold), DIO1 through GPIOTE, an application that
has nothing to send and a change of USB power, and the embassy executor
sleeps in `wfe` meanwhile. The application wakes the loop only for
something the driver takes (`docs/core-interface.md` §4): a phone's
write it serves itself, such as the clock, it answers without waking it,
and a power event that changed nothing it ignores. A phone's read of the
neighbour table or the inbox wakes the loop for itself, as only it reads
the core between the driver's steps; the 10 s line counts these in
`own_readies`. A readiness for the driver that gives it nothing is a
fault: it is not waited on again until the timer or DIO1 wakes the loop,
the 10 s line counts it in `empty_readies`, and the log says `app said
ready but offered nothing`, at most once a minute. The
USB device waits for VBUS and the log for
the host to open the port, both on interrupts. Three things that would
keep the board awake stop while it is on battery, and start again on USB:

- The LED blink: the LED stays dark, and the CPU is not woken twice a
  second.
- TIMER1, the console's 1 µs stopwatch: a running TIMER keeps the
  high-frequency clock requested while the CPU sleeps (nRF52840 Product
  Specification, TIMER and CLOCK). A node's timings come from the embassy
  clock, to 30.5 µs, on USB too.
- The 32 MHz crystal, once started, runs on while the CPU sleeps. A node
  starts it at boot on USB power and whenever USB comes, which USB
  needs (the console always does), and stops it when USB goes. On
  battery the high-frequency clock is the internal oscillator, started
  only while something needs it. Unverified: that USB enumerates when
  the cable comes after a boot on battery, the crystal started on the
  power event (Unverified, below).

What stays, and is not this firmware's to fix without a board:

- The GPS's standby: 20 µA with WAKEUP low (L76K Hardware Design,
  Table 2), if the pin's polarity is as taken (`src/gps.rs`); its cost
  per day in each state is in `docs/gps-time-2026-11-05.md`.
- The battery divider, about 12 µA all the time (`bark_board`, Battery).
- The nRF52840's regulator runs as an LDO (embassy's default); the DC-DC
  needs an inductor the T-Echo may or may not have.
- The e-paper's controller is in deep sleep after the boot picture; its
  idle current is unknown.

The external flash sits in standby at 12 µA unless told otherwise, so
the node puts it in deep power-down, 0.5 µA typical, once the radio has
raised the rail that feeds it, and wakes it only for a read or a write
(`parts/src/ext_flash.rs`).

The radio's part is the cycle above, 0.11 to 0.14 mA, plus its beats and
the windows after them (spec "Beats"); without an anchor each beat is a
249 ms frame with the long preamble at the transmit current, every 34.6 s
on average (`bark_proto::sniff`). No figure for the whole board is claimed here;
`scripts/measure.md` step 5 measures it in each state.

## Discharge log

The board has no fuel gauge, and the level it shows is read off the
cell's voltage by a curve (roadmap D169, D210). To learn that curve, a
bench build's node (Bench build, above) keeps a log of its cell's voltage
on the external flash, so that a discharge from full to empty, days to
weeks on battery where no host reads the USB log, can be read afterwards
(roadmap D178, D269; `src/bench/discharge.rs`, `bark-image` `discharge.rs`). A
released node writes none.

It takes a sample at the first reading after a boot, at once on USB; at
each reading an hour after the last sample on battery; at the first
reading after USB goes and at USB's return, with the last reading on
battery; and at the first reading after the node turns sleepy or relay
or its GPS starts or stops. The driver reads the battery once a minute
on battery only, so a sample on USB has no reading, `mv=0`. Each
sample is 16 bytes: a sequence number, UTC seconds if the node knows
the time from the GPS or a phone, else 0, the uptime, the reading as
the converter gave it, the power, the mode, why it was taken, and a
CRC-16, so that a record a power cut tore is skipped. 8 sectors hold
2048: a full sleepy node lasts 54 days, 1296 hours. The log wraps: the
sector after the newest is erased whole before it is written, losing
the oldest 256 samples, since the discharge to read is the one just
ended. It is kept across reboots and image swaps.

At boot the bench build logs `discharge: N samples over H h, A mV to B mV`.
To read it all, stage a console image (`scripts/image.py stage`) and
run `discharge`; `scripts/discharge.py PORT --csv run.csv` sends the
command, writes the samples to a CSV and fits the curve over the last
run on battery: the core's curve's coefficients, its errors and the
voltage at every 5 % of the charge (its docstring says what it
assumes). It reads a saved transcript or its own CSV as well. The
console prints each line only once the log's buffer has room for it,
so none is dropped however slowly the host reads, and ends each with
`crc=`, the CRC-16 of the line's text; the script rejects a line whose
check fails, cut or spliced on the way, says how many, and says where
sequence numbers are missing or samples lie further apart than their
interval. `discharge erase` empties the log before a run.

The first run, on board f4f5 on 2026-11-11, is in
`docs/data/discharge-f4f5-2026-11-11.csv`; the core's curve is fitted
to it (`docs/discharge-2026-11-11.md`; roadmap D210).

A full discharge under the node's own rules takes about 15 days, 4.0
of them relaying to the low level and 11 sleepy at a tenth of the
current. The curve's shape needs neither, so a discharge bench build
(`BARK_DISCHARGE_BENCH=1`, above) runs one mode from full to flat:

- It relays whatever the battery reads: its levels are 0 mV, which no
  reading reaches, so it never turns sleepy at the low level and never
  refuses an image's swap for a low battery.
- Its GPS tracks from boot on, whatever the core asks, as a steady
  load, and hands the core no fix, so that a still board's fixes
  wandering never make it carried, which on battery is sleepy. A fix
  not handed gives no time either: a sample's UTC comes from a phone,
  if one gave it.
- A relay's 6.41 mA (roadmap D169) and the receiver's 29 mA while it
  tracks (L76K Hardware Design, Table 2; `docs/gps-schedule-2026-10-25.md`)
  are 35.4 mA, and 850 mAh would last 24.0 h; the first run lasted 21.7 h.
- It samples every 10 minutes (`BENCH_EVERY_S`), so that a sample
  spans about as much of the charge as a relay's hour: 3600 s × 6.41 /
  35.4 = 652 s, rounded. A day is about 144 samples against the hour's
  24; the log holds 14 days of them. Each is marked `bench=1`, flag bit
  3, and `scripts/discharge.py` takes a run of them as one mode at
  35.4 mA, so the fit does not depend on the current.

What the faster discharge changes: the cell's voltage under load sits
below its voltage at rest by its resistance times the current, so a
node at a relay's lighter load reads some 10 to 20 mV higher than the
bench at the same charge, about 1 to 2 % of it between the levels, which
the calibration at full partly takes away
(`docs/discharge-2026-11-11.md`). The last readings before the
board's 3.3 V regulator drops out and the node stops mark where this
board's charge truly ends. The drain the core learns meanwhile, a
relay's at 35.4 mA, is kept in the stored record (roadmap D169), so a
node image after the bench shows too little time left until its
average has moved back, over days.

## Risks

- **The oscillator's start on a cold board is unmeasured.** The search
  at boot and the step up on every start error in use follow it wherever
  it goes, up to 4 ms; until the flag clears, the chip runs on a clock
  still settling for a few dB at the start of each frame (roadmap D88).
- **The reading inside a CAD is undocumented.** The boot self-check
  guards it on one channel at one moment; a chip whose reading inside a
  CAD drifts from its reading in receive later would mis-set the busy
  verdict by the drift (roadmap D88).
- The CAD parameters are fixed in the driver (8 symbols, detection peak
  SF + 13, minimum 10). Tuning them means patching it.
- The sync word is 0x1424, the conventional private LoRa word, which other
  private networks also use. Their frames would reach the console, and
  bark's decoder rejects them by content. A bark-specific word is an open
  choice.
- The driver is a copy of a moving upstream; an update must be reviewed and
  our changes reapplied.

## Log

What a host sees on the port, the device's IDs, the lines' form and the ring they
wait in, is `docs/usb.md`; this section is how to read it. On Linux the port is
`/dev/ttyACM0` (or the next free number; `dmesg | tail` says which) and, by board,
`/dev/serial/by-id/usb-bark_bark_T-Echo_<id>-if00`.

CDC-ACM is a USB bulk pipe: the baud rate, parity and stop bits a terminal
sets are ignored, so any value works. Linux reads the port only while a
program holds it open, so the lines logged before that wait in the
firmware's ring (the banner is always there), and once it fills, newer
lines are dropped until the port is read (`docs/usb.md`).

```
picocom /dev/ttyACM0          # exit with C-a C-x
# or
screen /dev/ttyACM0           # exit with C-a k
# or, read-only
cat /dev/ttyACM0
```

Linux raises DTR when a tty is opened, so all three work, and the kernel
hands over bytes only while something holds the port open: whatever opens
it first takes the waiting boot lines, so a `stty` run before the reader
takes them into nothing. Set the line and read it in one open, as in
`( stty 115200 raw -echo <&3; cat <&3 ) 3<>/dev/ttyACM0`. Until `-echo`
takes hold, the kernel echoes what the board sends back into its console,
so a port opened just as the board boots can leave stray text on the
console's line: type a bare Enter before the first command.
`scripts/image.py stage` does so itself. Your user needs to be in the
`dialout` group (or `uucp`, depending on the distribution).

A line reaches the host whole or not at all (`parts/src/usb_log.rs`,
`bark_driver::record`). The logger formats each record into one line
buffer, then copies it into the ring only if the ring has room for all
of it; otherwise it drops the whole record and counts it, and once a
minute logs the count as one line, `log: N records dropped`, so a loss
is seen. Copied in pieces as it was formatted, a record would lose its
tail when the ring filled part way and the next record would join the
stump, a line missing and two merged, which `scripts/image.py stage`
cannot read. The console's echoes and answers take the same path.

The line buffer is 638 bytes, the longest line the firmware writes: the
console's report of a received frame of 255 bytes in hex, with its time
and fields. A longer line is cut and ends in `...`.

Nothing waits on the log, and it masks interrupts for at most one
64-byte copy. The buffer is held by a lock that masks nothing, which is
enough because every task logs from thread mode, one poll at a time; a
record logged from an interrupt, or while another record is being
formatted, is dropped and counted rather than waited for. So the record
in the buffer is the ring's only writer: the room it found only grows
while it goes in, and it goes in 64 bytes, one USB packet, at a time,
each copy inside a critical section of its own.

Every 10 s the node logs one line of counts since boot, `driver ...`,
whose fields are, in order:

| Field | Counts |
|---|---|
| `events` | events handed to the core |
| `frames` | frames received with a good CRC |
| `failed` | packets that began and gave no frame: `failed_header`, the header's CRC failed; `failed_crc`, the payload's; `failed_timeout`, none ended |
| `held` | listen-before-talk checks held back for a reception under way |
| `radio_errors` | radio operations that failed |
| `recoveries` | times the radio was brought back as at boot because every channel read busy (Radio driver, above) |
| `sniffs` | starts of duty-cycled receive |
| `longest_handle_us` | the core's longest step |
| `longest_away_us` | the longest the loop was away from a radio left listening |
| `empty_readies`, `own_readies` | wakes of the loop that gave the driver nothing, and those for the application's own turn |
| `stuck_wakeups` | wakeups the core still asked for once it had handled them, each held back a second (`bark_driver::STUCK_WAKEUP_HOLD`); any is a fault of the core |
| `resets`, `configured` | radio resets after the one at boot, and times the whole configuration was sent |
| `cold_starts`, `tcxo_us`, `tcxo_errors` | starts of the oscillator from cold, their delay now and the starts that failed |
| `restarts`, `restart_us`, `restart_errors` | the same of its restarts within a millisecond of stopping |
| `lost_move`, `lost_check`, `lost_tx`, `lost_sniff` | frames the receiver had ended and the driver had not read when it left the receive, lost: for another channel or a fresh start, for a check, for a transmission, and at a duty cycle's end |
| `stack_used` | the stack's high-water mark, bytes |
| `unserved` | pieces of an image the node could not read to send |
| `fixes`, `fixes_no_cn0` | GPS fixes since boot that passed the C/N0 check, and of them those whose satellites used reported no C/N0, which the check cannot judge and so passes (spec "Position") |
| `update` | the update over the mesh (Updates, above) |

then, once the node knows the time, `utc_s`, `offset_min` and `from`,
and on battery `battery_left_min` and the two drains learned,
`drain_relay` and `drain_sleepy`, in ten-thousandths of a percent of
the cell an hour (Display, above).
