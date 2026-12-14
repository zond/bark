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
