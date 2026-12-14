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

## 2. The watchdog fed from the node's loop (D304)

| | was | to be |
|---|---|---|
| who feeds it | a task of its own, every 300 s | the node's loop, after each step |
| a step's wait | unbounded, when the core asks for no wakeup and nothing comes | at most `bark_driver::MAX_WAIT`, 60 s, the battery's period |
| the timeout | 600 s, the trial's | the same: a trial needs it and a running watchdog cannot change |
| a node whose loop stops, its tasks running | never reset | reset within 600 s |
| a boot whose radio fails | fed for ever if it started its watchdog | reset after 600 s, and the radio tried again |
| the console | a task feeds it | the same |
| the loader's swap | fed at each flash operation | the same |

Done: the firmware's README (Hangs and faults, Bench build), the driver, the
firmware, the bench build's `stall` and `bench/d253-hang.toml`, tests in
`bark-driver` and `bark-fw/logic` (`watchdog`).

## 3. A time limit on a link neither paired nor pairing (D305)

| | was | to be |
|---|---|---|
| a guest's link on a public node | ends 30 s after it began | the same |
| a link that never pairs on a private node | kept while in reach | ends 30 s after it began |
| a link pairing | bounded by the Security Manager's 30 s between messages, which restarts at each | ends if not paired 60 s after its code was shown |
| a link whose pairing failed, on a private node | kept | ends once its 30 s have passed |
| a paired phone's link, before it encrypts | 30 s on a public node, kept on a private one | 30 s on either |
| the app | tells a pairing not completed as not paired, a link ended as ended | the same; no sentence of its copy becomes false |

Done: the specification (`phone-link.md`, Pairing and Public nodes), the
firmware's README (Phone link), the firmware, tests in `bark-fw/logic` (`link`).
