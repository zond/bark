"""Tests of simrun.py from the second review of the realism work
(2026-12-08): runs reused only under the same key, and Student's t for
the noise mark. Run with python3 -m unittest in scripts/."""

import contextlib
import io
import stat
import tempfile
import unittest
from pathlib import Path

import simrun
from test_simrun import FAKE, SCENARIO


def row(t, name):
    return next(l for l in t.splitlines() if l.startswith(name))


class Noise(unittest.TestCase):
    def test_identical_builds_are_marked_as_noise(self):
        # Two builds that give the same figure on every seed: the
        # difference is +0.00 with a standard error of 0, and is shown as
        # if it were told from noise.
        s = lambda r: {"app": {"delivery_ratio": r}}
        results = {"a": {1: s(0.9), 2: s(0.95)}, "b": {1: s(0.9), 2: s(0.95)}}
        t = simrun.table("x", ["a", "b"], [("a", "b")], results)
        self.assertIn("+0.00 ± 0.00 ~", row(t, "delivered %"))

    def test_two_standard_errors_on_three_seeds_is_noise(self):
        # Three seeds: the mean of the paired difference over its standard
        # error follows Student's t with 2 degrees of freedom, whose 95 %
        # point is 4.30, not 2. A difference of 2.1 standard errors has a
        # two-sided p of about 0.17 and is not told from noise; the table
        # marks it real.
        s = lambda r: {"app": {"delivery_ratio": r}}
        a = {1: s(0.90), 2: s(0.90), 3: s(0.90)}
        b = {1: s(0.901), 2: s(0.9025), 3: s(0.9058)}
        by_seed, m, se = simrun.paired(
            {k: 100 * v["app"]["delivery_ratio"] for k, v in a.items()},
            {k: 100 * v["app"]["delivery_ratio"] for k, v in b.items()},
        )
        self.assertTrue(2 * se < abs(m) < 4.3 * se, (m, se))
        t = simrun.table("x", ["a", "b"], [("a", "b")], {"a": a, "b": b})
        self.assertTrue(row(t, "delivered %").endswith("~"), row(t, "delivered %"))


class Resume(unittest.TestCase):
    def call(self, argv):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(io.StringIO()):
            simrun.main(argv)
        return buf.getvalue()

    def test_a_changed_set_runs_again(self):
        # The same --out, the same build name, another value of a key: the
        # runs of the first value are taken as done, and the table shows
        # them under the second.
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            fake = d / "fake-sim"
            fake.write_text(FAKE)
            fake.chmod(fake.stat().st_mode | stat.S_IXUSR)
            sc = d / "x.toml"
            sc.write_text(SCENARIO)
            base = ["--out", str(d / "out"), "--build", f"a={fake}", "--build", f"b={fake}",
                    "--scenario", str(sc), "--seeds", "1-3"]
            first = self.call(base + ["--set", "b:protocol.hop_attempts=4"])
            self.assertIn("+2.00", row(first, "delivered %"))
            second = self.call(base + ["--set", "b:protocol.hop_attempts=3"])
            # hop_attempts 3 against 3: no difference.
            self.assertIn("+0.00", row(second, "delivered %"))

    def test_a_rebuilt_binary_runs_again(self):
        # The same path, a binary changed since (as target/release/bark-sim
        # after a rebuild): the old runs are taken as its.
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            fake = d / "fake-sim"
            fake.write_text(FAKE)
            fake.chmod(fake.stat().st_mode | stat.S_IXUSR)
            sc = d / "x.toml"
            sc.write_text(SCENARIO)
            argv = ["--out", str(d / "out"), "--build", f"a={fake}", "--scenario", str(sc),
                    "--seeds", "1"]
            self.call(argv)
            fake.write_text(FAKE.replace("r = 0.9 +", "r = 0.5 +"))
            t = self.call(argv)
            self.assertIn("51.00", row(t, "delivered %"))


if __name__ == "__main__":
    unittest.main()
