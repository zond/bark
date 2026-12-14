# bark protocol: the host on USB

**Status:** live specification, the part a node and a computer on its USB port must
agree on. The radio is `protocol.md`, the phone is `phone-link.md`. It states what
the host sees and may send; how to build, flash and read a board is
`bark-fw/README.md`.

A node needs no host. With one, it shows a serial port that carries its log, and it
can be told to restart into the board's bootloader, which takes a new image.

## The USB device

| | |
|---|---|
| IDs | vendor `1209`, product `0001`: a pid.codes test ID, not for a device that leaves the project (`bark-fw/parts/src/usb.rs`) |
| serial number | the node's ID, twelve hex digits ([node identity](protocol.md#node-identity)) |
| class | one CDC-ACM serial port |
| on Linux | `/dev/serial/by-id/usb-bark_bark_T-Echo_<id>-if00` |

## The serial port

The port is a bulk pipe: the rate, parity and stop bits a host sets change nothing,
but for one rate ([into the bootloader](#into-the-bootloader)).

The node writes its log once the host has configured the device. A host that reads
only while the port is open, as Linux does, finds the lines logged before that
waiting in a ring of 4 KiB, 8 KiB in the bench build, the first lines of the boot
among them; once the ring is full, newer lines are dropped until it is read.

## The log's lines

| | |
|---|---|
| a line | `[seconds.millis LEVEL] message`, the time since boot, the seconds right-aligned in six places, the level left-aligned in five |
| its end | CR LF |
| the longest | 638 bytes; a longer one is cut and ends in `...` |
| whole or not at all | a line that does not fit the ring whole is dropped whole and counted, as is one logged from an interrupt or while another is being formatted |
| a loss | once a minute, if any were dropped: `log: N records dropped` |

What the lines say is the firmware's to change and is listed where it is logged
(`bark-fw/README.md`, "Log"). A release node reads nothing the host types.

## Into the bootloader

A host that sets the port to 1 200 baud asks the node to reset into the board's
bootloader, as a double tap of its reset button does. No other rate does.

The bootloader is the board's own (0.6.1 on the boards bought): it shows a drive
named `TECHOBOOT` and writes a UF2 file copied to it into the flash below
`0xEA000`, then restarts the board (`bark-image/src/layout.rs`). A node's stored
state and its record of images it gave up lie above that address, so a copy leaves
them.

The UF2 a node takes carries the family ID of the nRF52840, `0xADA52840`, with the
flag that says so, and writes the loader from `0x01000` or the image from the
running slot's start, up to the page that ends at `0xEA000`
(`bark-fw/scripts/uf2.py`, which makes it from the layout).

## A host's commands

Two builds read lines from the host, and no release is either:

| build | reads | where its commands are listed |
|---|---|---|
| the bench build | commands for the acceptance tests | `bark-fw/README.md`, "Bench build" |
| the console | commands that measure the radio and stage an image | `bark-fw/README.md`, "Console" |

The console echoes each line it reads as `> line`; the bench build echoes nothing.
