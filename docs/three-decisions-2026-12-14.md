# Three firmware decisions, 2026-12-14

The owner cleared three changes on 2026-12-14: a dead external flash at boot, the
watchdog fed from the node's loop, and a time limit on a phone link that is neither
paired nor pairing. This note holds the plan, each thing as it was and as it is to
be, and what was done. The reasons and figures are in the roadmap's rows.

## 1. A dead external flash at boot (D303)

| | was | to be |
|---|---|---|
| the chip's ID at boot | read once, by the loader on a boot with a swap and by the firmware | read up to three times, 12 ms apart (`ext_flash::TRIES`), by both |
| no chip, a swap not yet checked | cancelled; the running image boots | the same |
| no chip, a swap checked, its copy not yet in the running slot | the loader resets, every boot | the swap cancelled, its record's magic cleared; the running image boots |
| no chip, a swap whole, its swap back not yet in the slot | the loader resets, every boot | the new image boots again, on trial |
| no chip, a copy half done | the loader resets | the same: no whole image to run |
| the mailbox without the chip | opened on a ring that reads erased; every message placed, its write failed, placed again at every step | not opened; a message for the node waits in the core's inbox, which, full, refuses more |
| Home set without the chip | taken | answered 0x80, not ready |
| a phone's begin without the chip | taken, then failed at the first piece | refused 7, flash |
| the screen | no line for faults | the same; the log says `ext flash: absent` |

Done: the specification (`phone-link.md`, Settings and Updates from the phone), the
firmware's README (Updates, Flash layout), the loader, the firmware, tests in
`bark-image` (`ext_flash`, `boot`).
