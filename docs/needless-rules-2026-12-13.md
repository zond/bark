# Needless rules: a whole read of the specification, 2026-12-13

Read on `main` at `ee8aebb5`. Nothing changed in the repository.

The earlier special-case audit (2026-12-12: 33 looked at, 24 to keep, 4 to remove,
5 to measure) is not written down anywhere in `docs/`. `docs/status.md` gives only
the totals, and `docs/anchor-position-2026-12-12.md` covers the four for a node
with no place. Items below marked "(may overlap the 12-12 audit)" have the form
"a node of kind X in state Y does otherwise". Also checked so as not to repeat
them: `docs/spec-size-2026-11-29.md` (candidates 1 to 16) and
`docs/cuts-2026-11-30.md` (what was measured and kept).

Kinds: (a) no reason; (b) reason unmeasured or measured under rules since changed;
(c) illogical or contradicts another rule; (d) redundant; (e) removal leaves a
reasonable behaviour; (f) magic number; (g) a field or flag that nothing reads,
or that two rules read differently; (h) complexity out of proportion.

## Ranked: how much simpler against how much risk

### 1. Beats to neighbours in anchorless mode (b, h)
- **Where:** "Beats", To neighbours in anchorless mode: "sends each beat also on each channel they listen on, with the long preamble ... only once it has heard that neighbour's anchorless beat ... in two consecutive rotations of its beats: at least 300 s apart ... and at most 601 s". Also the third bullet of "Duty-cycled receive and the long preamble".
- **Why:** D58 says it was "decided 2026-10-18 by the user, before measurement". The later measurement (`spec-size-2026-11-29.md`, candidate 4) found +1.2 ± 1.2 points delivered, which is within the noise, at a cost of 8 013 s of a city's 55 291 s of airtime. The note said "measure a pocket, then likely cut", and that was never done (`cuts-2026-11-30.md` does not take it up). It was measured before ping (D254), the anchor watch (D274) and D276.
- **Cost to keep:** about 12 lines, roughly 100 lines of code, the 300/601 s state per neighbour, 249 ms for each long beat on each such channel, and a ~3-clause timing rule.
- **Without it:** a pocket of nodes in anchorless mode whose only way out is a sleepy node that has anchored never hears that node, since its beats use the short preamble on its anchor's channel. Those nodes still reach any relay that answers their own anchorless beats. They lose only the path through the anchored sleepy node, which is a last resort anyway.
- **Decide:** measure `pocket.toml` and the city hour, with and without, on the same seeds. Counters: delivered from pocket origins, node-seconds in anchorless mode, total airtime.

### 2. No message from the application for 600 s after entering anchorless mode (b, e)
- **Where:** "Sleepy nodes alone": "For the delivery TTL, 600 s, after it enters anchorless mode a node takes no message from its application ... the 13 beats in which every neighbour in anchorless mode beats once on the node's home channel". Repeated in "Receiving DATA" ("has been in anchorless mode a delivery TTL if it is").
- **Why:** the reason is in the text but was never measured. D244, which it cites, does not mention it. The reason only applies after boot. A node that lost its anchor already heard the long anchorless beats of its neighbours in its table while it slept (they are long-preamble frames), and so did its listen for the anchor.
- **Cost to keep:** a person cannot send for 10 minutes, emergencies included, while ready stays clear. It is one more readiness condition and one more state to test.
- **Without it:** the node sends to the neighbours it knows. With none, the app is told "no neighbour" until one is heard. A search that finds no way returns "no way", and the person can send again.
- **Decide:** measure on `pocket.toml`, `dark-groups.toml` and `grid-down.toml`: delivered and given back "no way" for anchorless origins, and the time from writing to the first hand-over. At the least, drop it for a node that entered the mode by losing its anchor.

### 3. "holds mail" has two meanings; a carried relay contradicts "Nodes" (c, g)
- **Where:** "Nodes": "Only a node with neither flag holds mail for sleepy nodes". "Sleepy nodes": "A carried relay keeps the mail it holds and takes no new mail". "The flush": "the rest stay and go at beats".
- **Problem:** "holds mail" means both "may take mail" (a role) and "has mail queued" (contents). A carried relay has the second without the first. The rules that read the phrase can read either sense: eviction step 3 ("a relay that holds mail"), step 4, "Leaving" ("if it holds mail, to a position within the owner radius"), and "A neighbour leaving the air". The correction now in progress, that a leaving relay does not count as holding mail, is the same ambiguity.
- **Decide:** on reasoning. Give the role its own word and use it everywhere. Every "may end there ... if it holds mail" then reads as the role.

### 4. Three hand-overs that add nothing to `wrong` (h, e)
- **Where:** "Hop count": "Three hand-overs add nothing: one to the node the message is addressed to; an owner's delivery to its node; a sleepy node's own message to its anchor, sent with `wrong` 0."
- **Why it costs nothing to drop:** `wrong` is read only by the cap (64). These exceptions change an outcome only for a message whose last hop would take it from 64 to 65, that is, a search that has already gone 64 hand-overs the wrong way.
- **Without them:** such a message is dropped one hop before it would end, instead of delivered. In every other case nothing changes.
- **Decide:** on reasoning, or check that no scenario has a final hop at `wrong` ≥ 63 (log the count at delivery). It saves 4 lines and the code paths `wrong_hop` exempts.

### 5. A sleepy node's first rotation is two rotations, 390 s (b, e)
- **Where:** "Channel at boot": "a sleepy node's is two, 390 s". The 390 s is also built into "a sleepy node ... with none by the end of two rotations it is in anchorless mode".
- **Why:** the D73 reason is "a listening receiver misses one heartbeat in ten". Since then, every relay in reach answers the boot burst within 4 s (D254), and the node also listens a whole rotation, so missing every relay now needs the burst's answers and a rotation's heartbeats all lost.
- **Without it:** in that rare case the node enters anchorless mode at 195 s. A relay answers its next anchorless beat on that relay's channel and the node anchors (within about 600 s). "First rotation" becomes one length for every node.
- **Decide:** simulate city and pocket, comparing nodes that never anchor, time to the first anchor, and current.

### 6. The map point flag and what serves it (g)
- **Where:** "Packet formats" flag bit 3: "no rule uses it". "Neighbour table": "map point is used by no rule". The trigger "or its map point is cleared" in "A heartbeat at a change". The flag is kept across a reboot, appears in Status bit 4 and Neighbours flag bit 1.
- **Problem:** the specification says itself, twice, that no rule reads the flag. Clearing the map point does not move the node, so the heartbeat sent when it is cleared exists only to update this flag. Setting a map point moves the node, so that heartbeat stays.
- **Decide:** the user's call, already raised as `spec-size` candidate 12. Removing the flag also removes the trigger for clearing, two "no rule uses it" sentences and a stored bit. The app's own Status can still show its node's map point from the node's state.

### 7. The anchor watch opens three drifts early (b, c)
- **Where:** "Relay choice", Asleep: "As early: the time expected less the unit and three times the clocks' drift ... 117 ms". By contrast, a relay's window for a neighbour's heartbeat ("A heartbeat due and not heard") uses the unit and one drift.
- **Why:** D52 measured three drifts because "the time it expects can be a drift late after a heartbeat sent late". With D274, a heartbeat carries its timing, so the expected time is the slot itself and no longer the arrival of a late heartbeat. `beat-timing-2026-12-08.md` kept "three drifts" without saying why.
- **Decide:** the reason has gone, so the rule is probably one drift. Confirm with `s4-capacity` on missed watches, misses in a row, and the sleepy node's current. The saving is about 78 ms of listening per watch, small, but the rule becomes one figure shared with the relay's window.

### 8. The 60 s "fade" has no derivation; the 60 s poll is redundant (f, d)
- **Where:** "A sleepy node's own message": "after 60 s, doubled ...". "Sleepy nodes", hands on: "with no neighbour at all it waits for one, routed again every 60 s". "Heartbeat", answers: "again 60 s later". In the code this is one constant, `FADE_RETRY`, "the length of a fade". The specification never names it or gives its source.
- **Without the poll:** "Next hop" already routes queued messages "whenever a hand-over may start". A message waiting for a neighbour is routed when one enters the table. "Routed again every 60 s" says only when the core next wakes.
- **Decide:** give the constant a name and a source (it is a fade length, so from the fading model, σ = 4 dB, or from a measurement), or say it is a choice. Drop "routed again every 60 s" on reasoning if the core wakes on a new neighbour (check `waits_alone`, `forward.rs`).

### 9. The specification says it gives no reasons, then gives about fifteen (c)
- **Where:** the Status line: "It gives no reasons". Examples of reasons in the text: eviction steps 3 and 4 ("A sleepy node takes its anchor among such relays ...", "as a relay turned away would have its messages claimed"), "Each burst is begun by a person. A burst costs ...", "A heartbeat missed is most often one lost ... One wider watch then costs a second", "The wait counts long, and the room may free sooner: a wait that counted each frame once brought the sender back ...", "a table is one to three pieces, so taking it again at once would let pieces ...", "A seek uses no store, so ...", "so that a heartbeat lost or held back costs ...", the 2.1 mA and 14-days paragraph for a node with no place, "Why the search finds a path", and the `Records` derivation.
- **Decide:** on reasoning. Either the Status line allows derivations and short reasons, or the reasons move to the roadmap. The words now contradict the claim.

### 10. A rule written for a build that exists only in tests (a, c)
- **Where:** "Nodes", a forced role: "A node built only to be sleepy takes none."
- **Problem:** `SleepyNode = Node<0,0>` is used only in `bark-proto` tests, not in the firmware or the simulator. "Nodes" says "One protocol and firmware for every node", and node.md says "every board holds a relay's tables".
- **Decide:** remove on reasoning.

### 11. Store layout 2 is still read (b)
- **Where:** node.md "Implementation notes", Pages: "No valid page, and the second page of layout 2 ...: its entries are read".
- **Why:** D241, at the user's request of 2026-11-22: "a node on a roof is not paired again for an update". That was a one-time migration. Once every board has written once in layout 3, the rule protects nothing, and it goes against "Versions before the first deployment" and "no backward compatibility".
- **Decide:** confirm that the bench boards and the solar unit have booted a layout-3 build, then remove the shim and its tests.

### 12. A slot heartbeat that absorbs an answer (h)
- **Where:** "Heartbeat", slots table: "One with the ordinary preamble that starts on a channel from that channel's slot to the lateness after it, before the slot heartbeat has gone or been skipped, is the slot heartbeat, the only one of that slot: it carries what the slot heartbeat would, and is the answer too". The burst's run time also adds a section because of it.
- **Why:** none is given in D274 or in `beat-timing-2026-12-08.md`. It saves one heartbeat of about 15 ms when an answer falls within about a second of a slot.
- **Without it:** the answer goes with its timing, which already times the slots, then the slot heartbeat goes, possibly late, carrying one byte of lateness. One possible cost: the run of pieces to sleepy nodes follows only a slot heartbeat that is on time, and the slot heartbeat could now be late more often.
- **Decide:** count promotions per relay-hour in the city. If they are rare, drop the rule and measure the runs of pieces lost.

### 13. Repeated rules for a node with no position to send (d)
- **Where:** "Heartbeat": "A node with no position to send ... gives up a heartbeat that answers another" and "begins no burst". Already covered by "Position": it "sends no heartbeat". Answers come only from relays, and a relay with no place sends none.
- **Why it matters:** D276 claimed this was defined "once ... one rule in place of four", but the Heartbeat section still states it three times. Only "refuses the app's [burst]" adds anything, a UI answer, which phone-link already gives as 0x80.
- **Decide:** remove on reasoning, keeping the app refusal.

### 14. "A radio that reads every channel busy" is a driver rule (a for the radio specification)
- **Where:** "Heartbeat": "39 busy checks in a row: the driver resets the radio ... Not applied to a sleepy node (D192)."
- **Problem:** no other node depends on it, so it belongs in node.md or `core-interface.md`. "Not applied to a sleepy node" is a special case with no reason given. A sleepy node's radio can stick just as well, and its checks are rarer, so the count would take longer.
- **Decide:** move it on reasoning. Ask whether the sleepy exception has a reason. (May overlap the 12-12 audit.)

### 15. A delivery that waits when a window passes, stated twice and implied (d)
- **Where:** "Channel moves": "A sleepy node whose window passes meanwhile gets what is held for it after its next beat, as with a burst". The same is in "The burst".
- **Why redundant:** "Delivery queue" already says "One whose node has stopped listening by the time its hand-over would start waits for the next beat".
- **Decide:** remove both sentences on reasoning.

### 16. "A holder does not forward mail to a node's new anchor." (d)
- **Where:** "Delivery queue", its last line.
- **Why redundant:** it states a mechanism that does not exist. No rule forwards held mail, so removing the sentence changes nothing.
- **Decide:** remove.

### 17. Switching lists every state in which the node can hear (d)
- **Where:** "Relay choice", Switching: "in its first choice's listen, in a listen for the anchor, in a watch, a window or a burst".
- **Why redundant:** those are all the times a sleepy node with an anchor listens. "Whenever ... hears" says the same.
- **Decide:** remove the list.

### 18. The duty-cycled receive is tuned for a 60 s beat (b)
- **Where:** "Duty-cycled receive": "beat period `P` = 60 s gives 238.9 ms. No node beats every 60 s". This is O26, already open, and `spec-size` fault 16. Listed so its rank is clear: the long preamble (237 ms), the cycle, and every long-frame figure derive from a P that no node has.
- **Decide:** the O26 measurement. A change here is a protocol change.

### 19. Regulatory "no transmission longer than 1 s" (c)
- **Where:** "Regulatory limits", Kept by: "no transmission longer than 1 s".
- **Problem:** the table above it, for the EU and Ukraine, has no limit on transmission time. Either a row is missing, with its source, or the bullet keeps a limit nobody set.
- **Decide:** check ERC/REC 70-03 g1 and the NCEC row. Add the source or drop the bullet.

### 20. Constants without derivation in the text (f)
- "Service time": "each take counting one part in 39". The code derives it as longest ban / ban (`SERVICE_TAKES`), but the specification does not say so.
- "Delivered messages": "the long IDs of 41 delivered messages". No derivation is given. It is the delivery queue's 41 by coincidence, or by intent.
- "Home channel at boot": "within 0.01" for ties. The move rule, 0.05 for 10 min then 0–5 min, is at least listed in O3. The 0.01 is not.
- phone-link "Updates from the phone": an unfinished upload lasts "for the delivery TTL, 600 s". The delivery TTL has nothing to do with uploads.
- **Decide:** on reasoning. Add the derivation or call it a choice.

### 21. Phone-link: version 15 and form 15 are reserved (d)
- **Where:** "The payload": "Version 15 and form 15 are reserved to say that the number follows in a byte of its own; nothing writes them, and a receiver drops them as unknown."
- **Why redundant:** "a receiver drops a payload of a version or form it does not know" already covers it. The escape can be defined when it is first needed.
- **Decide:** remove.

### 22. Phone-link sources that nothing cites (g)
- **Where:** "The phone link's sources": the Android `requestConnectionPriority` intervals and the SoftDevice "connection event of 7.5 ms". No sentence of phone-link.md uses either.
- **Decide:** remove, or point to where they are used (`bark-app/README.md`?).

### 23. The 1-byte GPS age code (h, low)
- **Where:** "Neighbour status": "gps age ... a code `c` of `e = c >> 4` and `m = c & 15` for `(16 + m) · 2^e − 16` minutes ... 682.7 days".
- **Problem:** only the app reads it, for display. A floating-point code with a range of 682 days is more than a screen needs, but it costs one byte and is already built.
- **Decide:** keep unless the format changes for another reason.

### 24. First-rotation restrictions on a relay (a) (may overlap the 12-12 audit)
- **Where:** "Owner": "A node in its first rotation owns no position but its own". "Receiving DATA": "in its first rotation a relay among them".
- **Why:** D73 adopts both with no reason in its reason column. Within 4 s of boot, its burst's answers show the relay which relays are around it.
- **Decide:** measure with a district restart (`herd-after-update`), counting deliveries and misowned messages, or check the 12-12 audit's verdict.

## Looked at and kept

- The second answer to an anchorless beat, 60 s later: measured, not cut (`cuts` 5).
- The own message's back-off ladder: the overload test shows it earns its place (`cuts` 10).
- The radio's sign that a resting relay has moved: measured (`cuts` 7).
- Parking mail for a leaving neighbour (D186): measured (`cuts` 9).
- 254 numbered hop places, 64 held (D155): measured; `spec-size` "not worth it".
- Delivered IDs beside the record's arrived bit: `spec-size` "not worth it" (but see 20, the 41).
- The gate's budget of 30 s: measured as the first round figure above the design rate's longest wait (D106).
- Margin 4.1 dB, `rssi_ema` counting half, the switch margin of 8 dB: derived from σ = 4 dB (D38, D103).
- The noise half-life of 900 s: so that one loud beat cannot move a sleepy node's median (D212 reasoning).
- The told wait counts each frame's remaining sends (D262); the gate counts silence once (D264); a take is final after the ACK (D265); the delivery queue keeps the highest counts (D266): all measured faults.
- Telling a channel move on every channel (D267): measured.
- Heard-table eviction by age (D61); neighbour eviction keeps incumbents, with the 50 m step (D12, D68, D69); step 3 (D277): measured or seen faults.
- A stale delivery stays until its place is needed (D66).
- The long frame outside the window, and addressed sleepy nodes sent direct while the long frame is spared (D112, D134).
- A carried relay not heard for its interval is a last resort (D105); the one-way link (D106); waited messages go first (D114).
- Leaving the anchor that turns carried or sleepy: the user's decision of 2026-12-08.
- The watch that widens, and listening for the anchor: the user's decision of 2026-12-10 (D274).
- A sleepy node's own message waits 60 s, doubling to 600 s (D54, D273); only the 60 s is a finding, item 8.
- The search pause of 9 h, the search limit of 60 s, and the GPS's hour: derived.
- The update's best-holder rule with D247: the user's decision D200 (`spec-size`).
- The run of pieces after the slot heartbeat and the sleepy node's listen after it (D213, D214): bench faults.
- The `format` field and "the newest format both speak": the compatibility promise for the air format (AGENTS).
- The hop count as a 3-byte varint and its cap: decided as `cuts` 11.
- The reply reserve of 864 ms and the reserve of one heartbeat: derived.
- The burst's two bucket checks: the app must be answered (0x83) by the interface rules.
- The owner's mark found on two keys: recovery from a torn flash write, not a bench case.
- The forced role and its clauses (D160, D246, D252): the user's.
- A relay whose only neighbour is the sleepy node offering takes it: otherwise "busy" would loop.
- The long-preamble return from an anchorless node to a parent no longer in its table: the code's reason, its neighbours receive duty-cycled (the wording is in the list below).

## Said twice, in different words

- A flush at the first far fix: "Position" ("At its first far fix a relay that holds mail flushes"), "Turning sleepy" ("a carried relay has flushed already"), and "Delivery", The flush.
- The window passing during a channel move or a burst: twice, and implied by "Delivery queue" (item 15).
- "An attempt is a transmission": restates step 2 of "Hand-over" ("nothing is counted against the neighbour").
- The map point's "no rule uses it": in "Neighbour table" and in "Packet formats".
- A node gone dark: "Sleepy nodes" ("the network keeps, for the delivery TTL ...") restates "Heard table", kept, and "Delivery queue", stale.
- No position to send: "Position", then three times in "Heartbeat" (item 13).
- A sleepy node with an anchor does not sweep or move: the last line of "Beats", the busy estimate's row "a node that does not sweep", and "Channel moves" (only "a relay moves").
- Fresh work takes no hop place: in "Send queue" and in "Receiving DATA" ("As above but without a hop place").
- A refusal while the next hop is banned: "Receiving DATA", fresh work; the told wait "for want of the way on ... while its next hop is banned"; and "In every case, never less than the rest of the ban".
- The own message's longer wait: in "Bans" under "A refusal bans" ("waiting longer where no other is left, as below") and again in "A node's own message doubles its wait too".
- A burst taken and still given up at its first heartbeat: in "Heartbeat" and in phone-link "The neighbour map", Ask.
- Beats after choosing an anchor ("a beat at once and one more within 5–15 s") and after a reboot ("beats to it at once and once more within a heartbeat interval").
- A sleepy node's current and days on a cell: "Delivery", Power; "A node with no place"; node.md.

## Terms defined after first use, or with two senses

- **live**: used everywhere ("a live neighbour") and never defined. "Expiry" implies "in the table and not expired", but "expired ... absent from the table" in "Message records" reads as though expired entries stay in the table.
- **holds mail**: two senses (item 3).
- **answer**: bold-defined twice. "Demotion" defines an ACK or DATA as an answer, "Neighbour status" defines the status frame as one, and "Answers" in "Heartbeat" is a third sense.
- **gap**: bold-defined twice, as the duty-cycled receive's sleep + wake and as the update's 4.16 s.
- **holder**: of a sleepy node's mail ("Nodes" terms), and of an image's blocks ("Updates", "best holder").
- **window**: the sleepy node's listen, the duty-cycle `rx` window, and a relay's window for a neighbour's heartbeat.
- **run**: a burst "runs", a "run of pieces", and `runs`, the version a node runs.
- **drains, draining**: used in "Receiving DATA" ("is not draining", linked to "Before a reboot", which never says "drain"). It is defined only in "Updates over the mesh".
- **first rotation**: used in "Nodes" before "Channel at boot".
- **bucket, reply reserve**: used in "Channel moves", "Heartbeat" and "Neighbour status", all before "Duty cycle cap".
- **leaving, ping, timing, anchorless flags; short position**: used from "Nodes" and "Position" on, and defined in "Packet formats" and "Positions on the wire", the last two sections.
- **tried**: "Hand-over" step 5 ("is tried") comes before the tried set in "Message records".
- **gate**: "Addresses" ("refused by its own gate") comes before "Send queue".
- **lease**: used in rule 1's table and defined in rule 3, though the table points there.
- Wording: "Return to parent" says "if the relay is in anchorless mode". A relay is never in anchorless mode; it means a sleepy node.
- Wording: the third long-preamble bullet, "a sleepy node's beats to its neighbours in anchorless mode", reads as if the sleepy node were the one in anchorless mode.
- Wording: "Bounds", a neighbour that does not answer: "bans of 1.58 ... 50.6 s, 100 s, then 61 s". The "100 s" is the running sum, and reads as a ban longer than the 61 s cap.

## Order that forces forward references

- **"Duty cycle cap"** sits inside "Forwarding" but is used from "Channel moves" on, about 8 forward links. Next to "Regulatory limits", which already points to it, it would need none.
- **"Packet formats" and "Positions on the wire"** come last, but flags and short positions are used from "Nodes", "Position" and "Heartbeat". Moving "Positions on the wire" before "Position", and the heartbeat's layout and flags to "Heartbeat", removes most of them.
- **"Why the search finds a path" and "Bounds"** are arguments and derivations in a document that says it gives none (item 9).
- **Not the radio**, in protocol.md: the driver's radio reset (item 14); the install table (reboot conditions, the mailbox's 72 ms, the watchdog, the flash page of 1 024 failed versions); "logs that two builds may carry one number"; the bench console's channel-15 frames under "Rejected"; and the time of day for the display. Each belongs in node.md, `core-interface.md` or `bark-fw/README.md`.

## What was read

- In full, first line to last, in order: `docs/protocol.md` (2 369 lines), `docs/phone-link.md` (858), `docs/node.md` (163), `docs/usb.md` (68).
- In part: `docs/roadmap.md`, about 95 D-rows looked up, most read to their first 700 to 900 characters and some to the reason column; `docs/cuts-2026-11-30.md` in full; `docs/spec-size-2026-11-29.md`, the candidates and faults; `docs/beat-timing-2026-12-08.md`, the change table and test list; `docs/good-order-2026-11-29.md`, phases 0 to 3; `docs/status.md`, lines 95 to 154.
- Code, only to settle a meaning: `FADE_RETRY` (`node.rs`), `waits_alone` and `preamble_to` (`forward.rs`), `SleepyNode` (`relay.rs`), `SERVICE_TAKES` (`neighbours.rs`).
