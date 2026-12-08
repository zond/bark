# Acceptance and stress tests on four boards

**Status:** design, 2026-11-13. The runner, the standing checks, the
bench build, the phone test and scenarios A1 to A5, A8, S2 and S3 are built.
A1, A2, A3, A8 and S3 and the phone test, A7, have passed on the boards, the
last three on 2026-11-20; A4 and A5 have run, and S2 has not yet. On 2026-11-23, on two boards, the two scenarios of roadmap D244 and D246 passed, `bench/d244-give-back.toml` (a text given back for no way and for no neighbour) and `bench/d246-wake.toml` (a sleepy node's text returned in its window, and its burst when the button's stand-in wakes it), and A7 again, held up by `bench/a7-phone.toml`. The anchor and clock checks came on 2026-11-17. Every board of a run runs the bench build, which logs
each transmission, as the heartbeat check needs. The bench build has a sync word of
its own, so nodes running a release in range take no part in a run. Four T-Echo 433 boards on
USB on one desk and one Android phone on adb. A quoted name after "spec"
is a heading of `docs/protocol.md`.

Every fault found on boards so far was of one of five kinds, and each
test below aims at one or more of them:

- the real radio: channels unequally noisy, the turn-round between two
  frames, radio errors;
- long runs: a stall that shows after hours;
- interruptions: a reboot, a power cut while the loader swaps images, a
  neighbour that goes away;
- a change of role or place: plugged in and unplugged, a new anchor, a
  new home channel;
- the bench's own tools: a log read by two readers, a stale build packed.

## Parts

**The runner** (`bark-fw/scripts/`, Python 3, no dependencies) runs one
**scenario**: a file that names the build each board gets, a timed list
of actions, and the conditions that pass it. Its actions are those
`bench.py` has: flash a board, silence it in its bootloader, bring it
back, type a console command into it, and build it deaf to another
(`BARK_IGNORE`, `bringup-2026-11-06.md`), which makes a line on one desk.
It logs every board through one reader a port, with the host's time on
each line, and refuses to start while another process holds a port. Every
run gives its boards the image versions 1 to n, in the order the scenario
lists them, and checks the version each board reports after flashing.
A board keeps across runs the blocks of an image it was gathering and the
versions it gave up, both named by version alone, so before a run each
board forgets them (the bench build's `forget`).

**The standing checks** run on every scenario's logs, whatever it tests,
and any one fails the run:

- a reset the scenario did not ask for;
- a radio error, or a message dropped;
- a wakeup the protocol core still asked for once it had handled it
  (`stuck_wakeups`, `core-interface.md`, Time): the board's driver holds
  it back, and a core without the driver's guard would starve every other
  task (found 2026-11-28);
- a heartbeat skipped for a busy channel while no other board sent there,
  unless each of the board's checks before it read the channel: that is
  noise the board measured;
- the stack's free room below its margin (`core-interface.md`, Memory);
- a task polled more than 1000 times a second over a minute: two tasks
  that wake each other without end keep the processor from sleeping, and
  nothing else shows it (found 2026-11-26, at 76 000 a second);
- a gap in a board's log longer than its status line's period;
- a sleepy node that hears fewer of the anchor heartbeats it wakes for
  than a node that loses one in ten would hear, but for one run in a
  thousand: a listening receiver loses about one in ten
  (spec "Channel at boot"), and a node whose window is right loses no
  more;
- two boards whose clocks part by more than the 200 ppm the core allows
  two nodes' (spec "Heartbeat"), in boots of an hour or more. Each
  board's rate is measured against the host's clock, as how the least
  delay of a line, over a minute's lines at each end of the boot, moves,
  and the host's own rate cancels in the difference; boards built alike
  may all be far from the host's and pass. The report gives every
  board's rate and the source of its 32.768 kHz clock (roadmap D229,
  D230).

The checks are functions of log lines, tested on the host against
recorded logs.

**The bench build** is the node's firmware with a cargo feature, `bench`,
that no release sets. It logs each transmission, and adds commands on
the serial line and nothing else: send a text to a node, say what power the node is on, set the
transmit power, send a carrier on a channel, reboot, give what the
node's own lines do not, and forget the images other than its own
(`bark-fw/README.md`, "Bench build"). The feature lives in one module,
which the rest of the firmware names where the serial line's input goes,
where the node's application is made and between two of the driver's
steps, and in the update over the mesh, which forgets for it. A hook that cannot be added that way
is not added, and its test stays pending: pinning the home channel,
which the core takes only as it starts.

**The phone test** is an integration test of the app, run on the phone
over adb against a board: it pairs, sends, receives and gives the node an
image, in a set order, and reports each step.

## Acceptance tests

Run before a release.

| | test | passes when | time |
|---|---|---|---|
| A1 | boot and join | every board holds its three neighbours and a home channel | 5 min |
| A2 | a text along a line A, B, C | delivered and acknowledged each way within the bound of spec "Hand-over" for two hops | 10 min |
| A3 | mail to and from a sleepy node | delivered in the node's window; its own text arrives | 15 min |
| A4 | relay update | two relays install an image given to the third | 6 h |
| A5 | sleepy update | a sleepy node installs the image and is sleepy again on it || 20 h |
| A6 | three sleepy nodes on one anchor | all three install, the last within an hour of the first | 10 h |
| A7 | the phone | pairs, sends, receives, and updates the node it is paired with | 30 min |
| A8 | forged update | two relays take the offer of a third whose image's header nobody signed, refuse it once blocks 0 and 1 are in, and never install it | 30 min |
| A9 | many at once, and twice | four relays install a fifth's image at the same time; then a sixth is switched on with a newer one, and all five install it with no reset since their first. Six boards. Run 2026-11-25: every install done and confirmed, the first image in 3.6 to 7.7 h and the second in 4.1 to 10.6 h; a node that missed a block waited up to three hours for it | 22 h |
| A10 | the swap back | a relay that holds and serves its own image gathers a newer one built deaf, installs it, hears no node, resets, and is swapped back; it then holds and serves its own image as before, and never takes the newer one again. Run 2026-12-08: passed, the swap back 4 h after the start | 8 h |
| A11 | an upload left | a paired computer begins to give a relay an image and is stopped part way; with no paired phone linked for 600 s the relay drops what it holds, and then gathers the same image over the mesh. The scenario's file gives the computer's part. Run 2026-12-08: passed, dropped at 734 s, gathering 319 s later | 45 min |

## Stress tests

| | test | passes when |
|---|---|---|
| S1 | texts at three times the design rate while an update runs | none dropped; what is refused is refused at its sender with a time to retry; the update completes |
| S2 | the middle relay silenced during a text and during an update, then a sleepy node's anchor silenced | every text arrives or is refused at its sender; the download goes on from the blocks held |
| S3 | every board rebooted at random for hours during an update | the blocks gathered, the stored home channel and the mail held are there after each reboot; the update completes |
| S4 | a carrier on a relay's home channel | the relay moves within the time of spec "Channel moves", its sleepy node follows, and the channel's floor is back within two hours of the carrier's end |
| S5 | boards moved between USB and battery during a download and with mail queued | no mail lost; the download completes |
| S6 | two relays that hold the image on one home channel, one sleepy node | the relay that is not its anchor sends it no piece |
| S7 | mail to a silenced sleepy node until its holder is full | refused at the sender from then on; delivered when the node returns |
| S8 | every board at its lowest power | pending: on one desk every board hears every other with tens of dB to spare; needs attenuators or distance |
| S9 | light traffic for 72 h | every error count as at the start, beats a period apart, each channel's floor within 3 dB of its first hour's |

S5 tests the node's decisions with the power it is told it is on. Its
charger and USB detection are tested only where the hub can switch a
port's power, which is to be found out.

## When

- **Smoke**, 30 min: A1 to A3.
- **Night**: A4, A5 and one stress test in turn.
- **Weekend**: S9.

## Running a scenario

The scenarios are TOML files in `bark-fw/bench/`, as the simulator's
are; `bark-fw/scripts/scenario.py` describes the format. From `bark-fw/`:

    scripts/bench.py run bench/a1-boot.toml A=f4f5 B=3112 C=c367 D=bac7
    scripts/bench.py check target/bench/runs/a1-boot-<time>

A board the last run left in its bootloader has no serial port to find it
by, and is named by all twelve digits of its ID.

`run` builds every board's image, the bench build, signs it with the bench
key and packs it with the loader; puts every board in its bootloader;
flashes each in turn, alone on the air, has it forget, and puts it back
in its bootloader, since a new build's first boot goes on gathering what
its board kept and would offer it to the boards that forgot already;
then flashes each again and checks the version it reports; does the
actions; and judges the logs, each board's from its last flash before the
actions. A board brought back during a run forgets nothing.
Everything goes to `target/bench/runs/<scenario>-<time>/`, with the result
in `result.txt`.

`check` judges a directory of logs again, or any other with one log a
board, as `bench.py capture` writes them: `check DIR SCENARIO A=f4f5 ...`
names the boards, and `--stack-room` gives the stack's room where no run
recorded it. What needs the host's clock or the run's actions is reported
unchecked.

A board holds and serves its own image only where its scenario says
`serves`: otherwise every board would take the highest version of the run.
With `forged = "signature"` as well, one bit of the signature of the
header it holds is flipped. A node serves its own image only if its slot
hashes to the header, so a body that does not match a signed header is
not something a node serves; a header nobody signed is what a node
without the key can offer, and what A8 offers.
An image carries what its board was built with, its place and the board
it is deaf to, so a board that installs another's image takes those too;
the update scenarios are laid out for it.

`python3 -m unittest`, run in `bark-fw/scripts/`, tests the checks on
pieces of recorded logs, and every scenario file.
