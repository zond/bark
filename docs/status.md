# Where the work stands

One page, kept current: what is decided, what is running, what waits, and where each
thing is written down. Updated whenever something lands or a decision is taken.
Last updated 2026-12-19.

## The order of work

Each line is done (x), in work (>) or waiting ( ). A task that opens another gets it
indented under it, so the way back is plain. A done step's parts are told in the notes
it names.

- [x] 1. Make the simulator trustworthy (`docs/simulator-realism-2026-12-09.md`)
  - [x] the new model, the measured radio figures, noise and roof relays
        (`docs/roof-relays-2026-12-10.md`)
  - [x] each bench scenario run in the simulator and compared with the boards
        (`docs/bench-twins-2026-12-12.md`); the frames lost on the desk
        (`docs/radio-model-gaps-2026-12-13.md`)
  - [x] a board's own noise floor, a quiet room and a relay on a charger, 2026-12-13
        (`docs/radio-model-gaps-2026-12-13.md`, the last sections): the scenarios'
        indoor noise is not too quiet; the computer's USB costs 22 to 25 dB
  - [x] needless rules removed (`docs/five-removals-2026-12-13.md`,
        `docs/three-removals-2026-12-13.md`, roadmap D278 to D287) and eight rules
        measured with and without (`docs/five-special-cases-2026-12-13.md`).
        The drain's removal (D286) is shown on boards: with a phone 2026-12-15,
        and a relay that installed over the mesh while holding a text kept it
        across the reboot, 2026-12-16 (`d306-held`, below)
  - [ ] the anchor watch opened one drift early instead of three: measured as no
        worse in the simulator, waits for a check on boards
  - [ ] the bench scenario S2 again, its eighth check narrowed (2026-12-13)
  - [ ] a wall between two boards
  - [ ] noise measured in a flat in a city
- [>] 2. The heartbeat's timing and the sleepy node's anchor rules (roadmap D274,
      `docs/beat-timing-2026-12-08.md`, `docs/anchor-watch-2026-12-10.md`)
  - [x] built, reviewed, measured, and passed on boards and a phone; merged
  - [x] a text to a node with no anchor sent after its beat: not built, as the
        long preamble to sleepy nodes is under 1.1 % of the airtime
  - [x] DATA not received: the cause is noise that differs between nodes; a
        neighbour that has not answered demoted sooner, measured and not taken
        (the user, 2026-12-12; `docs/two-way-neighbours-2026-12-10.md`); to look at
        again with figures from a deployment
  - [x] a node on an island: the text is given back when no way out is found
  - [>] the faults found on the way, below
- [>] 3. The rest of the good-order plan (`docs/good-order-2026-11-29.md`)
  - [x] the simulator's code and the app's session in parts (phases 7, 8)
  - [x] the app's interface against the rules (`docs/app-interface-2026-12-12.md`):
        all built but row 9, which needs the link; the new screens not yet looked at
        by eye
  - [x] the specification read for special cases (`docs/needless-rules-2026-12-13.md`
        and the step 1 notes above)
  - [ ] the last read
  - [x] the image's size: 497 264 B, from 600 912 on 2026-12-16: 33 blocks, the
        budget 40 (`docs/image-size-2026-12-16.md`); a checkout with a shorter path
        builds a few hundred bytes less. Simulated, the same to the byte as before
        in all 50 scenarios; on boards and a phone, below
- [>] 4. First deployment: the release goes to neighbours in Sweden first (the user,
      2026-12-15)
  - [x] the last trial on boards, 2026-12-16 and 17:
    - [x] `a1-boot`, `a2-line`, `a3-sleepy-mail` pass on `main` at 1547220a, and
          on the smaller image, with `d253-hang` and a panic whose address gave its
          line
    - [x] `d307-no-chip` passes, 15 checks: a node built to take its flash as
          absent refuses a text for itself from the first offer and 288 times more,
          delivers nothing, gives its own text to itself back, relays both ways and
          answers status asks. A build that takes the chip as absent, not a broken
          chip
    - [x] `d306-held`, 5.25 h, on the smaller image: the relay installed an image
          over the mesh while holding a text, kept the text across the reboot, put
          it back and handed it once to the sleepy node when that came back; its
          tables came back aged by the time away, its first slot heartbeat 9 ms off
          its old schedule
  - [x] the phone test, 2026-12-16: finding, pairing, sending, receiving and an
        update from the phone pass on the Pixel. The app's side of the memory
        chip's fault (D309) passes there too: with a build that takes the chip as
        absent the line is shown and no home is offered, with a normal build neither
  - [x] a node of an older link version: the app took its shorter Node for malformed
        and tried again every 15 s; mended 2026-12-16, and shown on the Pixel with a
        node of 52: the app says it needs newer firmware
  - [x] simulations of v53 against `main`: 41 of 49 scenarios the same to the byte;
        the 8 others each hold an update, which changed
  - [x] the tag: v54, 2026-12-17; from it the version rules of `AGENTS.md` count
  - [x] the roof unit and the gateway run 54, 2026-12-17. No node of 53 or later can
        update one of 52, as block 0's layout changed on 2026-12-04, so a bridge
        build served 54 to the roof unit in 52's form, rehearsed twice at the desk
        (`docs/bridge-2026-12-16.md`; the build is on the branch `bridge`)
  - [x] the owner's phone, on the new app: mail fetched from the roof unit, 2026-12-17
  - [>] mail that comes by itself (roadmap D315, `docs/mail-by-itself-2026-12-17.md`):
        the home sends new mail on to where its person is, and the app fetches by
        itself away from home, with Check now under Home node in Settings; a text to
        someone not heard from for a minute goes to their home. Merged, and measured
        in the simulator as built. Shown on a bench phone: the app fetching by itself
        as a guest, the home sending mail on, and the phone keeping to one public
        node; and on 2026-12-19, off the charger, the ten-minute check as a guest and
        mail sent on, 12 of 12 texts read with the phone asleep and unplugged; and on
        2026-12-20 the app's process killed with the screen off, connected again 8 s
        later, and the phone restarted, each fetching a text sent after with the app
        not opened. Not yet shown: the alarm's wake while paired and away from home
  - [x] the sender told what became of a text (roadmap D316,
        `docs/arrival-confirmation-2026-12-18.md`): arrived, or the recipient not
        there after ten minutes. Simulated over 32 runs: 85 % of a district's
        delivered texts told arrived, half within 105 s, for 1.4 % of the airtime
        and a third of a point of deliveries. Shown on three boards, a phone and a
        laptop, 2026-12-19
  - [x] a public node signals its guests (roadmap D318,
        `docs/guest-signal-2026-12-19.md`): a second advertisement says for whom
        something came, a guest's phone asleep hears it and links, and arrived, not
        there and no way are told in one list. The phone reported its own bit 22 of
        22 times asleep and off the charger, the longest wait 47.5 s; on the boards,
        3 of 3 texts were read by the signal with the screen off, and a guest's text
        was marked arrived, and not found after ten minutes, 2026-12-19
  - [x] a node at a map point stands a little off it (roadmap D317): two boards set
        at one point stood 2.3 m apart, each within the 4.8 m, 2026-12-19
  - [ ] the first-deployment checklist and the solar unit

## Decided by the user since 2026-12-08

Each is now in the specification, the code, the scenarios or the notes named.

| | |
|---|---|
| 2026-12-08 | An anchor that says it is carried or sleepy is kept by no node. |
| 2026-12-08 | The measured start of a transmission, 1.59 ms, and the figures that follow from it. |
| 2026-12-09 | No protocol or implementation work rests on the simulator until it is realistic where it counts. |
| 2026-12-09 | Simulated people write rationally: they begin a chat only towards a home or a fixed node. |
| 2026-12-10 | Assume 70 % of people have a home node; the rest start chats or use bark for emergencies. |
| 2026-12-10 | A sleepy node sends a burst only at power-on, at its person's scan, and when its person sends with no anchor or in doubt of it, and a burst changes no anchor; a missed anchor is met by a watch that widens; a relay answers every ping. |
| 2026-12-10 | A fixed relay is assumed to stand where it reaches the mesh; the city scenarios have 16 roof relays per km² (`docs/roof-relays-2026-12-10.md`). |
| 2026-12-12 | A neighbour that has not answered is not demoted sooner; today's rule keeps trying. |
| 2026-12-15 | The release goes to neighbours in Sweden first. From the next tag the version rules of `AGENTS.md` count. |
| 2026-12-18 | Mail comes by itself: the home sends new mail on, the app fetches by itself, and Fetch my mail goes (D315). |
| 2026-12-18 | The rate of texting is what the city simulation carries, not a target: about 37 a user a day sent straight, 12 to 15 with 70 % of users homed and people moving (spec "Capacity and sizing"). |
| 2026-12-19 | A node set at a map point stands up to 4.8 m off it on each axis, drawn from its ID, so that nodes set at one spot are told apart (D317). |
| 2026-12-18 | A text's sender is told when it arrived, and when its recipient's node did not take it in ten minutes; such a text is then dropped (D316). |
| 2026-12-19 | A public node signals its guests in a second advertisement, and what became of a message is told in Notices alone, a no way too (D318). |
| 2026-12-16 | A node whose memory chip fails ends taking messages at its first failed write; the inbox's messages after it are lost at a reset other than an install's, and its neighbours' offers are not bounded until such a node is measured in the field (`docs/inbox-keeps-2026-12-15.md`, Decisions). |

## Open questions for the user

- How the rate the city carries with homes, 12 to 15 texts a user a day against about
  37 without, can be raised (spec "Open items", O29); and why nearly a third of the
  fetches get no answer in the simulator (O30).
- A message to a sleepy node can stay for good at a relay that does not hear it, when that
  relay shares its anchor's position or takes itself for the closest (the same note).
- In v54's app the map draws a sleepy node with an anchor at the place it last stood as
  a relay, once it has had one. On `main` it is drawn where the phone is and follows it;
  it reaches phones with the next release.

## Found on the way

Each row is open; what is open comes first.

| | |
|---|---|
| A protocol question. | A text to an out-of-date address almost never arrives, and one to a position nobody owns wanders about 200 hops. |
| A protocol question; the sender's node hears of arrival only where an arrived notice gets back, and of a text its recipient's node did not take where a not-there notice does (D316); shown on boards and a phone, 2026-12-19. | A text to a node that does not reach the mesh, or to an out-of-date address, waits in the delivery queue of a relay near the address and its sender is not told: about 3 % of the district's texts over two hours, three seeds; 1 % are dropped, almost none given back (measured before D316). A text held for a node is now dropped after ten minutes, and its sender told where a not-there notice gets back. |
| Accepted for now (the user, 2026-12-12); the sender is told only as in the row above. | A person's node on USB in a noisy room relays and takes an address though it does not reach the mesh: 7 to 18 % of the district's texts with 10 to 16 dB of indoor noise. |
| To measure at field levels; may touch the channel plan. | While a frame 40 dB stronger is on the air one or two channels away, a weak frame is lost. |
| To look at. | A relay back from a reboot takes a text before it knows its neighbours and returns it for no way (`docs/bench-twins-2026-12-12.md`, Found on the way). A reboot the node closes for keeps its tables (D294); other resets do not. |
| Rare; a rule to decide. | A node with a place that hears its anchor's frames but never a heartbeat that times its slots widens its watch with each listen. |
| The long wait stays open. | A sleepy node that walked out of reach gives its person's text back only after 12 to 34 minutes. Giving it back when a burst goes unanswered was measured and is not worth it: it would give back 7.8 % of the texts written on sleepy nodes that today arrive, to tell 0.5 % sooner (`docs/burst-unanswered-2026-12-13.md`). |
| Rests on roof noise and roof-to-roof loss, not measured. | "Capacity and sizing" counts a frame where it is heard; the busiest listeners, roof relays, reach the usable share at about 32 texts a user a day (`docs/capacity-2026-12-13.md`). 71 % of text airtime bought no delivery: a hand-over's lost ACK leaves a copy at both ends, and a copy of a text already delivered searches to the wrong-hop cap; the cap at 32 (D290) halved text airtime over the full city with deliveries held, on one seed (`docs/long-searches-2026-12-13.md`, `docs/wrong-hop-cap-2026-12-13.md`). |
| Needs the link: the node tells the app (`docs/app-interface-2026-12-12.md`, row 9). | A scan the node takes and gives up a moment later still shows "Looking". |
| The app and the screen, later. | An owner cannot see whether a node reaches the greater mesh or only a neighbour that reaches nothing. |
| To read on the boards before deciding whether keeping such a frame is worth it. | A frame the radio has ended and the driver has not read when it leaves the receive is lost; counted since D298 in the `driver` line (`lost_move`, `lost_check`, `lost_tx`, `lost_sniff`). |
| For the owner to decide with the boards' figures. | A fix whose satellites report no C/N0 passes the C/N0 check; such fixes are counted (`fixes_no_cn0`, D301). |
| Open item O28, before any format is dropped. | A message for a node that shares no packet format with the relay holding it (D295). |
| Accepted until measured in the field (the user, 2026-12-16). | A node whose memory chip does not work refuses every message for itself; its neighbours offer it one about once a ban without end, up to 16.7 % of a relay's budget (D307, `docs/inbox-keeps-2026-12-15.md`). |
| Left to a person with a cable. | A chip that fails for good part way through a swap, or a copy gone wrong in a swap back, leaves the node to be brought back over USB (`docs/chip-silent-2026-12-15.md`, What is not covered). |
| Wants a native reader. | The Swedish and Ukrainian manual's sentences on the memory chip (`docs/inbox-keeps-2026-12-15.md`, Known and left). |

## Built, not yet shown on boards

- D276: a node stored as carried that has no place; needs a walk. The rest is shown
  (`bark-fw/bench/d276-no-place.toml`, 2026-12-13).
- D277: a relay that holds mail takes a sleepy node's place in a sleepy node's full
  table; a desk has too few boards to fill one.
- A scan the node will not make refused, for want of airtime by a code of its own:
  not seen on a board and a phone.
- D288, D292, D298: a relay's burst heartbeat tells its slots, and a heartbeat heard
  on another channel than its bits say teaches no timing and starts no entry. The
  boards run them; neither effect is seen in a log.
- D289: a sleepy node that reboots listens up to 390 s for its relay's timed
  heartbeat.
- D291: a slot heartbeat that checks on until its lateness; `bench/d291-late.toml`
  is written and not run.
- D293: the hand-over after an install of a text kept across it (`d306-held` runs
  again overnight); and the mend of 2026-12-15, that the kept pages hold only what a
  reset would put back, so that no text is sent twice.
- D294, D306 and the crystals taken to 250 ppm: the clock chip's edges and the time
  away on boards cold and warm.
- D295: the format byte, on boards and a phone.
- D296: a fetch that confirms what came, on boards and a phone.
- D297: a sleepy node that kept its watches across a reboot trusts its anchor until
  a watch misses.
- The fix check counting only relays that hold mail and have not expired
  (`position-update-mends`).
- D305: a link cut in the middle of a pairing.
- D307: refusals from the first, shown with a build that takes the chip as absent;
  not with a chip that fails while running.
- D308: no board has met a real fault of its chip; the cancelled swap, the day's wait
  before staging again and the spaced tries are tested on the host only
  (two rail soaks of 200 rounds and three installs of a 599 888 B image passed,
  2026-12-16).
- D315: the alarm's wake while paired and away from home; the rest is shown on a
  bench phone, 2026-12-20.
- D318: other phones than a Pixel, and whether their Bluetooth chips match the signal
  themselves; the watch's cost to the battery.
- D311: the app's word on a memory chip that fails while the node runs; the fault at
  boot is shown (D309).
- D310: a write not taken in time answered 0x0E and a Send written again; no record
  of a phone run.

## Branches

| branch | holds | state |
|---|---|---|
| `main` | the released line | green |
| `bridge` | a build of 52 that serves a later release in 52's form, for the roof unit | in rehearsal |
| `trusted-neighbours` | a change to the specification: a neighbour that has not answered is demoted after one failed hand-over | not taken (2026-12-12); kept for its text |

## Boards

| board | runs | for |
|---|---|---|
| the desk's boards 3112, f4f5 and 9654 | `main` of 2026-12-19, with D316 and D318 | the phone and the laptop |
| the desk's board c367 | release 54 | the way to the roof unit |
| the roof unit | release 54, since 2026-12-17 | the solar test |
