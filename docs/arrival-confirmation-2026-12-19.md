# Telling the sender a text arrived, 2026-12-19

**A proposal. Nothing here is built, and the specification is unchanged.** The owner
agreed parts of it in conversation on 2026-12-18 and chose the frame on 2026-12-19;
each such part is marked *agreed*. What is still open is under "To decide". Terms are
the specification's (`docs/protocol.md`, "Message records", "Return to parent";
`docs/phone-link.md`, "Sending", "The payload").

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

## If approved

By `AGENTS.md`, "Changing the protocol": the list above becomes the plan; the
specification ("Packet formats", "Positions on the wire", "Message records", "Return to
parent", "Delivery queue", "Capacity and sizing"; the phone link's "The service",
"Sending", "The payload", "Versions") is changed and reviewed by helpers set to break
it; then the core and the simulator, then the app and the manual, then the boards and
a phone.

## To decide

1. The bit in a spare bit of `dst_pos`, rather than a new header byte? Recommended: it
   costs nothing and is part of the message's ID. No fault found in it: a reader
   already ignores the five bits, and the app computes IDs over the bytes it wrote.
2. The long ID on the air in the clear, as above?
3. The mark: two checks, "Arrived at their node" or "…home", and the help lines as
   proposed?
4. The phone told by a new characteristic, Arrived, of the last five confirmed?
5. Take it through "Changing the protocol"?
