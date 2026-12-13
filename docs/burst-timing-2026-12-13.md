# A relay's burst tells its slots, and a sleepy node's reboot (2026-12-13)

Roadmap D288. The owner decided on 2026-12-13 to put the timing in a relay's burst
heartbeats, and asked whether a sleepy node's reboot should take no stored anchor and
do as a first startup does. This note holds the change (steps 1 and 2 of "Changing
the protocol"), the ways into the state with no timing that remain, the comparison of
the boot rules, what is to decide, and the plan for steps 3 to 6.

The trace of the four ways into the state with no timing was to be read in
`docs/three-removals-2026-12-13.md` on branch `worktree-agent-adb8c9978b308003b`; the
file is on neither that branch nor its checkout. The four ways below are those the
brief names, each checked against the code on `main` (`01dfe80c`).

## Why a burst carried no timing

Not for its length: a timing costs a 13-byte heartbeat 1.28 ms and nothing on 26
("Heartbeat"). Not for the ping's answers: they are timed from the ping's end and
carry their own timing. The reason is that a relay had no slots while it sent its
boot's or its button's burst:

- D73 began a relay's slots at its first heartbeat after boot; D254 moved the burst
  out of the slots and set the first slot a heartbeat interval after the burst's
  last heartbeat, so that the burst's heartbeats were "outside the slots, as a
  relay's sleepy nodes wake by them", and told a hearer to forget the sender's slots
  on hearing a burst, "which a boot begins anew".
- D274 then defined the timing as the time from the sender's latest slot on the
  heartbeat's channel. A relay that sent its boot's burst had no slot yet, so its
  burst could not carry one, and the rule was written for every burst ("a relay's
  heartbeat, a burst's apart"). The format rejected the timing flag with the ping
  flag to match, and `Marks::slots_wait` in `relay/heartbeat.rs` held a relay's
  answers and heartbeats at a change until the slots were set.

A relay that bursts for the app already has slots; its burst went without for the
rule's sake alone.

Slots are defined backwards as forwards: a slot on channel c at time t puts one on c
at every t + n × 13 × T, n any whole number ("Heartbeat", slots). Set the first slot
before the burst and every burst heartbeat has a latest slot on its channel, up to
13 × T before it, within the two bytes' 195 s.

## The change

| | is | will be |
|---|---|---|
| a relay's first slot | a heartbeat interval after the last heartbeat of its boot's or its button's burst, gone, skipped or ended; with no burst, its first heartbeat at boot, or a random time within T after a turn to relay | set before it sends anything: a heartbeat interval after its boot's or its button's burst is due, whether the burst goes or is given up; with no burst, as it is |
| a relay before its first slot | sends only its burst's heartbeats; an answer or a heartbeat at a change waits | no such time: its slots are set before its first heartbeat |
| a relay's burst heartbeat | no timing: 13 bytes, 14.4 ms | its timing, 0 written out, as any heartbeat of a relay but a slot heartbeat on time: 14 or 15 bytes, 15.68 ms (both forms take the same seven blocks of 20 bits) |
| a burst heartbeat that starts in a slot's window on its channel | not the slot heartbeat | the same: a burst's heartbeat is never the slot heartbeat, and the slot's own goes as it does now |
| a sleepy node's burst heartbeat | no timing | the same: a sleepy node has no slots |
| a heartbeat of a relay that goes without timing | a slot heartbeat on time, and a burst's | a slot heartbeat on time alone |
| a hearer times a relay's slots by | its last heartbeat with neither the ping nor the sleepy flag | its last heartbeat without the sleepy flag |
| a relay that hears a node's burst | forgets that node's slots until its next heartbeat that times them | forgets nothing: the burst's heartbeat times them, new slots after a boot included |
| a sleepy node's watch and listen | set and ended by its anchor's heartbeats but a burst's | by every heartbeat of the anchor without the sleepy flag |
| rejected heartbeats | the timing flag with the ping or the sleepy flag | the timing flag with the sleepy flag; the ping flag with neither the timing nor the sleepy flag, which no node sends |
| a relay's burst, 13 heartbeats, on a clear band | 13 deaf times of 19.5 ms, 253.5 ms | 13 of 21 ms, 273 ms; a sleepy node's 253.5 ms |
| a ping's answer, after the ping | a random time from 253.5 ms to 2 853.5 ms | from 273 ms to 2 873 ms |
| a burst runs, after its last heartbeat | 3 748.4 ms: 2 853.5 + 872.8 + 22.08 | 3 767.9 ms: 2 873 + 872.8 + 22.08 |
| a relay's burst's airtime | 13 × 14.4 = 187 ms | 13 × 15.68 = 204 ms; a sleepy node's stays 187 ms |
| the bucket before a burst | the reply reserve after 13 heartbeats of 14.4 ms | after 13 of 15.68 ms, a relay's |
| the reply reserve | 864 ms, heartbeats counted with their timing | unchanged |
| the air's format | 1 | 1 (D208) |

The burst's 13 deaf times set the start of a ping's answer window, so that answers
come after the burst on a clear band; the window is the same for a sleepy node's
burst, which ends 19.5 ms sooner. "Capacity and sizing" counts relays' slot
heartbeats at 14.4 ms, which is unchanged: a slot heartbeat on time carries no
timing. The summary's "13 heartbeats in a quarter second" and "within 4 s" stay true
to their rounding.

Changed in the specification: "Heartbeat" (the first slot; who carries timing; the
other heartbeats' row; the paragraph on a relay before its first slot, rewritten; how
a neighbour times slots; the burst's length; the ping's answer window; how long a
burst runs), "Neighbour table" (`last_beat`), "Capacity and sizing" (the burst's
airtime), "Packet formats" (what is rejected). Roadmap: D288, and notes on D254 and
D274.

## Which ways into the state with no timing remain

A sleepy node whose anchor's neighbour entry holds no slots has no watch: it counts a
miss each worst-case rotation, 195 s, and at the second listens a rotation
("Relay choice", Asleep). In `anchor.rs` that is `Expect::Rotation`, from
`expect_from_entry` when the entry is not `slotted`.

| way | today | with D288 |
|---|---|---|
| (i) an anchor taken with no listen after it (a widened watch that misses, an anchor that turns carried or sleepy, a node that turns sleepy) from an entry only a burst heartbeat made or touched | `heard` calls `burst_heard` on a relay's entry, `slotted = false`; a sleepy node's entry made by a burst heartbeat is not `slotted` | gone: every heartbeat of a relay sets `slotted` |
| (ii) a stored anchor after a reboot whose listen heard its other frames and no heartbeat that times its slots | as below | remains: no burst is involved |
| (iii) a first choice, or a listen, that heard the chosen relay only by its burst | the choice's end or the listen's takes an entry with no slots | gone, as (i) |
| (iv) a node with no place that keeps its anchor unheard (D276) | on purpose | remains, on purpose |

No other way is left: an entry is made only by a heartbeat (`Node::heard`), and with
D288 every heartbeat without the sleepy flag times its sender's slots. In S4 the rule
fired 150 to 161 misses and 72 to 77 listens a run
(`docs/five-special-cases-2026-12-13.md`, 5); how many of those came by (i) and (iii)
is to be counted in step 6.

**(ii), exactly.** A fixed sleepy node reboots with a stored anchor
(`relay/power.rs` `power`, `relay/boot.rs` `resume_anchor`). It takes the anchor with
no neighbour entry for it, beats at once and again within 5 to 15 s, and listens
(`listen_after_reboot`, `ListenWhy::Reboot`). The anchor's slot heartbeat on the
node's channel comes once a rotation, 13 × T, 65 to 195 s; the listen, 195 s, holds
15 / T of them, one to three, 1.65 on the mean of T. If every one is lost and some
other frame of the anchor is decoded (a delivery to another node, an ACK, a status
answer, a piece), the listen ends with the anchor kept (`Listened::Heard`) and no
entry, so no timing. The node then misses a rotation twice and listens again: 195 s
in each 585 s, about 2.1 mA of radio against 0.56 mA, until one listen hears the
heartbeat.

- How often: the share of the anchor's heartbeats on that channel the node loses, p,
  to the power 1.65, times the chance of another frame heard. At p = 5 %, about
  0.7 % of such reboots; at p = 15 %, about 4 %. At a boot by a person the node's
  burst is answered by the anchor within 2.9 s, a heartbeat with timing, which ends
  the listen: (ii) needs that answer lost too.
- How long: each next listen hears the heartbeat with 1 − p^1.65; the state lasts
  585 s with that chance, two rounds with its square, so a few hundred seconds, each
  round 0.31 mAh. The address and the held mail are not touched.

**(iv)**: by D276, until the node has a place or a listen hears the anchor's
heartbeat or takes another relay; a listen in each 585 s for as long as that lasts.

## A sleepy node's reboot

**Today** (D73, D254, D274, D275, D276; "Channel at boot"; "Relay choice", After a
reboot; node.md "Implementation notes", stored state). Only a fixed sleepy node stores its anchor, ID and
position; a carried one and one with no place store none and do a first startup at
every boot.

| | its own reboot (a new image, a fault, the watchdog) | a boot by a person (power-on, reset) |
|---|---|---|
| burst | none | at once, if it has a place: a fixed node has |
| anchor | the stored one at once, with no first rotation and no neighbour entry | the same; the burst changes no anchor |
| address | the stored anchor's position, at once: unchanged | the same |
| beats | at once, and once more within 5 to 15 s: the anchor delivers what it holds in the window after | the same; the beat is the burst's heartbeat on the home channel |
| listen | for the anchor, a worst-case rotation, 195 s, ended at once by a heartbeat of the anchor that times its slots | the same; the anchor's answer to the burst ends it in about 3 s |
| that heartbeat heard | keeps the anchor and watches it | the same |
| only its other frames heard | keeps it with no timing: (ii) | the same |
| nothing of it heard | the strongest relay heard that holds mail, without the margin, and the address changes; with none, anchorless mode | the same |
| listening | to the anchor's heartbeat: 65 s on the mean, 195 s at most; 0.10 mAh, 0.31 at most | about 4 s, the burst's run |
| an anchor it can watch | in 65 s on the mean, 195 s at most | in about 3 s |

**The owner's idea, as a first startup** (no anchor stored or assumed):

| | its own reboot | a boot by a person |
|---|---|---|
| anchor | the first fixed relay it hears on its home channel, at once; each relay in reach comes there once a rotation, so in about 130 / (k + 1) s with k relays, 195 s at most; then 195 s awake, and the strongest heard, without the margin | the strongest that answered the burst, after its 4 s run; then 195 s awake, the same |
| address | none of an anchor's until the first relay; then that relay's position, and the strongest's at the end | from about 4 s |
| held mail | waits for the first beat, up to a rotation later; delivered only if the relay taken is the old anchor | from about 4 s, the same condition |
| listening | the time to the first relay and 195 s: 0.31 to 0.63 mAh, about 0.42 on the mean with one relay | 0.32 mAh |
| an anchor it can watch | at once from the first relay's heartbeat (with D288 every relay heartbeat is timed) | about 4 s |
| (ii) | gone | gone |

What first startup removes: the stored anchor in the record and node.md's row,
`resume_anchor`, `listen_after_reboot`, `ListenWhy::Reboot`, the "After a reboot"
paragraph, and the special case of an anchor with no neighbour entry ("Switching",
and `set_anchor`, `reconsider_anchor`). That is the simplest form.

What it costs: the end of a first choice takes the strongest relay heard without the
switching margin (D49), where the node kept its anchor with an 8 dB margin. Wherever
another relay is near the anchor's level, which in a city of roof relays 250 m apart
is common and with a home relay in the same building rare, the node changes anchor at
a reboot, and with it its address. Senders that have its old address (from a card or
an earlier message; the network has no lookup, "Addresses") send to the old anchor's
position; the old anchor queues those messages and "does not forward mail to a node's
new anchor" ("Delivery queue"), so they wait for a beat that does not come until the
sender learns the new address. The same holds for what the old anchor held at the
reboot. Today's rule changes the address only when the listen hears nothing of the
anchor. How often first startup would change it is not measured, and the simulator
cannot show the loss: it gives senders addresses by an oracle (simulator blind
spots).

**A middle form**: keep the stored anchor, its address and the beats at once, as
today; listen for it as a sleepy node's first rotation does, up to two worst-case
rotations, 390 s, ended at once by its heartbeat; keep it only by that heartbeat; one
that ends without it ends as a listen that heard nothing of the anchor: the strongest
relay heard that holds mail, else anchorless mode.

| | today | first startup | middle form |
|---|---|---|---|
| listening, common case | 0.10 mAh mean, 0.31 at most | 0.31 to 0.63 mAh | as today |
| listening, heartbeat lost | 195 s each 585 s until heard | as above | up to 390 s once, 0.63 mAh |
| an anchor it can watch | 65 s mean, 195 s at most | from the first relay, final after 195 s more | as today |
| address | kept unless nothing of the anchor is heard in 195 s | may change at each reboot | kept unless the anchor's heartbeat is not heard in 390 s: p^3.3, 5e-5 at p = 5 %, 0.2 % at 15 % |
| held mail | delivered after the first beat, at once | after the first beat, only if the same relay is taken | as today |
| (ii) | remains | gone | gone |
| stored anchor and its special cases | kept | gone | kept |

All three cost under a thousandth of the 767 mAh cell per reboot (node.md "The
battery"): the listening is no reason to choose.

**The herd.** After an update over the mesh, the nodes of an area restart together,
each its own reboot, with no burst. `herd-after-update.toml` has 100 sleepy nodes with
no place under one relay: those store no anchor and do a first startup today, and
after D277 all 100 anchored, with an address by the anchor's answer 127 s after the
reboot on the mean and 411 s at most (`docs/relays-before-sleepers-2026-12-12.md`,
`docs/anchor-position-2026-12-12.md`). Fixed nodes with a stored anchor are not
measured in a herd. Under today's rule, and the middle form, they beat at once, all
in the same second on the anchor's channel, and again 5 to 15 s later, where the
second beats spread; each listen ends at the relay's first heartbeat on that channel
after its own restart, within a rotation, all at the same one. Under first startup
they beat nothing until that same heartbeat, then all at once, and again at the end
of their 195 s for those that take another relay: the same crowd of beats, later, and
the table squeeze of D277 is milder, as relays are heard before any beat. The relay
carries what it held across its reboot (D170), so under today's rule it delivers at
the first beats; under first startup at the first beat to it, a rotation later at
most, or never for a node that takes another relay. To measure: a herd of fixed
sleepy nodes with stored anchors, and the share of reboots that change anchor.

**The rule with no timing.** With D288 and either first startup or the middle form,
the state with no timing is left only to D276's unheard anchor. The general sentence
in "Relay choice", Asleep ("A node that has heard no heartbeat of its anchor that
times its slots has no watch ...") can then go, and "A node with no place" say its
own rule: it keeps no watch for the anchor, listens for it a worst-case rotation in
each three, from the listen, and goes on beating to it. In the code `Expect::Rotation`
stays only for that anchor (`Anchored::unheard`), and the fallback in
`expect_from_entry` becomes unreachable but for the `sleepy_listens` switch. Under
today's reboot rule (ii) remains and the general sentence must stay, covering (ii)
and (iv).

Found in passing: "A listen for the anchor" ends "A node that hears its anchor's other
frames and never the heartbeats that time its slots so keeps it, and listens a
rotation in each 34 minutes". A node that never had the timing listens one rotation in
each 585 s, by the rule above; the 34 minutes hold for one that had it once, whose
watch widens. To correct in step 3.

## To decide

1. **The boot rule.** Recommended: **the middle form.** It keeps what the stored
   anchor is for, an address that does not move and held mail delivered at the first
   beat, and removes (ii) with no new rule: the reboot's listen becomes a first
   rotation that ends early at the anchor's heartbeat, and keeps the anchor only by
   that heartbeat. A lost heartbeat costs a second rotation, 0.31 mAh, where today it
   costs a spell with no timing; the address changes only when 3.3 heartbeats in a row
   are lost. First startup is simpler, and would be as good where a home relay in the
   same building is the clear choice; elsewhere it changes addresses at reboots, which
   loses mail the simulator cannot see. Today's rule is cheap and keeps the address,
   but keeps (ii), and so the general rule with no timing.
2. **The rule with no timing**, with the middle form or first startup: remove the
   general sentence, and give D276's case its own (above).
3. **The 34-minute sentence** (found in passing): correct it in step 3 of this
   change, or leave it to the change of the boot rule.

Each of 1 and 2 changes the protocol's behaviour and waits for the owner's yes; the
specification here carries D288 alone.

## The plan

**Step 3, review.** Two agents apart, set to break the specification's change:
whether every heartbeat of a relay now has a latest slot to time (the boot with no
place, whose burst waits for its first place; a sleepy node plugged in during its
burst, whose remaining heartbeats are a relay's; the button's turn, whose burst's last
heartbeat is the one at the change); whether a burst heartbeat in a slot's window can
be read as the slot heartbeat by a sleepy node's run of pieces (it carries timing, so
`on_time_slot` is false); the answer window and the burst's run against their
derivations; every figure that cites the burst. Then weigh, correct, and review again
after a large correction.

**Step 4, the code's shape.**

- `wire.rs`: the encoder and decoder reject the timing flag with the sleepy flag, and
  the ping flag with neither the timing nor the sleepy flag; `EncodeError::Timing`,
  `DecodeError::Timing` and their tests follow. The size table in the header is
  unchanged.
- `relay/heartbeat.rs`: `Marks::slots_wait` goes, with `Burst::slots_wait`, the
  `role` filter in `heartbeat_candidates`, the `timed` filters on answers and
  changes, the `next_at` set in `burst_sent` and `end_burst`, and `Beacon::sleepy`'s
  clearing. `boot_burst` sets `next_at` to the burst's due time plus the interval
  when it owes a relay's burst; `heartbeats_from` and the button's turn (`force`,
  `burst_says_change`) do the same from their due time. `slots()` is known for every
  relay that heartbeats. `heartbeat_plan` drops its `beat != Beat::Burst` filter; the
  burst stays out of `may_be_slot`, so it always carries `since_latest`.
  `heartbeat_frame` keeps the burst without a section. In `heard`, a ping without
  the sleepy flag goes to `slot_heard`; `burst_heard` goes from there and from
  `tables/neighbours.rs`; the anchor's watch takes `!hb.sleepy` in place of
  `!hb.ping`.
- `node.rs`: `BURST_CLEAR` from the deaf time with the timing, 273 ms, and
  `ANSWER_WINDOW`, `burst_tail` and their asserts after it; `burst_airtime` with
  `HEARTBEAT_LEN + TIMING_LONG` for a relay's burst.
- `relay/anchor.rs`: nothing for D288. If the middle form is approved: the reboot's
  listen lasts two worst-case rotations and keeps the anchor only by a heartbeat that
  times its slots (`listen_ended` with `ListenWhy::Reboot`); `expect_from_entry`'s
  fallback serves only the unheard anchor.
- `core-interface.md` §6 sizes, if `Marks` shrinks.

**Tests.** A relay's boot burst carries its timing and a neighbour's slots from it
match the slot heartbeat that follows; a relay answers a ping and sends a heartbeat at
a change after its boot's burst and before its first slot heartbeat; a sleepy node that first hears a relay by
its burst has a watch at once; the wire's new rejections and round trips; the burst's
airtime in the bucket's check.

**Step 6, the simulator**, against `main` on the same seeds, within half the machine:
`s4-capacity` (or `review-s4-small`) and `district`, four seeds each: delivered, the
misses and listens with no timing (`AnchorListen { why: Silent }` with no watch), the
sleepy node's current, the bursts' airtime; `s4-mass-boot` for answers to many bursts
at once; `herd-after-update`, and a herd of fixed sleepy nodes with stored anchors if
the boot rule changes.

**Step 6, the boards.** A bench check on two boards: a sleepy node, its stored anchor
forgotten, and a relay that boots by its reset button; the sleepy node, awake on the
relay's home channel, hears the relay's burst heartbeat there, logs its timing, and
watches the relay's next slot heartbeat on its channel at the time that timing gives,
within the unit. Then a phone's scan of the relay's map, to see the burst's answers
come as before.
