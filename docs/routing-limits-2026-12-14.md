# Three routing limits, measured and stated (2026-12-14)

Roadmap D300. Three places where the specification left a case open were
measured in the simulator, and each is stated in the specification
rather than mended: a relay about to turn sleepy leaves its place
without an owner while it flushes ("Sleepy nodes", Turning sleepy); the
record of a message waiting for such a refuser is not held against
eviction ("Message records"); the heard table's 256 entries are now
derived ("Heard table").

The counters were built on a measuring branch,
`gaps-measure-2026-12-14`, and are not on `main`. Seeds 1, 2 and 3 of
each scenario; district runs 5400 s.

## A relay about to turn sleepy

Two unit sequences show the case. A relay about to turn sleepy that is
offered a message addressed 3 m from it takes it, does not queue it for
delivery, and sends it on to its nearest neighbour. A neighbour 27 m
from the address, which has heard the relay's leaving heartbeat, does
not own the message either, as the leaving relay still counts as holding
mail and is nearer; with no other neighbour it hands it back.

In the simulator:

| scenario | leaves with mail, per seed | flush p50 / p90 / max | texts whose nearest relay was the leaver that reached it while it left | sleepy nodes that took a leaving relay as anchor |
|---|---|---|---|---|
| district | 33 / 24 / 28 | 0.5 / ≤ 0.9 / ≤ 3.3 s | 0 / 0 / 0 | 0 / 0 / 1 |
| district-install | 33 / 25 / 27 | 0.5 / ≤ 0.9 / ≤ 2.1 s | 0 / 0 / 0 | 0 / 0 / 0 |
| district-x64 | 121 / 133 / 101 | 37–62 / 341–362 / 600 s | 1 / 1 / 0, of about 54 000 texts a seed | 10 / 4 / 15 |

A relay leaves only while it holds mail to flush; with none it turns
sleepy at once. At 64 times the design rate, texts addressed within
50 m of a relay while it left, 1570 to 1807 a seed, were delivered as
often as the rest (91–92 % of those resolved, against 82 % of all
texts). At the end of leaves of 10 s or more, 55 % of the neighbour
entries of the leaving relay said it was leaving (5085 of 9318).

Two mends were built and measured:

- *The leaving relay refuses* a new message it would own but for
  leaving, so that its sender waits for it.
- *A leaving neighbour takes no mail*: it neither keeps a node from
  owning a place nor is taken as a new anchor, while a sleepy node keeps
  it as its anchor through the flush.

Neither changed a single decision: each run was the same as without it,
to the event, in all nine runs of the three scenarios. With a heartbeat
sent at once when a relay begins to leave, either mend still changed
nothing in six runs of each.

## A message waiting for a refuser

In 30 runs of the three scenarios no message waited for a refuser about
to turn sleepy. With the heartbeat at once, two messages waited in six
runs at 64 times the design rate, 63 s and 451 s, while 14 and 15 new
records came at that relay; both were released and delivered.

The most new records a relay made in any ten minutes after the settle
time:

| scenario | most per seed | p99 of relays |
|---|---|---|
| district | 45 / 51 / 58 | 25–26 |
| dark-groups | 56 / 68 / 78 | 28–30 |
| s4-capacity | 77 / 71 / 73 | 33–35 |
| dense | 88 / 83 / 83 | 47–49 |
| district-x64 | 319 / 313 / 279 | 233–247 |

No relay came near 546 in ten minutes; no record of a waiting message
was evicted.

## The heard table

Entries heard within the last two beat periods, at each running relay,
sampled once a minute after the settle time:

| scenario | mean | most per seed | most sleepy nodes naming one relay their anchor |
|---|---|---|---|
| district | 3.0–3.2 | 55 / 42 / 43 | 13 |
| district-x64 | 2.7–2.9 | 53 / 34 / 34 | 14 |
| dense | 5.5–5.7 | 84 / 88 / 84 | 37 |
| s4-capacity | 9.1 | 114 / 120 / 103 | 49 |
| grid-down (seed 1) | 8.7 | 114 | 54 |
| dark-groups | 14.6–15.8 | 125 / 145 / 225 | 58 |

No table was full and no entry was ever given up for a newcomer, so no
delivery waited for it. In s4-capacity 99 % of samples were under 64
entries. The 225 was one relay beside dark-groups' building of 400
people.

## What could not be measured

- grid-down's four-hour outage turned no relay sleepy, so it says
  nothing of the first two limits; dense-power was not run.
- The eviction of a waiting message's record was not seen; the churn
  measured does not reach it.
- About three texts a seed addressed near a leaving relay at 64 times
  the design rate were dropped for reasons not traced; they look like
  the overload's.
