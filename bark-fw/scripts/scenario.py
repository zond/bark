"""Scenarios on the bench's boards: builds, timed actions, and what passes them.

docs/bench-suite-2026-11-13.md. Run through scripts/bench.py from bark-fw/:

    scripts/bench.py run bench/a1-boot.toml A=f4f5 B=3112 C=c367 D=bac7
    scripts/bench.py check target/bench/runs/a1-boot-20261113-210000
    scripts/bench.py check LOGDIR bench/a1-boot.toml A=f4f5 ...

`run` builds a bench build for each board, the boards' image versions 1
to n in the order the scenario lists them; has each board, alone on the
air, forget the images earlier runs left it, and a fresh board all it
stored; flashes each board with the
loader and its image and checks the version it reports; logs every board
through one reader a port, does the scenario's actions at their times,
and then judges the logs: the standing checks (checks.py) and the
scenario's own conditions. It refuses to start
while another process holds a board's port. Everything goes to
target/bench/runs/<scenario>-<time>/: a log for each board, `run.json`
(the boards, their builds, the run's start and end) and `actions.jsonl`
(each action when it was done, and what its expected line held).

`check` judges a directory of logs again without a board: one a run wrote,
or any other with one log for each board (named so that its name holds the
board's ID, as `bench.py capture` writes them). Conditions that need the
host's clock or a run's actions are reported unchecked where the logs lack
them.

A scenario is a TOML file, as the simulator's are, which Python reads
without a package (tomllib):

    about = "one line"
    duration_s = 300.0          # from the run's start, once every board runs
    seed = 1                    # for actions at random times
    waits_for = ["..."]         # firmware it needs that main lacks: `run` refuses

    [[boards]]                  # in this order the builds take versions 1, 2, ...
    name = "A"                  # the label on the command line, A=ID
    place_m = -150.0            # built in, metres east of the desk; else GPS
    deaf_to = "C"               # BARK_IGNORE: drops every frame of C
    env = { BARK_ON_BATTERY = "1" }
    serves = false              # holds its image to serve over the mesh
    forged = "signature"        # with serves: that image's signature spoiled
    silent = false              # kept in its bootloader for the run
    on_boot = ["..."]           # console commands typed at each boot
    fresh = false               # its store erased in the setup: nothing stored

    [[actions]]
    at_s = 60.0
    board = "A"                 # or a variable naming a board
    do = "say"                  # say; watch (the latest line, else the next);
                                # off; on (copies the board's UF2 again)
    command = "text ${C.id} ${C.lat} ${C.lon} hello"
    name = "ac"                 # its time and its captures: ${ac.id}
    expect = '^bench: send id=(?P<id>[0-9a-f]{8}) .*taken'
    expect_s = 10.0             # a line not seen in time fails the run;
                                # the next action waits for it
    every_s = [600.0, 1800.0]   # again after a wait drawn from this range
    until_s = 14400.0           # until then
    boards = ["A", "B"]         # instead of board: one drawn each time

    [[pass]]                    # every one must hold
    board = "C"                 # or boards = [...], each must hold
    line = 'message id=${ac.id}'
    after = "ac"                # from that action; else the run's start
    from = '^store Stored'      # then from the board's first such line,
                                # which within_s counts from
    within_s = 6.3              # for so long; else to the run's end
    count = 1                   # at least so many lines
    most = 1                    # and no more
    distinct = false            # count values of the line's (?P<v>...),
                                # not lines
    absent = false              # no such line instead
    last_boot = false           # in the log's last boot only
    seen_at = { boards = ["B"], line = '...(?P<v>..)' }
                                # each value of the line's (?P<v>...) also
                                # in a line of one of those boards, to the
                                # run's end
    # or: any = [{...}, {...}]  one of these
    # or: kept = { before = '...(?P<v>..)', after = '...(?P<v>..)', compare = "same" }
    #     at each reboot, the last `before` of the old boot against the
    #     first `after` of the new one, "same" or "not_less"; with
    #     unless = '...', not at a reboot whose old boot logged that;
    #     it fails if no reboot is so compared
    # or: slots = { within_ms = 300 }
    #     at each reboot, the relay's first slot heartbeat of the new boot
    #     on the last schedule of the old one, stepped on by whole
    #     intervals and a channel each, within so many ms on the host's
    #     clock (checks.slot_kept); it fails if no reboot is so compared

    [checks]
    skip = { heartbeat = "why" }  # a standing check the scenario defeats by design

The window of a condition starts, without `after`, when the run's setup
first flashed a board, and the standing checks read each board's log from
its flash on: what came before is its old image's, and its forgetting.

Variables are written ${name} in a command, a board or a line: for each
board <label>.id (twelve hex digits), <label>.id_dec (as the firmware's
NodeId prints, `186, 230, ...`), <label>.id_hex (as its bytes print in
hex, `ba, e6, ...`), <label>.version, and <label>.lat and
<label>.lon in degrees, the desk's where no place is built in; nowhere.lat
and nowhere.lon, a place 2 km east of the desk where no board stands; for each named action
its expect's groups, <name>.<group>; and in an action ${n}, how many
times it has been done, this time too, from 1. In a line they match
literally.

The core takes a message once: its ID is its address's and its payload's
(spec "Packet formats"), and the same words to the same node a second
time are given back for no way. A repeated `text` therefore carries
${n} in its words, and a file whose repeated text lacks it is refused.
"""

from __future__ import annotations

import argparse
import json
import random
import re
import subprocess
import sys
import threading
import time
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

import bench
import checks

RUNS = bench.OUT / "runs"
# Metres east of the desk: a place for a text nobody can deliver.
NOWHERE_M = 2000.0
# From the copy of a UF2 to the version in the board's log: the copy, the
# boot, and the first 10 s report, which repeats the banner's version for a
# host that reopened the port late (bark-fw/src/boot.rs); with room.
BOOT_S = 60.0
# A board sent to its bootloader has been seen to run its image again 5 s
# later (a89b, 2026-12-16): watched twice as long, and put back twice.
SILENT_S = 10.0
SILENT_TRIES = 3
# A board answers `forget` within a second of reading it, and a second
# boot comes within 3 s of the first; said at most four times.
FORGET_S = 15.0
FORGET_TRIES = 4
VERSION = re.compile(r"(?:image version |\bimage_version=)(\d+)\b")
# The bench build's answer to `forget` (bark-fw/README.md, "Bench build").
FORGOT = re.compile(r"^bench: (forgot the image gathered|forget refused: (?P<why>.*))")
# Its answer to `forget store`.
FORGOT_STORE = re.compile(r"^bench: (forgot the store|forget store refused: (?P<why>.*))")
VAR = re.compile(r"\$\{([A-Za-z_][\w]*(?:\.[\w]+)?)\}")


class Bad(Exception):
    """A scenario file that says something wrong."""


# ---- the file --------------------------------------------------------------------


@dataclass
class Board:
    name: str
    place_m: float | None = None
    deaf_to: str | None = None
    env: dict[str, str] = field(default_factory=dict)
    serves: bool = False
    forged: str | None = None
    silent: bool = False
    on_boot: list[str] = field(default_factory=list)
    fresh: bool = False


@dataclass
class Action:
    at_s: float
    do: str
    board: str | None = None
    boards: list[str] = field(default_factory=list)
    command: str | None = None
    name: str | None = None
    expect: str | None = None
    expect_s: float = 10.0
    every_s: tuple[float, float] | None = None
    until_s: float | None = None


@dataclass
class Scenario:
    name: str
    about: str
    duration_s: float
    boards: list[Board]
    actions: list[Action]
    passes: list[dict]
    seed: int = 1
    waits_for: list[str] = field(default_factory=list)
    skip: dict[str, str] = field(default_factory=dict)

    def board(self, name: str) -> Board:
        return next(b for b in self.boards if b.name == name)


def take(d: dict, keys: set[str], what: str) -> None:
    unknown = set(d) - keys
    if unknown:
        raise Bad(f"{what}: unknown {', '.join(sorted(unknown))}")


# What the runner builds in from the board's own fields.
RUNNER_SETS = ("BARK_IMAGE_VERSION", "BARK_IGNORE", "BARK_LAT", "BARK_LON", "BARK_BENCH_ONLY")
# How long after a command is typed a reboot under way shows its first
# line, at most: the bootloader's and the loader's time, about 3 s.
ECHO_S = 5.0
CONDITION_KEYS = {"board", "boards", "line", "after", "from", "within_s", "count", "most", "distinct", "absent", "last_boot",
                  "any", "kept", "slots", "seen_at", "why"}


def check_condition(c: dict, boards: set[str], actions: set[str], what: str) -> None:
    take(c, CONDITION_KEYS, what)
    if "any" in c:
        if set(c) - {"any", "why"} or not c["any"]:
            raise Bad(f"{what}: `any` stands alone and lists conditions")
        for i, sub in enumerate(c["any"]):
            check_condition(sub, boards, actions, f"{what}, any {i + 1}")
        return
    named = [c["board"]] if "board" in c else c.get("boards", [])
    if not named or ("board" in c and "boards" in c):
        raise Bad(f"{what}: give board or boards")
    for b in named:
        if b not in boards:
            raise Bad(f"{what}: no board {b}")
    if sum(k in c for k in ("line", "kept", "slots")) != 1:
        raise Bad(f"{what}: give line, kept or slots")
    if "slots" in c:
        take(c["slots"], {"within_ms"}, f"{what}, slots")
        if not isinstance(c["slots"].get("within_ms"), (int, float)) or c["slots"]["within_ms"] <= 0:
            raise Bad(f"{what}: slots takes within_ms, above 0")
    if "most" in c and ("line" not in c or c.get("absent") or c["most"] < c.get("count", 1)):
        raise Bad(f"{what}: most goes with a line, not absent, and no fewer than count")
    if "kept" in c:
        take(c["kept"], {"before", "after", "compare", "unless"}, f"{what}, kept")
        if c["kept"].get("compare", "same") not in ("same", "not_less"):
            raise Bad(f"{what}: compare is same or not_less")
        for k in ("before", "after"):
            if "(?P<v>" not in c["kept"].get(k, ""):
                raise Bad(f"{what}: kept's {k} needs a group (?P<v>...)")
    if c.get("after") not in (None, *actions):
        raise Bad(f"{what}: after names no action")
    if "from" in c and "line" not in c:
        raise Bad(f"{what}: from goes with line")
    if c.get("distinct") and ("(?P<v>" not in c.get("line", "") or c.get("absent")):
        raise Bad(f"{what}: distinct needs a line with a group (?P<v>...), not absent")
    if "seen_at" in c:
        take(c["seen_at"], {"boards", "line"}, f"{what}, seen_at")
        if "(?P<v>" not in c.get("line", "") or "(?P<v>" not in c["seen_at"].get("line", "") or c.get("absent"):
            raise Bad(f"{what}: seen_at needs a line with a group (?P<v>...), and its own, not absent")
        for b in c["seen_at"].get("boards", []):
            if b not in boards:
                raise Bad(f"{what}: seen_at, no board {b}")
        re.compile(VAR.sub("x", c["seen_at"]["line"]))
    for k in ("line", "from"):
        if k in c:
            re.compile(VAR.sub("x", c[k]))


def load(path: str | Path) -> Scenario:
    p = Path(path)
    with open(p, "rb") as f:
        d = tomllib.load(f)
    take(d, {"name", "about", "duration_s", "seed", "waits_for", "boards", "actions", "pass", "checks"}, p.name)
    boards = []
    for b in d.get("boards", []):
        take(b, {"name", "place_m", "deaf_to", "env", "serves", "forged", "silent", "on_boot", "fresh"}, f"board {b.get('name')}")
        if not re.fullmatch(r"[A-Za-z_]\w*", b.get("name", "")):
            raise Bad("a board's name is a word")
        env = b.get("env", {})
        bad = [k for k in env if not k.startswith("BARK_") or k in RUNNER_SETS or not isinstance(env[k], str)]
        if bad:
            raise Bad(f"board {b['name']}: env {', '.join(bad)}: BARK_ variables as strings, none the runner sets")
        boards.append(Board(**b))
    names = {b.name for b in boards}
    if len(names) != len(boards) or not boards:
        raise Bad("boards: none, or two of one name")
    for b in boards:
        if b.deaf_to is not None and b.deaf_to not in names:
            raise Bad(f"board {b.name}: deaf to no board {b.deaf_to}")
        if b.forged is not None and (b.forged != "signature" or not b.serves):
            raise Bad(f"board {b.name}: forged is \"signature\", on a board that serves")
    actions = []
    for i, a in enumerate(d.get("actions", [])):
        what = f"action {i + 1}"
        take(a, {"at_s", "do", "board", "boards", "command", "name", "expect", "expect_s", "every_s", "until_s"}, what)
        a = dict(a)
        if "every_s" in a:
            a["every_s"] = tuple(a["every_s"])
            if len(a["every_s"]) != 2 or not 0 < a["every_s"][0] <= a["every_s"][1] or "until_s" not in a:
                raise Bad(f"{what}: every_s is [least, most] with until_s")
        act = Action(**a)
        if act.do not in ("say", "watch", "off", "on"):
            raise Bad(f"{what}: do is say, watch, off or on")
        if (act.do == "say") != (act.command is not None):
            raise Bad(f"{what}: a command goes with say alone")
        if act.do == "watch" and (act.expect is None or act.name is None):
            raise Bad(f"{what}: watch takes expect and name")
        if (act.board is None) == (not act.boards):
            raise Bad(f"{what}: give board or boards")
        for b in act.boards + ([act.board] if act.board and not VAR.search(act.board) else []):
            if b not in names:
                raise Bad(f"{what}: no board {b}")
        if act.expect is not None:
            re.compile(VAR.sub("x", act.expect))
        if act.every_s is not None and act.command and act.command.startswith("text ") and "${n}" not in act.command:
            raise Bad(f"{what}: a repeated text carries ${{n}}: the same words to the same node are one message")
        actions.append(act)
    named = {a.name for a in actions if a.name}
    passes = d.get("pass", [])
    for i, c in enumerate(passes):
        check_condition(c, names, named, f"pass {i + 1}")
    c = d.get("checks", {})
    take(c, {"skip"}, "checks")
    skip = c.get("skip", {})
    unknown = set(skip) - {"reset", "radio", "core", "stack", "gap", "heartbeat", "anchor", "clock", "polls"}
    if unknown:
        raise Bad(f"checks: no standing check {', '.join(sorted(unknown))}")
    return Scenario(
        name=d.get("name", p.stem),
        about=d.get("about", ""),
        duration_s=float(d["duration_s"]),
        boards=boards,
        actions=actions,
        passes=passes,
        seed=d.get("seed", 1),
        waits_for=d.get("waits_for", []),
        skip=skip,
    )


def timeline(s: Scenario) -> list[tuple[float, Action, str, int]]:
    """Every action as (time from the start, action, board, how many times
    it has been done then, from 1), in order, the repeated ones at their
    drawn times."""
    rng = random.Random(s.seed)
    out = []
    for a in s.actions:
        t = a.at_s
        n = 0
        while True:
            board = a.board if a.board is not None else rng.choice(a.boards)
            n += 1
            out.append((t, a, board, n))
            if a.every_s is None:
                break
            t += rng.uniform(*a.every_s)
            if t > a.until_s:
                break
    out.sort(key=lambda e: e[0])
    return out


# ---- variables -------------------------------------------------------------------


def id_dec(node: str) -> str:
    return ", ".join(str(int(node[i : i + 2], 16)) for i in range(0, 12, 2))


def board_vars(ids: dict[str, str], versions: dict[str, int], boards: list[Board] = []) -> dict[str, str]:
    out = {}
    # No board stands there or within the owner radius of 50 m of it
    # (spec "Owner"), so a text addressed there finds no way.
    out["nowhere.lat"], out["nowhere.lon"] = bench.place(NOWHERE_M)
    for b in boards:
        # A board with no place built in is on the desk.
        out[f"{b.name}.lat"], out[f"{b.name}.lon"] = bench.place(b.place_m or 0.0)
    for label, node in ids.items():
        out[f"{label}.id"] = node
        out[f"{label}.id_dec"] = id_dec(node)
        out[f"{label}.id_hex"] = ", ".join(node[i : i + 2] for i in range(0, 12, 2))
        if label in versions:
            out[f"{label}.version"] = str(versions[label])
    return out


def fill(text: str, vars: dict[str, str], escape: bool) -> str | None:
    """`text` with its variables filled; None if one is unknown."""
    missing = False

    def one(m: re.Match) -> str:
        nonlocal missing
        v = vars.get(m.group(1))
        if v is None:
            missing = True
            return ""
        return re.escape(v) if escape else v

    out = VAR.sub(one, text)
    return None if missing else out


# ---- judging the logs ------------------------------------------------------------


@dataclass
class Run:
    """What the judging knows of a run: each label's log, the variables,
    the actions' times by name, and on the host's clock (None for logs
    without it) the run's start, when its boards first left their old
    images, and its end."""

    logs: dict[str, checks.Log]
    vars: dict[str, str]
    acted: dict[str, float]
    start: float | None
    end: float | None


def lines_in(log: checks.Log, lo: float | None, hi: float | None) -> list[checks.Line]:
    if lo is None and hi is None:
        return log.lines
    return [x for x in log.lines if x.host is not None and (lo is None or x.host >= lo) and (hi is None or x.host <= hi)]


def judge(c: dict, run: Run) -> tuple[str, str]:
    """One condition: (PASS, FAIL or UNCHECKED, what was seen)."""
    if "any" in c:
        got = [judge(sub, run) for sub in c["any"]]
        if any(k == "pass" for k, _ in got):
            return "pass", next(w for k, w in got if k == "pass")
        kind = checks.UNCHECKED if any(k == checks.UNCHECKED for k, _ in got) else checks.FAIL
        return kind, "; ".join(w for _, w in got)
    boards = [c["board"]] if "board" in c else c["boards"]
    lo = run.start
    if "after" in c:
        lo = run.acted.get(c["after"])
        if lo is None:
            return checks.UNCHECKED, f"no time for the action {c['after']}"
    hi = run.end if "within_s" not in c else (lo + c["within_s"] if lo is not None else None)
    if "within_s" in c and lo is None:
        return checks.UNCHECKED, "a time limit, and logs without the host's clock"
    seen = []
    for b in boards:
        log = run.logs.get(b)
        if log is None:
            return checks.UNCHECKED, f"no log for {b}"
        if (lo is not None or hi is not None) and not log.host_time:
            return checks.UNCHECKED, f"{b}: a time window, and a log without the host's clock"
        if "kept" in c or "slots" in c:
            kind, what = kept(c["kept"], log, lo, hi) if "kept" in c else slots(c["slots"], log, lo, hi)
            if kind != "pass":
                return kind, f"{b}: {what}"
            seen.append(f"{b}: {what}")
            continue
        pattern = fill(c["line"], run.vars, escape=True)
        if pattern is None:
            return checks.UNCHECKED, f"{c['line']}: a variable no run gave"
        r = re.compile(pattern)
        b_lo, b_hi = lo, hi
        if "from" in c:
            begin = fill(c["from"], run.vars, escape=True)
            if begin is None:
                return checks.UNCHECKED, f"{c['from']}: a variable no run gave"
            fr = re.compile(begin)
            first = next((x for x in lines_in(log, lo, run.end) if fr.search(x.text)), None)
            if first is None:
                return checks.FAIL, f"{b}: no /{c['from']}/"
            if first.host is None:
                return checks.UNCHECKED, f"{b}: from a line, and a log without the host's clock"
            b_lo = first.host
            b_hi = b_lo + c["within_s"] if "within_s" in c else run.end
        lines = lines_in(log, b_lo, b_hi)
        if c.get("last_boot"):
            last = {id(x) for x in log.boots[-1].lines} if log.boots else set()
            lines = [x for x in lines if id(x) in last]
        found = [x for x in lines if r.search(x.text)]
        n = len({r.search(x.text).group("v") for x in found}) if c.get("distinct") else len(found)
        if c.get("absent"):
            if found:
                return checks.FAIL, f"{b} line {found[0].n}: {found[0].text[:100]}"
            seen.append(f"{b}: none")
        elif n < c.get("count", 1) or n > c.get("most", n):
            return checks.FAIL, f"{b}: {n} of /{c['line']}/" + (" distinct" if c.get("distinct") else "")
        elif "seen_at" in c:
            kind, what = seen_at(c["seen_at"], [r.search(x.text).group("v") for x in found], run, lo)
            if kind != "pass":
                return kind, f"{b}: {what}"
            seen.append(f"{b}: {what}")
        elif not found:
            # A count of 0 asked for nothing.
            seen.append(f"{b}: 0")
        else:
            first = found[0]
            when = f" after {first.host - b_lo:.1f} s" if b_lo is not None and first.host is not None else ""
            seen.append(f"{b}: {n}{when}")
    return "pass", ", ".join(seen)


def seen_at(k: dict, values: list[str], run: Run, lo: float | None) -> tuple[str, str]:
    pattern = fill(k["line"], run.vars, escape=True)
    if pattern is None:
        return checks.UNCHECKED, f"{k['line']}: a variable no run gave"
    r = re.compile(pattern)
    there = set()
    for b in k["boards"]:
        log = run.logs.get(b)
        if log is None:
            return checks.UNCHECKED, f"no log for {b}"
        there |= {m.group("v") for x in lines_in(log, lo, run.end) if (m := r.search(x.text))}
    want = set(values)
    missing = sorted(want - there)
    at = ", ".join(k["boards"])
    if missing:
        return checks.FAIL, f"{len(missing)} of {len(want)} not seen at {at}: {', '.join(missing[:5])}"
    return "pass", f"{len(want)} seen at {at}"


def kept(k: dict, log: checks.Log, lo: float | None, hi: float | None) -> tuple[str, str]:
    before, after = re.compile(k["before"]), re.compile(k["after"])
    unless = re.compile(k["unless"]) if "unless" in k else None
    less_ok = k.get("compare", "same") == "not_less"
    checked = 0
    for prev, boot in zip(log.boots, log.boots[1:]):
        t = boot.first_host()
        if (lo is not None or hi is not None) and (t is None or (lo is not None and t < lo) or (hi is not None and t > hi)):
            continue
        if unless is not None and any(unless.search(x.text) for x in prev.lines):
            continue
        old = [m.group("v") for x in prev.lines if (m := before.search(x.text))]
        if not old:
            continue
        new = next((m.group("v") for x in boot.lines if (m := after.search(x.text))), None)
        if new is None:
            return checks.FAIL, f"line {boot.lines[0].n}: a boot without /{k['after']}/"
        ok = int(new) >= int(old[-1]) if less_ok else new == old[-1]
        if not ok:
            return checks.FAIL, f"line {boot.lines[0].n}: {old[-1]} before the reboot, {new} after"
        checked += 1
    if not checked:
        # Kept across no reboot is not shown kept.
        return checks.FAIL, f"no reboot after /{k['before']}/"
    return "pass", f"{checked} reboots"


def slots(k: dict, log: checks.Log, lo: float | None, hi: float | None) -> tuple[str, str]:
    within = k["within_ms"] / 1000
    seen = []
    for prev, boot in zip(log.boots, log.boots[1:]):
        t = boot.first_host()
        if (lo is not None or hi is not None) and (t is None or (lo is not None and t < lo) or (hi is not None and t > hi)):
            continue
        got = checks.slot_kept(prev, boot)
        if got is None:
            continue
        off, channel, want = got
        if abs(off) > within or channel != want:
            return checks.FAIL, (f"line {boot.lines[0].n}: the first slot {off * 1000:+.0f} ms off the old schedule,"
                                 f" on channel {channel} where it gives {want}")
        seen.append(f"{off * 1000:+.0f} ms")
    if not seen:
        # Kept across no reboot is not shown kept.
        return checks.FAIL, "no reboot between two boots with slot heartbeats"
    return "pass", f"{len(seen)} reboots, the first slot {', '.join(seen)} off the old schedule"


def evaluate(s: Scenario | None, run: Run, rooms: dict[str, int], asked: dict[str, list[float]] | None,
             silent_at_end: set[str]) -> tuple[bool, list[str]]:
    """The standing checks and the scenario's conditions: whether they
    pass, and the report."""
    labels = {log.name: label for label, log in run.logs.items()}
    findings = checks.standing(
        list(run.logs.values()),
        asked=None if asked is None else {run.logs[k].name: v for k, v in asked.items() if k in run.logs},
        rooms={run.logs[k].name: v for k, v in rooms.items() if k in run.logs},
        end=run.end,
        silent_at_end={run.logs[k].name for k in silent_at_end if k in run.logs},
    )
    skip = s.skip if s else {}
    report = []
    for check, why in skip.items():
        report.append(f"skipped {check}: {why}")
    findings = [f for f in findings if f.check not in skip]
    for f in findings:
        f.board = labels.get(f.board, f.board)
    report += checks.summary(findings)
    report += checks.rate_lines(list(run.logs.values()), labels)
    ok = not any(f.kind == checks.FAIL for f in findings)
    for i, c in enumerate(s.passes if s else [], 1):
        kind, what = judge(c, run)
        why = f" ({c['why']})" if "why" in c else ""
        word = {"pass": "pass", checks.FAIL: "FAIL", checks.UNCHECKED: "unchecked"}[kind]
        report.append(f"{word} {i}{why}: {what}")
        ok &= kind == "pass"
    return ok, report


# ---- check: a directory of logs --------------------------------------------------


def label_logs(d: Path, given: dict[str, str], quiet: set[str] = set()) -> dict[str, Path]:
    """Each label's log in `d`: the one whose name holds the ID it was
    given; without labels, every log under its own name. A board in
    `quiet`, in its bootloader for the whole run, may have none."""
    files = sorted(d.glob("*.log"))
    if not given:
        return {f.stem: f for f in files}
    out = {}
    for label, node in given.items():
        found = [f for f in files if node.lower() in f.stem.lower()]
        if not found and label in quiet:
            continue
        if len(found) != 1:
            sys.exit(f"{label}={node}: {len(found)} logs in {d} have it in their name")
        out[label] = found[0]
    return out


def read_since(path: Path, since: float | None) -> checks.Log:
    """A board's log from `since` on the host's clock: what its old image
    logged before the run's setup is not the run's. The lines before stay
    as blanks, so that the line numbers are the file's."""
    with open(path, encoding="utf-8", errors="replace", newline="\n") as f:
        raw = f.readlines()
    if since is not None:
        for i, line in enumerate(raw):
            h = checks.HOST.match(line)
            if h and float(h.group(1)) >= since:
                break
            raw[i] = ""
    return checks.parse(raw, path.stem)


def labels_arg(pairs: list[str]) -> dict[str, str]:
    out = {}
    for pair in pairs:
        label, eq, node = pair.partition("=")
        if not eq:
            sys.exit(f"{pair}: give LABEL=ID")
        out[label] = node
    return out


def judge_dir(d: Path, scenario: str | None, given: dict[str, str], stack_room: int | None) -> tuple[bool, list[str]]:
    """The checks over a directory of logs, a run's or any other."""
    meta = json.loads((d / "run.json").read_text()) if (d / "run.json").exists() else {}
    s = load(scenario) if scenario else (load(meta["scenario"]) if "scenario" in meta else None)
    acted: dict[str, float] = {}
    vars = board_vars(meta.get("ids", {}), meta.get("versions", {}), s.boards if s else [])
    asked: dict[str, list[float]] | None = None
    silent = set(meta.get("silent_at_end", []))
    flashed: dict[str, float] = {}
    setup = meta.get("setup")
    failed = []
    if (d / "actions.jsonl").exists():
        asked = {}
        for line in (d / "actions.jsonl").read_text().splitlines():
            e = json.loads(line)
            board = e.get("board")
            if e.get("resets"):
                asked.setdefault(board, []).append(e["t"])
            if e.get("do") in ("off", "on") and board:
                (silent.add if e["do"] == "off" else silent.discard)(board)
                # Not the copy a board forgot after, before the setup.
                if e["do"] == "on" and (setup is None or e["t"] >= setup):
                    flashed.setdefault(board, e["t"])
            if e.get("name") and "failed" not in e:
                # A repeated action's time is its first.
                acted.setdefault(e["name"], e["t"])
                vars.update({f"{e['name']}.{k}": v for k, v in e.get("vars", {}).items()})
            if "failed" in e:
                failed.append(f"{board or ''}: {e['failed']}")
    quiet = {b.name for b in s.boards if b.silent} if s else set()
    files = label_logs(d, given or meta.get("ids", {}), quiet)
    # Each board from its flash: before it, its old image's lines.
    logs = {label: read_since(f, flashed.get(label, setup)) for label, f in files.items()}
    rooms = meta.get("stack_rooms", {})
    if stack_room:
        rooms = {label: stack_room for label in logs}
    run = Run(logs, vars, acted, setup, meta.get("end"))
    ok, report = evaluate(s, run, rooms, asked, silent)
    if failed:
        ok = False
        report = [f"FAIL action {f}" for f in failed] + report
    return ok, report


def check_cmd(a: argparse.Namespace) -> None:
    ok, report = judge_dir(Path(a.dir), a.scenario, labels_arg(a.boards), a.stack_room)
    print("\n".join(report))
    print("PASS" if ok else "FAIL")
    sys.exit(0 if ok else 1)


# ---- run: on the boards ----------------------------------------------------------


def build_env(b: Board, ids: dict[str, str]) -> dict[str, str]:
    env = dict(b.env)
    if b.place_m is not None:
        env["BARK_LAT"], env["BARK_LON"] = bench.place(b.place_m)
    if b.deaf_to is not None:
        env["BARK_IGNORE"] = ids[b.deaf_to]
    return env


class Live:
    """A run on the boards: the reader, the actions' record."""

    def __init__(self, s: Scenario, ids: dict[str, str], out: Path, built: dict[str, bench.Built]):
        self.s, self.ids, self.out, self.built = s, ids, out, built
        self.woken: set[str] = set()  # boards an image was copied to
        self.vars = board_vars(ids, {k: v.version for k, v in built.items()}, s.boards)
        self.record = open(out / "actions.jsonl", "a", buffering=1)
        self.label = {node: label for label, node in ids.items()}
        self.booted: dict[str, float] = {}
        self.boots: list[str] = []
        # The boots of the boards' forgetting have no boot commands.
        self.forgotten = False
        self.lock = threading.Lock()
        self.cap = bench.Capture(out, set(ids.values()), say=self.say, on_line=self.line)

    def say(self, text: str) -> None:
        print(text, flush=True)

    def note(self, **e) -> None:
        e.setdefault("t", time.time())
        self.record.write(json.dumps(e) + "\n")

    def fail(self, why: str, **e) -> None:
        self.say(f"FAIL {why}")
        self.note(failed=why, **e)

    def line(self, node: str, t: float, text: str) -> None:
        """From the reader: a boot of a board with boot commands, its
        banner or its first report, whichever the reader saw first."""
        label = self.label[node]
        if not self.forgotten or not self.s.board(label).on_boot or not (checks.BANNER.match(text) or checks.BOOT_FACTS.match(text)):
            return
        with self.lock:
            if t - self.booted.get(label, -BOOT_S) >= BOOT_S:
                self.booted[label] = t
                self.boots.append(label)

    def on_boot(self) -> None:
        """The boot commands of the boards that booted since last asked."""
        with self.lock:
            due, self.boots = self.boots, []
        for label in due:
            for c in self.s.board(label).on_boot:
                try:
                    bench.say(self.ids[label], c)
                except (OSError, KeyError) as e:
                    self.fail(f"{c} at its boot: {e!r}", board=label, do="say")
                    break
                self.note(board=label, do="say", command=c, on_boot=True)

    def reset(self, label: str, do: str, name: str | None = None) -> None:
        node = self.ids[label]
        if do == "off":
            self.note(board=label, do=do, name=name, resets=True)
            bench.off(node)
        else:
            # Noted once copied: the judge reads the board's log from here,
            # and the old image's last lines come before it.
            self.woken.add(label)
            bench.on(node, self.built[label].uf2)
            self.note(board=label, do=do, name=name, resets=True)

    def silence(self, b: Board) -> None:
        """Into the bootloader, unless it is there already."""
        if self.ids[b.name] in bench.ports():
            self.reset(b.name, "off")
            # Its port stays a moment after the touch.
            until = time.time() + BOOT_S
            while self.awake([b]):
                if time.time() > until:
                    sys.exit(f"{b.name}: still runs {BOOT_S:.0f} s after its touch")
                time.sleep(0.2)

    def stay_silent(self, boards: list[Board]) -> None:
        """Wait until every board has stayed in its bootloader for
        `SILENT_S`; one that left it, its image running again, is put back."""
        since = time.time()
        for _ in range(SILENT_TRIES):
            while time.time() < since + SILENT_S:
                time.sleep(0.2)
                back = self.awake(boards)
                if back:
                    break
            else:
                return
            for b in back:
                self.say(f"{b.name}: left its bootloader; put back")
                self.silence(b)
            since = time.time()
        sys.exit(f"boards leave their bootloader: {SILENT_TRIES} tries")

    def all_quiet(self) -> None:
        """End the run if a board it keeps silent runs: it is heard by the
        others, and the run shows nothing."""
        back = self.awake([b for b in self.s.boards if b.silent and b.name not in self.woken])
        if back:
            sys.exit(f"{back[0].name}: kept silent, but its image runs; the run is void")

    def awake(self, boards: list[Board]) -> list[Board]:
        """Those of `boards` whose image runs."""
        ports = bench.ports()
        return [b for b in boards if self.ids[b.name] in ports]

    def flash(self, b: Board) -> None:
        """The board's UF2 copied to its bootloader, and its version read."""
        t = time.time()
        self.reset(b.name, "on")
        self.runs(b, t)

    def runs(self, b: Board, since: float) -> None:
        """The board's version, read from a boot after `since`."""
        want = self.built[b.name].version
        got = self.cap.wait(self.ids[b.name], VERSION, since, BOOT_S)
        if got is None:
            sys.exit(f"{b.name}: no version in its log within {BOOT_S:.0f} s")
        if int(got[1].group(1)) != want:
            sys.exit(f"{b.name}: runs version {got[1].group(1)}, flashed with {want}: a stale UF2?")
        self.say(f"{b.name}: version {want} runs")

    def forget(self, b: Board) -> None:
        """Flashed, the board drops what it keeps of the images of earlier
        runs, which used the same versions for other builds: the image it
        gathered and the versions it gave up (bark-fw/README.md, "Bench
        build", `forget`); a fresh board then all it stored (`forget
        store`). It reboots after each, and is silenced again."""
        self.flash(b)
        self.forget_by(b, "forget", FORGOT)
        if b.fresh:
            self.forget_by(b, "forget store", FORGOT_STORE)
        self.reset(b.name, "off")

    def forget_by(self, b: Board, command: str, answer: re.Pattern) -> None:
        """`command` said until answered, and the reboot that follows."""
        node = self.ids[b.name]
        # A board may boot twice after a UF2 and lose a command said in
        # between (f4f5 and 3112, 2026-11-17): said again until answered.
        got = None
        for _ in range(FORGET_TRIES):
            t = time.time()
            bench.say(node, command)
            self.note(board=b.name, do="say", command=command, resets=True, t=t)
            got = self.cap.wait(node, answer, t, FORGET_S)
            if got is not None:
                break
        if got is None or got[1].group("why"):
            sys.exit(f"{b.name}: {command}: {got[1].group('why') if got else 'no answer'}")
        rebooted = self.cap.wait(node, checks.REBOOT, got[0], BOOT_S)
        if rebooted is None:
            sys.exit(f"{b.name}: {command}, and no reboot")
        # The old boot's last lines reach the host within the log's drain.
        self.runs(b, rebooted[0] + checks.LOG_DRAIN_S)

    def act(self, a: Action, label: str, n: int) -> None:
        """One action, its `n`th; one that cannot be done is a failure of
        the run, which goes on so that its logs say what followed."""
        try:
            self._act(a, label, n)
        except (OSError, KeyError, subprocess.CalledProcessError, SystemExit) as e:
            self.fail(f"{a.name or a.command or a.do} on {label}: {e!r}", board=label, do=a.do)

    def _act(self, a: Action, label: str, n: int) -> None:
        what = a.name or a.command or a.do
        vars = {**self.vars, "n": str(n)}
        target = fill(label, vars, escape=False)
        board = self.resolve(target) if target is not None else None
        if board is None:
            return self.fail(f"{what}: no board {label}", board=label, do=a.do)
        if a.do in ("off", "on"):
            return self.reset(board, a.do, a.name)
        command = fill(a.command, vars, escape=False) if a.command is not None else ""
        pattern = fill(a.expect, vars, escape=True) if a.expect is not None else ""
        if command is None or pattern is None:
            return self.fail(f"{what}: a variable no action gave", board=board, do=a.do)
        t = time.time()
        e = {"t": t, "board": board, "do": a.do, "name": a.name}
        got = None
        if a.do == "say":
            resets = command in ("reboot", "forget")
            bench.say(self.ids[board], command)
            # A board that is rebooting loses what is typed into it: one
            # that boots without having repeated the command is told again.
            seen = re.compile("^(?:bench> " + re.escape(command) + "|(?P<boot>booted by .*))$")
            since = t
            while a.expect is not None and not resets:
                got_line = self.cap.wait(self.ids[board], seen, since, ECHO_S)
                if got_line is None or got_line[1].group("boot") is None:
                    break
                since = time.time()
                bench.say(self.ids[board], command)
            e.update(command=command, resets=resets)
            if a.expect is None:
                return self.note(**e)
        else:
            got = self.cap.last(self.ids[board], re.compile(pattern))
        got = got or self.cap.wait(self.ids[board], re.compile(pattern), t, a.expect_s)
        if got is None:
            return self.fail(f"{what}: no /{a.expect}/ within {a.expect_s} s", **e)
        e["vars"] = got[1].groupdict()
        if a.name:
            self.vars.update({f"{a.name}.{k}": v for k, v in e["vars"].items()})
        self.note(**e)

    def resolve(self, target: str) -> str | None:
        """A board's label from a label, an ID or the NodeId's bytes."""
        for label, node in self.ids.items():
            if target in (label, node, id_dec(node)):
                return label
        return None


def run_cmd(a: argparse.Namespace) -> None:
    s = load(a.scenario)
    if s.waits_for and not a.anyway:
        sys.exit(f"{s.name} waits for: {'; '.join(s.waits_for)}")
    given = labels_arg(a.boards)
    missing = [b.name for b in s.boards if b.name not in given]
    if missing:
        sys.exit(f"give each board as LABEL=ID: {', '.join(missing)} missing")
    present = bench.ports()
    # A board in its bootloader has no serial port: it is found by its
    # twelve digits, and its drive when it is flashed.
    ids = {label: bench.full_id(node, list(present)) for label, node in given.items() if label in {b.name for b in s.boards}}
    held = {label: bench.holders(present[node]) for label, node in ids.items() if node in present}
    held = {k: v for k, v in held.items() if v}
    if held:
        sys.exit("ports held: " + "; ".join(f"{k} by {', '.join(v)}" for k, v in held.items()))

    out = RUNS / f"{s.name}-{time.strftime('%Y%m%d-%H%M%S')}"
    out.mkdir(parents=True)
    bench.build_loader()
    built = {}
    # Every run the same versions, so that they never run out; later
    # boards higher, as the scenarios lay out.
    for v, b in enumerate(s.boards, 1):
        built[b.name] = bench.build_image(b.name, build_env(b, ids), v, out / "builds", b.serves, b.forged)
    meta = {
        "scenario": str(Path(a.scenario).resolve()),
        "ids": ids,
        "versions": {k: v.version for k, v in built.items()},
        "stack_rooms": {k: v.stack_room for k, v in built.items()},
        "silent_at_end": [b.name for b in s.boards if b.silent],
    }
    (out / "run.json").write_text(json.dumps(meta, indent=1))
    if a.build_only:
        print(f"built in {out}/builds")
        return

    live = Live(s, ids, out, built)
    live.cap.start()
    try:
        # All silent first, so that no board runs its old image beside the
        # new ones. Then each forgets alone on the air: a new build's first
        # boot goes on gathering what its board kept, and could offer it
        # to a board that forgot already. Then every board's boot, close
        # together.
        for b in s.boards:
            live.silence(b)
        live.stay_silent(s.boards)
        for b in s.boards:
            if not b.silent:
                live.forget(b)
        live.forgotten = True
        meta["setup"] = time.time()
        for b in s.boards:
            if not b.silent:
                live.flash(b)
        start = time.time()
        meta["start"] = start
        live.note(do="start", t=start)
        print(f"{s.name}: started; {s.duration_s:.0f} s; logs in {out}", flush=True)
        for at, action, board, n in timeline(s):
            while time.time() < start + min(at, s.duration_s):
                live.on_boot()
                live.all_quiet()
                time.sleep(0.2)
            if at > s.duration_s:
                break
            live.act(action, board, n)
        while time.time() < start + s.duration_s:
            live.on_boot()
            live.all_quiet()
            time.sleep(0.2)
    finally:
        meta["end"] = time.time()
        live.note(do="end", t=meta["end"])
        live.cap.stop()
        for t, node, note in live.cap.notes:
            live.note(t=t, board=live.label[node], failed=note)
        (out / "run.json").write_text(json.dumps(meta, indent=1))
    ok, report = judge_dir(out, None, {}, None)
    (out / "result.txt").write_text("\n".join(report + ["PASS" if ok else "FAIL"]) + "\n")
    print("\n".join(report))
    print("PASS" if ok else "FAIL")
    sys.exit(0 if ok else 1)


def add_commands(sub) -> None:
    r = sub.add_parser("run", help="a scenario on the boards (scripts/scenario.py)")
    r.add_argument("scenario")
    r.add_argument("boards", nargs="+", metavar="LABEL=ID", help="the board each label stands for")
    r.add_argument("--build-only", action="store_true", help="build and stop before any board is touched")
    r.add_argument("--anyway", action="store_true", help="run a scenario that waits for firmware")
    r.set_defaults(fn=run_cmd)
    c = sub.add_parser("check", help="a scenario's checks over logs already written")
    c.add_argument("dir")
    c.add_argument("scenario", nargs="?")
    c.add_argument("boards", nargs="*", metavar="LABEL=ID")
    c.add_argument("--stack-room", type=int, help="the boards' stack room, bytes, if no run recorded it")
    c.set_defaults(fn=check_cmd)
