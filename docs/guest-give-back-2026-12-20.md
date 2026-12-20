# A guest's message given back after its link ended (2026-12-20)

Cleared by the user 2026-12-20: "If you are happy with the proposal,
feel free to just do it".

## What goes wrong

A node gives a phone's message back, busy or for no neighbour, when it
did not leave and may go again. For a paired phone the node keeps that
with the phone's record, and the phone reads it when it next links. For
a guest it was kept only with the guest's link: given back after the
link ended, the message was told to no one, and its app went on showing
it as sent, which is false (`guest-signal-2026-12-19.md`, Set aside).

A guest's link lasts 30 s. A message is given back for no neighbour
when the node's last way on ends, up to 390 s after it took the message,
the life of a neighbour's entry (spec "Neighbour table");
and after a reboot into a new image a message kept is given back from
the boot on. On a board, 2026-12-20: a guest's text taken 2.7 s before
a node's install was given back 11.2 s after the boot, one second after
the guest's visit there had ended, and the phone showed "Sent into the
network" (`reboot-kept-simpler-2026-12-20.md`, the boards and a phone).

## The change

| | is | will be |
|---|---|---|
| whose the Given back value is | a paired phone's record's; a guest's link's | its sender's tag's: a pairing's tag, or one of the guests' 64 |
| a guest's message given back with no guest's link up | told to no one | kept under its tag; a guest's link whose recipient tag has that bit reads it |
| who is notified as a value is set | a pairing's first link; the guest's link of the tag's bit | every link of the pairing; the guest's link, of which a node has one at a time |
| the tag's bit in the second advertisement | up for an item or a notice | up for a give-back too, 60 s, so that the guest's phone comes back |
| the value's end | the node takes another message from that phone, or the guest's link ends | the node takes another message with that tag |
| across a reboot | a pairing's kept by a reboot the node closes for; a guest's not | the same: the guests' values are in RAM, as their list of notices is |
| the busy wait | said to hold "the phone" | holds every phone, as it always did in the core |
| the table of characteristics | | unchanged; no version changes |

The app reads Given back at every link already, and acts on a value
once for each node: it does not change. Nothing on the air changes.

Two guests whose tags share a bit share the value: one reads the
other's and ignores it, not knowing its ID; a message the node takes
from one ends a value the other had not read, and that one's text stays
shown as sent. Two guests share a bit already for their mail's signal
(spec "Phone link", Public nodes, The guests' bits).

## What was looked at and not done

Telling busy and no neighbour through Notices, for paired phones and
guests alike, and removing Given back. It would end the loss between
two guests on one bit, since a list keeps an entry for each message.
But arrived, not there and no way happen once to a message, and busy
and no neighbour again and again to one that keeps its ID as it goes
again: the node would have to drop a message's earlier entries as it
takes it again, and the app to forget that it saw them. It changes the
table of characteristics, the app's rule for acting once and its stored
file, and puts the entries of a busy node into the 48 the guests share.
That is much to change for two guests that fall on one bit of 64 within
the same minutes.

## Known and left

- Two guests on one bit: stated above and in the specification.
- A guest that has gone on to another node does not come back for the
  first one's bit, and its text given back there stays shown as sent.
- A message written at one node whose answer was lost, sent again at a
  second and then given back at the first, is sent a third time: a
  duplicate, not a loss; so for paired phones before this change.

- A give-back told on a guest's live link raises the bit all the same,
  as another guest of the bit may hold that link, and the phone links
  once more within the bit's 60 s and reads the value it has read.
- A node whose one neighbour has gone silent takes a message while that
  neighbour's entry lasts, fails to hand it over and gives it back for
  no neighbour; the app, told a neighbour is heard, sends it again: on
  the board every 15 to 45 s until the neighbour was back. So for a
  paired phone before this change; a guest now takes part by the bit.

## The reviews (step 3)

Two reviewers, apart, one to break the change and one to edit it.
Neither broke the design; the app was traced and needs no change to
act on a guest's value. Corrected from them: four sentences elsewhere
in `phone-link.md` that the change made false; "tag" used for the
recipient's and the sender's, now "sender tag" throughout Given back;
"the node keeps nothing of a guest" beside a value it keeps; who is
notified, and that a link reads its value once it has written
Recipient; the bits' causes as a list; and this note's reason for not
using Notices, which claimed more than is true.

## Plan

1. This list. Done.
2. The specification: `phone-link.md`, "Sending" (Given back, Whose it
   is, Across a reboot) and "Public nodes" (The guests' bits). Done.
3. Reviews of the specification's change.
4. The code: `bark-fw/logic/src/given_back.rs` keeps a value for each
   sender tag, a pairing's with its record and the guests' 64 by their
   bits, looked up the same way for both; the link's side reads and
   notifies by tag and raises the bit; nothing ends a value at a link's
   end. The app: nothing.
5. Built, reviewed.
6. Boards and a phone: the trial above again; the text is offered again
   by the app once the node hears a neighbour.

## Built and reviewed (step 5)

One builder; then a reviewer set to break the code. `GivenBacks` keeps
a pairing's value with its record and the guests' 64 by their bits,
found by `to(tag)`; it no longer counts links, and nothing ends a value
at a link's end. The take of a message ends its tag's value; a
give-back notifies every link of the tag and raises a guest's bit. The
image is 304 bytes larger and uses 864 bytes more RAM, 64 values of 16
bytes where there were 9.

The reviewer found no fault in the firmware. A change to the app was
built and taken out again: it started the 30 s in which the app does
not follow a node's bit at every guest's link there, to spare the
second link after a give-back told on the link. It did not, the bit
lasting 60 s, and it delayed mail that came just after a link.

## A board and a phone (step 6)

2026-12-20, board 3112 with the built image, the app unchanged, the
Pixel a guest there. A text taken 5 s before an install's reboot, the
one neighbour silenced: kept, put back, given back for no neighbour
under the guest's tag 14.3 s after the boot, the bit up. The phone
linked 6 s later, read the value and sent the text again by itself,
and again at each give-back while the neighbour stayed silent, four
times in two minutes. The neighbour back, the node handed the text on;
nobody being at its address, it came back no way, and the app showed
"No path found".
