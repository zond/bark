# Telling the sender a text arrived, 2026-12-19

**An approved change, roadmap D316.** The owner agreed parts of the proposal below in
conversation on 2026-12-18, each marked *agreed*, chose the frame on 2026-12-19, and
approved it on 2026-12-19: "Yes, continue with the confirmation message through the
protocol steps please." Nothing under "Measured and not taken" or "Not proposed" is part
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

**The frame**, *chosen by the owner* on 2026-12-19: a frame from node to node, 21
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

**What a sent text shows.** *Agreed* on 2026-12-19: a quiet mark when the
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
district, 4 km², 762 relays, 2 857 people, three seeds; and the ordinary day, 16 km²,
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
district, and one in four or five on the ordinary day, is never confirmed. So the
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

The last row is estimated two ways: the 8-byte frame's airtime fell from 2.84 to 2.16 %
when only texts were confirmed, which applied to 2.20 % gives 1.67 %; and the 14-byte
frame's 1.48 %, its frames made 21 bytes, gives 1.64 %. So the frame's size hardly
matters, a fifth of a percent of all airtime, and the 21-byte frame, the DATA header's
own form, needs nothing new in the record. The owner chose it.

## Not proposed

- **A line under a text not yet confirmed, "Not confirmed yet · Send again", 10 minutes
  after the check.** Taken out by the owner on 2026-12-19, for the resends it invites.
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

1. The change as a list (below, "Step 1"). *Done 2026-12-19.*
2. The specification changed to read as if written with the change (below, "Step 2").
   *Done 2026-12-19.*
3. Agents review the specification's change, each set to break it, apart from each
   other; their findings weighed and corrected, and reviewed again after a large
   correction.
4. The code the change reaches read, and its change planned: the frame and the bit in
   `bark-proto/src/wire.rs` and `ids.rs`, which today decode `dst_pos` to a position and
   hash it encoded again, so that the bit would be lost; the record's flag in
   `tables/records.rs`; the beginning at the arrived hand-over and at a delivery, and the
   way back, in `node/relay/forward.rs` and `delivery.rs`; what the install keeps in
   `bark-node` (`tables.rs`, `carry.rs`); the event and Arrived in `bark-fw` and
   `bark-link`; the attempt in `bark-app-layer/src/plain.rs`; the app's marks, Send
   again and the receiver's test in `bark-app/lib`; the simulator on the real code. The
   trial on branch `e2e-ack` (`bark-proto/src/node/relay/confirm.rs`, its `node`
   variant) shows the shape, but is not the model: its stand-in for texts only, reading
   the payload's format byte, gives way to the bit.
5. Agents build, each in its own checkout; their work reviewed, then reviewed
   adversarially by others, before it lands.
6. The simulations run before anything reaches `main`; then the boards and a phone: a
   text between two pocket nodes through the house relays, the confirmation reaching
   each sender's node and its phone; a sender back after more than 10 minutes out of
   reach; a sender who has changed anchor; a Send again whose first copy did arrive,
   shown once.

### Step 1: the change

The proposal above, made exact. Points it left open are settled in the simplest honest
way and marked *settled here, for review*, each with the alternative.

**On the air** (spec "Packet formats", "Positions on the wire", "Message records",
"Confirmation of arrival"):

| | today | will be |
|---|---|---|
| a frame kind | 13, 14 and 18 to 63 reserved | 13, the **confirmation**: first(1) format(1) dst_hop(6) src_hop(6) home(1) id(6), 21 bytes, 19.52 ms at the shortest preamble, 253.76 ms at the long; `home` the sender's home channel, where the ACK goes, 0 to 12, else rejected; `id` the confirmed message's long ID. 14 and 18 to 63 reserved |
| DATA `dst_pos` | low five bits zero, ignored by a reader | its lowest bit, the **ask**, set by the origin's application asks for a confirmation; never changed on the way; the other four zero, ignored. Everything that reads `dst_pos` as a position ignores the ask. The bit in a spare bit of `dst_pos`, not a header byte: chosen in the proposal, no fault found; *settled here, for review* |
| the message ID and the long ID | hashes of `dst_pos ‖ dst_id ‖ payload` | the same, over `dst_pos` as the DATA carries it, the ask included: an app that sets it computes the ID the nodes do. (The code hashes the position encoded again, so it must keep the bit; step 4) |
| the long ID | kept in a node's tables, never sent | sent in a confirmation, and nowhere else |
| the format | 1; a node speaks format 1 alone; the bench build's test byte 0x22 | 2: a new frame kind and a meaning for a bit of DATA. A node speaks format 2 alone, byte 2; the bench build's test byte 0x23, formats 3 and 2. Nothing has to follow an older node: no release has gone out (`AGENTS.md`, "Versions") |
| the record | arrived among its fields | gains **confirmed**: a confirmation of the message began here, went on from here or ended here; a node sends at most one for a message. A bit of the record's flags byte, which an install's reboot keeps. A node that begins or takes a confirmation also marks its record **arrived**, which is then true; so a later copy of the message is answered as one that has arrived (spec "Receiving DATA", case 1) and ends there, and at the origin a copy coming back is no longer given back no way. A copy the node holds goes on. *Settled here, for review*; the alternative leaves arrived alone and lets later copies search on |
| the ACK of a confirmation | | an ordinary ACK, taking, refusing or seen never; it carries the 32-bit part of the confirmation's own ID, the **complement** of the message's long ID, every bit flipped. Why: the confirmation is known in the node's tables, the send queue, the delivery queue, the reply it owes and the hand-over it matches, apart from its message, which may be in them too (a split copy, a late ACK of a return). Why the complement: any fixed non-zero mask does, and the complement needs no constant chosen. It never equals its own message's ID; it equals another message's as rarely as two messages' IDs equal each other, 2⁻³² for the 32 bits an ACK carries, and an ACK is matched only against the outstanding hand-over with both node IDs. *Settled here, for review*; the trial's mask was an arbitrary constant |

**Who begins** (spec "Confirmation of arrival"):

| case | will be |
|---|---|
| a DATA without the ask | nothing, anywhere |
| the node the message is addressed to (`dst_id`) takes a hand-over of it, forward or return, by an ACK that takes it (wait 0, not seen) | the node that handed it over begins, once that ACK has come: the moment its record is marked arrived today ("Message records") |
| an owner's or holder's delivery to the addressed node, a sleepy node: in its window, with the long preamble, in the flush, or to a node heard as a relay | the holder begins when the node's ACK takes the delivery. A holder whose record of the message is gone by then (the delivery queue outlives it) begins nothing: no parent is known. *Settled here, for review*; the alternative keeps the parent in the delivery queue's entry, 7 bytes more each |
| the beginning node is the origin: it handed its application's own message straight to the addressed node, or delivered it to a sleepy node it holds for | the confirmation ends where it begins: the origin's application is told, no frame sent |
| the origin's application sends to the node itself: delivered there without the search, or placed in its inbox from where it was set aside | the node's own inbox taking it is the arrival: the application is told as the message takes its place there. *Settled here, for review* |
| the addressed node refuses: a full inbox, an application that takes no messages (D307), no budget | nothing begins: a refusal takes nothing. The addressed node's ACK that takes a message for its own inbox is given only with a place there beyond any set-aside message's ("Receiving DATA", Something to deliver), so a take is never followed by a drop at that node |
| the addressed node answers seen | nothing begins: seen takes nothing |
| the message arrives twice, by two paths | each node that hands it to the addressed node begins one, true each; where the two meet, at a record already confirmed, the second is taken and goes no further. *Settled here, for review*; nothing on the air can stop the second sooner |
| a node that hands it on after its flush, as a forward with no parent ("Sleepy nodes", Turning sleepy) | a confirmation reaching it ends there: its record has no parent |
| the node's own messages | a node sends none of its own: the ask is set only by its application (a phone through Send, never the mailbox), and the core never sets or clears it |
| the app | sets the ask for every text and text part a person writes to a contact (forms 0 and 1 holding a text or text part record); not for a fetch or a mailbox's reply, a reaction, a card or a home |

**On the way back** (spec "Confirmation of arrival", "Return to parent", "Send queue"):

| | will be |
|---|---|
| where it goes | to the record's parent and to no other neighbour, on the channel a return takes there ("Return to parent"); the long preamble where a DATA to that node takes it ("Duty-cycled receive and the long preamble") |
| a sleepy parent | held in the delivery queue as a return for a sleepy parent is, with all of that rule: in the parent's window, one attempt, the long preamble only in a flush, a free place only, given up to a message for a node, dropped at a relay that does not hear the parent beat or holds no mail. Stated by reference |
| a hand-over unanswered | routed again to the parent alone, as a return is; dropped once the failure leaves the parent demoted or out of the table |
| refused | the parent is banned for the told wait, as for any refusal; the confirmation waits for that ban and goes again to the parent with fresh attempts. *Settled here, for review*; the trial told one ban and refused nothing else |
| the node it is addressed to | acts on a confirmation whose `dst_hop` is its own, after the ACK has gone out (spec "The ACK"); of any other it notes what it notes of a DATA, `home` as its `aux` ("Packet sender") |
| no record, or a record already confirmed | taken, and goes no further. A record-less node ending it is the honest limit: nobody is told. *Settled here, for review*; the alternative, silence, would fail the hand-over three times and demote a working link |
| admission at a node that would send it on | a place in the regular room and the bucket for the reply reserve, its frame, its ACK and everything queued, as any packet to send on ("Send queue"); never a hop place, and not the gate, as its one way is its parent; else refused for want of room ("Bans"). Admission is decided as a DATA's is, also at a sleepy node in its window |
| the node that begins one | queues it only if the regular room has a place; otherwise begins nothing, nobody told. It is the node's own work, so nothing is refused |
| in the send queue | a packet as any: chosen in the order of "Choosing what to send", counted at the gate as a frame queued for its parent; a node closing for a reboot sends none |
| a sleepy node in its window | a confirmation it takes keeps it listening a hand-over more, as a DATA it takes does ("Delivery", the window) |
| at the origin | it marks its record confirmed and tells its application the message's long ID and the tag its record keeps. The origin is the end: a sleepy origin through its anchor is the case "a sleepy parent" above |
| a reboot into a new image | keeps the records' confirmed bit with the records, and the confirmations the node holds, queued or held for a sleepy parent, each with its parent, as it keeps what else it holds; any other reset loses them, unannounced: the text stays "sent". *Settled here, for review*; the proposal kept only those held for a sleepy parent |

**The phone link** (spec "The service", "Sending", "Public nodes", "Versions"):

| | today | will be |
|---|---|---|
| Arrived | none | `28bc0012-…`, read, notify: the IDs, 4 bytes each, of the phone's messages last confirmed, newest first, at most 5; empty when none. 5 is the most a notification holds within the default MTU's 20 bytes, so one value is one notification |
| whose | | the phone's own, by the tag the record kept, as Given back's: a pairing's until its record changes hands; a guest's while its link lasts, and a confirmation after the link has ended is told to no one |
| kept | | for each pairing in RAM across its links; a reboot keeps it as it keeps Given back, any other empties it. A phone away while more than five come misses the older, which stay "sent" |
| on a public node | Given back takes any link | Arrived too, read and subscribed |
| the app | | reads Arrived at every link, as it reads Given back, and marks each of its messages whose ID is there; a value read twice changes nothing |
| the link version, `oldest` | 4, 4 | 5, 5: a characteristic added to the table |

**The payload** (spec "The payload"):

| | today | will be |
|---|---|---|
| version | 2, the only one | 3: bits 2 to 4 of the plaintext header's flags are the **attempt**, 0 to 7. The app writes 3 to a contact whose card says 3 or more and 2 otherwise, as the card rule asks; it reads both, a version 2 payload as attempt 0. A version 2 reader drops a payload with those bits set (`bark-app-layer/src/plain.rs`, flags), which is why the version must rise. *Settled here, for review*: writing 3 alone would leave every stored contact, whose card says 2, unwritable until they send a new card |
| Send again, after no way | a new text, new `sent`, a receiver that had the first shows both | the same parts again, each with its `sent`, its number and count and its words, the attempt one higher, to where a new text would go now; so the payload and the message ID differ, and the relays that searched do not answer it from their records |
| a part that no longer fits | | sealed as any message is now, its header's address by the usual rule; a part that would no longer fit with the address goes without it, and the next message carries it. A part that would not fit even so (an introduction whose card grew), or a contact whose card says version 2, makes Send again send a new text as today, attempt 0, new `sent`. *Settled here, for review* |
| Send again's limit | none | offered while the attempt is below 7; at 7 only Cancel is offered |
| `sent` | on each phone later than any it sent before | the same, but that a text sent again keeps its parts' |
| the receiver | drops a payload it has taken already, by its 8-byte hash | also takes a text or part whose sender, `sent` and record (type, part number and count, words) equal one it has as the same: not shown or notified again, whatever the attempt; the first copy to come is the one shown, so a resend that comes before the first stands for it. *Settled here, for review* |
| a reaction | names the text by its first part's `sent` | the same, which stays: a reaction to either copy lands on the one text. Send again is for texts; a reaction is never sent again by it |
| the home | keeps what reaches it | the same: two attempts that reach it are two items, shown once |
| unique payloads | `sent`, an introduction's key, a reply's round and place | and the attempt |

**The app** (`bark-app`, spec "Sending", Arrived):

| | today | will be |
|---|---|---|
| a text's marks | a check: sent into the network | the check, then two checks, `Icons.done_all`, in the line's colour, once Arrived has named it: tooltip and label "Arrived at their node", or "Arrived at their home" for the attempt that arrived going to a home |
| the check's help | "The node has it and passes it on. The network does not say whether it arrives: if their node is off or has moved, it may never. It comes back if no way there is found." | "The node has it and passes it on. Two checks show it reached their node; that news is sometimes lost, so one check does not mean it is lost. It comes back if no way there is found." |
| arrived: help | | "Their node has it; their phone gets it when it links." For a home: "Their home has it; their phone gets it when it fetches mail." |
| a text in parts | "2 of 3 sent" | two checks once every part has arrived, by any attempt; "2 of 3 arrived" in words while only some have |
| a confirmation of any attempt | | marks the part arrived: the IDs a resend replaced are kept, as today. Attempt 0 confirmed after attempt 1 went: arrived; attempt 1 goes on and is shown once |
| a confirmation after no way | | marks it arrived, and Send again and the notice go, as it got there |
| no confirmation | | the text stays "sent", as today; the app never says "lost" |
| `bark.json` | 6 | 7: a text's attempt and its arrival |

**Sizes.** The record's flag fits its flags byte; a confirmation fits a send queue's or
delivery queue's entry as a return does; the core's memory does not grow. The firmware
keeps Arrived for its 9 links, 20 bytes each, 180 bytes of RAM.

### Step 2: the specification

- `docs/protocol.md`: "Duty-cycled receive and the long preamble" (a confirmation to a
  sleepy node); "Addresses" (the network tells of arrival where asked); "Message
  records" (confirmed; arrived); "Receiving DATA" (case 1 with a confirmation; the
  origin's own delivery); "Delivery" (the window); a new section "Confirmation of
  arrival", after "Sleepy nodes": who begins, the way back, admission, the end, what
  the mark means and what it costs; "Capacity and sizing" (the confirmations' load);
  "Updates over the mesh", the install (what it keeps); "What the protocol omits" (what
  a listener learns); "Packet formats" (format 2, kind 13, the frame, the long ID sent,
  the ID over `dst_pos` as carried); "Positions on the wire" (the ask).
- `docs/phone-link.md`: "The service" (Arrived), "Sending" (Arrived; Send again),
  "Versions" (5), "Public nodes", "The payload" (version 3, the attempt, the
  receiver's test, unique payloads).
- `docs/core-interface.md`: `AppEvent::Arrived`; the ask in `AppCommand::Send`; the
  give-back's no-way paragraph; §5's row.
- `docs/node.md`: what an install keeps, layout 5.
- `docs/roadmap.md`: D316; D10 and D126 marked superseded in part.

### Versions

Each rises in the commit that builds what it changes (`AGENTS.md`, "Versions"). The
builders bump them; the specification states the new numbers.

| | today | will be | why | where in the code |
|---|---|---|---|---|
| the air's format | 1 | 2 | a new frame kind, and a meaning for a bit of DATA's `dst_pos` | `bark-proto/src/wire.rs` `FORMAT`; the bench build's test byte |
| the link version, and each side's `oldest` | 4, 4 | 5, 5 | a characteristic added to the table | `bark-link/src/lib.rs` `VERSION`, `OLDEST`; the app's |
| the layout of what an install keeps | 4 | 5 | the record's flags byte gains a bit; confirmations held or queued are kept; each pairing's Arrived is kept | `bark-node/src/tables.rs` `VERSION`; `carry.rs` `LAYOUT`, 1 to 2, if a confirmation takes a page of its own |
| the payload's version | 2 | 3 | the attempt in the plaintext header's flags | `bark-app-layer/src/lib.rs` `VERSION`, which cards and summaries tell |
| the app's `bark.json` | 6 | 7 | a text's attempt and its arrival | `bark-app/lib/message_file.dart` `version` |
| the store's pages | 3 | 3 | nothing stored in them changes | |
| the image version, the app's build | | rise with the release | | |

### The pages people read, once the app is built

They say what is built, so they change with the app, not now. The sentences that
change, and their new wording:

`site/manual.html`, "Writing and reading messages":

- The list of marks gains, after "a check: sent into the network.": "two checks: it
  reached their node, or their home."
- "The check does not mean it has arrived: a message can still be lost on the way. The
  network sends no news of arrival; you know it came only when the person answers or
  reacts to it." becomes "Two checks come when the network tells your node the message
  reached theirs, often a few minutes later. That news is sometimes lost, so a message
  with one check has most often arrived too."
- "tap **Send again** to send it once more, as a new message, or **Cancel** to remove
  it." becomes "tap **Send again** to send it once more, or **Cancel** to remove it. If
  the first did arrive, they see it once."
- "What the messages mean", the row for "Found no way there": "Tap **Send again**
  later" stays.
- The same in `site/sv/manual.html` and `site/uk/manual.html`, by hand.

`bark-app/README.md`, "Screens", a thread:

- "a check, sent into the network, whose tooltip says the network does not say when it
  arrives, as it sends no such news; it only gives back what it cannot send (spec
  "Addresses")." becomes "a check, sent into the network; two checks, arrived at their
  node or their home, once Arrived names it (spec "Phone link", Sending, Arrived). A
  text without them has most often arrived too."
- "Send again sends the whole text as a new one, with new `sent` and so new IDs, as the
  relays that searched keep their record of the first; a receiver that did get the first
  shows both." becomes "Send again sends the same parts with the same `sent`, the attempt
  one higher, so new IDs, as the relays that searched keep their record of the first; a
  receiver that did get the first shows it once (spec "The payload"). It is offered seven
  times."
- The strings `sentTaken`, `sentTakenHelp`, `sentNoWayHelp` ("Send again tries once
  more, as a new message" becomes "Send again tries once more; if the first arrived,
  they see it once"), and new `sentArrived`, `sentArrivedHome`, `sentArrivedHelp`,
  `sentArrivedHomeHelp`, `sentPartsArrived`, with the Swedish and Ukrainian.

`docs/status.md`: the row "A protocol question; the hops are acknowledged and nothing
end to end." becomes "A protocol question; the sender's node hears of arrival only
where a confirmation gets back (D316)."
