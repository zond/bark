"""Tests of the scenario files and their judging (scenario.py): python3 -m unittest, from bark-fw/scripts.

No board is touched: runs are made here as the runner writes them, a log
for each board, run.json and actions.jsonl."""

from __future__ import annotations

import itertools
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import scenario  # noqa: E402

SCENARIOS = sorted((HERE.parent / "bench").glob("*.toml"))
A = "bae6e6cbf4f5"
C = "7572482fc367"


def write(path: Path, text: str) -> Path:
    path.write_text(text)
    return path


def bad(text: str) -> str:
    with tempfile.TemporaryDirectory() as d:
        with unittest.TestCase().assertRaises(scenario.Bad) as e:
            scenario.load(write(Path(d) / "s.toml", text))
        return str(e.exception)


BOARDS = '[[boards]]\nname = "A"\n[[boards]]\nname = "C"\n'


class Files(unittest.TestCase):
    def test_every_scenario_loads_and_its_lines_compile(self):
        self.assertGreaterEqual(len(SCENARIOS), 7)
        for path in SCENARIOS:
            s = scenario.load(path)
            ids = {b.name: f"{i:012x}" for i, b in enumerate(s.boards, 1)}
            vars = scenario.board_vars(ids, {b.name: 7 for b in s.boards}, s.boards)
            for a in s.actions:
                for g in re.findall(r"\(\?P<(\w+)>", a.expect or ""):
                    vars[f"{a.name}.{g}"] = "0a0b0c0d" if g == "id" else "1, 2, 3, 4, 5, 6"

            def conditions(c):
                yield from (x for sub in c.get("any", []) for x in conditions(sub))
                if "line" in c:
                    yield c

            for c in [x for p in s.passes for x in conditions(p)]:
                for k in ("line", "from"):
                    if k in c:
                        filled = scenario.fill(c[k], vars, escape=True)
                        self.assertIsNotNone(filled, f"{path.name}: {c[k]}")
                        re.compile(filled)
            for _, a, board, n in scenario.timeline(s):
                if a.command:
                    self.assertIsNotNone(scenario.fill(a.command, {**vars, "n": str(n)}, escape=False), f"{path.name}: {a.command}")

    def test_every_text_fits_a_payload(self):
        # The words of a `text` are its payload, which the bench build
        # refuses past the largest the network carries.
        wire = (HERE.parents[1] / "bark-proto/src/wire.rs").read_text()
        most = int(re.search(r"assert!\(MAX_PAYLOAD == (\d+)\)", wire).group(1))
        for path in SCENARIOS:
            s = scenario.load(path)
            # IDs and places at their longest.
            vars = {f"{b.name}.{k}": v for b in s.boards for k, v in (("id", "f" * 12), ("lat", "-90.000000"), ("lon", "-180.000000"))}
            vars.update({"nowhere.lat": "-90.000000", "nowhere.lon": "-180.000000"})
            for _, a, _, n in scenario.timeline(s):
                if a.command and a.command.startswith("text "):
                    words = scenario.fill(a.command, {**vars, "n": str(n)}, escape=False).split(" ", 4)[4]
                    self.assertLessEqual(len(words.encode()), most, f"{path.name}: {a.command}")

    def test_a_repeated_text_is_made_unique(self):
        with tempfile.TemporaryDirectory() as d:
            s = scenario.load(write(Path(d) / "s.toml", f"""duration_s = 100.0
{BOARDS}
[[actions]]
at_s = 10.0
every_s = [20.0, 20.0]
until_s = 60.0
board = "A"
do = "say"
command = "text ${{C.id}} ${{C.lat}} ${{C.lon}} hello ${{n}}"
"""))
        vars = {"C.id": C, "C.lat": "1", "C.lon": "2"}
        said = [scenario.fill(a.command, {**vars, "n": str(n)}, escape=False) for _, a, _, n in scenario.timeline(s)]
        self.assertEqual(said, [f"text {C} 1 2 hello {n}" for n in (1, 2, 3)])

    def test_mistakes_are_named(self):
        self.assertIn("unknown colour", bad('duration_s = 1\ncolour = 1\n' + BOARDS))
        self.assertIn("deaf to no board", bad('duration_s = 1\n[[boards]]\nname = "A"\ndeaf_to = "Q"\n'))
        self.assertIn("none the runner sets", bad('duration_s = 1\n[[boards]]\nname = "A"\nenv = { BARK_IGNORE = "x" }\n'))
        self.assertIn("no board Q", bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "Q"\nline = "x"\n'))
        self.assertIn("after names no action", bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nline = "x"\nafter = "z"\n'))
        self.assertIn("a command goes with say", bad(f'duration_s = 1\n{BOARDS}[[actions]]\nat_s = 1\nboard = "A"\ndo = "say"\n'))
        self.assertIn("carries ${n}", bad(f'duration_s = 1\n{BOARDS}[[actions]]\nat_s = 1\nevery_s = [1.0, 1.0]\nuntil_s = 5\nboard = "A"\ndo = "say"\ncommand = "text x 1 2 hi"\n'))
        self.assertIn("needs a group", bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nkept = {{ before = "x", after = "y" }}\n'))
        for board in ('serves = true\nforged = "body"\n', 'forged = "signature"\n'):
            self.assertIn("on a board that serves", bad(f'duration_s = 1\n[[boards]]\nname = "A"\n{board}'))


class Times(unittest.TestCase):
    def test_a_repeated_action_at_drawn_times_within_its_range(self):
        with tempfile.TemporaryDirectory() as d:
            s = scenario.load(write(Path(d) / "s.toml", f"""duration_s = 100.0
{BOARDS}
[[actions]]
at_s = 10.0
every_s = [5.0, 15.0]
until_s = 90.0
boards = ["A", "C"]
do = "off"
"""))
        t = [e[0] for e in scenario.timeline(s)]
        self.assertEqual(t[0], 10.0)
        self.assertTrue(all(5.0 <= b - a <= 15.0 for a, b in zip(t, t[1:])))
        self.assertLessEqual(t[-1], 90.0)
        self.assertEqual(t, [e[0] for e in scenario.timeline(s)])

    def test_variables_filled_and_escaped(self):
        vars = {"ac.id": "deadbeef", "A.id_dec": "186, 230"}
        self.assertEqual(scenario.fill("MsgId(${ac.id}:", vars, escape=False), "MsgId(deadbeef:")
        self.assertEqual(scenario.fill(r"\[${A.id_dec}\]", vars, escape=True), r"\[186,\ 230\]")
        self.assertIsNone(scenario.fill("${zz.id}", vars, escape=False))
        self.assertEqual(scenario.id_dec(A), "186, 230, 230, 203, 244, 245")


def line(host: float, board: float, text: str) -> str:
    return f"{host:.3f} [{board:10.3f} INFO ] {text}\n"


class Judge(unittest.TestCase):
    """A2's first way on a run made here: A sends, C's application has it."""

    def run_dir(self, d: Path, at_c: float | None) -> Path:
        s = write(d / "s.toml", f"""duration_s = 60.0
{BOARDS}
[[actions]]
at_s = 10.0
board = "A"
do = "say"
command = "text ${{C.id}} hi"
name = "ac"
expect = '^text id=(?P<id>[0-9a-f]{{8}}) '

[[pass]]
board = "C"
line = '^message id=${{ac.id}}$'
after = "ac"
within_s = 6.3
""")
        start = 1000.0
        a = [line(start + t, 5.0 + t, f"uptime {int(5 + t)} s") for t in range(0, 61, 10)]
        a.append(line(start + 10.1, 15.1, "text id=0a0b0c0d to 7572482fc367 len=2 taken"))
        c = [line(start + t, 7.0 + t, f"uptime {int(7 + t)} s") for t in range(0, 61, 10)]
        if at_c is not None:
            c.append(line(start + at_c, 7.0 + at_c, "message id=0a0b0c0d"))
        write(d / f"{A}.log", "".join(sorted(a, key=lambda x: float(x.split()[2].rstrip("]")))))
        write(d / f"{C}.log", "".join(sorted(c, key=lambda x: float(x.split()[2].rstrip("]")))))
        meta = {"scenario": str(s), "ids": {"A": A, "C": C}, "versions": {"A": 1, "C": 2},
                "stack_rooms": {"A": 63384, "C": 63384}, "silent_at_end": [], "setup": start - 1, "end": start + 60.0}
        write(d / "run.json", json.dumps(meta))
        events = [
            {"t": start - 1, "board": "A", "do": "on", "resets": True},
            {"t": start - 1, "board": "C", "do": "on", "resets": True},
            {"t": start + 10.0, "board": "A", "do": "say", "name": "ac", "vars": {"id": "0a0b0c0d"}},
        ]
        write(d / "actions.jsonl", "".join(json.dumps(e) + "\n" for e in events))
        return d

    def test_delivered_in_time(self):
        with tempfile.TemporaryDirectory() as d:
            ok, report = scenario.judge_dir(self.run_dir(Path(d), 13.0), None, {}, None)
        self.assertTrue(ok, report)
        self.assertEqual(report[-1], "pass 1: C: 1 after 3.0 s")

    def test_a_repeated_action_is_timed_from_its_first(self):
        with tempfile.TemporaryDirectory() as d:
            p = self.run_dir(Path(d), 13.0)
            again = {"t": 1040.0, "board": "A", "do": "say", "name": "ac", "vars": {"id": "0a0b0c0d"}}
            with open(p / "actions.jsonl", "a") as f:
                f.write(json.dumps(again) + "\n")
            ok, report = scenario.judge_dir(p, None, {}, None)
        self.assertTrue(ok, report)
        self.assertEqual(report[-1], "pass 1: C: 1 after 3.0 s")

    def test_late_or_never(self):
        for at in (17.0, None):
            with tempfile.TemporaryDirectory() as d:
                ok, report = scenario.judge_dir(self.run_dir(Path(d), at), None, {}, None)
            self.assertFalse(ok)
            self.assertTrue(report[-1].startswith("FAIL 1: C: 0 of"), report)

    def test_the_forgetting_before_the_setup_is_not_judged(self):
        with tempfile.TemporaryDirectory() as d:
            p = self.run_dir(Path(d), 13.0)
            log = p / f"{A}.log"
            log.write_text(line(950.0, 3.0, "Dropped { msg_id: MsgId(00000001:0000), reason: NoRoute }") + log.read_text())
            events = (p / "actions.jsonl").read_text()
            forgot = {"t": 940.0, "board": "A", "do": "on", "resets": True}
            (p / "actions.jsonl").write_text(json.dumps(forgot) + "\n" + events)
            ok, report = scenario.judge_dir(p, None, {}, None)
        self.assertTrue(ok, report)

    def test_the_answers_to_forget(self):
        got = scenario.FORGOT.search("bench: forgot the image gathered and the versions given up")
        self.assertIsNotNone(got)
        self.assertIsNone(got.group("why"))
        got = scenario.FORGOT.search("bench: forget refused: the staged slot is taken")
        self.assertEqual(got.group("why"), "the staged slot is taken")
        got = scenario.FORGOT_STORE.search("bench: forgot the store: the record, the offset and the phones")
        self.assertIsNotNone(got)
        self.assertIsNone(got.group("why"))
        got = scenario.FORGOT_STORE.search("bench: forget store refused: the store was not erased")
        self.assertEqual(got.group("why"), "the store was not erased")
        self.assertIsNone(scenario.FORGOT_STORE.search("bench: forgot the image gathered and the versions given up"))

    def test_an_action_that_failed_fails_the_run(self):
        with tempfile.TemporaryDirectory() as d:
            p = self.run_dir(Path(d), 13.0)
            with open(p / "actions.jsonl", "a") as f:
                f.write(json.dumps({"t": 1020.0, "board": "A", "failed": "no /x/ within 10 s"}) + "\n")
            ok, report = scenario.judge_dir(p, None, {}, None)
        self.assertFalse(ok)
        self.assertEqual(report[0], "FAIL action A: no /x/ within 10 s")

    def test_unchecked_without_the_host_clock(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)
            s = self.run_dir(p, 13.0) / "s.toml"
            for f in (p / "run.json", p / "actions.jsonl"):
                f.unlink()
            for f in p.glob("*.log"):
                f.write_text("".join(x.split(" ", 1)[1] for x in f.read_text().splitlines(keepends=True)))
            ok, report = scenario.judge_dir(p, str(s), {"A": "f4f5", "C": "c367"}, None)
        self.assertFalse(ok)
        self.assertTrue(report[-1].startswith("unchecked 1: no time for the action ac"), report)


class Forged(unittest.TestCase):
    """A8 on a run made here, its lines as bark-fw/src/update/mesh.rs
    writes them: A and B refuse C's image at its proof."""

    IDS = {"A": A, "B": "25f161d73112", "C": C, "D": "275c1ab9bac7"}

    def run_dir(self, d: Path, a_proves: bool) -> Path:
        start = 1000.0
        logs = {}
        for k, label in enumerate("ABC"):
            v = k + 1
            logs[label] = [line(start + t, 5.0 + t, f"uptime {int(5 + t)} s") for t in range(0, 1801, 10)]
            logs[label].append(line(start + 1, 6.0, f"bark-fw image version {v}"))
        logs["C"] += [
            line(start + 2, 7.0, "bench: the running image's header proves nothing here; "
                 "served as a forger serves it, key=255"),
            line(start + 2, 7.0, "update: holds version=3 blocks=39 key=255 hash=[b0, d5, da, e6]"),
            line(start + 240, 245.0, "update: serving block=0 piece=39 (1 of this block) built=now"),
        ]
        for label in "AB":
            logs[label].append(line(start + 25, 30.0, "update: offered version=3 blocks=39 key=255: taken"))
            logs[label].append(line(start + 25, 30.0, "update: seeking version=3 blocks=39 key=255"))
            proof = ("update: table of version 3 proven" if a_proves and label == "A"
                     else "update: table of version 3 not proven (Signature(Bad)); its seek ends")
            logs[label].append(line(start + 260, 265.0, proof))
            logs[label].append(line(start + 1060, 1065.0, proof))
        for label, text in logs.items():
            text.sort(key=lambda x: float(x.split()[0]))
            write(d / f"{self.IDS[label]}.log", "".join(text))
        meta = {"scenario": str(HERE.parent / "bench" / "a8-forged-update.toml"), "ids": self.IDS,
                "versions": {"A": 1, "B": 2, "C": 3, "D": 4}, "stack_rooms": {k: 63384 for k in self.IDS},
                "silent_at_end": ["D"], "setup": start - 1, "end": start + 1800.0}
        write(d / "run.json", json.dumps(meta))
        events = [{"t": start - 1, "board": k, "do": "on", "resets": True} for k in "ABC"]
        write(d / "actions.jsonl", "".join(json.dumps(e) + "\n" for e in events))
        return d

    def test_refused_at_the_proof(self):
        with tempfile.TemporaryDirectory() as d:
            ok, report = scenario.judge_dir(self.run_dir(Path(d), False), None, {}, None)
        self.assertTrue(ok, report)

    def test_a_proof_that_passed_fails_the_run(self):
        with tempfile.TemporaryDirectory() as d:
            ok, report = scenario.judge_dir(self.run_dir(Path(d), True), None, {}, None)
        self.assertFalse(ok)
        failed = [r for r in report if r.startswith("FAIL")]
        self.assertEqual([r.split(" (")[0] for r in failed], ["FAIL 6", "FAIL 7"], report)


class FromALine(unittest.TestCase):
    """A window that opens at a line, and values counted, not lines: a
    move's heartbeats on every channel, as d267-move.toml reads them."""

    def judge(self, texts: list[tuple[float, str]], **c) -> tuple[str, str]:
        log = scenario.checks.parse([line(1000.0 + t, 5.0 + t, x) for t, x in texts], "A")
        run = scenario.Run({"A": log}, {"home.ch": "0"}, {"loud": 1000.0}, 999.0, 1100.0)
        rule = {"board": "A", "line": r"^tx ch=(?P<v>\d+) ", "after": "loud",
                "from": r"^store home=(?!${home.ch}$)", "within_s": 2.0, "count": 3, "distinct": True, **c}
        return scenario.judge(rule, run)

    def test_counted_from_the_line(self):
        texts = [(1.0, "tx ch=1 x"), (2.0, "store home=0"), (10.0, "store home=2"),
                 (10.1, "tx ch=0 x"), (10.2, "tx ch=1 x"), (10.3, "tx ch=1 x"), (11.0, "tx ch=2 x"), (13.0, "tx ch=3 x")]
        self.assertEqual(self.judge(texts), ("pass", "A: 3 after 0.1 s"))
        self.assertEqual(self.judge(texts, count=4), ("fail", r"A: 3 of /^tx ch=(?P<v>\d+) / distinct"))
        self.assertEqual(self.judge(texts, distinct=False, count=4)[0], "pass")

    def test_no_line_to_open_it(self):
        kind, what = self.judge([(2.0, "store home=0"), (3.0, "tx ch=1 x")])
        self.assertEqual((kind, what), ("fail", "A: no /^store home=(?!${home.ch}$)/"))

    def test_mistakes_are_named(self):
        self.assertIn("distinct needs a line with a group",
                      bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nline = "x"\ncount = 2\ndistinct = true\n'))
        self.assertIn("from goes with line",
                      bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nfrom = "x"\n'
                          'kept = { before = "(?P<v>x)", after = "(?P<v>y)" }\n'))


class Kept(unittest.TestCase):
    def test_compared_across_each_reboot(self):
        rule = {"before": r"home: Channel\((?P<v>\d+)\)", "after": r"^stored home: Channel\((?P<v>\d+)\)"}
        text = [
            "[ 1.000 INFO ] stored home: Channel(4)",
            "[ 9.000 INFO ] store home: Channel(5)",
            "[ 1.000 INFO ] stored home: Channel(5)",
            "[ 9.000 INFO ] reboot",
            "[ 1.000 INFO ] stored home: Channel(6)",
        ]
        log = scenario.checks.parse(text[:3], "x")
        self.assertEqual(scenario.kept(rule, log, None, None), ("pass", "1 reboots"))
        # A boot alone shows nothing kept.
        log = scenario.checks.parse(text[:2], "x")
        self.assertEqual(scenario.kept(rule, log, None, None)[0], "fail")
        log = scenario.checks.parse(text, "x")
        kind, what = scenario.kept(rule, log, None, None)
        self.assertEqual((kind, what), ("fail", "line 5: 5 before the reboot, 6 after"))
        self.assertEqual(scenario.kept({**rule, "unless": "^reboot$"}, log, None, None), ("pass", "1 reboots"))


class Slots(unittest.TestCase):
    """A relay's slots kept across its reboot (d306-held.toml)."""

    def judge(self, first_up: float, **c) -> tuple[str, str]:
        def slot(up: float, channel: int, slot_up: float) -> str:
            us = round((slot_up + 1200.9) * 1e6)
            return f"SlotHeartbeat {{ channel: Channel({channel}), slot: Instant({us}), start: Instant({us}), timing: None }}"
        old = [line(1000.0 + up, up, slot(up, 3 + i, up)) for i, up in enumerate((100.0, 110.0, 120.0))]
        new = [line(1200.0 + first_up, first_up, slot(first_up, 5, first_up))]
        run = scenario.Run({"A": scenario.checks.parse(old + new, "A")}, {}, {}, 999.0, 1300.0)
        return scenario.judge({"board": "A", "slots": {"within_ms": 300}, **c}, run)

    def test_on_the_old_schedule_or_not(self):
        # From host 1120 on channel 5, 13 intervals to 1250, channel 5.
        self.assertEqual(self.judge(50.1), ("pass", "A: 1 reboots, the first slot +100 ms off the old schedule"))
        kind, what = self.judge(50.4)
        self.assertEqual(kind, "fail")
        self.assertIn("+400 ms off the old schedule", what)
        # On time, but a channel the schedule does not give.
        self.assertEqual(self.judge(60.0)[0], "fail")
        self.assertEqual(self.judge(50.1, after="x")[0], scenario.checks.UNCHECKED)

    def test_mistakes_are_named(self):
        self.assertIn("give line, kept or slots",
                      bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nline = "x"\nslots = {{ within_ms = 1 }}\n'))
        self.assertIn("slots takes within_ms",
                      bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nslots = {{ within_ms = 0 }}\n'))


class IdHex(unittest.TestCase):
    def test_a_status_line_matched_by_the_id_in_hex(self):
        # As board A logged B's answer on 2026-12-16 (d307-no-chip).
        text = ("status of [60, 3b, 30, 2f, b4, 1e]: Status { address: Some(Position { lat: 11038439, lon: 3395149 }), "
                "sleepy: false, anchored: false, carried: false, battery: Usb }")
        vars = scenario.board_vars({"B": "603b302fb41e"}, {})
        pattern = scenario.fill(r"^status of \[${B.id_hex}\]: ", vars, escape=True)
        self.assertEqual(pattern, r"^status of \[60,\ 3b,\ 30,\ 2f,\ b4,\ 1e\]: ")
        self.assertRegex(text, pattern)


class Most(unittest.TestCase):
    def test_no_more_than_most(self):
        log = scenario.checks.parse([line(1000.0 + t, 5.0 + t, "message id=0000000a") for t in (1.0, 2.0)], "T")
        run = scenario.Run({"T": log}, {}, {}, 999.0, 1100.0)
        rule = {"board": "T", "line": "^message id=0000000a$"}
        self.assertEqual(scenario.judge({**rule, "most": 2}, run)[0], "pass")
        self.assertEqual(scenario.judge({**rule, "most": 1}, run), ("fail", "T: 2 of /^message id=0000000a$/"))

    def test_mistakes_are_named(self):
        self.assertIn("most goes with a line",
                      bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nline = "x"\ncount = 2\nmost = 1\n'))


class SeenAt(unittest.TestCase):
    """Values one board logs found at others: the texts a board carried
    across its reboot, delivered (d286-install-phone.toml)."""

    def test_each_value_found_elsewhere(self):
        def log(name, texts):
            return scenario.checks.parse([line(1000.0 + t, 5.0 + t, x) for t, x in texts], name)
        a = log("A", [(1.0, "carry: id=0000000a kept across the reboot"),
                      (1.1, "carry: id=0000000b kept across the reboot")])
        rule = {"board": "A", "line": r"^carry: id=(?P<v>[0-9a-f]{8}) kept", "count": 0,
                "seen_at": {"boards": ["B", "C"], "line": r"^message id=(?P<v>[0-9a-f]{8})$"}}
        b = log("B", [(30.0, "message id=0000000a")])
        for c_texts, want in [([(40.0, "message id=0000000b")], ("pass", "A: 2 seen at B, C")),
                              ([], ("fail", "A: 1 of 2 not seen at B, C: 0000000b"))]:
            run = scenario.Run({"A": a, "B": b, "C": log("C", c_texts)}, {}, {}, 999.0, 1100.0)
            self.assertEqual(scenario.judge(rule, run), want)
        none = scenario.Run({"A": log("A", [(1.0, "uptime 6 s")]), "B": b, "C": log("C", [])}, {}, {}, 999.0, 1100.0)
        self.assertEqual(scenario.judge(rule, none), ("pass", "A: 0 seen at B, C"))

    def test_mistakes_are_named(self):
        self.assertIn("seen_at needs a line with a group",
                      bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nline = "(?P<v>x)"\n'
                          'seen_at = { boards = ["C"], line = "x" }\n'))
        self.assertIn("seen_at, no board D",
                      bad(f'duration_s = 1\n{BOARDS}[[pass]]\nboard = "A"\nline = "(?P<v>x)"\n'
                          'seen_at = { boards = ["D"], line = "(?P<v>x)" }\n'))


class StaySilent(unittest.TestCase):
    """A board that leaves its bootloader is put back, and voids the run
    once it has begun."""

    def live(self, seen):
        """A runner whose ports are, look after look, those of `seen`."""
        l = scenario.Live.__new__(scenario.Live)
        l.s = SimpleNamespace(boards=[SimpleNamespace(name="A", silent=False), SimpleNamespace(name="X", silent=True)])
        l.ids = {"A": "a" * 12, "X": "b" * 12}
        l.said, l.put_back, l.woken = [], [], set()
        l.say = l.said.append
        l.silence = lambda b: l.put_back.append(b.name)
        looks = iter(seen)
        self.enterContext(mock.patch.object(scenario.bench, "ports", lambda: next(looks, {})))
        clock = itertools.count()
        self.enterContext(mock.patch.object(scenario.time, "time", lambda: float(next(clock))))
        self.enterContext(mock.patch.object(scenario.time, "sleep", lambda _: None))
        return l

    def test_put_back(self):
        l = self.live([{}, {}, {"b" * 12: "port"}])
        l.stay_silent(l.s.boards)
        self.assertEqual(l.put_back, ["X"])

    def test_the_port_lingers(self):
        """Silenced is when the port has gone, not when the touch is made."""
        l = self.live([{"b" * 12: "port"}] * 4)
        del l.silence
        l.reset = lambda name, do: l.put_back.append((name, do))
        l.silence(l.s.boards[1])
        self.assertEqual(l.put_back, [("X", "off")])
        self.assertEqual(scenario.bench.ports(), {})

    def test_given_up(self):
        l = self.live([{"b" * 12: "port"}] * 100)
        with self.assertRaises(SystemExit):
            l.stay_silent(l.s.boards)
        self.assertEqual(len(l.put_back), scenario.SILENT_TRIES)

    def test_void(self):
        self.live([{"a" * 12: "port"}]).all_quiet()
        with self.assertRaises(SystemExit):
            self.live([{"b" * 12: "port"}]).all_quiet()
        woken = self.live([{"b" * 12: "port"}])
        woken.woken.add("X")
        woken.all_quiet()


if __name__ == "__main__":
    unittest.main()
