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

**What a sent text shows.** *Agreed*: "Arrived" when the app knows; otherwise the text
stays "sent"; it never says "lost". After 10 minutes without a confirmation, a line
under the text offers Send again, *agreed*. The copy proposed:

| | today | proposed |
|---|---|---|
| the check's tooltip | sent into the network; the network does not say when it arrives | "Sent" |
| a new mark after it, two checks | none | "Arrived at their node" or "Arrived at their home", by where it went |
| the line under a text 10 minutes after the check, not yet arrived | none | "Not confirmed yet · Send again", Send again a button |
| the sheet's words for that state | none | "Not confirmed yet. Most often it got there and the news was lost on the way back. Send again sends it once more; they see it once." |
| the sheet's words for Arrived at a home | none | "Arrived at their home. They get it when their phone fetches mail." |

A text in parts is arrived when every part is. The line is a line, not a long press:
the long press of a sent text selects its words.

**Where the 10 minutes come from.** The measured delay from arrival to confirmation
(below): half within about 2 minutes, nine in ten within 5 to 6.5. By interpolating
between the measured 90th and 99th percentiles, about 94 % and 93 % of the
confirmations that come at all come within 10 minutes of the arrival *(estimated)*.
The app counts from the check, which adds the text's own way there: a median of
1.6 s and 7 s, nine in ten within 100 s and 180 s. It is also the delivery TTL. It is
a choice, not a derivation.

**Send again without a double.** *Agreed.* A resend keeps the text's `sent` and its
words and raises an attempt number inside the encrypted payload, so the network sees a
new message, and the receiving app shows the text once.

| | today | proposed |
|---|---|---|
| the plaintext header's flags | bits 0 and 1 used, the others zero | bits 2 to 4: the attempt, 0 the first; no byte added |
| Send again, after no way | a new text, new `sent`; a receiver that had the first shows both | the same `sent` and words, the attempt raised; so also from the new line |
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

**What the person sees.** About one delivered text in seven in the district, and one in
four or five on the ordinary day, is never confirmed. So "not confirmed" most often
means "arrived, and the news was lost". With the line at 10 minutes *(estimated, from
the percentiles above)*:

| | district | 16 km² |
|---|---|---|
| delivered texts confirmed within 10 minutes | about 0.81 | about 0.71 |
| delivered texts that show "Not confirmed yet" | about 19 % | about 29 % |
| of all the lines shown, for texts that had arrived | about 92 % | about 90 % |

A needless Send again costs one text on the air, and the receiver shows it once.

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
| the proposal, texts only | as the proposal | about 1.6 to 1.7 % *(estimated)* | |

The last row is estimated two ways: the 8-byte frame's airtime fell from 2.84 to 2.16 %
when only texts were confirmed, which applied to 2.20 % gives 1.67 %; and the 14-byte
frame's 1.48 %, its frames made 21 bytes, gives 1.64 %. So the frame's size hardly
matters, a fifth of a percent of all airtime, and the 21-byte frame, the DATA header's
own form, needs nothing new in the record. The owner chose it.

## Not proposed

- **A "read" receipt from the phone.** It is a full message each time, and it tells
  senders when a person looks at their phone. *Agreed* not to.

## What it gives away

Nothing the network did not know: the confirmation names a message every node on its
way already has a record of, and goes where the message came from. Someone listening
learns that a text arrived, which they could guess from its hand-overs.

## What the simulator does not show

- The phone link and the app: how often a phone is away while more than five
  confirmations come, and how people act on the line.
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

1. Take it through "Changing the protocol", as above?
2. The bit in a spare bit of `dst_pos`, rather than a new header byte?
3. The phone told by a new characteristic, Arrived, of the last five confirmed?
4. The line after 10 minutes from the check?
5. The copy as proposed: "Sent", "Arrived at their node" or "…home", "Not confirmed
   yet · Send again", and the two sheets' words?
6. Confirm texts only, leaving reactions, cards and homes out?
7. Send again at most 7 times, the attempt in three bits?
