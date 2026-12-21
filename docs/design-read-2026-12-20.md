# A read of everything for design (begun 2026-12-20)

The whole specification and all the code, read in pieces for design: is
each part clean, minimal and focused, saying what is true with nothing
that is not needed. Faults are noted too. Nothing is mended during the
read; the notes below are worked down when it is done. A change of
behaviour or of the protocol goes to the user first.

## Order and progress

Each piece is marked when read. Tests are read for what they claim, not
line by line.

| piece | lines | read |
|---|---|---|
| `docs/protocol.md` | 3 009 | whole, 2026-12-20 |
| `docs/phone-link.md`, `docs/usb.md` | 1 356 | whole, 2026-12-20 |
| `docs/node.md`, `docs/core-interface.md` | 1 104 | both whole, 2026-12-20 (`core-interface.md` 400 to 597 by its headings) |
| `bark-proto` | 44 902 | all of `src` but the tests |
| `bark-node` | 3 544 | whole but its tests |
| `bark-link` | 5 240 | whole but its tests |
| `bark-app-layer` | 9 195 | whole but its tests (`drift.rs` by its head) |
| `bark-driver` | 6 442 | whole but its tests |
| `bark-image`, `bark-loader` | 13 586 | whole but the tests, `boot/cut.rs`, `boot/time.rs` and the ends of `discharge.rs` and `ext_flash.rs` |
| `bark-fw/logic` | 6 673 | whole but the tests; `clock_chip.rs` and `bench.rs` by their heads |
| `bark-fw` | 18 598 | `src` whole but `bench.rs`; `bench/`, `parts/`, `board/`, `console/` by their outlines |
| `bark-app/lib` | 24 881 | `mailbox`, `messenger`, `sending`, `fetch_rules`, `decision` whole; the rest and `ui/` by heads and outlines |
| `bark-app` Kotlin | 736 | whole |
| `bark-cli` | 6 729 | by heads and outlines |
| `bark-sim` | 25 595 | by heads and outlines; whole on 2026-12-09 |

## What the read found, by size

No fault was found in any code read. The notes below are of design:
where a part does several jobs, says a thing twice, or carries more
than its use needs.

**Checked against the decisions, 2026-12-20.** K28, F3, W7, E2 and I5
call everything kept across the reboot into a new image one candidate
for a cut, and K28 offers a drain in its place. That was wrong on two
counts, found on reading `three-removals-2026-12-13.md` and D294:

- The drain was measured on 2026-12-13 against a reboot that carries
  what it holds (ways A and B there): at 64 times the design rate the
  drain delivered 46.2 % and the carry 52.3 %, with installs held
  521 s on the median against 0 s. The owner chose the carry. What a
  node holds is carried, or an accepted message is lost: that part
  stays, and is not put to the user again.
- What is left as a question is narrower: the kept slot and watches,
  and the clock chip that times the reboot for them (D294, D306;
  about 2 300 lines of the 5 000, 10 kB of the image, and the rules
  of the kept slot and the 125 ms allowance). Their measured gain,
  D294's own figures, with every node installing within one hour:
  anchor changes per 1 000 sleepy node-hours 1 982 to 911, a sleepy
  node's radio 0.46 to 0.35 mA over that hour, deliveries alike
  (93.5 % before, 93.3 to 93.8 % after). That is about 0.14 mAh and
  one anchor change a sleepy node a release. The owner cleared D294
  on 2026-12-13 with these figures in view. Put to the owner again on
  2026-12-20, the answer was to keep the slot and the watches and make
  the clock chip's timing simpler, which D320 did
  (`docs/reboot-kept-simpler-2026-12-20.md`). The question is closed.

The rule taken from this: a note that proposes a cut is checked
against the roadmap's decision and its measurement before it is
proposed to anyone.

**Reshaping with no change of behaviour**, the larger ones:
`bark-app-layer/src/mailbox.rs` into files by job (A3) with one owner
of a person's state (A4); `bark-fw/src/node.rs` (W2), `update/mesh.rs`
(W6); `bark-app/lib/mailbox.dart` (M2), `links.dart` (M11),
`ui/common.dart` (M8); the driver's receiver as a type of its own
(V1); the simulator's node as one struct (X2); and those of
`bark-proto` listed at the end of its notes.

**Needing figures first**: the oscillator's delay search against a
fixed delay (V6, bench); which of the app's seven reasons to fetch
fire in use (M7, the phones' logs); the bench's build switches still
used (W9).

## The work list after v56 (2026-12-21)

Worked down in this order; each item is struck from here when it lands.
The bench's whole round is run again before the next release.

1. **A return to a sleepy parent not yet heard waits** (protocol; the
   owner's word 2026-12-21). Now it is dropped at once, nobody told
   (spec "Return to parent"); it should wait in the delivery queue as
   any message for that node does, for the delivery TTL, and go in the
   window after the node's next beat. Seen on the bench 2026-12-21: a
   sleepy node whose stored anchor was silent sent its text through a
   relay that heard its beat 85 s later. Through "Changing the
   protocol" in `AGENTS.md`.
2. Done 2026-12-21: the scripts' numbers copied from the Rust code
   (`image.py`, `uf2.py`) are held to it by `bark-image/tests/scripts.rs`.
3. Done 2026-12-21, the app: `mailbox.dart` by job (`home.dart`,
   `old_home.dart`, `owner.dart`); the search's loop in `search.dart`
   (M11); the screens' shared pieces by subject under `ui/` (M8); and
   every fetch by the one sender, so that the person's ask waits for
   the node to take the fetch before. Left: leaving the old home
   fetches past the sender (`old_home.dart`, `messenger.fetchFrom`),
   and an ask that waits with a node linked says it "waits for a node".
4. Done 2026-12-21: `bark-fw/src/node/` (the loop, `app.rs`,
   `shown.rs`, `boot.rs`, `report.rs`; W2) and `update/mesh/` (what the
   tasks share, `radio.rs`, `served.rs`, `pass.rs`; W6): pure moves,
   the image the same size with the same symbols.
5. `bark-app-layer`'s mailbox. Done 2026-12-21 (A3): `mailbox/` with
   the ring's store a type of its own (`store.rs`, which knows nothing
   of people), the rounds (`rounds.rs`) and the reading (`reading.rs`)
   on it. Left (A4), one owner of a person's state: it reaches the
   firmware, whose records are behind a lock that masks interrupts,
   and needs the records to say when one changed, since a round is
   forgotten at the change, not when next used. A piece of work of its
   own, after the release.
6. Done 2026-12-21: the driver's receiver a type of its own
   (`bark-driver/src/receiver.rs`, V1), which holds no radio: the loop
   asks it what to start and tells it what the radio did, and each
   transition has a test. The simulator does not run the driver, so
   the driver's own tests against a made-up radio are what hold it.
7. The simulator: a node as one struct (X2), the receive logic once
   (X4), and the model's gaps a reader listed on 2026-12-20: when the
   home channel's level is read, interferers and nodes that boot
   later, a sniff during a reception, the base of the delivery ratio.
   The city's figures are run again after.
8. Done 2026-12-21: the laptop client: connecting in `connect.rs`,
   what is done over a link in `phone.rs`; its test node true to the
   phone link (homes, Given back and Notices by the pairing, a guest's
   link that ends); `update`'s messages; a value from before a request
   is no answer to it; a guest's wait for the turn within its link.
   Left: the change to which values BlueZ's queue gives is tried on
   no adapter yet; the app says "reboot it first" as the tool did
   (`app_localizations_en.dart`); and the phone link does not say what
   a guest does whose link ends before it gets the turn.
9. The bench: `d316-notices.toml` still says it waits for firmware;
   `d293-kept`'s condition on carried texts passes with none carried;
   `a11-upload-left` needs a hand at the laptop; a sleepy board keeps
   its anchor from the scenario before.
10. With figures first: the oscillator's delay search (V6), the app's
    reasons to fetch (M7), the bench's build switches (W9), and the
    screen's controller after a failed draw.

## Notes

Each note: where, what, and what to do. D marks a design note, F a
fault, B one whose mending changes behaviour and needs the user's word.

### `bark-app/lib/mailbox.dart`

- D1. One class does six jobs: when to fetch by itself (the rules, their
  timer, Android's wake); how often the phone wakes to look for a node
  (`_lookAt`, the search's business, not the mailbox's); Check now and
  what waits for a node; making a node the home and leaving the one
  before; the offer of a guest's node as the home; the owner's commands
  and the list. `_nodeAddress` keeps the card's node and is no mailbox
  matter at all. Split: fetching, the home, the owner; `_lookAt` to the
  search; `_nodeAddress` to where the session meets `Me`.
- D2. That a fetch is wanted is kept in four places, `_ask`,
  `me.fetchQueued`, `_checkAsked` and the rules' `due()`, which
  `_sendFetch` sorts out behind a guard against running twice;
  `checkNow` calls `sendFetch` twice and mends `_checkAsked` between.
  One state for what is wanted, and one place that sends it.
- D3. About a dozen private flags (`_loaded`, `_begun`, `_silent`,
  `_checkAsked`, `_readingLeft`, `_takenUp`, `_homeNotNow`, `_checked`,
  `_seen`, `_look`, `_wakeAt`). Most go with D1 and D2.

### `docs/protocol.md`

- S1. Status, line 3: "It gives no reasons". The text gives a short
  reason with many rules, and "a choice" with its measurement. Say what
  the text does.
- S2. Nodes, "A forced role": the second and third paragraphs are five
  corner cases in a row (a leaving node turned relay, one in its first
  rotation, the low battery, the reboot). Rule first, the cases as a
  list.
- S3. General, and against what I said on 2026-12-20 of the older text:
  the older sections are as dense as the new ones. Table cells hold
  whole paragraphs with their cases and arithmetic (Heartbeat: "first
  slot", "lateness", "another heartbeat"; Position, Fixed and carried:
  the fourth row of the first table, most rows of the second). A table
  should hold the rule; cases and derivations go under it.
- S4. Channel moves, "Having retuned": one sentence of about 90 words
  with its timing sums inline. Rule, then the figures.
- S5. Position, Fixed and carried: the second table has no heading and
  mixes definitions (far fix, the place it stands) with rules (turning
  relay), and its "map point" row repeats The map point.
- S6. Position, Time: one sentence of 80 words carries the rule and the
  drift arithmetic for two oscillators.
- S7. Heartbeat, "A radio that reads every channel busy": a node mending
  its own radio, which no other node depends on. By the files' own
  division it belongs in `node.md`.
- S8. Heartbeat, The burst: when the bucket is asked is said three times
  over two paragraphs (as its first heartbeat would go; the app's at
  once; given up a moment later). Once, as a list.
- S9. Neighbour table, after Eviction: "A beat fills the neighbour
  table..." is five unrelated statements in one paragraph (beats, ping,
  anchorless mode, the heard table). Each to the rule it belongs to.
- S10. Neighbour status: the third bullet ("sends each on...") holds six
  conditions. A short list.
- S11. Addresses: a doubled blank line; the paragraph "The app hands a
  node a message..." is one long sentence on what the app hears back.
- S12. Hand-over, step 6: about 200 words in one numbered step, with the
  node closing for a reboot inside it. The step keeps the retry and the
  failure; the closing node goes to Updates over the mesh, the install,
  which already owns that state.
- S13. The ACK, "A take is final when the ACK has gone out": true and
  needed, but one paragraph of 150 words; the rule is its first two
  sentences.
- S14. Bans, The told wait: each bullet is a paragraph. "For want of the
  way on" is the hardest passage so far: the line's end, the service
  time, "less a hop's budget" and a fallback, in five sentences. Look at
  the code for whether the mechanism itself can be less (design note for
  `forward.rs`).
- S15. Receiving DATA, Fresh work, first sub-bullet: one sentence lists
  nine conditions under which a node takes its application's message. A
  list.
- S16. Receiving DATA, "An application that takes no messages", second
  paragraph: a cost with its figures and "no rule bounds this; one is
  made when such a node has been measured". That is an open item, not a
  rule; move it to Open items.
- S17. Send queue, The gate: with S14 the hardest mechanism in the text.
  How a wait is counted takes six sentences (the longest-waiting message
  by the line's service time, each other by the neighbour's own, where a
  message is counted, a route forgotten). B: ask whether a plainer count
  would carry the same in the simulator.
- S18. Message records, the last paragraph (a message waiting for a
  refuser about to turn sleepy is not held; 546 records; 990 s): a
  corner of a corner with its own arithmetic. B, with S20.
- S19. Next hop, Last resorts: "spares the long frame" and what follows
  mix three kinds of neighbour (sleepy with an anchor, stale carried,
  anchorless) in one run of prose. One short passage for each.
- S20. A question for the whole, B: the relay about to turn sleepy
  ("leaving") has a rule of its own in Nodes, Owner, Next hop, Message
  records, Send queue, Delivery queue, the burst and Notices. Count
  what the flush costs in rules and code against what it delivers, by
  the simulator, before the release that goes to neighbours.
- S21. Hop count, `wrong`: one paragraph of 130 words holds the rule,
  three kinds of sender and two exceptions. Rule; then who measures from
  where; then what adds nothing.
- S22. Sleepy nodes, Turning sleepy: "Its place during the flush" and
  "hands on" are two paragraphs of about 170 words each, both walking
  through consequences of other sections' rules. With S20.
- S23. Relay choice is the most intricate section of the text: the
  watch, the miss, the watch that widens, the listen, and After a
  reboot in two branches, the first of which reinterprets the others
  ("holds as at a second miss in a row", "the boot stands for the first
  missed watch's opening"). It reads as a state machine mended in
  prose. Write it as one: the states (watching with n misses,
  listening, anchorless), and a table of what moves between them.
- S24. B, from S23: After a reboot, the branch that keeps the watches
  across an install's reboot saves a sleepy node one listen of 390 s at
  each update, and costs three paragraphs, a widened first watch, a
  special second miss and a corner of "about 430 s". Proposal to weigh:
  after every reboot a sleepy node listens. One rule in place of two.
- S25. Relay choice, "A node with no place": a sleepy node with no
  place whose anchor is not heard gets a cycle of its own (sleep two
  rotations, listen one, 585 s) and a second corner under it. B: a node
  with no place is a bench state or a first minute outdoors; weigh
  whether it needs a rule here or may simply go on listening.
- S26. Beats, The anchor's position, and GPS: two paragraphs of 150
  words that each walk a sequence in time. Steps as a list.
- S27. Heard table, "size" cell: the whole link-budget derivation of
  256 sits in a table cell. The cell says 256 and why in a clause; the
  derivation goes to Capacity and sizing, which it cites.
- S28. Delivery queue, the table: "dropped" and "a message arriving at a
  full queue" hold three kinds of thing each (a message for a node, a
  return, a notice). One row per kind, or a small table of kind against
  what happens.
- S29. Delivery queue, "A neighbour about to turn sleepy": with S20.
- S30. A sleepy node's own message, first paragraph: the sentence "To a
  node that has missed its anchor's last heartbeat, listened for it in
  vain, or listens for it, and has heard no frame of it since..." names
  a state three other places name in the same words (the burst's table,
  Neighbour status `heard`, here). Give the state one name where Relay
  choice defines it ("the anchor is not heard" is already used once)
  and use the name.
- S31. Delivery, "Outside the windows" follows "Outside the window, with
  the long preamble": two headings a letter apart for different things.
  Rename the second to what it holds (the flush; a node heard as a
  relay).
- S32. Capacity and sizing: sound, and the longest argument in the
  text. Three things in it are history, not specification: "in a trial
  of the rules before the code" (twice) and "a load the figures in this
  specification were first sized at". The paragraph "Mailbox fetches
  come not with each text..." stands between two others it does not
  join; it belongs with The mail. The table of loads that come with
  events has cells of 60 to 90 words.
- S33. Updates over the mesh, the opening: the second paragraph (formats,
  the image's own form, two releases) comes before the reader knows what
  an image or a section is. After The image.
- S34. Updates over the mesh, Who sends what, rule 1 and rule 3: the
  rules are numbered, but rule 1 holds a table of six rows and rule 3's
  third sub-bullet four conditions with three roadmap numbers. The
  mechanism (seek, gather, lease, helper, best holder, stand back, tail,
  run) has eight named notions; note for `update.rs` (2 942 lines)
  whether each earns its place.
- S35. The install is the weakest part of the radio specification by
  the document's own division. Most of it is what one node does inside
  itself, which no other node depends on: the loader's swap and swap
  back, the watchdog, flash chips that fail or read wrongly, the clock
  chip, and "the time away" in four table cells of 150 to 250 words
  (measured, bounded, the slots' allowance, not known). What other nodes
  and phones depend on is short: the node is silent about a minute,
  keeps or does not keep its tables and slots, answers a copy as a
  retransmission, and what a phone is told. Keep that here; move the
  rest to `node.md`, and there break the cells into rules.
- S36. What the protocol omits, No authentication: nine bullets, the
  last four of them long accounts of forged sections and junk pieces.
  The user's rule (2026-12-18) is to state once that nothing defends
  against a hostile node. Cut to the statement, the short list of what
  a forger can do in one line each, and the privacy paragraph.
- S37. Packet formats: the tightest section, and the model for the
  rest: tables whose cells are a line, layouts as layouts. Two runs of
  prose stand out: "What every format keeps" (the rule is its first
  sentence; the bench build's 0x23 and what a phone then shows are
  asides) and "Rejected", fourteen cases in one sentence, which wants a
  table by packet.
- S38. Positions on the wire, Short position: "the position it reads
  near" has four cases in one sentence. A short list in order.
- S39. Open items: O3 still names "demote count" and "ACK timeout" as
  untuned with no figure beside them; say what was measured since or
  that nothing was.

Where the radio specification stands, in one paragraph: the wire
formats, the channel plan, the duty cycle cap, hand-over, routing and
the capacity argument are clear and in order. Three areas carry most of
the weight of exceptions, and each is a design question as much as an
editing one: the relay about to turn sleepy (S20), a sleepy node's hold
on its anchor (S23 to S25), and the install with its time away (S35).
The refusal line and the gate (S14, S17) are the hardest rules to
follow. Everywhere, tables are used to hold paragraphs (S3).

### `docs/phone-link.md`

- P1. Status: "gives no reasons", as S1.
- P2. The service, the paragraph after the table: six ATT errors and
  when each is answered, in one run. A table of error against cause.
- P3. The service, Node: `faults` takes about 200 words, among them why
  it is not in Status and what a dead flash does to updates. The field
  in a line; the consequences of a flash that does not work in one
  place (Settings, Home, or `node.md`), cited.
- P4. Pairing, "A removed home": a record keeps a key marked removed, so
  that a fetch under it can be told so. A notion with rules in four
  places (Records, Taking a record step 3, Phones, The owner's
  commands). Look in `bark-app-layer/src/mailbox.rs` at what it costs
  and whether an unknown key could be answered the same. B.
- P5. Status table, `phones`: ten kinds of change listed in a cell.
- P6. A node whose external flash does not work is described four
  times: Node's `faults`, Receiving, Settings (Home) and Updates from
  the phone, step 1. Once, and cited (with P3).
- P7. The file mixes two things: what a node and an app must agree on,
  and what the app does for its person (which line it shows, when it
  refreshes, "The node needs an update."). The second is
  `bark-app/README.md`'s, which the first paragraph already names.
  Worst in The neighbour map (Neighbours, Ask) and Sending (A text's
  mark). Move the app's conduct out, and keep here only what the other
  side depends on.
- P8. The neighbour map, Neighbours: the value's layout is told in
  prose though the service's table has it; the prose should add only
  what the table cannot (paging, when a slot is kept).
- P9. Ask: one paragraph of about 200 words. The node's rule (what it
  answers, the two errors) as a short table; the app's conduct out (P7).
- P10. Updates from the phone, step 4: 180 words in a numbered step,
  with the falling battery inside it. The step keeps the reboot; the
  cases go under the table of refusals.
- P11. Settings, Home, third bullet: a record that holds the same key
  and no bond takes the phone's bond and the phone's own record is
  freed. With P4, see what the record model costs in
  `bark-app-layer/src/mailbox.rs` and `bark-fw` pairing.
- P12. The guests' bits, the paragraph after the table: the node's
  rule, the app's conduct, the collision of two guests, why 60 s and
  what a listener learns, in one run. Four short paragraphs, the app's
  part out (P7).
- P13. Phones, first paragraph: the record's layout in prose again (P8).
- P14. The payload, Forms: a general rule for choosing a version (the
  newest the contact's card says, the newest the home's summaries say,
  the oldest written before either is known) stands beside "Version 3
  is the only one" and "it fetches from its home whatever version the
  last summary said". With one version, say the one rule that is
  followed now: no payload to a contact whose card says less than 3.
  B if code keeps more than that (`homeReads` already went).
- P15. The payload, Recipient tag: its last sentence (a phone keeps the
  newest 1 024 payloads it cannot open and tries them at each new card)
  is no matter of the tag. To the receiver's rules under Plaintext.
- P16. Mailbox, What came, "A round also ends, and is forgotten": five
  causes in one sentence, then the corner of a round forgotten before
  its summary was sealed, then the ring's erasing. A list of causes;
  the two corners after it.
- P17. Mailbox, What came, first paragraph, last sentence: the flash's
  write order and 1 024 × 3 ms. What the phone depends on is the bound
  (a confirmation is answered within the ATT transaction); the flash's
  arithmetic is the node's (`node.md` or `bark-fw/README.md`).
- P18. The card, "node address, time": the cell holds the rule for
  which node, which time, and when there is none.
- P19. The payload and The owner's commands are tight: tables with
  one-line cells, each rule once. `usb.md` is the model of the three
  files: 68 lines, every row a fact.

Where the phone-link specification stands: the service's table, the
payload and the mailbox's formats are in order. Its weight is in two
things: the app's conduct told beside the contract (P7), and a record
model whose corners (a removed key kept, a record joined to a phone, two
phones of one person) each cost rules in several sections (P4, P11).

### `docs/node.md`

- N1. The battery, How long the battery lasts: two drains kept as
  moving averages over 83.7 h from samples of 13 h, with rules for when
  a sample starts and ends, for one line on the screen. B: weigh against
  showing the charge and the first figures alone.
- N2. A relay's GPS: a resting relay decides that it may have moved from
  the summed squared surprises of its neighbours' heartbeats against a
  chi-square point by Wilson–Hilferty. It also searches every 30 or 60
  minutes once still. B: what does the surprise test find that the timed
  search does not, measured on the bench; else cut it.
- N3. A relay's GPS, first paragraph: "for the first hour", "until the
  relay has stood still a day", "after that hour" are three clocks in
  five sentences. A table: state against what the GPS does.
- N4. B, the largest finding so far. The board's clock chip takes about
  190 lines here, four long cells in the install's table (S35) and
  `bark-fw/logic/src/clock_chip.rs`, 1 806 lines: edges placed to a
  millisecond, the bytes clocked on the bus counted for the advance each
  gives the chip, a rate with its error, a search in two parts, and the
  cases with no reading. What it buys: across an install's reboot, about
  a minute, the time away is known to about 17 ms and not only bounded
  (68 to 80 s), so that a relay keeps its heartbeat slots and a sleepy
  node its watches (S24). Without it a relay draws its slots afresh, as
  after any other reset, and its sleepy nodes find them by the watch
  that widens, which exists for an anchor that restarts; ages take the
  bound, as they already do with no reading. That is once for each
  update of each node. Proposal: measure what an install costs the
  sleepy nodes with slots drawn afresh (seconds awake, messages late),
  and unless it is large, cut the chip's reading, "the time away
  measured", the slots kept and the watches kept: one of the three
  kinds of time away goes, and S24 with it.
- N5. Implementation notes, the last three paragraphs (what a reboot
  the node asks for keeps; the phone link's state; pages): the first is
  one sentence of 120 words with the layouts' history in it ("as a
  pairing's tag now lies from 3 to 191"). What is kept as a list; no
  "now".
- N6. Stored state is a good table. "Across a reset" is one sentence of
  about 130 words on three words of RAM: a row each.

### `docs/core-interface.md`

- C1. Sections 1 to 3 (shape, time, the radio's twelve rules) are a
  real contract and read well. Section 4, Application, 440 lines, is
  not: it opens with a paragraph of 45 names, then tells each in prose
  that repeats the specification's rule (when a node takes its
  application's message, which fixes a node takes, when the GPS runs)
  and the firmware's own doings (`own_readies`, what its loop waits
  on). Three tellings of one rule, here, in the specification and in
  the code's comments, is two too many. Make section 4 a table: each
  command, event and query, what it means in a line, the specification's
  section. What only the firmware does goes to `bark-fw/README.md`.
- C2. The interface is wide: six commands, seven events, six platform
  reports, seven store reports, four store actions, a dozen queries.
  Note for the code read whether each is needed, the update's above
  all (seven reports and five queries for one feature).
- C3. Section 5's table has cells of up to 1 700 characters (S3).
- C4. Section 6, Memory: after a good table, one paragraph of about
  400 words accounts for 1 KiB byte by byte, "copied by hand". Let the
  `sizes` test print the table, and keep here the totals and the rule
  that sizes follow from the design.

### `bark-proto`

- K1. `node/relay.rs`, lines 1 to 420: the node's shape is sound and
  worth keeping as the model: the radio's jobs in one ordered list, the
  timers in one ordered list with the reason for each place, the state
  as enums (`Mode`, `Power`, `Sleep`, `Stage`).
- K2. `Switches::sleepy_listens`, "a research switch, off in the
  design", is read at about fifteen places in `anchor.rs`,
  `delivery.rs` and `back.rs` and has a timer of its own
  (`Timer::DeliveryRetry`). Its measurement is done. Cut the switch,
  its timer and its branches; the field's behaviour does not change.
- K3. F, a stale comment: `Node::UNSET` says "a relay is 150 KiB";
  `core-interface.md` says 98.4 KiB.
- K4. `node/relay.rs`, lines 420 to 1220: the loop is clean. `at`,
  `run`, `fire`, `due_at`, `schedule`, `job_held`, `ready_at` each do
  one thing, and `received` reads top to bottom. `Node` has about
  thirty public read-only accessors for the simulator and the firmware
  (`load`, `holding`, `taking`, `knows`, `records`,
  `lowest_free_hop_place`, `highest_count_for`, `sending_direct`,
  `queue_use`, ...). When mending: list each public item of each crate
  with its users, and cut those with none.
- K5. `job_held` shows how many modes hold the radio's jobs back: a
  burst going, a channel move's heartbeats ("telling"), closing for a
  reboot. Each is right; note with S20 and N4 that every special state
  costs a line in each such table.
- K6. `tables/send_queue.rs`: clean and small (the queue itself is 240
  lines). `Outgoing` carries seventeen fields, six of them one rule's
  mark each (`for_anchor`, `waited`, `passed`, `avoid`, `toward`,
  `since`): the cost in state of the next-hop rules (S14, S17). A
  notice rides as a `Message` with no destination and a 224-byte empty
  payload, queued as `Kind::Return`: it works, and one enum
  (`Form`) says so, but `Kind::Return` then means two things and
  `load()` has to filter notices out. Weigh a `Kind::Notice`.
  `remove` and `retain` repeat the same shift of `current`.
- K7. `tables/neighbours.rs` (1 350 lines before its tests): each
  function is short and right, but `Neighbour` is one flat record of 31
  fields that serve nine features: who and where, liveness, demotion
  and bans, the service time and the line of refusals, the timing of
  its slots, the answers to an anchorless node, the update's section,
  a status asked or owed, and the listen after a reboot. Group the
  fields in small structs by feature (`Timing`, `Line`, `Told`
  already is one), each with its own functions, so that a feature's
  state is read in one place. No behaviour changes.
- K8. Keeping the tables across a reboot costs each table a
  hand-written byte layout (`kept`/`restore`, here 17 offsets, 59
  bytes, six times with their rounding) and a comment of ten lines on
  one enum value. Weigh with S35 and N4: what does a node lose if a
  reboot into a new image keeps its messages but not its neighbours'
  timing, service times and bans, which a rotation's heartbeats give
  back? Measure in the simulator's install scenario before deciding.
- K9. Small: `section_still`, `section_at`, `has_margin`, `next_beat`
  are functions of `Neighbours` that read only a `Neighbour`;
  `is_banned` takes `&self` and does not use it.
- K10. `tables/mod.rs` holds the hand-over's constants and spans
  (`LBT_GIVE_UP`, `ACK_TIMEOUT`, `attempt_span`, `retry_window`), which
  are no table's: they belong with `node/transfer.rs`. `fixed.rs`,
  `kept.rs`, `delivered.rs`, `records.rs` are clean; `records.rs` again
  pays K8's price (ten offsets, 39 bytes).
- K11. `tables/heard.rs` clean. `tables/delivery.rs`: the delivery
  queue holds three things under one name: messages for sleepy nodes
  heard, messages that wait for a neighbour about to turn sleepy
  (`Holds::For`, S20), and returns and notices held for a sleepy
  parent, with who gives a place to whom (`gives`, `give_place`,
  `notice_gives_place`, `Claims`). If S20's wait goes, `Holds` and
  `waits`/`waits_for` go with it. `Queued` repeats `Message`'s fields
  (`dst_pos`, `dst_id`, `form`, `len`, `payload`, the ID) one by one,
  and `record_id` twice: hold a `Message` if the size allows.
  `Heard<N>` and `DeliveryQueue<N>` are generic in their size for two
  tests only.
- K12. `TEXTS_PER_DAY = 23` "at the design rate ... at 300 000 users"
  sizes the delivery queue and the inbox: check against the rule that
  there is no design rate to defend (S-notes on Capacity).
- K13. `tables/budget.rs` and `tables/busy.rs`: the best of the code,
  and the model for the rest: every number derived, the legality of
  the bucket proved at the top, asserts that fix the derived values.
  `busy.rs` names "open item O11" for the 1 dB bins: check that the
  item still stands (stale citation otherwise).

The tables are done: all small and clean but for K7, K8, K11.
- K14. `node/relay/forward.rs`, lines 1 to 1 380. Well laid out: types
  first, three pure functions (`failure`, `refusal`, `way`) that are
  tables with tests, then the node's methods by section. What is
  heavy is the rules, not the code: `refusal_wait` and `line_wait`
  (two lines: the room's and each way's), `gate`, and `admit_giving`,
  whose six outcomes come from hop places times "the oldest notice
  gives its place" times taken-already. `next_hop` chooses twice (once
  again going round refusers and leaving nodes) and `choose` filters
  by five conditions: S14, S17, S20 in code. A simpler file needs
  simpler rules; candidates to weigh by simulation, each a protocol
  change: (a) S20, no special case for a neighbour about to turn
  sleepy (`leaving_slots`, `ends_at`, `Refusal::WaitsForRefuser`,
  `Holds::For`); (b) notices never take a place of the regular room's
  count, so that none "gives its place".
- K15. Small: `arrival`, `way_on` and `when_taken` each build `Ways`
  (a pass over 64 neighbours with a logarithm) for one packet: build
  once in `verdict` and pass it. `Forwarding::delivery_retry_at` goes
  with K2.
- K16. `node/relay/forward.rs`, the rest (to line 3 260, its tests
  after). No fault seen. To mend, none of it a change of behaviour:
  - Split the file by the six sections its header names (admission and
    the gate; owner and next hop; receiving; the application's own
    message; the hand-over and its answers; the owed reply and
    timers), each 400 to 700 lines.
  - `self.queue.take_current(); self.forwarding.feed_due = true;` is
    written about ten times, and the origin's tag is fetched with a
    `debug_assert` and `unwrap_or(0)` three times: one function each.
  - `hand_on` (a node that turned sleepy) and `release` (a refuser
    that came back) are the same loop, delivery queue to send queue as
    forwards from here, with a different pick and a different record
    rule: one function with the two picks.
  - `accepts_send` and `send_ready_at` state the same conditions
    twice, once as a yes or no and once as a time; `own_alone_at` and
    `own_alone` find the same entry twice.
  - `originate` is 100 lines with five ways out.
- K17. S20 in this file alone: `leaving_slots`, `ends_at`,
  `waits_for_refuser`, `wait_for`, `waited`, `release`,
  `Refusal::WaitsForRefuser`, about 150 lines, with `Holds::For` in
  the delivery queue and a role on the air. Measure how many messages
  it saves in the city scenario with batteries running low before
  keeping it.
- K18. `node/transfer.rs`: clean; the hand-over's states and the one
  owed reply are each small and whole. The take that is final only
  once its ACK has gone (D93, D265) is what makes receiving a packet
  two passes (`verdict`, then `when_taken`, with `Promised` places and
  `untaken`); decided by measurement, left as it is.
- K19. `node/relay/anchor.rs` (1 100 lines): the most intricate file
  of the core, and the code of S23 and S24. How a sleepy node follows
  its anchor is three states (`Follow::Choose`, `Asleep`, `Listen`),
  two kinds of expectation (`Watch`, `Rotation`), and four flags
  beside them (`known`, `asked`, `unheard`, `rebooted`) that each
  change what a state means; a listen has three reasons and five
  outcomes; `listen_ended`'s comment is one sentence of nine lines,
  and `follow_timed` exists to check that the pieces agree. No fault
  seen, but nobody can hold it in the head.
  - Structure, no behaviour change: make `unheard` and `rebooted`
    states of `Follow` and not flags beside it; write what a miss and
    a listen's end lead to as pure functions with table tests, as
    `forward.rs` does with `failure`, `refusal` and `way`
    (`fn listened(heard, holds, unheard, reboot, best, placed) ->
    Listened`); then the file reads as a table of transitions.
  - Behaviour, each a protocol change to weigh with N4: (a) with no
    slots kept across a reboot, a rebooted sleepy node always listens,
    and `rebooted`, `counted`, `Neighbour::beat_in_listen`, the
    "second miss since the boot" rule and the kept watches go; (b) the
    widening watch (1 s, doubling, until a rotation wide) against a
    plain "second miss: listen"; (c) the node with no place that keeps
    its anchor `unheard`.
  - Small: `take_anchor` is `take(.., false, ..)`, `anchored` is
    `follow_afresh(false, ..)`: two names for one thing each.
- K20. `node/relay/heartbeat.rs` (1 770 lines): the second intricate
  file. One frame, eight kinds (`Beat::Slot`, `Sleepy`, `Burst`,
  `Tell`, `PingAnswer`, `Answer`, `Reach`, `Change`), served in one of
  three orders (`heartbeat_candidates`), each kind with its own rule
  for the bucket (wait, go back, give up), its preamble, whether it
  carries the timing, the section, and whether it may "become" the
  slot's heartbeat (`Plan::promoted`). No fault seen.
  - Structure, no behaviour change: a table, one row a kind, of
    preamble, bucket rule, carries section, may be the slot's, what its
    going does; today each column is a `match` in another function
    (`heartbeat`, `heartbeat_frame`, `may_be_slot`, `heartbeat_paid`,
    `heartbeat_done`). `after_burst`, `handover_after_burst` and
    `choice_after` are three near-copies of "when may this begin, given
    the burst"; the comment on the second explains for twelve lines how
    two callers are kept in step. Split the file: the beacon (sending),
    the burst, and what a heartbeat heard does (`heard`, the slot
    windows).
  - To measure, behaviour: (a) the reading of a heartbeat not heard.
    Every relay keeps each neighbour's next slot window and how long
    its own radio was away in it (`Timer::SlotEdge`,
    `count_missed_heartbeats`, `listening_began`, `Radio::away_us`,
    `Neighbour::away_base`, `Neighbours::missed`), to pull the averaged
    level down by the share listened. What does it give that expiry
    after three rotations and demotion after three failures do not?
    (b) a heartbeat of another kind that becomes the slot's
    (`promoted`): how often, and what a plain "the slot's is skipped"
    would cost. (c) `Beat::Reach`, a sleepy node's beats on its
    anchorless neighbours' channels with the long preamble, and
    `Beat::Answer`: the cost of the pocket with no relay (S-notes on
    "Sleepy nodes alone").
- K21. `node/relay/delivery.rs` (475 lines): readable. A message
  leaves the delivery queue six ways: in its node's window; outside
  it with the long preamble while the bucket spares it (`early`,
  `spares_long`); directly to a node since heard as a relay
  (`relay_home`); once in the flush of a node about to turn sleepy
  (`flushed`); handed on as a forward by a node that turned sleepy
  (`hand_on`); released when a refuser came back (`release`). Each
  was measured in, but together they are the weight of
  `tables/delivery.rs` `Holds` and of `Kind::Deliver` against
  `Kind::Direct`. To measure before keeping: the flush (one
  long-preamble attempt each, against simply handing on), and
  `relay_home` (against the node's own next beat or the search
  finding it as a neighbour).
  `try_deliver` and `feed_direct` end with the same eight lines.
  The `sleepy_listens` branches go with K2.
- K22. `node/relay/notice.rs` (400 lines, new): `notice_way` is the
  specification's table and reads as it. The weight is in the places:
  a notice rides the send queue and the delivery queue as a message
  (304 and 280 bytes for 17 bytes of content), so it must not keep a
  message out, so it "gives its place": `notice_room` with its
  `replaces`, `waiting_not_there` (a pair of booleans), `end_not_there`,
  `give_notice_place`, `notice_place`, `admit_giving`'s extra
  outcomes, `notice_gives_place`, `keep_delivery_promise(notices)`,
  `Form` in `Message` and `Queued`, `Kind::Return` meaning two things
  (K6). To weigh, as one design question: notices in a small table of
  their own (the message's ID, kind, parent; some tens of entries of
  about 24 bytes), served by the hand-over job when no message is due,
  dropped oldest first when full. Then nothing gives a place to
  anything, and the queues hold only messages. The rule on the air
  does not change; what changes is which notice is lost under load,
  which "Losses" already allows. Count the lines each way before
  choosing.
- K23. `node/relay/update.rs` (1 800 lines before its tests): the
  update is a protocol of its own, kept well apart from the node: it
  reads the node through a `View` and is wired in by twenty thin
  methods at the end. That boundary is right. Inside it, `Spread` is
  one struct of 27 fields for four roles, and the file follows no
  order of roles:
  - the gatherer: `gather`, `seek`, `asked`, `answers`, `round`,
    `rest_until`, `look_at`, `helper`;
  - the teller of the section: `section_to`, `section_at`,
    `rotation_at`, `answer`, `told`;
  - the streamer: `sent`, `passed`, `sweeps`, `index`, `others`,
    `current`, `busy_checks`, `ready_at`;
  - the run after the slot heartbeat, both ends: `slot_open`,
    `run_left`, `slot_at`, `beat_heard`, `slot_heard`.
  Split into those four structs and files. No behaviour change.
  Rules whose worth to measure again, since each has its own state and
  the user's rule is that days for a node are fine: (a) standing back
  for a better holder, with `stalled` to undo it (`streams_to`, D247,
  `Neighbour::still_s`); (b) the quota and the `tail` after it against
  "stream the lowest block a neighbour lacks, at the pace"; (c) the
  shared pace on the home channel by counting others' pieces
  (`others`, eight instants, "stated without a derivation"); (d) the
  round of seeks through older images with a rest after the oldest.
  The run for sleepy nodes has eight outcomes (`SlotPiece`) traced.
- K24. `node/relay/radio.rs`, `boot.rs`, `sweep.rs`, `status.rs`,
  `battery.rs`: clean and small. Notes: (a) each job that sends
  (heartbeat, status, update's piece, in part the hand-over) writes
  its own "not before, busy checks so far, check again or give up,
  wait for the bucket" (`ready_at`, `busy_checks`,
  `mac::check_again`, `allowed_at` with a `debug_assert`): one small
  type for the three that share it; (b) the jobs' states (`beacon`,
  `sweep`, `asking`, `replies`) sit inside `Radio`, so the burst is
  `self.radio.beacon.ping.burst`: they are the node's, not the
  radio's; (c) `relays_known` and `neighbour_counts` are status
  functions that live in `boot.rs`.
- K25. `node/relay/power.rs`: the steady state is well shaped
  (`power_calls` returns a `Turn`, `follow_power` takes it). The
  weight is the boot: `power_at_boot`, `force` while booting,
  `boot_ends_again`, `resume_stored_anchor`, `booted_sleepy`,
  `boot_burst_sleepy` exist because the node's mode is set before its
  power is first reported and is then corrected. If the first rotation
  began at the first report of power (the driver reports it at once),
  the mode would be right from the start and these paths would go.
  Check what the drivers do, then restructure. `turn_sleepy` and
  `turn_relay` are long lists of what else must change with the mode
  (ten calls each): right, as the mode is the hub, but each line is a
  place to forget; the tests must cover each.
- K26. `node/relay/motion.rs`: `Motion` as an enum with a pure
  `fix()` that returns what happened is the model for the rest (K19).
  `Fixed::Measured` is three fields that the caller unpacks: fine.
  The rules that cost: the `plugged` window (first far fix after a
  plug-in is the place), `Far.lost` (time without a fix not counted),
  `stood` (back where it stood, same address). Each is a spec rule
  (S-notes on "Position"); none looks removable without its reason
  being checked there.
- K27. `node/relay/gps.rs`: when the GPS runs is decided by seven
  inputs (`Situation`) and nine pieces of state (`Gps.until`,
  `Searches` × 3, `Watch` since/sum/count and four flag bits,
  `still_min`, `still_counted`), packed by hand to fit the memory
  figure (bit flags, minutes folded into 16 bits, whole-second
  marks). `gps_fire` does five things in one function. None of this
  reaches another node: it is node.md's "A relay's GPS". Questions for
  the fix phase, with N-notes: (a) the watch for a sign of a move in
  the neighbours' signal (chi-square of the surprises,
  `Neighbour` average, `Trace::MoveSign`): what does it save against
  the still-time searches alone, which already find a moved relay
  within 1 to 6 hours? (b) answered by `gps.rs`: a relay on
  external power rests its GPS after a still day because a small
  solar unit cannot feed its 38 mA in winter, and the two search
  rates are the owner's choice (D250): they stay. So only (a) is
  open: with a search every half hour or hour, is the watch on the
  neighbours' signal worth its state and its chi-square?
  (c) Restructure what stays as a pure
  `fn next(&Situation, &State, now) -> (State, Option<Locate>)` with
  table tests, as `Motion::fix`.
- K28. `node/relay/reboot.rs`, `remember.rs`, `back.rs` (with K8):
  what is carried across the reboot into a new image. In the core
  alone: `Held`/`HeldAt` with six places and `put_back` for each
  (390 lines), the tables' byte layouts and `remember` (110 + the
  `kept`/`restore` of K8), the time away as two ends, a relay's kept
  slot and a sleepy node's kept watches with a 125 ms allowance
  (180), `Anchor.rebooted`, `Back.drawn` for a node that turns sleepy
  as it boots with a kept slot. Then the driver's storage of it all
  and the carry layout's version. It serves one event: a node
  installs an image, once a release, and is away some seconds.
  **The largest candidate for a cut found so far.** The other way: a
  node that is to install closes first (it already refuses new
  messages from `Reboot::Soon`), hands on what its send queue holds,
  and resets when it holds nothing for others; what it holds for
  sleepy nodes ends within the 600 s of D316 at the latest, so the
  wait is bounded. Its inbox is the application's and is stored
  anyway. After the reset it boots as any node (seconds, D73) and
  learns its neighbours in a rotation. Lost: returns that arrive
  while the records are gone (count them in the simulator), and a
  rotation of relaying. Gained: about 1 000 lines of core, the carry
  storage in the firmware, a stored layout and its version, and a
  class of faults (stale state put back). A protocol change: to the
  user with the simulator's figures.
- K29. `node/relay/handle_time.rs`: a bench, kept as an ignored test;
  fine. It reaches into `relay.queue`, `records`, `pick`: one of the
  users K4's list must count.
- K30. `node.rs`, `node/relay.rs` from 1220: `handle` is one ordered
  list of what happens around every event (age noise, count still,
  count missed heartbeats, the event, back, fire, schedule, readiness,
  sniff, keep, four `debug_assert`s that nothing is left due). Sound;
  the asserts are worth their lines. The protocol's constants are in
  five places (`node.rs`, `tables/mod.rs`, `tables/budget.rs`,
  `gps.rs`, `radio.rs`, `update.rs`) with `Numbers::DEFAULT` pulling
  from three: one `numbers` module by spec section, or each beside its
  rule; pick one. `Core` has other implementers (the firmware's
  static wrapper, the driver's test fakes), so the trait stays; but
  `Node` has some forty public functions beside it that the drivers
  also call (`status`, `held`, `put_back`, `rebooted`, `bucket`,
  `kept_slot`, ...): with K4, say what the driver's contract is, one
  trait or two, and nothing public outside it.
- K31. `wire.rs` (1 150 lines before its tests): clean. Every offset
  is derived from the one before, each length asserted against the
  spec's figure, each bit of a shared byte asserted to have one
  meaning, and the "costs no airtime" claims are asserts. Small: the
  frame the spec calls a piece is `Update` here (`Packet::Update`,
  `decode_update`, `Job::Update`, `update_heard`) and `Piece` in
  `update.rs`: one name; four `impl Packet` blocks for one decode.
- K32. `event.rs`: the contract's types, well documented. Its size
  is the protocol's size seen from outside: `Trace` has 55 kinds,
  `DropReason` 17, `Refused` 8, `SlotPiece` 8, `Listened` 5,
  `ListenWhy` 3, `AnchorlessWhy` 3, `SkipCause` 5, `UpdateStore` 7,
  `Action` 14. For the fix phase: list each `Trace` kind with who
  reads it (the simulator's metrics, the firmware's log, a test, a
  bench script) and cut those nobody reads; a trace kept for a bench
  that is over is not needed. `AnchorlessWhy::AnchorLeft` exists for
  the research switch alone (K2). `DropReason::NoRecord` and
  `Refused::NoRecord` "do not happen": an assert, not a kind.
- K33. `lib.rs`, `ids.rs`, `time.rs`, `store.rs`, `status.rs`,
  `gps.rs`: clean; `gps.rs` is the model of constants with their
  source. Small: `MsgId`'s `Pad` enum to keep `Option<MsgId>` at 8
  bytes and `Mark` (whole seconds in a `NonZeroU32`) are both bought
  by the memory figure of core-interface.md "Memory" (98.4 KiB on a
  board with 256 KiB): check how tight that figure must be before
  more is packed by hand (with K27's bit flags and folded minutes).
- K34. `geo.rs`, `position.rs`, `radio.rs`, `sniff.rs`, `update.rs`,
  `node/mac.rs`: clean; `sniff.rs` and `radio.rs` derive every number
  from the datasheet in `const` code, with the tests checking them:
  the model. Small: `Excursion<O>` is generic over an owner that is
  only ever `Job`; `update.rs` cites "the design rate" for
  `PIECE_LOSS_PERCENT` (with K12); several figures say "not measured
  yet" (`DETECT_SYMBOLS`, `SNIFF_RESTORE`, `RX_CURRENT_UA`,
  `FADE_DEPTH_DB`): list them once in the roadmap as measurements
  owed, by the rule that thresholds are checked on boards.

**The core's code is read** (all of `bark-proto/src` but its tests,
about 21 000 lines). No fault found. In one paragraph: the parts
that state numbers (budget, busy, sniff, radio, wire, gps) and the
tables are as they should be; the weight is in the node's behaviour,
where each rule the specification gained has its own fields, its own
arm in the shared functions and its own trace. The fixes are of three
kinds: (1) cuts that need the simulator and the user's yes: K28
(nothing carried across the install), K2 (the research switch), K17
(waiting for a neighbour about to turn sleepy), K19 to K23 (the
anchor's special states, heartbeat kinds, the delivery flush, notices
giving place, four update rules), K27 (the move watch); (2) reshaping
with no change of behaviour: K7, K14, K19, K20, K23, K24, K25, K27,
K30; (3) small ones.

## `bark-node` (read whole but its tests)

- E1. `sender.rs`, `store.rs`, `install.rs`: clean and small.
  `install.rs` is the model of a rule kept apart from its loop: a pure
  `plan(seen) -> Plan`, the loop only gathers `Seen`.
- E2. `carry.rs` (566), `tables.rs` (516) and half of `app.rs` are
  K28 seen from above the core: a flash page per held message with a
  hand layout (the form packed in the hop count's two high bits "as
  the page has no byte left"), layouts 2 and 6 with their versions,
  `tidy`/`after` for slots left from earlier reboots and failed
  writes, the tables' header with a check, the clock chip's reading
  and a "used" byte programmed at boot, and in `App` the kept own
  message (`own`, `offered`, `sender_kept`, `Sender::Unknown`,
  `kept_offered`, `kept_given_back`). With K28 nearly all of it goes;
  what stays needs a home: the phones' given-back bytes, now in the
  tables' header, are the application's state and belong with what it
  stores anyway.
- E3. `battery.rs` + `drain.rs` (850 lines): the node calibrates its
  own readings (a full cell rested an hour sets a scale) and learns
  two drains by 13-hour samples with a time constant of 84 hours,
  kept across reboots as steps of 2^(k/32), to show "time left".
  Nothing else reads the learned drain. Questions: how far is the
  learned figure from the seed on our boards (the bench has logs)? If
  within the estimate's own error, show time left from the seeds and
  cut the learning, its kept bytes and `Step`. The calibration stays
  only if the levels (20 %, 30 %) need it: ±3 % of gain is ±110 mV,
  the whole gap between low and high, so it probably does; say so
  where it is defined.
- E4. "Battery low" is worked out twice: `bark_node::Battery.low` and
  `bark_proto`'s `relay/battery.rs` `low`, each with its own
  `at_boot` from the stored role, and the core is then told `low` in
  `Platform::Battery`. One owner: the core is told and keeps it, or
  the node keeps it and the core asks.
- E5. `app.rs`: `Parts` has twelve methods, five of them for the kept
  own message and the mailbox's write queue (`idle`, `holds`,
  `not_written`, `takes`). Placing an inbox message is three calls
  (`place`, `placed`, `confirmed`) driven by the loop: fine as a rule
  apart from its loop, as `install.rs`; re-read after K28.

## `bark-link` (read whole but its tests)

- L1. `lib.rs`, `home.rs`, `neighbours.rs`, `update.rs`, `turn.rs`:
  the values' codec, clean: one struct a value, `encode`/`decode`,
  the sizes asserted against the MTU. `turn.rs` is small and right.
- L2. `phones.rs` is two things in one file of 1 300 lines: the
  records' stored layout and the Phones value (codec), and the rules
  on the records (pair, unpair, set home, remove, add, owner, leave).
  Split them. In the rules, the owner is a mark kept on every record
  that holds the owner's key, so each change runs `keep_mark`/`mark`
  over all records, and a load repairs marks a power cut left on some
  ("it goes with the first one's key"). Keep the owner's key once, in
  the settings entry: `mark`, `keep_mark`, the repair and
  `FLAG_OWNER` go, and a record is the owner's when its key equals
  it. A stored layout changes, so its version rises.
- L3. `PhonesWrite::Owner` is written as a *remove* (first byte 2)
  whose `what` is 4: a field bent to carry another command. Give it
  its own first byte. A link value changes, so the link version
  rises; with the next change to the link.
- L4. `HomeKey::Removed` keeps a removed home's key so that a later
  fetch under it can be told "removed", and such records are hidden,
  never shown, first to be reused, and revived by a set or an add:
  five special cases for one message to a person whose home was
  removed. Weigh against telling nothing (the fetch goes unanswered,
  as to any unknown key) with the app-layer read.

## `bark-app-layer` (read whole but its tests)

- A1. `lib.rs`, `text.rs`, `keys.rs`, `card.rs`, `plain.rs`,
  `seal.rs`, `command.rs`: clean. One struct a thing, a codec each,
  every length a named constant with its sum. `seal.rs` is the model
  of how to write the forms: `siv_seal`/`siv_open` and
  `seal_into`/`open_into` carry all six.
- A2. `flash_ring.rs`: small and right; the queue's bound is argued
  from the mailbox's rule and asserted.
- A3. `mailbox.rs` (1 300 lines) is one type doing five jobs: the
  slot's layout and the index of it; the rounds of the fetches; the
  searches and confirmations of a linked phone; the unread counts;
  and what to do when the flash does not take a write (`dirty`,
  `unwritten`, `relearning`, `mark_failures`, `stopped`, `unplace`).
  No fault found, and `drift.rs` checks the index against the flash
  at every step, which is why the second copy may stay. Split it by
  job into files, the ring's store (slots, index, failures) under the
  rounds and the reading, with no change of behaviour.
- A4. A person's state has two owners. `Person` is a copy of seven
  fields of `bark_link::phones::Record`; the mailbox moves `read` and
  `last_fetch` in its copy, `command::obey` and the node's loop copy
  them back to the record (`phones.progress`), and after every change
  of the records all eight are copied in again (`set_person`), which
  decides by comparing fields whether a round is forgotten. One owner:
  the mailbox is handed the records when it needs them, and keeps of
  a person only what is its own (the round, the count). To do with
  L2.
- A5. `counts` and `unread_count` are getters that count and store
  (`Cell`), "one a call". Say it as what it is: a step of work the
  loop runs, and a plain read.
- A6. L4 weighed: a removed home's key costs, here, the second pass
  in `fetch`, the `removed` flag of `Arrival::Fetch`, `Round.open`
  and the `Commanded::Done(Removed)` start. It buys that a person
  whose home was removed is told so at their next fetch, instead of a
  silence that reads as "the node is unreachable" for ever. That is
  the honest answer and it stays. What can go is the record's other
  special cases on the link side (L4), if a removed key is kept in a
  small list of its own instead of in a hidden record.
- A7. `seal::open_item` makes the item's tag by encrypting the
  plaintext a second time, as the library gives a tag only with an
  encryption. Correct; a 200-byte copy per item on the phone's side
  only. Leave.

## `bark-driver` (read whole but its tests)

- V1. `lib.rs`, the loop: sound, and it reads as the contract in
  `core-interface.md` does. `Driver` has some thirty fields, of which
  nine are one small machine, where the receiver is and what it is
  doing (`resting`, `sniff_until`, `listening`, `sniffing`,
  `receiving`, `restart`, `started`, `keep_at`, `kept`), spread over
  `listen_resting`, `deaf`, `keep`, `kept_for`, `awaits_keep`,
  `holds` and `radio_due`. Make it a type of its own with those as
  its methods; the loop then holds the core, the excursion and the
  application's side. No change of behaviour.
- V2. `Request` repeats five of `AppCommand`'s variants one for one,
  and `Report` three of `Platform`'s: `requests` only copies them
  across. Let the application hand `AppCommand` and `Platform`
  themselves, with `Confirm` and `Fix` the two that are the driver's
  own.
- V3. `WithBattery` is a trait over `Core` for one call, because the
  node works its battery out outside the core (E4). It goes when the
  battery has one owner.
- V4. The guards against a core or an application that breaks its
  contract (`app_empty`, `empty_logged`, `stuck_until`,
  `stuck_logged`, two counters) guard our own code. They stay: a spin
  on a board ends in the watchdog's reset, and the log line is how it
  would be found. Stated here so that it is not asked again.
- V5. `sx1262.rs`: sound; every odd step cites the bench note that
  found it. `Held` and "send only what differs" is the right shape.
- V6. The oscillator's delay (the largest thing here that may not be
  needed): `tcxo.rs` (320 lines) and some 250 of `sx1262.rs` find
  two start delays by binary search at boot, confirm them, step them
  up on an error, and probe them down again by the die's temperature
  or after a day; each probe deafens the radio for milliseconds. The
  bench found 500 us at room temperature and a ceiling of 4 ms is
  allowed. The plain form: a fixed cold delay from the bench with
  its margin, stepped up on an error and kept until the reboot; the
  restart's the same. That drops the searches, the schedule, the
  temperature and the probes, and keeps the one rule that protects a
  frame. What it costs is the time and current between the fixed
  delay and the one a search would find, at each cold start and each
  window of a sleepy node's duty cycle. A measurement decides: from
  the boards' logs, the delays each board settled on, how often they
  moved after boot, and the current of a sleepy node at the fixed
  delay against the found one. The driver's own; no protocol change.
- V7. `gnss.rs`: sound. `Fix` carries dilution, mode, speed and
  course, and `FixLine` writes them in four parts, for the bench and
  two open items (O16, O18). They go when those items close.
- V8. `record.rs`, `utc.rs`: small and right.

## `bark-image`, `bark-loader` (read but the tests and the bench's cuts)

- I1. `layout.rs`: the one table, every region's size argued and the
  whole asserted. The model for constants elsewhere (K30).
- I2. `boot.rs` and the loader: dense, because each case is a power
  cut or a silent chip at one more place, and each is argued where it
  is handled. The loader is frozen, so `prepare` and what it calls
  stay as they are. No fault found.
- I3. `record.rs`, `given_up.rs`, `kept.rs`, `policy.rs`,
  `protect.rs`, `lfclk.rs`, `sign.rs`, `code.rs`: small and right.
  `policy::takes` and `code.rs` are models: pure, the cost stated.
- I4. `pieces.rs` (1 960 lines) is one step machine for the table,
  the lanes, the queue, the decode in two passes, the read-back of
  every program and erase, and the scan after a reset. No fault
  found. It is long because each step is bounded to a read of 16
  bytes, which the radio's timing needs. Its shape could be clearer
  as three files (the table and its proof; the store's modes; the
  decode), with no change of behaviour. `Table` and `Entries` are
  used by the stager and the host's tools too and would stand alone
  well.
- I5. What K28 would free here: `external::CARRY` and
  `external::TABLES` (19 sectors) and `kept::Word::Mark`. The
  regions would stay reserved, as the layout cannot move.
- I6. `discharge.rs` (540 lines, 8 sectors, console commands) is an
  instrument: it records the cell's voltage so that the curve can be
  learned. It serves E3. When E3 is decided on the logs it has
  gathered, it has done its work, and goes or stays with that
  decision.
- I7. `ext_flash.rs`: sound; the identity asked after every
  operation and the read-back are argued from the chip going silent.

## `bark-fw/logic` (read but the tests)

- F1. The crate is the right idea: every decision of the firmware a
  function of plain values, tested on the host. `link.rs`, `mesh.rs`,
  `reset.rs`, `ask.rs`, `abandoned.rs`, `ahead.rs`, `guest_bits.rs`,
  `watchdog.rs`, `notices.rs`, `widen.rs`, `line.rs`: small and
  right.
- F2. `store.rs`: a log on two pages that take turns; the argument
  for a power cut at any moment is in its head and holds. Clean.
- F3. K28 again, and larger than counted before. Serving only the
  time a node was away across the install reboot: `clock_chip.rs`
  (880 lines but tests) with `parts/src/clock_chip.rs` (458),
  `src/clock_chip.rs`, `console/src/clock_chip.rs` (774), the node's
  reading of the board's clock chip at boot before the core's first
  event; `kept.rs`'s `away_us`, `away_ends`, `awaits_reading` and the
  mark word; `given_back.rs`'s `keep`/`kept` and `hold`/`held`;
  `watchdog.rs`'s `reboot_us`; `bark-image`'s `boot/time.rs`. With
  K28, E2 and I5 this is some 5 000 lines and the one use of the
  clock chip (N4). It makes the case to count what K28 would lose.

## `bark-fw` (the node's own source whole but `bench.rs`, the parts and the console by their outlines)

No fault found.

- W1. `main.rs`: every long-lived part a task of its own, started in
  one function in an order that is stated. `release.rs` and
  `bench.rs` as two forms of one module (`build`) keep every bench
  hook out of a release without a `cfg` in the node's code: a good
  pattern.
- W2. `node.rs` (1 300 lines) holds five things: the application the
  driver runs (`LinkApp` under four traits, `OnBoard`), what the
  phone and the screen read of the core (`status`, `neighbours_page`,
  `screen`), the boot's configuration, the loop with the install,
  and the 10 s report. To split by those into files, with no change
  of behaviour.
- W3. A phone's request is followed through four places: `ready`
  wakes for it, `serve_own` takes the application's own kinds,
  `request` the core's, and `publish` answers what the step left,
  with `serving` and `scanning` on `LinkApp` as marks for one step.
  It is right, and the hardest path in the firmware to read. One
  function that says of a request who serves it (the application
  now, the core in this step, the loop after the step) would let
  the three takers read from it.
- W4. The tasks meet in statics: some fifteen in `ble/state.rs`, six
  in `update/phone.rs`, fourteen in `update/mesh.rs`. Each says who
  writes it, and it is the way of the executor. `update/phone.rs`'s
  five one-value cells (`POWER`, `TAKEN`, `ASKED`, `DROPPED`,
  `BEGUN`) are what other tasks read of `Phone`; one cell holding a
  small struct, as `mesh.rs`'s `STANDING`, would say so.
- W5. `ble/`: sound. `refresh` sets every value for the link before
  each request, which is simple and what makes each link's values
  its own. `Request::Core(bark_driver::Request)` goes with V2.
- W6. `update/mesh.rs` (1 470 lines): one task, its statics and the
  radio's side of them. To split in three files (the radio's side,
  the task's pass, the running image's table and pieces); no change
  of behaviour.
- W7. K28 in this crate: `tables.rs`, `carry.rs`, `clock_chip.rs`,
  `node.rs`'s `reboot_into` and the carry's tidying each step,
  `main.rs`'s mark, loader count, `Back` and the wait for the clock
  chip before the core's first event, `ble`'s `given_backs_kept`,
  `_restore` and `_hold`, `update::reboot_marked`, and `clock.rs`'s
  epoch 1 200.9 s before the boot. It confirms F3.
- W8. `phones.rs`: every change through `with`, which then tells the
  store, the mailbox, the screen and the links. Right. `to_mailbox`
  and `progress` are the copy A4 names.
- W9. Build switches for the bench: `BARK_ON_BATTERY`,
  `BARK_PERSON_BOOT`, `BARK_NO_FIX`, `BARK_NO_EXT_FLASH`,
  `BARK_IGNORE`, `BARK_UPDATE_BENCH`, `BARK_DISCHARGE_BENCH`,
  `BARK_ADV_INTERVAL_MS`, `BARK_LOADER_BENCH`. Each fails the build
  outside a bench-only image, which is right. To ask of each whether
  a scenario of the bench suite still uses it:
  `BARK_ADV_INTERVAL_MS` was for one experiment
  (`phone-link-2026-11-05.md`) and `BARK_DISCHARGE_BENCH` goes with
  E3 and I6.
- W10. `store.rs`, `turn.rs`, `gps.rs`, `display.rs`, `mailbox.rs`,
  `button.rs`, `utc.rs`, `boot.rs`, `power.rs`, `clock.rs`,
  `ext_flash.rs`: small and right.
- W11. Not read line by line: `bench.rs` and `bench/` (1 520),
  `console/` (3 300, of which 774 the clock chip's, K28),
  `parts/` (2 900: the radio's chip, the update's shared functions,
  the display, the log).

## `bark-app` (the logic read as listed; the screens by their outlines)

Read whole: `mailbox.dart`, `messenger.dart`, `sending.dart`,
`fetch_rules.dart`, `decision.dart`, the Kotlin. Read in part:
`outgoing.dart`. By their heads and outlines: `session.dart`,
`links.dart`, `link.dart`, `app_layer.dart`, `me.dart`, the other
files of `lib/`, and `lib/ui/`. No fault found.

- M1. The app is made of objects with one job each, composed in
  `app.dart`, and each file's head says its job. `decision.dart`
  (which node the phone uses: one pure function from a `Situation` to
  a `Decision`) and `fetch_rules.dart` (when the app fetches: told
  what happens, asked what is due, no timer of its own) are the
  model: the rules in one place, tested on a clock the test moves.
- M2. `mailbox.dart` (1 077 lines) is one class for four jobs: when
  to fetch, the home (make, try, a gift, remove), leaving a home, and
  the owner's commands. To split by those.
- M3. Leaving a home is some 250 lines: fetch until two quiet
  rounds, then the leave, sent once; and beside it a list of homes
  left whose leave was not answered (`LeftHome`), taken up again
  when the phone next links to such a node and reads that it still
  holds the key (`_leftHere`, `_takeUp`, two marks). `clearKey`
  already lets the person do that by hand at such a node. What the
  list buys is one of the old home's eight records freed without
  the person's hand, in the case that the home was off when they
  left. To weigh cutting the list; the app alone, no change to the
  link.
- M4. The parts are tied upward by function fields set by whoever is
  built later: `Messenger` sets seven on the session and its parts,
  `Mailbox` three on the messenger, `Sending` has four. A lower part
  so needs no knowledge of a higher one, which is right; the cost is
  that who listens is not seen where the field is declared. Leave,
  but name the setter in each field's comment where it is missing.
- M5. `sending.dart`: sound. A give-back or a notice that comes
  before its write's answer is held and acted on after
  (`_heldBack`, `_heldNotices`): needed, as a notification may
  overtake the answer.
- M6. `outgoing.dart` stores every kind in one flat form, each
  kind's absent fields at fixed values (`part`, `of`, `answered`,
  `reactionSent` for a card). A form a kind, holding what the kind
  carries, would say what is true; it changes the stored layout
  (`bark.json`), so it rises that file's version.
- M7. `fetch_rules.dart` has seven reasons to fetch and some twenty
  fields, as the specification's table (S-notes, "Mailbox", When the
  app fetches). The code is as simple as the table lets it be. The
  question is the table's: which of the seven reasons the phone's
  log shows firing in use. To count from the debug log before
  proposing a row's removal.
- M8. `lib/ui/common.dart` (1 125 lines) is a drawer of unrelated
  things: labels of a sent message's state, time formats, the help
  sheet, the connection line, small widgets. To split by subject.
  `_MapScreenState` (700 lines) and `_ThreadScreenState` (740) are
  each one state object for a whole screen; to look at when the
  screens are read.
- M9. `link.dart` and `app_layer.dart` are the Dart forms of
  `bark-link` and `bark-app-layer`, checked against `vectors.json`.
  Two implementations of the encodings is what two languages cost;
  the shared vectors are the right bond.
- M10. Kotlin (736 lines): one engine for the process, the
  foreground service, three receivers. Each says which Android rule
  shapes it. Right.

## `bark-cli` (by its heads and outlines)

- T1. The shape is right: a transport trait (`link.rs`) with BlueZ
  under it and a fake node for the tests, the steps a phone takes
  above it (`phone.rs`), the output one fact a line (`show.rs`). It
  uses `bark-link` and `bark-app-layer` as the firmware does, so it
  holds no encoding of its own.
- T2. `person.rs` holds, in Rust, what `messenger.dart` holds in
  Dart: a text split into parts, sealed as a first message or a box,
  and a payload opened against each contact. The rules of the payload
  are so written twice above the codecs. Whether `seal_text` and
  `open` belong in `bark-app-layer`, where the simulator's people
  could use them too, to look at when the tool is read line by line.

## `bark-sim` (by its heads and outlines; read whole on 2026-12-09)

- X1. The engine's rule is good and is kept: everything is a heap
  entry, a run is a pure function of its scenario, and what a run
  adds around the engine is a part with its own state and module that
  the engine calls at named points. The counting modules
  (`addressed`, `tables`, `handovers`, `skips`, `sleepy_data`,
  `carried`, `checks`, `holders`, `notices`, `boots`, `margin`) each
  say that they change no draw and no decision.
- X2. `Sim` has 90 fields. Some twenty are one vector a fact of a
  node, beside `nodes: Vec<NodeState>`: `xy`, `sites`, `ids`,
  `positions`, `names`, `external`, `powered`, `boot_at`,
  `booted_at`, `pending_boot`, `clocks`, `sleepy_since`,
  `avail_rng`, `stored`, `batteries`, `next_tx`, `store_writes`,
  `gps_fault`, `gps_error`, `receivers`. A node's facts in one
  struct, or three (where it is, its power, its receiver), would
  shorten `Sim::new` and `setup` (570 lines together) and make "what
  is a node here" one place to read. No change of a run's result:
  the summaries of the scenarios must stay byte for byte.
- X3. `metrics.rs` (2 050) and `summary.rs` (1 990) are the two
  largest files after the engine: every counter is declared in one,
  and written out in the other. To look, when they are read, at
  whether a counter can be declared once with its name in the
  summary.
- X4. `review2.rs` is four tests named for a review, not for what
  they test. To move each to the module it tests.
- X5. The oracles and gaps of the model are in memory
  ("Simulator blind spots") and in `docs/simulator-design.md`; not
  read again here.
- M11. `links.dart`, read whole (1 067 lines): one class for
  Android's leave and the person's scan, the making of links with
  Android's bonds, the search's loop, and what the screens say of
  the search; some twenty-five fields. Its head argues for one
  object, as each calls the next. The search's loop with its
  counters (`_missed`, `_guestMissed`, `_guestLeft`, `_scanned`,
  `_had`, `_dropped`, `_lastRound`, the round's completers, the
  signal) is a part of its own that calls the linking through three
  functions; to split it out. The bond cases (`bondKept`, `unseen`,
  `moved`, `pairAgain`) each cite the bench run that needed them and
  stay.
- M12. `decision.dart` says that nothing else decides, and
  `Links._roundDone` then counts the misses and gives the guest's
  node up by the same test `_round` made (`guestMissed + 1 >=
  ownGone` there, `++_guestMissed >= ownGone` here). The two agree
  today. For the rule to hold by construction, `decide` would hand
  back the counters as they stand after the round, with the
  decision.
