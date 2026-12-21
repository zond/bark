# Simulator design

**Status:** 2026-10-24. The simulator in `bark-sim` as it is. Spec references are to
`protocol.md`.

## 1. Purpose

Answer, before and after hardware exists:

1. Does the protocol work as specified: discovery within one rotation, greedy forwarding with depth-first search (DFS) around gaps, a sleepy node's anchor and delivery, channel selection that converges and does not oscillate?
2. What is the capacity in a realistic city deployment, and where does it bind first: channel busy fraction, per-relay 10% duty cycle, delivery queue, neighbour table?
3. Which values for the open thresholds (O3, O4) and which unknown radio parameters (adjacent-channel rejection, hearing radius, SF5 sensitivity) change the answer?

Non-goals: BLE, the app, encryption, GPS signals (only how long a search runs is modelled), battery chemistry.

## 2. What the user supplies

A **scenario**:

- **Nodes.** Each has a position (metres on a local grid; the simulator converts to the 51-bit WGS-84 wire form around a chosen origin so the real codec runs), the power it boots on, which the simulator reports to its core at boot (external power, a relay; battery, a sleepy node), and for relays whether it is rooftop or windowsill (affects nothing in the protocol, only the link generator). Nodes can be placed one by one, on a lattice with jitter, or by density per km². A placement of people's nodes by density can make a share of them relays (`relay_share`), as a person's node is while it is on USB power: drawn apart from the positions, so the people stand where they would with none. These relays stay people: they send and receive texts like the sleepy nodes and may walk or ride, but they do not go dark and are switched on in the people's window.
- **Links.** A sparse pairwise receive-power table `rx_dbm[a][b]`: the power at b when a transmits at its configured transmit power. This is the primary interface. Only pairs that can interact are stored: a pair whose receive power is below sensitivity minus an interference margin (a parameter; a signal too weak to decode still adds to the noise) has no entry and never meets in the event loop. Generators fill the table in: log-distance path loss with a chosen exponent, a rooftop-to-rooftop bonus, a smaller one between a rooftop and a node outdoors, which has the clutter at one end only (`rooftop_outdoor_bonus_db`), indoor wall penetration loss per node, optional shadow-fading noise with a seed; each generator takes a cut-off distance from its own parameters so it never evaluates the full N² (20k sleepy nodes would otherwise mean 4×10⁸ entries). A scenario can instead give the table pair by pair (`model = "table"`), so field measurements can replace the model; absent pairs are out of range.
- **Per-channel and time-varying links.** Each stored pair carries one base value plus a per-channel offset that evolves in time, so the table is really `rx_dbm[a][b][channel](t)`. Path loss is the same on all 13 channels: the band spans 1.74 MHz, 0.035 dB of free-space difference end to end. What differs per channel is multipath fading, which varies with frequency once channels are further apart than the coherence bandwidth (hundreds of kHz to a few MHz in a city), and the antenna match of a cheap whip, which can tilt a few dB across the band per node. Fading changes over time as people, vehicles and the node itself move. Default generator: a per-pair, per-channel Gauss-Markov offset with a standard deviation of a few dB and a correlation time of seconds to minutes, seeded; static nodes get a slower process than moving ones. The offsets are why a relay hears a neighbour's heartbeat on channel 3 and misses it on channel 9, and why a quiet home channel becomes busy without any new transmitter; they exercise the move rule (spec "Channel moves"), the neighbour-table expiry and the per-hop retry logic. Interferers (below) are the other, larger source of per-channel difference. A table given pair by pair may give one value per pair or one per channel; the time process is applied on top in either case unless disabled.
- **Interferers.** Per channel, foreign busy sources (key fobs, LPD433 handhelds): a position, a power, and an on/off process. Signal strength readings (RSSI) always see them; channel activity detection (CAD) sees them only if they are LoRa (a flag).
- **Traffic.** Message arrival as a Poisson process per sleepy node with a rate, a payload-length distribution, and a destination distribution (uniform, or distance-biased so most texts are local). A share of the sleepy nodes may walk (§3.7). Sleepy nodes also have an availability process: dark periods (pocket, basement, metro) in which they are out of radio reach; their people write as before, and the text waits for a way out.
- **Contacts** (`kind = "contacts"`; `contacts.rs`). Each person has up to `contacts` contacts, drawn once from the run's seed: `near` among the people placed within `near_m`, the rest anywhere, each with room for another; being a contact is mutual. A person has turns as a Poisson process at `per_person_per_hour`, and at each begins a text to a contact drawn uniformly unless a draw from their stream falls under the share of replies among the texts written in the run so far, counted in the order of the events, so that texts begun and replies keep the rate and a run stays a function of its seed; and answers a text when it has it with the chance `reply_share`, a time drawn uniformly within `reply_after_s` later. A person makes their card once their node, told its power, has kept one anchor, or relayed, for `card_after_s` without a break, and no earlier than the settle time; a pair hold each other's once both are made. It has their node's address as it was then, which counts as fixed if the node was a relay not carried, as its status says, and their home if they have one. A text carries its sender's address as it was when they wrote it. A contact has one place they were last known at, from the card's node or their latest text, timed from when it was written; under every rule below a place under a minute old is used (`bark-app` `contacts.dart` `Contact.fresh`). With `begin = "stable"`, the default, a person begins a text only to a contact whose card gives a stable address, their home or their fixed node, and a reply goes to the address its text carried while the text is under `fresh_s` old, else to the stable address, else nowhere, counted. With `"app"`, as the app does (`contacts.dart` `towards`, `unasked`; roadmap D162): with no place known, the home; with no home, the place whatever its age; else the home. With `"any"`: the home, else the place. A contact drawn that the person may not write to is counted and another drawn among those they may; a person with none begins nothing then, counted. `hold_rate = "able"`, the default, holds the rate for each person who can begin a text; `"all"` passes the turn of one who can begin to nobody to another, drawn at random, who can, so that the whole scenario's rate is met: a capacity run's choice. A person whose home is their own node reads its texts at once. Every text is laid out as a boxed payload (phone-link.md, "The payload"), carrying its sender's address as its node gives it then, to the scenario's length; it is not encrypted, as no node opens it, and the first four bytes of its `siv` carry the simulator's tag. The summary counts the texts begun and the replies, the texts a person writes an hour after the settle time beside the scenario's rate, those not begun or not answered for want of a stable address, the people no contact can begin to, and the realised rate per person who could begin; and, for texts begun and replies apart, those sent to an address that was no longer the destination's, by how old the address was, and what became of them. With `[homes_of_people] share` above 0 that share of the people, drawn from the run's seed, each take as their home (spec "Mailbox") the nearest fixed relay within `within_m` that has a record of its eight free: a node placed as a relay, a person's node that relays all the time, never walked, driven or unplugged, as a second node left at home, or a home node placed for them: with `people_per_node` above 0, a fixed relay indoors at a person's position, drawn from the run's seed, for every that many homed people, less the people's relays expected to stay fixed; the home keeps a record for them with a mailbox key of their own and their recipient tag there, as the owner's add makes one, in the node's real mailbox (`homes.rs`). A text to a homed person goes to their home, whose ring keeps it: that is its delivery in the summary's first lines. The person fetches at the times of a Poisson process of mean `fetch_every_s`: the fetch, sealed as the app seals one with the address of their node then, waits in their application's place behind a text, and the home answers it by its own code; their node opens the summary and the items under its latest rounds, and the person reads each text there, learning its sender's address, and may answer it. The summary's first line gives the delivered share as "reached the home or the person" and "reached the person"; the lines under it give the texts a delivery TTL before the end by where they were sent, a home, a fixed node, a sleepy node at its address, an out-of-date address, each with the shares within 60, 300 and 600 s, those not delivered by where they are held at the end, and the realised rate; it gives the homed people, the texts kept, read and not read, and the fetches sent, answered, the items they carried and lost on the way back, the time from a fetch to its last item, and the airtime of fetches and replies. The periodic flows, the texts of scripted boots and Poisson traffic have no contacts, and are handed the destination's address as of the moment they are written. With `[places] none` above 0 that share of the sleepy nodes placed indoors boots with no place (spec "Position"), as a board whose person set no point on the map: its core is built unplaced, and it has a place once a fix is handed to it, which a walker gets under the sky (§3.8, GPS searches). A node with no place tells its phone no address (phone-link.md, "Status"), so nobody is given one for it; the summary counts these people, and the texts they wrote, apart.
- **Noise.** Each node's radio environment (`[noise]`): how far the noise it hears sits above the thermal floor, as one random variable per node, drawn once from the run's seed. A node's rise is a normal of `sigma_db` about the mean for the site it is placed at (`indoor_mean_db`, `outdoor_mean_db`, `rooftop_mean_db`, each `mean_db` when not given), kept between 0 and three standard deviations above that mean; each of its channels adds an offset drawn once, a normal of `channel_sigma_db`, and the sum is never below 0. It stands for the foreign transmitters and electrical noise a place has all the time, as the interferers stand for those that come and go. A node's reception (§3.3), its sensitivity, its RSSI readings and so its busy estimate (§3.4, §3.5), and an observer's busy threshold use that node's noise on that channel; the link table's cut-off stays against the thermal floor, so that no link a quiet node could use is left out. Everything 0, the default, is the thermal floor everywhere: the figures are to come from the boards' sweeps.
- **Siting.** With `[siting]`, a fixed relay is put where it reaches the mesh, as its owner would put it (`siting.rs`). The rule holds for the relays placed by density and the home nodes placed for people, not for a relay placed at a point or on a lattice, nor for people's own nodes. Such a relay is joined to another by a link that both ends hear with `margin_db` to spare over their own sensitivity, noise included, before fading. One that is not joined to the largest group of them is drawn again, in its rectangle or at another person's position, with a new draw of its own noise, up to `tries` places (10); one that finds none is left out of the run. The summary gives the relays the rule held for, those drawn again, the draws and those left out (`sited`): a run where many are left out says that the place has too few relays for a home node to be worth putting up. Without `[siting]`, the default, every node stays where it was first drawn, as a scenario that studies separate groups needs.
- **Radio parameters.** Everything the firmware will measure in Phase 2, with the datasheet value as default: SF5 sensitivity, noise floor, co-channel capture threshold, adjacent-channel rejection at ±1 and ±2 channels, CAD duration, miss probability and probability of seeing a preamble where none is, retune time, transmit/receive turnaround, sweep schedule.
- **Protocol parameters.** The O3 thresholds, table sizes, intervals; defaults from the design.
- **Run.** Duration, seed, which metrics to log and at what cadence.

## 3. Model

### 3.1 Time and events

Discrete-event, microsecond resolution, single-threaded, deterministic for a given seed. A binary heap of `(time, sequence, event)`, and beside it one place per node for its core's timer, ordered the same way: the core sets a new timer after every event, and one it replaced is dropped rather than left in the heap. Event kinds: node timer, transmission start, transmission end at each receiver, CAD/RSSI sample result, traffic arrival, a walker's movement, interferer toggle.

### 3.2 Radio state per node

`Listening(channel)`, `Deaf(reason, until)` for retune, sweep, CAD, TX and turnaround, `Transmitting(channel, until)`. The protocol core emits actions (`Listen`, `Lbt`, `Rssi`, `Transmit`, `Sniff`; `core-interface.md` §3); the simulator applies the datasheet timings and reports results as events. A node that is not `Listening(c)` for the whole duration of a packet on `c` does not receive it. This is how sweep loss (spec "Busy estimate"), heartbeat deafness (§7) and the per-hop retune cost (spec "Hand-over") are measured rather than assumed.

### 3.3 Reception

For a transmission from a on channel c, each node b that is listening on c (or on c±1, c±2 for adjacent-channel leakage) evaluates:

1. **Signal.** `rx_dbm[a][b][c](t)`, taken at the start of the packet and held for its duration: a packet is short compared with the correlation time.
2. **Lock.** LoRa receivers lock onto the first preamble they detect. The simulator tracks, per listening node, the packet it is locked to. A second same-channel arrival during the locked packet's preamble steals the lock if it is stronger by the capture threshold (datasheet co-channel rejection: 5 dB at SF7, SF5 unlisted; the bench saw the stronger win but not by how much; parameter `capture_db`, default 5 dB); otherwise it is lost to capture. One that arrives after the preamble is lost to capture however strong, and the locked packet is lost with it unless the arrival is weaker by the harmless level, 3 dB measured at SF5 (`docs/bench-capture-2026-11-03.md`; parameter `harmless_below_db`). A frame of ours weaker by the harmless level, whenever it arrived, costs the locked packet nothing: on the bench none was lost over 111 ms overlaps.
3. **Symbol errors.** While locked, each symbol is lost with a probability that falls with its signal against noise plus interference; the packet survives if every symbol does (CR 4/5 detects errors but cannot correct them). Interference is every overlapping signal but the harmless frames of step 2: interferer bursts, frames of ours less weaker that were on the air at lock or arrived during the preamble (a case the bench has not measured), and leakage from other channels, each attenuated by the rejection for its channel offset (co-channel 0 dB, ±1 channel ACR_1, ±2 channels ACR_2; both parameters, since the datasheet only gives 60 dB at 1.5 × BW offset), and counts as noise weighted so that the capture threshold against interference alone costs what sensitivity costs against noise alone. Interference is followed as signals start and end, so only the symbols that overlap it face it. The curve is the error rate of noncoherent detection of 32 orthogonal symbols, placed so that the datasheet's reference packet (64 bytes) loses 1% at sensitivity. SF5 at 125 kHz is not in the datasheet table; default sensitivity −119 dBm, extrapolated 2.5 dB per SF step from SF7's −124 dBm. Parameter. `docs/reception-research-2026-10-15.md` gives the sources and the curve. The parameter `reception = "threshold"` replaces the curve by a line: a packet survives if it is at or above sensitivity and above its interference by the capture threshold.
4. **Loss.** A packet lost before its header ends frees the receiver. One lost later keeps it deaf, locked to garbage, until the packet's end.
5. **CRC.** Hardware CRC is assumed perfect: a packet is either delivered intact or not at all.

**Locks to a neighbouring channel** (research model, `[radio] neighbour_lock = true`, off by default). On the boards a receiver locks to frames one channel off: at strong levels on a desk a 255-byte frame on the next channel read 17 to 18 dB down, 30 dB two channels away, 45 dB three away; frames of nodes on the next channel were received 25 to 28 dB below their level on their own channel, most failing at the header or the CRC and some whole; and a wanted frame lost a fifth to a third of the frames a stronger one on the next channel overlapped, by false locks, almost none two channels away. With the model on, a frame one or two channels away is a candidate for the lock as a frame on the receiver's channel weaker by `acr1_db` or `acr2_db`: an idle receiver takes it if that level is at or above its sensitivity, and one locked takes it within the held frame's preamble if stronger by the capture threshold (step 2). What it does to a frame held past the preamble is left to the adjacent interference of step 3, which counts it already. Its end is drawn at lock: at the header, freeing the receiver, with probability `neighbour_header_fail` (default 0.9); else at the frame's end, corrupted, or whole with probability `neighbour_decode` (default 0.05), handed to the core as received on the receiver's own channel at that level. A wanted frame that arrives meanwhile meets the rules of step 2 as for any frame held. Such a lock is no candidate reception; the summary counts the locks, how they ended and the wanted frames lost to them. The figures are desk measurements at strong levels, to be repeated at field levels (`docs/simulator-realism-2026-12-09.md`, piece 5); with the model, set `acr1_db` and `acr2_db` to the measured 18 and 30 dB.

Interferers participate in steps 2 to 4 as transmitters that never carry packets. Noise in step 3, and the sensitivity it sets are the receiver's own on the channel (§2, Noise). The losses are drawn from the run's seed: each reception's draw is a function of the seed, the frame, named by its sender and the count of frames that sender has sent before it, and the receiver, so that two variants of a run share it wherever the same node sends its n-th frame to the same receiver, and comparing them on one seed measures the change rather than the luck.

### 3.4 Listen-before-talk

CAD: returns busy if any LoRa transmission on the channel at the node exceeds the node's sensitivity there, with a configurable miss probability (Semtech application note AN1200.48 gives detection rates; default 0), and with none, busy with a configurable probability of a false detection (default 0). Each check's draw is a function of the seed, the node and its count of checks, as a reception's is (§3.3). Duration per datasheet, about 2.2 ms at SF5 with 8 symbols; a listen-before-talk is one CAD with the RSSI read inside it (roadmap D88). RSSI: returns the dB sum of everything on the channel at the node, including interferers and the node's noise (§2); busy if above that noise + 6 dB. Both make the node deaf for their duration.

### 3.5 Busy estimate and sweep

The sweep (spec "Busy estimate"), one channel a second, is modelled explicitly: each reading of another channel is a retune, the dwell, the read and a retune back, and the node is deaf for all of it (`phy.rs`, the costs measured on the bench). The protocol core keeps `busy[c]` itself, so the move rule (spec "Channel moves") is the real code.

### 3.6 Airtime and duty cycle

Time on air from the SX126x datasheet formula for SF5/SF6 (6.25-symbol overhead, 12-symbol minimum preamble), computed from the actual encoded packet length. The protocol core's duty-cycle token bucket is the real code; the simulator records when it blocks forwarding.

### 3.7 Sleepy nodes

Scenario files place relays and sleepy nodes (spec "Sleepy nodes"; `role = "leaf"` in the files): a sleepy node chooses an anchor, beats on its channel and takes deliveries in the window after each beat. Between its windows its radio receives duty-cycled when its core says so (`Action::Sniff`), and takes a frame only if a window of its cycle, started at the sniff and again after each frame it takes, holds four symbols of the preamble (spec "Duty-cycled receive and the long preamble"). The time receiving duty-cycled, the time listening and the time on air give its radio current, over the time after the settle time each node was on and sleepy: a person's node relaying on USB, or off, is not counted. The summary splits the changes of anchor after the settle time, per 1000 sleepy node-hours, by cause, the first that applies: no place, walking, a walker at a stop, the old anchor sleepy, carried or off, within a boot listen of the first anchor, within two boot listens and a delivery TTL of coming back into reach, within a boot listen of a listen for the anchor, else a switch to a better margin. The person carrying it is only an availability process and a traffic source.

**Movement.** With `[movement] fraction` above 0 that share of the sleepy nodes walk, chosen from the run's seed. A walker stops indoors at a point for a time drawn from an exponential with mean `stop_s`, then walks outdoors at `speed_m_s` in a straight line in a random direction, as far as an exponential with mean `trip_m` takes it, folded back at the edges of the area the nodes were placed in, and stops again; it starts at its placed point, partway through a stop. Indoors its links have the wall loss, outdoors not. `relay_fraction` is the share of the relays placed as people that walk, a node on a power bank; other relays never move. A walking relay's address is the position its core holds. A walker's links change as it moves, so none is stored: each frame with a walker at either end works its receivers out when it reaches the air, from the same path loss and cut-off as the stored links (`walk.rs`). Their shadowing has the scenario's deviation and varies over the moving end's position, from independent draws `shadow_decorrelation_m` apart, interpolated between; their fading has the scenario's deviation and varies over time, from independent draws one correlation time apart: the scenario's at a stop, and while either end walks the coherence time of a receiver moving at walking speed, 0.423 λ / v = 0.21 s. A new stop or walk draws its fading afresh. A sleepy walker's core is handed a GPS fix, its position then, from each search it asks for (below); a walking relay's at each of its heartbeats, through the checks of `[gps]` if they are on. A table given pair by pair cannot hold a walker. An interferer reaches the nodes that stay where they were placed, and the walkers where they are when it comes on and again every 10 s while it is on, the interval at which the walkers' grids are rebuilt: a walk of 14 m, which moves the path loss of a walker 300 m away by under a decibel. Like the stored links to interferers, those to walkers have the wall at a stop and no shadowing.

**Power.** A node's role follows its power (spec "Nodes"). With `[power] walkers`, every walker's node is on battery while it walks and on USB at its stops, starting on USB at its first stop, as people charge where they stop; with `[power] fraction` above 0 that share of the people's nodes that neither walk nor ride switch from the power their placement gives them, on USB and on battery for times drawn from exponentials with means `usb_s` and `battery_s`. Each change is reported to the node's core (`Platform::Power`), or at its boot if it is off. A node on USB does not go dark. The sender learns a switching node's address from its core when it sends: its own position while it is not sleepy (`power.rs`).

**Battery.** With `[battery] on`, every node has a cell of `capacity_mah` times a share drawn from `cell`, charged at the start to a share drawn from `charge_on_usb` or `charge_on_battery` by the power it is placed with, and its core has the design's battery levels (spec "Sleepy nodes"). From the settle time on, a cell on USB charges at `charge_ma` less its load, and one on battery discharges at its radio's currents for the time it listened, received duty-cycled and transmitted (`bark_proto::sniff`), at the GPS's current while it runs, in a sleepy node's searches and while a relay's runs (`gps.rs`), and at `relay_ua` or `sleepy_ua` for the rest of the board by its role. Each `outage`, `[from, to]` after the settle time, takes USB from every node on it and gives it back at its end. Every `read_s` the driver reads each cell on battery: the reading the core's cell curve gives at its charge (`bark_proto::node::cell_mv`; spec "Sleepy nodes"), times the node's converter error, drawn within 1 ± `gain_error`, uncalibrated, and reports it to the core (`Platform::Battery`), which calibrates it. `bark-sim --battery FILE` writes a row each reading: the relays and sleepy nodes, those without an anchor, the charge of the nodes placed as relays and of the people's nodes, the turns, and the airtime by kind (`battery.rs`).

**Vehicles.** With `[vehicles] fraction` above 0 that share of the sleepy nodes that do not walk, and with `relay_fraction` that share of the relays placed as people that do not walk, ride in vehicles along one straight route, `route`, between its two ends. A rider stops indoors at a point of the route for a time drawn from an exponential with mean `stop_s`, then is driven at `speed_m_s` to a point drawn uniformly on the route, and stops again; it starts at a point drawn on the route, partway through a stop. Driven, its links are those of a walker outdoors less the vehicle's body, `loss_db` (default 9 dB, the mean car penetration loss of 3GPP TR 38.901 §7.4.3.2), and their fading changes over the coherence time at its speed, 29 ms at 10 m/s.

### 3.8 Research models

Models used to test single rules (roadmap D59, `docs/unproven-2026-10-18.md`), each off unless a scenario asks for it, so that every other run is as before.

- **Shared IDs** (`[[shared_ids]]`). `count` pairs of nodes of a `kind`, two relays, a relay and a sleepy node, or two sleepy nodes, that hear each other above sensitivity both ways (`reach = "in"`) or have no link either way (`"out"`), drawn from the run's seed among nodes that do not move, no node in two; the second takes the first's ID. With `share = false` the same pairs are drawn and only marked. The simulator's own lookups by ID, which only attribute counts, then find one of the two.
- **Dark groups** (`[[dark_groups]]`). The `count` sleepy nodes that do not move nearest a node go out of reach together at `at_s` for `for_s` seconds, whatever their own availability process says, and come back to it. With `together = true` they walk out of coverage as one group: out of reach of every other node, they stay in reach of each other on the links they had, and may originate messages, while a member's own availability does not have it dark too.
- **Reboot groups** (`[[reboot_groups]]`). The `count` sleepy nodes that do not move nearest a node reboot from `at_s`, keeping what they stored, as after a power cut to a building's chargers: by their power or reset button, so that each boot begins a burst, or with `own_reboot = true` as a reboot of their own, as into an image gathered over the mesh, which begins none (spec "Heartbeat"). Each reboots at a time drawn uniformly over `over_s` after `at_s`: by default 1 s for a power cut, as boards come up a fraction of a second apart, and 60 s for reboots of their own, as each node's gather ends at its own time; neither is measured, and `over_s = 0` gives the worst case, all at the same instant. Their applications offer no text at the reboot unless `boot_text = true`.
- **GPS faults** (`[gps]`). From `at_s`, `count` relays or sleepy nodes that do not move, drawn from the run's seed, get fixes `distance_m` off in a direction of their own (a jump) or moving away at `speed_m_s` (a drift). A relay with a fault takes a fix every second, the receiver's usual output; a sleepy node one from each search it asks for (below). With `checks = true` its driver hands a fix to the core only if it is no farther than 3 km, the longest hearing radius (spec "Physical layer"), from at least one neighbour the core keeps, or the core keeps none; whether a relay keeps its first fix is the core's to decide. The other check of spec "Position", the satellites' C/N0, is not modelled.
- **GPS error** (`[gps] error_m`, `error_correlation_s`, `relays_every_s`). With `relays_every_s` above 0 every relay, walking or not, takes a fix that often and none at its heartbeats. With `error_m` above 0 each fix of a relay is off where it is by a Gauss-Markov process on each axis, of that standard deviation and correlation time, drawn from the run's seed: a model of a receiver's wander at a windowsill, for which no figure is measured (the L76K gives 2 m CEP under open sky). Fixes are otherwise exact, and a relay that does not walk gets none, so without it a still relay never has a far fix.
- **GPS searches** (`[gps] no_sky`; `bark-sim/src/gps.rs`). A sleepy node's core asks for a search with `Action::Locate`, and ends the one under way with a `Locate` at or before now, as it does when it takes an anchor (roadmap D91); such searches are counted as ended at an anchor. A node under the sky gets its fix after the L76K's hot start, 2 s, if it had one within the four hours a satellite's broadcast orbit serves, else after its cold start, 30 s; a node that hears no sky gets none, and its search runs to the end the core gave. Under the sky are the nodes placed outdoors or on a roof and the walkers while they walk, a search under way looking again at each start and end of a walk; of the sleepy nodes indoors, and the walkers at their stops, the share `no_sky`, by default all, hears none, drawn once per node. The time each search runs after the settle time is counted at the receiver's 29 mA, the rest at its 20 µA standby, and reported next to the radio's current (`docs/gps-schedule-2026-10-25.md`). A relay's receiver runs while its core says so (`Node::gps_tracks`), all the time in the design: its time as a relay on USB and on battery, and the time its receiver ran in it, are counted alike and reported next to the radio's current of the nodes that were relays throughout, 5.8 mA listening and 32 mA transmitting. Each walk begun after the settle time by a walker that was a fixed relay when it set off is followed: how long after setting off it turned carried, if it did in the walk (`docs/relay-gps-2026-10-26.md`). With the research switch `[protocol] relay_gps` a relay's receiver may rest: then a walking relay is handed a fix at its heartbeats only while its core says the GPS runs, and otherwise one from each search, as a sleepy node; a relay that rests after running under the sky starts hot.
- **Fixed homes** (`[[homes]]`). A node keeps the channel given from its boot and never moves its home (`Switches::home_override`), for scenarios that need two nodes on one channel.
- **An interferer that appears** (`[[interferers]] from_s`). Silent until then, so that relays that have chosen their homes must move off its channel.

The summary's `research` section has what they need: the pairs, the groups and their members, the nodes with a fault and their fixes, the times relays moved their homes, the home channel of each relay once a minute, and once a minute, for walkers and riders with an anchor, whether their anchor hears them, by whether they move and how long they have stopped. Heartbeats lost at their receivers are split by why: to another frame, to a deaf receiver, below sensitivity. Where a relay had a far fix or turned carried, a sleepy node left an anchor that turned carried, or a holder delivered to its node outside the windows (roadmap D70), `research.carried` has every first far fix, every turn to carried and back with how long the run of far fixes took, the texts held at a first far fix by how their holder delivered them, deliveries by the way they went, and the frames and airtime of the flush and of deliveries to a node as a relay; the summary prints them; it is absent otherwise. With `[power]`, `research.power` has the switching nodes, every change of power and every turn of role, power back while a node relayed on battery and during the flush, the relays that left for being carried on battery and the texts they held by how they went, the heartbeats for a change of flags or position and their airtime, and the anchor changes of sleepy nodes whose anchor had turned sleepy (roadmap D71). Each message's row has the relays at its origin's and its destination's addresses, its destination's anchor, whether its origin moved, and whether it reached a node with its destination's ID that is not its destination.

## 4. Metrics

Logged per run as CSV/JSON, with the scenario and seed embedded:

- Delivery ratio and where undelivered messages were dropped, by distance bucket and hop count.
- End-to-end latency distribution (origination to the destination's ACK), split into per-hop wait, listen-before-talk backoff, retransmits, queue dwell.
- Per-channel busy fraction over time, at a chosen set of observer nodes.
- Per-relay airtime per hour, forwarded bytes, duty-cycle blocks, delivery queue depth and expiries.
- Heartbeat: time for a new node to learn all neighbours in range; neighbour table size, evictions, false expiries.
- Home-channel moves per relay per hour, and the distribution of relays per channel in a collision domain (does measurement spread load like the spec "Capacity and sizing" argument says?). Moves attributed to real interferers versus to fading alone, since the latter are a cost without a benefit.
- DFS: invocations, returns to a parent, straight-back sends, hop counts; messages dropped at the hop cap, and given back at the origin.
- A sleepy node's anchor (`bark-sim/src/checks.rs`): its listens for the anchor by why they began and by how they ended; the sleepy nodes' bursts per node and hour; its turns to anchorless mode, and how long a node out of reach took to turn so and, back in reach, to anchor again.
- Collision accounting: packets lost to capture, to a later packet past their preamble, to adjacent-channel leakage, to receiver deafness (retune, sweep, own transmission), each separately, so the spec "Busy estimate" and "Hand-over" cost arguments can be checked against numbers.

## 5. Architecture

```
bark-proto (no_std, no allocation: D8)
  node                  configuration, the node, the Core trait
  node::relay           the node: medium access, heartbeat, relay choice;
                        relay::forward the search and the owner rule,
                        relay::delivery delivery to sleepy nodes
  node::transfer        per-hop transfer
  tables                neighbours, heard, delivery queue, delivered window,
                        message records, send queue, busy estimate,
                        duty-cycle budget
  wire, position        spec "Packet formats" codecs, the position codec
  sniff                 duty-cycled receive and the long preamble

bark-sim (std)
  sim                   the engine: time, the event heap, stepping the cores,
                        the driver side of the contract, switching nodes
                        off and on
  queue, clock, ids     the heap and the wakeups, node clocks, node IDs
  radio, phy, noise     reception model (§3.3), the radio's numbers, noise
  links, walk, geo,     sparse rx_dbm table and its generator, walkers'
  siting                links, local coordinates, where fixed relays go
  scenario, rng         builder API + TOML file, the random streams
  script                the scenario's scripted events and their log
  traffic, contacts     who writes to whom and when
  app, homes            each node's application, the homes' mailboxes
  texts                 what became of each text
  anchors, checks       the sleepy nodes' anchors and their checks of them
  metrics, summary,     counters; the summary as JSON and CSV; the other
  report                files a run writes
  trace                 per-node event trace
  power, battery, gps,  what the driver gives a node besides the radio
  update, install
  boots, carried,       what a run counts for a question, each called by
  handovers, holders,   sim at named points and removable with its module
  tables, addressed,
  margin, sleepy_data,
  counts
  main                  bark-sim: run a scenario file, print a summary
```

Each part below `sim` keeps its state in one field of the simulator and its code in its own module; the engine calls it at named points, and no other part writes its state.

The core's interface is `core-interface.md`. Firmware maps its actions onto the radio's commands and one embassy timer; the simulator maps them onto heap events.

### Core tables

| module | keyed by | bound | purpose |
|---|---|---|---|
| message records | message ID (spec "Packet formats") | 649 records, least recently active given up, never one of a message held (spec "Message records") | DFS parent and tried set; recognises repeats |
| `tables::neighbours` | 6-byte node ID | 64 entries | position, channel, last-heard, `fail_count`; expire after three rotations, a sleepy node's after two beat periods |
| `tables::heard` | 6-byte node ID | 256 entries | sleepy nodes heard beating or whose own message was taken, their channel and window (spec "Heard table") |
| `tables::delivery` | message ID | 41 messages; when the queue is full, the oldest queued 10 min or longer makes way for a new one (spec "Delivery queue") | messages waiting for a sleepy node |

`relay::forward` chooses the next hop from (destination, neighbour table, message record, own position) as in spec "Next hop", and applies the owner rule of spec "Owner".

## 6. Scenario catalogue

The files in `scenarios/` are the ones the tests and the roadmap's
measurements use. Each file says in its header what it is for, and S1 to
S3 are the twins of bring-up steps 4, 5 and 3 (roadmap, Phase 2).

The city scenarios, S4 and those made from it, share a baseline
(`roof-relays-2026-12-10.md`): 16 relays per km² on roofs, 10 dB of noise
indoors, the radio figures measured on the boards, and fixed relays put
where they reach the mesh. `s4-sparse.toml` has none of it.

| File | What it is | What it checks |
|---|---|---|
| `s1-line.toml` | S1: three relays in a line, a sleepy node at each end, one sending to the other every 30 s; the middle relay is removed at 20 minutes | forwarding, ACK, delivery; every message dropped at the first relay after the removal |
| `s1b-hidden.toml` | S1 with both sleepy nodes sending to each other at the same instant every 30 s | two senders that cannot hear each other handing to the middle relay at once |
| `s2-block.toml` | S2: ten relays and eighty indoor sleepy nodes in a square kilometre for an hour | anchors, beats, delivery queue, nodes that go dark |
| `s3-interferer.toml` | S3: S2 with a foreign transmitter on channel 6 from 1800 s and three rooftop relays that all hear each other | relays move off the channel, not all at once; sleepy nodes follow their anchors |
| `corridor.toml` | five relays in a line, a sleepy node at each end, both sending every 30 s from the same instant | two flows meeting head on at every relay |
| `ring.toml` | eight relays on an octagon, a sleepy node at each, each sending to the one three relays on every 2 s | relays at their duty cap whose waiting messages could close a circle |
| `ring-install.toml` | `ring.toml` for an hour, every node rebooting into a new image, each staged at a time drawn within 40 minutes after the settle time | relays at their duty cap that go off the air for a swap; `three-removals-2026-12-13.md` |
| `mesh-burst.toml` | 25 relays at random in a 2.5 km square, a sleepy node at each; every one sends across the mesh at the same instant every 10 minutes | routing around holes; every relay meeting crossing traffic at once |
| `mesh-spread.toml` | the same mesh and flows, each sender starting at its own time; the middle relay restarts halfway | the same without the burst; routing around a relay that has lost its tables |
| `s4-capacity.toml` | S4: 28 km², 664 relays of which 448 on roofs and 4 667 home nodes placed among the people, 20 000 indoor sleepy nodes, 70 % of them homed, 23 texts per node per day, one settled hour; switched on over 10 and 30 minutes, random IDs, drifting clocks, a fifth of the people walking | capacity and where it binds; `capacity-research-2026-10-15.md`, `realism-2026-10-18.md` |
| `s4-sparse.toml` | S4 with 269 relays alone, 53 of them on roofs, no noise and a tenth of the people homed, as the relays' records allow | the sparse case, to compare with `s4-capacity.toml` |
| `strip.toml` | three S4 domains side by side, 16 km by 5.3 km, a centre of 2.6 km by 2.6 km with twice the people in the middle one, three of each person's ten contacts anywhere in the strip | texts across the city, about eight hops; where the centre binds; `realism-2026-10-18.md` |
| `dense.toml` | S4 with a quarter of the people's nodes as relays, 5712 in all | relays among the people, as on USB power; `dense-relays-2026-10-20.md` |
| `dense-movers.toml` | `dense.toml` with a fifth of the people's relays walking and the GPS checks on | relays that move; `dense-relays-2026-10-20.md`, `carried-2026-10-21.md` |
| `dense-power.toml` | `dense-movers.toml` with every walker on battery while it walks and on USB at its stops, and a fifth of the other people's nodes switching at random | a role that follows the power; `power-role-2026-10-21.md` |
| `district.toml` | a tenth of `dense-power.toml`'s city, 2.8 km² at the same densities, every node switched on at once, half an hour | the city's behaviour near and above its capacity in minutes; `district-2026-11-04.md` |
| `district-install.toml` | `district.toml` for an hour and a half, every node rebooting into a new image, each staged at a time drawn within the hour after the settle time | that nodes install at the design rate and lose nothing; `three-removals-2026-12-13.md` |
| `s4-boot.toml` | S4 with a dozen relays and a dozen sleepy nodes planted in its settled hour, and two dozen relays restarted, half with their stored state and half wiped | how soon a node switched on takes part; `fast-boot-2026-10-23.md` |
| `s4-mass-boot.toml` | S4 with every node switched on in the same second | the boot after a power cut; `fast-boot-2026-10-23.md` |
| `grid-down.toml` | S4 with every node's battery, and the grid down for four hours after an hour of the settled network | relays on battery in an outage; `battery-role-2026-10-25.md` |
| `district-x64.toml` | `district.toml` at 64 times the rate for an hour and a half | the baseline of the install run below; `update-under-load-2026-11-10.md` |
| `district-x64-install.toml` | `district-x64.toml` with every node rebooting into a new image, each staged at a time drawn within the hour after the settle time | that nodes install under load and lose nothing; `update-under-load-2026-11-10.md` |
| `dark-groups.toml` | four square kilometres at S4's densities, a relay at the centre and a building of 400 people beside it; a run adds the group that goes dark | the delivery queue while a group is dark; `unproven-2026-10-18.md` |
| `sleepy-only.toml` | sixty sleepy nodes outdoors over a square kilometre, no relay | that sleepy nodes with no relay in reach route among themselves (spec "Sleepy nodes alone"); `anchorless-2026-10-18.md` |
| `bench/*.toml` | the twins of the firmware's bench scenarios (`bark-fw/bench/`), on the desk as measured | the simulator against the boards; `bench-twins-2026-12-12.md` |

The meshes' links follow S2's model with shadowing drawn from the run's
seed, so each seed is a different mesh: some have holes, and some leave
a relay that no other reaches.

**Switch-on.** Every node is off until it is switched on, at a time
drawn from the run's seed, uniformly within a window from the start
that the scenario gives for each kind: `[boot] relays_s` for nodes that
are not sleepy and `sleepy_s` for sleepy ones. Off, a node hears
nothing, sends nothing and originates nothing; its dark spells start
at its switch-on. The run has settled `settle_s` after the last
switch-on: `settle_s` is how long one node takes to settle after its
own. S4 switches its relays on over 10 minutes and its sleepy nodes over
30 (the file argues it); both windows 0, the default, switch every node
on at once, as every measurement before roadmap D52 did.

**Node IDs.** With `ids = "random"` each node's ID is drawn from the
run's seed, as a chip's factory ID is taken to be random
(spec "Node identity"): the low 48 bits of a 64-bit draw, so two nodes in reach
share a heartbeat interval, set by the ID's last byte (spec
"Heartbeat"), at the chance rate of one pair in 256. A draw that is
zero or another node's ID is drawn again, since the simulator keys its
own tables by ID; among a domain's 20 000 nodes two would share one
about one run in a million and a half. The default, `"sequence"`, gives
node `i` the ID `(i + 1) × 0x9e3779b97f4b` modulo 2⁴⁸, an odd multiplier near
2⁴⁸ over the golden ratio, whose last bytes go through all 256 values
in turn, so that relays share an interval about a sixteenth as often
as by chance.

**Clocks.** The simulator's time is true time. With `[clocks]
drift_ppm` each node's clock runs at its own rate, drawn from the run's
seed uniformly within that many parts per million of true time: at true
time `t` it reads `t (1 + rate)`. Each core is handed the time its own
clock reads, and a time a core gives back, a wakeup or the end of a
sleep, is taken as the first true microsecond at which its clock reads
it, so that no timer fires early. Durations the radio takes, airtime and
retunes, are true. The rate is fixed for the run: temperature does not
move it. The default, 0, keeps every clock true.

**Restart.** A scripted `restart` powers a node off and on at once. The
node keeps its ID and position and what its core last asked to keep
across a reboot (`Action::Store`, node.md "Implementation notes"), the
flash, and loses everything else, as a solar relay does after a night.
Its core is built afresh with a new random seed and that stored state,
and boots (spec "Channel at boot"), while its neighbours still list it.
A scripted `wipe` does the same with the stored state erased, as a fresh
board in its place. The summary counts the writes of stored state per
node and day. A scripted `remove` powers a node off; a later `start`
powers it on again, and it boots from what it stored, as after a
restart. A restart, or such a start, with `own_reboot = true` is a
reboot of the node's own, which begins no burst (spec "Heartbeat"); else
it is a person's. An image given to a node while it is off is in its
flash when it boots. An event's node may be `anchor:` and a sleepy
node's name: the relay that node holds as its anchor when the first
event naming its anchor runs, and the same relay for every later one.

**Loud.** A scripted `loud` with `dbm` makes every RSSI reading the
node's driver hands its core on `channel`, or on its home channel at
that moment if none is given, read that level until the node powers off,
as the firmware's bench command `loud` does; a listen-before-talk reads
as measured.

**Power and button.** A scripted `plug` or `unplug` gives a node
external power or takes it, as `[power]` and `[battery]` do, and a
scripted `hold` holds its button, which flips its role (spec "Nodes").

**Install.** A node whose image, gathered over the mesh, is whole
stages it and reboots into it as the firmware does
(spec "Updates over the mesh", the install; `bark-sim/src/install.rs`). With `[update]` the
image is whole when the node holds every block; with `[install]` each
node chosen by `share` holds it at a time drawn uniformly within
`over_s` from `from_s`, the settle time by default, without the pieces. A node named in `[update] above` runs a version above
every release and takes none.
After every event at a node with an image staged the driver tells its
core how near the reboot is as `bark_node::install` says, with no phone
links and no mailbox write to wait for, as the simulator has none: the
node closes as soon as its power allows the swap, and reboots once its
core has closed (`Node::closed`). It keeps what the core
holds (`Node::held`) in the slots the firmware writes to its flash,
and its tables, is off for the swap, 59.0 s from the loader's figures
(`bark-fw/README.md`, "Updates"), and comes back as after a restart,
with a new core and its stored state. By default the time away is
measured, as on a board's clock chip: the core starts with the chip's
first edge after the swap, up to the longest second, 1 004.6 ms, later,
and is told the true time away with an error drawn uniformly within
`error_ms`, 62 ms by default, an install's (`docs/node.md`, "The
board's clock chip"). With `away = "unknown"` it is not known, as after
a boot whose chip gave no reading. The new core takes the tables back,
where the time away is known, and then the kept messages, each where
it was (`Node::put_back`), the application's own message as its own,
whose give-back reaches the traffic model or the mailbox as at any
time. The summary gives,
per node, the time from staging to reboot, the most from a close to
its reboot against the radio's wait, and what it kept, and the
fate of every kept message (`--installs FILE` writes the rows).

**Boots.** Every boot, a node's switch-on and every scripted `start`,
`restart` and `wipe`, is followed until the node takes part: when it
first knows a neighbour; a sleepy node, when it first has an anchor; a
relay, when each relay in its range, one that receives its heartbeat at
or above sensitivity on average, first holds it in its neighbour table
with the home channel it listens on then. At a scripted boot the node's
application offers a text at once, to a relay chosen at random, and the
summary gives when it arrived; with `boot_text = false` it offers none. The heartbeats of the run's first minute,
before the settle time, are counted apart from the settled ones, for
nodes switched on together (`bark-sim/src/boots.rs`).

**Pushback.** Each origin's application holds at most one message. The
traffic model's message is handed to the origin's core at the first
moment the core says it will take one (`core-interface.md` §4): at once
if it is ready, or after the next event that makes it so. A message the
traffic model has for an origin whose application still waits with the
previous one is skipped. Latency counts from when the traffic model had
the message, so a busy network shows as latency. The summary gives how
many messages waited, how many still waited at the end, the longest wait
and how many were skipped. Beside the delivery ratio of all texts, its
first lines give the texts originated at least a delivery TTL before the
end, which have had the time the network keeps a text for: the share of
them delivered, and the shares delivered within 60 s, 300 s and 600 s. The simulator tags each message with its ID,
which it computes as the core does (`MsgId::of`), to follow its traces.

**Given back.** A node's application sends with one of three tags: a
text of the traffic model, a mailbox's reply, a message kept across a
reboot into a new image (`install.rs`). A message the core gives back
(spec "Sending", Given back) goes by its tag to its sender, which acts by
the why, as the app does:

| why | a text | a mailbox's reply |
|---|---|---|
| busy | offered again after the wait, unless the wait reaches past the delivery TTL from when the traffic model had it: then it ends, given back | goes again |
| no neighbour | offered again once the node is ready | goes again |
| no way | ends, given back: a person would decide | dropped, as one lost on its way is, and counted |

The application holds one text in its one place; a text given back busy
or for no neighbour while another waits there ends, given back, and is
counted by why. A kept message given back, the last one offered, goes to
the front of what the node kept for busy and no neighbour; for no way, or
one offered before it, it ends as its text or reply does. The summary
counts every give-back by why, and the texts not offered again by why.

**Returns to a sleepy parent** (spec "Return to parent") are each in one
fate: dropped before a place for want of one, or for want of a holder;
or held, and then taken by the parent, given up to a message for a node
(stale or not), not delivered in the flush of a holder turning sleepy,
held when the holder rebooted into a new image, at a count cap, dropped
otherwise, lost with a holder that went off, or still held at the end.
The scenario tests check that the held ones' fates add up.

**Accounting.** Every message the traffic model sends ends up in one of
these:

- **delivered** to the destination's application;
- **lost**, where a core reported it in a `Dropped` trace, with the node
  and the reason;
- **given back** to its origin's application and not offered again,
  with the origin and the why (above): its search came back with no way,
  it was told to wait past the application's patience, or its place was
  taken by the next text;
- **in flight**: it is still held when the run ends, by its origin's
  application waiting to hand it over, in a send queue or a delivery
  queue;
- **unaccounted**: none of these. It was lost without a trace.

A message is also marked **unreachable** when, at the start of the run,
no chain of relays that hear each other above sensitivity joins its
origin relay (the sender itself, or the sending sleepy node's anchor) to
the destination's relay. Such a message is lost whatever
the protocol does, unless links just below sensitivity carry some of its
packets (§3.3); the summary counts it apart and gives the delivery ratio
over the reachable ones too.

The scenario tests require that no message to a reachable destination is
unaccounted. A message to an unreachable destination can end untraced
when it has split in two (spec "Why the search finds a path"): both copies search the same
relays, and a relay whose search for one copy has ended absorbs the
other.

## 7. Performance target

S4 for one simulated hour in a few minutes on the dev machine. Sleepy nodes are idle except for one beat every 150 to 300 s and occasional texts, so the event count is dominated by relay heartbeats (270 × 6/min) and sweeps (270 × 60/min × 13 samples). Reception evaluation is the hot path: keep, per channel, the set of nodes currently listening and the set of active transmissions, and iterate only the transmitter's stored link row (§2: pairs out of range have no entry, so a transmission touches its hearers and nobody else).

## 8. Validation of the simulator itself

- `bark-sim/tests/radio.rs` checks that a single packet has the datasheet airtime, that capture holds at the 5 dB threshold and fails below it, that a later packet breaks the locked one unless 3 dB weaker, and the loss curve of §3.3.
- In Phase 3, S1 runs on four boards with the same scenario file, and the simulator's parameters are adjusted until the measured latency and loss match.
