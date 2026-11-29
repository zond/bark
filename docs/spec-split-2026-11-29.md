# The specification split: the plan and its record, 2026-11-29

Phase 1 of `docs/good-order-2026-11-29.md`. No rule changes: every sentence that
states what a node, a phone or a host must do keeps its meaning. The steps are
written down here as they are done.

## The change, as a list

| thing | how it is | how it will be |
|---|---|---|
| the specification | one file, `docs/protocol.md`, 3 107 lines | three: `docs/protocol.md`, the radio; `docs/phone-link.md`, the phone; `docs/usb.md`, the host on USB |
| what a node does that no other device depends on | in the specification and again in `bark-fw/README.md` | once, in `docs/node.md`, and the firmware's README refers to it |
| a citation from code or another document | the word `spec` and the heading in quotes, checked against one file | the same words, checked against the three files together, whose headings are unique across them |
| a link between two of the files | none: all links are inside one file | a markdown link to the other file and the heading in it, checked |
| the app's citations in Dart | not checked | checked like the rest |

### Where each section goes

**`docs/protocol.md`, the radio: what two nodes must agree on.** Summary; Hardware;
Nodes; Regulatory limits; Physical layer; Channel plan; Home channel selection;
Position; Heartbeat; Neighbours; Forwarding; Sleepy nodes; Updates over the mesh, as
far as frames and what a node answers; Capacity and sizing; What the protocol omits;
Packet formats; Open items; Sources.

**`docs/phone-link.md`, the phone: what a node and a phone must agree on, and what
two phones must.** Phone link with all its parts; the payload; Mailbox. The three are
one state machine around a phone's record, so they stay together.

**`docs/usb.md`, the host: what a node shows a computer on its USB port.** The
serial port and its line format; the reset into the bootloader at 1 200 baud; the
bootloader's drive and the UF2 it takes; the bench build's and the console's
commands by reference. Today this is in `bark-fw/README.md` alone.

**`docs/node.md`, the node's own business.** Screen and buttons; the battery's
calibration, curve and time left; when a relay's GPS runs; how an image is packed,
when a node installs it and what it carries across; stored state and its pages; the
Rust stack and RAM. Nothing here binds another device: a node that did these
differently would still interoperate.

### What stays as it is in this phase

The wording inside a moved section, but for its links. Saying each thing once, the
three faults and the words with two senses are the steps after the move, each its
own commit, so that the move can be checked as a move.

## The steps

1. This list. Done 2026-11-29.
2. The citation test reads every specification file, links between them, and Dart. Done
   2026-11-29: it found one citation in the app that named no heading.
3. The move: sections cut and pasted whole, links mended, nothing reworded. Checked
   by comparing the sorted paragraphs before and after: the same set, but for links.
   The phone link and the mailbox: done 2026-11-29, 804 lines, 64 links between the
   two files, the paragraphs the same set.
4. What is not protocol moves to `docs/node.md`; the README's copies become
   references. Begun 2026-11-29: "Screen and buttons" and "Implementation notes" moved
   whole, the paragraphs the same set; code and documents cite them as `node.md` and
   the heading, which the citation test checks. Then the battery's calibration, curve and time
   left, and when a relay's GPS runs, each leaving in the radio's file the rule other
   nodes see and a link. Done 2026-11-29. The install stays in the radio's file
   (step 8).
5. `docs/usb.md` is written from the README's sections. Done 2026-11-29, each fact checked
   against the code; the README's "Log" refers to it.
6. Each thing once: the repetitions and the arguing go, section by section. Done
   2026-11-30 for the two files of the specification, from an agent's lists of every
   rule stated twice and every sentence that argued: the radio's file went from 2 310
   lines to about 2 080. A second adversarial review of the cuts found four rules
   lost and two statements false, all mended: a queued message whose destination
   its holder comes to own, with the queue full; the position's bit layout, which
   only `core-interface.md` had held; that a node leaving to turn sleepy holds no
   message for a leaving refuser; that a status is asked only when the app asks;
   that every DATA and status frame to a sleepy neighbour goes long, but a delivery
   in its window; and that a message given back busy never left the node. The
   READMEs' own repeats, about 400 lines, are left to the phases that reorganise
   them (the firmware's, phase 5; the app's, phase 8).
7. The three faults mended; the words with two senses given one. The faults, done
   2026-11-29: a sleepy node's days on a cell are given once, in `node.md`, from the
   measured 767 mAh; a return to a parent no longer in the table is sent, on the
   channel in the record, and dropped only once its hand-over has failed, as the code
   does; the duty-cycled receive's cycle says which
   beat period it was derived for and that no node has it, with open item O26, since
   deriving it again changes what is sent. The words, done 2026-11-29:
   "anchorless" alone is the heartbeat's flag, and the way a sleepy node works with
   no relay is always "anchorless mode"; 15 sentences reworded. "Leaving" is one flag
   with two causes, both stated where it is defined, and stays.
8. Agents review the result, one set to break it and one to edit it hard, apart. The
   breaker, 2026-11-29, found 13 faults, all mended: the install's details go back
   into the radio's file whole, as the phone's update waits on them and other nodes
   on what is carried across, so only the battery, a relay's GPS, the screen and the
   stored state are the node's own; hand-over's step 6 said the old thing of a
   return; the cycle's cost is at the mean anchorless interval; four statements of
   `usb.md` were wrong or partial (the node writes once the device is configured, not
   once the port is opened, which the README and a comment also claimed); and about
   twenty citations named the specification for what is now in `node.md`.
9. The simulations are not run: no code changes. CI's checks are.
