# Documents and code in good order: the plan, 2026-11-29

The user asked for one plan that brings the protocol's documents and the code to an
ideal state by steady work, with no compromise and no debt left behind. It joins two
things: the decisions on the specification's size (`docs/spec-size-2026-11-29.md`),
and a reading of the whole specification and code made for this plan.

Nothing here changes the protocol by itself. A step that does goes through
`AGENTS.md`, "Changing the protocol", and waits for the user's yes.

## The aim

`AGENTS.md`, "Design": everything says what is true, and nothing is there that is
not needed. For the code that means:

- each fact is written once, and everything else is derived from it;
- a state is a value of one type, not a set of flags that must agree;
- a name means one thing;
- each crate has one job, and the simulator and the firmware run the same code for
  everything that is not the radio or the board;
- what serves only the bench is beside the product, not inside it.

## What was read

Line by line: the specification; the protocol core; the driver; the phone link's
codecs; the screen; the firmware but for the last part of its console; the loader;
the image crate's layout, boot, code and most of its store of pieces; the app
layer's payload and mailbox; the entry points of the laptop tool and the simulator.

As an outline only, each file's description and every item's name: the rest of the
image crate, the app layer's sealing and stored forms, the laptop tool, the
simulator, the app, the tests and the scripts. Each of these is read in full as the
first step of the phase that changes it.

## What is good and stays

The radio's sequencer and oscillator handling, the tables and airtime budget, the
busy estimate, the wire codecs, position and geometry, the send queue and records,
the phone link's codecs, the screen, the flash layout, the block code, the swap and
its loader, the fault and stack records, the log, and the payload codecs. They are
small, derive their numbers from a source, and assert what they assume. The plan
leaves them alone but for names.

## What is wrong

**The documents**

1. The specification holds three things in one file: the radio, the phone link with
   the payload and mailbox, and matter that is firmware or product (the screen, the
   battery's estimate, a relay's GPS schedule, image packing, stored state).
2. It repeats itself, about 250 lines, and argues where it should state.
3. Three faults stand: a sleepy node's days on battery given twice and differing;
   "Return to parent" against the code; the duty-cycled receive tuned for a beat
   period no node has.
4. Words with two senses: "anchorless" is a flag and a mode; "beats" is three
   things; "leaving" has two sources.
5. The test that checks citations of sections reads one file and no Dart.

**The protocol core**

6. What is due, and when, are two lists kept by hand in four places (the heartbeat,
   a job's start, the app's sends, the update). A missing line in one of them was
   the field hang of 2026-11-28.
7. States are kept as flags, options and special values that must agree: the
   listen, motion, GPS, burst marks, a queued message, the status job, a peer, the
   update's phases.
8. The same polite sender (wait, check the channel, back off, give up) is written
   three times: heartbeat, status, update.
9. Constants exist twice, as a constant and as a field of the configuration, which
   is itself three things: the protocol's numbers, the board's, and the
   simulator's research switches.
10. Generality nothing uses: queues of one written for N.
11. Two stored layouts number their bytes by hand where the others name offsets.
12. One type carries the app's commands, the platform's and the update store's;
    one reason type carries both dropped and refused.

**The node around the core**

13. The core crate also holds node policy and board data: the battery's
    calibration, curve and drain estimate, in floating point; a relay's GPS
    schedule; the receiver's and the board's figures.
14. Everything a node does above the core exists twice, once in the firmware and
    once in the simulator: offering the mailbox's replies, what follows a message
    given back, the moment of an install, what is carried across it, the GPS and
    power rules, the tags that name a sender. "The simulator and the firmware run
    the same core" is true of the protocol and of nothing above it.
15. The install decision is in three places; why an image is refused passes through
    five error types; what the core keeps across a swap lives in the app layer's
    crate; the mailbox keeps a copy of each person's record, synchronised by hand.

**The firmware**

16. Its tasks talk through about 35 shared statics. The phone link alone has one
    with 22 fields and eight more beside it. A request and its reply are built by
    hand from a lock, a signal and a queue three times, and one command passes
    through three types on its way to the core.
17. The measurement console is a second firmware inside the node's crate, chosen
    at build time, so eight of the node's files fork on it. The loader repeats the
    board's constants and flash set-up.
18. Bench matter is woven through release sources by about ten build switches. The
    bench build itself shows the right way: it wraps the two seams the node
    already has.
19. Every release node logs its battery's discharge to flash for a measurement that
    ended on 2026-11-11.

**The update over the mesh**

20. Its rules (the hold-off, the best holder and its stall, two images in one
    section) have been patched repeatedly, and its store of pieces is a hand-made
    state machine of about 1 500 lines. The rules need a rethink before the code is
    worth rewriting.

**The tools and the app**

21. The simulator is one object with about 200 fields and 30 event kinds; each
    protocol feature has added to it.
22. The app's session is one class of about 1 300 lines and 70 members that does
    the outbox, the inbox, pairing, the phones, the home, the neighbours, the asks
    and the message file. A sent message is one class for five kinds, with fields
    that hold only for some.

## How each step is checked

- A step that should change no behaviour is proved so: the simulator's output on
  the kept seeds, every scenario, is the same byte for byte before and after, and
  the firmware's image is compared in size and in the bench suite.
- A step that changes behaviour is a protocol change: listed, specified, reviewed,
  built, simulated against `main` on the same seeds, and it lands only if nothing
  is worse.
- Every step is one small commit that tells one story, with what CI runs green
  before it reaches `main`. Agents build; their work is reviewed, then reviewed
  again by others set to break it.
- After each phase that touches the firmware: the bench suite on the boards, and a
  phone.

## The order

Each phase stands on those before it. None starts before the one before is on
`main`.

**0. Ping lands.** The three branches of D254 merge, with the measurement of the
final build, the boards and a phone.

**1. The specification, without changing a rule.** Split by side into the radio,
the phone link with the payload and mailbox, and USB. Move out what is not
protocol to the firmware's and the app's own documents. Say each thing once and
state, not argue. Mend the three faults. Give each two-sense word one sense; the
code's names follow in phase 3. Make the citation test read every file and the
app's Dart.

**2. The agreed simplifications, one at a time, each measured.** The grace hour as
a role rule; one answer to an anchorless beat; one way to read the inbox; one
back-off ladder; the hop count's cap; the unused RSSI. First add the scenario of a
group of lone nodes behind a sleepy one, which the kept beats to anchorless
neighbours need. Then measure the two left open: the radio's sign of a move, and
the parking of messages for a node about to restart.

**3. The core, without changing behaviour.** One definition of each due time, from
which both "what is due" and "when to wake" are derived (6). States as types (7),
within the 1 KiB the node's state outside its tables is held to. One polite sender
(8). Each constant once; the configuration split into protocol, board and research
(9). Queues of one written as one (10). Named offsets in every stored layout (11).
The command and reason types split by what they are (12), and the names of phase 1.

**4. One node for the simulator and the firmware.** A crate between the core and
its drivers that holds everything a node does that is neither protocol nor board:
the mailbox's offering, what follows a give-back, the install's moment, what is
carried across a swap, the battery's and GPS's rules, the senders' tags (13 to 15).
The core crate keeps the protocol only. The firmware and the simulator both run
the new crate, and their own copies go. This is the largest step and is planned in
a note of its own before it starts.

**5. The firmware.** A board crate with the pins, the radio's glue, the clock, the
flash and the layout, used by the node, the loader and the console (17). The
console becomes its own program, and the node's sources lose its switch. Bench
matter becomes wrappers at the node's seams (18). The shared statics become state
owned by the task that changes it, with one way to ask a task and be answered, and
one command type from the link to the core (16). The discharge log moves to the
bench build (19): release nodes no longer write it (the user, 2026-11-29).

**6. The update over the mesh.** A protocol proposal first: what goes wrong with
figures, then the simplest rules that mend it (20). Only with that agreed, the
store of pieces is rewritten as straight code over the same flash steps.

**6a. A heartbeat tells its timing, and a sleepy node asks before it listens**
(the user, 2026-12-08; `docs/beat-timing-2026-12-08.md`, roadmap D274). Added
here so that it is done, measured and on the boards before the last read. In two
parts, each a protocol change by the steps of `AGENTS.md`:

- *The timing.* A relay's heartbeat carries the time since its slot; the regular
  flag goes; an update's pieces follow only a slot heartbeat on time.
- *How a sleepy node takes and keeps its anchor.* The first choice stays, a burst
  and then a rotation's listen. After that a burst is the first try wherever the
  node listened a rotation: after two missed watches, after a reboot with a
  stored anchor, when it turns sleepy, when its anchor turns carried or sleepy,
  and for an anchor whose timing it does not know. A burst may come back empty
  with the anchor in reach, so a rotation's listen stays as the sure fallback in
  two places: where the burst did not give the timing, and before the node gives
  its anchor up. A node that hears no relay keeps its anchor and bursts again
  after two more missed watches; with the anchor silent for the delivery TTL and
  a rotation's listen that hears no relay, it is in anchorless mode. A node
  without airtime for a burst waits; one with no place listens, as it may not
  send.

Simulated against `main` on the same seeds before it lands: the usual scenarios,
and four new ones: an anchor that reboots, so that its slots move, in a crowded
and in a quiet network; a group that walks out of coverage and back; many sleepy
nodes that reboot at once; and, counted for each burst, how often an anchor in
reach does not answer. The check's burst is tried with no delay, a quarter second
and a heartbeat interval.

**7. The simulator.** With the node in its own crate, the engine keeps the radio
model, the links and the heap; traffic, scripts, metrics and reports become parts
with their own state (21).

**8. The app.** The session split into the message file, sending, receiving, the
node's administration, and looking around. A sent message as one type a kind (22).
Then the interface checked against `AGENTS.md`, "User interface", screen by
screen.

**9. The last read.** The whole specification and code read once more, start to
end, against the aim; what is found is fixed before the work is called done.

**10. The image's size** (the user, 2026-11-30: after everything above, as the
tidying may change what is large). The
node image is 586 KB, 39 of the 40 blocks its budget allows, measured by crate and
function on 2026-11-30: our firmware 142 KiB, of which the phone link 43; Bluetooth's
host stack, controller and pairing 118; the protocol core 85, of which `handle` 24;
the radio driver 44; the core library, mostly formatting, 32; cryptography 26, of
which BLAKE2's one function 14; constants, log text among them, 66 KB. To try, each
measured by the image's size and the bench suite: a release build that logs less; a
BLAKE2 that loops; and whatever the figures, taken again then, show largest.

## What the user decides

- Each protocol change in phases 2 and 6, as always.
- Nothing else: the rest follows from the aim, and is proposed as "this, because
  that" for a veto.
