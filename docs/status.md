# Where the work stands

One page, kept current: what is decided, what is running, what waits, and where each
thing is written down. Updated whenever something lands or a decision is taken.
Last updated 2026-12-14.

## The order of work

Each line is done (x), in work (>) or waiting ( ). A task that opens another gets it
indented under it, so the way back is plain.

- [x] 1. Make the simulator trustworthy (`docs/simulator-realism-2026-12-09.md`)
  - [x] the new model on `main`
  - [x] the measured radio figures, noise, roof relays and sited relays in the city
        scenarios (`docs/roof-relays-2026-12-10.md`)
  - [x] the indoor noise from a house measured on 2026-10-31, in a suburb
  - [x] each bench scenario run in the simulator and compared with the boards
        (`docs/bench-twins-2026-12-12.md`): every check the simulator can
        express passes; the boards' updates are 10 to 20 % slower
  - [x] frames lost between boards a hand apart, measured from the bench logs
        (`docs/radio-model-gaps-2026-12-13.md`): on a clean channel the boards
        lose under 1 % of frames, as the simulator does, so nothing is added;
        the updates' difference was a larger image. The next channel's locks
        and the sweep's deaf time differ from the simulator's, to measure apart
  - [x] needless rules removed, 2026-12-13 (`docs/five-removals-2026-12-13.md`, roadmap
        D278 to D284): one node type, no 1 s limit on a transmission, the map
        point's flag kept for a check of GPS fixes and sent with no heartbeat of
        its own, a held return counted as any return, "holds mail" defined once.
        The simulator's output is unchanged
  - [x] eight rules measured with and without (`docs/five-special-cases-2026-12-13.md`):
        four give nothing or cost deliveries (the own message's doubling hold, a
        draining relay's refusal, the flush at a first far fix, the watch three
        drifts early), three earn their place (long beats to anchorless neighbours,
        the 600 s hold, the two-rotation boot), one cannot be told. Three are
        removed (D285 the doubling hold, D287 the flush at a far fix, D286 the
        drain: a node with an image staged reboots within half a second of
        closing and carries what it holds, `docs/three-removals-2026-12-13.md`;
        shown in the simulator, and on boards with a phone 2026-12-15: the app
        said "installing version 2", the node rebooted, confirmed the version
        4 s after its start, and the app was back on it about a minute after
        the link ended; the node held no text at that reboot, so carrying one
        across is not shown on boards);
        the three-drifts watch waits for a check on boards
  - [x] a board's own noise floor with today's build, 2026-12-13
        (`docs/radio-model-gaps-2026-12-13.md`, the last section): −114 dBm on its
        cell in a metal jar, 2.5 dB over the thermal floor; a quiet room 5 dB
        over it, so the scenarios' indoor noise is not too quiet. Beside a
        computer 12 dB over, and on the computer's USB 22 dB over
  - [x] a relay's noise on USB power, 2026-12-13: on a wall charger 4 to 5 dB
        over the thermal floor, on a power bank 3 dB, as a node on its cell in
        a quiet room; the computer's USB is what costs 22 to 25 dB
  - [ ] a wall between two boards
  - [x] the bench scenario S2 run on the boards again, 2026-12-13, under today's
        anchor rules: both texts, the sleepy node's texts, its new anchor and the
        update pass. Its eighth check failed on the clean-up a node does after an
        install (it forgets its gathered copy and serves the running image), which
        is no fault; the check is narrowed, and not yet run again
  - [ ] noise measured in a flat in a city
- [>] 2. The heartbeat's timing and the sleepy node's anchor rules (roadmap D274,
      `docs/beat-timing-2026-12-08.md`)
  - [x] today's rules, the timing and the rules as built compared on the baseline
  - [x] the rules made lean: no automatic burst, a watch that widens
    - [x] measured: the watch that doubles does as well as the burst with every
          ping answered and loads the band less; threefold is worse
    - [x] looked at and left: a text sent after a beat in place of the long
          preamble; a burst for a node that moved; a person's node off the mesh
          (`docs/anchor-watch-2026-12-10.md`)
  - [x] the change written as a list (`docs/anchor-watch-2026-12-10.md`); the user's
        yes, 2026-12-10
  - [x] the specification and the code written, on the branch `anchor-watch`; every
        test passes; measured again as built, and on the scenarios of an anchor's
        restart, a group out of coverage and a mass reboot
  - [x] the specification and the code reviewed by three agents; their faults
        mended, and with the user's yes a burst changes no anchor: a silent anchor's
        text goes to a relay that answered, taken when the next watch misses
    - [x] measured again after the review's changes: deliveries a little up, the
          rest unchanged
  - [>] the faults found on the way, below
  - [x] boards and a phone: six bench scenarios (boot, line, sleepy mail, sleepy
        boot, wake, give-back) and the phone test pass; merged
  - [>] a board on the roof unit's version takes the new version over the air, on
        the desk, before the gateway is touched: it does not take it. The old
        version refused the new image's block 0 3 623 times and gave the image
        up after 29 h (2026-12-12); block 0's layout changed on 2026-12-04. How
        the roof unit and the gateway get the new version is to decide
  - [x] a text to a node with no anchor sent after its beat, not with the long
        preamble: not built. Every DATA with the long preamble to a sleepy node is
        0.7 to 1.1 % of the airtime in the city and the district, eight seeds, so
        the most it could save is that, for a wait of up to the delivery TTL
  - [>] DATA that is not received (found as DATA lost on the way to sleepy
        nodes; it is every kind of node). In the city one DATA frame in three
        is received. Measured 2026-12-10, one seed unless said:
    - [x] the cause is noise that differs between nodes. With the scenario's
          noise 47 400 s of airtime and 220 000 DATA frames; with the same
          noise at every node 17 300 s and 45 500; with none 14 100 s and
          30 600
    - [x] a fifth of the hand-overs get no frame through and take two thirds
          of the DATA airtime; in 85 % of them the receiver is too noisy to
          hear the sender, which heard the receiver well
    - [x] 1 % of the messages take two thirds of the messages' airtime: a
          sender that does not hear the ACK of a DATA that was taken hands the
          message to another relay as well, and the second copy searches for
          a destination that has the message and that few relays reach
    - [x] tried: a sender ranks a neighbour by the neighbour's noise floor, as
          if its heartbeat said it. No gain over four seeds: the search still
          tries every neighbour
    - [x] tried: a heartbeat makes a neighbour only if its strength clears
          the margin over the higher of the two nodes' noise floors, the floor
          known as if the heartbeat said it; an entry goes when its averaged
          strength is 6 dB under that. Four seeds: airtime 59 500 s to
          36 000 s, delivered 96.5 % to 95.9 %, sleepy nodes that never get an
          anchor about 50 to about 200 of 2 857, texts begun 5 % fewer.
          Testing each heartbeat alone trebles the listens for the anchor;
          removing an entry at the limit loses returns to the relay before
    - [x] that rule at four and eight times the traffic (2026-12-11): it
          delivers no more, drops more, and leaves 20 more sleepy nodes
          without an anchor. Not taken
    - [x] instead, no change on the air: a neighbour that has not answered
          gets one hand-over before it is demoted, one that has gets three.
          Four seeds: airtime 9 to 21 % less, deliveries level at the
          scenario's traffic and 2.4 % more at eight times it, the slowest
          tenth of texts faster. Cleared by the user in outline 2026-12-11;
          `docs/two-way-neighbours-2026-12-10.md` holds the list of changes
      - [x] the specification's text, on the branch `trusted-neighbours`, and
            two agents' review of it
      - [x] measured as the text states it, eight seeds at one, four and eight
            times the traffic (2026-12-12): airtime 13, 6 and 13 % less;
            delivered 0 ± 6, −30 ± 23 and +269 ± 54; dropped +2, +21 ± 5 and
            +4. The larger gain above came of an experiment that also
            lengthened the first ban. Ranking such a neighbour last without
            giving it up saves nothing; three hand-overs for a return do not
            mend the drops
      - [x] measured with such a neighbour not chosen at all once demoted
            (2026-12-12): airtime 30 to 34 % less, dropped +9, +48 and +59
      - [x] decided by the user 2026-12-12: neither is taken, today's rule
            keeps trying. To look at again with figures from a deployment
  - [x] what a person sees whose node is on an island: the text is given back to
        the app when no way out is found; fine for now (the user, 2026-12-12)
- [>] 3. The rest of the good-order plan (`docs/good-order-2026-11-29.md`)
  - [x] the simulator's code in parts (phase 7): the same output byte for byte
  - [x] the app's session in parts (phase 8)
  - [x] the app's interface against the rules: read, 28 findings
        (`docs/app-interface-2026-12-12.md`); all built but one, which
        needs the node. The day's firmware and app passed the six bench
        scenarios and the phone test on 2026-12-12; the new screens are not
        yet looked at by eye
  - [>] the specification read for special cases that the general rule would
        serve: 33 looked at, 24 to keep, 4 to remove, 5 to measure. The four, for a
        node with no place, are settled in its change
        (`docs/anchor-position-2026-12-12.md`)
  - [ ] the last read
  - [>] the image's size: 39 blocks of 40 (2026-12-12); the owner's reviewer
        goes through it once more before the release
- [ ] 4. First deployment: the checklist, the solar unit, a release on the user's word

## Decided by the user since 2026-12-08

Each is now in the specification, the code or the scenarios.

| | |
|---|---|
| 2026-12-08 | An anchor that says it is carried or sleepy is kept by no node. |
| 2026-12-08 | The measured start of a transmission, 1.59 ms, and the figures that follow from it. |
| 2026-12-09 | No protocol or implementation work rests on the simulator until it is realistic where it counts. |
| 2026-12-09 | Simulated people write rationally: they begin a chat only towards a home or a fixed node. |
| 2026-12-10 | Assume 70 % of people have a home node; the rest start chats or use bark for emergencies. |
| 2026-12-10 | A sleepy node sends a burst only at power-on, at its person's scan, and when its person sends with no anchor or in doubt of it, and a burst changes no anchor; a missed anchor is met by a watch that widens; a relay answers every ping. |
| 2026-12-10 | A fixed relay is assumed to stand where it reaches the mesh; the city scenarios have 16 roof relays per km² (`docs/roof-relays-2026-12-10.md`). |

## Open questions for the user

- The anchor rules were decided on 2026-12-10 and are built.
- Mail to a home waits for its owner's next fetch, ten a day. The user is hesitant
  about anything sent automatically; no change is proposed.

## Found on the way, to fix in step 2

| | |
|---|---|
| A sleepy node with no place that has an anchor never received duty-cycled; it listened all the time. | fixed in the core, 2026-12-12 |
| A text to an out-of-date address almost never arrives, and one to a position nobody owns wanders about 200 hops. | protocol question |
| A node with no place widened its watch through each listen for a silent anchor, without bound. | fixed in the core, 2026-12-12: the watch stayed as wide as its last ordinary one, which left out the drift of the silence. Mended in the specification with D276: after a listen that keeps a silent anchor the node keeps no watch for it, and listens a rotation in each three as a node with no timing does, about 2.1 mA (`docs/anchor-position-2026-12-12.md`); built with it, 2026-12-12 |
| The listen for a silent anchor received duty-cycled, so it heard no heartbeat. | fixed on the anchor branch |
| A strong frame one to three channels away left the receiver about 16 dB deaf until it was started again. | mended in the driver, `docs/receiver-restart-2026-12-09.md` and passed on the boards |
| While a frame 40 dB stronger is on the air one or two channels away, a weak frame is lost. | to measure at field levels; may touch the channel plan |
| The radio hears about 30 dB less in a noisy room than the simulator assumed. | to measure; goes into the simulator |
| A person's node on USB in a noisy room relays and takes an address though it does not reach the mesh: 7 to 18 % of the district's texts with 10 to 16 dB of indoor noise. | accepted for now (the user, 2026-12-12); the sender is not told, see the row on texts that wait |
| A queue held by a burst that was due and could not start asked for a wakeup already past, without end; a burst given up could leave a queued message with no wakeup. | fixed in the core, 2026-12-12; found by a simulation that never ended |
| A relay with no place took its application's message and held it until it had a place. | fixed in the core, 2026-12-12 |
| A scan the node would not make showed 5 s of "Looking" over an unchanged table. | mended 2026-12-12: the node refuses the scan's write, for want of airtime with a code of its own, and the app says so. A scan taken and given up a moment later still shows "Looking"; not yet seen on a board and a phone |
| A relay back from its own reboot takes a text before it knows its neighbours and returns it for no way. | seen in the bench twins; to look at |
| A node with a place that hears its anchor's frames but never a heartbeat that times its slots widens its watch with each listen. | rare; a rule to decide |
| A text to a node that does not reach the mesh, or to an out-of-date address, waits in the delivery queue of a relay near the address and its sender is not told: about 3 % of the district's texts over two hours, three seeds; 1 % are dropped, almost none given back. | protocol question; the hops are acknowledged and nothing end to end |
| A carried sleepy node stores no place, so after every reboot, an update over the mesh among them, it has none: it takes an anchor and sends no beat, and cannot be reached until a fix. It searches 60 s at boot and then once in 9 h, so indoors it is out of reach for hours. Shown by a test of the core; the simulator and the bench builds give every node a place and cannot show it. | a fault. The cure the owner chose: a sleepy node that knows no position beats with its anchor's short position and asks the anchor it takes for its status, whose answer carries the anchor's full position (`docs/anchor-position-2026-12-12.md`, roadmap D276). Built 2026-12-12 in the core, the firmware, the simulator and the app: in the simulator 99 of 100 such nodes rebooted under one relay have an address a mean of 127 s later, where none ever had; the hundredth was the full neighbour table below. Shown on two boards, 2026-12-13 (`bark-fw/bench/d276-no-place.toml`): a sleepy board with no place asks its relay, has the relay's place as its address, and takes a text sent there, before and after a reboot. A node stored as carried needs a walk to show |
| A sleepy node whose neighbour table is full of sleepy nodes with an anchor turns away the relay it needs: with no place it then has no anchor and is out of reach until a fix. | the cure cleared by the owner, narrowed after review to a sleepy node's table: there a relay that holds mail takes such an entry's place (`docs/relays-before-sleepers-2026-12-12.md`, roadmap D277). Built 2026-12-13: all 100 of the rebooted nodes have an anchor on five seeds, and the city, the district and the city at three times the rate deliver as before. Not on boards: a desk has too few to fill a table |
| "A node with no place searches until it has one" reads as a search without pause; the table under it and the code say one search in 9 h. node.md says the carried flag is kept; without a place it is not. | mended in the documents with D276 |
| A sleepy node that walked out of reach gives its person's text back only after 12 to 34 minutes; a burst that no node answered could give it back in seconds. Measured 2026-12-13 (`docs/burst-unanswered-2026-12-13.md`): an empty burst rarely misses a relay in reach (37 of 1 346), but the rule would give back 7.8 % of the texts written on sleepy nodes that today arrive, to tell 0.5 % sooner, and a text written just after walking out sends no burst at all. | measured; the rule as stated is not worth it; the long wait stays open |
| "Capacity and sizing" counted every frame as filling the whole domain and left the beats out. Counted where a frame is heard, the busiest listeners, relays on roofs, reach the usable share at about 32 texts a user a day against the design rate of 23; the model predicts the simulator's busy share within 6 % and the rate where its large city bends (about 2.6 times the design rate). It rests on roof noise and roof-to-roof loss that are not measured. | the section says so since 2026-12-13 (`docs/capacity-2026-12-13.md`); the 1 % longest searches carry two thirds of the text airtime: weak one-way links lose a hand-over's ACKs, both ends keep a copy, and a copy of a text already delivered searches to the wrong-hop cap (`docs/long-searches-2026-12-13.md`); 71 % of text airtime buys no delivery. Cures measured (`docs/copy-cures-2026-12-13.md`): ordering neighbours by their record never helps and halving a doubtful copy's budget loses deliveries; a wrong-hop cap of 32 cuts text airtime by a third with deliveries within the noise. The cap is 32 (D290, `docs/wrong-hop-cap-2026-12-13.md`): over the full 28 km² city text airtime halves and deliveries hold, on one seed |
| The specification did not say that a burst which is due holds hand-overs. | written, 2026-12-12 |
| A frame does not say which channel it was sent on, and a strong neighbour's heartbeat is also decoded one channel off (18 dB down on the desk): its hearer took the slot's time for the wrong channel, about 1 600 times in a simulated run of a small city. | fixed 2026-12-13 (roadmap D292, `docs/burst-timing-2026-12-13.md`): the heartbeat's layout redrawn, with the low three bits of the channel it is sent on; a heartbeat from another channel teaches no timing. None in the simulator since; not yet on boards |
| A relay's heartbeat in a burst told no timing, so a scan or a ping taught its hearer no slot. | fixed 2026-12-13 (roadmap D288); not yet on boards |
| A reboot into a new image lost four small things: a "no way found" held for a sleepy node, whose phone the carried text was from, give-backs a phone had not read, and the level of the airtime budget, which came back full after any reset. | fixed 2026-12-13 (roadmap D293, `docs/carry-all-2026-12-13.md`): all four kept; the budget's level is kept across every reset but a loss of power; a reboot asked from the app closes as an install does. On boards 2026-12-14: tables kept across a real swap, 33 records kept and 31 back. No board has yet held a text at its reboot: that is shown in the simulator and the host's tests only. Found by reading 2026-12-15 and mended the same day: slots left from one reboot could be put back again after a later one, which sent a text twice; the region now holds only what a reset would put back. Not yet on boards |
| A relay whose channel was busy at its slot's three checks skipped that heartbeat, though the slot's hearers listen for most of a second: in simulated runs 0.1 to 2 % of slot heartbeats were lost so. | fixed 2026-12-14 (roadmap D291, `docs/late-heartbeat-2026-12-13.md`): the relay checks on until the heartbeat could no longer start within the lateness, and a skip says what held it; not yet on boards |
| A sleepy node that rebooted took its stored relay again without hearing it, and could wait on a relay that had gone. | fixed 2026-12-14 (roadmap D289, `docs/reboot-anchor-2026-12-13.md`): it listens up to 390 s for the relay's timed heartbeat and else takes the strongest relay it heard, but after a reboot it closed for whose time away the clock chip measured closely enough, when it keeps watching for the relay as before (D294); not yet on boards |
| A node did not know how long a reboot into a new image lasted, so a relay drew its heartbeat slots afresh and a sleepy node listened for its relay after every update: 1 851 to 1 925 relay changes per 1 000 sleepy node-hours in a simulated district where every node installs. | fixed 2026-12-14 (roadmap D294, `docs/carry-all-2026-12-13.md`): the board's clock chip measures the time away; a relay keeps its slots and a sleepy node its watches, 831 to 880 relay changes in the same runs. Bench trials owed: long runs of the chip's edges cold and warm, and the kept slots' scenario. **Found 2026-12-15:** each byte clocked on the chip's bus puts its count ahead, so the search for an edge, up to a second of reads, read the time away long by up to about 76 ms on one board while the node stated about 35 ms. Built 2026-12-15 (roadmap D306, `docs/clock-reads-2026-12-15.md`): a search with some 50 reads, and the bytes counted in the error, about 17 ms after an install; two installs on one board the same day put the node's time away, stated to 16 ms either way, within 4 ms of the host's; an install over the mesh under traffic on four boards, 2026-12-15, gave the relay its three neighbours back aged by 52 967 to 53 002 ms where the host saw 52 975 ms, and every text arrived, 447 and 460 each way; that run does not log whether the relay's slots were the kept ones, and it held no text at the reboot, so neither is shown on boards; boards cold and warm are owed |
| A mailbox reply lost on its way, or given back for no way, was gone: the home cleared an item's mark as it handed the reply over. 20 and 91 items in `s4-capacity` against some 1 600 fetches. | built 2026-12-14 (roadmap D296, `docs/floor-and-fetch-2026-12-14.md`): a fetch says which places of the round before came, and only those are cleared; an item reply carries a 4-byte check naming its round; the app takes a payload once by a hash and keeps what does not open. In the core, the simulator and the app, with tests; not yet run on boards or a phone |
| Nothing on the air said which formats a node no longer speaks, so no packet format could ever be dropped. | built 2026-12-14 (roadmap D295, `docs/format-byte-2026-12-14.md`): a heartbeat's second byte says the newest format and how many older; a neighbour that shares none is in the table but not live, no next hop or anchor and asked nothing; Neighbours shows each side's byte, link version 3, and the app says which side needs an update. Every node still sends 1, and the simulator's output is unchanged on three seeds of `review-s4-small`. In the core, the link, the firmware, the CLI and the app, with tests; not yet on boards or a phone. Messages for a node that shares no format: open item O28 |
| A sleepy node back from an update that kept its watches took its relay for missed until it heard it again, up to 195 s: its own message began a burst and went to another relay, and its status left the relay out of the heard count. 14 to 18 of 44 to 52 own messages a seed began a burst in a simulated district where every node installs. | built 2026-12-14 (roadmap D297, `docs/kept-watch-trust-2026-12-14.md`): the first watch is widened as before but counts no miss; 1 to 5 bursts a seed, deliveries within the noise. Not yet on boards |
| The simulator built for speed does not notice a wakeup that changes nothing: it runs for ever. | simulator: a guard |
| An owner cannot see whether a node reaches the greater mesh or only a neighbour that reaches nothing. | the app and the screen, later |
| A second phone's begin of an update that the node refused wiped the first phone's upload, and the first phone said another phone had begun updating. | fixed 2026-12-14 on `begin-checked-first` (roadmap D299): the node checks a begin before it forgets the image staged before |
| The check of a GPS fix against the relays a node knows counted every entry of its neighbour table: sleepy nodes, whose position is their anchor's, carried relays, whose position is their own fix, and entries expired but not yet removed. | fixed 2026-12-14 on `position-update-mends`: only relays that hold mail and have not expired count, as spec "Position" now says; tests of the core for each kind left out. The simulator's `[gps] checks` runs the same check; not measured, not yet on boards |
| A frame the radio has ended and the driver has not read when it leaves the receive, for another channel, a check, a transmission or a duty cycle's end, is lost. Told after, `Received` would need the frame's true end time, which the driver does not have once it has moved on. | counted since 2026-12-14 (roadmap D298): the `driver` line's `lost_move`, `lost_check`, `lost_tx`, `lost_sniff`; to read on the boards before deciding whether keeping such a frame is worth it |
| A heartbeat taken from the next channel started an entry for its sender with a level 18 to 45 dB too low, 121 to 356 a run in the district scenarios with the next channel's model on, and needed a flag through the anchor's listen, its watches and the update's run. | fixed 2026-12-14 on `off-channel-dropped` (roadmap D298, `docs/off-channel-dropped-2026-12-14.md`): such a heartbeat is rejected whole; not yet on boards |
| A node whose external flash stopped answering during an update reset in its loader at every boot, and one whose flash was dead at boot placed each message for it in a mailbox it could not write, again at every step. | built 2026-12-14 on `fw-three-decisions` (roadmap D303): the chip is asked three times; without it the loader boots the image the internal flash holds whole, and the node runs with no mailbox and no update from a phone, refusing both honestly. Not yet on boards. **Open, found by reading 2026-12-15:** (1) such a node took a message for its phones in place of one held ten minutes, which nobody was told: built 2026-12-16 on `inbox-keeps` (roadmap D307, `docs/inbox-keeps-2026-12-15.md`): a full inbox refuses; the firmware tells the core its application takes no messages without the chip at boot and from the first item it fails to write, and the core then refuses every message for the node from the first and gives a phone's text to the node itself back at once; a message set aside takes the first place before a message from the air. Its neighbours offering it a message about once a ban without end is accepted until measured in the field. In the core, the simulator and the firmware, with tests; not yet on boards or a phone; (2) a chip that goes silent in the middle of a swap reads as zeros, which the loader takes for success, and the node then boots a spoiled image until a person copies a new one by USB: built 2026-12-16 on `chip-hash` (roadmap D308, `docs/chip-silent-2026-12-15.md`), the loader frozen: the driver asks the chip's ID after every operation and reads back its writes; the loader hashes the slot before starting any image a swap or swap back placed, cancels a swap whose chip fails before the first copy, spaces its tries up to 21.3 h, and the firmware stages a refused image again only after 21.3 h. On boards: two rail soaks of 200 rounds each passed (9654, an earlier build; 3112, the frozen loader), and a node image of 599 888 B installed in 65.1 s three times; the boards' chips kept their supply through every drop, so no board has met a real fault of its chip: the cancelled swap, the day's wait and the thinned retries of the loader and the store are tested on the host only. A copy gone wrong in a swap back still leaves the node to a person; (3) a reboot asked from a phone is not refused without the chip and loses what the node held; (4) nothing tells a phone that the chip is gone: built 2026-12-16 (roadmap D309, D311, `docs/chip-fault-sign-2026-12-15.md`): Node's `faults` bit 0 says the flash does not work, at boot or from the first item not written; the app says so under the node, offers no home there and calls no home removed; a linked phone learns it at the next change of its records or its next link. Not yet on boards or a phone |
| The watchdog was fed by a task of its own, so a node whose loop waited for ever, its other tasks running, was never reset. | built 2026-12-14 on `fw-three-decisions` (roadmap D304): the loop feeds it after each step, and a step waits at most a minute; the bench's `stall` and `bench/d253-hang.toml` show it. On a board 2026-12-14: with its loop stalled and its other tasks running, the watchdog reset it 603 s later |
| On a private node a phone that never paired kept its link while in reach, and a pairing that sent its messages slowly held one for minutes on any node: strangers could keep paired phones out. | built 2026-12-14 on `fw-three-decisions` (roadmap D305): a link neither paired nor pairing ends after 30 s on any node, one pairing 60 s after its code. On boards 2026-12-14: a link that did not pair, to a public node, ended after 30.0 s, and a paired phone's link stayed. A private node runs the same code, by reading 2026-12-15; the 60 s limit of a pairing is shown by the host's tests and reading only, the longest link without a pairing some 90 s. Not seen on boards: a link cut in the middle of a pairing |
| The node took the time of day from every fix with a position, before the C/N0 check and the check against the relays it knows. A fix whose satellites report no C/N0 passes the C/N0 check. | built 2026-12-14 on `utc-from-accepted-fix` (roadmap D301): the time comes only from a fix the driver accepts. Fixes with no C/N0 are counted in the `driver` line (`fixes_no_cn0`), for the owner to decide on with the boards' figures |
| The boards' 32.768 kHz crystals were taken to be within 20 ppm; against a host kept by NTP every board measured runs 75 to 135 ppm fast, 2026-12-13 to 15, alike from board to board (within 26 ppm over long runs). | fixed 2026-12-15: the clock chip's search, the one place that took 20 ppm, takes each crystal to 250 ppm, the bound the rest of the firmware already used. The core lets two nodes' clocks part by 200 ppm: a board at −20 °C against one indoors parts by some 160 ppm, by the crystal's datasheet curve, and the bound is reached near −30 °C. Not measured cold |

## Branches

| branch | holds | state |
|---|---|---|
| `main` | the released line | green |
| `beat-timing` | D274 part one, the driver's log order, the measured figures | waits for step 2 |
| `trusted-neighbours` | a change to the specification: a neighbour that has not answered is demoted after one failed hand-over | not taken (2026-12-12); kept for its text |
| `bt-c` | D274 part two, the anchor rules as built and reviewed | parked until step 1 is done |

## Boards

| board | runs | for |
|---|---|---|
| b41e, c367, a89b | the measurement console | radio measurements |
| 3112 | the survey build, in a tin | the weak sender |
| the roof unit and its gateway | the released firmware | the solar test; not to be disturbed |
