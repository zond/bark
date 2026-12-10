# Where the work stands

One page, kept current: what is decided, what is running, what waits, and where each
thing is written down. Updated whenever something lands or a decision is taken.
Last updated 2026-12-10.

## The order of work

1. **Make the simulator trustworthy** (now). Plan and findings:
   `docs/simulator-realism-2026-12-09.md`. The new model is on `main`. Left: the
   measured radio figures into the scenarios, each bench scenario run in the simulator
   and compared with the boards, then `main` measured again against the two parked
   branches on many seeds.
2. **Finish the heartbeat's timing and the sleepy node's anchor rules** (roadmap D274,
   `docs/beat-timing-2026-12-08.md`), decided on the mended simulator, then boards
   and a phone.
3. **The rest of the good-order plan** (`docs/good-order-2026-11-29.md`): the
   simulator's code, the app, the last read, the image's size.
4. **First deployment**: the checklist, the solar unit, a release on the user's word.

## Decided by the user, not yet in the specification

| | |
|---|---|
| 2026-12-08 | An anchor that says it is carried or sleepy is kept by no node. |
| 2026-12-08 | The measured start of a transmission, 1.59 ms, and the figures that follow from it. |
| 2026-12-09 | No protocol or implementation work rests on the simulator until it is realistic where it counts. |
| 2026-12-09 | Simulated people write rationally: they begin a chat only towards a home or a fixed node. |
| 2026-12-10 | Assume 70 % of people have a home node; the rest start chats or use bark for emergencies. |

## Open questions for the user

- The scenarios' baseline: 16 roof relays per km², 10 dB of indoor noise, the
  measured radio figures and fixed relays put where they reach the mesh. With it the
  city scenarios deliver 94 to 97 % of the texts that had an hour; with 16 dB of
  indoor noise 92 to 94 %. The noise is assumed until it is measured in homes.
- The anchor rules come back for a decision once step 1 is done.
- Mail to a home waits for its owner's next fetch, ten a day. The user is hesitant
  about anything sent automatically; no change is proposed.

## Found on the way, to fix in step 2

| | |
|---|---|
| A sleepy node with no place that has an anchor never receives duty-cycled; it listens all the time. | core; found by the simulator's review, 2026-12-09 |
| A text to an out-of-date address almost never arrives, and one to a position nobody owns wanders about 200 hops. | protocol question |
| A node with no place widens its watch without bound. | core |
| The listen for a silent anchor received duty-cycled, so it heard no heartbeat. | fixed on the anchor branch |
| A strong frame one to three channels away left the receiver about 16 dB deaf until it was started again. | mended in the driver, `docs/receiver-restart-2026-12-09.md` and passed on the boards |
| While a frame 40 dB stronger is on the air one or two channels away, a weak frame is lost. | to measure at field levels; may touch the channel plan |
| The radio hears about 30 dB less in a noisy room than the simulator assumed. | to measure; goes into the simulator |
| A person's node on USB in a noisy room relays and takes an address though it does not reach the mesh: 7 to 18 % of the district's texts with 10 to 16 dB of indoor noise. | protocol question, with the anchor rules |
| An owner cannot see whether a node reaches the greater mesh or only a neighbour that reaches nothing. | the app and the screen, later |

## Branches

| branch | holds | state |
|---|---|---|
| `main` | the released line | green |
| `beat-timing` | D274 part one, the driver's log order, the measured figures | waits for step 2 |
| `bt-c` | D274 part two, the anchor rules as built and reviewed | parked until step 1 is done |

## Boards

| board | runs | for |
|---|---|---|
| b41e, c367, a89b | the measurement console | radio measurements |
| 3112 | the survey build, in a tin | the weak sender |
| the roof unit and its gateway | the released firmware | the solar test; not to be disturbed |
