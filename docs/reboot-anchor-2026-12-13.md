# A sleepy node's stored anchor is kept by its heartbeat (2026-12-13)

Roadmap D289. The owner chose, on 2026-12-13, the middle form compared in
`docs/burst-timing-2026-12-13.md` ("A sleepy node's reboot"): keep the stored anchor,
its address and the beats at once; listen for it longer; keep it only by its
heartbeat. Then the general rule for an anchor with no timing goes. This change comes
after D288, which puts the timing in a relay's burst, and relies on it. Revised the
same day after an adversarial review (below, "After review").

## The rule

A sleepy node that boots with a stored anchor takes it at once, with its address, and
beats to it at once and again within 5 to 15 s, as now. It listens for it, with no
watch, 390 s; a heartbeat of the anchor that times its slots ends the listen and
keeps the anchor. A DATA the anchor addresses to the node in the listen makes the
listen last at least a worst-case rotation after it (after the second review,
below). The anchor's other frames keep nothing: at the listen's end the node takes
the strongest other relay that holds mail heard in the listen by a heartbeat that
times its slots, or is in anchorless mode. A sleepy node's own anchor, heard when its table is full, takes the
place of the entry heard longest ago.

## The change

| | is | will be |
|---|---|---|
| the reboot's listen | a worst-case rotation, 195 s | 390 s; at least a worst-case rotation after the last frame the anchor sends to the node |
| ended at once by | a heartbeat of the anchor that times its slots | the same; with D288 every heartbeat of a relay does, its burst's and its answers' among them |
| a frame of the anchor to this node (a DATA to it, the ACK of its hand-over) | keeps the anchor at the end | lengthens the listen; keeps nothing by itself |
| the anchor's other frames (a delivery to another node, an ACK to another, a status answer, a piece) | keep the anchor at the end, with no timing | keep nothing |
| at its end, the anchor's heartbeat not heard | the strongest relay heard that holds mail (by any frame, the anchor among them), without the margin, else anchorless mode | the strongest other relay that holds mail heard in the listen by a heartbeat that times its slots, without the margin, else anchorless mode |
| switching during the listen | none, "an anchor with no neighbour entry, as after a reboot" | the same after a reboot that kept no table; after the reboot into a new image, which keeps the table, the anchor has its entry and the 8 dB margin applies, as at any time |
| a boot by a person | the burst; the anchor's answer, a heartbeat with timing, ends the listen in about 3 s | the same; if that answer is lost, the listen goes on |
| the anchor heard when the table is full | turned away by the eviction steps if none gives way | takes the place of the entry heard longest ago |
| an anchor with no timing (Asleep) | no watch: a miss each worst-case rotation from when it was taken or last listened for, a listen at the second | gone: no node has one but D276's |
| D276's anchor kept unheard | "as a node that has heard no heartbeat of its anchor that times its slots", a miss each worst-case rotation, a listen at the second | its own rule: two worst-case rotations after each listen, then a listen; the figures unchanged, 195 s of each 585 s, about 2.1 mA |
| "A listen for the anchor", its last sentence | 34 minutes, or 585 s for a node that never heard the timing | 34 minutes |
| a listen for the anchor at other times (the ninth miss; an anchor turned carried or sleepy) | kept by any frame of the anchor | the same |
| the stored record, the link, the air | | unchanged |

**The anchor not kept.** The node takes another anchor or none, as at any change:
its address becomes the new anchor's position, or its own in anchorless mode
("Addresses"); senders keep the old one until they learn the new; what the old anchor
holds for it waits there for a beat that does not come, as held mail is not moved
("Delivery queue"). The beats at once have already fetched what the old anchor held at
the reboot, if it heard them, and while it sends that the listen goes on.

**A node that knows no position** (D276) stores no anchor: a carried sleepy node and
one with no place do a first startup at every boot. Unchanged.

**Why 390 s.** An anchor's first slot comes within T of its boot, and its slot on the
node's channel within 12 × T more: its heartbeat there comes within 13 × 15 s and the
lateness, 195.9 s, of its boot. A listen of 390 s hears it from an anchor that
restarts up to 194 s after the node, as in an update over the mesh. For an anchor that
does not restart the listen holds two to six of its slots on that channel, 30 / T;
one with T of 13 s or more holds two.

**A frame to the node.** An anchor that delivers to the node, or takes its message,
in the listen is there and serves it: the link has worked both ways, with its retries.
Dropping it for want of a heartbeat would move the address and strand the mail sent to
the old one, a loss, to save listening. So the listen goes on, a rotation at a time
from the last such frame, until the anchor's heartbeat. It needs no other bound: the
anchor's slot heartbeat comes on the node's channel each 13 × T, and the anchor sends
to the node only what it holds for it, at most 41 messages, and the ACKs of the node's
own; with neither in a rotation the listen ends as above. The node is listening
meanwhile, at 5.8 mA, against 195 s of each 585 s, 1.9 mA on the mean, that the old
rule spent with the anchor kept and no timing; the extension lasts as long as every
heartbeat of the anchor in it is lost while mail flows, rotations at a chance of a few
percent each. No state without timing results. In D275's terms the anchor is heard
from that frame on: it is counted among the neighbours heard, and the node's own
message goes to it ("A sleepy node's own message"), as now.

**Only a heartbeat counts at the end.** The anchor's DATA and ACKs set its entry's
last heard time (`Neighbours::answered`), and after the reboot into a new image the
entry is kept with its old slots, so "the strongest relay heard" would re-take the
anchor by those frames and watch it by slots that moved if it restarted too. The
anchor is not among the relays the listen's end chooses from, and a relay counts as
heard only by a heartbeat in the listen, which times its slots.

**A kept entry's old timing.** The neighbour table is kept only across the reboot into
a new image (`remember.rs`, `bark-fw/src/tables.rs`), each time in it as an age, put
back on the new clock aged by the time away, which the loader's figures estimate; a
reboot of any other kind keeps no table. The kept slots are true to that estimate and
the clocks' drift for a relay that did not restart, false for one that did. The
reboot's listen keeps no watch, so it uses no kept slot; the heartbeat that ends it
times the slots afresh, and a relay taken at its end was heard by a heartbeat in it.

**The anchor in a full table.** A reboot that kept no table starts empty, and the
table can fill with other relays, 64 of them, and sleepy nodes without an anchor,
before the anchor's heartbeat on the node's channel comes; the eviction steps can then
turn it away, and the anchor kept by its heartbeat would have no entry and so no
timing. Three answers: keep the fallback with no timing for it, which is the rule this
change removes; keep the anchor only by a heartbeat the table took, which drops a
working anchor in a dense place and moves the address; or admit the anchor. The last
is the pin's own rule on the way in, as it is on the way out ("the entry never taken")
and adds no case: the anchor takes the place of the entry heard longest ago.

## Cost

From the specification's receive current, 5.8 mA. The chances are over T uniform from
5 to 15 s and a random phase of the anchor's rotation, p the share of its heartbeats
on the node's channel the node loses: the mean of p^N over the N slots in the listen,
larger than p to the mean N.

| | today | D289 |
|---|---|---|
| the listen, anchor's heartbeat heard | ends at it: 65 s on the mean, 0.10 mAh; 195 s at most, 0.31 mAh | the same; 195.9 s at most for an anchor that restarts with the node |
| no heartbeat of the anchor in the listen | 2.4 % at p = 5 %, 7.9 % at 15 %, 18 % at 30 % | 0.075 %, 0.76 %, 3.7 % |
| then, another frame of the anchor heard | the anchor kept with no timing: 195 s of each 585 s, 0.31 mAh a round, until a listen hears the heartbeat | if a frame to the node: the listen goes on a rotation at a time; else another anchor after 390 s, 0.63 mAh |
| nothing of the anchor heard | 195 s, 0.31 mAh, then another anchor | 390 s, 0.63 mAh, then another anchor |

Losses are not independent: a slot heartbeat skipped on a busy channel is not sent
later, and in a herd every node of the anchor loses the same one, so the chances
above are the least. The cell is 767 mAh (node.md "The battery"): no case costs a
thousandth of it.

## Ways an anchor could be held with no timing, checked

The code on `main` with D288 applied. A node has no watch for its anchor when the
anchor's neighbour entry is missing or not `slotted` (`expect_from_entry` falls back
to `Expect::Rotation`), or when the anchor is kept unheard (D276).

| way | where | with D288 and D289 |
|---|---|---|
| an anchor taken from a table entry: the first choice and its end, a listen's end, a widened watch's miss (`heard_since`), an anchor turned carried or sleepy (`anchor_left`), a node that turns sleepy (`anchor_turned_sleepy`) | entries are made only by heartbeats (`Node::heard`); `slot_heard` sets `slotted` | every heartbeat without the sleepy flag times its sender's slots (D288), so every relay's entry is `slotted`; a kept entry with old slots is not taken at the reboot's end, which counts only heartbeats heard in it |
| an entry whose slots are forgotten | `burst_heard` on a relay's burst | gone with D288 |
| an entry marked sleepy (`beat_heard`, `slotted = false`) | the relay turned sleepy | holds no mail, so is never taken; the anchor that turns sleepy is left, and a listen keeps no anchor last heard sleepy or carried |
| the anchor's entry dropped | expiry, or a newcomer's place | the anchor's entry is pinned (`pin_anchor`), whatever its age |
| the anchor's heartbeat turned away by a full table | `Neighbours::victim` | admitted (above) |
| a reboot with a stored anchor, no entry | `resume_anchor`, `listen_after_reboot` | kept only by a heartbeat that times its slots, which makes the entry; else another anchor, by a heartbeat in the listen |
| an anchor's timing lost: it restarted, its slots moved | its watch misses | the entry keeps its old slots, so the node has a watch: it widens, takes a relay heard since the first miss unless a frame of the anchor was heard, and listens at the ninth miss, whose heartbeat times the new slots; while it misses, D275 counts the anchor as not heard. Never a node with no timing |
| a listen for the anchor kept by its other frames (the ninth miss; carried or sleepy) | `listen_ended`, `Listened::Heard` | the entry is `slotted`: the node watches by the old timing, as "34 minutes" says |
| following an anchor to a new home channel | `follow_anchor`, `expect_from_entry` | the entry's slots give the new channel's |
| a node that never sleeps (`sleepy_listens`) | a configuration switch | no watch by design, not a protocol state |
| D276's anchor kept unheard | `follow_afresh(true)` | on purpose, its own rule |

None is left but D276's. D275's rules (the anchor counted not heard while a watch
misses or a listen has not heard it, and the own message's last resort) rest on
misses and listens, not on the rule that goes; a reboot's listen counts as a listen
for them, and a frame of the anchor in it counts the anchor heard.

## Found in passing

**An update's restart order.** In an update over the mesh a relay's sleepy nodes,
which gather and confirm the image too, may restart before their relay. Their listens
then end at the relay's heartbeat under its old slots; when the relay restarts after
them, its slots move, every one of its nodes misses its next watch, and the watch
widens: up to 34 minutes for a node, counted not heard meanwhile (D275), the relay's
heartbeats on their channel heard only when they fall in a widened watch. That is
older than D289: the relay's own reboot sends no burst, and with D288 its other
heartbeats retime a node only when heard in a watch aimed by the old slots. What
would mend it, to weigh in a change of its own: the relay keeps its slots across the
reboot into a new image, as its tables are kept, aged by the time away, so that its
nodes' watches stay true to the estimate's error, which the first widened watch, 1 s,
absorbs if it is under half a second. To measure first (step 6, below).

## After review

The adversarial review of the first version found, each checked in the code:

1. The figures p^3.3 and p^1.65 used the mean number of slots in the exponent;
   corrected to the mean of p^N, above.
2. A working anchor, which delivers to the node, was dropped when its heartbeats were
   lost; mended by the frame to the node, above.
3. The table is kept across the reboot into a new image, so the anchor has an entry
   there: the end now counts only heartbeats and excludes the anchor; the switching
   sentence says which reboot has no entry.
4. 390 s is derived in the specification, and no second heartbeat is claimed.
5. A full table could leave the anchor with no entry; the anchor is admitted.

## The plan

**Step 3.** Two agents apart review the specification's change again: whether any
path leaves an anchor with no entry or an entry not `slotted` outside D276 (the table
above is the list to break); the reboot's listen against a boot by a person, an
anchor that restarts with its nodes or after them, an anchor that turns carried or
sleepy during the listen, a full table, and a frame to the node in each rotation; the
cost figures.

**Step 4, the code.**

- `relay/anchor.rs`: `Follow::Listen` gains its end, so that `listen_ends` gives
  390 s for a reboot's and a frame to the node from the anchor moves it to at least
  a worst-case rotation later (where a DATA addressed to the node or the ACK of its
  hand-over is taken, beside `frame_heard`). `listen_ended` for a reboot's listen
  never keeps the anchor at the end (its heartbeat has ended it at once,
  `anchor_timed`), and chooses among relays heard by a heartbeat since the listen
  began, the anchor excluded: a field of the entry for the last heartbeat, or the
  slot heard, in place of `last_heard`, which `answered` moves. `Expect::Rotation`
  serves only the unheard anchor: name it so, and have `expect_from_entry` without a
  timed entry fall to it only under `sleepy_listens`, with a debug assertion
  otherwise. `missed_again`'s `opened.is_none()` branch is then the unheard anchor's.
- `tables/neighbours.rs`: `heard` admits the pinned ID as a newcomer in place of the
  entry heard longest ago, before `victim`'s steps.
- `relay/boot.rs`: `resume_anchor` as it is; `listen_after_reboot` starts the longer
  listen.
- `event.rs`: `ListenWhy::Silent`'s comment; `ListenWhy::Reboot` stays.
- `core-interface.md`: nothing changes in the interface; check §6 sizes if `Follow`
  or the entry grows.

**Tests.** A reboot whose listen hears the anchor's heartbeat keeps it and watches;
one that hears only the anchor's frames to others takes the strongest other relay
heard by a heartbeat at 390 s, or is anchorless with none; one in which the anchor
delivers to the node each rotation and its heartbeats are lost listens on, and keeps
the anchor at its first heartbeat; one that hears nothing until 300 s and then the
heartbeat keeps it; a boot by a person ends the listen at the anchor's answer; a
reboot into a new image with a kept table does not re-take the anchor by its DATA at
the end; the anchor heard with a full table is admitted; an anchor that turns sleepy
during the listen is left at its end; D276's unheard anchor still listens 195 s of
each 585 s; over the existing anchor tests, no node outside D276 is in
`Expect::Rotation` after its listen.

**Step 6, the simulator**, against `main` and against D288 alone, the same seeds,
within half the machine:

- `sleepy-mass-own-reboot.toml` and `sleepy-mass-reboot.toml`: 400 fixed sleepy
  nodes, which store their anchors, reboot together around relay C, keeping only what
  they stored, as after a fault, not what an install keeps; no result of them
  is recorded in `docs/`. Two variants: C reboots with them; and the likelier order of
  an update, the sleepy nodes first and C some minutes after. Count: anchors kept,
  changed and lost to anchorless mode at the listen's end, and why (heartbeat heard,
  frames to the node only, other frames only, nothing); each listen's length, the
  share that ran past 390 s; beats in the first 15 s, sent, lost to collision and
  heard by C; messages C held for them across the reboot, delivered and their delay;
  in the second variant, the watches missed after C's restart and the time each node
  is counted not heard; the nodes' radio in the hour after; anchor changes, as address
  changes, which the simulator's senders do not feel and so are counted, not read
  from delivery.
- `herd-after-update.toml`: unchanged by D289 (no stored anchors); run to confirm.
- `anchor-restart-quiet` and `anchor-restart-crowded`: the widening watch, unchanged.
- `review-s4-small` and `district`, four seeds: delivered, listens by reason, the
  traces of the rule that went (none should fire outside D276), sleepy current.

**Step 6, the boards.** A sleepy node and its anchor on the bench: reboot the sleepy
node by a new image and see it keep the anchor at the anchor's heartbeat; then with
the anchor off, see it listen 390 s and go anchorless; then reset both together and
see it keep the anchor within 196 s of the anchor's boot.

## Built

Steps 4 and 5 are in the commit that names D289, as planned, with two differences.
The end of a reboot's listen knows a relay heard by a heartbeat in it by a flag on
the entry, cleared as any listen for the anchor begins, rather than a time: the entry
keeps its 128 B. And `expect_from_entry` meets one more anchor with no timing, one
that turned sleepy, whose beats time no slots and which the node leaves at once; the
debug assertion allows that one alone. The test of a first choice whose anchor had
no entry was removed: the entry is pinned, and could be lost only by hand.

The simulator, before (the base, which is D288 alone in these scenarios) and after,
four seeds of each sleepy-mass scenario and two of the others; ± is the spread over
the seeds. "Relay with" and "relay after" are `sleepy-mass-own-reboot` with C
restarting with its nodes, and five minutes after them.

| | own reboot | | person's reboot | | relay with | | relay after | |
|---|---|---|---|---|---|---|---|---|
| | before | after | before | after | before | after | before | after |
| delivered % | 91.16 | 90.17 | 90.03 | 89.67 | 90.63 | 90.74 | 90.68 | 89.84 |
| reboot listens kept | 381 | 391 | 349 | 314 | 381 | 390 | 381 | 391 |
| took another | 0 | 1 | 30 | 43 | 1 | 1 | 0 | 1 |
| anchorless | 18 | 8 | 21 | 43 | 18 | 8 | 18 | 8 |
| listen p50 / p90 / max s | 4 / 46 / 195 | 3 / 39 / 390 | 52 / 58 / 196 | 98 / 102 / 427 | 2 / 44 / 195 | 102 / 116 / 391 | 4 / 46 / 195 | 3 / 39 / 390 |
| rotations missed with no timing | 28 | 0 | 220 | 0 | 30 | 0 | 29 | 0 |
| sleepy radio mA | 0.362 | 0.363 | 0.402 | 0.394 | 0.367 | 0.380 | 0.368 | 0.368 |
| anchor changes /1000 h | 117 | 109 | 139 | 152 | 116 | 108 | 120 | 113 |

No miss with no timing is counted after the change in any run, and none kept unheard
(no node here lacks a place). `review-s4-small`, `district` and `herd-after-update`
count none before either; their delivered, current and listens are within noise.
When C restarts with its nodes, the listens wait for its first heartbeat, about
100 s, and keep it. The person's reboot varies widely between seeds before and
after. The own reboot delivers 1.0 point less, ± 0.23 over four seeds; in its second
seed the origins gave back 180 messages as busy against 67, a cause not yet traced.

## The lost point, traced

Traced in `sleepy-mass-own-reboot` seed 2 and `sleepy-mass-reboot` seed 1 by each
message's fate and the trace, before and after. No fault of the build was found.

**The own reboot, 1.0 point.** The simulator's application offers a text as soon as
its node hears another after a boot, so all 400 nodes offer one within about a second
of the reboot. A message while the node listens for its anchor begins a burst
("Heartbeat"). Before, a listen ended at the first frame of C, at 1.2 s for most
nodes; now it ends at C's first heartbeat that times its slots, at 2.4 s for most,
nearly always the answer to someone's burst. So 366 of the 400 texts came during the
listen, against 177, and 352 nodes burst in the first 30 s, against 166. Of the texts
handed to C, 151 were refused at their origin and given back as busy, against 61: C
turned them away for the queue to their next hop (`SameHop`) and for its budget. The
texts were not lost in the network; they were refused and offered again later. The
listen itself is not the cause: its nodes still receive, its own messages go to C,
and its beats are as before.

A check of the obvious mend, no burst in a listen once a frame of the anchor has
been heard in it, made it far worse: 73.5 % delivered against 91.2, 330 of 400 nodes
anchorless after their listen. Without the bursts nobody draws C's answers, which are
what end the listens; C's slot heartbeat on its home channel, the channel all 400
nodes and their texts share, was given up by listen-before-talk at 1 827 s and
2 064 s, and the one sent at 1 945 s was heard by 79 nodes. A node whose anchor's
heartbeats are lost this way is the fault the rule now has (below).

**The person's reboot.** In each build one seed of four falls into a mode where C
decodes none of the 5 200 pings: all 400 bursts begin at the same microsecond, which
no real reboot does. Before, its nodes kept C on its other frames (253 kept, 118 took
another, 29 anchorless); now they need its heartbeat, which listen-before-talk gives
up on the shared channel as above (79 kept, 172 took another, 149 anchorless). In
the other seeds the answer to the burst ends the listen within a second, its timing
taken, as specified. The difference in delivered, −0.36 ± 0.48 point, is within the
seeds' spread.

**Which it is.** The price of the rule in a scenario that synchronises 400 nodes to
the microsecond, plus a fault the rule exposes: the listen after a reboot ends in
time only where the anchor's heartbeat that times its slots gets through, and on a
loaded home channel the relay gives up exactly that heartbeat.

## To decide

1. Whether a relay gives up its slot heartbeat when listen-before-talk finds the
   channel busy, or sends it late with its lateness, as it may already. Measured
   first: how often relays give up a slot heartbeat on their home channel under
   load, in `review-s4-small` and the mass scenarios.

   **What the specification says now.** "Heartbeat": "Retune to channel k;
   listen-before-talk, up to three checks a random 0–200 ms apart; if every check
   is busy, skip; else send; retune home", and "Each slot has at most one
   heartbeat, its slot heartbeat, sent by the procedure above from the slot's
   time; a skipped one is not sent later." The lateness row bounds it: "none
   early; at most 872.8 ms after it is due". The reason is the hearers' window:
   "A heartbeat due and not heard" expects a neighbour's heartbeat from the slot,
   less a unit and the drift, to the slot plus that lateness, about 1 s, and a
   sleeping node's watch for its anchor is as wide. A heartbeat later than that
   is outside every watch, and a node that listens all the time would hear it.

   **Measured** (the simulator's count of `HeartbeatSkipped` slot heartbeats
   against those sent, after the settle time; `skips.rs`). A run is the slots
   given up in a row on one channel by one relay, a rotation apart; the misses
   are sleeping nodes' watches for their anchor that closed unheard within 5 s
   of the anchor giving up its slot on the node's channel.

   | scenario, seeds | given up, home | given up, other channels | longest run, home / other | watches missed, after a give-up |
   |---|---|---|---|---|
   | `review-s4-small` 1, 2 | 0.10 %, 0.12 % | 0.26 %, 0.22 % | 1 / 2 | 207 of 14 810, 331 of 15 204 |
   | `district` 1, 2 | 0 %, 0.02 % | 0.05 %, 0.05 % | 1 / 1 | 0 of 1 218, 10 of 1 227 |
   | `district-x64` 1 | 1.34 % (599 of 44 872) | 1.87 % (10 093 of 538 525) | 9 / 12 | 2 338 of 8 696 |
   | mass reboots, four, 4 seeds each (spread as in 3) | 0.03–0.22 % | 0.48–0.96 % | 0–2 / 1–4 | 3–364 a run on average |
   | `sleepy-mass-own-reboot` with C, seed 3 | 0.54 % | 2.0 % | 4 / 10 | 1 329 of 9 911 |

   `district-x64` delivers 47.5 % and is overloaded; there a relay's home slot
   went unsent up to 9 rotations in a row. Elsewhere a run is one or two slots.
   What the hearers then do: a watch missed is followed by the next, a rotation
   later; a run of three on the only channel a hearer hears it on reaches the
   three rotations after which an entry ages out, which happened only where the
   longest run is 3 or more (`district-x64`, the seed above). The simulator
   counts no entry aged out by cause; anchors changed after missed heartbeats were
   4, 0 and 4 in `review-s4-small`, `district` and `district-x64` seed 1.

   **The seed above.** After its own reboot at 1800 s, C gave up its home slot at
   1913.8 s; its next on home went at 2092.5 s, 48 ms late, on a channel then
   carrying 51 651 frames in the hour against 21 450 in the same seed before the
   reboot-listen change. Of 400 reboot listens 281 ended anchorless after 390 s
   (18 in the build before it), delivery fell to 79.0 % from 93.5 %, and 1 120
   messages were given back as busy. The other three seeds of that scenario were
   unchanged within noise. A node that listens after its reboot listens all the
   time, so it would have heard a heartbeat sent late.

   **A heartbeat sent late with its timing, by these figures.** Every heartbeat of
   a relay can already tell its timing ("Heartbeat", slots), so a late slot
   heartbeat names its slot exactly. Its cost is the slot heartbeats now given up,
   each 15.68 ms with two bytes of timing: in `district-x64`, 10 692 of them,
   168 s of air against 277 526 s in all, 0.06 %; elsewhere less. It goes only
   after a clear check, as any heartbeat, so it adds no collision a sent one would
   not; but it comes when the channel has just been busy three times, so its
   chance of meeting another frame is above an ordinary heartbeat's. It would
   reach relays and nodes that listen all the time, a reboot listen among them,
   not a sleeping node whose watch closed about a second after the slot.
2. Whether any frame of the anchor in the listen after a reboot, not only a frame
   to the node, keeps the listen going a worst-case rotation after it. It keeps a
   node from leaving an anchor that is plainly there; its cost is a listen that can
   last while the anchor's frames are heard and none of its heartbeats is, at
   5.8 mA.
3. Whether the simulator's boot text, offered at once by every rebooting node, and
   its reboot groups, synchronised to the microsecond, should spread over the
   seconds a real group's boots would.

   Done in the simulator: a group's members reboot at times drawn uniformly over
   `over_s`, by default 1 s for a power cut and 60 s for a node's own reboot, as
   after an update whose nodes reboot as each finishes gathering; neither figure
   is measured, and 0 keeps the worst case. A group's boot text is off unless
   `boot_text` asks. With that, four seeds each, the build before the
   reboot-listen change against the build with it:

   | | own reboot | person's reboot | relay with | relay after |
   |---|---|---|---|---|
   | delivered % | 93.47 / 93.52 | 93.34 / 93.38 | 93.14 / 89.52 | 93.22 / 93.23 |
   | reboot listens kept | 382 / 388 | 381 / 390 | 382 / 322 | 382 / 389 |
   | reboot listens ended anchorless | 18 / 8 | 18 / 9 | 18 / 76 | 18 / 8 |
   | reboot listen p50 s | 17.5 / 76.8 | 1.8 / 1.8 | 17.9 / 130.0 | 17.5 / 76.8 |
   | sleepy radio mA | 0.360 / 0.371 | 0.357 / 0.353 | 0.359 / 0.423 | 0.363 / 0.371 |
   | missed with no timing | 4 / 0 | 0 / 0 | 4 / 0 | 5 / 0 |

   The lost point of the synchronised runs is gone: the person's reboot and the
   own reboot deliver as before. "Relay with" falls by one seed, the one traced
   under 1 above; its other three seeds move by under 0.4 points.

## Measured on D288, D291 and D292

The four mass reboots on eight seeds each, with the simulator's spread of reboot
groups: the line with D288, D292 and D291 built, against the same with this change.

| | own reboot | person's reboot | relay with | relay after |
|---|---|---|---|---|
| delivered % | 93.79 / 93.87 | 93.92 / 93.95 | 93.53 / 93.63 | 93.54 / 93.57 |
| sleepy radio mA | 0.363 / 0.362 | 0.360 / 0.360 | 0.363 / 0.364 | 0.366 / 0.365 |
| anchorless spells | 110 / 100 | 110 / 100 | 109 / 99 | 111 / 100 |
| reboot listens kept | — / 388 | — / 387 | — / 389 | — / 389 |
| reboot listens ended anchorless | — / 8 | — / 9 | — / 8 | — / 8 |

No seed collapses. In every seed of every scenario 4 to 12 of the 400 listens after a
reboot ended anchorless, and the sleepy radio drew at most 0.415 mA, the same seed's
0.413 without the change. "Relay with" seed 5, which collapsed without D291, has 4.
Delivery and current move within the seeds' spread; anchorless spells fall by 10 a
run. With D291 no relay of these runs gave up a
slot heartbeat on its home channel, which is how the collapse began.


## After the second review

Three faults mended, each with a test in `relay/tests/watch.rs`:

- **A heartbeat from another channel.** D292 made a heartbeat decoded from a channel
  other than the one it was sent on time nothing, but the anchor's such heartbeat
  still ended the listen as heard and set a watch from an entry with no slots, which
  panicked in a debug build; and a relay heard only so was marked heard by a
  heartbeat in the listen and could be taken at its end with no timing. Both now
  need the heartbeat sent on the channel heard.
- **The listen's extension.** Each ACK of the node's own hand-over from its anchor
  extended the listen by a worst-case rotation: a person sending more often than
  that kept the receiver on, at 5.8 mA, however the anchor's heartbeats fared. Only
  a DATA the anchor addresses to the node extends it now, so the listen ends at the
  later of 390 s and 195 s after the last; the ACKs answer the node's own sending and keep nothing.
- **Wording.** An anchor with no entry is one "as after any reboot but one into a new
  image, which keeps the table".

## With D294, 2026-12-14

Merged with D294's code, the boot of a sleepy node with a stored anchor
reads as one rule (spec "Relay choice", After a reboot): back from a
reboot it closed for, with the time away measured within the slots'
allowance and its anchor's slots timed in the kept table, it keeps its
watches and begins no listen, and a second miss since the boot begins
this listen; after every other reboot, a bounded or wider time away, no
table kept, the watchdog's, a power-on, and the reset button's but
between the keeping of the tables and the boot, it begins this listen at once. The
switching rule's "an anchor with no neighbour entry" now names the
reboots that keep no table: all but one the node closed for with the
time away known.
