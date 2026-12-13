# Three rules removed: the own message's hold, the drain before an install, the flush at a first far fix (2026-12-13)

Steps 1 and 2 of a protocol change (`AGENTS.md`, "Changing the
protocol"). `five-special-cases-2026-12-13.md` measured eight rules with
and without; the owner approved removing three of them. For each this
note says what is and what will be, what changes on the air, the phone
link and the stored layouts, what could go wrong and how it will be
shown, and holds the plan. Rules 1 and 3 (roadmap D285, D287) are
specified and built here; rule 2 (D286), the drain, was measured in five
forms and specified apart, and waits for the owner's choice. The note
also reports on a fourth rule,
the watch of a sleepy node that knows no timing for its anchor, which
stays.

The image version moves with the next release as it always does; what
else counts up is said under each rule (`AGENTS.md`, "Versions before the
first deployment").

## 1. The own message's doubling hold (D285)

| | is | will be |
|---|---|---|
| a node's own application's message, refused, another candidate left | routed round the refuser at once (D115) | the same |
| the same, no other candidate left | waits the k-th ban after silence after its k-th refusal in a row, 1.58 s doubled k − 1 times up to 61 s, or the told wait if longer (spec "Bans", its paragraph on the own message) | waits for the refuser's ban, the wait the refusal told, as a forward does (spec "Next hop", Refusers) |
| the origin's count of refusals in a row | kept, gone round or not, reset when the message is taken or dropped | gone |
| "Choosing what to send", step 2 | a packet that waited for a ban or "a wait of its own (the node's own message, refused)" | a packet that waited for a ban |
| a sleepy node's own message, refused | back to its application with the told wait | the same; "Bans" says so in place of the sentence that the own message "does the same" |

**On the air, the link, the store.** Nothing changes; nothing counts up.

**What could go wrong.** A relay origin alone with a refuser offers again
each time the told wait ends. The told wait for want of room counts the
refused frame, its ACK and every queued frame as many times as its
hand-over may send it (D262), so it is a ban only when the refuser's
bucket lacks no more than one frame; an origin then offers once a ban,
the 9 % of the refuser's channel the hold was kept against (round eight
of `pushback-2026-11-03.md`). That is what any forward refused by the
same node already does, and the refuser chose the wait. Measured: refusals
0 to 5 % more on the corridor, the air per delivered text unchanged.

**How it will be shown.** Tests: `the_application_s_refused_message_alone_waits_for_the_refuser`
(`relay/tests.rs`) asserts the offer at the told wait, not later; a new
test refuses the same message twice in a row with a one-ban wait and finds
the second offer one ban after the second refusal, not two.
Simulations: the corridor with its end relays writing to each other at 1 s
and 0.25 s (the measurement's scratch scenarios `corridor-ends-1s.toml`,
`corridor-ends-025s.toml`, added as scenarios), seeds 1 to 3, expecting
the measured gain; S4 and the district, where the hold never acts,
unchanged to the message; `district-x64` for relay origins under overload.

## 3. The flush at a first far fix (D287)

| | is | will be |
|---|---|---|
| a relay that holds mail, at its first far fix | sends each message in its delivery queue once with the long preamble, one attempt, and marks it flushed (spec "Position", "Delivery") | nothing |
| a relay carried on external power, flagged so after 72 s of far fixes | its unmarked messages flushed the same way (`motion.rs` `far` is true while carried) | nothing |
| a relay that turns sleepy | flushes the messages not marked, then hands on what is left | flushes every message, then hands on what is left |
| a leave ended without the turn, by the button or by external power | the marks stay, so a later leave skips those messages | the marks go with the leave: a later leave flushes them again |
| the carried slot's flushed mark (D201) | kept across a reboot into a new image | not kept: a reboot ends the leave; the slot's bit is written 0 and not read, the slot otherwise as it was |

**What the general rules do with mail held by a relay that moves away.**

- *On battery*, as most relays a person picks up are: after 72 s of far
  fixes it is carried, and a relay on battery that turns carried turns
  sleepy at once (D152). It takes no more mail, owns nothing by position,
  flushes every message it holds once, listening until each has had its
  attempt or for a delivery TTL, and hands on what is left as forwards
  from here toward their addresses (spec "Sleepy nodes", Turning sleepy).
  The only change is that the flush comes 72 s later and covers every
  message.
- *On external power*, in a car or on a power bank: after 72 s it is a
  carried relay. It keeps the mail it holds and takes no new mail, owns
  nothing by position (spec "Nodes", "Sleepy nodes"), and its sleepy nodes
  leave it as they hear its carried heartbeat (spec "Relay choice", An
  anchor that turns carried or sleepy). What it holds goes at a beat of
  its node that it hears, in the window or with the long preamble, or at
  once to its node heard as a relay (spec "Delivery"). Stale after a
  delivery TTL, a message stays, as a carried relay takes no newer one to
  need its place. It is handed on when the relay is unplugged and turns
  sleepy, and is held as any relay holds mail once the relay is fixed
  again, after four hours still. A reset loses it, as a reset loses
  anything held in RAM.
- *A stray far fix*, as from GPS wander indoors (O16), at a fixed relay:
  today a flush of its whole queue, up to 15.3 s of air, with every
  message marked so that a later leave skips it; now nothing.

**On the air.** Fewer frames with the long preamble. **The link.**
Nothing changes. **The store.** The carried slot's flushed bit is written
0 and not read; the slot's length and every other field stay. The slots
carry no version of their own: each lives for one reboot, and an older
image's bit, read by a newer one, is ignored.

**What could go wrong.** Nothing new: with the flush, too, a relay
carried on external power kept its sleepy nodes' mail beyond their reach,
as no flush frame delivered anything in the measured runs (in the
district on power banks, lost in the network 22.0 with the flush and 26.5
without, the seeds' ranges 10 to 34 and 13 to 40).

**A fault that exists today, not made by this change.** A relay carried
on external power, or fixed again at a new place after four hours still,
keeps the mail it held for its old sleepy nodes until it is unplugged, or
until a reset loses it. Its sleepy nodes have anchored elsewhere and beat
on another channel, and nobody owns their old address by that relay's
position any more. A hand-on at the turn to carried, as at a turn to
sleepy, would mend it. It is not proposed now: the measured runs show no
loss that asks for it, and it is a change to the protocol of its own.

**How it will be shown.** Tests: `tests/carried.rs`
`the_first_far_fix_flushes_the_delivery_queue_once` becomes a test that a
far fix, and the turn to carried on external power, send nothing, and
that a relay carried on battery flushes every message at its leave and
hands on the rest; a leave ended by the button and begun again flushes
every message again; a message carried across a reboot comes back
unmarked. Simulations: the district and `district-powerbank.toml` (the
measurement's scratch scenario, added as a scenario), seeds 1 to 4,
expecting no difference beyond noise; S4 unchanged where no relay walks.

## The watch of a sleepy node that knows no timing for its anchor

Examined at the owner's question; the specification does not change.

**The rule** (spec "Relay choice", Asleep): a sleepy node that has heard
no heartbeat of its anchor that times its slots counts a miss each
worst-case rotation, 195 s, from when it took the anchor or last listened,
and at the second listens for the anchor a rotation.

**The owner's point**: every relay heartbeat carries its timing or is on
time, so a sleepy node should never be without its anchor's timing. That
is true of what a heartbeat carries, with one exception: a burst's
heartbeats, with the ping flag, carry none (spec "Heartbeat", slots). But
a node learns the timing only by hearing such a heartbeat, and a sleepy
node asleep hears its anchor only in its watches, which need the timing.
In the code (`relay/anchor.rs`) the state is `Expect::Rotation`, set by
`expect_from_entry` whenever the anchor has no neighbour entry or its
entry is not `slotted`. It arises so:

1. **An anchor taken from an entry with no timing, without a listen.**
   A sleepy node's entry for a relay made by a heartbeat of the relay's
   burst, as at its power-on or its button, is not slotted
   (`Neighbours::heard`; a sleepy node does not clear a timing it has on a
   ping). Three ways take a relay with no listen after: a widened watch
   that misses takes the strongest relay heard since the misses began
   (`missed_again`); an anchor that turns carried or sleepy is left for the
   strongest other live relay (`anchor_left`); a relay that turns sleepy
   takes the strongest it knows (`anchor_turned_sleepy`).
2. **A stored anchor after a reboot.** The node has no entry for it and
   listens a rotation at once. A heartbeat that times the slots ends the
   listen with the timing; if it hears only other frames of the anchor, a
   DATA, an ACK or a burst's heartbeat, it keeps the anchor with no entry
   that times it.
3. **A first choice or a listen that took a relay heard only by its
   burst** in a rotation awake, its slot heartbeat on the node's channel
   lost or skipped.
4. **A node with no place keeps a silent anchor unheard** (D276): this uses
   the same count and listen on purpose and stays whatever is decided here.

**How long it lasts.** Until the node hears a heartbeat of the anchor that
is not a burst's (`anchor_timed` then sets a watch). Asleep it hears one
only in the 3.39 s window after its beat, once in about 38 beats at a
130 s rotation, so in practice in the listen the rule begins at the second
rotation: at most 390 s and then the rest of a rotation, 585 s, and less
if a window catches one. Where the anchor is gone, that listen is what
finds it out, and its end takes another relay or leaves the node in
anchorless mode.

**Verdict: keep.** Without the rule the state still arises in each way
above, and it ends only by chance: about 2.4 hours on average with the
anchor there, and never with the anchor gone, the case the measurement did
not meet (none of its scenarios lost an anchor in the node's first minutes
with it). Taking as an anchor only a relay whose slots are known would
remove ways 1 and 3 but not 2 and 4, which need the same count and listen,
so it would add a condition and remove no rule. If the owner wants the
measurement to decide, a trace of the way each such anchor was taken would
say which of 1 to 3 gives S4's 72 to 77 listens a run.

One sentence near the rule is loose: "A node that hears its anchor's
other frames and never the heartbeats that time its slots so keeps it,
and listens a rotation in each 34 minutes" holds for a node with an old
timing, whose watch widens to a listen at the ninth miss; with no timing
at all it listens one rotation in three, as the rule says. To be made
exact in the next polish.

## The plan for rules 1 and 3

3. **Review** of this change to `protocol.md` and the roadmap: done
   2026-12-13 by two agents apart; their corrections are in (the
   sentence in "Bans", the flush's wording, the flushed mark, D71 and
   D201 marked revised).
4. **The code's shape**, as built.
   - Rule 1: `relay/forward.rs` `refused`: the `GoesRound` arm loses the
     own message's branch; `OwnMessage::refusals`, `set_own` and
     `goes_elsewhere`, which only that branch used, go;
     `tables/budget.rs` `hold` stays, now said to be the ban after
     silence (`tables/neighbours.rs`).
   - Rule 3: `relay/delivery.rs` `feed_direct` flushes only while
     `leaving()`; `relay/motion.rs` `far` keeps its use in `relay/gps.rs`;
     `relay/power.rs` `relay_on` clears every flushed mark where a leave
     ends without the turn; `relay/drain.rs` `HeldAt::Delivery` loses
     `flushed`, and `bark-node/src/carry.rs` writes the bit 0 and reads
     nothing of it, the slot's layout otherwise unchanged, so nothing
     counts up.
   - Nothing in `core-interface.md`, `bark-fw/README.md` or the app spoke
     of either rule; the simulator's comments on the far fix's flush are
     corrected.
5. **Build**, done 2026-12-13 in one checkout, no version bumped. Tests:
   `routing.rs` `a_relay_origin_holds_its_message_for_a_banned_neighbour`,
   which encoded the doubling, becomes
   `a_relay_origin_alone_with_its_refuser_offers_once_a_told_wait`, each
   offer within a second after the wait told, and fails on the old code;
   `relay/tests.rs` `the_application_s_refused_message_alone_waits_for_the_refuser`
   asserts the offer at the told wait, not later, for one and four bans.
   `carried.rs` `the_first_far_fix_flushes_the_delivery_queue_once`
   becomes `a_far_fix_and_the_turn_to_carried_on_external_power_flush_nothing`;
   `power.rs` gains `a_leave_ended_and_begun_again_flushes_again`, and
   `a_relay_unplugged_that_turns_carried_turns_sleepy_at_once` counts its
   one flush as the leave's. The firmware image is 376 bytes smaller,
   596 344 bytes; its static RAM is unchanged. Still to do: review, then
   an adversarial review.
6. **Measured**, `main` against the build, the same seeds:

   | | before | after |
   |---|---|---|
   | `review-s4-small`, seeds 1 / 2: delivered | 2 527 / 2 526 | the same, every figure |
   | district, seeds 1–4: delivered | 444 / 470 / 448 / 450 | 441 / 468 / 452 / 447 |
   | district: lost in the network | 2 / 2 / 4 / 1 | 2 / 0 / 5 / 0 |
   | corridor, ends every 1 s, seeds 1–3: delivered | 2 231 / 2 211 / 2 235 | 2 273 / 2 295 / 2 268 |
   | the same: p50, s | 5.4 / 6.7 / 5.9 | 5.0 / 4.8 / 5.3 |
   | corridor, ends every 0.25 s: delivered | 2 133 / 2 181 / 2 214 | 2 162 / 2 189 / 2 224 |
   | district on power banks, seeds 1–12: delivered | 16 215 | 16 226 |
   | the same: lost in the network, mean [range] | 22.2 [10..34] | 23.8 [13..47] |

   The corridor reproduces the measurement of rule 1 to the text. The
   power-bank losses rose in seeds 1 to 4 and fell in four of seeds 5 to
   12: noise, with deliveries the same. No flush delivered a message held
   at a first far fix in any run, before or after. The corridor
   scenarios stay out of the repository: the routing test above now
   holds what they showed. Then, when a car is to hand, a relay on a
   power bank driven away from its sleepy nodes.
