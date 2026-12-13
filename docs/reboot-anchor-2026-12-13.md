# A sleepy node's stored anchor is kept by its heartbeat (2026-12-13)

Roadmap D289. The owner chose, on 2026-12-13, the middle form compared in
`docs/burst-timing-2026-12-13.md` ("A sleepy node's reboot"): keep the stored anchor,
its address and the beats at once; listen for it as a first rotation does; keep it
only by its heartbeat. Then the general rule for an anchor with no timing goes. This
change comes after D288, which puts the timing in a relay's burst, and relies on it.

## The rule

A sleepy node that boots with a stored anchor takes it at once, with its address, and
beats to it at once and again within 5 to 15 s, as now. It listens for it up to two
worst-case rotations, 390 s; a heartbeat of the anchor that times its slots ends the
listen and keeps the anchor. Its other frames keep nothing: at the listen's end the
node takes the strongest relay that holds mail it heard, or is in anchorless mode.

## The change

| | is | will be |
|---|---|---|
| the reboot's listen | a worst-case rotation, 195 s | two, 390 s, as a sleepy node's first rotation |
| ended at once by | a heartbeat of the anchor that times its slots | the same; with D288 every heartbeat of a relay does, its burst's and its answers' among them |
| at its end, the anchor's other frames heard (a delivery, an ACK, a status answer, a piece) | the anchor kept, with no timing | nothing kept on them |
| at its end, nothing of the anchor heard | the strongest relay heard that holds mail, without the margin, else anchorless mode | the same |
| a boot by a person | the burst; the anchor's answer, a heartbeat with timing, ends the listen in about 3 s | the same; if that answer is lost, the listen goes on to 390 s |
| an anchor with no timing (Asleep) | no watch: a miss each worst-case rotation from when it was taken or last listened for, a listen at the second | gone: no node has one but D276's |
| D276's anchor kept unheard | "as a node that has heard no heartbeat of its anchor that times its slots", a miss each worst-case rotation, a listen at the second | its own rule: two worst-case rotations asleep after each listen, then a listen; the figures unchanged, 195 s of each 585 s, about 2.1 mA |
| "A listen for the anchor", its last sentence | 34 minutes, or 585 s for a node that never heard the timing | 34 minutes |
| a listen for the anchor at other times (the ninth miss; an anchor turned carried or sleepy) | kept by any frame of the anchor | the same |
| the stored record, the link, the air | | unchanged |

**The anchor not kept.** The node takes another anchor or none, as at any change:
its address becomes the new anchor's position, or its own in anchorless mode
("Addresses"); senders keep the old one until they learn the new; what the old anchor
holds for it waits there for a beat that does not come, as a holder does not forward
mail to a node's new anchor ("Delivery queue"). The beats at once have already
fetched what the old anchor held at the reboot, if it heard them.

**A node that knows no position** (D276) stores no anchor: a carried sleepy node and
one with no place do a first startup at every boot. Unchanged.

**Why two rotations.** After an update the anchor restarts with its nodes. Its first
slot comes within T, up to 15 s, of its boot, and its slot on a node's channel up to
twelve intervals later: 195 s and the lateness after its boot, past a listen of 195 s.
A second rotation also gives a lost heartbeat a second chance before the address
moves.

## Cost

From "Relay choice" and the specification's receive current, 5.8 mA:

| | today | D289 |
|---|---|---|
| the listen, anchor's heartbeat heard | ends at it: 65 s on the mean, 0.10 mAh; 195 s at most, 0.31 mAh | the same; up to 210 s where the anchor restarts with the node |
| every heartbeat of the anchor lost in the listen, another frame heard | the anchor kept with no timing: 195 s of each 585 s, 0.31 mAh a round, until a listen hears the heartbeat; at p = 5 % about 0.7 % of reboots, 4 % at p = 15 % | 390 s once, 0.63 mAh, then another anchor; the anchor lost at about p^3.3, 5e-5 at p = 5 %, 0.2 % at 15 % |
| nothing of the anchor heard | 195 s, 0.31 mAh, then another anchor | 390 s, 0.63 mAh, then another anchor |

The cell is 767 mAh (node.md "The battery"): no case costs a thousandth of it.

## Ways an anchor could be held with no timing, checked

The code on `main` (`01dfe80c`) with D288 applied. A node has no watch for its anchor
when the anchor's neighbour entry is missing or not `slotted` (`expect_from_entry`
falls back to `Expect::Rotation`), or when the anchor is kept unheard (D276).

| way | where | with D288 and D289 |
|---|---|---|
| an anchor taken from a table entry: the first choice and its end, a listen's end, a widened watch's miss (`heard_since`), an anchor turned carried or sleepy (`anchor_left`), a node that turns sleepy (`anchor_turned_sleepy`) | entries are made only by heartbeats (`Node::heard`); `slot_heard` sets `slotted` | every heartbeat without the sleepy flag times its sender's slots (D288), so every relay's entry is `slotted` |
| an entry whose slots are forgotten | `burst_heard` on a relay's burst | gone with D288 |
| an entry marked sleepy (`beat_heard`, `slotted = false`) | the relay turned sleepy | holds no mail, so is never taken; the anchor that turns sleepy is left, and a listen keeps no anchor last heard sleepy or carried |
| the anchor's entry dropped | expiry, or a newcomer's place | the anchor's entry is pinned (`pin_anchor`), whatever its age |
| a reboot with a stored anchor, no entry | `resume_anchor`, `listen_after_reboot` | kept only by a heartbeat that times its slots, which makes the entry; else another anchor, from a timed entry |
| an anchor's timing lost: it restarted, its slots moved | its watch misses | the entry keeps its old slots, so the node has a watch: it widens, takes a relay heard since the first miss unless a frame of the anchor was heard, and listens at the ninth miss, whose heartbeat times the new slots; while it misses, D275 counts the anchor as not heard. Never a node with no timing |
| a listen for the anchor kept by its other frames (the ninth miss; carried or sleepy) | `listen_ended`, `Listened::Heard` | the entry is `slotted`, by the anchor's taking or an earlier heartbeat: the node watches by the old timing, as "34 minutes" says |
| following an anchor to a new home channel | `follow_anchor`, `expect_from_entry` | the entry's slots give the new channel's |
| a node that never sleeps (`sleepy_listens`) | a configuration switch | no watch by design, not a protocol state |
| D276's anchor kept unheard | `follow_afresh(true)` | on purpose, its own rule |

None is left but D276's. D275's rules (the anchor counted not heard while a watch
misses or a listen has not heard it, and the own message's last resort) rest on
misses and listens, not on the rule that goes; a reboot's listen counts as a listen
for them.

Nothing found makes the removal unsafe. Two things to watch in step 4: the code's
fallback in `expect_from_entry` becomes unreachable but for D276 and the switch, and
should say so rather than stay a silent path; and the trace `ListenWhy::Silent`'s
"or it has no timing for the anchor and missed twice" is then D276's alone.

## The plan

**Step 3.** Two agents apart review the specification's change: whether any path
leaves an anchor with no entry or an entry not `slotted` outside D276 (the table
above is the list to break); the reboot's listen against a boot by a person, an
anchor that restarts with its nodes, an anchor that turns carried or sleepy during
the listen, and a widened watch in progress; the cost figures.

**Step 4, the code.**

- `relay/anchor.rs`: `Follow::Listen` gains the listen's length or its reason, so
  that `listen_ends` gives 390 s for a reboot's; `listen_ended` keeps a reboot's
  anchor never at the end (a heartbeat that times its slots has ended it at once,
  `anchor_timed`), so a frame heard keeps nothing there. `Expect::Rotation` serves
  only the unheard anchor: name it so, and have `expect_from_entry` without a timed
  entry assert or fall to it only under `sleepy_listens`. `missed_again`'s
  `opened.is_none()` branch is then the unheard anchor's.
- `relay/boot.rs`: `resume_anchor` as it is; `listen_after_reboot` starts the longer
  listen.
- `event.rs`: `ListenWhy::Silent`'s comment; `ListenWhy::Reboot` stays.
- `core-interface.md`: nothing changes in the interface; check §6 sizes if `Follow`
  grows.

**Tests.** A reboot whose listen hears the anchor's heartbeat keeps it and watches; one
that hears only its DATA and ACKs takes the strongest relay heard at 390 s, or is
anchorless with none; one that hears nothing until 300 s and then the heartbeat keeps
it; a boot by a person ends the listen at the anchor's answer; an anchor that turns
sleepy during the listen is left at its end; D276's unheard anchor still listens 195 s
of each 585 s; a property test over the existing anchor tests that no node outside
D276 is ever in `Expect::Rotation` after its listen.

**Step 6, the simulator**, against `main` and against D288 alone, the same seeds,
within half the machine:

- `sleepy-mass-own-reboot.toml` and `sleepy-mass-reboot.toml`: 400 fixed sleepy nodes,
  which store their anchors, reboot together around relay C; no result of them is
  recorded in `docs/`. And a variant in which C reboots with them, as after an update.
  Count: anchors kept, changed and lost to anchorless mode at the listen's end, and
  why (heartbeat heard, other frames only, nothing); each listen's length, the share
  that ran to 390 s; beats in the first 15 s, sent, lost to collision and heard by C;
  messages C held for them across the reboot, delivered and their delay; the nodes'
  radio in the hour after; anchor changes, as address changes, which the simulator's
  senders do not feel and so are counted, not read from delivery.
- `herd-after-update.toml`: unchanged by D289 (no stored anchors); run to confirm.
- `anchor-restart-quiet` and `anchor-restart-crowded`: the widening watch, unchanged.
- `review-s4-small` and `district`, four seeds: delivered, listens by reason, the
  traces of the rule that went (none should fire outside D276), sleepy current.

**Step 6, the boards.** A sleepy node and its anchor on the bench: reboot the sleepy
node by a new image and see it keep the anchor at the anchor's heartbeat; then with
the anchor off, see it listen 390 s and go anchorless; then reset both together and
see it keep the anchor within 210 s.
