"""simrun.py's parts that need no simulator: seeds, scenario changes,
statistics, the table, the scheduler, and a whole call against a stand-in
binary. Run with python3 -m unittest in scripts/."""

import json
import math
import os
import stat
import tempfile
import tomllib
import unittest
from pathlib import Path

import simrun

SCENARIO = """\
# A scenario.
name = "x"
seed = 1

[protocol]
hop_attempts = 3

# Links.
[links]
exponent = 3.0

[[nodes]]
kind = "relay"
"""


class Seeds(unittest.TestCase):
    def test_ranges_and_lists(self):
        self.assertEqual(simrun.parse_seeds("1-3"), [1, 2, 3])
        self.assertEqual(simrun.parse_seeds("4,1-2,2"), [4, 1, 2])


class Set(unittest.TestCase):
    def check(self, key, value):
        return tomllib.loads(simrun.apply_set(SCENARIO, key, value))

    def test_replaces_a_key_of_a_table(self):
        t = self.check("protocol.hop_attempts", 4)
        self.assertEqual(t["protocol"]["hop_attempts"], 4)
        self.assertEqual(t["links"]["exponent"], 3.0)

    def test_adds_a_key_to_a_table_and_a_table(self):
        t = self.check("links.reference_loss_db", 40.0)
        self.assertEqual(t["links"], {"exponent": 3.0, "reference_loss_db": 40.0})
        t = self.check("radio.capture_db", 6.0)
        self.assertEqual(t["radio"], {"capture_db": 6.0})
        self.assertEqual(len(t["nodes"]), 1)

    def test_top_level_keys(self):
        self.assertEqual(self.check("seed", 9)["seed"], 9)
        t = self.check("duration_s", 60.0)
        self.assertEqual(t["duration_s"], 60.0)
        self.assertNotIn("duration_s", t["protocol"])

    def test_values_as_toml_reads_them(self):
        self.assertEqual(simrun.toml_value("4"), 4)
        self.assertEqual(simrun.toml_value("true"), True)
        self.assertEqual(simrun.toml_value("random"), "random")
        self.assertEqual(self.check("ids", "random")["ids"], "random")


class Stats(unittest.TestCase):
    def test_paired_difference(self):
        a = {1: 10.0, 2: 12.0, 3: 11.0}
        b = {1: 11.0, 2: 13.0, 3: 13.0, 4: 99.0}
        by_seed, m, se = simrun.paired(a, b)
        self.assertEqual(by_seed, {1: 1.0, 2: 1.0, 3: 2.0})
        self.assertAlmostEqual(m, 4 / 3)
        self.assertAlmostEqual(se, math.sqrt(1 / 3) / math.sqrt(3))

    def test_table_marks_a_difference_within_noise(self):
        s = lambda r: {"app": {"delivery_ratio": r}}
        results = {
            "a": {1: s(0.90), 2: s(0.92)},
            "b": {1: s(0.95), 2: s(0.97)},  # +5 points each seed
            "c": {1: s(0.80), 2: s(1.00)},  # -1 and +8
        }
        t = simrun.table("x", ["a", "b", "c"], [("a", "b"), ("a", "c")], results)
        row = next(l for l in t.splitlines() if l.startswith("delivered %"))
        self.assertIn("91.00 ± 1.41", row)
        self.assertIn("+5.00 ± 0.00", row)
        self.assertNotIn("+5.00 ± 0.00 ~", row)
        self.assertIn("-1.00 ± 9.00 ~", row)
        # Figures no run has are left out.
        self.assertNotIn("refusals", t)


class FakeMemory:
    def __init__(self, peaks):
        self.peaks = peaks

    def get(self, run):
        return self.peaks.get(run)


class Schedule(unittest.TestCase):
    def test_unmeasured_runs_alone_then_by_memory(self):
        mem = FakeMemory({})
        pending = ["a1", "a2"]
        self.assertEqual(simrun.schedule(pending, {}, mem, 3, 100), "a1")
        self.assertIsNone(simrun.schedule(pending, {1: ("a1", None)}, mem, 3, 100))
        mem.peaks = {"a1": 40, "a2": 40, "a3": 40}
        pending = ["a2", "a3"]
        running = {1: ("a1", 44)}
        self.assertEqual(simrun.schedule(pending, running, mem, 3, 100), "a2")
        running[2] = ("a2", 44)
        self.assertIsNone(simrun.schedule(pending, running, mem, 3, 100))
        self.assertIsNone(simrun.schedule(pending, running, mem, 2, 1000))


FAKE = """#!/usr/bin/env python3
import json, os, sys
a = sys.argv
seed = int(a[a.index("--seed") + 1])
text = open(a[1]).read()
hop = 4 if "hop_attempts = 4" in text else 3
with open(os.path.join(os.path.dirname(a[1]), "calls"), "a") as f:
    f.write(f"{seed} {hop} {os.environ.get('MARK', '')}\\n")
r = 0.9 + 0.01 * seed + (0.02 if hop == 4 else 0)
json.dump({"app": {"delivery_ratio": r}}, open(a[a.index("--json") + 1], "w"))
print("summary", seed)
print(f"wall time: build 0.01 s, run {seed}.5 s")
"""


class Whole(unittest.TestCase):
    def test_runs_compares_and_resumes(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            fake = d / "fake-sim"
            fake.write_text(FAKE)
            fake.chmod(fake.stat().st_mode | stat.S_IXUSR)
            sc = d / "x.toml"
            sc.write_text(SCENARIO)
            out = d / "out"
            argv = ["--out", str(out), "--build", f"a={fake}", "--build", f"b={fake}",
                    "--scenario", str(sc), "--seeds", "1-3",
                    "--set", "b:protocol.hop_attempts=4", "--env", "b:MARK=yes"]
            import io, contextlib
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(simrun.main(argv), 0)
            row = next(l for l in buf.getvalue().splitlines() if l.startswith("delivered %"))
            self.assertIn("+2.00 ± 0.00", row)
            wall = next(l for l in buf.getvalue().splitlines() if l.startswith("run wall s"))
            self.assertIn("2.5 ± 1.0", wall)
            calls = sorted((d / "calls").read_text().split("\n")[:-1])
            calls += sorted((out / "scenarios" / "b" / "calls").read_text().split("\n")[:-1])
            self.assertEqual(calls, ["1 3 ", "2 3 ", "3 3 ", "1 4 yes", "2 4 yes", "3 4 yes"])
            self.assertTrue((out / "runs" / "x" / "b" / "seed-2.txt").exists())
            self.assertTrue(json.loads((out / "memory.json").read_text()))
            # Again: nothing runs, the same table.
            (d / "calls").unlink()
            buf2 = io.StringIO()
            with contextlib.redirect_stdout(buf2), contextlib.redirect_stderr(io.StringIO()):
                simrun.main(argv)
            self.assertFalse((d / "calls").exists())
            self.assertEqual(buf.getvalue(), buf2.getvalue())


if __name__ == "__main__":
    unittest.main()
