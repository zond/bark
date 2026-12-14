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
at every t + n × 13 × T, n any whole number ("Heartbeat", slots). Put the first slot
at or before the burst's first heartbeat and every burst heartbeat has a latest slot
on its channel, up to 13 × T before it, within the two bytes' 195 s.

**Where the first slot goes.** The first draft set it a heartbeat interval after the
burst was due. The review found that wrong: a booting relay answers a ping heard
before its burst is due, and that answer's timing, reckoned back from the first slot,
told a slot before the first, which no heartbeat fills; a hearer's window there closes
empty and enters a reading at its floor into the relay's average. It shows whenever
the burst is given up by the bucket, delayed by a busy band or moved by the app's scan.
The rule taken instead, and checked in the code: the first slot is the relay's first
heartbeat at boot, the random time within T after boot at which it would first send,
burst or not (or its first position to send, if later); at a turn to relay while a
burst is owed or goes, the button's turn among them, the turn itself, so the burst's
remaining heartbeats have their slot; at any other turn to relay, a random time within
T after it, as now. That is D73's first slot. No heartbeat of a relay then goes before
its first slot; an answer or a heartbeat at a change due before it waits for it, as
`heartbeat_candidates` holds them today while the slots are unknown, so a ping heard in
the first T after boot is answered after the first slot, by then perhaps past its
asker's run. At the first slot the slot heartbeat goes first, then the burst, as the
candidates are ordered for a relay today (`role` before `burst`). A given-up or moved
burst touches no slot.

The next slot is T, at least 5 s, after the first; the boot's burst has run by then on
a clear band: the slot heartbeat, 21 ms, the burst's 273 ms and its run of 3 767.9 ms,
4.06 s. On a busy band each of the burst's heartbeats may wait up to three checks
200 ms apart, and a slot may come while the burst runs; its heartbeat goes then, as it
already may in a burst the app begins. The relay is then off its home channel for one
deaf time and a retune, 20 to 25 ms, about 1 % of the 2 600 ms in which the answers
come, and an answer that lands there is lost.

**A node that turns relay during a burst.** A sleepy node plugged in while its burst
is owed or goes turns relay at once ("Sleepy nodes"); its first slot is the turn, and
the burst's remaining heartbeats are a relay's, with their timing. The bucket was asked
for the burst as its first heartbeat went, at a sleepy node's 13 × 14.4 ms; the rest
costs up to 12 × 1.28 = 15.4 ms more, which each heartbeat takes from the bucket as it
goes, unasked: the reserve dips by that much at most.

**Mixed images.** Before the first deployment every board is updated together (D208),
but while an update spreads over the mesh, a node of an earlier release rejects a
relay's burst heartbeat with its timing (the timing flag with the ping flag), and a
node of this release rejects an earlier relay's burst heartbeat (the ping flag with
neither the timing nor the sleepy flag): reading it as timing 0 would set false slots.
So meanwhile a relay's burst is answered only by relays on its own image, and a node
hears a relay of the other image only by its other heartbeats, within a rotation. A
sleepy node's burst carries no timing in either release and is answered by all, and
the answers, which are no pings, are read by all. The update's own spread, by slot
heartbeats and pieces, is untouched.

## The change

| | is | will be |
|---|---|---|
| a relay's first slot | a heartbeat interval after the last heartbeat of its boot's or its button's burst, gone, skipped or ended; with no burst, its first heartbeat at boot, or a random time within T after a turn to relay | its first heartbeat at boot, burst or not, or its first position to send if later; at a turn to relay while a burst is owed or goes, the button's among them, the turn; at any other turn, a random time within T after it |
| a relay before its first slot | sends only its burst's heartbeats; an answer or a heartbeat at a change waits | sends nothing; an answer or a heartbeat at a change waits. At the first slot the slot heartbeat goes first, then a burst that begins there |
| a relay's burst heartbeat | no timing: 13 bytes, 14.4 ms | its timing, 0 written out, as any heartbeat of a relay but a slot heartbeat on time: 14 or 15 bytes, 15.68 ms (both forms take the same seven blocks of 20 bits) |
| a burst heartbeat that starts in a slot's window on its channel | not the slot heartbeat | the same: a burst's heartbeat is never the slot heartbeat, and the slot's own goes as it does now |
| a sleepy node's burst heartbeat | no timing | the same: a sleepy node has no slots |
| a heartbeat of a relay that goes without timing | a slot heartbeat on time, and a burst's | a slot heartbeat on time alone |
| a hearer times a relay's slots by | its last heartbeat with neither the ping nor the sleepy flag | its last heartbeat without the sleepy flag |
| a relay that hears a node's burst | forgets that node's slots until its next heartbeat that times them | forgets nothing: the burst's heartbeat times them, new slots after a boot included |
| a sleepy node's watch and listen | set and ended by its anchor's heartbeats but a burst's | by every heartbeat of the anchor without the sleepy flag |
| rejected heartbeats | the timing flag with the ping or the sleepy flag | the timing flag with the sleepy flag; the ping flag with neither the timing nor the sleepy flag, which only a relay of an earlier release sends |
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
other heartbeats' row; the paragraph on a relay before its first slot; how a
neighbour times slots; the burst's length; the ping's answer window; how long a burst
runs; a slot in a burst's run), "Relay choice" (a listen for the anchor: 34 minutes, or
585 s), "Neighbour table" (`last_beat`), "Capacity and sizing" (the burst's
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

- How often: the chance that the listen holds none of the anchor's heartbeats on
  that channel, times the chance of another frame heard. With p the share of them
  the node loses, T uniform from 5 to 15 s and the listen at a random phase of the
  rotation, the first is the mean of p^N over the N slots in the listen, which is
  larger than p to the mean N: 2.4 % at p = 5 %, 7.9 % at p = 15 % (corrected after
  review from 0.7 and 4 %). Losses are not independent: a slot heartbeat skipped on
  a busy channel is not sent later, and in a herd every node loses the same one. At
  a boot by a person the node's
  burst is answered by the anchor within 2.9 s, a heartbeat with timing, which ends
  the listen: (ii) needs that answer lost too.
- How long: each later listen misses the heartbeat with the first chance above;
  the state lasts 585 s with its complement, two rounds with the chance once more,
  so a few hundred seconds, each round 0.31 mAh. The address and the held mail are not touched.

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
position; the old anchor queues those messages, and held mail is not moved
("Delivery queue"; D279), so they wait for a beat that does not come until the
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
| address | kept unless nothing of the anchor is heard in 195 s | may change at each reboot | kept unless the anchor's heartbeat is not heard in 390 s: 0.075 % at p = 5 %, 0.76 % at 15 % (corrected after review) |
| held mail | delivered after the first beat, at once | after the first beat, only if the same relay is taken | as today |
| (ii) | remains | gone | gone |
| stored anchor and its special cases | kept | gone | kept |

All three cost under a thousandth of the 767 mAh cell per reboot (node.md "The
battery"): the listening is no reason to choose.

**The herd.** After an update over the mesh, the nodes of an area restart together,
each its own reboot, with no burst. `herd-after-update.toml` (whose reboots keep only
what each node stored, as after a fault, not what an install keeps) has 100 sleepy nodes with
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

Found in passing: "A listen for the anchor" ended "A node that hears its anchor's other
frames and never the heartbeats that time its slots so keeps it, and listens a
rotation in each 34 minutes". A node that never had the timing listens one rotation in
each 585 s, by the rule above (in the code: two `Expect::Rotation` misses, then
`missed_again` listens, as `opened` is none); the 34 minutes hold for one that had it
once, whose watch widens. Corrected in this change: the sentence now gives both, which
is true under any of the boot rules, and loses its second half if the general rule with
no timing goes.

## To decide

1. **The boot rule.** Recommended: **the middle form.** It keeps what the stored
   anchor is for, an address that does not move and held mail delivered at the first
   beat, and removes (ii) with no new rule: the reboot's listen becomes a first
   rotation that ends early at the anchor's heartbeat, and keeps the anchor only by
   that heartbeat. A lost heartbeat costs a second rotation, 0.31 mAh, where today it
   costs a spell with no timing; the address changes only when every heartbeat of
   the anchor in 390 s is lost, 0.075 % at p = 5 %. First startup is simpler, and would be as good where a home relay in the
   same building is the clear choice; elsewhere it changes addresses at reboots, which
   loses mail the simulator cannot see. Today's rule is cheap and keeps the address,
   but keeps (ii), and so the general rule with no timing.
2. **The rule with no timing**, with the middle form or first startup: remove the
   general sentence, and give D276's case its own (above).

3. **A heartbeat decoded from the channel next door** ("Second review", below).
   The ways out: (a) a timing counted from the sender's home channel, the same
   wherever the frame is decoded; (b) the driver rejects the frame by its frequency
   error, which the SX1262 does not report for a LoRa packet, and which would not
   tell an offset of a whole channel, as it folds onto the receiver's; (c) two of
   one burst heard on one channel time none, which the second review built for the
   burst alone; and (d), the owner's: the heartbeat names the channel it is sent on.

   *Room.* A heartbeat's first byte is `1000 cccc`: bits 4 and 5 are zero and a
   heartbeat with either set is rejected; the flags' bit 7 is zero. Three bits are
   free; the full channel, 0 to 12, takes four. So (d) fits in the 13 bytes as the
   sent channel's two low bits, bits 4 and 5 of the first byte, or takes a byte for
   the whole number.

   *What a byte costs.* At SF5 a frame grows in blocks of 2.5 bytes, 1.28 ms each:
   13 bytes take 14.4 ms, 14 and 15 bytes 15.68, 16 and 17 bytes 16.96. A slot
   heartbeat on time would go from 14.4 to 15.68 ms, 9 % more of the air every relay
   spends on its slots; one with a two-byte timing, a burst's, from 15.68 to 16.96.
   A relay's burst would go from 203.84 to 220.48 ms of air, 273 to 289.6 ms on a
   clear band; the answers' window from 2 873 to 2 889.6 ms; the burst's run from
   3 767.88 to 3 785.8 ms after its last heartbeat (a slot heartbeat with its
   section and timing from 22.08 to 23.36 ms). The bucket pays the same share more,
   and the reply reserve counts a heartbeat 1.28 ms longer. Two bits cost none of
   this.

   *How far a frame reaches.* On the desk a frame read 18, 30 and 45 dB down one,
   two and three channels away, and the next channel's took the receiver's lock
   (`docs/simulator-realism-2026-12-09.md`). The datasheet's 60 dB at 1.5 × the
   bandwidth is for an offset that does not fall on a channel, and so not for these,
   which fold onto the receiver's. A neighbour heard at −40 dBm, a few metres away, still decodes at
   −70 dBm two channels off, far above the sensitivity. So ±2 is in reach of strong
   neighbours, and ±3 is not ruled out. One parity bit tells ±1 apart but takes a
   heartbeat from ±2 for one on the hearer's own channel, so it would still set false
   slots; the two low bits tell ±1, ±2 and ±3 from the hearer's own channel.

   *Which heartbeats.* Every one, a sleepy node's beat too: the field means "the two
   low bits of the channel this frame was sent on" and is always set, and a sleepy
   node's beat is timed by the channel it is heard on as a relay's slot is.

   *What a hearer does.* The simplest true rule: a heartbeat whose bits do not match
   the channel it was heard on teaches no slots and no beat time; everything else in
   it is true wherever it was decoded, and it counts as heard. Timing the other
   channel's slot from it would also be true for ±1, but ±2 is ambiguous in two bits
   (+2 and −2 read alike), and such frames are a few in ten thousand (3 209 decodes
   from next door a run in `review-s4-small`, 1 959 of them relay heartbeats): a
   rule to use them buys nothing measurable. With (d), (c) goes: no state of the
   last burst heartbeat heard, 24 B back, and the one case (c) cannot see, a lone
   heartbeat from next door whose own was lost, is caught too.

   *(a) beside it.* A timing counted from the sender's home channel needs no bits,
   but only a heartbeat that carries timing has one: of the 1 959 relay heartbeats
   decoded next door a run, 1 511 were slot heartbeats on time, which carry none and
   would still name the wrong slot. To cover them (a) needs timing on every relay
   heartbeat, the byte above or more, and it does nothing for a sleepy node's beat.
   (a) is not simpler than two bits, and covers less.

   *Other frames.* Of the other kinds, only the heartbeat reads the channel it was
   heard on. A DATA names its receiver and gives its sender's home channel in
   `aux`, where the ACK goes; an ACK names both nodes and the message; a status ask
   and answer name both nodes; an update's piece names its image, block and index,
   and is checked against the image's table, so one from another channel's run is a
   true piece. None is harmed in what it says. Each frame's signal strength, though,
   is averaged into its sender's entry, and a frame from next door reads 18 dB or
   more low: one such sample in a few thousand moves a link's average, which with
   (d) a heartbeat's can skip and a DATA's or ACK's cannot. That is small, and the
   same under every option.

   Recommended: **(d) in two bits**, bits 4 and 5 of the first byte, on every
   heartbeat; a heartbeat sent on another channel teaches no slots; (c) removed. No
   airtime, no byte, and it closes the class for every heartbeat. It is a change to
   the frame, and the air's format stays 1 (D208): every node is updated together.
   The rule that rejects a heartbeat with bit 4 or 5 set goes.

The owner chose the middle form and the removal of the general rule the same day:
D289, `docs/reboot-anchor-2026-12-13.md`; and 3 (d), with no rule to use a heartbeat
from another channel: roadmap D292, under "Channel bits" below.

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
  `role` filter in `heartbeat_candidates`, the `next_at` set in `burst_sent` and
  `end_burst`, and `Beacon::sleepy`'s clearing. The first slot is `next_at` as `start`
  sets it at boot (the burst owed `from` the same time) and as `heartbeats_from` sets
  it at a first position; `begin_slots` loses its `Owed`/`Going` branch for one that
  sets `next_at` to the turn while a burst is owed or goes, and its `Running` branch
  for a random time within the interval. `slots()` is known for every relay that
  heartbeats; the `timed` filters on answers and changes become "its first slot has
  come" (`next_at` reached or a slot heartbeat sent), so nothing goes before it.
  `heartbeat_plan` drops its `beat != Beat::Burst` filter; the burst stays out of
  `may_be_slot`, so it always carries `since_latest`. `heartbeat_frame` keeps the
  burst without a section. In `heard`, a ping without the sleepy flag goes to
  `slot_heard`; `burst_heard` goes from there and from `tables/neighbours.rs`; the
  anchor's watch takes `!hb.sleepy` in place of `!hb.ping`. `BURST_AIRTIME`, a
  constant of 13 heartbeats of 13 bytes, becomes a function of the role: 13 × 15.68 ms
  for a relay, 13 × 14.4 ms for a sleepy node, as `burst_paid` asks it.
- `node.rs`: `BURST_CLEAR` from the deaf time with the timing, 273 ms, and
  `ANSWER_WINDOW`, `burst_tail` and their asserts after it.
- Figures outside `docs/` that cite the burst: `bark-cli/src/phone.rs:47`
  (`PING_WAIT`'s comment, 253.5 + 3 748.4 ms); `bark-fw/bench/d246-wake.toml` lines
  58, 69 and 70; `bark-fw/bench/d254-sleepy-boot.toml:75`; the test comments in
  `bark-proto/tests/burst.rs` (lines 4, 546), `bark-proto/src/node/relay/tests.rs`
  (5975, 5976), `bark-proto/src/node/relay/tests/timing.rs` (295) and
  `bark-sim/tests/burst.rs` (65, 66), each checked against the role whose burst it
  describes.
- `relay/anchor.rs`: nothing for D288. If the middle form is approved: the reboot's
  listen lasts two worst-case rotations and keeps the anchor only by a heartbeat that
  times its slots (`listen_ended` with `ListenWhy::Reboot`); `expect_from_entry`'s
  fallback serves only the unheard anchor.
- `core-interface.md` §6 sizes, if `Marks` shrinks.

**Tests.** A relay's boot burst carries its timing, and a neighbour's slots from it
match the slot heartbeats that follow; at the first slot the slot heartbeat goes before
the burst; a booting relay sends no answer and no heartbeat at a change before its
first slot, and answers a ping heard then after it; a burst given up by the bucket, or
moved by the app's scan, leaves the slots as they were, and no hearer counts a missed
heartbeat for it; a sleepy node plugged in during its burst sends the rest with timing
from a first slot at the turn; a sleepy node that first hears a relay by its burst has
a watch at once; the wire's new rejections and round trips; the burst's airtime in the
bucket's check, by role.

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

## Built

Steps 4 and 5 are in the commit that names D288. The code took the shape planned,
with these that the plan did not name: the burst owed is due no earlier than the
first slot, and an app's scan or a person's burst on a relay that has sent nothing
yet makes the first slot now, so that no burst heartbeat goes before it; the
specification's "Plugged in and unplugged" said the first heartbeat goes at once, and
now says at its first slot, within T. Tests that encoded the old order were changed to
the new one: the boot, the first fix, the channel rotation, the turn by the button,
the answers before the first slot, the burst's slots, and the wire's flags.

Measured with the simulator, two seeds each, against the base: in `review-s4-small`,
`district`, `herd-after-update` and the four sleepy-mass reboots every figure is the
same to the byte. No relay bursts in them: the simulator boots its relays as reboots
of their own, which begin none, and no scan or button is scripted. The change is seen
only where a relay bursts, which the tests above and `bark-sim/tests/burst.rs` cover;
the bench check of step 6 remains.

## After review

The code review of the commit found that "a relay sends nothing before its first slot"
cost more than it bought, and the rule goes. Its reason came from the first draft,
where the first slot was a burst and an interval away; with the first slot at most T
after the relay can first send, it is not needed.

**The argument, checked.** Let F be the first slot, on channel c₀, and let the relay
first be able to send at s ≥ F − T: at boot F is within T of the boot, at a first
place F is the place, at a turn to relay F is within T of the turn. A heartbeat at
t ≥ F − T on channel c names the latest slot on c at or before t. For c = c₀ that is
F − 13T, or F itself once t ≥ F, and the next on c is at or after F. For c = c₀ + j,
j from 1 to 12, the slot F + jT − 13T is at most F − T ≤ t, so the latest is at least
that one and the next on c is at least F + jT > F. Each next slot is a slot at or
after F, so it is kept: sent, or skipped and counted. The timing is less than 13T,
195 s at most, under the 196.6 s two bytes hold. It holds on all 13 channels and
needs no rule.

**What changed.**

| | in the commit | now |
|---|---|---|
| a relay before its first slot | sends nothing; an answer, a tell or a heartbeat at a change waits for the slot | each goes when it is due, telling its timing reckoned back from the slots the first fixes |
| the app's scan or a person's burst before the first slot | due no earlier than the first slot; in one case it moved the slot to now | at once in every case; the first slot stays |
| the first slot at a turn to relay | the turn if a burst is owed or goes, else within T | within T, always |
| a node plugged in | its first heartbeat at its first slot | its first at once, the one at the change, telling its timing |
| a sleepy node with no place plugged in while it bursts | the burst stayed under way forever with no heartbeat able to go, and the one in its check went to the radio as an empty frame | the burst ends at the turn; a relay with no slots sends no heartbeat, a burst's among them; a frame that does not encode is a bug, asserted in tests and not sent |
| a hearer whose clock has run less than T | kept the first slot after its zero and expected that channel's next a rotation later | keeps that slot as still to come and expects it |
| the channel a heartbeat was heard on | the home | the one the radio reports: the old home for a frame taken there just before a move |

A frame from a channel nearby can also be decoded as the receiver's own: "Second
review", below, and "Channel bits".

Tests that fail on the commit and pass now: a relay rebooted by itself answers a ping
before its first slot, within the answer window, on 20 seeds; a scan before the first
slot goes at once on a booting relay, one rebooted by itself and a sleepy node just
plugged in; a sleepy node with no place plugged in during its burst's check; a slot
kept after a hearer's zero; a heartbeat heard on another channel. The timing audit
counts again the slots a hearer kept after its zero on its own channel, and that none
is taken a rotation late. The bucket test's burst airtime by role and the two-byte
range of a timing a rotation long have their own tests.

## Second review

**A heartbeat decoded from the channel next door.** The channels are spaced by their
bandwidth, 125 kHz, so a frame one channel away, sampled at the bandwidth, has the
same samples as one on the receiver's channel: a chirp moved by the whole bandwidth
folds onto itself. The receiver's filter takes about 18 dB off it, as measured on the
desk on 2026-12-09, where the frame next door also took the receiver's lock; nothing
else marks it, and the driver and the simulator report it on the receiver's channel.
A heartbeat so taken names its sender's slots, or a sleepy node's beat, on the wrong
channel. The class is older than D288: a relay's slot heartbeat on time has so
misnamed a slot since hearers took a heartbeat's slot on the channel heard. The ways
out are under "To decide", 3; the one chosen is under "Channel bits".

**The roadmap's row** said what the code no longer does: no heartbeat before the
first slot, and the first slot at the turn when a burst is owed. It now says what the
specification does.

**Power that comes and goes during the boot.** A relay that answers a ping before its
first slot F tells its hearers F's slots. If its power then turns it sleepy and back,
the turn to relay drew a fresh first slot F′, and the hearers kept F's, as the reviewer
found on 32 seeds of 32. A relay now keeps the slots it has told since its boot: the
beacon remembers the pending slot and its channel whenever the relay sends a heartbeat,
and a turn to relay takes the next of those slots, within T of the turn, or a random
one if it has told none. The fresh phase was there so that nodes turned together do
not heartbeat in step; a node that has told slots keeps the random phase of its boot,
which is as much its own. Nothing else relied on it. Test:
`a_relay_turned_sleepy_and_back_keeps_the_slots_it_told`, 16 seeds, half of them
turned before their first slot after answering a ping.

**Lesser items.**

- The table in "Heartbeat" had a row "first heartbeat, at a random time within T
  after boot", which an answer or a burst may now precede; the row goes, and "first
  slot" says the random time. A relay's boot burst begins at its first slot.
- "Plugged in and unplugged" said the first heartbeat goes at once; with a burst going
  it goes after, and with no place the first heartbeat is the first slot's, at the
  place.
- The comment in `bark-fw/bench/d246-wake.toml` described the first slot at the turn.
- `answers_time_the_watch` needed S to hear two answers, which it did by its seeds'
  luck: X now asks until S has heard three, an hour at least and six at most; six
  other seeds pass.
- The gatherer test required exactly one busy reading, the holder's heartbeat; it now
  requires that every busy reading is a heartbeat and bounds the peak by their
  weights, whatever the seed.

## Channel bits

Roadmap D292, approved by the owner on 2026-12-13: option (d) of "To decide", 3, in
two bits. Its own number, as it changes every heartbeat on the air and a sleepy
node's beat, where D288 changed a relay's burst; D288's row names it as its
completion.

**The change, as a list.**

- "Packet formats": a heartbeat's first byte was `1000 cccc`, a heartbeat with bit 4
  or 5 set rejected; it is `10ss cccc`, `ss` the low two bits of the channel the frame
  is sent on, set on every heartbeat, a sleepy node's beat among them.
- "Heartbeat", slots: a neighbour timed a relay's slots by any heartbeat heard, and
  two of one burst heard on one channel timed none; a heartbeat heard on a channel
  whose low two bits differ times no slots and no beat, and else is used as any.
  The limit at four channels apart, and why the filter is enough there.
- "Neighbour table": `rssi_ema` takes no reading from a heartbeat sent on another
  channel but as the first of a new entry; `last_beat` comes from heartbeats sent on
  the channel heard, and so does a sleepy node's beat time.
- "Updates over the mesh": a sleepy node listens after its anchor's slot heartbeat
  on time sent on the channel heard. `docs/node.md`, a relay's GPS: a heartbeat from
  another channel is no surprise.
- The code: the wire's field `sent` and its encoding; `mac::frame`, through which
  every heartbeat goes to the radio, stamps it from the frame's channel, so that no
  sender can name another; the hearer's rule in `heard()`; the state of the last
  burst heartbeat heard and `Neighbours::slots_unknown` go, 24 B.

**Why a new entry takes the reading.** It has no other: the alternative, no entry
from such a heartbeat, adds a rule. The reading is low by the filter's rejection, so
the entry's link looks weaker than it is until its next frame heard, which errs to
the side of not using it.

**A beat of a sleepy node's burst** is a beat only if sent on its home channel: a
hearer on the home channel knows it was by the bits; one heard with other bits was
sent on another channel and is no beat.

**A run of pieces** follows only a slot heartbeat on time heard on the channel it was
sent on: from another channel the pieces go there.

**Built.** In the commit that names D292, as listed, with these the list did not
name: a burst's heartbeat is a sleepy node's beat only if sent on its home; the wire's `Kind` error
no longer covers a heartbeat. The core's test `a_heartbeat_from_another_channel_times_nothing`
takes heartbeats sent one to four channels off a hearer's, of a relay and of a
sleepy node: one to three time nothing and leave the reading as it was, four is
taken as the hearer's own. The simulator's test
`a_burst_heard_from_channels_nearby_sets_no_false_slots` covers one and two
channels off, the reach of its model of the next channels, which takes no frame
from three away: extending it would change every run's interference sums for a
case the core's test covers. Without the hearer's rule it fails on its first seed.
The timing audit checks that every heartbeat sent names its frame's channel.

**Size.** The node 100 752 → 100 728 B on a 64-bit host, the state of the last
burst heartbeat heard gone. The firmware's image 597 096 → 596 952 B of flash, 39
blocks over the mesh as before; static RAM 214 640 → 214 616 B.

**Measured**, release builds of the simulator with a scratch count of the heartbeats
decoded from another channel and of the timings they changed (a hearer's slot or
beat and its channel), D288 with (c) against D292:

| | base | D292 |
|---|---|---|
| `review-s4-small` with the next channels' model (18 and 30 dB), 4 seeds: heartbeats decoded from another channel a run | 1 915 ± 133 | 1 921 ± 104 |
| of them, timings they set wrong | 1 593 ± 97 | 0 |
| delivered % | 96.27 ± 0.42 | 96.32 ± 0.45 |
| sleepy radio, mA | 0.400 ± 0.044 | 0.396 ± 0.036 |
| listens with the widest watch or no timing | 288 ± 43 | 284 ± 44 |

The rest within the seeds' spread. `review-s4-small`, `district`, `herd-after-update`
and the four sleepy-mass reboots without the model, two seeds each: every figure
the same, as no frame comes from another channel there.

**Mixed images.** A node of an earlier image rejects a heartbeat with bit 4 or 5 set:
of a newer node's heartbeats it takes only those sent on channels 0, 4, 8 and 12.
Before the first deployment every board is updated together (roadmap D208).

**After review.** The four channels' figure was the datasheet's 60 dB at 1.5
bandwidths, which is for an offset that does not fall on a channel; it is now the
desk's roll-off, as in "Heartbeat", slots, with what a frame taken there does and for
how long. The specification said a sleepy node's beat time came from its last beat
heard on its channel, where the code takes none from a burst's heartbeat: the code is
right, as a burst keeps no rotation of beats, which the beat time times ("Sleepy nodes
alone"; "Beats" counts a burst's heartbeats among the beats only for the window they
open), and the row says so. Tests fail on each of the hearer's filters reverted alone:
`a_heartbeat_from_another_channel_is_no_surprise`,
`a_burst_heartbeat_from_another_channel_is_no_beat` and
`only_the_anchor_s_slot_heartbeat_sent_here_is_followed`.

The review found an older fault of the driver: a receive moved straight to another
channel kept the flags of a frame the receiver had ended on the old one and nobody
read, which was then reported as heard on the new. The driver now clears them on such
a move, as it does before a check: a frame that ends during the step that moves the
receiver is lost instead, where it was misplaced
(`a_frame_ended_before_a_move_is_not_heard_on_the_new_channel`).

## The layout redrawn

The owner, 2026-12-13: as the heartbeat's form changes anyway, the board on the roof
is flashed with the rest in one release, and the channel takes three bits, the
heartbeat is laid out afresh, related bits together. Cleared as proposed.

**The change, as a list.**

- First byte: was `10ss cccc`, `ss` the low two bits of the channel sent on; is
  `10rr cccc`, `rr` the sender's role: relay, leaving, sleepy with an anchor,
  anchorless. The role was three flags, sleepy, anchorless and leaving, of whose
  eight combinations four were sent; the other four had no meaning.
- Flags byte, from the top: was bit 7 zero and ignored, 6 timing, 5 ping, 4 leaving,
  3 map point, 2 carried, 1 anchorless, 0 sleepy; is 7 section, 6 timing, 5 ping,
  4 map point, 3 carried, 2–0 the low three bits of the channel sent on. No bit is
  held back: a later format appends after the timing, as it already did.
- The section: was read by the frame's length, 26 bytes or more, 27 with the timing;
  is read by its flag, and a frame shorter than its flags say is rejected.
- The timing: was one or two bytes in 7-bit groups; is two bytes, big-endian, the
  whole 16 bits, 0 to 65 535 units of 12 ms, every value taken, as a slot puts one
  on its channel every rotation before it (below, "The unit"). Every
  length keeps its airtime: 13 bytes and 15 are 6 and 7 blocks of five symbols at
  SF5, a 14-byte form was 7 as well, and 26 to 28 are 12.
- The channel bits: was two, aliasing at four channels apart; is three, aliasing at
  eight, only between channels 0 to 4 and 8 to 12. The limit, by the desk's 18, 30
  and 45 dB at one to three channels and 12 to 15 dB more each, is an
  extrapolation: 105 to 120 dB at eight, so a frame crosses only over a path loss of
  9 to 24 dB, less than free space gives at 1 m. A node so near a relay takes its
  slots eight slots off until its next on the node's own channel, up to 8 of 13.
- The code: the wire's `HeartbeatRole`, one type of four values in the heartbeat and
  in the neighbour's entry, whose `sleepy`, `anchorless` and `leaving` become
  questions asked of it; a node's own role told from its mode
  (`Node::told_role`). The stored neighbour table keeps its three bits as they were,
  written from the role and read back into it, so the stored layout does not change.

**Where booleans stay.** The carried and map point flags, which are independent of
the role and of each other. The node's status frame to a neighbour and to the phone
keeps its sleepy and anchored bits: that layout is the status's own, the phone link's
table does not change, and neither is a heartbeat's.

**Built and measured.** The firmware's image 597 256 → 597 024 B of flash, 39 blocks
over the mesh as before; static RAM 214 616 B and the stack 46 504 B, as before.
Release builds of the simulator with the scratch count of timings set wrong, the
two-bit form against the layout: `review-s4-small` with the next channels' model, 4
seeds, no timing set wrong in either, as the model takes frames from two channels
away at most; `review-s4-small`, `district`, `herd-after-update` and the four
sleepy-mass reboots without it, two to four seeds: every run byte for byte the
same, but the simulator's own count of relay heartbeats by the timing's length,
whose one-byte and two-byte classes are now one, with the same total and the same
airtime added by the timing.

**The unit.** With 16 bits the old rule for the unit, the fewest whole milliseconds
with which the largest value reaches the longest rotation, 195 s, gives 3 ms, and the
coordinator asked whether to take it. The unit is tied to one other thing: a slot
heartbeat that starts less than a unit after its slot carries no timing. On a clear
channel one starts 4.7 ms after its slot (5.6 to 7 ms on four boards), so with 3 ms
none would be on time: in `review-s4-small`, 4 seeds, 97 % of slot heartbeats are on
time, every one of them 3 ms or more after its slot, and two bytes more on each, a
block of 1.28 ms, are 367 to 378 s a run, 0.8 to 1.1 % of all airtime. Kept apart, on
time at its own 12 ms, the finer unit leaves a hearer's slot known to 12 ms after
every heartbeat on time, which is nearly all, so a watch's early side, the unit and
three drifts, could narrow by 9 ms only after a late heartbeat: at a watch of the
anchor's slot a rotation, 27.7 an hour, 9 ms at 5.8 mA is 0.4 µA, 0.1 % of a sleepy
node's 0.36 mA radio, even if every heartbeat were late. A unit cannot usefully go
below what a sender knows of its start before it goes, the turn to transmit's spread,
1.4 ms on the boards. So the unit stays 12 ms, the specification says why in its
row, and the two bytes' whole range is used: 65 535 units reach 786 s, and as a slot
puts one on its channel every rotation, any value names a slot of the sender, so no
value is rejected.

