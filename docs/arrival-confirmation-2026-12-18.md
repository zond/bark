# Telling the sender a text arrived, or that its recipient was not found, 2026-12-18

**An approved change, roadmap D316.** The owner agreed parts of the proposal below in
conversation on 2026-12-18, each marked *agreed*, chose the frame on 2026-12-18, and
approved it on 2026-12-18: "Yes, continue with the confirmation message through the
protocol steps please." The same day the owner added the second kind of notice and the
drop after the delivery TTL: "let's add the nack after 10 minutes to the arrival notice
spec." ("Step 1 again"). Nothing under "Measured and not taken" or "Not proposed" is part
of it. The measurements that led to it are kept. The change is made in the order
`AGENTS.md` sets ("Changing the protocol"), and each step is marked below as it is done
("The work"). Terms are the specification's (`docs/protocol.md`, "Message records",
"Return to parent"; `docs/phone-link.md`, "Sending", "The payload").

## The problem

Once a node's first hop has taken a text, the app shows a check, and nothing more
follows unless the network gives the text back. The check's help says so: the network
sends no news of arrival (`bark-app/README.md`, "A thread"). A person who hears nothing
back does not know whether the text got there, and sends it again, or rings, or gives
up on the network. Each resend is a whole text on the air, and today the receiver
shows both.

News of arrival was left out so far for the traffic it makes. This note measures that
traffic.

## The proposal

As proposed and approved. It calls the frame a confirmation; the specification calls it an
**arrived notice**, one of two kinds of **notice**, as "confirm" already names the app's
confirming of an inbox item.
Where this part and "The work" differ, "The work", step 1, governs: among others the
time Arrived is kept, how many IDs it holds, the wait a refusal tells, and the payload's
versions.

**When the node a text is addressed to takes it, the node that handed it over sends a
small confirmation back toward the sender, hop by hop along the parents the message
records keep, as a return goes. The sender's app shows "Arrived".** *Agreed* as the
idea; the owner's.

### On the air

- **Who begins.** The node that handed the message to the node it is addressed to, a
  person's node or their home, begins once the ACK that takes it comes. Its record
  already marks the message arrived ("Message records"). The ACK of that hand-over is
  the confirmation's first hop. An owner's delivery to a sleepy node begins it at the
  holder, when the node ACKs the delivery.
- **Where it goes.** Each node sends it to its record's parent, as a return to parent
  goes: on the parent's home channel; to a sleepy parent held in the delivery queue
  for the parent's window, with the place rules of a return held there. Each hop is
  answered by the ordinary ACK. A node marks its record confirmed when it passes the
  confirmation on, and never sends a second for the same message: a repeat is only
  ACKed. At the origin the record names the phone that sent the message, and the
  phone is told (below).
- **How it ends without arriving.** As a return does: dropped once a failed hop leaves
  the parent demoted or out of the table; dropped at a relay that does not hear its
  sleepy parent beat; dropped where no record is left. Nobody is told, and the text
  stays "sent". It takes a place in the regular room as admission asks of any frame,
  never a hop place, and a refusal is one ban.
- **Nobody learns who sent it.** The confirmation names only the message; the sender's
  address stays inside the encrypted payload. The home and every relay learn nothing
  they did not know from the message itself.
- **Only where the sender asks.** *Agreed.* A bit in the DATA header, set by the origin
  and never changed on the way, asks for it; relays never look inside a payload. The
  app sets it for every text and text part a person writes, not for fetches or a
  mailbox's replies, whose answers already tell the app they came, and not for
  reactions, cards or homes, whose state the app does not show.

**The frame**, *chosen by the owner* on 2026-12-18: a frame from node to node, 21
bytes, 19.52 ms at the shortest preamble.

```
CONFIRM   first(1) format(1) dst_hop(6) src_hop(6) home(1) id(6)            = 21
          aux = 13; dst_hop, src_hop = the IDs of the receiving and the
          sending node; home = the sender's home channel, where the ACK
          goes; id = the confirmed message's long ID
```

It is the DATA header's own form, the receiver and the sender named, so it needs
nothing new in the record. It sends the message's long ID, which today is "never sent"
("Packet formats"): records are found by it, and the 32-bit ID alone could match
another message's record. Its ACK carries the message ID changed by a fixed mask, so
that it cannot be taken for an answer to the message's own hand-over.

**The bit.** The DATA header has no spare field: `aux` is the sender's channel, `wrong`
uses its whole byte for the cap, and `hops` its bytes for the count. The only spare
bits are the low five of `dst_pos`, zero and ignored by a reader ("Positions on the
wire"). Two ways:

| | costs | |
|---|---|---|
| **a spare bit of `dst_pos`** (proposed) | nothing | `dst_pos` is hashed into the message ID, so the bit is part of the message: a relay cannot change it without making another message. The app writes it in Send's `dst_pos`, so Send keeps its layout |
| a flags byte after `wrong` | 1 byte in every DATA: 5 symbols, 1.28 ms, in two frames of five, 0.51 ms a frame on average, 0.7 % of a 129-byte DATA's 74.6 ms; and one byte less payload, so a text part holds 193 bytes, not 194 | a field of its own; Send gains a byte too |

| | today | proposed |
|---|---|---|
| frame kinds | 13, 14 and 18 to 63 reserved | 13 the confirmation |
| DATA `dst_pos` | low five bits zero, ignored | the lowest of them asks for a confirmation; the other four zero, ignored |
| the long ID | never sent | sent in a confirmation |
| a record | arrived, among its fields | also *confirmed*: a confirmation went on from here or ended here (a spare bit of the record's flags byte, which a reboot into a new image keeps) |
| the arrived hand-over | ends the message's search here | also begins its confirmation, where the bit is set |

### On the phone link

Given back tells the app of a message given back: a value of the phone's own, read and
notified, found by the record's tag ("Sending", Given back). Arrival goes the same way,
in a characteristic of its own, as it is not a give-back:

| | today | proposed |
|---|---|---|
| Arrived | none | `28bc0012-…`, read, notify: the IDs of the phone's messages last confirmed, newest first, at most 5, 4 bytes each; empty when none |

5 is what a notification holds at the default MTU, 20 / 4, so a value is one
notification. The node keeps the list for each pairing and guest's link in RAM; a
reboot empties it. A phone that is away while more than five arrive misses the older
ones, and those texts stay "sent". The app reads Arrived at every link, as it reads
Given back.

### In the app

**What a sent text shows.** *Agreed* on 2026-12-18: a quiet mark when the
confirmation has come, and nothing when it has not: the text stays "sent", as today,
and the app never says "lost". The app shows a sent text's state as one icon on its
small line, with a tooltip, and a help line in the sheet a tap opens (`bark-app/README.md`,
"A thread"; `lib/ui/thread_screen.dart` `_state`, `lib/ui/common.dart` `sentMarkHelp`).
The arrival is one more such state, after the check:

| | today | proposed |
|---|---|---|
| the check, `Icons.check`: tooltip | "Sent into the network, which does not say whether it arrives" | "Sent into the network" |
| the check: help | "The node has it and passes it on. The network does not say whether it arrives: if their node is off or has moved, it may never. It comes back if no way there is found." | "The node has it and passes it on. Two checks show it reached their node; that news is sometimes lost, so one check does not mean it is lost. It comes back if no way there is found." |
| arrived: icon | none | two checks, `Icons.done_all`, in the line's colour |
| arrived: tooltip, also the accessibility label | none | "Arrived at their node", or "Arrived at their home" for a text sent to a home |
| arrived: help | none | "Their node has it; their phone gets it when it links." For a home: "Their home has it; their phone gets it when it fetches mail." |

A text in parts shows two checks when every part has arrived, and "2 of 3 arrived" in
words while only some have, as it says "2 of 3 sent" today. Nothing new is offered: a
text with one check has the actions it has today.

**Send again without a double.** *Agreed.* Send again stays where it is today, for a
text given back for no way. A resend keeps the text's `sent` and its
words and raises an attempt number inside the encrypted payload, so the network sees a
new message, and the receiving app shows the text once.

| | today | proposed |
|---|---|---|
| the plaintext header's flags | bits 0 and 1 used, the others zero | bits 2 to 4: the attempt, 0 the first; no byte added |
| Send again, after no way | a new text, new `sent`; a receiver that had the first shows both | the same `sent` and words, the attempt raised |
| Send again's limit | none | 7 times; after that the text is not offered again |
| `sent` | later than any the phone sent before | the same, but for a message sent again |
| the receiver | drops a payload it has taken already, by its hash | also shows one text for a sender's `sent` and words, whatever the attempt |
| the sender's app | keeps the IDs a text sent again replaced | the same; a confirmation of any of them marks the text arrived |
| the home | keeps what reaches it | the same: two attempts that reach it are two items; the app shows one |

The attempt makes the plaintext differ, so `siv`, the payload and the message ID
differ; without it a resend would be the same message, which the relays that searched
would answer from their records. A reaction names the text by its `sent`, which now
stays, so a reaction to either copy lands on the one text.

### Versions

By `AGENTS.md`, "Versions", each changes in the commit that changes it:

| | today | proposed |
|---|---|---|
| the air's format | 1 | 2: a new frame kind and a meaning for a bit of `dst_pos` |
| the link version, and `oldest` | 4 | 5: a characteristic added to the table |
| the state a reboot into a new image keeps (`docs/node.md`) | layout 4 | 5: a record's flags byte gains a bit, and a confirmation held for a sleepy parent is kept as a return held there is |
| the payload's version | 2 | 3: the attempt in the header's flags |
| the app's `bark.json` | 6 | 7: a text's attempt and its arrival |
| the image version, the app's build | | rise with the release, as always |

## What was measured

The trial is on branch `e2e-ack`, outputs in `target/claude/e2e-ack/`. Two worlds: the
district, 4 km², 762 relays, 2 857 people, three seeds; and 16 km² of the city,
people walking between stops, one seed. Texts at the design rate, 23 a person a day.
The trial confirmed every message, fetches and mailbox replies too; shares and delays
are over texts sent after the settle time and at least 20 minutes before the end. The
delay is from the text's arrival to the confirmation's at the sender's node.

| | district | 16 km² |
|---|---|---|
| texts delivered | 98.4 % | 97.0 % |
| of those, confirmed by the end | **0.859** | **0.771** |
| delay: median, 90th, 99th percentile | 122 s, 295 s, 1 142 s | 129 s, 393 s, 1 217 s |
| a confirmation for a text that did not arrive | 0 | 0 |
| hops and frames for each confirmed | 3.9, 4.8 | 4.8, 6.6 |
| airtime: frames and their ACKs, of all airtime | **2.20 %** | **2.13 %** |
| the same, of the texts' own frames | 6.6 % | 5.1 % |
| a sleepy node's confirmation airtime | 74 ms an hour | 53 ms an hour |
| delivered, without and with confirmations | 97.7 %, 97.5 % | 96.0 %, 96.0 % |
| delivery latency median, 90th, without and with | 1.5 / 97 s, 1.6 / 103 s | 6.9 / 178 s, 7.2 / 183 s |

Delivery and its latency are unchanged within the spread of the seeds; the district's
90th percentile ranges from 74 to 128 s across seeds without confirmations.

**The delay is the wait for the sender's window.** Across relays a hop takes about
40 ms, frame and ACK. Most senders are sleepy nodes, so the confirmation waits at their
anchor for the next beat, up to a beat period, 300 s.

**By where the sender is**, the share of delivered texts confirmed:

| the sender's node, when the confirmation comes | district | 16 km² |
|---|---|---|
| at the anchor it sent through | 0.867 of 4 280 | 0.785 of 16 475 |
| at another anchor | 0.675 of 93 | 0.565 of 733 |
| out of reach | 0.50 of 46 | 0.39 of 218 |

A sender who moved is confirmed less often: the confirmation waits at the old anchor,
which no longer hears the node. Three trials of 2026-12-18 for mail held at an old
anchor, among them a relay handing on to the node's new anchor, gained about one point
of mail read and were not taken (`docs/mail-by-itself-2026-12-17.md` on branch
`mail-auto`, "Three trials after the approval"); they would help here as little.

**Why confirmations fail.** The delivered texts never confirmed, 16 km² (district, the
mean of three seeds):

| | 16 km² | district | what it is |
|---|---|---|---|
| failed | 1 707 | 235 | a hop unanswered in all its attempts, and the parent then demoted or gone, as a return ends |
| unheard | 1 601 | 296 | the parent is a sleepy node the relay does not hear beat: it cannot know the node's window, so it drops it, as a return to such a parent is dropped |
| still waiting at the end | 619 | 84 | held for a sleepy sender's next beat, or queued |
| never begun | 66 | 6 | the node that handed the text over did not see it taken |

**Unheard at the sender's own first relay** was read case by case in the logs. It is
the rule working, not a fault. A sleepy node back in reach after more than the delivery
TTL, 600 s, sends a burst and its text at once, before its next beat; a relay that
answered the burst takes the text ("A sleepy node's own message"). That relay has
heard the burst, not a beat, so it has no window for the node. The anchor would, but
the link is one-way: the node hears its anchor, and the anchor does not hear the
node's beats.

**One check most often means it arrived.** About one delivered text in seven in the
district, and one in four or five in 16 km², is never confirmed. So the
missing second check is no news either way, and the app says no more than that.

## Measured and not taken

| | confirmed | airtime, of all | why not |
|---|---|---|---|
| **the proposal**, 21 bytes, each hop ACKed, every message | 0.859 / 0.771 | 2.20 / 2.13 % | |
| no ACK for each hop | 0.70 | 0.77 % | a third of the airtime, and a sixth of the delivered texts fewer confirmed |
| confirm at the last relay, before the node takes it | 0.853 | 2.27 % | confirmed 12 texts a run, 2 to 22, that never arrived: a false state |
| 8 bytes, the long ID alone, every message | 0.872 | **2.84 %** | costs more: any node with a record of the message on the channel takes it and ACKs; 2 585 to 2 738 records a run took one not meant for them |
| the 8 bytes, texts only | 0.870 | 2.16 % | as above |
| the 8 bytes, texts only, holding a failed one and trying again at the parent's next beat for up to 600 s | 0.881 | 4.42 % | doubled the airtime to rescue 46 of the 196 that failed |
| 14 bytes, the receiver and the long ID, texts only | 0.857 / 0.770 | 1.48 / 1.34 % | needs a byte more in each record, the child that took the message on last, to know whom to ACK |
| the proposal, texts only | as the proposal | about 1.65 % *(estimated)* | |

Measured for the not-there notice and not taken (`target/claude/e2e-ack/absent2/`, trial
commits b5ee576a, f6d58da1 and d8239d09 on `e2e-ack`; `absent/` for `ttl`):

| | texts not delivered | senders told | why not |
|---|---|---|---|
| an age of 1 800 s, district, 1 seed, ×1 | 62 → 70, against 88 at 600 s | 12, a median 2 041 s after sending, against 20 | tells fewer and later, for 8 texts more delivered a run |
| the same at ×3 | 207 → 232, against 268 | 33, against 69 | as above |
| `ttl`: the notice at 600 s, the message kept | no more than without | 12 to 18 % of the undelivered | loses nothing, but tells of texts that may still arrive; the owner chose the drop |

The last row of the first table is estimated two ways: the 8-byte frame's airtime fell from 2.84 to 2.16 %
when only texts were confirmed, which applied to 2.20 % gives 1.67 %; and the 14-byte
frame's 1.48 %, its frames made 21 bytes, gives 1.64 %. So the frame's size hardly
matters, a fifth of a percent of all airtime, and the 21-byte frame, the DATA header's
own form, needs nothing new in the record. The owner chose it.

## Not proposed

- **A line under a text not yet confirmed, "Not confirmed yet · Send again", 10 minutes
  after the check.** Taken out by the owner on 2026-12-18, for the resends it invites.
  The 10 minutes came from the delay measured above: half within about 2 minutes,
  nine in ten within 5 to 6.5, counted from the arrival; the app would count from the
  check, which adds the text's own way there, a median of 1.6 s and 7 s, nine in ten
  within 100 s and 180 s. Interpolating between the measured 90th and 99th percentiles
  *(estimated)*:

  | | district | 16 km² |
  |---|---|---|
  | delivered texts confirmed within 10 minutes | about 0.81 | about 0.71 |
  | delivered texts that would show the line | about 19 % | about 29 % |
  | of the lines shown, for texts that had arrived | about 92 % | about 90 % |

  A needless resend is a whole text on the air. If people sent again half the texts
  that showed the line, the texting would grow by about 10 to 15 %, several times
  what the confirmations themselves take, about 2 % of all airtime. A longer wait
  does not help much: 14 % and 23 % of delivered texts are never confirmed at all.
- **A "read" receipt from the phone.** It is a full message each time, and it tells
  senders when a person looks at their phone. *Agreed* not to.

## What it gives away

**The long ID on the air.** It is 48 bits, two hashes, FNV-1a, of the DATA's
`dst_pos`, `dst_id` and payload, all of which go in the clear on every hop. So anyone
who hears a DATA of the message can compute its long ID, and its 32-bit part is in
every ACK of it already. The long ID holds nothing about the sender or the text that
is not in the DATA a listener heard; it only lets a listener tie a confirmation to that
DATA. What a listener then learns:

- **near the receiver**, hearing the DATA, and **near the sender**, hearing the
  confirmation's last hop, which names the sender's node in `dst_hop`: that this sender
  wrote to this receiver, and that it arrived. Today such a pair of listeners learns
  the same by matching the DATA heard at both ends, which is byte for byte the same
  message; the confirmation adds a second chance at the sender's end, minutes later,
  and the fact of arrival.
- **anywhere on the way back**: the relays it passes, as the DATA's hops showed them
  going out.

Shorter or keyed forms:

- **The 32-bit ID alone**, 19 bytes: a relay's 649 records hold another message with
  the same 32-bit ID with a chance of about 649 / 2³² = 1.5 × 10⁻⁷ for each frame, and
  then marks that message confirmed, a false state; it hides nothing, as the ACKs carry
  it.
- **A keyed form** would have to be matched by every relay on the way, so its key would
  be known to all of them, and the DATA from which a listener computes the ID is in the
  clear anyway: it would hide nothing.

So the frame lets nobody learn what they could not from the DATA, but for the fact of
arrival. The home and the relays learn nothing new: the confirmation names only the
message and goes where the message came from.

## What the simulator does not show

- The phone link and the app: how often a phone is away while more than five
  confirmations come, and how people read the mark.
- How often people send again, and so what the lines cost the channel.
- One-way links as they are: unheard confirmations rest on the simulator's model of
  them.
- A day: the runs are hours.

On boards: a text between two pocket nodes through the house relays, the confirmation
reaching each sender's node and its phone; a sender back after more than 10 minutes
out of reach; a sender who has changed anchor; a Send again whose first copy did
arrive, shown once.

## The work

The steps of `AGENTS.md`, "Changing the protocol", each marked with its date when done.

1. The change as a list (below, "Step 1"). *Done 2026-12-18.*
2. The specification changed to read as if written with the change (below, "Step 2").
   *Done 2026-12-18.*
3. Agents review the specification's change, each set to break it, apart from each
   other; their findings weighed and corrected, and reviewed again after a large
   correction. *First review and its corrections done 2026-12-18* (below, "Step 3").
4. The code the change reaches read, and its change planned: the frame and the ask in
   `bark-proto/src/wire.rs`, the notice's ID in `ids.rs`; the record's mark in
   `tables/records.rs`; the beginning at the arrived hand-over and at a delivery, and the
   way back, in `node/relay/forward.rs` and `delivery.rs`; what the install keeps in
   `bark-node` (`tables.rs`, `carry.rs`); the event and Notices in `bark-fw` and
   `bark-link`; the attempt in `bark-app-layer/src/plain.rs`; the app's marks, Send
   again and the receiver's test in `bark-app/lib`; the simulator on the real code. The
   trial on branch `e2e-ack` (`bark-proto/src/node/relay/confirm.rs`, its `node`
   variant) shows the shape, but is not the model: its stand-in for texts only, reading
   the payload's format byte, gives way to the bit. *Planned 2026-12-18* (below,
   "Step 4").
5. Agents build, each in its own checkout; their work reviewed, then reviewed
   adversarially by others, before it lands.
6. The simulations run before anything reaches `main`; then the boards and a phone: a
   text between two pocket nodes through the house relays, the notice reaching each
   sender's node and its phone; a sender back after more than 10 minutes out of reach;
   a sender who has changed anchor; a Send again whose first copy did arrive, shown
   once.

### Step 1: the change

The proposal above, made exact; corrected after the first review (step 3). Points it
left open are settled in the simplest honest way and marked *settled here, for review*,
each with the alternative.

**On the air** (spec "Packet formats", "Positions on the wire", "Message records",
"Notices"):

| | today | will be |
|---|---|---|
| a frame kind | 13, 14 and 18 to 63 reserved | 13, the **arrived notice**, and 14, the **not-there notice**, each first(1) format(1) dst_hop(6) src_hop(6) home(1) id(6), 21 bytes, 19.52 ms at the shortest preamble, 253.76 ms at the long; `home` the sender's home channel, where the ACK goes, 0 to 12, else rejected; `id` the long ID of the message it tells of. 18 to 31 reserved (below, the first byte). The kind is a value of the first byte, which tells every frame apart, not a spare bit of `home`, which would give that byte two meanings |
| DATA's first byte | `00aa aaaa`: `aux` 0 to 12 a message and the sender's channel, 13 to 63 a frame from node to node | `00ak kkkk`: `a` the **ask**, set by the origin's application, asks for notices; `kkkkk`, `aux`, 0 to 12 a message and the sender's channel, 13 to 31 a frame from node to node, with `a` 0, else rejected. Every node that sends the message on writes the ask as it received it, beside its own channel; a node never sets or clears it. `dst_pos` stays a position, its low five bits zero and ignored. *Revised 2026-12-19* ("Two formats made plainer") |
| the message ID and the long ID | hashes of `dst_pos ‖ dst_id ‖ payload` | the same; the ask is not hashed, so a node keeps it with each copy it may send: send queue, delivery queue, a kept page. *Revised 2026-12-19* |
| the long ID | kept in a node's tables, never sent | sent in a notice, and nowhere else |
| the format | 1; a node speaks format 1 alone; the bench build's test byte 0x22 | 2. A node speaks format 2 alone, byte 2; the bench build's test byte 0x23, formats 3 and 2 |
| the record | **arrived** among its fields: this node owns the destination, or the node took the message from it, or (at the origin) it gave the message back for no way | **arrived** renamed **done**, the same meaning: this node is finished with the message, and a later copy is only ACKed (in the code `Record::arrived()`, `set_arrived()`, `ARRIVED` in `tables/records.rs`, and their callers in `relay/forward.rs` and the tests). It gains **notice**, two bits of the flags byte, which an install's reboot keeps: none, not there or arrived, the last notice that began here, was passed on from here or ended here. It only moves forward, none to either kind and not there to arrived; a node begins, passes on or ends a notice only if it moves its record so. So a node sends at most one notice of each kind for a message; an arrived notice still follows a not-there one, never the reverse. A notice changes nothing else in a record: done stays as today, so a forged notice can neither end a search nor take away a "no way" |
| the ACK of a notice | | an ordinary ACK. A notice's own ID is its message's long ID with the kind, 13 or 14, XORed into the lowest byte of the 32-bit message ID, and its ACK carries that 32-bit ID: an ACK carries only the ID, and a notice and a return of the same message may be owed an ACK by the same neighbour at once. *Revised 2026-12-19*; the trial's masks were arbitrary constants |

**Who begins an arrived notice** (spec "Notices"):

| case | will be |
|---|---|
| a DATA without the ask | nothing, anywhere |
| the node the message is addressed to (`dst_id`) takes a hand-over of it, forward, return or delivery, by an ACK that takes it | the node that handed it over begins, as that ACK comes: the moment its record is marked done today, or, at an owner, the record done already by owning |
| an owner whose record of the message is gone by the delivery (the delivery queue outlives it) | begins nothing. *Settled here, for review*; the alternative keeps the parent in the delivery queue's entry, 7 bytes more each |
| the beginning node is the origin | the notice ends where it begins: the application is told, no frame sent |
| the origin's application sends to a contact on the node itself | nothing: no second check |
| a refusal (a full inbox, an application that takes no messages, D307, no budget) or a seen answer | no arrived notice; at a sleepy node's owner the copy is then dropped at the delivery TTL with a not-there notice (below) |
| the message arrives twice, by two paths | each node that hands it to the addressed node begins one, true each; where they meet, at a record whose notice is arrived already, the second is taken and goes no further. *Settled here, for review* |
| no place for it where it would wait | never begun |
| the node's own messages | a node never sets or clears the ask: it is set only by a phone through Send, never by the mailbox |
| the app | sets the ask for every text and text part a person writes to a contact (forms 0 and 1 holding a text or text part record); not for a fetch, a reaction, a card or a home |

**Who begins a not-there notice, and the delivery queue** (spec "Notices", "Delivery
queue", "Receiving DATA", "Bounds", "Overload waits"):

| | today | will be |
|---|---|---|
| a message for a sleepy node in a delivery queue | waits at least the delivery TTL; once **stale** it stays, and makes way for a new message at a full queue | dropped once it has waited the delivery TTL, 600 s, or when its hand-over under way then ends, asking or not, in a flush as at any other time. The stale rule goes |
| who begins a not-there notice | | the owner that queued the message for its node, as it drops undelivered, for a message that asks, a message for another node that it holds or would hold in its delivery queue: at the age, or for want of a place (an owner that came to own a message queued to send on, with its queue full). A node whose record has gone or has neither a parent nor a sender begins none. No other loss begins one: the wrong-hop cap, the count cap, a flush's hand-on, a refusal by a relay |
| a return or a notice held for a sleepy parent | stale like any | dropped by no age; a full queue gives up the oldest of them to a message for a node. A return is the sender's only word of no way, and an arrived notice waits past 1 100 s at the 99th percentile |
| a message arriving at a full queue | takes the oldest stale message's place, else a held return's | takes the place of the oldest return or notice held for a sleepy parent; else a message for another node is refused |
| a text waiting for a leaving neighbour (D186) | by the queue's rules of age and place | takes a place as any queued message, but is not dropped by age: its wait ends with the neighbour's next heartbeat or its entry |
| a mail item a home sends on, dropped at the person's owner | stale, then gives way | dropped at the age, silently, as the mailbox's replies do not ask; it comes again in a later round: after the app's 10 minutes for a place not come, or at worst after 6 hours when it was the round's last (phone-link "Mailbox") |
| a node that refuses every offer (a full inbox; an application that takes no messages) | offered once a ban for as long as it lasts | for a sleepy node, until the age, then dropped with a not-there notice; for a relay, unchanged |
| an arrived notice where the not-there notice of its message waits | | ends that one, unless its hand-over is under way, and takes its place in a full queue |
| the delivery TTL's row in Terms | "the network keeps what it holds for a node at least this long" | the longest the network keeps a message it holds for a node, and how long a relay keeps a sleepy node it has stopped hearing |
| an install's reboot whose time away outlasts the TTL | the delivery queue kept, stale | its messages for nodes dropped |
| the core | `next_wakeup()` includes when the oldest turns stale | when the oldest message for a node has waited the TTL |

**On the way back** (spec "Notices", "Return to parent", "Send queue"); both kinds alike:

| | will be |
|---|---|
| where it goes | routed as a return, the parent its only candidate; an untried neighbour never takes it forward |
| a sleepy parent | held in the delivery queue under every rule of a return held for a sleepy parent, stated by reference: dropped by no age |
| refused | waits the told wait and goes to the parent again. *Settled here, for review*; the trial told one ban |
| unanswered | as a return: to the parent again, dropped once the failure leaves it demoted or out of the table |
| in choosing what to send | counts as having travelled no hop; at the gate, as one queued for its parent; a node closing for a reboot chooses none, as for any packet, so nothing is added for it |
| taking one it would pass on | only for a place: in the regular room with the bucket, as any packet to send on, never a hop place, not the gate; for a sleepy parent, a place in the delivery queue that a return held there would take. Else refused for want of room |
| taking any other | taken, and it goes no further: at the origin, known by its record naming the application's sender; and where it ends, nobody told: no record, a notice that would not move the record forward, a sleepy parent to which a return would be dropped, a record with neither parent nor sender (a message handed on after a flush, or released from a wait for a refuser) |
| a sleepy node in its window | a notice it takes keeps it listening a hand-over more, as a DATA does |
| at the origin | it tells its application the long ID, the kind and the record's sender: `AppEvent::Notice` |
| a reboot into a new image | keeps the records' notice and the notices held or queued, each with its parent; any other reset loses them. *Settled here, for review*; the proposal kept only those held for a sleepy parent |

**The phone link** (spec "The service", "Sending", "Public nodes", "Versions"):

| | today | will be |
|---|---|---|
| Notices | none | `28bc0012-…`, read, notify: msg_id(4) kind(1) for each of the phone's messages lately told of, newest first, the kind as on the air, 13 arrived, 14 not there; empty when none. As many as one notification carries at an MTU of 247: 247 − 3 = 244 bytes, 48 entries, 240 bytes; a notification carries the newest whole entries that fit, 4 at the default MTU. One list with a kind, not a second list, which would double the RAM |
| Send | dst_pos(7) dst_id(6) payload(0–224), 13–237 bytes | ask(1) first, 1 asks for notices, 0 not, another value refused 0x13; 14–238 bytes. *2026-12-19* |
| whose | | the phone's own, by the record's tag as Given back's; a guest's while its link lasts |
| kept | | in RAM only, across the pairing's links; any reboot empties it. 240 bytes for each of 8 pairings and the guest's link, 2 160 bytes, out of the 20 856 bytes the call stack has above its floor (`core-interface.md`, Memory) |
| on a public node | Given back takes any link | Notices too |
| the app | | reads Notices at every link and marks each message an arrived notice names arrived, earlier attempts included, even one given back for no way or named by a not-there notice; that mark stays. A not-there notice for the newest attempt of a part not arrived marks it "Not picked up" with Send again; for an attempt already sent again it changes nothing shown |
| the link version, `oldest` | 4, 4 | 5, 5 |

**The payload** (spec "The payload"):

| | today | will be |
|---|---|---|
| version | 2, the only one | 3, the only one: bits 2 to 4 of the plaintext header's flags are the **attempt**, 0 to 7. The app and the home's mailbox write and read 3 alone; a contact whose card, or a home whose summary, says another version is not written to or fetched from until it says 3. On the bench every board and phone is updated together |
| Send again, after no way or not picked up | a new text, new `sent`; a receiver that had the first shows both | only the parts not known to have reached the node they are addressed to, each with the same records and `sent`, the attempt one higher, sealed in the form the contact takes now, to where a new text would go |
| the address in a part sent again | | by the rule for any message, where the part's words leave its 13 bytes free, which is all but a full part of a long text. It never counts as having told the contact the address: a receiver takes an address only from a message whose `sent` is newer than any it has heard from the sender (`bark-app/lib/contacts.dart`, `heard`), and a resend keeps its old `sent`; the next message carries it |
| Send again's limit | none | offered while the attempt is below 7 |
| `sent` | later than any the phone sent before | the same, but for a text sent again |
| the receiver | drops a payload it has taken already, by its 8-byte hash | also shows a text or part once: a later one with the same sender, `sent` and record, whatever its attempt, is taken, neither shown nor told of, and not new to the app for D315's rule of 24 places. *Settled here, for review* |
| a reaction | names the text by its first part's `sent` | the same; it lands on the one text |
| the home | keeps what reaches it | the same: two attempts that reach it are two items, shown once |

**The app** (`bark-app`, spec "Sending", Notices):

| | today | will be |
|---|---|---|
| a text's marks | a check: sent into the network | the check, then two checks, `Icons.done_all`, in the line's colour: tooltip and label "Arrived at their node", or "Arrived at their home" for an attempt to a home |
| the check's help | "The node has it and passes it on. The network does not say whether it arrives: if their node is off or has moved, it may never. It comes back if no way there is found." | "The node has it and passes it on. Two checks show it reached their node. One check does not mean it is lost: that news does not always come back. It comes back if no way there is found." |
| arrived: help | | "Their node took it; their phone gets it when it connects." For a home: "Their home took it; they get it when they next get their mail." |
| a text in parts | "2 of 3 sent" | two checks once every part has an arrived notice; "2 of 3 arrived" while only some have; "Recipient not found" when a not-there notice names the newest attempt of a part and not every part has arrived; else nothing more. Send again is offered while the highest attempt among the parts is below 7, and sends the parts not arrived, each one attempt above that highest, so the parts of one resend share an attempt |
| recipient not found | | a part of the newest attempt named by a not-there notice and not arrived: the mark "Recipient not found", with Send again, and a notice "Your text did not find Ann." outside its thread. Help: "Their node did not take it: it may be off or away. Now and then it reached them another way. Try again later with Send again; they will not see it twice." The same mark for a text to a home (the words of 2026-12-19, below) |
| no notice | | the text stays "sent", as today; the app never says "lost" |
| `bark.json` | 6 | 7: for each part, its attempt, the message ID of each attempt sent, and whether an arrived or a not-there notice named each |

### Step 2: the specification

- `docs/protocol.md`: "Duty-cycled receive and the long preamble"; "Addresses";
  "Message records" (notice); "Delivery" (the window); a new section "Notices",
  after "Sleepy nodes"; "Capacity and sizing"; "Updates over the mesh", the install;
  "What the protocol omits" (a listener; a forged notice); "Packet formats";
  "Positions on the wire".
- `docs/phone-link.md`: "The service" (Notices), "Sending" (Notices; no way), "Versions"
  (5), "Public nodes", "The payload" (version 3, the attempt, the receiver's test, Sent
  again, unique payloads).
- `docs/core-interface.md`: `AppEvent::Notice`; the ask in `AppCommand::Send`; §5's row.
- `docs/node.md`: what an install keeps, layout 5.
- `docs/roadmap.md`: D316; D10 and D126 marked superseded in part.

### Step 3: the first review, 2026-12-18

Two reviewers, one set to break the change, one to edit it hard; the coordinator weighed
their findings and decided the points marked "settled here". Each, and what was done,
on 2026-12-18:

| finding | done |
|---|---|
| the note was dated a day late | renamed to `-2026-12-18`, every date and reference corrected |
| "confirmation" and "confirmed" already mean the app confirming an inbox item | the frame is the **arrival notice**, the record's mark **noticed**; the event and the characteristic keep "Arrived"; "reached the node it is addressed to" where the app's sense is meant |
| a node taking a notice marked its record arrived, so a forged notice could end a search or take away a "no way" | only the beginning node's record says arrived, true by the hand-over; a notice changes only the noticed mark elsewhere |
| a text to a contact on the origin's own node counted as arrived | removed: no second check |
| Arrived kept across an install's reboot, and only five | RAM only, any reboot empties it; as many as one read returns, 61, the notification the newest 5 that fit; its RAM stated |
| payload version 2 read and written beside 3 | version 3 alone; what the card and summary rule then means stated |
| the fit test for a resend's address; an address in a resend is ignored by a receiver that heard a newer `sent`, lost while the sender believes it told | a part sent again carries no address and does not count as telling it; Send again sends only the parts not known to have arrived; with the same records, an introduction's card included, every part fits |
| a notice for a sleepy parent was admitted by the regular room, then dropped | admitted by the delivery queue's place for a return held there, refused without one; one a return would be dropped for ends where it is taken |
| a record with no parent that is not the origin's | the notice ends there, nobody told; the origin known by its record naming the sender |
| "a copy the node holds goes on" and "a node closing for a reboot sends none" in the note only | the first is moot now a notice leaves arrived alone, removed; the second follows from "Choosing what to send", stated in step 1 only |
| "Choosing what to send" orders by hops travelled; a notice carries none | it counts as having travelled no hop |
| the ACK's ID was said loosely in "Packet formats" | said once, in "Arrival notice": the long ID with every bit flipped, the ACK its 32-bit part |
| a forged notice missing from "What the protocol omits" | added to the list of forgeries; no defence |
| capacity: a recomputed 38 texts a day beside 40 elsewhere; a sleepy node's 74 and 53 ms an hour unclear | the rates count no notices, about 40 sent straight; what notices take stated once, estimated; the sleepy node's figure cut |
| D316 cited "Receiving DATA" and left out sections changed; D10's mark not in the neighbours' form | the list made true; D10 marked as D128 is |
| the proposal's "a reboot empties it" and "a refusal is one ban" | the proposal now says that step 1 governs where they differ |
| the 16 km² world named three ways | "16 km²" in the note; "16 km², people walking between stops" in the specification |
| the owner, 2026-12-18: a resend should carry the sender's address where the contact has not been told it, so that they can answer to the right node | a part sent again carries the address by the usual rule where it has room, every part but a full one; it still never counts as telling; the receiver's rule, an address taken only from the newest `sent`, stated in "The payload", where it was missing |
| the editor's rewrites and cuts | taken in substance: the section's opening, the one-notice rule, the ID, the refusal, the losses in two halves, "Sending" and "The payload" shorter, the history ("which brought", "which added Arrived", "which is now true", "as before") cut, the no-way bullet no longer repeats Sent again, the reaction said once |

### Step 1 again: the not-there notice, 2026-12-18

The owner added to D316 on 2026-12-18: "let's add the nack after 10 minutes to the
arrival notice spec." Step 1's rows above now say the change with it.

**Measured.** On branch `e2e-ack`, commits 992079ee to 72463c10, variant `drop600`
(`bark-proto/src/node/relay/confirm.rs`, `expire_held`), against `drop`, which drops a
held text only when its queue needs the place; outputs in
`target/claude/e2e-ack/absent/` (`d{1,2,3}-drop600`, `day16-drop600`, `d{1,2,3}-drop`,
`day16-drop`), the same worlds as above:

| | district of 4 km², 3 runs | 16 km², 1 run |
|---|---|---|
| texts not delivered, `drop` | 185, every one silent | 500: 495 silent, 5 given back for no way; 91 still queued at the end, a median 4 335 s |
| texts not delivered, `drop600` | 252: 62 told not there (25 %), 1 given back | 523: 104 told not there (20 %), 3 given back, 416 silent |
| from sending to not there at the sender's node, median and 9 in 10 | 719 to 933 s, 982 to 1 305 s by run | 772 s, 1 120 s |
| silent texts that never reached a delivery queue | | 362 of 416, 229 of them dropped at the wrong-hop cap |
| texts delivered after more than 600 s at their owner, `drop`: an estimate of the loss | 36 of 13 302 (0.27 %) | 62 of 17 503 (0.35 %) |
| not-there notices and their ACKs, of all airtime | 0.007 to 0.015 % by run | 0.013 % |
| mean messages in a delivery queue | | 0.87, `drop`; 0.48, `drop600` |
| arrived notices for texts not delivered | 0 | 0 |
| delivered texts named by a not-there notice whose arrived notice never came, `drop600` | 14 of 13 186 | 12 of 17 437 |
| texts not delivered / share of all messages delivered | 185 → 252; 97.8 → 97.4 % | 500 → 523; 96.2 → 96.1 % |

The airtime the specification states, 0.011 % and 0.013 %, is each world's pooled mean:
the district's 4.4 + 6.3 + 3.5 s of notices and 3.1 + 3.9 + 2.5 s of their ACKs in
60 251 + 69 483 + 90 227 s; single runs give 0.007 to 0.015 %. These figures, and those of
cost in the specification, are those of the first runs; the final ones, below ("The owner
on the cost"), replaced them in the specification.

**The decision.** The rows of step 1 above are amended in place with the second kind and
the drop at the age, so that a builder has one list. The words people read are in step
1's app table and in "The pages people read" below.

### The owner on the cost, 2026-12-18

More runs, in `target/claude/e2e-ack/absent2/` (trial commits b5ee576a, f6d58da1,
d8239d09 on `e2e-ack`): `base` keeps a held text until its place is needed, `d600` drops it
at 600 s with a not-there notice, `quiet` drops it with no notice.

| | texts not delivered, `base` → `d600` | delivered after more than 600 s queued, `base` | senders told, `d600` |
|---|---|---|---|
| district, ×1, 8 seeds | 510 → 636; the delivered share −0.35 points a seed, spread 0.24 | 114 of 35 629, 0.32 %; a median of 885 to 2 014 s by run | 184, a median of 714 to 933 s after sending by run |
| district, ×2, 2 seeds | 273 → 307 | 63 of 17 768, 0.35 % | 74 |
| district, ×3, 2 seeds | 432 → 458 | 80 of 26 501, 0.30 % | 139 |
| the 28 km² city D66 measured in, now with homes, ×1 | 429 → 495 | 70 of 11 538, 0.61 % | 158 |
| the same, ×3 | 1 345 → 1 592 | 189 of 34 416, 0.55 % | 299 |
| district, ×1, `quiet`, seeds 1 to 3 | 185 → 255, as `d600`'s 252 | | none: the loss is the drop's, not the notices' |
| district, ×1, a fifth of the sleepy nodes without a home away 1 to 3 h, back at the same place, 2 seeds | texts sent to them meanwhile delivered on return: 69 and 82 % → 4 % | | 74 and 84 % of the senders of those lost |

No run dropped or refused a message for a full delivery queue; the mean entries held fell
from 0.52 to 0.28 at ×1. Not-there notices took 0.007 to 0.046 % of all airtime, and
0.19 % with nodes away. In the `d600` runs without nodes away (district ×1, ×2, ×3 and the
city ×1, ×3), 107 of 961 not-there notices, 11 %, named texts that were delivered: 89 where
the node took the text and no ACK was heard, 18 where another copy arrived and its arrived
notice was lost; none for a full inbox. In the two runs with nodes away, 24 of 1 713.

Why keeping gains so little now, where D66 found 2.7 points: 70 % of people have a home,
which keeps a text on arrival. In the 28 km² city at ×1, 1 021 of 15 160 texts (7 %) went to
a sleepy node, and 70 of the 905 delivered to one (7.7 %) came after more than 600 s, as
D66 found per text; in the district 0.85 to 1.48 % of texts went to a sleepy node.

The owner, having seen these figures, kept the drop at 600 s with a not-there notice: a
message that waits for hours is a long shot of limited value, and nearly all are delivered
within minutes. What it gives up, stated in the specification ("Delivery queue", The cost
of the age; "Notices"): a person without a home whose node is out of reach for more than
ten minutes gets none of the texts sent meanwhile. A home is what keeps messages for a
person who is away.

For the manual's page about homes, once built: "Without a home, a message sent while your
node is out of reach for more than ten minutes is not kept: the sender is told and can
send again."

### Step 3: the review of the not-there notice, 2026-12-18

Two reviewers went over the change; the coordinator weighed their findings. Kept as
sound: the kind as a value of the first byte, the IDs XORed per byte, the record's notice
moving forward only, one list with a kind on the link, the stale rule's removal for
messages, D186's exception, the queue's sizing. Corrected, on 2026-12-18:

| finding | done |
|---|---|
| returns and notices held for a sleepy parent dropped by age: a return is the sender's only word of no way, and an arrived notice waits past 1 100 s at the 99th percentile | dropped by no age; a full queue gives up the oldest. The age is said once, in "Delivery queue"; "Bounds" refers; the repeat in "Sleepy nodes" cut; the Terms row, phone-link's "the least time", `bark-fw/README.md` and D316 made true |
| a not-there notice began at the count cap too | one beginning: the owner that drops undelivered a message it holds or would hold in its delivery queue; none from a node whose record has no parent or sender; one dropped in a flush as any |
| "a holder" sends it, though a holder is one that hears the node beat; "discarded"; bare "arrived" and "not there" as nouns; the link's kinds 0 and 1 | "the owner that queued it for its node"; "dropped"; "an arrived notice", "a not-there notice"; 13 and 14 on the link as on the air |
| the record's "arrived" shares the word with the notice | renamed **done** in the specification and `core-interface.md`; the code names for the builders in step 1 |
| a refused delivery at a sleepy node now ends at the age with a not-there notice, which "Notices" and "An application that takes no messages" denied | both say so |
| what a not-there notice says was too strong and its false case unmeasured | the owner dropped this copy after ten minutes in which the node did not take it; not that the node was not heard, not that the message did not arrive (14 of 13 186 and 12 of 17 437 delivered texts were also named by one), not that the person cannot be reached |
| the cost given as an estimate only | measured: texts not delivered 185 → 252 and 500 → 523, delivered share 97.8 → 97.4 % and 96.2 → 96.1 %, beside the estimate; that the simulator has no node off for hours stated; D66 superseded in part, its why made true; D186's mark reworded |
| "Notices" in a different order, with forward references | ordered: the ask, the two kinds and what each says, where one begins, the record, the ID, the way back, taking one, losses and figures; the editor's sentences taken |
| the app's words and a not-there notice for an attempt already sent again | "Recipient not found", with Send again, for the newest attempt only; help and manual words in step 1 and below; the home line cut, as a home is a relay |
| the note in two lists | step 1 amended in place; this section and "Step 1 again" keep the measurement and the decision; a dropped mail item's delay stated in phone-link "Mailbox" |

### Step 3: the second review, 2026-12-18

An adversarial read walked nine cases and found the design sound. Corrected, on
2026-12-18:

| finding | done |
|---|---|
| F1: a notification at MTU 247 holds 244 bytes, and 49 entries are 245 | 48 entries, 240 bytes; 2 160 bytes in all; a notification carries the newest whole entries that fit |
| F2: a return or notice held for a sleepy parent, dropped by no age, had no end once its node was gone | dropped, nobody told, when its node leaves the heard table ("Delivery queue"; "Return to parent" agrees) |
| a not-there notice whose way back needs a delivery-queue place at a node about to turn sleepy | never begun: such a node takes no more mail |
| C1 to C6: the core's wake-up, the Terms row, the home line, a citation and "three in four", the second-byte table, "about half" | the oldest message for a node; the longest an owner keeps a message it queued for a node; the home line cut, the same mark for a home (a home on a low battery turns sleepy); "Losses and figures", seven in ten (452 of 636 in the district); notice added; 40 %, 40 % and 15 % from the note's table |
| what a builder needs | `id(6)` the 32-bit ID as the ACK's, then the top 16 bits; the attempt `(flags >> 2) & 7`; `carry.rs` `LAYOUT` 1 to 2; the app's marks for a text in parts, Send again's attempts and `bark.json` in step 1 and phone-link "Sending"; "a home's setting" |
| figures without a named base, pooled medians that the files cannot give, false marks mixed with the away runs | each figure named by world, load and runs; medians as ranges by run; 107 of 961 not-there notices for delivered texts without the away runs |
| the editor's sentences | taken in substance: the cost's two sentences, what a not-there notice does not say, where one begins, the estimate for texts alone. "A notice goes from the node … to the origin" cut, as "The way back" says it |

**For the firmware, the bench console** (`bark-fw/README.md`, "Bench build", the `text`
row, to change when built): `text` sets the ask; a notice ending at the origin logs
`bench: notice id=<message ID> kind=arrived` or `kind=not-there`, so the board tests of
step 6 can read it.

**Step 2 for it**, done 2026-12-18:

- `docs/protocol.md`: "Notices" (renamed from "Arrival notice", the two kinds, where a
  not there begins, the order, the ID, what they say, the figures); "Delivery queue"
  (the drop at the TTL, the full queue, a leaving neighbour, the loss measured); the
  delivery TTL's row; "Message records" (notice); "Overload waits"; "Bounds"; "Sleepy
  nodes" (a node gone dark); "Capacity and sizing"; "Updates over the mesh" (the time
  away past the TTL); "What the protocol omits"; "Packet formats" (kind 14); and every
  reference to the section.
- `docs/phone-link.md`: Notices, with a kind; the app's marks; Sent again
  after a not there.
- `docs/core-interface.md`: `AppEvent::Notice`; the wakeup at the TTL; §5's row.
- `docs/node.md`: the records' notices.
- `docs/roadmap.md`: D316 extended; D66 superseded in part, D186 revised.
- After the review (step 3 of it, above): "Receiving DATA" (case 1, done; an
  application that takes no messages), "Return to parent", "Why the search finds a path";
  phone-link "Mailbox"; `bark-fw/README.md`.

### Versions

Each rises in the commit that builds what it changes (`AGENTS.md`, "Versions"). The
builders bump them; the specification states the new numbers.

| | today | will be | why | where in the code |
|---|---|---|---|---|
| the air's format | 1 | 2 | a new frame kind, and the ask in DATA's first byte | `bark-proto/src/wire.rs` `FORMAT`; the bench build's test byte |
| the link version, and each side's `oldest` | 4, 4 | 5, 5 | a characteristic added to the table, Notices, and Send's `ask` byte | `bark-link/src/lib.rs` `VERSION`, `OLDEST`; the app's |
| the layout of what an install keeps | 4 | 5 | the record's flags byte gains two bits, its notice; notices held or queued are kept | `bark-node/src/tables.rs` `VERSION` |
| the layout of a kept page | 1 | 2 | a page marks its form, a message, a message that asks, or a notice of either kind, and `AT`'s low four bits are all taken (`OWN`..`INBOX_AT`, `FLUSHED`, `RETURN`) | `bark-node/src/carry.rs` `LAYOUT` |
| the payload's version | 2 | 3 | the attempt in the plaintext header's flags; a version 2 reader drops a payload with those bits set (`bark-app-layer/src/plain.rs`) | `bark-app-layer/src/lib.rs` `VERSION`, which cards and summaries tell |
| the app's `bark.json` | 6 | 7 | a text's attempt and its notices | `bark-app/lib/message_file.dart` `version` |
| the app's `contacts.json` | 2 | 3 | the migration marks every stored card as reading payload version 3, so that the card rule lets the app write to them (every phone and board takes this release together) | `bark-app/lib/contacts.dart` |
| the store's pages | 3 | 3 | nothing stored in them changes | |
| the image version, the app's build | | rise with the release | | |

### The pages people read, once the app is built

The one list of pages to change is this section with the additions of step 4, "7. Pages
to change when built".

They say what is built, so they change with the app, not now. The sentences that
change, and their new wording:

`site/manual.html`, "Writing and reading messages":

- The list of marks gains, after "a check: sent into the network.": "two checks: it
  reached their node, or their home."
- "The check does not mean it has arrived: a message can still be lost on the way. The
  network sends no news of arrival; you know it came only when the person answers or
  reacts to it." becomes "Two checks come when their node, or their home, has taken it,
  often a few minutes later. One check most often means it arrived too: the news of
  arrival is sometimes lost."
- After the "No path found" paragraph: "If their node does not take a message, the app
  says \"Recipient not found\": their node may be off or away. Tap **Send again** later
  to try once more; they will not see it twice." The table of what a mark means gains a
  row: "\"Recipient not found\" under a sent message | Their node is off or away. Tap
  **Send again** later." (the words of 2026-12-19, below)
- "tap **Send again** to send it once more, as a new message, or **Cancel** to remove
  it." becomes "tap **Send again** to send it once more, or **Cancel** to remove it. If
  the first did arrive, they see it once."
- The same in `site/sv/manual.html` and `site/uk/manual.html`, by hand.

`bark-app/README.md`, "Screens", a thread:

- "a check, sent into the network, whose tooltip says the network does not say when it
  arrives, as it sends no such news; it only gives back what it cannot send (spec
  "Addresses")." becomes "a check, sent into the network; two checks, arrived at their
  node or their home, once an arrived notice names it; "Recipient not found", with Send again,
  once a not-there notice names its newest attempt (spec "Phone link", Sending,
  Notices). A text without a mark has most often arrived too."
- "Send again sends the whole text as a new one, with new `sent` and so new IDs, as the
  relays that searched keep their record of the first; a receiver that did get the first
  shows both." becomes "Send again sends the parts not known to have arrived, with the
  same `sent`, the attempt one higher, so new IDs, as the relays that searched keep their
  record of the first; a receiver that did get the first shows it once (spec "The
  payload"). It is offered seven times."
- The strings: `sentTakenHelp` as in step 1; `sentNoWayHelp`'s "Send again tries once
  more, as a new message" becomes "Send again tries once more; if the first arrived,
  they see it once"; new `sentArrived`, `sentArrivedHome`, `sentArrivedHelp`,
  `sentArrivedHomeHelp`, `sentPartsArrived`, `sentNotPickedUp`, `sentNotPickedUpHelp`
  as in step 1, with the Swedish and
  Ukrainian.

`docs/status.md`: the row "A protocol question; the hops are acknowledged and nothing
end to end." becomes "A protocol question; the sender's node hears of arrival only
where an arrived notice gets back, and of a text its recipient's node did not take where
a not-there notice does (D316)."

## Step 4: the code's plan, 2026-12-18

D315's code (branch `mail`, 19ea726d) reaches `main` first; this plan is made against it,
and every `path:line` below is as on `mail` at that commit. `confirm` holds D316's
specification and no code. Nothing here is written yet.

### The one choice that shapes the rest

The ask is a field of its own, `ask: bool`, beside the destination in every type that
holds a message: `wire::Data`, `send_queue::Message`, `delivery::Queued`, `reboot::Held`,
`AppCommand::Send`, `bark_node::app::Outgoing`, `bark_link::Send`. A position stays a
`Position` everywhere, and `MsgId::of` does not take the ask (revised 2026-12-19, "Two
formats made plainer"). A field is added to the struct literals, so the compiler finds
every place that builds a message from another and must carry the ask (Risks, 1).

A notice waiting at a node is a `Message` whose `notice` is set: the send queue, the
delivery queue, admission, the gate, the hand-over and the kept pages then serve it as
they serve a return, and each place that must differ asks `message.notice()`. Its
`id` is the notice's own ID, so the ACK, the owed reply and the hand-over match it
without change; the message it tells of is that ID with the kind XORed back.

### 1. The shape, crate by crate, in building order

**`bark-proto`, the wire and the IDs**

| where | change |
|---|---|
| `wire.rs:35` | `FORMAT` 1 → 2; the module table (`wire.rs:10-23`) gains `NOTICE` |
| `wire.rs` | add `pub enum NoticeKind { Arrived = 13, NotThere = 14 }`, ordered so that not there comes before arrived ("only moves forward"), with `code()`; add `pub struct Notice { kind, dst_hop, src_hop, home: Channel, of: MsgId }`, `NOTICE_LEN = 21` with offsets after `BODY` (the DATA header's `dst_hop`, `src_hop` at the same places), `Packet::Notice(Notice)`, its `encode` (`id` = `of.to_bytes()`, the 32-bit ID then the top 16, as `ids.rs:94`), its `decode` (`exact`, `format`, `channel(home)` else `ChannelOutOfRange`) ahead of `decode_update`, and `sender()` = `src_hop` |
| `wire.rs:496-521` | `Data.ask: bool`; encode writes it as bit 5 of the first byte beside the channel, decode reads it; `dst_pos` stays a `Position`, `Data::msg_id` unchanged |
| `wire.rs:710-712` | `DecodeError::Reserved` is 18 to 31; a frame from node to node (13 to 31) with bit 5 set is rejected, as one of those |
| `ids.rs:77-84` | `MsgId::of` unchanged; add `MsgId::notice(self, kind) -> MsgId`, the 32-bit ID XORed with `kind.code()`, so its lowest byte, the top 16 bits unchanged, its own inverse; that 32-bit ID is the notice's ACK `id` |

**`bark-proto`, the tables**

| where | change |
|---|---|
| `tables/records.rs:51`, `:167`, `:189` | `ARRIVED`, `arrived()`, `set_arrived()` → `DONE`, `done()`, `set_done()`, and every caller (`forward.rs:775`, `:1183`, `:1288`, `:1305`, `:1368`, `:1970`, `:2197`, `:2204`, `:2825`, the tests) |
| `tables/records.rs` | the record's **notice** in two spare bits of `flags` (32 and 64; `OWN` and `FROM_SLEEPY` hold 8 and 16): `notice() -> Option<NoticeKind>`, `moves_to(kind) -> bool` (none to either, not there to arrived), `set_notice(kind)`. `Record` stays 48 B. `kept`/`restore` (`records.rs:406-480`) carry the byte as now |
| `tables/send_queue.rs:131-186` | `Message { dst_pos, dst_id, id, len, ask: bool, notice: Option<NoticeKind>, payload }`; `Message::new` takes the ask; add `Message::notice_of(of: MsgId, kind)` (no payload, `dst_id` `NodeId::NONE`, `id` = `of.notice(kind)`), `notice()`, `told_of()` and `record_id()` (`told_of()` for a notice, else `id`) |
| `tables/send_queue.rs:306-325` | `Outgoing::frame` builds `Packet::Notice` for a notice (its `home` this node's home, `of` = `told_of()`), `airtime` its 21 bytes; `Outgoing::data` is never called for one (a `debug_assert`) |
| `tables/delivery.rs:74-182` | `Queued.ask: bool`, `Queued.notice: Option<NoticeKind>`, `Queued::notice_of(of, kind, parent, now)`; `returns()` stays (a message held for its sleepy parent); add `for_parent()` = `returns() \|\| notice.is_some()` |
| `tables/delivery.rs:294-343` | the stale rule goes: `stale`, `stale_from`, the stale branches of `places`, `room_at`, `make_room`. In its place: `places(now)` = free + entries `for_parent()`; `give_place()` takes the oldest `for_parent()` entry; `expires_at(except)` = the earliest `enqueued + ttl` of an entry for a node, not `for_parent()`, not `waits()` (D186), not the delivery under way (`except`); `expired(now, except)` the oldest such past it; `room_at` = now if a place is free or would be given, else `expires_at`. The module doc (`:1-12`) says the age, not stale |

**`bark-proto`, the relay**

A new module `node/relay/notice.rs` holds what is the notices' alone; `forward.rs` and
`relay/delivery.rs` call it at the points listed.

| function (new, in `notice.rs`) | does (spec "Notices") |
|---|---|
| `begin(of, kind, now, emit)` | the record of `of` must exist, ask (the `ask` of the copy, which the caller has), `moves_to(kind)`, and hold a sender or a parent; at the origin (`record.tag()`) set the notice and emit `AppEvent::Notice`; else only with the place a notice passed on would take (`admits`, below), then set the notice and queue or hold it (`send`). Emits `Trace::NoticeBegun` |
| `heard(n: Notice, now, emit)` | from `relay.rs` for a notice addressed here: the verdict (taken, or refused for want of room with the wait `refusal_wait` tells, as any refusal), an ACK owed with `Take` holding `Message::notice_of`, as `forward.rs:1050-1104` does for a DATA; `renews` for a sleepy node that takes it |
| `admits(of, kind, parent, offered)` | the regular room and the bucket as for a packet to send on at count 0, so never a hop place and no gate (`forward.rs:679` `admit`); for a sleepy parent (`holds_for`) a free place in the delivery queue, or the place of a waiting not-there notice of the same message for an arrived one |
| `taken(take, now, emit)` | once the ACK has gone (`forward.rs:1339` dispatches a notice here): checks the place again, moves the record, then `send`; one that does not move the record, has no record, no parent and no sender, or whose parent is a sleepy node this node does not hold for and that needs a window, ends here, nobody told |
| `send(of, kind, record, now, emit)` | the origin: `AppEvent::Notice`. A parent `holds_for`: held in the delivery queue (an arrived notice replacing a waiting not-there notice of the message unless that one's hand-over is under way). `needs_window`: dropped, `ReturnUnheard`. Else queued, `Kind::Return`, `to` the parent |
| `route(out) -> Routed` | from the top of `forward.rs:2141` `route` for a notice: the parent from the record (gone: dropped, `NoRecord`); banned: `Routed::Banned`; demoted or out of the table after a failure: dropped; else `Routed::To` the parent. Never `next_hop`, so no untried neighbour takes it |

Changes in the existing relay code:

| where | change |
|---|---|
| `relay.rs:1146-1172` | a `Packet::Notice` arm: the sender's channel, signal and heard-table note as for a DATA (`home` for `aux`), then, addressed here, `answer_from` and `notice::heard` |
| `forward.rs:2822-2827` | the addressed node took a forward or return: the record done, as now, and `begin(Arrived)` |
| `relay/delivery.rs:188` `delivered_to` | the node took a delivery: `begin(Arrived)`, the ask passed in from the hand-over's message, as the entry is removed here |
| `forward.rs:2806` `returned_held`, the flush (`forward.rs:1524` `hand_on`, `relay/delivery.rs:206-267` `feed_direct`) | a held notice is treated as a held return: one attempt in a flush, never handed on |
| `forward.rs:2111-2128` `make_way` | a notice stays `Kind::Return` |
| `forward.rs:2511` `stamp`, `:2547` `count`, `:2598` `wrong_hop` | a notice carries no counts: skipped |
| `forward.rs:2738` `refused` | a notice waits the told wait for its parent and goes again; no going round, no wait for a refuser |
| `forward.rs:2869` `handover_failed` | a notice: the failure counted against the parent as any (`count_failure`), then `route` drops it if that left the parent demoted or gone |
| `forward.rs:1451-1491` `arrive` | `make_room` → `give_place`; `Pushed::Full` (an owner that came to own a queued message, its queue full) drops it, `DeliveryFull`, and `begin(NotThere)` |
| `forward.rs:1586-1612` `wait_for` (D186) | takes a place by `give_place` too; never dropped by age (`expires_at` skips `waits()`) |
| `relay/delivery.rs:297-312` | `make_room` becomes `give_place`, dropping the entry given up (`ReturnEvicted` for a held return or notice); new `expire(now, emit)`: drops `expired(...)`, `QueueExpired`, and for one that asks `begin(NotThere)` |
| `relay.rs:119-160`, `:868-918` | a timer `DeliveryAge` at `delivery.expires_at(current)` running `expire`; `HeardExpiry` runs `heard_expired`, which also drops every `for_parent()` entry whose node left the heard table, nobody told. `next_wakeup` then includes both |
| `forward.rs:1411-1428` `record_place` | protects `record_id()` of what is queued, so a queued notice keeps the record it is routed by |
| `relay.rs:809` | `returns` counts returns, not notices |
| `node/transfer.rs:277-318` `Take` | unchanged in form; `Take::data` only for a message |

**`bark-proto`, the interface** (`event.rs`)

| where | change |
|---|---|
| `event.rs:121-132` | `AppCommand::Send.ask: bool`: the application gives it; the core never sets it |
| `event.rs:367-413` | `AppEvent::Notice { msg_id: MsgId, kind: NoticeKind, tag: u8 }` |
| `event.rs` `Trace` | `NoticeBegun { of, kind }`, so the simulator tells a notice never begun from one lost; a notice dropped is `Trace::Dropped` with its own ID and the reasons a return has |
| `node/relay/reboot.rs:22-180` | `Held.ask: bool`, `Held.notice: Option<NoticeKind>`; `held()` yields queued notices (`HeldAt::Forward { parent: None, place: 0 }`) and held ones (`HeldAt::Return`), `put_back` takes them back. A time away past the TTL drops messages for nodes through the age rule at the first step, whose records are gone too, so it begins no notice |

**`bark-node`**

| where | change |
|---|---|
| `app.rs:14-24` | `Outgoing.ask: bool`; the mailbox's replies never ask |
| `carry.rs:29-62`, `:90-190` | `LAYOUT` 1 → 2, which moves the layout to `AT`'s bits 6-7 (`LAYOUT_SHIFT` 6) and gives bits 4-5 the page's form: 00 a message, 01 a message that asks, 10 an arrived notice, 11 a not-there notice. `POS` holds the position as now. A notice's page: `LEN` 0, `DST` the long ID of the message it tells of, `ID` the notice's own 32-bit ID, which checks the first four bytes of `DST` and the kind; the CRC-8 also covers `DST` for a notice page. `CHECK` stays at byte 255: there is no byte to add |
| `tables.rs:27` | `VERSION` 4 → 5 |

**`bark-driver`**: `lib.rs:1105` passes `Outgoing.ask`. Nothing else.

**`bark-link`**

| where | change |
|---|---|
| `lib.rs:18`, `:22` | `VERSION`, `OLDEST` 4 → 5 |
| `lib.rs:48-94` | `uuid::NOTICES = 0x28bc0012_…` |
| `lib.rs` | `Notices`: up to 48 entries of `msg_id(4) kind(1)`, newest first; `encode(room)` writes the newest whole entries that fit `room` (`value_room(mtu)`, `lib.rs:38`): 4 at the default MTU, 48 at 247; `decode` for the CLI and the tests |
| `lib.rs:430-470` | `Send.ask: bool`, the value's first byte, 0 or 1, another refused 0x13; `msg_id` unchanged |

**`bark-app-layer`**: `lib.rs:39` `VERSION` 2 → 3 (cards' `reads` and summaries' `newest`
follow it); `plain.rs:140-145`, `:219-232`: `Header.attempt: u8`, bits 2 to 4, written
and read, bits 5 to 7 still rejected; `vectors.rs` regenerates `vectors.json` with a
text of attempt 0 and one of attempt 3. The mailbox (`mailbox.rs`) is untouched: its
replies go with the ask clear because `bark-node` never sets it.

**`bark-fw`**

| where | change |
|---|---|
| `logic/src/notices.rs` (new) | `Notices`: one list of 48 per pairing record and one for the guest's link, the only guest at a time, 9 × 240 B = 2 160 B; `told(to, msg_id, kind)` puts the entry first; `read`, `linked`, `ended` (the guest's dropped), `record_changed` (emptied); nothing kept across a reboot |
| `logic/src/given_back.rs:182-200` | the tag-to-phone lookup factored out of `give_back` as `whose(tag) -> Option<To>`, used by both |
| `src/ble/gatt.rs:150`, `:184` | the Notices characteristic, read and notify, its CCCD, a 240-byte value |
| `src/ble/values.rs:48`, `serving.rs:175`, `state.rs:151`, `:296-315` | `notices_now(slot, mtu)`, a `notices` change flag, the notification at each new entry |
| `src/ble/node_side.rs:123`, `mod.rs:69`, `:307`, `:332` | `notice(tag, id, kind)`; the guest's list made and dropped with its link; `record_changed` |
| `src/node.rs:406-457` | `AppEvent::Notice` → `crate::ble::notice`, logged `notice id=<id> kind=arrived` or `kind=not-there` |
| `src/bench.rs:597-620` | a notice of the bench's tag logs `bench: notice id=<id> kind=arrived` or `kind=not-there` |
| `logic/src/bench.rs:204-228` | `text` sends with the ask set; `payload` with it clear (its address is the app's 13 bytes) |
| `scripts/checks.py`, `bench/d316-notices.toml` (new) | the step-6 checks read the `bench: notice` lines (Tests, below) |

**`bark-cli`**: `link.rs` `Char::Notices`; `phone.rs:766` `send` takes the ask,
`messages.rs:40` `send` sets the ask for each part of a text; a `notices(l)` read,
printed by `messages` as `notice <id> arrived` or `not-there` after the given-back line
(`messages.rs:155`); `person.rs` `open` prints a text's attempt; `fake.rs` serves
Notices. The link and payload versions come from the crates' constants.

**`bark-sim`**

| where | change |
|---|---|
| `app.rs:97-144`, `:169` | the traffic model's texts ask (`traffic.rs` `TRAFFIC` tag), fetches and replies (`homes.rs`) do not; `AppEvent::Notice` → `texts.rs` |
| `texts.rs` | per text: when its arrived notice and its not-there notice reached its origin; the summary's share of delivered texts with an arrived notice, the delay from arrival to it (median, 9 in 10, 99 in 100), not-there notices and how many named delivered texts, texts dropped at the age (`texts.rs:402` reads `QueueExpired`, now a loss and no longer "stale") |
| `metrics.rs:931` `TypeAirtime` | `notice_us` for `Packet::Notice` and the ACKs that answer one, by the notice ID |
| `checks.rs` | at the end of a run: no arrived notice for a text not delivered; at most one of each kind per text at its origin; no not-there after an arrived one there |
| `install.rs:423`, `:822` | the notice pages through `bark_node::carry`, as messages |
| `scenarios/` | the 16 km² world of the trial (`target/claude/e2e-ack/day16.toml`) added as `walkers-16km.toml`, so the figures can be run again; the district is `review-s4-small.toml` at the trial's 6 300 s |

**`bark-app`** (where D316 meets D315's code: `messenger.dart`, `sending.dart`,
`mailbox.dart`, `contacts.dart`)

| where | change |
|---|---|
| `lib/link.dart:12-16` | `linkVersion` 5 (`oldestNode` follows); `Uuids.notices`; `Notices.decode` of `msg_id(4) kind(1)` entries |
| `lib/link.dart:515` | `encodeSend(dst, payload, {ask})` writes the ask byte first; `msgId` unchanged; `Address` stays a position and an ID |
| `lib/node_link.dart:92`, `:179`, `lib/ble_link.dart:471-480`, `:595`, `test/fake_node.dart` | `readNotices()`, `noticesNotified`; the fake node keeps 48 per pairing and the guest's |
| `lib/session.dart:232-246`, `lib/sending.dart:77-111` | Notices read at every link after Given back, and on each notification: `Sending.noticesCame` marks attempts by ID |
| `lib/outgoing.dart:212-277` | `Outgoing.asks`: true for `OutText` alone. `OutText` keeps `attempts`, one per attempt sent: its message ID, where it went (`Toward`), arrived, not there; the payload and ID are the newest attempt's. `replaced` goes |
| `lib/messenger.dart:174-204`, `:213-229` | `_text` seals with `Header(..., attempt)`; `sendAgain` seals again only the parts not arrived, each with its `sent` and words, the attempt one above the text's highest, to `c.toward(now())` (D315's rule), the address by `_withAddress` (`:132`) where the part leaves 13 bytes, and never writes `sentMine` for it (`:117`); offered while the highest attempt is below 7 |
| `lib/sending.dart:356-386` | `sendAgain` takes the newest attempt not arrived after no way or a not-there notice of that attempt; the resent part keeps its place in the thread, as its `sent` is the same |
| `lib/messenger.dart:449-502` | `_open` tells a repeat: a text or part whose sender, `sent`, record, part and words a shown one has, whatever the attempt, is taken, not shown, not told, and `_take` returns false, so D315's `itemCame` (`:396`) does not count it new (spec "The payload") |
| `lib/app_layer.dart:21`, `:850`, `:955` | `formatVersion` 3; `Header.attempt`; `writePlain`, `readPlain` (`p[0] & ~0x1f`) |
| `lib/contacts.dart:301` | `contacts.json` 2 → 3: a version-2 file is read with every card's `reads` set to 3 (every phone and board takes this release together); a contact whose card says another version is not written to, with a line saying their app needs an update (the rule exists today in the specification and not in the app, `card.dart:58-71`) |
| `lib/message_file.dart:76` | `bark.json` 6 → 7: the attempts. A version-6 file is set aside, as the store does at every version (`store.dart:34-56`) |
| `lib/ui/common.dart:181`, `:234`, `:423`, `lib/ui/thread_screen.dart:566-760` | the marks of step 1: `SentMark.arrived`, `arrivedHome`, `notPickedUp`; "2 of 3 arrived"; Send again beside "Not picked up" as beside no way, hidden at attempt 7 |
| `lib/l10n/app_{en,sv,uk}.arb`, `l10n.dart` | the strings of "The pages people read" in three languages |

### What the trial shows, and what the real code keeps of it

| trial (`e2e-ack`) | real |
|---|---|
| `node/relay/confirm.rs`, a module beside `forward.rs` | kept as `notice.rs`; its switches, variants, small and middle frames, `asks()` reading the payload's format byte, `absent_stale` run at every event and `expire_held` go |
| `wire.rs` `Confirm` with `absent`, aux 13 and 19 | `Notice` with a `kind`, 13 and 14; the same 21 bytes and the same field order |
| `ids.rs` `confirm_twin`, `absent_twin`, arbitrary masks | `MsgId::notice(kind)`, the kind XORed into the 32-bit ID's lowest byte |
| `tables/records.rs` `CONFIRMED`, `ABSENT`, `last_handed` (record 56 B) | one two-bit notice in `flags`, moving forward only; `last_handed` goes, the record stays 48 B |
| `send_queue.rs` `CONFIRM_MARK` as `dst_id` and the form in `lat` | `Message.notice` |
| `confirm_heard`: admission at count 0, refused with one ban | the same admission; the refusal tells the wait the line gives, as any |
| `confirm_on`: record, origin, `holds_for`, `needs_window`, `regular() >= SEND_QUEUE` | the same order; room by `admits`, the bucket included |
| begun at `handover_done` and at the delivery | the same, and the not-there notice only at the age and a full queue, never at the count cap (`absent_given_up(HandOverCap)`, `FlushCap`) |
| the age drop by a check at every event | `Timer::DeliveryAge`, so `next_wakeup` includes it |
| `bark-sim/src/confirms.rs` (1 300 lines, environment switches) | counting in `texts.rs`, airtime in `metrics.rs`, checks in `checks.rs` |

### 2. What is removed

- The delivery queue's stale rule: `tables/delivery.rs:294-343` in part, its two tests
  (`:461`, `:488`), `relay/reboot.rs:342-348`, the doc at `tables/delivery.rs:1-12`.
- 13 and 14 among the reserved kinds (`wire.rs:710`, the test at `wire.rs:1464`).
- `Record::arrived` and its name everywhere.
- In the app: `OutText.replaced`; Send again's whole new text with new `sent`
  (`messenger.dart:206-229`); the old `sentTakenHelp`, `sentNoWayHelp` wording.
- `me.dart:84-87` `homeReads`, if the correction of "Gaps" (below) is taken.

### 3. The versions and the commit that raises each

| version | from → to | commit |
|---|---|---|
| the air's format, `wire.rs:35`; the test byte of D208 0x22 → 0x23 (`wire.rs:1578-1601`, `tests/formats.rs:19`) | 1 → 2 | the interface commit, which brings the frame and the ask |
| what an install keeps, `bark-node/src/tables.rs:27` | 4 → 5 | part A's commit that keeps the records' notices and the notice pages |
| a kept page, `bark-node/src/carry.rs:61` | 1 → 2 | the same commit |
| the link and `oldest`, `bark-link/src/lib.rs:18`; the app's `link.dart:12` | 4 → 5 | part B's commit adding Notices and Send's ask to the table; part C's commit using them |
| the payload, `bark-app-layer/src/lib.rs:39`, `app_layer.dart:21` | 2 → 3 | part C's first commit, both languages and the vectors together |
| `contacts.json`, `contacts.dart:301` | 2 → 3 | the same commit, with the migration |
| `bark.json`, `message_file.dart:76` | 6 → 7 | part C's commit of the attempts |

The image version and the app's build rise with the release, not here.

### 4. The split

**First, one interface commit**, by the coordinator, on a branch from `main` once D315 is
merged; the parts branch from it. It changes types and call sites and no behaviour but
the bits kept:

- `bark-proto`: `ask` through `Data`, `Message`, `Queued`, `Held`, the first byte's codec;
  `NoticeKind`, `Notice`, `Packet::Notice` and its codec, `FORMAT` 2; `MsgId::notice`;
  `AppEvent::Notice`, `AppCommand::Send.ask`, `Trace::NoticeBegun`; a
  `Packet::Notice` arm in `relay.rs` that ignores it.
- `bark-node` `Outgoing.ask`; `bark-driver`; every call site in `bark-sim`, `bark-fw`,
  `bark-cli`, the ask clear. `carry.rs` keeps no ask until part A's layout 2, and
  `bark_link::Send` gains its byte in part B with the link version: nothing asks before.

The contract the parts build on, stated there and in the specification:

| | |
|---|---|
| `AppCommand::Send { dst_pos, dst_id, payload, ask, tag }` | `dst_pos` a position; `ask` whether the message asks for notices |
| `AppEvent::Notice { msg_id: MsgId, kind: NoticeKind, tag }` | at most once per kind per message, arrived never followed by not there |
| Notices, `28bc0012-…` | `msg_id(4) kind(1)` × up to 48, newest first, kind 13 or 14 |
| the plaintext's flags | bit 0 address, bit 1 greater, bits 2-4 attempt, 5-7 zero; payload version 3 |

**Then three parts, each in its own checkout:**

| part | owns | depends on | stub |
|---|---|---|---|
| A, the protocol | `bark-proto`, `bark-node`, `bark-driver`, `bark-sim`, `scenarios/` | the interface | none |
| B, the node's link | `bark-link`, `bark-fw` (all of it, `bark-fw/README.md` too), `bark-cli` | the interface | none: `AppEvent::Notice` exists, and its host tests drive `logic/notices.rs` directly; the bench lines are checked on boards after A |
| C, the payload and the app | `bark-app-layer`, `bark-app`, `site/` | nothing of A or B | the fake node (`test/fake_node.dart`) serves Notices as the table says |

No file is in two parts. `docs/status.md`, `README.md`, `DEVELOPING.md` and the note are
the coordinator's. Merge order: interface, A (the simulations then run on it), B, C;
B and C may land in either order, as each is tested against the contract above. Each part
runs what CI runs (`.github/workflows/ci.yml`) before it is offered.

### 5. Tests

**Each rule of step 1, and its test.** Core tests in a new
`bark-proto/src/node/relay/tests/notices.rs` on the harness of `tests.rs`, unless a
place is named.

| rule | test |
|---|---|
| the frame: 21 B, both kinds, 19.52 ms and 253.76 ms; rejected at another length, `home` 13-15, another format; 13 and 14 not reserved, 18 and 31 reserved; a frame from node to node with the ask set rejected | `wire.rs` tests, the `round_trip` list and `reserved` |
| the ask kept: decode then encode, through `Message`, `Queued::message`, a kept page of each form, `Send`; passed on unchanged by a forward, a return, a delivery; the message ID the same with either ask | `wire.rs`, `send_queue.rs`, `tables/delivery.rs`, `bark-node/src/carry.rs`, `bark-link` tests; a line of relays; `ids.rs` |
| the notice's ID: the kind in the lowest byte, its own inverse, three IDs apart, the top 16 bits unchanged | `ids.rs` |
| the record: done; notice forward only; kept | `tables/records.rs` |
| an arrived notice goes hop by hop to the origin, once, `AppEvent::Notice` with the tag | a line of four relays |
| no ask: nothing anywhere | the same line |
| begun at the origin: no frame; to the node itself: nothing | two tests |
| a delivery to a sleepy node: begun at the holder at its ACK; a refusal or a seen answer begins none | the sleepy-node harness (`tests.rs` holders) |
| two copies by two paths: each begins one; the second goes no further | a ring |
| a sleepy parent: held in the delivery queue, goes in the window, not dropped by age, dropped when the node leaves the heard table; not heard beat: dropped | the sleepy-node harness |
| a notice taken in a sleepy node's window keeps it listening a hand-over more | `tests/watch.rs` |
| refused: waits the told wait, goes to the parent again, and an untried neighbour that arrives meanwhile never takes it | a line with a third neighbour added |
| unanswered: counted against the parent, dropped once it is demoted or gone | a line, the parent silenced |
| admission: the regular room and the bucket, never a hop place, not the gate; refused without room | `tests/queue.rs` |
| the gate counts it toward its parent; chosen as one that travelled no hop; none chosen while closing | `tests/queue.rs`, `tests/timing.rs` |
| the age: a message for a node dropped at 600 s, with a not-there notice if it asks; under way: when that hand-over ends; D186's wait: not by age; `next_wakeup` at the age | `tests/gave_way.rs` |
| a full queue: a message for a node takes the oldest held return or notice, else is refused | `tests/queue.rs` |
| an arrived notice ends a waiting not-there notice and takes its place; a not-there never follows an arrived one | the sleepy-node harness |
| none begun: record gone, no parent or sender, the count cap, the wrong-hop cap, a flush's hand-on, a relay's refusal | one test each |
| a queued notice keeps its record (`record_place`) | `tests.rs`, a full record table |
| an install keeps the notices queued and held and the records' notice; a time away past the TTL begins none | `relay/reboot.rs`, `bark-proto/tests/put_back.rs` |
| a notice page: both kinds, torn, layout 1 refused; tables of layout 4 keep nothing | `bark-node/src/carry.rs`, `tables.rs` |
| sizes unchanged | `tables/mod.rs` `table_sizes` |

**The simulator**, before anything reaches `main` (step 6): the trial's worlds, the
district (`review-s4-small.toml`, 6 300 s, seeds 1-3) and 16 km² (`walkers-16km.toml`,
seed 1), at most 8 runs at once. The real code asks only
for texts, which the trial did not in its first runs, so the shares are compared with
its texts-only variants:

| figure | the note | within |
|---|---|---|
| delivered texts with an arrived notice at the sender's node | 0.86, 0.77 | ± 0.02 |
| arrived notices for texts not delivered | 0 | exactly |
| delay from arrival: median, 9 in 10 | 122 / 295 s, 129 / 393 s | ± 20 % |
| notices and their ACKs, of all airtime | about 1.65 % *(estimated)* | 1.4 to 1.9 % |
| delivered share and latency, against `main` | unchanged | the seeds' spread, 74 to 128 s for the 90th |
| district at 23 texts a day, 8 seeds: texts not delivered; senders told; median to it | 636; 184; 714 to 933 s by run | ± 10 %, ± 15 %, ± 20 % |
| not-there notices for delivered texts, the runs without nodes away | 107 of 961, 11 % | ± 3 points |
| messages dropped or refused for a full delivery queue | 0 | exactly |

The 28 km² city runs (`s4-capacity.toml`, ×1 and ×3) only once the district agrees,
for their cost, about 5 GB each. D315's runs of homes (`bark-sim/src/homes.rs`) are
repeated too: a mail item held for a sleepy person is now dropped at the age and comes
again in a later round, so the share of mail read may move a little; it is compared
with D315's figures, not assumed.

**The firmware's host tests**: `logic/notices.rs` (48 newest first; a pairing's across
its links; the guest's dropped with its link and never the next guest's; a record that
changes hands emptied; the mailbox's, the bench's and an unknown tag reach none);
`bark-link` (4 entries in 20 bytes, 48 in 244, empty); `logic/bench.rs` (`text` asks,
the `bench: notice` line); `uf2.py --stack` and `image.py size` on the release build.

**The app's tests**: `app_layer_test` (the vectors, bits 5-7 refused); `link_test`
(Notices, `msgId` with the ask); a new `notices_test.dart` (read at a link and by
notification; arrived marks every attempt and stays; not there on the newest attempt
gives "Not picked up", on an older one nothing); `messenger` and `given_back_test`
(Send again: the parts not arrived, the same `sent`, one attempt above the highest,
the address where it fits and `sentMine` unchanged, none past 7; the ask on texts
alone); the receiver's test (a repeat neither shown nor notified nor new to
`itemCame`); `contacts_test` (the migration; a card of another version not written
to); `message_file_test` (`bark.json` 7); `screens_test` and `l10n_test` (the marks,
the tooltips, the help, three languages).

**Boards and a phone** (step 6), with `forget` first and versions from 1
(`bark-fw/bench/`):

| case | from where | shows |
|---|---|---|
| a text between two pocket nodes through the house relays | each phone writes to the other; and the console's `text` on each pocket board | `bench: notice id=… kind=arrived` on the sender; the relays' `Forwarded`/`ReturnedToParent` lines for the notice ID; two checks in the thread, tooltip "Arrived at their node" |
| the receiver away more than 10 minutes | the receiving board in the closed metal jar (`bark-fw/README.md`) 12 minutes, the sender writes meanwhile | the holder's `Dropped { … QueueExpired }`, `kind=not-there` on the sender, "Not picked up" with Send again; after Send again, two checks and one text at the receiver |
| the sender back after more than 10 minutes out of reach | the sending board in the jar 12 minutes, then a text | either two checks or one; a `Dropped { … ReturnUnheard }` at the first relay where the burst's relay took it; never a false mark |
| the sender changed anchor | the sending board carried to another relay's reach after sending | the notice held at the old anchor; one check if it never hears the node beat |
| a Send again whose first copy arrived, shown once | `phone_steps`' **receive** step: a board sends Bench friend's text sealed at attempt 0, then at attempt 1 | one text on the phone, one notification |

### 6. Risks

1. **Where the code builds a message from another**, which must carry the ask, as the
   ID no longer checks it: `tables/delivery.rs:150` (`Queued::message` through
   `Message::new`), the return and the delivery built from a queued message, `reboot.rs`
   `held`/`put_back`, `bark-node/src/carry.rs`. A lost ask is silent: the message then
   asks for nothing. The tests above prove each.
2. **What assumes the delivery queue keeps stale messages**: `places`, `room_at`,
   `make_room` (`tables/delivery.rs:294-334`); the set-aside message's wake-up
   (`forward.rs:1913` `room_for`, `relay/delivery.rs:351` `feed_wakeup`), which now waits
   for an age drop; `arrive` (`forward.rs:1477`) and `wait_for` (`:1597`); the simulator's
   `QueueExpired` counting (`texts.rs:402`, `metrics.rs:758`). The timer loop asserts
   that a timer is not due after it ran (`relay.rs:928`): `expires_at` must skip the
   delivery under way, or it fires forever.
3. **The sleepy node's own message**: its record's parent at the first relay is the
   sleepy node, so its notice goes back only through a holder that hears its beat; a
   relay that took it after a burst drops it, measured as two fifths of the arrived
   notices lost. That is the rule, not a fault. `record_place` must protect the record a
   queued notice is routed by, or a busy relay evicts it and drops the notice.
4. **The inbox's set-aside rule**: a held return or notice counts as a place a
   message for a node may take, as a held return does today; a DATA is still taken only
   for a place beyond the one a set-aside message waits for (`forward.rs:1240-1246`).
5. **The kept page has no spare byte**: `CHECK` is byte 255 of 256, so the notice's
   marks take `AT`'s bits and the layout moves to bits 6-7.
6. **Counting notices as returns**: `Kind::Return` serves both; `relay.rs:809`,
   `Trace::ReturnedToParent` and the simulator's return figures must tell them apart.
7. **RAM and stack**: Notices take 2 160 B of static RAM, so the stack falls from
   45 432 B to about 43 270 B against its floor of 24 576 B (`core-interface.md`,
   Memory; `bark-fw/README.md`, "Tasks and the stack"); the core's tables keep their
   sizes if the ask and the kind fit `Message`'s and `Queued`'s padding, else
   `Outgoing` grows 8 B, 103 entries, 824 B. `notice::heard` holds a `Take` as
   `forward.rs:1024` `data` does, so the deepest step is unchanged.
8. **Image size**: 33 of the budget's 40 blocks (`docs/status.md`, 2026-12-16), a block
   15 808 B. The frame, `notice.rs` and the Notices value are estimated at 6 to 10 KB,
   one block; `image.py size` in CI fails past 40.
9. **The app**: version 3 alone means an app of this release writes to nobody on
   version 2 and reads nothing from them; with the migration, every bench phone must
   take this release before anyone texts. D315's `itemCame` counting and the 24 places
   depend on the receiver's repeat test returning false.

### 7. Pages to change when built

The list under "The pages people read" holds, with these added:

- `README.md`, "No delivery receipts": the bullet says the app shows two checks when
  their node has taken a text, and one check does not mean it is lost.
- `site/manual.html`, the bullet "Arrival is not promised" (with `sv/`, `uk/`).
- `site/manual.html`, the homes section: the sentence of "The owner on the cost".
- `DEVELOPING.md`, "Layout": "nothing the network has taken is dropped for its age" is
  no longer true of a message waiting for a sleepy node.
- `docs/status.md`: the row above, and the next one, a text to a node out of reach
  now dropped at 10 minutes with its sender told where it asked.
- `bark-app/README.md`, the phone steps' **send** step: "The network says nothing of
  arrival" becomes the arrived notice the script can read.
- `bark-fw/README.md`: the `text` row and the `bench: notice` line (step 3 above), the
  Notices characteristic among the phone link's values, the static RAM and stack
  figures once measured.
- `bark-cli/README.md`: the `notice` lines of `messages`.

### Gaps found in planning

- **A home's version.** "The payload", Forms: a home whose summary says another version
  "is not ... fetched from, until it says 3". Only a fetch brings a summary, so that
  wait never ends; and a version-3 fetch is dropped by a version-2 home, so no summary
  can say 2 anyway. Smallest correction: drop "nor fetched from" and the home's half of
  the rule, and `homeReads` with it.
- **`contacts.json`** is missing from the versions table (step 1, "Versions"): the card
  rule needs the stored contacts marked as reading 3, which raises it from 2 to 3.
- **`core-interface.md`** says the ask is "the lowest bit of `dst_pos`" given to
  `AppCommand::Send`, where the core's `Position` cannot hold it: it should say the
  command carries `dst_pos` as the wire bytes, ask included. (Moot since 2026-12-19: the
  ask is a field of its own.)


### Step 4: gaps found by the plan

Corrected in the specification on 2026-12-18:

| gap | done |
|---|---|
| a home whose summary says another version was not fetched from until it says 3, which no fetch could end | dropped: the app fetches whatever the last summary said and drops a summary it cannot read as any unreadable payload (phone-link "The payload", Forms) |
| `contacts.json` missing from the versions | 2 → 3 with the migration, in "Versions"; phone-link says what the app does with a card of another version. The line in the conversation: "Their app is too old to read your messages. You can write once they update." |
| `core-interface.md` gave the ask as a bit of a position type that cannot hold it | `AppCommand::Send` carries the destination position as the wire's 7 bytes, the ask in it; since 2026-12-19 a field `ask` of its own |
| pages to change when built | the list of step 4, "7. Pages to change when built", is the one list; "The pages people read" refers to it |

## Two formats made plainer, 2026-12-19

The owner approved two changes to D316 on 2026-12-19, both to formats not yet built. Step
1's rows, the versions and the code's plan above are amended in place.

| | how it was | how it is |
|---|---|---|
| the ask | the lowest bit of DATA's `dst_pos`, hashed into the message ID | bit 5 of DATA's first byte, `00ak kkkk`: `a` the ask; `kkkkk`, `aux`, 0 to 12 a message and the sender's channel, 13 to 31 a frame from node to node of that kind, with `a` 0, else rejected as a reserved kind is; 18 to 31 reserved. Every node that sends the message on writes the ask as it received it, beside its own channel; a node never sets or clears it |
| a position | the low five bits zero and ignored, but in DATA's `dst_pos` | the low five bits zero and ignored, everywhere |
| the message ID | a hash of `dst_pos ‖ dst_id ‖ payload`, the ask among those bytes | the same bytes, the ask not among them, as before D316 |
| where a node keeps the ask | in the message's bytes | beside each copy it may send: the send queue, the delivery queue, a kept page. A record needs none: every node that begins a notice holds the copy it hands over or drops. The kept page has no spare byte, so its form takes the two high bits of the count's three bytes, which the count, 21 bits at most, leaves free (moved there from `AT` on 2026-12-19, so that the layout keeps its four bits): a message, a message that asks, an arrived notice, a not-there notice |
| Send on the phone link | dst_pos(7) dst_id(6) payload, the ask in `dst_pos` | ask(1) dst_pos(7) dst_id(6) payload, 14 to 238 bytes, within link version 5 |
| a notice's own ID | the long ID with each of its six bytes XORed with the kind | the long ID with the kind XORed into the lowest byte of the 32-bit message ID; the top 16 bits unchanged |

**Why.** A field means one thing (`AGENTS.md`, "Design"): a position that is sometimes a
flag is not only a position, and every type that held one had to carry seven opaque
bytes so as not to lose the flag, with four places in the code that would have lost it
(the plan's former first risk). In the first byte the ask costs nothing either: every
node writes that byte afresh for its channel, and frames from node to node keep 13 to 17,
the piece's byte, 15, unchanged, and heartbeat bytes, the bench's among them, are not
DATA. The first byte's kinds shrink from 46 reserved to 14. A notice's ID needs only to
differ from its message's and from the other kind's in the 32 bits an ACK carries, as an
ACK carries only the ID, and a notice and a return of the same message may be owed an ACK
by the same neighbour at once; one byte does that, and it is the simplest form.

What follows: a node that holds a message keeps the ask it received with it. An honest
network never sends one message with both values, so nothing is said of a copy that
comes with the other. The byte counts stay: NOTICE 21, DATA 29 + payload, the payload at
most 224.

Changed on 2026-12-19: `docs/protocol.md` "Hand-over" (step 3), "Notices" (the ask; the
ID), "Packet formats" (the first byte, frames from node to node, Rejected, DATA's layout,
the message ID), "Positions on the wire"; `docs/phone-link.md` (Send, Notices);
`docs/core-interface.md` (`AppCommand::Send`, `held`); `docs/node.md` (the kept pages);
`docs/roadmap.md` D316.

## A notice gives its place, 2026-12-19

The owner cleared this change to D316 on 2026-12-19, after a review of the built code.

**What went wrong.** Nothing bounds a notice's wait for a parent that refuses it. A
notice waits in the regular room of the send queue, and refused it waits the told wait
and goes to its parent again, its only candidate, for as long as the parent refuses.
Two relays, each the other's parent for different messages, each with its regular room
full of notices for the other, refuse each other's notices for want of room, and every
message that has travelled no hop, which takes no hop place, finds no place at either.
Shown on the host (`relay/tests/notices.rs`, two relays with 39 notices each): in an hour
each refused the other 2 225 times, passed no notice, and refused fresh work throughout;
nothing ends it while both stand. It needs a room full of notices for one refusing
parent, which no run of the district has shown: there no node refused anything for a
full send queue in 6 300 s (seeds 1 to 3, below). Deliveries from the delivery queue
to a sleepy node would wait the same way, as each needs a place in the regular room.

| | how it was | how it is |
|---|---|---|
| a notice in the regular room | waits, by no age, while its parent refuses | waits while nothing else needs its place |
| a packet that finds the regular room full and no hop place it may take: a forward, a return, the application's own, a delivery, or a notice to pass on or begin | refused, or for a delivery waits | takes the place of the oldest notice waiting there, the first this node took or began, whose hand-over is not under way; the bucket is judged with that notice's frame gone; the notice is lost, nobody told |
| a return or a notice for a sleepy parent at a full delivery queue | a return dropped, no place; a notice refused or not begun | takes the place of the oldest notice held there for a sleepy parent, but the one under hand-over |
| a message for a node at a full delivery queue | takes the place of the oldest return or notice held for a sleepy parent | the same, but never the one under hand-over |
| an arrived notice where the not-there notice of its message waits | ends that one and takes its place | the same, first |
| the record of a notice given up | | its notice stays where it moved: no other notice of that kind goes from here |
| traced | | `DropReason::NoticeGavePlace`; a return given up is still `ReturnEvicted` |

So a node refuses a packet for want of room, or has no place to begin a notice, only when
no notice waits where it would go. "A node begins one only where it has the place a notice
it passes on would take" and "takes one only for a place" stay true and now hold unless
the room is full of packets that are not notices, or the bucket is short. A missing notice
says nothing, so the loss is allowed; it replaces any timer on the wait.

The delivery queue already let a message for a node take the place of a held return or
notice; the change makes that and the send queue's rule one: what is held for a sleepy
parent gives its place to what needs one, a notice to anything, a return only to a
message for a node.

**Built** in `relay/forward.rs` (`admit` lets a packet that finds no other place have the
oldest notice's, `give_notice_place` gives it up as the packet enters the room),
`relay/delivery.rs` and `tables/delivery.rs` (`give_place` for a return or a notice, never
the one under hand-over), `relay/notice.rs`. A delivery's feed now takes `emit`, to trace a
notice it displaces. Across an install, the queued notices come back in the order they
were queued, so the oldest stays the oldest.

**Measured** in the district (`review-s4-small.toml`, 6 300 s), before and after, per seed:

| seed | delivered | delivered texts whose sender was told arrived | notices given up for a place | refused for a full send queue |
|---|---|---|---|---|
| 1 | 2 633 (0.9526), the same | 1 521 of 1 764 (0.862), the same | 0 | 0 before, 0 after |
| 2 | 2 637 (0.9537), the same | 1 476 of 1 723 (0.857), the same | 0 | 0, 0 |
| 3 | 2 579 (0.9489), the same | 1 392 of 1 659 (0.839), the same | 0 | 0, 0 |

The summaries and the message tables are the same byte for byte: no regular room and no
delivery queue in the district filled, so the rule never acted. What it changes is the
case above, which the district does not reach; it costs nothing where rooms do not fill.

## The words, 2026-12-19

The owner named the two outcomes of a sent text that wait for the person, alike in form
and different in name: the search found no way, "No path found" ("Ingen väg hittades",
«Шляху не знайдено»), and a not-there notice came, "Recipient not found" ("Mottagaren
hittades inte", «Одержувача не знайдено»). Each has the line under the text, Send again
(and Cancel where the text can still be dropped), help on a tap, and a notice outside
its thread: "Your text to Ann found no path." and "Your text did not find Ann." The help
does not say "ten minutes": a not-there notice may also come at once, for want of a
place. Reactions, cards and homes that find no way say "found no path". Once a text has
been sent the most times (attempt 7), the line "Sent as many times as it can be" stands
in place of Send again, and the help does not offer it. The strings, their keys
(`sentNoPath`, `sentNotFound` and their help, `sendTextNoPath`, `sendTextNotFound`,
`sentAgainNoMore`), the tests, the manual in three languages, `bark-app/README.md`,
`docs/status.md` and `docs/phone-link.md` changed with them.

## The words and the promise, 2026-12-19

A read of the specification for coherence found these, mended the same day.

**Names.** The DATA bit that asks for notices is the **notify bit**, `n` in the first
byte `00nk kkkk`, `Data::notify`, `AppCommand::Send::notify`, the link's Send `notify(1)`;
"ask" names only the neighbour-status question. The notice's field is `channel`, the
sender's home channel, so "home" names only a person's home node. The protocol calls the
second outcome "not there" and the app "Recipient not found"; "not picked up" stays only
in this note's history. No byte on the air or the link changed, and the shared test
vectors are the same.

**The delivery queue's promise.** A packet taken into the regular room holds its place
until its ACK has gone (the step before). The delivery queue had the same gap: a relay
that answered taken to a message for a sleepy node, or to a notice it would hold for a
sleepy parent, held no place meanwhile, and a notice taken in between, which may give a
place, took it; the message whose take was answered was then dropped for a full queue
(two tests in `bark-proto/src/node/relay/tests/notices.rs` failed so). The take now names
the room it holds, `Promised::Regular` or `Promised::Delivery`, the delivery queue counts
a promised place as taken (`Claims`), and once the ACK has gone a held notice gives its
place for the promise, as in the regular room.

**What the specification left unsaid.** A notice counts as a DATA in the neighbour table,
the heard table, demotion and the ACK, its `channel` for `aux`, and its ACK goes on that
channel; it does not set the record's last packet nor lengthen a sleepy node's listen
after a reboot. A queued notice is put back after an install's reboot by its message's
kept record, so with the tables erased it is lost. The records' size, 649, counts no
notices; a notice that finds its record replaced ends there: in the simulator, no time in
a district run and 1 and 3 times in two runs of 16 km² (`target/claude/notice-sims`),
beside some 7 800 arrived notices a run lost to a parent that did not answer or was not
heard beating. The figures that stood in the specification's Delivery queue, Notices and
Capacity, and the build's RAM in the phone link, are those of this note and roadmap D316;
the RAM moved to `docs/node.md`, Implementation notes.
