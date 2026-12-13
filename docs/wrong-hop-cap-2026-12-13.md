# The wrong-hop cap from 64 to 32, 2026-12-13

A relay drops a message it would have to send with more wrong hops than
its cap (spec "Hop count"). The cap is 64. `docs/long-searches-2026-12-13.md`
found that the copies a lost ACK leaves behind search on to the cap, so
that in the city cut 71 % of text airtime bought no delivery;
`docs/copy-cures-2026-12-13.md` measured that a cap of 32 cuts text
airtime by about a third in the city cut and a quarter in the district,
with deliveries within the seed-to-seed noise (96.40 % of the texts
written delivered at 64, 96.31 % at 32), at 14 to 21 more texts lost at
the cap of about 7 500, and that 16 begins to cost deliveries. The owner
cleared the change the same day: the scenarios that would fail at 32 "are
all quite unrealistic"; a later image may raise the cap to 64 for a
continental deployment.

This note holds the plan and each step as it is done.

## 1. The change, as it is and as it will be

**Where 64 came from.** Roadmap D220 (2026-11-14) introduced `wrong` and
measured caps of 255, 64, 48, 32, 16 and 8 in the dense city
(`dense-power.toml`), the meshes, the strip, the ring and the corridor.
Delivered texts at cap 255 took 0 / 1 / 2 wrong hops at p50 / p90 / p99;
0.04 % needed more than 48. Caps 32 and 16 lost 1 and 2 texts of the mesh
burst's seed 5, which needed 42, 45 and 34 wrong hops round a gap: "45 is
the largest any text through a gap needed, and 48 left 3 to spare". The
user chose 64. `docs/two-way-neighbours-2026-12-10.md` later found that
0.3 % of delivered texts in the city arrived after more than 32 wrong hops.

**Why 32 holds now.** Since then the copies have been measured as the
main cost of the long searches (above), and the cities have homes, noise
by place and lopsided links, none of which D220's runs had. A cap is a
trade: each wrong hop it allows is spent by every copy and every search
for a node nobody reaches, while only the rare search round a wide gap
needs it. The mesh scenarios are measured again here (section 4) to say
what 32 costs round a gap today.

| what | is | will be |
|---|---|---|
| spec "Hop count" | "The cap is 64, a node's setting; the byte holds 255 (roadmap D220)." | the cap is a node's setting, 32 by default; a measured choice for networks of the size simulated, with what it costs, and that a larger deployment may raise it by an update; nodes with different caps work together, each dropping by its own |
| spec "Bounds", cost of a search | "the wrong-hop cap ends a search after 64 hand-overs away from its destination (roadmap D36, D220)" | after the cap's number, 32 by default (roadmap D36, D220, D290) |
| spec "Bounds", hand-overs per message | (c + 1)(R − 1) + c for a cap c | unchanged: it names no number |
| spec "Why the search finds a path" | "no more wrong hops than the cap of hop count"; a lost record or a split ends "at a cap" | unchanged: it names no number |
| spec "Overload waits" | a message ends "at a cap" | unchanged |
| spec "Capacity and sizing" | a text's cost, 9 s·km² in 4 km² and 16 s·km² over 28 km², measured at the cap of 64; "the 1 % whose search goes round longest carry about two thirds of all texts' airtime" | says the figures were measured at 64 and what 32 does to them (section 4): lower cost, so the model's capacity is on the safe side; the model is not recomputed |
| spec "Packet formats", `wrong` | one byte, 0 to 255 | unchanged: the byte still holds any cap a node may be given |
| roadmap D220 | "a relay that would send more than the cap, 64, drops the message"; "Cap 64 chosen by the user 2026-11-14" | marked *Revised by D290: the cap is 32.* |
| roadmap D256, D280, D283 | cite the cap without its number (D280 quotes 64 in its reasoning about exceptions, which holds at any cap) | unchanged |
| roadmap | | D290: the cap goes to 32, with the measurements |
| `bark-proto` `node.rs` `WRONG_HOP_CAP` | 64, its comment D220's reasoning | 32, its comment this note's |
| `bark-proto` `Numbers::wrong_hop_cap` | the node's setting, default `WRONG_HOP_CAP` | unchanged |
| test `the_default_wrong_hop_cap` (`relay/tests.rs`) | asserts 64, cites D220 | asserts 32, cites D290 |
| other tests that count to the cap | `a_wrong_hop_past_the_cap_ends_the_message`, `a_return_to_a_parent_out_of_the_table_is_a_wrong_hop`, `a_held_return_without_its_record_is_counted_as_any_return`, `a_message_past_the_wrong_hop_cap_is_still_delivered` set their own cap or read the setting | unchanged |
| `bark-sim` `[protocol] wrong_hop_cap` | a scenario key; no scenario sets it; `overrides_apply` overrides it to 32 | the key stays; the test overrides it to 64, so it still tests an override |
| `bark-fw` | takes `Config::DEFAULT`; no stored setting, no console command, nothing on the phone link sets it | unchanged; the image built after this carries 32 |
| `docs/node.md`, `docs/core-interface.md`, `docs/phone-link.md`, `docs/usb.md`, `site/manual.html` | do not name the cap | unchanged |

**Versions.** The air format stays 1: `wrong` is the same byte with the
same meaning; only a node's setting changes. No stored layout, link table
or app build changes.

**A mixed network.** Each relay compares the count it would send with its
own cap (`forward.rs` `count`). A relay with cap 64 hands on a message
with up to 64 wrong hops; a relay with cap 32 that takes one with more
than 32 drops it at its next hand-over, a hop toward the destination or
to the addressed node included, unless it owns the destination and
delivers it to its node, which no cap binds. So in a network of both a
search ends between its 33rd and 65th wrong hop, at the first relay with
cap 32 it reaches after its 32nd; nothing else differs. Before the first
deployment every board takes the same image, so no network mixes them;
after it, an image that changes the cap needs no two-step release: no
node misreads another's counts, and a network part-way through an update
behaves as above.

## 2. The specification

"Hop count" says the cap is a node's setting, 32 by default, measured
and not derived, what it saves, what it costs (the mesh's texts below),
that a larger deployment may raise it by an update, and how nodes with
different caps work together. "Bounds" gives 32 as the default.
"Capacity and sizing" says its text costs were measured at 64 and what 32
does to them. Roadmap D290 holds the change and its measurements; D220 is
marked revised by it.

## 3. The code

`node.rs` `WRONG_HOP_CAP` is 32, its comment this note's reasoning. The
one test that encoded 64, `the_default_wrong_hop_cap`, asserts 32 and
cites D290; the simulator's `overrides_apply` overrode the cap to 32 and
now overrides it to 64, so that it still tests an override. Nothing else
changes; the other tests that count to the cap set their own or read the
setting.

## 4. Measurements

Release builds of `main` `9d800102` (cap 64) and of this branch (cap 32),
no other difference. Texts written after the settle time; *in TTL* the
share delivered of those written a delivery TTL (600 s) before the end;
*air* the airtime of every DATA and ACK of the texts (the message table's
`airtime_s`); *wrong* the wrong hops a delivered text arrived with
(`dst_wrong`). Each cell gives the seeds in order. Both builds give the
copy-cures note's baseline and cap-32 rows to the text, as they should:
its switch set the same number.

**The city cut**, `review-s4-small` (4 km², settled hour 2 700 to
6 300 s), seeds 1 to 3:

| cap | delivered | of written | in TTL % | lost: cap, failed return, return unheard | air s | s per delivered |
|---|---:|---:|---:|---|---:|---:|
| 64 | 2 527 / 2 526 / 2 491 | 96.7 / 95.8 / 96.7 % | 98.2 / 97.3 / 97.8 | 7, 4, 3 / 12, 8, 2 / 5, 4, 2 | 17 950 / 17 194 / 18 548 | 7.10 / 6.81 / 7.45 |
| 32 | 2 535 / 2 532 / 2 486 | 96.9 / 96.1 / 96.0 % | 98.4 / 97.8 / 97.1 | 9, 2, 4 / 15, 4, 3 / 17, 10, 4 | 10 024 / 10 531 / 15 288 | 3.95 / 4.16 / 6.15 |

| cap | fetch air s | reply air s | fetches answered | wrong p50 / p99 / max | delivered with more than 32 |
|---|---:|---:|---:|---|---:|
| 64 | 4 805 / 4 480 / 10 648 | 17 584 / 14 565 / 16 918 | 1 211 / 1 181 / 1 084 | 0 / 18 / 64, 0 / 13 / 60, 0 / 17 / 63 | 11 / 4 / 8 |
| 32 | 1 905 / 3 841 / 6 446 | 4 309 / 4 646 / 4 513 | 1 204 / 1 165 / 1 098 | 0 / 14 / 31, 0 / 13 / 29, 0 / 16 / 31 | 0 |

Pooled: 7 544 against 7 553 delivered, 96.40 against 96.31 % of the texts
written; text air 53 692 against 35 843 s, −33 %, 7.12 against 4.75 s a
delivered text; reply air −73 %, fetch air −38 %; lost at the cap 24
against 41. At 64, 23 delivered texts (0.30 %) arrived after more than 32
wrong hops; at 32 none can, and the deliveries are the same within the
seed-to-seed noise: the other copies and searches deliver nearly all of
those texts within the cap.

**The district**, `district` (2.8 km², from 900 s), seeds 1 and 2:

| cap | delivered | in TTL % | lost | air s | s per delivered | fetch / reply air s | wrong max, more than 32 |
|---|---:|---:|---|---:|---:|---|---|
| 64 | 444 / 470 | 95.3 / 94.9 | cap 1, failed return 1 / failed return 2 | 2 075 / 3 805 | 4.67 / 8.10 | 776, 1 434 / 149, 769 | 57, 1 / 62, 5 |
| 32 | 435 / 471 | 93.5 / 95.5 | none / cap 2 | 2 071 / 2 337 | 4.76 / 4.96 | 140, 520 / 146, 293 | 26, 0 / 31, 0 |

Pooled: 914 against 906 delivered, text air −25 %.

**The full city**, `s4-capacity` (28 km², 5 331 relays, 20 000 people, at
the design rate, settled hour 2 700 to 6 300 s), seed 1 only, the two
runs one after the other (3.5 GB each; 37 and 24 minutes):

| | cap 64 | cap 32 |
|---|---:|---:|
| texts written | 18 367 | 18 360 |
| delivered | 17 477 (95.15 %) | 17 492 (95.27 %) |
| in TTL | 96.7 % of 15 147 | 96.5 % of 15 125 |
| lost: wrong-hop cap | 106 | 202 |
| lost: failed return, return unheard, return seen | 83, 28, 2 | 37, 26, 0 |
| in flight at the end | 644 | 583 |
| text air | 218 457 s | 107 660 s (−51 %) |
| per delivered text | 12.50 s | 6.15 s |
| top 1 % of texts' share of their air | 51.5 % | 34.8 % |
| all airtime in the run | 515 692 s | 289 647 s (−44 %) |
| fetch / reply air | 53 016 / 126 702 s | 26 535 / 37 785 s |
| fetches answered | 8 194 | 8 217 |
| latency p50 / p90 | 8.4 / 183 s | 5.2 / 103 s |
| busiest node's share of time on air after the settle time | 7.64 % | 5.92 % |

Wrong hops of the delivered texts at cap 64, by eights: 0–7 16 694,
8–15 496, 16–23 105, 24–31 72, 32–39 43, 40–47 24, 48–55 24, 56–63 17,
64 2. 106 (0.61 %) took more than 32, twice the city cut's share; 104 of
them went to a home, all to destinations the run counts reachable, with a
median of 123 hand-overs and 147 s, against 8.4 s for all. At 32 the
deliveries are 15 more and the share within the TTL 0.2 points less,
about 30 texts: one seed, inside the 1 % a seed moves between rules in
the cuts. What 32 costs is the texts ended at it, 96 more, of which the
failed returns, 46 fewer, and the texts still in flight, 61 fewer, make
up most: overall 46 more texts lost of 18 360 (0.25 %), against half the
airtime. The full city does not lose deliveries beyond the noise.

**Round a gap.** The meshes, `mesh-burst` and `mesh-spread` (25 relays at
random in a 2.5 km square, a leaf at each, shadowing drawn per seed),
seeds 1 to 10, are the scenarios where D220 found texts that needed 42 to
45 wrong hops. The ring and the corridor, seeds 1 to 3, were run too.

| scenario | cap 64 delivered | cap 32 delivered | where they differ |
|---|---|---|---|
| mesh burst, seeds 1–10 | 100 each but seed 5: 98 | 100 each but seed 5: 96 | seed 5 |
| mesh spread, seeds 1–10 | 90 each but seeds 3 and 5: 89 | 90 each but seed 3: 89, seed 5: 87 | seed 5 |
| ring, seeds 1–3 | 3 585 / 3 899 / 3 900 | the same, to the text | none: at most 6 wrong hops |
| corridor, seeds 1–3 | 118 each | the same | none: no wrong hop |

On seeds other than 5 the meshes give the same result to the text: no
delivered text there took more than 12 wrong hops. On seed 5 the texts
that differ are all from leaf L17 to leaf L23, a destination the
scenario counts as unreachable from L17 and counts apart: at the start
no chain of relays that hear each other joins their relays, and what
arrives does so over links that hold only at times. At 64, two of four
such texts in each mesh arrived after 42 and 48 (burst) and 42 and 41
(spread) wrong hops, 125 to 160 hand-overs and 64 to 110 s; at 32 they end
at the cap or in a return seen. Texts to destinations the scenario counts
reachable: every one delivered at both caps.

**What argues against 32.** The texts it ends were delivered at 64 after
long searches: in the full city 0.61 % of the delivered texts took more
than 32 wrong hops, and a text to a node only fleeting links reach, as in
the meshes' seed 5, is lost where 64 found it after 41 to 48. In the
full city the copies and searches 32 ends instead deliver as many texts,
on one seed; more seeds of S4 were not run. The simulator gives senders
their destinations' addresses by an oracle and has no city edge beyond
28 km²; stale addresses would favour the lower cap, a wider gap the
higher (`docs/copy-cures-2026-12-13.md`, "What was not measured").

## 5. Checks

As CI runs them, on this branch: `cargo fmt --all -- --check`, `cargo
clippy --workspace --all-targets -- -D warnings`, `cargo test
--workspace`, `scripts/release-changed-test.sh`; in `bark-fw` its `fmt`
check, the logic's tests on the host, both `clippy` runs and the release
build: all pass. The image is 596 608 bytes, 39 blocks over the mesh.
