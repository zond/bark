# What the read of 2026-12-14 took out of the specification

The specification states rules, formats and numbers. This file keeps, section by section and as it stood, the argument, measurement and history that a read of 2026-12-14 removed from `protocol.md`. Nothing here is a rule.

## Hardware to Heartbeat

> UF2 bootloader. The LoRa module must be the 433 MHz build.

Now: UF2 bootloader.

> ([neighbour table](#neighbour-table)); a node that knows none takes it. Only such a relay's position says where the node can be heard from: a sleepy node's is its anchor's, up to a hearing radius away, and a carried relay's is its own last fix, which a false signal may have moved as it moves this node's;

Now: ([neighbour table](#neighbour-table)); a node that knows none takes it;

> so that one on time carries none. A finer unit, down to the start's spread of 1.4 ms on the boards, would put two bytes, a block, on each slot heartbeat on time, 97 % of them and 1 % of all airtime in `review-s4-small`, or need on time set by a figure of its own, and would narrow only the early side of a watch after a late heartbeat |

Now: so that one on time carries none |

> the turn to transmit, 1.6 ms (roadmap D88); four boards measured 5.6 to 7 ms, 6.6 ms at the median (2026-12-08) |

Now: the turn to transmit, 1.6 ms (roadmap D88) |

> do not, channels 0 to 4 against 8 to 12, and there the filter is the guard. The boards measured a frame 18, 30 and 45 dB down one, two and three channels away (`docs/simulator-realism-2026-12-09.md`), 12 to 15 dB more each channel. Carried on by those steps, an extrapolation that no measurement reaches, a frame eight channels away is 105 to 120 dB down, and reaches the sensitivity only over a path loss of the 129 dB budget less that, 9 to 24 dB: less than free space gives at 1 m, 25.2 dB ([capacity and sizing](#capacity-and-sizing)), so within 0.9 m of a sender at full power, if at all. A node that near a relay takes the relay's slots eight slots off from its slot heartbeat eight channels from the node's own, until it hears the relay's next sent on its own channel: for up to 8 of every 13 slots, the slot eight channels below coming 8 slots before that one. A relay, which listens all the time, hears that next one before it expects it, and the error costs nothing. A sleepy node so near its anchor sleeps through it, watches eight slots off and misses its anchor there ([relay choice](#relay-choice)). A DATA or an ACK

Now: do not, channels 0 to 4 against 8 to 12, and there the filter is the only guard. A DATA or an ACK

> A radio may decode a frame sent on a channel nearby as if sent on its own: the channels are spaced by the bandwidth, so the frame's samples are those of one on its own channel, weaker by the filter's rejection, and the radio does not tell the two apart. A heartbeat so taken would name a slot on another channel and read its sender weaker by the rejection. So every heartbeat,

Now: A radio may decode a frame sent on a channel nearby as if sent on its own, weaker by its filter's rejection. Every heartbeat,

> ([packet formats](#packet-formats)): its sender is heard on its own channels too, so nothing is lost but the time to the next of them (roadmap D298). Channels

Now: ([packet formats](#packet-formats); roadmap D298). Channels

> round again, 13 slots later, and the reset still comes. Each skip counted follows a busy check, five or more where nothing held its checks; a working radio reads 13 slots so only where each slot's channel was busy to its lateness, or a reception or the node's own sending held each slot's checks until near it. Not applied

Now: round again, 13 slots later, and the reset still comes. Not applied

> Each burst is begun by a person. A burst costs 13 heartbeats and their answers, most where many nodes ask together, so a node's own doubt of its anchor is met by listening ([relay choice](#relay-choice)).

Now: Each burst is begun by a person; a node's own doubt of its anchor is met by listening ([relay choice](#relay-choice)).

## Neighbours to Hand-over

> Not handled: a message whose next hop, owner, parent or addressed node shares no format with the relay that holds it, or whose formats that relay does not know, may wait there and go stale, and nobody is told. Nor does the table's eviction (below) weigh formats: a newcomer that holds mail and shares none may take the place of an entry that shares one, and an entry that shares none is not the first to go. Neither can happen while every node speaks format 1 (open item O28).

Now: Not handled, and not possible while every node speaks format 1: a message that must pass a node sharing no format with the relay that holds it, and an eviction (below) that weighs no formats (open item O28).

> 1. a demoted entry: it does not answer; 2. an entry that has missed a worst-case rotation: it has fallen silent; 3. at a sleepy node, if the newcomer is a relay that holds mail: a sleepy node with an anchor. A sleepy node takes its anchor among such relays and hands its own messages to them ([a sleepy node's own message](#a-sleepy-nodes-own-message)); a sleepy neighbour with an anchor serves it only as a last resort ([next hop](#next-hop)). A relay turned away at boot leaves it with no anchor, and one with no place out of reach (roadmap D277); 4. if the newcomer is a relay that holds mail, within 50 m, the owner radius ([owner](#owner)): an entry beyond 50 m, as a relay turned away would have its messages claimed by this node (roadmap D68, D70). Failing all four it is not added: entries that work are kept (roadmap D12, D69). A relay keeps a sleepy node with an anchor until it falls silent: it is most often one of the relay's own, which the relay hears beat on its channel, and its entry tells what update it gathers ([updates over the mesh](#updates-over-the-mesh); roadmap D69, D277). A sleepy node with an anchor takes no place:

Now: 1. a demoted entry; 2. an entry that has missed a worst-case rotation; 3. at a sleepy node, if the newcomer is a relay that holds mail: a sleepy node with an anchor (roadmap D277); 4. if the newcomer is a relay that holds mail, within 50 m, the owner radius ([owner](#owner)): an entry beyond 50 m (roadmap D68, D70). Failing all four it is not added (roadmap D12, D69). A relay keeps a sleepy node with an anchor until it falls silent (roadmap D69, D277). A sleepy node with an anchor takes no place:

> such a reset takes it back, filled for no time: the reset's length has no lower bound the node can prove but after a reboot it closed for, where the clock chip measures it ([implementation notes](node.md#implementation-notes)), and there the refill so lost is regained within the longest wait, 61 s, so one rule serves every reset. A level

Now: such a reset takes it back, filled for no time. A level

> full: each may add up to 6 s to that hour. Power comes on by a person's act or by a cell's return; a supply too weak for the node's own sends may brown it out again and again, which the bench is to show (`bark-fw/README.md`, "Verified and unverified").

Now: full: each may add up to 6 s to that hour.

## The ACK to Next hop

> depth, the refill of what it lacks of that. The wait counts long, and the room may free sooner: a wait that counted each frame once brought the sender back before the queue had gone. A sender so refused

Now: depth, the refill of what it lacks of that. A sender so refused

> starts with a record made afresh, with no parent and no tried set, and is dropped here, unknown to its origin, if its search runs out. A wait lasts the refuser's flush, at most a delivery TTL, 600 s, and until a heartbeat of it or the end of its entry, 390 s later, tells the waiter: 990 s at most. The record would go only where new records come faster than 546 / 990 s = 0.55 a second; the busiest relay measured made at most 88 in ten minutes at the design rate and 319, 0.53 a second, at 64 times it (roadmap D300).

Now: starts with a record made afresh, with no parent and no tried set, and is dropped here, unknown to its origin, if its search runs out. A wait lasts the refuser's flush, at most a delivery TTL, 600 s, and until a heartbeat of it or the end of its entry, 390 s later, tells the waiter: 990 s at most, so the record goes only where new records come faster than 546 / 990 s = 0.55 a second (roadmap D300).

## Hop count

> D220, D290). 32 is measured, not derived. Nearly every text arrives within a few wrong hops, while each copy a split leaves searching ([why the search finds a path](#why-the-search-finds-a-path)) and each search for a node no relay reaches spends the whole cap. In the simulated cities of 2.8, 4 and 28 km² a cap of 32 delivers as many texts as one of 64 and spends a quarter to a half less airtime on texts. What it costs is the rare search that needs more: in a sparse mesh of 25 relays, texts to a node no chain of steady links reaches arrived after 41 to 48 wrong hops at 64 and are lost at 32. A search round a gap wider than those networks hold may need more, and a larger deployment may raise the cap by an update (roadmap D290). Nodes with different caps work together: a relay drops a message by its own cap, so a search ends at the first relay whose cap it would pass.

Now: D220, D290). 32 is measured, not derived. Nodes with different caps work together: a relay drops a message by its own cap, so a search ends at the first relay whose cap it would pass.

## node.md: the board's clock chip

> Its supply, as read from the board's schematic, comes through a diode from the nRF52840's regulated supply, with a place for a backup cell beside it, so that it counts through every reset of the MCU but a loss of power; two boards measured 2026-12-13 counted through a soft reset, the watchdog's, the reset button's on USB and on the cell alone, and a swap, and had counted since the factory (`docs/carry-all-2026-12-13.md`, "Clocks across the reset"). The node reads it to measure the time away

Now: Its supply comes through a diode from the nRF52840's regulated supply (the board's schematic), so it counts through every reset of the MCU but a loss of power (measured 2026-12-13, `docs/carry-all-2026-12-13.md`, "Clocks across the reset"). The node reads it only to measure the time away

> *An edge.* The node finds an edge of the chip's seconds by polling the seconds register: the edge lies between the start of the last poll that read the old second and the end of the first that read the new, a window of about 0.52 ms on the bench. The chip holds an increment due during a read until the read ends (PCF8563 datasheet §8.5), so a pause inside a read moves no edge out of the window. The bus yields after each byte (roadmap D218), so whatever runs meanwhile widens a poll's window; the node places the edge at the window's middle and counts half the window as its error.

Now: *An edge.* The node polls the seconds register. An edge lies between the start of the last poll that read the old second and the end of the first that read the new, about 0.52 ms on the bench; the chip holds an increment due during a read until the read ends (PCF8563 datasheet §8.5). The edge is placed at the window's middle, with half the window, `h`, as its error. (The bus's yield after each byte, roadmap D218, is stated under *What it costs*.)

> and their seconds are the ones the poll saw arrive: a pause between the poll and the read would put the edge's second one off, and a bit read wrong in the minutes or the hours the time away by a minute or more, so it takes the next edge, and with none no reading. The wait for an edge is the chip's longest plausible second and a poll, 1 005 ms: 1 s at the nominal rate, slower by both crystals' tolerance and their temperature (below), and longer by the most one second strays, doubled as `W` is; a chip that shows no edge within it

Now: their seconds are the poll's new second, and the voltage-low flag is clear; else it takes the next edge, and with none no reading. A poll waits at most 1 005 ms for an edge: 1 s, longer by both crystals' tolerance, 2 × 20 ppm, and by `D` (below), 0.14 ms; by the most one second strays from the mean, taken twice as `W` is, 3.8 ms; and by a poll, 0.52 ms; rounded up. A chip with no edge within it

> *The rate.* The chip's crystal may run far from nominal, 3 178 and 3 202 ppm fast on the two boards measured, so the node measures its rate, `k`, its own seconds per second of the chip, over as long a span as it has. At every boot it finds an edge `c0`, at its clock's `t0`; when it closes for a reboot, the first edge `c1` after it becomes about to reboot, at `t1`, most often before it takes what it keeps. Then `k = (t1 − t0) / (c1 − c0)`, over the whole time the image ran, with the error

Now: *The rate.* `k` is the node's seconds per second of the chip. At every boot the node finds an edge `c0`, at its clock's `t0`; as it closes for a reboot, the first edge `c1` after the close, at `t1`, most often before it takes what it keeps. `k = (t1 − t0) / (c1 − c0)` and

> nor where `k` is more than 2 % from a second, a check that the edges were read right, not a bound of the parts: the boards' chips ran 0.32 % fast, six times less. A short span gives a large error, which the slots' allowance then refuses; no rate is assumed.

Now: or with `k` more than 2 % from a second, a check that the edges were read right: the chips of boards 3112 and a89b ran 0.32 % fast (2026-12-13, `docs/clock-probe-2026-12-13.md`). No rate is assumed.

> `W` is the widest spread of the chip's edges about one straight line through them: 12.4 ms over 1 196 edges in 20 minutes on board 3112, and 13.1 ms over the run's second half alone (measured 2026-12-13, room temperature), taken twice, 26 ms, until more boards are measured cold and warm. It already holds the poll's windows on the bench, so adding `h1` and `h2` errs safe. `D` is how far the rate over the time away may differ from the rate over the run, as both crystals, the node's and the chip's, are 32.768 kHz tuning forks whose rate falls with the square of their distance from a turnover: at most −0.04 ppm/°C², a turnover of 20 to 30 °C (NX2012SE datasheet, MU01260; the boards' own parts are not named). From the turnover's far end to −20 °C, a roof in winter, one crystal slows by up to 0.04 × 50² = 100 ppm while the other may not, so `D` is 100 ppm, provisional until measured cold and warm. The truth lies within `m ± e`. A reboot asked for by a phone, away about half a second, gives about 27 ms; an install, away about a minute after an image that ran ten minutes, about 35 ms. Rounded so as to err safe: the shorter end down, the longer end and `e` up, to the microsecond.

Now: a table of `W`, `D` and the RC oscillator's term, each with its figure and source; then: An install, away about a minute after an image that ran ten minutes, has `e` about 35 ms, at most about 55 ms with the RC oscillator.

> `e` has one term more after a reboot under the running watchdog, which holds the node's 32.768 kHz clock on its RC oscillator through the reset: the clock runs on it until the crystal has started, about 0.25 s and at most 1 s, at up to ±2 % (nRF52840 Product Specification, LFRC, fTOL,LFRC), so `e2` errs by up to 2 % of that time, 5 ms typically and 20 ms at most, which is added to `e`. An install's `e` is then at most about 55 ms, still within the slots' allowance of 125 ms.

Now: the table's row "the RC oscillator".

> The slots' allowance ends the slots kept after a long time away on its own, as `D` and `δk` grow with `H`: `W` and the half-windows take about 26.5 ms of the 125, which leaves 98.5 ms for `(δk + D) × H`.

Now: Of the slots' allowance, 125 ms ([updates over the mesh](protocol.md#updates-over-the-mesh), the install), `W` and the half-windows take about 26.5 ms, leaving 98.5 ms for `(δk + D) × H`:

> - the boot follows a power-on or a brown-out. The chip's supply is the nRF52840's, less a diode's drop, so a sag deep enough to slow the chip's oscillator, below its 1.0 V (PCF8563 datasheet, Table 29), takes the nRF52840 below its brown-out level first; and its voltage-low flag, which trips between 0.9 V and 1.0 V, need not tell of it;

Now: - the boot follows a power-on or a brown-out: the chip's supply, the nRF52840's less a diode's drop, may have fallen below the 1.0 V its oscillator needs (PCF8563 datasheet, Table 29) without setting its voltage-low flag, which trips between 0.9 V and 1.0 V;

> - a register holds what is not a time, a digit over 9 once the bits the datasheet leaves unused are masked, or a year past 2099, which a chip the node set to 2000 does not reach in the life of a board;
> - the header holds no rate, `c1` is marked used already, as when a boot was reset during its poll and the chip may have lost a second to its bus's watchdog (PCF8563 datasheet §9.6), or `c2` is before `c1`;

Now: the same two items without their reasons.

> Otherwise it is a reading whatever the reset that came between, the reset button's included, and whatever its error: every age takes `m + e`. Only the slots and the watches ask that `e` be within the slots' allowance.

Now: Otherwise it is a reading, whatever the reset between, the reset button's included, and whatever its error. (How each use takes `m` and `e` is stated in `protocol.md`, "Updates over the mesh", the install, the time away.)

> A chip whose time had to be written, with VL or STOP set, gives no reading, and the boot does not wait for its edge. The kept state, the tables, the messages and a relay's slots, then goes back once, with the time away measured to one instant, and the node starts its radio work; a relay sends nothing in that second anyway, its first slot a random time within its interval at any other boot ([heartbeat](protocol.md#heartbeat), first slot). Every other boot finds `c0` beside the radio's work, which does not wait for it. The poll for `c1` begins as the node closes for a reboot, by a phone's ask or an install's, beside the close, so that the radio is not held. One poll runs at a time: a close asked again while one runs takes its edge, which is after this run's `c0` and so a true `c1`; a close after the node opened again polls afresh, as an older `c1` would lengthen `H`, and `e` with it by some 9 ms a minute after a ten-minute run. The reset waits for a running poll, so that it never cuts a transfer, which may cost the chip up to a second (PCF8563 datasheet §9.6): at most the wait after the taking. A poll begun at the close finds its edge within the wait and reads it in about 4 ms more, so its first try has ended by then unless the node took what it keeps within about 4 ms of the close; a second try, after reads that failed the checks, has what is left of the wait. Past it the node keeps no reading.

Now: A chip whose time had to be written, the voltage-low flag or STOP set, gives no reading, and the boot does not wait for its edge. The kept state, the tables, the messages and a relay's slots, then goes back once, with the time away measured to one instant. Every other boot finds `c0` beside the radio's work. The poll for `c1` begins at the close, by a phone's ask or an install's, beside it. One poll runs at a time: a close asked again while one runs takes its edge; a close after the node opened again polls afresh. The reset waits for a running poll, at most the wait after the taking, a second try included; past it the node keeps no reading.

> *What it costs.* The bus is driven in software, and a poll yields to other tasks between bytes but never sleeps, so the processor stays awake through it: 3 to 6 mA for up to a second, at each boot and each close for a reboot, under 2 µAh each, what a sleepy node's radio spends in about 20 s.

Now: *What it costs.* The bus is driven in software, and a poll yields between bytes (roadmap D218) but never sleeps: 3 to 6 mA for up to a second, at each boot and each close, under 2 µAh each.

> A driver starting its bus first clocks SCL nine times and sends a stop, which releases both lines whatever SCL does, so that a read a reset cut leaves the bus free.

Now: A driver starting its bus first clocks SCL nine times and sends a stop, which releases both lines whatever SCL does.
