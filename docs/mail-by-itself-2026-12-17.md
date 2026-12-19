# Mail that comes by itself, 2026-12-17

**An approved change, roadmap D315.** The owner approved "The proposal" below on
2026-12-18: "OK - build it." Nothing under "Not proposed", nor the three trials of
2026-12-18 ("Three trials after the approval"), is part of it. The measurements that
led to it are kept. The change is made in the order `AGENTS.md` sets ("Changing the
protocol"), and each step is marked below as it is done ("The work"). Terms are the
specification's (`docs/phone-link.md`, "Mailbox"; `docs/protocol.md`, "Nodes").

## The problem

A person away from their home node gets the mail kept there only by pressing Fetch my
mail. On the first day release 54 was carried by two people, the one who was new to it
would not use it: nobody remembers to press a button for messages they do not know are
there. The rule that only a person's act fetches (roadmap D128, 2026-11-06) was made to
spare the channel. This note measures what the channel pays without it.

## The proposal

**The home sends new mail on as it arrives, to where the person's last fetch said they
are. The app fetches by itself when that place is out of date. The app chooses by itself
where a text goes.** No packet changes, nothing in the phone link, and no change to how
relays carry a message.

### The home

| | today | proposed |
|---|---|---|
| an item that arrives after a fetch | waits for the next fetch | takes the next free place in that fetch's round and goes at once |
| a round's places, 1 to 32 | counted from the round's newest item down | the home keeps the item's number at each place, in RAM: 32 × 4 bytes for each of 8 records, 1 KB |
| the round's end | a later fetch, a reboot, a change to the record | the same; and no more is sent in it once its places are used |
| what a fetch confirms | the places that came | the same |

An item is still kept until a fetch confirms it, so one lost on the way, or sent to a
place the person has left, goes again in the next round. The first draft also ended a
round when a reply was given back for no way. That happened to 6 to 12 replies in some
50 000 in the runs with travellers, so the rule is not proposed.

### The app, away from home

| | today | proposed |
|---|---|---|
| it fetches | when the person asks | when its node has had one address for 10 minutes and the last fetch named another; |
| | | when its node is back after 10 minutes or more out of reach; |
| | | when a place is missing in the round for 10 minutes; |
| | | when 24 of the round's 32 places are used; |
| | | when it has heard nothing from the home for 6 hours |
| a fetch with no answer | the person is told | again after 10, 20 and 40 minutes, then each hour |
| Fetch my mail | a button on the first screen | gone from it; "Check now" stays under Home node in Settings |
| a text to someone who wrote within the last minute | goes to where they are | the same |
| a text to someone who wrote earlier, with a home | the person is asked: there, or the home | goes to the home |

10 minutes is the delivery TTL, as long as the network keeps mail at an address. The 6
hours bound what no other rule sees: a home that rebooted, and a lost item that nothing
followed. They are a choice, not a measurement; they cost at most 4 fetches a day.

### Older nodes and apps

No older node or app needs to follow the change: release 54 has gone to nobody outside
the project, and the owner said on 2026-12-18 that compatibility is not required yet.
What a mixed bench would do, read in the code: release 54's app takes the mail sent on,
as it tests an item against its two latest rounds and not against the summary's count
(`messenger.dart`, `_item`; `me.dart`, `took`, `keptRounds`); a release 54 home answers
the new app's fetches as any, and sends nothing on.

## What was measured

The simulator, with people's homes, real mailboxes and real fetches, changed on the
branch `mail-sim`. Three seeds each; 4 km² of the city model, 762 relays and 2 857
people, 70 % with a home; 2 hours after the settle time. The texting is the design rate,
23 a person a day. *Read* counts texts sent to a home at least 10 minutes before the end.
*Roof* is the heard load at a roof relay of texts and mail, as a share of a channel's
time, the mail alone in brackets; a channel is usable to a heard load of G = 0.43, of
which heartbeats and beats take 0.026 (spec "Capacity and sizing").

**As built.** The rows and figures marked *as built* come from the code, not the trial:
the home's mailbox as built (`bark-app-layer/src/mailbox.rs`, on the branch `mail-home`),
which the simulator runs, and the app's rules as the simulator ports them there. They
are from this district, seeds 1 to 3; the ordinary day (below) on 4 km², seeds 1 to 3;
and the ordinary day on 16 km², seed 1. Home nodes stand up to 10 m from their person in
each direction, as in the trial. Every other figure in this note is the trial's, on the
branch `mail-sim`: the button, fetching after 1 minute, three times the texting, nodes
out of reach, the whole city model, the walk, ride and hike worlds, the yardsticks and
the three trials after the approval.

| | read | within 1 min | within 10 min | median wait | fetches a day | roof |
|---|---|---|---|---|---|---|
| the button, 10 times a day | 30 % | 0.4 % | 5 % | 31 min | 10 | 12.6 % (3.8) |
| the app fetches by itself, the home as today | 52 % | 0.5 % | 8 % | 31 min | 20 | 19.9 % (11.2) |
| **the proposal, as built** | **95 %** | **66 %** | **84 %** | **9 s** | 12 | 20.6 % (12.5) |
| the proposal, fetching after 1 minute at an address | 96 % | 69 % | 87 % | 8 s | 18 | 22.3 % (14.3) |

**Three times the texting**: the proposal reads 95 % and takes 46.2 % at a roof, just over
what is usable; the button reads 30 % and takes 27.8 %.

**Nodes out of reach a third of the time**, an hour at a time: the proposal reads 83 %,
half within a minute; the button reads 33 %.

**The whole city model**, 28 km² and 20 000 people, one seed, one settled hour:

| | read | within 1 min | within 10 min | median wait | fetches a day | roof |
|---|---|---|---|---|---|---|
| the button, 10 times a day | 18 % | 0.3 % | 5 % | 16 min | 10 | 16.3 % (3.5) |
| the app fetches by itself, the home as today | 25 % | 0.4 % | 6 % | 20 min | 18 | 25.6 % (11.9) |
| **the proposal** | **92 %** | **63 %** | **83 %** | **12 s** | 15 | 28.9 % (15.0) |

The run is an hour, so the button has had less time to read; the median is over the texts
that were read. At the design rate the proposal leaves the city 43 / 28.9 = 1.5 times
its load below what is usable, where the button, reading a fifth of the mail, leaves 2.6.
At 1.5 times the texting, one seed, it still reads 91 %, 61 % within a minute, and takes
39.2 % at a roof.

**The app alone is not worth it.** Without the home sending on, fetching by itself costs
nearly what the proposal does and still leaves a half hour's wait.

**The cost is the mail, not the method.** The button looks cheap because seven texts in
ten are not yet read. Mail crosses the network twice however it is fetched; the capacity
figure said so then, 23 / (1 + f) texts a person a day with a share f through homes; that
earlier model is replaced by the mail's measured cost (spec "Capacity and sizing").

**A sleepy node's battery**: it listens 139 s an hour, with the button 128 s.

### A text goes to the home after a minute

With a text going straight to a place up to 10 minutes old, 94.9 % of all texts reached
the home or the person; at 1 minute, 97.4 %, at the same load. Someone who has moved on
does not get a text sent to where they were, and nobody is told. With mail sent on, the
way through the home costs seconds.

## Not proposed

- **A count in each message of the time it waited in queues**, to set how often the app
  fetches: it costs bytes in every message, and the app can time its own fetches from
  question to answer.
- **Fetching after 1 minute at an address, or while on the move**: measured above.

## What it gives away

The home learns where a person is each time they settle, where today it learns it when
they press. A fetch is sealed, so others on the way do not read it.

## People who travel

The runs above have one person in five walking a kilometre and then staying an hour. The
user's worry was the person who gives the home their place and leaves before the mail
comes. Three harder worlds, 16 km², 11 400 people, one seed, two settled hours:

| world | who travels | a trip | between trips |
|---|---|---|---|
| walk | half the people | two walks, 31 minutes | 30 minutes |
| ride | half the people | five rides at 8 m/s, 18 minutes | 40 minutes |
| hike | a tenth of the people | walks without end | none |

Half of everybody on the move half the time is far more than a city's day. The worlds
are for seeing what travel costs, not how a city fares.

Each ran four ways: the button, ten times a day; the proposal; the proposal fetching
after 1 minute at an address; and the proposal with a fetch also every 5 minutes while
away from the last fetch's address and not settled. A text counts if it was sent to a
home in the first settled hour, so that it had an hour or more to be read. *Roof* is as
above.

**Texts sent while their reader was on a trip:**

| | read | within 10 min | median wait | read after arriving: median, 9 in 10 within | the traveller's fetches a day | roof, all |
|---|---|---|---|---|---|---|
| walk, the button | 27 % | 2 % | 50 min | 30 min, 69 min | 18 | 28.8 % |
| walk, **the proposal** | 83 % | 22 % | 26 min | 13 min, 41 min | 62 | 76.1 % |
| walk, 1 minute | 84 % | 40 % | 11 min | 0 min, 27 min | 152 | 96.9 % |
| walk, on the move | 84 % | 32 % | 16 min | 2 min, 31 min | 110 | 93.0 % |
| ride, the button | 24 % | 1 % | 47 min | 40 min, 71 min | 18 | 25.4 % |
| ride, **the proposal** | 83 % | 6 % | 31 min | 20 min, 53 min | 45 | 59.9 % |
| ride, 1 minute | 73 % | 10 % | 24 min | 13 min, 51 min | 133 | 98.1 % |
| ride, on the move | 81 % | 11 % | 24 min | 13 min, 46 min | 91 | 85.4 % |
| hike, the button | 26 % | 3 % | 39 min | | 18 | 17.9 % |
| hike, **the proposal** | 91 % | 31 % | 19 min | | 63 | 32.2 % |
| hike, 1 minute | 99 % | 77 % | 2 min | | 163 | 39.4 % |
| hike, on the move | 99 % | 60 % | 6 min | | 116 | 36.3 % |

**Texts to people who stay where they are**, in the same runs: the proposal reads 96 to
97 %, 56 to 66 % within a minute; the button reads 43 %.

What the runs say:

- **The worry holds.** Mail sent to a traveller mostly waits for the trip's end and then
  for the next fetch: after arriving, half have it within 13 to 20 minutes, and one in
  ten waits over 41 to 53. It is not lost, the home keeps it.
- **Fetching sooner or on the move is not the answer where the channel is full.** It
  doubles a traveller's fetches or more, takes the roofs past what they can carry, and in
  the ride world fewer texts are read, by travellers and by those who stay. Where there
  is room, the hike world, it reads nearly all of a traveller's mail in minutes.
- **A traveller is dear with the proposal as it stands.** Every stop of 10 minutes is a
  fetch, with its summary and the mail sent again: 45 to 62 fetches a day where the
  district's runs, as built, have 12. In the walk and ride worlds the roofs take 60 to 76 % of a
  channel, over the 43 % that is usable; the button takes 25 to 29 % there, as nodes in
  the street are heard widely. Mail sent on to a place already left is the smaller part:
  a text read took 3.3 replies where the button's took 2.7.

### An ordinary day, and two yardsticks

A fourth world: everyone walks, a trip of 31 minutes between stops of three hours, about
five trips in a waking day. And two more ways to fetch: **by the answer time**, the wait
at a new address 20 times the last fetch's time to its first reply, a minute at the
least; and **knowing**, an app that is told, as none can be, that mail waits at the home,
and fetches a minute after its address changed only then. The second is a yardstick: no
rule that fetches only when needed can cost less.

| the ordinary day | read, all | sent during a trip: read, median wait | fetches a day, at rest and travelling | roof |
|---|---|---|---|---|
| the button | 27 % | 33 %, 47 min | 18, 19 | 23.3 % |
| **the proposal** | 91 % | 93 %, 23 min | 25, 36 | 50.4 % |
| the proposal, as built | 90 % | | 24 in all | 54.0 % |
| 1 minute | 93 % | 97 %, 6 min | 29, 67 | 66.5 % |
| by the answer time | 88 % | 84 %, 10 min | 23, 42 | 49.2 % |
| knowing | 94 % | 97 %, 5 min | 18, 33 | 48.5 % |

As built, on 4 km² of the ordinary day, the proposal reads 93 %, 57 % within a minute and
78 % within 10 minutes, median wait 14 s, at 20 fetches a day and 30.0 % of a roof.

In the walk world the knowing app reads 96 % of a trip's mail, median 8 minutes, at
78.0 % of a roof, where the proposal takes 76.1 %; in the ride world 88 %, 20 minutes, at
79.1 % against 59.9 %.

- **The fetches are not wasted.** An app that knows fetches as often as the proposal
  does: at 23 texts a day, mail nearly always waits when a person arrives. What it gains
  is time, by not waiting ten minutes when it need not.
- **The cost is each mail's.** A text read through a home costs, besides its way to the
  home, 1.39 fetches, 1.38 summaries and 1.55 sendings of the item, as built on 16 km²;
  1.25, 1.24 and 1.41 on 4 km². The button takes a
  quarter of the channel only because it reads a quarter of the mail.
- **The ordinary day is over the limit** with every method that reads the mail: 48 to
  54 % of a roof's channel, where 43 % is usable. The texts alone take 16 to 18 % there,
  the mail twice that.
- **Following the answer time did not help** in this form: fewer read, as much spent.
- **Why the app fetched**, as built, on 4 km² of the ordinary day: a new address 59 %, no
  answer to the last fetch within ten minutes 31 %, back in reach 9 %. Nearly a third of
  the fetches repeat one that got no answer; why so many get none is not yet known.

**Open.** A cheaper round: no summary when items follow, fewer items sent twice, and the
fetches that get no answer, of which O30 asks why (spec "Open items"). And whether the design rate of
texting can go through homes at all when people move (O29). Of these, "no summary" was
tried after the approval, with two other ideas (next section).

## Three trials after the approval, 2026-12-18

Each on the ordinary day, 16 km², seed 1, against the approved change:

- **hand-on**: a relay that holds mail for a sleepy node hands it to the node's new
  anchor when it hears the node name another;
- **old-channel beat**: a node that takes a new anchor beats once on its old anchor's
  channel, so that the old anchor hands over what it holds;
- **no summary**: a round whose items follow sends no summary.

| | read | roof |
|---|---|---|
| the approved change | 91.0 % | 49.9 % |
| hand-on | 91.3 % | 50.7 % |
| no summary | 91.3 % | 49.5 % |
| old-channel beat | 90.6 % | 57.3 % |
| all three | 92.3 % | 51.8 % |

Together they gain about one point of mail read. The old relay heard only 7 to 16 % of
the node's beats after a change: the node had left it over a poor link. And a copy
stranded at a relay is waste, not loss, as the home keeps an item until a fetch
confirms it. None is taken.

## Found on the way: mail held by the wrong relay

A message to a sleepy node carries its anchor's position. A relay that **owns** that
position queues the message for the node's next beat, "whether or not it hears the node
now" (spec "Owner"). When that relay is not the anchor, it never hears the beat, and the
message stays there.

- Two relays at the very same position, to 0.6 m: certain, for a node anchored at the
  other. This is the bench's making: boards that ran a bench build have the desk's
  position built in, and three of them serve the house. No rule is proposed for it; the
  position is to be cleared from those boards.
- A relay within 50 m of the anchor that does not hear it and takes itself for the
  closest: about 1.7 % of mail to people in reach in the district's runs, this and other
  causes together. Open, to be looked at by itself.

## What the simulator does not show

- The phone's Bluetooth link to its node, and Android putting the app to sleep.
- A day: the runs are of hours, and the 6 hours' rule never acts in them.
- How people really move: the district's runs have one in five walking 1 km and staying
  an hour, and the travel worlds far more than a day has.


## The work

The steps of `AGENTS.md`, "Changing the protocol", each marked with its date when done.

1. The change as a list (below). *Done 2026-12-18.*
2. The specification changed to read as if written with the change (below, "The
   specification"). *Done 2026-12-18.*
3. Agents review the specification's change, each set to break it, apart from each
   other; their findings weighed and corrected, and reviewed again after a large
   correction. *First review and its corrections done 2026-12-18* (below, "Step 3").
4. The code the change reaches read, and its change planned: the home in
   `bark-app-layer/src/mailbox.rs` and the firmware's link events; the app's fetches
   and where a text goes in `bark-app/lib` (`messenger.dart`, `me.dart`,
   `sending.dart`, `decision.dart`, the conversation and settings screens); the
   simulator's homes on the real code.
5. Agents build, each in its own checkout; their work reviewed, then reviewed
   adversarially by others, before it lands.
6. The simulations run before anything reaches `main`; then the boards: a home, two
   carried nodes and a phone; then the roof unit and two people around the house.

### Step 1: the change

Points the proposal's tables left open are settled in the simplest honest way and
marked *settled here, for review*. Corrected after the first review (step 3).

**The home** (`bark-app-layer`, spec "Mailbox"):

| | today | will be |
|---|---|---|
| an item written for a record during its round | waits for the next fetch | takes the round's next free place and goes at once to the fetch's address, under the round's reply key and the fetch's recipient tag, as any reply, after the summary and the replies before it |
| an item written once the round's 32 places are used, or while the record has no round | waits for the next fetch | the same |
| a round's places | 1 to 32, the batch's items counted from the round's newest item down through the record's marked items | 1 to the batch's count for the batch, newest first, as today; then, in the order they are written, the items sent on |
| what the node keeps of a round | the number of its newest item, in RAM | the number of the item at each place, in RAM: 32 numbers of 3 bytes (`NUMBER_LEN`) for each of the 8 records, 768 bytes |
| what a fetch confirms | the places that came, counted from the newest item down | the items whose numbers the round keeps at the places that came |
| the summary | the batch's count and the record's other marked items, as the fetch was taken | the same: items sent on later are in neither count |
| a round under a removed key, or forgotten | sends its summary alone | the same, and sends nothing on |
| a reboot of the home, an install among them | forgets every round: RAM only | the same: nothing more is sent on until the next fetch, by the app's 6 hours at the latest |
| a phone links to the home whose record holds the record's key | nothing | forgets the round, and the rounds of every record with that key: the person is there and reads through Inbox. The firmware knows which records' phones are linked (`bark-fw/src/ble/node_side.rs`, `linked_records`; `bonds.rs`, `linked`), and the mailbox holds each record's key (`mailbox.rs`, `Person::key`) to compare |
| a confirmation through Inbox of one of the record's items | forgets the round, as its places move | forgets nothing: places no longer move |
| a person at their home as a guest, as after a restore or an unpairing | | no record's link: the round goes on, and what is sent on goes to the address they left and comes again in a later round. A guest's link carries only a 1-byte tag, which cannot name a record |
| the ring erases an item a round holds at a place | forgets nothing: places count from the newest | forgets nothing: that place confirms nothing |
| a reply given back busy or for no neighbour, or for no way | goes again; for no way does not | the same, for items sent on too |
| the packets, the link, the stored layout | | unchanged (below, "Versions") |

**The app**, away from home (`bark-app`, spec "Mailbox", When the app fetches):

| | today | will be |
|---|---|---|
| the node it uses | the node it is linked to | the same, or as a guest the public node of its latest errand; a guest's link is down between errands, once a minute (`bark-app/README.md`, "Screens", A guest's errand) |
| in reach | | the node it uses has an address and a live neighbour: Status bit 5, `heard` above 0. *Settled here, for review*; the alternative counts only the address |
| where its mail should go | | that node's address. It differs from another when its node ID does; for a sleepy node also when its position does; for a relay when its position moved more than 200 m, the carried radius less the allowance, so that the owner of the old position, within 50 m of it, is at most 250 m from the node, inside the 300 m indoor reach |
| the rounds it keeps | the 2 latest (`me.dart`, `keptRounds`) | 2: the live round, the newest under which a reply has come, which the home may still be sending on while a later fetch is lost; and its latest fetch's |
| it fetches | when the person asks | (a) when where its mail should go has not changed for 10 minutes and differs from the address its latest fetch named, the phone in reach; with no fetch sent, or after a link to its home, every address differs; (b) when the phone is in reach again after 10 minutes or more in which its node had no address or no live neighbour, or it used no node and found none, time apart from a node that stayed in the mesh not counting; (c) at a start, in reach, if its latest fetch's `sent` is 10 minutes old or more; (d) when a place of the live round has not yet come, 10 minutes after a higher place came or after a summary whose count includes it; (e) when 24 of the live round's places have come, once any of its items was new to the app; (f) when nothing has come from the home for 6 hours |
| (a) at first, and after home | | with no fetch sent, or after a link to the home, every address differs: the first fetch comes 10 minutes after the phone stops away from home. A node flipping between the fetch's address and another fetches nothing; between two others, once. A guest moving between public nodes is the same rule |
| a fetch with no reply | the person is told after 32 minutes | a new fetch, with a new `sent`, 10 minutes after the node took it; each later one 20, 40, then 60 minutes after the one before, then each hour; started again only by a reply to the latest fetch, not by a fetch made for another reason; waiting while out of reach. The person is told 32 minutes after the first fetch of an unanswered run |
| fetches in the queue | one a press | at most one its node has not taken; a reason to fetch meanwhile is ignored |
| in the background | | the rules run only while the app's process runs: whenever a node is linked or the app looks for one, under its foreground service (`bark-app/README.md`, "Notifications and the background link"). Android may delay a timer while the phone sleeps; where the phone has stopped the app, the mail waits at the home until the app next runs, and (c) then fetches. The specification says this once |
| times across a restart | | the timers are in RAM; the latest fetch's `sent` is stored already, and (c) reads it. No stored field is added |
| Fetch my mail | a button on the first screen and in a thread's bar | gone |
| Check now | | under Home node in Settings, away from home only, as at home the mail comes through Inbox: a fetch at once, telling what came as today's button does. *Settled here, for review* |
| what the person sees about mail | the button's states | mail fetched shows and notifies as any text; Settings' Home node keeps "Your home did not answer your last fetch." from 32 minutes after the first unanswered fetch. *Settled here, for review* |
| a text to someone | to the address they were last known at while that is under a minute old; older, the person is asked each time: there, or the home | the same under a minute; older, to the home their card names; with no home, to that address however old; with neither, they cannot be written to until they write |
| reactions and cards | to the home when there is a choice | the same |

### Step 2: the specification

- `docs/phone-link.md`, "Mailbox": "The answer" (items sent on, places, the numbers
  kept), "What came" (confirming by the numbers kept; what forgets a round), and two
  new paragraphs, "When the app fetches" and "Where a text goes".
- `docs/phone-link.md`, "The payload": the app makes no message by itself but its
  fetches.
- `docs/protocol.md`, "Capacity and sizing": the capacity of texts alone, the mail's
  measured cost, the design rate's fit; "Loads that come with events": the return
  after an outage; "What the protocol omits": what the home and a listener learn;
  "Open items", O29 and O30.
- `docs/roadmap.md`: D315; D128 and D132 marked superseded in part.

### Step 3: the first review, 2026-12-18

Two reviewers, one set to break the change, one to edit it hard. Each finding, and what
was done, all on 2026-12-18:

| finding | done |
|---|---|
| after a visit home the phone comes back to the same address and waits 6 hours; and a round outlived the homecoming, sending on to an address left | the home forgets a record's round when that record's phone links to it; the Inbox rule that ended a round is dropped, as places no longer move; a link to the home counts as no fetch sent |
| "one address" was not defined for a node whose position follows each fix | where the mail should go changes in three cases, the third with the carried radius, 250 m, derived from delivery: within it the owner of the old position hands a message to the node by its ID |
| a guest's link is down between errands | the node the phone uses is, as a guest, its latest errand's public node |
| a lost fetch left the live round unwatched | the rules on places watch the live round; the retry count starts again only on a reply to the latest fetch; the app keeps the answered round |
| a fetch at every start of the app | at a start only if the latest fetch is 10 minutes old, by its stored `sent` |
| the retries were unclear | each a new fetch with a new `sent`, each wait counted from the one before; the spec's bound on the way there and back, 32 minutes, stated with what an early retry costs; the person's line counts from the first unanswered fetch |
| 24 of 32 had no reason given | its reason and cost stated; a choice |
| two phones of one person can end each other's rounds; with the 24 places counted plainly they would fetch in turn for ever, as neither confirms anything | places count only with items new to the app; a missing place calls for a fetch only while a round takes over 10 minutes; each phone then fetches at most once in 10 minutes |
| the capacity's 0.12 for fetch rounds was a scaled residual | rewritten from the runs' split of the roof's load: texts alone fit 39.7 a user a day; with homes, 14 to 15; the design rate does not fit the dense city with 70 % homed (O29) |
| the row "a round of a mailbox fetch" double-counted the mail | removed; the return of a district after an outage added, with what bounds it |
| privacy: the home learns each address | said in "What the protocol omits" |
| repetitions, words, order | the editor's ten rewrites taken; "where a text goes" moved after "When the app fetches"; "address" for where a contact was, "place" for a round's slot; "settle" replaced; O29 a question, O30 its own item; D128 and D132 "superseded in part"; RAM 768 bytes at 3-byte numbers |

### Step 3: the second review, 2026-12-18

One reviewer read the corrected change fresh. Each finding, and what was done, on
2026-12-18:

| finding | done |
|---|---|
| a second phone of the person, another record with the same key, linking at home did not end the round, which opens under the first record | a link forgets the rounds of every record that holds the linked record's key |
| the address rule could flap, and "new" was unclear | (a) restated: differs, for 10 minutes on end, from the address the latest fetch named; with no fetch, or after a link home, every address differs. A node flipping back to the fetch's address fetches nothing |
| the rule as restated fetched every 10 minutes while a person kept moving through new relays (found by the reviewer of the app's code: 30 fetches in 6 hours, each naming an address about to be left) | the owner, 2026-12-18: "we want to wait until we haven't moved for 10 minutes". (a) is: has not changed for 10 minutes and differs from the address the latest fetch named. A node that keeps changing between relays without resting 10 minutes at one waits for a rest, or the 6 hours |
| reactions and cards had a rule of their own for where they go | one rule for everything a person sends a contact (2026-12-18) |
| the tolerance, 250 m from an owner up to 50 m off, put the node at the 300 m indoor reach, with no margin; and a sleepy node with no anchor was claimed as a relay | a relay's move counts beyond 200 m, the carried radius less the allowance, leaving 50 m; for a sleepy node any change of its address counts |
| counting only new items let a round that mixes old and new fall short of 24 | once any item of the live round was new, every place that has come counts; the cost for two phones stated: each may fetch once in 10 minutes while both are away |
| (b) counted time apart from a node that stayed in the mesh | only time the node reported no address or neighbour, or no node was found, counts; after time apart the app cannot tell, and counts none |
| the missing place's 10 minutes was said to follow from the delivery TTL | a choice; the reply may take up to 32 minutes, and a late one still opens |
| Check now and the background were not in the specification | both stated once in "When the app fetches" |
| the live round's sentence, and whether another fetch resets the retries | reworded; it does not |
| the two-phones cost said twice | said in "When the app fetches", referred to from "What came" |
| the capacity left out m = 2.24; the button's 0.23 lacked the standing load; fetches a day were of one world | all three m used, 12 to 15 texts a user a day, 0.65 to 0.78 at a roof; 0.26; each fetch count with its world |

### Step 3: the owner on the rate, 2026-12-18

The owner: "We will adjust the design rate to what the city sim can handle - we don't
need to support a certain rate, we need to know what rate we can support." Done on
2026-12-18: spec "Capacity and sizing" gives the rate as a result, about 40 texts a user a
day sent straight and 12 to 15 with 70 % of users homed and people moving; the delivery
queue and a sleepy node's current say the 23 a day they were sized or measured at; O29
asks how the rate carried with homes can be raised; D315 no longer says a rate does not
fit. No rule changed.

### Versions

Nothing is raised. Checked in the code on 2026-12-18:

- **Packets.** An item sent on is a form 4 or 5 reply, at a place 1 to 32, under the
  round's reply key and nonce, as the batch's are (`bark-app-layer/src/seal.rs`,
  `seal_item`; `mailbox.rs`, `next_of`); the summary is unchanged. The air format is
  untouched.
- **The phone link.** No characteristic changes: the app learns what it needs from
  Status, Inbox and the replies. The home learns of its records' links inside the
  firmware. The link's version stays.
- **Stored layouts.** The places' numbers are in RAM only, as the round's newest number
  is now (`mailbox.rs`, `rounds`); the ring's slots and the record's last fetch are
  unchanged. The app's stored state gains no field.
- **Older sides**: not required (above, "Older nodes and apps").

### A question for the app's plan

Which node the app uses at home when the person's pocket node and their home are both in
Bluetooth reach. In the code (`bark-app/README.md`, "Screens", the search; `lib/decision.dart`, `chooseNode`):
not linked, it links to the home first among nodes heard at −85 dBm or above; linked to
another paired node by the search, it scans for the home once a minute and moves to it
when it hears it at −85 dBm or above and nothing on the link would be cut. So the
phone stays on the pocket node at home only while the home is heard below −85 dBm, or
when the person tapped the pocket node. Then the app is away from home, fetches, and the
home sends each item over the air to the pocket node, which reaches the person; it
costs air, not mail. Whether to treat the home in Bluetooth reach as at home is for the
plan.

### The pages people read, once the app is built

They say what is built, so they change with the app, not now. The sentences that
change, and their new wording:

`site/manual.html`:

- "Home node: a relay that keeps your messages until you fetch them." becomes "Home
  node: a relay that keeps your messages and sends them to wherever you are."
- "Your home node", the figure's caption, "Messages wait at your home. When you fetch,
  the request travels to your home and the messages come back to the node you are on.
  Your reply goes straight to the node your friend wrote from, and for the next minute so
  do their messages to you. After that they wait at your home again." becomes "Messages
  wait at your home. When you stop somewhere, your phone tells your home where you are,
  and your messages come to the node you are on, then new ones as they arrive. Your
  reply goes straight to the node your friend wrote from, and for the next minute so do
  their messages to you. After that they go through your home." The animation's label
  changes with it.
- "Read your mail away from home: tap the inbox button, Fetch my mail. The request
  travels to your home and the messages travel back to the node you are on. This can
  take up to about half an hour on a large network; the button shows that it is
  waiting." becomes "Read your mail away from home: it comes by itself, about ten
  minutes after you stop somewhere. To ask at once: Settings, Home node, Check now."
- "Privacy and limits": "Someone listening near your home node may work out that your
  mail passes through it." becomes "Your home node learns each place you stop at, and
  someone listening near it may work out that your mail passes through it."
- "What the messages mean": the help for "Your home did not answer your last fetch",
  "The home is off or out of reach. Try again later; if it never answers, set another
  home.", becomes "The home is off or out of reach. The app keeps asking; if it never
  answers, set another home."
- The same five in `site/sv/manual.html` and `site/uk/manual.html`, by hand.

`bark-app/README.md`:

- "Words", Home node: "and the person fetches their mail from it, when they ask,
  to the node they are connected to" becomes "and sends their mail on to the node they
  use, which the app tells it by itself".
- "Screens", Conversations: the passage from "With a home node, away from it, the inbox
  button in the bar, Fetch my mail" to "comes by itself", through Inbox" goes; in its
  place: "Away from the home, the app fetches the mail by itself (spec "Mailbox", When
  the app fetches); nothing on this screen is about fetching."
- "Screens", a thread: "The bar has Fetch my mail too, as on the first screen." goes.
- "Screens", Settings, Home node: a row **Check now**, away from the home, "Fetches your
  mail now.", with the lines the button gave.
- The owner's commands (around line 1436): "and **Fetch my mail** says "Fetch waits for
  a node"" goes.
- The identity file (around line 1591): "and **Fetch my mail** from any other node brings
  them" becomes "and they come to any other node by themselves".
- "Where a text goes": from "Older, the send button asks, for that text only" to "and
  still sends there." becomes "Older, it goes to their home; without a home, it goes
  where they were, however long ago, as nothing else is."
- "Languages": the row "Fetch my mail | Hämta min post | Забрати мою пошту" becomes
  "Check now", with its two translations.
- "Notifications and the background link": a sentence that the app fetches by itself
  only while it runs (step 1, in the background).
- The bench steps around lines 1811, 2005, 2051 and 2055: **Fetch my mail** becomes
  **Check now** under Home node, or a wait of ten minutes away from the home; line 2051's
  "during an errand at A the bar has no **Fetch my mail**, as the mail comes by itself"
  goes.

`docs/status.md`:

- "Open questions for the user": the item "Mail to a home waits for its owner's next
  fetch. ... take more of the channel than is usable." goes; in the list of what is
  built: "D315: mail comes by itself; with people moving it takes the dense city over
  its usable share (spec "Open items", O29)."

### Step 4: the home's code

Planned 2026-12-18 from a reading of `bark-app-layer/src/mailbox.rs`, `command.rs`,
`seal.rs`, the firmware's `mailbox.rs`, `phones.rs`, `ble/node_side.rs`, `ble/state.rs`,
`ble/serving.rs`, `ble/values.rs`, `ble/writes.rs`, and the simulator's `homes.rs` and
`app.rs`.

**Where the code differs from the specification** ("Mailbox"), and what is done:

| the specification | the code today | done |
|---|---|---|
| items written during a round take the next places and go at once | wait for the next fetch | built |
| the number of the item at each place kept in RAM | the round's newest and oldest numbers; places counted down through the marked items | built: a round keeps its places' numbers |
| a fetch confirms the items kept at the places it names | counts places down from the round's newest item | built |
| a link by a phone whose record holds the record's key forgets the rounds of every record with that key | nothing | built: `Mailbox::linked`, called by the firmware when a record's phone links |
| a confirmation through Inbox forgets nothing | forgets the round | removed |
| a fetch under a removed key sends nothing on | (nothing was sent on) | its round takes no places |
| the ring's erasure: a place whose item was erased confirms nothing, and an item erased before its reply leaves its place empty | places did not move, as they counted from the newest | kept, now by number |
| forgetting is listed: a reboot, a link, a change to the record | also every round at any flash op that failed, as a mark read again moved places | replaced: places no longer move with marks; an item whose write failed, and so is no item, leaves the places it held empty, as its number may be given again |
| a summary given back goes again | sealed again from the round, whose counts a forgetting changes, and whose owner's bit follows the record | a summary once sealed goes again as it was, as its nonce is the round's and place 0: a second plaintext under one nonce would give away both. Its counts and owner's bit are kept from the first sealing, and a round forgotten after it says the items it no longer sends; the app's rule on a missing place then fetches. "A round forgotten before its summary went" is read as before it was first sealed |

**The shape.** `Reply` and `rounds` become one `Round` for each record, kept until its
record's next fetch or a forgetting:

- the fetch's key, `sent`, address and recipient tag, the summary's counts and command as
  today;
- `places: [[u8; NUMBER_LEN]; MAX_REPLIES]`, the number at each place, 0 for an empty
  place; `used`, the places given; `handed`, the places whose replies have been handed to
  the core, in order; `open`, whether items written take places (not under a removed key,
  not once forgotten);
- `owner`, the summary's owner's bit once first sealed.

`take` confirms the round named, then gives the batch places 1 to its count, newest
first (`marked` returns their numbers); `arrive` gives an item written with a record's bit
the next place of that record's open round while one is free; `next_of` sends the summary,
then each place from `handed` + 1 to `used` whose item the ring still holds marked; a reply
given back makes its place the next again (`handed` steps back; it is always the last
handed, as the mailbox follows one reply at a time), so `again` goes. `confirm` clears the
bits of the numbers at the named places, if the round named is the record's round and it
is not forgotten. `forget` empties the places and closes the round; a summary not yet
handed over goes alone, as today. `linked(i)` forgets the rounds of every record whose key,
a home's or removed, is record `i`'s. `clear` (Inbox) no longer forgets. `op_done` with a
failure no longer forgets every round: `failed` empties the places of an item that is no
item.

RAM: 32 × 3 bytes of places for each of the 8 records, 768 bytes, asserted in the crate;
the round's newest and oldest numbers (64 bytes) and the place counter go. Built: the
node image's static RAM grew by 544 bytes, 214 200 to 214 744, and its flash by 256 bytes,
497 248 to 497 504, 33 blocks of the 40 budgeted.

**The firmware.** `ble::phones_moved` already sees each change of the records whose phones
are linked; it hands the mailbox each record whose phone has just linked
(`Mailbox::linked`), outside the link's lock. A Home write that moves a link to the record
that holds its key (`ble/writes.rs`) calls it too.

**Tests** (`bark-app-layer/src/tests.rs`, `mod mailbox`): an item written in a round goes at
the next place; one sent on and lost comes in the next round; one sent on is confirmed by
the next fetch's places; a fetch that crosses items in flight; a stale or repeated fetch
ends no round; 32 places used and more items waiting for the next fetch; the ring erasing
an item whose place is kept; a reboot mid-round; a link by the record's phone, and by a
second record with the same key, ending the round; a removed key sending nothing on; the
owner's commands running with items sent on; a place sealed once a round, whatever is given
back or forgotten. Tests that encoded the old rules (an item after a fetch waits; an Inbox
confirmation forgets) are rewritten to the new ones.

**The simulator.** `bark-sim/src/homes.rs` keeps running the real mailbox, which now sends
on. Ported from the trial on `mail-sim`, as code to stay: the app's fetches by "When the app
fetches" (the address rule with the 200 m relay tolerance, back in reach, a missing place, 24
places, 6 hours, the retries, one fetch at a time), the live round and the latest fetch's
round as the rounds the app keeps; a trip of several walks (`[movement] walks_per_trip`,
with a short pause between); and summary lines for the mail read, its waits and the load at a roof.
`[homes_of_people]` keeps `fetch_every_s` for a person's own fetches, 0 for none, and gains
`app`, the app's own fetches, so that a run of the button alone, or with no mail, can still
be made. `app` is off unless a file sets it, so that the scenarios in `scenarios/`, which
say their people fetch ten times a day, run as they say; turning it on there is a choice
for the owner. The simulated app looks at its node's status once a minute, a bound on the
rules' delay beside their minutes; a reason met while a fetch waits is dropped, as the
specification says, and each reason acts once for the event that makes it: places missing
together call for one fetch.
Not ported: the trial's switches and logs, the twin relay, hand-on, farewell, no summary,
the 1-minute and on-the-move fetches, and the app that knows.

A home node placed for people (`[homes_of_people] people_per_node`) stands up to 10 m from
the person it is placed by in each direction (`home_node_off_m`), as the trial placed it:
no two real nodes share coordinates to a position's resolution, and two relays at one
position are a bench's making (Found on the way). Placed on the person's very spot, as the
simulator did before, about 50 more people in the district's runs never had a reply: the
relay at their node's position, not their anchor, owned the replies. The scenarios in
`scenarios/` with home nodes, 14 of them, change by it; and every scenario with homes
changes by the sending on, the app off: in `review-s4-small` the mail read through a fetch
went from 16.2 % to 39.6 %.

### Step 4: the app's code

Planned 2026-12-18 from a reading of `bark-app/lib` and its tests; corrected below
where building taught otherwise.

**One class decides when to fetch**, `FetchRules` in `lib/fetch_rules.dart`: no
timers, no widgets, no radio; two clocks passed in, a monotonic one for every wait
and the wall clock only to date the latest fetch's `sent` at a start (one ahead of it
counts as now). It is told:

| event | from |
|---|---|
| `start(latest, to, answered, taken, live)`: the latest fetch's `sent`, the address it named, whether a reply came and its node took it, the live round kept | the app's load: `me.json`'s rounds, the fetch kept in `bark.json`, opened with the mailbox key to read its address, so nothing new is stored |
| `uses(node)`: the node the phone uses, its ID, position or none, sleepy, `heard` above 0, whether it is the home and the link a paired one; or none | each Status while linked; between a guest's errands the errand node's last Status, while the search still counts it in use (`Links.guestHere`); none otherwise |
| `fetched(round, to)` | every fetch to the home: by itself, Check now, an owner's command |
| `taken(round)` | the node took it (`Sending`) |
| `reply(round, place, items, fresh)` | a summary with its count, or an item with its place and whether it was new to the app (`Messenger`) |

and answers `due()`, the reason to fetch now or none; `ignore()`, after a reason that
came while a fetch waits untaken; `nextAt`, when an answer may next change;
`silent`, 32 minutes since the first fetch of an unanswered run; `live`, the live
round. It holds in RAM: the address the latest fetch named (none after a paired link
to the home, so every address differs), where the mail should go at the start of the
current rest and since when it has not changed (each change, by the rule's own
"differs", starts the rest anew; a relay's drift is measured from the rest's start),
the time out of reach (counted from the start when the first word after it is out of
reach) since the phone was last in reach and the node it was
on, the start's flag, the live round's places with when each became known to be used,
whether an item of it was new, when anything last came from the home (the six hours
count from it alone; a fetch, or an ignore of their call, at or after their end answers
it), the take of the latest fetch and the count of the unanswered run. Each row of "When the app fetches"
is one rule of `due()`, in the table's order, after "linked to the home: nothing" and
"not in reach: nothing".

**The mailbox drives it** (`lib/mailbox.dart`): it feeds the events, keeps one timer
at `nextAt`, and on `due()` fetches from the node in use, or ignores the reason while
a fetch waits untaken (`Sending`: queued, being written or given back to go again).
Between a guest's errands the reason waits for the errand, which already calls the
mailbox before it leaves (`sendFetch`, until now `sendQueuedFetch`). A home changed
starts the rules afresh. Built so; the rules also take `ignore(why)` per reason, and
`silent` wakes the timer so that Settings' line comes on time.

**What else changes:**

- `Me.fetched` keeps the latest fetch's round and the live round, or, when they are
  one, the round before as now.
- A fetch's news is the mailbox's, said only for Check now and the owner's commands:
  "No new mail" when its summary says nothing is new, "No way found to your home"
  when it is given back so. A fetch the app makes by itself says nothing; the mail
  it brings notifies as any text. `Sending.fetchAnswered` only marks a fetch answered.
- The fetches no kept round names leave the queue, as the app now makes several a
  day and `bark.json` would keep each.
- `Contact.toward(now)` replaces `towards` and `unasked`: there while under a minute
  old, else the home, else there however old, else none. Reactions, cards and a home
  given go by the same rule (corrected after review; first built to the home whenever
  the card names one).
- **Screens.** The fetch button leaves the first screen and the thread's bar. Its
  telling of news stays, as `MailNews`, on those screens and on Settings. Settings'
  Home node, away from the home: **Check now**, off with a line while a fetch waits
  for a node, to be sent, or for its answer with the time left; "Your home did not
  answer your last fetch." from `silent`. The thread's question where a text goes,
  and its dialog for an old address, go.
- **Removed**: `FetchButton`, the dialog and its strings (`threadSendTo`,
  `threadLastSeenThere`, `threadWhereWas`, `threadThereHow`, `threadTheirHome`,
  `threadHomeHow`), `commonFetch`, `commonFetchQueued`, `commonFetchFailed`,
  `sessionMoreAtHome`, `mailboxNoHomeToFetch`, `mailboxHomeNoAnswer`, and the tests
  of the button and the question. As built, `mailboxAtHome` and `mailboxStillWaiting`
  stay, as Check now may still meet the home or an untaken fetch between a screen's
  build and the press; `commonFetchToGo` and `commonFetchWaiting` are Settings' lines
  under Check now, renamed `homeCheckToGo` and `homeCheckWaiting`; with no node, the
  line is `mailboxFetchQueued`. After review, the lines that named "your fetch", which
  the person never made, say "Waiting to ask your home" (`homeCheckToGo`, with
  `homeCheckOtherToGo` for a fetch to a home tried or left) and "Your home has not
  answered for half an hour." (`homeSilent`). `me.json`'s `fetchQueued` and `remaining` stay: Check
  now with no node queues as the button did, and Debug shows the count.
- As corrected after review (2026-12-18): the rules own the live round, which a
  link to the home ends, and `Messenger.fetch` is given it; `Me.rounds.first` stays the
  truth of the latest round across starts, and `Sending` keeps a take's wall-clock
  time for the wait it shows, beside the rules' monotonic one. Check now goes through
  `sendFetch`, the one path that fetches. A fetch awaiting its answer is no longer
  in flight (`Session.inFlight`): it does not keep the phone off its home, and one
  the node has not taken is dropped on the home's link (`Sending.fetchNeedless`).
  Everything a person sends, texts, reactions, cards and a home given, goes by
  `Contact.toward(now)`; a card's link time counts no later than its arrival.
- On the phone the monotonic clock is CLOCK_BOOTTIME (`lib/boot_clock.dart`), as a
  Stopwatch stops while the phone sleeps; no timer runs then either, so every event
  from the link, and the app coming to the front, asks the rules and re-arms their
  timer. On the owner's word an inexact alarm (`setAndAllowWhileIdle`,
  `ELAPSED_REALTIME_WAKEUP`) at the rules' next time wakes the phone too, while the
  service runs and a home away from it is set; `WakeReceiver.kt` calls the session,
  which fetches if due, under a wake lock of at most 30 s. Corrected after a phone
  away from its home, a guest of public nodes, fetched nothing by itself in 18 minutes
  with the screen off (2026-12-18): each errand took the strongest public node, two in
  reach took turns, and every change of node began the 10 minutes' rest anew; and a
  wake with no link up fetched nothing, the search's timers not running while the
  phone slept. Now an errand keeps to the public node of the last until two rounds in
  a row have not heard it usable, as for the paired nodes (`chooseNode`,
  `missesGuest`; on the phone, one scan that missed it just after an errand had moved
  the phone again), a fetch due counts as something to send, and a wake
  with one due and no link runs a round and waits for its errand
  (`Links.roundNow`), under a wake lock of at most a minute (`WakeReceiver.kt`).
  On the owner's word the same day, while the search runs with no link up, the one
  alarm also comes for a round at most 10 minutes (`settle`) ahead while a public node
  is in use, and by the retry's steps (10, 20, 40, 60 minutes) while none is, so that
  mail left in the node's inbox is read and notified with the screen off
  (`Mailbox._lookAt`).
- Help and lines that said the person fetches (`homeHelp`, `connectionPairedHome`,
  `receivedMailboxHelp`) say the mail comes by itself, about ten minutes after a stop.

**Tests.** `test/fetch_rules_test.dart`, the rules on a fake clock, one group a row of
the table and one each for the retries, the hold, the rounds kept, home and guest;
`test/contacts_test.dart`, where a text goes at 59 and 61 s, with and without a home,
a message without an address and mail fetched late; `test/screens_test.dart`, no
fetch button on either bar, Check now away and not at home, its answers.

**The home in Bluetooth reach.** Not linked, the search takes the home first among
nodes heard at −85 dBm or above; linked to another paired node, it scans for the home
once a minute and moves when it hears it so, unless something is in flight
(`Session.inFlight`; as built after review, a fetch awaiting its answer is not among
them). So a person with a pocket node at home is on the home, fetches nothing and
reads through Inbox, unless the home is heard weakly; then the app is away, fetches,
and the home sends each item over the air to the pocket node. No rule is added for
it.
