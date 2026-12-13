#!/bin/sh
# The clock chip's probe on one board running the console
# (docs/clock-probe-2026-12-13.md): the count started, read, ten edges
# timed, and an edge kept across a soft reset, whose boot logs
# `clock: away`. Not a scenario: `scripts/bench.py run` builds the node,
# and the probe is the console's.
#
# From bark-fw/, with `scripts/bench.py capture DIR` logging in another
# terminal:
#
#     bench/clock-probe.sh ID [set]
#
# `set` starts the count first, which clears VL; without it the count
# runs on as found.
set -eu
id=$1
say() {
    python3 -I scripts/bench.py say "$id" "$1"
    sleep "$2"
}
if [ "${2:-}" = set ]; then
    say "clock set" 2
fi
say clock 2
# Ten edges, a second apart, and the first found.
say "clock edge 10" 14
say "clock mark reset" 10
# After the boot: the count went on.
say clock 2
