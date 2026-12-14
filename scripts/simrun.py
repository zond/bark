#!/usr/bin/env python3
"""Run simulator scenarios on many seeds for several builds, and compare.

    python3 -I scripts/simrun.py --out DIR \\
        --build base=main --build new=target/release/bark-sim \\
        --scenario scenarios/district.toml --seeds 1-6 \\
        [--set new:protocol.hop_attempts=4] [--env new:KEY=VALUE] \\
        [--pair base:new] [--jobs 3] [--memory-gb 20] [--duration-s S]

A build is a `bark-sim` binary, or a git revision that is built in release
into its own directory under DIR. `--set` changes a key of every scenario
(`section.key=value`, or `key=value` at the top), for one build when
prefixed by its name; `--env` sets a variable in one build's runs.

Each run's summary text and JSON are kept under DIR with a key of what
made it: the scenario's text as run, the binary's content, the build's
environment, the duration and the seed. A run whose outputs are there
under the same key is not repeated, so an interrupted call resumes, and
one whose key differs runs again. The first run of each scenario and
duration runs alone and its peak memory is measured; later runs are
started together while their measured peaks fit `--memory-gb` and their
number `--jobs`.

It prints, for each scenario, each figure's mean and spread over the seeds
for each build, and for each pair of builds the difference seed by seed,
its mean and standard error. A difference whose mean is within Student's
t at 95 %, two-sided, for the number of seeds less one, of standard
errors is marked `~`, as not told from noise; so is a difference of zero
with no spread. The figures are read from the JSON summary (`FIGURES`).
"""

import argparse
import hashlib
import json
import math
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

# The key under which a run's wall time, read from its text, joins its
# summary.
RUN_S = "_run_s"


def _path(*keys):
    """A figure read at `keys` in the summary, or None where absent."""

    def get(s):
        for k in keys:
            try:
                s = s[k]
            except (KeyError, IndexError, TypeError):
                return None
        return s

    return get


def _scaled(get, factor):
    return lambda s: None if get(s) is None else get(s) * factor


def _phase(name, key):
    def get(s):
        for p in s.get("app", {}).get("phases", []):
            if p.get("phase") == name:
                return p.get(key)
        return None

    return get


def _refusals(s):
    w = s.get("told_waits")
    return None if w is None else sum(w)


def _ratio(num, den):
    def get(s):
        n, d = num(s), den(s)
        return None if n is None or not d else 100.0 * n / d

    return get


def _cohort_within(i):
    return _scaled(_path("app", "cohort", "within", i), 100.0)


def _reached_person(s):
    n, d = _path("app", "delivered_read")(s), _path("app", "originated")(s)
    return None if n is None or not d else 100.0 * n / d


def _stale_begun(s):
    st = _path("app", "stale", 0)(s)
    if not st or not st.get("to_contacts"):
        return None
    return 100.0 * sum(b[0] for b in st["stale"]) / st["to_contacts"]


def _anchor_changes(s):
    n, h = _path("sleep", "anchor_changes")(s), _path("sleep", "sleepy_hours")(s)
    return None if n is None or not h else 1000.0 * n / h


def _spells(s):
    a = _path("sleep", "anchorless_spells", 0)(s)
    return None if a is None else a[0] + a[1]


# Each figure: its name in the table, how it is read from the summary, and
# the decimals it is shown with. Add a line to add a figure.
FIGURES = [
    ("delivered %", _scaled(_path("app", "delivery_ratio"), 100.0), 2),
    ("delivered settled %", _scaled(_phase("settled", "delivery_ratio"), 100.0), 2),
    ("cohort delivered %", _scaled(_path("app", "cohort", "delivery_ratio"), 100.0), 2),
    ("reached the person %", _reached_person, 2),
    ("within 60 s %", _cohort_within(0), 2),
    ("within 300 s %", _cohort_within(1), 2),
    ("within 600 s %", _cohort_within(2), 2),
    ("texts a person an hour", _path("app", "contacts", "per_person_hour"), 3),
    ("stale begun %", _stale_begun, 2),
    ("anchor changes /1000 h", _anchor_changes, 0),
    ("latency p50 s", _scaled(_path("app", "latency", "p50_ms"), 1e-3), 2),
    ("latency p90 s", _scaled(_path("app", "latency", "p90_ms"), 1e-3), 1),
    ("latency p99 s", _scaled(_path("app", "latency", "p99_ms"), 1e-3), 1),
    ("airtime s", _path("airtime_s"), 0),
    ("airtime unheard s", _path("unheard_airtime_s"), 0),
    ("band busy %", _scaled(_path("busy_fraction"), 100.0), 3),
    ("waited for clear s", _path("clear_wait_s"), 1),
    ("sleepy listen s/h", _path("sleep", "listen_s_per_h", 0), 1),
    ("sleepy radio mA", _path("sleep", "current_ma", 0), 3),
    ("listens, watch widest or no timing", _path("checks", "listens", 0), 0),
    ("listens, reboot", _path("checks", "listens", 2), 0),
    ("missed, no timing", _path("checks", "untimed", 0), 0),
    ("missed, kept unheard", _path("checks", "untimed", 1), 0),
    ("reboot listens kept", _path("checks", "reboot_listened", 0), 0),
    ("reboot listens took other", _path("checks", "reboot_listened", 1), 0),
    ("reboot listens anchorless", _path("checks", "reboot_listened", 2), 0),
    ("reboot listen p50 s", _path("checks", "reboot_listen_s", 1), 1),
    ("reboot listen p90 s", _path("checks", "reboot_listen_s", 2), 1),
    ("reboot listen max s", _path("checks", "reboot_listen_max_s"), 1),
    ("slot beats given up home %", _path("skips", "given_up_pct", 0), 3),
    ("slot beats given up other %", _path("skips", "given_up_pct", 1), 3),
    ("longest run given up home", _path("skips", "longest", 0), 0),
    ("longest run given up other", _path("skips", "longest", 1), 0),
    ("relays that gave any up", _path("skips", "relays", 0), 0),
    ("anchor watches missed", _path("skips", "misses", 0), 0),
    ("of them after a slot given up", _path("skips", "misses", 1), 0),
    ("slot beats given up, busy", _path("skips", "causes", 0), 0),
    ("slot beats given up, reception", _path("skips", "causes", 1), 0),
    ("slot beats given up, bucket", _path("skips", "causes", 2), 0),
    ("slot beats given up, heartbeat", _path("skips", "causes", 3), 0),
    ("slot beats given up, own sends", _path("skips", "causes", 4), 0),
    ("slot beats sent late", _path("skips", "late", 0), 0),
    ("slot beats past the lateness", _path("skips", "late", 1), 0),
    ("latest slot beat ms", _path("skips", "latest_ms"), 1),
    ("refusals", _refusals, 0),
    ("anchorless spells", _spells, 0),
    ("heartbeats received %", _ratio(_path("heartbeats", "received"), _path("heartbeats", "candidates")), 2),
    ("locks next door", _path("neighbour_locks", "locks"), 0),
    ("wanted lost to them", _path("neighbour_locks", "wanted_lost"), 0),
    ("run wall s", _path(RUN_S), 1),
]


@dataclass
class Build:
    name: str
    spec: str
    binary: Path = None
    sets: list = field(default_factory=list)
    env: dict = field(default_factory=dict)
    digest: str = None  # the binary's content, hashed


@dataclass
class Run:
    build: Build
    scenario: Path  # as run, with the build's changes
    stem: str  # the scenario's name, for the table
    seed: int
    out: Path  # without extension
    duration_s: float = None

    def key(self):
        """What made the run: its scenario as run, its binary, its
        environment, its duration and seed."""
        return json.dumps({
            "scenario": hashlib.sha256(self.scenario.read_bytes()).hexdigest(),
            "binary": self.build.digest,
            "env": sorted(self.build.env.items()),
            "duration_s": self.duration_s,
            "seed": self.seed,
        }, sort_keys=True)

    def done(self):
        k = self.out.with_suffix(".key")
        return (self.out.with_suffix(".json").exists() and self.out.with_suffix(".txt").exists()
                and k.exists() and k.read_text() == self.key())


def parse_seeds(text):
    """`1-6`, `1,3,9` or a mix: the seeds in order, each once."""
    seeds = []
    for part in text.split(","):
        part = part.strip()
        m = re.fullmatch(r"(\d+)-(\d+)", part)
        r = range(int(m[1]), int(m[2]) + 1) if m else [int(part)]
        seeds += [s for s in r if s not in seeds]
    return seeds


def split_named(text, names):
    """`name:rest` for a build in `names`, else (None, text)."""
    head, sep, rest = text.partition(":")
    if sep and head in names:
        return head, rest
    return None, text


def toml_value(text):
    """A value as TOML reads it, or a bare word as a string."""
    try:
        return tomllib.loads(f"v = {text}")["v"]
    except tomllib.TOMLDecodeError:
        return text


def toml_literal(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, (int, float)):
        return repr(v)
    if isinstance(v, str):
        return json.dumps(v)
    raise ValueError(f"cannot write {v!r} as a TOML value")


def apply_set(text, key, value):
    """The TOML `text` with `key` (`section.key` or `key`) set to `value`.
    A key of a table given once by its header (`[section]`) is replaced
    there or added to it; a missing table is added at the end. Tables
    in arrays (`[[nodes]]`) cannot be reached."""
    section, _, name = key.rpartition(".")
    line = f"{name} = {toml_literal(value)}"
    lines = text.splitlines()
    header = re.compile(r"^\s*\[([^\[\]]+)\]\s*(#.*)?$")
    any_header = re.compile(r"^\s*\[")
    keyline = re.compile(rf"^\s*{re.escape(name)}\s*=")
    if section:
        starts = [i for i, l in enumerate(lines) if (m := header.match(l)) and m[1].strip() == section]
        if not starts:
            lines += ["", f"[{section}]", line]
            return "\n".join(lines) + "\n"
        start = starts[0] + 1
    else:
        start = 0
    end = next((i for i in range(start, len(lines)) if any_header.match(lines[i])), len(lines))
    for i in range(start, end):
        if keyline.match(lines[i]):
            lines[i] = line
            break
    else:
        # After the table's last key, before the blank lines and comments
        # that introduce the next.
        at = end
        while at > start and (not lines[at - 1].strip() or lines[at - 1].lstrip().startswith("#")):
            at -= 1
        if not section and at == start:
            at = end if end == len(lines) else start
        lines.insert(at, line)
    return "\n".join(lines) + "\n"


def scenario_for(build, scenario, sets, outdir):
    """The scenario file `build` runs: the original, or a copy with the
    changes `sets` (key, value) under `outdir`."""
    if not sets:
        return scenario
    text = scenario.read_text()
    for k, v in sets:
        text = apply_set(text, k, v)
    tomllib.loads(text)  # still TOML
    path = outdir / "scenarios" / build.name / scenario.name
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists() or path.read_text() != text:
        path.write_text(text)
    return path


def file_digest(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def resolve_build(build, outdir, cargo_jobs):
    """Point `build.binary` at an existing binary, or build the revision,
    and hash its content."""
    _resolve(build, outdir, cargo_jobs)
    build.digest = file_digest(build.binary)


def _resolve(build, outdir, cargo_jobs):
    p = Path(build.spec)
    if p.is_file():
        build.binary = p.resolve()
        return
    rev = subprocess.run(
        ["git", "-C", str(REPO), "rev-parse", "--verify", build.spec + "^{commit}"],
        capture_output=True, text=True,
    )
    if rev.returncode != 0:
        sys.exit(f"build {build.name}: {build.spec} is neither a file nor a revision")
    sha = rev.stdout.strip()
    home = outdir / "builds" / sha[:12]
    binary = home / "target" / "release" / "bark-sim"
    if not binary.exists():
        src = home / "src"
        if not src.exists():
            part = home / "src.part"
            part.mkdir(parents=True, exist_ok=True)
            archive = subprocess.Popen(["git", "-C", str(REPO), "archive", sha], stdout=subprocess.PIPE)
            subprocess.run(["tar", "-x", "-C", str(part)], stdin=archive.stdout, check=True)
            if archive.wait() != 0:
                sys.exit(f"build {build.name}: git archive {sha} failed")
            part.rename(src)
        print(f"building {build.name} ({sha[:12]})", file=sys.stderr)
        subprocess.run(
            ["cargo", "build", "--release", "-p", "bark-sim", "-j", str(cargo_jobs),
             "--target-dir", str(home / "target")],
            cwd=src, check=True,
        )
    build.binary = binary


def mean_sd(xs):
    n = len(xs)
    if n == 0:
        return None, None
    m = sum(xs) / n
    if n == 1:
        return m, None
    return m, math.sqrt(sum((x - m) ** 2 for x in xs) / (n - 1))


# Student's t, two-sided 95 %, by degrees of freedom; past 30, the normal.
T95 = [None, 12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228,
       2.201, 2.179, 2.160, 2.145, 2.131, 2.120, 2.110, 2.101, 2.093, 2.086,
       2.080, 2.074, 2.069, 2.064, 2.060, 2.056, 2.052, 2.048, 2.045, 2.042]


def t95(df):
    return T95[df] if 0 < df < len(T95) else 1.960


def told_apart(m, se, n):
    """Whether a mean difference `m` with standard error `se` over `n`
    seeds is told from noise."""
    if se is None or n < 2:
        return False
    if se == 0:
        return m != 0
    return abs(m) >= t95(n - 1) * se


def paired(a, b):
    """Differences b - a over the seeds both have: (by seed, mean, standard
    error)."""
    by_seed = {s: b[s] - a[s] for s in sorted(a) if s in b}
    m, sd = mean_sd(list(by_seed.values()))
    se = None if sd is None else sd / math.sqrt(len(by_seed))
    return by_seed, m, se


def fmt(x, d, sign=False):
    if x is None:
        return "-"
    return f"{x:+.{d}f}" if sign else f"{x:.{d}f}"


def table(stem, builds, pairs, results, by_seed=False):
    """The table of one scenario. `results[build][seed]` is a summary."""
    seeds = sorted({s for r in results.values() for s in r})
    head = ["figure"] + [b for b in builds] + [f"{b} - {a}" for a, b in pairs]
    rows = []
    for name, get, d in FIGURES:
        vals = {b: {s: get(j) for s, j in results.get(b, {}).items()} for b in builds}
        vals = {b: {s: v for s, v in vs.items() if v is not None} for b, vs in vals.items()}
        if not any(vals.values()):
            continue
        row = [name]
        for b in builds:
            m, sd = mean_sd(list(vals[b].values()))
            row.append(f"{fmt(m, d)} ± {fmt(sd, d)}" if m is not None else "-")
        for a, b in pairs:
            diffs, m, se = paired(vals[a], vals[b])
            if m is None:
                row.append("-")
                continue
            cell = f"{fmt(m, d, True)} ± {fmt(se, d)}"
            if not told_apart(m, se, len(diffs)):
                cell += " ~"
            if by_seed:
                cell += " [" + " ".join(fmt(diffs[s], d, True) for s in diffs) + "]"
            row.append(cell)
        rows.append(row)
    widths = [max(len(r[i]) for r in [head] + rows) for i in range(len(head))]
    line = lambda r: "  ".join(c.ljust(w) for c, w in zip(r, widths)).rstrip()
    out = [f"{stem}: seeds {', '.join(map(str, seeds))}", line(head)]
    out += [line(r) for r in rows]
    return "\n".join(out) + "\n"


class Memory:
    """Peak memory by scenario and duration, kB, measured on its first run
    and kept."""

    def __init__(self, path):
        self.path = path
        self.peak = json.loads(path.read_text()) if path.exists() else {}

    @staticmethod
    def key(run):
        text = hashlib.sha256(run.scenario.read_bytes()).hexdigest()[:16]
        return f"{text}:{run.stem}:{run.duration_s}"

    def get(self, run):
        return self.peak.get(self.key(run))

    def note(self, run, kb):
        k = self.key(run)
        self.peak[k] = max(kb, self.peak.get(k, 0))
        self.path.write_text(json.dumps(self.peak, indent=1, sort_keys=True))


def schedule(pending, running, memory, jobs, limit_kb):
    """The next run to start, or None. A scenario not yet measured runs
    alone; others start while their peaks, with a tenth more, fit."""
    if len(running) >= jobs:
        return None
    if any(kb is None for _, kb in running.values()):
        return None  # one being measured runs alone
    used = sum(kb for _, kb in running.values())
    for i, r in enumerate(pending):
        kb = memory.get(r)
        if kb is None:
            if not running:
                return pending.pop(i)
            continue
        if used + kb * 1.1 <= limit_kb or not running:
            return pending.pop(i)
    return None


def launch(run, duration_s):
    run.out.parent.mkdir(parents=True, exist_ok=True)
    cmd = [str(run.build.binary), str(run.scenario), "--seed", str(run.seed),
           "--json", str(run.out) + ".json.part"]
    if duration_s is not None:
        cmd += ["--duration-s", str(duration_s)]
    env = dict(os.environ, **run.build.env)
    out = open(str(run.out) + ".txt.part", "w")
    err = open(str(run.out) + ".err", "w")
    p = subprocess.Popen(cmd, stdout=out, stderr=err, env=env)
    out.close()
    err.close()
    return p


def run_all(runs, memory, jobs, limit_kb, duration_s):
    pending = [r for r in runs if not r.done()]
    running = {}  # pid: (run, peak estimate or None), with the Popen beside
    procs = {}
    failed = []
    while pending or running:
        while (r := schedule(pending, running, memory, jobs, limit_kb)) is not None:
            p = launch(r, duration_s)
            kb = memory.get(r)
            running[p.pid] = (r, None if kb is None else kb * 1.1)
            procs[p.pid] = p
            print(f"start {r.stem} {r.build.name} seed {r.seed}", file=sys.stderr)
        pid, status, usage = os.wait4(-1, 0)
        if pid not in running:
            continue
        r, _ = running.pop(pid)
        procs.pop(pid).returncode = os.waitstatus_to_exitcode(status)
        memory.note(r, usage.ru_maxrss)
        code = os.waitstatus_to_exitcode(status)
        if code == 0:
            os.replace(str(r.out) + ".json.part", r.out.with_suffix(".json"))
            os.replace(str(r.out) + ".txt.part", r.out.with_suffix(".txt"))
            r.out.with_suffix(".key").write_text(r.key())
            print(f"done  {r.stem} {r.build.name} seed {r.seed}: "
                  f"{usage.ru_maxrss / 1024:.0f} MB", file=sys.stderr)
        else:
            failed.append(r)
            print(f"FAIL  {r.stem} {r.build.name} seed {r.seed}: exit {code}, see {r.out}.err",
                  file=sys.stderr)
    return failed


def load(run):
    """A run's summary, with its wall time from its text if it says."""
    s = json.loads(run.out.with_suffix(".json").read_text())
    m = re.search(r"wall time: .*run ([\d.]+) s", run.out.with_suffix(".txt").read_text())
    if m:
        s[RUN_S] = float(m[1])
    return s


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--build", action="append", required=True, metavar="NAME=BINARY|REV")
    ap.add_argument("--scenario", action="append", required=True, type=Path)
    ap.add_argument("--seeds", required=True)
    ap.add_argument("--set", action="append", default=[], metavar="[NAME:]SECTION.KEY=VALUE")
    ap.add_argument("--env", action="append", default=[], metavar="NAME:KEY=VALUE")
    ap.add_argument("--pair", action="append", default=[], metavar="A:B",
                    help="compare B with A; every pair by default")
    ap.add_argument("--jobs", type=int, default=3)
    ap.add_argument("--memory-gb", type=float, default=16.0)
    ap.add_argument("--cargo-jobs", type=int, default=6)
    ap.add_argument("--duration-s", type=float)
    ap.add_argument("--by-seed", action="store_true", help="show each seed's difference")
    a = ap.parse_args(argv)

    builds = {}
    for spec in a.build:
        name, sep, what = spec.partition("=")
        if not sep or not re.fullmatch(r"[\w.-]+", name) or name in builds:
            ap.error(f"--build {spec!r}: give NAME=BINARY or NAME=REVISION, each name once")
        builds[name] = Build(name, what)
    common = []
    for s in a.set:
        name, rest = split_named(s, builds)
        key, sep, value = rest.partition("=")
        if not sep:
            ap.error(f"--set {s!r}: give [NAME:]KEY=VALUE")
        (builds[name].sets if name else common).append((key.strip(), toml_value(value.strip())))
    for s in a.env:
        name, rest = split_named(s, builds)
        key, sep, value = rest.partition("=")
        if not name or not sep:
            ap.error(f"--env {s!r}: give NAME:KEY=VALUE")
        builds[name].env[key] = value
    names = list(builds)
    pairs = []
    for p in a.pair:
        x, _, y = p.partition(":")
        if x not in builds or y not in builds:
            ap.error(f"--pair {p!r}: name two builds")
        pairs.append((x, y))
    if not pairs:
        pairs = [(x, y) for i, x in enumerate(names) for y in names[i + 1:]]
    seeds = parse_seeds(a.seeds)

    a.out.mkdir(parents=True, exist_ok=True)
    for b in builds.values():
        resolve_build(b, a.out, a.cargo_jobs)
    runs = []
    for sc in a.scenario:
        for b in builds.values():
            path = scenario_for(b, sc, common + b.sets, a.out)
            for s in seeds:
                runs.append(Run(b, path, sc.stem, s, a.out / "runs" / sc.stem / b.name / f"seed-{s}",
                                a.duration_s))
    memory = Memory(a.out / "memory.json")
    failed = run_all(runs, memory, a.jobs, a.memory_gb * 1024 * 1024, a.duration_s)

    report = []
    for sc in a.scenario:
        results = {}
        for r in runs:
            if r.stem == sc.stem and r.done():
                results.setdefault(r.build.name, {})[r.seed] = load(r)
        report.append(table(sc.stem, names, pairs, results, a.by_seed))
    text = "\n".join(report)
    print(text, end="")
    (a.out / "table.txt").write_text(text)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
