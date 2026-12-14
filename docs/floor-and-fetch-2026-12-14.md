# A fetch that confirms what came (2026-12-14)

**Status:** a protocol change, cleared in principle by the owner on
2026-12-14, built the same day and not yet run on boards or a phone: a fetch confirms what arrived of its round before
(roadmap D296). This note holds what goes wrong today, the list of
changes, the reasons and the plan, the steps of `AGENTS.md`, "Changing
the protocol", ticked as they are done.

## What goes wrong today

Phone-link "Mailbox", as it stood: the home answers a fetch with a summary
and up to 32 replies, newest first, each with its place in the round, and
clears an item's bit, "this record's and not yet sent", when it hands the
reply to the core. Nothing confirms it. A reply lost on its way, or given
back for no way, is gone for a person with no phone at the home; one who
has a phone there reads it only by going home (spec open item O25).

The simulator counts it (`docs/simulator-realism-2026-12-09.md`): in
`s4-capacity`, items lost on the way back 20 and 91 against 1 606 and
1 536 fetches on two seeds, and 60 and 38 of some 10 000 fetches in two
later runs. Each is a message the network delivered to the home and the
person never saw.

## The list

| | how it is | how it will be |
|---|---|---|
| 1 | a fetch's plaintext: `sent`, address, tag, a command: 18 to 84 bytes, a payload of 36 to 102 | the same with, after the tag, the `sent` of a round it confirms (4) and that round's places that came (4): 26 to 92 bytes, a payload of 44 to 110 |
| 2 | a bit: "this record's and not yet sent" | "this record's and not yet known to have reached it" |
| 3 | a bit is cleared when the reply is handed to the core, and by Inbox | when a fetch confirms the reply, and by Inbox |
| 4 | the home keeps the record's last fetch `sent` on flash | the same, and beside it in RAM the number of the newest item that fetch's round carries, 0 for none |
| 5 | a place: the reply's rank as handed over | the item's rank among the round's items, newest first, as the fetch was taken; the same for every reply sent |
| 6 | — | a fetch that names the record's last fetch, while the number is not 0, clears the items at the places it names, counted from that number down through the record's marked items as they stand before any is cleared; then the command runs and the new round is counted |
| 7 | a reboot ends a round; what was not handed over stays unsent | a round also ends and is forgotten (the number 0) at a reboot, at a confirmation through Inbox of one of the record's items, at a change to the record's key, tag or last fetch but by a fetch; what it carried goes again |
| 8 | a reply given back for no way is dropped | it is not sent again in the round, keeps its bit and goes in a later one; one given back for no way every time goes in every round until the ring erases it |
| 9 | the summary: items in the round, and how many stay unsent after them | items in the round, and how many more of the record's items have their bit set |
| 10 | an item reply: form, tag, place, the item with the secretbox tag dropped: 1 byte over the item | form, tag, place, the first 4 bytes of that tag, the **check**, then the item: 5 over it |
| 11 | the largest item a reply carries, so the largest payload the app writes: 223 bytes; a text part 198 bytes, 16 parts 3 168 | 219 bytes; a part 194, 16 parts 3 104; a reply is still at most 224 bytes, so "a batch of 32 and its summary are the 33 full frames" holds |
| 12 | the requester tries its latest rounds until the item opens, and that is the round | the round is the one whose check holds; the item is then opened as any payload |
| 13 | — | the requester's next fetch to a home names the newest of its rounds at that home under which a check held, with the places of the items whose check held and which it has taken: stored, kept unopened, or dropped by a rule of the payload; with none, `sent` 0, as at its first fetch and after a restore from an identity file, which keeps no places |
| 13a | — | a reply whose check holds under no round the phone keeps is dropped, never kept as unopened; its item comes again |
| 14 | a phone drops a payload it cannot open | it keeps the newest 1 024 and tries each again when it takes a card new to it; only what does not open is kept so |
| 15 | a receiver drops a text whose contact and `sent` it has | any payload it has taken already, known by 8 bytes of `crypto_generichash` over what follows its format byte and recipient tag, kept for good: an item may come twice |
| 15a | — | two phones of one person, fetching in turn under one record, confirm nothing: a known cost, stated where a round is forgotten |
| 16 | O25 open | closed |

## The paths, checked against the text

- **The ring erases its oldest page** while a round's items wait: it
  takes the round's items from the oldest, and places count from the
  newest, so every item left keeps its place. Nothing is forgotten.
- **A reboot mid-round.** The number is in RAM, so the round is
  forgotten; every item of it keeps its bit, the ones handed over before
  the reboot too, and goes again. Today's special rule ("what it had not
  handed over stays unsent") is gone into the general one.
- **A reply given back for no way** is one more reply that did not come.
- **A second fetch before the first's replies have come.** It confirms
  what had come of the first, or of the round before if nothing of the
  first had; the first's items not yet come keep their bits, and the new
  round carries them again. A late reply of the first checks under the
  first round and is taken; its copy in the second is dropped as a
  duplicate (row 15), and is confirmed all the same, as taken. The fetch confirms one round, the newest under
  which a check held: the home keeps only its last.
- **A late reply after the phone has moved on** (the review's sequence:
  F1 from node X, the phone moves and sends F2, the home ranks R2, back
  at X the phone reads R1's place 3 late). The first text found the round
  by the item opening; an item that opened under no round could not be
  placed, and confirming by arrival alone would count R1's place 3 as
  R2's and clear an item that never came. The check names the round:
  R1's reply fails R2's check but with chance 2⁻³², so nothing is
  confirmed for a round it was not sent in.
- **A fetch whose `sent` names a round the home no longer knows** (a
  fetch lost on its way, a phone that sent two, a reboot, the round
  forgotten) clears nothing: what came is sent again, a duplicate, never
  a loss.
- **The first fetch ever, a phone that lost its state, a phone restored
  from an identity file:** `sent` 0, nothing confirmed.
- **A fetch under a removed key.** The removal changed the record's key,
  so its round is forgotten and the fetch confirms nothing; its summary is
  as before.
- **The owner's commands.** The node clears what the fetch confirms
  first, then runs the command, then counts the round. An add makes a
  record with no round; a leave forgets the record. The longest fetch,
  with an add, is 110 bytes, under the 219 the app writes, a DATA of 139
  bytes.
- **A record's day** ("Pairing"): a fetch taken counts its person seen, as
  before.
- **An item confirmed through Inbox** on the record's phone's own link
  forgets the record's round, whichever item it was. Only an item at or
  below the round's newest moves the places, but one rule, "an Inbox
  confirmation forgets", is simpler to state and to build than a test of
  which item, and it is safe: a forgotten round costs duplicates, never
  a loss, and the phone at the home reads what is left there.
- **An introduction** is an item as a boxed payload is.
- **Several records' rounds** run in turn, each with its own number; two
  phones of one person are two records with their own bits, as before.

## Why a check of 4 bytes

Without one, a reply that opened under none of the phone's rounds could
not be placed: an item from a sender the phone has no card of (a deleted
contact, a restored phone, anyone who holds the person's public card)
would never be confirmed and would hold a place in every round for ever.
With 32 of them every fetch would carry 32 useless frames, older real
items would never be carried until the ring erased them, the summary's
count would never reach 0, and the app's leave would end only by its
wait. So the reply keeps the first 4 bytes of the 16-byte tag the
secretbox call already makes, and the phone places a reply by it,
whether its item opens or not.

The check only tells rounds apart under a key that the home and the
phone alone hold; it is not what proves the item, which keeps its own
check, a boxed payload's 16-byte `siv`, an introduction's sealed box. A
reply of another round, or a stray, passes it with chance 2⁻³² and would
then clear an item that did not come. A forger cannot aim better than
chance without the key: at the radio's rate, a full frame of 138.6 ms,
2³² tries take about 19 years of continuous air, before any duty cycle.

Cost: 4 bytes of every item reply. A reply stays at most 224 bytes, so
the largest item it carries, and so the largest payload the app writes,
goes from 223 to 219 bytes, a text part from 198 to 194, and 16 parts
from 3 168 to 3 104 bytes. The frames are no longer, and the batch of 32
with its summary is still 33 full frames.

**An item that does not open** is kept on the phone, as the app does
today with a payload that opens for nobody (`messenger.dart`, `receive`,
kept as a `Received` with no sender), and is to be tried again when a
card new to the phone comes, which the app does not do today: a person
who adds the contact later expects the message. Kept for good it would
grow without bound, so the phone keeps the newest 1 024, as many as a
home's ring holds.

## The phone

- **The app** keeps, for each of its two latest rounds at a home, its
  `sent` (kept already) and the places of the items it has taken, 32
  bits; and the same for the round of the home it leaves. A place is set
  only once its item is taken, stored, kept unopened or its hash kept as
  dropped: the round's record is written after those files. A fetch to a home names the newest such round at that
  home, never another home's: while leaving, a fetch to the new home does
  not name the old one's round. The places are optional fields of
  `me.json`, whose version stays, as `bark-app/README.md` keeps it for a
  field every file before lacks.
- **The identity file** keeps no places: messages go into it only when
  the person ticks "Add my messages", and a place without its message
  would confirm what the new phone does not hold. A restored app names
  `sent` 0. Nor does it keep the payloads' hashes: an item the old phone
  took and had not yet confirmed comes again and shows twice on the
  restored one, if its messages were added; a duplicate, never a loss.
  The file's layout does not change, so its version stays.
- **Duplicates, to be built.** Today the app drops only a text it has by
  contact and `sent` (`messenger.dart`, `_records`); a reaction older
  than the one shown and a card of the same time change nothing; a home
  record sets the contact's gift again, so a gift taken or declined
  would be offered again (`messenger.dart`, `_records`; `mailbox.dart`,
  `useGift`, `declineGift`). The first text's rule, every message once
  by contact and `sent`, loses messages (the second review): two phones
  on one identity each keep their own clock, so two of their messages may
  share a `sent`, and a 16-part text takes t to t + 15, which a later
  message of the other phone may reuse. A payload is its own identity:
  the one rule is a hash of it, 8 bytes of `crypto_generichash` over what
  follows its format byte and recipient tag, the same for a direct
  payload and for a mailbox item however often it comes, and the same
  for one kept unopened. Kept for good, as the ring may send an item
  again at any later fetch: 8 bytes a message. (`siv` or the
  introduction's ephemeral key would do as well, but two rules where one
  will do.) A pair of distinct payloads collides with chance 2⁻⁶⁴, so
  among a million messages about 3 × 10⁻⁸.
- **What a place confirms.** A place is set for every item the phone has
  taken: stored, kept unopened, or dropped by a rule of the payload (a
  duplicate, its own message come back, a payload a rule refuses). Each
  is done with; not confirming it would bring it again in every round.
  Only what does not open goes to the store of unopened payloads; today
  `messenger.dart`, `_item`, puts there also items that opened and were
  dropped, a change to make. A reply whose check holds under no round
  the phone keeps is dropped, unconfirmed, and its item comes again.
- **The leave.** The app fetches from the home it leaves until a round's
  items have all come and none remain, then sends the leave. A round with
  items that did not come is fetched again once its wait, 1 912.8 s
  (`sending.dart`, `fetchAnswerWait`), is over; the leave goes after two
  rounds in a row that confirm nothing, each waited out. Today
  (`mailbox.dart`, `_stepLeaving`) one such round, waited out, ends the
  fetches; with D296 one round lost whole on the air, its fetch or every
  reply, would then give up what a second fetch brings, so two. A round
  of duplicates after a forgotten round confirms them and clears their
  bits, so it does not end the leave. An item given back for no way every
  time keeps its bit and is in every round: two rounds that confirm
  nothing else end the fetches, and the leave gives up what could not
  come, as it gives up a home's mail today when the wait ends.
- **A payload tried again at a new card** is not a new arrival: it was
  taken, and confirmed, when it came, so the test of a payload taken
  already is not made of it.
- **Identical bytes.** Two phones of one identity that send the same
  content in the same second make the same payload; the receiver drops
  one copy, which loses nothing.
- **`bark-cli`** sends no fetch, and nothing changes there.
- **A person sees nothing new.** The count of items still at home, which
  the inbox button shows, stays true; an item lost on its way comes in
  the next fetch, and one from a stranger opens once their card comes.

## Versions

`AGENTS.md`, "Versions before the first deployment": the payload's
version stays 2, as it promises compatibility as the air's format does
and nobody speaks an older form (roadmap D208, D238); the fetch's
plaintext and the item reply grow within it, and their test vectors
change. The node's stored layouts stay: the round's number is in RAM,
and a reboot forgets it by the rule above. The app's `me.json` and the
identity file stay at their versions (above); `bark.json` counts on
from 5 to 6, as its log gains the hashes taken and a received message
dropped, and the app reads 5 as having taken none. The link's version stays:
no characteristic changes. The image version and the app's build number
count as for any build.

## Is it simple?

The owner's condition: a short paragraph in "The answer" and one kept
number. It came to that: "What came", two paragraphs, and one number a
record in RAM; on the phone, the check names the round, 4 bytes a reply.
The rule needs the round's items not to move between the round and the
fetch that confirms it; the forgetting paragraph lists what moves them.
The alternative named in the brief, oldest first with a count of the
places that came from the start without a gap, needs the same number to
know the round's items, sends the oldest mail first where D140 sends the
newest, and sends again every item after the first lost; it is not
simpler.

## Plan

1. [x] The list (above).
2. [x] The specification: phone-link "The payload" (Forms, Recipient
   tag, the receiver's drops, Long texts), "Mailbox" (The ring, The
   fetch, The answer, What came, the requester); `protocol.md` "Open
   items", O25 closed; roadmap D296.
3. [x] Reviewed adversarially 2026-12-14. Changed: the reply's check, so
   that an item that does not open is placed and confirmed, and a late
   reply never counts for another round; the phone keeps what does not
   open and tries it again at a new card; the sizes that follow from 4
   bytes; the identity file keeps no places; a place only once its item
   is stored; the count of places as the bits stand before any is
   cleared; rounds named per home, not per key; duplicates stated as to
   be built, with their store; why any Inbox confirmation forgets.
3b. [x] Reviewed again 2026-12-14. Changed: a payload is known by a hash
   of it, 8 bytes kept for good, not by contact and `sent`, which lost
   messages; a place confirms every item taken, stored, kept unopened or
   dropped by a rule, and only what does not open is kept unopened; a
   reply under no round the phone keeps is dropped and comes again; two
   phones fetching in turn under one record stated as a known cost; an
   item given back for no way every time, and what ends the leave; the
   fetch's sizes, 26 to 92 bytes of plaintext; the forger's figure by the
   radio's rate, about 19 years.
3c. [x] Reviewed a third time 2026-12-14. Changed: the leave's fetches
   end after two rounds in a row that confirm nothing, each waited out,
   not at a round that brings nothing new; a payload tried again at a new
   card skips the test of one taken already; identical bytes from two
   phones of one identity, one copy dropped, harmless.
4. [x] The code's plan, 2026-12-14, as built:
   - `bark-app-layer` `seal.rs`: `Came` (round, places), 8 bytes after the
     fetch's recipient tag; the item reply as place, check, then the item
     under `crypto_secretbox_detached`, whose tag's first 4 bytes are the
     check; `open_item` fails on a check that does not hold and leaves
     nothing of the plaintext; `taken_hash`, the first 8 bytes of
     `crypto_generichash` at its default 32 bytes over what follows the
     payload's format byte and recipient tag. `MAX_APP_PAYLOAD` 219.
   - `mailbox.rs`: each record's round in RAM, `rounds`, the newest and
     the oldest item it carries. A fetch taken first confirms: from the
     newest down to the oldest, through the record's marked items, which
     stand as they stood at the take, the places named have their
     marks cleared in the index at once, and on the flash as the writer's
     queue has room (`unwritten`, `write_marks`, also run as each op is
     done), as 32 clears do not fit the queue. A reboot before they are
     written sends them again: duplicates only. The round is forgotten by
     `forget`: at a change of the record's key, tag or last fetch but by
     a fetch, at an Inbox confirmation that clears one of its bits, and
     at any flash op that failed, since a mark read back wrong could move
     a place. Deleted: the clear at hand-over (`mark`) and its check for
     queue room in the reply loop; a reply now writes nothing to flash.
   - `bark-fw`: unchanged; the mailbox's ops are the same kinds.
   - `bark-sim` `homes.rs`: each round keeps the places whose check
     held, and the next fetch names the newest kept round with any;
     two rounds kept, as the app keeps.
   - `bark-app`: `app_layer.dart` the same codec; `me.dart` the places of
     the two latest rounds and the home they went to (`roundsAt`), and
     the leaving round's places and its count of quiet rounds, all
     optional fields of `me.json`, whose version stays; an identity file
     restores rounds without places. `messenger.dart`: a reply's round is
     the one its check holds under; the item is taken (hash test, opened
     or kept unopened, or dropped by a rule) and saved, then its place
     kept; a reply under no round and a summary of none are dropped, as
     is a payload of a form the app does not know; the text test by
     contact and `sent` deleted. `message_file.dart`: `bark.json` to
     version 6, with the hashes taken and a received message forgotten;
     5 still reads. `receiving.dart`: the newest 1 024 unopened kept.
     `contacts.dart` tells of an identity new to it, and the unopened
     are tried again then. `mailbox.dart`: the leave after two quiet
     rounds in a row, each waited out.
   - The leave keeps one round, not the two the home's fetches keep:
     its fields are its own (`Leaving`), and two would be a second copy
     of `MeState`'s for one use. It costs duplicates only: a reply of
     the round before that comes after the next fetch is dropped and
     comes again; a fetch lost on the air leaves the home's round the one
     before, which the next fetch, naming the lost one or none, does not
     confirm, so its items come again and are dropped by their hash.
   - The check is made by sealing the opened item again under the same
     nonce, in Rust and in Dart, rather than by Poly1305 over the
     ciphertext: neither library offers the tag of a ciphertext alone
     (the Dart `sodium` package exposes neither `crypto_onetimeauth` nor
     the XSalsa20 stream), and a second, hand-built path would be two
     rules where one will do. It costs one more pass of XSalsa20 over at
     most 219 bytes.
   - Review, 2026-12-14: the taken hash went to disk with the first
     save after the payload was opened, which could be another's while
     the payload's own work waited, so that a kill then dropped the
     message's next copy as taken, confirmed it, and lost it. Mended:
     the hash is kept only once what the payload changed is saved, and
     the place after the hash; a kill between them costs a duplicate.
   - Measured 2026-12-14: `scenarios/district.toml` stretched to
     18 000 s, seeds 1 to 6, the commit before against D296. Texts read
     through a fetch +2.0 % (+0.8 to +2.8 %); items that came +4.8 %, of
     which 0.5 to 1.1 % came again; replies lost on the way 46 to 96 a
     run before, 39 to 64 after, now sent again. Fetch airtime +11 %
     (−13 to +29 %), reply airtime +11 % (−12 to +26 %): between seeds
     the airtime of the same number of fetches varies by a third, with
     their searches' routes. The bytes alone cost a fetch frame with its
     ACK 6.6 % (65 to 73 bytes, SF5), a reply 1.1 to 1.8 % (4 bytes);
     the items sent again 0.7 %; the rest of the reply airtime is the
     4.8 % more items that came.
5. [x] Agents build, each in its own checkout; reviews: built and reviewed 2026-12-14, the review's mends above.
6. [ ] Simulations, then the boards and a phone: the district run above; the boards and a phone not yet.
