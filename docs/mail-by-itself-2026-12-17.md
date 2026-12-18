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
*Roof* is the share of a channel's time taken at a roof relay by texts and mail, the mail
alone in brackets; a channel is usable to 43 % (spec "Capacity and sizing").

| | read | within 1 min | within 10 min | median wait | fetches a day | roof |
|---|---|---|---|---|---|---|
| the button, 10 times a day | 30 % | 0.4 % | 5 % | 31 min | 10 | 12.6 % (3.8) |
| the app fetches by itself, the home as today | 52 % | 0.5 % | 8 % | 31 min | 20 | 19.9 % (11.2) |
| **the proposal** | **95 %** | **66 %** | **84 %** | **9 s** | 14 | 21.2 % (12.8) |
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
figure already says so, 23 / (1 + f) texts a person a day with a share f through homes.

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
  district's runs had 14. In the walk and ride worlds the roofs take 60 to 76 % of a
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
| 1 minute | 93 % | 97 %, 6 min | 29, 67 | 66.5 % |
| by the answer time | 88 % | 84 %, 10 min | 23, 42 | 49.2 % |
| knowing | 94 % | 97 %, 5 min | 18, 33 | 48.5 % |

In the walk world the knowing app reads 96 % of a trip's mail, median 8 minutes, at
78.0 % of a roof, where the proposal takes 76.1 %; in the ride world 88 %, 20 minutes, at
79.1 % against 59.9 %.

- **The fetches are not wasted.** An app that knows fetches as often as the proposal
  does: at 23 texts a day, mail nearly always waits when a person arrives. What it gains
  is time, by not waiting ten minutes when it need not.
- **The cost is each mail's.** A text read through a home cost, besides its way to the
  home, 0.9 fetches, 0.9 summaries and 1.6 sendings of the item. The button takes a
  quarter of the channel only because it reads a quarter of the mail.
- **The ordinary day is over the limit** with every method that reads the mail: 48 to
  50 % of a roof's channel, where 43 % is usable. The texts alone take 16 to 18 % there,
  the mail twice that.
- **Following the answer time did not help** in this form: fewer read, as much spent.
- **Why the app fetched**, a 4 km² cut of the ordinary day: a new address 55 %, no answer
  to the last fetch within ten minutes 23 %, back in reach 15 %. A quarter of the fetches
  repeat one that got no answer; why so many get none is not yet known.

**Open.** A cheaper round: no summary when items follow, fewer items sent twice, and the
fetches that get no answer. And whether the design rate of texting can go through homes
at all when people move (spec "Open items", O29). Three of these were tried after the
approval (next section).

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
   correction.
4. The code the change reaches read, and its change planned: the home in
   `bark-app-layer/src/mailbox.rs`; the app's fetches and where a text goes in
   `bark-app/lib` (`messenger.dart`, `me.dart`, `sending.dart`, the conversation and
   settings screens); the simulator's homes on the real code.
5. Agents build, each in its own checkout; their work reviewed, then reviewed
   adversarially by others, before it lands.
6. The simulations run before anything reaches `main`; then the boards: a home, two
   carried nodes and a phone; then the roof unit and two people around the house.

### Step 1: the change

Points the proposal's tables left open are settled in the simplest honest way and
marked *settled here, for review*.

**The home** (`bark-app-layer`, spec "Mailbox"):

| | today | will be |
|---|---|---|
| an item that arrives for a record during its round | waits for the next fetch | takes the round's next free place and goes at once to the fetch's address, under the round's reply key and the fetch's recipient tag, as any reply, after the summary and the replies before it |
| an item that arrives once the round's 32 places are used, or while the record has no round | waits for the next fetch | the same |
| a round's places | 1 to 32, the batch's items counted from the round's newest item down through the record's marked items | 1 to the batch's count for the batch, newest first, as today; then, in the order they arrive, the items sent on |
| what the node keeps of a round | the number of its newest item, in RAM | the number of the item at each place, in RAM: 32 numbers for each of the 8 records, 1 KiB at 4 bytes a number |
| what a fetch confirms | the places that came, counted from the newest item down | the items whose numbers the round keeps at the places that came |
| the summary | the batch's count and the record's other marked items, as the fetch was taken | the same: items sent on later are in neither count |
| a round under a removed key, or forgotten | sends its summary alone | the same, and sends nothing on |
| a reboot of the home | forgets every round: RAM only | the same: nothing more is sent on until the next fetch, which the app's 6 hours bound (below) |
| a confirmation through Inbox of one of the record's items | forgets the round, as its places move | forgets the round, as the person then reads at their home and nothing need go on. *Settled here, for review*; the alternative is to keep the round, since places no longer move, and send copies to an address the person has left |
| the ring erases an item a round holds at a place | forgets nothing: places count from the newest | forgets nothing: that place confirms nothing |
| a reply given back busy or for no neighbour, or for no way | goes again; for no way does not | the same, for items sent on too |
| the packets, the link, the stored layout | | unchanged (below, "Versions") |

**The app**, away from home (`bark-app`, spec "Mailbox", When the app fetches):

| | today | will be |
|---|---|---|
| the phone's address | | the address of the node the phone is linked to, while that node's Status has an address (bit 5) and a live neighbour (`heard` above 0); none with no node linked, or a node that has no address or hears no one: the phone is then out of reach. A sleepy node's address carries its anchor's position, so a new anchor is a new address. *Settled here, for review*; the alternative counts only the link and the address, not `heard` |
| away from home | | linked to a node other than the home. At the home the app fetches nothing: Inbox reads the mail there |
| it fetches | when the person asks | (a) when the phone's address has been one for 10 minutes and the latest fetch to the home carried another, or none was sent; (b) when the phone has an address again after 10 minutes or more without one, and when the app starts, as the app keeps no time out of reach across a restart; (c) when a place of the latest round has not come 10 minutes after a later place came or after the summary counted it; (d) when 24 of the latest round's places have come; (e) when nothing has come from the home, summary or item, for 6 hours |
| (a) at first | | no fetch sent yet counts as a fetch from another address: a home is set at the home, and the first fetch comes 10 minutes after the phone settles elsewhere; a home given by its owner, set away from it, the same. *Settled here, for review* |
| (d), counted how | | the places of the latest round whose items the app has taken, the bits the next fetch names; the app cannot see the places the home has used. *Settled here, for review*; the alternative is the highest place that came |
| (c), precisely | | a place p of the latest round that has not come while a place above it has, or while p is within the summary's count; 10 minutes from when it first was so |
| a fetch with no answer | the person is told after 32 minutes | no reply of its round 10 minutes after the node took it: the app fetches again; then 20 and 40 minutes after each, then each hour. Any reply from the home starts the count again. While the phone is out of reach the count waits. *The reset settled here, for review* |
| fetches in the queue | one a press | at most one waits for its node; a reason to fetch while one waits does nothing. A fetch taken by the node and not answered is followed only by the retries or by (a) to (e). *Settled here, for review* |
| in the background | | the rules run while the app's process runs: whenever a node is linked or the app looks for one, under the app's foreground service (`bark-app/README.md`, "Notifications and the background link"). Android may delay a timer while the phone sleeps, as it delays the search's rounds; where Android ends the app, as phones not exempt from battery optimisation do after hours, nothing runs until it starts again, and the start counts as (b). Nothing more is promised |
| times across a restart of the app | | kept in RAM only: a restart counts as (b) |
| Fetch my mail | a button on the first screen and in a thread's bar | gone |
| Check now | | under Home node in Settings, away from home: a fetch at once; the line it shows after is today's button's: "No new mail", "N more at home", "No way found to your home", "Your home did not answer". Not offered at home. *Settled here, for review* |
| what the person sees about mail | the button's states | mail fetched shows and notifies as any text. Settings' Home node keeps today's line "Your home did not answer your last fetch." while the latest fetch has had no reply for 32 minutes, today's wait. Nothing else. *Settled here, for review*; the alternative is a notice on the first screen after a day without an answer |
| a text to someone | to the place they were last known at while that is under a minute old; older, the person is asked each time: there, or the home | the same under a minute; older, to the home their card names; with no home, to that place however old; with neither, they cannot be written to until they write |
| "under a minute old", precisely | the age of the newest message or card naming a place | unchanged, on this phone's clock: the place is the address of the contact's newest message or card that carries one, a message without an address keeping the place and moving its time; a message counts from its `sent` or from its arrival here if that is earlier, a card from its node time (roadmap D132, D162) |
| reactions and cards | to the home when there is a choice | the same |

### Step 2: the specification

- `docs/phone-link.md`, "Mailbox": the fetch's last sentence, "The answer" (items sent
  on, places, the numbers kept), "What came" (confirming by the numbers kept, what a
  round's forgetting stops, the ring), and a new paragraph, "When the app fetches".
- `docs/phone-link.md`, "The payload": where the app sends a text; the app makes no
  message by itself but its fetches.
- `docs/protocol.md`, "Capacity and sizing": the fetch rounds' share at 15 a day, the
  capacity figures from it, and the ordinary day's load over the usable share;
  "What the protocol omits": what a listener near a home learns; "Open items", O29.
- `docs/roadmap.md`: D315; D128 and D132 marked as replaced in part.

### Versions

Nothing is raised. Checked in the code on 2026-12-18:

- **Packets.** An item sent on is a form 4 or 5 reply, at a place 1 to 32, under the
  round's reply key and nonce, as the batch's are (`bark-app-layer/src/seal.rs`,
  `seal_item`; `mailbox.rs`, `next_of`); the summary is unchanged (`mailbox.rs`,
  `next_of`, `Summary`). The air format is untouched.
- **The phone link.** No characteristic changes: the app learns everything it needs
  from Status, Inbox and the replies it reads now. The link's version stays.
- **Stored layouts.** The places' numbers are in RAM only, as the round's newest number
  is now (`mailbox.rs`, `rounds`); the ring's slots and the record's last fetch
  (`docs/node.md`, the stored records) are unchanged. The app's stored state needs no
  new field: the times the rules measure are kept in RAM (step 1).
- **Older sides**: not required (above, "Older nodes and apps").

### The pages people read, once the app is built

They say what is built, so they change with the app, not now. The sentences that
change, and their new wording:

`site/manual.html`, "Your home node":

- The figure's caption, "Messages wait at your home. When you fetch, the request travels
  to your home and the messages come back to the node you are on. Your reply goes
  straight to the node your friend wrote from, and for the next minute so do their
  messages to you. After that they wait at your home again." becomes "Messages wait at
  your home. When your phone settles somewhere, it tells your home where you are, and
  your messages come to the node you are on, then new ones as they arrive. Your reply
  goes straight to the node your friend wrote from, and for the next minute so do their
  messages to you. After that they go through your home." The animation's label, which
  shows a request from the phone, changes with it.
- "Read your mail away from home: tap the inbox button, Fetch my mail. The request
  travels to your home and the messages travel back to the node you are on. This can
  take up to about half an hour on a large network; the button shows that it is
  waiting." becomes "Read your mail away from home: it comes by itself, about ten
  minutes after you stop somewhere. To ask at once: Settings, Home node, Check now."
- In "What the messages mean", "Your home did not answer your last fetch" stays, its
  help "The home is off or out of reach. Try again later; if it never answers, set
  another home." becomes "The home is off or out of reach. The app keeps asking; if it
  never answers, set another home."
- The same three in `site/sv/manual.html` and `site/uk/manual.html`, by hand.

`bark-app/README.md`:

- "Screens", Conversations: the passage from "With a home node, away from it, the inbox
  button in the bar, Fetch my mail, sends a fetch to it, which the app does only when
  asked" to "comes by itself", through Inbox" goes; in its place: "Away from the home,
  the app fetches the mail by itself (spec "Mailbox", When the app fetches); nothing on
  this screen is about fetching."
- "Screens", a thread: "The bar has Fetch my mail too, as on the first screen." goes.
- "Screens", Settings, Home node: a row **Check now**, away from the home, "Fetches your
  mail now.", with the lines the button gave.
- "Where a text goes": from "Older, the send button asks, for that text only" to "and
  still sends there." becomes "Older, it goes to their home; without a home, it goes
  where they were, however long ago, as nothing else is."
- The glossary's row "Fetch my mail | Hämta min post | Забрати мою пошту" becomes
  "Check now", with its two translations.
- "Notifications and the background link": a sentence that the app fetches by itself
  only while it runs, as above (step 1, in the background).

`docs/status.md`:

- "Open questions for the user": the item "Mail to a home waits for its owner's next
  fetch. ... take more of the channel than is usable." goes; the open cost moves to the
  item list as "D315 built: mail comes by itself; on an ordinary day of the city model it
  takes the busiest roofs over the usable share (spec "Open items", O29)."
