# A guest's message given back after its link ended (2026-12-20)

Cleared by the owner 2026-12-20: "If you are happy with the proposal,
feel free to just do it".

## What goes wrong

A node gives a phone's message back, busy or for no neighbour, when it
did not leave and may go again. For a paired phone the node keeps that
with the phone's record, and the phone reads it when it next links. For
a guest it was kept only with the guest's link: given back after the
link ended, the message was told to no one, and its app went on showing
it as sent, which is false (`guest-signal-2026-12-19.md`, Set aside).

A guest's link lasts 30 s. A message is given back for no neighbour
when the node's last way on ends, up to 390 s after it took the message;
and after a reboot into a new image a message kept is given back from
the boot on. On a board, 2026-12-20: a guest's text taken 2.7 s before
a node's install was given back 11.2 s after the boot, one second after
the guest's visit there had ended, and the phone showed "Sent into the
network" (`reboot-kept-simpler-2026-12-20.md`, the boards and a phone).

## The change

| | is | will be |
|---|---|---|
| whose the Given back value is | a paired phone's record's; a guest's link's | its sender's tag's: a pairing's tag, or one of the guests' 64 |
| a guest's message given back with no guest's link up | told to no one | kept under its tag; a guest's link of that tag reads it |
| with a guest's link up | set and notified on the first link of the tag's bit | set, and notified on every link of that tag |
| the tag's bit in the second advertisement | up for an item or a notice | up for a give-back too, so the guest's phone comes back within about a minute |
| the value's end | the node takes another message from that phone, or the guest's link ends | the node takes another message with that tag |
| across a reboot | a pairing's kept by a reboot the node closes for; a guest's not | the same: the guests' values are in RAM, as their list of notices is |
| the table of characteristics | | unchanged; no version changes |

The app reads Given back at every link already, and acts on a value
once for each node. Nothing on the air changes.

Two guests whose tags share a bit share the value: one reads the
other's and ignores it, not knowing its ID; a message the node takes
from one ends a value the other had not read, and that one's text stays
shown as sent. Two guests share a bit already for their mail's signal
(spec "Phone link", Public nodes, The guests' bits).

## What was looked at and not done

Telling busy and no neighbour through Notices, for paired phones and
guests alike, and removing Given back. A list of notices is a log of
things that happen once to a message: arrived, not there, no way. Busy
and no neighbour happen again and again to one message, which keeps its
ID as it goes again, so an entry read twice cannot be told from the
same thing happening twice; telling them apart needs a count in each
entry and a rule for each side. A value that holds the last give-back
and ends when the message is taken again says it with neither.

## Plan

1. This list. Done.
2. The specification: `phone-link.md`, "Sending" (Given back, Whose it
   is, Across a reboot) and "Public nodes" (The guests' bits). Done.
3. Reviews of the specification's change.
4. The code: `bark-fw/logic/src/given_back.rs` keeps a value for each
   tag, a pairing's with its record and the guests' 64 by their bits,
   found one way; the link's side reads and notifies by tag and raises
   the bit. The app: nothing expected; checked on a phone.
5. Built, reviewed.
6. Boards and a phone: the trial above again; the text is offered again
   by the app once the node hears a neighbour.
