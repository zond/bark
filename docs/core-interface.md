# Core interface

**Status:** live contract, changed only by roadmap decisions (first D3). The types are in
`bark-proto/src/{time,radio,position,ids,event,node}.rs`; this page is the contract
around them that a driver (the simulator, the firmware) must honour and the core may rely on.

## 1. Shape

The core is a state machine behind the `Core` trait:

```rust
fn handle(&mut self, event: Event<'_>, now: Instant, emit: &mut dyn FnMut(Action));
fn next_wakeup(&self) -> Option<Instant>;
fn accepts_send(&self, now: Instant) -> bool;
```

One struct, `Node`, for every node; its power makes it a relay or a sleepy node
(`Platform::Power`, §4; spec "Nodes", "Sleepy nodes"). Every node is built with a
relay's heard table and delivery queue, which a sleepy node does not fill (§6). `Node::sleepy()` says which it is now. A sleepy node's radio receives
duty-cycled whenever the node is not in a window or listening for its anchor's heartbeat;
when and until when, the core says with `Action::Sniff` (§3 rule 10). `Node::in_anchorless_mode()`
says whether it is a sleepy node without an anchor (spec "Sleepy nodes alone").

The core never blocks, never sleeps, never allocates, and never reads a clock: `now` is an
argument. Every random choice comes from the `Rng` seeded at construction, so a core's
behaviour is a function of its config, its seed and its event sequence.

## 2. Time

`Instant` and `Duration` are integer microseconds; there is no other time unit to mix
them up with. `now` never decreases across calls on one core. Different cores have unrelated clocks; the protocol has no network time (spec "Position").

Wakeups: after every `handle` the driver reads `next_wakeup()`. When its clock reaches that
instant it calls `handle(Event::Wakeup, now)`. Late is allowed; early is not. The core keeps
all its own deadlines internally and exposes only the earliest, so there is one timer per
core and no timer identifiers cross the boundary.

Once it has handled a wakeup at `now`, the core asks for none at or before `now`: a time
due that its wakeup does not move on would be due again at once, for ever. The firmware's
driver takes such a wakeup as the core's fault and delivers it again only
`bark_driver::STUCK_WAKEUP_HOLD`, one second, later each time, counts it and logs it, so
that its loop still gives the processor to the board's other tasks; the protocol tests'
harness fails a core that does it (`bark-proto/tests/common`).

Boot: the first `handle` call a core receives is `Event::Wakeup`, delivered at start
whatever `next_wakeup()` says. The core's first rotation (spec "Channel at boot") starts
there. The driver then reports the power at once, at the same instant (§4); until it does,
a `Node` takes itself to be on external power. The driver builds the core with what it
kept of the core's state before the reboot, if anything, in `NodeFacts::stored` (§4), and
with `NodeFacts::own_reboot` true when the boot is a reboot of the node's own, into a new
image or after a fault or the watchdog, which it tells from the reset's cause; a boot by
power-on or the reset button begins a burst, and one of its own does not (spec
"Heartbeat"). A new core's duty bucket is full; a driver that kept the bucket's level
across the reset gives it with `set_bucket(level, now)` before the first `handle` call, `now`
the time it does so, no later than that call's: the bucket fills from `now`. `bucket(now)` is
the level, in µs, signed, so that a level below empty would come back as it was. The core takes a frame's airtime from the bucket as
it asks for the frame, and a driver sends the frame only once that `handle` call returns, so
the firmware keeps the level after each call (spec "Duty cycle cap").

## 3. Radio

The driver owns one half-duplex LoRa radio that is either listening on a channel or away on
an **excursion**: a listen-before-talk (`Action::Lbt`), a signal strength reading
(`Action::Rssi`) or a transmission (`Action::Transmit`, or `Action::Serve` for an
update's piece, §4). `Action::Listen(c)` is not an excursion: it sets the resting channel,
takes effect at once, and the radio listens on `c` whenever no excursion is in progress.

Rules:

1. **One excursion outstanding.** After emitting `Lbt`, `Rssi`, `Transmit` or `Serve` the core
   waits for its completion event (`LbtDone`, `RssiSample`, `TxDone`) before emitting another.
   A driver may treat a violation as a bug and panic.
2. **Every excursion completes with exactly one event**, then the radio is listening on the
   resting channel again. The driver pays the retune, settle, CAD, RSSI and airtime costs and
   is deaf during them; the core learns how long an excursion took by comparing `now` at the
   completion event with `now` when it emitted the action. The thirteen-channel sweep is
   thirteen `Rssi` excursions issued one after the other.
3. **`Received` is a CRC-valid LoRa payload** heard on the resting channel, with the
   packet RSSI and SNR the radio reports and the channel it was heard on. Nothing is
   received during an excursion. A frame that ends as the radio leaves its channel, for an
   excursion or a new resting channel, is lost, and the driver counts it: told later, its
   `now` would not be its end (rule 11).
4. **`Transmit` frames** satisfy `preamble_symbols >= radio::MIN_PREAMBLE_SYMBOLS` (12 at
   SF5, SX1262 datasheet §6.1.4) and `len <= MAX_FRAME`. The driver transmits at
   `NodeFacts::tx_power_dbm` on `Frame::channel` with `Frame::preamble_symbols` of preamble,
   then returns to the resting channel. The core asks for the shortest preamble, or for
   `sniff::LONG_PREAMBLE_SYMBOLS` (927, 237.3 ms) on a frame to a node that receives
   duty-cycled (rule 10). The receiver is programmed for the long preamble, the longest a
   frame can have, which the datasheet asks where the length varies (§6.1.4); it still
   receives the short one.
5. **Listen-before-talk is the core's job.** The driver never checks the channel on its own;
   the core issues `Lbt` or `Rssi` and decides. `Lbt(c)` is one channel activity detection
   on `c` with the instantaneous RSSI read while it samples, four symbol periods in
   (`radio::RSSI_SETTLE`), reported together in `LbtDone`: whether a preamble was seen, and
   the reading as read; on a radio whose reading inside the detection the boot's check found
   not to agree with one taken while listening, the reading is taken in receive after it
   (spec "Heartbeat"). From listening to listening it costs the CAD's preparation and
   sampling and the return, about 3 ms (spec "Heartbeat").
6. **Duty cycle is the core's job.** The core keeps the duty-cycle budget (spec "Duty cycle cap") and
   defers; the driver never drops a frame.
7. **`Rssi` on the resting channel is not an excursion.** Every reading is taken
   `radio::RSSI_SETTLE` (four symbol periods, 1.02 ms) after the receiver starts on its
   channel (spec "Busy estimate"). Each time the receiver starts listening on the resting
   channel the driver takes one then, unless a reception is in progress, and answers `Rssi`
   there with the latest; the radio keeps receiving, so the core may issue it at any time, and
   it still completes with `RssiSample`. A kept reading answers one `Rssi`, within
   `bark_driver::KEPT_FOR`, one sweep round, 13 s; an `Rssi` that comes while one is due waits
   for it. With none, or while the radio receives duty-cycled, the driver starts the receiver
   again and reads it `RSSI_SETTLE` later, an excursion. `Rssi` on another channel is an
   excursion: a retune, `RSSI_SETTLE`, the read and a retune back, 1.9 ms.
8. **The driver may hold an `Lbt` or `Rssi` excursion while a reception is in progress**, by at
   most the airtime of a full frame with the long preamble, 372.8 ms, so that a sweep does not
   cut a packet short (spec "Busy estimate").
   `Transmit` is never held. The core's timeouts allow for the hold.
9. **`Action::Trace` carries no obligation.** It reports protocol events (a dropped message
   and why, a deferral, a forward, a return to the parent, a demotion, a channel move) for the simulator's
   metrics and the firmware's log. A driver may ignore it.
10. **`Action::Sniff(until)` lets the radio receive duty-cycled** on the resting channel
    until `until`: the SX1262's SetRxDutyCycle (datasheet §13.1.7) with a receive period of
    `sniff::SNIFF_RX` (3.75 ms, 240 steps of 15.625 µs) and a sleep period of
    `sniff::SNIFF_SLEEP` (233.625 ms, 14 952 steps), or the periods `sniff::periods` gives
    for the oscillator delay the driver probed, which keep the gap between two windows the
    same for every node. The radio then catches every frame
    whose preamble is `sniff::LONG_PREAMBLE_SYMBOLS` long and may miss any other; what it
    catches is `Received` as ever, and after it the driver starts the cycle again. The
    sniff ends at `until`, or sooner at the core's next `Listen`, `Lbt`, `Rssi` or
    `Transmit`, which the driver carries out as ever, the radio then listening on the
    resting channel again; `until` is when the core next needs the radio of its own
    accord. The driver may let a packet already under way end first, by at most the
    airtime of rule 8, since either receive hears it; a packet that outlasts that
    starts the cycle again. A driver that keeps listening breaks nothing: the core handles whatever it
    receives. Every sleepy node asks for it whenever it has nothing under way and is
    neither in a window, nor in its burst, nor in a watch or a listen for its anchor
    (spec "Sleepy nodes", "Delivery", "Relay choice", "Heartbeat"); a node that is not
    sleepy never does.
11. **When a transmission starts and a reception ended.** A `Transmit` emitted at `now`
    begins on air, its first preamble symbol, `radio::TX_START` (1.59 ms) after `now`: the
    median the boards measured, which ranged from 0.2 ms sooner to 0.35 ms later, not yet a
    bound. The bound sought is at most 1 ms later; the bench's `tx:` line measures it (§5). A heartbeat's
    timing is reckoned from it (spec "Heartbeat"). A transmission the core emits, whatever
    event it handles, is begun as soon as the core has handled that event, before the driver
    turns to any other work; what else that step asked and the transmission does not need,
    its trace lines, its messages to the application and what it keeps, comes after. `now` at
    `Event::Received` is the frame's end, its last symbol, never earlier and at most 1 ms
    later, so that a hearer takes the frame's start as that end less its airtime with the
    shortest preamble, and needs no preamble length. The two bounds together stay below the
    4.7 ms an on-time slot heartbeat takes from its slot to its start, which the
    watch's early side assumes (spec "Heartbeat", "Relay choice"). How each driver meets them
    is in §5; the firmware's reception is still to be measured on the boards.
12. **A reception that fails starts the receiver again.** After a packet whose header or
    payload fails its check, and after one that began and has not ended within the airtime of
    rule 8, the driver starts the receiver again on the resting channel. A strong frame one
    to three channels away gives such failures and leaves the SX1262 receiving about 16 dB
    worse than before until its receiver is started again
    (`docs/receiver-restart-2026-12-09.md`). The core is told nothing.

The modulation is fixed (SF5, 125 kHz, CR 4/5, `bark-fw/parts/src/radio.rs`) and is not negotiated.

## 4. Application

Every node has the same interface above the radio, in three parts by who speaks.
The application: the readiness query `accepts_send`, the inbox's `inbox`,
`inbox_len` and `confirm`, the commands `AppCommand::Send`,
`AppCommand::SetPosition`, `AppCommand::ClearMapPoint`, `AppCommand::Ask`,
`AppCommand::Scan` and `AppCommand::TakesMessages`, and the events `AppEvent::Message`, `AppEvent::GivenBack`, `AppEvent::Notice`,
`AppEvent::Boot`, `AppEvent::Heard`, `AppEvent::Status` and
`AppEvent::ScanRefused`. The board:
`Platform::Fix`, `Platform::NoFix`, `Platform::Signal`, `Platform::Power`,
`Platform::ForceRole` and `Platform::Battery`, the queries `forced` and `hold`,
the store, `Action::Store` and
`NodeFacts::stored`, and the GPS: the request `Action::Locate` and the queries
`gps_tracks` and `fix_in_reach`. The update's store: `UpdateStore::Holds`,
`UpdateStore::Proof`, `UpdateStore::Gather`, `UpdateStore::Block`,
`UpdateStore::Rejected`, `UpdateStore::Dropped` and `UpdateStore::Reboot`, the actions
`Action::Seek`, `Action::Gather`, `Action::StorePiece` and `Action::Serve`, the queries
`offered`, `reboot`, `closed`, `held` and `remembered` and the calls `policy` and `remember`.

`AppCommand::Send` originates a message to `(dst_pos, dst_id)` with an opaque payload of
at most 224 bytes (§7) and a one-byte `tag`, which of the application's senders it is
from: a phone, the mailbox, whatever the driver tells apart, and `notify`, the message's
notify bit, which the core carries in every DATA of the message as given (spec
"Notices"). The core never reads the tag;
the message's record keeps it at the origin (spec "Message records") and hands it back
with the message, so a give-back that comes minutes later reaches the sender that sent it.
The driver offers one only while `accepts_send(now)` is true, and asks again after every
`handle`, so an application waits for its node; a firmware's async send awaits it. The core
reports nothing back about the message but a give-back and, for a message whose notify bit
is set, its notices (below), not even the first hop's ACK, which a user could read as delivered: from
the moment it is taken the node is either sending it, waiting to, or will give it back. A
message the node drops is reported only as `Trace::Dropped` (§3 rule 9).

A node holds one message of its application's at a time, until its first hop takes it, it
takes its place here, or it goes to wait for a refuser about to turn sleepy (spec "Delivery queue").
It accepts a message while it has a live neighbour that is a way on, which a sleepy node
heard without an anchor only in its burst is not (spec "Neighbour table"), in its first
rotation a relay among them (spec "Channel at boot"), for a delivery TTL after it turns anchorless none (spec
"Sleepy nodes alone": the clock starts each time it does, counted from the whole second,
rounded up, and stops mattering when it anchors; what it forwards for others is not held,
and the end of that time is a wakeup), holds none and is not about to reboot (below),
its send queue takes a full frame on top of what it holds (spec "Send queue"), and not
every neighbour is banned, or for a sleepy node with a live anchor, the anchor (spec
"Receiving DATA"). When only its bucket and bans keep it from accepting, its
`next_wakeup()` includes the moment both allow it. A neighbour or a relay heard is an
event, and the first rotation's end a wakeup, after which the driver asks again; while the
node is ready, `next_wakeup()` includes the moment its last such neighbour's entry expires,
when it is ready no more. A message the node holds waits for bans as spec "Bans" says;
one that ends here and finds no place in the delivery queue by its rule, or for this node
the inbox full, is set aside until it takes the first place that comes (spec "Receiving DATA", "Delivery queue"):
`next_wakeup()` includes when the oldest message for a node has waited the delivery TTL, and a place in the
inbox comes only by a confirmation (below).

The node gives its application's message back (spec "Addresses") as
`AppEvent::GivenBack` with the message's long ID, its `tag`, `why`, and `retry_at`, with
`Trace::Dropped` and `DropReason::GivenBack` for the log. `why` is `event::Why`, whose
codes are those of the phone link's Given back (spec "Sending"):

| `why` | when | `retry_at` |
|---|---|---|
| `Busy` | the node's own gate refuses it when it is offered (spec "Receiving DATA"), or a sleepy node's first hop refuses it (spec "A sleepy node's own message") | the end of the wait the refusal asked for; `accepts_send` stays false until then, and `next_wakeup()` includes it |
| `NoNeighbour` | it never left the node: it still holds it when its last way on is gone, by its entry's expiry, which `next_wakeup()` includes, or by its burst without an anchor, and `accepts_send` is false until a neighbour is heard; or its search ended with no candidate left and no node had taken it or answered it seen (spec "Return to parent"), as when its only neighbour is silent, and the node is ready again once that neighbour's ban ends | now |
| `NoWay` | its search came back to the node with no candidate left after a node had taken it (spec "Return to parent"); a sleepy node's own whenever it is returned to it, in its window from its anchor; or the application sent a message this node has a record of, which it does not search again; or it is for this node while the application takes no messages (below) | now |

The driver hands the event to the sender the tag names, which may offer the message again
or give it up. Busy or for no neighbour the core forgets the origin's record, so the same
message offered again is new to it. After a no way it keeps the record, marked done, so
that a copy of the message still searching ends there (spec "Return to parent"); the same
message offered again is given back at once, no way, with nothing sent. A message given back
for no way goes again only as a new message with another ID, as the relays that searched
for it keep their records too (spec "Message records").

The node tells its application what became of a message of its own whose notify bit is set, as
`AppEvent::Notice` with the message's long ID, the notice's kind, 13 arrived or 14 not there, and
its `tag`, when a notice ends at the origin (spec "Notices"): at most once for each kind,
never a not-there notice after an arrived one, and for a message whose notice never comes, never. The
driver hands it to the sender the tag names: the firmware puts the ID and kind in that
phone's Notices (spec "Phone link", Sending).

Tags across a reboot. The records kept across a reboot into a new image (`remembered`)
carry the tag, so a give-back after the reboot still names it; whether the tag names the
same sender then is the driver's business: the firmware gives each pairing a tag of its own
and keeps them, and the give-backs its phones had not read, with the tables. One whose hand-over goes unanswered waits in the node as
spec "A sleepy node's own message" says.

A `Send` while `accepts_send` is false, or with a longer payload, breaks the contract like
a second outstanding excursion: the core ignores it, and the test and simulator drivers
panic or never offer it.

The firmware's driver too offers the application's message after every `handle`, before
it waits again, so a message that waits goes whatever woke the loop. While it waits it
also waits for its application with `bark_driver::Host::ready`, which resolves only for
something new since it last resolved, and says for whom. For the driver it is a request, a
change of power, or, while the core accepts one, a message. For the loop that runs the
driver it is work only that loop can do, as it alone reads the core between steps, such
as a phone's read of the neighbour table: the driver counts it (`own_readies`) and ends
the step. A signal with nothing behind it, such as a power event that changed nothing,
the application takes and keeps waiting; a message that arrives while the core accepts
none it holds for a later offer or refuses. A readiness for the driver that gives it
nothing breaks this: the driver counts it, does not wait on the application again until
its clock or its radio wakes it, and logs it at most once a minute.

`AppCommand::SetPosition` sets own position from a map point set in the app, which wins
over GPS: the core stands the node off the point by the offset its ID gives, and the node
is fixed there (spec "Position", the map point). `AppCommand::ClearMapPoint`
clears it: the node stays where it is and its next accepted fix is its place (roadmap
D84). `Platform::Fix` hands the core a GPS fix that passed the checks of spec
"Position": the satellites' C/N0, which the driver makes from what the receiver reports,
and the distance to the relays that hold mail in the node's neighbour table and have not
expired, which it asks of the core with `fix_in_reach(position, now)`: within the
hearing radius, 3 km (`gps::HEARING_RADIUS_M`), of one of them, or any fix while the node
knows none or has no place. The driver hands each fix that passes, and
gives the board its time to keep (`Board::fix_time`, stamped when the fix's sentences
were read), so that a fix dropped gives no time either (spec "Position", Time); while a map point is
set the GPS runs only to end a search begun before, and the core takes no fix. A node decides from the fixes whether it is carried; a carried node takes each fix, a
fixed sleepy one without an anchor each far fix and its place at a near one, a fixed relay
keeps its position, and a sleepy node with an anchor takes none and keeps the flag it had: its position is its
anchor's, which it beats and rebuilds the short positions it hears near, and
`Node::address` gives it (roadmap D70, D72, D91). `Node::address` is `None` while the
node has no address: a node with no place and no anchor, or a sleepy node whose anchor's
position it does not yet know, which it asks the anchor for (spec "Beats", roadmap
D276). A node's address changes with its position, and a relay's sleepy nodes' with it
(spec "Node identity").

`Platform::NoFix` says the GPS runs but gives no fix the driver hands: the receiver
lost its fix, its satellites failed the C/N0 check, or the fix was beyond reach. The
driver sends it at the change from handing fixes to not, and the time until the next fix
does not count towards a run of far fixes (spec "Position", roadmap D136).

`Platform::Signal { cn0 }` is the receiver's latest reading, sent about once a second
while it runs: the mean C/N0 of the satellites it used, whether or not the fix is
handed, 0 when it used none. `Node::status` tells the latest, and how long ago the core
was handed it, whether the GPS runs or rests since; before the first since the node
started it tells none (spec "Neighbour status", roadmap D237, D251).

`NodeFacts::placed` says whether `NodeFacts::position` is the node's place: a board built
with one, or the simulator's nodes. Without it and without a stored place, or with a
stored place of a carried node, the node has none (`Node::placed` false): it has no
position to send, and sends no heartbeat and begins no burst, unless it is a sleepy node
with an anchor, whose heartbeats carry the anchor's short position; it stores nothing,
and takes its first accepted fix as its place, carried there if it is stored as carried
(spec "Position", roadmap D83, D276). Until then the driver checks its fixes against no
neighbour, since the core cannot rebuild their positions. `Node::knows_position` says
whether it reads the short positions it hears at all.

`Action::Locate(until)` asks the driver to run the GPS until `until` and hand the first
fix that passes its checks as `Platform::Fix`, then stop it; a later one moves the end,
and one at or before `now` ends the search at once. A sleepy node asks while it has no
anchor, and ends the search under way when it takes one; one with no place asks too
while its anchor is not heard, and ends the search when it hears it again (spec "Beats",
roadmap D80, D91, D276);
a resting relay asks at boot, when it turns relay and at its radio's sign of motion, and
one that rests for its still time every half hour or hour (spec "Position", roadmap D82,
D250).

`gps_tracks()` says whether the GPS is to run all the time now: a relay's on external
power and for a fixed relay's first hour on battery until it has stood still a day, while it
follows a far fix and while it is carried, never with a map point; a sleepy node's never, a carried node's on battery among
them. The driver reads it after every `handle` call, as
it reads `next_wakeup`, runs the receiver while it holds and keeps it in standby when it
does not, but for a search under way, and hands each fix as `Platform::Fix`. The end of
that hour is a wakeup of its own, as are the still day's end and
each search after it.

`Platform::Power` says whether external power, USB, is present. The driver sends it
right after the boot wakeup and at every change, and may repeat it. On external power
the node is a relay, on battery sleepy (spec "Nodes"): while it boots, from the report
on; running, from the change on, as spec "Sleepy nodes" says.

`Platform::ForceRole` gives the node the role `hold()` names, for a person at the node
who holds its button (spec "Nodes", roadmap D160, D252): a relay that is not leaving turns
sleepy, leaving as at its low battery, and a sleepy node or one that leaves turns relay at
once and bursts, ending a burst that runs (spec "Heartbeat"). The node is then forced, which `forced()` tells, until
an `Platform::Power` that changes the power, and a forced relay on battery still turns
sleepy at its low battery level, either of which returns it to the power's rules.
`hold()` is `None` where a hold would not be taken: a sleepy or leaving node that cannot
relay or is on battery at its low level; the screen shows the label of the role it names,
or none (node.md "Screen and buttons"). A reboot forgets the force. `bark-driver`
takes it as `Report::ForceRole`.

`Platform::Battery` reports what the battery read: the charge left, as the node's status
tells it, and whether the battery is low. The driver works both out of the board's
reading (`bark_node::battery`): it calibrates the readings at a rested full charge, puts
them on the cell's curve, and holds them against its levels (spec "Sleepy nodes"), low
from a reading at or below the low level until one at or above the high level. It reads
only on battery, never on external power, where the reading is the charger's; once a
minute (`bark_driver::BATTERY_EVERY`); and only between radio operations, never while the
radio transmits, whose current would pull the cell down. A fixed relay on battery relays
until it is told the battery is low, and a node its battery turned sleepy relays again
once told it is not. On external power what the battery read before is void: the core
is not low, and its status says USB, then not read until the next reading. A driver whose
board reads no battery builds the core with `NodeFacts::reads_battery` false and never
tells it low: its fixed relay then relays on on battery, and does not boot sleepy by a
battery. A carried relay on battery turns sleepy at once, whatever its battery reads.

The driver also learns from the readings how fast the cell drains, as a relay and as a
sleepy node (node.md "The battery", How long the battery lasts; `bark_node::drain`), and
keeps the calibration and the drains with the core's stored state, in one record
(`bark_node::store`).

A message for this node's application waits in its inbox, oldest first, until the
application confirms it (spec "Phone link"; roadmap D122). The core announces each with
`AppEvent::Message` and its long ID; `inbox()` gives the oldest's long ID and payload,
`inbox_len()` how many wait, and `confirm(msg_id)` forgets the oldest if it is `msg_id`,
and answers whether it was. What the driver hands a phone or the mailbox is the
message's ID, `msg_id.wire()` (§7). The driver reads them between `handle` calls; confirming needs no
`handle` call. A confirmation that frees the place a set-aside message waits for makes
`next_wakeup()` now; the driver asks `next_wakeup()` again after each confirmation, as
after a `handle`. None makes way for another: a
message for the application that finds the inbox full is refused (spec "Delivery
queue"). The simulator's driver and the tests', which confirm each message at once,
never fill it. The firmware's driver takes the application's confirmations, and its map point set and clear, as
`bark_driver::Request`s when the application is ready. The core never inspects a
payload (spec "Phone link": the app owns identity and encryption).

`AppCommand::TakesMessages(bool)` says whether the application takes messages. It does
from the start; the driver says it does not when it cannot keep what it is given, and may
say it does again. A driver that cannot at boot says so right after the first wakeup,
before it hands the core anything else. Meanwhile the core refuses on reception every DATA whose `dst_id` is
this node's, a take decided before being kept as spec "The ACK" says,
and gives back at once, `NoWay`, the application's own message for this node and one set
aside for the inbox (spec "Receiving DATA"). What the inbox holds stays: `inbox()`,
`inbox_len()` and `confirm` work as ever. Saying true again ends the refusals; what the
inbox holds is still there. `accepts_send` does not depend on it: the application may still
send. The firmware says false when its external flash did not answer at boot, and at the
first write of a mailbox item that fails (`bark-fw/README.md`, Mailbox, "Without the
external flash").

**The update** (spec "Updates over the mesh"). The core carries an image's pieces
and decides what to send and when; their bytes, the code that makes them, the flash
they wait in, the policy and the signature check are the driver's. In the simulator
the pieces carry no bytes and a block decodes when its count of distinct pieces is in.

- `UpdateStore::Holds(image)`: the image the node holds whole and has checked, the one
  it runs or one staged after its signature passed, with its version, block count, the
  pieces of its last block and its key; at boot and after each change. An image gathered
  and staged is held from its staging, and the driver keeps its blocks until the reboot,
  so that it serves what it holds. The core tells it in its heartbeats' section, but
  while it seeks another, and serves it (spec "Updates over the mesh").
- `offered()`: an image a relay that holds its block 0 named, above the version the node
  runs, the image it holds and the one it gathers, whose policy the driver has not yet
  given; one for each image the neighbour table keeps, which the core keeps until it is
  answered. The driver re-reads it after each call and answers each at once with
  `policy(image, takes, now)`, `takes` if its policy takes it; a policy takes no version
  the driver keeps among those given up. The core keeps the answer while the table keeps
  the image; the keys and the signatures stay out of the core. One that takes it may begin
  a seek at the core's next wakeup, which may then be `now`.
- `Action::Seek(image)`: the core seeks the image's table, block 0 (spec "Updates over
  the mesh", rule 1). It does so while an image the policy took is offered and no gather
  was fed within `update::fed_within`, each image a lease of its own at a time, and none
  for a lease after the oldest. A seek ends early only by the node's own state, once it
  runs, holds or gathers that version or a newer one, its policy takes it no more, or its
  table fails the proof; offers that lapse end it at its lease. The driver keeps block 0's pieces, three of
  247 B at most, in memory, those it kept if the image is the one it sought last, else
  none (`bark-image`, `pieces.rs`, `Table`). Once they are in it decodes them and checks
  the table (`check_proof`): the signed bytes' version and length, the signature of the
  key the image is named with, which it holds, that the table hash is that of the
  entries, and that the padding is zero. It answers `UpdateStore::Proof { image, ok }`
  at once, the check waiting on nothing, so a seek that has handed as many pieces as the
  table is made of waits for it at its lease. "At once" is bounded by the driver's other
  work: in the firmware by the staging of a whole image, about 6 s, and at boot by the
  running image's hash and, for an image on trial, by its trial, at most
  `update::heard_within`, 585.9 s; a `Proof` that comes after its seek ended is stale.
  A table that fails is dropped with its pieces, and the core ends the seek, so that a
  seek costs one signature's check at most; the next seek of the image starts from none.
  One that proves the driver keeps until its store begins it or another image is
  sought.
- `Action::Gather(image)`: the table of the image sought proved and the node still wants
  it, or a later seek of the image finds its table proven, in which case the core sends
  no `Seek`. The store begins the image with that table, in place of any gather, once it
  has read what a reset left (`Store::begin` answers `Begin::Opening` until then), so
  that a gather of the image it kept is resumed, not cleared, and the driver answers
  `UpdateStore::Gather { image, held }` as the store begins or resumes it, before it has
  cleared what it clears: pieces handed meanwhile are refused, as on the air. A
  `Gather` of the image the store gathers already is answered from the store; one of an
  image older than the store's is not answered. The core begins the gather only then; until
  then the seek goes on as it is, its section telling every piece of the table, so that
  no holder streams to it, and ends at its lease. A store that cannot take an image now,
  while a swap is asked, the running image is on trial or a phone's staging holds the
  slot, does not answer, nor does a driver that no longer holds that table proven; the
  core asks again at its next seek of the image.
- `UpdateStore::Gather { image, held }`: the store gathers the image and holds the blocks
  `held`, a bit each, block 0 among them, those past a block it lacks too
  (`Store::held`), so that the core takes no piece of a block the store holds. It comes
  in answer to `Action::Gather`, and at boot, unasked, for a gather the store kept and
  proved again from the table in its head, before the driver takes any ask. The driver
  tells it as the store begins or resumes a gather and its answers come in order, so it
  is what the store gathers now: the core takes it, asked or not, in place of any gather,
  ending a seek of the image and answering its ask of it. The driver begins no image
  older than the one its store gathers (an ask of one is not answered) and none no newer
  than what the node runs and holds, and the core does not take such a one, so the two
  name one image: at boot the store's kept gather, then each the store begins. A gather
  is fed by its beginning and by every piece it takes.
- `UpdateStore::Rejected(version)`: the image whole failed its check as it was staged, a
  verdict on the image: the core gathers it no more and no image of that version counts
  any more; the driver keeps the version among those given up. A staging that the flash
  or the node's state cut short is no verdict: the driver keeps the gather whole and
  stages it again, and tells the core nothing.
- `UpdateStore::Dropped(image)`: the store no longer gathers `image`: an image from a phone
  or over USB took its place in the staged slot, which the two share. The core ends that
  gather, and the version is not given up: the image may count and be sought again, from
  none. Of another image it changes nothing.
- Every answer names its image, and one the core no longer waits for is stale and changes
  nothing: a `Proof` that comes while the core has not handed all of the table's pieces
  of that image, after another image was sought, or a second one; a `Block` of another
  image than the one gathered.
- `Action::StorePiece(piece)`: keep this piece. The core hands each piece once: of
  block 0 of the image it seeks, which the driver keeps beside the store, until they are
  as many as the table is made of, and of every block the node lacks of its gather, of
  an image of at most 48 blocks, so the store holds at most a lane of 64 a block, 47
  lanes (`bark-image`, `pieces.rs`). When a block's pieces decode it answers
  `UpdateStore::Block { image, index, ok }`, `ok` if the block matched its entry; the
  core then takes no more of it, or takes its pieces again. Once every block has decoded
  the driver checks the image and says `Holds`.
- `Action::Serve(frame)`: transmit this piece frame as `Transmit`, after writing into
  it, from `wire::PIECE_HEADER_LEN` on, the bytes of the piece its header names, of
  the image the driver said it holds or of the one it gathers, a block it said
  decoded and passed; completes with `TxDone`. The driver holds the
  bytes, so the core needs no copy of a piece to send one, and a coded piece is
  made only when it goes. A piece the driver cannot fill in time it does not send,
  and still completes with `TxDone`: to the core it is a piece lost on the air.

- `AppEvent::Heard`: the first frame from another node since boot that decoded, a
  heartbeat, a DATA, an ACK, a piece or a status; once a boot. An image gathered over
  the mesh keeps itself only once it has heard a node, and the driver waits for this
  to confirm it (spec "Updates over the mesh", the install). `update::heard_within`
  is how long it waits, from its start.

- `UpdateStore::Reboot(step)`: how near the driver is to rebooting into an image it
  staged (spec "Updates over the mesh", the install). `Reboot::Soon`: it is about to
  reboot, and `accepts_send` is false; the node otherwise goes on as any node.
  `Reboot::Closing`, once the driver's wait for its phones is over: the node sends
  nothing but its ACKs and the attempt under way, and chooses nothing: it begins no
  hand-over and no further attempt of one (spec "Hand-over", step 6), and a hand-over
  it had begun stays queued; the driver places nothing more from the inbox.
  `Reboot::Off`: the power no longer allows the swap, and the node goes on as before,
  a hand-over it had left off among it.
  `reboot()` is the step last asked. `closed()` is when the driver may reset: closing,
  with no attempt of its own on the air or awaiting its ACK and no reply owed, at most
  498.5 ms after the close; the driver also waits there for its mailbox's write under
  way, at most 72 ms from the close, so that a message it confirms is not placed
  twice. DATA the node answers as at any time throughout.
  `held(now)` is every message the node then holds, each once, as `Held { dst_pos, dst_id,
  payload, notify, notice, hops, wrong, at }`: the same message after the reboot, as its long ID,
  `Held::msg_id()`, is `MsgId::of` the three, its notify bit, the counts it goes on from, and in `at` where it was, the application's own,
  a forward with its parent and its place in the send queue, or a message in the delivery
  queue or the inbox with its age, a return held for a sleepy parent with that parent
  (spec "Return to parent"); a notice queued or held for a sleepy parent is a `Held` too,
  `notice` its kind and the message it tells of, its other fields empty, `Held::msg_id()`
  the notice's own ID; one queued is routed by that message's kept record, and is not put
  back where the tables were not kept, one held names its parent in `at` (spec "Updates
  over the mesh", the install). `remembered(now)` is the neighbour table and the
  message records as `Kept` entries in the core's own encoding, and `kept_slot(now)` a relay's
  first slot strictly after `now` as `KeptSlot { after, channel }`, `after` the time from
  `now` to it, rounded up, a slot still pending at `now`, held by the close or late on a
  busy channel, stepped on by an interval and its channel by one, as its passing would; a burst moves no slot, so a relay in one gives it too; a sleepy node has none. The
  driver keeps them all.

  After the reboot, before the first event, the driver gives the time away once,
  `rebooted(away, slot, now)`, then
  each entry with `remember(&kept, now)` and each message with `put_back(&held, now)`,
  which age them by it (roadmap D180, D201). `Away { shorter, longer }` is the time from
  the taking to `now` at its two ends, `longer` an `Option`: measured, `m − e` and
  `m + e` with the time since the clock's start added; bounded, that time and the bound
  added to it; not known, `longer` none, and the driver erases the tables and gives back
  only the messages, which the core ages by the delivery TTL, so that none is taken as
  fresher than it is (spec "Updates over the mesh", the install, the time away). The
  shorter end is rounded down and the longer up. The core never learns where the
  driver's clock started. Every age takes the longer end. With the two ends no more than
  twice the slots' allowance apart, a relay puts the taking at `now` less the shorter end
  and the slot `after` past it, then steps the slot by whole heartbeat intervals, its
  channel one place each, to the first after its first event; and a sleepy node keeps its watches by
  its anchor's kept timing. Else a relay draws its first slot within an interval after
  `now` and a sleepy node listens for its anchor. Only durations cross the reboot, so no
  instant falls before the clock's epoch. The slots hold only for the same heartbeat
  interval and channel plan, so the stored layout changes with either.

  The firmware learns the time away from the board's clock chip (`node.md`), and waits
  for its reading before the core's first event. The
  simulator gives the two ends as a scenario chooses: measured, the true time away with
  an error drawn within a stated `e` on each side; bounded; or not known. `put_back` is
  false for the application's own message, which the driver offers again as
  `AppCommand::Send`, ahead of what is new. An instant before the clock's epoch cannot be
  put back, so a driver whose clock starts at its boot sets the epoch at least
  `remembered_within(config)`, the swap and the tables' write before the boot
  (`bark-fw/src/clock.rs`).

`bark-driver` asks its update's store's policy, `Updates::takes`, of each image
`offered()` names after a call, and hands the actions to the store, `Updates::seek`,
`Updates::gather`, `Updates::store_piece` and `Updates::serve`; the store's answers come
back from `Updates::told` as the commands themselves, which the driver delivers.
The firmware's application is `bark-fw/src/update/mesh.rs` (§5).

**A neighbour's status** (spec "Neighbour status"). `AppCommand::Ask { neighbour }` asks
a live neighbour for its status, once; the app sends one for each neighbour it shows when a
person opens or refreshes a map of them, and again for one that has not answered, never on
its own. The core ignores an ask of a node it does not know. An answer addressed to the node
comes back as `AppEvent::Status { from, status }`, at most once an ask and never if a frame
was lost. An ask or answer given up after its listen-before-talk checks is
`Trace::StatusGivenUp { to, answer }`, so a log tells a give-up from a frame lost on the
air. `AppCommand::Scan` asks who is in reach: the node begins a burst at once, unless
one runs, and the relays in reach answer it within 4 s (spec "Heartbeat", "The neighbour
map"); a burst its boot owes, as a relay's before its first heartbeat, goes then. When
no burst would begin, as the node has no position to send, its bucket cannot pay for a burst and
keep the reply reserve, or it flushes to turn sleepy, it changes nothing and emits
`AppEvent::ScanRefused(why)` in the same step, so that the driver can answer the
application's ask. A scan taken may still be given up as its first heartbeat would go,
if the bucket has paid for something meanwhile. The app sends it, for an empty write to Ask, when the person
refreshes the map, before its asks, which the core holds until the burst has run.
`Node::status(now)` is what the node itself tells when asked: what its screen shows, so a
driver draws its screen from it too. Two parts of it only the driver knows: the image
version, `NodeFacts::version`, set at build (0 in the simulator), which the heartbeats'
section also tells as the version run, and the battery, the last
`Platform::Battery` reading, which the core keeps. `Status::gathering` is the
image the core gathers, its version and blocks, the blocks held from the first and the
pieces of the next, all zero when none (roadmap D158). `bark-driver` takes the
application's ask as `Request::Ask`, and its scan as `Request::Scan`, and hands the
answer to `App::message`.

`AppEvent::Boot { relays, ends }` tells the application how the node's first rotation goes
(spec "Channel at boot", "Phone link"): at boot, with no relay known and when the rotation
ends; again when that end moves, as the power reported turns the node sleepy or relay; each time the node learns a relay in it, with the relays it knows; and once at its
end, `ends` then `None`, which waits until a burst that runs has run. A sleepy node's first
rotation ends at the first fixed relay it hears, or, when its boot begins a burst or a
burst runs, at the burst's end if it heard one by then, or at once when it resumes a
stored anchor.

`Action::Store(stored)` asks the driver to keep `stored` across a reboot, in place of
what it kept before (node.md "Implementation notes"). The core emits it once the power has been reported after a boot, as its role is not
known before, and then only when the state changes: the home channel, but a carried sleepy node's, the place a fixed
node stands, the carried flag, a fixed sleepy node's anchor, whether it is a relay, whether its
battery turned it sleepy, its battery readings' scale, the drains it learned, and the whole hours a relay has stood
still, up to 48. The driver hands the last one back in `NodeFacts::stored`
when it builds the core at the next boot; a fresh board has `None`. `Stored::record` lays
it out as 32 bytes with a checksum, and `Stored::from_record` takes back only a whole
record. The firmware appends records to one of two pages of flash (`bark-fw/src/store.rs`); the
simulator keeps the last one across a `restart` and drops it at a `wipe`.

## 5. What the driver must simulate or implement

| Driver obligation | Simulator | Firmware |
|---|---|---|
| Clock | event-heap time | embassy monotonic |
| Wakeup when `now >= next_wakeup()` | heap entry per core, lazily invalidated | one embassy timer |
| `Listen` | update the per-channel listener set | standby, frequency and receive, each only if the chip does not hold it already (`bark-driver/src/sx1262.rs`) |
| `Sniff` | receives a frame only if a window of the cycle, started at the `Sniff` and again after each frame it takes, holds four symbols of its preamble; the time is counted | SetRxDutyCycle(240, 14 952), or the periods for a longer probed delay, from STDBY_RC with that delay, the receive timer stopped at the header and not at the preamble, the receiver programmed for the long preamble; started again after each packet; the chip woken by NSS before any other command and its whole configuration sent again after (`bark-driver/src/sx1262.rs`) |
| `Lbt` | deaf for the preparation, the CAD's sampling and the return; the CAD's result from the reception model, the reading the dB sum at the node `rssi_dwell_us` into the sampling | standby, frequency, CAD; `GetRssiInst` four symbol periods in, less the offset measured at boot; the result read and cleared; frequency and receive with the short oscillator delay (`bark-driver/src/sx1262.rs`) |
| `Rssi` | on another channel deaf for retune, `RSSI_SETTLE`, read and retune back, dB-sum at the node | `GetRssiInst` `RSSI_SETTLE` after the receiver starts on the channel; on the resting channel the reading kept from its last start there (§3 rule 7) |
| `Transmit` | deaf for airtime, deliveries to hearers via the reception model | standby, frequency and packet parameters if they differ, the payload, transmit; then packet parameters and receive |
| `Received` | reception model | `rx` with CRC check |
| Transmit start (§3 rule 11) | the first phase of a transmission, `rx_to_tx_us`, `TX_START` itself; a simulator whose radio's turn to transmit lies outside the bound is not built (`Sim::new`, `RadioParams::check`) | performed as soon as the core has handled the event that asked for it, in the same step, whatever the event; the update's policy on an image the core offered, the GPS told a change of what it is to do, and the return to the resting channel, a retune of about 0.39 ms where that changed, come after the core has heard the transmission done (`bark-driver/src/lib.rs` `tell`). Between the core's `now` and the first symbol run: the rest of the core's handling, with the update store's seeks, gathers and pieces kept, which the piece served may need, 0.46 ms (0.37 to 0.55); the radio's preparation of the frame, 0.85 ms (0.64 to 1.34); the chip's turn to transmit and its ramp, 0.28 ms: 1.59 ms at the median, 1.39 to 1.94 ms, for 489 heartbeats of 13 to 28 bytes on four boards (2026-12-08). The step's trace lines, a bench build's only, each about 0.17 ms to format into the log (`bark-fw/README.md`, "Work beside the radio"), its messages to the application and what it keeps are held, in order, and done once the transmission has ended, before the core hears it done; a step with more than the 8 held does them all at once, as it comes to the ninth, so that none is lost. Other tasks may run at each await of the preparation, each for at most 250 µs, and interrupts at any time: neither is bounded here. A bench build logs `tx: asked_us=<n> began_us=<n> settx_us=<n> done_us=<n> air_us=<n>` on the core's clock for each frame (`bark_driver`'s `bench` feature) |
| Reception end (§3 rule 11) | `Received` at the frame's end on the node's own clock | `Received` at the clock read right after the radio's interrupt status showed the frame done, before its bytes are read (`bark-driver/src/sx1262.rs` `service`); later than the frame's end by the interrupt's latency and the status's read, and by however long the loop was elsewhere when the frame ended, in another step's work or in the node's work between steps (`bark-fw/src/node.rs` `run`): not bounded here. A frame the radio had ended and the driver not read when it left the receive is lost and counted (`leave_receive`, the `driver` line's `lost_move`, `lost_check`, `lost_tx`, `lost_sniff`), never told late |
| Seed | per-run seed → per-node stream | nRF RNG at boot |
| Power (§4), after the boot wakeup and at each change | the power the placement gives a node, or `[power]`'s process (`bark-sim/src/power.rs`) | VBUS detection: `USBREGSTATUS.VBUSDETECT`, read again at each POWER interrupt (`bark-fw/src/power.rs`) |
| Battery (§4), on battery | `[battery]`'s cells, read once a minute (`bark-sim/src/battery.rs`) | the SAADC on AIN2 behind the board's 2:1 divider, eight samples averaged, its offset calibrated before each reading (`bark-fw/parts/src/battery.rs`) |
| GPS (§4) | `Action::Locate` starts a search, one at or before now ends it; a fix after a hot or a cold start under the sky, none indoors for the share `[gps] no_sky`; `gps_tracks` read after each call, its time counted at the receiver's current, a walking relay handed a fix at each heartbeat while it holds; with `[gps] checks`, `fix_in_reach` asked of each fix (`bark-sim/src/gps.rs`, `sim.rs`) | `bark-driver` keeps the search's end and tells the application to rest, search or track after each call (`bark_driver::Gps`), ends a search at the first fix in reach, and asks `fix_in_reach` of each fix; the L76K's NMEA over UARTE1, its WAKEUP line high to run and low for standby, the UART off at rest (`bark-fw/src/gps.rs`) |
| Store (§4) | the last `Stored` per node, kept across `restart`, dropped at `wipe` | a log of records on one of two flash pages, `STORE`, that take turns, so a power cut leaves one whole, written after the step that asked, through the MPSL's flash timeslots (`bark-fw/src/store.rs`, `bark-fw/logic/src/store.rs`, `bark-image/src/layout.rs`) |
| Update (§4) | the policy takes every image offered; a piece kept is counted, and a block decodes at its count of pieces, a release's table proving it and a forged one never, the store beginning when the core asks; a piece's bytes are not written; a scenario's forger holds an image whose table proves nothing and streams it (`bark-sim/src/update.rs`) | `Holds` for the running image if the record's header is its version's and the slot hashes to it; the policy of `bark_image::policy`; a table sought in RAM and proved, the store begun with it when the core asks and once it is opened, then the pieces in the external flash's store, a step at a time; a piece served coded from the slot or the decoded blocks, or not sent if not filled within 372.8 ms; the image checked and staged as from the phone, and a reboot at a quiet moment; at its first boot the image confirms itself at `AppEvent::Heard`, or, with none within `update::heard_within` of its start, resets for the swap back, and the image back gives it up (`bark-fw/src/update/mesh.rs`, `update.rs` `trial`, `bark-fw/README.md` "Updates") |
| Notice (§4) | counted against the traffic model's texts, each by its tag (`bark-sim`) | each notice logged, and a phone's put in its Notices, the newest 48 for each paired record and for the guests together, in RAM, emptied by any reboot; a message given back for no way is put there too, as kind 0; the mailbox's replies set no notify bit, so none comes for them (`bark-fw/src/node.rs`, `bark-fw/src/ble/`) |
| Inbox (§4) | the application reads and confirms each message at once | the node keeps the oldest in its mailbox's ring and confirms it once its slot is written; the phones read their own from the ring (`bark-fw/src/node.rs`, spec "Phone link", Receiving) |
| Give-back (§4) | a tag for the traffic model's texts, the mailbox and what a node kept across a reboot; a text goes again for busy while young enough and for no neighbour, and ends for no way; a mailbox's reply and a kept message go again but for no way (`bark-sim/src/sim.rs`, `install.rs`) | a tag for each paired record, one for each guests' bit, the mailbox, the message carried across a reboot and the bench; a phone's busy or no neighbour is its Given back value, a record's kept in RAM across its links, a guest's on a guest's link of its bit and dropped with it; a phone's no way is put in its Notices (Notice, above); the mailbox's reply and the carried message go again but for no way; the bench's is logged (`bark-fw/logic/src/given_back.rs`, `bark-fw/src/node.rs`, `bark-fw/src/ble/`) |

## 6. Memory

`Node` holds its tables inline (node.md "Implementation notes"). Their sizes:

| Table | Entries × size | Total |
|---|---|---|
| Neighbours (spec "Neighbour table") | 64 × 128 B, and 4 × 12 B for the images their sections name | 8 304 B |
| Heard sleepy nodes (spec "Heard table") | 256 × 24 B | 6 176 B |
| Delivery queue (spec "Delivery queue") | 41 × 280 B | 11 496 B |
| Message records (spec "Message records") | 649 × 48 B | 31 160 B |
| Send queue (spec "Send queue") | (39 + 64) × 304 B | 31 336 B |
| Inbox (spec "Delivery queue", "Phone link") | 23 × 280 B | 6 448 B |
| Delivered window (spec "Delivery queue") | 41 × 16 B | 664 B |
| Duty budget (spec "Duty cycle cap") and busy estimate (spec "Busy estimate"), a histogram of readings for each channel | 16 B + 1 976 B | 1 992 B |
| **All** | | **97 576 B (95.3 KiB)** |

The send queue's 39 regular places follow from the duty bucket, and its 254 hop places,
numbered in a byte and taken at min(count, 254), keep overload from dropping messages
(spec "Send queue", roadmap D31); 64 of them can be held at once (roadmap D155). The records
hold the 546 messages a relay can handle in the 162.9 s a full send queue takes to drain at one
ban per place, plus the 103 the send queue
holds, whose records are never given up (spec "Message records"); a message waiting for a
refuser about to turn sleepy is not among them. The heard table's 256 are the sleepy nodes whose
beats a relay on a roof can decode at the design density (spec "Heard table"). The delivery queue's 41 places hold what
arrives in one delivery TTL for a full heard table (spec "Delivery queue"). The whole `Node` is
100 808 B (98.4 KiB) on a 64-bit host: the tables; in under 1 KiB around them, 1 016 B, the
medium access, the hand-over in flight, its owed reply with the DATA it takes (roadmap D93),
a neighbour's status asked or told, 16 B, with two marks in each neighbour's entry that fit
its padding (roadmap D157), and what it learns of its battery's drain, 16 B (spec "Sleepy
nodes"); and beside them its stored state as handed back and as last kept, 72 B, and what
else the reboot gave back, with the time away, 72 B, its burst and the answer it owes
another's, 56 B (spec "Heartbeat"), its GPS's latest reading and when it came, 8 B (spec
"Neighbour status"), and what it keeps of the update, 2 024 B, most of it a bit for each
piece of each block of a gather but its table and of the table sought, with 18 B of each
neighbour's entry for its heartbeats' section, when it was heard and how long it had told
the same, 2 B that fit the entry's padding (roadmap D247), and the four images the sections
name kept once in the table, 48 B (spec "Updates over the mesh"); its application's message waits in the send queue. Every board runs it, since every node may be a relay (spec "Nodes"; roadmap D278).
There is no fixed target;
the sizes follow from the design. The board's application has 255 KiB of RAM
(`bark-image/src/layout.rs`), 261 120 B. The node image leaves its call stack 41 672 B,
`bark-fw/scripts/uf2.py --stack` on the release build of 2026-12-19,
against a floor of 24 576 B (`bark-fw/README.md`, "Tasks and the stack"); the phone link's
Notices, outside the core, took 2 560 B of it, and the guests' bits with their second
advertisement 2 144 B (node.md "Implementation notes").
The tests in `tables/mod.rs` and `node/relay/tests.rs` fix each entry's size and bound
each table by its entries and the node outside its tables by 1 KiB; the totals above are
those that `sizes` prints, copied by hand (2026-12-14).

The relay is never built on the stack, which would not hold it:
`Node::reset(config, seed)` sets up a relay in place, as `Node::new` would have,
whatever it held before, emptying its large tables where they lie. A driver can keep
the relay in a static holding `Node::UNSET`, a relay with empty tables built at compile
time, or holding zero bytes, which are a valid relay and take no flash; the firmware
does the second. A constant in
`bark-fw/src/node.rs` stops the firmware building if zero bytes stop being a valid relay,
and a test in `bark-driver` checks that a relay reset in zeroed memory runs as a new one.
The simulator, on the host, uses `Node::new`.

`Action::Transmit` carries a 255-byte frame by value: drivers hold one
action at a time, and the core never allocates.

## 7. The wire formats

The specification lays out every frame (spec "Packet formats", "Positions on the wire",
"Node identity"), and `wire.rs`, `position.rs` and `ids.rs` encode them. What is the
implementation's own:

- A node ID: the firmware takes the low 48 bits of the chip's FICR DEVICEID, all of
  DEVICEID[0] and the low 16 bits of DEVICEID[1]; the simulator gives node `i` the ID
  `(i + 1) × 0x9E3779B97F4B` modulo 2⁴⁸, or one drawn from the run's seed
  (`ids = "random"`).
- A message's long ID is `MsgId`, made by `MsgId::of` in `ids.rs` and `Data::msg_id` on a
  decoded DATA; every call, event and trace names a message by it. The 32-bit ID that the
  ACK, the phone link and the mailbox carry is `WireId`, `MsgId::wire()`: a driver passes
  it to a phone, the flash or a log, and nothing turns it back into a message.
- The core writes the format byte, and keeps the formats each neighbour's heartbeat
  says in `Neighbour::formats`, by which `Neighbours::live` leaves out one that shares
  none. A driver sets none of them; the firmware reads each to show on its Neighbours
  page, and decides nothing by it.
- The core sets the map point flag from its own position's source and keeps each
  neighbour's in `Neighbour::map_point`.
- The firmware's bench frames put channel 15 in a heartbeat's first byte, which nodes
  reject (`wire::BENCH_FIRST`).
- A heartbeat's update section and its timing are fields of `wire::Heartbeat`, written
  and read with it; a refusal's wait is decoded by `budget::told`.
