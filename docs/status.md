# Where the work stands

One page, kept current: what is decided, what is running, what waits, and where each
thing is written down. Updated whenever something lands or a decision is taken.
Last updated 2026-12-10.

## The order of work

1. **Make the simulator trustworthy** (now). Plan and findings:
   `docs/simulator-realism-2026-12-09.md`.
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

- None blocking. The anchor rules come back for a decision once step 1 is done.

## Found on the way, to fix in step 2

| | |
|---|---|
| A sleepy node with no place that has an anchor never receives duty-cycled; it listens all the time. | core; found by the simulator's review, 2026-12-09 |
| A text to an out-of-date address almost never arrives, and one to a position nobody owns wanders about 200 hops. | protocol question |
| A node with no place widens its watch without bound. | core |
| The listen for a silent anchor received duty-cycled, so it heard no heartbeat. | fixed on the anchor branch |
| Neighbouring channels disturb each other far more than assumed (desk figures). | to measure at field levels; may touch the channel plan |
| The radio hears about 30 dB less in a noisy room than the simulator assumed. | to measure; goes into the simulator |

## Branches

| branch | holds | state |
|---|---|---|
| `main` | the released line | green |
| `sim-realism` | the simulator's mending | being built and reviewed; lands on `main` next |
| `beat-timing` | D274 part one, the driver's log order, the measured figures | waits for step 2 |
| `bt-c` | D274 part two, the anchor rules as built and reviewed | parked until step 1 is done |

## Boards

| board | runs | for |
|---|---|---|
| b41e, c367, a89b | the measurement console | radio measurements |
| 3112 | the survey build, in a tin | the weak sender |
| the roof unit and its gateway | the released firmware | the solar test; not to be disturbed |
