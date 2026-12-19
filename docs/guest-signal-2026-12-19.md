# A guest's phone is told of its mail, and of its texts

**Status:** design note for roadmap D318, 2026-12-19. The rules are in
`docs/phone-link.md` ("Public nodes", The guests' bits; "Sending",
Notices). This note holds the list of the change, the measurements, what
was set aside and the plan.

## What goes wrong

A phone that uses a public node as a guest links to it for 30 s at a
time. Between links nothing tells it that mail came: it links again by
the clock, at least every ten minutes (roadmap D315), so a text waits up
to ten minutes at a node the phone can hear. And a guest learns what
became of a text it sent only while still linked: an arrived notice
comes back after a median of about two minutes, so a guest's texts
almost never get their mark, and a no way that comes after the link is
told to no one.

## The change

| | how it is | how it will be |
|---|---|---|
| a public node's advertisement | flags and the public node's UUID; the name in the scan response | the same |
| a second advertisement | none | while a guest's bit is up: Service Data under the public node's UUID, 8 bytes, 64 bits; not connectable, the same interval and address |
| a bit | none | one for each recipient tag modulo 64; up for 60 s after the ring takes an item with that tag, or the guests' list an entry for a message a guest of that bit sent |
| the tag that names a guest's message at the node | drawn for each link, from 3 to 255 as a pairing's | 192 and the guest's bit; a pairing's from 3 to 191 |
| what an install keeps | pairings' tags and each kept message's, Given back with why 2 | a layout of its own version: a tag or a why of the older layout is not read |
| the guest's phone | links by the clock | also has the phone report the second advertisement with its own bit set, and then links, unless it began a link within the last 30 s |
| no way | Given back, why 2: the last one only, for a paired phone across its links, for a guest on its link | an entry of Notices, kind 0 |
| Given back | busy, no neighbour, no way | busy, no neighbour |
| a paired phone's Notices | arrived, not there | arrived, not there, no way |
| a guest's Notices | a list for its link, dropped with it | one list for all guests, kept in RAM; any link that is no paired phone's reads it whole |
| versions | phone link 5 | phone link 5, which no release has carried yet |

Nothing changes on the radio.

## Why this form

**The bits ride in a second advertisement.** The first holds 21 of its
31 bytes: flags (3) and the list of one 128-bit UUID (18). Service Data
under a 128-bit UUID takes 18 bytes before its first bit, so the bits do
not fit beside the list. In place of the list they would hide a public
node from every scanner that filters on the list: the app's own scan,
which with the screen off must be one the phone's Bluetooth chip
filters; the laptop client; a phone that can scan in the background only
by listed UUIDs. Manufacturer Specific Data would fit in 10 bytes with
48 bits but needs a company identifier, which the project has none of.
The second advertisement is sent only while a bit is up, so a node
nothing comes for sends what it sent before.

**One bit for each tag modulo 64, and the phone matches its own.** With
one signal for all, every guest of a node woke for every item, and a
node serves one guest's link at a time: with ten guests the recipient
usually lost the race and read its mail at the ten-minute link. A phone
asks for reports of the Service Data under a mask of its one bit, which
its Bluetooth chip matches, and sleeps through the other bits (below).

**A bit comes down only by its time.** Lowering it when the guest has
read needs the node to know that the reader is the one the item was
for. It cannot: two tags share a bit, two guests may hold one tag, and a
paired person's tag falls on a bit too. A wrong lowering loses the
signal for the other; the time costs the reader at most one more link
that finds nothing, 30 s on.

**What became of a message is told in one place.** Busy and no neighbour
say that a message did not leave and may go again as it is; the app acts
on them by itself, at once. No way, like the two notices, says what
became of a message that left, and comes seconds to minutes later, often
with the phone gone. Told with the notices it is kept as they are, 48
for each phone, where Given back kept the last one only.

**The guests have one list.** A guest's link has a tag of its own for the
30 s it lasts, and the node keeps nothing of a guest. What became of a
guest's message goes into one list for all guests, which any guest's
link reads whole: a phone knows its own messages by their IDs, 32 bits,
and ignores the rest. The tag the node's record keeps for a guest's
message, drawn before for each link, is now one of 64 that says the
guest's bit, so that what comes back for the message raises that bit
with nothing remembered of the guest. A guest sees the IDs of other guests' messages and
what became of them, which the radio carries in the clear already.

## Set aside

- **A busy or no neighbour that comes after a guest's link ended** is
  told to no one, as before: the message did not leave and its text stays
  shown as sent. Both come within seconds of the Send, while the guest is
  most often still linked.
- **A no way kept across an install's reboot.** Given back was; Notices
  is not. The text stays shown as sent.

## Measured

One phone, a Pixel, its screen off, a board 0.5 m away. "On the cable"
is with the phone on USB, where it does not sleep deeply.

| | |
|---|---|
| one signal for all (a second UUID in the list), on the cable | 48 of 48 signals of 30 s reported, median about 4 s, longest 11.4 s |
| the same with real mail, on the cable | 10 of 10 texts read by the signal, 8 to 26 s from send to read |
| the same off the cable, the phone asleep 95 minutes | 12 of 12 texts read: 10 by the signal in 14 to 43 s, 1 by the ten-minute link, 1 by a link made for another reason |
| the bits, in place of the UUID list, on the cable, 30 s | own bit: 22 of 26 reported, median 5.2 s, longest 12.3 s, the four misses in two pairs; other bits only: 0 of 24 reported |
| the bits in a second advertisement, 60 s, on the cable | the laptop's scan finds the node as before while a bit is up; own bit: 12 of 12 reported, median 5.3 s, longest 12.5 s, about 16 reports in the 60 s; other bits only: 0 of 18 reported |
| the same off the cable, the phone asleep 68 minutes | own bit: 22 of 22 reported, median 8.5 s, longest 47.5 s, 1 to 14 reports in the 60 s; other bits only: 0 of 18 reported |

The misses in pairs say that the phone at times hears nothing for more
than 30 s, and the longest wait off the cable was 47.5 s, so the bit
stays up 60 s. Not measured: other phones, and whether their
Bluetooth chips match Service Data under a mask themselves; whether a
phone slows a scan that has run long; the battery's cost; that
Android's filter on the node's address works for the node's random
static address, without which the app compares the address itself.

The controller takes a second advertising set with its support for
extended advertising, which the first does not need: 24 536 bytes of
controller memory in the trial build.

## Plan

1. This list and the specification (done, 2026-12-19).
2. Review of the specification, set to break it.
3. The run off the cable with 60 s; 60 s stays if the phone reports its
   own bit in 19 of 20 or more, else the time is measured again longer
   (done: 22 of 22).
   Builds of link version 5 before and after this change do not serve
   each other and do not say so: boards and phones on the bench change
   together.
4. Build: the firmware (the bits, the second advertisement, the lists),
   `bark-link` (Given back, Notices), the app (the watch, no way from
   Notices, a guest's marks), the laptop client. Review. Then a board and
   a phone: mail read by the signal with the phone asleep; a guest's text
   marked arrived, "Recipient not found" and "No path found".
