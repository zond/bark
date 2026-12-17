# Mail that comes by itself, 2026-12-17

**A proposal. Nothing here is built or decided.** Terms are the specification's
(`docs/phone-link.md`, "Mailbox"; `docs/protocol.md`, "Nodes").

## The problem

A person away from their home node gets the mail kept there only by pressing Fetch my
mail. On the first day release 54 was carried by two people, the one who was new to it
would not use it: nobody remembers to press a button for messages they do not know are
there. The rule that only a person's act fetches (roadmap D128, 2026-11-06) was made to
spare the channel. This note measures what the channel pays without it.

## The proposal

**The home sends new mail on as it arrives, to where the person's last fetch said they
are. The app fetches by itself when that place is out of date. The app chooses by itself
where a text goes.** No packet changes, and nothing in the phone link.

### The home

| | today | proposed |
|---|---|---|
| an item that arrives after a fetch | waits for the next fetch | takes the next free place in that fetch's round and goes at once |
| a round's places, 1 to 32 | counted from the round's newest item down | the home keeps the item's number at each place, in RAM: 32 × 4 bytes for each of 8 records, 1 KB |
| the round's end | a later fetch, a reboot, a change to the record | the same; and no more is sent in it once a reply is given back for no way, or its places are used |
| what a fetch confirms | the places that came | the same |

An item is still kept until a fetch confirms it, so one lost on the way goes again in the
next round.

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

Any mix works, so it can go out in one release.

- **Release 54's app with a new home** takes the mail sent on: it tests an item against
  its latest rounds and not against the number the summary gave (`messenger.dart`,
  `_item`). Read in the code, not yet tried on a phone.
- **The new app with a release 54 home** fetches by itself and gets what is there then.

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

**The wait for the address** could be 1 minute. It reads 1 % more for 11 % more mail
airtime; 10 minutes is proposed.

**A sleepy node's battery**: it listens 139 s an hour, with the button 128 s.

### A text goes to the home after a minute

With a text going straight to a place up to 10 minutes old, 94.9 % of all texts reached
the home or the person; at 1 minute, 97.4 %, at the same load. Someone who has moved on
does not get a text sent to where they were, and nobody is told. With mail sent on, the
way through the home costs seconds.

## Not proposed: a count of the time spent in queues

The first idea was a field in each message for how long it had waited, to set how often
the app fetches. It costs bytes in every message, and the app can already time its own
fetches from question to answer. Nor is there a rate left to set: the home sends when
there is something to send, and behind the network's own refusals when it is busy.

## What it gives away

The home learns where a person is each time they settle, where today it learns it when
they press. A fetch is sealed, so others on the way do not read it.

## A fault found on the way: mail held by the wrong relay

Looking for texts that stayed at the home though their reader was in reach, I found one
in the network itself. A message to a sleepy node carries its anchor's position. A relay
that **owns** that position queues the message for the node's next beat, "whether or not
it hears the node now" (spec "Owner"). When that relay is not the anchor, it never hears
the beat. The message stays there, and nobody is told.

| when | how often |
|---|---|
| two relays report the very same position, to 0.6 m | certain, for a node anchored at the other. Boards that ran a bench build have the desk's position built in, and share it |
| a relay within 50 m of the anchor does not hear it, so it takes itself for the closest | about 1.7 % of mail to people in reach, in the runs above, this and other causes together |

**Proposed, as a change of its own:** a relay that does not hear the addressed node hands
the message to an untried relay at the same position before it queues it. Tried with a
quarter of the relays sharing a position, mail that stayed stuck fell from 6.6 % to
1.1 %. The second case needs a rule of its own and its own measurement before anything is
proposed. The boards that carry the bench's position should have it
cleared whatever is decided.

## What the simulator does not show

- The phone's Bluetooth link to its node, and Android putting the app to sleep.
- A day: the runs are of hours, and the 6 hours' rule never acts in them.
- How people really move: one in five walks 1 km and stays an hour.

## If approved

1. The specification ("Mailbox") is changed, and reviewed by helpers set to break it.
2. The home's side, in `bark-app-layer`, then the simulator with the real code.
3. The app: fetching by itself, where a text goes, the button's removal, the manual.
4. The shared-position fix, with its own decision number.
5. On boards: a home, two carried nodes and a phone, with the release 54 app and the new
   one; then the roof unit and two people around the house.

## To decide

1. The home sends new mail on, and the app fetches by itself. This replaces the rule of
   2026-11-06 that only a person's act fetches.
2. The app stops asking where to send.
3. The fix for relays that share a position.
